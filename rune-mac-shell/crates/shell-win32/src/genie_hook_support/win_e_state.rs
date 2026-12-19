//! Shared `WH_KEYBOARD_LL` pump, key-state tracking, and Start-menu suppression helper for
//! [`CtrlShiftEscHook`] and [`WinEHotkeyHook`].

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT,
    VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED,
    LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, UnhookWindowsHookEx,
    WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::win_start_state::{
    ReplayWorkerCommand, SoloWinAction, VK_MASKED_START_SUPPRESS, evaluate_solo_win_event,
    is_win_held_back, is_win_held_for_chord_replay, is_win_vk, mark_solo_win_consumed,
    note_replayed_key_up_if_matching, release_synthetic_win_if_needed, reset_solo_win_tracking,
    restore_synthetic_win_if_empty, send_replayed_win_and_key_down, send_win_key_up,
    take_stuck_synthetic_win,
};
use crate::{Result, ShellWin32Error};

pub(super) const VK_E_CODE: u32 = b'E' as u32;
pub(super) const VK_ESCAPE_CODE: u32 = 0x1B;

/// Returns `true` iff `vk_code` can participate in `Win+E` or `Ctrl+Shift+Esc` handling.
/// All other keys short-circuit with 0 `GetAsyncKeyState` syscalls.
#[inline]
pub(super) const fn is_watched_kbd_ll_vk(vk_code: u32) -> bool {
    vk_code == (VK_LWIN.0 as u32)
        || vk_code == (VK_RWIN.0 as u32)
        || vk_code == VK_E_CODE
        || vk_code == VK_ESCAPE_CODE
}

static WIN_E_LWIN_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_E_RWIN_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_E_KEY_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_E_KEY_DOWN_AT: AtomicU32 = AtomicU32::new(0);
static WIN_CONFIRMED_AT: AtomicU32 = AtomicU32::new(0);
const WIN_GRACE_MS: u32 = 1_200;
const WIN_E_KEY_STALE_MS: u32 = 4_000;
const KBD_LL_RENEWAL_INTERVAL_MS: u32 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WinEKeyAction {
    PassThrough,
    Suppress,
    TriggerAndSuppress,
}

pub(super) fn reset_win_e_key_tracking() {
    WIN_CONFIRMED_AT.store(0, Ordering::Release);
    WIN_E_LWIN_DOWN.store(false, Ordering::Release);
    WIN_E_RWIN_DOWN.store(false, Ordering::Release);
    WIN_E_KEY_DOWN.store(false, Ordering::Release);
    WIN_E_KEY_DOWN_AT.store(0, Ordering::Release);
}

#[inline]
pub(super) fn query_async_win_and_other_mods() -> (bool, bool) {
    let down = |vk: u16| unsafe { (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0 };
    let win_down = down(VK_LWIN.0) || down(VK_RWIN.0);
    let other_down = down(VK_LCONTROL.0)
        || down(VK_RCONTROL.0)
        || down(VK_LMENU.0)
        || down(VK_RMENU.0)
        || down(VK_LSHIFT.0)
        || down(VK_RSHIFT.0);
    (win_down, other_down)
}

pub(super) fn evaluate_win_e_key_event(
    msg: u32,
    vk_code: u32,
    async_win_down: bool,
    async_other_mods_down: bool,
    timestamp: u32,
) -> WinEKeyAction {
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if vk_code == u32::from(VK_MASKED_START_SUPPRESS) {
        return WinEKeyAction::PassThrough;
    }
    if vk_code == u32::from(VK_LWIN.0) || vk_code == u32::from(VK_RWIN.0) {
        let held = if vk_code == u32::from(VK_LWIN.0) {
            &WIN_E_LWIN_DOWN
        } else {
            &WIN_E_RWIN_DOWN
        };
        held.store(is_down, Ordering::Release);
        if is_down {
            WIN_CONFIRMED_AT.store(timestamp, Ordering::Release);
        }
        return WinEKeyAction::PassThrough;
    }
    if vk_code != VK_E_CODE {
        if is_down {
            WIN_E_LWIN_DOWN.store(false, Ordering::Release);
            WIN_E_RWIN_DOWN.store(false, Ordering::Release);
        }
        return WinEKeyAction::PassThrough;
    }
    if is_up {
        // E-up ends just this press. Win may still be held while focus moves
        // to a new window and the next asynchronous modifier sample lags.
        let swallowed = WIN_E_KEY_DOWN.swap(false, Ordering::AcqRel);
        WIN_E_KEY_DOWN_AT.store(0, Ordering::Release);
        let tracked_win =
            WIN_E_LWIN_DOWN.load(Ordering::Acquire) || WIN_E_RWIN_DOWN.load(Ordering::Acquire);
        if swallowed && (async_win_down || tracked_win) {
            WIN_CONFIRMED_AT.store(timestamp, Ordering::Release);
        }
        return if swallowed {
            WinEKeyAction::Suppress
        } else {
            WinEKeyAction::PassThrough
        };
    }
    if !is_down {
        return WinEKeyAction::PassThrough;
    }
    let tracked_win =
        WIN_E_LWIN_DOWN.load(Ordering::Acquire) || WIN_E_RWIN_DOWN.load(Ordering::Acquire);
    // Auto-repeat belongs to the original E press even after Win-up, but heal a missed E-up
    // after a generous ceiling so a dropped keyup across focus/UAC transitions never wedges Win+E.
    if WIN_E_KEY_DOWN.load(Ordering::Acquire) {
        let down_at = WIN_E_KEY_DOWN_AT.load(Ordering::Acquire);
        let stale = !tracked_win
            && !async_win_down
            && timestamp.wrapping_sub(down_at) > WIN_E_KEY_STALE_MS;
        if stale {
            WIN_E_KEY_DOWN.store(false, Ordering::Release);
            WIN_E_KEY_DOWN_AT.store(0, Ordering::Release);
        } else {
            return WinEKeyAction::Suppress;
        }
    }
    let recent_win = tracked_win
        && timestamp.wrapping_sub(WIN_CONFIRMED_AT.load(Ordering::Acquire)) <= WIN_GRACE_MS;
    if async_other_mods_down || !(async_win_down || recent_win) {
        reset_win_e_key_tracking();
        return WinEKeyAction::PassThrough;
    }
    // Always refresh confirmation timestamp on trigger (including when GetAsyncKeyState lags
    // right after a NanoFiles focus handoff) so repeated Win+E presses never alternate to Explorer.
    WIN_CONFIRMED_AT.store(timestamp, Ordering::Release);
    WIN_E_KEY_DOWN.store(true, Ordering::Release);
    WIN_E_KEY_DOWN_AT.store(timestamp, Ordering::Release);
    WinEKeyAction::TriggerAndSuppress
}

/// Sends a harmless masked key (`vk = 0xFF` down + up) while `Win` is held so releasing `Win`
/// does not pop open the Windows Start menu (PowerToys standard technique).
pub(super) fn send_start_menu_suppress_masked_key() {
    let make = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(VK_MASKED_START_SUPPRESS),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [make(KEYBD_EVENT_FLAGS(0)), make(KEYEVENTF_KEYUP)];
    unsafe {
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Pure predicate returning `true` iff the keyboard event matches `Ctrl+Shift+Esc` (no Alt/Win).
#[inline]
pub fn is_ctrl_shift_esc_chord(vk: u32, ctrl: bool, shift: bool, alt: bool, win: bool) -> bool {
    vk == VK_ESCAPE_CODE && ctrl && shift && !alt && !win
}

/// Evaluates a raw `WH_KEYBOARD_LL` event against the live async modifier state for `Ctrl+Shift+Esc`.
pub(super) fn evaluate_ctrl_shift_esc_event(msg: u32, vk_code: u32) -> bool {
    if msg != WM_KEYDOWN && msg != WM_SYSKEYDOWN {
        return false;
    }
    let down = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) < 0 };
    let ctrl = down(VK_CONTROL.0);
    let shift = down(VK_SHIFT.0);
    let alt = down(VK_MENU.0);
    let win = down(VK_LWIN.0) || down(VK_RWIN.0);
    is_ctrl_shift_esc_chord(vk_code, ctrl, shift, alt, win)
}

static CTRL_SHIFT_ESC_TX: OnceLock<std::sync::Mutex<Option<SyncSender<()>>>> = OnceLock::new();
pub(super) static ACTIVE_CTRL_SHIFT_ESC_HOOKS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_WIN_E_HOOKS: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_WIN_START_HOOKS: AtomicUsize = AtomicUsize::new(0);
static WIN_E_HOOK_TX: OnceLock<std::sync::Mutex<Option<mpsc::Sender<bool>>>> = OnceLock::new();
static WIN_START_TOGGLE_TX: OnceLock<std::sync::Mutex<Option<mpsc::Sender<()>>>> = OnceLock::new();
static WIN_START_REPLAY_TX: OnceLock<
    std::sync::Mutex<Option<mpsc::Sender<ReplayWorkerCommand>>>,
> = OnceLock::new();
pub(super) static WIN_E_PUMP_TID: AtomicU32 = AtomicU32::new(0);
pub(super) static WIN_E_HOOK_HANDLE: AtomicUsize = AtomicUsize::new(0);

pub(super) static SHARED_KBD_HOOK_HANDLE: AtomicUsize = AtomicUsize::new(0);
pub(super) static SHARED_KBD_PUMP_TID: AtomicU32 = AtomicU32::new(0);
static KBD_RENEWAL_OVERLAP: AtomicBool = AtomicBool::new(false);
static LAST_RENEWAL_EVENT_SIG: AtomicU64 = AtomicU64::new(0);
static LAST_RENEWAL_SUPPRESSED: AtomicBool = AtomicBool::new(false);

struct SharedKbdLlPump {
    ref_count: usize,
    pump_thread: Option<JoinHandle<()>>,
}

static SHARED_KBD_PUMP: OnceLock<std::sync::Mutex<SharedKbdLlPump>> = OnceLock::new();

fn shared_kbd_pump_slot() -> &'static std::sync::Mutex<SharedKbdLlPump> {
    SHARED_KBD_PUMP.get_or_init(|| {
        std::sync::Mutex::new(SharedKbdLlPump {
            ref_count: 0,
            pump_thread: None,
        })
    })
}

fn ctrl_shift_esc_tx_slot() -> &'static std::sync::Mutex<Option<SyncSender<()>>> {
    CTRL_SHIFT_ESC_TX.get_or_init(|| std::sync::Mutex::new(None))
}

fn win_e_tx_slot() -> &'static std::sync::Mutex<Option<mpsc::Sender<bool>>> {
    WIN_E_HOOK_TX.get_or_init(|| std::sync::Mutex::new(None))
}

fn win_start_toggle_tx_slot() -> &'static std::sync::Mutex<Option<mpsc::Sender<()>>> {
    WIN_START_TOGGLE_TX.get_or_init(|| std::sync::Mutex::new(None))
}

fn win_start_replay_tx_slot() -> &'static std::sync::Mutex<Option<mpsc::Sender<ReplayWorkerCommand>>>
{
    WIN_START_REPLAY_TX.get_or_init(|| std::sync::Mutex::new(None))
}

#[inline]
fn send_win_start_toggle() -> bool {
    win_start_toggle_tx_slot()
        .try_lock()
        .is_ok_and(|slot| slot.as_ref().is_some_and(|tx| tx.send(()).is_ok()))
}

#[inline]
fn send_win_replay_cmd(cmd: ReplayWorkerCommand) -> bool {
    win_start_replay_tx_slot()
        .try_lock()
        .is_ok_and(|slot| slot.as_ref().is_some_and(|tx| tx.send(cmd).is_ok()))
}

#[inline]
fn enqueue_win_chord_replay(win_vk: u16, session_gen: u64, kb: &KBDLLHOOKSTRUCT) -> bool {
    let sent = send_win_replay_cmd(ReplayWorkerCommand::ReplayWinAndKey {
        session_gen,
        win_vk,
        key_vk: kb.vkCode as u16,
        scan_code: kb.scanCode as u16,
        extended: (kb.flags.0 & LLKHF_EXTENDED.0) != 0,
    });
    if !sent {
        reset_solo_win_tracking();
    }
    sent
}

#[inline]
fn dispatch_stuck_synthetic_win_if_any(now_ms: u32) {
    if let Some(stuck_vk) = take_stuck_synthetic_win(Some(now_ms))
        && !send_win_replay_cmd(ReplayWorkerCommand::ReleaseSyntheticWin(stuck_vk))
    {
        restore_synthetic_win_if_empty(stuck_vk);
    }
}

#[inline]
fn clear_win_e_tracked_win_on_other_keydown() {
    if WIN_E_LWIN_DOWN.load(Ordering::Relaxed) {
        WIN_E_LWIN_DOWN.store(false, Ordering::Release);
    }
    if WIN_E_RWIN_DOWN.load(Ordering::Relaxed) {
        WIN_E_RWIN_DOWN.store(false, Ordering::Release);
    }
}

#[inline]
fn pack_kbd_event_sig(msg: u32, vk: u32, scan: u32, time: u32) -> u64 {
    ((u64::from(msg & 0xFFFF)) << 48)
        | ((u64::from(vk & 0xFF)) << 40)
        | ((u64::from(scan & 0xFF)) << 32)
        | u64::from(time)
}

fn clear_win_start_tx_slots() {
    if let Ok(mut slot) = win_start_toggle_tx_slot().lock() {
        *slot = None;
    }
    if let Ok(mut slot) = win_start_replay_tx_slot().lock() {
        *slot = None;
    }
}

fn handle_watched_kbd_ll_event(msg: u32, vk: u32, kb: &KBDLLHOOKSTRUCT) -> bool {
    if vk == VK_ESCAPE_CODE {
        if msg == WM_KEYUP || msg == WM_SYSKEYUP {
            note_replayed_key_up_if_matching(vk);
        }
        if ACTIVE_CTRL_SHIFT_ESC_HOOKS.load(Ordering::Acquire) > 0
            && evaluate_ctrl_shift_esc_event(msg, vk)
            && let Ok(guard) = ctrl_shift_esc_tx_slot().try_lock()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.try_send(());
            return true;
        }
        if is_win_held_for_chord_replay()
            && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
            && let SoloWinAction::ReplayWinAndKey {
                win_vk,
                session_gen,
            } = evaluate_solo_win_event(msg, vk, false, false, kb.time)
        {
            return enqueue_win_chord_replay(win_vk, session_gen, kb);
        }
        dispatch_stuck_synthetic_win_if_any(kb.time);
        return false;
    }
    if vk == VK_E_CODE {
        if msg == WM_KEYUP || msg == WM_SYSKEYUP {
            note_replayed_key_up_if_matching(vk);
        }
        dispatch_stuck_synthetic_win_if_any(kb.time);
        let win_held = is_win_held_back();
        if ACTIVE_WIN_E_HOOKS.load(Ordering::Acquire) > 0 {
            let (async_win, other) = query_async_win_and_other_mods();
            let effective_win = async_win || win_held;
            match evaluate_win_e_key_event(msg, vk, effective_win, other, kb.time) {
                WinEKeyAction::Suppress => return true,
                WinEKeyAction::TriggerAndSuppress => {
                    if win_held {
                        mark_solo_win_consumed();
                    }
                    let sent = win_e_tx_slot().try_lock().is_ok_and(|slot| {
                        slot.as_ref().is_some_and(|tx| tx.send(!win_held).is_ok())
                    });
                    if !sent {
                        reset_win_e_key_tracking();
                    }
                    return sent;
                }
                WinEKeyAction::PassThrough => {}
            }
        }
        if is_win_held_for_chord_replay()
            && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
            && let SoloWinAction::ReplayWinAndKey {
                win_vk,
                session_gen,
            } = evaluate_solo_win_event(msg, vk, false, false, kb.time)
        {
            return enqueue_win_chord_replay(win_vk, session_gen, kb);
        }
        return false;
    }
    if ACTIVE_WIN_E_HOOKS.load(Ordering::Acquire) > 0 {
        let _ = evaluate_win_e_key_event(msg, vk, false, false, kb.time);
    }
    if is_win_vk(vk) && ACTIVE_WIN_START_HOOKS.load(Ordering::Acquire) > 0 {
        let (async_win, other) = query_async_win_and_other_mods();
        return match evaluate_solo_win_event(msg, vk, async_win, other, kb.time) {
            SoloWinAction::PassThrough => {
                if crate::logger::is_debug_log_enabled() {
                    crate::log_info_fmt!(
                        "WinStartMenuHook PassThrough msg=0x{msg:x} vk=0x{vk:x} async_win={async_win} other_mods={other}"
                    );
                }
                false
            }
            SoloWinAction::Suppress => true,
            SoloWinAction::TriggerAndSuppress => {
                let _ = send_win_start_toggle();
                true
            }
            SoloWinAction::ReplayWinAndKey { .. } => false,
        };
    }
    false
}

/// Unified `WH_KEYBOARD_LL` callback shared by [`CtrlShiftEscHook`], [`WinEHotkeyHook`], and
/// [`WinStartMenuHook`].
///
/// Fast-path invariants:
/// - First line bypasses `LLKHF_INJECTED` so synthetic `SendInput` (replayed chord keys and
///   masked Start-menu suppressors) never re-enter.
/// - Never invokes `SendInput` synchronously inside the hook callback (all replay/unstick inputs
///   run asynchronously on the dispatch worker so hook latency stays sub-millisecond and re-entrancy
///   is impossible).
/// - Normal typing keys (`vk` not in `{VK_LWIN, VK_RWIN, 'E', VK_ESCAPE}`) when no `Win` press is
///   held back return immediately via `CallNextHookEx` with 1 atomic load, 0 syscalls, and 0 locks.
unsafe extern "system" fn shared_kbd_ll_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code < 0 || lparam.0 == 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    if (kb.flags.0 & LLKHF_INJECTED.0) != 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let vk = kb.vkCode;
    let msg = wparam.0 as u32;
    let renewal_overlap = KBD_RENEWAL_OVERLAP.load(Ordering::Relaxed);
    let event_sig = if renewal_overlap {
        let sig = pack_kbd_event_sig(msg, vk, kb.scanCode, kb.time);
        if sig != 0 && LAST_RENEWAL_EVENT_SIG.load(Ordering::Acquire) == sig {
            return if LAST_RENEWAL_SUPPRESSED.load(Ordering::Acquire) {
                LRESULT(1)
            } else {
                unsafe { CallNextHookEx(None, code, wparam, lparam) }
            };
        }
        sig
    } else {
        0
    };
    if !is_watched_kbd_ll_vk(vk) {
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if is_up {
            note_replayed_key_up_if_matching(vk);
        } else if is_down {
            clear_win_e_tracked_win_on_other_keydown();
            if is_win_held_for_chord_replay()
                && let SoloWinAction::ReplayWinAndKey {
                    win_vk,
                    session_gen,
                } = evaluate_solo_win_event(msg, vk, false, false, kb.time)
            {
                let suppress = enqueue_win_chord_replay(win_vk, session_gen, kb);
                if renewal_overlap && event_sig != 0 {
                    LAST_RENEWAL_SUPPRESSED.store(suppress, Ordering::Release);
                    LAST_RENEWAL_EVENT_SIG.store(event_sig, Ordering::Release);
                }
                return if suppress {
                    LRESULT(1)
                } else {
                    unsafe { CallNextHookEx(None, code, wparam, lparam) }
                };
            }
        }
        dispatch_stuck_synthetic_win_if_any(kb.time);
        if renewal_overlap && event_sig != 0 {
            LAST_RENEWAL_SUPPRESSED.store(false, Ordering::Release);
            LAST_RENEWAL_EVENT_SIG.store(event_sig, Ordering::Release);
        }
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }

    let suppress = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle_watched_kbd_ll_event(msg, vk, kb)
    }))
    .unwrap_or(false);

    if renewal_overlap && event_sig != 0 {
        LAST_RENEWAL_SUPPRESSED.store(suppress, Ordering::Release);
        LAST_RENEWAL_EVENT_SIG.store(event_sig, Ordering::Release);
    }

    if suppress {
        LRESULT(1)
    } else {
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

fn run_shared_kbd_ll_pump(ready_tx: SyncSender<Result<()>>) {
    // Elevate the low-level keyboard hook thread to time-critical priority so rapid Win+E bursts
    // (which spawn concurrent GPU/DX12 windows) never delay WH_KEYBOARD_LL past Windows'
    // LowLevelHooksTimeout and leak a keypress to explorer.exe.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    let tid = unsafe { GetCurrentThreadId() };
    let hook = match super::install_low_level_keyboard_hook(Some(shared_kbd_ll_proc)) {
        Ok(h) => h,
        Err(err) => {
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    let mut raw_hook = hook.0 as usize;
    SHARED_KBD_HOOK_HANDLE.store(raw_hook, Ordering::Release);
    SHARED_KBD_PUMP_TID.store(tid, Ordering::Release);
    let _ = ready_tx.send(Ok(()));

    use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, WM_TIMER};
    // Renew low-level hook periodically so Windows timeout detachment self-heals promptly.
    let timer = unsafe { SetTimer(None, 0, KBD_LL_RENEWAL_INTERVAL_MS, None) };
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if timer != 0 && msg.message == WM_TIMER && msg.wParam.0 == timer {
            if let Some(stuck_vk) = take_stuck_synthetic_win(None) {
                send_win_key_up(stuck_vk);
            }
            LAST_RENEWAL_EVENT_SIG.store(0, Ordering::Release);
            KBD_RENEWAL_OVERLAP.store(true, Ordering::Release);
            match super::install_low_level_keyboard_hook(Some(shared_kbd_ll_proc)) {
                Ok(next) => {
                    let new_raw = next.0 as usize;
                    if SHARED_KBD_HOOK_HANDLE
                        .compare_exchange(raw_hook, new_raw, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                    {
                        KBD_RENEWAL_OVERLAP.store(false, Ordering::Release);
                        unsafe {
                            let _ = UnhookWindowsHookEx(next);
                        }
                        break;
                    }
                    let _ = WIN_E_HOOK_HANDLE.compare_exchange(
                        raw_hook,
                        new_raw,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    );
                    unsafe {
                        let _ = UnhookWindowsHookEx(HHOOK(raw_hook as *mut c_void));
                    }
                    KBD_RENEWAL_OVERLAP.store(false, Ordering::Release);
                    raw_hook = new_raw;
                }
                Err(err) => {
                    KBD_RENEWAL_OVERLAP.store(false, Ordering::Release);
                    crate::log_warn(format!("WH_KEYBOARD_LL renewal failed: {err}"));
                }
            }
            continue;
        }
        unsafe {
            let _ = DispatchMessageW(&msg);
        }
    }
    if timer != 0 {
        unsafe {
            let _ = KillTimer(None, timer);
        }
    }
    if SHARED_KBD_HOOK_HANDLE
        .compare_exchange(raw_hook, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(raw_hook as *mut c_void));
        }
    }
    let _ = SHARED_KBD_PUMP_TID.compare_exchange(tid, 0, Ordering::AcqRel, Ordering::Acquire);
    let _ = WIN_E_HOOK_HANDLE.compare_exchange(raw_hook, 0, Ordering::AcqRel, Ordering::Acquire);
    let _ = WIN_E_PUMP_TID.compare_exchange(tid, 0, Ordering::AcqRel, Ordering::Acquire);
}

fn spawn_shared_kbd_ll_pump() -> Result<JoinHandle<()>> {
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);
    let join_handle = std::thread::Builder::new()
        .name("rune-shared-kbd-ll".to_owned())
        .spawn(move || run_shared_kbd_ll_pump(ready_tx))
        .map_err(|e| ShellWin32Error::InvalidState(format!("spawn rune-shared-kbd-ll: {e}")))?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(join_handle),
        Ok(Err(err)) => {
            let _ = join_handle.join();
            Err(err)
        }
        Err(_) => {
            let _ = join_handle.join();
            Err(ShellWin32Error::InvalidState(
                "rune-shared-kbd-ll exited before startup".into(),
            ))
        }
    }
}

fn acquire_shared_kbd_ll_pump(sync_win_e_slots: bool) -> Result<()> {
    let mut stale_thread: Option<JoinHandle<()>> = None;
    {
        let mut state = shared_kbd_pump_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let needs_spawn =
            state.pump_thread.is_none() || SHARED_KBD_HOOK_HANDLE.load(Ordering::Acquire) == 0;
        if needs_spawn {
            stale_thread = state.pump_thread.take();
        }
    }
    if let Some(handle) = stale_thread {
        let _ = handle.join();
    }

    let mut state = shared_kbd_pump_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if state.pump_thread.is_none() || SHARED_KBD_HOOK_HANDLE.load(Ordering::Acquire) == 0 {
        let handle = spawn_shared_kbd_ll_pump()?;
        state.pump_thread = Some(handle);
    }
    state.ref_count = state.ref_count.saturating_add(1);
    if sync_win_e_slots {
        WIN_E_HOOK_HANDLE.store(
            SHARED_KBD_HOOK_HANDLE.load(Ordering::Acquire),
            Ordering::Release,
        );
        WIN_E_PUMP_TID.store(
            SHARED_KBD_PUMP_TID.load(Ordering::Acquire),
            Ordering::Release,
        );
    }
    Ok(())
}

fn release_shared_kbd_ll_pump(clear_win_e_slots: bool) {
    let (tid_to_quit, thread_to_join) = {
        let mut state = shared_kbd_pump_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if clear_win_e_slots {
            WIN_E_HOOK_HANDLE.store(0, Ordering::Release);
            WIN_E_PUMP_TID.store(0, Ordering::Release);
        }
        state.ref_count = state.ref_count.saturating_sub(1);
        if state.ref_count == 0 {
            let tid = SHARED_KBD_PUMP_TID.swap(0, Ordering::AcqRel);
            (tid, state.pump_thread.take())
        } else {
            (0, None)
        }
    };
    if tid_to_quit != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid_to_quit, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    if let Some(handle) = thread_to_join {
        let _ = handle.join();
    }
}

fn spawn_kbd_worker(
    name: &str,
    on_trigger: impl Fn() + Send + 'static,
) -> Result<(SyncSender<()>, JoinHandle<()>)> {
    let (tx, rx) = mpsc::sync_channel::<()>(4);
    let handle = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            while rx.recv().is_ok() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&on_trigger));
            }
        })
        .map_err(|e| ShellWin32Error::InvalidState(format!("spawn {name}: {e}")))?;
    Ok((tx, handle))
}

/// Non-admin, fully reversible `WH_KEYBOARD_LL` hook intercepting `Ctrl+Shift+Esc`.
pub struct CtrlShiftEscHook {
    worker_tx: Option<SyncSender<()>>,
    worker_thread: Option<JoinHandle<()>>,
}

impl CtrlShiftEscHook {
    /// Starts the `Ctrl+Shift+Esc` low-level keyboard hook and async trigger worker.
    pub fn start<F: Fn() + Send + Sync + 'static>(on_trigger: F) -> Result<Self> {
        let (tx, worker_thread) = spawn_kbd_worker("rune-ctrl-shift-esc-worker", on_trigger)?;
        *ctrl_shift_esc_tx_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
        ACTIVE_CTRL_SHIFT_ESC_HOOKS.fetch_add(1, Ordering::AcqRel);
        if let Err(err) = acquire_shared_kbd_ll_pump(false) {
            if ACTIVE_CTRL_SHIFT_ESC_HOOKS.fetch_sub(1, Ordering::AcqRel) <= 1
                && let Ok(mut slot) = ctrl_shift_esc_tx_slot().lock()
            {
                *slot = None;
            }
            drop(tx);
            let handle = worker_thread;
            let _ = handle.join();
            return Err(err);
        }
        Ok(Self {
            worker_tx: Some(tx),
            worker_thread: Some(worker_thread),
        })
    }
}

impl Drop for CtrlShiftEscHook {
    fn drop(&mut self) {
        let prev = ACTIVE_CTRL_SHIFT_ESC_HOOKS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                Some(v.saturating_sub(1))
            })
            .unwrap_or(0);
        if prev <= 1
            && let Ok(mut slot) = ctrl_shift_esc_tx_slot().try_lock()
        {
            *slot = None;
        }
        release_shared_kbd_ll_pump(false);
        let _ = self.worker_tx.take();
        if let Some(handle) = self.worker_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Immediately and idempotently uninstalls any active [`WinEHotkeyHook`], [`WinStartMenuHook`],
/// and [`CtrlShiftEscHook`].
pub fn emergency_uninstall_win_e_hook() {
    WIN_E_HOOK_HANDLE.store(0, Ordering::Release);
    WIN_E_PUMP_TID.store(0, Ordering::Release);
    ACTIVE_WIN_E_HOOKS.store(0, Ordering::Release);
    ACTIVE_WIN_START_HOOKS.store(0, Ordering::Release);
    ACTIVE_CTRL_SHIFT_ESC_HOOKS.store(0, Ordering::Release);
    let raw_hook = SHARED_KBD_HOOK_HANDLE.swap(0, Ordering::AcqRel);
    if raw_hook != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(raw_hook as *mut c_void));
        }
    }
    let tid = SHARED_KBD_PUMP_TID.swap(0, Ordering::AcqRel);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    if let Ok(mut slot) = win_e_tx_slot().try_lock() {
        *slot = None;
    }
    if let Ok(mut slot) = win_start_toggle_tx_slot().try_lock() {
        *slot = None;
    }
    if let Ok(mut slot) = win_start_replay_tx_slot().try_lock() {
        *slot = None;
    }
    if let Ok(mut slot) = ctrl_shift_esc_tx_slot().try_lock() {
        *slot = None;
    }
    reset_win_e_key_tracking();
    reset_solo_win_tracking();
    release_synthetic_win_if_needed();
}

/// Reversible low-level keyboard hook (`WH_KEYBOARD_LL`) that intercepts `Win+E` before `explorer.exe`.
pub struct WinEHotkeyHook {
    dispatch_tx: Option<mpsc::Sender<bool>>,
    dispatch_thread: Option<JoinHandle<()>>,
}

impl WinEHotkeyHook {
    /// The last successful installation. Windows provides no query for silent removal.
    pub fn installed() -> bool {
        WIN_E_HOOK_HANDLE.load(Ordering::Acquire) != 0
            && SHARED_KBD_HOOK_HANDLE.load(Ordering::Acquire) != 0
            && ACTIVE_WIN_E_HOOKS.load(Ordering::Acquire) > 0
    }

    /// Installs the shared low-level keyboard hook and asynchronous `Win+E` dispatch thread.
    pub fn install(on_trigger: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        reset_win_e_key_tracking();
        // Only distinct presses reach this queue. A busy worker must never
        // cause the next shortcut to fall through to the Windows shell.
        let (tx, rx) = mpsc::channel::<bool>();
        let dispatch_thread = std::thread::Builder::new()
            .name("win-e-hotkey-dispatch".to_owned())
            .spawn(move || {
                while let Ok(needs_mask) = rx.recv() {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        // Return the hook's suppression result without waiting for SendInput.
                        if needs_mask {
                            send_start_menu_suppress_masked_key();
                        }
                        on_trigger();
                    }));
                }
            })
            .map_err(|e| {
                ShellWin32Error::InvalidState(format!("spawn win-e-hotkey-dispatch: {e}"))
            })?;
        *win_e_tx_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
        ACTIVE_WIN_E_HOOKS.fetch_add(1, Ordering::AcqRel);
        if let Err(err) = acquire_shared_kbd_ll_pump(true) {
            if ACTIVE_WIN_E_HOOKS.fetch_sub(1, Ordering::AcqRel) <= 1
                && let Ok(mut slot) = win_e_tx_slot().lock()
            {
                *slot = None;
            }
            drop(tx);
            let handle = dispatch_thread;
            let _ = handle.join();
            return Err(err);
        }
        Ok(Self {
            dispatch_tx: Some(tx),
            dispatch_thread: Some(dispatch_thread),
        })
    }
}

impl Drop for WinEHotkeyHook {
    fn drop(&mut self) {
        let prev = ACTIVE_WIN_E_HOOKS.load(Ordering::Acquire);
        if prev > 0 && ACTIVE_WIN_E_HOOKS.fetch_sub(1, Ordering::AcqRel) <= 1 {
            if let Ok(mut slot) = win_e_tx_slot().lock() {
                *slot = None;
            }
        } else if prev == 0
            && let Ok(mut slot) = win_e_tx_slot().lock()
        {
            *slot = None;
        }
        release_shared_kbd_ll_pump(true);
        let _ = self.dispatch_tx.take();
        if let Some(handle) = self.dispatch_thread.take() {
            let _ = handle.join();
        }
        reset_win_e_key_tracking();
    }
}

/// Reversible low-level keyboard hook (`WH_KEYBOARD_LL`) that intercepts solo `LWin`/`RWin` taps
/// to toggle the Nano Start Menu while leaving all `Win+<key>` system chords untouched.
pub struct WinStartMenuHook {
    toggle_tx: Option<mpsc::Sender<()>>,
    toggle_thread: Option<JoinHandle<()>>,
    replay_tx: Option<mpsc::Sender<ReplayWorkerCommand>>,
    replay_thread: Option<JoinHandle<()>>,
}

impl WinStartMenuHook {
    /// Returns `true` while the solo-`Win` low-level keyboard hook and shared pump are active.
    pub fn installed() -> bool {
        SHARED_KBD_HOOK_HANDLE.load(Ordering::Acquire) != 0
            && ACTIVE_WIN_START_HOOKS.load(Ordering::Acquire) > 0
    }

    /// Installs the shared low-level keyboard hook, a dedicated high-priority `SendInput` replay
    /// thread (never blocked by UI callbacks), and an asynchronous solo-`Win` toggle worker.
    pub fn install(on_trigger: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        reset_solo_win_tracking();
        let (toggle_tx, toggle_rx) = mpsc::channel::<()>();
        let toggle_thread = std::thread::Builder::new()
            .name("win-start-menu-toggle".to_owned())
            .spawn(move || {
                while toggle_rx.recv().is_ok() {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_trigger()));
                }
            })
            .map_err(|e| {
                ShellWin32Error::InvalidState(format!("spawn win-start-menu-toggle: {e}"))
            })?;
        let (replay_tx, replay_rx) = mpsc::channel::<ReplayWorkerCommand>();
        let replay_thread = match std::thread::Builder::new()
            .name("win-start-chord-replay".to_owned())
            .spawn(move || {
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                }
                while let Ok(cmd) = replay_rx.recv() {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match cmd {
                        ReplayWorkerCommand::ReplayWinAndKey {
                            session_gen,
                            win_vk,
                            key_vk,
                            scan_code,
                            extended,
                        } => send_replayed_win_and_key_down(
                            session_gen,
                            win_vk,
                            key_vk,
                            scan_code,
                            extended,
                        ),
                        ReplayWorkerCommand::ReleaseSyntheticWin(win_vk) => {
                            send_win_key_up(win_vk);
                        }
                    }));
                }
            }) {
            Ok(handle) => handle,
            Err(e) => {
                drop(toggle_tx);
                let handle = toggle_thread;
                let _ = handle.join();
                return Err(ShellWin32Error::InvalidState(format!(
                    "spawn win-start-chord-replay: {e}"
                )));
            }
        };
        *win_start_toggle_tx_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(toggle_tx.clone());
        *win_start_replay_tx_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(replay_tx.clone());
        ACTIVE_WIN_START_HOOKS.fetch_add(1, Ordering::AcqRel);
        if let Err(err) = acquire_shared_kbd_ll_pump(false) {
            if ACTIVE_WIN_START_HOOKS.fetch_sub(1, Ordering::AcqRel) <= 1 {
                if let Ok(mut slot) = win_start_toggle_tx_slot().lock() {
                    *slot = None;
                }
                if let Ok(mut slot) = win_start_replay_tx_slot().lock() {
                    *slot = None;
                }
            }
            drop(toggle_tx);
            drop(replay_tx);
            for handle in [toggle_thread, replay_thread] {
                let _ = handle.join();
            }
            return Err(err);
        }
        Ok(Self {
            toggle_tx: Some(toggle_tx),
            toggle_thread: Some(toggle_thread),
            replay_tx: Some(replay_tx),
            replay_thread: Some(replay_thread),
        })
    }
}

impl Drop for WinStartMenuHook {
    fn drop(&mut self) {
        let prev = ACTIVE_WIN_START_HOOKS.load(Ordering::Acquire);
        if prev == 0 || ACTIVE_WIN_START_HOOKS.fetch_sub(1, Ordering::AcqRel) <= 1 {
            clear_win_start_tx_slots();
        }
        release_shared_kbd_ll_pump(false);
        let _ = self.toggle_tx.take();
        let _ = self.replay_tx.take();
        if let Some(handle) = self.replay_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.toggle_thread.take() {
            let _ = handle.join();
        }
        reset_solo_win_tracking();
        release_synthetic_win_if_needed();
    }
}

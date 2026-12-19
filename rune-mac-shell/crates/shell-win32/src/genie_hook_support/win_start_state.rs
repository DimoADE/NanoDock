//! Deferred-`Win`-down state machine and chord-replay helper for solo `LWin`/`RWin` Start Menu
//! interception (`WinStartMenuHook`), sharing the unified `WH_KEYBOARD_LL` pump in `win_e_state.rs`.
//!
//! Design:
//! - On a clean physical `LWin`/`RWin` press (no `Ctrl`/`Alt`/`Shift` already down), we suppress
//!   `Win` DOWN (`LRESULT(1)`) so `win32k` / Explorer / `StartMenuExperienceHost` never see a solo
//!   `Win` press and can never pop open the native Windows Start Menu.
//! - On physical `Win` UP: if no other key was pressed (and hold duration <= `SOLO_WIN_MAX_HOLD_MS`),
//!   we suppress `Win` UP and toggle the Nano Start Menu with zero synthetic `SendInput`.
//! - If our own `Win+E` hook consumes the chord while `Win` is held back, we mark the hold consumed
//!   and keep suppressing `Win` UP (neither native Explorer nor native Start Menu ever sees a key).
//! - If any other key `K` is pressed while `Win` is held back (`Win+D`, `Win+R`, `Win+Tab`,
//!   `Win+Shift+S`, `Win+Arrow`, `Win+X`, etc.), we atomically inject `[Win DOWN, K DOWN]` via
//!   `SendInput` (preserving hardware scan code and `LLKHF_EXTENDED`) and suppress the raw `K DOWN`,
//!   guaranteeing exact kernel ordering `[Win DOWN -> K DOWN]`, then pass through all subsequent
//!   chord keys and the final physical `Win` UP natively.

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Unassigned valid virtual key (`0xE8`, AutoHotkey `#MenuMaskKey vkE8`) used only by standalone
/// `Win+E` when `WinStartMenuHook` is disabled and physical `Win` DOWN passed through to Windows.
pub(super) const VK_MASKED_START_SUPPRESS: u16 = 0xE8;
const NANO_WIN_REPLAY_EXTRA_INFO: usize = 0x4E44_5752;
/// Maximum duration a solo `Win` key press may be held and still count as a Start Menu tap.
const SOLO_WIN_MAX_HOLD_MS: u32 = 1_200;
/// Maximum duration a held-back `Win` press without a `Win UP` may still convert a subsequent
/// non-`Win` keypress into a replayed `Win+<key>` chord. Beyond this ceiling, the missing `Win UP`
/// is assumed dropped (e.g. UAC / elevated focus / secure desktop) so normal typing never injects
/// a phantom `Win DOWN`.
const SOLO_WIN_CHORD_MAX_WAIT_MS: u32 = 2_000;
/// Ceiling after which a forwarded `Win` hold without a key-up (e.g. swallowed by Winlogon
/// `Win+L` or an elevated window) is treated as stale and self-heals automatically.
const SOLO_WIN_STALE_HOLD_MS: u32 = 4_000;

static PENDING_WIN_VK: AtomicU32 = AtomicU32::new(0);
static PENDING_WIN_GEN: AtomicU64 = AtomicU64::new(0);
static NEXT_WIN_GEN: AtomicU64 = AtomicU64::new(1);
static WIN_FORWARDED: AtomicBool = AtomicBool::new(false);
static WIN_CHORD_CONSUMED: AtomicBool = AtomicBool::new(false);
static WIN_DOWN_AT: AtomicU32 = AtomicU32::new(0);

/// Monotonic session generation whose physical `Win UP` (or teardown reset) has already occurred.
/// Synchronized with [`SYNTHETIC_WIN_SENT_GEN`] via `Ordering::SeqCst` (Dekker interlock) so a
/// physical `Win UP` arriving on the `TIME_CRITICAL` hook thread and a `SendInput([Win DOWN, K])`
/// running on the replay worker can never race and leave `Win` stuck down in the Windows kernel.
static WIN_RELEASED_GEN: AtomicU64 = AtomicU64::new(0);
/// Session generation for which the replay worker has completed `SendInput([Win DOWN, K DOWN])`.
static SYNTHETIC_WIN_SENT_GEN: AtomicU64 = AtomicU64::new(0);
/// Virtual key of the chord partner `K` replayed in the current session, paired with
/// [`REPLAY_KEY_UP_GEN`] so a fast physical `K UP` (including `Ctrl`/`Alt`/`Shift` in 3-key chords)
/// arriving before/during replay is never dropped and can never leave `K` stuck down.
static REPLAY_KEY_VK: AtomicU32 = AtomicU32::new(0);
static REPLAY_KEY_UP_GEN: AtomicU64 = AtomicU64::new(0);
/// Tracks a live unclosed synthetic `VK_LWIN`/`VK_RWIN` DOWN injected via `SendInput` for a
/// replayed `Win+<key>` chord so teardown, stale-hold recovery, or lost `KEYUP` across UAC/secure
/// desktops can never leave `Win` stuck down in the Windows kernel.
static SYNTHETIC_WIN_DOWN_VK: AtomicU32 = AtomicU32::new(0);
static SYNTHETIC_WIN_DOWN_AT: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplayWorkerCommand {
    ReplayWinAndKey {
        session_gen: u64,
        win_vk: u16,
        key_vk: u16,
        scan_code: u16,
        extended: bool,
    },
    ReleaseSyntheticWin(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SoloWinAction {
    /// Let the raw event continue via `CallNextHookEx`.
    PassThrough,
    /// Swallow the raw event (`LRESULT(1)`) without triggering Start Menu.
    Suppress,
    /// Swallow the raw `Win` key-up (`LRESULT(1)`) and toggle Nano Start Menu.
    TriggerAndSuppress,
    /// A system chord key `K` arrived while `win_vk` was held back: atomically inject
    /// `[win_vk DOWN, K DOWN]` for `session_gen` and return `LRESULT(1)` for the raw `K DOWN`.
    ReplayWinAndKey { win_vk: u16, session_gen: u64 },
}

pub(super) fn reset_solo_win_tracking() {
    let session_gen = PENDING_WIN_GEN.swap(0, Ordering::SeqCst);
    if session_gen != 0 {
        advance_atomic_max(&WIN_RELEASED_GEN, session_gen);
    }
    PENDING_WIN_VK.store(0, Ordering::Release);
    WIN_FORWARDED.store(false, Ordering::Release);
    WIN_CHORD_CONSUMED.store(false, Ordering::Release);
    WIN_DOWN_AT.store(0, Ordering::Release);
    REPLAY_KEY_VK.store(0, Ordering::Release);
}

#[inline]
fn advance_atomic_max(slot: &AtomicU64, target: u64) {
    let _ = slot.fetch_max(target, Ordering::SeqCst);
}

#[inline]
fn now_tick_ms() -> u32 {
    unsafe { GetTickCount() }
}

#[inline]
pub(super) fn note_replayed_key_up_if_matching(vk_code: u32) {
    let tracked_key = REPLAY_KEY_VK.load(Ordering::Relaxed);
    if tracked_key != 0 && tracked_key == vk_code {
        let session_gen = PENDING_WIN_GEN.load(Ordering::Acquire);
        let effective_gen = if session_gen != 0 {
            session_gen
        } else {
            WIN_RELEASED_GEN.load(Ordering::Acquire)
        };
        if effective_gen != 0 {
            advance_atomic_max(&REPLAY_KEY_UP_GEN, effective_gen);
        }
    }
}

/// Checks whether a previously injected synthetic `Win` key (`VK_LWIN`/`VK_RWIN`) is orphaned
/// (session already ended) or stale (forwarded hold exceeded `SOLO_WIN_STALE_HOLD_MS` without a
/// physical `Win UP`, e.g. swallowed by UAC/elevated window/secure desktop).
///
/// Fast path when no synthetic `Win` is outstanding: 1 atomic load, 0 syscalls.
#[inline]
pub(super) fn take_stuck_synthetic_win(now_ms: Option<u32>) -> Option<u16> {
    let vk = SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire);
    if vk == 0 {
        return None;
    }
    let pending = PENDING_WIN_VK.load(Ordering::Acquire);
    if pending == 0 {
        let taken = SYNTHETIC_WIN_DOWN_VK.swap(0, Ordering::SeqCst);
        return (taken != 0).then_some(taken as u16);
    }
    if WIN_FORWARDED.load(Ordering::Acquire) {
        let now = now_ms.unwrap_or_else(now_tick_ms);
        let since = SYNTHETIC_WIN_DOWN_AT.load(Ordering::Acquire);
        if now.wrapping_sub(since) > SOLO_WIN_STALE_HOLD_MS {
            reset_solo_win_tracking();
            let taken = SYNTHETIC_WIN_DOWN_VK.swap(0, Ordering::SeqCst);
            return (taken != 0).then_some(taken as u16);
        }
    }
    None
}

/// Restores `SYNTHETIC_WIN_DOWN_VK` if enqueueing a release command failed so it is never lost.
#[inline]
pub(super) fn restore_synthetic_win_if_empty(win_vk: u16) {
    let _ = SYNTHETIC_WIN_DOWN_VK.compare_exchange(
        0,
        u32::from(win_vk),
        Ordering::SeqCst,
        Ordering::Relaxed,
    );
}

/// Synchronously injects `KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY` for any outstanding synthetic
/// `Win` press. Must ONLY be called outside `WH_KEYBOARD_LL` (dispatch worker / `Drop` / teardown).
pub(super) fn release_synthetic_win_if_needed() {
    let vk = SYNTHETIC_WIN_DOWN_VK.swap(0, Ordering::SeqCst);
    if vk != 0 {
        send_win_key_up(vk as u16);
    }
}

pub(super) fn send_win_key_up(win_vk: u16) {
    let win_scan = unsafe { MapVirtualKeyW(u32::from(win_vk), MAPVK_VK_TO_VSC) } as u16;
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(win_vk),
                wScan: win_scan,
                dwFlags: KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: NANO_WIN_REPLAY_EXTRA_INFO,
            },
        },
    };
    unsafe {
        let _ = SendInput(&[input], size_of::<INPUT>() as i32);
    }
}

/// Returns `true` while a physical `LWin`/`RWin` press is currently suppressed (held back from
/// Windows) awaiting either release (solo tap) or a chord partner key, and has NOT already been
/// consumed by an internal shortcut (e.g. `Win+E`).
#[inline]
pub(super) fn is_win_held_back() -> bool {
    PENDING_WIN_VK.load(Ordering::Acquire) != 0 && !WIN_FORWARDED.load(Ordering::Acquire)
}

/// Returns `true` when a held-back `Win` press is eligible to replay `[Win DOWN, K DOWN]` on a
/// non-`Win` chord partner key.
#[inline]
pub(super) fn is_win_held_for_chord_replay() -> bool {
    PENDING_WIN_VK.load(Ordering::Acquire) != 0
        && !WIN_FORWARDED.load(Ordering::Acquire)
        && !WIN_CHORD_CONSUMED.load(Ordering::Acquire)
}

/// Marks a currently held-back `Win` press as consumed by an internal intercepted chord (e.g.
/// `Win+E` -> NanoFiles) so releasing `Win` will be suppressed without toggling Start Menu and
/// subsequent typing can never replay a phantom `Win DOWN`.
#[inline]
pub(super) fn mark_solo_win_consumed() {
    if PENDING_WIN_VK.load(Ordering::Acquire) != 0 {
        WIN_CHORD_CONSUMED.store(true, Ordering::Release);
    }
}

#[inline]
pub(super) fn is_win_vk(vk_code: u32) -> bool {
    vk_code == u32::from(VK_LWIN.0) || vk_code == u32::from(VK_RWIN.0)
}

/// Returns `true` for non-chord sentinel / IME virtual keys (`0x00`, `0x15..=0x1F` IME control
/// transitions, `VK_PROCESSKEY = 0xE5`, `VK_PACKET = 0xE7`, `VK_MASKED_START_SUPPRESS = 0xE8`,
/// `0xFF`) that must never cause a held `Win` press to replay `[Win DOWN, K DOWN]` and leak a
/// native Start Menu open on `Win UP`.
#[inline]
pub(super) fn is_ignored_non_chord_vk(vk_code: u32) -> bool {
    matches!(
        vk_code,
        0x00 | 0x15..=0x1F | 0xE5 | 0xE7 | 0xFF
    ) || vk_code == u32::from(VK_MASKED_START_SUPPRESS)
}

/// Evaluates a raw non-injected `WH_KEYBOARD_LL` event under deferred-`Win`-down interception.
pub(super) fn evaluate_solo_win_event(
    msg: u32,
    vk_code: u32,
    async_win_down: bool,
    async_other_mods_down: bool,
    timestamp: u32,
) -> SoloWinAction {
    if is_ignored_non_chord_vk(vk_code) {
        return SoloWinAction::PassThrough;
    }
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if !is_win_vk(vk_code) {
        if is_up {
            note_replayed_key_up_if_matching(vk_code);
            return SoloWinAction::PassThrough;
        }
        let pending = PENDING_WIN_VK.load(Ordering::Acquire);
        if pending == 0 || WIN_FORWARDED.load(Ordering::Acquire) {
            return SoloWinAction::PassThrough;
        }
        let down_at = WIN_DOWN_AT.load(Ordering::Acquire);
        if timestamp.wrapping_sub(down_at) > SOLO_WIN_CHORD_MAX_WAIT_MS {
            // Physical `Win UP` was missed (e.g. UAC / elevated focus / secure desktop). Self-heal
            // immediately so normal typing never injects a zombie `Win DOWN`.
            reset_solo_win_tracking();
            return SoloWinAction::PassThrough;
        }
        if WIN_CHORD_CONSUMED.load(Ordering::Acquire) {
            // An internal shortcut (e.g. `Win+E`) already consumed this hold; never replay a
            // synthetic `Win DOWN` for subsequent keys.
            return SoloWinAction::PassThrough;
        }
        if is_down {
            let session_gen = PENDING_WIN_GEN.load(Ordering::Acquire);
            REPLAY_KEY_VK.store(vk_code, Ordering::Release);
            WIN_FORWARDED.store(true, Ordering::Release);
            return SoloWinAction::ReplayWinAndKey {
                win_vk: pending as u16,
                session_gen,
            };
        }
        return SoloWinAction::PassThrough;
    }

    if is_down {
        let current = PENDING_WIN_VK.load(Ordering::Acquire);
        let down_at = WIN_DOWN_AT.load(Ordering::Acquire);
        let forwarded = WIN_FORWARDED.load(Ordering::Acquire);
        let stale = current != 0
            && (timestamp.wrapping_sub(down_at) > SOLO_WIN_STALE_HOLD_MS
                || (forwarded && !async_win_down));

        if current == 0 || stale {
            let had_orphaned_synthetic = SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire) != 0;
            if stale {
                reset_solo_win_tracking();
            }
            // If a previously injected synthetic `Win DOWN` lost its physical `KEYUP` (or Windows'
            // async key table already reports `Win` stuck down before this physical press), pass
            // this physical tap straight through so Windows receives the physical `KEYUP` and
            // unsticks the keyboard immediately.
            if had_orphaned_synthetic || async_win_down {
                SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
                return SoloWinAction::PassThrough;
            }
            // If Ctrl/Alt/Shift is already held (e.g. Ctrl+Win+Left virtual desktop switch),
            // do not hold back Win at all so the system chord stays 100% physical.
            if async_other_mods_down {
                return SoloWinAction::PassThrough;
            }
            let session_gen = NEXT_WIN_GEN.fetch_add(1, Ordering::SeqCst);
            PENDING_WIN_GEN.store(session_gen, Ordering::SeqCst);
            PENDING_WIN_VK.store(vk_code, Ordering::Release);
            WIN_FORWARDED.store(false, Ordering::Release);
            WIN_CHORD_CONSUMED.store(false, Ordering::Release);
            WIN_DOWN_AT.store(timestamp, Ordering::Release);
            REPLAY_KEY_VK.store(0, Ordering::Release);
            return SoloWinAction::Suppress;
        }

        if current == vk_code {
            // Auto-repeat of the held Win key: keep suppressing if held back, else pass through.
            return if forwarded {
                SoloWinAction::PassThrough
            } else {
                SoloWinAction::Suppress
            };
        }

        // Opposite Win key pressed while first Win key is held: not a solo tap.
        WIN_CHORD_CONSUMED.store(true, Ordering::Release);
        return if forwarded {
            SoloWinAction::PassThrough
        } else {
            SoloWinAction::Suppress
        };
    }

    if !is_up {
        return SoloWinAction::PassThrough;
    }

    let pending = PENDING_WIN_VK.load(Ordering::Acquire);
    if pending == 0 {
        if SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire) == vk_code
            && SYNTHETIC_WIN_SENT_GEN.load(Ordering::SeqCst)
                >= WIN_RELEASED_GEN.load(Ordering::SeqCst)
        {
            SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
        }
        return SoloWinAction::PassThrough;
    }
    if pending != vk_code {
        return if WIN_FORWARDED.load(Ordering::Acquire) {
            SoloWinAction::PassThrough
        } else {
            SoloWinAction::Suppress
        };
    }

    let session_gen = PENDING_WIN_GEN.load(Ordering::SeqCst);
    let forwarded = WIN_FORWARDED.load(Ordering::Acquire);
    let consumed = WIN_CHORD_CONSUMED.load(Ordering::Acquire);
    let down_at = WIN_DOWN_AT.load(Ordering::Acquire);
    // Publish `WIN_RELEASED_GEN` BEFORE reading `SYNTHETIC_WIN_SENT_GEN` (Dekker interlock).
    if session_gen != 0 {
        advance_atomic_max(&WIN_RELEASED_GEN, session_gen);
    }
    PENDING_WIN_GEN.store(0, Ordering::SeqCst);
    PENDING_WIN_VK.store(0, Ordering::Release);
    WIN_FORWARDED.store(false, Ordering::Release);
    WIN_CHORD_CONSUMED.store(false, Ordering::Release);
    WIN_DOWN_AT.store(0, Ordering::Release);
    REPLAY_KEY_VK.store(0, Ordering::Release);

    if forwarded {
        // Only clear `SYNTHETIC_WIN_DOWN_VK` if the replay worker already finished `SendInput`
        // before this physical `Win UP` passed through. Otherwise the worker is guaranteed by the
        // `SeqCst` interlock to see `WIN_RELEASED_GEN >= session_gen` and emit `Win UP` itself.
        if session_gen != 0 && SYNTHETIC_WIN_SENT_GEN.load(Ordering::SeqCst) >= session_gen {
            SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
        }
        return SoloWinAction::PassThrough;
    }
    if consumed || async_other_mods_down || timestamp.wrapping_sub(down_at) > SOLO_WIN_MAX_HOLD_MS {
        return SoloWinAction::Suppress;
    }
    SoloWinAction::TriggerAndSuppress
}

/// Pure decision helper describing the exact `SendInput` sequence for a replayed `Win+<key>` chord.
/// Separated from `SendInput` so every race interleaving is unit-testable without injecting real
/// OS keystrokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplayStrategy {
    /// Emit `[Win DOWN, key DOWN, key UP, Win UP]` atomically (never leaves either key stuck).
    AtomicTapBoth,
    /// Emit `[Win DOWN, key DOWN]` and leave `Win` held until physical `Win UP` (or post-send
    /// Dekker interlock cleanup).
    HoldWinAndKey,
}

#[inline]
fn decide_initial_replay_strategy(session_gen: u64, key_vk: u16) -> ReplayStrategy {
    if key_vk == b'L' as u16 || WIN_RELEASED_GEN.load(Ordering::SeqCst) >= session_gen {
        ReplayStrategy::AtomicTapBoth
    } else {
        ReplayStrategy::HoldWinAndKey
    }
}

/// Atomically injects `[win_vk DOWN, key DOWN]` (and `[key UP, win_vk UP]` when required) on the
/// dedicated high-priority replay thread — strictly outside `WH_KEYBOARD_LL` and synchronized with
/// physical `Win UP` / `key UP` via a `SeqCst` Dekker interlock so neither `Win` nor `Ctrl`/`Alt`/
/// `Shift`/letters can ever stick down in the Windows kernel.
pub(super) fn send_replayed_win_and_key_down(
    session_gen: u64,
    win_vk: u16,
    key_vk: u16,
    scan_code: u16,
    extended: bool,
) {
    let win_scan = unsafe { MapVirtualKeyW(u32::from(win_vk), MAPVK_VK_TO_VSC) } as u16;
    let key_flags = if extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    let make = |vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: NANO_WIN_REPLAY_EXTRA_INFO,
            },
        },
    };

    if decide_initial_replay_strategy(session_gen, key_vk) == ReplayStrategy::AtomicTapBoth {
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
        advance_atomic_max(&SYNTHETIC_WIN_SENT_GEN, session_gen);
        let inputs = [
            make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY),
            make(key_vk, scan_code, key_flags),
            make(key_vk, scan_code, key_flags | KEYEVENTF_KEYUP),
            make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ];
        unsafe {
            let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
        }
        return;
    }

    SYNTHETIC_WIN_DOWN_AT.store(now_tick_ms(), Ordering::Release);
    SYNTHETIC_WIN_DOWN_VK.store(u32::from(win_vk), Ordering::SeqCst);
    // Re-check after publishing `SYNTHETIC_WIN_DOWN_VK` in case physical `Win UP` arrived first.
    if WIN_RELEASED_GEN.load(Ordering::SeqCst) >= session_gen {
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
        advance_atomic_max(&SYNTHETIC_WIN_SENT_GEN, session_gen);
        let inputs = [
            make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY),
            make(key_vk, scan_code, key_flags),
            make(key_vk, scan_code, key_flags | KEYEVENTF_KEYUP),
            make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ];
        unsafe {
            let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
        }
        return;
    }

    let inputs = [
        make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY),
        make(key_vk, scan_code, key_flags),
    ];
    unsafe {
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
    // Publish `SYNTHETIC_WIN_SENT_GEN` BEFORE re-reading `WIN_RELEASED_GEN` (Dekker interlock).
    advance_atomic_max(&SYNTHETIC_WIN_SENT_GEN, session_gen);

    let win_released = WIN_RELEASED_GEN.load(Ordering::SeqCst) >= session_gen;
    let key_released = REPLAY_KEY_UP_GEN.load(Ordering::SeqCst) >= session_gen;
    if win_released {
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
        if key_released {
            let cleanup = [
                make(key_vk, scan_code, key_flags | KEYEVENTF_KEYUP),
                make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
            ];
            unsafe {
                let _ = SendInput(&cleanup, size_of::<INPUT>() as i32);
            }
        } else {
            send_win_key_up(win_vk);
        }
    } else if key_released {
        // Physical `K UP` happened before `SendInput` delivered `K DOWN` -> close `K` immediately
        // so modifiers (`Ctrl`/`Alt`/`Shift`) or letters never stick down.
        let key_up = [make(key_vk, scan_code, key_flags | KEYEVENTF_KEYUP)];
        unsafe {
            let _ = SendInput(&key_up, size_of::<INPUT>() as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static STATE_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn clear_all_state_for_test() {
        reset_solo_win_tracking();
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::SeqCst);
        SYNTHETIC_WIN_DOWN_AT.store(0, Ordering::SeqCst);
        let cur = NEXT_WIN_GEN.load(Ordering::SeqCst);
        WIN_RELEASED_GEN.store(cur.saturating_sub(1), Ordering::SeqCst);
        SYNTHETIC_WIN_SENT_GEN.store(cur.saturating_sub(1), Ordering::SeqCst);
        REPLAY_KEY_UP_GEN.store(0, Ordering::SeqCst);
    }

    #[test]
    fn solo_lwin_tap_suppresses_both_down_and_up_and_triggers_repeatedly() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000), SoloWinAction::Suppress);
        assert!(is_win_held_back());
        // Auto-repeat while held stays suppressed and preserves original down timestamp.
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1400), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 1500), SoloWinAction::TriggerAndSuppress);
        assert!(!is_win_held_back());

        // Immediate second tap (e.g. closing Nano Start Menu) works identically.
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1800), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 1860), SoloWinAction::TriggerAndSuppress);
    }

    #[test]
    fn win_chord_replays_win_and_key_then_passes_subsequent_keys_and_win_up() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 2000), SoloWinAction::Suppress);
        let action = evaluate_solo_win_event(WM_KEYDOWN, b'D' as u32, false, false, 2050);
        let SoloWinAction::ReplayWinAndKey { win_vk, session_gen } = action else {
            panic!("expected ReplayWinAndKey, got {action:?}");
        };
        assert_eq!(win_vk, VK_LWIN.0);
        assert!(session_gen > 0);
        assert!(!is_win_held_back());
        assert_eq!(decide_initial_replay_strategy(session_gen, b'D' as u16), ReplayStrategy::HoldWinAndKey);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, b'D' as u32, true, false, 2080), SoloWinAction::PassThrough);
        assert_eq!(REPLAY_KEY_UP_GEN.load(Ordering::SeqCst), session_gen);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, true, false, 2120), SoloWinAction::PassThrough);
        assert_eq!(WIN_RELEASED_GEN.load(Ordering::SeqCst), session_gen);
    }

    #[test]
    fn fast_win_up_before_replay_worker_forces_atomic_tap_both_never_sticks_modifiers() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 2000), SoloWinAction::Suppress);
        let SoloWinAction::ReplayWinAndKey { session_gen, .. } =
            evaluate_solo_win_event(WM_KEYDOWN, 0xA0, false, false, 2020)
        else { panic!("expected ReplayWinAndKey for Shift"); };
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 2030), SoloWinAction::PassThrough);
        assert_eq!(decide_initial_replay_strategy(session_gen, 0xA0), ReplayStrategy::AtomicTapBoth);
    }

    #[test]
    fn win_e_consumed_and_stale_holds_never_inject_phantom_win_down() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 3000), SoloWinAction::Suppress);
        mark_solo_win_consumed();
        assert!(!is_win_held_for_chord_replay());
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, b'A' as u32, false, false, 3050), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 3150), SoloWinAction::Suppress);
        assert!(!is_win_held_back());

        // Dropped `Win UP` self-heals on next typed letter past `SOLO_WIN_CHORD_MAX_WAIT_MS`.
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000), SoloWinAction::Suppress);
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, b'R' as u32, false, false, 1000 + SOLO_WIN_CHORD_MAX_WAIT_MS + 10),
            SoloWinAction::PassThrough
        );
        assert!(!is_win_held_back());
    }

    #[test]
    fn stuck_forwarded_synthetic_win_recovers_even_while_pending_win_vk_is_nonzero() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000), SoloWinAction::Suppress);
        assert!(matches!(evaluate_solo_win_event(WM_KEYDOWN, b'D' as u32, false, false, 1020), SoloWinAction::ReplayWinAndKey { .. }));
        SYNTHETIC_WIN_DOWN_VK.store(lwin, Ordering::SeqCst);
        SYNTHETIC_WIN_DOWN_AT.store(1020, Ordering::Release);
        assert_eq!(take_stuck_synthetic_win(Some(1500)), None);
        assert_eq!(take_stuck_synthetic_win(Some(1020 + SOLO_WIN_STALE_HOLD_MS + 1)), Some(VK_LWIN.0));
        assert_eq!(PENDING_WIN_VK.load(Ordering::Acquire), 0);
        assert_eq!(SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire), 0);
    }

    #[test]
    fn kernel_stuck_async_win_down_unstick_and_orphaned_synthetic_win() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);
        // Even with SYNTHETIC_WIN_DOWN_VK == 0, async_win_down=true passes physical tap through.
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, true, false, 9000), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 9050), SoloWinAction::PassThrough);
        SYNTHETIC_WIN_DOWN_VK.store(lwin, Ordering::Release);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, true, false, 9100), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 9150), SoloWinAction::PassThrough);
        assert_eq!(SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire), 0);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 9200), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 9260), SoloWinAction::TriggerAndSuppress);
    }

    #[test]
    fn stale_forwarded_hold_recovers_after_win_l_swallows_keyup() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000), SoloWinAction::Suppress);
        assert!(matches!(
            evaluate_solo_win_event(WM_KEYDOWN, b'L' as u32, false, false, 1040),
            SoloWinAction::ReplayWinAndKey { win_vk, .. } if win_vk == VK_LWIN.0
        ));
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 5000), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 5080), SoloWinAction::TriggerAndSuppress);
    }

    #[test]
    fn preheld_modifier_passes_through_and_long_hold_suppresses_without_trigger() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let rwin = u32::from(VK_RWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, rwin, false, true, 3000), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, rwin, true, true, 3100), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, rwin, false, false, 5000), SoloWinAction::Suppress);
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, rwin, false, false, 5000 + SOLO_WIN_MAX_HOLD_MS + 1),
            SoloWinAction::Suppress
        );
    }

    #[test]
    fn ime_and_sentinel_vks_never_replay_win_or_leak_native_start_menu() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all_state_for_test();
        let lwin = u32::from(VK_LWIN.0);
        let ignored = [0x00, 0x15, 0x16, 0x19, 0x1A, 0x1C, 0x1D, 0x1F, 0xE5, 0xE7, u32::from(VK_MASKED_START_SUPPRESS), 0xFF];

        for ignored_vk in ignored {
            assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 7000), SoloWinAction::Suppress);
            assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, ignored_vk, false, false, 7020), SoloWinAction::PassThrough);
            assert!(is_win_held_back());
            assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 7050), SoloWinAction::TriggerAndSuppress);
        }
    }
}

//! Out-of-process `WH_KEYBOARD_LL` relay (`--win-key-relay <parent_pid>`) for solo `Win` Start
//! Menu toggling.
//!
//! On Windows 11 builds where an in-process `WH_KEYBOARD_LL` hook can be bypassed while its own
//! focusable overlay (`Rune Apps Launcher`) holds foreground focus, hosting a lightweight headless
//! relay in a separate process (which never owns any foreground window) guarantees:
//! 1. The relay sits cleanly in the `WH_KEYBOARD_LL` chain ahead of `NanoDock`'s foreground window.
//! 2. While `NanoCenter` is open (`start_menu_open == 1` in lock-free shared memory), the relay
//!    directly swallows both physical `Win DOWN` and its matching `Win UP` (`LRESULT(1)`) with
//!    **zero `SendInput`** and signals the parent to close `NanoCenter` via a Win32 event.
//! 3. While `NanoCenter` is closed (`start_menu_open == 0`), the relay returns `CallNextHookEx`
//!    immediately (`< 1 µs`, zero allocations, zero `SendInput`) so all native `Win+<key>` chords
//!    (`Win+D`, `Win+R`, `Win+L`, `Win+Tab`, `Win+Shift+S`, `Win+Arrow`, `Win+E`, `Win+X`) remain
//!    100% hardware-native with zero stuck modifiers.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateEventW, CreateProcessW, EVENT_MODIFY_STATE, GetCurrentProcessId,
    GetCurrentThread, GetCurrentThreadId, INFINITE, OpenEventW, PROCESS_INFORMATION,
    PROCESS_SYNCHRONIZE, STARTUPINFOW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, SetThreadPriority,
    THREAD_PRIORITY_TIME_CRITICAL, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, KillTimer,
    LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
    UnhookWindowsHookEx, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};
use windows::core::{HSTRING, PWSTR};

use super::win_start_state::{
    CLOSE_PENDING_SWALLOW_MS, MASK_IN_FLIGHT_MAX_MS, OPEN_PENDING_SWALLOW_MS,
    is_ignored_non_chord_vk, is_start_menu_open_state, is_win_vk, send_masked_win_key_up,
};
use crate::raii::OwnedHandle;

/// CLI flag used to launch the headless out-of-process `WH_KEYBOARD_LL` relay child.
pub const WIN_KEY_RELAY_FLAG: &str = "--win-key-relay";

const RELAY_SHM_MAGIC: u32 = 0x4E44_5752; // "NDWR"
const RELAY_SOLO_MAX_HOLD_MS: u32 = 1_200;
const RELAY_REPEAT_MAX_GAP_MS: u32 = 900;
const RELAY_RENEWAL_INTERVAL_MS: u32 = 20_000;
const RELAY_MOD_STALE_RECONCILE_MS: u32 = 1_500;

const MOD_LSHIFT: u8 = 1 << 0;
const MOD_RSHIFT: u8 = 1 << 1;
const MOD_LCTRL: u8 = 1 << 2;
const MOD_RCTRL: u8 = 1 << 3;
const MOD_LALT: u8 = 1 << 4;
const MOD_RALT: u8 = 1 << 5;

#[repr(C)]
struct WinStartRelayShm {
    magic: u32,
    start_menu_open: AtomicU32,
    open_pending_active: AtomicU32,
    open_pending_at_ms: AtomicU32,
    close_pending_active: AtomicU32,
    close_pending_at_ms: AtomicU32,
    mask_in_flight: AtomicU32,
    mask_in_flight_at_ms: AtomicU32,
}

struct MappedRelayView(MEMORY_MAPPED_VIEW_ADDRESS);
unsafe impl Send for MappedRelayView {}
unsafe impl Sync for MappedRelayView {}

impl Drop for MappedRelayView {
    fn drop(&mut self) {
        if !self.0.Value.is_null() {
            unsafe {
                let _ = UnmapViewOfFile(self.0);
            }
        }
    }
}

/// Parent-side opt-in flag (`true` strictly in live desktop `shell-app`, `false` in unit/headless
/// tests so tests never spawn background child processes).
static OUT_OF_PROCESS_RELAY_ENABLED: AtomicBool = AtomicBool::new(false);
static PARENT_RELAY_SHM_PTR: AtomicUsize = AtomicUsize::new(0);
static PARENT_STOP_EVENT_RAW: AtomicUsize = AtomicUsize::new(0);

// Child-process hook state (used strictly inside `--win-key-relay <parent_pid>`).
static CHILD_RELAY_SHM_PTR: AtomicUsize = AtomicUsize::new(0);
static CHILD_TOGGLE_EVENT_RAW: AtomicUsize = AtomicUsize::new(0);
static CHILD_MASK_TX: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::mpsc::Sender<u16>>>> =
    std::sync::OnceLock::new();
static CHILD_SWALLOWED_WIN_VK: AtomicU32 = AtomicU32::new(0);
static CHILD_SWALLOWED_DIRTY: AtomicBool = AtomicBool::new(false);
static CHILD_SWALLOWED_DOWN_AT: AtomicU32 = AtomicU32::new(0);
static CHILD_SWALLOWED_LAST_AT: AtomicU32 = AtomicU32::new(0);
static CHILD_PASSTHROUGH_WIN_VK: AtomicU32 = AtomicU32::new(0);
static CHILD_PASSTHROUGH_DIRTY: AtomicBool = AtomicBool::new(false);
static CHILD_PASSTHROUGH_LAST_AT: AtomicU32 = AtomicU32::new(0);
static CHILD_CLOSE_GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);
static CHILD_CLOSE_GUARD_AT: AtomicU32 = AtomicU32::new(0);
static CHILD_OTHER_MODS: AtomicU8 = AtomicU8::new(0);
static CHILD_OTHER_MODS_AT: AtomicU32 = AtomicU32::new(0);
static CHILD_RENEWAL_OVERLAP: AtomicBool = AtomicBool::new(false);
static CHILD_LAST_RENEWAL_SIG: AtomicU64 = AtomicU64::new(0);
static CHILD_LAST_RENEWAL_SUPPRESSED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RelayWinAction {
    PassThrough,
    SwallowSilent,
    SwallowAndTrigger,
    /// A physical `Win DOWN` passed through while closed, then Nano Start Menu opened before
    /// `Win UP` (focus shifted to NanoDock's own overlay). Mask and release `win_vk` from the
    /// out-of-process relay so Windows' native Start Menu can never leak if the parent's
    /// in-process `WH_KEYBOARD_LL` hook is bypassed.
    MaskAndRelease(u16),
}

fn shm_name(parent_pid: u32) -> String {
    format!("Local\\NanoDockWinStartRelay_{parent_pid}")
}

fn stop_event_name(parent_pid: u32) -> String {
    format!("Local\\NanoDockWinStartStop_{parent_pid}")
}

fn toggle_event_name(parent_pid: u32) -> String {
    format!("Local\\NanoDockWinStartToggle_{parent_pid}")
}

/// Enables or disables spawning the out-of-process `WH_KEYBOARD_LL` relay child when
/// `WinStartMenuHook` is installed. Defaults to `false` so unit/headless tests never spawn children.
pub fn set_win_start_out_of_process_relay_enabled(enabled: bool) {
    OUT_OF_PROCESS_RELAY_ENABLED.store(enabled, Ordering::Release);
}

/// Mirrors `start_menu_open` into the shared-memory relay page (lock-free, single atomic store).
#[inline]
pub(super) fn publish_relay_start_menu_open(open: bool) {
    let raw = PARENT_RELAY_SHM_PTR.load(Ordering::Acquire);
    if raw != 0 {
        // SAFETY: `PARENT_RELAY_SHM_PTR` points to a live `WinStartRelayShm` cleared before unmap.
        let shm = unsafe { &*(raw as *const WinStartRelayShm) };
        shm.start_menu_open
            .store(u32::from(open), Ordering::Release);
    }
}

/// Mirrors the transient open-pending swallow window into the shared-memory relay page.
#[inline]
pub(super) fn publish_relay_open_pending(active: bool, timestamp: u32) {
    let raw = PARENT_RELAY_SHM_PTR.load(Ordering::Acquire);
    if raw != 0 {
        // SAFETY: `PARENT_RELAY_SHM_PTR` points to a live `WinStartRelayShm` cleared before unmap.
        let shm = unsafe { &*(raw as *const WinStartRelayShm) };
        if active {
            shm.open_pending_at_ms.store(timestamp, Ordering::Release);
        }
        shm.open_pending_active
            .store(u32::from(active), Ordering::Release);
    }
}

/// Mirrors the transient close-pending swallow window into the shared-memory relay page.
#[inline]
pub(super) fn publish_relay_close_pending(active: bool, timestamp: u32) {
    let raw = PARENT_RELAY_SHM_PTR.load(Ordering::Acquire);
    if raw != 0 {
        // SAFETY: `PARENT_RELAY_SHM_PTR` points to a live `WinStartRelayShm` cleared before unmap.
        let shm = unsafe { &*(raw as *const WinStartRelayShm) };
        if active {
            shm.close_pending_at_ms.store(timestamp, Ordering::Release);
        }
        shm.close_pending_active
            .store(u32::from(active), Ordering::Release);
    }
}

/// Mirrors whether the parent's `SendInput([mask, win_vk UP])` batch is currently in flight.
#[inline]
pub(super) fn publish_relay_mask_in_flight(in_flight: bool, timestamp: u32) {
    let raw = PARENT_RELAY_SHM_PTR.load(Ordering::Acquire);
    if raw != 0 {
        // SAFETY: `PARENT_RELAY_SHM_PTR` points to a live `WinStartRelayShm` cleared before unmap.
        let shm = unsafe { &*(raw as *const WinStartRelayShm) };
        if in_flight {
            shm.mask_in_flight_at_ms.store(timestamp, Ordering::Release);
        }
        shm.mask_in_flight
            .store(u32::from(in_flight), Ordering::Release);
    }
}

/// Signals any live out-of-process relay helper to exit immediately during emergency teardown.
pub(super) fn emergency_stop_win_start_relay() {
    PARENT_RELAY_SHM_PTR.store(0, Ordering::Release);
    let stop_raw = PARENT_STOP_EVENT_RAW.load(Ordering::Acquire);
    if stop_raw != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(stop_raw as *mut c_void));
        }
    }
}

/// RAII owner for the parent-side shared memory, toggle-waiter thread, and `--win-key-relay` child.
pub(super) struct WinStartRelayGuard {
    _shm_handle: OwnedHandle,
    _shm_view: MappedRelayView,
    stop_event: OwnedHandle,
    _toggle_event: OwnedHandle,
    child_proc: Option<OwnedHandle>,
    rx_thread: Option<JoinHandle<()>>,
}

// SAFETY: All fields are process-wide Win32 kernel object handles (section, events, process) plus
// a thread join handle; Win32 kernel handles and mapped views can safely be dropped from any thread.
unsafe impl Send for WinStartRelayGuard {}

impl WinStartRelayGuard {
    pub(super) fn start_if_enabled(on_toggle: fn() -> bool) -> Option<Self> {
        if !OUT_OF_PROCESS_RELAY_ENABLED.load(Ordering::Acquire) {
            return None;
        }
        let pid = unsafe { GetCurrentProcessId() };
        let shm_w = HSTRING::from(shm_name(pid));
        let stop_w = HSTRING::from(stop_event_name(pid));
        let toggle_w = HSTRING::from(toggle_event_name(pid));

        let shm_handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size_of::<WinStartRelayShm>() as u32,
                &shm_w,
            )
        }
        .ok()
        .and_then(OwnedHandle::from_raw)?;

        let view_addr = unsafe {
            MapViewOfFile(
                shm_handle.0,
                FILE_MAP_ALL_ACCESS,
                0,
                0,
                size_of::<WinStartRelayShm>(),
            )
        };
        if view_addr.Value.is_null() {
            return None;
        }
        let shm_view = MappedRelayView(view_addr);
        unsafe {
            let shm = &mut *(shm_view.0.Value as *mut WinStartRelayShm);
            shm.magic = RELAY_SHM_MAGIC;
            shm.start_menu_open
                .store(u32::from(is_start_menu_open_state()), Ordering::Release);
            shm.open_pending_active.store(0, Ordering::Release);
            shm.open_pending_at_ms.store(0, Ordering::Release);
            shm.close_pending_active.store(0, Ordering::Release);
            shm.close_pending_at_ms.store(0, Ordering::Release);
            shm.mask_in_flight.store(0, Ordering::Release);
            shm.mask_in_flight_at_ms.store(0, Ordering::Release);
        }

        let stop_event = unsafe { CreateEventW(None, true, false, &stop_w) }
            .ok()
            .and_then(OwnedHandle::from_raw)?;
        let toggle_event = unsafe { CreateEventW(None, false, false, &toggle_w) }
            .ok()
            .and_then(OwnedHandle::from_raw)?;

        PARENT_RELAY_SHM_PTR.store(shm_view.0.Value as usize, Ordering::Release);
        PARENT_STOP_EVENT_RAW.store(stop_event.0.0 as usize, Ordering::Release);

        let toggle_raw = toggle_event.0.0 as usize;
        let stop_raw = stop_event.0.0 as usize;
        let rx_thread = std::thread::Builder::new()
            .name("win-start-relay-rx".to_owned())
            .spawn(move || {
                let handles = [
                    HANDLE(toggle_raw as *mut c_void),
                    HANDLE(stop_raw as *mut c_void),
                ];
                loop {
                    let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                    if wait == WAIT_OBJECT_0 {
                        let _ = on_toggle();
                    } else {
                        break;
                    }
                }
            })
            .ok()?;

        let child_proc = spawn_relay_child(pid);
        if child_proc.is_none() {
            crate::log_warn("WinStartMenuHook failed to spawn --win-key-relay helper child");
            PARENT_RELAY_SHM_PTR.store(0, Ordering::Release);
            PARENT_STOP_EVENT_RAW.store(0, Ordering::Release);
            unsafe {
                let _ = SetEvent(stop_event.0);
            }
            let handle = rx_thread;
            let _ = handle.join();
            return None;
        }

        Some(Self {
            _shm_handle: shm_handle,
            _shm_view: shm_view,
            stop_event,
            _toggle_event: toggle_event,
            child_proc,
            rx_thread: Some(rx_thread),
        })
    }
}

impl Drop for WinStartRelayGuard {
    fn drop(&mut self) {
        PARENT_RELAY_SHM_PTR.store(0, Ordering::Release);
        PARENT_STOP_EVENT_RAW.store(0, Ordering::Release);
        unsafe {
            let _ = SetEvent(self.stop_event.0);
        }
        if let Some(handle) = self.rx_thread.take() {
            let _ = handle.join();
        }
        if let Some(child) = self.child_proc.take() {
            unsafe {
                let _ = WaitForSingleObject(child.0, 500);
            }
        }
    }
}

fn spawn_relay_child(parent_pid: u32) -> Option<OwnedHandle> {
    let exe = std::env::current_exe().ok()?;
    let cmd_str = format!("\"{}\" {WIN_KEY_RELAY_FLAG} {parent_pid}", exe.display());
    let mut cmd_w: Vec<u16> = cmd_str.encode_utf16().chain(std::iter::once(0)).collect();
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..unsafe { zeroed() }
    };
    let mut pi = PROCESS_INFORMATION::default();
    let res = unsafe {
        CreateProcessW(
            None,
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            None,
            &si,
            &mut pi,
        )
    };
    if res.is_err() {
        return None;
    }
    if !pi.hThread.is_invalid() && !pi.hThread.0.is_null() {
        drop(OwnedHandle(pi.hThread));
    }
    OwnedHandle::from_raw(pi.hProcess)
}

#[inline]
fn relay_mod_bit(vk: u32) -> u8 {
    match vk {
        v if v == u32::from(VK_LSHIFT.0) => MOD_LSHIFT,
        v if v == u32::from(VK_RSHIFT.0) => MOD_RSHIFT,
        v if v == u32::from(VK_LCONTROL.0) => MOD_LCTRL,
        v if v == u32::from(VK_RCONTROL.0) => MOD_RCTRL,
        v if v == u32::from(VK_LMENU.0) => MOD_LALT,
        v if v == u32::from(VK_RMENU.0) => MOD_RALT,
        _ => 0,
    }
}

#[inline]
fn update_child_other_mods(msg: u32, vk: u32, timestamp: u32) {
    if !(0xA0..=0xA5).contains(&vk) {
        return;
    }
    let bit = relay_mod_bit(vk);
    if bit == 0 {
        return;
    }
    if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
        CHILD_OTHER_MODS.fetch_or(bit, Ordering::AcqRel);
        CHILD_OTHER_MODS_AT.store(timestamp, Ordering::Release);
    } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
        CHILD_OTHER_MODS.fetch_and(!bit, Ordering::AcqRel);
    }
}

#[inline]
fn query_child_other_mods_down(now_ms: u32) -> bool {
    let mut mask = CHILD_OTHER_MODS.load(Ordering::Acquire);
    if mask == 0 {
        return false;
    }
    let down_at = CHILD_OTHER_MODS_AT.load(Ordering::Acquire);
    if now_ms.wrapping_sub(down_at) <= RELAY_MOD_STALE_RECONCILE_MS {
        return true;
    }
    let checks: [(u8, u16); 6] = [
        (MOD_LSHIFT, VK_LSHIFT.0),
        (MOD_RSHIFT, VK_RSHIFT.0),
        (MOD_LCTRL, VK_LCONTROL.0),
        (MOD_RCTRL, VK_RCONTROL.0),
        (MOD_LALT, VK_LMENU.0),
        (MOD_RALT, VK_RMENU.0),
    ];
    let mut clear_bits = 0u8;
    for (bit, vk) in checks {
        let down = unsafe { (GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000) != 0 };
        if (mask & bit) != 0 && !down {
            clear_bits |= bit;
        }
    }
    if clear_bits != 0 {
        mask = CHILD_OTHER_MODS.fetch_and(!clear_bits, Ordering::AcqRel) & !clear_bits;
    }
    mask != 0
}

#[cfg(test)]
pub(super) fn reset_relay_state_for_test() {
    CHILD_SWALLOWED_WIN_VK.store(0, Ordering::SeqCst);
    CHILD_SWALLOWED_DIRTY.store(false, Ordering::SeqCst);
    CHILD_SWALLOWED_DOWN_AT.store(0, Ordering::SeqCst);
    CHILD_SWALLOWED_LAST_AT.store(0, Ordering::SeqCst);
    CHILD_PASSTHROUGH_WIN_VK.store(0, Ordering::SeqCst);
    CHILD_PASSTHROUGH_DIRTY.store(false, Ordering::SeqCst);
    CHILD_PASSTHROUGH_LAST_AT.store(0, Ordering::SeqCst);
    CHILD_CLOSE_GUARD_ACTIVE.store(false, Ordering::SeqCst);
    CHILD_CLOSE_GUARD_AT.store(0, Ordering::SeqCst);
    CHILD_OTHER_MODS.store(0, Ordering::SeqCst);
    CHILD_OTHER_MODS_AT.store(0, Ordering::SeqCst);
}

/// Pure decision function for the out-of-process `WH_KEYBOARD_LL` relay.
///
/// - When `start_menu_open == false` and no rapid-guard is active and no `Win DOWN` was
///   swallowed: returns `PassThrough` so the parent process handles Press 1 and all system
///   `Win+<key>` chords natively, while tracking whether a clean `Win DOWN` passed through.
/// - When `start_menu_open == true` (or rapid open/mask guard is active) and no `Ctrl`/`Alt`/
///   `Shift` is held: swallows physical `Win DOWN` (`SwallowSilent`) and matching `Win UP`
///   (`SwallowAndTrigger` when open, `SwallowSilent` during rapid guard) directly with zero
///   `SendInput`, completely preventing Windows from observing a second `Win` press.
/// - If a clean `Win DOWN` passed through right before `start_menu_open` flipped `true`, masks
///   and releases `Win UP` from the out-of-process relay (`MaskAndRelease`) so focus shifts onto
///   NanoDock's own window can never leak native Start Menu.
#[cfg(test)]
pub(super) fn evaluate_relay_win_event(
    msg: u32,
    vk_code: u32,
    other_mods_down: bool,
    timestamp: u32,
    start_menu_open: bool,
) -> RelayWinAction {
    evaluate_relay_win_event_with_guard(
        msg,
        vk_code,
        other_mods_down,
        timestamp,
        start_menu_open,
        false,
    )
}

#[inline]
fn is_child_close_guard_active(now_ms: u32) -> bool {
    CHILD_CLOSE_GUARD_ACTIVE.load(Ordering::Acquire)
        && now_ms.wrapping_sub(CHILD_CLOSE_GUARD_AT.load(Ordering::Acquire))
            <= CLOSE_PENDING_SWALLOW_MS
}

pub(super) fn evaluate_relay_win_event_with_guard(
    msg: u32,
    vk_code: u32,
    other_mods_down: bool,
    timestamp: u32,
    start_menu_open: bool,
    rapid_guard_active: bool,
) -> RelayWinAction {
    if is_ignored_non_chord_vk(vk_code) {
        return RelayWinAction::PassThrough;
    }
    let effective_guard = rapid_guard_active || is_child_close_guard_active(timestamp);
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if !is_win_vk(vk_code) {
        if is_down {
            if CHILD_SWALLOWED_WIN_VK.load(Ordering::Acquire) != 0 {
                CHILD_SWALLOWED_DIRTY.store(true, Ordering::Release);
                CHILD_SWALLOWED_LAST_AT.store(timestamp, Ordering::Release);
            }
            if CHILD_PASSTHROUGH_WIN_VK.load(Ordering::Acquire) != 0 {
                CHILD_PASSTHROUGH_DIRTY.store(true, Ordering::Release);
                CHILD_PASSTHROUGH_LAST_AT.store(timestamp, Ordering::Release);
            }
        }
        return RelayWinAction::PassThrough;
    }

    if is_down {
        let cur = CHILD_SWALLOWED_WIN_VK.load(Ordering::Acquire);
        let stale = cur != 0
            && timestamp.wrapping_sub(CHILD_SWALLOWED_LAST_AT.load(Ordering::Acquire))
                > RELAY_REPEAT_MAX_GAP_MS;
        if cur == 0 || stale {
            if stale {
                CHILD_SWALLOWED_WIN_VK.store(0, Ordering::Release);
                CHILD_SWALLOWED_DIRTY.store(false, Ordering::Release);
            }
            let should_swallow = start_menu_open || effective_guard;
            if !should_swallow || other_mods_down {
                if !other_mods_down {
                    let pt = CHILD_PASSTHROUGH_WIN_VK.load(Ordering::Acquire);
                    let pt_stale = pt != 0
                        && timestamp
                            .wrapping_sub(CHILD_PASSTHROUGH_LAST_AT.load(Ordering::Acquire))
                            > RELAY_REPEAT_MAX_GAP_MS;
                    if pt == 0 || pt_stale {
                        CHILD_PASSTHROUGH_WIN_VK.store(vk_code, Ordering::Release);
                        CHILD_PASSTHROUGH_DIRTY.store(false, Ordering::Release);
                        CHILD_PASSTHROUGH_LAST_AT.store(timestamp, Ordering::Release);
                    } else {
                        CHILD_PASSTHROUGH_LAST_AT.store(timestamp, Ordering::Release);
                        if pt != vk_code {
                            CHILD_PASSTHROUGH_DIRTY.store(true, Ordering::Release);
                        }
                    }
                }
                return RelayWinAction::PassThrough;
            }
            CHILD_PASSTHROUGH_WIN_VK.store(0, Ordering::Release);
            CHILD_PASSTHROUGH_DIRTY.store(false, Ordering::Release);
            CHILD_SWALLOWED_WIN_VK.store(vk_code, Ordering::Release);
            CHILD_SWALLOWED_DIRTY.store(false, Ordering::Release);
            CHILD_SWALLOWED_DOWN_AT.store(timestamp, Ordering::Release);
            CHILD_SWALLOWED_LAST_AT.store(timestamp, Ordering::Release);
            return RelayWinAction::SwallowSilent;
        }
        CHILD_SWALLOWED_LAST_AT.store(timestamp, Ordering::Release);
        if cur == vk_code {
            return RelayWinAction::SwallowSilent;
        }
        CHILD_SWALLOWED_DIRTY.store(true, Ordering::Release);
        return RelayWinAction::PassThrough;
    }

    if !is_up {
        return RelayWinAction::PassThrough;
    }

    let cur = CHILD_SWALLOWED_WIN_VK.load(Ordering::Acquire);
    if cur != 0 && cur == vk_code {
        let dirty = CHILD_SWALLOWED_DIRTY.swap(false, Ordering::AcqRel);
        let down_at = CHILD_SWALLOWED_DOWN_AT.load(Ordering::Acquire);
        CHILD_SWALLOWED_WIN_VK.store(0, Ordering::Release);
        CHILD_SWALLOWED_DOWN_AT.store(0, Ordering::Release);
        CHILD_SWALLOWED_LAST_AT.store(0, Ordering::Release);

        if dirty
            || other_mods_down
            || !start_menu_open
            || is_child_close_guard_active(timestamp)
            || timestamp.wrapping_sub(down_at) > RELAY_SOLO_MAX_HOLD_MS
        {
            return RelayWinAction::SwallowSilent;
        }
        CHILD_CLOSE_GUARD_AT.store(timestamp, Ordering::Release);
        CHILD_CLOSE_GUARD_ACTIVE.store(true, Ordering::Release);
        return RelayWinAction::SwallowAndTrigger;
    }

    let pt = CHILD_PASSTHROUGH_WIN_VK.load(Ordering::Acquire);
    if pt != 0 && pt == vk_code {
        let pt_dirty = CHILD_PASSTHROUGH_DIRTY.swap(false, Ordering::AcqRel);
        CHILD_PASSTHROUGH_WIN_VK.store(0, Ordering::Release);
        CHILD_PASSTHROUGH_LAST_AT.store(0, Ordering::Release);
        if !pt_dirty && (start_menu_open || effective_guard) {
            return RelayWinAction::MaskAndRelease(vk_code as u16);
        }
    }
    RelayWinAction::PassThrough
}

#[inline]
fn child_relay_flags(now_ms: u32) -> (bool, bool) {
    let raw = CHILD_RELAY_SHM_PTR.load(Ordering::Acquire);
    if raw == 0 {
        return (false, false);
    }
    let shm = unsafe { &*(raw as *const WinStartRelayShm) };
    if shm.magic != RELAY_SHM_MAGIC {
        return (false, false);
    }
    let open = shm.start_menu_open.load(Ordering::Acquire) != 0;
    let open_pending = shm.open_pending_active.load(Ordering::Acquire) != 0
        && now_ms.wrapping_sub(shm.open_pending_at_ms.load(Ordering::Acquire))
            <= OPEN_PENDING_SWALLOW_MS;
    let close_pending = shm.close_pending_active.load(Ordering::Acquire) != 0
        && now_ms.wrapping_sub(shm.close_pending_at_ms.load(Ordering::Acquire))
            <= CLOSE_PENDING_SWALLOW_MS;
    let mask_busy = shm.mask_in_flight.load(Ordering::Acquire) != 0
        && now_ms.wrapping_sub(shm.mask_in_flight_at_ms.load(Ordering::Acquire))
            <= MASK_IN_FLIGHT_MAX_MS;
    (open, open_pending || close_pending || mask_busy)
}

#[inline]
fn pack_relay_sig(msg: u32, vk: u32, scan: u32, time: u32) -> u64 {
    ((u64::from(msg & 0xFFFF)) << 48)
        | ((u64::from(vk & 0xFF)) << 40)
        | ((u64::from(scan & 0xFF)) << 32)
        | u64::from(time)
}

unsafe extern "system" fn relay_kbd_ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 || lparam.0 == 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    if (kb.flags.0 & LLKHF_INJECTED.0) != 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let msg = wparam.0 as u32;
    let vk = kb.vkCode;
    let renewal_overlap = CHILD_RENEWAL_OVERLAP.load(Ordering::Relaxed);
    let sig = if renewal_overlap {
        let s = pack_relay_sig(msg, vk, kb.scanCode, kb.time);
        if s != 0 && CHILD_LAST_RENEWAL_SIG.load(Ordering::Acquire) == s {
            return if CHILD_LAST_RENEWAL_SUPPRESSED.load(Ordering::Acquire) {
                LRESULT(1)
            } else {
                unsafe { CallNextHookEx(None, code, wparam, lparam) }
            };
        }
        s
    } else {
        0
    };

    update_child_other_mods(msg, vk, kb.time);

    let action = if is_win_vk(vk)
        || CHILD_SWALLOWED_WIN_VK.load(Ordering::Relaxed) != 0
        || CHILD_PASSTHROUGH_WIN_VK.load(Ordering::Relaxed) != 0
    {
        let other = query_child_other_mods_down(kb.time);
        let (open, rapid_guard) = child_relay_flags(kb.time);
        evaluate_relay_win_event_with_guard(msg, vk, other, kb.time, open, rapid_guard)
    } else {
        RelayWinAction::PassThrough
    };

    let suppress = match action {
        RelayWinAction::PassThrough => false,
        RelayWinAction::SwallowSilent => true,
        RelayWinAction::SwallowAndTrigger => {
            let ev_raw = CHILD_TOGGLE_EVENT_RAW.load(Ordering::Acquire);
            if ev_raw != 0 {
                unsafe {
                    let _ = SetEvent(HANDLE(ev_raw as *mut c_void));
                }
            }
            true
        }
        RelayWinAction::MaskAndRelease(win_vk) => std::sync::OnceLock::get(&CHILD_MASK_TX)
            .and_then(|slot| slot.try_lock().ok())
            .is_some_and(|slot| slot.as_ref().is_some_and(|tx| tx.send(win_vk).is_ok())),
    };

    if renewal_overlap && sig != 0 {
        CHILD_LAST_RENEWAL_SUPPRESSED.store(suppress, Ordering::Release);
        CHILD_LAST_RENEWAL_SIG.store(sig, Ordering::Release);
    }

    if suppress {
        LRESULT(1)
    } else {
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }
}

/// Early CLI entrypoint for the headless `--win-key-relay <parent_pid>` helper process.
/// Returns `Some(exit_code)` when invoked with `--win-key-relay`, or `None` for normal app startup.
pub fn dispatch_win_key_relay_helper() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    let mut parent_pid = None;
    while let Some(arg) = args.next() {
        if arg == WIN_KEY_RELAY_FLAG
            && let Some(pid_str) = args.next()
            && let Ok(pid) = pid_str.parse::<u32>()
            && pid != 0
        {
            parent_pid = Some(pid);
            break;
        }
    }
    let parent_pid = parent_pid?;
    run_win_key_relay_child(parent_pid);
    Some(0)
}

fn run_win_key_relay_child(parent_pid: u32) {
    let shm_w = HSTRING::from(shm_name(parent_pid));
    let stop_w = HSTRING::from(stop_event_name(parent_pid));
    let toggle_w = HSTRING::from(toggle_event_name(parent_pid));

    let Ok(parent_proc) = OwnedHandle::open_process(PROCESS_SYNCHRONIZE, false, parent_pid) else {
        return;
    };
    let Some(shm_handle) = unsafe { OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &shm_w) }
        .ok()
        .and_then(OwnedHandle::from_raw)
    else {
        return;
    };
    let view_addr = unsafe {
        MapViewOfFile(
            shm_handle.0,
            FILE_MAP_ALL_ACCESS,
            0,
            0,
            size_of::<WinStartRelayShm>(),
        )
    };
    if view_addr.Value.is_null() {
        return;
    }
    let shm_view = MappedRelayView(view_addr);
    let Some(stop_ev) = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, &stop_w) }
        .ok()
        .and_then(OwnedHandle::from_raw)
    else {
        return;
    };
    let Some(toggle_ev) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &toggle_w) }
        .ok()
        .and_then(OwnedHandle::from_raw)
    else {
        return;
    };

    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    let pump_tid = unsafe { GetCurrentThreadId() };

    let (mask_tx, mask_rx) = std::sync::mpsc::channel::<u16>();
    let mask_worker = std::thread::Builder::new()
        .name("win-key-relay-mask".to_owned())
        .spawn(move || {
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            }
            while let Ok(win_vk) = mask_rx.recv() {
                let _ = send_masked_win_key_up(win_vk);
            }
        })
        .ok();
    let mask_slot = CHILD_MASK_TX.get_or_init(|| std::sync::Mutex::new(None));
    *mask_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(mask_tx);

    CHILD_RELAY_SHM_PTR.store(shm_view.0.Value as usize, Ordering::Release);
    CHILD_TOGGLE_EVENT_RAW.store(toggle_ev.0.0 as usize, Ordering::Release);

    let Ok(mut hook) = super::install_low_level_keyboard_hook(Some(relay_kbd_ll_proc)) else {
        CHILD_RELAY_SHM_PTR.store(0, Ordering::Release);
        CHILD_TOGGLE_EVENT_RAW.store(0, Ordering::Release);
        *mask_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(h) = mask_worker {
            let _ = h.join();
        }
        return;
    };

    let parent_raw = parent_proc.0.0 as usize;
    let stop_raw = stop_ev.0.0 as usize;
    let watcher = std::thread::Builder::new()
        .name("win-key-relay-watch".to_owned())
        .spawn(move || {
            let handles = [
                HANDLE(parent_raw as *mut c_void),
                HANDLE(stop_raw as *mut c_void),
            ];
            unsafe {
                let _ = WaitForMultipleObjects(&handles, false, INFINITE);
                let _ = PostThreadMessageW(pump_tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        })
        .ok();

    let timer = unsafe { SetTimer(None, 0, RELAY_RENEWAL_INTERVAL_MS, None) };
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if timer != 0 && msg.message == WM_TIMER && msg.wParam.0 == timer {
            CHILD_LAST_RENEWAL_SIG.store(0, Ordering::Release);
            CHILD_RENEWAL_OVERLAP.store(true, Ordering::Release);
            if let Ok(next) = super::install_low_level_keyboard_hook(Some(relay_kbd_ll_proc)) {
                let old = hook;
                hook = next;
                unsafe {
                    let _ = UnhookWindowsHookEx(old);
                }
            }
            CHILD_RENEWAL_OVERLAP.store(false, Ordering::Release);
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
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
    CHILD_RELAY_SHM_PTR.store(0, Ordering::Release);
    CHILD_TOGGLE_EVENT_RAW.store(0, Ordering::Release);
    *mask_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(h) = mask_worker {
        let _ = h.join();
    }
    if let Some(h) = watcher {
        let _ = h.join();
    }
    drop(stop_ev);
    drop(parent_proc);
    drop(toggle_ev);
    drop(shm_view);
    drop(shm_handle);
}

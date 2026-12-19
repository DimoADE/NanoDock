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
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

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
/// Ceiling after which a tracked `Win` hold without a key-up (e.g. swallowed by Winlogon `Win+L`)
/// is treated as stale and self-heals on the next fresh press.
const SOLO_WIN_STALE_HOLD_MS: u32 = 10_000;

static PENDING_WIN_VK: AtomicU32 = AtomicU32::new(0);
static WIN_FORWARDED: AtomicBool = AtomicBool::new(false);
static WIN_CHORD_CONSUMED: AtomicBool = AtomicBool::new(false);
static WIN_DOWN_AT: AtomicU32 = AtomicU32::new(0);
/// Tracks a synthetic `VK_LWIN`/`VK_RWIN` DOWN injected via `SendInput` for a replayed `Win+<key>`
/// chord so teardown, stale-hold recovery, or lost `KEYUP` across UAC/secure desktops can never
/// leave `Win` stuck down in the Windows kernel.
static SYNTHETIC_WIN_DOWN_VK: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartHookCommand {
    ToggleStartMenu,
    ReplayWinAndKey {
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
    /// `[win_vk DOWN, K DOWN]` and return `LRESULT(1)` for the raw `K DOWN`.
    ReplayWinAndKey(u16),
}

pub(super) fn reset_solo_win_tracking() {
    PENDING_WIN_VK.store(0, Ordering::Release);
    WIN_FORWARDED.store(false, Ordering::Release);
    WIN_CHORD_CONSUMED.store(false, Ordering::Release);
    WIN_DOWN_AT.store(0, Ordering::Release);
}

#[inline]
pub(super) fn is_win_forwarded_for(win_vk: u16) -> bool {
    PENDING_WIN_VK.load(Ordering::Acquire) == u32::from(win_vk)
        && WIN_FORWARDED.load(Ordering::Acquire)
}

/// Clears and returns any previously injected synthetic `Win` key (`VK_LWIN`/`VK_RWIN`) that is
/// no longer backed by an active held-back/forwarded `Win` tracking session.
#[inline]
pub(super) fn take_orphaned_synthetic_win() -> Option<u16> {
    if PENDING_WIN_VK.load(Ordering::Acquire) != 0 {
        return None;
    }
    let vk = SYNTHETIC_WIN_DOWN_VK.swap(0, Ordering::AcqRel);
    (vk != 0).then_some(vk as u16)
}

/// Synchronously injects `KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY` for any outstanding synthetic
/// `Win` press. Must ONLY be called outside `WH_KEYBOARD_LL` (dispatch worker / `Drop` / teardown).
pub(super) fn release_synthetic_win_if_needed() {
    let vk = SYNTHETIC_WIN_DOWN_VK.swap(0, Ordering::AcqRel);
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
/// Windows) awaiting either release (solo tap) or a chord partner key.
#[inline]
pub(super) fn is_win_held_back() -> bool {
    PENDING_WIN_VK.load(Ordering::Acquire) != 0 && !WIN_FORWARDED.load(Ordering::Acquire)
}

/// Marks a currently held-back `Win` press as consumed by an internal intercepted chord (e.g.
/// `Win+E` -> NanoFiles) so releasing `Win` will be suppressed without toggling Start Menu.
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
        let pending = PENDING_WIN_VK.load(Ordering::Acquire);
        if pending == 0 || WIN_FORWARDED.load(Ordering::Acquire) {
            return SoloWinAction::PassThrough;
        }
        if is_down {
            WIN_FORWARDED.store(true, Ordering::Release);
            return SoloWinAction::ReplayWinAndKey(pending as u16);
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
            // If a previously injected synthetic `Win DOWN` lost its physical `KEYUP` (e.g. across
            // UAC/secure desktop), pass this physical tap straight through so Windows receives the
            // matching physical `KEYUP` and unsticks the keyboard immediately.
            if had_orphaned_synthetic {
                SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::Release);
                return SoloWinAction::PassThrough;
            }
            // If Ctrl/Alt/Shift is already held (e.g. Ctrl+Win+Left virtual desktop switch),
            // do not hold back Win at all so the system chord stays 100% physical.
            if async_other_mods_down {
                return SoloWinAction::PassThrough;
            }
            PENDING_WIN_VK.store(vk_code, Ordering::Release);
            WIN_FORWARDED.store(false, Ordering::Release);
            WIN_CHORD_CONSUMED.store(false, Ordering::Release);
            WIN_DOWN_AT.store(timestamp, Ordering::Release);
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
        if SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire) == vk_code {
            SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::Release);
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

    let forwarded = WIN_FORWARDED.load(Ordering::Acquire);
    let consumed = WIN_CHORD_CONSUMED.load(Ordering::Acquire);
    let down_at = WIN_DOWN_AT.load(Ordering::Acquire);
    reset_solo_win_tracking();

    if forwarded {
        // Windows received (or is about to receive) our replayed Win DOWN for a chord; clear
        // synthetic tracking and pass physical Win UP through so the kernel releases Win cleanly.
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::Release);
        return SoloWinAction::PassThrough;
    }
    if consumed || async_other_mods_down || timestamp.wrapping_sub(down_at) > SOLO_WIN_MAX_HOLD_MS {
        return SoloWinAction::Suppress;
    }
    SoloWinAction::TriggerAndSuppress
}

/// Atomically injects `[win_vk DOWN, key DOWN]` (and `win_vk UP` when required) on the background
/// dispatch thread — strictly outside `WH_KEYBOARD_LL` to prevent hook re-entrancy, timeout
/// detachment, or orphaned stuck `Win` keys across `Win+L` / UAC / fast chord release.
pub(super) fn send_replayed_win_and_key_down(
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
    // `Win+L` switches to Winlogon secure desktop immediately on `L DOWN`, swallowing the user's
    // physical `Win UP`. Emit `[Win DOWN, L DOWN, L UP, Win UP]` atomically so `Win` never sticks.
    if key_vk == b'L' as u16 {
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::Release);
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
    // If physical `Win UP` already arrived before this worker ran, close the injected `Win DOWN`
    // immediately so the fast chord executes without ever stranding `Win` pressed.
    if !is_win_forwarded_for(win_vk) {
        SYNTHETIC_WIN_DOWN_VK.store(0, Ordering::Release);
        let inputs = [
            make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY),
            make(key_vk, scan_code, key_flags),
            make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ];
        unsafe {
            let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
        }
        return;
    }
    SYNTHETIC_WIN_DOWN_VK.store(u32::from(win_vk), Ordering::Release);
    let inputs = [
        make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY),
        make(key_vk, scan_code, key_flags),
    ];
    unsafe {
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static STATE_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn solo_lwin_tap_suppresses_both_down_and_up_and_triggers_repeatedly() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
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
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 2000), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, b'D' as u32, false, false, 2050), SoloWinAction::ReplayWinAndKey(VK_LWIN.0));
        assert!(!is_win_held_back());
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, b'D' as u32, true, false, 2080), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, true, false, 2120), SoloWinAction::PassThrough);
    }

    #[test]
    fn win_e_consumed_chord_never_forwards_win_and_never_triggers_start_menu() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 3000), SoloWinAction::Suppress);
        assert!(is_win_held_back());
        mark_solo_win_consumed();
        assert!(is_win_held_back());
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 3150), SoloWinAction::Suppress);
        assert!(!is_win_held_back());
    }

    #[test]
    fn stale_forwarded_hold_recovers_after_win_l_swallows_keyup() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, b'L' as u32, false, false, 1040), SoloWinAction::ReplayWinAndKey(VK_LWIN.0));
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 5000), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 5080), SoloWinAction::TriggerAndSuppress);
    }

    #[test]
    fn preheld_modifier_passes_through_and_long_hold_suppresses_without_trigger() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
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
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);
        let ignored = [0x00, 0x15, 0x16, 0x19, 0x1A, 0x1C, 0x1D, 0x1F, 0xE5, 0xE7, u32::from(VK_MASKED_START_SUPPRESS), 0xFF];

        for ignored_vk in ignored {
            assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 7000), SoloWinAction::Suppress);
            assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, ignored_vk, false, false, 7020), SoloWinAction::PassThrough);
            assert!(is_win_held_back());
            assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 7050), SoloWinAction::TriggerAndSuppress);
        }
    }

    #[test]
    fn orphaned_synthetic_win_passes_next_tap_through_to_unstick_kernel() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        SYNTHETIC_WIN_DOWN_VK.store(u32::from(VK_LWIN.0), Ordering::Release);
        let lwin = u32::from(VK_LWIN.0);

        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, true, false, 9000), SoloWinAction::PassThrough);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 9050), SoloWinAction::PassThrough);
        assert_eq!(SYNTHETIC_WIN_DOWN_VK.load(Ordering::Acquire), 0);
        assert_eq!(evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 9200), SoloWinAction::Suppress);
        assert_eq!(evaluate_solo_win_event(WM_KEYUP, lwin, false, false, 9260), SoloWinAction::TriggerAndSuppress);
    }
}

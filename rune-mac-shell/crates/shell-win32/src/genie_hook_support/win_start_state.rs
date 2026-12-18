//! Pure state machine and zero-sticky-key Start-menu suppression helper for solo `Win` key presses
//! (`WinStartMenuHook`), sharing the unified `WH_KEYBOARD_LL` pump in `win_e_state.rs`.

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_LWIN, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

/// Unassigned valid virtual key (`0xE8`, identical to AutoHotkey `#MenuMaskKey vkE8`).
/// Unlike `0xFF` (`VK__none_`), Windows 10/11 `win32k` / Explorer reliably treats `0xE8` as a
/// real chord partner for `LWin`/`RWin`, preventing native Start Menu leaks on repeated taps.
pub(super) const VK_MASKED_START_SUPPRESS: u16 = 0xE8;
const NANO_WIN_SUPPRESS_EXTRA_INFO: usize = 0x4E44_574B;
/// Maximum duration a solo `Win` key press may be held and still count as a Start Menu tap.
const SOLO_WIN_MAX_HOLD_MS: u32 = 1_200;

static SOLO_WIN_VK: AtomicU32 = AtomicU32::new(0);
static SOLO_WIN_DIRTY: AtomicBool = AtomicBool::new(false);
static SOLO_WIN_DOWN_AT: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SoloWinAction {
    PassThrough,
    /// Suppresses the raw `Win` key-up and dispatches `SendInput([0xFF down, 0xFF up, win_vk up])`
    /// plus the Start Menu toggle callback on the async worker thread.
    TriggerAndSuppress(u16),
}

pub(super) fn reset_solo_win_tracking() {
    SOLO_WIN_VK.store(0, Ordering::Release);
    SOLO_WIN_DIRTY.store(false, Ordering::Release);
    SOLO_WIN_DOWN_AT.store(0, Ordering::Release);
}

/// Marks any in-flight `Win` key hold as part of a chord so releasing `Win` later passes through.
#[inline]
pub(super) fn mark_solo_win_dirty() {
    if SOLO_WIN_VK.load(Ordering::Acquire) != 0 {
        SOLO_WIN_DIRTY.store(true, Ordering::Release);
    }
}

#[inline]
pub(super) fn is_win_vk(vk_code: u32) -> bool {
    vk_code == u32::from(VK_LWIN.0) || vk_code == u32::from(VK_RWIN.0)
}

/// Evaluates a raw `WH_KEYBOARD_LL` event for solo `LWin`/`RWin` tap detection.
///
/// Any chord key (including `Win+E`, `Win+D`, `Win+L`, `Win+R`, `Win+Shift+S`, `Ctrl+Win+Arrow`)
/// marks the hold dirty so system shortcuts pass through 100% untouched.
pub(super) fn evaluate_solo_win_event(
    msg: u32,
    vk_code: u32,
    win_already_down: bool,
    async_other_mods_down: bool,
    timestamp: u32,
) -> SoloWinAction {
    if vk_code == u32::from(VK_MASKED_START_SUPPRESS) {
        return SoloWinAction::PassThrough;
    }
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if !is_win_vk(vk_code) {
        if is_down {
            mark_solo_win_dirty();
        }
        return SoloWinAction::PassThrough;
    }

    if is_down {
        let current = SOLO_WIN_VK.load(Ordering::Acquire);
        let prev_down_at = SOLO_WIN_DOWN_AT.load(Ordering::Acquire);
        let stale_hold =
            current != 0 && timestamp.wrapping_sub(prev_down_at) > SOLO_WIN_MAX_HOLD_MS;
        // A fresh physical press (`!win_already_down`) or a stale tracking slot (e.g. after
        // `Win+L` / UAC swallowed the previous `WM_KEYUP`) must always start a clean session.
        if current == 0 || !win_already_down || stale_hold {
            SOLO_WIN_VK.store(vk_code, Ordering::Release);
            SOLO_WIN_DOWN_AT.store(timestamp, Ordering::Release);
            SOLO_WIN_DIRTY.store(async_other_mods_down, Ordering::Release);
        } else if current != vk_code || async_other_mods_down {
            // Both LWin and RWin pressed together, or another modifier was pressed during hold.
            SOLO_WIN_DIRTY.store(true, Ordering::Release);
        }
        return SoloWinAction::PassThrough;
    }

    if !is_up {
        return SoloWinAction::PassThrough;
    }

    let tracked_vk = SOLO_WIN_VK.load(Ordering::Acquire);
    let dirty = SOLO_WIN_DIRTY.load(Ordering::Acquire);
    let down_at = SOLO_WIN_DOWN_AT.load(Ordering::Acquire);
    reset_solo_win_tracking();

    if tracked_vk != vk_code || dirty || async_other_mods_down {
        return SoloWinAction::PassThrough;
    }
    if timestamp.wrapping_sub(down_at) > SOLO_WIN_MAX_HOLD_MS {
        return SoloWinAction::PassThrough;
    }
    SoloWinAction::TriggerAndSuppress(vk_code as u16)
}

/// Injects `[0xE8 down, 0xE8 up, win_vk up (extended + scan)]` so Explorer treats the `Win`
/// release as a chord (100% suppressing the native Windows Start menu) while cleanly clearing
/// `win_vk` in the kernel key-state table with zero sticky key.
pub(super) fn send_start_menu_suppress_and_release_win(win_vk: u16) {
    let win_scan = unsafe { MapVirtualKeyW(u32::from(win_vk), MAPVK_VK_TO_VSC) } as u16;
    let make = |vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: NANO_WIN_SUPPRESS_EXTRA_INFO,
            },
        },
    };
    let inputs = [
        make(VK_MASKED_START_SUPPRESS, 0, KEYBD_EVENT_FLAGS(0)),
        make(VK_MASKED_START_SUPPRESS, 0, KEYEVENTF_KEYUP),
        make(win_vk, win_scan, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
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
    fn solo_lwin_tap_triggers_and_suppresses_keyup() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000),
            SoloWinAction::PassThrough
        );
        // Key auto-repeat while held briefly (`win_already_down = true`) must keep original timestamp.
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, lwin, true, false, 1400),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, lwin, true, false, 1500),
            SoloWinAction::TriggerAndSuppress(VK_LWIN.0)
        );
        // Immediate second tap (e.g. closing Floating Start Menu) must also trigger cleanly.
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1800),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, lwin, true, false, 1860),
            SoloWinAction::TriggerAndSuppress(VK_LWIN.0)
        );
    }

    #[test]
    fn stale_dirty_hold_recovers_on_next_fresh_win_press() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);
        // Simulate `Win+L` where `WM_KEYUP` is swallowed by Winlogon / lock screen.
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 1000),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, b'L' as u32, true, false, 1040),
            SoloWinAction::PassThrough
        );
        // Later fresh press (`win_already_down = false`) must recover and intercept cleanly.
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 5000),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, lwin, true, false, 5080),
            SoloWinAction::TriggerAndSuppress(VK_LWIN.0)
        );
    }

    #[test]
    fn win_chord_marks_dirty_and_passes_through() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        let lwin = u32::from(VK_LWIN.0);
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, lwin, false, false, 2000),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, b'D' as u32, true, false, 2050),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, b'D' as u32, true, false, 2080),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, lwin, true, false, 2120),
            SoloWinAction::PassThrough
        );
    }

    #[test]
    fn other_modifier_held_or_long_hold_passes_through() {
        let _guard = STATE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_solo_win_tracking();
        let rwin = u32::from(VK_RWIN.0);
        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, rwin, false, true, 3000),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, rwin, true, false, 3100),
            SoloWinAction::PassThrough
        );

        assert_eq!(
            evaluate_solo_win_event(WM_KEYDOWN, rwin, false, false, 5000),
            SoloWinAction::PassThrough
        );
        assert_eq!(
            evaluate_solo_win_event(WM_KEYUP, rwin, true, false, 5000 + SOLO_WIN_MAX_HOLD_MS + 1),
            SoloWinAction::PassThrough
        );
    }
}

//! Zero-flicker dual-path window cloaking (`LWA_ALPHA` + `UpdateLayeredWindow`/UIPI fallback),
//! atomic `BeginDeferWindowPos` handoff, `force_activate_stage_leader`, and iconic pre-warming.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::time::Duration;

use shell_win32::{
    CLOAK_LAYERED_ALPHA, LayeredWindowOps, MinAnimateSuppressor, SavedLayeredAttributes,
    WS_EX_LAYERED_BIT, Win32LayeredWindowOps, allow_set_foreground_window_any,
    is_window_uipi_elevated,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{RDW_ALLCHILDREN, RDW_FRAME, RDW_INVALIDATE, RedrawWindow};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowLongPtrW, GetWindowPlacement,
    GetWindowThreadProcessId, GWL_STYLE, HWND_BOTTOM, HWND_TOP, IsIconic, IsWindow, IsZoomed,
    LWA_ALPHA, PostMessageW, SC_MINIMIZE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWMINNOACTIVE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindowAsync, WINDOWPLACEMENT, WM_SYSCOMMAND,
    WPF_RESTORETOMAXIMIZED, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_SYSMENU,
};

#[cfg(test)]
pub(super) use super::cloak_reveal::restore_styles_and_wal_with_ops;
pub(super) use super::cloak_reveal::{
    DeferredExternalRestore, restore_deferred_external_iconic_hwnd,
    reveal_incoming_group_with_external_hint,
};
pub use super::cloak_reveal::{
    reveal_incoming_group_atomically, reveal_self_heal_window_with_ops,
    self_heal_cloaked_window_before_remove, should_apply_post_reveal_frame_changed,
    should_defer_external_iconic_restore,
};
pub(super) use super::flight_ctrl::{ActiveFlightController, FlightLaunchStyle};

use super::shm_watchdog::{
    CLOAK_FLAG_ADDED_LAYERED, CLOAK_FLAG_DWM_CLOAK, CLOAK_FLAG_HAD_LAYERED, CLOAK_FLAG_MINIMIZED,
    CLOAK_FLAG_TRANSITIONS_DISABLED, WatchdogShmGuard,
};

/// Explicit cloaking strategy decision testable in unit tests without live Win32 processes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloakStrategy {
    LayeredAlpha,
    MinimizedWithSavedRect,
}

/// Flight landing handoff mode: standard windows pre-warm invisibly at `t = 0`, whereas
/// `UpdateLayeredWindow` / elevated UIPI windows get up to `180 ms` hold until fresh WGC paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlightHandoffPolicy {
    PreWarmedStandard,
    NonPrewarmableHold180ms,
}

pub use shell_win32::{is_dcomp_layered_unreliable_child, is_dcomp_layered_unreliable_window};

/// Pure policy deciding whether an external `EVENT_OBJECT_SHOW` on a background sidebar window
/// should promote and uncloak its stage group (covers tray/hotkey wakes for both minimized and
/// foreground-activated `LayeredAlpha` windows while ignoring silent background shows).
#[inline]
pub fn should_promote_background_show(
    was_in_background_sidebar: bool,
    is_unminimized: bool,
    is_layered_or_dwm_cloaked: bool,
    is_foreground: bool,
    is_suppressed_by_self_or_flight: bool,
) -> bool {
    was_in_background_sidebar
        && is_unminimized
        && (!is_layered_or_dwm_cloaked || is_foreground)
        && !is_suppressed_by_self_or_flight
}

fn window_has_unreliable_layered_dcomp(hwnd: HWND) -> bool {
    shell_win32::window_has_unreliable_layered_dcomp(hwnd.0 as isize)
}

/// Selects the safe cloak mechanism: windows using `UpdateLayeredWindow` (`WS_EX_LAYERED` without
/// readable `GetLayeredWindowAttributes`, e.g. WeChat/QQ), DirectComposition windows with
/// `WS_EX_NOREDIRECTIONBITMAP` (which ignore `LWA_ALPHA`), DComp child hosts (`Chrome_WidgetWin_1` /
/// `Intermediate D3D Window`), or elevated UIPI windows must NEVER rely on `SetLayeredWindowAttributes`.
#[inline]
pub fn select_cloak_strategy_for_surface(
    orig_ex_style: isize,
    lwa_readable: bool,
    is_elevated_uipi: bool,
    dcomp_layered_unreliable: bool,
) -> CloakStrategy {
    if dcomp_layered_unreliable {
        return CloakStrategy::MinimizedWithSavedRect;
    }
    select_cloak_strategy(orig_ex_style, lwa_readable, is_elevated_uipi)
}

#[inline]
pub fn select_cloak_strategy(
    orig_ex_style: isize,
    lwa_readable: bool,
    is_elevated_uipi: bool,
) -> CloakStrategy {
    let had_layered = (orig_ex_style & WS_EX_LAYERED_BIT) != 0;
    let has_no_redirection = (orig_ex_style & (WS_EX_NOREDIRECTIONBITMAP.0 as isize)) != 0;
    if (had_layered && !lwa_readable) || has_no_redirection || is_elevated_uipi {
        CloakStrategy::MinimizedWithSavedRect
    } else {
        CloakStrategy::LayeredAlpha
    }
}

/// Pure policy deciding between invisible pre-warming and `180 ms` flight canvas landing hold
/// while accounting for Chromium/Electron DComp child visuals.
#[inline]
pub fn choose_flight_handoff_policy_for_surface(
    orig_ex_style: isize,
    lwa_readable: bool,
    is_elevated_uipi: bool,
    dcomp_layered_unreliable: bool,
    _is_iconic: bool,
) -> FlightHandoffPolicy {
    match select_cloak_strategy_for_surface(
        orig_ex_style,
        lwa_readable,
        is_elevated_uipi,
        dcomp_layered_unreliable,
    ) {
        CloakStrategy::LayeredAlpha => FlightHandoffPolicy::PreWarmedStandard,
        CloakStrategy::MinimizedWithSavedRect => FlightHandoffPolicy::NonPrewarmableHold180ms,
    }
}

/// Strategy ordering for minimize-based cloaking (`ShowWindowAsync` vs UIPI-safe `SC_MINIMIZE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinimizeCloakPath {
    /// Post `WM_SYSCOMMAND(SC_MINIMIZE)` first (works across UIPI for elevated apps like Argus),
    /// only falling back to `ShowWindowAsync(SW_SHOWMINNOACTIVE)` if posting fails.
    PostSysCommandFirst,
    /// Call non-activating `ShowWindowAsync(SW_SHOWMINNOACTIVE)` first, falling back to
    /// `PostMessageW(WM_SYSCOMMAND, SC_MINIMIZE, 0)` if `ShowWindowAsync` returns `false`.
    ShowWindowAsyncFirst,
}

/// Pure decision helper selecting the minimize dispatch path for cloak fallback.
#[inline]
pub const fn choose_minimize_cloak_path(is_elevated_uipi: bool) -> MinimizeCloakPath {
    if is_elevated_uipi {
        MinimizeCloakPath::PostSysCommandFirst
    } else {
        MinimizeCloakPath::ShowWindowAsyncFirst
    }
}

/// Pure policy deciding between invisible pre-warming and `180 ms` flight canvas landing hold.
#[inline]
pub fn choose_flight_handoff_policy(
    orig_ex_style: isize,
    lwa_readable: bool,
    is_elevated_uipi: bool,
    _is_iconic: bool,
) -> FlightHandoffPolicy {
    match select_cloak_strategy(orig_ex_style, lwa_readable, is_elevated_uipi) {
        CloakStrategy::LayeredAlpha => FlightHandoffPolicy::PreWarmedStandard,
        CloakStrategy::MinimizedWithSavedRect => FlightHandoffPolicy::NonPrewarmableHold180ms,
    }
}

/// Cloak mechanism selected for a given HWND.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloakMethod {
    LayeredAlpha {
        orig_ex_style: isize,
        orig_layered: Option<SavedLayeredAttributes>,
    },
    DwmCloak,
    MinimizedFallback {
        saved_normal_rect_px: Option<(i32, i32, i32, i32)>,
        was_maximized: bool,
    },
}

#[derive(Clone, Debug)]
pub struct WindowCloakEntry {
    pub hwnd: isize,
    pub method: CloakMethod,
}

/// Post-handoff delay for Stage Manager-initiated async `SC_MINIMIZE` / `SC_RESTORE` suppression
/// when the persistent session guard is not held (e.g. during `reduce_motion` or disable teardown).
pub(super) const MIN_ANIMATE_ASYNC_OP_DELAY: Duration = Duration::from_millis(250);

/// Pure policy deciding whether a window being cloaked via minimize-fallback was maximized
/// (handles both live `SW_SHOWMAXIMIZED` / `IsZoomed` windows and already-minimized windows
/// whose maximized state is preserved inside `WINDOWPLACEMENT::flags & WPF_RESTORETOMAXIMIZED`).
///
/// Only consults `WPF_RESTORETOMAXIMIZED` when `show_cmd == SW_SHOWMINIMIZED` so a live normal
/// or borderless/F11 fullscreen window carrying a stale flag is never misclassified as maximized.
#[inline]
pub const fn detect_was_maximized_for_cloak(
    show_cmd: u32,
    wp_flags: u32,
    is_zoomed: bool,
) -> bool {
    is_zoomed
        || show_cmd == SW_SHOWMAXIMIZED.0 as u32
        || (show_cmd == SW_SHOWMINIMIZED.0 as u32 && (wp_flags & WPF_RESTORETOMAXIMIZED.0) != 0)
}

/// Pure policy deciding whether `cloak_window_zero_flicker` may attempt `LayeredAlpha`/`DwmCloak`
/// or must route directly to `MinimizedFallback` (already-iconic windows must never be layered or
/// receive `SWP_FRAMECHANGED` while minimizing/minimized).
#[inline]
pub const fn should_bypass_layered_cloak(
    already_iconic: bool,
    is_elevated_uipi: bool,
    dcomp_unreliable: bool,
) -> bool {
    already_iconic || is_elevated_uipi || dcomp_unreliable
}

/// Strips transient `WS_EX_TRANSPARENT` click-through and `WS_EX_TOPMOST` Z-band pollution
/// from a captured `orig_ex_style` so Stage Manager never replays topmost onto normal app windows.
#[inline]
pub fn sanitize_captured_orig_ex_style(ex_style: isize) -> isize {
    ex_style & !((WS_EX_TRANSPARENT.0 | WS_EX_TOPMOST.0) as isize)
}

/// Returns `true` only when a landed window is live, non-iconic, non-maximized, and carries
/// non-sentinel desktop coordinates. Minimized-fallback restores are asynchronous (`SC_RESTORE` /
/// `SW_SHOWMAXIMIZED`): calling synchronous `SetWindowPos` while `IsIconic` is still `true`
/// preempts the posted restore and resizes a `WS_MINIMIZE` Chromium window into a frozen blank frame.
#[inline]
pub fn should_apply_landing_workarea_clamp(
    was_minimized_fallback: bool,
    is_iconic: bool,
    is_zoomed: bool,
    cur_px: (i32, i32, i32, i32),
) -> bool {
    !was_minimized_fallback
        && !is_iconic
        && !is_zoomed
        && !super::topology::is_minimized_or_sentinel_rect(is_iconic, cur_px)
}

/// Tracks every HWND currently hidden by Stage Manager (`is_cloaked` prevents filter re-culling!).
#[derive(Default, Debug)]
pub struct WindowCloakTable {
    pub(super) entries: HashMap<isize, WindowCloakEntry>,
    pub(super) clean_orig_ex_styles: HashMap<isize, (isize, Option<SavedLayeredAttributes>)>,
    pub(super) last_known_maximized: HashMap<isize, bool>,
}

impl WindowCloakTable {
    #[inline]
    pub fn contains(&self, hwnd: isize) -> bool {
        self.entries.contains_key(&hwnd)
    }

    #[inline]
    pub fn cloaked_hwnds(&self) -> Vec<isize> {
        self.entries.keys().copied().collect()
    }

    #[inline]
    pub fn is_our_dwm_cloak(&self, hwnd: isize) -> bool {
        matches!(self.entries.get(&hwnd).map(|e| e.method), Some(CloakMethod::DwmCloak))
    }

    #[inline]
    pub fn is_minimized_fallback(&self, hwnd: isize) -> bool {
        matches!(
            self.entries.get(&hwnd).map(|e| e.method),
            Some(CloakMethod::MinimizedFallback { .. })
        )
    }

    /// Captures `orig_ex_style` strictly while `hwnd` is healthy, non-iconic, and free of our
    /// own click-through / `LWA_ALPHA = 1` cloak or Dock Genie contamination.
    pub fn record_healthy_orig_style(&mut self, raw_hwnd: isize) {
        if raw_hwnd == 0 || self.entries.contains_key(&raw_hwnd) {
            return;
        }
        let hwnd = HWND(raw_hwnd as *mut c_void);
        if !unsafe { IsWindow(Some(hwnd)).as_bool() } || unsafe { IsIconic(hwnd).as_bool() } {
            return;
        }
        let ops = Win32LayeredWindowOps;
        let Some(ex) = ops.get_ex_style(raw_hwnd) else {
            return;
        };
        if (ex & (WS_EX_TRANSPARENT.0 as isize)) != 0 {
            return;
        }
        let had_layered = (ex & WS_EX_LAYERED_BIT) != 0;
        let saved_lwa = had_layered
            .then(|| ops.get_layered_attributes(raw_hwnd))
            .flatten();
        if saved_lwa.is_some_and(|s| s.alpha <= 2) {
            return;
        }
        let clean_ex = sanitize_captured_orig_ex_style(ex);
        self.clean_orig_ex_styles
            .entry(raw_hwnd)
            .or_insert((clean_ex, saved_lwa));
        self.last_known_maximized
            .insert(raw_hwnd, unsafe { IsZoomed(hwnd).as_bool() });
    }

    /// Records the latest observed non-iconic maximized (`IsZoomed`) state for `raw_hwnd` so
    /// an already-minimized window arriving via `EVENT_SYSTEM_MINIMIZESTART` preserves its
    /// maximized state even if Win32 clears `WPF_RESTORETOMAXIMIZED` mid-transition.
    #[inline]
    pub fn record_maximized_state(&mut self, raw_hwnd: isize, is_maximized: bool) {
        if raw_hwnd != 0 {
            self.last_known_maximized.insert(raw_hwnd, is_maximized);
        }
    }

    pub fn remove(&mut self, hwnd: isize) {
        self.entries.remove(&hwnd);
        self.clean_orig_ex_styles.remove(&hwnd);
        self.last_known_maximized.remove(&hwnd);
    }

    #[inline]
    pub fn saved_normal_rect_px(&self, hwnd: isize) -> Option<(i32, i32, i32, i32)> {
        match self.entries.get(&hwnd)?.method {
            CloakMethod::MinimizedFallback { saved_normal_rect_px, .. } => saved_normal_rect_px,
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn insert_test_cloak_entry(&mut self, hwnd: isize, method: CloakMethod) {
        self.entries.insert(hwnd, WindowCloakEntry { hwnd, method });
    }

    #[cfg(test)]
    pub(super) fn insert_test_clean_orig_style(
        &mut self,
        hwnd: isize,
        ex_style: isize,
        lwa: Option<SavedLayeredAttributes>,
    ) {
        self.clean_orig_ex_styles.insert(hwnd, (ex_style, lwa));
    }

    #[cfg(test)]
    pub(super) fn has_clean_orig_style(&self, hwnd: isize) -> bool {
        self.clean_orig_ex_styles.contains_key(&hwnd)
    }
}

/// Breaks Windows foreground lock reliably (`AllowSetForegroundWindow` + temporary
/// `AttachThreadInput` + `HWND_TOP` Z-raise + `BringWindowToTop` + `SetForegroundWindow`).
///
/// Deliberately avoids pulsing `HWND_TOPMOST -> HWND_NOTOPMOST` on normal windows because raising
/// a non-topmost window into the topmost band briefly pierces the active `StageFlightCanvasWindow`
/// cover overlay and produces a visible post-landing flicker/jitter.
pub fn force_activate_stage_leader(raw_hwnd: isize) {
    if raw_hwnd == 0 {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return;
    }
    allow_set_foreground_window_any();
    if unsafe { IsIconic(hwnd).as_bool() } {
        // Async `SC_RESTORE` / `SW_SHOWMAXIMIZED` is still queued on the target thread: never
        // attach input threads or fire synchronous `SetWindowPos` ahead of it.
        return;
    }
    let cur_tid = unsafe { GetCurrentThreadId() };
    let fg = unsafe { GetForegroundWindow() };
    let fg_tid = if !fg.0.is_null() {
        unsafe { GetWindowThreadProcessId(fg, None) }
    } else {
        0
    };
    let target_tid = unsafe { GetWindowThreadProcessId(hwnd, None) };
    let attached_fg = fg_tid != 0
        && fg_tid != cur_tid
        && unsafe { AttachThreadInput(cur_tid, fg_tid, true) }.as_bool();
    let attached_target = target_tid != 0
        && target_tid != cur_tid
        && target_tid != fg_tid
        && unsafe { AttachThreadInput(cur_tid, target_tid, true) }.as_bool();

    let was_topmost = Win32LayeredWindowOps
        .get_ex_style(raw_hwnd)
        .is_some_and(|ex| (ex & (WS_EX_TOPMOST.0 as isize)) != 0);
    if !was_topmost {
        let z_flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, z_flags);
        }
    }
    unsafe {
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached_target {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

/// Classifies the incoming flight handoff policy for `raw_hwnd` without restoring it early.
///
/// Minimized (`IsIconic`) windows are NEVER un-minimized before or mid-flight because their
/// DComp/GPU swapchains or uncloaked frames would appear at the desktop target before the 3D
/// flight card lands. Instead, they stay minimized until landing (`tc == 1.0`), restore directly
/// underneath the 1:1 full-size opaque landed flight card, and use `NonPrewarmableHold180ms` so
/// the landed cover holds briefly until WGC detects a fresh live frame (capped at `80 ms`).
pub fn pre_warm_incoming_iconic_window(
    raw_hwnd: isize,
    _table: &mut WindowCloakTable,
    _wal: Option<&WatchdogShmGuard>,
) -> FlightHandoffPolicy {
    if raw_hwnd == 0 {
        return FlightHandoffPolicy::PreWarmedStandard;
    }
    if is_window_uipi_elevated(raw_hwnd) {
        return FlightHandoffPolicy::NonPrewarmableHold180ms;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    if unsafe { IsIconic(hwnd).as_bool() } {
        return FlightHandoffPolicy::NonPrewarmableHold180ms;
    }
    let ops = Win32LayeredWindowOps;
    let Some(orig_ex_style) = ops.get_ex_style(raw_hwnd) else {
        return FlightHandoffPolicy::NonPrewarmableHold180ms;
    };
    let had_layered = (orig_ex_style & WS_EX_LAYERED_BIT) != 0;
    let saved_lwa = had_layered
        .then(|| ops.get_layered_attributes(raw_hwnd))
        .flatten();
    let dcomp_unreliable = window_has_unreliable_layered_dcomp(hwnd);
    choose_flight_handoff_policy_for_surface(
        orig_ex_style,
        saved_lwa.is_some(),
        false,
        dcomp_unreliable,
        false,
    )
}

pub fn cloak_window_zero_flicker(
    raw_hwnd: isize,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) -> bool {
    if raw_hwnd == 0 || table.contains(raw_hwnd) {
        return table.contains(raw_hwnd);
    }
    let ops = Win32LayeredWindowOps;
    if !ops.is_window(raw_hwnd) {
        return false;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    let is_elevated_uipi = is_window_uipi_elevated(raw_hwnd);
    let trans_flag = if !is_elevated_uipi {
        let one: u32 = 1;
        let trans_ok = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&one as *const u32).cast(),
                size_of::<u32>() as u32,
            )
        }
        .is_ok();
        if trans_ok {
            CLOAK_FLAG_TRANSITIONS_DISABLED
        } else {
            0
        }
    } else {
        0
    };

    // In-process NanoDock app windows use `WS_EX_NOREDIRECTIONBITMAP` (DirectComposition).
    // Never fall through to `try_cloak_dwm_fallback` (`DWMWA_CLOAK = 1`), which succeeds for
    // own-process windows and would leave an invisible hit-testing wall on the desktop while
    // causing `WindowTracker` to evict the window from the Dock. Already-minimized (`IsIconic`)
    // windows must also stay on `MinimizedFallback` so we never issue `SWP_FRAMECHANGED` against
    // a minimizing window or lose its `WPF_RESTORETOMAXIMIZED` restore state.
    let already_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let dcomp_unreliable =
        window_has_unreliable_layered_dcomp(hwnd) || shell_win32::is_own_app_window(raw_hwnd);
    if !should_bypass_layered_cloak(already_iconic, is_elevated_uipi, dcomp_unreliable) {
        if try_cloak_layered_alpha(
            raw_hwnd,
            hwnd,
            trans_flag,
            is_elevated_uipi,
            dcomp_unreliable,
            table,
            wal,
        ) {
            return true;
        }
        if try_cloak_dwm_fallback(raw_hwnd, hwnd, trans_flag, table, wal) {
            return true;
        }
    }
    try_cloak_minimize_fallback(raw_hwnd, hwnd, trans_flag, is_elevated_uipi, table, wal)
}

fn try_cloak_layered_alpha(
    raw_hwnd: isize,
    hwnd: HWND,
    trans_flag: u32,
    is_elevated_uipi: bool,
    dcomp_unreliable: bool,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) -> bool {
    let ops = Win32LayeredWindowOps;
    let Some(raw_ex_style) = ops.get_ex_style(raw_hwnd) else {
        return false;
    };
    let (orig_ex_style, saved_lwa) = if let Some(&(clean_ex, clean_lwa)) = table.clean_orig_ex_styles.get(&raw_hwnd) {
        (sanitize_captured_orig_ex_style(clean_ex), clean_lwa)
    } else {
        let had = (raw_ex_style & WS_EX_LAYERED_BIT) != 0;
        let lwa = had
            .then(|| ops.get_layered_attributes(raw_hwnd))
            .flatten()
            .filter(|s| s.alpha > 2);
        (sanitize_captured_orig_ex_style(raw_ex_style), lwa)
    };
    let had_layered = (orig_ex_style & WS_EX_LAYERED_BIT) != 0;
    if select_cloak_strategy_for_surface(
        orig_ex_style,
        saved_lwa.is_some(),
        is_elevated_uipi,
        dcomp_unreliable,
    ) != CloakStrategy::LayeredAlpha
    {
        return false;
    }
    let wal_flags = trans_flag
        | if had_layered {
            CLOAK_FLAG_HAD_LAYERED
        } else {
            CLOAK_FLAG_ADDED_LAYERED
        };
    let packed_lwa = saved_lwa
        .map(|s| (s.alpha as u32) | ((s.flags & 0xFF) << 8))
        .unwrap_or(255);
    if let Some(shm) = wal {
        shm.table().wal_arm_slot(raw_hwnd, orig_ex_style as i32, wal_flags, packed_lwa);
    }
    let cloaked_ex = orig_ex_style | WS_EX_LAYERED_BIT | (WS_EX_TRANSPARENT.0 as isize);
    if ops.set_ex_style(raw_hwnd, cloaked_ex) {
        let lwa_ok = unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA).is_ok()
                || SetLayeredWindowAttributes(hwnd, COLORREF(0), CLOAK_LAYERED_ALPHA, LWA_ALPHA)
                    .is_ok()
        };
        if lwa_ok {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                let _ = RedrawWindow(
                    Some(hwnd),
                    None,
                    None,
                    RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
                );
            }
            table.entries.insert(
                raw_hwnd,
                WindowCloakEntry {
                    hwnd: raw_hwnd,
                    method: CloakMethod::LayeredAlpha {
                        orig_ex_style,
                        orig_layered: saved_lwa,
                    },
                },
            );
            return true;
        }
        let _ = ops.set_ex_style(raw_hwnd, orig_ex_style);
    }
    if let Some(shm) = wal {
        shm.table().wal_release_slot(raw_hwnd);
    }
    false
}

fn try_cloak_dwm_fallback(
    raw_hwnd: isize,
    hwnd: HWND,
    trans_flag: u32,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) -> bool {
    let one: u32 = 1;
    if let Some(shm) = wal {
        shm.table().wal_arm_slot(raw_hwnd, 0, CLOAK_FLAG_DWM_CLOAK | trans_flag, 255);
    }
    let ok = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&one as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok();
    if ok {
        table.entries.insert(
            raw_hwnd,
            WindowCloakEntry {
                hwnd: raw_hwnd,
                method: CloakMethod::DwmCloak,
            },
        );
        return true;
    }
    if let Some(shm) = wal {
        shm.table().wal_release_slot(raw_hwnd);
    }
    false
}

fn try_cloak_minimize_fallback(
    raw_hwnd: isize,
    hwnd: HWND,
    trans_flag: u32,
    is_elevated_uipi: bool,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) -> bool {
    let mut wp = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let already_iconic = unsafe { IsIconic(hwnd).as_bool() };
    let is_zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    let cached_max_hint = already_iconic
        && table
            .last_known_maximized
            .get(&raw_hwnd)
            .copied()
            .unwrap_or(false);
    let (saved_normal_rect_px, was_maximized) = if unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_ok()
    {
        let rect_opt = super::filter::query_window_normal_screen_rect_px(hwnd, &wp, None);
        let was_max =
            detect_was_maximized_for_cloak(wp.showCmd, wp.flags.0, is_zoomed) || cached_max_hint;
        (rect_opt, was_max)
    } else {
        (None, is_zoomed || cached_max_hint)
    };
    if !already_iconic {
        table.last_known_maximized.insert(raw_hwnd, was_maximized);
    }

    if let Some(shm) = wal {
        shm.table().wal_arm_slot(raw_hwnd, 0, CLOAK_FLAG_MINIMIZED | trans_flag, 255);
    }

    let ok = if unsafe { IsIconic(hwnd).as_bool() } {
        true
    } else {
        let _min_sup = MinAnimateSuppressor::acquire_with_delay(MIN_ANIMATE_ASYNC_OP_DELAY);
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
        let has_sysmenu = (style & WS_SYSMENU.0) != 0;
        match choose_minimize_cloak_path(is_elevated_uipi) {
            MinimizeCloakPath::PostSysCommandFirst => {
                // UIPI permits `PostMessageW(WM_SYSCOMMAND, SC_MINIMIZE)` across integrity levels
                // for elevated apps like `argus-admin.exe` where `ShowWindowAsync` fails.
                let posted = unsafe {
                    PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0))
                }
                .is_ok();
                if posted && !has_sysmenu {
                    // Frameless elevated tools without `WS_SYSMENU` may ignore `SC_MINIMIZE`;
                    // keep `ShowWindowAsync` as best-effort secondary nudge.
                    unsafe { let _ = ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE); }
                }
                posted || unsafe { ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE).as_bool() }
            }
            MinimizeCloakPath::ShowWindowAsyncFirst => {
                let minimized = unsafe { ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE).as_bool() };
                minimized
                    || unsafe {
                        PostMessageW(
                            Some(hwnd),
                            WM_SYSCOMMAND,
                            WPARAM(SC_MINIMIZE as usize),
                            LPARAM(0),
                        )
                    }
                    .is_ok()
            }
        }
    };
    if ok {
        table.entries.insert(
            raw_hwnd,
            WindowCloakEntry {
                hwnd: raw_hwnd,
                method: CloakMethod::MinimizedFallback {
                    saved_normal_rect_px,
                    was_maximized,
                },
            },
        );
        return true;
    }
    if let Some(shm) = wal {
        shm.table().wal_release_slot(raw_hwnd);
    }
    false
}


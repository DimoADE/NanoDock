//! Configuration & geometry conversions between `nano-config::NanoIslandPreferences`,
//! `crate::ui`, and `shell-compositor::island_surface`.

use std::time::{SystemTime, UNIX_EPOCH};

use nano_config::{DockEdge, NanoIslandPreferences};
use shell_compositor::island_surface::{
    IslandDockEdge, IslandHorizontalAlign, apply_oled_shift_for_edge_px,
};
use shell_compositor::{BackdropStyle, RectPx};
use shell_ui::MenuBarTriggerKind;
use shell_ui::menubar::{
    application_trigger_rects, menubar_trigger_rects_dip, menubar_trigger_rects_dip_for_monitor,
};

use crate::ui::{
    IslandPhase, IslandStyleMode, NanoIslandConfig, NanoIslandV2Config, compute_oled_shift_dip,
};

/// Minimum breathing margin (DIP) kept between MenuBar menus/tray icons and a fused NanoIsland.
const MENUBAR_FUSION_CLEARANCE_DIP: f32 = 12.0;
/// Breathing clearance (DIP) added on each side of a floating compact NanoIsland capsule when
/// top-bar tray icons avoid it.
const TRAY_AVOID_CAPSULE_CLEARANCE_DIP: f32 = 8.0;
/// Breathing clearance (DIP) added on each side of a flush EdgeNotch NanoIsland (clearing concave ears).
const TRAY_AVOID_NOTCH_CLEARANCE_DIP: f32 = 14.0;

/// Computes the MenuBar-local horizontal avoidance span `[left_dip, right_dip]` on `monitor_hmon`
/// occupied by a visible top-edge NanoIsland, or `None` when NanoIsland is disabled, hidden
/// (`HiddenEdge`, user-hidden, ecology-suppressed, screenshot-yielded), or docked off the top edge.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_island_menubar_avoidance_dip(
    enabled: bool,
    visible: bool,
    screenshot_yielded: bool,
    phase: IslandPhase,
    dock_mode: u32,
    edge_notch_flush: bool,
    monitor_hmon: isize,
    monitor_bounds_px: RectPx,
    dpi_scale: f32,
    compact_capsule_px: Option<RectPx>,
    im_wing_px: Option<RectPx>,
) -> Option<(isize, [f32; 2])> {
    if !enabled
        || !visible
        || screenshot_yielded
        || phase == IslandPhase::HiddenEdge
    {
        return None;
    }
    let edge = dock_mode_to_compositor_edge(dock_mode);
    if !matches!(
        edge,
        IslandDockEdge::TopMenubarFusion | IslandDockEdge::TopFloating
    ) {
        return None;
    }
    let cap = compact_capsule_px?;
    if cap.is_empty() || monitor_bounds_px.is_empty() {
        return None;
    }
    let mut left_px = cap.left;
    let mut right_px = cap.right;
    if let Some(wing) = im_wing_px
        && !wing.is_empty()
    {
        left_px = left_px.min(wing.left);
        right_px = right_px.max(wing.right);
    }
    let dpi = if dpi_scale.is_finite() && dpi_scale >= 0.5 {
        dpi_scale
    } else {
        1.0
    };
    let clearance = if edge_notch_flush {
        TRAY_AVOID_NOTCH_CLEARANCE_DIP
    } else {
        TRAY_AVOID_CAPSULE_CLEARANCE_DIP
    };
    let bar_w_dip = (monitor_bounds_px.width() as f32) / dpi;
    let left_dip =
        (((left_px - monitor_bounds_px.left) as f32) / dpi - clearance).clamp(0.0, bar_w_dip);
    let right_dip =
        (((right_px - monitor_bounds_px.left) as f32) / dpi + clearance).clamp(0.0, bar_w_dip);
    (right_dip - left_dip > 1.0).then_some((monitor_hmon, [left_dip, right_dip]))
}

/// Converts persistent [`NanoIslandPreferences`] into pure-UI [`NanoIslandConfig`].
#[inline]
pub(crate) fn prefs_to_ui_config(prefs: &NanoIslandPreferences) -> NanoIslandConfig {
    NanoIslandConfig::from_preferences(prefs)
}

/// Converts persistent [`NanoIslandPreferences`] v2/v3 modular switches, ordering, and display
/// protection flags into pure-UI [`NanoIslandV2Config`].
#[inline]
pub(crate) fn prefs_to_v2_config(prefs: &NanoIslandPreferences) -> NanoIslandV2Config {
    NanoIslandV2Config::from_preferences(prefs)
}

/// Applies OLED anti-burn-in pixel shifting to a compact island rectangle while respecting the
/// attached screen edge (`EdgeNotch` suppresses perpendicular shift so concave ears never detach).
pub(crate) fn apply_compact_oled_shift_for_edge_px(
    rect_px: RectPx,
    monitor_bounds_px: RectPx,
    dpi_scale: f32,
    edge: IslandDockEdge,
    flush_to_edge: bool,
    enabled: bool,
) -> (RectPx, (f32, f32)) {
    if !enabled {
        return (rect_px, (0.0, 0.0));
    }
    let scale = if dpi_scale.is_finite() && dpi_scale >= 0.5 {
        dpi_scale
    } else {
        1.0
    };
    let horizontal = !matches!(
        edge,
        IslandDockEdge::LeftVertical | IslandDockEdge::RightVertical
    );
    let bucket = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 60)
        .unwrap_or(0);
    let (raw_dx_dip, raw_dy_dip) = compute_oled_shift_dip(bucket, horizontal);
    let (dx_dip, dy_dip) = if flush_to_edge {
        if horizontal {
            (raw_dx_dip, 0.0)
        } else {
            (0.0, raw_dy_dip)
        }
    } else {
        (raw_dx_dip, raw_dy_dip)
    };
    let dx_px = (dx_dip * scale).round() as i32;
    let dy_px = (dy_dip * scale).round() as i32;
    (
        apply_oled_shift_for_edge_px(
            rect_px,
            dx_px,
            dy_px,
            edge,
            flush_to_edge,
            monitor_bounds_px,
        ),
        (dx_dip, dy_dip),
    )
}

/// Applies OLED anti-burn-in pixel shifting to a compact island rectangle when enabled, returning
/// `(shifted_rect_px, shift_dip)` clamped safely inside `monitor_bounds_px`.
#[cfg(test)]
pub(crate) fn apply_compact_oled_shift_px(
    rect_px: RectPx,
    monitor_bounds_px: RectPx,
    dpi_scale: f32,
    horizontal: bool,
    enabled: bool,
) -> (RectPx, (f32, f32)) {
    let edge = if horizontal {
        IslandDockEdge::TopFloating
    } else {
        IslandDockEdge::LeftVertical
    };
    apply_compact_oled_shift_for_edge_px(
        rect_px,
        monitor_bounds_px,
        dpi_scale,
        edge,
        false,
        enabled,
    )
}

/// Converts `NanoIslandPreferences::dock_mode` (`0`=Top, `2`=Left, `3`=Right, `4`=Bottom;
/// legacy `1` resolves to Top) to compositor [`IslandDockEdge`].
#[inline]
pub(crate) const fn dock_mode_to_compositor_edge(dock_mode: u32) -> IslandDockEdge {
    match dock_mode {
        2 => IslandDockEdge::LeftVertical,
        3 => IslandDockEdge::RightVertical,
        4 => IslandDockEdge::BottomEdge,
        _ => IslandDockEdge::TopMenubarFusion,
    }
}

/// Converts compositor [`IslandDockEdge`] back to persistent `dock_mode` (`0`=Top, `2`=Left,
/// `3`=Right, `4`=Bottom).
#[inline]
pub(crate) const fn compositor_edge_to_dock_mode(edge: IslandDockEdge) -> u32 {
    match edge {
        IslandDockEdge::TopMenubarFusion | IslandDockEdge::TopFloating => 0,
        IslandDockEdge::LeftVertical => 2,
        IslandDockEdge::RightVertical => 3,
        IslandDockEdge::BottomEdge => 4,
    }
}

/// Converts `NanoIslandPreferences::horizontal_align` (`0..=2`) to [`IslandHorizontalAlign`].
#[inline]
pub(crate) const fn align_to_compositor_align(align: u32) -> IslandHorizontalAlign {
    match align {
        1 => IslandHorizontalAlign::Left,
        2 => IslandHorizontalAlign::Right,
        _ => IslandHorizontalAlign::Center,
    }
}

/// Converts [`IslandHorizontalAlign`] back to persistent `horizontal_align` (`0..=2`).
#[inline]
pub(crate) const fn compositor_align_to_pref(align: IslandHorizontalAlign) -> u32 {
    match align {
        IslandHorizontalAlign::Center => 0,
        IslandHorizontalAlign::Left => 1,
        IslandHorizontalAlign::Right => 2,
    }
}

/// Maps NanoDock's active screen edge onto [`IslandDockEdge`] for overlap avoidance.
#[inline]
pub(crate) const fn dock_edge_to_island_edge(edge: DockEdge) -> IslandDockEdge {
    match edge {
        DockEdge::Left => IslandDockEdge::LeftVertical,
        DockEdge::Right => IslandDockEdge::RightVertical,
        DockEdge::Bottom => IslandDockEdge::BottomEdge,
    }
}

/// Selects the DirectComposition `HostBackdrop` style matching NanoIsland material settings.
#[inline]
pub(crate) fn island_backdrop_style(
    blur_percent: u32,
    style_mode: IslandStyleMode,
) -> BackdropStyle {
    match style_mode {
        IslandStyleMode::LiquidGlass => BackdropStyle::dock_liquid_glass(blur_percent),
        IslandStyleMode::Frosted | IslandStyleMode::FloatingCloud => BackdropStyle::regular_glass(),
        IslandStyleMode::Classic | IslandStyleMode::CreamWarm => BackdropStyle::clear_glass(),
    }
}

/// Returns `true` ONLY when DirectComposition `HostBackdrop` should be active (Liquid Glass,
/// Frosted Glass, or Floating Cloud with Reduce Transparency disabled). Classic, Cream Warm, and
/// Reduce Transparency disable it.
#[inline]
pub(crate) const fn should_enable_island_backdrop(
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
) -> bool {
    matches!(
        style_mode,
        IslandStyleMode::LiquidGlass | IslandStyleMode::Frosted | IslandStyleMode::FloatingCloud
    ) && !reduce_transparency
}

/// Returns `true` when NanoIsland should stream live desktop pixels into `OpticalCompositor`'s
/// `lens_source` (`BackdropCapture`) for real-time Snell bevel refraction and chromatic dispersion.
#[inline]
pub(crate) const fn should_use_island_optical_lens(
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
) -> bool {
    matches!(
        style_mode,
        IslandStyleMode::LiquidGlass | IslandStyleMode::FloatingCloud
    ) && !reduce_transparency
}

/// Returns `true` when DWM `HostBackdrop` should be suppressed because the live GPU optical lens
/// is already supplying Liquid Glass blur + refraction (eliminating DWM + Optical double blur),
/// matching Dock's `should_hide_dock_host_backdrop_for_optical_lens`.
#[inline]
pub(crate) const fn should_hide_island_host_backdrop_for_optical_lens(
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
    has_live_lens_frame: bool,
) -> bool {
    should_use_island_optical_lens(style_mode, reduce_transparency) && has_live_lens_frame
}

/// Computes the screen-space physical-pixel lens capture rect `[left, top, right, bottom]`
/// covering the primary island capsule and any visible companion surfaces (detached bridge pill,
/// alert banner, IM side-wing), padded with a `24 DIP` bleed cushion for Snell refraction sampling.
pub(crate) fn compute_island_lens_rect_px(
    win_rect_px: RectPx,
    dpi_scale: f32,
    primary_dip: [f32; 4],
    extras_dip: &[Option<[f32; 4]>],
) -> [i32; 4] {
    let scale = dpi_scale.max(0.5);
    let mut x0 = primary_dip[0];
    let mut y0 = primary_dip[1];
    let mut x1 = primary_dip[0] + primary_dip[2].max(0.0);
    let mut y1 = primary_dip[1] + primary_dip[3].max(0.0);
    for extra in extras_dip.iter().flatten() {
        if extra[2] > 0.5 && extra[3] > 0.5 {
            x0 = x0.min(extra[0]);
            y0 = y0.min(extra[1]);
            x1 = x1.max(extra[0] + extra[2]);
            y1 = y1.max(extra[1] + extra[3]);
        }
    }
    let bleed_px = (24.0 * scale).ceil() as i32;
    let l = (win_rect_px.left + (x0 * scale).floor() as i32 - bleed_px).max(win_rect_px.left);
    let t = (win_rect_px.top + (y0 * scale).floor() as i32 - bleed_px).max(win_rect_px.top);
    let r = (win_rect_px.left + (x1 * scale).ceil() as i32 + bleed_px).min(win_rect_px.right);
    let b = (win_rect_px.top + (y1 * scale).ceil() as i32 + bleed_px).min(win_rect_px.bottom);
    if r > l && b > t {
        [l, t, r, b]
    } else {
        [
            win_rect_px.left,
            win_rect_px.top,
            win_rect_px.right,
            win_rect_px.bottom,
        ]
    }
}

/// Snapshot of live per-monitor fullscreen / maximized window state and auto-detected game
/// executables pushed from `shell-app` into NanoIsland's display & shield policy engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IslandEcologySnapshot {
    pub fullscreen_monitors: Vec<isize>,
    pub maximized_monitors: Vec<isize>,
    pub covering_apps: Vec<shell_win32::MonitorCoveringApp>,
    pub discovered_game_exes: Vec<String>,
    /// Live foreground window monitor (`HMONITOR`) used to scope system-wide `QUNS` states
    /// (`QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_PRESENTATION_MODE`) to their actual monitor.
    pub foreground_monitor: Option<isize>,
}

/// Returns `true` when system-wide `SHQueryUserNotificationState` (`QUNS`) applies to
/// `target_monitor` rather than belonging exclusively to a different monitor on a multi-display
/// desktop.
#[inline]
pub(crate) fn quns_applies_to_monitor(
    target_monitor: isize,
    ecology: &IslandEcologySnapshot,
) -> bool {
    if target_monitor == 0 {
        return true;
    }
    if !ecology.fullscreen_monitors.is_empty() {
        return ecology.fullscreen_monitors.contains(&target_monitor);
    }
    if let Some(fg_mon) = ecology.foreground_monitor
        && fg_mon != 0
    {
        return fg_mon == target_monitor;
    }
    true
}

/// Returns `true` when Windows `SHQueryUserNotificationState` reports exclusive D3D fullscreen
/// (`QUNS_RUNNING_D3D_FULL_SCREEN = 3`) or presentation mode (`QUNS_PRESENTATION_MODE = 4`).
#[inline]
pub(crate) const fn is_quns_fullscreen_or_presentation(quns_state: i32) -> bool {
    matches!(quns_state, 3 | 4)
}

/// Pure policy check determining whether NanoIsland should be completely shielded (no edge
/// trigger strip) on `target_monitor`.
///
/// Active only when `prefs.shield_apps_enabled` is `true` and a fullscreen or maximized window
/// on `target_monitor` matches either a user-added app in `prefs.shield_apps` or an auto-detected
/// game not dismissed in `prefs.shield_ignored_games` (or exclusive D3D fullscreen `QUNS == 3`).
pub(crate) fn should_suppress_island_for_ecology(
    prefs: &NanoIslandPreferences,
    target_monitor: isize,
    ecology: &IslandEcologySnapshot,
    quns_state: i32,
) -> bool {
    if !prefs.enabled {
        return true;
    }
    if !prefs.shield_apps_enabled {
        return false;
    }
    let matches_monitor = |mon: isize| target_monitor == 0 || mon == target_monitor;
    for app in &ecology.covering_apps {
        if !matches_monitor(app.monitor_id) || !(app.is_fullscreen || app.is_maximized) {
            continue;
        }
        if prefs.is_shield_app(&app.exe_name) {
            return true;
        }
        let is_game = app.is_auto_detected_game
            || (!app.exe_name.is_empty()
                && ecology
                    .discovered_game_exes
                    .iter()
                    .any(|g| g.eq_ignore_ascii_case(&app.exe_name)));
        if is_game && !prefs.is_ignored_shield_game(&app.exe_name) {
            return true;
        }
    }
    if quns_state == 3 && quns_applies_to_monitor(target_monitor, ecology) {
        let ignored_on_target = ecology
            .covering_apps
            .iter()
            .filter(|app| matches_monitor(app.monitor_id) && app.is_fullscreen)
            .any(|app| prefs.is_ignored_shield_game(&app.exe_name));
        if !ignored_on_target {
            return true;
        }
    }
    false
}

/// Pure policy check determining whether a fullscreen application or game is currently occupying
/// `target_monitor` for [`nano_config::IslandDisplayMode::HideInFullscreen`] (collapsing to the
/// `HiddenEdge` trigger strip rather than completely shielding the island).
pub(crate) fn should_edge_hide_island_for_ecology(
    target_monitor: isize,
    ecology: &IslandEcologySnapshot,
    quns_state: i32,
) -> bool {
    if is_quns_fullscreen_or_presentation(quns_state)
        && quns_applies_to_monitor(target_monitor, ecology)
    {
        return true;
    }
    if (target_monitor != 0 && ecology.fullscreen_monitors.contains(&target_monitor))
        || (target_monitor == 0 && !ecology.fullscreen_monitors.is_empty())
    {
        return true;
    }
    let matches_monitor = |mon: isize| target_monitor == 0 || mon == target_monitor;
    ecology.covering_apps.iter().any(|app| {
        matches_monitor(app.monitor_id)
            && (app.is_fullscreen
                || app.is_auto_detected_game
                || (!app.exe_name.is_empty()
                    && ecology
                        .discovered_game_exes
                        .iter()
                        .any(|g| g.eq_ignore_ascii_case(&app.exe_name))))
    })
}

fn query_trigger_rects(monitor_id: isize, is_primary: bool, kind: MenuBarTriggerKind) -> Vec<[f32; 4]> {
    let rects = menubar_trigger_rects_dip_for_monitor(monitor_id, kind, f32::NAN);
    if rects.is_empty() && is_primary {
        menubar_trigger_rects_dip(kind, f32::NAN)
    } else {
        rects
    }
}

/// Computes the live MenuBar safe center gap `[left_px, right_px]` in virtual-screen X coordinates
/// by measuring the rightmost left-side menu trigger and leftmost right-side tray/status trigger.
pub(crate) fn compute_menubar_safe_center_gap_px(
    monitor_id: isize,
    is_primary: bool,
    monitor_bounds_px: RectPx,
    scale: f32,
) -> Option<[i32; 2]> {
    if monitor_bounds_px.is_empty() {
        return None;
    }
    let s = if scale.is_finite() && scale >= 0.5 {
        scale
    } else {
        1.0
    };
    let bar_width_dip = monitor_bounds_px.width() as f32 / s;
    let mut left_edge_dip = 0.0_f32;
    for kind in [
        MenuBarTriggerKind::AppleMenu,
        MenuBarTriggerKind::WindowMenu,
        MenuBarTriggerKind::WorkspaceMenu,
        MenuBarTriggerKind::Widgets,
    ] {
        for r in query_trigger_rects(monitor_id, is_primary, kind) {
            left_edge_dip = left_edge_dip.max(r[0] + r[2]);
        }
    }
    let mut app_rects = application_trigger_rects(monitor_id);
    if app_rects.is_empty() && is_primary {
        app_rects = application_trigger_rects(0);
    }
    for r in app_rects {
        left_edge_dip = left_edge_dip.max(r[0] + r[2]);
    }

    let mut right_edge_dip = bar_width_dip;
    for kind in [
        MenuBarTriggerKind::Ime,
        MenuBarTriggerKind::Network,
        MenuBarTriggerKind::Battery,
        MenuBarTriggerKind::ControlCenter,
        MenuBarTriggerKind::Clock,
    ] {
        for r in query_trigger_rects(monitor_id, is_primary, kind) {
            if r[0] > 0.0 {
                right_edge_dip = right_edge_dip.min(r[0]);
            }
        }
    }

    if left_edge_dip <= 0.0 && right_edge_dip >= bar_width_dip {
        return None;
    }
    let safe_l_dip = (left_edge_dip + MENUBAR_FUSION_CLEARANCE_DIP).min(bar_width_dip);
    let safe_r_dip = (right_edge_dip - MENUBAR_FUSION_CLEARANCE_DIP).max(0.0);
    if safe_r_dip <= safe_l_dip + 48.0 {
        return None;
    }
    let left_px = monitor_bounds_px.left + (safe_l_dip * s).round() as i32;
    let right_px = monitor_bounds_px.left + (safe_r_dip * s).round() as i32;
    (right_px > left_px).then_some([left_px, right_px])
}

/// Returns `true` when `outer` completely encloses `inner` padded by `pad_px` (clamped to `mon`).
#[inline]
pub(super) fn rect_encloses_with_pad(outer: RectPx, inner: RectPx, mon: RectPx, pad_px: i32) -> bool {
    let need_l = inner.left.saturating_sub(pad_px).max(mon.left);
    let need_t = inner.top.saturating_sub(pad_px).max(mon.top);
    let need_r = inner.right.saturating_add(pad_px).min(mon.right);
    let need_b = inner.bottom.saturating_add(pad_px).min(mon.bottom);
    outer.left <= need_l && outer.top <= need_t && outer.right >= need_r && outer.bottom >= need_b
}

#[cfg(test)]
mod avoidance_tests {
    use super::*;

    #[test]
    fn menubar_avoidance_only_active_when_enabled_visible_top_and_not_hidden_edge() {
        let mon = RectPx::new(0, 0, 1920, 1080);
        let cap = Some(RectPx::new(820, 0, 1100, 32));
        let active = compute_island_menubar_avoidance_dip(
            true,
            true,
            false,
            IslandPhase::Compact,
            0,
            false,
            42,
            mon,
            1.0,
            cap,
            None,
        );
        assert_eq!(active, Some((42, [812.0, 1108.0])));

        // EdgeNotch adds wider concave-ear clearance.
        let notch = compute_island_menubar_avoidance_dip(
            true,
            true,
            false,
            IslandPhase::Compact,
            0,
            true,
            42,
            mon,
            1.0,
            cap,
            None,
        );
        assert_eq!(notch, Some((42, [806.0, 1114.0])));

        // Disabled -> None.
        assert_eq!(
            compute_island_menubar_avoidance_dip(
                false, true, false, IslandPhase::Compact, 0, false, 42, mon, 1.0, cap, None
            ),
            None
        );
        // HiddenEdge (auto-hidden) -> None.
        assert_eq!(
            compute_island_menubar_avoidance_dip(
                true, true, false, IslandPhase::HiddenEdge, 0, false, 42, mon, 1.0, cap, None
            ),
            None
        );
        // User hidden / ecology suppressed -> None.
        assert_eq!(
            compute_island_menubar_avoidance_dip(
                true, false, false, IslandPhase::Compact, 0, false, 42, mon, 1.0, cap, None
            ),
            None
        );
        // Docked to left/right/bottom -> None.
        for dock_mode in [2, 3, 4] {
            assert_eq!(
                compute_island_menubar_avoidance_dip(
                    true, true, false, IslandPhase::Compact, dock_mode, false, 42, mon, 1.0, cap, None
                ),
                None
            );
        }
    }
}

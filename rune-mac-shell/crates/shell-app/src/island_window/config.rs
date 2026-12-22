//! Configuration & geometry conversions between `shell-win32::NanoIslandPreferences`,
//! `shell-ui::island`, and `shell-compositor::island_surface`.

use shell_compositor::island_surface::{IslandDockEdge, IslandHorizontalAlign};
use shell_compositor::{BackdropStyle, RectPx};
use shell_ui::MenuBarTriggerKind;
use shell_ui::island::{
    IslandAlign, IslandColorScheme, IslandDockMode, IslandExpandTrigger, IslandShapeStyle,
    IslandStyleMode, NanoIslandConfig,
};
use shell_ui::menubar::{
    application_trigger_rects, menubar_trigger_rects_dip, menubar_trigger_rects_dip_for_monitor,
};
use shell_win32::{DockEdge, NanoIslandPreferences};

/// Minimum breathing margin (DIP) kept between MenuBar menus/tray icons and a fused NanoIsland.
const MENUBAR_FUSION_CLEARANCE_DIP: f32 = 12.0;

/// Converts persistent [`NanoIslandPreferences`] into pure-UI [`NanoIslandConfig`].
pub(crate) fn prefs_to_ui_config(prefs: &NanoIslandPreferences) -> NanoIslandConfig {
    NanoIslandConfig {
        shape_style: IslandShapeStyle::from_pref(prefs.shape_style),
        style_mode: IslandStyleMode::from_pref(prefs.style_mode),
        color_scheme: IslandColorScheme::from_pref(prefs.color_scheme),
        dock_mode: IslandDockMode::from_pref(prefs.dock_mode),
        horizontal_align: IslandAlign::from_pref(prefs.horizontal_align),
        scale_percent: prefs.scale_percent.clamp(80, 140),
        expand_trigger: IslandExpandTrigger::from_pref(prefs.expand_trigger),
        hover_expand_delay_ms: prefs.hover_expand_delay_ms.clamp(100, 800),
        auto_hide: prefs.auto_hide,
        auto_hide_delay_secs: prefs.auto_hide_delay_secs.clamp(2, 30),
        hide_in_fullscreen: prefs.hide_in_fullscreen,
        hide_when_maximized: prefs.hide_when_maximized,
        enable_liquid_bridge: prefs.enable_liquid_bridge,
        show_media_lyrics: prefs.show_media_lyrics,
        show_network_speed: prefs.show_network_speed,
        show_system_hud: prefs.show_system_hud,
    }
}

/// Converts `NanoIslandPreferences::dock_mode` (`0..=4`) to compositor [`IslandDockEdge`].
#[inline]
pub(crate) const fn dock_mode_to_compositor_edge(dock_mode: u32) -> IslandDockEdge {
    match dock_mode {
        1 => IslandDockEdge::TopFloating,
        2 => IslandDockEdge::LeftVertical,
        3 => IslandDockEdge::RightVertical,
        4 => IslandDockEdge::BottomEdge,
        _ => IslandDockEdge::TopMenubarFusion,
    }
}

/// Converts compositor [`IslandDockEdge`] back to persistent `dock_mode` (`0..=4`).
#[inline]
pub(crate) const fn compositor_edge_to_dock_mode(edge: IslandDockEdge) -> u32 {
    match edge {
        IslandDockEdge::TopMenubarFusion => 0,
        IslandDockEdge::TopFloating => 1,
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
        IslandStyleMode::Frosted => BackdropStyle::regular_glass(),
        IslandStyleMode::Classic => BackdropStyle::clear_glass(),
    }
}

/// Returns `true` ONLY when DirectComposition `HostBackdrop` should be active (Liquid Glass or
/// Frosted Glass with Reduce Transparency disabled). Classic and Reduce Transparency disable it.
#[inline]
pub(crate) const fn should_enable_island_backdrop(
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
) -> bool {
    matches!(
        style_mode,
        IslandStyleMode::LiquidGlass | IslandStyleMode::Frosted
    ) && !reduce_transparency
}

/// Returns `true` when Windows `SHQueryUserNotificationState` reports exclusive D3D fullscreen
/// (`QUNS_RUNNING_D3D_FULL_SCREEN = 3`) or presentation mode (`QUNS_PRESENTATION_MODE = 4`).
#[inline]
pub(crate) const fn is_quns_fullscreen_or_presentation(quns_state: i32) -> bool {
    matches!(quns_state, 3 | 4)
}

/// Pure policy check determining whether NanoIsland should temporarily yield/hide on
/// `target_monitor` based on fullscreen, QUNS, and foreground maximized-window state.
pub(crate) fn should_suppress_island_for_ecology(
    prefs: &NanoIslandPreferences,
    target_monitor: isize,
    fullscreen_monitors: &[isize],
    maximized_monitors: &[isize],
    quns_state: i32,
) -> bool {
    if !prefs.enabled {
        return true;
    }
    if prefs.hide_in_fullscreen
        && (is_quns_fullscreen_or_presentation(quns_state)
            || (target_monitor != 0 && fullscreen_monitors.contains(&target_monitor))
            || (target_monitor == 0 && !fullscreen_monitors.is_empty()))
    {
        return true;
    }
    if prefs.hide_when_maximized
        && ((target_monitor != 0 && maximized_monitors.contains(&target_monitor))
            || (target_monitor == 0 && !maximized_monitors.is_empty()))
    {
        return true;
    }
    false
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

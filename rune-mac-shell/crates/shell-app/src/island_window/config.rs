//! Configuration & geometry conversions between `shell-win32::NanoIslandPreferences`,
//! `shell-ui::island`, and `shell-compositor::island_surface`.

use std::time::{SystemTime, UNIX_EPOCH};

use shell_compositor::island_surface::{
    IslandDockEdge, IslandHorizontalAlign, apply_oled_shift_for_edge_px,
};
use shell_compositor::{BackdropStyle, RectPx};
use shell_island_core::{
    DEFAULT_PAGE_ORDER, DEFAULT_RESIDENT_ORDER, IslandResidentKind, expand_legacy_page_order,
};
use shell_ui::MenuBarTriggerKind;
use shell_ui::island::{
    IslandAlign, IslandColorScheme, IslandDockMode, IslandExpandTrigger, IslandShapeStyle,
    IslandStyleMode, NanoIslandConfig, NanoIslandV2Config, compute_oled_shift_dip,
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
        scale_percent: 100,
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
        media_source_mode: prefs.media_source_mode.min(6),
        media_lyric_font_size: prefs.media_lyric_font_size.clamp(10, 18),
        media_lyric_offset_ms: prefs.media_lyric_offset_ms.clamp(-5000, 5000),
        media_online_lyrics: prefs.media_online_lyrics,
    }
}

/// Converts persistent [`NanoIslandPreferences`] v2/v3 modular switches, ordering, and display
/// protection flags into pure-UI [`NanoIslandV2Config`].
pub(crate) fn prefs_to_v2_config(prefs: &NanoIslandPreferences) -> NanoIslandV2Config {
    let page_order: Vec<String> = if prefs.page_order.is_empty() {
        DEFAULT_PAGE_ORDER.iter().map(|s| (*s).to_owned()).collect()
    } else {
        expand_legacy_page_order(&prefs.page_order)
    };
    let mut resident_order: Vec<IslandResidentKind> = prefs
        .resident_order
        .iter()
        .filter_map(|key| IslandResidentKind::from_key(key))
        .collect();
    if resident_order.is_empty() {
        resident_order = DEFAULT_RESIDENT_ORDER.to_vec();
    }
    let enable_shelf_clip = prefs.enable_shelf || prefs.enable_clipboard;
    let enable_daily = prefs.enable_calendar || prefs.enable_todos || prefs.enable_health;
    let enable_ai = prefs.enable_ai_quota || prefs.enable_ai_agents;
    NanoIslandV2Config {
        enable_calendar: prefs.enable_calendar,
        enable_todos: prefs.enable_todos,
        enable_health: prefs.enable_health,
        enable_shelf: prefs.enable_shelf,
        enable_clipboard: prefs.enable_clipboard,
        enable_mail: prefs.enable_mail,
        enable_ai_quota: prefs.enable_ai_quota,
        enable_ai_agents: prefs.enable_ai_agents,
        enable_performance: prefs.enable_performance,
        enable_devices: prefs.enable_devices,
        enable_network: prefs.enable_network,
        enable_messages: prefs.enable_messages,
        enable_privacy: prefs.enable_privacy,
        enable_shelf_clip,
        enable_daily,
        enable_ai,
        oled_pixel_shift: prefs.oled_pixel_shift,
        exclude_from_capture: prefs.exclude_from_capture,
        show_resident_clock: prefs.show_resident_clock,
        show_resident_lunar: prefs.show_resident_lunar,
        show_resident_weather: prefs.show_resident_weather,
        show_resident_music_wave: prefs.show_resident_music_wave,
        resident_lyric_takeover: prefs.resident_lyric_takeover,
        show_resident_ai: prefs.show_resident_ai,
        show_resident_focus: prefs.show_resident_focus,
        show_resident_performance: prefs.show_resident_performance,
        show_resident_bluetooth: prefs.show_resident_bluetooth,
        show_resident_live_activity: prefs.show_resident_live_activity,
        resident_overflow_rotate: prefs.resident_overflow_rotate,
        show_im_side_wing: prefs.show_im_side_wing,
        page_order,
        resident_order,
    }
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
#[cfg_attr(not(test), allow(dead_code))]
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

/// Returns `true` when `outer` completely encloses `inner` padded by `pad_px` (clamped to `mon`).
#[inline]
pub(super) fn rect_encloses_with_pad(outer: RectPx, inner: RectPx, mon: RectPx, pad_px: i32) -> bool {
    let need_l = inner.left.saturating_sub(pad_px).max(mon.left);
    let need_t = inner.top.saturating_sub(pad_px).max(mon.top);
    let need_r = inner.right.saturating_add(pad_px).min(mon.right);
    let need_b = inner.bottom.saturating_add(pad_px).min(mon.bottom);
    outer.left <= need_l && outer.top <= need_t && outer.right >= need_r && outer.bottom >= need_b
}

/// Computes a static, monitor-clamped bridge envelope covering `main_capsule_px`, `detached_rect_px`,
/// `base_canvas_px`, and the full `release_gap_dip + pad_dip` reach so the main HWND resizes at
/// most ONCE per drag session instead of rebuilding the SwapChain on every mouse move.
pub(super) fn compute_static_bridge_envelope_px(
    main_capsule_px: RectPx,
    detached_rect_px: RectPx,
    base_canvas_px: Option<RectPx>,
    mon_bounds: RectPx,
    release_gap_dip: f32,
    pad_dip: f32,
    dpi: f32,
) -> Option<RectPx> {
    let reach_px = ((release_gap_dip + pad_dip) * dpi).ceil() as i32
        + detached_rect_px.width().max(detached_rect_px.height());
    let mut left = main_capsule_px.left.saturating_sub(reach_px).min(detached_rect_px.left);
    let mut top = main_capsule_px.top.saturating_sub(reach_px).min(detached_rect_px.top);
    let mut right = main_capsule_px.right.saturating_add(reach_px).max(detached_rect_px.right);
    let mut bottom = main_capsule_px.bottom.saturating_add(reach_px).max(detached_rect_px.bottom);
    if let Some(base) = base_canvas_px {
        left = left.min(base.left);
        top = top.min(base.top);
        right = right.max(base.right);
        bottom = bottom.max(base.bottom);
    }
    let clamped = RectPx::new(
        left.max(mon_bounds.left),
        top.max(mon_bounds.top),
        right.min(mon_bounds.right),
        bottom.min(mon_bounds.bottom),
    );
    if clamped.is_empty() {
        let pad_px = (pad_dip * dpi).round() as i32;
        shell_compositor::island_surface::compute_bridge_canvas_rect_px(
            main_capsule_px,
            detached_rect_px,
            mon_bounds,
            pad_px,
        )
    } else {
        Some(clamped)
    }
}

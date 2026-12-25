//! Unified GPU liquid metaball bridge canvas and top-level [`nano_island_view`] composition.

use macos_kit::MacIcon;
use macos_optical::{LiquidBridgeSpec, MacosOpticalElExt, smooth_k_for_gap_dip_with_max};
use rune::{
    Color, Cx, El, HelpLook, KeyEvent, Shadow, Side, Spring, TextStyle, Transition, col, el, icon,
    row, text,
};

use shell_ui::colors::{IslandPalette, island_palette_for_style_tinted, tooltip_fill};

use super::capsule::{
    apply_skin_bridge_palette_styled, is_liquid_bridge_covering_main,
    island_notch_background_styled, island_surface_chrome_styled, render_compact_inner,
    render_hidden_edge_strip, render_vertical_inner,
};
use super::copy::{island_copy, island_v2_page_title};
use super::expanded::{page_meta, render_expanded_inner, render_page_body};
use super::host_handlers::{island_hover, island_key, island_main_drag, island_press, island_wheel};
use super::im_wing::render_im_side_wing;
use super::motion_effects::render_edge_sweep_light;
use super::overlays::render_alert_banner_sized;
use super::state::{
    ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_DETACHED_RADIUS_DIP, ISLAND_PAGE_AI,
    ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD,
    ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL,
    ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE,
    ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF, ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS,
    IslandPhase, IslandStyleMode, NanoIslandState,
};

/// Builds the [`LiquidBridgeSpec`] connecting the main capsule (`main_rect`) and a dragged
/// detached capsule (`detached_rect`) across `gap_dip`.
///
/// Honors `reduce_motion` (`smooth_k_pt == 0.0`), `config.enable_liquid_bridge`, Liquid Glass
/// Light/Dark, Classic Obsidian OLED, and `reduce_transparency`.
pub fn build_liquid_bridge_spec(
    s: &NanoIslandState,
    main_rect: [f32; 4],
    detached_rect: [f32; 4],
    gap_dip: f32,
) -> LiquidBridgeSpec {
    let smooth_k = if s.config.enable_liquid_bridge {
        smooth_k_for_gap_dip_with_max(gap_dip, ISLAND_BRIDGE_RELEASE_GAP_DIP, s.reduce_motion)
            * 3.6
    } else {
        0.0
    };
    let is_notch = s.is_effective_edge_notch();
    let radius_a = s.capsule_corner_radius_dip(main_rect);
    let radius_b = ISLAND_DETACHED_RADIUS_DIP.min(detached_rect[2].min(detached_rect[3]) * 0.5);

    let dark = s.effective_dark();
    let accent_rgb = s.fx.accent_fade.current_rgb(s.hub.album_accent_rgb);
    let palette = island_palette_for_style_tinted(
        dark,
        s.config.style_mode,
        s.reduce_transparency,
        accent_rgb,
    );
    let spec = match s.config.style_mode {
        IslandStyleMode::LiquidGlass | IslandStyleMode::FloatingCloud => {
            LiquidBridgeSpec::liquid_glass(
                main_rect,
                radius_a,
                detached_rect,
                radius_b,
                smooth_k,
                dark,
                s.reduce_transparency,
            )
        }
        IslandStyleMode::Frosted => LiquidBridgeSpec::frosted_glass(
            main_rect,
            radius_a,
            detached_rect,
            radius_b,
            smooth_k,
            dark,
            s.reduce_transparency,
        ),
        IslandStyleMode::Classic | IslandStyleMode::CreamWarm => LiquidBridgeSpec::classic(
            main_rect,
            radius_a,
            detached_rect,
            radius_b,
            smooth_k,
            if s.config.style_mode.is_cream_warm() {
                false
            } else {
                dark
            },
            s.reduce_transparency,
        ),
    };
    let spec = apply_skin_bridge_palette_styled(
        spec,
        s.config.style_mode,
        s.glass_tinted,
        s.blur_percent,
        &palette,
    );
    if is_notch {
        spec.with_notch_edge(s.config.dock_mode.notch_edge_code())
    } else {
        spec
    }
}

/// Renders the GPU liquid bridge layer during [`IslandPhase::DraggingDetach`] and
/// [`IslandPhase::BridgingMerge`].
pub fn render_bridge_layer(
    s: &NanoIslandState,
    canvas_w: f32,
    canvas_h: f32,
    main_rect: [f32; 4],
) -> Option<El> {
    if !matches!(
        s.phase,
        IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
    ) {
        return None;
    }
    let drag = s.bridge_drag.as_ref()?;
    let covering_main = is_liquid_bridge_covering_main(s);
    let opacity = if covering_main {
        1.0
    } else {
        let raw = s.bridge_opacity.value().clamp(0.0, 1.0);
        if raw <= 0.004 && s.phase != IslandPhase::BridgingMerge {
            return None;
        }
        raw.max(0.01)
    };

    let det_rect = drag.rendered_detached_rect_dip();
    let spec = build_liquid_bridge_spec(s, main_rect, det_rect, drag.gap_dip);
    Some(
        el().key("island-liquid-bridge-canvas")
            .absolute(0.0, 0.0)
            .size(canvas_w.max(1.0), canvas_h.max(1.0))
            .opacity(opacity)
            .liquid_bridge(spec)
            .transition(Transition::none())
            .motion(Spring::NONE)
            .inert(),
    )
}

/// Top-level declarative Rune view composing the GPU liquid bridge canvas, active NanoIsland
/// capsule or expanded card, and merge proximity hint badge.
pub fn nano_island_view(s: &NanoIslandState) -> El {
    let (canvas_w, canvas_h) = (
        s.canvas_size_dip.0.max(1.0),
        s.canvas_size_dip.1.max(1.0),
    );
    let dark = s.effective_dark();
    let accent_rgb = s.fx.accent_fade.current_rgb(s.hub.album_accent_rgb);
    let palette = island_palette_for_style_tinted(
        dark,
        s.config.style_mode,
        s.reduce_transparency,
        accent_rgb,
    );
    let rect = s.current_capsule_rect_dip(canvas_w, canvas_h);
    let corner_r = s.capsule_corner_radius_dip(rect);

    let mut root = el()
        .key("nano-island-root")
        .size(canvas_w, canvas_h)
        .transition(Transition::none())
        .motion(Spring::NONE);

    if let Some(bridge) = render_bridge_layer(s, canvas_w, canvas_h, rect) {
        root = root.child(bridge);
    }

    if matches!(
        s.phase,
        IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
    ) && let Some(drag) = s.bridge_drag.as_ref()
    {
        root = root.child(render_dragged_pill_content(s, &palette, drag));
    }

    let primary = if is_hidden_edge_strip_active(s) {
        render_hidden_edge_strip(s, &palette, rect)
    } else {
        s.sync_live_motion_handles_for(canvas_w, canvas_h);
        render_unified_primary_shell(s, &palette, rect)
    };
    root = root.child(primary);

    if !is_liquid_bridge_covering_main(s)
        && !is_hidden_edge_strip_active(s)
        && let Some(sweep) = render_edge_sweep_light(s, &palette, rect, corner_r)
    {
        root = root.child(sweep);
    }

    if !is_liquid_bridge_covering_main(s)
        && let Some(wing_rect) = s.im_wing_rect_dip(canvas_w, canvas_h)
    {
        root = root.child(render_im_side_wing(s, &palette, wing_rect));
    }

    if !is_liquid_bridge_covering_main(s)
        && let Some(banner_rect) = s.alert_banner_rect_dip(canvas_w, canvas_h)
        && let Some(alert) = &s.hub.active_alert
    {
        let tracked = s.fx.last_alert_id_for_reveal.as_deref() == Some(alert.id.as_str());
        let reveal_t = if s.reduce_motion || !tracked {
            1.0
        } else {
            s.alert_reveal.value().clamp(0.0, 1.05)
        };
        let reveal_alpha = reveal_t.clamp(0.0, 1.0);
        let reveal_scale = 0.94 + 0.06 * reveal_t;
        let reveal_dy = match s.config.dock_mode {
            super::state::IslandDockMode::BottomEdge => (1.0 - reveal_t) * 8.0,
            _ => (1.0 - reveal_t) * -8.0,
        };
        root = root.child(
            el().key("island-piercing-alert-wrap")
                .absolute(banner_rect[0], banner_rect[1])
                .w(banner_rect[2])
                .offset(0.0, reveal_dy)
                .origin(0.5, 0.0)
                .scale(reveal_scale)
                .opacity(reveal_alpha)
                .motion(Spring::NONE)
                .child(render_alert_banner_sized(
                    s,
                    alert,
                    &palette,
                    banner_rect[2],
                )),
        );
    }

    if s.phase == IslandPhase::BridgingMerge {
        let copy = island_copy(s.locale);
        let det = s
            .bridge_drag
            .as_ref()
            .map(super::state::IslandBridgeDragState::rendered_detached_rect_dip)
            .unwrap_or(rect);
        let below_det = det[1] + det[3] + 8.0;
        let hint_y = if below_det + 22.0 <= canvas_h {
            below_det
        } else {
            (det[1] - 26.0).max(4.0)
        };
        let hint_x = (det[0] + (det[2] - 108.0) * 0.5).clamp(4.0, (canvas_w - 112.0).max(4.0));
        root = root.child(
            el().key("island-merge-hint-pill")
                .absolute(hint_x, hint_y)
                .px(10.0)
                .py(3.0)
                .radius(10.0)
                .fill(palette.detached_badge_bg)
                .border(0.75, palette.surface_border)
                .inert()
                .child(
                    text(copy.merge_hint)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(palette.text_primary),
                ),
        );
    }

    root
}

fn render_dragged_full_card_preview(
    s: &NanoIslandState,
    palette: &shell_ui::colors::IslandPalette,
    widget_id: &str,
    dr: [f32; 4],
    opacity: f32,
) -> El {
    let copy = island_copy(s.locale);
    let (title, dot_color) = page_meta(s, widget_id, palette, copy);
    let radius = ISLAND_DETACHED_RADIUS_DIP.min(dr[2].min(dr[3]) * 0.5);
    let inner_w = (dr[2] - 28.0).max(160.0);
    let header = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(el().size(6.0, 6.0).radius(3.0).fill(dot_color))
        .child(
            text(title)
                .font(TextStyle::new(11.5, 650.0))
                .color(palette.text_primary)
                .truncate()
                .motion(Spring::NONE),
        );
    el().key("island-bridge-dragged-content")
        .absolute(dr[0], dr[1])
        .size(dr[2].max(1.0), dr[3].max(1.0))
        .clip_rounded(radius)
        .opacity(opacity)
        .motion(Spring::NONE)
        .inert()
        .child(
            col()
                .w_full()
                .h_full()
                .px(14.0)
                .py(12.0)
                .gap(8.0)
                .child(header)
                .child(render_page_body(s, widget_id, palette, inner_w)),
        )
}

fn dragged_pill_icon_and_label(
    s: &NanoIslandState,
    widget_id: &str,
) -> (&'static rune::Icon, String) {
    if let Some(card) = s.mounted_cards.iter().find(|c| c.widget_id == widget_id) {
        let g = match card.widget_id.as_str() {
            "focus_pomodoro" => &MacIcon::TIMER_RING,
            "system_pulse" => &MacIcon::SPEED_ARROW_UP_DOWN,
            _ => &MacIcon::DETACH_FLOAT,
        };
        return (g, card.title.clone());
    }
    let glyph = match widget_id {
        "media" | ISLAND_PAGE_MEDIA => &MacIcon::WAVEFORM_MUSIC,
        ISLAND_PAGE_CALENDAR => &MacIcon::CALENDAR_DAY,
        ISLAND_PAGE_TODOS => &MacIcon::CHECKMARK_CIRCLE,
        ISLAND_PAGE_HEALTH => &MacIcon::WATER_DROP,
        ISLAND_PAGE_SHELF | ISLAND_PAGE_SHELF_CLIP => &MacIcon::SHELF_TRAY,
        ISLAND_PAGE_CLIPBOARD => &MacIcon::CLIPBOARD_TEXT,
        ISLAND_PAGE_MAIL => &MacIcon::MAIL_ENVELOPE,
        ISLAND_PAGE_AI_QUOTA | ISLAND_PAGE_AI => &MacIcon::SPARKLES_AI,
        ISLAND_PAGE_AI_AGENTS => &MacIcon::TERMINAL,
        ISLAND_PAGE_PERFORMANCE => &MacIcon::CPU_PERF,
        ISLAND_PAGE_DEVICES => &MacIcon::HEADPHONES_BT,
        "network" | ISLAND_PAGE_NETWORK => &MacIcon::SPEED_ARROW_UP_DOWN,
        ISLAND_PAGE_MESSAGES => &MacIcon::MESSAGE_DOT,
        ISLAND_PAGE_PRIVACY => &MacIcon::SHIELD_CHECK,
        ISLAND_PAGE_DAILY => &MacIcon::TIMER_RING,
        _ => return (&MacIcon::DETACH_FLOAT, widget_id.replace('_', " ")),
    };
    (glyph, island_v2_page_title(widget_id, s.locale).to_owned())
}

/// Renders the actual full-card preview content inside the dragged detached card (`rect_b`) while
/// bridging so detaching and merging feel 100% unified with zero pop (falling back to a compact
/// icon + title pill when the bridged rect is tiny).
fn render_dragged_pill_content(
    s: &NanoIslandState,
    palette: &shell_ui::colors::IslandPalette,
    drag: &super::state::IslandBridgeDragState,
) -> El {
    let dr = drag.rendered_detached_rect_dip();
    let opacity = if is_liquid_bridge_covering_main(s) {
        1.0
    } else {
        s.bridge_opacity.value().clamp(0.0, 1.0)
    };
    if dr[2] >= 260.0 && dr[3] >= 140.0 {
        return render_dragged_full_card_preview(s, palette, &drag.widget_id, dr, opacity);
    }
    let (glyph, label) = dragged_pill_icon_and_label(s, &drag.widget_id);
    el().key("island-bridge-dragged-content")
        .absolute(dr[0], dr[1])
        .size(dr[2].max(1.0), dr[3].max(1.0))
        .center()
        .opacity(opacity)
        .inert()
        .child(
            row()
                .gap(7.0)
                .items_center()
                .child(icon(glyph, 14.0).color(palette.text_secondary))
                .child(
                    text(label)
                        .font(TextStyle::new(12.0, 600.0))
                        .color(palette.text_primary)
                        .truncate()
                        .max_w((dr[2] - 40.0).max(40.0)),
                ),
        )
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn morph_origin_for_dock(dock_mode: super::state::IslandDockMode) -> (f32, f32) {
    match dock_mode {
        super::state::IslandDockMode::TopMenubarFusion
        | super::state::IslandDockMode::TopFloating => (0.5, 0.0),
        super::state::IslandDockMode::BottomEdge => (0.5, 1.0),
        super::state::IslandDockMode::LeftVertical => (0.0, 0.5),
        super::state::IslandDockMode::RightVertical => (1.0, 0.5),
    }
}

#[inline]
fn anchored_layer_pos(
    dock_mode: super::state::IslandDockMode,
    shell_w: f32,
    shell_h: f32,
    layer_w: f32,
    layer_h: f32,
) -> (f32, f32) {
    match dock_mode {
        super::state::IslandDockMode::TopMenubarFusion
        | super::state::IslandDockMode::TopFloating => ((shell_w - layer_w) * 0.5, 0.0),
        super::state::IslandDockMode::BottomEdge => ((shell_w - layer_w) * 0.5, shell_h - layer_h),
        super::state::IslandDockMode::LeftVertical => (0.0, (shell_h - layer_h) * 0.5),
        super::state::IslandDockMode::RightVertical => (shell_w - layer_w, (shell_h - layer_h) * 0.5),
    }
}

#[inline]
pub(super) fn is_hidden_edge_strip_active(s: &NanoIslandState) -> bool {
    s.phase == IslandPhase::HiddenEdge
        && !s.edge_reveal.is_animating()
        && s.edge_reveal.value() <= 0.01
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MorphTopology {
    pub show_compact: bool,
    pub show_expanded: bool,
    pub expanded_interactive: bool,
    pub show_strip_veil: bool,
    pub compact_uses_shell_size: bool,
    pub expanded_uses_shell_size: bool,
}

impl MorphTopology {
    pub(super) fn of(s: &NanoIslandState, w: f32, h: f32) -> Self {
        let m = MorphFrame::compute(s, w, h);
        Self {
            show_compact: m.show_compact,
            show_expanded: m.show_expanded,
            expanded_interactive: m.expanded_interactive,
            show_strip_veil: m.strip_blend_opacity > 0.01,
            compact_uses_shell_size: s.reduce_motion
                || (m.reveal_t >= 0.995 && m.expand_t <= 0.005),
            expanded_uses_shell_size: s.reduce_motion || m.expand_t >= 0.995,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MorphFrame {
    pub w: f32,
    pub h: f32,
    pub reveal_t: f32,
    pub expand_t: f32,
    pub compact_opacity: f32,
    pub expanded_opacity: f32,
    pub strip_blend_opacity: f32,
    pub show_compact: bool,
    pub show_expanded: bool,
    pub expanded_interactive: bool,
}

impl MorphFrame {
    pub(super) fn compute(s: &NanoIslandState, w: f32, h: f32) -> Self {
        let expand_t = s.expand_progress.value().clamp(0.0, 1.0);
        let reveal_t = s.edge_reveal.value().clamp(0.0, 1.0);
        let reveal_opacity = if s.reduce_motion {
            if reveal_t > 0.15 { 1.0 } else { 0.0 }
        } else {
            smoothstep(0.18, 0.78, reveal_t)
        };
        let strip_blend_opacity = if s.reduce_motion || expand_t > 0.05 {
            0.0
        } else {
            smoothstep(0.32, 0.0, reveal_t)
        };
        let expanded_interactive =
            expand_t > 0.35 || (s.phase == IslandPhase::Expanded && s.reduce_motion);
        let show_expanded = if s.reduce_motion {
            s.phase == IslandPhase::Expanded
        } else {
            expand_t > 0.24
        };
        let show_compact = if s.reduce_motion {
            s.phase != IslandPhase::Expanded
        } else {
            expand_t < 0.48 && reveal_t > 0.16
        };
        let compact_opacity = if s.reduce_motion {
            reveal_opacity
        } else {
            reveal_opacity.min(smoothstep(0.48, 0.16, expand_t))
        };
        let expanded_opacity = if s.reduce_motion {
            1.0
        } else {
            smoothstep(0.24, 0.70, expand_t)
        };
        Self {
            w,
            h,
            reveal_t,
            expand_t,
            compact_opacity,
            expanded_opacity,
            strip_blend_opacity,
            show_compact,
            show_expanded,
            expanded_interactive,
        }
    }
}

pub(super) fn compute_compact_layer_geom(
    s: &NanoIslandState,
    m: MorphFrame,
) -> ([f32; 4], f32) {
    let (canvas_w, canvas_h) = (
        s.canvas_size_dip.0.max(1.0),
        s.canvas_size_dip.1.max(1.0),
    );
    let (raw_cw, raw_ch) = s.compact_size_dip();
    let (target_cw, target_ch) = (raw_cw.min(canvas_w), raw_ch.min(canvas_h));
    let (cw, ch) = if s.reduce_motion || (m.reveal_t >= 0.995 && m.expand_t <= 0.005) {
        (m.w, m.h)
    } else {
        (target_cw, target_ch)
    };
    let (cx, cy) = if (cw - m.w).abs() < 0.25 && (ch - m.h).abs() < 0.25 {
        (0.0, 0.0)
    } else if m.expand_t > 0.01 {
        anchored_layer_pos(s.config.dock_mode, m.w, m.h, cw, ch)
    } else {
        ((m.w - cw) * 0.5, (m.h - ch) * 0.5)
    };
    let compact_scale = if s.reduce_motion {
        1.0
    } else {
        let reveal_scale = 0.88 + 0.12 * smoothstep(0.18, 0.92, m.reveal_t);
        let exit_scale = 1.0 - 0.05 * smoothstep(0.05, 0.48, m.expand_t);
        reveal_scale * exit_scale
    };
    ([cx, cy, cw, ch], compact_scale)
}

pub(super) fn compute_expanded_layer_geom(
    s: &NanoIslandState,
    m: MorphFrame,
) -> ([f32; 4], f32) {
    let (canvas_w, canvas_h) = (
        s.canvas_size_dip.0.max(1.0),
        s.canvas_size_dip.1.max(1.0),
    );
    let (raw_ew, raw_eh) = s.expanded_size_dip();
    // Clamp the expanded content target to the same canvas ceiling as `current_capsule_rect_dip`
    // so narrow preview hosts (e.g. Widget Gallery) never lay out a wider inner card during
    // morphing and jump into place at `expand_t >= 0.995`.
    let (target_ew, target_eh) = (raw_ew.min(canvas_w), raw_eh.min(canvas_h));
    let (ew, eh) = if s.reduce_motion || m.expand_t >= 0.995 {
        (m.w, m.h)
    } else {
        (target_ew, target_eh)
    };
    let (ex, ey) = if (ew - m.w).abs() < 0.25 && (eh - m.h).abs() < 0.25 {
        (0.0, 0.0)
    } else {
        anchored_layer_pos(s.config.dock_mode, m.w, m.h, ew, eh)
    };
    let expanded_scale = if s.reduce_motion {
        1.0
    } else {
        0.92 + 0.08 * smoothstep(0.15, 0.88, m.expand_t)
    };
    ([ex, ey, ew, eh], expanded_scale)
}

fn render_morph_compact_layer(s: &NanoIslandState, palette: &IslandPalette, m: MorphFrame) -> El {
    let ([cx, cy, cw, ch], _compact_scale) = compute_compact_layer_geom(s, m);
    let compact_inner = if s.config.dock_mode.is_vertical() {
        render_vertical_inner(s, palette, cw, ch)
    } else {
        render_compact_inner(s, palette, cw, ch)
    };
    let mut layer = el()
        .key("island-compact-layer")
        .absolute(cx, cy)
        .size(cw, ch)
        .live_rect(&s.live_motion.compact_rect)
        .live_opacity(&s.live_motion.compact_opacity)
        .origin(0.5, 0.5)
        .live_scale(&s.live_motion.compact_scale)
        .motion(Spring::NONE)
        .child(compact_inner);
    if m.expanded_interactive {
        layer = layer.inert();
    }
    layer
}

fn render_morph_expanded_layer(s: &NanoIslandState, palette: &IslandPalette, m: MorphFrame) -> El {
    let ([ex, ey, ew, eh], _expanded_scale) = compute_expanded_layer_geom(s, m);
    let (origin_x, origin_y) = morph_origin_for_dock(s.config.dock_mode);
    let mut layer = el()
        .key("island-expanded-layer")
        .absolute(ex, ey)
        .size(ew, eh)
        .live_rect(&s.live_motion.expanded_rect)
        .live_opacity(&s.live_motion.expanded_opacity)
        .origin(origin_x, origin_y)
        .live_scale(&s.live_motion.expanded_scale)
        .motion(Spring::NONE)
        .child(render_expanded_inner(s, palette, ew));
    if !m.expanded_interactive {
        layer = layer.inert();
    }
    layer
}

/// Renders a single persistent primary shell (`island-primary-shell`) across
/// `HiddenEdge <-> Compact <-> Expanded` transitions so outer surface chrome, backdrop material,
/// and `EdgeNotch` concave ears never remount or flash while fixed-layout compact and expanded
/// inner layers crossfade with gentle scale morphing and zero per-frame reflow thrashing.
fn render_unified_primary_shell(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let dark = s.effective_dark();
    let effective_notch = s.is_effective_edge_notch();
    let corner_r = s.capsule_corner_radius_dip(rect);
    let m = MorphFrame::compute(s, w, h);
    let expanded_interactive = m.expanded_interactive;

    let mut base = el()
        .key("island-primary-shell")
        .absolute(x, y)
        .size(w, h)
        .live_rect(&s.live_motion.shell_rect)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if inside {
                state.on_pointer_enter();
            } else if state.phase == IslandPhase::Expanded {
                state.on_ui_hover_leave();
            } else {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .on_wheel_handler(island_wheel(move |state, ev, tx| {
            let handled = if expanded_interactive {
                state.handle_expanded_shell_wheel(ev.dx, ev.dy, ev.mods.shift, tx.clock())
            } else {
                let delta = if ev.dx.abs() > ev.dy.abs() { ev.dx } else { ev.dy };
                state.handle_wheel_page_flip(delta, tx.clock())
            };
            if handled {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        }));

    if expanded_interactive {
        base = base.on_key_preview_handler(island_key(|state, ev: &KeyEvent, tx| {
            if state.handle_key_page_nav(&ev.key) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        }));
    } else {
        base = base
            .role("button")
            .label(copy.expand_island)
            .on_press(island_press(|state, tx| {
                state.toggle_expand();
                tx.wake_after(std::time::Duration::ZERO);
            }))
            .on_drag_handler(island_main_drag());
    }

    let mut content_clip = el()
        .key("island-content-clip")
        .absolute(0.0, 0.0)
        .size(w, h)
        .live_rect(&s.live_motion.content_clip_rect)
        .clip_rounded(corner_r)
        .motion(Spring::NONE);

    if m.strip_blend_opacity > 0.01 {
        content_clip = content_clip.child(
            el().key("island-strip-morph-veil")
                .absolute(0.0, 0.0)
                .size(w, h)
                .live_rect(&s.live_motion.content_clip_rect)
                .radius(corner_r)
                .fill(palette.edge_strip_fill)
                .live_opacity(&s.live_motion.strip_veil_opacity)
                .motion(Spring::NONE)
                .inert(),
        );
    }
    if m.show_compact {
        content_clip = content_clip.child(render_morph_compact_layer(s, palette, m));
    }
    if m.show_expanded {
        content_clip = content_clip.child(render_morph_expanded_layer(s, palette, m));
    }

    if is_liquid_bridge_covering_main(s) {
        return base.child(content_clip);
    }

    if effective_notch {
        return base
            .child(island_notch_background_styled(
                (w, h),
                corner_r,
                s.config.dock_mode.notch_edge_code(),
                s.config.style_mode,
                dark,
                s.reduce_transparency,
                s.glass_tinted,
                s.blur_percent,
                palette,
            ))
            .child(content_clip);
    }

    island_surface_chrome_styled(
        base.child(content_clip),
        s.config.style_mode,
        dark,
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        corner_r,
        palette,
    )
}

/// Configures the crisp tooltip look for NanoIsland header action icons and controls.
fn configure_island_help_look(s: &NanoIslandState, cx: &mut Cx<NanoIslandState>) {
    let dark = s.effective_dark();
    let palette = island_palette_for_style_tinted(
        dark,
        s.config.style_mode,
        s.reduce_transparency,
        s.hub.album_accent_rgb,
    );
    let fill = if s.reduce_transparency {
        palette.surface_bg
    } else {
        tooltip_fill(dark)
    };
    cx.help_look(
        HelpLook::system(dark)
            .fill(fill)
            .ink(palette.text_primary)
            .font(TextStyle::new(11.0, 540.0))
            .padding(8.0, 4.0)
            .ring(1.0, palette.surface_border)
            .radius(6.0)
            .side(Side::Bottom)
            .arrow(0.0)
            .gap(5.0)
            .delay(0.32)
            .skip_delay(0.35)
            .shadows([Shadow::core_animation(
                0.0,
                2.0,
                6.0,
                Color::BLACK.alpha(if dark { 0.32 } else { 0.14 }),
            )]),
    );
}

/// Rune window entry adapter matching `fn(&NanoIslandState, &mut Cx<NanoIslandState>) -> El`.
pub fn nano_island_window_view(s: &NanoIslandState, cx: &mut Cx<NanoIslandState>) -> El {
    configure_island_help_look(s, cx);
    nano_island_view(s)
}

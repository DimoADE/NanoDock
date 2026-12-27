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
    island_notch_background_styled_tinted, island_surface_chrome_styled, render_compact_inner,
    render_hidden_edge_strip, render_vertical_inner,
};
use super::pages::weather_nodelane;
use super::copy::{island_copy, island_v2_page_title};
use super::expanded::{page_meta, render_expanded_inner, render_page_body};
use super::host_handlers::{
    island_hover, island_key, island_main_drag, island_pointer_move, island_press, island_wheel,
};
use super::im_wing::render_im_side_wing;
use super::motion_effects::render_edge_sweep_light;
use super::overlays::render_alert_banner_sized;
use super::state::{
    ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_RADIUS_DIP,
    ISLAND_DETACHED_W_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA,
    ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES,
    ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES,
    ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF,
    ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS, IslandPhase, IslandStyleMode, NanoIslandState,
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
    let is_notch = s.is_effective_edge_notch();
    let smooth_k = if s.config.enable_liquid_bridge {
        let base_k =
            smooth_k_for_gap_dip_with_max(gap_dip, ISLAND_BRIDGE_RELEASE_GAP_DIP, s.reduce_motion)
                * 1.55;
        // Cap blend radius relative to the compact capsule thickness in EdgeNotch mode so the
        // SDF smin never creates an asymmetric step/shelf alongside the top concave ears.
        let cap_k = if is_notch {
            main_rect[2].min(main_rect[3]).mul_add(0.92, 0.0).min(32.0)
        } else {
            36.0
        };
        // Gently taper smooth_k as the dragged card approaches the free edges of the fixed canvas
        // so exiting the wide bridge corridor releases gracefully without a hard snap.
        let (cw, ch) = (s.canvas_size_dip.0.max(1.0), s.canvas_size_dip.1.max(1.0));
        let edge_fade = if s.bridge_drag.as_ref().is_some_and(|d| d.auto_anim.is_none()) {
            let margin_x = detached_rect[0].min(cw - (detached_rect[0] + detached_rect[2]));
            let margin_y = detached_rect[1].min(ch - (detached_rect[1] + detached_rect[3]));
            let free_margin = if s.config.dock_mode.is_vertical() {
                margin_y
            } else {
                margin_x
            };
            smoothstep(12.0, 60.0, free_margin)
        } else {
            1.0
        };
        // Slightly soften wide lateral skew between the narrow main pill and the 460px card.
        let main_cx = main_rect[0] + main_rect[2] * 0.5;
        let det_cx = detached_rect[0] + detached_rect[2] * 0.5;
        let skew_ratio = ((det_cx - main_cx).abs() / main_rect[2].max(80.0)).clamp(0.0, 2.0);
        let skew_scale = 1.0 - 0.25 * smoothstep(0.35, 1.4, skew_ratio);
        base_k.min(cap_k) * edge_fade * skew_scale
    } else {
        0.0
    };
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

    let primary = if is_hidden_edge_strip_active(s) {
        render_hidden_edge_strip(s, &palette, rect)
    } else {
        s.sync_live_motion_handles_for(canvas_w, canvas_h);
        render_unified_primary_shell(s, &palette, rect)
    };

    if matches!(
        s.phase,
        IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
    ) && let Some(drag) = s.bridge_drag.as_ref()
    {
        // Paint dragged card below primary shell when covering main so compact capsule status
        // stays cleanly readable on top during detach/merge transitions.
        root = root
            .child(render_dragged_pill_content(s, &palette, drag))
            .child(primary);
    } else {
        root = root.child(primary);
    }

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

    if s.phase == IslandPhase::BridgingMerge
        && s.bridge_drag.as_ref().is_some_and(|d| d.auto_anim.is_none())
    {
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
    content_scale: f32,
) -> El {
    let radius = ISLAND_DETACHED_RADIUS_DIP.min(dr[2].min(dr[3]) * 0.5);
    let full_w = ISLAND_DETACHED_W_DIP;
    let full_h = ISLAND_DETACHED_H_DIP;
    let inner_ox = (dr[2] - full_w) * 0.5;
    let inner_oy = (dr[3] - full_h) * 0.5;
    let body_el = if let Some(nw) = weather_nodelane::active_nodelane_weather(s, widget_id) {
        el().size(full_w, full_h)
            .motion(Spring::NONE)
            .child(weather_nodelane::render_nodelane_weather_backdrop(
                &nw,
                s.reduce_transparency,
            ))
            .child(
                col()
                    .w_full()
                    .h_full()
                    .px(16.0)
                    .py(14.0)
                    .motion(Spring::NONE)
                    .child(weather_nodelane::render_nodelane_weather_body(s, &nw)),
            )
    } else {
        let copy = island_copy(s.locale);
        let (title, dot_color) = page_meta(s, widget_id, palette, copy);
        let inner_w = (full_w - 28.0).max(160.0);
        // Match `render_detached_header` 1:1 (including pin & merge action pills) so entering and
        // exiting the Liquid Bridge has zero header button pop-in/pop-out.
        let header_pill = |glyph: &'static rune::Icon, glyph_color: Color| {
            el().size(22.0, 22.0)
                .radius(11.0)
                .fill(palette.pill_button_bg)
                .center()
                .child(icon(glyph, 11.5).color(glyph_color))
        };
        let header = row()
            .w_full()
            .gap(4.0)
            .center_y()
            .child(
                row()
                    .gap(5.0)
                    .center_y()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(el().size(6.0, 6.0).radius(3.0).fill(dot_color))
                    .child(
                        text(title)
                            .font(TextStyle::new(11.5, 650.0))
                            .color(palette.text_primary)
                            .truncate()
                            .motion(Spring::NONE),
                    ),
            )
            .child(header_pill(&MacIcon::PIN, palette.text_secondary))
            .child(header_pill(&MacIcon::MERGE_BACK, palette.text_primary));
        col()
            .size(full_w, full_h)
            .px(14.0)
            .py(12.0)
            .gap(8.0)
            .child(header)
            .child(render_page_body(s, widget_id, palette, inner_w))
    };
    let scaled_body = el()
        .absolute(inner_ox, inner_oy)
        .size(full_w, full_h)
        .scale(content_scale)
        .motion(Spring::NONE)
        .child(body_el);
    el().key("island-bridge-dragged-content")
        .absolute(dr[0], dr[1])
        .size(dr[2].max(1.0), dr[3].max(1.0))
        .clip_rounded(radius)
        .opacity(opacity)
        .motion(Spring::NONE)
        .inert()
        .child(scaled_body)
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
    let base_opacity = if is_liquid_bridge_covering_main(s) {
        1.0
    } else {
        s.bridge_opacity.value().clamp(0.0, 1.0)
    };
    let (opacity, content_scale) = drag.content_opacity_and_scale(base_opacity, s.reduce_motion);
    if drag.auto_anim.is_some() || (dr[2] >= 260.0 && dr[3] >= 140.0) {
        return render_dragged_full_card_preview(
            s,
            palette,
            &drag.widget_id,
            dr,
            opacity,
            content_scale,
        );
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
}

impl MorphTopology {
    pub(super) fn of(s: &NanoIslandState, shell_rect: [f32; 4]) -> Self {
        let m = MorphFrame::compute(s, shell_rect);
        Self {
            show_compact: m.show_compact,
            show_expanded: m.show_expanded,
            expanded_interactive: m.expanded_interactive,
            show_strip_veil: m.strip_blend_opacity > 0.01,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MorphFrame {
    pub shell_rect: [f32; 4],
    pub reveal_t: f32,
    pub expand_t: f32,
    pub content_t: f32,
    pub compact_opacity: f32,
    pub expanded_opacity: f32,
    pub strip_blend_opacity: f32,
    pub show_compact: bool,
    pub show_expanded: bool,
    pub expanded_interactive: bool,
}

impl MorphFrame {
    pub(super) fn compute(s: &NanoIslandState, shell_rect: [f32; 4]) -> Self {
        let expand_t = s.expand_progress.value().clamp(0.0, 1.0);
        let expand_h_t = s.effective_expand_height_t().clamp(0.0, 1.0);
        let content_t = expand_t.min(expand_h_t);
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
            content_t > 0.35 || (s.phase == IslandPhase::Expanded && s.reduce_motion);
        let show_expanded = if s.reduce_motion {
            s.phase == IslandPhase::Expanded
        } else {
            content_t > 0.24
        };
        let show_compact = if s.reduce_motion {
            s.phase != IslandPhase::Expanded
        } else {
            expand_t < 0.36 && reveal_t > 0.16
        };
        let compact_opacity = if s.reduce_motion {
            reveal_opacity
        } else {
            reveal_opacity.min(smoothstep(0.36, 0.08, expand_t))
        };
        let expanded_opacity = if s.reduce_motion {
            1.0
        } else {
            // Reaches 1.0 before the elastic shell enters its overshoot window so content opacity
            // stays rock-steady while the outer capsule finishes its organic spring settle.
            smoothstep(0.24, 0.76, content_t)
        };
        Self {
            shell_rect,
            reveal_t,
            expand_t,
            content_t,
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
    let [sx, sy, sw, sh] = m.shell_rect;
    if s.bridge_drag.is_some() {
        return ([0.0, 0.0, sw, sh], 1.0);
    }
    let (canvas_w, canvas_h) = (
        s.canvas_size_dip.0.max(1.0),
        s.canvas_size_dip.1.max(1.0),
    );
    let settled = s.settled_compact_rect_dip(canvas_w, canvas_h);
    let (cw, ch) = (settled[2], settled[3]);
    let (cx, cy) = if m.expand_t > 0.005 || m.content_t > 0.005 {
        // Keep compact content pinned to its exact settled canvas position while fading out
        // during expansion so glyphs never jump or jitter with the elastic shell.
        (settled[0] - sx, settled[1] - sy)
    } else {
        ((sw - cw) * 0.5, (sh - ch) * 0.5)
    };
    let compact_scale = if s.reduce_motion || m.reveal_t >= 0.995 {
        1.0
    } else {
        0.88 + 0.12 * smoothstep(0.18, 0.92, m.reveal_t)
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
    // Decouple expanded inner content from the outer shell's underdamped spring overshoot:
    // keep the inner card at its exact settled canvas rect and 1.0x scale throughout the entire
    // expansion so text, buttons, and pagination dots stay completely rock-steady while the
    // rounded outer shell reveals them like a curtain.
    let settled = s.settled_expanded_rect_dip(canvas_w, canvas_h);
    let ex = settled[0] - m.shell_rect[0];
    let ey = settled[1] - m.shell_rect[1];
    ([ex, ey, settled[2], settled[3]], 1.0)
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
    let mut layer = el()
        .key("island-expanded-layer")
        .absolute(ex, ey)
        .size(ew, eh)
        .live_rect(&s.live_motion.expanded_rect)
        .live_opacity(&s.live_motion.expanded_opacity)
        .motion(Spring::NONE)
        .child(render_expanded_inner(s, palette, ew));
    if !m.expanded_interactive {
        layer = layer.inert();
    }
    layer
}

/// Wraps `inner_clip` in `island-content-clip`. In `EdgeNotch` mode, the two corners touching the
/// screen edge stay 0px flush so full-bleed pages like Weather Island never get convex-clipped
/// away from the concave ears, while the two free interior corners keep crisp `corner_r` rounding.
fn wrap_shell_content_clip(
    s: &NanoIslandState,
    w: f32,
    h: f32,
    corner_r: f32,
    effective_notch: bool,
    inner_clip: El,
) -> El {
    if effective_notch {
        let (ox, oy, rw, rh, ix, iy) = match s.config.dock_mode {
            super::state::IslandDockMode::TopMenubarFusion
            | super::state::IslandDockMode::TopFloating => {
                (0.0, -corner_r, w, h + corner_r, 0.0, corner_r)
            }
            super::state::IslandDockMode::BottomEdge => (0.0, 0.0, w, h + corner_r, 0.0, 0.0),
            super::state::IslandDockMode::LeftVertical => {
                (-corner_r, 0.0, w + corner_r, h, corner_r, 0.0)
            }
            super::state::IslandDockMode::RightVertical => (0.0, 0.0, w + corner_r, h, 0.0, 0.0),
        };
        el().key("island-content-clip")
            .absolute(0.0, 0.0)
            .size(w, h)
            .live_rect(&s.live_motion.content_clip_rect)
            .clip_rounded(0.0)
            .motion(Spring::NONE)
            .child(
                el().key("island-notch-rounded-clip")
                    .absolute(ox, oy)
                    .size(rw.max(1.0), rh.max(1.0))
                    .clip_rounded(corner_r)
                    .motion(Spring::NONE)
                    .child(
                        el().absolute(ix, iy)
                            .size(w, h)
                            .motion(Spring::NONE)
                            .child(inner_clip),
                    ),
            )
    } else {
        el().key("island-content-clip")
            .absolute(0.0, 0.0)
            .size(w, h)
            .live_rect(&s.live_motion.content_clip_rect)
            .clip_rounded(corner_r)
            .motion(Spring::NONE)
            .child(inner_clip)
    }
}

/// Renders a single persistent primary shell (`island-primary-shell`) across
/// `HiddenEdge <-> Compact <-> Expanded` transitions so outer surface chrome, backdrop material,
/// and `EdgeNotch` concave ears never remount or flash while fixed-layout compact and expanded
/// inner layers stay rock-steady in canvas space and crossfade cleanly behind the rounded clip.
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
    let m = MorphFrame::compute(s, rect);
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
        .on_pointer_move_local_handler(island_pointer_move(move |state, ev, tx| {
            if state.phase == IslandPhase::Compact {
                state.set_pet_pointer_local(ev.x, ev.y, w, h);
                tx.wake_after(std::time::Duration::ZERO);
            }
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

    let mut inner_clip = el()
        .key("island-content-inner")
        .absolute(0.0, 0.0)
        .size(w, h)
        .live_rect(&s.live_motion.content_clip_rect)
        .motion(Spring::NONE);

    if m.strip_blend_opacity > 0.01 {
        inner_clip = inner_clip.child(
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
        inner_clip = inner_clip.child(render_morph_compact_layer(s, palette, m));
    }
    if m.show_expanded {
        inner_clip = inner_clip.child(render_morph_expanded_layer(s, palette, m));
    }

    let content_clip = wrap_shell_content_clip(s, w, h, corner_r, effective_notch, inner_clip);

    if is_liquid_bridge_covering_main(s) {
        return base.child(content_clip);
    }

    if effective_notch {
        let active_page = s.active_page_id();
        let notch_fill_override = (m.show_expanded && m.expanded_opacity > 0.01)
            .then(|| weather_nodelane::active_nodelane_weather(s, &active_page))
            .flatten()
            .map(|nw| {
                let sky = weather_nodelane::weather_notch_edge_color(
                    &nw,
                    s.config.dock_mode,
                    s.reduce_transparency,
                );
                let t = m.expanded_opacity.clamp(0.0, 1.0);
                let base_c = palette.surface_bg;
                Color {
                    r: base_c.r + (sky.r - base_c.r) * t,
                    g: base_c.g + (sky.g - base_c.g) * t,
                    b: base_c.b + (sky.b - base_c.b) * t,
                    a: base_c.a + (sky.a - base_c.a) * t,
                }
            });
        return base
            .child(island_notch_background_styled_tinted(
                (w, h),
                corner_r,
                s.config.dock_mode.notch_edge_code(),
                s.config.style_mode,
                dark,
                s.reduce_transparency,
                s.glass_tinted,
                s.blur_percent,
                palette,
                notch_fill_override,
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

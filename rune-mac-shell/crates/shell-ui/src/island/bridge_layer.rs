//! Unified GPU liquid metaball bridge canvas and top-level [`nano_island_view`] composition.

use macos_kit::MacIcon;
use macos_optical::{LiquidBridgeSpec, MacosOpticalElExt, smooth_k_for_gap_dip_with_max};
use rune::{Cx, El, Spring, TextStyle, Transition, el, icon, row, text};

use crate::colors::island_palette_for_style_tinted;

use super::capsule::{
    apply_skin_bridge_palette, is_liquid_bridge_covering_main, render_compact_capsule,
    render_hidden_edge_strip, render_vertical_capsule,
};
use super::copy::{island_copy, island_v2_page_title};
use super::expanded::render_expanded_card;
use super::overlays::render_alert_banner;
use super::state::{
    ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_DETACHED_RADIUS_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_DAILY,
    ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_NETWORK,
    ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP, IslandPhase, IslandStyleMode, NanoIslandState,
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
    let radius_a = if is_notch {
        if s.phase == IslandPhase::Expanded {
            24.0
        } else {
            (main_rect[2].min(main_rect[3]) * 0.44).clamp(10.0, 16.0)
        }
    } else {
        main_rect[2].min(main_rect[3]) * 0.5
    };
    let radius_b = ISLAND_DETACHED_RADIUS_DIP.min(detached_rect[2].min(detached_rect[3]) * 0.5);

    let dark = s.effective_dark();
    let palette = island_palette_for_style_tinted(
        dark,
        s.config.style_mode,
        s.reduce_transparency,
        s.hub.album_accent_rgb,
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
    let spec = apply_skin_bridge_palette(spec, s.config.style_mode, &palette);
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
    let palette = island_palette_for_style_tinted(
        dark,
        s.config.style_mode,
        s.reduce_transparency,
        s.hub.album_accent_rgb,
    );
    let rect = s.current_capsule_rect_dip(canvas_w, canvas_h);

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

    let expand_t = s.expand_progress.value().clamp(0.0, 1.0);
    let primary = if s.phase == IslandPhase::HiddenEdge && s.edge_reveal.value() <= 0.15 {
        render_hidden_edge_strip(s, &palette, rect)
    } else if expand_t > 0.35 || (s.phase == IslandPhase::Expanded && s.reduce_motion) {
        render_expanded_card(s, &palette, rect)
    } else if s.config.dock_mode.is_vertical() {
        render_vertical_capsule(s, &palette, rect)
    } else {
        render_compact_capsule(s, &palette, rect)
    };
    root = root.child(primary);

    if !is_liquid_bridge_covering_main(s)
        && let Some(banner_rect) = s.alert_banner_rect_dip(canvas_w, canvas_h)
        && let Some(alert) = &s.hub.active_alert
    {
        root = root.child(
            el().key("island-piercing-alert-wrap")
                .absolute(banner_rect[0], banner_rect[1])
                .w(banner_rect[2])
                .child(render_alert_banner(s, alert, &palette)),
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

/// Renders a subtle centered icon + title inside the dragged detached pill (`rect_b`) while
/// bridging so the floating capsule visually carries its module identity across the liquid neck.
fn render_dragged_pill_content(
    s: &NanoIslandState,
    palette: &crate::colors::IslandPalette,
    drag: &super::state::IslandBridgeDragState,
) -> El {
    let dr = drag.rendered_detached_rect_dip();
    let opacity = if is_liquid_bridge_covering_main(s) {
        1.0
    } else {
        s.bridge_opacity.value().clamp(0.0, 1.0)
    };
    let copy = island_copy(s.locale);
    let (glyph, label) = if let Some(card) = s
        .mounted_cards
        .iter()
        .find(|c| c.widget_id == drag.widget_id)
    {
        let g = match card.widget_id.as_str() {
            "focus_pomodoro" => &MacIcon::TIMER_RING,
            "desk_hub" => &MacIcon::WAVEFORM_MUSIC,
            "system_pulse" => &MacIcon::SPEED_ARROW_UP_DOWN,
            _ => &MacIcon::DETACH_FLOAT,
        };
        (g, card.title.clone())
    } else {
        match drag.widget_id.as_str() {
            "network" | ISLAND_PAGE_NETWORK => (
                &MacIcon::SPEED_ARROW_UP_DOWN,
                copy.network_tab.to_owned(),
            ),
            ISLAND_PAGE_SHELF_CLIP => (
                &MacIcon::DOC,
                island_v2_page_title(ISLAND_PAGE_SHELF_CLIP, s.locale).to_owned(),
            ),
            ISLAND_PAGE_MAIL => (
                &MacIcon::BELL,
                island_v2_page_title(ISLAND_PAGE_MAIL, s.locale).to_owned(),
            ),
            ISLAND_PAGE_DAILY => (
                &MacIcon::TIMER_RING,
                island_v2_page_title(ISLAND_PAGE_DAILY, s.locale).to_owned(),
            ),
            ISLAND_PAGE_AI => (
                &MacIcon::SPARKLES_AI,
                island_v2_page_title(ISLAND_PAGE_AI, s.locale).to_owned(),
            ),
            ISLAND_PAGE_PERFORMANCE => (
                &MacIcon::CPU_PERF,
                island_v2_page_title(ISLAND_PAGE_PERFORMANCE, s.locale).to_owned(),
            ),
            ISLAND_PAGE_DEVICES => (
                &MacIcon::HEADPHONES_BT,
                island_v2_page_title(ISLAND_PAGE_DEVICES, s.locale).to_owned(),
            ),
            "media" | ISLAND_PAGE_MEDIA => (&MacIcon::WAVEFORM_MUSIC, copy.media_tab.to_owned()),
            _ => (&MacIcon::DETACH_FLOAT, drag.widget_id.replace('_', " ")),
        }
    };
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

/// Rune window entry adapter matching `fn(&NanoIslandState, &mut Cx<NanoIslandState>) -> El`.
pub fn nano_island_window_view(s: &NanoIslandState, _cx: &mut Cx<NanoIslandState>) -> El {
    nano_island_view(s)
}

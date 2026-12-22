//! Unified GPU liquid metaball bridge canvas and top-level [`nano_island_view`] composition.

use macos_kit::MacIcon;
use macos_optical::{LiquidBridgeSpec, MacosOpticalElExt, smooth_k_for_gap_dip};
use rune::{Cx, El, Spring, TextStyle, Transition, el, icon, row, text};

use crate::colors::island_palette_for_style_tinted;

use super::capsule::{render_compact_capsule, render_hidden_edge_strip, render_vertical_capsule};
use super::copy::island_copy;
use super::expanded::render_expanded_card;
use super::overlays::{render_alert_banner, should_render_piercing_banner};
use super::state::{IslandPhase, IslandStyleMode, NanoIslandState};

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
        smooth_k_for_gap_dip(gap_dip, s.reduce_motion)
    } else {
        0.0
    };
    let is_notch = s.config.shape_style.is_edge_notch();
    let radius_a = if is_notch {
        if s.phase == IslandPhase::Expanded {
            24.0
        } else {
            (main_rect[2].min(main_rect[3]) * 0.44).clamp(10.0, 16.0)
        }
    } else {
        main_rect[2].min(main_rect[3]) * 0.5
    };
    let radius_b = detached_rect[2].min(detached_rect[3]) * 0.5;

    let dark = s.effective_dark();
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
    let opacity = s.bridge_opacity.value().clamp(0.0, 1.0);
    if opacity <= 0.004 && s.phase != IslandPhase::BridgingMerge {
        return None;
    }

    let spec = build_liquid_bridge_spec(s, main_rect, drag.detached_rect_dip, drag.gap_dip);
    Some(
        el().key("island-liquid-bridge-canvas")
            .absolute(0.0, 0.0)
            .size(canvas_w.max(1.0), canvas_h.max(1.0))
            .opacity(opacity.max(0.01))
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

    let primary = match s.phase {
        IslandPhase::HiddenEdge => render_hidden_edge_strip(s, &palette, rect),
        IslandPhase::Expanded => render_expanded_card(s, &palette, rect),
        IslandPhase::Compact | IslandPhase::DraggingDetach | IslandPhase::BridgingMerge => {
            if s.config.dock_mode.is_vertical() {
                render_vertical_capsule(s, &palette, rect)
            } else {
                render_compact_capsule(s, &palette, rect)
            }
        }
    };
    root = root.child(primary);

    if s.phase != IslandPhase::Expanded
        && should_render_piercing_banner(s)
        && let Some(alert) = &s.hub.active_alert
    {
        let bw = 276.0_f32.min((canvas_w - 16.0).max(120.0));
        let bx = (rect[0] + (rect[2] - bw) * 0.5).clamp(8.0, (canvas_w - bw - 8.0).max(8.0));
        let by = (rect[1] + rect[3] + 6.0).min((canvas_h - 60.0).max(4.0));
        root = root.child(
            el().key("island-piercing-alert-wrap")
                .absolute(bx, by)
                .w(bw)
                .child(render_alert_banner(s, alert, &palette)),
        );
    }

    if s.phase == IslandPhase::BridgingMerge {
        let copy = island_copy(s.locale);
        let hint_y = (rect[1] + rect[3] + 6.0).min((canvas_h - 24.0).max(0.0));
        let hint_x = (rect[0] + (rect[2] - 118.0) * 0.5).clamp(4.0, (canvas_w - 122.0).max(4.0));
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
    let dr = drag.detached_rect_dip;
    let opacity = s.bridge_opacity.value().clamp(0.0, 1.0);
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
    } else if drag.widget_id == "network" {
        (
            &MacIcon::SPEED_ARROW_UP_DOWN,
            island_copy(s.locale).network_tab.to_owned(),
        )
    } else {
        (
            &MacIcon::WAVEFORM_MUSIC,
            island_copy(s.locale).media_tab.to_owned(),
        )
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

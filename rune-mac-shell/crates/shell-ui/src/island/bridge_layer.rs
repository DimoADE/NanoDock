//! Unified GPU liquid metaball bridge canvas and top-level [`nano_island_view`] composition.

use macos_kit::MacIcon;
use macos_optical::{LiquidBridgeSpec, MacosOpticalElExt, smooth_k_for_gap_dip_with_max};
use rune::{Cx, El, KeyEvent, Spring, TextStyle, Transition, Tx, col, el, icon, row, text};

use crate::colors::{IslandPalette, island_palette_for_style_tinted};

use super::capsule::{
    apply_skin_bridge_palette, dispatch_main_island_drag, is_liquid_bridge_covering_main,
    island_notch_background, island_surface_chrome_with_blur, render_compact_inner,
    render_hidden_edge_strip, render_vertical_inner,
};
use super::copy::{island_copy, island_v2_page_title};
use super::expanded::{page_meta, render_expanded_inner, render_page_body};
use super::im_wing::render_im_side_wing;
use super::overlays::render_alert_banner;
use super::state::{
    ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_DETACHED_RADIUS_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_DAILY,
    ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES,
    ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP, IslandPhase,
    IslandStyleMode, NanoIslandState,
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

    let primary = if s.phase == IslandPhase::HiddenEdge && s.edge_reveal.value() <= 0.15 {
        render_hidden_edge_strip(s, &palette, rect)
    } else {
        render_unified_primary_shell(s, &palette, rect)
    };
    root = root.child(primary);

    if !is_liquid_bridge_covering_main(s)
        && let Some(wing_rect) = s.im_wing_rect_dip(canvas_w, canvas_h)
    {
        root = root.child(render_im_side_wing(s, &palette, wing_rect));
    }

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

fn render_dragged_full_card_preview(
    s: &NanoIslandState,
    palette: &crate::colors::IslandPalette,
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

/// Renders the actual full-card preview content inside the dragged detached card (`rect_b`) while
/// bridging so detaching and merging feel 100% unified with zero pop (falling back to a compact
/// icon + title pill when the bridged rect is tiny).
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
    if dr[2] >= 260.0 && dr[3] >= 140.0 {
        return render_dragged_full_card_preview(s, palette, &drag.widget_id, dr, opacity);
    }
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
            ISLAND_PAGE_MESSAGES => (
                &MacIcon::MESSAGE_DOT,
                island_v2_page_title(ISLAND_PAGE_MESSAGES, s.locale).to_owned(),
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

/// Renders a single persistent primary shell (`island-primary-shell`) across `Compact <-> Expanded`
/// transitions so outer surface chrome, backdrop material, and `EdgeNotch` concave ears never
/// remount or flash while compact and expanded inner content smoothly crossfade.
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
    let expand_t = s.expand_progress.value().clamp(0.0, 1.0);
    let reveal_opacity = ((s.edge_reveal.value() - 0.15) / 0.85).clamp(0.0, 1.0);

    let expanded_interactive = expand_t > 0.35 || (s.phase == IslandPhase::Expanded && s.reduce_motion);
    let show_expanded = if s.reduce_motion {
        s.phase == IslandPhase::Expanded
    } else {
        expand_t > 0.25
    };
    let show_compact = if s.reduce_motion {
        s.phase != IslandPhase::Expanded
    } else {
        expand_t < 0.45
    };
    let compact_opacity = if s.reduce_motion {
        reveal_opacity
    } else {
        reveal_opacity.min(((0.45 - expand_t) / 0.25).clamp(0.0, 1.0))
    };
    let expanded_opacity = if s.reduce_motion {
        1.0
    } else {
        ((expand_t - 0.25) / 0.35).clamp(0.0, 1.0)
    };

    let mut base = el()
        .key("island-primary-shell")
        .absolute(x, y)
        .size(w, h)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change(|state: &mut NanoIslandState, inside: bool, tx: &mut Tx| {
            if inside {
                state.on_pointer_enter();
            } else if state.phase == IslandPhase::Expanded {
                state.on_ui_hover_leave();
            } else {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        })
        .on_wheel(|state: &mut NanoIslandState, ev, tx: &mut Tx| {
            if state.handle_wheel_page_flip(ev.dy, tx.clock()) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        });

    if expanded_interactive {
        base = base.on_key_preview(|state: &mut NanoIslandState, ev: &KeyEvent, tx: &mut Tx| {
            if state.handle_key_page_nav(&ev.key) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        });
    } else {
        base = base
            .role("button")
            .label(copy.expand_island)
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
                state.toggle_expand();
                tx.wake_after(std::time::Duration::ZERO);
            })
            .on_drag(dispatch_main_island_drag);
    }

    let mut content_clip = el()
        .key("island-content-clip")
        .w_full()
        .h_full()
        .clip_rounded(corner_r)
        .motion(Spring::NONE);

    if show_compact {
        let compact_inner = if s.config.dock_mode.is_vertical() {
            render_vertical_inner(s, palette, w, h)
        } else {
            render_compact_inner(s, palette, w, h)
        };
        let mut layer = el()
            .key("island-compact-layer")
            .absolute(0.0, 0.0)
            .size(w, h)
            .opacity(compact_opacity)
            .motion(Spring::NONE)
            .child(compact_inner);
        if expanded_interactive {
            layer = layer.inert();
        }
        content_clip = content_clip.child(layer);
    }

    if show_expanded {
        let mut layer = el()
            .key("island-expanded-layer")
            .absolute(0.0, 0.0)
            .size(w, h)
            .opacity(expanded_opacity)
            .motion(Spring::NONE)
            .child(render_expanded_inner(s, palette, w));
        if !expanded_interactive {
            layer = layer.inert();
        }
        content_clip = content_clip.child(layer);
    }

    if is_liquid_bridge_covering_main(s) {
        return base.child(content_clip);
    }

    if effective_notch {
        return base
            .child(island_notch_background(
                (w, h),
                corner_r,
                s.config.dock_mode.notch_edge_code(),
                s.config.style_mode,
                dark,
                s.reduce_transparency,
                palette,
            ))
            .child(content_clip);
    }

    island_surface_chrome_with_blur(
        base.child(content_clip),
        s.config.style_mode,
        dark,
        s.reduce_transparency,
        Some(s.blur_percent),
        corner_r,
        palette,
    )
}

/// Rune window entry adapter matching `fn(&NanoIslandState, &mut Cx<NanoIslandState>) -> El`.
pub fn nano_island_window_view(s: &NanoIslandState, _cx: &mut Cx<NanoIslandState>) -> El {
    nano_island_view(s)
}

//! Truly interactive live NanoIsland preview stage for `gallery_window`:
//! - Renders the real [`nano_island_view`] directly with full native interactivity (hover/click
//!   expand & collapse, page flip, IM side-wing click, interactive controls inside all 14 pages,
//!   and live GPU liquid-bridge detach & merge).
//! - Top-right material switcher (`液态玻璃` / `纯黑` / `磨砂`), scrollable preview stage,
//!   calm Original-Card surface backdrop, and bottom `取消 / 保存` commit footer.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{
    MacTheme,
    controls::MacSegmentedControl,
    icons::MacIcon,
    tokens::{
        sizes::ControlSize,
        typography::{MacTextRole, MacTypography},
    },
};
use rune::{
    Color, Drag, El, Phase, ScrollFade, ScrollSpec, Spring, TextStyle, Tx, col, el, icon, row,
    spacer, text,
};

use crate::{
    colors::{
        fg_primary, fg_secondary, gallery_preview_stage_rim, gallery_preview_stage_shadow,
        island_palette_for_style_tinted,
    },
    island::{
        ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_DETACHED_H_DIP,
        ISLAND_DETACHED_RADIUS_DIP, ISLAND_DETACHED_W_DIP, IslandPhase, IslandShapeStyle,
        NanoIslandState,
        capsule::island_surface_chrome_with_blur,
        copy::island_v2_page_title,
        nano_island_poll, nano_island_view, rect_edge_gap_dip_f32, render_island_full_card,
    },
    settings_window::Label,
};

use super::{
    gallery_island::{GalleryIslandState, PreviewDetachedCard, resolved_live_island_for_view},
    gallery_island_forms::loc,
    gallery_window::Gallery,
};

const LIVE_STAGE_MIN_H: f32 = 420.0;

impl GalleryIslandState {
    /// Computes a stage-clamped detached card size scaled to fit cleanly in the live preview.
    pub(super) fn preview_detached_size(&self) -> (f32, f32) {
        let (sw, _sh) = self.preview_stage_size;
        let scale = self.live_island.effective_scale().clamp(0.76, 0.92);
        let w = (ISLAND_DETACHED_W_DIP * scale).min((sw - 24.0).max(200.0));
        let h = (ISLAND_DETACHED_H_DIP * scale).clamp(112.0, 142.0);
        (w, h)
    }

    /// Handles downward pull-out drag directly from the compact preview capsule to stretch a live
    /// GPU liquid bridge and detach a floating mini-card inside the preview stage.
    pub(crate) fn handle_preview_capsule_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        let (sw, sh) = self.preview_stage_size;
        let main_rect = self.live_island.current_capsule_rect_dip(sw, sh);
        match d.phase {
            Phase::Down => {
                d.data = 0.0;
            }
            Phase::Move => {
                if d.data <= 0.5 && d.dy >= 16.0 {
                    d.data = 1.0;
                    let page_id = self.live_island.active_page_id();
                    let (dw, dh) = self.preview_detached_size();
                    let x = (main_rect[0] + (main_rect[2] - dw) * 0.5)
                        .clamp(8.0, (sw - dw - 8.0).max(8.0));
                    let y = (main_rect[1] + main_rect[3] + (d.dy - 12.0).max(4.0))
                        .clamp(main_rect[1] + main_rect[3] + 2.0, (sh - dh - 10.0).max(8.0));
                    let det_rect = [x, y, dw, dh];
                    let gap = rect_edge_gap_dip_f32(main_rect, det_rect);
                    self.live_island.begin_detach_drag(page_id, det_rect);
                    self.live_island.set_bridge_main_rect(Some(main_rect));
                    self.live_island.update_bridge_proximity(det_rect, gap);
                    tx.wake_after(Duration::ZERO);
                } else if d.data > 0.5
                    && let Some(drag) = &self.live_island.bridge_drag
                {
                    let [_, _, dw, dh] = drag.detached_rect_dip;
                    let x = (main_rect[0] + (main_rect[2] - dw) * 0.5 + d.dx)
                        .clamp(8.0, (sw - dw - 8.0).max(8.0));
                    let y = (main_rect[1] + main_rect[3] + d.dy)
                        .clamp(main_rect[1] + 6.0, (sh - dh - 10.0).max(8.0));
                    let det_rect = [x, y, dw, dh];
                    let gap = rect_edge_gap_dip_f32(main_rect, det_rect);
                    self.live_island.update_bridge_proximity(det_rect, gap);
                    tx.wake_after(Duration::ZERO);
                }
            }
            Phase::Up => {
                if d.data > 0.5 {
                    let detached = self.live_island.bridge_drag.as_ref().and_then(|drag| {
                        let gap = rect_edge_gap_dip_f32(main_rect, drag.detached_rect_dip);
                        if !d.cancelled() && gap > ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
                            Some(PreviewDetachedCard {
                                widget_id: drag.widget_id.clone(),
                                rect: drag.detached_rect_dip,
                                dragging: false,
                            })
                        } else {
                            None
                        }
                    });
                    if let Some(card) = detached {
                        self.live_island.bridge_drag = None;
                        self.live_island.bridge_opacity.snap(0.0);
                        self.live_island.phase = IslandPhase::Compact;
                        self.preview_detached = Some(card);
                    } else {
                        self.live_island.start_animated_merge();
                    }
                    tx.wake_after(Duration::ZERO);
                }
                d.data = 0.0;
            }
        }
    }

    /// Handles dragging an already-detached floating mini-card inside the preview stage, engaging
    /// the real GPU liquid bridge when dragged near the main island and fusing back on drop.
    pub(super) fn handle_preview_detached_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        let (sw, sh) = self.preview_stage_size;
        let main_rect = self.live_island.current_capsule_rect_dip(sw, sh);
        match d.phase {
            Phase::Down => {
                if let Some(card) = &mut self.preview_detached {
                    card.dragging = true;
                    d.data = card.rect[0] + card.rect[1] * 10_000.0;
                    let rect = card.rect;
                    let widget_id = card.widget_id.clone();
                    let gap = rect_edge_gap_dip_f32(main_rect, rect);
                    self.live_island.begin_detach_drag(widget_id, rect);
                    self.live_island.set_bridge_main_rect(Some(main_rect));
                    self.live_island.update_bridge_proximity(rect, gap);
                    tx.wake_after(Duration::ZERO);
                }
            }
            Phase::Move => {
                if let Some(card) = &mut self.preview_detached {
                    let start_y = (d.data / 10_000.0).floor();
                    let start_x = d.data - start_y * 10_000.0;
                    let [_, _, dw, dh] = card.rect;
                    let nx = (start_x + d.dx).clamp(8.0, (sw - dw - 8.0).max(8.0));
                    let ny = (start_y + d.dy).clamp(main_rect[1] + 6.0, (sh - dh - 10.0).max(8.0));
                    card.rect[0] = nx;
                    card.rect[1] = ny;
                    let rect = card.rect;
                    let gap = rect_edge_gap_dip_f32(main_rect, rect);
                    self.live_island.update_bridge_proximity(rect, gap);
                    tx.wake_after(Duration::ZERO);
                }
            }
            Phase::Up => {
                let should_merge = self.preview_detached.as_ref().is_some_and(|card| {
                    let gap = rect_edge_gap_dip_f32(main_rect, card.rect);
                    !d.cancelled()
                        && (self.live_island.phase == IslandPhase::BridgingMerge
                            || gap <= ISLAND_BRIDGE_RELEASE_GAP_DIP)
                });
                if should_merge {
                    self.preview_detached = None;
                    self.live_island.start_animated_merge();
                } else {
                    if let Some(card) = &mut self.preview_detached {
                        card.dragging = false;
                    }
                    self.live_island.bridge_drag = None;
                    self.live_island.bridge_opacity.snap(0.0);
                    self.live_island.phase = IslandPhase::Compact;
                }
                tx.wake_after(Duration::ZERO);
            }
        }
    }

    /// Triggers animated liquid-bridge fusion of the floating detached preview card back into the island.
    pub(super) fn recall_preview_detached(&mut self) {
        let Some(card) = self.preview_detached.take() else {
            return;
        };
        let (sw, sh) = self.preview_stage_size;
        let main_rect = self.live_island.current_capsule_rect_dip(sw, sh);
        self.live_island
            .begin_detach_drag(card.widget_id, card.rect);
        self.live_island.set_bridge_main_rect(Some(main_rect));
        self.live_island.start_animated_merge();
    }
}

/// Strict zero-FPS Rune poll driver for [`Gallery`], stepping the embedded live
/// [`NanoIslandState`] springs, timers, waveform, and animated liquid-bridge handoff only while
/// the NanoIsland workbench tab is active.
pub fn gallery_poll(s: &mut Gallery, now: f64, tx: &mut Tx) -> bool {
    if !s.island_studio.active {
        return false;
    }

    let locale = s.locale;
    let dark = s.dark;
    let reduced = s.reduced;
    let blur = s.blur_percent;
    s.island_studio
        .sync_live_island_appearance(locale, dark, reduced, blur);

    let mut changed = nano_island_poll(&mut s.island_studio.live_island, now, tx);

    // Promote an animated liquid-bridge detach into a draggable floating preview card the exact
    // frame it reaches handoff readiness, without flicker.
    let pending_handoff = s
        .island_studio
        .live_island
        .bridge_drag
        .as_ref()
        .and_then(|drag| {
            drag.is_awaiting_handoff()
                .then(|| (drag.widget_id.clone(), drag.rendered_detached_rect_dip()))
        });
    if let Some((widget_id, raw_rect)) = pending_handoff {
        let (sw, sh) = s.island_studio.preview_stage_size;
        let (dw, dh) = s.island_studio.preview_detached_size();
        let x = raw_rect[0].clamp(8.0, (sw - dw - 8.0).max(8.0));
        let y = raw_rect[1].clamp(64.0, (sh - dh - 12.0).max(64.0));
        let _ = s
            .island_studio
            .live_island
            .complete_detached_handoff(&widget_id);
        s.island_studio.preview_detached = Some(PreviewDetachedCard {
            widget_id,
            rect: [x, y, dw, dh],
            dragging: false,
        });
        changed = true;
    }

    changed
}

fn render_preview_detached_card(
    s: &Gallery,
    island: &NanoIslandState,
    card: &PreviewDetachedCard,
) -> El {
    let [x, y, w, h] = card.rect;
    let dark = island.effective_dark();
    let palette = island_palette_for_style_tinted(
        dark,
        island.config.style_mode,
        island.reduce_transparency,
        island.hub.album_accent_rgb,
    );
    let radius = ISLAND_DETACHED_RADIUS_DIP.min(w.min(h) * 0.5);
    let title = island_v2_page_title(&card.widget_id, s.locale);
    let recall_lbl = loc(
        s.locale,
        "融合回灵动岛",
        "融合回靈動島",
        "Merge back into NanoIsland",
    );

    let header = row()
        .key("island-preview-detached-header")
        .w_full()
        .h(24.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .hit()
        .on_drag(|g: &mut Gallery, d, tx| {
            g.island_studio.handle_preview_detached_drag(d, tx);
        })
        .child(
            text(title)
                .font(TextStyle::new(11.0, 640.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            el().key("island-preview-detached-recall")
                .size(20.0, 20.0)
                .radius(6.0)
                .center()
                .role("button")
                .label(recall_lbl)
                .hover(palette.pill_button_hover)
                .hit()
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.recall_preview_detached();
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::XMARK, 9.5).color(palette.text_secondary)),
        );

    let body_w = (w - 16.0).max(160.0);
    let body = el()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(8.0)
        .pb(8.0)
        .clip_rounded(10.0)
        .child(render_island_full_card(island, &card.widget_id, body_w));

    let shell = col()
        .key("island-preview-detached-card")
        .absolute(x, y)
        .size(w, h)
        .opacity(if card.dragging { 0.0 } else { 1.0 })
        .motion(Spring::NONE)
        .hit()
        .on_drag(|g: &mut Gallery, d, tx| {
            g.island_studio.handle_preview_detached_drag(d, tx);
        })
        .child(header)
        .child(body);

    island_surface_chrome_with_blur(
        shell,
        island.config.style_mode,
        dark,
        island.reduce_transparency,
        Some(island.blur_percent),
        radius,
        &palette,
    )
}

fn render_live_island_stage(s: &Gallery, stage_w: f32, stage_h: f32) -> El {
    let stage_size = (stage_w.max(320.0), stage_h.max(LIVE_STAGE_MIN_H));
    let island = resolved_live_island_for_view(s, stage_size);
    let shape = IslandShapeStyle::from_pref(s.island_studio.settings.shape_style);
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);

    let stage_fill = fg.alpha(if s.dark { 0.03 } else { 0.025 });
    let mut stage = el()
        .key("island-right-live-capsule")
        .w(stage_size.0)
        .h(stage_size.1)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .fill(stage_fill)
        .border(1.0, fg.alpha(if s.dark { 0.10 } else { 0.08 }))
        .on_layout_tx(move |g: &mut Gallery, rect, tx: &mut Tx| {
            let next = (rect[2].max(320.0), rect[3].max(LIVE_STAGE_MIN_H));
            if (g.island_studio.preview_stage_size.0 - next.0).abs() > 0.5
                || (g.island_studio.preview_stage_size.1 - next.1).abs() > 0.5
            {
                g.island_studio.preview_stage_size = next;
                g.island_studio.live_island.canvas_size_dip = next;
            }
            tx.live_only();
        });

    if !shape.is_edge_notch() {
        stage = stage.child(
            el().absolute(0.0, 0.0)
                .w(stage_size.0)
                .h(20.0)
                .fill(fg.alpha(if s.dark { 0.04 } else { 0.035 }))
                .inert(),
        );
    }

    // Real interactive NanoIsland tree (no `.inert()`): supports hover/click expand & collapse,
    // native page arrows/dots/wheel flip, real controls inside all 14 islands, IM side-wing click,
    // and live GPU liquid-bridge detach & merge.
    stage = stage.child(
        el().key("island-preview-live-host")
            .absolute(0.0, 0.0)
            .size(stage_size.0, stage_size.1)
            .child(nano_island_view(&island)),
    );

    if let Some(card) = &s.island_studio.preview_detached {
        stage = stage.child(render_preview_detached_card(s, &island, card));
    }

    let hint = loc(
        s.locale,
        "直接悬停或点击体验展开/收起 · 拖出或点分离体验液桥分离与融合",
        "直接懸停或點按體驗展開/收合 · 拖出或點分離體驗液橋分離與融合",
        "Hover or click to expand · Drag out or click detach for Liquid Bridge",
    );
    stage = stage.child(
        row()
            .key("island-preview-interact-hint")
            .absolute(12.0, (stage_size.1 - 24.0).max(8.0))
            .w((stage_size.0 - 24.0).max(80.0))
            .h(18.0)
            .center()
            .inert()
            .child(
                text(hint)
                    .font(TextStyle::new(10.5, 480.0))
                    .color(sub)
                    .truncate(),
            ),
    );

    stage
}

fn render_island_preview_footer(s: &Gallery, fg: Color, theme: &MacTheme) -> El {
    let save_lbl = loc(s.locale, "保存", "儲存", "Save");
    let cancel_lbl = Label::Cancel.text(s.locale);
    let btn_font = MacTypography::style(MacTextRole::Body, false);
    row()
        .key("gallery-island-preview-footer")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(spacer())
        .child(
            row()
                .key("gallery-island-cancel")
                .size(76.0, 32.0)
                .center()
                .role("button")
                .label(cancel_lbl)
                .radius(16.0)
                .fill(fg.alpha(0.07))
                .hover(fg.alpha(0.13))
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.discard_draft();
                    tx.close_window();
                })
                .child(text(cancel_lbl).font(btn_font).color(fg)),
        )
        .child(
            row()
                .key("gallery-island-save")
                .size(80.0, 32.0)
                .center()
                .role("button")
                .label(save_lbl)
                .radius(16.0)
                .fill(theme.accent_color())
                .hover(theme.accent_color().alpha(0.88))
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.commit_draft();
                    if let Some(save) = &g.save {
                        match save(&g.draft) {
                            Ok(()) => tx.close_window(),
                            Err(error) => g.error = Some(error),
                        }
                    } else {
                        tx.close_window();
                    }
                })
                .child(text(save_lbl).font(btn_font).color(Color::WHITE)),
        )
}

/// Renders the right-hand NanoIsland live interactive preview pane:
/// clean Original-Card backdrop, top-right material switcher, scrollable single full-stage real
/// interactive NanoIsland, and bottom `取消 / 保存` buttons.
pub(super) fn render_right_preview_pane(
    s: &Gallery,
    preview_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let fg = fg_primary(s.dark);
    let accent = theme.accent_color();
    let enabled = s.island_studio.settings.enabled;
    let title = loc(s.locale, "灵动岛预览", "靈動島預覽", "NanoIsland Preview");
    let toggle_lbl = if enabled {
        loc(s.locale, "已开启", "已開啟", "On")
    } else {
        loc(s.locale, "未开启", "未開啟", "Off")
    };
    let (tog_bg, tog_hover, tog_ink) = if enabled {
        (accent, accent.alpha(0.86), Color::WHITE)
    } else {
        (fg.alpha(0.08), fg.alpha(0.15), fg)
    };

    let material_labels = [
        Label::IslandStyleGlass.text(s.locale),
        loc(s.locale, "纯黑", "純黑", "Black"),
        Label::IslandStyleFrosted.text(s.locale),
    ];
    let selected_material = (s.island_studio.settings.style_mode as usize).min(2);
    let material_switcher = MacSegmentedControl::new(&material_labels, Some(selected_material))
        .key("island-preview-material-segment")
        .label(Label::IslandStyleMode.text(s.locale))
        .size(ControlSize::Small)
        .on_select_tx(|g: &mut Gallery, idx, tx: &mut Tx| {
            g.island_studio.settings.style_mode = (idx as u32).min(2);
            g.island_studio.mark_draft_changed();
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);

    let header = row()
        .key("island-preview-header")
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text(title)
                .font(TextStyle::new(14.0, 650.0))
                .color(fg)
                .truncate(),
        )
        .child(
            row()
                .key("island-quick-enable-pill")
                .h(22.0)
                .px(8.5)
                .radius(11.0)
                .center()
                .role("switch")
                .label(toggle_lbl)
                .fill(tog_bg)
                .hover(tog_hover)
                .hit()
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.settings.enabled = !g.island_studio.settings.enabled;
                    g.island_studio.mark_draft_changed();
                    tx.wake_after(Duration::ZERO);
                })
                .child(text(toggle_lbl).font(TextStyle::new(10.5, 600.0)).color(tog_ink)),
        )
        .child(spacer())
        .child(material_switcher);

    const INSET_T: f32 = 14.0;
    const INSET_R: f32 = 14.0;
    const INSET_B: f32 = 14.0;
    const STAGE_RADIUS: f32 = 22.0;

    let card_w = (preview_w - INSET_R).max(1.0);
    let card_h = (body_h - INSET_T - INSET_B).max(1.0);
    let stage_w = (card_w - 32.0).max(320.0);
    let viewport_stage_h = (card_h - 116.0).max(LIVE_STAGE_MIN_H);
    let plain_fill = fg.alpha(if s.dark { 0.05 } else { 0.035 });

    let stage_scroll = col()
        .key("gallery-island-preview-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(
            col()
                .w_full()
                .pb(8.0)
                .child(render_live_island_stage(s, stage_w, viewport_stage_h)),
        );

    let mut pane = col()
        .key("gallery-island-preview-pane")
        .w(card_w)
        .h(card_h)
        .min_h(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(STAGE_RADIUS)
        .continuous_corners()
        .clip_rounded(STAGE_RADIUS)
        .fill(plain_fill)
        .border(1.0, gallery_preview_stage_rim(s.dark, s.reduced))
        .wheel_scrolls("gallery-island-preview-scroll")
        .child(header)
        .child(stage_scroll);

    if let Some(err) = &s.error {
        pane = pane.child(
            text(err.clone())
                .font(MacTypography::style(MacTextRole::Body, false))
                .color(fg),
        );
    }
    let pane = pane.child(render_island_preview_footer(s, fg, theme));

    let mut frame = el()
        .w(card_w)
        .h(card_h)
        .radius(STAGE_RADIUS)
        .continuous_corners();
    if !s.reduced {
        frame = frame.shadow(4.0, 18.0, gallery_preview_stage_shadow(s.dark));
    }

    col()
        .w(preview_w)
        .h(body_h)
        .min_h(0.0)
        .pt(INSET_T)
        .pr(INSET_R)
        .pb(INSET_B)
        .child(frame.child(pane))
}

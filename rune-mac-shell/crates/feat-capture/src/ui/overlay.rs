//! Full-viewport NanoShot screenshot & annotation overlay view.

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass};
use macos_kit::tokens::glass::GlassTier;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTextStyleExt, MacTheme};
use rune::{
    Cursor, Drag, El, Key, KeyEvent, Live, Phase, Spring, SurfaceFit, Tx, WheelEvent, canvas, col,
    el, row, text, text_input,
};

use shell_ui::colors::{shot_palette, shot_rgba_color, shot_swatch_color};

use super::copy::shot_copy;
use super::live_runtime::{
    HINT_CARD_W_DIP, ShotOverlayLiveHandles, cached_ruler_ticks_shape, compute_hint_card_origin,
    reset_pointer_batch_on_down, sync_overlay_live_handles, take_pending_move_for_up,
    update_live_cursor_and_batch_move,
};
use super::loupe_view::build_loupe_card;
use super::ocr_view::build_ocr_overlay;
use super::state::{
    SHOT_VIEWPORT_MARGIN_DIP, ShotOverlayState, ShotPhase, ShotRectDip, build_shot_theme,
};
use super::toolbar::build_shot_toolbar;

const HANDLE_SIZE_DIP: f32 = 8.0;
const SIZE_PILL_H_DIP: f32 = 22.0;
const TEXT_EDITOR_W_DIP: f32 = 232.0;

fn build_dim_masks(state: &ShotOverlayState, active_rect: Option<ShotRectDip>) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let vw = state.viewport_w_dip.max(1.0);
    let vh = state.viewport_h_dip.max(1.0);
    let mut mask_layer = el()
        .key("shot-dim-mask-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden();

    let Some(r) = active_rect.filter(|rect| rect.is_valid()) else {
        return mask_layer.child(
            el().key("shot-dim-full")
                .absolute(0.0, 0.0)
                .size(vw, vh)
                .fill(pal.backdrop_dim),
        );
    };

    let left = r.x.clamp(0.0, vw);
    let top = r.y.clamp(0.0, vh);
    let right = r.right().clamp(left, vw);
    let bottom = r.bottom().clamp(top, vh);
    let mid_h = (bottom - top).max(0.0);

    if top > 0.0 {
        mask_layer = mask_layer.child(
            el().key("shot-dim-top")
                .absolute(0.0, 0.0)
                .size(vw, top)
                .fill(pal.backdrop_dim),
        );
    }
    if bottom < vh {
        mask_layer = mask_layer.child(
            el().key("shot-dim-bottom")
                .absolute(0.0, bottom)
                .size(vw, (vh - bottom).max(0.0))
                .fill(pal.backdrop_dim),
        );
    }
    if left > 0.0 && mid_h > 0.0 {
        mask_layer = mask_layer.child(
            el().key("shot-dim-left")
                .absolute(0.0, top)
                .size(left, mid_h)
                .fill(pal.backdrop_dim),
        );
    }
    if right < vw && mid_h > 0.0 {
        mask_layer = mask_layer.child(
            el().key("shot-dim-right")
                .absolute(right, top)
                .size((vw - right).max(0.0), mid_h)
                .fill(pal.backdrop_dim),
        );
    }
    mask_layer
}

fn build_pixel_ruler_and_crosshair(
    state: &ShotOverlayState,
    live: &ShotOverlayLiveHandles,
) -> Option<El> {
    if !state.ruler_enabled {
        return None;
    }
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let vw = state.viewport_w_dip.max(1.0);
    let vh = state.viewport_h_dip.max(1.0);
    let scale = state.dpi_scale.clamp(0.5, 4.0);
    let layer = el()
        .key("shot-pixel-ruler-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden()
        // Full-screen crosshair guides driven via GPU `Live` offsets for 0-rebuild cursor tracking.
        .child(
            el().key("shot-crosshair-h")
                .absolute(0.0, 0.0)
                .size(vw, 1.0)
                .live_offset(&live.crosshair_h_offset)
                .live_opacity(&live.crosshair_opacity)
                .fill(pal.crosshair_line),
        )
        .child(
            el().key("shot-crosshair-v")
                .absolute(0.0, 0.0)
                .size(1.0, vh)
                .live_offset(&live.crosshair_v_offset)
                .live_opacity(&live.crosshair_opacity)
                .fill(pal.crosshair_line),
        );

    // Precision pixel ruler ticks along top and left edges of active selection (or viewport top/left),
    // collapsed into 2 cached `Shape` strips + stably-keyed major labels.
    let origin_rect = state
        .selection
        .filter(|r| r.is_valid())
        .unwrap_or_else(|| ShotRectDip::new(0.0, 0.0, vw, vh));
    let top_w = origin_rect.width.min((vw - origin_rect.x).max(1.0)).max(1.0);
    let left_h = origin_rect.height.min((vh - origin_rect.y).max(1.0)).max(1.0);

    let top_shape = cached_ruler_ticks_shape(true, top_w, scale, pal.ruler_tick);
    let left_shape = cached_ruler_ticks_shape(false, left_h, scale, pal.ruler_tick);

    let mut top_bar = el()
        .key("shot-ruler-top")
        .absolute(origin_rect.x, (origin_rect.y - 16.0).max(0.0))
        .size(top_w, 16.0)
        .fill(pal.ruler_bg)
        .child(
            canvas(top_shape)
                .key("shot-ruler-top-ticks")
                .absolute(0.0, 0.0)
                .size(top_w, 16.0),
        );

    let max_major = (((top_w * scale) as i32) / 100).clamp(0, 16);
    for major in 1..=max_major {
        let px = major * 100;
        let x_dip = px as f32 / scale;
        if x_dip + 28.0 >= top_w {
            break;
        }
        top_bar = top_bar.child(
            el().key(format!("shot-ruler-top-lbl-{px}"))
                .absolute(x_dip + 2.0, 1.0)
                .child(
                    text(px.to_string())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false).tabular_nums())
                        .color(pal.ruler_label),
                ),
        );
    }

    let left_bar = el()
        .key("shot-ruler-left")
        .absolute((origin_rect.x - 16.0).max(0.0), origin_rect.y)
        .size(16.0, left_h)
        .fill(pal.ruler_bg)
        .child(
            canvas(left_shape)
                .key("shot-ruler-left-ticks")
                .absolute(0.0, 0.0)
                .size(16.0, left_h),
        );

    Some(layer.child(top_bar).child(left_bar))
}

fn build_snap_highlight(state: &ShotOverlayState) -> Option<El> {
    if state.selection.is_some() {
        return None;
    }
    let rect = state.snap_rect.filter(|r| r.is_valid())?;
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let mut layer = el()
        .key("shot-snap-highlight")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden()
        .child(
            el().key("shot-snap-frame")
                .absolute(rect.x, rect.y)
                .size(rect.width, rect.height)
                .radius(2.0)
                .border(2.5, pal.snap_border),
        );

    let title_text = if !state.snap_hierarchy_label.is_empty() && !state.snap_window_title.is_empty() {
        format!("{} · {}", state.snap_window_title, state.snap_hierarchy_label)
    } else if !state.snap_hierarchy_label.is_empty() {
        state.snap_hierarchy_label.clone()
    } else {
        state.snap_window_title.clone()
    };

    if !title_text.is_empty() {
        let label_y = if rect.y >= SIZE_PILL_H_DIP + 10.0 {
            rect.y - SIZE_PILL_H_DIP - 6.0
        } else {
            rect.y + 8.0
        };
        let label_x = rect
            .x
            .clamp(SHOT_VIEWPORT_MARGIN_DIP, (state.viewport_w_dip - 280.0).max(SHOT_VIEWPORT_MARGIN_DIP));
        layer = layer.child(
            row()
                .key("shot-snap-title-pill")
                .absolute(label_x, label_y)
                .h(SIZE_PILL_H_DIP)
                .px(8.0)
                .center_y()
                .radius(11.0)
                .continuous_corners()
                .fill(pal.pill_bg)
                .border(1.0, pal.snap_border)
                .child(
                    text(title_text)
                        .font(MacTypography::single_line(MacTextRole::Caption1, true))
                        .color(pal.pill_fg)
                        .truncate(),
                ),
        );
    }
    Some(layer)
}

fn build_selection_chrome(state: &ShotOverlayState, rect: ShotRectDip) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let half = HANDLE_SIZE_DIP * 0.5;
    let mx = rect.x + rect.width * 0.5;
    let my = rect.y + rect.height * 0.5;
    let handles = [
        (rect.x, rect.y),
        (mx, rect.y),
        (rect.right(), rect.y),
        (rect.right(), my),
        (rect.right(), rect.bottom()),
        (mx, rect.bottom()),
        (rect.x, rect.bottom()),
        (rect.x, my),
    ];

    let scale = if state.dpi_scale.is_finite() && state.dpi_scale > 0.1 {
        state.dpi_scale
    } else {
        1.0
    };
    let phys_w = (rect.width * scale).round().max(1.0) as u32;
    let phys_h = (rect.height * scale).round().max(1.0) as u32;
    let size_label = format!("{phys_w} × {phys_h}");

    let ruler_lift = if state.ruler_enabled { 18.0 } else { 0.0 };
    let pill_y = if rect.y >= SIZE_PILL_H_DIP + 10.0 + ruler_lift {
        rect.y - SIZE_PILL_H_DIP - 6.0 - ruler_lift
    } else {
        rect.y + 8.0
    };
    let pill_x = rect
        .x
        .clamp(SHOT_VIEWPORT_MARGIN_DIP, (state.viewport_w_dip - 120.0).max(SHOT_VIEWPORT_MARGIN_DIP));

    let mut chrome = el()
        .key("shot-selection-chrome")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden()
        .child(
            el().key("shot-selection-border")
                .absolute(rect.x, rect.y)
                .size(rect.width, rect.height)
                .border(1.5, pal.selection_border)
                .outline(1.0, 0.0, pal.selection_outer_shadow),
        )
        .child(
            row()
                .key("shot-selection-size-pill")
                .absolute(pill_x, pill_y)
                .h(SIZE_PILL_H_DIP)
                .px(8.0)
                .center()
                .radius(11.0)
                .continuous_corners()
                .fill(pal.pill_bg)
                .border(1.0, pal.pill_border)
                .child(
                    text(size_label)
                        .font(MacTypography::single_line(MacTextRole::Caption1, true).tabular_nums())
                        .color(pal.pill_fg),
                ),
        );

    for (idx, (hx, hy)) in handles.into_iter().enumerate() {
        chrome = chrome.child(
            el().key(format!("shot-handle-{idx}"))
                .absolute(hx - half, hy - half)
                .size(HANDLE_SIZE_DIP, HANDLE_SIZE_DIP)
                .radius(half)
                .fill(pal.handle_fill)
                .border(1.5, pal.handle_border),
        );
    }
    chrome
}

fn build_shortcut_hint_card(
    state: &ShotOverlayState,
    theme: &MacTheme,
    hint_card_offset: &Live<[f32; 2]>,
) -> Option<El> {
    if !state.show_shortcut_hints || state.phase != ShotPhase::Selecting {
        return None;
    }
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let (_card_x, default_y) = compute_hint_card_origin(state, state.cursor_dip);

    let hint_lines = [copy.hint_snap, copy.hint_ruler, copy.hint_color, copy.hint_actions];
    let mut card = col()
        .key("shot-shortcut-hint-card")
        .w(HINT_CARD_W_DIP)
        .padding(9.0)
        .gap(3.0)
        .radius(12.0)
        .continuous_corners()
        .fill(pal.hint_card_bg)
        .border(1.0, pal.hint_card_border);

    for line in hint_lines {
        card = card.child(
            text(line)
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_secondary)
                .truncate(),
        );
    }

    let glass = apply_elevation_shadow_level(
        apply_liquid_glass(card, GlassTier::Popover, theme),
        theme,
        ShadowElevation::Hud,
    );
    Some(
        el().key("shot-shortcut-hint-anchor")
            .absolute(0.0, default_y)
            .live_offset(hint_card_offset)
            .a11y_hidden()
            .child(glass),
    )
}

fn build_inline_text_editor(state: &ShotOverlayState, theme: &MacTheme) -> Option<El> {
    if state.phase != ShotPhase::EditingText {
        return None;
    }
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let text_color = if state.custom_color_active {
        shot_rgba_color(state.custom_color_rgba)
    } else {
        shot_swatch_color(state.color_idx)
    };

    let (raw_x, raw_y) = state.text_anchor_dip.unwrap_or_else(|| {
        state
            .selection
            .map_or((state.viewport_w_dip * 0.4, state.viewport_h_dip * 0.4), |s| {
                (s.x + 24.0, s.y + 24.0)
            })
    });
    let max_x = (state.viewport_w_dip - TEXT_EDITOR_W_DIP - SHOT_VIEWPORT_MARGIN_DIP)
        .max(SHOT_VIEWPORT_MARGIN_DIP);
    let max_y = (state.viewport_h_dip - 88.0 - SHOT_VIEWPORT_MARGIN_DIP).max(SHOT_VIEWPORT_MARGIN_DIP);
    let tx = raw_x.clamp(SHOT_VIEWPORT_MARGIN_DIP, max_x);
    let ty = raw_y.clamp(SHOT_VIEWPORT_MARGIN_DIP, max_y);

    let input = text_input(
        &state.text_draft,
        MacTypography::style(MacTextRole::Body, false),
    )
    .key("shot-inline-text-input")
    .label(copy.tool_text)
    .w_full()
    .color(text_color)
    .caret(pal.accent, pal.accent.alpha(0.32))
    .placeholder(copy.text_placeholder, pal.text_muted)
    .on_edit(|st: &mut ShotOverlayState| &mut st.text_draft)
    .on_submit(|st: &mut ShotOverlayState, _tx: &mut Tx| {
        let content = st.text_draft.text.clone();
        st.phase = ShotPhase::Annotating;
        if let Some(cb) = &st.callbacks.on_commit_text {
            cb(&content);
        }
    })
    .on_input_key(|st: &mut ShotOverlayState, ev: &KeyEvent, tx: &mut Tx| {
        if ev.key == Key::Escape {
            st.phase = ShotPhase::Annotating;
            tx.focus("shot-overlay-root", false);
            true
        } else {
            false
        }
    });

    let commit_btn = MacButton::new(copy.text_commit)
        .key("shot-inline-text-commit")
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .on_press(|st: &mut ShotOverlayState| {
            let content = st.text_draft.text.clone();
            st.phase = ShotPhase::Annotating;
            if let Some(cb) = &st.callbacks.on_commit_text {
                cb(&content);
            }
        })
        .build(theme);

    let box_el = col()
        .key("shot-inline-text-box")
        .w(TEXT_EDITOR_W_DIP)
        .padding(8.0)
        .gap(6.0)
        .radius(10.0)
        .continuous_corners()
        .fill(pal.text_edit_bg)
        .border(1.5, pal.text_edit_border)
        .child(input)
        .child(row().w_full().justify_end().child(commit_btn));

    let elevated = apply_elevation_shadow_level(
        apply_liquid_glass(box_el, GlassTier::Popover, theme),
        theme,
        ShadowElevation::Hud,
    );
    Some(el().key("shot-inline-text-anchor").absolute(tx, ty).child(elevated))
}

fn build_selected_annotation_chrome(state: &ShotOverlayState) -> Option<El> {
    let r = state.selected_annotation_rect.filter(|rect| rect.is_valid())?;
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let corner_sz = 6.0_f32;
    let half = corner_sz * 0.5;
    let corners = [
        (r.x, r.y),
        (r.right(), r.y),
        (r.right(), r.bottom()),
        (r.x, r.bottom()),
    ];
    let mut layer = el()
        .key("shot-selected-annotation-chrome")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden()
        .child(
            el().key("shot-selected-annotation-frame")
                .absolute(r.x, r.y)
                .size(r.width, r.height)
                .radius(2.0)
                .border(1.5, pal.accent)
                .outline(1.0, 0.0, pal.selection_outer_shadow),
        );
    for (idx, (hx, hy)) in corners.into_iter().enumerate() {
        layer = layer.child(
            el().key(format!("shot-selected-ann-handle-{idx}"))
                .absolute(hx - half, hy - half)
                .size(corner_sz, corner_sz)
                .radius(1.5)
                .fill(pal.handle_fill)
                .border(1.25, pal.accent),
        );
    }
    Some(layer)
}

fn build_status_hint(state: &ShotOverlayState) -> Option<El> {
    let hint = state.status_hint.as_deref().filter(|s| !s.is_empty())?;
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    Some(
        row()
            .key("shot-status-hint")
            .absolute(SHOT_VIEWPORT_MARGIN_DIP, SHOT_VIEWPORT_MARGIN_DIP)
            .h(24.0)
            .px(10.0)
            .center_y()
            .radius(12.0)
            .continuous_corners()
            .fill(pal.pill_bg)
            .border(1.0, pal.pill_border)
            .a11y_hidden()
            .child(
                text(hint.to_owned())
                    .font(MacTypography::single_line(MacTextRole::Caption1, true))
                    .color(pal.pill_fg),
            ),
    )
}

/// Renders the complete full-viewport NanoShot screenshot, selection, pixel ruler, loupe,
/// auto-dodging shortcut hint card, dual-tier toolbar, inline text, and OCR overlay tree.
pub fn shot_overlay_view(state: &ShotOverlayState) -> El {
    let theme = build_shot_theme(state.theme_dark, state.reduce_transparency, state.locale);
    let live = sync_overlay_live_handles(state);
    let vw = state.viewport_w_dip.max(1.0);
    let vh = state.viewport_h_dip.max(1.0);
    let active_rect = state.selection.or(state.snap_rect);

    let root_cursor = if state.annotation_dragging {
        Cursor::Grabbing
    } else if state.annotation_hovered {
        Cursor::Move
    } else {
        Cursor::Default
    };

    let mut root = el()
        .key("shot-overlay-root")
        .size(vw, vh)
        .motion(Spring::NONE)
        .focusable(true)
        .no_focus_ring()
        .hit()
        .cursor(root_cursor)
        .on_drag(|st: &mut ShotOverlayState, d: &mut Drag, tx: &mut Tx| match d.phase {
            Phase::Down => {
                tx.focus("shot-overlay-root", false);
                reset_pointer_batch_on_down(st, d.x, d.y);
                if d.clicks >= 2
                    && let Some(cb) = &st.callbacks.on_double_click
                {
                    cb(d.x, d.y);
                } else if let Some(cb) = &st.callbacks.on_pointer_down {
                    cb(d.x, d.y);
                }
            }
            Phase::Move => {
                if let Some((mx, my)) = update_live_cursor_and_batch_move(st, d.x, d.y)
                    && let Some(cb) = &st.callbacks.on_pointer_move
                {
                    cb(mx, my);
                }
                tx.live_only();
            }
            Phase::Up => {
                if let Some((fx, fy)) = take_pending_move_for_up(st, d.x, d.y)
                    && let Some(cb) = &st.callbacks.on_pointer_move
                {
                    cb(fx, fy);
                }
                if let Some(cb) = &st.callbacks.on_pointer_up {
                    cb(d.x, d.y);
                }
            }
        })
        .on_pointer_move_local(|st: &mut ShotOverlayState, pt, tx: &mut Tx| {
            if let Some((mx, my)) = update_live_cursor_and_batch_move(st, pt.x, pt.y)
                && let Some(cb) = &st.callbacks.on_pointer_move
            {
                cb(mx, my);
            }
            tx.live_only();
        })
        .on_secondary_press_local(|st: &mut ShotOverlayState, pt, _tx: &mut Tx| {
            if let Some(cb) = &st.callbacks.on_secondary_click {
                cb(pt.x, pt.y);
            }
        })
        .on_wheel(|st: &mut ShotOverlayState, ev: WheelEvent, _tx: &mut Tx| {
            let delta = ev.ticks.unwrap_or(ev.dy);
            if delta.abs() > f32::EPSILON
                && let Some(cb) = &st.callbacks.on_wheel_event
            {
                cb(delta, ev.mods.ctrl || ev.mods.cmd);
                true
            } else {
                false
            }
        })
        .on_key_preview(|st: &mut ShotOverlayState, ev: &KeyEvent, _tx: &mut Tx| {
            if let Some(cb) = &st.callbacks.on_key_event {
                cb(ev);
                true
            } else {
                false
            }
        });

    if let Some(frozen) = &state.frozen_pixels {
        root = root.child(
            el().key("shot-frozen-backdrop")
                .absolute(0.0, 0.0)
                .size(vw, vh)
                .pixels_fit(frozen, SurfaceFit::Fill)
                .a11y_hidden(),
        );
    }

    root = root.child(build_dim_masks(state, active_rect));

    if let Some(ann) = &state.annotation_layer_pixels {
        root = root.child(
            el().key("shot-annotation-layer")
                .absolute(0.0, 0.0)
                .size(vw, vh)
                .pixels_fit(ann, SurfaceFit::Fill)
                .a11y_hidden(),
        );
    }

    if let Some(ruler_el) = build_pixel_ruler_and_crosshair(state, &live) {
        root = root.child(ruler_el);
    }

    if let Some(snap_el) = build_snap_highlight(state) {
        root = root.child(snap_el);
    }

    if let Some(sel) = state.selection.filter(|r| r.is_valid()) {
        root = root.child(build_selection_chrome(state, sel));
        if let Some(ann_sel) = build_selected_annotation_chrome(state) {
            root = root.child(ann_sel);
        }
        if matches!(
            state.phase,
            ShotPhase::Annotating | ShotPhase::EditingText | ShotPhase::OcrOverlay
        ) {
            let (toolbar_el, _) = build_shot_toolbar(state, sel);
            root = root.child(toolbar_el);
        }
    }

    if let Some(ocr_el) = build_ocr_overlay(state) {
        root = root.child(ocr_el);
    }
    if let Some(text_el) = build_inline_text_editor(state, &theme) {
        root = root.child(text_el);
    }
    if let Some(loupe_el) = build_loupe_card(state, &theme, &live.loupe_offset) {
        root = root.child(loupe_el);
    }
    if let Some(hint_card) = build_shortcut_hint_card(state, &theme, &live.hint_card_offset) {
        root = root.child(hint_card);
    }
    if let Some(hint_el) = build_status_hint(state) {
        root = root.child(hint_el);
    }

    root
}

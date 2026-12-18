//! Full-viewport click-through vertical scroll-stitching overlay with outer dim mask,
//! pixel-exact selection border, and pure auto-growing side preview image.

use rune::{Color, El, Spring, SurfaceFit, el};

use crate::colors::shot_palette;

use super::state::{SHOT_VIEWPORT_MARGIN_DIP, ShotRectDip, ShotStitchState};

/// Preferred logical width of the pure side-by-side scroll-stitch preview strip (DIPs).
pub const STITCH_PANEL_W_DIP: f32 = 240.0;
/// Logical corner radius of the pure side-by-side scroll-stitch preview image (DIPs).
pub const STITCH_PANEL_RADIUS_DIP: f32 = 6.0;

const STITCH_PREVIEW_GAP_DIP: f32 = 12.0;
const STITCH_PREVIEW_MIN_W_DIP: f32 = 120.0;
const STITCH_PREVIEW_MAX_W_DIP: f32 = 260.0;
const STITCH_BORDER_STROKE_DIP: f32 = 1.5;

/// Computes the pure side-by-side preview rectangle beside `sel`:
/// - Places the preview on the **right** of `sel` by default;
/// - Flips to the **left** of `sel` when right space is insufficient;
/// - Grows vertically in real time following `output_height / output_width` as the user scrolls,
///   sliding upward toward the viewport top margin before clamping to full viewport height.
#[must_use]
pub fn compute_stitch_preview_rect(
    sel: ShotRectDip,
    viewport_w: f32,
    viewport_h: f32,
    output_w: u32,
    output_h: u32,
) -> ShotRectDip {
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let gap = STITCH_PREVIEW_GAP_DIP;

    let ideal_w = (sel.width * 0.45).clamp(150.0, STITCH_PREVIEW_MAX_W_DIP);
    let right_x = sel.right() + gap;
    let right_avail = (vw - margin - right_x).max(0.0);
    let left_avail = (sel.x - gap - margin).max(0.0);

    enum Side {
        Right,
        Left,
        FallbackRight,
    }
    let (side, max_w) = if right_avail >= STITCH_PREVIEW_MIN_W_DIP {
        (Side::Right, ideal_w.min(right_avail))
    } else if left_avail >= STITCH_PREVIEW_MIN_W_DIP {
        (Side::Left, ideal_w.min(left_avail))
    } else {
        (Side::FallbackRight, ideal_w.min((vw - margin * 2.0).max(80.0)))
    };

    let src_w = output_w.max(1) as f32;
    let src_h = output_h.max(1) as f32;
    let max_h = (vh - margin * 2.0).max(80.0);
    let raw_h = max_w * (src_h / src_w);
    let (width, height) = if raw_h > max_h {
        ((max_h * (src_w / src_h)).clamp(56.0, max_w), max_h)
    } else {
        (max_w, raw_h.max(48.0))
    };

    let x = match side {
        Side::Right => right_x,
        Side::Left => (sel.x - gap - width).max(margin),
        Side::FallbackRight => (vw - margin - width).max(margin),
    };
    let y = sel.y.clamp(margin, (vh - margin - height).max(margin));

    ShotRectDip::new(x, y, width, height)
}

fn build_stitch_dim_masks(
    state: &ShotStitchState,
    sel: ShotRectDip,
    vw: f32,
    vh: f32,
) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let mut layer = el()
        .key("shot-stitch-dim-layer")
        .absolute(0.0, 0.0)
        .size(vw, vh)
        .a11y_hidden();

    let left = sel.x.clamp(0.0, vw);
    let top = sel.y.clamp(0.0, vh);
    let right = sel.right().clamp(left, vw);
    let bottom = sel.bottom().clamp(top, vh);
    let mid_h = (bottom - top).max(0.0);

    if top > 0.0 {
        layer = layer.child(
            el().key("shot-stitch-dim-top")
                .absolute(0.0, 0.0)
                .size(vw, top)
                .fill(pal.backdrop_dim),
        );
    }
    if bottom < vh {
        layer = layer.child(
            el().key("shot-stitch-dim-bottom")
                .absolute(0.0, bottom)
                .size(vw, (vh - bottom).max(0.0))
                .fill(pal.backdrop_dim),
        );
    }
    if left > 0.0 && mid_h > 0.0 {
        layer = layer.child(
            el().key("shot-stitch-dim-left")
                .absolute(0.0, top)
                .size(left, mid_h)
                .fill(pal.backdrop_dim),
        );
    }
    if right < vw && mid_h > 0.0 {
        layer = layer.child(
            el().key("shot-stitch-dim-right")
                .absolute(right, top)
                .size((vw - right).max(0.0), mid_h)
                .fill(pal.backdrop_dim),
        );
    }
    layer
}

fn build_pure_preview_image(
    state: &ShotStitchState,
    rect: ShotRectDip,
    absolute: bool,
) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let mut frame = el()
        .key("shot-stitch-preview")
        .size(rect.width, rect.height)
        .radius(STITCH_PANEL_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(STITCH_PANEL_RADIUS_DIP)
        .border(1.0, pal.selection_border)
        .shadow(6.0, 18.0, Color::BLACK.alpha(0.36))
        .motion(Spring::NONE)
        .inert()
        .a11y_hidden();

    if state.thumbnail.is_none() {
        frame = frame.fill(pal.card_thumb_fallback);
    }

    if absolute {
        frame = frame.absolute(rect.x, rect.y);
    }

    if let Some(px) = &state.thumbnail {
        frame = frame.child(
            el().key("shot-stitch-thumb-pixels")
                .absolute(0.0, 0.0)
                .size(rect.width, rect.height)
                .pixels_fit(px, SurfaceFit::Fill)
                .a11y_hidden(),
        );
    }

    frame
}

/// Renders the full-viewport vertical scroll-stitch overlay preserving the exact outer dim mask
/// and selection frame while showing a pure auto-growing preview image beside the selection.
///
/// When `state.selection_dip` is `None` (standalone preview specimen), renders only the pure
/// auto-proportioned preview image without any chrome container or text.
pub fn shot_stitch_view(state: &ShotStitchState) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    if let Some(sel) = state.selection_dip.filter(|r| r.is_valid()) {
        let vw = state.viewport_w_dip.max(1.0);
        let vh = state.viewport_h_dip.max(1.0);
        let preview_rect = compute_stitch_preview_rect(
            sel,
            vw,
            vh,
            state.output_width.max(1),
            state.output_height.max(1),
        );
        let outset = STITCH_BORDER_STROKE_DIP;

        return el()
            .key("shot-stitch-panel")
            .size(vw, vh)
            .motion(Spring::NONE)
            .inert()
            .child(build_stitch_dim_masks(state, sel, vw, vh))
            .child(
                el().key("shot-stitch-selection-border")
                    .absolute((sel.x - outset).max(0.0), (sel.y - outset).max(0.0))
                    .size(sel.width + outset * 2.0, sel.height + outset * 2.0)
                    .border(STITCH_BORDER_STROKE_DIP, pal.selection_border)
                    .outline(1.0, 0.0, pal.selection_outer_shadow)
                    .a11y_hidden(),
            )
            .child(build_pure_preview_image(state, preview_rect, true));
    }

    let w = STITCH_PANEL_W_DIP;
    let src_w = state.output_width.max(1) as f32;
    let src_h = state.output_height.max(1) as f32;
    let h = (w * (src_h / src_w)).clamp(96.0, 420.0);
    el().key("shot-stitch-panel")
        .size(w, h)
        .motion(Spring::NONE)
        .inert()
        .child(build_pure_preview_image(
            state,
            ShotRectDip::new(0.0, 0.0, w, h),
            false,
        ))
}

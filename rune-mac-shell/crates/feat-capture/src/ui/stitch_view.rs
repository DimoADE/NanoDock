//! Full-viewport click-through vertical scroll-stitching overlay with outer dim mask,
//! pixel-exact selection border, and pure auto-growing side preview image.

use macos_kit::icons::MacIcon;
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass};
use macos_kit::tokens::glass::GlassTier;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use rune::{Color, El, Icon, Spring, SurfaceFit, Tx, col, el, icon, row, text};

use shell_ui::colors::{shot_palette, shot_toolbar_icon_colors};

use super::copy::shot_copy;
use super::state::{
    SHOT_VIEWPORT_MARGIN_DIP, ShotRectDip, ShotStitchState, build_shot_theme,
};
use super::subwindow_state::ShotStitchToolbarState;

/// Preferred logical width of the pure side-by-side scroll-stitch preview strip (DIPs).
pub const STITCH_PANEL_W_DIP: f32 = 240.0;
/// Logical corner radius of the pure side-by-side scroll-stitch preview image (DIPs).
pub const STITCH_PANEL_RADIUS_DIP: f32 = 6.0;
/// Logical width of the standalone non-activating 4-icon scroll-stitch toolbar window (DIPs).
pub const STITCH_TOOLBAR_WIN_W_DIP: f32 = 228.0;
/// Logical height of the standalone non-activating 4-icon scroll-stitch toolbar window (DIPs).
pub const STITCH_TOOLBAR_WIN_H_DIP: f32 = 82.0;
/// Logical width of the compact 4-icon scroll-stitch capsule inside the toolbar window (DIPs).
pub const STITCH_TOOLBAR_BAR_W_DIP: f32 = 172.0;
/// Logical height of the compact 4-icon scroll-stitch capsule inside the toolbar window (DIPs).
pub const STITCH_TOOLBAR_BAR_H_DIP: f32 = 46.0;

const STITCH_PREVIEW_GAP_DIP: f32 = 12.0;
const STITCH_PREVIEW_MIN_W_DIP: f32 = 120.0;
const STITCH_PREVIEW_MAX_W_DIP: f32 = 260.0;
const STITCH_BORDER_STROKE_DIP: f32 = 1.5;
const STITCH_TOOLBAR_GAP_DIP: f32 = 10.0;
const STITCH_TOOLBAR_BTN_SIZE_DIP: f32 = 34.0;
const STITCH_TOOLBAR_ICON_SIZE_DIP: f32 = 19.0;
const STITCH_TOOLBAR_OUTER_PAD_DIP: f32 = 4.0;
const STITCH_TOOLTIP_H_DIP: f32 = 24.0;
const STITCH_TOOLTIP_GAP_DIP: f32 = 6.0;

/// Computed monitor-local DIP placement for the standalone 4-icon scroll-stitch toolbar window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StitchToolbarPlacement {
    pub x_dip: f32,
    pub y_dip: f32,
    /// `true` when the capsule sits at the top of the toolbar window (placed below selection),
    /// `false` when the capsule sits at the bottom (placed above selection or at screen bottom).
    pub tooltip_below: bool,
}

/// Computes monitor-local DIP placement for the floating 4-icon scroll-stitch toolbar window:
/// - Prefers centered below `sel` (`sel.bottom() + gap`);
/// - Flips above `sel` (`sel.y - gap - bar_h`) when bottom space is insufficient;
/// - Falls back to a safe margin near the bottom edge of the monitor;
/// - Nudges horizontally away from `preview_rect` when the capsule would overlap the side preview.
#[must_use]
pub fn compute_stitch_toolbar_placement(
    sel: ShotRectDip,
    preview_rect: ShotRectDip,
    viewport_w: f32,
    viewport_h: f32,
) -> StitchToolbarPlacement {
    let vw = viewport_w.max(STITCH_TOOLBAR_WIN_W_DIP + SHOT_VIEWPORT_MARGIN_DIP * 2.0);
    let vh = viewport_h.max(STITCH_TOOLBAR_WIN_H_DIP + SHOT_VIEWPORT_MARGIN_DIP * 2.0);
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let gap = STITCH_TOOLBAR_GAP_DIP;
    let bar_h = STITCH_TOOLBAR_BAR_H_DIP;
    let bar_w = STITCH_TOOLBAR_BAR_W_DIP;
    let win_w = STITCH_TOOLBAR_WIN_W_DIP;
    let win_h = STITCH_TOOLBAR_WIN_H_DIP;
    let bar_x_off = (win_w - bar_w) * 0.5;
    let top_slack = win_h - bar_h - STITCH_TOOLBAR_OUTER_PAD_DIP;

    let (y_dip, bar_y, tooltip_below) = if sel.bottom() + gap + bar_h <= vh - margin {
        let by = sel.bottom() + gap;
        let wy = (by - STITCH_TOOLBAR_OUTER_PAD_DIP)
            .clamp(0.0, (vh - win_h).max(0.0));
        (wy, by, true)
    } else if sel.y - gap - bar_h >= margin {
        let by = sel.y - gap - bar_h;
        let wy = (by - top_slack).clamp(0.0, (vh - win_h).max(0.0));
        (wy, by, false)
    } else {
        let by = (vh - margin - bar_h).max(margin);
        let wy = (by - top_slack).clamp(0.0, (vh - win_h).max(0.0));
        (wy, by, false)
    };

    let min_x = margin - bar_x_off;
    let max_x = (vw - margin - bar_w - bar_x_off).max(min_x);
    let mut x_dip = (sel.x + sel.width * 0.5 - win_w * 0.5).clamp(min_x, max_x);

    // Avoid overlapping the side preview strip if both occupy the same vertical band.
    let cap_left = x_dip + bar_x_off;
    let cap_right = cap_left + bar_w;
    let v_overlap = bar_y < preview_rect.bottom() + 4.0 && bar_y + bar_h > preview_rect.y - 4.0;
    let h_overlap = cap_left < preview_rect.right() + 6.0 && cap_right > preview_rect.x - 6.0;
    if preview_rect.is_valid() && v_overlap && h_overlap {
        let shift_left = preview_rect.x - 8.0 - bar_w - bar_x_off;
        let shift_right = preview_rect.right() + 8.0 - bar_x_off;
        if shift_left >= min_x {
            x_dip = shift_left.clamp(min_x, max_x);
        } else if shift_right <= max_x {
            x_dip = shift_right.clamp(min_x, max_x);
        }
    }

    StitchToolbarPlacement {
        x_dip: x_dip.clamp(0.0, (vw - win_w).max(0.0)),
        y_dip,
        tooltip_below,
    }
}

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

#[allow(clippy::too_many_arguments)]
fn build_stitch_icon_button(
    idx: usize,
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    icon_color: Color,
    idle_bg: Color,
    pal: shell_ui::colors::ShotPalette,
    on_press: impl Fn(&mut ShotStitchToolbarState) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(STITCH_TOOLBAR_BTN_SIZE_DIP, STITCH_TOOLBAR_BTN_SIZE_DIP)
        .center()
        .radius(10.0)
        .continuous_corners()
        .fill(idle_bg)
        .hover(pal.toolbar_hover_bg)
        .hit()
        .token_motion(Spring::NONE)
        .on_hover_change(
            move |st: &mut ShotStitchToolbarState, inside: bool, _tx: &mut Tx| {
                if inside {
                    st.hovered_button = Some(idx);
                } else if st.hovered_button == Some(idx) {
                    st.hovered_button = None;
                }
            },
        )
        .on_press(move |st: &mut ShotStitchToolbarState| {
            on_press(st);
        })
        .child(
            icon(glyph, STITCH_TOOLBAR_ICON_SIZE_DIP)
                .color(icon_color)
                .a11y_hidden(),
        )
}

fn build_stitch_toolbar_tooltip(
    label: Option<&'static str>,
    ic: &shell_ui::colors::ShotToolbarIconColors,
) -> El {
    let Some(text_label) = label else {
        return el().h(STITCH_TOOLTIP_H_DIP).inert().a11y_hidden();
    };
    row()
        .key("shot-stitch-toolbar-tooltip")
        .h(STITCH_TOOLTIP_H_DIP)
        .px(10.0)
        .center()
        .radius(8.0)
        .continuous_corners()
        .fill(ic.tooltip_bg)
        .border(1.0, ic.tooltip_border)
        .motion(Spring::NONE)
        .inert()
        .a11y_hidden()
        .child(
            text(text_label)
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(ic.tooltip_fg),
        )
}

/// Renders the standalone compact Liquid Glass scroll-stitch toolbar containing strictly 4
/// icon-only action buttons (Exit, Save As, Pin to Screen, Save to Clipboard) with hover tooltip.
pub fn shot_stitch_toolbar_view(state: &ShotStitchToolbarState) -> El {
    let theme = build_shot_theme(state.theme_dark, state.reduce_transparency, state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let ic = shot_toolbar_icon_colors(state.theme_dark, state.reduce_transparency);
    let copy = shot_copy(state.locale);
    let labels = [
        copy.stitch_action_exit,
        copy.stitch_action_save_as,
        copy.stitch_action_pin,
        copy.stitch_action_copy,
    ];

    let capsule = row()
        .key("shot-stitch-toolbar-capsule")
        .w(STITCH_TOOLBAR_BAR_W_DIP)
        .h(STITCH_TOOLBAR_BAR_H_DIP)
        .px(8.0)
        .gap(6.0)
        .center()
        .radius(STITCH_TOOLBAR_BAR_H_DIP * 0.5)
        .continuous_corners()
        .motion(Spring::NONE)
        .child(build_stitch_icon_button(
            0, "shot-stitch-btn-exit", &MacIcon::XMARK, labels[0], ic.cancel,
            Color::TRANSPARENT, pal, |st| { if let Some(cb) = &st.callbacks.on_cancel { cb(); } },
        ))
        .child(build_stitch_icon_button(
            1, "shot-stitch-btn-save-as", &MacIcon::FLOPPY_SAVE, labels[1], ic.save,
            Color::TRANSPARENT, pal, |st| { if let Some(cb) = &st.callbacks.on_save { cb(); } },
        ))
        .child(build_stitch_icon_button(
            2, "shot-stitch-btn-pin", &MacIcon::PIN, labels[2], ic.pin,
            Color::TRANSPARENT, pal, |st| { if let Some(cb) = &st.callbacks.on_pin { cb(); } },
        ))
        .child(build_stitch_icon_button(
            3, "shot-stitch-btn-copy", &MacIcon::CHECKMARK, labels[3], ic.confirm,
            ic.confirm_bg, pal, |st| { if let Some(cb) = &st.callbacks.on_copy { cb(); } },
        ));

    let glass = apply_elevation_shadow_level(
        apply_liquid_glass(capsule, GlassTier::Popover, &theme),
        &theme,
        ShadowElevation::MenuPopover,
    );
    let tip_slot = build_stitch_toolbar_tooltip(
        state.hovered_button.and_then(|i| labels.get(i).copied()),
        &ic,
    );

    let root = col()
        .key("shot-stitch-toolbar-root")
        .size(STITCH_TOOLBAR_WIN_W_DIP, STITCH_TOOLBAR_WIN_H_DIP)
        .pt(STITCH_TOOLBAR_OUTER_PAD_DIP)
        .gap(STITCH_TOOLTIP_GAP_DIP)
        .motion(Spring::NONE);
    let glass_row = row().w_full().center().child(glass);
    let tip_row = row().w_full().center().child(tip_slot);
    if state.tooltip_below {
        root.child(glass_row).child(tip_row)
    } else {
        root.child(tip_row).child(glass_row)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rune::{Env, Runtime};

    use nano_i18n::UiLocale;

    use super::*;
    use crate::ui::ShotStitchCallbacks;

    #[test]
    fn stitch_toolbar_placement_prefers_below_then_above_then_bottom_and_avoids_preview() {
        let sel = ShotRectDip::new(300.0, 180.0, 520.0, 340.0);
        let prev = compute_stitch_preview_rect(sel, 1920.0, 1080.0, 520, 900);
        let below = compute_stitch_toolbar_placement(sel, prev, 1920.0, 1080.0);
        assert!(below.tooltip_below);
        assert!(below.y_dip + STITCH_TOOLBAR_OUTER_PAD_DIP >= sel.bottom());

        // Selection close to bottom flips toolbar above selection.
        let low_sel = ShotRectDip::new(300.0, 620.0, 520.0, 420.0);
        let low_prev = compute_stitch_preview_rect(low_sel, 1920.0, 1080.0, 520, 900);
        let above = compute_stitch_toolbar_placement(low_sel, low_prev, 1920.0, 1080.0);
        assert!(!above.tooltip_below);
        assert!(above.y_dip + STITCH_TOOLBAR_WIN_H_DIP <= low_sel.y + 4.0);

        // Fullscreen selection falls back safely near screen bottom.
        let full = ShotRectDip::new(0.0, 0.0, 1920.0, 1080.0);
        let fallback = compute_stitch_toolbar_placement(full, ShotRectDip::default(), 1920.0, 1080.0);
        assert!(!fallback.tooltip_below);
        assert!(fallback.y_dip >= 0.0 && fallback.y_dip + STITCH_TOOLBAR_WIN_H_DIP <= 1080.0);
    }

    #[test]
    fn stitch_toolbar_renders_four_icon_only_buttons_across_themes_and_dispatches_callbacks() {
        for (dark, rt_flag) in [(false, false), (true, false), (true, true)] {
            let exit_c = Arc::new(AtomicUsize::new(0));
            let save_c = Arc::new(AtomicUsize::new(0));
            let pin_c = Arc::new(AtomicUsize::new(0));
            let copy_c = Arc::new(AtomicUsize::new(0));
            let (e1, s1, p1, c1) = (
                Arc::clone(&exit_c),
                Arc::clone(&save_c),
                Arc::clone(&pin_c),
                Arc::clone(&copy_c),
            );
            let st = ShotStitchToolbarState {
                theme_dark: dark,
                reduce_transparency: rt_flag,
                locale: UiLocale::ZhCn,
                callbacks: ShotStitchCallbacks {
                    on_cancel: Some(Arc::new(move || { e1.fetch_add(1, Ordering::SeqCst); })),
                    on_save: Some(Arc::new(move || { s1.fetch_add(1, Ordering::SeqCst); })),
                    on_pin: Some(Arc::new(move || { p1.fetch_add(1, Ordering::SeqCst); })),
                    on_copy: Some(Arc::new(move || { c1.fetch_add(1, Ordering::SeqCst); })),
                    ..ShotStitchCallbacks::default()
                },
                ..ShotStitchToolbarState::default()
            };
            let mut rt = Runtime::new(
                st,
                |s, _| shot_stitch_toolbar_view(s),
                (STITCH_TOOLBAR_WIN_W_DIP, STITCH_TOOLBAR_WIN_H_DIP),
                Env::new(dark, 1.5),
            );
            rt.frame(0.0);

            let btn_keys = [
                "shot-stitch-btn-exit",
                "shot-stitch-btn-save-as",
                "shot-stitch-btn-pin",
                "shot-stitch-btn-copy",
            ];
            // No tooltip visible when idle -> zero text labels inside the 4 icon-only buttons.
            assert!(
                !rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("shot-stitch-toolbar-tooltip"))
            );
            for key in btn_keys {
                let b = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("missing button {key}"));
                let cx = b.rect[0] + b.rect[2] * 0.5;
                let cy = b.rect[1] + b.rect[3] * 0.5;
                rt.pointer_move(cx, cy);
                rt.frame(0.016);
                rt.pointer_down(cx, cy);
                rt.frame(0.016);
                rt.pointer_up(cx, cy);
                rt.frame(0.016);
            }
            assert_eq!(exit_c.load(Ordering::SeqCst), 1);
            assert_eq!(save_c.load(Ordering::SeqCst), 1);
            assert_eq!(pin_c.load(Ordering::SeqCst), 1);
            assert_eq!(copy_c.load(Ordering::SeqCst), 1);
        }
    }
}

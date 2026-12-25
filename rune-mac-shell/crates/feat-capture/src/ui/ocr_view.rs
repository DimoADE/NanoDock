//! Live Text / OCR overlay: selection line highlights, on-demand translation overlay, and
//! floating Liquid Glass OCR & translation comparison panel.

use macos_kit::controls::{BadgeStyle, ButtonRole, MacBadge, MacButton, MacIconButton};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass};
use macos_kit::tokens::glass::GlassTier;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{El, Spring, col, el, icon, row, spacer, text, text_input};

use shell_ui::colors::shot_palette;

use super::copy::shot_copy;
use super::state::{
    SHOT_VIEWPORT_MARGIN_DIP, ShotOverlayState, ShotPhase, ShotRectDip, build_shot_theme,
};

const OCR_PANEL_W_DIP: f32 = 324.0;
const OCR_PANEL_H_DIP: f32 = 268.0;
const OCR_PANEL_GAP_DIP: f32 = 12.0;

fn compute_ocr_panel_pos(
    selection: ShotRectDip,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let margin = SHOT_VIEWPORT_MARGIN_DIP;
    let vw = viewport_w.max(OCR_PANEL_W_DIP + margin * 2.0);
    let vh = viewport_h.max(OCR_PANEL_H_DIP + margin * 2.0);

    let right_x = selection.right() + OCR_PANEL_GAP_DIP;
    let left_x = selection.x - OCR_PANEL_GAP_DIP - OCR_PANEL_W_DIP;
    let (x, y) = if right_x + OCR_PANEL_W_DIP <= vw - margin {
        (right_x, selection.y)
    } else if left_x >= margin {
        (left_x, selection.y)
    } else {
        let below_y = selection.bottom() + OCR_PANEL_GAP_DIP;
        let clamped_y = if below_y + OCR_PANEL_H_DIP <= vh - margin {
            below_y
        } else {
            (selection.y - OCR_PANEL_GAP_DIP - OCR_PANEL_H_DIP).max(margin)
        };
        (selection.x, clamped_y)
    };

    let max_x = (vw - margin - OCR_PANEL_W_DIP).max(margin);
    let max_y = (vh - margin - OCR_PANEL_H_DIP).max(margin);
    (x.clamp(margin, max_x), y.clamp(margin, max_y))
}

fn build_line_highlights(state: &ShotOverlayState, selection: ShotRectDip) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let mut layer = el()
        .key("shot-ocr-lines-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .a11y_hidden();

    for (idx, line) in state.ocr.lines.iter().enumerate() {
        if line.width_dip <= 0.5 || line.height_dip <= 0.5 {
            continue;
        }
        let show_overlay_tr = state.ocr.overlay_translation_mode
            && line
                .translated_text
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty());
        let mut box_el = el()
            .key(format!("shot-ocr-line-{idx}"))
            .absolute(selection.x + line.x_dip, selection.y + line.y_dip)
            .size(line.width_dip, line.height_dip)
            .radius(4.0)
            .fill(if show_overlay_tr {
                pal.panel_bg
            } else {
                pal.ocr_line_fill
            })
            .border(
                1.0,
                if show_overlay_tr {
                    pal.translate_border
                } else {
                    pal.ocr_line_border
                },
            )
            .a11y_hidden();
        if show_overlay_tr
            && let Some(tr) = &line.translated_text
        {
            box_el = box_el.px(4.0).center_y().child(
                text(tr.clone())
                    .font(MacTypography::single_line(MacTextRole::Caption2, false))
                    .color(pal.text_primary)
                    .truncate(),
            );
        }
        layer = layer.child(box_el);
    }
    layer
}

fn build_ocr_header(state: &ShotOverlayState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);

    let mut header = row()
        .key("shot-ocr-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            icon(&MacIcon::OCR_TEXT_VIEWFINDER, 14.0)
                .color(pal.accent)
                .a11y_hidden(),
        )
        .child(
            text(copy.ocr_title)
                .font(MacTypography::single_line(MacTextRole::Headline, false))
                .color(pal.text_primary),
        );

    if !state.ocr.provider_label.is_empty() {
        header = header.child(
            MacBadge::new(state.ocr.provider_label.clone())
                .key("shot-ocr-provider-badge")
                .badge_style(BadgeStyle::Accent)
                .size(ControlSize::Mini)
                .build(theme),
        );
    }
    if !state.ocr.language_tag.is_empty() {
        header = header.child(
            MacBadge::new(state.ocr.language_tag.clone())
                .key("shot-ocr-lang-badge")
                .badge_style(BadgeStyle::Subtle)
                .size(ControlSize::Mini)
                .build(theme),
        );
    }

    let close_btn = MacIconButton::new(&MacIcon::XMARK)
        .key("shot-ocr-close")
        .role(ButtonRole::Borderless)
        .size(ControlSize::Small)
        .circular(true)
        .label(copy.action_close)
        .on_press(|st: &mut ShotOverlayState| {
            st.phase = ShotPhase::Annotating;
        })
        .build(theme);

    header.child(spacer()).child(close_btn)
}

fn build_missing_pack_notice(state: &ShotOverlayState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let open_btn = MacButton::new(copy.ocr_open_lang_settings)
        .key("shot-ocr-open-lang-settings")
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .fill_width(true)
        .on_press(|st: &mut ShotOverlayState| {
            if let Some(cb) = &st.callbacks.on_open_language_settings {
                cb();
            }
        })
        .build(theme);

    col()
        .key("shot-ocr-missing-pack")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .radius(10.0)
        .continuous_corners()
        .fill(pal.warning_bg)
        .border(1.0, pal.warning_border)
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(
                    icon(&MacIcon::EXCLAMATION_TRIANGLE, 14.0)
                        .color(pal.warning_fg)
                        .a11y_hidden(),
                )
                .child(
                    text(copy.ocr_missing_pack_title)
                        .font(MacTypography::style(MacTextRole::Subheadline, true))
                        .color(pal.warning_fg),
                ),
        )
        .child(
            text(copy.ocr_missing_pack_body)
                .font(MacTypography::style(MacTextRole::Caption1, false))
                .color(pal.text_secondary)
                .wrap(),
        )
        .child(open_btn)
}

fn build_translation_box(state: &ShotOverlayState) -> Option<El> {
    if !state.ocr.show_translation && !state.ocr.translating {
        return None;
    }
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);

    let body = if state.ocr.translating {
        text(copy.ocr_translating)
            .font(MacTypography::style(MacTextRole::Caption1, false))
            .color(pal.text_secondary)
    } else if let Some(err) = &state.ocr.translation_error {
        text(err.clone())
            .font(MacTypography::style(MacTextRole::Caption1, false))
            .color(pal.warning_fg)
            .wrap()
    } else {
        text(state.ocr.translated_text.clone())
            .font(MacTypography::style(MacTextRole::Callout, false))
            .color(pal.text_primary)
            .wrap()
    };

    Some(
        col()
            .key("shot-ocr-translation-box")
            .w_full()
            .padding(8.0)
            .gap(4.0)
            .radius(8.0)
            .continuous_corners()
            .fill(pal.translate_bg)
            .border(1.0, pal.translate_border)
            .child(
                row()
                    .gap(5.0)
                    .center_y()
                    .child(
                        icon(&MacIcon::TRANSLATE, 12.0)
                            .color(pal.accent)
                            .a11y_hidden(),
                    )
                    .child(
                        text(copy.ocr_translated_title)
                            .font(MacTypography::single_line(MacTextRole::Caption2, true))
                            .color(pal.accent),
                    ),
            )
            .child(body),
    )
}

fn build_ocr_body(state: &ShotOverlayState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);

    if state.ocr.missing_language_pack {
        return build_missing_pack_notice(state, theme);
    }
    if state.ocr.loading {
        return el()
            .key("shot-ocr-loading")
            .w_full()
            .h(120.0)
            .center()
            .radius(8.0)
            .fill(pal.text_edit_bg)
            .border(1.0, pal.panel_border)
            .child(
                text(copy.ocr_loading)
                    .font(MacTypography::style(MacTextRole::Subheadline, false))
                    .color(pal.text_secondary),
            );
    }
    if let Some(err) = &state.ocr.error_message {
        return el()
            .key("shot-ocr-error")
            .w_full()
            .padding(10.0)
            .radius(8.0)
            .fill(pal.warning_bg)
            .border(1.0, pal.warning_border)
            .child(
                text(err.clone())
                    .font(MacTypography::style(MacTextRole::Caption1, false))
                    .color(pal.warning_fg)
                    .wrap(),
            );
    }

    let editor_h = if state.ocr.show_translation || state.ocr.translating {
        86.0
    } else {
        130.0
    };
    let editor = text_input(
        &state.ocr.text_edit,
        MacTypography::style(MacTextRole::Callout, false),
    )
    .key("shot-ocr-text-edit")
    .label(copy.ocr_title)
    .w_full()
    .h(editor_h)
    .color(pal.text_primary)
    .caret(pal.accent, pal.accent.alpha(0.32))
    .placeholder(copy.ocr_empty, pal.text_muted)
    .on_edit(|st: &mut ShotOverlayState| &mut st.ocr.text_edit);

    let mut body = col().w_full().gap(8.0).child(
        el().key("shot-ocr-editor-box")
            .w_full()
            .padding(8.0)
            .radius(8.0)
            .continuous_corners()
            .fill(pal.text_edit_bg)
            .border(1.0, pal.text_edit_border)
            .child(editor),
    );
    if let Some(tr_box) = build_translation_box(state) {
        body = body.child(tr_box);
    }
    body
}

fn build_ocr_footer(state: &ShotOverlayState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let has_text = !state.ocr.text_edit.text.is_empty() || !state.ocr.full_text.is_empty();
    let has_translation = !state.ocr.translated_text.trim().is_empty();

    let translate_label = if state.ocr.show_translation {
        copy.ocr_translate_hide
    } else {
        copy.ocr_translate_show
    };
    let translate_btn = MacButton::new(translate_label)
        .key("shot-ocr-translate-btn")
        .role(if state.ocr.show_translation {
            ButtonRole::Tinted
        } else {
            ButtonRole::Default
        })
        .icon(&MacIcon::TRANSLATE)
        .size(ControlSize::Small)
        .disabled(!has_text || state.ocr.loading || state.ocr.translating)
        .on_press(|st: &mut ShotOverlayState| {
            if st.ocr.show_translation {
                st.ocr.show_translation = false;
                st.ocr.overlay_translation_mode = false;
            } else {
                st.ocr.show_translation = true;
                if st.ocr.translated_text.is_empty() {
                    st.ocr.translating = true;
                    if let Some(cb) = &st.callbacks.on_request_translate {
                        cb();
                    }
                }
            }
        })
        .build(theme);

    let overlay_btn = MacButton::new(copy.ocr_translate_overlay)
        .key("shot-ocr-translate-overlay-btn")
        .role(if state.ocr.overlay_translation_mode {
            ButtonRole::Tinted
        } else {
            ButtonRole::Default
        })
        .size(ControlSize::Small)
        .disabled(!has_text || state.ocr.loading)
        .on_press(|st: &mut ShotOverlayState| {
            st.ocr.overlay_translation_mode = !st.ocr.overlay_translation_mode;
            if st.ocr.overlay_translation_mode && st.ocr.translated_text.is_empty() {
                st.ocr.show_translation = true;
                st.ocr.translating = true;
                if let Some(cb) = &st.callbacks.on_request_translate {
                    cb();
                }
            }
        })
        .build(theme);

    let copy_btn = MacButton::new(copy.ocr_copy_all)
        .key("shot-ocr-copy-all")
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .disabled(!has_text || state.ocr.loading)
        .on_press(|st: &mut ShotOverlayState| {
            let text_out = if st.ocr.text_edit.text.is_empty() {
                st.ocr.full_text.clone()
            } else {
                st.ocr.text_edit.text.clone()
            };
            if let Some(cb) = &st.callbacks.on_copy_ocr_text {
                cb(&text_out);
            }
        })
        .build(theme);

    let mut footer = row()
        .key("shot-ocr-footer")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(translate_btn)
        .child(overlay_btn)
        .child(spacer());

    if has_translation && state.ocr.show_translation {
        let copy_tr_btn = MacButton::new(copy.ocr_copy_translation)
            .key("shot-ocr-copy-translation")
            .role(ButtonRole::Default)
            .size(ControlSize::Small)
            .on_press(|st: &mut ShotOverlayState| {
                let tr = st.ocr.translated_text.clone();
                if let Some(cb) = &st.callbacks.on_copy_translated_text {
                    cb(&tr);
                }
            })
            .build(theme);
        footer = footer.child(copy_tr_btn);
    }

    footer.child(copy_btn)
}

/// Builds the OCR text-line highlight overlay and floating Liquid Glass result & translation
/// panel when `state.phase == ShotPhase::OcrOverlay`.
pub fn build_ocr_overlay(state: &ShotOverlayState) -> Option<El> {
    if state.phase != ShotPhase::OcrOverlay {
        return None;
    }
    let selection = state.selection.unwrap_or_else(|| {
        ShotRectDip::new(
            state.viewport_w_dip * 0.2,
            state.viewport_h_dip * 0.2,
            (state.viewport_w_dip * 0.5).max(120.0),
            (state.viewport_h_dip * 0.4).max(120.0),
        )
    });
    let theme = build_shot_theme(state.theme_dark, state.reduce_transparency, state.locale);
    let (panel_x, panel_y) =
        compute_ocr_panel_pos(selection, state.viewport_w_dip, state.viewport_h_dip);

    let inner = col()
        .key("shot-ocr-panel")
        .w(OCR_PANEL_W_DIP)
        .padding(12.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .motion(Spring::NONE)
        .child(build_ocr_header(state, &theme))
        .child(build_ocr_body(state, &theme))
        .child(build_ocr_footer(state, &theme));

    let glass_panel = apply_elevation_shadow_level(
        apply_liquid_glass(inner, GlassTier::Popover, &theme),
        &theme,
        ShadowElevation::MenuPopover,
    );

    Some(
        el().key("shot-ocr-overlay-root")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(build_line_highlights(state, selection))
            .child(
                el().key("shot-ocr-panel-anchor")
                    .absolute(panel_x, panel_y)
                    .child(glass_panel),
            ),
    )
}

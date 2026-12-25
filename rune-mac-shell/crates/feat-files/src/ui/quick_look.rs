//! Containerless Space-key Quick Look preview overlay with a floating bottom info pill.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::GlassTier;
use rune::{Color, El, ScrollSpec, SurfaceFit, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{FilesAction, FilesViewAction, FilesQuickLookState, QuickLookPreviewKind};
use super::state::NanoFilesState;

const QL_PILL_HEIGHT_DIP: f32 = 40.0;
const QL_PILL_RADIUS_DIP: f32 = 20.0;
const QL_STAGE_PILL_GAP_DIP: f32 = 16.0;
const QL_MEDIA_RADIUS_DIP: f32 = 12.0;

/// Builds the minimal containerless Quick Look preview overlay when `state.quick_look.visible`.
///
/// Clicking anywhere outside the preview content or bottom info pill dismisses the overlay.
pub fn build_quick_look_overlay(
    state: &NanoFilesState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    if !state.quick_look.visible {
        return None;
    }
    let s = files_strings(state.locale);
    let ql = &state.quick_look;

    let stage = build_preview_stage(&ql.preview_kind, win_w, win_h, s, theme, colors)
        .hit()
        .on_press(|_: &mut NanoFilesState| {});
    let pill = build_floating_info_pill(ql, win_w, s, theme, colors)
        .hit()
        .on_press(|_: &mut NanoFilesState| {});

    Some(
        col()
            .key("nanofiles-quick-look-scrim")
            .w_full()
            .h_full()
            .fill(colors.modal_scrim)
            .center()
            .gap(QL_STAGE_PILL_GAP_DIP)
            .on_background_press(|st: &mut NanoFilesState| {
                st.quick_look.visible = false;
                st.dispatch(FilesAction::View(FilesViewAction::CloseQuickLook));
            })
            .child(stage)
            .child(pill),
    )
}

/// Formats the concise right-aligned metadata string for the bottom floating pill.
pub(super) fn format_quick_look_meta(ql: &FilesQuickLookState) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    if !ql.kind_label.trim().is_empty() {
        parts.push(ql.kind_label.trim().to_owned());
    }
    if let QuickLookPreviewKind::Image(_, w, h) = &ql.preview_kind
        && *w > 0
        && *h > 0
    {
        parts.push(format!("{w} × {h}"));
    }
    if !ql.size_label.trim().is_empty() {
        parts.push(ql.size_label.trim().to_owned());
    }
    if !ql.modified_label.trim().is_empty() {
        parts.push(ql.modified_label.trim().to_owned());
    }
    parts.join(" · ")
}

fn build_floating_info_pill(
    ql: &FilesQuickLookState,
    win_w: f32,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let display_name = if ql.title.is_empty() {
        s.ql_title
    } else {
        ql.title.as_str()
    };
    let meta = format_quick_look_meta(ql);
    let max_avail = (win_w - 32.0).max(260.0);
    let pill_w = (win_w * 0.62).clamp(520.0, 720.0).min(max_avail);

    let mut pill = row()
        .key("nanofiles-ql-pill")
        .w(pill_w)
        .h(QL_PILL_HEIGHT_DIP)
        .px(18.0)
        .gap(16.0)
        .radius(QL_PILL_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(QL_PILL_RADIUS_DIP)
        .border(1.0, colors.quick_look_border)
        .center_y()
        .child(
            text(display_name)
                .font(TextStyle::new(13.5, 600.0))
                .color(palette.label_primary)
                .truncate()
                .shrink(),
        )
        .child(spacer());

    if !meta.is_empty() {
        pill = pill.child(
            text(meta)
                .font(TextStyle::new(12.0, 480.0))
                .color(palette.label_secondary)
                .truncate()
                .shrink(),
        );
    }

    let styled = if theme.reduce_transparency {
        pill.fill(colors.quick_look_pill_bg)
    } else {
        apply_liquid_glass_with_spec(
            pill,
            theme,
            GlassTier::MediumLarge,
            QL_PILL_RADIUS_DIP,
            None,
            1.0,
        )
    };
    apply_elevation_shadow_level(styled, theme, ShadowElevation::Popover)
}

fn build_preview_stage(
    kind: &QuickLookPreviewKind,
    win_w: f32,
    win_h: f32,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    match kind {
        QuickLookPreviewKind::Image(pixels, width, height) => {
            build_image_stage(pixels.as_ref(), *width, *height, win_w, win_h, theme, colors)
        }
        QuickLookPreviewKind::Text {
            content,
            language,
            truncated,
        } => build_text_stage(content, language, *truncated, win_w, win_h, s, theme, colors),
        QuickLookPreviewKind::Archive { items, total } => {
            build_archive_stage(items, *total, win_w, win_h, s, theme, colors)
        }
        QuickLookPreviewKind::Directory {
            item_count,
            total_size,
        } => build_directory_stage(*item_count, total_size, s, theme, colors),
        QuickLookPreviewKind::Meta { detail } => build_meta_stage(detail, theme, colors),
    }
}

fn build_image_stage(
    pixels: Option<&rune::Pixels>,
    width: u32,
    height: u32,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let max_w = (win_w * 0.78).clamp(280.0, 960.0);
    let max_h = ((win_h - QL_PILL_HEIGHT_DIP - QL_STAGE_PILL_GAP_DIP - 48.0) * 0.86)
        .clamp(180.0, 660.0);
    let (disp_w, disp_h) = fit_dimensions(width, height, max_w, max_h);

    if let Some(px) = pixels {
        let img = el()
            .key("nanofiles-ql-stage")
            .size(disp_w, disp_h)
            .radius(QL_MEDIA_RADIUS_DIP)
            .continuous_corners()
            .clip_rounded(QL_MEDIA_RADIUS_DIP)
            .pixels_fit(px, SurfaceFit::Fit);
        return apply_elevation_shadow_level(img, theme, ShadowElevation::WindowActive);
    }

    let placeholder = col()
        .key("nanofiles-ql-stage")
        .size(disp_w.min(440.0), disp_h.min(300.0))
        .radius(QL_MEDIA_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(QL_MEDIA_RADIUS_DIP)
        .border(1.0, colors.quick_look_border)
        .center()
        .child(
            icon(&MacIcon::PHOTO, 52.0)
                .color(colors.icon_image)
                .a11y_hidden(),
        );
    apply_floating_glass_block(placeholder, QL_MEDIA_RADIUS_DIP, theme, colors)
}

fn fit_dimensions(w: u32, h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    if w == 0 || h == 0 {
        return (max_w.min(540.0), max_h.min(360.0));
    }
    let wf = w as f32;
    let hf = h as f32;
    let scale = (max_w / wf).min(max_h / hf).min(1.0);
    ((wf * scale).max(120.0), (hf * scale).max(100.0))
}

#[allow(clippy::too_many_arguments)]
fn build_text_stage(
    content: &str,
    language: &str,
    truncated: bool,
    win_w: f32,
    win_h: f32,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let box_w = (win_w * 0.68).clamp(400.0, 720.0).min((win_w - 40.0).max(260.0));
    let box_h = ((win_h - 110.0) * 0.72).clamp(220.0, 480.0);

    let mut wrap = col()
        .key("nanofiles-ql-stage")
        .size(box_w, box_h)
        .padding(16.0)
        .gap(8.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .border(1.0, colors.quick_look_border);

    if !language.is_empty() || truncated {
        let mut bar = row().w_full().gap(8.0).center_y();
        if !language.is_empty() {
            bar = bar.child(
                row()
                    .h(18.0)
                    .px(7.0)
                    .radius(9.0)
                    .fill(colors.status_pill_bg)
                    .center()
                    .child(
                        text(language.to_uppercase())
                            .font(TextStyle::new(10.0, 620.0))
                            .color(theme.accent_color()),
                    ),
            );
        }
        if truncated {
            bar = bar.child(
                text(s.ql_truncated_notice)
                    .font(TextStyle::new(11.0, 450.0))
                    .color(palette.label_tertiary),
            );
        }
        wrap = wrap.child(bar);
    }

    let body = wrap.child(
        col()
            .key("nanofiles-ql-text-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .padding(12.0)
            .radius(10.0)
            .fill(colors.quick_look_code_bg)
            .scroll(ScrollSpec::default())
            .child(
                text(content)
                    .font(TextStyle::new(12.0, 420.0))
                    .color(palette.label_primary),
            ),
    );
    apply_floating_glass_block(body, 14.0, theme, colors)
}

fn build_archive_stage(
    items: &[(String, String)],
    total: usize,
    win_w: f32,
    win_h: f32,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let box_w = (win_w * 0.62).clamp(380.0, 640.0).min((win_w - 40.0).max(260.0));
    let box_h = ((win_h - 110.0) * 0.66).clamp(220.0, 440.0);

    let mut list = col().w_full().gap(4.0);
    for (idx, (name, sz)) in items.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("nanofiles-ql-arc-{idx}"))
                .w_full()
                .h(26.0)
                .px(8.0)
                .radius(6.0)
                .center_y()
                .fill(if idx % 2 == 1 {
                    colors.row_zebra_bg
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(name)
                        .font(TextStyle::new(12.0, 450.0))
                        .color(palette.label_primary)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    text(sz)
                        .font(TextStyle::new(11.5, 420.0))
                        .color(palette.label_secondary),
                ),
        );
    }

    let body = col()
        .key("nanofiles-ql-stage")
        .size(box_w, box_h)
        .padding(16.0)
        .gap(8.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .border(1.0, colors.quick_look_border)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.ql_archive_contents)
                        .font(TextStyle::new(12.0, 600.0))
                        .color(palette.label_secondary),
                )
                .child(spacer())
                .child(
                    text(format!("{total} {}", s.items_unit))
                        .font(TextStyle::new(11.5, 500.0))
                        .color(palette.label_tertiary),
                ),
        )
        .child(
            col()
                .key("nanofiles-ql-archive-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        );
    apply_floating_glass_block(body, 14.0, theme, colors)
}

fn build_directory_stage(
    item_count: usize,
    total_size: &str,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let body = col()
        .key("nanofiles-ql-stage")
        .size(340.0, 210.0)
        .padding(24.0)
        .gap(10.0)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .border(1.0, colors.quick_look_border)
        .center()
        .child(
            icon(&MacIcon::FOLDER, 56.0)
                .color(colors.icon_folder)
                .a11y_hidden(),
        )
        .child(
            text(format!("{}: {item_count} {}", s.ql_items_count, s.items_unit))
                .font(TextStyle::new(14.0, 600.0))
                .color(palette.label_primary),
        )
        .child(
            text(format!("{}: {total_size}", s.ql_size))
                .font(TextStyle::new(12.5, 450.0))
                .color(palette.label_secondary),
        );
    apply_floating_glass_block(body, 16.0, theme, colors)
}

fn build_meta_stage(detail: &str, theme: &MacTheme, colors: &FilesColors) -> El {
    let palette = theme.palette();
    let body = col()
        .key("nanofiles-ql-stage")
        .size(360.0, 210.0)
        .padding(24.0)
        .gap(10.0)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .border(1.0, colors.quick_look_border)
        .center()
        .child(
            icon(&MacIcon::DOC, 48.0)
                .color(colors.icon_document)
                .a11y_hidden(),
        )
        .child(
            text(detail)
                .font(TextStyle::new(12.5, 450.0))
                .color(palette.label_secondary),
        );
    apply_floating_glass_block(body, 16.0, theme, colors)
}

fn apply_floating_glass_block(
    node: El,
    radius: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let styled = if theme.reduce_transparency {
        node.fill(colors.quick_look_surface_bg)
    } else {
        apply_liquid_glass_with_spec(node, theme, GlassTier::MediumLarge, radius, None, 1.0)
    };
    apply_elevation_shadow_level(styled, theme, ShadowElevation::WindowActive)
}

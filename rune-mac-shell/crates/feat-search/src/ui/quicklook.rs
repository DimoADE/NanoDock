//! Floating Liquid Glass Quick Look preview overlay (`Space` / `Esc` to dismiss) supporting
//! both text/code excerpt wells and large metadata preview cards.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::GlassTier;
use rune::{El, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use shell_ui::colors::SearchColors;

use super::model::{NanoSearchCallbacks, NanoSearchRowItem};
use super::result_table::build_item_icon;
use super::state::{NanoSearchState, format_file_size};
use super::strings::{SearchStrings, search_strings};
use super::view::SEARCH_ROOT_KEY;

const QL_CARD_RADIUS_DIP: f32 = 16.0;
const QL_PILL_HEIGHT_DIP: f32 = 38.0;
const QL_PILL_RADIUS_DIP: f32 = 19.0;

/// Builds the floating Quick Look overlay when `state.quicklook_open` is true and a row is active.
pub(crate) fn build_quicklook_overlay(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> Option<El> {
    if !state.quicklook_open {
        return None;
    }
    let item = state.selected_row()?;
    let s = search_strings(state.locale);

    let on_dismiss_bg = callbacks.on_quicklook_toggle.clone();
    let on_dismiss_btn = callbacks.on_quicklook_toggle.clone();

    let stage = if let Some(preview_text) = &state.quicklook_preview_text
        && !preview_text.trim().is_empty()
    {
        build_text_preview_card(item, preview_text, win_w, win_h, &s, theme, colors)
    } else {
        build_meta_preview_card(item, &s, theme, colors)
    }
    .hit()
    .on_press(|_: &mut NanoSearchState, tx: &mut Tx| {
        tx.focus(SEARCH_ROOT_KEY, false);
    });

    let pill = build_bottom_info_pill(item, win_w, &s, on_dismiss_btn, theme, colors)
        .hit()
        .on_press(|_: &mut NanoSearchState, tx: &mut Tx| {
            tx.focus(SEARCH_ROOT_KEY, false);
        });

    Some(
        col()
            .key("nanosearch-quicklook-scrim")
            .w_full()
            .h_full()
            .fill(colors.quicklook_scrim)
            .center()
            .gap(14.0)
            .on_background_press(move |st: &mut NanoSearchState| {
                st.quicklook_open = false;
                if let Some(cb) = &on_dismiss_bg {
                    cb(false);
                }
            })
            .child(stage)
            .child(pill),
    )
}

fn build_text_preview_card(
    item: &NanoSearchRowItem,
    preview_text: &str,
    win_w: f32,
    win_h: f32,
    s: &SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let card_w = (win_w * 0.68).clamp(400.0, 700.0).min((win_w - 40.0).max(280.0));
    let card_h = ((win_h - 120.0) * 0.70).clamp(240.0, 440.0);

    let ext_badge = if item.extension.is_empty() {
        s.ql_preview_header.to_owned()
    } else {
        item.extension.to_ascii_uppercase()
    };

    let card = col()
        .key("nanosearch-ql-card")
        .size(card_w, card_h)
        .padding(16.0)
        .gap(10.0)
        .radius(QL_CARD_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(QL_CARD_RADIUS_DIP)
        .border(1.0, colors.quicklook_border)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(build_item_icon(item, 18.0, false, colors))
                .child(
                    text(&item.name)
                        .font(TextStyle::new(13.0, 600.0))
                        .color(palette.label_primary)
                        .truncate()
                        .shrink(),
                )
                .child(spacer())
                .child(
                    row()
                        .h(18.0)
                        .px(7.0)
                        .radius(9.0)
                        .center()
                        .fill(colors.search_option_active_bg)
                        .child(
                            text(ext_badge)
                                .font(TextStyle::new(10.0, 620.0))
                                .color(colors.search_option_active_fg),
                        ),
                ),
        )
        .child(
            col()
                .key("nanosearch-ql-code-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(12.0)
                .radius(10.0)
                .fill(colors.quicklook_code_bg)
                .scroll(ScrollSpec::default())
                .child(
                    text(preview_text)
                        .font(TextStyle::new(12.0, 420.0))
                        .color(palette.label_primary),
                ),
        );

    apply_quicklook_glass(card, QL_CARD_RADIUS_DIP, theme, colors)
}

fn build_meta_preview_card(
    item: &NanoSearchRowItem,
    s: &SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let size_text = format_file_size(item.size_bytes, item.is_dir);
    let card = col()
        .key("nanosearch-ql-card")
        .size(420.0, 240.0)
        .padding(24.0)
        .gap(10.0)
        .radius(QL_CARD_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(QL_CARD_RADIUS_DIP)
        .border(1.0, colors.quicklook_border)
        .center()
        .child(build_item_icon(item, 56.0, false, colors))
        .child(
            text(&item.name)
                .font(TextStyle::new(14.5, 620.0))
                .color(palette.label_primary)
                .truncate(),
        )
        .child(
            text(&item.full_path)
                .font(TextStyle::new(11.5, 440.0))
                .color(palette.label_secondary)
                .truncate(),
        )
        .child(
            text(format!(
                "{}: {size_text}  ·  {}: {}",
                s.meta_size, s.meta_modified, item.modified_label
            ))
            .font(TextStyle::new(11.5, 460.0))
            .color(palette.label_tertiary),
        );

    apply_quicklook_glass(card, QL_CARD_RADIUS_DIP, theme, colors)
}

fn build_bottom_info_pill(
    item: &NanoSearchRowItem,
    win_w: f32,
    s: &SearchStrings,
    on_dismiss: Option<super::model::NanoSearchBoolCallback>,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let pill_w = (win_w * 0.62).clamp(440.0, 680.0).min((win_w - 32.0).max(260.0));
    let meta = format!(
        "{} · {} · {}",
        format_file_size(item.size_bytes, item.is_dir),
        item.modified_label,
        s.ql_close_hint,
    );

    let pill = row()
        .key("nanosearch-ql-pill")
        .w(pill_w)
        .h(QL_PILL_HEIGHT_DIP)
        .px(16.0)
        .gap(12.0)
        .radius(QL_PILL_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(QL_PILL_RADIUS_DIP)
        .border(1.0, colors.quicklook_border)
        .center_y()
        .child(
            text(&item.name)
                .font(TextStyle::new(12.5, 600.0))
                .color(palette.label_primary)
                .truncate()
                .shrink(),
        )
        .child(spacer())
        .child(
            text(meta)
                .font(TextStyle::new(11.0, 460.0))
                .color(palette.label_secondary)
                .truncate()
                .shrink(),
        )
        .child(
            el().key("nanosearch-ql-close-btn")
                .role("button")
                .label(s.ql_close_hint)
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .hover(colors.row_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoSearchState| {
                    st.quicklook_open = false;
                    if let Some(cb) = &on_dismiss {
                        cb(false);
                    }
                })
                .child(
                    icon(&MacIcon::XMARK, 10.5)
                        .color(palette.label_secondary)
                        .a11y_hidden(),
                ),
        );

    let styled = if theme.reduce_transparency {
        pill.fill(colors.quicklook_surface_bg)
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

fn apply_quicklook_glass(
    node: El,
    radius: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let styled = if theme.reduce_transparency {
        node.fill(colors.quicklook_surface_bg)
    } else {
        apply_liquid_glass_with_spec(node, theme, GlassTier::MediumLarge, radius, None, 1.0)
    };
    apply_elevation_shadow_level(styled, theme, ShadowElevation::WindowActive)
}

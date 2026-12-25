//! Floating Liquid Glass syntax quick-reference popover (`ext:`, `size:`, `dm:`, `path:`, `!`,
//! `|`, `regex:`, and Chinese Pinyin initials). Clicking any recipe inserts it directly into the
//! search bar.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::GlassTier;
use rune::{El, TextStyle, Tx, col, el, icon, row, spacer, text};

use shell_ui::colors::SearchColors;

use super::model::{NANOSEARCH_STATUS_BAR_HEIGHT_DIP, NanoSearchCallbacks};
use super::search_bar::SEARCH_INPUT_KEY;
use super::state::NanoSearchState;
use super::strings::search_strings;

const POPOVER_WIDTH_DIP: f32 = 388.0;
const POPOVER_RADIUS_DIP: f32 = 14.0;
const POPOVER_MARGIN_DIP: f32 = 12.0;

struct SyntaxRecipe {
    id: &'static str,
    snippet: &'static str,
    description: &'static str,
}

/// Builds the floating syntax quick-reference card overlay when `state.syntax_popover_open` is true.
pub(crate) fn build_syntax_popover_overlay(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> Option<El> {
    if !state.syntax_popover_open {
        return None;
    }

    let palette = theme.palette();
    let s = search_strings(state.locale);
    let list = build_recipe_list(&s, callbacks, theme, colors);

    let card_w = POPOVER_WIDTH_DIP.min((win_w - POPOVER_MARGIN_DIP * 2.0).max(260.0));
    let card_body = col()
        .key("nanosearch-syntax-popover")
        .w(card_w)
        .padding(14.0)
        .gap(8.0)
        .radius(POPOVER_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(POPOVER_RADIUS_DIP)
        .border(1.0, colors.popover_border)
        .hit()
        .on_press(|_: &mut NanoSearchState| {})
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    icon(&MacIcon::QUESTION_CIRCLE, 14.0)
                        .color(theme.accent_color())
                        .a11y_hidden(),
                )
                .child(
                    text(s.syntax_title)
                        .font(TextStyle::new(13.0, 640.0))
                        .color(palette.label_primary),
                )
                .child(spacer())
                .child(
                    el().key("nanosearch-syntax-close")
                        .role("button")
                        .label(s.syntax_help)
                        .size(20.0, 20.0)
                        .radius(10.0)
                        .center()
                        .hover(colors.row_hover_bg)
                        .hit()
                        .on_press(|st: &mut NanoSearchState| {
                            st.syntax_popover_open = false;
                        })
                        .child(
                            icon(&MacIcon::XMARK, 10.5)
                                .color(palette.label_tertiary)
                                .a11y_hidden(),
                        ),
                ),
        )
        .child(
            text(s.syntax_subtitle)
                .font(TextStyle::new(11.0, 440.0))
                .color(palette.label_tertiary),
        )
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
        .child(list);

    let styled = if theme.reduce_transparency {
        card_body.fill(colors.popover_bg)
    } else {
        apply_liquid_glass_with_spec(
            card_body,
            theme,
            GlassTier::Popover,
            POPOVER_RADIUS_DIP,
            None,
            1.0,
        )
    };
    let floating = apply_elevation_shadow_level(styled, theme, ShadowElevation::Popover);

    let est_h = 352.0_f32;
    let x = (win_w - card_w - POPOVER_MARGIN_DIP).max(POPOVER_MARGIN_DIP);
    let y = (win_h - NANOSEARCH_STATUS_BAR_HEIGHT_DIP - est_h - 14.0).max(58.0);

    Some(
        el().key("nanosearch-syntax-backdrop")
            .w_full()
            .h_full()
            .on_background_press(|st: &mut NanoSearchState| {
                st.syntax_popover_open = false;
            })
            .child(el().absolute(x, y).child(floating)),
    )
}

fn build_recipe_list(
    s: &super::strings::SearchStrings,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let recipes = [
        SyntaxRecipe {
            id: "ext",
            snippet: "ext:rs;toml;md",
            description: s.syntax_desc_ext,
        },
        SyntaxRecipe {
            id: "size",
            snippet: "size:>10mb",
            description: s.syntax_desc_size,
        },
        SyntaxRecipe {
            id: "dm",
            snippet: "dm:today",
            description: s.syntax_desc_dm,
        },
        SyntaxRecipe {
            id: "path",
            snippet: r"path:NanoDock\docs",
            description: s.syntax_desc_path,
        },
        SyntaxRecipe {
            id: "not",
            snippet: "!temp !node_modules",
            description: s.syntax_desc_not,
        },
        SyntaxRecipe {
            id: "or",
            snippet: "*.png | *.jpg",
            description: s.syntax_desc_or,
        },
        SyntaxRecipe {
            id: "regex",
            snippet: r"regex:^IMG_\d{4}",
            description: s.syntax_desc_regex,
        },
        SyntaxRecipe {
            id: "pinyin",
            snippet: "xmjh",
            description: s.syntax_desc_pinyin,
        },
    ];

    let mut list = col().w_full().gap(3.0);
    for recipe in recipes {
        let on_query = callbacks.on_query_change.clone();
        let snippet = recipe.snippet;
        list = list.child(
            row()
                .key(format!("nanosearch-syntax-row-{}", recipe.id))
                .role("button")
                .label(format!("{} {}", recipe.snippet, recipe.description))
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(10.0)
                .radius(7.0)
                .center_y()
                .hover(colors.popover_row_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoSearchState, tx: &mut Tx| {
                    st.insert_syntax_snippet(snippet);
                    st.syntax_popover_open = false;
                    if let Some(cb) = &on_query {
                        cb(&st.query);
                    }
                    tx.focus(SEARCH_INPUT_KEY, false);
                })
                .child(
                    row()
                        .h(20.0)
                        .px(7.0)
                        .radius(5.0)
                        .center()
                        .fill(colors.popover_code_bg)
                        .child(
                            text(recipe.snippet)
                                .font(TextStyle::new(11.0, 600.0))
                                .color(colors.popover_code_fg),
                        ),
                )
                .child(
                    text(recipe.description)
                        .font(TextStyle::new(11.5, 440.0))
                        .color(palette.label_secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    }
    list
}

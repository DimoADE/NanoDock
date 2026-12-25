//! Optional 260pt right-hand Liquid Glass detail inspector panel: large file badge/thumbnail,
//! quick actions (Open / Reveal in NanoFiles / Copy Path / Open in Terminal), and metadata table.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::colors::SearchColors;

use super::model::{
    NANOSEARCH_INSPECTOR_WIDTH_DIP, NanoSearchCallbacks, NanoSearchRowItem,
};
use super::result_table::build_item_icon;
use super::state::{NanoSearchState, format_file_size, format_thousands};
use super::strings::{SearchStrings, search_strings};

/// Builds the optional 260pt right glass inspector pane with a leading hairline divider.
pub(crate) fn build_inspector_pane(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> Option<El> {
    if !state.inspector_open {
        return None;
    }

    let s = search_strings(state.locale);
    let palette = theme.palette();

    let body = match (state.selected_index, state.selected_row()) {
        (Some(row_idx), Some(item)) => {
            build_selected_inspector_body(state, item, row_idx, callbacks, &s, theme, colors)
        }
        _ => col()
            .w_full()
            .grow(1.0)
            .center()
            .gap(8.0)
            .padding(20.0)
            .child(
                icon(&MacIcon::INFO_CIRCLE, 28.0)
                    .color(palette.label_quaternary)
                    .a11y_hidden(),
            )
            .child(
                text(s.inspector_empty)
                    .font(TextStyle::new(11.5, 450.0))
                    .color(palette.label_tertiary),
            ),
    };

    Some(
        row()
            .key("nanosearch-inspector-wrap")
            .h_full()
            .min_h(0.0)
            .child(
                el().w(theme.hairline_dip())
                    .h_full()
                    .fill(colors.column_divider)
                    .a11y_hidden(),
            )
            .child(
                col()
                    .key("nanosearch-inspector-pane")
                    .w(NANOSEARCH_INSPECTOR_WIDTH_DIP)
                    .h_full()
                    .min_h(0.0)
                    .fill(colors.inspector_bg)
                    .child(body),
            ),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_selected_inspector_body(
    state: &NanoSearchState,
    item: &NanoSearchRowItem,
    row_idx: usize,
    callbacks: &NanoSearchCallbacks,
    s: &SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let kind_label = if item.is_dir {
        s.kind_folder.to_owned()
    } else if item.extension.is_empty() {
        s.kind_file.to_owned()
    } else {
        format!("{} (.{})", s.kind_file, item.extension.to_ascii_uppercase())
    };

    let hero = build_inspector_hero(item, &kind_label, theme, colors);
    let actions = build_inspector_actions(row_idx, callbacks, s, theme, colors);
    let meta_card = build_inspector_meta_card(item, &kind_label, s, theme, colors);

    let mut content = col()
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.inspector_title)
                        .font(TextStyle::new(11.5, 620.0))
                        .color(palette.label_secondary),
                )
                .child(spacer()),
        )
        .child(hero)
        .child(actions)
        .child(meta_card);

    if let Some(excerpt) = &state.quicklook_preview_text
        && !excerpt.trim().is_empty()
    {
        let preview_snippet: String = excerpt.chars().take(260).collect();
        content = content.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(9.0)
                .gap(4.0)
                .radius(9.0)
                .clip_x()
                .fill(colors.quicklook_code_bg)
                .border(1.0, colors.inspector_card_border)
                .child(
                    text(preview_snippet)
                        .w_full()
                        .wrap()
                        .font(TextStyle::new(10.5, 420.0))
                        .color(palette.label_secondary),
                ),
        );
    }

    col()
        .key("nanosearch-inspector-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content)
}

fn build_inspector_hero(
    item: &NanoSearchRowItem,
    kind_label: &str,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    col()
        .w_full()
        .center()
        .gap(8.0)
        .pt(10.0)
        .pb(4.0)
        .child(
            el().key("nanosearch-inspector-badge")
                .size(64.0, 64.0)
                .radius(14.0)
                .continuous_corners()
                .center()
                .fill(colors.inspector_card_bg)
                .border(1.0, colors.inspector_card_border)
                .child(build_item_icon(item, 40.0, false, colors)),
        )
        .child(
            text(&item.name)
                .font(TextStyle::new(13.0, 620.0))
                .color(palette.label_primary)
                .truncate(),
        )
        .child(
            row()
                .h(18.0)
                .px(8.0)
                .radius(9.0)
                .center()
                .fill(colors.chip_badge_bg)
                .child(
                    text(kind_label)
                        .font(TextStyle::new(10.5, 520.0))
                        .color(palette.label_secondary),
                ),
        )
}

fn build_inspector_actions(
    row_idx: usize,
    callbacks: &NanoSearchCallbacks,
    s: &SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let on_open = callbacks.on_open_row.clone();
    let on_reveal = callbacks.on_reveal_row.clone();
    let on_copy = callbacks.on_copy_path.clone();
    let on_term = callbacks.on_open_terminal.clone();

    col()
        .key("nanosearch-inspector-actions")
        .w_full()
        .gap(6.0)
        .child(
            row().w_full().child(build_action_btn(
                "nanosearch-insp-open",
                &MacIcon::PLAY,
                s.action_open,
                true,
                move |st: &mut NanoSearchState| {
                    st.dismiss_popups();
                    if let Some(cb) = &on_open {
                        cb(row_idx);
                    }
                },
                theme,
                colors,
            )),
        )
        .child(
            row().w_full().child(build_action_btn(
                "nanosearch-insp-reveal",
                &MacIcon::FOLDER,
                s.action_reveal,
                false,
                move |st: &mut NanoSearchState| {
                    st.dismiss_popups();
                    if let Some(cb) = &on_reveal {
                        cb(row_idx);
                    }
                },
                theme,
                colors,
            )),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(build_action_btn(
                    "nanosearch-insp-copy",
                    &MacIcon::DOC,
                    s.action_copy_path,
                    false,
                    move |st: &mut NanoSearchState| {
                        st.dismiss_popups();
                        if let Some(cb) = &on_copy {
                            cb(row_idx);
                        }
                    },
                    theme,
                    colors,
                ))
                .child(build_action_btn(
                    "nanosearch-insp-terminal",
                    &MacIcon::TERMINAL,
                    s.action_terminal,
                    false,
                    move |st: &mut NanoSearchState| {
                        st.dismiss_popups();
                        if let Some(cb) = &on_term {
                            cb(row_idx);
                        }
                    },
                    theme,
                    colors,
                )),
        )
}

fn build_inspector_meta_card(
    item: &NanoSearchRowItem,
    kind_label: &str,
    s: &SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    col()
        .key("nanosearch-inspector-meta")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(7.0)
        .radius(10.0)
        .continuous_corners()
        .clip_x()
        .fill(colors.inspector_card_bg)
        .border(1.0, colors.inspector_card_border)
        .child(meta_kv_row(s.meta_kind, kind_label, theme))
        .child(meta_hairline(theme, colors))
        .child(meta_kv_row(
            s.meta_size,
            &format_file_size(item.size_bytes, item.is_dir),
            theme,
        ))
        .child(meta_hairline(theme, colors))
        .child(meta_kv_row(s.meta_modified, &item.modified_label, theme))
        .child(meta_hairline(theme, colors))
        .child(meta_kv_row(
            s.meta_runs,
            &format_thousands(item.run_count as usize),
            theme,
        ))
        .child(meta_hairline(theme, colors))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(s.meta_path)
                        .font(TextStyle::new(10.5, 520.0))
                        .color(palette.label_tertiary),
                )
                .child(
                    text(&item.full_path)
                        .w_full()
                        .wrap()
                        .font(TextStyle::new(11.0, 440.0))
                        .color(palette.label_secondary),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_action_btn(
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    primary: bool,
    on_press: impl Fn(&mut NanoSearchState) + 'static,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let fg = if primary {
        Color::WHITE
    } else {
        theme.palette().label_primary
    };
    let fill = if primary {
        colors.inspector_action_primary_bg
    } else {
        colors.inspector_action_bg
    };
    let hover = if primary {
        colors.inspector_action_primary_hover_bg
    } else {
        colors.inspector_action_hover_bg
    };

    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(28.0)
        .px(8.0)
        .gap(5.0)
        .radius(7.0)
        .continuous_corners()
        .center()
        .fill(fill)
        .hover(hover)
        .hit()
        .no_window_drag()
        .on_press(on_press)
        .child(icon(glyph, 11.5).color(fg).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(11.0, if primary { 600.0 } else { 500.0 }))
                .color(fg)
                .truncate()
                .shrink(),
        )
}

fn meta_kv_row(key_label: &str, value_label: &str, theme: &MacTheme) -> El {
    let palette = theme.palette();
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(key_label)
                .font(TextStyle::new(11.0, 500.0))
                .color(palette.label_tertiary),
        )
        .child(spacer())
        .child(
            text(value_label)
                .font(TextStyle::new(11.0, 480.0))
                .color(palette.label_primary)
                .truncate()
                .shrink(),
        )
}

fn meta_hairline(theme: &MacTheme, colors: &SearchColors) -> El {
    el().w_full()
        .h(theme.hairline_dip())
        .fill(colors.hairline)
        .a11y_hidden()
}

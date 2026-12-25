//! 54pt Liquid Glass search top bar: leading inspector / syntax help / settings toolbar island,
//! centered 36pt rounded search capsule with live `TextEdit`, clear button, inline `Aa` / `Path` /
//! `.*` option toggles, and Windows-style top-right Minimize / Maximize / Close caption controls.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacToolbarGroup, mac_toolbar_glass_button};
use macos_kit::icons::MacIcon;
use rune::{El, Icon, TextStyle, Tx, el, icon, row, text, text_input};

use shell_ui::colors::SearchColors;
use shell_ui::win_controls::{WinControlsStyle, build_caption_controls};

use super::model::{NanoSearchCallbacks, NanoSearchOption};
use super::state::NanoSearchState;
use super::strings::search_strings;

const CAPSULE_HEIGHT_DIP: f32 = 36.0;
const CAPSULE_RADIUS_DIP: f32 = 10.0;
const OPTION_CHIP_HEIGHT_DIP: f32 = 24.0;
const OPTION_CHIP_RADIUS_DIP: f32 = 6.0;

/// Key of the live query [`rune::text_input`] so keyboard shortcuts and mount hooks can focus it.
pub const SEARCH_INPUT_KEY: &str = "nanosearch-query-input";

/// Builds the Windows 11 style top-right caption buttons (`Minimize`, `Maximize`, `Close`)
/// wired to host callbacks and Rune `Tx` fallbacks.
pub(crate) fn build_window_caption_controls(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
) -> El {
    let on_min = callbacks.on_window_minimize.clone();
    let on_max = callbacks.on_window_maximize.clone();
    let on_close = callbacks.on_window_close.clone();

    build_caption_controls(
        "nanosearch",
        WinControlsStyle {
            locale: state.locale,
            dark: state.dark,
            reduce_transparency: state.reduce_transparency,
            window_active: state.active,
        },
        move |_st: &mut NanoSearchState, tx: &mut Tx| {
            if let Some(cb) = &on_min {
                cb();
            } else {
                tx.minimize();
            }
        },
        move |_st: &mut NanoSearchState, tx: &mut Tx| {
            if let Some(cb) = &on_max {
                cb();
            } else {
                tx.toggle_maximized();
            }
        },
        move |_st: &mut NanoSearchState, tx: &mut Tx| {
            if let Some(cb) = &on_close {
                cb();
            } else {
                tx.close_window();
            }
        },
    )
}

/// Builds the centered 36pt rounded Liquid Glass search capsule with leading magnifying glass,
/// live [`text_input`], clear button, and inline `Aa` / `Path` / `.*` toggle chips.
pub(crate) fn build_search_capsule(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    win_w: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let s = search_strings(state.locale);
    let capsule_w = (win_w - 290.0).clamp(320.0, 660.0);
    let is_focused = state.query_edit.focused || state.active;
    let border_w = if state.query_edit.focused {
        1.5
    } else if theme.reduce_transparency {
        1.0
    } else {
        theme.hairline_dip().max(1.0)
    };
    let border_color = if state.query_edit.focused {
        colors.search_capsule_focus_border
    } else {
        colors.search_capsule_border
    };

    let on_query_edit = callbacks.on_query_change.clone();
    let on_open_submit = callbacks.on_open_row.clone();

    let input_el = text_input(&state.query_edit, TextStyle::new(13.5, 460.0))
        .key(SEARCH_INPUT_KEY)
        .label(s.search_placeholder)
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(80.0)
        .color(palette.label_primary)
        .placeholder(s.search_placeholder, palette.label_tertiary)
        .on_edit(|st: &mut NanoSearchState| &mut st.query_edit)
        .on_input_change(move |st: &mut NanoSearchState, _tx: &mut Tx| {
            st.query = st.query_edit.text.clone();
            st.sync_default_sort_for_query();
            if let Some(cb) = &on_query_edit {
                cb(&st.query);
            }
        })
        .on_submit(move |st: &mut NanoSearchState, _tx: &mut Tx| {
            if let Some(idx) = st.selected_index
                && let Some(cb) = &on_open_submit
            {
                cb(idx);
            }
        });

    let mut capsule = row()
        .key("nanosearch-search-capsule")
        .w(capsule_w)
        .h(CAPSULE_HEIGHT_DIP)
        .pl(12.0)
        .pr(6.0)
        .gap(6.0)
        .radius(CAPSULE_RADIUS_DIP)
        .continuous_corners()
        .center_y()
        .fill(colors.search_capsule_bg)
        .border(border_w, border_color)
        .no_window_drag()
        .child(
            icon(&MacIcon::SEARCH, 14.5)
                .color(if is_focused {
                    palette.label_secondary
                } else {
                    palette.label_tertiary
                })
                .a11y_hidden(),
        )
        .child(input_el);

    if !state.query.is_empty() {
        let on_clear = callbacks.on_query_change.clone();
        capsule = capsule.child(
            el().key("nanosearch-query-clear")
                .role("button")
                .label(s.clear_query)
                .help(s.clear_query)
                .size(20.0, 20.0)
                .radius(10.0)
                .center()
                .hover(colors.search_option_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoSearchState, tx: &mut Tx| {
                    st.clear_query();
                    if let Some(cb) = &on_clear {
                        cb("");
                    }
                    tx.focus(SEARCH_INPUT_KEY, false);
                })
                .child(
                    icon(&MacIcon::XMARK_CIRCLE_FILL, 13.0)
                        .color(palette.label_tertiary)
                        .a11y_hidden(),
                ),
        );
    }

    capsule
        .child(
            el().size(theme.hairline_dip(), 16.0)
                .fill(colors.column_divider)
                .a11y_hidden(),
        )
        .child(build_option_icon_chip(
            "nanosearch-opt-case",
            &MacIcon::CASE_SENSITIVE,
            s.opt_match_case,
            NanoSearchOption::MatchCase,
            state.match_case,
            callbacks,
            theme,
            colors,
        ))
        .child(build_option_text_chip(
            "nanosearch-opt-path",
            s.opt_match_path_short,
            s.opt_match_path,
            NanoSearchOption::MatchPath,
            state.match_path,
            callbacks,
            theme,
            colors,
        ))
        .child(build_option_icon_chip(
            "nanosearch-opt-regex",
            &MacIcon::REGEX,
            s.opt_regex,
            NanoSearchOption::UseRegex,
            state.use_regex,
            callbacks,
            theme,
            colors,
        ))
}

#[allow(clippy::too_many_arguments)]
fn build_option_icon_chip(
    key: &'static str,
    glyph: &'static Icon,
    tooltip: &'static str,
    option: NanoSearchOption,
    active: bool,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let on_toggle = callbacks.on_toggle_option.clone();
    let fg = if active {
        colors.search_option_active_fg
    } else {
        palette.label_secondary
    };
    let mut chip = el()
        .key(key)
        .role("button")
        .label(tooltip)
        .help(tooltip)
        .size(26.0, OPTION_CHIP_HEIGHT_DIP)
        .radius(OPTION_CHIP_RADIUS_DIP)
        .continuous_corners()
        .center()
        .fill(if active {
            colors.search_option_active_bg
        } else {
            colors.search_option_bg
        })
        .hover(if active {
            colors.search_option_active_bg
        } else {
            colors.search_option_hover_bg
        })
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut NanoSearchState| {
            let next = toggle_option_flag(st, option);
            if let Some(cb) = &on_toggle {
                cb(option, next);
            }
        })
        .child(icon(glyph, 13.5).color(fg).a11y_hidden());

    if active {
        chip = chip.border(1.0, colors.search_option_active_border);
    }
    chip
}

#[allow(clippy::too_many_arguments)]
fn build_option_text_chip(
    key: &'static str,
    short_label: &'static str,
    tooltip: &'static str,
    option: NanoSearchOption,
    active: bool,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let on_toggle = callbacks.on_toggle_option.clone();
    let fg = if active {
        colors.search_option_active_fg
    } else {
        palette.label_secondary
    };
    let mut chip = row()
        .key(key)
        .role("button")
        .label(tooltip)
        .help(tooltip)
        .h(OPTION_CHIP_HEIGHT_DIP)
        .px(7.0)
        .radius(OPTION_CHIP_RADIUS_DIP)
        .continuous_corners()
        .center()
        .fill(if active {
            colors.search_option_active_bg
        } else {
            colors.search_option_bg
        })
        .hover(if active {
            colors.search_option_active_bg
        } else {
            colors.search_option_hover_bg
        })
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut NanoSearchState| {
            let next = toggle_option_flag(st, option);
            if let Some(cb) = &on_toggle {
                cb(option, next);
            }
        })
        .child(
            text(short_label)
                .font(TextStyle::new(11.0, if active { 620.0 } else { 520.0 }))
                .color(fg),
        );

    if active {
        chip = chip.border(1.0, colors.search_option_active_border);
    }
    chip
}

fn toggle_option_flag(state: &mut NanoSearchState, option: NanoSearchOption) -> bool {
    match option {
        NanoSearchOption::MatchCase => {
            state.match_case = !state.match_case;
            state.match_case
        }
        NanoSearchOption::MatchPath => {
            state.match_path = !state.match_path;
            state.match_path
        }
        NanoSearchOption::UseRegex => {
            state.use_regex = !state.use_regex;
            state.use_regex
        }
    }
}

/// Builds the leading `[◧]` Inspector, `[?]` Syntax Help, and `[⚙]` Settings toolbar island.
pub(crate) fn build_leading_toolbar(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
) -> El {
    let s = search_strings(state.locale);
    let on_inspector = callbacks.on_inspector_toggle.clone();
    let on_settings = callbacks.on_open_settings.clone();

    let inspector_btn = mac_toolbar_glass_button(
        "nanosearch-tb-inspector",
        &MacIcon::SIDEBAR_RIGHT,
        s.toggle_inspector,
        state.inspector_open,
        move |st: &mut NanoSearchState, _tx: &mut Tx| {
            st.inspector_open = !st.inspector_open;
            if let Some(cb) = &on_inspector {
                cb(st.inspector_open);
            }
        },
        theme,
    )
    .help(s.toggle_inspector);

    let syntax_btn = mac_toolbar_glass_button(
        "nanosearch-tb-syntax",
        &MacIcon::QUESTION_CIRCLE,
        s.syntax_help,
        state.syntax_popover_open,
        |st: &mut NanoSearchState, _tx: &mut Tx| {
            st.context_menu_open = false;
            st.syntax_popover_open = !st.syntax_popover_open;
        },
        theme,
    )
    .help(s.syntax_help);

    let settings_btn = mac_toolbar_glass_button(
        "nanosearch-tb-settings",
        &MacIcon::GEAR,
        s.open_settings,
        false,
        move |st: &mut NanoSearchState, _tx: &mut Tx| {
            st.dismiss_popups();
            if let Some(cb) = &on_settings {
                cb();
            }
        },
        theme,
    )
    .help(s.open_settings);

    MacToolbarGroup::new()
        .key("nanosearch-tb-leading-group")
        .island_height()
        .window_active(state.active)
        .item(inspector_btn)
        .separator()
        .item(syntax_btn)
        .separator()
        .item(settings_btn)
        .build(theme)
}

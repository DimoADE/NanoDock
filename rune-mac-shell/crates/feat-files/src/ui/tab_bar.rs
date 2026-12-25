//! Single-window tab strip. Drag targets follow drawn tab bounds and stable tab IDs.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::tokens::sizes::UTILITY_TAB_ITEM_RADIUS_DIP;
use rune::{Color, El, TextStyle, el, icon, row, text};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{FilesAction, FilesTabAction, FilesTabState, NANOFILES_TAB_BAR_HEIGHT_DIP};
use super::state::NanoFilesState;
use super::win_controls::build_win_controls;

#[inline]
pub fn should_show_top_tab_bar(state: &NanoFilesState) -> bool {
    state.primary_pane.tabs.len() >= 2
}

/// Builds the dedicated `34 DIP` top tab strip with right-aligned Windows 11 window controls.
pub fn build_top_tab_bar(
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    if !should_show_top_tab_bar(state) {
        return None;
    }
    let s = files_strings(state.locale);
    let win_controls =
        (!state.sidebar_hosts_win_controls()).then(|| build_win_controls(state, theme, colors));

    let radius = UTILITY_TAB_ITEM_RADIUS_DIP;
    let hairline = theme.hairline_dip();
    let strip_row = row()
        .key("nanofiles-top-tab-bar")
        .w_full()
        .h(NANOFILES_TAB_BAR_HEIGHT_DIP + hairline)
        .corners(if state.sidebar_hosts_win_controls() {
            [0.0, radius, radius, 0.0]
        } else {
            [radius, 0.0, 0.0, radius]
        })
        .fill(colors.tab_strip_bg)
        .border_sides([0.0, 0.0, hairline, 0.0], colors.hairline)
        .border_layout()
        .center_y()
        .child(build_pane_tab_strip(
            state,
            0,
            win_controls,
            s,
            theme,
            colors,
        ));

    Some(strip_row)
}

fn build_pane_tab_strip(
    state: &NanoFilesState,
    pane_idx: usize,
    trailing_controls: Option<El>,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let pane = state.pane(pane_idx);
    let palette = theme.palette();
    let active_idx = if pane.tabs.is_empty() {
        0
    } else {
        pane.active_tab.min(pane.tabs.len() - 1)
    };
    let can_close_tab = pane.tabs.len() > 1;

    let mut tabs_row = row()
        .key(format!("nanofiles-tabs-p{pane_idx}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .pl(8.0)
        .pr(if trailing_controls.is_some() {
            0.0
        } else {
            8.0
        })
        .gap(4.0)
        .center_y()
        .window_drag();

    for (tab_idx, tab) in pane.tabs.iter().enumerate() {
        let is_active = tab_idx == active_idx;
        tabs_row = tabs_row.child(build_tab_pill(
            tab,
            pane_idx,
            tab_idx,
            is_active,
            state
                .tab_drag
                .is_some_and(|(source, target)| source != target && target == tab.id),
            can_close_tab,
            s,
            theme,
            colors,
        ));
    }

    let add_btn = el()
        .key(format!("nanofiles-tab-add-p{pane_idx}"))
        .role("button")
        .label(s.new_tab)
        .help(s.new_tab)
        .size(24.0, 24.0)
        .radius(6.0)
        .center()
        .hover(colors.tab_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(move |st: &mut NanoFilesState| {
            st.dismiss_popups();
            st.active_pane = pane_idx;
            st.dispatch(FilesAction::Tab(FilesTabAction::New(pane_idx)));
        })
        .child(
            icon(&MacIcon::PLUS, 11.5)
                .color(palette.label_secondary)
                .a11y_hidden(),
        );

    tabs_row = tabs_row
        .child(add_btn)
        .child(el().grow(1.0).h_full().window_drag().a11y_hidden());

    if let Some(controls) = trailing_controls {
        tabs_row = tabs_row.pr(10.0).child(controls);
    }

    tabs_row
}

#[allow(clippy::too_many_arguments)]
fn build_tab_pill(
    tab: &FilesTabState,
    pane_idx: usize,
    tab_idx: usize,
    is_active: bool,
    drop_target: bool,
    can_close: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let tab_title = if tab.title.is_empty() {
        s.app_title
    } else {
        tab.title.as_str()
    };

    let bg = if drop_target {
        theme.accent_color().alpha(0.18)
    } else if is_active {
        colors.tab_active_bg
    } else {
        Color::TRANSPARENT
    };
    let id = tab.id;
    let mut pill = row()
        .key(format!("nanofiles-tab-p{pane_idx}-{id}"))
        .role("tab")
        .label(tab_title)
        .grow(1.0)
        .shrink()
        .min_w(64.0)
        .max_w(210.0)
        .h(26.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(7.0)
        .continuous_corners()
        .fill(bg)
        .hover(if is_active { bg } else { colors.tab_hover_bg })
        .no_window_drag()
        .hit()
        .click_slop(5.0)
        .on_drawn_layout_tx(move |st: &mut NanoFilesState, rect, tx| {
            st.tab_bounds.insert(id, rect);
            tx.live_only();
        })
        .on_drag(move |st: &mut NanoFilesState, drag, _| {
            if drag.cancelled() {
                st.tab_drag = None;
            } else if drag.phase == rune::Phase::Move
                && (drag.dx.abs() > 5.0 || st.tab_drag.is_some())
            {
                let x = drag.window_point()[0];
                let target = st
                    .primary_pane
                    .tabs
                    .iter()
                    .filter_map(|tab| {
                        st.tab_bounds
                            .get(&tab.id)
                            .map(|r| (tab.id, (r[0] + r[2] * 0.5 - x).abs()))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                st.tab_drag = target.map(|(target, _)| (id, target));
            } else if drag.phase == rune::Phase::Up
                && let Some((source, target)) = st.tab_drag.take()
                && source == id
                && id != target
            {
                st.dispatch(FilesAction::Tab(FilesTabAction::Reorder { id, target }));
            }
        })
        .on_press(move |st: &mut NanoFilesState| {
            st.dismiss_popups();
            st.dispatch(FilesAction::Tab(FilesTabAction::Switch(pane_idx, tab_idx)));
        })
        .child(
            icon(
                if tab.is_home {
                    &MacIcon::HOME
                } else if tab.is_archive_view {
                    &MacIcon::ARCHIVE_BOX
                } else {
                    &MacIcon::FOLDER
                },
                12.5,
            )
            .color(if is_active {
                theme.accent_color()
            } else {
                palette.label_secondary
            })
            .a11y_hidden(),
        )
        .child(
            text(tab_title)
                .font(TextStyle::new(12.0, if is_active { 600.0 } else { 450.0 }))
                .color(if is_active {
                    palette.label_primary
                } else {
                    palette.label_secondary
                })
                .truncate()
                .grow(1.0)
                .shrink(),
        );

    if can_close {
        let close_btn = el()
            .key(format!("nanofiles-tab-close-p{pane_idx}-{tab_idx}"))
            .role("button")
            .label(s.close_tab)
            .help(s.close_tab)
            .size(16.0, 16.0)
            .radius(8.0)
            .center()
            .hover(colors.row_hover_bg)
            .no_window_drag()
            .hit()
            .on_press(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Tab(FilesTabAction::Close(pane_idx, tab_idx)));
            })
            .child(
                icon(&MacIcon::XMARK, 9.0)
                    .color(palette.label_secondary)
                    .a11y_hidden(),
            );
        pill = pill.child(close_btn);
    }

    pill
}

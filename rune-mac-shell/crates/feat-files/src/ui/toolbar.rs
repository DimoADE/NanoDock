//! First-row `44 DIP` path navigation toolbar: back/forward/up capsule, interactive editable
//! path bar, compact auxiliary controls, and caption button group.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacToolbarGroup, mac_toolbar_glass_button};
use macos_kit::icons::MacIcon;
use rune::{El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, icon, row, text, text_input};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{FilesAction, FilesNavAction, FilesTabAction, FilesViewAction, FilesViewMode, NANOFILES_TOOLBAR_HEIGHT_DIP};
use super::state::NanoFilesState;
use super::tab_bar::should_show_top_tab_bar;
use super::win_controls::build_win_controls;

/// Builds the `44 DIP` first-row path navigation main toolbar.
pub fn build_toolbar(state: &NanoFilesState, theme: &MacTheme, colors: &FilesColors) -> El {
    let s = files_strings(state.locale);
    let active_pane = state.active_pane;
    let show_compact_new_tab = !should_show_top_tab_bar(state);
    let show_win_controls = show_compact_new_tab && !state.sidebar_hosts_win_controls();

    let nav_group = build_nav_group(state, active_pane, s, theme);
    let path_bar = build_path_bar(state, active_pane, s, theme, colors);
    let trailing = build_trailing_controls(state, active_pane, show_compact_new_tab, s, theme);

    let mut bar = row()
        .key("nanofiles-toolbar")
        .role("toolbar")
        .w_full()
        .h(NANOFILES_TOOLBAR_HEIGHT_DIP)
        .pl(10.0)
        .pr(10.0)
        .gap(6.0)
        .center_y()
        .window_drag()
        .child(nav_group)
        .child(path_bar)
        .child(trailing);

    if show_win_controls {
        bar = bar.child(build_win_controls(state, theme, colors));
    }

    col()
        .key("nanofiles-toolbar-wrap")
        .w_full()
        .child(bar)
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
}

fn build_nav_group(
    state: &NanoFilesState,
    active_pane: usize,
    s: &FilesStrings,
    theme: &MacTheme,
) -> El {
    let tab = state.active_tab();
    let can_back = tab.is_some_and(|t| t.can_go_back);
    let can_forward = tab.is_some_and(|t| t.can_go_forward);
    let can_up = tab.is_some_and(|t| t.can_go_up);

    let back_btn = toolbar_nav_btn(
        "nanofiles-tb-back",
        &MacIcon::CHEVRON_LEFT,
        s.nav_back,
        can_back,
        move |st: &mut NanoFilesState, _tx: &mut Tx| {
            st.dismiss_popups();
            st.dispatch(FilesAction::Nav(FilesNavAction::GoBack(active_pane)));
        },
        theme,
    );
    let forward_btn = toolbar_nav_btn(
        "nanofiles-tb-forward",
        &MacIcon::CHEVRON_RIGHT,
        s.nav_forward,
        can_forward,
        move |st: &mut NanoFilesState, _tx: &mut Tx| {
            st.dismiss_popups();
            st.dispatch(FilesAction::Nav(FilesNavAction::GoForward(active_pane)));
        },
        theme,
    );
    let up_btn = toolbar_nav_btn(
        "nanofiles-tb-up",
        &MacIcon::CHEVRON_UP,
        s.nav_up,
        can_up,
        move |st: &mut NanoFilesState, _tx: &mut Tx| {
            st.dismiss_popups();
            st.dispatch(FilesAction::Nav(FilesNavAction::GoUp(active_pane)));
        },
        theme,
    );
    let refresh_btn = toolbar_nav_btn(
        "nanofiles-tb-refresh",
        &MacIcon::REFRESH,
        s.nav_refresh,
        true,
        move |st: &mut NanoFilesState, _tx: &mut Tx| {
            st.dismiss_popups();
            st.dispatch(FilesAction::Nav(FilesNavAction::Refresh(active_pane)));
        },
        theme,
    );

    capsule(
        MacToolbarGroup::new()
            .key("nanofiles-tb-nav-group")
            .item(back_btn)
            .separator()
            .item(forward_btn)
            .separator()
            .item(up_btn)
            .separator()
            .item(refresh_btn),
        theme,
    )
}

fn build_path_bar(
    state: &NanoFilesState,
    active_pane: usize,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let tab = state.active_tab();
    let full_path = tab.filter(|t| !t.is_home).map(|t| t.path.clone()).unwrap_or_default();
    let is_archive = tab.is_some_and(|t| t.is_archive_view);
    let is_home = tab.is_some_and(|t| t.is_home);
    let dir_title = tab
        .map(|t| t.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| s.app_title.to_owned());

    if state.path_bar_editing {
        return path_editor(state, active_pane, is_archive, s, theme, colors);
    }

    let mut pill = row()
        .key("nanofiles-path-bar")
        .role("button")
        .label(dir_title.clone())
        .help(s.path_bar_edit_hint)
        .grow(1.0)
        .shrink()
        .min_w(70.0)
        .h(30.0)
        .px(10.0)
        .gap(3.0)
        .radius(8.0)
        .continuous_corners()
        .center_y()
        .fill(colors.path_bar_bg)
        .border(1.0, colors.path_bar_border)
        .hover(colors.path_bar_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(move |st: &mut NanoFilesState, tx: &mut Tx| {
            st.dismiss_popups();
            st.path_bar_editing = true;
            st.path_bar_edit = TextEdit::new(full_path.clone());
            tx.focus("nanofiles-path-bar-input", true);
        })
        .child(
            icon(
                if is_home {
                    &MacIcon::HOME
                } else if is_archive {
                    &MacIcon::ARCHIVE_BOX
                } else {
                    &MacIcon::FOLDER
                },
                14.0,
            )
            .color(if is_archive {
                colors.icon_archive
            } else {
                colors.icon_folder
            })
            .a11y_hidden(),
        );
    let crumbs = tab
        .filter(|_| state.show_path_bar)
        .map_or(&[][..], |tab| tab.breadcrumbs.as_slice());
    if crumbs.is_empty() {
        pill = pill.child(
            text(dir_title)
                .truncate()
                .shrink()
                .color(palette.label_primary),
        );
    }
    let collapsed = crumbs.len() > 3;
    if collapsed {
        pill = pill.child(
            el().key("nanofiles-path-levels")
                .role("button")
                .label(s.path_levels)
                .help(s.path_levels)
                .size(23.0, 22.0)
                .center()
                .radius(5.0)
                .hover(colors.row_hover_bg)
                .no_window_drag()
                .on_press(|st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.open_toolbar_menu = Some(super::model::FilesToolbarMenu::PathLevels);
                })
                .child(
                    text("···")
                        .font(TextStyle::new(15.0, 700.0))
                        .color(palette.label_secondary),
                ),
        );
    }
    let start = if collapsed { crumbs.len() - 2 } else { 0 };
    for (idx, crumb) in crumbs.iter().enumerate().skip(start) {
        if idx > 0 {
            pill = pill.child(
                icon(&MacIcon::CHEVRON_RIGHT, 9.0)
                    .color(palette.label_tertiary)
                    .a11y_hidden(),
            );
        }
        let current = idx + 1 == crumbs.len();
        let path = crumb.path.clone();
        pill = pill.child(
            row()
                .key(format!("nanofiles-crumb-{idx}"))
                .role("button")
                .label(&crumb.label)
                .help(&crumb.path)
                .h(22.0)
                .px(3.0)
                .min_w(0.0)
                .shrink()
                .center_y()
                .radius(5.0)
                .hover(colors.row_hover_bg)
                .no_window_drag()
                .on_press(move |st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(active_pane, path.clone())));
                })
                .child(
                    text(&crumb.label)
                        .font(TextStyle::new(13.0, if current { 600.0 } else { 460.0 }))
                        .color(if current && state.window_active {
                            palette.label_primary
                        } else {
                            palette.label_secondary
                        })
                        .min_w(0.0)
                        .shrink()
                        .truncate(),
                ),
        );
    }

    append_path_bar_badges(
        pill,
        tab.and_then(|t| t.vcs_branch.as_deref()),
        is_archive,
        s,
        theme,
        colors,
    )
}

fn append_path_bar_badges(
    mut pill: El,
    vcs_branch: Option<&str>,
    is_archive: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    if let Some(branch) = vcs_branch.filter(|b| !b.is_empty()) {
        pill = pill.child(
            row()
                .key("nanofiles-tb-vcs-branch")
                .h(18.0)
                .px(6.0)
                .radius(9.0)
                .fill(colors.status_pill_bg)
                .center()
                .child(
                    text(branch)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(theme.accent_color())
                        .truncate(),
                ),
        );
    }

    if is_archive {
        pill = pill.child(
            row()
                .key("nanofiles-tb-archive-badge")
                .h(18.0)
                .px(6.0)
                .radius(9.0)
                .fill(colors.status_pill_bg)
                .center()
                .child(
                    text(s.archive_badge)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(theme.accent_color()),
                ),
        );
    }

    pill
}

fn path_editor(
    state: &NanoFilesState,
    active_pane: usize,
    is_archive: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    row()
        .key("nanofiles-path-bar-editor")
        .grow(1.0)
        .shrink()
        .min_w(70.0)
        .h(30.0)
        .px(10.0)
        .gap(6.0)
        .radius(8.0)
        .continuous_corners()
        .center_y()
        .fill(colors.content_bg)
        .border(1.5, theme.accent_color())
        .no_window_drag()
        .on_focus_within_change(|st: &mut NanoFilesState, within, _tx: &mut Tx| {
            if !within {
                st.path_bar_editing = false;
            }
        })
        .child(
            icon(
                if is_archive {
                    &MacIcon::ARCHIVE_BOX
                } else {
                    &MacIcon::FOLDER
                },
                13.5,
            )
            .color(theme.accent_color())
            .a11y_hidden(),
        )
        .child(
            text_input(&state.path_bar_edit, TextStyle::new(13.0, 460.0))
                .key("nanofiles-path-bar-input")
                .label(s.path_bar_placeholder)
                .single_line()
                .grow(1.0)
                .shrink()
                .color(palette.label_primary)
                .placeholder(s.path_bar_placeholder, palette.label_tertiary)
                .on_edit(|st: &mut NanoFilesState| &mut st.path_bar_edit)
                .on_submit(move |st: &mut NanoFilesState, tx: &mut Tx| {
                    let target = st.path_bar_edit.text.trim().to_owned();
                    st.path_bar_editing = false;
                    if !target.is_empty() {
                        st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(active_pane, target)));
                    }
                    tx.focus("nanofiles-root", false);
                })
                .on_key(|st: &mut NanoFilesState, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape {
                        st.path_bar_editing = false;
                        tx.focus("nanofiles-root", false);
                        true
                    } else {
                        false
                    }
                }),
        )
}

pub(super) fn capsule(group: MacToolbarGroup, theme: &MacTheme) -> El {
    let (surface, stroke) = if theme.reduce_transparency {
        let rt = shell_ui::colors::files_colors(theme.dark, true);
        (rt.path_bar_bg, rt.path_bar_border)
    } else if theme.dark {
        (
            rune::Color::WHITE.alpha(0.08),
            rune::Color::WHITE.alpha(0.17),
        )
    } else {
        (rune::Color::WHITE, rune::Color::BLACK.alpha(0.14))
    };
    group
        .island_height()
        .glass(false)
        .build(theme)
        .radius(14.0)
        .fill(surface)
        .border(theme.hairline_dip(), stroke)
}

const MORE_ICON: rune::Icon = rune::Icon {
    name: "nanofiles-more-vertical",
    view: 16.0,
    body: r#"<g fill="currentColor"><circle cx="8" cy="3" r="1.45"/><circle cx="8" cy="8" r="1.45"/><circle cx="8" cy="13" r="1.45"/></g>"#,
};

fn build_trailing_controls(
    state: &NanoFilesState,
    active_pane: usize,
    show_compact_new_tab: bool,
    s: &FilesStrings,
    theme: &MacTheme,
) -> El {
    let mut group = row()
        .key("nanofiles-tb-trailing")
        .gap(4.0)
        .center_y()
        .no_window_drag();
    let single = |button| capsule(MacToolbarGroup::new().item(button), theme);
    if show_compact_new_tab {
        group = group.child(single(
            mac_toolbar_glass_button(
                "nanofiles-tb-new-tab",
                &MacIcon::PLUS,
                s.new_tab,
                false,
                move |st: &mut NanoFilesState, _| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::Tab(FilesTabAction::New(active_pane)));
                },
                theme,
            )
            .help(s.new_tab),
        ));
    }
    let mut views = MacToolbarGroup::new().key("nanofiles-tb-view-group");
    for (key, glyph, label, mode) in [
        (
            "nanofiles-tb-view-grid",
            &MacIcon::VIEW_GRID,
            s.view_grid,
            FilesViewMode::Grid,
        ),
        (
            "nanofiles-tb-view-list",
            &MacIcon::VIEW_LIST,
            s.view_list,
            FilesViewMode::List,
        ),
        (
            "nanofiles-tb-view-columns",
            &MacIcon::VIEW_COLUMNS,
            s.view_columns,
            FilesViewMode::Columns,
        ),
        (
            "nanofiles-tb-view-photos",
            &MacIcon::PHOTO,
            s.view_photos,
            FilesViewMode::Photos,
        ),
    ] {
        views = views.item(
            mac_toolbar_glass_button(
                key,
                glyph,
                label,
                state.view_mode == mode,
                move |st: &mut NanoFilesState, _| {
                    st.dismiss_popups();
                    st.view_mode = mode;
                    st.dispatch(FilesAction::View(FilesViewAction::SetViewMode(mode)));
                },
                theme,
            )
            .help(label),
        );
    }
    let inspector_btn = mac_toolbar_glass_button(
        "nanofiles-tb-inspector",
        &MacIcon::SIDEBAR_RIGHT,
        s.inspector_toggle,
        state.inspector_visible,
        |st: &mut NanoFilesState, _| {
            st.dismiss_popups();
            st.dispatch(FilesAction::View(FilesViewAction::ToggleInspectorPreview));
        },
        theme,
    )
    .help(s.inspector_toggle);
    let more = mac_toolbar_glass_button(
        "nanofiles-tb-more",
        &MORE_ICON,
        s.bottom_more,
        state.open_toolbar_menu == Some(super::model::FilesToolbarMenu::Actions)
            || state
                .active_tab()
                .is_some_and(|t| t.filter != super::model::FilesFilter::All),
        |st: &mut NanoFilesState, _| {
            st.dismiss_popups();
            st.open_toolbar_menu = Some(super::model::FilesToolbarMenu::Actions);
        },
        theme,
    )
    .help(s.bottom_more);
    let util_group = MacToolbarGroup::new()
        .key("nanofiles-tb-util-group")
        .item(inspector_btn)
        .separator()
        .item(more);
    group
        .child(capsule(views, theme))
        .child(capsule(util_group, theme))
}

fn toolbar_nav_btn(
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    enabled: bool,
    on_press: impl Fn(&mut NanoFilesState, &mut Tx) + 'static,
    theme: &MacTheme,
) -> El {
    let btn = mac_toolbar_glass_button(key, glyph, label, false, on_press, theme).help(label);
    if enabled {
        btn
    } else {
        btn.opacity(0.32).inert()
    }
}

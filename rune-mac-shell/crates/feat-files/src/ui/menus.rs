//! Toolbar, command-bar, and sidebar dropdown menus mounted in `DualPlaneOverlayHost`.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuItem};
use rune::{El, Spring, Transition, el};

use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::context_menu::{clamp_menu_origin, positioned_menu};
use super::model::{
    FilesAction, FilesFileOpAction, FilesNavAction, FilesSelectionAction, FilesViewAction, FilesWindowAction, FilesDialogState, FilesFilter, FilesSortDir, FilesSortField, FilesToolbarMenu,
    NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP,
};
use super::state::NanoFilesState;
use super::tab_bar::should_show_top_tab_bar;

/// Builds the active toolbar, command-bar, or sidebar dropdown menu when open.
pub fn build_toolbar_menu_overlay(
    state: &NanoFilesState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
) -> Option<El> {
    let which = state.open_toolbar_menu?;
    let s = files_strings(state.locale);
    let pane = state.active_pane;
    let tab_h = if should_show_top_tab_bar(state) {
        NANOFILES_TAB_BAR_HEIGHT_DIP
    } else {
        0.0
    };
    let cmd_bottom_y =
        tab_h + NANOFILES_TOOLBAR_HEIGHT_DIP + NANOFILES_COMMAND_BAR_HEIGHT_DIP + 4.0;
    let tb_bottom_y = tab_h + NANOFILES_TOOLBAR_HEIGHT_DIP + 4.0;
    let sidebar_w = state.effective_sidebar_width();
    let main_left = if state.sidebar_on_right {
        0.0
    } else {
        sidebar_w
    };
    let main_right = if state.sidebar_on_right {
        (win_w - sidebar_w).max(240.0)
    } else {
        win_w
    };

    let [sidebar_x, sidebar_y] = state.sidebar_menu_point.unwrap_or([
        if state.sidebar_on_right {
            win_w - 260.0
        } else {
            12.0
        },
        win_h - 360.0,
    ]);
    let more_x = main_right
        - if !state.sidebar_hosts_win_controls() && tab_h == 0.0 {
            360.0
        } else {
            260.0
        };
    let (menu, raw_x, raw_y, items, seps) = match which {
        FilesToolbarMenu::NewItem => (
            build_new_item_menu(state, pane, s),
            main_left + 12.0,
            cmd_bottom_y,
            1 + state.new_file_templates.len(),
            usize::from(!state.new_file_templates.is_empty()),
        ),
        FilesToolbarMenu::Sort => (
            build_sort_menu(state, s),
            main_left + 380.0,
            cmd_bottom_y,
            8,
            2,
        ),
        FilesToolbarMenu::Actions | FilesToolbarMenu::ViewMore | FilesToolbarMenu::BottomMore => (
            build_actions_menu(state, pane, s),
            more_x,
            tb_bottom_y,
            10,
            2,
        ),
        FilesToolbarMenu::Filter => (build_filter_menu(state, s), more_x, tb_bottom_y, 3, 0),
        FilesToolbarMenu::PathLevels => (
            build_path_menu(state, pane),
            main_left + 124.0,
            tb_bottom_y,
            6,
            0,
        ),
        FilesToolbarMenu::SidebarMore => (
            build_sidebar_more_menu(state, s),
            sidebar_x,
            sidebar_y,
            12,
            3,
        ),
    };

    let origin = clamp_menu_origin(raw_x, raw_y, win_w, win_h, items, seps);

    let menu_bottom = if which == FilesToolbarMenu::PathLevels {
        win_h.min(origin.1 + super::context_menu::menu_height(6, 0) + super::context_menu::MENU_EDGE_MARGIN_DIP)
    } else {
        win_h
    };
    Some(
        el().key("nanofiles-tb-menu-backdrop")
            .w_full()
            .h_full()
            .transition(Transition::none())
            .motion(Spring::NONE)
            .instant_changes()
            .on_background_press(|st: &mut NanoFilesState| {
                st.open_toolbar_menu = None;
            })
            .child(positioned_menu(menu, origin, win_w, menu_bottom, theme)),
    )
}

fn build_sidebar_more_menu(state: &NanoFilesState, s: &FilesStrings) -> MacMenu {
    MacMenu::new()
        .key("nanofiles-sidebar-more-menu")
        .item_key_prefix("nf-sb-more")
        .reserve_check_gutter(true)
        .item(
            MacMenuItem::new("open-settings", s.sb_menu_open_settings)
                .icon(&MacIcon::GEAR)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.dispatch(FilesAction::Window(FilesWindowAction::OpenSettings));
                }),
        )
        .item(
            MacMenuItem::new("add-group", s.sb_menu_add_group)
                .icon(&MacIcon::PLUS)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.dialog = FilesDialogState::AddSidebarGroup {
                        name: String::new(),
                        paths: Vec::new(),
                    };
                    st.sync_dialog_edits();
                }),
        )
        .separator()
        .header(s.sb_menu_show_sections)
        .item(
            MacMenuItem::new("show-shelf", s.shelf_title)
                .checked(state.show_drop_shelf)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.show_drop_shelf = !st.show_drop_shelf;
                    st.dispatch(FilesAction::View(FilesViewAction::ToggleShowDropShelf));
                }),
        )
        .item(
            MacMenuItem::new("show-quick", s.quick_access)
                .checked(state.show_quick_access)
                .on_select(|st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::View(FilesViewAction::ToggleQuickAccess));
                }),
        )
        .item(
            MacMenuItem::new("show-bookmarks", s.section_bookmarks)
                .checked(state.show_bookmarks_section)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.show_bookmarks_section = !st.show_bookmarks_section;
                    st.dispatch(FilesAction::View(FilesViewAction::ToggleShowBookmarks));
                }),
        )
        .item(
            action_item("show-cloud", s.section_cloud, FilesAction::View(FilesViewAction::ToggleCloud))
                .checked(state.show_cloud),
        )
        .item(
            MacMenuItem::new("show-locations", s.section_locations)
                .checked(state.show_locations_section)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.show_locations_section = !st.show_locations_section;
                    st.dispatch(FilesAction::View(FilesViewAction::ToggleShowLocations));
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("confirm-eject", s.sb_menu_confirm_eject)
                .checked(state.confirm_eject_disk)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.confirm_eject_disk = !st.confirm_eject_disk;
                    st.dispatch(FilesAction::View(FilesViewAction::ToggleConfirmEjectDisk));
                }),
        )
        .separator()
        .header(s.sb_menu_sidebar_position)
        .item(
            MacMenuItem::new("pos-left", s.sb_menu_pos_left)
                .checked(!state.sidebar_on_right)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sidebar_on_right = false;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSidebarOnRight(false)));
                }),
        )
        .item(
            MacMenuItem::new("pos-right", s.sb_menu_pos_right)
                .checked(state.sidebar_on_right)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sidebar_on_right = true;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSidebarOnRight(true)));
                }),
        )
}

fn build_new_item_menu(state: &NanoFilesState, pane: usize, s: &FilesStrings) -> MacMenu {
    let mut menu = MacMenu::new()
        .key("nanofiles-new-item-menu")
        .item_key_prefix("nf-new")
        .item(
            MacMenuItem::new("folder", s.cmd_new_folder)
                .icon(&MacIcon::FOLDER)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenNewFolder(pane)));
                }),
        );

    if !state.new_file_templates.is_empty() {
        menu = menu.separator();
        for (idx, tpl) in state.new_file_templates.iter().enumerate() {
            let ext = tpl.extension.trim().trim_start_matches('.').to_owned();
            let title = if ext.is_empty() {
                tpl.label.clone()
            } else {
                format!("{} (.{ext})", tpl.label)
            };
            let label = tpl.label.clone();
            menu = menu.item(
                MacMenuItem::new(format!("tpl-{idx}"), title)
                    .icon(&MacIcon::DOC)
                    .on_select(move |st: &mut NanoFilesState| {
                        st.open_toolbar_menu = None;
                        st.dispatch(FilesAction::FileOp(FilesFileOpAction::CreateNewFile {
                            pane,
                            label: label.clone(),
                            extension: ext.clone(),
                        }));
                    }),
            );
        }
    }

    menu
}

fn build_sort_menu(state: &NanoFilesState, s: &FilesStrings) -> MacMenu {
    let dir = state.sort_dir;
    let field = state.sort_field;
    MacMenu::new()
        .key("nanofiles-sort-menu")
        .item_key_prefix("nf-sort")
        .header(s.sort_by)
        .item(
            MacMenuItem::new("name", s.col_name)
                .checked(field == FilesSortField::Name)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sort_field = FilesSortField::Name;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSort(FilesSortField::Name, dir)));
                }),
        )
        .item(
            MacMenuItem::new("modified", s.col_modified)
                .checked(field == FilesSortField::Modified)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sort_field = FilesSortField::Modified;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSort(FilesSortField::Modified, dir)));
                }),
        )
        .item(
            MacMenuItem::new("size", s.col_size)
                .checked(field == FilesSortField::Size)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sort_field = FilesSortField::Size;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSort(FilesSortField::Size, dir)));
                }),
        )
        .item(
            MacMenuItem::new("kind", s.col_kind)
                .checked(field == FilesSortField::Kind)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sort_field = FilesSortField::Kind;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSort(FilesSortField::Kind, dir)));
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("asc", s.sort_ascending)
                .checked(dir == FilesSortDir::Asc)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sort_dir = FilesSortDir::Asc;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSort(field, FilesSortDir::Asc)));
                }),
        )
        .item(
            MacMenuItem::new("desc", s.sort_descending)
                .checked(dir == FilesSortDir::Desc)
                .on_select(move |st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.sort_dir = FilesSortDir::Desc;
                    st.dispatch(FilesAction::View(FilesViewAction::SetSort(field, FilesSortDir::Desc)));
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("folders-first", s.sort_folders_first)
                .checked(state.folders_first)
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = None;
                    st.folders_first = !st.folders_first;
                    st.dispatch(FilesAction::View(FilesViewAction::ToggleFoldersFirst));
                }),
        )
}

fn build_path_menu(state: &NanoFilesState, pane: usize) -> MacMenu {
    let mut menu = MacMenu::new()
        .key("nanofiles-path-menu")
        .item_key_prefix("nf-path");
    if let Some(tab) = state.active_tab() {
        for (index, crumb) in tab.breadcrumbs.iter().enumerate() {
            let path = crumb.path.clone();
            menu = menu.item(
                MacMenuItem::new(index.to_string(), &crumb.label)
                    .icon(if crumb.is_archive_root {
                        &MacIcon::ARCHIVE_BOX
                    } else {
                        &MacIcon::FOLDER
                    })
                    .checked(index + 1 == tab.breadcrumbs.len())
                    .on_select(move |st: &mut NanoFilesState| {
                        st.dismiss_popups();
                        st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(pane, path.clone())));
                    }),
            );
        }
    }
    menu
}

fn action_item(id: &str, label: &str, action: FilesAction) -> MacMenuItem {
    MacMenuItem::new(id, label).on_select(move |st: &mut NanoFilesState| {
        st.dismiss_popups();
        st.dispatch(action.clone());
    })
}

fn build_filter_menu(state: &NanoFilesState, s: &FilesStrings) -> MacMenu {
    let current = state.active_tab().map_or(FilesFilter::All, |t| t.filter);
    let mut menu = MacMenu::new()
        .key("nanofiles-filter-menu")
        .item_key_prefix("nf-filter");
    for (id, label, filter) in [
        ("all", s.clear_filter, FilesFilter::All),
        ("folders", s.folders_only, FilesFilter::Folders),
        ("files", s.files_only, FilesFilter::Files),
    ] {
        menu = menu.item(
            action_item(id, label, FilesAction::Nav(FilesNavAction::SetFilter(filter))).checked(current == filter),
        );
    }
    menu
}

fn build_actions_menu(state: &NanoFilesState, pane: usize, s: &FilesStrings) -> MacMenu {
    let empty = state.active_tab().is_none_or(|t| t.entries.is_empty());
    MacMenu::new()
        .key("nanofiles-actions-menu")
        .item_key_prefix("nf-act")
        .item(action_item("window", s.new_window, FilesAction::Window(FilesWindowAction::NewWindow))
            .icon(&MacIcon::PLUS).shortcut("Ctrl+N"))
        .item(
            action_item("terminal", s.open_terminal, FilesAction::FileOp(FilesFileOpAction::OpenTerminal(pane)))
                .icon(&MacIcon::TERMINAL),
        )
        .item(
            action_item("prefs", s.sb_menu_open_settings, FilesAction::Window(FilesWindowAction::OpenSettings))
                .icon(&MacIcon::GEAR),
        )
        .separator()
        .item(
            MacMenuItem::new("filter", s.filters)
                .icon(&MacIcon::SLIDERS_HORIZONTAL)
                .checked(
                    state
                        .active_tab()
                        .is_some_and(|t| t.filter != FilesFilter::All),
                )
                .on_select(|st: &mut NanoFilesState| {
                    st.open_toolbar_menu = Some(FilesToolbarMenu::Filter)
                }),
        )
        .item(
            action_item("select", s.select_all, FilesAction::Selection(FilesSelectionAction::SelectAll(pane)))
                .shortcut("Ctrl+A")
                .disabled(empty),
        )
        .item(
            action_item(
                "invert",
                s.invert_selection,
                FilesAction::Selection(FilesSelectionAction::InvertSelection(pane)),
            )
            .disabled(empty),
        )
        .separator()
        .item(
            action_item("hidden", s.show_hidden, FilesAction::View(FilesViewAction::ToggleHiddenFiles))
                .checked(state.show_hidden_files),
        )
        .item(
            action_item(
                "extensions",
                s.show_extensions,
                FilesAction::View(FilesViewAction::ToggleExtensions),
            )
            .checked(state.show_extensions),
        )
        .item(
            action_item(
                "checkboxes",
                s.item_checkboxes,
                FilesAction::View(FilesViewAction::ToggleCheckboxes),
            )
            .checked(state.item_checkboxes),
        )
        .item(
            action_item("compact", s.compact_view, FilesAction::View(FilesViewAction::ToggleCompactRows))
                .checked(state.compact_rows),
        )
}

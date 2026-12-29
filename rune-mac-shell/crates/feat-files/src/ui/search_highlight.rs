//! Module 2 (`SR`) UI helpers: search filename match highlighting, search result sublines
//! (parent directory + content match snippet), sidebar Smart Folders section, keyboard
//! navigation/Type-Ahead dispatch, and Search Bar / Command Palette event wiring.

use std::time::Instant;

use macos_kit::MacTheme;
use macos_kit::chrome::{MacSidebarItem, MacSidebarSection, SidebarRowDensity};
use macos_kit::icons::MacIcon;
use rune::{Color, El, KeyEvent, TextStyle, el, icon, row, text};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::action::{
    FilesAction, FilesFileOpAction, FilesNavAction, FilesSelectionAction, FilesTabAction,
    FilesViewAction,
};
use super::content_grid::grid_columns_for_zoom;
use super::content_list::list_row_height_for_tab;
use super::keyboard_nav::{
    FilesKeyboardNavIntent, compute_next_cursor_index, compute_tab_switch_index,
    digit_to_tab_index, find_type_ahead_index, resolve_files_nav_key,
};
use super::model::{FilesDialogState, FilesEntryItem, FilesSidebarSectionKind, FilesViewMode};
use super::palette::{
    FilesPaletteCategory, FilesPaletteEntry, FilesPaletteEvent, FilesPaletteMode,
    FilesPalettePayload, PALETTE_MAX_VISIBLE_ITEMS, rank_palette_entries_for_mode,
};
use super::search_bar::FilesSearchBarEvent;
use super::state::NanoFilesState;

/// Renders a filename with matched UTF-8 byte spans highlighted cleanly inside pill segments.
pub(super) fn build_highlighted_name(
    display_name: &str,
    match_spans: &[(usize, usize)],
    base_style: TextStyle,
    base_fg: Color,
    match_fg: Color,
    match_bg: Color,
) -> El {
    let valid_spans = clamp_valid_spans(display_name, match_spans);
    if valid_spans.is_empty() {
        return text(display_name)
            .font(base_style)
            .color(base_fg)
            .truncate()
            .grow(1.0)
            .shrink();
    }

    let match_style = TextStyle::new(base_style.size, 650.0);
    let mut line = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .gap(0.0);
    let mut cursor = 0usize;

    for (start, end) in valid_spans {
        if start > cursor {
            line = line.child(
                text(&display_name[cursor..start])
                    .font(base_style)
                    .color(base_fg),
            );
        }
        line = line.child(
            row()
                .px(2.0)
                .radius(3.0)
                .fill(match_bg)
                .child(
                    text(&display_name[start..end])
                        .font(match_style)
                        .color(match_fg),
                ),
        );
        cursor = end;
    }
    if cursor < display_name.len() {
        line = line.child(
            text(&display_name[cursor..])
                .font(base_style)
                .color(base_fg)
                .truncate()
                .shrink(),
        );
    }
    line
}

fn clamp_valid_spans(text_val: &str, spans: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let len = text_val.len();
    let mut out = Vec::new();
    let mut last_end = 0usize;
    for &(raw_s, raw_e) in spans {
        let s = raw_s.min(len).max(last_end);
        let e = raw_e.min(len);
        if s < e && text_val.is_char_boundary(s) && text_val.is_char_boundary(e) {
            out.push((s, e));
            last_end = e;
        }
    }
    out
}

/// Builds the compact secondary subtitle shown under a search result entry:
/// parent folder location and optional full-text `content:` matched line snippet.
pub(super) fn build_search_result_subline(
    entry: &FilesEntryItem,
    active_selection: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    let has_parent = entry.parent_location.as_deref().is_some_and(|p| !p.is_empty());
    let has_snippet = entry.content_snippet.as_deref().is_some_and(|s| !s.is_empty());
    if !has_parent && !has_snippet {
        return None;
    }

    let palette = theme.palette();
    let path_fg = if active_selection {
        Color::WHITE.alpha(0.76)
    } else {
        palette.label_tertiary
    };
    let snippet_fg = if active_selection {
        Color::WHITE.alpha(0.95)
    } else {
        colors.search_match_fg
    };
    let snippet_bg = if active_selection {
        Color::WHITE.alpha(0.18)
    } else {
        colors.search_match_bg
    };

    let mut sub = row().w_full().min_w(0.0).gap(6.0).center_y();
    if let Some(parent) = entry.parent_location.as_deref().filter(|p| !p.is_empty()) {
        sub = sub.child(
            text(parent)
                .font(TextStyle::new(10.5, 430.0))
                .color(path_fg)
                .truncate()
                .shrink(),
        );
    }
    if let Some(snippet) = entry.content_snippet.as_deref().filter(|s| !s.is_empty()) {
        sub = sub.child(
            row()
                .px(5.0)
                .py(0.5)
                .radius(4.0)
                .fill(snippet_bg)
                .shrink()
                .min_w(0.0)
                .child(
                    text(snippet)
                        .font(TextStyle::new(10.0, 520.0))
                        .color(snippet_fg)
                        .truncate(),
                ),
        );
    }
    Some(sub)
}

/// Builds the sidebar "Smart Folders" section (`SR-P2-02`) when at least one smart folder exists.
pub(super) fn build_smart_folders_sidebar_section(
    state: &NanoFilesState,
    active_path: &str,
    first: bool,
    theme: &MacTheme,
) -> Option<MacSidebarSection> {
    if state.smart_folders.is_empty() {
        return None;
    }
    let s = files_strings(state.locale);
    let mut section = MacSidebarSection::new(s.section_smart_folders)
        .key("nanofiles-sec-smart-folders")
        .first_section(first)
        .reveal_chevron(false);

    for folder in &state.smart_folders {
        let activate_id = folder.id.clone();
        let remove_id = folder.id.clone();
        let uri = format!("nanofiles:smart/{}", folder.id);
        let selected = active_path.eq_ignore_ascii_case(&uri)
            || (state.search_active
                && !folder.query.is_empty()
                && state.search_query.eq_ignore_ascii_case(&folder.query));
        let remove_btn = el()
            .key(format!("nf-rm-smart-{}", folder.id))
            .role("button")
            .label(s.smart_folder_delete)
            .help(s.smart_folder_delete)
            .w(18.0)
            .h(18.0)
            .center()
            .hit()
            .on_press(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Nav(FilesNavAction::RemoveSmartFolder(
                    remove_id.clone(),
                )));
            })
            .child(icon(&MacIcon::XMARK, 10.0).a11y_hidden());

        let item = MacSidebarItem::new(format!("nanofiles-smart-{}", folder.id), &folder.name)
            .icon(&MacIcon::SPARKLES)
            .selected(selected)
            .density(SidebarRowDensity::Medium)
            .window_active(state.window_active)
            .trailing(remove_btn)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Nav(FilesNavAction::ActivateSmartFolder(
                    activate_id.clone(),
                )));
            });
        section = section.child(item.build(theme));
    }

    Some(section)
}

/// Routes a [`FilesSearchBarEvent`] emitted by `search_bar::build_search_bar`.
pub(super) fn handle_search_bar_event(state: &mut NanoFilesState, event: FilesSearchBarEvent) {
    match event {
        FilesSearchBarEvent::SetScope(scope) => {
            if let Some(tab) = state.active_tab_mut() {
                tab.search_scope = scope;
            }
            state.dispatch(FilesAction::Nav(FilesNavAction::SetSearchScope(scope)));
        }
        FilesSearchBarEvent::SetCategory(category) => {
            if let Some(tab) = state.active_tab_mut() {
                tab.search_category = category;
            }
            state.dispatch(FilesAction::Nav(FilesNavAction::SetSearchCategory(category)));
        }
        FilesSearchBarEvent::ToggleRegex => {
            if let Some(tab) = state.active_tab_mut() {
                tab.search_use_regex = !tab.search_use_regex;
            }
            state.dispatch(FilesAction::Nav(FilesNavAction::ToggleSearchRegex));
        }
        FilesSearchBarEvent::ToggleMatchCase => {
            if let Some(tab) = state.active_tab_mut() {
                tab.search_match_case = !tab.search_match_case;
            }
            state.dispatch(FilesAction::Nav(FilesNavAction::ToggleSearchMatchCase));
        }
        FilesSearchBarEvent::ToggleFilterMenu => {
            if let Some(tab) = state.active_tab_mut() {
                tab.search_filter_menu_open = !tab.search_filter_menu_open;
            }
            state.dispatch(FilesAction::View(FilesViewAction::ToggleSearchFilterMenu));
        }
        FilesSearchBarEvent::InsertQuickFilter(snippet) => {
            if let Some(tab) = state.active_tab_mut() {
                tab.search_filter_menu_open = false;
            }
            state.dispatch(FilesAction::Nav(FilesNavAction::InsertQuickFilter(snippet)));
        }
        FilesSearchBarEvent::RemoveToken(raw_fragment) => {
            state.dispatch(FilesAction::Nav(FilesNavAction::RemoveSearchToken(
                raw_fragment,
            )));
        }
        FilesSearchBarEvent::SaveSmartFolder => {
            let query = state.search_query.trim().to_owned();
            if !query.is_empty() {
                state.dialog = FilesDialogState::SaveSmartFolder {
                    name: query.clone(),
                    query,
                };
                state.sync_dialog_edits();
            }
        }
    }
}

/// Routes a [`FilesPaletteEvent`] emitted by `palette::build_palette_overlay`.
pub(super) fn handle_palette_event(state: &mut NanoFilesState, event: FilesPaletteEvent) {
    match event {
        FilesPaletteEvent::Close => {
            state.palette.close();
            state.dispatch(FilesAction::View(FilesViewAction::ClosePalette));
        }
        FilesPaletteEvent::SetMode(mode) => {
            state.palette.set_mode(mode);
        }
        FilesPaletteEvent::QueryChanged(query) => {
            state.palette.set_query(query);
        }
        FilesPaletteEvent::MoveSelection(delta) => {
            let visible = rank_palette_entries_for_mode(
                &state.palette.entries,
                state.palette.mode,
                &state.palette.query,
            )
            .len()
            .min(PALETTE_MAX_VISIBLE_ITEMS);
            state.palette.move_selection(delta, visible);
        }
        FilesPaletteEvent::SelectIndex(idx) => {
            state.palette.active_index = idx;
        }
        FilesPaletteEvent::ConfirmEntry(entry) => {
            state.palette.close();
            state.dispatch(FilesAction::View(FilesViewAction::ClosePalette));
            let pane = state.active_pane;
            match entry.payload {
                FilesPalettePayload::NavigatePath(path) => {
                    state.dispatch(FilesAction::Nav(FilesNavAction::Navigate(pane, path)));
                }
                FilesPalettePayload::ActivateSmartFolder(id) => {
                    state.dispatch(FilesAction::Nav(FilesNavAction::ActivateSmartFolder(id)));
                }
                FilesPalettePayload::SwitchTab { pane: p, tab_index } => {
                    state.dispatch(FilesAction::Tab(FilesTabAction::Switch(p, tab_index)));
                }
                FilesPalettePayload::RunCommand(cmd_id) => {
                    state.dispatch(FilesAction::Nav(FilesNavAction::RunPaletteCommand(cmd_id)));
                }
            }
        }
    }
}

/// Builds a pure-UI snapshot of Quick Location & Command Palette entries from `NanoFilesState`.
#[must_use]
pub fn build_default_palette_entries(state: &NanoFilesState) -> Vec<FilesPaletteEntry> {
    let s = files_strings(state.locale);
    let mut entries = Vec::new();

    for (idx, tab) in state.primary_pane.tabs.iter().enumerate() {
        entries.push(FilesPaletteEntry {
            id: format!("tab-{}", tab.id),
            title: tab.title.clone(),
            subtitle: tab.path.clone(),
            category_badge: s.palette_badge_tab.to_owned(),
            shortcut_hint: (idx < 9).then(|| format!("Ctrl+{}", idx + 1)),
            category: FilesPaletteCategory::OpenTab,
            payload: FilesPalettePayload::SwitchTab {
                pane: 0,
                tab_index: idx,
            },
        });
    }

    for folder in &state.smart_folders {
        entries.push(FilesPaletteEntry {
            id: format!("smart-{}", folder.id),
            title: folder.name.clone(),
            subtitle: folder.query.clone(),
            category_badge: s.palette_badge_smart.to_owned(),
            shortcut_hint: None,
            category: FilesPaletteCategory::SmartFolder,
            payload: FilesPalettePayload::ActivateSmartFolder(folder.id.clone()),
        });
    }

    for item in &state.sidebar_items {
        if item.section == FilesSidebarSectionKind::Bookmarks {
            entries.push(FilesPaletteEntry {
                id: format!("bm-{}", item.id),
                title: item.label.clone(),
                subtitle: item.path.clone(),
                category_badge: s.palette_badge_bookmark.to_owned(),
                shortcut_hint: None,
                category: FilesPaletteCategory::Bookmark,
                payload: FilesPalettePayload::NavigatePath(item.path.clone()),
            });
        }
    }

    for (idx, path) in state.quick_access.iter().enumerate() {
        let title = path
            .rsplit(['\\', '/'])
            .find(|seg| !seg.is_empty())
            .unwrap_or(path)
            .to_owned();
        entries.push(FilesPaletteEntry {
            id: format!("recent-{idx}"),
            title,
            subtitle: path.clone(),
            category_badge: s.palette_badge_recent.to_owned(),
            shortcut_hint: None,
            category: FilesPaletteCategory::Recent,
            payload: FilesPalettePayload::NavigatePath(path.clone()),
        });
    }

    append_standard_palette_commands(&mut entries, state.locale);
    entries
}

/// Appends the localized set of high-frequency NanoFiles commands for the Command Palette.
fn append_standard_palette_commands(entries: &mut Vec<FilesPaletteEntry>, locale: UiLocale) {
    let s: &FilesStrings = files_strings(locale);
    let specs: [(&str, &str, &str, Option<&str>); 15] = [
        ("tab.new", s.new_tab, "New Tab", Some("Ctrl+T")),
        ("window.new", s.new_window, "New Window", Some("Ctrl+N")),
        ("view.list", s.view_list, "List View", None),
        ("view.grid", s.view_grid, "Icon Grid View", None),
        ("view.columns", s.view_columns, "Miller Columns View", None),
        ("view.photos", s.view_photos, "Photos Wall View", None),
        ("sort.name", s.col_name, "Sort by Name", None),
        ("sort.modified", s.col_modified, "Sort by Date Modified", None),
        ("sort.size", s.col_size, "Sort by Size", None),
        ("nav.refresh", s.nav_refresh, "Refresh Active Folder", Some("F5")),
        ("view.toggle_preview", s.toggle_preview, "Toggle Preview Inspector", Some("Alt+P")),
        ("search.global", s.search_scope_this_pc, "Global Search Across This PC", Some("Ctrl+F")),
        ("file.new_folder", s.ctx_new_folder, "Create New Folder", None),
        ("folder.compare", s.ctx_compare_folders, "Compare Folders", None),
        ("remote.add", s.remote_add_server, "Connect to Remote Server", None),
    ];
    for (id, title, subtitle, shortcut) in specs {
        entries.push(FilesPaletteEntry {
            id: format!("cmd-{id}"),
            title: title.to_owned(),
            subtitle: subtitle.to_owned(),
            category_badge: s.palette_badge_command.to_owned(),
            shortcut_hint: shortcut.map(str::to_owned),
            category: FilesPaletteCategory::Command,
            payload: FilesPalettePayload::RunCommand(id.to_owned()),
        });
    }
    entries.push(FilesPaletteEntry {
        id: "cmd-window.settings".to_owned(),
        title: s.sb_menu_open_settings.to_owned(),
        subtitle: "Preferences".to_owned(),
        category_badge: s.palette_badge_command.to_owned(),
        shortcut_hint: None,
        category: FilesPaletteCategory::Command,
        payload: FilesPalettePayload::RunCommand("window.settings".to_owned()),
    });
}

/// Handles keyboard cursor navigation, tab switching, Enter/Alt+Enter, and Type-Ahead jump (`SR-P0-03`).
pub(super) fn handle_keyboard_nav_and_type_ahead(
    state: &mut NanoFilesState,
    ev: &KeyEvent,
    pane: usize,
) -> bool {
    if state.palette.open
        || state.context_menu.open
        || !matches!(state.dialog, FilesDialogState::None)
        || state.quick_look.visible
        || state.path_bar_editing
        || state.inline_rename_path.is_some()
    {
        return false;
    }

    let Some(intent) = resolve_files_nav_key(ev, state.view_mode) else {
        return false;
    };

    match intent {
        FilesKeyboardNavIntent::SwitchTabDelta(delta) => {
            let p = state.pane(pane);
            if let Some(next) = compute_tab_switch_index(p.active_tab, p.tabs.len(), delta) {
                state.dispatch(FilesAction::Tab(FilesTabAction::Switch(pane, next)));
                return true;
            }
            false
        }
        FilesKeyboardNavIntent::SwitchTabDigit(digit) => {
            let total = state.pane(pane).tabs.len();
            if let Some(next) = digit_to_tab_index(digit, total) {
                state.dispatch(FilesAction::Tab(FilesTabAction::Switch(pane, next)));
                return true;
            }
            false
        }
        FilesKeyboardNavIntent::ShowProperties => {
            let paths = selected_entry_paths(state);
            if paths.is_empty() {
                return false;
            }
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::ShowProperties(paths)));
            true
        }
        FilesKeyboardNavIntent::OpenSelected => {
            let Some(path) = active_focused_entry_path(state) else {
                return false;
            };
            state.dispatch(FilesAction::Nav(FilesNavAction::OpenEntry(pane, path)));
            true
        }
        FilesKeyboardNavIntent::MoveCursor {
            mv,
            extend_selection,
        } => {
            let (current, len, has_subline) = match state.pane(pane).current_tab() {
                Some(tab) if !tab.is_home => (
                    tab.focused_index.or_else(|| first_selected_index(tab)),
                    tab.entries.len(),
                    tab_has_search_subline(tab),
                ),
                _ => return false,
            };
            let rect_w = rune::Live::get(&state.content_viewport_rect)[2];
            let pane_w = if rect_w > 100.0 { rect_w } else { 680.0 };
            let cols = grid_columns_for_zoom(pane_w, state.grid_zoom_px);
            let row_h = list_row_height_for_tab(state.compact_rows, has_subline).max(1.0);
            let page_rows = match state.view_mode {
                FilesViewMode::Grid | FilesViewMode::Photos => {
                    (state.viewport_height / 124.0).floor().max(1.0) as usize
                }
                FilesViewMode::List | FilesViewMode::Columns => {
                    (state.viewport_height / row_h).floor().max(1.0) as usize
                }
            };
            let Some(next) =
                compute_next_cursor_index(current, len, state.view_mode, cols, page_rows, mv)
            else {
                return false;
            };
            select_and_scroll_index(state, pane, next, extend_selection);
            true
        }
        FilesKeyboardNavIntent::TypeAheadChar(ch) => {
            let is_home = state.pane(pane).current_tab().is_some_and(|t| t.is_home);
            if is_home {
                return false;
            }
            let current = state
                .pane(pane)
                .current_tab()
                .and_then(|t| t.focused_index.or_else(|| first_selected_index(t)));
            let query = state.type_ahead.push_char(ch, Instant::now()).to_owned();
            let anchor = (query.chars().count() == 1).then_some(current).flatten();
            let hit = state
                .pane(pane)
                .current_tab()
                .and_then(|tab| find_type_ahead_index(&tab.entries, &query, anchor));
            if let Some(idx) = hit {
                select_and_scroll_index(state, pane, idx, false);
                true
            } else {
                false
            }
        }
    }
}

/// Returns `true` when any entry in an active search tab displays a parent folder or content
/// snippet subline. Immediately returns `false` outside search mode to stay `O(1)` in normal List
/// browsing.
#[inline]
pub(super) fn tab_has_search_subline(tab: &super::model::FilesTabState) -> bool {
    if !tab.search_active {
        return false;
    }
    tab.entries
        .iter()
        .any(|e| e.parent_location.is_some() || e.content_snippet.is_some())
}

fn first_selected_index(tab: &super::model::FilesTabState) -> Option<usize> {
    let first_id = tab.selected_ids.first()?;
    tab.entries.iter().position(|e| &e.id == first_id)
}

fn active_focused_entry_path(state: &NanoFilesState) -> Option<String> {
    let tab = state.active_tab()?;
    if let Some(idx) = tab.focused_index
        && let Some(entry) = tab.entries.get(idx)
    {
        return Some(entry.path.clone());
    }
    let id = tab.selected_ids.first()?;
    tab.entries
        .iter()
        .find(|e| &e.id == id)
        .map(|e| e.path.clone())
}

fn selected_entry_paths(state: &NanoFilesState) -> Vec<String> {
    let Some(tab) = state.active_tab() else {
        return Vec::new();
    };
    let mut paths: Vec<String> = tab
        .entries
        .iter()
        .filter(|e| tab.selected_ids.iter().any(|id| id == &e.id))
        .map(|e| e.path.clone())
        .collect();
    if paths.is_empty()
        && let Some(idx) = tab.focused_index
        && let Some(entry) = tab.entries.get(idx)
    {
        paths.push(entry.path.clone());
    }
    paths
}

fn select_and_scroll_index(state: &mut NanoFilesState, pane: usize, index: usize, shift: bool) {
    state.keyboard_scroll_nonce = state.keyboard_scroll_nonce.wrapping_add(1).max(1);
    let nonce = state.keyboard_scroll_nonce;
    if let Some(tab) = state.pane_mut(pane).current_tab_mut() {
        tab.focused_index = Some(index);
        tab.pending_scroll_to = Some((nonce, index));
        if !shift
            && let Some(entry) = tab.entries.get(index)
        {
            tab.selected_ids = vec![entry.id.clone()];
        }
    }
    state.dispatch(FilesAction::Selection(FilesSelectionAction::SelectEntry {
        pane,
        index,
        ctrl: false,
        shift,
    }));
}

/// Opens the palette immediately with local state entries and notifies the host to enrich them.
pub(super) fn trigger_open_palette(state: &mut NanoFilesState, mode: FilesPaletteMode) {
    state.dismiss_popups();
    let entries = build_default_palette_entries(state);
    state.palette.open_with(mode, entries);
    state.dispatch(FilesAction::View(FilesViewAction::OpenPalette(mode)));
}

/// Computes `(scroll_key, centered_y, item_top, item_bottom, visible_h)` for scrolling an entry
/// into view across List, Grid, Columns, and Photos Wall modes.
pub(super) fn scroll_target_for_index(
    state: &NanoFilesState,
    pane_idx: usize,
    tab: &super::model::FilesTabState,
    index: usize,
    pane_w: f32,
    viewport_h: f32,
) -> (String, f32, f32, f32, f32) {
    let (key, row, stride, visible_h) = match state.view_mode {
        FilesViewMode::List => (
            format!("nanofiles-list-scroll-p{pane_idx}"),
            index,
            list_row_height_for_tab(state.compact_rows, tab_has_search_subline(tab)),
            (viewport_h - super::model::NANOFILES_LIST_HEADER_HEIGHT_DIP).max(1.0),
        ),
        FilesViewMode::Grid => {
            let (_, _, stride) = super::content_grid::grid_tile_metrics(state.grid_zoom_px);
            (
                format!("nanofiles-grid-scroll-p{pane_idx}"),
                index / super::content_grid::grid_columns_for_zoom(pane_w, state.grid_zoom_px),
                stride,
                viewport_h.max(1.0),
            )
        }
        FilesViewMode::Photos => (
            "nanofiles-photos-scroll".to_owned(),
            index / 3,
            state.photos_row_height + super::content_photos::PHOTOS_DEFAULT_GAP_DIP,
            viewport_h.max(1.0),
        ),
        FilesViewMode::Columns => {
            let active_col = tab
                .column_levels
                .iter()
                .position(|lvl| lvl.path.eq_ignore_ascii_case(&tab.path))
                .unwrap_or(0);
            (
                format!("nanofiles-col-p{pane_idx}-{active_col}"),
                index,
                super::content_columns::MILLER_ROW_STRIDE_DIP,
                viewport_h.max(1.0),
            )
        }
    };
    let item_top = row as f32 * stride;
    let item_bottom = item_top + stride;
    let centered = (item_top - (visible_h - stride) / 2.0).max(0.0);
    (key, centered, item_top, item_bottom, visible_h)
}

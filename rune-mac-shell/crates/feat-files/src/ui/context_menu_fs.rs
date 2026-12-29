//! Context menu extensions for Module 1 (FS): file color tag picker submenu and symlink commands.

use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuEntry, MacMenuItem};

use shell_ui::i18n::files::FilesStrings;

use super::action::{FilesAction, FilesFileOpAction};
use super::context_menu::dispatch_item_command;
use super::model::{FilesContextCommand, FilesContextMenuState};
use super::state::NanoFilesState;

/// Appends the macOS Finder-style "Tags" submenu and optional symlink commands to an item menu.
pub(super) fn append_fs_v2_item_menu_entries(
    mut menu: MacMenu,
    pane: usize,
    ctx: &FilesContextMenuState,
    state: &NanoFilesState,
    s: &FilesStrings,
) -> MacMenu {
    let single_path = ctx.target_paths.first().cloned().unwrap_or_default();
    let multi = ctx.target_paths.len() > 1;

    if !multi
        && !single_path.is_empty()
        && let Some(entry) = find_active_entry(state, pane, &single_path)
        && entry.link_target.is_some()
    {
        menu = menu.item(
            MacMenuItem::new("open-link-target", s.ctx_open_link_target)
                .icon(&MacIcon::ARROW_UP_RIGHT)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = None;
                    }
                })
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::OpenLinkTarget);
                }),
        );
    }

    if !ctx.from_shelf && !state.tag_defs.is_empty() && !ctx.target_paths.is_empty() {
        let tag_entries = build_tag_submenu_entries(pane, ctx, state);
        menu = menu.item(
            MacMenuItem::new("tags", s.ctx_tags)
                .icon(&MacIcon::STAR)
                .submenu_items(tag_entries)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = Some("tags");
                    }
                })
                .on_select(|st: &mut NanoFilesState| {
                    st.open_context_submenu = Some("tags");
                }),
        );
    }

    if !multi
        && !ctx.from_shelf
        && let Some(parent_dir) = active_local_parent_dir(state, pane)
    {
        let hint = (!single_path.is_empty()).then_some(single_path);
        menu = menu.item(
            MacMenuItem::new("create-symlink-item", s.ctx_create_symlink)
                .icon(&MacIcon::ARROW_UP_RIGHT)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = None;
                    }
                })
                .on_select(move |st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenCreateSymlink {
                        parent_dir: parent_dir.clone(),
                        target_hint: hint.clone(),
                    }));
                }),
        );
    }

    menu
}

/// Appends "Create Symbolic Link..." to the folder background context menu when in a local folder.
pub(super) fn append_background_symlink_menu_item(
    menu: MacMenu,
    pane: usize,
    state: &NanoFilesState,
    s: &FilesStrings,
) -> MacMenu {
    let Some(parent_dir) = active_local_parent_dir(state, pane) else {
        return menu;
    };
    menu.item(
        MacMenuItem::new("create-symlink-bg", s.ctx_create_symlink)
            .icon(&MacIcon::ARROW_UP_RIGHT)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenCreateSymlink {
                    parent_dir: parent_dir.clone(),
                    target_hint: None,
                }));
            }),
    )
}

fn build_tag_submenu_entries(
    pane: usize,
    ctx: &FilesContextMenuState,
    state: &NanoFilesState,
) -> Vec<MacMenuEntry> {
    let mut entries = Vec::with_capacity(state.tag_defs.len());
    for tag in &state.tag_defs {
        let is_checked = ctx.target_paths.iter().all(|path| {
            find_active_entry(state, pane, path)
                .is_some_and(|e| e.tag_ids.iter().any(|id| id.eq_ignore_ascii_case(&tag.id)))
        });
        let tag_id = tag.id.clone();
        entries.push(MacMenuEntry::Item(
            MacMenuItem::new(format!("tag-{}", tag.id), &tag.name)
                .checkable(true)
                .checked(is_checked)
                .on_select(move |st: &mut NanoFilesState| {
                    let paths = std::mem::take(&mut st.context_menu.target_paths);
                    st.dismiss_popups();
                    if !paths.is_empty() {
                        st.dispatch(FilesAction::FileOp(FilesFileOpAction::ToggleFileTag {
                            paths,
                            tag_id: tag_id.clone(),
                        }));
                    }
                }),
        ));
    }
    entries
}

fn find_active_entry<'a>(
    state: &'a NanoFilesState,
    pane: usize,
    path: &str,
) -> Option<&'a super::model::FilesEntryItem> {
    state
        .pane(pane)
        .current_tab()?
        .entries
        .iter()
        .find(|e| e.path.eq_ignore_ascii_case(path))
}

fn active_local_parent_dir(state: &NanoFilesState, pane: usize) -> Option<String> {
    let tab = state.pane(pane).current_tab()?;
    if tab.is_home || tab.is_archive_view {
        return None;
    }
    let path = tab.path.trim();
    if path.is_empty()
        || path.starts_with("nanofiles:")
        || path.starts_with("webdav://")
        || path.starts_with("ftp://")
        || path.starts_with("ftps://")
        || path.starts_with("sftp://")
        || path.starts_with("mtp://")
        || path.starts_with("search:")
    {
        return None;
    }
    Some(path.to_owned())
}

//! Context menu extensions for Module 1 (FS): file color tag picker submenu and symlink commands.

use std::path::Path;

use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuEntry, MacMenuItem};

use shell_files::win_shell::matching_commands_for_entry;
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
    let in_search_results = state.search_active
        || state
            .pane(pane)
            .current_tab()
            .is_some_and(|t| t.search_active)
        || find_active_entry(state, pane, &single_path)
            .is_some_and(|e| e.parent_location.is_some());

    if !multi && !ctx.from_shelf && !single_path.is_empty() && in_search_results {
        menu = menu.item(
            MacMenuItem::new("reveal-in-folder", s.ctx_reveal_in_folder)
                .icon(&MacIcon::FOLDER)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = None;
                    }
                })
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::RevealInFolder);
                }),
        );
    }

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

/// Appends Module 3 (`OP-P2-02`, `OP-P2-03`) context menu entries:
/// - Top-level pinned third-party Shell verbs
/// - Matching custom external commands (pinned top-level + "Custom Tools" submenu)
/// - "Compare Folders" when two folders or multiple local tabs are available
/// - "Send to Dynamic Island Shelf"
/// - "Pin to Top" / "Unpin from Top" submenu for third-party Shell items.
pub(super) fn append_op_v3_item_menu_entries(
    mut menu: MacMenu,
    pane: usize,
    ctx: &FilesContextMenuState,
    state: &NanoFilesState,
    s: &FilesStrings,
) -> MacMenu {
    // 1. Pinned third-party Shell verbs promoted directly to top-level.
    for entry in &ctx.pinned_shell_extensions {
        if entry.is_separator || !entry.enabled {
            continue;
        }
        if let Some(cmd_id) = entry.command_id {
            let label = entry.label.trim().to_owned();
            menu = menu.item(
                MacMenuItem::new(format!("pinned-shell-{cmd_id}"), label)
                    .icon(&MacIcon::STAR)
                    .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                        if hovered {
                            st.open_context_submenu = None;
                        }
                    })
                    .on_select(move |st: &mut NanoFilesState| {
                        st.dismiss_popups();
                        st.dispatch(FilesAction::FileOp(FilesFileOpAction::InvokeShellMenuCmd(
                            cmd_id,
                        )));
                    }),
            );
        }
    }

    // 2. Matching custom external tool commands (`OP-P2-03`).
    if ctx.target_paths.len() == 1
        && !state.custom_commands.is_empty()
        && let Some(target_path) = ctx.target_paths.first()
    {
        let is_dir = state.are_folders(&ctx.target_paths);
        let matched =
            matching_commands_for_entry(&state.custom_commands, Path::new(target_path), is_dir);
        let mut unpinned_entries = Vec::new();
        for cmd in matched {
            let cmd_id = cmd.id.clone();
            let target = target_path.clone();
            let item = MacMenuItem::new(format!("custom-cmd-{}", cmd.id), &cmd.label)
                .icon(&MacIcon::TERMINAL)
                .on_select(move |st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::FileOp(
                        FilesFileOpAction::InvokeCustomCommand {
                            command_id: cmd_id.clone(),
                            target_path: target.clone(),
                        },
                    ));
                });
            if cmd.pinned {
                menu = menu.item(item.on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = None;
                    }
                }));
            } else {
                unpinned_entries.push(MacMenuEntry::Item(item));
            }
        }
        if !unpinned_entries.is_empty() {
            menu = menu.item(
                MacMenuItem::new("custom-tools", s.ctx_custom_tools)
                    .icon(&MacIcon::SLIDERS_HORIZONTAL)
                    .submenu_items(unpinned_entries)
                    .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                        if hovered {
                            st.open_context_submenu = Some("custom-tools");
                        }
                    })
                    .on_select(|st: &mut NanoFilesState| {
                        st.open_context_submenu = Some("custom-tools");
                    }),
            );
        }
    }

    // 3. Compare Folders (2 selected folders or active dir vs second open tab).
    if let Some((left_dir, right_dir)) = resolve_compare_folder_pair(state, pane, ctx) {
        menu = menu.item(
            MacMenuItem::new("compare-folders", s.ctx_compare_folders)
                .icon(&MacIcon::SPLIT_PANES)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = None;
                    }
                })
                .on_select(move |st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::StartFolderCompare {
                        left_dir: left_dir.clone(),
                        right_dir: right_dir.clone(),
                    }));
                }),
        );
    }

    menu
}

/// Appends Module 3 trailing context-menu entries (Send to Dynamic Island Shelf and Pin/Unpin
/// third-party Shell verbs) below system extensions so core commands stay viewport-anchored.
pub(super) fn append_op_v3_footer_menu_entries(
    mut menu: MacMenu,
    ctx: &FilesContextMenuState,
    state: &NanoFilesState,
    s: &FilesStrings,
) -> MacMenu {
    // 4. Send to Dynamic Island Shelf (`OP-P2-03`).
    if !ctx.target_paths.is_empty() {
        let paths = ctx.target_paths.clone();
        menu = menu.item(
            MacMenuItem::new("sync-to-island", s.ctx_sync_to_island)
                .icon(&MacIcon::ARROW_UP_RIGHT)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = None;
                    }
                })
                .on_select(move |st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::SyncShelfToIsland(
                        paths.clone(),
                    )));
                }),
        );
    }

    // 5. Pin / Unpin third-party Shell menu verbs (`OP-P2-03`).
    let pinnable: Vec<(String, bool)> = ctx
        .pinned_shell_extensions
        .iter()
        .chain(ctx.shell_extensions.iter())
        .filter(|e| !e.is_separator && !e.label.trim().is_empty())
        .take(12)
        .map(|e| {
            let clean = e.label.split('\t').next().unwrap_or(&e.label).trim().to_owned();
            let is_pinned = state
                .pinned_shell_labels
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&clean));
            (clean, is_pinned)
        })
        .collect();
    if !pinnable.is_empty() {
        let pin_entries: Vec<MacMenuEntry> = pinnable
            .into_iter()
            .enumerate()
            .map(|(idx, (label, is_pinned))| {
                let action_label = if is_pinned {
                    format!("{} · {label}", s.ctx_unpin_from_top)
                } else {
                    format!("{} · {label}", s.ctx_pin_to_top)
                };
                MacMenuEntry::Item(
                    MacMenuItem::new(format!("pin-shell-{idx}"), action_label)
                        .checkable(true)
                        .checked(is_pinned)
                        .on_select(move |st: &mut NanoFilesState| {
                            st.dismiss_popups();
                            st.dispatch(FilesAction::FileOp(
                                FilesFileOpAction::TogglePinShellMenuItem(label.clone()),
                            ));
                        }),
                )
            })
            .collect();
        menu = menu.item(
            MacMenuItem::new("pin-shell-submenu", s.ctx_pin_to_top)
                .icon(&MacIcon::STAR)
                .submenu_items(pin_entries)
                .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                    if hovered {
                        st.open_context_submenu = Some("pin-shell-submenu");
                    }
                })
                .on_select(|st: &mut NanoFilesState| {
                    st.open_context_submenu = Some("pin-shell-submenu");
                }),
        );
    }

    menu
}

fn resolve_compare_folder_pair(
    state: &NanoFilesState,
    pane: usize,
    ctx: &FilesContextMenuState,
) -> Option<(String, String)> {
    if ctx.target_paths.len() == 2 && state.are_folders(&ctx.target_paths) {
        return Some((ctx.target_paths[0].clone(), ctx.target_paths[1].clone()));
    }
    let p = state.pane(pane);
    let left = active_local_parent_dir(state, pane)?;
    if ctx.target_paths.len() == 1 && state.are_folders(&ctx.target_paths) {
        let target = &ctx.target_paths[0];
        if !target.eq_ignore_ascii_case(&left) {
            return Some((left, target.clone()));
        }
    }
    for (idx, tab) in p.tabs.iter().enumerate() {
        if idx != p.active_tab
            && !tab.is_home
            && !tab.is_archive_view
            && !tab.path.trim().is_empty()
            && !tab.path.eq_ignore_ascii_case(&left)
        {
            return Some((left, tab.path.clone()));
        }
    }
    None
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

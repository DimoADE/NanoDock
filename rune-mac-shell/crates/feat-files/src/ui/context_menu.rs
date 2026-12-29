//! Right-click context menu overlay with dynamic item-count viewport clamping and Drop Shelf modes.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuEntry, MacMenuItem, MacMenuSeparator};
use rune::{El, Spring, Transition, el};

use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::action::{
    FilesAction, FilesFileOpAction, FilesNavAction, FilesShelfAction, FilesWindowAction,
};
use super::command_bar::{ICON_COPY, ICON_CUT, ICON_PASTE, ICON_RENAME};
use super::model::{FilesContextCommand, FilesContextMenuState, FilesShellMenuEntry};
use super::state::NanoFilesState;

const MENU_WIDTH_DIP: f32 = 248.0;
const MENU_ITEM_HEIGHT_DIP: f32 = 28.0;
const MENU_SEP_HEIGHT_DIP: f32 = macos_kit::tokens::MENU_SEPARATOR_SLOT_H_DIP;
const MENU_CHROME_PAD_DIP: f32 = 2.0 * macos_kit::tokens::MENU_PAD_Y_DIP;
pub(super) const MENU_EDGE_MARGIN_DIP: f32 = 8.0;

pub(super) fn menu_height(items: usize, separators: usize) -> f32 {
    items as f32 * MENU_ITEM_HEIGHT_DIP
        + separators as f32 * MENU_SEP_HEIGHT_DIP
        + MENU_CHROME_PAD_DIP
}

/// Computes a viewport-safe `(x, y)` origin so a menu of `(item_count, sep_count)` always fits
/// strictly inside `(win_w, win_h)` with `8 DIP` breathing margin on every edge.
pub(super) fn clamp_menu_origin(
    x_dip: f32,
    y_dip: f32,
    win_w: f32,
    win_h: f32,
    item_count: usize,
    sep_count: usize,
) -> (f32, f32) {
    let est_w = MENU_WIDTH_DIP;
    let est_h = menu_height(item_count, sep_count);
    let max_x = (win_w - est_w - MENU_EDGE_MARGIN_DIP).max(MENU_EDGE_MARGIN_DIP);
    let max_y = (win_h - est_h - MENU_EDGE_MARGIN_DIP).max(MENU_EDGE_MARGIN_DIP);
    (
        x_dip.clamp(MENU_EDGE_MARGIN_DIP, max_x),
        y_dip.clamp(MENU_EDGE_MARGIN_DIP, max_y),
    )
}

pub(super) fn positioned_menu(
    menu: MacMenu,
    origin: (f32, f32),
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
) -> El {
    let (x, y) = origin;
    let width = MENU_WIDTH_DIP.min((win_w - x - MENU_EDGE_MARGIN_DIP).max(1.0));
    let max_height = (win_h - y - MENU_EDGE_MARGIN_DIP).max(1.0);
    let content = menu
        .width(width)
        .min_width(width)
        .max_width(width)
        .max_height(max_height)
        .no_shadow_margin()
        .liquid_glass(true)
        .animated(false)
        .build(theme);
    el().absolute(x, y)
        .transition(Transition::none())
        .motion(Spring::NONE)
        .child(content)
}

/// Builds the anchored right-click context menu overlay when `state.context_menu.open` is true.
pub fn build_context_menu_overlay(
    state: &NanoFilesState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
) -> Option<El> {
    if !state.context_menu.open {
        return None;
    }
    let s = files_strings(state.locale);
    let ctx = &state.context_menu;
    let pane = state.active_pane;

    let base = MacMenu::new()
        .key("nanofiles-context-menu")
        .item_key_prefix("nf-ctx")
        .reserve_icon_gutter(true)
        .option_alt_held(state.option_alt_held);

    let (menu, item_count, sep_count) = if ctx.is_shelf_background {
        let has_items = !state.shelf_items.is_empty();
        (
            populate_shelf_background_menu(base, has_items, s),
            if has_items { 2 } else { 1 },
            0,
        )
    } else if ctx.is_background {
        (
            super::context_menu_fs::append_background_symlink_menu_item(
                populate_background_context_menu(base, pane, s),
                pane,
                state,
                s,
            ),
            6,
            2,
        )
    } else {
        // Windows supplies extension commands asynchronously. Keep the core rows anchored
        // under the pointer and let the extra rows scroll inside the remaining viewport.
        let menu = populate_item_context_menu(base, pane, ctx, state, s);
        let menu = append_system_extensions(menu, ctx, s);
        (
            super::context_menu_fs::append_op_v3_footer_menu_entries(menu, ctx, state, s),
            15,
            5,
        )
    };

    let origin = clamp_menu_origin(ctx.x_dip, ctx.y_dip, win_w, win_h, item_count, sep_count);

    Some(
        el().key("nanofiles-ctx-backdrop")
            .w_full()
            .h_full()
            .transition(Transition::none())
            .motion(Spring::NONE)
            .instant_changes()
            .on_background_press(|st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::CloseContextMenu));
            })
            .child(positioned_menu(menu, origin, win_w, win_h, theme)),
    )
}

fn populate_shelf_background_menu(menu: MacMenu, has_items: bool, s: &FilesStrings) -> MacMenu {
    let mut menu = menu.item(
        MacMenuItem::new("shelf-read-clipboard", s.ctx_shelf_read_clipboard)
            .icon(&ICON_PASTE)
            .on_select(|st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Shelf(FilesShelfAction::ReadClipboard));
            }),
    );
    if has_items {
        menu = menu.item(
            MacMenuItem::new("shelf-clear", s.ctx_shelf_clear)
                .icon(&MacIcon::TRASH)
                .destructive(true)
                .on_select(|st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::Shelf(FilesShelfAction::Clear));
                }),
        );
    }
    menu
}

fn populate_background_context_menu(menu: MacMenu, pane: usize, s: &FilesStrings) -> MacMenu {
    menu.item(
        MacMenuItem::new("refresh", s.nav_refresh)
            .icon(&MacIcon::REFRESH)
            .shortcut("F5")
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Nav(FilesNavAction::Refresh(pane)));
            }),
    )
    .item(
        MacMenuItem::new("new-folder", s.ctx_new_folder)
            .icon(&MacIcon::PLUS)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenNewFolder(pane)));
            }),
    )
    .item(
        MacMenuItem::new("paste", s.ctx_paste)
            .icon(&ICON_PASTE)
            .shortcut("Ctrl+V")
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::Paste(pane)));
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("terminal", s.ctx_open_terminal)
            .icon(&MacIcon::TERMINAL)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenTerminal(pane)));
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("settings", s.preferences)
            .icon(&MacIcon::GEAR)
            .on_select(|st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::Window(FilesWindowAction::OpenSettings));
            }),
    )
}

pub(super) fn dispatch_item_command(
    st: &mut NanoFilesState,
    pane: usize,
    command: FilesContextCommand,
) {
    let paths = std::mem::take(&mut st.context_menu.target_paths);
    st.dismiss_popups();
    if !paths.is_empty() {
        st.dispatch(FilesAction::FileOp(FilesFileOpAction::ContextCommand {
            pane,
            paths,
            command,
        }));
    }
}

fn close_context_submenu(st: &mut NanoFilesState, hovered: bool, _: &mut rune::Tx) {
    if hovered {
        st.open_context_submenu = None;
    }
}

fn build_open_with_submenu_entries(
    ctx: &FilesContextMenuState,
    single_path: &str,
    s: &FilesStrings,
) -> Vec<MacMenuEntry> {
    let mut entries = Vec::new();
    for (idx, app) in ctx.open_with_apps.iter().enumerate() {
        let p = single_path.to_owned();
        let id = app.id.clone();
        let mut item = MacMenuItem::new(format!("open-with-app-{idx}"), &app.name).on_select(
            move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenWithApp {
                    path: p.clone(),
                    app_id: id.clone(),
                }));
            },
        );
        item = match &app.icon {
            Some(px) => item.icon_pixels(px.clone()),
            None => item.icon(&MacIcon::APP_GRID),
        };
        entries.push(MacMenuEntry::Item(item));
    }
    if !entries.is_empty() {
        entries.push(MacMenuEntry::Separator(MacMenuSeparator));
    }
    let p_dialog = single_path.to_owned();
    entries.push(MacMenuEntry::Item(
        MacMenuItem::new("open-with-other", s.ctx_open_with_other)
            .icon(&MacIcon::SLIDERS_HORIZONTAL)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpenWith(p_dialog.clone())));
            }),
    ));
    entries
}

fn group_submenu(menu: MacMenu, state: &NanoFilesState, s: &FilesStrings) -> MacMenu {
    let mut items = Vec::new();
    for group in &state.custom_sidebar_groups {
        let id = group.id.clone();
        items.push(MacMenuEntry::Item(
            MacMenuItem::new(&id, &group.title).icon(&MacIcon::FOLDER)
                .on_select(move |st: &mut NanoFilesState| {
                    let paths = std::mem::take(&mut st.context_menu.target_paths);
                    st.dismiss_popups();
                    st.dispatch(FilesAction::Nav(FilesNavAction::PinFolders { group: id.clone(), paths }));
                }),
        ));
    }
    items.push(MacMenuEntry::Item(
        MacMenuItem::new("create", s.sb_menu_add_group).icon(&MacIcon::PLUS)
            .on_select(|st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dialog = super::model::FilesDialogState::AddSidebarGroup {
                    name: String::new(),
                    paths: std::mem::take(&mut st.context_menu.target_paths),
                };
                st.sync_dialog_edits();
            }),
    ));
    menu.item(MacMenuItem::new("pin", s.pin_to_group).icon(&MacIcon::FOLDER)
        .submenu_items(items)
        .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
            if hovered { st.open_context_submenu = Some("pin"); }
        })
        .on_select(|st: &mut NanoFilesState| {
            st.open_context_submenu = Some("pin");
        }))
}

fn populate_item_context_menu(
    menu: MacMenu,
    pane: usize,
    ctx: &FilesContextMenuState,
    state: &NanoFilesState,
    s: &FilesStrings,
) -> MacMenu {
    let single_path = ctx.target_paths.first().cloned().unwrap_or_default();
    let multi = ctx.target_paths.len() > 1;
    let is_folder = state.are_folders(&ctx.target_paths);
    let can_open_with = !multi && !is_folder && !single_path.is_empty();
    let p_open = single_path.clone();
    let p_remove_shelf = single_path.clone();

    let shelf_item = if ctx.from_shelf {
        MacMenuItem::new("remove-shelf", s.ctx_remove_from_shelf)
            .icon(&MacIcon::XMARK)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                if !p_remove_shelf.is_empty() {
                    st.dispatch(FilesAction::Shelf(FilesShelfAction::Remove(p_remove_shelf.clone())));
                }
            })
    } else {
        MacMenuItem::new("add-shelf", s.ctx_add_to_shelf)
            .icon(&MacIcon::PLUS)
            .disabled(!state.show_drop_shelf)
            .on_select(|st: &mut NanoFilesState| {
                let paths = std::mem::take(&mut st.context_menu.target_paths);
                st.dismiss_popups();
                if !paths.is_empty() {
                    st.dispatch(FilesAction::Shelf(FilesShelfAction::DropPaths(paths)));
                }
            })
    };

    let shelf_item = shelf_item.on_hover_change(close_context_submenu);
    let mut open_with_item = MacMenuItem::new("open-with", s.ctx_open_with)
        .icon(&MacIcon::APP_GRID)
        .disabled(!can_open_with);
    if can_open_with {
        open_with_item = open_with_item
            .submenu_items(build_open_with_submenu_entries(ctx, &single_path, s))
            .on_hover_change(|st: &mut NanoFilesState, hovered, _| {
                if hovered {
                    st.open_context_submenu = Some("open-with");
                }
            })
            .on_select(|st: &mut NanoFilesState| {
                st.open_context_submenu = Some("open-with");
            });
    }

    let menu = menu
        .open_submenu(state.open_context_submenu)
        .item(
            MacMenuItem::new("open", s.ctx_open)
                .icon(&MacIcon::FOLDER)
                .on_hover_change(close_context_submenu)
                .on_select(move |st: &mut NanoFilesState| {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::Nav(FilesNavAction::OpenEntry(pane, p_open.clone())));
                }),
        )
        .item(open_with_item)
        .item(
            MacMenuItem::new("quick-look", s.ctx_quick_look)
                .icon(&MacIcon::EYE)
                .shortcut("Space")
                .on_hover_change(close_context_submenu)
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::QuickLook);
                }),
        )
        .separator()
        .item(shelf_item);
    let menu = if is_folder {
        group_submenu(menu, state, s)
    } else {
        menu
    };
    let menu =
        super::context_menu_fs::append_fs_v2_item_menu_entries(menu, pane, ctx, state, s);
    let menu =
        super::context_menu_fs::append_op_v3_item_menu_entries(menu, pane, ctx, state, s);
    let single_lower = single_path.to_ascii_lowercase();
    let is_archive_target = !multi
        && !is_folder
        && [
            ".zip", ".zipx", ".cbz", ".7z", ".cb7", ".rar", ".cbr", ".tar", ".tgz", ".gz",
            ".txz", ".xz", ".tzst", ".zst", ".tbz2", ".bz2",
        ]
        .iter()
        .any(|ext| single_lower.ends_with(ext));
    append_item_edit_and_file_commands(
        menu,
        pane,
        multi,
        is_folder && !ctx.from_shelf,
        is_archive_target,
        state.archive_enabled,
        state.locale,
        s,
    )
}

fn append_nanoarchive_menu_items(
    mut menu: MacMenu,
    pane: usize,
    is_archive_target: bool,
    archive_enabled: bool,
    locale: shell_ui::UiLocale,
) -> MacMenu {
    if !archive_enabled {
        return menu;
    }
    let arch = shell_ui::i18n::archive::archive_strings(locale);
    menu = menu.separator();
    if is_archive_target {
        menu.item(
            MacMenuItem::new("na-smart-extract", arch.smart_extract)
                .icon(&MacIcon::ARCHIVE_EXTRACT)
                .on_hover_change(close_context_submenu)
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::ExtractSmart);
                }),
        )
        .item(
            MacMenuItem::new("na-quick-extract", arch.quick_extract)
                .icon(&MacIcon::DOWNLOAD_CIRCLE)
                .on_hover_change(close_context_submenu)
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::ExtractQuick);
                }),
        )
    } else {
        menu.item(
            MacMenuItem::new("na-quick-compress", arch.quick_compress)
                .icon(&MacIcon::ARCHIVE_COMPRESS)
                .on_hover_change(close_context_submenu)
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::Compress);
                }),
        )
        .item(
            MacMenuItem::new("na-smart-compress", arch.smart_compress)
                .icon(&MacIcon::ARCHIVE_BOX)
                .on_hover_change(close_context_submenu)
                .on_select(move |st: &mut NanoFilesState| {
                    dispatch_item_command(st, pane, FilesContextCommand::CompressWizard);
                }),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn append_item_edit_and_file_commands(
    menu: MacMenu,
    pane: usize,
    multi: bool,
    paste_into_folder: bool,
    is_archive_target: bool,
    archive_enabled: bool,
    locale: shell_ui::UiLocale,
    s: &FilesStrings,
) -> MacMenu {
    let menu = menu.separator()
    .item(
        MacMenuItem::new("copy", s.ctx_copy)
            .on_hover_change(close_context_submenu)
            .icon(&ICON_COPY)
            .shortcut("Ctrl+C")
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::Copy);
            }),
    )
    .item(
        MacMenuItem::new("copy-path", s.ctx_copy_path)
            .on_hover_change(close_context_submenu)
            .icon(&ICON_COPY)
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::CopyPath);
            }),
    )
    .item(
        MacMenuItem::new("cut", s.ctx_cut)
            .icon(&ICON_CUT)
            .shortcut("Ctrl+X")
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::Cut);
            }),
    )
    .item(
        MacMenuItem::new("paste", s.ctx_paste)
            .icon(&ICON_PASTE)
            .shortcut("Ctrl+V")
            .on_select(move |st: &mut NanoFilesState| {
                if !multi && paste_into_folder {
                    dispatch_item_command(st, pane, FilesContextCommand::Paste);
                } else {
                    st.dismiss_popups();
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::Paste(pane)));
                }
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("rename", s.ctx_rename)
            .icon(&ICON_RENAME)
            .shortcut("F2")
            .disabled(multi)
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::Rename);
            }),
    )
    .item(
        MacMenuItem::new("batch-rename", s.ctx_batch_rename)
            .icon(&MacIcon::SLIDERS_HORIZONTAL)
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::BatchRename);
            }),
    );
    let menu =
        append_nanoarchive_menu_items(menu, pane, is_archive_target, archive_enabled, locale);
    menu.separator()
    .item(
        MacMenuItem::new("terminal", s.ctx_open_terminal)
            .icon(&MacIcon::TERMINAL)
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::Terminal);
            }),
    )
    .item(
        MacMenuItem::new("properties", s.ctx_properties)
            .icon(&MacIcon::INFO_CIRCLE)
            .on_select(|st: &mut NanoFilesState| {
                let paths = std::mem::take(&mut st.context_menu.target_paths);
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::ShowProperties(paths)));
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("trash", s.ctx_move_to_trash)
            .icon(&MacIcon::TRASH)
            .destructive(true)
            .shortcut("Del")
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::Delete { permanent: false });
            }),
    )
    .item(
        MacMenuItem::new("delete-perm", s.ctx_delete_permanently)
            .icon(&MacIcon::TRASH)
            .destructive(true)
            .shortcut("Shift+Del")
            .on_select(move |st: &mut NanoFilesState| {
                dispatch_item_command(st, pane, FilesContextCommand::Delete { permanent: true });
            }),
    )
}

const SHELL_SUBMENU_IDS: [&str; 32] = [
    "shell-sub-0",
    "shell-sub-1",
    "shell-sub-2",
    "shell-sub-3",
    "shell-sub-4",
    "shell-sub-5",
    "shell-sub-6",
    "shell-sub-7",
    "shell-sub-8",
    "shell-sub-9",
    "shell-sub-10",
    "shell-sub-11",
    "shell-sub-12",
    "shell-sub-13",
    "shell-sub-14",
    "shell-sub-15",
    "shell-sub-16",
    "shell-sub-17",
    "shell-sub-18",
    "shell-sub-19",
    "shell-sub-20",
    "shell-sub-21",
    "shell-sub-22",
    "shell-sub-23",
    "shell-sub-24",
    "shell-sub-25",
    "shell-sub-26",
    "shell-sub-27",
    "shell-sub-28",
    "shell-sub-29",
    "shell-sub-30",
    "shell-sub-31",
];

fn make_shell_cmd_item(item_id: String, label: &str, cmd_id: u32, enabled: bool) -> MacMenuItem {
    let (caption, shortcut) = label.split_once('\t').unwrap_or((label, ""));
    let mut item = MacMenuItem::new(item_id, caption.trim())
        .icon(&MacIcon::APP_GRID)
        .disabled(!enabled);
    if !shortcut.trim().is_empty() {
        item = item.shortcut(shortcut.trim());
    }
    item.on_hover_change(close_context_submenu)
        .on_select(move |st: &mut NanoFilesState| {
            st.dismiss_popups();
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::InvokeShellMenuCmd(cmd_id)));
        })
}

fn build_shell_submenu_entries(
    children: &[FilesShellMenuEntry],
    prefix: &str,
    out: &mut Vec<MacMenuEntry>,
) {
    for child in children {
        if child.is_separator {
            if matches!(out.last(), Some(MacMenuEntry::Item(_))) {
                out.push(MacMenuEntry::Separator(MacMenuSeparator));
            }
            continue;
        }
        if !child.children.is_empty() {
            let next_prefix = if prefix.is_empty() {
                child.label.trim().to_owned()
            } else {
                format!("{prefix} › {}", child.label.trim())
            };
            build_shell_submenu_entries(&child.children, &next_prefix, out);
            continue;
        }
        let Some(cmd_id) = child.command_id else {
            continue;
        };
        let (raw_caption, shortcut) = child.label.split_once('\t').unwrap_or((&child.label, ""));
        let caption = if prefix.is_empty() {
            raw_caption.trim().to_owned()
        } else {
            format!("{prefix} › {}", raw_caption.trim())
        };
        let mut item = MacMenuItem::new(format!("shell-cmd-{cmd_id}"), caption)
            .icon(&MacIcon::APP_GRID)
            .disabled(!child.enabled);
        if !shortcut.trim().is_empty() {
            item = item.shortcut(shortcut.trim());
        }
        out.push(MacMenuEntry::Item(item.on_select(
            move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::InvokeShellMenuCmd(cmd_id)));
            },
        )));
    }
    while matches!(out.last(), Some(MacMenuEntry::Separator(_))) {
        out.pop();
    }
}

fn append_flattened_shell_children(
    mut menu: MacMenu,
    parent_label: &str,
    children: &[FilesShellMenuEntry],
) -> MacMenu {
    for child in children {
        if child.is_separator {
            continue;
        }
        let full_label = format!("{} › {}", parent_label.trim(), child.label.trim());
        if !child.children.is_empty() {
            menu = append_flattened_shell_children(menu, &full_label, &child.children);
        } else if let Some(cmd_id) = child.command_id {
            menu = menu.item(make_shell_cmd_item(
                format!("shell-{cmd_id}"),
                &full_label,
                cmd_id,
                child.enabled,
            ));
        }
    }
    menu
}

fn append_system_extensions(
    mut menu: MacMenu,
    ctx: &FilesContextMenuState,
    s: &FilesStrings,
) -> MacMenu {
    if !ctx.shell_extensions.is_empty() {
        menu = menu.separator().header(s.ctx_system_extensions);
        let mut sub_slot = 0usize;
        let mut has_emitted_row = false;
        let mut pending_sep = false;

        for entry in &ctx.shell_extensions {
            if entry.is_separator {
                if has_emitted_row {
                    pending_sep = true;
                }
                continue;
            }
            if !entry.children.is_empty() {
                let mut sub_entries = Vec::new();
                build_shell_submenu_entries(&entry.children, "", &mut sub_entries);
                if sub_entries.is_empty() {
                    continue;
                }
                if pending_sep {
                    menu = menu.separator();
                    pending_sep = false;
                }
                if let Some(&sub_id) = SHELL_SUBMENU_IDS.get(sub_slot) {
                    sub_slot += 1;
                    menu = menu.item(
                        MacMenuItem::new(sub_id, entry.label.trim())
                            .icon(&MacIcon::APP_GRID)
                            .disabled(!entry.enabled)
                            .submenu_items(sub_entries)
                            .on_hover_change(move |st: &mut NanoFilesState, hovered, _| {
                                if hovered {
                                    st.open_context_submenu = Some(sub_id);
                                }
                            })
                            .on_select(move |st: &mut NanoFilesState| {
                                st.open_context_submenu = Some(sub_id);
                            }),
                    );
                } else {
                    menu = append_flattened_shell_children(menu, &entry.label, &entry.children);
                }
                has_emitted_row = true;
            } else if let Some(cmd_id) = entry.command_id {
                if pending_sep {
                    menu = menu.separator();
                    pending_sep = false;
                }
                menu = menu.item(make_shell_cmd_item(
                    format!("shell-{cmd_id}"),
                    &entry.label,
                    cmd_id,
                    entry.enabled,
                ));
                has_emitted_row = true;
            }
        }
    } else if !ctx.extra_shell_items.is_empty() {
        menu = menu.separator().header(s.ctx_system_extensions);
        for (cmd_id, label) in &ctx.extra_shell_items {
            menu = menu.item(make_shell_cmd_item(
                format!("shell-{cmd_id}"),
                label,
                *cmd_id,
                true,
            ));
        }
    }

    append_native_context_menu_item(menu, ctx, s)
}

fn append_native_context_menu_item(
    menu: MacMenu,
    ctx: &FilesContextMenuState,
    s: &FilesStrings,
) -> MacMenu {
    let single_path = ctx.target_paths.first().cloned().unwrap_or_default();
    let multi = ctx.target_paths.len() > 1;
    let menu_x = ctx.x_dip;
    let menu_y = ctx.y_dip;
    menu.separator().item(
        MacMenuItem::new("native-shell-menu", s.ctx_show_native_menu)
            .icon(&MacIcon::ELLIPSIS_CIRCLE)
            .disabled(multi || single_path.is_empty())
            .on_hover_change(close_context_submenu)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                if !single_path.is_empty() {
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::ShowNativeContextMenu {
                        path: single_path.clone(),
                        x_dip: menu_x,
                        y_dip: menu_y,
                    }));
                }
            }),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rune::{Env, Runtime};

    use super::*;
    use crate::ui::{NANOFILES_MIN_SIZE, files_view};

    #[test]
    fn shell_extensions_keep_core_commands_anchored_and_act_on_the_shelf_target() {
        let (w, h) = NANOFILES_MIN_SIZE;
        let target = r"C:\Other\report.md";
        let commands = Arc::new(Mutex::new(Vec::new()));
        let sink = commands.clone();
        let mut state = NanoFilesState::sample_state(false, false, false);
        state.on_action = Some(Arc::new(move |action| sink.lock().unwrap().push(action)));
        let mut rt = Runtime::new(state, files_view, (w, h), Env::new(false, 1.0));
        rt.frame(0.0);
        rt.update(|state, _| {
            state.context_menu = FilesContextMenuState {
                open: true,
                x_dip: w - 1.0,
                y_dip: h - 1.0,
                target_paths: vec![target.into()],
                from_shelf: true,
                ..Default::default()
            };
        });
        rt.frame(1.0 / 60.0);
        let (before, opacity) = rt.presented("nf-ctx-item-copy").unwrap();
        assert!(opacity >= 0.999);
        rt.update(|state, _| {
            state.context_menu.extra_shell_items = (0..12)
                .map(|id| (id, format!("Command {id}\tCtrl+Shift+Z")))
                .collect();
        });
        rt.frame(1.0 / 60.0);
        let (after, _) = rt.presented("nf-ctx-item-copy").unwrap();
        assert_eq!(before, after);
        let (bounds, _) = rt.presented("nanofiles-context-menu").unwrap();
        assert!(
            bounds[0] + bounds[2] <= w - MENU_EDGE_MARGIN_DIP + 0.5,
            "{bounds:?}"
        );
        assert!(
            bounds[1] + bounds[3] <= h - MENU_EDGE_MARGIN_DIP + 0.5,
            "{bounds:?}"
        );
        let (x, y) = rt.find("nf-ctx-item-copy").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(
            commands
                .lock()
                .unwrap()
                .contains(&FilesAction::FileOp(FilesFileOpAction::ContextCommand {
                    pane: 0,
                    paths: vec![target.into()],
                    command: FilesContextCommand::Copy,
                }))
        );
    }

    #[test]
    fn archive_context_menu_items_appear_when_enabled_and_vanish_when_disabled() {
        let (w, h) = (1060.0, 680.0);
        let mut state = NanoFilesState::sample_state(false, false, false);
        state.archive_enabled = true;
        state.context_menu = FilesContextMenuState {
            open: true,
            x_dip: 160.0,
            y_dip: 120.0,
            target_paths: vec![r"C:\Downloads\release.zip".into()],
            extra_shell_items: vec![(901, "7-Zip -> Extract Here".into())],
            ..Default::default()
        };
        let mut rt = Runtime::new(state, files_view, (w, h), Env::new(false, 1.0));
        rt.frame(0.0);
        // Single archive file shows extract options ONLY (never compress items).
        assert!(rt.find("nf-ctx-item-na-smart-extract").is_some());
        assert!(rt.find("nf-ctx-item-na-quick-extract").is_some());
        assert!(rt.find("nf-ctx-item-na-quick-compress").is_none());
        assert!(rt.find("nf-ctx-item-na-smart-compress").is_none());

        // Plain file shows compress options only (no extract items).
        rt.update(|st, _| {
            st.context_menu.target_paths = vec![r"C:\Docs\notes.txt".into()];
        });
        rt.frame(0.0);
        assert!(rt.find("nf-ctx-item-na-smart-extract").is_none());
        assert!(rt.find("nf-ctx-item-na-quick-extract").is_none());
        assert!(rt.find("nf-ctx-item-na-quick-compress").is_some());
        assert!(rt.find("nf-ctx-item-na-smart-compress").is_some());

        // Multi-selection (even containing an archive) shows compress options only.
        rt.update(|st, _| {
            st.context_menu.target_paths = vec![
                r"C:\Downloads\release.zip".into(),
                r"C:\Docs\notes.txt".into(),
            ];
        });
        rt.frame(0.0);
        assert!(rt.find("nf-ctx-item-na-smart-extract").is_none());
        assert!(rt.find("nf-ctx-item-na-quick-extract").is_none());
        assert!(rt.find("nf-ctx-item-na-quick-compress").is_some());
        assert!(rt.find("nf-ctx-item-na-smart-compress").is_some());

        // Disabling NanoArchive removes all NanoArchive entries while keeping native shell extensions (e.g. 7-Zip).
        rt.update(|st, _| {
            st.archive_enabled = false;
            st.context_menu.target_paths = vec![r"C:\Downloads\release.zip".into()];
        });
        rt.frame(0.0);
        assert!(rt.find("nf-ctx-item-na-smart-extract").is_none());
        assert!(rt.find("nf-ctx-item-na-quick-extract").is_none());
        assert!(rt.find("nf-ctx-item-na-quick-compress").is_none());
        assert!(rt.find("nf-ctx-item-na-smart-compress").is_none());
        assert!(rt.find("nf-ctx-item-shell-901").is_some());
    }
}

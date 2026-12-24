//! Zero-DLL static cascading Windows Explorer context menus under `HKCU\Software\Classes`.

use std::collections::HashSet;
use std::path::Path;

use crate::model::ArchiveResult;

use super::progid::{OWNER_VALUE, SUPPORTED_ASSOC_EXTENSIONS, all_progid_names, lookup_ext_info};

#[cfg(windows)]
use super::progid::{optional_reg, reg_err};

const MENU_ROOT_NAME: &str = "NanoArchive";

struct SubCommandSpec {
    subkey: &'static str,
    label: &'static str,
    cli_flag: &'static str,
}

const COMPRESS_SUBCOMMANDS: &[SubCommandSpec] = &[
    SubCommandSpec {
        subkey: "01_quick_zip",
        label: "压缩为 ZIP",
        cli_flag: "--archive-quick-zip",
    },
    SubCommandSpec {
        subkey: "02_quick_7z",
        label: "压缩为 7z",
        cli_flag: "--archive-quick-7z",
    },
    SubCommandSpec {
        subkey: "03_compress_ui",
        label: "添加到压缩包…",
        cli_flag: "--archive-compress-ui",
    },
];

const ARCHIVE_SUBCOMMANDS: &[SubCommandSpec] = &[
    SubCommandSpec {
        subkey: "01_extract_smart",
        label: "智能解压到此处",
        cli_flag: "--archive-extract-smart",
    },
    SubCommandSpec {
        subkey: "02_extract_here",
        label: "解压到当前文件夹",
        cli_flag: "--archive-extract-here",
    },
    SubCommandSpec {
        subkey: "03_extract_folder",
        label: "解压到同名文件夹",
        cli_flag: "--archive-extract-folder",
    },
    SubCommandSpec {
        subkey: "04_open",
        label: "用 NanoArchive 打开",
        cli_flag: "--archive-open",
    },
    SubCommandSpec {
        subkey: "05_test",
        label: "测试压缩包完整性",
        cli_flag: "--archive-test",
    },
];

/// Registers static cascading `NanoArchive` context menus under `classes_root`:
/// - `*\shell\NanoArchive` and `Directory\shell\NanoArchive` (compress actions)
/// - `NanoDock.Archive.<family>\shell\NanoArchive` (extract / open / test actions)
/// - `SystemFileAssociations\.<ext>\shell\NanoArchive` (extract / open / test actions even when
///   another archiver currently holds the default `UserChoice` for `.<ext>`)
#[cfg(windows)]
pub fn register_context_menus_under(
    classes_root: &windows_registry::Key,
    exe_path: &Path,
    extensions: &[String],
) -> ArchiveResult<()> {
    let icon_val = format!("{},0", exe_path.display());

    write_cascading_menu(
        classes_root,
        r"*\shell\NanoArchive",
        exe_path,
        &icon_val,
        COMPRESS_SUBCOMMANDS,
    )?;
    write_cascading_menu(
        classes_root,
        r"Directory\shell\NanoArchive",
        exe_path,
        &icon_val,
        COMPRESS_SUBCOMMANDS,
    )?;

    let prog_ids = target_progids_for_menus(extensions);
    for prog_id in &prog_ids {
        let menu_path = format!(r"{prog_id}\shell\{MENU_ROOT_NAME}");
        write_cascading_menu(
            classes_root,
            &menu_path,
            exe_path,
            &icon_val,
            ARCHIVE_SUBCOMMANDS,
        )?;
    }

    let target_exts = target_extensions_for_menus(extensions);
    let target_ext_set: HashSet<&'static str> = target_exts.iter().copied().collect();
    for ext in &target_exts {
        let menu_path = format!(r"SystemFileAssociations\{ext}\shell\{MENU_ROOT_NAME}");
        write_cascading_menu(
            classes_root,
            &menu_path,
            exe_path,
            &icon_val,
            ARCHIVE_SUBCOMMANDS,
        )?;
    }

    // Remove stale NanoArchive SystemFileAssociations menus for unchecked extensions.
    for ext in SUPPORTED_ASSOC_EXTENSIONS {
        if !target_ext_set.contains(ext) {
            let parent_shell = format!(r"SystemFileAssociations\{ext}\shell");
            let _ = remove_owned_menu_under(classes_root, &parent_shell)?;
        }
    }

    Ok(())
}

/// Removes all NanoArchive cascading context menu keys under `classes_root` while preserving
/// sibling shell verbs owned by Windows or other applications.
#[cfg(windows)]
pub fn unregister_context_menus_under(classes_root: &windows_registry::Key) -> ArchiveResult<bool> {
    let mut changed = false;

    for parent_shell in [r"*\shell", r"Directory\shell"] {
        if remove_owned_menu_under(classes_root, parent_shell)? {
            changed = true;
        }
    }

    for prog_id in all_progid_names() {
        let parent_shell = format!(r"{prog_id}\shell");
        if remove_owned_menu_under(classes_root, &parent_shell)? {
            changed = true;
        }
    }

    for ext in SUPPORTED_ASSOC_EXTENSIONS {
        let parent_shell = format!(r"SystemFileAssociations\{ext}\shell");
        if remove_owned_menu_under(classes_root, &parent_shell)? {
            changed = true;
        }
    }

    Ok(changed)
}

#[cfg(windows)]
fn write_cascading_menu(
    classes_root: &windows_registry::Key,
    menu_path: &str,
    exe_path: &Path,
    icon_val: &str,
    items: &[SubCommandSpec],
) -> ArchiveResult<()> {
    let menu_key = classes_root
        .create(menu_path)
        .map_err(|e| reg_err(&format!("create {menu_path}"), e))?;
    menu_key
        .set_string("MUIVerb", MENU_ROOT_NAME)
        .map_err(|e| reg_err("set context menu MUIVerb", e))?;
    menu_key
        .set_string("Icon", icon_val)
        .map_err(|e| reg_err("set context menu Icon", e))?;
    menu_key
        .set_string("SubCommands", "")
        .map_err(|e| reg_err("set context menu SubCommands", e))?;
    menu_key
        .set_u32(OWNER_VALUE, 1)
        .map_err(|e| reg_err("set context menu owner marker", e))?;

    if optional_reg(menu_key.open("shell"))
        .map_err(|e| reg_err("check nested shell subkey", e))?
        .is_some()
    {
        menu_key
            .remove_tree("shell")
            .map_err(|e| reg_err("clear old nested shell subkey", e))?;
    }

    let shell_key = menu_key
        .create("shell")
        .map_err(|e| reg_err("create nested shell subkey", e))?;
    for item in items {
        let item_key = shell_key
            .create(item.subkey)
            .map_err(|e| reg_err(&format!("create subcommand {}", item.subkey), e))?;
        item_key
            .set_string("MUIVerb", item.label)
            .map_err(|e| reg_err("set subcommand MUIVerb", e))?;
        item_key
            .set_string("Icon", icon_val)
            .map_err(|e| reg_err("set subcommand Icon", e))?;

        let cmd = format!(r#""{}" {} "%1""#, exe_path.display(), item.cli_flag);
        item_key
            .create("command")
            .and_then(|k| k.set_string("", &cmd))
            .map_err(|e| reg_err(&format!("set subcommand {} command", item.subkey), e))?;
    }

    Ok(())
}

#[cfg(windows)]
fn remove_owned_menu_under(
    classes_root: &windows_registry::Key,
    parent_shell_path: &str,
) -> ArchiveResult<bool> {
    let Some(parent_shell) =
        optional_reg(classes_root.options().read().write().open(parent_shell_path))
            .map_err(|e| reg_err(&format!("open {parent_shell_path}"), e))?
    else {
        return Ok(false);
    };

    let Some(menu_key) = optional_reg(parent_shell.open(MENU_ROOT_NAME))
        .map_err(|e| reg_err(&format!("open {parent_shell_path}\\{MENU_ROOT_NAME}"), e))?
    else {
        return Ok(false);
    };

    let owned = optional_reg(menu_key.get_u32(OWNER_VALUE))
        .map_err(|e| reg_err("read context menu owner", e))?
        == Some(1);
    drop(menu_key);

    if !owned {
        return Ok(false);
    }

    parent_shell
        .remove_tree(MENU_ROOT_NAME)
        .map_err(|e| reg_err(&format!("remove {parent_shell_path}\\{MENU_ROOT_NAME}"), e))?;
    Ok(true)
}

#[cfg(windows)]
fn target_progids_for_menus(extensions: &[String]) -> Vec<&'static str> {
    if extensions.is_empty() {
        return all_progid_names().to_vec();
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw_ext in extensions {
        if let Some(info) = lookup_ext_info(raw_ext)
            && seen.insert(info.prog_id)
        {
            out.push(info.prog_id);
        }
    }
    out
}

#[cfg(windows)]
fn target_extensions_for_menus(extensions: &[String]) -> Vec<&'static str> {
    if extensions.is_empty() {
        return SUPPORTED_ASSOC_EXTENSIONS.to_vec();
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw_ext in extensions {
        if let Some(info) = lookup_ext_info(raw_ext)
            && seen.insert(info.extension)
        {
            out.push(info.extension);
        }
    }
    out
}

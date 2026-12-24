//! Per-User ProgId definitions, extension catalog, and `OpenWithProgids` registration.

use std::collections::HashSet;
use std::path::Path;

use crate::model::{ArchiveError, ArchiveResult};

/// Prefix shared by all NanoArchive Per-User ProgIds under `HKCU\Software\Classes`.
pub const PROGID_PREFIX: &str = "NanoDock.Archive.";

/// Registry ownership marker matching NanoDock's safe per-user association pattern.
pub(crate) const OWNER_VALUE: &str = "NanoDock.Owner";
pub(crate) const FRIENDLY_APP_NAME: &str = "NanoArchive (NanoDock)";

/// Complete list of archive extensions supported for Windows Per-User association.
pub const SUPPORTED_ASSOC_EXTENSIONS: &[&str] = &[
    ".zip", ".7z", ".rar", ".tar", ".tgz", ".gz", ".xz", ".txz", ".zst", ".tzst", ".bz2", ".tbz2",
    ".cbz", ".cb7",
];

/// Static metadata mapping one file extension to its NanoArchive ProgId, display name, and icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssocExtInfo {
    pub extension: &'static str,
    pub prog_id: &'static str,
    pub friendly_name: &'static str,
    pub icon_file: &'static str,
}

const ASSOC_CATALOG: &[AssocExtInfo] = &[
    AssocExtInfo {
        extension: ".zip",
        prog_id: "NanoDock.Archive.zip",
        friendly_name: "ZIP 压缩归档",
        icon_file: "archive-zip.ico",
    },
    AssocExtInfo {
        extension: ".7z",
        prog_id: "NanoDock.Archive.7z",
        friendly_name: "7z 压缩归档",
        icon_file: "archive-7z.ico",
    },
    AssocExtInfo {
        extension: ".rar",
        prog_id: "NanoDock.Archive.rar",
        friendly_name: "RAR 压缩归档",
        icon_file: "archive-rar.ico",
    },
    AssocExtInfo {
        extension: ".tar",
        prog_id: "NanoDock.Archive.tar",
        friendly_name: "TAR 归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".tgz",
        prog_id: "NanoDock.Archive.gz",
        friendly_name: "GZIP 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".gz",
        prog_id: "NanoDock.Archive.gz",
        friendly_name: "GZIP 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".xz",
        prog_id: "NanoDock.Archive.xz",
        friendly_name: "XZ 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".txz",
        prog_id: "NanoDock.Archive.xz",
        friendly_name: "XZ 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".zst",
        prog_id: "NanoDock.Archive.zst",
        friendly_name: "Zstandard 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".tzst",
        prog_id: "NanoDock.Archive.zst",
        friendly_name: "Zstandard 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".bz2",
        prog_id: "NanoDock.Archive.bz2",
        friendly_name: "BZip2 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".tbz2",
        prog_id: "NanoDock.Archive.bz2",
        friendly_name: "BZip2 压缩归档",
        icon_file: "archive-tar.ico",
    },
    AssocExtInfo {
        extension: ".cbz",
        prog_id: "NanoDock.Archive.cbz",
        friendly_name: "CBZ 漫画归档",
        icon_file: "archive-generic.ico",
    },
    AssocExtInfo {
        extension: ".cb7",
        prog_id: "NanoDock.Archive.cb7",
        friendly_name: "CB7 漫画归档",
        icon_file: "archive-generic.ico",
    },
];

const ALL_PROGIDS: &[&str] = &[
    "NanoDock.Archive.zip",
    "NanoDock.Archive.7z",
    "NanoDock.Archive.rar",
    "NanoDock.Archive.tar",
    "NanoDock.Archive.gz",
    "NanoDock.Archive.xz",
    "NanoDock.Archive.zst",
    "NanoDock.Archive.bz2",
    "NanoDock.Archive.cbz",
    "NanoDock.Archive.cb7",
];

/// Normalizes an extension string to lowercase with a leading dot (e.g. `"ZIP"` -> `".zip"`).
#[must_use]
pub fn normalize_extension(ext: &str) -> String {
    let trimmed = ext.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with('.') {
        trimmed
    } else {
        format!(".{trimmed}")
    }
}

/// Looks up association metadata for a file extension (with or without leading dot).
#[must_use]
pub fn lookup_ext_info(ext: &str) -> Option<AssocExtInfo> {
    let norm = normalize_extension(ext);
    ASSOC_CATALOG
        .iter()
        .copied()
        .find(|item| item.extension == norm)
}

/// Returns all unique NanoArchive ProgId names.
#[must_use]
pub const fn all_progid_names() -> &'static [&'static str] {
    ALL_PROGIDS
}

/// Resolves the `DefaultIcon` registry value: `<app>\icons\<icon_file>,0` when present on disk,
/// falling back to `<exe>,0`.
#[must_use]
pub fn resolve_default_icon(exe_path: &Path, icon_file: &str) -> String {
    if let Some(parent) = exe_path.parent() {
        let icon_path = parent.join("icons").join(icon_file);
        if icon_path.is_file() {
            return format!("{},0", icon_path.display());
        }
    }
    format!("{},0", exe_path.display())
}

#[cfg(windows)]
pub(crate) fn optional_reg<T>(result: windows_core::Result<T>) -> windows_core::Result<Option<T>> {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};

    match result {
        Err(e)
            if e.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                || e.code() == ERROR_PATH_NOT_FOUND.to_hresult() =>
        {
            Ok(None)
        }
        other => other.map(Some),
    }
}

#[cfg(windows)]
pub(crate) fn reg_err(context: &str, err: windows_core::Error) -> ArchiveError {
    ArchiveError::Other(format!("{context}: {err}"))
}

/// Registers NanoArchive ProgIds, `<ext>\OpenWithProgids`, and `Applications\<exe_name>`
/// (`FriendlyAppName`, `DefaultIcon`, `shell\open\command`, `SupportedTypes`) under `classes_root`
/// (typically `HKCU\Software\Classes` or an isolated test subtree).
#[cfg(windows)]
pub fn register_progids_under(
    classes_root: &windows_registry::Key,
    exe_path: &Path,
    extensions: &[String],
) -> ArchiveResult<()> {
    let open_cmd = format!(r#""{}" --archive-open "%1""#, exe_path.display());
    let mut written_progids = HashSet::new();
    let mut active_exts = HashSet::new();

    for raw_ext in extensions {
        let Some(info) = lookup_ext_info(raw_ext) else {
            continue;
        };
        active_exts.insert(info.extension);

        if written_progids.insert(info.prog_id) {
            write_single_progid(classes_root, exe_path, &open_cmd, info)?;
        }

        let owp_path = format!(r"{}\OpenWithProgids", info.extension);
        let owp_key = classes_root
            .create(&owp_path)
            .map_err(|e| reg_err(&format!("create {owp_path}"), e))?;
        owp_key
            .set_string(info.prog_id, "")
            .map_err(|e| reg_err(&format!("set {owp_path}\\{}", info.prog_id), e))?;
    }

    // Remove stale NanoArchive OpenWithProgids values for extensions no longer selected.
    for info in ASSOC_CATALOG {
        if active_exts.contains(info.extension) {
            continue;
        }
        let owp_path = format!(r"{}\OpenWithProgids", info.extension);
        if let Some(owp_key) = optional_reg(classes_root.options().read().write().open(&owp_path))
            .map_err(|e| reg_err(&format!("open {owp_path}"), e))?
            && optional_reg(owp_key.get_value(info.prog_id))
                .map_err(|e| reg_err("read stale OpenWithProgids value", e))?
                .is_some()
        {
            optional_reg(owp_key.remove_value(info.prog_id))
                .map_err(|e| reg_err("remove stale OpenWithProgids value", e))?;
        }
    }

    write_application_registration(classes_root, exe_path, &open_cmd, extensions)?;
    Ok(())
}

#[cfg(windows)]
fn resolve_app_exe_name(exe_path: &Path) -> String {
    exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map_or_else(|| "NanoDock.exe".to_owned(), str::to_owned)
}

#[cfg(windows)]
fn write_application_registration(
    classes_root: &windows_registry::Key,
    exe_path: &Path,
    open_cmd: &str,
    extensions: &[String],
) -> ArchiveResult<()> {
    let exe_name = resolve_app_exe_name(exe_path);
    let app_path = format!(r"Applications\{exe_name}");
    let app_key = classes_root
        .create(&app_path)
        .map_err(|e| reg_err(&format!("create {app_path}"), e))?;
    app_key
        .set_string("FriendlyAppName", FRIENDLY_APP_NAME)
        .map_err(|e| reg_err("set Applications FriendlyAppName", e))?;
    app_key
        .set_u32(OWNER_VALUE, 1)
        .map_err(|e| reg_err("set Applications owner marker", e))?;

    let icon_val = format!("{},0", exe_path.display());
    app_key
        .create("DefaultIcon")
        .and_then(|k| k.set_string("", &icon_val))
        .map_err(|e| reg_err("set Applications DefaultIcon", e))?;

    let open_key = app_key
        .create(r"shell\open")
        .map_err(|e| reg_err("create Applications shell\\open", e))?;
    open_key
        .set_string("FriendlyAppName", FRIENDLY_APP_NAME)
        .map_err(|e| reg_err("set Applications shell\\open FriendlyAppName", e))?;
    open_key
        .create("command")
        .and_then(|k| k.set_string("", open_cmd))
        .map_err(|e| reg_err("set Applications shell\\open\\command", e))?;

    if optional_reg(app_key.open("SupportedTypes"))
        .map_err(|e| reg_err("open Applications SupportedTypes", e))?
        .is_some()
    {
        app_key
            .remove_tree("SupportedTypes")
            .map_err(|e| reg_err("clear old Applications SupportedTypes", e))?;
    }
    let supported_key = app_key
        .create("SupportedTypes")
        .map_err(|e| reg_err("create Applications SupportedTypes", e))?;
    for raw_ext in extensions {
        if let Some(info) = lookup_ext_info(raw_ext) {
            supported_key
                .set_string(info.extension, "")
                .map_err(|e| {
                    reg_err(
                        &format!("set Applications SupportedTypes\\{}", info.extension),
                        e,
                    )
                })?;
        }
    }

    Ok(())
}

#[cfg(windows)]
fn write_single_progid(
    classes_root: &windows_registry::Key,
    exe_path: &Path,
    open_cmd: &str,
    info: AssocExtInfo,
) -> ArchiveResult<()> {
    let prog_key = classes_root
        .create(info.prog_id)
        .map_err(|e| reg_err(&format!("create {}", info.prog_id), e))?;
    prog_key
        .set_string("", format!("{} (NanoArchive)", info.friendly_name))
        .map_err(|e| reg_err("set ProgId default label", e))?;
    prog_key
        .set_string("FriendlyTypeName", info.friendly_name)
        .map_err(|e| reg_err("set FriendlyTypeName", e))?;
    prog_key
        .set_u32(OWNER_VALUE, 1)
        .map_err(|e| reg_err("set ProgId owner marker", e))?;

    let icon_val = resolve_default_icon(exe_path, info.icon_file);
    prog_key
        .create("DefaultIcon")
        .and_then(|k| k.set_string("", &icon_val))
        .map_err(|e| reg_err("set DefaultIcon", e))?;

    let open_key = prog_key
        .create(r"shell\open")
        .map_err(|e| reg_err("create shell\\open", e))?;
    open_key
        .set_string("FriendlyAppName", FRIENDLY_APP_NAME)
        .map_err(|e| reg_err("set FriendlyAppName", e))?;
    open_key
        .create("command")
        .and_then(|k| k.set_string("", open_cmd))
        .map_err(|e| reg_err("set shell\\open\\command", e))?;

    Ok(())
}

/// Removes all NanoArchive `OpenWithProgids` values and `NanoDock.Archive.*` ProgId trees under
/// `classes_root`. Preserves all third-party entries.
#[cfg(windows)]
pub fn unregister_progids_under(classes_root: &windows_registry::Key) -> ArchiveResult<bool> {
    let mut changed = false;

    for info in ASSOC_CATALOG {
        let owp_path = format!(r"{}\OpenWithProgids", info.extension);
        if let Some(owp_key) = optional_reg(classes_root.options().read().write().open(&owp_path))
            .map_err(|e| reg_err(&format!("open {owp_path}"), e))?
            && optional_reg(owp_key.get_value(info.prog_id))
                .map_err(|e| reg_err("read OpenWithProgids value", e))?
                .is_some()
        {
            optional_reg(owp_key.remove_value(info.prog_id))
                .map_err(|e| reg_err("remove OpenWithProgids value", e))?;
            changed = true;
        }
    }

    for prog_id in ALL_PROGIDS {
        let Some(existing) =
            optional_reg(classes_root.open(prog_id)).map_err(|e| reg_err("open ProgId", e))?
        else {
            continue;
        };
        let owned = optional_reg(existing.get_u32(OWNER_VALUE))
            .map_err(|e| reg_err("read ProgId owner", e))?
            == Some(1);
        drop(existing);
        if owned {
            classes_root
                .remove_tree(prog_id)
                .map_err(|e| reg_err(&format!("remove ProgId tree {prog_id}"), e))?;
            changed = true;
        }
    }

    if remove_owned_applications_under(classes_root)? {
        changed = true;
    }

    Ok(changed)
}

#[cfg(windows)]
fn remove_owned_applications_under(classes_root: &windows_registry::Key) -> ArchiveResult<bool> {
    let Some(apps_key) = optional_reg(classes_root.options().read().write().open("Applications"))
        .map_err(|e| reg_err("open Applications", e))?
    else {
        return Ok(false);
    };

    let subkeys: Vec<String> = apps_key
        .keys()
        .map_err(|e| reg_err("enumerate Applications subkeys", e))?
        .collect();
    let mut removed_any = false;
    for subkey_name in subkeys {
        let Some(entry) = optional_reg(apps_key.open(&subkey_name))
            .map_err(|e| reg_err(&format!("open Applications\\{subkey_name}"), e))?
        else {
            continue;
        };
        let owned = optional_reg(entry.get_u32(OWNER_VALUE))
            .map_err(|e| reg_err("read Applications owner marker", e))?
            == Some(1);
        drop(entry);
        if owned {
            apps_key
                .remove_tree(&subkey_name)
                .map_err(|e| reg_err(&format!("remove Applications\\{subkey_name}"), e))?;
            removed_any = true;
        }
    }
    Ok(removed_any)
}

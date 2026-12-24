//! Backup snapshot persistence, rollback restoration, and top-level Per-User association facade.
//!
//! Safety guarantees:
//! - Strictly operates under `HKCU\Software\Classes`, `HKCU\Software\NanoDock\NanoArchive\Capabilities`,
//!   and `HKCU\Software\RegisteredApplications`.
//! - Never modifies `HKLM`, `Winlogon`, or `Explorer\FileExts\.<ext>\UserChoice`.
//! - Never restarts or terminates `explorer.exe`; uses `SHChangeNotify(SHCNE_ASSOCCHANGED, ...)`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::model::{ArchiveError, ArchiveResult};

use super::capabilities::{
    DEFAULT_SOFTWARE_BASE, REGISTERED_APP_NAME, register_capabilities_under,
    registered_apps_subkey_under, unregister_capabilities_under,
};
use super::context_menu::{register_context_menus_under, unregister_context_menus_under};
use super::progid::{
    PROGID_PREFIX, lookup_ext_info, normalize_extension, register_progids_under,
    unregister_progids_under,
};

#[cfg(windows)]
use super::progid::{optional_reg, reg_err};

static ASSOC_LOCK: Mutex<()> = Mutex::new(());

/// Persisted snapshot of pre-NanoArchive Per-User registry state for lossless restoration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssocBackupSnapshot {
    pub version: u32,
    pub extensions: Vec<String>,
    pub context_menu_registered: bool,
    pub previous_ext_defaults: BTreeMap<String, Option<String>>,
    #[serde(default)]
    pub previous_ext_perceived_types: BTreeMap<String, Option<String>>,
    pub previous_registered_app: Option<String>,
}

/// Returns the default backup file path: `%APPDATA%\rune-mac-shell\archive-assoc-backup.json`.
#[must_use]
pub fn default_backup_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata)
            .join("rune-mac-shell")
            .join("archive-assoc-backup.json")
    } else {
        std::env::temp_dir()
            .join("rune-mac-shell")
            .join("archive-assoc-backup.json")
    }
}

/// Loads a previously saved backup snapshot if present.
pub fn load_backup_snapshot(path: &Path) -> ArchiveResult<Option<AssocBackupSnapshot>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(path)?;
    let snap = serde_json::from_str(&text)
        .map_err(|e| ArchiveError::CorruptArchive(format!("assoc backup JSON parse failed: {e}")))?;
    Ok(Some(snap))
}

/// Persists `snapshot` as UTF-8 JSON to `path`.
pub fn save_backup_snapshot(path: &Path, snapshot: &AssocBackupSnapshot) -> ArchiveResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(snapshot)
        .map_err(|e| ArchiveError::Other(format!("assoc backup JSON serialize failed: {e}")))?;
    fs::write(path, json)?;
    Ok(())
}

/// Notifies Windows Shell that Per-User file associations or context menus changed without
/// restarting Explorer.
pub fn notify_shell_associations_changed() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

/// Applies NanoArchive Per-User file associations, Windows Default Apps capabilities, and optional
/// static cascading context menus under `HKCU\Software\Classes` + `HKCU\Software`.
#[cfg(windows)]
pub fn apply_associations(
    exe_path: &Path,
    extensions: &[String],
    register_context_menu: bool,
) -> ArchiveResult<()> {
    use windows_registry::CURRENT_USER;

    let _guard = ASSOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let classes_root = CURRENT_USER
        .create(r"Software\Classes")
        .map_err(|e| reg_err(r"open/create HKCU\Software\Classes", e))?;
    apply_associations_under(
        &classes_root,
        DEFAULT_SOFTWARE_BASE,
        &default_backup_path(),
        exe_path,
        extensions,
        register_context_menu,
    )?;
    notify_shell_associations_changed();
    Ok(())
}

/// Restores all Per-User NanoArchive associations, capabilities, and context menus under `HKCU`,
/// removing the backup file upon completion.
#[cfg(windows)]
pub fn restore_all_associations() -> ArchiveResult<bool> {
    use windows_registry::CURRENT_USER;

    let _guard = ASSOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let classes_root = CURRENT_USER
        .options()
        .read()
        .write()
        .open(r"Software\Classes")
        .ok();
    let changed = match classes_root {
        Some(root) => restore_all_associations_under(
            &root,
            DEFAULT_SOFTWARE_BASE,
            &default_backup_path(),
        )?,
        None => {
            let caps_changed = unregister_capabilities_under(DEFAULT_SOFTWARE_BASE)?;
            let _ = remove_backup_file(&default_backup_path());
            caps_changed
        }
    };
    if changed {
        notify_shell_associations_changed();
    }
    Ok(changed)
}

/// Injectable-root implementation of [`apply_associations`] for isolated unit tests.
#[cfg(windows)]
pub fn apply_associations_under(
    classes_root: &windows_registry::Key,
    software_base: &str,
    backup_path: &Path,
    exe_path: &Path,
    extensions: &[String],
    register_context_menu: bool,
) -> ArchiveResult<()> {
    let normalized = normalize_supported_extensions(extensions);
    let snapshot = prepare_backup_snapshot(
        classes_root,
        software_base,
        backup_path,
        &normalized,
        register_context_menu,
    )?;
    save_backup_snapshot(backup_path, &snapshot)?;

    register_progids_under(classes_root, exe_path, &normalized)?;
    restore_removed_ext_defaults(classes_root, &snapshot, &normalized)?;
    assign_unclaimed_ext_defaults(classes_root, &normalized)?;
    register_capabilities_under(software_base, &normalized)?;

    if register_context_menu {
        register_context_menus_under(classes_root, exe_path, &normalized)?;
    } else {
        unregister_context_menus_under(classes_root)?;
    }

    Ok(())
}

/// Injectable-root implementation of [`restore_all_associations`] for isolated unit tests.
#[cfg(windows)]
pub fn restore_all_associations_under(
    classes_root: &windows_registry::Key,
    software_base: &str,
    backup_path: &Path,
) -> ArchiveResult<bool> {
    let snapshot = load_backup_snapshot(backup_path)?;
    let mut changed = false;

    if unregister_context_menus_under(classes_root)? {
        changed = true;
    }
    if unregister_progids_under(classes_root)? {
        changed = true;
    }
    if unregister_capabilities_under(software_base)? {
        changed = true;
    }
    if let Some(snap) = &snapshot {
        if restore_ext_defaults(classes_root, snap)? {
            changed = true;
        }
        if restore_registered_app_value(software_base, snap)? {
            changed = true;
        }
    }
    if remove_backup_file(backup_path)? {
        changed = true;
    }

    Ok(changed)
}

#[cfg(windows)]
fn prepare_backup_snapshot(
    classes_root: &windows_registry::Key,
    software_base: &str,
    backup_path: &Path,
    extensions: &[String],
    context_menu_registered: bool,
) -> ArchiveResult<AssocBackupSnapshot> {
    use windows_registry::CURRENT_USER;

    let mut snapshot = load_backup_snapshot(backup_path)?.unwrap_or_else(|| {
        let reg_apps_path = registered_apps_subkey_under(software_base);
        let prev_reg_app = optional_reg(CURRENT_USER.open(&reg_apps_path))
            .ok()
            .flatten()
            .and_then(|k| k.get_string(REGISTERED_APP_NAME).ok())
            .filter(|v| !v.contains(r"NanoDock\NanoArchive\Capabilities"));
        AssocBackupSnapshot {
            version: 1,
            extensions: Vec::new(),
            context_menu_registered: false,
            previous_ext_defaults: BTreeMap::new(),
            previous_ext_perceived_types: BTreeMap::new(),
            previous_registered_app: prev_reg_app,
        }
    });

    snapshot.version = 1;
    snapshot.extensions = extensions.to_vec();
    snapshot.context_menu_registered = context_menu_registered;

    for ext in extensions {
        if !snapshot.previous_ext_defaults.contains_key(ext) {
            let prev_val = optional_reg(classes_root.open(ext))
                .map_err(|e| reg_err(&format!("open {ext} for backup"), e))?
                .and_then(|k| k.get_string("").ok())
                .filter(|val| !val.starts_with(PROGID_PREFIX));
            snapshot.previous_ext_defaults.insert(ext.clone(), prev_val);
        }
        if !snapshot.previous_ext_perceived_types.contains_key(ext) {
            let prev_pt = optional_reg(classes_root.open(ext))
                .map_err(|e| reg_err(&format!("open {ext} PerceivedType for backup"), e))?
                .and_then(|k| k.get_string("PerceivedType").ok())
                .filter(|val| !val.trim().is_empty());
            snapshot
                .previous_ext_perceived_types
                .insert(ext.clone(), prev_pt);
        }
    }

    Ok(snapshot)
}

#[cfg(windows)]
fn assign_unclaimed_ext_defaults(
    classes_root: &windows_registry::Key,
    extensions: &[String],
) -> ArchiveResult<()> {
    for ext in extensions {
        let Some(info) = lookup_ext_info(ext) else {
            continue;
        };
        let ext_key = classes_root
            .create(info.extension)
            .map_err(|e| reg_err(&format!("create {}", info.extension), e))?;
        let current = optional_reg(ext_key.get_string(""))
            .map_err(|e| reg_err(&format!("read {} default", info.extension), e))?;
        let can_claim = match current.as_deref() {
            None | Some("") => true,
            Some(existing) => existing.starts_with(PROGID_PREFIX),
        };
        if can_claim {
            ext_key
                .set_string("", info.prog_id)
                .map_err(|e| reg_err(&format!("set {} default ProgId", info.extension), e))?;
        }
        let current_pt = optional_reg(ext_key.get_string("PerceivedType"))
            .map_err(|e| reg_err(&format!("read {} PerceivedType", info.extension), e))?;
        if current_pt.as_deref().is_none_or(|v| v.trim().is_empty()) {
            ext_key
                .set_string("PerceivedType", "compressed")
                .map_err(|e| reg_err(&format!("set {} PerceivedType", info.extension), e))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn restore_removed_ext_defaults(
    classes_root: &windows_registry::Key,
    snapshot: &AssocBackupSnapshot,
    active_extensions: &[String],
) -> ArchiveResult<()> {
    for (ext, prev) in &snapshot.previous_ext_defaults {
        if active_extensions.iter().any(|a| a.eq_ignore_ascii_case(ext)) {
            continue;
        }
        let prev_pt = snapshot
            .previous_ext_perceived_types
            .get(ext)
            .and_then(Option::as_deref);
        let _ = restore_single_ext_entry(classes_root, ext, prev.as_deref(), prev_pt)?;
    }
    Ok(())
}

#[cfg(windows)]
fn restore_ext_defaults(
    classes_root: &windows_registry::Key,
    snapshot: &AssocBackupSnapshot,
) -> ArchiveResult<bool> {
    let mut changed = false;
    for (ext, prev) in &snapshot.previous_ext_defaults {
        let prev_pt = snapshot
            .previous_ext_perceived_types
            .get(ext)
            .and_then(Option::as_deref);
        if restore_single_ext_entry(classes_root, ext, prev.as_deref(), prev_pt)? {
            changed = true;
        }
    }
    Ok(changed)
}

#[cfg(windows)]
fn restore_single_ext_entry(
    classes_root: &windows_registry::Key,
    ext: &str,
    prev_default: Option<&str>,
    prev_perceived_type: Option<&str>,
) -> ArchiveResult<bool> {
    let Some(ext_key) = optional_reg(classes_root.options().read().write().open(ext))
        .map_err(|e| reg_err(&format!("open {ext} for restore"), e))?
    else {
        return Ok(false);
    };
    let mut changed = false;
    let current = optional_reg(ext_key.get_string(""))
        .map_err(|e| reg_err(&format!("read {ext} during restore"), e))?;
    if current
        .as_deref()
        .is_some_and(|val| val.starts_with(PROGID_PREFIX))
    {
        match prev_default {
            Some(original) => {
                ext_key
                    .set_string("", original)
                    .map_err(|e| reg_err(&format!("restore {ext} default"), e))?;
            }
            None => {
                optional_reg(ext_key.remove_value(""))
                    .map_err(|e| reg_err(&format!("clear {ext} default"), e))?;
            }
        }
        changed = true;
    }

    let current_pt = optional_reg(ext_key.get_string("PerceivedType"))
        .map_err(|e| reg_err(&format!("read {ext} PerceivedType during restore"), e))?;
    match prev_perceived_type {
        Some(original_pt) if current_pt.as_deref() != Some(original_pt) => {
            ext_key
                .set_string("PerceivedType", original_pt)
                .map_err(|e| reg_err(&format!("restore {ext} PerceivedType"), e))?;
            changed = true;
        }
        None if current_pt
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("compressed")) =>
        {
            optional_reg(ext_key.remove_value("PerceivedType"))
                .map_err(|e| reg_err(&format!("clear {ext} PerceivedType"), e))?;
            changed = true;
        }
        _ => {}
    }

    Ok(changed)
}

#[cfg(windows)]
fn restore_registered_app_value(
    software_base: &str,
    snapshot: &AssocBackupSnapshot,
) -> ArchiveResult<bool> {
    use windows_registry::CURRENT_USER;

    let Some(prev) = &snapshot.previous_registered_app else {
        return Ok(false);
    };
    let reg_apps_path = registered_apps_subkey_under(software_base);
    let reg_apps_key = CURRENT_USER
        .create(&reg_apps_path)
        .map_err(|e| reg_err(&format!("create {reg_apps_path} for restore"), e))?;
    reg_apps_key
        .set_string(REGISTERED_APP_NAME, prev)
        .map_err(|e| reg_err("restore RegisteredApplications\\NanoArchive", e))?;
    Ok(true)
}

fn remove_backup_file(path: &Path) -> ArchiveResult<bool> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(ArchiveError::Io(err)),
    }
}

fn normalize_supported_extensions(extensions: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in extensions {
        let norm = normalize_extension(raw);
        if lookup_ext_info(&norm).is_some() && !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

#[cfg(not(windows))]
pub fn apply_associations(
    _exe_path: &Path,
    _extensions: &[String],
    _register_context_menu: bool,
) -> ArchiveResult<()> {
    Err(ArchiveError::Other(
        "Windows file associations are only supported on Windows".to_string(),
    ))
}

#[cfg(not(windows))]
pub fn restore_all_associations() -> ArchiveResult<bool> {
    Ok(false)
}

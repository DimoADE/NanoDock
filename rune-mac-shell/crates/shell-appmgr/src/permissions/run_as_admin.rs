//! Per-application "Run as Administrator" compatibility flag reader & writer via
//! `HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers`.
//!
//! Uses `windows-registry` exclusively (zero raw Win32 registry FFI, zero UAC required).

use std::path::Path;

use crate::model::{AppMgrError, AppMgrResult};

/// Registry subkey under `HKCU` storing per-executable compatibility layer flags.
pub const APP_COMPAT_LAYERS_SUBKEY: &str =
    r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";

const RUNASADMIN_TOKEN: &str = "RUNASADMIN";

/// Normalizes an executable path for `AppCompatFlags\Layers` value name lookup.
pub(crate) fn normalize_exe_key(exe_path: &Path) -> String {
    exe_path
        .to_string_lossy()
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
}

/// Returns `true` if a raw `AppCompatFlags\Layers` string value contains `RUNASADMIN`.
pub fn layers_value_has_run_as_admin(raw: &str) -> bool {
    raw.split_whitespace()
        .any(|tok| tok.eq_ignore_ascii_case(RUNASADMIN_TOKEN))
}

/// Computes the updated `AppCompatFlags\Layers` string value after toggling `RUNASADMIN`.
/// Returns `None` when no compatibility tokens remain (so the registry value should be removed).
pub fn update_layers_value(existing: Option<&str>, run_as_admin: bool) -> Option<String> {
    let mut tokens: Vec<String> = existing
        .unwrap_or("")
        .split_whitespace()
        .filter(|tok| *tok != "~" && !tok.eq_ignore_ascii_case(RUNASADMIN_TOKEN))
        .map(str::to_owned)
        .collect();

    if run_as_admin {
        tokens.push(RUNASADMIN_TOKEN.to_owned());
    }

    if tokens.is_empty() {
        None
    } else {
        Some(format!("~ {}", tokens.join(" ")))
    }
}

/// Queries whether `exe_path` currently has `RUNASADMIN` enabled under `HKCU`.
pub fn query_run_as_admin(exe_path: &Path) -> bool {
    #[cfg(windows)]
    {
        query_run_as_admin_under(
            windows_registry::CURRENT_USER,
            APP_COMPAT_LAYERS_SUBKEY,
            exe_path,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        false
    }
}

/// Enables or disables "Run this program as an administrator" for `exe_path` under `HKCU`.
pub fn set_run_as_admin(exe_path: &Path, enabled: bool) -> AppMgrResult<()> {
    let key_name = normalize_exe_key(exe_path);
    if key_name.is_empty() {
        return Err(AppMgrError::InvalidInput(
            "executable path is empty; cannot toggle Run as Administrator".into(),
        ));
    }
    #[cfg(windows)]
    {
        set_run_as_admin_under(
            windows_registry::CURRENT_USER,
            APP_COMPAT_LAYERS_SUBKEY,
            exe_path,
            enabled,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, enabled);
        Err(AppMgrError::CommandFailed(
            "AppCompatFlags registry is only available on Windows".into(),
        ))
    }
}

#[cfg(windows)]
pub(crate) fn query_run_as_admin_under(
    root: &windows_registry::Key,
    subkey: &str,
    exe_path: &Path,
) -> bool {
    let target = normalize_exe_key(exe_path);
    if target.is_empty() {
        return false;
    }
    let Ok(key) = root.open(subkey) else {
        return false;
    };
    if let Ok(raw) = key.get_string(&target) {
        return layers_value_has_run_as_admin(&raw);
    }
    // Case-insensitive fallback scan in case another tool wrote different casing.
    if let Ok(values) = key.values() {
        for (name, _) in values {
            if name.eq_ignore_ascii_case(&target)
                && let Ok(raw) = key.get_string(&name)
            {
                return layers_value_has_run_as_admin(&raw);
            }
        }
    }
    false
}

#[cfg(windows)]
pub(crate) fn set_run_as_admin_under(
    root: &windows_registry::Key,
    subkey: &str,
    exe_path: &Path,
    enabled: bool,
) -> AppMgrResult<()> {
    let target = normalize_exe_key(exe_path);
    if target.is_empty() {
        return Err(AppMgrError::InvalidInput("empty executable path".into()));
    }
    let key = root
        .create(subkey)
        .map_err(|e| AppMgrError::Io(format!("failed to open {subkey}: {e}")))?;

    // Preserve existing exact value-name casing if already present.
    let mut existing_name = target.clone();
    let mut existing_val: Option<String> = key.get_string(&target).ok();
    if existing_val.is_none()
        && let Ok(values) = key.values()
    {
        for (name, _) in values {
            if name.eq_ignore_ascii_case(&target) {
                existing_val = key.get_string(&name).ok();
                existing_name = name;
                break;
            }
        }
    }

    match update_layers_value(existing_val.as_deref(), enabled) {
        Some(updated) => key
            .set_string(&existing_name, &updated)
            .map_err(|e| AppMgrError::Io(format!("failed to write RUNASADMIN flag: {e}"))),
        None => {
            if existing_val.is_some() {
                key.remove_value(&existing_name).map_err(|e| {
                    AppMgrError::Io(format!("failed to remove RUNASADMIN flag: {e}"))
                })?;
            }
            Ok(())
        }
    }
}

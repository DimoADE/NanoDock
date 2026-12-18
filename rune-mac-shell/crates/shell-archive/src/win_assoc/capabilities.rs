//! Per-User Windows Default Apps `Capabilities` registration, read-only status queries, and
//! `ms-settings:defaultapps` deep-link launcher.
//!
//! Strictly adheres to Microsoft Windows 10/11 association rules: NEVER writes or forges
//! `Explorer\FileExts\.<ext>\UserChoice`.

use crate::model::{ArchiveError, ArchiveResult, AssocExtensionStatus};

use super::progid::{
    FRIENDLY_APP_NAME, OWNER_VALUE, SUPPORTED_ASSOC_EXTENSIONS, lookup_ext_info,
    normalize_extension,
};

#[cfg(windows)]
use super::progid::{optional_reg, reg_err};

/// Default Per-User software base subkey under `HKCU`.
pub const DEFAULT_SOFTWARE_BASE: &str = "Software";

/// Default Per-User capabilities subkey under `HKCU`.
pub const CAPABILITIES_SUBKEY: &str = r"Software\NanoDock\NanoArchive\Capabilities";

/// Registered application name under `HKCU\Software\RegisteredApplications`.
pub const REGISTERED_APP_NAME: &str = "NanoArchive";

/// Application description displayed in Windows Default Apps settings.
pub const APPLICATION_DESCRIPTION: &str = "纯 Rust 原生高速压缩与归档管理器";

/// Deep-link URI that opens Windows Default Apps directly to NanoArchive's Per-User page.
pub const DEFAULT_APPS_SETTINGS_URI: &str = "ms-settings:defaultapps?registeredAppUser=NanoArchive";

/// Computes the capabilities subkey path under an arbitrary `software_base`.
#[must_use]
pub fn capabilities_subkey_under(software_base: &str) -> String {
    format!(r"{software_base}\NanoDock\NanoArchive\Capabilities")
}

/// Computes the `RegisteredApplications` subkey path under an arbitrary `software_base`.
#[must_use]
pub fn registered_apps_subkey_under(software_base: &str) -> String {
    format!(r"{software_base}\RegisteredApplications")
}

/// Registers `NanoDock\NanoArchive\Capabilities` (`ApplicationName`, `ApplicationDescription`,
/// `FileAssociations`) and `RegisteredApplications\NanoArchive` under `HKCU\<software_base>`.
#[cfg(windows)]
pub fn register_capabilities_under(
    software_base: &str,
    extensions: &[String],
) -> ArchiveResult<()> {
    use windows_registry::CURRENT_USER;

    let caps_path = capabilities_subkey_under(software_base);
    let caps_key = CURRENT_USER
        .create(&caps_path)
        .map_err(|e| reg_err(&format!("create {caps_path}"), e))?;
    caps_key
        .set_string("ApplicationName", FRIENDLY_APP_NAME)
        .map_err(|e| reg_err("set Capabilities ApplicationName", e))?;
    caps_key
        .set_string("ApplicationDescription", APPLICATION_DESCRIPTION)
        .map_err(|e| reg_err("set Capabilities ApplicationDescription", e))?;
    caps_key
        .set_u32(OWNER_VALUE, 1)
        .map_err(|e| reg_err("set Capabilities owner marker", e))?;

    if optional_reg(caps_key.open("FileAssociations"))
        .map_err(|e| reg_err("open FileAssociations", e))?
        .is_some()
    {
        caps_key
            .remove_tree("FileAssociations")
            .map_err(|e| reg_err("clear old FileAssociations", e))?;
    }

    let assoc_key = caps_key
        .create("FileAssociations")
        .map_err(|e| reg_err("create FileAssociations", e))?;
    for raw_ext in extensions {
        if let Some(info) = lookup_ext_info(raw_ext) {
            assoc_key
                .set_string(info.extension, info.prog_id)
                .map_err(|e| reg_err(&format!("set FileAssociations\\{}", info.extension), e))?;
        }
    }

    let reg_apps_path = registered_apps_subkey_under(software_base);
    let reg_apps_key = CURRENT_USER
        .create(&reg_apps_path)
        .map_err(|e| reg_err(&format!("create {reg_apps_path}"), e))?;
    reg_apps_key
        .set_string(REGISTERED_APP_NAME, &caps_path)
        .map_err(|e| reg_err("set RegisteredApplications\\NanoArchive", e))?;

    Ok(())
}

/// Removes `RegisteredApplications\NanoArchive` and `NanoDock\NanoArchive\Capabilities` under
/// `HKCU\<software_base>`. Preserves all other applications' entries.
#[cfg(windows)]
pub fn unregister_capabilities_under(software_base: &str) -> ArchiveResult<bool> {
    use windows_registry::CURRENT_USER;

    let mut changed = false;

    let reg_apps_path = registered_apps_subkey_under(software_base);
    if let Some(reg_apps_key) =
        optional_reg(CURRENT_USER.options().read().write().open(&reg_apps_path))
            .map_err(|e| reg_err(&format!("open {reg_apps_path}"), e))?
        && optional_reg(reg_apps_key.get_value(REGISTERED_APP_NAME))
            .map_err(|e| reg_err("read RegisteredApplications\\NanoArchive", e))?
            .is_some()
    {
        optional_reg(reg_apps_key.remove_value(REGISTERED_APP_NAME))
            .map_err(|e| reg_err("remove RegisteredApplications\\NanoArchive", e))?;
        changed = true;
    }

    let nano_archive_path = format!(r"{software_base}\NanoDock\NanoArchive");
    if let Some(na_key) = optional_reg(
        CURRENT_USER
            .options()
            .read()
            .write()
            .open(&nano_archive_path),
    )
    .map_err(|e| reg_err(&format!("open {nano_archive_path}"), e))?
        && optional_reg(na_key.open("Capabilities"))
            .map_err(|e| reg_err("open Capabilities", e))?
            .is_some()
    {
        na_key
            .remove_tree("Capabilities")
            .map_err(|e| reg_err("remove Capabilities tree", e))?;
        changed = true;
    }

    Ok(changed)
}

/// Queries association registration and user-default status for `extensions` (or all supported
/// extensions when `extensions` is empty) under `HKCU\Software\Classes`.
#[cfg(windows)]
#[must_use]
pub fn query_association_status(extensions: &[String]) -> Vec<AssocExtensionStatus> {
    use windows_registry::CURRENT_USER;

    let Ok(Some(classes_root)) = optional_reg(CURRENT_USER.open(r"Software\Classes")) else {
        return empty_statuses(extensions);
    };
    query_association_status_under(&classes_root, true, extensions)
}

/// Queries association status against an arbitrary `classes_root` (enabling isolated testing).
#[cfg(windows)]
#[must_use]
pub fn query_association_status_under(
    classes_root: &windows_registry::Key,
    check_user_choice: bool,
    extensions: &[String],
) -> Vec<AssocExtensionStatus> {
    let targets = resolve_query_extensions(extensions);
    let mut out = Vec::with_capacity(targets.len());

    for ext in targets {
        let Some(info) = lookup_ext_info(&ext) else {
            continue;
        };

        let progid_ready = optional_reg(classes_root.open(format!(r"{}\shell\open\command", info.prog_id)))
            .ok()
            .flatten()
            .and_then(|k| k.get_string("").ok())
            .is_some_and(|cmd| !cmd.trim().is_empty());

        let owp_present =
            optional_reg(classes_root.open(format!(r"{}\OpenWithProgids", info.extension)))
                .ok()
                .flatten()
                .and_then(|k| optional_reg(k.get_value(info.prog_id)).ok().flatten())
                .is_some();

        let registered_open_with = progid_ready && owp_present;
        let is_user_default = is_extension_user_default(classes_root, check_user_choice, info.extension, info.prog_id);

        out.push(AssocExtensionStatus {
            extension: info.extension.to_string(),
            prog_id: info.prog_id.to_string(),
            registered_open_with,
            is_user_default,
        });
    }

    out
}

#[cfg(windows)]
fn is_extension_user_default(
    classes_root: &windows_registry::Key,
    check_user_choice: bool,
    ext: &str,
    expected_prog_id: &str,
) -> bool {
    if check_user_choice
        && let Some(chosen) = read_user_choice_progid(ext)
    {
        return chosen.eq_ignore_ascii_case(expected_prog_id);
    }

    optional_reg(classes_root.open(ext))
        .ok()
        .flatten()
        .and_then(|k| k.get_string("").ok())
        .is_some_and(|val| val.eq_ignore_ascii_case(expected_prog_id))
}

#[cfg(windows)]
fn read_user_choice_progid(ext: &str) -> Option<String> {
    use windows_registry::CURRENT_USER;

    let path = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice"
    );
    let key = optional_reg(CURRENT_USER.open(&path)).ok().flatten()?;
    let prog_id = key.get_string("ProgId").ok()?;
    let trimmed = prog_id.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(not(windows))]
#[must_use]
pub fn query_association_status(extensions: &[String]) -> Vec<AssocExtensionStatus> {
    empty_statuses(extensions)
}

fn resolve_query_extensions(extensions: &[String]) -> Vec<String> {
    if extensions.is_empty() {
        SUPPORTED_ASSOC_EXTENSIONS
            .iter()
            .map(|ext| (*ext).to_string())
            .collect()
    } else {
        extensions
            .iter()
            .map(|ext| normalize_extension(ext))
            .filter(|ext| !ext.is_empty())
            .collect()
    }
}

fn empty_statuses(extensions: &[String]) -> Vec<AssocExtensionStatus> {
    resolve_query_extensions(extensions)
        .into_iter()
        .filter_map(|ext| {
            let info = lookup_ext_info(&ext)?;
            Some(AssocExtensionStatus {
                extension: info.extension.to_string(),
                prog_id: info.prog_id.to_string(),
                registered_open_with: false,
                is_user_default: false,
            })
        })
        .collect()
}

/// Opens the Windows 10/11 Default Apps Settings page directly to NanoArchive's Per-User entry.
#[cfg(windows)]
pub fn open_windows_default_apps_page() -> ArchiveResult<()> {
    use windows::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_core::{HSTRING, PCWSTR, w};

    const SW_SHOWNORMAL_RAW: i32 = 1;

    let uri = HSTRING::from(DEFAULT_APPS_SETTINGS_URI);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        lpVerb: w!("open"),
        lpFile: PCWSTR(uri.as_ptr()),
        nShow: SW_SHOWNORMAL_RAW,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|err| {
        ArchiveError::Other(format!(
            "ShellExecuteExW failed to open Default Apps settings: {err}"
        ))
    })
}

#[cfg(not(windows))]
pub fn open_windows_default_apps_page() -> ArchiveResult<()> {
    Err(ArchiveError::Other(
        "Windows Default Apps page is only available on Windows".to_string(),
    ))
}

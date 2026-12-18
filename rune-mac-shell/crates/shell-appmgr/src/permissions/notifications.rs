//! Read-only per-application Windows 11 notification state auditor via
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings`.
//!
//! Writes to per-app `Enabled` values are deliberately avoided so Windows Push Notification
//! (`WpnUserService`) never silently drops notifications; users adjust notification rules via
//! `ms-settings:notifications`.

use std::collections::HashMap;

use crate::model::{AppPrivacyEntry, AppRecord, PrivacyAccessState, PrivacyCapability};

/// Registry path under `HKCU` containing per-application Windows notification settings.
pub const NOTIFICATIONS_SETTINGS_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";

/// Queries per-app notification enabled states for discovered apps.
/// Returns a map from `app_id -> (registry_subkey_name, allowed)`.
pub fn query_app_notification_settings(apps: &[AppRecord]) -> HashMap<String, (String, bool)> {
    #[cfg(windows)]
    {
        query_app_notification_settings_under(
            windows_registry::CURRENT_USER,
            NOTIFICATIONS_SETTINGS_SUBKEY,
            apps,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = apps;
        HashMap::new()
    }
}

/// Converts discovered notification registry entries into read-only [`AppPrivacyEntry`] rows.
pub fn query_notification_privacy_entries(apps: &[AppRecord]) -> Vec<AppPrivacyEntry> {
    let map = query_app_notification_settings(apps);
    apps.iter()
        .filter_map(|app| {
            let (_, enabled) = map.get(&app.id)?;
            Some(AppPrivacyEntry {
                app_id: Some(app.id.clone()),
                app_name: app.name.clone(),
                capability: PrivacyCapability::Notifications,
                state: if *enabled {
                    PrivacyAccessState::Allowed
                } else {
                    PrivacyAccessState::Denied
                },
                last_used_unix_secs: None,
                is_live: false,
                can_toggle_directly: false,
                settings_uri: "ms-settings:notifications".to_owned(),
            })
        })
        .collect()
}

#[cfg(windows)]
fn query_app_notification_settings_under(
    root: &windows_registry::Key,
    base_subkey: &str,
    apps: &[AppRecord],
) -> HashMap<String, (String, bool)> {
    let mut out = HashMap::new();
    let Ok(base) = root.open(base_subkey) else {
        return out;
    };
    let Ok(subkeys) = base.keys() else {
        return out;
    };

    for subkey in subkeys {
        let Ok(app_key) = base.open(&subkey) else {
            continue;
        };
        // Absent `Enabled` DWORD means notifications are enabled by default in Windows 11.
        let enabled = app_key.get_u32("Enabled").map(|v| v != 0).unwrap_or(true);
        if let Some(matched) = match_app_by_notification_key(&subkey, apps) {
            out.entry(matched.id.clone())
                .or_insert_with(|| (subkey, enabled));
        }
    }
    out
}

#[cfg(windows)]
fn match_app_by_notification_key<'a>(
    subkey: &str,
    apps: &'a [AppRecord],
) -> Option<&'a AppRecord> {
    let lower = subkey.to_ascii_lowercase();
    let pfn_part = lower.split('!').next().unwrap_or(&lower);
    if let Some(found) = apps.iter().find(|a| {
        a.package_family_name
            .as_deref()
            .is_some_and(|pfn| pfn.eq_ignore_ascii_case(pfn_part))
    }) {
        return Some(found);
    }

    let exe_norm = lower.replace('/', "\\");
    if let Some(found) = apps.iter().find(|a| {
        a.executable_path.as_deref().is_some_and(|exe| {
            let e = exe.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
            e == exe_norm || (!e.is_empty() && exe_norm.ends_with(&e))
        })
    }) {
        return Some(found);
    }

    // Match trailing executable filename (e.g. `Microsoft.Edge` or `...\\QQ.exe`).
    let leaf = exe_norm.rsplit('\\').next().unwrap_or(&exe_norm);
    let leaf_stem = leaf.strip_suffix(".exe").unwrap_or(leaf);
    if leaf_stem.len() >= 3
        && let Some(found) = apps.iter().find(|a| {
            a.executable_path
                .as_deref()
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .is_some_and(|stem| stem.eq_ignore_ascii_case(leaf_stem))
        })
    {
        return Some(found);
    }

    None
}

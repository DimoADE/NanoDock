//! Windows CapabilityAccessManager `ConsentStore` privacy auditor and UWP consent toggle.
//!
//! Uses `windows-registry` exclusively (zero raw Win32 registry FFI).

use std::path::Path;

use crate::model::{
    AppMgrError, AppMgrResult, AppPrivacyEntry, AppRecord, PrivacyAccessState, PrivacyCapability,
};

/// Registry path under `HKCU` containing per-capability privacy access records.
pub const CONSENT_STORE_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

/// Seconds between Windows FILETIME epoch (1601-01-01) and Unix epoch (1970-01-01).
const WINDOWS_TO_UNIX_EPOCH_SECS: u64 = 11_644_473_600;
/// Number of 100-nanosecond ticks in one second.
const TICKS_PER_SECOND: u64 = 10_000_000;

/// All privacy capabilities audited in `ConsentStore` (aligned with Windows 11 App Permissions).
pub(crate) const ALL_CAPABILITIES: [PrivacyCapability; 27] = [
    PrivacyCapability::Location,
    PrivacyCapability::Webcam,
    PrivacyCapability::Microphone,
    PrivacyCapability::VoiceActivation,
    PrivacyCapability::Notifications,
    PrivacyCapability::AccountInfo,
    PrivacyCapability::Contacts,
    PrivacyCapability::Calendar,
    PrivacyCapability::PhoneCalls,
    PrivacyCapability::CallHistory,
    PrivacyCapability::Email,
    PrivacyCapability::Tasks,
    PrivacyCapability::Messaging,
    PrivacyCapability::Radios,
    PrivacyCapability::OtherDevices,
    PrivacyCapability::AppDiagnostics,
    PrivacyCapability::AutomaticFileDownloads,
    PrivacyCapability::Documents,
    PrivacyCapability::DownloadsFolder,
    PrivacyCapability::MusicLibrary,
    PrivacyCapability::Pictures,
    PrivacyCapability::Videos,
    PrivacyCapability::FileSystem,
    PrivacyCapability::ScreenshotBorders,
    PrivacyCapability::ScreenCapture,
    PrivacyCapability::TextImageGeneration,
    PrivacyCapability::Passkeys,
];

/// Returns the `ConsentStore` subkey name for a privacy capability.
pub(crate) const fn capability_consent_subkey(cap: PrivacyCapability) -> &'static str {
    match cap {
        PrivacyCapability::Location => "location",
        PrivacyCapability::Webcam => "webcam",
        PrivacyCapability::Microphone => "microphone",
        PrivacyCapability::VoiceActivation => "voiceActivation",
        PrivacyCapability::Notifications => "userNotificationListener",
        PrivacyCapability::AccountInfo => "userAccountInformation",
        PrivacyCapability::Contacts => "contacts",
        PrivacyCapability::Calendar => "appointments",
        PrivacyCapability::PhoneCalls => "phoneCall",
        PrivacyCapability::CallHistory => "phoneCallHistory",
        PrivacyCapability::Email => "email",
        PrivacyCapability::Tasks => "userDataTasks",
        PrivacyCapability::Messaging => "chat",
        PrivacyCapability::Radios => "radios",
        PrivacyCapability::OtherDevices => "bluetooth",
        PrivacyCapability::AppDiagnostics => "appDiagnostics",
        PrivacyCapability::AutomaticFileDownloads => "automaticFileDownloads",
        PrivacyCapability::Documents => "documentsLibrary",
        PrivacyCapability::DownloadsFolder => "downloadsFolder",
        PrivacyCapability::MusicLibrary => "musicLibrary",
        PrivacyCapability::Pictures => "picturesLibrary",
        PrivacyCapability::Videos => "videosLibrary",
        PrivacyCapability::FileSystem => "broadFileSystemAccess",
        PrivacyCapability::ScreenshotBorders => "graphicsCaptureWithoutBorder",
        PrivacyCapability::ScreenCapture => "graphicsCaptureProgrammatic",
        PrivacyCapability::TextImageGeneration => "systemAIModels",
        PrivacyCapability::Passkeys => "passkeys",
        PrivacyCapability::BackgroundApps => "backgroundApps",
    }
}

/// Returns the Windows Settings deep-link URI (`ms-settings:privacy-*`) for a capability.
pub const fn privacy_settings_uri(cap: PrivacyCapability) -> &'static str {
    match cap {
        PrivacyCapability::Location => "ms-settings:privacy-location",
        PrivacyCapability::Webcam => "ms-settings:privacy-webcam",
        PrivacyCapability::Microphone => "ms-settings:privacy-microphone",
        PrivacyCapability::VoiceActivation => "ms-settings:privacy-voiceactivation",
        PrivacyCapability::Notifications => "ms-settings:notifications",
        PrivacyCapability::AccountInfo => "ms-settings:privacy-accountinfo",
        PrivacyCapability::Contacts => "ms-settings:privacy-contacts",
        PrivacyCapability::Calendar => "ms-settings:privacy-calendar",
        PrivacyCapability::PhoneCalls => "ms-settings:privacy-phonecalls",
        PrivacyCapability::CallHistory => "ms-settings:privacy-callhistory",
        PrivacyCapability::Email => "ms-settings:privacy-email",
        PrivacyCapability::Tasks => "ms-settings:privacy-tasks",
        PrivacyCapability::Messaging => "ms-settings:privacy-messaging",
        PrivacyCapability::Radios => "ms-settings:privacy-radios",
        PrivacyCapability::OtherDevices => "ms-settings:privacy-customdevices",
        PrivacyCapability::AppDiagnostics => "ms-settings:privacy-appdiagnostics",
        PrivacyCapability::AutomaticFileDownloads => "ms-settings:privacy-automaticfiledownloads",
        PrivacyCapability::Documents => "ms-settings:privacy-documents",
        PrivacyCapability::DownloadsFolder => "ms-settings:privacy-downloadsfolder",
        PrivacyCapability::MusicLibrary => "ms-settings:privacy-musiclibrary",
        PrivacyCapability::Pictures => "ms-settings:privacy-pictures",
        PrivacyCapability::Videos => "ms-settings:privacy-videos",
        PrivacyCapability::FileSystem => "ms-settings:privacy-broadfilesystemaccess",
        PrivacyCapability::ScreenshotBorders => "ms-settings:privacy-graphicscapturewithoutborder",
        PrivacyCapability::ScreenCapture => "ms-settings:privacy-graphicscaptureprogrammatic",
        PrivacyCapability::TextImageGeneration => "ms-settings:privacy-general",
        PrivacyCapability::Passkeys => "ms-settings:savedpasskeys",
        PrivacyCapability::BackgroundApps => "ms-settings:privacy-backgroundapps",
    }
}

/// Converts a Windows FILETIME (100-nanosecond intervals since 1601-01-01 UTC) to Unix epoch seconds.
///
/// Returns `None` for zero or timestamps preceding 1970-01-01 UTC.
pub fn filetime_100ns_to_unix_secs(ft: u64) -> Option<u64> {
    if ft == 0 {
        return None;
    }
    let total_secs = ft / TICKS_PER_SECOND;
    total_secs.checked_sub(WINDOWS_TO_UNIX_EPOCH_SECS)
}

/// Decodes a `ConsentStore\<cap>\NonPackaged` subkey name into a normal Windows filesystem path.
///
/// Windows encodes backslashes as `#` inside `NonPackaged` subkey names
/// (e.g. `C:#Program Files#App#app.exe` -> `C:\Program Files\App\app.exe`).
pub fn decode_non_packaged_key(raw: &str) -> String {
    raw.replace('#', "\\")
}

/// Evaluates consent state, last-used Unix timestamp, and live sensor status from registry values.
pub(crate) fn evaluate_consent_state(
    value: Option<&str>,
    last_used_start: u64,
    last_used_stop: u64,
) -> (PrivacyAccessState, Option<u64>, bool) {
    let is_live = last_used_start > 0 && last_used_stop == 0;
    let last_used_unix_secs = filetime_100ns_to_unix_secs(last_used_start);
    let state = if is_live {
        PrivacyAccessState::InUse
    } else {
        match value.map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("Allow") => PrivacyAccessState::Allowed,
            Some(v) if v.eq_ignore_ascii_case("Deny") => PrivacyAccessState::Denied,
            _ => PrivacyAccessState::Unknown,
        }
    };
    (state, last_used_unix_secs, is_live)
}

/// Queries `HKCU\...\CapabilityAccessManager\ConsentStore` across all monitored capabilities
/// plus per-app Windows notification settings, and correlates entries with discovered `AppRecord` entries.
pub fn query_privacy_entries(apps: &[AppRecord]) -> Vec<AppPrivacyEntry> {
    #[cfg(windows)]
    {
        let mut entries =
            query_privacy_entries_under(windows_registry::CURRENT_USER, CONSENT_STORE_SUBKEY, apps);
        for notif in super::notifications::query_notification_privacy_entries(apps) {
            if !entries.iter().any(|e| {
                e.app_id == notif.app_id && e.capability == PrivacyCapability::Notifications
            }) {
                entries.push(notif);
            }
        }
        entries
    }
    #[cfg(not(windows))]
    {
        let _ = apps;
        Vec::new()
    }
}

/// Directly toggles a UWP/MSIX packaged app's consent (`Allow` / `Deny`) in `ConsentStore`.
///
/// Desktop (`NonPackaged`) apps cannot be safely toggled directly via registry and return an
/// `InvalidInput` error guiding the caller to open `privacy_settings_uri(cap)`.
pub fn set_uwp_privacy_consent(
    package_family_name: &str,
    cap: PrivacyCapability,
    allow: bool,
) -> AppMgrResult<()> {
    validate_uwp_package_family_name(package_family_name, cap)?;
    #[cfg(windows)]
    {
        set_uwp_privacy_consent_under(
            windows_registry::CURRENT_USER,
            CONSENT_STORE_SUBKEY,
            package_family_name,
            cap,
            allow,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (package_family_name, cap, allow);
        Err(AppMgrError::CommandFailed(
            "ConsentStore registry is only available on Windows".into(),
        ))
    }
}

fn validate_uwp_package_family_name(
    package_family_name: &str,
    cap: PrivacyCapability,
) -> AppMgrResult<&str> {
    let trimmed = package_family_name.trim();
    let uri = privacy_settings_uri(cap);
    if trimmed.is_empty() {
        return Err(AppMgrError::InvalidInput(format!(
            "empty package family name; open {uri} to manage desktop privacy permissions"
        )));
    }
    if trimmed.eq_ignore_ascii_case("NonPackaged")
        || trimmed.contains('#')
        || trimmed.contains(':')
        || trimmed.contains('\\')
        || trimmed.contains('/')
        || trimmed.contains("..")
    {
        return Err(AppMgrError::InvalidInput(format!(
            "direct consent toggle is only supported for UWP/MSIX packages; open {uri}"
        )));
    }
    Ok(trimmed)
}

#[cfg(windows)]
pub(crate) fn query_privacy_entries_under(
    root: &windows_registry::Key,
    base_subkey: &str,
    apps: &[AppRecord],
) -> Vec<AppPrivacyEntry> {
    let mut entries = Vec::new();
    for cap in ALL_CAPABILITIES {
        let cap_path = format!(r"{base_subkey}\{}", capability_consent_subkey(cap));
        let Ok(cap_key) = root.open(&cap_path) else {
            continue;
        };
        collect_capability_entries(&cap_key, cap, apps, &mut entries);
    }

    entries.sort_by(|a, b| {
        b.is_live
            .cmp(&a.is_live)
            .then_with(|| b.last_used_unix_secs.cmp(&a.last_used_unix_secs))
            .then_with(|| a.app_name.to_ascii_lowercase().cmp(&b.app_name.to_ascii_lowercase()))
    });
    entries
}

#[cfg(windows)]
fn collect_capability_entries(
    cap_key: &windows_registry::Key,
    cap: PrivacyCapability,
    apps: &[AppRecord],
    out: &mut Vec<AppPrivacyEntry>,
) {
    let Ok(subkeys) = cap_key.keys() else {
        return;
    };

    for subkey_name in subkeys {
        if subkey_name.eq_ignore_ascii_case("NonPackaged") {
            if let Ok(non_pkg_key) = cap_key.open(&subkey_name) {
                collect_non_packaged_entries(&non_pkg_key, cap, apps, out);
            }
            continue;
        }

        let Ok(app_key) = cap_key.open(&subkey_name) else {
            continue;
        };
        if let Some(entry) = read_uwp_entry(&app_key, &subkey_name, cap, apps) {
            out.push(entry);
        }
    }
}

#[cfg(windows)]
fn collect_non_packaged_entries(
    non_pkg_key: &windows_registry::Key,
    cap: PrivacyCapability,
    apps: &[AppRecord],
    out: &mut Vec<AppPrivacyEntry>,
) {
    let Ok(subkeys) = non_pkg_key.keys() else {
        return;
    };
    for raw_key in subkeys {
        let Ok(app_key) = non_pkg_key.open(&raw_key) else {
            continue;
        };
        if let Some(entry) = read_non_packaged_entry(&app_key, &raw_key, cap, apps) {
            out.push(entry);
        }
    }
}

#[cfg(windows)]
fn read_uwp_entry(
    key: &windows_registry::Key,
    package_family_name: &str,
    cap: PrivacyCapability,
    apps: &[AppRecord],
) -> Option<AppPrivacyEntry> {
    let value = key.get_string("Value").ok();
    let start = key.get_u64("LastUsedTimeStart").unwrap_or(0);
    let stop = key.get_u64("LastUsedTimeStop").unwrap_or(0);
    let matched = find_app_by_package_family(apps, package_family_name);

    if value.is_none() && start == 0 && matched.is_none() {
        return None;
    }

    let (state, last_used_unix_secs, is_live) =
        evaluate_consent_state(value.as_deref(), start, stop);
    let (app_id, app_name) = match matched {
        Some(app) => (Some(app.id.clone()), app.name.clone()),
        None => (None, friendly_name_from_package_family(package_family_name)),
    };

    Some(AppPrivacyEntry {
        app_id,
        app_name,
        capability: cap,
        state,
        last_used_unix_secs,
        is_live,
        can_toggle_directly: true,
        settings_uri: privacy_settings_uri(cap).to_string(),
    })
}

#[cfg(windows)]
fn read_non_packaged_entry(
    key: &windows_registry::Key,
    raw_key: &str,
    cap: PrivacyCapability,
    apps: &[AppRecord],
) -> Option<AppPrivacyEntry> {
    let value = key.get_string("Value").ok();
    let start = key.get_u64("LastUsedTimeStart").unwrap_or(0);
    let stop = key.get_u64("LastUsedTimeStop").unwrap_or(0);
    let decoded = decode_non_packaged_key(raw_key);
    let matched = find_app_by_path(apps, Path::new(&decoded));

    if value.is_none() && start == 0 && matched.is_none() {
        return None;
    }

    let (state, last_used_unix_secs, is_live) =
        evaluate_consent_state(value.as_deref(), start, stop);
    let (app_id, app_name) = match matched {
        Some(app) => (Some(app.id.clone()), app.name.clone()),
        None => (None, friendly_name_from_exe_path(&decoded)),
    };

    Some(AppPrivacyEntry {
        app_id,
        app_name,
        capability: cap,
        state,
        last_used_unix_secs,
        is_live,
        can_toggle_directly: false,
        settings_uri: privacy_settings_uri(cap).to_string(),
    })
}

#[cfg(windows)]
pub(crate) fn set_uwp_privacy_consent_under(
    root: &windows_registry::Key,
    base_subkey: &str,
    package_family_name: &str,
    cap: PrivacyCapability,
    allow: bool,
) -> AppMgrResult<()> {
    let clean = validate_uwp_package_family_name(package_family_name, cap)?;
    let full_path = format!(
        r"{base_subkey}\{}\{clean}",
        capability_consent_subkey(cap)
    );
    let key = root
        .create(&full_path)
        .map_err(|e| AppMgrError::Io(format!("failed to open/create ConsentStore key {full_path}: {e}")))?;
    let val = if allow { "Allow" } else { "Deny" };
    key.set_string("Value", val)
        .map_err(|e| AppMgrError::Io(format!("failed to write ConsentStore Value under {full_path}: {e}")))
}

fn find_app_by_package_family<'a>(
    apps: &'a [AppRecord],
    package_family_name: &str,
) -> Option<&'a AppRecord> {
    apps.iter().find(|app| {
        app.package_family_name
            .as_deref()
            .is_some_and(|pfn| pfn.eq_ignore_ascii_case(package_family_name))
    })
}

fn find_app_by_path<'a>(apps: &'a [AppRecord], decoded_path: &Path) -> Option<&'a AppRecord> {
    let target = normalize_path_str(decoded_path);
    if target.is_empty() {
        return None;
    }

    // First pass: exact executable path match.
    if let Some(exact) = apps.iter().find(|app| {
        app.executable_path
            .as_deref()
            .is_some_and(|exe| normalize_path_str(exe) == target)
    }) {
        return Some(exact);
    }

    // Second pass: executable resides inside the app's install directory.
    apps.iter().find(|app| {
        app.install_dir.as_deref().is_some_and(|dir| {
            let norm_dir = normalize_path_str(dir);
            !norm_dir.is_empty()
                && (target == norm_dir
                    || target
                        .strip_prefix(&norm_dir)
                        .is_some_and(|rest| rest.starts_with('\\')))
        })
    })
}

fn normalize_path_str(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    s.trim_end_matches('\\').to_ascii_lowercase()
}

fn friendly_name_from_package_family(pfn: &str) -> String {
    let base = pfn.split('_').next().unwrap_or(pfn);
    let tail = base.rsplit('.').next().unwrap_or(base);
    if tail.is_empty() {
        pfn.to_string()
    } else {
        tail.to_string()
    }
}

fn friendly_name_from_exe_path(decoded: &str) -> String {
    let path = Path::new(decoded);
    path.file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| decoded.to_string())
}

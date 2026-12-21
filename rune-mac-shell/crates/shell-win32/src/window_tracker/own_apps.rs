//! Registry of in-process managed application windows (e.g. NanoDock Settings, NanoFiles,
//! Widget Gallery) that should behave like regular user application windows in the Dock,
//! WindowTracker, Genie animations, Smart Dodge, and live glass backdrop capture while shell
//! overlays (Dock, MenuBar, Popovers, CenterMist, Spotlight, etc.) remain excluded.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};

/// Stable Dock / WindowTracker app ID for the NanoDock Settings window.
pub const OWN_APP_ID_SETTINGS: &str = "nanodock.settings";
/// Stable Dock / WindowTracker app ID for the NanoFiles window.
pub const OWN_APP_ID_FILES: &str = "nanodock.files";
/// Stable Dock / WindowTracker app ID for all NanoMonitor windows.
pub const OWN_APP_ID_MONITOR: &str = "nanodock.monitor";
/// Stable Dock / WindowTracker app ID for the NanoDock Widget Gallery window.
pub const OWN_APP_ID_WIDGETS: &str = "nanodock.widgets";
/// Stable Dock / WindowTracker app ID for the NanoSearch window.
pub const OWN_APP_ID_SEARCH: &str = "nanodock.search";
/// Stable Dock / WindowTracker app ID for the NanoAppManager window.
pub const OWN_APP_ID_APPMGR: &str = "nanodock.appmgr";
/// Stable Dock / WindowTracker app ID for NanoArchive windows.
pub const OWN_APP_ID_ARCHIVE: &str = "nanodock.archive";

/// Identity metadata for an in-process top-level application window managed by NanoDock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnAppWindowSpec {
    /// Canonical app ID (e.g. [`OWN_APP_ID_SETTINGS`], [`OWN_APP_ID_FILES`]).
    pub app_id: String,
    /// User-facing application title shown in Dock tooltips, WindowFan, and MenuBar.
    pub app_name: String,
}

impl OwnAppWindowSpec {
    pub fn new(app_id: impl Into<String>, app_name: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
        }
    }
}

fn registry() -> &'static RwLock<HashMap<isize, OwnAppWindowSpec>> {
    static REGISTRY: OnceLock<RwLock<HashMap<isize, OwnAppWindowSpec>>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Registers an in-process top-level application window so WindowTracker, Dock, Genie, Smart
/// Dodge, and live backdrop capture treat it as a normal user application window.
pub fn register_own_app_window(hwnd: isize, spec: OwnAppWindowSpec) {
    if hwnd == 0 {
        return;
    }
    let mut guard = registry().write().unwrap_or_else(|e| e.into_inner());
    guard.insert(hwnd, spec);
}

/// Unregisters a previously registered in-process application window on close / teardown.
pub fn unregister_own_app_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let mut guard = registry().write().unwrap_or_else(|e| e.into_inner());
    guard.remove(&hwnd);
}

/// Returns `true` when `hwnd` is a registered in-process application window.
#[inline]
pub fn is_own_app_window(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let guard = registry().read().unwrap_or_else(|e| e.into_inner());
    guard.contains_key(&hwnd)
}

/// Looks up the identity metadata for a registered in-process application window.
pub fn own_app_window_spec(hwnd: isize) -> Option<OwnAppWindowSpec> {
    if hwnd == 0 {
        return None;
    }
    let guard = registry().read().unwrap_or_else(|e| e.into_inner());
    guard.get(&hwnd).cloned()
}

/// Returns all currently registered HWNDs belonging to `app_id` (case-insensitive).
pub fn own_app_hwnds_for_id(app_id: &str) -> Vec<isize> {
    let guard = registry().read().unwrap_or_else(|e| e.into_inner());
    guard
        .iter()
        .filter(|(_, spec)| spec.app_id.eq_ignore_ascii_case(app_id))
        .map(|(&hwnd, _)| hwnd)
        .collect()
}

/// Returns `true` when `app_id` identifies an in-process NanoDock application window whose
/// entries must be grouped strictly by `app_id` rather than sharing the `shell-app.exe` path.
#[inline]
pub fn is_own_managed_app_id(app_id: &str) -> bool {
    let trimmed = app_id.trim();
    trimmed.eq_ignore_ascii_case(OWN_APP_ID_SETTINGS)
        || trimmed.eq_ignore_ascii_case(OWN_APP_ID_FILES)
        || trimmed.eq_ignore_ascii_case(OWN_APP_ID_MONITOR)
        || trimmed.eq_ignore_ascii_case(OWN_APP_ID_WIDGETS)
        || trimmed.eq_ignore_ascii_case(OWN_APP_ID_SEARCH)
        || trimmed.eq_ignore_ascii_case(OWN_APP_ID_APPMGR)
        || trimmed.eq_ignore_ascii_case(OWN_APP_ID_ARCHIVE)
}

/// Controls whether running `NanoFiles` (`OWN_APP_ID_FILES`) windows attach to a pinned
/// File Explorer / Finder Dock slot (so clicking & minimizing target the File Explorer icon
/// rather than spawning a separate icon or collapsing under `NanoDock`). Defaults to `true`.
static FILES_BINDS_TO_EXPLORER_PIN: AtomicBool = AtomicBool::new(true);

/// Configures whether running `NanoFiles` windows group under a pinned File Explorer / Finder slot.
pub fn set_files_binds_to_explorer_pin(enabled: bool) {
    FILES_BINDS_TO_EXPLORER_PIN.store(enabled, Ordering::Release);
}

/// Returns `true` when running `NanoFiles` windows should bind to a pinned File Explorer / Finder slot.
#[inline]
pub fn files_binds_to_explorer_pin() -> bool {
    FILES_BINDS_TO_EXPLORER_PIN.load(Ordering::Acquire)
}

/// Returns `true` when `entry` represents Windows File Explorer / Finder in the Dock.
#[inline]
pub fn is_explorer_dock_entry(entry: &crate::window_tracker::DockAppEntry) -> bool {
    crate::window_tracker::is_explorer_file_manager(
        &entry.app_id,
        &entry.title,
        entry.exe_path.as_deref(),
        entry.launch_path.as_deref(),
    )
}

/// Returns `true` when `hwnd` belongs to our own process and is a shell overlay (i.e. NOT one of
/// the registered in-process user application windows).
pub(crate) fn is_own_shell_overlay_hwnd(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || !crate::explorer_guard::is_own_process_hwnd(hwnd) {
        return false;
    }
    let raw = hwnd.0 as isize;
    if is_own_app_window(raw) {
        return false;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    root.0.is_null() || !is_own_app_window(root.0 as isize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_lookup_and_unregister_own_app_window() {
        let hwnd = 0x55AA_1001_isize;
        unregister_own_app_window(hwnd);
        assert!(!is_own_app_window(hwnd));
        assert!(own_app_window_spec(hwnd).is_none());

        register_own_app_window(hwnd, OwnAppWindowSpec::new(OWN_APP_ID_SETTINGS, "NanoDock"));
        assert!(is_own_app_window(hwnd));
        let spec = own_app_window_spec(hwnd).expect("registered spec");
        assert_eq!(spec.app_id, OWN_APP_ID_SETTINGS);
        assert_eq!(spec.app_name, "NanoDock");
        assert!(own_app_hwnds_for_id(OWN_APP_ID_SETTINGS).contains(&hwnd));

        unregister_own_app_window(hwnd);
        assert!(!is_own_app_window(hwnd));
    }

    #[test]
    fn recognizes_own_managed_app_ids_case_insensitively() {
        assert!(is_own_managed_app_id(OWN_APP_ID_SETTINGS));
        assert!(is_own_managed_app_id("NanoDock.Files"));
        assert!(is_own_managed_app_id("NANODOCK.WIDGETS"));
        assert!(!is_own_managed_app_id("microsoft.windows.explorer"));
    }

    #[test]
    fn same_exe_own_apps_stay_distinct_in_dock_merge_and_icon_cache() {
        use std::path::PathBuf;

        use crate::icon_cache::IconCacheKey;
        use crate::window_tracker::{RunningWindowInfo, merge_pinned_and_running};

        let shared_exe = PathBuf::from(r"C:\Program Files\NanoDock\shell-app.exe");
        let running = vec![
            RunningWindowInfo {
                hwnd: 0x1001,
                app_id: OWN_APP_ID_SETTINGS.to_string(),
                window_aumid: Some(OWN_APP_ID_SETTINGS.to_string()),
                process_aumid: None,
                title: "NanoDock".to_string(),
                app_name: "NanoDock".to_string(),
                exe_path: Some(shared_exe.clone()),
                profile_directory: None,
                is_minimized: false,
            },
            RunningWindowInfo {
                hwnd: 0x1002,
                app_id: OWN_APP_ID_FILES.to_string(),
                window_aumid: Some(OWN_APP_ID_FILES.to_string()),
                process_aumid: None,
                title: "NanoFiles".to_string(),
                app_name: "NanoFiles".to_string(),
                exe_path: Some(shared_exe),
                profile_directory: None,
                is_minimized: true,
            },
        ];

        let flashing = std::collections::HashSet::new();
        let merged = merge_pinned_and_running(&[], &running, 0x1001, &flashing);
        assert_eq!(merged.len(), 2, "Settings and NanoFiles must not merge into one Dock item");
        let settings = merged
            .iter()
            .find(|e| e.app_id == OWN_APP_ID_SETTINGS)
            .expect("settings entry");
        let files = merged
            .iter()
            .find(|e| e.app_id == OWN_APP_ID_FILES)
            .expect("files entry");
        assert_eq!(settings.title, "NanoDock");
        assert!(settings.is_active);
        assert_eq!(files.title, "NanoFiles");
        assert_eq!(files.windows.len(), 1);
        assert!(files.windows[0].is_minimized);

        let key_settings = IconCacheKey::for_dock_entry(settings, 256, true, None);
        let key_files = IconCacheKey::for_dock_entry(files, 256, true, None);
        assert_ne!(
            key_settings, key_files,
            "Settings and NanoFiles must not collide in the icon cache"
        );
    }

    #[test]
    fn nanofiles_binds_to_explorer_pin_and_nano_suite_apps_never_collapse_into_nanodock_pin() {
        use std::path::PathBuf;

        use crate::icon_cache::IconCacheKey;
        use crate::window_tracker::{PinnedShortcut, RunningWindowInfo, merge_pinned_and_running};

        set_files_binds_to_explorer_pin(true);
        let nanodock_exe = PathBuf::from(r"C:\Program Files\NanoDock\NanoDock.exe");
        let explorer_exe = PathBuf::from(r"C:\Windows\explorer.exe");

        let pinned = vec![
            PinnedShortcut {
                app_id: r"c:\windows\explorer.exe".to_string(),
                title: "FileExplorer".to_string(),
                exe_path: Some(explorer_exe.clone()),
                launch_path: explorer_exe,
                profile_directory: None,
            },
            PinnedShortcut {
                app_id: r"c:\program files\nanodock\nanodock.exe".to_string(),
                title: "NanoDock".to_string(),
                exe_path: Some(nanodock_exe.clone()),
                launch_path: nanodock_exe.clone(),
                profile_directory: None,
            },
        ];

        let mk_win = |hwnd: isize, id: &str, name: &str| RunningWindowInfo {
            hwnd,
            app_id: id.to_string(),
            window_aumid: Some(id.to_string()),
            process_aumid: None,
            title: name.to_string(),
            app_name: name.to_string(),
            exe_path: Some(nanodock_exe.clone()),
            profile_directory: None,
            is_minimized: false,
        };

        let running = vec![
            mk_win(0x2001, OWN_APP_ID_FILES, "NanoFiles"),
            mk_win(0x2002, OWN_APP_ID_MONITOR, "NanoMonitor"),
            mk_win(0x2003, OWN_APP_ID_SEARCH, "NanoSearch"),
            mk_win(0x2004, OWN_APP_ID_ARCHIVE, "NanoArchive"),
        ];

        let merged = merge_pinned_and_running(&pinned, &running, 0x2001, &std::collections::HashSet::new());
        // Slot 0 = FileExplorer (with NanoFiles window attached!),
        // Slot 1 = NanoDock (no suite windows attached!),
        // Slots 2..5 = NanoMonitor, NanoSearch, NanoArchive as independent items.
        assert_eq!(merged.len(), 5, "unexpected merged entries: {merged:?}");
        assert_eq!(merged[0].hwnds, vec![0x2001], "NanoFiles must attach to FileExplorer pin");
        assert!(merged[0].is_running);
        assert!(merged[0].is_active);
        assert!(
            merged[1].hwnds.is_empty(),
            "NanoDock pin must NOT absorb NanoFiles/NanoMonitor/NanoSearch/NanoArchive"
        );
        for (idx, expected_id) in [
            (2, OWN_APP_ID_MONITOR),
            (3, OWN_APP_ID_SEARCH),
            (4, OWN_APP_ID_ARCHIVE),
        ] {
            assert_eq!(merged[idx].app_id, expected_id);
            assert_eq!(merged[idx].hwnds.len(), 1);
            let k_suite = IconCacheKey::for_dock_entry(&merged[idx], 128, false, None);
            let k_dock = IconCacheKey::for_dock_entry(&merged[1], 128, false, None);
            assert_ne!(k_suite, k_dock, "{expected_id} must not collide with NanoDock icon cache");
        }
    }
}

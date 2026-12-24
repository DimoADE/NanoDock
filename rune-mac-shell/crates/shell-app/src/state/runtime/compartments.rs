//! Cohesive state compartments owned by [`super::types::ShellRuntime`].
//!
//! Splits the historically flat `ShellRuntime` hub into four well-bounded domains:
//! - [`PersistenceStores`]: on-disk stores, lock-free settings snapshot, and visit caches.
//! - [`OsTelemetryStore`]: cached OS/hardware telemetry snapshots and Control Center scan state.
//! - [`WindowRegistry`]: primary/secondary Rune `AppHandle`s and registered top-level HWNDs.
//! - [`LegacyLateHooks`]: late-bound `OnceLock` callback slots and type-erased `dyn Any` handles.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU64};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use rune::AppHandle;
use shell_ui::{AppsLauncherState, DockState, MenuBarState, PopoverState, SpotlightState};
use shell_win32::tray::TrayLayoutStore;
use shell_win32::{
    ActionCenterToast, AppsRecentStore, BadgeSeenStore, IconOverrideStore, MediaStatus, PinStore,
    RecentAppStore, RecycleBinStatus, ShellSettingsStore, SystemStatus, WifiStatus,
    initial_recycle_bin_status,
};

use super::types::{
    AppMgrAppearanceSyncFn, AppMgrOpenFn, AppMgrPrefsSyncFn, ArchiveAppearanceSyncFn,
    ArchiveCompressWizardFn, ArchiveExtractFn, ArchiveOpenFn, ArchivePrefsSyncFn,
    ArchiveQuickCompressFn, ArchiveTestFn, FilesAppearanceSyncFn, FilesPrefsSyncFn,
    MonitorOpenSyncFn, MonitorPrefsSyncFn, OpenFilesFn, OpenShellFolderFn, RevealFilesFn,
    SecondaryDesktopWidgetsSurfaceEntry, SecondaryMenuBarHandleEntry, ShotTriggerAction,
    SurfaceWakeFn,
};
use crate::os_services::{
    AppLaunchEntry, AudioOutputDevice, BluetoothDeviceEntry, BluetoothDevicesSnapshot,
    BluetoothStatusSnapshot, EthernetStatusSnapshot, HotspotStatusSnapshot, MediaPlaybackSnapshot,
    NetworkStatusSnapshot, OsServicesHub, PersonalizeSnapshot, PowerMeterSample,
    SystemNotificationsSnapshot, WifiNetworkEntry,
};

/// Persistent on-disk stores, lock-free settings snapshot, and file/badge visit caches.
pub struct PersistenceStores {
    pub tray_layout_store: Mutex<TrayLayoutStore>,
    pub pin_store: Mutex<PinStore>,
    pub recent_store: Mutex<RecentAppStore>,
    pub icon_override_store: Mutex<IconOverrideStore>,
    pub apps_recent_store: Mutex<AppsRecentStore>,
    pub settings_store: Mutex<ShellSettingsStore>,
    /// Lock-free read-optimized snapshot of persisted [`shell_win32::ShellSettings`], updated
    /// atomically on every [`super::types::ShellRuntime::commit_settings`] transaction.
    pub(crate) settings_snapshot_cache: arc_swap::ArcSwap<shell_win32::ShellSettings>,
    pub(in crate::state) badge_seen: Mutex<BadgeSeenStore>,
    pub files_visits: Mutex<Option<Vec<String>>>,
}

/// Cached OS telemetry snapshots, Control Center transient scan state, and WPN feeds.
pub struct OsTelemetryStore {
    pub last_system_status: RwLock<SystemStatus>,
    pub last_battery_sample: RwLock<Option<PowerMeterSample>>,
    pub last_media_status: RwLock<MediaStatus>,
    pub last_recycle_status: RwLock<RecycleBinStatus>,
    pub last_wifi_status: RwLock<WifiStatus>,
    pub last_network_status: RwLock<NetworkStatusSnapshot>,
    pub last_ethernet_status: RwLock<EthernetStatusSnapshot>,
    pub last_wifi_networks: RwLock<Vec<WifiNetworkEntry>>,
    pub last_wifi_radio_on: AtomicBool,
    pub last_bluetooth_status: RwLock<BluetoothStatusSnapshot>,
    pub last_bluetooth_devices: RwLock<BluetoothDevicesSnapshot>,
    pub last_bluetooth_nearby: RwLock<Vec<BluetoothDeviceEntry>>,
    pub cc_wifi_scanning: AtomicBool,
    pub cc_bt_scanning_nearby: AtomicBool,
    pub cc_wifi_connecting_ssid: RwLock<Option<String>>,
    pub cc_wifi_status_error: RwLock<Option<String>>,
    pub cc_wired_permission_hint: RwLock<Option<String>>,
    pub cc_bt_status_hint: RwLock<Option<String>>,
    pub cc_bt_connecting_ids: RwLock<HashSet<String>>,
    pub last_audio_outputs: RwLock<Vec<AudioOutputDevice>>,
    pub last_night_light: RwLock<Option<bool>>,
    pub last_energy_saver: RwLock<Option<bool>>,
    pub last_hotspot: RwLock<HotspotStatusSnapshot>,
    pub last_notifications: RwLock<SystemNotificationsSnapshot>,
    pub nc_collapsed_groups: RwLock<Vec<String>>,
    pub(in crate::state) nc_icon_warm_busy: AtomicBool,
    pub last_media_playback: RwLock<MediaPlaybackSnapshot>,
    pub last_personalize: RwLock<PersonalizeSnapshot>,
    pub discovered_uwp_apps: RwLock<Vec<AppLaunchEntry>>,
    pub(in crate::state) last_installed_apps_fingerprint: AtomicU64,
    pub(in crate::state) app_catalog_refresh_in_flight: AtomicBool,
    pub(in crate::state) os_services_hub: Mutex<Option<Arc<OsServicesHub>>>,
    pub last_brightness: AtomicU8,
    pub cc_sound_outputs_expanded: AtomicBool,
    pub cc_active_hmonitor: AtomicIsize,
    pub(in crate::state) latest_toasts: RwLock<Vec<ActionCenterToast>>,
    pub(in crate::state) latest_wpn_badges:
        RwLock<Vec<crate::os_services::wpn::wpndb::ActionCenterBadge>>,
    pub(in crate::state) wpn_notifications:
        RwLock<HashMap<u32, crate::os_services::wpn::WpnNotification>>,
}

impl OsTelemetryStore {
    pub(super) fn new(
        initial_status: SystemStatus,
        initial_personalize: PersonalizeSnapshot,
    ) -> Self {
        Self {
            last_system_status: RwLock::new(initial_status),
            last_battery_sample: RwLock::new(None),
            last_media_status: RwLock::new(MediaStatus::default()),
            last_recycle_status: RwLock::new(initial_recycle_bin_status()),
            // Populated asynchronously after Dock Frame 0 (`WlanOpenHandle` & `\\.\LCD`).
            last_wifi_status: RwLock::new(WifiStatus::default()),
            last_network_status: RwLock::new(NetworkStatusSnapshot::default()),
            last_ethernet_status: RwLock::new(EthernetStatusSnapshot::default()),
            last_wifi_networks: RwLock::new(Vec::new()),
            last_wifi_radio_on: AtomicBool::new(false),
            last_bluetooth_status: RwLock::new(BluetoothStatusSnapshot::default()),
            last_bluetooth_devices: RwLock::new(BluetoothDevicesSnapshot::default()),
            last_bluetooth_nearby: RwLock::new(Vec::new()),
            cc_wifi_scanning: AtomicBool::new(false),
            cc_bt_scanning_nearby: AtomicBool::new(false),
            cc_wifi_connecting_ssid: RwLock::new(None),
            cc_wifi_status_error: RwLock::new(None),
            cc_wired_permission_hint: RwLock::new(None),
            cc_bt_status_hint: RwLock::new(None),
            cc_bt_connecting_ids: RwLock::new(HashSet::new()),
            last_audio_outputs: RwLock::new(Vec::new()),
            last_night_light: RwLock::new(None),
            last_energy_saver: RwLock::new(None),
            last_hotspot: RwLock::new(HotspotStatusSnapshot::default()),
            last_notifications: RwLock::new(SystemNotificationsSnapshot::default()),
            nc_collapsed_groups: RwLock::new(Vec::new()),
            nc_icon_warm_busy: AtomicBool::new(false),
            last_media_playback: RwLock::new(MediaPlaybackSnapshot::default()),
            last_personalize: RwLock::new(initial_personalize),
            discovered_uwp_apps: RwLock::new(Vec::new()),
            last_installed_apps_fingerprint: AtomicU64::new(0),
            app_catalog_refresh_in_flight: AtomicBool::new(false),
            os_services_hub: Mutex::new(None),
            last_brightness: AtomicU8::new(u8::MAX),
            cc_sound_outputs_expanded: AtomicBool::new(false),
            cc_active_hmonitor: AtomicIsize::new(0),
            latest_toasts: RwLock::new(Vec::new()),
            latest_wpn_badges: RwLock::new(Vec::new()),
            wpn_notifications: RwLock::new(HashMap::new()),
        }
    }
}

/// Primary/secondary Rune `AppHandle`s, multi-instance window tables, and registered HWNDs.
pub struct WindowRegistry {
    pub menubar_handle: AppHandle<MenuBarState>,
    pub dock_handle: AppHandle<DockState>,
    pub popover_handle: AppHandle<PopoverState>,
    pub spotlight_handle: AppHandle<SpotlightState>,
    pub widget_gallery: OnceLock<AppHandle<shell_ui::popover::gallery_window::Gallery>>,
    pub add_apps_dialog: OnceLock<AppHandle<shell_ui::add_apps_dialog::AddAppsDialogState>>,
    pub onboarding_window: OnceLock<AppHandle<shell_ui::onboarding::OnboardingState>>,
    pub update_prompt_window: OnceLock<AppHandle<shell_ui::update_prompt::UpdatePromptState>>,
    pub settings_window: OnceLock<AppHandle<shell_ui::settings_window::SettingsState>>,
    pub monitor_window: OnceLock<AppHandle<shell_ui::monitor::NanoMonitorState>>,
    pub monitor_windows:
        Arc<Mutex<HashMap<isize, AppHandle<shell_ui::monitor::NanoMonitorState>>>>,
    pub settings_windows:
        Mutex<HashMap<isize, AppHandle<shell_ui::settings_window::SettingsState>>>,
    pub(in crate::state) apps_launcher_handle: Mutex<Option<AppHandle<AppsLauncherState>>>,
    pub(in crate::state) secondary_menubar_handles:
        RwLock<HashMap<isize, SecondaryMenuBarHandleEntry>>,
    pub(crate) desktop_widgets_surface_wake:
        OnceLock<shell_compositor::DesktopWidgetsSurfaceWakeHandle>,
    pub(crate) desktop_widgets_handle:
        OnceLock<AppHandle<shell_ui::widget_renderer::DesktopWidgetsState>>,
    pub(crate) secondary_desktop_widgets_surfaces:
        RwLock<HashMap<isize, SecondaryDesktopWidgetsSurfaceEntry>>,
    pub island_handle: OnceLock<AppHandle<shell_ui::island::NanoIslandState>>,
    /// Live top MenuBar window `HWND` (registered on window creation).
    pub menubar_hwnd: AtomicIsize,
    /// Live bottom Dock window `HWND` (registered on window creation).
    pub dock_hwnd: AtomicIsize,
    pub popover_hwnd: AtomicIsize,
    pub center_mist_hwnd: AtomicIsize,
    pub volume_hud_hwnd: AtomicIsize,
    pub island_hwnd: AtomicIsize,
}

impl WindowRegistry {
    pub(super) fn new(
        menubar_handle: AppHandle<MenuBarState>,
        dock_handle: AppHandle<DockState>,
        popover_handle: AppHandle<PopoverState>,
        spotlight_handle: AppHandle<SpotlightState>,
    ) -> Self {
        Self {
            menubar_handle,
            dock_handle,
            popover_handle,
            spotlight_handle,
            widget_gallery: OnceLock::new(),
            add_apps_dialog: OnceLock::new(),
            onboarding_window: OnceLock::new(),
            update_prompt_window: OnceLock::new(),
            settings_window: OnceLock::new(),
            monitor_window: OnceLock::new(),
            monitor_windows: Arc::new(Mutex::new(HashMap::new())),
            settings_windows: Mutex::new(HashMap::new()),
            apps_launcher_handle: Mutex::new(None),
            secondary_menubar_handles: RwLock::new(HashMap::new()),
            desktop_widgets_surface_wake: OnceLock::new(),
            desktop_widgets_handle: OnceLock::new(),
            secondary_desktop_widgets_surfaces: RwLock::new(HashMap::new()),
            island_handle: OnceLock::new(),
            menubar_hwnd: AtomicIsize::new(0),
            dock_hwnd: AtomicIsize::new(0),
            popover_hwnd: AtomicIsize::new(0),
            center_mist_hwnd: AtomicIsize::new(0),
            volume_hud_hwnd: AtomicIsize::new(0),
            island_hwnd: AtomicIsize::new(0),
        }
    }
}

/// Consolidated legacy late-bound `OnceLock` callback hooks and `dyn Any` controller slots.
///
/// New cross-subsystem integrations should prefer typed command buses or trait hooks rather than
/// adding slots here.
#[derive(Default)]
pub struct LegacyLateHooks {
    pub monitor_service_ctrl: OnceLock<Arc<dyn std::any::Any + Send + Sync>>,
    pub monitor_prefs_sync_cb: OnceLock<MonitorPrefsSyncFn>,
    pub monitor_open_sync_cb: OnceLock<MonitorOpenSyncFn>,
    pub monitor_shutdown_cb: OnceLock<SurfaceWakeFn>,
    pub shortcut_reload_cb: OnceLock<SurfaceWakeFn>,
    pub shortcut_statuses_cb: OnceLock<
        Arc<
            dyn Fn() -> [shell_ui::settings_window::ShortcutStatus;
                    shell_win32::SHORTCUT_ACTION_COUNT]
                + Send
                + Sync,
        >,
    >,
    pub shortcut_recording_cb: OnceLock<Arc<dyn Fn(Option<usize>) + Send + Sync>>,
    pub new_settings_cb: OnceLock<Arc<dyn Fn(Option<usize>) + Send + Sync>>,
    pub new_monitor_cb:
        OnceLock<Arc<dyn Fn(Option<shell_ui::monitor::MonitorTab>) + Send + Sync>>,
    pub files_prefs_sync_cb: OnceLock<FilesPrefsSyncFn>,
    pub files_archive_enabled_sync_cb: OnceLock<Arc<dyn Fn(bool) + Send + Sync>>,
    pub files_appearance_sync_cb: OnceLock<FilesAppearanceSyncFn>,
    pub open_files_cb: OnceLock<OpenFilesFn>,
    pub open_new_files_cb: OnceLock<OpenFilesFn>,
    pub reveal_files_cb: OnceLock<RevealFilesFn>,
    pub open_shell_folder_cb: OnceLock<OpenShellFolderFn>,
    pub archive_prefs_sync_cb: OnceLock<ArchivePrefsSyncFn>,
    pub archive_appearance_sync_cb: OnceLock<ArchiveAppearanceSyncFn>,
    pub archive_open_cb: OnceLock<ArchiveOpenFn>,
    pub archive_smart_extract_cb: OnceLock<Arc<dyn Fn(PathBuf) + Send + Sync>>,
    pub archive_compress_wizard_cb: OnceLock<ArchiveCompressWizardFn>,
    pub archive_extract_cb: OnceLock<ArchiveExtractFn>,
    pub archive_quick_compress_cb: OnceLock<ArchiveQuickCompressFn>,
    pub archive_test_cb: OnceLock<ArchiveTestFn>,
    pub archive_shutdown_cb: OnceLock<SurfaceWakeFn>,
    pub archive_ipc_server: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    pub appmgr_open_cb: OnceLock<AppMgrOpenFn>,
    pub appmgr_prefs_sync_cb: OnceLock<AppMgrPrefsSyncFn>,
    pub appmgr_appearance_sync_cb: OnceLock<AppMgrAppearanceSyncFn>,
    pub appmgr_shutdown_cb: OnceLock<SurfaceWakeFn>,
    pub shot_trigger_cb: OnceLock<Arc<dyn Fn(ShotTriggerAction) + Send + Sync>>,
    pub shot_prefs_changed_cb:
        OnceLock<Arc<dyn Fn(shell_win32::NanoShotPreferences) + Send + Sync>>,
    pub shot_appearance_sync_cb: OnceLock<SurfaceWakeFn>,
    pub shot_toast_click_cb: OnceLock<Arc<dyn Fn(u32) -> bool + Send + Sync>>,
    pub radial_backdrop_sync_cb: OnceLock<Arc<dyn Fn(bool) + Send + Sync>>,
    pub surface_style_sync_cb:
        OnceLock<Arc<dyn Fn(shell_ui::GlobalSurfaceStyle) + Send + Sync>>,
    pub radial_menu_controller: OnceLock<Arc<dyn std::any::Any + Send + Sync>>,
    pub notification_service_sync: OnceLock<SurfaceWakeFn>,
    pub refresh_service_panels: OnceLock<SurfaceWakeFn>,
    pub populate_empty_desktop: OnceLock<SurfaceWakeFn>,
    pub dock_screenshot_sync: OnceLock<Arc<dyn Fn(bool) + Send + Sync>>,
    pub taskbar_visibility_sync: OnceLock<Arc<dyn Fn(bool) + Send + Sync>>,
    pub(crate) desktop_widgets_ctrl: Mutex<Option<Weak<dyn std::any::Any + Send + Sync>>>,
    pub island_controller: OnceLock<Arc<dyn std::any::Any + Send + Sync>>,
}

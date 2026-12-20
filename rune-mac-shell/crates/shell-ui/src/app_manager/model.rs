//! Pure declarative data models, sizing constants, and action enums for NanoAppManager.

use std::sync::Arc;

/// Default NanoAppManager standalone window dimensions in DIPs.
pub const NANOAPPMGR_DEFAULT_SIZE: (f32, f32) = (1120.0, 720.0);
/// Minimum NanoAppManager standalone window dimensions in DIPs.
pub const NANOAPPMGR_MIN_SIZE: (f32, f32) = (860.0, 560.0);
/// Top titlebar height in DIPs.
pub const APPMGR_TITLEBAR_HEIGHT_DIP: f32 = 36.0;
/// Left navigation sidebar width in DIPs (sized for `"应用管理与卸载"` + badge without truncation).
pub const APPMGR_SIDEBAR_WIDTH_DIP: f32 = 204.0;
/// Middle application list pane default width in DIPs.
pub const APPMGR_LIST_WIDTH_DIP: f32 = 286.0;
/// Minimum draggable width of the middle application list pane in DIPs.
pub const APPMGR_LIST_MIN_WIDTH_DIP: f32 = 220.0;
/// Maximum draggable width of the middle application list pane in DIPs.
pub const APPMGR_LIST_MAX_WIDTH_DIP: f32 = 440.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppMgrNav { #[default] Apps, Startup, Privacy, Quarantine, Settings }

/// Application list filter menu options (strictly 5 items; no Store item).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppFilter { #[default] All, Running, Large, Startup, NeedsAttention }

impl AppFilter {
    pub const ALL: [Self; 5] = [
        Self::All, Self::Running, Self::Large, Self::Startup, Self::NeedsAttention,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppSortMode { #[default] Size, Cache, Name }

impl AppSortMode {
    pub const ALL: [Self; 3] = [Self::Size, Self::Cache, Self::Name];
}

/// Streamlined 3-tab detail pane inside the `Apps` view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppDetailTab { #[default] Overview, Storage, Permissions }

impl AppDetailTab {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Storage, Self::Permissions];

    #[inline]
    pub const fn index(self) -> usize {
        match self { Self::Overview => 0, Self::Storage => 1, Self::Permissions => 2 }
    }

    #[inline]
    pub const fn from_index(idx: usize) -> Self {
        match idx { 1 => Self::Storage, 2 => Self::Permissions, _ => Self::Overview }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppMgrPopupMenu { Filter, Sort }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppBrandTone {
    #[default] Blue, Green, Indigo, Red, Yellow, Purple, Slate, Orange, Amber,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DataPathKind { #[default] App, Data, Cache }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppDataPath {
    pub label: String,
    pub path: String,
    pub size_mb: u64,
    pub kind: DataPathKind,
    pub migrated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PermissionKind {
    Location,
    #[default]
    Camera,
    Microphone,
    VoiceActivation,
    Notifications,
    AccountInfo,
    Contacts,
    Calendar,
    PhoneCalls,
    CallHistory,
    Email,
    Tasks,
    Messaging,
    Radios,
    OtherDevices,
    AppDiagnostics,
    AutomaticFileDownloads,
    Documents,
    DownloadsFolder,
    MusicLibrary,
    Pictures,
    Videos,
    FileSystem,
    ScreenshotBorders,
    ScreenCapture,
    TextImageGeneration,
    Passkeys,
    Background,
}

impl PermissionKind {
    /// Complete Windows 11 App Permissions catalog in canonical system order.
    pub const ALL_APP_PERMISSIONS: [Self; 27] = [
        Self::Location,
        Self::Camera,
        Self::Microphone,
        Self::VoiceActivation,
        Self::Notifications,
        Self::AccountInfo,
        Self::Contacts,
        Self::Calendar,
        Self::PhoneCalls,
        Self::CallHistory,
        Self::Email,
        Self::Tasks,
        Self::Messaging,
        Self::Radios,
        Self::OtherDevices,
        Self::AppDiagnostics,
        Self::AutomaticFileDownloads,
        Self::Documents,
        Self::DownloadsFolder,
        Self::MusicLibrary,
        Self::Pictures,
        Self::Videos,
        Self::FileSystem,
        Self::ScreenshotBorders,
        Self::ScreenCapture,
        Self::TextImageGeneration,
        Self::Passkeys,
    ];
}

/// Available fixed NTFS drive offered in the Data Migration drive picker (including system drive).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationDriveOption {
    pub drive_letter: String,
    pub root_path: String,
    pub label: String,
    pub free_mb: u64,
    pub total_mb: u64,
    pub is_system_drive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPermissionRecord {
    pub kind: PermissionKind,
    pub label: String,
    pub status_label: String,
    pub last_used: String,
    pub live: bool,
    pub toggleable: bool,
    pub allowed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StartupSource {
    #[default] LoginItem, ScheduledTask, BackgroundService, StoreStartup, StartupFolder,
}

impl StartupSource {
    pub const ALL: [Self; 5] = [
        Self::LoginItem, Self::ScheduledTask, Self::BackgroundService,
        Self::StoreStartup, Self::StartupFolder,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StartupImpact { Low, #[default] Medium, High }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub id: String,
    pub name: String,
    pub source: StartupSource,
    pub command_path: String,
    pub impact: StartupImpact,
    pub enabled: bool,
    pub stealth: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppProcessEntry {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_mb: u64,
    pub eco_mode: bool,
    pub frozen: bool,
}

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub search_keywords: String,
    pub publisher: String,
    pub version: String,
    pub kind_label: String,
    pub installer_label: String,
    pub install_dir: String,
    pub executable: String,
    pub brand_tone: AppBrandTone,
    pub icon_pixels: Option<rune::Pixels>,
    pub is_packaged: bool,
    pub run_as_admin: bool,
    pub app_mb: u64,
    pub data_mb: u64,
    pub cache_mb: u64,
    pub migrated_to: Option<String>,
    pub firewall_blocked: bool,
    pub broken: bool,
    pub data_paths: Vec<AppDataPath>,
    pub permissions: Vec<AppPermissionRecord>,
    pub startup_items: Vec<StartupEntry>,
    pub processes: Vec<AppProcessEntry>,
}

impl AppEntry {
    #[inline]
    pub fn total_mb(&self) -> u64 {
        self.app_mb.saturating_add(self.data_mb).saturating_add(self.cache_mb)
    }

    #[inline]
    pub fn is_running(&self) -> bool { !self.processes.is_empty() }

    #[inline]
    pub fn has_enabled_startup(&self) -> bool { self.startup_items.iter().any(|s| s.enabled) }

    #[inline]
    pub fn has_live_privacy(&self) -> bool { self.permissions.iter().any(|p| p.live) }

    #[inline]
    pub fn needs_attention(&self) -> bool {
        self.broken || self.firewall_blocked || self.has_live_privacy()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PrivacyPageFilter { #[default] All, Live, Camera, Microphone, FirewallBlocked }

impl PrivacyPageFilter {
    pub const ALL: [Self; 5] = [
        Self::All, Self::Live, Self::Camera, Self::Microphone, Self::FirewallBlocked,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuarantineItem {
    pub path: String,
    pub size_mb: u64,
    pub reason: String,
    pub is_registry: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuarantineBatch {
    pub id: String,
    pub app_name: String,
    pub time_label: String,
    pub days_left: u32,
    pub size_mb: u64,
    pub file_count: usize,
    pub registry_count: usize,
    pub expanded: bool,
    pub items: Vec<QuarantineItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppMgrPreferences {
    pub include_store_apps: bool,
    pub include_game_platforms: bool,
    pub auto_scan_leftovers: bool,
    pub use_quarantine: bool,
    pub fast_index_scan: bool,
    pub migration_root: String,
    pub target_volume_ready: bool,
}

impl Default for AppMgrPreferences {
    fn default() -> Self {
        Self {
            include_store_apps: true,
            include_game_platforms: true,
            auto_scan_leftovers: true,
            use_quarantine: true,
            fast_index_scan: true,
            migration_root: r"D:\NanoAppData".into(),
            target_volume_ready: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LeftoverConfidence { #[default] High, Medium, ProtectedShared }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftoverItem {
    pub id: String,
    pub confidence: LeftoverConfidence,
    pub path: String,
    pub size_mb: u64,
    pub reason: String,
    pub is_registry: bool,
    pub checked: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UninstallMode { #[default] Standard, ForceClean }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UninstallStep {
    #[default] LockCheck = 1, Uninstalling = 2, LeftoverReview = 3, Complete = 4,
}

impl UninstallStep {
    #[inline]
    pub const fn number(self) -> u8 {
        match self {
            Self::LockCheck => 1,
            Self::Uninstalling => 2,
            Self::LeftoverReview => 3,
            Self::Complete => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallWizardState {
    pub app_id: String,
    pub mode: UninstallMode,
    pub step: UninstallStep,
    pub progress_pct: u8,
    pub scan_elapsed_ms: u32,
    pub show_protected_skipped: bool,
    pub committing: bool,
    pub items: Vec<LeftoverItem>,
    pub freed_mb: u64,
}

impl UninstallWizardState {
    pub fn selected_items(&self) -> impl Iterator<Item = &LeftoverItem> {
        self.items.iter().filter(|i| i.checked)
    }

    pub fn selected_count(&self) -> usize { self.selected_items().count() }

    pub fn selected_size_mb(&self) -> u64 { self.selected_items().map(|i| i.size_mb).sum() }

    pub fn protected_count(&self) -> usize {
        self.items.iter().filter(|i| i.confidence == LeftoverConfidence::ProtectedShared).count()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrateSheetState {
    pub app_id: String,
    pub folder_slug: String,
    pub volumes: Vec<MigrationDriveOption>,
    pub selected_drive: String,
    pub source_path: String,
    pub target_path: String,
    pub data_mb: u64,
    pub target_free_label: String,
    pub completed_stages: u8,
    pub running: bool,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum AppMgrSheet {
    #[default]
    None,
    Uninstall(UninstallWizardState),
    Migrate(MigrateSheetState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppMgrWindowControl { Minimize, ToggleMaximize, Close }

/// Semantic host-facing actions emitted by `NanoAppManagerState`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppMgrAction {
    SelectNav(AppMgrNav),
    SelectApp(String),
    SelectDetailTab(AppDetailTab),
    SetSearchQuery(String),
    SetAppFilter(AppFilter),
    SetSortMode(AppSortMode),
    ToggleBatchMode(bool),
    RefreshInventory,
    CleanAllCaches,
    CleanAppCache(String),
    BatchCleanCaches(Vec<String>),
    BatchUninstall(Vec<String>),
    OpenDirectory(String),
    BackupAppConfig(String),
    CleanBrokenEntry(String),
    ToggleAllAppStartup { app_id: String, enabled: bool },
    ToggleStartupItem { item_id: String, enabled: bool },
    ToggleRunAsAdmin { app_id: String, enabled: bool },
    ToggleFirewallBlock { app_id: String, blocked: bool },
    TogglePermission { app_id: String, kind: PermissionKind, allowed: bool },
    OpenSystemPrivacySettings(PermissionKind),
    KillAllAppProcesses(String),
    ToggleProcessEcoMode { app_id: String, pid: u32, eco: bool },
    ToggleProcessFrozen { app_id: String, pid: u32, frozen: bool },
    KillProcess { app_id: String, pid: u32 },
    OpenInNanoMonitor(String),
    OpenUninstallWizard { app_id: String, mode: UninstallMode },
    WizardCloseLocksAndContinue(String),
    WizardSkipWait(String),
    WizardCommitQuarantine { app_id: String, leftover_ids: Vec<String> },
    OpenMigrateSheet(String),
    StartMigration { app_id: String, target_path: String },
    RevertMigration(String),
    RestoreQuarantineBatch(String),
    EmptyQuarantine,
    UpdatePreference { key: String, value: bool },
    OpenSettings,
    DismissSheet,
}

pub type AppMgrActionCallback = Arc<dyn Fn(AppMgrAction) + Send + Sync>;
pub type AppMgrWindowControlCallback = Arc<dyn Fn(AppMgrWindowControl) + Send + Sync>;

/// Formats a size in megabytes into a crisp human-readable GB/MB label.
pub fn format_mb(mb: u64) -> String {
    if mb >= 1024 {
        let gb = mb as f64 / 1024.0;
        if mb >= 10_240 { format!("{gb:.1} GB") } else { format!("{gb:.2} GB") }
    } else {
        format!("{mb} MB")
    }
}

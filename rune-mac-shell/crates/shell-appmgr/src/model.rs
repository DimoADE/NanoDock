//! Frozen domain types and data contracts for `shell-appmgr` (NanoAppManager).
//!
//! All Wave 1 backend modules, Wave 2 UI views (via mapped DTOs), and Wave 3 host controllers
//! build against these canonical structures.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Canonical unique identifier for an application entry.
pub type AppId = String;

/// Result alias for `shell-appmgr` operations.
pub type AppMgrResult<T> = Result<T, AppMgrError>;

/// Unified error type returned by `shell-appmgr` operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppMgrError {
    /// Requested application, startup item, or quarantine batch was not found.
    NotFound(String),
    /// Operation rejected because it targets a protected Windows system path or process.
    ProtectedTarget(String),
    /// Operation requires administrator privileges (caller should trigger on-demand UAC).
    ElevationRequired(String),
    /// Underlying filesystem or OS I/O error.
    Io(String),
    /// Invalid input argument, path, or serialized data.
    InvalidInput(String),
    /// External uninstaller or system tool failed.
    CommandFailed(String),
    /// Operation was cancelled by the user.
    Cancelled,
}

impl fmt::Display for AppMgrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::ProtectedTarget(msg) => write!(f, "protected system target: {msg}"),
            Self::ElevationRequired(msg) => write!(f, "administrator elevation required: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            Self::CommandFailed(msg) => write!(f, "command failed: {msg}"),
            Self::Cancelled => write!(f, "operation cancelled"),
        }
    }
}

impl std::error::Error for AppMgrError {}

impl From<std::io::Error> for AppMgrError {
    fn from(err: std::io::Error) -> Self {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            Self::ElevationRequired(err.to_string())
        } else {
            Self::Io(err.to_string())
        }
    }
}

/// Installation packaging / discovery origin of an application.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppKind {
    /// Traditional Win32 installer registered under `Uninstall` registry keys.
    #[default]
    Win32Registry,
    /// Windows Installer (MSI) package with ProductCode GUID.
    Msi,
    /// MSIX / AppX package.
    AppxStore,
    /// Portable / green application discovered via shortcuts or user folders.
    Portable,
    /// Broken / orphaned entry whose installation directory or executable no longer exists.
    Broken,
}

/// Top-level filter dropdown options for the application list.
/// Note: Intentionally excludes any "Store" filter option per finalized UI spec.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppFilterKind {
    #[default]
    All,
    Running,
    Large,
    Startup,
    NeedsAttention,
}

/// Application list sort ordering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppSortField {
    #[default]
    SizeDesc,
    CacheDesc,
    NameAsc,
    InstallDateDesc,
}

/// Kind of filesystem path associated with an application.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppDataPathKind {
    #[default]
    InstallDir,
    UserData,
    Cache,
    Logs,
    Migrated,
}

/// A filesystem path owned by an application with measured byte size.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDataPath {
    pub label: String,
    pub path: PathBuf,
    pub kind: AppDataPathKind,
    pub size_bytes: u64,
    pub is_junction: bool,
    pub junction_target: Option<PathBuf>,
}

/// Three-tier storage breakdown (program binaries + user data + cleanable cache).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppStorageBreakdown {
    pub program_bytes: u64,
    pub user_data_bytes: u64,
    pub cache_bytes: u64,
}

impl AppStorageBreakdown {
    #[inline]
    pub const fn total_bytes(self) -> u64 {
        self.program_bytes
            .saturating_add(self.user_data_bytes)
            .saturating_add(self.cache_bytes)
    }
}

/// Quick health indicators used by the "Needs Attention" filter and row badges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppHealthFlags {
    pub broken_install: bool,
    pub firewall_blocked: bool,
    pub live_privacy_access: bool,
    pub large_cache: bool,
    pub migrated: bool,
}

impl AppHealthFlags {
    #[inline]
    pub const fn needs_attention(self) -> bool {
        self.broken_install || self.firewall_blocked || self.live_privacy_access
    }
}

/// Canonical discovered application record combining registry, MSI, AppX, and portable metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRecord {
    pub id: AppId,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub kind: AppKind,
    /// Optional raw registry key path (e.g. `HKLM\...\Uninstall\{GUID}`).
    pub registry_key_path: Option<String>,
    /// Optional MSIX / AppX package full name.
    pub package_full_name: Option<String>,
    /// Optional AppX package family name (used to match `ConsentStore` & `AppxManifest`).
    pub package_family_name: Option<String>,
    pub install_dir: Option<PathBuf>,
    pub executable_path: Option<PathBuf>,
    pub display_icon_path: Option<PathBuf>,
    pub uninstall_command: Option<String>,
    pub quiet_uninstall_command: Option<String>,
    pub install_date: Option<String>,
    pub is_system_component: bool,
    pub storage: AppStorageBreakdown,
    pub data_paths: Vec<AppDataPath>,
    pub migrated_to: Option<PathBuf>,
    pub health: AppHealthFlags,
}

impl AppRecord {
    /// Returns total disk footprint in bytes (binaries + user data + cache).
    #[inline]
    pub const fn total_bytes(&self) -> u64 {
        self.storage.total_bytes()
    }

    /// Returns `true` when total footprint is at least 1 GiB.
    #[inline]
    pub const fn is_large(&self) -> bool {
        self.total_bytes() >= 1_073_741_824
    }
}

/// Scope of a Windows startup entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StartupEntryScope {
    #[default]
    User,
    Machine,
}

/// Backing mechanism for a startup entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StartupEntrySource {
    #[default]
    RegistryRun,
    StartupFolder,
    ScheduledTask,
    WindowsService,
}

/// Unified startup entry aggregated across Registry Run, Startup Folder, Task Scheduler, and Services.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupEntry {
    pub id: String,
    pub app_id: Option<AppId>,
    pub name: String,
    pub publisher: String,
    pub command: String,
    pub executable_path: Option<PathBuf>,
    pub source: StartupEntrySource,
    pub scope: StartupEntryScope,
    pub enabled: bool,
    pub impact_label: String,
    /// Underlying key/value/task/service identifier for reversible toggling.
    pub backing_location: String,
    pub requires_elevation: bool,
}

/// Privacy permission capabilities monitored for installed apps (aligned with Windows 11
/// Privacy & Security App Permissions).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PrivacyCapability {
    Location,
    #[default]
    Webcam,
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
    BackgroundApps,
}

/// Current access state for a privacy capability.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PrivacyAccessState {
    Allowed,
    Denied,
    InUse,
    #[default]
    Unknown,
}

/// Single app privacy capability audit row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPrivacyEntry {
    pub app_id: Option<AppId>,
    pub app_name: String,
    pub capability: PrivacyCapability,
    pub state: PrivacyAccessState,
    /// Unix epoch seconds of last recorded start time (`LastUsedTimeStart`), if any.
    pub last_used_unix_secs: Option<u64>,
    /// True if currently holding the sensor (`LastUsedTimeStop == 0`).
    pub is_live: bool,
    /// True for UWP/MSIX packaged apps that support direct consent toggling.
    pub can_toggle_directly: bool,
    /// Windows `ms-settings:privacy-*` deep-link URI for system privacy settings.
    pub settings_uri: String,
}

/// Available fixed NTFS drive offered as a migration destination (including the system drive).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationVolume {
    /// Drive letter without colon/slash, e.g. `"C"` or `"D"`.
    pub drive_letter: String,
    /// Root path, e.g. `"C:\\"` or `"D:\\"`.
    pub root_path: String,
    /// User-assigned volume label (empty when unlabeled).
    pub label: String,
    /// Free bytes available to the current user on this volume.
    pub free_bytes: u64,
    /// Total capacity of this volume in bytes.
    pub total_bytes: u64,
    /// `true` when this volume is `%SystemDrive%` (typically `C:`).
    pub is_system_drive: bool,
}

/// Outbound Windows Firewall rule state for an application executable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirewallRuleState {
    pub app_id: AppId,
    pub executable_path: PathBuf,
    pub rule_name: String,
    pub blocked: bool,
}

/// Live process entry associated with an installed application.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppProcessEntry {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub executable_path: Option<PathBuf>,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub eco_qos: bool,
    pub suspended: bool,
    pub is_protected: bool,
}

/// Uninstall execution strategy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UninstallMode {
    #[default]
    Standard,
    Quiet,
    Force,
}

/// Type of discovered leftover artifact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LeftoverKind {
    #[default]
    Directory,
    File,
    RegistryKey,
    Shortcut,
    ScheduledTask,
}

/// Confidence tier produced by the two-stage leftover scorer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LeftoverConfidence {
    Low,
    Medium,
    #[default]
    High,
}

/// Single residual item discovered after or during uninstallation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftoverItem {
    pub id: String,
    pub kind: LeftoverKind,
    pub path: String,
    pub size_bytes: u64,
    pub confidence: LeftoverConfidence,
    pub reason: String,
    /// Whether this item should be pre-selected in the cleanup checklist (High = true, Medium/Low = false).
    pub default_selected: bool,
    /// Protected/shared low-confidence items are skipped automatically and shown in the collapsed summary.
    pub auto_skipped: bool,
}

/// Four-stage uninstall wizard phase.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UninstallPhase {
    #[default]
    LockCheck,
    RunningUninstaller,
    ScanningLeftovers,
    ReviewLeftovers,
    Quarantining,
    Completed,
    Failed,
}

/// Structured progress event emitted during uninstall execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UninstallProgress {
    pub phase: UninstallPhase,
    pub percent: u8,
    pub message: String,
    pub locked_pids: Vec<u32>,
    pub leftovers: Vec<LeftoverItem>,
    pub quarantine_batch_id: Option<String>,
}

/// Plan describing a single or batch uninstall job.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UninstallPlan {
    pub app_id: AppId,
    pub app_name: String,
    pub mode: UninstallMode,
    pub scan_leftovers: bool,
    pub use_quarantine: bool,
}

/// Individual quarantined artifact recorded in a batch manifest for lossless restoration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineItemRecord {
    pub id: String,
    pub kind: LeftoverKind,
    pub original_path: String,
    pub stored_relative_path: String,
    pub size_bytes: u64,
    pub reason: String,
}

/// Reversible quarantine batch containing moved files and exported UTF-16 `.reg` backups.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuarantineBatch {
    pub id: String,
    pub app_id: AppId,
    pub app_name: String,
    pub created_unix_secs: u64,
    pub retention_days: u32,
    pub total_size_bytes: u64,
    pub file_count: usize,
    pub registry_key_count: usize,
    pub reg_backup_file: Option<String>,
    pub items: Vec<QuarantineItemRecord>,
}

/// Outcome of restoring a quarantine batch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreResult {
    pub batch_id: String,
    pub restored_files: usize,
    pub restored_registry_keys: usize,
    pub warnings: Vec<String>,
}

/// Stages of atomic NTFS Directory Junction migration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MigrationStage {
    #[default]
    Validating,
    CopyingFiles,
    VerifyingIntegrity,
    SwitchingJunction,
    Completed,
    RolledBack,
}

/// Request plan for migrating an app's data directory to another volume.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationPlan {
    pub app_id: AppId,
    pub app_name: String,
    pub source_dir: PathBuf,
    pub target_dir: PathBuf,
    pub estimated_bytes: u64,
}

/// Progress update during data migration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationProgress {
    pub stage: MigrationStage,
    pub bytes_copied: u64,
    pub total_bytes: u64,
    pub message: String,
}

/// Outcome of a data migration or rollback-to-origin operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationResult {
    pub source_dir: PathBuf,
    pub target_dir: PathBuf,
    pub bytes_moved: u64,
    pub files_verified: usize,
    pub rolled_back: bool,
}

/// Typed privileged operation dispatched to the on-demand elevated helper (`--appmgr-elevated`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ElevatedOpRequest {
    ToggleMachineStartup {
        entry_id: String,
        backing_location: String,
        enabled: bool,
    },
    SetFirewallBlock {
        rule_name: String,
        executable_path: PathBuf,
        blocked: bool,
    },
    CleanLeftovers {
        app_id: AppId,
        app_name: String,
        items: Vec<LeftoverItem>,
        quarantine_dir: PathBuf,
    },
    RestoreQuarantine {
        batch_dir: PathBuf,
    },
    ForceRemoveRegistryEntry {
        registry_key_path: String,
    },
}

/// Result returned by an elevated helper invocation via JSON result file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevatedOpResult {
    pub ok: bool,
    pub message: String,
    pub details: Vec<String>,
}

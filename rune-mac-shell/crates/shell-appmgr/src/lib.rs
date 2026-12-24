//! `shell-appmgr`: NanoAppManager core application lifecycle engine for Windows.
//!
//! Provides multi-source application inventory, startup governance, process bridge,
//! safe uninstall with two-stage leftover scanning and reversible quarantine,
//! privacy & firewall auditing, and atomic NTFS Directory Junction data migration.
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

pub mod data_mgr;
pub mod elevated;
pub mod inventory;
pub mod model;
pub mod permissions;
pub mod process_bridge;
pub mod startup;
pub mod system_tools;
pub mod uninstall;

pub use model::{
    AppDataPath, AppDataPathKind, AppFilterKind, AppHealthFlags, AppId, AppKind, AppMgrError,
    AppMgrResult, AppPrivacyEntry, AppProcessEntry, AppRecord, AppSortField, AppStorageBreakdown,
    ElevatedOpRequest, ElevatedOpResult, FirewallRuleState, LeftoverConfidence, LeftoverItem,
    LeftoverKind, MigrationPlan, MigrationProgress, MigrationResult, MigrationStage,
    MigrationVolume, PrivacyAccessState, PrivacyCapability, QuarantineBatch, QuarantineItemRecord,
    RestoreResult,
    StartupEntry, StartupEntryScope, StartupEntrySource, UninstallMode, UninstallPhase,
    UninstallPlan, UninstallProgress,
};

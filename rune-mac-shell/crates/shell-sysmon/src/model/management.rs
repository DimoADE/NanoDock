//! Startup application entries and Windows system service management models.

use serde::{Deserialize, Serialize};

/// Registry hive or filesystem location where a startup entry is registered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupSource {
    #[default]
    CurrentUserRun,
    LocalMachineRun,
    StartupFolder,
}

/// Qualitative boot impact level reported for a startup entry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupImpact {
    Low,
    Medium,
    High,
    #[default]
    Unknown,
}

/// Single Windows auto-start application discovered from Registry Run keys or Startup folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupAppEntry {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub command: String,
    pub exe_path: Option<String>,
    pub source: StartupSource,
    pub impact: StartupImpact,
    pub enabled: bool,
    pub can_toggle: bool,
}

/// Runtime lifecycle state of a Windows Win32 service.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowsServiceStatus {
    Running,
    Stopped,
    Starting,
    Stopping,
    Paused,
    #[default]
    Unknown,
}

/// Row describing a Windows Win32 service enumerated from Service Control Manager.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemServiceRow {
    pub name: String,
    pub display_name: String,
    pub status: WindowsServiceStatus,
    pub pid: u32,
    pub start_type: String,
    pub can_control: bool,
}

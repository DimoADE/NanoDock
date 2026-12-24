//! Persistent NanoMonitor task manager and Resource Governor preferences.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Automatic or user-defined resource management action for a process rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessRuleAction {
    #[default]
    EcoQos,
    BelowNormal,
    Idle,
    Normal,
    High,
    AffinityOnly,
    Exempt,
}

/// Persistent per-process resource scheduling rule matched by executable file name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessRuleEntry {
    pub process_name: String,
    pub action: ProcessRuleAction,
    pub affinity_mask: Option<u64>,
    pub enabled: bool,
}

impl Default for ProcessRuleEntry {
    fn default() -> Self {
        Self {
            process_name: String::new(),
            action: ProcessRuleAction::EcoQos,
            affinity_mask: None,
            enabled: true,
        }
    }
}

/// Persisted NanoMonitor task manager and Resource Governor preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoMonitorPreferences {
    pub enabled: bool,
    pub sample_interval_ms: u32,
    pub default_tab: u32,
    pub default_tree_view: bool,
    pub show_system_processes: bool,
    pub show_bottom_charts: bool,
    pub highlight_single_core_spike: bool,
    pub confirm_before_kill: bool,
    pub protect_critical_processes: bool,
    pub governor_enabled: bool,
    pub governor_dry_run: bool,
    pub governor_cpu_threshold: u32,
    pub governor_protect_foreground: bool,
    pub governor_use_eco_qos: bool,
    pub app_rules: Vec<ProcessRuleEntry>,
    pub menubar_click_opens_monitor: bool,
    pub intercept_radial_taskmgr: bool,
    pub show_nvme_health: bool,
    pub replace_system_taskmgr_ifeo: bool,
    pub intercept_ctrl_shift_esc: bool,
    pub show_heat_shading: bool,
    pub default_group_by_app: bool,
    pub show_device_drawer: bool,
}

impl Default for NanoMonitorPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            sample_interval_ms: 1000,
            default_tab: 0,
            default_tree_view: false,
            show_system_processes: true,
            show_bottom_charts: true,
            highlight_single_core_spike: true,
            confirm_before_kill: true,
            protect_critical_processes: true,
            governor_enabled: false,
            governor_dry_run: true,
            governor_cpu_threshold: 85,
            governor_protect_foreground: true,
            governor_use_eco_qos: true,
            app_rules: Vec::new(),
            menubar_click_opens_monitor: true,
            intercept_radial_taskmgr: true,
            show_nvme_health: true,
            replace_system_taskmgr_ifeo: false,
            intercept_ctrl_shift_esc: true,
            show_heat_shading: true,
            default_group_by_app: true,
            show_device_drawer: true,
        }
    }
}

impl NanoMonitorPreferences {
    /// Clamps intervals/thresholds, enforces critical-process protection, and deduplicates rules.
    pub fn normalize(&mut self) {
        if !matches!(self.sample_interval_ms, 500 | 1000 | 2000 | 5000) {
            self.sample_interval_ms = 1000;
        }
        self.default_tab = self.default_tab.min(10);
        self.protect_critical_processes = true;
        self.governor_cpu_threshold = self.governor_cpu_threshold.clamp(50, 98);
        let mut seen = HashSet::new();
        self.app_rules.retain_mut(|rule| {
            rule.process_name = rule.process_name.trim().to_owned();
            if rule.affinity_mask == Some(0) {
                rule.affinity_mask = None;
            }
            !rule.process_name.is_empty() && seen.insert(rule.process_name.to_ascii_lowercase())
        });
        self.app_rules.truncate(128);
    }
}

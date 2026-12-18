//! User-mode Resource Governor configuration, rules, decisions, and audit log models.

use serde::{Deserialize, Serialize};
use shell_win32::{NanoMonitorPreferences, ProcessRuleAction, ProcessRuleEntry};

use super::process::ProcessPriority;

/// Action configured by a per-process Governor rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernorRuleAction {
    #[default]
    EcoQos,
    BelowNormal,
    Idle,
    Normal,
    High,
    AffinityOnly,
    Exempt,
}

impl From<ProcessRuleAction> for GovernorRuleAction {
    fn from(value: ProcessRuleAction) -> Self {
        match value {
            ProcessRuleAction::EcoQos => Self::EcoQos,
            ProcessRuleAction::BelowNormal => Self::BelowNormal,
            ProcessRuleAction::Idle => Self::Idle,
            ProcessRuleAction::Normal => Self::Normal,
            ProcessRuleAction::High => Self::High,
            ProcessRuleAction::AffinityOnly => Self::AffinityOnly,
            ProcessRuleAction::Exempt => Self::Exempt,
        }
    }
}

/// Per-process rule matched case-insensitively by executable image name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernorRule {
    pub process_name: String,
    pub action: GovernorRuleAction,
    pub affinity_mask: Option<u64>,
    pub enabled: bool,
}

impl From<&ProcessRuleEntry> for GovernorRule {
    fn from(entry: &ProcessRuleEntry) -> Self {
        Self {
            process_name: entry.process_name.clone(),
            action: entry.action.into(),
            affinity_mask: entry.affinity_mask,
            enabled: entry.enabled,
        }
    }
}

/// Runtime Resource Governor configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GovernorConfig {
    pub enabled: bool,
    pub dry_run: bool,
    pub cpu_threshold_percent: f32,
    pub hysteresis_release_percent: f32,
    pub sustained_ticks: u32,
    pub protect_foreground: bool,
    pub use_eco_qos: bool,
    pub e_core_mask: Option<u64>,
    pub rules: Vec<GovernorRule>,
}

impl Default for GovernorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            dry_run: true,
            cpu_threshold_percent: 85.0,
            hysteresis_release_percent: 60.0,
            sustained_ticks: 3,
            protect_foreground: true,
            use_eco_qos: true,
            e_core_mask: None,
            rules: Vec::new(),
        }
    }
}

impl GovernorConfig {
    /// Builds a normalized [`GovernorConfig`] directly from persisted [`NanoMonitorPreferences`].
    pub fn from_preferences(prefs: &NanoMonitorPreferences, e_core_mask: Option<u64>) -> Self {
        let threshold = (prefs.governor_cpu_threshold.clamp(50, 98)) as f32;
        let release = (threshold - 20.0).max(20.0);
        Self {
            enabled: prefs.governor_enabled,
            dry_run: prefs.governor_dry_run,
            cpu_threshold_percent: threshold,
            hysteresis_release_percent: release,
            sustained_ticks: 3,
            protect_foreground: prefs.governor_protect_foreground,
            use_eco_qos: prefs.governor_use_eco_qos,
            e_core_mask: e_core_mask.filter(|&m| m != 0),
            rules: prefs.app_rules.iter().map(GovernorRule::from).collect(),
        }
    }
}

/// Classification of a single Governor decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernorDecisionKind {
    ThrottleEcoQos,
    LowerPriority,
    SetAffinity,
    Restore,
    DryRunWouldAct,
}

/// Actionable or simulated decision emitted by [`crate::governor::ResourceGovernor::evaluate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GovernorDecision {
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub process_name: String,
    pub kind: GovernorDecisionKind,
    pub reason: String,
    pub cpu_percent: f32,
    pub dry_run: bool,
    pub applied_priority: Option<ProcessPriority>,
    pub applied_eco_qos: Option<bool>,
    pub applied_affinity: Option<u64>,
}

/// Ring-buffered audit log record (maximum 500 entries in memory).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GovernorAuditEntry {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub pid: u32,
    pub process_name: String,
    pub kind: GovernorDecisionKind,
    pub dry_run: bool,
    pub reason: String,
    pub cpu_percent: f32,
    pub succeeded: bool,
}

/// Serializable status snapshot of the Resource Governor for UI display.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GovernorStateSnapshot {
    pub enabled: bool,
    pub dry_run: bool,
    pub active_managed_count: usize,
    pub total_actions: u64,
    pub total_dry_run_hits: u64,
    pub recent_audit: Vec<GovernorAuditEntry>,
}

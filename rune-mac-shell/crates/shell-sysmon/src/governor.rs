//! Pure-safe user-mode Resource Governor with hysteresis debounce, Dry-Run auditing,
//! foreground exemption, critical-process whitelist, automatic restore, and 500-entry ring log.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::model::{
    GovernorAuditEntry, GovernorConfig, GovernorDecision, GovernorDecisionKind, GovernorRule,
    GovernorRuleAction, GovernorStateSnapshot, ProcessPriority, ProcessRow, SystemSnapshot,
};
use crate::sys::control::{set_process_affinity, set_process_eco_qos, set_process_priority};

/// Maximum number of in-memory audit entries retained in the Governor ring buffer.
pub const MAX_GOVERNOR_AUDIT_ENTRIES: usize = 500;

#[derive(Debug, Clone)]
struct ManagedProcessRecord {
    process_name: String,
    original_priority: ProcessPriority,
    original_eco_qos: bool,
    is_dry_run_shadow: bool,
    rule_driven: bool,
}

const NEVER_THROTTLE_PROCESSES: &[&str] = &[
    "system",
    "idle",
    "system idle process",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "dwm.exe",
    "explorer.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "ctfmon.exe",
    "textinputhost.exe",
    "audiodg.exe",
    "audiosrv.exe",
    "vgc.exe",
    "vgtray.exe",
    "easyanticheat.exe",
    "easyanticheat_eos.exe",
    "beservice.exe",
    "bedaisy.sys",
    "faceitclient.exe",
    "faceitservice.exe",
    "anticheat.exe",
    "shell-app.exe",
    "nanodock.exe",
];

/// Returns `true` if `name` is a critical Windows system, audio, IME, anti-cheat, or NanoDock
/// process that the Resource Governor must NEVER throttle or reprioritize.
pub fn is_never_throttle_process(name: &str) -> bool {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .trim();
    NEVER_THROTTLE_PROCESSES
        .iter()
        .any(|entry| base.eq_ignore_ascii_case(entry))
}

/// Pure-safe user-mode Resource Governor.
#[derive(Debug, Default)]
pub struct ResourceGovernor {
    consecutive_hits: HashMap<(u32, u64), u32>,
    managed: HashMap<(u32, u64), ManagedProcessRecord>,
    audit_log: VecDeque<GovernorAuditEntry>,
    next_seq: u64,
    total_actions: u64,
    total_dry_run_hits: u64,
}

impl ResourceGovernor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates one telemetry snapshot against `config` and `foreground_pid`, emitting
    /// deterministic [`GovernorDecision`] entries without performing OS side effects directly.
    pub fn evaluate(
        &mut self,
        snapshot: &SystemSnapshot,
        foreground_pid: Option<u32>,
        config: &GovernorConfig,
    ) -> Vec<GovernorDecision> {
        let mut decisions = Vec::new();
        if !config.enabled {
            self.consecutive_hits.clear();
            self.restore_all_managed(snapshot.timestamp_ms, "governor disabled", &mut decisions);
            return decisions;
        }

        let alive: HashSet<(u32, u64)> = snapshot
            .processes
            .iter()
            .map(|r| (r.pid, r.creation_time_100ns))
            .collect();
        self.consecutive_hits.retain(|k, _| alive.contains(k));
        self.managed.retain(|k, _| alive.contains(k));

        for row in &snapshot.processes {
            self.evaluate_process(row, snapshot.timestamp_ms, foreground_pid, config, &mut decisions);
        }

        decisions
    }

    /// Applies non-Dry-Run decisions via `sys::control` and returns the count of succeeded actions.
    pub fn apply_decisions(&mut self, decisions: &[GovernorDecision]) -> usize {
        let mut succeeded_count = 0usize;
        for decision in decisions {
            if decision.dry_run {
                continue;
            }
            let ok = apply_single_decision(decision);
            if ok {
                succeeded_count += 1;
            }
            if let Some(entry) = self
                .audit_log
                .iter_mut()
                .rev()
                .find(|e| e.pid == decision.pid && e.kind == decision.kind && !e.dry_run)
            {
                entry.succeeded = ok;
            }
        }
        succeeded_count
    }

    /// Returns a UI-friendly snapshot of Governor state and recent audit log entries.
    pub fn state_snapshot(&self, config: &GovernorConfig) -> GovernorStateSnapshot {
        let active_managed_count = self
            .managed
            .values()
            .filter(|rec| !rec.is_dry_run_shadow)
            .count();
        GovernorStateSnapshot {
            enabled: config.enabled,
            dry_run: config.dry_run,
            active_managed_count,
            total_actions: self.total_actions,
            total_dry_run_hits: self.total_dry_run_hits,
            recent_audit: self.audit_log.iter().cloned().collect(),
        }
    }

    /// Returns a read-only view of the in-memory ring-buffered audit log (<= 500 entries).
    pub fn audit_entries(&self) -> &VecDeque<GovernorAuditEntry> {
        &self.audit_log
    }

    /// Clears all retained audit log entries.
    pub fn clear_audit_log(&mut self) {
        self.audit_log.clear();
    }

    /// Exports the audit ring buffer as pretty-printed JSON.
    pub fn export_audit_json(&self) -> String {
        serde_json::to_string_pretty(&self.audit_log).unwrap_or_else(|_| "[]".to_string())
    }

    /// Exports the audit ring buffer as human-readable plain text lines.
    pub fn export_audit_text(&self) -> String {
        let mut out = String::new();
        for entry in &self.audit_log {
            let mode = if entry.dry_run { "DRY-RUN" } else { "LIVE" };
            let status = if entry.succeeded { "OK" } else { "FAIL" };
            out.push_str(&format!(
                "#{} [{}] [{}] pid={} {} {:?} cpu={:.1}% ({}) [{}]\n",
                entry.seq,
                entry.timestamp_ms,
                mode,
                entry.pid,
                entry.process_name,
                entry.kind,
                entry.cpu_percent,
                entry.reason,
                status
            ));
        }
        out
    }

    fn evaluate_process(
        &mut self,
        row: &ProcessRow,
        timestamp_ms: u64,
        foreground_pid: Option<u32>,
        config: &GovernorConfig,
        out: &mut Vec<GovernorDecision>,
    ) {
        if row.pid <= 4 || row.is_protected || is_never_throttle_process(&row.name) {
            return;
        }
        let key = (row.pid, row.creation_time_100ns);
        let matched_rule = find_matching_rule(&config.rules, &row.name);

        if let Some(rule) = matched_rule
            && rule.action == GovernorRuleAction::Exempt
        {
            self.consecutive_hits.remove(&key);
            self.restore_if_managed(key, row.cpu_percent, timestamp_ms, "matched exempt rule", out);
            return;
        }

        if config.protect_foreground && foreground_pid == Some(row.pid) {
            self.consecutive_hits.remove(&key);
            self.restore_if_managed(key, row.cpu_percent, timestamp_ms, "foreground active", out);
            return;
        }

        if let Some(rule) = matched_rule {
            self.evaluate_explicit_rule(key, row, rule, timestamp_ms, config, out);
            return;
        }

        self.evaluate_cpu_threshold(key, row, timestamp_ms, config, out);
    }

    fn evaluate_explicit_rule(
        &mut self,
        key: (u32, u64),
        row: &ProcessRow,
        rule: &GovernorRule,
        timestamp_ms: u64,
        config: &GovernorConfig,
        out: &mut Vec<GovernorDecision>,
    ) {
        if self.managed.contains_key(&key) {
            return;
        }
        let (kind, prio, eco, affinity) = build_rule_targets(rule);
        let reason = format!("rule {:?} for {}", rule.action, rule.process_name);
        self.emit_throttle_or_dry_run(
            key,
            row,
            timestamp_ms,
            config.dry_run,
            true,
            kind,
            reason,
            prio,
            eco,
            affinity,
            out,
        );
    }

    fn evaluate_cpu_threshold(
        &mut self,
        key: (u32, u64),
        row: &ProcessRow,
        timestamp_ms: u64,
        config: &GovernorConfig,
        out: &mut Vec<GovernorDecision>,
    ) {
        if row.cpu_percent >= config.cpu_threshold_percent {
            let hits = self.consecutive_hits.entry(key).or_insert(0);
            *hits = hits.saturating_add(1);
            let required = config.sustained_ticks.max(1);
            if *hits >= required && !self.managed.contains_key(&key) {
                let (kind, prio, eco) = if config.use_eco_qos {
                    (
                        GovernorDecisionKind::ThrottleEcoQos,
                        Some(ProcessPriority::BelowNormal),
                        Some(true),
                    )
                } else {
                    (
                        GovernorDecisionKind::LowerPriority,
                        Some(ProcessPriority::BelowNormal),
                        None,
                    )
                };
                let reason = format!(
                    "sustained CPU {:.1}% >= {:.1}% for {} ticks",
                    row.cpu_percent, config.cpu_threshold_percent, required
                );
                self.emit_throttle_or_dry_run(
                    key,
                    row,
                    timestamp_ms,
                    config.dry_run,
                    false,
                    kind,
                    reason,
                    prio,
                    eco,
                    config.e_core_mask,
                    out,
                );
            }
        } else if row.cpu_percent <= config.hysteresis_release_percent {
            self.consecutive_hits.remove(&key);
            self.restore_if_managed(
                key,
                row.cpu_percent,
                timestamp_ms,
                "CPU cooled below hysteresis threshold",
                out,
            );
        } else {
            self.consecutive_hits.remove(&key);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_throttle_or_dry_run(
        &mut self,
        key: (u32, u64),
        row: &ProcessRow,
        timestamp_ms: u64,
        dry_run: bool,
        rule_driven: bool,
        live_kind: GovernorDecisionKind,
        reason: String,
        applied_priority: Option<ProcessPriority>,
        applied_eco_qos: Option<bool>,
        applied_affinity: Option<u64>,
        out: &mut Vec<GovernorDecision>,
    ) {
        let kind = if dry_run {
            self.total_dry_run_hits = self.total_dry_run_hits.saturating_add(1);
            GovernorDecisionKind::DryRunWouldAct
        } else {
            self.total_actions = self.total_actions.saturating_add(1);
            live_kind
        };
        self.managed.insert(
            key,
            ManagedProcessRecord {
                process_name: row.name.clone(),
                original_priority: row.priority,
                original_eco_qos: row.is_eco_qos,
                is_dry_run_shadow: dry_run,
                rule_driven,
            },
        );
        let decision = GovernorDecision {
            pid: row.pid,
            creation_time_100ns: row.creation_time_100ns,
            process_name: row.name.clone(),
            kind,
            reason: reason.clone(),
            cpu_percent: row.cpu_percent,
            dry_run,
            applied_priority,
            applied_eco_qos,
            applied_affinity,
        };
        self.push_audit(timestamp_ms, &decision, true);
        out.push(decision);
    }

    fn restore_if_managed(
        &mut self,
        key: (u32, u64),
        cpu_percent: f32,
        timestamp_ms: u64,
        reason: &str,
        out: &mut Vec<GovernorDecision>,
    ) {
        let Some(rec) = self.managed.remove(&key) else {
            return;
        };
        if rec.is_dry_run_shadow || (rec.rule_driven && reason.contains("cooled")) {
            if rec.rule_driven && reason.contains("cooled") {
                self.managed.insert(key, rec);
            }
            return;
        }
        let restore_prio = match rec.original_priority {
            ProcessPriority::Unknown => ProcessPriority::Normal,
            other => other,
        };
        self.total_actions = self.total_actions.saturating_add(1);
        let decision = GovernorDecision {
            pid: key.0,
            creation_time_100ns: key.1,
            process_name: rec.process_name,
            kind: GovernorDecisionKind::Restore,
            reason: reason.to_string(),
            cpu_percent,
            dry_run: false,
            applied_priority: Some(restore_prio),
            applied_eco_qos: Some(rec.original_eco_qos),
            applied_affinity: None,
        };
        self.push_audit(timestamp_ms, &decision, true);
        out.push(decision);
    }

    fn restore_all_managed(
        &mut self,
        timestamp_ms: u64,
        reason: &str,
        out: &mut Vec<GovernorDecision>,
    ) {
        let keys: Vec<(u32, u64)> = self.managed.keys().copied().collect();
        for key in keys {
            self.restore_if_managed(key, 0.0, timestamp_ms, reason, out);
        }
    }

    fn push_audit(&mut self, timestamp_ms: u64, decision: &GovernorDecision, succeeded: bool) {
        self.next_seq = self.next_seq.saturating_add(1);
        if self.audit_log.len() >= MAX_GOVERNOR_AUDIT_ENTRIES {
            self.audit_log.pop_front();
        }
        self.audit_log.push_back(GovernorAuditEntry {
            seq: self.next_seq,
            timestamp_ms,
            pid: decision.pid,
            process_name: decision.process_name.clone(),
            kind: decision.kind,
            dry_run: decision.dry_run,
            reason: decision.reason.clone(),
            cpu_percent: decision.cpu_percent,
            succeeded,
        });
    }
}

fn find_matching_rule<'a>(rules: &'a [GovernorRule], process_name: &str) -> Option<&'a GovernorRule> {
    rules
        .iter()
        .find(|r| r.enabled && r.process_name.eq_ignore_ascii_case(process_name))
}

fn build_rule_targets(
    rule: &GovernorRule,
) -> (
    GovernorDecisionKind,
    Option<ProcessPriority>,
    Option<bool>,
    Option<u64>,
) {
    match rule.action {
        GovernorRuleAction::EcoQos => (
            GovernorDecisionKind::ThrottleEcoQos,
            Some(ProcessPriority::BelowNormal),
            Some(true),
            rule.affinity_mask,
        ),
        GovernorRuleAction::BelowNormal => (
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::BelowNormal),
            None,
            rule.affinity_mask,
        ),
        GovernorRuleAction::Idle => (
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::Idle),
            Some(true),
            rule.affinity_mask,
        ),
        GovernorRuleAction::Normal => (
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::Normal),
            Some(false),
            rule.affinity_mask,
        ),
        GovernorRuleAction::High => (
            GovernorDecisionKind::LowerPriority,
            Some(ProcessPriority::High),
            Some(false),
            rule.affinity_mask,
        ),
        GovernorRuleAction::AffinityOnly => (
            GovernorDecisionKind::SetAffinity,
            None,
            None,
            rule.affinity_mask,
        ),
        GovernorRuleAction::Exempt => (GovernorDecisionKind::Restore, None, None, None),
    }
}

fn apply_single_decision(decision: &GovernorDecision) -> bool {
    let mut ok = true;
    if let Some(eco) = decision.applied_eco_qos
        && set_process_eco_qos(decision.pid, eco).is_err()
    {
        ok = false;
    }
    if let Some(prio) = decision.applied_priority
        && set_process_priority(decision.pid, prio).is_err()
    {
        ok = false;
    }
    if let Some(mask) = decision.applied_affinity
        && mask != 0
        && set_process_affinity(decision.pid, mask).is_err()
    {
        ok = false;
    }
    ok
}

#[cfg(test)]
#[path = "tests/governor.rs"]
mod tests;

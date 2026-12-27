//! Decoupled [`AiHubService`] implementing [`IslandServiceProvider`] for multi-account AI quota
//! tracking, debounced/async refresh, resident-bar pinning, and local AI Coding Agent alerts.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use shell_island_core::{
    AiAccountSummary, AiAction, AiAgentEntry, AiHubSnapshot, AiQuotaEntry, IslandAction,
    IslandAlertBanner, IslandModuleId, IslandServiceProvider, IslandServiceStatus,
};

pub use crate::account_store::{
    DEFAULT_ACCOUNTS_FILE_NAME, default_accounts_storage_path, discover_local_ai_accounts,
};
use crate::account_store::{
    build_account_summary, build_secret_payload_from_input, is_missing_local_agent_quota,
    is_pure_auto_discovered, load_persisted_accounts_from_file, save_accounts_to_file,
};
use crate::adapter::{
    AdapterRegistry, AiAccountConfig, AiQuotaAdapter, QuotaQueryContext, now_unix_secs,
};
use crate::agent_probe_win::{collect_local_agent_probe_raw, probe_agents_from_snapshot};
use crate::agent_watcher::{
    AgentHintSignal, AiAgentWatcher, ObservedWindow, STALE_AGENT_ALERT_SECS,
    enumerate_top_level_windows, focus_agent_window, merge_file_and_probe_hints,
    read_hint_files_in_dir,
};
use crate::approval::ApprovalCenter;
use crate::credentials::{AiSecretPayload, CredentialStore, WindowsCredentialStore};

const DEFAULT_REFRESH_ALL_DEBOUNCE_SECS: u64 = 15;
const DEFAULT_ACCOUNT_DEBOUNCE_SECS: u64 = 3;
const DEFAULT_QUOTA_POLL_INTERVAL_SECS: u64 = 300;
const DEFAULT_AGENT_POLL_INTERVAL_SECS: u64 = 2;

#[derive(Debug, Clone, Copy)]
pub(crate) struct RefreshPolicy {
    pub(crate) refresh_all_debounce: Duration,
    pub(crate) account_debounce: Duration,
    pub(crate) quota_poll_interval: Duration,
    pub(crate) agent_poll_interval: Duration,
}

impl Default for RefreshPolicy {
    fn default() -> Self {
        Self {
            refresh_all_debounce: Duration::from_secs(DEFAULT_REFRESH_ALL_DEBOUNCE_SECS),
            account_debounce: Duration::from_secs(DEFAULT_ACCOUNT_DEBOUNCE_SECS),
            quota_poll_interval: Duration::from_secs(DEFAULT_QUOTA_POLL_INTERVAL_SECS),
            agent_poll_interval: Duration::from_secs(DEFAULT_AGENT_POLL_INTERVAL_SECS),
        }
    }
}

type OnChangeCallback = Arc<dyn Fn() + Send + Sync + 'static>;

fn agent_entries_changed(prev: &[AiAgentEntry], next: &[AiAgentEntry]) -> bool {
    if prev.len() != next.len() {
        return true;
    }
    prev.iter().zip(next.iter()).any(|(a, b)| {
        a.session_id != b.session_id
            || a.kind != b.kind
            || a.title != b.title
            || a.workspace_name != b.workspace_name
            || a.status != b.status
            || a.status_detail != b.status_detail
            || a.target_hwnd != b.target_hwnd
    })
}

pub(crate) struct HubState {
    pub(crate) active_subtab: u8,
    pub(crate) accounts: Vec<AiAccountConfig>,
    pub(crate) dismissed_auto_ids: Vec<String>,
    pub(crate) quotas: HashMap<String, AiQuotaEntry>,
    pub(crate) watcher: AiAgentWatcher,
    pub(crate) pending_alerts: Vec<(Instant, IslandAlertBanner)>,
    pub(crate) refreshing: bool,
    pub(crate) last_refresh_all_at: Option<Instant>,
    pub(crate) last_account_refresh_at: HashMap<String, Instant>,
    pub(crate) pending_refresh_all: bool,
    pub(crate) pending_refresh_accounts: Vec<String>,
    pub(crate) last_status_message: String,
}

impl HubState {
    fn push_and_prune_alerts(&mut self, alerts: Vec<IslandAlertBanner>, now: Instant) {
        let max_age = Duration::from_secs(STALE_AGENT_ALERT_SECS.max(1) as u64);
        self.pending_alerts
            .retain(|(ts, _)| now.saturating_duration_since(*ts) <= max_age);
        self.pending_alerts
            .extend(alerts.into_iter().map(|b| (now, b)));
    }
}

pub(crate) struct ServiceInner {
    registry: RwLock<AdapterRegistry>,
    credentials: Arc<dyn CredentialStore>,
    storage_path: Option<PathBuf>,
    pub(crate) auto_discover_local: bool,
    pub(crate) state: Mutex<HubState>,
    pub(crate) wake_cond: Condvar,
    pub(crate) running: AtomicBool,
    pub(crate) policy: Mutex<RefreshPolicy>,
    on_change: RwLock<Option<OnChangeCallback>>,
    approval: Arc<ApprovalCenter>,
}

impl ServiceInner {
    fn notify_on_change(&self) {
        let cb = self
            .on_change
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    fn merge_discovered_accounts(&self, discovered: Vec<AiAccountConfig>) -> usize {
        if discovered.is_empty() {
            return 0;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut added = 0usize;
        for acc in discovered {
            if st
                .dismissed_auto_ids
                .iter()
                .any(|id| id == &acc.account_id)
            {
                continue;
            }
            if st.accounts.iter().any(|a| a.account_id == acc.account_id) {
                continue;
            }
            if st.accounts.iter().any(|a| a.provider == acc.provider) {
                continue;
            }
            st.accounts.push(acc);
            added += 1;
        }
        added
    }

    pub(crate) fn sync_discovered_local_accounts(&self) -> usize {
        if !self.auto_discover_local {
            return 0;
        }
        let discovered = discover_local_ai_accounts();
        let (pruned, to_save_after_prune) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let mut removed_ids = Vec::new();
            st.accounts.retain(|acc| {
                if !is_pure_auto_discovered(acc) {
                    return true;
                }
                let still_present = discovered.iter().any(|d| d.account_id == acc.account_id);
                if !still_present {
                    removed_ids.push(acc.account_id.clone());
                }
                still_present
            });
            for id in &removed_ids {
                st.quotas.remove(id);
                st.last_account_refresh_at.remove(id);
            }
            let pruned = removed_ids.len();
            let snapshot = (pruned > 0 && self.storage_path.is_some())
                .then(|| (st.accounts.clone(), st.dismissed_auto_ids.clone()));
            (pruned, snapshot)
        };
        let added = self.merge_discovered_accounts(discovered);
        if added > 0 {
            let to_save = {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                self.storage_path
                    .as_ref()
                    .map(|_| (st.accounts.clone(), st.dismissed_auto_ids.clone()))
            };
            if let Some((accounts, dismissed)) = to_save {
                self.persist_accounts_if_configured(&accounts, &dismissed);
            }
        } else if let Some((accounts, dismissed)) = to_save_after_prune {
            self.persist_accounts_if_configured(&accounts, &dismissed);
        }
        if pruned > 0 || added > 0 {
            self.notify_on_change();
        }
        added
    }

    pub(crate) fn refresh_accounts_list(&self, targets: Vec<AiAccountConfig>) -> Vec<AiQuotaEntry> {
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.refreshing = true;
        }

        let now = now_unix_secs();
        let mut results = Vec::with_capacity(targets.len());
        for account in &targets {
            if !account.enabled {
                continue;
            }
            let entry = {
                let reg = self.registry.read().unwrap_or_else(|e| e.into_inner());
                let ctx = QuotaQueryContext {
                    account,
                    credentials: self.credentials.as_ref(),
                    now_unix_secs: now,
                };
                reg.fetch_for_account(&ctx)
            };
            results.push(entry);
        }

        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let healthy_count = results.iter().filter(|e| e.healthy).count();
            for entry in &results {
                // Preserve live pin / appearance edits made while I/O was in flight.
                let mut merged = entry.clone();
                if let Some(cfg) = st
                    .accounts
                    .iter()
                    .find(|a| a.account_id == merged.account_id)
                {
                    merged.label = cfg.label.clone();
                    merged.accent_rgb = cfg.accent_rgb;
                    merged.pin_on_resident_bar = cfg.pin_on_resident_bar;
                }
                st.quotas.insert(merged.account_id.clone(), merged);
            }
            st.refreshing = false;
            st.last_status_message = if results.is_empty() {
                "未配置启用中的 AI 账号".to_owned()
            } else {
                format!("已刷新 {}/{} 个正常账号", healthy_count, results.len())
            };
        }

        self.notify_on_change();
        results
    }

    pub(crate) fn poll_agents_once(&self) -> Vec<IslandAlertBanner> {
        let now = now_unix_secs();
        let hint_dirs = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.watcher.hint_dirs().to_vec()
        };
        let windows = enumerate_top_level_windows();
        let mut file_hints = Vec::new();
        for dir in &hint_dirs {
            file_hints.extend(read_hint_files_in_dir(dir, now));
        }
        let (procs, raw_mtimes) = collect_local_agent_probe_raw(&windows);

        let (alerts, changed) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let prev_entries = st.watcher.entries().to_vec();
            let filtered_mtimes = st.watcher.filter_sustained_mtimes(raw_mtimes, now);
            let probe_hints = probe_agents_from_snapshot(&procs, &windows, filtered_mtimes, now);
            let hints = merge_file_and_probe_hints(file_hints, probe_hints);
            let alerts = st.watcher.ingest_observations(&windows, &hints, now);
            let drained = st.watcher.take_alerts_at(now);
            st.push_and_prune_alerts(drained, Instant::now());
            let changed =
                !alerts.is_empty() || agent_entries_changed(&prev_entries, st.watcher.entries());
            (alerts, changed)
        };
        if changed {
            self.notify_on_change();
        }
        alerts
    }

    fn persist_accounts_if_configured(
        &self,
        accounts: &[AiAccountConfig],
        dismissed_auto_ids: &[String],
    ) {
        if let Some(ref path) = self.storage_path {
            let _ = save_accounts_to_file(path, accounts, dismissed_auto_ids);
        }
    }
}

/// Decoupled AI Quota & Local Coding Agent Hub service implementing [`IslandServiceProvider`].
pub struct AiHubService {
    inner: Arc<ServiceInner>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl AiHubService {
    /// Creates an in-memory service backed by all 14 built-in adapters and [`WindowsCredentialStore`].
    pub fn new() -> Self {
        Self::with_components(
            Vec::new(),
            AdapterRegistry::with_builtin_adapters(),
            Arc::new(WindowsCredentialStore::new()),
            AiAgentWatcher::new(),
        )
    }

    /// Creates a persistent service storing non-secret account metadata at
    /// `%APPDATA%\rune-mac-shell\island_ai_accounts.json` and auto-discovering local AI CLIs.
    pub fn new_default() -> Self {
        let path = default_accounts_storage_path();
        let persisted = load_persisted_accounts_from_file(&path).unwrap_or_default();
        let svc = Self::with_components_internal(
            persisted.accounts,
            persisted.dismissed_auto_ids,
            AdapterRegistry::with_builtin_adapters(),
            Arc::new(WindowsCredentialStore::new()),
            AiAgentWatcher::new(),
            Some(path),
            true,
        );
        let _ = svc.inner.sync_discovered_local_accounts();
        svc
    }

    /// Creates a persistent service storing non-secret account metadata at `path`.
    /// Loads existing accounts on construction if `path` exists; secrets remain in Windows Vault.
    pub fn new_with_storage(path: PathBuf) -> Self {
        let persisted = load_persisted_accounts_from_file(&path).unwrap_or_default();
        Self::with_components_internal(
            persisted.accounts,
            persisted.dismissed_auto_ids,
            AdapterRegistry::with_builtin_adapters(),
            Arc::new(WindowsCredentialStore::new()),
            AiAgentWatcher::new(),
            Some(path),
            false,
        )
    }

    /// Creates an in-memory service with explicit accounts, adapter registry, credential store, and watcher.
    pub fn with_components(
        accounts: Vec<AiAccountConfig>,
        registry: AdapterRegistry,
        credentials: Arc<dyn CredentialStore>,
        watcher: AiAgentWatcher,
    ) -> Self {
        Self::with_components_and_storage(accounts, registry, credentials, watcher, None)
    }

    /// Creates a service with explicit components and an optional JSON persistence path for
    /// non-secret account metadata.
    pub fn with_components_and_storage(
        accounts: Vec<AiAccountConfig>,
        registry: AdapterRegistry,
        credentials: Arc<dyn CredentialStore>,
        watcher: AiAgentWatcher,
        storage_path: Option<PathBuf>,
    ) -> Self {
        let persisted = storage_path
            .as_deref()
            .and_then(|p| load_persisted_accounts_from_file(p).ok())
            .unwrap_or_default();
        let initial_accounts = if accounts.is_empty() {
            persisted.accounts
        } else {
            accounts
        };
        Self::with_components_internal(
            initial_accounts,
            persisted.dismissed_auto_ids,
            registry,
            credentials,
            watcher,
            storage_path,
            false,
        )
    }

    fn with_components_internal(
        accounts: Vec<AiAccountConfig>,
        dismissed_auto_ids: Vec<String>,
        registry: AdapterRegistry,
        credentials: Arc<dyn CredentialStore>,
        watcher: AiAgentWatcher,
        storage_path: Option<PathBuf>,
        auto_discover_local: bool,
    ) -> Self {
        let inner = Arc::new(ServiceInner {
            registry: RwLock::new(registry),
            credentials,
            storage_path,
            auto_discover_local,
            state: Mutex::new(HubState {
                active_subtab: 0,
                accounts,
                dismissed_auto_ids,
                quotas: HashMap::new(),
                watcher,
                pending_alerts: Vec::new(),
                refreshing: false,
                last_refresh_all_at: None,
                last_account_refresh_at: HashMap::new(),
                pending_refresh_all: false,
                pending_refresh_accounts: Vec::new(),
                last_status_message: "AI Hub 就绪".to_owned(),
            }),
            wake_cond: Condvar::new(),
            running: AtomicBool::new(false),
            policy: Mutex::new(RefreshPolicy::default()),
            on_change: RwLock::new(None),
            approval: Arc::new(ApprovalCenter::new()),
        });
        Self {
            inner,
            worker: Mutex::new(None),
        }
    }

    /// Registers a callback invoked after quota refreshes, account mutations, and agent changes.
    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.set_on_change_arc(Arc::new(cb));
    }

    /// Registers a pre-boxed shared `Arc` change callback.
    pub fn set_on_change_arc(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.inner.approval.set_on_change(Arc::clone(&cb));
        let mut slot = self
            .inner
            .on_change
            .write()
            .unwrap_or_else(|e| e.into_inner());
        *slot = Some(cb);
    }

    /// Merges auto-discovered accounts into this service, skipping existing or explicitly dismissed IDs.
    pub fn merge_discovered_accounts(&self, discovered: Vec<AiAccountConfig>) -> usize {
        self.inner.merge_discovered_accounts(discovered)
    }

    /// Registers or replaces a provider adapter at runtime.
    pub fn register_adapter(&self, adapter: Arc<dyn AiQuotaAdapter>) {
        let mut reg = self.inner.registry.write().unwrap_or_else(|e| e.into_inner());
        reg.register(adapter);
    }

    /// Configures refresh debounce windows (useful for tuning or tests).
    pub fn set_debounce_window(&self, refresh_all: Duration, per_account: Duration) {
        let mut pol = self.inner.policy.lock().unwrap_or_else(|e| e.into_inner());
        pol.refresh_all_debounce = refresh_all;
        pol.account_debounce = per_account;
    }

    /// Configures background polling intervals for quotas and local coding agents.
    pub fn set_poll_intervals(&self, quota_interval: Duration, agent_interval: Duration) {
        let mut pol = self.inner.policy.lock().unwrap_or_else(|e| e.into_inner());
        pol.quota_poll_interval = quota_interval;
        pol.agent_poll_interval = agent_interval;
    }

    /// Returns a cloned list of all configured accounts.
    pub fn accounts(&self) -> Vec<AiAccountConfig> {
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        st.accounts.clone()
    }

    /// Returns non-secret account summaries for the Component Library AI configuration panel.
    pub fn account_summaries(&self) -> Vec<AiAccountSummary> {
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        st.accounts
            .iter()
            .map(|acc| build_account_summary(acc, st.quotas.get(&acc.account_id)))
            .collect()
    }

    /// Adds or updates an account and optionally persists its API key or session cookie/token.
    pub fn upsert_account_with_secret(
        &self,
        mut config: AiAccountConfig,
        secret: Option<&str>,
    ) -> Result<(), String> {
        let account_id = config.account_id.trim().to_owned();
        if account_id.is_empty() {
            return Err("账号 ID 不能为空".to_owned());
        }
        config.account_id = account_id.clone();
        if config.label.trim().is_empty() {
            config.label = config.provider.display_name().to_owned();
        }
        if let Some(raw_secret) = secret.map(str::trim).filter(|s| !s.is_empty()) {
            let payload = build_secret_payload_from_input(raw_secret);
            self.save_account_secret(&account_id, &payload)?;
        }
        self.upsert_account(config);
        if self.inner.running.load(Ordering::Acquire) {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.pending_refresh_accounts.iter().any(|id| id == &account_id) {
                st.pending_refresh_accounts.push(account_id);
            }
            self.inner.wake_cond.notify_all();
        }
        Ok(())
    }

    /// Deletes an account configuration, its cached quota entry, and any stored credential.
    pub fn delete_account(&self, account_id: &str) -> Result<(), String> {
        let trimmed = account_id.trim();
        if trimmed.is_empty() {
            return Err("账号 ID 不能为空".to_owned());
        }
        if !self.remove_account(trimmed) {
            return Err(format!("未找到 AI 账号: {trimmed}"));
        }
        let _ = self.delete_account_secret(trimmed);
        Ok(())
    }

    /// Adds a new account or updates an existing account with the same `account_id`.
    pub fn upsert_account(&self, config: AiAccountConfig) {
        let to_save = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.dismissed_auto_ids.retain(|id| id != &config.account_id);
            if let Some(existing) = st
                .accounts
                .iter_mut()
                .find(|a| a.account_id == config.account_id)
            {
                *existing = config.clone();
            } else {
                st.accounts.push(config.clone());
            }
            if let Some(entry) = st.quotas.get_mut(&config.account_id) {
                entry.label = config.label;
                entry.accent_rgb = config.accent_rgb;
                entry.pin_on_resident_bar = config.pin_on_resident_bar;
            }
            self.inner
                .storage_path
                .as_ref()
                .map(|_| (st.accounts.clone(), st.dismissed_auto_ids.clone()))
        };
        if let Some((accounts, dismissed)) = to_save {
            self.inner
                .persist_accounts_if_configured(&accounts, &dismissed);
        }
        self.inner.notify_on_change();
    }

    /// Removes an account configuration and its cached quota entry.
    pub fn remove_account(&self, account_id: &str) -> bool {
        let (removed, to_save) = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let before = st.accounts.len();
            st.accounts.retain(|a| a.account_id != account_id);
            st.quotas.remove(account_id);
            st.last_account_refresh_at.remove(account_id);
            let removed = st.accounts.len() < before;
            if removed
                && account_id.starts_with("auto:")
                && !st.dismissed_auto_ids.iter().any(|id| id == account_id)
            {
                st.dismissed_auto_ids.push(account_id.to_owned());
            }
            let snapshot = (removed && self.inner.storage_path.is_some())
                .then(|| (st.accounts.clone(), st.dismissed_auto_ids.clone()));
            (removed, snapshot)
        };
        if let Some((accounts, dismissed)) = to_save {
            self.inner
                .persist_accounts_if_configured(&accounts, &dismissed);
        }
        if removed {
            self.inner.notify_on_change();
        }
        removed
    }

    /// Updates custom label and/or accent RGB color for a configured account.
    pub fn set_account_appearance(
        &self,
        account_id: &str,
        label: Option<String>,
        accent_rgb: Option<[u8; 3]>,
    ) -> bool {
        let to_save = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(cfg) = st.accounts.iter_mut().find(|a| a.account_id == account_id) else {
                return false;
            };
            if let Some(new_label) = label {
                cfg.label = new_label;
            }
            if let Some(rgb) = accent_rgb {
                cfg.accent_rgb = rgb;
            }
            let updated_label = cfg.label.clone();
            let updated_rgb = cfg.accent_rgb;
            if let Some(entry) = st.quotas.get_mut(account_id) {
                entry.label = updated_label;
                entry.accent_rgb = updated_rgb;
            }
            self.inner
                .storage_path
                .as_ref()
                .map(|_| (st.accounts.clone(), st.dismissed_auto_ids.clone()))
        };
        if let Some((accounts, dismissed)) = to_save {
            self.inner
                .persist_accounts_if_configured(&accounts, &dismissed);
        }
        true
    }

    /// Toggles `pin_on_resident_bar` on the specified account, returning its new state.
    pub fn toggle_resident_pin(&self, account_id: &str) -> Option<bool> {
        let (pinned, to_save) = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let cfg = st.accounts.iter_mut().find(|a| a.account_id == account_id)?;
            cfg.pin_on_resident_bar = !cfg.pin_on_resident_bar;
            let pinned = cfg.pin_on_resident_bar;
            if let Some(entry) = st.quotas.get_mut(account_id) {
                entry.pin_on_resident_bar = pinned;
            }
            let snapshot = self
                .inner
                .storage_path
                .as_ref()
                .map(|_| (st.accounts.clone(), st.dismissed_auto_ids.clone()));
            (pinned, snapshot)
        };
        if let Some((accounts, dismissed)) = to_save {
            self.inner
                .persist_accounts_if_configured(&accounts, &dismissed);
        }
        Some(pinned)
    }

    /// Saves encrypted credentials for `account_id` through the configured [`CredentialStore`].
    pub fn save_account_secret(
        &self,
        account_id: &str,
        payload: &AiSecretPayload,
    ) -> Result<(), String> {
        self.inner.credentials.save_secret(account_id, payload)
    }

    /// Deletes stored credentials for `account_id`.
    pub fn delete_account_secret(&self, account_id: &str) -> Result<(), String> {
        self.inner.credentials.delete_secret(account_id)
    }

    /// Synchronously refreshes all enabled accounts, bypassing the debounce timer.
    pub fn refresh_all_sync(&self) -> Vec<AiQuotaEntry> {
        let _ = self.inner.sync_discovered_local_accounts();
        let targets = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.last_refresh_all_at = Some(Instant::now());
            st.pending_refresh_all = false;
            st.accounts.clone()
        };
        self.inner.refresh_accounts_list(targets)
    }

    /// Synchronously refreshes one account by `account_id`, bypassing the debounce timer.
    pub fn refresh_account_sync(&self, account_id: &str) -> Option<AiQuotaEntry> {
        let target = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.last_account_refresh_at
                .insert(account_id.to_owned(), Instant::now());
            st.accounts
                .iter()
                .find(|a| a.account_id == account_id)
                .cloned()
        }?;
        self.inner
            .refresh_accounts_list(vec![target])
            .into_iter()
            .next()
    }

    /// Triggers a debounced refresh of all accounts. Returns `false` if suppressed by debounce.
    pub fn request_refresh_all(&self) -> bool {
        let debounce = self
            .inner
            .policy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .refresh_all_debounce;
        let run_sync = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if st
                .last_refresh_all_at
                .is_some_and(|t| t.elapsed() < debounce)
            {
                return false;
            }
            st.last_refresh_all_at = Some(Instant::now());
            if self.inner.running.load(Ordering::Acquire) {
                st.pending_refresh_all = true;
                self.inner.wake_cond.notify_all();
                return true;
            }
            true
        };
        if run_sync {
            let _ = self.inner.sync_discovered_local_accounts();
            let targets = {
                let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                st.accounts.clone()
            };
            let _ = self.inner.refresh_accounts_list(targets);
        }
        true
    }

    /// Triggers a debounced single-account refresh. Returns `false` if unknown or debounced.
    pub fn request_refresh_account(&self, account_id: &str) -> bool {
        let debounce = self
            .inner
            .policy
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .account_debounce;
        let target_if_sync = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(account) = st.accounts.iter().find(|a| a.account_id == account_id).cloned()
            else {
                return false;
            };
            if st
                .last_account_refresh_at
                .get(account_id)
                .is_some_and(|t| t.elapsed() < debounce)
            {
                return false;
            }
            st.last_account_refresh_at
                .insert(account_id.to_owned(), Instant::now());
            if self.inner.running.load(Ordering::Acquire) {
                if !st.pending_refresh_accounts.iter().any(|id| id == account_id) {
                    st.pending_refresh_accounts.push(account_id.to_owned());
                }
                self.inner.wake_cond.notify_all();
                return true;
            }
            account
        };
        let _ = self.inner.refresh_accounts_list(vec![target_if_sync]);
        true
    }

    /// Polls live OS windows and read-only hint directories once for local AI Coding Agents.
    pub fn poll_agents_sync(&self) -> Vec<IslandAlertBanner> {
        self.inner.poll_agents_once()
    }

    /// Ingests synthetic or pre-collected window/hint observations into the agent watcher.
    pub fn ingest_agent_observations(
        &self,
        windows: &[ObservedWindow],
        hints: &[AgentHintSignal],
        now_unix_secs: i64,
    ) -> Vec<IslandAlertBanner> {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        let new_alerts = st.watcher.ingest_observations(windows, hints, now_unix_secs);
        let drained = st.watcher.take_alerts_at(now_unix_secs);
        st.push_and_prune_alerts(drained, Instant::now());
        new_alerts
    }

    /// Returns a read-only UI snapshot ordered by configured accounts.
    pub fn snapshot(&self) -> AiHubSnapshot {
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut quotas = Vec::with_capacity(st.accounts.len());
        for acc in &st.accounts {
            if !acc.enabled {
                continue;
            }
            if let Some(cached) = st.quotas.get(&acc.account_id) {
                if is_pure_auto_discovered(acc) && is_missing_local_agent_quota(cached) {
                    continue;
                }
                quotas.push(cached.clone());
            } else {
                quotas.push(AiQuotaEntry {
                    account_id: acc.account_id.clone(),
                    provider: acc.provider,
                    label: acc.label.clone(),
                    accent_rgb: acc.accent_rgb,
                    pin_on_resident_bar: acc.pin_on_resident_bar,
                    primary_remaining_01: None,
                    primary_text: "待刷新".to_owned(),
                    secondary_text: String::new(),
                    reset_countdown_text: String::new(),
                    quota_bars: Vec::new(),
                    healthy: true,
                    error_hint: None,
                    updated_unix_secs: 0,
                });
            }
        }
        let mut agents = self.inner.approval.hook_sessions();
        for entry in st.watcher.entries() {
            if !agents.iter().any(|h| h.target_hwnd != 0 && h.target_hwnd == entry.target_hwnd) {
                agents.push(entry.clone());
            }
        }
        AiHubSnapshot {
            active_subtab: st.active_subtab,
            quotas,
            agents,
            pending_approvals: self.inner.approval.pending_approvals(),
            terminal_notices: self.inner.approval.terminal_notices(),
            hook_status: self.inner.approval.hook_status(),
            refreshing: st.refreshing,
        }
    }

    /// Returns the shared full-duplex [`ApprovalCenter`] for Named Pipe bridge integration.
    pub fn approval_center(&self) -> Arc<ApprovalCenter> {
        Arc::clone(&self.inner.approval)
    }

    /// Returns quota cards currently pinned to NanoIsland's compact resident status bar
    /// without cloning agents, approvals, or hook statuses.
    pub fn pinned_quotas(&self) -> Vec<AiQuotaEntry> {
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        for acc in &st.accounts {
            if !acc.enabled || !acc.pin_on_resident_bar {
                continue;
            }
            if let Some(entry) = st.quotas.get(&acc.account_id)
                && entry.pin_on_resident_bar
            {
                out.push(entry.clone());
            }
        }
        out
    }

    /// Discards any queued historical agent alerts (used when NanoIsland transitions from
    /// disabled to enabled so previously finished sessions are never replayed as fresh).
    pub fn clear_pending_alerts(&self) {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        st.pending_alerts.clear();
        let _ = st.watcher.take_alerts();
    }

    /// Drains queued high-visibility alert banners (e.g. `AiAgentDone` completion/approval alerts),
    /// pruning any completion banners that aged past `STALE_AGENT_ALERT_SECS`.
    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        let now_inst = Instant::now();
        let extra = st.watcher.take_alerts_at(now_unix_secs());
        st.push_and_prune_alerts(extra, now_inst);
        st.push_and_prune_alerts(self.inner.approval.take_alerts(), now_inst);
        std::mem::take(&mut st.pending_alerts)
            .into_iter()
            .map(|(_, banner)| banner)
            .collect()
    }
}

impl Default for AiHubService {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandServiceProvider for AiHubService {
    fn module_id(&self) -> IslandModuleId {
        IslandModuleId::Ai
    }

    fn start(&self) {
        if self
            .inner
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let spawned = thread::Builder::new()
            .name("nanoisland-ai-hub".to_owned())
            .spawn(move || crate::worker::background_worker_loop(&inner));
        if let Ok(handle) = spawned {
            let mut slot = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(handle);
        } else {
            self.inner.running.store(false, Ordering::Release);
        }
    }

    fn stop(&self) {
        self.inner.running.store(false, Ordering::Release);
        self.inner.approval.cancel_all_waiters();
        self.inner.wake_cond.notify_all();
        let maybe_handle = {
            let mut slot = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            slot.take()
        };
        if let Some(handle) = maybe_handle {
            let _ = handle.join();
        }
    }

    fn status(&self) -> IslandServiceStatus {
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        let enabled_count = st.accounts.iter().filter(|a| a.enabled).count();
        let unhealthy = st
            .quotas
            .values()
            .filter(|q| !q.healthy)
            .count();
        IslandServiceStatus {
            running: self.inner.running.load(Ordering::Acquire),
            healthy: enabled_count == 0 || unhealthy < enabled_count,
            message: st.last_status_message.clone(),
        }
    }

    fn handle_action(&self, action: &IslandAction) -> bool {
        match action {
            IslandAction::Ai(ai_action) => match ai_action {
                AiAction::SetSubTab(tab) => {
                    let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.active_subtab = (*tab).min(1);
                    true
                }
                AiAction::RefreshAll => {
                    let _ = self.request_refresh_all();
                    true
                }
                AiAction::RefreshAccount(account_id) => {
                    let _ = self.request_refresh_account(account_id);
                    true
                }
                AiAction::ToggleResidentPin(account_id) => {
                    self.toggle_resident_pin(account_id).is_some()
                }
                AiAction::FocusAgentWindow(hwnd) => {
                    let _ = focus_agent_window(*hwnd);
                    true
                }
                AiAction::DismissCompletedAgent(session_id) => {
                    let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.watcher.dismiss_completed(session_id)
                }
                AiAction::ResolveApproval { moment_id, decision_id } => {
                    self.inner.approval.resolve_approval(moment_id, decision_id)
                }
                AiAction::FocusApprovalTerminal(moment_id) => {
                    self.inner.approval.focus_approval_terminal(moment_id)
                }
                AiAction::DismissTerminalNotice(notice_id) => {
                    self.inner.approval.dismiss_terminal_notice(notice_id)
                }
                AiAction::ToggleAgentHook { target, enable } => {
                    self.inner.approval.toggle_hook(target, *enable, None)
                }
            },
            IslandAction::TriggerAlertAction { payload, .. } => {
                if let Some(raw_hwnd) = payload.strip_prefix("focus_hwnd:")
                    && let Ok(hwnd) = raw_hwnd.trim().parse::<isize>()
                {
                    let _ = focus_agent_window(hwnd);
                    return true;
                }
                false
            }
            _ => false,
        }
    }
}

impl Drop for AiHubService {
    fn drop(&mut self) {
        self.stop();
    }
}

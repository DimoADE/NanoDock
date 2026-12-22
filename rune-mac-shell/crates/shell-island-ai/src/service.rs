//! Decoupled [`AiHubService`] implementing [`IslandServiceProvider`] for multi-account AI quota
//! tracking, debounced/async refresh, resident-bar pinning, and local AI Coding Agent alerts.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use shell_island_core::{
    AiAction, AiHubSnapshot, AiQuotaEntry, IslandAction, IslandAlertBanner, IslandModuleId,
    IslandServiceProvider, IslandServiceStatus,
};

use crate::adapter::{
    AdapterRegistry, AiAccountConfig, AiQuotaAdapter, QuotaQueryContext, now_unix_secs,
};
use crate::agent_watcher::{
    AgentHintSignal, AiAgentWatcher, ObservedWindow, enumerate_top_level_windows,
    focus_agent_window, read_hint_files_in_dir,
};
use crate::credentials::{AiSecretPayload, CredentialStore, WindowsCredentialStore};

/// Default JSON file name persisted under `%APPDATA%\rune-mac-shell\`.
pub const DEFAULT_ACCOUNTS_FILE_NAME: &str = "island_ai_accounts.json";

const ACCOUNTS_SCHEMA_VERSION: u32 = 1;
const DEFAULT_REFRESH_ALL_DEBOUNCE_SECS: u64 = 15;
const DEFAULT_ACCOUNT_DEBOUNCE_SECS: u64 = 3;
const DEFAULT_QUOTA_POLL_INTERVAL_SECS: u64 = 300;
const DEFAULT_AGENT_POLL_INTERVAL_SECS: u64 = 2;

/// Returns the default persistence path (`%APPDATA%\rune-mac-shell\island_ai_accounts.json`).
pub fn default_accounts_storage_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join(DEFAULT_ACCOUNTS_FILE_NAME)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedAiAccounts {
    #[serde(default = "default_accounts_schema_version")]
    schema_version: u32,
    #[serde(default)]
    accounts: Vec<AiAccountConfig>,
}

const fn default_accounts_schema_version() -> u32 {
    ACCOUNTS_SCHEMA_VERSION
}

fn load_accounts_from_file(path: &Path) -> Result<Vec<AiAccountConfig>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("读取 AI 账号配置失败: {e}"))?;
    if let Ok(envelope) = serde_json::from_str::<PersistedAiAccounts>(&raw) {
        return Ok(envelope.accounts);
    }
    serde_json::from_str::<Vec<AiAccountConfig>>(&raw)
        .map_err(|e| format!("解析 AI 账号配置失败: {e}"))
}

fn save_accounts_to_file(path: &Path, accounts: &[AiAccountConfig]) -> Result<(), String> {
    let envelope = PersistedAiAccounts {
        schema_version: ACCOUNTS_SCHEMA_VERSION,
        accounts: accounts.to_vec(),
    };
    let payload = serde_json::to_string_pretty(&envelope)
        .map_err(|e| format!("序列化 AI 账号配置失败: {e}"))?;
    write_atomic(path, payload.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 AI 配置目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = File::create(&tmp).map_err(|e| format!("创建临时 AI 配置文件失败: {e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入临时 AI 配置文件失败: {e}"))?;
        let _ = file.sync_all();
    }
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, bytes).map_err(|e| format!("写入 AI 配置文件失败: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct RefreshPolicy {
    refresh_all_debounce: Duration,
    account_debounce: Duration,
    quota_poll_interval: Duration,
    agent_poll_interval: Duration,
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

struct HubState {
    active_subtab: u8,
    accounts: Vec<AiAccountConfig>,
    quotas: HashMap<String, AiQuotaEntry>,
    watcher: AiAgentWatcher,
    pending_alerts: Vec<IslandAlertBanner>,
    refreshing: bool,
    last_refresh_all_at: Option<Instant>,
    last_account_refresh_at: HashMap<String, Instant>,
    pending_refresh_all: bool,
    pending_refresh_accounts: Vec<String>,
    last_status_message: String,
}

struct ServiceInner {
    registry: RwLock<AdapterRegistry>,
    credentials: Arc<dyn CredentialStore>,
    storage_path: Option<PathBuf>,
    state: Mutex<HubState>,
    wake_cond: Condvar,
    running: AtomicBool,
    policy: Mutex<RefreshPolicy>,
}

impl ServiceInner {
    fn refresh_accounts_list(&self, targets: Vec<AiAccountConfig>) -> Vec<AiQuotaEntry> {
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
        results
    }

    fn poll_agents_once(&self) -> Vec<IslandAlertBanner> {
        let now = now_unix_secs();
        let hint_dirs = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.watcher.hint_dirs().to_vec()
        };
        let windows = enumerate_top_level_windows();
        let mut hints = Vec::new();
        for dir in &hint_dirs {
            hints.extend(read_hint_files_in_dir(dir, now));
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let alerts = st.watcher.ingest_observations(&windows, &hints, now);
        let drained = st.watcher.take_alerts();
        st.pending_alerts.extend(drained);
        alerts
    }

    fn persist_accounts_if_configured(&self, accounts: &[AiAccountConfig]) {
        if let Some(ref path) = self.storage_path {
            let _ = save_accounts_to_file(path, accounts);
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
    /// `%APPDATA%\rune-mac-shell\island_ai_accounts.json`.
    pub fn new_default() -> Self {
        Self::new_with_storage(default_accounts_storage_path())
    }

    /// Creates a persistent service storing non-secret account metadata at `path`.
    /// Loads existing accounts on construction if `path` exists; secrets remain in Windows Vault.
    pub fn new_with_storage(path: PathBuf) -> Self {
        let loaded = load_accounts_from_file(&path).unwrap_or_default();
        Self::with_components_and_storage(
            loaded,
            AdapterRegistry::with_builtin_adapters(),
            Arc::new(WindowsCredentialStore::new()),
            AiAgentWatcher::new(),
            Some(path),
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
        let initial_accounts = if accounts.is_empty() {
            storage_path
                .as_deref()
                .and_then(|p| load_accounts_from_file(p).ok())
                .unwrap_or_default()
        } else {
            accounts
        };
        let inner = Arc::new(ServiceInner {
            registry: RwLock::new(registry),
            credentials,
            storage_path,
            state: Mutex::new(HubState {
                active_subtab: 0,
                accounts: initial_accounts,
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
        });
        Self {
            inner,
            worker: Mutex::new(None),
        }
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

    /// Adds a new account or updates an existing account with the same `account_id`.
    pub fn upsert_account(&self, config: AiAccountConfig) {
        let to_save = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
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
            self.inner.storage_path.as_ref().map(|_| st.accounts.clone())
        };
        if let Some(snapshot) = to_save {
            self.inner.persist_accounts_if_configured(&snapshot);
        }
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
            let snapshot = (removed && self.inner.storage_path.is_some())
                .then(|| st.accounts.clone());
            (removed, snapshot)
        };
        if let Some(snapshot) = to_save {
            self.inner.persist_accounts_if_configured(&snapshot);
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
            self.inner.storage_path.as_ref().map(|_| st.accounts.clone())
        };
        if let Some(snapshot) = to_save {
            self.inner.persist_accounts_if_configured(&snapshot);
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
            let snapshot = self.inner.storage_path.as_ref().map(|_| st.accounts.clone());
            (pinned, snapshot)
        };
        if let Some(snapshot) = to_save {
            self.inner.persist_accounts_if_configured(&snapshot);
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
        let targets_if_sync = {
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
            st.accounts.clone()
        };
        let _ = self.inner.refresh_accounts_list(targets_if_sync);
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
        let drained = st.watcher.take_alerts();
        st.pending_alerts.extend(drained);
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
                    secondary_text: acc.provider.display_name().to_owned(),
                    reset_countdown_text: String::new(),
                    healthy: true,
                    error_hint: None,
                    updated_unix_secs: 0,
                });
            }
        }
        AiHubSnapshot {
            active_subtab: st.active_subtab,
            quotas,
            agents: st.watcher.entries().to_vec(),
            refreshing: st.refreshing,
        }
    }

    /// Returns quota cards currently pinned to NanoIsland's compact resident status bar.
    pub fn pinned_quotas(&self) -> Vec<AiQuotaEntry> {
        self.snapshot()
            .quotas
            .into_iter()
            .filter(|q| q.pin_on_resident_bar)
            .collect()
    }

    /// Drains queued high-visibility alert banners (e.g. `AiAgentDone` completion/approval alerts).
    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        let extra = st.watcher.take_alerts();
        st.pending_alerts.extend(extra);
        std::mem::take(&mut st.pending_alerts)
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
            .spawn(move || background_worker_loop(&inner));
        if let Ok(handle) = spawned {
            let mut slot = self.worker.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(handle);
        } else {
            self.inner.running.store(false, Ordering::Release);
        }
    }

    fn stop(&self) {
        self.inner.running.store(false, Ordering::Release);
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

fn background_worker_loop(inner: &ServiceInner) {
    let mut last_quota_poll = Instant::now();
    let mut last_agent_poll = Instant::now()
        .checked_sub(Duration::from_secs(DEFAULT_AGENT_POLL_INTERVAL_SECS))
        .unwrap_or_else(Instant::now);

    while inner.running.load(Ordering::Acquire) {
        let policy = *inner.policy.lock().unwrap_or_else(|e| e.into_inner());

        let (do_all, specific_ids, all_accounts) = {
            let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let periodic_due =
                !st.accounts.is_empty() && last_quota_poll.elapsed() >= policy.quota_poll_interval;
            let do_all = st.pending_refresh_all || periodic_due;
            st.pending_refresh_all = false;
            let specific_ids = std::mem::take(&mut st.pending_refresh_accounts);
            let accounts = if do_all || !specific_ids.is_empty() {
                st.accounts.clone()
            } else {
                Vec::new()
            };
            (do_all, specific_ids, accounts)
        };

        if do_all {
            let _ = inner.refresh_accounts_list(all_accounts);
            last_quota_poll = Instant::now();
        } else if !specific_ids.is_empty() {
            let targets: Vec<AiAccountConfig> = all_accounts
                .into_iter()
                .filter(|a| specific_ids.iter().any(|id| id == &a.account_id))
                .collect();
            if !targets.is_empty() {
                let _ = inner.refresh_accounts_list(targets);
            }
        }

        if last_agent_poll.elapsed() >= policy.agent_poll_interval {
            let _ = inner.poll_agents_once();
            last_agent_poll = Instant::now();
        }

        let guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.running.load(Ordering::Acquire) {
            break;
        }
        if guard.pending_refresh_all || !guard.pending_refresh_accounts.is_empty() {
            continue;
        }
        let wait_dur = policy.agent_poll_interval.min(Duration::from_secs(2));
        let _ = inner.wake_cond.wait_timeout(guard, wait_dur);
    }
}

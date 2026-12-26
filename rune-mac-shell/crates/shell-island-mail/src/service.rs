//! Multi-account IMAP mail & OTP service implementing [`IslandServiceProvider`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use shell_island_core::{
    CalendarEvent, IslandAction, IslandAlertBanner, IslandAlertKind, IslandModuleId,
    IslandServiceProvider, IslandServiceStatus, MailAccountConfig, MailAccountSummary, MailAction,
    MailDetail, MailFilterMode, MailSnapshot, MailSummary,
};

pub use crate::accounts_store::{DEFAULT_ACCOUNTS_FILE_NAME, default_accounts_storage_path};
use crate::accounts_store::{
    build_account_summaries, load_accounts_from_file, normalize_account_config,
    save_accounts_to_file,
};

use crate::imap_client::{ProxyConfig, detect_unsupported_outlook_account};
use crate::otp::{OtpAutoHidePolicy, OtpPrivacyManager, apply_detail_otp_privacy};
use crate::parser::IcsInvite;
use crate::sync::{
    insert_parsed_message, push_or_replace_invite, sync_accounts_once, sync_remote_seen,
    sync_remote_trash, sync_single_account_by_id,
};
use crate::vault::{SecretVault, VaultError, WindowsCredentialVault};

/// Maximum number of parsed messages retained in memory across all configured accounts.
pub const MAX_CACHED_MESSAGES: usize = 60;

const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_secs(60);

type OnChangeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone)]
pub(crate) struct CachedMessage {
    pub(crate) summary: MailSummary,
    pub(crate) detail: MailDetail,
    pub(crate) invites: Vec<IcsInvite>,
}

#[derive(Debug, Clone)]
pub(crate) struct AccountRuntimeStatus {
    pub(crate) status_text: String,
    pub(crate) healthy: bool,
    pub(crate) oauth_blocked: bool,
}

#[derive(Debug)]
pub(crate) struct MailServiceState {
    pub(crate) accounts: Vec<MailAccountConfig>,
    pub(crate) initialized_accounts: HashSet<String>,
    pub(crate) account_statuses: HashMap<String, AccountRuntimeStatus>,
    pub(crate) proxy: Option<ProxyConfig>,
    pub(crate) filter: MailFilterMode,
    pub(crate) sync_actions_to_server: bool,
    pub(crate) otp_enabled: bool,
    pub(crate) otp_only_notify: bool,
    pub(crate) otp_manager: OtpPrivacyManager,
    pub(crate) messages: Vec<CachedMessage>,
    pub(crate) selected_mail_id: Option<String>,
    pub(crate) alerts: Vec<IslandAlertBanner>,
    pub(crate) extracted_invites: Vec<CalendarEvent>,
    pub(crate) connected_accounts: u32,
    pub(crate) last_sync_status: String,
    pub(crate) healthy: bool,
    pub(crate) pending_copy_otp: Option<String>,
    pub(crate) pending_open_url: Option<String>,
    pub(crate) pending_full_reader: Option<String>,
}

impl Default for MailServiceState {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            initialized_accounts: HashSet::new(),
            account_statuses: HashMap::new(),
            proxy: None,
            filter: MailFilterMode::All,
            sync_actions_to_server: false,
            otp_enabled: true,
            otp_only_notify: false,
            otp_manager: OtpPrivacyManager::new(OtpAutoHidePolicy::Secs60),
            messages: Vec::new(),
            selected_mail_id: None,
            alerts: Vec::new(),
            extracted_invites: Vec::new(),
            connected_accounts: 0,
            last_sync_status: "未配置邮箱账号".to_owned(),
            healthy: true,
            pending_copy_otp: None,
            pending_open_url: None,
            pending_full_reader: None,
        }
    }
}

/// Decoupled multi-account IMAP mail & OTP service provider for NanoIsland.
pub struct MailService {
    state: Arc<Mutex<MailServiceState>>,
    vault: Arc<dyn SecretVault>,
    storage_path: Option<PathBuf>,
    on_change: Arc<Mutex<Option<OnChangeCallback>>>,
    running: Arc<AtomicBool>,
    refresh_requested: Arc<AtomicBool>,
    wake_mu: Arc<Mutex<()>>,
    wake_cv: Arc<Condvar>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Default for MailService {
    fn default() -> Self {
        Self::new()
    }
}

impl MailService {
    /// Creates an in-memory [`MailService`] backed by [`WindowsCredentialVault`] (ideal for tests).
    pub fn new() -> Self {
        Self::with_vault(Arc::new(WindowsCredentialVault))
    }

    /// Creates a persistent [`MailService`] backed by [`WindowsCredentialVault`] and storing
    /// non-secret account metadata under `%APPDATA%\rune-mac-shell\island_mail_accounts.json`.
    pub fn new_default() -> Self {
        Self::new_with_storage(default_accounts_storage_path())
    }

    /// Creates a persistent [`MailService`] storing non-secret account metadata at `path`.
    /// Loads existing accounts on construction if `path` exists; secrets remain in Windows Vault.
    pub fn new_with_storage(path: PathBuf) -> Self {
        Self::with_vault_and_storage(Arc::new(WindowsCredentialVault), Some(path))
    }

    /// Creates an in-memory [`MailService`] with an injected [`SecretVault`] (e.g. `MemoryVault`).
    pub fn with_vault(vault: Arc<dyn SecretVault>) -> Self {
        Self::with_vault_and_storage(vault, None)
    }

    /// Creates a [`MailService`] with an injected [`SecretVault`] and optional JSON persistence
    /// path for non-secret account metadata.
    pub fn with_vault_and_storage(vault: Arc<dyn SecretVault>, storage_path: Option<PathBuf>) -> Self {
        let mut initial = MailServiceState::default();
        if let Some(ref path) = storage_path
            && let Ok(loaded) = load_accounts_from_file(path)
            && !loaded.is_empty()
        {
            initial.last_sync_status = format!("已加载 {} 个邮箱账号", loaded.len());
            initial.accounts = loaded;
        }
        Self {
            state: Arc::new(Mutex::new(initial)),
            vault,
            storage_path,
            on_change: Arc::new(Mutex::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            refresh_requested: Arc::new(AtomicBool::new(false)),
            wake_mu: Arc::new(Mutex::new(())),
            wake_cv: Arc::new(Condvar::new()),
            worker: Mutex::new(None),
        }
    }

    /// Registers a real-time host UI change notification callback invoked after sync completion,
    /// account CRUD changes, or mail/OTP state updates.
    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut slot) = self.on_change.lock() {
            *slot = Some(cb);
        }
    }

    /// Replaces the configured mail accounts list (non-secret metadata only) and persists
    /// atomically when a storage path is configured.
    pub fn set_accounts(&self, accounts: Vec<MailAccountConfig>) {
        let to_save = {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            if accounts.is_empty() {
                st.last_sync_status = "未配置邮箱账号".to_owned();
                st.connected_accounts = 0;
                st.account_statuses.clear();
                st.initialized_accounts.clear();
            } else {
                st.account_statuses
                    .retain(|id, _| accounts.iter().any(|a| &a.account_id == id));
                st.initialized_accounts
                    .retain(|id| accounts.iter().any(|a| &a.account_id == id));
            }
            st.accounts = accounts;
            self.storage_path.as_ref().map(|_| st.accounts.clone())
        };
        if let (Some(path), Some(snapshot)) = (&self.storage_path, to_save) {
            let _ = save_accounts_to_file(path, &snapshot);
        }
        self.notify_change();
    }

    /// Returns a snapshot of configured mail accounts.
    pub fn accounts(&self) -> Vec<MailAccountConfig> {
        self.state
            .lock()
            .map(|st| st.accounts.clone())
            .unwrap_or_default()
    }

    /// Returns non-secret account summaries with per-account connection status for the Component
    /// Library configuration UI.
    pub fn account_summaries(&self) -> Vec<MailAccountSummary> {
        let Ok(st) = self.state.lock() else {
            return Vec::new();
        };
        build_account_summaries(&st.accounts, &st.account_statuses)
    }

    /// Inserts or updates a mail account configuration. When `secret` is `Some(non_empty)`, it is
    /// stored exclusively in the configured [`SecretVault`] (Windows Credential Manager) and never
    /// written to JSON.
    pub fn upsert_account(
        &self,
        mut config: MailAccountConfig,
        secret: Option<&str>,
    ) -> Result<(), String> {
        normalize_account_config(&mut config)?;

        if let Some(raw_secret) = secret {
            let trimmed = raw_secret.trim();
            if !trimmed.is_empty() {
                self.vault
                    .store_secret(&config.account_id, &config.username, trimmed)
                    .map_err(|e| e.to_string())?;
            }
        }

        let to_save = {
            let mut st = self
                .state
                .lock()
                .map_err(|_| "邮箱服务状态锁异常".to_owned())?;
            let outlook_msg = detect_unsupported_outlook_account(&config);
            if let Some(existing) = st
                .accounts
                .iter_mut()
                .find(|a| a.account_id == config.account_id)
            {
                *existing = config.clone();
            } else {
                st.accounts.push(config.clone());
            }
            if let Some(reason) = outlook_msg {
                st.account_statuses.insert(
                    config.account_id.clone(),
                    AccountRuntimeStatus {
                        status_text: reason.clone(),
                        healthy: false,
                        oauth_blocked: true,
                    },
                );
                st.last_sync_status = reason;
            } else {
                st.account_statuses.remove(&config.account_id);
            }
            self.storage_path.as_ref().map(|_| st.accounts.clone())
        };

        if let (Some(path), Some(snapshot)) = (&self.storage_path, to_save) {
            save_accounts_to_file(path, &snapshot)?;
        }
        self.wake_cv.notify_all();
        self.notify_change();
        Ok(())
    }

    /// Deletes a configured mail account, removes its credential from the [`SecretVault`], clears
    /// cached messages belonging to it, persists metadata, and notifies listeners.
    pub fn delete_account(&self, account_id: &str) -> Result<(), String> {
        let id = account_id.trim();
        if id.is_empty() {
            return Err("邮箱账号标识不能为空".to_owned());
        }

        self.vault.delete_secret(id).map_err(|e| e.to_string())?;

        let to_save = {
            let mut st = self
                .state
                .lock()
                .map_err(|_| "邮箱服务状态锁异常".to_owned())?;
            st.accounts.retain(|a| a.account_id != id);
            st.initialized_accounts.remove(id);
            st.account_statuses.remove(id);
            st.messages.retain(|m| m.summary.account_id != id);
            if let Some(selected) = st.selected_mail_id.as_deref()
                && !st.messages.iter().any(|m| m.summary.mail_id == selected)
            {
                st.selected_mail_id = None;
            }
            st.otp_manager.clear_if_account(id);
            if st.accounts.is_empty() {
                st.connected_accounts = 0;
                st.healthy = true;
                st.last_sync_status = "未配置邮箱账号".to_owned();
            }
            self.storage_path.as_ref().map(|_| st.accounts.clone())
        };

        if let (Some(path), Some(snapshot)) = (&self.storage_path, to_save) {
            save_accounts_to_file(path, &snapshot)?;
        }
        self.wake_cv.notify_all();
        self.notify_change();
        Ok(())
    }

    /// Synchronizes a single configured account immediately and notifies host UI listeners.
    pub fn sync_account_now(&self, account_id: &str) {
        let id = account_id.trim();
        if id.is_empty() {
            return;
        }
        let _ = sync_single_account_by_id(&self.state, &self.vault, id);
        self.notify_change();
    }

    /// Stores an account's authorization code / app password in the configured [`SecretVault`].
    pub fn set_account_secret(
        &self,
        account_id: &str,
        username: &str,
        secret: &str,
    ) -> Result<(), VaultError> {
        self.vault.store_secret(account_id, username, secret)
    }

    /// Removes an account's authorization code from the configured [`SecretVault`].
    pub fn delete_account_secret(&self, account_id: &str) -> Result<(), VaultError> {
        self.vault.delete_secret(account_id)
    }

    /// Sets an optional manual HTTP CONNECT proxy (overriding Windows registry / env proxy).
    pub fn set_proxy(&self, proxy: Option<ProxyConfig>) {
        if let Ok(mut st) = self.state.lock() {
            st.proxy = proxy;
        }
    }

    /// Configures whether read/trash actions also synchronize back to the remote IMAP server.
    pub fn set_sync_actions_to_server(&self, enabled: bool) {
        let changed = self
            .state
            .lock()
            .map(|mut st| {
                let diff = st.sync_actions_to_server != enabled;
                st.sync_actions_to_server = enabled;
                diff
            })
            .unwrap_or(false);
        if changed {
            self.notify_change();
        }
    }

    /// Enables or disables quick OTP extraction, active OTP highlight card, and OTP alert banners.
    pub fn set_otp_enabled(&self, enabled: bool) {
        let changed = self
            .state
            .lock()
            .map(|mut st| {
                let diff = st.otp_enabled != enabled;
                st.otp_enabled = enabled;
                if !enabled {
                    st.otp_manager.clear();
                    st.alerts
                        .retain(|a| a.kind != IslandAlertKind::OtpVerification);
                }
                diff
            })
            .unwrap_or(false);
        if changed {
            self.notify_change();
        }
    }

    /// Configures whether only verification-code emails emit alert banners.
    pub fn set_otp_only_notify(&self, enabled: bool) {
        let changed = self
            .state
            .lock()
            .map(|mut st| {
                let diff = st.otp_only_notify != enabled;
                st.otp_only_notify = enabled;
                diff
            })
            .unwrap_or(false);
        if changed {
            self.notify_change();
        }
    }

    /// Configures the OTP auto-hide countdown duration (`30 / 60 / 300` seconds).
    pub fn set_otp_auto_hide_policy(&self, policy: OtpAutoHidePolicy) {
        let changed = self
            .state
            .lock()
            .map(|mut st| {
                let diff = st.otp_manager.policy() != policy;
                st.otp_manager.set_policy(policy);
                diff
            })
            .unwrap_or(false);
        if changed {
            self.notify_change();
        }
    }

    /// Advances the active OTP auto-hide countdown by `elapsed_secs`.
    pub fn tick_otp_countdown(&self, elapsed_secs: u32) -> bool {
        let changed = self
            .state
            .lock()
            .map(|mut st| st.otp_manager.tick(elapsed_secs))
            .unwrap_or(false);
        if changed {
            self.notify_change();
        }
        changed
    }

    /// Parses and ingests a raw RFC822 message into the bounded in-memory cache, updating active
    /// OTP state, high-priority alerts, and extracted `.ics` calendar invitations.
    pub fn ingest_raw_message(
        &self,
        account_id: &str,
        account_label: &str,
        uid: u32,
        unread: bool,
        raw_rfc822: &[u8],
    ) -> Option<MailSummary> {
        let inserted = {
            let mut st = self.state.lock().ok()?;
            insert_parsed_message(&mut st, account_id, account_label, uid, unread, raw_rfc822)
        };
        if inserted.is_some() {
            self.wake_cv.notify_all();
            self.notify_change();
        }
        inserted
    }

    /// Synchronizes all enabled accounts once over IMAPS (`INBOX` only, recent 20 messages).
    pub fn sync_all_now(&self) -> String {
        let status = sync_accounts_once(&self.state, &self.vault);
        self.notify_change();
        status
    }

    /// Returns a read-only UI snapshot reflecting current filter, unread counts, OTP card, and
    /// selected message detail.
    pub fn snapshot(&self) -> MailSnapshot {
        let Ok(st) = self.state.lock() else {
            return MailSnapshot::default();
        };
        let unread_count = st
            .messages
            .iter()
            .filter(|m| !m.summary.in_trash && m.summary.unread)
            .count() as u32;

        let messages = st
            .messages
            .iter()
            .filter(|m| match st.filter {
                MailFilterMode::All => !m.summary.in_trash,
                MailFilterMode::Unread => !m.summary.in_trash && m.summary.unread,
                MailFilterMode::Trash => m.summary.in_trash,
            })
            .map(|m| m.summary.clone())
            .collect();

        let active_otp = if st.otp_enabled {
            st.otp_manager.active_card()
        } else {
            None
        };

        let selected_detail = st.selected_mail_id.as_ref().and_then(|id| {
            st.messages
                .iter()
                .find(|m| &m.summary.mail_id == id)
                .map(|m| apply_detail_otp_privacy(m.detail.clone(), st.otp_enabled, active_otp.as_ref()))
        });

        MailSnapshot {
            connected_accounts: st.connected_accounts,
            unread_count,
            filter: st.filter,
            active_otp,
            messages,
            selected_detail,
            sync_actions_to_server: st.sync_actions_to_server,
            otp_only_notify: st.otp_only_notify,
            otp_enabled: st.otp_enabled,
            last_sync_status: st.last_sync_status.clone(),
        }
    }

    /// Drains queued alert banners ordered from highest priority (`OtpVerification`) downward.
    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let Ok(mut st) = self.state.lock() else {
            return Vec::new();
        };
        let mut drained = std::mem::take(&mut st.alerts);
        drained.sort_by_key(|b| std::cmp::Reverse(b.kind.priority()));
        drained
    }

    /// Drains newly extracted or updated `.ics` calendar invitations for `shell-island-daily`.
    pub fn take_extracted_invites(&self) -> Vec<CalendarEvent> {
        let Ok(mut st) = self.state.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut st.extracted_invites)
    }

    /// Takes the most recent OTP copy request emitted by [`MailAction::CopyOtp`].
    pub fn take_pending_copy_otp(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|mut st| st.pending_copy_otp.take())
    }

    /// Takes the most recent external link open request emitted by [`MailAction::OpenLink`].
    pub fn take_pending_open_url(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|mut st| st.pending_open_url.take())
    }

    /// Takes the most recent full reader window request emitted by [`MailAction::OpenFullReaderWindow`].
    pub fn take_pending_full_reader(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|mut st| st.pending_full_reader.take())
    }

    fn notify_change(&self) {
        fire_on_change(&self.on_change);
    }

    fn handle_mail_action(&self, action: &MailAction) {
        match action {
            MailAction::RefreshAll => {
                if self.running.load(Ordering::SeqCst) {
                    self.refresh_requested.store(true, Ordering::SeqCst);
                    self.wake_cv.notify_all();
                } else {
                    let _ = self.sync_all_now();
                }
            }
            MailAction::SetFilter(mode) => {
                if let Ok(mut st) = self.state.lock() {
                    st.filter = *mode;
                }
                self.notify_change();
            }
            MailAction::CopyOtp(code) => {
                if let Ok(mut st) = self.state.lock() {
                    st.pending_copy_otp = Some(code.clone());
                    st.alerts
                        .retain(|a| a.kind != IslandAlertKind::OtpVerification);
                }
                self.notify_change();
            }
            MailAction::RevealOtp(mail_id) => {
                let changed = self
                    .state
                    .lock()
                    .map(|mut st| {
                        if !st.otp_enabled {
                            return false;
                        }
                        if st.otp_manager.reveal(mail_id) {
                            return true;
                        }
                        if let Some(msg) = st
                            .messages
                            .iter()
                            .find(|m| m.summary.mail_id == *mail_id)
                            && let Some(code) = msg.summary.otp_code.clone()
                        {
                            let card = shell_island_core::OtpCard {
                                mail_id: msg.summary.mail_id.clone(),
                                account_id: msg.summary.account_id.clone(),
                                code,
                                sender: msg.summary.sender.clone(),
                                subject: msg.summary.subject.clone(),
                                received_unix_secs: msg.summary.received_unix_secs,
                                auto_hide_remaining_secs: 15,
                                masked: false,
                            };
                            st.otp_manager.reveal_temporary(card, 15);
                            return true;
                        }
                        false
                    })
                    .unwrap_or(false);
                if changed {
                    self.wake_cv.notify_all();
                    self.notify_change();
                }
            }
            MailAction::OpenMessage(mail_id) => self.open_message(mail_id),
            MailAction::CloseDetail => {
                if let Ok(mut st) = self.state.lock() {
                    st.selected_mail_id = None;
                }
                self.notify_change();
            }
            MailAction::OpenFullReaderWindow(mail_id) => {
                if let Ok(mut st) = self.state.lock() {
                    st.selected_mail_id = Some(mail_id.clone());
                    st.pending_full_reader = Some(mail_id.clone());
                }
                self.notify_change();
            }
            MailAction::ToggleRead(mail_id) => self.toggle_read(mail_id),
            MailAction::MarkAllRead => self.mark_all_read(),
            MailAction::MoveToTrash(mail_id) => self.set_trash_state(mail_id, true),
            MailAction::RestoreFromTrash(mail_id) => self.set_trash_state(mail_id, false),
            MailAction::IgnoreInvite(mail_id) => self.set_invite_ignored(mail_id, true),
            MailAction::RestoreInvite(mail_id) => self.set_invite_ignored(mail_id, false),
            MailAction::OpenLink(url) => {
                if url
                    .get(..8)
                    .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
                    && let Ok(mut st) = self.state.lock()
                {
                    st.pending_open_url = Some(url.clone());
                }
            }
        }
    }

    fn open_message(&self, mail_id: &str) {
        let sync_target = {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            st.selected_mail_id = Some(mail_id.to_owned());
            let sync_enabled = st.sync_actions_to_server;
            let mut remote = None;
            if let Some(entry) = st.messages.iter_mut().find(|m| m.summary.mail_id == mail_id)
                && entry.summary.unread
            {
                entry.summary.unread = false;
                if sync_enabled {
                    remote = Some((entry.summary.account_id.clone(), entry.summary.uid));
                }
            }
            remote
        };
        if let Some((account_id, uid)) = sync_target {
            sync_remote_seen(&self.state, &self.vault, &account_id, &[uid], true);
        }
        self.notify_change();
    }

    fn toggle_read(&self, mail_id: &str) {
        let sync_target = {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            let sync_enabled = st.sync_actions_to_server;
            let mut remote = None;
            if let Some(entry) = st.messages.iter_mut().find(|m| m.summary.mail_id == mail_id) {
                entry.summary.unread = !entry.summary.unread;
                if sync_enabled {
                    remote = Some((
                        entry.summary.account_id.clone(),
                        entry.summary.uid,
                        !entry.summary.unread,
                    ));
                }
            }
            remote
        };
        if let Some((account_id, uid, seen)) = sync_target {
            sync_remote_seen(&self.state, &self.vault, &account_id, &[uid], seen);
        }
        self.notify_change();
    }

    fn mark_all_read(&self) {
        let sync_batches: Vec<(String, Vec<u32>)> = {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            let sync_enabled = st.sync_actions_to_server;
            let mut per_account: Vec<(String, Vec<u32>)> = Vec::new();
            for entry in &mut st.messages {
                if !entry.summary.in_trash && entry.summary.unread {
                    entry.summary.unread = false;
                    if sync_enabled {
                        if let Some((_, uids)) = per_account
                            .iter_mut()
                            .find(|(acc, _)| acc == &entry.summary.account_id)
                        {
                            uids.push(entry.summary.uid);
                        } else {
                            per_account
                                .push((entry.summary.account_id.clone(), vec![entry.summary.uid]));
                        }
                    }
                }
            }
            per_account
        };
        for (account_id, uids) in sync_batches {
            sync_remote_seen(&self.state, &self.vault, &account_id, &uids, true);
        }
        self.notify_change();
    }

    fn set_trash_state(&self, mail_id: &str, to_trash: bool) {
        let sync_target = {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            let sync_enabled = st.sync_actions_to_server;
            let mut remote = None;
            let mut found = false;
            if let Some(entry) = st.messages.iter_mut().find(|m| m.summary.mail_id == mail_id) {
                entry.summary.in_trash = to_trash;
                found = true;
                if sync_enabled {
                    remote = Some((entry.summary.account_id.clone(), entry.summary.uid));
                }
            }
            if found && to_trash {
                if st.selected_mail_id.as_deref() == Some(mail_id) {
                    st.selected_mail_id = None;
                }
                st.otp_manager.clear_if_mail(mail_id);
            }
            remote
        };
        if let Some((account_id, uid)) = sync_target {
            sync_remote_trash(&self.state, &self.vault, &account_id, uid, to_trash);
        }
        self.notify_change();
    }

    fn set_invite_ignored(&self, mail_id: &str, ignored: bool) {
        {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            let updated: Vec<CalendarEvent> = match st
                .messages
                .iter_mut()
                .find(|m| m.summary.mail_id == mail_id)
            {
                Some(entry) => {
                    entry.summary.invite_ignored = ignored;
                    let label = entry.summary.account_label.clone();
                    entry
                        .invites
                        .iter()
                        .map(|inv| inv.to_calendar_event(mail_id, &label, ignored))
                        .collect()
                }
                None => Vec::new(),
            };
            for ev in updated {
                push_or_replace_invite(&mut st.extracted_invites, ev);
            }
        }
        self.notify_change();
    }
}

fn fire_on_change(slot: &Arc<Mutex<Option<OnChangeCallback>>>) {
    let cb = slot.lock().ok().and_then(|guard| guard.clone());
    if let Some(cb) = cb {
        cb();
    }
}

impl Drop for MailService {
    fn drop(&mut self) {
        self.stop();
    }
}

impl IslandServiceProvider for MailService {
    fn module_id(&self) -> IslandModuleId {
        IslandModuleId::Mail
    }

    fn start(&self) {
        if self
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let state = Arc::clone(&self.state);
        let vault = Arc::clone(&self.vault);
        let on_change = Arc::clone(&self.on_change);
        let running = Arc::clone(&self.running);
        let refresh = Arc::clone(&self.refresh_requested);
        let wake_mu = Arc::clone(&self.wake_mu);
        let wake_cv = Arc::clone(&self.wake_cv);

        let spawned = thread::Builder::new()
            .name("island-mail-sync".to_owned())
            .spawn(move || {
                let mut last_sync: Option<Instant> = None;
                let mut last_otp_tick = Instant::now();

                while running.load(Ordering::SeqCst) {
                    let (has_active_otp, has_pollable, has_enabled) = state
                        .lock()
                        .map(|st| {
                            let otp = st
                                .otp_manager
                                .active_card()
                                .is_some_and(|c| !c.masked && c.auto_hide_remaining_secs > 0);
                            let enabled = st.accounts.iter().any(|a| a.enabled);
                            let pollable = st.accounts.iter().any(|acc| {
                                acc.enabled
                                    && !st
                                        .account_statuses
                                        .get(&acc.account_id)
                                        .is_some_and(|rt| rt.oauth_blocked)
                            });
                            (otp, pollable, enabled)
                        })
                        .unwrap_or((false, false, false));

                    if has_active_otp {
                        let elapsed = last_otp_tick.elapsed();
                        if elapsed >= Duration::from_secs(1) {
                            let secs = elapsed.as_secs().min(u32::MAX as u64) as u32;
                            last_otp_tick = Instant::now();
                            let otp_changed = state
                                .lock()
                                .map(|mut st| st.otp_manager.tick(secs))
                                .unwrap_or(false);
                            if otp_changed {
                                fire_on_change(&on_change);
                            }
                        }
                    } else {
                        last_otp_tick = Instant::now();
                    }

                    let manual = refresh.swap(false, Ordering::SeqCst);
                    let periodic_due = has_pollable
                        && last_sync
                            .is_none_or(|prev| prev.elapsed() >= BACKGROUND_POLL_INTERVAL);
                    let manual_has_enabled = manual && has_enabled;

                    if manual_has_enabled || periodic_due {
                        let _ = sync_accounts_once(&state, &vault);
                        last_sync = Some(Instant::now());
                        fire_on_change(&on_change);
                    }

                    if !running.load(Ordering::SeqCst) {
                        break;
                    }

                    // Re-evaluate post-sync wait budget: park indefinitely (0 wakeups/sec) when
                    // no accounts are pollable and no OTP countdown is active.
                    let wait_dur = {
                        let (otp_now, pollable_now) = state
                            .lock()
                            .map(|st| {
                                let otp = st
                                    .otp_manager
                                    .active_card()
                                    .is_some_and(|c| !c.masked && c.auto_hide_remaining_secs > 0);
                                let pollable = st.accounts.iter().any(|acc| {
                                    acc.enabled
                                        && !st
                                            .account_statuses
                                            .get(&acc.account_id)
                                            .is_some_and(|rt| rt.oauth_blocked)
                                });
                                (otp, pollable)
                            })
                            .unwrap_or((false, false));

                        let otp_wait = otp_now.then(|| {
                            Duration::from_secs(1).saturating_sub(last_otp_tick.elapsed())
                        });
                        let sync_wait = pollable_now.then(|| {
                            last_sync.map_or(Duration::ZERO, |prev| {
                                BACKGROUND_POLL_INTERVAL.saturating_sub(prev.elapsed())
                            })
                        });
                        match (otp_wait, sync_wait) {
                            (Some(a), Some(b)) => Some(a.min(b).max(Duration::from_millis(20))),
                            (Some(a), None) => Some(a.max(Duration::from_millis(20))),
                            (None, Some(b)) => Some(b.max(Duration::from_millis(20))),
                            (None, None) => None,
                        }
                    };

                    let guard = wake_mu.lock().unwrap_or_else(|e| e.into_inner());
                    if !running.load(Ordering::SeqCst) || refresh.load(Ordering::SeqCst) {
                        continue;
                    }
                    match wait_dur {
                        Some(dur) => {
                            drop(wake_cv.wait_timeout(guard, dur));
                        }
                        None => {
                            drop(wake_cv.wait(guard));
                        }
                    }
                }
            });

        if let Ok(join_handle) = spawned
            && let Ok(mut slot) = self.worker.lock()
        {
            *slot = Some(join_handle);
        }
    }

    fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.wake_cv.notify_all();
        if let Ok(mut slot) = self.worker.lock()
            && let Some(handle) = slot.take()
        {
            let _ = handle.join();
        }
    }

    fn status(&self) -> IslandServiceStatus {
        let running = self.running.load(Ordering::SeqCst);
        let Ok(st) = self.state.lock() else {
            return IslandServiceStatus {
                running,
                healthy: false,
                message: "邮箱服务状态锁异常".to_owned(),
            };
        };
        IslandServiceStatus {
            running,
            healthy: st.healthy,
            message: st.last_sync_status.clone(),
        }
    }

    fn handle_action(&self, action: &IslandAction) -> bool {
        match action {
            IslandAction::Mail(mail_action) => {
                self.handle_mail_action(mail_action);
                true
            }
            IslandAction::TriggerAlertAction { payload, .. } => {
                if let Some(mail_id) = payload.strip_prefix("open_mail:") {
                    let mail_id = mail_id.trim();
                    if !mail_id.is_empty() {
                        self.open_message(mail_id);
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}

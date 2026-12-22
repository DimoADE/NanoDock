//! Multi-account IMAP mail & OTP service implementing [`IslandServiceProvider`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use shell_island_core::{
    CalendarEvent, IslandAction, IslandAlertBanner, IslandModuleId, IslandServiceProvider,
    IslandServiceStatus, MailAccountConfig, MailAction, MailDetail, MailFilterMode, MailSnapshot,
    MailSummary,
};

pub use crate::accounts_store::{DEFAULT_ACCOUNTS_FILE_NAME, default_accounts_storage_path};
use crate::accounts_store::{load_accounts_from_file, save_accounts_to_file};

use crate::imap_client::ProxyConfig;
use crate::otp::{OtpAutoHidePolicy, OtpPrivacyManager};
use crate::parser::IcsInvite;
use crate::sync::{
    insert_parsed_message, push_or_replace_invite, sync_accounts_once, sync_remote_seen,
    sync_remote_trash,
};
use crate::vault::{SecretVault, VaultError, WindowsCredentialVault};

/// Maximum number of parsed messages retained in memory across all configured accounts.
pub const MAX_CACHED_MESSAGES: usize = 60;

const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_secs(60);
const WORKER_SLEEP_SLICE: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub(crate) struct CachedMessage {
    pub(crate) summary: MailSummary,
    pub(crate) detail: MailDetail,
    pub(crate) invites: Vec<IcsInvite>,
}

#[derive(Debug)]
pub(crate) struct MailServiceState {
    pub(crate) accounts: Vec<MailAccountConfig>,
    pub(crate) proxy: Option<ProxyConfig>,
    pub(crate) filter: MailFilterMode,
    pub(crate) sync_actions_to_server: bool,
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
            proxy: None,
            filter: MailFilterMode::All,
            sync_actions_to_server: false,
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
    running: Arc<AtomicBool>,
    refresh_requested: Arc<AtomicBool>,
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
            running: Arc::new(AtomicBool::new(false)),
            refresh_requested: Arc::new(AtomicBool::new(false)),
            worker: Mutex::new(None),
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
            }
            st.accounts = accounts;
            self.storage_path.as_ref().map(|_| st.accounts.clone())
        };
        if let (Some(path), Some(snapshot)) = (&self.storage_path, to_save) {
            let _ = save_accounts_to_file(path, &snapshot);
        }
    }

    /// Returns a snapshot of configured mail accounts.
    pub fn accounts(&self) -> Vec<MailAccountConfig> {
        self.state
            .lock()
            .map(|st| st.accounts.clone())
            .unwrap_or_default()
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

    /// Sets an optional manual HTTP CONNECT proxy (used for on-demand Gmail tunneling).
    pub fn set_proxy(&self, proxy: Option<ProxyConfig>) {
        if let Ok(mut st) = self.state.lock() {
            st.proxy = proxy;
        }
    }

    /// Configures whether read/trash actions also synchronize back to the remote IMAP server.
    pub fn set_sync_actions_to_server(&self, enabled: bool) {
        if let Ok(mut st) = self.state.lock() {
            st.sync_actions_to_server = enabled;
        }
    }

    /// Configures whether only verification-code emails emit alert banners.
    pub fn set_otp_only_notify(&self, enabled: bool) {
        if let Ok(mut st) = self.state.lock() {
            st.otp_only_notify = enabled;
        }
    }

    /// Configures the OTP auto-hide countdown duration (`30 / 60 / 300` seconds).
    pub fn set_otp_auto_hide_policy(&self, policy: OtpAutoHidePolicy) {
        if let Ok(mut st) = self.state.lock() {
            st.otp_manager.set_policy(policy);
        }
    }

    /// Advances the active OTP auto-hide countdown by `elapsed_secs`.
    pub fn tick_otp_countdown(&self, elapsed_secs: u32) -> bool {
        self.state
            .lock()
            .map(|mut st| st.otp_manager.tick(elapsed_secs))
            .unwrap_or(false)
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
        let mut st = self.state.lock().ok()?;
        insert_parsed_message(&mut st, account_id, account_label, uid, unread, raw_rfc822)
    }

    /// Synchronizes all enabled accounts once over IMAPS (`INBOX` only, recent 20 messages).
    pub fn sync_all_now(&self) -> String {
        sync_accounts_once(&self.state, &self.vault)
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

        let selected_detail = st.selected_mail_id.as_ref().and_then(|id| {
            st.messages
                .iter()
                .find(|m| &m.summary.mail_id == id)
                .map(|m| m.detail.clone())
        });

        MailSnapshot {
            connected_accounts: st.connected_accounts,
            unread_count,
            filter: st.filter,
            active_otp: st.otp_manager.active_card(),
            messages,
            selected_detail,
            sync_actions_to_server: st.sync_actions_to_server,
            otp_only_notify: st.otp_only_notify,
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

    fn handle_mail_action(&self, action: &MailAction) {
        match action {
            MailAction::RefreshAll => {
                if self.running.load(Ordering::SeqCst) {
                    self.refresh_requested.store(true, Ordering::SeqCst);
                } else {
                    let _ = self.sync_all_now();
                }
            }
            MailAction::SetFilter(mode) => {
                if let Ok(mut st) = self.state.lock() {
                    st.filter = *mode;
                }
            }
            MailAction::CopyOtp(code) => {
                if let Ok(mut st) = self.state.lock() {
                    st.pending_copy_otp = Some(code.clone());
                }
            }
            MailAction::RevealOtp(mail_id) => {
                if let Ok(mut st) = self.state.lock() {
                    st.otp_manager.reveal(mail_id);
                }
            }
            MailAction::OpenMessage(mail_id) => self.open_message(mail_id),
            MailAction::CloseDetail => {
                if let Ok(mut st) = self.state.lock() {
                    st.selected_mail_id = None;
                }
            }
            MailAction::OpenFullReaderWindow(mail_id) => {
                if let Ok(mut st) = self.state.lock() {
                    st.selected_mail_id = Some(mail_id.clone());
                    st.pending_full_reader = Some(mail_id.clone());
                }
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
    }

    fn set_invite_ignored(&self, mail_id: &str, ignored: bool) {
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
        let running = Arc::clone(&self.running);
        let refresh = Arc::clone(&self.refresh_requested);

        let spawned = thread::Builder::new()
            .name("island-mail-sync".to_owned())
            .spawn(move || {
                let mut last_sync = Instant::now()
                    .checked_sub(BACKGROUND_POLL_INTERVAL)
                    .unwrap_or_else(Instant::now);
                let mut last_otp_tick = Instant::now();

                while running.load(Ordering::SeqCst) {
                    if last_otp_tick.elapsed() >= Duration::from_secs(1) {
                        let secs = last_otp_tick.elapsed().as_secs().min(u32::MAX as u64) as u32;
                        last_otp_tick = Instant::now();
                        if let Ok(mut st) = state.lock() {
                            st.otp_manager.tick(secs);
                        }
                    }

                    let manual = refresh.swap(false, Ordering::SeqCst);
                    let has_enabled = state
                        .lock()
                        .map(|st| st.accounts.iter().any(|a| a.enabled))
                        .unwrap_or(false);
                    if has_enabled && (manual || last_sync.elapsed() >= BACKGROUND_POLL_INTERVAL) {
                        let _ = sync_accounts_once(&state, &vault);
                        last_sync = Instant::now();
                    }
                    thread::sleep(WORKER_SLEEP_SLICE);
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

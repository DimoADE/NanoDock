//! Unified `DailyService` implementing [`IslandServiceProvider`]: coordinates Calendar
//! (local + read-only remote CalDAV/ICS/EAS + external mail `.ics` invites), Repeating Todos,
//! Health Rhythm Engine, background 5-minute auto-sync, JSON persistence, alert queue,
//! change notifications, and live [`DailyHealthSnapshot`].

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use shell_island_core::{
    CalendarAccountSummary, CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot,
    HealthKind, HealthReminderConfig, IslandAction, IslandAlertBanner, IslandAlertKind,
    IslandModuleId, IslandServiceProvider, IslandServiceStatus,
};
use time::{OffsetDateTime, UtcOffset};

use crate::caldav::{
    CalendarAccountConfig, CalendarAuthKind, CalendarSyncClient, normalize_calendar_url,
    provider_guide,
};
use crate::daily_store::{
    AccountSyncStatus, DailyInner, PersistedDailyState, unix_to_local_ymd, write_atomic,
};
use crate::ics::{IcsParseOptions, merge_and_dedup_events, parse_ics_events};
use crate::lunar::days_in_gregorian_month;
use crate::vault::{CalendarSecretVault, MemoryCalendarVault, WindowsCalendarVault};

const SYNC_WINDOW_PAST_SECS: i64 = 31 * 86_400;
const SYNC_WINDOW_FUTURE_SECS: i64 = 93 * 86_400;
const AUTO_SYNC_INTERVAL: Duration = Duration::from_secs(300);

type OnChangeCallback = Arc<dyn Fn() + Send + Sync>;

struct DailyShared {
    inner: Mutex<DailyInner>,
    vault: Arc<dyn CalendarSecretVault>,
    storage_path: Option<PathBuf>,
    sync_client: CalendarSyncClient,
    running: AtomicBool,
    wake_cond: Condvar,
    on_change: RwLock<Option<OnChangeCallback>>,
    auto_sync_interval: Duration,
}

impl DailyShared {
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

    fn save_to_disk(&self) -> Result<(), String> {
        let Some(path) = &self.storage_path else {
            return Ok(());
        };
        // Clone state under the short mutex lock, then scrub + pretty-serialize unlocked.
        let mut sanitized = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "DailyService 状态锁异常".to_owned())?;
            guard.persisted.clone()
        };
        sanitized.accounts = sanitized
            .accounts
            .iter()
            .map(CalendarAccountConfig::scrubbed)
            .collect();
        let payload = serde_json::to_string_pretty(&sanitized)
            .map_err(|e| format!("序列化本地日程数据失败: {e}"))?;
        write_atomic(path, payload.as_bytes())
    }

    fn load_from_disk(&self) -> Result<(), String> {
        let Some(path) = &self.storage_path else {
            return Ok(());
        };
        if !path.exists() {
            return Ok(());
        }
        let raw = fs::read_to_string(path).map_err(|e| format!("读取本地日程数据失败: {e}"))?;
        let parsed: PersistedDailyState =
            serde_json::from_str(&raw).map_err(|e| format!("解析本地日程数据失败: {e}"))?;
        for acc in &parsed.accounts {
            if let Some(secret) = extract_inline_secret(&acc.auth) {
                let _ = self.vault.store_secret(&acc.id, acc.username(), secret);
            }
        }
        if let Ok(mut guard) = self.inner.lock() {
            guard.persisted = parsed;
            guard.invalidate_merged_events();
        }
        Ok(())
    }

    fn hydrate_account(&self, account: &CalendarAccountConfig) -> CalendarAccountConfig {
        let mut hydrated = account.clone();
        match &mut hydrated.auth {
            CalendarAuthKind::Basic { password, .. } if password.is_empty() => {
                if let Ok(Some(saved)) = self.vault.read_secret(&account.id) {
                    *password = saved;
                }
            }
            CalendarAuthKind::Bearer { token } if token.is_empty() => {
                if let Ok(Some(saved)) = self.vault.read_secret(&account.id) {
                    *token = saved;
                }
            }
            _ => {}
        }
        hydrated
    }

    fn run_sync_once(&self) {
        let (accounts, now, tz) = {
            let Ok(guard) = self.inner.lock() else {
                return;
            };
            (
                guard.persisted.accounts.clone(),
                guard.last_tick_unix_secs.max(current_unix_secs()),
                guard.tz_offset_secs,
            )
        };

        let hydrated: Vec<CalendarAccountConfig> = accounts
            .iter()
            .map(|acc| self.hydrate_account(acc))
            .collect();
        let (events, status, outcomes) = self.sync_client.sync_all_with_outcomes(
            &hydrated,
            now - SYNC_WINDOW_PAST_SECS,
            now + SYNC_WINDOW_FUTURE_SECS,
            tz,
        );

        let mut remote_changed = false;
        if let Ok(mut guard) = self.inner.lock() {
            let has_enabled = guard.persisted.accounts.iter().any(|a| a.enabled);
            if has_enabled {
                if guard.persisted.remote_events != events {
                    guard.persisted.remote_events = events;
                    guard.invalidate_merged_events();
                    remote_changed = true;
                }
            } else if !guard.persisted.accounts.is_empty() && !guard.persisted.remote_events.is_empty() {
                guard.persisted.remote_events.clear();
                guard.invalidate_merged_events();
                remote_changed = true;
            }
            for outcome in outcomes {
                guard.account_statuses.insert(
                    outcome.account_id,
                    AccountSyncStatus {
                        status_text: outcome.status_message,
                        healthy: outcome.ok,
                    },
                );
            }
            guard.sync_status = status.clone();
            guard.status_message = status;
        }
        if remote_changed {
            let _ = self.save_to_disk();
        }
        self.notify_on_change();
    }

    fn request_async_sync(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending_sync = true;
            if guard.persisted.accounts.iter().any(|a| a.enabled) {
                guard.sync_status = "正在同步远端日历…".to_owned();
            }
        }
        self.wake_cond.notify_one();
    }
}

/// Decoupled Daily service managing Calendar, Repeating Todos, and Health Rhythm.
pub struct DailyService {
    shared: Arc<DailyShared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Default for DailyService {
    fn default() -> Self {
        Self::new_in_memory()
    }
}

impl Drop for DailyService {
    fn drop(&mut self) {
        self.stop_worker_thread();
    }
}

impl DailyService {
    /// Creates an in-memory service with zero filesystem/OS-vault side effects (ideal for tests).
    pub fn new_in_memory() -> Self {
        Self::with_vault_and_interval(Arc::new(MemoryCalendarVault::new()), None, AUTO_SYNC_INTERVAL)
    }

    /// Creates a persistent service backed by a local JSON file at `storage_path` and Windows Credential Manager.
    pub fn new_with_storage(storage_path: PathBuf) -> Self {
        Self::with_vault_and_interval(
            Arc::new(WindowsCalendarVault),
            Some(storage_path),
            AUTO_SYNC_INTERVAL,
        )
    }

    /// Creates a service with an injected [`CalendarSecretVault`] and optional JSON storage path.
    pub fn with_vault(vault: Arc<dyn CalendarSecretVault>, storage_path: Option<PathBuf>) -> Self {
        Self::with_vault_and_interval(vault, storage_path, AUTO_SYNC_INTERVAL)
    }

    fn with_vault_and_interval(
        vault: Arc<dyn CalendarSecretVault>,
        storage_path: Option<PathBuf>,
        auto_sync_interval: Duration,
    ) -> Self {
        let now = current_unix_secs();
        let tz = default_local_offset_secs();
        let shared = Arc::new(DailyShared {
            inner: Mutex::new(DailyInner::new(now, tz)),
            vault,
            storage_path,
            sync_client: CalendarSyncClient::new(),
            running: AtomicBool::new(false),
            wake_cond: Condvar::new(),
            on_change: RwLock::new(None),
            auto_sync_interval,
        });
        let svc = Self {
            shared,
            worker: Mutex::new(None),
        };
        let _ = svc.load_from_disk();
        svc
    }

    /// Overrides the timezone offset in seconds (e.g. `8 * 3600` for UTC+8) and realigns selected date.
    pub fn with_tz_offset_secs(self, tz_offset_secs: i32) -> Self {
        if let Ok(mut guard) = self.shared.inner.lock() {
            guard.tz_offset_secs = tz_offset_secs;
            let (y, m, d) = unix_to_local_ymd(guard.last_tick_unix_secs, tz_offset_secs);
            guard.selected_year = y;
            guard.selected_month = m;
            guard.selected_day = d;
        }
        self
    }

    /// Registers a change callback invoked whenever calendar sync completes or daily state mutates.
    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut slot) = self.shared.on_change.write() {
            *slot = Some(cb);
        }
    }

    /// Replaces the health reminder configuration (goals, cup size, intervals, active window).
    pub fn set_health_config(&self, cfg: HealthReminderConfig) {
        if let Ok(mut guard) = self.shared.inner.lock() {
            guard.pending_alerts.retain(|alert| {
                if alert.kind != IslandAlertKind::HealthReminder {
                    return true;
                }
                if alert.id.starts_with("health-water-") {
                    cfg.water_enabled
                } else if alert.id.starts_with("health-sedentary-") {
                    cfg.sedentary_enabled
                } else if alert.id.starts_with("health-eyecare-") {
                    cfg.eye_care_enabled
                } else {
                    cfg.water_enabled || cfg.sedentary_enabled || cfg.eye_care_enabled
                }
            });
            guard.persisted.health.set_config(cfg);
        }
        let _ = self.save_to_disk();
        self.shared.notify_on_change();
    }

    /// Alias kept for backward compatibility with existing callers.
    pub fn configure_health(&self, config: HealthReminderConfig) {
        self.set_health_config(config);
    }

    /// Configures advance meeting reminder lead time in minutes (5 / 15 / 30).
    pub fn set_remind_before_mins(&self, mins: u32) {
        if let Ok(mut guard) = self.shared.inner.lock() {
            guard.persisted.health.set_remind_before_mins(mins);
        }
        let _ = self.save_to_disk();
        self.shared.notify_on_change();
    }

    /// Replaces the configured read-only remote calendar accounts.
    pub fn set_calendar_accounts(&self, accounts: Vec<CalendarAccountConfig>) {
        let mut scrubbed_list = Vec::with_capacity(accounts.len());
        for acc in accounts {
            if let Some(secret) = extract_inline_secret(&acc.auth) {
                let _ = self.shared.vault.store_secret(&acc.id, acc.username(), secret);
            }
            scrubbed_list.push(acc.scrubbed());
        }
        if let Ok(mut guard) = self.shared.inner.lock() {
            guard.persisted.accounts = scrubbed_list;
        }
        let _ = self.save_to_disk();
        self.shared.notify_on_change();
        if self.shared.running.load(Ordering::Acquire) {
            self.shared.request_async_sync();
        }
    }

    /// Returns a clone of the configured remote calendar accounts (without plaintext secrets).
    pub fn calendar_accounts(&self) -> Vec<CalendarAccountConfig> {
        self.shared
            .inner
            .lock()
            .map(|g| g.persisted.accounts.clone())
            .unwrap_or_default()
    }

    /// Returns non-secret summaries of all configured remote calendar accounts for the Component Library.
    pub fn account_summaries(&self) -> Vec<CalendarAccountSummary> {
        let Ok(guard) = self.shared.inner.lock() else {
            return Vec::new();
        };
        guard
            .persisted
            .accounts
            .iter()
            .map(|acc| {
                let status = guard.account_statuses.get(&acc.id);
                let (status_text, healthy) = if !acc.enabled {
                    ("已停用".to_owned(), true)
                } else if let Some(st) = status {
                    (st.status_text.clone(), st.healthy)
                } else {
                    ("待同步".to_owned(), true)
                };
                CalendarAccountSummary {
                    account_id: acc.id.clone(),
                    label: if acc.label.trim().is_empty() {
                        provider_guide(acc.provider).display_name.to_owned()
                    } else {
                        acc.label.clone()
                    },
                    provider: acc.provider,
                    endpoint_url: acc.endpoint_url.clone(),
                    username: acc.username().to_owned(),
                    enabled: acc.enabled,
                    status_text,
                    healthy,
                }
            })
            .collect()
    }

    /// Creates or updates a remote calendar account, persisting its secret securely in the vault
    /// and scrubbing plaintext secrets from JSON storage.
    pub fn upsert_calendar_account(
        &self,
        mut config: CalendarAccountConfig,
        secret: Option<&str>,
    ) -> Result<(), String> {
        let id = config.id.trim().to_owned();
        if id.is_empty() {
            return Err("日历账号 ID 不能为空".to_owned());
        }
        config.id = id.clone();
        config.endpoint_url = normalize_calendar_url(&config.endpoint_url)?;

        let provided_secret = secret
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| extract_inline_secret(&config.auth));
        if let Some(sec) = provided_secret {
            self.shared.vault.store_secret(&id, config.username(), sec)?;
        }

        let scrubbed = config.scrubbed();
        if let Ok(mut guard) = self.shared.inner.lock() {
            if let Some(slot) = guard
                .persisted
                .accounts
                .iter_mut()
                .find(|existing| existing.id == id)
            {
                *slot = scrubbed;
            } else {
                guard.persisted.accounts.push(scrubbed);
            }
            guard.account_statuses.insert(
                id,
                AccountSyncStatus {
                    status_text: "待同步".to_owned(),
                    healthy: true,
                },
            );
        }
        self.save_to_disk()?;
        self.shared.notify_on_change();
        if self.shared.running.load(Ordering::Acquire) {
            self.shared.request_async_sync();
        }
        Ok(())
    }

    /// Removes a remote calendar account by `account_id` and deletes its stored credential.
    pub fn delete_calendar_account(&self, account_id: &str) -> Result<(), String> {
        let trimmed = account_id.trim();
        if trimmed.is_empty() {
            return Err("日历账号 ID 不能为空".to_owned());
        }
        let (removed, has_remaining) = {
            let mut guard = self
                .shared
                .inner
                .lock()
                .map_err(|_| "DailyService 状态锁异常".to_owned())?;
            let before = guard.persisted.accounts.len();
            guard.persisted.accounts.retain(|a| a.id != trimmed);
            guard.account_statuses.remove(trimmed);
            let removed = guard.persisted.accounts.len() != before;
            let remaining = guard.persisted.accounts.iter().any(|a| a.enabled);
            if removed && !remaining {
                guard.persisted.remote_events.clear();
                guard.invalidate_merged_events();
                guard.sync_status = "仅本地日程（未启用远端日历）".to_owned();
            }
            (removed, remaining)
        };
        if !removed {
            return Err(format!("未找到日历账号：{trimmed}"));
        }
        let _ = self.shared.vault.delete_secret(trimmed);
        self.save_to_disk()?;
        self.shared.notify_on_change();
        if has_remaining && self.shared.running.load(Ordering::Acquire) {
            self.shared.request_async_sync();
        }
        Ok(())
    }

    /// Injects an external formal mail `.ics` invitation, deduplicating against remote & local calendars.
    pub fn ingest_mail_ics_invite(&self, raw_ics: &str, source_label: &str) -> usize {
        self.ingest_ics_text(raw_ics, CalendarProviderKind::MailInvite, source_label)
    }

    /// Parses and ingests raw `.ics` text under the specified `source` category.
    pub fn ingest_ics_text(
        &self,
        raw_ics: &str,
        source: CalendarProviderKind,
        source_label: &str,
    ) -> usize {
        let count = if let Ok(mut guard) = self.shared.inner.lock() {
            let opts = IcsParseOptions::for_source(
                source,
                source_label,
                guard.tz_offset_secs,
                guard.last_tick_unix_secs,
            );
            let parsed = parse_ics_events(raw_ics, &opts);
            let n = parsed.len();
            match source {
                CalendarProviderKind::MailInvite => {
                    guard.persisted.mail_invite_events.extend(parsed);
                    guard.persisted.mail_invite_events = merge_and_dedup_events(std::mem::take(
                        &mut guard.persisted.mail_invite_events,
                    ));
                }
                CalendarProviderKind::Local => {
                    guard.persisted.local_events.extend(parsed);
                    guard.persisted.local_events = merge_and_dedup_events(std::mem::take(
                        &mut guard.persisted.local_events,
                    ));
                }
                _ => {
                    guard.persisted.remote_events.extend(parsed);
                    guard.persisted.remote_events = merge_and_dedup_events(std::mem::take(
                        &mut guard.persisted.remote_events,
                    ));
                }
            }
            if n > 0 {
                guard.invalidate_merged_events();
            }
            n
        } else {
            0
        };
        if count > 0 {
            let _ = self.save_to_disk();
            self.shared.notify_on_change();
        }
        count
    }

    /// Injects already-parsed remote events directly (useful for testing or external adapters).
    pub fn add_remote_events(&self, events: Vec<CalendarEvent>) {
        if let Ok(mut guard) = self.shared.inner.lock() {
            guard.persisted.remote_events.extend(events);
            guard.persisted.remote_events =
                merge_and_dedup_events(std::mem::take(&mut guard.persisted.remote_events));
            guard.invalidate_merged_events();
        }
        let _ = self.save_to_disk();
        self.shared.notify_on_change();
    }

    /// Advances time to `now_unix_secs`, running repeating-todo rollovers, due todo reminders,
    /// health countdowns, meeting advance reminders, and active-meeting focus DND evaluation.
    pub fn tick(&self, now_unix_secs: i64) {
        let mut changed = false;
        let mut alerted = false;
        let mut minute_advanced = false;
        if let Ok(mut guard) = self.shared.inner.lock() {
            let prev_tick = guard.last_tick_unix_secs;
            minute_advanced = prev_tick.div_euclid(60) != now_unix_secs.div_euclid(60);
            guard.last_tick_unix_secs = now_unix_secs;
            let tz = guard.tz_offset_secs;

            let revived = guard.persisted.todos.rollover(now_unix_secs, tz);
            if revived > 0 {
                changed = true;
            }
            let todo_alerts = guard.persisted.todos.scan_due_reminders(now_unix_secs);
            if !todo_alerts.is_empty() {
                changed = true;
                alerted = true;
                guard.pending_alerts.extend(todo_alerts);
            }

            let inner = &mut *guard;
            let _ = inner.ensure_merged_events();
            let merged_ref = inner.merged_events_cache.as_deref().unwrap_or(&[]);
            let health_alerts = inner.persisted.health.tick(now_unix_secs, tz, merged_ref);
            if !health_alerts.is_empty() {
                changed = true;
                alerted = true;
                guard.pending_alerts.extend(health_alerts);
            }
        }
        if changed {
            let _ = self.save_to_disk();
        }
        if changed || alerted || minute_advanced {
            self.shared.notify_on_change();
        }
    }

    /// Returns the live Focus / Active-Meeting auto-DND linkage signal.
    pub fn should_enable_focus_dnd(&self) -> bool {
        self.shared
            .inner
            .lock()
            .map(|g| g.persisted.health.should_enable_focus_dnd())
            .unwrap_or(false)
    }

    /// Produces a read-only [`DailyHealthSnapshot`] for pure UI consumption.
    pub fn snapshot(&self) -> DailyHealthSnapshot {
        self.shared
            .inner
            .lock()
            .map(|g| g.build_snapshot())
            .unwrap_or_default()
    }

    /// Drains any pending validated HTTPS meeting URL requested by [`DailyAction::OpenMeetingUrl`].
    pub fn take_pending_open_url(&self) -> Option<String> {
        self.shared
            .inner
            .lock()
            .ok()
            .and_then(|mut g| g.pending_open_url.take())
    }

    /// Drains all queued alert banners sorted from highest to lowest priority.
    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let Ok(mut guard) = self.shared.inner.lock() else {
            return Vec::new();
        };
        let mut drained = std::mem::take(&mut guard.pending_alerts);
        drained.sort_by_key(|a| std::cmp::Reverse(a.kind.priority()));
        drained
    }

    /// Executes a blocking read-only refresh across all enabled remote calendar accounts.
    pub fn refresh_calendars(&self) {
        self.shared.run_sync_once();
    }

    /// Saves persisted state to `storage_path` if configured.
    pub fn save_to_disk(&self) -> Result<(), String> {
        self.shared.save_to_disk()
    }

    /// Loads persisted state from `storage_path` if the file exists.
    pub fn load_from_disk(&self) -> Result<(), String> {
        self.shared.load_from_disk()
    }

    fn spawn_worker_thread(&self) {
        let Ok(mut slot) = self.worker.lock() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let shared = Arc::clone(&self.shared);
        let handle = thread::Builder::new()
            .name("nanodock-daily-sync".to_owned())
            .spawn(move || background_sync_loop(shared))
            .ok();
        *slot = handle;
    }

    fn stop_worker_thread(&self) {
        self.shared.running.store(false, Ordering::Release);
        self.shared.wake_cond.notify_all();
        if let Ok(mut slot) = self.worker.lock()
            && let Some(handle) = slot.take()
        {
            let _ = handle.join();
        }
    }

    fn handle_daily_action(&self, action: &DailyAction) -> bool {
        if matches!(action, DailyAction::RefreshCalendars) {
            let has_enabled = self
                .shared
                .inner
                .lock()
                .is_ok_and(|g| g.persisted.accounts.iter().any(|a| a.enabled));
            if self.shared.running.load(Ordering::Acquire) && has_enabled {
                self.shared.request_async_sync();
                self.shared.notify_on_change();
            } else {
                self.refresh_calendars();
            }
            return true;
        }

        let mut should_save = false;
        let mut mutated = false;
        if let Ok(mut guard) = self.shared.inner.lock() {
            let now = guard.last_tick_unix_secs;
            let tz = guard.tz_offset_secs;
            match action {
                DailyAction::SetSubTab(tab) => {
                    guard.active_subtab = (*tab).min(2);
                    mutated = true;
                }
                DailyAction::SetCalendarViewMode(mode) => {
                    guard.calendar_view_mode = (*mode).min(1);
                    mutated = true;
                }
                DailyAction::SetTodoSortMode(mode) => {
                    guard.todo_sort_mode = (*mode).min(1);
                    mutated = true;
                }
                DailyAction::SelectHealthKind(kind) => {
                    guard.health_kind = *kind;
                    mutated = true;
                }
                DailyAction::JumpToToday => {
                    guard.jump_to_today();
                    mutated = true;
                }
                DailyAction::SelectDate { year, month, day } => {
                    let clamped_month = (*month).clamp(1, 12);
                    let max_day = days_in_gregorian_month(*year, clamped_month);
                    guard.selected_year = *year;
                    guard.selected_month = clamped_month;
                    guard.selected_day = (*day).clamp(1, max_day);
                    guard.calendar_view_mode = 1;
                    guard.selected_event_id = None;
                    mutated = true;
                }
                DailyAction::StepMonth(delta) => {
                    guard.step_month(*delta);
                    mutated = true;
                }
                DailyAction::SelectEvent(id) => {
                    guard.selected_event_id = Some(id.clone());
                    mutated = true;
                }
                DailyAction::OpenMeetingUrl(url) => {
                    if let Some(clean) = sanitize_https_url(url) {
                        guard.pending_open_url = Some(clean);
                        mutated = true;
                    }
                }
                DailyAction::RefreshCalendars => {}
                DailyAction::AddLocalEvent {
                    title,
                    start_unix_secs,
                    end_unix_secs,
                    all_day,
                } => {
                    guard.add_local_event(title, *start_unix_secs, *end_unix_secs, *all_day);
                    should_save = true;
                    mutated = true;
                }
                DailyAction::AddTodo {
                    title,
                    repeat,
                    remind_at_unix_secs,
                } => {
                    if !title.trim().is_empty() {
                        guard.persisted.todos.add(
                            title.clone(),
                            *repeat,
                            *remind_at_unix_secs,
                            "local",
                        );
                        should_save = true;
                        mutated = true;
                    }
                }
                DailyAction::ToggleTodo(id) => {
                    if guard.persisted.todos.toggle(id, now, tz) {
                        should_save = true;
                        mutated = true;
                    }
                }
                DailyAction::DeleteTodo(id) => {
                    if guard.persisted.todos.delete(id) {
                        should_save = true;
                        mutated = true;
                    }
                }
                DailyAction::LogWater(ml) => {
                    guard.persisted.health.log_water(*ml, now, tz);
                    prune_pending_health_alerts(&mut guard.pending_alerts, HealthKind::Water);
                    should_save = true;
                    mutated = true;
                }
                DailyAction::UndoWater => {
                    if guard.persisted.health.undo_water(now, tz).is_some() {
                        should_save = true;
                        mutated = true;
                    }
                }
                DailyAction::AckHealthReminder(kind) => {
                    guard.persisted.health.ack_reminder(*kind, now);
                    prune_pending_health_alerts(&mut guard.pending_alerts, *kind);
                    should_save = true;
                    mutated = true;
                }
                DailyAction::ToggleFocusDnd => {
                    guard.persisted.health.toggle_manual_focus_dnd();
                    should_save = true;
                    mutated = true;
                }
            }
        }

        if should_save {
            let _ = self.save_to_disk();
        }
        if mutated {
            self.shared.notify_on_change();
        }
        true
    }

    fn handle_alert_payload(&self, payload: &str) -> bool {
        if let Some(raw_ml) = payload.strip_prefix("health:water:") {
            let ml = raw_ml.trim().parse::<u32>().unwrap_or(0);
            return self.handle_daily_action(&DailyAction::LogWater(ml));
        }
        if payload == "health:ack:sedentary" {
            return self.handle_daily_action(&DailyAction::AckHealthReminder(HealthKind::Sedentary));
        }
        if payload == "health:ack:eye_care" {
            return self.handle_daily_action(&DailyAction::AckHealthReminder(HealthKind::EyeCare));
        }
        if let Some(todo_id) = payload.strip_prefix("todo:complete:")
            && let Ok(mut guard) = self.shared.inner.lock()
        {
            let now = guard.last_tick_unix_secs;
            let tz = guard.tz_offset_secs;
            let changed = guard.persisted.todos.set_completed(todo_id, true, now, tz);
            drop(guard);
            if changed {
                let _ = self.save_to_disk();
                self.shared.notify_on_change();
            }
            return changed;
        }
        false
    }
}

impl IslandServiceProvider for DailyService {
    fn module_id(&self) -> IslandModuleId {
        IslandModuleId::Daily
    }

    fn start(&self) {
        let _ = self.load_from_disk();
        self.shared.running.store(true, Ordering::Release);
        let now = current_unix_secs();
        self.tick(now);
        if let Ok(mut guard) = self.shared.inner.lock()
            && guard.persisted.accounts.iter().any(|a| a.enabled)
        {
            guard.pending_sync = true;
        }
        self.spawn_worker_thread();
        self.shared.wake_cond.notify_one();
    }

    fn stop(&self) {
        self.stop_worker_thread();
        let _ = self.save_to_disk();
    }

    fn status(&self) -> IslandServiceStatus {
        let running = self.shared.running.load(Ordering::Acquire);
        let (healthy, message) = self
            .shared
            .inner
            .lock()
            .map(|g| (g.healthy, g.status_message.clone()))
            .unwrap_or_else(|_| (false, "DailyService 内部状态异常".to_owned()));
        IslandServiceStatus {
            running,
            healthy,
            message,
        }
    }

    fn handle_action(&self, action: &IslandAction) -> bool {
        match action {
            IslandAction::Daily(daily) => self.handle_daily_action(daily),
            IslandAction::TriggerAlertAction { payload, .. } => self.handle_alert_payload(payload),
            _ => false,
        }
    }
}

fn background_sync_loop(shared: Arc<DailyShared>) {
    let mut next_sync_at = Instant::now() + shared.auto_sync_interval;
    while shared.running.load(Ordering::Acquire) {
        let should_sync = {
            let Ok(mut guard) = shared.inner.lock() else {
                break;
            };
            let has_enabled = guard.persisted.accounts.iter().any(|a| a.enabled);
            if guard.pending_sync {
                guard.pending_sync = false;
                has_enabled
            } else if !has_enabled {
                // Park indefinitely (0 wakeups) until a remote calendar account is added/enabled
                // or `stop()` notifies the condition variable.
                let mut guard = shared
                    .wake_cond
                    .wait(guard)
                    .unwrap_or_else(|e| e.into_inner());
                if !shared.running.load(Ordering::Acquire) {
                    break;
                }
                let triggered = guard.pending_sync;
                guard.pending_sync = false;
                triggered && guard.persisted.accounts.iter().any(|a| a.enabled)
            } else {
                let wait = next_sync_at.saturating_duration_since(Instant::now());
                let (mut guard, wait_res) = shared
                    .wake_cond
                    .wait_timeout(guard, wait)
                    .unwrap_or_else(|e| e.into_inner());
                if !shared.running.load(Ordering::Acquire) {
                    break;
                }
                let triggered = guard.pending_sync || wait_res.timed_out();
                guard.pending_sync = false;
                triggered && guard.persisted.accounts.iter().any(|a| a.enabled)
            }
        };

        if !shared.running.load(Ordering::Acquire) {
            break;
        }
        if should_sync {
            shared.run_sync_once();
        }
        next_sync_at = Instant::now() + shared.auto_sync_interval;
    }
}

fn extract_inline_secret(auth: &CalendarAuthKind) -> Option<&str> {
    match auth {
        CalendarAuthKind::Basic { password, .. } if !password.is_empty() => Some(password.as_str()),
        CalendarAuthKind::Bearer { token } if !token.trim().is_empty() => Some(token.trim()),
        _ => None,
    }
}

fn sanitize_https_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() <= 8
        || !trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        return None;
    }
    let normalized = format!("https://{}", &trimmed[8..]);
    let uri = normalized.parse::<ureq::http::Uri>().ok()?;
    let auth = uri.authority()?;
    if auth.as_str().contains('@') || auth.host().is_empty() {
        return None;
    }
    Some(normalized)
}

fn prune_pending_health_alerts(pending: &mut Vec<IslandAlertBanner>, kind: HealthKind) {
    let prefix = match kind {
        HealthKind::Water => "health-water-",
        HealthKind::Sedentary => "health-sedentary-",
        HealthKind::EyeCare => "health-eyecare-",
    };
    pending.retain(|a| !(a.kind == IslandAlertKind::HealthReminder && a.id.starts_with(prefix)));
}

fn current_unix_secs() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

fn default_local_offset_secs() -> i32 {
    UtcOffset::current_local_offset()
        .map(UtcOffset::whole_seconds)
        .unwrap_or(8 * 3600)
}

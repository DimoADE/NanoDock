//! Unified `DailyService` implementing [`IslandServiceProvider`]: coordinates Calendar
//! (local + read-only remote CalDAV/ICS/EAS + external mail `.ics` invites), Repeating Todos,
//! Health Rhythm Engine, JSON persistence, alert queue, and live [`DailyHealthSnapshot`].

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot, HealthKind,
    HealthReminderConfig, IslandAction, IslandAlertBanner, IslandModuleId, IslandServiceProvider,
    IslandServiceStatus,
};
use time::{OffsetDateTime, UtcOffset};
use uuid::Uuid;

use crate::caldav::{CalendarAccountConfig, CalendarSyncClient};
use crate::health::HealthEngine;
use crate::ics::{
    IcsParseOptions, build_dedup_key, days_with_events_in_month, default_accent_rgb,
    events_for_day, merge_and_dedup_events, parse_ics_events,
};
use crate::lunar::{days_in_gregorian_month, gregorian_to_lunar};
use crate::todo::TodoStore;

const PERSISTENCE_SCHEMA_VERSION: u32 = 1;
const SYNC_WINDOW_PAST_SECS: i64 = 31 * 86_400;
const SYNC_WINDOW_FUTURE_SECS: i64 = 93 * 86_400;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedDailyState {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    local_events: Vec<CalendarEvent>,
    #[serde(default)]
    remote_events: Vec<CalendarEvent>,
    #[serde(default)]
    mail_invite_events: Vec<CalendarEvent>,
    #[serde(default)]
    accounts: Vec<CalendarAccountConfig>,
    #[serde(default)]
    todos: TodoStore,
    #[serde(default)]
    health: HealthEngine,
}

const fn default_schema_version() -> u32 {
    PERSISTENCE_SCHEMA_VERSION
}

impl Default for PersistedDailyState {
    fn default() -> Self {
        Self {
            schema_version: PERSISTENCE_SCHEMA_VERSION,
            local_events: Vec::new(),
            remote_events: Vec::new(),
            mail_invite_events: Vec::new(),
            accounts: Vec::new(),
            todos: TodoStore::default(),
            health: HealthEngine::default(),
        }
    }
}

struct DailyInner {
    persisted: PersistedDailyState,
    selected_year: i32,
    selected_month: u8,
    selected_day: u8,
    active_subtab: u8,
    selected_event_id: Option<String>,
    sync_status: String,
    last_tick_unix_secs: i64,
    tz_offset_secs: i32,
    pending_alerts: Vec<IslandAlertBanner>,
    healthy: bool,
    status_message: String,
}

impl DailyInner {
    fn new(now_unix_secs: i64, tz_offset_secs: i32) -> Self {
        let (year, month, day) = unix_to_local_ymd(now_unix_secs, tz_offset_secs);
        Self {
            persisted: PersistedDailyState::default(),
            selected_year: year,
            selected_month: month,
            selected_day: day,
            active_subtab: 0,
            selected_event_id: None,
            sync_status: "就绪（仅本地日程）".to_owned(),
            last_tick_unix_secs: now_unix_secs,
            tz_offset_secs,
            pending_alerts: Vec::new(),
            healthy: true,
            status_message: "日程与健康节律服务就绪".to_owned(),
        }
    }

    fn step_month(&mut self, delta: i32) {
        let total = self.selected_year * 12 + (i32::from(self.selected_month) - 1) + delta;
        let new_year = total.div_euclid(12);
        let new_month = (total.rem_euclid(12) + 1) as u8;
        let max_day = days_in_gregorian_month(new_year, new_month);
        self.selected_year = new_year;
        self.selected_month = new_month;
        self.selected_day = self.selected_day.clamp(1, max_day);
        self.selected_event_id = None;
    }

    fn add_local_event(
        &mut self,
        title: &str,
        start_unix_secs: i64,
        end_unix_secs: i64,
        all_day: bool,
    ) {
        let clean_title = if title.trim().is_empty() {
            "本地日程".to_owned()
        } else {
            title.trim().to_owned()
        };
        let end = if end_unix_secs > start_unix_secs {
            end_unix_secs
        } else {
            start_unix_secs + if all_day { 86_400 } else { 3600 }
        };
        let id = Uuid::new_v4().to_string();
        let dedup_key = build_dedup_key(Some(&id), &clean_title, start_unix_secs);
        self.persisted.local_events.push(CalendarEvent {
            id,
            dedup_key,
            source: CalendarProviderKind::Local,
            source_label: "本地日程".to_owned(),
            title: clean_title,
            location: String::new(),
            start_unix_secs,
            end_unix_secs: end,
            all_day,
            accent_rgb: default_accent_rgb(CalendarProviderKind::Local),
            meeting_url: None,
            ignored: false,
        });
        self.persisted.local_events =
            merge_and_dedup_events(std::mem::take(&mut self.persisted.local_events));
    }

    fn merged_events(&self) -> Vec<CalendarEvent> {
        let cap = self.persisted.local_events.len()
            + self.persisted.remote_events.len()
            + self.persisted.mail_invite_events.len();
        let mut combined = Vec::with_capacity(cap);
        combined.extend(self.persisted.local_events.iter().cloned());
        combined.extend(self.persisted.remote_events.iter().cloned());
        combined.extend(self.persisted.mail_invite_events.iter().cloned());
        merge_and_dedup_events(combined)
    }

    fn build_snapshot(&self) -> DailyHealthSnapshot {
        let all_events = self.merged_events();
        let days_with_events = days_with_events_in_month(
            &all_events,
            self.selected_year,
            self.selected_month,
            self.tz_offset_secs,
        );
        let day_events = events_for_day(
            &all_events,
            self.selected_year,
            self.selected_month,
            self.selected_day,
            self.tz_offset_secs,
        );
        let selected_event_id = self
            .selected_event_id
            .as_ref()
            .filter(|id| day_events.iter().any(|ev| &ev.id == *id))
            .cloned()
            .or_else(|| day_events.first().map(|ev| ev.id.clone()));

        DailyHealthSnapshot {
            selected_year: self.selected_year,
            selected_month: self.selected_month,
            selected_day: self.selected_day,
            active_subtab: self.active_subtab,
            lunar: gregorian_to_lunar(self.selected_year, self.selected_month, self.selected_day),
            days_with_events,
            day_events,
            selected_event_id,
            todos: self.persisted.todos.items(),
            health: self.persisted.health.state(self.last_tick_unix_secs),
            sync_status: self.sync_status.clone(),
            remind_before_mins: self.persisted.health.remind_before_mins,
            tz_offset_secs: Some(self.tz_offset_secs),
        }
    }
}

/// Decoupled Daily service managing Calendar, Repeating Todos, and Health Rhythm.
pub struct DailyService {
    inner: Mutex<DailyInner>,
    storage_path: Option<PathBuf>,
    sync_client: CalendarSyncClient,
    running: AtomicBool,
}

impl Default for DailyService {
    fn default() -> Self {
        Self::new_in_memory()
    }
}

impl DailyService {
    /// Creates an in-memory service with zero filesystem persistence (ideal for tests/headless runs).
    pub fn new_in_memory() -> Self {
        let now = current_unix_secs();
        let tz = default_local_offset_secs();
        Self {
            inner: Mutex::new(DailyInner::new(now, tz)),
            storage_path: None,
            sync_client: CalendarSyncClient::new(),
            running: AtomicBool::new(false),
        }
    }

    /// Creates a persistent service backed by a local JSON file at `storage_path`.
    pub fn new_with_storage(storage_path: PathBuf) -> Self {
        let svc = Self {
            inner: Mutex::new(DailyInner::new(
                current_unix_secs(),
                default_local_offset_secs(),
            )),
            storage_path: Some(storage_path),
            sync_client: CalendarSyncClient::new(),
            running: AtomicBool::new(false),
        };
        let _ = svc.load_from_disk();
        svc
    }

    /// Overrides the timezone offset in seconds (e.g. `8 * 3600` for UTC+8) and realigns selected date.
    pub fn with_tz_offset_secs(self, tz_offset_secs: i32) -> Self {
        if let Ok(mut guard) = self.inner.lock() {
            guard.tz_offset_secs = tz_offset_secs;
            let (y, m, d) = unix_to_local_ymd(guard.last_tick_unix_secs, tz_offset_secs);
            guard.selected_year = y;
            guard.selected_month = m;
            guard.selected_day = d;
        }
        self
    }

    /// Replaces the health reminder configuration (goals, cup size, intervals, active window).
    pub fn configure_health(&self, config: HealthReminderConfig) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.persisted.health.set_config(config);
        }
        let _ = self.save_to_disk();
    }

    /// Configures advance meeting reminder lead time in minutes (5 / 15 / 30).
    pub fn set_remind_before_mins(&self, mins: u32) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.persisted.health.set_remind_before_mins(mins);
        }
        let _ = self.save_to_disk();
    }

    /// Replaces the configured read-only remote calendar accounts.
    pub fn set_calendar_accounts(&self, accounts: Vec<CalendarAccountConfig>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.persisted.accounts = accounts;
        }
        let _ = self.save_to_disk();
    }

    /// Returns a clone of the configured remote calendar accounts.
    pub fn calendar_accounts(&self) -> Vec<CalendarAccountConfig> {
        self.inner
            .lock()
            .map(|g| g.persisted.accounts.clone())
            .unwrap_or_default()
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
        let count = if let Ok(mut guard) = self.inner.lock() {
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
                    guard.persisted.mail_invite_events =
                        merge_and_dedup_events(std::mem::take(&mut guard.persisted.mail_invite_events));
                }
                CalendarProviderKind::Local => {
                    guard.persisted.local_events.extend(parsed);
                    guard.persisted.local_events =
                        merge_and_dedup_events(std::mem::take(&mut guard.persisted.local_events));
                }
                _ => {
                    guard.persisted.remote_events.extend(parsed);
                    guard.persisted.remote_events =
                        merge_and_dedup_events(std::mem::take(&mut guard.persisted.remote_events));
                }
            }
            n
        } else {
            0
        };
        if count > 0 {
            let _ = self.save_to_disk();
        }
        count
    }

    /// Injects already-parsed remote events directly (useful for testing or external adapters).
    pub fn add_remote_events(&self, events: Vec<CalendarEvent>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.persisted.remote_events.extend(events);
            guard.persisted.remote_events =
                merge_and_dedup_events(std::mem::take(&mut guard.persisted.remote_events));
        }
        let _ = self.save_to_disk();
    }

    /// Advances time to `now_unix_secs`, running repeating-todo rollovers, due todo reminders,
    /// health countdowns, meeting advance reminders, and active-meeting focus DND evaluation.
    pub fn tick(&self, now_unix_secs: i64) {
        let mut changed = false;
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_tick_unix_secs = now_unix_secs;
            let tz = guard.tz_offset_secs;

            let revived = guard.persisted.todos.rollover(now_unix_secs, tz);
            if revived > 0 {
                changed = true;
            }
            let todo_alerts = guard.persisted.todos.scan_due_reminders(now_unix_secs);
            if !todo_alerts.is_empty() {
                changed = true;
                guard.pending_alerts.extend(todo_alerts);
            }

            let all_events = guard.merged_events();
            let health_alerts = guard
                .persisted
                .health
                .tick(now_unix_secs, tz, &all_events);
            if !health_alerts.is_empty() {
                guard.pending_alerts.extend(health_alerts);
            }
        }
        if changed {
            let _ = self.save_to_disk();
        }
    }

    /// Returns the live Focus / Active-Meeting auto-DND linkage signal.
    pub fn should_enable_focus_dnd(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.persisted.health.should_enable_focus_dnd())
            .unwrap_or(false)
    }

    /// Produces a read-only [`DailyHealthSnapshot`] for pure UI consumption.
    pub fn snapshot(&self) -> DailyHealthSnapshot {
        self.inner
            .lock()
            .map(|g| g.build_snapshot())
            .unwrap_or_default()
    }

    /// Drains all queued alert banners sorted from highest to lowest priority.
    pub fn take_alerts(&self) -> Vec<IslandAlertBanner> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        let mut drained = std::mem::take(&mut guard.pending_alerts);
        drained.sort_by_key(|a| std::cmp::Reverse(a.kind.priority()));
        drained
    }

    /// Executes a blocking read-only refresh across all enabled remote calendar accounts.
    pub fn refresh_calendars(&self) {
        let (accounts, now, tz) = {
            let Ok(guard) = self.inner.lock() else {
                return;
            };
            (
                guard.persisted.accounts.clone(),
                guard.last_tick_unix_secs,
                guard.tz_offset_secs,
            )
        };

        let (events, status) = self.sync_client.sync_all(
            &accounts,
            now - SYNC_WINDOW_PAST_SECS,
            now + SYNC_WINDOW_FUTURE_SECS,
            tz,
        );

        if let Ok(mut guard) = self.inner.lock() {
            if !accounts.is_empty() {
                guard.persisted.remote_events = events;
            }
            guard.sync_status = status.clone();
            guard.status_message = status;
        }
        let _ = self.save_to_disk();
    }

    /// Saves persisted state to `storage_path` if configured.
    pub fn save_to_disk(&self) -> Result<(), String> {
        let Some(path) = &self.storage_path else {
            return Ok(());
        };
        let payload = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "DailyService 状态锁异常".to_owned())?;
            serde_json::to_string_pretty(&guard.persisted)
                .map_err(|e| format!("序列化本地日程数据失败: {e}"))?
        };
        write_atomic(path, payload.as_bytes())
    }

    /// Loads persisted state from `storage_path` if the file exists.
    pub fn load_from_disk(&self) -> Result<(), String> {
        let Some(path) = &self.storage_path else {
            return Ok(());
        };
        if !path.exists() {
            return Ok(());
        }
        let raw = fs::read_to_string(path).map_err(|e| format!("读取本地日程数据失败: {e}"))?;
        let parsed: PersistedDailyState =
            serde_json::from_str(&raw).map_err(|e| format!("解析本地日程数据失败: {e}"))?;
        if let Ok(mut guard) = self.inner.lock() {
            guard.persisted = parsed;
        }
        Ok(())
    }

    fn handle_daily_action(&self, action: &DailyAction) -> bool {
        if matches!(action, DailyAction::RefreshCalendars) {
            self.refresh_calendars();
            return true;
        }

        let mut should_save = false;
        if let Ok(mut guard) = self.inner.lock() {
            let now = guard.last_tick_unix_secs;
            let tz = guard.tz_offset_secs;
            match action {
                DailyAction::SetSubTab(tab) => {
                    guard.active_subtab = (*tab).min(2);
                }
                DailyAction::SelectDate { year, month, day } => {
                    let clamped_month = (*month).clamp(1, 12);
                    let max_day = days_in_gregorian_month(*year, clamped_month);
                    guard.selected_year = *year;
                    guard.selected_month = clamped_month;
                    guard.selected_day = (*day).clamp(1, max_day);
                    guard.selected_event_id = None;
                }
                DailyAction::StepMonth(delta) => guard.step_month(*delta),
                DailyAction::SelectEvent(id) => guard.selected_event_id = Some(id.clone()),
                DailyAction::RefreshCalendars => {}
                DailyAction::AddLocalEvent {
                    title,
                    start_unix_secs,
                    end_unix_secs,
                    all_day,
                } => {
                    guard.add_local_event(title, *start_unix_secs, *end_unix_secs, *all_day);
                    should_save = true;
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
                    }
                }
                DailyAction::ToggleTodo(id) => {
                    if guard.persisted.todos.toggle(id, now, tz) {
                        should_save = true;
                    }
                }
                DailyAction::DeleteTodo(id) => {
                    if guard.persisted.todos.delete(id) {
                        should_save = true;
                    }
                }
                DailyAction::LogWater(ml) => {
                    guard.persisted.health.log_water(*ml, now, tz);
                    should_save = true;
                }
                DailyAction::UndoWater => {
                    if guard.persisted.health.undo_water(now, tz).is_some() {
                        should_save = true;
                    }
                }
                DailyAction::AckHealthReminder(kind) => {
                    guard.persisted.health.ack_reminder(*kind, now);
                    should_save = true;
                }
                DailyAction::ToggleFocusDnd => {
                    guard.persisted.health.toggle_manual_focus_dnd();
                    should_save = true;
                }
            }
        }

        if should_save {
            let _ = self.save_to_disk();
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
            && let Ok(mut guard) = self.inner.lock()
        {
            let now = guard.last_tick_unix_secs;
            let tz = guard.tz_offset_secs;
            let changed = guard.persisted.todos.set_completed(todo_id, true, now, tz);
            drop(guard);
            if changed {
                let _ = self.save_to_disk();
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
        self.running.store(true, Ordering::Release);
        let now = current_unix_secs();
        self.tick(now);
    }

    fn stop(&self) {
        let _ = self.save_to_disk();
        self.running.store(false, Ordering::Release);
    }

    fn status(&self) -> IslandServiceStatus {
        let running = self.running.load(Ordering::Acquire);
        let (healthy, message) = self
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

fn current_unix_secs() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

fn default_local_offset_secs() -> i32 {
    UtcOffset::current_local_offset()
        .map(UtcOffset::whole_seconds)
        .unwrap_or(8 * 3600)
}

fn unix_to_local_ymd(unix_secs: i64, tz_offset_secs: i32) -> (i32, u8, u8) {
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    OffsetDateTime::from_unix_timestamp(unix_secs)
        .map(|dt| {
            let local = dt.to_offset(offset);
            (local.year(), u8::from(local.month()), local.day())
        })
        .unwrap_or((2026, 1, 1))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建持久化目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("写入临时文件失败: {e}"))?;
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, bytes).map_err(|e| format!("写入目标文件失败: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

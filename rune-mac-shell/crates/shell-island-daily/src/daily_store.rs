//! Internal persistence state & snapshot builder backing [`crate::service::DailyService`].

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyHealthSnapshot, HealthKind, IslandAlertBanner,
};
use time::{OffsetDateTime, UtcOffset};
use uuid::Uuid;

use crate::caldav::CalendarAccountConfig;
use crate::health::HealthEngine;
use crate::ics::{
    build_dedup_key, days_with_events_in_month, default_accent_rgb, events_for_day,
    merge_and_dedup_events,
};
use crate::lunar::{days_in_gregorian_month, gregorian_to_lunar};
use crate::todo::TodoStore;

const PERSISTENCE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedDailyState {
    #[serde(default = "default_schema_version")]
    pub(crate) schema_version: u32,
    #[serde(default)]
    pub(crate) local_events: Vec<CalendarEvent>,
    #[serde(default)]
    pub(crate) remote_events: Vec<CalendarEvent>,
    #[serde(default)]
    pub(crate) mail_invite_events: Vec<CalendarEvent>,
    #[serde(default)]
    pub(crate) accounts: Vec<CalendarAccountConfig>,
    #[serde(default)]
    pub(crate) todos: TodoStore,
    #[serde(default)]
    pub(crate) health: HealthEngine,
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

#[derive(Debug, Clone)]
pub(crate) struct AccountSyncStatus {
    pub(crate) status_text: String,
    pub(crate) healthy: bool,
}

pub(crate) struct DailyInner {
    pub(crate) persisted: PersistedDailyState,
    pub(crate) merged_events_cache: Option<Vec<CalendarEvent>>,
    pub(crate) selected_year: i32,
    pub(crate) selected_month: u8,
    pub(crate) selected_day: u8,
    pub(crate) active_subtab: u8,
    pub(crate) calendar_view_mode: u8,
    pub(crate) todo_sort_mode: u8,
    pub(crate) health_kind: HealthKind,
    pub(crate) selected_event_id: Option<String>,
    pub(crate) sync_status: String,
    pub(crate) account_statuses: HashMap<String, AccountSyncStatus>,
    pub(crate) last_tick_unix_secs: i64,
    pub(crate) tz_offset_secs: i32,
    pub(crate) pending_alerts: Vec<IslandAlertBanner>,
    pub(crate) pending_open_url: Option<String>,
    pub(crate) pending_sync: bool,
    pub(crate) healthy: bool,
    pub(crate) status_message: String,
}

impl DailyInner {
    pub(crate) fn new(now_unix_secs: i64, tz_offset_secs: i32) -> Self {
        let (year, month, day) = unix_to_local_ymd(now_unix_secs, tz_offset_secs);
        Self {
            persisted: PersistedDailyState::default(),
            merged_events_cache: None,
            selected_year: year,
            selected_month: month,
            selected_day: day,
            active_subtab: 0,
            calendar_view_mode: 0,
            todo_sort_mode: 0,
            health_kind: HealthKind::Water,
            selected_event_id: None,
            sync_status: "就绪（仅本地日程）".to_owned(),
            account_statuses: HashMap::new(),
            last_tick_unix_secs: now_unix_secs,
            tz_offset_secs,
            pending_alerts: Vec::new(),
            pending_open_url: None,
            pending_sync: false,
            healthy: true,
            status_message: "日程与健康节律服务就绪".to_owned(),
        }
    }

    pub(crate) fn jump_to_today(&mut self) {
        let (year, month, day) = unix_to_local_ymd(self.last_tick_unix_secs, self.tz_offset_secs);
        self.selected_year = year;
        self.selected_month = month;
        self.selected_day = day;
        self.selected_event_id = None;
    }

    pub(crate) fn step_month(&mut self, delta: i32) {
        let total = self.selected_year * 12 + (i32::from(self.selected_month) - 1) + delta;
        let new_year = total.div_euclid(12);
        let new_month = (total.rem_euclid(12) + 1) as u8;
        let max_day = days_in_gregorian_month(new_year, new_month);
        self.selected_year = new_year;
        self.selected_month = new_month;
        self.selected_day = self.selected_day.clamp(1, max_day);
        self.selected_event_id = None;
    }

    pub(crate) fn add_local_event(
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
        self.invalidate_merged_events();
    }

    #[inline]
    pub(crate) fn invalidate_merged_events(&mut self) {
        self.merged_events_cache = None;
    }

    pub(crate) fn ensure_merged_events(&mut self) -> &[CalendarEvent] {
        if self.merged_events_cache.is_none() {
            let cap = self.persisted.local_events.len()
                + self.persisted.remote_events.len()
                + self.persisted.mail_invite_events.len();
            let mut combined = Vec::with_capacity(cap);
            combined.extend(self.persisted.local_events.iter().cloned());
            combined.extend(self.persisted.remote_events.iter().cloned());
            combined.extend(self.persisted.mail_invite_events.iter().cloned());
            self.merged_events_cache = Some(merge_and_dedup_events(combined));
        }
        self.merged_events_cache.as_deref().unwrap_or(&[])
    }

    pub(crate) fn merged_events(&self) -> Vec<CalendarEvent> {
        if let Some(cached) = &self.merged_events_cache {
            return cached.clone();
        }
        let cap = self.persisted.local_events.len()
            + self.persisted.remote_events.len()
            + self.persisted.mail_invite_events.len();
        let mut combined = Vec::with_capacity(cap);
        combined.extend(self.persisted.local_events.iter().cloned());
        combined.extend(self.persisted.remote_events.iter().cloned());
        combined.extend(self.persisted.mail_invite_events.iter().cloned());
        merge_and_dedup_events(combined)
    }

    pub(crate) fn build_snapshot(&self) -> DailyHealthSnapshot {
        let owned;
        let all_events: &[CalendarEvent] = if let Some(cached) = &self.merged_events_cache {
            cached
        } else {
            owned = self.merged_events();
            &owned
        };
        let days_with_events = days_with_events_in_month(
            all_events,
            self.selected_year,
            self.selected_month,
            self.tz_offset_secs,
        );
        let day_events = events_for_day(
            all_events,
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
            calendar_view_mode: self.calendar_view_mode,
            todo_sort_mode: self.todo_sort_mode,
            health_kind: self.health_kind,
            lunar: gregorian_to_lunar(self.selected_year, self.selected_month, self.selected_day),
            days_with_events,
            day_events,
            selected_event_id,
            todos: self.persisted.todos.items_sorted(self.todo_sort_mode),
            health: self.persisted.health.state(self.last_tick_unix_secs),
            sync_status: self.sync_status.clone(),
            remind_before_mins: self.persisted.health.remind_before_mins,
            tz_offset_secs: Some(self.tz_offset_secs),
        }
    }
}

pub(crate) fn unix_to_local_ymd(unix_secs: i64, tz_offset_secs: i32) -> (i32, u8, u8) {
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    OffsetDateTime::from_unix_timestamp(unix_secs)
        .map(|dt| {
            let local = dt.to_offset(offset);
            (local.year(), u8::from(local.month()), local.day())
        })
        .unwrap_or((2026, 1, 1))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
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

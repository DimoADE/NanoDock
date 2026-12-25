//! Data contracts for Calendar (Feishu/DingTalk/WeCom/CalDAV/EAS/ICS), Repeating Todos,
//! and Health Rhythm (Water / Sedentary / 20-20-20 Eye Care).

use serde::{Deserialize, Serialize};

/// Supported remote & local calendar sources.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarProviderKind {
    #[default]
    Local,
    Feishu,
    DingTalk,
    WeCom,
    ICloud,
    CalDav,
    ExchangeActiveSync,
    MailInvite,
    IcsImport,
}

/// Unified calendar event (deduplicated across remote calendars and formal mail `.ics` invites).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub dedup_key: String,
    pub source: CalendarProviderKind,
    pub source_label: String,
    pub title: String,
    pub location: String,
    pub start_unix_secs: i64,
    pub end_unix_secs: i64,
    pub all_day: bool,
    pub accent_rgb: [u8; 3],
    pub meeting_url: Option<String>,
    pub ignored: bool,
}

/// Chinese lunar date and solar term label for compact bar & month calendar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LunarInfo {
    pub month_day_text: String,
    pub solar_term: Option<String>,
    pub festival: Option<String>,
}

/// Repeat policy for daily/weekly todos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoRepeatRule {
    #[default]
    Once,
    Daily,
    /// Bitmask of weekdays: bit 0 = Mon .. bit 6 = Sun.
    WeeklyMask(u8),
}

/// A local or synced todo item with optional reminder timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: String,
    pub title: String,
    pub completed: bool,
    pub repeat: TodoRepeatRule,
    pub remind_at_unix_secs: Option<i64>,
    pub source_tag: String,
}

/// Sub-categories of the Health Rhythm tracker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthKind {
    #[default]
    Water,
    Sedentary,
    EyeCare,
}

/// Persistent settings for water, sedentary, and 20-20-20 eye-care reminders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HealthReminderConfig {
    pub water_enabled: bool,
    pub water_daily_goal_ml: u32,
    pub water_cup_ml: u32,
    pub water_interval_mins: u32,
    pub active_start_hour: u8,
    pub active_end_hour: u8,
    pub sedentary_enabled: bool,
    pub sedentary_interval_mins: u32,
    pub eye_care_enabled: bool,
    pub eye_care_interval_mins: u32,
}

impl Default for HealthReminderConfig {
    fn default() -> Self {
        Self {
            water_enabled: true,
            water_daily_goal_ml: 2000,
            water_cup_ml: 250,
            water_interval_mins: 60,
            active_start_hour: 9,
            active_end_hour: 22,
            sedentary_enabled: true,
            sedentary_interval_mins: 45,
            eye_care_enabled: true,
            eye_care_interval_mins: 20,
        }
    }
}

/// Live daily health progress & countdowns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthState {
    pub water_drank_ml: u32,
    pub water_goal_ml: u32,
    pub water_cup_ml: u32,
    pub water_records_today: Vec<u32>,
    pub next_water_mins: u32,
    pub next_sedentary_mins: u32,
    pub next_eye_care_mins: u32,
    pub focus_dnd_active: bool,
}

/// Non-secret remote calendar subscription summary rendered inside the Component Library.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarAccountSummary {
    pub account_id: String,
    pub label: String,
    pub provider: CalendarProviderKind,
    pub endpoint_url: String,
    pub username: String,
    pub enabled: bool,
    pub status_text: String,
    pub healthy: bool,
}

/// Read-only UI snapshot emitted by `shell-island-daily`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyHealthSnapshot {
    pub selected_year: i32,
    pub selected_month: u8,
    pub selected_day: u8,
    pub active_subtab: u8, // 0=Calendar, 1=Todos, 2=Health (legacy)
    /// Calendar page layout mode: `0`=Month+Day split, `1`=Full agenda list.
    #[serde(default)]
    pub calendar_view_mode: u8,
    /// Todo page sort policy: `0`=Original order, `1`=Reminder time.
    #[serde(default)]
    pub todo_sort_mode: u8,
    /// Selected mode inside the dedicated Health page (`Water` / `Sedentary` / `EyeCare`).
    #[serde(default)]
    pub health_kind: HealthKind,
    pub lunar: LunarInfo,
    /// Days in `selected_month` (1..=31) that have at least one scheduled event.
    pub days_with_events: Vec<u8>,
    pub day_events: Vec<CalendarEvent>,
    pub selected_event_id: Option<String>,
    pub todos: Vec<TodoItem>,
    pub health: HealthState,
    pub sync_status: String,
    pub remind_before_mins: u32,
    /// Local timezone offset in seconds from UTC (e.g. `28800` for UTC+8) used to format event times.
    #[serde(default)]
    pub tz_offset_secs: Option<i32>,
}

/// User actions emitted by the Calendar / Todo / Health UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "payload", rename_all = "snake_case")]
pub enum DailyAction {
    SetSubTab(u8),
    SetCalendarViewMode(u8),
    SetTodoSortMode(u8),
    SelectHealthKind(HealthKind),
    JumpToToday,
    SelectDate { year: i32, month: u8, day: u8 },
    StepMonth(i32),
    SelectEvent(String),
    OpenMeetingUrl(String),
    RefreshCalendars,
    AddLocalEvent { title: String, start_unix_secs: i64, end_unix_secs: i64, all_day: bool },
    AddTodo { title: String, repeat: TodoRepeatRule, remind_at_unix_secs: Option<i64> },
    ToggleTodo(String),
    DeleteTodo(String),
    LogWater(u32),
    UndoWater,
    AckHealthReminder(HealthKind),
    ToggleFocusDnd,
}

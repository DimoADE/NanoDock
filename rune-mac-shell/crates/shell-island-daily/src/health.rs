//! Health Rhythm Engine: Water intake + undo + natural-day reset, Sedentary & 20-20-20
//! Eye Care independent countdowns, Meeting advance reminders (5/15/30 min, all-day silent),
//! and Focus / Active-Meeting auto-DND linkage signal.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use shell_island_core::{
    CalendarEvent, HealthKind, HealthReminderConfig, HealthState, IslandAlertBanner,
    IslandAlertKind,
};

use crate::todo::local_day_index;

const MAX_FIRED_MEETING_CACHE: usize = 256;

/// Persistent & live state for water, sedentary, eye-care, meeting advance reminders, and DND.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthEngine {
    #[serde(default)]
    pub config: HealthReminderConfig,
    /// Advance meeting reminder lead time in minutes (typically 5, 15, or 30).
    #[serde(default = "default_remind_before_mins")]
    pub remind_before_mins: u32,
    #[serde(default)]
    water_drank_ml: u32,
    #[serde(default)]
    water_records_today: Vec<u32>,
    #[serde(default)]
    tracked_day_key: Option<i64>,
    #[serde(default)]
    water_anchor_unix: Option<i64>,
    #[serde(default)]
    sedentary_anchor_unix: Option<i64>,
    #[serde(default)]
    eye_care_anchor_unix: Option<i64>,
    #[serde(default)]
    water_alert_pending: bool,
    #[serde(default)]
    sedentary_alert_pending: bool,
    #[serde(default)]
    eye_care_alert_pending: bool,
    #[serde(default)]
    manual_focus_dnd: bool,
    #[serde(skip)]
    in_active_meeting: bool,
    #[serde(skip)]
    fired_meeting_keys: HashSet<String>,
}

const fn default_remind_before_mins() -> u32 {
    15
}

impl Default for HealthEngine {
    fn default() -> Self {
        Self::new(HealthReminderConfig::default())
    }
}

impl HealthEngine {
    /// Creates a new health rhythm engine with the given reminder configuration.
    pub fn new(config: HealthReminderConfig) -> Self {
        Self {
            config,
            remind_before_mins: default_remind_before_mins(),
            water_drank_ml: 0,
            water_records_today: Vec::new(),
            tracked_day_key: None,
            water_anchor_unix: None,
            sedentary_anchor_unix: None,
            eye_care_anchor_unix: None,
            water_alert_pending: false,
            sedentary_alert_pending: false,
            eye_care_alert_pending: false,
            manual_focus_dnd: false,
            in_active_meeting: false,
            fired_meeting_keys: HashSet::new(),
        }
    }

    /// Updates reminder configuration (goal, cup size, intervals, active window).
    pub fn set_config(&mut self, config: HealthReminderConfig) {
        if config.water_enabled && !self.config.water_enabled {
            self.water_anchor_unix = None;
            self.water_alert_pending = false;
        } else if !config.water_enabled {
            self.water_alert_pending = false;
        }
        if config.sedentary_enabled && !self.config.sedentary_enabled {
            self.sedentary_anchor_unix = None;
            self.sedentary_alert_pending = false;
        } else if !config.sedentary_enabled {
            self.sedentary_alert_pending = false;
        }
        if config.eye_care_enabled && !self.config.eye_care_enabled {
            self.eye_care_anchor_unix = None;
            self.eye_care_alert_pending = false;
        } else if !config.eye_care_enabled {
            self.eye_care_alert_pending = false;
        }
        self.config = config;
    }

    /// Updates meeting advance reminder window (5 / 15 / 30 minutes, clamped to 1..=120).
    pub fn set_remind_before_mins(&mut self, mins: u32) {
        self.remind_before_mins = mins.clamp(1, 120);
    }

    /// Toggles user-initiated manual focus DND mode and returns the new manual state.
    pub fn toggle_manual_focus_dnd(&mut self) -> bool {
        self.manual_focus_dnd = !self.manual_focus_dnd;
        self.manual_focus_dnd
    }

    /// Explicitly sets user-initiated manual focus DND mode.
    pub fn set_manual_focus_dnd(&mut self, enabled: bool) {
        self.manual_focus_dnd = enabled;
    }

    /// Returns `true` when focus mode or an ongoing timed meeting should engage system DND.
    pub fn should_enable_focus_dnd(&self) -> bool {
        self.manual_focus_dnd || self.in_active_meeting
    }

    /// Pure evaluation of whether focus DND should be active for `events` at `now_unix_secs`.
    pub fn evaluate_focus_dnd(&self, events: &[CalendarEvent], now_unix_secs: i64) -> bool {
        self.manual_focus_dnd || has_active_timed_meeting(events, now_unix_secs)
    }

    /// Ensures natural-day rollover resets today's water logs when local date changes.
    /// Returns `true` if a new calendar day triggered a reset.
    pub fn ensure_day_rollover(&mut self, now_unix_secs: i64, tz_offset_secs: i32) -> bool {
        let day_key = local_day_index(now_unix_secs, tz_offset_secs);
        if self.tracked_day_key == Some(day_key) {
            return false;
        }
        let had_previous = self.tracked_day_key.is_some();
        self.tracked_day_key = Some(day_key);
        if had_previous {
            self.water_drank_ml = 0;
            self.water_records_today.clear();
            self.water_alert_pending = false;
            self.sedentary_alert_pending = false;
            self.eye_care_alert_pending = false;
            self.water_anchor_unix = Some(now_unix_secs);
            self.sedentary_anchor_unix = Some(now_unix_secs);
            self.eye_care_anchor_unix = Some(now_unix_secs);
            return true;
        }
        false
    }

    /// Logs a drink of water (`0` defaults to `config.water_cup_ml`) and resets the water timer.
    pub fn log_water(&mut self, amount_ml: u32, now_unix_secs: i64, tz_offset_secs: i32) -> u32 {
        self.ensure_day_rollover(now_unix_secs, tz_offset_secs);
        let cup = if amount_ml == 0 {
            self.config.water_cup_ml.max(50)
        } else {
            amount_ml
        };
        self.water_records_today.push(cup);
        self.water_drank_ml = self.water_drank_ml.saturating_add(cup);
        self.water_anchor_unix = Some(now_unix_secs);
        self.water_alert_pending = false;
        cup
    }

    /// Undoes the most recent water intake record today, returning the removed milliliters.
    pub fn undo_water(&mut self, now_unix_secs: i64, tz_offset_secs: i32) -> Option<u32> {
        self.ensure_day_rollover(now_unix_secs, tz_offset_secs);
        let removed = self.water_records_today.pop()?;
        self.water_drank_ml = self.water_drank_ml.saturating_sub(removed);
        Some(removed)
    }

    /// Acknowledges a health reminder banner and resets that category's countdown timer.
    pub fn ack_reminder(&mut self, kind: HealthKind, now_unix_secs: i64) {
        match kind {
            HealthKind::Water => {
                self.water_anchor_unix = Some(now_unix_secs);
                self.water_alert_pending = false;
            }
            HealthKind::Sedentary => {
                self.sedentary_anchor_unix = Some(now_unix_secs);
                self.sedentary_alert_pending = false;
            }
            HealthKind::EyeCare => {
                self.eye_care_anchor_unix = Some(now_unix_secs);
                self.eye_care_alert_pending = false;
            }
        }
    }

    /// Advances all health countdowns, checks natural-day rollover, updates active-meeting DND,
    /// and collects any due health or meeting-advance [`IslandAlertBanner`] items.
    pub fn tick(
        &mut self,
        now_unix_secs: i64,
        tz_offset_secs: i32,
        events: &[CalendarEvent],
    ) -> Vec<IslandAlertBanner> {
        self.ensure_day_rollover(now_unix_secs, tz_offset_secs);
        self.init_anchors_if_missing(now_unix_secs);
        self.in_active_meeting = has_active_timed_meeting(events, now_unix_secs);

        let mut alerts = self.scan_meeting_reminders(events, now_unix_secs);

        let local_hour = local_hour_of_day(now_unix_secs, tz_offset_secs);
        let in_active_window = is_in_active_hours(
            local_hour,
            self.config.active_start_hour,
            self.config.active_end_hour,
        );

        // Respect active hours and avoid interrupting live timed meetings with health nags.
        if in_active_window && !self.in_active_meeting {
            self.check_water_alert(now_unix_secs, &mut alerts);
            self.check_sedentary_alert(now_unix_secs, &mut alerts);
            self.check_eye_care_alert(now_unix_secs, &mut alerts);
        }

        alerts
    }

    /// Builds a read-only [`HealthState`] snapshot with live remaining countdown minutes.
    pub fn state(&self, now_unix_secs: i64) -> HealthState {
        HealthState {
            water_drank_ml: self.water_drank_ml,
            water_goal_ml: self.config.water_daily_goal_ml,
            water_cup_ml: self.config.water_cup_ml,
            water_records_today: self.water_records_today.clone(),
            next_water_mins: remaining_mins(
                self.config.water_enabled,
                self.water_anchor_unix,
                self.config.water_interval_mins,
                now_unix_secs,
            ),
            next_sedentary_mins: remaining_mins(
                self.config.sedentary_enabled,
                self.sedentary_anchor_unix,
                self.config.sedentary_interval_mins,
                now_unix_secs,
            ),
            next_eye_care_mins: remaining_mins(
                self.config.eye_care_enabled,
                self.eye_care_anchor_unix,
                self.config.eye_care_interval_mins,
                now_unix_secs,
            ),
            focus_dnd_active: self.should_enable_focus_dnd(),
        }
    }

    fn init_anchors_if_missing(&mut self, now_unix_secs: i64) {
        self.water_anchor_unix.get_or_insert(now_unix_secs);
        self.sedentary_anchor_unix.get_or_insert(now_unix_secs);
        self.eye_care_anchor_unix.get_or_insert(now_unix_secs);
    }

    fn check_water_alert(&mut self, now_unix_secs: i64, alerts: &mut Vec<IslandAlertBanner>) {
        self.water_alert_pending = false;
        if !self.config.water_enabled {
            return;
        }
        if self.config.water_daily_goal_ml > 0
            && self.water_drank_ml >= self.config.water_daily_goal_ml
        {
            return;
        }
        let interval_secs = i64::from(self.config.water_interval_mins.max(1)) * 60;
        let anchor = self.water_anchor_unix.unwrap_or(now_unix_secs);
        if now_unix_secs.saturating_sub(anchor) >= interval_secs {
            self.water_anchor_unix = Some(now_unix_secs);
            let cup = self.config.water_cup_ml.max(50);
            alerts.push(IslandAlertBanner {
                id: format!("health-water-{now_unix_secs}"),
                kind: IslandAlertKind::HealthReminder,
                title: "饮水提醒".to_owned(),
                body: format!(
                    "今日 {}/{} ml · 补充一杯吧",
                    self.water_drank_ml, self.config.water_daily_goal_ml
                ),
                action_label: Some(format!("喝水 +{cup}ml")),
                action_payload: Some(format!("health:water:{cup}")),
                ttl_secs: 25,
            });
        }
    }

    fn check_sedentary_alert(&mut self, now_unix_secs: i64, alerts: &mut Vec<IslandAlertBanner>) {
        self.sedentary_alert_pending = false;
        if !self.config.sedentary_enabled {
            return;
        }
        let interval_mins = self.config.sedentary_interval_mins.max(1);
        let interval_secs = i64::from(interval_mins) * 60;
        let anchor = self.sedentary_anchor_unix.unwrap_or(now_unix_secs);
        if now_unix_secs.saturating_sub(anchor) >= interval_secs {
            self.sedentary_anchor_unix = Some(now_unix_secs);
            alerts.push(IslandAlertBanner {
                id: format!("health-sedentary-{now_unix_secs}"),
                kind: IslandAlertKind::HealthReminder,
                title: "久坐提醒".to_owned(),
                body: format!("已专注 {interval_mins} 分钟 · 起身活动一下"),
                action_label: Some("已活动".to_owned()),
                action_payload: Some("health:ack:sedentary".to_owned()),
                ttl_secs: 25,
            });
        }
    }

    fn check_eye_care_alert(&mut self, now_unix_secs: i64, alerts: &mut Vec<IslandAlertBanner>) {
        self.eye_care_alert_pending = false;
        if !self.config.eye_care_enabled {
            return;
        }
        let interval_mins = self.config.eye_care_interval_mins.max(1);
        let interval_secs = i64::from(interval_mins) * 60;
        let anchor = self.eye_care_anchor_unix.unwrap_or(now_unix_secs);
        if now_unix_secs.saturating_sub(anchor) >= interval_secs {
            self.eye_care_anchor_unix = Some(now_unix_secs);
            alerts.push(IslandAlertBanner {
                id: format!("health-eyecare-{now_unix_secs}"),
                kind: IslandAlertKind::HealthReminder,
                title: "护眼 20-20-20".to_owned(),
                body: format!("用眼已满 {interval_mins} 分钟 · 远眺 20 秒"),
                action_label: Some("已远眺".to_owned()),
                action_payload: Some("health:ack:eye_care".to_owned()),
                ttl_secs: 25,
            });
        }
    }

    /// Scans timed meetings within `remind_before_mins` ahead of `now_unix_secs`.
    /// All-day and ignored events are strictly silent (never trigger midnight popups).
    pub fn scan_meeting_reminders(
        &mut self,
        events: &[CalendarEvent],
        now_unix_secs: i64,
    ) -> Vec<IslandAlertBanner> {
        let lead_secs = i64::from(self.remind_before_mins.max(1)) * 60;
        let mut out = Vec::new();
        for ev in events {
            if ev.all_day || ev.ignored {
                continue;
            }
            let delta = ev.start_unix_secs - now_unix_secs;
            if delta <= 0 || delta > lead_secs {
                continue;
            }
            let fire_key = format!("{}@{}", ev.dedup_key, ev.start_unix_secs);
            if self.fired_meeting_keys.contains(&fire_key) {
                continue;
            }
            if self.fired_meeting_keys.len() >= MAX_FIRED_MEETING_CACHE {
                self.fired_meeting_keys.clear();
            }
            self.fired_meeting_keys.insert(fire_key);
            let mins_left = (delta as u64).div_ceil(60).max(1);
            let https_meeting_url = ev
                .meeting_url
                .as_deref()
                .map(str::trim)
                .filter(|u| {
                    u.len() > 8
                        && u.get(..8)
                            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
                })
                .map(|u| format!("https://{}", &u[8..]));
            let body = if !ev.location.trim().is_empty() {
                ev.location.clone()
            } else if let Some(url) = &https_meeting_url {
                url.clone()
            } else if let Some(url) = &ev.meeting_url {
                url.trim().to_owned()
            } else {
                ev.source_label.clone()
            };
            out.push(IslandAlertBanner {
                id: format!("meeting-remind-{}-{}", ev.id, ev.start_unix_secs),
                kind: IslandAlertKind::MeetingReminder,
                title: format!("{mins_left} 分钟后开始：{}", ev.title),
                body,
                action_label: https_meeting_url.as_ref().map(|_| "立即入会".to_owned()),
                action_payload: https_meeting_url,
                ttl_secs: 30,
            });
        }
        out
    }
}

/// Returns `true` if any non-all-day, non-ignored event is currently in progress.
pub fn has_active_timed_meeting(events: &[CalendarEvent], now_unix_secs: i64) -> bool {
    events.iter().any(|ev| {
        !ev.all_day
            && !ev.ignored
            && ev.start_unix_secs <= now_unix_secs
            && now_unix_secs < ev.end_unix_secs
    })
}

/// Extracts local hour (`0..=23`) for `unix_secs` under `tz_offset_secs`.
pub fn local_hour_of_day(unix_secs: i64, tz_offset_secs: i32) -> u8 {
    let secs_in_day = (unix_secs + i64::from(tz_offset_secs)).rem_euclid(86_400);
    (secs_in_day / 3600) as u8
}

/// Checks whether `local_hour` (`0..=23`) falls inside `[start_hour, end_hour)`.
pub fn is_in_active_hours(local_hour: u8, start_hour: u8, end_hour: u8) -> bool {
    let h = local_hour % 24;
    let s = start_hour % 24;
    let e = end_hour % 24;
    if s == e {
        return true;
    }
    if s < e {
        h >= s && h < e
    } else {
        h >= s || h < e
    }
}

fn remaining_mins(enabled: bool, anchor: Option<i64>, interval_mins: u32, now_unix_secs: i64) -> u32 {
    if !enabled {
        return 0;
    }
    let Some(start) = anchor else {
        return interval_mins;
    };
    let interval_secs = i64::from(interval_mins.max(1)) * 60;
    let elapsed = now_unix_secs.saturating_sub(start).max(0);
    let rem = interval_secs.saturating_sub(elapsed);
    if rem <= 0 {
        0
    } else {
        (rem as u64).div_ceil(60) as u32
    }
}

#[cfg(test)]
mod health_repeat_tests {
    use super::*;

    #[test]
    fn health_reminders_repeat_on_schedule_without_ack_and_work_all_day_when_unbounded() {
        let mut engine = HealthEngine::new(HealthReminderConfig {
            water_enabled: true,
            water_daily_goal_ml: 2000,
            water_cup_ml: 250,
            water_interval_mins: 60,
            active_start_hour: 0,
            active_end_hour: 0,
            sedentary_enabled: true,
            sedentary_interval_mins: 45,
            eye_care_enabled: true,
            eye_care_interval_mins: 20,
        });
        let tz = 8 * 3600;
        // 22:38 CST (late night, outside legacy 9..22 window)
        let t0 = 1_766_414_280;
        assert!(engine.tick(t0, tz, &[]).is_empty());

        let a1 = engine.tick(t0 + 20 * 60, tz, &[]);
        assert_eq!(a1.len(), 1);
        assert_eq!(a1[0].kind, IslandAlertKind::HealthReminder);
        assert!(a1[0].id.starts_with("health-eyecare-"));

        // Even without manual ack, countdown restarts cleanly at 20m and fires again at +40m.
        assert_eq!(engine.state(t0 + 20 * 60).next_eye_care_mins, 20);
        let a2 = engine.tick(t0 + 40 * 60, tz, &[]);
        assert_eq!(a2.len(), 1);
        assert!(a2[0].id.starts_with("health-eyecare-"));

        // Legacy persisted `*_alert_pending: true` never blocks subsequent reminders.
        engine.sedentary_alert_pending = true;
        let a3 = engine.tick(t0 + 45 * 60, tz, &[]);
        assert!(a3.iter().any(|a| a.id.starts_with("health-sedentary-")));
    }

    #[test]
    fn disabling_health_reminders_suppresses_alerts_and_reenabling_starts_fresh_countdown() {
        let mut engine = HealthEngine::new(HealthReminderConfig {
            water_enabled: true,
            water_daily_goal_ml: 2000,
            water_cup_ml: 250,
            water_interval_mins: 60,
            active_start_hour: 0,
            active_end_hour: 0,
            sedentary_enabled: true,
            sedentary_interval_mins: 45,
            eye_care_enabled: true,
            eye_care_interval_mins: 20,
        });
        let tz = 8 * 3600;
        let t0 = 1_766_414_280;
        assert!(engine.tick(t0, tz, &[]).is_empty());

        // Turn all health reminders off -> long elapsed time must emit zero health alerts.
        let mut disabled = engine.config.clone();
        disabled.water_enabled = false;
        disabled.sedentary_enabled = false;
        disabled.eye_care_enabled = false;
        engine.set_config(disabled.clone());
        assert!(engine.tick(t0 + 180 * 60, tz, &[]).is_empty());

        // Re-enable -> anchors reset, so immediate tick starts fresh without stale overdue blast.
        let mut reenabled = disabled;
        reenabled.water_enabled = true;
        reenabled.sedentary_enabled = true;
        reenabled.eye_care_enabled = true;
        engine.set_config(reenabled);
        let t1 = t0 + 180 * 60;
        assert!(engine.tick(t1, tz, &[]).is_empty());
        assert_eq!(engine.state(t1).next_sedentary_mins, 45);
        assert_eq!(engine.state(t1).next_eye_care_mins, 20);
    }
}

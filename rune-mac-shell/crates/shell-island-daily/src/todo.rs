//! Local persistent repeating todo manager with cross-day/weekly auto-revival
//! and one-shot due reminder scanning.

use serde::{Deserialize, Serialize};
use shell_island_core::{IslandAlertBanner, IslandAlertKind, TodoItem, TodoRepeatRule};
use time::{OffsetDateTime, UtcOffset};
use uuid::Uuid;

/// Internal persisted record pairing a contract [`TodoItem`] with lifecycle tracking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoRecord {
    pub item: TodoItem,
    /// Local calendar day index (days since Unix epoch in local timezone) when last completed.
    #[serde(default)]
    pub last_completed_day: Option<i64>,
    /// Last `remind_at_unix_secs` timestamp that already emitted an alert banner.
    #[serde(default)]
    pub reminder_fired_at: Option<i64>,
}

/// Persistent collection of local/synced repeating todos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoStore {
    #[serde(default)]
    records: Vec<TodoRecord>,
}

impl TodoStore {
    /// Creates an empty todo store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a new todo item and returns its contract representation.
    pub fn add(
        &mut self,
        title: String,
        repeat: TodoRepeatRule,
        remind_at_unix_secs: Option<i64>,
        source_tag: impl Into<String>,
    ) -> TodoItem {
        let item = TodoItem {
            id: Uuid::new_v4().to_string(),
            title: title.trim().to_owned(),
            completed: false,
            repeat,
            remind_at_unix_secs,
            source_tag: source_tag.into(),
        };
        self.records.push(TodoRecord {
            item: item.clone(),
            last_completed_day: None,
            reminder_fired_at: None,
        });
        item
    }

    /// Toggles completion state for the todo matching `id`.
    pub fn toggle(&mut self, id: &str, now_unix_secs: i64, tz_offset_secs: i32) -> bool {
        let Some(rec) = self.records.iter_mut().find(|r| r.item.id == id) else {
            return false;
        };
        let next = !rec.item.completed;
        rec.item.completed = next;
        if next {
            rec.last_completed_day = Some(local_day_index(now_unix_secs, tz_offset_secs));
        } else {
            rec.last_completed_day = None;
        }
        true
    }

    /// Explicitly marks a todo as completed or incomplete.
    pub fn set_completed(
        &mut self,
        id: &str,
        completed: bool,
        now_unix_secs: i64,
        tz_offset_secs: i32,
    ) -> bool {
        let Some(rec) = self.records.iter_mut().find(|r| r.item.id == id) else {
            return false;
        };
        rec.item.completed = completed;
        rec.last_completed_day = completed.then(|| local_day_index(now_unix_secs, tz_offset_secs));
        true
    }

    /// Deletes a todo by `id`, returning `true` when an entry was removed.
    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.records.len();
        self.records.retain(|r| r.item.id != id);
        self.records.len() != before
    }

    /// Automatically revives completed repeating todos when the local calendar crosses into
    /// their next scheduled cycle (`Daily` or `WeeklyMask(u8)`). Returns the count revived.
    pub fn rollover(&mut self, now_unix_secs: i64, tz_offset_secs: i32) -> usize {
        let today = local_day_index(now_unix_secs, tz_offset_secs);
        let mut revived = 0usize;
        for rec in &mut self.records {
            if !rec.item.completed {
                continue;
            }
            let Some(done_day) = rec.last_completed_day else {
                continue;
            };
            if should_revive(rec.item.repeat, done_day, today) {
                rec.item.completed = false;
                rec.last_completed_day = None;
                revived += 1;
            }
        }
        revived
    }

    /// Scans incomplete todos for one-shot reminders due at or before `now_unix_secs`,
    /// returning newly triggered [`IslandAlertBanner`] items without duplicating past alerts.
    pub fn scan_due_reminders(&mut self, now_unix_secs: i64) -> Vec<IslandAlertBanner> {
        let mut alerts = Vec::new();
        for rec in &mut self.records {
            if rec.item.completed {
                continue;
            }
            let Some(due_at) = rec.item.remind_at_unix_secs else {
                continue;
            };
            if due_at <= now_unix_secs && rec.reminder_fired_at != Some(due_at) {
                rec.reminder_fired_at = Some(due_at);
                alerts.push(IslandAlertBanner {
                    id: format!("todo-remind-{}-{due_at}", rec.item.id),
                    kind: IslandAlertKind::Info,
                    title: "待办到期提醒".to_owned(),
                    body: rec.item.title.clone(),
                    action_label: Some("标记完成".to_owned()),
                    action_payload: Some(format!("todo:complete:{}", rec.item.id)),
                    ttl_secs: 20,
                });
            }
        }
        alerts
    }

    /// Returns a UI-ordered snapshot of todos (incomplete items first, completed items after).
    pub fn items(&self) -> Vec<TodoItem> {
        self.items_sorted(0)
    }

    /// Returns todos ordered by `sort_mode`:
    /// - `0`: original insertion order (incomplete first, then completed)
    /// - `1`: reminder time ascending (`Some(ts)` before `None`, incomplete first)
    pub fn items_sorted(&self, sort_mode: u8) -> Vec<TodoItem> {
        let mut indexed: Vec<(usize, TodoItem)> = self
            .records
            .iter()
            .enumerate()
            .map(|(idx, r)| (idx, r.item.clone()))
            .collect();
        if sort_mode == 1 {
            indexed.sort_by(|(idx_a, a), (idx_b, b)| {
                a.completed
                    .cmp(&b.completed)
                    .then_with(|| a.remind_at_unix_secs.is_none().cmp(&b.remind_at_unix_secs.is_none()))
                    .then_with(|| a.remind_at_unix_secs.cmp(&b.remind_at_unix_secs))
                    .then_with(|| idx_a.cmp(idx_b))
            });
        } else {
            indexed.sort_by(|(idx_a, a), (idx_b, b)| {
                a.completed.cmp(&b.completed).then_with(|| idx_a.cmp(idx_b))
            });
        }
        indexed.into_iter().map(|(_, item)| item).collect()
    }

    /// Returns total number of stored todos.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Returns `true` when there are no stored todos.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// Computes local day index (`floor((unix + tz_offset) / 86400)`).
pub fn local_day_index(unix_secs: i64, tz_offset_secs: i32) -> i64 {
    (unix_secs + i64::from(tz_offset_secs)).div_euclid(86_400)
}

/// Converts a local day index back to weekday bit (`bit 0 = Mon .. bit 6 = Sun`).
pub fn weekday_bit_for_day_index(day_index: i64) -> u8 {
    // 1970-01-01 (day_index 0) was Thursday (offset 3 from Monday).
    let monday_zero = (day_index + 3).rem_euclid(7) as u8;
    1u8 << monday_zero
}

/// Returns the weekday bit (`bit 0 = Mon .. bit 6 = Sun`) for a Unix timestamp in `tz_offset_secs`.
pub fn weekday_bit_for_timestamp(unix_secs: i64, tz_offset_secs: i32) -> u8 {
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    if let Ok(dt) = OffsetDateTime::from_unix_timestamp(unix_secs) {
        let local = dt.to_offset(offset);
        return 1u8 << local.weekday().number_days_from_monday();
    }
    weekday_bit_for_day_index(local_day_index(unix_secs, tz_offset_secs))
}

fn should_revive(rule: TodoRepeatRule, done_day: i64, today: i64) -> bool {
    if today <= done_day {
        return false;
    }
    match rule {
        TodoRepeatRule::Once => false,
        TodoRepeatRule::Daily => true,
        TodoRepeatRule::WeeklyMask(mask) => {
            if mask == 0 {
                return false;
            }
            let span = (today - done_day).min(7);
            (1..=span).any(|step| (mask & weekday_bit_for_day_index(done_day + step)) != 0)
        }
    }
}

//! Calendar event deduplication, cross-source merging (remote CalDAV/EAS + Mail `.ics`),
//! and multi-day Gregorian calendar projection.

use std::collections::{BTreeSet, HashMap};

use shell_island_core::{CalendarEvent, CalendarProviderKind};
use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

use crate::lunar::days_in_gregorian_month;

const DAY_SECS: i64 = 86_400;

/// Builds a normalized deduplication key shared across remote calendars and formal mail `.ics` invites.
pub fn build_dedup_key(uid: Option<&str>, title: &str, start_unix_secs: i64) -> String {
    let minute_bucket = start_unix_secs.div_euclid(60);
    let norm_title = normalize_event_title(title);
    if !norm_title.is_empty() {
        return format!("{norm_title}|{minute_bucket}");
    }
    let clean_uid = uid.unwrap_or("event").trim().to_ascii_lowercase();
    format!("uid:{clean_uid}|{minute_bucket}")
}

fn normalize_event_title(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let trimmed = strip_invite_prefix(s);
        if trimmed.len() == s.len() {
            break;
        }
        s = trimmed.trim_start();
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn strip_invite_prefix(s: &str) -> &str {
    const PREFIXES: [&str; 10] = [
        "invitation:",
        "updated invitation:",
        "re:",
        "fwd:",
        "fw:",
        "邀请:",
        "邀请：",
        "会议邀请:",
        "会议邀请：",
        "日程邀请：",
    ];
    let lower = s.to_ascii_lowercase();
    for pref in PREFIXES {
        if lower.starts_with(pref)
            && let Some(rest) = s.get(pref.len()..)
        {
            return rest;
        }
    }
    s
}

const fn source_priority(source: CalendarProviderKind) -> u8 {
    match source {
        CalendarProviderKind::Feishu
        | CalendarProviderKind::DingTalk
        | CalendarProviderKind::WeCom
        | CalendarProviderKind::ICloud
        | CalendarProviderKind::CalDav
        | CalendarProviderKind::ExchangeActiveSync => 30,
        CalendarProviderKind::Local => 25,
        CalendarProviderKind::IcsImport => 20,
        CalendarProviderKind::MailInvite => 10,
    }
}

/// Merges and deduplicates events sharing the same `dedup_key`, enriching missing
/// `meeting_url`/`location` fields from duplicate copies (e.g. remote CalDAV + Mail `.ics`).
pub fn merge_and_dedup_events(events: Vec<CalendarEvent>) -> Vec<CalendarEvent> {
    let mut by_key: HashMap<String, CalendarEvent> = HashMap::new();
    for mut incoming in events {
        if incoming.dedup_key.is_empty() {
            incoming.dedup_key =
                build_dedup_key(Some(&incoming.id), &incoming.title, incoming.start_unix_secs);
        }
        match by_key.get_mut(&incoming.dedup_key) {
            None => {
                by_key.insert(incoming.dedup_key.clone(), incoming);
            }
            Some(existing) => merge_pair(existing, incoming),
        }
    }
    let mut out: Vec<CalendarEvent> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        a.start_unix_secs
            .cmp(&b.start_unix_secs)
            .then_with(|| b.all_day.cmp(&a.all_day))
            .then_with(|| a.title.cmp(&b.title))
    });
    out
}

fn merge_pair(existing: &mut CalendarEvent, incoming: CalendarEvent) {
    let incoming_preferred = source_priority(incoming.source) > source_priority(existing.source);
    let merged_ignored = existing.ignored || incoming.ignored;
    let merged_url = existing.meeting_url.clone().or(incoming.meeting_url.clone());
    let merged_loc = if !existing.location.trim().is_empty() {
        existing.location.clone()
    } else {
        incoming.location.clone()
    };
    if incoming_preferred {
        *existing = incoming;
    }
    existing.ignored = merged_ignored;
    if existing.meeting_url.is_none() {
        existing.meeting_url = merged_url;
    }
    if existing.location.trim().is_empty() {
        existing.location = merged_loc;
    }
}

/// Returns `true` when `ev` overlaps the local Gregorian day `(year, month, day)`.
/// Multi-day events project onto every covered day; exclusive midnight endings do not spill over.
pub fn event_covers_day(
    ev: &CalendarEvent,
    year: i32,
    month: u8,
    day: u8,
    tz_offset_secs: i32,
) -> bool {
    let Some((day_start, day_end)) = local_day_bounds(year, month, day, tz_offset_secs) else {
        return false;
    };
    if ev.end_unix_secs <= ev.start_unix_secs {
        return ev.start_unix_secs >= day_start && ev.start_unix_secs < day_end;
    }
    ev.start_unix_secs < day_end && ev.end_unix_secs > day_start
}

/// Filters and returns all non-ignored events covering `(year, month, day)` in display order.
pub fn events_for_day(
    events: &[CalendarEvent],
    year: i32,
    month: u8,
    day: u8,
    tz_offset_secs: i32,
) -> Vec<CalendarEvent> {
    let mut out: Vec<CalendarEvent> = events
        .iter()
        .filter(|ev| !ev.ignored && event_covers_day(ev, year, month, day, tz_offset_secs))
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        b.all_day
            .cmp(&a.all_day)
            .then_with(|| a.start_unix_secs.cmp(&b.start_unix_secs))
            .then_with(|| a.title.cmp(&b.title))
    });
    out
}

/// Returns sorted day numbers (`1..=31`) in `(year, month)` that contain at least one event.
pub fn days_with_events_in_month(
    events: &[CalendarEvent],
    year: i32,
    month: u8,
    tz_offset_secs: i32,
) -> Vec<u8> {
    let max_day = days_in_gregorian_month(year, month);
    let mut days = BTreeSet::new();
    for day in 1..=max_day {
        if events
            .iter()
            .any(|ev| !ev.ignored && event_covers_day(ev, year, month, day, tz_offset_secs))
        {
            days.insert(day);
        }
    }
    days.into_iter().collect()
}

fn local_day_bounds(year: i32, month: u8, day: u8, tz_offset_secs: i32) -> Option<(i64, i64)> {
    let m = Month::try_from(month).ok()?;
    let date = Date::from_calendar_date(year, m, day).ok()?;
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    let start = PrimitiveDateTime::new(date, Time::MIDNIGHT)
        .assume_offset(offset)
        .unix_timestamp();
    Some((start, start + DAY_SECS))
}

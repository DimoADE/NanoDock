//! RFC 5545 `.ics` (iCalendar) parser, basic `DAILY`/`WEEKLY` `RRULE` expander,
//! conference URL extractor (Tencent Meeting / Feishu / Zoom / DingTalk),
//! multi-day calendar projection, and cross-source deduplication & merge.

use shell_island_core::{CalendarEvent, CalendarProviderKind};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

pub use crate::projection::{
    build_dedup_key, days_with_events_in_month, event_covers_day, events_for_day,
    merge_and_dedup_events,
};

const MAX_RRULE_OCCURRENCES: usize = 180;
const DEFAULT_TIMED_DURATION_SECS: i64 = 3600;
const DAY_SECS: i64 = 86_400;

/// Options controlling `.ics` event attribution, timezone fallback, and recurrence expansion.
#[derive(Debug, Clone)]
pub struct IcsParseOptions {
    pub source: CalendarProviderKind,
    pub source_label: String,
    pub accent_rgb: [u8; 3],
    pub default_tz_offset_secs: i32,
    pub window_start_unix_secs: i64,
    pub window_end_unix_secs: i64,
}

impl IcsParseOptions {
    /// Builds default parse options covering `[now - 31d, now + 93d]`.
    pub fn for_source(
        source: CalendarProviderKind,
        source_label: impl Into<String>,
        default_tz_offset_secs: i32,
        now_unix_secs: i64,
    ) -> Self {
        Self {
            source,
            source_label: source_label.into(),
            accent_rgb: default_accent_rgb(source),
            default_tz_offset_secs,
            window_start_unix_secs: now_unix_secs - 31 * DAY_SECS,
            window_end_unix_secs: now_unix_secs + 93 * DAY_SECS,
        }
    }
}

/// Default accent color associated with each [`CalendarProviderKind`].
pub const fn default_accent_rgb(source: CalendarProviderKind) -> [u8; 3] {
    match source {
        CalendarProviderKind::Local => [96, 165, 250],
        CalendarProviderKind::Feishu => [51, 112, 255],
        CalendarProviderKind::DingTalk => [0, 137, 255],
        CalendarProviderKind::WeCom => [43, 122, 240],
        CalendarProviderKind::ICloud => [255, 149, 0],
        CalendarProviderKind::CalDav => [168, 85, 247],
        CalendarProviderKind::ExchangeActiveSync => [0, 120, 212],
        CalendarProviderKind::MailInvite => [52, 211, 153],
        CalendarProviderKind::IcsImport => [244, 114, 182],
    }
}

#[derive(Debug, Default)]
struct RawVEvent {
    uid: String,
    summary: String,
    location: String,
    description: String,
    url: String,
    conference: String,
    dtstart: Option<(i64, bool)>,
    dtend: Option<(i64, bool)>,
    duration_secs: Option<i64>,
    rrule: Option<String>,
    exdates: Vec<i64>,
    cancelled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RRuleFreq {
    Daily,
    Weekly,
}

#[derive(Debug, Clone)]
struct ParsedRRule {
    freq: RRuleFreq,
    interval: u32,
    count: Option<usize>,
    until_unix: Option<i64>,
    /// Bitmask of weekdays (`bit 0 = Mon .. bit 6 = Sun`); `0` means use `DTSTART`'s weekday.
    byday_mask: u8,
}

/// Unfolds RFC 5545 folded lines (`CRLF` or `LF` followed by a single space or horizontal tab).
pub fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(cont) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(prev) = lines.last_mut() {
                prev.push_str(cont);
            } else {
                lines.push(cont.to_owned());
            }
        } else {
            lines.push(line.to_owned());
        }
    }
    lines
}

/// Unescapes RFC 5545 `TEXT` escape sequences (`\\`, `\,`, `\;`, `\n`, `\N`).
pub fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Parses all `VEVENT` entries from raw RFC 5545 `.ics` text, expanding basic `RRULE` rules.
pub fn parse_ics_events(raw_ics: &str, opts: &IcsParseOptions) -> Vec<CalendarEvent> {
    let lines = unfold_ics_lines(raw_ics);
    let mut events = Vec::new();
    let mut current: Option<RawVEvent> = None;
    let mut nested_depth = 0usize;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            current = Some(RawVEvent::default());
            nested_depth = 0;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if let Some(ev) = current.take() {
                expand_raw_event(ev, opts, &mut events);
            }
            nested_depth = 0;
            continue;
        }
        let Some(ev) = current.as_mut() else {
            continue;
        };
        if trimmed
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("BEGIN:"))
        {
            nested_depth += 1;
            continue;
        }
        if trimmed
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("END:"))
        {
            nested_depth = nested_depth.saturating_sub(1);
            continue;
        }
        // Ignore nested components such as VALARM so their SUMMARY/DESCRIPTION do not overwrite.
        if nested_depth > 0 {
            continue;
        }
        apply_ics_property(ev, trimmed, opts.default_tz_offset_secs);
    }

    merge_and_dedup_events(events)
}

fn apply_ics_property(ev: &mut RawVEvent, line: &str, default_tz_offset_secs: i32) {
    let Some((prop_part, value)) = line.split_once(':') else {
        return;
    };
    let (name_raw, params) = prop_part.split_once(';').unwrap_or((prop_part, ""));
    let name = name_raw.trim().to_ascii_uppercase();
    match name.as_str() {
        "UID" => ev.uid = value.trim().to_owned(),
        "SUMMARY" => ev.summary = unescape_ics_text(value.trim()),
        "LOCATION" => ev.location = unescape_ics_text(value.trim()),
        "DESCRIPTION" => ev.description = unescape_ics_text(value.trim()),
        "URL" => ev.url = value.trim().to_owned(),
        "X-GOOGLE-CONFERENCE" => ev.conference = value.trim().to_owned(),
        "DTSTART" => ev.dtstart = parse_ics_datetime(value, params, default_tz_offset_secs),
        "DTEND" => ev.dtend = parse_ics_datetime(value, params, default_tz_offset_secs),
        "DURATION" => ev.duration_secs = parse_ics_duration(value),
        "RRULE" => ev.rrule = Some(value.trim().to_owned()),
        "EXDATE" => {
            for part in value.split(',') {
                if let Some((ts, _)) = parse_ics_datetime(part, params, default_tz_offset_secs) {
                    ev.exdates.push(ts);
                }
            }
        }
        "STATUS" if value.trim().eq_ignore_ascii_case("CANCELLED") => {
            ev.cancelled = true;
        }
        _ => {}
    }
}

fn expand_raw_event(ev: RawVEvent, opts: &IcsParseOptions, out: &mut Vec<CalendarEvent>) {
    if ev.cancelled {
        return;
    }
    let Some((start_secs, all_day)) = ev.dtstart else {
        return;
    };
    let duration_secs = match ev.dtend {
        Some((end_secs, _)) if end_secs > start_secs => end_secs - start_secs,
        _ => match ev.duration_secs {
            Some(dur) if dur > 0 => dur,
            _ if all_day => DAY_SECS,
            _ => DEFAULT_TIMED_DURATION_SECS,
        },
    };
    let title = if ev.summary.trim().is_empty() {
        "未命名日程".to_owned()
    } else {
        ev.summary.trim().to_owned()
    };
    let meeting_url = extract_meeting_url(&ev.conference)
        .or_else(|| extract_meeting_url(&ev.url))
        .or_else(|| extract_meeting_url(&ev.location))
        .or_else(|| extract_meeting_url(&ev.description));
    let uid_opt = (!ev.uid.is_empty()).then_some(ev.uid.as_str());

    let starts = match ev.rrule.as_deref().and_then(|r| parse_rrule(r, opts.default_tz_offset_secs)) {
        Some(rule) => expand_rrule_starts(
            start_secs,
            &rule,
            opts.default_tz_offset_secs,
            opts.window_start_unix_secs,
            opts.window_end_unix_secs,
        ),
        None => vec![start_secs],
    };

    for (idx, occ_start) in starts.into_iter().enumerate() {
        if ev.exdates.iter().any(|ex| (*ex - occ_start).abs() < 60) {
            continue;
        }
        let occ_end = occ_start.saturating_add(duration_secs);
        let dedup_key = build_dedup_key(uid_opt, &title, occ_start);
        let base_id = uid_opt.unwrap_or(&dedup_key);
        let id = if idx == 0 {
            base_id.to_owned()
        } else {
            format!("{base_id}#{occ_start}")
        };
        out.push(CalendarEvent {
            id,
            dedup_key,
            source: opts.source,
            source_label: opts.source_label.clone(),
            title: title.clone(),
            location: ev.location.clone(),
            start_unix_secs: occ_start,
            end_unix_secs: occ_end,
            all_day,
            accent_rgb: opts.accent_rgb,
            meeting_url: meeting_url.clone(),
            ignored: false,
        });
    }
}

/// Parses an RFC 5545 datetime (`YYYYMMDD`, `YYYYMMDDTHHMMSS`, `YYYYMMDDTHHMMSSZ`) or
/// ISO-8601 datetime (`YYYY-MM-DDTHH:MM:SSZ`), returning `(unix_secs, is_all_day)`.
pub fn parse_ics_datetime(
    raw_value: &str,
    params: &str,
    default_tz_offset_secs: i32,
) -> Option<(i64, bool)> {
    let trimmed = raw_value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let compact: String = trimmed
        .chars()
        .filter(|&c| c != '-' && c != ':')
        .collect();
    let is_date_param = params.to_ascii_uppercase().contains("VALUE=DATE")
        && !params.to_ascii_uppercase().contains("VALUE=DATE-TIME");

    let offset_secs = if compact.ends_with('Z') || compact.ends_with('z') {
        0
    } else if let Some(tzid) = extract_tzid_param(params) {
        tzid_to_offset_secs(tzid).unwrap_or(default_tz_offset_secs)
    } else {
        default_tz_offset_secs
    };
    let clean = compact.trim_end_matches(['Z', 'z']);

    if clean.len() == 8 || is_date_param {
        let date = parse_yyyymmdd(clean.get(..8)?)?;
        let offset = UtcOffset::from_whole_seconds(default_tz_offset_secs).unwrap_or(UtcOffset::UTC);
        let ts = PrimitiveDateTime::new(date, Time::MIDNIGHT)
            .assume_offset(offset)
            .unix_timestamp();
        return Some((ts, true));
    }

    let (date_part, time_part) = clean.split_once('T').or_else(|| clean.split_once('t'))?;
    let date = parse_yyyymmdd(date_part)?;
    let time_clean = time_part.split('.').next().unwrap_or(time_part);
    if time_clean.len() < 6 {
        return None;
    }
    let hour: u8 = time_clean.get(0..2)?.parse().ok()?;
    let min: u8 = time_clean.get(2..4)?.parse().ok()?;
    let sec: u8 = time_clean.get(4..6)?.parse().ok()?;
    let tod = Time::from_hms(hour, min, sec).ok()?;
    let offset = UtcOffset::from_whole_seconds(offset_secs).unwrap_or(UtcOffset::UTC);
    let ts = PrimitiveDateTime::new(date, tod)
        .assume_offset(offset)
        .unix_timestamp();
    Some((ts, false))
}

fn parse_yyyymmdd(s: &str) -> Option<Date> {
    if s.len() != 8 {
        return None;
    }
    let year: i32 = s.get(0..4)?.parse().ok()?;
    let month_num: u8 = s.get(4..6)?.parse().ok()?;
    let day: u8 = s.get(6..8)?.parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn extract_tzid_param(params: &str) -> Option<&str> {
    for part in params.split(';') {
        if let Some((k, v)) = part.split_once('=')
            && k.trim().eq_ignore_ascii_case("TZID")
        {
            return Some(v.trim().trim_matches('"'));
        }
    }
    None
}

fn tzid_to_offset_secs(tzid: &str) -> Option<i32> {
    let lower = tzid.trim().to_ascii_lowercase();
    match lower.as_str() {
        "utc" | "etc/utc" | "gmt" | "europe/london" => Some(0),
        "asia/shanghai"
        | "asia/chongqing"
        | "asia/hong_kong"
        | "asia/taipei"
        | "asia/singapore"
        | "china standard time"
        | "utc+8"
        | "gmt+8" => Some(8 * 3600),
        "asia/tokyo" | "asia/seoul" | "tokyo standard time" => Some(9 * 3600),
        "europe/berlin" | "europe/paris" | "central european time" => Some(3600),
        "america/new_york" | "eastern standard time" => Some(-5 * 3600),
        "america/los_angeles" | "pacific standard time" => Some(-8 * 3600),
        _ => None,
    }
}

fn parse_ics_duration(raw: &str) -> Option<i64> {
    let s = raw.trim().to_ascii_uppercase();
    let rest = s.strip_prefix('P')?;
    let mut total = 0i64;
    let mut num = 0i64;
    let mut in_time = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            num = num.saturating_mul(10).saturating_add(i64::from(ch as u8 - b'0'));
            continue;
        }
        match ch {
            'T' => in_time = true,
            'W' => total = total.saturating_add(num.saturating_mul(7 * DAY_SECS)),
            'D' => total = total.saturating_add(num.saturating_mul(DAY_SECS)),
            'H' if in_time => total = total.saturating_add(num.saturating_mul(3600)),
            'M' if in_time => total = total.saturating_add(num.saturating_mul(60)),
            'S' if in_time => total = total.saturating_add(num),
            _ => return None,
        }
        num = 0;
    }
    (total > 0).then_some(total)
}

fn parse_rrule(raw: &str, default_tz_offset_secs: i32) -> Option<ParsedRRule> {
    let mut freq = None;
    let mut interval = 1u32;
    let mut count = None;
    let mut until_unix = None;
    let mut byday_mask = 0u8;

    for part in raw.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match v.trim().to_ascii_uppercase().as_str() {
                    "DAILY" => Some(RRuleFreq::Daily),
                    "WEEKLY" => Some(RRuleFreq::Weekly),
                    _ => None,
                };
            }
            "INTERVAL" => {
                if let Ok(n) = v.trim().parse::<u32>() {
                    interval = n.max(1);
                }
            }
            "COUNT" => {
                if let Ok(n) = v.trim().parse::<usize>() {
                    count = Some(n.min(MAX_RRULE_OCCURRENCES));
                }
            }
            "UNTIL" => {
                if let Some((ts, all_day)) = parse_ics_datetime(v, "", default_tz_offset_secs) {
                    until_unix = Some(if all_day { ts + DAY_SECS - 1 } else { ts });
                }
            }
            "BYDAY" => {
                for code in v.split(',') {
                    byday_mask |= parse_ics_weekday_bit(code);
                }
            }
            _ => {}
        }
    }

    Some(ParsedRRule {
        freq: freq?,
        interval,
        count,
        until_unix,
        byday_mask,
    })
}

fn parse_ics_weekday_bit(code: &str) -> u8 {
    let upper = code.trim().to_ascii_uppercase();
    let suffix = upper
        .get(upper.len().saturating_sub(2)..)
        .unwrap_or(upper.as_str());
    match suffix {
        "MO" => 1 << 0,
        "TU" => 1 << 1,
        "WE" => 1 << 2,
        "TH" => 1 << 3,
        "FR" => 1 << 4,
        "SA" => 1 << 5,
        "SU" => 1 << 6,
        _ => 0,
    }
}

fn expand_rrule_starts(
    dtstart: i64,
    rule: &ParsedRRule,
    tz_offset_secs: i32,
    window_start: i64,
    window_end: i64,
) -> Vec<i64> {
    let hard_end = rule.until_unix.map_or(window_end, |u| u.min(window_end));
    let max_count = rule.count.unwrap_or(MAX_RRULE_OCCURRENCES);
    let mut out = Vec::new();
    let mut emitted_total = 0usize;

    match rule.freq {
        RRuleFreq::Daily => {
            let step = i64::from(rule.interval) * DAY_SECS;
            let mut cur = dtstart;
            while cur <= hard_end && emitted_total < max_count && out.len() < MAX_RRULE_OCCURRENCES
            {
                emitted_total += 1;
                if cur >= window_start - DAY_SECS {
                    out.push(cur);
                }
                cur = cur.saturating_add(step);
            }
        }
        RRuleFreq::Weekly => {
            let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
            let start_wd = OffsetDateTime::from_unix_timestamp(dtstart)
                .map(|dt| dt.to_offset(offset).weekday().number_days_from_monday())
                .unwrap_or(0);
            let mask = if rule.byday_mask == 0 {
                1u8 << start_wd
            } else {
                rule.byday_mask
            };
            let week_base = dtstart - i64::from(start_wd) * DAY_SECS;
            let mut week_idx = 0i64;
            while emitted_total < max_count && out.len() < MAX_RRULE_OCCURRENCES {
                let week_start = week_base.saturating_add(week_idx * i64::from(rule.interval) * 7 * DAY_SECS);
                if week_start > hard_end + 7 * DAY_SECS {
                    break;
                }
                for wd in 0u8..7 {
                    if (mask & (1u8 << wd)) == 0 {
                        continue;
                    }
                    let ts = week_start.saturating_add(i64::from(wd) * DAY_SECS);
                    if ts < dtstart {
                        continue;
                    }
                    if ts > hard_end || emitted_total >= max_count {
                        return out;
                    }
                    emitted_total += 1;
                    if ts >= window_start - DAY_SECS {
                        out.push(ts);
                    }
                }
                week_idx += 1;
                if week_idx > 260 {
                    break;
                }
            }
        }
    }
    out
}

/// Extracts the first supported online meeting URL (Tencent Meeting, Feishu/Lark, Zoom,
/// DingTalk, Teams, Google Meet) from free-form event text.
pub fn extract_meeting_url(text: &str) -> Option<String> {
    const HOSTS: [&str; 12] = [
        "meeting.tencent.com",
        "wemeet.qq.com",
        "vc.feishu.cn",
        "meetings.feishu.cn",
        "vc.larksuite.com",
        "meetings.larksuite.com",
        "zoom.us/",
        "zoom.com.cn/",
        "meeting.dingtalk.com",
        "n.dingtalk.com",
        "teams.microsoft.com/l/meetup-join",
        "meet.google.com/",
    ];

    let mut cursor = text;
    while let Some(pos) = cursor.find("https://").or_else(|| cursor.find("http://")) {
        let rest = &cursor[pos..];
        let end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '，' | '。' | '；')
            })
            .unwrap_or(rest.len());
        let candidate = rest[..end].trim_end_matches(['.', ',', ';', ')']);
        let lower = candidate.to_ascii_lowercase();
        if HOSTS.iter().any(|h| lower.contains(h)) {
            return Some(candidate.to_owned());
        }
        cursor = &rest[end.max(1)..];
    }
    None
}

//! Formal `.ics` (`text/calendar`) `VEVENT` parser and [`CalendarEvent`] converter.

use shell_island_core::{CalendarEvent, CalendarProviderKind};
use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

use crate::html_sanitize::{find_first_https_url, starts_with_ignore_ascii_case};

const MAIL_INVITE_ACCENT_RGB: [u8; 3] = [59, 130, 246];

/// Structured calendar invitation extracted from a `text/calendar` / `.ics` part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsInvite {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub start_unix_secs: i64,
    pub end_unix_secs: i64,
    pub all_day: bool,
    pub meeting_url: Option<String>,
}

impl IcsInvite {
    /// Converts the extracted invitation into a deduplicatable [`CalendarEvent`].
    pub fn to_calendar_event(
        &self,
        mail_id: &str,
        source_label: &str,
        ignored: bool,
    ) -> CalendarEvent {
        let uid_key = if self.uid.is_empty() {
            format!("{mail_id}:{}", self.start_unix_secs)
        } else {
            self.uid.clone()
        };
        CalendarEvent {
            id: format!("mail-invite:{mail_id}:{uid_key}"),
            dedup_key: format!("ics:{uid_key}"),
            source: CalendarProviderKind::MailInvite,
            source_label: if source_label.trim().is_empty() {
                "邮件邀请".to_owned()
            } else {
                source_label.trim().to_owned()
            },
            title: if self.summary.is_empty() {
                "会议邀请".to_owned()
            } else {
                self.summary.clone()
            },
            location: self.location.clone(),
            start_unix_secs: self.start_unix_secs,
            end_unix_secs: self.end_unix_secs,
            all_day: self.all_day,
            accent_rgb: MAIL_INVITE_ACCENT_RGB,
            meeting_url: self.meeting_url.clone(),
            ignored,
        }
    }
}

/// Parses formal `VEVENT` calendar invites from an `.ics` payload.
pub fn parse_ics_invites(ics_text: &str) -> Vec<IcsInvite> {
    let unfolded = unfold_ics_lines(ics_text);
    let mut invites = Vec::new();
    let mut in_event = false;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut location = String::new();
    let mut description = String::new();
    let mut url_prop = Option::<String>::None;
    let mut start: Option<(i64, bool)> = None;
    let mut end: Option<i64> = None;

    for line in unfolded {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            uid.clear();
            summary.clear();
            location.clear();
            description.clear();
            url_prop = None;
            start = None;
            end = None;
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if in_event
                && let Some((start_ts, all_day)) = start
            {
                let end_ts = end.unwrap_or_else(|| start_ts + if all_day { 86_400 } else { 3_600 });
                let meeting_url = url_prop
                    .take()
                    .filter(|u| starts_with_ignore_ascii_case(u, "https://"))
                    .or_else(|| find_first_https_url(&location))
                    .or_else(|| find_first_https_url(&description));
                invites.push(IcsInvite {
                    uid: uid.clone(),
                    summary: summary.clone(),
                    location: location.clone(),
                    start_unix_secs: start_ts,
                    end_unix_secs: end_ts.max(start_ts),
                    all_day,
                    meeting_url,
                });
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once(':') else {
            continue;
        };
        let (prop_name, params) = lhs.split_once(';').unwrap_or((lhs, ""));
        match prop_name.to_ascii_uppercase().as_str() {
            "UID" => uid = rhs.trim().to_owned(),
            "SUMMARY" => summary = unescape_ics_text(rhs.trim()),
            "LOCATION" => location = unescape_ics_text(rhs.trim()),
            "DESCRIPTION" => description = unescape_ics_text(rhs.trim()),
            "URL" => url_prop = Some(rhs.trim().to_owned()),
            "DTSTART" => start = parse_ics_datetime(rhs.trim(), params),
            "DTEND" => end = parse_ics_datetime(rhs.trim(), params).map(|(ts, _)| ts),
            _ => {}
        }
    }
    invites
}

fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t'))
            && let Some(prev) = lines.last_mut()
        {
            prev.push_str(rest);
        } else {
            lines.push(line.to_owned());
        }
    }
    lines
}

fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_ics_datetime(value: &str, params: &str) -> Option<(i64, bool)> {
    let is_date_only = value.len() == 8 || params.to_ascii_uppercase().contains("VALUE=DATE");
    if is_date_only && value.len() >= 8 {
        let date = parse_yyyymmdd(&value[..8])?;
        let dt = PrimitiveDateTime::new(date, Time::MIDNIGHT).assume_utc();
        return Some((dt.unix_timestamp(), true));
    }
    if value.len() < 15 || !value.is_ascii() || value.as_bytes()[8] != b'T' {
        return None;
    }
    let date = parse_yyyymmdd(&value[..8])?;
    let hour: u8 = value[9..11].parse().ok()?;
    let min: u8 = value[11..13].parse().ok()?;
    let sec: u8 = value[13..15].parse().ok()?;
    let time_val = Time::from_hms(hour, min, sec).ok()?;
    let offset = if value.ends_with('Z') {
        UtcOffset::UTC
    } else if is_china_tzid(params) {
        UtcOffset::from_hms(8, 0, 0).unwrap_or(UtcOffset::UTC)
    } else {
        UtcOffset::UTC
    };
    let dt = PrimitiveDateTime::new(date, time_val).assume_offset(offset);
    Some((dt.unix_timestamp(), false))
}

fn parse_yyyymmdd(s: &str) -> Option<Date> {
    if !s.is_ascii() || s.len() != 8 {
        return None;
    }
    let year: i32 = s[0..4].parse().ok()?;
    let month_u8: u8 = s[4..6].parse().ok()?;
    let day: u8 = s[6..8].parse().ok()?;
    let month = Month::try_from(month_u8).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn is_china_tzid(params: &str) -> bool {
    let lower = params.to_ascii_lowercase();
    lower.contains("shanghai")
        || lower.contains("beijing")
        || lower.contains("chongqing")
        || lower.contains("hong_kong")
        || lower.contains("taipei")
        || lower.contains("china standard time")
}

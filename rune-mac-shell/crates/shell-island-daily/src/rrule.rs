//! RFC 5545 `RRULE` parser and expander supporting `DAILY`, `WEEKLY`, `MONTHLY`, and `YEARLY`
//! frequencies with `INTERVAL`, `COUNT`, `UNTIL`, `BYDAY`, `BYMONTHDAY`, `BYMONTH`, and `BYSETPOS`.

use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

use crate::ics::parse_ics_datetime;
use crate::lunar::days_in_gregorian_month;

const MAX_RRULE_OCCURRENCES: usize = 240;
const DAY_SECS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RRuleFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ByDaySpec {
    pub(crate) ordinal: Option<i8>,
    pub(crate) weekday: u8,
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedRRule {
    pub(crate) freq: RRuleFreq,
    pub(crate) interval: u32,
    pub(crate) count: Option<usize>,
    pub(crate) until_unix: Option<i64>,
    pub(crate) byday: Vec<ByDaySpec>,
    pub(crate) bymonthday: Vec<i8>,
    pub(crate) bymonth: Vec<u8>,
    pub(crate) bysetpos: Vec<i32>,
}

pub(crate) fn parse_rrule(raw: &str, default_tz_offset_secs: i32) -> Option<ParsedRRule> {
    let mut freq = None;
    let mut interval = 1u32;
    let mut count = None;
    let mut until_unix = None;
    let mut byday = Vec::new();
    let mut bymonthday = Vec::new();
    let mut bymonth = Vec::new();
    let mut bysetpos = Vec::new();

    for part in raw.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match v.trim().to_ascii_uppercase().as_str() {
                    "DAILY" => Some(RRuleFreq::Daily),
                    "WEEKLY" => Some(RRuleFreq::Weekly),
                    "MONTHLY" => Some(RRuleFreq::Monthly),
                    "YEARLY" => Some(RRuleFreq::Yearly),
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
                    if let Some(spec) = parse_byday_spec(code) {
                        byday.push(spec);
                    }
                }
            }
            "BYMONTHDAY" => {
                for raw_d in v.split(',') {
                    if let Ok(d) = raw_d.trim().parse::<i8>()
                        && d != 0
                        && (-31..=31).contains(&d)
                    {
                        bymonthday.push(d);
                    }
                }
            }
            "BYMONTH" => {
                for raw_m in v.split(',') {
                    if let Ok(m) = raw_m.trim().parse::<u8>()
                        && (1..=12).contains(&m)
                    {
                        bymonth.push(m);
                    }
                }
            }
            "BYSETPOS" => {
                for raw_p in v.split(',') {
                    if let Ok(p) = raw_p.trim().parse::<i32>()
                        && p != 0
                    {
                        bysetpos.push(p);
                    }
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
        byday,
        bymonthday,
        bymonth,
        bysetpos,
    })
}

fn parse_byday_spec(raw: &str) -> Option<ByDaySpec> {
    let upper = raw.trim().to_ascii_uppercase();
    if upper.len() < 2 {
        return None;
    }
    let split = upper.len() - 2;
    let ord_part = &upper[..split];
    let wd_part = &upper[split..];
    let weekday = match wd_part {
        "MO" => 0,
        "TU" => 1,
        "WE" => 2,
        "TH" => 3,
        "FR" => 4,
        "SA" => 5,
        "SU" => 6,
        _ => return None,
    };
    let ordinal = if ord_part.is_empty() {
        None
    } else {
        let parsed = ord_part.parse::<i8>().ok()?;
        if parsed == 0 || !(-5..=5).contains(&parsed) {
            return None;
        }
        Some(parsed)
    };
    Some(ByDaySpec { ordinal, weekday })
}

pub(crate) fn expand_rrule_starts(
    dtstart: i64,
    rule: &ParsedRRule,
    tz_offset_secs: i32,
    window_start: i64,
    window_end: i64,
) -> Vec<i64> {
    let hard_end = rule.until_unix.map_or(window_end, |u| u.min(window_end));
    let max_count = rule.count.unwrap_or(MAX_RRULE_OCCURRENCES);
    match rule.freq {
        RRuleFreq::Daily => expand_daily(dtstart, rule.interval, max_count, window_start, hard_end),
        RRuleFreq::Weekly => {
            expand_weekly(dtstart, rule, tz_offset_secs, max_count, window_start, hard_end)
        }
        RRuleFreq::Monthly => {
            expand_monthly(dtstart, rule, tz_offset_secs, max_count, window_start, hard_end)
        }
        RRuleFreq::Yearly => {
            expand_yearly(dtstart, rule, tz_offset_secs, max_count, window_start, hard_end)
        }
    }
}

fn expand_daily(
    dtstart: i64,
    interval: u32,
    max_count: usize,
    window_start: i64,
    hard_end: i64,
) -> Vec<i64> {
    let mut out = Vec::new();
    let mut emitted_total = 0usize;
    let step = i64::from(interval) * DAY_SECS;
    let mut cur = dtstart;
    while cur <= hard_end && emitted_total < max_count && out.len() < MAX_RRULE_OCCURRENCES {
        emitted_total += 1;
        if cur >= window_start - DAY_SECS {
            out.push(cur);
        }
        cur = cur.saturating_add(step);
    }
    out
}

fn expand_weekly(
    dtstart: i64,
    rule: &ParsedRRule,
    tz_offset_secs: i32,
    max_count: usize,
    window_start: i64,
    hard_end: i64,
) -> Vec<i64> {
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    let start_wd = OffsetDateTime::from_unix_timestamp(dtstart)
        .map(|dt| dt.to_offset(offset).weekday().number_days_from_monday())
        .unwrap_or(0);
    let mut mask = 0u8;
    for spec in &rule.byday {
        mask |= 1u8 << spec.weekday;
    }
    if mask == 0 {
        mask = 1u8 << start_wd;
    }
    let week_base = dtstart - i64::from(start_wd) * DAY_SECS;
    let mut out = Vec::new();
    let mut emitted_total = 0usize;
    let mut week_idx = 0i64;
    while emitted_total < max_count && out.len() < MAX_RRULE_OCCURRENCES {
        let week_start =
            week_base.saturating_add(week_idx * i64::from(rule.interval) * 7 * DAY_SECS);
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
    out
}

fn expand_monthly(
    dtstart: i64,
    rule: &ParsedRRule,
    tz_offset_secs: i32,
    max_count: usize,
    window_start: i64,
    hard_end: i64,
) -> Vec<i64> {
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    let Ok(start_dt) = OffsetDateTime::from_unix_timestamp(dtstart) else {
        return vec![dtstart];
    };
    let local_start = start_dt.to_offset(offset);
    let tod = local_start.time();
    let base_total_months = local_start.year() * 12 + (i32::from(u8::from(local_start.month())) - 1);
    let default_day = local_start.day();

    let mut out = Vec::new();
    let mut emitted_total = 0usize;
    for step in 0i32..600 {
        let total = base_total_months + step * (rule.interval as i32);
        let year = total.div_euclid(12);
        let month = (total.rem_euclid(12) + 1) as u8;
        let candidates = month_candidate_dates(year, month, default_day, rule);
        for date in candidates {
            let ts = PrimitiveDateTime::new(date, tod)
                .assume_offset(offset)
                .unix_timestamp();
            if ts < dtstart {
                continue;
            }
            if ts > hard_end || emitted_total >= max_count || out.len() >= MAX_RRULE_OCCURRENCES {
                return out;
            }
            emitted_total += 1;
            if ts >= window_start - DAY_SECS {
                out.push(ts);
            }
        }
        if let Ok(m_enum) = Month::try_from(month)
            && let Ok(first_day) = Date::from_calendar_date(year, m_enum, 1)
        {
            let first_ts = PrimitiveDateTime::new(first_day, Time::MIDNIGHT)
                .assume_offset(offset)
                .unix_timestamp();
            if first_ts > hard_end + 31 * DAY_SECS {
                break;
            }
        }
    }
    out
}

fn expand_yearly(
    dtstart: i64,
    rule: &ParsedRRule,
    tz_offset_secs: i32,
    max_count: usize,
    window_start: i64,
    hard_end: i64,
) -> Vec<i64> {
    let offset = UtcOffset::from_whole_seconds(tz_offset_secs).unwrap_or(UtcOffset::UTC);
    let Ok(start_dt) = OffsetDateTime::from_unix_timestamp(dtstart) else {
        return vec![dtstart];
    };
    let local_start = start_dt.to_offset(offset);
    let tod = local_start.time();
    let start_year = local_start.year();
    let default_month = u8::from(local_start.month());
    let default_day = local_start.day();
    let months: Vec<u8> = if rule.bymonth.is_empty() {
        vec![default_month]
    } else {
        let mut ms = rule.bymonth.clone();
        ms.sort_unstable();
        ms.dedup();
        ms
    };

    let mut out = Vec::new();
    let mut emitted_total = 0usize;
    for step in 0i32..120 {
        let year = start_year + step * (rule.interval as i32);
        let mut year_dates = Vec::new();
        for &month in &months {
            year_dates.extend(month_candidate_dates(year, month, default_day, rule));
        }
        year_dates.sort_unstable();
        year_dates.dedup();

        for date in year_dates {
            let ts = PrimitiveDateTime::new(date, tod)
                .assume_offset(offset)
                .unix_timestamp();
            if ts < dtstart {
                continue;
            }
            if ts > hard_end || emitted_total >= max_count || out.len() >= MAX_RRULE_OCCURRENCES {
                return out;
            }
            emitted_total += 1;
            if ts >= window_start - DAY_SECS {
                out.push(ts);
            }
        }
        if let Ok(jan1) = Date::from_calendar_date(year, Month::January, 1) {
            let jan1_ts = PrimitiveDateTime::new(jan1, Time::MIDNIGHT)
                .assume_offset(offset)
                .unix_timestamp();
            if jan1_ts > hard_end + 366 * DAY_SECS {
                break;
            }
        }
    }
    out
}

fn month_candidate_dates(year: i32, month: u8, default_day: u8, rule: &ParsedRRule) -> Vec<Date> {
    let Ok(m_enum) = Month::try_from(month) else {
        return Vec::new();
    };
    let max_day = days_in_gregorian_month(year, month);
    let mut dates = Vec::new();

    if !rule.byday.is_empty() {
        for spec in &rule.byday {
            let matching: Vec<Date> = (1..=max_day)
                .filter_map(|d| Date::from_calendar_date(year, m_enum, d).ok())
                .filter(|d| d.weekday().number_days_from_monday() == spec.weekday)
                .collect();
            match spec.ordinal {
                Some(ord) if ord > 0 => {
                    if let Some(&picked) = matching.get((ord - 1) as usize) {
                        dates.push(picked);
                    }
                }
                Some(ord) if ord < 0 => {
                    let back = (-ord) as usize;
                    if back <= matching.len() {
                        dates.push(matching[matching.len() - back]);
                    }
                }
                _ => dates.extend(matching),
            }
        }
        dates.sort_unstable();
        dates.dedup();
        if !rule.bysetpos.is_empty() {
            let mut filtered = Vec::new();
            for &pos in &rule.bysetpos {
                let idx = if pos > 0 {
                    (pos - 1) as usize
                } else {
                    let back = (-pos) as usize;
                    if back == 0 || back > dates.len() {
                        continue;
                    }
                    dates.len() - back
                };
                if let Some(&d) = dates.get(idx) {
                    filtered.push(d);
                }
            }
            filtered.sort_unstable();
            filtered.dedup();
            return filtered;
        }
        return dates;
    }

    if !rule.bymonthday.is_empty() {
        for &md in &rule.bymonthday {
            let day_opt = if md > 0 {
                let d = md as u8;
                (d <= max_day).then_some(d)
            } else {
                let target = i16::from(max_day) + 1 + i16::from(md);
                (target >= 1 && target <= i16::from(max_day)).then_some(target as u8)
            };
            if let Some(d) = day_opt
                && let Ok(date) = Date::from_calendar_date(year, m_enum, d)
            {
                dates.push(date);
            }
        }
        dates.sort_unstable();
        dates.dedup();
        return dates;
    }

    if default_day <= max_day
        && let Ok(date) = Date::from_calendar_date(year, m_enum, default_day)
    {
        dates.push(date);
    }
    dates
}

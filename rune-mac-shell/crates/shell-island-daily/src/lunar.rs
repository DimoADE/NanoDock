//! Pure-Rust Chinese lunar calendar, 24 solar terms, and traditional festival calculator
//! covering Gregorian years 2020–2035 (with 2019 lunar year anchor for early January 2020).

use shell_island_core::LunarInfo;
use time::{Date, Month};

/// Minimum supported Gregorian year for full lunar + solar-term lookup.
pub const LUNAR_MIN_YEAR: i32 = 2020;
/// Maximum supported Gregorian year for full lunar + solar-term lookup.
pub const LUNAR_MAX_YEAR: i32 = 2035;

/// Structured Chinese lunar date returned by [`gregorian_to_lunar_date`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LunarDate {
    pub lunar_year: i32,
    pub lunar_month: u8,
    pub lunar_day: u8,
    pub is_leap: bool,
    pub month_days: u8,
}

#[derive(Debug, Clone, Copy)]
struct LunarYearSpec {
    year: i32,
    cny_month: u8,
    cny_day: u8,
    /// 0 = no leap month, 1..=12 = leap month immediately following regular month `leap_month`.
    leap_month: u8,
    /// Bit `i` (0-indexed in lunar year's 12 or 13 sequential months) = 1 if 30 days, 0 if 29 days.
    month_bits: u16,
}

impl LunarYearSpec {
    const fn month_count(self) -> usize {
        if self.leap_month == 0 { 12 } else { 13 }
    }

    const fn month_days_at(self, idx: usize) -> u8 {
        if ((self.month_bits >> idx) & 1) != 0 {
            30
        } else {
            29
        }
    }

    const fn total_days(self) -> i64 {
        let mut total = 0i64;
        let mut i = 0;
        let count = self.month_count();
        while i < count {
            total += self.month_days_at(i) as i64;
            i += 1;
        }
        total
    }

    /// Maps sequential month index `idx` (0..month_count) to `(lunar_month 1..=12, is_leap)`.
    const fn decode_month(self, idx: usize) -> (u8, bool) {
        if self.leap_month == 0 {
            return ((idx + 1) as u8, false);
        }
        let leap_idx = self.leap_month as usize;
        if idx < leap_idx {
            ((idx + 1) as u8, false)
        } else if idx == leap_idx {
            (self.leap_month, true)
        } else {
            (idx as u8, false)
        }
    }
}

/// Encodes an array of sequential lunar month lengths (29 or 30) into a bitmask.
const fn pack_months(lens: &[u8]) -> u16 {
    let mut bits = 0u16;
    let mut i = 0;
    while i < lens.len() {
        if lens[i] == 30 {
            bits |= 1u16 << i;
        }
        i += 1;
    }
    bits
}

/// Verified Chinese lunisolar year specifications for 2019–2035 (Purple Mountain / HKO tables).
const LUNAR_YEARS: [LunarYearSpec; 17] = [
    LunarYearSpec {
        year: 2019,
        cny_month: 2,
        cny_day: 5,
        leap_month: 0,
        month_bits: pack_months(&[30, 29, 30, 29, 30, 29, 29, 30, 29, 29, 30, 30]),
    },
    LunarYearSpec {
        year: 2020,
        cny_month: 1,
        cny_day: 25,
        leap_month: 4,
        month_bits: pack_months(&[29, 30, 30, 30, 29, 30, 29, 29, 30, 29, 30, 29, 30]),
    },
    LunarYearSpec {
        year: 2021,
        cny_month: 2,
        cny_day: 12,
        leap_month: 0,
        month_bits: pack_months(&[29, 30, 30, 29, 30, 29, 30, 29, 30, 29, 30, 29]),
    },
    LunarYearSpec {
        year: 2022,
        cny_month: 2,
        cny_day: 1,
        leap_month: 0,
        month_bits: pack_months(&[30, 29, 30, 29, 30, 30, 29, 30, 29, 30, 29, 30]),
    },
    LunarYearSpec {
        year: 2023,
        cny_month: 1,
        cny_day: 22,
        leap_month: 2,
        month_bits: pack_months(&[29, 30, 29, 29, 30, 30, 29, 30, 30, 29, 30, 29, 30]),
    },
    LunarYearSpec {
        year: 2024,
        cny_month: 2,
        cny_day: 10,
        leap_month: 0,
        month_bits: pack_months(&[29, 30, 29, 29, 30, 29, 30, 30, 29, 30, 30, 29]),
    },
    LunarYearSpec {
        year: 2025,
        cny_month: 1,
        cny_day: 29,
        leap_month: 6,
        month_bits: pack_months(&[30, 29, 30, 29, 29, 30, 29, 30, 29, 30, 30, 30, 29]),
    },
    LunarYearSpec {
        year: 2026,
        cny_month: 2,
        cny_day: 17,
        leap_month: 0,
        month_bits: pack_months(&[30, 29, 30, 29, 29, 30, 29, 29, 30, 30, 30, 29]),
    },
    LunarYearSpec {
        year: 2027,
        cny_month: 2,
        cny_day: 6,
        leap_month: 0,
        month_bits: pack_months(&[30, 30, 29, 30, 29, 29, 30, 29, 29, 30, 30, 29]),
    },
    LunarYearSpec {
        year: 2028,
        cny_month: 1,
        cny_day: 26,
        leap_month: 5,
        month_bits: pack_months(&[30, 30, 30, 29, 30, 29, 29, 30, 29, 29, 30, 30, 29]),
    },
    LunarYearSpec {
        year: 2029,
        cny_month: 2,
        cny_day: 13,
        leap_month: 0,
        month_bits: pack_months(&[30, 30, 29, 30, 29, 30, 29, 30, 29, 29, 30, 30]),
    },
    LunarYearSpec {
        year: 2030,
        cny_month: 2,
        cny_day: 3,
        leap_month: 0,
        month_bits: pack_months(&[29, 30, 29, 30, 30, 29, 30, 29, 30, 29, 30, 29]),
    },
    LunarYearSpec {
        year: 2031,
        cny_month: 1,
        cny_day: 23,
        leap_month: 3,
        month_bits: pack_months(&[29, 30, 30, 29, 30, 29, 30, 30, 29, 30, 29, 30, 29]),
    },
    LunarYearSpec {
        year: 2032,
        cny_month: 2,
        cny_day: 11,
        leap_month: 0,
        month_bits: pack_months(&[30, 29, 29, 30, 29, 30, 30, 29, 30, 30, 29, 30]),
    },
    LunarYearSpec {
        year: 2033,
        cny_month: 1,
        cny_day: 31,
        leap_month: 11,
        month_bits: pack_months(&[29, 30, 29, 29, 30, 29, 30, 29, 30, 30, 30, 29, 30]),
    },
    LunarYearSpec {
        year: 2034,
        cny_month: 2,
        cny_day: 19,
        leap_month: 0,
        month_bits: pack_months(&[29, 30, 29, 29, 30, 29, 30, 29, 30, 30, 29, 30]),
    },
    LunarYearSpec {
        year: 2035,
        cny_month: 2,
        cny_day: 8,
        leap_month: 0,
        month_bits: pack_months(&[30, 29, 30, 29, 29, 30, 29, 29, 30, 30, 29, 30]),
    },
];

/// Canonical names of the 24 solar terms, 2 per Gregorian month (Jan..Dec).
pub const SOLAR_TERM_NAMES: [&str; 24] = [
    "小寒", "大寒", "立春", "雨水", "惊蛰", "春分", "清明", "谷雨", "立夏", "小满", "芒种",
    "夏至", "小暑", "大暑", "立秋", "处暑", "白露", "秋分", "寒露", "霜降", "立冬", "小雪",
    "大雪", "冬至",
];

/// Exact UTC+8 day-of-month table for the 24 solar terms across Gregorian years 2020–2035.
const SOLAR_TERM_DAYS_2020_2035: [[u8; 24]; 16] = [
    [6, 20, 4, 19, 5, 20, 4, 19, 5, 20, 5, 21, 6, 22, 7, 22, 7, 22, 8, 23, 7, 22, 7, 21],
    [5, 20, 3, 18, 5, 20, 4, 20, 5, 21, 5, 21, 7, 22, 7, 23, 7, 23, 8, 23, 7, 22, 7, 21],
    [5, 20, 4, 19, 5, 20, 5, 20, 5, 21, 6, 21, 7, 23, 7, 23, 7, 23, 8, 23, 7, 22, 7, 22],
    [5, 20, 4, 19, 6, 21, 5, 20, 6, 21, 6, 21, 7, 23, 8, 23, 8, 23, 8, 24, 8, 22, 7, 22],
    [6, 20, 4, 19, 5, 20, 4, 19, 5, 20, 5, 21, 6, 22, 7, 22, 7, 22, 8, 23, 7, 22, 6, 21],
    [5, 20, 3, 18, 5, 20, 4, 20, 5, 21, 5, 21, 7, 22, 7, 23, 7, 23, 8, 23, 7, 22, 7, 21],
    [5, 20, 4, 18, 5, 20, 5, 20, 5, 21, 5, 21, 7, 23, 7, 23, 7, 23, 8, 23, 7, 22, 7, 22],
    [5, 20, 4, 19, 6, 21, 5, 20, 6, 21, 6, 21, 7, 23, 8, 23, 8, 23, 8, 23, 7, 22, 7, 22],
    [6, 20, 4, 19, 5, 20, 4, 19, 5, 20, 5, 21, 6, 22, 7, 22, 7, 22, 8, 23, 7, 22, 6, 21],
    [5, 20, 3, 18, 5, 20, 4, 20, 5, 21, 5, 21, 7, 22, 7, 23, 7, 23, 8, 23, 7, 22, 7, 21],
    [5, 20, 4, 18, 5, 20, 5, 20, 5, 21, 5, 21, 7, 23, 7, 23, 7, 23, 8, 23, 7, 22, 7, 22],
    [5, 20, 4, 19, 6, 21, 5, 20, 6, 21, 6, 21, 7, 23, 8, 23, 8, 23, 8, 23, 7, 22, 7, 22],
    [6, 20, 4, 19, 5, 20, 4, 19, 5, 20, 5, 21, 6, 22, 7, 22, 7, 22, 8, 23, 7, 22, 6, 21],
    [5, 20, 3, 18, 5, 20, 4, 20, 5, 21, 5, 21, 7, 22, 7, 23, 7, 23, 8, 23, 7, 22, 7, 21],
    [5, 20, 4, 18, 5, 20, 5, 20, 5, 21, 5, 21, 7, 23, 7, 23, 7, 23, 8, 23, 7, 22, 7, 22],
    [5, 20, 4, 19, 6, 21, 5, 20, 5, 21, 6, 21, 7, 23, 7, 23, 8, 23, 8, 23, 7, 22, 7, 22],
];

const LUNAR_MONTH_NAMES: [&str; 12] = [
    "正月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "冬月", "腊月",
];

const LUNAR_DAY_NAMES: [&str; 30] = [
    "初一", "初二", "初三", "初四", "初五", "初六", "初七", "初八", "初九", "初十",
    "十一", "十二", "十三", "十四", "十五", "十六", "十七", "十八", "十九", "二十",
    "廿一", "廿二", "廿三", "廿四", "廿五", "廿六", "廿七", "廿八", "廿九", "三十",
];

fn make_date(year: i32, month: u8, day: u8) -> Option<Date> {
    let m = Month::try_from(month).ok()?;
    Date::from_calendar_date(year, m, day).ok()
}

fn cny_date(spec: LunarYearSpec) -> Option<Date> {
    make_date(spec.year, spec.cny_month, spec.cny_day)
}

/// Converts a Gregorian `(year, month, day)` in 2020–2035 into a structured [`LunarDate`].
pub fn gregorian_to_lunar_date(year: i32, month: u8, day: u8) -> Option<LunarDate> {
    if !(LUNAR_MIN_YEAR..=LUNAR_MAX_YEAR).contains(&year) {
        return None;
    }
    let target = make_date(year, month, day)?;
    let target_jd = target.to_julian_day() as i64;

    // Pick the lunar year whose Chinese New Year is on or before `target`.
    let spec_idx = (year - 2019) as usize;
    let chosen_idx = if target_jd >= cny_date(LUNAR_YEARS[spec_idx])?.to_julian_day() as i64 {
        spec_idx
    } else {
        spec_idx.checked_sub(1)?
    };
    let spec = LUNAR_YEARS[chosen_idx];
    let mut offset = target_jd - cny_date(spec)?.to_julian_day() as i64;
    if offset < 0 || offset >= spec.total_days() {
        return None;
    }

    let count = spec.month_count();
    for idx in 0..count {
        let len = spec.month_days_at(idx) as i64;
        if offset < len {
            let (lunar_month, is_leap) = spec.decode_month(idx);
            return Some(LunarDate {
                lunar_year: spec.year,
                lunar_month,
                lunar_day: (offset + 1) as u8,
                is_leap,
                month_days: len as u8,
            });
        }
        offset -= len;
    }
    None
}

/// Looks up the 24 solar term name (if any) for Gregorian `(year, month, day)` in 2020–2035.
pub fn solar_term_for_date(year: i32, month: u8, day: u8) -> Option<&'static str> {
    if !(LUNAR_MIN_YEAR..=LUNAR_MAX_YEAR).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let row = &SOLAR_TERM_DAYS_2020_2035[(year - LUNAR_MIN_YEAR) as usize];
    let first_idx = ((month - 1) as usize) * 2;
    let second_idx = first_idx + 1;
    if row[first_idx] == day {
        Some(SOLAR_TERM_NAMES[first_idx])
    } else if row[second_idx] == day {
        Some(SOLAR_TERM_NAMES[second_idx])
    } else {
        None
    }
}

/// Formats a [`LunarDate`] into Chinese text such as `"冬月十四"` or `"闰四月初一"`.
pub fn format_lunar_month_day(date: LunarDate) -> String {
    let month_idx = (date.lunar_month.saturating_sub(1) as usize).min(11);
    let day_idx = (date.lunar_day.saturating_sub(1) as usize).min(29);
    let prefix = if date.is_leap { "闰" } else { "" };
    format!(
        "{prefix}{}{}",
        LUNAR_MONTH_NAMES[month_idx], LUNAR_DAY_NAMES[day_idx]
    )
}

fn lunar_festival(date: LunarDate) -> Option<&'static str> {
    if date.is_leap {
        return None;
    }
    if date.lunar_month == 12 && date.lunar_day == date.month_days {
        return Some("除夕");
    }
    match (date.lunar_month, date.lunar_day) {
        (1, 1) => Some("春节"),
        (1, 15) => Some("元宵"),
        (2, 2) => Some("龙抬头"),
        (5, 5) => Some("端午"),
        (7, 7) => Some("七夕"),
        (7, 15) => Some("中元"),
        (8, 15) => Some("中秋"),
        (9, 9) => Some("重阳"),
        (12, 8) => Some("腊八"),
        (12, 23) => Some("小年"),
        _ => None,
    }
}

fn gregorian_festival(month: u8, day: u8) -> Option<&'static str> {
    match (month, day) {
        (1, 1) => Some("元旦"),
        (5, 1) => Some("劳动节"),
        (6, 1) => Some("儿童节"),
        (10, 1) => Some("国庆节"),
        _ => None,
    }
}

/// Converts a Gregorian `(year, month, day)` into [`LunarInfo`] with lunar text,
/// solar term (二十四节气), and traditional/public festival label.
pub fn gregorian_to_lunar(year: i32, month: u8, day: u8) -> LunarInfo {
    let solar_term = solar_term_for_date(year, month, day).map(str::to_owned);
    let Some(ld) = gregorian_to_lunar_date(year, month, day) else {
        return LunarInfo {
            month_day_text: String::new(),
            solar_term,
            festival: gregorian_festival(month, day).map(str::to_owned),
        };
    };
    let festival = lunar_festival(ld)
        .or_else(|| gregorian_festival(month, day))
        .map(str::to_owned);
    LunarInfo {
        month_day_text: format_lunar_month_day(ld),
        solar_term,
        festival,
    }
}

/// Compact summary label for the island top bar: prefers festival, then solar term, then lunar text.
pub fn lunar_short_label(year: i32, month: u8, day: u8) -> String {
    let info = gregorian_to_lunar(year, month, day);
    if let Some(fest) = info.festival {
        return fest;
    }
    if let Some(term) = info.solar_term {
        return term;
    }
    info.month_day_text
}

/// Returns the number of days in a Gregorian `(year, month)`.
pub fn days_in_gregorian_month(year: i32, month: u8) -> u8 {
    let Ok(m) = Month::try_from(month) else {
        return 30;
    };
    m.length(year)
}

#[cfg(test)]
pub(crate) fn verify_lunar_table_continuity() -> bool {
    for pair in LUNAR_YEARS.windows(2) {
        let Some(d0) = cny_date(pair[0]) else {
            return false;
        };
        let Some(d1) = cny_date(pair[1]) else {
            return false;
        };
        let diff = (d1.to_julian_day() - d0.to_julian_day()) as i64;
        if diff != pair[0].total_days() {
            return false;
        }
    }
    true
}

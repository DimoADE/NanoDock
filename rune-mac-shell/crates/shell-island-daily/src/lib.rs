#![forbid(unsafe_code)]
//! Decoupled Calendar (Feishu/DingTalk/WeCom/CalDAV/EAS/ICS), Repeating Todos,
//! and Health Rhythm (Water/Sedentary/Eye-Care) service crate for NanoIsland.

pub mod caldav;
pub mod health;
pub mod ics;
pub mod lunar;
pub mod projection;
pub mod service;
pub mod todo;

#[cfg(test)]
mod tests;

pub use caldav::{
    CalendarAccountConfig, CalendarAuthKind, CalendarProviderGuide, CalendarSyncClient,
    CalendarSyncOutcome, all_provider_guides, build_auth_header, build_caldav_report_xml,
    normalize_calendar_url, parse_caldav_multistatus_xml, parse_eas_calendar_xml, provider_guide,
};
pub use health::{
    HealthEngine, has_active_timed_meeting, is_in_active_hours, local_hour_of_day,
};
pub use ics::{
    IcsParseOptions, build_dedup_key, days_with_events_in_month, default_accent_rgb,
    event_covers_day, events_for_day, extract_meeting_url, merge_and_dedup_events,
    parse_ics_datetime, parse_ics_events, unescape_ics_text, unfold_ics_lines,
};
pub use lunar::{
    LUNAR_MAX_YEAR, LUNAR_MIN_YEAR, LunarDate, SOLAR_TERM_NAMES, days_in_gregorian_month,
    format_lunar_month_day, gregorian_to_lunar, gregorian_to_lunar_date, lunar_short_label,
    solar_term_for_date,
};
pub use service::DailyService;
pub use todo::{TodoRecord, TodoStore, local_day_index, weekday_bit_for_day_index};

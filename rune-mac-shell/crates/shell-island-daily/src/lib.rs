#![deny(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Decoupled Calendar (Feishu/DingTalk/WeCom/CalDAV/EAS/ICS), Repeating Todos,
//! and Health Rhythm (Water/Sedentary/Eye-Care) service crate for NanoIsland.

mod daily_store;
mod rrule;

pub mod caldav;
pub mod caldav_discovery;
pub mod digest;
pub mod eas_wbxml;
pub mod health;
pub mod ics;
pub mod lunar;
pub mod meeting_link;
pub mod projection;
pub mod service;
pub mod todo;
pub mod vault;
pub mod wbxml;

#[cfg(test)]
mod tests;

pub use caldav::{
    CalendarAccountConfig, CalendarAuthKind, CalendarProviderGuide, CalendarSyncClient,
    CalendarSyncOutcome, all_provider_guides, build_auth_header, build_caldav_report_xml,
    normalize_calendar_url, parse_caldav_multistatus_xml, parse_eas_calendar_xml, provider_guide,
};
pub use caldav_discovery::{build_caldav_multiget_xml, fetch_caldav_account};
pub use digest::{DigestChallenge, DigestError, offers_basic, parse_digest_challenge};
pub use eas_wbxml::{
    PAGE_AIRSYNC, PAGE_AIRSYNC_BASE, PAGE_CALENDAR, PAGE_FOLDER_HIERARCHY, PAGE_PROVISION,
    WbxmlNode, decode_wbxml, eas_item_to_vevent_ics, encode_wbxml, fetch_eas_calendar,
    resolve_eas_endpoint,
};
pub use health::{
    HealthEngine, has_active_timed_meeting, is_in_active_hours, local_hour_of_day,
};
pub use ics::{
    IcsParseOptions, build_dedup_key, days_with_events_in_month, default_accent_rgb,
    event_covers_day, events_for_day, extract_meeting_url, is_supported_meeting_url,
    merge_and_dedup_events, parse_ics_datetime, parse_ics_events, unescape_ics_text,
    unfold_ics_lines,
};
pub use lunar::{
    LUNAR_MAX_YEAR, LUNAR_MIN_YEAR, LunarDate, SOLAR_TERM_NAMES, days_in_gregorian_month,
    format_lunar_month_day, gregorian_to_lunar, gregorian_to_lunar_date, lunar_short_label,
    solar_term_for_date,
};
pub use service::DailyService;
pub use todo::{TodoRecord, TodoStore, local_day_index, weekday_bit_for_day_index};
pub use vault::{
    CalendarSecretVault, MemoryCalendarVault, VAULT_TARGET_PREFIX, WindowsCalendarVault,
    credential_target_name,
};

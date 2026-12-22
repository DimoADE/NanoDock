//! Comprehensive unit tests for `shell-island-daily`:
//! lunar/solar-term lookup, RFC 5545 ICS parsing + RRULE + cross-day projection + dedup,
//! CalDAV/EAS XML parsing, repeating todo auto-revival + reminders, health rhythm + DND,
//! and end-to-end `DailyService` actions & persistence.

use std::fs;

use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyAction, HealthKind, HealthReminderConfig,
    IslandAction, IslandAlertKind, IslandModuleId, IslandServiceProvider, TodoRepeatRule,
};
use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

use crate::caldav::{
    CalendarAuthKind, all_provider_guides, build_auth_header, build_caldav_report_xml,
    normalize_calendar_url, parse_caldav_multistatus_xml, parse_eas_calendar_xml, provider_guide,
};
use crate::health::HealthEngine;
use crate::ics::{
    IcsParseOptions, days_with_events_in_month, events_for_day, extract_meeting_url,
    merge_and_dedup_events, parse_ics_events,
};
use crate::lunar::{
    LUNAR_MAX_YEAR, LUNAR_MIN_YEAR, gregorian_to_lunar, lunar_short_label, solar_term_for_date,
    verify_lunar_table_continuity,
};
use crate::service::DailyService;
use crate::todo::TodoStore;

const TZ_CST: i32 = 8 * 3600;

fn cst_ts(year: i32, month: u8, day: u8, hour: u8, min: u8) -> i64 {
    let m = Month::try_from(month).expect("valid month");
    let date = Date::from_calendar_date(year, m, day).expect("valid date");
    let time = Time::from_hms(hour, min, 0).expect("valid time");
    let offset = UtcOffset::from_whole_seconds(TZ_CST).expect("valid offset");
    PrimitiveDateTime::new(date, time)
        .assume_offset(offset)
        .unix_timestamp()
}

#[test]
fn lunar_table_continuity_and_known_dates_2020_to_2035() {
    assert!(verify_lunar_table_continuity(), "2019-2035 CNY day counts must match month bitmasks");

    // 2026-12-22: 冬月十四 + 冬至
    let d_solstice = gregorian_to_lunar(2026, 12, 22);
    assert_eq!(d_solstice.month_day_text, "冬月十四");
    assert_eq!(d_solstice.solar_term.as_deref(), Some("冬至"));
    assert_eq!(lunar_short_label(2026, 12, 22), "冬至");

    // 2025-01-29: 正月初一 春节; 2025-01-28: 腊月廿九 除夕 (29-day 12th month!)
    let cny_2025 = gregorian_to_lunar(2025, 1, 29);
    assert_eq!(cny_2025.month_day_text, "正月初一");
    assert_eq!(cny_2025.festival.as_deref(), Some("春节"));
    assert_eq!(lunar_short_label(2025, 1, 29), "春节");

    let eve_2024 = gregorian_to_lunar(2025, 1, 28);
    assert_eq!(eve_2024.month_day_text, "腊月廿九");
    assert_eq!(eve_2024.festival.as_deref(), Some("除夕"));

    // 2024-02-09: 腊月三十 除夕 (30-day 12th month)
    let eve_2023 = gregorian_to_lunar(2024, 2, 9);
    assert_eq!(eve_2023.month_day_text, "腊月三十");
    assert_eq!(eve_2023.festival.as_deref(), Some("除夕"));

    // 2025-10-06: 八月十五 中秋 (after 2025 闰六月)
    let mid_autumn = gregorian_to_lunar(2025, 10, 6);
    assert_eq!(mid_autumn.month_day_text, "八月十五");
    assert_eq!(mid_autumn.festival.as_deref(), Some("中秋"));

    // 2020-05-23: 闰四月初一
    let leap_day = gregorian_to_lunar(2020, 5, 23);
    assert_eq!(leap_day.month_day_text, "闰四月初一");

    // Early Jan 2020 uses 2019 lunar year cleanly
    let jan_2020 = gregorian_to_lunar(2020, 1, 1);
    assert_eq!(jan_2020.month_day_text, "腊月初七");
    assert_eq!(jan_2020.festival.as_deref(), Some("元旦"));

    // Upper range 2035-02-08: 正月初一 春节
    let cny_2035 = gregorian_to_lunar(2035, 2, 8);
    assert_eq!(cny_2035.month_day_text, "正月初一");
    assert_eq!(cny_2035.festival.as_deref(), Some("春节"));

    // Every year in 2020..=2035 has exactly 24 solar terms
    for year in LUNAR_MIN_YEAR..=LUNAR_MAX_YEAR {
        let mut count = 0;
        for month in 1u8..=12 {
            for day in 1u8..=31 {
                if solar_term_for_date(year, month, day).is_some() {
                    count += 1;
                }
            }
        }
        assert_eq!(count, 24, "year {year} must expose 24 solar terms");
    }
}

#[test]
fn ics_parsing_unfolding_rrule_meeting_urls_and_cross_day_projection() {
    let raw_ics = "\
BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
BEGIN:VEVENT\r\n\
UID:standup-001\r\n\
SUMMARY:每日站会\\, 核心组\r\n\
LOCATION:线上\r\n\
DESCRIPTION:点击加入腾讯会议：\r\n https://meeting.tencent.com/dm/abc123456\r\n\
DTSTART;TZID=Asia/Shanghai:20261221T093000\r\n\
DTEND;TZID=Asia/Shanghai:20261221T100000\r\n\
RRULE:FREQ=DAILY;COUNT=3\r\n\
BEGIN:VALARM\r\n\
ACTION:DISPLAY\r\n\
SUMMARY:Alarm Should Not Overwrite\r\n\
DESCRIPTION:Alarm Desc\r\n\
END:VALARM\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:allday-solstice\r\n\
SUMMARY:冬至团建\r\n\
DTSTART;VALUE=DATE:20261222\r\n\
DTEND;VALUE=DATE:20261223\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:overnight-release\r\n\
SUMMARY:跨夜发版值守\r\n\
DESCRIPTION:飞书会议 https://vc.feishu.cn/j/987654321\r\n\
DTSTART;TZID=Asia/Shanghai:20261222T220000\r\n\
DTEND;TZID=Asia/Shanghai:20261224T013000\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let opts = IcsParseOptions::for_source(
        CalendarProviderKind::Feishu,
        "飞书日历",
        TZ_CST,
        cst_ts(2026, 12, 22, 12, 0),
    );
    let events = parse_ics_events(raw_ics, &opts);
    // 3 daily standups + 1 all-day + 1 overnight
    assert_eq!(events.len(), 5);

    let standup = events.iter().find(|e| e.title == "每日站会, 核心组").unwrap();
    assert_eq!(
        standup.meeting_url.as_deref(),
        Some("https://meeting.tencent.com/dm/abc123456")
    );

    // All-day event on Dec 22 must NOT spill onto Dec 23
    let dec22 = events_for_day(&events, 2026, 12, 22, TZ_CST);
    let dec23 = events_for_day(&events, 2026, 12, 23, TZ_CST);
    let dec24 = events_for_day(&events, 2026, 12, 24, TZ_CST);
    assert!(dec22.iter().any(|e| e.title == "冬至团建" && e.all_day));
    assert!(!dec23.iter().any(|e| e.title == "冬至团建"));

    // Multi-day event (Dec 22 22:00 -> Dec 24 01:30) projects onto Dec 22, 23, and 24
    assert!(dec22.iter().any(|e| e.title == "跨夜发版值守"));
    assert!(dec23.iter().any(|e| e.title == "跨夜发版值守"));
    assert!(dec24.iter().any(|e| e.title == "跨夜发版值守"));

    let active_days = days_with_events_in_month(&events, 2026, 12, TZ_CST);
    assert_eq!(active_days, vec![21, 22, 23, 24]);

    // Check Zoom & DingTalk extraction too
    assert_eq!(
        extract_meeting_url("Join Zoom: https://us02web.zoom.us/j/8811223344?pwd=xyz。").as_deref(),
        Some("https://us02web.zoom.us/j/8811223344?pwd=xyz")
    );
    assert_eq!(
        extract_meeting_url("钉钉链接 https://meeting.dingtalk.com/j/abcde 请准时").as_deref(),
        Some("https://meeting.dingtalk.com/j/abcde")
    );
}

#[test]
fn ics_weekly_rrule_and_cross_source_deduplication() {
    let weekly_ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:weekly-sync\r\n\
SUMMARY:架构评审\r\n\
LOCATION:3F 会议室\r\n\
DTSTART;TZID=Asia/Shanghai:20261221T140000\r\n\
DURATION:PT45M\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=4\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let caldav_opts = IcsParseOptions::for_source(
        CalendarProviderKind::CalDav,
        "公司 CalDAV",
        TZ_CST,
        cst_ts(2026, 12, 22, 10, 0),
    );
    let caldav_events = parse_ics_events(weekly_ics, &caldav_opts);
    assert_eq!(caldav_events.len(), 4);
    assert_eq!(
        days_with_events_in_month(&caldav_events, 2026, 12, TZ_CST),
        vec![21, 23, 25, 28]
    );

    // Formal mail `.ics` invite for the Monday session carrying a Tencent Meeting URL and "邀请：" prefix
    let mail_ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:mail-different-uid\r\n\
SUMMARY:邀请：架构评审\r\n\
DESCRIPTION:入会地址 https://meeting.tencent.com/dm/review01\r\n\
DTSTART;TZID=Asia/Shanghai:20261221T140000\r\n\
DTEND;TZID=Asia/Shanghai:20261221T144500\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
    let mail_opts = IcsParseOptions::for_source(
        CalendarProviderKind::MailInvite,
        "邮件邀请",
        TZ_CST,
        cst_ts(2026, 12, 22, 10, 0),
    );
    let mail_events = parse_ics_events(mail_ics, &mail_opts);

    let mut combined = caldav_events;
    combined.extend(mail_events);
    let merged = merge_and_dedup_events(combined);
    // Still 4 events (Monday session deduplicated), with BOTH CalDAV location and Mail meeting_url!
    assert_eq!(merged.len(), 4);
    let monday = events_for_day(&merged, 2026, 12, 21, TZ_CST);
    assert_eq!(monday.len(), 1);
    assert_eq!(monday[0].source, CalendarProviderKind::CalDav);
    assert_eq!(monday[0].location, "3F 会议室");
    assert_eq!(
        monday[0].meeting_url.as_deref(),
        Some("https://meeting.tencent.com/dm/review01")
    );
}

#[test]
fn caldav_multistatus_and_eas_xml_parsing_and_auth_helpers() {
    let report_xml = build_caldav_report_xml(cst_ts(2026, 12, 1, 0, 0), cst_ts(2027, 1, 1, 0, 0));
    assert!(report_xml.contains("calendar-query"));
    assert!(report_xml.contains("time-range"));

    let multistatus = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/dav/event1.ics</D:href>
    <D:propstat>
      <D:prop>
        <C:calendar-data><![CDATA[BEGIN:VCALENDAR
BEGIN:VEVENT
UID:feishu-100
SUMMARY:飞书产品对齐会
DESCRIPTION:https://vc.feishu.cn/j/112233
DTSTART:20261222T060000Z
DTEND:20261222T070000Z
END:VEVENT
END:VCALENDAR]]></C:calendar-data>
      </D:prop>
    </D:propstat>
  </D:response>
</D:multistatus>"#;

    let chunks = parse_caldav_multistatus_xml(multistatus).expect("valid CalDAV XML");
    assert_eq!(chunks.len(), 1);
    let opts = IcsParseOptions::for_source(
        CalendarProviderKind::Feishu,
        "飞书日历",
        TZ_CST,
        cst_ts(2026, 12, 22, 10, 0),
    );
    let events = parse_ics_events(&chunks[0], &opts);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "飞书产品对齐会");
    assert_eq!(events[0].meeting_url.as_deref(), Some("https://vc.feishu.cn/j/112233"));

    let eas_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<Sync>
  <Collections>
    <Collection>
      <Commands>
        <Add>
          <ApplicationData>
            <UID>eas-99</UID>
            <Subject>季度复盘</Subject>
            <Location>Teams 线上</Location>
            <StartTime>20261222T080000Z</StartTime>
            <EndTime>20261222T090000Z</EndTime>
            <AllDayEvent>0</AllDayEvent>
            <Body><Data>Join https://teams.microsoft.com/l/meetup-join/xyz</Data></Body>
          </ApplicationData>
        </Add>
      </Commands>
    </Collection>
  </Collections>
</Sync>"#;
    let eas_events = parse_eas_calendar_xml(eas_xml, "企业邮箱 EAS", [0, 120, 212], TZ_CST)
        .expect("valid EAS XML");
    assert_eq!(eas_events.len(), 1);
    assert_eq!(eas_events[0].title, "季度复盘");
    assert_eq!(
        eas_events[0].meeting_url.as_deref(),
        Some("https://teams.microsoft.com/l/meetup-join/xyz")
    );

    // Auth header & URL normalization & provider guides
    assert_eq!(
        build_auth_header(&CalendarAuthKind::Basic {
            username: "alice".to_owned(),
            password: "secret".to_owned(),
        })
        .as_deref(),
        Some("Basic YWxpY2U6c2VjcmV0")
    );
    assert_eq!(
        normalize_calendar_url("webcal://cal.example.com/feed.ics").unwrap(),
        "https://cal.example.com/feed.ics"
    );
    assert_eq!(all_provider_guides().len(), 7);
    assert!(provider_guide(CalendarProviderKind::Feishu).readonly_guarantee.contains("只读"));
}

#[test]
fn repeating_todos_auto_revive_across_days_and_fire_oneshot_reminders() {
    let mut store = TodoStore::new();
    let mon = cst_ts(2026, 12, 21, 10, 0); // Monday
    let tue = cst_ts(2026, 12, 22, 9, 0);  // Tuesday
    let wed = cst_ts(2026, 12, 23, 9, 0);  // Wednesday

    let once_item = store.add("提交报销单".to_owned(), TodoRepeatRule::Once, Some(mon + 600), "local");
    let daily_item = store.add("写每日站会纪要".to_owned(), TodoRepeatRule::Daily, None, "local");
    // Bit 0 = Mon (1<<0), Bit 2 = Wed (1<<2)
    let weekly_item = store.add(
        "周一周三代码巡检".to_owned(),
        TodoRepeatRule::WeeklyMask((1 << 0) | (1 << 2)),
        None,
        "local",
    );

    // One-shot reminder fires exactly once when due
    assert!(store.scan_due_reminders(mon + 300).is_empty());
    let due_alerts = store.scan_due_reminders(mon + 600);
    assert_eq!(due_alerts.len(), 1);
    assert_eq!(due_alerts[0].body, "提交报销单");
    assert!(store.scan_due_reminders(mon + 900).is_empty());

    // Complete all three on Monday
    assert!(store.toggle(&once_item.id, mon, TZ_CST));
    assert!(store.toggle(&daily_item.id, mon, TZ_CST));
    assert!(store.toggle(&weekly_item.id, mon, TZ_CST));

    // Tuesday rollover: Daily revives, Once stays done, Mon/Wed Weekly stays done
    let revived_tue = store.rollover(tue, TZ_CST);
    assert_eq!(revived_tue, 1);
    let snap_tue = store.items();
    assert!(snap_tue.iter().find(|t| t.id == once_item.id).unwrap().completed);
    assert!(!snap_tue.iter().find(|t| t.id == daily_item.id).unwrap().completed);
    assert!(snap_tue.iter().find(|t| t.id == weekly_item.id).unwrap().completed);

    // Wednesday rollover: Mon/Wed Weekly revives!
    let revived_wed = store.rollover(wed, TZ_CST);
    assert_eq!(revived_wed, 1);
    let snap_wed = store.items();
    assert!(!snap_wed.iter().find(|t| t.id == weekly_item.id).unwrap().completed);
    assert!(snap_wed.iter().find(|t| t.id == once_item.id).unwrap().completed);
}

#[test]
fn health_engine_water_undo_rollover_sedentary_eyecare_meeting_alerts_and_dnd() {
    let mut engine = HealthEngine::new(HealthReminderConfig {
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
    });
    engine.set_remind_before_mins(15);

    let t0 = cst_ts(2026, 12, 22, 10, 0);
    assert!(engine.tick(t0, TZ_CST, &[]).is_empty());

    // Log water & undo
    engine.log_water(250, t0 + 60, TZ_CST);
    engine.log_water(300, t0 + 120, TZ_CST);
    assert_eq!(engine.state(t0 + 120).water_drank_ml, 550);
    assert_eq!(engine.state(t0 + 120).water_records_today, vec![250, 300]);
    assert_eq!(engine.undo_water(t0 + 180, TZ_CST), Some(300));
    assert_eq!(engine.state(t0 + 180).water_drank_ml, 250);

    // Eye care triggers at +20m
    let alerts_20 = engine.tick(t0 + 20 * 60, TZ_CST, &[]);
    assert_eq!(alerts_20.len(), 1);
    assert_eq!(alerts_20[0].kind, IslandAlertKind::HealthReminder);
    assert!(alerts_20[0].title.contains("20-20-20"));

    // Ack eye care resets countdown back to 20m
    engine.ack_reminder(HealthKind::EyeCare, t0 + 20 * 60);
    assert_eq!(engine.state(t0 + 20 * 60).next_eye_care_mins, 20);

    // Sedentary triggers at +45m
    let alerts_45 = engine.tick(t0 + 45 * 60, TZ_CST, &[]);
    assert!(alerts_45.iter().any(|a| a.title.contains("久坐")));

    // Water triggers 60m after the latest drink (logged at t0 + 120s -> t0 + 62m)
    let alerts_water = engine.tick(t0 + 62 * 60, TZ_CST, &[]);
    assert!(alerts_water.iter().any(|a| a.title.contains("饮水")));

    // Timed meeting advance reminder (15 min lead) + active meeting DND + all-day silence
    let timed_meeting = CalendarEvent {
        id: "m1".to_owned(),
        dedup_key: "产品评审|1".to_owned(),
        source: CalendarProviderKind::Feishu,
        source_label: "飞书".to_owned(),
        title: "产品评审".to_owned(),
        location: "2F".to_owned(),
        start_unix_secs: cst_ts(2026, 12, 22, 14, 0),
        end_unix_secs: cst_ts(2026, 12, 22, 15, 0),
        all_day: false,
        accent_rgb: [51, 112, 255],
        meeting_url: Some("https://vc.feishu.cn/j/555".to_owned()),
        ignored: false,
    };
    let all_day_event = CalendarEvent {
        id: "ad1".to_owned(),
        dedup_key: "全天假期|1".to_owned(),
        source: CalendarProviderKind::Local,
        source_label: "本地".to_owned(),
        title: "全天假期".to_owned(),
        location: String::new(),
        start_unix_secs: cst_ts(2026, 12, 23, 0, 0),
        end_unix_secs: cst_ts(2026, 12, 24, 0, 0),
        all_day: true,
        accent_rgb: [96, 165, 250],
        meeting_url: None,
        ignored: false,
    };
    let evs = [timed_meeting, all_day_event];

    // 13:50 -> 10 mins before timed meeting: fires MeetingReminder, DND still false
    let meet_alerts = engine.tick(cst_ts(2026, 12, 22, 13, 50), TZ_CST, &evs);
    assert!(meet_alerts.iter().any(|a| a.kind == IslandAlertKind::MeetingReminder));
    assert!(!engine.should_enable_focus_dnd());

    // 14:15 -> inside timed meeting: auto Focus DND engages!
    let _ = engine.tick(cst_ts(2026, 12, 22, 14, 15), TZ_CST, &evs);
    assert!(engine.should_enable_focus_dnd());

    // 23:50 (10 mins before all-day event midnight & outside active hours): ZERO alerts!
    let midnight_alerts = engine.tick(cst_ts(2026, 12, 22, 23, 50), TZ_CST, &evs);
    assert!(midnight_alerts.is_empty(), "all-day events & inactive hours must stay silent");
    assert!(!engine.should_enable_focus_dnd());

    // Natural-day rollover on Dec 23 09:00 resets water intake to 0
    let _ = engine.tick(cst_ts(2026, 12, 23, 9, 0), TZ_CST, &evs);
    assert_eq!(engine.state(cst_ts(2026, 12, 23, 9, 0)).water_drank_ml, 0);
    assert!(engine.state(cst_ts(2026, 12, 23, 9, 0)).water_records_today.is_empty());
}

#[test]
fn daily_service_provider_actions_mail_invite_and_persistence_roundtrip() {
    let tmp_path = std::env::temp_dir().join(format!(
        "nanoisland_daily_test_{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_path);

    let svc = DailyService::new_with_storage(tmp_path.clone()).with_tz_offset_secs(TZ_CST);
    assert_eq!(svc.module_id(), IslandModuleId::Daily);
    svc.start();
    assert!(svc.status().running);

    let base_ts = cst_ts(2026, 12, 22, 10, 0);
    svc.tick(base_ts);

    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::SelectDate {
        year: 2026,
        month: 12,
        day: 22,
    })));
    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::AddLocalEvent {
        title: "设计评审".to_owned(),
        start_unix_secs: cst_ts(2026, 12, 22, 15, 0),
        end_unix_secs: cst_ts(2026, 12, 22, 16, 0),
        all_day: false,
    })));
    // Inject mail `.ics` invite for the same meeting -> merges meeting_url without duplicating!
    let mail_ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:mail-design-review\r\n\
SUMMARY:邀请：设计评审\r\n\
DESCRIPTION:腾讯会议 https://meeting.tencent.com/dm/design99\r\n\
DTSTART;TZID=Asia/Shanghai:20261222T150000\r\n\
DTEND;TZID=Asia/Shanghai:20261222T160000\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";
    assert_eq!(svc.ingest_mail_ics_invite(mail_ics, "邮件邀请"), 1);

    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::AddTodo {
        title: "回复评审意见".to_owned(),
        repeat: TodoRepeatRule::Daily,
        remind_at_unix_secs: None,
    })));
    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::LogWater(300))));
    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::ToggleFocusDnd)));
    assert!(svc.should_enable_focus_dnd());

    let snap = svc.snapshot();
    assert_eq!(snap.lunar.month_day_text, "冬月十四");
    assert_eq!(snap.lunar.solar_term.as_deref(), Some("冬至"));
    assert_eq!(snap.day_events.len(), 1);
    assert_eq!(
        snap.day_events[0].meeting_url.as_deref(),
        Some("https://meeting.tencent.com/dm/design99")
    );
    assert_eq!(snap.todos.len(), 1);
    assert_eq!(snap.health.water_drank_ml, 300);

    // Step month wraps cleanly to Jan 2027
    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::StepMonth(1))));
    assert_eq!(svc.snapshot().selected_year, 2027);
    assert_eq!(svc.snapshot().selected_month, 1);

    svc.stop();
    assert!(!svc.status().running);

    // Reload into a brand-new DailyService from disk
    let reloaded = DailyService::new_with_storage(tmp_path.clone()).with_tz_offset_secs(TZ_CST);
    reloaded.tick(base_ts);
    reloaded.handle_action(&IslandAction::Daily(DailyAction::SelectDate {
        year: 2026,
        month: 12,
        day: 22,
    }));
    let snap2 = reloaded.snapshot();
    assert_eq!(snap2.day_events.len(), 1);
    assert_eq!(snap2.todos.len(), 1);
    assert_eq!(snap2.health.water_drank_ml, 300);

    let _ = fs::remove_file(&tmp_path);
}

#[test]
fn meeting_reminder_emits_https_url_and_snapshot_populates_tz_offset() {
    let default_svc = DailyService::new_in_memory();
    assert!(default_svc.snapshot().tz_offset_secs.is_some());

    let est_offset = -5 * 3600;
    let est_svc = DailyService::new_in_memory().with_tz_offset_secs(est_offset);
    assert_eq!(est_svc.snapshot().tz_offset_secs, Some(est_offset));

    let svc = DailyService::new_in_memory().with_tz_offset_secs(TZ_CST);
    svc.set_remind_before_mins(15);
    assert_eq!(svc.snapshot().tz_offset_secs, Some(TZ_CST));

    let meeting_start = cst_ts(2026, 12, 22, 14, 0);
    let meeting_end = cst_ts(2026, 12, 22, 15, 0);
    svc.add_remote_events(vec![
        CalendarEvent {
            id: "https-meet".to_owned(),
            dedup_key: "https-meet".to_owned(),
            source: CalendarProviderKind::Feishu,
            source_label: "飞书".to_owned(),
            title: "技术同步".to_owned(),
            location: String::new(),
            start_unix_secs: meeting_start,
            end_unix_secs: meeting_end,
            all_day: false,
            accent_rgb: [51, 112, 255],
            meeting_url: Some("  HTTPS://vc.feishu.cn/j/777888  ".to_owned()),
            ignored: false,
        },
        CalendarEvent {
            id: "unsafe-meet".to_owned(),
            dedup_key: "unsafe-meet".to_owned(),
            source: CalendarProviderKind::CalDav,
            source_label: "CalDAV".to_owned(),
            title: "线下讨论".to_owned(),
            location: "3F".to_owned(),
            start_unix_secs: meeting_start + 60,
            end_unix_secs: meeting_end,
            all_day: false,
            accent_rgb: [96, 165, 250],
            meeting_url: Some("javascript:alert(1)".to_owned()),
            ignored: false,
        },
    ]);

    svc.tick(cst_ts(2026, 12, 22, 13, 50));
    let alerts = svc.take_alerts();
    let https_alert = alerts
        .iter()
        .find(|a| a.title.contains("技术同步"))
        .expect("https meeting reminder");
    assert_eq!(https_alert.kind, IslandAlertKind::MeetingReminder);
    assert_eq!(https_alert.action_label.as_deref(), Some("立即入会"));
    assert_eq!(
        https_alert.action_payload.as_deref(),
        Some("https://vc.feishu.cn/j/777888")
    );

    let unsafe_alert = alerts
        .iter()
        .find(|a| a.title.contains("线下讨论"))
        .expect("non-https meeting reminder");
    assert_eq!(unsafe_alert.kind, IslandAlertKind::MeetingReminder);
    assert_eq!(unsafe_alert.action_label, None);
    assert_eq!(unsafe_alert.action_payload, None);
}

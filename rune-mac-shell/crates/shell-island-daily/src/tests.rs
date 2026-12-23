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


#[test]
fn caldav_provider_guide_preset_urls_match_spec() {
    assert_eq!(
        provider_guide(CalendarProviderKind::Feishu).default_endpoint_hint,
        "https://caldav.feishu.cn/calendars/"
    );
    assert_eq!(
        provider_guide(CalendarProviderKind::DingTalk).default_endpoint_hint,
        "https://calendar.dingtalk.com"
    );
    assert_eq!(
        provider_guide(CalendarProviderKind::WeCom).default_endpoint_hint,
        "https://wecom.work/Microsoft-Server-ActiveSync"
    );
    assert_eq!(
        provider_guide(CalendarProviderKind::ICloud).default_endpoint_hint,
        "https://caldav.icloud.com/"
    );
}

#[test]
fn digest_rfc7616_md5_sha256_sess_utf8_and_error_cases() {
    use crate::digest::{DigestError, offers_basic, parse_digest_challenge};

    // RFC 7616 Section 3.9.1 exact MD5 and SHA-256 test vectors
    for (algo, expected_resp) in [
        ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
        (
            "SHA-256",
            "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1",
        ),
    ] {
        let header = format!(
            r#"Digest realm="http-auth@example.org", qop="auth", algorithm={algo}, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#
        );
        let mut ch = parse_digest_challenge(&[&header])
            .expect("valid challenge")
            .expect("digest selected");
        let auth = ch
            .authorization_with_cnonce(
                "Mufasa",
                "Circle of Life",
                "GET",
                "/dir/index.html",
                "",
                "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
            )
            .expect("authorization header");
        assert!(
            auth.contains(&format!("response=\"{expected_resp}\"")),
            "{algo} mismatch: {auth}"
        );
    }

    // Strongest challenge selection + offers_basic
    let combined = [
        r#"Basic realm="test", Digest realm="legacy", nonce="n1", algorithm=MD5, qop="auth""#,
        r#"Digest realm="modern", nonce="n2", algorithm=SHA-256, stale=TRUE, qop="auth-int""#,
    ];
    let selected = parse_digest_challenge(&combined).unwrap().unwrap();
    assert_eq!(selected.nonce(), "n2");
    assert!(selected.is_stale());
    assert!(offers_basic(&combined));
    assert!(!offers_basic(&[r#"Bearer realm="Basic""#]));

    // UTF-8 username encoding + control char rejection
    let mut utf8_ch = parse_digest_challenge(&[
        r#"Digest realm="feishu", nonce="fresh", charset=UTF-8, qop="auth""#,
    ])
    .unwrap()
    .unwrap();
    let utf8_auth = utf8_ch
        .authorization_with_cnonce("用户+1", "secret", "PROPFIND", "/dav", "", "cn1")
        .unwrap();
    assert!(utf8_auth.starts_with("Digest username*=UTF-8''%E7%94%A8%E6%88%B7%2B1,"));
    assert_eq!(
        utf8_ch.authorization("bad\r\nuser", "secret", "PROPFIND", "/dav", ""),
        Err(DigestError::Malformed)
    );

    // Malformed & unsupported challenges
    assert!(matches!(
        parse_digest_challenge(&[r#"Digest realm="only""#]),
        Err(DigestError::Malformed)
    ));
    assert!(matches!(
        parse_digest_challenge(&[r#"Digest realm="r", nonce="n", algorithm=UNKNOWN"#]),
        Err(DigestError::Unsupported)
    ));
}

#[test]
fn caldav_discovery_digest_retry_and_multiget_fallback_end_to_end() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use crate::caldav::{CalendarAccountConfig, CalendarSyncClient};

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock caldav");
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let server_thread = std::thread::spawn(move || {
        let mut seen_methods_paths = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        for _ in 0..10 {
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() >= deadline {
                            return seen_methods_paths;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => return seen_methods_paths,
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let hdr = String::from_utf8_lossy(&raw[..pos]);
                    let cl = hdr
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if raw.len() >= pos + 4 + cl {
                        break;
                    }
                }
            }
            let text = String::from_utf8_lossy(&raw).into_owned();
            let first_line = text.lines().next().unwrap_or("").to_owned();
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("").to_owned();
            let path = parts.next().unwrap_or("").to_owned();
            let has_digest = text
                .lines()
                .any(|l| l.to_ascii_lowercase().starts_with("authorization: digest "));
            seen_methods_paths.push((method.clone(), path.clone(), has_digest));

            let (status, extra_hdr, body) = match (method.as_str(), path.as_str()) {
                ("PROPFIND", "/") => ("404 Not Found", "", String::new()),
                ("PROPFIND", "/.well-known/caldav") if !has_digest => (
                    "401 Unauthorized",
                    "WWW-Authenticate: Digest realm=\"cal\", nonce=\"n1\", qop=\"auth\", algorithm=SHA-256\r\n",
                    String::new(),
                ),
                ("PROPFIND", "/.well-known/caldav") => (
                    "207 Multi-Status",
                    "",
                    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/.well-known/caldav</d:href><d:propstat><d:prop><d:current-user-principal><d:href>/principals/me/</d:href></d:current-user-principal></d:prop></d:propstat></d:response></d:multistatus>"#.to_owned(),
                ),
                ("PROPFIND", "/principals/me/") => (
                    "207 Multi-Status",
                    "",
                    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/principals/me/</d:href><d:propstat><d:prop><c:calendar-home-set><d:href>/calendars/me/</d:href></c:calendar-home-set></d:prop></d:propstat></d:response></d:multistatus>"#.to_owned(),
                ),
                ("PROPFIND", "/calendars/me/") => (
                    "207 Multi-Status",
                    "",
                    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response><d:href>/calendars/me/tasks/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop></d:propstat></d:response>
  <d:response><d:href>/calendars/me/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set></d:prop></d:propstat></d:response>
</d:multistatus>"#.to_owned(),
                ),
                ("REPORT", "/calendars/me/work/") if text.contains("calendar-query") => (
                    "207 Multi-Status",
                    "",
                    r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/calendars/me/work/e1.ics</d:href><d:propstat><d:prop><d:getetag>"1"</d:getetag></d:prop></d:propstat></d:response></d:multistatus>"#.to_owned(),
                ),
                ("REPORT", "/calendars/me/work/") if text.contains("calendar-multiget") => {
                    assert!(text.contains("<d:href>/calendars/me/work/e1.ics</d:href>"));
                    (
                        "207 Multi-Status",
                        "",
                        r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/calendars/me/work/e1.ics</d:href><d:propstat><d:prop><c:calendar-data>BEGIN:VCALENDAR
BEGIN:VEVENT
UID:mg-1
SUMMARY:多阶段发现会议
X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij
DTSTART:20261222T060000Z
DTEND:20261222T070000Z
END:VEVENT
END:VCALENDAR</c:calendar-data></d:prop></d:propstat></d:response></d:multistatus>"#.to_owned(),
                    )
                }
                _ => ("400 Bad Request", "", String::new()),
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            if method == "REPORT" && text.contains("calendar-multiget") {
                break;
            }
        }
        seen_methods_paths
    });

    let client = CalendarSyncClient::new();
    let acc = CalendarAccountConfig {
        id: "ding-1".to_owned(),
        provider: CalendarProviderKind::DingTalk,
        label: "钉钉测试".to_owned(),
        endpoint_url: format!("http://{addr}/"),
        auth: CalendarAuthKind::Basic {
            username: "alice".to_owned(),
            password: "pw".to_owned(),
        },
        accent_rgb: [0, 0, 0],
        enabled: true,
    };
    let outcome = client.sync_account(
        &acc,
        cst_ts(2026, 12, 1, 0, 0),
        cst_ts(2027, 1, 1, 0, 0),
        TZ_CST,
    );
    let log = server_thread.join().unwrap();
    assert!(outcome.ok, "{}", outcome.status_message);
    assert_eq!(outcome.events.len(), 1);
    assert_eq!(outcome.events[0].title, "多阶段发现会议");
    assert_eq!(
        outcome.events[0].meeting_url.as_deref(),
        Some("https://meet.google.com/abc-defg-hij")
    );
    // Ensure VTODO-only collection was never queried
    assert!(!log.iter().any(|(_, p, _)| p.contains("tasks")));
    // Note: Digest was used on the retry!
    assert!(log.iter().any(|(_, p, d)| p == "/.well-known/caldav" && *d));
}

#[test]
fn eas_wbxml_roundtrip_provision_wipe_refusal_and_paginated_sync() {
    use base64::Engine as _;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use crate::caldav::{CalendarAccountConfig, CalendarSyncClient};
    use crate::eas_wbxml::{
        PAGE_AIRSYNC, PAGE_CALENDAR, PAGE_FOLDER_HIERARCHY, PAGE_PROVISION, WbxmlNode,
        decode_wbxml, encode_wbxml, resolve_eas_endpoint,
    };

    // 1. WBXML roundtrip + truncation rejection
    let sample_event = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x1d,
        "",
        vec![
            WbxmlNode::new(PAGE_CALENDAR, 0x28, "wecom-uid-1", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x26, "企微周会<&>\n第二行", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20261222T020000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20261222T030000Z", Vec::new()),
            WbxmlNode::new(
                PAGE_CALENDAR,
                0x38,
                "https://meeting.tencent.com/dm/wecom888",
                Vec::new(),
            ),
        ],
    );
    let tree = WbxmlNode::new(
        PAGE_AIRSYNC,
        5,
        "",
        vec![sample_event.clone(), WbxmlNode::new(PAGE_AIRSYNC, 0x14, "", Vec::new())],
    );
    let encoded = encode_wbxml(&tree);
    let decoded = decode_wbxml(&encoded).expect("decode valid wbxml");
    assert_eq!(decoded.children[0].text(PAGE_CALENDAR, 0x26), "企微周会<&>\n第二行");
    assert!(decoded.child(PAGE_AIRSYNC, 0x14).is_some());
    for end in 0..encoded.len() {
        assert!(decode_wbxml(&encoded[..end]).is_err());
    }

    // 2. Endpoint normalization & safety
    assert_eq!(
        resolve_eas_endpoint("wecom.work").unwrap(),
        "https://wecom.work/Microsoft-Server-ActiveSync"
    );
    assert_eq!(
        resolve_eas_endpoint("https://wecom.work/Microsoft-Server-ActiveSync").unwrap(),
        "https://wecom.work/Microsoft-Server-ActiveSync"
    );
    assert!(resolve_eas_endpoint("http://wecom.work").is_err());
    assert!(resolve_eas_endpoint("https://user:pw@wecom.work").is_err());

    // Helper to spawn a scripted mock EAS HTTP server
    type EasReplyFn = Box<dyn Fn(&WbxmlNode) -> (u16, Option<WbxmlNode>) + Send>;
    let run_mock_eas = |replies: Vec<EasReplyFn>| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .unwrap();
                let mut hdr_bytes = Vec::new();
                let mut byte = [0u8; 1];
                while !hdr_bytes.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    hdr_bytes.push(byte[0]);
                }
                let hdr = String::from_utf8(hdr_bytes).unwrap();
                assert!(hdr.starts_with("POST /Microsoft-Server-ActiveSync?"));
                let cl = hdr
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap();
                let mut body = vec![0u8; cl];
                stream.read_exact(&mut body).unwrap();
                let req_node = decode_wbxml(&body).unwrap();
                let cmd = hdr
                    .split("Cmd=")
                    .nth(1)
                    .unwrap()
                    .split('&')
                    .next()
                    .unwrap()
                    .to_owned();
                let key = hdr.lines().find_map(|l| {
                    l.to_ascii_lowercase()
                        .starts_with("x-ms-policykey:")
                        .then(|| l.split_once(':').unwrap().1.trim().to_owned())
                });
                let (status, resp_node) = reply(&req_node);
                let out_body = resp_node.map(|n| encode_wbxml(&n)).unwrap_or_default();
                let resp_hdr = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    out_body.len()
                );
                stream.write_all(resp_hdr.as_bytes()).unwrap();
                stream.write_all(&out_body).unwrap();
                seen.push((cmd, key));
            }
            seen
        });
        (base, worker)
    };

    let policy_reply = |status: &str, key: &str, wipe: bool| {
        let mut kids = vec![
            WbxmlNode::new(PAGE_PROVISION, 0x0b, "1", Vec::new()),
            WbxmlNode::new(
                PAGE_PROVISION,
                6,
                "",
                vec![WbxmlNode::new(
                    PAGE_PROVISION,
                    7,
                    "",
                    vec![
                        WbxmlNode::new(PAGE_PROVISION, 8, "MS-EAS-Provisioning-WBXML", Vec::new()),
                        WbxmlNode::new(PAGE_PROVISION, 0x0b, status, Vec::new()),
                        WbxmlNode::new(PAGE_PROVISION, 9, key, Vec::new()),
                    ],
                )],
            ),
        ];
        if wipe {
            kids.push(WbxmlNode::new(PAGE_PROVISION, 0x0c, "", Vec::new()));
        }
        WbxmlNode::new(PAGE_PROVISION, 5, "", kids)
    };

    // 3. Full 449 Provision handshake + FolderSync (skips inbox, syncs type 8) + 2-page Sync + all-day tz
    let mut tz_bytes = [0u8; 172];
    tz_bytes[..4].copy_from_slice(&(-480i32).to_le_bytes()); // UTC+8
    let all_day_item = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x1d,
        "",
        vec![
            WbxmlNode::new(PAGE_CALENDAR, 0x28, "wecom-allday", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x26, "企微全天日程", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 6, "1", Vec::new()),
            WbxmlNode::new(
                PAGE_CALENDAR,
                5,
                &base64::engine::general_purpose::STANDARD.encode(tz_bytes),
                Vec::new(),
            ),
            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20261221T160000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20261222T160000Z", Vec::new()),
        ],
    );
    let sample_clone = sample_event.clone();
    let (base, worker) = run_mock_eas(vec![
        Box::new(|_| (449, None)),
        Box::new(move |_| (200, Some(policy_reply("1", "tmp-key", false)))),
        Box::new(move |req| {
            let pol = req
                .child(PAGE_PROVISION, 6)
                .unwrap()
                .child(PAGE_PROVISION, 7)
                .unwrap();
            assert_eq!(pol.text(PAGE_PROVISION, 0x0b), "2");
            (200, Some(policy_reply("1", "final-key", false)))
        }),
        Box::new(|_| {
            (
                200,
                Some(WbxmlNode::new(
                    PAGE_FOLDER_HIERARCHY,
                    0x16,
                    "",
                    vec![
                        WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0c, "1", Vec::new()),
                        WbxmlNode::new(
                            PAGE_FOLDER_HIERARCHY,
                            0x0e,
                            "",
                            vec![
                                WbxmlNode::new(
                                    PAGE_FOLDER_HIERARCHY,
                                    0x0f,
                                    "",
                                    vec![
                                        WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 8, "inbox", Vec::new()),
                                        WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0a, "2", Vec::new()),
                                    ],
                                ),
                                WbxmlNode::new(
                                    PAGE_FOLDER_HIERARCHY,
                                    0x0f,
                                    "",
                                    vec![
                                        WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 8, "cal-1", Vec::new()),
                                        WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0a, "8", Vec::new()),
                                    ],
                                ),
                            ],
                        ),
                    ],
                )),
            )
        }),
        Box::new(|_| {
            (
                200,
                Some(WbxmlNode::new(
                    PAGE_AIRSYNC,
                    5,
                    "",
                    vec![WbxmlNode::new(
                        PAGE_AIRSYNC,
                        0x1c,
                        "",
                        vec![WbxmlNode::new(
                            PAGE_AIRSYNC,
                            0x0f,
                            "",
                            vec![
                                WbxmlNode::new(PAGE_AIRSYNC, 0x0e, "1", Vec::new()),
                                WbxmlNode::new(PAGE_AIRSYNC, 0x0b, "1", Vec::new()),
                            ],
                        )],
                    )],
                )),
            )
        }),
        Box::new(move |_| {
            (
                200,
                Some(WbxmlNode::new(
                    PAGE_AIRSYNC,
                    5,
                    "",
                    vec![WbxmlNode::new(
                        PAGE_AIRSYNC,
                        0x1c,
                        "",
                        vec![WbxmlNode::new(
                            PAGE_AIRSYNC,
                            0x0f,
                            "",
                            vec![
                                WbxmlNode::new(PAGE_AIRSYNC, 0x0e, "1", Vec::new()),
                                WbxmlNode::new(PAGE_AIRSYNC, 0x0b, "2", Vec::new()),
                                WbxmlNode::new(PAGE_AIRSYNC, 0x14, "", Vec::new()),
                                WbxmlNode::new(
                                    PAGE_AIRSYNC,
                                    0x16,
                                    "",
                                    vec![WbxmlNode::new(
                                        PAGE_AIRSYNC,
                                        7,
                                        "",
                                        vec![
                                            WbxmlNode::new(PAGE_AIRSYNC, 0x0d, "ev1", Vec::new()),
                                            sample_clone.clone(),
                                        ],
                                    )],
                                ),
                            ],
                        )],
                    )],
                )),
            )
        }),
        Box::new(move |_| {
            (
                200,
                Some(WbxmlNode::new(
                    PAGE_AIRSYNC,
                    5,
                    "",
                    vec![WbxmlNode::new(
                        PAGE_AIRSYNC,
                        0x1c,
                        "",
                        vec![WbxmlNode::new(
                            PAGE_AIRSYNC,
                            0x0f,
                            "",
                            vec![
                                WbxmlNode::new(PAGE_AIRSYNC, 0x0e, "1", Vec::new()),
                                WbxmlNode::new(PAGE_AIRSYNC, 0x0b, "3", Vec::new()),
                                WbxmlNode::new(
                                    PAGE_AIRSYNC,
                                    0x16,
                                    "",
                                    vec![WbxmlNode::new(
                                        PAGE_AIRSYNC,
                                        7,
                                        "",
                                        vec![
                                            WbxmlNode::new(PAGE_AIRSYNC, 0x0d, "ev2", Vec::new()),
                                            all_day_item.clone(),
                                        ],
                                    )],
                                ),
                            ],
                        )],
                    )],
                )),
            )
        }),
    ]);

    let client = CalendarSyncClient::new();
    let wecom_acc = CalendarAccountConfig {
        id: "wecom-1".to_owned(),
        provider: CalendarProviderKind::WeCom,
        label: "企业微信".to_owned(),
        endpoint_url: base,
        auth: CalendarAuthKind::Basic {
            username: "user@corp.com".to_owned(),
            password: "secret".to_owned(),
        },
        accent_rgb: [0, 0, 0],
        enabled: true,
    };
    let res = client.sync_account(
        &wecom_acc,
        cst_ts(2026, 12, 1, 0, 0),
        cst_ts(2027, 1, 1, 0, 0),
        TZ_CST,
    );
    let seen = worker.join().unwrap();
    assert!(res.ok, "{}", res.status_message);
    assert_eq!(res.events.len(), 2);
    assert!(
        res.events
            .iter()
            .any(|e| e.meeting_url.as_deref() == Some("https://meeting.tencent.com/dm/wecom888"))
    );
    assert!(res.events.iter().any(|e| e.title == "企微全天日程" && e.all_day));
    assert_eq!(seen[3].1.as_deref(), Some("final-key"));

    // 4. RemoteWipe refusal
    let (wipe_base, wipe_worker) = run_mock_eas(vec![
        Box::new(|_| (449, None)),
        Box::new(move |_| (200, Some(policy_reply("1", "tmp", true)))),
    ]);
    let wipe_res = client.sync_account(
        &CalendarAccountConfig {
            endpoint_url: wipe_base,
            ..wecom_acc
        },
        cst_ts(2026, 12, 1, 0, 0),
        cst_ts(2027, 1, 1, 0, 0),
        TZ_CST,
    );
    assert_eq!(wipe_worker.join().unwrap().len(), 2);
    assert!(!wipe_res.ok);
    assert!(wipe_res.status_message.contains("不执行"));
}

#[test]
fn ics_monthly_yearly_rrule_and_meeting_url_whitelist_priority() {
    use crate::ics::is_supported_meeting_url;

    // Monthly (INTERVAL=2, COUNT=3) + Monthly last day (BYMONTHDAY=-1, UNTIL) + Yearly (COUNT=3)
    let ics = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:monthly-bi\r\n\
SUMMARY:双月评审\r\n\
DTSTART;TZID=Asia/Shanghai:20260115T100000\r\n\
DTEND;TZID=Asia/Shanghai:20260115T110000\r\n\
RRULE:FREQ=MONTHLY;INTERVAL=2;COUNT=3\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:monthly-end\r\n\
SUMMARY:月末对账\r\n\
DTSTART;VALUE=DATE:20260131\r\n\
RRULE:FREQ=MONTHLY;BYMONTHDAY=-1;UNTIL=20260430\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:yearly-anniv\r\n\
SUMMARY:年度回顾\r\n\
DTSTART;TZID=Asia/Shanghai:20260610T140000\r\n\
DTEND;TZID=Asia/Shanghai:20260610T150000\r\n\
RRULE:FREQ=YEARLY;INTERVAL=1;COUNT=3\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:priority-check\r\n\
SUMMARY:会议链接优先级\r\n\
DTSTART:20260201T020000Z\r\n\
DTEND:20260201T030000Z\r\n\
DESCRIPTION:https://zoom.us/j/111111\r\n\
LOCATION:https://meeting.dingtalk.com/j/222222\r\n\
URL:https://vc.feishu.cn/j/333333\r\n\
CONFERENCE:https://acme.webex.com/meet/room444\r\n\
X-MICROSOFT-SKYPETEAMSMEETINGURL:https://teams.microsoft.com/l/meetup-join/555\r\n\
X-GOOGLE-CONFERENCE:https://meet.google.com/aaa-bbbb-ccc\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let opts = IcsParseOptions {
        source: CalendarProviderKind::CalDav,
        source_label: "CalDAV".to_owned(),
        accent_rgb: [168, 85, 247],
        default_tz_offset_secs: TZ_CST,
        window_start_unix_secs: cst_ts(2026, 1, 1, 0, 0),
        window_end_unix_secs: cst_ts(2029, 1, 1, 0, 0),
    };
    let events = parse_ics_events(ics, &opts);

    let bi_months: Vec<_> = events.iter().filter(|e| e.title == "双月评审").collect();
    assert_eq!(bi_months.len(), 3);
    assert_eq!(days_with_events_in_month(&events, 2026, 3, TZ_CST), vec![15, 31]);
    assert_eq!(days_with_events_in_month(&events, 2026, 5, TZ_CST), vec![15]);

    let month_ends: Vec<_> = events.iter().filter(|e| e.title == "月末对账").collect();
    assert_eq!(month_ends.len(), 4); // Jan 31, Feb 28, Mar 31, Apr 30
    assert!(events_for_day(&events, 2026, 2, 28, TZ_CST).iter().any(|e| e.title == "月末对账"));
    assert!(events_for_day(&events, 2026, 4, 30, TZ_CST).iter().any(|e| e.title == "月末对账"));

    let yearly: Vec<_> = events.iter().filter(|e| e.title == "年度回顾").collect();
    assert_eq!(yearly.len(), 3); // 2026, 2027, 2028
    assert!(events_for_day(&events, 2028, 6, 10, TZ_CST).iter().any(|e| e.title == "年度回顾"));

    let prio = events.iter().find(|e| e.title == "会议链接优先级").unwrap();
    assert_eq!(
        prio.meeting_url.as_deref(),
        Some("https://meet.google.com/aaa-bbbb-ccc")
    );

    // Whitelist positive & negative checks
    for good in [
        "https://meeting.tencent.com/dm/abc123",
        "https://voovmeeting.com/s/123456",
        "https://vc.feishu.cn/j/998877",
        "https://meeting.dingtalk.com/j/abc",
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting",
        "https://us02web.zoom.us/j/12345?pwd=x",
        "https://meet.google.com/abc-defg-hij",
        "https://acme.webex.com/acme/j.php?MTID=1",
    ] {
        assert!(is_supported_meeting_url(good), "expected supported: {good}");
    }
    for bad in [
        "http://meeting.tencent.com/dm/abc123",
        "https://evilzoom.us/j/12345",
        "https://meeting.tencent.com.evil.com/dm/abc",
        "https://user@zoom.us/j/12345",
        "https://zoom.us:8443/j/12345",
        "https://zoom.us/u/profile",
        "https://teams.microsoft.com/meetingOptions/?id=1",
    ] {
        assert!(!is_supported_meeting_url(bad), "expected rejected: {bad}");
    }
}

#[test]
fn daily_service_accounts_vault_auto_sync_on_change_and_new_actions() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use crate::caldav::CalendarAccountConfig;
    use crate::vault::MemoryCalendarVault;

    let tmp_path = std::env::temp_dir().join(format!(
        "nanoisland_daily_v3_test_{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_path);

    let vault = Arc::new(MemoryCalendarVault::new());
    let svc = DailyService::with_vault(vault.clone(), Some(tmp_path.clone()))
        .with_tz_offset_secs(TZ_CST);
    let changes = Arc::new(AtomicUsize::new(0));
    let changes_clone = Arc::clone(&changes);
    svc.set_on_change(Arc::new(move || {
        changes_clone.fetch_add(1, Ordering::SeqCst);
    }));

    // Mock ICS endpoint for instant background sync on start()
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let now_ts = time::OffsetDateTime::now_utc().unix_timestamp();
    let today_stamp = {
        let dt = time::OffsetDateTime::from_unix_timestamp(now_ts).unwrap();
        format!(
            "{:04}{:02}{:02}T080000Z",
            dt.year(),
            u8::from(dt.month()),
            dt.day()
        )
    };
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut req_buf = [0u8; 2048];
        let _ = stream.read(&mut req_buf);
        let ics = format!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:bg-1\r\nSUMMARY:后台同步会议\r\nDTSTART:{today_stamp}\r\nDURATION:PT30M\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ics}",
            ics.len()
        );
        stream.write_all(resp.as_bytes()).unwrap();
    });

    svc.upsert_calendar_account(
        CalendarAccountConfig {
            id: "sub-1".to_owned(),
            provider: CalendarProviderKind::IcsImport,
            label: "团队订阅".to_owned(),
            endpoint_url: format!("http://{addr}/team.ics"),
            auth: CalendarAuthKind::Basic {
                username: "bob".to_owned(),
                password: String::new(),
            },
            accent_rgb: [0, 0, 0],
            enabled: true,
        },
        Some("top-secret-token"),
    )
    .expect("upsert account");

    // Verify secret is in vault and NEVER persisted in plaintext JSON
    let disk_json = fs::read_to_string(&tmp_path).expect("persisted json");
    assert!(!disk_json.contains("top-secret-token"));
    assert_eq!(svc.account_summaries().len(), 1);
    assert_eq!(svc.account_summaries()[0].username, "bob");

    // start() launches background sync thread and immediately syncs configured account
    svc.start();
    server.join().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !svc.snapshot().sync_status.contains("已只读同步")
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(svc.snapshot().sync_status.contains("已只读同步"));
    assert!(svc.account_summaries()[0].healthy);
    assert!(changes.load(Ordering::SeqCst) >= 2);

    // New DailyAction handlers
    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::SetCalendarViewMode(1))));
    assert_eq!(svc.snapshot().calendar_view_mode, 1);

    assert!(svc.handle_action(&IslandAction::Daily(DailyAction::SelectHealthKind(
        HealthKind::EyeCare
    ))));
    assert_eq!(svc.snapshot().health_kind, HealthKind::EyeCare);

    svc.set_health_config(HealthReminderConfig {
        water_daily_goal_ml: 2400,
        ..HealthReminderConfig::default()
    });
    assert_eq!(svc.snapshot().health.water_goal_ml, 2400);

    // Todo sort mode: original vs reminder time ascending
    svc.handle_action(&IslandAction::Daily(DailyAction::AddTodo {
        title: "无提醒待办".to_owned(),
        repeat: TodoRepeatRule::Once,
        remind_at_unix_secs: None,
    }));
    svc.handle_action(&IslandAction::Daily(DailyAction::AddTodo {
        title: "较晚提醒".to_owned(),
        repeat: TodoRepeatRule::Once,
        remind_at_unix_secs: Some(2_000_000_200),
    }));
    svc.handle_action(&IslandAction::Daily(DailyAction::AddTodo {
        title: "最早提醒".to_owned(),
        repeat: TodoRepeatRule::Once,
        remind_at_unix_secs: Some(2_000_000_100),
    }));
    svc.handle_action(&IslandAction::Daily(DailyAction::SetTodoSortMode(1)));
    let sorted_titles: Vec<String> = svc.snapshot().todos.into_iter().map(|t| t.title).collect();
    assert_eq!(sorted_titles, vec!["最早提醒", "较晚提醒", "无提醒待办"]);

    // JumpToToday & OpenMeetingUrl
    svc.tick(cst_ts(2026, 12, 22, 10, 0));
    svc.handle_action(&IslandAction::Daily(DailyAction::StepMonth(2)));
    assert_eq!(svc.snapshot().selected_month, 2);
    svc.handle_action(&IslandAction::Daily(DailyAction::JumpToToday));
    assert_eq!(svc.snapshot().selected_year, 2026);
    assert_eq!(svc.snapshot().selected_month, 12);
    assert_eq!(svc.snapshot().selected_day, 22);

    svc.handle_action(&IslandAction::Daily(DailyAction::OpenMeetingUrl(
        "javascript:alert(1)".to_owned(),
    )));
    assert_eq!(svc.take_pending_open_url(), None);
    svc.handle_action(&IslandAction::Daily(DailyAction::OpenMeetingUrl(
        "https://vc.feishu.cn/j/123456".to_owned(),
    )));
    assert_eq!(
        svc.take_pending_open_url().as_deref(),
        Some("https://vc.feishu.cn/j/123456")
    );

    // Delete account clears summaries & vault entry
    svc.delete_calendar_account("sub-1").expect("delete account");
    assert!(svc.account_summaries().is_empty());

    svc.stop();
    let _ = fs::remove_file(&tmp_path);
}

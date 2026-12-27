//! NanoIsland v3 Page 2: Dedicated Calendar & Agenda Island.
//!
//! Splits cleanly into two focused full-width views via `calendar_view_mode`:
//! - `0`: Full-width Month Calendar (clicking any date jumps immediately to its Agenda view)
//! - `1`: Full-width Day Agenda (top overview bar + full event list + compact quick-add input)

use std::time::{SystemTime, UNIX_EPOCH};

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{
    Color, El, Icon, ScrollSpec, Spring, TextStyle, TxHandler, col, el, icon, row, spacer, text,
    text_input,
};
use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot, IslandAction,
};

use shell_ui::colors::{IslandPalette, island_rgb_color};
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{
    edit_calendar_draft, focus_calendar_draft, press_hub_action, render_quick_config_cta,
    submit_calendar_draft, wheel_scroll_list,
};
use crate::ui::model::ISLAND_PAGE_CALENDAR;

const WEEKDAY_HEADERS_ZH: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
const WEEKDAY_HEADERS_EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const DEFAULT_TZ_OFFSET_SECS: i64 = 8 * 3600;

fn press_daily(action: DailyAction) -> TxHandler {
    press_hub_action(IslandAction::Daily(action))
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0) => 29,
        2 => 28,
        _ => 30,
    }
}

fn weekday_mon0(year: i32, month: u8, day: u8) -> u8 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let (m, d) = (u64::from(month), u64::from(day));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    (days + 3).rem_euclid(7) as u8
}

fn unix_to_ymd(unix_secs: i64, tz_offset_secs: i64) -> (i32, u8, u8) {
    let z = (unix_secs + tz_offset_secs).div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m, d)
}

fn format_unix_hhmm(unix_secs: i64, tz_offset_secs: i64) -> String {
    let sec_of_day = (unix_secs + tz_offset_secs).rem_euclid(86_400);
    format!("{:02}:{:02}", sec_of_day / 3600, (sec_of_day % 3600) / 60)
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn safe_selected_ymd(snap: &DailyHealthSnapshot) -> (i32, u8, u8) {
    let year = if snap.selected_year == 0 {
        2026
    } else {
        snap.selected_year
    };
    let month = if snap.selected_month == 0 {
        1
    } else {
        snap.selected_month.clamp(1, 12)
    };
    let max_d = days_in_month(year, month);
    let day = if snap.selected_day == 0 {
        1
    } else {
        snap.selected_day.clamp(1, max_d)
    };
    (year, month, day)
}

fn provider_fallback_label(kind: CalendarProviderKind, locale: UiLocale) -> &'static str {
    match kind {
        CalendarProviderKind::Local => loc4(locale, "本地", "本地", "本地", "Local"),
        CalendarProviderKind::Feishu => loc4(locale, "飞书", "飛書", "飛書", "Feishu"),
        CalendarProviderKind::DingTalk => loc4(locale, "钉钉", "釘釘", "釘釘", "DingTalk"),
        CalendarProviderKind::WeCom => loc4(locale, "企微", "企微", "企微", "WeCom"),
        CalendarProviderKind::ICloud => "iCloud",
        CalendarProviderKind::CalDav => "CalDAV",
        CalendarProviderKind::ExchangeActiveSync => "Exchange",
        CalendarProviderKind::MailInvite => loc4(locale, "邮件邀请", "郵件邀請", "電郵邀請", "Invite"),
        CalendarProviderKind::IcsImport => "ICS",
    }
}

fn lunar_badge_text(snap: &DailyHealthSnapshot) -> String {
    if let Some(fest) = snap
        .lunar
        .festival
        .as_deref()
        .filter(|v| !v.trim().is_empty())
    {
        return fest.trim().to_owned();
    }
    if let Some(term) = snap
        .lunar
        .solar_term
        .as_deref()
        .filter(|v| !v.trim().is_empty())
    {
        return term.trim().to_owned();
    }
    snap.lunar.month_day_text.trim().to_owned()
}

fn render_mode_pill(
    key: &'static str,
    label: &'static str,
    active: bool,
    mode: u8,
    palette: &IslandPalette,
) -> El {
    el().key(key)
        .role("tab")
        .label(label)
        .px(8.0)
        .py(2.0)
        .radius(5.5)
        .fill(if active {
            palette.chip_active_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_daily(DailyAction::SetCalendarViewMode(mode)))
        .child(
            text(label)
                .font(TextStyle::new(10.5, if active { 650.0 } else { 500.0 }))
                .color(if active {
                    palette.text_primary
                } else {
                    palette.text_secondary
                }),
        )
}

fn render_top_bar(snap: &DailyHealthSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let mode_switch = row()
        .key("island-cal-mode-switch")
        .padding(1.5)
        .gap(2.0)
        .radius(7.0)
        .fill(palette.card_subtle_bg)
        .child(render_mode_pill(
            "island-cal-mode-month",
            loc4(locale, "日历", "月曆", "月曆", "Calendar"),
            snap.calendar_view_mode == 0,
            0,
            palette,
        ))
        .child(render_mode_pill(
            "island-cal-mode-list",
            loc4(locale, "日程", "行程", "日程", "Agenda"),
            snap.calendar_view_mode == 1,
            1,
            palette,
        ));

    let today_btn = row()
        .key("island-cal-jump-today")
        .role("button")
        .label(loc4(locale, "回到今天", "回到今天", "回到今日", "Jump to Today"))
        .h(21.0)
        .px(6.5)
        .gap(3.5)
        .radius(6.5)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_daily(DailyAction::JumpToToday))
        .child(icon(&MacIcon::CALENDAR_DAY, 10.5).color(palette.accent_daily))
        .child(
            text(loc4(locale, "今天", "今天", "今日", "Today"))
                .font(TextStyle::new(10.5, 580.0))
                .color(palette.accent_daily),
        );

    let refresh_lbl = loc4(locale, "刷新", "重新整理", "重新整理", "Refresh");
    let refresh_btn = row()
        .key("island-cal-refresh")
        .role("button")
        .label(loc4(
            locale,
            "刷新日历",
            "重新整理行事曆",
            "重新整理日曆",
            "Refresh Calendars",
        ))
        .h(21.0)
        .px(6.0)
        .gap(3.0)
        .radius(6.5)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_daily(DailyAction::RefreshCalendars))
        .child(icon(&MacIcon::REFRESH, 10.5).color(palette.text_secondary))
        .child(
            text(refresh_lbl)
                .font(TextStyle::new(10.0, 540.0))
                .color(palette.text_secondary),
        );

    row()
        .key("island-calendar-top-bar")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(mode_switch)
        .child(today_btn)
        .child(spacer())
        .child(refresh_btn)
}

fn render_month_nav_btn(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    delta: i32,
    palette: &IslandPalette,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(20.0, 20.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_daily(DailyAction::StepMonth(delta)))
        .child(icon(glyph, 11.0).color(palette.text_secondary))
}

struct DayCellSpec {
    year: i32,
    month: u8,
    day: u8,
    is_today: bool,
    selected: bool,
    has_event: bool,
}

fn render_calendar_day_cell(
    spec: DayCellSpec,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let DayCellSpec {
        year,
        month,
        day,
        is_today,
        selected,
        has_event,
    } = spec;
    let day_label = if matches!(locale, UiLocale::EnUs) {
        format!("{month}/{day}")
    } else {
        format!("{month}月{day}日")
    };
    let bg = if is_today && selected {
        palette.accent_daily
    } else if selected {
        palette.accent_daily.alpha(0.24)
    } else {
        Color::TRANSPARENT
    };
    let fg = if is_today && selected {
        palette.on_accent
    } else if is_today {
        palette.accent_daily
    } else if selected {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    let dot_color = if is_today && selected {
        palette.on_accent
    } else {
        palette.accent_daily
    };

    let mut cell = col()
        .key(format!("island-cal-day-{day}"))
        .role("button")
        .label(day_label)
        .grow(1.0)
        .h_full()
        .radius(7.0)
        .fill(bg)
        .hover(if is_today && selected {
            palette.accent_daily.alpha(0.88)
        } else {
            palette.pill_button_bg
        })
        .center()
        .gap(1.0)
        .hit()
        .on_press(press_daily(DailyAction::SelectDate { year, month, day }))
        .child(
            text(day.to_string())
                .font(
                    TextStyle::new(11.0, if selected || is_today { 700.0 } else { 520.0 })
                        .tabular_nums(),
                )
                .color(fg),
        );
    if is_today && !selected {
        cell = cell.border(1.0, palette.accent_daily.alpha(0.72));
    }
    if has_event {
        cell = cell.child(el().size(3.0, 3.0).radius(1.5).fill(dot_color));
    }
    cell
}

fn render_month_header(
    year: i32,
    month: u8,
    snap: &DailyHealthSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let ym_text = if matches!(locale, UiLocale::EnUs) {
        format!("{year}-{month:02}")
    } else {
        format!("{year}年{month}月")
    };
    let lunar = lunar_badge_text(snap);
    let heading_text = if lunar.is_empty() {
        ym_text
    } else {
        format!("{ym_text} · {lunar}")
    };
    row()
        .key("island-cal-month-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(render_month_nav_btn(
            "island-cal-prev-month",
            loc4(locale, "上个月", "上個月", "上個月", "Previous Month"),
            &MacIcon::CHEVRON_LEFT,
            -1,
            palette,
        ))
        .child(spacer())
        .child(
            text(heading_text)
                .font(TextStyle::new(11.5, 650.0).tabular_nums())
                .color(palette.text_primary)
                .truncate(),
        )
        .child(spacer())
        .child(render_month_nav_btn(
            "island-cal-next-month",
            loc4(locale, "下个月", "下個月", "下個月", "Next Month"),
            &MacIcon::CHEVRON_RIGHT,
            1,
            palette,
        ))
}

fn render_month_view(
    snap: &DailyHealthSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let (year, month, selected_day) = safe_selected_ymd(snap);
    let tz_offset_secs = snap
        .tz_offset_secs
        .map(i64::from)
        .unwrap_or(DEFAULT_TZ_OFFSET_SECS);
    let (today_y, today_m, today_d) = unix_to_ymd(now_unix_secs(), tz_offset_secs);
    let total_days = days_in_month(year, month);
    let lead = usize::from(weekday_mon0(year, month, 1));
    let total_cells = lead + usize::from(total_days);
    let row_count = total_cells.div_ceil(7).clamp(5, 6);
    let headers = if matches!(locale, UiLocale::EnUs) {
        WEEKDAY_HEADERS_EN
    } else {
        WEEKDAY_HEADERS_ZH
    };

    let mut week_row = row().w_full().gap(3.0);
    for wd in headers {
        week_row = week_row.child(
            el().grow(1.0).center().child(
                text(wd)
                    .font(TextStyle::new(9.5, 560.0))
                    .color(palette.text_muted),
            ),
        );
    }

    let mut grid = col().w_full().grow(1.0).min_h(0.0).gap(2.0);
    for r in 0..row_count {
        let mut r_el = row().w_full().grow(1.0).min_h(16.0).gap(3.0);
        for c in 0..7usize {
            let slot = r * 7 + c;
            if slot < lead || slot >= total_cells {
                r_el = r_el.child(el().grow(1.0).h_full());
            } else {
                let day = (slot - lead + 1) as u8;
                let spec = DayCellSpec {
                    year,
                    month,
                    day,
                    is_today: year == today_y && month == today_m && day == today_d,
                    selected: day == selected_day,
                    has_event: snap.days_with_events.contains(&day),
                };
                r_el = r_el.child(render_calendar_day_cell(spec, locale, palette));
            }
        }
        grid = grid.child(r_el);
    }

    col()
        .key("island-daily-calendar-tab")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(4.0)
        .child(render_month_header(year, month, snap, locale, palette))
        .child(week_row)
        .child(grid)
}

fn render_agenda_progress_bar(ratio: f32, palette: &IslandPalette) -> El {
    let clamped = ratio.clamp(0.0, 1.0);
    let mut track = row()
        .key("island-cal-agenda-progress")
        .w(46.0)
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);
    if clamped >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(3.5)
                .radius(1.75)
                .fill(palette.accent_daily)
                .motion(Spring::NONE),
        );
    } else if clamped > 0.005 {
        track = track
            .child(
                el().grow(clamped)
                    .h(3.5)
                    .radius(1.75)
                    .fill(palette.accent_daily)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - clamped).h(3.5));
    }
    track
}

fn render_agenda_overview_bar(
    snap: &DailyHealthSnapshot,
    visible: &[&CalendarEvent],
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let (_, month, day) = safe_selected_ymd(snap);
    let lunar = lunar_badge_text(snap);
    let date_base = if matches!(locale, UiLocale::EnUs) {
        format!("{month}/{day}")
    } else {
        format!("{month}月{day}日")
    };
    let date_text = if lunar.is_empty() {
        date_base
    } else {
        format!("{date_base} · {lunar}")
    };
    let total = visible.len();
    let count_text = if matches!(locale, UiLocale::EnUs) {
        format!("{total} events")
    } else {
        format!(
            "{} {total} {}",
            loc4(locale, "共", "共", "共", ""),
            loc4(locale, "条", "筆", "條", "")
        )
    };

    let now = now_unix_secs();
    let done = visible
        .iter()
        .filter(|e| !e.all_day && e.end_unix_secs > 0 && e.end_unix_secs <= now)
        .count();
    let ratio = if total > 0 {
        done as f32 / total as f32
    } else {
        0.0
    };

    let back_lbl = loc4(locale, "返回日历", "返回月曆", "返回月曆", "Calendar");
    let mut bar = row()
        .key("island-cal-agenda-overview")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(date_text)
                .font(TextStyle::new(11.0, 640.0).tabular_nums())
                .color(palette.text_primary)
                .truncate(),
        )
        .child(
            text(count_text)
                .font(TextStyle::new(10.0, 540.0).tabular_nums())
                .color(palette.text_muted),
        );

    if total > 0 {
        let done_lbl = if matches!(locale, UiLocale::EnUs) {
            format!("{done}/{total} done")
        } else {
            format!("已完成 {done}/{total}")
        };
        bar = bar
            .child(
                text(done_lbl)
                    .font(TextStyle::new(10.0, 540.0).tabular_nums())
                    .color(palette.accent_daily),
            )
            .child(render_agenda_progress_bar(ratio, palette));
    }

    bar.child(spacer()).child(
        row()
            .key("island-cal-back-to-month")
            .role("button")
            .label(back_lbl)
            .px(5.5)
            .py(2.0)
            .gap(2.5)
            .radius(5.5)
            .hover(palette.pill_button_bg)
            .center_y()
            .hit()
            .on_press(press_daily(DailyAction::SetCalendarViewMode(0)))
            .child(icon(&MacIcon::CHEVRON_LEFT, 9.5).color(palette.text_secondary))
            .child(
                text(back_lbl)
                    .font(TextStyle::new(10.0, 560.0))
                    .color(palette.text_secondary),
            ),
    )
}

fn render_event_row(
    idx: usize,
    ev: &CalendarEvent,
    selected: bool,
    tz_offset_secs: i64,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let accent = island_rgb_color(ev.accent_rgb, 0.95);
    let time_label = if ev.all_day {
        loc4(locale, "全天", "全天", "全日", "All Day").to_owned()
    } else if ev.end_unix_secs > ev.start_unix_secs {
        format!(
            "{}-{}",
            format_unix_hhmm(ev.start_unix_secs, tz_offset_secs),
            format_unix_hhmm(ev.end_unix_secs, tz_offset_secs)
        )
    } else {
        format_unix_hhmm(ev.start_unix_secs, tz_offset_secs)
    };
    let source_name = if ev.source_label.trim().is_empty() {
        provider_fallback_label(ev.source, locale).to_owned()
    } else {
        ev.source_label.trim().to_owned()
    };
    let meta_sub = match ev.location.trim() {
        "" => source_name,
        loc_str => format!("{loc_str} · {source_name}"),
    };

    let mut line = row()
        .key(format!("island-cal-event-{idx}"))
        .role("button")
        .label(ev.title.clone())
        .w_full()
        .px(5.0)
        .py(4.0)
        .gap(7.0)
        .radius(6.5)
        .fill(if selected {
            palette.card_subtle_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(press_daily(DailyAction::SelectEvent(ev.id.clone())))
        .child(el().size(2.5, 22.0).radius(1.25).fill(accent))
        .child(
            text(time_label)
                .font(TextStyle::new(10.5, 620.0).tabular_nums())
                .color(accent),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(ev.title.clone())
                        .font(TextStyle::new(11.5, 600.0))
                        .color(palette.text_primary)
                        .truncate(),
                )
                .child(
                    text(meta_sub)
                        .font(TextStyle::new(9.5, 480.0))
                        .color(palette.text_muted)
                        .truncate(),
                ),
        );

    if let Some(url) = ev.meeting_url.as_deref().filter(|u| !u.trim().is_empty()) {
        let join_lbl = loc4(locale, "入会", "入會", "入會", "Join");
        line = line.child(
            el().key(format!("island-cal-row-join-{idx}"))
                .role("button")
                .label(join_lbl)
                .px(7.0)
                .py(2.0)
                .radius(5.5)
                .fill(palette.accent_hud)
                .hover(palette.accent_hud.alpha(0.85))
                .center()
                .hit()
                .on_press(press_daily(DailyAction::OpenMeetingUrl(url.to_owned())))
                .child(
                    text(join_lbl)
                        .font(TextStyle::new(9.5, 660.0))
                        .color(palette.on_accent),
                ),
        );
    }
    line
}

fn render_quick_add_bar(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let hint = loc4(
        s.locale,
        "输入日程标题并回车新建…",
        "輸入行程標題並按 Enter…",
        "輸入日程標題並按 Enter…",
        "New event title…",
    );
    let add_lbl = loc4(s.locale, "新建日程", "新增行程", "新增日程", "Add Event");
    let focused = s.calendar_draft.focused;
    row()
        .key("island-cal-quick-add")
        .w_full()
        .h(25.0)
        .px(7.0)
        .gap(5.0)
        .radius(7.5)
        .fill(palette.card_subtle_bg)
        .border(
            1.0,
            if focused {
                palette.accent_daily.alpha(0.75)
            } else {
                Color::TRANSPARENT
            },
        )
        .center_y()
        .hit()
        .on_press(focus_calendar_draft())
        .child(
            text_input(&s.calendar_draft, TextStyle::new(11.0, 480.0))
                .key("island-cal-draft-input")
                .label(hint)
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .color(palette.text_primary)
                .placeholder(hint, palette.text_muted)
                .on_edit_handler(edit_calendar_draft())
                .on_submit_handler(submit_calendar_draft()),
        )
        .child(
            el().key("island-cal-draft-submit")
                .role("button")
                .label(add_lbl)
                .size(18.0, 18.0)
                .radius(5.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(submit_calendar_draft())
                .child(icon(&MacIcon::PLUS, 11.0).color(palette.accent_daily)),
        )
}

fn render_agenda_view(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let locale = s.locale;
    let tz_offset_secs = snap
        .tz_offset_secs
        .map(i64::from)
        .unwrap_or(DEFAULT_TZ_OFFSET_SECS);
    let mut visible: Vec<&CalendarEvent> = snap.day_events.iter().filter(|e| !e.ignored).collect();
    visible.sort_by_key(|e| (!e.all_day, e.start_unix_secs));

    let overview = render_agenda_overview_bar(snap, &visible, locale, palette);

    let list_area = if visible.is_empty() {
        col()
            .key("island-daily-agenda-empty")
            .w_full()
            .grow(1.0)
            .py(8.0)
            .gap(5.0)
            .center()
            .child(icon(&MacIcon::CALENDAR_DAY, 16.0).color(palette.text_muted))
            .child(
                text(loc4(
                    locale,
                    "当日暂无日程安排",
                    "當日尚無行程安排",
                    "當日暫無日程安排",
                    "No events scheduled",
                ))
                .font(TextStyle::new(11.0, 500.0))
                .color(palette.text_muted),
            )
            .child(render_quick_config_cta(
                "island-calendar-setup-btn",
                loc4(locale, "接入云日历", "接入雲端行事曆", "接入雲端日曆", "Sync Calendar"),
                ISLAND_PAGE_CALENDAR,
                palette.accent_daily,
                palette,
            ))
    } else {
        let mut rows = col().w_full().gap(2.0);
        for (idx, ev) in visible.into_iter().enumerate() {
            if idx > 0 {
                rows = rows.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.50)));
            }
            let selected = snap.selected_event_id.as_deref() == Some(ev.id.as_str());
            rows = rows.child(render_event_row(
                idx,
                ev,
                selected,
                tz_offset_secs,
                locale,
                palette,
            ));
        }
        col()
            .key("island-cal-agenda-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-cal-agenda-scroll"))
            .child(rows)
    };

    col()
        .key("island-daily-agenda-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(overview)
        .child(el().w_full().h(0.5).fill(palette.divider.alpha(0.45)))
        .child(list_area)
        .child(render_quick_add_bar(s, palette))
}

/// Renders the dedicated NanoIsland v3 Calendar & Agenda page.
pub fn render_calendar_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let body = if snap.calendar_view_mode == 1 {
        render_agenda_view(s, palette)
    } else {
        render_month_view(snap, s.locale, palette)
    };

    col()
        .key("island-page-calendar")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(snap, s.locale, palette))
        .child(body)
}

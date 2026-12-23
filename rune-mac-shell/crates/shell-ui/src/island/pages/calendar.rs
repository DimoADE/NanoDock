//! NanoIsland v3 Page 2: Dedicated Calendar Island (Month + Featured Meeting + Quick Add).
//!
//! Pure declarative Rune UI aligned with `shell-island-core::daily` snapshots and actions.

use std::time::{SystemTime, UNIX_EPOCH};

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{
    Color, El, Icon, ScrollSpec, TextStyle, TxHandler, col, el, icon, row, spacer, text, text_input,
};
use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot, IslandAction,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::{edit_calendar_draft, press_hub_action, submit_calendar_draft};

const WEEKDAY_HEADERS_ZH: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
const WEEKDAY_HEADERS_EN: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const DEFAULT_TZ_OFFSET_SECS: i64 = 8 * 3600;
const CALENDAR_CELL_H: f32 = 16.0;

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
    let year = if snap.selected_year == 0 { 2026 } else { snap.selected_year };
    let month = if snap.selected_month == 0 { 1 } else { snap.selected_month.clamp(1, 12) };
    let max_d = days_in_month(year, month);
    let day = if snap.selected_day == 0 { 1 } else { snap.selected_day.clamp(1, max_d) };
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
    if let Some(fest) = snap.lunar.festival.as_deref().filter(|v| !v.trim().is_empty()) {
        return fest.trim().to_owned();
    }
    if let Some(term) = snap.lunar.solar_term.as_deref().filter(|v| !v.trim().is_empty()) {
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
        .px(7.0)
        .py(2.5)
        .radius(6.0)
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
                .font(TextStyle::new(10.5, if active { 640.0 } else { 500.0 }))
                .color(if active {
                    palette.text_primary
                } else {
                    palette.text_secondary
                }),
        )
}

fn render_top_bar(snap: &DailyHealthSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let today_btn = row()
        .key("island-cal-jump-today")
        .role("button")
        .label(loc4(locale, "回到今天", "回到今天", "回到今日", "Jump to Today"))
        .px(6.0)
        .py(2.5)
        .gap(4.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_daily(DailyAction::JumpToToday))
        .child(icon(&MacIcon::CALENDAR_DAY, 11.5).color(palette.accent_daily))
        .child(
            text(loc4(locale, "日程", "行程", "日程", "Calendar"))
                .font(TextStyle::new(11.5, 660.0))
                .color(palette.text_primary),
        )
        .child(
            text(loc4(locale, "今", "今", "今", "Today"))
                .font(TextStyle::new(9.5, 620.0))
                .color(palette.accent_daily),
        );

    let mode_switch = row()
        .key("island-cal-mode-switch")
        .padding(1.5)
        .gap(2.0)
        .radius(7.0)
        .fill(palette.card_subtle_bg)
        .child(render_mode_pill(
            "island-cal-mode-month",
            loc4(locale, "日历", "月曆", "月曆", "Month"),
            snap.calendar_view_mode == 0,
            0,
            palette,
        ))
        .child(render_mode_pill(
            "island-cal-mode-list",
            loc4(locale, "列表", "清單", "列表", "Agenda"),
            snap.calendar_view_mode == 1,
            1,
            palette,
        ));

    let refresh_btn = el()
        .key("island-cal-refresh")
        .role("button")
        .label(loc4(
            locale,
            "刷新日历",
            "重新整理行事曆",
            "重新整理日曆",
            "Refresh Calendars",
        ))
        .size(22.0, 22.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_daily(DailyAction::RefreshCalendars))
        .child(icon(&MacIcon::REFRESH, 11.5).color(palette.text_secondary));

    row()
        .key("island-calendar-top-bar")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(today_btn)
        .child(mode_switch)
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
        .size(18.0, 18.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_daily(DailyAction::StepMonth(delta)))
        .child(icon(glyph, 10.5).color(palette.text_secondary))
}

fn render_month_pane(
    snap: &DailyHealthSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let (year, month, selected_day) = safe_selected_ymd(snap);
    let total_days = days_in_month(year, month);
    let lead = usize::from(weekday_mon0(year, month, 1));
    let total_cells = lead + usize::from(total_days);
    let headers = if matches!(locale, UiLocale::EnUs) {
        WEEKDAY_HEADERS_EN
    } else {
        WEEKDAY_HEADERS_ZH
    };
    let ym_text = if matches!(locale, UiLocale::EnUs) {
        format!("{year}-{month:02}")
    } else {
        format!("{year}年{month}月")
    };
    let lunar = lunar_badge_text(snap);

    let mut header = row()
        .w_full()
        .min_w(0.0)
        .gap(3.0)
        .center_y()
        .child(render_month_nav_btn(
            "island-cal-prev-month",
            loc4(locale, "上个月", "上個月", "上個月", "Previous Month"),
            &MacIcon::CHEVRON_LEFT,
            -1,
            palette,
        ))
        .child(
            text(ym_text)
                .font(TextStyle::new(10.5, 640.0).tabular_nums())
                .color(palette.text_primary)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if !lunar.is_empty() {
        header = header.child(
            text(lunar)
                .font(TextStyle::new(9.5, 580.0))
                .color(palette.accent_daily)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    header = header.child(spacer()).child(render_month_nav_btn(
        "island-cal-next-month",
        loc4(locale, "下个月", "下個月", "下個月", "Next Month"),
        &MacIcon::CHEVRON_RIGHT,
        1,
        palette,
    ));

    let mut week_row = row().w_full().gap(1.0);
    for wd in headers {
        week_row = week_row.child(
            el().grow(1.0).center().child(
                text(wd)
                    .font(TextStyle::new(9.5, 500.0))
                    .color(palette.text_muted),
            ),
        );
    }

    let mut grid = col().w_full().gap(0.5);
    for r in 0..total_cells.div_ceil(7).min(6) {
        let mut r_el = row().w_full().gap(1.0);
        for c in 0..7usize {
            let slot = r * 7 + c;
            if slot < lead || slot >= total_cells {
                r_el = r_el.child(el().grow(1.0).h(CALENDAR_CELL_H));
            } else {
                let day = (slot - lead + 1) as u8;
                let selected = day == selected_day;
                let has_event = snap.days_with_events.contains(&day);
                let day_label = if matches!(locale, UiLocale::EnUs) {
                    format!("{month}/{day}")
                } else {
                    format!("{month}月{day}日")
                };
                let mut cell = col()
                    .key(format!("island-cal-day-{day}"))
                    .role("button")
                    .label(day_label)
                    .grow(1.0)
                    .h(CALENDAR_CELL_H)
                    .radius(CALENDAR_CELL_H * 0.5)
                    .fill(if selected {
                        palette.accent_daily.alpha(0.24)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(palette.pill_button_bg)
                    .center()
                    .hit()
                    .on_press(press_daily(DailyAction::SelectDate { year, month, day }))
                    .child(
                        text(day.to_string())
                            .font(
                                TextStyle::new(10.0, if selected { 700.0 } else { 500.0 })
                                    .tabular_nums(),
                            )
                            .color(if selected {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            }),
                    );
                if has_event {
                    cell = cell.child(el().size(2.5, 2.5).radius(1.25).fill(if selected {
                        palette.text_primary
                    } else {
                        palette.accent_daily
                    }));
                }
                r_el = r_el.child(cell);
            }
        }
        grid = grid.child(r_el);
    }

    col()
        .key("island-daily-calendar-left")
        .w(156.0)
        .px(2.0)
        .gap(2.0)
        .child(header)
        .child(week_row)
        .child(grid)
}

fn render_featured_meeting(
    ev: &CalendarEvent,
    tz_offset_secs: i64,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let now = now_unix_secs();
    let time_str = if ev.all_day {
        loc4(locale, "全天", "全天", "全日", "All Day").to_owned()
    } else {
        format!(
            "{}-{}",
            format_unix_hhmm(ev.start_unix_secs, tz_offset_secs),
            format_unix_hhmm(ev.end_unix_secs, tz_offset_secs)
        )
    };
    let status = if !ev.all_day && ev.start_unix_secs > now {
        let mins = ((ev.start_unix_secs - now) + 59) / 60;
        if mins < 60 {
            format!(
                "{mins}{}",
                loc4(locale, "分钟后", "分鐘後", "分鐘後", "m left")
            )
        } else {
            format!(
                "{}{}",
                mins / 60,
                loc4(locale, "小时后", "小時後", "小時後", "h left")
            )
        }
    } else if !ev.all_day && ev.end_unix_secs > now {
        loc4(locale, "进行中", "進行中", "進行中", "Live").to_owned()
    } else {
        provider_fallback_label(ev.source, locale).to_owned()
    };

    let mut top = row()
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text(time_str)
                .font(TextStyle::new(12.5, 700.0).tabular_nums())
                .color(palette.accent_hud),
        )
        .child(
            text(status)
                .font(TextStyle::new(10.0, 580.0).tabular_nums())
                .color(palette.text_muted),
        )
        .child(spacer());

    if let Some(url) = ev.meeting_url.as_deref().filter(|u| !u.trim().is_empty()) {
        let join_label = loc4(locale, "入会", "入會", "入會", "Join");
        top = top.child(
            el().key("island-cal-featured-join")
                .role("button")
                .label(join_label)
                .px(8.0)
                .py(2.5)
                .radius(6.0)
                .fill(palette.accent_hud)
                .hover(palette.accent_hud.alpha(0.85))
                .center()
                .hit()
                .on_press(press_daily(DailyAction::OpenMeetingUrl(url.to_owned())))
                .child(
                    text(join_label)
                        .font(TextStyle::new(10.0, 680.0))
                        .color(palette.on_accent),
                ),
        );
    }

    col()
        .key("island-cal-featured-card")
        .w_full()
        .px(7.0)
        .py(5.0)
        .gap(2.5)
        .radius(8.0)
        .fill(palette.card_subtle_bg)
        .child(top)
        .child(
            text(ev.title.clone())
                .font(TextStyle::new(11.5, 640.0))
                .color(palette.text_primary)
                .truncate(),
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
    } else {
        format_unix_hhmm(ev.start_unix_secs, tz_offset_secs)
    };
    let mut line = row()
        .key(format!("island-cal-event-{idx}"))
        .role("button")
        .label(ev.title.clone())
        .w_full()
        .px(4.0)
        .py(3.5)
        .gap(6.0)
        .radius(6.0)
        .fill(if selected {
            palette.card_subtle_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(press_daily(DailyAction::SelectEvent(ev.id.clone())))
        .child(el().size(2.5, 16.0).radius(1.25).fill(accent))
        .child(
            text(time_label)
                .font(TextStyle::new(10.5, 580.0).tabular_nums())
                .color(accent),
        )
        .child(
            text(ev.title.clone())
                .font(TextStyle::new(11.0, 560.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if let Some(url) = ev.meeting_url.as_deref().filter(|u| !u.trim().is_empty()) {
        let join_lbl = loc4(locale, "入会", "入會", "入會", "Join");
        line = line.child(
            el().key(format!("island-cal-row-join-{idx}"))
                .role("button")
                .label(join_lbl)
                .px(6.0)
                .py(1.5)
                .radius(5.0)
                .fill(palette.accent_hud)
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
    row()
        .key("island-cal-quick-add")
        .w_full()
        .h(24.0)
        .px(6.0)
        .gap(5.0)
        .radius(7.0)
        .fill(palette.card_subtle_bg)
        .center_y()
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

fn render_agenda_pane(
    s: &NanoIslandState,
    palette: &IslandPalette,
    show_featured: bool,
) -> El {
    let snap = &s.hub.daily;
    let locale = s.locale;
    let tz_offset_secs = snap
        .tz_offset_secs
        .map(i64::from)
        .unwrap_or(DEFAULT_TZ_OFFSET_SECS);
    let mut visible: Vec<&CalendarEvent> = snap.day_events.iter().filter(|e| !e.ignored).collect();
    visible.sort_by_key(|e| (!e.all_day, e.start_unix_secs));

    let mut list = col()
        .key("island-cal-agenda-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(4.0)
        .scroll(ScrollSpec::default());

    if visible.is_empty() {
        list = list.child(
            col()
                .key("island-daily-agenda-empty")
                .w_full()
                .grow(1.0)
                .py(10.0)
                .gap(4.0)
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
                ),
        );
    } else {
        let featured_idx = if show_featured {
            visible
                .iter()
                .position(|e| !e.all_day)
                .or(Some(0))
        } else {
            None
        };
        if let Some(fi) = featured_idx {
            list = list.child(render_featured_meeting(
                visible[fi],
                tz_offset_secs,
                locale,
                palette,
            ));
        }
        for (idx, ev) in visible.into_iter().enumerate() {
            if Some(idx) == featured_idx {
                continue;
            }
            let selected = snap.selected_event_id.as_deref() == Some(ev.id.as_str());
            list = list.child(render_event_row(
                idx,
                ev,
                selected,
                tz_offset_secs,
                locale,
                palette,
            ));
        }
    }

    col()
        .key("island-daily-calendar-right")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .gap(5.0)
        .child(list)
        .child(render_quick_add_bar(s, palette))
}

/// Renders the dedicated NanoIsland v3 Calendar page.
pub fn render_calendar_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let body = if snap.calendar_view_mode == 1 {
        render_agenda_pane(s, palette, false)
    } else {
        row()
            .key("island-daily-calendar-tab")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(8.0)
            .child(render_month_pane(snap, s.locale, palette))
            .child(el().w(0.75).h_full().fill(palette.divider))
            .child(render_agenda_pane(s, palette, true))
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

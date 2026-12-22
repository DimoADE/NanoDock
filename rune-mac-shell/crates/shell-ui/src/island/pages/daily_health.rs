//! NanoIsland v2 Page 3: Calendar, Repeating Todos & Health Rhythm (Water / Sedentary / Eye Care).
//!
//! Pure declarative Rune UI aligned with `shell-island-core::daily` snapshots and actions,
//! styled with a content-first frameless layout where the island shell is the sole outer frame.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot, HealthKind, HealthState,
    IslandAction, TodoItem, TodoRepeatRule,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

const WEEKDAY_HEADERS_ZH: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
const WEEKDAY_HEADERS_EN: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
const MAX_TIMELINE_EVENTS: usize = 3;
const MAX_VISIBLE_TODOS: usize = 4;
const DEFAULT_TZ_OFFSET_SECS: i64 = 8 * 3600;
const CALENDAR_CELL_H: f32 = 16.5;

fn next_hour_unix_range() -> (i64, i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1_766_383_200, |d| d.as_secs() as i64);
    let start = ((now / 3600) + 1) * 3600;
    (start, start + 3600)
}

fn dispatch_daily(state: &mut NanoIslandState, tx: &mut Tx, action: DailyAction) {
    state.dispatch_hub_action(IslandAction::Daily(action));
    tx.wake_after(Duration::ZERO);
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

fn render_subtab(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    active: bool,
    subtab: u8,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let fg = if active { accent } else { palette.text_secondary };
    let glyph_fg = if active { accent } else { palette.text_muted };
    let underline = if active { accent } else { Color::TRANSPARENT };
    col()
        .key(key)
        .role("tab")
        .label(label)
        .px(6.0).py(2.5).gap(2.5).radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::SetSubTab(subtab));
        })
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon(glyph, 11.5).color(glyph_fg))
                .child(text(label).font(TextStyle::new(11.0, if active { 660.0 } else { 500.0 })).color(fg)),
        )
        .child(el().w(18.0).h(2.0).radius(1.0).fill(underline))
}

fn render_focus_dnd_btn(active: bool, locale: UiLocale, palette: &IslandPalette) -> El {
    let fg = if active { palette.accent_daily } else { palette.text_secondary };
    let icon_fg = if active { palette.accent_daily } else { palette.text_muted };
    row()
        .key("island-daily-focus-dnd")
        .role("switch")
        .label(if active {
            loc4(locale, "关闭专注勿扰", "關閉專注勿擾", "關閉專注勿擾", "Disable Focus DND")
        } else {
            loc4(locale, "开启专注勿扰", "開啟專注勿擾", "開啟專注勿擾", "Enable Focus DND")
        })
        .px(5.0).py(2.5).gap(3.5).radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::ToggleFocusDnd);
        })
        .child(icon(&MacIcon::MOON, 11.5).color(icon_fg))
        .child(
            text(loc4(locale, "专注勿扰", "專注勿擾", "專注勿擾", "Focus"))
                .font(TextStyle::new(10.5, if active { 640.0 } else { 520.0 }))
                .color(fg),
        )
}

fn render_top_action_icon(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    tint: Color,
    palette: &IslandPalette,
    on_press: impl Fn(&mut NanoIslandState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(20.0, 20.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, 11.0).color(tint))
}

fn render_top_bar(snap: &DailyHealthSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let mut bar = row()
        .key("island-daily-top-bar")
        .w_full().gap(3.0).center_y()
        .child(render_subtab(
            "island-daily-tab-calendar",
            loc4(locale, "日程", "行程", "日程", "Calendar"),
            &MacIcon::CALENDAR_DAY,
            snap.active_subtab == 0,
            0,
            palette.accent_daily,
            palette,
        ))
        .child(render_subtab(
            "island-daily-tab-todos",
            loc4(locale, "待办", "待辦", "待辦", "Todos"),
            &MacIcon::CHECKMARK_CIRCLE,
            snap.active_subtab == 1,
            1,
            palette.accent_hud,
            palette,
        ))
        .child(render_subtab(
            "island-daily-tab-health",
            loc4(locale, "健康", "健康", "健康", "Health"),
            &MacIcon::WATER_DROP,
            snap.active_subtab == 2,
            2,
            palette.accent_health,
            palette,
        ))
        .child(spacer());

    if snap.active_subtab == 0 {
        let quick_title = loc4(locale, "快速日程", "快速行程", "快速日程", "Quick Event");
        bar = bar
            .child(render_top_action_icon(
                "island-daily-refresh",
                loc4(locale, "刷新日历", "重新整理行事曆", "重新整理日曆", "Refresh Calendars"),
                &MacIcon::REFRESH,
                palette.text_secondary,
                palette,
                |state, tx| dispatch_daily(state, tx, DailyAction::RefreshCalendars),
            ))
            .child(render_top_action_icon(
                "island-daily-add-event",
                loc4(locale, "新建日程", "新增行程", "新增日程", "Quick Add Event"),
                &MacIcon::PLUS,
                palette.accent_daily,
                palette,
                move |state, tx| {
                    let (start_unix_secs, end_unix_secs) = next_hour_unix_range();
                    dispatch_daily(
                        state,
                        tx,
                        DailyAction::AddLocalEvent {
                            title: quick_title.to_owned(),
                            start_unix_secs,
                            end_unix_secs,
                            all_day: false,
                        },
                    );
                },
            ));
    } else if snap.active_subtab == 1 {
        let quick_todo = loc4(locale, "快速待办", "快速待辦", "快速待辦", "Quick Todo");
        bar = bar.child(render_top_action_icon(
            "island-daily-add-todo",
            loc4(locale, "新建待办", "新增待辦", "新增待辦", "Quick Add Todo"),
            &MacIcon::PLUS,
            palette.accent_hud,
            palette,
            move |state, tx| {
                dispatch_daily(
                    state,
                    tx,
                    DailyAction::AddTodo {
                        title: quick_todo.to_owned(),
                        repeat: TodoRepeatRule::Once,
                        remind_at_unix_secs: None,
                    },
                );
            },
        ));
    }

    bar.child(render_focus_dnd_btn(snap.health.focus_dnd_active, locale, palette))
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
        .size(18.0, 18.0).radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::StepMonth(delta));
        })
        .child(icon(glyph, 10.5).color(palette.text_secondary))
}

fn render_month_header(
    year: i32,
    month: u8,
    lunar_badge: String,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let ym_text = if matches!(locale, UiLocale::EnUs) {
        format!("{year}-{month:02}")
    } else {
        format!("{year}年{month}月")
    };
    let mut header = row()
        .w_full().min_w(0.0).gap(3.0).center_y()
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
    if !lunar_badge.is_empty() {
        header = header.child(
            text(lunar_badge)
                .font(TextStyle::new(9.5, 580.0))
                .color(palette.accent_daily)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    header
        .child(spacer())
        .child(render_month_nav_btn(
            "island-cal-next-month",
            loc4(locale, "下个月", "下個月", "下個月", "Next Month"),
            &MacIcon::CHEVRON_RIGHT,
            1,
            palette,
        ))
}

fn render_month_day_cell(
    year: i32,
    month: u8,
    day: u8,
    selected: bool,
    has_event: bool,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let dot_fg = if selected { palette.text_primary } else { palette.accent_daily };
    let day_label = if matches!(locale, UiLocale::EnUs) {
        format!("{month}/{day}")
    } else {
        format!("{month}月{day}日")
    };
    let mut cell = col()
        .key(format!("island-cal-day-{day}"))
        .role("button")
        .label(day_label)
        .grow(1.0).h(CALENDAR_CELL_H).radius(CALENDAR_CELL_H * 0.5)
        .fill(if selected { palette.accent_daily.alpha(0.24) } else { Color::TRANSPARENT })
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::SelectDate { year, month, day });
        })
        .child(
            text(day.to_string())
                .font(TextStyle::new(10.0, if selected { 700.0 } else { 500.0 }).tabular_nums())
                .color(if selected { palette.text_primary } else { palette.text_secondary }),
        );
    if has_event {
        cell = cell.child(el().size(2.5, 2.5).radius(1.25).fill(dot_fg));
    }
    cell
}

fn render_calendar_month_pane(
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

    let mut week_row = row().w_full().gap(1.0);
    for wd in headers {
        week_row = week_row.child(
            el().grow(1.0).center().child(
                text(wd).font(TextStyle::new(9.5, 500.0)).color(palette.text_muted),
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
                let has_event = snap.days_with_events.contains(&day);
                r_el = r_el.child(render_month_day_cell(
                    year,
                    month,
                    day,
                    day == selected_day,
                    has_event,
                    locale,
                    palette,
                ));
            }
        }
        grid = grid.child(r_el);
    }

    col()
        .key("island-daily-calendar-left")
        .w(156.0).px(2.0).gap(1.5)
        .child(render_month_header(year, month, lunar_badge_text(snap), locale, palette))
        .child(week_row)
        .child(grid)
}

fn render_event_row(
    idx: usize,
    ev: &CalendarEvent,
    selected: bool,
    tz_offset_secs: i64,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let ev_id = ev.id.clone();
    let accent = island_rgb_color(ev.accent_rgb, 0.95);
    let time_label = if ev.all_day {
        loc4(locale, "全天", "全天", "全日", "All Day").to_owned()
    } else {
        format!(
            "{}-{}",
            format_unix_hhmm(ev.start_unix_secs, tz_offset_secs),
            format_unix_hhmm(ev.end_unix_secs, tz_offset_secs),
        )
    };
    let source = if ev.source_label.trim().is_empty() {
        provider_fallback_label(ev.source, locale).to_owned()
    } else {
        ev.source_label.trim().to_owned()
    };
    let sub_meta = if ev.location.trim().is_empty() {
        source
    } else {
        format!("{} · {}", ev.location.trim(), source)
    };
    let select_prefix = loc4(locale, "选择日程", "選取行程", "選擇日程", "Select event");
    let title_row = row()
        .w_full().gap(5.0).center_y()
        .child(
            text(ev.title.clone())
                .font(TextStyle::new(11.0, if selected { 680.0 } else { 600.0 }))
                .color(palette.text_primary)
                .truncate().grow(1.0).shrink().min_w(0.0),
        )
        .child(text(time_label).font(TextStyle::new(10.5, 560.0).tabular_nums()).color(accent));

    row()
        .key(format!("island-cal-event-{idx}"))
        .role("button")
        .label(format!("{select_prefix} {}", ev.title))
        .w_full().px(4.0).py(4.0).gap(7.0).radius(7.0)
        .fill(if selected { palette.card_subtle_bg } else { Color::TRANSPARENT })
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::SelectEvent(ev_id.clone()));
        })
        .child(el().size(2.5, 22.0).radius(1.25).fill(accent))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.0).child(title_row).child(
                text(sub_meta).font(TextStyle::new(10.5, 460.0)).color(palette.text_muted).truncate(),
            ),
        )
}

fn render_calendar_agenda_pane(
    snap: &DailyHealthSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let (_, month, day) = safe_selected_ymd(snap);
    let tz_offset_secs = snap.tz_offset_secs.map(i64::from).unwrap_or(DEFAULT_TZ_OFFSET_SECS);
    let mut visible: Vec<&CalendarEvent> = snap.day_events.iter().filter(|e| !e.ignored).collect();
    visible.sort_by_key(|e| (!e.all_day, e.start_unix_secs));

    let date_title = if matches!(locale, UiLocale::EnUs) {
        format!("{month:02}/{day:02}")
    } else {
        format!("{month}月{day}日")
    };
    let count_label = if matches!(locale, UiLocale::EnUs) {
        format!("{}", visible.len())
    } else {
        format!("{} 項", visible.len()).replace('項', loc4(locale, "项", "項", "項", ""))
    };

    let day_header = row()
        .key("island-daily-selected-day-card")
        .w_full().px(4.0).py(2.0).gap(6.0).center_y()
        .child(text(date_title).font(TextStyle::new(12.5, 680.0).tabular_nums()).color(palette.text_primary))
        .child(
            text(lunar_badge_text(snap))
                .font(TextStyle::new(10.5, 560.0))
                .color(palette.accent_daily)
                .truncate().grow(1.0).shrink().min_w(0.0),
        )
        .child(text(count_label).font(TextStyle::new(10.5, 520.0).tabular_nums()).color(palette.text_muted));

    let mut list = col()
        .w_full().grow(1.0).gap(4.0)
        .child(day_header)
        .child(el().w_full().h(0.75).fill(palette.divider));
    if visible.is_empty() {
        list = list.child(
            col()
                .key("island-daily-agenda-empty")
                .w_full().grow(1.0).py(8.0).gap(4.0)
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
        for (idx, ev) in visible.into_iter().take(MAX_TIMELINE_EVENTS).enumerate() {
            if idx > 0 {
                list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
            }
            let selected = snap.selected_event_id.as_deref() == Some(ev.id.as_str());
            list = list.child(render_event_row(idx, ev, selected, tz_offset_secs, locale, palette));
        }
    }
    list.key("island-daily-calendar-right").grow(1.0).shrink().min_w(0.0)
}

fn render_calendar_tab(
    snap: &DailyHealthSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    row()
        .key("island-daily-calendar-tab")
        .w_full().grow(1.0).gap(8.0)
        .child(render_calendar_month_pane(snap, locale, palette))
        .child(el().w(0.75).h_full().fill(palette.divider))
        .child(render_calendar_agenda_pane(snap, locale, palette))
}

fn repeat_badge_label(rule: TodoRepeatRule, locale: UiLocale) -> Option<&'static str> {
    match rule {
        TodoRepeatRule::Once => None,
        TodoRepeatRule::Daily => Some(loc4(locale, "每天", "每天", "每日", "Daily")),
        TodoRepeatRule::WeeklyMask(_) => Some(loc4(locale, "每周", "每週", "每週", "Weekly")),
    }
}

fn render_todo_checkbox(
    idx: usize,
    todo: &TodoItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let toggle_id = todo.id.clone();
    let label = if todo.completed {
        format!("{} {}", loc4(locale, "取消完成", "取消完成", "取消完成", "Uncheck"), todo.title)
    } else {
        format!("{} {}", loc4(locale, "完成待办", "完成待辦", "完成待辦", "Complete"), todo.title)
    };
    el().key(format!("island-todo-check-{idx}"))
        .role("checkbox")
        .label(label)
        .size(17.0, 17.0).radius(8.5)
        .fill(if todo.completed { palette.accent_daily } else { Color::TRANSPARENT })
        .border(1.4, if todo.completed { palette.accent_daily } else { palette.text_muted })
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::ToggleTodo(toggle_id.clone()));
        })
        .child(if todo.completed {
            icon(&MacIcon::CHECKMARK, 10.0).color(palette.on_accent)
        } else {
            el().size(1.0, 1.0)
        })
}

fn render_todo_row(
    idx: usize,
    todo: &TodoItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let delete_id = todo.id.clone();
    let mut content = row()
        .key(format!("island-todo-row-{idx}"))
        .w_full().px(6.0).py(4.0).gap(7.0).radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(render_todo_checkbox(idx, todo, locale, palette))
        .child(
            text(todo.title.clone())
                .font(TextStyle::new(11.5, if todo.completed { 460.0 } else { 580.0 }))
                .color(if todo.completed { palette.text_muted } else { palette.text_primary })
                .truncate().grow(1.0).shrink().min_w(0.0),
        );

    if let Some(tag) = repeat_badge_label(todo.repeat, locale) {
        content = content.child(
            text(tag).font(TextStyle::new(10.0, 580.0)).color(palette.accent_daily),
        );
    }
    if todo.remind_at_unix_secs.is_some() {
        content = content.child(icon(&MacIcon::BELL, 11.0).color(palette.accent_warning));
    }
    let del_prefix = loc4(locale, "删除待办", "刪除待辦", "刪除待辦", "Delete todo");
    content.child(
        el().key(format!("island-todo-delete-{idx}"))
            .role("button")
            .label(format!("{del_prefix} {}", todo.title))
            .size(20.0, 20.0).radius(6.0)
            .hover(palette.accent_danger.alpha(0.20))
            .center()
            .hit()
            .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                dispatch_daily(state, tx, DailyAction::DeleteTodo(delete_id.clone()));
            })
            .child(icon(&MacIcon::TRASH, 11.0).color(palette.text_muted)),
    )
}

fn render_todos_tab(
    snap: &DailyHealthSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    if snap.todos.is_empty() {
        return col()
            .key("island-daily-todos-empty")
            .w_full().grow(1.0).py(12.0).gap(5.0)
            .center()
            .child(icon(&MacIcon::CHECKMARK_CIRCLE, 18.0).color(palette.accent_hud))
            .child(
                text(loc4(
                    locale,
                    "暂无重复待办，专注当下",
                    "尚無待辦事項，專注當下",
                    "暫無待辦事項，專注當下",
                    "No todos yet — stay focused",
                ))
                .font(TextStyle::new(11.5, 560.0))
                .color(palette.text_muted),
            );
    }

    let mut list = col().key("island-daily-todos-tab").w_full().grow(1.0).gap(2.0);
    for (idx, todo) in snap.todos.iter().take(MAX_VISIBLE_TODOS).enumerate() {
        if idx > 0 {
            list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
        }
        list = list.child(render_todo_row(idx, todo, locale, palette));
    }
    list
}

fn render_water_progress_bar(ratio: f32, palette: &IslandPalette) -> El {
    let clamped = ratio.clamp(0.0, 1.0);
    let mut track = row().key("island-health-water-track").w_full().h(4.0).radius(2.0).fill(palette.progress_track);
    if clamped > 0.001 {
        track = track.child(el().key("island-health-water-fill").h_full().grow(clamped).radius(2.0).fill(palette.accent_health));
    }
    if clamped < 0.999 {
        track = track.child(el().h_full().grow(1.0 - clamped));
    }
    track
}

fn render_water_actions(cup: u32, locale: UiLocale, palette: &IslandPalette) -> El {
    let add_text = format!("{} +{cup}ml", loc4(locale, "喝一杯", "喝一杯", "飲一杯", "Drink"));
    let add_btn = row()
        .key("island-health-water-add")
        .role("button")
        .label(add_text.clone())
        .px(6.0).py(3.5).gap(4.0).radius(6.0)
        .hover(palette.accent_health.alpha(0.18))
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::LogWater(cup));
        })
        .child(icon(&MacIcon::PLUS, 10.5).color(palette.accent_health))
        .child(text(add_text).font(TextStyle::new(10.5, 620.0).tabular_nums()).color(palette.accent_health));
    let undo_btn = row()
        .key("island-health-water-undo")
        .role("button")
        .label(loc4(locale, "撤销最近一次饮水记录", "復原最近一次飲水紀錄", "還原最近一次飲水記錄", "Undo last water log"))
        .px(6.0).py(3.5).gap(3.0).radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::UndoWater);
        })
        .child(icon(&MacIcon::UNDO, 10.5).color(palette.text_muted))
        .child(text(loc4(locale, "撤销", "復原", "還原", "Undo")).font(TextStyle::new(10.5, 520.0)).color(palette.text_secondary));
    row().w_full().gap(6.0).center_y().child(add_btn).child(spacer()).child(undo_btn)
}

fn render_water_section(health: &HealthState, locale: UiLocale, palette: &IslandPalette) -> El {
    let goal = if health.water_goal_ml > 0 { health.water_goal_ml } else { 2000 };
    let cup = if health.water_cup_ml > 0 { health.water_cup_ml } else { 250 };
    let ratio = (health.water_drank_ml as f32 / goal as f32).clamp(0.0, 1.0);
    let pct = (ratio * 100.0).round() as u32;
    let header = row()
        .w_full().gap(5.0).center_y()
        .child(icon(&MacIcon::WATER_DROP, 13.0).color(palette.accent_health))
        .child(
            text(loc4(locale, "饮水进度", "飲水進度", "飲水進度", "Hydration"))
                .font(TextStyle::new(11.5, 620.0))
                .color(palette.text_primary),
        )
        .child(spacer())
        .child(text(format!("{pct}%")).font(TextStyle::new(11.0, 640.0).tabular_nums()).color(palette.accent_health));

    col()
        .key("island-health-water-card")
        .grow(1.0).shrink().min_w(0.0).px(4.0).py(4.0).gap(7.0)
        .child(header)
        .child(text(format!("{} / {} ml", health.water_drank_ml, goal)).font(TextStyle::new(14.0, 700.0).tabular_nums()).color(palette.text_primary))
        .child(render_water_progress_bar(ratio, palette))
        .child(render_water_actions(cup, locale, palette))
}

struct RestRowSpec {
    key: &'static str,
    title: &'static str,
    mins: u32,
    glyph: &'static Icon,
    accent: Color,
    kind: HealthKind,
}

fn render_rest_row(spec: RestRowSpec, locale: UiLocale, palette: &IslandPalette) -> El {
    let ack_text = loc4(locale, "已休息", "已休息", "已休息", "Done");
    let ack_label = if matches!(locale, UiLocale::EnUs) {
        format!("Acknowledge {}", spec.title)
    } else {
        format!("{}{}{ack_text}", loc4(locale, "确认", "確認", "確認", ""), spec.title)
    };
    let remind_text = if matches!(locale, UiLocale::EnUs) {
        format!("In {} min", spec.mins)
    } else {
        format!("{} {}", spec.mins, loc4(locale, "分钟后提醒", "分鐘後提醒", "分鐘後提醒", ""))
    };
    let kind = spec.kind;
    let ack_btn = el()
        .key(format!("{}-ack", spec.key))
        .role("button")
        .label(ack_label)
        .px(6.0).py(3.0).radius(6.0)
        .hover(spec.accent.alpha(0.18))
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::AckHealthReminder(kind));
        })
        .child(text(ack_text).font(TextStyle::new(10.5, 620.0)).color(spec.accent));

    row()
        .key(spec.key)
        .w_full().px(4.0).py(6.0).gap(8.0).radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(icon(spec.glyph, 14.0).color(spec.accent))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.5)
                .child(text(spec.title).font(TextStyle::new(11.0, 620.0)).color(palette.text_primary).truncate())
                .child(text(remind_text).font(TextStyle::new(10.5, 480.0).tabular_nums()).color(palette.text_muted).truncate()),
        )
        .child(ack_btn)
}

fn render_health_tab(health: &HealthState, locale: UiLocale, palette: &IslandPalette) -> El {
    let rest_col = col()
        .key("island-health-rest-col")
        .grow(1.0).shrink().min_w(0.0).gap(4.0)
        .child(render_rest_row(
            RestRowSpec {
                key: "island-health-sedentary",
                title: loc4(locale, "久坐提醒", "久坐提醒", "久坐提醒", "Stand Break"),
                mins: health.next_sedentary_mins,
                glyph: &MacIcon::TIMER_RING,
                accent: palette.accent_warning,
                kind: HealthKind::Sedentary,
            },
            locale,
            palette,
        ))
        .child(el().w_full().h(0.75).fill(palette.divider))
        .child(render_rest_row(
            RestRowSpec {
                key: "island-health-eyecare",
                title: loc4(locale, "护眼 20-20-20", "護眼 20-20-20", "護眼 20-20-20", "Eye Care 20-20-20"),
                mins: health.next_eye_care_mins,
                glyph: &MacIcon::EYE,
                accent: palette.accent_health,
                kind: HealthKind::EyeCare,
            },
            locale,
            palette,
        ));

    row()
        .key("island-daily-health-tab")
        .w_full().grow(1.0).gap(10.0)
        .child(render_water_section(health, locale, palette))
        .child(el().w(0.75).h_full().fill(palette.divider))
        .child(rest_col)
}

/// Renders the NanoIsland v2 Calendar, Repeating Todos & Health Rhythm page.
pub fn render_daily_health_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let locale = s.locale;
    let body = match snap.active_subtab {
        1 => render_todos_tab(snap, locale, palette),
        2 => render_health_tab(&snap.health, locale, palette),
        _ => render_calendar_tab(snap, locale, palette),
    };
    let scroll_body = col()
        .key(format!("island-daily-scroll-{}", snap.active_subtab))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body);
    col()
        .key("island-page-daily-health")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(4.0)
        .child(render_top_bar(snap, locale, palette))
        .child(scroll_body)
}

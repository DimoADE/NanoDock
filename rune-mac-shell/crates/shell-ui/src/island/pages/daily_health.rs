//! NanoIsland v2 Page 3: Calendar, Repeating Todos & Health Rhythm (Water / Sedentary / Eye Care).
//!
//! Pure declarative Rune UI aligned with `shell-island-core::daily` snapshots and actions.

use std::time::Duration;

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot, HealthKind, HealthState,
    IslandAction, TodoItem, TodoRepeatRule,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::island::state::NanoIslandState;

const WEEKDAY_HEADERS: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
const MAX_TIMELINE_EVENTS: usize = 3;
const MAX_VISIBLE_TODOS: usize = 4;
const DEFAULT_TZ_OFFSET_SECS: i64 = 8 * 3600;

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

fn format_unix_hhmm(unix_secs: i64) -> String {
    let sec_of_day = (unix_secs + DEFAULT_TZ_OFFSET_SECS).rem_euclid(86_400);
    format!("{:02}:{:02}", sec_of_day / 3600, (sec_of_day % 3600) / 60)
}

fn safe_selected_ymd(snap: &DailyHealthSnapshot) -> (i32, u8, u8) {
    let year = if snap.selected_year == 0 { 2026 } else { snap.selected_year };
    let month = if snap.selected_month == 0 { 1 } else { snap.selected_month.clamp(1, 12) };
    let max_d = days_in_month(year, month);
    let day = if snap.selected_day == 0 { 1 } else { snap.selected_day.clamp(1, max_d) };
    (year, month, day)
}

fn provider_fallback_label(kind: CalendarProviderKind) -> &'static str {
    match kind {
        CalendarProviderKind::Local => "本地",
        CalendarProviderKind::Feishu => "飞书",
        CalendarProviderKind::DingTalk => "钉钉",
        CalendarProviderKind::WeCom => "企微",
        CalendarProviderKind::ICloud => "iCloud",
        CalendarProviderKind::CalDav => "CalDAV",
        CalendarProviderKind::ExchangeActiveSync => "Exchange",
        CalendarProviderKind::MailInvite => "邮件邀请",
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

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    active: bool,
    subtab: u8,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let bg = if active { palette.chip_active_bg } else { palette.card_subtle_bg };
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    row()
        .key(key)
        .role("tab")
        .label(label)
        .px(8.0).py(3.5).gap(4.5).radius(8.5)
        .fill(bg)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::SetSubTab(subtab));
        })
        .child(icon(glyph, 11.5).color(if active { accent } else { palette.text_muted }))
        .child(text(label).font(TextStyle::new(11.0, if active { 640.0 } else { 520.0 })).color(fg))
}

fn render_focus_dnd_pill(active: bool, palette: &IslandPalette) -> El {
    let bg = if active { palette.accent_daily.alpha(0.24) } else { palette.pill_button_bg };
    let border = if active { palette.accent_daily.alpha(0.60) } else { palette.surface_border.alpha(0.55) };
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    let icon_fg = if active { palette.accent_daily } else { palette.text_muted };
    row()
        .key("island-daily-focus-dnd")
        .role("switch")
        .label(if active { "关闭专注勿扰" } else { "开启专注勿扰" })
        .px(8.0).py(3.5).gap(4.5).radius(10.0)
        .fill(bg)
        .border(0.75, border)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::ToggleFocusDnd);
        })
        .child(icon(&MacIcon::MOON, 11.5).color(icon_fg))
        .child(text("专注勿扰").font(TextStyle::new(10.5, if active { 620.0 } else { 520.0 })).color(fg))
}

fn render_top_bar(snap: &DailyHealthSnapshot, palette: &IslandPalette) -> El {
    row()
        .key("island-daily-top-bar")
        .w_full().gap(5.0).center_y()
        .child(render_subtab_chip(
            "island-daily-tab-calendar", "日程", &MacIcon::CALENDAR_DAY,
            snap.active_subtab == 0, 0, palette.accent_daily, palette,
        ))
        .child(render_subtab_chip(
            "island-daily-tab-todos", "待办", &MacIcon::CHECKMARK_CIRCLE,
            snap.active_subtab == 1, 1, palette.accent_hud, palette,
        ))
        .child(render_subtab_chip(
            "island-daily-tab-health", "健康", &MacIcon::WATER_DROP,
            snap.active_subtab == 2, 2, palette.accent_health, palette,
        ))
        .child(spacer())
        .child(render_focus_dnd_pill(snap.health.focus_dnd_active, palette))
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

fn render_month_header(year: i32, month: u8, lunar_badge: String, palette: &IslandPalette) -> El {
    let mut header = row()
        .w_full().gap(3.0).center_y()
        .child(render_month_nav_btn("island-cal-prev-month", "上个月", &MacIcon::CHEVRON_LEFT, -1, palette))
        .child(
            text(format!("{year}年{month}月"))
                .font(TextStyle::new(10.5, 640.0).tabular_nums())
                .color(palette.text_primary)
                .truncate(),
        );
    if !lunar_badge.is_empty() {
        header = header.child(
            el().px(4.0).py(1.0).radius(5.0).fill(palette.accent_daily.alpha(0.18)).child(
                text(lunar_badge).font(TextStyle::new(10.5, 560.0)).color(palette.accent_daily).truncate(),
            ),
        );
    }
    header
        .child(spacer())
        .child(render_month_nav_btn("island-cal-next-month", "下个月", &MacIcon::CHEVRON_RIGHT, 1, palette))
}

fn render_month_day_cell(
    year: i32,
    month: u8,
    day: u8,
    selected: bool,
    has_event: bool,
    palette: &IslandPalette,
) -> El {
    let dot_fg = if selected { palette.text_primary } else { palette.accent_daily };
    let mut cell = col()
        .key(format!("island-cal-day-{day}"))
        .role("button")
        .label(format!("{month}月{day}日"))
        .grow(1.0).h(18.0).radius(6.0)
        .fill(if selected { palette.accent_daily.alpha(0.32) } else { Color::TRANSPARENT })
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::SelectDate { year, month, day });
        })
        .child(
            text(day.to_string())
                .font(TextStyle::new(10.5, if selected { 700.0 } else { 500.0 }).tabular_nums())
                .color(if selected { palette.text_primary } else { palette.text_secondary }),
        );
    if has_event {
        cell = cell.child(el().size(3.0, 3.0).radius(1.5).fill(dot_fg));
    }
    cell
}

fn render_calendar_month_pane(snap: &DailyHealthSnapshot, palette: &IslandPalette) -> El {
    let (year, month, selected_day) = safe_selected_ymd(snap);
    let total_days = days_in_month(year, month);
    let lead = usize::from(weekday_mon0(year, month, 1));
    let total_cells = lead + usize::from(total_days);

    let mut week_row = row().w_full().gap(1.0);
    for wd in WEEKDAY_HEADERS {
        week_row = week_row.child(
            el().grow(1.0).center().child(text(wd).font(TextStyle::new(10.5, 520.0)).color(palette.text_muted)),
        );
    }

    let mut grid = col().w_full().gap(1.0);
    for r in 0..total_cells.div_ceil(7).min(6) {
        let mut r_el = row().w_full().gap(1.0);
        for c in 0..7usize {
            let slot = r * 7 + c;
            if slot < lead || slot >= total_cells {
                r_el = r_el.child(el().grow(1.0).h(18.0));
            } else {
                let day = (slot - lead + 1) as u8;
                let has_event = snap.days_with_events.contains(&day);
                r_el = r_el.child(render_month_day_cell(year, month, day, day == selected_day, has_event, palette));
            }
        }
        grid = grid.child(r_el);
    }

    col()
        .key("island-daily-calendar-left")
        .w(158.0).padding(6.0).gap(3.0).radius(11.0).continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border)
        .child(render_month_header(year, month, lunar_badge_text(snap), palette))
        .child(week_row)
        .child(grid)
}

fn render_event_row(idx: usize, ev: &CalendarEvent, selected: bool, palette: &IslandPalette) -> El {
    let ev_id = ev.id.clone();
    let accent = island_rgb_color(ev.accent_rgb, 0.95);
    let time_label = if ev.all_day {
        "全天".to_owned()
    } else {
        format!("{}-{}", format_unix_hhmm(ev.start_unix_secs), format_unix_hhmm(ev.end_unix_secs))
    };
    let source = if ev.source_label.trim().is_empty() {
        provider_fallback_label(ev.source).to_owned()
    } else {
        ev.source_label.trim().to_owned()
    };
    let sub_meta = if ev.location.trim().is_empty() {
        source
    } else {
        format!("{} · {}", ev.location.trim(), source)
    };
    let title_row = row()
        .w_full().gap(5.0).center_y()
        .child(
            text(ev.title.clone())
                .font(TextStyle::new(11.0, 620.0))
                .color(palette.text_primary)
                .truncate().grow(1.0).shrink().min_w(0.0),
        )
        .child(text(time_label).font(TextStyle::new(10.5, 560.0).tabular_nums()).color(accent));

    row()
        .key(format!("island-cal-event-{idx}"))
        .role("button")
        .label(format!("选择日程 {}", ev.title))
        .w_full().px(6.0).py(4.0).gap(6.0).radius(8.5)
        .fill(if selected { palette.chip_active_bg } else { palette.card_subtle_bg })
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::SelectEvent(ev_id.clone()));
        })
        .child(el().size(3.0, 22.0).radius(1.5).fill(accent))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.0).child(title_row).child(
                text(sub_meta).font(TextStyle::new(10.5, 460.0)).color(palette.text_muted).truncate(),
            ),
        )
}

fn render_calendar_agenda_pane(snap: &DailyHealthSnapshot, palette: &IslandPalette) -> El {
    let (_, month, day) = safe_selected_ymd(snap);
    let mut visible: Vec<&CalendarEvent> = snap.day_events.iter().filter(|e| !e.ignored).collect();
    visible.sort_by_key(|e| (!e.all_day, e.start_unix_secs));

    let day_banner = row()
        .key("island-daily-selected-day-card")
        .w_full().px(8.0).py(5.0).gap(6.0).radius(9.5)
        .fill(palette.accent_daily.alpha(0.14))
        .border(0.75, palette.accent_daily.alpha(0.32))
        .center_y()
        .child(text(format!("{month}月{day}日")).font(TextStyle::new(12.5, 680.0).tabular_nums()).color(palette.text_primary))
        .child(
            text(lunar_badge_text(snap))
                .font(TextStyle::new(10.5, 520.0))
                .color(palette.accent_daily)
                .truncate().grow(1.0).shrink().min_w(0.0),
        )
        .child(text(format!("{} 项", visible.len())).font(TextStyle::new(10.5, 580.0).tabular_nums()).color(palette.text_secondary));

    let mut list = col().w_full().grow(1.0).gap(4.0).child(day_banner);
    if visible.is_empty() {
        list = list.child(
            col()
                .key("island-daily-agenda-empty")
                .w_full().grow(1.0).padding(8.0).gap(4.0).radius(9.5)
                .fill(palette.card_subtle_bg)
                .center()
                .child(icon(&MacIcon::CALENDAR_DAY, 16.0).color(palette.text_muted))
                .child(text("当日暂无日程安排").font(TextStyle::new(11.0, 520.0)).color(palette.text_muted)),
        );
    } else {
        for (idx, ev) in visible.into_iter().take(MAX_TIMELINE_EVENTS).enumerate() {
            let selected = snap.selected_event_id.as_deref() == Some(ev.id.as_str());
            list = list.child(render_event_row(idx, ev, selected, palette));
        }
    }
    list.key("island-daily-calendar-right").grow(1.0).shrink().min_w(0.0)
}

fn render_calendar_tab(snap: &DailyHealthSnapshot, palette: &IslandPalette) -> El {
    row()
        .key("island-daily-calendar-tab")
        .w_full().grow(1.0).gap(8.0)
        .child(render_calendar_month_pane(snap, palette))
        .child(render_calendar_agenda_pane(snap, palette))
}

fn repeat_badge_label(rule: TodoRepeatRule) -> Option<&'static str> {
    match rule {
        TodoRepeatRule::Once => None,
        TodoRepeatRule::Daily => Some("每天"),
        TodoRepeatRule::WeeklyMask(_) => Some("每周"),
    }
}

fn render_todo_checkbox(idx: usize, todo: &TodoItem, palette: &IslandPalette) -> El {
    let toggle_id = todo.id.clone();
    let label = if todo.completed { format!("取消完成 {}", todo.title) } else { format!("完成待办 {}", todo.title) };
    el().key(format!("island-todo-check-{idx}"))
        .role("checkbox")
        .label(label)
        .size(18.0, 18.0).radius(9.0)
        .fill(if todo.completed { palette.accent_daily } else { Color::TRANSPARENT })
        .border(1.4, if todo.completed { palette.accent_daily } else { palette.text_muted })
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::ToggleTodo(toggle_id.clone()));
        })
        .child(if todo.completed { icon(&MacIcon::CHECKMARK, 10.5).color(palette.surface_bg) } else { el().size(1.0, 1.0) })
}

fn render_todo_row(idx: usize, todo: &TodoItem, palette: &IslandPalette) -> El {
    let delete_id = todo.id.clone();
    let mut content = row()
        .key(format!("island-todo-row-{idx}"))
        .w_full().px(7.0).py(4.5).gap(7.0).radius(9.5)
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border.alpha(0.65))
        .center_y()
        .child(render_todo_checkbox(idx, todo, palette))
        .child(
            text(todo.title.clone())
                .font(TextStyle::new(11.5, if todo.completed { 460.0 } else { 580.0 }))
                .color(if todo.completed { palette.text_muted } else { palette.text_primary })
                .truncate().grow(1.0).shrink().min_w(0.0),
        );

    if let Some(tag) = repeat_badge_label(todo.repeat) {
        content = content.child(
            el().px(5.5).py(1.5).radius(6.0).fill(palette.accent_daily.alpha(0.18)).child(
                text(tag).font(TextStyle::new(10.5, 580.0)).color(palette.accent_daily),
            ),
        );
    }
    if todo.remind_at_unix_secs.is_some() {
        content = content.child(icon(&MacIcon::BELL, 11.5).color(palette.accent_warning));
    }
    content.child(
        el().key(format!("island-todo-delete-{idx}"))
            .role("button")
            .label(format!("删除待办 {}", todo.title))
            .size(20.0, 20.0).radius(6.0)
            .fill(palette.pill_button_bg)
            .hover(palette.accent_danger.alpha(0.22))
            .center()
            .hit()
            .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                dispatch_daily(state, tx, DailyAction::DeleteTodo(delete_id.clone()));
            })
            .child(icon(&MacIcon::TRASH, 11.0).color(palette.text_muted)),
    )
}

fn render_todos_tab(snap: &DailyHealthSnapshot, palette: &IslandPalette) -> El {
    if snap.todos.is_empty() {
        return col()
            .key("island-daily-todos-empty")
            .w_full().grow(1.0).padding(12.0).gap(5.0).radius(12.0).continuous_corners()
            .fill(palette.card_subtle_bg)
            .border(0.75, palette.surface_border)
            .center()
            .child(icon(&MacIcon::CHECKMARK_CIRCLE, 18.0).color(palette.accent_hud))
            .child(text("暂无重复待办，专注当下").font(TextStyle::new(11.5, 580.0)).color(palette.text_secondary));
    }

    let mut list = col().key("island-daily-todos-tab").w_full().grow(1.0).gap(4.0);
    for (idx, todo) in snap.todos.iter().take(MAX_VISIBLE_TODOS).enumerate() {
        list = list.child(render_todo_row(idx, todo, palette));
    }
    list
}

fn render_water_progress_bar(ratio: f32, palette: &IslandPalette) -> El {
    let clamped = ratio.clamp(0.0, 1.0);
    let mut track = row().key("island-health-water-track").w_full().h(7.0).radius(3.5).fill(palette.progress_track);
    if clamped > 0.001 {
        track = track.child(el().key("island-health-water-fill").h_full().grow(clamped).radius(3.5).fill(palette.accent_health));
    }
    if clamped < 0.999 {
        track = track.child(el().h_full().grow(1.0 - clamped));
    }
    track
}

fn render_water_actions(cup: u32, palette: &IslandPalette) -> El {
    let add_btn = row()
        .key("island-health-water-add")
        .role("button")
        .label(format!("喝一杯 +{cup}ml"))
        .grow(1.0).px(7.0).py(4.0).gap(4.0).radius(8.0)
        .fill(palette.accent_health.alpha(0.22))
        .hover(palette.accent_health.alpha(0.34))
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::LogWater(cup));
        })
        .child(icon(&MacIcon::PLUS, 10.5).color(palette.accent_health))
        .child(text(format!("喝一杯 +{cup}ml")).font(TextStyle::new(10.5, 620.0).tabular_nums()).color(palette.text_primary));
    let undo_btn = row()
        .key("island-health-water-undo")
        .role("button")
        .label("撤销最近一次饮水记录")
        .px(7.0).py(4.0).gap(3.0).radius(8.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::UndoWater);
        })
        .child(icon(&MacIcon::UNDO, 10.5).color(palette.text_secondary))
        .child(text("撤销").font(TextStyle::new(10.5, 560.0)).color(palette.text_secondary));
    row().w_full().gap(5.0).center_y().child(add_btn).child(undo_btn)
}

fn render_water_card(health: &HealthState, palette: &IslandPalette) -> El {
    let goal = if health.water_goal_ml > 0 { health.water_goal_ml } else { 2000 };
    let cup = if health.water_cup_ml > 0 { health.water_cup_ml } else { 250 };
    let ratio = (health.water_drank_ml as f32 / goal as f32).clamp(0.0, 1.0);
    let pct = (ratio * 100.0).round() as u32;
    let header = row()
        .w_full().gap(5.0).center_y()
        .child(icon(&MacIcon::WATER_DROP, 13.5).color(palette.accent_health))
        .child(text("饮水进度").font(TextStyle::new(11.5, 620.0)).color(palette.text_primary))
        .child(spacer())
        .child(text(format!("{pct}%")).font(TextStyle::new(11.0, 640.0).tabular_nums()).color(palette.accent_health));

    col()
        .key("island-health-water-card")
        .grow(1.0).shrink().min_w(0.0).padding(9.0).gap(6.0).radius(12.0).continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border)
        .child(header)
        .child(text(format!("{} / {} ml", health.water_drank_ml, goal)).font(TextStyle::new(13.5, 700.0).tabular_nums()).color(palette.text_primary))
        .child(render_water_progress_bar(ratio, palette))
        .child(render_water_actions(cup, palette))
}

fn render_rest_tile(
    key: &'static str,
    title: &'static str,
    mins: u32,
    glyph: &'static Icon,
    accent: Color,
    kind: HealthKind,
    palette: &IslandPalette,
) -> El {
    let ack_btn = el()
        .key(format!("{key}-ack"))
        .role("button")
        .label(format!("确认{title}已休息"))
        .px(7.0).py(3.5).radius(7.5)
        .fill(accent.alpha(0.20))
        .hover(accent.alpha(0.32))
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_daily(state, tx, DailyAction::AckHealthReminder(kind));
        })
        .child(text("已休息").font(TextStyle::new(10.5, 620.0)).color(palette.text_primary));

    row()
        .key(key)
        .w_full().padding(7.0).gap(6.0).radius(10.0)
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border)
        .center_y()
        .child(el().size(24.0, 24.0).radius(8.0).fill(accent.alpha(0.18)).center().child(icon(glyph, 13.0).color(accent)))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.0)
                .child(text(title).font(TextStyle::new(11.0, 620.0)).color(palette.text_primary).truncate())
                .child(text(format!("{mins} 分钟后提醒")).font(TextStyle::new(10.5, 480.0).tabular_nums()).color(palette.text_muted).truncate()),
        )
        .child(ack_btn)
}

fn render_health_tab(health: &HealthState, palette: &IslandPalette) -> El {
    let rest_col = col()
        .key("island-health-rest-col")
        .grow(1.0).shrink().min_w(0.0).gap(6.0)
        .child(render_rest_tile("island-health-sedentary", "久坐提醒", health.next_sedentary_mins, &MacIcon::TIMER_RING, palette.accent_warning, HealthKind::Sedentary, palette))
        .child(render_rest_tile("island-health-eyecare", "护眼 20-20-20", health.next_eye_care_mins, &MacIcon::EYE, palette.accent_health, HealthKind::EyeCare, palette));

    row()
        .key("island-daily-health-tab")
        .w_full().grow(1.0).gap(8.0)
        .child(render_water_card(health, palette))
        .child(rest_col)
}

/// Renders the NanoIsland v2 Calendar, Repeating Todos & Health Rhythm page.
pub fn render_daily_health_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let body = match snap.active_subtab {
        1 => render_todos_tab(snap, palette),
        2 => render_health_tab(&snap.health, palette),
        _ => render_calendar_tab(snap, palette),
    };
    col()
        .key("island-page-daily-health")
        .w_full().grow(1.0).gap(6.0)
        .child(render_top_bar(snap, palette))
        .child(body)
}

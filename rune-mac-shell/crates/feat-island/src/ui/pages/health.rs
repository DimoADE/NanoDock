//! NanoIsland v3 Page 4: Dedicated Health Rhythm Island (Water / Sedentary / 20-20-20 Eye Care).
//!
//! Features top mode selector tabs, bold metric readout + action controls on the left,
//! and a native GPU vector progress ring (`shell_ui::charts::render_progress_ring`) on the right.

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Spring, TextStyle, TxHandler, col, el, icon, row, spacer, text};
use shell_island_core::{DailyAction, HealthKind, HealthState, IslandAction};

use shell_ui::charts::{ProgressRingParams, render_progress_ring};
use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::motion_effects::apply_island_press;
use crate::ui::state::NanoIslandState;

use super::press_hub_action;

fn press_daily(action: DailyAction) -> TxHandler {
    press_hub_action(IslandAction::Daily(action))
}

fn render_kind_tab(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    active: bool,
    kind: HealthKind,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    let fg = if active { accent } else { palette.text_secondary };
    let underline = if active { accent } else { Color::TRANSPARENT };
    col()
        .key(key)
        .role("tab")
        .label(label)
        .px(7.0)
        .py(2.5)
        .gap(2.5)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_daily(DailyAction::SelectHealthKind(kind)))
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon(glyph, 11.5).color(if active { accent } else { palette.text_muted }))
                .child(
                    text(label)
                        .font(TextStyle::new(11.0, if active { 660.0 } else { 500.0 }))
                        .color(fg),
                ),
        )
        .child(el().w(18.0).h(2.0).radius(1.0).fill(underline))
}

fn render_progress_bar(ratio: f32, accent: Color, palette: &IslandPalette) -> El {
    let clamped = ratio.clamp(0.0, 1.0);
    let mut track = row()
        .key("island-health-progress-track")
        .w_full()
        .h(4.5)
        .radius(2.25)
        .clip_rounded(2.25)
        .fill(palette.progress_track);
    if clamped >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(4.5)
                .radius(2.25)
                .fill(accent)
                .motion(Spring::NONE),
        );
    } else if clamped > 0.005 {
        track = track
            .child(
                el().grow(clamped)
                    .h(4.5)
                    .radius(2.25)
                    .fill(accent)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - clamped).h(4.5));
    }
    track
}

fn render_water_actions(
    s: &NanoIslandState,
    cup: u32,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let add_text = format!("{} +{cup}ml", loc4(locale, "喝一口", "喝一杯", "飲一杯", "Drink"));
    let add_btn = apply_island_press(
        row()
            .key("island-health-water-add").role("button").label(add_text.clone())
            .px(9.0).py(4.5).gap(4.0).radius(8.0)
            .fill(palette.accent_health.alpha(0.20)).hover(palette.accent_health.alpha(0.32))
            .center_y().hit().on_press(press_daily(DailyAction::LogWater(cup)))
            .child(icon(&MacIcon::PLUS, 11.0).color(palette.accent_health))
            .child(text(add_text).font(TextStyle::new(11.0, 640.0).tabular_nums()).color(palette.accent_health)),
        s,
    );
    let undo_btn = apply_island_press(
        row()
            .key("island-health-water-undo").role("button")
            .label(loc4(locale, "撤销最近一次饮水记录", "復原最近一次飲水紀錄", "還原最近一次飲水記錄", "Undo water"))
            .px(7.0).py(4.5).gap(3.0).radius(8.0).hover(palette.pill_button_bg)
            .center_y().hit().on_press(press_daily(DailyAction::UndoWater))
            .child(icon(&MacIcon::UNDO, 10.5).color(palette.text_muted))
            .child(text(loc4(locale, "撤销", "復原", "還原", "Undo")).font(TextStyle::new(10.5, 520.0)).color(palette.text_secondary)),
        s,
    );
    row()
        .w_full().gap(8.0).center_y()
        .child(add_btn)
        .child(undo_btn)
}

fn render_water_body(
    s: &NanoIslandState,
    health: &HealthState,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let goal = if health.water_goal_ml > 0 { health.water_goal_ml } else { 2000 };
    let cup = if health.water_cup_ml > 0 { health.water_cup_ml } else { 250 };
    let raw_ratio = (health.water_drank_ml as f32 / goal as f32).clamp(0.0, 1.0);
    let ratio = if !s.reduce_motion && s.fx.health_ring_initialized {
        s.fx.health_ring_spring.value().clamp(0.0, 1.0)
    } else {
        raw_ratio
    };
    let pct_str = format!("{}%", (raw_ratio * 100.0).round() as u32);

    let left = col()
        .key("island-health-water-card")
        .grow(1.0).shrink().min_w(0.0).gap(8.0).center_y()
        .child(text(loc4(locale, "今日饮水", "今日飲水", "今日飲水", "Daily Hydration")).font(TextStyle::new(11.0, 560.0)).color(palette.text_muted))
        .child(
            row().gap(4.0).items_end()
                .child(text(health.water_drank_ml.to_string()).font(TextStyle::new(22.0, 740.0).tabular_nums()).color(palette.text_primary))
                .child(text(format!("/ {goal} ml")).font(TextStyle::new(12.0, 540.0).tabular_nums()).color(palette.text_muted)),
        )
        .child(render_progress_bar(ratio, palette.accent_health, palette))
        .child(render_water_actions(s, cup, locale, palette));

    let ring = col()
        .key("island-health-water-ring-col")
        .w(108.0).h_full().center()
        .child(render_progress_ring(
            "island-health-water-ring",
            ProgressRingParams {
                value_01: ratio,
                diameter_dip: 86.0,
                stroke_dip: 7.5,
                fg_color: palette.accent_health,
                track_color: palette.progress_track,
                center_color: palette.text_primary,
                center_label: Some(&pct_str),
                center_icon: Some(&MacIcon::WATER_DROP),
            },
        ));

    row().w_full().grow(1.0).gap(12.0).center_y().child(left).child(ring)
}

struct TimerHealthSpec {
    kind: HealthKind,
    mins: u32,
    interval_mins: u32,
    title: &'static str,
    action_text: &'static str,
    glyph: &'static Icon,
    accent: Color,
}

fn render_timer_health_body(
    s: &NanoIslandState,
    spec: TimerHealthSpec,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let TimerHealthSpec {
        kind,
        mins,
        interval_mins,
        title,
        action_text,
        glyph,
        accent,
    } = spec;
    let ratio = if interval_mins > 0 {
        (1.0 - (mins.min(interval_mins) as f32 / interval_mins as f32)).clamp(0.05, 1.0)
    } else {
        0.5
    };
    let ring_label = format!("{mins}m");
    let readout = if matches!(locale, UiLocale::EnUs) {
        format!("{mins} min left")
    } else {
        format!(
            "{} {mins} {}",
            loc4(locale, "距下次提醒", "距下次提醒", "距下次提醒", ""),
            loc4(locale, "分钟", "分鐘", "分鐘", "")
        )
    };

    let left = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text(title)
                .font(TextStyle::new(11.0, 560.0))
                .color(palette.text_muted),
        )
        .child(
            text(readout)
                .font(TextStyle::new(18.0, 720.0).tabular_nums())
                .color(palette.text_primary),
        )
        .child(render_progress_bar(ratio, accent, palette))
        .child(apply_island_press(
            row()
                .key(format!("island-health-ack-{kind:?}"))
                .role("button")
                .label(action_text)
                .px(10.0)
                .py(5.0)
                .gap(5.0)
                .radius(8.0)
                .fill(accent.alpha(0.20))
                .hover(accent.alpha(0.32))
                .center_y()
                .hit()
                .on_press(press_daily(DailyAction::AckHealthReminder(kind)))
                .child(icon(&MacIcon::CHECKMARK, 11.5).color(accent))
                .child(
                    text(action_text)
                        .font(TextStyle::new(11.0, 640.0))
                        .color(accent),
                ),
            s,
        ));

    let ring = col()
        .w(108.0)
        .h_full()
        .center()
        .child(render_progress_ring(
            "island-health-timer-ring",
            ProgressRingParams {
                value_01: ratio,
                diameter_dip: 86.0,
                stroke_dip: 7.5,
                fg_color: accent,
                track_color: palette.progress_track,
                center_color: palette.text_primary,
                center_label: Some(&ring_label),
                center_icon: Some(glyph),
            },
        ));

    row()
        .w_full()
        .grow(1.0)
        .gap(12.0)
        .center_y()
        .child(left)
        .child(ring)
}

fn render_health_top_bar(
    kind: HealthKind,
    dnd_active: bool,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    row()
        .key("island-health-top-bar")
        .w_full().gap(4.0).center_y()
        .child(render_kind_tab("island-health-tab-water", loc4(locale, "喝水", "喝水", "飲水", "Water"), &MacIcon::WATER_DROP, kind == HealthKind::Water, HealthKind::Water, palette.accent_health, palette))
        .child(render_kind_tab("island-health-tab-sedentary", loc4(locale, "久坐", "久坐", "久坐", "Stand"), &MacIcon::TIMER_RING, kind == HealthKind::Sedentary, HealthKind::Sedentary, palette.accent_warning, palette))
        .child(render_kind_tab("island-health-tab-eyecare", loc4(locale, "护眼", "護眼", "護眼", "Eye Care"), &MacIcon::EYE, kind == HealthKind::EyeCare, HealthKind::EyeCare, palette.accent_im, palette))
        .child(spacer())
        .child(
            row()
                .key("island-health-focus-dnd").role("switch")
                .label(loc4(locale, "专注勿扰", "專注勿擾", "專注勿擾", "Focus DND"))
                .px(6.0).py(2.5).gap(3.5).radius(6.0).hover(palette.pill_button_bg).center_y().hit()
                .on_press(press_daily(DailyAction::ToggleFocusDnd))
                .child(icon(&MacIcon::MOON, 11.0).color(if dnd_active { palette.accent_daily } else { palette.text_muted }))
                .child(text(loc4(locale, "勿扰", "勿擾", "勿擾", "DND")).font(TextStyle::new(10.0, 560.0)).color(if dnd_active { palette.accent_daily } else { palette.text_muted })),
        )
}

/// Renders the dedicated NanoIsland v3 Health Rhythm page.
pub fn render_health_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let locale = s.locale;
    let kind = snap.health_kind;
    let body = match kind {
        HealthKind::Water => render_water_body(s, &snap.health, locale, palette),
        HealthKind::Sedentary => render_timer_health_body(
            s,
            TimerHealthSpec {
                kind: HealthKind::Sedentary,
                mins: snap.health.next_sedentary_mins,
                interval_mins: 45,
                title: loc4(locale, "久坐站立提醒", "久坐站立提醒", "久坐站立提醒", "Stand Break"),
                action_text: loc4(locale, "起身活动了", "已起身活動", "已起身活動", "Stood Up"),
                glyph: &MacIcon::TIMER_RING,
                accent: palette.accent_warning,
            },
            locale,
            palette,
        ),
        HealthKind::EyeCare => render_timer_health_body(
            s,
            TimerHealthSpec {
                kind: HealthKind::EyeCare,
                mins: snap.health.next_eye_care_mins,
                interval_mins: 20,
                title: loc4(locale, "护眼 20-20-20", "護眼 20-20-20", "護眼 20-20-20", "20-20-20 Eye Care"),
                action_text: loc4(locale, "已远眺放松", "已遠眺放鬆", "已遠眺放鬆", "Rested Eyes"),
                glyph: &MacIcon::EYE,
                accent: palette.accent_im,
            },
            locale,
            palette,
        ),
    };
    col()
        .key("island-page-health")
        .w_full().h_full().grow(1.0).min_h(0.0).gap(6.0)
        .child(render_health_top_bar(kind, snap.health.focus_dnd_active, locale, palette))
        .child(body)
}

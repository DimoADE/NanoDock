use rune::{Color, El, Spring, TextStyle, Transition, Tx, el, row, text};

use super::clusters::MenuBarClusterTheme;
use super::trigger_rects::{
    bind_headless_menubar_trigger, bind_menubar_popover_trigger, record_trigger_rect_for,
};
use crate::i18n::UiLocale;
use crate::state::{MenuBarState, MenuBarTriggerKind};
use crate::tokens::{MENUBAR_HIGHLIGHT_RADIUS_DIP, MENUBAR_SELECTION_CAPSULE_HEIGHT_DIP};

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct StatusCapsules {
    pub network: Option<String>,
    pub cpu: Option<u8>,
    pub memory: Option<u8>,
    pub temperature: Option<i32>,
    pub temperature_unavailable: bool,
    pub ime: Option<String>,
    pub lyrics: Option<String>,
}

fn build_ime_capsule_button(
    state: &MenuBarState,
    theme: &MenuBarClusterTheme,
    value: String,
    w: f32,
) -> El {
    let ime_active = state.active_trigger == Some(MenuBarTriggerKind::Ime);
    let label = match state.locale {
        UiLocale::ZhCn => "输入法",
        UiLocale::ZhTw | UiLocale::ZhHk => "輸入法",
        UiLocale::EnUs => "Input Method",
    };
    bind_headless_menubar_trigger(
        bind_menubar_popover_trigger(
            row()
                .key("menubar-ime-capsule")
                .role("button")
                .label(label)
                .size(w - 4.0, MENUBAR_SELECTION_CAPSULE_HEIGHT_DIP)
                .mr(4.0)
                .center()
                .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
                .continuous_corners()
                .fill(if ime_active {
                    theme.active_bg
                } else {
                    theme.hover_bg
                })
                .border(
                    1.0,
                    if ime_active {
                        theme.active_border
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(if ime_active {
                    Color::TRANSPARENT
                } else {
                    theme.press_bg
                })
                .press(if ime_active {
                    Color::TRANSPARENT
                } else {
                    theme.active_bg
                })
                .motion(Spring::NONE)
                .press_motion(theme.press_motion.0, theme.press_motion.1)
                .on_layout_tx(|st: &mut MenuBarState, rect: [f32; 4], tx: &mut Tx| {
                    st.anchors.ime_x = rect[0] + rect[2] * 0.5;
                    record_trigger_rect_for(st.monitor_id, |r| r.ime = rect);
                    tx.live_only();
                }),
        ),
        state.headless_direct_triggers,
        MenuBarTriggerKind::Ime,
    )
    .child(
        text(value)
            .motion(Spring::NONE)
            .transition(Transition::none())
            .max_w(w - 11.0)
            .truncate()
            .font(TextStyle::new(11.5, 600.0))
            .color(theme.primary),
    )
}

fn estimate_capsule_text_width(text: &str, mono: bool) -> f32 {
    if mono {
        text.chars()
            .map(|ch| if ch.is_ascii() { 6.6 } else { 10.5 })
            .sum()
    } else {
        text.chars()
            .map(|ch| if ch.is_ascii() { 6.2 } else { 11.2 })
            .sum()
    }
}

fn capsule_width_for(key: &str, value: &str, remaining_budget: f32) -> Option<f32> {
    let width = match key {
        "ime" => 36.0,
        "network" => {
            let raw = estimate_capsule_text_width(value, true) + 18.0;
            // Quantize in 8 DIP steps so rapid digit changes do not jitter adjacent capsules.
            ((raw / 8.0).ceil() * 8.0).clamp(128.0, 168.0)
        }
        "cpu" => 64.0,
        "memory" => 66.0,
        "temperature" => 50.0,
        "lyric" => {
            let ideal = (estimate_capsule_text_width(value, false) + 20.0).clamp(72.0, 166.0);
            if remaining_budget >= ideal {
                ideal
            } else if remaining_budget >= 72.0 {
                remaining_budget.floor()
            } else {
                return None;
            }
        }
        _ => return None,
    };
    (width <= remaining_budget).then_some(width)
}

pub(super) fn capsule_items(
    state: &MenuBarState,
    theme: &MenuBarClusterTheme,
    budget: f32,
) -> (Vec<(f32, El)>, f32) {
    let values = &state.status_capsules;
    let mut items = Vec::new();
    let mut width = 0.0;
    let mut ime_rendered = false;
    let temperature_text = values
        .temperature
        .map(|v| format!("{v}°C"))
        .or_else(|| values.temperature_unavailable.then(|| "--°C".to_string()));
    let temperature_muted = values.temperature.is_none() && values.temperature_unavailable;
    for (key, value) in [
        ("ime", values.ime.clone()),
        ("network", values.network.clone()),
        ("cpu", values.cpu.map(|v| format!("CPU {v}%"))),
        ("memory", values.memory.map(|v| format!("MEM {v}%"))),
        ("temperature", temperature_text),
        ("lyric", values.lyrics.clone()),
    ] {
        let Some(value) = value else { continue };
        let remaining = (budget - width).max(0.0);
        let Some(w) = capsule_width_for(key, &value, remaining) else {
            continue;
        };
        if key == "ime" {
            ime_rendered = true;
            items.push((w, build_ime_capsule_button(state, theme, value, w)));
            width += w;
            continue;
        }
        let style = TextStyle::new(11.0, 550.0);
        let style = if key == "lyric" {
            style
        } else {
            style.mono()
        };
        let monitor_action = match key {
            "network" => Some("monitor:network"),
            "cpu" => Some("monitor:cpu"),
            "memory" => Some("monitor:memory"),
            "temperature" => Some("monitor:cpu"),
            _ => None,
        };
        let text_color = if key == "temperature" && temperature_muted {
            theme.muted
        } else {
            theme.primary
        };
        let mut capsule = row()
            .key(format!("menubar-{key}-capsule"))
            .size(w - 4.0, 20.0)
            .mr(4.0)
            .radius(10.0)
            .continuous_corners()
            .fill(theme.hover_bg)
            .center()
            .child(
                text(value)
                    .max_w(w - 11.0)
                    .truncate()
                    .font(style)
                    .color(text_color),
            );
        if let Some(action_id) = monitor_action {
            let on_click = state.on_tray_launcher.clone();
            capsule = capsule
                .hit()
                .hover(theme.press_bg)
                .press(theme.active_bg)
                .on_press(move |_state: &mut MenuBarState| {
                    if let Some(cb) = &on_click {
                        cb(action_id);
                    }
                });
        }
        items.push((w, capsule));
        width += w;
    }
    if !ime_rendered {
        record_trigger_rect_for(state.monitor_id, |r| r.ime = [0.0; 4]);
    }
    (items, width)
}

/// Lays out right-cluster prefix elements (`capsules + quick launchers`) right-to-left starting
/// from `right_anchor_x`, inserting a transparent skip spacer whenever an item would intersect
/// `active_island_span = Some([il, ir])` so zero MenuBar controls ever overlap NanoIsland.
pub(super) fn layout_prefix_avoiding_island(
    items: Vec<(f32, El)>,
    right_anchor_x: f32,
    active_island_span: Option<[f32; 2]>,
) -> (Vec<El>, f32) {
    if items.is_empty() {
        return (Vec::new(), 0.0);
    }
    let island = active_island_span
        .filter(|&[il, ir]| il.is_finite() && ir.is_finite() && ir - il > 0.5);
    let mut rev_out = Vec::with_capacity(items.len() + 1);
    let mut cursor = right_anchor_x;
    for (w, elem) in items.into_iter().rev() {
        if let Some([il, ir]) = island
            && cursor - w < ir
            && cursor > il
        {
            let gap_w = (cursor - il).max(0.0);
            if gap_w > 0.5 {
                rev_out.push(
                    el().key("menubar-prefix-island-skip")
                        .size(gap_w, 1.0)
                        .shrink_by(0.0)
                        .motion(Spring::NONE)
                        .transition(Transition::none())
                        .inert(),
                );
            }
            cursor = il;
        }
        rev_out.push(elem);
        cursor -= w;
    }
    rev_out.reverse();
    let total_w = (right_anchor_x - cursor).max(0.0);
    (rev_out, total_w)
}

fn button_layout(labels: &[String], mut budget: f32) -> Vec<(f32, bool)> {
    const OVERFLOW_W: f32 = 32.0;
    let mut buttons = Vec::new();
    for (i, label) in labels.iter().enumerate().take(32) {
        let content: f32 = label
            .chars()
            .map(|ch| if ch.is_ascii() { 7.4 } else { 13.0 })
            .sum();
        let width = (content + 18.0).clamp(36.0, 136.0);
        let more = i + 1 < labels.len();
        if width + if more { OVERFLOW_W } else { 0.0 } > budget || (i == 31 && more) {
            if budget >= OVERFLOW_W {
                buttons.push((OVERFLOW_W, true));
            }
            break;
        }
        buttons.push((width, false));
        budget -= width;
    }
    buttons
}

pub(super) fn application_buttons(
    mut left: El,
    state: &MenuBarState,
    theme: &MenuBarClusterTheme,
    budget: f32,
) -> El {
    let buttons = button_layout(&state.application_menus, budget);
    record_trigger_rect_for(state.monitor_id, |rects| {
        rects.application[buttons.len()..].fill(([0.0; 4], false));
    });
    for (index, (width, overflow)) in buttons.into_iter().enumerate() {
        let kind = MenuBarTriggerKind::Application { index, overflow };
        let label = if overflow {
            "…"
        } else {
            &state.application_menus[index]
        };
        let active = state.active_trigger == Some(kind);
        let button = row()
            .key(format!("menubar-application-{index}-{overflow}"))
            .role("button")
            .label(label)
            .size(width, MENUBAR_SELECTION_CAPSULE_HEIGHT_DIP)
            .center()
            .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
            .continuous_corners()
            .fill(if active {
                theme.active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(theme.hover_bg)
            .press(theme.press_bg)
            .on_layout_tx(
                move |state: &mut MenuBarState, rect: [f32; 4], tx: &mut Tx| {
                    record_trigger_rect_for(state.monitor_id, |r| {
                        r.application[index] = (rect, overflow)
                    });
                    tx.live_only();
                },
            )
            .child(
                text(label)
                    .font(TextStyle::new(13.0, 500.0))
                    .max_w(width - 10.0)
                    .truncate()
                    .color(theme.primary),
            );
        left = left.child(bind_headless_menubar_trigger(
            button,
            state.headless_direct_triggers,
            kind,
        ));
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_has_a_real_hit_target_and_stays_within_budget() {
        let labels = vec!["文件".to_string(); 70];
        assert!(button_layout(&labels, 20.0).is_empty());
        assert_eq!(button_layout(&labels, 32.0), [(32.0, true)]);
        for budget in [120.0, 380.0, 5000.0] {
            let buttons = button_layout(&labels, budget);
            assert!(buttons.len() <= 32);
            assert!(buttons.iter().map(|b| b.0).sum::<f32>() <= budget);
            assert!(buttons.last().unwrap().1);
        }
    }

    #[test]
    fn compact_capsules_fit_all_metrics_and_flex_lyrics() {
        let mut total = 0.0;
        for (key, value) in [
            ("ime", "中"),
            ("network", "↓31 KiB/s ↑2 KiB/s"),
            ("cpu", "CPU 14%"),
            ("memory", "MEM 50%"),
            ("temperature", "48°C"),
        ] {
            let w = capsule_width_for(key, value, 460.0 - total)
                .expect("core status capsule must fit within 460 DIP budget");
            total += w;
        }
        assert!(total <= 380.0, "core capsules should stay compact, got {total}");
        let lyric_w = capsule_width_for("lyric", "今晚的星光很美很长的一句歌词", 460.0 - total)
            .expect("lyrics should flex into remaining budget");
        assert!((72.0..=166.0).contains(&lyric_w));
        assert!(total + lyric_w <= 460.0);
    }
}

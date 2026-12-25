//! Daozai-aligned IM unread external side-wing capsule geometry and declarative view.
//!
//! Renders a matching-material satellite capsule next to the primary NanoIsland whenever
//! `v2.show_im_side_wing` is enabled and at least one IM app reports unread messages:
//! - Horizontal Compact: sleek pill attached to the right flank (or left flank when right-aligned)
//! - Horizontal Expanded: vertical stacked app badge capsule (`32 DIP` wide) outside the outer flank
//! - Vertical Left/Right Dock: compact badge pill nestled cleanly below the vertical rail

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{El, Spring, TextStyle, col, el, icon, row, text};
use shell_island_core::{ImAppKind, IslandAction, SenseAction};

use shell_ui::brand_icons::render_im_app_icon;
use shell_ui::colors::IslandPalette;

use super::capsule::island_surface_chrome_styled;
use super::host_handlers::{island_hover, island_press};
use super::motion_effects::{apply_island_press, im_wing_transition};
use nano_i18n::island::loc4;
use super::model::{
    ISLAND_IM_WING_EXPANDED_W_DIP, ISLAND_IM_WING_GAP_DIP, ISLAND_PAGE_MESSAGES, IslandAlign,
    IslandPhase,
};
use super::state::NanoIslandState;

/// Total unread message count aggregated across all tracked IM windows/accounts.
#[inline]
pub fn total_im_unread(s: &NanoIslandState) -> u32 {
    s.hub
        .devices
        .im_unreads
        .iter()
        .fold(0u32, |acc, item| acc.saturating_add(item.unread_count))
}

/// Brand display token and accent RGB for a supported IM application.
#[inline]
const fn im_app_brand(app: ImAppKind) -> (&'static str, [u8; 3]) {
    match app {
        ImAppKind::WeChat => ("微", [7, 193, 96]),
        ImAppKind::Qq => ("Q", [18, 183, 245]),
        ImAppKind::Feishu => ("飞", [0, 214, 185]),
        ImAppKind::DingTalk => ("钉", [0, 127, 255]),
        ImAppKind::WeCom => ("企", [44, 127, 248]),
    }
}

/// Aggregates active unread IM apps as `(app_kind, accent_rgb, unread_count, target_hwnd)`
/// ordered by first appearance in `s.hub.devices.im_unreads`.
fn unread_im_app_entries(s: &NanoIslandState) -> Vec<(ImAppKind, [u8; 3], u32, isize)> {
    let mut order: Vec<(ImAppKind, u32, isize)> = Vec::new();
    for entry in &s.hub.devices.im_unreads {
        if entry.unread_count == 0 {
            continue;
        }
        if let Some((_, count, hwnd)) = order.iter_mut().find(|(kind, _, _)| *kind == entry.app) {
            *count = count.saturating_add(entry.unread_count);
            if *hwnd == 0 && entry.target_hwnd != 0 {
                *hwnd = entry.target_hwnd;
            }
        } else {
            order.push((entry.app, entry.unread_count, entry.target_hwnd));
        }
    }
    order
        .into_iter()
        .map(|(kind, count, hwnd)| {
            let (_, rgb) = im_app_brand(kind);
            (kind, rgb, count, hwnd)
        })
        .collect()
}

/// Aggregates active unread IM apps as `(short_label, accent_rgb, unread_count)` ordered by first
/// appearance in `s.hub.devices.im_unreads`.
pub fn unread_im_apps(s: &NanoIslandState) -> Vec<(&'static str, [u8; 3], u32)> {
    unread_im_app_entries(s)
        .into_iter()
        .map(|(kind, rgb, count, _)| (im_app_brand(kind).0, rgb, count))
        .collect()
}

/// Returns `true` when the external IM unread side-wing capsule should be active & hit-testable.
#[inline]
pub fn should_show_im_side_wing(s: &NanoIslandState) -> bool {
    !s.suppress_im_side_wing
        && s.v2.show_im_side_wing
        && total_im_unread(s) > 0
        && !matches!(
            s.phase,
            IslandPhase::HiddenEdge | IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
        )
        && s.bridge_drag.is_none()
}

/// Computes the canvas-local `[x, y, w, h]` DIP rectangle of the IM unread side-wing capsule.
pub(crate) fn compute_im_wing_rect_dip(
    s: &NanoIslandState,
    canvas_w: f32,
    canvas_h: f32,
) -> Option<[f32; 4]> {
    if !should_show_im_side_wing(s) {
        return None;
    }
    let cw = canvas_w.max(1.0);
    let ch = canvas_h.max(1.0);
    let cap = s.current_capsule_rect_dip(cw, ch);
    let apps = unread_im_app_entries(s);
    let total = total_im_unread(s);
    let gap = ISLAND_IM_WING_GAP_DIP;

    if s.config.dock_mode.is_vertical() {
        let w = cap[2].clamp(32.0, 44.0).min(cw);
        let count = apps.len().clamp(1, 3) as f32;
        let h = (count * 32.0 + 12.0).clamp(40.0, 112.0).min(ch);
        let x = (cap[0] + (cap[2] - w) * 0.5).clamp(0.0, (cw - w).max(0.0));
        let y = (cap[1] + cap[3] + gap).clamp(0.0, (ch - h).max(0.0));
        return Some([x, y, w, h]);
    }

    let (_, _, expanded) = im_wing_transition(s, false)?;
    let on_left = s.config.horizontal_align == IslandAlign::Right;

    if expanded {
        let w = ISLAND_IM_WING_EXPANDED_W_DIP.min(cw);
        let count = apps.len().clamp(1, 4) as f32;
        let h = (count * 32.0 + 12.0).clamp(42.0, 152.0).min(ch);
        let raw_x = if on_left {
            cap[0] - gap - w
        } else {
            cap[0] + cap[2] + gap
        };
        if raw_x < -0.5 || raw_x + w > cw + 0.5 {
            return None;
        }
        let x = raw_x.clamp(0.0, (cw - w).max(0.0));
        let y = (cap[1] + 22.0).clamp(0.0, (ch - h).max(0.0));
        return Some([x, y, w, h]);
    }

    let apps_shown = apps.len().clamp(1, 2);
    let icons_w = apps_shown as f32 * 16.0 + (apps_shown.saturating_sub(1)) as f32 * 3.0;
    let digits_w = if total > 99 {
        22.0
    } else if total >= 10 {
        16.0
    } else {
        10.0
    };
    let w = (18.0 + icons_w + digits_w).clamp(48.0, 84.0).min(cw);
    let h = cap[3].clamp(24.0, 30.0).min(ch);
    let raw_x = if on_left {
        cap[0] - gap - w
    } else {
        cap[0] + cap[2] + gap
    };
    let x = raw_x.clamp(0.0, (cw - w).max(0.0));
    let y = (cap[1] + (cap[3] - h) * 0.5).clamp(0.0, (ch - h).max(0.0));
    Some([x, y, w, h])
}

#[inline]
fn format_badge_count(count: u32) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

fn render_compact_wing_inner(
    s: &NanoIslandState,
    apps: &[(ImAppKind, [u8; 3], u32, isize)],
    total: u32,
    palette: &IslandPalette,
) -> El {
    let open_prefix = loc4(s.locale, "打开", "開啟", "開啟", "Open");
    let mut icons = row().gap(3.0).center_y();
    for (idx, &(kind, _, _, hwnd)) in apps.iter().take(2).enumerate() {
        let btn_label = format!("{open_prefix} {}", kind.display_name());
        let btn = el()
            .key(format!("island-im-wing-icon-{idx}"))
            .role("button")
            .label(btn_label)
            .size(18.0, 18.0)
            .radius(5.0)
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(island_press(move |state, tx| {
                if state.callbacks.on_hub_action.is_none() {
                    let _ = state.expand_to_page(ISLAND_PAGE_MESSAGES);
                } else {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::FocusImApp {
                        app: kind,
                        hwnd,
                    }));
                }
                tx.wake_after(Duration::ZERO);
            }))
            .child(render_im_app_icon(kind, s.im_app_icons.get(&kind), 16.0, 4.5));
        icons = icons.child(apply_island_press(btn, s));
    }
    row()
        .key("island-im-wing-compact-inner")
        .w_full()
        .h_full()
        .px(7.0)
        .gap(5.0)
        .center()
        .child(icons)
        .child(
            text(format_badge_count(total))
                .font(TextStyle::new(10.5, 680.0).features("'tnum' 1"))
                .color(palette.accent_danger)
                .motion(Spring::NONE),
        )
}

fn render_vertical_wing_inner(
    s: &NanoIslandState,
    apps: &[(ImAppKind, [u8; 3], u32, isize)],
    total: u32,
    palette: &IslandPalette,
) -> El {
    let open_prefix = loc4(s.locale, "打开", "開啟", "開啟", "Open");
    let mut stack = col()
        .key("island-im-wing-vertical-inner")
        .w_full()
        .h_full()
        .py(6.0)
        .gap(4.0)
        .center();

    if apps.is_empty() {
        return stack
            .child(icon(&MacIcon::MESSAGE_DOT, 11.5).color(palette.accent_im))
            .child(
                text(format_badge_count(total))
                    .font(TextStyle::new(9.5, 680.0).features("'tnum' 1"))
                    .color(palette.accent_danger)
                    .motion(Spring::NONE),
            );
    }

    for (idx, &(kind, _, count, hwnd)) in apps.iter().take(4).enumerate() {
        let btn_label = format!("{open_prefix} {}", kind.display_name());
        let item = col()
            .key(format!("island-im-wing-app-{idx}"))
            .role("button")
            .label(btn_label)
            .px(3.0)
            .py(2.0)
            .gap(1.5)
            .radius(7.0)
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(island_press(move |state, tx| {
                if state.callbacks.on_hub_action.is_none() {
                    let _ = state.expand_to_page(ISLAND_PAGE_MESSAGES);
                } else {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::FocusImApp {
                        app: kind,
                        hwnd,
                    }));
                }
                tx.wake_after(Duration::ZERO);
            }))
            .child(render_im_app_icon(kind, s.im_app_icons.get(&kind), 18.0, 5.0))
            .child(
                text(format_badge_count(count))
                    .font(TextStyle::new(8.5, 680.0).features("'tnum' 1"))
                    .color(palette.text_primary)
                    .motion(Spring::NONE),
            );
        stack = stack.child(apply_island_press(item, s));
    }
    stack
}

/// Renders the external Daozai-aligned IM unread side-wing capsule matching the main island skin.
pub fn render_im_side_wing(
    s: &NanoIslandState,
    palette: &IslandPalette,
    wing_rect: [f32; 4],
) -> El {
    let [x, y, w, h] = wing_rect;
    let apps = unread_im_app_entries(s);
    let total = total_im_unread(s);
    let (wing_opacity, wing_scale, is_vertical_wing) =
        im_wing_transition(s, s.config.dock_mode.is_vertical()).unwrap_or((
            1.0,
            1.0,
            s.config.dock_mode.is_vertical() || s.phase == IslandPhase::Expanded || h > w * 1.1,
        ));
    let radius = if is_vertical_wing {
        (w * 0.5).min(16.0)
    } else {
        w.min(h) * 0.5
    };
    let a11y_label = loc4(
        s.locale,
        "未读消息提醒",
        "未讀訊息提醒",
        "未讀訊息提醒",
        "Unread IM Messages",
    );
    let inner = if is_vertical_wing {
        render_vertical_wing_inner(s, &apps, total, palette)
    } else {
        render_compact_wing_inner(s, &apps, total, palette)
    };

    let base = el()
        .key("island-im-side-wing")
        .role("button")
        .label(a11y_label)
        .absolute(x, y)
        .size(w.max(1.0), h.max(1.0))
        .origin(0.5, 0.5)
        .scale(wing_scale)
        .opacity(wing_opacity)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if inside {
                state.pointer_inside = true;
                state.leave_delay_secs = None;
                state.auto_hide_timer_secs = None;
                tx.wake_after(Duration::ZERO);
            }
        }))
        .on_press(island_press(|state, tx| {
            let _ = state.expand_to_page(ISLAND_PAGE_MESSAGES);
            tx.wake_after(Duration::ZERO);
        }))
        .child(inner);

    island_surface_chrome_styled(
        base,
        s.config.style_mode,
        s.effective_dark(),
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        radius,
        palette,
    )
}

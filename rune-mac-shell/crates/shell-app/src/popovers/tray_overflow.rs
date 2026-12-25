//! Hover-expanded MenuBar `[ ⊞ ]` Tray Icon Collection (`PopoverContent::TrayOverflow`)
//! content builder, monitor-aware opener/toggler, Win32 click forwarding, and snapshot scenes.

use std::sync::{Arc, Mutex};
use std::thread;

use shell_compositor::PopoverAnchor;
use shell_ui::{
    PopoverContent, PopoverState, RgbaImage, TrayClickEvent, TrayOverflowItem, UiLocale,
};
use shell_win32::tray::{compute_tray_click_anchor_pt_phys, forward_tray_click_at_anchor};
use shell_win32::{
    ScreenRectPx, StraightIconRgba, TrayClickKind, get_cursor_pos_px, release_thread_tray_uia,
};

use crate::state::ShellRuntime;

use super::controller::{ActivePopoverSource, PopoverController, PopoverMonitorContext};

/// Builds [`PopoverContent::TrayOverflow`] matching the ordered `overflow_ids` from live
/// `runtime.tray_entries`.
pub fn build_tray_overflow_content(
    overflow_ids: &[String],
    runtime: &ShellRuntime,
) -> Option<PopoverContent> {
    if overflow_ids.is_empty() {
        return None;
    }
    let color_icons = runtime
        .stores
        .settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .colored;
    let locale = runtime.locale();
    let entries = runtime
        .tray_entries
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    let mut items = Vec::with_capacity(overflow_ids.len());
    for id in overflow_ids {
        let Some(entry) = entries.iter().find(|e| &e.id == id) else {
            continue;
        };
        let icon = if entry.is_blank_frame {
            None
        } else {
            entry.icon.as_ref().and_then(|raw| {
                let straight = StraightIconRgba::from_premultiplied(raw);
                RgbaImage::new(straight.width, straight.height, straight.pixels)
            })
        };
        items.push(TrayOverflowItem {
            id: entry.id.clone(),
            tooltip: entry.tooltip.clone(),
            icon,
            is_blank_frame: entry.is_blank_frame,
        });
    }
    if items.is_empty() {
        return None;
    }
    Some(PopoverContent::TrayOverflow {
        items,
        color_icons,
        locale,
    })
}

/// Opens the non-activating hover-expanded [`PopoverContent::TrayOverflow`] row beneath the
/// MenuBar `[ ⊞ ]` Icon Collection button on `monitor_ctx`.
pub fn open_tray_overflow_on_monitor(
    monitor_id: isize,
    anchor_x_dip: f32,
    monitor_ctx: PopoverMonitorContext,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) -> bool {
    let Some(slot) = runtime.tray_collection_slot_for_monitor(monitor_id) else {
        return false;
    };
    let Some(content) = build_tray_overflow_content(&slot.overflow_ids, runtime) else {
        return false;
    };
    let anchor = PopoverAnchor::BelowMenuBar {
        anchor_x_dip,
        menubar_height_dip: shell_ui::tokens::tray_height(),
    };
    let Ok(mut ctrl) = popovers.lock() else {
        return false;
    };
    if ctrl.is_blocking_tray_overflow() {
        return false;
    }
    let animate = ctrl
        .active_source
        .as_ref()
        .is_none_or(ActivePopoverSource::is_tooltip);
    ctrl.show_content_on_monitor(
        ActivePopoverSource::TrayOverflow,
        anchor,
        Some(monitor_ctx),
        content,
        animate,
        true,
        runtime,
        popovers,
    );
    true
}

/// Toggles the [`PopoverContent::TrayOverflow`] row directly when the user clicks `[ ⊞ ]`.
pub fn toggle_tray_overflow_on_monitor(
    monitor_id: isize,
    anchor_x_dip: f32,
    monitor_ctx: PopoverMonitorContext,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    let already_open = popovers
        .lock()
        .ok()
        .is_some_and(|ctrl| ctrl.is_tray_overflow_open());
    if already_open {
        if let Ok(mut ctrl) = popovers.lock() {
            ctrl.close_tray_overflow_only(runtime);
        }
        return;
    }
    if open_tray_overflow_on_monitor(monitor_id, anchor_x_dip, monitor_ctx, runtime, popovers) {
        runtime.mark_tray_overflow_opened(monitor_id);
    }
}

/// Forwards Left/Double/Right clicks on an icon inside the expanded `TrayOverflow` row to the
/// real Win32 tray owner (or NanoDock's native Safely Remove Hardware glass popover).
pub fn handle_tray_overflow_click(
    tray_id: &str,
    ev: TrayClickEvent,
    slot_rect_in_card_dip: [f32; 4],
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    let (card_rect_px, mon_ctx) = popovers
        .lock()
        .ok()
        .map(|ctrl| (ctrl.active_card_rect_px(), ctrl.last_monitor_ctx()))
        .unwrap_or((None, None));
    let ctx = mon_ctx.unwrap_or_else(|| PopoverMonitorContext::primary(runtime));
    runtime.set_active_focus_monitor(ctx.monitor_id);

    let entry_opt = {
        let guard = runtime
            .tray_entries
            .read()
            .unwrap_or_else(|e| e.into_inner());
        guard.iter().find(|t| t.id == tray_id).cloned()
    };
    let Some(entry) = entry_opt else {
        if let Ok(mut ctrl) = popovers.lock() {
            ctrl.close(runtime);
        }
        return;
    };

    let _ = runtime.notify_tray_slot_clicked(entry.runtime_key(), &entry.id);
    let scale = ctx.dpi_scale().max(0.5);
    let icon_rect_px = card_rect_px.map(|card| {
        let l = card.left + (slot_rect_in_card_dip[0] * scale).round() as i32;
        let t = card.top + (slot_rect_in_card_dip[1] * scale).round() as i32;
        let r = card.left
            + ((slot_rect_in_card_dip[0] + slot_rect_in_card_dip[2]) * scale).round() as i32;
        let b = card.top
            + ((slot_rect_in_card_dip[1] + slot_rect_in_card_dip[3]) * scale).round() as i32;
        ScreenRectPx::new(l, t, r, b)
    });
    if let Some(r) = icon_rect_px {
        runtime.update_tray_screen_rect(Some(tray_id), r);
    }

    if shell_win32::is_safely_remove_hardware_tray_entry(&entry) {
        let layout = ctx.dock_layout;
        let center_x_px = icon_rect_px
            .map(|r| (r.left + r.right) as f32 * 0.5)
            .unwrap_or_else(|| get_cursor_pos_px().map_or(0.0, |p| p.0 as f32));
        let anchor_x_dip =
            (center_x_px - layout.menubar_pos_px.0 as f32) / scale;
        crate::popovers::open_or_toggle_safely_remove_popover(
            anchor_x_dip,
            ctx,
            runtime,
            popovers,
        );
        return;
    }

    if let Ok(mut ctrl) = popovers.lock() {
        ctrl.close(runtime);
    }

    let fallback_pt = get_cursor_pos_px().unwrap_or((0, 0));
    let anchor_pt_phys = icon_rect_px
        .map(|r| compute_tray_click_anchor_pt_phys(r, None))
        .unwrap_or(fallback_pt);
    let kind = match ev {
        TrayClickEvent::LeftClick => TrayClickKind::LeftClick,
        TrayClickEvent::DoubleClick => TrayClickKind::DoubleClick,
        TrayClickEvent::RightClick => TrayClickKind::RightClick,
    };
    thread::spawn(move || {
        struct TrayOverflowTlsCleanup;
        impl Drop for TrayOverflowTlsCleanup {
            fn drop(&mut self) {
                release_thread_tray_uia();
            }
        }
        let _tls = TrayOverflowTlsCleanup;
        if let Err(err) = forward_tray_click_at_anchor(
            &entry,
            kind,
            anchor_pt_phys.0,
            anchor_pt_phys.1,
            icon_rect_px,
            icon_rect_px,
        ) {
            eprintln!("[shell-app] tray_overflow forward_tray_click_at_anchor failed: {err}");
        }
    });
}

fn sample_tray_overflow_items() -> Vec<TrayOverflowItem> {
    let make_swatch = |r: u8, g: u8, b: u8| -> Option<RgbaImage> {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16u32 {
            for x in 0..16u32 {
                let border = x == 0 || x == 15 || y == 0 || y == 15;
                let a = if border { 200 } else { 255 };
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }
        RgbaImage::new(16, 16, rgba)
    };
    vec![
        TrayOverflowItem::new("wechat", "WeChat").with_icon(make_swatch(52, 199, 89)),
        TrayOverflowItem::new("steam", "Steam").with_icon(make_swatch(48, 118, 224)),
        TrayOverflowItem::new("discord", "Discord").with_icon(make_swatch(114, 137, 218)),
        TrayOverflowItem::new("obs", "OBS Studio").with_icon(make_swatch(90, 96, 112)),
        TrayOverflowItem::new("clash", "Clash Verge").with_icon(make_swatch(255, 149, 0)),
        TrayOverflowItem::new("spotify", "Spotify").with_icon(make_swatch(30, 215, 96)),
    ]
}

fn apply_tray_overflow_scene(state: &mut PopoverState, dark: bool, reduce_transparency: bool) {
    state.dark = dark;
    state.set_reduce_transparency(reduce_transparency);
    state.set_shadow_margin_dip(0.0);
    state.open(PopoverContent::TrayOverflow {
        items: sample_tray_overflow_items(),
        color_icons: true,
        locale: UiLocale::ZhCn,
    });
    state.snap_open_settled();
}

pub(crate) fn popover_scene_tray_overflow_dark(state: &mut PopoverState) {
    apply_tray_overflow_scene(state, true, false);
}

pub(crate) fn popover_scene_tray_overflow_light(state: &mut PopoverState) {
    apply_tray_overflow_scene(state, false, false);
}

pub(crate) fn popover_scene_tray_overflow_rt(state: &mut PopoverState) {
    apply_tray_overflow_scene(state, true, true);
}

fn sample_menubar_tray_items() -> Vec<shell_ui::TrayIconViewItem> {
    let specs: [(&str, &str, (u8, u8, u8)); 14] = [
        ("t0", "WeChat", (52, 199, 89)),
        ("t1", "Steam", (48, 118, 224)),
        ("t2", "Discord", (114, 137, 218)),
        ("t3", "OBS", (90, 96, 112)),
        ("t4", "Clash", (255, 149, 0)),
        ("t5", "Spotify", (30, 215, 96)),
        ("t6", "Docker", (13, 183, 237)),
        ("t7", "Slack", (224, 30, 90)),
        ("t8", "Telegram", (42, 171, 238)),
        ("t9", "Notion", (68, 68, 72)),
        ("t10", "OneDrive", (0, 120, 212)),
        ("t11", "Nvidia", (118, 185, 0)),
        ("t12", "Input", (175, 82, 222)),
        ("t13", "Defender", (10, 132, 255)),
    ];
    specs
        .into_iter()
        .map(|(id, tip, (r, g, b))| {
            let mut rgba = Vec::with_capacity(16 * 16 * 4);
            for y in 0..16u32 {
                for x in 0..16u32 {
                    let a = if x == 0 || x == 15 || y == 0 || y == 15 { 210 } else { 255 };
                    rgba.extend_from_slice(&[r, g, b, a]);
                }
            }
            shell_ui::TrayIconViewItem::with_straight_rgba(id, tip, 16, 16, rgba)
                .with_promoted(true)
        })
        .collect()
}

fn apply_menubar_island_avoidance_scene(
    state: &mut shell_ui::MenuBarState,
    mode: shell_win32::TrayIslandAvoidanceMode,
    dark: bool,
    reduce_transparency: bool,
) {
    state.dark = dark;
    state.set_reduce_transparency(reduce_transparency);
    state.backdrop_mode = shell_ui::MenuBarBackdropMode::FrostedBar;
    state.tray_background = 2;
    state.collapse_tray = false;
    state.tray_zones_explicit = true;
    state.monitor_icon = false;
    state.brightness_icon = false;
    state.spotlight_icon = false;
    state.tray_launchers.clear();
    state.tray_island_avoidance = mode;
    let bar_w = if state.window_width_dip > 0.0 {
        state.window_width_dip
    } else {
        1280.0
    };
    let center = bar_w * 0.5;
    state.island_avoidance_span_dip = Some([center - 130.0, center + 130.0]);
    state.battery_percent = Some(86);
    state.network_icon = shell_ui::MenuBarNetworkIconState::Wifi { bars: 3 };
    state.set_tray_items_explicit(sample_menubar_tray_items());
    state.tray_collection_open = mode == shell_win32::TrayIslandAvoidanceMode::IconCollection;
}

pub(crate) fn menubar_scene_tray_island_skip_dark(state: &mut shell_ui::MenuBarState) {
    apply_menubar_island_avoidance_scene(
        state,
        shell_win32::TrayIslandAvoidanceMode::SkipIsland,
        true,
        false,
    );
}

pub(crate) fn menubar_scene_tray_island_skip_light(state: &mut shell_ui::MenuBarState) {
    apply_menubar_island_avoidance_scene(
        state,
        shell_win32::TrayIslandAvoidanceMode::SkipIsland,
        false,
        false,
    );
}

pub(crate) fn menubar_scene_tray_island_skip_rt(state: &mut shell_ui::MenuBarState) {
    apply_menubar_island_avoidance_scene(
        state,
        shell_win32::TrayIslandAvoidanceMode::SkipIsland,
        true,
        true,
    );
}

pub(crate) fn menubar_scene_tray_island_collection_dark(state: &mut shell_ui::MenuBarState) {
    apply_menubar_island_avoidance_scene(
        state,
        shell_win32::TrayIslandAvoidanceMode::IconCollection,
        true,
        false,
    );
}

pub(crate) fn menubar_scene_tray_island_collection_light(state: &mut shell_ui::MenuBarState) {
    apply_menubar_island_avoidance_scene(
        state,
        shell_win32::TrayIslandAvoidanceMode::IconCollection,
        false,
        false,
    );
}

pub(crate) fn menubar_scene_tray_island_collection_rt(state: &mut shell_ui::MenuBarState) {
    apply_menubar_island_avoidance_scene(
        state,
        shell_win32::TrayIslandAvoidanceMode::IconCollection,
        true,
        true,
    );
}

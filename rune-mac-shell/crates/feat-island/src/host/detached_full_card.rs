//! Full-card (`460×268`) geometry, expanded-first widget tree resolution, initial state
//! hydration, and interactive callback wiring for standalone detached NanoIsland windows.

use std::sync::{Arc, Mutex, Weak};

use nano_config::{DetachedIslandSlot, NanoIslandPreferences};
use nano_i18n::UiLocale;
use shell_compositor::RectPx;
use shell_compositor::island_surface::{IslandDockEdge, IslandHorizontalAlign};
use shell_island_core::{IslandAction, IslandHubSnapshot};
use shell_widget_ir::{WidgetSize, WidgetTree};
use shell_win32::get_cursor_pos_px;

use crate::ui::{
    DetachedIslandCallbacks, DetachedIslandState, ISLAND_DETACHED_H_DIP,
    ISLAND_DETACHED_SHADOW_PAD_DIP, ISLAND_DETACHED_W_DIP, IslandDragPhase,
};

use super::bridge_api::{IslandHostBridge, island_widget_instance_id};
use super::controller::NanoIslandController;
use super::data_bridge::{dispatch_island_widget_action, plugin_metadata};
use super::detached_pool::DetachedPoolContext;
use super::detached_surface::topology_work_areas_dip;
use super::page_summary::{format_builtin_page_summary, should_offload_ui_action};

/// Returns the locked 1.0x full-card detached size (`460×268 DIP`) in physical pixels for `dpi_scale`.
#[inline]
pub(crate) fn full_card_detached_size_px(dpi_scale: f32) -> (i32, i32) {
    let s = if dpi_scale.is_finite() {
        dpi_scale.max(0.5)
    } else {
        1.0
    };
    (
        (ISLAND_DETACHED_W_DIP * s).round().max(1.0) as i32,
        (ISLAND_DETACHED_H_DIP * s).round().max(1.0) as i32,
    )
}

/// Computes the physical-pixel screen rect for a detached full-card slot (`460×268 DIP`, locked
/// to scale `1.0`).
#[inline]
pub(crate) fn slot_rect_px(slot: &DetachedIslandSlot, dpi_scale: f32) -> RectPx {
    let s = if dpi_scale.is_finite() {
        dpi_scale.max(0.5)
    } else {
        1.0
    };
    let (w_px, h_px) = full_card_detached_size_px(s);
    let x_px = (slot.x_dip as f32 * s).round() as i32;
    let y_px = (slot.y_dip as f32 * s).round() as i32;
    RectPx::new(x_px, y_px, x_px + w_px, y_px + h_px)
}

#[inline]
pub(crate) fn detached_shadow_pad_px(dpi_scale: f32) -> i32 {
    let scale = if dpi_scale.is_finite() {
        dpi_scale.max(0.5)
    } else {
        1.0
    };
    (ISLAND_DETACHED_SHADOW_PAD_DIP * scale).round().max(0.0) as i32
}

/// Expands a detached card's visible screen rect outward by [`ISLAND_DETACHED_SHADOW_PAD_DIP`] on
/// all four sides to obtain the outer transparent Win32 HWND bounds so elevation shadows never clip.
#[inline]
pub(crate) fn card_rect_to_window_rect_px(card_rect_px: RectPx, dpi_scale: f32) -> RectPx {
    let p = detached_shadow_pad_px(dpi_scale);
    RectPx::new(
        card_rect_px.left.saturating_sub(p),
        card_rect_px.top.saturating_sub(p),
        card_rect_px.right.saturating_add(p),
        card_rect_px.bottom.saturating_add(p),
    )
}

#[inline]
pub(crate) fn detached_card_hit_rect_px(card_rect_px: RectPx, dpi_scale: f32) -> RectPx {
    let p = detached_shadow_pad_px(dpi_scale);
    RectPx::new(
        p,
        p,
        p.saturating_add(card_rect_px.width().max(1)),
        p.saturating_add(card_rect_px.height().max(1)),
    )
}

#[inline]
pub(crate) fn is_media_detached_key(key: &str) -> bool {
    matches!(key, "__media__" | "media" | "desk_hub")
}

#[inline]
pub(crate) fn is_network_detached_key(key: &str) -> bool {
    matches!(key, "__network__" | "network" | "__performance__")
}

/// Returns `Some((tree_opt, instance_id))` when the host widget controller was queried without
/// contention, or `None` on lock contention so callers avoid clobbering an existing live tree.
pub(crate) fn try_resolve_detached_tree(
    widget_id: &str,
    locale: UiLocale,
    host: &dyn IslandHostBridge,
) -> Option<(Option<WidgetTree>, u64)> {
    host.resolve_detached_plugin_tree(widget_id, locale)
}

/// Hydrates a complete initial [`DetachedIslandState`] for a standalone `460×268` detached card.
pub(crate) fn build_initial_detached_state(
    slot: &DetachedIslandSlot,
    ctx: &DetachedPoolContext<'_>,
    hub_snap: &IslandHubSnapshot,
    island_prefs: &NanoIslandPreferences,
) -> DetachedIslandState {
    let appearance = ctx.appearance;
    let key = slot.widget_id.to_ascii_lowercase();
    let (title, summary, accent_rgb) = plugin_metadata(&slot.widget_id, appearance.locale);
    let (tree, inst_id) =
        try_resolve_detached_tree(&slot.widget_id, appearance.locale, ctx.host.as_ref())
            .unwrap_or_else(|| {
                (
                    None,
                    island_widget_instance_id(&slot.widget_id, WidgetSize::IslandExpanded),
                )
            });
    let mut initial = DetachedIslandState::new(slot.widget_id.clone(), title);
    initial.summary = summary;
    initial.accent_rgb = accent_rgb;
    initial.style_mode = appearance.style_mode;
    initial.locale = appearance.locale;
    initial.dark_mode = appearance.dark_mode;
    initial.reduce_transparency = appearance.reduce_transparency;
    initial.reduce_motion = appearance.reduce_motion;
    initial.pinned = slot.pinned;
    initial.scale_percent = 100;
    initial.blur_percent = appearance.blur_percent;
    initial.glass_tinted = appearance.glass_tinted;
    initial.album_accent_rgb = hub_snap.album_accent_rgb.or(appearance.album_accent_rgb);
    initial.instance_id = Some(inst_id);
    initial.tree = tree;
    initial.hub_summary = format_builtin_page_summary(&slot.widget_id, hub_snap);
    initial.hub = hub_snap.clone();
    initial.show_media_lyrics = island_prefs.show_media_lyrics;
    initial.show_network_speed = island_prefs.show_network_speed;
    if is_media_detached_key(&key) && island_prefs.show_media_lyrics {
        initial.media_fallback = ctx.last_media.cloned();
    }
    if is_network_detached_key(&key) && island_prefs.show_network_speed {
        initial.network_fallback = ctx.last_network;
    }
    initial.callbacks = build_detached_callbacks(ctx.host, ctx.controller_weak);
    initial
}

fn handle_detached_toggle_pin(
    host_pin: &Arc<dyn IslandHostBridge>,
    ctrl_pin: &Weak<Mutex<NanoIslandController>>,
    widget_id: &str,
    pinned: bool,
) {
    if let Some(ctrl_arc) = ctrl_pin.upgrade()
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        if let Some(slot) = ctrl
            .prefs
            .detached_plugins
            .iter_mut()
            .find(|s| s.widget_id.eq_ignore_ascii_case(widget_id))
        {
            slot.pinned = pinned;
        }
        ctrl.detached_pool.set_slot_pinned(widget_id, pinned);
    }
    let wid = widget_id.to_owned();
    let _ = host_pin.commit_island_preferences(Box::new(move |island| {
        if let Some(slot) = island
            .detached_plugins
            .iter_mut()
            .find(|s| s.widget_id.eq_ignore_ascii_case(&wid))
        {
            slot.pinned = pinned;
        }
    }));
}

fn handle_detached_drag_delta(
    host_drag: &Arc<dyn IslandHostBridge>,
    ctrl_drag: &Weak<Mutex<NanoIslandController>>,
    widget_id: &str,
) {
    let Some(cursor_px) = get_cursor_pos_px() else {
        return;
    };
    if let Some(ctrl_arc) = ctrl_drag.upgrade()
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        if !shell_compositor::is_left_mouse_button_down() {
            ctrl.detached_pool.clear_drag_grab(widget_id);
            let _ = ctrl.finish_detached_drag(widget_id, host_drag.as_ref());
        } else {
            ctrl.detached_pool.ensure_drag_grab(widget_id, cursor_px);
            let size_px = full_card_detached_size_px(ctrl.active_dpi_scale);
            ctrl.begin_or_update_detached_drag(widget_id, cursor_px, size_px, host_drag.as_ref());
        }
    }
}

fn handle_detached_drag_phase(
    host_drag_phase: &Arc<dyn IslandHostBridge>,
    ctrl_drag_phase: &Weak<Mutex<NanoIslandController>>,
    widget_id: &str,
    phase: IslandDragPhase,
) {
    let cursor_px = get_cursor_pos_px();
    if let Some(ctrl_arc) = ctrl_drag_phase.upgrade()
        && let Ok(mut ctrl) = ctrl_arc.lock()
    {
        match phase {
            IslandDragPhase::Down => {
                if let Some(pos) = cursor_px {
                    ctrl.detached_pool.begin_drag_grab(widget_id, pos);
                }
            }
            IslandDragPhase::Move => {
                if let Some(pos) = cursor_px {
                    ctrl.detached_pool.ensure_drag_grab(widget_id, pos);
                    let size_px = full_card_detached_size_px(ctrl.active_dpi_scale);
                    ctrl.begin_or_update_detached_drag(
                        widget_id,
                        pos,
                        size_px,
                        host_drag_phase.as_ref(),
                    );
                }
            }
            IslandDragPhase::Up | IslandDragPhase::Cancel => {
                ctrl.detached_pool.clear_drag_grab(widget_id);
                let _ = ctrl.finish_detached_drag(widget_id, host_drag_phase.as_ref());
            }
        }
    }
}

fn handle_detached_hub_action(
    host_hub: &Arc<dyn IslandHostBridge>,
    ctrl_hub: &Weak<Mutex<NanoIslandController>>,
    action: IslandAction,
) {
    let Some(ctrl_arc) = ctrl_hub.upgrade() else {
        return;
    };
    let (hub, is_headless) = {
        let Ok(ctrl) = ctrl_arc.lock() else {
            return;
        };
        (ctrl.module_hub(), ctrl.is_headless)
    };
    if !is_headless && should_offload_ui_action(&action) {
        let ctrl_after = Arc::downgrade(&ctrl_arc);
        let host_after = Arc::clone(host_hub);
        let _ = std::thread::Builder::new()
            .name("detached-island-hub-action".into())
            .spawn(move || {
                hub.dispatch_action(action);
                hub.push_snapshot_to_ui();
                let snap = hub.snapshot_cached_arc();
                host_after.run_on_ui_thread(Box::new(move || {
                    if let Some(c_arc) = ctrl_after.upgrade()
                        && let Ok(c) = c_arc.lock()
                    {
                        c.detached_pool.push_hub_snapshot(&snap);
                    }
                }));
            });
        return;
    }
    hub.dispatch_action(action);
    hub.push_snapshot_to_ui();
    let snap = hub.snapshot_cached_arc();
    if let Ok(ctrl) = ctrl_arc.lock() {
        ctrl.detached_pool.push_hub_snapshot(&snap);
    }
}

/// Wires all interactive callbacks for a detached full-card NanoIsland window.
pub(crate) fn build_detached_callbacks(
    host: &Arc<dyn IslandHostBridge>,
    controller_weak: &Weak<Mutex<NanoIslandController>>,
) -> DetachedIslandCallbacks {
    let host_merge = Arc::clone(host);
    let ctrl_merge = Weak::clone(controller_weak);
    let on_merge_back = Arc::new(move |widget_id: String| {
        if let Some(ctrl_arc) = ctrl_merge.upgrade()
            && let Ok(mut ctrl) = ctrl_arc.lock()
        {
            ctrl.merge_detached_module_back(&widget_id, host_merge.as_ref());
        }
    });

    let host_pin = Arc::clone(host);
    let ctrl_pin = Weak::clone(controller_weak);
    let on_toggle_pin = Arc::new(move |widget_id: String, pinned: bool| {
        handle_detached_toggle_pin(&host_pin, &ctrl_pin, &widget_id, pinned);
    });

    let host_drag = Arc::clone(host);
    let ctrl_drag = Weak::clone(controller_weak);
    let on_drag_delta = Arc::new(move |widget_id: String, _delta: [f32; 2]| {
        handle_detached_drag_delta(&host_drag, &ctrl_drag, &widget_id);
    });

    let host_drag_phase = Arc::clone(host);
    let ctrl_drag_phase = Weak::clone(controller_weak);
    let on_drag_phase = Arc::new(
        move |widget_id: String, phase: IslandDragPhase, _delta: [f32; 2]| {
            handle_detached_drag_phase(&host_drag_phase, &ctrl_drag_phase, &widget_id, phase);
        },
    );

    let host_act = Arc::clone(host);
    let on_widget_action = Arc::new(move |token| {
        dispatch_island_widget_action(token, host_act.as_ref());
    });

    let host_hub = Arc::clone(host);
    let ctrl_hub = Weak::clone(controller_weak);
    let on_hub_action = Arc::new(move |action: IslandAction| {
        handle_detached_hub_action(&host_hub, &ctrl_hub, action);
    });

    let host_prev = Arc::clone(host);
    let on_media_prev = Arc::new(move || host_prev.media_skip_previous());

    let host_play = Arc::clone(host);
    let on_media_play_pause = Arc::new(move || host_play.media_toggle_play_pause());

    let host_next = Arc::clone(host);
    let on_media_next = Arc::new(move || host_next.media_skip_next());

    DetachedIslandCallbacks {
        on_merge_back: Some(on_merge_back),
        on_toggle_pin: Some(on_toggle_pin),
        on_drag_delta: Some(on_drag_delta),
        on_drag_phase: Some(on_drag_phase),
        on_widget_action: Some(on_widget_action),
        on_hub_action: Some(on_hub_action),
        on_media_prev: Some(on_media_prev),
        on_media_play_pause: Some(on_media_play_pause),
        on_media_next: Some(on_media_next),
    }
}

/// Ensures a computed static bridge canvas envelope covers both `main_capsule_px` and the full
/// `460×268` `detached_rect_px` with `pad_px` margin, clamped cleanly inside `mon_bounds`.
#[inline]
pub(crate) fn clamp_bridge_envelope_with_pad_px(
    raw_env: RectPx,
    main_capsule_px: RectPx,
    detached_rect_px: RectPx,
    mon_bounds: RectPx,
    pad_px: i32,
) -> RectPx {
    RectPx::new(
        raw_env
            .left
            .min(detached_rect_px.left.saturating_sub(pad_px))
            .min(main_capsule_px.left.saturating_sub(pad_px))
            .max(mon_bounds.left),
        raw_env
            .top
            .min(detached_rect_px.top.saturating_sub(pad_px))
            .min(main_capsule_px.top.saturating_sub(pad_px))
            .max(mon_bounds.top),
        raw_env
            .right
            .max(detached_rect_px.right.saturating_add(pad_px))
            .max(main_capsule_px.right.saturating_add(pad_px))
            .min(mon_bounds.right),
        raw_env
            .bottom
            .max(detached_rect_px.bottom.saturating_add(pad_px))
            .max(main_capsule_px.bottom.saturating_add(pad_px))
            .min(mon_bounds.bottom),
    )
}

#[inline]
pub(crate) fn upgrade_top_edge_for_menubar_fusion(
    edge: IslandDockEdge,
    _align: IslandHorizontalAlign,
    _cursor_px: (i32, i32),
    _mon_bounds: RectPx,
    _menubar_h_px: i32,
) -> IslandDockEdge {
    if edge == IslandDockEdge::TopFloating {
        IslandDockEdge::TopMenubarFusion
    } else {
        edge
    }
}

pub(crate) fn resolve_monitor_id_for_point_dip(
    host: &dyn IslandHostBridge,
    x_dip: i32,
    y_dip: i32,
) -> String {
    let areas = topology_work_areas_dip(&host.current_monitor_topology());
    areas
        .iter()
        .find(|(_, [l, t, r, b])| x_dip >= *l && x_dip < *r && y_dip >= *t && y_dip < *b)
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| "PRIMARY".to_owned())
}

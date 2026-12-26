//! Rune `App` / `WindowSpec` builders and callback/hook wiring returning a strongly-typed
//! [`IslandHostHandle`].

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use nano_config::NanoIslandPreferences;
use nano_i18n::UiLocale;
use rune::{AnyWindowSpec, App, AppHandle, AppSpec, WindowSpec};
use shell_win32::get_cursor_pos_px;

use crate::ui::{
    IslandCallbacks, IslandHubActionCallback, NanoIslandState, nano_island_poll,
    nano_island_window_view,
};

use super::bridge_api::{
    IslandHostBridge, IslandLaunchOptions, extract_win32_hwnd, island_overlay_window_options,
};
use super::config::{prefs_to_ui_config, prefs_to_v2_config};
use super::controller::NanoIslandController;
use super::data_bridge::dispatch_island_widget_action;
use super::host_handle::{IslandHostHandle, coalesce_pending};
use super::module_hub::IslandModuleHub;
use super::placement::{IslandFrameSnapshot, MainWindowOp};
use super::scenes::{ISLAND_SCENES, resolve_headless_island_size_dip};

/// Applies hit-region updates immediately when `ctrl_arc` is uncontended; on lock contention,
/// coalesces the latest rects into `pending_hit_rects` and schedules a UI-thread flush.
fn dispatch_hit_rects_update(
    ctrl_arc: &Arc<Mutex<NanoIslandController>>,
    pending_hit_rects: &Arc<Mutex<Option<Vec<[f32; 4]>>>>,
    host: &Arc<dyn IslandHostBridge>,
    rects: Vec<[f32; 4]>,
) {
    if let Ok(mut ctrl) = ctrl_arc.try_lock() {
        if let Ok(mut pending) = pending_hit_rects.lock() {
            *pending = None;
        }
        ctrl.sync_hit_regions(&rects);
    } else if coalesce_pending(pending_hit_rects, rects) {
        let ctrl_flush = Arc::clone(ctrl_arc);
        let pending_flush = Arc::clone(pending_hit_rects);
        host.run_on_ui_thread(Box::new(move || {
            if let Some(latest) = pending_flush.lock().ok().and_then(|mut g| g.take())
                && let Ok(mut ctrl) = ctrl_flush.lock()
            {
                ctrl.sync_hit_regions(&latest);
            }
        }));
    }
}

/// Builds the Rune `App<NanoIslandState>` with strict zero-FPS polling and all headless scenes.
#[must_use]
pub fn build_island_app(
    is_headless: bool,
    launch_opts: &IslandLaunchOptions,
    initial_locale: UiLocale,
    initial_prefs: &NanoIslandPreferences,
) -> (App<NanoIslandState>, AppHandle<NanoIslandState>, (f32, f32)) {
    let size_dip = resolve_headless_island_size_dip(is_headless, launch_opts);
    let initial_cfg = prefs_to_ui_config(initial_prefs);
    let initial_v2 = prefs_to_v2_config(initial_prefs);
    let spec = AppSpec {
        scenes: ISLAND_SCENES,
        poll: Some(nano_island_poll),
        ..AppSpec::new(
            "Rune NanoIsland",
            size_dip,
            NanoIslandState::default,
            nano_island_window_view,
        )
    };
    let app = App::new(spec)
        .compositor(macos_optical::OpticalCompositor::new())
        .frame_latency(1)
        .init(move || {
            let mut st = NanoIslandState::new(initial_cfg);
            st.set_v2_config(initial_v2);
            st.locale = initial_locale;
            st.canvas_size_dip = size_dip;
            st.sync_compact_width_target(true);
            st
        });
    let handle = app.handle();
    (app, handle, size_dip)
}

/// Wraps `island_app` into a lazy `.windowless().release_gpu_when_closed()` [`AnyWindowSpec`]
/// in live mode, or an immediately visible headless snapshot target when `--window nano-island`.
#[must_use]
pub fn build_island_window_spec(
    island_app: App<NanoIslandState>,
    is_headless: bool,
    launch_opts: &IslandLaunchOptions,
    island_size_dip: (f32, f32),
    host: &Arc<dyn IslandHostBridge>,
    controller: &Arc<Mutex<NanoIslandController>>,
) -> AnyWindowSpec {
    let layout = host.current_overlay_layout();
    let use_layout_px =
        !is_headless || launch_opts.is_virtual_desktop || launch_opts.requested_size_dip.is_none();
    let initially_visible = !launch_opts.is_virtual_desktop
        && launch_opts.targeted_window.as_deref() == Some("nano-island");

    let app = if !is_headless {
        let lens_surface = rune::NativeSurface::new();
        let (island_app, optical_probe) =
            host.attach_island_compositor(island_app, Some(lens_surface.clone()));
        let wake_handle = island_app.handle();
        let capture = host.start_backdrop_capture(
            lens_surface,
            Arc::new(move || wake_handle.wake()),
        );
        if let Ok(mut ctrl) = controller.lock() {
            ctrl.bind_optical_lens(capture, optical_probe);
        }
        let ctrl_win = Arc::clone(controller);
        let host_win = Arc::clone(host);
        let ctrl_drawn = Arc::clone(controller);
        let host_drawn = Arc::clone(host);
        let pending_frame_snap: Arc<Mutex<Option<IslandFrameSnapshot>>> =
            Arc::new(Mutex::new(None));
        let ctrl_rel = Arc::clone(controller);
        let host_rel = Arc::clone(host);
        island_app
            .windowless()
            .release_gpu_when_closed()
            .on_window(move |wh| {
                if let Some(hwnd) = extract_win32_hwnd(wh) {
                    let weak_ctrl = Arc::downgrade(&ctrl_win);
                    let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_win.lock() {
                        let op = ctrl.attach_hwnd(wh, hwnd, &host_win, &weak_ctrl);
                        (ctrl.app_handle_clone(), op)
                    } else {
                        (None, MainWindowOp::None)
                    };
                    op.apply(handle_opt.as_ref());
                }
            })
            .on_frame_drawn(move |rt_frame| {
                let snap = IslandFrameSnapshot::from_state(&rt_frame.state);
                if let Ok(mut ctrl) = ctrl_drawn.try_lock() {
                    if let Ok(mut pending) = pending_frame_snap.lock() {
                        *pending = None;
                    }
                    ctrl.sync_frame_backdrop(&snap, host_drawn.as_ref());
                } else if coalesce_pending(&pending_frame_snap, snap) {
                    let ctrl_flush = Arc::clone(&ctrl_drawn);
                    let host_flush = Arc::clone(&host_drawn);
                    let pending_flush = Arc::clone(&pending_frame_snap);
                    host_drawn.run_on_ui_thread(Box::new(move || {
                        let latest = pending_flush.lock().ok().and_then(|mut g| g.take());
                        if let Some(latest_snap) = latest
                            && let Ok(mut ctrl) = ctrl_flush.lock()
                        {
                            ctrl.sync_frame_backdrop(&latest_snap, host_flush.as_ref());
                        }
                    }));
                }
            })
            .on_window_released(move |_| {
                if let Ok(mut ctrl) = ctrl_rel.lock() {
                    ctrl.on_hwnd_released(host_rel.as_ref());
                }
            })
    } else {
        island_app
    };

    let headless_px = (is_headless && use_layout_px).then(|| {
        let scale = (layout.scale as f32).max(0.5);
        (
            (island_size_dip.0 * scale).ceil().max(1.0) as u32,
            (island_size_dip.1 * scale).ceil().max(1.0) as u32,
        )
    });
    WindowSpec::from_app("nano-island", app)
        .options(island_overlay_window_options(
            layout.monitor_origin,
            headless_px,
            true,
            initially_visible,
        ))
        .boxed()
}

/// Wires live [`IslandCallbacks`] into `island_handle`, binds `host` into `controller` &
/// `module_hub`, constructs the strongly-typed [`IslandHostHandle`], and lazily activates
/// NanoIsland only when `preferences.island.enabled == true`.
#[must_use]
pub fn wire_callbacks_and_hooks(
    is_headless: bool,
    host: &Arc<dyn IslandHostBridge>,
    island_handle: &AppHandle<NanoIslandState>,
    controller: &Arc<Mutex<NanoIslandController>>,
) -> Arc<IslandHostHandle> {
    let (
        module_hub,
        visible_for_hud,
        live_hwnds,
        top_edge_exclusion,
        cursor_hit_cache,
        shared_polled_inside,
        compact_idle_shrunk,
    ) = {
        let mut ctrl = controller.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.bind_handle(island_handle.clone());
        let hub = ctrl.module_hub();
        let (hit_cache, polled_inside) = ctrl.cursor_hit_cache_handles();
        (
            hub,
            ctrl.visible_for_hud_flag(),
            ctrl.live_hwnds_handle(),
            ctrl.top_edge_exclusion_handle(),
            hit_cache,
            polled_inside,
            ctrl.compact_idle_shrunk_flag(),
        )
    };

    let handle = Arc::new(IslandHostHandle {
        host: Arc::clone(host),
        controller: Arc::clone(controller),
        module_hub: Arc::clone(&module_hub),
        island_handle: island_handle.clone(),
        visible_for_hud,
        live_hwnds,
        top_edge_exclusion,
        cursor_hit_cache,
        shared_polled_inside,
        compact_idle_shrunk,
        pending_media: Arc::new(Mutex::new(None)),
        pending_hud: Arc::new(Mutex::new(None)),
        pending_lyric: Arc::new(Mutex::new(None)),
        pending_network: Arc::new(Mutex::new(None)),
        pending_widget_trees: Arc::new(AtomicBool::new(false)),
        pending_ecology: Arc::new(Mutex::new(None)),
        pending_cursor_tick: Arc::new(Mutex::new(None)),
        shutdown_done: AtomicBool::new(false),
    });

    let handle_weak_media = Arc::downgrade(&handle);
    module_hub.bind_bridge_and_handle(
        Arc::clone(host),
        island_handle.clone(),
        Some(Arc::new(move |act| {
            if let Some(h) = handle_weak_media.upgrade() {
                h.push_media(act);
            }
        })),
    );
    let handle_weak_idle = Arc::downgrade(&handle);
    let handle_weak_unshrink = Arc::downgrade(&handle);
    module_hub.set_compact_idle_hooks(
        Some(Arc::new(move |dt_secs| {
            if let Some(h) = handle_weak_idle.upgrade() {
                h.on_compact_idle_tick(dt_secs);
            }
        })),
        Some(Arc::new(move || {
            if let Some(h) = handle_weak_unshrink.upgrade() {
                h.request_unshrink_if_shrunk();
            }
        })),
    );

    let callbacks = build_island_callbacks(host, controller, &handle, Some(module_hub));
    let init_dark = host.effective_dark_theme();
    let init_rt = host.effective_reduce_transparency();
    let init_rm = host.effective_reduce_motion();
    let init_locale = host.locale();
    let init_blur = host.blur_percent();
    let init_tinted = host.glass_tinted();
    let init_low_cost_igpu = controller
        .lock()
        .map(|ctrl| ctrl.optical_probe.is_low_cost_igpu())
        .unwrap_or(false);
    island_handle.update_if(move |st, _| {
        st.callbacks = callbacks;
        if !is_headless {
            st.dark_mode = init_dark;
            st.reduce_transparency = init_rt;
            st.reduce_motion = init_rm;
            st.blur_percent = init_blur;
            st.glass_tinted = init_tinted;
            st.low_cost_igpu = init_low_cost_igpu;
            st.locale = init_locale;
        }
        false
    });

    // Lazy activation: if `enabled == false` (default), NEVER show HWND or touch GPU.
    let initial_prefs = host.island_preferences();
    if !is_headless && initial_prefs.enabled {
        let weak_ctrl = Arc::downgrade(controller);
        let (handle_opt, op) = if let Ok(mut ctrl) = controller.lock() {
            let op = ctrl.sync_preferences(&initial_prefs, host, &weak_ctrl);
            (ctrl.app_handle_clone(), op)
        } else {
            (None, MainWindowOp::None)
        };
        op.apply(handle_opt.as_ref());
    }

    handle
}

fn build_hub_action_callback(
    module_hub: Option<Arc<IslandModuleHub>>,
) -> Option<IslandHubActionCallback> {
    module_hub.map(|hub| -> IslandHubActionCallback {
        Arc::new(move |action| {
            hub.dispatch_action_for_ui(action);
        })
    })
}

fn build_island_callbacks(
    host: &Arc<dyn IslandHostBridge>,
    controller: &Arc<Mutex<NanoIslandController>>,
    host_handle: &Arc<IslandHostHandle>,
    module_hub: Option<Arc<IslandModuleHub>>,
) -> IslandCallbacks {
    let host_prev = Arc::clone(host);
    let host_play = Arc::clone(host);
    let host_next = Arc::clone(host);
    let host_widget = Arc::clone(host);
    let host_req_detach = Arc::clone(host);
    let ctrl_req_detach = Arc::downgrade(controller);
    let host_detach = Arc::clone(host);
    let ctrl_detach = Arc::downgrade(controller);
    let host_merge = Arc::clone(host);
    let ctrl_merge = Arc::downgrade(controller);
    let host_drag = Arc::clone(host);
    let ctrl_drag = Arc::downgrade(controller);
    let host_drag_phase = Arc::clone(host);
    let ctrl_drag_phase = Arc::downgrade(controller);
    let host_settings = Arc::clone(host);
    let host_module_cfg = Arc::clone(host);
    let host_workshop = Arc::clone(host);
    let handle_recall = Arc::downgrade(host_handle);
    let host_hits = Arc::clone(host);
    let ctrl_hits = Arc::downgrade(controller);
    let pending_hit_rects: Arc<Mutex<Option<Vec<[f32; 4]>>>> = Arc::new(Mutex::new(None));
    let host_phase = Arc::clone(host);
    let ctrl_phase = Arc::downgrade(controller);
    let on_hub_action = build_hub_action_callback(module_hub);

    IslandCallbacks {
        on_media_prev: Some(Arc::new(move || host_prev.media_skip_previous())),
        on_media_play_pause: Some(Arc::new(move || host_play.media_toggle_play_pause())),
        on_media_next: Some(Arc::new(move || host_next.media_skip_next())),
        on_widget_action: Some(Arc::new(move |token| {
            dispatch_island_widget_action(token, host_widget.as_ref());
        })),
        on_request_detach_module: Some(Arc::new(move |widget_id| {
            if let Some(ctrl_arc) = ctrl_req_detach.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.request_animated_detach_from_main(
                    &widget_id,
                    &host_req_detach,
                    &Arc::downgrade(&ctrl_arc),
                );
            }
        })),
        on_detach_module: Some(Arc::new(move |widget_id, pos_dip| {
            if let Some(ctrl_arc) = ctrl_detach.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.detach_module_from_main(
                    &widget_id,
                    pos_dip,
                    &host_detach,
                    &Arc::downgrade(&ctrl_arc),
                );
            }
        })),
        on_merge_module: Some(Arc::new(move |widget_id| {
            if let Some(ctrl_arc) = ctrl_merge.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.merge_detached_module_back(&widget_id, host_merge.as_ref());
            }
        })),
        on_drag_main_island: Some(Arc::new(move |_| {
            let Some(cursor_px) = get_cursor_pos_px() else {
                return;
            };
            if let Some(ctrl_arc) = ctrl_drag.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.handle_drag_main_island(cursor_px, host_drag.as_ref());
            }
        })),
        on_drag_main_island_phase: Some(Arc::new(move |phase, _| {
            let Some(cursor_px) = get_cursor_pos_px() else {
                return;
            };
            if let Some(ctrl_arc) = ctrl_drag_phase.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.handle_drag_main_island_phase(phase, cursor_px, host_drag_phase.as_ref());
            }
        })),
        on_open_settings: Some(Arc::new(move || host_settings.open_island_settings())),
        on_open_module_config: Some(Arc::new(move |page_id| {
            host_module_cfg.open_island_module_config(&page_id);
        })),
        on_open_workshop: Some(Arc::new(move || host_workshop.open_gallery_workshop())),
        on_recall_all_detached: Some(Arc::new(move || {
            if let Some(h) = handle_recall.upgrade() {
                h.recall_all_detached();
            }
        })),
        on_hit_rects_changed: Some(Arc::new(move |rects| {
            if let Some(ctrl_arc) = ctrl_hits.upgrade() {
                dispatch_hit_rects_update(&ctrl_arc, &pending_hit_rects, &host_hits, rects);
            }
        })),
        on_phase_changed: Some(Arc::new(move |next_phase| {
            if let Some(ctrl_arc) = ctrl_phase.upgrade() {
                if let Ok(mut ctrl) = ctrl_arc.try_lock() {
                    ctrl.on_phase_changed(next_phase, host_phase.as_ref());
                } else {
                    let host_ui = Arc::clone(&host_phase);
                    host_phase.run_on_ui_thread(Box::new(move || {
                        if let Ok(mut ctrl) = ctrl_arc.lock() {
                            ctrl.on_phase_changed(next_phase, host_ui.as_ref());
                        }
                    }));
                }
            }
        })),
        on_hub_action,
    }
}

#[cfg(test)]
mod pending_hit_rects_tests {
    use super::*;
    use crate::host::bridge_api::MockIslandHostBridge;

    #[test]
    fn coalesce_pending_schedules_once_and_keeps_latest_value() {
        let slot: Mutex<Option<Vec<[f32; 4]>>> = Mutex::new(None);
        let first = vec![[10.0, 10.0, 200.0, 40.0]];
        let second = vec![[12.0, 12.0, 360.0, 180.0]];
        assert!(coalesce_pending(&slot, first));
        assert!(!coalesce_pending(&slot, second.clone()));
        assert_eq!(slot.lock().unwrap().take(), Some(second));
        assert!(coalesce_pending(&slot, vec![[0.0, 0.0, 100.0, 32.0]]));
    }

    #[test]
    fn on_hit_rects_changed_coalesces_under_lock_contention_and_clears_on_uncontended_sync() {
        let mock = Arc::new(MockIslandHostBridge::new());
        mock.set_defer_ui_tasks(true);
        let host: Arc<dyn IslandHostBridge> = mock;
        let ctrl_arc = Arc::new(Mutex::new(NanoIslandController::new(true)));
        let pending: Arc<Mutex<Option<Vec<[f32; 4]>>>> = Arc::new(Mutex::new(None));

        let rect_stale = vec![[16.0, 16.0, 240.0, 44.0]];
        let rect_latest = vec![[16.0, 16.0, 460.0, 268.0]];
        {
            let _held = ctrl_arc.lock().expect("hold controller lock");
            dispatch_hit_rects_update(&ctrl_arc, &pending, &host, rect_stale);
            dispatch_hit_rects_update(&ctrl_arc, &pending, &host, rect_latest.clone());
            assert_eq!(
                *pending.lock().unwrap(),
                Some(rect_latest.clone()),
                "contended try_lock must retain latest hit rects instead of dropping them"
            );
        }

        let rect_after = vec![[20.0, 16.0, 280.0, 44.0]];
        dispatch_hit_rects_update(&ctrl_arc, &pending, &host, rect_after.clone());
        assert!(pending.lock().unwrap().is_none());
        assert_eq!(ctrl_arc.lock().unwrap().last_hit_rects_dip, rect_after);
    }
}

//! Rune `App` / `WindowSpec` builder and lock-free / coalesced [`IslandRuntimeHooks`]
//! implementation for NanoIsland.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use rune::{AnyWindowSpec, App, AppHandle, AppSpec, WindowSpec};
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    LiveActivityEntry, MailAccountConfig, MailAccountSummary,
};
use shell_ui::UiLocale;
use shell_ui::island::{
    IslandCallbacks, IslandMediaActivity, IslandSystemHudActivity, NanoIslandState,
    nano_island_poll, nano_island_window_view,
};
use shell_win32::{NanoIslandPreferences, get_cursor_pos_px};

use crate::app::bootstrap::{extract_win32_hwnd, shell_overlay_window_options};
use crate::startup::StartupLaunchConfig;
use crate::state::{IslandRuntimeHooks, ShellRuntime};

use super::config::{prefs_to_ui_config, prefs_to_v2_config};
use super::controller::{
    CursorFastEval, IslandCursorHitCache, IslandFrameSnapshot, MainWindowOp, NanoIslandController,
};
use super::data_bridge::dispatch_island_widget_action;
use super::module_hub::IslandModuleHub;
use super::scenes::{ISLAND_SCENES, resolve_headless_island_size_dip};

/// Stores `value` into `slot` (replacing any older queued update) and returns `true` only on the
/// `None -> Some` transition so at most one deferred UI-thread flush is scheduled at a time.
#[inline]
fn coalesce_pending<T>(slot: &Mutex<Option<T>>, value: T) -> bool {
    slot.lock()
        .map(|mut pending| pending.replace(value).is_none())
        .unwrap_or(false)
}

/// Applies hit-region updates immediately when `ctrl_arc` is uncontended; on lock contention,
/// coalesces the latest rects into `pending_hit_rects` and schedules a main-thread flush so
/// `WM_NCHITTEST` hit regions are never silently dropped.
fn dispatch_hit_rects_update(
    ctrl_arc: &Arc<Mutex<NanoIslandController>>,
    pending_hit_rects: &Arc<Mutex<Option<Vec<[f32; 4]>>>>,
    rt_weak: &Weak<ShellRuntime>,
    rects: Vec<[f32; 4]>,
) {
    if let Ok(mut ctrl) = ctrl_arc.try_lock() {
        if let Ok(mut pending) = pending_hit_rects.lock() {
            *pending = None;
        }
        ctrl.sync_hit_regions(&rects);
    } else if coalesce_pending(pending_hit_rects, rects)
        && let Some(rt) = rt_weak.upgrade()
    {
        let ctrl_flush = Arc::clone(ctrl_arc);
        let pending_flush = Arc::clone(pending_hit_rects);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Some(latest) = pending_flush.lock().ok().and_then(|mut g| g.take())
                && let Ok(mut ctrl) = ctrl_flush.lock()
            {
                ctrl.sync_hit_regions(&latest);
            }
            false
        });
    }
}

/// Builds the Rune `App<NanoIslandState>` with strict zero-FPS polling and all headless scenes.
pub(crate) fn build_island_app(
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
    initial_locale: UiLocale,
    initial_prefs: &NanoIslandPreferences,
) -> (App<NanoIslandState>, AppHandle<NanoIslandState>, (f32, f32)) {
    let size_dip = resolve_headless_island_size_dip(is_headless, launch_cfg);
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
pub(crate) fn build_island_window_spec(
    island_app: App<NanoIslandState>,
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
    island_size_dip: (f32, f32),
    runtime: &Arc<ShellRuntime>,
    controller: &Arc<Mutex<NanoIslandController>>,
) -> AnyWindowSpec {
    let layout = runtime.current_layout();
    let use_layout_px =
        !is_headless || launch_cfg.is_virtual_desktop || launch_cfg.requested_size_dip.is_none();
    let initially_visible = !launch_cfg.is_virtual_desktop
        && launch_cfg.targeted_window.as_deref() == Some("nano-island");

    let app = if !is_headless {
        let ctrl_win = Arc::clone(controller);
        let rt_win = Arc::clone(runtime);
        let ctrl_drawn = Arc::clone(controller);
        let rt_drawn = Arc::clone(runtime);
        let pending_frame_snap: Arc<Mutex<Option<IslandFrameSnapshot>>> =
            Arc::new(Mutex::new(None));
        let ctrl_rel = Arc::clone(controller);
        let rt_rel = Arc::clone(runtime);
        island_app
            .windowless()
            .release_gpu_when_closed()
            .on_window(move |wh| {
                if let Some(hwnd) = extract_win32_hwnd(wh) {
                    let weak_ctrl = Arc::downgrade(&ctrl_win);
                    let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_win.lock() {
                        let op = ctrl.attach_hwnd(wh, hwnd, &rt_win, &weak_ctrl);
                        (ctrl.app_handle_clone(), op)
                    } else {
                        (None, MainWindowOp::None)
                    };
                    op.apply(handle_opt.as_ref());
                }
            })
            .on_frame_drawn(move |rt_frame| {
                let st = &rt_frame.state;
                let rect = st.current_capsule_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1);
                let capsule_radius_dip = st.capsule_corner_radius_dip(rect);
                let detached_rect_dip = st
                    .bridge_drag
                    .as_ref()
                    .map(|d| d.rendered_detached_rect_dip());
                let alert_rect_dip =
                    st.alert_banner_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1);
                let im_wing_rect_dip =
                    st.im_wing_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1);
                let snap = IslandFrameSnapshot {
                    style_mode: st.config.style_mode,
                    reduce_transparency: st.reduce_transparency,
                    phase: st.phase,
                    edge_notch_active: st.is_effective_edge_notch(),
                    has_bridge_drag: st.bridge_drag.is_some(),
                    capsule_rect_dip: rect,
                    capsule_radius_dip,
                    detached_rect_dip,
                    alert_rect_dip,
                    im_wing_rect_dip,
                    animating_bounds: st.is_bounds_animating(),
                };
                if let Ok(mut ctrl) = ctrl_drawn.try_lock() {
                    if let Ok(mut pending) = pending_frame_snap.lock() {
                        *pending = None;
                    }
                    ctrl.sync_frame_backdrop(&snap, &rt_drawn);
                } else if coalesce_pending(&pending_frame_snap, snap) {
                    let ctrl_flush = Arc::clone(&ctrl_drawn);
                    let rt_flush = Arc::clone(&rt_drawn);
                    let pending_flush = Arc::clone(&pending_frame_snap);
                    rt_drawn.windows.menubar_handle.update_if(move |_, _| {
                        let latest = pending_flush.lock().ok().and_then(|mut g| g.take());
                        if let Some(latest_snap) = latest
                            && let Ok(mut ctrl) = ctrl_flush.lock()
                        {
                            ctrl.sync_frame_backdrop(&latest_snap, &rt_flush);
                        }
                        false
                    });
                }
            })
            .on_window_released(move |_| {
                if let Ok(mut ctrl) = ctrl_rel.lock() {
                    ctrl.on_hwnd_released(&rt_rel);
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
        .options(shell_overlay_window_options(
            layout.monitor_origin,
            headless_px,
            true,
            initially_visible,
        ))
        .boxed()
}

/// Wires live [`IslandCallbacks`] into `island_handle`, binds `controller` into `runtime`, and
/// activates NanoIsland lazily only if `preferences.island.enabled == true`.
pub(crate) fn wire_island_callbacks_and_hooks(
    is_headless: bool,
    runtime: &Arc<ShellRuntime>,
    island_handle: &AppHandle<NanoIslandState>,
    controller: &Arc<Mutex<NanoIslandController>>,
) {
    runtime.register_island_handle(island_handle.clone());
    let ctrl_clone = Arc::clone(controller);
    runtime.register_island_controller(ctrl_clone);

    let (module_hub, visible_for_hud, live_hwnds, top_edge_exclusion, cursor_hit_cache, shared_polled_inside) = {
        let mut ctrl = controller.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.bind_handle(island_handle.clone());
        let hub = ctrl.module_hub();
        hub.bind_runtime_and_handle(Arc::downgrade(runtime), island_handle.clone());
        let (hit_cache, polled_inside) = ctrl.cursor_hit_cache_handles();
        (
            hub,
            ctrl.visible_for_hud_flag(),
            ctrl.live_hwnds_handle(),
            ctrl.top_edge_exclusion_handle(),
            hit_cache,
            polled_inside,
        )
    };

    let callbacks = build_island_callbacks(runtime, controller, Some(Arc::clone(&module_hub)));
    let init_dark = runtime.effective_dark_theme();
    let init_rt = runtime.effective_reduce_transparency();
    let init_rm = runtime.effective_reduce_motion();
    let init_locale = runtime.locale();
    let init_blur = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .blur;
    island_handle.update_if(move |st, _| {
        st.callbacks = callbacks;
        if !is_headless {
            st.dark_mode = init_dark;
            st.reduce_transparency = init_rt;
            st.reduce_motion = init_rm;
            st.blur_percent = init_blur;
            st.locale = init_locale;
        }
        false
    });

    let hooks = Arc::new(LiveIslandHooks {
        runtime: Arc::downgrade(runtime),
        controller: Arc::clone(controller),
        module_hub,
        visible_for_hud,
        live_hwnds,
        top_edge_exclusion,
        cursor_hit_cache,
        shared_polled_inside,
        pending_media: Arc::new(Mutex::new(None)),
        pending_hud: Arc::new(Mutex::new(None)),
        pending_lyric: Arc::new(Mutex::new(None)),
        pending_network: Arc::new(Mutex::new(None)),
        pending_widget_trees: Arc::new(AtomicBool::new(false)),
        pending_ecology: Arc::new(Mutex::new(None)),
        pending_cursor_tick: Arc::new(Mutex::new(None)),
    });
    runtime.register_island_hooks(hooks);

    // Lazy activation: if `enabled == false` (default), NEVER show HWND or touch GPU.
    let initial_prefs = runtime.island_preferences();
    if !is_headless && initial_prefs.enabled {
        let weak_ctrl = Arc::downgrade(controller);
        let (handle_opt, op) = if let Ok(mut ctrl) = controller.lock() {
            let op = ctrl.sync_preferences(&initial_prefs, runtime, &weak_ctrl);
            (ctrl.app_handle_clone(), op)
        } else {
            (None, MainWindowOp::None)
        };
        op.apply(handle_opt.as_ref());
    }
}

fn build_hub_action_callback(
    module_hub: Option<Arc<IslandModuleHub>>,
) -> Option<shell_ui::island::IslandHubActionCallback> {
    module_hub.map(|hub| -> shell_ui::island::IslandHubActionCallback {
        Arc::new(move |action| {
            hub.dispatch_action_for_ui(action);
        })
    })
}

fn build_island_callbacks(
    runtime: &Arc<ShellRuntime>,
    controller: &Arc<Mutex<NanoIslandController>>,
    module_hub: Option<Arc<IslandModuleHub>>,
) -> IslandCallbacks {
    let rt_prev = Arc::downgrade(runtime);
    let rt_play = Arc::downgrade(runtime);
    let rt_next = Arc::downgrade(runtime);
    let rt_widget = Arc::downgrade(runtime);
    let rt_req_detach = Arc::downgrade(runtime);
    let ctrl_req_detach = Arc::downgrade(controller);
    let rt_detach = Arc::downgrade(runtime);
    let ctrl_detach = Arc::downgrade(controller);
    let rt_merge = Arc::downgrade(runtime);
    let ctrl_merge = Arc::downgrade(controller);
    let rt_drag = Arc::downgrade(runtime);
    let ctrl_drag = Arc::downgrade(controller);
    let rt_drag_phase = Arc::downgrade(runtime);
    let ctrl_drag_phase = Arc::downgrade(controller);
    let rt_settings = Arc::downgrade(runtime);
    let rt_workshop = Arc::downgrade(runtime);
    let rt_recall = Arc::downgrade(runtime);
    let rt_hits = Arc::downgrade(runtime);
    let ctrl_hits = Arc::downgrade(controller);
    let pending_hit_rects: Arc<Mutex<Option<Vec<[f32; 4]>>>> = Arc::new(Mutex::new(None));
    let rt_phase = Arc::downgrade(runtime);
    let ctrl_phase = Arc::downgrade(controller);
    let on_hub_action = build_hub_action_callback(module_hub);

    IslandCallbacks {
        on_media_prev: Some(Arc::new(move || {
            if let Some(rt) = rt_prev.upgrade() {
                rt.media_skip_previous();
            }
        })),
        on_media_play_pause: Some(Arc::new(move || {
            if let Some(rt) = rt_play.upgrade() {
                rt.media_toggle_play_pause();
            }
        })),
        on_media_next: Some(Arc::new(move || {
            if let Some(rt) = rt_next.upgrade() {
                rt.media_skip_next();
            }
        })),
        on_widget_action: Some(Arc::new(move |token| {
            if let Some(rt) = rt_widget.upgrade() {
                dispatch_island_widget_action(token, &rt);
            }
        })),
        on_request_detach_module: Some(Arc::new(move |widget_id| {
            if let (Some(rt), Some(ctrl_arc)) = (rt_req_detach.upgrade(), ctrl_req_detach.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.request_animated_detach_from_main(
                    &widget_id,
                    &rt,
                    &Arc::downgrade(&ctrl_arc),
                );
            }
        })),
        on_detach_module: Some(Arc::new(move |widget_id, pos_dip| {
            if let (Some(rt), Some(ctrl_arc)) = (rt_detach.upgrade(), ctrl_detach.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.detach_module_from_main(&widget_id, pos_dip, &rt, &Arc::downgrade(&ctrl_arc));
            }
        })),
        on_merge_module: Some(Arc::new(move |widget_id| {
            if let (Some(rt), Some(ctrl_arc)) = (rt_merge.upgrade(), ctrl_merge.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.merge_detached_module_back(&widget_id, &rt);
            }
        })),
        on_drag_main_island: Some(Arc::new(move |_| {
            let Some(cursor_px) = get_cursor_pos_px() else {
                return;
            };
            if let (Some(rt), Some(ctrl_arc)) = (rt_drag.upgrade(), ctrl_drag.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.handle_drag_main_island(cursor_px, &rt);
            }
        })),
        on_drag_main_island_phase: Some(Arc::new(move |phase, _| {
            let Some(cursor_px) = get_cursor_pos_px() else {
                return;
            };
            if let (Some(rt), Some(ctrl_arc)) = (rt_drag_phase.upgrade(), ctrl_drag_phase.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.handle_drag_main_island_phase(phase, cursor_px, &rt);
            }
        })),
        on_open_settings: Some(Arc::new(move || {
            if let Some(rt) = rt_settings.upgrade() {
                rt.open_settings_page(shell_ui::settings_window::PAGE_ISLAND_GENERAL);
            }
        })),
        on_open_workshop: Some(Arc::new(move || {
            #[cfg(feature = "feat-widgets")]
            if rt_workshop.upgrade().is_some()
                && let Some(host) = crate::features::widgets_bridge::active_widgets_handle()
            {
                host.open_gallery_workshop();
            }
            #[cfg(not(feature = "feat-widgets"))]
            let _ = &rt_workshop;
        })),
        on_recall_all_detached: Some(Arc::new(move || {
            if let Some(rt) = rt_recall.upgrade() {
                rt.recall_all_detached_islands();
            }
        })),
        on_hit_rects_changed: Some(Arc::new(move |rects| {
            if let Some(ctrl_arc) = ctrl_hits.upgrade() {
                dispatch_hit_rects_update(&ctrl_arc, &pending_hit_rects, &rt_hits, rects);
            }
        })),
        on_phase_changed: Some(Arc::new(move |next_phase| {
            if let (Some(rt), Some(ctrl_arc)) = (rt_phase.upgrade(), ctrl_phase.upgrade()) {
                if let Ok(mut ctrl) = ctrl_arc.try_lock() {
                    ctrl.on_phase_changed(next_phase, &rt);
                } else {
                    let rt_ui = Arc::clone(&rt);
                    rt.windows.menubar_handle.update_if(move |_, _| {
                        if let Ok(mut ctrl) = ctrl_arc.lock() {
                            ctrl.on_phase_changed(next_phase, &rt_ui);
                        }
                        false
                    });
                }
            }
        })),
        on_hub_action,
    }
}

type PendingEcologyBatch = (Vec<isize>, Vec<isize>);
type PendingCursorTick = (Option<(i32, i32)>, bool, u64);

struct LiveIslandHooks {
    runtime: Weak<ShellRuntime>,
    controller: Arc<Mutex<NanoIslandController>>,
    module_hub: Arc<IslandModuleHub>,
    visible_for_hud: Arc<AtomicBool>,
    live_hwnds: Arc<RwLock<Vec<isize>>>,
    top_edge_exclusion: Arc<RwLock<Option<(isize, i32, i32)>>>,
    cursor_hit_cache: Arc<RwLock<IslandCursorHitCache>>,
    shared_polled_inside: Arc<AtomicU8>,
    pending_media: Arc<Mutex<Option<Option<IslandMediaActivity>>>>,
    pending_hud: Arc<Mutex<Option<IslandSystemHudActivity>>>,
    pending_lyric: Arc<Mutex<Option<Option<String>>>>,
    pending_network: Arc<Mutex<Option<(f32, f32)>>>,
    pending_widget_trees: Arc<AtomicBool>,
    pending_ecology: Arc<Mutex<Option<PendingEcologyBatch>>>,
    pending_cursor_tick: Arc<Mutex<Option<PendingCursorTick>>>,
}

impl LiveIslandHooks {
    fn schedule_media_update(&self, next: Option<IslandMediaActivity>) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if coalesce_pending(&self.pending_media, next) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_media = Arc::clone(&self.pending_media);
            rt.windows.menubar_handle.update_if(move |_, _| {
                let latest = pending_media.lock().ok().and_then(|mut g| g.take());
                if let Some(media_opt) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    match media_opt {
                        Some(media) => ctrl.push_media(media),
                        None => ctrl.clear_media(),
                    }
                }
                false
            });
        }
    }
}

impl IslandRuntimeHooks for LiveIslandHooks {
    fn toggle(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                let op = ctrl.toggle_from_shortcut(&rt_ui, &weak);
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
            false
        });
    }

    fn sync_preferences(&self, prefs: &NanoIslandPreferences) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let next = prefs.clone();
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                let op = ctrl.sync_preferences(&next, &rt_ui, &weak);
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
            false
        });
    }

    fn preview_scale(&self, scale_percent: Option<u32>) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.preview_scale(scale_percent, &rt_ui);
            }
            false
        });
    }

    fn sync_appearance(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.sync_appearance(&rt_ui, &weak);
            }
            false
        });
    }

    fn recall_all_detached(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.recall_all_detached(&rt_ui);
            }
            false
        });
    }

    fn push_media(&self, media: IslandMediaActivity) {
        self.schedule_media_update(Some(media));
    }

    fn push_media_snapshot(&self, media: crate::os_services::MediaPlaybackSnapshot) {
        let (vol_01, muted) = self
            .runtime
            .upgrade()
            .map(|rt| {
                let st = rt
                    .telemetry.last_system_status
                    .read()
                    .unwrap_or_else(|e| e.into_inner());
                (
                    f32::from(st.volume_percent.unwrap_or(70).min(100)) / 100.0,
                    st.is_muted,
                )
            })
            .unwrap_or((0.7, false));
        let act = self.module_hub.update_media_snapshot(media, vol_01, muted);
        self.schedule_media_update(act);
    }

    fn push_media_volume(&self, volume_01: f32, muted: bool) {
        if let Some(act) = self.module_hub.update_media_volume(volume_01, muted) {
            self.schedule_media_update(Some(act));
        }
    }

    fn clear_media(&self) {
        self.schedule_media_update(None);
    }

    fn push_lyric(&self, lyric: Option<String>) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if coalesce_pending(&self.pending_lyric, lyric) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_lyric = Arc::clone(&self.pending_lyric);
            rt.windows.menubar_handle.update_if(move |_, _| {
                let latest = pending_lyric.lock().ok().and_then(|mut g| g.take());
                if let Some(lyric_opt) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.push_lyric(lyric_opt);
                }
                false
            });
        }
    }

    fn push_network(&self, down_kbps: f32, up_kbps: f32) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if coalesce_pending(&self.pending_network, (down_kbps, up_kbps)) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_network = Arc::clone(&self.pending_network);
            rt.windows.menubar_handle.update_if(move |_, _| {
                let latest = pending_network.lock().ok().and_then(|mut g| g.take());
                if let Some((down, up)) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.push_network(down, up);
                }
                false
            });
        }
    }

    fn push_hud(&self, hud: IslandSystemHudActivity) -> bool {
        let Some(rt) = self.runtime.upgrade() else {
            return false;
        };
        // Fast lock-free eligibility check on the caller thread so background audio/device
        // threads NEVER acquire `Mutex<NanoIslandController>` or invoke cross-thread
        // `SetWindowPos` on the UI-thread-owned island HWND (preventing AB-BA AppHang deadlocks).
        if !self.visible_for_hud.load(Ordering::Acquire)
            || !rt.island_preferences().show_system_hud
        {
            return false;
        }
        if coalesce_pending(&self.pending_hud, hud) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_hud = Arc::clone(&self.pending_hud);
            let rt_ui = Arc::clone(&rt);
            rt.windows.menubar_handle.update_if(move |_, _| {
                let latest = pending_hud.lock().ok().and_then(|mut g| g.take());
                if let Some(next_hud) = latest {
                    let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                        let (_, op) = ctrl.push_hud(next_hud, &rt_ui);
                        (ctrl.app_handle_clone(), op)
                    } else {
                        (None, MainWindowOp::None)
                    };
                    op.apply(handle_opt.as_ref());
                }
                false
            });
        }
        true
    }

    fn is_visible_for_hud(&self) -> bool {
        self.visible_for_hud.load(Ordering::Acquire)
    }

    fn on_display_topology_changed(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_display_topology_changed(&rt_ui, &weak);
            }
            false
        });
    }

    fn on_cursor_monitor_changed(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_cursor_monitor_changed(&rt_ui);
            }
            false
        });
    }

    fn on_oled_shift_tick(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_oled_shift_tick(&rt_ui);
            }
            false
        });
    }

    fn on_cursor_poller_tick(
        &self,
        cursor_px: Option<(i32, i32)>,
        mouse_pressed_edge: bool,
        now_ms: u64,
    ) {
        if !self.visible_for_hud.load(Ordering::Acquire) {
            return;
        }
        // Fast lock-free geometric hit test on the `autohide_poller` thread: only wake the main
        // UI thread when cursor inside/outside state actually flips or an outside click occurs
        // while Expanded (eliminating the 50 Hz main-thread wake & snapshot-clone storm).
        let fast_eval = self
            .cursor_hit_cache
            .read()
            .map(|cache| cache.evaluate(cursor_px, mouse_pressed_edge))
            .unwrap_or(CursorFastEval::Ignore);
        match fast_eval {
            CursorFastEval::Ignore => return,
            CursorFastEval::Inside(inside) => {
                let code = if inside { 2 } else { 1 };
                if self.shared_polled_inside.load(Ordering::Acquire) == code {
                    return;
                }
            }
            CursorFastEval::OutsideClick => {}
        }
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let should_schedule = self
            .pending_cursor_tick
            .lock()
            .map(|mut pending| {
                let was_none = pending.is_none();
                let merged_click = mouse_pressed_edge || pending.as_ref().is_some_and(|prev| prev.1);
                *pending = Some((cursor_px, merged_click, now_ms));
                was_none
            })
            .unwrap_or(false);
        if should_schedule {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_tick = Arc::clone(&self.pending_cursor_tick);
            let rt_ui = Arc::clone(&rt);
            rt.windows.menubar_handle.update_if(move |_, _| {
                let latest = pending_tick.lock().ok().and_then(|mut g| g.take());
                if let Some((cursor, clicked, ts_ms)) = latest
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.on_cursor_poller_tick(cursor, clicked, ts_ms, &rt_ui);
                }
                false
            });
        }
    }

    fn on_external_foreground_changed(&self) {
        if !self.visible_for_hud.load(Ordering::Acquire) {
            return;
        }
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let ctrl_arc = Arc::clone(&self.controller);
        rt.windows.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_external_foreground_changed();
            }
            false
        });
    }

    fn sync_ecology(&self, fullscreen_monitors: &[isize], maximized_monitors: &[isize]) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if coalesce_pending(
            &self.pending_ecology,
            (fullscreen_monitors.to_vec(), maximized_monitors.to_vec()),
        ) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_ecology = Arc::clone(&self.pending_ecology);
            let rt_ui = Arc::clone(&rt);
            rt.windows.menubar_handle.update_if(move |_, _| {
                let latest = pending_ecology.lock().ok().and_then(|mut g| g.take());
                if let Some((fs, mx)) = latest {
                    let (handle_opt, op) = if let Ok(mut ctrl) = ctrl_arc.lock() {
                        let op = ctrl.sync_ecology_state(&fs, &mx, &rt_ui);
                        (ctrl.app_handle_clone(), op)
                    } else {
                        (None, MainWindowOp::None)
                    };
                    op.apply(handle_opt.as_ref());
                }
                false
            });
        }
    }

    fn sync_widget_trees(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if !self.pending_widget_trees.swap(true, Ordering::AcqRel) {
            let ctrl_arc = Arc::clone(&self.controller);
            let pending_flag = Arc::clone(&self.pending_widget_trees);
            let rt_ui = Arc::clone(&rt);
            rt.windows.menubar_handle.update_if(move |_, _| {
                pending_flag.store(false, Ordering::Release);
                if let Ok(mut ctrl) = ctrl_arc.lock() {
                    ctrl.sync_widget_trees(&rt_ui);
                }
                false
            });
        }
    }

    fn all_island_hwnds(&self) -> Vec<isize> {
        self.live_hwnds
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn top_edge_exclusion_x_px(&self, monitor_hmon: isize) -> Option<(i32, i32)> {
        let guard = self
            .top_edge_exclusion
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let (hmon, left, right) = (*guard)?;
        if hmon == 0 || monitor_hmon == 0 || hmon == monitor_hmon {
            Some((left, right))
        } else {
            None
        }
    }

    fn push_live_activity(&self, entry: LiveActivityEntry) {
        self.module_hub.push_live_activity(entry);
    }

    fn finish_live_activity(&self, task_id: &str) {
        self.module_hub.finish_live_activity(task_id);
    }

    fn ingest_im_notification(&self, app_id: &str, title: &str, body: &str) {
        self.module_hub
            .ingest_im_notification(app_id, title, body);
    }

    fn ingest_im_notification_ex(
        &self,
        app_id: &str,
        app_name: &str,
        title: &str,
        body: &str,
        emit_alert: bool,
    ) {
        self.module_hub
            .ingest_im_notification_ex(app_id, app_name, title, body, emit_alert);
    }

    fn ingest_im_window_flash(&self, hwnd: isize, app_id_or_exe: &str, title: &str) {
        self.module_hub
            .ingest_im_window_flash(hwnd, app_id_or_exe, title);
    }

    fn sync_wireless_devices(&self, devices: Vec<shell_island_sense::RawWirelessDevice>) {
        self.module_hub.sync_external_wireless_devices(devices);
    }

    fn mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        self.module_hub.mail_account_summaries()
    }

    fn upsert_mail_account(
        &self,
        config: MailAccountConfig,
        password: String,
    ) -> Result<(), String> {
        self.module_hub.upsert_mail_account(config, password)
    }

    fn delete_mail_account(&self, account_id: &str) {
        self.module_hub.delete_mail_account(account_id);
    }

    fn sync_mail_now(&self) {
        self.module_hub.sync_mail_now();
    }

    fn calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        self.module_hub.calendar_account_summaries()
    }

    fn upsert_calendar_account(
        &self,
        account_id: String,
        label: String,
        provider: CalendarProviderKind,
        endpoint_url: String,
        username: String,
        password: String,
    ) -> Result<(), String> {
        self.module_hub.upsert_calendar_account(
            account_id,
            label,
            provider,
            endpoint_url,
            username,
            password,
        )
    }

    fn delete_calendar_account(&self, account_id: &str) {
        self.module_hub.delete_calendar_account(account_id);
    }

    fn sync_calendar_now(&self) {
        self.module_hub.sync_calendar_now();
    }

    fn ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        self.module_hub.ai_account_summaries()
    }

    fn upsert_ai_account(
        &self,
        account_id: String,
        label: String,
        provider: AiProviderKind,
        endpoint_url: String,
        api_key: String,
        pin_on_resident_bar: bool,
    ) -> Result<(), String> {
        self.module_hub.upsert_ai_account(
            account_id,
            label,
            provider,
            endpoint_url,
            api_key,
            pin_on_resident_bar,
        )
    }

    fn delete_ai_account(&self, account_id: &str) {
        self.module_hub.delete_ai_account(account_id);
    }

    fn sync_ai_now(&self) {
        self.module_hub.sync_ai_now();
    }

    fn shutdown(&self) {
        if let Some(rt) = self.runtime.upgrade() {
            let (handle_opt, op) = if let Ok(mut ctrl) = self.controller.lock() {
                let op = ctrl.shutdown(&rt);
                (ctrl.app_handle_clone(), op)
            } else {
                (None, MainWindowOp::None)
            };
            op.apply(handle_opt.as_ref());
        }
        self.module_hub.shutdown();
    }
}

#[cfg(test)]
mod pending_hit_rects_tests {
    use super::*;
    use crate::island_window::tests::build_test_runtime;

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
        let rt = build_test_runtime();
        let ctrl_arc = Arc::new(Mutex::new(NanoIslandController::new(true)));
        let pending: Arc<Mutex<Option<Vec<[f32; 4]>>>> = Arc::new(Mutex::new(None));
        let rt_weak = Arc::downgrade(&rt);

        let rect_stale = vec![[16.0, 16.0, 240.0, 44.0]];
        let rect_latest = vec![[16.0, 16.0, 460.0, 268.0]];
        {
            let _held = ctrl_arc.lock().expect("hold controller lock");
            dispatch_hit_rects_update(&ctrl_arc, &pending, &rt_weak, rect_stale);
            dispatch_hit_rects_update(&ctrl_arc, &pending, &rt_weak, rect_latest.clone());
            assert_eq!(
                *pending.lock().unwrap(),
                Some(rect_latest.clone()),
                "contended try_lock must retain latest hit rects instead of dropping them"
            );
        }

        let rect_after = vec![[20.0, 16.0, 280.0, 44.0]];
        dispatch_hit_rects_update(&ctrl_arc, &pending, &rt_weak, rect_after.clone());
        assert!(pending.lock().unwrap().is_none());
        assert_eq!(ctrl_arc.lock().unwrap().last_hit_rects_dip, rect_after);
    }
}

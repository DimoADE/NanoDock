//! Rune `App` / `WindowSpec` builder and [`IslandRuntimeHooks`] implementation for NanoIsland.

use std::sync::{Arc, Mutex, Weak};

use rune::{AnyWindowSpec, App, AppHandle, AppSpec, WindowSpec};
use shell_island_core::LiveActivityEntry;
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
use super::controller::{IslandFrameSnapshot, NanoIslandController};
use super::data_bridge::dispatch_island_widget_action;
use super::module_hub::IslandModuleHub;
use super::scenes::{ISLAND_SCENES, resolve_headless_island_size_dip};

/// Builds the Rune `App<NanoIslandState>` with strict zero-FPS polling and all 14 headless scenes.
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
            st.v2 = initial_v2;
            st.locale = initial_locale;
            st.canvas_size_dip = size_dip;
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
        let ctrl_rel = Arc::clone(controller);
        let rt_rel = Arc::clone(runtime);
        island_app
            .windowless()
            .release_gpu_when_closed()
            .on_window(move |wh| {
                if let Some(hwnd) = extract_win32_hwnd(wh)
                    && let Ok(mut ctrl) = ctrl_win.lock()
                {
                    ctrl.attach_hwnd(wh, hwnd, &rt_win);
                }
            })
            .on_frame_drawn(move |rt_frame| {
                let st = &rt_frame.state;
                let rect = st.current_capsule_rect_dip(st.canvas_size_dip.0, st.canvas_size_dip.1);
                let detached_rect_dip = st.bridge_drag.as_ref().map(|d| d.detached_rect_dip);
                let snap = IslandFrameSnapshot {
                    style_mode: st.config.style_mode,
                    reduce_transparency: st.reduce_transparency,
                    phase: st.phase,
                    capsule_rect_dip: rect,
                    detached_rect_dip,
                };
                if let Ok(mut ctrl) = ctrl_drawn.try_lock() {
                    ctrl.sync_frame_backdrop(&snap);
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

    let module_hub = if let Ok(mut ctrl) = controller.lock() {
        ctrl.bind_handle(island_handle.clone());
        let hub = ctrl.module_hub();
        hub.bind_runtime_and_handle(Arc::downgrade(runtime), island_handle.clone());
        Some(hub)
    } else {
        None
    };

    let callbacks = build_island_callbacks(runtime, controller, module_hub, island_handle);
    let init_dark = runtime.effective_dark_theme();
    let init_rt = runtime.effective_reduce_transparency();
    let init_rm = runtime.effective_reduce_motion();
    let init_locale = runtime.locale();
    island_handle.update_if(move |st, _| {
        st.callbacks = callbacks;
        if !is_headless {
            st.dark_mode = init_dark;
            st.reduce_transparency = init_rt;
            st.reduce_motion = init_rm;
            st.locale = init_locale;
        }
        false
    });

    let hooks = Arc::new(LiveIslandHooks {
        runtime: Arc::downgrade(runtime),
        controller: Arc::clone(controller),
    });
    runtime.register_island_hooks(hooks);

    // Lazy activation: if `enabled == false` (default), NEVER show HWND or touch GPU.
    let initial_prefs = runtime.island_preferences();
    if !is_headless && initial_prefs.enabled {
        let weak_ctrl = Arc::downgrade(controller);
        if let Ok(mut ctrl) = controller.lock() {
            ctrl.sync_preferences(&initial_prefs, runtime, &weak_ctrl);
        }
    }
}

fn build_hub_action_callback(
    module_hub: Option<Arc<IslandModuleHub>>,
    island_handle: &AppHandle<NanoIslandState>,
) -> Option<shell_ui::island::IslandHubActionCallback> {
    let hub_handle = island_handle.clone();
    module_hub.map(|hub| -> shell_ui::island::IslandHubActionCallback {
        Arc::new(move |action| {
            let _ = hub.dispatch_action(action);
            let snap = hub.snapshot();
            hub_handle.update(move |st, _| st.set_hub_snapshot(snap));
        })
    })
}

fn build_island_callbacks(
    runtime: &Arc<ShellRuntime>,
    controller: &Arc<Mutex<NanoIslandController>>,
    module_hub: Option<Arc<IslandModuleHub>>,
    island_handle: &AppHandle<NanoIslandState>,
) -> IslandCallbacks {
    let rt_prev = Arc::downgrade(runtime);
    let rt_play = Arc::downgrade(runtime);
    let rt_next = Arc::downgrade(runtime);
    let rt_widget = Arc::downgrade(runtime);
    let rt_detach = Arc::downgrade(runtime);
    let ctrl_detach = Arc::downgrade(controller);
    let rt_merge = Arc::downgrade(runtime);
    let ctrl_merge = Arc::downgrade(controller);
    let rt_drag = Arc::downgrade(runtime);
    let ctrl_drag = Arc::downgrade(controller);
    let rt_settings = Arc::downgrade(runtime);
    let rt_workshop = Arc::downgrade(runtime);
    let rt_recall = Arc::downgrade(runtime);
    let ctrl_hits = Arc::downgrade(controller);
    let rt_phase = Arc::downgrade(runtime);
    let ctrl_phase = Arc::downgrade(controller);
    let on_hub_action = build_hub_action_callback(module_hub, island_handle);

    IslandCallbacks {
        on_media_prev: Some(Arc::new(move || {
            if let Some(rt) = rt_prev.upgrade() { rt.media_skip_previous(); }
        })),
        on_media_play_pause: Some(Arc::new(move || {
            if let Some(rt) = rt_play.upgrade() { rt.media_toggle_play_pause(); }
        })),
        on_media_next: Some(Arc::new(move || {
            if let Some(rt) = rt_next.upgrade() { rt.media_skip_next(); }
        })),
        on_widget_action: Some(Arc::new(move |token| {
            if let Some(rt) = rt_widget.upgrade() { dispatch_island_widget_action(token, &rt); }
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
            let Some(cursor_px) = get_cursor_pos_px() else { return; };
            if let (Some(rt), Some(ctrl_arc)) = (rt_drag.upgrade(), ctrl_drag.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.lock()
            {
                ctrl.handle_drag_main_island(cursor_px, &rt);
            }
        })),
        on_open_settings: Some(Arc::new(move || {
            if let Some(rt) = rt_settings.upgrade()
                && let Some(widgets) = crate::widgets::resolve_widgets_controller(&rt)
                && let Ok(ctrl) = widgets.lock()
            {
                ctrl.open_gallery_island(&rt);
            }
        })),
        on_open_workshop: Some(Arc::new(move || {
            if let Some(rt) = rt_workshop.upgrade()
                && let Some(widgets) = crate::widgets::resolve_widgets_controller(&rt)
                && let Ok(ctrl) = widgets.lock()
            {
                ctrl.open_gallery_workshop(&rt);
            }
        })),
        on_recall_all_detached: Some(Arc::new(move || {
            if let Some(rt) = rt_recall.upgrade() { rt.recall_all_detached_islands(); }
        })),
        on_hit_rects_changed: Some(Arc::new(move |rects| {
            if let Some(ctrl_arc) = ctrl_hits.upgrade()
                && let Ok(mut ctrl) = ctrl_arc.try_lock()
            {
                ctrl.sync_hit_regions(&rects);
            }
        })),
        on_phase_changed: Some(Arc::new(move |next_phase| {
            if let (Some(rt), Some(ctrl_arc)) = (rt_phase.upgrade(), ctrl_phase.upgrade())
                && let Ok(mut ctrl) = ctrl_arc.try_lock()
            {
                ctrl.on_phase_changed(next_phase, &rt);
            }
        })),
        on_hub_action,
    }
}

struct LiveIslandHooks {
    runtime: Weak<ShellRuntime>,
    controller: Arc<Mutex<NanoIslandController>>,
}

impl IslandRuntimeHooks for LiveIslandHooks {
    fn toggle(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.toggle_from_shortcut(&rt_ui, &weak);
            }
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
        rt.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.sync_preferences(&next, &rt_ui, &weak);
            }
            false
        });
    }

    fn preview_scale(&self, scale_percent: Option<u32>) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.menubar_handle.update_if(move |_, _| {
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
        rt.menubar_handle.update_if(move |_, _| {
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
        rt.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.recall_all_detached(&rt_ui);
            }
            false
        });
    }

    fn push_media(&self, media: IslandMediaActivity) {
        if let Ok(mut ctrl) = self.controller.try_lock() {
            ctrl.push_media(media);
        }
    }

    fn push_lyric(&self, lyric: Option<String>) {
        if let Ok(mut ctrl) = self.controller.try_lock() {
            ctrl.push_lyric(lyric);
        }
    }

    fn push_network(&self, down_kbps: f32, up_kbps: f32) {
        if let Ok(mut ctrl) = self.controller.try_lock() {
            ctrl.push_network(down_kbps, up_kbps);
        }
    }

    fn push_hud(&self, hud: IslandSystemHudActivity) -> bool {
        let Some(rt) = self.runtime.upgrade() else {
            return false;
        };
        self.controller
            .lock()
            .is_ok_and(|mut ctrl| ctrl.push_hud(hud, &rt))
    }

    fn on_display_topology_changed(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        let weak = Arc::downgrade(&self.controller);
        let ctrl_arc = Arc::clone(&self.controller);
        let rt_ui = Arc::clone(&rt);
        rt.menubar_handle.update_if(move |_, _| {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_display_topology_changed(&rt_ui, &weak);
            }
            false
        });
    }

    fn sync_ecology(&self, fullscreen_monitors: &[isize], maximized_monitors: &[isize]) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if let Ok(mut ctrl) = self.controller.try_lock() {
            ctrl.sync_ecology_state(fullscreen_monitors, maximized_monitors, &rt);
        }
    }

    fn sync_widget_trees(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if let Ok(mut ctrl) = self.controller.try_lock() {
            ctrl.sync_widget_trees(&rt);
        }
    }

    fn all_island_hwnds(&self) -> Vec<isize> {
        self.controller
            .try_lock()
            .map(|ctrl| ctrl.all_hwnds())
            .unwrap_or_default()
    }

    fn push_live_activity(&self, entry: LiveActivityEntry) {
        if let Ok(ctrl) = self.controller.try_lock() {
            ctrl.module_hub().push_live_activity(entry);
        }
    }

    fn finish_live_activity(&self, task_id: &str) {
        if let Ok(ctrl) = self.controller.try_lock() {
            ctrl.module_hub().finish_live_activity(task_id);
        }
    }

    fn ingest_im_notification(&self, app_id: &str, title: &str, body: &str) {
        if let Ok(ctrl) = self.controller.try_lock() {
            ctrl.module_hub()
                .ingest_im_notification(app_id, title, body);
        }
    }

    fn shutdown(&self) {
        let Some(rt) = self.runtime.upgrade() else {
            return;
        };
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.shutdown(&rt);
        }
    }
}

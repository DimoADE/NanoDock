//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] and [`PopoverController`] to
//! the self-contained `feat-stage-manager` vertical feature crate (`StageManagerHostBridge`,
//! `StageManagerFeature`, `StageManagerService`, `StageManagerHandle`, `MinimizeArbitrator`,
//! and the SHM watchdog child entrypoint).
//!
//! Provides symmetric `#[cfg(feature = "feat-stage-manager")]` and
//! `#[cfg(not(feature = "feat-stage-manager"))]` entry points so disabling `feat-stage-manager`
//! compiles cleanly with 0 errors and lets Dock Genie handle minimizes standalone.

#[cfg(feature = "feat-stage-manager")]
mod enabled {
    use std::sync::{Arc, Mutex, Weak};
    use std::time::Duration;

    use feat_stage_manager::{
        STAGE_MANAGER_FEATURE_ID, StageManagerFeature, StageManagerHostBridge,
        StageOverlayAvoidanceSnapshot,
    };
    pub use feat_stage_manager::{
        StageDockRoute, StageManagerHandle, StageManagerService, decide_stage_dock_click_route,
        resolve_stage_dock_active_flag,
    };
    pub use feat_stage_manager::host::filter::{
        query_monitor_device_name, resolve_window_app_key,
    };
    use nano_core::RenderRuntimeSignals;
    use nano_shell_api::{
        FeatureRegistry, MinimizeArbitrator, MinimizeDecision, MinimizeSource, SettingsContributor,
        ShellFeature,
    };
    use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

    use crate::popovers::{PopoverController, build_control_center_state};
    use crate::state::ShellRuntime;

    static ACTIVE_STAGE_FEATURE: Mutex<Option<Arc<StageManagerFeature>>> = Mutex::new(None);
    static ACTIVE_RENDER_SIGNALS: Mutex<Option<Arc<RenderRuntimeSignals>>> = Mutex::new(None);

    /// Returns the process-wide shared [`RenderRuntimeSignals`] bus for Stage Manager & optical sync.
    pub fn shared_render_signals() -> Arc<RenderRuntimeSignals> {
        let mut guard = ACTIVE_RENDER_SIGNALS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Arc::clone(guard.get_or_insert_with(|| Arc::new(RenderRuntimeSignals::new())))
    }

    /// Adapts `Arc<ShellRuntime>` and `Weak<Mutex<PopoverController>>` onto
    /// [`StageManagerHostBridge`].
    pub struct ShellRuntimeStageManagerBridge {
        runtime: Weak<ShellRuntime>,
        popover: Weak<Mutex<PopoverController>>,
        render_signals: Arc<RenderRuntimeSignals>,
    }

    impl ShellRuntimeStageManagerBridge {
        #[must_use]
        pub fn new(
            runtime: &Arc<ShellRuntime>,
            popover: &Arc<Mutex<PopoverController>>,
        ) -> Self {
            Self {
                runtime: Arc::downgrade(runtime),
                popover: Arc::downgrade(popover),
                render_signals: shared_render_signals(),
            }
        }
    }

    impl StageManagerHostBridge for ShellRuntimeStageManagerBridge {
        fn initial_own_hwnds(&self) -> Vec<isize> {
            self.runtime
                .upgrade()
                .map(|rt| rt.own_hwnds_vec())
                .unwrap_or_default()
        }

        fn lookup_dock_icon_rgba(&self, _hwnd: isize, app_key: &str) -> Option<(u32, u32, Vec<u8>)> {
            let rt = self.runtime.upgrade()?;
            let img = rt.icon_store.dock_fallback_rgba(app_key)?;
            Some((img.width, img.height, img.rgba))
        }

        fn dismiss_popovers(&self) {
            let Some(rt_up) = self.runtime.upgrade() else {
                return;
            };
            let pop_weak = self.popover.clone();
            let rt_ui = Arc::clone(&rt_up);
            rt_up.windows.popover_handle.update(move |state, _| {
                if let Some(pop_arc) = pop_weak.upgrade()
                    && let Ok(mut ctrl) = pop_arc.lock()
                    && ctrl.active_source.is_some()
                {
                    let dismissed_menubar_kind = ctrl.active_menubar_trigger();
                    ctrl.close_with_state(state, &rt_ui);
                    if let Some(kind) = dismissed_menubar_kind {
                        ctrl.record_outside_menubar_dismiss(kind);
                    }
                }
            });
        }

        fn shared_d3d11_device(&self) -> Option<Result<(ID3D11Device, ID3D11DeviceContext), String>> {
            Some(
                crate::os_services::live_window_capture::shared_bgra_d3d11_device()
                    .map(|shared| (shared.device, shared.context)),
            )
        }

        fn render_runtime_signals(&self) -> Option<Arc<RenderRuntimeSignals>> {
            Some(Arc::clone(&self.render_signals))
        }

        fn shell_overlay_avoidance(&self) -> Option<StageOverlayAvoidanceSnapshot> {
            let rt = self.runtime.upgrade()?;
            let mut overlay_anchors = Vec::with_capacity(12);
            let mut popover_exempt_hwnds = Vec::with_capacity(6);
            for (_, hwnd) in rt.all_menubar_hwnds_with_monitors() {
                if hwnd != 0 {
                    overlay_anchors.push(hwnd);
                    popover_exempt_hwnds.push(hwnd);
                }
            }
            for hwnd in [rt.dock_hwnd(), rt.popover_hwnd()] {
                if hwnd != 0 {
                    popover_exempt_hwnds.push(hwnd);
                }
            }
            for hwnd in [
                rt.dock_hwnd(),
                rt.popover_hwnd(),
                rt.center_mist_hwnd(),
                rt.volume_hud_hwnd(),
                rt.spotlight_hwnd(),
                rt.toast_banner_hwnd(),
                rt.apps_launcher_hwnd(),
            ] {
                if hwnd != 0 {
                    overlay_anchors.push(hwnd);
                }
            }
            overlay_anchors.extend(rt.all_island_hwnds());
            Some(StageOverlayAvoidanceSnapshot {
                overlay_anchors,
                popover_hwnd: rt.popover_hwnd(),
                popover_exempt_hwnds,
                desktop_widgets_hwnds: rt.all_desktop_widgets_hwnds(),
            })
        }

        fn is_reduce_motion_enabled(&self) -> bool {
            self.runtime
                .upgrade()
                .is_some_and(|rt| rt.effective_reduce_motion())
        }

        fn on_config_changed(&self, cfg: &feat_stage_manager::StageManagerConfig) {
            if !cfg.enabled {
                let _ = feat_stage_manager::release_preview_device_now();
            }
            if let Some(rt) = self.runtime.upgrade() {
                let next_cc = build_control_center_state(&rt);
                rt.windows.popover_handle.update_if(move |state, _| {
                    match &state.content {
                        shell_ui::PopoverContent::ControlCenter(cur) if *cur != next_cc => {
                            state.update_control_center(next_cc);
                            true
                        }
                        _ => false,
                    }
                });
                rt.refresh_settings_window();
            }
        }

        fn on_device_lost(&self) {
            let _ = feat_stage_manager::notify_preview_device_lost();
        }

        fn capture_minimized_dwm_thumbnail_rgba(
            &self,
            hwnd: isize,
            max_w: u32,
            max_h: u32,
            timeout: Duration,
        ) -> Option<(u32, u32, Vec<u8>)> {
            crate::os_services::live_window_capture::capture_minimized_dwm_thumbnail_rgba(
                hwnd, max_w, max_h, timeout,
            )
        }

        fn submit_background_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            crate::os_services::thread_pool::submit_mta(task);
        }
    }

    fn register_stage_feature(registry: &FeatureRegistry, feature: &Arc<StageManagerFeature>) {
        let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            STAGE_MANAGER_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SettingsContributor>,
        );
        let _ = registry.register_minimize_arbitrator(
            STAGE_MANAGER_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn MinimizeArbitrator>,
        );
    }

    /// Starts [`StageManagerService`] with [`ShellRuntimeStageManagerBridge`], registers
    /// [`StageManagerFeature`] (`ShellFeature` + `SettingsContributor` + `MinimizeArbitrator`)
    /// onto `runtime.feature_registry`, and binds the live [`StageManagerHandle`] onto `runtime`.
    pub fn start_stage_manager_service(
        runtime: &Arc<ShellRuntime>,
        popover: &Arc<Mutex<PopoverController>>,
    ) -> Result<(StageManagerService, StageManagerHandle), String> {
        let bridge: Arc<dyn StageManagerHostBridge> =
            Arc::new(ShellRuntimeStageManagerBridge::new(runtime, popover));
        let svc = StageManagerService::start_with_bridge(Arc::clone(&bridge))?;
        let handle = svc.handle();
        let feature = Arc::new(StageManagerFeature::with_handle(
            handle.clone(),
            Some(bridge),
        ));
        register_stage_feature(&runtime.feature_registry, &feature);
        if let Ok(mut slot) = ACTIVE_STAGE_FEATURE.lock() {
            *slot = Some(feature);
        }
        runtime.set_stage_manager_handle(Some(handle.clone()));
        runtime.sync_stage_manager_anchors();
        handle.set_reduce_motion_override(runtime.effective_reduce_motion());
        Ok((svc, handle))
    }

    /// Arbitrates a window minimize request through `runtime.feature_registry`'s registered
    /// [`MinimizeArbitrator`]s (i.e. `StageManagerFeature`).
    pub fn arbitrate_minimize(
        runtime: &ShellRuntime,
        hwnd: isize,
        source: MinimizeSource,
    ) -> MinimizeDecision {
        runtime.feature_registry.arbitrate_minimize(hwnd, source)
    }

    /// Intercepts a Genie minimize hook trigger when Stage Manager owns `hwnd`, forwarding any
    /// pre-minimize snapshot before returning `true` so Genie yields cleanly.
    pub fn try_intercept_genie_minimize(
        runtime: &ShellRuntime,
        trigger: &mut shell_win32::GenieMinimizeTrigger,
    ) -> bool {
        let source = if trigger.snapshot.is_some() {
            MinimizeSource::TitlebarButton
        } else {
            MinimizeSource::ExternalMessage
        };
        if let Some(sm) = runtime
            .stage_manager_handle()
            .filter(|sm| sm.is_enabled_and_should_handle_minimize(trigger.hwnd))
        {
            if let Some(s) = trigger.snapshot.take() {
                sm.supply_pre_minimize_snapshot(trigger.hwnd, s.bgra, s.width, s.height);
            }
            let _ = arbitrate_minimize(runtime, trigger.hwnd, source);
            return true;
        }
        arbitrate_minimize(runtime, trigger.hwnd, source) != MinimizeDecision::PassThrough
    }

    /// Returns `true` when any registered [`MinimizeArbitrator`] suppresses the duplicate Dock
    /// minimized tile for `hwnd` because Stage Manager owns it.
    pub fn should_suppress_dock_minimized_tile(runtime: &ShellRuntime, hwnd: isize) -> bool {
        if let Some(feature) = ACTIVE_STAGE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned()
        {
            return feature.should_hide_from_dock_minimized(hwnd);
        }
        runtime.feature_registry.is_window_managed(hwnd)
    }

    /// Tears down the cached [`StageManagerFeature`] reference on shell exit.
    pub fn shutdown_stage_manager() {
        let _ = feat_stage_manager::release_preview_device_now();
        if let Some(feature) = ACTIVE_STAGE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            feature.shutdown();
        }
    }

    /// Runs the Stage Manager SHM watchdog child process and exits if the watchdog flag is present.
    pub fn try_run_watchdog_child_from_env() {
        if let Some(watchdog_pid) = feat_stage_manager::parse_watchdog_arg_from_env() {
            feat_stage_manager::run_watchdog_child(watchdog_pid);
            std::process::exit(0);
        }
    }
}

#[cfg(feature = "feat-stage-manager")]
pub use enabled::{
    ShellRuntimeStageManagerBridge, StageDockRoute, StageManagerHandle, StageManagerService,
    arbitrate_minimize, decide_stage_dock_click_route, query_monitor_device_name,
    resolve_stage_dock_active_flag, resolve_window_app_key, shared_render_signals,
    should_suppress_dock_minimized_tile, shutdown_stage_manager, start_stage_manager_service,
    try_intercept_genie_minimize, try_run_watchdog_child_from_env,
};

#[cfg(not(feature = "feat-stage-manager"))]
mod disabled {
    use std::sync::{Arc, Mutex};

    use nano_shell_api::{MinimizeDecision, MinimizeSource};

    use crate::popovers::PopoverController;
    use crate::state::ShellRuntime;

    /// Zero-sized placeholder service when `feat-stage-manager` is compiled out.
    pub struct StageManagerService;

    /// Zero-sized placeholder handle when `feat-stage-manager` is compiled out.
    #[derive(Clone, Debug, Default)]
    pub struct StageManagerHandle;

    impl StageManagerHandle {
        pub fn register_own_hwnd(&self, _hwnd: isize) {}
        pub fn unregister_own_hwnd(&self, _hwnd: isize) {}
        pub fn notify_own_app_window_shown(&self, _hwnd: isize) {}
        pub fn notify_own_app_join_active_stage(&self, _hwnd: isize) {}
        pub fn notify_own_app_window_closed(&self, _hwnd: isize) {}
        pub fn set_shell_overlay_anchors(&self, _anchors: Vec<isize>, _popover_hwnd: isize) {}
        pub fn set_popover_dismiss_exempt_hwnds(&self, _popover_exempt_hwnds: Vec<isize>) {}
        pub fn set_desktop_widgets_hwnds(&self, _hwnds: Vec<isize>) {}
        pub fn set_reduce_motion_override(&self, _reduce: bool) {}
        pub fn notify_display_changed(&self) {}
        pub fn notify_theme_changed(&self) {}
        pub fn notify_active_window_geometry_changed(&self) {}
        pub fn set_overlay_yield_state(
            &self,
            _screenshot_yielded: bool,
            _non_topmost_target_hwnd: Option<isize>,
            _fullscreen_monitor_rects: Vec<(i32, i32, i32, i32)>,
        ) {
        }
        pub fn set_screenshot_yield_state(
            &self,
            _yielded: bool,
            _non_topmost_target_hwnd: Option<isize>,
        ) {
        }
        pub fn update_config(&self, _cfg: nano_config::StageManagerConfig) {}
        pub fn current_config(&self) -> nano_config::StageManagerConfig {
            nano_config::StageManagerConfig::default()
        }
        pub fn is_enabled(&self) -> bool {
            false
        }
        pub fn is_enabled_and_should_handle_minimize(&self, _hwnd: isize) -> bool {
            false
        }
        pub fn is_enabled_and_hides_from_dock_minimized(&self, _hwnd: isize) -> bool {
            false
        }
        pub fn request_minimize_window(&self, _hwnd: isize) -> bool {
            false
        }
        pub fn supply_pre_minimize_snapshot(
            &self,
            _hwnd: isize,
            _bgra: Vec<u8>,
            _width: u32,
            _height: u32,
        ) {
        }
        pub fn toggle_enabled(&self) -> nano_config::StageManagerConfig {
            nano_config::StageManagerConfig::default()
        }
    }

    pub fn start_stage_manager_service(
        _runtime: &Arc<ShellRuntime>,
        _popover: &Arc<Mutex<PopoverController>>,
    ) -> Result<(StageManagerService, StageManagerHandle), String> {
        Err("Stage Manager feature (`feat-stage-manager`) is disabled in this build.".to_owned())
    }

    pub fn arbitrate_minimize(
        _runtime: &ShellRuntime,
        _hwnd: isize,
        _source: MinimizeSource,
    ) -> MinimizeDecision {
        MinimizeDecision::PassThrough
    }

    pub fn try_intercept_genie_minimize(
        _runtime: &ShellRuntime,
        _trigger: &mut shell_win32::GenieMinimizeTrigger,
    ) -> bool {
        false
    }

    pub fn should_suppress_dock_minimized_tile(_runtime: &ShellRuntime, _hwnd: isize) -> bool {
        false
    }

    pub fn shutdown_stage_manager() {}

    pub fn try_run_watchdog_child_from_env() {}
}

#[cfg(not(feature = "feat-stage-manager"))]
pub use disabled::{
    StageManagerHandle, StageManagerService, arbitrate_minimize,
    should_suppress_dock_minimized_tile, shutdown_stage_manager, start_stage_manager_service,
    try_intercept_genie_minimize, try_run_watchdog_child_from_env,
};

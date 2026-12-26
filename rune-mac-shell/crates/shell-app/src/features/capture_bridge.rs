//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] to the self-contained
//! `feat-capture` vertical feature crate (`CaptureHostBridge`, `CaptureFeature`,
//! `NanoShotController`, `UiDispatcher`, L2 `AppCommand::ScreenshotYield` coordination,
//! Liquid Glass `BackdropCapture` lens handle, and completion toast routing).
//!
//! Provides symmetric `#[cfg(feature = "feat-capture")]` and `#[cfg(not(feature = "feat-capture"))]`
//! entry points so `shell-app` compiles cleanly with or without `--features feat-capture`.

fn shot_action_token(action: crate::state::ShotTriggerAction) -> &'static str {
    match action {
        crate::state::ShotTriggerAction::Capture => "capture",
        crate::state::ShotTriggerAction::PinClipboard => "pin-clipboard",
        crate::state::ShotTriggerAction::TogglePinsVisibility => "toggle-pins",
        crate::state::ShotTriggerAction::RestoreClosedPin => "restore-pin",
        crate::state::ShotTriggerAction::OpenHistory => "open-history",
        crate::state::ShotTriggerAction::ToggleHistory => "toggle-history",
        crate::state::ShotTriggerAction::ClearHistory => "clear-history",
    }
}

fn try_launch_shot_external(action_token: &str) -> bool {
    crate::features::tool_launcher::try_launch_for_active_runtime(
        nano_shell_api::OutOfProcessToolKind::Shot,
        |req| {
            req.shot_action = Some(action_token.to_owned());
        },
    )
}

#[cfg(feature = "feat-capture")]
mod enabled {
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    use feat_capture::{
        CAPTURE_FEATURE_ID, CAPTURE_SETTINGS_PAGE_RECORDING, CaptureDockInsets, CaptureFeature,
        CaptureHostBridge, CaptureSurfaceAppearance, CaptureToastPayload, HistoryBackdropHandle,
        NanoShotController, ShotHistoryState, ShotOverlayState, ShotPinState, ShotRecordHudState,
        ShotRecordState, ShotStitchState, ShotStitchToolbarState, UiDispatcher,
        handle_nanoshot_toast_click as crate_handle_nanoshot_toast_click,
    };
    use nano_config::NanoShotPreferences;
    use nano_shell_api::{
        AppCommand, FeatureRegistry, SettingsContributor, ShellFeature, WindowSurfaceKind,
    };
    use rune::{App, AppHandle};
    use shell_compositor::set_shell_overlay_fullscreen_hidden;
    use shell_ui::{GlobalSurfaceStyle, ToastBannerInput, ToastPresentationPolicy};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    use crate::app::event_loop::{PendingCapture, set_internal_shot_active};
    use crate::os_services::live_window_capture::dock::worker::BackdropCapture;
    use crate::os_services::thread_pool::submit_mta;
    use crate::popovers::ToastBannerController;
    use crate::state::{ShellRuntime, ShotTriggerAction};

    /// `shell_ui::settings_window::PAGES` index for `Label::ShotGeneral`.
    const PAGE_SHOT_GENERAL: usize = 21;
    /// `shell_ui::settings_window::PAGES` index for `Label::ShotAnnotation` (recording & annotation).
    const PAGE_SHOT_ANNOTATION: usize = 22;

    static ACTIVE_CAPTURE_FEATURE: Mutex<Option<Arc<CaptureFeature>>> = Mutex::new(None);
    static ACTIVE_CAPTURE_CONTROLLER: Mutex<Option<Arc<NanoShotController>>> = Mutex::new(None);
    static ACTIVE_TOAST_CONTROLLER: Mutex<Option<Arc<Mutex<ToastBannerController>>>> =
        Mutex::new(None);
    static HIDDEN_SHELL_HWNDS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

    struct ShellHistoryBackdropHandle(BackdropCapture);

    impl HistoryBackdropHandle for ShellHistoryBackdropHandle {
        fn sync_with_lens(
            &mut self,
            hwnd: isize,
            origin_px: (i32, i32),
            size_px: (i32, i32),
            lens_rect: Option<[i32; 4]>,
            active: bool,
            allow_screenshots: bool,
        ) {
            self.0.sync_with_lens(
                hwnd,
                origin_px,
                size_px,
                lens_rect,
                active,
                allow_screenshots,
            );
        }

        fn stop(&mut self) {
            self.0.stop();
        }
    }

    /// Adapts `Arc<ShellRuntime>` to [`CaptureHostBridge`] for in-shell NanoShot windows.
    #[derive(Clone)]
    pub struct ShellRuntimeCaptureBridge(pub Arc<ShellRuntime>);

    impl ShellRuntimeCaptureBridge {
        /// Wraps `runtime` in a bridge suitable for mounting `feat-capture`.
        #[must_use]
        pub fn new(runtime: Arc<ShellRuntime>) -> Self {
            Self(runtime)
        }

        fn hide_visible_shell_overlays(&self) -> bool {
            let mut hidden = Vec::new();
            let mut candidates: Vec<isize> = self
                .0
                .all_menubar_hwnds_with_monitors()
                .into_iter()
                .map(|(_, hwnd)| hwnd)
                .collect();
            candidates.push(self.0.dock_hwnd());
            candidates.extend(
                self.0
                    .all_home_indicator_hwnds_with_monitors()
                    .into_iter()
                    .map(|(_, hwnd)| hwnd),
            );
            candidates.extend(self.0.all_island_hwnds());
            for hwnd in candidates {
                if hwnd != 0
                    && !hidden.contains(&hwnd)
                    && unsafe { IsWindowVisible(HWND(hwnd as *mut _)).as_bool() }
                {
                    let _ = set_shell_overlay_fullscreen_hidden(hwnd, true, None, None);
                    hidden.push(hwnd);
                }
            }
            let any_hidden = !hidden.is_empty();
            if any_hidden {
                let mut slot = HIDDEN_SHELL_HWNDS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for hwnd in hidden {
                    if !slot.contains(&hwnd) {
                        slot.push(hwnd);
                    }
                }
            }
            any_hidden
        }

        fn restore_hidden_shell_overlays(&self) -> bool {
            let prev = {
                let mut slot = HIDDEN_SHELL_HWNDS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *slot)
            };
            for &hwnd in &prev {
                let _ = set_shell_overlay_fullscreen_hidden(hwnd, false, None, None);
            }
            !prev.is_empty()
        }
    }

    impl CaptureHostBridge for ShellRuntimeCaptureBridge {
        fn shot_preferences(&self) -> NanoShotPreferences {
            let mut prefs = self
                .0
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .shot
                .clone();
            prefs.normalize();
            prefs
        }

        fn update_record_save_directory(&self, dir: PathBuf) {
            self.0.update_shot_record_save_directory(dir);
        }

        fn appearance(&self) -> CaptureSurfaceAppearance {
            let (surface_style, allow_screenshots) = {
                let store = self
                    .0
                    .stores
                    .settings_store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let s = store.settings();
                let style = GlobalSurfaceStyle::from_flags(
                    s.preferences.frosted,
                    s.glass_style == shell_win32::dock_store::GlassStyle::Tinted,
                    s.preferences.effective_dock_blur(),
                );
                (style, s.dock_allow_screenshots)
            };
            CaptureSurfaceAppearance {
                dark: self.0.effective_dark_theme(),
                reduce_transparency: self.0.effective_reduce_transparency(),
                reduce_motion: self.0.effective_reduce_motion(),
                locale: self.0.locale(),
                surface_style,
                allow_screenshots,
            }
        }

        fn dock_insets(&self) -> CaptureDockInsets {
            let auto_hide = self.0.dock_auto_hide_enabled.load(Ordering::Acquire);
            let active_dock_monitor = self.0.active_dock_monitor();
            let dock_icon_size_dip = self
                .0
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .dock_icon_size_dip;
            CaptureDockInsets {
                auto_hide,
                active_dock_monitor,
                dock_icon_size_dip,
            }
        }

        fn is_headless(&self) -> bool {
            self.0.is_headless
        }

        fn is_do_not_disturb(&self) -> bool {
            self.0.is_do_not_disturb()
        }

        fn emit_command(&self, cmd: AppCommand) {
            match &cmd {
                AppCommand::ScreenshotYield { active, .. } => {
                    set_internal_shot_active(*active);
                    self.0.set_screenshot_yield_active(*active);
                    self.0.notify_autohide_poller();
                }
                AppCommand::OpenWindow(WindowSurfaceKind::Settings { page }) => {
                    let target = match page.as_deref() {
                        Some(CAPTURE_SETTINGS_PAGE_RECORDING) => PAGE_SHOT_ANNOTATION,
                        _ => PAGE_SHOT_GENERAL,
                    };
                    self.0.open_settings_page(target);
                }
                _ => {}
            }
            let _ = self.0.command_bus.sender().try_send(cmd);
        }

        fn set_shell_overlays_hidden_for_capture(&self, hidden: bool) -> bool {
            if hidden {
                self.hide_visible_shell_overlays()
            } else {
                self.restore_hidden_shell_overlays()
            }
        }

        fn begin_pending_capture(&self) -> Option<Box<dyn Send + Sync>> {
            PendingCapture::begin().map(|guard| Box::new(guard) as Box<dyn Send + Sync>)
        }

        fn register_own_hwnd(&self, hwnd: isize) {
            self.0.register_own_hwnd(hwnd);
        }

        fn unregister_own_hwnd(&self, hwnd: isize) {
            self.0.unregister_own_hwnd(hwnd);
        }

        fn own_hwnds(&self) -> Vec<isize> {
            self.0.own_hwnds_vec()
        }

        fn publish_toast(&self, payload: CaptureToastPayload) {
            if self.0.is_headless {
                return;
            }
            let now_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let input = ToastBannerInput::new(
                payload.id,
                payload.aumid,
                payload.app_name,
                payload.title,
                payload.body,
            )
            .with_tag(payload.tag)
            .with_arrival_time(now_unix)
            .with_icon_rgba(payload.icon_rgba)
            .with_lifetime_secs(payload.lifetime_secs);

            let policy = ToastPresentationPolicy {
                is_dnd_enabled: self.0.is_do_not_disturb(),
                user_originally_disabled: false,
                user_notification_state_fullscreen_or_presentation: false,
            };

            let toast_ctrl = ACTIVE_TOAST_CONTROLLER
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(ctrl) = toast_ctrl.as_ref() {
                ToastBannerController::submit_banner(ctrl, &self.0, input, policy, None);
            } else {
                let locale = self.0.locale();
                let dark = self.0.effective_dark_theme();
                let cfg = self.0.current_motion_config();
                let rm = self.0.effective_reduce_motion();
                let rt_flag = self.0.effective_reduce_transparency();
                self.0.update_toast_banner(move |state| {
                    state.set_locale(locale);
                    state.set_dark(dark);
                    state.set_motion_config(cfg);
                    state.set_reduce_motion(rm);
                    state.set_reduce_transparency(rt_flag);
                    state.set_now_unix_secs(now_unix);
                    let _ = state.push_with_policy(input, policy);
                });
            }
        }

        fn open_shot_settings(&self) {
            self.0.open_settings_page(PAGE_SHOT_GENERAL);
        }

        fn reveal_in_files(&self, dir: PathBuf, select: Option<PathBuf>) -> bool {
            if self.0.files_preferences().enabled {
                self.0.reveal_in_files(dir, select)
            } else {
                false
            }
        }

        fn pick_save_file(
            &self,
            initial_dir: Option<PathBuf>,
            default_name: &str,
            image_format: u32,
        ) -> Option<PathBuf> {
            self.0
                .pick_shot_save_file(initial_dir, default_name, image_format)
        }

        fn pick_record_directory(&self, initial_dir: Option<PathBuf>) -> Option<PathBuf> {
            self.0.pick_shot_record_directory(initial_dir)
        }

        fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            submit_mta(task);
        }

        fn attach_overlay_compositor(&self, app: App<ShotOverlayState>) -> App<ShotOverlayState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_pin_compositor(&self, app: App<ShotPinState>) -> App<ShotPinState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_history_compositor(
            &self,
            app: App<ShotHistoryState>,
            wake_handle: AppHandle<ShotHistoryState>,
        ) -> (App<ShotHistoryState>, Option<Box<dyn HistoryBackdropHandle>>) {
            let lens_surface = rune::NativeSurface::new();
            let optics = macos_optical::OpticalCompositor::new()
                .with_lens_surface(lens_surface.clone());
            let app = app.compositor(optics);
            let capture = BackdropCapture::start(lens_surface, move || wake_handle.wake())
                .map(|cap| Box::new(ShellHistoryBackdropHandle(cap)) as Box<dyn HistoryBackdropHandle>);
            (app, capture)
        }

        fn attach_stitch_compositor(&self, app: App<ShotStitchState>) -> App<ShotStitchState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_stitch_toolbar_compositor(
            &self,
            app: App<ShotStitchToolbarState>,
        ) -> App<ShotStitchToolbarState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_record_compositor(&self, app: App<ShotRecordState>) -> App<ShotRecordState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }

        fn attach_record_hud_compositor(
            &self,
            app: App<ShotRecordHudState>,
        ) -> App<ShotRecordHudState> {
            app.compositor(macos_optical::OpticalCompositor::new())
        }
    }

    /// Registers [`CaptureFeature`] onto `registry` as both [`ShellFeature`] and
    /// [`SettingsContributor`].
    pub fn register_capture_feature(registry: &FeatureRegistry, feature: &Arc<CaptureFeature>) {
        let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            CAPTURE_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SettingsContributor>,
        );
    }

    /// Builds a [`UiDispatcher`] routing NanoShot UI tasks onto Rune's STA UI event loop.
    #[must_use]
    pub fn build_ui_dispatcher(runtime: &Arc<ShellRuntime>) -> UiDispatcher {
        let rt_dispatch = Arc::downgrade(runtime);
        Arc::new(move |task| {
            let Some(rt_live) = rt_dispatch.upgrade() else {
                return;
            };
            let task_slot = Arc::new(Mutex::new(Some(task)));
            let task_ui = Arc::clone(&task_slot);
            rt_live.windows.menubar_handle.update_if(move |_, _| {
                if let Ok(mut guard) = task_ui.lock()
                    && let Some(job) = guard.take()
                {
                    job();
                }
                false
            });
        })
    }

    /// Attaches NanoDock's live [`ToastBannerController`] for completion toast routing.
    pub fn attach_toast_controller(controller: Arc<Mutex<ToastBannerController>>) {
        *ACTIVE_TOAST_CONTROLLER
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(controller);
    }

    fn dispatch_shot_action(ctrl: &Arc<NanoShotController>, action: ShotTriggerAction) {
        match action {
            ShotTriggerAction::Capture => ctrl.start_region_capture(),
            ShotTriggerAction::PinClipboard => ctrl.pin_from_clipboard(),
            ShotTriggerAction::TogglePinsVisibility => ctrl.toggle_all_pins_visibility(),
            ShotTriggerAction::RestoreClosedPin => ctrl.restore_last_closed_pin(),
            ShotTriggerAction::OpenHistory => ctrl.open_history_panel(),
            ShotTriggerAction::ToggleHistory => ctrl.toggle_history_panel(),
            ShotTriggerAction::ClearHistory => ctrl.clear_history(),
        }
    }

    /// Constructs [`NanoShotController`] and [`CaptureFeature`], registers the feature onto
    /// `runtime.feature_registry`, and mounts the strongly-typed static controller slot.
    pub fn mount_capture_feature(
        runtime: &Arc<ShellRuntime>,
        toast_controller: Option<Arc<Mutex<ToastBannerController>>>,
    ) -> (Arc<NanoShotController>, Arc<CaptureFeature>) {
        if let Some(tb) = toast_controller {
            attach_toast_controller(tb);
        }
        let bridge: Arc<dyn CaptureHostBridge> =
            Arc::new(ShellRuntimeCaptureBridge::new(Arc::clone(runtime)));
        let dispatcher = build_ui_dispatcher(runtime);
        let controller = NanoShotController::new(bridge, dispatcher);
        let feature = Arc::new(CaptureFeature::new(Arc::clone(&controller)));

        register_capture_feature(&runtime.feature_registry, &feature);

        *ACTIVE_CAPTURE_CONTROLLER
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&controller));
        *ACTIVE_CAPTURE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&feature));

        (controller, feature)
    }

    /// Feature-symmetric setup helper replacing `ui_callbacks::wire_nanoshot_controller`.
    /// Returns `None` in headless mode.
    pub fn wire_capture_controller(
        is_headless: bool,
        runtime: &Arc<ShellRuntime>,
        toast_controller: Option<Arc<Mutex<ToastBannerController>>>,
    ) -> Option<Arc<NanoShotController>> {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        if is_headless {
            return None;
        }
        Some(mount_capture_feature(runtime, toast_controller).0)
    }

    /// Returns the currently mounted [`CaptureFeature`], if initialized.
    #[must_use]
    pub fn active_capture_feature() -> Option<Arc<CaptureFeature>> {
        ACTIVE_CAPTURE_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the currently mounted [`NanoShotController`], if initialized.
    #[must_use]
    pub fn active_capture_controller() -> Option<Arc<NanoShotController>> {
        ACTIVE_CAPTURE_CONTROLLER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Handles a click on a Toast Banner ID if it originated from NanoShot.
    pub fn handle_nanoshot_toast_click(id: u32, open_history: &dyn Fn()) -> bool {
        crate_handle_nanoshot_toast_click(id, open_history)
    }

    /// Starts an interactive multi-monitor region capture session.
    pub fn start_region_capture() {
        if super::try_launch_shot_external("capture") {
            return;
        }
        if let Some(ctrl) = active_capture_controller() {
            ctrl.start_region_capture();
        }
    }

    /// Dismisses any active fullscreen capture/annotation overlay session.
    pub fn close_overlay() {
        if let Some(ctrl) = active_capture_controller() {
            ctrl.close_overlay();
        }
    }

    /// Opens (or focuses & refreshes) the floating right-docked History rail.
    pub fn open_history_panel() {
        if super::try_launch_shot_external("open-history") {
            return;
        }
        if let Some(ctrl) = active_capture_controller() {
            ctrl.open_history_panel();
        }
    }

    /// Toggles the floating right-docked History rail.
    pub fn toggle_history_panel() {
        if super::try_launch_shot_external("toggle-history") {
            return;
        }
        if let Some(ctrl) = active_capture_controller() {
            ctrl.toggle_history_panel();
        }
    }

    /// Closes the floating right-docked History rail if open.
    pub fn close_history_panel() {
        if let Some(ctrl) = active_capture_controller() {
            ctrl.close_history_panel();
        }
    }

    /// Clears persisted NanoShot history entries.
    pub fn clear_history() {
        if let Some(ctrl) = active_capture_controller() {
            ctrl.clear_history();
        }
    }

    /// Dispatches a [`ShotTriggerAction`] onto the mounted NanoShot controller, returning `true`
    /// when a live controller handled the action.
    pub fn try_trigger_shot_action(action: ShotTriggerAction) -> bool {
        if super::try_launch_shot_external(super::shot_action_token(action)) {
            return true;
        }
        if let Some(ctrl) = active_capture_controller() {
            dispatch_shot_action(&ctrl, action);
            true
        } else {
            false
        }
    }

    /// Dispatches a [`ShotTriggerAction`] onto the mounted NanoShot controller.
    pub fn trigger_shot_action(action: ShotTriggerAction) {
        let _ = try_trigger_shot_action(action);
    }

    /// Attempts to handle a Toast Banner click belonging to NanoShot.
    pub fn try_handle_toast_click(id: u32) -> bool {
        let Some(ctrl) = active_capture_controller() else {
            return false;
        };
        crate_handle_nanoshot_toast_click(id, &|| {
            ctrl.open_history_panel();
        })
    }

    /// Synchronizes live [`NanoShotPreferences`] into the mounted NanoShot controller.
    pub fn sync_preferences(prefs: NanoShotPreferences) {
        if let Some(ctrl) = active_capture_controller() {
            ctrl.sync_preferences(prefs);
        }
    }

    /// Synchronizes live theme/material/locale changes into open NanoShot surfaces.
    pub fn sync_appearance() {
        if let Some(ctrl) = active_capture_controller() {
            ctrl.sync_appearance();
        }
    }

    /// Deterministically tears down the mounted `feat-capture` feature, controller, toast hook,
    /// and any temporarily hidden shell overlay windows.
    pub fn shutdown_capture() {
        set_internal_shot_active(false);
        let hidden = HIDDEN_SHELL_HWNDS
            .lock()
            .ok()
            .map(|mut slot| std::mem::take(&mut *slot))
            .unwrap_or_default();
        for hwnd in hidden {
            let _ = set_shell_overlay_fullscreen_hidden(hwnd, false, None, None);
        }
        if let Ok(mut slot) = ACTIVE_TOAST_CONTROLLER.lock() {
            slot.take();
        }
        let feature = ACTIVE_CAPTURE_FEATURE
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        let controller = ACTIVE_CAPTURE_CONTROLLER
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(f) = feature {
            f.shutdown();
        } else if let Some(c) = controller {
            c.shutdown();
        }
    }
}

#[cfg(feature = "feat-capture")]
pub use enabled::{
    ShellRuntimeCaptureBridge, active_capture_controller, active_capture_feature,
    attach_toast_controller, build_ui_dispatcher, clear_history, close_history_panel,
    close_overlay, handle_nanoshot_toast_click, mount_capture_feature, open_history_panel,
    register_capture_feature, shutdown_capture, start_region_capture, sync_appearance,
    sync_preferences, toggle_history_panel, trigger_shot_action, try_handle_toast_click,
    try_trigger_shot_action, wire_capture_controller,
};
#[cfg(feature = "feat-capture")]
pub use feat_capture::{CAPTURE_FEATURE_ID, CaptureFeature, NanoShotController, UiDispatcher};

#[cfg(not(feature = "feat-capture"))]
mod disabled {
    use std::sync::{Arc, Mutex};

    use nano_config::NanoShotPreferences;

    use crate::popovers::ToastBannerController;
    use crate::state::{ShellRuntime, ShotTriggerAction};

    /// No-op UI-thread trampoline signature preserved when `feat-capture` is disabled.
    pub type UiDispatcher = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

    /// Zero-sized placeholder preserving `ShellHostBundle` field types when `feat-capture` is
    /// disabled at compile time.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct NanoShotController;

    impl NanoShotController {
        pub fn start_region_capture(&self) {}
        pub fn close_overlay(&self) {}
        pub fn pin_from_clipboard(&self) {}
        pub fn toggle_all_pins_visibility(&self) {}
        pub fn restore_last_closed_pin(&self) {}
        pub fn open_history_panel(&self) {}
        pub fn toggle_history_panel(&self) {}
        pub fn close_history_panel(&self) {}
        pub fn clear_history(&self) {}
        pub fn sync_preferences(&self, _prefs: NanoShotPreferences) {}
        pub fn sync_appearance(&self) {}
        pub fn shutdown(&self) {}
    }

    #[must_use]
    pub fn build_ui_dispatcher(_runtime: &Arc<ShellRuntime>) -> UiDispatcher {
        Arc::new(|_task| {})
    }

    pub fn attach_toast_controller(_controller: Arc<Mutex<ToastBannerController>>) {}

    pub fn wire_capture_controller(
        _is_headless: bool,
        runtime: &Arc<ShellRuntime>,
        _toast_controller: Option<Arc<Mutex<ToastBannerController>>>,
    ) -> Option<Arc<NanoShotController>> {
        crate::features::tool_launcher::bind_shell_runtime(runtime);
        None
    }

    #[must_use]
    pub fn active_capture_controller() -> Option<Arc<NanoShotController>> {
        None
    }

    pub fn handle_nanoshot_toast_click(_id: u32, _open_history: &dyn Fn()) -> bool {
        false
    }

    pub fn start_region_capture() {
        let _ = super::try_launch_shot_external("capture");
    }
    pub fn close_overlay() {}
    pub fn open_history_panel() {
        let _ = super::try_launch_shot_external("open-history");
    }
    pub fn toggle_history_panel() {
        let _ = super::try_launch_shot_external("toggle-history");
    }
    pub fn close_history_panel() {}
    pub fn clear_history() {
        let _ = super::try_launch_shot_external("clear-history");
    }
    pub fn try_trigger_shot_action(action: ShotTriggerAction) -> bool {
        super::try_launch_shot_external(super::shot_action_token(action))
    }
    pub fn trigger_shot_action(action: ShotTriggerAction) {
        let _ = try_trigger_shot_action(action);
    }
    pub fn try_handle_toast_click(_id: u32) -> bool {
        false
    }
    pub fn sync_preferences(_prefs: NanoShotPreferences) {}
    pub fn sync_appearance() {}
    pub fn shutdown_capture() {}
}

#[cfg(not(feature = "feat-capture"))]
pub use disabled::{
    NanoShotController, UiDispatcher, active_capture_controller, attach_toast_controller,
    build_ui_dispatcher, clear_history, close_history_panel, close_overlay,
    handle_nanoshot_toast_click, open_history_panel, shutdown_capture, start_region_capture,
    sync_appearance, sync_preferences, toggle_history_panel, trigger_shot_action,
    try_handle_toast_click, try_trigger_shot_action, wire_capture_controller,
};

//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] and [`PopoverController`] to
//! the self-contained `feat-widgets` vertical feature crate (`WidgetsHostBridge`, `WidgetsFeature`,
//! strongly-typed `WidgetsHostHandle`, and multi-monitor `SecondaryDesktopWidgetsHost`).
//!
//! Replaces the legacy `ShellRuntime.hooks.desktop_widgets_ctrl` (`Weak<dyn Any>`) slot with a
//! strongly-typed [`WeakWidgetsHostHandle`], lowering `LEGACY_DYN_ANY_CEILING` and allowing
//! `--no-default-features` to compile cleanly with 0 errors.

#[cfg(feature = "feat-widgets")]
mod enabled {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, Weak};
    use std::time::Duration;

    use feat_widgets::host::bridge::GalleryWindowEditFn;
    use feat_widgets::{
        DesktopWidgetsInitLayout, UiStageGuard, WIDGETS_FEATURE_ID, WeakWidgetsHostHandle,
        WidgetBackdropCaptureHandle, WidgetBtDeviceSample, WidgetMediaSample,
        WidgetOpticalLensProbe, WidgetPopoverSource, WidgetSurfaceSnapshotEntry, WidgetUiStage,
        WidgetsFeature, WidgetsHostBridge,
        build_desktop_widgets_callbacks as crate_build_callbacks,
        build_desktop_widgets_callbacks_for_monitor as crate_build_callbacks_for_monitor,
        build_desktop_widgets_window_spec as crate_build_window_spec,
        init_desktop_widgets_surface as crate_init_surface,
        run_widget_audit_cli as crate_run_audit_cli,
    };
    pub use feat_widgets::{
        DesktopWidgetsController, DesktopWidgetsState, SecondaryDesktopWidgetsHost,
        WidgetRuntimeSummary, WidgetsHostHandle, build_widget_inspector_content,
        handle_popover_widget_drag_event, island_widget_instance_id, popover_scene_nc_widgets_dark,
        popover_scene_nc_widgets_light, popover_scene_nc_widgets_rt,
        popover_scene_stack_editor_dark, popover_scene_stack_editor_light,
        popover_scene_stack_editor_rt, popover_scene_widget_gallery_dark,
        popover_scene_widget_gallery_drag_dark, popover_scene_widget_gallery_drag_light,
        popover_scene_widget_gallery_drag_rt, popover_scene_widget_gallery_en,
        popover_scene_widget_gallery_light, popover_scene_widget_gallery_rt,
        popover_scene_widget_settings_dark, popover_scene_widget_settings_en,
        popover_scene_widget_settings_light, popover_scene_widget_settings_rt,
        start_widget_dev_hotkey,
    };
    use nano_config::NanoIslandPreferences;
    use nano_i18n::{AppUserError, UiLocale};
    use nano_shell_api::{AppCommand, FeatureRegistry, SettingsContributor, ShellFeature};
    use rune::{AnyWindowSpec, App, AppHandle, NativeSurface, WindowHandle};
    use shell_compositor::{DesktopWidgetsSurfaceWakeHandle, PopoverAnchor};
    use shell_island_core::{AiAccountSummary, CalendarAccountSummary, MailAccountSummary};
    use shell_ui::popover::gallery_island::GalleryIslandAction;
    use shell_ui::{GlobalSurfaceStyle, PopoverContent, PopoverState};
    use shell_win32::{DisplayDescriptor, SystemStatus};

    use crate::app::dock_compositor::{OpticalBridgeHandle, TrackedOpticalCompositor};
    use crate::os_services::live_window_capture::dock::worker::BackdropCapture;
    use crate::os_services::thread_pool::submit_mta;
    use crate::popovers::{ActivePopoverSource, PopoverController, PopoverMonitorContext};
    use crate::state::ShellRuntime;
    use crate::watchdog::{UiStage, enter_ui_stage};

    static ACTIVE_WIDGETS_HANDLE: Mutex<Option<WeakWidgetsHostHandle>> = Mutex::new(None);
    static ACTIVE_WIDGETS_FEATURE: Mutex<Option<Arc<WidgetsFeature>>> = Mutex::new(None);

    struct OpticalBridgeLensProbe(OpticalBridgeHandle);

    impl WidgetOpticalLensProbe for OpticalBridgeLensProbe {
        fn has_live_lens_frame(&self) -> bool {
            self.0.has_live_lens_frame()
        }
    }

    struct BackdropCaptureAdapter(BackdropCapture);

    impl WidgetBackdropCaptureHandle for BackdropCaptureAdapter {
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

    fn map_popover_source(source: WidgetPopoverSource) -> ActivePopoverSource {
        match source {
            WidgetPopoverSource::WidgetGallery => ActivePopoverSource::WidgetGallery,
            WidgetPopoverSource::WidgetCardMenu(id) => ActivePopoverSource::WidgetCardMenu(id),
            WidgetPopoverSource::WidgetSettings(id) => ActivePopoverSource::WidgetSettings(id),
            WidgetPopoverSource::WidgetStackEditor(id) => {
                ActivePopoverSource::WidgetStackEditor(id)
            }
            WidgetPopoverSource::WidgetInspector(id) => ActivePopoverSource::WidgetInspector(id),
        }
    }

    fn resolve_ui_font(rt: &ShellRuntime) -> &'static str {
        match rt.settings_arc().preferences.font {
            1 => "Segoe UI",
            2 => "Microsoft YaHei",
            _ => "system-ui",
        }
    }

    /// Strongly-typed Layer 4 bridge connecting [`ShellRuntime`] and [`PopoverController`] onto
    /// `feat-widgets`'s [`WidgetsHostBridge`].
    pub struct ShellRuntimeWidgetsBridge {
        runtime: Arc<ShellRuntime>,
        popover: Weak<Mutex<PopoverController>>,
    }

    impl ShellRuntimeWidgetsBridge {
        #[must_use]
        pub fn new(runtime: Arc<ShellRuntime>, popover: Option<&Arc<Mutex<PopoverController>>>) -> Self {
            Self {
                runtime,
                popover: popover.map(Arc::downgrade).unwrap_or_default(),
            }
        }
    }

    impl WidgetsHostBridge for ShellRuntimeWidgetsBridge {
        fn is_headless(&self) -> bool {
            self.runtime.is_headless
        }

        fn locale(&self) -> UiLocale {
            self.runtime.locale()
        }

        fn effective_dark_theme(&self) -> bool {
            self.runtime.effective_dark_theme()
        }

        fn effective_reduce_transparency(&self) -> bool {
            self.runtime.effective_reduce_transparency()
        }

        fn effective_reduce_motion(&self) -> bool {
            self.runtime.effective_reduce_motion()
        }

        fn active_foreground_hwnd(&self) -> isize {
            self.runtime.active_foreground_target_hwnd().unwrap_or(0)
        }

        fn ui_font_family(&self) -> &'static str {
            resolve_ui_font(&self.runtime)
        }

        fn surface_style(&self) -> GlobalSurfaceStyle {
            let cfg = self.runtime.settings_arc();
            let tinted = cfg.glass_style == shell_win32::dock_store::GlassStyle::Tinted;
            GlobalSurfaceStyle::from_flags(cfg.preferences.frosted, tinted, cfg.preferences.blur)
        }

        fn allow_screenshots(&self) -> bool {
            self.runtime.settings_arc().dock_allow_screenshots
        }

        fn hardware_telemetry_enabled(&self) -> bool {
            self.runtime.settings_arc().preferences.hardware
        }

        fn auto_widgets_enabled(&self) -> bool {
            self.runtime.settings_arc().preferences.auto_widgets
        }

        fn tiled_sidebar(&self) -> bool {
            self.runtime.settings_arc().preferences.tiled_sidebar
        }

        fn nano_monitor_enabled(&self) -> bool {
            self.runtime.settings_arc().preferences.monitor != 0
        }

        fn files_enabled(&self) -> bool {
            self.runtime.files_preferences().enabled
        }

        fn hidden_notification_widgets(&self) -> Vec<String> {
            self.runtime.settings_arc().hidden_notification_widgets.clone()
        }

        fn commit_hidden_notification_widgets(
            &self,
            next: Vec<String>,
        ) -> Result<Vec<String>, String> {
            let commit = self.runtime.commit_settings(|cfg| {
                cfg.hidden_notification_widgets = next;
            })?;
            Ok(commit.previous.hidden_notification_widgets)
        }

        fn rollback_hidden_notification_widgets(&self, prev: Vec<String>) -> Result<(), String> {
            let _ = self.runtime.commit_settings(|cfg| {
                cfg.hidden_notification_widgets = prev;
            })?;
            Ok(())
        }

        fn refresh_settings_window(&self) {
            self.runtime.refresh_settings_window();
        }

        fn open_settings_page(&self, page: usize) {
            self.runtime.open_settings_page(page);
        }

        fn open_monitor_window(&self) {
            self.runtime.open_monitor_window(None);
        }

        fn open_files(&self, dir: PathBuf) -> bool {
            if self.runtime.files_preferences().enabled {
                self.runtime.open_files(Some(dir));
                true
            } else {
                false
            }
        }

        fn primary_monitor_id(&self) -> isize {
            self.runtime.primary_monitor_id()
        }

        fn active_focus_monitor(&self) -> isize {
            self.runtime.active_focus_monitor()
        }

        fn current_monitor_descriptors(&self) -> Vec<DisplayDescriptor> {
            self.runtime.current_monitor_topology().monitors().to_vec()
        }

        fn monitor_at_point(&self, sx: i32, sy: i32) -> Option<DisplayDescriptor> {
            self.runtime
                .current_monitor_topology()
                .monitor_at_point(sx, sy)
                .cloned()
        }

        fn refresh_monitor_topology(&self, displays: Vec<DisplayDescriptor>) {
            self.runtime.refresh_monitor_topology(displays);
        }

        fn mark_display_dirty(&self) {
            self.runtime.mark_display_dirty();
        }

        fn set_widget_summary(&self, summary: WidgetRuntimeSummary) {
            self.runtime.set_widget_summary(summary);
        }

        fn set_desktop_widgets_hwnd(&self, hwnd: isize) {
            self.runtime.set_desktop_widgets_hwnd(hwnd);
        }

        fn set_desktop_widgets_surface_wake(&self, wake: DesktopWidgetsSurfaceWakeHandle) {
            self.runtime.set_desktop_widgets_surface_wake(wake);
        }

        fn set_desktop_widgets_handle(&self, handle: AppHandle<DesktopWidgetsState>) {
            self.runtime.set_desktop_widgets_handle(handle);
        }

        fn register_secondary_desktop_widgets_surface(
            &self,
            monitor_id: isize,
            wake: DesktopWidgetsSurfaceWakeHandle,
            handle: AppHandle<DesktopWidgetsState>,
            hwnd: isize,
        ) {
            self.runtime
                .register_secondary_desktop_widgets_surface(monitor_id, wake, handle, hwnd);
        }

        fn unregister_secondary_desktop_widgets_surface(&self, monitor_id: isize) {
            self.runtime
                .unregister_secondary_desktop_widgets_surface(monitor_id);
        }

        fn desktop_widgets_surfaces_snapshot(&self) -> Vec<WidgetSurfaceSnapshotEntry> {
            self.runtime.desktop_widgets_surfaces_snapshot()
        }

        fn attach_widgets_compositor(
            &self,
            app: App<DesktopWidgetsState>,
            lens_surface: Option<NativeSurface>,
        ) -> (App<DesktopWidgetsState>, Arc<dyn WidgetOpticalLensProbe>) {
            let mut optics = macos_optical::OpticalCompositor::new();
            if let Some(surface) = lens_surface {
                optics = optics.with_lens_surface(surface);
            }
            let bridge = OpticalBridgeHandle::new();
            let tracked = TrackedOpticalCompositor::new(optics, bridge.clone());
            (
                app.compositor(tracked),
                Arc::new(OpticalBridgeLensProbe(bridge)),
            )
        }

        fn start_backdrop_capture(
            &self,
            lens_surface: NativeSurface,
            on_frame: Arc<dyn Fn() + Send + Sync>,
        ) -> Option<Box<dyn WidgetBackdropCaptureHandle>> {
            BackdropCapture::start(lens_surface, move || on_frame())
                .map(|cap| Box::new(BackdropCaptureAdapter(cap)) as Box<dyn WidgetBackdropCaptureHandle>)
        }

        fn detected_low_cost_igpu(&self) -> Option<bool> {
            crate::state::detected_low_cost_igpu()
        }

        fn enter_ui_stage(&self, stage: WidgetUiStage) -> UiStageGuard {
            let mapped = match stage {
                WidgetUiStage::BoundsSync => UiStage::BoundsSync,
                WidgetUiStage::WindowLifecycle => UiStage::WindowLifecycle,
            };
            let guard = enter_ui_stage(mapped);
            UiStageGuard::new(move || drop(guard))
        }

        fn is_notification_center_open(&self) -> bool {
            self.popover
                .upgrade()
                .and_then(|p| p.try_lock().ok().map(|ctrl| {
                    matches!(
                        ctrl.active_source,
                        Some(ActivePopoverSource::MenuBar(
                            shell_ui::MenuBarTriggerKind::Clock
                        ))
                    )
                }))
                .unwrap_or(false)
        }

        fn refresh_notification_center(&self) {
            if let Some(pop_arc) = self.popover.upgrade()
                && let Ok(mut ctrl) = pop_arc.lock()
            {
                ctrl.refresh_open_notification_center_in_place(&self.runtime, &pop_arc);
            }
        }

        fn recent_notification_summaries(&self, max: usize) -> Vec<(String, String)> {
            self.runtime
                .telemetry
                .last_notifications
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .items
                .iter()
                .take(max)
                .map(|n| {
                    let title = if !n.title.is_empty() {
                        n.title.clone()
                    } else {
                        n.app_name.clone()
                    };
                    (title, n.body.clone())
                })
                .collect()
        }

        fn seed_virtual_desktop_notifications(&self) {
            let mut guard = self
                .runtime
                .telemetry
                .last_notifications
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if guard.items.is_empty() {
                guard.items.push(crate::os_services::SystemNotificationItem {
                    id: 1,
                    group_key: "calendar".into(),
                    app_id: "calendar".into(),
                    parent_id: None,
                    app_name: "日历".into(),
                    attribution: String::new(),
                    title: "产品设计评审".into(),
                    body: "14:00 · 会议室 A".into(),
                    launch_arg: String::new(),
                    activation_type: String::new(),
                    logo_override_path: None,
                    icon_key: "app:calendar".into(),
                    icon_rgba: None,
                    creation_filetime: 0,
                    timestamp_unix_secs: 0,
                });
            }
        }

        fn active_popover_monitor_id(&self) -> Option<isize> {
            self.popover
                .upgrade()
                .and_then(|p| p.lock().ok().and_then(|c| c.active_monitor_id()))
        }

        fn show_popover_on_monitor(
            &self,
            source: WidgetPopoverSource,
            anchor: PopoverAnchor,
            monitor_id: Option<isize>,
            content: PopoverContent,
            keyboard_focusable: bool,
        ) {
            let Some(pop_arc) = self.popover.upgrade() else {
                return;
            };
            let mapped = map_popover_source(source);
            let ctx = monitor_id
                .and_then(|id| {
                    self.runtime
                        .current_monitor_topology()
                        .monitors()
                        .iter()
                        .find(|d| d.hmonitor == id)
                        .map(|d| {
                            let dock_layout = crate::multi_monitor::compute_monitor_shell_layout(
                                d.metrics,
                                9,
                                self.runtime.current_dock_layout_config(&[]),
                            );
                            PopoverMonitorContext::for_menubar(d.hmonitor, d.metrics, dock_layout, 0)
                        })
                })
                .unwrap_or_else(|| PopoverMonitorContext::primary(&self.runtime));
            if let Ok(mut ctrl) = pop_arc.lock() {
                ctrl.open_or_toggle_on_monitor(
                    mapped,
                    anchor,
                    Some(ctx),
                    content,
                    &self.runtime,
                    &pop_arc,
                );
                if keyboard_focusable {
                    ctrl.set_keyboard_focusable(true);
                }
            }
        }

        fn close_popover(&self) {
            if let Some(pop_arc) = self.popover.upgrade()
                && let Ok(mut ctrl) = pop_arc.lock()
            {
                ctrl.close(&self.runtime);
            }
        }

        fn set_popover_keyboard_focusable(&self, focusable: bool) {
            if let Some(pop_arc) = self.popover.upgrade()
                && let Ok(ctrl) = pop_arc.lock()
            {
                ctrl.set_keyboard_focusable(focusable);
            }
        }

        fn set_popover_dismiss_guard_override(&self, override_on: bool) {
            if let Some(pop_arc) = self.popover.upgrade()
                && let Ok(mut ctrl) = pop_arc.lock()
            {
                ctrl.set_dismiss_guard_override(override_on, &self.runtime);
            }
        }

        fn resume_popover_dismiss_guard_after_sheet(&self) {
            if let Some(pop_arc) = self.popover.upgrade()
                && let Ok(mut ctrl) = pop_arc.lock()
            {
                ctrl.set_dismiss_guard_override(false, &self.runtime);
            }
        }

        fn is_screen_point_inside_popover_card(&self, sx: i32, sy: i32) -> bool {
            self.popover
                .upgrade()
                .and_then(|p| p.lock().ok().map(|c| c.is_screen_point_inside_card(sx, sy)))
                .unwrap_or(false)
        }

        fn update_popover_state(&self, edit: Box<dyn FnOnce(&mut PopoverState) -> bool + Send>) {
            let edit = Mutex::new(Some(edit));
            self.runtime.windows.popover_handle.update_if(move |s, _| {
                if let Ok(mut g) = edit.lock()
                    && let Some(f) = g.take()
                {
                    return f(s);
                }
                false
            });
        }

        fn has_dedicated_gallery_window(&self) -> bool {
            std::sync::OnceLock::get(&self.runtime.windows.widget_gallery).is_some()
        }

        fn is_gallery_window_visible(&self) -> bool {
            std::sync::OnceLock::get(&self.runtime.windows.widget_gallery)
                .is_some_and(AppHandle::is_visible)
        }

        fn update_gallery_window(&self, edit: GalleryWindowEditFn) {
            if let Some(handle) = std::sync::OnceLock::get(&self.runtime.windows.widget_gallery) {
                let edit = Mutex::new(Some(edit));
                handle.update(move |s, tx| {
                    if let Ok(mut g) = edit.lock()
                        && let Some(f) = g.take()
                    {
                        f(s, tx);
                    }
                });
            }
        }

        fn present_gallery_window(&self) {
            if let Some(handle) = std::sync::OnceLock::get(&self.runtime.windows.widget_gallery) {
                crate::state::window_focus::present_own_app_window(
                    handle,
                    shell_win32::OWN_APP_ID_WIDGETS,
                );
                if let Some(hwnd) =
                    shell_win32::own_app_hwnds_for_id(shell_win32::OWN_APP_ID_WIDGETS)
                        .into_iter()
                        .next()
                {
                    self.runtime.notify_stage_manager_own_app_shown(hwnd);
                }
            }
        }

        fn sample_network_kbps(&self) -> (u32, u32) {
            crate::os_services::throughput::sample_physical_network_kbps()
        }

        fn connected_bluetooth_devices(&self) -> Vec<WidgetBtDeviceSample> {
            self.runtime
                .telemetry
                .last_bluetooth_devices
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .paired
                .iter()
                .filter(|d| d.connected)
                .map(|d| WidgetBtDeviceSample {
                    name: d.name.clone(),
                    battery_percent: d.battery_percent,
                })
                .collect()
        }

        fn cached_system_status(&self) -> SystemStatus {
            self.runtime
                .telemetry
                .last_system_status
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }

        fn cached_media_sample(&self) -> WidgetMediaSample {
            let snap = self
                .runtime
                .telemetry
                .last_media_playback
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let legacy = self
                .runtime
                .telemetry
                .last_media_status
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            WidgetMediaSample {
                active: snap.active,
                is_playing: snap.is_playing,
                title: snap.title,
                artist: snap.artist,
                album: snap.album,
                fallback_title: legacy.title,
                fallback_artist: legacy.artist,
                fallback_playing: legacy.is_playing,
            }
        }

        fn apply_user_volume_input(&self, scalar: f32, show_hud: bool) {
            self.runtime.apply_user_volume_input(scalar, show_hud);
        }

        fn apply_user_mute_toggle(&self) {
            self.runtime.apply_user_mute_toggle();
        }

        fn media_toggle_play_pause(&self) {
            self.runtime.media_toggle_play_pause();
        }

        fn media_skip_next(&self) {
            self.runtime.media_skip_next();
        }

        fn media_skip_previous(&self) {
            self.runtime.media_skip_previous();
        }

        fn island_preferences(&self) -> NanoIslandPreferences {
            self.runtime.island_preferences()
        }

        fn apply_gallery_island_update(&self, next: NanoIslandPreferences) {
            let _ = self.runtime.commit_settings(|cfg| {
                feat_widgets::merge_gallery_island_prefs(&mut cfg.preferences.island, &next);
            });
            self.runtime.sync_island_preferences();
            self.runtime.sync_island_plugin_mounts();
            self.runtime.refresh_settings_window();
        }

        fn sync_island_widget_trees(&self) {
            self.runtime.sync_island_widget_trees();
        }

        fn recall_all_detached_islands(&self) {
            self.runtime.recall_all_detached_islands();
        }

        fn island_mail_account_summaries(&self) -> Vec<MailAccountSummary> {
            self.runtime.island_mail_account_summaries()
        }

        fn island_calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
            self.runtime.island_calendar_account_summaries()
        }

        fn island_ai_account_summaries(&self) -> Vec<AiAccountSummary> {
            self.runtime.island_ai_account_summaries()
        }

        fn dispatch_island_account_action(&self, action: GalleryIslandAction) -> Option<String> {
            let rt = Arc::clone(&self.runtime);
            let run = move || {
                let locale = rt.locale();
                let feedback = match action {
                    GalleryIslandAction::UpsertMailAccount { config, password } => {
                        match rt.island_upsert_mail_account(config, password) {
                            Ok(()) => Some(AppUserError::IslandMailAccountSaved.localize(locale)),
                            Err(e) => Some(e),
                        }
                    }
                    GalleryIslandAction::DeleteMailAccount(id) => {
                        rt.island_delete_mail_account(&id);
                        Some(AppUserError::IslandMailAccountRemoved.localize(locale))
                    }
                    GalleryIslandAction::SyncMailNow => {
                        rt.island_sync_mail_now();
                        Some(AppUserError::IslandMailSyncTriggered.localize(locale))
                    }
                    GalleryIslandAction::UpsertCalendarAccount {
                        account_id,
                        label,
                        provider,
                        endpoint_url,
                        username,
                        password,
                    } => match rt.island_upsert_calendar_account(
                        account_id,
                        label,
                        provider,
                        endpoint_url,
                        username,
                        password,
                    ) {
                        Ok(()) => Some(AppUserError::IslandCalendarAccountSaved.localize(locale)),
                        Err(e) => Some(e),
                    },
                    GalleryIslandAction::DeleteCalendarAccount(id) => {
                        rt.island_delete_calendar_account(&id);
                        Some(AppUserError::IslandCalendarAccountRemoved.localize(locale))
                    }
                    GalleryIslandAction::SyncCalendarNow => {
                        rt.island_sync_calendar_now();
                        Some(AppUserError::IslandCalendarSyncTriggered.localize(locale))
                    }
                    GalleryIslandAction::UpsertAiAccount {
                        account_id,
                        label,
                        provider,
                        endpoint_url,
                        api_key,
                        pin_on_resident_bar,
                    } => match rt.island_upsert_ai_account(
                        account_id,
                        label,
                        provider,
                        endpoint_url,
                        api_key,
                        pin_on_resident_bar,
                    ) {
                        Ok(()) => Some(AppUserError::IslandAiAccountSaved.localize(locale)),
                        Err(e) => Some(e),
                    },
                    GalleryIslandAction::DeleteAiAccount(id) => {
                        rt.island_delete_ai_account(&id);
                        Some(AppUserError::IslandAiAccountRemoved.localize(locale))
                    }
                    GalleryIslandAction::SyncAiNow => {
                        rt.island_sync_ai_now();
                        Some(AppUserError::IslandAiSyncTriggered.localize(locale))
                    }
                    _ => None,
                };
                let mail_accounts = rt.island_mail_account_summaries();
                let calendar_accounts = rt.island_calendar_account_summaries();
                let ai_accounts = rt.island_ai_account_summaries();
                if let Some(handle) = std::sync::OnceLock::get(&rt.windows.widget_gallery) {
                    handle.update(move |s, tx| {
                        s.island_studio.mail_accounts = mail_accounts;
                        s.island_studio.calendar_accounts = calendar_accounts;
                        s.island_studio.ai_accounts = ai_accounts;
                        s.island_studio.account_feedback = feedback;
                        tx.wake_after(Duration::ZERO);
                    });
                }
            };
            if self.runtime.is_headless {
                run();
            } else {
                let _ = std::thread::Builder::new()
                    .name("gallery-island-acct".into())
                    .spawn(run);
            }
            None
        }

        fn emit_command(&self, cmd: AppCommand) {
            let _ = self.runtime.command_bus.sender().try_send(cmd);
        }

        fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            let task = Mutex::new(Some(task));
            self.runtime.windows.menubar_handle.update_if(move |_, _| {
                if let Ok(mut guard) = task.lock()
                    && let Some(run) = guard.take()
                {
                    run();
                }
                false
            });
        }

        fn submit_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
            submit_mta(task);
        }
    }

    fn register_widgets_feature(registry: &FeatureRegistry, feature: &Arc<WidgetsFeature>) {
        let _ = registry.register_feature(Arc::clone(feature) as Arc<dyn ShellFeature>);
        let _ = registry.register_settings_contributor(
            WIDGETS_FEATURE_ID,
            Arc::clone(feature) as Arc<dyn SettingsContributor>,
        );
    }

    /// Registers a strongly-typed [`WidgetsHostHandle`] (replacing the legacy `dyn Any` slot).
    pub fn register_widgets_handle(handle: &WidgetsHostHandle) {
        if let Ok(mut slot) = ACTIVE_WIDGETS_HANDLE.lock() {
            *slot = Some(handle.downgrade());
        }
    }

    /// Resolves the live strongly-typed [`WidgetsHostHandle`], if mounted.
    #[must_use]
    pub fn active_widgets_handle() -> Option<WidgetsHostHandle> {
        ACTIVE_WIDGETS_HANDLE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(WeakWidgetsHostHandle::upgrade)
    }

    /// Resolves the underlying `Arc<Mutex<DesktopWidgetsController>>` via the strongly-typed
    /// [`WidgetsHostHandle`] (zero `dyn Any` downcasting).
    #[must_use]
    pub fn resolve_widgets_controller() -> Option<Arc<Mutex<DesktopWidgetsController>>> {
        active_widgets_handle().map(|h| Arc::clone(h.controller()))
    }

    /// Initializes the primary desktop widgets surface, mounts [`WidgetsFeature`] onto
    /// `runtime.feature_registry`, and registers the strongly-typed [`WidgetsHostHandle`].
    pub fn init_desktop_widgets_surface(
        is_headless: bool,
        is_virtual_desktop: bool,
        dev_mode: bool,
        layout: crate::layout::ShellWindowLayout,
        runtime: &Arc<ShellRuntime>,
        popover: &Arc<Mutex<PopoverController>>,
    ) -> (
        App<DesktopWidgetsState>,
        AppHandle<DesktopWidgetsState>,
        WidgetsHostHandle,
    ) {
        let bridge: Arc<dyn WidgetsHostBridge> =
            Arc::new(ShellRuntimeWidgetsBridge::new(Arc::clone(runtime), Some(popover)));
        let init_layout = DesktopWidgetsInitLayout {
            monitor_origin_px: layout.monitor_origin,
            monitor_size_px: layout.monitor_size_px,
            dpi_scale: layout.scale as f32,
        };
        let (app, handle, host_handle) = crate_init_surface(
            is_headless,
            is_virtual_desktop,
            dev_mode,
            init_layout,
            bridge,
        );
        register_widgets_handle(&host_handle);
        let style_weak = host_handle.downgrade();
        crate::app::core_hooks::set_surface_style_sync(Arc::new(move |style| {
            if let Some(h) = style_weak.upgrade() {
                h.set_surface_style(style);
            }
        }));
        let pop_weak = host_handle.downgrade();
        crate::app::core_hooks::set_populate_empty_desktop(Arc::new(move || {
            if let Some(h) = pop_weak.upgrade() {
                h.populate_empty_desktop();
            }
        }));
        let feature = Arc::new(WidgetsFeature::new(host_handle.clone()));
        register_widgets_feature(&runtime.feature_registry, &feature);
        if let Ok(mut slot) = ACTIVE_WIDGETS_FEATURE.lock() {
            *slot = Some(feature);
        }
        (app, handle, host_handle)
    }

    /// Reconciles live mounted/detached NanoIsland `.rn` plugin instances inside the widget
    /// worker against the latest persisted `Preferences.island`.
    pub fn sync_island_plugin_mounts_now() {
        if let Some(host) = active_widgets_handle() {
            let prefs = host.bridge().island_preferences();
            let detached: Vec<String> = prefs
                .detached_plugins
                .iter()
                .map(|slot| slot.widget_id.clone())
                .collect();
            host.lock()
                .sync_island_plugin_mounts(prefs.enabled, &prefs.mounted_plugins, &detached);
        }
    }

    /// Builds the `"desktop_widgets"` Rune [`AnyWindowSpec`].
    pub fn build_desktop_widgets_window_spec(
        is_headless: bool,
        use_layout_px: bool,
        app: App<DesktopWidgetsState>,
        host: &WidgetsHostHandle,
        extract_hwnd: fn(&WindowHandle) -> Option<isize>,
    ) -> AnyWindowSpec {
        crate_build_window_spec(
            is_headless,
            use_layout_px,
            app,
            host.bridge(),
            host.controller(),
            extract_hwnd,
        )
    }

    /// Builds desktop widget UI callbacks for the primary display.
    pub fn build_desktop_widgets_callbacks(
        host: &WidgetsHostHandle,
    ) -> feat_widgets::DesktopWidgetsCallbacks {
        crate_build_callbacks(Arc::clone(host.bridge()), Arc::clone(host.controller()))
    }

    /// Builds desktop widget UI callbacks bound to a specific secondary monitor.
    pub fn build_desktop_widgets_callbacks_for_monitor(
        host: &WidgetsHostHandle,
        monitor_id: Option<isize>,
    ) -> feat_widgets::DesktopWidgetsCallbacks {
        crate_build_callbacks_for_monitor(
            monitor_id,
            Arc::clone(host.bridge()),
            Arc::clone(host.controller()),
        )
    }

    /// Runs the `--widget-audit` headless CLI entrypoint.
    pub fn run_widget_audit_cli(args: &[String]) -> i32 {
        crate_run_audit_cli(args)
    }

    /// Tears down the mounted [`WidgetsFeature`] and clears static handles cleanly.
    pub fn shutdown_widgets() {
        if let Some(feature) = ACTIVE_WIDGETS_FEATURE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            feature.shutdown();
        }
        if let Ok(mut slot) = ACTIVE_WIDGETS_HANDLE.lock() {
            slot.take();
        }
    }
}

#[cfg(feature = "feat-widgets")]
pub use enabled::{
    DesktopWidgetsController, DesktopWidgetsState, SecondaryDesktopWidgetsHost,
    ShellRuntimeWidgetsBridge, WidgetRuntimeSummary, WidgetsHostHandle, active_widgets_handle,
    build_desktop_widgets_callbacks, build_desktop_widgets_callbacks_for_monitor,
    build_desktop_widgets_window_spec, build_widget_inspector_content,
    handle_popover_widget_drag_event, init_desktop_widgets_surface, island_widget_instance_id,
    popover_scene_nc_widgets_dark, popover_scene_nc_widgets_light, popover_scene_nc_widgets_rt,
    popover_scene_stack_editor_dark, popover_scene_stack_editor_light,
    popover_scene_stack_editor_rt, popover_scene_widget_gallery_dark,
    popover_scene_widget_gallery_drag_dark, popover_scene_widget_gallery_drag_light,
    popover_scene_widget_gallery_drag_rt, popover_scene_widget_gallery_en,
    popover_scene_widget_gallery_light, popover_scene_widget_gallery_rt,
    popover_scene_widget_settings_dark, popover_scene_widget_settings_en,
    popover_scene_widget_settings_light, popover_scene_widget_settings_rt, register_widgets_handle,
    resolve_widgets_controller, run_widget_audit_cli, shutdown_widgets, start_widget_dev_hotkey,
    sync_island_plugin_mounts_now,
};

#[cfg(not(feature = "feat-widgets"))]
mod disabled {
    use shell_ui::widget_renderer::DesktopWidgetItemView;
    use shell_widget_ir::{WidgetAppearancePolicy, WidgetCardStyle};

    /// Lightweight mirror of `feat_widgets::WidgetRuntimeSummary` when `feat-widgets` is disabled.
    #[derive(Clone, Debug, Default)]
    pub struct WidgetRuntimeSummary {
        pub appearance_policy: WidgetAppearancePolicy,
        pub nc_card_style: WidgetCardStyle,
        pub show_desktop_widgets: bool,
        pub has_visible_desktop_widgets: bool,
        pub dev_mode: bool,
        pub aod_mode: bool,
        pub accessory_items: Vec<DesktopWidgetItemView>,
    }

    /// Zero-sized placeholder when `feat-widgets` is compiled out.
    #[derive(Default)]
    pub struct SecondaryDesktopWidgetsHost;

    impl SecondaryDesktopWidgetsHost {
        pub fn shutdown(&mut self) {}
    }

    pub fn run_widget_audit_cli(_args: &[String]) -> i32 {
        eprintln!("[shell-app] Desktop Widgets feature (`feat-widgets`) is disabled in this build.");
        1
    }

    pub fn island_widget_instance_id(widget_id: &str, size: shell_widget_ir::WidgetSize) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in widget_id.trim().to_ascii_lowercase().as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let size_tag = match size {
            shell_widget_ir::WidgetSize::IslandCompact => 1u64,
            shell_widget_ir::WidgetSize::IslandExpanded => 2u64,
            shell_widget_ir::WidgetSize::IslandVertical => 3u64,
            shell_widget_ir::WidgetSize::IslandDetached => 4u64,
            _ => 0u64,
        };
        0x4000_0000 | ((hash & 0x0fff_fff0) | size_tag)
    }

    pub fn shutdown_widgets() {}
    pub fn sync_island_plugin_mounts_now() {}
}

#[cfg(not(feature = "feat-widgets"))]
pub use disabled::{
    SecondaryDesktopWidgetsHost, WidgetRuntimeSummary, island_widget_instance_id,
    run_widget_audit_cli, shutdown_widgets, sync_island_plugin_mounts_now,
};

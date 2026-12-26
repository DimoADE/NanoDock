//! Concrete Layer 4 implementations of [`feat_island::IslandHostBridge`] and
//! [`feat_island::IslandAudioBackend`] connecting `ShellRuntime` and CoreAudio/WASAPI into
//! `feat-island`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, Weak};

use feat_island::{
    CachedWeatherLookup, DetachedIslandState, IslandAudioBackend, IslandAudioSessionSnapshot,
    IslandAudioVisualizerHandle, IslandAudioWatcherHandle, IslandBackdropCaptureHandle,
    IslandHostBridge, IslandNetworkStatus, IslandOpticalLensProbe, IslandOverlayLayout,
    IslandPluginTreeSet, IslandPowerSample, NanoIslandState, island_widget_instance_id,
    matches_im_app_entry,
};
use nano_config::{DockEdge, NanoIslandPreferences};
use nano_i18n::UiLocale;
use rune::{App, NativeSurface};
use shell_compositor::RectPx;
use shell_island_core::ImAppKind;
use shell_ui::RgbaImage;
use shell_widget_ir::{CallbackToken, WidgetSize, WidgetTree};
use shell_win32::MonitorTopology;

use crate::os_services::audio_mixer::{
    AudioSessionSnapshot, AudioSessionWatcher, ProcessAudioVisualizer, process_for_aumid,
};
use crate::os_services::live_window_capture::dock::worker::BackdropCapture;
use crate::os_services::thread_pool::submit_mta;
use crate::os_services::wpn::query_user_notification_state;
use crate::state::{OpticalBridgeHandle, ShellRuntime, ShotTriggerAction, TrackedOpticalCompositor};

struct CoreAudioWatcherAdapter(AudioSessionWatcher);

impl IslandAudioWatcherHandle for CoreAudioWatcherAdapter {
    fn set_volume(&self, group_id: u64, scalar: f32) {
        self.0.set_volume(group_id, scalar);
    }

    fn set_muted(&self, group_id: u64, muted: bool) {
        self.0.set_muted(group_id, muted);
    }

    fn rebind_default_endpoint(&self) {
        self.0.rebind_default_endpoint();
    }
}

struct CoreAudioVisualizerAdapter(ProcessAudioVisualizer);

impl IslandAudioVisualizerHandle for CoreAudioVisualizerAdapter {
    fn follow(&mut self, pid: Option<u32>) {
        self.0.follow(pid);
    }

    fn is_capturing(&self) -> bool {
        self.0.is_capturing()
    }

    fn live_levels(&self) -> Option<[f32; 4]> {
        self.0.live_levels()
    }
}

struct CoreAudioIslandBackend;

struct IslandOpticalLensProbeAdapter(OpticalBridgeHandle);

impl IslandOpticalLensProbe for IslandOpticalLensProbeAdapter {
    fn has_live_lens_frame(&self) -> bool {
        self.0.has_live_lens_frame()
    }

    fn is_low_cost_igpu(&self) -> bool {
        self.0.is_low_cost_igpu()
    }
}

struct IslandBackdropCaptureAdapter(BackdropCapture);

impl IslandBackdropCaptureHandle for IslandBackdropCaptureAdapter {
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

#[must_use]
pub(super) fn core_audio_backend() -> Arc<dyn IslandAudioBackend> {
    Arc::new(CoreAudioIslandBackend)
}

impl IslandAudioBackend for CoreAudioIslandBackend {
    fn start_session_watcher(
        &self,
        on_sessions: Arc<dyn Fn(Vec<IslandAudioSessionSnapshot>) + Send + Sync>,
    ) -> Option<Box<dyn IslandAudioWatcherHandle>> {
        let watcher = AudioSessionWatcher::start(move |raw: Vec<AudioSessionSnapshot>| {
            let mapped = raw
                .into_iter()
                .map(|s| IslandAudioSessionSnapshot {
                    group_id: s.group_id,
                    exe_path: s.exe_path,
                    display_name: s.display_name,
                    volume_01: s.volume_01,
                    muted: s.muted,
                    active: s.active,
                    pids: s.pids,
                })
                .collect();
            on_sessions(mapped);
        })?;
        Some(Box::new(CoreAudioWatcherAdapter(watcher)))
    }

    fn create_visualizer(&self) -> Box<dyn IslandAudioVisualizerHandle> {
        Box::new(CoreAudioVisualizerAdapter(ProcessAudioVisualizer::default()))
    }

    fn process_for_aumid(&self, aumid: &str) -> Option<u32> {
        process_for_aumid(aumid)
    }
}

/// Adapts `Weak<ShellRuntime>` onto [`IslandHostBridge`] with zero `dyn Any` downcasting.
pub struct ShellRuntimeIslandBridge {
    runtime: Weak<ShellRuntime>,
    audio: Arc<dyn IslandAudioBackend>,
}

impl ShellRuntimeIslandBridge {
    #[must_use]
    pub fn new(runtime: &Arc<ShellRuntime>) -> Self {
        Self {
            runtime: Arc::downgrade(runtime),
            audio: core_audio_backend(),
        }
    }

    fn upgrade(&self) -> Option<Arc<ShellRuntime>> {
        self.runtime.upgrade()
    }
}

impl IslandHostBridge for ShellRuntimeIslandBridge {
    fn island_preferences(&self) -> NanoIslandPreferences {
        self.upgrade()
            .map(|rt| rt.island_preferences())
            .unwrap_or_default()
    }

    fn commit_island_preferences(
        &self,
        edit: Box<dyn FnOnce(&mut NanoIslandPreferences) + Send>,
    ) -> Result<NanoIslandPreferences, String> {
        let Some(rt) = self.upgrade() else {
            return Err("ShellRuntime unavailable".to_owned());
        };
        rt.commit_settings(move |cfg| {
            edit(&mut cfg.preferences.island);
            cfg.preferences.island.normalize();
        })
        .map(|c| c.saved.preferences.island)
        .map_err(|e| e.to_string())
    }

    fn locale(&self) -> UiLocale {
        self.upgrade().map(|rt| rt.locale()).unwrap_or_default()
    }

    fn effective_dark_theme(&self) -> bool {
        self.upgrade()
            .map(|rt| rt.effective_dark_theme())
            .unwrap_or(true)
    }

    fn effective_reduce_transparency(&self) -> bool {
        self.upgrade()
            .map(|rt| rt.effective_reduce_transparency())
            .unwrap_or(false)
    }

    fn effective_reduce_motion(&self) -> bool {
        self.upgrade()
            .map(|rt| rt.effective_reduce_motion())
            .unwrap_or(false)
    }

    fn blur_percent(&self) -> u32 {
        self.upgrade()
            .map(|rt| {
                rt.stores
                    .settings_store
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .settings()
                    .preferences
                    .effective_dock_blur()
            })
            .unwrap_or(shell_ui::DEFAULT_SURFACE_BLUR_PERCENT)
    }

    fn glass_tinted(&self) -> bool {
        self.upgrade()
            .map(|rt| {
                rt.stores
                    .settings_store
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .settings()
                    .glass_style
                    == shell_win32::dock_store::GlassStyle::Tinted
            })
            .unwrap_or(true)
    }

    fn allow_screenshots(&self) -> bool {
        self.upgrade()
            .map(|rt| {
                rt.stores
                    .settings_store
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .settings()
                    .dock_allow_screenshots
            })
            .unwrap_or(false)
    }

    fn sync_menubar_avoidance(&self, span: Option<(isize, [f32; 2])>) {
        if let Some(rt) = self.upgrade() {
            rt.sync_island_menubar_avoidance(span);
        }
    }

    fn wake_tray_resident_im(&self, app: ImAppKind) -> bool {
        let Some(rt) = self.upgrade() else {
            return false;
        };
        wake_tray_resident_im_via_runtime(&rt, app)
    }

    fn attach_island_compositor(
        &self,
        app: App<NanoIslandState>,
        lens_surface: Option<NativeSurface>,
    ) -> (App<NanoIslandState>, Arc<dyn IslandOpticalLensProbe>) {
        let mut optics = macos_optical::OpticalCompositor::new();
        if let Some(surface) = lens_surface {
            optics = optics.with_lens_surface(surface);
        }
        let bridge = OpticalBridgeHandle::new();
        let tracked = TrackedOpticalCompositor::new(optics, bridge.clone());
        (
            app.compositor(tracked),
            Arc::new(IslandOpticalLensProbeAdapter(bridge)),
        )
    }

    fn attach_detached_compositor(
        &self,
        app: App<DetachedIslandState>,
        lens_surface: Option<NativeSurface>,
    ) -> (App<DetachedIslandState>, Arc<dyn IslandOpticalLensProbe>) {
        let mut optics = macos_optical::OpticalCompositor::new();
        if let Some(surface) = lens_surface {
            optics = optics.with_lens_surface(surface);
        }
        let bridge = OpticalBridgeHandle::new();
        let tracked = TrackedOpticalCompositor::new(optics, bridge.clone());
        (
            app.compositor(tracked),
            Arc::new(IslandOpticalLensProbeAdapter(bridge)),
        )
    }

    fn start_backdrop_capture(
        &self,
        lens_surface: NativeSurface,
        on_frame: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn IslandBackdropCaptureHandle>> {
        BackdropCapture::start(lens_surface, move || on_frame()).map(|cap| {
            Box::new(IslandBackdropCaptureAdapter(cap)) as Box<dyn IslandBackdropCaptureHandle>
        })
    }

    fn lyrics_dir(&self) -> Option<PathBuf> {
        let rt = self.upgrade()?;
        let store = rt.stores.settings_store.lock().ok()?;
        Some(store.path().parent()?.join("lyrics"))
    }

    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let Some(rt) = self.upgrade() else {
            return;
        };
        rt.windows.menubar_handle.update_if(move |_, _| {
            task();
            false
        });
    }

    fn submit_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        submit_mta(task);
    }

    fn set_island_hwnd(&self, hwnd: isize) {
        if let Some(rt) = self.upgrade() {
            rt.set_island_hwnd(hwnd);
        }
    }

    fn register_own_hwnd(&self, hwnd: isize) {
        if let Some(rt) = self.upgrade() {
            rt.register_own_hwnd(hwnd);
        }
    }

    fn unregister_own_hwnd(&self, hwnd: isize) {
        if let Some(rt) = self.upgrade() {
            rt.unregister_own_hwnd(hwnd);
        }
    }

    fn query_user_notification_state(&self) -> i32 {
        query_user_notification_state()
    }

    fn current_monitor_topology(&self) -> MonitorTopology {
        self.upgrade()
            .map(|rt| rt.current_monitor_topology())
            .unwrap_or_default()
    }

    fn current_overlay_layout(&self) -> IslandOverlayLayout {
        self.upgrade()
            .map(|rt| {
                let layout = rt.current_layout();
                IslandOverlayLayout {
                    monitor_origin: layout.monitor_origin,
                    scale: layout.scale,
                    menubar_height_px: layout.menubar_size_px.1 as i32,
                }
            })
            .unwrap_or_default()
    }

    fn dock_geometry_on_monitor(&self, monitor_hmon: isize) -> Option<(DockEdge, RectPx)> {
        let rt = self.upgrade()?;
        let dock_on_this_monitor = monitor_hmon == 0
            || rt.active_dock_monitor() == 0
            || rt.active_dock_monitor() == monitor_hmon;
        if !dock_on_this_monitor {
            return None;
        }
        let dock_layout = rt.current_dock_layout();
        let (left, top, right, bottom) = dock_layout.dock_rect_px();
        let edge = match rt.dock_position() {
            shell_win32::DockEdge::Bottom => DockEdge::Bottom,
            shell_win32::DockEdge::Left => DockEdge::Left,
            shell_win32::DockEdge::Right => DockEdge::Right,
        };
        Some((
            edge,
            RectPx {
                left,
                top,
                right,
                bottom,
            },
        ))
    }

    fn tray_hidden_on_monitor(&self, monitor_hmon: isize) -> bool {
        self.upgrade()
            .is_some_and(|rt| rt.tray_hidden_on_monitor(monitor_hmon))
    }

    fn system_volume_state(&self) -> (f32, bool) {
        self.upgrade()
            .map(|rt| {
                let guard = rt
                    .telemetry
                    .last_system_status
                    .read()
                    .unwrap_or_else(PoisonError::into_inner);
                (
                    f32::from(guard.volume_percent.unwrap_or(70).min(100)) / 100.0,
                    guard.is_muted,
                )
            })
            .unwrap_or((0.7, false))
    }

    fn media_skip_previous(&self) {
        if let Some(rt) = self.upgrade() {
            rt.media_skip_previous();
        }
    }

    fn media_toggle_play_pause(&self) {
        if let Some(rt) = self.upgrade() {
            rt.media_toggle_play_pause();
        }
    }

    fn media_skip_next(&self) {
        if let Some(rt) = self.upgrade() {
            rt.media_skip_next();
        }
    }

    fn media_seek_position_ms(&self, position_ms: u64) {
        if let Some(rt) = self.upgrade() {
            rt.media_seek_position_ms(position_ms);
        }
    }

    fn set_media_volume_percent(&self, percent: u8) {
        if let Some(rt) = self.upgrade()
            && let Some(hub) = rt.os_services_hub()
        {
            hub.set_volume_percent(percent);
        }
    }

    fn set_media_muted(&self, muted: bool) {
        if let Some(rt) = self.upgrade()
            && let Some(hub) = rt.os_services_hub()
        {
            hub.set_muted(muted);
        }
    }

    fn set_media_collection_enabled(&self, enabled: bool) {
        if let Some(rt) = self.upgrade()
            && let Some(hub) = rt.os_services_hub()
        {
            hub.set_media_collection(enabled);
        }
    }

    fn sync_island_preferences_now(&self) {
        if let Some(rt) = self.upgrade() {
            rt.sync_island_preferences();
        }
    }

    fn open_island_settings(&self) {
        if let Some(rt) = self.upgrade() {
            rt.open_settings_page(shell_ui::settings_window::PAGE_ISLAND_GENERAL);
        }
    }

    fn open_island_module_config(&self, page_id: &str) {
        #[cfg(feature = "feat-widgets")]
        if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
            host.open_gallery_island_page(page_id);
            return;
        }
        let _ = page_id;
        self.open_island_settings();
    }

    fn open_gallery_workshop(&self) {
        #[cfg(feature = "feat-widgets")]
        if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
            host.open_gallery_workshop();
        }
    }

    fn open_monitor_window(&self) {
        crate::features::sysmon_bridge::open_monitor_window_by_index(None, false);
    }

    fn open_files(&self, dir: Option<PathBuf>) {
        if let Some(rt) = self.upgrade() {
            rt.open_files(dir);
        }
    }

    fn reveal_in_files(&self, dir: PathBuf, select: Option<PathBuf>) -> bool {
        self.upgrade()
            .is_some_and(|rt| rt.reveal_in_files(dir, select))
    }

    fn trigger_shot_pin_clipboard(&self) -> bool {
        if self.upgrade().is_none() {
            return false;
        }
        crate::features::capture_bridge::try_trigger_shot_action(ShotTriggerAction::PinClipboard)
    }

    fn refresh_settings_window(&self) {
        if let Some(rt) = self.upgrade() {
            rt.refresh_settings_window();
        }
    }

    fn refresh_finder_services(&self) {
        if let Some(rt) = self.upgrade() {
            rt.refresh_finder_services();
        }
    }

    fn sync_island_plugin_mounts(&self) {
        if let Some(rt) = self.upgrade() {
            rt.sync_island_plugin_mounts();
        }
    }

    fn reload_shortcuts(&self) {
        if self.upgrade().is_some() {
            crate::shortcuts::reload_shortcuts_now();
        }
    }

    fn refresh_bluetooth_devices_async(&self) {
        if let Some(rt) = self.upgrade()
            && let Some(hub) = rt.os_services_hub()
        {
            hub.refresh_bluetooth_devices_async();
        }
    }

    fn last_network_status(&self) -> Option<IslandNetworkStatus> {
        let rt = self.upgrade()?;
        let guard = rt
            .telemetry
            .last_network_status
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        Some(IslandNetworkStatus {
            connected: guard.connected,
            wifi_connected: guard.wifi_connected,
            is_ethernet: guard.is_ethernet,
            ssid: guard.ssid.clone(),
        })
    }

    fn last_battery_power(&self) -> Option<IslandPowerSample> {
        let rt = self.upgrade()?;
        let sample = rt.last_battery_sample()?;
        Some(IslandPowerSample {
            cpu_w: sample.cpu_w,
            gpu_w: sample.gpu_w,
        })
    }

    fn resolve_im_app_icon_rgba(&self, app: ImAppKind, target_hwnd: isize) -> Option<RgbaImage> {
        if target_hwnd != 0
            && let Ok(icon) = shell_win32::extract_icon_from_hwnd(target_hwnd)
            && let Some(img) = RgbaImage::new(icon.width, icon.height, icon.to_straight_rgba())
        {
            return Some(img);
        }
        let rt = self.upgrade()?;
        if let Ok(entries) = rt.dock_entries.try_read() {
            for entry in entries.iter() {
                let exe_str = entry
                    .exe_path
                    .as_deref()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default();
                let launch_str = entry
                    .launch_path
                    .as_deref()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default();
                if matches_im_app_entry(
                    app,
                    &[&entry.app_id, &entry.title, &exe_str, &launch_str],
                ) && let Some(img) = rt.icon_store.dock_fallback_rgba(&entry.app_id)
                {
                    return Some(img);
                }
            }
        }
        if let Some(ref idx) = rt.spotlight_indexer {
            let catalog = idx.list_launcher_apps_snapshot();
            for entry in &catalog {
                let aumid = entry.aumid.as_deref().unwrap_or("");
                let launch_str = entry
                    .launch_path
                    .as_deref()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default();
                if matches_im_app_entry(app, &[&entry.id, &entry.title, aumid, &launch_str])
                    && let Some((w, h, px)) = rt.icon_store.get_cached_launcher_icon(&entry.id)
                    && let Some(img) = RgbaImage::new(w, h, px)
                {
                    return Some(img);
                }
            }
        }
        None
    }

    fn resolve_mounted_plugin_trees(
        &self,
        mounted_ids: &[String],
        locale: UiLocale,
    ) -> Option<HashMap<String, IslandPluginTreeSet>> {
        #[cfg(feature = "feat-widgets")]
        {
            let widgets_ctrl = crate::features::widgets_bridge::resolve_widgets_controller();
            let ctrl_guard = match widgets_ctrl.as_ref() {
                Some(ctrl_arc) => match ctrl_arc.try_lock() {
                    Ok(guard) => Some(guard),
                    Err(_) => return None,
                },
                None => None,
            };
            let mut out = HashMap::with_capacity(mounted_ids.len());
            for raw_id in mounted_ids {
                let widget_id = raw_id.trim();
                if widget_id.is_empty() {
                    continue;
                }
                let set = if let Some(ref ctrl) = ctrl_guard {
                    IslandPluginTreeSet {
                        compact: ctrl.resolve_island_plugin_tree(
                            widget_id,
                            WidgetSize::IslandCompact,
                            locale,
                        ),
                        expanded: ctrl.resolve_island_plugin_tree(
                            widget_id,
                            WidgetSize::IslandExpanded,
                            locale,
                        ),
                        vertical: ctrl.resolve_island_plugin_tree(
                            widget_id,
                            WidgetSize::IslandVertical,
                            locale,
                        ),
                        detached: ctrl.resolve_island_plugin_tree(
                            widget_id,
                            WidgetSize::IslandDetached,
                            locale,
                        ),
                    }
                } else {
                    IslandPluginTreeSet::default()
                };
                out.insert(widget_id.to_ascii_lowercase(), set);
            }
            Some(out)
        }
        #[cfg(not(feature = "feat-widgets"))]
        {
            let _ = (mounted_ids, locale);
            Some(HashMap::new())
        }
    }

    fn resolve_detached_plugin_tree(
        &self,
        widget_id: &str,
        locale: UiLocale,
    ) -> Option<(Option<WidgetTree>, u64)> {
        #[cfg(feature = "feat-widgets")]
        {
            let Some(ctrl_arc) = crate::features::widgets_bridge::resolve_widgets_controller()
            else {
                return Some((
                    None,
                    island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
                ));
            };
            let Ok(ctrl) = ctrl_arc.try_lock() else {
                return None;
            };
            if let Some(tree) =
                ctrl.resolve_island_plugin_tree(widget_id, WidgetSize::IslandExpanded, locale)
            {
                return Some((
                    Some(tree),
                    island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
                ));
            }
            if let Some(tree) =
                ctrl.resolve_island_plugin_tree(widget_id, WidgetSize::IslandDetached, locale)
            {
                return Some((
                    Some(tree),
                    island_widget_instance_id(widget_id, WidgetSize::IslandDetached),
                ));
            }
            Some((
                None,
                island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
            ))
        }
        #[cfg(not(feature = "feat-widgets"))]
        {
            let _ = locale;
            Some((
                None,
                island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
            ))
        }
    }

    fn resolve_cached_weather_tree(&self) -> CachedWeatherLookup {
        #[cfg(feature = "feat-widgets")]
        {
            let Some(ctrl_arc) = crate::features::widgets_bridge::resolve_widgets_controller()
            else {
                return CachedWeatherLookup::Ready(None);
            };
            let Ok(ctrl) = ctrl_arc.try_lock() else {
                return CachedWeatherLookup::Busy;
            };
            for size in [
                WidgetSize::IslandCompact,
                WidgetSize::IslandExpanded,
                WidgetSize::IslandDetached,
                WidgetSize::IslandVertical,
            ] {
                let instance_id = island_widget_instance_id("weather_air", size);
                if let Some(tree) = ctrl.cached_island_plugin_tree(instance_id) {
                    return CachedWeatherLookup::Ready(Some(tree.clone()));
                }
            }
            for card in ctrl.cards() {
                for entry in &card.entries {
                    if entry.widget_id.eq_ignore_ascii_case("weather_air")
                        && let Some(tree) = &entry.tree
                    {
                        return CachedWeatherLookup::Ready(Some(tree.clone()));
                    }
                }
            }
            for acc in ctrl.accessory_items() {
                if acc.widget_id.eq_ignore_ascii_case("weather_air")
                    && let Some(tree) = &acc.tree
                {
                    return CachedWeatherLookup::Ready(Some(tree.clone()));
                }
            }
            CachedWeatherLookup::Ready(None)
        }
        #[cfg(not(feature = "feat-widgets"))]
        {
            CachedWeatherLookup::Ready(None)
        }
    }

    fn invoke_widget_callback(&self, token: CallbackToken) {
        #[cfg(feature = "feat-widgets")]
        if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
            host.invoke_callback(token);
        }
        #[cfg(not(feature = "feat-widgets"))]
        let _ = token;
    }

    fn audio_backend(&self) -> Arc<dyn IslandAudioBackend> {
        Arc::clone(&self.audio)
    }
}

/// Wakes an already-running tray-resident IM client (such as WeChat 4.x closed to tray) via
/// `app_activator`'s non-spawning tray-click pipeline. Strictly requires a matching live process
/// in the current session so clicking an IM alert never spawns a duplicate WeChat window.
fn wake_tray_resident_im_via_runtime(rt: &Arc<ShellRuntime>, app: ImAppKind) -> bool {
    use crate::os_services::app_activator::{
        AppTargetSpec, activate_or_launch_from_runtime, snapshot_current_session_processes,
    };

    let (session_id, procs) = snapshot_current_session_processes();
    let Some(proc_rec) = procs.iter().find(|p| {
        let exe_path_str = p
            .exe_path
            .as_deref()
            .map(|path| path.to_string_lossy())
            .unwrap_or_default();
        p.session_id == session_id
            && matches_im_app_entry(app, &[&p.exe_name, &exe_path_str])
    }) else {
        return false;
    };

    let mut target = rt
        .dock_entries
        .try_read()
        .ok()
        .and_then(|entries| {
            entries.iter().find_map(|entry| {
                let exe_str = entry
                    .exe_path
                    .as_deref()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default();
                let launch_str = entry
                    .launch_path
                    .as_deref()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default();
                if matches_im_app_entry(
                    app,
                    &[&entry.app_id, &entry.title, &exe_str, &launch_str],
                ) {
                    Some(AppTargetSpec::from_dock_fields(
                        entry.app_id.clone(),
                        entry.title.clone(),
                        entry.exe_path.clone(),
                        entry.launch_path.clone(),
                        None,
                    ))
                } else {
                    None
                }
            })
        })
        .unwrap_or_else(|| {
            AppTargetSpec::from_dock_fields(
                proc_rec.exe_name.clone(),
                app.display_name().to_owned(),
                proc_rec.exe_path.clone(),
                proc_rec.exe_path.clone(),
                None,
            )
        });
    if target.exe_path.is_none() {
        target.exe_path = proc_rec.exe_path.clone();
    }

    activate_or_launch_from_runtime("island-im", Arc::clone(rt), target, false, None);
    true
}

//! Decoupled Layer 3 <-> Layer 4 host bridge contracts, pure DTOs, audio backend abstraction,
//! deterministic widget instance IDs, and Win32 overlay window utilities for NanoIsland.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nano_config::{DockEdge, NanoIslandPreferences};
use nano_i18n::UiLocale;
use rune::raw_window_handle::RawWindowHandle;
use rune::{App, NativeSurface, WindowHandle, WindowOptions};
use shell_compositor::RectPx;
use shell_island_core::ImAppKind;
use shell_ui::RgbaImage;
use shell_widget_ir::{CallbackToken, WidgetSize, WidgetTree};
use shell_win32::{DisplayDescriptor, MonitorMetrics, MonitorTopology};

use crate::ui::{DetachedIslandState, NanoIslandState};

/// Dedicated non-colliding instance ID base for NanoIsland mounted plugin slots inside
/// `WidgetRuntimeHandle` (matching `feat-widgets::island_widget_instance_id` without coupling).
const ISLAND_INSTANCE_ID_BASE: u64 = 0x4000_0000;

/// Deterministically maps `(widget_id, size)` to a stable `WidgetRuntimeHandle` instance ID.
#[must_use]
pub fn island_widget_instance_id(widget_id: &str, size: WidgetSize) -> u64 {
    let mut hash: u64 = 0x9E37_79B9_7F4A_7C15;
    for b in widget_id.bytes() {
        hash = hash
            .wrapping_mul(0x0100_0000_01B3)
            .wrapping_add(u64::from(b));
    }
    let size_salt: u64 = match size {
        WidgetSize::IslandCompact => 1,
        WidgetSize::IslandExpanded => 2,
        WidgetSize::IslandVertical => 3,
        WidgetSize::IslandDetached => 4,
        _ => 0,
    };
    ISLAND_INSTANCE_ID_BASE | ((hash & 0x0FFF_FFFF) << 4) | size_salt
}

/// Extracts a raw Win32 `HWND` (`isize`) from a Rune [`WindowHandle`] via `raw-window-handle`.
#[must_use]
pub fn extract_win32_hwnd(handle: &WindowHandle) -> Option<isize> {
    handle
        .with_raw_handle(|raw| match raw.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Builds standard transparent borderless topmost overlay [`WindowOptions`] for NanoIsland.
#[must_use]
pub fn island_overlay_window_options(
    pos_px: (i32, i32),
    size_px: Option<(u32, u32)>,
    no_activate: bool,
    visible: bool,
) -> WindowOptions {
    let mut opts = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(true)
        .visible(visible)
        .resizable(false)
        .position(pos_px)
        .min_size((0.0, 0.0))
        .windows(|w| {
            w.tool_window(true)
                .no_activate(no_activate)
                .composition_topmost(true)
        });
    opts.physical_size = size_px;
    opts
}

/// Pure DTO mirroring GSMTC live playback state ingested by NanoIsland's media/lyrics pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IslandMediaSnapshot {
    pub active: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_id: String,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_toggle: bool,
    /// Optional decoded premultiplied RGBA8 album art `(width, height, pixels)`.
    pub thumbnail_rgba: Option<(u32, u32, Vec<u8>)>,
    /// Playback position in milliseconds reported by GSMTC `TimelineProperties`.
    pub position_ms: u64,
    /// Total track duration in milliseconds reported by GSMTC.
    pub duration_ms: u64,
    /// Unix epoch milliseconds matching GSMTC `TimelineProperties.LastUpdatedTime`.
    pub timeline_updated_unix_ms: i64,
}

/// Pure DTO carrying CLI / headless snapshot startup parameters for NanoIsland window creation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IslandLaunchOptions {
    pub is_virtual_desktop: bool,
    pub targeted_window: Option<String>,
    pub targeted_scene: Option<String>,
    pub requested_size_dip: Option<(f32, f32)>,
}

/// Pure DTO representing an aggregated per-application audio session row.
#[derive(Debug, Clone, PartialEq)]
pub struct IslandAudioSessionSnapshot {
    /// Stable FNV-1a 64-bit hash of the lower-cased executable path.
    pub group_id: u64,
    /// Full executable path.
    pub exe_path: String,
    /// User-facing display label (e.g. `"Spotify"`, `"Chrome"`).
    pub display_name: String,
    /// Loudest session scalar volume (`0.0..=1.0`).
    pub volume_01: f32,
    /// `true` only when every session for this app is muted.
    pub muted: bool,
    /// `true` when at least one session is currently active.
    pub active: bool,
    /// Known process IDs belonging to this app's sessions.
    pub pids: Vec<u32>,
}

/// Pure DTO summarizing live OS network connectivity state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IslandNetworkStatus {
    pub connected: bool,
    pub wifi_connected: bool,
    pub is_ethernet: bool,
    pub ssid: Option<String>,
}

/// Pure DTO carrying optional CPU/GPU instantaneous power readings in Watts.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IslandPowerSample {
    pub cpu_w: Option<f64>,
    pub gpu_w: Option<f64>,
}

/// Primary monitor origin, DPI scale, and MenuBar height needed for overlay window creation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandOverlayLayout {
    pub monitor_origin: (i32, i32),
    pub scale: f64,
    pub menubar_height_px: i32,
}

impl Default for IslandOverlayLayout {
    fn default() -> Self {
        Self {
            monitor_origin: (0, 0),
            scale: 1.0,
            menubar_height_px: 28,
        }
    }
}

/// Resolved live or cached widget trees for a single mounted NanoIsland `.rn` plugin.
#[derive(Debug, Clone, Default)]
pub struct IslandPluginTreeSet {
    pub compact: Option<WidgetTree>,
    pub expanded: Option<WidgetTree>,
    pub vertical: Option<WidgetTree>,
    pub detached: Option<WidgetTree>,
}

/// Live per-application CoreAudio session watcher handle returned by [`IslandAudioBackend`].
pub trait IslandAudioWatcherHandle: Send + Sync {
    fn set_volume(&self, group_id: u64, scalar: f32);
    fn set_muted(&self, group_id: u64, muted: bool);
    fn rebind_default_endpoint(&self);
}

/// Per-process WASAPI loopback FFT visualizer handle returned by [`IslandAudioBackend`].
pub trait IslandAudioVisualizerHandle: Send + Sync {
    fn follow(&mut self, pid: Option<u32>);
    fn is_capturing(&self) -> bool;
    fn live_levels(&self) -> Option<[f32; 4]>;
}

struct NoopAudioVisualizer;

impl IslandAudioVisualizerHandle for NoopAudioVisualizer {
    fn follow(&mut self, _pid: Option<u32>) {}
    fn is_capturing(&self) -> bool {
        false
    }
    fn live_levels(&self) -> Option<[f32; 4]> {
        None
    }
}

/// Decoupled audio mixer & per-process FFT backend injected by the Tier 4 host (`shell-app`).
pub trait IslandAudioBackend: Send + Sync + 'static {
    fn start_session_watcher(
        &self,
        on_sessions: Arc<dyn Fn(Vec<IslandAudioSessionSnapshot>) + Send + Sync>,
    ) -> Option<Box<dyn IslandAudioWatcherHandle>> {
        let _ = on_sessions;
        None
    }

    fn create_visualizer(&self) -> Box<dyn IslandAudioVisualizerHandle> {
        Box::new(NoopAudioVisualizer)
    }

    fn process_for_aumid(&self, aumid: &str) -> Option<u32> {
        let _ = aumid;
        None
    }
}

/// Zero-overhead no-op [`IslandAudioBackend`] used in headless mode and unit tests.
#[derive(Default, Debug, Clone, Copy)]
pub struct NoopIslandAudioBackend;

impl IslandAudioBackend for NoopIslandAudioBackend {}

/// Read-only probe into the host window's GPU optical compositor (live desktop lens frame
/// liveness & integrated-GPU tier detection).
pub trait IslandOpticalLensProbe: Send + Sync {
    fn has_live_lens_frame(&self) -> bool {
        false
    }

    fn is_low_cost_igpu(&self) -> bool {
        false
    }
}

/// Zero-overhead no-op [`IslandOpticalLensProbe`] used in headless mode and unit tests.
#[derive(Default, Debug, Clone, Copy)]
pub struct NoopIslandOpticalLensProbe;

impl IslandOpticalLensProbe for NoopIslandOpticalLensProbe {}

/// Live desktop lens capture handle bound to a Rune [`NativeSurface`] for real-time Snell bevel
/// refraction on Liquid Glass NanoIsland surfaces.
pub trait IslandBackdropCaptureHandle: Send + Sync {
    fn sync_with_lens(
        &mut self,
        hwnd: isize,
        origin_px: (i32, i32),
        size_px: (i32, i32),
        lens_rect: Option<[i32; 4]>,
        active: bool,
        allow_screenshots: bool,
    );

    fn stop(&mut self);
}

/// Non-blocking result of querying the host's cached `"weather_air"` widget tree.
#[derive(Clone, Debug)]
pub enum CachedWeatherLookup {
    /// Host lock acquired; `Some(tree)` when a cached weather tree exists, `None` otherwise.
    Ready(Option<WidgetTree>),
    /// Host widget controller lock is currently contended; callers should keep their prior cache.
    Busy,
}

/// Decoupled Layer 3 <-> Layer 4 host bridge implemented by `shell-app` (or [`MockIslandHostBridge`]
/// in standalone tests) so `feat-island` has zero dependency on `ShellRuntime` or `feat-widgets`.
pub trait IslandHostBridge: Send + Sync + 'static {
    fn island_preferences(&self) -> NanoIslandPreferences {
        NanoIslandPreferences::default()
    }

    fn commit_island_preferences(
        &self,
        edit: Box<dyn FnOnce(&mut NanoIslandPreferences) + Send>,
    ) -> Result<NanoIslandPreferences, String> {
        let mut prefs = self.island_preferences();
        edit(&mut prefs);
        prefs.normalize();
        Ok(prefs)
    }

    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }

    fn effective_dark_theme(&self) -> bool {
        true
    }

    fn effective_reduce_transparency(&self) -> bool {
        false
    }

    fn effective_reduce_motion(&self) -> bool {
        false
    }

    fn blur_percent(&self) -> u32 {
        shell_ui::DEFAULT_SURFACE_BLUR_PERCENT
    }

    fn glass_tinted(&self) -> bool {
        true
    }

    fn allow_screenshots(&self) -> bool {
        false
    }

    /// Synchronizes the live top-edge NanoIsland horizontal footprint `(hmonitor, [left_dip, right_dip])`
    /// into the host MenuBar so tray icons avoid the island (`None` clears avoidance).
    fn sync_menubar_avoidance(&self, _span: Option<(isize, [f32; 2])>) {}

    /// Wakes an already-running tray-resident IM client (such as WeChat 4.x closed to tray) via
    /// the host's non-spawning tray-click activator without launching a duplicate process.
    fn wake_tray_resident_im(&self, _app: ImAppKind) -> bool {
        false
    }

    /// Attaches a tracked optical compositor to the main NanoIsland Rune [`App`], wiring
    /// `lens_surface` for live desktop Snell refraction when provided.
    fn attach_island_compositor(
        &self,
        app: App<NanoIslandState>,
        lens_surface: Option<NativeSurface>,
    ) -> (App<NanoIslandState>, Arc<dyn IslandOpticalLensProbe>) {
        let mut optics = macos_optical::OpticalCompositor::new();
        if let Some(surface) = lens_surface {
            optics = optics.with_lens_surface(surface);
        }
        (
            app.compositor(optics),
            Arc::new(NoopIslandOpticalLensProbe),
        )
    }

    /// Attaches a tracked optical compositor to a standalone detached NanoIsland Rune [`App`].
    fn attach_detached_compositor(
        &self,
        app: App<DetachedIslandState>,
        lens_surface: Option<NativeSurface>,
    ) -> (App<DetachedIslandState>, Arc<dyn IslandOpticalLensProbe>) {
        let mut optics = macos_optical::OpticalCompositor::new();
        if let Some(surface) = lens_surface {
            optics = optics.with_lens_surface(surface);
        }
        (
            app.compositor(optics),
            Arc::new(NoopIslandOpticalLensProbe),
        )
    }

    /// Starts live desktop lens capture feeding `lens_surface` and invoking `on_frame` on updates.
    fn start_backdrop_capture(
        &self,
        _lens_surface: NativeSurface,
        _on_frame: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn IslandBackdropCaptureHandle>> {
        None
    }

    fn lyrics_dir(&self) -> Option<PathBuf> {
        None
    }

    /// Executes `task` on the host UI thread (e.g. via MenuBar `AppHandle::update_if`).
    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        task();
    }

    /// Submits `task` onto the host's MTA background worker pool.
    fn submit_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("feat-island-mta".to_owned())
            .spawn(task);
    }

    fn set_island_hwnd(&self, _hwnd: isize) {}
    fn register_own_hwnd(&self, _hwnd: isize) {}
    fn unregister_own_hwnd(&self, _hwnd: isize) {}

    /// Returns Win32 `SHQueryUserNotificationState` (`5` = `QUNS_ACCEPTS_NOTIFICATIONS`).
    fn query_user_notification_state(&self) -> i32 {
        5
    }

    fn current_monitor_topology(&self) -> MonitorTopology {
        MonitorTopology::from_descriptors(vec![DisplayDescriptor {
            hmonitor: 1,
            is_primary: true,
            metrics: MonitorMetrics::from_raw(0, 0, 1920, 1080, 96),
        }])
    }

    fn current_overlay_layout(&self) -> IslandOverlayLayout {
        IslandOverlayLayout::default()
    }

    fn dock_geometry_on_monitor(&self, _monitor_hmon: isize) -> Option<(DockEdge, RectPx)> {
        None
    }

    fn tray_hidden_on_monitor(&self, _monitor_hmon: isize) -> bool {
        false
    }

    fn system_volume_state(&self) -> (f32, bool) {
        (0.7, false)
    }

    fn media_skip_previous(&self) {}
    fn media_toggle_play_pause(&self) {}
    fn media_skip_next(&self) {}
    fn media_seek_position_ms(&self, _position_ms: u64) {}
    fn set_media_volume_percent(&self, _percent: u8) {}
    fn set_media_muted(&self, _muted: bool) {}
    fn set_media_collection_enabled(&self, _enabled: bool) {}

    fn toggle_resident_lyric_takeover(&self) -> bool {
        let next = self
            .commit_island_preferences(Box::new(|prefs| {
                prefs.resident_lyric_takeover = !prefs.resident_lyric_takeover;
            }))
            .map(|p| p.resident_lyric_takeover)
            .unwrap_or(false);
        self.sync_island_preferences_now();
        self.refresh_settings_window();
        next
    }

    fn adjust_lyric_offset_ms(&self, delta_ms: i32) -> i32 {
        let next = self
            .commit_island_preferences(Box::new(move |prefs| {
                if delta_ms == 0 {
                    prefs.media_lyric_offset_ms = 0;
                } else {
                    prefs.media_lyric_offset_ms = prefs
                        .media_lyric_offset_ms
                        .saturating_add(delta_ms)
                        .clamp(-5000, 5000);
                }
            }))
            .map(|p| p.media_lyric_offset_ms)
            .unwrap_or(0);
        self.sync_island_preferences_now();
        self.refresh_settings_window();
        next
    }

    fn sync_island_preferences_now(&self) {}
    fn open_island_settings(&self) {}
    fn open_island_module_config(&self, _page_id: &str) {
        self.open_island_settings();
    }
    fn open_gallery_workshop(&self) {}
    fn open_monitor_window(&self) {}
    fn open_files(&self, _dir: Option<PathBuf>) {}

    fn reveal_in_files(&self, _dir: PathBuf, _select: Option<PathBuf>) -> bool {
        false
    }

    fn trigger_shot_pin_clipboard(&self) -> bool {
        false
    }

    fn refresh_settings_window(&self) {}
    fn refresh_finder_services(&self) {}
    fn sync_island_plugin_mounts(&self) {}
    fn reload_shortcuts(&self) {}
    fn refresh_bluetooth_devices_async(&self) {}

    fn last_network_status(&self) -> Option<IslandNetworkStatus> {
        None
    }

    fn last_battery_power(&self) -> Option<IslandPowerSample> {
        None
    }

    fn resolve_im_app_icon_rgba(&self, _app: ImAppKind, target_hwnd: isize) -> Option<RgbaImage> {
        if target_hwnd != 0
            && let Ok(icon) = shell_win32::extract_icon_from_hwnd(target_hwnd)
        {
            return RgbaImage::new(icon.width, icon.height, icon.to_straight_rgba());
        }
        None
    }

    /// Resolves live/cached plugin trees for all `mounted_ids`. Returns `None` on lock contention.
    fn resolve_mounted_plugin_trees(
        &self,
        _mounted_ids: &[String],
        _locale: UiLocale,
    ) -> Option<HashMap<String, IslandPluginTreeSet>> {
        Some(HashMap::new())
    }

    /// Resolves a detached plugin's full-card tree and instance ID. Returns `None` on lock
    /// contention.
    fn resolve_detached_plugin_tree(
        &self,
        widget_id: &str,
        _locale: UiLocale,
    ) -> Option<(Option<WidgetTree>, u64)> {
        Some((
            None,
            island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
        ))
    }

    /// Returns any already-evaluated `"weather_air"` [`WidgetTree`] (`CachedWeatherLookup::Busy`
    /// on lock contention).
    fn resolve_cached_weather_tree(&self) -> CachedWeatherLookup {
        CachedWeatherLookup::Ready(None)
    }

    fn invoke_widget_callback(&self, _token: CallbackToken) {}

    fn audio_backend(&self) -> Arc<dyn IslandAudioBackend> {
        Arc::new(NoopIslandAudioBackend)
    }
}

/// In-memory mock implementation of [`IslandHostBridge`] for standalone unit & integration tests
/// without requiring `ShellRuntime` or Win32 desktop windows.
pub struct MockIslandHostBridge {
    prefs: Mutex<NanoIslandPreferences>,
    topology: Mutex<MonitorTopology>,
    layout: Mutex<IslandOverlayLayout>,
    locale: Mutex<UiLocale>,
    dark_mode: AtomicBool,
    reduce_transparency: AtomicBool,
    reduce_motion: AtomicBool,
    blur_percent: AtomicU32,
    island_hwnd: AtomicIsize,
    defer_ui_tasks: AtomicBool,
    deferred_ui_tasks: Mutex<Vec<Box<dyn FnOnce() + Send + 'static>>>,
    gallery_opened: AtomicU32,
    settings_refreshed: AtomicU32,
    audio: Arc<dyn IslandAudioBackend>,
}

impl Default for MockIslandHostBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl MockIslandHostBridge {
    #[must_use]
    pub fn new() -> Self {
        Self {
            prefs: Mutex::new(NanoIslandPreferences::default()),
            topology: Mutex::new(MonitorTopology::from_descriptors(vec![DisplayDescriptor {
                hmonitor: 1,
                is_primary: true,
                metrics: MonitorMetrics::from_raw(0, 0, 1920, 1080, 96),
            }])),
            layout: Mutex::new(IslandOverlayLayout::default()),
            locale: Mutex::new(UiLocale::ZhCn),
            dark_mode: AtomicBool::new(true),
            reduce_transparency: AtomicBool::new(false),
            reduce_motion: AtomicBool::new(false),
            blur_percent: AtomicU32::new(shell_ui::DEFAULT_SURFACE_BLUR_PERCENT),
            island_hwnd: AtomicIsize::new(0),
            defer_ui_tasks: AtomicBool::new(false),
            deferred_ui_tasks: Mutex::new(Vec::new()),
            gallery_opened: AtomicU32::new(0),
            settings_refreshed: AtomicU32::new(0),
            audio: Arc::new(NoopIslandAudioBackend),
        }
    }

    pub fn set_defer_ui_tasks(&self, defer: bool) {
        self.defer_ui_tasks.store(defer, Ordering::Release);
    }

    pub fn flush_deferred_ui_tasks(&self) -> usize {
        let tasks = std::mem::take(
            &mut *self
                .deferred_ui_tasks
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let count = tasks.len();
        for task in tasks {
            task();
        }
        count
    }

    pub fn set_preferences(&self, prefs: NanoIslandPreferences) {
        *self.prefs.lock().unwrap_or_else(PoisonError::into_inner) = prefs;
    }

    pub fn set_topology(&self, topology: MonitorTopology) {
        *self
            .topology
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = topology;
    }

    pub fn set_layout(&self, layout: IslandOverlayLayout) {
        *self.layout.lock().unwrap_or_else(PoisonError::into_inner) = layout;
    }

    pub fn gallery_open_count(&self) -> u32 {
        self.gallery_opened.load(Ordering::Acquire)
    }

    pub fn settings_refresh_count(&self) -> u32 {
        self.settings_refreshed.load(Ordering::Acquire)
    }

    pub fn recorded_island_hwnd(&self) -> isize {
        self.island_hwnd.load(Ordering::Acquire)
    }
}

impl IslandHostBridge for MockIslandHostBridge {
    fn island_preferences(&self) -> NanoIslandPreferences {
        self.prefs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn commit_island_preferences(
        &self,
        edit: Box<dyn FnOnce(&mut NanoIslandPreferences) + Send>,
    ) -> Result<NanoIslandPreferences, String> {
        let mut guard = self.prefs.lock().unwrap_or_else(PoisonError::into_inner);
        edit(&mut guard);
        guard.normalize();
        Ok(guard.clone())
    }

    fn locale(&self) -> UiLocale {
        *self.locale.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn effective_dark_theme(&self) -> bool {
        self.dark_mode.load(Ordering::Acquire)
    }

    fn effective_reduce_transparency(&self) -> bool {
        self.reduce_transparency.load(Ordering::Acquire)
    }

    fn effective_reduce_motion(&self) -> bool {
        self.reduce_motion.load(Ordering::Acquire)
    }

    fn blur_percent(&self) -> u32 {
        self.blur_percent.load(Ordering::Acquire)
    }

    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        if self.defer_ui_tasks.load(Ordering::Acquire) {
            self.deferred_ui_tasks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(task);
        } else {
            task();
        }
    }

    fn set_island_hwnd(&self, hwnd: isize) {
        self.island_hwnd.store(hwnd, Ordering::Release);
    }

    fn current_monitor_topology(&self) -> MonitorTopology {
        self.topology
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn current_overlay_layout(&self) -> IslandOverlayLayout {
        *self.layout.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open_gallery_workshop(&self) {
        self.gallery_opened.fetch_add(1, Ordering::AcqRel);
    }

    fn refresh_settings_window(&self) {
        self.settings_refreshed.fetch_add(1, Ordering::AcqRel);
    }

    fn audio_backend(&self) -> Arc<dyn IslandAudioBackend> {
        Arc::clone(&self.audio)
    }
}

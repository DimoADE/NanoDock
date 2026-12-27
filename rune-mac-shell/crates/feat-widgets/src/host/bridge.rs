//! Host-side abstraction traits and pure data snapshots decoupling `feat-widgets` from
//! Layer 4 `ShellRuntime`, `PopoverController`, and OS capture workers.

use std::path::PathBuf;
use std::sync::Arc;

use nano_config::NanoIslandPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::AppCommand;
use rune::{App, AppHandle, NativeSurface, Tx};
use shell_compositor::{DesktopWidgetsSurfaceWakeHandle, PopoverAnchor};
use shell_island_core::{AiAccountSummary, CalendarAccountSummary, MailAccountSummary};
use shell_ui::popover::gallery_island::GalleryIslandAction;
use shell_ui::popover::gallery_window::Gallery;
use shell_ui::{GlobalSurfaceStyle, PopoverContent, PopoverState};
use shell_widget_ir::{WidgetAppearancePolicy, WidgetCardStyle};
use shell_win32::{DisplayDescriptor, SystemStatus};

use crate::ui::{DesktopWidgetItemView, DesktopWidgetsState};

/// Read-only snapshot of live desktop widget settings and Notification Center Accessory items.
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

/// Identifies which widget-owned popover sheet is being opened or toggled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetPopoverSource {
    WidgetGallery,
    WidgetCardMenu(u64),
    WidgetSettings(u64),
    WidgetStackEditor(u64),
    WidgetInspector(u64),
}

/// Watchdog UI-stage classification passed to [`WidgetsHostBridge::enter_ui_stage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetUiStage {
    BoundsSync,
    WindowLifecycle,
}

/// RAII drop guard returned by [`WidgetsHostBridge::enter_ui_stage`].
pub struct UiStageGuard(Option<Box<dyn FnOnce() + Send>>);

impl UiStageGuard {
    /// Creates an empty no-op guard.
    #[must_use]
    pub const fn noop() -> Self {
        Self(None)
    }

    /// Creates a guard executing `on_drop` when dropped.
    #[must_use]
    pub fn new(on_drop: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(on_drop)))
    }
}

impl Drop for UiStageGuard {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

/// Opaque handle to a host-managed wallpaper Liquid Glass backdrop capture worker.
pub trait WidgetBackdropCaptureHandle: Send + Sync {
    /// Updates the cropped wallpaper capture target for `hwnd`.
    fn sync_with_lens(
        &mut self,
        hwnd: isize,
        origin_px: (i32, i32),
        size_px: (i32, i32),
        lens_rect: Option<[i32; 4]>,
        active: bool,
        allow_screenshots: bool,
    );

    /// Updates a wallpaper-only desktop capture target for `hwnd` (never captures overlying windows).
    fn sync_wallpaper_only_with_lens(
        &mut self,
        hwnd: isize,
        origin_px: (i32, i32),
        size_px: (i32, i32),
        lens_rect: Option<[i32; 4]>,
        active: bool,
        allow_screenshots: bool,
    ) {
        self.sync_with_lens(hwnd, origin_px, size_px, lens_rect, active, allow_screenshots);
    }

    /// Stops wallpaper capture cleanly when no liquid-glass widget cards are visible.
    fn stop(&mut self);
}

/// Lock-free liveness probe reporting whether a window's optical compositor currently has a live
/// desktop-lens frame (used to suppress redundant DWM `HostBackdrop` double blur).
pub trait WidgetOpticalLensProbe: Send + Sync {
    fn has_live_lens_frame(&self) -> bool;
}

/// Default no-op optical lens probe for headless or non-optical environments.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopOpticalLensProbe;

impl WidgetOpticalLensProbe for NoopOpticalLensProbe {
    fn has_live_lens_frame(&self) -> bool {
        false
    }
}

/// Pure predicate deciding whether an overlay's underlying DWM `HostBackdropController` should be
/// hidden because the external `OpticalCompositor` desktop lens is actively supplying Liquid Glass
/// blur/refraction.
#[inline]
#[must_use]
pub const fn should_hide_host_backdrop_for_optical_lens(
    reduce_transparency: bool,
    frosted: bool,
    blur_percent: u32,
    has_live_lens_frame: bool,
) -> bool {
    !reduce_transparency && !frosted && blur_percent > 0 && has_live_lens_frame
}

/// Lightweight Bluetooth peripheral battery sample decoupled from Layer 4 OS services.
#[derive(Clone, Debug, Default)]
pub struct WidgetBtDeviceSample {
    pub name: String,
    pub battery_percent: Option<u8>,
    pub class_of_device: u32,
}

/// Lightweight media playback snapshot decoupled from Layer 4 OS services.
#[derive(Clone, Debug, Default)]
pub struct WidgetMediaSample {
    pub active: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub fallback_title: String,
    pub fallback_artist: String,
    pub fallback_playing: bool,
}

/// Boxed mutation closure applied to the dedicated Widget Gallery Rune window.
pub type GalleryWindowEditFn = Box<dyn FnOnce(&mut Gallery, &mut Tx) + Send>;

/// Boxed mutation closure applied to the dedicated unified Widget Settings Rune window.
pub type WidgetSettingsWindowEditFn = Box<
    dyn FnOnce(&mut shell_ui::widget_settings_window::WidgetSettingsWindowState, &mut Tx) + Send,
>;

/// Snapshot of a mounted desktop widget surface (`(monitor_id, wake_handle, app_handle)`).
pub type WidgetSurfaceSnapshotEntry = (
    isize,
    DesktopWidgetsSurfaceWakeHandle,
    Option<AppHandle<DesktopWidgetsState>>,
);

/// Host bridge injected by Layer 4 (`shell-app`) into `feat-widgets` for settings, appearance,
/// multi-monitor topology, popovers, Gallery, OS telemetry, NanoIsland sync, and thread dispatch.
pub trait WidgetsHostBridge: Send + Sync {
    // --- Settings, Appearance, Locale & App Launches ---

    fn is_headless(&self) -> bool;
    fn locale(&self) -> UiLocale;
    fn effective_dark_theme(&self) -> bool;
    fn effective_reduce_transparency(&self) -> bool;
    fn effective_reduce_motion(&self) -> bool;
    fn active_foreground_hwnd(&self) -> isize;
    fn ui_font_family(&self) -> &'static str;
    fn surface_style(&self) -> GlobalSurfaceStyle;
    fn allow_screenshots(&self) -> bool;
    fn hardware_telemetry_enabled(&self) -> bool;
    fn auto_widgets_enabled(&self) -> bool;
    fn tiled_sidebar(&self) -> bool;
    fn nano_monitor_enabled(&self) -> bool;
    fn files_enabled(&self) -> bool;
    fn hidden_notification_widgets(&self) -> Vec<String>;

    /// Commits an updated `hidden_notification_widgets` list, returning the previous list for rollback.
    fn commit_hidden_notification_widgets(&self, next: Vec<String>)
        -> Result<Vec<String>, String>;

    /// Restores a previous `hidden_notification_widgets` list after a failed layout atomic save.
    fn rollback_hidden_notification_widgets(&self, prev: Vec<String>) -> Result<(), String>;

    fn refresh_settings_window(&self);
    fn open_settings_page(&self, page: usize);
    fn open_monitor_window(&self);
    fn open_files(&self, dir: PathBuf) -> bool;

    // --- Display Topology & Multi-Monitor ---

    fn primary_monitor_id(&self) -> isize;
    fn active_focus_monitor(&self) -> isize;
    fn current_monitor_descriptors(&self) -> Vec<DisplayDescriptor>;
    fn monitor_at_point(&self, sx: i32, sy: i32) -> Option<DisplayDescriptor>;
    fn refresh_monitor_topology(&self, displays: Vec<DisplayDescriptor>);
    fn mark_display_dirty(&self);

    // --- Runtime Summary & Surface Registry ---

    fn set_widget_summary(&self, summary: WidgetRuntimeSummary);
    fn set_desktop_widgets_hwnd(&self, hwnd: isize);
    fn set_desktop_widgets_surface_wake(&self, wake: DesktopWidgetsSurfaceWakeHandle);
    fn set_desktop_widgets_handle(&self, handle: AppHandle<DesktopWidgetsState>);
    fn register_secondary_desktop_widgets_surface(
        &self,
        monitor_id: isize,
        wake: DesktopWidgetsSurfaceWakeHandle,
        handle: AppHandle<DesktopWidgetsState>,
        hwnd: isize,
    );
    fn unregister_secondary_desktop_widgets_surface(&self, monitor_id: isize);
    fn desktop_widgets_surfaces_snapshot(&self) -> Vec<WidgetSurfaceSnapshotEntry>;

    // --- Optical Compositor & Backdrop Capture ---

    fn attach_widgets_compositor(
        &self,
        app: App<DesktopWidgetsState>,
        lens_surface: Option<NativeSurface>,
    ) -> (App<DesktopWidgetsState>, Arc<dyn WidgetOpticalLensProbe>) {
        let mut optics = macos_optical::OpticalCompositor::new();
        if let Some(surface) = lens_surface {
            optics = optics.with_lens_surface(surface);
        }
        (app.compositor(optics), Arc::new(NoopOpticalLensProbe))
    }

    fn start_backdrop_capture(
        &self,
        _lens_surface: NativeSurface,
        _on_frame: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn WidgetBackdropCaptureHandle>> {
        None
    }

    fn detected_low_cost_igpu(&self) -> Option<bool> {
        None
    }

    fn enter_ui_stage(&self, _stage: WidgetUiStage) -> UiStageGuard {
        UiStageGuard::noop()
    }

    // --- Popover, Notification Center & Gallery Window ---

    fn is_notification_center_open(&self) -> bool;
    fn refresh_notification_center(&self);
    fn recent_notification_summaries(&self, max: usize) -> Vec<(String, String)>;
    fn seed_virtual_desktop_notifications(&self) {}
    fn active_popover_monitor_id(&self) -> Option<isize>;
    fn show_popover_on_monitor(
        &self,
        source: WidgetPopoverSource,
        anchor: PopoverAnchor,
        monitor_id: Option<isize>,
        content: PopoverContent,
        keyboard_focusable: bool,
    );
    fn close_popover(&self);
    fn set_popover_keyboard_focusable(&self, focusable: bool);
    fn set_popover_dismiss_guard_override(&self, override_on: bool);
    fn resume_popover_dismiss_guard_after_sheet(&self);
    fn is_screen_point_inside_popover_card(&self, sx: i32, sy: i32) -> bool;
    fn update_popover_state(&self, edit: Box<dyn FnOnce(&mut PopoverState) -> bool + Send>);
    fn has_dedicated_gallery_window(&self) -> bool;
    fn is_gallery_window_visible(&self) -> bool;
    fn update_gallery_window(&self, edit: GalleryWindowEditFn);
    fn present_gallery_window(&self);
    fn has_widget_settings_window(&self) -> bool {
        false
    }
    fn is_widget_settings_window_visible(&self) -> bool {
        false
    }
    fn update_widget_settings_window(&self, _edit: WidgetSettingsWindowEditFn) {}
    fn present_widget_settings_window(&self) {}

    // --- OS Telemetry & Media / Audio Actions ---

    fn sample_network_kbps(&self) -> (u32, u32);
    fn connected_bluetooth_devices(&self) -> Vec<WidgetBtDeviceSample>;
    fn cached_system_status(&self) -> SystemStatus;
    fn cached_media_sample(&self) -> WidgetMediaSample;
    fn apply_user_volume_input(&self, scalar: f32, show_hud: bool);
    fn apply_user_mute_toggle(&self);
    fn media_toggle_play_pause(&self);
    fn media_skip_next(&self);
    fn media_skip_previous(&self);

    // --- NanoIsland Bridge & Studio ---

    fn island_preferences(&self) -> NanoIslandPreferences;
    fn apply_gallery_island_update(&self, next: NanoIslandPreferences);
    fn sync_island_widget_trees(&self);
    fn recall_all_detached_islands(&self);
    fn island_mail_account_summaries(&self) -> Vec<MailAccountSummary>;
    fn island_calendar_account_summaries(&self) -> Vec<CalendarAccountSummary>;
    fn island_ai_account_summaries(&self) -> Vec<AiAccountSummary>;
    fn dispatch_island_account_action(&self, action: GalleryIslandAction) -> Option<String>;

    // --- Layer 2 Command Bus ---

    /// Emits a strongly-typed Layer 2 [`AppCommand`] onto the host command bus.
    fn emit_command(&self, _cmd: AppCommand) {}

    // --- Threading & Scheduling ---

    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>);
    fn submit_mta(&self, task: Box<dyn FnOnce() + Send + 'static>);
}

/// Minimal headless [`WidgetsHostBridge`] implementation suitable for unit tests and CLI audits.
#[derive(Clone, Debug, Default)]
pub struct NoopWidgetsHostBridge;

impl WidgetsHostBridge for NoopWidgetsHostBridge {
    fn is_headless(&self) -> bool {
        true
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
    fn active_foreground_hwnd(&self) -> isize {
        0
    }
    fn ui_font_family(&self) -> &'static str {
        "system-ui"
    }
    fn surface_style(&self) -> GlobalSurfaceStyle {
        GlobalSurfaceStyle::default()
    }
    fn allow_screenshots(&self) -> bool {
        true
    }
    fn hardware_telemetry_enabled(&self) -> bool {
        false
    }
    fn auto_widgets_enabled(&self) -> bool {
        false
    }
    fn tiled_sidebar(&self) -> bool {
        false
    }
    fn nano_monitor_enabled(&self) -> bool {
        false
    }
    fn files_enabled(&self) -> bool {
        false
    }
    fn hidden_notification_widgets(&self) -> Vec<String> {
        Vec::new()
    }
    fn commit_hidden_notification_widgets(
        &self,
        _next: Vec<String>,
    ) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    fn rollback_hidden_notification_widgets(&self, _prev: Vec<String>) -> Result<(), String> {
        Ok(())
    }
    fn refresh_settings_window(&self) {}
    fn open_settings_page(&self, _page: usize) {}
    fn open_monitor_window(&self) {}
    fn open_files(&self, _dir: PathBuf) -> bool {
        false
    }
    fn primary_monitor_id(&self) -> isize {
        0
    }
    fn active_focus_monitor(&self) -> isize {
        0
    }
    fn current_monitor_descriptors(&self) -> Vec<DisplayDescriptor> {
        Vec::new()
    }
    fn monitor_at_point(&self, _sx: i32, _sy: i32) -> Option<DisplayDescriptor> {
        None
    }
    fn refresh_monitor_topology(&self, _displays: Vec<DisplayDescriptor>) {}
    fn mark_display_dirty(&self) {}
    fn set_widget_summary(&self, _summary: WidgetRuntimeSummary) {}
    fn set_desktop_widgets_hwnd(&self, _hwnd: isize) {}
    fn set_desktop_widgets_surface_wake(&self, _wake: DesktopWidgetsSurfaceWakeHandle) {}
    fn set_desktop_widgets_handle(&self, _handle: AppHandle<DesktopWidgetsState>) {}
    fn register_secondary_desktop_widgets_surface(
        &self,
        _monitor_id: isize,
        _wake: DesktopWidgetsSurfaceWakeHandle,
        _handle: AppHandle<DesktopWidgetsState>,
        _hwnd: isize,
    ) {
    }
    fn unregister_secondary_desktop_widgets_surface(&self, _monitor_id: isize) {}
    fn desktop_widgets_surfaces_snapshot(&self) -> Vec<WidgetSurfaceSnapshotEntry> {
        Vec::new()
    }
    fn is_notification_center_open(&self) -> bool {
        false
    }
    fn refresh_notification_center(&self) {}
    fn recent_notification_summaries(&self, _max: usize) -> Vec<(String, String)> {
        Vec::new()
    }
    fn active_popover_monitor_id(&self) -> Option<isize> {
        None
    }
    fn show_popover_on_monitor(
        &self,
        _source: WidgetPopoverSource,
        _anchor: PopoverAnchor,
        _monitor_id: Option<isize>,
        _content: PopoverContent,
        _keyboard_focusable: bool,
    ) {
    }
    fn close_popover(&self) {}
    fn set_popover_keyboard_focusable(&self, _focusable: bool) {}
    fn set_popover_dismiss_guard_override(&self, _override_on: bool) {}
    fn resume_popover_dismiss_guard_after_sheet(&self) {}
    fn is_screen_point_inside_popover_card(&self, _sx: i32, _sy: i32) -> bool {
        false
    }
    fn update_popover_state(&self, _edit: Box<dyn FnOnce(&mut PopoverState) -> bool + Send>) {}
    fn has_dedicated_gallery_window(&self) -> bool {
        false
    }
    fn is_gallery_window_visible(&self) -> bool {
        false
    }
    fn update_gallery_window(&self, _edit: GalleryWindowEditFn) {}
    fn present_gallery_window(&self) {}
    fn sample_network_kbps(&self) -> (u32, u32) {
        (0, 0)
    }
    fn connected_bluetooth_devices(&self) -> Vec<WidgetBtDeviceSample> {
        Vec::new()
    }
    fn cached_system_status(&self) -> SystemStatus {
        SystemStatus {
            battery_percent: None,
            is_charging: false,
            has_battery: false,
            volume_percent: None,
            is_muted: false,
            memory_load_percent: 0,
            memory_used_mb: 0,
            memory_total_mb: 0,
            cpu_usage_percent: None,
            formatted_datetime: String::new(),
        }
    }
    fn cached_media_sample(&self) -> WidgetMediaSample {
        WidgetMediaSample::default()
    }
    fn apply_user_volume_input(&self, _scalar: f32, _show_hud: bool) {}
    fn apply_user_mute_toggle(&self) {}
    fn media_toggle_play_pause(&self) {}
    fn media_skip_next(&self) {}
    fn media_skip_previous(&self) {}
    fn island_preferences(&self) -> NanoIslandPreferences {
        NanoIslandPreferences::default()
    }
    fn apply_gallery_island_update(&self, _next: NanoIslandPreferences) {}
    fn sync_island_widget_trees(&self) {}
    fn recall_all_detached_islands(&self) {}
    fn island_mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        Vec::new()
    }
    fn island_calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        Vec::new()
    }
    fn island_ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        Vec::new()
    }
    fn dispatch_island_account_action(&self, _action: GalleryIslandAction) -> Option<String> {
        None
    }
    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        task();
    }
    fn submit_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        task();
    }
}

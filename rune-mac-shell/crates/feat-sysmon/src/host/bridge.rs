//! Orthogonal host bridge trait decoupling `feat-sysmon` from `shell-app`'s `ShellRuntime`,
//! plus shared window handle and Win32 HWND helpers.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nano_config::NanoMonitorPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::TelemetrySnapshot;
use rune::raw_window_handle::RawWindowHandle;
use rune::{App, AppHandle, WindowHandle, WindowOptions};

use crate::ui::{AdminAuthorization, MonitorLabel, MonitorTab, NanoMonitorState};

/// Shared registry of live NanoMonitor top-level window handles keyed by Win32 `HWND`.
pub type MonitorWindows = Arc<Mutex<HashMap<isize, AppHandle<NanoMonitorState>>>>;

/// Pure-data hardware power meter sample passed across the host bridge for CPU/GPU/Total watt
/// fusion without depending on `shell-app`'s `PowerMeterSample`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SysmonPowerSample {
    pub cpu_w: Option<f64>,
    pub gpu_w: Option<f64>,
    pub total_w: f64,
    pub total_measured: bool,
}

/// Host capability bridge implemented by `shell-app` (or headless/standalone test harnesses)
/// to integrate `feat-sysmon` with persisted settings, appearance, multi-window lifecycle,
/// MenuBar telemetry notifications, and admin inspection authorization without depending on
/// `ShellRuntime`.
pub trait SysmonHostBridge: Send + Sync + 'static {
    /// Returns a snapshot of persisted [`NanoMonitorPreferences`].
    fn preferences(&self) -> NanoMonitorPreferences {
        NanoMonitorPreferences::default()
    }

    /// Persists an atomic mutation to [`NanoMonitorPreferences`], returning `true` if changed.
    fn mutate_preferences(
        &self,
        _edit: Box<dyn FnOnce(&mut NanoMonitorPreferences) + Send>,
    ) -> bool {
        false
    }

    /// Returns the active UI locale.
    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }

    /// Returns `(dark, reduce_transparency, reduce_motion, tiled_sidebar)`.
    fn appearance(&self) -> (bool, bool, bool, bool) {
        (true, false, false, false)
    }

    /// Returns the persisted shell font preset ID (`0 = system-ui`, `1 = Segoe UI`, `2 = YaHei`).
    fn font_id(&self) -> u32 {
        0
    }

    /// Returns `true` when running in headless snapshot / CLI verification mode.
    fn is_headless(&self) -> bool {
        false
    }

    /// Returns whether NanoWindow opening prefers focusing an existing window over spawning a new one.
    fn prefer_existing_window(&self) -> bool {
        true
    }

    /// Returns the latest hardware power meter reading, if available.
    fn last_power_sample(&self) -> Option<SysmonPowerSample> {
        None
    }

    /// Returns the host-cached [`AdminAuthorization`] state.
    fn admin_authorization(&self) -> AdminAuthorization {
        AdminAuthorization::default()
    }

    /// Synchronizes an updated [`AdminAuthorization`] state back to the host shell.
    fn set_admin_authorization(&self, _status: AdminAuthorization) {}

    /// Pushes an admin authorization error banner to any open Settings windows.
    fn notify_settings_admin_error(&self, _label: MonitorLabel) {}

    /// Refreshes any open Settings window after preferences or authorization changes.
    fn refresh_settings_window(&self) {}

    /// Opens the NanoMonitor page inside the unified NanoDock Settings window.
    fn open_monitor_settings(&self) {}

    /// Attempts to reveal `dir` in NanoFiles; returns `true` if handled so Explorer fallback is skipped.
    fn open_in_files(&self, _dir: PathBuf) -> bool {
        false
    }

    /// Requests focusing or opening NanoMonitor (e.g. from wake listener or `Ctrl+Shift+Esc` hook).
    fn request_open_monitor(&self, _tab: Option<MonitorTab>) {}

    /// Dispatches a closure onto the Rune UI event loop (used to spawn secondary monitor windows).
    fn run_on_ui_thread(&self, _task: Box<dyn FnOnce() + Send + 'static>) {}

    /// Notifies the host (e.g. MenuBar / Control Center / Widgets) when a new [`TelemetrySnapshot`]
    /// is published.
    fn on_telemetry_snapshot(&self, _snapshot: &TelemetrySnapshot) {}

    /// Builds platform [`WindowOptions`] for a NanoMonitor window with the given geometry & visibility.
    fn window_options(
        &self,
        size: (f32, f32),
        min_size: (f32, f32),
        visible: bool,
    ) -> WindowOptions {
        let mut opts = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .resizable(true)
            .min_size(min_size)
            .visible(visible);
        opts.physical_size = Some((size.0.round().max(1.0) as u32, size.1.round().max(1.0) as u32));
        opts
    }

    /// Computes a unique Rune window key and adjusts `opts` (e.g. cascade offset) for secondary windows.
    fn next_window_key(
        &self,
        primary: bool,
        existing_count: usize,
        _opts: &mut WindowOptions,
    ) -> String {
        if primary {
            "monitor".to_owned()
        } else {
            format!("monitor-{}", existing_count + 1)
        }
    }

    /// Allows the host to attach a custom Rune compositor (such as `OpticalCompositor`).
    fn attach_compositor(&self, app: App<NanoMonitorState>) -> App<NanoMonitorState> {
        app
    }

    /// Applies platform standalone window preparation (icon, DWM borderless frame, resize subclass).
    fn prepare_window(&self, _hwnd: isize) {}

    /// Records the most recently focused managed window key.
    fn record_focus_window(&self, _key: &str) {}

    /// Registers a managed window key -> HWND association for focus/window-tracking restoration.
    fn register_focus_window(&self, _key: &str, _hwnd: isize) {}

    /// Unregisters a managed window key -> HWND association upon release.
    fn unregister_focus_window(&self, _key: &str, _hwnd: isize) {}

    /// Requests an asynchronous Dock / WindowTracker refresh.
    fn request_tracker_refresh(&self, _reload_pinned: bool) {}

    /// Notifies Stage Manager that our own-app HWND became visible.
    fn notify_own_app_shown(&self, _hwnd: isize) {}

    /// Notifies Stage Manager that our own-app HWND closed/released.
    fn notify_own_app_closed(&self, _hwnd: isize) {}

    /// Optional shared window map so `shell-app` and `feat-sysmon` share the same live HWND table.
    fn shared_windows_map(&self) -> Option<MonitorWindows> {
        None
    }

    /// Registers the primary lazy `AppHandle<NanoMonitorState>` with the host shell if needed.
    fn register_primary_window_handle(&self, _handle: AppHandle<NanoMonitorState>) {}

    /// Picks the preferred existing `(hwnd, handle)` when multiple NanoMonitor windows are open.
    fn pick_existing_window(&self, windows: &MonitorWindows) -> Option<(isize, AppHandle<NanoMonitorState>)> {
        let map = windows.lock().unwrap_or_else(|e| e.into_inner());
        map.iter().next().map(|(&hwnd, h)| (hwnd, h.clone()))
    }

    /// Submits a non-UI background task onto a named worker thread or host thread pool.
    fn submit_background(&self, name: &str, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new().name(name.to_owned()).spawn(task);
    }
}

/// Default no-op [`SysmonHostBridge`] used in headless tests or detached [`crate::SysmonFeature`] mode.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadlessSysmonBridge;

impl SysmonHostBridge for HeadlessSysmonBridge {
    fn is_headless(&self) -> bool {
        true
    }
}

/// Extracts the underlying Win32 `HWND` (`isize`) from a Rune [`WindowHandle`].
pub fn extract_win32_hwnd(handle: &WindowHandle) -> Option<isize> {
    handle
        .with_raw_handle(|raw| match raw.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Brings an existing NanoMonitor window to the foreground, restoring it if minimized, or opens
/// a lazy Rune window when no live HWND exists.
pub fn present_window_handle<S: 'static>(handle: &AppHandle<S>, hwnd: isize) {
    if hwnd != 0 && shell_win32::is_live_window(hwnd) {
        let _ = shell_win32::restore_window_preserve_others(hwnd);
        handle.show();
        handle.focus();
        return;
    }
    handle.open();
    handle.show();
    handle.focus();
}

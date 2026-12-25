//! Host bridge contract decoupling `feat-search` from `shell-app`'s `ShellRuntime`,
//! plus lightweight HWND extraction, window presentation, and background MTA helpers.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use nano_config::NanoSearchPreferences;
use nano_i18n::UiLocale;
use rune::raw_window_handle::RawWindowHandle;
use rune::{App, AppHandle, WindowHandle, WindowOptions};
use shell_search::service::SearchEngine;

use crate::ui::NanoSearchState;

/// Host-side bridge decoupling `feat-search` from `shell-app`'s `ShellRuntime`.
///
/// Every method carries a safe no-op or standalone fallback default so headless unit tests and
/// minimal hosts can embed `feat-search` without implementing unrelated shell integrations.
pub trait SearchHostBridge: Send + Sync + 'static {
    /// Returns persisted NanoSearch preferences.
    fn search_preferences(&self) -> NanoSearchPreferences {
        NanoSearchPreferences::default()
    }

    /// Persists updated NanoSearch preferences when mutated by the feature host.
    fn update_search_preferences(&self, _prefs: &NanoSearchPreferences) {}

    /// Returns `true` when NanoFiles is enabled so directory hits can open/reveal inside it.
    fn is_files_enabled(&self) -> bool {
        false
    }

    /// Returns `true` when running inside a headless / `--snap` / test host.
    fn is_headless(&self) -> bool {
        false
    }

    /// Returns the active UI locale.
    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }

    /// Returns whether dark mode is currently active.
    fn effective_dark_theme(&self) -> bool {
        false
    }

    /// Returns whether Reduce Transparency accessibility mode is currently active.
    fn effective_reduce_transparency(&self) -> bool {
        false
    }

    /// Returns the primary display DPI scale factor.
    fn dpi_scale(&self) -> f32 {
        1.0
    }

    /// Applies platform standalone window preparation (icon, DWM borderless frame, resize subclass)
    /// when a native HWND mounts.
    fn prepare_window(&self, _hwnd: isize) {}

    /// Requests a WindowTracker / Dock refresh when our own-app HWND mounts or releases.
    fn request_tracker_refresh(&self, _reload_pinned: bool) {}

    /// Notifies Stage Manager that our own-app HWND became visible.
    fn notify_own_app_shown(&self, _hwnd: isize) {}

    /// Notifies Stage Manager that our own-app HWND closed/released.
    fn notify_own_app_closed(&self, _hwnd: isize) {}

    /// Opens `path` inside NanoFiles when enabled; returns `true` when handled.
    fn open_in_files(&self, _path: PathBuf) -> bool {
        false
    }

    /// Reveals `select` inside `dir` in NanoFiles (non-blocking UI handoff); returns `true` when
    /// handled so `feat-search` skips the Explorer fallback.
    fn reveal_in_files(&self, _dir: PathBuf, _select: Option<PathBuf>) -> bool {
        false
    }

    /// Opens the unified NanoDock Settings window directly to the NanoSearch General page.
    fn open_search_settings(&self) {}

    /// Refreshes the unified Settings window when search service or index telemetry changes.
    fn refresh_settings_window(&self) {}

    /// Registers the Rune [`AppHandle`] for the standalone NanoSearch window with the host.
    fn register_search_window(&self, _handle: AppHandle<NanoSearchState>) {}

    /// Brings the NanoSearch window to the foreground, restoring it if minimized or opening it if
    /// lazily closed.
    fn present_window(&self, handle: &AppHandle<NanoSearchState>, hwnd: isize) {
        present_window_handle(handle, hwnd);
    }

    /// Attaches an optional custom compositor (e.g. `macos_optical::OpticalCompositor`) to the
    /// Rune [`App`] before constructing the `WindowSpec`.
    fn attach_compositor(&self, app: App<NanoSearchState>) -> App<NanoSearchState> {
        app
    }

    /// Builds [`WindowOptions`] for the standalone `"search"` window.
    fn window_options(
        &self,
        logical: (f32, f32),
        minimum: (f32, f32),
        visible: bool,
    ) -> WindowOptions {
        let scale = self.dpi_scale().max(0.5);
        let size = (
            (logical.0 * scale).round() as u32,
            (logical.1 * scale).round() as u32,
        );
        let mut opts = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .always_on_top(false)
            .resizable(true)
            .min_size(minimum)
            .visible(visible)
            .windows(|w| {
                w.tool_window(false)
                    .skip_taskbar(false)
                    .no_activate(false)
                    .composition_topmost(false)
                    .undecorated_shadow(false)
            });
        opts.physical_size = (!self.is_headless()).then_some(size);
        opts
    }

    /// Optional shared `SearchEngine` `OnceLock` slot provided by the host so external consumers
    /// can observe the same live engine instance during gradual migration.
    fn shared_engine_slot(&self) -> Option<Arc<OnceLock<Arc<SearchEngine>>>> {
        None
    }

    /// Optional shared atomic flag controlling NanoFiles instant search acceleration.
    fn accelerate_files_flag(&self) -> Option<Arc<AtomicBool>> {
        None
    }

    /// Notifies the host after initial indexing setup has completed.
    fn notify_search_ready(&self) {}

    /// Dispatches a non-UI background task onto the host's MTA thread pool.
    fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("nanosearch-bg".into())
            .spawn(task);
    }
}

/// Zero-dependency headless [`SearchHostBridge`] used by unit tests and offline embedding.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeadlessSearchHostBridge;

impl SearchHostBridge for HeadlessSearchHostBridge {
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

/// Brings an existing NanoSearch window to the foreground, restoring it if minimized, or opens a
/// new lazy Rune window when no live HWND exists.
pub fn present_window_handle<S: 'static>(handle: &AppHandle<S>, hwnd: isize) {
    if hwnd != 0 && shell_win32::is_live_window(hwnd) {
        let _ = shell_win32::restore_window_preserve_others(hwnd);
        handle.show();
        return;
    }
    handle.open();
    handle.show();
}

/// Submits a background non-UI task via the host bridge's MTA pool.
pub fn submit_mta<F>(bridge: &Arc<dyn SearchHostBridge>, task: F)
where
    F: FnOnce() + Send + 'static,
{
    bridge.submit_background(Box::new(task));
}

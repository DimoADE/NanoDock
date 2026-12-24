//! Orthogonal host bridge trait decoupling `feat-archive` from `shell-app`'s `ShellRuntime`.

use std::path::PathBuf;

use nano_config::NanoArchivePreferences;
use nano_i18n::UiLocale;
use rune::App;

use crate::ui::{CompressWizardWindowState, NanoArchiveState, ProgressHudState};

/// Physical display placement metrics supplied by the host shell for window positioning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArchiveHostDisplayMetrics {
    pub monitor_origin: (i32, i32),
    pub monitor_size_px: (u32, u32),
    pub scale: f32,
}

impl Default for ArchiveHostDisplayMetrics {
    fn default() -> Self {
        Self {
            monitor_origin: (0, 0),
            monitor_size_px: (1920, 1080),
            scale: 1.0,
        }
    }
}

/// Host capability bridge implemented by `shell-app` (or standalone/test harnesses) to integrate
/// NanoArchive windows with shell preferences, appearance, NanoFiles, Settings, and window
/// tracking without creating any upward dependency on `shell-app`.
pub trait ArchiveHostBridge: Send + Sync + 'static {
    /// Returns a snapshot of persisted [`NanoArchivePreferences`].
    fn archive_preferences(&self) -> NanoArchivePreferences;

    /// Persists or broadcasts updated [`NanoArchivePreferences`] changed inside NanoArchive UI.
    fn save_archive_preferences(&self, prefs: &NanoArchivePreferences) {
        let _ = prefs;
    }

    /// Returns the active UI locale.
    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }

    /// Returns whether dark mode is currently effective.
    fn effective_dark_theme(&self) -> bool {
        false
    }

    /// Returns whether Reduce Transparency is currently effective.
    fn effective_reduce_transparency(&self) -> bool {
        false
    }

    /// Returns whether edge-to-edge tiled sidebar presentation is enabled.
    fn tiled_sidebar(&self) -> bool {
        false
    }

    /// Returns `true` when running in headless snapshot / CLI verification mode.
    fn is_headless(&self) -> bool {
        false
    }

    /// Returns the active display origin, physical pixel size, and scale factor.
    fn display_metrics(&self) -> ArchiveHostDisplayMetrics {
        ArchiveHostDisplayMetrics::default()
    }

    /// Attempts to open `dir` in NanoFiles when enabled.
    ///
    /// Returns `true` when handled by NanoFiles, or `false` to fall back to OS Shell open.
    fn open_folder_in_nanofiles(&self, dir: PathBuf) -> bool {
        let _ = dir;
        false
    }

    /// Opens the NanoArchive settings page in the host Settings window.
    fn open_archive_settings(&self) {}

    /// Requests an asynchronous Dock / WindowTracker refresh.
    fn request_tracker_refresh(&self, reload_pinned: bool) {
        let _ = reload_pinned;
    }

    /// Notifies Stage Manager that an owned NanoArchive top-level HWND became visible.
    fn notify_own_app_shown(&self, hwnd: isize) {
        let _ = hwnd;
    }

    /// Notifies Stage Manager that an owned NanoArchive top-level HWND was closed/released.
    fn notify_own_app_closed(&self, hwnd: isize) {
        let _ = hwnd;
    }

    /// Registers an auxiliary overlay HWND (such as the Silent Operation HUD) as shell-owned.
    fn register_own_hwnd(&self, hwnd: isize) {
        let _ = hwnd;
    }

    /// Unregisters a previously registered auxiliary overlay HWND.
    fn unregister_own_hwnd(&self, hwnd: isize) {
        let _ = hwnd;
    }

    /// Allows the host to attach a custom Rune compositor (e.g. `OpticalCompositor`) onto the
    /// primary `"archive"` Rune app.
    fn attach_archive_compositor(&self, app: App<NanoArchiveState>) -> App<NanoArchiveState> {
        app
    }

    /// Allows the host to attach a custom Rune compositor onto the `"archive_wizard"` Rune app.
    fn attach_wizard_compositor(
        &self,
        app: App<CompressWizardWindowState>,
    ) -> App<CompressWizardWindowState> {
        app
    }

    /// Allows the host to attach a custom Rune compositor onto the `"archive_hud"` Rune app.
    fn attach_hud_compositor(&self, app: App<ProgressHudState>) -> App<ProgressHudState> {
        app
    }

    /// Allows the host to apply its shared borderless standalone window preparation (DWM border
    /// suppression + resize subclass). Returns `true` if handled, or `false` to run `feat-archive`'s
    /// self-contained borderless resize setup.
    fn prepare_standalone_window(&self, hwnd: isize) -> bool {
        let _ = hwnd;
        false
    }
}

//! Orthogonal host bridge decoupling Layer 3 `feat-capture` completely from `shell-app`'s
//! `ShellRuntime` and hardcoded Dock/Island/MenuBar/Widget window handles.

use std::path::PathBuf;

use nano_config::NanoShotPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{AppCommand, WindowSurfaceKind};
use rune::{App, AppHandle};
use shell_ui::{GlobalSurfaceStyle, RgbaImage};

use crate::feature::CAPTURE_SETTINGS_PAGE_GENERAL;
use crate::ui::{
    ShotHistoryState, ShotOverlayState, ShotPinState, ShotRecordHudState, ShotRecordState,
    ShotStitchState, ShotStitchToolbarState,
};

/// Host-managed live desktop backdrop lens capture handle for the floating History rail.
///
/// Decouples `feat-capture` from `shell-app`'s D3D11 backdrop capture implementation while still
/// allowing Liquid Glass live refraction when running inside the full desktop shell.
pub trait HistoryBackdropHandle: Send {
    /// Synchronizes lens capture geometry and visibility for `hwnd`.
    fn sync_with_lens(
        &mut self,
        hwnd: isize,
        origin_px: (i32, i32),
        size_px: (i32, i32),
        lens_rect: Option<[i32; 4]>,
        active: bool,
        allow_screenshots: bool,
    );

    /// Stops live desktop capture and releases D3D11/DXGI resources.
    fn stop(&mut self);
}

/// Snapshot of shell appearance and material tokens read by NanoShot host windows.
#[derive(Clone, Copy, Debug)]
pub struct CaptureSurfaceAppearance {
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub locale: UiLocale,
    pub surface_style: GlobalSurfaceStyle,
    pub allow_screenshots: bool,
}

impl Default for CaptureSurfaceAppearance {
    fn default() -> Self {
        Self {
            dark: true,
            reduce_transparency: false,
            reduce_motion: false,
            locale: UiLocale::ZhCn,
            surface_style: GlobalSurfaceStyle::from_flags(false, false, 25),
            allow_screenshots: true,
        }
    }
}

/// Snapshot of Dock geometry used to dock the floating right-edge History rail cleanly above Dock.
#[derive(Clone, Copy, Debug)]
pub struct CaptureDockInsets {
    pub auto_hide: bool,
    pub active_dock_monitor: isize,
    pub dock_icon_size_dip: u32,
}

impl Default for CaptureDockInsets {
    fn default() -> Self {
        Self {
            auto_hide: false,
            active_dock_monitor: 0,
            dock_icon_size_dip: 48,
        }
    }
}

/// Completion notification payload published by NanoShot after copy, save, or recording finishes.
#[derive(Clone, Debug)]
pub struct CaptureToastPayload {
    pub id: u32,
    pub aumid: &'static str,
    pub tag: &'static str,
    pub app_name: &'static str,
    pub title: String,
    pub body: String,
    pub icon_rgba: Option<RgbaImage>,
    pub lifetime_secs: f32,
}

/// Orthogonal host bridge decoupling Layer 3 `feat-capture` completely from `ShellRuntime`.
///
/// Every method provides a safe headless/default implementation so `feat-capture` compiles and
/// executes unit and contract tests in complete isolation from `shell-app`.
pub trait CaptureHostBridge: Send + Sync + 'static {
    /// Returns the current persisted [`NanoShotPreferences`].
    fn shot_preferences(&self) -> NanoShotPreferences {
        NanoShotPreferences::default()
    }

    /// Persists an updated region-recording save directory selected from the recorder capsule.
    fn update_record_save_directory(&self, _dir: PathBuf) {}

    /// Returns the active appearance, theme polarity, locale, and global material style.
    fn appearance(&self) -> CaptureSurfaceAppearance {
        CaptureSurfaceAppearance::default()
    }

    /// Returns current Dock geometry used for History rail bottom clearance.
    fn dock_insets(&self) -> CaptureDockInsets {
        CaptureDockInsets::default()
    }

    /// Returns `true` when running headless (e.g. automated tests or offscreen snapshots).
    fn is_headless(&self) -> bool {
        false
    }

    /// Returns `true` when Do Not Disturb / Focus mode is currently active.
    fn is_do_not_disturb(&self) -> bool {
        false
    }

    /// Emits a strongly-typed Layer 2 [`AppCommand`] onto the host command bus.
    ///
    /// Capture lifecycle transitions emit [`AppCommand::ScreenshotYield`] so always-on-top shell
    /// surfaces (Dock, Island, MenuBar, Desktop Widgets, Stage Manager) yield cleanly without
    /// `feat-capture` ever coupling to their window handles directly.
    fn emit_command(&self, _cmd: AppCommand) {}

    /// Optionally hides or restores visible shell overlays during pixel capture when
    /// `prefs.hide_shell_during_capture` is enabled.
    ///
    /// Returns `true` when at least one shell surface was hidden (signaling the capture worker to
    /// wait one DWM frame before grabbing screen pixels).
    fn set_shell_overlays_hidden_for_capture(&self, _hidden: bool) -> bool {
        false
    }

    /// Acquires a single-flight capture guard covering the gap between hiding shell chrome and
    /// presenting the frozen overlay. Returning `None` rejects overlapping duplicate triggers.
    fn begin_pending_capture(&self) -> Option<Box<dyn Send + Sync>> {
        Some(Box::new(()))
    }

    /// Registers a native NanoShot `HWND` with the host's own-window set (excluded from snapping).
    fn register_own_hwnd(&self, _hwnd: isize) {}

    /// Unregisters a destroyed NanoShot `HWND` from the host's own-window set.
    fn unregister_own_hwnd(&self, _hwnd: isize) {}

    /// Returns all currently registered host + feature `HWND`s excluded from window auto-snap.
    fn own_hwnds(&self) -> Vec<isize> {
        Vec::new()
    }

    /// Publishes a localized Liquid Glass completion toast banner via the host shell.
    fn publish_toast(&self, _payload: CaptureToastPayload) {}

    /// Opens the unified Settings window focused on NanoShot preferences.
    fn open_shot_settings(&self) {
        self.emit_command(AppCommand::OpenWindow(WindowSurfaceKind::Settings {
            page: Some(CAPTURE_SETTINGS_PAGE_GENERAL.to_owned()),
        }));
    }

    /// Attempts to reveal `select` inside `dir` using the shell's built-in file manager.
    /// Returns `true` when handled; callers fall back to Windows Explorer otherwise.
    fn reveal_in_files(&self, _dir: PathBuf, _select: Option<PathBuf>) -> bool {
        false
    }

    /// Opens a native Save As file dialog for scroll-stitch export.
    fn pick_save_file(
        &self,
        _initial_dir: Option<PathBuf>,
        _default_name: &str,
        _image_format: u32,
    ) -> Option<PathBuf> {
        None
    }

    /// Opens a native directory picker for region screen recording output.
    fn pick_record_directory(&self, _initial_dir: Option<PathBuf>) -> Option<PathBuf> {
        None
    }

    /// Dispatches a background task onto the host's MTA worker pool (defaults to a lightweight
    /// background thread when no OS pool is attached).
    fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("feat-capture-bg".into())
            .spawn(task);
    }

    /// Attaches an optical compositor to the fullscreen capture/annotation overlay app.
    fn attach_overlay_compositor(&self, app: App<ShotOverlayState>) -> App<ShotOverlayState> {
        app
    }

    /// Attaches an optical compositor to a floating pinned screenshot window app.
    fn attach_pin_compositor(&self, app: App<ShotPinState>) -> App<ShotPinState> {
        app
    }

    /// Attaches an optical compositor and optional live desktop lens capture handle to the
    /// floating right-docked History rail app.
    fn attach_history_compositor(
        &self,
        app: App<ShotHistoryState>,
        _wake_handle: AppHandle<ShotHistoryState>,
    ) -> (App<ShotHistoryState>, Option<Box<dyn HistoryBackdropHandle>>) {
        (app, None)
    }

    /// Attaches an optical compositor to the fullscreen scroll-stitching overlay app.
    fn attach_stitch_compositor(&self, app: App<ShotStitchState>) -> App<ShotStitchState> {
        app
    }

    /// Attaches an optical compositor to the floating scroll-stitching toolbar app.
    fn attach_stitch_toolbar_compositor(
        &self,
        app: App<ShotStitchToolbarState>,
    ) -> App<ShotStitchToolbarState> {
        app
    }

    /// Attaches an optical compositor to the floating region-recorder control bar app.
    fn attach_record_compositor(&self, app: App<ShotRecordState>) -> App<ShotRecordState> {
        app
    }

    /// Attaches an optical compositor to the click-through Key/Mouse recording HUD app.
    fn attach_record_hud_compositor(
        &self,
        app: App<ShotRecordHudState>,
    ) -> App<ShotRecordHudState> {
        app
    }
}

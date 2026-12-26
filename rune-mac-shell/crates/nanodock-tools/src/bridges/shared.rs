//! Shared environment, settings persistence, sibling tool spawning, and Rune lifecycle gate for
//! standalone `nanodock-tools` hosts.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use nano_config::{
    NanoAppManagerPreferences, NanoArchivePreferences, NanoFilesPreferences,
    NanoMonitorPreferences, NanoSearchPreferences, NanoShotPreferences, NanoWindowOpenBehavior,
};
use nano_i18n::UiLocale;
use nano_shell_api::{OutOfProcessToolKind, ToolLaunchRequest};
use rune::{AnyWindowSpec, App, AppHandle, AppSpec, WindowOptions, WindowSpec};
use shell_ui::GlobalSurfaceStyle;
use shell_win32::dock_store::GlassStyle;
use shell_win32::{ShellSettings, ShellSettingsStore, SystemLocale, detect_system_locale};

use crate::standalone_window::{DisplayMetrics, window_options};

/// Shared runtime environment loaded once per `nanodock-tools` process and queried by tool bridges.
pub(crate) struct StandaloneToolEnv {
    store: Mutex<ShellSettingsStore>,
    dark_override: Option<bool>,
    reduce_transparency_override: Option<bool>,
    locale_override: Option<UiLocale>,
    parent_pid: Option<u32>,
    session_tag: Option<String>,
    display: DisplayMetrics,
}

impl StandaloneToolEnv {
    /// Loads persisted NanoDock settings from disk and layers CLI overrides from `req`.
    #[must_use]
    pub(crate) fn load(req: &ToolLaunchRequest) -> Arc<Self> {
        let store = ShellSettingsStore::load_or_default();
        let display = DisplayMetrics::query_primary();
        Arc::new(Self::from_store_and_request(store, req, display))
    }

    #[must_use]
    pub(crate) fn from_store_and_request(
        store: ShellSettingsStore,
        req: &ToolLaunchRequest,
        display: DisplayMetrics,
    ) -> Self {
        let locale_override = req
            .locale
            .as_deref()
            .and_then(UiLocale::from_code);
        Self {
            store: Mutex::new(store),
            dark_override: req.dark_theme,
            reduce_transparency_override: req.reduce_transparency,
            locale_override,
            parent_pid: req.parent_pid,
            session_tag: req.session_tag.clone(),
            display,
        }
    }

    /// Reads a cloned snapshot of persisted [`ShellSettings`].
    #[must_use]
    pub(crate) fn settings_snapshot(&self) -> ShellSettings {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .clone()
    }

    /// Atomically mutates and persists [`ShellSettings`] to disk, returning `(saved, changed)`.
    pub(crate) fn commit_settings<F>(&self, mutate: F) -> Result<(ShellSettings, bool), String>
    where
        F: FnOnce(&mut ShellSettings),
    {
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.settings().clone();
        mutate(guard.settings_mut());
        let after = guard.settings().clone();
        let changed = after != before;
        if changed {
            guard.save_now().map_err(|e| format!("save settings failed: {e}"))?;
        }
        Ok((after, changed))
    }

    #[must_use]
    pub(crate) fn files_preferences(&self) -> NanoFilesPreferences {
        let mut prefs = self.settings_snapshot().preferences.files;
        prefs.normalize();
        prefs
    }

    #[must_use]
    pub(crate) fn archive_preferences(&self) -> NanoArchivePreferences {
        let mut prefs = self.settings_snapshot().preferences.archive;
        prefs.normalize();
        prefs
    }

    #[must_use]
    pub(crate) fn monitor_preferences(&self) -> NanoMonitorPreferences {
        let mut prefs = self.settings_snapshot().preferences.nano_monitor;
        prefs.normalize();
        prefs
    }

    #[must_use]
    pub(crate) fn appmgr_preferences(&self) -> NanoAppManagerPreferences {
        let mut prefs = self.settings_snapshot().preferences.app_manager;
        prefs.normalize();
        prefs
    }

    #[must_use]
    pub(crate) fn search_preferences(&self) -> NanoSearchPreferences {
        let mut prefs = self.settings_snapshot().preferences.search;
        prefs.normalize();
        prefs
    }

    #[must_use]
    pub(crate) fn shot_preferences(&self) -> NanoShotPreferences {
        let mut prefs = self.settings_snapshot().preferences.shot;
        prefs.normalize();
        prefs
    }

    #[must_use]
    pub(crate) fn nano_window_open_behavior(&self) -> NanoWindowOpenBehavior {
        self.settings_snapshot()
            .preferences
            .nano_window_open_behavior
    }

    #[must_use]
    pub(crate) fn locale(&self) -> UiLocale {
        if let Some(loc) = self.locale_override {
            return loc;
        }
        let cfg_lang = self.settings_snapshot().language;
        UiLocale::from_code(&cfg_lang)
            .unwrap_or_else(|| system_to_ui_locale(detect_system_locale()))
    }

    #[must_use]
    pub(crate) fn effective_dark_theme(&self) -> bool {
        if let Some(dark) = self.dark_override {
            return dark;
        }
        match self.settings_snapshot().preferences.theme {
            1 => false,
            2 => true,
            _ => !shell_win32::read_apps_use_light_theme(),
        }
    }

    #[must_use]
    pub(crate) fn effective_reduce_transparency(&self) -> bool {
        if let Some(rt) = self.reduce_transparency_override {
            return rt;
        }
        shell_win32::query_system_reduce_transparency()
    }

    #[must_use]
    pub(crate) fn effective_reduce_motion(&self) -> bool {
        !self.settings_snapshot().preferences.animations
    }

    #[must_use]
    pub(crate) fn tiled_sidebar(&self) -> bool {
        self.settings_snapshot().preferences.tiled_sidebar
    }

    #[must_use]
    pub(crate) fn font_id(&self) -> u32 {
        self.settings_snapshot().preferences.font
    }

    #[must_use]
    pub(crate) fn renderer_pref(&self) -> u32 {
        self.settings_snapshot().preferences.renderer
    }

    #[must_use]
    pub(crate) fn surface_style_and_screenshots(&self) -> (GlobalSurfaceStyle, bool) {
        let s = self.settings_snapshot();
        let style = GlobalSurfaceStyle::from_flags(
            s.preferences.frosted,
            s.glass_style == GlassStyle::Tinted,
            s.preferences.effective_dock_blur(),
        );
        (style, s.dock_allow_screenshots)
    }

    #[must_use]
    pub(crate) fn display_metrics(&self) -> DisplayMetrics {
        self.display
    }

    #[must_use]
    pub(crate) fn dpi_scale(&self) -> f32 {
        self.display.scale.max(0.5)
    }

    #[must_use]
    pub(crate) fn window_options(
        &self,
        logical: (f32, f32),
        minimum: (f32, f32),
        visible: bool,
        cascade: usize,
    ) -> WindowOptions {
        window_options(self.display, logical, minimum, visible, cascade)
    }

    /// Spawns a sibling tool via `nanodock-tools.exe`, inheriting session/theme/locale context.
    pub(crate) fn spawn_sibling_tool(&self, mut req: ToolLaunchRequest) -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        if req.parent_pid.is_none() {
            req.parent_pid = self.parent_pid;
        }
        if req.session_tag.is_none() {
            req.session_tag = self.session_tag.clone();
        }
        if req.dark_theme.is_none() {
            req.dark_theme = self.dark_override;
        }
        if req.reduce_transparency.is_none() {
            req.reduce_transparency = self.reduce_transparency_override;
        }
        if req.locale.is_none() {
            req.locale = self.locale_override.map(|l| l.code().to_owned());
        }
        Command::new(exe).args(req.to_cli_args()).spawn().is_ok()
    }

    /// Convenience helper for opening a directory in a sibling NanoFiles process when enabled.
    pub(crate) fn open_dir_in_sibling_files(&self, dir: PathBuf) -> bool {
        if !self.files_preferences().enabled {
            return false;
        }
        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Files);
        req.initial_path = Some(dir.to_string_lossy().into_owned());
        self.spawn_sibling_tool(req)
    }
}

#[must_use]
pub(crate) const fn system_to_ui_locale(locale: SystemLocale) -> UiLocale {
    match locale {
        SystemLocale::ZhCn => UiLocale::ZhCn,
        SystemLocale::ZhTw => UiLocale::ZhTw,
        SystemLocale::ZhHk => UiLocale::ZhHk,
        SystemLocale::EnUs => UiLocale::EnUs,
    }
}

/// Coordinates Rune STA UI-thread task dispatch and clean process exit when all tool windows close.
pub(crate) struct ToolLifecycleGate {
    open_hwnds: Mutex<HashSet<isize>>,
    ever_opened: AtomicBool,
    generation: AtomicU64,
    close_grace_ms: u64,
    anchor: OnceLock<AppHandle<()>>,
}

impl ToolLifecycleGate {
    #[must_use]
    pub(crate) fn new(close_grace_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            open_hwnds: Mutex::new(HashSet::new()),
            ever_opened: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            close_grace_ms,
            anchor: OnceLock::new(),
        })
    }

    /// Builds a zero-window `.windowless().keep_running()` anchor app providing STA UI dispatch
    /// and deterministic `quit()` control for this tool process.
    #[must_use]
    pub(crate) fn build_anchor_spec(&self) -> AnyWindowSpec {
        let spec = AppSpec::new("nanodock-tools-anchor", (1.0, 1.0), || (), |_, _| {
            rune::el::row()
        });
        let app = App::new(spec).windowless().keep_running();
        let _ = self.anchor.set(app.handle());
        WindowSpec::from_app("nanodock-tools-anchor", app).boxed()
    }

    /// Runs `task` on Rune's STA UI event loop via the windowless anchor handle.
    pub(crate) fn dispatch_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        if let Some(anchor) = OnceLock::get(&self.anchor) {
            let slot = Mutex::new(Some(task));
            anchor.update_if(move |_, _| {
                if let Ok(mut guard) = slot.lock()
                    && let Some(run) = guard.take()
                {
                    run();
                }
                false
            });
        } else {
            task();
        }
    }

    /// Records a newly opened/shown native tool window HWND.
    pub(crate) fn on_window_opened(&self, hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.ever_opened.store(true, Ordering::Release);
        self.open_hwnds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(hwnd);
    }

    /// Records a closed/released native tool window HWND, quitting the Rune loop once all
    /// windows have closed (after an optional grace window for overlay-to-pin/HUD handoffs).
    pub(crate) fn on_window_closed(self: &Arc<Self>, hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        let empty = {
            let mut guard = self.open_hwnds.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(&hwnd);
            guard.is_empty()
        };
        if !empty || !self.ever_opened.load(Ordering::Acquire) {
            return;
        }
        if self.close_grace_ms == 0 {
            self.quit();
            return;
        }
        let close_gen = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let grace = Duration::from_millis(self.close_grace_ms);
        let gate = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("nanodock-tools-exit-grace".to_owned())
            .spawn(move || {
                std::thread::sleep(grace);
                if gate.generation.load(Ordering::Acquire) != close_gen {
                    return;
                }
                let still_empty = gate
                    .open_hwnds
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty();
                if still_empty {
                    gate.quit();
                }
            });
    }

    /// Signals that an incoming activation arrived so any pending close-grace exit is cancelled.
    pub(crate) fn note_activation(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Returns `true` if at least one native tool window has opened in this process.
    #[must_use]
    pub(crate) fn ever_opened(&self) -> bool {
        self.ever_opened.load(Ordering::Acquire)
    }

    /// Requests immediate clean termination of Rune's event loop.
    pub(crate) fn quit(&self) {
        if let Some(anchor) = OnceLock::get(&self.anchor) {
            anchor.quit();
        }
    }
}

/// Spawns a lightweight background pump forwarding named-pipe activations to `on_activate`.
pub(crate) fn spawn_activation_pump<F>(
    rx: Receiver<ToolLaunchRequest>,
    gate: Arc<ToolLifecycleGate>,
    on_activate: F,
) where
    F: Fn(ToolLaunchRequest) + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("nanodock-tools-activate".to_owned())
        .spawn(move || {
            while let Ok(req) = rx.recv() {
                gate.note_activation();
                on_activate(req);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_honors_theme_transparency_and_locale_overrides() {
        let tmp = std::env::temp_dir().join(format!(
            "nanodock-tools-env-test-{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let mut store = ShellSettingsStore::load_or_default_at(tmp.clone());
        store.settings_mut().language = "en-US".to_owned();
        store.settings_mut().preferences.theme = 1; // Light
        store.save_now().expect("save test settings");

        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Files);
        req.dark_theme = Some(true);
        req.reduce_transparency = Some(true);
        req.locale = Some("zh-CN".to_owned());

        let metrics = DisplayMetrics {
            monitor_origin: (0, 0),
            monitor_size_px: (1920, 1080),
            scale: 1.5,
        };
        let env = StandaloneToolEnv::from_store_and_request(store, &req, metrics);
        assert!(env.effective_dark_theme());
        assert!(env.effective_reduce_transparency());
        assert_eq!(env.locale(), UiLocale::ZhCn);
        assert!((env.dpi_scale() - 1.5).abs() < f32::EPSILON);

        let store2 = ShellSettingsStore::load_or_default_at(tmp.clone());
        let plain_req = ToolLaunchRequest::new(OutOfProcessToolKind::Sysmon);
        let env2 = StandaloneToolEnv::from_store_and_request(store2, &plain_req, metrics);
        assert_eq!(env2.locale(), UiLocale::EnUs);
        assert!(!env2.effective_dark_theme());
        let _ = std::fs::remove_file(&tmp);
    }
}

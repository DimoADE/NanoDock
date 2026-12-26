//! Standalone `FilesHostBridge` adapter and Rune runner for NanoFiles (`--tool=files`).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use feat_files::{
    FilesHostBridge, FilesHostHandle, FilesWindowBuildOptions, NanoFilesState,
    TARGET_ARCHIVE_FEATURE_ID, build_files_window, present_window_handle,
};
use nano_config::{NanoFilesPreferences, NanoWindowOpenBehavior};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, FeatureError, OutOfProcessToolKind, ToolLaunchRequest, WindowSurfaceKind,
};
use rune::{App, AppHandle, RunOptions, WindowOptions};

use crate::standalone_window;

use super::shared::{StandaloneToolEnv, ToolLifecycleGate, spawn_activation_pump};

struct StandaloneFilesBridge {
    env: Arc<StandaloneToolEnv>,
    lifecycle: Arc<ToolLifecycleGate>,
    visits: Mutex<Option<Vec<String>>>,
}

impl FilesHostBridge for StandaloneFilesBridge {
    fn files_preferences(&self) -> NanoFilesPreferences {
        self.env.files_preferences()
    }

    fn archive_enabled(&self) -> bool {
        self.env.archive_preferences().enabled
    }

    fn archive_double_click_opens_app(&self) -> bool {
        let prefs = self.env.archive_preferences();
        prefs.enabled && prefs.nanofiles_double_click_mode == 1
    }

    fn nano_window_open_behavior(&self) -> NanoWindowOpenBehavior {
        self.env.nano_window_open_behavior()
    }

    fn commit_files_preferences(
        &self,
        mutate: Box<dyn FnOnce(&mut NanoFilesPreferences) + Send>,
    ) -> Result<(NanoFilesPreferences, bool), String> {
        let (saved, changed) = self.env.commit_settings(|cfg| {
            mutate(&mut cfg.preferences.files);
            cfg.preferences.files.normalize();
        })?;
        Ok((saved.preferences.files, changed))
    }

    fn locale(&self) -> UiLocale {
        self.env.locale()
    }

    fn effective_dark_theme(&self) -> bool {
        self.env.effective_dark_theme()
    }

    fn effective_reduce_transparency(&self) -> bool {
        self.env.effective_reduce_transparency()
    }

    fn tiled_sidebar(&self) -> bool {
        self.env.tiled_sidebar()
    }

    fn dpi_scale(&self) -> f32 {
        self.env.dpi_scale()
    }

    fn load_or_init_visits(&self, fallback: &[String]) -> Vec<String> {
        self.visits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(|| fallback.to_vec())
            .clone()
    }

    fn record_visit(&self, path: String) -> Vec<String> {
        let mut guard = self.visits.lock().unwrap_or_else(|e| e.into_inner());
        let history = guard.get_or_insert_default();
        history.insert(0, path);
        history.truncate(64);
        history.clone()
    }

    fn snapshot_visits(&self) -> Option<Vec<String>> {
        self.visits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn window_options(
        &self,
        logical: (f32, f32),
        minimum: (f32, f32),
        visible: bool,
        cascade: usize,
    ) -> WindowOptions {
        self.env.window_options(logical, minimum, visible, cascade)
    }

    fn attach_compositor(&self, app: App<NanoFilesState>) -> App<NanoFilesState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn prepare_window(&self, hwnd: isize) {
        standalone_window::prepare_window(hwnd);
    }

    fn present_window(&self, handle: &AppHandle<NanoFilesState>, hwnd: isize) {
        present_window_handle(handle, hwnd);
    }

    fn dispatch_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        self.lifecycle.dispatch_on_ui_thread(task);
    }

    fn notify_own_app_shown(&self, hwnd: isize) {
        self.lifecycle.on_window_opened(hwnd);
    }

    fn notify_own_app_join_active_stage(&self, hwnd: isize) {
        self.lifecycle.on_window_opened(hwnd);
    }

    fn notify_own_app_closed(&self, hwnd: isize) {
        self.lifecycle.on_window_closed(hwnd);
    }

    fn emit_command(&self, cmd: AppCommand) -> Result<(), FeatureError> {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::Archive { path }) => {
                let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Archive);
                req.initial_path = path;
                let _ = self.env.spawn_sibling_tool(req);
                Ok(())
            }
            AppCommand::Custom {
                feature,
                verb,
                payload,
            } if feature == TARGET_ARCHIVE_FEATURE_ID => {
                let v: serde_json::Value = serde_json::from_str(&payload).unwrap_or_default();
                let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Archive);
                if let Some(archive) = v.get("archive").and_then(|s| s.as_str()) {
                    req.initial_path = Some(archive.to_owned());
                } else if verb == "compress"
                    && let Some(first) = v
                        .get("sources")
                        .and_then(|a| a.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|s| s.as_str())
                {
                    req.initial_path = Some(first.to_owned());
                }
                let _ = self.env.spawn_sibling_tool(req);
                Ok(())
            }
            AppCommand::Notify { title, body, .. } => {
                if !body.is_empty() {
                    shell_win32::log_warn(format!("[NanoFiles] {title}: {body}"));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

pub(crate) fn run(
    env: Arc<StandaloneToolEnv>,
    req: ToolLaunchRequest,
    rx: Receiver<ToolLaunchRequest>,
) -> i32 {
    let lifecycle = ToolLifecycleGate::new(50);
    let bridge: Arc<dyn FilesHostBridge> = Arc::new(StandaloneFilesBridge {
        env: Arc::clone(&env),
        lifecycle: Arc::clone(&lifecycle),
        visits: Mutex::new(None),
    });

    let initial_theme = (
        env.effective_dark_theme(),
        env.effective_reduce_transparency(),
    );
    let initial_path = req.initial_path.map(PathBuf::from);
    let host_slot: Arc<Mutex<Option<FilesHostHandle>>> = Arc::new(Mutex::new(None));
    let host_for_factory = Arc::clone(&host_slot);
    let gate_for_factory = Arc::clone(&lifecycle);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let anchor = gate_for_factory.build_anchor_spec();
            let (files_spec, host) = build_files_window(
                bridge,
                FilesWindowBuildOptions {
                    initially_visible: false,
                    initial_theme,
                    headless: false,
                    initial_scene: None,
                },
            );

            host.open_files(initial_path);

            let host_for_ipc = host.clone();
            spawn_activation_pump(rx, Arc::clone(&gate_for_factory), move |next| {
                host_for_ipc.open_files(next.initial_path.map(PathBuf::from));
            });

            if let Ok(mut slot) = host_for_factory.lock() {
                *slot = Some(host);
            }
            vec![anchor, files_spec]
        },
    );

    if let Ok(mut slot) = host_slot.lock()
        && let Some(host) = slot.take()
    {
        host.shutdown();
    }

    match run_res {
        Ok(()) => 0,
        Err(err) => {
            shell_win32::log_warn(format!("[nanodock-tools:files] runtime error: {err}"));
            1
        }
    }
}

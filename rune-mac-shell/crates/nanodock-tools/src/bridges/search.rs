//! Standalone `SearchHostBridge` adapter and Rune runner for NanoSearch (`--tool=search`).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use feat_search::{
    NanoSearchState, SearchHostBridge, SearchHostHandle, build_search_window, present_window_handle,
};
use nano_config::NanoSearchPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::ToolLaunchRequest;
use rune::{App, AppHandle, RunOptions, WindowOptions};

use crate::standalone_window;

use super::shared::{StandaloneToolEnv, ToolLifecycleGate, spawn_activation_pump};

struct StandaloneSearchBridge {
    env: Arc<StandaloneToolEnv>,
    lifecycle: Arc<ToolLifecycleGate>,
}

impl SearchHostBridge for StandaloneSearchBridge {
    fn search_preferences(&self) -> NanoSearchPreferences {
        self.env.search_preferences()
    }

    fn update_search_preferences(&self, prefs: &NanoSearchPreferences) {
        let updated = prefs.clone();
        if let Err(err) = self.env.commit_settings(|cfg| {
            cfg.preferences.search = updated;
            cfg.preferences.search.normalize();
        }) {
            shell_win32::log_warn(format!("[nanodock-tools:search] {err}"));
        }
    }

    fn is_files_enabled(&self) -> bool {
        self.env.files_preferences().enabled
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

    fn dpi_scale(&self) -> f32 {
        self.env.dpi_scale()
    }

    fn prepare_window(&self, hwnd: isize) {
        standalone_window::prepare_window(hwnd);
    }

    fn notify_own_app_shown(&self, hwnd: isize) {
        self.lifecycle.on_window_opened(hwnd);
    }

    fn notify_own_app_closed(&self, hwnd: isize) {
        self.lifecycle.on_window_closed(hwnd);
    }

    fn open_in_files(&self, path: PathBuf) -> bool {
        self.env.open_dir_in_sibling_files(path)
    }

    fn reveal_in_files(&self, dir: PathBuf, _select: Option<PathBuf>) -> bool {
        self.env.open_dir_in_sibling_files(dir)
    }

    fn present_window(&self, handle: &AppHandle<NanoSearchState>, hwnd: isize) {
        present_window_handle(handle, hwnd);
    }

    fn attach_compositor(&self, app: App<NanoSearchState>) -> App<NanoSearchState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn window_options(
        &self,
        logical: (f32, f32),
        minimum: (f32, f32),
        visible: bool,
    ) -> WindowOptions {
        self.env.window_options(logical, minimum, visible, 0)
    }
}

pub(crate) fn run(
    env: Arc<StandaloneToolEnv>,
    req: ToolLaunchRequest,
    rx: Receiver<ToolLaunchRequest>,
) -> i32 {
    let lifecycle = ToolLifecycleGate::new(50);
    let bridge: Arc<dyn SearchHostBridge> = Arc::new(StandaloneSearchBridge {
        env,
        lifecycle: Arc::clone(&lifecycle),
    });

    let initial_query = req.query.filter(|q| !q.is_empty());
    let host_slot: Arc<Mutex<Option<SearchHostHandle>>> = Arc::new(Mutex::new(None));
    let host_for_factory = Arc::clone(&host_slot);
    let gate_for_factory = Arc::clone(&lifecycle);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let anchor = gate_for_factory.build_anchor_spec();
            let (spec, host) = build_search_window(bridge, false);

            host.open_window(initial_query);

            let host_for_ipc = host.clone();
            spawn_activation_pump(rx, Arc::clone(&gate_for_factory), move |next| {
                host_for_ipc.open_window(next.query.filter(|q| !q.is_empty()));
            });

            if let Ok(mut slot) = host_for_factory.lock() {
                *slot = Some(host);
            }
            vec![anchor, spec]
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
            shell_win32::log_warn(format!("[nanodock-tools:search] runtime error: {err}"));
            1
        }
    }
}

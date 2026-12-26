//! Standalone `SysmonHostBridge` adapter and Rune runner for NanoMonitor (`--tool=sysmon`).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};

use feat_sysmon::{
    AdminAuthorization, MonitorTab, NanoMonitorState, SysmonHostBridge, SysmonHostHandle,
    SysmonWindowBuildOptions, build_monitor_window, tab_from_pref_index,
};
use nano_config::{NanoMonitorPreferences, NanoWindowOpenBehavior};
use nano_i18n::UiLocale;
use nano_shell_api::ToolLaunchRequest;
use rune::{App, RunOptions, WindowOptions};

use crate::standalone_window;

use super::shared::{StandaloneToolEnv, ToolLifecycleGate, spawn_activation_pump};

struct StandaloneSysmonBridge {
    env: Arc<StandaloneToolEnv>,
    lifecycle: Arc<ToolLifecycleGate>,
    admin_auth: Mutex<AdminAuthorization>,
    host_slot: OnceLock<SysmonHostHandle>,
}

impl SysmonHostBridge for StandaloneSysmonBridge {
    fn preferences(&self) -> NanoMonitorPreferences {
        self.env.monitor_preferences()
    }

    fn mutate_preferences(
        &self,
        edit: Box<dyn FnOnce(&mut NanoMonitorPreferences) + Send>,
    ) -> bool {
        match self.env.commit_settings(|cfg| {
            edit(&mut cfg.preferences.nano_monitor);
            cfg.preferences.nano_monitor.normalize();
        }) {
            Ok((saved, changed)) => {
                if changed && let Some(host) = OnceLock::get(&self.host_slot) {
                    host.apply_preferences(&saved.preferences.nano_monitor);
                }
                changed
            }
            Err(err) => {
                shell_win32::log_warn(format!("[nanodock-tools:sysmon] {err}"));
                false
            }
        }
    }

    fn locale(&self) -> UiLocale {
        self.env.locale()
    }

    fn appearance(&self) -> (bool, bool, bool, bool) {
        (
            self.env.effective_dark_theme(),
            self.env.effective_reduce_transparency(),
            self.env.effective_reduce_motion(),
            self.env.tiled_sidebar(),
        )
    }

    fn font_id(&self) -> u32 {
        self.env.font_id()
    }

    fn prefer_existing_window(&self) -> bool {
        self.env.nano_window_open_behavior() == NanoWindowOpenBehavior::PreferExisting
    }

    fn admin_authorization(&self) -> AdminAuthorization {
        *self.admin_auth.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_admin_authorization(&self, status: AdminAuthorization) {
        *self.admin_auth.lock().unwrap_or_else(|e| e.into_inner()) = status;
    }

    fn open_in_files(&self, dir: PathBuf) -> bool {
        self.env.open_dir_in_sibling_files(dir)
    }

    fn request_open_monitor(&self, tab: Option<MonitorTab>) {
        if let Some(host) = OnceLock::get(&self.host_slot) {
            host.open_window(tab);
        }
    }

    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        self.lifecycle.dispatch_on_ui_thread(task);
    }

    fn window_options(
        &self,
        size: (f32, f32),
        min_size: (f32, f32),
        visible: bool,
    ) -> WindowOptions {
        self.env.window_options(size, min_size, visible, 0)
    }

    fn attach_compositor(&self, app: App<NanoMonitorState>) -> App<NanoMonitorState> {
        app.compositor(macos_optical::OpticalCompositor::new())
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
}

pub(crate) fn run(
    env: Arc<StandaloneToolEnv>,
    req: ToolLaunchRequest,
    rx: Receiver<ToolLaunchRequest>,
) -> i32 {
    let lifecycle = ToolLifecycleGate::new(50);
    let bridge = Arc::new(StandaloneSysmonBridge {
        env,
        lifecycle: Arc::clone(&lifecycle),
        admin_auth: Mutex::new(AdminAuthorization::default()),
        host_slot: OnceLock::new(),
    });
    let bridge_dyn: Arc<dyn SysmonHostBridge> = bridge.clone();

    let initial_tab = req.tab_index.map(|i| tab_from_pref_index(i as u32));
    let host_slot: Arc<Mutex<Option<SysmonHostHandle>>> = Arc::new(Mutex::new(None));
    let host_for_factory = Arc::clone(&host_slot);
    let gate_for_factory = Arc::clone(&lifecycle);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let anchor = gate_for_factory.build_anchor_spec();
            let (spec, host) = build_monitor_window(
                bridge_dyn,
                SysmonWindowBuildOptions {
                    visible: false,
                    open_on_start: false,
                },
            );
            let _ = bridge.host_slot.set(host.clone());
            host.load_admin_authorization();
            host.open_window(initial_tab);

            let host_for_ipc = host.clone();
            spawn_activation_pump(rx, Arc::clone(&gate_for_factory), move |next| {
                let tab = next.tab_index.map(|i| tab_from_pref_index(i as u32));
                host_for_ipc.open_window(tab);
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
            shell_win32::log_warn(format!("[nanodock-tools:sysmon] runtime error: {err}"));
            1
        }
    }
}

//! Standalone `AppMgrHostBridge` adapter and Rune runner for NanoAppManager (`--tool=appmgr`).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use feat_appmgr::{
    AppMgrFocusRequest, AppMgrHostBridge, AppMgrLaunchConfig, AppMgrWindowController,
    NANOAPPMGR_DEFAULT_SIZE, NANOAPPMGR_MIN_SIZE, build_app_and_controller,
};
use nano_config::NanoAppManagerPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{OutOfProcessToolKind, ToolLaunchRequest};
use rune::{RunOptions, WindowSpec};

use crate::standalone_window;

use super::shared::{StandaloneToolEnv, ToolLifecycleGate, spawn_activation_pump};

struct StandaloneAppMgrBridge {
    env: Arc<StandaloneToolEnv>,
    lifecycle: Arc<ToolLifecycleGate>,
}

impl AppMgrHostBridge for StandaloneAppMgrBridge {
    fn preferences(&self) -> NanoAppManagerPreferences {
        self.env.appmgr_preferences()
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

    fn prepare_window(&self, hwnd: isize) {
        standalone_window::prepare_window(hwnd);
    }

    fn notify_own_app_shown(&self, hwnd: isize) {
        self.lifecycle.on_window_opened(hwnd);
    }

    fn notify_own_app_closed(&self, hwnd: isize) {
        self.lifecycle.on_window_closed(hwnd);
    }

    fn open_monitor_processes(&self) {
        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Sysmon);
        req.tab_index = Some(1);
        let _ = self.env.spawn_sibling_tool(req);
    }

    fn open_in_files(&self, dir: PathBuf) -> bool {
        self.env.open_dir_in_sibling_files(dir)
    }

    fn is_archive_enabled(&self) -> bool {
        self.env.archive_preferences().enabled
    }

    fn open_archive_compress_wizard(&self, sources: Vec<PathBuf>) {
        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Archive);
        if let Some(first) = sources.first() {
            req.initial_path = Some(first.to_string_lossy().into_owned());
        }
        let _ = self.env.spawn_sibling_tool(req);
    }

    fn persist_bool_preference(&self, key: &str, value: bool) {
        let key = key.to_owned();
        if let Err(err) = self.env.commit_settings(|cfg| match key.as_str() {
            "auto_scan_leftovers" => {
                cfg.preferences.app_manager.scan_leftovers_after_uninstall = value;
            }
            "use_quarantine" => cfg.preferences.app_manager.auto_quarantine_before_delete = value,
            _ => {}
        }) {
            shell_win32::log_warn(format!("[nanodock-tools:appmgr] {err}"));
        }
    }
}

fn focus_request_from_launch(req: &ToolLaunchRequest) -> Option<AppMgrFocusRequest> {
    if let Some(q) = req.query.as_deref()
        && let Some(parsed) = AppMgrFocusRequest::from_payload(q)
    {
        return Some(parsed);
    }
    req.initial_path.as_deref().and_then(|p| {
        let trimmed = p.trim();
        (!trimmed.is_empty()).then(|| AppMgrFocusRequest {
            title: trimmed.to_owned(),
            app_id: None,
            exe_path: Some(PathBuf::from(trimmed)),
            aumid: None,
        })
    })
}

pub(crate) fn run(
    env: Arc<StandaloneToolEnv>,
    req: ToolLaunchRequest,
    rx: Receiver<ToolLaunchRequest>,
) -> i32 {
    let lifecycle = ToolLifecycleGate::new(50);
    let bridge: Arc<dyn AppMgrHostBridge> = Arc::new(StandaloneAppMgrBridge {
        env: Arc::clone(&env),
        lifecycle: Arc::clone(&lifecycle),
    });

    let initial_focus = focus_request_from_launch(&req);
    let ctrl_slot: Arc<Mutex<Option<Arc<Mutex<AppMgrWindowController>>>>> =
        Arc::new(Mutex::new(None));
    let ctrl_for_factory = Arc::clone(&ctrl_slot);
    let gate_for_factory = Arc::clone(&lifecycle);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let anchor = gate_for_factory.build_anchor_spec();
            let config = AppMgrLaunchConfig::from_bridge(bridge.as_ref(), false, None);
            let (app, controller) = build_app_and_controller(Some(bridge), config);
            let app = app.compositor(macos_optical::OpticalCompositor::new());
            let opts = env.window_options(
                NANOAPPMGR_DEFAULT_SIZE,
                NANOAPPMGR_MIN_SIZE,
                false,
                0,
            );
            let spec = WindowSpec::from_app("app_manager", app)
                .options(opts)
                .boxed();

            let weak_init = Arc::downgrade(&controller);
            if let Ok(mut ctrl) = controller.lock() {
                ctrl.open_window(initial_focus, false, &weak_init);
            }

            let weak_ipc = Arc::downgrade(&controller);
            spawn_activation_pump(rx, Arc::clone(&gate_for_factory), move |next| {
                let focus = focus_request_from_launch(&next);
                if let Some(arc) = weak_ipc.upgrade()
                    && let Ok(mut ctrl) = arc.lock()
                {
                    ctrl.open_window(focus, false, &weak_ipc);
                }
            });

            if let Ok(mut slot) = ctrl_for_factory.lock() {
                *slot = Some(controller);
            }
            vec![anchor, spec]
        },
    );

    if let Ok(mut slot) = ctrl_slot.lock()
        && let Some(arc) = slot.take()
        && let Ok(mut ctrl) = arc.lock()
    {
        ctrl.shutdown();
    }

    match run_res {
        Ok(()) => 0,
        Err(err) => {
            shell_win32::log_warn(format!("[nanodock-tools:appmgr] runtime error: {err}"));
            1
        }
    }
}

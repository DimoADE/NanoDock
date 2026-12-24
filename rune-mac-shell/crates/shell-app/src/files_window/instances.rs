//! Native NanoFiles windows in focus order. Rune owns each controller through
//! its window callbacks. The registry must not keep closed hosts alive.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use super::controller::FilesWindowController;
use super::host;
use crate::state::ShellRuntime;
use rune::{AppHandle, WindowSpec};
use shell_ui::files::NanoFilesState;

pub(super) type Controller = Arc<Mutex<FilesWindowController>>;
type WindowRef = Weak<Mutex<FilesWindowController>>;
type WindowEntry = (String, WindowRef, AppHandle<NanoFilesState>);

static WINDOWS: Mutex<Vec<WindowEntry>> = Mutex::new(Vec::new());
static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

pub(super) fn register(key: &str, controller: &Controller, handle: AppHandle<NanoFilesState>) {
    let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    windows.retain(|(id, weak, _)| id != key && weak.strong_count() > 0);
    windows.push((key.to_owned(), Arc::downgrade(controller), handle));
}

pub(super) fn unregister(key: &str) {
    WINDOWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(id, _, _)| id != key);
}

pub(super) fn focus(key: &str) {
    let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(index) = windows.iter().position(|(id, _, _)| id == key) {
        windows[index..].rotate_left(1);
    }
}

pub(super) fn find(key: &str) -> Option<Controller> {
    let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    windows.iter().find(|(id, _, _)| id == key)?.1.upgrade()
}

pub(super) fn live() -> Vec<Controller> {
    let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    windows
        .iter()
        .filter_map(|(_, weak, _)| weak.upgrade())
        .collect()
}

pub(super) fn preferred(primary: &WindowRef) -> WindowRef {
    let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    windows
        .iter()
        .rev()
        .find(|(_, weak, _)| weak.strong_count() > 0)
        .map_or_else(|| primary.clone(), |(_, weak, _)| weak.clone())
}

/// Lock-free broadcast notifying all other live NanoFiles windows that `dirs` changed on disk.
pub(super) fn broadcast_dirs_changed(exclude: &WindowRef, dirs: Vec<PathBuf>) {
    if dirs.is_empty() {
        return;
    }
    let targets: Vec<(WindowRef, AppHandle<NanoFilesState>)> = {
        let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows
            .iter()
            .filter(|(_, weak, _)| weak.strong_count() > 0 && !weak.ptr_eq(exclude))
            .map(|(_, weak, handle)| (weak.clone(), handle.clone()))
            .collect()
    };
    for (weak, handle) in targets {
        let dirs_clone = dirs.clone();
        handle.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.on_external_dirs_changed(&dirs_clone, state, &weak);
            }
        });
    }
}

/// Lock-free broadcast clearing stale dimmed `cut_paths` across all other live NanoFiles windows
/// after a cut-move operation commits.
pub(super) fn broadcast_clear_cut(exclude: &WindowRef) {
    let targets: Vec<(WindowRef, AppHandle<NanoFilesState>)> = {
        let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows
            .iter()
            .filter(|(_, weak, _)| weak.strong_count() > 0 && !weak.ptr_eq(exclude))
            .map(|(_, weak, handle)| (weak.clone(), handle.clone()))
            .collect()
    };
    for (weak, handle) in targets {
        handle.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.clear_local_cut_state(state);
            }
        });
    }
}

/// Lock-free broadcast optimistically removing moved source paths from all other live NanoFiles
/// windows so source folders reflect the move immediately without waiting for disk/watcher latency.
pub(super) fn broadcast_optimistic_remove(exclude: &WindowRef, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let targets: Vec<(WindowRef, AppHandle<NanoFilesState>)> = {
        let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows
            .iter()
            .filter(|(_, weak, _)| weak.strong_count() > 0 && !weak.ptr_eq(exclude))
            .map(|(_, weak, handle)| (weak.clone(), handle.clone()))
            .collect()
    };
    for (weak, handle) in targets {
        let paths_clone = paths.clone();
        handle.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.optimistically_remove_paths(&paths_clone, state);
            }
        });
    }
}

/// Lock-free broadcast delivering target-directory highlight requests to all other live NanoFiles
/// windows viewing `dest_dir`.
pub(super) fn broadcast_pending_select(
    exclude: &WindowRef,
    dest_dir: PathBuf,
    paths: Vec<PathBuf>,
    confirmed: bool,
) {
    let targets: Vec<(WindowRef, AppHandle<NanoFilesState>)> = {
        let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows
            .iter()
            .filter(|(_, weak, _)| weak.strong_count() > 0 && !weak.ptr_eq(exclude))
            .map(|(_, weak, handle)| (weak.clone(), handle.clone()))
            .collect()
    };
    for (weak, handle) in targets {
        let dir_clone = dest_dir.clone();
        let paths_clone = paths.clone();
        handle.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.on_external_pending_select(&dir_clone, &paths_clone, confirmed, state);
            }
        });
    }
}

/// Lock-free broadcast clearing an unconfirmed optimistic highlight request for `dest_dir` across
/// sibling windows if a transfer produced no created items.
pub(super) fn broadcast_clear_unconfirmed_pending_select(exclude: &WindowRef, dest_dir: PathBuf) {
    let targets: Vec<(WindowRef, AppHandle<NanoFilesState>)> = {
        let windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows
            .iter()
            .filter(|(_, weak, _)| weak.strong_count() > 0 && !weak.ptr_eq(exclude))
            .map(|(_, weak, handle)| (weak.clone(), handle.clone()))
            .collect()
    };
    for (weak, handle) in targets {
        let dir_clone = dest_dir.clone();
        handle.update(move |_, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.clear_unconfirmed_pending_select_for_dir(&dir_clone);
            }
        });
    }
}

/// Win+E owns a new window as soon as its UI task is queued. Waiting for
/// first paint here used to turn a slow frame into an Explorer launch.
pub(super) fn open_new(runtime: &Weak<ShellRuntime>) -> bool {
    let Some(rt) = runtime.upgrade() else {
        return false;
    };
    if rt.is_headless {
        return false;
    }
    let runtime = runtime.clone();
    rt.windows.menubar_handle.update_if(move |_, _| {
        if let Some(runtime) = runtime.upgrade() {
            spawn_on_ui_joining_stage(&runtime, None);
        }
        false
    });
    true
}

pub(super) fn spawn_on_ui(runtime: &Arc<ShellRuntime>, path: Option<std::path::PathBuf>) {
    spawn_window_on_ui(runtime, false, move |ctrl, weak| ctrl.open_window(weak, path));
}

pub(super) fn spawn_on_ui_joining_stage(
    runtime: &Arc<ShellRuntime>,
    path: Option<std::path::PathBuf>,
) {
    spawn_window_on_ui(runtime, true, move |ctrl, weak| ctrl.open_window(weak, path));
}

pub(super) fn spawn_on_ui_reveal(
    runtime: &Arc<ShellRuntime>,
    dir: std::path::PathBuf,
    select: Option<std::path::PathBuf>,
) {
    spawn_window_on_ui(runtime, true, move |ctrl, weak| {
        ctrl.reveal_in_window(weak, dir, select)
    });
}

fn spawn_window_on_ui(
    runtime: &Arc<ShellRuntime>,
    join_active_stage: bool,
    init: impl FnOnce(&mut FilesWindowController, &WindowRef) + Send + 'static,
) {
    let theme = (
        runtime.effective_dark_theme(),
        runtime.effective_reduce_transparency(),
    );
    let (app, controller) = host::build_window(runtime, theme, false, None);
    if join_active_stage && let Ok(mut ctrl) = controller.lock() {
        ctrl.join_active_stage_on_present = true;
    }
    let id = NEXT_WINDOW.fetch_add(1, Ordering::Relaxed);
    let options = host::files_window_options(runtime, true, live().len());
    let app = app.on_open_failed(|_, reason, _| {
        shell_win32::log_warn(format!("[NanoFiles] Window creation failed: {reason}"));
    });
    let mut init = Some(init);
    let spec = WindowSpec::from_app(format!("files-{id}"), app)
        .options(options)
        .on_created(move |window| {
            let hwnd = crate::app::bootstrap::extract_win32_hwnd(&window).unwrap_or(0);
            if let Some(init) = init.take()
                && let Ok(mut ctrl) = controller.lock()
            {
                if ctrl.hwnd == 0 && hwnd != 0 {
                    ctrl.hwnd = hwnd;
                }
                init(&mut ctrl, &Arc::downgrade(&controller));
            }
            // Focus via clean Win32 activation (`SetForegroundWindow` + `AttachThreadInput`)
            // rather than `window.focus()` (`winit::force_window_active`), avoiding synthetic
            // `VK_LMENU | KEYEVENTF_EXTENDEDKEY` `SendInput` pulses right after `Win+E`.
            if hwnd != 0 {
                let _ = shell_win32::restore_window_preserve_others(hwnd);
            }
        });
    rune::open_window(spec);
}

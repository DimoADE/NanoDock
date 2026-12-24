//! Share recent directories and route cross-window drags through the OLE drop handler.
use super::controller::FilesWindowController;
use super::instances;
use super::mapping::{format_unix_timestamp, map_entry_icon_kind};
use super::sidebar::frequent_directories;
use crate::state::ShellRuntime;
use shell_ui::files::{HomeItem, NanoFilesState};
use shell_win32::{DropKeyState, FilesDropEvent};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::WindowFromPoint;

pub(super) fn record_visit(rt: &ShellRuntime, path: String) -> Vec<String> {
    let visits = {
        let mut guard = rt.stores.files_visits.lock().unwrap_or_else(|e| e.into_inner());
        let history = guard.get_or_insert_default();
        history.insert(0, path);
        history.truncate(64);
        history.clone()
    };
    // apply_dir_snapshot already owns the source controller and updates its state.
    for host in instances::live() {
        if let Ok(mut ctrl) = host.try_lock() {
            ctrl.visits.clone_from(&visits);
            let quick = frequent_directories(&visits);
            ctrl.handle
                .update(move |state, _| state.quick_access = quick);
        }
    }
    visits
}

pub(super) fn drop_at(
    source: &Weak<Mutex<FilesWindowController>>,
    (x, y): (i32, i32),
    paths: &[String],
    move_items: bool,
) -> bool {
    let mut point = POINT { x, y };
    // SAFETY: Convert the physical release point using the actual target HWND, even
    // when two overlapping windows have different monitor scales.
    let hwnd = unsafe { WindowFromPoint(point) };
    if hwnd.0.is_null() || !unsafe { ScreenToClient(hwnd, &mut point) }.as_bool() {
        return false;
    }
    deliver_drop(
        instances::live(),
        source,
        hwnd.0 as isize,
        point,
        paths,
        move_items,
    )
}

pub(super) fn deliver_drop(
    windows: Vec<instances::Controller>,
    source: &Weak<Mutex<FilesWindowController>>,
    hwnd: isize,
    point: POINT,
    paths: &[String],
    move_items: bool,
) -> bool {
    for host in windows {
        if source.ptr_eq(&Arc::downgrade(&host)) {
            continue;
        }
        let mut ctrl = host.lock().unwrap_or_else(|e| e.into_inner());
        if ctrl.hwnd != hwnd || !ctrl.is_open {
            continue;
        }
        ctrl.handle_ole_drop_event(FilesDropEvent::Drop {
            client_x_px: point.x,
            client_y_px: point.y,
            keys: DropKeyState {
                shift: move_items,
                ..Default::default()
            },
            allowed_effects: 3,
            files: paths.iter().map(PathBuf::from).collect(),
        });
        return true;
    }
    false
}

pub(super) fn valid_transfer(paths: &[PathBuf], dest: &Path, moving: bool) -> bool {
    use super::workspace::normalize_win_path_key;
    let dest_key = normalize_win_path_key(dest);
    if dest_key.is_empty() {
        return false;
    }
    paths.iter().all(|source| {
        let src_key = normalize_win_path_key(source);
        if src_key.is_empty() || src_key == dest_key {
            return false;
        }
        let is_descendant = if src_key.ends_with('\\') {
            dest_key.starts_with(&src_key)
        } else {
            dest_key
                .strip_prefix(&src_key)
                .is_some_and(|rest| rest.starts_with('\\'))
        };
        let same_parent = source
            .parent()
            .is_some_and(|parent| normalize_win_path_key(parent) == dest_key);
        !is_descendant && !(moving && same_parent)
    })
}

pub(super) fn load_recent(handle: &rune::AppHandle<NanoFilesState>) {
    let Some(roaming) = std::env::var_os("APPDATA") else {
        return;
    };
    let handle = handle.clone();
    let _ = std::thread::Builder::new()
        .name("nanofiles-recent".into())
        .spawn(move || {
            let root = PathBuf::from(roaming).join(r"Microsoft\Windows\Recent");
            let mut seen = std::collections::HashSet::new();
            let mut items = Vec::new();
            for link in shell_win32::list_recent_folder_items(
                &root,
                shell_win32::DEFAULT_FOLDER_STACK_LIMIT,
            ) {
                let Some(path) = shell_win32::resolve_shortcut_target_path(&link.path) else {
                    continue;
                };
                if !path.is_file() || !seen.insert(path.as_os_str().to_ascii_lowercase()) {
                    continue;
                }
                let ext = path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase();
                items.push(HomeItem {
                    name: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    path: path.to_string_lossy().into_owned(),
                    accessed: format_unix_timestamp(link.timestamp_unix_secs as i64),
                    icon: map_entry_icon_kind(shell_files::model::classify_extension(&ext), &ext),
                });
            }
            handle.update(move |state, _| state.recent_files = items);
        });
}

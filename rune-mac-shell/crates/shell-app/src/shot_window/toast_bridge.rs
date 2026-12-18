//! NanoShot completion Toast Notification Banner bridge.
//!
//! Dispatches Liquid Glass completion notifications (with thumbnail preview and resolution/path
//! summary) into NanoDock's desktop `ToastBannerController` / `ShellRuntime` and tracks click
//! targets so clicking a NanoShot toast opens the saved folder or re-opens the History panel.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use shell_capture::RgbaBuffer;
use shell_ui::{ToastBannerInput, ToastPresentationPolicy, UiLocale};

use crate::os_services::thread_pool::submit_mta;
use crate::popovers::ToastBannerController;
use crate::state::ShellRuntime;

use super::capture_bridge::downscale_rgba_for_toast;

const NANOSHOT_TOAST_AUMID: &str = "rune.nanoshot.completion";
const NANOSHOT_TOAST_TAG: &str = "nanoshot-complete";
const NANOSHOT_TOAST_ID_BASE: u32 = 0x5100_0001;
const MAX_TRACKED_TOAST_TARGETS: usize = 16;

static NEXT_SHOT_TOAST_ID: AtomicU32 = AtomicU32::new(NANOSHOT_TOAST_ID_BASE);
static TOAST_CLICK_TARGETS: OnceLock<Mutex<HashMap<u32, ShotToastClickTarget>>> = OnceLock::new();

/// Action triggered when the user clicks a NanoShot completion Toast Banner.
#[derive(Clone, Debug)]
pub(crate) enum ShotToastClickTarget {
    OpenDirectory(PathBuf),
    OpenHistory,
}

fn click_targets_map() -> &'static Mutex<HashMap<u32, ShotToastClickTarget>> {
    TOAST_CLICK_TARGETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn allocate_shot_toast_id() -> u32 {
    let id = NEXT_SHOT_TOAST_ID.fetch_add(1, Ordering::Relaxed);
    if id < NANOSHOT_TOAST_ID_BASE {
        NANOSHOT_TOAST_ID_BASE
    } else {
        id
    }
}

fn record_click_target(id: u32, target: ShotToastClickTarget) {
    let mut map = click_targets_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_TRACKED_TOAST_TARGETS
        && let Some(oldest_key) = map.keys().min().copied()
    {
        map.remove(&oldest_key);
    }
    map.insert(id, target);
}

/// Handles a click on a Toast Banner ID if it originated from NanoShot.
///
/// Returns `true` if `id` belonged to NanoShot (opening the saved directory or invoking
/// `open_history`), or `false` for unrelated system notifications.
#[allow(dead_code)]
pub fn handle_nanoshot_toast_click(id: u32, open_history: &dyn Fn()) -> bool {
    let target = click_targets_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    let Some(target) = target else {
        return false;
    };
    match target {
        ShotToastClickTarget::OpenDirectory(dir) => {
            submit_mta(move || {
                let _ = shell_win32::open_path_safely(&dir);
            });
        }
        ShotToastClickTarget::OpenHistory => {
            open_history();
        }
    }
    true
}

/// Completion summary used to compose a localized Liquid Glass Toast Banner.
pub(crate) struct ShotCompletionToast<'a> {
    pub(crate) image: &'a RgbaBuffer,
    pub(crate) copied: bool,
    pub(crate) saved_path: Option<&'a PathBuf>,
}

/// Publishes a NanoShot completion notification into NanoDock's Liquid Glass Toast Banner.
pub(crate) fn show_completion_toast(
    runtime: &ShellRuntime,
    toast_controller: Option<&Arc<Mutex<ToastBannerController>>>,
    completion: ShotCompletionToast<'_>,
) {
    if runtime.is_headless {
        return;
    }
    let locale = runtime.locale();
    let dims = format!("{} × {}", completion.image.width, completion.image.height);
    let (title, body, target) = build_localized_copy(
        locale,
        completion.copied,
        completion.saved_path,
        &dims,
    );

    let id = allocate_shot_toast_id();
    record_click_target(id, target);

    let icon = downscale_rgba_for_toast(completion.image, 72);
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let input = ToastBannerInput::new(id, NANOSHOT_TOAST_AUMID, "NanoShot", title, body)
        .with_tag(NANOSHOT_TOAST_TAG)
        .with_arrival_time(now_unix)
        .with_icon_rgba(icon)
        .with_lifetime_secs(4.0);

    let policy = ToastPresentationPolicy {
        is_dnd_enabled: runtime.is_do_not_disturb(),
        user_originally_disabled: false,
        user_notification_state_fullscreen_or_presentation: false,
    };

    if let Some(ctrl) = toast_controller {
        ToastBannerController::submit_banner(ctrl, runtime, input, policy, None);
    } else {
        let dark = runtime.effective_dark_theme();
        let cfg = runtime.current_motion_config();
        let rm = runtime.effective_reduce_motion();
        let rt_flag = runtime.effective_reduce_transparency();
        runtime.update_toast_banner(move |state| {
            state.set_locale(locale);
            state.set_dark(dark);
            state.set_motion_config(cfg);
            state.set_reduce_motion(rm);
            state.set_reduce_transparency(rt_flag);
            state.set_now_unix_secs(now_unix);
            let _ = state.push_with_policy(input, policy);
        });
    }
}

/// Publishes a NanoShot completion notification for a saved MP4/GIF recording.
pub(crate) fn show_recording_saved_toast(
    runtime: &ShellRuntime,
    toast_controller: Option<&Arc<Mutex<ToastBannerController>>>,
    path: &Path,
    width: u32,
    height: u32,
    elapsed_secs: f32,
) {
    if runtime.is_headless {
        return;
    }
    let locale = runtime.locale();
    let zh = locale.is_chinese();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("NanoShot_Record.mp4");
    let dir = path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(shell_capture::default_save_directory);
    let title = if zh {
        "录屏已保存"
    } else {
        "Recording Saved"
    };
    let body = format!("{width} × {height} · {:.1}s · {file_name}", elapsed_secs.max(0.1));
    let id = allocate_shot_toast_id();
    record_click_target(id, ShotToastClickTarget::OpenDirectory(dir));

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let input = ToastBannerInput::new(id, NANOSHOT_TOAST_AUMID, "NanoShot", title, body)
        .with_tag(NANOSHOT_TOAST_TAG)
        .with_arrival_time(now_unix)
        .with_lifetime_secs(5.0);

    let policy = ToastPresentationPolicy {
        is_dnd_enabled: runtime.is_do_not_disturb(),
        user_originally_disabled: false,
        user_notification_state_fullscreen_or_presentation: false,
    };

    if let Some(ctrl) = toast_controller {
        ToastBannerController::submit_banner(ctrl, runtime, input, policy, None);
    } else {
        let dark = runtime.effective_dark_theme();
        let cfg = runtime.current_motion_config();
        let rm = runtime.effective_reduce_motion();
        let rt_flag = runtime.effective_reduce_transparency();
        runtime.update_toast_banner(move |state| {
            state.set_locale(locale);
            state.set_dark(dark);
            state.set_motion_config(cfg);
            state.set_reduce_motion(rm);
            state.set_reduce_transparency(rt_flag);
            state.set_now_unix_secs(now_unix);
            let _ = state.push_with_policy(input, policy);
        });
    }
}

fn build_localized_copy(
    locale: UiLocale,
    copied: bool,
    saved_path: Option<&PathBuf>,
    dims: &str,
) -> (String, String, ShotToastClickTarget) {
    let zh = locale.is_chinese();
    if let Some(path) = saved_path {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("NanoShot.png");
        let dir = path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(shell_capture::default_save_directory);
        let title = match (zh, copied) {
            (true, true) => "已复制并保存截图",
            (true, false) => "截图已保存",
            (false, true) => "Copied & Saved Screenshot",
            (false, false) => "Screenshot Saved",
        };
        let body = format!("{dims} · {file_name}");
        (
            title.to_owned(),
            body,
            ShotToastClickTarget::OpenDirectory(dir),
        )
    } else {
        let title = if zh {
            "已复制到剪贴板"
        } else {
            "Copied to Clipboard"
        };
        let body = if zh {
            format!("{dims} · 点击查看截图历史")
        } else {
            format!("{dims} · Click to open Shot History")
        };
        (title.to_owned(), body, ShotToastClickTarget::OpenHistory)
    }
}

//! NanoShot completion Toast Notification Banner bridge.
//!
//! Dispatches localized Liquid Glass completion notifications through [`CaptureHostBridge`] and
//! tracks click targets so clicking a NanoShot toast opens the saved folder or re-opens History.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use nano_i18n::UiLocale;
use shell_capture::RgbaBuffer;

use super::bridge::{CaptureHostBridge, CaptureToastPayload};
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
            let _ = std::thread::Builder::new()
                .name("nanoshot-toast-open".into())
                .spawn(move || {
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

/// Publishes a NanoShot completion notification via [`CaptureHostBridge`].
pub(crate) fn show_completion_toast(
    bridge: &dyn CaptureHostBridge,
    completion: ShotCompletionToast<'_>,
) {
    if bridge.is_headless() {
        return;
    }
    let locale = bridge.appearance().locale;
    let dims = format!("{} × {}", completion.image.width, completion.image.height);
    let (title, body, target) =
        build_localized_copy(locale, completion.copied, completion.saved_path, &dims);

    let id = allocate_shot_toast_id();
    record_click_target(id, target);
    let icon_rgba = downscale_rgba_for_toast(completion.image, 72);

    bridge.publish_toast(CaptureToastPayload {
        id,
        aumid: NANOSHOT_TOAST_AUMID,
        tag: NANOSHOT_TOAST_TAG,
        app_name: "NanoShot",
        title,
        body,
        icon_rgba,
        lifetime_secs: 4.0,
    });
}

/// Publishes a NanoShot completion notification for a saved MP4/GIF recording.
pub(crate) fn show_recording_saved_toast(
    bridge: &dyn CaptureHostBridge,
    path: &Path,
    width: u32,
    height: u32,
    elapsed_secs: f32,
) {
    if bridge.is_headless() {
        return;
    }
    let locale = bridge.appearance().locale;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("NanoShot_Record.mp4");
    let dir = path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(shell_capture::default_save_directory);
    let title = match locale {
        UiLocale::ZhCn => "录屏已保存",
        UiLocale::ZhTw | UiLocale::ZhHk => "錄影已儲存",
        UiLocale::EnUs => "Recording Saved",
    };
    let body = format!(
        "{width} × {height} · {:.1}s · {file_name}",
        elapsed_secs.max(0.1)
    );
    let id = allocate_shot_toast_id();
    record_click_target(id, ShotToastClickTarget::OpenDirectory(dir));

    bridge.publish_toast(CaptureToastPayload {
        id,
        aumid: NANOSHOT_TOAST_AUMID,
        tag: NANOSHOT_TOAST_TAG,
        app_name: "NanoShot",
        title: title.to_owned(),
        body,
        icon_rgba: None,
        lifetime_secs: 5.0,
    });
}

fn build_localized_copy(
    locale: UiLocale,
    copied: bool,
    saved_path: Option<&PathBuf>,
    dims: &str,
) -> (String, String, ShotToastClickTarget) {
    if let Some(path) = saved_path {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("NanoShot.png");
        let dir = path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(shell_capture::default_save_directory);
        let title = match (locale, copied) {
            (UiLocale::ZhCn, true) => "已复制并保存截图",
            (UiLocale::ZhCn, false) => "截图已保存",
            (UiLocale::ZhTw | UiLocale::ZhHk, true) => "已複製並儲存截圖",
            (UiLocale::ZhTw | UiLocale::ZhHk, false) => "截圖已儲存",
            (UiLocale::EnUs, true) => "Copied & Saved Screenshot",
            (UiLocale::EnUs, false) => "Screenshot Saved",
        };
        let body = format!("{dims} · {file_name}");
        (
            title.to_owned(),
            body,
            ShotToastClickTarget::OpenDirectory(dir),
        )
    } else {
        let (title, body) = match locale {
            UiLocale::ZhCn => ("已复制到剪贴板", format!("{dims} · 点击查看截图历史")),
            UiLocale::ZhTw | UiLocale::ZhHk => {
                ("已複製到剪貼簿", format!("{dims} · 點擊檢視截圖歷史"))
            }
            UiLocale::EnUs => (
                "Copied to Clipboard",
                format!("{dims} · Click to open Shot History"),
            ),
        };
        (title.to_owned(), body, ShotToastClickTarget::OpenHistory)
    }
}

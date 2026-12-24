//! Host bridge contract decoupling `feat-appmgr` from `shell-app`'s `ShellRuntime`,
//! plus lightweight HWND extraction, window presentation, AUMID parsing, and background MTA helpers.

use std::path::PathBuf;
use std::sync::Arc;

use nano_config::NanoAppManagerPreferences;
use nano_i18n::UiLocale;
use rune::raw_window_handle::RawWindowHandle;
use rune::{AppHandle, WindowHandle};
use serde::{Deserialize, Serialize};

/// Multi-signal focus/uninstall target handed from Launchpad / Dock / Spotlight / `AppCommand`
/// to NanoAppManager.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppMgrFocusRequest {
    pub title: String,
    pub app_id: Option<String>,
    pub exe_path: Option<PathBuf>,
    pub aumid: Option<String>,
}

impl AppMgrFocusRequest {
    /// Constructs a focus request from a free-form query or application identifier.
    #[must_use]
    pub fn from_query(query: impl Into<String>) -> Self {
        let q = query.into();
        let trimmed = q.trim();
        Self {
            title: trimmed.to_owned(),
            app_id: (!trimmed.is_empty()).then(|| trimmed.to_owned()),
            exe_path: None,
            aumid: None,
        }
    }

    /// Parses either a serialized JSON [`AppMgrFocusRequest`] or a plain app ID / title payload.
    #[must_use]
    pub fn from_payload(payload: &str) -> Option<Self> {
        let trimmed = payload.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with('{')
            && let Ok(parsed) = serde_json::from_str::<Self>(trimmed)
        {
            return Some(parsed);
        }
        Some(Self::from_query(trimmed))
    }
}

/// Host-side bridge decoupling `feat-appmgr` from `shell-app`'s `ShellRuntime`.
///
/// Every method carries a safe no-op or fallback default so headless tests and minimal hosts can
/// embed `feat-appmgr` without implementing unrelated desktop shell integrations.
pub trait AppMgrHostBridge: Send + Sync + 'static {
    /// Returns persisted NanoAppManager preferences.
    fn preferences(&self) -> NanoAppManagerPreferences {
        NanoAppManagerPreferences::default()
    }

    /// Returns the active UI locale.
    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }

    /// Returns `(dark, reduce_transparency, reduce_motion, tiled_sidebar)`.
    fn appearance(&self) -> (bool, bool, bool, bool) {
        (false, false, false, false)
    }

    /// Applies platform standalone window preparation (icon, DWM borderless frame, resize subclass)
    /// prior to `WS_EX_LAYERED` stripping.
    fn prepare_window(&self, _hwnd: isize) {}

    /// Requests a WindowTracker / Dock refresh when our own-app HWND mounts or releases.
    fn request_tracker_refresh(&self, _reload_pinned: bool) {}

    /// Notifies Stage Manager that our own-app HWND became visible.
    fn notify_own_app_shown(&self, _hwnd: isize) {}

    /// Notifies Stage Manager that our own-app HWND closed/released.
    fn notify_own_app_closed(&self, _hwnd: isize) {}

    /// Opens NanoMonitor directly on its Processes tab.
    fn open_monitor_processes(&self) {}

    /// Opens the unified NanoDock Settings window directly to the App Manager page.
    fn open_appmgr_settings_page(&self) {}

    /// Opens `dir` inside NanoFiles when enabled; returns `true` when handled so `feat-appmgr`
    /// skips the Explorer fallback.
    fn open_in_files(&self, _dir: PathBuf) -> bool {
        false
    }

    /// Returns whether NanoArchive is enabled for app-configuration backup.
    fn is_archive_enabled(&self) -> bool {
        false
    }

    /// Opens the NanoArchive Compress Wizard prefilled with `sources`.
    fn open_archive_compress_wizard(&self, _sources: Vec<PathBuf>) {}

    /// Persists a boolean NanoAppManager preference (`"auto_scan_leftovers"` or `"use_quarantine"`).
    fn persist_bool_preference(&self, _key: &str, _value: bool) {}

    /// Dispatches a non-UI background task onto the host's MTA thread pool.
    fn submit_background(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("nanoappmgr-bg".into())
            .spawn(task);
    }
}

/// Extracts the underlying Win32 `HWND` (`isize`) from a Rune [`WindowHandle`].
pub fn extract_win32_hwnd(handle: &WindowHandle) -> Option<isize> {
    handle
        .with_raw_handle(|raw| match raw.as_raw() {
            RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
            _ => None,
        })
        .ok()
        .flatten()
}

/// Brings an existing NanoAppManager window to the foreground, restoring it if minimized, or
/// opens a new lazy Rune window when no live HWND exists.
pub fn present_window_handle<S: 'static>(handle: &AppHandle<S>, hwnd: isize) {
    if hwnd != 0 && shell_win32::is_live_window(hwnd) {
        let _ = shell_win32::restore_window_preserve_others(hwnd);
        handle.show();
        return;
    }
    handle.open();
    handle.show();
}

/// Strips optional `aumid:` or `shell:AppsFolder\` prefixes from an AUMID string.
pub fn strip_aumid_prefix(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let stripped = if trimmed
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("aumid:"))
    {
        &trimmed[6..]
    } else if trimmed
        .get(..17)
        .is_some_and(|p| p.eq_ignore_ascii_case("shell:appsfolder\\"))
    {
        &trimmed[17..]
    } else {
        trimmed
    };
    let clean = stripped.trim();
    (!clean.is_empty()).then_some(clean)
}

/// Submits a background non-UI task via the host bridge's MTA pool when available, falling back
/// to a lightweight named OS thread in standalone/test mode.
pub fn submit_mta<F>(bridge: Option<&Arc<dyn AppMgrHostBridge>>, task: F)
where
    F: FnOnce() + Send + 'static,
{
    if let Some(host) = bridge {
        host.submit_background(Box::new(task));
        return;
    }
    let _ = std::thread::Builder::new()
        .name("nanoappmgr-op".into())
        .spawn(task);
}

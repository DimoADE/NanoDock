//! Background update checker (hourly polling), Liquid Glass Toast reminder & completion
//! dispatcher, silent auto-install option, centered release-notes dialog bridge, and Settings UI.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use shell_ui::update_prompt::nanodock_brand_icon_rgba;
use shell_ui::{RgbaImage, ToastBannerInput, ToastPresentationPolicy, UiLocale};

use crate::popovers::ToastBannerController;
use crate::state::ShellRuntime;

use super::client::{download_verified_asset, fetch_latest_manifest, updates_cache_dir};
use super::installer::{detect_install_mode, spawn_verified_update};
use super::model::{
    AvailableUpdate, CURRENT_VERSION, RELEASES_PAGE_URL, SemVer, UpdateStatus,
};
use super::prompt_window::{open_update_prompt, sync_update_prompt_status};

const POST_UPDATE_NOTICE_DELAY_SECS: u64 = 3;
const STARTUP_CHECK_DELAY_SECS: u64 = 18;
pub(crate) const PERIODIC_CHECK_INTERVAL_SECS: u64 = 60 * 60;
const SETTINGS_PAGE_ABOUT: usize = 7;

const UPDATE_TOAST_AUMID: &str = "rune.nanodock.updater";
const UPDATE_TOAST_TAG: &str = "nanodock-update-available";
const UPDATE_DONE_TOAST_TAG: &str = "nanodock-update-completed";
const UPDATE_TOAST_ID_BASE: u32 = 0x5200_0001;

static NEXT_UPDATE_TOAST_ID: AtomicU32 = AtomicU32::new(UPDATE_TOAST_ID_BASE);
static UPDATER_STATE: OnceLock<Mutex<UpdaterCoordinator>> = OnceLock::new();
static TOAST_CONTROLLER_SLOT: OnceLock<Mutex<Option<Arc<Mutex<ToastBannerController>>>>> =
    OnceLock::new();
static RUNTIME_SLOT: OnceLock<Mutex<Option<Weak<ShellRuntime>>>> = OnceLock::new();
static NANODOCK_ICON_CACHE: OnceLock<RgbaImage> = OnceLock::new();
static BACKGROUND_STARTED: AtomicBool = AtomicBool::new(false);

/// Returns the cached procedural NanoDock brand icon (`96×96` straight RGBA) for updater toasts.
pub(crate) fn nanodock_app_icon_rgba() -> Option<RgbaImage> {
    Some(
        NANODOCK_ICON_CACHE
            .get_or_init(nanodock_brand_icon_rgba)
            .clone(),
    )
}

#[derive(Default)]
struct UpdaterCoordinator {
    status: UpdateStatus,
    reminded_version: Option<String>,
    auto_install_attempted_version: Option<String>,
    active_toast_id: Option<u32>,
    completed_toast_id: Option<u32>,
}

fn coordinator() -> &'static Mutex<UpdaterCoordinator> {
    UPDATER_STATE.get_or_init(|| Mutex::new(UpdaterCoordinator::default()))
}

fn toast_slot() -> &'static Mutex<Option<Arc<Mutex<ToastBannerController>>>> {
    TOAST_CONTROLLER_SLOT.get_or_init(|| Mutex::new(None))
}

fn runtime_slot() -> &'static Mutex<Option<Weak<ShellRuntime>>> {
    RUNTIME_SLOT.get_or_init(|| Mutex::new(None))
}

fn store_runtime_weak(runtime: &Arc<ShellRuntime>) {
    if let Ok(mut slot) = runtime_slot().lock() {
        *slot = Some(Arc::downgrade(runtime));
    }
}

fn upgrade_runtime() -> Option<Arc<ShellRuntime>> {
    runtime_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(Weak::upgrade)
}

fn allocate_update_toast_id() -> u32 {
    let raw = NEXT_UPDATE_TOAST_ID.fetch_add(1, Ordering::Relaxed);
    if raw < UPDATE_TOAST_ID_BASE {
        UPDATE_TOAST_ID_BASE
    } else {
        raw
    }
}

/// Returns a snapshot of the current [`UpdateStatus`] for Settings → About rendering.
pub fn current_status() -> UpdateStatus {
    coordinator()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .status
        .clone()
}

/// Registers status-provider and toast-click hooks with [`crate::state`] so `settings_window`
/// and `toast_banner` remain decoupled from the updater binary module.
pub fn register_runtime_hooks() {
    crate::state::register_updater_hooks(ui_status_snapshot, try_handle_update_toast_click);
}

fn ui_status_snapshot(locale: UiLocale) -> (String, bool, bool) {
    let status = current_status();
    let summary = status.summary_text(locale);
    let has_available = status.available_update().is_some();
    let is_error = matches!(status, UpdateStatus::Error { .. });
    (summary, has_available, is_error)
}

/// Starts the background update checker thread (hourly polling, idempotent, skipped in headless).
pub fn start_background_updater(
    runtime: &Arc<ShellRuntime>,
    toast_controller: Option<Arc<Mutex<ToastBannerController>>>,
    stop_flag: Arc<AtomicBool>,
) {
    register_runtime_hooks();
    store_runtime_weak(runtime);
    if let Ok(mut slot) = toast_slot().lock() {
        *slot = toast_controller;
    }
    if runtime.is_headless {
        return;
    }
    if BACKGROUND_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }

    let rt = Arc::clone(runtime);
    let _ = std::thread::Builder::new()
        .name("nanodock-updater".into())
        .spawn(move || {
            if sleep_interruptible(&stop_flag, Duration::from_secs(POST_UPDATE_NOTICE_DELAY_SECS)) {
                return;
            }
            check_and_notify_post_update(&rt);

            let remaining_startup = STARTUP_CHECK_DELAY_SECS
                .saturating_sub(POST_UPDATE_NOTICE_DELAY_SECS);
            if sleep_interruptible(&stop_flag, Duration::from_secs(remaining_startup)) {
                return;
            }
            loop {
                if stop_flag.load(Ordering::Acquire) {
                    return;
                }
                if is_auto_check_enabled(&rt) {
                    run_check(&rt, false);
                }
                if sleep_interruptible(
                    &stop_flag,
                    Duration::from_secs(PERIODIC_CHECK_INTERVAL_SECS),
                ) {
                    return;
                }
            }
        });
}

fn sleep_interruptible(stop_flag: &AtomicBool, total: Duration) -> bool {
    let step = Duration::from_millis(500);
    let mut elapsed = Duration::ZERO;
    while elapsed < total {
        if stop_flag.load(Ordering::Acquire) {
            return true;
        }
        let remain = total.saturating_sub(elapsed);
        std::thread::sleep(remain.min(step));
        elapsed = elapsed.saturating_add(step);
    }
    stop_flag.load(Ordering::Acquire)
}

fn is_auto_check_enabled(runtime: &ShellRuntime) -> bool {
    runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .auto_check_updates
}

fn is_auto_install_enabled(runtime: &ShellRuntime) -> bool {
    runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .auto_install_updates
}

fn skipped_version(runtime: &ShellRuntime) -> String {
    runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .skipped_update_version
        .trim()
        .trim_start_matches('v')
        .to_owned()
}

/// Persists `"下次自动更新，不再提醒"` (`auto_install_updates`) and refreshes Settings UI.
pub(crate) fn set_auto_install_updates(
    runtime: &ShellRuntime,
    enabled: bool,
) -> Result<(), String> {
    let changed = {
        let mut store = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut cfg = store.settings().clone();
        if cfg.preferences.auto_install_updates == enabled {
            false
        } else {
            cfg.preferences.auto_install_updates = enabled;
            if runtime.is_headless {
                *store.settings_mut() = cfg.normalized();
            } else {
                store.update(cfg).map_err(|e| e.to_string())?;
            }
            true
        }
    };
    if changed {
        if !runtime.is_headless {
            runtime.record_self_settings_write();
        }
        runtime.refresh_settings_window();
    }
    Ok(())
}

fn record_pending_update_version(runtime: &ShellRuntime, target_version: &str) {
    let clean = target_version.trim().trim_start_matches('v').to_owned();
    if clean.is_empty() {
        return;
    }
    let updated = {
        let mut store = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut cfg = store.settings().clone();
        cfg.preferences.pending_update_version = clean;
        cfg.preferences.last_seen_version = CURRENT_VERSION.to_owned();
        if runtime.is_headless {
            *store.settings_mut() = cfg.normalized();
            true
        } else {
            store.update(cfg).is_ok()
        }
    };
    if updated && !runtime.is_headless {
        runtime.record_self_settings_write();
    }
}

/// Evaluates whether a newly started NanoDock instance just completed an update.
///
/// Returns `(should_notify_completed, should_persist_version_state)`:
/// - Fresh install (`last_seen` empty and `pending_target` empty): silently records `current`
///   without showing a false "updated" toast.
/// - Matching `pending_target` (`current >= pending_target`) or upgraded `last_seen`
///   (`current > last_seen`): emits `"NanoDock已更新至 v{current}"` toast and persists clean state.
pub(crate) fn evaluate_post_update_notice(
    current: &str,
    last_seen: &str,
    pending_target: &str,
) -> (bool, bool) {
    let Some(cur) = SemVer::parse(current) else {
        return (false, false);
    };
    let clean_cur = cur.to_string();
    let clean_last = last_seen.trim().trim_start_matches('v');
    let clean_pending = pending_target.trim().trim_start_matches('v');

    if let Some(pending) = SemVer::parse(clean_pending)
        && cur >= pending
    {
        return (true, true);
    }
    if let Some(prev) = SemVer::parse(clean_last) {
        if cur.is_newer_than(&prev) {
            return (true, true);
        }
        let needs_persist = !clean_cur.eq_ignore_ascii_case(clean_last);
        return (false, needs_persist);
    }
    // Fresh install or legacy settings without `last_seen_version`: record current silently.
    (false, clean_last.is_empty())
}

fn check_and_notify_post_update(runtime: &ShellRuntime) {
    let (last_seen, pending_target) = {
        let store = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prefs = &store.settings().preferences;
        (
            prefs.last_seen_version.clone(),
            prefs.pending_update_version.clone(),
        )
    };

    let (should_notify, should_persist) =
        evaluate_post_update_notice(CURRENT_VERSION, &last_seen, &pending_target);

    if should_persist {
        let saved = {
            let mut store = runtime
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut cfg = store.settings().clone();
            cfg.preferences.last_seen_version = CURRENT_VERSION.to_owned();
            if should_notify {
                cfg.preferences.pending_update_version.clear();
            }
            if runtime.is_headless {
                *store.settings_mut() = cfg.normalized();
                true
            } else {
                store.update(cfg).is_ok()
            }
        };
        if saved && !runtime.is_headless {
            runtime.record_self_settings_write();
        }
    }

    if should_notify {
        show_update_completed_toast(runtime, CURRENT_VERSION);
    }
}

/// Triggers an immediate manual update check from Settings → About.
pub fn check_for_updates_manual(runtime: &Arc<ShellRuntime>) {
    register_runtime_hooks();
    store_runtime_weak(runtime);
    {
        let guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        if guard.status.is_busy() {
            return;
        }
    }
    let rt = Arc::clone(runtime);
    let _ = std::thread::Builder::new()
        .name("nanodock-update-check".into())
        .spawn(move || {
            run_check(&rt, true);
        });
}

fn set_status_and_refresh(runtime: &ShellRuntime, status: UpdateStatus) {
    sync_update_prompt_status(runtime, &status);
    {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        guard.status = status;
    }
    runtime.refresh_settings_window();
}

pub(crate) fn should_notify_for_version(
    available_version: &str,
    skipped_ver: &str,
    already_reminded: Option<&str>,
    is_manual: bool,
) -> bool {
    if is_manual {
        return false;
    }
    let clean = available_version.trim().trim_start_matches('v');
    let skipped = skipped_ver.trim().trim_start_matches('v');
    if !skipped.is_empty() && clean.eq_ignore_ascii_case(skipped) {
        return false;
    }
    !already_reminded.is_some_and(|r| r.eq_ignore_ascii_case(clean))
}

pub(crate) fn should_auto_install_version(
    available_version: &str,
    skipped_ver: &str,
    auto_install_enabled: bool,
    has_verified_package: bool,
    already_attempted: Option<&str>,
    is_manual: bool,
) -> bool {
    if is_manual || !auto_install_enabled || !has_verified_package {
        return false;
    }
    let clean = available_version.trim().trim_start_matches('v');
    let skipped = skipped_ver.trim().trim_start_matches('v');
    if !skipped.is_empty() && clean.eq_ignore_ascii_case(skipped) {
        return false;
    }
    !already_attempted.is_some_and(|r| r.eq_ignore_ascii_case(clean))
}

fn run_check(runtime: &Arc<ShellRuntime>, manual: bool) {
    let previous_available = {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        if guard.status.is_busy() {
            return;
        }
        let prev = guard.status.available_update().cloned();
        if manual {
            guard.status = UpdateStatus::Checking;
        }
        prev
    };
    if manual {
        runtime.refresh_settings_window();
    }

    match fetch_latest_manifest() {
        Ok(manifest) => {
            let Some(current) = SemVer::parse(CURRENT_VERSION) else {
                set_status_and_refresh(
                    runtime,
                    UpdateStatus::UpToDate {
                        checked_version: CURRENT_VERSION.to_owned(),
                    },
                );
                return;
            };
            let Some(remote) = SemVer::parse(&manifest.version) else {
                if manual {
                    set_status_and_refresh(
                        runtime,
                        UpdateStatus::Error {
                            message: format!("invalid remote version `{}`", manifest.version),
                            last_available: previous_available,
                        },
                    );
                }
                return;
            };

            if remote.is_newer_than(&current) {
                let mode = detect_install_mode();
                let available = AvailableUpdate::from_manifest(manifest, mode);
                let skipped = skipped_version(runtime);
                let auto_install_pref = is_auto_install_enabled(runtime);
                let mut should_auto_install = false;
                let mut should_toast = false;
                {
                    let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
                    if should_auto_install_version(
                        &available.version,
                        &skipped,
                        auto_install_pref,
                        available.has_verified_package(),
                        guard.auto_install_attempted_version.as_deref(),
                        manual,
                    ) {
                        guard.auto_install_attempted_version = Some(available.version.clone());
                        guard.reminded_version = Some(available.version.clone());
                        should_auto_install = true;
                    } else if should_notify_for_version(
                        &available.version,
                        &skipped,
                        guard.reminded_version.as_deref(),
                        manual,
                    ) {
                        guard.reminded_version = Some(available.version.clone());
                        should_toast = true;
                    }
                    // For silent background checks, still surface the available version in Settings
                    // unless the user explicitly skipped it.
                    if manual
                        || skipped.is_empty()
                        || !available.version.eq_ignore_ascii_case(&skipped)
                    {
                        guard.status = UpdateStatus::Available(available.clone());
                    } else {
                        guard.status = UpdateStatus::UpToDate {
                            checked_version: CURRENT_VERSION.to_owned(),
                        };
                    }
                }
                runtime.refresh_settings_window();
                if should_auto_install {
                    if let Err(err) = download_and_install_update(runtime) {
                        shell_win32::log_warn(format!("silent auto-update failed: {err}"));
                    }
                } else if should_toast {
                    show_update_reminder_toast(runtime, &available);
                }
            } else {
                set_status_and_refresh(
                    runtime,
                    UpdateStatus::UpToDate {
                        checked_version: CURRENT_VERSION.to_owned(),
                    },
                );
            }
        }
        Err(err) => {
            shell_win32::log_warn(format!("updater check failed: {err}"));
            if manual {
                set_status_and_refresh(
                    runtime,
                    UpdateStatus::Error {
                        message: err,
                        last_available: previous_available,
                    },
                );
            }
        }
    }
}

/// Downloads the verified update package for the currently available version and launches it.
pub fn download_and_install_update(runtime: &Arc<ShellRuntime>) -> Result<(), String> {
    store_runtime_weak(runtime);
    let available = {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        if guard.status.is_busy() {
            return Ok(());
        }
        let Some(avail) = guard.status.available_update().cloned() else {
            return Err("no available update to download".into());
        };
        if !avail.has_verified_package() {
            let url = sanitize_github_release_url(&avail.release_url);
            drop(guard);
            let _ = shell_win32::open_settings_uri(&url);
            return Ok(());
        }
        guard.status = UpdateStatus::Downloading {
            update: avail.clone(),
            percent: 0,
        };
        avail
    };
    sync_update_prompt_status(
        runtime,
        &UpdateStatus::Downloading {
            update: available.clone(),
            percent: 0,
        },
    );
    runtime.refresh_settings_window();

    let rt = Arc::clone(runtime);
    let _ = std::thread::Builder::new()
        .name("nanodock-update-download".into())
        .spawn(move || {
            let Some(asset) = available.asset.clone() else {
                set_status_and_refresh(
                    &rt,
                    UpdateStatus::Error {
                        message: "missing release asset".into(),
                        last_available: Some(available),
                    },
                );
                return;
            };
            let dest_dir = match updates_cache_dir() {
                Ok(dir) => dir,
                Err(err) => {
                    set_status_and_refresh(
                        &rt,
                        UpdateStatus::Error {
                            message: err,
                            last_available: Some(available),
                        },
                    );
                    return;
                }
            };

            let progress_rt = Arc::clone(&rt);
            let progress_avail = available.clone();
            let downloaded = download_verified_asset(&asset, &dest_dir, move |pct| {
                set_status_and_refresh(
                    &progress_rt,
                    UpdateStatus::Downloading {
                        update: progress_avail.clone(),
                        percent: pct,
                    },
                );
            });

            let staged_path = match downloaded {
                Ok(path) => path,
                Err(err) => {
                    shell_win32::log_warn(format!("updater download failed: {err}"));
                    set_status_and_refresh(
                        &rt,
                        UpdateStatus::Error {
                            message: err,
                            last_available: Some(available),
                        },
                    );
                    return;
                }
            };

            set_status_and_refresh(
                &rt,
                UpdateStatus::Verifying {
                    update: available.clone(),
                },
            );

            // Persist the pending target version right before spawning the installer so the
            // restarted new version displays the "NanoDock已更新至 vX.Y.Z" completion toast.
            record_pending_update_version(&rt, &available.version);

            match spawn_verified_update(&available, &staged_path) {
                Ok(()) => {
                    set_status_and_refresh(
                        &rt,
                        UpdateStatus::Installing {
                            version: available.version.clone(),
                            staged_path,
                        },
                    );
                    std::thread::sleep(Duration::from_millis(250));
                    rt.quit_shell();
                }
                Err(err) => {
                    shell_win32::log_warn(format!("updater launch failed: {err}"));
                    set_status_and_refresh(
                        &rt,
                        UpdateStatus::Error {
                            message: err,
                            last_available: Some(available),
                        },
                    );
                }
            }
        });

    Ok(())
}

/// Persists the currently available version as skipped so future background reminders stay silent.
pub fn skip_available_version(runtime: &ShellRuntime) -> Result<(), String> {
    let version = {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        let Some(avail) = guard.status.available_update().cloned() else {
            return Ok(());
        };
        guard.reminded_version = Some(avail.version.clone());
        guard.status = UpdateStatus::UpToDate {
            checked_version: CURRENT_VERSION.to_owned(),
        };
        avail.version
    };

    {
        let mut store = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut cfg = store.settings().clone();
        cfg.preferences.skipped_update_version = version;
        if runtime.is_headless {
            *store.settings_mut() = cfg.normalized();
        } else {
            store.update(cfg).map_err(|e| e.to_string())?;
        }
    }
    if !runtime.is_headless {
        runtime.record_self_settings_write();
    }
    runtime.refresh_settings_window();
    Ok(())
}

pub(crate) fn sanitize_github_release_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("https://github.com/")
        && !trimmed.bytes().any(|b| b <= 0x20 || b == b'"' || b == b'\'')
    {
        trimmed.to_owned()
    } else {
        RELEASES_PAGE_URL.to_owned()
    }
}

/// Opens either the available release's tag page or the general GitHub Releases page.
pub fn open_release_page() {
    let url = {
        let guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        guard
            .status
            .available_update()
            .map(|u| sanitize_github_release_url(&u.release_url))
            .unwrap_or_else(|| RELEASES_PAGE_URL.to_owned())
    };
    let _ = shell_win32::open_settings_uri(&url);
}

/// Intercepts clicks on NanoDock updater Toast Banners:
/// - Clicking an update-available card opens the centered release-notes dialog (`update_prompt`).
/// - Clicking an update-completed card dismisses it cleanly.
pub fn try_handle_update_toast_click(id: u32, runtime: &ShellRuntime) -> bool {
    let (matched_available, matched_completed, avail, status) = {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        if guard.active_toast_id == Some(id) {
            guard.active_toast_id = None;
            (
                true,
                false,
                guard.status.available_update().cloned(),
                guard.status.clone(),
            )
        } else if guard.completed_toast_id == Some(id) {
            guard.completed_toast_id = None;
            (false, true, None, guard.status.clone())
        } else {
            (false, false, None, UpdateStatus::Idle)
        }
    };

    if matched_available {
        if let (Some(rt), Some(update)) = (upgrade_runtime(), avail)
            && open_update_prompt(&rt, &update, &status)
        {
            return true;
        }
        runtime.open_settings_page(SETTINGS_PAGE_ABOUT);
        return true;
    }
    matched_completed
}

fn dispatch_updater_toast(
    runtime: &ShellRuntime,
    id: u32,
    tag: &str,
    title: String,
    body: String,
    lifetime_secs: f32,
) {
    let locale = runtime.locale();
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let input = ToastBannerInput::new(id, UPDATE_TOAST_AUMID, "NanoDock", title, body)
        .with_tag(tag)
        .with_arrival_time(now_unix)
        .with_icon_rgba(nanodock_app_icon_rgba())
        .with_lifetime_secs(lifetime_secs);

    let policy = ToastPresentationPolicy {
        is_dnd_enabled: runtime.is_do_not_disturb(),
        user_originally_disabled: false,
        user_notification_state_fullscreen_or_presentation: false,
    };

    let controller = toast_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(ctrl) = controller {
        ToastBannerController::submit_banner(&ctrl, runtime, input, policy, None);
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

fn show_update_reminder_toast(runtime: &ShellRuntime, update: &AvailableUpdate) {
    if runtime.is_headless {
        return;
    }
    let (title, body) = build_update_toast_copy(runtime.locale(), &update.tag);
    let id = allocate_update_toast_id();
    {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        guard.active_toast_id = Some(id);
    }
    dispatch_updater_toast(runtime, id, UPDATE_TOAST_TAG, title, body, 8.0);
}

fn show_update_completed_toast(runtime: &ShellRuntime, version: &str) {
    if runtime.is_headless {
        return;
    }
    let (title, body) = build_update_completed_toast_copy(runtime.locale(), version);
    let id = allocate_update_toast_id();
    {
        let mut guard = coordinator().lock().unwrap_or_else(|e| e.into_inner());
        guard.completed_toast_id = Some(id);
    }
    dispatch_updater_toast(runtime, id, UPDATE_DONE_TOAST_TAG, title, body, 6.0);
}

pub(crate) fn build_update_toast_copy(locale: UiLocale, tag: &str) -> (String, String) {
    match locale {
        UiLocale::ZhCn => (
            format!("发现 NanoDock 新版本 {tag}"),
            "点击查看版本更新公告并选择立即更新".into(),
        ),
        UiLocale::ZhTw => (
            format!("發現 NanoDock 新版本 {tag}"),
            "點擊檢視版本更新公告並選擇立即更新".into(),
        ),
        UiLocale::ZhHk => (
            format!("發現 NanoDock 新版本 {tag}"),
            "點擊查看版本更新公告並選擇立即更新".into(),
        ),
        UiLocale::EnUs => (
            format!("NanoDock {tag} is available"),
            "Click to view release notes and update now".into(),
        ),
    }
}

pub(crate) fn build_update_completed_toast_copy(locale: UiLocale, version: &str) -> (String, String) {
    let clean = version.trim().trim_start_matches('v');
    let tag = format!("v{clean}");
    match locale {
        UiLocale::ZhCn => (
            format!("NanoDock已更新至{tag}"),
            "更新已完成，当前已运行最新版本".into(),
        ),
        UiLocale::ZhTw => (
            format!("NanoDock已更新至{tag}"),
            "更新已完成，目前已執行最新版本".into(),
        ),
        UiLocale::ZhHk => (
            format!("NanoDock已更新至{tag}"),
            "更新已完成，現正執行最新版本".into(),
        ),
        UiLocale::EnUs => (
            format!("NanoDock updated to {tag}"),
            "Update complete. You are now running the latest version.".into(),
        ),
    }
}

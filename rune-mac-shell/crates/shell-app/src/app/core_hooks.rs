//! Strongly-typed core shell late-bound hooks replacing legacy `OnceLock` slots on `ShellRuntime`.
//!
//! Backed by a single `RwLock<CoreShellHooks>` (zero `OnceLock`, zero `dyn Any`) so live startup
//! can wire callbacks cleanly and teardown or unit tests can reset them deterministically.

use std::sync::{Arc, RwLock};

use shell_ui::GlobalSurfaceStyle;

use crate::state::SurfaceWakeFn;

/// Callback synchronizing global surface style (`frosted`, `tinted`, `blur`) into auxiliary hosts.
pub(crate) type SurfaceStyleSyncFn = Arc<dyn Fn(GlobalSurfaceStyle) + Send + Sync>;
/// Callback synchronizing a boolean host flag (e.g. screenshot capture policy or taskbar hiding).
pub(crate) type BoolSyncFn = Arc<dyn Fn(bool) + Send + Sync>;

struct CoreShellHooks {
    surface_style_sync: Option<SurfaceStyleSyncFn>,
    notification_service_sync: Option<SurfaceWakeFn>,
    refresh_service_panels: Option<SurfaceWakeFn>,
    populate_empty_desktop: Option<SurfaceWakeFn>,
    dock_screenshot_sync: Option<BoolSyncFn>,
    taskbar_visibility_sync: Option<BoolSyncFn>,
}

static CORE_HOOKS: RwLock<CoreShellHooks> = RwLock::new(CoreShellHooks {
    surface_style_sync: None,
    notification_service_sync: None,
    refresh_service_panels: None,
    populate_empty_desktop: None,
    dock_screenshot_sync: None,
    taskbar_visibility_sync: None,
});

#[cfg(any(test, feature = "feat-widgets"))]
pub(crate) fn set_surface_style_sync(cb: SurfaceStyleSyncFn) {
    CORE_HOOKS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .surface_style_sync = Some(cb);
}

pub(crate) fn sync_surface_style(style: GlobalSurfaceStyle) {
    let cb = CORE_HOOKS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .surface_style_sync
        .clone();
    if let Some(cb) = cb {
        cb(style);
    }
}

pub(crate) fn set_notification_service_sync(cb: SurfaceWakeFn) {
    CORE_HOOKS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .notification_service_sync = Some(cb);
}

pub(crate) fn sync_notification_service() {
    let cb = CORE_HOOKS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .notification_service_sync
        .clone();
    if let Some(cb) = cb {
        cb();
    }
}

pub(crate) fn set_refresh_service_panels(cb: SurfaceWakeFn) {
    CORE_HOOKS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .refresh_service_panels = Some(cb);
}

pub(crate) fn refresh_service_panels() {
    let cb = CORE_HOOKS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .refresh_service_panels
        .clone();
    if let Some(cb) = cb {
        cb();
    }
}

#[cfg(any(test, feature = "feat-widgets"))]
pub(crate) fn set_populate_empty_desktop(cb: SurfaceWakeFn) {
    CORE_HOOKS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .populate_empty_desktop = Some(cb);
}

pub(crate) fn populate_empty_desktop() {
    let cb = CORE_HOOKS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .populate_empty_desktop
        .clone();
    if let Some(cb) = cb {
        cb();
    }
}

pub(crate) fn set_dock_screenshot_sync(cb: BoolSyncFn) {
    CORE_HOOKS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .dock_screenshot_sync = Some(cb);
}

pub(crate) fn sync_dock_screenshots(allow: bool) {
    let cb = CORE_HOOKS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .dock_screenshot_sync
        .clone();
    if let Some(cb) = cb {
        cb(allow);
    }
}

pub(crate) fn set_taskbar_visibility_sync(cb: BoolSyncFn) {
    CORE_HOOKS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .taskbar_visibility_sync = Some(cb);
}

pub(crate) fn sync_taskbar_visibility(hide: bool) {
    let cb = CORE_HOOKS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .taskbar_visibility_sync
        .clone();
    if let Some(cb) = cb {
        cb(hide);
    }
}

/// Clears all core shell late-bound hook slots on deterministic teardown or test cleanup.
pub(crate) fn clear_all() {
    let mut guard = CORE_HOOKS.write().unwrap_or_else(|e| e.into_inner());
    guard.surface_style_sync = None;
    guard.notification_service_sync = None;
    guard.refresh_service_panels = None;
    guard.populate_empty_desktop = None;
    guard.dock_screenshot_sync = None;
    guard.taskbar_visibility_sync = None;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn core_hooks_dispatch_and_reset_cleanly() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_all();

        let style_seen = Arc::new(AtomicBool::new(false));
        let notif_cnt = Arc::new(AtomicUsize::new(0));
        let panel_cnt = Arc::new(AtomicUsize::new(0));
        let pop_cnt = Arc::new(AtomicUsize::new(0));
        let shot_flag = Arc::new(AtomicBool::new(false));
        let tb_flag = Arc::new(AtomicBool::new(false));

        let ss = Arc::clone(&style_seen);
        set_surface_style_sync(Arc::new(move |_| {
            ss.store(true, Ordering::SeqCst);
        }));
        let nc = Arc::clone(&notif_cnt);
        set_notification_service_sync(Arc::new(move || {
            nc.fetch_add(1, Ordering::SeqCst);
        }));
        let pc = Arc::clone(&panel_cnt);
        set_refresh_service_panels(Arc::new(move || {
            pc.fetch_add(1, Ordering::SeqCst);
        }));
        let ec = Arc::clone(&pop_cnt);
        set_populate_empty_desktop(Arc::new(move || {
            ec.fetch_add(1, Ordering::SeqCst);
        }));
        let sf = Arc::clone(&shot_flag);
        set_dock_screenshot_sync(Arc::new(move |v| {
            sf.store(v, Ordering::SeqCst);
        }));
        let tf = Arc::clone(&tb_flag);
        set_taskbar_visibility_sync(Arc::new(move |v| {
            tf.store(v, Ordering::SeqCst);
        }));

        sync_surface_style(GlobalSurfaceStyle::default());
        sync_notification_service();
        refresh_service_panels();
        populate_empty_desktop();
        sync_dock_screenshots(true);
        sync_taskbar_visibility(true);

        assert!(style_seen.load(Ordering::SeqCst));
        assert_eq!(notif_cnt.load(Ordering::SeqCst), 1);
        assert_eq!(panel_cnt.load(Ordering::SeqCst), 1);
        assert_eq!(pop_cnt.load(Ordering::SeqCst), 1);
        assert!(shot_flag.load(Ordering::SeqCst));
        assert!(tb_flag.load(Ordering::SeqCst));

        clear_all();
        sync_notification_service();
        assert_eq!(notif_cnt.load(Ordering::SeqCst), 1);
    }
}

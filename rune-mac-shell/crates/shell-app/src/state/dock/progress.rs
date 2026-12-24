use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

use crate::state::ShellRuntime;
use shell_win32::window_tracker::dock_status::{caption_progress, foreground_progress};

#[derive(Default)]
pub(in crate::state) struct ProgressSample {
    retry: bool,
    hwnd: isize,
    app: String,
    value: Option<u8>,
    queried: Option<Instant>,
}

impl ProgressSample {
    pub(super) fn for_entry(&self, entry: &shell_win32::DockAppEntry) -> Option<u8> {
        if entry.app_id == self.app && entry.hwnds.contains(&self.hwnd) {
            self.value
        } else {
            None
        }
    }
}

impl ShellRuntime {
    pub fn refresh_dock_progress(self: &Arc<Self>, tracker_event: bool) {
        static BUSY: AtomicBool = AtomicBool::new(false);
        if self.is_headless || !self.stores.settings_store.try_lock().is_ok_and(|s| s.settings().dock_progress) {
            return;
        }
        let hwnd = self.active_foreground_hwnd.load(Ordering::Acquire);
        let mut sample = self.dock_progress_sample.lock().unwrap_or_else(|e| e.into_inner());
        if !tracker_event && !sample.retry && (sample.hwnd != hwnd || sample.value.is_none()) {
            return;
        }
        if sample.hwnd == hwnd && sample.queried.is_some_and(|t| t.elapsed() < Duration::from_millis(850)) {
            return;
        }
        let entries = self.dock_entries.read().unwrap_or_else(|e| e.into_inner());
        let entry = entries.iter().find(|entry| entry.hwnds.contains(&hwnd));
        let Some(entry) = entry.filter(|e| !e.windows.iter().any(|w| caption_progress(&w.title).is_some())) else {
            *sample = ProgressSample::default();
            return;
        };
        let app = entry.app_id.clone();
        drop(entries);
        let runtime = Arc::downgrade(self);
        let scheduled = crate::os_services::thread_pool::submit_mta_single_flight(&BUSY, move || {
            let value = foreground_progress(hwnd).filter(|n| *n < 100);
            let Some(rt) = runtime.upgrade() else { return };
            if rt.active_foreground_hwnd.load(Ordering::Acquire) != hwnd
                || !rt.stores.settings_store.lock().is_ok_and(|s| s.settings().dock_progress) {
                return;
            }
            let mut sample = rt.dock_progress_sample.lock().unwrap_or_else(|e| e.into_inner());
            if sample.hwnd != hwnd || (sample.app == app && sample.value == value) { return; }
            sample.app.clone_from(&app);
            sample.value = value;
            drop(sample);
            let live = Arc::downgrade(&rt);
            rt.windows.dock_handle.update_if(move |state, _| {
                let Some(rt) = live.upgrade() else { return false };
                let current = rt.dock_progress_sample.lock().unwrap_or_else(|e| e.into_inner());
                if current.hwnd != hwnd || current.app != app || current.value != value { return false; }
                let Some(index) = state.find_live_app_index(&app) else { return false };
                let item = &mut state.items[index];
                if item.progress_percent == value { return false; }
                item.progress_percent = value;
                true
            });
            rt.wake_dock_surface();
        });
        if scheduled {
            if sample.hwnd != hwnd {
                *sample = ProgressSample::default();
            }
            sample.hwnd = hwnd;
            sample.queried = Some(Instant::now());
        }
        sample.retry = !scheduled;
    }
}

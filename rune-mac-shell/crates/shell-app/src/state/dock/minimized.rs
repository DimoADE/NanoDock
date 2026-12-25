//! Short-lived window tiles. The app stays in the launch group and keeps all its
//! windows so that hovering the application still offers every window.
//!
//! Also supports close-to-tray / background-resident applications whose window was closed without
//! exiting the process, preserving their last-visible thumbnail across `SW_HIDE` / window destroy
//! until the process genuinely exits.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::{Duration, Instant};

use crate::genie_actor::GenieActorClient;
use crate::state::runtime::{ClosedAppPreview, ShellRuntime};
use rune::Pixels;
use shell_ui::DockItemState;
use shell_win32::{
    DockAppEntry, DockWindowItem, capture_window_bgra, capture_window_rgba_thumbnail,
    downscale_bgra_to_rgba_thumbnail,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, IsWindowVisible,
};

/// Prefix for minimized Dock tiles backed by a close-to-tray / background-resident application.
pub const MINIMIZED_BG_APP_PREFIX: &str = "rune:minimized:bg:";

/// Checks in O(1) Win32 calls whether a cached close-to-tray (`SW_HIDE`) main window still exists
/// under the same PID and remains hidden.
fn is_hidden_main_window_still_alive(hwnd: isize, expected_pid: u32, headless: bool) -> bool {
    if hwnd == 0 || expected_pid == 0 {
        return false;
    }
    if headless {
        return true;
    }
    let h = HWND(hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(h)).as_bool() } || unsafe { IsWindowVisible(h).as_bool() } {
        return false;
    }
    let mut cur_pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(h, Some(&mut cur_pid)) };
    tid != 0 && cur_pid == expected_pid
}

/// Pure helper appending both classic `IsIconic` minimized tiles and close-to-tray background
/// tiles while omitting any window hidden by `should_hide_minimized` (e.g. owned by Stage Manager).
pub(super) fn append_minimized_windows_with_bg(
    entries: &mut Vec<DockAppEntry>,
    group: bool,
    bg_previews: &HashMap<String, ClosedAppPreview>,
    mut should_hide_minimized: impl FnMut(isize) -> bool,
) {
    let mut tiles: Vec<DockAppEntry> = Vec::new();
    for app in entries.iter() {
        if app.app_id.starts_with("rune:") {
            continue;
        }
        let start = tiles.len();
        let mut added_iconic = false;
        for window in &app.windows {
            if !window.is_minimized || window.hwnd == 0 || should_hide_minimized(window.hwnd) {
                continue;
            }
            added_iconic = true;
            if group && let Some(tile) = tiles.get_mut(start) {
                tile.title = app.title.clone();
                tile.windows.push(window.clone());
                tile.hwnds.push(window.hwnd);
                continue;
            }
            tiles.push(DockAppEntry {
                app_id: format!("rune:minimized:{}", window.hwnd),
                title: if window.title.trim().is_empty() {
                    app.title.clone()
                } else {
                    window.title.clone()
                },
                exe_path: app.exe_path.clone(),
                launch_path: None,
                hwnds: vec![window.hwnd],
                windows: vec![window.clone()],
                is_pinned: false,
                is_running: false,
                is_active: false,
                is_flashing: false,
                unread_count: 0,
                first_seen_seq: app.first_seen_seq,
            });
        }
        if !added_iconic
            && app.windows.is_empty()
            && let Some(bg) = bg_previews.get(&app.app_id.trim().to_ascii_lowercase())
            && (bg.hwnd == 0 || !should_hide_minimized(bg.hwnd))
        {
            let title = if bg.title.trim().is_empty() {
                app.title.clone()
            } else {
                bg.title.clone()
            };
            let hwnds = if bg.hwnd != 0 { vec![bg.hwnd] } else { Vec::new() };
            let win = DockWindowItem {
                hwnd: bg.hwnd,
                title: title.clone(),
                is_minimized: true,
                is_active: false,
            };
            tiles.push(DockAppEntry {
                app_id: format!("{MINIMIZED_BG_APP_PREFIX}{}", app.app_id),
                title,
                exe_path: app.exe_path.clone(),
                launch_path: app.launch_path.clone(),
                hwnds,
                windows: vec![win],
                is_pinned: false,
                is_running: false,
                is_active: false,
                is_flashing: false,
                unread_count: 0,
                first_seen_seq: app.first_seen_seq,
            });
        }
    }
    entries.extend(tiles);
}

impl ShellRuntime {
    pub fn prepare_window_preview(&self, hwnd: isize) {
        let client = self.genie_client().filter(|c| !c.are_animations_disabled());
        // A dedicated small copy outlives eviction from the animation cache.
        // This runs on the debounced foreground worker, before IsIconic flips.
        // For in-process DirectComposition/DX12 windows, prefer WGC directly to avoid blank
        // PrintWindow frames or same-process WM_PRINT re-entrancy. For external GPU/CEF/Electron
        // windows, fall back to one-shot WGC when PrintWindow returns blank frames.
        let snapshot = if shell_win32::is_own_app_window(hwnd) {
            crate::os_services::live_window_capture::capture_single_bgra_frame(
                hwnd,
                Duration::from_millis(160),
            )
            .or_else(|| capture_window_bgra(hwnd))
        } else {
            capture_window_bgra(hwnd).or_else(|| {
                crate::os_services::live_window_capture::capture_single_bgra_frame(
                    hwnd,
                    Duration::from_millis(120),
                )
            })
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        if let Some((w, h, rgba)) = downscale_bgra_to_rgba_thumbnail(&snapshot, 384, 260) {
            self.remember_window_preview(hwnd, w, h, rgba);
        }
        if let Some(client) = client {
            client.cache_pre_capture(hwnd, snapshot);
        }
    }

    pub fn remember_window_preview(&self, hwnd: isize, w: u32, h: u32, rgba: Vec<u8>) {
        let (image, pending_tile) = {
            let mut cache = self.window_fan.previews.lock().unwrap_or_else(|e| e.into_inner());
            let preview = cache.entry(hwnd).or_default();
            (preview.pixels.clone(), preview.retry_at.take().is_some())
        };
        image.set(w, h, rgba);
        // Mirror the lightweight `Arc`-backed `Pixels` handle into `app_previews` so close-to-tray
        // apps retain their last-visible window frame without extra copies or capture work.
        let owner_meta = {
            let entries = self.dock_entries.read().unwrap_or_else(|e| e.into_inner());
            entries.iter().find_map(|entry| {
                if entry.app_id.starts_with("rune:") {
                    return None;
                }
                if let Some(win) = entry.windows.iter().find(|w| w.hwnd == hwnd) {
                    let title = if win.title.trim().is_empty() {
                        entry.title.clone()
                    } else {
                        win.title.clone()
                    };
                    Some((entry.app_id.trim().to_ascii_lowercase(), title))
                } else if entry.hwnds.contains(&hwnd) {
                    Some((entry.app_id.trim().to_ascii_lowercase(), entry.title.clone()))
                } else {
                    None
                }
            })
        };
        if let Some((app_key, title)) = owner_meta
            && !app_key.is_empty()
        {
            let mut app_cache = self
                .window_fan
                .app_previews
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            app_cache.insert(
                app_key,
                ClosedAppPreview {
                    hwnd,
                    title,
                    pixels: image,
                },
            );
        }
        // A window can minimize while its foreground capture is still finishing.
        if pending_tile {
            self.windows.dock_handle.update(|_, _| {});
        }
    }

    /// Returns a preview descriptor when `entry` has no open taskbar windows yet its process is
    /// still alive in the background (tray-resident or holding a live `SW_HIDE` main window).
    /// When `require_prior_window` is `true` (used by the separate Dock minimized-tile zone), only
    /// apps whose window was actually opened & closed in this session are surfaced so silent
    /// startup tray daemons never clutter the minimized strip.
    pub(crate) fn closed_window_preview_for_entry_with_trays(
        &self,
        entry: &DockAppEntry,
        trays: &[shell_win32::TrayIconEntry],
        require_prior_window: bool,
    ) -> Option<ClosedAppPreview> {
        if entry.is_running
            || !entry.windows.is_empty()
            || entry.app_id.starts_with("rune:")
            || shell_ui::is_virtual_apps_launcher_id(&entry.app_id)
        {
            return None;
        }
        let cached_main = self.lookup_cached_main_window_for_entry(entry).filter(|rec| {
            is_hidden_main_window_still_alive(rec.hwnd, rec.pid, self.is_headless)
        });
        let tray_alive = Self::is_entry_tray_resident_any_with_trays(entry, trays);
        if !tray_alive && cached_main.is_none() {
            return None;
        }
        let app_key = entry.app_id.trim().to_ascii_lowercase();
        let cached_preview = self
            .window_fan
            .app_previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&app_key)
            .cloned();
        if require_prior_window && cached_main.is_none() && cached_preview.is_none() {
            return None;
        }
        let hwnd = cached_main
            .map(|r| r.hwnd)
            .or_else(|| cached_preview.as_ref().map(|p| p.hwnd))
            .unwrap_or(0);
        let title = cached_preview
            .as_ref()
            .map(|p| p.title.clone())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| entry.title.clone());
        let pixels = cached_preview
            .map(|p| p.pixels)
            .unwrap_or_default();
        Some(ClosedAppPreview {
            hwnd,
            title,
            pixels,
        })
    }

    pub(crate) fn closed_window_preview_for_entry(
        &self,
        entry: &DockAppEntry,
        require_prior_window: bool,
    ) -> Option<ClosedAppPreview> {
        let trays = self.tray_entries_snapshot();
        self.closed_window_preview_for_entry_with_trays(entry, &trays, require_prior_window)
    }

    pub(super) fn append_minimized_and_closed_windows(
        &self,
        entries: &mut Vec<DockAppEntry>,
        group: bool,
    ) {
        let trays = self.tray_entries_snapshot();
        let mut bg_previews = HashMap::new();
        for app in entries.iter() {
            if let Some(bg) = self.closed_window_preview_for_entry_with_trays(app, &trays, true) {
                bg_previews.insert(app.app_id.trim().to_ascii_lowercase(), bg);
            }
        }
        let stage_manager = self.stage_manager_handle();
        append_minimized_windows_with_bg(entries, group, &bg_previews, |hwnd| {
            crate::features::stage_manager_bridge::should_suppress_dock_minimized_tile(self, hwnd)
                || stage_manager
                    .as_ref()
                    .is_some_and(|sm| sm.is_enabled_and_hides_from_dock_minimized(hwnd))
        });
    }

    pub(crate) fn set_window_fan_bg_target(&self, target: Option<(isize, String)>) {
        *self
            .window_fan
            .active_bg_preview
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = target;
    }

    pub(crate) fn take_window_fan_bg_app_id(&self, hwnd: isize) -> Option<String> {
        let mut guard = self
            .window_fan
            .active_bg_preview
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_some_and(|(h, _)| *h == hwnd) {
            guard.take().map(|(_, app_id)| app_id)
        } else {
            None
        }
    }

    pub fn foreground_preview(&self, hwnd: isize) -> Option<Pixels> {
        self.window_fan
            .previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&hwnd)
            .map(|preview| preview.pixels.clone())
            .filter(|image| image.size().0 > 0)
    }

    pub(crate) fn load_minimized_preview(
        hwnd: isize,
        client: Option<&GenieActorClient>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        client
            .and_then(|client| client.load_preview_snapshot(hwnd))
            .and_then(|snapshot| downscale_bgra_to_rgba_thumbnail(&snapshot, 384, 260))
            .or_else(|| capture_window_rgba_thumbnail(hwnd, 384, 260))
            .or_else(|| {
                crate::os_services::live_window_capture::capture_minimized_dwm_thumbnail_rgba(
                    hwnd,
                    384,
                    260,
                    Duration::from_millis(260),
                )
            })
    }

    pub(super) fn attach_minimized_previews(
        &self,
        entries: &[DockAppEntry],
        items: &mut [DockItemState],
    ) {
        let trays = self.tray_entries_snapshot();
        let mut live_app_keys: HashSet<String> = HashSet::new();
        for e in entries {
            if e.app_id.starts_with("rune:") {
                continue;
            }
            let alive = !e.windows.is_empty()
                || Self::is_entry_tray_resident_any_with_trays(e, &trays)
                || self.lookup_cached_main_window_for_entry(e).is_some_and(|rec| {
                    is_hidden_main_window_still_alive(rec.hwnd, rec.pid, self.is_headless)
                });
            if alive {
                live_app_keys.insert(e.app_id.trim().to_ascii_lowercase());
            }
        }
        let retained_bg_hwnds: HashSet<isize> = {
            let mut app_cache = self
                .window_fan
                .app_previews
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            app_cache.retain(|k, _| live_app_keys.contains(k));
            app_cache
                .values()
                .filter_map(|p| (p.hwnd != 0).then_some(p.hwnd))
                .collect()
        };

        let mut cache = self
            .window_fan
            .previews
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.retain(|hwnd, _| {
            retained_bg_hwnds.contains(hwnd) || entries.iter().any(|e| e.hwnds.contains(hwnd))
        });
        let app_cache = self
            .window_fan
            .app_previews
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (entry, item) in entries.iter().zip(items) {
            if let Some(bg_app_id) = entry.app_id.strip_prefix(MINIMIZED_BG_APP_PREFIX) {
                item.unread_count = 0;
                item.progress_percent = None;
                item.is_background_tray_resident = false;
                if let Some(preview) = app_cache.get(&bg_app_id.trim().to_ascii_lowercase())
                    && preview.pixels.size().0 > 0
                {
                    item.icon = preview.pixels.clone();
                }
                continue;
            }
            if !entry.app_id.starts_with("rune:minimized:") {
                continue;
            }
            let Some(&hwnd) = entry.hwnds.first() else {
                continue;
            };
            item.unread_count = 0;
            item.progress_percent = None;
            item.is_background_tray_resident = false;
            let now = Instant::now();
            let preview = cache.entry(hwnd).or_default();
            item.icon = preview.pixels.clone();
            if item.icon.size().0 > 0 || preview.retry_at.is_some_and(|at| now < at) || self.is_headless {
                continue;
            }
            preview.retry_at = Some(now + Duration::from_secs(3));
            let target = item.icon.clone();
            let client = self.genie_client();
            let dock = self.windows.dock_handle.clone();
            crate::os_services::thread_pool::submit_mta(move || {
                if let Some((w, h, rgba)) = Self::load_minimized_preview(hwnd, client.as_ref())
                    && target.size().0 == 0
                {
                    target.set(w, h, rgba);
                    dock.update(|_, _| {});
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_app_with_minimized(hwnds: &[isize]) -> DockAppEntry {
        DockAppEntry {
            app_id: "notepad".to_owned(),
            title: "Notepad".to_owned(),
            exe_path: None,
            launch_path: None,
            hwnds: hwnds.to_vec(),
            windows: hwnds
                .iter()
                .map(|&hwnd| DockWindowItem {
                    hwnd,
                    title: format!("Doc {hwnd}"),
                    is_minimized: true,
                    is_active: false,
                })
                .collect(),
            is_pinned: true,
            is_running: true,
            is_active: false,
            is_flashing: false,
            unread_count: 0,
            first_seen_seq: 1,
        }
    }

    #[test]
    fn stage_manager_owned_iconic_windows_are_omitted_from_dock_minimized_strip() {
        let mut entries = vec![sample_app_with_minimized(&[101, 202])];
        let bg = HashMap::new();
        append_minimized_windows_with_bg(&mut entries, false, &bg, |hwnd| hwnd == 101);
        let tile_ids: Vec<&str> = entries
            .iter()
            .filter(|e| e.app_id.starts_with("rune:minimized:"))
            .map(|e| e.app_id.as_str())
            .collect();
        assert_eq!(tile_ids, vec!["rune:minimized:202"]);

        // Grouped mode also excludes Stage Manager owned HWNDs completely.
        let mut grouped = vec![sample_app_with_minimized(&[101])];
        append_minimized_windows_with_bg(&mut grouped, true, &bg, |hwnd| hwnd == 101);
        assert!(grouped.iter().all(|e| !e.app_id.starts_with("rune:minimized:")));
    }
}

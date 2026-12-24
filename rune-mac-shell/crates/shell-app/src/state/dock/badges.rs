//! Dock unread badge annotations and wallpaper-adaptive running dot contrast.

use std::sync::atomic::Ordering;

use shell_ui::next_dark_running_dots_for_luma;
use shell_win32::{
    ActionCenterToast, DockAppEntry, compute_bgra_mean_luma, compute_unread_badge_count,
    current_windows_filetime, notification_app_id_matches_dock, query_action_center_toasts,
};

use crate::os_services::wpn::wpndb::{ActionCenterBadge, query_action_center_badges};
use crate::state::runtime::ShellRuntime;

/// Computes mean BT.709 luminance `[0.0, 1.0]` over the bottom 15% strip of a top-down 32bpp
/// `BGRA` wallpaper buffer (`width x height`), matching the region directly behind the Dock.
pub fn compute_wallpaper_bottom_strip_luma(bgra: &[u8], width: u32, height: u32) -> Option<f32> {
    if width == 0 || height == 0 {
        return None;
    }
    let row_bytes = (width as usize).checked_mul(4)?;
    let total_bytes = row_bytes.checked_mul(height as usize)?;
    if bgra.len() < total_bytes {
        return None;
    }
    let strip_rows = ((height as f32 * 0.15).ceil() as usize).clamp(1, height as usize);
    let start_row = (height as usize).saturating_sub(strip_rows);
    let start_byte = start_row.checked_mul(row_bytes)?;
    Some(compute_bgra_mean_luma(&bgra[start_byte..total_bytes]))
}

fn entry_exe_stem(entry: &DockAppEntry) -> Option<String> {
    if let Some(stem) = entry
        .exe_path
        .as_deref()
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(stem.to_ascii_lowercase());
    }
    if let Some(lp) = entry.launch_path.as_deref()
        && lp
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        && let Some(stem) = lp.file_stem().and_then(|s| s.to_str()).map(str::trim)
        && !stem.is_empty()
    {
        return Some(stem.to_ascii_lowercase());
    }
    let id_leaf = entry
        .app_id
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("");
    id_leaf
        .strip_suffix(".exe")
        .or_else(|| id_leaf.strip_suffix(".EXE"))
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

fn max_wpn_badge_for_entry(
    app_id: &str,
    exe_stem: Option<&str>,
    badges: &[ActionCenterBadge],
) -> u32 {
    badges
        .iter()
        .filter(|b| b.count > 0 && notification_app_id_matches_dock(&b.app_id, app_id, exe_stem))
        .map(|b| b.count)
        .max()
        .unwrap_or(0)
        .min(999)
}

fn entry_has_blinking_tray(
    entry: &DockAppEntry,
    exe_stem: Option<&str>,
    trays: &[shell_win32::TrayIconEntry],
) -> bool {
    trays.iter().any(|t| {
        if !t.is_blinking {
            return false;
        }
        if !t.exe_name.trim().is_empty() {
            let tray_key = format!("tray:{}", t.exe_name.trim());
            if notification_app_id_matches_dock(&tray_key, &entry.app_id, exe_stem) {
                return true;
            }
        }
        false
    })
}

impl ShellRuntime {
    /// Computes live `unread_count` values (window titles + unseen Action Center toasts + WPN
    /// `Type = 'badge'` counts + blinking tray icon notifications) on `entries` and advances the
    /// seen watermark for the foreground app owning `foreground_hwnd`.
    pub fn annotate_dock_unread_counts(
        &self,
        entries: &mut [DockAppEntry],
        foreground_hwnd: isize,
    ) -> bool {
        if !self.dock_badges_enabled() {
            let mut changed = false;
            for entry in entries.iter_mut() {
                if entry.unread_count != 0 {
                    entry.unread_count = 0;
                    changed = true;
                }
            }
            return changed;
        }

        let mut seen = self.stores.badge_seen.lock().unwrap_or_else(|e| e.into_inner());
        let toasts = self
            .telemetry.latest_toasts
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let wpn_badges = self
            .telemetry.latest_wpn_badges
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let trays = self.tray_entries_snapshot();

        let fg_is_external = foreground_hwnd != 0 && !self.is_own_hwnd(foreground_hwnd);
        if fg_is_external {
            for entry in entries.iter() {
                let owns_fg = entry.is_active
                    || entry.hwnds.contains(&foreground_hwnd)
                    || entry.windows.iter().any(|w| w.hwnd == foreground_hwnd);
                if owns_fg {
                    let stem = entry_exe_stem(entry);
                    // Only advance and persist `badge_seen.json` when the foreground app actually
                    // has unseen Action Center toasts to acknowledge — never rewrite disk every 3s
                    // at idle!
                    if seen.count_unseen_for_app(&entry.app_id, stem.as_deref(), &toasts) > 0 {
                        let now_ft = current_windows_filetime();
                        seen.mark_seen(&entry.app_id, now_ft);
                        if let Some(ref stem) = stem {
                            seen.mark_seen(stem, now_ft);
                        }
                    }
                    break;
                }
            }
        }

        let mut changed = false;
        for entry in entries.iter_mut() {
            let owns_fg = fg_is_external
                && (entry.is_active
                    || entry.hwnds.contains(&foreground_hwnd)
                    || entry.windows.iter().any(|w| w.hwnd == foreground_hwnd));
            let titles: Vec<&str> = entry.windows.iter().map(|w| w.title.as_str()).collect();
            let exe_stem = entry_exe_stem(entry);
            let base = compute_unread_badge_count(
                &titles,
                &entry.app_id,
                exe_stem.as_deref(),
                &toasts,
                &seen,
            );
            let wpn_badge =
                max_wpn_badge_for_entry(&entry.app_id, exe_stem.as_deref(), &wpn_badges);
            let tray_blink = if !owns_fg && entry_has_blinking_tray(entry, exe_stem.as_deref(), &trays)
            {
                1
            } else {
                0
            };
            let next = base.max(wpn_badge).max(tray_blink).min(999);
            if entry.unread_count != next {
                entry.unread_count = next;
                changed = true;
            }
        }
        changed
    }

    /// Refreshes Action Center toasts and WPN `Type = 'badge'` counts (`wpndatabase.db`) off the
    /// UI thread and updates Dock badge counts in place when changed.
    pub fn refresh_action_center_badges(&self) {
        if !self.dock_badges_enabled() {
            return;
        }
        let prefs = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .clone();
        if prefs.notifications {
            let mut next_toasts = query_action_center_toasts();
            next_toasts.retain(|item| prefs.allows_notification(&item.app_id, ""));
            let mut next_badges = query_action_center_badges();
            next_badges.retain(|item| prefs.allows_notification(&item.app_id, ""));
            {
                let mut guard = self
                    .telemetry.latest_wpn_badges
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                *guard = next_badges;
            }
            self.apply_latest_toasts_to_dock_badges(next_toasts);
        }
    }

    /// Refreshes live WPN `Type = 'badge'` rows from `wpndatabase.db` (called on MTA WPN events)
    /// and syncs Dock badges in place if any app's count changed.
    pub fn refresh_wpn_badges_from_db(&self) {
        if !self.dock_badges_enabled() {
            return;
        }
        let prefs = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .clone();
        if !prefs.notifications {
            return;
        }
        let mut next_badges = query_action_center_badges();
        next_badges.retain(|item| prefs.allows_notification(&item.app_id, ""));
        {
            let mut guard = self
                .telemetry.latest_wpn_badges
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if *guard == next_badges {
                return;
            }
            *guard = next_badges;
        }
        self.resync_dock_badges_in_place();
    }

    /// Event-driven Dock unread badge update derived directly from in-memory
    /// [`crate::os_services::SystemNotificationItem`]s (zero SQLite reads, 0 Hz idle polling).
    pub fn sync_dock_badges_from_notifications(
        &self,
        items: &[crate::os_services::SystemNotificationItem],
    ) {
        if !self.dock_badges_enabled() {
            return;
        }
        let prefs = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .clone();
        let next_toasts: Vec<ActionCenterToast> = items
            .iter()
            .filter(|it| prefs.allows_notification(&it.app_id, &it.app_name))
            .filter_map(|it| {
                let app_id = it.app_id.trim().to_ascii_lowercase();
                (!app_id.is_empty()).then_some(ActionCenterToast {
                    app_id,
                    arrival_time: it.creation_filetime,
                })
            })
            .collect();
        self.apply_latest_toasts_to_dock_badges(next_toasts);
    }

    /// Recomputes live Dock unread counts from all current signals (window titles, toasts, WPN
    /// badges, and blinking tray icons) and pushes any delta to `DockState` keyed by `app_id`.
    pub fn resync_dock_badges_in_place(&self) {
        let fg = self.active_foreground_hwnd.load(Ordering::Acquire);
        let updated_counts: Option<Vec<(String, u32)>> = {
            let mut entries = self
                .dock_entries
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if self.annotate_dock_unread_counts(&mut entries, fg) {
                Some(
                    entries
                        .iter()
                        .map(|e| (e.app_id.clone(), e.unread_count))
                        .collect(),
                )
            } else {
                None
            }
        };
        if let Some(counts) = updated_counts {
            self.windows.dock_handle
                .update_if(move |state, _| state.sync_unread_counts_by_app_id(&counts));
            self.wake_dock_surface();
        }
    }

    fn apply_latest_toasts_to_dock_badges(&self, next_toasts: Vec<ActionCenterToast>) {
        {
            let mut guard = self
                .telemetry.latest_toasts
                .write()
                .unwrap_or_else(|e| e.into_inner());
            *guard = next_toasts;
        }
        self.resync_dock_badges_in_place();
    }

    /// Applies wallpaper bottom-strip luminance `mean_luma` via `> 0.53` / `<= 0.45` hysteresis,
    /// updates `use_dark_running_dots`, and pushes into the singleton `DockState`.
    pub fn update_running_dot_contrast_for_luma(&self, mean_luma: f32) -> bool {
        let prev = self.use_dark_running_dots.load(Ordering::Acquire);
        let next = next_dark_running_dots_for_luma(prev, mean_luma);
        self.use_dark_running_dots.store(next, Ordering::Release);
        self.windows.dock_handle.update_if(move |state, _| {
            let before = state.use_dark_running_dots;
            let after = state.update_running_dot_contrast_for_luma(mean_luma);
            before != after
        });
        if prev != next {
            self.wake_dock_surface();
        }
        next
    }
}

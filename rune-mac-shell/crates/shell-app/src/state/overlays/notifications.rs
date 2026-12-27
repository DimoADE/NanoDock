//! Notification Center group state, WPN ingestion, dismissal, icon fallback warming,
//! and click activation dispatch.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use shell_ui::{RgbaImage, is_virtual_apps_launcher_id};
use shell_win32::{
    DockAppEntry, SpotlightEntry, TrayClickKind, current_windows_filetime, focus_specific_hwnd,
    forward_tray_click, open_settings_uri, restore_or_reopen_hwnd,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};

use super::notification_match::{
    NotificationActivatePlan, match_catalog_entry_for_notification,
    match_dock_entry_for_notification, plan_notification_activation,
};
use crate::state::runtime::ShellRuntime;

type FallbackMemoKey = (String, Option<String>, String, String);

struct DockFallbackIndex {
    entries: Vec<DockAppEntry>,
    by_app_id: HashMap<String, usize>,
}

impl DockFallbackIndex {
    fn new(entries: Vec<DockAppEntry>) -> Self {
        let mut by_app_id = HashMap::with_capacity(entries.len());
        for (idx, entry) in entries.iter().enumerate() {
            if is_virtual_apps_launcher_id(&entry.app_id) {
                continue;
            }
            let key = entry.app_id.trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            by_app_id
                .entry(key)
                .and_modify(|existing: &mut usize| {
                    if entries[*existing].hwnds.is_empty() && !entry.hwnds.is_empty() {
                        *existing = idx;
                    }
                })
                .or_insert(idx);
        }
        Self { entries, by_app_id }
    }

    fn match_entry(
        &self,
        item: &crate::os_services::SystemNotificationItem,
    ) -> Option<&DockAppEntry> {
        let app_id_low = item.app_id.trim().to_ascii_lowercase();
        if !app_id_low.is_empty()
            && let Some(&idx) = self.by_app_id.get(&app_id_low)
        {
            return Some(&self.entries[idx]);
        }
        if let Some(ref parent) = item.parent_id {
            let parent_low = parent.trim().to_ascii_lowercase();
            if !parent_low.is_empty()
                && let Some(&idx) = self.by_app_id.get(&parent_low)
            {
                return Some(&self.entries[idx]);
            }
        }
        match_dock_entry_for_notification(item, &self.entries)
    }
}

struct CatalogFallbackIndex {
    entries: Vec<SpotlightEntry>,
    by_id_or_aumid: HashMap<String, usize>,
}

impl CatalogFallbackIndex {
    fn new(entries: Vec<SpotlightEntry>) -> Self {
        let mut by_id_or_aumid = HashMap::with_capacity(entries.len().saturating_mul(2));
        for (idx, entry) in entries.iter().enumerate() {
            let id_low = entry.id.trim().to_ascii_lowercase();
            if !id_low.is_empty() {
                by_id_or_aumid.entry(id_low).or_insert(idx);
            }
            if let Some(ref aumid) = entry.aumid {
                let aumid_low = aumid.trim().to_ascii_lowercase();
                if !aumid_low.is_empty() {
                    by_id_or_aumid.entry(aumid_low).or_insert(idx);
                }
            }
        }
        Self {
            entries,
            by_id_or_aumid,
        }
    }

    fn match_entry(
        &self,
        item: &crate::os_services::SystemNotificationItem,
    ) -> Option<&SpotlightEntry> {
        let app_id_low = item.app_id.trim().to_ascii_lowercase();
        if !app_id_low.is_empty()
            && let Some(&idx) = self.by_id_or_aumid.get(&app_id_low)
        {
            return Some(&self.entries[idx]);
        }
        if let Some(ref parent) = item.parent_id {
            let parent_low = parent.trim().to_ascii_lowercase();
            if !parent_low.is_empty()
                && let Some(&idx) = self.by_id_or_aumid.get(&parent_low)
            {
                return Some(&self.entries[idx]);
            }
        }
        match_catalog_entry_for_notification(item, &self.entries)
    }
}

/// Reusable per-batch notification icon fallback context that snapshots `dock_entries` and the
/// launcher app catalog at most once (lazily on first fallback miss) and memoizes lookups across
/// notifications sharing the same source app, avoiding O(N * M) lock/clone storms on the UI thread.
pub(crate) struct NotificationIconFallbackContext<'a> {
    runtime: &'a ShellRuntime,
    dock_index: OnceCell<DockFallbackIndex>,
    catalog_index: OnceCell<Option<CatalogFallbackIndex>>,
    resolved_memo: RefCell<HashMap<FallbackMemoKey, Option<RgbaImage>>>,
}

impl<'a> NotificationIconFallbackContext<'a> {
    fn new(runtime: &'a ShellRuntime) -> Self {
        Self {
            runtime,
            dock_index: OnceCell::new(),
            catalog_index: OnceCell::new(),
            resolved_memo: RefCell::new(HashMap::new()),
        }
    }

    fn with_catalog(runtime: &'a ShellRuntime, catalog: Vec<SpotlightEntry>) -> Self {
        let catalog_index = OnceCell::new();
        let _ = catalog_index.set(Some(CatalogFallbackIndex::new(catalog)));
        Self {
            runtime,
            dock_index: OnceCell::new(),
            catalog_index,
            resolved_memo: RefCell::new(HashMap::new()),
        }
    }

    fn dock_index(&self) -> &DockFallbackIndex {
        self.dock_index.get_or_init(|| {
            let entries = self
                .runtime
                .dock_entries
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            DockFallbackIndex::new(entries)
        })
    }

    fn catalog_index(&self) -> Option<&CatalogFallbackIndex> {
        self.catalog_index
            .get_or_init(|| {
                self.runtime
                    .spotlight_indexer
                    .as_ref()
                    .map(|idx| CatalogFallbackIndex::new(idx.list_launcher_apps_snapshot()))
            })
            .as_ref()
    }

    fn match_catalog_entry(
        &self,
        item: &crate::os_services::SystemNotificationItem,
    ) -> Option<&SpotlightEntry> {
        self.catalog_index()?.match_entry(item)
    }

    pub(crate) fn resolve_fallback_icon(
        &self,
        item: &crate::os_services::SystemNotificationItem,
    ) -> Option<RgbaImage> {
        let memo_key: FallbackMemoKey = (
            item.app_id.trim().to_ascii_lowercase(),
            item.parent_id
                .as_deref()
                .map(|p| p.trim().to_ascii_lowercase()),
            item.app_name.trim().to_ascii_lowercase(),
            item.attribution.trim().to_ascii_lowercase(),
        );
        if let Some(cached) = self.resolved_memo.borrow().get(&memo_key) {
            return cached.clone();
        }

        let resolved = self.resolve_fallback_icon_uncached(item);
        self.resolved_memo
            .borrow_mut()
            .insert(memo_key, resolved.clone());
        resolved
    }

    fn resolve_fallback_icon_uncached(
        &self,
        item: &crate::os_services::SystemNotificationItem,
    ) -> Option<RgbaImage> {
        if !item.app_id.is_empty()
            && let Some(img) = self.runtime.icon_store.dock_fallback_rgba(&item.app_id)
        {
            return Some(img);
        }
        if let Some(ref parent) = item.parent_id
            && !parent.is_empty()
            && let Some(img) = self.runtime.icon_store.dock_fallback_rgba(parent)
        {
            return Some(img);
        }

        if let Some(matched) = self.dock_index().match_entry(item)
            && let Some(img) = self.runtime.icon_store.dock_fallback_rgba(&matched.app_id)
        {
            return Some(img);
        }

        if let Some(entry) = self.match_catalog_entry(item)
            && let Some((w, h, px)) = self.runtime.icon_store.get_cached_launcher_icon(&entry.id)
            && let Some(img) = RgbaImage::new(w, h, px)
        {
            return Some(img);
        }
        None
    }
}

impl ShellRuntime {
    /// Returns a snapshot of currently collapsed Notification Center application group keys.
    pub fn nc_collapsed_groups_snapshot(&self) -> Vec<String> {
        self.telemetry.nc_collapsed_groups
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Toggles the visibility of all cards beneath one application title.
    pub fn toggle_notification_group_expanded(&self, group_key: &str) {
        let trimmed = group_key.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut guard = self
            .telemetry.nc_collapsed_groups
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|k| k == trimmed) {
            guard.remove(pos);
        } else {
            guard.push(trimmed.to_string());
        }
    }

    /// Expands all Notification Center groups (called when opening fresh or clearing all).
    pub fn clear_notification_collapsed_groups(&self) {
        self.telemetry.nc_collapsed_groups
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn mark_notification_apps_seen(&self, app_keys: &[String], max_filetime: i64) {
        if self.is_headless || app_keys.is_empty() {
            return;
        }
        let now_ft = current_windows_filetime().max(max_filetime);
        let mut seen = self.stores.badge_seen.lock().unwrap_or_else(|e| e.into_inner());
        for key in app_keys {
            if !key.trim().is_empty() {
                seen.mark_seen(key, now_ft);
            }
        }
    }

    /// Builds a reusable per-batch notification icon fallback context so callers processing many
    /// notifications snapshot `dock_entries` and the launcher app catalog at most once.
    pub(crate) fn notification_icon_fallback_context(
        &self,
    ) -> NotificationIconFallbackContext<'_> {
        NotificationIconFallbackContext::new(self)
    }

    /// Zero-I/O memory fallback resolving an app icon for `item` from already-cached Dock icons
    /// (`dock_fallback_rgba`) or Apps Launcher shortcut icons (`launcher_icons`).
    pub fn resolve_notification_fallback_icon(
        &self,
        item: &crate::os_services::SystemNotificationItem,
    ) -> Option<RgbaImage> {
        self.notification_icon_fallback_context()
            .resolve_fallback_icon_uncached(item)
    }

    /// Single-flight background icon warm-up for notifications whose source app exists in the
    /// Start Menu / Desktop catalog (`spotlight_indexer`) but was not yet decoded into RAM.
    /// Runs strictly off the UI thread and invokes `on_ready()` only when at least one new icon
    /// became available.
    pub fn warm_missing_notification_icons_async(
        self: &Arc<Self>,
        on_ready: impl FnOnce() + Send + 'static,
    ) {
        if self.is_headless {
            return;
        }
        if self
            .telemetry.nc_icon_warm_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let Some(ref idx) = self.spotlight_indexer else {
            self.telemetry.nc_icon_warm_busy.store(false, Ordering::Release);
            return;
        };
        let items = self
            .telemetry.last_notifications
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .clone();
        if items.is_empty() {
            self.telemetry.nc_icon_warm_busy.store(false, Ordering::Release);
            return;
        }
        let catalog = idx.list_launcher_apps_snapshot();
        if catalog.is_empty() {
            self.telemetry.nc_icon_warm_busy.store(false, Ordering::Release);
            return;
        }

        let fallback_ctx = NotificationIconFallbackContext::with_catalog(self, catalog);
        let mut seen_ids = HashSet::new();
        let mut jobs: Vec<(String, Option<PathBuf>, Option<PathBuf>)> = Vec::new();
        for item in &items {
            if item.icon_rgba.is_some() || fallback_ctx.resolve_fallback_icon(item).is_some() {
                continue;
            }
            if let Some(entry) = fallback_ctx.match_catalog_entry(item)
                && seen_ids.insert(entry.id.clone())
            {
                jobs.push((
                    entry.id.clone(),
                    entry.icon_path.clone(),
                    entry.launch_path.clone(),
                ));
                if jobs.len() >= 16 {
                    break;
                }
            }
        }
        if jobs.is_empty() {
            self.telemetry.nc_icon_warm_busy.store(false, Ordering::Release);
            return;
        }

        let rt = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("nc-icon-warm".to_string())
            .spawn(move || {
                struct BusyReset<'a>(&'a AtomicBool);
                impl Drop for BusyReset<'_> {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let _reset = BusyReset(&rt.telemetry.nc_icon_warm_busy);

                let mut decoded_any = false;
                for (entry_id, icon_path, launch_path) in jobs {
                    if rt
                        .icon_store
                        .extract_and_cache_launcher_icon_for_paths(
                            &entry_id,
                            icon_path.as_deref(),
                            launch_path.as_deref(),
                        )
                        .is_some()
                    {
                        decoded_any = true;
                    }
                }
                if decoded_any {
                    on_ready();
                }
            });
    }

    /// Event-driven ingestion of a live [`crate::os_services::wpn::WpnEvent`] (`Added`, `Updated`,
    /// `Deleted`) updating:
    /// 1. `self.wpn_notifications` click-activation metadata map,
    /// 2. the shell-owned Notification Center history (`self.last_notifications` + global WPN
    ///    history store so `RemoveNotification` DB deletion never erases Notification Center items),
    /// 3. Dock unread red badges directly from in-memory notification items (0 SQLite reads).
    pub fn apply_wpn_event(
        &self,
        event: &crate::os_services::wpn::WpnEvent,
        hydrated_item: Option<crate::os_services::SystemNotificationItem>,
        removed_from_native: bool,
    ) -> crate::os_services::SystemNotificationsSnapshot {
        match event {
            crate::os_services::wpn::WpnEvent::Added(notif)
            | crate::os_services::wpn::WpnEvent::Updated(notif) => {
                let mut map = self
                    .telemetry.wpn_notifications
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                if map.len() >= crate::os_services::MAX_NOTIFICATION_ITEMS * 2
                    && !map.contains_key(&notif.id)
                {
                    map.clear();
                }
                map.insert(notif.id, notif.clone());
            }
            crate::os_services::wpn::WpnEvent::Deleted(Some(id)) => {
                self.telemetry.wpn_notifications
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(id);
            }
            crate::os_services::wpn::WpnEvent::Deleted(None)
            | crate::os_services::wpn::WpnEvent::BadgeChanged => {}
        }

        let snap = crate::os_services::record_wpn_event_in_history(
            event,
            hydrated_item,
            removed_from_native,
        );
        {
            let mut guard = self
                .telemetry.last_notifications
                .write()
                .unwrap_or_else(|e| e.into_inner());
            *guard = snap.clone();
        }
        self.sync_dock_badges_from_notifications(&snap.items);
        snap
    }

    /// Optimistically (`0ms`) removes one notification from `last_notifications` and dispatches
    /// asynchronous MTA removal (`UserNotificationListener::RemoveNotification` + persistent
    /// `NotificationDismissStore`).
    pub fn dismiss_notification(&self, id: u32) {
        let mut seen_keys = Vec::new();
        let mut removed_ft = 0_i64;
        let remaining_items = {
            let mut guard = self
                .telemetry.last_notifications
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for n in &guard.items {
                if n.id == id {
                    removed_ft = removed_ft.max(n.creation_filetime);
                    if !n.app_id.is_empty() {
                        seen_keys.push(n.app_id.clone());
                    }
                    if let Some(ref p) = n.parent_id {
                        seen_keys.push(p.clone());
                    }
                }
            }
            guard.items.retain(|n| n.id != id);
            guard.items.clone()
        };
        self.telemetry.wpn_notifications
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        self.mark_notification_apps_seen(&seen_keys, removed_ft);
        self.sync_dock_badges_from_notifications(&remaining_items);
        self.update_toast_banner(move |state| {
            let _ = state.dismiss_by_id(id);
        });
        if self.is_headless {
            return;
        }
        if let Some(hub) = self.os_services_hub() {
            hub.dismiss_notification_async(id);
        } else {
            crate::os_services::dismiss_system_notification_async(id, |_| {});
        }
    }

    /// Optimistically (`0ms`) clears all notifications belonging to one application `group_key`
    /// and persists group dismissal to `NotificationDismissStore` + WinRT `RemoveNotification`.
    pub fn dismiss_notification_group(&self, group_key: &str) {
        let norm_key = group_key.trim().to_ascii_lowercase();
        if norm_key.is_empty() {
            return;
        }
        let mut ids = Vec::new();
        let mut max_filetime = 0_i64;
        let mut seen_keys = Vec::new();
        let remaining_items = {
            let mut guard = self
                .telemetry.last_notifications
                .write()
                .unwrap_or_else(|e| e.into_inner());
            guard.items.retain(|n| {
                let item_key = if !n.group_key.trim().is_empty() {
                    n.group_key.trim().to_ascii_lowercase()
                } else {
                    n.app_name.trim().to_ascii_lowercase()
                };
                if item_key == norm_key {
                    ids.push(n.id);
                    max_filetime = max_filetime.max(n.creation_filetime);
                    if !n.app_id.is_empty() {
                        seen_keys.push(n.app_id.clone());
                    }
                    if let Some(ref p) = n.parent_id {
                        seen_keys.push(p.clone());
                    }
                    false
                } else {
                    true
                }
            });
            guard.items.clone()
        };
        {
            let mut map = self
                .telemetry.wpn_notifications
                .write()
                .unwrap_or_else(|e| e.into_inner());
            for &id in &ids {
                map.remove(&id);
            }
        }
        {
            let mut collapsed = self
                .telemetry.nc_collapsed_groups
                .write()
                .unwrap_or_else(|e| e.into_inner());
            collapsed.retain(|k| !k.eq_ignore_ascii_case(&norm_key));
        }
        self.mark_notification_apps_seen(&seen_keys, max_filetime);
        self.sync_dock_badges_from_notifications(&remaining_items);
        let dismiss_ids = ids.clone();
        self.update_toast_banner(move |state| {
            for id in dismiss_ids {
                let _ = state.dismiss_by_id(id);
            }
        });
        if self.is_headless {
            return;
        }
        if let Some(hub) = self.os_services_hub() {
            hub.dismiss_notification_group_async(norm_key, ids, max_filetime);
        } else {
            crate::os_services::dismiss_system_notification_group_async(
                norm_key,
                ids,
                max_filetime,
                |_| {},
            );
        }
    }

    /// Optimistically (`0ms`) clears all notifications in `last_notifications` and dispatches
    /// asynchronous MTA clear-all (`RemoveNotification` + `ClearNotifications` + persistent
    /// `NotificationDismissStore` watermark).
    pub fn clear_all_notifications(&self) {
        let (current_ids, max_filetime, seen_keys) = {
            let mut guard = self
                .telemetry.last_notifications
                .write()
                .unwrap_or_else(|e| e.into_inner());
            let ids: Vec<u32> = guard.items.iter().map(|n| n.id).collect();
            let max_ft = guard
                .items
                .iter()
                .map(|n| n.creation_filetime)
                .max()
                .unwrap_or(0);
            let mut keys = Vec::new();
            for n in &guard.items {
                if !n.app_id.is_empty() {
                    keys.push(n.app_id.clone());
                }
                if let Some(ref p) = n.parent_id {
                    keys.push(p.clone());
                }
            }
            guard.items.clear();
            (ids, max_ft, keys)
        };
        self.telemetry.wpn_notifications
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.clear_notification_collapsed_groups();
        self.mark_notification_apps_seen(&seen_keys, max_filetime);
        self.sync_dock_badges_from_notifications(&[]);
        self.update_toast_banner(|state| {
            let _ = state.dismiss_all();
        });
        if self.is_headless {
            return;
        }
        if let Some(hub) = self.os_services_hub() {
            hub.clear_all_notifications_async(current_ids, max_filetime);
        } else {
            crate::os_services::clear_all_system_notifications_async(
                current_ids,
                max_filetime,
                |_| {},
            );
        }
    }

    /// Activates the **already-running** source application of notification `id` off the UI thread
    /// and dismisses the clicked notification cleanly — strictly NEVER cold-spawning a new process
    /// when the source program is not currently running (matching native Windows 11 Action Center
    /// behavior for retained historical toasts):
    /// 1. Running app with an open/minimized window (`dock_entries` with live `hwnds`) ->
    ///    for packaged browser/UWP apps with a Toast `launch_arg` / protocol URI, routes the
    ///    payload to the running instance and falls back to focusing `hwnd`; for desktop apps,
    ///    directly restores/focuses `hwnd` (`relaunch_path = None`).
    /// 2. Running app minimized to the System Tray (`tray_entries` with live `hwnd`) ->
    ///    forwards a native tray left-click (`forward_tray_click`) to wake its existing window
    ///    without spawning a duplicate process.
    /// 3. Explicit Windows OS `ms-settings:...` system URI -> opens Settings.
    /// 4. Non-running program (`DismissOnlyNotRunning`) -> dismisses the retained notification
    ///    without launching any new process.
    pub fn activate_notification(&self, id: u32) {
        let item = {
            let guard = self
                .telemetry.last_notifications
                .read()
                .unwrap_or_else(|e| e.into_inner());
            guard.items.iter().find(|n| n.id == id).cloned()
        };
        let Some(item) = item else {
            return;
        };

        let dock_entries = self
            .dock_entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let tray_entries = self
            .tray_entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        if let Some(matched_dock) = match_dock_entry_for_notification(&item, &dock_entries) {
            self.mark_notification_apps_seen(
                std::slice::from_ref(&matched_dock.app_id),
                item.creation_filetime,
            );
        }
        let plan = plan_notification_activation(&item, &dock_entries, &tray_entries);
        self.dismiss_notification(id);

        if self.is_headless {
            return;
        }

        match plan {
            NotificationActivatePlan::DismissOnlyNotRunning => {}
            NotificationActivatePlan::OpenSystemSettingsUri(uri) => {
                crate::os_services::thread_pool::submit_mta(move || {
                    let _ = open_settings_uri(&uri);
                });
            }
            NotificationActivatePlan::FocusRunningWindow {
                hwnd,
                deep_link_packaged,
            } => {
                crate::os_services::thread_pool::submit_mta(move || {
                    let raw_hwnd = HWND(hwnd as *mut _);
                    // Guard against the app closing between snapshot and click: never relaunch!
                    if !unsafe { IsWindow(Some(raw_hwnd)) }.as_bool() {
                        return;
                    }
                    if deep_link_packaged
                        && crate::os_services::activate_system_notification_on_mta(&item)
                    {
                        return;
                    }
                    let is_min = unsafe { IsIconic(raw_hwnd) }.as_bool();
                    if is_min {
                        // Pass `None` as relaunch path so a just-exited HWND can never cold-spawn.
                        let _ = restore_or_reopen_hwnd(hwnd, None);
                    } else {
                        let _ = focus_specific_hwnd(hwnd);
                    }
                });
            }
            NotificationActivatePlan::WakeRunningTray(tray) => {
                crate::os_services::thread_pool::submit_mta(move || {
                    let raw_hwnd = HWND(tray.hwnd as *mut _);
                    if !unsafe { IsWindow(Some(raw_hwnd)) }.as_bool() {
                        return;
                    }
                    let _ = forward_tray_click(&tray, TrayClickKind::LeftClick);
                });
            }
        }
    }
}

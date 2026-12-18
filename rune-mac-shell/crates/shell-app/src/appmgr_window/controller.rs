//! Host controller for the standalone NanoAppManager window (`"app_manager"`).
//!
//! Manages the Rune `AppHandle`/`WindowHandle`, non-layered `HostBackdropController` material,
//! background inventory scans, cached engine records, and focus/uninstall deep-linking.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, Weak};

use rune::{AppHandle, Pixels, WindowHandle};
use shell_appmgr::{
    AppId, AppPrivacyEntry, AppProcessEntry, AppRecord, FirewallRuleState, LeftoverItem,
    MigrationVolume, QuarantineBatch, StartupEntry,
};
use shell_compositor::{BackdropRegion, BackdropStyle, HostBackdropController, get_hwnd_dpi_scale};
use shell_ui::UiLocale;
use shell_ui::app_manager::{
    AppMgrNav, NANOAPPMGR_DEFAULT_SIZE, NanoAppManagerState, UninstallMode,
};
use shell_win32::NanoAppManagerPreferences;

use crate::state::ShellRuntime;

use super::enricher;
use super::projection::{
    pref_sort_to_ui, project_inventory_snapshot, project_migration_volumes, project_preferences,
    project_quarantine_batches,
};

/// Raw `shell_appmgr` domain snapshot retained in memory for action execution.
#[derive(Default)]
pub(super) struct AppMgrInventoryCache {
    pub(super) apps: Vec<AppRecord>,
    pub(super) startups: Vec<StartupEntry>,
    pub(super) privacy: Vec<AppPrivacyEntry>,
    pub(super) blocked: Vec<FirewallRuleState>,
    pub(super) processes: HashMap<AppId, Vec<AppProcessEntry>>,
    pub(super) quarantine: Vec<QuarantineBatch>,
    pub(super) wizard_leftovers: HashMap<AppId, Vec<LeftoverItem>>,
    pub(super) icons: HashMap<AppId, Pixels>,
    pub(super) run_as_admin: HashMap<AppId, bool>,
    pub(super) volumes: Vec<MigrationVolume>,
    pub(super) storage_analyzed: HashSet<AppId>,
    pub(super) enrich_gen: u64,
}

/// Complete background refresh output returned from the inventory worker thread.
pub(super) struct InventoryScanOutput {
    pub(super) apps: Vec<AppRecord>,
    pub(super) startups: Vec<StartupEntry>,
    pub(super) privacy: Vec<AppPrivacyEntry>,
    pub(super) blocked: Vec<FirewallRuleState>,
    pub(super) processes: HashMap<AppId, Vec<AppProcessEntry>>,
    pub(super) quarantine: Vec<QuarantineBatch>,
    pub(super) run_as_admin: HashMap<AppId, bool>,
    pub(super) volumes: Vec<MigrationVolume>,
}

/// Stateful host controller owning the `"app_manager"` Rune handle, Win32 HWND, DComp backdrop,
/// cached inventory snapshot, and background refresh coordination.
pub struct AppMgrWindowController {
    pub(super) handle: AppHandle<NanoAppManagerState>,
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) hwnd: isize,
    pub(super) backdrop: Option<HostBackdropController>,
    pub(super) window_size_dip: (f32, f32),
    pub(super) runtime: Option<Weak<ShellRuntime>>,
    pub(super) prefs: NanoAppManagerPreferences,
    pub(super) locale: UiLocale,
    pub(super) dark: bool,
    pub(super) reduce_transparency: bool,
    pub(super) reduce_motion: bool,
    pub(super) tiled_sidebar: bool,
    pub(super) headless: bool,
    pub(super) open: bool,
    pub(super) scan_in_flight: bool,
    pub(super) has_loaded_once: bool,
    pub(super) pending_focus_app: Option<(String, bool)>,
    pub(super) cache: AppMgrInventoryCache,
}

impl AppMgrWindowController {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        handle: AppHandle<NanoAppManagerState>,
        runtime: Option<Weak<ShellRuntime>>,
        prefs: NanoAppManagerPreferences,
        locale: UiLocale,
        dark: bool,
        reduce_transparency: bool,
        reduce_motion: bool,
        tiled_sidebar: bool,
        headless: bool,
    ) -> Self {
        Self {
            handle,
            window_handle: None,
            hwnd: 0,
            backdrop: None,
            window_size_dip: NANOAPPMGR_DEFAULT_SIZE,
            runtime,
            prefs,
            locale,
            dark,
            reduce_transparency,
            reduce_motion,
            tiled_sidebar,
            headless,
            open: false,
            scan_in_flight: false,
            has_loaded_once: false,
            pending_focus_app: None,
            cache: AppMgrInventoryCache::default(),
        }
    }

    /// Attaches the live Win32 HWND, registers with `ShellRuntime`, and initializes non-layered
    /// `HostBackdropController`.
    pub(super) fn attach_hwnd(&mut self, wh: &WindowHandle, hwnd: isize) {
        self.window_handle = Some(wh.clone());
        self.hwnd = hwnd;
        self.open = true;
        if let Some(rt) = self.runtime.as_ref().and_then(Weak::upgrade) {
            rt.register_own_hwnd(hwnd);
        }
        if let Ok(backdrop) =
            HostBackdropController::attach_with_style(hwnd, BackdropStyle::popover())
        {
            self.backdrop = Some(backdrop);
            self.sync_backdrop();
        }
    }

    /// Cleans up Win32 HWND & DirectComposition backdrop when Rune releases the window.
    pub(super) fn on_window_released(&mut self) {
        let old = self.hwnd;
        self.backdrop = None;
        self.window_handle = None;
        self.hwnd = 0;
        self.open = false;
        if old != 0
            && let Some(rt) = self.runtime.as_ref().and_then(Weak::upgrade)
        {
            rt.unregister_own_hwnd(old);
        }
    }

    /// Synchronizes the `HostBackdropController` region with Reduce Transparency & open state.
    pub(super) fn sync_backdrop(&mut self) {
        let Some(backdrop) = self.backdrop.as_mut() else {
            return;
        };
        if self.reduce_transparency || !self.open || self.hwnd == 0 {
            let _ = backdrop.hide();
            return;
        }
        let scale = get_hwnd_dpi_scale(self.hwnd).max(0.5);
        let (w_dip, h_dip) = query_client_size_dip(self.hwnd, scale).unwrap_or(self.window_size_dip);
        self.window_size_dip = (w_dip, h_dip);
        let region = BackdropRegion::new(0.0, 0.0, w_dip.max(1.0), h_dip.max(1.0), 16.0);
        let _ = backdrop.update_region(region, scale);
    }

    /// Opens or focuses NanoAppManager, optionally focusing an app and launching its Uninstall Wizard.
    pub(super) fn open_window(
        &mut self,
        focus_app: Option<String>,
        start_uninstall: bool,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        self.open = true;
        self.handle.open();
        self.handle.show();
        self.handle.focus();
        self.sync_backdrop();

        if let Some(target) = focus_app {
            if self.has_loaded_once {
                self.apply_focus_request(&target, start_uninstall, self_weak);
            } else {
                self.pending_focus_app = Some((target, start_uninstall));
            }
        }

        if !self.headless && !self.scan_in_flight {
            self.trigger_async_refresh(self_weak);
        }
    }

    /// Hides the NanoAppManager window and suppresses backdrop rendering.
    pub(super) fn hide_window(&mut self) {
        self.open = false;
        self.sync_backdrop();
        self.handle.hide();
    }

    /// Synchronizes theme, transparency, motion, locale, and sidebar style into the UI state.
    pub(super) fn sync_appearance(
        &mut self,
        dark: bool,
        reduce_transparency: bool,
        reduce_motion: bool,
        locale: UiLocale,
        tiled_sidebar: bool,
    ) {
        let locale_changed = self.locale != locale;
        self.dark = dark;
        self.reduce_transparency = reduce_transparency;
        self.reduce_motion = reduce_motion;
        self.locale = locale;
        self.tiled_sidebar = tiled_sidebar;
        self.handle.update(move |state, _| {
            state.dark = dark;
            state.reduce_transparency = reduce_transparency;
            state.reduce_motion = reduce_motion;
            state.locale = locale;
            state.tiled_sidebar = tiled_sidebar;
        });
        if locale_changed && self.has_loaded_once {
            self.reproject_cache_to_ui();
        }
        self.sync_backdrop();
    }

    /// Applies updated persisted `NanoAppManagerPreferences` into the live UI state.
    pub(super) fn apply_preferences(
        &mut self,
        prefs: &NanoAppManagerPreferences,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let sys_changed = self.prefs.show_system_components != prefs.show_system_components;
        self.prefs = prefs.clone();
        let ui_prefs = project_preferences(prefs);
        let sort_mode = pref_sort_to_ui(prefs.default_sort);
        self.handle.update(move |state, _| {
            state.prefs = ui_prefs;
            state.sort_mode = sort_mode;
        });
        if sys_changed && self.open && !self.headless {
            self.trigger_async_refresh(self_weak);
        }
    }

    /// Spawns a non-blocking background worker to collect real OS inventory, startups, privacy,
    /// firewall rules, live processes, and quarantine batches.
    pub(super) fn trigger_async_refresh(&mut self, self_weak: &Weak<Mutex<Self>>) {
        if self.headless || self.scan_in_flight {
            return;
        }
        self.scan_in_flight = true;
        let include_system = self.prefs.show_system_components;
        let weak = Weak::clone(self_weak);
        let handle = self.handle.clone();

        let spawned = std::thread::Builder::new()
            .name("nanoappmgr-scan".into())
            .spawn(move || {
                let output = collect_live_inventory(include_system);
                let weak_ui = Weak::clone(&weak);
                handle.update(move |state, _| {
                    if let Some(arc) = weak_ui.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.apply_scan_output(state, output, &weak_ui);
                    }
                });
            });
        if spawned.is_err() {
            self.scan_in_flight = false;
        }
    }

    /// Updates cached domain snapshot and projects it into `NanoAppManagerState` on the UI thread.
    pub(super) fn apply_scan_output(
        &mut self,
        state: &mut NanoAppManagerState,
        output: InventoryScanOutput,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        self.scan_in_flight = false;
        self.has_loaded_once = true;
        self.cache.apps = output.apps;
        self.cache.startups = output.startups;
        self.cache.privacy = output.privacy;
        self.cache.blocked = output.blocked;
        self.cache.processes = output.processes;
        self.cache.quarantine = output.quarantine;
        self.cache.run_as_admin = output.run_as_admin;
        self.cache.volumes = output.volumes;
        self.cache.storage_analyzed.clear();
        self.cache.enrich_gen = self.cache.enrich_gen.wrapping_add(1);
        let enrich_gen = self.cache.enrich_gen;

        let ui_apps = project_inventory_snapshot(
            &self.cache.apps,
            &self.cache.startups,
            &self.cache.privacy,
            &self.cache.blocked,
            &self.cache.processes,
            &self.cache.icons,
            &self.cache.run_as_admin,
            self.locale,
        );
        let ui_quarantine = project_quarantine_batches(&self.cache.quarantine, self.locale);
        let ui_volumes = project_migration_volumes(&self.cache.volumes);

        state.apps = ui_apps;
        state.quarantine = ui_quarantine;
        state.migration_volumes = ui_volumes;
        if state.selected_app_id.is_empty()
            || !state.apps.iter().any(|a| a.id == state.selected_app_id)
        {
            state.selected_app_id = state.apps.first().map(|a| a.id.clone()).unwrap_or_default();
        }

        if let Some((target, start_uninstall)) = self.pending_focus_app.take()
            && let Some(matched_id) = match_app_id(&state.apps, &target)
        {
            state.nav = AppMgrNav::Apps;
            state.selected_app_id = matched_id.clone();
            if start_uninstall {
                state.open_uninstall_wizard(&matched_id, UninstallMode::Standard);
            }
        }

        if !self.headless {
            let apps_for_icons: Vec<AppRecord> = self
                .cache
                .apps
                .iter()
                .filter(|a| !self.cache.icons.contains_key(&a.id))
                .cloned()
                .collect();
            if !apps_for_icons.is_empty() {
                enricher::spawn_icon_enrichment(Weak::clone(self_weak), apps_for_icons, enrich_gen);
            }
            let priority_id = (!state.selected_app_id.is_empty()).then(|| state.selected_app_id.clone());
            enricher::spawn_storage_enrichment(
                Weak::clone(self_weak),
                self.cache.apps.clone(),
                priority_id,
                enrich_gen,
            );
        }
    }

    /// Re-projects the cached domain records into the UI (e.g. after locale change).
    pub(super) fn reproject_cache_to_ui(&self) {
        let ui_apps = project_inventory_snapshot(
            &self.cache.apps,
            &self.cache.startups,
            &self.cache.privacy,
            &self.cache.blocked,
            &self.cache.processes,
            &self.cache.icons,
            &self.cache.run_as_admin,
            self.locale,
        );
        let ui_quarantine = project_quarantine_batches(&self.cache.quarantine, self.locale);
        let ui_volumes = project_migration_volumes(&self.cache.volumes);
        self.handle.update(move |state, _| {
            state.apps = ui_apps;
            state.quarantine = ui_quarantine;
            state.migration_volumes = ui_volumes;
        });
    }

    pub(super) fn set_toast(&self, msg: String) {
        self.handle.update(move |state, _| {
            state.toast_message = Some(msg);
        });
    }

    pub(super) fn find_app_record(&self, app_id: &str) -> Option<AppRecord> {
        self.cache.apps.iter().find(|a| a.id == app_id).cloned()
    }

    pub(super) fn find_startup_entry(&self, item_id: &str) -> Option<StartupEntry> {
        self.cache
            .startups
            .iter()
            .find(|s| s.id == item_id)
            .cloned()
    }

    pub(super) fn startup_entries_for_app(&self, app_id: &str) -> Vec<StartupEntry> {
        self.cache
            .startups
            .iter()
            .filter(|s| s.app_id.as_deref() == Some(app_id))
            .cloned()
            .collect()
    }

    pub(super) fn shutdown(&mut self) {
        self.backdrop = None;
        self.window_handle = None;
        self.open = false;
    }

    fn apply_focus_request(
        &self,
        target: &str,
        start_uninstall: bool,
        _self_weak: &Weak<Mutex<Self>>,
    ) {
        let query = target.to_owned();
        self.handle.update(move |state, _| {
            if let Some(matched_id) = match_app_id(&state.apps, &query) {
                state.nav = AppMgrNav::Apps;
                state.selected_app_id = matched_id.clone();
                if start_uninstall {
                    state.open_uninstall_wizard(&matched_id, UninstallMode::Standard);
                }
            }
        });
    }
}

/// Runs the full `shell_appmgr` discovery pipeline on a background thread.
fn collect_live_inventory(include_system_components: bool) -> InventoryScanOutput {
    let mut apps = shell_appmgr::inventory::scan_installed_apps(include_system_components);
    for app in &mut apps {
        if app.data_paths.is_empty() {
            app.data_paths = shell_appmgr::inventory::discover_app_data_paths(app);
        }
    }
    let startups = shell_appmgr::startup::list_all_startup_entries(&apps);
    let privacy = shell_appmgr::permissions::query_privacy_entries(&apps);
    let blocked = shell_appmgr::permissions::query_blocked_apps(&apps);
    let processes = shell_appmgr::process_bridge::list_processes_for_apps(&apps);
    let quarantine = shell_appmgr::uninstall::list_quarantine_batches();
    let volumes = shell_appmgr::data_mgr::list_ntfs_migration_volumes();
    let mut run_as_admin = HashMap::new();
    for app in &apps {
        if let Some(ref exe) = app.executable_path
            && shell_appmgr::permissions::query_run_as_admin(exe)
        {
            run_as_admin.insert(app.id.clone(), true);
        }
    }
    InventoryScanOutput {
        apps,
        startups,
        privacy,
        blocked,
        processes,
        quarantine,
        run_as_admin,
        volumes,
    }
}

fn query_client_size_dip(hwnd: isize, scale: f32) -> Option<(f32, f32)> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let mut rc = RECT::default();
    // SAFETY: `hwnd` is validated non-zero by caller; `GetClientRect` safely fails on stale HWNDs.
    unsafe { GetClientRect(HWND(hwnd as *mut _), &mut rc).ok()? };
    let w = (rc.right - rc.left) as f32 / scale;
    let h = (rc.bottom - rc.top) as f32 / scale;
    (w > 1.0 && h > 1.0).then_some((w, h))
}

/// Finds the best matching UI app ID by exact ID, exact name, or substring name match.
pub(super) fn match_app_id(
    apps: &[shell_ui::app_manager::AppEntry],
    query: &str,
) -> Option<String> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    if let Some(a) = apps.iter().find(|a| a.id.eq_ignore_ascii_case(q)) {
        return Some(a.id.clone());
    }
    if let Some(a) = apps.iter().find(|a| a.name.eq_ignore_ascii_case(q)) {
        return Some(a.id.clone());
    }
    let lower = q.to_lowercase();
    apps.iter()
        .find(|a| a.name.to_lowercase().contains(&lower))
        .map(|a| a.id.clone())
}

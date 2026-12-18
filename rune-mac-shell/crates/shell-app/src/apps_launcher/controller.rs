// `AppsLauncherController` state, open/close/query/launch/pin orchestration, and callbacks.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use rune::WindowHandle;
use shell_compositor::{FocusDismissSubclass, HostBackdropController, MenuSurfaceSubclass};
use shell_ui::{
    AppsLauncherCallbacks, AppsLauncherCategory, AppsLauncherItem, AppsLauncherState,
    GlobalSurfaceStyle, POPOVER_SHADOW_MARGIN_DIP, UiLocale,
};
use shell_win32::dock_store::GlassStyle;
use shell_win32::{
    AppCategory, AppsRecentRecord, MonitorMetrics, PinnedShortcut, SpotlightEntry,
    allow_set_foreground_window_any, log_warn,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};

use crate::popovers::PopoverController;
use crate::state::{ShellRuntime, resolve_uwp_aumid};
use crate::watchdog::{UiStage, enter_ui_stage};

use super::catalog::{
    APPS_LAUNCHER_WARM_GPU_ICONS, SessionIconHandles, build_apps_launcher_items_cached_only,
    build_recent_launcher_items_cached_only, clear_closed_launcher_state, filter_apps_for_launcher,
    resolve_pinned_launcher_item_ids, retain_warm_session_icons,
};
use super::hydration::{
    LauncherIconMiss, hydrate_launcher_misses_on_sta, hydrate_uwp_launcher_misses_on_mta,
    ordered_priority_app_ids, partition_launcher_misses, remap_misses_to_tile_order,
};
use super::classic;
use super::window::begin_open_latency_trace;

/// Live Win32 compositor, focus-dismiss subclass, and catalog/icon coordinator for the dedicated
/// focusable `"apps_launcher"` Rune window.
pub struct AppsLauncherController {
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) hwnd: isize,
    pub(super) dpi_scale: f32,
    pub(super) surface_subclass: Option<MenuSurfaceSubclass>,
    pub(super) backdrop: Option<HostBackdropController>,
    pub(super) focus_subclass: Option<FocusDismissSubclass>,
    pub(super) is_open: bool,
    pub(super) is_open_flag: Arc<AtomicBool>,
    pub(super) reduce_transparency: bool,
    pub(super) query_gen: Arc<AtomicU64>,
    pub(super) visible_start_idx: Arc<AtomicUsize>,
    pub(super) release_on_close: bool,
    pub(super) pending_open: bool,
    pub(super) pending_reveal_focus: bool,
    pub(super) target_monitor: Option<MonitorMetrics>,
    pub(super) fullscreen: bool,
    pub(super) classic_config: Option<classic::Config>,
    pub(super) catalog: Vec<SpotlightEntry>,
    pub(super) last_ranked_entries: Vec<SpotlightEntry>,
    pub(super) self_weak: Option<Weak<Mutex<Self>>>,
    pub(super) last_query: String,
    pub(super) last_category: AppsLauncherCategory,
    pub(super) session_icons: SessionIconHandles,
    pub(super) warm_priority_ids: Vec<String>,
}

impl AppsLauncherController {
    pub fn new(release_on_close: bool) -> Self {
        Self {
            window_handle: None,
            hwnd: 0,
            dpi_scale: 1.0,
            surface_subclass: None,
            backdrop: None,
            focus_subclass: None,
            is_open: false,
            is_open_flag: Arc::new(AtomicBool::new(false)),
            reduce_transparency: false,
            query_gen: Arc::new(AtomicU64::new(0)),
            visible_start_idx: Arc::new(AtomicUsize::new(0)),
            release_on_close,
            pending_open: false,
            pending_reveal_focus: false,
            target_monitor: None,
            fullscreen: false,
            classic_config: None,
            catalog: Vec::new(),
            last_ranked_entries: Vec::new(),
            self_weak: None,
            last_query: String::new(),
            last_category: AppsLauncherCategory::All,
            session_icons: Arc::new(Mutex::new(HashMap::new())),
            warm_priority_ids: Vec::new(),
        }
    }

    /// Clones the Rune `WindowHandle` and raw HWND for UI-thread scale resynchronization.
    pub(crate) fn window_handle_and_hwnd(&self) -> (Option<WindowHandle>, isize) {
        (self.window_handle.clone(), self.hwnd)
    }

    /// Returns a lock-free atomic handle updated by the UI when scrolling changes the first
    /// visible grid index, letting the background STA hydrator jump straight to the visible rows.
    pub(crate) fn visible_start_handle(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.visible_start_idx)
    }

    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub(super) fn set_open_state(&mut self, open: bool) {
        self.is_open = open;
        self.is_open_flag.store(open, Ordering::Release);
    }

    pub(super) fn resolved_monitor(&self, runtime: &ShellRuntime) -> MonitorMetrics {
        self.target_monitor
            .unwrap_or_else(|| runtime.current_dock_monitor_metrics())
    }

    /// Toggles Apps Launcher open or closed on `monitor` (defaults to primary display).
    #[allow(dead_code)]
    pub fn toggle(
        &mut self,
        monitor: Option<MonitorMetrics>,
        runtime: &Arc<ShellRuntime>,
        popovers: &Arc<Mutex<PopoverController>>,
    ) {
        if self.is_open {
            self.close(runtime);
        } else {
            self.open(monitor, runtime, popovers);
        }
    }

    /// Toggles Apps Launcher directly inside the `"apps_launcher"` host turn, mutating `state`
    /// in place so state population, hidden HWND positioning, and `Request::Open` land in one turn.
    pub fn toggle_with_state(
        &mut self,
        state: &mut AppsLauncherState,
        monitor: Option<MonitorMetrics>,
        runtime: &Arc<ShellRuntime>,
        popovers: &Arc<Mutex<PopoverController>>,
    ) {
        if self.is_open {
            self.close_with_state(state, runtime);
        } else {
            self.open_impl(Some(state), monitor, runtime, popovers);
        }
    }

    /// Opens Apps Launcher on `monitor`, populating immediately from the in-memory `SpotlightIndexer`
    /// snapshot (zero disk scan) and spawning a bounded background icon hydration batch.
    pub fn open(
        &mut self,
        monitor: Option<MonitorMetrics>,
        runtime: &Arc<ShellRuntime>,
        popovers: &Arc<Mutex<PopoverController>>,
    ) {
        self.open_impl(None, monitor, runtime, popovers);
    }

    fn open_impl(
        &mut self,
        state_opt: Option<&mut AppsLauncherState>,
        monitor: Option<MonitorMetrics>,
        runtime: &Arc<ShellRuntime>,
        popovers: &Arc<Mutex<PopoverController>>,
    ) {
        let _stage = enter_ui_stage(UiStage::SpotlightToggle);
        if self.hwnd == 0 && !self.release_on_close {
            return;
        }
        let open_started = Instant::now();
        if let Ok(mut pop) = popovers.lock() {
            pop.close(runtime);
        }

        let (preferences, surface_style) = {
            let store = runtime
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let settings = store.settings();
            let p = settings.preferences.clone();
            let style = GlobalSurfaceStyle::from_flags(
                p.frosted,
                settings.glass_style == GlassStyle::Tinted,
                p.blur,
            );
            (p, style)
        };
        let classic = classic::Config::for_runtime(runtime);
        self.classic_config = classic.clone();
        self.fullscreen = classic.is_some();
        self.target_monitor = if self.fullscreen && !runtime.is_headless {
            Some(classic::cursor_monitor())
        } else {
            monitor
        };
        self.last_query.clear();
        self.last_category = AppsLauncherCategory::All;
        self.visible_start_idx.store(0, Ordering::Release);

        runtime.ensure_uwp_discovery_started();
        let (mut catalog, waiting_for_initial_scan) = runtime
            .spotlight_indexer
            .as_ref()
            .map(|idx| {
                idx.ensure_scan_started();
                let ready_before_snapshot = idx.is_ready();
                let raw_snap = idx.list_launcher_apps_snapshot();
                let waiting = if self.fullscreen {
                    !ready_before_snapshot || !runtime.uwp_discovery_complete()
                } else {
                    raw_snap.is_empty() && !idx.is_ready()
                };
                let merged = runtime.merged_launcher_catalog(raw_snap);
                (merged, waiting)
            })
            .unwrap_or_else(|| (runtime.merged_launcher_catalog(Vec::new()), self.fullscreen));
        let (layout_path, per_page, layout_doc) =
            classic::load_layout_and_merge_catalog(runtime, &mut catalog);
        self.catalog = catalog.clone();
        self.last_ranked_entries = catalog.clone();
        let expected_gen = self.query_gen.fetch_add(1, Ordering::AcqRel).wrapping_add(1);

        let pinned_ids = runtime.pinned_app_id_set();
        let (recents, recent_ui_items, mut misses) = if self.fullscreen {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let recents = runtime.apps_recent_records();
            let (recent_ui_items, misses) = build_recent_launcher_items_cached_only(
                &recents,
                &catalog,
                &pinned_ids,
                runtime,
                &self.session_icons,
            );
            (recents, recent_ui_items, misses)
        };
        let recent_miss_ids: HashSet<String> = misses.iter().map(|m| m.app_id.clone()).collect();
        let (all_ui_items, grid_misses) = build_apps_launcher_items_cached_only(
            &catalog,
            &pinned_ids,
            runtime,
            &self.session_icons,
        );
        misses.extend(
            grid_misses
                .into_iter()
                .filter(|m| !recent_miss_ids.contains(&m.app_id)),
        );

        let locale = runtime.locale();
        let cfg = runtime.current_motion_config();
        let rm = runtime.effective_reduce_motion();
        let rt_flag = runtime.effective_reduce_transparency();
        let is_headless = runtime.is_headless;
        let dark = runtime.effective_dark_theme();
        self.reduce_transparency = rt_flag;
        let shadow_margin = if self.release_on_close && !self.fullscreen {
            POPOVER_SHADOW_MARGIN_DIP
        } else {
            0.0
        };
        let (built_tiles, edit_handler, final_layout) = classic::prepare_tiles_and_handler(
            layout_path,
            per_page,
            layout_doc,
            &catalog,
            &all_ui_items,
            locale,
            !waiting_for_initial_scan,
        );
        remap_misses_to_tile_order(&mut misses, &built_tiles);
        let priority_ids = ordered_priority_app_ids(&built_tiles, &recents);
        self.warm_priority_ids = priority_ids.clone();
        let sort_mode = classic::map_store_sort(final_layout.sort_mode());
        let scroll_mode = final_layout.scroll_mode();
        let (classic_state, floating_layout) = match classic.clone() {
            Some(c_cfg) => (
                Some(shell_ui::apps_launcher_classic::ClassicState::new(
                    c_cfg.columns,
                    c_cfg.rows,
                    built_tiles,
                    Some(edit_handler),
                )),
                None,
            ),
            None => (None, Some((built_tiles, edit_handler))),
        };
        let is_classic = classic_state.is_some();
        let apply_state = move |state: &mut AppsLauncherState| {
            state.hide_labels = preferences.hide_labels;
            state.search_bottom = preferences.search_position == 1;
            state.allow_folders = preferences.folders;
            state.vertical_pages = preferences.paging == 1;
            state.show_shortcut = preferences.shortcut;
            state.set_locale(locale);
            if !is_headless {
                state.dark = dark;
            }
            state.set_motion_config(cfg);
            state.set_reduce_motion(rm);
            state.set_reduce_transparency(rt_flag);
            state.set_surface_style(surface_style);
            state.set_shadow_margin_dip(shadow_margin);
            state.reset_for_open();
            if is_classic {
                state.arm_classic_fast_enter();
            }
            state.sort_mode = sort_mode;
            state.scroll_mode = scroll_mode;
            state.classic = classic_state;
            if let Some((tiles, edit)) = floating_layout {
                state.set_floating_layout(tiles, Some(edit));
            }
            state.set_all_apps(all_ui_items);
            state.set_recent_apps(recent_ui_items);
        };
        if let Some(state) = state_opt {
            apply_state(state);
        } else {
            runtime.update_apps_launcher(apply_state);
        }

        self.show_or_request_open(runtime);
        runtime.set_apps_launcher_open(true);
        runtime.icon_store.prioritize_launcher_icon_lru(&priority_ids);
        if waiting_for_initial_scan {
            self.spawn_icon_hydrator(misses, expected_gen, runtime);
            self.spawn_deferred_catalog_ready_hydrator(expected_gen, runtime, classic);
        } else {
            self.spawn_icon_hydrator(misses, expected_gen, runtime);
        }
        begin_open_latency_trace(open_started);
    }

    /// Refreshes displayed locale when `UiLocale` switches globally.
    #[allow(dead_code)]
    pub fn refresh_locale(&mut self, locale: UiLocale, runtime: &Arc<ShellRuntime>) {
        if !self.is_open {
            runtime.update_apps_launcher(move |state| {
                state.set_locale(locale);
            });
            return;
        }
        let query = self.last_query.clone();
        let cat = self.last_category;
        self.apply_query_or_category(&query, cat, runtime);
        runtime.update_apps_launcher(move |state| {
            state.set_locale(locale);
        });
    }

    fn apply_query_or_category_inner(
        &mut self,
        query: &str,
        category: AppsLauncherCategory,
        runtime: &Arc<ShellRuntime>,
    ) -> Vec<AppsLauncherItem> {
        self.last_query = query.to_string();
        self.last_category = category;
        self.visible_start_idx.store(0, Ordering::Release);
        let expected_gen = self.query_gen.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let is_zh = runtime.is_zh();
        let ranked = filter_apps_for_launcher(runtime, &self.catalog, query, category, is_zh);
        self.last_ranked_entries = ranked.clone();
        if query.trim().is_empty() && category == AppsLauncherCategory::All && !ranked.is_empty() {
            self.catalog = ranked.clone();
        }
        let pinned_ids = runtime.pinned_app_id_set();
        let (ui_items, misses) = build_apps_launcher_items_cached_only(
            &ranked,
            &pinned_ids,
            runtime,
            &self.session_icons,
        );
        self.spawn_icon_hydrator(misses, expected_gen, runtime);
        ui_items
    }

    /// Synchronous query/category filter used inline inside `on_query_or_category_change_sync` so
    /// typing + immediate `Enter` always sees the newly filtered list and `last_ranked_entries`.
    pub fn apply_query_or_category_sync(
        &mut self,
        query: &str,
        category: AppsLauncherCategory,
        runtime: &Arc<ShellRuntime>,
    ) -> Vec<AppsLauncherItem> {
        self.apply_query_or_category_inner(query, category, runtime)
    }

    /// Updates filtered grid results using `SpotlightIndexer::search_apps_localized` (passing
    /// `AppCategory::All` whenever `!query.trim().is_empty()` per Batch 3 spec).
    pub fn apply_query_or_category(
        &mut self,
        query: &str,
        category: AppsLauncherCategory,
        runtime: &Arc<ShellRuntime>,
    ) {
        let ui_items = self.apply_query_or_category_inner(query, category, runtime);
        runtime.update_apps_launcher(move |state| {
            state.set_filtered_apps(ui_items);
        });
    }

    /// Resolves `app_id` across `last_ranked_entries`, `catalog`, live merged UWP+shortcut
    /// snapshot, recent launch history, or direct `uwp:<AUMID>` synthesis.
    pub fn resolve_entry_by_id(
        &self,
        app_id: &str,
        runtime: &ShellRuntime,
    ) -> Option<SpotlightEntry> {
        if let Some(found) = self
            .last_ranked_entries
            .iter()
            .find(|e| e.id == app_id)
            .cloned()
        {
            return Some(found);
        }
        if let Some(found) = self.catalog.iter().find(|e| e.id == app_id).cloned() {
            return Some(found);
        }
        let merged_live = runtime.merged_launcher_catalog(
            runtime
                .spotlight_indexer
                .as_ref()
                .map(|idx| idx.list_launcher_apps_snapshot())
                .unwrap_or_default(),
        );
        if let Some(found) = merged_live.into_iter().find(|e| e.id == app_id) {
            return Some(found);
        }
        if let Some(rec) = runtime
            .apps_recent_records()
            .into_iter()
            .find(|r| r.id == app_id)
        {
            return Some(SpotlightEntry {
                id: rec.id,
                title: rec.title,
                subtitle: String::new(),
                kind: shell_win32::SpotlightItemKind::Application,
                category: AppCategory::All,
                launch_path: rec.launch_path,
                hwnd: None,
                command_id: None,
                icon_path: rec.icon_path,
                aumid: rec.aumid,
            });
        }
        if let Some(aumid) = app_id
            .strip_prefix("uwp:")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(SpotlightEntry {
                id: app_id.to_string(),
                title: aumid.to_string(),
                subtitle: String::new(),
                kind: shell_win32::SpotlightItemKind::Application,
                category: AppCategory::Utilities,
                launch_path: Some(PathBuf::from(format!(r"shell:AppsFolder\{aumid}"))),
                hwnd: None,
                command_id: None,
                icon_path: None,
                aumid: Some(aumid.to_string()),
            });
        }
        None
    }

    /// Launches the selected application, records it in `AppsRecentStore` (atomic write on launch
    /// only, max 6 MRU), and dismisses the Apps Launcher **after** foreground permission handoff
    /// (`AllowSetForegroundWindow` + `ShellExecuteExW` / `ActivateApplication`) completes so
    /// Windows does not return the foreground lock to the previous window before launch.
    pub fn launch_app_by_id(&mut self, app_id: &str, runtime: &Arc<ShellRuntime>) {
        let entry_opt = self.resolve_entry_by_id(app_id, runtime);
        let Some(entry) = entry_opt else {
            self.close(runtime);
            let msg = format!("AppsLauncher launch_app_by_id unresolved app_id='{app_id}'");
            log_warn(&msg);
            eprintln!("[shell-app] {msg}");
            return;
        };
        let resolved_aumid =
            resolve_uwp_aumid(entry.aumid.as_deref(), entry.launch_path.as_deref());
        let effective_launch_path = entry.launch_path.clone().or_else(|| {
            resolved_aumid
                .as_ref()
                .map(|a| PathBuf::from(format!(r"shell:AppsFolder\{a}")))
        });
        let Some(launch_path) = effective_launch_path else {
            self.close(runtime);
            let msg = format!(
                "AppsLauncher launch_app_by_id missing launch_path/aumid app_id='{app_id}'"
            );
            log_warn(&msg);
            eprintln!("[shell-app] {msg}");
            return;
        };
        runtime.record_apps_launcher_launch(AppsRecentRecord {
            id: entry.id.clone(),
            title: entry.title.clone(),
            launch_path: Some(launch_path.clone()),
            icon_path: entry.icon_path.clone(),
            aumid: resolved_aumid.clone().or_else(|| entry.aumid.clone()),
        });
        classic::record_app_launch_timestamp(runtime, &entry.id);
        let shift_held = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0 };
        let target = crate::os_services::AppTargetSpec {
            app_id: entry.id.clone(),
            title: entry.title.clone(),
            exe_path: None,
            launch_path: Some(launch_path),
            aumid: resolved_aumid,
            ..Default::default()
        };

        // Grant foreground activation permission and register the launch transaction BEFORE
        // closing the overlay so Windows' foreground lock stays valid through `ShellExecuteExW` /
        // `ActivateApplication`.
        allow_set_foreground_window_any();
        let tx_id = runtime.begin_launch_transaction(&target);

        let deferred_close: Option<Box<dyn FnOnce() + Send + 'static>> =
            self.self_weak.clone().map(|weak| {
                let rt_close = Arc::clone(runtime);
                let cb: Box<dyn FnOnce() + Send + 'static> = Box::new(move || {
                    let rt_ui = Arc::clone(&rt_close);
                    rt_close.update_apps_launcher(move |state| {
                        if let Some(ctrl_arc) = weak.upgrade()
                            && let Ok(mut ctrl) = ctrl_arc.lock()
                            && ctrl.is_open
                        {
                            ctrl.close_with_state(state, &rt_ui);
                        }
                    });
                });
                cb
            });
        let close_inline_after_dispatch = deferred_close.is_none();

        crate::os_services::activate_or_launch_from_runtime_with_tx(
            "AppsLauncher",
            Arc::clone(runtime),
            target,
            shift_held,
            Some(tx_id),
            None,
            deferred_close,
        );
        if close_inline_after_dispatch {
            self.close(runtime);
        }
    }

    /// Toggles pinning/unpinning `app_id` in `ShellRuntime`'s single-writer `PinStore` and updates
    /// tile pin badges live WITHOUT closing the Apps Launcher window.
    pub fn toggle_pin_app(&self, app_id: &str, should_pin: bool, runtime: &Arc<ShellRuntime>) {
        let catalog_snapshot = if self.catalog.is_empty() {
            runtime
                .spotlight_indexer
                .as_ref()
                .map(|idx| runtime.merged_launcher_catalog(idx.list_launcher_apps_snapshot()))
                .unwrap_or_else(|| runtime.merged_launcher_catalog(Vec::new()))
        } else {
            self.catalog.clone()
        };
        let entry_opt = catalog_snapshot.iter().find(|e| e.id == app_id).cloned();
        if should_pin {
            if let Some(entry) = entry_opt
                && let Some(launch_path) = entry.launch_path.clone().or_else(|| {
                    entry
                        .aumid
                        .as_ref()
                        .map(|a| PathBuf::from(format!(r"shell:AppsFolder\{a}")))
                })
            {
                let exe_path = if launch_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                {
                    Some(launch_path.clone())
                } else {
                    entry.icon_path.clone().filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                    })
                };
                let pin = PinnedShortcut {
                    app_id: entry.id.clone(),
                    title: entry.title.clone(),
                    exe_path,
                    launch_path,
                    profile_directory: None,
                };
                runtime.pin_app_from_apps_launcher(pin);
            }
        } else {
            let launch_path = entry_opt.as_ref().and_then(|e| e.launch_path.as_deref());
            runtime.unpin_app_from_apps_launcher(app_id, launch_path);
        }
        let normalized_pins = runtime.pinned_app_id_set();
        let recents = runtime.apps_recent_records();
        let matched_ids =
            resolve_pinned_launcher_item_ids(&catalog_snapshot, &recents, &normalized_pins);
        runtime.update_apps_launcher(move |state| {
            state.set_pinned_app_ids(&matched_ids);
        });
    }

    fn spawn_deferred_catalog_ready_hydrator(
        &self,
        expected_gen: u64,
        runtime: &Arc<ShellRuntime>,
        classic: Option<classic::Config>,
    ) {
        let Some(indexer) = runtime.spotlight_indexer.clone() else {
            return;
        };
        let gen_ref = Arc::clone(&self.query_gen);
        let open_ref = Arc::clone(&self.is_open_flag);
        let vis_ref = Arc::clone(&self.visible_start_idx);
        let self_weak = self.self_weak.clone();
        let rt = Arc::clone(runtime);
        let session = Arc::clone(&self.session_icons);

        let _ = thread::Builder::new()
            .name("shell-apps-launcher-catalog-wait".into())
            .spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(5);
                while (!indexer.is_ready() || (classic.is_some() && !rt.uwp_discovery_complete()))
                    && Instant::now() < deadline
                {
                    if gen_ref.load(Ordering::Acquire) != expected_gen
                        || !open_ref.load(Ordering::Acquire)
                    {
                        return;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                if gen_ref.load(Ordering::Acquire) != expected_gen
                    || !open_ref.load(Ordering::Acquire)
                {
                    return;
                }
                let complete = indexer.is_ready() && rt.uwp_discovery_complete();
                let mut catalog = rt.merged_launcher_catalog(indexer.list_launcher_apps_snapshot());
                let (layout_path, per_page, layout_doc) =
                    classic::load_layout_and_merge_catalog(&rt, &mut catalog);
                if catalog.is_empty() {
                    return;
                }
                if let Some(ctrl_arc) = self_weak.as_ref().and_then(Weak::upgrade)
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    if ctrl.query_gen.load(Ordering::Acquire) != expected_gen || !ctrl.is_open {
                        return;
                    }
                    ctrl.catalog = catalog.clone();
                    ctrl.last_ranked_entries = catalog.clone();
                }
                let pinned_ids = rt.pinned_app_id_set();
                let recents = rt.apps_recent_records();
                let (recent_ui_items, mut misses) = build_recent_launcher_items_cached_only(
                    &recents,
                    &catalog,
                    &pinned_ids,
                    &rt,
                    &session,
                );
                let recent_miss_ids: HashSet<String> =
                    misses.iter().map(|m| m.app_id.clone()).collect();
                let (all_ui_items, grid_misses) =
                    build_apps_launcher_items_cached_only(&catalog, &pinned_ids, &rt, &session);
                misses.extend(
                    grid_misses
                        .into_iter()
                        .filter(|m| !recent_miss_ids.contains(&m.app_id)),
                );
                let locale = rt.locale();
                let (built_tiles, edit_handler, final_layout) = classic::prepare_tiles_and_handler(
                    layout_path,
                    per_page,
                    layout_doc,
                    &catalog,
                    &all_ui_items,
                    locale,
                    complete,
                );
                remap_misses_to_tile_order(&mut misses, &built_tiles);
                let priority_ids = ordered_priority_app_ids(&built_tiles, &recents);
                rt.icon_store.prioritize_launcher_icon_lru(&priority_ids);
                let sort_mode = classic::map_store_sort(final_layout.sort_mode());
                let generation = Arc::clone(&gen_ref);
                let latest = Arc::clone(&rt);
                rt.update_apps_launcher(move |state| {
                    if !state.is_open || generation.load(Ordering::Acquire) != expected_gen {
                        return;
                    }
                    state.sort_mode = sort_mode;
                    if let Some(cfg) = classic::Config::for_runtime(&latest) {
                        state.classic = Some(shell_ui::apps_launcher_classic::ClassicState::new(
                            cfg.columns,
                            cfg.rows,
                            built_tiles,
                            Some(edit_handler),
                        ));
                    } else {
                        state.classic = None;
                        state.set_floating_layout(built_tiles, Some(edit_handler));
                    }
                    state.set_all_apps(all_ui_items);
                    state.set_recent_apps(recent_ui_items);
                });
                let (uwp_misses, sta_misses) = partition_launcher_misses(misses);
                if !uwp_misses.is_empty() {
                    let g_mta = Arc::clone(&gen_ref);
                    let o_mta = Arc::clone(&open_ref);
                    let v_mta = Arc::clone(&vis_ref);
                    let rt_mta = Arc::clone(&rt);
                    let s_mta = Arc::clone(&session);
                    crate::os_services::thread_pool::submit_mta(move || {
                        hydrate_uwp_launcher_misses_on_mta(
                            uwp_misses,
                            expected_gen,
                            &g_mta,
                            &o_mta,
                            &v_mta,
                            &rt_mta,
                            &s_mta,
                        );
                    });
                }
                hydrate_launcher_misses_on_sta(
                    sta_misses,
                    expected_gen,
                    &gen_ref,
                    &open_ref,
                    &vis_ref,
                    &rt,
                    &session,
                );
            });
    }

    pub(super) fn spawn_icon_hydrator(
        &self,
        misses: Vec<LauncherIconMiss>,
        expected_gen: u64,
        runtime: &Arc<ShellRuntime>,
    ) {
        if misses.is_empty() {
            return;
        }
        let (uwp_misses, sta_misses) = partition_launcher_misses(misses);

        if !uwp_misses.is_empty() {
            let gen_ref = Arc::clone(&self.query_gen);
            let open_ref = Arc::clone(&self.is_open_flag);
            let vis_ref = Arc::clone(&self.visible_start_idx);
            let rt = Arc::clone(runtime);
            let session = Arc::clone(&self.session_icons);
            crate::os_services::thread_pool::submit_mta(move || {
                hydrate_uwp_launcher_misses_on_mta(
                    uwp_misses,
                    expected_gen,
                    &gen_ref,
                    &open_ref,
                    &vis_ref,
                    &rt,
                    &session,
                );
            });
        }

        if !sta_misses.is_empty() {
            let gen_ref = Arc::clone(&self.query_gen);
            let open_ref = Arc::clone(&self.is_open_flag);
            let vis_ref = Arc::clone(&self.visible_start_idx);
            let rt = Arc::clone(runtime);
            let session = Arc::clone(&self.session_icons);
            let _ = thread::Builder::new()
                .name("shell-apps-launcher-icons".into())
                .spawn(move || {
                    hydrate_launcher_misses_on_sta(
                        sta_misses,
                        expected_gen,
                        &gen_ref,
                        &open_ref,
                        &vis_ref,
                        &rt,
                        &session,
                    );
                });
        }
    }

    pub(super) fn clear_closed_catalog(&mut self) {
        self.catalog.clear();
        self.catalog.shrink_to_fit();
        self.last_ranked_entries.clear();
        self.last_ranked_entries.shrink_to_fit();
        retain_warm_session_icons(
            &self.session_icons,
            &self.warm_priority_ids,
            APPS_LAUNCHER_WARM_GPU_ICONS,
        );
    }

    pub fn close_with_state(&mut self, state: &mut AppsLauncherState, runtime: &ShellRuntime) {
        let _stage = enter_ui_stage(UiStage::SpotlightToggle);
        self.set_open_state(false);
        runtime.set_apps_launcher_open(false);
        self.query_gen.fetch_add(1, Ordering::AcqRel);
        self.pending_open = false;
        self.last_query.clear();
        self.last_category = AppsLauncherCategory::All;
        self.clear_closed_catalog();
        self.hide_and_release_native(runtime);
        clear_closed_launcher_state(state);
    }

    pub fn close(&mut self, runtime: &ShellRuntime) {
        let _stage = enter_ui_stage(UiStage::SpotlightToggle);
        let was_open = self.is_open || self.pending_open || self.hwnd != 0;
        self.set_open_state(false);
        self.query_gen.fetch_add(1, Ordering::AcqRel);
        self.pending_open = false;
        self.last_query.clear();
        self.last_category = AppsLauncherCategory::All;
        self.clear_closed_catalog();
        if was_open {
            runtime.set_apps_launcher_open(false);
            self.hide_and_release_native(runtime);
            runtime.update_apps_launcher(clear_closed_launcher_state);
        }
    }
}

/// Builds [`AppsLauncherCallbacks`] routing search/category filtering, launch + recent tracking,
/// live Pin/Unpin, and Escape dismissal into `AppsLauncherController` and `ShellRuntime`.
pub fn build_apps_launcher_callbacks(
    runtime: Arc<ShellRuntime>,
    controller: Arc<Mutex<AppsLauncherController>>,
) -> AppsLauncherCallbacks {
    classic::wire_refresh(&runtime, &controller);
    if let Ok(mut ctrl) = controller.lock() {
        ctrl.self_weak = Some(Arc::downgrade(&controller));
    }

    let rt_q = Arc::clone(&runtime);
    let ctrl_q = Arc::clone(&controller);
    let on_query_or_category_change_sync = Arc::new(move |query: &str, cat: AppsLauncherCategory| {
        if let Ok(mut ctrl) = ctrl_q.lock() {
            ctrl.apply_query_or_category_sync(query, cat, &rt_q)
        } else {
            Vec::new()
        }
    });

    let rt_launch = Arc::clone(&runtime);
    let ctrl_launch = Arc::clone(&controller);
    let on_launch_app = Arc::new(move |app_id: &str| {
        if let Ok(mut ctrl) = ctrl_launch.lock() {
            ctrl.launch_app_by_id(app_id, &rt_launch);
        }
    });

    let rt_pin = Arc::clone(&runtime);
    let ctrl_pin = Arc::clone(&controller);
    let on_toggle_pin_app = Arc::new(move |app_id: &str, should_pin: bool| {
        if let Ok(ctrl) = ctrl_pin.lock() {
            ctrl.toggle_pin_app(app_id, should_pin, &rt_pin);
        }
    });

    let rt_dismiss = Arc::clone(&runtime);
    let ctrl_dismiss = Arc::clone(&controller);
    let on_dismiss = Arc::new(move || {
        if let Ok(mut ctrl) = ctrl_dismiss.lock() {
            ctrl.close(&rt_dismiss);
        }
    });

    let visible_start = controller
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .visible_start_handle();
    let on_visible_range_change = Arc::new(move |first_idx: usize| {
        visible_start.store(first_idx, Ordering::Relaxed);
    });

    let rt_folder = Arc::clone(&runtime);
    let ctrl_folder = Arc::clone(&controller);
    let on_open_in_folder = Arc::new(move |app_id: &str| {
        if let Ok(mut ctrl) = ctrl_folder.lock() {
            ctrl.open_app_in_folder(app_id, &rt_folder);
        }
    });

    let rt_rename = Arc::clone(&runtime);
    let ctrl_rename = Arc::clone(&controller);
    let on_rename_app = Arc::new(move |app_id: &str, new_name: &str| {
        if let Ok(mut ctrl) = ctrl_rename.lock() {
            ctrl.rename_app(app_id, new_name, &rt_rename);
        }
    });

    let rt_remove = Arc::clone(&runtime);
    let ctrl_remove = Arc::clone(&controller);
    let on_remove_app = Arc::new(move |app_id: &str| {
        if let Ok(mut ctrl) = ctrl_remove.lock() {
            ctrl.remove_app_from_launcher(app_id, &rt_remove);
        }
    });

    let rt_props = Arc::clone(&runtime);
    let ctrl_props = Arc::clone(&controller);
    let on_show_properties = Arc::new(move |app_id: &str| {
        if let Ok(mut ctrl) = ctrl_props.lock() {
            ctrl.show_app_properties(app_id, &rt_props);
        }
    });

    let rt_uninstall = Arc::clone(&runtime);
    let ctrl_uninstall = Arc::clone(&controller);
    let on_uninstall_app = Arc::new(move |app_id: &str| {
        if let Ok(mut ctrl) = ctrl_uninstall.lock() {
            ctrl.uninstall_app(app_id, &rt_uninstall);
        }
    });

    let rt_toolbar = Arc::clone(&runtime);
    let ctrl_toolbar = Arc::clone(&controller);
    let on_toolbar_action = Arc::new(move |action: shell_ui::LauncherToolbarAction| {
        if let Ok(mut ctrl) = ctrl_toolbar.lock() {
            ctrl.handle_toolbar_action(action, &rt_toolbar);
        }
    });

    AppsLauncherCallbacks {
        on_query_or_category_change: None,
        on_query_or_category_change_sync: Some(on_query_or_category_change_sync),
        on_launch_app: Some(on_launch_app),
        on_toggle_pin_app: Some(on_toggle_pin_app),
        on_open_in_folder: Some(on_open_in_folder),
        on_rename_app: Some(on_rename_app),
        on_remove_app: Some(on_remove_app),
        on_show_properties: Some(on_show_properties),
        on_uninstall_app: Some(on_uninstall_app),
        on_toolbar_action: Some(on_toolbar_action),
        on_dismiss: Some(on_dismiss),
        on_visible_range_change: Some(on_visible_range_change),
    }
}

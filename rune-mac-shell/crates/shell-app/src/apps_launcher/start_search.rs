// Unified local search engine & action executor for the Nano Start Menu:
// Aggregates Calculator/Conversions, Direct Run/Paths, Full Apps (with Pinyin/fuzzy), Open Windows,
// Windows Settings & Control Panel deep-links, System Commands, and NanoSearch instant file hits
// in <5ms with zero network/web-search fallback.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use shell_ui::{
    StartMenuViewMode, StartSearchAction, StartSearchItem, StartSearchResultKind,
};
use shell_win32::{
    AppCategory, CMD_EMPTY_RECYCLE_BIN, CMD_LOCK_SCREEN, CMD_QUIT_SHELL, CMD_SLEEP,
    CMD_SYSTEM_SETTINGS, CMD_TASK_MANAGER, CMD_TOGGLE_DOCK_AUTOHIDE, CMD_TOGGLE_LANGUAGE,
    CMD_WIN_RUN_PREFIX, CMD_WIN_SETTING_PREFIX, SpotlightEntry, SpotlightItemKind,
    allow_set_foreground_window_any, builtin_commands_for_locale, copy_text_to_clipboard,
    empty_recycle_bin, evaluate_calculator, filter_and_rank_apps, fuzzy_score,
    is_windows_utility_or_system_tool, lock_workstation, log_warn, open_path_safely,
    open_settings_uri, open_system_settings, open_task_manager, parse_direct_run_target,
    restore_or_reopen_hwnd, reveal_in_explorer, score_builtin_command_query,
    search_windows_settings, shell_execute_with_result, show_file_properties, sleep_system,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR};

use crate::state::ShellRuntime;

use super::catalog::{SessionIconHandles, session_icon_handle};
use super::controller::AppsLauncherController;
use super::hydration::LauncherIconMiss;

const START_SEARCH_NANOSEARCH_TIMEOUT_MS: u64 = 6;
const START_SEARCH_MAX_APPS: usize = 12;
const START_SEARCH_MAX_SETTINGS: usize = 10;
const START_SEARCH_MAX_FILES: usize = 10;
const START_SEARCH_MAX_WINDOWS: usize = 4;
const CMD_START_NANOSEARCH_PREFIX: &str = "start:nanosearch:";

/// Resolved target stored alongside UI [`StartSearchItem`] rows so clicking or choosing a right-pane
/// quick action executes directly without re-scanning.
#[derive(Clone, Debug)]
pub(super) enum StartSearchTarget {
    App {
        entry: SpotlightEntry,
    },
    OpenWindow {
        hwnd: isize,
        fallback_path: Option<PathBuf>,
        fallback_aumid: Option<String>,
    },
    Setting {
        target: String,
    },
    RunCommand {
        raw: String,
    },
    BuiltinCommand {
        command_id: String,
    },
    FileOrFolder {
        path: PathBuf,
        is_dir: bool,
    },
    Calculator {
        result: String,
    },
}

fn entry_matches_pinned(entry: &SpotlightEntry, pinned: &HashSet<String>) -> bool {
    if pinned.contains(&entry.id.trim().to_ascii_lowercase()) {
        return true;
    }
    entry.launch_path.as_ref().is_some_and(|lp| {
        pinned.contains(&lp.to_string_lossy().trim().to_ascii_lowercase())
    })
}

fn is_runas_eligible_path(path: Option<&PathBuf>) -> bool {
    path.is_some_and(|p| {
        let low = p.to_string_lossy().to_ascii_lowercase();
        !low.starts_with("shell:")
            && (low.ends_with(".exe") || low.ends_with(".lnk") || low.ends_with(".msc") || low.ends_with(".bat") || low.ends_with(".cmd"))
    })
}

struct StartSearchCollector {
    items: Vec<StartSearchItem>,
    targets: HashMap<String, StartSearchTarget>,
    misses: Vec<LauncherIconMiss>,
    seen_ids: HashSet<String>,
    seen_titles: HashSet<String>,
}

impl StartSearchCollector {
    fn new() -> Self {
        Self {
            items: Vec::with_capacity(32),
            targets: HashMap::with_capacity(32),
            misses: Vec::new(),
            seen_ids: HashSet::with_capacity(32),
            seen_titles: HashSet::with_capacity(32),
        }
    }
}

fn append_direct_run_hit(
    trimmed: &str,
    runtime: &ShellRuntime,
    out: &mut StartSearchCollector,
) {
    let Some(direct) = parse_direct_run_target(trimmed, runtime.system_locale()) else {
        return;
    };
    let id = direct.id.clone();
    if !out.seen_ids.insert(id.clone()) {
        return;
    }
    match direct.kind {
        SpotlightItemKind::Folder | SpotlightItemKind::File => {
            if let Some(path) = direct.launch_path.clone() {
                let is_dir = direct.kind == SpotlightItemKind::Folder;
                let mut ui = StartSearchItem::new(
                    id.clone(),
                    direct.title.clone(),
                    direct.subtitle.clone(),
                    if is_dir {
                        StartSearchResultKind::Folder
                    } else {
                        StartSearchResultKind::File
                    },
                );
                ui.detail_path = path.display().to_string();
                ui.can_open_location = true;
                ui.can_properties = true;
                ui.copy_payload = Some(ui.detail_path.clone());
                out.targets.insert(id, StartSearchTarget::FileOrFolder { path, is_dir });
                out.items.push(ui);
            }
        }
        _ => {
            let Some(cmd_id) = direct.command_id.clone() else {
                return;
            };
            if let Some(setting_uri) = cmd_id.strip_prefix(CMD_WIN_SETTING_PREFIX) {
                let mut ui = StartSearchItem::new(
                    id.clone(),
                    direct.title.clone(),
                    direct.subtitle.clone(),
                    StartSearchResultKind::Setting,
                );
                ui.detail_path = setting_uri.to_owned();
                out.targets.insert(
                    id,
                    StartSearchTarget::Setting {
                        target: setting_uri.to_owned(),
                    },
                );
                out.items.push(ui);
            } else if let Some(raw_cmd) = cmd_id.strip_prefix(CMD_WIN_RUN_PREFIX) {
                let mut ui = StartSearchItem::new(
                    id.clone(),
                    direct.title.clone(),
                    direct.subtitle.clone(),
                    StartSearchResultKind::Command,
                );
                ui.detail_path = raw_cmd.to_owned();
                ui.can_run_as_admin = true;
                ui.copy_payload = Some(raw_cmd.to_owned());
                out.targets.insert(
                    id,
                    StartSearchTarget::RunCommand {
                        raw: raw_cmd.to_owned(),
                    },
                );
                out.items.push(ui);
            }
        }
    }
}

fn append_installed_app_hits(
    trimmed: &str,
    runtime: &ShellRuntime,
    fallback_catalog: &[SpotlightEntry],
    session_icons: &SessionIconHandles,
    out: &mut StartSearchCollector,
) {
    let pinned_ids = runtime.pinned_app_id_set();
    let start_pinned_ids: HashSet<String> = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .start_menu_pinned_ids
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    // Always query `full_app_catalog()` so UWP/MSIX apps (e.g. `Claude`) remain searchable even
    // when Launchpad's grid source is restricted to Desktop-only or UWP discovery completed after
    // `self.catalog` was snapshotted, while preserving any extra test/session entries in
    // `fallback_catalog`.
    let mut catalog = runtime.full_app_catalog();
    let _ = super::classic::load_layout_and_merge_catalog(runtime, &mut catalog);
    if !fallback_catalog.is_empty() {
        let mut present: HashSet<String> = catalog
            .iter()
            .map(|e| e.id.trim().to_ascii_lowercase())
            .collect();
        for entry in fallback_catalog {
            let key = entry.id.trim().to_ascii_lowercase();
            if present.insert(key) {
                catalog.push(entry.clone());
            }
        }
    }
    let ranked_apps = filter_and_rank_apps(&catalog, trimmed, AppCategory::All, runtime.is_zh());
    for entry in ranked_apps.into_iter().take(START_SEARCH_MAX_APPS) {
        if !out.seen_ids.insert(entry.id.clone()) {
            continue;
        }
        out.seen_titles.insert(entry.title.trim().to_lowercase());
        let can_open_loc = entry
            .launch_path
            .as_ref()
            .is_some_and(|p| !p.to_string_lossy().to_ascii_lowercase().starts_with("shell:"));
        let mut ui = StartSearchItem::new(
            entry.id.clone(),
            entry.title.clone(),
            entry.subtitle.clone(),
            StartSearchResultKind::App,
        );
        ui.is_pinned = entry_matches_pinned(&entry, &pinned_ids);
        ui.is_start_pinned = start_pinned_ids.contains(&entry.id.to_ascii_lowercase());
        ui.can_pin = true;
        ui.can_start_pin = true;
        ui.can_open_location = can_open_loc || entry.aumid.is_some();
        ui.can_run_as_admin = is_runas_eligible_path(entry.launch_path.as_ref());
        ui.can_properties = can_open_loc || entry.aumid.is_some();
        ui.can_uninstall = !is_windows_utility_or_system_tool(&entry);
        if let Some(ref lp) = entry.launch_path
            && can_open_loc
        {
            ui.detail_path = lp.display().to_string();
            ui.copy_payload = Some(ui.detail_path.clone());
        }
        if let Some(handle) = session_icon_handle(session_icons, runtime, &entry.id) {
            ui.set_gpu_icon(handle);
        } else if entry.icon_path.is_some() || entry.launch_path.is_some() || entry.aumid.is_some() {
            out.misses.push(LauncherIconMiss {
                grid_idx: None,
                app_id: entry.id.clone(),
                icon_path: entry.icon_path.clone(),
                launch_path: entry.launch_path.clone(),
                aumid: entry.aumid.clone(),
            });
        }
        out.targets.insert(entry.id.clone(), StartSearchTarget::App { entry });
        out.items.push(ui);
    }
}

fn append_open_window_hits(
    trimmed: &str,
    runtime: &ShellRuntime,
    session_icons: &SessionIconHandles,
    out: &mut StartSearchCollector,
) {
    let dock_entries = runtime
        .dock_entries
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    struct WindowMatch {
        score: i32,
        hwnd: isize,
        title: String,
        app_title: String,
        fallback_path: Option<PathBuf>,
        fallback_aumid: Option<String>,
    }
    let mut win_matches: Vec<WindowMatch> = Vec::new();
    for app in &dock_entries {
        for w in &app.windows {
            if w.title.trim().is_empty() {
                continue;
            }
            let sc = fuzzy_score(trimmed, &w.title).unwrap_or(0);
            if sc >= 34 {
                win_matches.push(WindowMatch {
                    score: sc,
                    hwnd: w.hwnd,
                    title: w.title.clone(),
                    app_title: app.title.clone(),
                    fallback_path: app.launch_path.clone().or_else(|| app.exe_path.clone()),
                    fallback_aumid: Some(app.app_id.clone()),
                });
            }
        }
    }
    win_matches.sort_by_key(|m| std::cmp::Reverse(m.score));
    for m in win_matches.into_iter().take(START_SEARCH_MAX_WINDOWS) {
        let id = format!("start:win:{}", m.hwnd);
        if !out.seen_ids.insert(id.clone()) {
            continue;
        }
        let mut ui = StartSearchItem::new(
            id.clone(),
            m.title,
            m.app_title,
            StartSearchResultKind::OpenWindow,
        );
        if let Some(ref a_id) = m.fallback_aumid
            && let Some(handle) = session_icon_handle(session_icons, runtime, a_id)
        {
            ui.set_gpu_icon(handle);
        }
        out.targets.insert(
            id,
            StartSearchTarget::OpenWindow {
                hwnd: m.hwnd,
                fallback_path: m.fallback_path,
                fallback_aumid: m.fallback_aumid,
            },
        );
        out.items.push(ui);
    }
}

fn append_settings_and_builtin_hits(
    trimmed: &str,
    runtime: &ShellRuntime,
    out: &mut StartSearchCollector,
) {
    let sys_locale = runtime.system_locale();
    for setting in search_windows_settings(trimmed, sys_locale, START_SEARCH_MAX_SETTINGS) {
        if !out.seen_ids.insert(setting.id.clone()) {
            continue;
        }
        let Some(cmd_id) = setting.command_id.as_deref() else {
            continue;
        };
        let target = cmd_id
            .strip_prefix(CMD_WIN_SETTING_PREFIX)
            .unwrap_or(cmd_id)
            .to_owned();
        let mut ui = StartSearchItem::new(
            setting.id.clone(),
            setting.title,
            setting.subtitle,
            StartSearchResultKind::Setting,
        );
        ui.detail_path = target.clone();
        ui.copy_payload = Some(target.clone());
        ui.can_run_as_admin = target.ends_with(".msc") || target.ends_with(".exe");
        out.targets.insert(setting.id, StartSearchTarget::Setting { target });
        out.items.push(ui);
    }

    let mut scored_cmds: Vec<(i32, SpotlightEntry)> = builtin_commands_for_locale(sys_locale)
        .into_iter()
        .filter_map(|cmd| {
            cmd.command_id.as_deref()?;
            let s = score_builtin_command_query(trimmed, &cmd).unwrap_or(0);
            (s >= 32).then_some((s, cmd))
        })
        .collect();
    scored_cmds.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, cmd) in scored_cmds.into_iter().take(5) {
        if out.seen_titles.contains(&cmd.title.trim().to_lowercase())
            || !out.seen_ids.insert(cmd.id.clone())
        {
            continue;
        }
        let Some(command_id) = cmd.command_id else {
            continue;
        };
        let ui = StartSearchItem::new(
            cmd.id.clone(),
            cmd.title,
            cmd.subtitle,
            StartSearchResultKind::Command,
        );
        out.targets
            .insert(cmd.id, StartSearchTarget::BuiltinCommand { command_id });
        out.items.push(ui);
    }
}

/// Runs the unified local Start Menu search across all local providers in `< 5 ms`.
pub(super) fn run_start_menu_search(
    query: &str,
    runtime: &Arc<ShellRuntime>,
    fallback_catalog: &[SpotlightEntry],
    session_icons: &SessionIconHandles,
) -> (Vec<StartSearchItem>, HashMap<String, StartSearchTarget>, Vec<LauncherIconMiss>) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return (Vec::new(), HashMap::new(), Vec::new());
    }
    let mut out = StartSearchCollector::new();

    // 1. Instant Calculator & Unit / Base Conversions (highest priority when matched).
    if let Some(calc_val) = evaluate_calculator(trimmed) {
        let id = format!("start:calc:{calc_val}");
        let mut item = StartSearchItem::new(
            id.clone(),
            calc_val.clone(),
            format!("= {trimmed}"),
            StartSearchResultKind::Calculator,
        );
        item.copy_payload = Some(calc_val.clone());
        item.detail_path = format!("{trimmed} = {calc_val}");
        out.seen_ids.insert(id.clone());
        out.targets.insert(id, StartSearchTarget::Calculator { result: calc_val });
        out.items.push(item);
    }

    // 2. Direct Run Command or Filesystem Path.
    append_direct_run_hit(trimmed, runtime, &mut out);
    // 3. Full Installed Apps + Custom Added Apps + System Tools.
    append_installed_app_hits(trimmed, runtime, fallback_catalog, session_icons, &mut out);
    // 4. Live Open Windows.
    append_open_window_hits(trimmed, runtime, session_icons, &mut out);
    // 5 & 6. Windows Settings & Built-in Shell Commands.
    append_settings_and_builtin_hits(trimmed, runtime, &mut out);
    // 7. Local Files & Folders via NanoSearch (zero-copy NTFS/USN instant search, <= 6ms timeout).
    if trimmed.chars().count() >= 2 {
        append_local_file_hits(
            trimmed,
            runtime,
            runtime.is_zh(),
            &mut out.items,
            &mut out.targets,
            &mut out.seen_ids,
        );
    }

    (out.items, out.targets, out.misses)
}

fn append_local_file_hits(
    trimmed: &str,
    runtime: &Arc<ShellRuntime>,
    is_zh: bool,
    items: &mut Vec<StartSearchItem>,
    targets: &mut HashMap<String, StartSearchTarget>,
    seen_ids: &mut HashSet<String>,
) {
    let search_prefs = runtime.search_preferences();
    if search_prefs.enabled
        && let Some(engine) = runtime.search_engine()
    {
        let resp = engine.query_spotlight(
            trimmed,
            START_SEARCH_MAX_FILES,
            START_SEARCH_NANOSEARCH_TIMEOUT_MS,
        );
        for hit in resp.hits {
            let id = format!("start:file:{}", hit.node_id);
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            let kind_tag = match (hit.is_dir, is_zh) {
                (true, true) => "文件夹",
                (true, false) => "Folder",
                (false, true) => "文件",
                (false, false) => "File",
            };
            let subtitle = if hit.parent_path.is_empty() {
                kind_tag.to_owned()
            } else {
                format!("{kind_tag} · {}", hit.parent_path)
            };
            let mut ui = StartSearchItem::new(
                id.clone(),
                hit.name,
                subtitle,
                if hit.is_dir {
                    StartSearchResultKind::Folder
                } else {
                    StartSearchResultKind::File
                },
            );
            ui.detail_path = hit.full_path.display().to_string();
            ui.can_open_location = true;
            ui.can_properties = true;
            ui.copy_payload = Some(ui.detail_path.clone());
            targets.insert(
                id,
                StartSearchTarget::FileOrFolder {
                    path: hit.full_path,
                    is_dir: hit.is_dir,
                },
            );
            items.push(ui);
        }
        if resp.total_matched > START_SEARCH_MAX_FILES {
            let id = format!("start:ns-all:{trimmed}");
            if seen_ids.insert(id.clone()) {
                let title = if is_zh {
                    format!("在 NanoSearch 中查看全部 {} 个文件", resp.total_matched)
                } else {
                    format!("View all {} files in NanoSearch", resp.total_matched)
                };
                let subtitle = if is_zh {
                    "NanoSearch 全盘瞬时搜索".to_owned()
                } else {
                    "NanoSearch Instant File Search".to_owned()
                };
                let ui = StartSearchItem::new(
                    id.clone(),
                    title,
                    subtitle,
                    StartSearchResultKind::Command,
                );
                targets.insert(
                    id,
                    StartSearchTarget::BuiltinCommand {
                        command_id: format!("{CMD_START_NANOSEARCH_PREFIX}{trimmed}"),
                    },
                );
                items.push(ui);
            }
        }
        return;
    }

    // Lightweight fallback when NanoSearch is disabled: bounded scan of Desktop/Downloads/Documents.
    let roots = crate::spotlight::user_common_search_roots();
    for entry in crate::spotlight::search_user_common_dirs_in(&roots, trimmed, 6, is_zh) {
        let Some(path) = entry.launch_path else {
            continue;
        };
        let is_dir = entry.kind == SpotlightItemKind::Folder;
        let id = format!("start:fb:{}", path.display());
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let mut ui = StartSearchItem::new(
            id.clone(),
            entry.title,
            entry.subtitle,
            if is_dir {
                StartSearchResultKind::Folder
            } else {
                StartSearchResultKind::File
            },
        );
        ui.detail_path = path.display().to_string();
        ui.can_open_location = true;
        ui.can_properties = true;
        ui.copy_payload = Some(ui.detail_path.clone());
        targets.insert(id, StartSearchTarget::FileOrFolder { path, is_dir });
        items.push(ui);
    }
}

fn run_elevated_command(file: &str, params: Option<&str>) {
    let verb = HSTRING::from("runas");
    let file_w = HSTRING::from(file);
    let params_w = params.map(HSTRING::from);
    let params_ptr = params_w
        .as_ref()
        .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file_w.as_ptr()),
            params_ptr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn split_command_and_args(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some((exe, tail)) = rest.split_once('"')
    {
        let args = tail.trim();
        return (
            exe.to_owned(),
            (!args.is_empty()).then(|| args.to_owned()),
        );
    }
    if let Some((exe, tail)) = trimmed.split_once(char::is_whitespace) {
        let args = tail.trim();
        (
            exe.to_owned(),
            (!args.is_empty()).then(|| args.to_owned()),
        )
    } else {
        (trimmed.to_owned(), None)
    }
}

impl AppsLauncherController {
    /// Persists Nano Start Menu view mode (`Grid` / `Grouped` / `List`) into `settings.json`.
    pub fn handle_view_mode_change(&self, mode: StartMenuViewMode, runtime: &Arc<ShellRuntime>) {
        let raw = mode.to_pref();
        let rt_save = Arc::clone(runtime);
        crate::os_services::thread_pool::submit_mta(move || {
            let mut store = rt_save
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if store.settings().preferences.start_menu_view_mode != raw {
                store.settings_mut().preferences.start_menu_view_mode = raw;
                if let Err(err) = store.save() {
                    log_warn(format!("Save start_menu_view_mode failed: {err}"));
                }
            }
        });
    }

    /// Persists a user-edited category group display name for Nano Start Menu `Grouped` mode.
    pub fn handle_rename_category_group(
        &self,
        category: shell_ui::AppsLauncherCategory,
        new_name: &str,
        runtime: &Arc<ShellRuntime>,
    ) {
        if category == shell_ui::AppsLauncherCategory::All {
            return;
        }
        let key = category.as_str().to_owned();
        let trimmed = new_name.trim().to_owned();
        let rt_save = Arc::clone(runtime);
        crate::os_services::thread_pool::submit_mta(move || {
            let mut store = rt_save
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let map = &mut store.settings_mut().preferences.start_menu_group_names;
            let changed = if trimmed.is_empty() {
                map.remove(&key).is_some()
            } else if map.get(&key).map(String::as_str) != Some(trimmed.as_str()) {
                map.insert(key, trimmed);
                true
            } else {
                false
            };
            if changed && let Err(err) = store.save() {
                log_warn(format!("Save start_menu_group_names failed: {err}"));
            }
        });
    }

    /// Synchronous unified local search handler for the Nano Start Menu.
    pub fn run_start_search_sync(
        &mut self,
        query: &str,
        runtime: &Arc<ShellRuntime>,
    ) -> Vec<StartSearchItem> {
        self.last_query = query.to_string();
        let expected_gen = self
            .query_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            .wrapping_add(1);
        let (items, targets, misses) =
            run_start_menu_search(query, runtime, &self.catalog, &self.session_icons);
        self.start_search_targets = targets;
        if !misses.is_empty() {
            self.spawn_icon_hydrator(misses, expected_gen, runtime);
        }
        items
    }

    fn ensure_ranked_entry(&mut self, entry: &SpotlightEntry) {
        if !self.last_ranked_entries.iter().any(|e| e.id == entry.id) {
            self.last_ranked_entries.push(entry.clone());
        }
    }

    fn execute_start_search_app_action(
        &mut self,
        item_id: &str,
        entry: SpotlightEntry,
        action: StartSearchAction,
        runtime: &Arc<ShellRuntime>,
    ) {
        match action {
            StartSearchAction::Open => {
                self.ensure_ranked_entry(&entry);
                self.launch_app_by_id(&entry.id, runtime);
            }
            StartSearchAction::RunAsAdmin => {
                self.close(runtime);
                if let Some(lp) = entry.launch_path {
                    let target_str = lp.display().to_string();
                    crate::os_services::thread_pool::submit_mta(move || {
                        allow_set_foreground_window_any();
                        run_elevated_command(&target_str, None);
                    });
                }
            }
            StartSearchAction::OpenLocation => {
                self.ensure_ranked_entry(&entry);
                self.open_app_in_folder(&entry.id, runtime);
            }
            StartSearchAction::TogglePin => {
                let pinned = runtime.pinned_app_id_set();
                let currently_pinned = entry_matches_pinned(&entry, &pinned);
                self.ensure_ranked_entry(&entry);
                self.toggle_pin_app(&entry.id, !currently_pinned, runtime);
                let id_owned = item_id.to_owned();
                let next_pinned = !currently_pinned;
                runtime.update_apps_launcher(move |st| {
                    for it in &mut st.start_search_results {
                        if it.id == id_owned {
                            it.is_pinned = next_pinned;
                        }
                    }
                });
            }
            StartSearchAction::ToggleStartPin => {
                let target_id = entry.id.clone();
                let next_pinned = {
                    let mut store = runtime
                        .stores.settings_store
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let list = &mut store.settings_mut().preferences.start_menu_pinned_ids;
                    if let Some(pos) = list.iter().position(|id| id.eq_ignore_ascii_case(&target_id))
                    {
                        list.remove(pos);
                        false
                    } else {
                        list.insert(0, target_id.clone());
                        true
                    }
                };
                let rt_save = Arc::clone(runtime);
                crate::os_services::thread_pool::submit_mta(move || {
                    let store = rt_save
                        .stores.settings_store
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if let Err(err) = store.save() {
                        log_warn(format!("Save start_menu_pinned_ids failed: {err}"));
                    }
                });
                let id_owned = item_id.to_owned();
                runtime.update_apps_launcher(move |st| {
                    for it in &mut st.start_search_results {
                        if it.id == id_owned {
                            it.is_start_pinned = next_pinned;
                        }
                    }
                });
            }
            StartSearchAction::Properties => {
                self.ensure_ranked_entry(&entry);
                self.show_app_properties(&entry.id, runtime);
            }
            StartSearchAction::Uninstall => {
                self.ensure_ranked_entry(&entry);
                self.uninstall_app(&entry.id, runtime);
            }
            StartSearchAction::CopyText => {
                if let Some(lp) = entry.launch_path {
                    let _ = copy_text_to_clipboard(&lp.display().to_string());
                }
            }
        }
    }

    fn execute_start_search_file_action(
        &mut self,
        path: PathBuf,
        is_dir: bool,
        action: StartSearchAction,
        runtime: &Arc<ShellRuntime>,
    ) {
        match action {
            StartSearchAction::Properties => {
                self.close(runtime);
                crate::os_services::thread_pool::submit_mta(move || {
                    let _ = show_file_properties(0, &path);
                });
            }
            StartSearchAction::CopyText => {
                let _ = copy_text_to_clipboard(&path.display().to_string());
            }
            StartSearchAction::OpenLocation => {
                self.close(runtime);
                let target_dir = path.parent().map(PathBuf::from);
                if !runtime.files_preferences().enabled
                    || crate::features::files_bridge::try_open_files(target_dir).is_err()
                {
                    crate::os_services::thread_pool::submit_mta(move || {
                        allow_set_foreground_window_any();
                        let _ = reveal_in_explorer(&path);
                    });
                }
            }
            _ => {
                self.close(runtime);
                let handled = is_dir
                    && runtime.files_preferences().enabled
                    && crate::features::files_bridge::try_open_files(Some(path.clone())).is_ok();
                if !handled {
                    crate::os_services::thread_pool::submit_mta(move || {
                        allow_set_foreground_window_any();
                        let _ = open_path_safely(&path);
                    });
                }
            }
        }
    }

    /// Executes an action (`Open`, `RunAsAdmin`, `OpenLocation`, `CopyText`, `TogglePin`) on a
    /// Nano Start Menu search hit.
    pub fn execute_start_search_action(
        &mut self,
        item_id: &str,
        action: StartSearchAction,
        runtime: &Arc<ShellRuntime>,
    ) {
        let Some(target) = self.start_search_targets.get(item_id).cloned() else {
            // Fallback to normal app launch if target was an app ID.
            if action == StartSearchAction::Open {
                self.launch_app_by_id(item_id, runtime);
            }
            return;
        };

        match (target, action) {
            (StartSearchTarget::Calculator { result }, _) => {
                self.close(runtime);
                let _ = copy_text_to_clipboard(&result);
            }
            (StartSearchTarget::App { entry }, act) => {
                self.execute_start_search_app_action(item_id, entry, act, runtime);
            }
            (
                StartSearchTarget::OpenWindow {
                    hwnd,
                    fallback_path,
                    fallback_aumid,
                },
                _,
            ) => {
                self.close(runtime);
                crate::os_services::thread_pool::submit_mta(move || {
                    allow_set_foreground_window_any();
                    if restore_or_reopen_hwnd(hwnd, fallback_path.as_deref()).is_err()
                        && fallback_aumid.is_some()
                    {
                        crate::state::launch_app_entry_async(
                            "StartMenu-OpenWindow",
                            None,
                            fallback_aumid,
                        );
                    }
                });
            }
            (StartSearchTarget::Setting { target }, StartSearchAction::CopyText) => {
                let _ = copy_text_to_clipboard(&target);
            }
            (StartSearchTarget::Setting { target }, StartSearchAction::RunAsAdmin) => {
                self.close(runtime);
                let (file, args) = split_command_and_args(&target);
                crate::os_services::thread_pool::submit_mta(move || {
                    allow_set_foreground_window_any();
                    run_elevated_command(&file, args.as_deref());
                });
            }
            (StartSearchTarget::Setting { target }, _) => {
                self.close(runtime);
                crate::os_services::thread_pool::submit_mta(move || {
                    allow_set_foreground_window_any();
                    if target.to_ascii_lowercase().starts_with("ms-settings:")
                        || target.to_ascii_lowercase().starts_with("shell:")
                    {
                        let _ = open_settings_uri(&target);
                    } else {
                        let (file, args) = split_command_and_args(&target);
                        let _ = shell_execute_with_result(None, &file, args.as_deref());
                    }
                });
            }
            (StartSearchTarget::RunCommand { raw }, StartSearchAction::CopyText) => {
                let _ = copy_text_to_clipboard(&raw);
            }
            (StartSearchTarget::RunCommand { raw }, StartSearchAction::RunAsAdmin) => {
                self.close(runtime);
                let (file, args) = split_command_and_args(&raw);
                crate::os_services::thread_pool::submit_mta(move || {
                    allow_set_foreground_window_any();
                    run_elevated_command(&file, args.as_deref());
                });
            }
            (StartSearchTarget::RunCommand { raw }, _) => {
                self.close(runtime);
                let (file, args) = split_command_and_args(&raw);
                crate::os_services::thread_pool::submit_mta(move || {
                    allow_set_foreground_window_any();
                    let _ = shell_execute_with_result(None, &file, args.as_deref());
                });
            }
            (StartSearchTarget::FileOrFolder { path, is_dir }, act) => {
                self.execute_start_search_file_action(path, is_dir, act, runtime);
            }
            (StartSearchTarget::BuiltinCommand { command_id }, _) => {
                self.close(runtime);
                execute_start_builtin_command(&command_id, runtime);
            }
        }
    }
}

fn execute_start_builtin_command(cmd_id: &str, runtime: &Arc<ShellRuntime>) {
    if let Some(q) = cmd_id.strip_prefix(CMD_START_NANOSEARCH_PREFIX) {
        runtime.open_search_window(Some(q.to_owned()));
        return;
    }
    match cmd_id {
        CMD_LOCK_SCREEN => {
            crate::os_services::thread_pool::submit_mta(|| {
                let _ = lock_workstation();
            });
        }
        CMD_SLEEP => {
            crate::os_services::thread_pool::submit_mta(|| {
                let _ = sleep_system();
            });
        }
        CMD_EMPTY_RECYCLE_BIN => {
            let rt = Arc::clone(runtime);
            crate::os_services::thread_pool::submit_mta(move || {
                let _ = empty_recycle_bin();
                rt.refresh_recycle_bin_with_followup();
            });
        }
        CMD_SYSTEM_SETTINGS => {
            crate::os_services::thread_pool::submit_mta(|| {
                let _ = open_system_settings();
            });
        }
        CMD_TASK_MANAGER => {
            let use_monitor = runtime
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .nano_monitor
                .enabled;
            if use_monitor {
                runtime.open_monitor_window(None);
            } else {
                crate::os_services::thread_pool::submit_mta(|| {
                    let _ = open_task_manager();
                });
            }
        }
        CMD_TOGGLE_DOCK_AUTOHIDE => {
            let _ = runtime.toggle_dock_auto_hide();
        }
        CMD_TOGGLE_LANGUAGE => {
            let _ = runtime.locale();
        }
        CMD_QUIT_SHELL => {
            runtime.request_user_quit();
        }
        _ => {}
    }
}

/// Ensures `start_search_targets` stays empty while Start Menu is closed (0 RAM held idle).
pub(super) fn clear_start_search_targets(targets: &mut HashMap<String, StartSearchTarget>) {
    targets.clear();
    targets.shrink_to_fit();
}

// Spotlight UI callbacks, activated-entry dispatch, ranked search merging, and built-in commands.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;

use shell_ui::{SPOTLIGHT_MAX_VISIBLE_RESULTS, SpotlightCallbacks};
use shell_win32::{
    AppCategory, CMD_EMPTY_RECYCLE_BIN, CMD_LOCK_SCREEN, CMD_QUIT_SHELL, CMD_SLEEP,
    CMD_SYSTEM_SETTINGS, CMD_TASK_MANAGER, CMD_TOGGLE_DOCK_AUTOHIDE, CMD_TOGGLE_LANGUAGE,
    SpotlightEntry, SpotlightItemKind, allow_set_foreground_window_any, copy_text_to_clipboard,
    empty_recycle_bin, evaluate_calculator, filter_and_rank_apps, lock_workstation, log_warn,
    open_system_settings, open_task_manager, restore_or_reopen_hwnd, sleep_system,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};

use crate::popovers::{PopoverController, apply_locale_everywhere};
use crate::state::{ShellRuntime, launch_app_entry_async, merge_shortcut_and_uwp_entries};

use super::controller::SpotlightController;

const CMD_OPEN_NANOSEARCH_PREFIX: &str = "nanosearch:query:";
const CMD_OPEN_APPMGR: &str = "nanoappmgr:open";
const SPOTLIGHT_NANOSEARCH_TIMEOUT_MS: u64 = 8;
/// Builds [`SpotlightCallbacks`] connected to [`SpotlightController`].
pub fn build_spotlight_callbacks(
    runtime: Arc<ShellRuntime>,
    popovers: Arc<Mutex<PopoverController>>,
    spotlight: Arc<Mutex<SpotlightController>>,
) -> SpotlightCallbacks {
    let rt_q = Arc::clone(&runtime);
    let sp_q = Arc::clone(&spotlight);
    let on_query_change_sync = Arc::new(move |query: &str| {
        SpotlightController::handle_query_change_sync_arc(&sp_q, query, &rt_q)
    });

    let rt_act = Arc::clone(&runtime);
    let pop_act = Arc::clone(&popovers);
    let sp_act = Arc::clone(&spotlight);
    let on_activate_result = Arc::new(move |id: &str| {
        let entry_opt = sp_act
            .lock()
            .ok()
            .and_then(|ctrl| ctrl.resolve_entry_by_id(id, &rt_act));
        allow_set_foreground_window_any();
        if let Some(entry) = entry_opt {
            dispatch_activated_spotlight_entry(entry, &rt_act, &pop_act, &sp_act);
        } else {
            SpotlightController::close_arc(&sp_act, &rt_act);
            let msg = format!("Spotlight on_activate_result unresolved id='{id}'");
            log_warn(&msg);
            eprintln!("[shell-app] {msg}");
        }
    });

    let rt_calc = Arc::clone(&runtime);
    let sp_calc = Arc::clone(&spotlight);
    let on_copy_calculator = Arc::new(move |value: &str| {
        SpotlightController::close_arc(&sp_calc, &rt_calc);
        if let Err(err) = copy_text_to_clipboard(value) {
            eprintln!("[shell-app] copy_text_to_clipboard failed: {err}");
        }
    });

    let rt_dismiss = Arc::clone(&runtime);
    let sp_dismiss = Arc::clone(&spotlight);
    let on_dismiss = Arc::new(move || {
        SpotlightController::close_arc(&sp_dismiss, &rt_dismiss);
    });

    SpotlightCallbacks {
        on_query_change: None,
        on_query_change_sync: Some(on_query_change_sync),
        on_activate_result: Some(on_activate_result),
        on_copy_calculator: Some(on_copy_calculator),
        on_dismiss: Some(on_dismiss),
    }
}

fn schedule_spotlight_close_on_ui(
    spotlight: Arc<Mutex<SpotlightController>>,
    runtime: Arc<ShellRuntime>,
) {
    let rt_ui = Arc::clone(&runtime);
    runtime.windows.spotlight_handle.update(move |state, _| {
        SpotlightController::close_if_open_with_state(&spotlight, state, &rt_ui);
    });
}

fn dispatch_activated_spotlight_entry(
    entry: SpotlightEntry,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    match entry.kind {
        SpotlightItemKind::Calculator => {
            SpotlightController::close_arc(spotlight, runtime);
            if let Some(val) = entry.command_id {
                let _ = copy_text_to_clipboard(&val);
            }
        }
        SpotlightItemKind::OpenWindow => {
            if let Some(hwnd) = entry.hwnd {
                let fallback_path = entry.launch_path.clone();
                let fallback_aumid = entry.aumid.clone();
                let sp_close = Arc::clone(spotlight);
                let rt_close = Arc::clone(runtime);
                let spawn_res = thread::Builder::new()
                    .name("shell-spotlight-focus".into())
                    .spawn(move || {
                        allow_set_foreground_window_any();
                        if let Err(err) = restore_or_reopen_hwnd(hwnd, fallback_path.as_deref()) {
                            let msg = format!(
                                "Spotlight restore_or_reopen_hwnd(0x{hwnd:x}) failed: {err}"
                            );
                            log_warn(&msg);
                            eprintln!("[shell-app] {msg}");
                            if fallback_aumid.is_some() {
                                launch_app_entry_async(
                                    "Spotlight-OpenWindow",
                                    None,
                                    fallback_aumid,
                                );
                            }
                        }
                        schedule_spotlight_close_on_ui(sp_close, rt_close);
                    });
                if let Err(err) = spawn_res {
                    SpotlightController::close_arc(spotlight, runtime);
                    let msg = format!("Spotlight spawn shell-spotlight-focus failed: {err}");
                    log_warn(&msg);
                    eprintln!("[shell-app] {msg}");
                }
            } else {
                SpotlightController::close_arc(spotlight, runtime);
            }
        }
        SpotlightItemKind::Application => {
            let shift_held = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0 };
            let target = crate::os_services::AppTargetSpec {
                app_id: entry.id,
                title: entry.title,
                exe_path: None,
                launch_path: entry.launch_path,
                aumid: entry.aumid,
                ..Default::default()
            };
            // Keep Spotlight holding Windows' foreground lock until the worker finishes
            // `AllowSetForegroundWindow` + `ShellExecuteExW`/`ActivateApplication`, then dismiss
            // cleanly on Rune's UI thread via `on_launch_dispatched`.
            allow_set_foreground_window_any();
            let tx_id = runtime.begin_launch_transaction(&target);
            let sp_close = Arc::clone(spotlight);
            let rt_close = Arc::clone(runtime);
            let on_launch_dispatched: Box<dyn FnOnce() + Send + 'static> = Box::new(move || {
                schedule_spotlight_close_on_ui(sp_close, rt_close);
            });
            crate::os_services::activate_or_launch_from_runtime_with_tx(
                "Spotlight",
                Arc::clone(runtime),
                target,
                shift_held,
                Some(tx_id),
                None,
                Some(on_launch_dispatched),
            );
        }
        SpotlightItemKind::Command => {
            if let Some(cmd) = entry.command_id {
                if matches!(cmd.as_str(), CMD_SYSTEM_SETTINGS | CMD_TASK_MANAGER) {
                    execute_spotlight_command_with_deferred_close(&cmd, runtime, spotlight);
                } else {
                    SpotlightController::close_arc(spotlight, runtime);
                    execute_spotlight_command(&cmd, runtime, popovers, spotlight);
                }
            } else {
                SpotlightController::close_arc(spotlight, runtime);
            }
        }
        SpotlightItemKind::Folder => {
            SpotlightController::close_arc(spotlight, runtime);
            let path = entry.launch_path;
            let fallback = if runtime.files_preferences().enabled {
                crate::features::files_bridge::try_open_files(path)
                    .err()
                    .flatten()
            } else {
                path
            };
            if let Some(dir) = fallback {
                crate::os_services::thread_pool::submit_mta(move || {
                    allow_set_foreground_window_any();
                    if let Err(err) = shell_win32::open_path_safely(&dir) {
                        eprintln!("[shell-app] Spotlight open folder failed: {err}");
                    }
                });
            }
        }
        SpotlightItemKind::File => {
            let shift_held = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0 };
            SpotlightController::close_arc(spotlight, runtime);
            if let Some(file_path) = entry.launch_path {
                if shift_held {
                    let fallback = if runtime.files_preferences().enabled {
                        crate::features::files_bridge::try_open_files(Some(file_path))
                            .err()
                            .flatten()
                    } else {
                        Some(file_path)
                    };
                    if let Some(file_path) = fallback {
                        crate::os_services::thread_pool::submit_mta(move || {
                            allow_set_foreground_window_any();
                            if let Err(err) = shell_win32::reveal_in_explorer(&file_path) {
                                eprintln!("[shell-app] Spotlight reveal file failed: {err}");
                            }
                        });
                    }
                } else {
                    if let Some(engine) = runtime.search_engine() {
                        engine.record_open(&file_path);
                    }
                    crate::os_services::thread_pool::submit_mta(move || {
                        allow_set_foreground_window_any();
                        if let Err(err) = shell_win32::open_path_safely(&file_path) {
                            eprintln!("[shell-app] Spotlight open file failed: {err}");
                        }
                    });
                }
            }
        }
    }
}

fn execute_spotlight_command_with_deferred_close(
    cmd_id: &str,
    runtime: &Arc<ShellRuntime>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    let sp_close = Arc::clone(spotlight);
    let rt_close = Arc::clone(runtime);
    let is_settings = cmd_id == CMD_SYSTEM_SETTINGS;
    let spawn_res = thread::Builder::new()
        .name("shell-spotlight-cmd".into())
        .spawn(move || {
            allow_set_foreground_window_any();
            if is_settings {
                if let Err(err) = open_system_settings() {
                    eprintln!("[shell-app] Spotlight open_system_settings failed: {err}");
                }
            } else if let Err(err) = open_task_manager() {
                eprintln!("[shell-app] Spotlight open_task_manager failed: {err}");
            }
            schedule_spotlight_close_on_ui(sp_close, rt_close);
        });
    if spawn_res.is_err() {
        SpotlightController::close_arc(spotlight, runtime);
    }
}

pub(super) fn compute_ranked_entries(
    query: &str,
    runtime: &Arc<ShellRuntime>,
) -> (Vec<SpotlightEntry>, Option<String>) {
    runtime.ensure_uwp_discovery_started();
    let calc = evaluate_calculator(query);
    let is_zh = runtime.is_zh();
    let mut entries: Vec<SpotlightEntry> = if let Some(ref indexer) = runtime.spotlight_indexer {
        indexer.ensure_scan_started();
        let dock_apps = runtime
            .dock_entries
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        // Exclude SpotlightItemKind::Calculator from the list rows because SpotlightView renders
        // its dedicated calculator result banner above the results list.
        indexer
            .search_with_dock_apps_for_locale(
                query,
                &dock_apps,
                SPOTLIGHT_MAX_VISIBLE_RESULTS + 1,
                runtime.system_locale(),
            )
            .into_iter()
            .filter(|e| e.kind != SpotlightItemKind::Calculator)
            .take(SPOTLIGHT_MAX_VISIBLE_RESULTS)
            .collect()
    } else {
        Vec::new()
    };

    // Merge WinRT UWP/MSIX apps into Spotlight search results (deduplicated against `.lnk` and
    // open-window matches) whenever the user types a query or room remains in top results.
    let uwp_apps = runtime.discovered_uwp_apps_snapshot();
    if !uwp_apps.is_empty() && !query.trim().is_empty() {
        let uwp_entries = merge_shortcut_and_uwp_entries(Vec::new(), uwp_apps, runtime.locale());
        let uwp_ranked = filter_and_rank_apps(&uwp_entries, query, AppCategory::All, is_zh);
        for candidate in uwp_ranked {
            if entries.len() >= SPOTLIGHT_MAX_VISIBLE_RESULTS {
                break;
            }
            let cand_aumid = candidate
                .aumid
                .as_deref()
                .map(|a| a.trim().to_ascii_lowercase());
            let cand_title = candidate.title.trim().to_ascii_lowercase();
            let dup = entries.iter().any(|e| {
                let same_aumid = cand_aumid.as_ref().is_some_and(|ca| {
                    e.aumid
                        .as_deref()
                        .is_some_and(|ea| ea.trim().to_ascii_lowercase() == *ca)
                });
                let same_title = e.kind == SpotlightItemKind::Application
                    && e.title.trim().to_ascii_lowercase() == cand_title;
                same_aumid || same_title
            });
            if !dup {
                entries.push(candidate);
            }
        }
    }

    let appmgr_prefs = runtime.appmgr_preferences();
    if appmgr_prefs.enabled && appmgr_prefs.index_for_spotlight {
        maybe_prepend_appmgr_spotlight_entry(&mut entries, query, is_zh);
    }

    let search_prefs = runtime.search_preferences();
    if search_prefs.enabled
        && search_prefs.integrate_spotlight
        && query.trim().chars().count() >= 2
    {
        append_nanosearch_spotlight_hits(&mut entries, query, runtime, &search_prefs, is_zh);
    }

    for entry in &mut entries {
        if entry.subtitle.trim().is_empty() {
            entry.subtitle = match entry.kind {
                SpotlightItemKind::Folder => {
                    if is_zh { "文件夹" } else { "Folder" }.to_owned()
                }
                SpotlightItemKind::File => {
                    if is_zh { "文件" } else { "File" }.to_owned()
                }
                _ => entry.subtitle.clone(),
            };
        }
    }

    (entries, calc)
}

fn execute_spotlight_command(
    cmd_id: &str,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
    spotlight: &Arc<Mutex<SpotlightController>>,
) {
    match cmd_id {
        CMD_LOCK_SCREEN => {
            crate::os_services::thread_pool::submit_mta(|| {
                if let Err(err) = lock_workstation() {
                    eprintln!("[shell-app] Spotlight lock_workstation failed: {err}");
                }
            });
        }
        CMD_SLEEP => {
            crate::os_services::thread_pool::submit_mta(|| {
                if let Err(err) = sleep_system() {
                    eprintln!("[shell-app] Spotlight sleep_system failed: {err}");
                }
            });
        }
        CMD_EMPTY_RECYCLE_BIN => {
            let rt = Arc::clone(runtime);
            thread::spawn(move || {
                if let Err(err) = empty_recycle_bin() {
                    eprintln!("[shell-app] Spotlight empty_recycle_bin failed: {err}");
                }
                rt.refresh_recycle_bin_with_followup();
            });
        }
        CMD_SYSTEM_SETTINGS => {
            thread::spawn(|| {
                if let Err(err) = open_system_settings() {
                    eprintln!("[shell-app] Spotlight open_system_settings failed: {err}");
                }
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
                thread::spawn(|| {
                    if let Err(err) = open_task_manager() {
                        eprintln!("[shell-app] Spotlight open_task_manager failed: {err}");
                    }
                });
            }
        }
        CMD_TOGGLE_DOCK_AUTOHIDE => {
            let _ = runtime.toggle_dock_auto_hide();
        }
        CMD_TOGGLE_LANGUAGE => {
            let next = runtime.locale().toggle();
            apply_locale_everywhere(next, runtime, popovers, spotlight);
        }
        CMD_QUIT_SHELL => {
            runtime.request_user_quit();
        }
        CMD_OPEN_APPMGR => {
            runtime.open_app_manager_window(None, false);
        }
        other => {
            if let Some(q) = other.strip_prefix(CMD_OPEN_NANOSEARCH_PREFIX) {
                runtime.open_search_window(Some(q.to_owned()));
            }
        }
    }
}

fn maybe_prepend_appmgr_spotlight_entry(
    entries: &mut Vec<SpotlightEntry>,
    query: &str,
    is_zh: bool,
) {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return;
    }
    const KEYWORDS: &[&str] = &[
        "应用管理",
        "软件管理",
        "卸载",
        "nanoappmanager",
        "appmgr",
        "app manager",
        "uninstall",
    ];
    let matched = KEYWORDS.iter().any(|kw| kw.contains(&q) || q.contains(kw));
    if !matched {
        return;
    }
    if entries
        .iter()
        .any(|e| e.command_id.as_deref() == Some(CMD_OPEN_APPMGR))
    {
        return;
    }
    let entry = SpotlightEntry {
        id: "builtin:nanoappmanager".to_owned(),
        title: if is_zh {
            "NanoAppManager 应用管理".to_owned()
        } else {
            "NanoAppManager".to_owned()
        },
        subtitle: if is_zh {
            "卸载残留清理 · 启动项 · 隐私防护 · 数据迁移".to_owned()
        } else {
            "App Uninstall · Startup · Privacy · Data Migration".to_owned()
        },
        kind: SpotlightItemKind::Command,
        category: AppCategory::Utilities,
        launch_path: None,
        hwnd: None,
        command_id: Some(CMD_OPEN_APPMGR.to_owned()),
        icon_path: None,
        aumid: None,
    };
    entries.insert(0, entry);
    entries.truncate(SPOTLIGHT_MAX_VISIBLE_RESULTS);
}

fn append_nanosearch_spotlight_hits(
    entries: &mut Vec<SpotlightEntry>,
    query: &str,
    runtime: &Arc<ShellRuntime>,
    prefs: &shell_win32::NanoSearchPreferences,
    is_zh: bool,
) {
    let Some(engine) = runtime.search_engine() else {
        return;
    };
    let room = SPOTLIGHT_MAX_VISIBLE_RESULTS.saturating_sub(entries.len());
    if room == 0 {
        return;
    }
    let max_files = (prefs.max_spotlight_results as usize).clamp(3, 10).min(room);
    let resp = engine.query_spotlight(query, max_files, SPOTLIGHT_NANOSEARCH_TIMEOUT_MS);
    if resp.hits.is_empty() {
        return;
    }

    let show_handoff = resp.total_matched > max_files && room >= 2;
    let take_hits = if show_handoff {
        max_files.saturating_sub(1)
    } else {
        max_files
    };

    for hit in resp.hits.into_iter().take(take_hits) {
        if entries
            .iter()
            .any(|e| e.launch_path.as_deref() == Some(hit.full_path.as_path()))
        {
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
        entries.push(SpotlightEntry {
            id: format!("ns-hit:{}", hit.node_id),
            title: hit.name,
            subtitle,
            kind: if hit.is_dir {
                SpotlightItemKind::Folder
            } else {
                SpotlightItemKind::File
            },
            category: AppCategory::Utilities,
            launch_path: Some(hit.full_path.clone()),
            hwnd: None,
            command_id: None,
            icon_path: Some(hit.full_path),
            aumid: None,
        });
    }

    if show_handoff && entries.len() < SPOTLIGHT_MAX_VISIBLE_RESULTS {
        let trimmed = query.trim();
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
        entries.push(SpotlightEntry {
            id: format!("ns-handoff:{trimmed}"),
            title,
            subtitle,
            kind: SpotlightItemKind::Command,
            category: AppCategory::Utilities,
            launch_path: None,
            hwnd: None,
            command_id: Some(format!("{CMD_OPEN_NANOSEARCH_PREFIX}{trimmed}")),
            icon_path: None,
            aumid: None,
        });
    }
}

/// Maximum number of local file/folder entries supplemented into Spotlight per query.
pub(crate) const SPOTLIGHT_MAX_FILE_RESULTS: usize = 6;
const SPOTLIGHT_FILE_SCAN_MAX_VISITED: usize = 400;
const SPOTLIGHT_FILE_SCAN_MAX_DEPTH: usize = 2;

/// Returns user Desktop, Downloads, and Documents directories using pure env/path probing
/// (safe on MTA pool with zero STA COM calls).
pub(crate) fn user_common_search_roots() -> Vec<PathBuf> {
    let Some(profile) = std::env::var_os("USERPROFILE") else {
        return Vec::new();
    };
    let base = PathBuf::from(profile);
    ["Desktop", "Downloads", "Documents"]
        .into_iter()
        .map(|sub| base.join(sub))
        .filter(|p| p.is_dir())
        .collect()
}

/// Bounded BFS scan across `roots` (depth <= 2, visited <= 400) matching `query` by filename.
pub(crate) fn search_user_common_dirs_in(
    roots: &[PathBuf],
    query: &str,
    max_results: usize,
    is_zh: bool,
) -> Vec<SpotlightEntry> {
    let needle = query.trim().to_lowercase();
    if needle.chars().count() < 2 || max_results == 0 {
        return Vec::new();
    }
    let mut queue = VecDeque::new();
    for root in roots {
        queue.push_back((root.clone(), 0usize));
    }
    let mut visited = 0usize;
    let mut out = Vec::new();
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in read_dir.flatten() {
            visited += 1;
            if visited > SPOTLIGHT_FILE_SCAN_MAX_VISITED || out.len() >= max_results {
                return out;
            }
            let path = item.path();
            let name = item.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = item.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            if name.to_lowercase().contains(&needle) {
                let parent_hint = path
                    .parent()
                    .and_then(Path::file_name)
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let kind_tag = match (is_dir, is_zh) {
                    (true, true) => "文件夹",
                    (true, false) => "Folder",
                    (false, true) => "文件",
                    (false, false) => "File",
                };
                let subtitle = if parent_hint.is_empty() {
                    kind_tag.to_owned()
                } else {
                    format!("{kind_tag} · {parent_hint}")
                };
                out.push(SpotlightEntry {
                    id: format!("nf-file:{}", path.display()),
                    title: name,
                    subtitle,
                    kind: if is_dir {
                        SpotlightItemKind::Folder
                    } else {
                        SpotlightItemKind::File
                    },
                    category: AppCategory::Utilities,
                    launch_path: Some(path.clone()),
                    hwnd: None,
                    command_id: None,
                    icon_path: Some(path.clone()),
                    aumid: None,
                });
            }
            if is_dir && depth + 1 < SPOTLIGHT_FILE_SCAN_MAX_DEPTH {
                queue.push_back((path, depth + 1));
            }
        }
    }
    out
}

/// Supplements Spotlight results off the UI thread with bounded matches from Desktop/Downloads/Documents.
pub(super) fn spawn_spotlight_file_search_async(
    spotlight: &Arc<Mutex<SpotlightController>>,
    expected_gen: u64,
    query: String,
    base_entries: Vec<SpotlightEntry>,
    calc: Option<String>,
    runtime: &Arc<ShellRuntime>,
) {
    let search_prefs = runtime.search_preferences();
    if search_prefs.enabled && search_prefs.integrate_spotlight && runtime.search_engine().is_some()
    {
        return;
    }
    if runtime.is_headless
        || query.trim().chars().count() < 2
        || base_entries.len() >= SPOTLIGHT_MAX_VISIBLE_RESULTS
        || !runtime.should_route_spotlight_to_files()
    {
        return;
    }
    let (gen_ref, open_ref) = {
        let Ok(ctrl) = spotlight.lock() else {
            return;
        };
        (Arc::clone(&ctrl.query_gen), Arc::clone(&ctrl.is_open_flag))
    };
    let sp_arc = Arc::clone(spotlight);
    let rt = Arc::clone(runtime);
    let is_zh = runtime.is_zh();
    let slots_left = SPOTLIGHT_MAX_VISIBLE_RESULTS
        .saturating_sub(base_entries.len())
        .min(SPOTLIGHT_MAX_FILE_RESULTS);
    crate::os_services::thread_pool::submit_mta(move || {
        if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire) {
            return;
        }
        let roots = user_common_search_roots();
        let file_hits = search_user_common_dirs_in(&roots, &query, slots_left, is_zh);
        if file_hits.is_empty()
            || gen_ref.load(Ordering::Acquire) != expected_gen
            || !open_ref.load(Ordering::Acquire)
        {
            return;
        }
        let mut merged = base_entries;
        for hit in file_hits {
            if merged.len() >= SPOTLIGHT_MAX_VISIBLE_RESULTS {
                break;
            }
            if !merged.iter().any(|e| e.launch_path == hit.launch_path) {
                merged.push(hit);
            }
        }
        let (ui_items, _) = rt.icon_store.build_spotlight_items_cached_only(&merged);
        if let Ok(mut ctrl) = sp_arc.lock() {
            if ctrl.query_gen.load(Ordering::Acquire) != expected_gen || !ctrl.is_open {
                return;
            }
            ctrl.current_entries = merged;
        }
        rt.windows.spotlight_handle.update(move |state, _| {
            if gen_ref.load(Ordering::Acquire) == expected_gen && open_ref.load(Ordering::Acquire) {
                state.set_results(ui_items, calc);
            }
        });
    });
}

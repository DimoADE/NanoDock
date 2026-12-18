// Real OS actions for Launchpad right-click icon menu & search-bar `⋮` toolbar menu.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use shell_ui::LauncherToolbarAction;
use shell_win32::dock_store::launchpad_layout::LauncherSortMode as StoreSortMode;
use shell_win32::{
    AppCategory, SpotlightEntry, SpotlightItemKind, find_win32_uninstall_command, log_warn,
    open_path_safely, resolve_shortcut_target_path, reveal_in_explorer, run_uninstall_command,
    show_file_properties,
};

use super::controller::AppsLauncherController;
use crate::state::{AppMgrFocusTarget, ShellRuntime, resolve_uwp_aumid};

pub(super) fn resolve_entry_by_id_impl(
    last_ranked_entries: &[SpotlightEntry],
    catalog: &[SpotlightEntry],
    app_id: &str,
    runtime: &ShellRuntime,
) -> Option<SpotlightEntry> {
    let needle = app_id.trim();
    if needle.is_empty() {
        return None;
    }
    let matches_entry = |e: &SpotlightEntry| {
        e.id == needle
            || e.id.eq_ignore_ascii_case(needle)
            || e.aumid
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(needle))
    };
    if let Some(found) = last_ranked_entries.iter().find(|e| matches_entry(e)).cloned() {
        return Some(found);
    }
    if let Some(found) = catalog.iter().find(|e| matches_entry(e)).cloned() {
        return Some(found);
    }
    let merged_live = runtime.merged_launcher_catalog(
        runtime
            .spotlight_indexer
            .as_ref()
            .map(|idx| idx.list_launcher_apps_snapshot())
            .unwrap_or_default(),
    );
    if let Some(found) = merged_live.into_iter().find(|e| matches_entry(e)) {
        return Some(found);
    }
    if let Some(rec) = runtime
        .apps_recent_records()
        .into_iter()
        .find(|r| r.id == needle || r.id.eq_ignore_ascii_case(needle))
    {
        return Some(SpotlightEntry {
            id: rec.id,
            title: rec.title,
            subtitle: String::new(),
            kind: SpotlightItemKind::Application,
            category: AppCategory::All,
            launch_path: rec.launch_path,
            hwnd: None,
            command_id: None,
            icon_path: rec.icon_path,
            aumid: rec.aumid,
        });
    }
    let stripped_uwp = needle
        .strip_prefix("uwp:")
        .or_else(|| needle.strip_prefix("UWP:"))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(uwp) = runtime.discovered_uwp_apps_snapshot().into_iter().find(|u| {
        let target = stripped_uwp.unwrap_or(needle);
        u.aumid.eq_ignore_ascii_case(target)
    }) {
        return Some(SpotlightEntry {
            id: format!("uwp:{}", uwp.aumid),
            title: uwp.display_name,
            subtitle: uwp.description,
            kind: SpotlightItemKind::Application,
            category: AppCategory::Utilities,
            launch_path: Some(uwp.shell_launch_path),
            hwnd: None,
            command_id: None,
            icon_path: None,
            aumid: Some(uwp.aumid),
        });
    }
    if let Some(aumid) = stripped_uwp {
        return Some(SpotlightEntry {
            id: needle.to_string(),
            title: aumid.to_string(),
            subtitle: String::new(),
            kind: SpotlightItemKind::Application,
            category: AppCategory::Utilities,
            launch_path: Some(PathBuf::from(format!(r"shell:AppsFolder\{aumid}"))),
            hwnd: None,
            command_id: None,
            icon_path: None,
            aumid: Some(aumid.to_string()),
        });
    }
    let direct_path = PathBuf::from(needle);
    if direct_path.is_file() {
        let title = direct_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(needle)
            .to_string();
        return Some(SpotlightEntry {
            id: needle.to_string(),
            title,
            subtitle: String::new(),
            kind: SpotlightItemKind::Application,
            category: AppCategory::Utilities,
            launch_path: Some(direct_path.clone()),
            hwnd: None,
            command_id: None,
            icon_path: Some(direct_path),
            aumid: None,
        });
    }
    None
}

fn resolve_filesystem_target(
    entry: &shell_win32::SpotlightEntry,
    prefer_target_exe: bool,
) -> Option<PathBuf> {
    if let Some(lp) = entry.launch_path.as_ref() {
        let lp_str = lp.to_string_lossy();
        if !lp_str.to_ascii_lowercase().starts_with("shell:") {
            if prefer_target_exe
                && let Some(target) = resolve_shortcut_target_path(lp)
            {
                return Some(target);
            }
            if lp.exists() {
                return Some(lp.clone());
            }
        }
    }
    if let Some(icon_p) = entry.icon_path.as_ref()
        && icon_p.exists()
    {
        return Some(icon_p.clone());
    }
    None
}

fn find_uwp_install_dir(runtime: &ShellRuntime, aumid: &str) -> Option<PathBuf> {
    runtime
        .discovered_uwp_apps_snapshot()
        .into_iter()
        .find(|u| u.aumid.eq_ignore_ascii_case(aumid))
        .and_then(|u| u.install_dir)
        .filter(|p| p.exists())
}

impl AppsLauncherController {
    /// Reveals the application's target executable/shortcut or UWP install folder in File Explorer.
    pub fn open_app_in_folder(&mut self, app_id: &str, runtime: &Arc<ShellRuntime>) {
        let Some(entry) = self.resolve_entry_by_id(app_id, runtime) else {
            return;
        };
        let target = resolve_filesystem_target(&entry, true);
        let uwp_dir = if target.is_none() {
            resolve_uwp_aumid(entry.aumid.as_deref(), entry.launch_path.as_deref())
                .and_then(|aumid| find_uwp_install_dir(runtime, &aumid))
        } else {
            None
        };
        self.close(runtime);
        if runtime.files_preferences().enabled {
            if let Some(path) = target.or(uwp_dir) {
                runtime.open_files(Some(path));
            }
            return;
        }
        let _ = thread::Builder::new()
            .name("shell-apps-open-folder".into())
            .spawn(move || {
                if let Some(path) = target {
                    if let Err(err) = reveal_in_explorer(&path) {
                        log_warn(format!("Launchpad reveal_in_explorer failed: {err}"));
                    }
                } else if let Some(dir) = uwp_dir
                    && let Err(err) = open_path_safely(&dir)
                {
                    log_warn(format!("Launchpad open UWP install_dir failed: {err}"));
                }
            });
    }

    /// Persists a user-defined display title for `app_id` in `launchpad_layout.json`.
    pub fn rename_app(&mut self, app_id: &str, new_name: &str, runtime: &Arc<ShellRuntime>) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let (path, _, _, per_page) = super::classic::layout_path_and_per_page(runtime);
        let mut layout = super::classic::load_cached_layout(&path);
        if layout.rename_app(app_id, trimmed) {
            super::classic::save_layout_async(path, per_page, layout);
        }
        for entry in &mut self.catalog {
            if entry.id == app_id {
                entry.title = trimmed.to_owned();
            }
        }
        for entry in &mut self.last_ranked_entries {
            if entry.id == app_id {
                entry.title = trimmed.to_owned();
            }
        }
    }

    /// Removes `app_id` from in-memory catalog and ensures `launchpad_layout.json` hides/removes it.
    pub fn remove_app_from_launcher(&mut self, app_id: &str, runtime: &Arc<ShellRuntime>) {
        let (path, _, _, per_page) = super::classic::layout_path_and_per_page(runtime);
        let mut layout = super::classic::load_cached_layout(&path);
        if layout.remove_app(app_id) {
            super::classic::save_layout_async(path, per_page, layout);
        }
        self.catalog.retain(|e| e.id != app_id);
        self.last_ranked_entries.retain(|e| e.id != app_id);
    }

    /// Opens the native Windows File Properties dialog for `app_id`.
    pub fn show_app_properties(&mut self, app_id: &str, runtime: &Arc<ShellRuntime>) {
        let Some(entry) = self.resolve_entry_by_id(app_id, runtime) else {
            return;
        };
        let target = resolve_filesystem_target(&entry, false).or_else(|| {
            resolve_uwp_aumid(entry.aumid.as_deref(), entry.launch_path.as_deref())
                .and_then(|aumid| find_uwp_install_dir(runtime, &aumid))
        });
        let Some(path) = target else {
            return;
        };
        self.close(runtime);
        let _ = thread::Builder::new()
            .name("shell-apps-properties".into())
            .spawn(move || {
                if let Err(err) = show_file_properties(0, &path) {
                    log_warn(format!("Launchpad show_file_properties failed: {err}"));
                }
            });
    }

    /// Routes Launchpad right-click uninstallation directly into the built-in NanoAppManager
    /// Uninstall Wizard with full identity hints (`title`, `app_id`, resolved `exe_path`, `aumid`),
    /// never jumping to Windows System Settings (`ms-settings:appsfeatures`).
    pub fn uninstall_app(&mut self, app_id: &str, runtime: &Arc<ShellRuntime>) {
        let Some(entry) = self.resolve_entry_by_id(app_id, runtime) else {
            return;
        };
        let title = entry.title.clone();
        let target_exe = resolve_filesystem_target(&entry, true);
        let aumid = resolve_uwp_aumid(entry.aumid.as_deref(), entry.launch_path.as_deref());
        self.close(runtime);

        let focus_target = AppMgrFocusTarget {
            title: title.clone(),
            app_id: Some(entry.id.clone()),
            exe_path: target_exe.clone(),
            aumid: aumid.clone(),
        };
        if runtime.open_app_manager_for_uninstall(focus_target) {
            return;
        }

        // Fallback only when NanoAppManager window is not mounted (e.g. isolated tests): run
        // registered Win32 uninstaller directly without ever opening Windows Settings.
        let is_uwp = aumid.is_some();
        let _ = thread::Builder::new()
            .name("shell-apps-uninstall".into())
            .spawn(move || {
                if !is_uwp
                    && let Some(cmd) = find_win32_uninstall_command(&title, target_exe.as_deref())
                    && let Err(err) = run_uninstall_command(&cmd)
                {
                    log_warn(format!("Launchpad run_uninstall_command failed: {err}"));
                }
            });
    }

    /// Executes an action from the search-bar rightmost `⋮` menu.
    pub fn handle_toolbar_action(
        &mut self,
        action: LauncherToolbarAction,
        runtime: &Arc<ShellRuntime>,
    ) {
        if action == LauncherToolbarAction::OpenSettings {
            self.close(runtime);
            runtime.open_settings_page(3);
            return;
        }
        let (path, _, _, per_page) = super::classic::layout_path_and_per_page(runtime);
        let mut layout = super::classic::load_cached_layout(&path);
        let titles = super::classic::catalog_titles_map(&self.catalog);
        let locale = runtime.locale();

        match action {
            LauncherToolbarAction::AutoOrganize => {
                let util_ids = super::classic::collect_utilities_and_tools_ids(&self.catalog);
                layout.auto_organize(
                    &titles,
                    &util_ids,
                    super::classic::utilities_folder_name(locale),
                );
            }
            LauncherToolbarAction::SortByName => {
                layout.sort_items(StoreSortMode::Name, &titles);
            }
            LauncherToolbarAction::SortByDateAdded => {
                layout.sort_items(StoreSortMode::DateAdded, &titles);
            }
            LauncherToolbarAction::SortByRecentlyUsed => {
                layout.sort_items(StoreSortMode::RecentlyUsed, &titles);
            }
            LauncherToolbarAction::ToggleScrollMode => {
                let next = !layout.scroll_mode();
                layout.set_scroll_mode(next);
                super::classic::save_layout_async(path, per_page, layout);
                return;
            }
            LauncherToolbarAction::OpenSettings => unreachable!(),
        }

        super::classic::save_layout_async(path.clone(), per_page, layout.clone());
        let next_tiles = super::classic::tiles(&layout);
        let next_sort = super::classic::map_store_sort(layout.sort_mode());
        let next_edit = super::classic::edit_handler(layout, path, per_page);
        runtime.update_apps_launcher(move |state| {
            state.sort_mode = next_sort;
            if let Some(c) = &mut state.classic {
                c.set_tiles(next_tiles);
            } else {
                state.set_floating_layout(next_tiles, Some(next_edit));
            }
        });
    }
}

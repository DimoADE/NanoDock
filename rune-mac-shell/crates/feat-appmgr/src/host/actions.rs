//! Action router connecting `feat_appmgr::ui::AppMgrAction` and window controls to
//! `shell_appmgr` workers and the NanoDock ecosystem via [`AppMgrHostBridge`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

use shell_appmgr::{AppDataPathKind, MigrationPlan, UninstallMode as EngineUninstallMode};

use crate::ui::{
    AppMgrAction, AppMgrSheet, AppMgrWindowControl, NanoAppManagerState, UninstallMode,
};

use super::controller::AppMgrWindowController;
use super::enricher;
use super::operations;
use super::projection::{ui_permission_to_engine, ui_uninstall_mode_to_engine};

/// Dispatches a semantic [`AppMgrAction`] emitted by `NanoAppManagerState`.
pub(super) fn handle_appmgr_action(
    ctrl: &mut AppMgrWindowController,
    action: AppMgrAction,
    state: Option<&mut NanoAppManagerState>,
    self_weak: &Weak<Mutex<AppMgrWindowController>>,
) {
    let bridge = ctrl.bridge.clone();
    match action {
        AppMgrAction::SelectApp(app_id) => {
            if !ctrl.headless
                && !ctrl.cache.storage_analyzed.contains(&app_id)
                && let Some(app) = ctrl.find_app_record(&app_id)
            {
                enricher::spawn_priority_storage_for_app(
                    Weak::clone(self_weak),
                    app,
                    ctrl.cache.enrich_gen,
                );
            }
        }
        AppMgrAction::SelectNav(_)
        | AppMgrAction::SelectDetailTab(_)
        | AppMgrAction::SetSearchQuery(_)
        | AppMgrAction::SetAppFilter(_)
        | AppMgrAction::SetSortMode(_)
        | AppMgrAction::ToggleBatchMode(_)
        | AppMgrAction::OpenMigrateSheet(_)
        | AppMgrAction::DismissSheet => {}

        AppMgrAction::RefreshInventory => ctrl.trigger_async_refresh(self_weak),
        AppMgrAction::CleanAllCaches => {
            let paths = ctrl
                .cache
                .apps
                .iter()
                .flat_map(|a| a.data_paths.iter().cloned())
                .collect();
            operations::spawn_clean_caches(Weak::clone(self_weak), bridge, paths, ctrl.locale);
        }
        AppMgrAction::CleanAppCache(app_id) => {
            if let Some(app) = ctrl.find_app_record(&app_id) {
                operations::spawn_clean_caches(
                    Weak::clone(self_weak),
                    bridge,
                    app.data_paths,
                    ctrl.locale,
                );
            }
        }
        AppMgrAction::BatchCleanCaches(ids) => {
            let paths = ids
                .iter()
                .filter_map(|id| ctrl.find_app_record(id))
                .flat_map(|a| a.data_paths)
                .collect();
            operations::spawn_clean_caches(Weak::clone(self_weak), bridge, paths, ctrl.locale);
        }
        AppMgrAction::BatchUninstall(ids) => {
            if let Some(first_id) = ids.first()
                && let Some(st) = state
            {
                st.open_uninstall_wizard(first_id, UninstallMode::Standard);
            }
        }
        AppMgrAction::OpenDirectory(path) => handle_open_directory(ctrl, path),
        AppMgrAction::BackupAppConfig(app_id) => handle_backup_app_config(ctrl, &app_id),
        AppMgrAction::CleanBrokenEntry(app_id) => {
            if let Some(app) = ctrl.find_app_record(&app_id)
                && let Some(reg_path) = app.registry_key_path
            {
                operations::spawn_clean_broken_entry(Weak::clone(self_weak), bridge, reg_path);
            }
        }
        other => handle_lifecycle_and_system_action(ctrl, other, state, self_weak),
    }
}

fn handle_lifecycle_and_system_action(
    ctrl: &mut AppMgrWindowController,
    action: AppMgrAction,
    state: Option<&mut NanoAppManagerState>,
    self_weak: &Weak<Mutex<AppMgrWindowController>>,
) {
    let bridge = ctrl.bridge.clone();
    match action {
        AppMgrAction::ToggleAllAppStartup { app_id, enabled } => {
            let entries = ctrl.startup_entries_for_app(&app_id);
            if !entries.is_empty() {
                operations::spawn_toggle_startup(Weak::clone(self_weak), bridge, entries, enabled);
            }
        }
        AppMgrAction::ToggleStartupItem { item_id, enabled } => {
            if let Some(entry) = ctrl.find_startup_entry(&item_id) {
                operations::spawn_toggle_startup(
                    Weak::clone(self_weak),
                    bridge,
                    vec![entry],
                    enabled,
                );
            }
        }
        AppMgrAction::ToggleRunAsAdmin { app_id, enabled } => {
            if let Some(app) = ctrl.find_app_record(&app_id)
                && let Some(exe) = app.executable_path
            {
                operations::spawn_toggle_run_as_admin(
                    Weak::clone(self_weak),
                    bridge,
                    app_id,
                    exe,
                    enabled,
                );
            }
        }
        AppMgrAction::ToggleFirewallBlock { app_id, blocked } => {
            if let Some(app) = ctrl.find_app_record(&app_id)
                && let Some(exe) = app.executable_path
            {
                operations::spawn_toggle_firewall(
                    Weak::clone(self_weak),
                    bridge,
                    app_id,
                    exe,
                    blocked,
                );
            }
        }
        AppMgrAction::TogglePermission { app_id, kind, allowed } => {
            let app_rec = ctrl.find_app_record(&app_id);
            operations::spawn_toggle_permission(
                Weak::clone(self_weak),
                bridge,
                app_rec,
                ui_permission_to_engine(kind),
                allowed,
            );
        }
        AppMgrAction::OpenSystemPrivacySettings(kind) => {
            let uri = shell_appmgr::permissions::privacy_settings_uri(ui_permission_to_engine(kind));
            let _ = std::thread::Builder::new()
                .name("nanoappmgr-privacy-uri".into())
                .spawn(move || {
                    let _ = shell_win32::open_settings_uri(uri);
                });
        }
        AppMgrAction::KillAllAppProcesses(app_id) => {
            if let Some(procs) = ctrl.cache.processes.get(&app_id) {
                let pids: Vec<u32> = procs.iter().map(|p| p.pid).collect();
                operations::spawn_kill_processes(Weak::clone(self_weak), bridge, pids);
            }
        }
        AppMgrAction::KillProcess { pid, .. } => {
            operations::spawn_kill_processes(Weak::clone(self_weak), bridge, vec![pid]);
        }
        AppMgrAction::ToggleProcessEcoMode { pid, eco, .. } => {
            operations::spawn_set_process_eco(Weak::clone(self_weak), bridge, pid, eco);
        }
        AppMgrAction::ToggleProcessFrozen { pid, frozen, .. } => {
            operations::spawn_set_process_frozen(Weak::clone(self_weak), bridge, pid, frozen);
        }
        AppMgrAction::OpenInNanoMonitor(_) => {
            if let Some(host) = &ctrl.bridge {
                host.open_monitor_processes();
            }
        }
        other => handle_wizard_migration_and_quarantine_action(ctrl, other, state, self_weak),
    }
}

fn handle_wizard_migration_and_quarantine_action(
    ctrl: &mut AppMgrWindowController,
    action: AppMgrAction,
    state: Option<&mut NanoAppManagerState>,
    self_weak: &Weak<Mutex<AppMgrWindowController>>,
) {
    let bridge = ctrl.bridge.clone();
    match action {
        AppMgrAction::OpenUninstallWizard { app_id, mode } => {
            if let Some(app) = ctrl.find_app_record(&app_id) {
                operations::spawn_uninstall_stage(
                    Weak::clone(self_weak),
                    bridge,
                    app,
                    ui_uninstall_mode_to_engine(mode),
                    false,
                    false,
                );
            }
        }
        AppMgrAction::WizardCloseLocksAndContinue(app_id) => {
            if let Some(app) = ctrl.find_app_record(&app_id) {
                let mode = active_wizard_mode(state);
                operations::spawn_uninstall_stage(
                    Weak::clone(self_weak),
                    bridge,
                    app,
                    mode,
                    true,
                    false,
                );
            }
        }
        AppMgrAction::WizardSkipWait(app_id) => {
            if let Some(app) = ctrl.find_app_record(&app_id) {
                let mode = active_wizard_mode(state);
                operations::spawn_uninstall_stage(
                    Weak::clone(self_weak),
                    bridge,
                    app,
                    mode,
                    true,
                    true,
                );
            }
        }
        AppMgrAction::WizardCommitQuarantine { app_id, leftover_ids } => {
            let app_name = ctrl
                .find_app_record(&app_id)
                .map(|a| a.name)
                .unwrap_or_else(|| app_id.clone());
            let selected = ctrl
                .cache
                .wizard_leftovers
                .get(&app_id)
                .map(|items| {
                    items
                        .iter()
                        .filter(|it| leftover_ids.iter().any(|id| id == &it.id))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            operations::spawn_commit_quarantine(
                Weak::clone(self_weak),
                bridge,
                app_id,
                app_name,
                selected,
                ctrl.prefs.quarantine_retention_days,
            );
        }
        AppMgrAction::StartMigration { app_id, target_path } => {
            handle_start_migration(ctrl, &app_id, target_path, self_weak);
        }
        AppMgrAction::RevertMigration(app_id) => {
            if let Some(app) = ctrl.find_app_record(&app_id)
                && let Some(junction) = find_migrated_junction_dir(&app)
            {
                operations::spawn_revert_migration(
                    Weak::clone(self_weak),
                    bridge,
                    junction,
                    ctrl.locale,
                );
            }
        }
        AppMgrAction::RestoreQuarantineBatch(batch_id) => {
            operations::spawn_restore_quarantine(
                Weak::clone(self_weak),
                bridge,
                batch_id,
                ctrl.locale,
            );
        }
        AppMgrAction::EmptyQuarantine => {
            operations::spawn_empty_quarantine(Weak::clone(self_weak), bridge, ctrl.locale);
        }
        AppMgrAction::UpdatePreference { key, value } => {
            handle_update_preference(ctrl, &key, value);
        }
        AppMgrAction::OpenSettings => {
            if let Some(host) = &ctrl.bridge {
                host.open_appmgr_settings_page();
            }
        }
        _ => {}
    }
}

/// Handles caption window controls (`Minimize`, `ToggleMaximize`, `Close`).
pub(super) fn handle_window_control(
    ctrl: &mut AppMgrWindowController,
    control: AppMgrWindowControl,
) {
    let hwnd = ctrl.hwnd;
    match control {
        AppMgrWindowControl::Minimize if hwnd != 0 => {
            let _ = shell_win32::minimize_window(hwnd);
        }
        AppMgrWindowControl::ToggleMaximize if hwnd != 0 => {
            let _ = shell_win32::maximize_window(hwnd);
        }
        AppMgrWindowControl::Close => ctrl.hide_window(),
        _ => {}
    }
}

fn handle_open_directory(ctrl: &AppMgrWindowController, raw_path: String) {
    let path = PathBuf::from(raw_path.trim());
    if path.as_os_str().is_empty() {
        return;
    }
    if let Some(host) = &ctrl.bridge {
        let dir = if path.is_file() {
            path.parent().map(PathBuf::from).unwrap_or_else(|| path.clone())
        } else {
            path.clone()
        };
        if host.open_in_files(dir) {
            return;
        }
    }
    let _ = std::thread::Builder::new()
        .name("nanoappmgr-open-dir".into())
        .spawn(move || {
            if path.is_dir() || shell_win32::reveal_in_explorer(&path).is_err() {
                let _ = shell_win32::open_path_safely(&path);
            }
        });
}

fn handle_backup_app_config(ctrl: &AppMgrWindowController, app_id: &str) {
    let Some(host) = &ctrl.bridge else {
        return;
    };
    if !host.is_archive_enabled() {
        let msg = if ctrl.locale.is_chinese() {
            "请先在设置中启用 NanoArchive 以使用配置备份压缩向导"
        } else {
            "Enable NanoArchive in Settings to back up app configuration"
        };
        ctrl.set_toast(msg.to_owned());
        return;
    }
    let mut sources: Vec<PathBuf> = ctrl
        .find_app_record(app_id)
        .map(|app| {
            let mut dirs: Vec<PathBuf> = app
                .data_paths
                .iter()
                .filter(|d| matches!(d.kind, AppDataPathKind::UserData) && d.path.exists())
                .map(|d| d.path.clone())
                .collect();
            if dirs.is_empty()
                && let Some(install_dir) = app.install_dir
                && install_dir.exists()
            {
                dirs.push(install_dir);
            }
            dirs
        })
        .unwrap_or_default();
    sources.dedup();
    if sources.is_empty() {
        let msg = if ctrl.locale.is_chinese() {
            "未发现可备份的应用数据目录"
        } else {
            "No app configuration folders found to back up"
        };
        ctrl.set_toast(msg.to_owned());
        return;
    }
    host.open_archive_compress_wizard(sources);
}

fn handle_start_migration(
    ctrl: &AppMgrWindowController,
    app_id: &str,
    target_path: String,
    self_weak: &Weak<Mutex<AppMgrWindowController>>,
) {
    let Some(app) = ctrl.find_app_record(app_id) else {
        operations::reset_migrate_sheet_idle(self_weak, app_id);
        return;
    };
    if target_path.trim().is_empty() {
        operations::reset_migrate_sheet_idle(self_weak, app_id);
        let msg = if ctrl.locale.is_chinese() {
            "未选择有效的目标磁盘路径"
        } else {
            "No valid target drive path selected"
        };
        ctrl.set_toast(msg.to_owned());
        return;
    }
    let source = app
        .data_paths
        .iter()
        .find(|d| d.kind == AppDataPathKind::UserData && !d.is_junction && d.path.exists())
        .map(|d| d.path.clone())
        .or_else(|| app.install_dir.clone().filter(|p| p.exists()));
    let Some(source_dir) = source else {
        operations::reset_migrate_sheet_idle(self_weak, app_id);
        let msg = if ctrl.locale.is_chinese() {
            "未找到可迁移的数据目录"
        } else {
            "No migratable data directory found"
        };
        ctrl.set_toast(msg.to_owned());
        return;
    };
    let plan = MigrationPlan {
        app_id: app.id,
        app_name: app.name,
        source_dir,
        target_dir: PathBuf::from(target_path),
        estimated_bytes: app.storage.user_data_bytes,
    };
    operations::spawn_migration(Weak::clone(self_weak), ctrl.bridge.clone(), plan);
}

fn find_migrated_junction_dir(app: &shell_appmgr::AppRecord) -> Option<PathBuf> {
    app.data_paths
        .iter()
        .find(|d| d.is_junction)
        .map(|d| d.path.clone())
}

fn active_wizard_mode(state: Option<&mut NanoAppManagerState>) -> EngineUninstallMode {
    if let Some(st) = state
        && let AppMgrSheet::Uninstall(ref wiz) = st.sheet
    {
        return ui_uninstall_mode_to_engine(wiz.mode);
    }
    EngineUninstallMode::Standard
}

fn handle_update_preference(ctrl: &mut AppMgrWindowController, key: &str, value: bool) {
    match key {
        "auto_scan_leftovers" => ctrl.prefs.scan_leftovers_after_uninstall = value,
        "use_quarantine" => ctrl.prefs.auto_quarantine_before_delete = value,
        _ => return,
    }
    if let Some(host) = &ctrl.bridge {
        let host = Arc::clone(host);
        let key_owned = key.to_owned();
        let _ = std::thread::Builder::new()
            .name("nanoappmgr-save-pref".into())
            .spawn(move || {
                host.persist_bool_preference(&key_owned, value);
            });
    }
}

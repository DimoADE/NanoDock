//! Background OS worker tasks for NanoAppManager actions (cache cleanup, startup & firewall
//! toggling with on-demand UAC elevation, process control, uninstall wizard, migration, and
//! quarantine recovery).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use nano_i18n::UiLocale;
use shell_appmgr::{
    AppDataPath, AppMgrError, AppRecord, ElevatedOpRequest, LeftoverItem, MigrationPlan,
    MigrationStage, PrivacyCapability, StartupEntry, UninstallMode as EngineUninstallMode,
};

use crate::ui::{AppMgrSheet, LeftoverItem as UiLeftoverItem, UninstallStep, format_mb};

use super::bridge::{AppMgrHostBridge, submit_mta};
use super::controller::AppMgrWindowController;
use super::projection::{bytes_to_mb, project_leftover_items};

fn finish_with_toast_and_refresh(weak: &Weak<Mutex<AppMgrWindowController>>, msg: Option<String>) {
    if let Some(arc) = weak.upgrade()
        && let Ok(mut ctrl) = arc.lock()
    {
        if let Some(m) = msg {
            ctrl.set_toast(m);
        }
        ctrl.trigger_async_refresh(weak);
    }
}

fn current_helper_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

fn dispatch_uac(req: &ElevatedOpRequest) -> Result<String, String> {
    let exe = current_helper_exe().ok_or_else(|| "cannot resolve executable path".to_owned())?;
    let res = shell_appmgr::elevated::dispatch_elevated_op(&exe, req).map_err(|e| e.to_string())?;
    if res.ok {
        Ok(res.message)
    } else {
        Err(res.message)
    }
}

pub(super) fn spawn_clean_caches(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    paths: Vec<AppDataPath>,
    locale: UiLocale,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = match shell_appmgr::data_mgr::clean_app_cache(&paths) {
            Ok(bytes) => {
                let mb = bytes_to_mb(bytes);
                let label = format_mb(mb);
                Some(if locale.is_chinese() {
                    format!("已清理缓存 {label}")
                } else {
                    format!("Cleaned cache {label}")
                })
            }
            Err(err) => Some(err.to_string()),
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_toggle_startup(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    entries: Vec<StartupEntry>,
    enabled: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        let mut last_err: Option<String> = None;
        for entry in entries {
            match shell_appmgr::startup::set_startup_entry_enabled(&entry, enabled) {
                Ok(()) => {}
                Err(AppMgrError::ElevationRequired(_)) => {
                    let req = ElevatedOpRequest::ToggleMachineStartup {
                        entry_id: entry.id.clone(),
                        backing_location: entry.backing_location.clone(),
                        enabled,
                    };
                    if let Err(err) = dispatch_uac(&req) {
                        last_err = Some(err);
                    }
                }
                Err(err) => last_err = Some(err.to_string()),
            }
        }
        finish_with_toast_and_refresh(&weak, last_err);
    });
}

pub(super) fn spawn_toggle_run_as_admin(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    app_id: String,
    exe_path: PathBuf,
    enabled: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        let res = shell_appmgr::permissions::set_run_as_admin(&exe_path, enabled);
        if res.is_ok()
            && let Some(arc) = weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            if enabled {
                ctrl.cache.run_as_admin.insert(app_id, true);
            } else {
                ctrl.cache.run_as_admin.remove(&app_id);
            }
            return;
        }
        finish_with_toast_and_refresh(&weak, res.err().map(|e| e.to_string()));
    });
}

pub(super) fn spawn_toggle_firewall(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    app_id: String,
    exe_path: PathBuf,
    blocked: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = match shell_appmgr::permissions::set_app_firewall_block(&app_id, &exe_path, blocked) {
            Ok(_) => None,
            Err(AppMgrError::ElevationRequired(_)) => {
                let rule_name =
                    shell_appmgr::permissions::build_firewall_rule_name(&app_id, &exe_path);
                let req = ElevatedOpRequest::SetFirewallBlock {
                    rule_name,
                    executable_path: exe_path,
                    blocked,
                };
                dispatch_uac(&req).err()
            }
            Err(err) => Some(err.to_string()),
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_toggle_permission(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    app: Option<AppRecord>,
    cap: PrivacyCapability,
    allowed: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        if let Some(pfn) = app.as_ref().and_then(|a| a.package_family_name.as_deref())
            && !pfn.trim().is_empty()
        {
            let res = shell_appmgr::permissions::set_uwp_privacy_consent(pfn, cap, allowed);
            finish_with_toast_and_refresh(&weak, res.err().map(|e| e.to_string()));
            return;
        }
        let uri = shell_appmgr::permissions::privacy_settings_uri(cap);
        let _ = shell_win32::open_settings_uri(uri);
    });
}

pub(super) fn spawn_kill_processes(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    pids: Vec<u32>,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = shell_appmgr::process_bridge::terminate_app_processes_gracefully(&pids)
            .err()
            .map(|e| e.to_string());
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_set_process_eco(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    pid: u32,
    eco: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = shell_appmgr::process_bridge::set_process_eco_qos(pid, eco)
            .err()
            .map(|e| e.to_string());
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_set_process_frozen(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    pid: u32,
    frozen: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = shell_appmgr::process_bridge::suspend_or_resume_process(pid, frozen)
            .err()
            .map(|e| e.to_string());
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_uninstall_stage(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    app: AppRecord,
    mode: EngineUninstallMode,
    close_locks: bool,
    skip_uninstaller: bool,
) {
    submit_mta(bridge.as_ref(), move || {
        if !skip_uninstaller {
            let locks = app
                .install_dir
                .as_deref()
                .map(shell_appmgr::uninstall::detect_locking_processes_in_dir)
                .unwrap_or_default();
            if !locks.is_empty() && !close_locks {
                push_wizard_step(&weak, &app.id, UninstallStep::LockCheck, 0, None, None);
                return;
            }
            if !locks.is_empty() {
                let pids: Vec<u32> = locks.iter().map(|l| l.pid).collect();
                let _ = shell_appmgr::process_bridge::terminate_app_processes_gracefully(&pids);
            }
            push_wizard_step(&weak, &app.id, UninstallStep::Uninstalling, 35, None, None);
            if let Err(err) = shell_appmgr::uninstall::run_standard_uninstall(&app, mode)
                && !matches!(err, AppMgrError::InvalidInput(_))
            {
                if let Some(arc) = weak.upgrade()
                    && let Ok(ctrl) = arc.lock()
                {
                    ctrl.set_toast(err.to_string());
                }
                if matches!(err, AppMgrError::Cancelled) {
                    return;
                }
            }
        }

        let started = Instant::now();
        let leftovers = shell_appmgr::uninstall::scan_leftovers(&app);
        let elapsed_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
        let ui_items = project_leftover_items(&leftovers);

        if let Some(arc) = weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            ctrl.cache.wizard_leftovers.insert(app.id.clone(), leftovers);
        }
        push_wizard_step(
            &weak,
            &app.id,
            UninstallStep::LeftoverReview,
            100,
            Some(elapsed_ms),
            Some(ui_items),
        );
    });
}

fn push_wizard_step(
    weak: &Weak<Mutex<AppMgrWindowController>>,
    app_id: &str,
    step: UninstallStep,
    progress_pct: u8,
    scan_elapsed_ms: Option<u32>,
    items: Option<Vec<UiLeftoverItem>>,
) {
    let Some(arc) = weak.upgrade() else { return };
    let Ok(ctrl) = arc.lock() else { return };
    let target_id = app_id.to_owned();
    ctrl.handle.update(move |state, _| {
        if let AppMgrSheet::Uninstall(ref mut wiz) = state.sheet
            && wiz.app_id == target_id
        {
            wiz.step = step;
            wiz.progress_pct = progress_pct;
            if let Some(ms) = scan_elapsed_ms {
                wiz.scan_elapsed_ms = ms;
            }
            if let Some(list) = items {
                wiz.items = list;
            }
        }
    });
}

pub(super) fn spawn_commit_quarantine(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    app_id: String,
    app_name: String,
    selected_items: Vec<LeftoverItem>,
    retention_days: u32,
) {
    submit_mta(bridge.as_ref(), move || {
        let outcome: Result<u64, String> = if selected_items.is_empty() {
            Ok(0)
        } else {
            match shell_appmgr::uninstall::quarantine_items(
                &app_id,
                &app_name,
                &selected_items,
                retention_days,
            ) {
                Ok(batch) => Ok(batch.total_size_bytes / (1024 * 1024)),
                Err(AppMgrError::ElevationRequired(_)) => {
                    let est_mb = selected_items
                        .iter()
                        .map(|i| i.size_bytes)
                        .sum::<u64>()
                        / (1024 * 1024);
                    let req = ElevatedOpRequest::CleanLeftovers {
                        app_id: app_id.clone(),
                        app_name: app_name.clone(),
                        items: selected_items,
                        quarantine_dir: shell_appmgr::uninstall::default_quarantine_root(),
                    };
                    dispatch_uac(&req).map(|_| est_mb)
                }
                Err(err) => Err(err.to_string()),
            }
        };
        let msg = match outcome {
            Ok(freed_mb) => {
                finish_wizard_quarantine_ui(&weak, &app_id, Some(freed_mb));
                None
            }
            Err(err) => {
                finish_wizard_quarantine_ui(&weak, &app_id, None);
                Some(err)
            }
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

fn finish_wizard_quarantine_ui(
    weak: &Weak<Mutex<AppMgrWindowController>>,
    app_id: &str,
    completed_freed_mb: Option<u64>,
) {
    let Some(arc) = weak.upgrade() else { return };
    let Ok(ctrl) = arc.lock() else { return };
    let target_id = app_id.to_owned();
    ctrl.handle.update(move |state, _| {
        if let AppMgrSheet::Uninstall(ref mut wiz) = state.sheet
            && wiz.app_id == target_id
        {
            wiz.committing = false;
            if let Some(freed_mb) = completed_freed_mb {
                wiz.freed_mb = freed_mb;
                wiz.step = UninstallStep::Complete;
            }
        }
    });
}

pub(super) fn reset_migrate_sheet_idle(
    weak: &Weak<Mutex<AppMgrWindowController>>,
    app_id: &str,
) {
    update_migrate_sheet(weak, app_id, 0, false, false);
}

pub(super) fn spawn_migration(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    plan: MigrationPlan,
) {
    submit_mta(bridge.as_ref(), move || {
        let app_id = plan.app_id.clone();
        let weak_prog = Weak::clone(&weak);
        let result = shell_appmgr::data_mgr::migrate_directory_atomic(&plan, move |prog| {
            let stages = match prog.stage {
                MigrationStage::Validating => 1,
                MigrationStage::CopyingFiles => 2,
                MigrationStage::VerifyingIntegrity => 3,
                MigrationStage::SwitchingJunction | MigrationStage::Completed => 4,
                MigrationStage::RolledBack => 0,
            };
            let done = prog.stage == MigrationStage::Completed;
            update_migrate_sheet(&weak_prog, &app_id, stages, !done, done);
        });
        let msg = match result {
            Ok(_) => {
                update_migrate_sheet(&weak, &plan.app_id, 4, false, true);
                None
            }
            Err(err) => {
                update_migrate_sheet(&weak, &plan.app_id, 0, false, false);
                Some(err.to_string())
            }
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

fn update_migrate_sheet(
    weak: &Weak<Mutex<AppMgrWindowController>>,
    app_id: &str,
    completed_stages: u8,
    running: bool,
    done: bool,
) {
    let Some(arc) = weak.upgrade() else { return };
    let Ok(ctrl) = arc.lock() else { return };
    let id = app_id.to_owned();
    ctrl.handle.update(move |state, _| {
        if let AppMgrSheet::Migrate(ref mut sheet) = state.sheet
            && sheet.app_id == id
        {
            sheet.completed_stages = completed_stages;
            sheet.running = running;
            sheet.done = done;
        }
    });
}

pub(super) fn spawn_revert_migration(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    junction_dir: PathBuf,
    locale: UiLocale,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = match shell_appmgr::data_mgr::revert_migrated_directory(&junction_dir, |_| {}) {
            Ok(_) => Some(if locale.is_chinese() {
                "已还原数据目录到原路径".to_owned()
            } else {
                "Reverted data directory to original path".to_owned()
            }),
            Err(err) => Some(err.to_string()),
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_restore_quarantine(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    batch_id: String,
    locale: UiLocale,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = match shell_appmgr::uninstall::restore_quarantine_batch(&batch_id) {
            Ok(res) => Some(if locale.is_chinese() {
                format!("已还原 {} 个文件与 {} 项注册表", res.restored_files, res.restored_registry_keys)
            } else {
                format!("Restored {} files & {} registry keys", res.restored_files, res.restored_registry_keys)
            }),
            Err(AppMgrError::ElevationRequired(_)) => {
                let batch_dir = shell_appmgr::uninstall::default_quarantine_root().join(&batch_id);
                let req = ElevatedOpRequest::RestoreQuarantine { batch_dir };
                dispatch_uac(&req).err()
            }
            Err(err) => Some(err.to_string()),
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_empty_quarantine(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    locale: UiLocale,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = match shell_appmgr::uninstall::empty_quarantine() {
            Ok(n) => Some(if locale.is_chinese() {
                format!("已清空隔离区（共 {n} 个批次）")
            } else {
                format!("Emptied quarantine ({n} batches)")
            }),
            Err(err) => Some(err.to_string()),
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

pub(super) fn spawn_clean_broken_entry(
    weak: Weak<Mutex<AppMgrWindowController>>,
    bridge: Option<Arc<dyn AppMgrHostBridge>>,
    registry_key_path: String,
) {
    submit_mta(bridge.as_ref(), move || {
        let msg = match shell_appmgr::uninstall::delete_registry_key_safely(&registry_key_path) {
            Ok(()) => None,
            Err(AppMgrError::ElevationRequired(_)) => {
                let req = ElevatedOpRequest::ForceRemoveRegistryEntry { registry_key_path };
                dispatch_uac(&req).err()
            }
            Err(err) => Some(err.to_string()),
        };
        finish_with_toast_and_refresh(&weak, msg);
    });
}

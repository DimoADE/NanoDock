//! Action dispatcher handling all 24 `MonitorAction` events emitted by `shell_ui::monitor`.
//!
//! Process inspection, OS process control, Explorer reveal, and audit export run on dedicated
//! off-UI threads (never blocking Rune's UI loop and never submitting STA COM to the MTA pool).

use std::path::Path;
use std::sync::Arc;

use shell_sysmon::{
    ControlError, close_process_windows, empty_target_working_set,
    resume_process, set_process_affinity, set_process_eco_qos, set_process_priority,
    set_startup_app_enabled, start_windows_service, stop_windows_service, suspend_process,
    terminate_process_safe, terminate_tree_safe,
};
use shell_ui::UiLocale;
use shell_ui::monitor::{
    AffinityPreset, MonitorAction, MonitorGovernorRule, MonitorPriority, ProcessViewMode,
};
use shell_ui::settings_window::PAGE_MONITOR_GENERAL;
use shell_win32::{
    ProcessRuleEntry, install_taskmgr_ifeo_elevated, launch_native_taskmgr_bypass,
    reveal_in_explorer, uninstall_taskmgr_ifeo_elevated,
};

use crate::state::ShellRuntime;

use super::host::resolve_monitor_service;
use super::mapper::{monitor_priority_to_sysmon, slug_to_rule_action};
use super::takeover::query_live_takeover_state;

/// Dispatches a single [`MonitorAction`] from the NanoMonitor UI to the runtime and OS services.
pub(super) fn handle_monitor_action(action: MonitorAction, runtime: &Arc<ShellRuntime>, key: &str) {
    if runtime.is_headless {
        return;
    }
    match action {
        MonitorAction::SelectTab(tab) => {
            if let Some(svc) = resolve_monitor_service(runtime) {
                svc.set_active_tab(key, tab);
            }
        }
        MonitorAction::SetSampleIntervalMs(ms) => {
            if let Some(svc) = resolve_monitor_service(runtime) {
                svc.set_sample_interval_ms(ms);
                runtime.update_monitor_window(move |state| {
                    state.paused = ms == 0;
                    if ms != 0 {
                        state.sample_interval_ms = ms;
                    }
                });
            }
        }
        MonitorAction::SetTreeMode(_) | MonitorAction::CloseInspector => {}
        MonitorAction::SetProcessViewMode(mode) => {
            mutate_monitor_prefs(runtime, move |p| {
                p.default_tree_view = mode == ProcessViewMode::Tree;
                p.default_group_by_app = mode == ProcessViewMode::Grouped;
            });
        }
        MonitorAction::SetHeatShading(show) => {
            mutate_monitor_prefs(runtime, move |p| p.show_heat_shading = show);
        }
        MonitorAction::SetDeviceDrawerOpen(open) => {
            mutate_monitor_prefs(runtime, move |p| p.show_device_drawer = open);
        }
        MonitorAction::SetShowSystemProcesses(show) => {
            mutate_monitor_prefs(runtime, move |p| p.show_system_processes = show);
            request_refresh(runtime);
        }
        MonitorAction::SetShowBottomCharts(show) => {
            mutate_monitor_prefs(runtime, move |p| p.show_bottom_charts = show);
        }
        MonitorAction::InspectProcess(request) => super::inspection::spawn(runtime, request),
        MonitorAction::GracefulClose { pid } => spawn_graceful_close(runtime, pid),
        MonitorAction::ForceQuitProcess {
            pid,
            creation_time_100ns,
        } => spawn_force_quit(runtime, pid, creation_time_100ns),
        MonitorAction::ForceQuitProcessTree {
            root_pid,
            creation_time_100ns: _,
        } => spawn_force_quit_tree(runtime, root_pid),
        MonitorAction::ToggleEcoQos { pid, enabled } => spawn_eco_qos(runtime, pid, enabled),
        MonitorAction::SetPriority { pid, priority } => spawn_set_priority(runtime, pid, priority),
        MonitorAction::SetAffinityPreset { pid, preset } => {
            spawn_set_affinity_preset(runtime, pid, preset)
        }
        MonitorAction::ToggleSuspend { pid, suspend } => spawn_toggle_suspend(runtime, pid, suspend),
        MonitorAction::EmptyWorkingSet { pid } => spawn_empty_working_set(runtime, pid),
        MonitorAction::RevealExecutable { exe_path } => spawn_reveal_executable(runtime, exe_path),
        MonitorAction::ToggleStartupApp { id, enabled } => {
            spawn_toggle_startup_app(runtime, id, enabled)
        }
        MonitorAction::StartService { name } => spawn_control_service(runtime, name, true),
        MonitorAction::StopService { name } => spawn_control_service(runtime, name, false),
        MonitorAction::SetIfeoTakeover(enable) => spawn_set_ifeo_takeover(runtime, enable),
        MonitorAction::SetAdminAuthorization(enable) => super::authorization::change(runtime, enable),
        MonitorAction::SetCtrlShiftEscHook(enable) => {
            mutate_monitor_prefs(runtime, move |p| p.intercept_ctrl_shift_esc = enable);
            sync_takeover_ui_status(runtime);
        }
        MonitorAction::RestoreNativeTaskMgr => spawn_restore_native_taskmgr(runtime),
        MonitorAction::LaunchNativeTaskMgrBypass => spawn_launch_native_taskmgr_bypass(runtime),
        MonitorAction::AddOrUpdateRule(rule) => handle_add_or_update_rule(runtime, rule),
        MonitorAction::RemoveRule(name) => handle_remove_rule(runtime, name),
        MonitorAction::ToggleGovernorEnabled(enabled) => {
            mutate_monitor_prefs(runtime, move |p| p.governor_enabled = enabled);
        }
        MonitorAction::ToggleGovernorDryRun(dry_run) => {
            mutate_monitor_prefs(runtime, move |p| p.governor_dry_run = dry_run);
        }
        MonitorAction::ExportGovernorAudit => spawn_export_audit(runtime),
        MonitorAction::OpenSettings => runtime.open_settings_page(PAGE_MONITOR_GENERAL),
        MonitorAction::RequestRefresh => request_refresh(runtime),
    }
}

fn request_refresh(runtime: &ShellRuntime) {
    if let Some(svc) = resolve_monitor_service(runtime) {
        svc.request_immediate_refresh();
    }
}

fn spawn_graceful_close(runtime: &Arc<ShellRuntime>, pid: u32) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-close", move || {
        let locale = rt.locale();
        match close_process_windows(pid) {
            Ok(0) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("进程 PID {pid} 没有可关闭的可见窗口"),
                    format!("處理程序 PID {pid} 沒有可關閉的可見視窗"),
                    format!("No visible windows to close for PID {pid}"),
                ),
                false,
            ),
            Ok(n) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("已向 PID {pid} 的 {n} 个窗口发送关闭请求"),
                    format!("已向 PID {pid} 的 {n} 個視窗發送關閉請求"),
                    format!("Requested graceful close for {n} window(s) of PID {pid}"),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_force_quit(runtime: &Arc<ShellRuntime>, pid: u32, creation_time_100ns: u64) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-quit", move || {
        let locale = rt.locale();
        let expected = (creation_time_100ns > 0).then_some(creation_time_100ns);
        match terminate_process_safe(pid, expected) {
            Ok(()) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("已结束进程 PID {pid}"),
                    format!("已結束處理程序 PID {pid}"),
                    format!("Ended process PID {pid}"),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_force_quit_tree(runtime: &Arc<ShellRuntime>, root_pid: u32) {
    let descendants = resolve_monitor_service(runtime)
        .map(|svc| svc.descendant_pids_of(root_pid))
        .unwrap_or_default();
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-quit-tree", move || {
        let locale = rt.locale();
        match terminate_tree_safe(root_pid, &descendants) {
            Ok(killed) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("已结束进程树（共 {} 个进程）", killed.len()),
                    format!("已結束處理程序樹（共 {} 個處理程序）", killed.len()),
                    format!("Ended process tree ({} process(es))", killed.len()),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_eco_qos(runtime: &Arc<ShellRuntime>, pid: u32, enabled: bool) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-eco", move || {
        let locale = rt.locale();
        match set_process_eco_qos(pid, enabled) {
            Ok(()) => {
                let text = if enabled {
                    msg(
                        locale,
                        format!("已为 PID {pid} 开启效率模式"),
                        format!("已為 PID {pid} 開啟效率模式"),
                        format!("Enabled Efficiency Mode for PID {pid}"),
                    )
                } else {
                    msg(
                        locale,
                        format!("已为 PID {pid} 关闭效率模式"),
                        format!("已為 PID {pid} 關閉效率模式"),
                        format!("Disabled Efficiency Mode for PID {pid}"),
                    )
                };
                push_banner(&rt, text, false);
            }
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_set_priority(runtime: &Arc<ShellRuntime>, pid: u32, priority: MonitorPriority) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-prio", move || {
        let locale = rt.locale();
        let sys_prio = monitor_priority_to_sysmon(priority);
        match set_process_priority(pid, sys_prio) {
            Ok(()) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("已将 PID {pid} 优先级设为 {}", sys_prio.label()),
                    format!("已將 PID {pid} 優先權設為 {}", sys_prio.label()),
                    format!("Set PID {pid} priority to {}", sys_prio.label()),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_set_affinity_preset(runtime: &Arc<ShellRuntime>, pid: u32, preset: AffinityPreset) {
    let topo = resolve_monitor_service(runtime)
        .map(|svc| svc.topology_snapshot())
        .unwrap_or_default();
    let mask = resolve_affinity_mask(&topo, preset);
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-affinity", move || {
        let locale = rt.locale();
        match set_process_affinity(pid, mask) {
            Ok(()) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("已更新 PID {pid} CPU 亲和性掩码 (0x{mask:X})"),
                    format!("已更新 PID {pid} CPU 親和性遮罩 (0x{mask:X})"),
                    format!("Updated CPU affinity for PID {pid} (0x{mask:X})"),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_toggle_suspend(runtime: &Arc<ShellRuntime>, pid: u32, suspend: bool) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-suspend", move || {
        let locale = rt.locale();
        let res = if suspend {
            suspend_process(pid)
        } else {
            resume_process(pid)
        };
        match res {
            Ok(()) => {
                if let Some(svc) = resolve_monitor_service(&rt) {
                    svc.set_pid_suspended(pid, suspend);
                }
                let text = if suspend {
                    msg(
                        locale,
                        format!("已挂起进程 PID {pid}"),
                        format!("已暫停處理程序 PID {pid}"),
                        format!("Suspended PID {pid}"),
                    )
                } else {
                    msg(
                        locale,
                        format!("已恢复进程 PID {pid}"),
                        format!("已恢復處理程序 PID {pid}"),
                        format!("Resumed PID {pid}"),
                    )
                };
                push_banner(&rt, text, false);
            }
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_empty_working_set(runtime: &Arc<ShellRuntime>, pid: u32) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-trim-ws", move || {
        let locale = rt.locale();
        match empty_target_working_set(pid) {
            Ok(()) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("已裁剪 PID {pid} 的工作集内存"),
                    format!("已裁剪 PID {pid} 的工作集記憶體"),
                    format!("Trimmed working set for PID {pid}"),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, format_control_error(err, locale), true),
        }
        request_refresh(&rt);
    });
}

fn spawn_reveal_executable(runtime: &Arc<ShellRuntime>, exe_path: String) {
    let rt = Arc::clone(runtime);
    let _ = std::thread::Builder::new()
        .name("monitor-reveal".into())
        .spawn(move || {
            let path = Path::new(&exe_path);
            if rt.files_preferences().enabled
                && std::sync::OnceLock::get(&rt.hooks.open_files_cb).is_some()
                && let Some(dir) = path.parent()
                && dir.is_dir()
            {
                rt.open_files(Some(dir.to_path_buf()));
                return;
            }
            if let Err(err) = reveal_in_explorer(path) {
                push_banner(&rt, err.to_string(), true);
            }
        });
}

fn handle_add_or_update_rule(runtime: &Arc<ShellRuntime>, rule: MonitorGovernorRule) {
    let name = rule.process_name.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let entry = ProcessRuleEntry {
        process_name: name.clone(),
        action: slug_to_rule_action(&rule.action),
        affinity_mask: rule.affinity_mask.filter(|&m| m != 0),
        enabled: rule.enabled,
    };
    mutate_monitor_prefs(runtime, move |prefs| {
        if let Some(existing) = prefs
            .app_rules
            .iter_mut()
            .find(|r| r.process_name.eq_ignore_ascii_case(&entry.process_name))
        {
            *existing = entry;
        } else {
            prefs.app_rules.push(entry);
        }
    });
    let locale = runtime.locale();
    push_banner(
        runtime,
        msg(
            locale,
            format!("已更新 {name} 的资源调度规则"),
            format!("已更新 {name} 的資源排程規則"),
            format!("Saved governor rule for {name}"),
        ),
        false,
    );
}

fn handle_remove_rule(runtime: &Arc<ShellRuntime>, name: String) {
    mutate_monitor_prefs(runtime, move |prefs| {
        prefs
            .app_rules
            .retain(|r| !r.process_name.eq_ignore_ascii_case(&name));
    });
}

fn spawn_export_audit(runtime: &Arc<ShellRuntime>) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-export-audit", move || {
        let locale = rt.locale();
        let Some(svc) = resolve_monitor_service(&rt) else {
            return;
        };
        match svc.export_audit_log() {
            Ok(path) => push_banner(
                &rt,
                msg(
                    locale,
                    format!("审计日志已导出至 {}", path.display()),
                    format!("稽核日誌已匯出至 {}", path.display()),
                    format!("Audit log exported to {}", path.display()),
                ),
                false,
            ),
            Err(err) => push_banner(&rt, err, true),
        }
    });
}

fn mutate_monitor_prefs(
    runtime: &ShellRuntime,
    edit: impl FnOnce(&mut shell_win32::NanoMonitorPreferences),
) {
    match runtime.commit_settings_persisted(|cfg| {
        edit(&mut cfg.preferences.nano_monitor);
        cfg.preferences.nano_monitor.normalize();
    }) {
        Ok(commit) if commit.changed => {
            runtime.sync_monitor_preferences();
            runtime.refresh_settings_window();
        }
        Ok(_) => {}
        Err(err) => {
            eprintln!("[shell-app] mutate_monitor_prefs failed: {err}");
        }
    }
}

pub(crate) fn resolve_affinity_mask(
    topo: &shell_sysmon::CpuTopology,
    preset: AffinityPreset,
) -> u64 {
    let all_cores = all_cores_mask(topo.logical_cores);
    match preset {
        AffinityPreset::All => all_cores,
        AffinityPreset::PerformanceCores => {
            if topo.p_core_mask != 0 {
                topo.p_core_mask
            } else {
                all_cores
            }
        }
        AffinityPreset::EfficiencyCores => {
            if topo.e_core_mask != 0 {
                topo.e_core_mask
            } else {
                all_cores
            }
        }
    }
}

fn all_cores_mask(logical_cores: u32) -> u64 {
    let count = logical_cores.clamp(1, 64);
    if count >= 64 {
        u64::MAX
    } else {
        (1u64 << count) - 1
    }
}

fn spawn_control_worker(name: &str, task: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(task);
}

fn push_banner(runtime: &ShellRuntime, text: String, is_error: bool) {
    runtime.update_monitor_window(move |state| {
        state.status_banner = Some((text, is_error));
    });
}

fn msg(locale: UiLocale, zh_cn: String, zh_tw: String, en: String) -> String {
    match locale {
        UiLocale::ZhCn => zh_cn,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_tw,
        UiLocale::EnUs => en,
    }
}

fn format_control_error(err: ControlError, locale: UiLocale) -> String {
    match err {
        ControlError::ProtectedProcess(_) => msg(
            locale,
            "受保护的关键系统进程或 NanoDock 自身不可修改".into(),
            "受保護的關鍵系統處理程序或 NanoDock 本身不可修改".into(),
            "Protected system processes and NanoDock itself cannot be modified.".into(),
        ),
        ControlError::AccessDenied(_) => msg(
            locale,
            "权限不足：需要以管理员身份运行 NanoDock 才能控制该进程".into(),
            "權限不足：需要以管理員身分執行 NanoDock 才能控制該處理程序".into(),
            "Access denied: run NanoDock as Administrator to control this process.".into(),
        ),
        ControlError::PidReused => msg(
            locale,
            "目标进程已退出且 PID 已被复用，已安全取消操作".into(),
            "目標處理程序已結束且 PID 已被重複使用，已安全取消操作".into(),
            "Process already exited and its PID was reused; operation cancelled safely.".into(),
        ),
        ControlError::InvalidPid => msg(
            locale,
            "无效的进程 PID".into(),
            "無效的處理程序 PID".into(),
            "Invalid process PID.".into(),
        ),
        ControlError::Win32(detail) => detail,
    }
}

fn spawn_toggle_startup_app(runtime: &Arc<ShellRuntime>, id: String, enabled: bool) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-startup-toggle", move || {
        let locale = rt.locale();
        match set_startup_app_enabled(&id, enabled) {
            Ok(()) => {
                let text = if enabled {
                    msg(
                        locale,
                        "已启用该开机启动项".into(),
                        "已啟用該開機啟動項目".into(),
                        "Startup item enabled.".into(),
                    )
                } else {
                    msg(
                        locale,
                        "已禁用该开机启动项".into(),
                        "已停用該開機啟動項目".into(),
                        "Startup item disabled.".into(),
                    )
                };
                push_banner(&rt, text, false);
            }
            Err(err) => push_banner(&rt, err, true),
        }
        request_refresh(&rt);
    });
}

fn spawn_control_service(runtime: &Arc<ShellRuntime>, name: String, start: bool) {
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-service-ctrl", move || {
        let locale = rt.locale();
        let res = if start {
            start_windows_service(&name)
        } else {
            stop_windows_service(&name)
        };
        match res {
            Ok(()) => {
                let text = if start {
                    msg(
                        locale,
                        format!("已请求启动服务 {name}"),
                        format!("已請求啟動服務 {name}"),
                        format!("Requested start for service {name}"),
                    )
                } else {
                    msg(
                        locale,
                        format!("已请求停止服务 {name}"),
                        format!("已請求停止服務 {name}"),
                        format!("Requested stop for service {name}"),
                    )
                };
                push_banner(&rt, text, false);
            }
            Err(err) => push_banner(&rt, err, true),
        }
        request_refresh(&rt);
    });
}

/// Runs UAC-elevated HKLM IFEO install/uninstall off the UI thread and syncs both windows.
pub(crate) fn spawn_set_ifeo_takeover(runtime: &Arc<ShellRuntime>, enable: bool) {
    if runtime.is_headless {
        return;
    }
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-ifeo-toggle", move || {
        let locale = rt.locale();
        let res = if enable {
            install_taskmgr_ifeo_elevated()
        } else {
            uninstall_taskmgr_ifeo_elevated()
        };
        match res {
            Ok(()) => {
                mutate_monitor_prefs(&rt, move |p| p.replace_system_taskmgr_ifeo = enable);
                let text = if enable {
                    msg(
                        locale,
                        "已接管系统任务管理器 (IFEO Debugger)".into(),
                        "已接管系統工作管理員 (IFEO Debugger)".into(),
                        "System Task Manager takeover enabled (IFEO Debugger).".into(),
                    )
                } else {
                    msg(
                        locale,
                        "已解除系统任务管理器 IFEO 接管并还原原配置".into(),
                        "已解除系統工作管理員 IFEO 接管並還原原設定".into(),
                        "Restored native Windows Task Manager (IFEO removed).".into(),
                    )
                };
                push_banner(&rt, text, false);
            }
            Err(err) => {
                push_banner(&rt, err.to_string(), true);
                rt.refresh_settings_window();
            }
        }
        sync_takeover_ui_status(&rt);
    });
}

/// One-click recovery restoring native `taskmgr.exe` IFEO configuration off the UI thread.
pub(crate) fn spawn_restore_native_taskmgr(runtime: &Arc<ShellRuntime>) {
    spawn_set_ifeo_takeover(runtime, false);
}

/// Launches native Windows `taskmgr.exe` via `DEBUG_ONLY_THIS_PROCESS` bypass escape hatch.
pub(crate) fn spawn_launch_native_taskmgr_bypass(runtime: &Arc<ShellRuntime>) {
    if runtime.is_headless {
        return;
    }
    let rt = Arc::clone(runtime);
    spawn_control_worker("monitor-taskmgr-bypass", move || {
        if let Err(err) = launch_native_taskmgr_bypass() {
            push_banner(&rt, err.to_string(), true);
        }
    });
}

fn sync_takeover_ui_status(runtime: &ShellRuntime) {
    let hook_on = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .nano_monitor
        .intercept_ctrl_shift_esc;
    let (ifeo_active, badge) = query_live_takeover_state(hook_on);
    runtime.update_monitor_window(move |state| {
        state.ifeo_enabled = ifeo_active;
        state.ctrl_shift_esc_hook_enabled = hook_on;
        state.takeover_status = badge;
    });
}

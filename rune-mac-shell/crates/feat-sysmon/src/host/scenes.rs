//! Offline `--snap` scene registry for NanoMonitor v2 across Light, Dark, Reduce Transparency,
//! Overview dashboard, Processes (Grouped/Flat), all 5 hardware device tabs with right drawers,
//! Startup, Services, Ports, Governor, Takeover modal, and 6-tab Process Inspector states.

use nano_i18n::UiLocale;

use crate::ui::{MonitorInspectorTab, MonitorTab, NanoMonitorState, ProcessViewMode, demo_state};

/// Single `--snap` scene descriptor for NanoMonitor.
pub type MonitorScene = (&'static str, fn(&mut NanoMonitorState));

/// All `--snap` scenes registered on the standalone `"monitor"` window.
pub const MONITOR_SCENES: &[MonitorScene] = &[
    ("monitor-overview-dark", scene_overview_dark),
    ("monitor-overview-light", scene_overview_light),
    ("monitor-overview-rt", scene_overview_rt),
    ("monitor-processes-dark", scene_processes_dark),
    ("monitor-processes-light", scene_processes_light),
    ("monitor-processes-rt", scene_processes_rt),
    ("monitor-cpu-dark", scene_cpu_dark),
    ("monitor-cpu-light", scene_cpu_light),
    ("monitor-cpu-rt", scene_cpu_rt),
    ("monitor-memory-dark", scene_memory_dark),
    ("monitor-gpu-dark", scene_gpu_dark),
    ("monitor-disk-dark", scene_disk_dark),
    ("monitor-network-dark", scene_network_dark),
    ("monitor-startup-dark", scene_startup_dark),
    ("monitor-services-dark", scene_services_dark),
    ("monitor-ports-dark", scene_ports_dark),
    ("monitor-governor-dark", scene_governor_dark),
    ("monitor-takeover-dark", scene_takeover_dark),
    ("monitor-takeover-light", |s| {
        apply_demo(s, false, false, MonitorTab::Overview);
        s.takeover_modal_open = true;
        s.admin_authorized = true;
    }),
    ("monitor-takeover-rt", |s| {
        apply_demo(s, true, true, MonitorTab::Overview);
        s.takeover_modal_open = true;
        s.admin_pending = true;
    }),
    ("monitor-inspector-dark", scene_inspector_dark),
    ("monitor-inspector-light", scene_inspector_light),
    ("monitor-inspector-rt", scene_inspector_rt),
];

/// Applies a named `--snap` scene to `state`, returning `true` if the scene existed.
pub fn apply_initial_monitor_scene(state: &mut NanoMonitorState, scene_name: &str) -> bool {
    if let Some((_, apply)) = MONITOR_SCENES.iter().find(|(name, _)| *name == scene_name) {
        apply(state);
        return true;
    }
    false
}

fn apply_demo(s: &mut NanoMonitorState, dark: bool, rt: bool, tab: MonitorTab) {
    let mut next = demo_state(UiLocale::ZhCn, dark, rt);
    next.active_tab = tab;
    next.sort_col = tab.default_sort_column();
    next.device_drawer_open = true;
    next.on_action = s.on_action.clone();
    *s = next;
}

fn scene_overview_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Overview);
}

fn scene_overview_light(s: &mut NanoMonitorState) {
    apply_demo(s, false, false, MonitorTab::Overview);
}

fn scene_overview_rt(s: &mut NanoMonitorState) {
    apply_demo(s, true, true, MonitorTab::Overview);
}

fn scene_processes_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Processes);
    s.set_proc_view_mode(ProcessViewMode::Grouped);
}

fn scene_processes_light(s: &mut NanoMonitorState) {
    apply_demo(s, false, false, MonitorTab::Processes);
    s.set_proc_view_mode(ProcessViewMode::Grouped);
}

fn scene_processes_rt(s: &mut NanoMonitorState) {
    apply_demo(s, true, true, MonitorTab::Processes);
    s.set_proc_view_mode(ProcessViewMode::Grouped);
}

fn scene_cpu_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Cpu);
}

fn scene_cpu_light(s: &mut NanoMonitorState) {
    apply_demo(s, false, false, MonitorTab::Cpu);
}

fn scene_cpu_rt(s: &mut NanoMonitorState) {
    apply_demo(s, true, true, MonitorTab::Cpu);
}

fn scene_memory_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Memory);
}

fn scene_gpu_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Gpu);
}

fn scene_disk_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Disk);
}

fn scene_network_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Network);
}

fn scene_startup_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Startup);
}

fn scene_services_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Services);
}

fn scene_ports_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Ports);
}

fn scene_governor_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Governor);
}

fn scene_takeover_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Overview);
    s.takeover_modal_open = true;
}

fn scene_inspector_dark(s: &mut NanoMonitorState) {
    apply_demo(s, true, false, MonitorTab::Cpu);
    s.inspector.open = true;
    s.inspector.loading = false;
    s.inspector.tab = MonitorInspectorTab::Overview;
}

fn scene_inspector_light(s: &mut NanoMonitorState) {
    apply_demo(s, false, false, MonitorTab::Cpu);
    s.inspector.open = true;
    s.inspector.loading = false;
    s.inspector.tab = MonitorInspectorTab::WaitChains;
}

fn scene_inspector_rt(s: &mut NanoMonitorState) {
    apply_demo(s, true, true, MonitorTab::Cpu);
    s.inspector.open = true;
    s.inspector.loading = false;
    s.inspector.tab = MonitorInspectorTab::Handles;
}

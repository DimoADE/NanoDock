//! Tiered on-demand telemetry sampler, event-driven background Resource Governor scheduler,
//! and dedicated STA executable-icon worker for NanoMonitor.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::thread::JoinHandle;

use nano_config::{NanoMonitorPreferences, ProcessRuleEntry};
use rune::AppHandle;
use shell_sysmon::{CpuTopology, ProcessRow, ResourceGovernor, build_process_tree};

use crate::ui::{MonitorTab, NanoMonitorState};

use super::bridge::{MonitorWindows, SysmonHostBridge};
use super::service_worker::{
    IconSenderSlot, ServiceControl, TELEMETRY_IDLE_EXIT_TIMEOUT, WorkerShared, run_icon_sta_loop,
    run_telemetry_loop,
};
use super::takeover::MonitorTakeoverController;
use super::telemetry::TelemetryBus;

/// Shared strongly-typed NanoMonitor runtime service coordinating on-demand L1 sampling,
/// background Governor evaluation, MenuBar [`TelemetryBus`] publication, and deduplicated STA
/// icon loading. Owned directly inside `feat-sysmon` (never boxed as `dyn Any`).
pub struct MonitorService {
    is_headless: bool,
    open_on_start: AtomicBool,
    pub(super) control: Arc<(Mutex<ServiceControl>, Condvar)>,
    window_open_flag: Arc<AtomicBool>,
    windows: MonitorWindows,
    bridge: Arc<Mutex<Option<Arc<dyn SysmonHostBridge>>>>,
    telemetry_bus: Arc<TelemetryBus>,
    takeover: MonitorTakeoverController,
    topology: Arc<RwLock<CpuTopology>>,
    pub(super) latest_processes: Arc<RwLock<Vec<ProcessRow>>>,
    suspended_pids: Arc<Mutex<HashSet<u32>>>,
    governor: Arc<Mutex<ResourceGovernor>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    icon_tx: IconSenderSlot,
    icon_worker: Mutex<Option<JoinHandle<()>>>,
}

impl MonitorService {
    /// Creates a new [`MonitorService`] in dormant state (zero threads until needed).
    #[must_use]
    pub fn new(
        initial_prefs: NanoMonitorPreferences,
        is_headless: bool,
        open_on_start: bool,
    ) -> Self {
        Self::with_telemetry_bus(
            initial_prefs,
            is_headless,
            open_on_start,
            Arc::new(TelemetryBus::new()),
        )
    }

    /// Creates a new [`MonitorService`] bound to a shared [`TelemetryBus`].
    #[must_use]
    pub fn with_telemetry_bus(
        initial_prefs: NanoMonitorPreferences,
        is_headless: bool,
        open_on_start: bool,
        telemetry_bus: Arc<TelemetryBus>,
    ) -> Self {
        let initial_interval = initial_prefs.sample_interval_ms.clamp(500, 5000);
        let control = ServiceControl {
            shutdown: false,
            active_worker_gen: None,
            next_worker_gen: 0,
            window_open: false,
            paused: false,
            menubar_telemetry_enabled: false,
            active_tabs: HashMap::new(),
            sample_interval_ms: initial_interval,
            prefs: initial_prefs,
            refresh_seq: 0,
            icon_epoch: 0,
        };
        Self {
            is_headless,
            open_on_start: AtomicBool::new(open_on_start),
            control: Arc::new((Mutex::new(control), Condvar::new())),
            window_open_flag: Arc::new(AtomicBool::new(false)),
            windows: Default::default(),
            bridge: Arc::new(Mutex::new(None)),
            telemetry_bus,
            takeover: MonitorTakeoverController::new(),
            topology: Arc::new(RwLock::new(CpuTopology::default())),
            latest_processes: Arc::new(RwLock::new(Vec::new())),
            suspended_pids: Arc::new(Mutex::new(HashSet::new())),
            governor: Arc::new(Mutex::new(ResourceGovernor::new())),
            worker: Mutex::new(None),
            icon_tx: Arc::new(Mutex::new(None)),
            icon_worker: Mutex::new(None),
        }
    }

    /// Attaches a [`SysmonHostBridge`] for power-meter fusion, locale lookup, and telemetry hooks.
    pub fn attach_bridge(&self, bridge: Arc<dyn SysmonHostBridge>) {
        *self.bridge.lock().unwrap_or_else(|e| e.into_inner()) = Some(bridge);
    }

    /// Returns the shared [`TelemetryBus`] fed by this service.
    #[must_use]
    pub fn telemetry_bus(&self) -> Arc<TelemetryBus> {
        Arc::clone(&self.telemetry_bus)
    }

    /// Consumes the cold-start `--open-monitor` flag once.
    pub fn take_open_on_start(&self) -> bool {
        self.open_on_start.swap(false, Ordering::AcqRel)
    }

    /// Starts the live `--open-monitor` wake listener and syncs the `Ctrl+Shift+Esc` hook.
    pub fn start_live_takeover(&self, bridge: &Arc<dyn SysmonHostBridge>) {
        if self.is_headless {
            return;
        }
        self.takeover.ensure_wake_listener(bridge);
        let hook_on = {
            let ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.prefs.enabled && ctrl.prefs.intercept_ctrl_shift_esc
        };
        self.takeover.sync_ctrl_shift_esc_hook(bridge, hook_on);
    }

    pub(super) fn bind_windows(&mut self, windows: MonitorWindows) {
        self.windows = windows;
        let need_worker = {
            let ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.prefs.governor_enabled || ctrl.menubar_telemetry_enabled
        };
        if need_worker {
            self.ensure_worker_started();
        }
    }

    /// Enables or disables lightweight background MenuBar telemetry sampling when the window is closed.
    pub fn set_menubar_telemetry_enabled(&self, enabled: bool) {
        let need_worker = {
            let (lock, cv) = &*self.control;
            let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.menubar_telemetry_enabled = enabled;
            if enabled {
                ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
            }
            cv.notify_all();
            enabled || ctrl.window_open || ctrl.prefs.governor_enabled
        };
        if need_worker {
            self.ensure_worker_started();
        }
    }

    /// Marks the NanoMonitor window as open or closed, waking or parking the sampler thread.
    pub fn set_window_open(&self, open: bool) {
        self.window_open_flag.store(open, Ordering::Release);
        {
            let (lock, cv) = &*self.control;
            let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.window_open = open;
            if open {
                ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
            } else {
                ctrl.icon_epoch = ctrl.icon_epoch.wrapping_add(1);
            }
            cv.notify_all();
        }
        if open {
            self.ensure_icon_worker_started();
            self.ensure_worker_started();
        }
    }

    /// Returns `true` while any standalone NanoMonitor window is live/open.
    #[inline]
    #[must_use]
    pub fn is_window_open(&self) -> bool {
        self.window_open_flag.load(Ordering::Acquire)
    }

    pub(super) fn opened(
        &self,
        key: &str,
        hwnd: isize,
        handle: AppHandle<NanoMonitorState>,
        tab: MonitorTab,
    ) {
        self.windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(hwnd, handle.clone());
        let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.active_tabs.entry(key.to_owned()).or_insert(tab);
        let (paused, interval) = (ctrl.paused, ctrl.sample_interval_ms);
        ctrl.icon_epoch = ctrl.icon_epoch.wrapping_add(1);
        drop(ctrl);
        let control = Arc::clone(&self.control);
        let key_owned = key.to_owned();
        handle.update(move |state, _| {
            state.paused = paused;
            state.sample_interval_ms = interval;
            let active_tab = state.active_tab;
            let (lock, cv) = &*control;
            let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.window_open
                && ctrl.active_tabs.contains_key(&key_owned)
                && ctrl.active_tabs.get(&key_owned).copied() != Some(active_tab)
            {
                ctrl.active_tabs.insert(key_owned, active_tab);
                ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
                cv.notify_all();
            }
        });
        self.set_window_open(true);
    }

    pub(super) fn closed(&self, key: &str, hwnd: isize) {
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(handle) = windows.remove(&hwnd) {
            handle.update_if(|state, _| {
                state.clear_icons();
                state.processes = Vec::new();
                state.services = Vec::new();
                state.ports = Vec::new();
                state.startup_apps = Vec::new();
                state.inspector = Default::default();
                state.frozen_order = None;
                state.selected_pid = None;
                state.context_menu = None;
                state.confirm_dialog = None;
                false
            });
        }
        let empty = windows.is_empty();
        drop(windows);
        let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.active_tabs.remove(key);
        if empty {
            ctrl.paused = false;
        }
        drop(ctrl);
        if empty {
            {
                let mut latest = self
                    .latest_processes
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                *latest = Vec::new();
            }
            self.set_window_open(false);
        }
    }

    /// Updates the active sidebar tab so on-demand probes (Ports / NVMe / Startup / Services)
    /// only run when visible in at least one open window.
    pub fn set_active_tab(&self, key: &str, tab: MonitorTab) {
        let (lock, cv) = &*self.control;
        let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
        let changed = ctrl.active_tabs.insert(key.to_owned(), tab) != Some(tab);
        if changed
            && matches!(
                tab,
                MonitorTab::Overview
                    | MonitorTab::Processes
                    | MonitorTab::Cpu
                    | MonitorTab::Disk
                    | MonitorTab::Startup
                    | MonitorTab::Services
                    | MonitorTab::Ports
                    | MonitorTab::Governor
            )
        {
            ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
            cv.notify_all();
        }
    }

    /// Updates the active sampling cadence (`0` pauses L1 sampling).
    pub fn set_sample_interval_ms(&self, ms: u32) {
        let (lock, cv) = &*self.control;
        let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
        if ms == 0 {
            ctrl.paused = true;
        } else {
            ctrl.paused = false;
            ctrl.sample_interval_ms = ms.clamp(500, 5000);
            ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
        }
        cv.notify_all();
    }

    /// Applies updated persisted [`NanoMonitorPreferences`] and wakes the scheduler as needed.
    pub fn apply_preferences(&self, prefs: &NanoMonitorPreferences) {
        let hook_on = prefs.enabled && prefs.intercept_ctrl_shift_esc;
        let need_worker = {
            let (lock, cv) = &*self.control;
            let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.prefs = prefs.clone();
            ctrl.sample_interval_ms = prefs.sample_interval_ms.clamp(500, 5000);
            ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
            cv.notify_all();
            ctrl.window_open || prefs.governor_enabled || ctrl.menubar_telemetry_enabled
        };
        if let Some(host) = self
            .bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            self.takeover.sync_ctrl_shift_esc_hook(&host, hook_on);
        }
        if need_worker {
            self.ensure_worker_started();
        }
    }

    /// Replaces persisted Governor per-process rules in the live service and triggers re-evaluation.
    pub fn update_rules(&self, rules: Vec<ProcessRuleEntry>) {
        let (lock, cv) = &*self.control;
        let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.prefs.app_rules = rules;
        ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
        cv.notify_all();
    }

    /// Wakes the sampler thread immediately to perform a fresh tick.
    pub fn request_immediate_refresh(&self) {
        let (lock, cv) = &*self.control;
        let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.refresh_seq = ctrl.refresh_seq.wrapping_add(1);
        cv.notify_all();
    }

    /// Records whether `pid` was suspended or resumed from NanoMonitor controls.
    pub fn set_pid_suspended(&self, pid: u32, suspended: bool) {
        let mut set = self.suspended_pids.lock().unwrap_or_else(|e| e.into_inner());
        if suspended {
            set.insert(pid);
        } else {
            set.remove(&pid);
        }
    }

    /// Returns the latest cached [`CpuTopology`] (used for P-Core / E-Core affinity presets).
    #[must_use]
    pub fn topology_snapshot(&self) -> CpuTopology {
        self.topology
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Computes all transitive descendant PIDs of `root_pid` from the latest L1 snapshot.
    #[must_use]
    pub fn descendant_pids_of(&self, root_pid: u32) -> Vec<u32> {
        let rows = self
            .latest_processes
            .read()
            .unwrap_or_else(|e| e.into_inner());
        build_process_tree(&rows)
            .into_iter()
            .find(|node| node.pid == root_pid)
            .map(|node| node.descendant_pids)
            .unwrap_or_default()
    }

    /// Exports the in-memory Governor audit log as JSON to Desktop / Documents (or temp fallback).
    pub fn export_audit_log(&self) -> Result<PathBuf, String> {
        let json = self
            .governor
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .export_audit_json();
        let target_dir = resolve_audit_export_dir();
        let _ = std::fs::create_dir_all(&target_dir);
        let path = target_dir.join("nanomonitor-governor-audit.json");
        std::fs::write(&path, json).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Gracefully stops and joins the sampler, STA icon worker, and takeover hooks.
    pub fn shutdown(&self) {
        self.takeover.shutdown();
        {
            let (lock, cv) = &*self.control;
            let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.shutdown = true;
            ctrl.window_open = false;
            ctrl.menubar_telemetry_enabled = false;
            cv.notify_all();
        }
        *self.icon_tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let worker_handle = self.worker.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = worker_handle {
            let _ = handle.join();
        }
        let icon_handle = self.icon_worker.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = icon_handle {
            let _ = handle.join();
        }
    }

    fn ensure_worker_started(&self) {
        if self.is_headless {
            return;
        }
        // Lock ordering invariant: `self.worker` -> `self.control.0` (worker thread never locks `self.worker`).
        let mut slot = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        let worker_gen = {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.shutdown || ctrl.active_worker_gen.is_some() {
                return;
            }
            ctrl.next_worker_gen = ctrl.next_worker_gen.wrapping_add(1);
            let gen_id = ctrl.next_worker_gen;
            ctrl.active_worker_gen = Some(gen_id);
            gen_id
        };
        let stale_handle = slot.take();
        let ctx = WorkerShared {
            worker_gen,
            idle_exit_timeout: TELEMETRY_IDLE_EXIT_TIMEOUT,
            control: Arc::clone(&self.control),
            windows: Arc::clone(&self.windows),
            bridge: Arc::clone(&self.bridge),
            telemetry_bus: Arc::clone(&self.telemetry_bus),
            topology: Arc::clone(&self.topology),
            latest_processes: Arc::clone(&self.latest_processes),
            suspended_pids: Arc::clone(&self.suspended_pids),
            governor: Arc::clone(&self.governor),
            icon_tx: Arc::clone(&self.icon_tx),
        };
        match std::thread::Builder::new()
            .name("nanomonitor-telemetry".into())
            .spawn(move || run_telemetry_loop(ctx))
        {
            Ok(join_handle) => {
                *slot = Some(join_handle);
            }
            Err(_) => {
                let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
                if ctrl.active_worker_gen == Some(worker_gen) {
                    ctrl.active_worker_gen = None;
                }
            }
        }
        drop(slot);
        drop(stale_handle);
    }

    fn ensure_icon_worker_started(&self) {
        if self.is_headless {
            return;
        }
        let mut slot = self.icon_worker.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel::<(String, String)>();
        *self.icon_tx.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        let handle_arc = Arc::clone(&self.windows);
        if let Ok(join_handle) = std::thread::Builder::new()
            .name("nanomonitor-icon-sta".into())
            .spawn(move || run_icon_sta_loop(rx, handle_arc))
        {
            *slot = Some(join_handle);
        }
    }
}

/// Strongly-typed controller handle for [`MonitorService`] owned directly inside `feat-sysmon`
/// (replaces legacy type-erased `ShellRuntime.hooks.monitor_service_ctrl: dyn Any`).
#[derive(Clone)]
pub struct MonitorServiceController {
    service: Arc<MonitorService>,
}

impl MonitorServiceController {
    /// Wraps a shared [`MonitorService`] in a strongly-typed controller handle.
    #[inline]
    #[must_use]
    pub fn new(service: Arc<MonitorService>) -> Self {
        Self { service }
    }

    /// Returns the underlying [`Arc<MonitorService>`].
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<MonitorService> {
        &self.service
    }

    /// Returns the shared [`TelemetryBus`] fed by the underlying service.
    #[inline]
    #[must_use]
    pub fn telemetry_bus(&self) -> Arc<TelemetryBus> {
        self.service.telemetry_bus()
    }

    /// Enables or disables lightweight background MenuBar telemetry sampling when windows are closed.
    #[inline]
    pub fn set_menubar_telemetry_enabled(&self, enabled: bool) {
        self.service.set_menubar_telemetry_enabled(enabled);
    }

    /// Marks the NanoMonitor window as open or closed.
    #[inline]
    pub fn set_window_open(&self, open: bool) {
        self.service.set_window_open(open);
    }

    /// Returns `true` while any standalone NanoMonitor window is live/open.
    #[inline]
    #[must_use]
    pub fn is_window_open(&self) -> bool {
        self.service.is_window_open()
    }

    /// Updates the active sidebar tab for on-demand probes.
    #[inline]
    pub fn set_active_tab(&self, key: &str, tab: MonitorTab) {
        self.service.set_active_tab(key, tab);
    }

    /// Updates the active sampling cadence (`0` pauses L1 sampling).
    #[inline]
    pub fn set_sample_interval_ms(&self, ms: u32) {
        self.service.set_sample_interval_ms(ms);
    }

    /// Applies updated persisted [`NanoMonitorPreferences`].
    #[inline]
    pub fn apply_preferences(&self, prefs: &NanoMonitorPreferences) {
        self.service.apply_preferences(prefs);
    }

    /// Replaces persisted Governor per-process rules and triggers re-evaluation.
    #[inline]
    pub fn update_rules(&self, rules: Vec<ProcessRuleEntry>) {
        self.service.update_rules(rules);
    }

    /// Wakes the sampler thread immediately to perform a fresh tick.
    #[inline]
    pub fn request_immediate_refresh(&self) {
        self.service.request_immediate_refresh();
    }

    /// Exports the in-memory Governor audit log as JSON.
    #[inline]
    pub fn export_audit_log(&self) -> Result<PathBuf, String> {
        self.service.export_audit_log()
    }

    /// Gracefully stops and joins the sampler, STA icon worker, and takeover hooks.
    #[inline]
    pub fn shutdown(&self) {
        self.service.shutdown();
    }
}

fn resolve_audit_export_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        let desktop = PathBuf::from(&profile).join("Desktop");
        if desktop.is_dir() {
            return desktop;
        }
        let docs = PathBuf::from(&profile).join("Documents");
        if docs.is_dir() {
            return docs;
        }
    }
    std::env::temp_dir()
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;

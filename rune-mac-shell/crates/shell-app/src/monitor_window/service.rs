//! Tiered on-demand telemetry sampler, event-driven background Resource Governor scheduler,
//! and dedicated STA executable-icon worker for NanoMonitor.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, Weak, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rune::AppHandle;
use shell_sysmon::{
    CpuTopology, GovernorConfig, ProcessRow, ResourceGovernor, SampleOptions, SysmonSampler,
    TELEMETRY_HISTORY_CAPACITY, build_process_tree,
};
use shell_ui::UiLocale;
use shell_ui::monitor::{MonitorTab, NanoMonitorState};
use shell_win32::{
    ComGuard, DiskIconCache, IconCacheKey, NanoMonitorPreferences, ProcessRuleEntry,
    StraightIconRgba, extract_icon_from_path, is_window_minimized,
};

use crate::state::ShellRuntime;

use super::mapper::{
    map_governor_view, map_ports, map_processes, map_startup_apps, map_system_metrics,
    map_system_services,
};
use super::takeover::MonitorTakeoverController;

const GOVERNOR_BACKGROUND_INTERVAL_MS: u64 = 2_000;
const MINIMIZED_POLL_INTERVAL_MS: u64 = 1_000;
const TELEMETRY_IDLE_EXIT_TIMEOUT: Duration = Duration::from_secs(60);
const PROCESS_ICON_PX: u32 = 32;
const ICON_BATCH_MAX: usize = 16;
const ICON_BATCH_WAIT_MS: u64 = 35;

type MonitorWindows = Arc<Mutex<std::collections::HashMap<isize, AppHandle<NanoMonitorState>>>>;

type IconSenderSlot = Arc<Mutex<Option<mpsc::Sender<(String, String)>>>>;

struct ServiceControl {
    shutdown: bool,
    active_worker_gen: Option<u64>,
    next_worker_gen: u64,
    window_open: bool,
    paused: bool,
    active_tabs: HashMap<String, MonitorTab>,
    sample_interval_ms: u32,
    prefs: NanoMonitorPreferences,
    refresh_seq: u64,
    icon_epoch: u64,
}

#[derive(Clone)]
struct TickSnapshot {
    window_open: bool,
    paused: bool,
    include_processes: bool,
    include_ports: bool,
    include_disk_health: bool,
    include_startup: bool,
    include_services: bool,
    include_cpu_temp: bool,
    sample_interval_ms: u32,
    prefs: NanoMonitorPreferences,
    refresh_seq: u64,
    icon_epoch: u64,
}

/// Shared NanoMonitor runtime service coordinating on-demand L1 sampling, background Governor
/// evaluation, and deduplicated STA icon loading.
pub struct MonitorService {
    is_headless: bool,
    open_on_start: AtomicBool,
    control: Arc<(Mutex<ServiceControl>, Condvar)>,
    window_open_flag: Arc<AtomicBool>,
    windows: MonitorWindows,
    runtime: Arc<Mutex<Option<Weak<ShellRuntime>>>>,
    takeover: MonitorTakeoverController,
    topology: Arc<RwLock<CpuTopology>>,
    latest_processes: Arc<RwLock<Vec<ProcessRow>>>,
    suspended_pids: Arc<Mutex<HashSet<u32>>>,
    governor: Arc<Mutex<ResourceGovernor>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    icon_tx: IconSenderSlot,
    icon_worker: Mutex<Option<JoinHandle<()>>>,
}

impl MonitorService {
    /// Creates a new [`MonitorService`] in dormant state (zero threads until needed).
    pub fn new(
        initial_prefs: NanoMonitorPreferences,
        is_headless: bool,
        open_on_start: bool,
    ) -> Self {
        let initial_interval = initial_prefs.sample_interval_ms.clamp(500, 5000);
        let control = ServiceControl {
            shutdown: false,
            active_worker_gen: None,
            next_worker_gen: 0,
            window_open: false,
            paused: false,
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
            runtime: Arc::new(Mutex::new(None)),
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

    /// Attaches a weak [`ShellRuntime`] handle for power-meter fusion, locale lookup, and hooks.
    pub fn attach_runtime(&self, runtime: &Arc<ShellRuntime>) {
        *self.runtime.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(runtime));
    }

    /// Consumes the cold-start `--open-monitor` flag once.
    pub fn take_open_on_start(&self) -> bool {
        self.open_on_start.swap(false, Ordering::AcqRel)
    }

    /// Starts the live `--open-monitor` wake listener and syncs the `Ctrl+Shift+Esc` hook.
    pub fn start_live_takeover(&self, runtime: &Arc<ShellRuntime>) {
        if self.is_headless {
            return;
        }
        self.takeover.ensure_wake_listener(runtime);
        let hook_on = {
            let ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.prefs.enabled && ctrl.prefs.intercept_ctrl_shift_esc
        };
        self.takeover.sync_ctrl_shift_esc_hook(runtime, hook_on);
    }

    pub(super) fn bind_windows(&mut self, windows: MonitorWindows) {
        self.windows = windows;
        let gov_on = self
            .control
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .prefs
            .governor_enabled;
        if gov_on {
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

    /// Returns `true` while the standalone NanoMonitor window is live/open.
    #[cfg(test)]
    #[inline]
    pub fn is_window_open(&self) -> bool {
        self.window_open_flag.load(Ordering::Acquire)
    }

    pub(super) fn opened(&self, key: &str, hwnd: isize, handle: AppHandle<NanoMonitorState>, tab: MonitorTab) {
        self.windows.lock().unwrap_or_else(|e| e.into_inner()).insert(hwnd, handle.clone());
        // Requeue icons so a new window also receives already sampled processes.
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
            // Re-sync the persisted tab of a reopened `.windowless()` window so its on-demand
            // probes (Processes / Services / Ports / Startup / Disk) immediately repopulate data
            // cleared on close.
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
            ctrl.window_open || prefs.governor_enabled
        };
        if let Some(rt) = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(Weak::upgrade)
        {
            self.takeover.sync_ctrl_shift_esc_hook(&rt, hook_on);
        }
        if need_worker {
            self.ensure_worker_started();
        }
    }

    /// Replaces persisted Governor per-process rules in the live service and triggers re-evaluation.
    #[allow(dead_code)]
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
    pub fn topology_snapshot(&self) -> CpuTopology {
        self.topology
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Computes all transitive descendant PIDs of `root_pid` from the latest L1 snapshot.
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
            runtime: Arc::clone(&self.runtime),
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
        // Detach the previous exited handle instead of blocking UI threads on `.join()`.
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

struct WorkerShared {
    worker_gen: u64,
    idle_exit_timeout: Duration,
    control: Arc<(Mutex<ServiceControl>, Condvar)>,
    windows: MonitorWindows,
    runtime: Arc<Mutex<Option<Weak<ShellRuntime>>>>,
    topology: Arc<RwLock<CpuTopology>>,
    latest_processes: Arc<RwLock<Vec<ProcessRow>>>,
    suspended_pids: Arc<Mutex<HashSet<u32>>>,
    governor: Arc<Mutex<ResourceGovernor>>,
    icon_tx: IconSenderSlot,
}

struct WorkerExitGuard {
    control: Arc<(Mutex<ServiceControl>, Condvar)>,
    worker_gen: u64,
}

impl Drop for WorkerExitGuard {
    fn drop(&mut self) {
        let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
        if ctrl.active_worker_gen == Some(self.worker_gen) {
            ctrl.active_worker_gen = None;
        }
    }
}

struct LoopBuffers {
    disk_read_ring: VecDeque<f32>,
    disk_write_ring: VecDeque<f32>,
    queued_icons: HashSet<String>,
    observed_icon_epoch: u64,
    self_pid: u32,
    is_elevated: bool,
}

fn run_telemetry_loop(ctx: WorkerShared) {
    let _exit_guard = WorkerExitGuard {
        control: Arc::clone(&ctx.control),
        worker_gen: ctx.worker_gen,
    };
    let mut sampler = SysmonSampler::new();
    *ctx.topology.write().unwrap_or_else(|e| e.into_inner()) = sampler.topology().clone();
    let mut buffers = LoopBuffers {
        disk_read_ring: VecDeque::with_capacity(TELEMETRY_HISTORY_CAPACITY),
        disk_write_ring: VecDeque::with_capacity(TELEMETRY_HISTORY_CAPACITY),
        queued_icons: HashSet::with_capacity(128),
        observed_icon_epoch: 0,
        self_pid: std::process::id(),
        is_elevated: shell_win32::raii::is_current_process_elevated(),
    };

    while let Some(tick) =
        wait_until_active_or_shutdown(&ctx.control, ctx.worker_gen, ctx.idle_exit_timeout)
    {
        if tick.icon_epoch != buffers.observed_icon_epoch {
            buffers.observed_icon_epoch = tick.icon_epoch;
            buffers.queued_icons.clear();
            sampler.reset_baselines();
        }
        let minimized = tick.window_open && ctx.windows.lock().unwrap_or_else(|e| e.into_inner())
            .keys().all(|hwnd| is_window_minimized(*hwnd));

        let wait_ms = if tick.window_open && !tick.paused && !minimized {
            run_visible_l1_tick(&ctx, &mut sampler, &mut buffers, &tick);
            u64::from(tick.sample_interval_ms.clamp(500, 5000))
        } else if tick.prefs.governor_enabled {
            run_background_governor_tick(&ctx, &mut sampler, &tick);
            GOVERNOR_BACKGROUND_INTERVAL_MS
        } else {
            MINIMIZED_POLL_INTERVAL_MS
        };

        if !wait_for_next_tick(&ctx.control, tick.refresh_seq, wait_ms) {
            break;
        }
    }
}

fn wait_until_active_or_shutdown(
    control: &(Mutex<ServiceControl>, Condvar),
    worker_gen: u64,
    idle_exit_timeout: Duration,
) -> Option<TickSnapshot> {
    let (lock, cv) = control;
    let mut ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut idle_deadline: Option<Instant> = None;
    loop {
        if ctrl.shutdown {
            if ctrl.active_worker_gen == Some(worker_gen) {
                ctrl.active_worker_gen = None;
            }
            return None;
        }
        if ctrl.prefs.governor_enabled || (ctrl.window_open && !ctrl.paused) {
            break;
        }
        if ctrl.window_open && ctrl.paused {
            idle_deadline = None;
            ctrl = cv.wait(ctrl).unwrap_or_else(|e| e.into_inner());
            continue;
        }
        let deadline = *idle_deadline.get_or_insert_with(|| Instant::now() + idle_exit_timeout);
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            if ctrl.active_worker_gen == Some(worker_gen) {
                ctrl.active_worker_gen = None;
            }
            return None;
        };
        let (next_ctrl, wait_res) = cv
            .wait_timeout(ctrl, remaining)
            .unwrap_or_else(|e| e.into_inner());
        ctrl = next_ctrl;
        if wait_res.timed_out()
            && !ctrl.shutdown
            && !ctrl.window_open
            && !ctrl.prefs.governor_enabled
        {
            if ctrl.active_worker_gen == Some(worker_gen) {
                ctrl.active_worker_gen = None;
            }
            return None;
        }
    }
    Some(TickSnapshot {
        window_open: ctrl.window_open,
        paused: ctrl.paused,
        include_processes: ctrl.prefs.governor_enabled
            || ctrl.active_tabs.is_empty()
            || ctrl.active_tabs.values().any(|tab| *tab != MonitorTab::Overview),
        include_ports: ctrl.active_tabs.values().any(|tab| *tab == MonitorTab::Ports),
        include_disk_health: ctrl
            .active_tabs
            .values()
            .any(|tab| matches!(*tab, MonitorTab::Overview | MonitorTab::Disk)),
        include_startup: ctrl.active_tabs.values().any(|tab| *tab == MonitorTab::Startup),
        include_services: ctrl.active_tabs.values().any(|tab| *tab == MonitorTab::Services),
        include_cpu_temp: ctrl
            .active_tabs
            .values()
            .any(|tab| matches!(*tab, MonitorTab::Overview | MonitorTab::Cpu)),
        sample_interval_ms: ctrl.sample_interval_ms,
        prefs: ctrl.prefs.clone(),
        refresh_seq: ctrl.refresh_seq,
        icon_epoch: ctrl.icon_epoch,
    })
}

fn wait_for_next_tick(
    control: &(Mutex<ServiceControl>, Condvar),
    observed_seq: u64,
    wait_ms: u64,
) -> bool {
    let (lock, cv) = control;
    let ctrl = lock.lock().unwrap_or_else(|e| e.into_inner());
    if ctrl.shutdown {
        return false;
    }
    if ctrl.refresh_seq != observed_seq {
        return true;
    }
    let (after, _) = cv
        .wait_timeout(ctrl, Duration::from_millis(wait_ms))
        .unwrap_or_else(|e| e.into_inner());
    !after.shutdown
}

fn run_visible_l1_tick(
    ctx: &WorkerShared,
    sampler: &mut SysmonSampler,
    buffers: &mut LoopBuffers,
    tick: &TickSnapshot,
) {
    let opts = SampleOptions {
        include_processes: tick.include_processes,
        include_static_meta: tick.include_processes,
        include_ports: tick.include_ports,
        include_gpu_disk: true,
        include_nvme_health: tick.include_disk_health && tick.prefs.show_nvme_health,
        include_cmdline: false,
        include_startup: tick.include_startup,
        include_services: tick.include_services,
        include_cpu_temp: tick.include_cpu_temp,
    };
    let snap = sampler.sample_l1(opts);
    push_ring_mbps(&mut buffers.disk_read_ring, snap.disk.read_bytes_per_sec);
    push_ring_mbps(&mut buffers.disk_write_ring, snap.disk.write_bytes_per_sec);

    let e_mask = Some(sampler.topology().e_core_mask).filter(|&m| m != 0);
    let gov_cfg = GovernorConfig::from_preferences(&tick.prefs, e_mask);
    let fg_pid = if gov_cfg.enabled {
        foreground_window_pid()
    } else {
        None
    };
    let gov_snap = {
        let mut gov = ctx.governor.lock().unwrap_or_else(|e| e.into_inner());
        let decisions = gov.evaluate(&snap, fg_pid, &gov_cfg);
        if gov_cfg.enabled && !gov_cfg.dry_run && !decisions.is_empty() {
            let _ = gov.apply_decisions(&decisions);
        }
        gov.state_snapshot(&gov_cfg)
    };

    let (power_sample, locale) = ctx
        .runtime
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(Weak::upgrade)
        .map_or((None, UiLocale::ZhCn), |rt| {
            (rt.last_battery_sample(), rt.locale())
        });

    let mapped_processes = if opts.include_processes {
        let suspended = {
            let mut set = ctx.suspended_pids.lock().unwrap_or_else(|e| e.into_inner());
            if set.is_empty() {
                HashSet::new()
            } else if set.len() <= 8 {
                set.retain(|pid| snap.processes.iter().any(|p| p.pid == *pid));
                set.clone()
            } else {
                let mut alive = HashSet::with_capacity(snap.processes.len());
                for p in &snap.processes {
                    alive.insert(p.pid);
                }
                set.retain(|pid| alive.contains(pid));
                set.clone()
            }
        };
        let procs = map_processes(&snap.processes, buffers.self_pid, &suspended);
        queue_missing_icons(ctx, buffers, &procs);
        Some(procs)
    } else {
        None
    };
    let mapped_ports = opts
        .include_ports
        .then(|| map_ports(&snap.network.ports, mapped_processes.as_deref().unwrap_or(&[])));
    let mapped_startup = opts
        .include_startup
        .then(|| map_startup_apps(&snap.startup_apps, locale));
    let mapped_services = opts
        .include_services
        .then(|| map_system_services(&snap.services));
    let metrics = map_system_metrics(
        &snap,
        buffers.is_elevated,
        tick.prefs.show_nvme_health,
        &buffers.disk_read_ring,
        &buffers.disk_write_ring,
        power_sample,
    );
    if opts.include_processes {
        *ctx.latest_processes
            .write()
            .unwrap_or_else(|e| e.into_inner()) = snap.processes;
    }
    let governor = map_governor_view(&tick.prefs, &gov_snap);

    let handles = ctx.windows.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for handle in handles.into_values() {
        let metrics = metrics.clone();
        let mapped_processes = mapped_processes.clone();
        let mapped_ports = mapped_ports.clone();
        let mapped_startup = mapped_startup.clone();
        let mapped_services = mapped_services.clone();
        let governor = governor.clone();
        handle.update(move |state, _| {
            state.metrics = metrics;
            if let Some(procs) = mapped_processes {
                state.processes = procs;
                state.prune_icons();
                state.sync_frozen_order();
            }
            if let Some(ports) = mapped_ports {
                state.ports = ports;
            }
            if let Some(startup) = mapped_startup {
                state.startup_apps = startup;
            }
            if let Some(services) = mapped_services {
                state.services = services;
            }
            state.governor = governor;
        });
    }
}

fn run_background_governor_tick(
    ctx: &WorkerShared,
    sampler: &mut SysmonSampler,
    tick: &TickSnapshot,
) {
    let opts = SampleOptions {
        include_processes: true,
        include_static_meta: false,
        include_ports: false,
        include_gpu_disk: false,
        include_nvme_health: false,
        include_cmdline: false,
        include_startup: false,
        include_services: false,
        include_cpu_temp: false,
    };
    let snap = sampler.sample_l1_with_network(opts, false);
    let e_mask = Some(sampler.topology().e_core_mask).filter(|&m| m != 0);
    let gov_cfg = GovernorConfig::from_preferences(&tick.prefs, e_mask);
    let fg_pid = foreground_window_pid();
    let mut gov = ctx.governor.lock().unwrap_or_else(|e| e.into_inner());
    let decisions = gov.evaluate(&snap, fg_pid, &gov_cfg);
    if !gov_cfg.dry_run && !decisions.is_empty() {
        let _ = gov.apply_decisions(&decisions);
    }
}

fn queue_missing_icons(
    ctx: &WorkerShared,
    buffers: &mut LoopBuffers,
    processes: &[shell_ui::monitor::MonitorProcessItem],
) {
    let tx_opt = ctx.icon_tx.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(tx) = tx_opt else {
        return;
    };
    if !buffers.queued_icons.is_empty() {
        let mut active: HashSet<&str> = HashSet::with_capacity(processes.len());
        for p in processes {
            if let Some(key) = p.icon_key.as_deref() {
                active.insert(key);
            }
        }
        buffers
            .queued_icons
            .retain(|k| active.contains(k.as_str()));
    }
    for proc_item in processes {
        let (Some(key), Some(exe)) = (&proc_item.icon_key, &proc_item.exe_path) else {
            continue;
        };
        if !buffers.queued_icons.contains(key.as_str()) {
            buffers.queued_icons.insert(key.clone());
            let _ = tx.send((key.clone(), exe.clone()));
        }
    }
}

fn run_icon_sta_loop(
    rx: mpsc::Receiver<(String, String)>,
    handle_arc: MonitorWindows,
) {
    let _com = ComGuard::init_sta();
    let disk_cache = DiskIconCache::open_default();
    let mut batch: Vec<(String, StraightIconRgba)> = Vec::with_capacity(ICON_BATCH_MAX);
    while let Ok(first) = rx.recv() {
        if let Some(icon) = load_process_icon_cached(&disk_cache, &first.1) {
            batch.push((first.0, icon));
        }
        while batch.len() < ICON_BATCH_MAX {
            match rx.recv_timeout(Duration::from_millis(ICON_BATCH_WAIT_MS)) {
                Ok((key, exe_path)) => {
                    if let Some(icon) = load_process_icon_cached(&disk_cache, &exe_path) {
                        batch.push((key, icon));
                    }
                }
                Err(_) => break,
            }
        }
        if !batch.is_empty() {
            flush_icon_batch(&handle_arc, &mut batch);
        }
    }
}

fn load_process_icon_cached(
    disk_cache: &Option<DiskIconCache>,
    exe_path: &str,
) -> Option<StraightIconRgba> {
    let path = Path::new(exe_path);
    let cache_key = IconCacheKey::for_path(path, PROCESS_ICON_PX, false);
    if let Some(cache) = disk_cache
        && let Some(hit) = cache.read_straight(cache_key)
        && hit.width > 0
        && hit.height > 0
    {
        return Some(hit);
    }
    let raw = extract_icon_from_path(path, PROCESS_ICON_PX).ok()?;
    let straight = StraightIconRgba::from_premultiplied(&raw);
    if straight.width == 0 || straight.height == 0 {
        return None;
    }
    if let Some(cache) = disk_cache {
        let _ = cache.write_straight(cache_key, &straight);
    }
    Some(straight)
}

fn flush_icon_batch(
    handle_arc: &MonitorWindows,
    batch: &mut Vec<(String, StraightIconRgba)>,
) {
    let items = std::mem::take(batch);
    let handles = handle_arc.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for handle in handles.into_values() {
        let items = items.clone();
        handle.update(move |state, _| {
            for (key, icon) in items {
                state.upsert_icon_rgba(key, icon.width, icon.height, icon.pixels);
            }
        });
    }
}

fn push_ring_mbps(ring: &mut VecDeque<f32>, bps: u64) {
    if ring.len() >= TELEMETRY_HISTORY_CAPACITY {
        ring.pop_front();
    }
    let mbps = (bps as f64 / (1024.0 * 1024.0)) as f32;
    ring.push_back(if mbps.is_finite() { mbps } else { 0.0 });
}

fn foreground_window_pid() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    (pid > 0).then_some(pid)
}

fn resolve_audit_export_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        let desktop = PathBuf::from(&profile).join("Desktop");
        if desktop.is_dir() {
            return desktop;
        }
        let docs = PathBuf::from(profile).join("Documents");
        if docs.is_dir() {
            return docs;
        }
    }
    std::env::temp_dir()
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;

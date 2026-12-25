//! Background telemetry sampler loop and dedicated STA executable-icon worker for
//! [`super::service::MonitorService`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

use nano_config::NanoMonitorPreferences;
use nano_i18n::UiLocale;
use shell_sysmon::{
    CpuTopology, GovernorConfig, ProcessRow, ResourceGovernor, SampleOptions, SysmonSampler,
    TELEMETRY_HISTORY_CAPACITY,
};
use shell_win32::{
    ComGuard, DiskIconCache, IconCacheKey, StraightIconRgba, extract_icon_from_path,
    is_window_minimized,
};

use crate::ui::{MonitorProcessItem, MonitorTab};

use super::bridge::{MonitorWindows, SysmonHostBridge};
use super::mapper::{
    map_governor_view, map_ports, map_processes, map_startup_apps, map_system_metrics,
    map_system_services,
};
use super::telemetry::{TelemetryBus, telemetry_snapshot_from_system};

pub(super) const GOVERNOR_BACKGROUND_INTERVAL_MS: u64 = 2_000;
pub(super) const MINIMIZED_POLL_INTERVAL_MS: u64 = 1_000;
pub(super) const TELEMETRY_IDLE_EXIT_TIMEOUT: Duration = Duration::from_secs(60);
const PROCESS_ICON_PX: u32 = 32;
const ICON_BATCH_MAX: usize = 16;
const ICON_BATCH_WAIT_MS: u64 = 35;

pub(super) type IconSenderSlot = Arc<Mutex<Option<mpsc::Sender<(String, String)>>>>;

pub(super) struct ServiceControl {
    pub(super) shutdown: bool,
    pub(super) active_worker_gen: Option<u64>,
    pub(super) next_worker_gen: u64,
    pub(super) window_open: bool,
    pub(super) paused: bool,
    pub(super) menubar_telemetry_enabled: bool,
    pub(super) active_tabs: HashMap<String, MonitorTab>,
    pub(super) sample_interval_ms: u32,
    pub(super) prefs: NanoMonitorPreferences,
    pub(super) refresh_seq: u64,
    pub(super) icon_epoch: u64,
}

#[derive(Clone)]
pub(super) struct TickSnapshot {
    pub(super) window_open: bool,
    pub(super) paused: bool,
    pub(super) menubar_telemetry_enabled: bool,
    pub(super) include_processes: bool,
    pub(super) include_ports: bool,
    pub(super) include_disk_health: bool,
    pub(super) include_startup: bool,
    pub(super) include_services: bool,
    pub(super) include_cpu_temp: bool,
    pub(super) sample_interval_ms: u32,
    pub(super) prefs: NanoMonitorPreferences,
    pub(super) refresh_seq: u64,
    pub(super) icon_epoch: u64,
}

pub(super) struct WorkerShared {
    pub(super) worker_gen: u64,
    pub(super) idle_exit_timeout: Duration,
    pub(super) control: Arc<(Mutex<ServiceControl>, Condvar)>,
    pub(super) windows: MonitorWindows,
    pub(super) bridge: Arc<Mutex<Option<Arc<dyn SysmonHostBridge>>>>,
    pub(super) telemetry_bus: Arc<TelemetryBus>,
    pub(super) topology: Arc<RwLock<CpuTopology>>,
    pub(super) latest_processes: Arc<RwLock<Vec<ProcessRow>>>,
    pub(super) suspended_pids: Arc<Mutex<HashSet<u32>>>,
    pub(super) governor: Arc<Mutex<ResourceGovernor>>,
    pub(super) icon_tx: IconSenderSlot,
}

pub(super) struct WorkerExitGuard {
    pub(super) control: Arc<(Mutex<ServiceControl>, Condvar)>,
    pub(super) worker_gen: u64,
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

pub(super) fn run_telemetry_loop(ctx: WorkerShared) {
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
        let minimized = tick.window_open
            && ctx
                .windows
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .keys()
                .all(|hwnd| is_window_minimized(*hwnd));

        let wait_ms = if tick.window_open && !tick.paused && !minimized {
            run_visible_l1_tick(&ctx, &mut sampler, &mut buffers, &tick);
            u64::from(tick.sample_interval_ms.clamp(500, 5000))
        } else if tick.prefs.governor_enabled {
            run_background_governor_tick(&ctx, &mut sampler, &tick);
            GOVERNOR_BACKGROUND_INTERVAL_MS
        } else if tick.menubar_telemetry_enabled {
            run_background_telemetry_tick(&ctx, &mut sampler);
            u64::from(tick.sample_interval_ms.clamp(1000, 5000))
        } else {
            MINIMIZED_POLL_INTERVAL_MS
        };

        if !wait_for_next_tick(&ctx.control, tick.refresh_seq, wait_ms) {
            break;
        }
    }
}

pub(super) fn wait_until_active_or_shutdown(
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
        if ctrl.prefs.governor_enabled
            || ctrl.menubar_telemetry_enabled
            || (ctrl.window_open && !ctrl.paused)
        {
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
            && !ctrl.menubar_telemetry_enabled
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
        menubar_telemetry_enabled: ctrl.menubar_telemetry_enabled,
        include_processes: ctrl.prefs.governor_enabled
            || ctrl.active_tabs.is_empty()
            || ctrl
                .active_tabs
                .values()
                .any(|tab| *tab != MonitorTab::Overview),
        include_ports: ctrl
            .active_tabs
            .values()
            .any(|tab| *tab == MonitorTab::Ports),
        include_disk_health: ctrl
            .active_tabs
            .values()
            .any(|tab| matches!(*tab, MonitorTab::Overview | MonitorTab::Disk)),
        include_startup: ctrl
            .active_tabs
            .values()
            .any(|tab| *tab == MonitorTab::Startup),
        include_services: ctrl
            .active_tabs
            .values()
            .any(|tab| *tab == MonitorTab::Services),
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

fn publish_snapshot(ctx: &WorkerShared, snap: &shell_sysmon::SystemSnapshot) {
    let published = ctx
        .telemetry_bus
        .publish(telemetry_snapshot_from_system(snap));
    if let Some(host) = ctx
        .bridge
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        host.on_telemetry_snapshot(&published);
    }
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
    publish_snapshot(ctx, &snap);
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
        .bridge
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .map_or((None, UiLocale::ZhCn), |host| {
            (host.last_power_sample(), host.locale())
        });

    let mapped_processes = if opts.include_processes {
        let suspended = retain_alive_suspended(&ctx.suspended_pids, &snap.processes);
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

fn retain_alive_suspended(
    suspended_pids: &Mutex<HashSet<u32>>,
    processes: &[ProcessRow],
) -> HashSet<u32> {
    let mut set = suspended_pids.lock().unwrap_or_else(|e| e.into_inner());
    if set.is_empty() {
        HashSet::new()
    } else if set.len() <= 8 {
        set.retain(|pid| processes.iter().any(|p| p.pid == *pid));
        set.clone()
    } else {
        let mut alive = HashSet::with_capacity(processes.len());
        for p in processes {
            alive.insert(p.pid);
        }
        set.retain(|pid| alive.contains(pid));
        set.clone()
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
    let snap = sampler.sample_l1_with_network(opts, tick.menubar_telemetry_enabled);
    if tick.menubar_telemetry_enabled {
        publish_snapshot(ctx, &snap);
    }
    let e_mask = Some(sampler.topology().e_core_mask).filter(|&m| m != 0);
    let gov_cfg = GovernorConfig::from_preferences(&tick.prefs, e_mask);
    let fg_pid = foreground_window_pid();
    let mut gov = ctx.governor.lock().unwrap_or_else(|e| e.into_inner());
    let decisions = gov.evaluate(&snap, fg_pid, &gov_cfg);
    if !gov_cfg.dry_run && !decisions.is_empty() {
        let _ = gov.apply_decisions(&decisions);
    }
}

fn run_background_telemetry_tick(ctx: &WorkerShared, sampler: &mut SysmonSampler) {
    let opts = SampleOptions {
        include_processes: false,
        include_static_meta: false,
        include_ports: false,
        include_gpu_disk: false,
        include_nvme_health: false,
        include_cmdline: false,
        include_startup: false,
        include_services: false,
        include_cpu_temp: false,
    };
    let snap = sampler.sample_l1_with_network(opts, true);
    publish_snapshot(ctx, &snap);
}

fn queue_missing_icons(
    ctx: &WorkerShared,
    buffers: &mut LoopBuffers,
    processes: &[MonitorProcessItem],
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
        buffers.queued_icons.retain(|k| active.contains(k.as_str()));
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

pub(super) fn run_icon_sta_loop(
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

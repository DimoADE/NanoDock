//! Main `T4` Stage Manager orchestrator thread (`MsgWaitForMultipleObjectsEx` `0.0% CPU` idle
//! loop), atomic `%APPDATA%\rune-mac-shell\stage_manager.json` persistence, and [`StageManagerHandle`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arc_swap::{ArcSwap, ArcSwapOption};
use nano_core::{AnimationSlot, RenderRuntimeSignals};
use crate::ui::{
    STAGE_SIDEBAR_MAX_VISIBLE_GROUPS, Spring1D, StageManagerConfig, StageManagerEngine,
    compute_physical_swapchain_size,
};
use shell_win32::dpi::ThreadDpiAwarenessGuard;
use shell_win32::query_system_reduce_motion;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage,
};

use super::bridge::{DefaultStageManagerHostBridge, StageManagerHostBridge};
use super::bus::{BusEvent, LockFreeShellBus, OverlayYieldSnapshot, SeamBarrierSnapshot};
use super::cloak::{ActiveFlightController, WindowCloakTable};
use super::drag_freeze::poll_external_drag_sample;
use super::drag_overlay::StageDragVisualState;
use super::filter::{enumerate_stage_windows, query_foreground_root_owner_hwnd};
use super::flight_ctrl::process_flight_arrivals;
use super::flight_wnd::StageFlightCanvasWindow;
use super::fullscreen_guard::{
    FullscreenGuardState, StageMinAnimateHolder, tick_liveness_and_fullscreen,
};
use super::icon_extractor::{DockIconLookupFn, IconArrayGpuCache, StaIconWorker};
use super::mouse_hook::MouseSeamHookGuard;
use super::overlay_scene::StageGpuShared;
use super::overlay_wnd::{OverlayHostSet, StageSidebarWindow};
use super::process_watch::ProcessExitWatcher;
use super::service_events::{
    apply_effects, handle_bus_event, process_wake_collapse_deadlines, prune_dead_windows,
    register_record_bookkeeping,
};
pub use super::service_interop::{decode_stage_config_json, encode_stage_config_json};
pub(super) use super::service_interop::{
    drain_pending_cloaks_after_frame0, load_config_from_disk, save_config_to_disk,
    teardown_orchestrator,
};
use super::service_render::{
    any_spring_active, render_all_monitors, sync_wgc_tiers, tick_springs,
};
use super::shm_watchdog::WatchdogShmGuard;
use super::sidebar_fan::MonitorSidebarAnimState;
use super::topology::{
    MonitorStageTopology, build_multi_monitor_topology, detect_rdp_or_remote_session,
    enumerate_monitor_geo_inputs,
};
use super::wgc_capture::WgcCapturePool;
use super::winevent_pump::WinEventPumpGuard;

pub type DismissPopoversFn = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
pub(crate) type TestWorkerRunnerFn =
    Arc<dyn Fn(StageManagerHandle, Arc<LockFreeShellBus>) + Send + Sync>;

struct LazyStageRuntime {
    generation: u64,
    active_bus: Option<Arc<LockFreeShellBus>>,
    worker: Option<JoinHandle<()>>,
    permanently_shutdown: bool,
    persist_to_disk: bool,
    #[cfg(test)]
    test_runner: Option<TestWorkerRunnerFn>,
}

struct SessionActiveGuard {
    handle: StageManagerHandle,
    bus: Arc<LockFreeShellBus>,
}

impl Drop for SessionActiveGuard {
    fn drop(&mut self) {
        if let Ok(mut rt) = self.handle.runtime.lock()
            && rt.active_bus.as_ref().is_some_and(|b| Arc::ptr_eq(b, &self.bus))
        {
            rt.active_bus = None;
            self.handle.active_bus.store(None);
        }
        self.handle.live_workers.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Lock-free runtime handle cloned across UI callbacks, hotkey listener, Dock click router, and safety teardown.
#[derive(Clone)]
pub struct StageManagerHandle {
    pub(super) active_bus: Arc<ArcSwapOption<LockFreeShellBus>>,
    pub(super) config: Arc<ArcSwap<StageManagerConfig>>,
    pub(super) own_hwnds: Arc<Mutex<HashSet<isize>>>,
    pub(super) sidebar_app_keys: Arc<ArcSwap<HashSet<(String, String)>>>,
    pub(super) active_app_keys: Arc<ArcSwap<HashSet<(String, String)>>>,
    pub(super) managed_hwnds: Arc<ArcSwap<HashSet<isize>>>,
    pub(super) minimized_fallback_hwnds: Arc<ArcSwap<HashSet<isize>>>,
    pub(super) hwnd_to_monitor: Arc<ArcSwap<HashMap<isize, (String, String)>>>,
    pub(super) shell_anchors: Arc<ArcSwap<Vec<isize>>>,
    pub(super) popover_exempt_hwnds: Arc<ArcSwap<Vec<isize>>>,
    pub(super) pending_join_active_stage: Arc<Mutex<HashMap<isize, Instant>>>,
    pub(super) popover_hwnd: Arc<AtomicIsize>,
    pub(super) desktop_widgets_hwnd: Arc<AtomicIsize>,
    pub(super) desktop_widgets_hwnds: Arc<ArcSwap<Vec<isize>>>,
    pub(super) reduce_motion_override: Arc<AtomicBool>,
    pub(super) overlay_yield: Arc<ArcSwap<OverlayYieldSnapshot>>,
    live_workers: Arc<AtomicUsize>,
    pub(super) bridge: Option<Arc<dyn StageManagerHostBridge>>,
    render_signals: Option<Arc<RenderRuntimeSignals>>,
    runtime: Arc<Mutex<LazyStageRuntime>>,
}

impl StageManagerHandle {
    #[inline]
    pub(super) fn post_if_active(&self, ev: BusEvent) {
        if let Some(bus) = self.active_bus.load().as_ref() {
            bus.post(ev);
        }
    }

    /// Returns the shared [`RenderRuntimeSignals`] attached via [`StageManagerHostBridge`], if any.
    #[inline]
    #[must_use]
    pub fn render_runtime_signals(&self) -> Option<Arc<RenderRuntimeSignals>> {
        self.render_signals.clone()
    }

    /// Publishes Stage Manager's active animation state into [`AnimationSlot::Stage`].
    #[inline]
    pub fn publish_stage_animating(&self, animating: bool) {
        if let Some(sig) = &self.render_signals {
            sig.set_slot_animating(AnimationSlot::Stage, animating);
        }
    }

    /// Returns `true` when [`RenderRuntimeSignals`] reports a bandwidth-constrained iGPU tier.
    #[inline]
    #[must_use]
    pub fn is_low_cost_igpu(&self) -> bool {
        self.render_signals
            .as_ref()
            .is_some_and(|sig| sig.is_low_cost_igpu())
    }

    #[cfg(test)]
    pub(crate) fn set_test_managed_hwnds(&self, hwnds: HashSet<isize>) {
        self.managed_hwnds.store(Arc::new(hwnds));
    }

    #[cfg(test)]
    pub(crate) fn set_test_minimized_fallback_hwnds(&self, hwnds: HashSet<isize>) {
        self.minimized_fallback_hwnds.store(Arc::new(hwnds));
    }

    /// Returns `true` when `hwnd` is currently tracked as a `MinimizedFallback` cloaked window.
    #[inline]
    #[must_use]
    pub(crate) fn is_minimized_fallback_hwnd(&self, hwnd: isize) -> bool {
        self.minimized_fallback_hwnds.load().contains(&hwnd)
    }

    fn spawn_worker_locked(&self, rt: &mut LazyStageRuntime) -> Result<(), String> {
        let new_bus = LockFreeShellBus::new().map_err(|e| format!("LockFreeShellBus::new: {e}"))?;
        rt.generation = rt.generation.wrapping_add(1);
        rt.active_bus = Some(Arc::clone(&new_bus));
        self.active_bus.store(Some(Arc::clone(&new_bus)));
        new_bus.set_stage_enabled(true);
        new_bus.set_reduce_motion_override(self.reduce_motion_override.load(Ordering::Acquire));
        new_bus.set_screenshot_yielded(self.overlay_yield.load().screenshot_yielded);

        let prev_slot = Arc::new(Mutex::new(rt.worker.take()));
        let prev_slot_child = Arc::clone(&prev_slot);
        let t4_handle = self.clone();
        let t4_bus = Arc::clone(&new_bus);
        #[cfg(test)]
        let test_runner = rt.test_runner.clone();

        self.live_workers.fetch_add(1, Ordering::AcqRel);
        let spawn_res = thread::Builder::new()
            .name("stage-dcomp-t4".into())
            .spawn(move || {
                let _session_guard = SessionActiveGuard {
                    handle: t4_handle.clone(),
                    bus: Arc::clone(&t4_bus),
                };
                if let Some(prev_handle) = prev_slot_child.lock().ok().and_then(|mut g| g.take()) {
                    let _ = prev_handle.join();
                }
                if t4_bus.is_shutdown() {
                    return;
                }
                #[cfg(test)]
                if let Some(runner) = test_runner {
                    runner(t4_handle, t4_bus);
                    return;
                }
                run_t4_orchestrator(t4_handle, t4_bus);
            });
        match spawn_res {
            Ok(join) => {
                rt.worker = Some(join);
                Ok(())
            }
            Err(err) => {
                self.live_workers.fetch_sub(1, Ordering::AcqRel);
                rt.worker = prev_slot.lock().ok().and_then(|mut g| g.take());
                rt.active_bus = None;
                self.active_bus.store(None);
                Err(format!("spawn stage-dcomp-t4: {err}"))
            }
        }
    }

    fn apply_config_locked(&self, rt: &mut LazyStageRuntime, cfg: &StageManagerConfig) {
        self.config.store(Arc::new(cfg.clone()));
        if rt.permanently_shutdown {
            return;
        }
        if cfg.enabled {
            if let Some(bus) = rt.active_bus.as_ref() {
                bus.set_stage_enabled(true);
                bus.post(BusEvent::ConfigUpdated(cfg.clone()));
            } else {
                let _ = self.spawn_worker_locked(rt);
            }
        } else if let Some(old_bus) = rt.active_bus.take() {
            self.active_bus.store(None);
            old_bus.set_stage_enabled(false);
            old_bus.request_shutdown();
        }
    }

    pub fn current_config(&self) -> StageManagerConfig {
        StageManagerConfig::clone(&self.config.load())
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.config.load().enabled
    }

    /// Returns `true` when the lazy `T4` orchestrator worker is currently running or draining.
    #[inline]
    pub fn is_worker_active(&self) -> bool {
        self.active_bus.load().is_some() || self.live_workers.load(Ordering::Acquire) > 0
    }

    pub fn update_config(&self, cfg: StageManagerConfig) {
        let persist = if let Ok(mut rt) = self.runtime.lock() {
            self.apply_config_locked(&mut rt, &cfg);
            rt.persist_to_disk
        } else {
            false
        };
        if !cfg.enabled {
            let _ = crate::preview::release_preview_device_now();
        }
        if persist {
            save_config_to_disk(&cfg);
        }
        if let Some(bridge) = &self.bridge {
            bridge.on_config_changed(&cfg);
        }
    }

    pub fn toggle_enabled(&self) -> StageManagerConfig {
        let (cfg, persist) = if let Ok(mut rt) = self.runtime.lock() {
            let mut cfg = self.current_config();
            cfg.enabled = !cfg.enabled;
            self.apply_config_locked(&mut rt, &cfg);
            (cfg, rt.persist_to_disk)
        } else {
            (self.current_config(), false)
        };
        if !cfg.enabled {
            let _ = crate::preview::release_preview_device_now();
        }
        if persist {
            save_config_to_disk(&cfg);
        }
        if let Some(bridge) = &self.bridge {
            bridge.on_config_changed(&cfg);
        }
        cfg
    }

    pub fn on_dock_app_click(&self, monitor: &str, app_key: &str, alt_held: bool) {
        self.post_if_active(BusEvent::DockAppClick {
            monitor: monitor.to_string(),
            app_key: app_key.to_string(),
            alt_held,
        });
    }

    pub fn eject_or_stash_active_app(&self, monitor: &str, app_key: &str) {
        self.post_if_active(BusEvent::DockStashActiveApp {
            monitor: monitor.to_string(),
            app_key: app_key.to_string(),
        });
    }

    /// Feeds a pre-minimize BGRA frame captured on `HTMINBUTTON` press so the minimize-to-stage
    /// flight animates with an up-to-date window image instead of a blank or stale frame.
    pub fn supply_pre_minimize_snapshot(&self, hwnd: isize, bgra: Vec<u8>, width: u32, height: u32) {
        if hwnd != 0 && width > 0 && height > 0 && !bgra.is_empty() {
            self.post_if_active(BusEvent::PreMinimizeSnapshot {
                hwnd,
                bgra,
                width,
                height,
            });
        }
    }

    pub fn notify_display_changed(&self) {
        self.post_if_active(BusEvent::DisplayTopologyChanged);
    }

    pub fn notify_hotkey_toggle(&self) {
        let _ = self.toggle_enabled();
    }

    pub fn register_own_hwnd(&self, hwnd: isize) {
        if hwnd != 0
            && let Ok(mut set) = self.own_hwnds.lock()
        {
            set.insert(hwnd);
        }
    }

    pub fn unregister_own_hwnd(&self, hwnd: isize) {
        if hwnd != 0
            && let Ok(mut set) = self.own_hwnds.lock()
        {
            set.remove(&hwnd);
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.permanently_shutdown = true;
            if let Some(bus) = rt.active_bus.take() {
                self.active_bus.store(None);
                bus.set_stage_enabled(false);
                bus.request_shutdown();
            }
        }
        let _ = crate::preview::release_preview_device_now();
    }

    #[inline]
    pub(super) fn should_persist_config(&self) -> bool {
        self.runtime.lock().is_ok_and(|rt| rt.persist_to_disk)
    }

    #[inline]
    pub(crate) fn reduce_motion_override(&self) -> bool {
        self.reduce_motion_override.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn bridge_reduce_motion_enabled(&self) -> Option<bool> {
        self.bridge
            .as_ref()
            .map(|b| b.is_reduce_motion_enabled())
    }

    #[inline]
    pub(crate) fn overlay_yield_snapshot(&self) -> OverlayYieldSnapshot {
        OverlayYieldSnapshot::clone(&self.overlay_yield.load())
    }

    #[inline]
    pub(super) fn shell_anchors(&self) -> Arc<Vec<isize>> {
        self.shell_anchors.load_full()
    }

    #[inline]
    pub(super) fn popover_hwnd(&self) -> isize {
        self.popover_hwnd.load(Ordering::Acquire)
    }
}

/// Owns the lazily-started Stage Manager `T1..T4` worker architecture and joins `T4` on drop.
pub struct StageManagerService {
    handle: StageManagerHandle,
}

impl StageManagerService {
    pub fn start(
        initial_own_hwnds: Vec<isize>,
        dock_icon_lookup: Option<DockIconLookupFn>,
        dismiss_popovers: Option<DismissPopoversFn>,
    ) -> Result<Self, String> {
        let bridge: Arc<dyn StageManagerHostBridge> = Arc::new(
            DefaultStageManagerHostBridge::new(initial_own_hwnds, dock_icon_lookup, dismiss_popovers),
        );
        Self::start_with_bridge(bridge)
    }

    /// Starts Stage Manager backed by an injected [`StageManagerHostBridge`], loading persisted
    /// `%APPDATA%\rune-mac-shell\stage_manager.json` and syncing initial anchors & reduce-motion.
    pub fn start_with_bridge(bridge: Arc<dyn StageManagerHostBridge>) -> Result<Self, String> {
        Self::start_internal(
            load_config_from_disk(),
            Some(bridge),
            true,
            #[cfg(test)]
            None,
        )
    }

    /// Starts Stage Manager with an explicit in-memory [`StageManagerConfig`] without disk I/O
    /// (suitable for headless runs, embedded hosts, and deterministic integration tests).
    pub fn start_in_memory(
        initial_cfg: StageManagerConfig,
        bridge: Option<Arc<dyn StageManagerHostBridge>>,
    ) -> Result<Self, String> {
        Self::start_internal(
            initial_cfg,
            bridge,
            false,
            #[cfg(test)]
            None,
        )
    }

    #[cfg(test)]
    pub(crate) fn start_with_test_runner(
        initial_cfg: StageManagerConfig,
        bridge: Option<Arc<dyn StageManagerHostBridge>>,
        runner: Option<TestWorkerRunnerFn>,
    ) -> Result<Self, String> {
        Self::start_internal(initial_cfg, bridge, false, runner)
    }

    fn start_internal(
        initial_cfg: StageManagerConfig,
        bridge: Option<Arc<dyn StageManagerHostBridge>>,
        persist_to_disk: bool,
        #[cfg(test)] test_runner: Option<TestWorkerRunnerFn>,
    ) -> Result<Self, String> {
        let initial_enabled = initial_cfg.enabled;
        let initial_own_hwnds = bridge
            .as_ref()
            .map(|b| b.initial_own_hwnds())
            .unwrap_or_default();
        let own_set: HashSet<isize> = initial_own_hwnds.into_iter().filter(|&h| h != 0).collect();
        let render_signals = bridge.as_ref().and_then(|b| b.render_runtime_signals());
        let initial_reduce_motion = bridge
            .as_ref()
            .is_some_and(|b| b.is_reduce_motion_enabled());
        let avoidance = bridge.as_ref().and_then(|b| b.shell_overlay_avoidance());

        let runtime = Arc::new(Mutex::new(LazyStageRuntime {
            generation: 0,
            active_bus: None,
            worker: None,
            permanently_shutdown: false,
            persist_to_disk,
            #[cfg(test)]
            test_runner,
        }));
        let handle = StageManagerHandle {
            active_bus: Arc::new(ArcSwapOption::empty()),
            config: Arc::new(ArcSwap::from_pointee(initial_cfg)),
            own_hwnds: Arc::new(Mutex::new(own_set)),
            sidebar_app_keys: Arc::new(ArcSwap::from_pointee(HashSet::new())),
            active_app_keys: Arc::new(ArcSwap::from_pointee(HashSet::new())),
            managed_hwnds: Arc::new(ArcSwap::from_pointee(HashSet::new())),
            minimized_fallback_hwnds: Arc::new(ArcSwap::from_pointee(HashSet::new())),
            hwnd_to_monitor: Arc::new(ArcSwap::from_pointee(HashMap::new())),
            shell_anchors: Arc::new(ArcSwap::from_pointee(Vec::new())),
            popover_exempt_hwnds: Arc::new(ArcSwap::from_pointee(Vec::new())),
            pending_join_active_stage: Arc::new(Mutex::new(HashMap::new())),
            popover_hwnd: Arc::new(AtomicIsize::new(0)),
            desktop_widgets_hwnd: Arc::new(AtomicIsize::new(0)),
            desktop_widgets_hwnds: Arc::new(ArcSwap::from_pointee(Vec::new())),
            reduce_motion_override: Arc::new(AtomicBool::new(initial_reduce_motion)),
            overlay_yield: Arc::new(ArcSwap::from_pointee(OverlayYieldSnapshot::default())),
            live_workers: Arc::new(AtomicUsize::new(0)),
            bridge,
            render_signals,
            runtime,
        };
        if let Some(snap) = avoidance {
            handle.set_shell_overlay_anchors(snap.overlay_anchors, snap.popover_hwnd);
            handle.set_popover_dismiss_exempt_hwnds(snap.popover_exempt_hwnds);
            handle.set_desktop_widgets_hwnds(snap.desktop_widgets_hwnds);
        }
        if initial_enabled {
            let mut rt = handle
                .runtime
                .lock()
                .map_err(|_| "StageManager runtime lock poisoned".to_string())?;
            handle.spawn_worker_locked(&mut rt)?;
        }
        Ok(Self { handle })
    }

    #[inline]
    pub fn handle(&self) -> StageManagerHandle {
        self.handle.clone()
    }

    /// Returns `true` when the lazy `T4` orchestrator worker is currently running or draining.
    #[inline]
    pub fn is_worker_active(&self) -> bool {
        self.handle.is_worker_active()
    }
}

impl Drop for StageManagerService {
    fn drop(&mut self) {
        self.handle.shutdown();
        let worker = self
            .handle
            .runtime
            .lock()
            .ok()
            .and_then(|mut rt| rt.worker.take());
        if let Some(join_handle) = worker {
            let _ = join_handle.join();
        }
    }
}

pub(super) struct OrchestratorState {
    pub(super) handle: StageManagerHandle,
    pub(super) bus: Arc<LockFreeShellBus>,
    pub(super) gpu: StageGpuShared,
    pub(super) icons: IconArrayGpuCache,
    pub(super) wgc: WgcCapturePool,
    pub(super) thumb_backfill: super::thumb_fallback::MinimizedThumbBackfill,
    pub(super) overlays: OverlayHostSet,
    pub(super) cloaks: WindowCloakTable,
    pub(super) flights: ActiveFlightController,
    pub(super) engine: StageManagerEngine,
    pub(super) topo: Vec<MonitorStageTopology>,
    pub(super) is_rdp: bool,
    pub(super) hovered_slot: HashMap<String, Option<usize>>,
    pub(super) hover_springs: HashMap<String, [Spring1D; STAGE_SIDEBAR_MAX_VISIBLE_GROUPS]>,
    pub(super) slot_y_springs: HashMap<String, [Option<Spring1D>; STAGE_SIDEBAR_MAX_VISIBLE_GROUPS]>,
    pub(super) slide_springs: HashMap<String, Spring1D>,
    pub(super) anim_states: HashMap<String, MonitorSidebarAnimState>,
    pub(super) rdp_peek_revealed: HashMap<String, bool>,
    pub(super) wake_expanded: HashMap<String, bool>,
    pub(super) wake_collapse_deadline: HashMap<String, Instant>,
    pub(super) pending_cloak_after_frame0: Vec<(String, Vec<isize>, Instant)>,
    pub(super) pending_external_restore_verify: HashMap<isize, (Instant, bool)>,
    pub(super) drag_visuals: StageDragVisualState,
    pub(super) last_drag_sample_at: Option<Instant>,
    pub(super) wgc_resume_after: Option<Instant>,
    pub(super) pending_post_drag_wgc_hwnd: Option<isize>,
    pub(super) post_drag_cloak_grace: HashMap<isize, Instant>,
    pub(super) proc_watch: ProcessExitWatcher,
    pub(super) saved_desk_rect_px: HashMap<isize, (i32, i32, i32, i32)>,
    pub(super) last_liveness_sweep_at: Instant,
    pub(super) last_device_recovery_at: Option<Instant>,
    pub(super) frame_interval: Duration,
    pub(super) dismiss_popovers: Option<DismissPopoversFn>,
    pub(super) dirty_monitors: HashSet<String>,
    pub(super) screenshot_yielded: bool,
    pub(super) screenshot_non_topmost_target: Option<isize>,
    pub(super) fullscreen_monitor_rects: Vec<(i32, i32, i32, i32)>,
    pub(super) fs_guard: FullscreenGuardState,
    pub(super) min_animate: StageMinAnimateHolder,
    pub(super) wal: Option<WatchdogShmGuard>,
    pub(super) _icon_worker: StaIconWorker,
    pub(super) _winevent_guard: WinEventPumpGuard,
    pub(super) mouse_hook: MouseSeamHookGuard,
}

impl OrchestratorState {
    #[inline]
    pub(super) fn mark_monitor_dirty(&mut self, monitor: &str) {
        if !monitor.is_empty() {
            self.dirty_monitors.insert(monitor.to_string());
        }
    }

    pub(super) fn mark_all_monitors_dirty(&mut self) {
        for m in &self.topo {
            self.dirty_monitors.insert(m.device.clone());
        }
    }

    #[inline]
    pub(super) fn effective_reduce_motion(&self) -> bool {
        self.handle.reduce_motion_override() || query_system_reduce_motion()
    }
}

fn run_t4_orchestrator(handle: StageManagerHandle, bus: Arc<LockFreeShellBus>) {
    let _dpi_guard = ThreadDpiAwarenessGuard::enter_per_monitor_v2();
    let Ok(gpu) = StageGpuShared::new_with_bridge(handle.bridge.as_deref()) else {
        return;
    };
    let Ok(icons) = IconArrayGpuCache::new(&gpu) else {
        return;
    };
    if bus.is_shutdown() {
        return;
    }

    let dock_icon_lookup: Option<DockIconLookupFn> = handle.bridge.as_ref().map(|b| {
        let bridge = Arc::clone(b);
        Arc::new(move |hwnd: isize, app_key: &str| bridge.lookup_dock_icon_rgba(hwnd, app_key))
            as DockIconLookupFn
    });
    let dismiss_popovers: Option<DismissPopoversFn> = handle.bridge.as_ref().map(|b| {
        let bridge = Arc::clone(b);
        Arc::new(move || bridge.dismiss_popovers()) as DismissPopoversFn
    });

    let wal = WatchdogShmGuard::create_and_spawn().ok();
    let icon_worker = StaIconWorker::spawn(Arc::clone(&bus), dock_icon_lookup);
    let winevent_guard = WinEventPumpGuard::start(Arc::clone(&bus));
    let mouse_hook = MouseSeamHookGuard::start(Arc::clone(&bus));
    let initial_cfg = handle.current_config();
    let yield_snap = handle.overlay_yield_snapshot();

    bus.set_stage_enabled(initial_cfg.enabled);
    bus.set_reduce_motion_override(handle.reduce_motion_override());
    bus.set_screenshot_yielded(yield_snap.screenshot_yielded);
    let mut wgc = WgcCapturePool::new(Arc::clone(&bus));
    wgc.set_thumbnails_enabled(initial_cfg.show_thumbnails);
    let mut st = OrchestratorState {
        wgc,
        thumb_backfill: super::thumb_fallback::MinimizedThumbBackfill::default(),
        gpu,
        icons,
        overlays: OverlayHostSet::new(),
        cloaks: WindowCloakTable::default(),
        flights: ActiveFlightController::default(),
        engine: StageManagerEngine::new(initial_cfg.clone()),
        topo: Vec::new(),
        is_rdp: detect_rdp_or_remote_session(),
        hovered_slot: HashMap::new(),
        hover_springs: HashMap::new(),
        slot_y_springs: HashMap::new(),
        slide_springs: HashMap::new(),
        anim_states: HashMap::new(),
        rdp_peek_revealed: HashMap::new(),
        wake_expanded: HashMap::new(),
        wake_collapse_deadline: HashMap::new(),
        pending_cloak_after_frame0: Vec::new(),
        pending_external_restore_verify: HashMap::new(),
        drag_visuals: StageDragVisualState::default(),
        last_drag_sample_at: None,
        wgc_resume_after: None,
        pending_post_drag_wgc_hwnd: None,
        post_drag_cloak_grace: HashMap::new(),
        proc_watch: ProcessExitWatcher::default(),
        saved_desk_rect_px: HashMap::new(),
        last_liveness_sweep_at: Instant::now(),
        last_device_recovery_at: None,
        frame_interval: super::overlay_scene::query_dwm_frame_interval(),
        dismiss_popovers,
        dirty_monitors: HashSet::new(),
        screenshot_yielded: yield_snap.screenshot_yielded,
        screenshot_non_topmost_target: yield_snap.non_topmost_target_hwnd,
        fullscreen_monitor_rects: yield_snap.fullscreen_monitor_rects,
        fs_guard: FullscreenGuardState::default(),
        min_animate: StageMinAnimateHolder::default(),
        wal,
        _icon_worker: icon_worker,
        _winevent_guard: winevent_guard,
        mouse_hook,
        bus,
        handle,
    };

    if !st.bus.is_shutdown() && st.engine.config.enabled {
        let reduce_motion = st.effective_reduce_motion();
        st.min_animate.sync(true, reduce_motion);
        rebuild_topology_and_hosts(&mut st);
        if st.screenshot_yielded {
            st.overlays
                .demote_all_below_screenshot(st.screenshot_non_topmost_target);
        }
        sync_all_windows_initial(&mut st);
        let eff = st.engine.enable_all();
        apply_effects(&mut st, eff);

        run_t4_event_loop(&mut st);
    }

    teardown_orchestrator(&mut st);
}

fn run_t4_event_loop(st: &mut OrchestratorState) {
    let mut last_tick = Instant::now();
    let mut last_present_at = last_tick;
    let mut was_animating = false;
    loop {
        let now_wait = Instant::now();
        let in_move_size = st.drag_visuals.external.is_some();
        let titlebar_drag = st
            .drag_visuals
            .external
            .as_ref()
            .is_some_and(|e| e.intent == super::drag_overlay::DragIntent::TitlebarMove);
        let animating_before = st.flights.is_animating()
            || any_spring_active(st)
            || !st.pending_cloak_after_frame0.is_empty();
        let timeout_ms = if titlebar_drag {
            32
        } else if in_move_size {
            INFINITE
        } else if animating_before {
            super::service_interop::remaining_frame_wait_ms(
                last_present_at,
                st.frame_interval,
                now_wait,
            )
        } else {
            super::service_interop::compute_idle_wait_timeout_ms(st, now_wait)
        };
        let wake_handles = [st.bus.wake_handle()];
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(
                Some(&wake_handles),
                timeout_ms,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
        pump_t4_thread_messages();
        if st.bus.is_shutdown() {
            break;
        }

        let mut should_break = false;
        let mut pruned_this_batch = false;
        while let Some(ev) = st.bus.try_pop_event() {
            if !pruned_this_batch {
                if st.drag_visuals.external.is_none() {
                    prune_dead_windows(st);
                }
                pruned_this_batch = true;
            }
            if matches!(ev, BusEvent::Shutdown) {
                should_break = true;
                break;
            }
            handle_bus_event(st, ev);
        }
        if should_break || st.bus.is_shutdown() || !st.engine.config.enabled {
            break;
        }

        let now = Instant::now();
        let in_move_size_now = st.drag_visuals.external.is_some();
        tick_liveness_and_fullscreen(st, now, in_move_size_now);
        // Re-evaluate animation state AFTER consuming all BusEvents so idle-to-flight takeoff
        // uses a clean initial `dt` instead of jumping across an idle sleep interval.
        let animating_now = st.flights.is_animating()
            || any_spring_active(st)
            || !st.pending_cloak_after_frame0.is_empty();
        let dt = super::service_interop::compute_animation_dt(
            was_animating,
            animating_now,
            now,
            last_tick,
        );
        last_tick = now;
        if !animating_now
            && !in_move_size_now
            && st
                .overlays
                .shrink_idle_flights(&st.gpu, now, st.handle.is_low_cost_igpu())
            && st.gpu.is_device_lost()
        {
            let _ = super::service_interop::recover_from_device_lost(st);
        }

        drain_pending_cloaks_after_frame0(st, now);
        if st
            .drag_visuals
            .external
            .as_ref()
            .is_some_and(|e| e.intent == super::drag_overlay::DragIntent::TitlebarMove)
            && st
                .last_drag_sample_at
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(32))
        {
            st.last_drag_sample_at = Some(now);
            poll_external_drag_sample(st);
        }

        process_wake_collapse_deadlines(st, now);
        if !in_move_size_now {
            super::service_sidebar_input::reconcile_stale_sidebar_hover(st);
        }
        if !in_move_size_now && st.wgc_resume_after.is_some_and(|dl| now >= dl) {
            st.wgc_resume_after = None;
            let refresh_hwnd = st.pending_post_drag_wgc_hwnd.take();
            st.wgc.resume_after_drag(refresh_hwnd);
        }
        if st.engine.config.enabled && !in_move_size_now && st.wgc_resume_after.is_none() {
            sync_wgc_tiers(st, now);
            let updated_hwnds = st.wgc.drain_dirty_slots(&st.gpu, now);
            if st.gpu.is_device_lost() {
                let _ = super::service_interop::recover_from_device_lost(st);
            } else {
                for h in updated_hwnds {
                    if let Some(mon) = st.engine.windows.get(&h).map(|r| r.monitor_device.clone())
                        && st.overlays.sidebars.get(&mon).is_some_and(|s| s.is_visible_expanded())
                    {
                        st.mark_monitor_dirty(&mon);
                    }
                }
            }
        }

        let reduce_motion = st.effective_reduce_motion();
        st.min_animate.sync(st.engine.config.enabled, reduce_motion);
        let tick_out = st.flights.tick(dt, reduce_motion, &st.wgc, now);
        process_flight_arrivals(st, tick_out, now);

        for mon in tick_springs(st, dt, reduce_motion) {
            st.mark_monitor_dirty(&mon);
        }
        let flight_mons: Vec<String> = st.flights.flights.iter().map(|fw| fw.monitor.clone()).collect();
        for mon in flight_mons { st.mark_monitor_dirty(&mon); }
        if !in_move_size_now {
            let visible_flights: Vec<String> = st.overlays.flights.iter()
                .filter(|&(_, win)| win.is_visible()).map(|(mon, _)| mon.clone()).collect();
            for mon in visible_flights { st.mark_monitor_dirty(&mon); }
        }

        let presented = if !st.dirty_monitors.is_empty() {
            render_all_monitors(st)
        } else {
            false
        };
        let animating_after = st.flights.is_animating()
            || any_spring_active(st)
            || !st.pending_cloak_after_frame0.is_empty();
        if animating_after != was_animating {
            st.handle.publish_stage_animating(animating_after);
        }
        was_animating = animating_after;
        if presented {
            if animating_after {
                super::overlay_scene::pace_animation_vblank(st.is_rdp);
            }
            last_present_at = Instant::now();
        }
    }
}

fn pump_t4_thread_messages() {
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}

pub(super) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(super) fn snapshot_own_hwnds(st: &OrchestratorState) -> HashSet<isize> {
    let mut set = st
        .handle
        .own_hwnds
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    st.overlays.collect_own_hwnds(&mut set);
    set
}

pub(super) fn sync_all_windows_initial(st: &mut OrchestratorState) {
    let own = snapshot_own_hwnds(st);
    let cloaked_set: HashSet<isize> = st.cloaks.cloaked_hwnds().into_iter().collect();
    let fg_hwnd = query_foreground_root_owner_hwnd();
    let records = enumerate_stage_windows(&own, &cloaked_set);
    for rec in &records {
        register_record_bookkeeping(st, rec);
    }
    st.engine.seed_initial_windows(records, fg_hwnd);
}

pub(super) fn rebuild_topology_and_hosts(st: &mut OrchestratorState) {
    st.frame_interval = super::overlay_scene::query_dwm_frame_interval();
    st.topo = build_multi_monitor_topology(
        &enumerate_monitor_geo_inputs(),
        st.engine.config.force_left_on_all_monitors,
    );
    let active_names: Vec<String> = st.topo.iter().map(|m| m.device.clone()).collect();
    st.overlays.retain_monitors(&active_names);
    for m in &st.topo {
        let preset = st.engine.config.spring_preset;
        st.hover_springs.entry(m.device.clone()).or_insert_with(|| {
            std::array::from_fn(|_| Spring1D::hover_for_preset(0.0, preset))
        });
        st.anim_states
            .entry(m.device.clone())
            .or_insert_with(|| MonitorSidebarAnimState::new(preset));
        st.slide_springs
            .entry(m.device.clone())
            .or_insert_with(|| Spring1D::sidebar_slide(1.0));
        if !st.overlays.sidebars.contains_key(&m.device)
            && let Ok(sidebar) = StageSidebarWindow::new(
                &st.gpu,
                m.device.clone(),
                (m.monitor_rect_phys.0, m.monitor_rect_phys.1),
                m.scale,
                Arc::clone(&st.bus),
            )
        {
            st.overlays.sidebars.insert(m.device.clone(), sidebar);
        }
        if !st.overlays.flights.contains_key(&m.device) {
            let size_phys = compute_physical_swapchain_size(
                m.monitor_rect_dip.width(),
                m.monitor_rect_dip.height(),
                m.scale,
            );
            if let Ok(flight) = StageFlightCanvasWindow::new(
                &st.gpu,
                (m.monitor_rect_phys.0, m.monitor_rect_phys.1),
                size_phys,
            ) {
                st.overlays.flights.insert(m.device.clone(), flight);
            }
        }
    }
    st.mark_all_monitors_dirty();
    publish_seams_to_bus(st);
}

pub(super) fn publish_seams_to_bus(st: &OrchestratorState) {
    let barriers = st.topo.iter().filter_map(|m| m.barrier).collect::<Vec<_>>();
    let want_hook = st.engine.config.enabled
        && (!barriers.is_empty() || st.engine.config.click_wallpaper_to_reveal_desktop);
    st.bus.publish_seams(SeamBarrierSnapshot {
        enabled: st.engine.config.enabled,
        is_rdp_session: st.is_rdp,
        is_elevated_drag_exempt: false,
        barriers,
    });
    st.mouse_hook
        .sync_requirements(want_hook, st.engine.config.click_wallpaper_to_reveal_desktop);
}

#[cfg(test)]
#[path = "service_lazy_tests.rs"]
mod lazy_tests;

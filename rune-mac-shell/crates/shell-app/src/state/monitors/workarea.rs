//! Per-monitor work-area enforcement, dynamic usable desktop rect calculation, and
//! asynchronous one-shot topology work-area setup runner.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use shell_ui::MaximizedDockPolicy;
use shell_win32::{
    DisplayDescriptor, MonitorWindowMode, ScreenRectPx,
    usable_desktop_rect as win32_usable_desktop_rect,
    usable_desktop_rect_for_monitor as win32_usable_desktop_rect_for_monitor,
};
use windows::Win32::Foundation::RECT;

use crate::layout::{dock_resting_reserve_px_for_pill_height, menubar_height_px_for_scale};
use crate::state::runtime::ShellRuntime;

pub(in crate::state) type WorkAreaTopologySig = Vec<(isize, (i32, i32, i32, i32), u32, isize)>;

enum WorkareaPassControl {
    Continue,
    Break,
    AbortThread,
}

fn run_workarea_setup_pass<R>(
    rt: &ShellRuntime,
    stop_flag: &Option<Arc<AtomicBool>>,
    runner: &R,
) -> WorkareaPassControl
where
    R: Fn(
        u64,
        &[(isize, isize)],
        u32,
        bool,
        Option<&AtomicBool>,
    ) -> shell_win32::SetupMonitorWorkAreasReport,
{
    let eff_stop = stop_flag
        .clone()
        .or_else(|| rt.workarea_stop_flag())
        .unwrap_or_else(|| Arc::clone(&rt.shell_quitting));
    if rt.shell_quitting.load(Ordering::Acquire) || eff_stop.load(Ordering::Acquire) {
        return WorkareaPassControl::AbortThread;
    }
    let Some((cur_sig, mb_hwnds)) = rt.complete_workarea_topology_snapshot() else {
        return WorkareaPassControl::Break;
    };
    let prev_sig_opt = {
        let mut guard = rt
            .workarea_state
            .last_applied_workarea_sig
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.as_ref() == Some(&cur_sig) {
            return WorkareaPassControl::Continue;
        }
        guard.replace(cur_sig.clone())
    };
    let epoch = rt
        .workarea_state
        .workarea_topology_epoch
        .fetch_add(1, Ordering::AcqRel)
        + 1;
    let hide_trays = rt
        .workarea_state
        .hide_native_taskbars
        .load(Ordering::Acquire);
    let rep = runner(
        epoch,
        &mb_hwnds,
        shell_win32::DEFAULT_MENUBAR_HEIGHT_DIP,
        hide_trays,
        Some(eff_stop.as_ref()),
    );
    if rep.aborted {
        let mut guard = rt
            .workarea_state
            .last_applied_workarea_sig
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.as_ref() == Some(&cur_sig) {
            *guard = prev_sig_opt;
        }
    }
    shell_win32::log_info(format!(
        "setup_monitor_workareas_once epoch={} aborted={} appbars={} fallback_spi={} zoomed_aligned={} floating_aligned={}",
        rep.topology_epoch,
        rep.aborted,
        rep.registered_appbars,
        rep.fallback_spi_monitors,
        rep.realigned_zoomed_windows,
        rep.realigned_floating_windows
    ));
    if !rep.aborted {
        // Trigger a single clean read-only window-mode refresh so any monitor
        // temporarily misclassified during Frame-0 boot before Step 4 realigned
        // pre-existing maximized windows immediately returns to normal mode.
        rt.mark_window_event_dirty();
    }
    WorkareaPassControl::Continue
}

impl ShellRuntime {
    pub(crate) fn set_tray_covering_windows(&self, windows: HashMap<isize, isize>) {
        *self
            .workarea_state
            .tray_covering_windows
            .write()
            .unwrap_or_else(|e| e.into_inner()) = windows;
    }

    /// A location probe describes only its HWND. Other windows on the same
    /// display keep their reservation policy until they change or disappear.
    pub(crate) fn update_tray_covering_window(
        &self,
        hwnd: isize,
        monitor: isize,
        covers: bool,
    ) -> bool {
        let mut windows = self
            .workarea_state
            .tray_covering_windows
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if covers {
            windows.insert(hwnd, monitor) != Some(monitor)
        } else {
            windows.remove(&hwnd).is_some()
        }
    }

    fn has_covering_window(&self, monitor: isize) -> bool {
        self.workarea_state
            .tray_covering_windows
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|&hmon| hmon == monitor)
    }

    /// A floating window taking focus leaves the browser underneath at the Dock edge.
    pub(crate) fn should_dodge_dock_on_monitor(
        &self,
        monitor: isize,
        mode: MonitorWindowMode,
        policy: MaximizedDockPolicy,
    ) -> bool {
        mode.is_fullscreen()
            || (self.dodge_maximized_enabled.load(Ordering::Acquire)
                && policy == MaximizedDockPolicy::SmartDodge
                && (mode == MonitorWindowMode::Win11MaximizedOrBottomSnap
                    || self.has_covering_window(monitor)))
    }

    /// Returns `true` when `monitor` currently has a fullscreen or top-covering maximized window.
    pub(crate) fn has_top_covering_window_on_monitor(&self, monitor: isize) -> bool {
        self.is_monitor_fullscreen(monitor) || self.has_covering_window(monitor)
    }

    /// Edge peeks are overlays and never change the underlying reservation.
    pub(crate) fn tray_hidden_on_monitor(&self, monitor: isize) -> bool {
        if self.is_monitor_fullscreen(monitor) {
            return true;
        }
        let visibility = self
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .tray_visibility;
        match visibility {
            0 => false,
            2 => true,
            _ => self.has_top_covering_window_on_monitor(monitor),
        }
    }

    /// Returns `true` when `monitor` should hold an OS-level top AppBar / `SPI_SETWORKAREA`
    /// reservation for the MenuBar.
    ///
    /// Strictly `tray_visibility == 0` (`AlwaysShow`, outside true fullscreen) reserves system
    /// work area. `tray_visibility == 1` (`Avoid`, auto-hide on maximize) and `2` (`Hide`) stay
    /// overlay-only (`reservation = 0`) so restoring or maximizing windows never churns
    /// `ABM_NEW`/`ABM_REMOVE` + `SPI_SETWORKAREA` or forces restore/re-maximize window jitter.
    pub(crate) fn tray_reserves_workarea_on_monitor(&self, monitor: isize) -> bool {
        if self.is_monitor_fullscreen(monitor) {
            return false;
        }
        let visibility = self
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .tray_visibility;
        visibility == 0
    }

    /// Configures whether multi-monitor top MenuBar WorkArea enforcement & Explorer reset guarding
    /// are enabled in this session (`false` in headless or `--keep-workarea` safe soak modes).
    #[allow(dead_code)]
    #[inline]
    pub fn set_enforce_menubar_workarea(&self, enabled: bool) {
        self.workarea_state
            .enforce_menubar_workarea
            .store(enabled, Ordering::Release);
    }

    /// Returns `true` when multi-monitor top MenuBar WorkArea enforcement is active.
    #[allow(dead_code)]
    #[inline]
    pub fn should_enforce_menubar_workarea(&self) -> bool {
        !self.is_headless
            && self
                .workarea_state
                .enforce_menubar_workarea
                .load(Ordering::Acquire)
            && !self.shell_quitting.load(Ordering::Acquire)
    }

    /// Configures whether native Windows taskbars (`Shell_TrayWnd` + `Shell_SecondaryTrayWnd`)
    /// should be hidden during one-shot static WorkArea setup.
    #[allow(dead_code)]
    #[inline]
    pub fn set_hide_native_taskbars(&self, enabled: bool) {
        self.workarea_state
            .hide_native_taskbars
            .store(enabled, Ordering::Release);
    }

    /// Records that Dock Frame 0 has presented and native Windows taskbars have been hidden.
    #[allow(dead_code)]
    #[inline]
    pub fn mark_post_frame0_handoff_done(&self) {
        self.workarea_state
            .post_frame0_handoff_done
            .store(true, Ordering::Release);
    }

    /// Returns `true` after Dock Frame 0 handoff has hidden native taskbars.
    #[allow(dead_code)]
    #[inline]
    pub fn is_post_frame0_handoff_done(&self) -> bool {
        self.workarea_state
            .post_frame0_handoff_done
            .load(Ordering::Acquire)
    }

    /// Builds `(topology_signature, reservations)` once every monitor in the active
    /// [`MonitorTopology`] has a live non-zero `MenuBar` `HWND`, or `None` while secondary
    /// `MenuBar` windows are still finishing `on_created`.
    #[allow(dead_code)]
    pub fn complete_workarea_topology_snapshot(
        &self,
    ) -> Option<(WorkAreaTopologySig, Vec<(isize, isize)>)> {
        let topo = self.current_monitor_topology();
        let monitors = topo.monitors();
        if monitors.is_empty() {
            return None;
        }
        let mb_list = self.all_menubar_hwnds_with_monitors();
        let primary_mb = self.menubar_hwnd.load(Ordering::Acquire);
        let mut sig = Vec::with_capacity(monitors.len());
        let mut hwnds = Vec::with_capacity(monitors.len());

        for mon in monitors {
            let found_hwnd = mb_list
                .iter()
                .find_map(|&(hm, h)| (hm == mon.hmonitor && h != 0).then_some(h))
                .or_else(|| {
                    ((mon.is_primary || mon.hmonitor == 0) && primary_mb != 0).then_some(primary_mb)
                })?;
            // A zero reservation HWND explicitly releases this monitor's AppBar.
            let reservation = if self.tray_reserves_workarea_on_monitor(mon.hmonitor) {
                found_hwnd
            } else {
                0
            };
            sig.push((
                mon.hmonitor,
                mon.metrics.monitor_rect_px(),
                mon.metrics.dpi,
                reservation,
            ));
            hwnds.push((mon.hmonitor, reservation));
        }
        sig.sort_by_key(|entry| entry.0);
        Some((sig, hwnds))
    }

    /// Registers the session-wide shutdown `stop_flag` observed by all background one-shot
    /// WorkArea initialization runs (including secondary `MenuBar` `on_created` and `WM_DISPLAYCHANGE`).
    #[allow(dead_code)]
    pub fn set_workarea_stop_flag(&self, flag: Arc<AtomicBool>) {
        *self
            .workarea_state
            .workarea_stop_flag
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(flag);
    }

    /// Returns the registered session-wide WorkArea `stop_flag`, if any.
    #[allow(dead_code)]
    pub fn workarea_stop_flag(&self) -> Option<Arc<AtomicBool>> {
        self.workarea_state
            .workarea_stop_flag
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Signals shutdown to any active `shell-app-workarea-setup-once` thread, disables further
    /// WorkArea setup scheduling, and joins the worker before Explorer restoration runs.
    #[allow(dead_code)]
    pub fn stop_and_join_workarea_setup(&self) {
        self.shell_quitting.store(true, Ordering::SeqCst);
        self.workarea_state
            .enforce_menubar_workarea
            .store(false, Ordering::SeqCst);
        if let Some(flag) = self.workarea_stop_flag() {
            flag.store(true, Ordering::SeqCst);
        }
        let handle_opt = self
            .workarea_state
            .workarea_setup_thread
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(handle) = handle_opt
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }

    /// Runs [`shell_win32::setup_monitor_workareas_once`] asynchronously **at most once** per
    /// distinct display topology and reservation signature, including changes to tray visibility.
    #[allow(dead_code)]
    pub fn request_workarea_setup_for_topology_if_changed(
        self: &Arc<Self>,
        stop_flag: Option<Arc<AtomicBool>>,
    ) {
        self.request_workarea_setup_with_runner(
            stop_flag,
            false,
            shell_win32::setup_monitor_workareas_once,
        );
    }

    #[allow(dead_code)]
    pub(crate) fn request_workarea_setup_with_runner<R>(
        self: &Arc<Self>,
        stop_flag: Option<Arc<AtomicBool>>,
        allow_headless_for_test: bool,
        runner: R,
    ) where
        R: Fn(
                u64,
                &[(isize, isize)],
                u32,
                bool,
                Option<&AtomicBool>,
            ) -> shell_win32::SetupMonitorWorkAreasReport
            + Send
            + Sync
            + 'static,
    {
        let enforce_ok = (allow_headless_for_test || !self.is_headless)
            && self
                .workarea_state
                .enforce_menubar_workarea
                .load(Ordering::Acquire)
            && !self.shell_quitting.load(Ordering::Acquire);
        if !enforce_ok || !self.is_post_frame0_handoff_done() {
            return;
        }
        if let Some(ref caller_flag) = stop_flag {
            if caller_flag.load(Ordering::Acquire) {
                return;
            }
            let mut slot = self
                .workarea_state
                .workarea_stop_flag
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                *slot = Some(Arc::clone(caller_flag));
            }
        }
        let Some((sig, _)) = self.complete_workarea_topology_snapshot() else {
            return;
        };
        {
            let prev = self
                .workarea_state
                .last_applied_workarea_sig
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if prev.as_ref() == Some(&sig) {
                return;
            }
        }

        self.workarea_setup_dirty.store(true, Ordering::SeqCst);
        if self
            .workarea_setup_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }

        let mut thread_slot = self
            .workarea_state
            .workarea_setup_thread
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if self.shell_quitting.load(Ordering::SeqCst)
            || !self
                .workarea_state
                .enforce_menubar_workarea
                .load(Ordering::SeqCst)
        {
            self.workarea_setup_in_flight.store(false, Ordering::SeqCst);
            return;
        }
        if let Some(prev_handle) = thread_slot.take()
            && prev_handle.is_finished()
            && prev_handle.thread().id() != std::thread::current().id()
        {
            let _ = prev_handle.join();
        }

        let rt = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("shell-app-workarea-setup-once".into())
            .spawn(move || {
                struct InFlightReset<'a>(&'a ShellRuntime);
                impl Drop for InFlightReset<'_> {
                    fn drop(&mut self) {
                        self.0
                            .workarea_setup_in_flight
                            .store(false, Ordering::SeqCst);
                    }
                }
                let in_flight_guard = InFlightReset(&rt);

                loop {
                    while rt.workarea_setup_dirty.swap(false, Ordering::SeqCst) {
                        match run_workarea_setup_pass(&rt, &stop_flag, &runner) {
                            WorkareaPassControl::Continue => continue,
                            WorkareaPassControl::Break => break,
                            WorkareaPassControl::AbortThread => return,
                        }
                    }

                    // Release `workarea_setup_in_flight`, then re-check `workarea_setup_dirty`
                    // under `SeqCst` so a concurrent `WM_DISPLAYCHANGE` arriving between `swap(false)`
                    // and `store(false)` can NEVER lose its wakeup!
                    rt.workarea_setup_in_flight.store(false, Ordering::SeqCst);
                    if !rt.workarea_setup_dirty.load(Ordering::SeqCst)
                        || rt.shell_quitting.load(Ordering::SeqCst)
                    {
                        std::mem::forget(in_flight_guard);
                        break;
                    }
                    if rt
                        .workarea_setup_in_flight
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_err()
                    {
                        std::mem::forget(in_flight_guard);
                        break;
                    }
                }
            });

        match spawned {
            Ok(handle) => {
                *thread_slot = Some(handle);
            }
            Err(_) => {
                self.workarea_setup_in_flight.store(false, Ordering::SeqCst);
            }
        }
    }

    /// Computes dynamic usable desktop rect for the primary monitor layout using the live
    /// (possibly auto-shrunk) [`Self::current_dock_pill_height_dip`] and `dock_auto_hide_enabled`.
    /// Deducts Dock reserve ONLY when the singleton Dock currently resides on the primary monitor.
    #[allow(dead_code)]
    pub fn usable_desktop_rect(&self) -> RECT {
        let layout = self.current_layout();
        let mon = layout.monitor_bounds_px();
        let active_dock = self.active_dock_monitor.load(Ordering::Acquire);
        let primary_id = self.primary_monitor_id.load(Ordering::Acquire);
        let dock_on_primary = active_dock == 0 || active_dock == primary_id;
        let dock_reserve_px =
            dock_resting_reserve_px_for_pill_height(self.current_dock_pill_height_dip(), layout.scale);
        let usable = win32_usable_desktop_rect(
            RECT {
                left: mon.left,
                top: mon.top,
                right: mon.right,
                bottom: mon.bottom,
            },
            if self.tray_hidden_on_monitor(primary_id) {
                0
            } else {
                layout.menubar_height_px()
            },
            dock_reserve_px,
            self.dock_auto_hide_enabled.load(Ordering::Acquire) || !dock_on_primary,
        );
        crate::layout::ShellWindowLayout::orient_desktop_rect(self.dock_position(), usable, mon.bottom)
    }

    /// Computes dynamic usable desktop rect for `desc`, deducting only a reserved MenuBar and
    /// resting Dock reserve ONLY when `desc.hmonitor == active_dock_monitor`.
    #[allow(dead_code)]
    pub fn usable_desktop_rect_for_monitor(&self, desc: &DisplayDescriptor) -> ScreenRectPx {
        let scale = f64::from(desc.metrics.scale).max(0.5);
        let menubar_h = if self.tray_hidden_on_monitor(desc.hmonitor) {
            0
        } else {
            menubar_height_px_for_scale(scale)
        };
        let dock_reserve_px =
            dock_resting_reserve_px_for_pill_height(self.current_dock_pill_height_dip(), scale);
        let raw_active_dock = self.active_dock_monitor.load(Ordering::Acquire);
        let effective_active_dock = if raw_active_dock == 0 && desc.is_primary {
            desc.hmonitor
        } else {
            raw_active_dock
        };
        let mon_rc = RECT {
            left: desc.metrics.origin_phys.0,
            top: desc.metrics.origin_phys.1,
            right: desc.metrics.origin_phys.0 + desc.metrics.size_phys.0,
            bottom: desc.metrics.origin_phys.1 + desc.metrics.size_phys.1,
        };
        let usable = win32_usable_desktop_rect_for_monitor(
            desc.hmonitor,
            mon_rc,
            effective_active_dock,
            menubar_h,
            dock_reserve_px,
            self.dock_auto_hide_enabled.load(Ordering::Acquire),
        );
        let usable = crate::layout::ShellWindowLayout::orient_desktop_rect(self.dock_position(), usable, mon_rc.bottom);
        ScreenRectPx::new(usable.left, usable.top, usable.right, usable.bottom)
    }
}

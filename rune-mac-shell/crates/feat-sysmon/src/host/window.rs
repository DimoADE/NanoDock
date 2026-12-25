//! Standalone NanoMonitor Rune `WindowSpec` builder and strongly-typed [`SysmonHostHandle`].
//!
//! Owns the strongly-typed [`MonitorService`], live multi-window handle map, persistent admin
//! inspection authorization state, and shared [`TelemetryBus`] directly inside `feat-sysmon`
//! (eliminating `ShellRuntime.hooks.monitor_service_ctrl: dyn Any`).

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};

use nano_config::NanoMonitorPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::TelemetrySnapshot;
use rune::{AnyWindowSpec, App, AppHandle, AppSpec, WindowSpec};

use crate::ui::{
    AdminAuthorization, MonitorGovernorRule, MonitorTab, NanoMonitorState, ProcessViewMode, SIZE,
    view,
};

use super::actions::{
    handle_monitor_action, spawn_export_audit, spawn_launch_native_taskmgr_bypass,
    spawn_restore_native_taskmgr, spawn_set_ifeo_takeover,
};
use super::bridge::{
    MonitorWindows, SysmonHostBridge, extract_win32_hwnd, present_window_handle,
};
use super::mapper::{map_governor_view, rule_action_to_slug, tab_from_pref_index};
use super::service::{MonitorService, MonitorServiceController};
use super::takeover::query_live_takeover_state;
use super::telemetry::{TelemetryBus, TelemetrySubscriber};

/// Options controlling how the primary `"monitor"` Rune window is built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SysmonWindowBuildOptions {
    pub visible: bool,
    pub open_on_start: bool,
}

struct SysmonHostInner {
    bridge: Arc<dyn SysmonHostBridge>,
    service: Arc<MonitorService>,
    windows: MonitorWindows,
    primary_window: Mutex<Option<AppHandle<NanoMonitorState>>>,
    admin_auth: Mutex<AdminAuthorization>,
    telemetry_bus: Arc<TelemetryBus>,
}

/// Cheaply cloneable, strongly-typed host controller for NanoMonitor owned by `feat-sysmon`
/// (and held directly by [`crate::SysmonFeature`] so `ShellRuntime` never stores `dyn Any`).
#[derive(Clone)]
pub struct SysmonHostHandle {
    inner: Arc<SysmonHostInner>,
}

impl SysmonHostHandle {
    /// Creates a headless/standalone [`SysmonHostHandle`] without launching any window.
    #[must_use]
    pub fn new(bridge: Arc<dyn SysmonHostBridge>, open_on_start: bool) -> Self {
        let initial_prefs = bridge.preferences();
        let is_headless = bridge.is_headless();
        let telemetry_bus = Arc::new(TelemetryBus::new());
        let windows = bridge.shared_windows_map().unwrap_or_default();
        let mut service = MonitorService::with_telemetry_bus(
            initial_prefs,
            is_headless,
            open_on_start,
            Arc::clone(&telemetry_bus),
        );
        service.bind_windows(Arc::clone(&windows));
        service.attach_bridge(Arc::clone(&bridge));
        let initial_admin = bridge.admin_authorization();
        Self {
            inner: Arc::new(SysmonHostInner {
                bridge,
                service: Arc::new(service),
                windows,
                primary_window: Mutex::new(None),
                admin_auth: Mutex::new(initial_admin),
                telemetry_bus,
            }),
        }
    }

    /// Returns the attached [`SysmonHostBridge`].
    #[inline]
    #[must_use]
    pub fn bridge(&self) -> &Arc<dyn SysmonHostBridge> {
        &self.inner.bridge
    }

    /// Returns the strongly-typed [`MonitorService`] owned by this host.
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<MonitorService> {
        &self.inner.service
    }

    /// Returns a strongly-typed [`MonitorServiceController`] handle bound to this host's
    /// [`MonitorService`].
    #[inline]
    #[must_use]
    pub fn service_controller(&self) -> MonitorServiceController {
        MonitorServiceController::new(Arc::clone(&self.inner.service))
    }

    /// Returns the shared multi-window registry (`HWND -> AppHandle<NanoMonitorState>`).
    #[inline]
    #[must_use]
    pub fn windows(&self) -> &MonitorWindows {
        &self.inner.windows
    }

    /// Returns `true` when running in headless verification mode.
    #[inline]
    #[must_use]
    pub fn is_headless(&self) -> bool {
        self.inner.bridge.is_headless()
    }

    /// Returns the shared [`TelemetryBus`] fed by [`MonitorService`].
    #[inline]
    #[must_use]
    pub fn telemetry_bus(&self) -> Arc<TelemetryBus> {
        Arc::clone(&self.inner.telemetry_bus)
    }

    /// Publishes a [`TelemetrySnapshot`] onto the shared bus and notifies the host bridge.
    pub fn publish_telemetry(&self, snapshot: TelemetrySnapshot) -> Arc<TelemetrySnapshot> {
        let published = self.inner.telemetry_bus.publish(snapshot);
        self.inner.bridge.on_telemetry_snapshot(&published);
        published
    }

    /// Returns the most recently published [`TelemetrySnapshot`].
    #[must_use]
    pub fn latest_telemetry(&self) -> Arc<TelemetrySnapshot> {
        self.inner.telemetry_bus.latest()
    }

    /// Subscribes a listener to live [`TelemetrySnapshot`] publications.
    pub fn subscribe_telemetry(&self, listener: TelemetrySubscriber) {
        self.inner.telemetry_bus.subscribe(listener);
    }

    /// Returns the current [`AdminAuthorization`] status.
    #[must_use]
    pub fn admin_authorization(&self) -> AdminAuthorization {
        *self
            .inner
            .admin_auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn try_begin_admin_auth_update(&self, requested: Option<bool>) -> bool {
        let mut state = self
            .inner
            .admin_auth
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.pending || requested == Some(state.enabled) {
            return false;
        }
        state.pending = true;
        let snapshot = *state;
        drop(state);
        self.inner.bridge.set_admin_authorization(snapshot);
        true
    }

    pub(super) fn finish_admin_auth_update(&self, actual: Option<bool>) {
        let mut state = self
            .inner
            .admin_auth
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(enabled) = actual {
            state.enabled = enabled;
        }
        state.pending = false;
        let snapshot = *state;
        drop(state);
        self.inner.bridge.set_admin_authorization(snapshot);
    }

    /// Dispatches a state mutation closure onto every open NanoMonitor window.
    pub fn update_all_windows(
        &self,
        f: impl FnOnce(&mut NanoMonitorState) + Clone + Send + 'static,
    ) {
        let handles = self
            .inner
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for handle in handles.into_values() {
            let f = f.clone();
            handle.update(move |state, _| f(state));
        }
    }

    /// Opens or focuses NanoMonitor using the host's configured window-open behavior.
    pub fn open_window(&self, tab: Option<MonitorTab>) {
        self.open_window_with_mode(tab, false);
    }

    /// Explicitly opens a new standalone NanoMonitor window (spawning a secondary window if one is open).
    pub fn open_new_window(&self, tab: Option<MonitorTab>) {
        self.open_window_with_mode(tab, true);
    }

    /// Hides/closes all live NanoMonitor windows and parks the telemetry worker.
    pub fn close_windows(&self) {
        let handles = self
            .inner
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for handle in handles.into_values() {
            handle.hide();
        }
        if let Some(primary) = self
            .inner
            .primary_window
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            primary.hide();
        }
        self.inner.service.set_window_open(false);
    }

    /// Toggles NanoMonitor visibility: closes if currently open, otherwise opens to `tab`.
    pub fn toggle_window(&self, tab: Option<MonitorTab>) {
        if self.inner.service.is_window_open() {
            self.close_windows();
        } else {
            self.open_window(tab);
        }
    }

    fn open_window_with_mode(&self, tab: Option<MonitorTab>, force_new: bool) {
        let Some(window) = self
            .inner
            .primary_window
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        else {
            return;
        };
        let prefer_existing = !force_new && self.inner.bridge.prefer_existing_window();
        if let Some((hwnd, target)) = self.inner.bridge.pick_existing_window(&self.inner.windows) {
            if prefer_existing {
                if let Some(t) = tab {
                    target.update(move |state, _| {
                        state.active_tab = t;
                        if t.is_process_like_tab() {
                            state.sort_col = t.default_sort_column();
                        }
                    });
                    self.inner.service.set_active_tab("monitor", t);
                    self.inner.service.set_window_open(true);
                }
                present_window_handle(&target, hwnd);
                return;
            }
            let host = self.clone();
            self.inner.bridge.run_on_ui_thread(Box::new(move || {
                rune::open_window(build_window_spec_internal(&host, true, tab, false)).focus();
            }));
            return;
        }

        let was_visible = window.is_visible();
        let mon = self.inner.bridge.preferences();
        let locale = self.inner.bridge.locale();
        let (dark, rt, rm, tiled) = self.inner.bridge.appearance();
        let target_tab = tab.or_else(|| (!was_visible).then(|| tab_from_pref_index(mon.default_tab)));
        let (ifeo_active, takeover_badge) = if self.is_headless() {
            (mon.replace_system_taskmgr_ifeo, Default::default())
        } else {
            query_live_takeover_state(mon.intercept_ctrl_shift_esc)
        };
        if self
            .inner
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        {
            self.inner.service.apply_preferences(&mon);
        }
        window.update(move |state, _| {
            apply_open_state(
                state,
                &mon,
                locale,
                (dark, rt, rm, tiled),
                target_tab,
                (ifeo_active, takeover_badge),
                was_visible,
            );
        });
        window.open();
        window.show();
        window.focus();
        if let Some(t) = target_tab {
            self.inner.service.set_active_tab("monitor", t);
        }
        self.inner.service.set_window_open(true);
    }

    /// Synchronizes persisted [`NanoMonitorPreferences`] into both [`MonitorService`] and all open windows.
    pub fn apply_preferences(&self, mon: &NanoMonitorPreferences) {
        self.inner.service.apply_preferences(mon);
        let rules: Vec<MonitorGovernorRule> = mon
            .app_rules
            .iter()
            .map(|r| MonitorGovernorRule {
                process_name: r.process_name.clone(),
                action: rule_action_to_slug(r.action).to_owned(),
                affinity_mask: r.affinity_mask,
                enabled: r.enabled,
            })
            .collect();
        let (ifeo_active, takeover_badge) = if self.is_headless() {
            (mon.replace_system_taskmgr_ifeo, Default::default())
        } else {
            query_live_takeover_state(mon.intercept_ctrl_shift_esc)
        };
        let mon = mon.clone();
        self.update_all_windows(move |state| {
            state.sample_interval_ms = mon.sample_interval_ms;
            state.highlight_single_core_spike = mon.highlight_single_core_spike;
            state.confirm_before_kill = mon.confirm_before_kill;
            state.show_system_processes = mon.show_system_processes;
            state.show_bottom_charts = mon.show_bottom_charts;
            state.heat_shading = mon.show_heat_shading;
            state.device_drawer_open = mon.show_device_drawer;
            state.ifeo_enabled = ifeo_active;
            state.ctrl_shift_esc_hook_enabled = mon.intercept_ctrl_shift_esc;
            state.takeover_status = takeover_badge;
            state.governor.enabled = mon.governor_enabled;
            state.governor.dry_run = mon.governor_dry_run;
            state.governor.cpu_threshold = mon.governor_cpu_threshold;
            state.governor.protect_foreground = mon.governor_protect_foreground;
            state.governor.use_eco_qos = mon.governor_use_eco_qos;
            state.governor.rules = rules;
        });
    }

    /// Synchronizes appearance, accessibility, locale, and sidebar layout into all open windows.
    pub fn sync_appearance(
        &self,
        dark: bool,
        reduce_transparency: bool,
        reduce_motion: bool,
        locale: UiLocale,
        tiled_sidebar: bool,
    ) {
        self.update_all_windows(move |state| {
            state.locale = locale;
            state.dark = dark;
            state.reduce_transparency = reduce_transparency;
            state.reduce_motion = reduce_motion;
            state.tiled_sidebar = tiled_sidebar;
        });
    }

    /// Returns `true` when at least one NanoMonitor window is currently open.
    #[must_use]
    pub fn has_open_windows(&self) -> bool {
        !self
            .inner
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Updates UI font families and sidebar presentation across all open NanoMonitor windows.
    pub fn set_font_and_sidebar(&self, font: &'static str, tiled_sidebar: bool) {
        let handles = self
            .inner
            .windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for handle in handles.into_values() {
            handle.update(move |state, tx| {
                tx.set_font_families(font, "Consolas");
                state.tiled_sidebar = tiled_sidebar;
            });
        }
    }

    /// Starts live `--open-monitor` wake listener, syncs `Ctrl+Shift+Esc` hook, probes persistent
    /// admin inspection authorization, and auto-opens NanoMonitor on cold `--open-monitor` launch.
    pub fn start_live_takeover_and_auto_open(&self) {
        if self.is_headless() {
            return;
        }
        self.inner.service.start_live_takeover(&self.inner.bridge);
        super::authorization::load(self);
        if self.inner.service.take_open_on_start() {
            self.inner.bridge.request_open_monitor(None);
        }
    }

    /// Runs UAC-elevated HKLM IFEO install/uninstall off the UI thread.
    pub fn spawn_set_ifeo_takeover(&self, enable: bool) {
        spawn_set_ifeo_takeover(self, enable);
    }

    /// Restores native `taskmgr.exe` IFEO configuration off the UI thread.
    pub fn spawn_restore_native_taskmgr(&self) {
        spawn_restore_native_taskmgr(self);
    }

    /// Launches native Windows `taskmgr.exe` via `DEBUG_ONLY_THIS_PROCESS` bypass escape hatch.
    pub fn spawn_launch_native_taskmgr_bypass(&self) {
        spawn_launch_native_taskmgr_bypass(self);
    }

    /// Asynchronously enables or disables persistent authorized process inspection.
    pub fn change_admin_authorization(&self, enabled: bool) {
        super::authorization::change(self, enabled);
    }

    /// Asynchronously refreshes the persistent authorized inspection state.
    pub fn load_admin_authorization(&self) {
        super::authorization::load(self);
    }

    /// Exports the Resource Governor audit log off the UI thread.
    pub fn export_governor_audit(&self) {
        spawn_export_audit(self);
    }

    /// Deterministically shuts down background telemetry/icon workers and takeover hooks,
    /// and clears the static focus-bridge slot so shutdown does not retain `SysmonHostBridge`.
    pub fn shutdown(&self) {
        *FOCUS_BRIDGE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.inner.service.shutdown();
    }
}

/// Builds the lazy primary `"monitor"` Rune [`AnyWindowSpec`] and its strongly-typed
/// [`SysmonHostHandle`].
#[must_use]
pub fn build_monitor_window(
    bridge: Arc<dyn SysmonHostBridge>,
    options: SysmonWindowBuildOptions,
) -> (AnyWindowSpec, SysmonHostHandle) {
    let host = SysmonHostHandle::new(bridge, options.open_on_start);
    let spec = build_window_spec_internal(&host, options.visible, None, true).boxed();
    (spec, host)
}

fn build_window_spec_internal(
    host: &SysmonHostHandle,
    visible: bool,
    tab: Option<MonitorTab>,
    primary: bool,
) -> WindowSpec<NanoMonitorState> {
    #[cfg(any(test, feature = "dev-tooling"))]
    let spec = AppSpec {
        scenes: super::scenes::MONITOR_SCENES,
        ..AppSpec::new("NanoMonitor", SIZE, NanoMonitorState::default, view)
    };
    #[cfg(not(any(test, feature = "dev-tooling")))]
    let spec = AppSpec::new("NanoMonitor", SIZE, NanoMonitorState::default, view);

    let mut opts = host
        .bridge()
        .window_options(SIZE, (860.0, 560.0), visible);
    let count = host
        .windows()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len();
    let key = host.bridge().next_window_key(primary, count, &mut opts);
    let mut initial = build_initial_state(host, key.clone());
    if let Some(t) = tab {
        initial.active_tab = t;
        initial.sort_col = t.default_sort_column();
    }
    let initial_tab = initial.active_tab;
    let mut app = host
        .bridge()
        .attach_compositor(App::new(spec))
        .init(move || initial);

    let handle = app.handle();
    apply_initial_font(host.bridge().font_id(), &handle);
    if primary {
        *host
            .inner
            .primary_window
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(handle.clone());
        host.bridge().register_primary_window_handle(handle.clone());
    }
    if !host.is_headless() {
        app = wire_window_lifecycle(host, app, handle, initial_tab, primary);
    }
    WindowSpec::from_app(key, app).options(opts)
}

static FOCUS_BRIDGE: Mutex<Option<Arc<dyn SysmonHostBridge>>> = Mutex::new(None);

#[cfg(test)]
pub(super) fn install_test_focus_bridge(bridge: Arc<dyn SysmonHostBridge>) {
    *FOCUS_BRIDGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(bridge);
}

#[cfg(test)]
pub(super) fn has_focus_bridge() -> bool {
    FOCUS_BRIDGE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
}

fn record_monitor_focus(_state: &mut NanoMonitorState, focused: bool, tx: &mut rune::Tx) {
    if focused
        && let Some(key) = tx.window_key()
        && let Some(bridge) = FOCUS_BRIDGE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    {
        bridge.record_focus_window(key);
    }
}

fn wire_window_lifecycle(
    host: &SysmonHostHandle,
    mut app: App<NanoMonitorState>,
    handle: AppHandle<NanoMonitorState>,
    initial_tab: MonitorTab,
    primary: bool,
) -> App<NanoMonitorState> {
    *FOCUS_BRIDGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(host.bridge()));
    let host_open = host.clone();
    let host_closed = host.clone();
    let tracked = Arc::new(AtomicIsize::new(0));
    let released = Arc::clone(&tracked);
    if primary {
        app = app.windowless().release_gpu_when_closed();
    }
    app.on_focus(record_monitor_focus)
    .on_window(move |window| {
        if let Some(hwnd) = extract_win32_hwnd(window) {
            let previous = tracked.swap(hwnd, Ordering::AcqRel);
            if previous != 0 && previous != hwnd {
                host_open.service().closed(window.key(), previous);
                shell_win32::unregister_own_app_window(previous);
                host_open.bridge().notify_own_app_closed(previous);
            }
            host_open.bridge().prepare_window(hwnd);
            shell_win32::register_own_app_window(
                hwnd,
                shell_win32::OwnAppWindowSpec::new(shell_win32::OWN_APP_ID_MONITOR, "NanoMonitor"),
            );
            host_open.bridge().register_focus_window(window.key(), hwnd);
            host_open.bridge().request_tracker_refresh(false);
            host_open.bridge().notify_own_app_shown(hwnd);
            host_open
                .service()
                .opened(window.key(), hwnd, handle.clone(), initial_tab);
            let admin = host_open.admin_authorization();
            handle.update(move |state, _| {
                state.sync_admin_authorization(admin.enabled, admin.pending, None);
            });
        }
    })
    .on_window_released(move |window| {
        let prev = released.swap(0, Ordering::AcqRel);
        if prev != 0 {
            host_closed.bridge().unregister_focus_window(window.key(), prev);
            shell_win32::unregister_own_app_window(prev);
            host_closed.bridge().request_tracker_refresh(false);
            host_closed.bridge().notify_own_app_closed(prev);
            host_closed.service().closed(window.key(), prev);
        }
    })
}

fn build_initial_state(host: &SysmonHostHandle, key: String) -> NanoMonitorState {
    let mon = host.bridge().preferences();
    let (dark, reduce_transparency, reduce_motion, tiled_sidebar) = host.bridge().appearance();
    let active_tab = tab_from_pref_index(mon.default_tab);
    let proc_view_mode = if mon.default_tree_view {
        ProcessViewMode::Tree
    } else if mon.default_group_by_app {
        ProcessViewMode::Grouped
    } else {
        ProcessViewMode::Flat
    };
    let (ifeo_enabled, takeover_status) = if host.is_headless() {
        (mon.replace_system_taskmgr_ifeo, Default::default())
    } else {
        query_live_takeover_state(mon.intercept_ctrl_shift_esc)
    };
    let host_cb = host.clone();
    NanoMonitorState {
        locale: host.bridge().locale(),
        dark,
        reduce_transparency,
        reduce_motion,
        tiled_sidebar,
        window_active: true,
        sample_interval_ms: mon.sample_interval_ms,
        paused: false,
        highlight_single_core_spike: mon.highlight_single_core_spike,
        confirm_before_kill: mon.confirm_before_kill,
        show_system_processes: mon.show_system_processes,
        show_bottom_charts: mon.show_bottom_charts,
        active_tab,
        proc_view_mode,
        tree_mode: proc_view_mode == ProcessViewMode::Tree,
        heat_shading: mon.show_heat_shading,
        device_drawer_open: mon.show_device_drawer,
        sort_col: active_tab.default_sort_column(),
        governor: map_governor_view(&mon, &shell_sysmon::GovernorStateSnapshot::default()),
        takeover_status,
        ifeo_enabled,
        ctrl_shift_esc_hook_enabled: mon.intercept_ctrl_shift_esc,
        on_action: Some(Arc::new(move |action| {
            handle_monitor_action(action, &host_cb, &key);
        })),
        ..NanoMonitorState::default()
    }
}

fn apply_open_state(
    state: &mut NanoMonitorState,
    mon: &NanoMonitorPreferences,
    locale: UiLocale,
    appearance: (bool, bool, bool, bool),
    target_tab: Option<MonitorTab>,
    takeover: (bool, crate::ui::TakeoverBadgeStatus),
    was_visible: bool,
) {
    let (dark, rt, rm, tiled) = appearance;
    state.locale = locale;
    state.dark = dark;
    state.reduce_transparency = rt;
    state.reduce_motion = rm;
    state.tiled_sidebar = tiled;
    state.sample_interval_ms = mon.sample_interval_ms;
    state.highlight_single_core_spike = mon.highlight_single_core_spike;
    state.confirm_before_kill = mon.confirm_before_kill;
    state.show_system_processes = mon.show_system_processes;
    state.show_bottom_charts = mon.show_bottom_charts;
    state.heat_shading = mon.show_heat_shading;
    state.device_drawer_open = mon.show_device_drawer;
    state.ifeo_enabled = takeover.0;
    state.ctrl_shift_esc_hook_enabled = mon.intercept_ctrl_shift_esc;
    state.takeover_status = takeover.1;
    if let Some(t) = target_tab {
        state.active_tab = t;
        if t.is_process_like_tab() {
            state.sort_col = t.default_sort_column();
        }
    }
    if !was_visible {
        let mode = if mon.default_tree_view {
            ProcessViewMode::Tree
        } else if mon.default_group_by_app {
            ProcessViewMode::Grouped
        } else {
            ProcessViewMode::Flat
        };
        state.set_proc_view_mode(mode);
        state.paused = false;
        state.status_banner = None;
    }
}

fn apply_initial_font(font_id: u32, handle: &AppHandle<NanoMonitorState>) {
    if font_id != 0 {
        let font = match font_id {
            1 => "Segoe UI",
            2 => "Microsoft YaHei",
            _ => "system-ui",
        };
        handle.update(move |_, tx| tx.set_font_families(font, "Consolas"));
    }
}

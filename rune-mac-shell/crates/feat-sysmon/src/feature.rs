//! Layer 2 microkernel integration for NanoMonitor: [`SysmonFeature`] implementing
//! [`ShellFeature`], [`SettingsContributor`], and [`MenuBarClusterProvider`], plus a strongly-typed
//! [`MonitorServiceController`] owner and live [`TelemetrySnapshot`] pub/sub interface.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use nano_config::{NanoMonitorPreferences, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, FeatureError, FeatureId, FeatureInitCtx, FeatureRuntimeCtx,
    MenuBarClusterProvider, MenuBarClusterSide, MenuBarRenderCtx, SettingsContributor,
    SettingsGroup, SettingsNavItem, SettingsRenderCtx, ShellFeature, TelemetrySnapshot,
    WindowSurfaceKind,
};
use rune::El;

use crate::host::{
    MonitorServiceController, SysmonHostHandle, TelemetryBus, TelemetrySubscriber,
    parse_monitor_tab,
};
use crate::menubar_pill::{TelemetryPillOptions, render_telemetry_pill};
use crate::settings_view::{render_sysmon_settings_page, sysmon_nav_items};
use crate::ui::{AdminAuthorization, MonitorTab};

/// Stable Layer 2 feature identifier for NanoMonitor (`feat.sysmon`).
pub const SYSMON_FEATURE_ID: FeatureId = FeatureId::new("feat.sysmon");

/// Stable MenuBar cluster slot identifier contributed by [`SysmonFeature`].
pub const SYSMON_MENUBAR_SLOT_ID: &str = "sysmon.telemetry";

/// Settings page identifier for NanoMonitor general, sampling, and takeover preferences.
pub const SYSMON_SETTINGS_PAGE_GENERAL: &str = "monitor.general";

/// Settings page identifier for NanoMonitor Resource Governor preferences and app rules.
pub const SYSMON_SETTINGS_PAGE_GOVERNOR: &str = "monitor.governor";

/// Custom verb triggering an immediate telemetry refresh tick.
pub const SYSMON_VERB_REFRESH: &str = "refresh";

/// Custom verb explicitly opening a new standalone NanoMonitor window.
pub const SYSMON_VERB_OPEN_NEW: &str = "open_new";

/// Custom verb toggling MenuBar telemetry pill visibility.
pub const SYSMON_VERB_TOGGLE_MENUBAR_TELEMETRY: &str = "toggle_menubar_telemetry";

/// Custom verb setting MenuBar telemetry pill visibility (`"true"` / `"false"`).
pub const SYSMON_VERB_SET_MENUBAR_TELEMETRY: &str = "set_menubar_telemetry";

/// Custom verb exporting the Resource Governor audit log off the UI thread.
pub const SYSMON_VERB_EXPORT_AUDIT: &str = "export_audit";

/// Custom verb restoring native Windows Task Manager IFEO registration.
pub const SYSMON_VERB_RESTORE_TASKMGR: &str = "restore_taskmgr";

/// Custom verb launching native Windows Task Manager via bypass escape hatch.
pub const SYSMON_VERB_LAUNCH_NATIVE_TASKMGR: &str = "launch_native_taskmgr";

/// Custom verb installing/uninstalling HKLM IFEO takeover (`"true"` / `"false"`).
pub const SYSMON_VERB_SET_IFEO: &str = "set_ifeo";

/// Custom verb enabling/disabling persistent authorized process inspection (`"true"` / `"false"`).
pub const SYSMON_VERB_SET_ADMIN_AUTH: &str = "set_admin_auth";

/// Last command consumed by [`SysmonFeature`], observable in diagnostics and headless unit tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SysmonHandledCommand {
    Open {
        tab: Option<MonitorTab>,
        force_new: bool,
    },
    Close,
    Toggle {
        tab: Option<MonitorTab>,
    },
    SyncSettings,
    Refresh,
    SetMenuBarTelemetry(bool),
    ExportAudit,
    RestoreTaskMgr,
    LaunchNativeTaskMgr,
    SetIfeo(bool),
    SetAdminAuth(bool),
}

/// Layer 3 vertical microkernel feature entry point for NanoMonitor.
///
/// Owns a strongly-typed [`MonitorServiceController`] (and optional [`SysmonHostHandle`])
/// directly inside `feat-sysmon`, exposing:
/// - [`ShellFeature`] lifecycle, command routing, and ordered teardown releasing the service handle;
/// - [`SettingsContributor`] 4-locale navigation items and declarative settings pages;
/// - [`MenuBarClusterProvider`] live CPU/RAM telemetry pill (`slot_id = "sysmon.telemetry"`);
/// - Lock-free / read-mostly [`TelemetrySnapshot`] publishing and subscription for MenuBar,
///   Control Center, and Desktop Widgets.
pub struct SysmonFeature {
    host: RwLock<Option<SysmonHostHandle>>,
    service_ctrl: RwLock<Option<MonitorServiceController>>,
    telemetry_bus: Arc<TelemetryBus>,
    latest_settings: RwLock<Arc<ShellSettings>>,
    menubar_telemetry_enabled: AtomicBool,
    show_cpu: AtomicBool,
    show_memory: AtomicBool,
    menubar_revision: AtomicU64,
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    last_command: Mutex<Option<SysmonHandledCommand>>,
}

impl Default for SysmonFeature {
    fn default() -> Self {
        Self::detached()
    }
}

impl SysmonFeature {
    /// Creates a [`SysmonFeature`] bound to a live or headless [`SysmonHostHandle`], sharing its
    /// [`TelemetryBus`] and strongly-typed [`MonitorServiceController`].
    #[must_use]
    pub fn new(host: SysmonHostHandle) -> Self {
        let telemetry_bus = host.telemetry_bus();
        let service_ctrl = host.service_controller();
        Self {
            host: RwLock::new(Some(host)),
            service_ctrl: RwLock::new(Some(service_ctrl)),
            telemetry_bus,
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            menubar_telemetry_enabled: AtomicBool::new(false),
            show_cpu: AtomicBool::new(true),
            show_memory: AtomicBool::new(true),
            menubar_revision: AtomicU64::new(0),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Creates a detached [`SysmonFeature`] without a mounted Rune window host (ideal for
    /// contract verification, settings rendering, and headless telemetry pub/sub tests).
    #[must_use]
    pub fn detached() -> Self {
        Self {
            host: RwLock::new(None),
            service_ctrl: RwLock::new(None),
            telemetry_bus: Arc::new(TelemetryBus::new()),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            menubar_telemetry_enabled: AtomicBool::new(false),
            show_cpu: AtomicBool::new(true),
            show_memory: AtomicBool::new(true),
            menubar_revision: AtomicU64::new(0),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Attaches or replaces the underlying [`SysmonHostHandle`] and its strongly-typed
    /// [`MonitorServiceController`].
    pub fn attach_host(&self, host: SysmonHostHandle) {
        let ctrl = host.service_controller();
        let host_bus = host.telemetry_bus();
        if !Arc::ptr_eq(&self.telemetry_bus, &host_bus) {
            let feature_bus = Arc::clone(&self.telemetry_bus);
            host_bus.subscribe(Arc::new(move |snap| {
                let _ = feature_bus.publish((**snap).clone());
            }));
        }
        let enabled = self.is_menubar_telemetry_enabled();
        ctrl.set_menubar_telemetry_enabled(enabled);
        if self.initialized.load(Ordering::Acquire) {
            let prefs = self.latest_settings().preferences.nano_monitor.clone();
            host.apply_preferences(&prefs);
        }
        *self.service_ctrl.write().unwrap_or_else(PoisonError::into_inner) = Some(ctrl);
        *self.host.write().unwrap_or_else(PoisonError::into_inner) = Some(host);
        self.bump_revision();
    }

    /// Attaches a strongly-typed [`MonitorServiceController`] directly (without a Rune window).
    pub fn attach_service_controller(&self, controller: MonitorServiceController) {
        let svc_bus = controller.telemetry_bus();
        if !Arc::ptr_eq(&self.telemetry_bus, &svc_bus) {
            let feature_bus = Arc::clone(&self.telemetry_bus);
            svc_bus.subscribe(Arc::new(move |snap| {
                let _ = feature_bus.publish((**snap).clone());
            }));
        }
        controller.set_menubar_telemetry_enabled(self.is_menubar_telemetry_enabled());
        *self.service_ctrl.write().unwrap_or_else(PoisonError::into_inner) = Some(controller);
        self.bump_revision();
    }

    /// Returns a cloned [`SysmonHostHandle`] if mounted and not yet shut down.
    #[must_use]
    pub fn host(&self) -> Option<SysmonHostHandle> {
        self.host
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the strongly-typed [`MonitorServiceController`] if attached and not yet released.
    #[must_use]
    pub fn service_controller(&self) -> Option<MonitorServiceController> {
        self.service_ctrl
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the shared [`TelemetryBus`] owned by this feature.
    #[inline]
    #[must_use]
    pub fn telemetry_bus(&self) -> Arc<TelemetryBus> {
        Arc::clone(&self.telemetry_bus)
    }

    /// Publishes a [`TelemetrySnapshot`] to the shared bus, bumps the MenuBar provider revision,
    /// and notifies any mounted host bridge / downstream subscribers (MenuBar, Control Center,
    /// Desktop Widgets).
    pub fn publish_telemetry(&self, snapshot: TelemetrySnapshot) -> Arc<TelemetrySnapshot> {
        if let Some(host) = self.host()
            && Arc::ptr_eq(&self.telemetry_bus, &host.telemetry_bus())
        {
            return host.publish_telemetry(snapshot);
        }
        let published = self.telemetry_bus.publish(snapshot);
        if let Some(host) = self.host() {
            host.bridge().on_telemetry_snapshot(&published);
        }
        published
    }

    /// Returns a cheap `Arc` clone of the latest published [`TelemetrySnapshot`].
    #[must_use]
    pub fn latest_telemetry(&self) -> Arc<TelemetrySnapshot> {
        self.telemetry_bus.latest()
    }

    /// Registers a subscriber invoked whenever a new [`TelemetrySnapshot`] is published.
    pub fn subscribe_telemetry(&self, listener: TelemetrySubscriber) {
        self.telemetry_bus.subscribe(listener);
    }

    /// Enables or disables the MenuBar CPU/RAM telemetry pill and synchronizes background
    /// sampling cadence on the owned [`MonitorServiceController`].
    pub fn set_menubar_telemetry_enabled(&self, enabled: bool) {
        self.menubar_telemetry_enabled
            .store(enabled, Ordering::Release);
        if enabled
            && !self.show_cpu.load(Ordering::Acquire)
            && !self.show_memory.load(Ordering::Acquire)
        {
            self.show_cpu.store(true, Ordering::Release);
            self.show_memory.store(true, Ordering::Release);
        }
        if let Some(ctrl) = self.service_controller() {
            ctrl.set_menubar_telemetry_enabled(enabled);
        }
        self.bump_revision();
    }

    /// Configures individual CPU / RAM segment visibility inside the MenuBar telemetry capsule.
    pub fn set_menubar_segments(&self, show_cpu: bool, show_memory: bool) {
        self.show_cpu.store(show_cpu, Ordering::Release);
        self.show_memory.store(show_memory, Ordering::Release);
        let enabled = show_cpu || show_memory;
        self.menubar_telemetry_enabled
            .store(enabled, Ordering::Release);
        if let Some(ctrl) = self.service_controller() {
            ctrl.set_menubar_telemetry_enabled(enabled);
        }
        self.bump_revision();
    }

    /// Returns `true` when the MenuBar telemetry capsule is enabled.
    #[inline]
    #[must_use]
    pub fn is_menubar_telemetry_enabled(&self) -> bool {
        self.menubar_telemetry_enabled.load(Ordering::Acquire)
    }

    /// Returns `true` after [`ShellFeature::init`] has run and before [`ShellFeature::shutdown`].
    #[inline]
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Returns `true` after [`ShellFeature::shutdown`] has completed.
    #[inline]
    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.shutdown_called.load(Ordering::Acquire)
    }

    /// Returns the most recently synchronized [`ShellSettings`] snapshot.
    #[must_use]
    pub fn latest_settings(&self) -> Arc<ShellSettings> {
        Arc::clone(
            &self
                .latest_settings
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Returns the most recently synchronized [`NanoMonitorPreferences`].
    #[must_use]
    pub fn latest_preferences(&self) -> NanoMonitorPreferences {
        self.latest_settings().preferences.nano_monitor.clone()
    }

    /// Returns the most recent command consumed by [`ShellFeature::handle_command`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<SysmonHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn bump_revision(&self) {
        self.menubar_revision.fetch_add(1, Ordering::AcqRel);
    }

    fn record_command(&self, record: SysmonHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(record);
    }

    fn apply_shell_settings(&self, settings: &Arc<ShellSettings>, update_menubar_flags: bool) {
        *self
            .latest_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::clone(settings);
        let prefs = &settings.preferences.nano_monitor;
        if let Some(host) = self.host() {
            host.apply_preferences(prefs);
        } else if let Some(ctrl) = self.service_controller() {
            ctrl.apply_preferences(prefs);
        }

        let any_menubar_segment = settings.show_cpu || settings.show_memory;
        if update_menubar_flags || any_menubar_segment {
            self.show_cpu.store(settings.show_cpu, Ordering::Release);
            self.show_memory
                .store(settings.show_memory, Ordering::Release);
            self.menubar_telemetry_enabled
                .store(any_menubar_segment, Ordering::Release);
            if let Some(ctrl) = self.service_controller() {
                ctrl.set_menubar_telemetry_enabled(any_menubar_segment);
            }
        }
        self.bump_revision();
    }

    fn handle_custom_command(&self, verb: &str, payload: &str) -> CommandHandled {
        match verb {
            SYSMON_VERB_REFRESH => {
                self.record_command(SysmonHandledCommand::Refresh);
                if let Some(ctrl) = self.service_controller() {
                    ctrl.request_immediate_refresh();
                }
                CommandHandled::Handled
            }
            SYSMON_VERB_OPEN_NEW => {
                let tab = parse_monitor_tab(payload);
                self.record_command(SysmonHandledCommand::Open {
                    tab,
                    force_new: true,
                });
                if let Some(host) = self.host() {
                    host.open_new_window(tab);
                }
                CommandHandled::Handled
            }
            SYSMON_VERB_TOGGLE_MENUBAR_TELEMETRY => {
                let next = !self.is_menubar_telemetry_enabled();
                self.set_menubar_telemetry_enabled(next);
                self.record_command(SysmonHandledCommand::SetMenuBarTelemetry(next));
                CommandHandled::Handled
            }
            SYSMON_VERB_SET_MENUBAR_TELEMETRY => {
                let enabled = parse_bool_payload(payload).unwrap_or(true);
                self.set_menubar_telemetry_enabled(enabled);
                self.record_command(SysmonHandledCommand::SetMenuBarTelemetry(enabled));
                CommandHandled::Handled
            }
            SYSMON_VERB_EXPORT_AUDIT => {
                self.record_command(SysmonHandledCommand::ExportAudit);
                if let Some(host) = self.host() {
                    host.export_governor_audit();
                } else if let Some(ctrl) = self.service_controller() {
                    let _ = ctrl.export_audit_log();
                }
                CommandHandled::Handled
            }
            SYSMON_VERB_RESTORE_TASKMGR => {
                self.record_command(SysmonHandledCommand::RestoreTaskMgr);
                if let Some(host) = self.host() {
                    host.spawn_restore_native_taskmgr();
                }
                CommandHandled::Handled
            }
            SYSMON_VERB_LAUNCH_NATIVE_TASKMGR => {
                self.record_command(SysmonHandledCommand::LaunchNativeTaskMgr);
                if let Some(host) = self.host() {
                    host.spawn_launch_native_taskmgr_bypass();
                }
                CommandHandled::Handled
            }
            SYSMON_VERB_SET_IFEO => {
                let enable = parse_bool_payload(payload).unwrap_or(false);
                self.record_command(SysmonHandledCommand::SetIfeo(enable));
                if let Some(host) = self.host() {
                    host.spawn_set_ifeo_takeover(enable);
                }
                CommandHandled::Handled
            }
            SYSMON_VERB_SET_ADMIN_AUTH => {
                let enable = parse_bool_payload(payload).unwrap_or(false);
                self.record_command(SysmonHandledCommand::SetAdminAuth(enable));
                if let Some(host) = self.host() {
                    host.change_admin_authorization(enable);
                }
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }
}

impl ShellFeature for SysmonFeature {
    fn id(&self) -> FeatureId {
        SYSMON_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        self.shutdown_called.store(false, Ordering::Release);
        self.initialized.store(true, Ordering::Release);
        self.apply_shell_settings(&ctx.settings, false);
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::Monitor { tab }) => {
                let parsed = tab.as_deref().and_then(parse_monitor_tab);
                self.record_command(SysmonHandledCommand::Open {
                    tab: parsed,
                    force_new: false,
                });
                if let Some(host) = self.host() {
                    host.open_window(parsed);
                }
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::Monitor { .. }) => {
                self.record_command(SysmonHandledCommand::Close);
                if let Some(host) = self.host() {
                    host.close_windows();
                } else if let Some(ctrl) = self.service_controller() {
                    ctrl.set_window_open(false);
                }
                CommandHandled::Handled
            }
            AppCommand::ToggleWindow(WindowSurfaceKind::Monitor { tab }) => {
                let parsed = tab.as_deref().and_then(parse_monitor_tab);
                self.record_command(SysmonHandledCommand::Toggle { tab: parsed });
                if let Some(host) = self.host() {
                    host.toggle_window(parsed);
                }
                CommandHandled::Handled
            }
            AppCommand::SyncSettings(settings) => {
                self.record_command(SysmonHandledCommand::SyncSettings);
                self.on_settings_changed(settings);
                // Return `Ignored` so downstream registered features also observe `SyncSettings`.
                CommandHandled::Ignored
            }
            AppCommand::Custom {
                feature,
                verb,
                payload,
            } if *feature == SYSMON_FEATURE_ID => {
                self.handle_custom_command(verb.as_str(), payload.as_str())
            }
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        self.apply_shell_settings(settings, true);
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        self.shutdown_called.store(true, Ordering::Release);
        let host = self
            .host
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let ctrl = self
            .service_ctrl
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(h) = host {
            h.shutdown();
        } else if let Some(c) = ctrl {
            c.shutdown();
        }
        self.bump_revision();
    }
}

impl SettingsContributor for SysmonFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::System
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        sysmon_nav_items(locale)
    }

    fn owns_page(&self, page_id: &str) -> bool {
        matches!(
            page_id,
            SYSMON_SETTINGS_PAGE_GENERAL | SYSMON_SETTINGS_PAGE_GOVERNOR
        )
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        let admin = self
            .host()
            .map_or_else(AdminAuthorization::default, |h| h.admin_authorization());
        render_sysmon_settings_page(page_id, ctx, admin, self.is_menubar_telemetry_enabled())
    }
}

impl MenuBarClusterProvider for SysmonFeature {
    fn slot_id(&self) -> &'static str {
        SYSMON_MENUBAR_SLOT_ID
    }

    fn revision(&self) -> u64 {
        self.menubar_revision
            .load(Ordering::Acquire)
            .saturating_add(self.telemetry_bus.revision())
    }

    fn render_pill(&self, ctx: &MenuBarRenderCtx) -> Option<El> {
        if !self.is_menubar_telemetry_enabled() {
            return None;
        }
        let snapshot = self.latest_telemetry();
        let click_opens_monitor = self
            .latest_settings()
            .preferences
            .nano_monitor
            .menubar_click_opens_monitor;
        render_telemetry_pill(
            &snapshot,
            TelemetryPillOptions {
                show_cpu: self.show_cpu.load(Ordering::Acquire),
                show_memory: self.show_memory.load(Ordering::Acquire),
                click_opens_monitor,
            },
            ctx,
        )
    }

    fn side(&self) -> MenuBarClusterSide {
        MenuBarClusterSide::Trailing
    }

    fn priority(&self) -> i32 {
        20
    }
}

fn parse_bool_payload(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" | "enable" | "enabled" => Some(true),
        "0" | "false" | "off" | "no" | "disable" | "disabled" => Some(false),
        _ => None,
    }
}

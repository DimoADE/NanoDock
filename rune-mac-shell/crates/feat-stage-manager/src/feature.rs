//! Layer 2 microkernel integration for Stage Manager: [`StageManagerFeature`] implementing
//! [`nano_shell_api::ShellFeature`], [`nano_shell_api::SettingsContributor`], and
//! [`nano_shell_api::MinimizeArbitrator`].

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use macos_optical::OpticalQualityTier;
use nano_config::ShellSettings;
use nano_core::RenderRuntimeSignals;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx, MinimizeArbitrator, MinimizeDecision, MinimizeSource, SettingsContributor,
    SettingsGroup, SettingsNavItem, SettingsRenderCtx, ShellFeature, WindowFocusAction,
};
use rune::{El, el};

use crate::host::{StageManagerHandle, StageManagerHostBridge, StageManagerService};
use crate::preview::{StagePreviewQualityBudget, StagePreviewRuntime};
use crate::settings_view::{build_settings_nav_items, render_stage_manager_settings_page};
use crate::ui::{StageAnimMode, StageManagerConfig, StageSpringPreset};

/// Stable microkernel [`FeatureId`] identifying the Stage Manager vertical feature crate.
pub const STAGE_MANAGER_FEATURE_ID: FeatureId = FeatureId::new("feat.stage-manager");

/// Settings page identifier for Stage Manager preferences.
pub const STAGE_MANAGER_SETTINGS_PAGE_GENERAL: &str = "stage_manager.general";

/// Custom command verb toggling Stage Manager on/off.
pub const STAGE_MANAGER_VERB_TOGGLE: &str = "toggle";

/// Custom command verb setting Stage Manager enabled state (`"true"` / `"false"`).
pub const STAGE_MANAGER_VERB_SET_ENABLED: &str = "set_enabled";

/// Custom command verb toggling or setting the recent-apps sidebar (`"true"` / `"false"`).
pub const STAGE_MANAGER_VERB_SET_SIDEBAR: &str = "set_sidebar";

/// Custom command verb toggling or setting click-wallpaper-to-reveal-desktop.
pub const STAGE_MANAGER_VERB_SET_WALLPAPER_REVEAL: &str = "set_wallpaper_reveal";

/// Custom command verb toggling or setting same-app window grouping (`All at Once` vs `One at a Time`).
pub const STAGE_MANAGER_VERB_SET_GROUP_SAME_APP: &str = "set_group_same_app";

/// Custom command verb toggling or setting force-left sidebar placement across monitors.
pub const STAGE_MANAGER_VERB_SET_FORCE_LEFT: &str = "set_force_left";

/// Custom command verb selecting sidebar expansion animation mode (`"native"` | `"strip"` | `"arc"`).
pub const STAGE_MANAGER_VERB_SET_ANIM_MODE: &str = "set_anim_mode";

/// Custom command verb selecting 2nd-order spring physics preset (`"apple"` | `"bouncy"` | `"smooth"`).
pub const STAGE_MANAGER_VERB_SET_SPRING_PRESET: &str = "set_spring_preset";

/// Custom command verb toggling or setting sidebar preview thumbnails (`"true"` / `"false"`).
pub const STAGE_MANAGER_VERB_SET_SHOW_THUMBNAILS: &str = "set_show_thumbnails";

/// Custom command verb toggling or setting live WGC sidebar thumbnails (`"true"` / `"false"`).
pub const STAGE_MANAGER_VERB_SET_LIVE_THUMBNAILS: &str = "set_live_thumbnails";

/// Custom command verb broadcasting GPU TDR / device-lost recovery to the 3D preview pipeline.
pub const STAGE_MANAGER_VERB_DEVICE_LOST: &str = "device_lost";

/// Custom command verb notifying desktop reveal completion.
pub const STAGE_MANAGER_VERB_REVEAL_DESKTOP: &str = "reveal_desktop";

/// Last command consumed by [`StageManagerFeature`], observable in diagnostics and tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageManagerHandledCommand {
    Toggle { enabled: bool },
    SetEnabled(bool),
    SetSidebar(bool),
    SetWallpaperReveal(bool),
    SetGroupSameApp(bool),
    SetForceLeft(bool),
    SetAnimMode(StageAnimMode),
    SetSpringPreset(StageSpringPreset),
    SetShowThumbnails(bool),
    SetLiveThumbnails(bool),
    MinimizeClaimed { hwnd: isize, source: MinimizeSource },
    MinimizeSuppressed { hwnd: isize, source: MinimizeSource },
    DeviceLost { epoch: u64 },
    RevealDesktop,
    SyncSettings,
    DisplayTopologyChanged { generation: u64 },
    ScreenshotYield { active: bool, target_hwnd: Option<isize> },
}

#[derive(Default)]
struct DetachedWindowState {
    managed_hwnds: HashSet<isize>,
    minimized_fallback_hwnds: HashSet<isize>,
    own_hwnds: HashSet<isize>,
    claimed_log: Vec<(isize, MinimizeSource)>,
}

/// Self-contained Layer 3 microkernel feature for Stage Manager (`feat.stage-manager`).
///
/// Implements:
/// - [`ShellFeature`] for lifecycle, command routing, settings & topology sync, and teardown;
/// - [`SettingsContributor`] for 4-locale Settings navigation & declarative page rendering;
/// - [`MinimizeArbitrator`] for deterministic window minimize arbitration across all
///   [`MinimizeSource`] origins and duplicate Dock minimized-tile suppression;
/// - [`StagePreviewRuntime`] integration with `macos-optical` and [`RenderRuntimeSignals`]
///   (quality tier synchronization + TDR device-lost cache eviction).
pub struct StageManagerFeature {
    service: Mutex<Option<StageManagerService>>,
    handle: RwLock<Option<StageManagerHandle>>,
    bridge: RwLock<Option<Arc<dyn StageManagerHostBridge>>>,
    config: RwLock<StageManagerConfig>,
    preview_runtime: Arc<StagePreviewRuntime>,
    latest_settings: RwLock<Arc<ShellSettings>>,
    latest_topology: RwLock<DisplayTopology>,
    fullscreen_monitor_rects: RwLock<Vec<(i32, i32, i32, i32)>>,
    detached: Mutex<DetachedWindowState>,
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    last_command: Mutex<Option<StageManagerHandledCommand>>,
}

impl Default for StageManagerFeature {
    fn default() -> Self {
        Self::detached()
    }
}

impl StageManagerFeature {
    /// Creates a detached [`StageManagerFeature`] without spawning background OS threads
    /// (ideal for microkernel contract verification, Settings rendering, and unit tests).
    #[must_use]
    pub fn detached() -> Self {
        Self::detached_with_config(StageManagerConfig::default(), None)
    }

    /// Creates a detached [`StageManagerFeature`] with explicit initial config and optional
    /// shared [`RenderRuntimeSignals`].
    #[must_use]
    pub fn detached_with_config(
        initial_cfg: StageManagerConfig,
        render_signals: Option<Arc<RenderRuntimeSignals>>,
    ) -> Self {
        Self {
            service: Mutex::new(None),
            handle: RwLock::new(None),
            bridge: RwLock::new(None),
            config: RwLock::new(initial_cfg),
            preview_runtime: Arc::new(StagePreviewRuntime::new(render_signals)),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            fullscreen_monitor_rects: RwLock::new(Vec::new()),
            detached: Mutex::new(DetachedWindowState::default()),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Creates a [`StageManagerFeature`] owning a live [`StageManagerService`] instance.
    #[must_use]
    pub fn from_service(
        service: StageManagerService,
        bridge: Option<Arc<dyn StageManagerHostBridge>>,
    ) -> Self {
        let handle = service.handle();
        let cfg = handle.current_config();
        let signals = handle
            .render_runtime_signals()
            .or_else(|| bridge.as_ref().and_then(|b| b.render_runtime_signals()));
        Self {
            service: Mutex::new(Some(service)),
            handle: RwLock::new(Some(handle)),
            bridge: RwLock::new(bridge),
            config: RwLock::new(cfg),
            preview_runtime: Arc::new(StagePreviewRuntime::new(signals)),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            fullscreen_monitor_rects: RwLock::new(Vec::new()),
            detached: Mutex::new(DetachedWindowState::default()),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Creates a [`StageManagerFeature`] bound to an externally owned [`StageManagerHandle`].
    #[must_use]
    pub fn with_handle(
        handle: StageManagerHandle,
        bridge: Option<Arc<dyn StageManagerHostBridge>>,
    ) -> Self {
        let cfg = handle.current_config();
        let signals = handle
            .render_runtime_signals()
            .or_else(|| bridge.as_ref().and_then(|b| b.render_runtime_signals()));
        Self {
            service: Mutex::new(None),
            handle: RwLock::new(Some(handle)),
            bridge: RwLock::new(bridge),
            config: RwLock::new(cfg),
            preview_runtime: Arc::new(StagePreviewRuntime::new(signals)),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            fullscreen_monitor_rects: RwLock::new(Vec::new()),
            detached: Mutex::new(DetachedWindowState::default()),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Attaches a [`StageManagerHandle`] (and optional [`StageManagerHostBridge`]), aligning
    /// config and [`RenderRuntimeSignals`].
    pub fn attach_handle(
        &self,
        handle: StageManagerHandle,
        bridge: Option<Arc<dyn StageManagerHostBridge>>,
    ) {
        let cfg = handle.current_config();
        if let Some(sig) = handle
            .render_runtime_signals()
            .or_else(|| bridge.as_ref().and_then(|b| b.render_runtime_signals()))
        {
            self.preview_runtime.attach_render_signals(Some(sig));
        }
        *self.config.write().unwrap_or_else(PoisonError::into_inner) = cfg;
        *self.bridge.write().unwrap_or_else(PoisonError::into_inner) = bridge;
        let cached_rects = self
            .fullscreen_monitor_rects
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if !cached_rects.is_empty() {
            let snap = handle.overlay_yield_snapshot();
            handle.set_overlay_yield_state(
                snap.screenshot_yielded,
                snap.non_topmost_target_hwnd,
                cached_rects,
            );
        }
        *self.handle.write().unwrap_or_else(PoisonError::into_inner) = Some(handle);
    }

    /// Attaches or replaces shared [`RenderRuntimeSignals`] on the embedded 3D preview runtime.
    pub fn attach_render_signals(&self, signals: Option<Arc<RenderRuntimeSignals>>) {
        self.preview_runtime.attach_render_signals(signals);
    }

    /// Returns the currently mounted [`StageManagerHandle`], if any.
    #[must_use]
    pub fn handle(&self) -> Option<StageManagerHandle> {
        self.handle
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the shared 3D [`StagePreviewRuntime`] coupled to `macos-optical` &
    /// [`RenderRuntimeSignals`].
    #[inline]
    #[must_use]
    pub fn preview_runtime(&self) -> Arc<StagePreviewRuntime> {
        Arc::clone(&self.preview_runtime)
    }

    /// Returns the current effective [`OpticalQualityTier`] for Stage Manager's 3D previews.
    #[must_use]
    pub fn effective_optical_quality(&self) -> OpticalQualityTier {
        self.preview_runtime.effective_quality_tier()
    }

    /// Resolves the active 3D preview budget for `requested_scale`.
    #[must_use]
    pub fn resolve_preview_budget(&self, requested_scale: f32) -> StagePreviewQualityBudget {
        self.preview_runtime.resolve_budget(requested_scale)
    }

    /// Broadcasts a TDR / device-lost event into Stage Manager's 3D preview runtime and bridge,
    /// evicting cached `macos-optical` device state and returning the new recovery epoch.
    pub fn notify_device_lost(&self) -> u64 {
        let epoch = self.preview_runtime.on_device_lost();
        if let Some(bridge) = self
            .bridge
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            bridge.on_device_lost();
        }
        self.record_command(StageManagerHandledCommand::DeviceLost { epoch });
        epoch
    }

    /// Returns the current [`StageManagerConfig`] snapshot.
    #[must_use]
    pub fn current_config(&self) -> StageManagerConfig {
        if let Some(handle) = self.handle() {
            return handle.current_config();
        }
        self.config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns `true` when Stage Manager is currently enabled.
    #[inline]
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        if let Some(handle) = self.handle() {
            return handle.is_enabled();
        }
        self.config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .enabled
    }

    /// Applies an updated [`StageManagerConfig`] to both local state and any attached handle.
    pub fn update_config(&self, cfg: StageManagerConfig) {
        *self.config.write().unwrap_or_else(PoisonError::into_inner) = cfg.clone();
        if let Some(handle) = self.handle() {
            handle.update_config(cfg);
        } else if let Some(bridge) = self
            .bridge
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            bridge.on_config_changed(&cfg);
        }
    }

    /// Toggles Stage Manager on or off and returns the resulting [`StageManagerConfig`].
    pub fn toggle_enabled(&self) -> StageManagerConfig {
        if let Some(handle) = self.handle() {
            let next = handle.toggle_enabled();
            *self.config.write().unwrap_or_else(PoisonError::into_inner) = next.clone();
            return next;
        }
        let mut cfg = self.current_config();
        cfg.enabled = !cfg.enabled;
        self.update_config(cfg.clone());
        cfg
    }

    /// Returns `true` when Stage Manager is enabled and owns `hwnd` (either actively managed or
    /// cloaked via `MinimizedFallback`), instructing the Dock minimized-tile strip to suppress
    /// duplicate minimized tiles for `hwnd`.
    #[must_use]
    pub fn should_hide_from_dock_minimized(&self, hwnd: isize) -> bool {
        if hwnd == 0 || !self.is_enabled() {
            return false;
        }
        if let Some(handle) = self.handle() {
            return handle.is_enabled_and_hides_from_dock_minimized(hwnd);
        }
        let detached = self.detached.lock().unwrap_or_else(PoisonError::into_inner);
        detached.managed_hwnds.contains(&hwnd) || detached.minimized_fallback_hwnds.contains(&hwnd)
    }

    /// Returns `true` after [`ShellFeature::init`] has run and before [`ShellFeature::shutdown`].
    #[inline]
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Returns `true` after [`ShellFeature::shutdown`] has executed.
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

    /// Returns the most recently synchronized [`DisplayTopology`] snapshot.
    #[must_use]
    pub fn latest_topology(&self) -> DisplayTopology {
        self.latest_topology
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the most recent command consumed by [`StageManagerFeature`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<StageManagerHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Updates cached fullscreen monitor rects preserved across [`AppCommand::ScreenshotYield`].
    pub fn set_fullscreen_monitor_rects(&self, rects: Vec<(i32, i32, i32, i32)>) {
        *self
            .fullscreen_monitor_rects
            .write()
            .unwrap_or_else(PoisonError::into_inner) = rects.clone();
        if let Some(handle) = self.handle() {
            let snap = handle.overlay_yield_snapshot();
            handle.set_overlay_yield_state(
                snap.screenshot_yielded,
                snap.non_topmost_target_hwnd,
                rects,
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn set_detached_managed_hwnds(&self, hwnds: HashSet<isize>) {
        self.detached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .managed_hwnds = hwnds;
    }

    #[cfg(test)]
    pub(crate) fn set_detached_minimized_fallback_hwnds(&self, hwnds: HashSet<isize>) {
        self.detached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .minimized_fallback_hwnds = hwnds;
    }

    #[cfg(test)]
    pub(crate) fn set_detached_own_hwnds(&self, hwnds: HashSet<isize>) {
        self.detached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .own_hwnds = hwnds;
    }

    #[cfg(test)]
    pub(crate) fn detached_claimed_minimizes(&self) -> Vec<(isize, MinimizeSource)> {
        self.detached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .claimed_log
            .clone()
    }

    fn record_command(&self, record: StageManagerHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(record);
    }

    fn is_minimized_fallback_hwnd(&self, hwnd: isize) -> bool {
        if hwnd == 0 || !self.is_enabled() {
            return false;
        }
        if let Some(handle) = self.handle() {
            return handle.is_minimized_fallback_hwnd(hwnd);
        }
        self.detached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .minimized_fallback_hwnds
            .contains(&hwnd)
    }

    fn should_handle_active_minimize(&self, hwnd: isize) -> bool {
        if hwnd == 0 || !self.is_enabled() {
            return false;
        }
        if let Some(handle) = self.handle() {
            return handle.is_enabled_and_should_handle_minimize(hwnd);
        }
        let detached = self.detached.lock().unwrap_or_else(PoisonError::into_inner);
        !detached.own_hwnds.contains(&hwnd) && detached.managed_hwnds.contains(&hwnd)
    }

    fn update_config_and_record(
        &self,
        mutate: impl FnOnce(&mut StageManagerConfig),
        record: StageManagerHandledCommand,
    ) -> CommandHandled {
        let mut cfg = self.current_config();
        mutate(&mut cfg);
        self.update_config(cfg);
        self.record_command(record);
        CommandHandled::Handled
    }

    fn handle_custom_command(&self, verb: &str, payload: &str) -> CommandHandled {
        match verb {
            STAGE_MANAGER_VERB_TOGGLE => {
                let next = self.toggle_enabled();
                self.record_command(StageManagerHandledCommand::Toggle {
                    enabled: next.enabled,
                });
                CommandHandled::Handled
            }
            STAGE_MANAGER_VERB_SET_ENABLED => {
                let enabled = parse_bool_payload(payload).unwrap_or(true);
                self.update_config_and_record(
                    |c| c.enabled = enabled,
                    StageManagerHandledCommand::SetEnabled(enabled),
                )
            }
            STAGE_MANAGER_VERB_SET_SIDEBAR => {
                let show = parse_bool_payload(payload).unwrap_or(true);
                self.update_config_and_record(
                    |c| c.show_recent_apps_sidebar = show,
                    StageManagerHandledCommand::SetSidebar(show),
                )
            }
            STAGE_MANAGER_VERB_SET_WALLPAPER_REVEAL => {
                let reveal = parse_bool_payload(payload).unwrap_or(true);
                self.update_config_and_record(
                    |c| c.click_wallpaper_to_reveal_desktop = reveal,
                    StageManagerHandledCommand::SetWallpaperReveal(reveal),
                )
            }
            STAGE_MANAGER_VERB_SET_GROUP_SAME_APP => {
                let group = parse_bool_payload(payload).unwrap_or(true);
                self.update_config_and_record(
                    |c| c.group_same_app_windows_together = group,
                    StageManagerHandledCommand::SetGroupSameApp(group),
                )
            }
            STAGE_MANAGER_VERB_SET_FORCE_LEFT => {
                let force_left = parse_bool_payload(payload).unwrap_or(false);
                self.update_config_and_record(
                    |c| c.force_left_on_all_monitors = force_left,
                    StageManagerHandledCommand::SetForceLeft(force_left),
                )
            }
            STAGE_MANAGER_VERB_SET_ANIM_MODE => {
                let Some(mode) = parse_anim_mode(payload) else {
                    return CommandHandled::Ignored;
                };
                self.update_config_and_record(
                    |c| c.anim_mode = mode,
                    StageManagerHandledCommand::SetAnimMode(mode),
                )
            }
            STAGE_MANAGER_VERB_SET_SPRING_PRESET => {
                let Some(preset) = parse_spring_preset(payload) else {
                    return CommandHandled::Ignored;
                };
                self.update_config_and_record(
                    |c| c.spring_preset = preset,
                    StageManagerHandledCommand::SetSpringPreset(preset),
                )
            }
            STAGE_MANAGER_VERB_SET_SHOW_THUMBNAILS => {
                let show = parse_bool_payload(payload).unwrap_or(true);
                self.update_config_and_record(
                    |c| c.show_thumbnails = show,
                    StageManagerHandledCommand::SetShowThumbnails(show),
                )
            }
            STAGE_MANAGER_VERB_SET_LIVE_THUMBNAILS => {
                let live = parse_bool_payload(payload).unwrap_or(true);
                self.update_config_and_record(
                    |c| c.live_thumbnails = live,
                    StageManagerHandledCommand::SetLiveThumbnails(live),
                )
            }
            STAGE_MANAGER_VERB_DEVICE_LOST => {
                let _ = self.notify_device_lost();
                CommandHandled::Handled
            }
            STAGE_MANAGER_VERB_REVEAL_DESKTOP => {
                if let Some(handle) = self.handle() {
                    handle.notify_desktop_revealed();
                } else if let Some(bridge) = self
                    .bridge
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
                {
                    bridge.on_desktop_revealed();
                }
                self.record_command(StageManagerHandledCommand::RevealDesktop);
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }
}

impl ShellFeature for StageManagerFeature {
    fn id(&self) -> FeatureId {
        STAGE_MANAGER_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        self.shutdown_called.store(false, Ordering::Release);
        self.initialized.store(true, Ordering::Release);
        self.on_settings_changed(&ctx.settings);
        self.on_display_topology_changed(&ctx.topology);
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::SyncSettings(settings) => {
                self.on_settings_changed(settings);
                self.record_command(StageManagerHandledCommand::SyncSettings);
                // Keep `Ignored` so downstream features also observe global settings sync.
                CommandHandled::Ignored
            }
            AppCommand::DisplayTopologyChanged(topology) => {
                self.on_display_topology_changed(topology);
                CommandHandled::Ignored
            }
            AppCommand::ScreenshotYield {
                active,
                target_hwnd,
            } => {
                if let Some(handle) = self.handle() {
                    handle.set_screenshot_yield_state(*active, *target_hwnd);
                }
                self.record_command(StageManagerHandledCommand::ScreenshotYield {
                    active: *active,
                    target_hwnd: *target_hwnd,
                });
                CommandHandled::Ignored
            }
            AppCommand::WindowFocus(WindowFocusAction::Minimize(hwnd)) => {
                match self.claim_minimize(*hwnd, MinimizeSource::Programmatic) {
                    MinimizeDecision::PassThrough => CommandHandled::Ignored,
                    MinimizeDecision::ClaimedBy { .. } | MinimizeDecision::Suppress => {
                        CommandHandled::Handled
                    }
                }
            }
            AppCommand::ToggleDarkTheme => {
                if let Some(handle) = self.handle() {
                    handle.notify_theme_changed();
                }
                CommandHandled::Ignored
            }
            AppCommand::RequestShutdown => {
                self.shutdown();
                CommandHandled::Ignored
            }
            AppCommand::Custom {
                feature,
                verb,
                payload,
            } if *feature == STAGE_MANAGER_FEATURE_ID => {
                self.handle_custom_command(verb.as_str(), payload.as_str())
            }
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        *self
            .latest_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::clone(settings);
        if let Some(handle) = self.handle() {
            let reduce_motion = self
                .bridge
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map(|b| b.is_reduce_motion_enabled())
                .or_else(|| handle.bridge_reduce_motion_enabled())
                .unwrap_or(!settings.preferences.animations);
            handle.set_reduce_motion_override(reduce_motion);
            handle.notify_theme_changed();
        }
    }

    fn on_display_topology_changed(&self, topology: &DisplayTopology) {
        *self
            .latest_topology
            .write()
            .unwrap_or_else(PoisonError::into_inner) = topology.clone();
        if let Some(handle) = self.handle() {
            handle.notify_display_changed();
        }
        self.record_command(StageManagerHandledCommand::DisplayTopologyChanged {
            generation: topology.generation,
        });
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        self.shutdown_called.store(true, Ordering::Release);
        let _ = self.preview_runtime.on_device_lost();
        if let Some(handle) = self
            .handle
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            handle.shutdown();
        }
        let owned_service = self
            .service
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(owned_service);
    }
}

impl SettingsContributor for StageManagerFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Desktop
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        build_settings_nav_items(locale)
    }

    fn owns_page(&self, page_id: &str) -> bool {
        page_id == STAGE_MANAGER_SETTINGS_PAGE_GENERAL
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        if page_id != STAGE_MANAGER_SETTINGS_PAGE_GENERAL {
            return el().key("feat-stage-manager-settings-unknown");
        }
        let cfg = self.current_config();
        let quality_tier = self.effective_optical_quality();
        render_stage_manager_settings_page(ctx, &cfg, quality_tier)
    }
}

impl MinimizeArbitrator for StageManagerFeature {
    fn claim_minimize(&self, hwnd: isize, source: MinimizeSource) -> MinimizeDecision {
        if hwnd == 0 || !self.is_enabled() {
            return MinimizeDecision::PassThrough;
        }

        // If `hwnd` is already cloaked by Stage Manager via `MinimizedFallback`, suppress
        // redundant external/taskbar minimize echoes so neither Genie nor the Dock minimized-tile
        // strip creates a duplicate tile or secondary animation.
        if self.is_minimized_fallback_hwnd(hwnd) {
            if matches!(
                source,
                MinimizeSource::ExternalMessage | MinimizeSource::TaskbarAction
            ) {
                self.record_command(StageManagerHandledCommand::MinimizeSuppressed {
                    hwnd,
                    source,
                });
                return MinimizeDecision::Suppress;
            }
            self.record_command(StageManagerHandledCommand::MinimizeClaimed { hwnd, source });
            return MinimizeDecision::ClaimedBy {
                owner: STAGE_MANAGER_FEATURE_ID,
            };
        }

        if !self.should_handle_active_minimize(hwnd) {
            return MinimizeDecision::PassThrough;
        }

        if let Some(handle) = self.handle() {
            // Explicit user/shell minimize actions route directly to T4's flight-and-cloak path;
            // native `TitlebarButton` / `ExternalMessage` / `TaskbarAction` hooks already emit
            // `EVENT_SYSTEM_MINIMIZESTART` on Win32, while `Shortcut` / `DockClick` / `Programmatic`
            // need an explicit bus dispatch.
            if matches!(
                source,
                MinimizeSource::Shortcut | MinimizeSource::DockClick | MinimizeSource::Programmatic
            ) {
                let _ = handle.request_minimize_window(hwnd);
            }
        } else {
            self.detached
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .claimed_log
                .push((hwnd, source));
        }

        if let Some(bridge) = self
            .bridge
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            bridge.on_minimize_claimed(hwnd, source);
        }

        self.record_command(StageManagerHandledCommand::MinimizeClaimed { hwnd, source });
        MinimizeDecision::ClaimedBy {
            owner: STAGE_MANAGER_FEATURE_ID,
        }
    }

    fn is_window_managed(&self, hwnd: isize) -> bool {
        self.should_hide_from_dock_minimized(hwnd)
    }
}

fn parse_bool_payload(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" | "enable" | "enabled" => Some(true),
        "0" | "false" | "off" | "no" | "disable" | "disabled" => Some(false),
        _ => None,
    }
}

fn parse_anim_mode(raw: &str) -> Option<StageAnimMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "native" => Some(StageAnimMode::Native),
        "strip" => Some(StageAnimMode::Strip),
        "arc" => Some(StageAnimMode::Arc),
        _ => None,
    }
}

fn parse_spring_preset(raw: &str) -> Option<StageSpringPreset> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "apple" => Some(StageSpringPreset::Apple),
        "bouncy" => Some(StageSpringPreset::Bouncy),
        "smooth" => Some(StageSpringPreset::Smooth),
        _ => None,
    }
}

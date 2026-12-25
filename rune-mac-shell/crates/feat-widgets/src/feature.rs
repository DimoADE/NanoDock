//! Layer 2 microkernel integration for Desktop Widgets: [`WidgetsFeature`] implementing
//! [`nano_shell_api::ShellFeature`] and [`nano_shell_api::SettingsContributor`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, TryLockError};

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx,
    ShellFeature, WindowSurfaceKind,
};
use rune::{El, el};
use shell_widget_ir::WidgetAppearancePolicy;

use crate::host::{WidgetRuntimeSummary, WidgetsHostHandle};
use crate::settings_view::{build_settings_nav_items, render_widgets_settings_page};

/// Stable Layer 2 microkernel [`FeatureId`] identifying Desktop Widgets (`feat.widgets`).
pub const WIDGETS_FEATURE_ID: FeatureId = FeatureId::new("feat.widgets");

/// Settings page identifier for Desktop Widgets general preferences.
pub const WIDGETS_SETTINGS_PAGE_GENERAL: &str = "widgets.general";

/// Custom command verb opening the Widget Gallery on desktop or NC tab (`"nc"` payload).
pub const WIDGETS_VERB_OPEN_GALLERY: &str = "open_gallery";

/// Custom command verb opening the Workshop / DIY Studio tab inside Widget Gallery.
pub const WIDGETS_VERB_OPEN_WORKSHOP: &str = "open_workshop";

/// Custom command verb opening the NanoIsland Studio tab inside Widget Gallery.
pub const WIDGETS_VERB_OPEN_ISLAND_STUDIO: &str = "open_island_studio";

/// Custom command verb toggling desktop widget visibility.
pub const WIDGETS_VERB_TOGGLE_DESKTOP: &str = "toggle_desktop";

/// Custom command verb toggling Widget Dev Mode.
pub const WIDGETS_VERB_TOGGLE_DEV_MODE: &str = "toggle_dev_mode";

/// Custom command verb forcing all mounted widget scripts to reload.
pub const WIDGETS_VERB_RELOAD_ALL: &str = "reload_all";

/// Custom command verb reconciling NanoIsland `.rn` plugin mounts from latest preferences.
pub const WIDGETS_VERB_SYNC_ISLAND_MOUNTS: &str = "sync_island_mounts";

/// Custom command verb setting appearance policy (`"auto"|"full"|"vibrant"|"clear"|"tinted"`).
pub const WIDGETS_VERB_SET_APPEARANCE_POLICY: &str = "set_appearance_policy";

/// Custom command verb populating an empty desktop with first-boot default widget cards.
pub const WIDGETS_VERB_POPULATE_EMPTY: &str = "populate_empty_desktop";

/// Last command consumed by [`WidgetsFeature`], observable in diagnostics and tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetsHandledCommand {
    OpenGallery { nc: bool },
    OpenWorkshop,
    OpenIslandStudio,
    ToggleDesktop { show: bool },
    ToggleDevMode { dev_mode: bool },
    ReloadAll,
    SyncIslandMounts,
    SetAppearancePolicy(WidgetAppearancePolicy),
    PopulateEmptyDesktop,
    SyncSettings,
    DisplayTopologyChanged { generation: u64 },
    ScreenshotYield { active: bool },
}

/// Self-contained Layer 3 vertical feature for Desktop Widgets (`feat.widgets`).
///
/// Owns a strongly-typed [`WidgetsHostHandle`] (eliminating `ShellRuntime.hooks.desktop_widgets_ctrl`
/// `dyn Any` downcasting) and implements [`ShellFeature`] + [`SettingsContributor`].
pub struct WidgetsFeature {
    host: RwLock<Option<WidgetsHostHandle>>,
    detached_summary: RwLock<WidgetRuntimeSummary>,
    latest_settings: RwLock<Arc<ShellSettings>>,
    latest_topology: RwLock<DisplayTopology>,
    settings_synced: AtomicBool,
    screenshot_yield_active: AtomicBool,
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    last_command: Mutex<Option<WidgetsHandledCommand>>,
}

impl Default for WidgetsFeature {
    fn default() -> Self {
        Self::detached()
    }
}

impl WidgetsFeature {
    /// Creates a [`WidgetsFeature`] bound to a live or headless [`WidgetsHostHandle`].
    #[must_use]
    pub fn new(host: WidgetsHostHandle) -> Self {
        let summary = host.summary();
        Self {
            host: RwLock::new(Some(host)),
            detached_summary: RwLock::new(summary),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            settings_synced: AtomicBool::new(false),
            screenshot_yield_active: AtomicBool::new(false),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Creates a detached [`WidgetsFeature`] without a mounted controller (for early registry
    /// bootstrapping, Settings rendering, and contract tests).
    #[must_use]
    pub fn detached() -> Self {
        Self {
            host: RwLock::new(None),
            detached_summary: RwLock::new(WidgetRuntimeSummary {
                show_desktop_widgets: true,
                ..Default::default()
            }),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            settings_synced: AtomicBool::new(false),
            screenshot_yield_active: AtomicBool::new(false),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Attaches or replaces the strongly-typed [`WidgetsHostHandle`].
    pub fn attach_host(&self, host: WidgetsHostHandle) {
        *self
            .detached_summary
            .write()
            .unwrap_or_else(PoisonError::into_inner) = host.summary();
        *self.host.write().unwrap_or_else(PoisonError::into_inner) = Some(host);
    }

    /// Returns the attached strongly-typed [`WidgetsHostHandle`], if any.
    #[must_use]
    pub fn host(&self) -> Option<WidgetsHostHandle> {
        self.host
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the latest [`WidgetRuntimeSummary`].
    #[must_use]
    pub fn summary(&self) -> WidgetRuntimeSummary {
        if let Some(host) = self.host() {
            return host.summary();
        }
        self.detached_summary
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns `true` when [`ShellFeature::init`] has run and [`ShellFeature::shutdown`] has not.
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

    /// Returns the most recent command consumed by [`WidgetsFeature`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<WidgetsHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record_command(&self, cmd: WidgetsHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(cmd);
    }

    fn handle_custom_command(&self, verb: &str, payload: &str) -> CommandHandled {
        let host = self.host();
        match verb {
            WIDGETS_VERB_OPEN_GALLERY => {
                let nc = matches!(
                    payload.trim().to_ascii_lowercase().as_str(),
                    "nc" | "notifications" | "true" | "1"
                );
                if let Some(h) = host {
                    h.open_gallery(nc);
                }
                self.record_command(WidgetsHandledCommand::OpenGallery { nc });
                CommandHandled::Handled
            }
            WIDGETS_VERB_OPEN_WORKSHOP => {
                if let Some(h) = host {
                    h.open_gallery_workshop();
                }
                self.record_command(WidgetsHandledCommand::OpenWorkshop);
                CommandHandled::Handled
            }
            WIDGETS_VERB_OPEN_ISLAND_STUDIO => {
                if let Some(h) = host {
                    h.open_gallery_island();
                }
                self.record_command(WidgetsHandledCommand::OpenIslandStudio);
                CommandHandled::Handled
            }
            WIDGETS_VERB_TOGGLE_DESKTOP => {
                let show = if let Some(h) = host {
                    h.toggle_desktop_widgets()
                } else {
                    let mut sum = self
                        .detached_summary
                        .write()
                        .unwrap_or_else(PoisonError::into_inner);
                    sum.show_desktop_widgets = !sum.show_desktop_widgets;
                    sum.show_desktop_widgets
                };
                self.record_command(WidgetsHandledCommand::ToggleDesktop { show });
                CommandHandled::Handled
            }
            WIDGETS_VERB_TOGGLE_DEV_MODE => {
                let dev_mode = if let Some(h) = host {
                    h.toggle_dev_mode()
                } else {
                    let mut sum = self
                        .detached_summary
                        .write()
                        .unwrap_or_else(PoisonError::into_inner);
                    sum.dev_mode = !sum.dev_mode;
                    sum.dev_mode
                };
                self.record_command(WidgetsHandledCommand::ToggleDevMode { dev_mode });
                CommandHandled::Handled
            }
            WIDGETS_VERB_RELOAD_ALL => {
                if let Some(h) = host {
                    h.reload_all();
                }
                self.record_command(WidgetsHandledCommand::ReloadAll);
                CommandHandled::Handled
            }
            WIDGETS_VERB_SYNC_ISLAND_MOUNTS => {
                if let Some(h) = host {
                    h.sync_island_plugin_mounts_from_bridge();
                }
                self.record_command(WidgetsHandledCommand::SyncIslandMounts);
                CommandHandled::Handled
            }
            WIDGETS_VERB_SET_APPEARANCE_POLICY => {
                let Some(policy) = parse_appearance_policy(payload) else {
                    return CommandHandled::Ignored;
                };
                if let Some(h) = host {
                    h.set_appearance_policy(policy);
                } else {
                    self.detached_summary
                        .write()
                        .unwrap_or_else(PoisonError::into_inner)
                        .appearance_policy = policy;
                }
                self.record_command(WidgetsHandledCommand::SetAppearancePolicy(policy));
                CommandHandled::Handled
            }
            WIDGETS_VERB_POPULATE_EMPTY => {
                if let Some(h) = host {
                    h.populate_empty_desktop();
                }
                self.record_command(WidgetsHandledCommand::PopulateEmptyDesktop);
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }
}

impl ShellFeature for WidgetsFeature {
    fn id(&self) -> FeatureId {
        WIDGETS_FEATURE_ID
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
            AppCommand::OpenWindow(WindowSurfaceKind::WidgetGallery) => {
                if let Some(h) = self.host() {
                    h.open_gallery(false);
                }
                self.record_command(WidgetsHandledCommand::OpenGallery { nc: false });
                CommandHandled::Handled
            }
            AppCommand::SyncSettings(settings) => {
                self.on_settings_changed(settings);
                self.record_command(WidgetsHandledCommand::SyncSettings);
                CommandHandled::Ignored
            }
            AppCommand::DisplayTopologyChanged(topology) => {
                self.on_display_topology_changed(topology);
                CommandHandled::Ignored
            }
            AppCommand::ScreenshotYield { active, .. } => {
                self.screenshot_yield_active.store(*active, Ordering::Release);
                if let Some(h) = self.host() {
                    h.set_allow_screenshots(!*active && h.bridge().allow_screenshots());
                }
                self.record_command(WidgetsHandledCommand::ScreenshotYield { active: *active });
                CommandHandled::Ignored
            }
            AppCommand::SetLocale(locale) => {
                if let Some(h) = self.host() {
                    h.refresh_locale(*locale);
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
            } if *feature == WIDGETS_FEATURE_ID => {
                self.handle_custom_command(verb.as_str(), payload.as_str())
            }
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        let prev = {
            let mut guard = self
                .latest_settings
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *guard, Arc::clone(settings))
        };
        let first_sync = !self.settings_synced.swap(true, Ordering::AcqRel);
        let allow_changed =
            first_sync || prev.dock_allow_screenshots != settings.dock_allow_screenshots;
        let island_changed = first_sync
            || prev.preferences.island.enabled != settings.preferences.island.enabled
            || prev.preferences.island.mounted_plugins
                != settings.preferences.island.mounted_plugins
            || prev.preferences.island.detached_plugins
                != settings.preferences.island.detached_plugins;
        if !allow_changed && !island_changed {
            return;
        }
        let Some(h) = self.host() else {
            return;
        };
        let allow_screenshots = settings.dock_allow_screenshots
            && !self.screenshot_yield_active.load(Ordering::Acquire);
        let apply = move |ctrl: &mut crate::host::DesktopWidgetsController,
                          bridge: &dyn crate::host::WidgetsHostBridge| {
            if allow_changed {
                ctrl.set_allow_screenshots(allow_screenshots);
            }
            if island_changed {
                ctrl.sync_island_plugin_mounts_from_bridge(bridge);
            }
        };
        match h.try_lock() {
            Ok(mut ctrl) => apply(&mut ctrl, h.bridge().as_ref()),
            Err(TryLockError::Poisoned(e)) => apply(&mut e.into_inner(), h.bridge().as_ref()),
            Err(TryLockError::WouldBlock) => {
                let weak = h.downgrade();
                h.bridge().run_on_ui_thread(Box::new(move || {
                    let Some(host) = weak.upgrade() else {
                        return;
                    };
                    match host.try_lock() {
                        Ok(mut ctrl) => apply(&mut ctrl, host.bridge().as_ref()),
                        Err(TryLockError::Poisoned(e)) => {
                            apply(&mut e.into_inner(), host.bridge().as_ref());
                        }
                        Err(TryLockError::WouldBlock) => {
                            let weak_bg = host.downgrade();
                            host.bridge().submit_mta(Box::new(move || {
                                if let Some(host_bg) = weak_bg.upgrade() {
                                    let mut ctrl = host_bg.lock();
                                    apply(&mut ctrl, host_bg.bridge().as_ref());
                                }
                            }));
                        }
                    }
                }));
            }
        }
    }

    fn on_display_topology_changed(&self, topology: &DisplayTopology) {
        *self
            .latest_topology
            .write()
            .unwrap_or_else(PoisonError::into_inner) = topology.clone();
        if let (Some(h), Some(primary)) = (self.host(), topology.primary()) {
            let scale = primary.scale.max(0.5);
            let work_area_dip = [
                0.0,
                0.0,
                (primary.work_area_px.width as f32 / scale).max(800.0),
                (primary.work_area_px.height as f32 / scale).max(600.0),
            ];
            h.on_display_layout_changed(
                work_area_dip,
                (primary.work_area_px.x, primary.work_area_px.y),
                scale,
            );
        }
        self.record_command(WidgetsHandledCommand::DisplayTopologyChanged {
            generation: topology.generation,
        });
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        self.shutdown_called.store(true, Ordering::Release);
        if let Some(h) = self.host() {
            h.shutdown();
        }
    }
}

impl SettingsContributor for WidgetsFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Desktop
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        build_settings_nav_items(locale)
    }

    fn owns_page(&self, page_id: &str) -> bool {
        page_id == WIDGETS_SETTINGS_PAGE_GENERAL
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        if page_id != WIDGETS_SETTINGS_PAGE_GENERAL {
            return el().key("feat-widgets-settings-unknown");
        }
        let summary = self.summary();
        render_widgets_settings_page(ctx, &summary)
    }
}

fn parse_appearance_policy(raw: &str) -> Option<WidgetAppearancePolicy> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(WidgetAppearancePolicy::Auto),
        "full" | "full_color" => Some(WidgetAppearancePolicy::AlwaysFullColor),
        "vibrant" => Some(WidgetAppearancePolicy::AlwaysVibrant),
        "clear" => Some(WidgetAppearancePolicy::AlwaysClear),
        "tinted" => Some(WidgetAppearancePolicy::AlwaysTinted),
        _ => None,
    }
}

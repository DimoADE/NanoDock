//! Layer 2 microkernel integration for NanoIsland: [`IslandFeature`] implementing
//! [`nano_shell_api::ShellFeature`] and [`nano_shell_api::SettingsContributor`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::tokens::ControlSize;
use nano_config::{ShellSettings, ShortcutAction};
use nano_i18n::UiLocale;
use nano_i18n::island::{card_label, common_labels, loc4};
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx, IslandPluginAction, SettingsContributor, SettingsGroup, SettingsNavItem,
    SettingsRenderCtx, ShellFeature, WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, row, text};
use shell_island_core::LiveActivityEntry;

use crate::host::IslandHostHandle;
use crate::plugin_registry::{IslandPluginRegistry, IslandSnapshotCache};

/// Stable Layer 2 microkernel [`FeatureId`] identifying NanoIsland (`feat.island`).
pub const ISLAND_FEATURE_ID: FeatureId = FeatureId::new("feat.island");

/// Settings page identifier for NanoIsland preferences.
pub const ISLAND_SETTINGS_PAGE_GENERAL: &str = "island.general";

/// Custom command verb toggling NanoIsland visibility.
pub const ISLAND_VERB_TOGGLE: &str = "toggle";

/// Custom command verb opening the NanoIsland Component Library / Gallery.
pub const ISLAND_VERB_OPEN_GALLERY: &str = "open_gallery";

/// Custom command verb dynamically routing an [`IslandPluginAction`] via payload JSON
/// (`{"plugin_key":"...","verb":"...","payload":"..."}`).
pub const ISLAND_VERB_ROUTE_PLUGIN_ACTION: &str = "route_plugin_action";

/// Custom command verb updating a card's enabled state (`"<card_id>=true|false"`).
pub const ISLAND_VERB_SET_CARD_ENABLED: &str = "set_card_enabled";

/// Custom command verb recalling all detached floating island cards back into the main bar.
pub const ISLAND_VERB_RECALL_DETACHED: &str = "recall_detached";

/// Custom command verb pushing/updating a [`LiveActivityEntry`] via JSON payload.
pub const ISLAND_VERB_PUSH_LIVE_ACTIVITY: &str = "push_live_activity";

/// Custom command verb finishing a live activity (`payload` = `task_id`).
pub const ISLAND_VERB_FINISH_LIVE_ACTIVITY: &str = "finish_live_activity";

/// Custom command verb ingesting an IM notification via JSON payload.
pub const ISLAND_VERB_INGEST_IM_NOTIFICATION: &str = "ingest_im_notification";

/// Custom command verb ingesting an IM window flash via JSON payload.
pub const ISLAND_VERB_INGEST_IM_WINDOW_FLASH: &str = "ingest_im_window_flash";

/// Last command consumed by [`IslandFeature`], observable in diagnostics and tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IslandHandledCommand {
    OpenIsland,
    CloseIsland,
    ToggleIsland { visible: bool },
    OpenGallery,
    RoutePluginAction { plugin_key: String, verb: String },
    SetCardEnabled { card_id: String, enabled: bool },
    RecallDetached,
    PushLiveActivity { task_id: String },
    FinishLiveActivity { task_id: String },
    IngestImNotification { app_id: String },
    IngestImWindowFlash { hwnd: isize },
    SyncSettings,
    DisplayTopologyChanged { generation: u64 },
    ScreenshotYield { active: bool },
}

#[derive(serde::Deserialize)]
struct RoutePluginActionPayload {
    plugin_key: String,
    verb: String,
    #[serde(default)]
    payload: String,
}

#[derive(serde::Deserialize)]
struct ImNotificationPayload {
    app_id: String,
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default = "default_emit_alert")]
    emit_alert: bool,
}

fn default_emit_alert() -> bool {
    true
}

#[derive(serde::Deserialize)]
struct ImWindowFlashPayload {
    hwnd: isize,
    app_id_or_exe: String,
    #[serde(default)]
    title: String,
}

type ShutdownHook = Arc<dyn Fn() + Send + Sync>;

/// Self-contained Layer 3 vertical feature for NanoIsland (`feat.island`).
///
/// Owns the data-driven [`IslandPluginRegistry`] and revision-diff [`IslandSnapshotCache`],
/// optionally binds a live strongly-typed [`IslandHostHandle`], routes `AppCommand`s targeting
/// [`WindowSurfaceKind::Island`] or [`ISLAND_FEATURE_ID`], contributes localized Settings UI,
/// and tears down registered hooks cleanly.
pub struct IslandFeature {
    registry: Arc<IslandPluginRegistry>,
    snapshot_cache: Arc<IslandSnapshotCache>,
    host_handle: RwLock<Option<Arc<IslandHostHandle>>>,
    latest_settings: RwLock<Arc<ShellSettings>>,
    latest_topology: RwLock<DisplayTopology>,
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    visible: AtomicBool,
    screenshot_yielded: AtomicBool,
    last_command: Mutex<Option<IslandHandledCommand>>,
    on_shutdown: Mutex<Option<ShutdownHook>>,
}

impl Default for IslandFeature {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandFeature {
    /// Creates an [`IslandFeature`] with a fresh [`IslandPluginRegistry`] and
    /// [`IslandSnapshotCache`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_registry(
            Arc::new(IslandPluginRegistry::new()),
            Arc::new(IslandSnapshotCache::new()),
        )
    }

    /// Creates an [`IslandFeature`] backed by a caller-supplied [`IslandPluginRegistry`] and
    /// [`IslandSnapshotCache`].
    #[must_use]
    pub fn with_registry(
        registry: Arc<IslandPluginRegistry>,
        snapshot_cache: Arc<IslandSnapshotCache>,
    ) -> Self {
        Self {
            registry,
            snapshot_cache,
            host_handle: RwLock::new(None),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            visible: AtomicBool::new(false),
            screenshot_yielded: AtomicBool::new(false),
            last_command: Mutex::new(None),
            on_shutdown: Mutex::new(None),
        }
    }

    /// Binds a live strongly-typed [`IslandHostHandle`] so [`ShellFeature::handle_command`] and
    /// lifecycle callbacks route directly to the mounted NanoIsland host controller & module hub.
    pub fn bind_host_handle(&self, handle: Arc<IslandHostHandle>) {
        *self
            .host_handle
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(handle);
    }

    /// Returns the currently bound [`IslandHostHandle`], if any.
    #[must_use]
    pub fn host_handle(&self) -> Option<Arc<IslandHostHandle>> {
        self.host_handle
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the shared [`IslandPluginRegistry`].
    #[inline]
    #[must_use]
    pub fn registry(&self) -> &Arc<IslandPluginRegistry> {
        &self.registry
    }

    /// Returns the shared revision-diff [`IslandSnapshotCache`].
    #[inline]
    #[must_use]
    pub fn snapshot_cache(&self) -> &Arc<IslandSnapshotCache> {
        &self.snapshot_cache
    }

    /// Registers a callback executed during [`ShellFeature::shutdown`].
    pub fn set_on_shutdown<F>(&self, hook: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *self
            .on_shutdown
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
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

    /// Returns whether the NanoIsland surface is currently toggled visible.
    #[inline]
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }

    /// Returns whether NanoIsland is currently yielding for an active screenshot capture.
    #[inline]
    #[must_use]
    pub fn is_screenshot_yielded(&self) -> bool {
        self.screenshot_yielded.load(Ordering::Acquire)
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

    /// Returns the most recent command consumed by [`IslandFeature`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<IslandHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record_command(&self, cmd: IslandHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(cmd);
    }

    fn handle_custom_command(
        &self,
        verb: &str,
        payload: &str,
        ctx: &FeatureRuntimeCtx,
    ) -> CommandHandled {
        match verb {
            ISLAND_VERB_TOGGLE => {
                let next = !self.visible.load(Ordering::Acquire);
                self.visible.store(next, Ordering::Release);
                if let Some(host) = self.host_handle() {
                    host.toggle();
                }
                self.record_command(IslandHandledCommand::ToggleIsland { visible: next });
                CommandHandled::Handled
            }
            ISLAND_VERB_OPEN_GALLERY => {
                if let Some(host) = self.host_handle() {
                    host.open_gallery();
                }
                self.record_command(IslandHandledCommand::OpenGallery);
                CommandHandled::Handled
            }
            ISLAND_VERB_RECALL_DETACHED => {
                if let Some(host) = self.host_handle() {
                    host.recall_all_detached();
                }
                self.record_command(IslandHandledCommand::RecallDetached);
                CommandHandled::Handled
            }
            ISLAND_VERB_ROUTE_PLUGIN_ACTION => {
                let Ok(parsed) = serde_json::from_str::<RoutePluginActionPayload>(payload) else {
                    return CommandHandled::Ignored;
                };
                let action = IslandPluginAction::new(parsed.verb.clone(), parsed.payload);
                if self
                    .registry
                    .route_action(&parsed.plugin_key, &action, ctx)
                    .is_ok()
                {
                    if let Some(host) = self.host_handle() {
                        host.module_hub().push_snapshot_to_ui();
                    }
                    self.record_command(IslandHandledCommand::RoutePluginAction {
                        plugin_key: parsed.plugin_key,
                        verb: parsed.verb,
                    });
                    CommandHandled::Handled
                } else {
                    CommandHandled::Ignored
                }
            }
            ISLAND_VERB_SET_CARD_ENABLED => self.handle_set_card_enabled(payload),
            ISLAND_VERB_PUSH_LIVE_ACTIVITY => {
                let Ok(entry) = serde_json::from_str::<LiveActivityEntry>(payload) else {
                    return CommandHandled::Ignored;
                };
                let task_id = entry.task_id.clone();
                if let Some(host) = self.host_handle() {
                    host.push_live_activity(entry);
                }
                self.record_command(IslandHandledCommand::PushLiveActivity { task_id });
                CommandHandled::Handled
            }
            ISLAND_VERB_FINISH_LIVE_ACTIVITY => {
                let task_id = payload.trim().to_owned();
                if task_id.is_empty() {
                    return CommandHandled::Ignored;
                }
                if let Some(host) = self.host_handle() {
                    host.finish_live_activity(&task_id);
                }
                self.record_command(IslandHandledCommand::FinishLiveActivity { task_id });
                CommandHandled::Handled
            }
            ISLAND_VERB_INGEST_IM_NOTIFICATION => {
                let Ok(parsed) = serde_json::from_str::<ImNotificationPayload>(payload) else {
                    return CommandHandled::Ignored;
                };
                if let Some(host) = self.host_handle() {
                    host.ingest_im_notification_ex(
                        &parsed.app_id,
                        &parsed.app_name,
                        &parsed.title,
                        &parsed.body,
                        parsed.emit_alert,
                    );
                }
                self.record_command(IslandHandledCommand::IngestImNotification {
                    app_id: parsed.app_id,
                });
                CommandHandled::Handled
            }
            ISLAND_VERB_INGEST_IM_WINDOW_FLASH => {
                let Ok(parsed) = serde_json::from_str::<ImWindowFlashPayload>(payload) else {
                    return CommandHandled::Ignored;
                };
                if let Some(host) = self.host_handle() {
                    host.ingest_im_window_flash(parsed.hwnd, &parsed.app_id_or_exe, &parsed.title);
                }
                self.record_command(IslandHandledCommand::IngestImWindowFlash {
                    hwnd: parsed.hwnd,
                });
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }

    fn handle_set_card_enabled(&self, payload: &str) -> CommandHandled {
        let Some((card_id, raw_bool)) = payload.split_once('=') else {
            return CommandHandled::Ignored;
        };
        let enabled = match raw_bool.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "on" => true,
            "false" | "0" | "off" => false,
            _ => return CommandHandled::Ignored,
        };
        let trimmed_id = card_id.trim().to_owned();
        if trimmed_id.is_empty() {
            return CommandHandled::Ignored;
        }
        let mut settings = (*self.latest_settings()).clone();
        settings
            .preferences
            .island
            .set_card_enabled(&trimmed_id, enabled);
        let updated_island_prefs = settings.preferences.island.clone();
        *self
            .latest_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(settings);
        self.snapshot_cache.invalidate();
        if let Some(host) = self.host_handle() {
            host.sync_preferences(&updated_island_prefs);
        }
        self.record_command(IslandHandledCommand::SetCardEnabled {
            card_id: trimmed_id,
            enabled,
        });
        CommandHandled::Handled
    }
}

impl ShellFeature for IslandFeature {
    fn id(&self) -> FeatureId {
        ISLAND_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        crate::ui::register_gallery_island_ui();
        self.shutdown_called.store(false, Ordering::Release);
        self.initialized.store(true, Ordering::Release);
        self.visible
            .store(ctx.settings.preferences.island.enabled, Ordering::Release);
        self.on_settings_changed(&ctx.settings);
        self.on_display_topology_changed(&ctx.topology);
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::Island) => {
                self.visible.store(true, Ordering::Release);
                if let Some(host) = self.host_handle() {
                    let mut prefs = self.latest_settings().preferences.island.clone();
                    prefs.enabled = true;
                    host.sync_preferences(&prefs);
                }
                self.record_command(IslandHandledCommand::OpenIsland);
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::Island) => {
                self.visible.store(false, Ordering::Release);
                if let Some(host) = self.host_handle() {
                    let mut prefs = self.latest_settings().preferences.island.clone();
                    prefs.enabled = false;
                    host.sync_preferences(&prefs);
                }
                self.record_command(IslandHandledCommand::CloseIsland);
                CommandHandled::Handled
            }
            AppCommand::ToggleWindow(WindowSurfaceKind::Island)
            | AppCommand::TriggerShortcut {
                action: ShortcutAction::ToggleIsland,
            } => {
                let next = !self.visible.load(Ordering::Acquire);
                self.visible.store(next, Ordering::Release);
                if let Some(host) = self.host_handle() {
                    host.toggle();
                }
                self.record_command(IslandHandledCommand::ToggleIsland { visible: next });
                CommandHandled::Handled
            }
            AppCommand::SyncSettings(settings) => {
                self.on_settings_changed(settings);
                self.record_command(IslandHandledCommand::SyncSettings);
                CommandHandled::Ignored
            }
            AppCommand::DisplayTopologyChanged(topology) => {
                self.on_display_topology_changed(topology);
                CommandHandled::Ignored
            }
            AppCommand::ScreenshotYield { active, .. } => {
                self.screenshot_yielded.store(*active, Ordering::Release);
                if let Some(host) = self.host_handle() {
                    host.apply_screenshot_yield(*active, None);
                }
                self.record_command(IslandHandledCommand::ScreenshotYield { active: *active });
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
            } if *feature == ISLAND_FEATURE_ID => self.handle_custom_command(verb, payload, ctx),
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        let prev = self.latest_settings();
        let changed = prev.preferences.island != settings.preferences.island;
        if changed {
            self.snapshot_cache.invalidate();
        }
        *self
            .latest_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::clone(settings);
        if changed && let Some(host) = self.host_handle() {
            host.sync_preferences(&settings.preferences.island);
        }
    }

    fn on_display_topology_changed(&self, topology: &DisplayTopology) {
        *self
            .latest_topology
            .write()
            .unwrap_or_else(PoisonError::into_inner) = topology.clone();
        if let Some(host) = self.host_handle() {
            host.on_display_topology_changed();
        }
        self.record_command(IslandHandledCommand::DisplayTopologyChanged {
            generation: topology.generation,
        });
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        self.shutdown_called.store(true, Ordering::Release);
        self.visible.store(false, Ordering::Release);
        if let Some(host) = self.host_handle() {
            host.shutdown();
        }
        let hook = self
            .on_shutdown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(cb) = hook {
            cb();
        }
    }
}

impl SettingsContributor for IslandFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Island
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        let common = common_labels(locale);
        let keywords: Vec<String> = match locale {
            UiLocale::ZhCn => vec!["灵动岛", "胶囊", "歌词", "插件", "island", "notch"],
            UiLocale::ZhTw => vec!["靈動島", "膠囊", "歌詞", "外掛", "island", "notch"],
            UiLocale::ZhHk => vec!["靈動島", "膠囊", "歌詞", "外掛", "island", "notch"],
            UiLocale::EnUs => vec!["island", "nanoisland", "notch", "lyrics", "plugins", "hub"],
        }
        .into_iter()
        .map(str::to_owned)
        .collect();

        vec![SettingsNavItem {
            page_id: ISLAND_SETTINGS_PAGE_GENERAL.to_owned(),
            group: SettingsGroup::Island,
            order: 10,
            title: common.island_title.to_owned(),
            subtitle: Some(common.island_subtitle.to_owned()),
            icon_name: "capsule.tophalf.filled".to_owned(),
            keywords,
        }]
    }

    fn owns_page(&self, page_id: &str) -> bool {
        page_id == ISLAND_SETTINGS_PAGE_GENERAL
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        if page_id != ISLAND_SETTINGS_PAGE_GENERAL {
            return el().key("feat-island-settings-unknown");
        }
        let common = common_labels(ctx.locale);
        let theme = MacTheme {
            dark: ctx.dark,
            reduce_transparency: ctx.reduce_transparency,
            reduce_motion: ctx.reduce_motion,
            ..Default::default()
        };
        let entries = self
            .registry
            .gallery_entries(&ctx.settings.preferences.island);
        let emit_ctx = ctx.clone();
        let toggle_label = loc4(
            ctx.locale,
            "切换灵动岛",
            "切換靈動島",
            "切換靈動島",
            "Toggle NanoIsland",
        );
        let toggle_btn = MacButton::new(toggle_label)
            .key("feat-island-settings-toggle-btn")
            .role(ButtonRole::Prominent)
            .size(ControlSize::Small)
            .build(&theme)
            .hit()
            .on_press(TxHandler::any(move |_tx| {
                let _ = emit_ctx.emit(AppCommand::ToggleWindow(WindowSurfaceKind::Island));
            }));

        let mut list = col().key("feat-island-settings-plugin-list").gap(6.0);
        if entries.is_empty() {
            list = list.child(text(common.not_configured).font(TextStyle::new(12.0, 450.0)));
        } else {
            for entry in entries {
                let title = card_label(ctx.locale, &entry.plugin_key)
                    .map(str::to_owned)
                    .unwrap_or(entry.display_name);
                let state = if entry.enabled {
                    common.enabled
                } else {
                    common.disabled
                };
                list = list.child(
                    row()
                        .key(format!("feat-island-settings-plugin-{}", entry.plugin_key))
                        .gap(8.0)
                        .child(text(title).font(TextStyle::new(12.0, 560.0)))
                        .child(text(state).font(TextStyle::new(11.0, 450.0))),
                );
            }
        }

        col()
            .key("feat-island-settings-page")
            .w_full()
            .px(16.0)
            .py(16.0)
            .gap(12.0)
            .child(
                row()
                    .key("feat-island-settings-header")
                    .gap(10.0)
                    .child(text(common.island_title).font(TextStyle::new(16.0, 680.0)))
                    .child(toggle_btn),
            )
            .child(text(common.island_subtitle).font(TextStyle::new(12.0, 450.0)))
            .child(list)
    }
}

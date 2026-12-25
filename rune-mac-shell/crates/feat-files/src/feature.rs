//! Layer 2 microkernel integration for NanoFiles: [`FilesFeature`] implementing
//! [`nano_shell_api::ShellFeature`] and [`nano_shell_api::SettingsContributor`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx,
    ShellFeature, WindowSurfaceKind,
};
use rune::{El, el};
use serde::Deserialize;

use crate::host::FilesHostHandle;
use crate::settings_view::{build_settings_nav_items, render_files_settings_page};

/// Stable Layer 2 microkernel [`FeatureId`] identifying NanoFiles (`feat.files`).
pub const FILES_FEATURE_ID: FeatureId = FeatureId::new("feat.files");

/// Settings page identifier for NanoFiles general preferences.
pub const FILES_SETTINGS_PAGE_GENERAL: &str = "files.general";

/// Custom command verb opening NanoFiles at an optional path.
pub const FILES_VERB_OPEN: &str = "open";

/// Custom command verb always spawning a new NanoFiles window.
pub const FILES_VERB_OPEN_NEW: &str = "open_new";

/// Custom command verb revealing a target file or folder inside its parent directory.
pub const FILES_VERB_REVEAL: &str = "reveal";

/// Custom command verb toggling NanoFiles visibility.
pub const FILES_VERB_TOGGLE: &str = "toggle";

/// Custom command verb closing all open NanoFiles windows.
pub const FILES_VERB_CLOSE: &str = "close";

/// Last command consumed by [`FilesFeature`], observable in diagnostics and headless unit tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesHandledCommand {
    Open { path: Option<String> },
    OpenNew { path: Option<String> },
    Reveal { dir: String, select: Option<String> },
    Close,
    Toggle { path: Option<String> },
    SyncSettings,
    DisplayTopologyChanged { generation: u64 },
}

#[derive(Deserialize)]
struct RevealPayload {
    dir: String,
    #[serde(default)]
    select: Option<String>,
}

/// Self-contained Layer 3 vertical feature for NanoFiles (`feat.files`).
///
/// Implements [`ShellFeature`] and [`SettingsContributor`] with zero direct coupling to
/// `feat-archive`, `feat-search`, or `ShellRuntime`.
pub struct FilesFeature {
    host: RwLock<Option<FilesHostHandle>>,
    latest_settings: RwLock<Arc<ShellSettings>>,
    latest_topology: RwLock<DisplayTopology>,
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    last_command: Mutex<Option<FilesHandledCommand>>,
}

impl Default for FilesFeature {
    fn default() -> Self {
        Self::detached()
    }
}

impl FilesFeature {
    /// Creates a [`FilesFeature`] bound to a live or headless [`FilesHostHandle`].
    #[must_use]
    pub fn new(host: FilesHostHandle) -> Self {
        Self {
            host: RwLock::new(Some(host)),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Creates a detached [`FilesFeature`] without a mounted Rune window host (useful for
    /// early microkernel registration, Settings rendering, and contract tests).
    #[must_use]
    pub fn detached() -> Self {
        Self {
            host: RwLock::new(None),
            latest_settings: RwLock::new(Arc::new(ShellSettings::default())),
            latest_topology: RwLock::new(DisplayTopology::default()),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            last_command: Mutex::new(None),
        }
    }

    /// Attaches or replaces the underlying [`FilesHostHandle`] and syncs latest settings.
    pub fn attach_host(&self, host: FilesHostHandle) {
        if self.initialized.load(Ordering::Acquire) {
            let settings = self.latest_settings();
            host.apply_preferences(&settings.preferences.files);
            host.apply_archive_enabled(settings.preferences.archive.enabled);
        }
        *self.host.write().unwrap_or_else(PoisonError::into_inner) = Some(host);
    }

    /// Returns a cloned [`FilesHostHandle`] when attached.
    #[must_use]
    pub fn host(&self) -> Option<FilesHostHandle> {
        self.host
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

    /// Returns the most recently observed [`DisplayTopology`] snapshot.
    #[must_use]
    pub fn latest_topology(&self) -> DisplayTopology {
        self.latest_topology
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the most recent command consumed by [`FilesFeature`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<FilesHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record_command(&self, cmd: FilesHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(cmd);
    }

    fn handle_custom_command(&self, verb: &str, payload: &str) -> CommandHandled {
        let host = self.host();
        match verb {
            FILES_VERB_OPEN => {
                let path = parse_optional_path(payload);
                if let Some(h) = host {
                    h.open_files(path.as_deref().map(PathBuf::from));
                }
                self.record_command(FilesHandledCommand::Open { path });
                CommandHandled::Handled
            }
            FILES_VERB_OPEN_NEW => {
                let path = parse_optional_path(payload);
                if let Some(h) = host {
                    h.open_new_files(path.as_deref().map(PathBuf::from));
                }
                self.record_command(FilesHandledCommand::OpenNew { path });
                CommandHandled::Handled
            }
            FILES_VERB_REVEAL => {
                let Some(req) = parse_reveal_payload(payload) else {
                    return CommandHandled::Ignored;
                };
                if let Some(h) = host {
                    h.reveal_in_files(
                        PathBuf::from(&req.dir),
                        req.select.as_deref().map(PathBuf::from),
                    );
                }
                self.record_command(FilesHandledCommand::Reveal {
                    dir: req.dir,
                    select: req.select,
                });
                CommandHandled::Handled
            }
            FILES_VERB_TOGGLE => {
                let path = parse_optional_path(payload);
                if let Some(h) = host {
                    h.toggle_window(path.as_deref().map(PathBuf::from));
                }
                self.record_command(FilesHandledCommand::Toggle { path });
                CommandHandled::Handled
            }
            FILES_VERB_CLOSE => {
                if let Some(h) = host {
                    h.close_window();
                }
                self.record_command(FilesHandledCommand::Close);
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }
}

impl ShellFeature for FilesFeature {
    fn id(&self) -> FeatureId {
        FILES_FEATURE_ID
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
            AppCommand::OpenWindow(WindowSurfaceKind::Files { path }) => {
                if let Some(h) = self.host() {
                    h.open_files(path.as_deref().map(PathBuf::from));
                }
                self.record_command(FilesHandledCommand::Open { path: path.clone() });
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::Files { .. }) => {
                if let Some(h) = self.host() {
                    h.close_window();
                }
                self.record_command(FilesHandledCommand::Close);
                CommandHandled::Handled
            }
            AppCommand::ToggleWindow(WindowSurfaceKind::Files { path }) => {
                if let Some(h) = self.host() {
                    h.toggle_window(path.as_deref().map(PathBuf::from));
                }
                self.record_command(FilesHandledCommand::Toggle { path: path.clone() });
                CommandHandled::Handled
            }
            AppCommand::SyncSettings(settings) => {
                self.on_settings_changed(settings);
                self.record_command(FilesHandledCommand::SyncSettings);
                // Return Ignored so sibling features also observe global settings sync.
                CommandHandled::Ignored
            }
            AppCommand::DisplayTopologyChanged(topology) => {
                self.on_display_topology_changed(topology);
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
            } if *feature == FILES_FEATURE_ID => {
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
        if let Some(host) = self.host() {
            host.apply_preferences(&settings.preferences.files);
            host.apply_archive_enabled(settings.preferences.archive.enabled);
        }
    }

    fn on_display_topology_changed(&self, topology: &DisplayTopology) {
        *self
            .latest_topology
            .write()
            .unwrap_or_else(PoisonError::into_inner) = topology.clone();
        self.record_command(FilesHandledCommand::DisplayTopologyChanged {
            generation: topology.generation,
        });
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        self.shutdown_called.store(true, Ordering::Release);
        if let Some(host) = self.host() {
            host.shutdown();
        }
    }
}

impl SettingsContributor for FilesFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Productivity
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        build_settings_nav_items(locale)
    }

    fn owns_page(&self, page_id: &str) -> bool {
        page_id == FILES_SETTINGS_PAGE_GENERAL
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        if page_id != FILES_SETTINGS_PAGE_GENERAL {
            return el().key("feat-files-settings-unknown");
        }
        let prefs = self.latest_settings().preferences.files.clone();
        render_files_settings_page(ctx, &prefs)
    }
}

fn parse_optional_path(payload: &str) -> Option<String> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(p) = val.get("path").and_then(|v| v.as_str())
        && !p.trim().is_empty()
    {
        return Some(p.trim().to_owned());
    }
    Some(trimmed.to_owned())
}

fn parse_reveal_payload(payload: &str) -> Option<RevealPayload> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<RevealPayload>(trimmed)
        && !parsed.dir.trim().is_empty()
    {
        return Some(parsed);
    }
    Some(RevealPayload {
        dir: trimmed.to_owned(),
        select: None,
    })
}

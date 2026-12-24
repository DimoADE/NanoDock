//! Contract #6: [`IslandCardPlugin`] NanoIsland live-activity card plugin contract.

use std::fmt;

use nano_i18n::UiLocale;
use rune::El;

use crate::command::{AppCommand, CommandDispatchFn, FeatureError, FeatureId, FeatureRuntimeCtx};

/// Structured error returned by [`IslandCardPlugin::handle_action`] or registry island routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IslandError {
    /// The referenced island plugin is not registered.
    NotFound(FeatureId),
    /// The plugin does not recognize or cannot execute the requested action verb/payload.
    InvalidAction(String),
    /// The plugin has not finished initializing or lacks required live state.
    NotReady(String),
    /// The requested capability is unsupported by this plugin.
    Unsupported(String),
    /// Uncategorized internal plugin error.
    Internal(String),
}

impl fmt::Display for IslandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "island plugin `{id}` not found"),
            Self::InvalidAction(msg) => write!(f, "invalid island action: {msg}"),
            Self::NotReady(msg) => write!(f, "island plugin not ready: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported island capability: {msg}"),
            Self::Internal(msg) => write!(f, "island plugin error: {msg}"),
        }
    }
}

impl std::error::Error for IslandError {}

/// Visual scheduling priority of an [`IslandCardPlugin`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IslandCardPriority {
    Low,
    #[default]
    Normal,
    High,
    Urgent,
}

/// Static metadata describing a registered [`IslandCardPlugin`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandCardDescriptor {
    pub id: FeatureId,
    pub plugin_key: &'static str,
    pub display_name: String,
    pub default_priority: IslandCardPriority,
    pub supports_detach: bool,
    pub supports_live_activity: bool,
}

/// Lightweight read-only state snapshot polled by the NanoIsland host scheduler.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandCardSnapshot {
    pub revision: u64,
    pub visible: bool,
    pub active: bool,
    pub priority: IslandCardPriority,
    pub compact_title: String,
    pub compact_subtitle: Option<String>,
    /// Optional normalized progress (`0.0..=1.0`).
    pub progress: Option<f32>,
    pub badge_count: Option<u32>,
}

/// Action dispatched from NanoIsland UI controls into an [`IslandCardPlugin`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandPluginAction {
    pub verb: String,
    pub payload: String,
}

impl IslandPluginAction {
    /// Creates a new [`IslandPluginAction`].
    #[must_use]
    pub fn new(verb: impl Into<String>, payload: impl Into<String>) -> Self {
        Self {
            verb: verb.into(),
            payload: payload.into(),
        }
    }
}

/// Render context passed to [`IslandCardPlugin::render_compact`] and
/// [`IslandCardPlugin::render_expanded`].
#[derive(Clone)]
pub struct IslandRenderCtx {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub scale: f32,
    pub expanded: bool,
    pub width_dip: f32,
    pub height_dip: f32,
    dispatch: Option<CommandDispatchFn>,
}

impl IslandRenderCtx {
    /// Creates a new [`IslandRenderCtx`].
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        locale: UiLocale,
        dark: bool,
        reduce_transparency: bool,
        reduce_motion: bool,
        scale: f32,
        expanded: bool,
        width_dip: f32,
        height_dip: f32,
    ) -> Self {
        Self {
            locale,
            dark,
            reduce_transparency,
            reduce_motion,
            scale,
            expanded,
            width_dip,
            height_dip,
            dispatch: None,
        }
    }

    /// Attaches a command dispatcher callback for interactive island controls.
    #[must_use]
    pub fn with_dispatcher(mut self, dispatch: CommandDispatchFn) -> Self {
        self.dispatch = Some(dispatch);
        self
    }

    /// Enqueues an [`AppCommand`] when a host dispatcher is attached.
    pub fn emit(&self, cmd: AppCommand) -> Result<(), FeatureError> {
        match &self.dispatch {
            Some(dispatch) => dispatch(cmd),
            None => Err(FeatureError::Unavailable(
                "command dispatcher is not attached to IslandRenderCtx".to_string(),
            )),
        }
    }
}

impl fmt::Debug for IslandRenderCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IslandRenderCtx")
            .field("locale", &self.locale)
            .field("dark", &self.dark)
            .field("reduce_transparency", &self.reduce_transparency)
            .field("reduce_motion", &self.reduce_motion)
            .field("scale", &self.scale)
            .field("expanded", &self.expanded)
            .field("width_dip", &self.width_dip)
            .field("height_dip", &self.height_dip)
            .field("has_dispatcher", &self.dispatch.is_some())
            .finish()
    }
}

/// Microkernel contract for NanoIsland card plugins rendered in compact and expanded capsules.
pub trait IslandCardPlugin: Send + Sync {
    /// Static metadata describing this island card plugin.
    fn descriptor(&self) -> IslandCardDescriptor;

    /// Monotonic revision number incremented whenever card state changes.
    fn revision(&self) -> u64;

    /// Returns the latest lightweight snapshot for scheduling and compact status display.
    fn snapshot(&self) -> IslandCardSnapshot;

    /// Processes an interactive user action triggered inside the island card.
    fn handle_action(
        &self,
        action: &IslandPluginAction,
        ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError>;

    /// Renders the compact capsule Rune view, or `None` when not visible in compact mode.
    fn render_compact(&self, ctx: &IslandRenderCtx) -> Option<El>;

    /// Renders the expanded card Rune view, or `None` when no expanded view is provided.
    fn render_expanded(&self, ctx: &IslandRenderCtx) -> Option<El>;
}

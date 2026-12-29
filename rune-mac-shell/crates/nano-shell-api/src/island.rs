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

// ---------------------------------------------------------------------------
// Shared DropShelf <-> NanoIsland bidirectional sync contract (OP-P2-03)
// ---------------------------------------------------------------------------

/// Identifies which NanoDock surface originated a shared shelf mutation to prevent feedback loops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SharedShelfOrigin {
    NanoFiles,
    NanoIsland,
}

/// Lightweight cross-feature file entry synchronized between NanoFiles Drop Shelf and NanoIsland.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedShelfItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
}

/// Snapshot emitted by [`SharedShelfHub`] whenever either side mutates staged files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedShelfSnapshot {
    pub revision: u64,
    pub origin: SharedShelfOrigin,
    pub items: Vec<SharedShelfItem>,
}

/// Callback invoked whenever [`SharedShelfHub`] publishes a new shelf revision.
pub type SharedShelfListener = std::sync::Arc<dyn Fn(&SharedShelfSnapshot) + Send + Sync + 'static>;

/// Lock-safe, process-wide Layer 2 synchronization hub linking NanoFiles `DropShelf` and
/// NanoIsland `ShelfService` without coupling Tier 1 / Tier 3 crates directly (`OP-P2-03`).
#[derive(Default)]
pub struct SharedShelfHub {
    state: std::sync::RwLock<SharedShelfState>,
}

#[derive(Default)]
struct SharedShelfState {
    revision: u64,
    last_origin: Option<SharedShelfOrigin>,
    items: Vec<SharedShelfItem>,
    listeners: Vec<(u64, SharedShelfListener)>,
    next_listener_id: u64,
}

impl SharedShelfHub {
    /// Creates an empty [`SharedShelfHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the shared shelf list from `origin`, deduplicating by case-insensitive path key,
    /// and notifies all registered listeners outside the lock.
    pub fn replace_items(&self, origin: SharedShelfOrigin, items: Vec<SharedShelfItem>) -> u64 {
        let mut deduped = Vec::with_capacity(items.len());
        let mut seen = std::collections::HashSet::with_capacity(items.len());
        for item in items {
            let key = item.path.trim().to_ascii_lowercase();
            if !key.is_empty() && seen.insert(key) {
                deduped.push(item);
            }
        }
        let (snap, listeners) = {
            let mut guard = self
                .state
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if guard.items == deduped {
                return guard.revision;
            }
            guard.revision = guard.revision.saturating_add(1);
            guard.last_origin = Some(origin);
            guard.items = deduped;
            let snap = SharedShelfSnapshot {
                revision: guard.revision,
                origin,
                items: guard.items.clone(),
            };
            let listeners: Vec<SharedShelfListener> =
                guard.listeners.iter().map(|(_, cb)| std::sync::Arc::clone(cb)).collect();
            (snap, listeners)
        };
        for cb in listeners {
            cb(&snap);
        }
        snap.revision
    }

    /// Appends `items` into the shared shelf (deduplicating by case-insensitive path) and notifies listeners.
    pub fn push_items(&self, origin: SharedShelfOrigin, items: Vec<SharedShelfItem>) -> u64 {
        let mut merged = self.snapshot().items;
        merged.extend(items);
        self.replace_items(origin, merged)
    }

    /// Removes a single path from the shared shelf and notifies listeners when present.
    pub fn remove_path(&self, origin: SharedShelfOrigin, path: &str) -> u64 {
        let target = path.trim().to_ascii_lowercase();
        let filtered: Vec<SharedShelfItem> = self
            .snapshot()
            .items
            .into_iter()
            .filter(|i| i.path.trim().to_ascii_lowercase() != target)
            .collect();
        self.replace_items(origin, filtered)
    }

    /// Clears all shared shelf items.
    pub fn clear(&self, origin: SharedShelfOrigin) -> u64 {
        self.replace_items(origin, Vec::new())
    }

    /// Returns the latest snapshot of staged shelf items.
    #[must_use]
    pub fn snapshot(&self) -> SharedShelfSnapshot {
        let guard = self
            .state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        SharedShelfSnapshot {
            revision: guard.revision,
            origin: guard.last_origin.unwrap_or(SharedShelfOrigin::NanoFiles),
            items: guard.items.clone(),
        }
    }

    /// Registers a change listener and returns its subscription token.
    pub fn subscribe(&self, listener: SharedShelfListener) -> u64 {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.next_listener_id = guard.next_listener_id.saturating_add(1);
        let id = guard.next_listener_id;
        guard.listeners.push((id, listener));
        id
    }

    /// Unregisters a previously subscribed listener token.
    pub fn unsubscribe(&self, token: u64) {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.listeners.retain(|(id, _)| *id != token);
    }
}

/// Returns the process-wide shared [`SharedShelfHub`] bridging NanoFiles and NanoIsland.
#[must_use]
pub fn global_shared_shelf_hub() -> &'static SharedShelfHub {
    static HUB: std::sync::OnceLock<SharedShelfHub> = std::sync::OnceLock::new();
    HUB.get_or_init(SharedShelfHub::new)
}

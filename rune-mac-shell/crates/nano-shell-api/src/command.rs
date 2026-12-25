//! Core strongly-typed command, error, display topology, and execution context types for
//! Layer 2 microkernel extensions.

use std::fmt;
use std::sync::Arc;

use nano_config::{ShellSettings, ShortcutAction};
use nano_i18n::UiLocale;

/// Stable compile-time identifier uniquely naming a registered microkernel feature or plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FeatureId(pub &'static str);

impl FeatureId {
    /// Creates a new [`FeatureId`] from a static string slice.
    #[inline]
    #[must_use]
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    /// Returns the underlying string identifier.
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for FeatureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Structured error returned by microkernel registration, lifecycle hooks, or command dispatch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeatureError {
    /// A feature or extension with the given [`FeatureId`] is already registered.
    AlreadyRegistered(FeatureId),
    /// A requested feature, provider, or target entity was not found.
    NotFound(String),
    /// Invalid arguments or payload supplied to an extension contract.
    InvalidArgument(String),
    /// The underlying runtime capability or dispatcher is currently unavailable.
    Unavailable(String),
    /// The operation was cancelled before completion.
    Cancelled,
    /// Uncategorized internal failure reported by an extension.
    Internal(String),
}

impl fmt::Display for FeatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRegistered(id) => write!(f, "feature `{id}` is already registered"),
            Self::NotFound(msg) => write!(f, "not found: {msg}"),
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
            Self::Unavailable(msg) => write!(f, "unavailable: {msg}"),
            Self::Cancelled => f.write_str("operation cancelled"),
            Self::Internal(msg) => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for FeatureError {}

/// Axis-aligned physical pixel rectangle (`x`, `y`, `width`, `height`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DisplayRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Pure-data descriptor of a single connected physical display.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayInfo {
    pub id: String,
    pub primary: bool,
    pub scale: f32,
    pub bounds_px: DisplayRect,
    pub work_area_px: DisplayRect,
}

/// Snapshot of the multi-monitor display topology broadcast to features on monitor/DPI changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayTopology {
    pub generation: u64,
    pub displays: Vec<DisplayInfo>,
}

impl DisplayTopology {
    /// Returns the primary display when present, falling back to the first display.
    #[must_use]
    pub fn primary(&self) -> Option<&DisplayInfo> {
        self.displays
            .iter()
            .find(|display| display.primary)
            .or_else(|| self.displays.first())
    }
}

/// Strongly-typed target window/surface kinds addressed by [`AppCommand`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowSurfaceKind {
    Settings { page: Option<String> },
    Spotlight,
    AppsLauncher,
    Files { path: Option<String> },
    Search { query: Option<String> },
    Monitor { tab: Option<String> },
    Archive { path: Option<String> },
    AppManager { focus_app_id: Option<String> },
    ControlCenter,
    NotificationCenter,
    Island,
    ShotOverlay,
    ShotHistory,
    WidgetGallery,
    AboutPc,
    Custom(String),
}

/// Strongly-typed focus and window-state transitions for managed OS windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowFocusAction {
    Activate(isize),
    Minimize(isize),
    Restore(isize),
    Close(isize),
    ToggleMaximize(isize),
}

/// Strongly-typed shell command routed through [`crate::FeatureRegistry`] and the host command bus.
#[derive(Clone, Debug, PartialEq)]
pub enum AppCommand {
    /// Open or focus a shell feature window/surface.
    OpenWindow(WindowSurfaceKind),
    /// Close or hide a shell feature window/surface.
    CloseWindow(WindowSurfaceKind),
    /// Toggle visibility of a shell feature window/surface.
    ToggleWindow(WindowSurfaceKind),
    /// Broadcast a newly committed immutable snapshot of [`ShellSettings`].
    SyncSettings(Arc<ShellSettings>),
    /// Broadcast a newly observed [`DisplayTopology`] snapshot.
    DisplayTopologyChanged(Arc<DisplayTopology>),
    /// Request focus, minimize, restore, close, or maximize on a window handle.
    WindowFocus(WindowFocusAction),
    /// Trigger a registered global shortcut action.
    TriggerShortcut { action: ShortcutAction },
    /// Emit an in-shell notification toast/event.
    Notify {
        title: String,
        body: String,
        source: Option<FeatureId>,
    },
    /// Dismiss any active floating popover surface.
    DismissPopover,
    /// Broadcast screenshot/capture yield state so always-on-top shell surfaces
    /// (Dock, Island, Desktop Widgets) can temporarily yield without hardcoded HWNDs.
    ScreenshotYield {
        active: bool,
        target_hwnd: Option<isize>,
    },
    /// Switch the active display locale.
    SetLocale(UiLocale),
    /// Toggle global light/dark theme.
    ToggleDarkTheme,
    /// Toggle Do Not Disturb / Focus mode.
    ToggleDoNotDisturb,
    /// Set master output volume percentage (`0..=100`).
    SetVolume { percent: u8 },
    /// Toggle master audio mute.
    ToggleMute,
    /// Set primary display brightness percentage (`0..=100`).
    SetBrightness { percent: u8 },
    /// Request graceful shutdown of shell features.
    RequestShutdown,
    /// Route an extension-specific command to a target feature by [`FeatureId`].
    Custom {
        feature: FeatureId,
        verb: String,
        payload: String,
    },
}

/// Short-circuiting dispatch outcome returned by [`crate::ShellFeature::handle_command`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandHandled {
    /// The command was consumed by a feature; stop propagating to subsequent features.
    Handled,
    /// The feature did not handle this command; continue dispatching to remaining features.
    Ignored,
}

impl CommandHandled {
    /// Returns `true` when the command was handled.
    #[inline]
    #[must_use]
    pub const fn is_handled(self) -> bool {
        matches!(self, Self::Handled)
    }
}

/// Host-supplied callback allowing features and render contexts to enqueue new [`AppCommand`]s.
pub type CommandDispatchFn = Arc<dyn Fn(AppCommand) -> Result<(), FeatureError> + Send + Sync>;

/// Initialization context passed to [`crate::ShellFeature::init`].
#[derive(Clone)]
pub struct FeatureInitCtx {
    pub settings: Arc<ShellSettings>,
    pub locale: UiLocale,
    pub topology: Arc<DisplayTopology>,
    dispatch: Option<CommandDispatchFn>,
}

impl FeatureInitCtx {
    /// Creates a new [`FeatureInitCtx`] without an attached command dispatcher.
    #[must_use]
    pub fn new(
        settings: Arc<ShellSettings>,
        locale: UiLocale,
        topology: Arc<DisplayTopology>,
    ) -> Self {
        Self {
            settings,
            locale,
            topology,
            dispatch: None,
        }
    }

    /// Attaches a command dispatcher callback for enqueuing follow-up [`AppCommand`]s.
    #[must_use]
    pub fn with_dispatcher(mut self, dispatch: CommandDispatchFn) -> Self {
        self.dispatch = Some(dispatch);
        self
    }

    /// Enqueues `cmd` onto the host command bus when a dispatcher is attached.
    pub fn emit(&self, cmd: AppCommand) -> Result<(), FeatureError> {
        match &self.dispatch {
            Some(dispatch) => dispatch(cmd),
            None => Err(FeatureError::Unavailable(
                "command dispatcher is not attached to FeatureInitCtx".to_string(),
            )),
        }
    }
}

impl fmt::Debug for FeatureInitCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeatureInitCtx")
            .field("locale", &self.locale)
            .field("topology_generation", &self.topology.generation)
            .field("has_dispatcher", &self.dispatch.is_some())
            .finish()
    }
}

/// Runtime dispatch context passed to feature command handlers and plugin actions.
#[derive(Clone)]
pub struct FeatureRuntimeCtx {
    pub settings: Arc<ShellSettings>,
    pub locale: UiLocale,
    pub topology: Arc<DisplayTopology>,
    dispatch: Option<CommandDispatchFn>,
}

impl FeatureRuntimeCtx {
    /// Creates a new [`FeatureRuntimeCtx`] without an attached command dispatcher.
    #[must_use]
    pub fn new(
        settings: Arc<ShellSettings>,
        locale: UiLocale,
        topology: Arc<DisplayTopology>,
    ) -> Self {
        Self {
            settings,
            locale,
            topology,
            dispatch: None,
        }
    }

    /// Builds a runtime context sharing the same snapshots and dispatcher as `init_ctx`.
    #[must_use]
    pub fn from_init(init_ctx: &FeatureInitCtx) -> Self {
        Self {
            settings: Arc::clone(&init_ctx.settings),
            locale: init_ctx.locale,
            topology: Arc::clone(&init_ctx.topology),
            dispatch: init_ctx.dispatch.clone(),
        }
    }

    /// Attaches a command dispatcher callback for enqueuing follow-up [`AppCommand`]s.
    #[must_use]
    pub fn with_dispatcher(mut self, dispatch: CommandDispatchFn) -> Self {
        self.dispatch = Some(dispatch);
        self
    }

    /// Enqueues `cmd` onto the host command bus when a dispatcher is attached.
    pub fn emit(&self, cmd: AppCommand) -> Result<(), FeatureError> {
        match &self.dispatch {
            Some(dispatch) => dispatch(cmd),
            None => Err(FeatureError::Unavailable(
                "command dispatcher is not attached to FeatureRuntimeCtx".to_string(),
            )),
        }
    }
}

impl fmt::Debug for FeatureRuntimeCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeatureRuntimeCtx")
            .field("locale", &self.locale)
            .field("topology_generation", &self.topology.generation)
            .field("has_dispatcher", &self.dispatch.is_some())
            .finish()
    }
}

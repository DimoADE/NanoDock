//! Contract #4: [`MenuBarClusterProvider`] extensible MenuBar status cluster pills.

use std::fmt;

use nano_i18n::UiLocale;
use rune::El;

use crate::command::{AppCommand, CommandDispatchFn, FeatureError};

/// Horizontal alignment zone inside the top MenuBar for a contributed status pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MenuBarClusterSide {
    Leading,
    Center,
    #[default]
    Trailing,
}

/// Render context passed to [`MenuBarClusterProvider::render_pill`].
#[derive(Clone)]
pub struct MenuBarRenderCtx {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub light_wallpaper_top: bool,
    pub height_dip: f32,
    pub scale: f32,
    dispatch: Option<CommandDispatchFn>,
}

impl MenuBarRenderCtx {
    /// Creates a new [`MenuBarRenderCtx`].
    #[must_use]
    pub fn new(
        locale: UiLocale,
        dark: bool,
        reduce_transparency: bool,
        light_wallpaper_top: bool,
        height_dip: f32,
        scale: f32,
    ) -> Self {
        Self {
            locale,
            dark,
            reduce_transparency,
            light_wallpaper_top,
            height_dip,
            scale,
            dispatch: None,
        }
    }

    /// Attaches a command dispatcher callback for interactive pill triggers.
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
                "command dispatcher is not attached to MenuBarRenderCtx".to_string(),
            )),
        }
    }
}

impl fmt::Debug for MenuBarRenderCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MenuBarRenderCtx")
            .field("locale", &self.locale)
            .field("dark", &self.dark)
            .field("reduce_transparency", &self.reduce_transparency)
            .field("light_wallpaper_top", &self.light_wallpaper_top)
            .field("height_dip", &self.height_dip)
            .field("scale", &self.scale)
            .field("has_dispatcher", &self.dispatch.is_some())
            .finish()
    }
}

/// Rendered MenuBar pill along with slot metadata produced by [`crate::FeatureRegistry::render_menubar_pills`].
pub struct MenuBarPillEntry {
    pub slot_id: &'static str,
    pub side: MenuBarClusterSide,
    pub priority: i32,
    pub revision: u64,
    pub element: El,
}

impl fmt::Debug for MenuBarPillEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MenuBarPillEntry")
            .field("slot_id", &self.slot_id)
            .field("side", &self.side)
            .field("priority", &self.priority)
            .field("revision", &self.revision)
            .finish()
    }
}

/// Microkernel contract for features that render interactive status pills inside the MenuBar.
pub trait MenuBarClusterProvider: Send + Sync {
    /// Stable slot identifier uniquely naming this MenuBar cluster slot.
    fn slot_id(&self) -> &'static str;

    /// Monotonic state revision used by the host to skip unnecessary view-tree rebuilds.
    fn revision(&self) -> u64;

    /// Renders the pill Rune element, or `None` when the pill should stay hidden.
    fn render_pill(&self, ctx: &MenuBarRenderCtx) -> Option<El>;

    /// Preferred horizontal zone inside the MenuBar (defaults to [`MenuBarClusterSide::Trailing`]).
    fn side(&self) -> MenuBarClusterSide {
        MenuBarClusterSide::Trailing
    }

    /// Deterministic ordering weight within the same [`MenuBarClusterSide`] (lower renders first).
    fn priority(&self) -> i32 {
        0
    }
}

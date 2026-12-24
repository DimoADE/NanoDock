//! Contract #2: [`SettingsContributor`] declarative settings navigation and page rendering.

use std::fmt;
use std::sync::Arc;

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use rune::El;

use crate::command::{AppCommand, CommandDispatchFn, FeatureError};

/// High-level sidebar category grouping for NanoDock Settings pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SettingsGroup {
    General,
    Appearance,
    Dock,
    MenuBar,
    Desktop,
    Island,
    Productivity,
    System,
    Plugins,
}

impl SettingsGroup {
    /// Deterministic display ordering key used by [`crate::FeatureRegistry::settings_nav_items`].
    #[inline]
    #[must_use]
    pub const fn order_key(self) -> u16 {
        match self {
            Self::General => 0,
            Self::Appearance => 1,
            Self::Dock => 2,
            Self::MenuBar => 3,
            Self::Desktop => 4,
            Self::Island => 5,
            Self::Productivity => 6,
            Self::System => 7,
            Self::Plugins => 8,
        }
    }
}

/// Declarative navigation entry rendered in the NanoDock Settings sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsNavItem {
    pub page_id: String,
    pub group: SettingsGroup,
    pub order: i32,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon_name: String,
    pub keywords: Vec<String>,
}

/// Render context passed to [`SettingsContributor::render_page`].
#[derive(Clone)]
pub struct SettingsRenderCtx {
    pub settings: Arc<ShellSettings>,
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub width_dip: f32,
    dispatch: Option<CommandDispatchFn>,
}

impl SettingsRenderCtx {
    /// Creates a new [`SettingsRenderCtx`].
    #[must_use]
    pub fn new(
        settings: Arc<ShellSettings>,
        locale: UiLocale,
        dark: bool,
        reduce_transparency: bool,
        reduce_motion: bool,
        width_dip: f32,
    ) -> Self {
        Self {
            settings,
            locale,
            dark,
            reduce_transparency,
            reduce_motion,
            width_dip,
            dispatch: None,
        }
    }

    /// Attaches a command dispatcher callback for interactive settings controls.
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
                "command dispatcher is not attached to SettingsRenderCtx".to_string(),
            )),
        }
    }
}

impl fmt::Debug for SettingsRenderCtx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsRenderCtx")
            .field("locale", &self.locale)
            .field("dark", &self.dark)
            .field("reduce_transparency", &self.reduce_transparency)
            .field("reduce_motion", &self.reduce_motion)
            .field("width_dip", &self.width_dip)
            .field("has_dispatcher", &self.dispatch.is_some())
            .finish()
    }
}

/// Microkernel contract allowing features to contribute pages to the unified Settings window.
pub trait SettingsContributor: Send + Sync {
    /// Primary sidebar group owned by this contributor.
    fn group(&self) -> SettingsGroup;

    /// Returns localized navigation items contributed by this feature.
    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem>;

    /// Returns `true` if this contributor owns `page_id`.
    ///
    /// Defaults to checking whether `page_id` appears in `nav_items(UiLocale::EnUs)`;
    /// contributors with static page IDs may override this to avoid allocations.
    fn owns_page(&self, page_id: &str) -> bool {
        self.nav_items(UiLocale::EnUs)
            .iter()
            .any(|item| item.page_id == page_id)
    }

    /// Renders the Rune element tree for `page_id`.
    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El;
}

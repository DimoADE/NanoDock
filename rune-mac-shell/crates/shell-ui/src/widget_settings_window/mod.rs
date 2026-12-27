//! Standalone unified Desktop & Notification Center Widget Settings window designed after
//! NanoDock's main Settings window (`MacWindowChrome`, floating/tiled 216 DIP sidebar,
//! `MacGroupedForm`, `MacFormRow`, `MacSwitch`, `MacPopUpButton`).

mod panels_core;
mod panels_extra;
mod state;
mod view;

pub use state::{
    WIDGET_SETTINGS_WINDOW_MIN_SIZE, WIDGET_SETTINGS_WINDOW_SIZE, WidgetPlacementKind,
    WidgetSettingsEntry, WidgetSettingsWindowAction, WidgetSettingsWindowCallback,
    WidgetSettingsWindowState,
};
pub use view::view;

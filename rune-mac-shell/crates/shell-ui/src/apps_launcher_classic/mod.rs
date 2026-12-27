//! Classic Launchpad shares the floating launcher catalog, hydrated icons and launch callbacks.
mod gestures;
mod glass;
mod grid;
mod navigation;
mod reorder;
mod state;
#[cfg(test)]
mod tests;
mod view;

use crate::AppsLauncherState;
use state::folder_name;
pub(crate) use glass::{LaunchpadGlassRole, launchpad_glass};
pub(crate) use state::LONG_PRESS_EDIT_SECS;
pub use state::{ClassicState, Edit, EditHandler, Tile, launcher_poll, launcher_view};

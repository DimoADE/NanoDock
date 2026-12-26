//! Centralized color system for `shell-ui` (core desktop chrome + desktop widgets).

mod chrome_polish;
mod core;
mod files;
mod island;
mod monitor;
mod radial_menu;
mod search;
mod shot;
mod weather_island;
mod widgets;

pub use chrome_polish::*;
pub use core::*;
pub use files::*;
pub use island::*;
pub use monitor::*;
pub use radial_menu::*;
pub use search::*;
pub use shot::*;
pub use weather_island::*;
pub use widgets::*;

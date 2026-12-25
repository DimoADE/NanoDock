//! Built-in [`nano_shell_api::IslandCardPlugin`] adapters wrapping the five decoupled NanoIsland
//! domain services (`AiHubService`, `DailyService`, `MailService`, `SenseService`, `ShelfService`).

pub mod ai;
pub mod assembly;
pub mod common;
pub mod daily;
pub mod mail;
pub mod sense;
pub mod shelf;

pub use ai::{AI_HUB_PLUGIN_ID, AI_HUB_PLUGIN_KEY, AiHubPlugin};
pub use assembly::{
    BuiltinIslandPlugins, BuiltinIslandServices, register_builtin_service_plugins,
};
pub use daily::{DAILY_PLUGIN_ID, DAILY_PLUGIN_KEY, DailyPlugin};
pub use mail::{MAIL_PLUGIN_ID, MAIL_PLUGIN_KEY, MailPlugin};
pub use sense::{SENSE_PLUGIN_ID, SENSE_PLUGIN_KEY, SensePlugin};
pub use shelf::{SHELF_PLUGIN_ID, SHELF_PLUGIN_KEY, ShelfPlugin};

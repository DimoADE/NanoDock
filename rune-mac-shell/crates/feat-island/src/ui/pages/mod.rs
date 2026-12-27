//! Decoupled declarative Rune UI pages for NanoIsland v3 (14 dedicated single-purpose islands).

pub mod ai_agents;
pub mod ai_quota;
pub mod calendar;
pub mod clipboard;
pub mod devices;
mod handlers;
pub mod health;
pub mod mail_otp;
pub mod media_lyrics;
mod media_volume;
pub mod messages;
pub mod network;
pub mod privacy;
pub mod shelf;
pub mod sys_perf;
pub mod todos;
pub(crate) mod weather_nodelane;
mod weather_nodelane_art;

pub use ai_agents::render_ai_agents_page;
pub use ai_quota::render_ai_quota_page;
pub use calendar::render_calendar_page;
pub use clipboard::render_clipboard_page;
pub use devices::render_devices_page;
#[cfg(test)]
pub(crate) use handlers::calendar_quick_add_unix_range;
pub(crate) use handlers::{
    drag_app_volume, drag_media_seek, drag_media_volume, edit_calendar_draft, edit_todo_draft,
    focus_calendar_draft, focus_todo_draft, press_hub_action, press_media_next, press_media_play_pause, press_media_prev,
    press_toggle_lyrics, press_toggle_media_volume, render_quick_config_cta, submit_calendar_draft,
    submit_todo_draft, wheel_app_volume, wheel_media_volume, wheel_scroll_list,
};
pub use health::render_health_page;
pub use mail_otp::render_mail_otp_page;
pub use media_lyrics::render_media_lyrics_page;
pub use messages::render_messages_page;
pub use network::render_network_page;
pub use privacy::render_privacy_page;
pub use shelf::render_shelf_page;
pub use sys_perf::render_sys_perf_page;
pub use todos::render_todos_page;

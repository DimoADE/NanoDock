//! Decoupled declarative Rune UI pages for NanoIsland v2 (Daozai-inspired visual parity
//! implemented on NanoDock's native Liquid Glass / Obsidian / CreamWarm / FloatingCloud stack).

pub mod ai_hub;
pub mod daily_health;
pub mod devices_im;
mod handlers;
pub mod mail_otp;
pub mod media_lyrics;
pub mod messages_privacy;
pub mod shelf_clip;
pub mod sys_perf;

pub use ai_hub::render_ai_hub_page;
pub use daily_health::render_daily_health_page;
pub use devices_im::render_devices_im_page;
pub(crate) use handlers::{
    press_hub_action, press_hub_action_with, press_media_next, press_media_play_pause,
    press_media_prev, press_toggle_lyrics,
};
pub use mail_otp::render_mail_otp_page;
pub use media_lyrics::render_media_lyrics_page;
pub use messages_privacy::render_messages_privacy_page;
pub use shelf_clip::render_shelf_clip_page;
pub use sys_perf::render_sys_perf_page;

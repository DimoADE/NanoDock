//! NanoIsland 14-island configuration workbench, account onboarding forms, demo fixtures, and
//! live interactive preview stage registered into `shell-ui::popover::gallery_window`.

pub mod cards;
pub mod catalog;
pub mod demo;
pub mod forms;
mod forms_ai;
mod mail_help;
pub mod pane;
pub mod preview;

pub use catalog::{
    IslandCatalogCategory, is_builtin_page_enabled, move_builtin_page,
    normalized_builtin_page_order, set_builtin_page_enabled, toggle_builtin_page,
};
pub use demo::demo_island_hub_snapshot;
#[cfg(any(test, feature = "dev-tooling"))]
pub use demo::populate_demo_island_hub;
pub use pane::{
    GalleryIslandLivePreview, PreviewDetachedCard, ai_connect_mode, apply_ai_connect_mode,
    apply_ai_provider_preset, apply_calendar_provider_preset, apply_mail_provider_preset,
    ensure_gallery_live_preview_mut, gallery_live_island_mut, gallery_live_preview_ref,
    register_gallery_island_ui, render_gallery_island_pane, submit_ai_draft, submit_calendar_draft,
    submit_mail_draft, toggle_ai_key_revealed, toggle_calendar_password_revealed,
    toggle_mail_password_revealed, with_gallery_live_preview_mut,
};
pub use preview::gallery_island_poll;

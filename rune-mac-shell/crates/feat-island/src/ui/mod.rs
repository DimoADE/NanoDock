//! Pure declarative NanoIsland state machine, multi-edge capsules, expanded interactive card,
//! detached floating full cards, external IM unread side-wing, modular v2 pages, resident bar,
//! alert overlays, and GPU liquid metaball bridge layer.

pub mod bridge_layer;
pub mod capsule;
pub mod copy;
pub mod detached;
pub mod expanded;
pub mod gallery;
mod geometry;
pub(crate) mod host_handlers;
pub mod im_wing;
pub mod model;
mod motion;
pub(crate) mod motion_effects;
pub mod overlays;
pub mod pages;
pub(crate) mod pet_face;
pub(crate) mod pet_render;
pub mod resident_bar;
mod resident_rail;
pub mod state;
mod state_nav;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_idle_shrink;
#[cfg(test)]
mod tests_input;
#[cfg(test)]
mod tests_v2;

pub use bridge_layer::{
    build_liquid_bridge_spec, nano_island_view, nano_island_window_view, render_bridge_layer,
};
pub use capsule::{render_compact_capsule, render_hidden_edge_strip, render_vertical_capsule};
pub use copy::{IslandCopy, island_copy};
pub use detached::{
    DetachedDragCallback, DetachedDragPhaseCallback, DetachedIslandCallbacks, DetachedIslandState,
    DetachedMergeCallback, DetachedPinCallback, DetachedWidgetActionCallback,
    ISLAND_DETACHED_RADIUS_DIP, ISLAND_DETACHED_SHADOW_PAD_DIP, detached_island_view,
    detached_island_window_view,
};
pub use expanded::{render_expanded_card, render_island_full_card};
pub use gallery::{demo_island_hub_snapshot, register_gallery_island_ui};
#[cfg(any(test, feature = "dev-tooling"))]
pub use gallery::populate_demo_island_hub;
pub use im_wing::{
    render_im_side_wing, should_show_im_side_wing, total_im_unread, unread_im_apps,
};
pub use overlays::{
    ISLAND_ALERT_SWIPE_DISMISS_DIP, render_alert_banner, render_alert_banner_sized,
    should_render_piercing_banner,
};
pub use pet_face::{PetMood, PetMusicPose};
pub use resident_bar::{
    compute_oled_shift_dip, desired_compact_width_dip, render_resident_slots,
    render_vertical_resident_slots, resident_bar_has_overflow,
};
pub use state::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_COMPACT_H_DIP,
    ISLAND_COMPACT_IDLE_SHRINK_SECS, ISLAND_COMPACT_MAX_W_DIP, ISLAND_COMPACT_MIN_W_DIP,
    ISLAND_COMPACT_PARK_PAD_DIP, ISLAND_COMPACT_W_DIP,
    ISLAND_DETACH_HANDOFF_TIMEOUT_SECS, ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP,
    ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EXPANDED_H_DIP,
    ISLAND_EXPANDED_W_DIP, ISLAND_IM_WING_EXPANDED_W_DIP, ISLAND_IM_WING_GAP_DIP,
    ISLAND_LEAVE_DELAY_SECS, ISLAND_MAIN_CANVAS_PAD_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_AI_AGENTS,
    ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DAILY,
    ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    ISLAND_PAGE_SHELF, ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS, ISLAND_RESIDENT_ROTATE_SECS, ISLAND_VERTICAL_H_DIP, ISLAND_VERTICAL_W_DIP,
    ISLAND_WHEEL_FLIP_COOLDOWN_SECS, IslandAlign, IslandBridgeAutoAnim, IslandBridgeDragState,
    IslandCallbacks, IslandColorScheme, IslandDetachCallback, IslandDockMode, IslandDragPhase,
    IslandExpandTrigger, IslandHitRectsCallback, IslandHubActionCallback, IslandHudKind,
    IslandMainDragCallback, IslandMediaActivity, IslandNetworkActivity, IslandPhase,
    IslandPhaseCallback, IslandPluginCard, IslandPointCallback, IslandShapeStyle,
    IslandSimpleCallback, IslandStepResult, IslandStringCallback, IslandStyleMode,
    IslandSystemHudActivity, IslandWidgetActionCallback, NanoIslandConfig, NanoIslandState,
    NanoIslandV2Config, format_media_time, format_network_rate, nano_island_poll,
    rect_edge_gap_dip_f32,
};

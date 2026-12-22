//! Pure declarative NanoIsland state machine, multi-edge capsules, expanded interactive card,
//! detached floating modules, and GPU liquid metaball bridge layer.

pub mod bridge_layer;
pub mod capsule;
pub mod copy;
pub mod detached;
pub mod expanded;
mod expanded_media;
pub mod model;
pub mod state;

#[cfg(test)]
mod tests;

pub use bridge_layer::{
    build_liquid_bridge_spec, nano_island_view, nano_island_window_view, render_bridge_layer,
};
pub use capsule::{render_compact_capsule, render_hidden_edge_strip, render_vertical_capsule};
pub use copy::{IslandCopy, island_copy};
pub use detached::{
    DetachedDragCallback, DetachedIslandCallbacks, DetachedIslandState, DetachedMergeCallback,
    DetachedPinCallback, DetachedWidgetActionCallback, detached_island_view,
    detached_island_window_view,
};
pub use expanded::render_expanded_card;
pub use state::{
    ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_COMPACT_H_DIP,
    ISLAND_COMPACT_MIN_W_DIP, ISLAND_COMPACT_W_DIP, ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP,
    ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EXPANDED_H_DIP,
    ISLAND_EXPANDED_W_DIP, ISLAND_VERTICAL_H_DIP, ISLAND_VERTICAL_W_DIP, IslandAlign,
    IslandBridgeDragState, IslandCallbacks, IslandDetachCallback, IslandDockMode,
    IslandExpandTrigger, IslandHitRectsCallback, IslandHudKind, IslandMediaActivity,
    IslandNetworkActivity, IslandPhase, IslandPhaseCallback, IslandPluginCard, IslandPointCallback,
    IslandSimpleCallback, IslandStepResult, IslandStringCallback, IslandStyleMode,
    IslandSystemHudActivity, IslandWidgetActionCallback, NanoIslandConfig, NanoIslandState,
    format_media_time, format_network_rate, nano_island_poll,
};

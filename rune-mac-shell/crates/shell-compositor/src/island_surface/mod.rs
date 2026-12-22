//! Native Win32 & DirectComposition overlay surface controller and multi-DPI placement geometry
//! for NanoIsland (Dynamic Island).
//!
//! Pairs with Rune's `transparent: true` + `composition_topmost(true)` DirectComposition window:
//! - Window styles: `WS_POPUP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE` with ZERO
//!   `WS_EX_LAYERED` (avoiding DWM `WS_EX_NOREDIRECTIONBITMAP` + `HostBackdrop` corruption).
//! - Precision air click-through: [`crate::ClickThroughSubclass`] + [`crate::InteractiveHitRegions`]
//!   route transparent canvas air outside active capsule/detached rects to `HTTRANSPARENT` while
//!   keeping live capsule/pill regions interactive (`HTCLIENT`).
//! - Multi-mode placement geometry: MenuBar fusion, top floating, left/right vertical, bottom edge
//!   (with automatic Dock overlap avoidance), auto-hide edge probes, same-monitor metaball bridge
//!   canvas calculation, and four-edge magnetic snapping.

mod controller;
mod file_drop;
mod geometry;

#[cfg(test)]
mod tests;

pub use controller::{IslandSurfaceController, configure_island_overlay_window};
pub use file_drop::{
    drop_event_paths_as_strings, extract_hdrop_paths, extract_hdrop_paths_from_wparam,
};
pub use geometry::{
    ISLAND_AUTO_HIDE_PROBE_LENGTH_DIP, ISLAND_AUTO_HIDE_PROBE_THICKNESS_DIP,
    ISLAND_AUTO_HIDE_WAKE_ALONG_PAD_DIP, ISLAND_AUTO_HIDE_WAKE_DEPTH_DIP,
    ISLAND_CANVAS_SHADOW_PAD_DIP, ISLAND_DOCK_CLEARANCE_DIP, ISLAND_EDGE_MARGIN_DIP,
    ISLAND_FLOATING_TOP_GAP_DIP, ISLAND_FLOATING_TOP_GAP_NO_MENUBAR_DIP, IslandDockEdge,
    IslandHorizontalAlign, IslandPlacementInput, apply_oled_shift_for_edge_px, apply_oled_shift_px,
    compute_auto_hide_probe_rect_px, compute_auto_hide_probe_rect_px_for_input,
    compute_auto_hide_wake_zone_px, compute_bridge_canvas_rect_px, compute_island_window_rect_px,
    compute_symmetric_safe_width_px, is_island_rect_flush_to_anchor_edge,
    is_island_rect_flush_to_edge, nearest_edge_for_point, rect_edge_gap_dip, snap_point_to_edge,
};

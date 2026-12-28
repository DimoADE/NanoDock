//! Popover monitor anchoring, active source tracking, dismiss-guard targeting, and
//! `PopoverController` window/backdrop lifecycle.

mod dismiss_guard;
mod lifecycle;
mod mist;
mod monitor_context;
mod presentation;
mod refresh;
mod source;
mod state;
mod submenu;

#[cfg(test)]
pub(super) use dismiss_guard::build_popover_dismiss_target;
#[cfg(test)]
pub(super) use submenu::{
    compute_initial_popover_placement, compute_submenu_region_geometry,
    submenu_needs_window_resize,
};
pub(crate) use mist::keep_center_mist_behind_popover;
pub use monitor_context::{PopoverMonitorContext, compute_dock_popover_rects_px};
pub(crate) use source::MENUBAR_NETWORK_TOOLTIP_ID;
pub use source::ActivePopoverSource;
pub use state::PopoverController;

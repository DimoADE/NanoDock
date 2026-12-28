//! Desktop Widgets canvas UI renderer, Smart Stack chrome, bilateral grid layout,
//! Dev Mode calipers, automated HIG/WCAG audits, and shared primitive re-exports.

pub mod audit;
pub mod card;
pub mod dev_overlay;
pub mod grid;
mod stack_motion;
pub mod state;
pub mod view;

#[cfg(test)]
mod state_tests;

pub use shell_ui::widget_renderer::{
    DesktopWidgetItemView, ResolvedWidgetPalette, WidgetGalleryTemplate, WidgetNodeActionCallback,
    approx_linear_to_srgb_rgb, icon_for_sf_symbol, mode_color, primitives, relative_luminance,
    render_accessory_skeleton, render_widget_skeleton_card, render_widget_tree,
    render_widget_tree_animated, render_widget_tree_localized, resolve_role_color,
    resolve_widget_palette, resolve_widget_palette_for_style, skeleton, skeleton_shimmer_alpha,
    symbols, tokens, wcag_contrast_ratio,
};
pub use shell_ui::widget_renderer::tokens::*;

pub use audit::audit_widget_elements;
pub use card::render_desktop_widget_card;
pub use dev_overlay::{render_card_wireframe_and_caliper, render_dev_status_pill};
pub use stack_motion::desktop_widget_surface_material;
pub use grid::{
    CardRectDip, compute_stack_dot_center_x, find_merge_target_card, reconcile_cards_to_work_area,
    reflow_cards_after_resize, resolve_non_overlapping_position, snap_card_to_grid,
};
pub use state::{
    DesktopWidgetCardView, DesktopWidgetsCallbacks, DesktopWidgetsState, ExternalWidgetDragPreview,
    MAX_WIDGET_PHOTO_CACHE_ENTRIES, StackRelayTransition, WidgetCardDragEndCallback,
    WidgetCardDragMoveCallback, WidgetCardDragSettledCallback, WidgetCardDragStartCallback,
    WidgetContextMenuCallback, WidgetDragSession, WidgetMoveCommitCallback,
};
pub use view::{desktop_widgets_poll, desktop_widgets_view};

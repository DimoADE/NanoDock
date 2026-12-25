//! Shared pure-Rust macOS HIG Widget IR primitives, color resolution, skeleton shimmer,
//! SF Symbol mapping, and lightweight DTOs shared by `shell-ui` popovers, `island`, and
//! Layer 3 `feat-widgets`.
//!
//! Desktop widget canvas layout, Smart Stack chrome, drag-and-drop grid, Dev Mode calipers,
//! and HIG/WCAG audits now live in `crates/feat-widgets/src/ui/`.

mod calendar_chart;
mod charts;
mod clock_shader;
pub mod mode_color;
pub mod primitives;
pub mod skeleton;
pub mod symbols;
pub mod tokens;
pub mod types;

pub use clock_shader::{LiveClockHands, LiveSkeletonShimmer, clock_hand_radians_from_sod};
pub use mode_color::{
    ResolvedWidgetPalette, approx_linear_to_srgb_rgb, relative_luminance, resolve_role_color,
    resolve_widget_palette, resolve_widget_palette_for_style, wcag_contrast_ratio,
};
pub use primitives::{
    WidgetLiveDrives, WidgetNodeActionCallback, render_widget_tree, render_widget_tree_animated,
    render_widget_tree_localized, render_widget_tree_with_live,
};
pub use skeleton::{
    render_accessory_skeleton, render_widget_skeleton_card, render_widget_skeleton_card_live,
    skeleton_shimmer_alpha,
};
pub use symbols::icon_for_sf_symbol;
pub use tokens::*;
pub use types::{DesktopWidgetItemView, WidgetGalleryTemplate};

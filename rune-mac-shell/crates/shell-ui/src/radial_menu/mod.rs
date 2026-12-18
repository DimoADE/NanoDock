//! 4-sector radial quick-menu overlay (`Alt + middle wheel hold`).

mod icons;
mod state;
mod view;

pub use icons::{RADIAL_SECTOR_ICONS, radial_builtin_icon};
pub use state::{
    RADIAL_CANVAS_SIZE_DIP, RADIAL_DIAMETER_DIP, RADIAL_INNER_RADIUS_DIP, RADIAL_OUTER_RADIUS_DIP,
    RADIAL_SHADOW_MARGIN_DIP, RadialBuiltinKind, RadialMenuState, RadialSectorSlot,
    hit_test_radial_sector,
};
pub use view::radial_menu_view;

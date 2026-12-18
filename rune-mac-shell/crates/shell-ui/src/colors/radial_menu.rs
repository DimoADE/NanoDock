//! Color tokens for the 4-sector radial quick-menu overlay (light, dark, and Reduce Transparency).

use rune::Color;

use super::srgb_rgba;

#[derive(Debug, Clone, Copy)]
pub struct RadialMenuPalette {
    pub disk_fill: Color,
    pub disk_border: Color,
    pub disk_shadow: Color,
    pub sector_idle: Color,
    pub sector_active: Color,
    pub sector_empty: Color,
    pub divider: Color,
    pub hub_fill: Color,
    pub hub_border: Color,
    pub hub_active_border: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_on_active: Color,
}

pub fn radial_menu_palette(dark: bool, reduce_transparency: bool) -> RadialMenuPalette {
    if reduce_transparency {
        if dark {
            RadialMenuPalette {
                disk_fill: srgb_rgba(32, 34, 40, 0.98),
                disk_border: srgb_rgba(255, 255, 255, 0.24),
                disk_shadow: srgb_rgba(0, 0, 0, 0.52),
                sector_idle: srgb_rgba(48, 51, 60, 0.96),
                sector_active: srgb_rgba(10, 132, 255, 0.98),
                sector_empty: srgb_rgba(40, 42, 50, 0.72),
                divider: srgb_rgba(255, 255, 255, 0.14),
                hub_fill: srgb_rgba(24, 26, 32, 0.99),
                hub_border: srgb_rgba(255, 255, 255, 0.22),
                hub_active_border: srgb_rgba(64, 156, 255, 0.95),
                text_primary: srgb_rgba(248, 249, 252, 0.98),
                text_secondary: srgb_rgba(182, 188, 200, 0.88),
                text_on_active: srgb_rgba(255, 255, 255, 1.0),
            }
        } else {
            RadialMenuPalette {
                disk_fill: srgb_rgba(244, 245, 248, 0.98),
                disk_border: srgb_rgba(0, 0, 0, 0.18),
                disk_shadow: srgb_rgba(0, 0, 0, 0.22),
                sector_idle: srgb_rgba(229, 232, 238, 0.96),
                sector_active: srgb_rgba(0, 122, 255, 0.98),
                sector_empty: srgb_rgba(235, 237, 242, 0.75),
                divider: srgb_rgba(0, 0, 0, 0.12),
                hub_fill: srgb_rgba(252, 252, 254, 0.99),
                hub_border: srgb_rgba(0, 0, 0, 0.16),
                hub_active_border: srgb_rgba(0, 122, 255, 0.92),
                text_primary: srgb_rgba(24, 26, 32, 0.96),
                text_secondary: srgb_rgba(92, 98, 110, 0.86),
                text_on_active: srgb_rgba(255, 255, 255, 1.0),
            }
        }
    } else if dark {
        RadialMenuPalette {
            disk_fill: srgb_rgba(28, 30, 38, 0.68),
            disk_border: srgb_rgba(255, 255, 255, 0.24),
            disk_shadow: srgb_rgba(0, 0, 0, 0.48),
            sector_idle: srgb_rgba(255, 255, 255, 0.08),
            sector_active: srgb_rgba(10, 132, 255, 0.88),
            sector_empty: srgb_rgba(255, 255, 255, 0.03),
            divider: srgb_rgba(255, 255, 255, 0.16),
            hub_fill: srgb_rgba(20, 22, 28, 0.78),
            hub_border: srgb_rgba(255, 255, 255, 0.22),
            hub_active_border: srgb_rgba(64, 156, 255, 0.92),
            text_primary: srgb_rgba(248, 250, 255, 0.95),
            text_secondary: srgb_rgba(204, 210, 222, 0.76),
            text_on_active: srgb_rgba(255, 255, 255, 1.0),
        }
    } else {
        RadialMenuPalette {
            disk_fill: srgb_rgba(248, 250, 255, 0.72),
            disk_border: srgb_rgba(255, 255, 255, 0.78),
            disk_shadow: srgb_rgba(0, 0, 0, 0.20),
            sector_idle: srgb_rgba(255, 255, 255, 0.44),
            sector_active: srgb_rgba(0, 122, 255, 0.90),
            sector_empty: srgb_rgba(0, 0, 0, 0.03),
            divider: srgb_rgba(0, 0, 0, 0.10),
            hub_fill: srgb_rgba(255, 255, 255, 0.84),
            hub_border: srgb_rgba(0, 0, 0, 0.12),
            hub_active_border: srgb_rgba(0, 122, 255, 0.90),
            text_primary: srgb_rgba(24, 28, 36, 0.94),
            text_secondary: srgb_rgba(88, 94, 108, 0.80),
            text_on_active: srgb_rgba(255, 255, 255, 1.0),
        }
    }
}

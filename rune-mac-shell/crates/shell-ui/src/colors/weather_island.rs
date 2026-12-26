//! Color tokens for the NodeLane-inspired Weather Island (sky palettes, atmospheric backdrop
//! layers, multicolor vector weather icons, horizontal temperature range bar, and glass pills).
//!
//! Kept centralized under `shell-ui::colors` so Layer-3 `feat-island` contains zero inline
//! color literals while achieving WCAG AA (`>= 5.0:1`) legibility across Light, Dark, and
//! Reduce Transparency modes.

use rune::Color;

use super::srgb_rgba;

/// Weather scene classification aligned with NodeLane Island's 7 sky themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherSkyScene {
    Clear,
    Cloud,
    Overcast,
    Fog,
    Rain,
    Storm,
    Snow,
}

impl WeatherSkyScene {
    /// Classifies an Open-Meteo WMO code into one of the 7 sky scenes.
    pub fn from_wmo_code(code: i64) -> Self {
        match code {
            0 | 1 => Self::Clear,
            2 => Self::Cloud,
            3 => Self::Overcast,
            5..=10 | 34 | 45 | 47 | 48 => Self::Fog,
            38 | 71..=77 | 85 | 86 => Self::Snow,
            95..=99 => Self::Storm,
            _ => Self::Rain,
        }
    }

    /// Parses a short scene tag (`"clear"`, `"cloud"`, `"overcast"`, `"fog"`, `"rain"`,
    /// `"storm"`, `"snow"`) or SF-Symbol fallback.
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "clear" | "sun.max" | "moon" => Self::Clear,
            "cloud" | "cloud.sun" => Self::Cloud,
            "overcast" => Self::Overcast,
            "fog" => Self::Fog,
            "storm" | "cloud.bolt" => Self::Storm,
            "snow" => Self::Snow,
            _ => Self::Rain,
        }
    }
}

/// Complete palette for rendering the NodeLane-style Weather Island card and vector artwork.
#[derive(Clone, Copy, Debug)]
pub struct WeatherIslandPalette {
    pub sky_top: Color,
    pub sky_mid: Color,
    pub sky_bottom: Color,
    pub mountain_far: Color,
    pub mountain_near: Color,
    pub haze_tint: Color,
    pub rain_bright: Color,
    pub rain_soft: Color,
    pub snow_bright: Color,
    pub snow_soft: Color,
    pub star_tint: Color,
    pub sun_glow_core: Color,
    pub sun_glow_outer: Color,
    pub moon_glow_core: Color,
    pub storm_glow: Color,
    pub lightning_tint: Color,
    pub fog_band: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub sky_blue: Color,
    pub gold: Color,
    pub ice: Color,
    pub range_ring: Color,
    pub cloud_top: Color,
    pub cloud_mid: Color,
    pub cloud_bottom: Color,
    pub sun_top: Color,
    pub sun_bottom: Color,
    pub pill_bg: Color,
    pub pill_hover: Color,
    pub pill_border: Color,
    pub obs_bg: Color,
    pub obs_divider: Color,
    pub arc_horizon: Color,
    pub arc_stroke: Color,
    pub arc_sun_halo: Color,
}

#[inline]
fn rgb(r: u8, g: u8, b: u8) -> Color {
    srgb_rgba(r, g, b, 1.0)
}

#[inline]
fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    srgb_rgba(r, g, b, f32::from(a) / 255.0)
}

/// Resolves the [`WeatherIslandPalette`] for `scene`, `is_day`, and `reduce_transparency`.
pub fn weather_island_palette(
    scene: WeatherSkyScene,
    is_day: bool,
    reduce_transparency: bool,
) -> WeatherIslandPalette {
    let (sky_top, sky_mid, sky_bottom) = if reduce_transparency {
        match scene {
            WeatherSkyScene::Clear if is_day => (rgb(14, 52, 92), rgb(11, 38, 68), rgb(9, 25, 46)),
            WeatherSkyScene::Storm => (rgb(26, 25, 54), rgb(20, 19, 42), rgb(13, 13, 28)),
            WeatherSkyScene::Snow => (rgb(24, 48, 70), rgb(18, 36, 54), rgb(12, 24, 38)),
            _ => (rgb(14, 32, 50), rgb(11, 25, 40), rgb(8, 17, 29)),
        }
    } else {
        match (scene, is_day) {
            (WeatherSkyScene::Clear, true) => (rgb(16, 66, 114), rgb(21, 58, 96), rgb(9, 24, 46)),
            (WeatherSkyScene::Clear, false) => (rgb(12, 26, 56), rgb(15, 29, 58), rgb(7, 14, 30)),
            (WeatherSkyScene::Cloud, true) => (rgb(22, 62, 96), rgb(24, 52, 80), rgb(10, 24, 43)),
            (WeatherSkyScene::Cloud, false) => (rgb(15, 30, 56), rgb(18, 32, 58), rgb(8, 15, 31)),
            (WeatherSkyScene::Overcast, true) => (rgb(34, 50, 68), rgb(26, 39, 55), rgb(12, 20, 34)),
            (WeatherSkyScene::Overcast, false) => (rgb(19, 27, 42), rgb(16, 24, 38), rgb(9, 14, 26)),
            (WeatherSkyScene::Fog, true) => (rgb(44, 60, 68), rgb(32, 46, 54), rgb(14, 24, 34)),
            (WeatherSkyScene::Fog, false) => (rgb(20, 34, 42), rgb(17, 29, 38), rgb(9, 17, 25)),
            (WeatherSkyScene::Rain, true) => (rgb(15, 44, 68), rgb(14, 36, 56), rgb(7, 19, 34)),
            (WeatherSkyScene::Rain, false) => (rgb(10, 24, 44), rgb(10, 22, 40), rgb(5, 13, 25)),
            (WeatherSkyScene::Storm, true) => (rgb(28, 28, 58), rgb(26, 25, 50), rgb(11, 12, 28)),
            (WeatherSkyScene::Storm, false) => (rgb(16, 15, 36), rgb(17, 15, 34), rgb(8, 8, 20)),
            (WeatherSkyScene::Snow, true) => (rgb(32, 62, 88), rgb(28, 52, 74), rgb(12, 26, 44)),
            (WeatherSkyScene::Snow, false) => (rgb(16, 31, 54), rgb(18, 33, 56), rgb(8, 16, 32)),
        }
    };

    let haze_tint = match scene {
        WeatherSkyScene::Clear => rgba(244, 251, 255, 12),
        WeatherSkyScene::Rain | WeatherSkyScene::Storm => rgba(9, 24, 49, 24),
        _ => rgba(231, 241, 255, 16),
    };

    WeatherIslandPalette {
        sky_top,
        sky_mid,
        sky_bottom,
        mountain_far: rgba(10, 33, 54, 118),
        mountain_near: rgba(8, 27, 50, 148),
        haze_tint,
        rain_bright: rgba(163, 217, 255, 68),
        rain_soft: rgba(163, 217, 255, 36),
        snow_bright: rgba(245, 251, 255, 150),
        snow_soft: rgba(217, 242, 255, 96),
        star_tint: rgba(217, 242, 255, 175),
        sun_glow_core: rgba(255, 246, 189, 86),
        sun_glow_outer: rgba(255, 225, 154, 28),
        moon_glow_core: rgba(186, 208, 255, 62),
        storm_glow: rgba(219, 184, 255, 72),
        lightning_tint: rgba(229, 214, 255, 68),
        fog_band: rgba(225, 245, 248, 38),
        text_primary: rgb(255, 255, 255),
        text_secondary: rgba(236, 246, 255, 224),
        text_muted: rgba(217, 242, 255, 178),
        sky_blue: rgb(133, 217, 255),
        gold: rgb(255, 212, 121),
        ice: rgb(217, 242, 255),
        range_ring: rgb(16, 36, 63),
        cloud_top: rgb(255, 255, 255),
        cloud_mid: rgb(224, 238, 248),
        cloud_bottom: rgb(180, 207, 229),
        sun_top: rgb(255, 246, 189),
        sun_bottom: rgb(255, 174, 54),
        pill_bg: if reduce_transparency {
            rgb(24, 42, 62)
        } else {
            rgba(255, 255, 255, 22)
        },
        pill_hover: if reduce_transparency {
            rgb(34, 56, 80)
        } else {
            rgba(255, 255, 255, 38)
        },
        pill_border: rgba(217, 242, 255, 42),
        obs_bg: if reduce_transparency {
            rgb(19, 36, 54)
        } else {
            rgba(219, 242, 255, 22)
        },
        obs_divider: rgba(219, 242, 255, 44),
        arc_horizon: rgba(217, 242, 255, 64),
        arc_stroke: rgba(255, 212, 121, 190),
        arc_sun_halo: rgba(255, 212, 121, 76),
    }
}

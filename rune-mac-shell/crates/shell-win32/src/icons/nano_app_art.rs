//! Procedural macOS-style squircle Dock icons for NanoDock's built-in in-process suite apps
//! (`NanoFiles`, `NanoMonitor`, `NanoSearch`, `NanoArchive`, `NanoAppManager`, `NanoWidgets`).
//!
//! Each icon is rasterized with 2x2 supersampling at the requested physical size so it scales
//! crisply across 100%-300% DPI displays without colliding with `NanoDock.exe` / `shell-app.exe`.

use crate::window_tracker::{
    OWN_APP_ID_APPMGR, OWN_APP_ID_ARCHIVE, OWN_APP_ID_FILES, OWN_APP_ID_MONITOR,
    OWN_APP_ID_SEARCH, OWN_APP_ID_WIDGETS,
};

use super::IconRgba;
use super::dock_art;

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[inline]
fn rgba(r: f32, g: f32, b: f32) -> [u8; 4] {
    [
        r.clamp(0.0, 255.0) as u8,
        g.clamp(0.0, 255.0) as u8,
        b.clamp(0.0, 255.0) as u8,
        255,
    ]
}

#[inline]
fn blend_over(dst: [u8; 4], src: [f32; 3], alpha: f32) -> [u8; 4] {
    let a = alpha.clamp(0.0, 1.0);
    [
        lerp(f32::from(dst[0]), src[0], a).clamp(0.0, 255.0) as u8,
        lerp(f32::from(dst[1]), src[1], a).clamp(0.0, 255.0) as u8,
        lerp(f32::from(dst[2]), src[2], a).clamp(0.0, 255.0) as u8,
        dst[3],
    ]
}

#[inline]
fn in_squircle(dx: f32, dy: f32, r: f32) -> bool {
    dx.powi(4) + dy.powi(4) <= r.powi(4)
}

#[inline]
fn in_rounded_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = ((x1 - x0) * 0.5 - r).max(0.0);
    let hy = ((y1 - y0) * 0.5 - r).max(0.0);
    let qx = ((x - cx).abs() - hx).max(0.0);
    let qy = ((y - cy).abs() - hy).max(0.0);
    qx * qx + qy * qy <= r * r
}

#[inline]
fn dist_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let denom = (abx * abx + aby * aby).max(1e-6);
    let t = (((px - ax) * abx + (py - ay) * aby) / denom).clamp(0.0, 1.0);
    (px - (ax + abx * t)).hypot(py - (ay + aby * t))
}

fn raster(size: u32, sample: impl Fn(f32, f32) -> [u8; 4]) -> IconRgba {
    let size = size.max(16);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u16; 4];
            for dy in [0.25, 0.75] {
                for dx in [0.25, 0.75] {
                    let c = sample((x as f32 + dx) / size as f32, (y as f32 + dy) / size as f32);
                    for (total, value) in sum.iter_mut().zip(c) {
                        *total += u16::from(value);
                    }
                }
            }
            pixels.extend(sum.map(|value| (value / 4) as u8));
        }
    }
    IconRgba {
        width: size,
        height: size,
        pixels,
    }
}

/// Returns the deterministic disk-cache version tag when `app_id` has a dedicated procedural
/// Nano suite icon, or `None` for regular external apps and `NanoDock` Settings.
pub fn own_app_icon_cache_tag(app_id: &str) -> Option<&'static [u8]> {
    let trimmed = app_id.trim();
    if trimmed.eq_ignore_ascii_case(OWN_APP_ID_FILES) {
        Some(b"dock-nanofiles-v1")
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_MONITOR) {
        Some(b"dock-nanomonitor-v1")
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_SEARCH) {
        Some(b"dock-nanosearch-v1")
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_ARCHIVE) {
        Some(b"dock-nanoarchive-v1")
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_APPMGR) {
        Some(b"dock-nanoappmgr-v1")
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_WIDGETS) {
        Some(b"dock-nanowidgets-v1")
    } else {
        None
    }
}

/// Returns `true` when `app_id` renders a dedicated Nano suite squircle icon.
#[inline]
pub fn is_own_app_with_dedicated_icon(app_id: &str) -> bool {
    own_app_icon_cache_tag(app_id).is_some()
}

/// Renders the dedicated procedural macOS-style icon for a Nano suite app (`NanoFiles`,
/// `NanoMonitor`, `NanoSearch`, `NanoArchive`, `NanoAppManager`, `NanoWidgets`) at `size` px.
pub fn render_own_app_icon(app_id: &str, size: u32) -> Option<IconRgba> {
    let trimmed = app_id.trim();
    if trimmed.eq_ignore_ascii_case(OWN_APP_ID_FILES) {
        Some(dock_art::finder(size))
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_MONITOR) {
        Some(nano_monitor(size))
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_SEARCH) {
        Some(nano_search(size))
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_ARCHIVE) {
        Some(nano_archive(size))
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_APPMGR) {
        Some(nano_app_manager(size))
    } else if trimmed.eq_ignore_ascii_case(OWN_APP_ID_WIDGETS) {
        Some(nano_widgets(size))
    } else {
        None
    }
}

/// `NanoMonitor`: macOS Activity Monitor-style dark obsidian glass screen inside a brushed
/// aluminum bezel with subtle telemetry gridlines and a glowing emerald ECG pulse waveform.
pub fn nano_monitor(size: u32) -> IconRgba {
    const WAVE_PTS: [(f32, f32); 9] = [
        (0.14, 0.54),
        (0.29, 0.54),
        (0.35, 0.44),
        (0.41, 0.62),
        (0.48, 0.27),
        (0.56, 0.72),
        (0.63, 0.47),
        (0.70, 0.54),
        (0.86, 0.54),
    ];
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }
        // Brushed metallic outer bezel
        if !in_squircle(dx, dy, 0.402) {
            let v = lerp(228.0, 170.0, y);
            return rgba(v, v + 4.0, v + 9.0);
        }
        // Crisp dark inner rim
        if !in_squircle(dx, dy, 0.391) {
            return [14, 22, 26, 255];
        }

        // Deep obsidian emerald-tinted screen base
        let mut base = rgba(lerp(18.0, 10.0, y), lerp(31.0, 18.0, y), lerp(34.0, 22.0, y));

        // Subtle telemetry oscilloscope gridlines
        let gx = ((x - 0.14) / 0.12).fract().abs();
        let gy = ((y - 0.18) / 0.16).fract().abs();
        if gx < 0.045 || gy < 0.045 {
            base = blend_over(base, [56.0, 160.0, 128.0], 0.13);
        }

        // Distance to ECG pulse polyline
        let mut min_d = f32::MAX;
        for seg in WAVE_PTS.windows(2) {
            let d = dist_segment(x, y, seg[0].0, seg[0].1, seg[1].0, seg[1].1);
            if d < min_d {
                min_d = d;
            }
        }
        // Soft emerald bloom halo
        if min_d < 0.075 {
            let glow = (1.0 - min_d / 0.075).powi(2) * 0.52;
            base = blend_over(base, [48.0, 245.0, 170.0], glow);
        }
        // Crisp bright core trace
        if min_d < 0.021 {
            return [136, 255, 206, 255];
        }
        if min_d < 0.029 {
            return [54, 232, 158, 255];
        }

        // Subtle top glass sheen
        if y < 0.34 {
            let sheen = ((0.34 - y) / 0.34).powi(2) * 0.10;
            base = blend_over(base, [255.0, 255.0, 255.0], sheen);
        }
        base
    })
}

/// `NanoSearch`: macOS Spotlight-style vivid sapphire-to-indigo enamel squircle with a crisp
/// white magnifying glass ring, translucent lens glint, and rounded diagonal handle.
pub fn nano_search(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }

        let t = (y * 0.85 + x * 0.15).clamp(0.0, 1.0);
        let mut base = rgba(
            lerp(54.0, 22.0, t),
            lerp(178.0, 82.0, t),
            lerp(255.0, 236.0, t),
        );

        // Subtle upper specular highlight
        if y < 0.42 {
            let sheen = ((0.42 - y) / 0.42).powi(2) * 0.16;
            base = blend_over(base, [255.0, 255.0, 255.0], sheen);
        }

        // Magnifying glass geometry
        let lx = x - 0.445;
        let ly = y - 0.435;
        let r_lens = lx.hypot(ly);

        // Diagonal handle (from bottom-right of lens rim)
        let d_handle = dist_segment(x, y, 0.585, 0.575, 0.745, 0.735);
        // Subtle drop shadow beneath handle & ring
        let r_shadow = (x - 0.455).hypot(y - 0.455);
        let d_handle_sh = dist_segment(x, y, 0.595, 0.595, 0.755, 0.755);
        if (r_shadow - 0.195).abs() < 0.044 || d_handle_sh < 0.046 {
            base = blend_over(base, [10.0, 36.0, 108.0], 0.24);
        }

        // Translucent bright glass fill inside lens
        if r_lens < 0.165 {
            base = blend_over(base, [222.0, 245.0, 255.0], 0.24);
            // Crisp specular arc glint in top-left of lens
            let glint_r = (lx + 0.03).hypot(ly + 0.03);
            if lx < -0.01 && ly < -0.01 && (0.075..=0.115).contains(&glint_r) {
                base = blend_over(base, [255.0, 255.0, 255.0], 0.55);
            }
        }

        // Handle & outer ring in crisp porcelain white
        if d_handle < 0.039 || (0.156..=0.224).contains(&r_lens) {
            let v = lerp(255.0, 232.0, y);
            return rgba(v, v, (v + 6.0).min(255.0));
        }

        base
    })
}

/// `NanoArchive`: macOS Archive Utility-style warm amber-gold/craft squircle with a crisp
/// centered metallic zipper track, interlocking teeth, and polished silver pull-tab.
pub fn nano_archive(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }

        // Warm golden-amber craft enamel gradient
        let mut base = rgba(
            lerp(246.0, 206.0, y),
            lerp(186.0, 124.0, y),
            lerp(76.0, 34.0, y),
        );

        // Subtle inner archival card fold border
        if !in_squircle(dx, dy, 0.422) {
            base = blend_over(base, [255.0, 240.0, 204.0], 0.26);
        }

        // Recessed dark-bronze zipper channel down the center
        if in_rounded_rect(x, y, 0.432, 0.095, 0.568, 0.905, 0.04) {
            base = rgba(lerp(96.0, 68.0, y), lerp(64.0, 44.0, y), lerp(32.0, 20.0, y));

            // Alternating silver zipper teeth above the pull slider
            if (0.12..=0.52).contains(&y) {
                let row = ((y - 0.12) / 0.048).floor() as i32;
                let frac_y = ((y - 0.12) / 0.048).fract();
                if (0.18..=0.78).contains(&frac_y) {
                    let is_left = row % 2 == 0;
                    let on_tooth = if is_left {
                        (0.445..=0.512).contains(&x)
                    } else {
                        (0.488..=0.555).contains(&x)
                    };
                    if on_tooth {
                        let v = lerp(244.0, 198.0, frac_y);
                        return rgba(v, v + 2.0, v + 5.0);
                    }
                }
            }
        }

        // Zipper slider head & hanging metallic pull-tab ring
        let in_slider_shadow = in_rounded_rect(x, y, 0.405, 0.525, 0.595, 0.650, 0.032)
            || in_rounded_rect(x, y, 0.426, 0.635, 0.574, 0.835, 0.048);
        if in_slider_shadow {
            base = blend_over(base, [40.0, 22.0, 8.0], 0.30);
        }

        // Hanging pull-tab body with oblong cutout hole
        let in_tab = in_rounded_rect(x, y, 0.432, 0.618, 0.568, 0.818, 0.048);
        let in_tab_hole = in_rounded_rect(x, y, 0.468, 0.688, 0.532, 0.776, 0.024);
        if in_tab && !in_tab_hole {
            let v = lerp(248.0, 196.0, (y - 0.618) / 0.20);
            return rgba(v, v + 3.0, v + 7.0);
        }

        // Slider crown cap
        if in_rounded_rect(x, y, 0.412, 0.512, 0.588, 0.635, 0.032) {
            let v = lerp(255.0, 212.0, (y - 0.512) / 0.123);
            return rgba(v, v + 2.0, v + 6.0);
        }

        base
    })
}

/// `NanoAppManager`: macOS App Store / Package Manager-style royal-blue squircle with a crisp
/// 2x2 rounded application-tile grid emblem.
pub fn nano_app_manager(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }

        let mut base = rgba(
            lerp(72.0, 44.0, y),
            lerp(136.0, 74.0, y),
            lerp(252.0, 224.0, y),
        );

        let tiles = [
            (0.24, 0.24, 0.465, 0.465, false),
            (0.535, 0.24, 0.76, 0.465, true),
            (0.24, 0.535, 0.465, 0.76, false),
            (0.535, 0.535, 0.76, 0.76, false),
        ];
        for (x0, y0, x1, y1, accent) in tiles {
            if in_rounded_rect(x, y, x0 + 0.01, y0 + 0.016, x1 + 0.01, y1 + 0.016, 0.055) {
                base = blend_over(base, [14.0, 28.0, 96.0], 0.22);
            }
            if in_rounded_rect(x, y, x0, y0, x1, y1, 0.055) {
                return if accent {
                    rgba(148.0, 232.0, 255.0)
                } else {
                    let v = lerp(252.0, 232.0, y);
                    rgba(v, v + 2.0, 255.0)
                };
            }
        }
        base
    })
}

/// `NanoWidgets`: macOS Widgets-style violet-to-coral squircle with a crisp 3-tile bento layout.
pub fn nano_widgets(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }

        let t = (x * 0.45 + y * 0.55).clamp(0.0, 1.0);
        let mut base = rgba(
            lerp(148.0, 240.0, t),
            lerp(82.0, 102.0, t),
            lerp(246.0, 168.0, t),
        );

        // Left tall widget card + two stacked right widget cards
        let cards = [
            (0.22, 0.24, 0.47, 0.76, 0.065),
            (0.53, 0.24, 0.78, 0.47, 0.065),
            (0.53, 0.53, 0.78, 0.76, 0.065),
        ];
        for (x0, y0, x1, y1, r) in cards {
            if in_rounded_rect(x, y, x0 + 0.01, y0 + 0.015, x1 + 0.01, y1 + 0.015, r) {
                base = blend_over(base, [56.0, 16.0, 84.0], 0.22);
            }
            if in_rounded_rect(x, y, x0, y0, x1, y1, r) {
                let v = lerp(254.0, 238.0, y);
                return rgba(v, v, 255.0);
            }
        }
        base
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedicated_own_app_icons_render_non_empty_and_distinct() {
        let ids = [
            OWN_APP_ID_FILES,
            OWN_APP_ID_MONITOR,
            OWN_APP_ID_SEARCH,
            OWN_APP_ID_ARCHIVE,
            OWN_APP_ID_APPMGR,
            OWN_APP_ID_WIDGETS,
        ];
        let mut rendered = Vec::new();
        for id in ids {
            assert!(is_own_app_with_dedicated_icon(id), "{id} should have dedicated icon");
            assert!(own_app_icon_cache_tag(id).is_some());
            let icon = render_own_app_icon(id, 64).expect("icon");
            assert_eq!(icon.width, 64);
            assert_eq!(icon.height, 64);
            assert!(icon.pixels.iter().skip(3).step_by(4).any(|&a| a > 200));
            rendered.push((id, icon.pixels));
        }
        for i in 0..rendered.len() {
            for j in (i + 1)..rendered.len() {
                assert_ne!(
                    rendered[i].1, rendered[j].1,
                    "{} and {} must have distinct artwork",
                    rendered[i].0, rendered[j].0
                );
            }
        }
        if let Ok(dir) = std::env::var("NANO_APP_ART_PREVIEW_DIR") {
            let _ = std::fs::create_dir_all(&dir);
            let icon_px = 128u32;
            let pad = 20u32;
            let cols = ids.len() as u32;
            let strip_w = cols * icon_px + (cols + 1) * pad;
            let row_h = icon_px + pad * 2;
            let total_h = row_h * 3;
            let mut canvas = vec![0u8; (strip_w * total_h * 4) as usize];
            let row_bgs: [[u8; 4]; 3] = [
                [242, 244, 248, 255], // Light
                [28, 30, 36, 255],    // Dark
                [214, 218, 224, 255], // Reduce Transparency matte
            ];
            for (row_idx, bg) in row_bgs.iter().enumerate() {
                let y0 = row_idx as u32 * row_h;
                for y in y0..(y0 + row_h) {
                    for x in 0..strip_w {
                        let o = ((y * strip_w + x) * 4) as usize;
                        canvas[o..o + 4].copy_from_slice(bg);
                    }
                }
                for (col_idx, id) in ids.iter().enumerate() {
                    let ic = render_own_app_icon(id, icon_px).expect("preview icon");
                    let straight = ic.to_straight_rgba();
                    let ox = pad + col_idx as u32 * (icon_px + pad);
                    let oy = y0 + pad;
                    for sy in 0..icon_px {
                        for sx in 0..icon_px {
                            let s = ((sy * icon_px + sx) * 4) as usize;
                            let a = f32::from(straight[s + 3]) / 255.0;
                            let d = (((oy + sy) * strip_w + (ox + sx)) * 4) as usize;
                            for ch in 0..3 {
                                let out = f32::from(canvas[d + ch]) * (1.0 - a)
                                    + f32::from(straight[s + ch]) * a;
                                canvas[d + ch] = out.round().clamp(0.0, 255.0) as u8;
                            }
                            canvas[d + 3] = 255;
                        }
                    }
                }
            }
            let out_path = std::path::PathBuf::from(dir).join("nano_suite_icons_preview.png");
            image::save_buffer(
                &out_path,
                &canvas,
                strip_w,
                total_h,
                image::ColorType::Rgba8,
            )
            .expect("save nano suite icon preview");
        }
    }
}

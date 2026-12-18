//! Dock artwork is rasterized at the requested physical size before mipmap generation.
use std::path::Path;

use super::IconRgba;
use crate::DockAppEntry;

/// Built-in Windows system apps that receive procedural macOS-style artwork when
/// `preferences.mac_icons` is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacStyledApp {
    Finder,
    Terminal,
    Settings,
    Calculator,
    Notes,
}

fn path_file_name_lower(path: Option<&Path>) -> Option<String> {
    path.and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
}

fn app_id_file_name_lower(app_id: &str) -> Option<String> {
    let trimmed = app_id.trim();
    if trimmed.contains('\\') || trimmed.contains('/') {
        Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn is_file_manager(entry: &DockAppEntry) -> bool {
    if entry.app_id.eq_ignore_ascii_case("microsoft.windows.explorer") {
        return true;
    }
    entry
        .exe_path
        .as_deref()
        .or(entry.launch_path.as_deref())
        .and_then(|path| path.file_name())
        .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"))
}

/// Identifies whether `entry` maps to one of the supported macOS-style system icons.
pub fn mac_styled_app(entry: &DockAppEntry) -> Option<MacStyledApp> {
    if is_file_manager(entry) {
        return Some(MacStyledApp::Finder);
    }

    let id_lower = entry.app_id.trim().to_ascii_lowercase();
    let launch_lower = entry
        .launch_path
        .as_deref()
        .and_then(|p| p.to_str())
        .map(|s| s.to_ascii_lowercase());

    let matches_aumid = |needle: &str| {
        id_lower.contains(needle)
            || launch_lower
                .as_deref()
                .is_some_and(|lp| lp.contains(needle))
    };

    if matches_aumid("microsoft.windowsterminal")
        || matches_aumid("microsoft.windows.powershell")
    {
        return Some(MacStyledApp::Terminal);
    }
    if matches_aumid("windows.immersivecontrolpanel")
        || id_lower == "microsoft.windows.controlpanel"
        || id_lower == "microsoft.windows.settings"
    {
        return Some(MacStyledApp::Settings);
    }
    if matches_aumid("microsoft.windowscalculator") {
        return Some(MacStyledApp::Calculator);
    }
    if matches_aumid("microsoft.windowsnotepad") {
        return Some(MacStyledApp::Notes);
    }

    let names = [
        path_file_name_lower(entry.exe_path.as_deref()),
        path_file_name_lower(entry.launch_path.as_deref()),
        app_id_file_name_lower(&entry.app_id),
    ];

    for name in names.iter().flatten() {
        match name.as_str() {
            "wt.exe" | "windowsterminal.exe" | "powershell.exe" | "pwsh.exe" | "cmd.exe"
            | "conhost.exe" => return Some(MacStyledApp::Terminal),
            "systemsettings.exe" | "control.exe" => return Some(MacStyledApp::Settings),
            "calc.exe" | "calculatorapp.exe" | "calculator.exe" => {
                return Some(MacStyledApp::Calculator);
            }
            "notepad.exe" => return Some(MacStyledApp::Notes),
            _ => {}
        }
    }

    None
}

/// Returns `true` if `entry` has a procedural macOS-style icon replacement.
pub fn is_mac_styled_app(entry: &DockAppEntry) -> bool {
    mac_styled_app(entry).is_some()
}

/// Renders the macOS-style procedural icon for `entry` at `size` physical pixels, if supported.
pub fn render_mac_styled_icon(entry: &DockAppEntry, size: u32) -> Option<IconRgba> {
    match mac_styled_app(entry)? {
        MacStyledApp::Finder => Some(finder(size)),
        MacStyledApp::Terminal => Some(terminal(size)),
        MacStyledApp::Settings => Some(settings(size)),
        MacStyledApp::Calculator => Some(calculator(size)),
        MacStyledApp::Notes => Some(notes(size)),
    }
}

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
                    let rgba = sample((x as f32 + dx) / size as f32, (y as f32 + dy) / size as f32);
                    for (total, value) in sum.iter_mut().zip(rgba) {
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

/// Two interlocking profiles on a blue enamel tile.
pub fn finder(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if dx.powi(4) + dy.powi(4) > 0.45_f32.powi(4) {
            return [0; 4];
        }
        let eye = (dx.abs() - 0.196).powi(2) + ((y - 0.339).abs() - 0.042).max(0.).powi(2);
        let smile = 0.746 - 1.42 * dx * dx;
        if eye < 0.018_f32.powi(2) || (dx.abs() < 0.285 && (y - smile).abs() < 0.017) {
            return [20, 48, 84, 255];
        }
        let split = if y < 0.554 {
            0.424 + 0.71 * (y - 0.57).powi(2)
        } else {
            0.54 + 0.51 * (y - 0.57).powi(2)
        };
        if x < split {
            [(47. - y * 37.) as u8, (197. - 84. * y) as u8, 255, 255]
        } else {
            [(243. - 55. * y) as u8, (253. - 33. * y) as u8, 255, 255]
        }
    })
}

/// Brushed silver wastebasket with a rolled lip and folded paper when occupied.
pub fn wastebasket(size: u32, empty: bool) -> IconRgba {
    raster(size, |x, y| {
        let dx = (x - 0.5).abs();
        let lip = (dx / 0.367).powi(2) + ((y - 0.194) / 0.095).powi(2);
        if lip < 1.0 && lip > 0.76 {
            return [248, 251, 255, 255];
        }
        let paper = !empty
            && ((x > 0.28 && x < 0.57 && y > 0.04 + 0.33 * (x - 0.28))
                || (x > 0.51 && x < 0.75 && y > 0.06 + 0.34 * (0.75 - x)));
        if paper && y < 0.25 {
            return if x < 0.54 {
                [255, 253, 242, 255]
            } else {
                [174, 211, 248, 255]
            };
        }
        if lip <= 0.76 {
            return [108, 124, 140, 255];
        }
        let radius = 0.366 - (y - 0.19) * 0.128;
        if dx > radius || y < 0.19 || y > 0.946 - 0.065 * (dx / radius).powi(2) {
            return [0; 4];
        }
        let side = dx / radius;
        let highlight = (1.0 - ((x - 0.34) / 0.12).abs()).max(0.);
        let shade = 223. - 63. * side.powi(3) + 22. * highlight - 23. * y;
        let v = if y > 0.886 - 0.04 * side {
            shade - 24.
        } else {
            shade
        };
        [v as u8, (v + 7.) as u8, (v + 16.) as u8, 255]
    })
}

/// macOS Terminal-style dark screen inside a brushed aluminum bezel with a crisp `>_` prompt.
pub fn terminal(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }
        // Aluminum outer bezel
        if !in_squircle(dx, dy, 0.396) {
            let v = lerp(226.0, 174.0, y);
            return rgba(v, v + 3.0, v + 8.0);
        }
        // Subtle dark recessed inner rim
        if !in_squircle(dx, dy, 0.386) {
            return [18, 20, 24, 255];
        }
        // Crisp `>_` prompt
        let d_chevron_top = dist_segment(x, y, 0.24, 0.30, 0.37, 0.40);
        let d_chevron_bot = dist_segment(x, y, 0.37, 0.40, 0.24, 0.50);
        let d_cursor = dist_segment(x, y, 0.43, 0.50, 0.58, 0.50);
        if d_chevron_top < 0.023 || d_chevron_bot < 0.023 || d_cursor < 0.021 {
            return [244, 247, 252, 255];
        }
        // Midnight screen gradient
        rgba(lerp(46.0, 22.0, y), lerp(49.0, 24.0, y), lerp(56.0, 29.0, y))
    })
}

/// macOS System Settings-style brushed aluminum tile with a precision 12-tooth metallic gear.
pub fn settings(size: u32) -> IconRgba {
    const SPOKE_ANGLES: [f32; 3] = [
        -std::f32::consts::FRAC_PI_2,
        std::f32::consts::FRAC_PI_6,
        5.0 * std::f32::consts::FRAC_PI_6,
    ];
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }
        let r = dx.hypot(dy);
        let theta = dy.atan2(dx);

        // Center bore hole
        if r < 0.062 {
            return [44, 48, 56, 255];
        }
        // Polished center hub ring
        if r < 0.114 {
            let v = lerp(218.0, 158.0, y);
            return rgba(v, v + 3.0, v + 8.0);
        }

        // 12-tooth outer gear ring + 3 radial spokes
        let tooth = ((theta * 12.0).cos() * 2.6).clamp(-1.0, 1.0);
        let r_gear_out = 0.305 + 0.044 * tooth;
        let on_gear_ring = r <= r_gear_out && r >= 0.214;
        let on_spoke = r < 0.222
            && SPOKE_ANGLES.iter().any(|&a| {
                dist_segment(dx, dy, 0.0, 0.0, 0.222 * a.cos(), 0.222 * a.sin()) < 0.024
            });
        if on_gear_ring || on_spoke {
            let sheen = (1.0 - (dx + 0.08).abs() * 2.2).max(0.0) * 14.0;
            let v = lerp(108.0, 56.0, y) + sheen;
            return rgba(v, v + 4.0, v + 10.0);
        }

        // Subtle outer metallic recess ring
        if (0.376..=0.394).contains(&r) {
            let v = lerp(188.0, 152.0, y);
            return rgba(v, v + 3.0, v + 7.0);
        }

        // Brushed silver tile background
        let v = lerp(232.0, 182.0, y);
        rgba(v, v + 3.0, v + 8.0)
    })
}

/// macOS Calculator-style charcoal tile with a dark display well and rounded keypad grid.
pub fn calculator(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }
        // Top display well
        if in_rounded_rect(x, y, 0.15, 0.14, 0.85, 0.32, 0.045) {
            let v = lerp(30.0, 22.0, (y - 0.14) / 0.18);
            return rgba(v, v + 2.0, v + 5.0);
        }

        // 4-column x 3-row rounded keypad
        let col_x = [0.15_f32, 0.333, 0.516, 0.699];
        let btn_w = 0.151;
        let row_y = [0.38_f32, 0.546, 0.712];
        let btn_h = 0.136;
        let btn_r = 0.044;

        for (r_idx, &ry) in row_y.iter().enumerate() {
            if y < ry || y > ry + btn_h {
                continue;
            }
            let local_t = (y - ry) / btn_h;
            // Bottom-left wide "0" key spans columns 0..=1
            if r_idx == 2 && in_rounded_rect(x, y, col_x[0], ry, col_x[1] + btn_w, ry + btn_h, btn_r)
            {
                let v = lerp(94.0, 78.0, local_t);
                return rgba(v, v + 2.0, v + 7.0);
            }
            for (c_idx, &cx) in col_x.iter().enumerate() {
                if r_idx == 2 && c_idx <= 1 {
                    continue;
                }
                if in_rounded_rect(x, y, cx, ry, cx + btn_w, ry + btn_h, btn_r) {
                    return if c_idx == 3 {
                        // Signature macOS Calculator orange operator column
                        rgba(255.0, lerp(168.0, 146.0, local_t), lerp(24.0, 8.0, local_t))
                    } else if r_idx == 0 {
                        // Top function row
                        let v = lerp(128.0, 108.0, local_t);
                        rgba(v, v + 3.0, v + 8.0)
                    } else {
                        // Standard digit keys
                        let v = lerp(94.0, 78.0, local_t);
                        rgba(v, v + 2.0, v + 7.0)
                    };
                }
            }
        }

        // Charcoal aluminum body
        rgba(lerp(64.0, 34.0, y), lerp(67.0, 37.0, y), lerp(74.0, 42.0, y))
    })
}

/// macOS Notes-style notepad with a golden header band, perforated tear line, and ruled paper.
pub fn notes(size: u32) -> IconRgba {
    raster(size, |x, y| {
        let dx = x - 0.5;
        let dy = y - 0.5;
        if !in_squircle(dx, dy, 0.45) {
            return [0; 4];
        }
        // Golden yellow header band
        if y < 0.295 {
            let t = (y / 0.295).clamp(0.0, 1.0);
            return rgba(255.0, lerp(218.0, 184.0, t), lerp(28.0, 6.0, t));
        }
        // Subtle shadow + perforated separator
        if y < 0.322 {
            if y < 0.308 && ((x * 26.0) as i32) % 2 == 0 {
                return [192, 182, 160, 255];
            }
            return [234, 228, 216, 255];
        }
        // Ruled horizontal lines
        if (0.15..=0.85).contains(&x)
            && [0.46_f32, 0.61, 0.76]
                .iter()
                .any(|&ly| (y - ly).abs() < 0.008)
        {
            return [212, 206, 194, 255];
        }
        // Warm white paper body
        rgba(
            lerp(255.0, 244.0, y),
            lerp(253.0, 240.0, y),
            lerp(247.0, 231.0, y),
        )
    })
}

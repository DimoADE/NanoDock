//! Dock-specific fixed blur-pyramid envelope helper and re-exports of the shared optical bridge.

use shell_ui::DockBoundsDip;
use shell_ui::dock::DockOrientation;

#[allow(unused_imports)]
pub(crate) use crate::state::{
    OpticalBridgeHandle, TrackedOpticalCompositor, should_hide_dock_host_backdrop_for_optical_lens,
};

/// Computes a stable physical-pixel blur-pyramid cache envelope `[x, y, w, h]` around the Dock
/// pill so hover fisheye magnification stays strictly inside one fixed footprint (`0` re-blurs and
/// `0` pyramid reallocations while sweeping the cursor across icons).
///
/// Expects `resting_oriented_dip` and `animated_oriented_dip` already transformed into window DIPs
/// via `orientation.bounds(...)`.
pub(crate) fn compute_dock_lens_cache_footprint_px(
    resting_oriented_dip: DockBoundsDip,
    animated_oriented_dip: DockBoundsDip,
    window_size_px: (i32, i32),
    scale: f32,
    max_scale: f32,
    orientation: DockOrientation,
) -> Option<[f32; 4]> {
    if window_size_px.0 <= 0 || window_size_px.1 <= 0 {
        return None;
    }
    if resting_oriented_dip.width <= 1.0 || resting_oriented_dip.height <= 1.0 {
        return None;
    }
    let scale = if scale.is_finite() {
        scale.max(0.5)
    } else {
        1.0
    };
    let mag_extra = if max_scale.is_finite() {
        (max_scale - 1.0).clamp(0.0, 1.5)
    } else {
        0.5
    };
    let win_w = window_size_px.0 as f32;
    let win_h = window_size_px.1 as f32;
    // Generous bleed cushion covering `LiquidGlassSpec::glass_bleed_pt() * scale` so `rect_contains_rect`
    // remains true even when the Dock pill touches a canvas edge.
    let bleed_px = (28.0 * scale).ceil();

    let rx0 = resting_oriented_dip.x * scale;
    let ry0 = resting_oriented_dip.y * scale;
    let rx1 = (resting_oriented_dip.x + resting_oriented_dip.width) * scale;
    let ry1 = (resting_oriented_dip.y + resting_oriented_dip.height) * scale;

    let (mut x0, mut y0, mut x1, mut y1) = match orientation {
        DockOrientation::Bottom => {
            let axis_pad =
                ((resting_oriented_dip.width * 0.25 * mag_extra + 120.0 * mag_extra.max(0.25))
                    * scale)
                    .ceil();
            (
                (rx0 - axis_pad - bleed_px).max(-bleed_px),
                (ry0 - bleed_px).max(-bleed_px),
                (rx1 + axis_pad + bleed_px).min(win_w + bleed_px),
                (ry1 + bleed_px).min(win_h + bleed_px),
            )
        }
        DockOrientation::Left | DockOrientation::Right => {
            let axis_pad =
                ((resting_oriented_dip.height * 0.25 * mag_extra + 120.0 * mag_extra.max(0.25))
                    * scale)
                    .ceil();
            (
                (rx0 - bleed_px).max(-bleed_px),
                (ry0 - axis_pad - bleed_px).max(-bleed_px),
                (rx1 + bleed_px).min(win_w + bleed_px),
                (ry1 + axis_pad + bleed_px).min(win_h + bleed_px),
            )
        }
    };

    // Union with the current animated pill + bleed so rare edge cases (e.g. slide/drag) still hit.
    if animated_oriented_dip.width > 1.0 && animated_oriented_dip.height > 1.0 {
        let ax0 = (animated_oriented_dip.x * scale - bleed_px).max(-bleed_px);
        let ay0 = (animated_oriented_dip.y * scale - bleed_px).max(-bleed_px);
        let ax1 = ((animated_oriented_dip.x + animated_oriented_dip.width) * scale + bleed_px)
            .min(win_w + bleed_px);
        let ay1 = ((animated_oriented_dip.y + animated_oriented_dip.height) * scale + bleed_px)
            .min(win_h + bleed_px);
        x0 = x0.min(ax0);
        y0 = y0.min(ay0);
        x1 = x1.max(ax1);
        y1 = y1.max(ay1);
    }

    let w = (x1 - x0).max(0.0);
    let h = (y1 - y0).max(0.0);
    (w > 1.0 && h > 1.0).then_some([x0, y0, w, h])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_host_backdrop_hidden_only_when_liquid_glass_desktop_lens_is_live() {
        assert!(should_hide_dock_host_backdrop_for_optical_lens(false, false, 25, true));
        assert!(!should_hide_dock_host_backdrop_for_optical_lens(false, false, 25, false));
        assert!(!should_hide_dock_host_backdrop_for_optical_lens(false, true, 25, true));
        assert!(!should_hide_dock_host_backdrop_for_optical_lens(true, false, 25, true));
        assert!(!should_hide_dock_host_backdrop_for_optical_lens(false, false, 0, true));
    }

    #[test]
    fn dock_lens_cache_footprint_is_stable_across_hover_magnification() {
        let resting = DockBoundsDip {
            x: 300.0,
            y: 56.0,
            width: 500.0,
            height: 64.0,
            radius: 18.0,
        };
        let hovered_left = DockBoundsDip {
            x: 265.0,
            y: 56.0,
            width: 570.0,
            height: 64.0,
            radius: 18.0,
        };
        let hovered_right = DockBoundsDip {
            x: 260.0,
            y: 56.0,
            width: 580.0,
            height: 64.0,
            radius: 18.0,
        };
        let fp_rest = compute_dock_lens_cache_footprint_px(
            resting,
            resting,
            (1100, 128),
            1.0,
            1.48,
            DockOrientation::Bottom,
        )
        .unwrap();
        let fp_left = compute_dock_lens_cache_footprint_px(
            resting,
            hovered_left,
            (1100, 128),
            1.0,
            1.48,
            DockOrientation::Bottom,
        )
        .unwrap();
        let fp_right = compute_dock_lens_cache_footprint_px(
            resting,
            hovered_right,
            (1100, 128),
            1.0,
            1.48,
            DockOrientation::Bottom,
        )
        .unwrap();
        // Footprint stays bit-for-bit constant across rest and hover magnification.
        assert_eq!(fp_rest, fp_left);
        assert_eq!(fp_rest, fp_right);
        assert!(fp_rest[0] <= hovered_right.x - 16.0);
        assert!(fp_rest[0] + fp_rest[2] >= hovered_right.x + hovered_right.width + 16.0);
    }
}

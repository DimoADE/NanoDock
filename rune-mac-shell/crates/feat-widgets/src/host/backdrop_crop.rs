//! Cropped wallpaper Liquid Glass capture planning and hidden-surface rect helpers.

use std::sync::{Arc, Mutex};

use shell_compositor::{DesktopWidgetsSurfaceController, RectPx};

use crate::ui::DesktopWidgetsState;

use super::bridge::WidgetBackdropCaptureHandle;

/// Blur halo padding (in DIP, scaled by DPI) around the visible liquid-glass card union so
/// dual-filter Kawase blur taps and bezel refraction rays stay strictly inside the cropped
/// backdrop texture with zero edge darkening.
const WIDGET_BACKDROP_HALO_PAD_DIP: f32 = 64.0;
/// When the padded card union exceeds 80% of the monitor window area, fall back to capturing
/// the full window viewport so marginal savings don't pay extra crop churn during card drags.
const WIDGET_BACKDROP_FULLSCREEN_FALLBACK_RATIO: f64 = 0.80;

/// Tiny `2x2` hidden bounds anchored at a monitor's `work_area_origin_px` so an empty/disabled
/// `desktop_widgets` HWND stays on its own monitor (preserving DPI) without retaining a
/// full-screen D3D12 swapchain.
#[inline]
pub(crate) fn hidden_widget_surface_rect_px(origin_px: (i32, i32)) -> RectPx {
    RectPx::new(origin_px.0, origin_px.1, origin_px.0 + 2, origin_px.1 + 2)
}

/// Cropped wallpaper capture geometry for a desktop widgets window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetBackdropCropPlan {
    /// Screen-space `(left, top)` of the captured sub-rectangle.
    pub capture_pos_px: (i32, i32),
    /// Physical `(width, height)` of the captured sub-rectangle.
    pub capture_size_px: (i32, i32),
    /// Window-relative `[origin_x, origin_y]` in physical pixels (`capture_pos_px - win_rect.tl`).
    pub lens_origin_px: [i32; 2],
    /// Tight card union `[left, top, right, bottom]` in screen pixels (clamped to `win_rect`).
    pub lens_probe_px: [i32; 4],
}

/// Computes the cropped wallpaper capture sub-rectangle covering all visible liquid-glass widget
/// cards plus blur-halo padding, clamped to `win_rect`, naturally falling back to the full window
/// when the padded footprint exceeds 80% of the monitor surface.
pub fn plan_widget_backdrop_crop(
    win_rect: RectPx,
    backdrop_specs_dip: &[([f32; 4], f32, bool)],
    dpi_scale: f32,
) -> Option<WidgetBackdropCropPlan> {
    let win_w = win_rect.width();
    let win_h = win_rect.height();
    if win_w <= 0 || win_h <= 0 {
        return None;
    }
    let scale = dpi_scale.max(0.5);
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for &(r, _, skip) in backdrop_specs_dip {
        if skip {
            continue;
        }
        let l = win_rect.left + (r[0] * scale).floor() as i32;
        let t = win_rect.top + (r[1] * scale).floor() as i32;
        let ri = win_rect.left + ((r[0] + r[2]) * scale).ceil() as i32;
        let b = win_rect.top + ((r[1] + r[3]) * scale).ceil() as i32;
        min_x = min_x.min(l);
        min_y = min_y.min(t);
        max_x = max_x.max(ri);
        max_y = max_y.max(b);
    }
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let cl = min_x.max(win_rect.left);
    let ct = min_y.max(win_rect.top);
    let cr = max_x.min(win_rect.right);
    let cb = max_y.min(win_rect.bottom);
    if cr <= cl || cb <= ct {
        return None;
    }

    let pad_px = (WIDGET_BACKDROP_HALO_PAD_DIP * scale).ceil().max(64.0) as i32;
    let crop_l = cl.saturating_sub(pad_px).max(win_rect.left);
    let crop_t = ct.saturating_sub(pad_px).max(win_rect.top);
    let crop_r = cr.saturating_add(pad_px).min(win_rect.right);
    let crop_b = cb.saturating_add(pad_px).min(win_rect.bottom);
    let crop_w = crop_r - crop_l;
    let crop_h = crop_b - crop_t;
    let crop_area = (crop_w as f64) * (crop_h as f64);
    let win_area = (win_w as f64) * (win_h as f64);

    if crop_area > win_area * WIDGET_BACKDROP_FULLSCREEN_FALLBACK_RATIO {
        Some(WidgetBackdropCropPlan {
            capture_pos_px: (win_rect.left, win_rect.top),
            capture_size_px: (win_w, win_h),
            lens_origin_px: [0, 0],
            lens_probe_px: [cl, ct, cr, cb],
        })
    } else {
        Some(WidgetBackdropCropPlan {
            capture_pos_px: (crop_l, crop_t),
            capture_size_px: (crop_w, crop_h),
            lens_origin_px: [crop_l - win_rect.left, crop_t - win_rect.top],
            lens_probe_px: [cl, ct, cr, cb],
        })
    }
}

/// Synchronizes the wallpaper-only Liquid Glass backdrop capture for a desktop widgets surface.
pub(crate) fn sync_widget_backdrop_capture(
    state: &DesktopWidgetsState,
    surf: &DesktopWidgetsSurfaceController,
    backdrop_specs_dip: &[([f32; 4], f32, bool)],
    dpi_scale: f32,
    capture_slot: &Arc<Mutex<Option<Box<dyn WidgetBackdropCaptureHandle>>>>,
) {
    let Ok(mut guard) = capture_slot.try_lock() else {
        return;
    };
    let Some(capture) = guard.as_mut() else {
        return;
    };
    let hwnd = surf.hwnd();
    let want_liquid = surf.is_visible()
        && !state.occluded
        && !surf.is_fullscreen_suspended()
        && !state.reduce_transparency
        && !state.frosted
        && state.card_style.is_liquid_glass()
        && backdrop_specs_dip.iter().any(|(_, _, skip)| !*skip);
    let Some(plan) = surf
        .last_rect_px()
        .filter(|_| want_liquid && hwnd != 0)
        .and_then(|win_rect| plan_widget_backdrop_crop(win_rect, backdrop_specs_dip, dpi_scale))
    else {
        macos_optical::set_hwnd_lens_subrect_px(hwnd, None);
        capture.stop();
        return;
    };
    macos_optical::set_hwnd_lens_subrect_px(
        hwnd,
        Some(macos_optical::LensSubrectPx {
            origin_px: plan.lens_origin_px,
            size_px: [plan.capture_size_px.0 as u32, plan.capture_size_px.1 as u32],
        }),
    );
    capture.sync_wallpaper_only_with_lens(
        hwnd,
        plan.capture_pos_px,
        plan.capture_size_px,
        Some(plan.lens_probe_px),
        true,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_backdrop_crop_tightly_bounds_corner_cards_with_halo_padding() {
        let win = RectPx::new(1920, 0, 1920 + 3840, 2160);
        let specs = [
            ([1600.0, 40.0, 260.0, 160.0], 24.0, false),
            ([1600.0, 220.0, 260.0, 200.0], 24.0, false),
            ([20.0, 800.0, 300.0, 200.0], 24.0, true),
        ];
        let plan = plan_widget_backdrop_crop(win, &specs, 2.0)
            .expect("visible liquid-glass cards must produce a crop plan");

        assert_eq!(plan.lens_probe_px, [1920 + 3200, 80, 1920 + 3720, 840]);
        assert_eq!(plan.lens_origin_px, [3072, 0]);
        assert_eq!(plan.capture_pos_px, (1920 + 3072, 0));
        assert_eq!(plan.capture_size_px, (768, 968));
        let area_ratio = (plan.capture_size_px.0 as f64 * plan.capture_size_px.1 as f64)
            / (3840.0 * 2160.0);
        assert!(
            area_ratio < 0.15,
            "expected >85% area savings, got ratio {area_ratio}"
        );
    }

    #[test]
    fn widget_backdrop_crop_falls_back_to_full_window_above_80_percent_coverage() {
        let win = RectPx::new(0, 0, 1920, 1080);
        let specs = [
            ([20.0, 20.0, 200.0, 200.0], 20.0, false),
            ([1700.0, 860.0, 200.0, 200.0], 20.0, false),
        ];
        let plan = plan_widget_backdrop_crop(win, &specs, 1.0)
            .expect("spanning cards must fall back cleanly to full window");
        assert_eq!(plan.capture_pos_px, (0, 0));
        assert_eq!(plan.capture_size_px, (1920, 1080));
        assert_eq!(plan.lens_origin_px, [0, 0]);
    }

    #[test]
    fn widget_backdrop_crop_returns_none_when_all_cards_skipped_or_offscreen() {
        let win = RectPx::new(0, 0, 1920, 1080);
        assert!(
            plan_widget_backdrop_crop(win, &[([10.0, 10.0, 100.0, 100.0], 16.0, true)], 1.0)
                .is_none()
        );
        assert!(plan_widget_backdrop_crop(win, &[], 1.0).is_none());
        assert!(
            plan_widget_backdrop_crop(win, &[([2500.0, 10.0, 100.0, 100.0], 16.0, false)], 1.0)
                .is_none()
        );
    }
}

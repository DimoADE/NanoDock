//! Per-pixel layered input mask (`UpdateLayeredWindow` + `ULW_ALPHA`) for cross-process
//! click-through on DirectComposition (`WS_EX_NOREDIRECTIONBITMAP`) topmost overlay windows.
//!
//! On Windows, `WM_NCHITTEST -> HTTRANSPARENT` only continues hit-testing within the **same
//! thread**; clicks over transparent regions of a non-layered topmost overlay are swallowed instead
//! of passing through to underlying windows in other processes. Publishing a premultiplied 32-bit
//! BGRA mask with `0x0000_0000` (alpha `0`) outside interactive rectangles and `0x0100_0000`
//! (minimum non-zero alpha `1`) inside interactive rectangles lets User32 pass cross-process
//! clicks, hover, drags, and OLE drops through transparent margins without clipping DirectComposition
//! shadows or `HostBackdrop` visuals.

use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, ULW_ALPHA, UpdateLayeredWindow,
    WS_EX_LAYERED,
};
use windows_core::Owned;

use crate::hit_test::RectPx;
use crate::window_style::validate_hwnd;
use crate::{CompositorError, Result};

/// Enables `WS_EX_LAYERED` on `hwnd` **without** calling `SetLayeredWindowAttributes`, preparing
/// the window for per-pixel `UpdateLayeredWindow` hit-test masks.
///
/// Callers must ensure any prior uniform `SetLayeredWindowAttributes` state was cleared first
/// (e.g. via `apply_overlay_styles(..., layered = false, ...)`), because a previously applied
/// uniform alpha prevents subsequent `UpdateLayeredWindow` calls from succeeding.
pub(crate) fn enable_layered_input_mask(hwnd: isize, ctx: &'static str) -> Result<()> {
    let window = validate_hwnd(hwnd)?;
    // SAFETY: `window` passed `IsWindow`; toggling `WS_EX_LAYERED` on an owned hidden overlay
    // without calling `SetLayeredWindowAttributes` enables `UpdateLayeredWindow` per-pixel alpha.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
        if GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 == 0 {
            return Err(CompositorError::win32(ctx, "failed to enable layered input"));
        }
    }
    Ok(())
}

/// Paints premultiplied BGRA alpha `1` (`0x0100_0000`) inside every rectangle in `rects` while
/// leaving all remaining pixels at `0x0000_0000` (cross-process click-through).
pub(crate) fn paint_input_mask(pixels: &mut [u32], width: usize, rects: &[RectPx]) {
    let height = pixels.len() / width;
    for rect in rects {
        let left = rect.left.max(0) as usize;
        let right = (rect.right.max(0) as usize).min(width);
        if left >= right {
            continue;
        }
        let bottom = (rect.bottom.max(0) as usize).min(height);
        for y in rect.top.max(0) as usize..bottom {
            // Minimum nonzero premultiplied BGRA alpha: clickable without an opaque backing.
            let row = y * width;
            pixels[row + left..row + right].fill(0x0100_0000);
        }
    }
}

/// Minimum interval (ms) between `CreateDIBSection + UpdateLayeredWindow` mask uploads while
/// an overlay is actively animating and expanding outside its last published bounding box.
pub(crate) const ANIM_INPUT_MASK_THROTTLE_MS: u64 = 60;

/// Clips client-local hit rectangles strictly to `[0, width] x [0, height]` for `bounds`,
/// discarding empty or out-of-bounds rectangles so sub-pixel or outside-canvas jitter does not
/// cause redundant `UpdateLayeredWindow` submissions.
pub(crate) fn clip_rects_to_mask_bounds(bounds: RectPx, rects: &[RectPx]) -> Vec<RectPx> {
    let Some((width, height, _)) = mask_dimensions(bounds) else {
        return Vec::new();
    };
    rects
        .iter()
        .filter_map(|r| {
            let left = r.left.clamp(0, width);
            let top = r.top.clamp(0, height);
            let right = r.right.clamp(0, width);
            let bottom = r.bottom.clamp(0, height);
            (left < right && top < bottom).then_some(RectPx::new(left, top, right, bottom))
        })
        .collect()
}

/// Computes the union bounding box of all non-empty rectangles in `rects`, or `None` if empty.
pub(crate) fn rect_list_bbox(rects: &[RectPx]) -> Option<RectPx> {
    let mut iter = rects.iter().copied().filter(|r| !r.is_empty());
    let mut bbox = iter.next()?;
    for r in iter {
        bbox.left = bbox.left.min(r.left);
        bbox.top = bbox.top.min(r.top);
        bbox.right = bbox.right.max(r.right);
        bbox.bottom = bbox.bottom.max(r.bottom);
    }
    Some(bbox)
}

/// Returns `true` when `inner` lies completely inside `outer`.
#[inline]
pub(crate) const fn rect_contained_in(inner: RectPx, outer: RectPx) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
}

/// Decides whether an animated overlay may skip a synchronous `CreateDIBSection +
/// UpdateLayeredWindow` upload on the current frame and defer exact mask publishing until
/// animation settles (or the throttle interval elapses).
pub(crate) fn should_defer_anim_input_mask_publish(
    animating: bool,
    size_unchanged: bool,
    published_bbox: Option<RectPx>,
    next_rects: &[RectPx],
    elapsed_since_last_publish_ms: Option<u64>,
) -> bool {
    if !animating || !size_unchanged {
        return false;
    }
    let Some(pub_bbox) = published_bbox else {
        return false;
    };
    let Some(next_bbox) = rect_list_bbox(next_rects) else {
        // Switching to whole-window click-through (0 interactive rects) must apply immediately.
        return false;
    };
    let inside_published_bbox = rect_contained_in(next_bbox, pub_bbox);
    let within_throttle =
        elapsed_since_last_publish_ms.is_some_and(|ms| ms < ANIM_INPUT_MASK_THROTTLE_MS);
    inside_published_bbox || within_throttle
}

/// Validates physical pixel dimensions for a 32-bit DIB mask, rejecting empty or overflowing rects.
pub(crate) fn mask_dimensions(bounds: RectPx) -> Option<(i32, i32, usize)> {
    let width = bounds.right.checked_sub(bounds.left)?;
    let height = bounds.bottom.checked_sub(bounds.top)?;
    if width <= 0 || height <= 0 {
        return None;
    }
    let len = (width as usize).checked_mul(height as usize)?;
    // Both the Win32 bitmap byte count and the Rust slice size must fit.
    (len <= (u32::MAX as usize).min(isize::MAX as usize) / size_of::<u32>())
        .then_some((width, height, len))
}

/// Publishes a per-pixel `UpdateLayeredWindow(ULW_ALPHA)` input coverage mask for `hwnd` covering
/// `bounds.width() x bounds.height()` physical pixels, marking only `rects` as interactive.
pub(crate) fn publish_input_mask(
    hwnd: isize,
    bounds: RectPx,
    rects: &[RectPx],
    ctx: &'static str,
) -> Result<()> {
    let hwnd = validate_hwnd(hwnd)?;
    let (width, height, len) = mask_dimensions(bounds)
        .ok_or_else(|| CompositorError::win32(ctx, "invalid bitmap size"))?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let size = SIZE {
        cx: width,
        cy: height,
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: a new top-down 32-bit DIB has exactly `width * height` DWORDs. We write
    // before selecting it into the DC and deselect before the owned bitmap is dropped.
    unsafe {
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| CompositorError::win32(ctx, e.to_string()))?;
        let bitmap = Owned::new(bitmap);
        let bits = bits.cast::<u32>();
        bits.write_bytes(0, len);
        let pixels = std::slice::from_raw_parts_mut(bits, len);
        paint_input_mask(pixels, width as usize, rects);

        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(CompositorError::win32(ctx, "null DC"));
        }
        let old = SelectObject(dc, (*bitmap).into());
        if old.is_invalid() {
            let _ = DeleteDC(dc);
            return Err(CompositorError::win32(ctx, "bitmap rejected"));
        }
        let result = UpdateLayeredWindow(
            hwnd,
            None,
            None,
            Some(&size),
            Some(dc),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        result.map_err(|e| CompositorError::win32(ctx, e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_rects_to_mask_bounds_clamps_and_drops_empty() {
        let bounds = RectPx::new(100, 50, 300, 150); // 200 x 100
        let clipped = clip_rects_to_mask_bounds(
            bounds,
            &[
                RectPx::new(-10, -5, 40, 30),
                RectPx::new(250, 10, 290, 40), // completely outside width=200
                RectPx::new(50, 20, 220, 120),
                RectPx::new(10, 10, 10, 30), // empty
            ],
        );
        assert_eq!(
            clipped,
            vec![RectPx::new(0, 0, 40, 30), RectPx::new(50, 20, 200, 100)]
        );
    }

    #[test]
    fn rect_bbox_containment_and_anim_throttle_policy() {
        let pub_rects = [RectPx::new(20, 10, 180, 50), RectPx::new(200, 10, 260, 50)];
        let pub_bbox = rect_list_bbox(&pub_rects).expect("non-empty bbox");
        assert_eq!(pub_bbox, RectPx::new(20, 10, 260, 50));

        // Not animating -> never defer.
        let inner = [RectPx::new(40, 12, 160, 48)];
        assert!(!should_defer_anim_input_mask_publish(
            false,
            true,
            Some(pub_bbox),
            &inner,
            Some(5),
        ));

        // Window resized -> must publish new DIB dimensions immediately.
        assert!(!should_defer_anim_input_mask_publish(
            true,
            false,
            Some(pub_bbox),
            &inner,
            Some(5),
        ));

        // Animating + inside published bbox -> defer even past throttle interval.
        assert!(should_defer_anim_input_mask_publish(
            true,
            true,
            Some(pub_bbox),
            &inner,
            Some(500),
        ));

        // Animating + expanding outside published bbox -> defer within 60ms, publish at >= 60ms.
        let expanded = [RectPx::new(10, 10, 280, 50)];
        assert!(should_defer_anim_input_mask_publish(
            true,
            true,
            Some(pub_bbox),
            &expanded,
            Some(ANIM_INPUT_MASK_THROTTLE_MS - 1),
        ));
        assert!(!should_defer_anim_input_mask_publish(
            true,
            true,
            Some(pub_bbox),
            &expanded,
            Some(ANIM_INPUT_MASK_THROTTLE_MS),
        ));

        // Transitioning to empty (whole-window click-through) -> never defer.
        assert!(!should_defer_anim_input_mask_publish(
            true,
            true,
            Some(pub_bbox),
            &[],
            Some(1),
        ));

        // No published bbox yet -> publish immediately.
        assert!(!should_defer_anim_input_mask_publish(
            true,
            true,
            None,
            &inner,
            Some(1),
        ));
    }
}

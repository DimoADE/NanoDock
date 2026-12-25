//! BGRA visibility probing and tight GPU-to-CPU staging readback helpers.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows_core::Interface;

use super::d3d11::create_staging_texture;

const PROBE_TILE_SIZE: u32 = 16;
const PROBE_TILE_COUNT: u32 = 5;
const MAX_CACHED_PROBE_DIM: u32 = 128;

struct CachedProbeStaging {
    device: ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    texture: ID3D11Texture2D,
}

thread_local! {
    static PROBE_STAGING_CACHE: RefCell<Option<CachedProbeStaging>> = const { RefCell::new(None) };
}

fn acquire_cached_probe_staging(
    device: &ID3D11Device,
    min_w: u32,
    min_h: u32,
    format: DXGI_FORMAT,
) -> Option<ID3D11Texture2D> {
    if min_w == 0 || min_h == 0 {
        return None;
    }
    let dev_raw = device.as_raw();
    if min_w <= MAX_CACHED_PROBE_DIM && min_h <= MAX_CACHED_PROBE_DIM {
        if let Some(hit) = PROBE_STAGING_CACHE.with(|slot| {
            slot.borrow().as_ref().and_then(|c| {
                (c.device.as_raw() == dev_raw
                    && c.format == format
                    && c.width >= min_w
                    && c.height >= min_h)
                    .then(|| c.texture.clone())
            })
        }) {
            return Some(hit);
        }
        let alloc_w = min_w.clamp(PROBE_TILE_SIZE * PROBE_TILE_COUNT, MAX_CACHED_PROBE_DIM);
        let alloc_h = min_h.clamp(PROBE_TILE_SIZE, MAX_CACHED_PROBE_DIM);
        let texture = create_staging_texture(device, alloc_w, alloc_h, format)?;
        PROBE_STAGING_CACHE.with(|slot| {
            *slot.borrow_mut() = Some(CachedProbeStaging {
                device: device.clone(),
                width: alloc_w,
                height: alloc_h,
                format,
                texture: texture.clone(),
            });
        });
        return Some(texture);
    }
    create_staging_texture(device, min_w, min_h, format)
}

fn invalidate_cached_probe_staging() {
    PROBE_STAGING_CACHE.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// Pure helper inspecting a mapped BGRA8 buffer (respecting `row_pitch`) for non-transparent,
/// non-zero visible RGB content (`a > 0 && (b | g | r) > 0`).
pub(crate) fn bgra_buffer_has_visible_content(
    bgra: &[u8],
    width: u32,
    height: u32,
    row_pitch: u32,
) -> bool {
    let Some(row_bytes) = (width as usize).checked_mul(4) else {
        return false;
    };
    let pitch = row_pitch as usize;
    if width == 0 || height == 0 || pitch < row_bytes {
        return false;
    }
    let Some(min_len) = (height as usize)
        .checked_sub(1)
        .and_then(|r| r.checked_mul(pitch))
        .and_then(|off| off.checked_add(row_bytes))
    else {
        return false;
    };
    if bgra.len() < min_len {
        return false;
    }

    for y in 0..(height as usize) {
        let row = &bgra[y * pitch..y * pitch + row_bytes];
        for px in row.as_chunks::<4>().0 {
            if px[3] > 0 && (px[0] > 0 || px[1] > 0 || px[2] > 0) {
                return true;
            }
        }
    }
    false
}

/// Pure helper distinguishing genuinely painted window frames from both empty/transparent/black
/// frames AND uniform near-white unpainted restore flash frames (`WM_ERASEBKGND` `WHITE_BRUSH`
/// or Chromium/Electron swapchain recreation before WebView content composites).
pub(crate) fn bgra_buffer_has_painted_content(
    bgra: &[u8],
    width: u32,
    height: u32,
    row_pitch: u32,
) -> bool {
    const NEAR_WHITE_THRESHOLD: u8 = 246;
    const UNIFORM_LIGHT_MIN: u8 = 238;
    const UNIFORM_CHANNEL_SPREAD: u8 = 3;

    let Some(row_bytes) = (width as usize).checked_mul(4) else {
        return false;
    };
    let pitch = row_pitch as usize;
    if width == 0 || height == 0 || pitch < row_bytes {
        return false;
    }
    let Some(min_len) = (height as usize)
        .checked_sub(1)
        .and_then(|r| r.checked_mul(pitch))
        .and_then(|off| off.checked_add(row_bytes))
    else {
        return false;
    };
    if bgra.len() < min_len {
        return false;
    }

    let mut visible_count = 0usize;
    let mut non_near_white_count = 0usize;
    let mut min_b = u8::MAX;
    let mut max_b = 0u8;
    let mut min_g = u8::MAX;
    let mut max_g = 0u8;
    let mut min_r = u8::MAX;
    let mut max_r = 0u8;

    for y in 0..(height as usize) {
        let row = &bgra[y * pitch..y * pitch + row_bytes];
        for px in row.as_chunks::<4>().0 {
            let [b, g, r, a] = *px;
            if a == 0 || (b == 0 && g == 0 && r == 0) {
                continue;
            }
            visible_count += 1;
            if b < NEAR_WHITE_THRESHOLD || g < NEAR_WHITE_THRESHOLD || r < NEAR_WHITE_THRESHOLD {
                non_near_white_count += 1;
            }
            min_b = min_b.min(b);
            max_b = max_b.max(b);
            min_g = min_g.min(g);
            max_g = max_g.max(g);
            min_r = min_r.min(r);
            max_r = max_r.max(r);
        }
    }

    if visible_count == 0 {
        return false;
    }
    if non_near_white_count == 0 {
        return false;
    }
    let uniform_light_sheet = visible_count >= 64
        && min_b >= UNIFORM_LIGHT_MIN
        && min_g >= UNIFORM_LIGHT_MIN
        && min_r >= UNIFORM_LIGHT_MIN
        && max_b.saturating_sub(min_b) <= UNIFORM_CHANNEL_SPREAD
        && max_g.saturating_sub(min_g) <= UNIFORM_CHANNEL_SPREAD
        && max_r.saturating_sub(min_r) <= UNIFORM_CHANNEL_SPREAD;
    !uniform_light_sheet
}

/// Pure helper returning `true` if any pixel in a tight BGRA8 buffer has non-zero alpha (`a > 0`).
pub(super) fn bgra_buffer_has_any_alpha(bgra: &[u8]) -> bool {
    bgra.as_chunks::<4>().0.iter().any(|px| px[3] > 0)
}

/// Pure helper inspecting a mapped BGRA8 buffer (respecting `row_pitch`) for any pixel with
/// non-zero alpha (`a > 0`), distinguishing valid opaque dark windows from all-zero empty frames.
pub(super) fn bgra_buffer_region_has_any_alpha(
    bgra: &[u8],
    width: u32,
    height: u32,
    row_pitch: u32,
) -> bool {
    let Some(row_bytes) = (width as usize).checked_mul(4) else {
        return false;
    };
    let pitch = row_pitch as usize;
    if width == 0 || height == 0 || pitch < row_bytes {
        return false;
    }
    let Some(min_len) = (height as usize)
        .checked_sub(1)
        .and_then(|r| r.checked_mul(pitch))
        .and_then(|off| off.checked_add(row_bytes))
    else {
        return false;
    };
    if bgra.len() < min_len {
        return false;
    }
    for y in 0..(height as usize) {
        let row = &bgra[y * pitch..y * pitch + row_bytes];
        if bgra_buffer_has_any_alpha(row) {
            return true;
        }
    }
    false
}

/// Fast GPU-to-staging probe verifying whether `tex` contains visible non-transparent RGB pixels.
///
/// Reuses a thread-local small staging texture (at most `128x128`, typically `80x16` = 5 KB) to
/// avoid per-call `CreateTexture2D` driver allocations and pipeline stalls on integrated GPUs.
/// For windows larger than `128x128`, samples 5 interior `16x16` tiles into a single `80x16`
/// staging slice so Path B `HandoffHold` verifies a non-empty WGC frame in sub-millisecond time.
pub fn check_frame_has_visible_content(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> bool {
    probe_frame_interior_tiles(device, context, tex, width, height, bgra_buffer_has_visible_content)
}

/// Like [`check_frame_has_visible_content`], additionally rejecting uniform near-white restore
/// flash frames so Chromium/Electron/Win32 windows stay covered by the crisp cached snapshot
/// until actual UI content paints.
pub fn check_frame_has_painted_content(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> bool {
    probe_frame_interior_tiles(device, context, tex, width, height, bgra_buffer_has_painted_content)
}

fn probe_frame_interior_tiles(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    width: u32,
    height: u32,
    inspect: fn(&[u8], u32, u32, u32) -> bool,
) -> bool {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        tex.GetDesc(&mut desc);
    }
    let eff_w = width.min(desc.Width);
    let eff_h = height.min(desc.Height);
    if eff_w == 0 || eff_h == 0 {
        return false;
    }

    let format = if desc.Format.0 == 0 {
        DXGI_FORMAT_B8G8R8A8_UNORM
    } else {
        desc.Format
    };

    let (stage_w, stage_h, staging) = if eff_w <= MAX_CACHED_PROBE_DIM
        && eff_h <= MAX_CACHED_PROBE_DIM
    {
        let Some(st) = acquire_cached_probe_staging(device, eff_w, eff_h, format) else {
            return false;
        };
        let src_box = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: eff_w,
            bottom: eff_h,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(&st, 0, 0, 0, 0, tex, 0, Some(&src_box));
        }
        (eff_w, eff_h, st)
    } else {
        let tile = PROBE_TILE_SIZE.min(eff_w).min(eff_h);
        let sw = tile * PROBE_TILE_COUNT;
        let sh = tile;
        let Some(st) = acquire_cached_probe_staging(device, sw, sh, format) else {
            return false;
        };
        let max_x = eff_w - tile;
        let max_y = eff_h - tile;
        let origins = [
            // 1. Top-center titlebar / chrome strip (avoids 8px border)
            ((eff_w / 2).saturating_sub(tile / 2).min(max_x), (eff_h / 12).clamp(8, 24).min(max_y)),
            // 2. Center of window
            ((eff_w / 2).saturating_sub(tile / 2).min(max_x), (eff_h / 2).saturating_sub(tile / 2).min(max_y)),
            // 3. Upper-left quadrant
            ((eff_w / 4).min(max_x), (eff_h / 4).min(max_y)),
            // 4. Upper-right quadrant
            (((eff_w * 3) / 4).saturating_sub(tile).min(max_x), (eff_h / 4).min(max_y)),
            // 5. Lower-center quadrant
            ((eff_w / 2).saturating_sub(tile / 2).min(max_x), ((eff_h * 3) / 4).saturating_sub(tile).min(max_y)),
        ];
        for (idx, (ox, oy)) in origins.into_iter().enumerate() {
            let src_box = D3D11_BOX {
                left: ox,
                top: oy,
                front: 0,
                right: ox + tile,
                bottom: oy + tile,
                back: 1,
            };
            unsafe {
                context.CopySubresourceRegion(
                    &st,
                    0,
                    (idx as u32) * tile,
                    0,
                    0,
                    tex,
                    0,
                    Some(&src_box),
                );
            }
        }
        (sw, sh, st)
    };

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.is_err() {
        invalidate_cached_probe_staging();
        return false;
    }

    let visible = if mapped.pData.is_null() {
        false
    } else {
        let pitch = mapped.RowPitch as usize;
        let total = (stage_h as usize).checked_mul(pitch);
        match total {
            Some(byte_len) if byte_len > 0 => {
                let slice =
                    unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), byte_len) };
                inspect(slice, stage_w, stage_h, mapped.RowPitch)
            }
            _ => false,
        }
    };

    unsafe {
        context.Unmap(&staging, 0);
    }
    visible
}

/// Lightweight GPU-to-staging non-zero alpha probe over `region` (`[x, y, width, height]`)
/// reusing the thread-local small staging texture. Used by Dock WGC first-frame empty-frame
/// protection so all-zero frames never enter the glass texture cache while valid opaque dark
/// windows (`[0, 0, 0, 255]`) pass immediately.
pub(super) fn check_frame_region_has_alpha(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    region: [u32; 4],
) -> bool {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        tex.GetDesc(&mut desc);
    }
    if desc.Width == 0 || desc.Height == 0 {
        return false;
    }
    let rx = region[0].min(desc.Width);
    let ry = region[1].min(desc.Height);
    let rw = region[2].min(desc.Width.saturating_sub(rx));
    let rh = region[3].min(desc.Height.saturating_sub(ry));
    if rw == 0 || rh == 0 {
        return false;
    }
    let format = if desc.Format.0 == 0 {
        DXGI_FORMAT_B8G8R8A8_UNORM
    } else {
        desc.Format
    };

    let (stage_w, stage_h, staging) = if rw <= MAX_CACHED_PROBE_DIM && rh <= MAX_CACHED_PROBE_DIM {
        let Some(st) = acquire_cached_probe_staging(device, rw, rh, format) else {
            return false;
        };
        let src_box = D3D11_BOX {
            left: rx,
            top: ry,
            front: 0,
            right: rx + rw,
            bottom: ry + rh,
            back: 1,
        };
        unsafe {
            context.CopySubresourceRegion(&st, 0, 0, 0, 0, tex, 0, Some(&src_box));
        }
        (rw, rh, st)
    } else {
        let tile = PROBE_TILE_SIZE.min(rw).min(rh);
        let sw = tile * PROBE_TILE_COUNT;
        let sh = tile;
        let Some(st) = acquire_cached_probe_staging(device, sw, sh, format) else {
            return false;
        };
        let max_dx = rw - tile;
        let max_dy = rh - tile;
        let mid_dy = (rh / 2).saturating_sub(tile / 2).min(max_dy);
        let origins = [
            (rx, ry + mid_dy),
            (rx + (rw / 4).min(max_dx), ry + mid_dy),
            (rx + (rw / 2).saturating_sub(tile / 2).min(max_dx), ry + mid_dy),
            (rx + ((rw * 3) / 4).saturating_sub(tile).min(max_dx), ry + mid_dy),
            (rx + max_dx, ry + mid_dy),
        ];
        for (idx, (ox, oy)) in origins.into_iter().enumerate() {
            let src_box = D3D11_BOX {
                left: ox,
                top: oy,
                front: 0,
                right: ox + tile,
                bottom: oy + tile,
                back: 1,
            };
            unsafe {
                context.CopySubresourceRegion(
                    &st,
                    0,
                    (idx as u32) * tile,
                    0,
                    0,
                    tex,
                    0,
                    Some(&src_box),
                );
            }
        }
        (sw, sh, st)
    };

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.is_err() {
        invalidate_cached_probe_staging();
        return false;
    }
    let has_alpha = if mapped.pData.is_null() {
        false
    } else {
        let pitch = mapped.RowPitch as usize;
        match (stage_h as usize).checked_mul(pitch) {
            Some(byte_len) if byte_len > 0 => {
                let slice =
                    unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), byte_len) };
                bgra_buffer_region_has_any_alpha(slice, stage_w, stage_h, mapped.RowPitch)
            }
            _ => false,
        }
    };
    unsafe {
        context.Unmap(&staging, 0);
    }
    has_alpha
}

pub(super) fn readback_cropped_bgra(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    tex: &ID3D11Texture2D,
    crop_x: u32,
    crop_y: u32,
    crop_w: u32,
    crop_h: u32,
) -> Option<Vec<u8>> {
    if crop_w == 0 || crop_h == 0 {
        return None;
    }
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        tex.GetDesc(&mut desc);
    }
    if crop_x.checked_add(crop_w)? > desc.Width || crop_y.checked_add(crop_h)? > desc.Height {
        return None;
    }

    let format = if desc.Format.0 == 0 {
        DXGI_FORMAT_B8G8R8A8_UNORM
    } else {
        desc.Format
    };
    let staging = create_staging_texture(device, crop_w, crop_h, format)?;
    let src_box = D3D11_BOX {
        left: crop_x,
        top: crop_y,
        front: 0,
        right: crop_x + crop_w,
        bottom: crop_y + crop_h,
        back: 1,
    };
    unsafe {
        context.CopySubresourceRegion(&staging, 0, 0, 0, 0, tex, 0, Some(&src_box));
    }

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.ok()?;

    let row_bytes = (crop_w as usize).checked_mul(4);
    let out_len = row_bytes.and_then(|rb| rb.checked_mul(crop_h as usize));
    let pitch = mapped.RowPitch as usize;

    let result = match (row_bytes, out_len) {
        (Some(rb), Some(total)) if !mapped.pData.is_null() && pitch >= rb => {
            let mut out = vec![0u8; total];
            let src_base = mapped.pData.cast::<u8>();
            for y in 0..(crop_h as usize) {
                let src_row = unsafe { std::slice::from_raw_parts(src_base.add(y * pitch), rb) };
                out[y * rb..(y + 1) * rb].copy_from_slice(src_row);
            }
            Some(out)
        }
        _ => None,
    };

    unsafe {
        context.Unmap(&staging, 0);
    }
    result
}

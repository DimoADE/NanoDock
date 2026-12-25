use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

use super::super::d3d11::create_staging_texture;
use super::super::frame::{compute_visible_crop, query_window_raw_and_extended_rects};
use super::super::readback::{bgra_buffer_has_any_alpha, check_frame_region_has_alpha};
use super::Target;

/// Returns the active physical glass rectangle to cover, falling back to the full target window.
pub(super) fn effective_lens(target: Target) -> [i32; 4] {
    let [l, t, r, b] = target.lens;
    if r > l && b > t {
        [l, t, r, b]
    } else {
        [
            target.pos.0,
            target.pos.1,
            target.pos.0.saturating_add(target.size.0),
            target.pos.1.saturating_add(target.size.1),
        ]
    }
}

/// True when two targets share the same capture session geometry and mode (ignoring lens-only
/// updates such as Dock hover magnification shifts).
pub(super) fn same_capture_session(a: Target, b: Target) -> bool {
    a.hwnd == b.hwnd
        && a.pos == b.pos
        && a.size == b.size
        && a.allow_screenshots == b.allow_screenshots
        && a.wallpaper_only == b.wallpaper_only
        && a.active == b.active
}

pub(super) fn crop_rect(target: Target, origin: (i32, i32), size: (i32, i32)) -> Option<[u32; 4]> {
    let x = target.pos.0.checked_sub(origin.0)?;
    let y = target.pos.1.checked_sub(origin.1)?;
    let (w, h) = target.size;
    if x < 0
        || y < 0
        || w <= 0
        || h <= 0
        || x.checked_add(w)? > size.0
        || y.checked_add(h)? > size.1
    {
        return None;
    }
    Some([x as u32, y as u32, w as u32, h as u32])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyPlan {
    /// Window visible content covers the entire target texture; zero-extra-copy fast path.
    Direct { crop: [u32; 4] },
    /// Window visible content overlaps the target partially (e.g. covers the Dock glass pill
    /// while stopping short of transparent top headroom or bottom margin). Copies the overlap
    /// into a target-sized staging texture and edge-clamps the remaining margin strips.
    Padded {
        src: [u32; 4],
        dst: [u32; 2],
        dst_size: [u32; 2],
    },
}

impl CopyPlan {
    pub(super) fn source_rect(self) -> [u32; 4] {
        match self {
            Self::Direct { crop } => crop,
            Self::Padded { src, .. } => src,
        }
    }
}

pub(super) fn plan_window_copy(
    target: Target,
    visible: RECT,
    origin: (i32, i32),
    tex_size: (i32, i32),
) -> Option<CopyPlan> {
    let (dst_w, dst_h) = target.size;
    if dst_w <= 0 || dst_h <= 0 || tex_size.0 <= 0 || tex_size.1 <= 0 {
        return None;
    }
    let vis_sx0 = visible.left.saturating_sub(origin.0).clamp(0, tex_size.0);
    let vis_sy0 = visible.top.saturating_sub(origin.1).clamp(0, tex_size.1);
    let vis_sx1 = visible.right.saturating_sub(origin.0).clamp(0, tex_size.0);
    let vis_sy1 = visible.bottom.saturating_sub(origin.1).clamp(0, tex_size.1);
    if vis_sx1 <= vis_sx0 || vis_sy1 <= vis_sy0 {
        return None;
    }
    let scr_x0 = origin.0.saturating_add(vis_sx0);
    let scr_y0 = origin.1.saturating_add(vis_sy0);
    let scr_x1 = origin.0.saturating_add(vis_sx1);
    let scr_y1 = origin.1.saturating_add(vis_sy1);

    let tx0 = target.pos.0;
    let ty0 = target.pos.1;
    let tx1 = tx0.checked_add(dst_w)?;
    let ty1 = ty0.checked_add(dst_h)?;

    if tx0 >= scr_x0 && ty0 >= scr_y0 && tx1 <= scr_x1 && ty1 <= scr_y1 {
        let sx = (tx0 - origin.0) as u32;
        let sy = (ty0 - origin.1) as u32;
        return Some(CopyPlan::Direct {
            crop: [sx, sy, dst_w as u32, dst_h as u32],
        });
    }

    let ix0 = tx0.max(scr_x0);
    let iy0 = ty0.max(scr_y0);
    let ix1 = tx1.min(scr_x1);
    let iy1 = ty1.min(scr_y1);
    if ix1 <= ix0 || iy1 <= iy0 {
        return None;
    }

    Some(CopyPlan::Padded {
        src: [
            (ix0 - origin.0) as u32,
            (iy0 - origin.1) as u32,
            (ix1 - ix0) as u32,
            (iy1 - iy0) as u32,
        ],
        dst: [(ix0 - tx0) as u32, (iy0 - ty0) as u32],
        dst_size: [dst_w as u32, dst_h as u32],
    })
}

pub(super) fn query_window_copy_plan(
    hwnd: HWND,
    target: Target,
    tex_size: (i32, i32),
) -> Option<(RECT, CopyPlan)> {
    let (raw, visible) = query_window_raw_and_extended_rects(hwnd)?;
    let (vx, vy, _, _) = compute_visible_crop(
        raw,
        visible,
        u32::try_from(tex_size.0).ok()?,
        u32::try_from(tex_size.1).ok()?,
    )?;
    let origin = (visible.left - vx as i32, visible.top - vy as i32);
    let plan = plan_window_copy(target, visible, origin, tex_size)?;
    Some((visible, plan))
}

/// Blits a window layer's overlapping slice onto an already-initialized `target.size` staging texture.
pub(super) fn blit_window_layer(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    staging: &ID3D11Texture2D,
    plan: CopyPlan,
) {
    match plan {
        CopyPlan::Direct {
            crop: [sx, sy, cw, ch],
        } => {
            let src_box = copy_box(sx, sy, sx + cw, sy + ch);
            unsafe {
                context.CopySubresourceRegion(staging, 0, 0, 0, 0, source, 0, Some(&src_box));
            }
        }
        CopyPlan::Padded {
            src: [sx, sy, cw, ch],
            dst: [dx, dy],
            ..
        } => {
            let src_box = copy_box(sx, sy, sx + cw, sy + ch);
            unsafe {
                context.CopySubresourceRegion(staging, 0, dx, dy, 0, source, 0, Some(&src_box));
            }
        }
    }
}

/// Remote WGC can return transparent pixels on the first copy of an opaque app window.
/// Validate the copy itself: the source may already look different when read again.
#[derive(Default)]
struct RemoteFrameGuard {
    candidate: Option<(ID3D11Texture2D, [u32; 2])>,
    row: Option<(ID3D11Texture2D, u32)>,
}

impl RemoteFrameGuard {
    fn has_alpha(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        [x, y, width, height]: [u32; 4],
    ) -> Result<bool, String> {
        let (tex, [w, h]) = self.candidate.as_ref().expect("candidate just copied");
        if width == 0 || height == 0 || width > w.saturating_sub(x) || height > h.saturating_sub(y) {
            return Err("WGC alpha probe outside captured frame".to_string());
        }
        // Size to the window, not the moving lens, so dragging does not reallocate.
        if self.row.as_ref().is_none_or(|(_, capacity)| capacity != w) {
            let row = create_staging_texture(device, *w, 1, DXGI_FORMAT_B8G8R8A8_UNORM)
                .ok_or_else(|| "create WGC alpha probe texture".to_string())?;
            self.row = Some((row, *w));
        }
        let staging = &self.row.as_ref().expect("row just initialized").0;
        let mid = y + height / 2;
        let region = copy_box(x, mid, x + width, mid + 1);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            context.CopySubresourceRegion(staging, 0, 0, 0, 0, tex, 0, Some(&region));
            context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|e| format!("map WGC alpha probe: {e}"))?;

        // Only the copied BGRA pixels in the first row are initialized; exclude row padding.
        let bytes = width as usize * 4;
        let result = if mapped.pData.is_null() || (mapped.RowPitch as usize) < bytes {
            Err("invalid mapped WGC alpha row".to_string())
        } else {
            let row = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), bytes) };
            Ok(bgra_buffer_has_any_alpha(row))
        };
        unsafe { context.Unmap(staging, 0) };
        result
    }
}

/// Empty-frame validation policy for [`WindowComposer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameGuardMode {
    /// No readback guard (used only in tests contrasting raw unguarded copies).
    #[cfg(test)]
    Disabled,
    /// Local GPU / iGPU first-frame guard: rejects all-zero initial frames until the WGC session
    /// produces at least one non-zero alpha frame (`confirmed_visible = true`), then switches to
    /// the zero-readback fast path for all subsequent frames.
    FirstFrameUntilVisible,
    /// RDP / remote session guard: validates every frame's glass-overlap row so transient empty
    /// WGC copies never overwrite a valid cached texture.
    EveryFrame,
}

/// Retains the latest WGC window frame so window drags can re-crop on the GPU immediately
/// without tearing down or waiting for a new WGC frame.
pub(super) struct WindowComposer {
    cached: Option<(ID3D11Texture2D, [u32; 2])>,
    mode: FrameGuardMode,
    confirmed_visible: bool,
    guard: Option<RemoteFrameGuard>,
}

impl WindowComposer {
    pub(super) fn new(guard_every_frame: bool) -> Self {
        Self::with_mode(if guard_every_frame {
            FrameGuardMode::EveryFrame
        } else {
            FrameGuardMode::FirstFrameUntilVisible
        })
    }

    pub(super) fn with_mode(mode: FrameGuardMode) -> Self {
        let needs_guard = matches!(
            mode,
            FrameGuardMode::FirstFrameUntilVisible | FrameGuardMode::EveryFrame
        );
        Self {
            cached: None,
            mode,
            confirmed_visible: false,
            guard: needs_guard.then(RemoteFrameGuard::default),
        }
    }

    #[inline]
    pub(super) fn confirmed_visible(&self) -> bool {
        self.confirmed_visible
    }

    pub(super) fn cache_frame(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
        size: [u32; 2],
        overlap: impl FnOnce([u32; 2]) -> Option<[u32; 4]>,
    ) -> Result<Option<[u32; 2]>, String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { source.GetDesc(&mut desc) };
        let copy_w = size[0].min(desc.Width);
        let copy_h = size[1].min(desc.Height);
        if copy_w == 0 || copy_h == 0 {
            return Ok(None);
        }
        let clamped = [copy_w, copy_h];
        let box_full = copy_box(0, 0, copy_w, copy_h);
        let copy = |slot: &mut _| -> Result<(), String> {
            let tex = ensure_bgra_texture(device, slot, clamped)?;
            unsafe {
                context.CopySubresourceRegion(tex, 0, 0, 0, 0, source, 0, Some(&box_full));
            }
            Ok(())
        };

        match self.mode {
            #[cfg(test)]
            FrameGuardMode::Disabled => {
                copy(&mut self.cached)?;
                self.confirmed_visible = true;
                return Ok(Some(clamped));
            }
            FrameGuardMode::FirstFrameUntilVisible if self.confirmed_visible => {
                // Once the session has produced a confirmed non-empty frame, subsequent copies
                // run with zero CPU readback overhead.
                copy(&mut self.cached)?;
                return Ok(Some(clamped));
            }
            FrameGuardMode::FirstFrameUntilVisible => {
                let probe_region = overlap(clamped).unwrap_or([0, 0, copy_w, copy_h]);
                let guard = self.guard.get_or_insert_with(RemoteFrameGuard::default);
                for _ in 0..2 {
                    copy(&mut guard.candidate)?;
                    if let Some((cand_tex, _)) = guard.candidate.as_ref()
                        && check_frame_region_has_alpha(device, context, cand_tex, probe_region)
                    {
                        std::mem::swap(&mut self.cached, &mut guard.candidate);
                        self.confirmed_visible = true;
                        // Release the candidate staging texture once confirmed to save VRAM.
                        self.guard = None;
                        return Ok(Some(clamped));
                    }
                }
                return Ok(None);
            }
            FrameGuardMode::EveryFrame => {}
        }

        let Some(guard) = &mut self.guard else {
            copy(&mut self.cached)?;
            return Ok(Some(clamped));
        };
        // Pixels elsewhere can already be visible while the part behind the glass is empty.
        let Some(region) = overlap(clamped) else {
            return Ok(None);
        };
        // Retry once while the WGC frame is held. Never replace a valid cache with an empty copy.
        for _ in 0..2 {
            copy(&mut guard.candidate)?;
            if guard.has_alpha(device, context, region)? {
                std::mem::swap(&mut self.cached, &mut guard.candidate);
                self.confirmed_visible = true;
                return Ok(Some(clamped));
            }
        }
        Ok(None)
    }

    pub(super) fn cached_texture(&self) -> Option<&ID3D11Texture2D> {
        self.cached.as_ref().map(|(tex, _)| tex)
    }

    pub(super) fn cached_size(&self) -> Option<[u32; 2]> {
        self.cached.as_ref().map(|(_, s)| *s)
    }
}

pub(super) fn ensure_bgra_texture<'a>(
    device: &ID3D11Device,
    slot: &'a mut Option<(ID3D11Texture2D, [u32; 2])>,
    size: [u32; 2],
) -> Result<&'a ID3D11Texture2D, String> {
    if slot.as_ref().is_none_or(|(_, s)| *s != size) {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex)) }
            .map_err(|e| format!("create D3D11 glass staging texture: {e}"))?;
        let tex = tex.ok_or_else(|| "create D3D11 glass staging texture: null".to_string())?;
        *slot = Some((tex, size));
    }
    Ok(&slot.as_ref().expect("just initialized").0)
}

fn copy_box(left: u32, top: u32, right: u32, bottom: u32) -> D3D11_BOX {
    D3D11_BOX {
        left,
        top,
        front: 0,
        right,
        bottom,
        back: 1,
    }
}

pub(super) fn copy_and_clamp_edges(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    staging: &ID3D11Texture2D,
    [sx, sy, cw, ch]: [u32; 4],
    [dx, dy]: [u32; 2],
    [dst_w, dst_h]: [u32; 2],
) {
    let main_src = copy_box(sx, sy, sx + cw, sy + ch);
    unsafe {
        context.CopySubresourceRegion(staging, 0, dx, dy, 0, source, 0, Some(&main_src));
    }
    let band_bottom = dy + ch;
    // Clamp left gap [0..dx] using non-overlapping doubling blits.
    if dx > 0 {
        let seed = copy_box(dx, dy, dx + 1, band_bottom);
        unsafe {
            context.CopySubresourceRegion(staging, 0, dx - 1, dy, 0, staging, 0, Some(&seed));
        }
        let mut filled = 1u32;
        while filled < dx {
            let step = filled.min(dx - filled);
            let src_x = dx - filled;
            let dst_x = src_x - step;
            let b = copy_box(src_x, dy, src_x + step, band_bottom);
            unsafe {
                context.CopySubresourceRegion(staging, 0, dst_x, dy, 0, staging, 0, Some(&b));
            }
            filled += step;
        }
    }
    // Clamp right gap [dx+cw..dst_w] using non-overlapping doubling blits.
    let right = dx + cw;
    if right < dst_w {
        let gap = dst_w - right;
        let seed = copy_box(right - 1, dy, right, band_bottom);
        unsafe {
            context.CopySubresourceRegion(staging, 0, right, dy, 0, staging, 0, Some(&seed));
        }
        let mut filled = 1u32;
        while filled < gap {
            let step = filled.min(gap - filled);
            let b = copy_box(right, dy, right + step, band_bottom);
            unsafe {
                context.CopySubresourceRegion(
                    staging,
                    0,
                    right + filled,
                    dy,
                    0,
                    staging,
                    0,
                    Some(&b),
                );
            }
            filled += step;
        }
    }
    // Now [0..dst_w, dy..band_bottom] is fully populated; clamp top and bottom across full width.
    if dy > 0 {
        let seed = copy_box(0, dy, dst_w, dy + 1);
        unsafe {
            context.CopySubresourceRegion(staging, 0, 0, dy - 1, 0, staging, 0, Some(&seed));
        }
        let mut filled = 1u32;
        while filled < dy {
            let step = filled.min(dy - filled);
            let src_y = dy - filled;
            let dst_y = src_y - step;
            let b = copy_box(0, src_y, dst_w, src_y + step);
            unsafe {
                context.CopySubresourceRegion(staging, 0, 0, dst_y, 0, staging, 0, Some(&b));
            }
            filled += step;
        }
    }
    if band_bottom < dst_h {
        let gap = dst_h - band_bottom;
        let seed = copy_box(0, band_bottom - 1, dst_w, band_bottom);
        unsafe {
            context.CopySubresourceRegion(staging, 0, 0, band_bottom, 0, staging, 0, Some(&seed));
        }
        let mut filled = 1u32;
        while filled < gap {
            let step = filled.min(gap - filled);
            let b = copy_box(0, band_bottom, dst_w, band_bottom + step);
            unsafe {
                context.CopySubresourceRegion(
                    staging,
                    0,
                    0,
                    band_bottom + filled,
                    0,
                    staging,
                    0,
                    Some(&b),
                );
            }
            filled += step;
        }
    }
}

#[cfg(test)]
mod tests;

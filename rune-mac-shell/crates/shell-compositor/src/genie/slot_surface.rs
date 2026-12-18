//! Lightweight per-window GPU overlay surface sharing a parent [`GenieGpuPipeline`].

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11RenderTargetView, ID3D11ShaderResourceView,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GW_HWNDPREV, GetWindow, GetWindowThreadProcessId, HMENU,
    HWND_TOPMOST, IsWindowVisible, LWA_ALPHA, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow, WS_POPUP,
};
use windows_core::w;

use crate::{CompositorError, Result};

use super::d3d11_pipeline::{
    GenieGpuPipeline, GenieTexture, SWAPCHAIN_FORMAT, resolve_texture_crop,
};
use super::geometry::{GENIE_AA_MARGIN_PX, GENIE_MESH_ROWS, GenieLook};
use super::window::{genie_overlay_ex_style, resolve_overlay_z_after};

fn is_overlay_above_external_windows(hwnd: HWND) -> bool {
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut cur = hwnd;
    for _ in 0..8 {
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
            break;
        };
        if prev.0.is_null() || prev == cur || prev == hwnd {
            break;
        }
        cur = prev;
        if unsafe { !IsWindowVisible(prev).as_bool() } {
            continue;
        }
        let mut pid = 0u32;
        unsafe {
            let _ = GetWindowThreadProcessId(prev, Some(&mut pid));
        }
        if pid != 0 && pid == self_pid {
            continue;
        }
        return false;
    }
    true
}

fn is_overlay_in_expected_z_order(overlay_hwnd: HWND, z_after: HWND) -> bool {
    if z_after == HWND_TOPMOST {
        return is_overlay_above_external_windows(overlay_hwnd);
    }
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut cur = overlay_hwnd;
    for _ in 0..8 {
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
            return false;
        };
        if prev == z_after {
            return true;
        }
        if prev.0.is_null() || prev == cur || prev == overlay_hwnd {
            return false;
        }
        cur = prev;
        if unsafe { !IsWindowVisible(prev).as_bool() } {
            continue;
        }
        let mut pid = 0u32;
        unsafe {
            let _ = GetWindowThreadProcessId(prev, Some(&mut pid));
        }
        if pid != 0 && pid == self_pid {
            continue;
        }
        return false;
    }
    false
}

/// Lightweight per-window GPU overlay surface sharing a parent [`GenieGpuPipeline`].
///
/// Owns an independent click-through/no-activate `HWND`, `IDXGISwapChain1`,
/// `IDCompositionTarget`, `IDCompositionVisual`, cached swapchain backbuffer RTV (using analytic
/// `fwidth` antialiasing with symmetric `>= 2px` AA skirts instead of 4x MSAA), active sheet
/// texture, and optional opaque Path B underlay texture so opening/resizing/closing window B never
/// disturbs window A.
pub(super) struct GenieSlotSurface {
    pub(super) hwnd: HWND,
    pub(super) swap: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    pub(super) size: (u32, u32),
    pub(super) origin: (i32, i32),
    pub(super) backbuffer_rtv: Option<ID3D11RenderTargetView>,
    pub(super) active_texture: Option<GenieTexture>,
    pub(super) underlay_texture: Option<GenieTexture>,
    pub(super) live_underlay_enabled: bool,
}

impl GenieSlotSurface {
    pub(super) fn new(pipeline: &GenieGpuPipeline) -> Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                genie_overlay_ex_style(),
                w!("RuneMacShellGenieGpu"),
                w!("Rune Genie Overlay"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(HWND::default()),
                Some(HMENU::default()),
                Some(pipeline.hinst),
                None,
            )
        }
        .map_err(|e| CompositorError::win32("CreateWindowExW(GenieSlot)", e.to_string()))?;

        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }

        match Self::build_for_hwnd(pipeline, hwnd) {
            Ok(surface) => Ok(surface),
            Err(err) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                Err(err)
            }
        }
    }

    fn build_for_hwnd(pipeline: &GenieGpuPipeline, hwnd: HWND) -> Result<Self> {
        let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: 8,
            Height: 8,
            Format: SWAPCHAIN_FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let swap = unsafe {
            pipeline
                .factory
                .CreateSwapChainForComposition(&pipeline.dev, &sc_desc, None)
        }
        .map_err(|e| CompositorError::win32("CreateSwapChainForComposition", e.to_string()))?;

        let target = unsafe { pipeline.dcomp.CreateTargetForHwnd(hwnd, true) }
            .map_err(|e| CompositorError::win32("CreateTargetForHwnd(Genie)", e.to_string()))?;
        let visual = unsafe { pipeline.dcomp.CreateVisual() }
            .map_err(|e| CompositorError::win32("CreateVisual(Genie)", e.to_string()))?;
        unsafe { visual.SetContent(&swap) }
            .and_then(|_| unsafe { target.SetRoot(&visual) })
            .and_then(|_| unsafe { pipeline.dcomp.Commit() })
            .map_err(|e| CompositorError::win32("DCompCommit(Genie)", e.to_string()))?;

        Ok(Self {
            hwnd,
            swap,
            _target: target,
            _visual: visual,
            size: (8, 8),
            origin: (0, 0),
            backbuffer_rtv: None,
            active_texture: None,
            underlay_texture: None,
            live_underlay_enabled: false,
        })
    }

    pub(super) fn ensure_z_order(&self, insert_after_hwnd: isize) {
        let z_after = resolve_overlay_z_after(insert_after_hwnd);
        if is_overlay_in_expected_z_order(self.hwnd, z_after) {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(z_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub(super) fn set_area(
        &mut self,
        pipeline: &GenieGpuPipeline,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        insert_after_hwnd: isize,
    ) -> Result<()> {
        let width = w.max(8);
        let height = h.max(8);
        unsafe {
            let z_after = resolve_overlay_z_after(insert_after_hwnd);
            SetWindowPos(
                self.hwnd,
                Some(z_after),
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOACTIVATE,
            )
            .map_err(|e| CompositorError::win32("SetWindowPos(Genie)", e.to_string()))?;
            self.origin = (x, y);

            if self.size != (width, height) || self.backbuffer_rtv.is_none() {
                pipeline.ctx.OMSetRenderTargets(None, None);
                self.backbuffer_rtv = None;
                self.swap
                    .ResizeBuffers(
                        0,
                        width,
                        height,
                        DXGI_FORMAT_UNKNOWN,
                        DXGI_SWAP_CHAIN_FLAG(0),
                    )
                    .map_err(|e| CompositorError::win32("ResizeBuffers(Genie)", e.to_string()))?;

                let back: ID3D11Texture2D = self
                    .swap
                    .GetBuffer(0)
                    .map_err(|e| CompositorError::win32("SwapChain::GetBuffer", e.to_string()))?;
                let mut rtv_opt = None;
                pipeline
                    .dev
                    .CreateRenderTargetView(&back, None, Some(&mut rtv_opt))
                    .map_err(|e| {
                        CompositorError::win32("CreateRenderTargetView(Backbuffer)", e.to_string())
                    })?;
                let rtv = rtv_opt
                    .ok_or_else(|| CompositorError::win32("CreateRenderTargetView", "null"))?;
                self.backbuffer_rtv = Some(rtv);
                self.size = (width, height);
                pipeline.commit();
            }
        }
        pipeline.pump_hwnd_messages(self.hwnd);
        Ok(())
    }

    pub(super) fn reveal_frame0(&self, pipeline: &GenieGpuPipeline, insert_after_hwnd: isize) {
        let z_after = resolve_overlay_z_after(insert_after_hwnd);
        unsafe {
            pipeline.ctx.Flush();
            let _ = pipeline.dcomp.Commit();
            let _ = SetWindowPos(
                self.hwnd,
                Some(z_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        pipeline.pump_hwnd_messages(self.hwnd);
    }

    fn ensure_active_texture(
        &mut self,
        pipeline: &GenieGpuPipeline,
        w: u32,
        h: u32,
    ) -> Result<()> {
        if w == 0 || h == 0 {
            return Err(CompositorError::win32(
                "GenieTexture",
                "texture width and height must be non-zero",
            ));
        }
        if let Some(existing) = self.active_texture.as_ref()
            && existing.width == w
            && existing.height == h
        {
            return Ok(());
        }

        let mut tex_opt = None;
        unsafe {
            pipeline.dev.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 0,
                    ArraySize: 1,
                    Format: SWAPCHAIN_FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                    MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut tex_opt),
            )
        }
        .map_err(|e| CompositorError::win32("CreateTexture2D(GenieActive)", e.to_string()))?;
        let tex = tex_opt
            .ok_or_else(|| CompositorError::win32("CreateTexture2D(GenieActive)", "null"))?;

        let mut srv_opt = None;
        unsafe {
            pipeline
                .dev
                .CreateShaderResourceView(&tex, None, Some(&mut srv_opt))
        }
        .map_err(|e| CompositorError::win32("CreateShaderResourceView", e.to_string()))?;
        let srv =
            srv_opt.ok_or_else(|| CompositorError::win32("CreateShaderResourceView", "null"))?;

        self.active_texture = Some(GenieTexture {
            tex,
            srv,
            width: w,
            height: h,
            mips_dirty: Cell::new(true),
        });
        Ok(())
    }

    pub(super) fn update_texture_from_d3d11(
        &mut self,
        pipeline: &GenieGpuPipeline,
        src: &ID3D11Texture2D,
        crop: Option<(u32, u32, u32, u32)>,
    ) -> Result<()> {
        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            src.GetDesc(&mut src_desc);
        }
        if src_desc.SampleDesc.Count > 1 {
            return Err(CompositorError::win32(
                "update_texture_from_d3d11",
                "multisampled source texture is not supported",
            ));
        }
        let Some((cx, cy, cw, ch)) = resolve_texture_crop(src_desc.Width, src_desc.Height, crop)
        else {
            return Err(CompositorError::win32(
                "update_texture_from_d3d11",
                "crop rect is empty or outside source texture bounds",
            ));
        };

        self.ensure_active_texture(pipeline, cw, ch)?;
        let active = self
            .active_texture
            .as_ref()
            .ok_or_else(|| CompositorError::win32("GenieTexture", "missing active texture"))?;
        let src_box = D3D11_BOX {
            left: cx,
            top: cy,
            front: 0,
            right: cx + cw,
            bottom: cy + ch,
            back: 1,
        };
        unsafe {
            pipeline.ctx.PSSetShaderResources(0, Some(&[None]));
            pipeline
                .ctx
                .CopySubresourceRegion(&active.tex, 0, 0, 0, 0, src, 0, Some(&src_box));
        }
        // Defer `GenerateMips` until a minified/warped frame actually samples lower mip levels;
        // 1:1 `HandoffHold` and `Reduce Motion` frames skip mip generation completely.
        active.mips_dirty.set(true);
        Ok(())
    }

    pub(super) fn update_texture_bgra(
        &mut self,
        pipeline: &GenieGpuPipeline,
        bgra: &[u8],
        w: u32,
        h: u32,
    ) -> Result<()> {
        let required = (w as usize)
            .checked_mul(h as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| CompositorError::win32("GenieTextureSize", "dimension overflow"))?;
        if w == 0 || h == 0 || bgra.len() < required {
            return Err(CompositorError::win32(
                "GenieTextureUpload",
                "invalid BGRA snapshot buffer",
            ));
        }

        self.ensure_active_texture(pipeline, w, h)?;
        let active = self
            .active_texture
            .as_ref()
            .ok_or_else(|| CompositorError::win32("GenieTexture", "missing active texture"))?;
        unsafe {
            pipeline.ctx.PSSetShaderResources(0, Some(&[None]));
            pipeline
                .ctx
                .UpdateSubresource(&active.tex, 0, None, bgra.as_ptr().cast(), w * 4, 0);
        }
        active.mips_dirty.set(true);
        Ok(())
    }

    pub(super) fn begin_live_underlay(&mut self) -> bool {
        if self.underlay_texture.is_none()
            && let Some(snapshot) = self.active_texture.take()
        {
            self.underlay_texture = Some(snapshot);
        }
        self.live_underlay_enabled = self.underlay_texture.is_some();
        self.live_underlay_enabled
    }

    pub(super) fn end_live_underlay(&mut self) {
        self.live_underlay_enabled = false;
        // If hold was interrupted (mid-flight reversal) before any live WGC frame replaced the
        // vacated active slot, promote the underlay snapshot back so the next morph frame never
        // fails with a missing active texture.
        if self.active_texture.is_none()
            && let Some(snapshot) = self.underlay_texture.take()
        {
            self.active_texture = Some(snapshot);
        }
    }

    #[inline]
    pub(super) fn live_underlay_active(&self) -> bool {
        self.live_underlay_enabled && self.underlay_texture.is_some()
    }

    #[inline]
    pub(super) fn has_live_texture(&self) -> bool {
        self.active_texture.is_some()
    }

    #[inline]
    pub(super) fn active_texture_size(&self) -> Option<(u32, u32)> {
        self.active_texture
            .as_ref()
            .map(|tex| (tex.width, tex.height))
    }

    pub(super) fn draw_active_frame(
        &self,
        pipeline: &GenieGpuPipeline,
        rows: &[(f64, f64, f64)],
        look: GenieLook,
        origin: (f64, f64),
        alpha: f32,
    ) -> Result<()> {
        let active = self.active_texture.as_ref().ok_or_else(|| {
            CompositorError::win32("GenieDraw", "no active Genie texture uploaded")
        })?;
        let underlay = self
            .live_underlay_enabled
            .then_some(self.underlay_texture.as_ref())
            .flatten();
        let mix = if underlay.is_some() { 1.0 } else { 0.0 };
        self.draw_frame(pipeline, active, underlay, mix, rows, look, origin, alpha, None)
    }

    #[cfg(test)]
    pub(super) fn draw_active_frame_and_copy(
        &self,
        pipeline: &GenieGpuPipeline,
        rows: &[(f64, f64, f64)],
        look: GenieLook,
        origin: (f64, f64),
        alpha: f32,
        readback_dst: &ID3D11Texture2D,
    ) -> Result<()> {
        let active = self.active_texture.as_ref().ok_or_else(|| {
            CompositorError::win32("GenieDraw", "no active Genie texture uploaded")
        })?;
        let underlay = self
            .live_underlay_enabled
            .then_some(self.underlay_texture.as_ref())
            .flatten();
        let mix = if underlay.is_some() { 1.0 } else { 0.0 };
        self.draw_frame(
            pipeline,
            active,
            underlay,
            mix,
            rows,
            look,
            origin,
            alpha,
            Some(readback_dst),
        )
    }

    pub(super) fn draw_hold_frame(
        &self,
        pipeline: &GenieGpuPipeline,
        rows: &[(f64, f64, f64)],
        look: GenieLook,
        origin: (f64, f64),
        alpha: f32,
    ) -> Result<()> {
        if self.active_texture.is_some() {
            return self.draw_active_frame(pipeline, rows, look, origin, alpha);
        }
        if let Some(underlay) = self.underlay_texture.as_ref() {
            return self.draw_frame(pipeline, underlay, None, 0.0, rows, look, origin, alpha, None);
        }
        Err(CompositorError::win32(
            "GenieDraw",
            "no active Genie texture uploaded",
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_frame(
        &self,
        pipeline: &GenieGpuPipeline,
        active_tex: &GenieTexture,
        underlay_tex: Option<&GenieTexture>,
        underlay_mix: f32,
        rows: &[(f64, f64, f64)],
        look: GenieLook,
        origin: (f64, f64),
        alpha: f32,
        readback_dst: Option<&ID3D11Texture2D>,
    ) -> Result<()> {
        let Some(rtv) = self.backbuffer_rtv.as_ref() else {
            return Ok(());
        };
        let row_count = rows.len().min(GENIE_MESH_ROWS + 1);
        if row_count < 2 {
            return Ok(());
        }
        let rows = &rows[..row_count];
        let segs = (row_count - 1) as f64;

        // Detect whether this frame minifies the texture (warped funnel / scaled sheet). Only
        // minified frames sample mip levels > 0; 1:1 `HandoffHold` and Frame 0 skip `GenerateMips`.
        let top_w = (rows[0].1 - rows[0].0).abs();
        let bot_w = (rows[row_count - 1].1 - rows[row_count - 1].0).abs();
        let cur_h = (rows[row_count - 1].2 - rows[0].2).abs();
        let is_minified = top_w < f64::from(look.w) - 0.5
            || bot_w < f64::from(look.w) - 0.5
            || cur_h < f64::from(look.h) - 0.5;
        if is_minified {
            if active_tex.mips_dirty.replace(false) {
                unsafe {
                    pipeline.ctx.PSSetShaderResources(0, Some(&[None]));
                    pipeline.ctx.GenerateMips(&active_tex.srv);
                }
            }
            if let Some(u_tex) = underlay_tex
                && u_tex.mips_dirty.replace(false)
            {
                unsafe {
                    pipeline.ctx.PSSetShaderResources(1, Some(&[None]));
                    pipeline.ctx.GenerateMips(&u_tex.srv);
                }
            }
        }

        // Expand every edge symmetrically by at least `GENIE_AA_MARGIN_PX` (2.0px) in screen space
        // with matching extrapolated UV coordinates so analytic `fwidth(d)` antialiasing covers all
        // curved funnel rails and straight edges smoothly without 4x MSAA.
        let aa_pad = f64::from(look.margin.max(GENIE_AA_MARGIN_PX));

        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            pipeline.ctx.ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 0.0]);
            pipeline
                .ctx
                .OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            if std::cell::Cell::get(&pipeline.last_viewport) != self.size {
                pipeline.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    Width: self.size.0 as f32,
                    Height: self.size.1 as f32,
                    MaxDepth: 1.0,
                    ..Default::default()
                }]));
                pipeline.last_viewport.set(self.size);
            }

            pipeline
                .ctx
                .Map(
                    &pipeline.cbuf,
                    0,
                    D3D11_MAP_WRITE_DISCARD,
                    0,
                    Some(&mut mapped),
                )
                .map_err(|e| CompositorError::win32("Map(cbuf)", e.to_string()))?;
            *(mapped.pData as *mut [f32; 12]) = [
                self.size.0 as f32,
                self.size.1 as f32,
                alpha.clamp(0.0, 1.0),
                look.radius,
                look.w,
                look.h,
                look.sigma.max(0.01),
                look.shadow,
                look.drop_y,
                0.0,
                0.0,
                underlay_mix.clamp(0.0, 1.0),
            ];
            pipeline.ctx.Unmap(&pipeline.cbuf, 0);

            let total_rows = row_count + 2;
            pipeline
                .ctx
                .Map(
                    &pipeline.vbuf,
                    0,
                    D3D11_MAP_WRITE_DISCARD,
                    0,
                    Some(&mut mapped),
                )
                .map_err(|e| CompositorError::win32("Map(vbuf)", e.to_string()))?;
            let verts =
                std::slice::from_raw_parts_mut(mapped.pData as *mut [f32; 4], total_rows * 2);

            let write_row = |dst: &mut [[f32; 4]], left: f64, right: f64, y: f64, tv: f32| {
                let row_w = (right - left).max(1e-3);
                let du = (aa_pad / row_w) as f32;
                let yy = (y - origin.1) as f32;
                dst[0] = [(left - aa_pad - origin.0) as f32, yy, -du, tv];
                dst[1] = [(right + aa_pad - origin.0) as f32, yy, 1.0 + du, tv];
            };

            // Top AA skirt row (`y = rows[0].2 - aa_pad`, continuing first-segment `dv/dy`).
            let top_seg_h = (rows[1].2 - rows[0].2).abs().max(1e-3);
            let tv_top = -(aa_pad / (top_seg_h * segs)) as f32;
            write_row(&mut verts[0..2], rows[0].0, rows[0].1, rows[0].2 - aa_pad, tv_top);

            // Interior strip rows (`uv.y ∈ [0.0, 1.0]` exact).
            for (i, &(left, right, y)) in rows.iter().enumerate() {
                let tv = (i as f64 / segs) as f32;
                let base = (i + 1) * 2;
                write_row(&mut verts[base..base + 2], left, right, y, tv);
            }

            // Bottom AA skirt row (`y = rows[last].2 + aa_pad`, continuing last-segment `dv/dy`).
            let last = row_count - 1;
            let bot_seg_h = (rows[last].2 - rows[last - 1].2).abs().max(1e-3);
            let tv_bot = 1.0 + (aa_pad / (bot_seg_h * segs)) as f32;
            let bot_base = (row_count + 1) * 2;
            write_row(
                &mut verts[bot_base..bot_base + 2],
                rows[last].0,
                rows[last].1,
                rows[last].2 + aa_pad,
                tv_bot,
            );
            pipeline.ctx.Unmap(&pipeline.vbuf, 0);

            let srvs: [Option<ID3D11ShaderResourceView>; 2] = [
                Some(active_tex.srv.clone()),
                underlay_tex.map(|u| u.srv.clone()),
            ];
            pipeline.ctx.PSSetShaderResources(0, Some(&srvs));
            pipeline.ctx.Draw((total_rows * 2) as u32, 0);

            if let Some(dst) = readback_dst {
                let back: ID3D11Texture2D = self
                    .swap
                    .GetBuffer(0)
                    .map_err(|e| CompositorError::win32("SwapChain::GetBuffer", e.to_string()))?;
                pipeline.ctx.CopyResource(dst, &back);
            }

            self.swap
                .Present(0, DXGI_PRESENT(0))
                .ok()
                .map_err(|e| CompositorError::win32("SwapChain::Present", e.to_string()))?;
        }
        Ok(())
    }

    /// Releases this slot's cached backbuffer RTV, active/underlay textures, and shrinks its
    /// swapchain to `1x1` WITHOUT calling `ClearState` or disturbing any other active slot on the
    /// shared device.
    pub(super) fn release_buffers(&mut self, pipeline: &GenieGpuPipeline) {
        unsafe {
            pipeline.ctx.OMSetRenderTargets(None, None);
            pipeline.ctx.PSSetShaderResources(0, Some(&[None, None]));
            self.backbuffer_rtv = None;
            self.active_texture = None;
            self.underlay_texture = None;
            self.live_underlay_enabled = false;
            pipeline.ctx.Flush();
            if self
                .swap
                .ResizeBuffers(0, 1, 1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))
                .is_ok()
            {
                self.size = (1, 1);
            }
        }
    }

    pub(super) fn hide_and_release(&mut self, pipeline: &GenieGpuPipeline) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            let _ = ValidateRect(Some(self.hwnd), None);
        }
        self.release_buffers(pipeline);
    }
}

impl Drop for GenieSlotSurface {
    fn drop(&mut self) {
        self.backbuffer_rtv = None;
        self.active_texture = None;
        self.underlay_texture = None;
        self.live_underlay_enabled = false;
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
    }
}

//! D3D11 / DirectComposition device setup, precompiled DXBC shaders, pipeline states, and crop helpers.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DYNAMIC,
    D3D11_VIEWPORT, D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R32G32_FLOAT,
};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIFactory2};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, WM_QUIT,
};
use windows_core::{Interface, s};

use crate::{CompositorError, Result};

use super::geometry::GENIE_MESH_ROWS;
use super::window::ensure_genie_window_class;

pub(super) const SWAPCHAIN_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

const GENIE_VS_DXBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/genie_vs.dxbc"));
const GENIE_PS_DXBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/genie_ps.dxbc"));

pub(super) struct GenieTexture {
    pub(super) tex: ID3D11Texture2D,
    pub(super) srv: ID3D11ShaderResourceView,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) mips_dirty: Cell<bool>,
}

pub(super) struct GeniePipelineStates {
    pub(super) vs: ID3D11VertexShader,
    pub(super) ps: ID3D11PixelShader,
    pub(super) layout: ID3D11InputLayout,
    pub(super) vbuf: ID3D11Buffer,
    pub(super) cbuf: ID3D11Buffer,
    pub(super) sampler: ID3D11SamplerState,
    pub(super) raster: ID3D11RasterizerState,
    pub(super) blend: ID3D11BlendState,
}

/// Clamps an optional `(x, y, w, h)` crop rect safely inside `(src_w, src_h)` for
/// `CopySubresourceRegion`, returning `None` if the source or resulting box is empty/out-of-bounds.
pub(super) fn resolve_texture_crop(
    src_w: u32,
    src_h: u32,
    crop: Option<(u32, u32, u32, u32)>,
) -> Option<(u32, u32, u32, u32)> {
    if src_w == 0 || src_h == 0 {
        return None;
    }
    match crop {
        None => Some((0, 0, src_w, src_h)),
        Some((x, y, w, h)) => {
            if w == 0 || h == 0 || x >= src_w || y >= src_h {
                return None;
            }
            let cw = w.min(src_w - x);
            let ch = h.min(src_h - y);
            if cw == 0 || ch == 0 {
                None
            } else {
                Some((x, y, cw, ch))
            }
        }
    }
}

fn enable_d3d11_multithread(dev: &ID3D11Device, ctx: &ID3D11DeviceContext) {
    // Enable D3D11 multithread protection (best-effort) so Windows.Graphics.Capture
    // `Direct3D11CaptureFramePool::CreateFreeThreaded` and shared-device callers can safely
    // serialize immediate-context access on this exact device.
    if let Ok(mt) = dev.cast::<ID3D10Multithread>() {
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    } else if let Ok(mt) = ctx.cast::<ID3D10Multithread>() {
        unsafe {
            let _ = mt.SetMultithreadProtected(true);
        }
    }
}

pub(super) unsafe fn create_d3d11_device_and_context()
-> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut dev_opt: Option<ID3D11Device> = None;
    let mut ctx_opt: Option<ID3D11DeviceContext> = None;
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut dev_opt),
            None,
            Some(&mut ctx_opt),
        )
    }
    .map_err(|e| CompositorError::win32("D3D11CreateDevice(Genie)", e.to_string()))?;

    let dev =
        dev_opt.ok_or_else(|| CompositorError::win32("D3D11CreateDevice(Genie)", "null device"))?;
    let ctx = ctx_opt
        .ok_or_else(|| CompositorError::win32("D3D11CreateDevice(Genie)", "null context"))?;

    enable_d3d11_multithread(&dev, &ctx);

    Ok((dev, ctx))
}

struct SharedRebindEntry {
    pipeline_id: u64,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    vbuf: ID3D11Buffer,
    cbuf: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    saved_viewport: Option<D3D11_VIEWPORT>,
}

static NEXT_PIPELINE_ID: AtomicU64 = AtomicU64::new(1);

std::thread_local! {
    /// Scoped handoff slot used by `GpuGenieCompositor::with_max_slots_and_device` so
    /// `GenieGpuPipeline::new()` can bind a caller-supplied shared `ID3D11Device` without
    /// altering `compositor.rs`.
    static PENDING_SHARED_DEVICE: RefCell<Option<ID3D11Device>> = const { RefCell::new(None) };
    /// Thread-local table of Genie invariant pipeline states keyed by raw `ID3D11DeviceContext`
    /// pointer so `GpuGenieCompositor::with_shared_context` can atomically rebind Genie's states
    /// and restore its viewport whenever sharing a D3D11 device with sibling renderers.
    static SHARED_REBIND_TABLE: RefCell<HashMap<usize, Vec<SharedRebindEntry>>> =
        RefCell::new(HashMap::new());
}

struct PendingDeviceGuard;

impl PendingDeviceGuard {
    fn arm(device: ID3D11Device) -> Self {
        PENDING_SHARED_DEVICE.with(|slot| {
            *slot.borrow_mut() = Some(device);
        });
        Self
    }
}

impl Drop for PendingDeviceGuard {
    fn drop(&mut self) {
        PENDING_SHARED_DEVICE.with(|slot| {
            let _ = slot.borrow_mut().take();
        });
    }
}

struct D3d11MultithreadGuard {
    mt: Option<ID3D10Multithread>,
    ctx: ID3D11DeviceContext,
    ctx_key: usize,
    save_viewport: bool,
}

impl D3d11MultithreadGuard {
    fn enter(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, rebind_shared: bool) -> Self {
        let mt = dev
            .cast::<ID3D10Multithread>()
            .or_else(|_| ctx.cast::<ID3D10Multithread>())
            .ok();
        if let Some(ref m) = mt {
            unsafe {
                m.Enter();
            }
        }
        let ctx_key = ctx.as_raw() as usize;
        let mut save_viewport = false;
        if rebind_shared {
            SHARED_REBIND_TABLE.with(|table| {
                if let Some(entry) = table.borrow().get(&ctx_key).and_then(|v| v.last()) {
                    save_viewport = true;
                    bind_static_states_on(
                        ctx,
                        &entry.blend,
                        &entry.raster,
                        &entry.layout,
                        &entry.vbuf,
                        &entry.vs,
                        &entry.cbuf,
                        &entry.ps,
                        &entry.sampler,
                    );
                    if let Some(vp) = entry.saved_viewport {
                        unsafe {
                            ctx.RSSetViewports(Some(&[vp]));
                        }
                    }
                }
            });
        }
        Self {
            mt,
            ctx: ctx.clone(),
            ctx_key,
            save_viewport,
        }
    }
}

impl Drop for D3d11MultithreadGuard {
    fn drop(&mut self) {
        if self.save_viewport {
            let mut count = 1u32;
            let mut vp = D3D11_VIEWPORT::default();
            unsafe {
                self.ctx.RSGetViewports(&mut count, Some(&mut vp));
            }
            if count >= 1 && vp.Width > 0.0 && vp.Height > 0.0 {
                SHARED_REBIND_TABLE.with(|table| {
                    if let Some(entry) = table
                        .borrow_mut()
                        .get_mut(&self.ctx_key)
                        .and_then(|v| v.last_mut())
                    {
                        entry.saved_viewport = Some(vp);
                    }
                });
            }
        }
        if let Some(ref m) = self.mt {
            unsafe {
                m.Leave();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn bind_static_states_on(
    ctx: &ID3D11DeviceContext,
    blend: &ID3D11BlendState,
    raster: &ID3D11RasterizerState,
    layout: &ID3D11InputLayout,
    vbuf: &ID3D11Buffer,
    vs: &ID3D11VertexShader,
    cbuf: &ID3D11Buffer,
    ps: &ID3D11PixelShader,
    sampler: &ID3D11SamplerState,
) {
    let stride = 16u32;
    let offset = 0u32;
    unsafe {
        ctx.OMSetBlendState(blend, None, 0xffff_ffff);
        ctx.RSSetState(raster);
        ctx.IASetInputLayout(layout);
        ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        ctx.IASetVertexBuffers(0, 1, Some(&Some(vbuf.clone())), Some(&stride), Some(&offset));
        ctx.VSSetShader(vs, None);
        ctx.VSSetConstantBuffers(0, Some(&[Some(cbuf.clone())]));
        ctx.PSSetShader(ps, None);
        ctx.PSSetConstantBuffers(0, Some(&[Some(cbuf.clone())]));
        ctx.PSSetSamplers(0, Some(&[Some(sampler.clone())]));
    }
}

/// Shared D3D11 hardware device, DirectComposition device, and shader pipeline reused across all
/// concurrently animating [`super::slot_surface::GenieSlotSurface`] instances.
pub(super) struct GenieGpuPipeline {
    pub(super) hinst: HINSTANCE,
    pub(super) dev: ID3D11Device,
    pub(super) ctx: ID3D11DeviceContext,
    pub(super) factory: IDXGIFactory2,
    pub(super) dcomp: IDCompositionDevice,
    pub(super) vs: ID3D11VertexShader,
    pub(super) ps: ID3D11PixelShader,
    pub(super) layout: ID3D11InputLayout,
    pub(super) vbuf: ID3D11Buffer,
    pub(super) cbuf: ID3D11Buffer,
    pub(super) sampler: ID3D11SamplerState,
    pub(super) raster: ID3D11RasterizerState,
    pub(super) blend: ID3D11BlendState,
    pub(super) last_viewport: Cell<(u32, u32)>,
    shared_registration: Option<(usize, u64)>,
}

impl Drop for GenieGpuPipeline {
    fn drop(&mut self) {
        if let Some((ctx_key, pipeline_id)) = self.shared_registration.take() {
            SHARED_REBIND_TABLE.with(|table| {
                let mut map = table.borrow_mut();
                if let Some(entries) = map.get_mut(&ctx_key) {
                    entries.retain(|e| e.pipeline_id != pipeline_id);
                    if entries.is_empty() {
                        map.remove(&ctx_key);
                    }
                }
            });
        }
    }
}

impl GenieGpuPipeline {
    pub(super) fn new() -> Result<Self> {
        if let Some(shared_dev) = PENDING_SHARED_DEVICE.with(|slot| slot.borrow_mut().take()) {
            return Self::new_with_device(shared_dev);
        }
        let (dev, ctx) = unsafe { create_d3d11_device_and_context() }?;
        Self::from_device_and_context(dev, ctx, false)
    }

    pub(super) fn new_with_device(dev: ID3D11Device) -> Result<Self> {
        let ctx = unsafe { dev.GetImmediateContext() }
            .map_err(|e| CompositorError::win32("ID3D11Device::GetImmediateContext", e.to_string()))?;
        enable_d3d11_multithread(&dev, &ctx);
        Self::from_device_and_context(dev, ctx, true)
    }

    fn from_device_and_context(
        dev: ID3D11Device,
        ctx: ID3D11DeviceContext,
        shared: bool,
    ) -> Result<Self> {
        let hinst_mod = unsafe { GetModuleHandleW(None) }
            .map_err(|e| CompositorError::win32("GetModuleHandleW", e.to_string()))?;
        let hinst: HINSTANCE = hinst_mod.into();
        ensure_genie_window_class(hinst);

        let dxgi: IDXGIDevice = dev
            .cast()
            .map_err(|e| CompositorError::win32("IDXGIDevice cast", e.to_string()))?;
        let factory: IDXGIFactory2 = unsafe { dxgi.GetAdapter() }
            .and_then(|a| unsafe { a.GetParent() })
            .map_err(|e| CompositorError::win32("IDXGIFactory2", e.to_string()))?;
        let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi) }
            .map_err(|e| CompositorError::win32("DCompositionCreateDevice", e.to_string()))?;
        let states = unsafe { create_pipeline_states(&dev) }?;

        let shared_registration = if shared {
            let ctx_key = ctx.as_raw() as usize;
            let pipeline_id = NEXT_PIPELINE_ID.fetch_add(1, Ordering::Relaxed);
            SHARED_REBIND_TABLE.with(|table| {
                table
                    .borrow_mut()
                    .entry(ctx_key)
                    .or_default()
                    .push(SharedRebindEntry {
                        pipeline_id,
                        vs: states.vs.clone(),
                        ps: states.ps.clone(),
                        layout: states.layout.clone(),
                        vbuf: states.vbuf.clone(),
                        cbuf: states.cbuf.clone(),
                        sampler: states.sampler.clone(),
                        raster: states.raster.clone(),
                        blend: states.blend.clone(),
                        saved_viewport: None,
                    });
            });
            Some((ctx_key, pipeline_id))
        } else {
            None
        };

        let pipeline = Self {
            hinst,
            dev,
            ctx,
            factory,
            dcomp,
            vs: states.vs,
            ps: states.ps,
            layout: states.layout,
            vbuf: states.vbuf,
            cbuf: states.cbuf,
            sampler: states.sampler,
            raster: states.raster,
            blend: states.blend,
            last_viewport: Cell::new((0, 0)),
            shared_registration,
        };
        let _mt = D3d11MultithreadGuard::enter(&pipeline.dev, &pipeline.ctx, false);
        pipeline.bind_static_states();
        Ok(pipeline)
    }

    /// Binds all invariant D3D11 pipeline state objects once on creation so per-frame draws avoid
    /// redundant state-setting overhead.
    pub(super) fn bind_static_states(&self) {
        bind_static_states_on(
            &self.ctx,
            &self.blend,
            &self.raster,
            &self.layout,
            &self.vbuf,
            &self.vs,
            &self.cbuf,
            &self.ps,
            &self.sampler,
        );
    }

    #[inline]
    pub(super) fn commit(&self) {
        let _ = unsafe { self.dcomp.Commit() };
    }

    pub(super) fn pump_hwnd_messages(&self, hwnd: HWND) {
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    PostQuitMessage(msg.wParam.0 as i32);
                    break;
                }
                DispatchMessageW(&msg);
            }
        }
    }
}

unsafe fn create_shaders_and_layout(
    dev: &ID3D11Device,
) -> Result<(ID3D11VertexShader, ID3D11PixelShader, ID3D11InputLayout)> {
    let mut vs_opt = None;
    let mut ps_opt = None;
    unsafe { dev.CreateVertexShader(GENIE_VS_DXBC, None, Some(&mut vs_opt)) }
        .map_err(|e| CompositorError::win32("CreateVertexShader", e.to_string()))?;
    unsafe { dev.CreatePixelShader(GENIE_PS_DXBC, None, Some(&mut ps_opt)) }
        .map_err(|e| CompositorError::win32("CreatePixelShader", e.to_string()))?;

    let elems = [
        D3D11_INPUT_ELEMENT_DESC {
            SemanticName: s!("POSITION"),
            Format: DXGI_FORMAT_R32G32_FLOAT,
            AlignedByteOffset: 0,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        },
        D3D11_INPUT_ELEMENT_DESC {
            SemanticName: s!("TEXCOORD"),
            Format: DXGI_FORMAT_R32G32_FLOAT,
            AlignedByteOffset: 8,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        },
    ];
    let mut layout_opt = None;
    unsafe { dev.CreateInputLayout(&elems, GENIE_VS_DXBC, Some(&mut layout_opt)) }
        .map_err(|e| CompositorError::win32("CreateInputLayout", e.to_string()))?;

    Ok((
        vs_opt.ok_or_else(|| CompositorError::win32("VertexShader", "missing"))?,
        ps_opt.ok_or_else(|| CompositorError::win32("PixelShader", "missing"))?,
        layout_opt.ok_or_else(|| CompositorError::win32("InputLayout", "missing"))?,
    ))
}

unsafe fn create_render_states_and_buffers(
    dev: &ID3D11Device,
) -> Result<(
    ID3D11Buffer,
    ID3D11Buffer,
    ID3D11SamplerState,
    ID3D11RasterizerState,
    ID3D11BlendState,
)> {
    let mut vbuf_opt = None;
    unsafe {
        dev.CreateBuffer(
            &D3D11_BUFFER_DESC {
                // `+ 3` rows = `GENIE_MESH_ROWS + 1` interior rows + 2 symmetric AA skirt rows.
                ByteWidth: (GENIE_MESH_ROWS as u32 + 3) * 2 * 16,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut vbuf_opt),
        )
    }
    .map_err(|e| CompositorError::win32("CreateVertexBuffer", e.to_string()))?;

    let mut cbuf_opt = None;
    unsafe {
        dev.CreateBuffer(
            &D3D11_BUFFER_DESC {
                ByteWidth: 48,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut cbuf_opt),
        )
    }
    .map_err(|e| CompositorError::win32("CreateConstantBuffer", e.to_string()))?;

    let mut sampler_opt = None;
    unsafe {
        dev.CreateSamplerState(
            &D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            },
            Some(&mut sampler_opt),
        )
    }
    .map_err(|e| CompositorError::win32("CreateSamplerState", e.to_string()))?;

    let mut raster_opt = None;
    unsafe {
        dev.CreateRasterizerState(
            &D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                MultisampleEnable: false.into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            Some(&mut raster_opt),
        )
    }
    .map_err(|e| CompositorError::win32("CreateRasterizerState", e.to_string()))?;

    let mut blend_desc = D3D11_BLEND_DESC::default();
    blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut blend_opt = None;
    unsafe { dev.CreateBlendState(&blend_desc, Some(&mut blend_opt)) }
        .map_err(|e| CompositorError::win32("CreateBlendState", e.to_string()))?;

    Ok((
        vbuf_opt.ok_or_else(|| CompositorError::win32("VertexBuffer", "missing"))?,
        cbuf_opt.ok_or_else(|| CompositorError::win32("ConstantBuffer", "missing"))?,
        sampler_opt.ok_or_else(|| CompositorError::win32("SamplerState", "missing"))?,
        raster_opt.ok_or_else(|| CompositorError::win32("RasterizerState", "missing"))?,
        blend_opt.ok_or_else(|| CompositorError::win32("BlendState", "missing"))?,
    ))
}

pub(super) unsafe fn create_pipeline_states(dev: &ID3D11Device) -> Result<GeniePipelineStates> {
    let (vs, ps, layout) = unsafe { create_shaders_and_layout(dev) }?;
    let (vbuf, cbuf, sampler, raster, blend) = unsafe { create_render_states_and_buffers(dev) }?;
    Ok(GeniePipelineStates {
        vs,
        ps,
        layout,
        vbuf,
        cbuf,
        sampler,
        raster,
        blend,
    })
}

impl super::compositor::GpuGenieCompositor {
    /// Creates a multi-slot Genie compositor reusing an externally owned BGRA `ID3D11Device`
    /// (such as NanoDock's process-wide `shared_bgra_d3d11_device()`), avoiding a dedicated
    /// D3D11 driver instance and its ~12–16 background driver threads.
    ///
    /// Automatically enables `ID3D10Multithread::SetMultithreadProtected(true)` on `device`.
    /// Callers sharing `device` with other rendering pipelines should execute Genie GPU draws
    /// inside [`Self::with_shared_context`].
    pub fn new_with_device(device: ID3D11Device) -> Result<Self> {
        Self::with_max_slots_and_device(super::pool::MAX_CONCURRENT_GENIE_SLOTS, device)
    }

    /// Creates a multi-slot Genie compositor with custom capacity reusing `device`.
    pub fn with_max_slots_and_device(max_slots: usize, device: ID3D11Device) -> Result<Self> {
        let _guard = PendingDeviceGuard::arm(device);
        Self::with_max_slots(max_slots)
    }

    /// Executes `f` while holding the D3D11 device's `ID3D10Multithread` critical section and
    /// rebinding Genie's invariant shader/blend/raster/viewport pipeline states (restoring and
    /// saving the viewport across shared-context interleaving).
    pub fn with_shared_context<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let dev = self.d3d11_device().clone();
        let ctx = self.d3d11_context().clone();
        let _mt = D3d11MultithreadGuard::enter(&dev, &ctx, true);
        f(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_genie_dxbc_blobs_have_valid_headers() {
        for (name, blob) in [("genie_vs", GENIE_VS_DXBC), ("genie_ps", GENIE_PS_DXBC)] {
            assert!(
                blob.len() >= 4 && blob.starts_with(b"DXBC"),
                "{name} embedded DXBC missing magic header (len={})",
                blob.len()
            );
        }
    }

    #[test]
    fn new_with_device_reuses_caller_device_enables_multithread_and_cleans_tls_on_drop() {
        let Ok((dev, ctx)) = (unsafe { create_d3d11_device_and_context() }) else {
            return;
        };
        let expected_raw = dev.as_raw();
        let ctx_key = ctx.as_raw() as usize;

        {
            let Ok(mut comp) = super::super::compositor::GpuGenieCompositor::new_with_device(dev)
            else {
                return;
            };
            assert_eq!(
                comp.d3d11_device().as_raw(),
                expected_raw,
                "GpuGenieCompositor::new_with_device must reuse the exact caller ID3D11Device"
            );
            if let Ok(mt) = comp.d3d11_device().cast::<ID3D10Multithread>() {
                assert!(
                    unsafe { mt.GetMultithreadProtected() }.as_bool(),
                    "shared D3D11 device must have multithread protection enabled"
                );
            }
            let ran = comp.with_shared_context(|c| c.d3d11_device().as_raw() == expected_raw);
            assert!(ran);
            SHARED_REBIND_TABLE.with(|t| {
                assert!(t.borrow().contains_key(&ctx_key));
            });
        }

        // Dropping the compositor must release its TLS rebind entry (zero leaked COM refs).
        SHARED_REBIND_TABLE.with(|t| {
            assert!(!t.borrow().contains_key(&ctx_key));
        });
    }
}

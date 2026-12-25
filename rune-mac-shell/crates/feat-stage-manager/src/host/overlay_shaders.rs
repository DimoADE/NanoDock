//! Build-time precompiled DXBC shaders (`vs_5_0`/`ps_5_0`) for the DirectComposition Stage Manager
//! overlay, mirroring `crates/shell-ui/src/stage_manager/shaders/` 1:1 plus `512x384` crop-blit
//! and anti-mouseleave catch-pad / RDP guide pill solid shaders.

use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D11_SRV_DIMENSION_BUFFER,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC,
    D3D11_BUFFER_SRV, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CPU_ACCESS_WRITE,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11CreateDevice,
    ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    ID3D11PixelShader, ID3D11RasterizerState, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows_core::Interface;

use super::bridge::StageManagerHostBridge;

/// Precompiled DXBC bytecode for `shaders/card_3d.hlsl` (`vs_5_0` / `ps_5_0`).
const CARD_3D_VS_DXBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stage_card_3d_vs.dxbc"));
const CARD_3D_PS_DXBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stage_card_3d_ps.dxbc"));

/// Precompiled DXBC bytecode for `shaders/badge_icon.hlsl` (`vs_5_0` / `ps_5_0`).
const BADGE_ICON_VS_DXBC: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/stage_badge_icon_vs.dxbc"));
const BADGE_ICON_PS_DXBC: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/stage_badge_icon_ps.dxbc"));

/// Precompiled DXBC bytecode for `shaders/downsample_blit.hlsl` (`vs_5_0` / `ps_5_0`).
const DOWNSAMPLE_BLIT_VS_DXBC: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/stage_downsample_blit_vs.dxbc"));
const DOWNSAMPLE_BLIT_PS_DXBC: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/stage_downsample_blit_ps.dxbc"));

/// Precompiled DXBC bytecode for `shaders/solid_rect.hlsl` (`vs_5_0` / `ps_5_0`).
const SOLID_RECT_VS_DXBC: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/stage_solid_rect_vs.dxbc"));
const SOLID_RECT_PS_DXBC: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/stage_solid_rect_ps.dxbc"));

/// Compiled Stage Manager shader pair set created once per shared D3D11 device.
pub(super) struct CompiledStageShaders {
    pub(super) card_vs: ID3D11VertexShader,
    pub(super) card_ps: ID3D11PixelShader,
    pub(super) badge_vs: ID3D11VertexShader,
    pub(super) badge_ps: ID3D11PixelShader,
    pub(super) blit_vs: ID3D11VertexShader,
    pub(super) blit_ps: ID3D11PixelShader,
    pub(super) solid_vs: ID3D11VertexShader,
    pub(super) solid_ps: ID3D11PixelShader,
}

impl CompiledStageShaders {
    pub(super) fn compile_all(device: &ID3D11Device) -> Result<Self, String> {
        let (card_vs, card_ps) =
            create_shader_pair(device, CARD_3D_VS_DXBC, CARD_3D_PS_DXBC, "card_3d")?;
        let (badge_vs, badge_ps) =
            create_shader_pair(device, BADGE_ICON_VS_DXBC, BADGE_ICON_PS_DXBC, "badge_icon")?;
        let (blit_vs, blit_ps) = create_shader_pair(
            device,
            DOWNSAMPLE_BLIT_VS_DXBC,
            DOWNSAMPLE_BLIT_PS_DXBC,
            "downsample_blit",
        )?;
        let (solid_vs, solid_ps) =
            create_shader_pair(device, SOLID_RECT_VS_DXBC, SOLID_RECT_PS_DXBC, "solid_rect")?;
        Ok(Self {
            card_vs,
            card_ps,
            badge_vs,
            badge_ps,
            blit_vs,
            blit_ps,
            solid_vs,
            solid_ps,
        })
    }
}

fn create_shader_pair(
    device: &ID3D11Device,
    vs_bytes: &[u8],
    ps_bytes: &[u8],
    tag: &str,
) -> Result<(ID3D11VertexShader, ID3D11PixelShader), String> {
    let mut vs_opt = None;
    let mut ps_opt = None;
    // SAFETY: Valid build-time compiled DXBC bytecode buffers and D3D11 device reference.
    unsafe {
        device
            .CreateVertexShader(vs_bytes, None, Some(&mut vs_opt))
            .map_err(|e| format!("CreateVertexShader({tag}): {e}"))?;
        device
            .CreatePixelShader(ps_bytes, None, Some(&mut ps_opt))
            .map_err(|e| format!("CreatePixelShader({tag}): {e}"))?;
    }
    let vs = vs_opt.ok_or_else(|| format!("CreateVertexShader({tag}) returned null"))?;
    let ps = ps_opt.ok_or_else(|| format!("CreatePixelShader({tag}) returned null"))?;
    Ok((vs, ps))
}

fn enable_d3d11_multithread(device: &ID3D11Device) {
    if let Ok(mt10) = device.cast::<ID3D10Multithread>() {
        unsafe {
            let _ = mt10.SetMultithreadProtected(true);
        }
        return;
    }
    if let Ok(mt11) = device.cast::<ID3D11Multithread>() {
        unsafe {
            let _ = mt11.SetMultithreadProtected(true);
        }
        return;
    }
    if let Ok(ctx) = unsafe { device.GetImmediateContext() } {
        if let Ok(mt10) = ctx.cast::<ID3D10Multithread>() {
            unsafe {
                let _ = mt10.SetMultithreadProtected(true);
            }
        } else if let Ok(mt11) = ctx.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = mt11.SetMultithreadProtected(true);
            }
        }
    }
}

fn find_dxgi_adapter_by_luid(high: i32, low: u32) -> Option<IDXGIAdapter> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut idx = 0u32;
    while let Ok(adapter1) = unsafe { factory.EnumAdapters1(idx) } {
        if let Ok(desc) = unsafe { adapter1.GetDesc1() }
            && desc.AdapterLuid.HighPart == high
            && desc.AdapterLuid.LowPart == low
        {
            return adapter1.cast::<IDXGIAdapter>().ok();
        }
        idx = idx.saturating_add(1);
    }
    None
}

fn create_standalone_multithreaded_d3d11_device()
-> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
    let mut last_err = String::new();
    if let Some((high, low)) = rune::native_surface::windows::adapter_luid()
        && let Some(adapter) = find_dxgi_adapter_by_luid(high, low)
    {
        let mut dev_opt: Option<ID3D11Device> = None;
        let mut ctx_opt: Option<ID3D11DeviceContext> = None;
        match unsafe {
            D3D11CreateDevice(
                Some(&adapter),
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev_opt),
                None,
                Some(&mut ctx_opt),
            )
        } {
            Ok(()) => {
                if let (Some(dev), Some(ctx)) = (dev_opt, ctx_opt) {
                    enable_d3d11_multithread(&dev);
                    return Ok((dev, ctx));
                }
                last_err =
                    "D3D11CreateDevice(adapter_luid) succeeded with null device/context".to_string();
            }
            Err(e) => {
                last_err = format!("D3D11CreateDevice(adapter_luid={high:#x}:{low:#x}) failed: {e}");
            }
        }
    }
    for driver_type in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut dev_opt: Option<ID3D11Device> = None;
        let mut ctx_opt: Option<ID3D11DeviceContext> = None;
        match unsafe {
            D3D11CreateDevice(
                None,
                driver_type,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev_opt),
                None,
                Some(&mut ctx_opt),
            )
        } {
            Ok(()) => {
                if let (Some(dev), Some(ctx)) = (dev_opt, ctx_opt) {
                    enable_d3d11_multithread(&dev);
                    return Ok((dev, ctx));
                }
                last_err = "D3D11CreateDevice succeeded with null device/context".to_string();
            }
            Err(e) => {
                last_err = format!("D3D11CreateDevice({driver_type:?}) failed: {e}");
            }
        }
    }
    Err(last_err)
}

/// Returns the host-shared multithread-protected BGRA D3D11 device + immediate context when
/// supplied by [`StageManagerHostBridge::shared_d3d11_device`], falling back to a standalone
/// LUID-aligned BGRA D3D11 device for tests and non-shell hosts.
pub(super) fn create_multithreaded_d3d11_device_with_bridge(
    bridge: Option<&dyn StageManagerHostBridge>,
) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    if let Some(res) = bridge.and_then(|b| b.shared_d3d11_device()) {
        return res;
    }
    create_standalone_multithreaded_d3d11_device()
}

#[cfg(test)]
pub(super) fn create_multithreaded_d3d11_device()
-> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    create_multithreaded_d3d11_device_with_bridge(None)
}

pub(super) fn create_sampler(
    device: &ID3D11Device,
    trilinear: bool,
) -> Result<ID3D11SamplerState, String> {
    let mut desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MaxAnisotropy: 1,
        MaxLOD: if trilinear { f32::MAX } else { 0.0 },
        ..Default::default()
    };
    desc.MipLODBias = 0.0;
    let mut smp = None;
    unsafe { device.CreateSamplerState(&desc, Some(&mut smp)) }
        .map_err(|e| format!("CreateSamplerState: {e}"))?;
    smp.ok_or_else(|| "null sampler".to_string())
}

pub(super) fn create_premul_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState, String> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut out = None;
    unsafe { device.CreateBlendState(&desc, Some(&mut out)) }
        .map_err(|e| format!("CreateBlendState: {e}"))?;
    out.ok_or_else(|| "null blend state".to_string())
}

pub(super) fn create_raster_state(device: &ID3D11Device) -> Result<ID3D11RasterizerState, String> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: true.into(),
        ..Default::default()
    };
    let mut out = None;
    unsafe { device.CreateRasterizerState(&desc, Some(&mut out)) }
        .map_err(|e| format!("CreateRasterizerState: {e}"))?;
    out.ok_or_else(|| "null raster state".to_string())
}

pub(super) fn create_dynamic_cbuf(
    device: &ID3D11Device,
    byte_width: usize,
) -> Result<ID3D11Buffer, String> {
    let aligned = byte_width.div_ceil(16) * 16;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: aligned as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut out = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut out)) }
        .map_err(|e| format!("CreateBuffer(cbuf): {e}"))?;
    out.ok_or_else(|| "null cbuf".to_string())
}

pub(super) fn create_badge_instance_buffer(
    device: &ID3D11Device,
    stride: u32,
    capacity: u32,
) -> Result<(ID3D11Buffer, ID3D11ShaderResourceView), String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: stride * capacity,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
        StructureByteStride: stride,
    };
    let mut buf_opt = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buf_opt)) }
        .map_err(|e| format!("CreateBuffer(badge_inst): {e}"))?;
    let buf = buf_opt.ok_or_else(|| "null badge_inst buffer".to_string())?;
    let mut srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D11_SRV_DIMENSION_BUFFER,
        ..Default::default()
    };
    srv_desc.Anonymous.Buffer = D3D11_BUFFER_SRV {
        Anonymous1: Default::default(),
        Anonymous2: windows::Win32::Graphics::Direct3D11::D3D11_BUFFER_SRV_1 {
            NumElements: capacity,
        },
    };
    let mut srv_opt = None;
    unsafe { device.CreateShaderResourceView(&buf, Some(&srv_desc), Some(&mut srv_opt)) }
        .map_err(|e| format!("CreateSRV(badge_inst): {e}"))?;
    let srv = srv_opt.ok_or_else(|| "null badge_inst srv".to_string())?;
    Ok((buf, srv))
}

pub(super) fn create_fallback_card_srv(
    device: &ID3D11Device,
) -> Result<ID3D11ShaderResourceView, String> {
    let px: [u8; 16] = [
        44, 36, 30, 235, 44, 36, 30, 235, 36, 30, 26, 235, 36, 30, 26, 235,
    ];
    let desc = D3D11_TEXTURE2D_DESC {
        Width: 2,
        Height: 2,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: px.as_ptr().cast(),
        SysMemPitch: 8,
        SysMemSlicePitch: 16,
    };
    let mut tex_opt = None;
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut tex_opt)) }
        .map_err(|e| format!("CreateTexture2D(fallback): {e}"))?;
    let tex = tex_opt.ok_or_else(|| "null fallback tex".to_string())?;
    let mut srv_opt = None;
    unsafe { device.CreateShaderResourceView(&tex, None, Some(&mut srv_opt)) }
        .map_err(|e| format!("CreateSRV(fallback): {e}"))?;
    srv_opt.ok_or_else(|| "null fallback srv".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_stage_manager_precompiled_dxbc_blobs_are_valid() {
        for (name, blob) in [
            ("card_3d_vs", CARD_3D_VS_DXBC),
            ("card_3d_ps", CARD_3D_PS_DXBC),
            ("badge_icon_vs", BADGE_ICON_VS_DXBC),
            ("badge_icon_ps", BADGE_ICON_PS_DXBC),
            ("downsample_blit_vs", DOWNSAMPLE_BLIT_VS_DXBC),
            ("downsample_blit_ps", DOWNSAMPLE_BLIT_PS_DXBC),
            ("solid_rect_vs", SOLID_RECT_VS_DXBC),
            ("solid_rect_ps", SOLID_RECT_PS_DXBC),
        ] {
            assert!(
                blob.len() >= 4 && blob.starts_with(b"DXBC"),
                "{name} embedded DXBC missing magic header (len={})",
                blob.len()
            );
        }

        if let Ok((device, _ctx)) = create_multithreaded_d3d11_device() {
            CompiledStageShaders::compile_all(&device)
                .expect("precompiled Stage Manager DXBC blobs must load on D3D11 device");
        }
    }
}

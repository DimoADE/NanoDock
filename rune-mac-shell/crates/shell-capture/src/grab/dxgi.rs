//! DXGI Desktop Duplication capture adapted from RustPin (`rustpin-capture/src/dxgi.rs`).
//!
//! - Uses `IDXGIOutput6::GetDesc1()` to detect true HDR transfer functions (scRGB / PQ / HLG) so
//!   SDR displays capture crisp 8-bit BGRA directly without ACES compression distortion.
//! - Skips uninitialized initial frames where `AccumulatedFrames == 0 || LastPresentTime == 0`
//!   so newly created duplication sessions never return an all-black frame.
//! - Falls back to GDI for rotated displays or timeouts.

use shell_win32::d3d11_shared::{
    cached_shared_bgra_d3d11_device, invalidate_shared_bgra_d3d11_device, pack_adapter_luid,
    shared_bgra_d3d11_device_for_luid, should_reuse_shared_device_for_adapter,
};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_COLOR_SPACE_RGB_STUDIO_G2084_NONE_P2020, DXGI_COLOR_SPACE_TYPE,
    DXGI_COLOR_SPACE_YCBCR_FULL_GHLG_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_MODE_ROTATION_IDENTITY,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIAdapter, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput5, IDXGIOutput6,
    IDXGIOutputDuplication, IDXGIResource,
};
use windows_core::Interface;

use super::gdi::MonitorDescriptor;
use super::hdr::tonemap_rgba16f_to_rgba8;
use crate::model::RgbaBuffer;

/// SDR displays request 8-bit BGRA directly with zero tone-mapping distortion.
const SDR_FORMATS: &[DXGI_FORMAT] = &[DXGI_FORMAT_B8G8R8A8_UNORM];

/// HDR displays also accept FP16 scRGB frames for ACES Filmic tone-mapping.
const HDR_FORMATS: &[DXGI_FORMAT] = &[DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT];

/// Transfer functions that represent true HDR output (scRGB linear / PQ / HLG).
const HDR_COLOR_SPACES: &[DXGI_COLOR_SPACE_TYPE] = &[
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709,
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_COLOR_SPACE_RGB_STUDIO_G2084_NONE_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_FULL_GHLG_TOPLEFT_P2020,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020,
];

/// Returns `true` when `color_space` uses an HDR transfer function (scRGB / PQ / HLG).
#[must_use]
pub fn is_hdr_color_space(color_space: DXGI_COLOR_SPACE_TYPE) -> bool {
    HDR_COLOR_SPACES.contains(&color_space)
}

/// Samples up to 64 evenly distributed pixels to detect uninitialized all-black DXGI frames.
#[must_use]
pub fn is_likely_black_frame(buf: &RgbaBuffer) -> bool {
    let (pixels, _) = buf.pixels.as_chunks::<4>();
    if pixels.is_empty() {
        return true;
    }
    let step = (pixels.len() / 64).max(1);
    pixels
        .iter()
        .step_by(step)
        .all(|&[r, g, b, _]| r == 0 && g == 0 && b == 0)
}

struct DuplFrameGuard<'a> {
    dupl: &'a IDXGIOutputDuplication,
}

impl Drop for DuplFrameGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.dupl.ReleaseFrame();
        }
    }
}

struct MappedTextureGuard<'a> {
    ctx: &'a ID3D11DeviceContext,
    res: &'a ID3D11Resource,
}

impl Drop for MappedTextureGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.ctx.Unmap(self.res, 0);
        }
    }
}

struct MatchedDxgiOutput {
    adapter: IDXGIAdapter,
    adapter_luid: Option<u64>,
    output: IDXGIOutput,
}

fn find_matching_output(device_name: &str) -> Result<MatchedDxgiOutput, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|e| format!("CreateDXGIFactory1 failed: {e}"))?;

    let mut adapter_idx = 0u32;
    loop {
        let adapter = match unsafe { factory.EnumAdapters1(adapter_idx) } {
            Ok(a) => a,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(e) => return Err(format!("EnumAdapters1 failed: {e}")),
        };
        adapter_idx += 1;

        let mut output_idx = 0u32;
        loop {
            let output = match unsafe { adapter.EnumOutputs(output_idx) } {
                Ok(o) => o,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => break,
            };
            output_idx += 1;

            if let Ok(desc) = unsafe { output.GetDesc() } {
                if !desc.AttachedToDesktop.as_bool() {
                    continue;
                }
                let nul = desc
                    .DeviceName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.DeviceName.len());
                let name = String::from_utf16_lossy(&desc.DeviceName[..nul]);
                if name.eq_ignore_ascii_case(device_name) {
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                        return Err("rotated display uses GDI fallback".to_string());
                    }
                    let adapter_luid = unsafe { adapter.GetDesc1() }.ok().map(|d| {
                        pack_adapter_luid(d.AdapterLuid.HighPart, d.AdapterLuid.LowPart)
                    });
                    let base_adapter: IDXGIAdapter = adapter
                        .cast()
                        .map_err(|e| format!("IDXGIAdapter cast failed: {e}"))?;
                    return Ok(MatchedDxgiOutput {
                        adapter: base_adapter,
                        adapter_luid,
                        output,
                    });
                }
            }
        }
    }

    Err(format!("DXGI output `{device_name}` not found"))
}

/// Pure multi-GPU decision: DXGI `DuplicateOutput` requires the `ID3D11Device` to live on the
/// exact same `IDXGIAdapter` as the target monitor's `IDXGIOutput`.
#[inline]
fn can_reuse_shared_device_for_output(
    shared_actual_luid: Option<u64>,
    output_adapter_luid: Option<u64>,
) -> bool {
    output_adapter_luid.is_some_and(|required| {
        should_reuse_shared_device_for_adapter(true, shared_actual_luid, required)
    })
}

/// Acquires an `ID3D11Device` + immediate context on `adapter`, reusing the process-wide shared
/// multithreaded BGRA device whenever its backing DXGI adapter matches `output_adapter_luid`.
///
/// On hybrid multi-GPU laptops where the cached shared device lives on another physical adapter
/// (e.g. Rune D3D12 on dGPU while the target monitor is driven by iGPU), this never evicts the
/// shared device and instead creates a transient per-adapter `ID3D11Device` for this capture.
fn acquire_dxgi_device(
    adapter: &IDXGIAdapter,
    output_adapter_luid: Option<u64>,
) -> Result<(ID3D11Device, ID3D11DeviceContext, bool), String> {
    if output_adapter_luid.is_some() {
        if let Some(shared) = cached_shared_bgra_d3d11_device() {
            if can_reuse_shared_device_for_output(shared.actual_adapter_luid, output_adapter_luid) {
                return Ok((shared.device, shared.context, true));
            }
            // Different physical GPU adapter: keep the process-wide shared device intact and use
            // a transient per-adapter device for this monitor.
            let (dev, ctx) = create_transient_device(adapter)?;
            return Ok((dev, ctx, false));
        }

        if let Ok(shared) = shared_bgra_d3d11_device_for_luid(None)
            && can_reuse_shared_device_for_output(shared.actual_adapter_luid, output_adapter_luid)
        {
            return Ok((shared.device, shared.context, true));
        }
    }

    let (dev, ctx) = create_transient_device(adapter)?;
    Ok((dev, ctx, false))
}

fn create_transient_device(
    adapter: &IDXGIAdapter,
) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let feature_levels = [D3D_FEATURE_LEVEL_11_0];
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&feature_levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;

    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err("D3D11CreateDevice returned empty device/context".to_string()),
    }
}

fn output_supports_hdr(output: &IDXGIOutput) -> bool {
    let Ok(output6) = output.cast::<IDXGIOutput6>() else {
        return false;
    };
    let Ok(desc) = (unsafe { output6.GetDesc1() }) else {
        return false;
    };
    is_hdr_color_space(desc.ColorSpace)
}

fn create_duplication(
    output: &IDXGIOutput,
    device: &ID3D11Device,
) -> Result<IDXGIOutputDuplication, String> {
    let formats = if output_supports_hdr(output) {
        HDR_FORMATS
    } else {
        SDR_FORMATS
    };
    if let Ok(output5) = output.cast::<IDXGIOutput5>()
        && let Ok(dupl) = unsafe { output5.DuplicateOutput1(device, 0, formats) }
    {
        return Ok(dupl);
    }

    let output1: IDXGIOutput1 = output
        .cast()
        .map_err(|e| format!("IDXGIOutput1 cast failed: {e}"))?;
    unsafe { output1.DuplicateOutput(device) }
        .map_err(|e| format!("IDXGIOutput1::DuplicateOutput failed: {e}"))
}

fn convert_mapped_frame(
    data: &[u8],
    width: u32,
    height: u32,
    row_pitch: usize,
    format: DXGI_FORMAT,
) -> Result<RgbaBuffer, String> {
    let w = width as usize;
    let h = height as usize;

    if format == DXGI_FORMAT_R16G16B16A16_FLOAT {
        return Ok(tonemap_rgba16f_to_rgba8(data, width, height, row_pitch, 80.0));
    }

    let mut pixels = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
    let dst_row_bytes = w.saturating_mul(4);

    if format == DXGI_FORMAT_B8G8R8A8_UNORM || format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB {
        for y in 0..h {
            let row_start = y.saturating_mul(row_pitch);
            if row_start >= data.len() {
                break;
            }
            let avail_px = ((data.len() - row_start) / 4).min(w);
            let s_row = &data[row_start..row_start + avail_px * 4];
            let d_start = y * dst_row_bytes;
            let d_row = &mut pixels[d_start..d_start + avail_px * 4];
            for (sp, dp) in s_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(d_row.as_chunks_mut::<4>().0.iter_mut())
            {
                dp[0] = sp[2];
                dp[1] = sp[1];
                dp[2] = sp[0];
                dp[3] = 255;
            }
        }
        return Ok(RgbaBuffer {
            width,
            height,
            pixels,
        });
    }

    if format == DXGI_FORMAT_R8G8B8A8_UNORM || format == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB {
        for y in 0..h {
            let row_start = y.saturating_mul(row_pitch);
            if row_start >= data.len() {
                break;
            }
            let avail_px = ((data.len() - row_start) / 4).min(w);
            let s_row = &data[row_start..row_start + avail_px * 4];
            let d_start = y * dst_row_bytes;
            let d_row = &mut pixels[d_start..d_start + avail_px * 4];
            for (sp, dp) in s_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(d_row.as_chunks_mut::<4>().0.iter_mut())
            {
                dp[0] = sp[0];
                dp[1] = sp[1];
                dp[2] = sp[2];
                dp[3] = 255;
            }
        }
        return Ok(RgbaBuffer {
            width,
            height,
            pixels,
        });
    }

    if format == DXGI_FORMAT_R10G10B10A2_UNORM {
        for y in 0..h {
            let row_start = y.saturating_mul(row_pitch);
            if row_start >= data.len() {
                break;
            }
            let avail_px = ((data.len() - row_start) / 4).min(w);
            let s_row = &data[row_start..row_start + avail_px * 4];
            let d_start = y * dst_row_bytes;
            let d_row = &mut pixels[d_start..d_start + avail_px * 4];
            for (sp, dp) in s_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(d_row.as_chunks_mut::<4>().0.iter_mut())
            {
                let packed = u32::from_le_bytes([sp[0], sp[1], sp[2], sp[3]]);
                let r10 = packed & 0x3FF;
                let g10 = (packed >> 10) & 0x3FF;
                let b10 = (packed >> 20) & 0x3FF;
                dp[0] = ((r10 * 255 + 511) / 1023) as u8;
                dp[1] = ((g10 * 255 + 511) / 1023) as u8;
                dp[2] = ((b10 * 255 + 511) / 1023) as u8;
                dp[3] = 255;
            }
        }
        return Ok(RgbaBuffer {
            width,
            height,
            pixels,
        });
    }

    Err(format!("unsupported DXGI surface format: {format:?}"))
}

fn read_texture_to_rgba(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    src_tex: &ID3D11Texture2D,
    desc: &MonitorDescriptor,
) -> Result<RgbaBuffer, String> {
    let mut tex_desc = D3D11_TEXTURE2D_DESC::default();
    unsafe {
        src_tex.GetDesc(&mut tex_desc);
    }
    if tex_desc.Width != desc.width || tex_desc.Height != desc.height {
        return Err(format!(
            "DXGI surface {}x{} mismatches monitor {}x{} (rotated/scaled), falling back to GDI",
            tex_desc.Width, tex_desc.Height, desc.width, desc.height
        ));
    }

    let staging_desc = D3D11_TEXTURE2D_DESC {
        Width: tex_desc.Width,
        Height: tex_desc.Height,
        MipLevels: 1,
        ArraySize: 1,
        Format: tex_desc.Format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };

    let mut staging_tex: Option<ID3D11Texture2D> = None;
    unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging_tex)) }
        .map_err(|e| format!("CreateTexture2D(staging) failed: {e}"))?;
    let staging = staging_tex.ok_or_else(|| "CreateTexture2D returned None".to_string())?;

    let src_res: ID3D11Resource = src_tex
        .cast()
        .map_err(|e| format!("src ID3D11Resource cast failed: {e}"))?;
    let dst_res: ID3D11Resource = staging
        .cast()
        .map_err(|e| format!("dst ID3D11Resource cast failed: {e}"))?;

    unsafe {
        context.CopyResource(&dst_res, &src_res);
    }

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&dst_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
        .map_err(|e| format!("ID3D11DeviceContext::Map failed: {e}"))?;
    let _map_guard = MappedTextureGuard {
        ctx: context,
        res: &dst_res,
    };

    let row_pitch = mapped.RowPitch as usize;
    let total_bytes = row_pitch
        .checked_mul(tex_desc.Height as usize)
        .ok_or_else(|| "mapped texture size overflow".to_string())?;
    let slice = unsafe { std::slice::from_raw_parts(mapped.pData as *const u8, total_bytes) };

    convert_mapped_frame(
        slice,
        tex_desc.Width,
        tex_desc.Height,
        row_pitch,
        tex_desc.Format,
    )
}

fn capture_with_device(
    output: &IDXGIOutput,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    desc: &MonitorDescriptor,
) -> Result<RgbaBuffer, String> {
    let dupl = create_duplication(output, device)?;

    for _attempt in 0..3 {
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut desktop_res: Option<IDXGIResource> = None;

        match unsafe { dupl.AcquireNextFrame(30, &mut frame_info, &mut desktop_res) } {
            Ok(()) => {
                let _frame_guard = DuplFrameGuard { dupl: &dupl };
                if frame_info.AccumulatedFrames == 0 || frame_info.LastPresentTime == 0 {
                    continue;
                }
                let Some(resource) = desktop_res else {
                    continue;
                };
                let src_tex: ID3D11Texture2D = resource
                    .cast()
                    .map_err(|e| format!("ID3D11Texture2D cast failed: {e}"))?;
                return read_texture_to_rgba(device, context, &src_tex, desc);
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
            Err(e) => return Err(format!("AcquireNextFrame failed: {e}")),
        }
    }

    Err("timed out acquiring valid non-empty DXGI frame".to_string())
}

/// Captures a single valid frame via DXGI Desktop Duplication, reusing the process-wide shared
/// BGRA `ID3D11Device` when its backing DXGI adapter matches the target monitor (falling back to a
/// transient per-adapter device on hybrid multi-GPU outputs). Skips cursor-only / uninitialized
/// black frames (`AccumulatedFrames == 0 || LastPresentTime == 0`) so callers fall back cleanly to
/// GDI `BitBlt` instead of showing black.
pub(crate) fn capture_monitor_dxgi(desc: &MonitorDescriptor) -> Result<RgbaBuffer, String> {
    let matched = find_matching_output(&desc.device_name)?;
    let (device, context, used_shared) =
        acquire_dxgi_device(&matched.adapter, matched.adapter_luid)?;
    let result = capture_with_device(&matched.output, &device, &context, desc);
    if result.is_err()
        && used_shared
        && unsafe { device.GetDeviceRemovedReason() }.is_err()
    {
        invalidate_shared_bgra_d3d11_device();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P2020,
    };

    #[test]
    fn hdr_transfer_function_detection_matches_rustpin() {
        assert!(is_hdr_color_space(DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709));
        assert!(is_hdr_color_space(DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020));
        assert!(!is_hdr_color_space(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709));
        assert!(!is_hdr_color_space(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P2020));
    }

    #[test]
    fn likely_black_frame_detector_flags_black_and_passes_content() {
        let black = RgbaBuffer::new_filled(64, 64, [0, 0, 0, 255]);
        assert!(is_likely_black_frame(&black));
        let mut non_black = black;
        non_black.set_pixel(0, 0, [12, 34, 56, 255]);
        assert!(!is_likely_black_frame(&non_black));
    }

    #[test]
    fn convert_mapped_frame_handles_bgra_rgba_and_rgb10a2_with_row_padding() {
        // 2x2 with row_pitch = 12 (4 bytes padding per row).
        let mut bgra = vec![0u8; 24];
        bgra[0..4].copy_from_slice(&[10, 20, 30, 0]);
        bgra[4..8].copy_from_slice(&[40, 50, 60, 0]);
        bgra[12..16].copy_from_slice(&[70, 80, 90, 0]);
        bgra[16..20].copy_from_slice(&[100, 110, 120, 0]);

        let out_bgra =
            convert_mapped_frame(&bgra, 2, 2, 12, DXGI_FORMAT_B8G8R8A8_UNORM).unwrap();
        assert_eq!(out_bgra.pixel_at(0, 0), Some([30, 20, 10, 255]));
        assert_eq!(out_bgra.pixel_at(1, 0), Some([60, 50, 40, 255]));
        assert_eq!(out_bgra.pixel_at(0, 1), Some([90, 80, 70, 255]));
        assert_eq!(out_bgra.pixel_at(1, 1), Some([120, 110, 100, 255]));

        let out_rgba =
            convert_mapped_frame(&bgra, 2, 2, 12, DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
        assert_eq!(out_rgba.pixel_at(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(out_rgba.pixel_at(1, 1), Some([100, 110, 120, 255]));

        let packed_white: u32 = 0x3FF | (0x3FF << 10) | (0x3FF << 20);
        let mut r10 = vec![0u8; 12];
        r10[0..4].copy_from_slice(&packed_white.to_le_bytes());
        r10[4..8].copy_from_slice(&0u32.to_le_bytes());
        let out_r10 =
            convert_mapped_frame(&r10, 2, 1, 12, DXGI_FORMAT_R10G10B10A2_UNORM).unwrap();
        assert_eq!(out_r10.pixel_at(0, 0), Some([255, 255, 255, 255]));
        assert_eq!(out_r10.pixel_at(1, 0), Some([0, 0, 0, 255]));
    }

    #[test]
    fn shared_device_reuse_for_dxgi_output_enforces_same_adapter_luid() {
        let igpu = pack_adapter_luid(0, 0x8086_0001);
        let dgpu = pack_adapter_luid(0, 0x10DE_0002);
        assert!(can_reuse_shared_device_for_output(Some(igpu), Some(igpu)));
        assert!(!can_reuse_shared_device_for_output(Some(dgpu), Some(igpu)));
        assert!(!can_reuse_shared_device_for_output(None, Some(igpu)));
        assert!(!can_reuse_shared_device_for_output(Some(igpu), None));
        assert!(!can_reuse_shared_device_for_output(None, None));
    }
}

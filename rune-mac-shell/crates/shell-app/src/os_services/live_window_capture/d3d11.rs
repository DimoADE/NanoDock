//! D3D11 BGRA shared device delegation, WinRT device wrapping, WGC pool sizing, and
//! staging-texture allocation helpers.

use shell_win32::d3d11_shared;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows_core::Interface;

pub(super) fn enable_d3d11_multithread(device: &ID3D11Device) {
    d3d11_shared::enable_d3d11_multithread(device);
}

/// Packs a Win32 DXGI adapter LUID `(HighPart, LowPart)` into a single comparable `u64`.
#[inline]
pub(crate) fn pack_adapter_luid(high: i32, low: u32) -> u64 {
    d3d11_shared::pack_adapter_luid(high, low)
}

/// Returns the DXGI adapter LUID currently published by Rune's D3D12 device, packed into `u64`.
#[inline]
pub(crate) fn current_target_adapter_luid() -> Option<u64> {
    rune::native_surface::windows::adapter_luid().map(|(high, low)| pack_adapter_luid(high, low))
}

#[cfg(test)]
pub(super) fn create_bgra_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    d3d11_shared::create_bgra_d3d11_device_for_luid(rune::native_surface::windows::adapter_luid())
}

pub(super) fn wrap_d3d11_as_winrt_device(device: &ID3D11Device) -> Result<IDirect3DDevice, String> {
    let dxgi_device: IDXGIDevice = device
        .cast()
        .map_err(|e| format!("ID3D11Device -> IDXGIDevice cast failed: {e}"))?;
    let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }
        .map_err(|e| format!("CreateDirect3D11DeviceFromDXGIDevice failed: {e}"))?;
    inspectable
        .cast::<IDirect3DDevice>()
        .map_err(|e| format!("IInspectable -> IDirect3DDevice cast failed: {e}"))
}

/// Cloneable handle to the process-wide shared BGRA D3D11 device, its immediate context, the
/// WinRT `IDirect3DDevice` wrapper used by WGC frame pools, and the Rune DXGI adapter LUID it
/// was aligned against at creation time.
#[derive(Clone)]
pub(crate) struct SharedD3d11Device {
    pub(crate) device: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
    pub(crate) wrapped: IDirect3DDevice,
    pub(crate) adapter_luid: Option<u64>,
}

// SAFETY: The shared device is created with `SetMultithreadProtected(true)` (D3D10/D3D11
// multithread protection) so concurrent access to the immediate context is serialized by the
// runtime, and the WinRT `IDirect3DDevice` is only consumed by free-threaded WGC frame pools.
unsafe impl Send for SharedD3d11Device {}
unsafe impl Sync for SharedD3d11Device {}

/// Returns the process-wide shared BGRA D3D11 device from `shell_win32::d3d11_shared` aligned
/// against Rune's active D3D12 adapter LUID, wrapped as a WinRT `IDirect3DDevice` for WGC.
pub(crate) fn shared_bgra_d3d11_device() -> Result<SharedD3d11Device, String> {
    let base = d3d11_shared::shared_bgra_d3d11_device_for_luid(
        rune::native_surface::windows::adapter_luid(),
    )?;
    let wrapped = wrap_d3d11_as_winrt_device(&base.device)?;
    Ok(SharedD3d11Device {
        device: base.device,
        context: base.context,
        wrapped,
        adapter_luid: base.adapter_luid,
    })
}

pub(super) fn resolve_initial_pool_size(
    item: &GraphicsCaptureItem,
    hwnd: HWND,
) -> Result<SizeInt32, String> {
    if let Ok(sz) = item.Size()
        && sz.Width > 0
        && sz.Height > 0
    {
        return Ok(sz);
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
        let w = rc.right.saturating_sub(rc.left);
        let h = rc.bottom.saturating_sub(rc.top);
        if w > 0 && h > 0 {
            return Ok(SizeInt32 {
                Width: w,
                Height: h,
            });
        }
    }
    Err("target window has empty WGC capture dimensions".to_string())
}

pub(super) fn create_staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
) -> Option<ID3D11Texture2D> {
    let mut staging_opt = None;
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging_opt)) }.ok()?;
    staging_opt
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    #[test]
    fn find_dxgi_adapter_by_luid_resolves_primary_and_rejects_bogus() {
        assert!(d3d11_shared::find_dxgi_adapter_by_luid(i32::MAX, u32::MAX).is_none());
        if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
            && let Ok(first) = unsafe { factory.EnumAdapters1(0) }
            && let Ok(desc) = unsafe { first.GetDesc1() }
        {
            let found = d3d11_shared::find_dxgi_adapter_by_luid(
                desc.AdapterLuid.HighPart,
                desc.AdapterLuid.LowPart,
            );
            assert!(found.is_some(), "must resolve an enumerated DXGI adapter LUID");
        }
    }

    #[test]
    fn create_bgra_d3d11_device_succeeds_with_luid_fallback() {
        let (_dev, _ctx) = create_bgra_d3d11_device().expect("D3D11 device creation");
    }

    #[test]
    fn shared_device_reuse_requires_healthy_device_and_matching_adapter_luid() {
        let luid_a = Some(pack_adapter_luid(0, 0x10DE_0001));
        let luid_b = Some(pack_adapter_luid(1, 0x8086_0002));
        assert!(d3d11_shared::should_reuse_shared_device(true, None, None));
        assert!(d3d11_shared::should_reuse_shared_device(true, luid_a, luid_a));
        assert!(!d3d11_shared::should_reuse_shared_device(true, None, luid_a));
        assert!(!d3d11_shared::should_reuse_shared_device(true, luid_a, None));
        assert!(!d3d11_shared::should_reuse_shared_device(true, luid_a, luid_b));
        assert!(!d3d11_shared::should_reuse_shared_device(false, luid_a, luid_a));
    }
}

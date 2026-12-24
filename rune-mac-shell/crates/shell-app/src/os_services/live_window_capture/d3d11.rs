//! D3D11 BGRA device creation, multithread protection, WinRT device wrapping, WGC pool sizing,
//! and staging-texture allocation helpers.

use std::sync::{Mutex, OnceLock};

use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::SizeInt32;
use windows::Graphics::Capture::GraphicsCaptureItem;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIFactory1};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows_core::Interface;

pub(super) fn enable_d3d11_multithread(device: &ID3D11Device) {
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

/// Packs a Win32 DXGI adapter LUID `(HighPart, LowPart)` into a single comparable `u64`.
#[inline]
pub(crate) fn pack_adapter_luid(high: i32, low: u32) -> u64 {
    ((high as u32 as u64) << 32) | u64::from(low)
}

/// Returns the DXGI adapter LUID currently published by Rune's D3D12 device, packed into `u64`.
#[inline]
pub(crate) fn current_target_adapter_luid() -> Option<u64> {
    rune::native_surface::windows::adapter_luid().map(|(high, low)| pack_adapter_luid(high, low))
}

/// Pure policy deciding whether an existing process-wide D3D11 device may be reused.
#[inline]
fn should_reuse_shared_device(
    device_ok: bool,
    cached_luid: Option<u64>,
    current_luid: Option<u64>,
) -> bool {
    device_ok && cached_luid == current_luid
}

#[cfg(test)]
pub(super) fn create_bgra_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    create_bgra_d3d11_device_for_luid(rune::native_surface::windows::adapter_luid())
}

fn create_bgra_d3d11_device_for_luid(
    target_luid: Option<(i32, u32)>,
) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
    let mut last_err = String::new();

    // Prefer the exact DXGI adapter Rune's D3D12 device is presenting on (`adapter_luid()` returns
    // `(HighPart, LowPart)`) so zero-copy shared NT handles work reliably on dual-GPU laptops.
    if let Some((high, low)) = target_luid
        && let Some(adapter) = find_dxgi_adapter_by_luid(high, low)
    {
        let mut dev_opt: Option<ID3D11Device> = None;
        let mut ctx_opt: Option<ID3D11DeviceContext> = None;
        let res = unsafe {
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
        };
        match res {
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
        let res = unsafe {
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
        };
        match res {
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

static SHARED_D3D11_DEVICE: OnceLock<Mutex<Option<SharedD3d11Device>>> = OnceLock::new();

fn shared_device_slot() -> &'static Mutex<Option<SharedD3d11Device>> {
    SHARED_D3D11_DEVICE.get_or_init(|| Mutex::new(None))
}

/// Returns the process-wide shared BGRA D3D11 device, creating it on first use and transparently
/// recreating it if the previous device was lost (`GetDeviceRemovedReason` failed) or Rune's
/// active D3D12 adapter LUID changed (including `None -> Some(luid)` after startup initialization).
pub(crate) fn shared_bgra_d3d11_device() -> Result<SharedD3d11Device, String> {
    let target_luid_pair = rune::native_surface::windows::adapter_luid();
    let target_luid = target_luid_pair.map(|(high, low)| pack_adapter_luid(high, low));
    let mut guard = shared_device_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.as_ref() {
        let device_ok = unsafe { existing.device.GetDeviceRemovedReason() }.is_ok();
        if should_reuse_shared_device(device_ok, existing.adapter_luid, target_luid) {
            return Ok(existing.clone());
        }
        // Device lost or adapter LUID changed: drop the stale device before recreating so driver
        // resources are released and shared NT handles match Rune's active D3D12 adapter.
        *guard = None;
    }
    let (device, context) = create_bgra_d3d11_device_for_luid(target_luid_pair)?;
    let wrapped = wrap_d3d11_as_winrt_device(&device)?;
    let shared = SharedD3d11Device {
        device,
        context,
        wrapped,
        adapter_luid: target_luid,
    };
    *guard = Some(shared.clone());
    Ok(shared)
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

    #[test]
    fn find_dxgi_adapter_by_luid_resolves_primary_and_rejects_bogus() {
        assert!(find_dxgi_adapter_by_luid(i32::MAX, u32::MAX).is_none());
        if let Ok(factory) = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
            && let Ok(first) = unsafe { factory.EnumAdapters1(0) }
            && let Ok(desc) = unsafe { first.GetDesc1() }
        {
            let found =
                find_dxgi_adapter_by_luid(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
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
        assert!(should_reuse_shared_device(true, None, None));
        assert!(should_reuse_shared_device(true, luid_a, luid_a));
        assert!(!should_reuse_shared_device(true, None, luid_a));
        assert!(!should_reuse_shared_device(true, luid_a, None));
        assert!(!should_reuse_shared_device(true, luid_a, luid_b));
        assert!(!should_reuse_shared_device(false, luid_a, luid_a));
    }
}

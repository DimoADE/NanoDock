//! Process-wide shared multithreaded BGRA `ID3D11Device` facility.
//!
//! Centralizes D3D11 BGRA device creation, `SetMultithreadProtected(true)` configuration, DXGI
//! adapter LUID alignment, device-removed recovery, and explicit idle `IDXGIDevice3::Trim()` so
//! `live_window_capture` (WGC / Dock backdrop / Stage Manager / Genie) and `shell-capture` (DXGI
//! Desktop Duplication) share a single hardware `ID3D11Device` instead of spawning redundant
//! driver devices and worker thread pools.

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIDevice3, IDXGIFactory1,
};
use windows_core::Interface;

/// Cloneable handle to the process-wide shared BGRA D3D11 device and its immediate context.
#[derive(Clone)]
pub struct SharedD3d11Device {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    /// Packed `(HighPart, LowPart)` LUID requested by the caller that initialized this cached
    /// device (`None` when created against the default adapter).
    pub adapter_luid: Option<u64>,
    /// Packed `(HighPart, LowPart)` LUID of the actual DXGI adapter backing `device`.
    pub actual_adapter_luid: Option<u64>,
}

// SAFETY: Every `SharedD3d11Device` is created with `SetMultithreadProtected(true)` (via
// `ID3D10Multithread` or `ID3D11Multithread`), so concurrent immediate-context calls are serialized
// by the D3D11 runtime and COM reference counting is thread-safe.
unsafe impl Send for SharedD3d11Device {}
unsafe impl Sync for SharedD3d11Device {}

static SHARED_D3D11_DEVICE: Mutex<Option<SharedD3d11Device>> = Mutex::new(None);

/// Packs a Win32 DXGI adapter LUID `(HighPart, LowPart)` into a single comparable `u64`.
#[inline]
#[must_use]
pub fn pack_adapter_luid(high: i32, low: u32) -> u64 {
    ((high as u32 as u64) << 32) | u64::from(low)
}

/// Pure policy deciding whether an existing process-wide D3D11 device may be reused for a caller
/// targeting `current_luid`.
#[inline]
#[must_use]
pub fn should_reuse_shared_device(
    device_ok: bool,
    cached_luid: Option<u64>,
    current_luid: Option<u64>,
) -> bool {
    device_ok && cached_luid == current_luid
}

/// Pure policy deciding whether an existing healthy shared D3D11 device whose physical DXGI adapter
/// has LUID `actual_adapter_luid` can back an output attached to `required_adapter_luid` (e.g.
/// DXGI Desktop Duplication, which requires the device and `IDXGIOutput` to share an adapter).
#[inline]
#[must_use]
pub fn should_reuse_shared_device_for_adapter(
    device_ok: bool,
    actual_adapter_luid: Option<u64>,
    required_adapter_luid: u64,
) -> bool {
    device_ok && actual_adapter_luid == Some(required_adapter_luid)
}

/// Enables D3D11 multithread protection on `device` (`ID3D10Multithread`, with `ID3D11Multithread`
/// and immediate-context fallbacks).
pub fn enable_d3d11_multithread(device: &ID3D11Device) {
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

/// Enumerates DXGI adapters to find the `IDXGIAdapter` matching `(high, low)`.
pub fn find_dxgi_adapter_by_luid(high: i32, low: u32) -> Option<IDXGIAdapter> {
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

/// Queries the packed DXGI adapter LUID backing an existing `ID3D11Device`.
pub fn query_device_adapter_luid(device: &ID3D11Device) -> Option<u64> {
    let dxgi_device: IDXGIDevice = device.cast().ok()?;
    let adapter = unsafe { dxgi_device.GetAdapter() }.ok()?;
    let desc = unsafe { adapter.GetDesc() }.ok()?;
    Some(pack_adapter_luid(
        desc.AdapterLuid.HighPart,
        desc.AdapterLuid.LowPart,
    ))
}

/// Creates a standalone multithread-protected BGRA `ID3D11Device` + immediate context, preferring
/// `target_luid` when specified and falling back to default hardware / WARP adapters.
pub fn create_bgra_d3d11_device_for_luid(
    target_luid: Option<(i32, u32)>,
) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1];
    let mut last_err = String::new();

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

/// Returns the process-wide shared BGRA `ID3D11Device`, creating it lazily on first use and
/// transparently recreating it if the cached device was removed (`GetDeviceRemovedReason` failed)
/// or the requested `target_luid` changed.
pub fn shared_bgra_d3d11_device_for_luid(
    target_luid: Option<(i32, u32)>,
) -> Result<SharedD3d11Device, String> {
    let packed_target = target_luid.map(|(high, low)| pack_adapter_luid(high, low));
    let mut guard = SHARED_D3D11_DEVICE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = guard.as_ref() {
        let device_ok = unsafe { existing.device.GetDeviceRemovedReason() }.is_ok();
        if should_reuse_shared_device(device_ok, existing.adapter_luid, packed_target) {
            return Ok(existing.clone());
        }
        // Device lost or adapter LUID changed: drop the stale device before recreating so driver
        // resources are released cleanly before initializing the replacement.
        *guard = None;
    }
    let (device, context) = create_bgra_d3d11_device_for_luid(target_luid)?;
    let actual_adapter_luid = query_device_adapter_luid(&device);
    let shared = SharedD3d11Device {
        device,
        context,
        adapter_luid: packed_target,
        actual_adapter_luid,
    };
    *guard = Some(shared.clone());
    Ok(shared)
}

/// Returns a clone of the currently cached healthy shared BGRA `ID3D11Device` without creating one.
/// If the cached device has been removed (TDR), it is cleared and `None` is returned.
pub fn cached_shared_bgra_d3d11_device() -> Option<SharedD3d11Device> {
    let mut guard = SHARED_D3D11_DEVICE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let stale = match guard.as_ref() {
        Some(existing) if unsafe { existing.device.GetDeviceRemovedReason() }.is_ok() => {
            return Some(existing.clone());
        }
        Some(_) => guard.take(),
        None => None,
    };
    drop(guard);
    drop(stale);
    None
}

/// Drops the cached process-wide shared BGRA `ID3D11Device` (for TDR / device-lost recovery).
pub fn invalidate_shared_bgra_d3d11_device() {
    let stale = {
        let mut guard = SHARED_D3D11_DEVICE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    drop(stale);
}

/// Invokes `IDXGIDevice3::Trim()` on the cached shared BGRA `ID3D11Device` if and only if one is
/// already initialized and healthy. Never eagerly creates a device.
///
/// Returns `true` when `Trim()` was invoked on a live cached device, `false` otherwise.
pub fn trim_shared_bgra_d3d11_device() -> bool {
    if crate::is_process_shutting_down() {
        return false;
    }
    let (live_device, stale) = {
        let mut guard = SHARED_D3D11_DEVICE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(existing) if unsafe { existing.device.GetDeviceRemovedReason() }.is_ok() => {
                (Some(existing.device.clone()), None)
            }
            Some(_) => (None, guard.take()),
            None => (None, None),
        }
    };
    drop(stale);
    let Some(device) = live_device else {
        return false;
    };
    let Ok(dxgi3) = device.cast::<IDXGIDevice3>() else {
        return false;
    };
    unsafe {
        dxgi3.Trim();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes tests that mutate or observe the process-global `SHARED_D3D11_DEVICE` cache.
    static TEST_SERIAL_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn pack_adapter_luid_and_reuse_policy_handle_match_mismatch_and_device_removed() {
        assert_eq!(pack_adapter_luid(0, 0x10DE_0001), 0x0000_0000_10DE_0001);
        assert_eq!(pack_adapter_luid(-1, 1), 0xFFFF_FFFF_0000_0001);

        let luid_a = Some(pack_adapter_luid(0, 0x10DE_0001));
        let luid_b = Some(pack_adapter_luid(1, 0x8086_0002));
        assert!(should_reuse_shared_device(true, None, None));
        assert!(should_reuse_shared_device(true, luid_a, luid_a));
        assert!(!should_reuse_shared_device(true, None, luid_a));
        assert!(!should_reuse_shared_device(true, luid_a, None));
        assert!(!should_reuse_shared_device(true, luid_a, luid_b));
        assert!(!should_reuse_shared_device(false, luid_a, luid_a));
        assert!(!should_reuse_shared_device(false, None, None));

        let req_a = pack_adapter_luid(0, 0x10DE_0001);
        let req_b = pack_adapter_luid(1, 0x8086_0002);
        assert!(should_reuse_shared_device_for_adapter(true, Some(req_a), req_a));
        assert!(!should_reuse_shared_device_for_adapter(true, Some(req_a), req_b));
        assert!(!should_reuse_shared_device_for_adapter(true, None, req_a));
        assert!(!should_reuse_shared_device_for_adapter(false, Some(req_a), req_a));
    }

    #[test]
    fn trim_shared_bgra_d3d11_device_returns_false_without_allocating_when_uninitialized() {
        let _serial = TEST_SERIAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_shared_bgra_d3d11_device();

        assert!(
            !trim_shared_bgra_d3d11_device(),
            "trim must return false when no shared device is cached"
        );
        assert!(
            cached_shared_bgra_d3d11_device().is_none(),
            "trim must never eagerly allocate a D3D11 device"
        );
    }

    #[test]
    fn shared_bgra_d3d11_device_for_luid_reuses_identical_com_pointer_and_invalidates() {
        let _serial = TEST_SERIAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        invalidate_shared_bgra_d3d11_device();

        let first = shared_bgra_d3d11_device_for_luid(None)
            .expect("D3D11 hardware or WARP shared device creation");
        let second = shared_bgra_d3d11_device_for_luid(None)
            .expect("repeated shared device lookup must succeed");

        assert_eq!(
            first.device.as_raw(),
            second.device.as_raw(),
            "repeated calls with matching LUID must return identical ID3D11Device COM pointer"
        );
        assert_eq!(
            first.context.as_raw(),
            second.context.as_raw(),
            "repeated calls with matching LUID must return identical ID3D11DeviceContext COM pointer"
        );
        assert!(
            first.actual_adapter_luid.is_some(),
            "created device must report its backing DXGI adapter LUID"
        );
        assert!(
            trim_shared_bgra_d3d11_device(),
            "trim must succeed once a shared device is initialized"
        );

        invalidate_shared_bgra_d3d11_device();
        assert!(
            cached_shared_bgra_d3d11_device().is_none(),
            "invalidate must clear the process-wide cached device"
        );
        drop(first);
        drop(second);

        let recreated = shared_bgra_d3d11_device_for_luid(None)
            .expect("device must recreate cleanly after invalidation");
        assert!(recreated.actual_adapter_luid.is_some());
        drop(recreated);
        invalidate_shared_bgra_d3d11_device();
    }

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
}

//! Thread-local WinRT `DispatcherQueue` / `Compositor` / `ID2D1Factory` initialization and LIFO cleanup.

use std::cell::RefCell;
#[cfg(test)]
use std::cell::Cell;
use std::mem::size_of;

use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::Win32::Foundation::{HWND, TRUE};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_MULTI_THREADED, D2D1CreateFactory, ID2D1Factory,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
    DispatcherQueueOptions,
};
use windows::UI::Composition::Compositor;
use windows_core::BOOL;

use crate::{CompositorError, Result};

thread_local! {
    static DISPATCHER_QUEUE: RefCell<Option<DispatcherQueueController>> = const { RefCell::new(None) };
    static SHARED_COMPOSITOR: RefCell<Option<Compositor>> = const { RefCell::new(None) };
    static SHARED_D2D_FACTORY: RefCell<Option<ID2D1Factory>> = const { RefCell::new(None) };
}

pub(super) fn shared_compositor() -> Result<Compositor> {
    if let Some(existing) = SHARED_COMPOSITOR.with(|cell| cell.borrow().clone()) {
        return Ok(existing);
    }
    let compositor =
        Compositor::new().map_err(|e| CompositorError::win32("Compositor::new", e.to_string()))?;
    SHARED_COMPOSITOR.with(|cell| *cell.borrow_mut() = Some(compositor.clone()));
    Ok(compositor)
}

pub(super) fn shared_d2d_factory() -> std::result::Result<ID2D1Factory, windows_core::Error> {
    if let Some(existing) = SHARED_D2D_FACTORY.with(|cell| cell.borrow().clone()) {
        return Ok(existing);
    }
    // SAFETY: `D2D1CreateFactory` with `None` options is safe on any thread.
    let factory =
        unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_MULTI_THREADED, None) }?;
    SHARED_D2D_FACTORY.with(|cell| *cell.borrow_mut() = Some(factory.clone()));
    Ok(factory)
}

/// Releases the calling thread's cached WinRT `Compositor`, `ID2D1Factory`, and
/// `DispatcherQueueController` in reverse creation order.
///
/// Must be called strictly before `OleUninitialize()` / `CoUninitialize()` tears down the UI
/// thread's STA apartment so thread-exit TLS destructors never call `Release()` on a torn-down
/// COM apartment.
pub fn release_thread_backdrop_state() {
    let _ = SHARED_COMPOSITOR.try_with(|cell| {
        if let Some(compositor) = cell.borrow_mut().take() {
            let _ = compositor.Close();
        }
    });
    let _ = SHARED_D2D_FACTORY.try_with(|cell| {
        let _ = cell.borrow_mut().take();
    });
    let _ = DISPATCHER_QUEUE.try_with(|cell| {
        let _ = cell.borrow_mut().take();
    });
}

/// Ensures the calling UI thread has a WinRT `DispatcherQueue` required by `Compositor::new()`.
///
/// Reuses any existing thread queue (`DispatcherQueue::GetForCurrentThread()`), calls the official
/// `Win32::System::WinRT::CreateDispatcherQueueController` binding, and cleanly handles
/// `RPC_E_WRONG_THREAD` / COM-apartment mismatches without ever panicking.
pub(super) fn ensure_dispatcher_queue() -> Result<()> {
    if DISPATCHER_QUEUE.with(|cell| cell.borrow().is_some()) {
        return Ok(());
    }
    if DispatcherQueue::GetForCurrentThread().is_ok() {
        return Ok(());
    }

    // SAFETY: Calls the documented WinRT `CreateDispatcherQueueController` API to bind a
    // `DispatcherQueue` to the current UI thread.
    unsafe {
        // Try `DQTAT_COM_NONE` first (winit/Rune already initialized COM on the UI thread);
        // if that fails (e.g. uninitialized thread or apartment mismatch), retry with STA.
        let mut last_err = None;
        for apartment_type in [DQTAT_COM_NONE, DQTAT_COM_STA] {
            let options = DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: apartment_type,
            };
            match CreateDispatcherQueueController(options) {
                Ok(controller) => {
                    DISPATCHER_QUEUE.with(|cell| *cell.borrow_mut() = Some(controller));
                    return Ok(());
                }
                Err(err) => {
                    // Another component may have raced or already registered a thread queue.
                    if DispatcherQueue::GetForCurrentThread().is_ok() {
                        return Ok(());
                    }
                    last_err = Some(err);
                }
            }
        }

        let detail = last_err
            .map(|err| err.to_string())
            .unwrap_or_else(|| "unknown error".to_string());
        Err(CompositorError::win32(
            "CreateDispatcherQueueController",
            detail,
        ))
    }
}

/// Environment variable allowing users or diagnostics to force-disable DirectComposition
/// `HostBackdropBrush` (e.g. on problematic iGPU drivers) and fall back to opaque/matte UI glass.
pub(super) const DISABLE_HOST_BACKDROP_ENV: &str = "NANODOCK_DISABLE_HOST_BACKDROP";

#[cfg(test)]
thread_local! {
    static TEST_HOST_BACKDROP_SUPPORTED_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(super) fn set_test_host_backdrop_supported_override(val: Option<bool>) {
    TEST_HOST_BACKDROP_SUPPORTED_OVERRIDE.with(|cell| cell.set(val));
}

pub(super) fn parse_disable_host_backdrop_env(val: Option<&str>) -> bool {
    val.map(str::trim).is_some_and(|v| {
        v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    })
}

pub(super) fn is_host_backdrop_supported_for(
    win11_or_newer: bool,
    disable_env: Option<&str>,
) -> bool {
    win11_or_newer && !parse_disable_host_backdrop_env(disable_env)
}

/// Returns `true` when DirectComposition `HostBackdropBrush` is supported on the current OS
/// (Windows 11 Build >= 22000) and has not been force-disabled via
/// `NANODOCK_DISABLE_HOST_BACKDROP=1`.
///
/// On Windows 10 (where `DWMWA_USE_HOSTBACKDROPBRUSH` is unavailable and `CreateHostBackdropBrush`
/// renders a solid black backing on Win32 HWNDs) or when explicitly disabled, returns `false` so
/// controllers skip mounting a broken backdrop visual and the UI switches to a safe frosted base.
pub fn is_host_backdrop_supported() -> bool {
    #[cfg(test)]
    if let Some(override_val) = TEST_HOST_BACKDROP_SUPPORTED_OVERRIDE.with(Cell::get) {
        return override_val;
    }
    is_host_backdrop_supported_for(
        crate::window_style::is_win11_or_newer(),
        std::env::var(DISABLE_HOST_BACKDROP_ENV).ok().as_deref(),
    )
}

/// Calls `DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &enabled, 4)` on Windows 11
/// (Build 22000+), treating older Windows builds as a clean no-op.
pub(super) fn set_dwm_host_backdrop(hwnd: HWND, enabled: bool) -> Result<()> {
    if !crate::window_style::is_win11_or_newer() {
        return Ok(());
    }
    let value: BOOL = if enabled { TRUE } else { BOOL(0) };
    // SAFETY: `hwnd` is a validated top-level window; `value` is a 4-byte Win32 `BOOL`.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
        .map_err(|e| {
            CompositorError::win32(
                "DwmSetWindowAttribute(DWMWA_USE_HOSTBACKDROPBRUSH)",
                e.to_string(),
            )
        })
    }
}

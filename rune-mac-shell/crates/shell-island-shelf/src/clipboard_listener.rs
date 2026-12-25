//! Event-driven Win32 clipboard format listener (`HWND_MESSAGE` + `AddClipboardFormatListener`).
//!
//! Blocks at 0 Hz CPU inside `GetMessageW` until Windows delivers `WM_CLIPBOARDUPDATE` or the
//! service posts `WM_QUIT` / `WM_APP_WAKE`.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, PostThreadMessageW, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_APP, WM_CLIPBOARDUPDATE, WM_QUIT, WNDCLASSW,
};
use windows::core::w;

const WM_SHELF_WAKE: u32 = WM_APP + 0x41;

static LISTENER_CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();

unsafe extern "system" fn clipboard_listener_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Standard default message handler for message-only helper window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn ensure_listener_class() -> bool {
    *LISTENER_CLASS_REGISTERED.get_or_init(|| {
        // SAFETY: Registers a lightweight message-only window class once per process.
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(clipboard_listener_wndproc),
                hInstance: hinst.into(),
                lpszClassName: w!("NanoDockShelfClipListener"),
                ..Default::default()
            };
            RegisterClassW(&wc) != 0 || windows::Win32::Foundation::GetLastError().0 == 1410
        }
    })
}

/// Posts a lightweight wake message to the listener thread (no-op if not started).
pub(crate) fn wake_listener_thread(tid: &AtomicU32) {
    let raw_tid = tid.load(Ordering::Acquire);
    if raw_tid != 0 {
        // SAFETY: `PostThreadMessageW` with a valid thread ID and `WM_APP` constant is thread-safe.
        unsafe {
            let _ = PostThreadMessageW(raw_tid, WM_SHELF_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Posts `WM_QUIT` to terminate the listener thread's `GetMessageW` loop promptly.
pub(crate) fn stop_listener_thread(tid: &AtomicU32) {
    let raw_tid = tid.load(Ordering::Acquire);
    if raw_tid != 0 {
        // SAFETY: `PostThreadMessageW(WM_QUIT)` cleanly exits `GetMessageW`.
        unsafe {
            let _ = PostThreadMessageW(raw_tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

/// Runs a 0-Hz idle `HWND_MESSAGE` + `AddClipboardFormatListener` message pump until `running`
/// becomes `false`. Returns `true` if the OS listener was successfully installed and ran cleanly,
/// or `false` if window/listener registration failed so callers can fall back to `Condvar`.
pub(crate) fn run_os_clipboard_listener<F>(
    running: &Arc<AtomicBool>,
    listener_tid: &Arc<AtomicU32>,
    mut on_clipboard_event: F,
) -> bool
where
    F: FnMut(),
{
    if !ensure_listener_class() {
        return false;
    }
    let hwnd = unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("NanoDockShelfClipListener"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst.into()),
            None,
        )
    };
    let Ok(hwnd) = hwnd else {
        return false;
    };
    if hwnd.is_invalid() || hwnd.0.is_null() {
        return false;
    }

    if unsafe { AddClipboardFormatListener(hwnd) }.is_err() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return false;
    }

    let tid = unsafe { GetCurrentThreadId() };
    listener_tid.store(tid, Ordering::Release);

    // One initial capture pass so pre-existing non-sensitive clipboard text is captured when enabled.
    if running.load(Ordering::Acquire) {
        on_clipboard_event();
    }

    let mut msg = MSG::default();
    while running.load(Ordering::Acquire) {
        // SAFETY: Blocks at 0 Hz until `WM_CLIPBOARDUPDATE`, `WM_SHELF_WAKE`, or `WM_QUIT`.
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if status <= 0 {
            break;
        }
        if !running.load(Ordering::Acquire) {
            break;
        }
        if msg.message == WM_CLIPBOARDUPDATE || msg.message == WM_SHELF_WAKE {
            on_clipboard_event();
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    listener_tid.store(0, Ordering::Release);
    // SAFETY: Balanced teardown of `AddClipboardFormatListener` and `CreateWindowExW`.
    unsafe {
        let _ = RemoveClipboardFormatListener(hwnd);
        let _ = DestroyWindow(hwnd);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    #[test]
    fn os_clipboard_listener_installs_wakes_and_stops_at_zero_hz() {
        let running = Arc::new(AtomicBool::new(true));
        let tid = Arc::new(AtomicU32::new(0));
        let hits = Arc::new(AtomicUsize::new(0));

        let r2 = Arc::clone(&running);
        let t2 = Arc::clone(&tid);
        let h2 = Arc::clone(&hits);
        let handle = std::thread::spawn(move || {
            run_os_clipboard_listener(&r2, &t2, || {
                h2.fetch_add(1, Ordering::AcqRel);
            })
        });

        let deadline = Instant::now() + Duration::from_secs(2);
        while tid.load(Ordering::Acquire) == 0 && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_ne!(tid.load(Ordering::Acquire), 0, "listener thread must register");
        wake_listener_thread(&tid);
        let deadline2 = Instant::now() + Duration::from_secs(2);
        while hits.load(Ordering::Acquire) < 2 && Instant::now() < deadline2 {
            std::thread::yield_now();
        }
        assert!(hits.load(Ordering::Acquire) >= 2);

        running.store(false, Ordering::Release);
        stop_listener_thread(&tid);
        let ran_os = handle.join().expect("join listener");
        assert!(ran_os, "AddClipboardFormatListener must succeed on Windows");
    }
}

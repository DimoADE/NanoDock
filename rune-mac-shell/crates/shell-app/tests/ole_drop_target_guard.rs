//! Cross-layer integration test verifying `OleThreadGuard` (STA lock) blocks MTA COM hijacks
//! while allowing DirectComposition `HostBackdropController` and `OleDropTargetGuard` to coexist
//! cleanly on the same UI thread.

use std::sync::{Arc, Once};

use shell_compositor::{BackdropStyle, HostBackdropController, release_thread_backdrop_state};
use shell_win32::{DropZoneEffect, OleDropTargetGuard, OleThreadGuard};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RPC_E_CHANGED_MODE, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};
use windows::core::w;

#[test]
fn ole_thread_guard_blocks_mta_hijack_and_allows_backdrop_and_drop_target() {
    unsafe extern "system" fn test_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    static REG_ONCE: Once = Once::new();

    std::thread::spawn(|| {
        let _ole_main = OleThreadGuard::init().expect("OleThreadGuard::init");

        let mta_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert_eq!(
            mta_hr, RPC_E_CHANGED_MODE,
            "MTA hijack must fail with RPC_E_CHANGED_MODE after OleThreadGuard::init"
        );

        let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default() }.into();
        REG_ONCE.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_wnd_proc),
                hInstance: hinst,
                lpszClassName: w!("RuneOleDropTestWnd"),
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassW(&wc);
            }
        });

        let menubar_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("RuneOleDropTestWnd"),
                w!("MenuBarOleTest"),
                WS_POPUP,
                0,
                0,
                64,
                28,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("CreateWindowExW(menubar)")
        };
        let dock_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("RuneOleDropTestWnd"),
                w!("DockOleTest"),
                WS_POPUP,
                0,
                40,
                128,
                64,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("CreateWindowExW(dock)")
        };

        let menubar_backdrop = HostBackdropController::attach_with_style(
            menubar_hwnd.0 as isize,
            BackdropStyle::dock_and_menubar(),
        )
        .expect("menubar backdrop");
        let dock_drop = OleDropTargetGuard::register(
            dock_hwnd.0 as isize,
            Arc::new(|_| DropZoneEffect::None),
        )
        .expect("dock OleDropTargetGuard");
        let dock_backdrop = HostBackdropController::attach_with_style(
            dock_hwnd.0 as isize,
            BackdropStyle::dock_and_menubar(),
        )
        .expect("dock backdrop");

        drop(dock_backdrop);
        drop(dock_drop);
        drop(menubar_backdrop);
        unsafe {
            let _ = DestroyWindow(dock_hwnd);
            let _ = DestroyWindow(menubar_hwnd);
        }
        release_thread_backdrop_state();
        drop(_ole_main);
    })
    .join()
    .expect("ole_thread_guard test thread");
}

#[test]
fn rect_covers_monitor_distinguishes_fullscreen_from_menubar_maximized() {
    let mon = (0, 0, 2560, 1440);
    // True F11 / borderless fullscreen
    assert!(rect_covers_monitor((0, 0, 2560, 1440), mon));
    assert!(rect_covers_monitor((-8, -8, 2568, 1448), mon));
    // Maximized window below 28 DIP (42px @ 150% DPI) MenuBar work area (even with -8px DWM frame)
    assert!(!rect_covers_monitor((-8, 34, 2568, 1448), mon));
    // Maximized window above native taskbar
    assert!(!rect_covers_monitor((-8, -8, 2568, 1392), mon));

    let fg = get_foreground_info().hwnd;
    if fg != 0 {
        assert!(!is_primary_monitor_fullscreen(&[fg]));
    }
}


#[test]
fn fullscreen_candidate_rejects_tool_captioned_and_screenshot_overlays() {
    let mon = (0, 0, 2560, 1440);
    // True borderless game/video -> accepted
    assert!(is_fullscreen_window_candidate(
        "UnrealWindow",
        "game.exe",
        0x9600_0000, // WS_POPUP | WS_VISIBLE (no WS_CAPTION)
        0,
        mon,
        mon,
    ));
    // Window with WS_EX_TOOLWINDOW -> rejected
    assert!(!is_fullscreen_window_candidate(
        "Overlay",
        "app.exe",
        0x9600_0000,
        WS_EX_TOOLWINDOW.0,
        mon,
        mon,
    ));
    // Window retaining WS_CAPTION -> rejected
    assert!(!is_fullscreen_window_candidate(
        "Chrome_WidgetWin_1",
        "chrome.exe",
        0x16CF_0000 | WS_CAPTION.0,
        0,
        mon,
        mon,
    ));
    // Snipping Tool / PixPin / ScreenClippingHost -> rejected
    assert!(!is_fullscreen_window_candidate(
        "Windows.UI.Core.CoreWindow",
        "ScreenClippingHost.exe",
        0x9600_0000,
        0,
        mon,
        mon,
    ));
    assert!(!is_fullscreen_window_candidate(
        "Qt6Widget",
        "PixPin.exe",
        0x9600_0000,
        0,
        mon,
        mon,
    ));
}


#[test]
fn evaluate_fullscreen_monitor_ids_isolates_monitors_and_rejects_shell_and_maximized() {
    let mon1 = (0, 0, 2560, 1440);
    let mon2 = (2560, 0, 4480, 1080);

    let windows = vec![
        // Primary monitor: ordinary maximized browser (has WS_CAPTION) -> NOT fullscreen.
        FullscreenMonitorWindow {
            hwnd: 1,
            monitor_id: 0x100,
            class_name: "Chrome_WidgetWin_1",
            exe_name: "chrome.exe",
            style: 0x16CF_0000 | WS_CAPTION.0,
            ex_style: 0,
            window_rect: mon1,
            monitor_rect: mon1,
            is_own_process: false,
        },
        // Primary monitor: shell desktop wallpaper covering full monitor -> excluded.
        FullscreenMonitorWindow {
            hwnd: 2,
            monitor_id: 0x100,
            class_name: "WorkerW",
            exe_name: "explorer.exe",
            style: 0x9600_0000,
            ex_style: 0,
            window_rect: mon1,
            monitor_rect: mon1,
            is_own_process: false,
        },
        // Primary monitor: own-process fullscreen overlay -> excluded.
        FullscreenMonitorWindow {
            hwnd: 3,
            monitor_id: 0x100,
            class_name: "RuneShellOverlay",
            exe_name: "shell-app.exe",
            style: 0x9600_0000,
            ex_style: 0,
            window_rect: mon1,
            monitor_rect: mon1,
            is_own_process: true,
        },
        // Secondary monitor: true borderless fullscreen video player -> INCLUDED!
        FullscreenMonitorWindow {
            hwnd: 4,
            monitor_id: 0x200,
            class_name: "mpv",
            exe_name: "mpv.exe",
            style: 0x9600_0000,
            ex_style: 0,
            window_rect: mon2,
            monitor_rect: mon2,
            is_own_process: false,
        },
        // Secondary monitor: duplicate fullscreen window -> deduplicated.
        FullscreenMonitorWindow {
            hwnd: 5,
            monitor_id: 0x200,
            class_name: "UnrealWindow",
            exe_name: "game.exe",
            style: 0x9600_0000,
            ex_style: 0,
            window_rect: mon2,
            monitor_rect: mon2,
            is_own_process: false,
        },
    ];

    assert_eq!(evaluate_fullscreen_monitor_ids(&windows, &[]), vec![0x200]);
    // Ignoring both fullscreen HWNDs on monitor 2 yields empty set cleanly.
    assert!(evaluate_fullscreen_monitor_ids(&windows, &[4, 5]).is_empty());

    // Live call must not panic and must never misclassify own process.
    let _ = fullscreen_monitor_ids();
}

#[test]
fn detect_active_screenshot_overlay_handles_tools_and_exclusions() {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_TOPMOST;

    let mon1 = (0x100, (0, 0, 2560, 1440));
    let mon2 = (0x200, (2560, 0, 4480, 1080));
    let monitors = [mon1, mon2];

    let make_probe = |hwnd: isize,
                      class_name: &'static str,
                      exe_name: &'static str,
                      style: u32,
                      ex_style: u32,
                      rect: (i32, i32, i32, i32)| ScreenshotOverlayProbe {
        hwnd,
        is_visible: true,
        is_iconic: false,
        is_own_process: false,
        cloaked: 0,
        class_name,
        exe_name,
        style,
        ex_style,
        window_rect: rect,
        is_behind_desktop_or_wallpaper: false,
    };

    // 1. WeChat/Weixin topmost borderless Qt6 overlay -> detected!
    let wx = make_probe(
        10,
        "Qt662QWindowToolSaveBits",
        "Weixin.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0,
        mon1.1,
    );
    let res_wx = detect_active_screenshot_overlay(&[wx], &monitors, &[]);
    assert!(res_wx.active);
    assert_eq!(res_wx.primary_hwnd, 10);
    assert!(res_wx.is_topmost);
    assert_eq!(res_wx.covered_monitors, vec![0x100]);

    // 2. Multi-monitor spanning Snipaste / PixPin / ScreenClippingHost -> covers all spanned monitors!
    let span = make_probe(
        11,
        "Qt6Window",
        "Snipaste.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0,
        (0, 0, 4480, 1440),
    );
    let res_span = detect_active_screenshot_overlay(&[span], &monitors, &[]);
    assert!(res_span.active);
    assert_eq!(res_span.covered_monitors, vec![0x100, 0x200]);

    let pix = make_probe(
        12,
        "Qt6QWindowIcon",
        "PixPin.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0,
        mon1.1,
    );
    assert!(detect_active_screenshot_overlay(&[pix], &monitors, &[]).active);

    let win11_snip = make_probe(
        13,
        "Windows.UI.Core.CoreWindow",
        "ScreenClippingHost.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0,
        mon1.1,
    );
    assert!(detect_active_screenshot_overlay(&[win11_snip], &monitors, &[]).active);

    // 3. Non-topmost known screenshot overlay records `is_topmost == false` so overlays yield below it!
    let non_topmost_tool = make_probe(
        14,
        "wxScreenShotWnd",
        "QQScreenshot.exe",
        0x9600_0000,
        WS_EX_TOOLWINDOW.0,
        mon1.1,
    );
    let res_nontop = detect_active_screenshot_overlay(&[non_topmost_tool], &monitors, &[]);
    assert!(res_nontop.active);
    assert!(!res_nontop.is_topmost);
    assert_eq!(res_nontop.primary_hwnd, 14);

    // 4. Negative cases: WS_EX_TRANSPARENT, small pin sticker, WorkerW/Wallpaper Engine, captioned browser, own-process.
    let transparent_hud = make_probe(
        20,
        "Qt6Window",
        "Snipaste.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0 | WS_EX_TRANSPARENT.0,
        mon1.1,
    );
    let small_pin = make_probe(
        21,
        "Qt6Window",
        "Snipaste.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0,
        (200, 200, 520, 440),
    );
    let worker_w = make_probe(
        22,
        "WorkerW",
        "wallpaper64.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0,
        mon1.1,
    );
    let chrome = make_probe(
        23,
        "Chrome_WidgetWin_1",
        "chrome.exe",
        0x16CF_0000 | WS_CAPTION.0,
        WS_EX_APPWINDOW.0,
        mon1.1,
    );
    let mut own = make_probe(
        24,
        "RuneWindow",
        "shell-app.exe",
        0x9600_0000,
        WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0,
        mon1.1,
    );
    own.is_own_process = true;

    for exe in ["cs2.exe", "vlc.exe", "chrome.exe"] {
        let player = make_probe(25, "SDL_app", exe, 0, WS_EX_TOPMOST.0, mon1.1);
        assert!(!detect_active_screenshot_overlay(&[player], &monitors, &[]).active);
    }
    let neg = detect_active_screenshot_overlay(
        &[transparent_hud, small_pin, worker_w, chrome, own],
        &monitors,
        &[],
    );
    assert!(!neg.active);
    assert!(neg.covered_monitors.is_empty());
}

#[test]
fn weixin_qt5_screenshot_without_toolwindow_is_detected() {
    use windows::Win32::UI::WindowsAndMessaging::{WS_EX_TOPMOST, WS_THICKFRAME};

    // Captured from Weixin 4.2.1.56. Its Qt5 selection mask is TOPMOST without TOOLWINDOW.
    let monitor = (0, 0, 1920, 1080);
    let capture = ScreenshotOverlayProbe {
        hwnd: 10,
        is_visible: true,
        is_iconic: false,
        is_own_process: false,
        cloaked: 0,
        class_name: "Qt51514QWindowIcon",
        exe_name: "Weixin.exe",
        style: 0x9600_0000,
        ex_style: WS_EX_TOPMOST.0,
        window_rect: monitor,
        is_behind_desktop_or_wallpaper: false,
    };
    let monitors = [(0x100, monitor)];
    for exe_name in ["Weixin.exe", "WeChat.exe", "weixin.EXE"] {
        let probe = ScreenshotOverlayProbe { exe_name, ..capture.clone() };
        let state = detect_active_screenshot_overlay(&[probe], &monitors, &[]);
        assert!(state.active, "Qt5 capture from {exe_name} must yield shell overlays");
        assert_eq!(state.primary_hwnd, 10);
        assert!(state.is_topmost);
        assert_eq!(state.covered_monitors, vec![0x100]);
    }

    // Keep ordinary/captioned/resizable windows and other Qt applications out of capture mode.
    for probe in [
        ScreenshotOverlayProbe { style: capture.style | WS_CAPTION.0, ..capture.clone() },
        ScreenshotOverlayProbe { style: capture.style | WS_THICKFRAME.0, ..capture.clone() },
        ScreenshotOverlayProbe { style: 0x1600_0000, ..capture.clone() },
        ScreenshotOverlayProbe { ex_style: 0, ..capture.clone() },
        ScreenshotOverlayProbe { ex_style: WS_EX_TOPMOST.0 | WS_EX_TRANSPARENT.0, ..capture.clone() },
        ScreenshotOverlayProbe { is_visible: false, ..capture.clone() },
        ScreenshotOverlayProbe { cloaked: 1, ..capture.clone() },
        ScreenshotOverlayProbe { is_iconic: true, ..capture.clone() },
        ScreenshotOverlayProbe { exe_name: "vlc.exe", ..capture.clone() },
        ScreenshotOverlayProbe { exe_name: "QQ.exe", ..capture.clone() },
        ScreenshotOverlayProbe { class_name: "WeChatVideoWnd", ..capture.clone() },
        ScreenshotOverlayProbe { class_name: "QtQWindowIcon", ..capture.clone() },
        ScreenshotOverlayProbe { class_name: "Qt5QWindowIcon", ..capture.clone() },
        ScreenshotOverlayProbe { class_name: "Qt515aQWindowIcon", ..capture.clone() },
        ScreenshotOverlayProbe { window_rect: (100, 100, 900, 700), ..capture },
    ] {
        assert!(
            !detect_active_screenshot_overlay(std::slice::from_ref(&probe), &monitors, &[]).active,
            "ordinary window must not be treated as a capture mask: {probe:?}",
        );
    }
}

#[test]
fn weixin_qt5_screenshot_preserves_underlying_monitor_modes() {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_TOPMOST;

    // Cover both a primary display and a negative-coordinate secondary display.
    for monitor in [(0, 0, 1920, 1080), (-1920, 0, 0, 1080)] {
        let work = (monitor.0, monitor.1 + 35, monitor.2, monitor.3);
        let capture = MonitorWindowProbe {
            hwnd: 10,
            monitor_id: 0x100,
            is_visible: true,
            is_iconic: false,
            is_zoomed: false,
            is_foreground: true,
            is_own_process: false,
            cloaked: 0,
            class_name: "Qt51514QWindowIcon",
            exe_name: "Weixin.exe",
            style: 0x9600_0000,
            ex_style: WS_EX_TOPMOST.0,
            raw_window_rect: Some(monitor),
            frame_rect: monitor,
            monitor_rect: monitor,
            work_rect: work,
            is_behind_desktop_or_wallpaper: false,
        };
        let maximized = MonitorWindowProbe {
            hwnd: 20,
            is_foreground: false,
            is_zoomed: true,
            // The same Qt5 class is used by Weixin's ordinary maximized main window.
            style: 0x16CF_0000,
            ex_style: WS_EX_APPWINDOW.0,
            raw_window_rect: Some(work),
            frame_rect: work,
            ..capture.clone()
        };
        let other_monitor = (monitor.2, monitor.1, monitor.2 + 1920, monitor.3);
        let fullscreen = MonitorWindowProbe {
            hwnd: 30,
            monitor_id: 0x200,
            is_foreground: false,
            class_name: "WeChatVideoWnd",
            raw_window_rect: Some(other_monitor),
            frame_rect: other_monitor,
            monitor_rect: other_monitor,
            work_rect: other_monitor,
            // Genuine fullscreen windows from the same process must remain eligible.
            ..capture.clone()
        };
        for d3d_active in [false, true] {
            let modes = classify_monitor_window_modes(
                &[capture.clone(), maximized.clone(), fullscreen.clone()],
                d3d_active,
                None,
                &[],
            );
            assert_eq!(modes[&0x100], MonitorWindowMode::Win11MaximizedOrBottomSnap);
            assert_eq!(modes[&0x200], MonitorWindowMode::BorderlessFullscreen);
            let same_monitor_fullscreen = MonitorWindowProbe {
                monitor_id: capture.monitor_id,
                raw_window_rect: Some(monitor),
                frame_rect: monitor,
                monitor_rect: monitor,
                work_rect: work,
                ..fullscreen.clone()
            };
            let modes = classify_monitor_window_modes(
                &[capture.clone(), same_monitor_fullscreen], d3d_active, None, &[],
            );
            assert_eq!(modes[&0x100], MonitorWindowMode::BorderlessFullscreen);
        }
        assert!(!is_fullscreen_window_candidate(
            capture.class_name,
            capture.exe_name,
            capture.style,
            capture.ex_style,
            monitor,
            monitor,
        ));
        assert!(is_fullscreen_window_candidate(
            fullscreen.class_name,
            fullscreen.exe_name,
            fullscreen.style,
            fullscreen.ex_style,
            other_monitor,
            other_monitor,
        ));
    }
}


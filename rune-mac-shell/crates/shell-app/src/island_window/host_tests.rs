//! Regression tests for NanoIsland host thread-safety and lock-free background hook dispatch.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use shell_ui::island::{IslandHudKind, NanoIslandState};

use super::controller::NanoIslandController;
use super::host::wire_island_callbacks_and_hooks;
use super::tests::build_test_runtime;

#[test]
fn push_hud_and_background_hooks_never_block_on_controller_mutex() {
    let rt = build_test_runtime();
    let _ = rt.commit_settings(|cfg| {
        cfg.preferences.island.enabled = true;
        cfg.preferences.island.show_system_hud = true;
    });
    let ctrl_arc = Arc::new(Mutex::new(NanoIslandController::new(true)));
    let app = rune::App::new(rune::AppSpec::new(
        "test-hud-nonblocking",
        (420.0, 240.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let handle = app.handle();
    wire_island_callbacks_and_hooks(true, &rt, &handle, &ctrl_arc);

    // Enable island HUD visibility and hold the controller mutex on the current thread to simulate
    // the UI thread concurrently executing an island callback/reposition.
    let held_guard = {
        let mut guard = ctrl_arc.lock().expect("lock controller");
        let prefs = rt.island_preferences();
        guard.set_test_prefs(prefs);
        guard
    };

    // Background audio/device/telemetry threads MUST return immediately without acquiring
    // `Mutex<NanoIslandController>` (preventing AB-BA deadlocks with cross-thread `SetWindowPos`).
    let rt_bg = Arc::clone(&rt);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let handled = rt_bg.push_island_hud(
            IslandHudKind::Volume,
            "Volume".to_owned(),
            "75%".to_owned(),
            Some(0.75),
        );
        rt_bg.push_island_lyric(Some("Line 1".to_owned()));
        rt_bg.push_island_network(128.0, 64.0);
        rt_bg.sync_island_widget_trees();
        let _ = tx.send(handled);
    });
    let handled = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("background island hooks deadlocked waiting for controller mutex");
    assert!(handled);

    drop(held_guard);
    rt.shutdown_nano_island();
}

struct TestHwndGuard(windows::Win32::Foundation::HWND);

impl TestHwndGuard {
    fn create(title: &str) -> Self {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows::core::{PCWSTR, w};

        let title_w: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
        let hinst = unsafe { GetModuleHandleW(None) }.expect("module handle");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                PCWSTR(title_w.as_ptr()),
                WS_POPUP,
                -3200,
                -3200,
                320,
                200,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .expect("create hidden test hwnd");
        Self(hwnd)
    }

    fn raw(&self) -> isize {
        self.0.0 as isize
    }
}

impl Drop for TestHwndGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
        }
    }
}

#[test]
fn detached_pool_set_suppressed_restores_hit_regions_and_backdrop() {
    use std::sync::RwLock;
    use std::sync::atomic::{AtomicBool, AtomicIsize};

    use shell_compositor::island_surface::IslandSurfaceController;
    use shell_compositor::{BackdropStyle, RectPx};
    use shell_ui::island::IslandStyleMode;
    use shell_win32::DetachedIslandSlot;

    use super::detached_full_card::detached_card_hit_rect_px;
    use super::detached_pool::{DetachedIslandPool, DetachedWindowEntry};

    let hwnd_guard = TestHwndGuard::create("nanodock-test-detached-suppress");
    let surf = IslandSurfaceController::attach(
        hwnd_guard.raw(),
        BackdropStyle::dock_liquid_glass(35),
    )
    .expect("attach detached test surface");
    let surface_arc = Arc::new(Mutex::new(Some(surf)));
    let card_rect = RectPx::new(-3000, -3000, -2540, -2732);

    let entry = DetachedWindowEntry {
        generation: 1,
        slot: DetachedIslandSlot {
            widget_id: "__media__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: -3000,
            y_dip: -3000,
            scale_percent: 100,
            pinned: false,
        },
        app_handle: None,
        window_handle: None,
        surface: Arc::clone(&surface_arc),
        hwnd: Arc::new(AtomicIsize::new(hwnd_guard.raw())),
        live_hwnds: Arc::new(RwLock::new(vec![hwnd_guard.raw()])),
        closing_intentionally: Arc::new(AtomicBool::new(false)),
        released_or_failed: Arc::new(AtomicBool::new(false)),
        suppressed: Arc::new(AtomicBool::new(false)),
        pending_backdrop: Arc::new(Mutex::new(None)),
        hidden_for_bridge: false,
        drag_grab_offset_px: None,
        dpi_scale: 1.0,
        last_rect_px: card_rect,
        style_mode: IslandStyleMode::LiquidGlass,
        reduce_transparency: false,
        blur_percent: 35,
    };

    let mut pool = DetachedIslandPool::default();
    pool.insert_test_entry("__media__".to_owned(), entry);

    pool.set_suppressed(true);
    {
        let g = surface_arc.lock().expect("lock surf");
        let s = g.as_ref().expect("surf present");
        assert!(!s.is_visible());
        assert!(s.hit_regions().is_click_through_all());
        assert!(s.hit_regions().regions().is_empty());
    }

    pool.set_suppressed(false);
    {
        let g = surface_arc.lock().expect("lock surf");
        let s = g.as_ref().expect("surf present");
        let expected_hit = detached_card_hit_rect_px(card_rect, 1.0);
        assert!(s.is_visible(), "unsuppressed detached surface must be visible");
        assert!(
            !s.hit_regions().is_click_through_all(),
            "unsuppressed detached surface must not remain click-through"
        );
        assert_eq!(s.hit_regions().regions(), vec![expected_hit]);
        assert!(
            s.is_backdrop_enabled(),
            "unsuppressed detached LiquidGlass surface must restore HostBackdrop"
        );
    }

    let _ = surface_arc.lock().expect("lock surf").take();
}

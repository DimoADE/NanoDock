//! Regression tests for NanoIsland host thread-safety, lock-free background hook dispatch,
//! `IslandModuleHub` zero-deep-copy `Arc::ptr_eq` idle caching, and `IslandFeature` +
//! `IslandHostHandle` strong-typed command routing.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use nano_config::{NanoIslandPreferences, ShellSettings};
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureInitCtx, FeatureRuntimeCtx, ShellFeature,
};
use shell_island_core::{LiveActivityEntry, LiveActivityKind};

use crate::feature::{
    ISLAND_FEATURE_ID, ISLAND_VERB_FINISH_LIVE_ACTIVITY, ISLAND_VERB_INGEST_IM_NOTIFICATION,
    ISLAND_VERB_OPEN_GALLERY, ISLAND_VERB_PUSH_LIVE_ACTIVITY, ISLAND_VERB_RECALL_DETACHED,
    ISLAND_VERB_SET_CARD_ENABLED, ISLAND_VERB_TOGGLE, IslandFeature,
};
use crate::ui::{IslandHudKind, IslandSystemHudActivity, NanoIslandState};

use super::bridge_api::{IslandHostBridge, MockIslandHostBridge};
use super::controller::NanoIslandController;
use super::host_wire::wire_callbacks_and_hooks;
use super::module_hub::IslandModuleHub;

#[test]
fn push_hud_and_background_hooks_never_block_on_controller_mutex() {
    let mock = Arc::new(MockIslandHostBridge::new());
    mock.set_defer_ui_tasks(true);
    mock.set_preferences(NanoIslandPreferences {
        enabled: true,
        show_system_hud: true,
        ..Default::default()
    });
    let host: Arc<dyn IslandHostBridge> = Arc::clone(&mock) as Arc<dyn IslandHostBridge>;
    let ctrl_arc = Arc::new(Mutex::new(NanoIslandController::new(true)));
    let app = rune::App::new(rune::AppSpec::new(
        "test-hud-nonblocking",
        (420.0, 240.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let handle = app.handle();
    let host_handle = wire_callbacks_and_hooks(true, &host, &handle, &ctrl_arc);

    let held_guard = {
        let mut guard = ctrl_arc.lock().expect("lock controller");
        guard.set_test_prefs(host.island_preferences());
        guard
    };

    let hh_bg = Arc::clone(&host_handle);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let handled = hh_bg.push_hud(IslandSystemHudActivity {
            kind: IslandHudKind::Volume,
            title: "Volume".to_owned(),
            detail: "75%".to_owned(),
            level_01: Some(0.75),
            expires_in_secs: 2.6,
        });
        hh_bg.push_lyric(Some("Line 1".to_owned()));
        hh_bg.push_network(128.0, 64.0);
        hh_bg.sync_widget_trees();
        let _ = tx.send(handled);
    });
    let handled = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("background island hooks deadlocked waiting for controller mutex");
    assert!(handled);

    drop(held_guard);
    assert!(mock.flush_deferred_ui_tasks() > 0);
    host_handle.shutdown();
}

#[test]
fn module_hub_snapshot_arc_reuses_pointer_when_idle_and_rebuilds_only_on_dirty_plugin() {
    let hub = Arc::new(IslandModuleHub::new(true));
    let prefs = NanoIslandPreferences {
        enabled: true,
        enable_shelf: true,
        enable_clipboard: true,
        enable_daily: true,
        enable_calendar: true,
        enable_todos: true,
        enable_health: true,
        ..Default::default()
    };
    hub.sync_preferences(&prefs);

    let (first_arc, first_changed) = hub.snapshot_arc();
    assert!(first_changed, "initial snapshot after sync must mark changed");
    assert!(first_arc.shelf.files.is_empty());

    // Consecutive idle polls with zero plugin or host mutations MUST reuse the exact same
    // `Arc<IslandHubSnapshot>` allocation (zero deep copy).
    let (second_arc, second_changed) = hub.snapshot_arc();
    assert!(!second_changed, "idle poll must report changed == false");
    assert!(
        Arc::ptr_eq(&first_arc, &second_arc),
        "idle poll must return identical Arc<IslandHubSnapshot> pointer (zero deep copy)"
    );
    assert!(
        Arc::ptr_eq(&first_arc, &hub.snapshot_cached_arc()),
        "cached Arc must share exact allocation with polled Arc"
    );

    // Mutate shelf -> bumps shelf plugin revision -> next poll produces a new Arc with updated
    // shelf data while subsequent idle poll stabilizes again.
    assert_eq!(hub.add_dropped_files(vec!["C:\\Temp\\zero_copy.txt".into()]), 1);
    let (third_arc, third_changed) = hub.snapshot_arc();
    assert!(third_changed, "shelf mutation must trigger incremental rebuild");
    assert!(!Arc::ptr_eq(&first_arc, &third_arc));
    assert_eq!(third_arc.shelf.files.len(), 1);

    let (fourth_arc, fourth_changed) = hub.snapshot_arc();
    assert!(!fourth_changed);
    assert!(Arc::ptr_eq(&third_arc, &fourth_arc));

    hub.shutdown();
}

#[test]
fn island_feature_routes_commands_through_bound_host_handle() {
    let mock = Arc::new(MockIslandHostBridge::new());
    let host: Arc<dyn IslandHostBridge> = Arc::clone(&mock) as Arc<dyn IslandHostBridge>;
    let feature = IslandFeature::new();

    let init_ctx = FeatureInitCtx::new(
        Arc::new(ShellSettings::default()),
        shell_ui::UiLocale::ZhCn,
        Arc::new(DisplayTopology::default()),
    );
    feature.init(&init_ctx).expect("IslandFeature::init");
    assert!(shell_ui::popover::gallery_island::is_gallery_island_registered());

    let ctrl_arc = Arc::new(Mutex::new(NanoIslandController::new_with_backends(
        true,
        host.audio_backend(),
        Arc::clone(feature.registry()),
        Arc::clone(feature.snapshot_cache()),
    )));
    let app = rune::App::new(rune::AppSpec::new(
        "test-feature-route",
        (460.0, 268.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let app_handle = app.handle();
    let host_handle = wire_callbacks_and_hooks(true, &host, &app_handle, &ctrl_arc);
    feature.bind_host_handle(Arc::clone(&host_handle));

    // Enable island + messages so live activity and IM notifications route into hub.
    let enabled_prefs = NanoIslandPreferences {
        enabled: true,
        enable_messages: true,
        ..Default::default()
    };
    host_handle.sync_preferences(&enabled_prefs);

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);
    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_OPEN_GALLERY.into(),
                payload: String::new(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(mock.gallery_open_count(), 1);

    let entry = LiveActivityEntry {
        task_id: "feat-task-1".into(),
        kind: LiveActivityKind::Build,
        title: "Build".into(),
        detail: "50%".into(),
        progress_01: 0.5,
        cancellable: true,
    };
    let entry_json = serde_json::to_string(&entry).expect("serialize live activity");
    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_PUSH_LIVE_ACTIVITY.into(),
                payload: entry_json,
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(host_handle.module_hub().snapshot().live_activities.len(), 1);

    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_FINISH_LIVE_ACTIVITY.into(),
                payload: "feat-task-1".into(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert!(host_handle.module_hub().snapshot().live_activities.is_empty());

    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_INGEST_IM_NOTIFICATION.into(),
                payload: r#"{"app_id":"WeChat","app_name":"微信","title":"Alice","body":"hi"}"#
                    .into(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_SET_CARD_ENABLED.into(),
                payload: "mail=false".into(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert!(!feature.latest_settings().preferences.island.enable_mail);

    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_RECALL_DETACHED.into(),
                payload: String::new(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.handle_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_TOGGLE.into(),
                payload: String::new(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );

    feature.shutdown();
    assert!(feature.is_shutdown());
}

#[allow(unsafe_code)]
struct TestHwndGuard(windows::Win32::Foundation::HWND);

#[allow(unsafe_code)]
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

#[allow(unsafe_code)]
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

    use nano_config::DetachedIslandSlot;
    use shell_compositor::island_surface::IslandSurfaceController;
    use shell_compositor::{BackdropStyle, RectPx};

    use crate::ui::IslandStyleMode;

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
        capture: Arc::new(Mutex::new(None)),
        optical_probe: Arc::new(super::bridge_api::NoopIslandOpticalLensProbe),
        hwnd: Arc::new(AtomicIsize::new(hwnd_guard.raw())),
        live_hwnds: Arc::new(RwLock::new(vec![hwnd_guard.raw()])),
        closing_intentionally: Arc::new(AtomicBool::new(false)),
        released_or_failed: Arc::new(AtomicBool::new(false)),
        suppressed: Arc::new(AtomicBool::new(false)),
        last_win_rect_px: Arc::new(Mutex::new(card_rect)),
        allow_screenshots_flag: Arc::new(AtomicBool::new(false)),
        pending_backdrop: Arc::new(Mutex::new(None)),
        hidden_for_bridge: false,
        drag_grab_offset_px: None,
        dpi_scale: 1.0,
        last_rect_px: card_rect,
        style_mode: IslandStyleMode::LiquidGlass,
        reduce_transparency: false,
        blur_percent: 35,
        exclude_from_capture: false,
        allow_screenshots: false,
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
        assert!(
            s.is_visible(),
            "unsuppressed detached surface must be visible"
        );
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

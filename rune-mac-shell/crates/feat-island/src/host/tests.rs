//! Comprehensive unit tests for NanoIsland host lifecycle, ecology policy, monitor disconnect
//! clamping, HUD deduplication, `LiveActivityBus`, `IslandModuleHub`, and headless `--snap` scenes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nano_config::{DetachedIslandSlot, NanoIslandPreferences};
use nano_i18n::UiLocale;
use shell_compositor::{BackdropStyle, RectPx};
use shell_island_core::{
    DailyAction, IslandAction, IslandResidentKind, LiveActivityEntry, LiveActivityKind,
    SenseAction, ShelfAction, ShelfSubTab,
};
use shell_win32::{DisplayDescriptor, MonitorMetrics, MonitorTopology};

use crate::ui::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, ISLAND_MAIN_CANVAS_PAD_DIP, IslandDragPhase,
    IslandPhase, IslandStyleMode, NanoIslandState, nano_island_view,
};

use super::bridge_api::{
    IslandHostBridge, IslandLaunchOptions, IslandMediaSnapshot, MockIslandHostBridge,
};
use super::config::{
    IslandEcologySnapshot, apply_compact_oled_shift_px, is_quns_fullscreen_or_presentation,
    island_backdrop_style, prefs_to_v2_config, should_edge_hide_island_for_ecology,
    should_enable_island_backdrop, should_suppress_island_for_ecology,
};
use super::controller::NanoIslandController;
use super::detached_pool::clamp_detached_slots_for_topology;
use super::ecosystem_bridge::is_protected_dev_port_pid;
use super::live_activity::LiveActivityBus;
use super::media_bridge::{
    format_volume_hud_payload, media_snapshot_to_island_activity, should_suppress_legacy_volume_hud,
};
use super::module_hub::IslandModuleHub;
use super::scenes::{
    ISLAND_BRIDGE_SCENE_SIZE_DIP, ISLAND_COMPACT_SCENE_SIZE_DIP, ISLAND_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_SCENES, ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP, ISLAND_V2_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_VERTICAL_SCENE_SIZE_DIP, resolve_headless_island_size_dip,
};

pub(super) fn build_test_host() -> Arc<dyn IslandHostBridge> {
    Arc::new(MockIslandHostBridge::new())
}

#[test]
fn disabled_mode_stays_strictly_zero_overhead_and_ignores_pushes() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    assert!(!ctrl.is_enabled());
    assert!(!ctrl.should_be_visible());
    assert_eq!(ctrl.hwnd(), 0);
    assert!(ctrl.all_hwnds().is_empty());
    assert_eq!(ctrl.detached_pool_len(), 0);

    ctrl.push_lyric(Some("test lyric".to_owned()));
    ctrl.push_network(128.0, 64.0);
    let hud = format_volume_hud_payload(60, false, UiLocale::ZhCn);
    assert!(!ctrl.push_hud(hud, host.as_ref()).0);
    assert_eq!(ctrl.hwnd(), 0);
    assert!(ctrl.last_window_rect_px().is_none());
}

#[test]
fn backdrop_enabled_for_liquid_and_frosted_glass_without_reduce_transparency() {
    assert!(should_enable_island_backdrop(
        IslandStyleMode::LiquidGlass,
        false
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::LiquidGlass,
        true
    ));
    assert!(should_enable_island_backdrop(
        IslandStyleMode::Frosted,
        false
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::Frosted,
        true
    ));
    assert!(should_enable_island_backdrop(
        IslandStyleMode::FloatingCloud,
        false
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::FloatingCloud,
        true
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::Classic,
        false
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::Classic,
        true
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::CreamWarm,
        false
    ));
    assert!(!should_enable_island_backdrop(
        IslandStyleMode::CreamWarm,
        true
    ));
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::LiquidGlass),
        BackdropStyle::dock_liquid_glass(30)
    );
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::Frosted),
        BackdropStyle::regular_glass()
    );
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::FloatingCloud),
        BackdropStyle::regular_glass()
    );
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::Classic),
        BackdropStyle::clear_glass()
    );
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::CreamWarm),
        BackdropStyle::clear_glass()
    );

    // Optical desktop lens capture & double-blur DWM HostBackdrop suppression match Dock.
    assert!(super::config::should_use_island_optical_lens(
        IslandStyleMode::LiquidGlass,
        false
    ));
    assert!(!super::config::should_use_island_optical_lens(
        IslandStyleMode::LiquidGlass,
        true
    ));
    assert!(!super::config::should_use_island_optical_lens(
        IslandStyleMode::Frosted,
        false
    ));
    assert!(!super::config::should_use_island_optical_lens(
        IslandStyleMode::Classic,
        false
    ));
    assert!(
        super::config::should_hide_island_host_backdrop_for_optical_lens(
            IslandStyleMode::LiquidGlass,
            false,
            true
        )
    );
    assert!(
        !super::config::should_hide_island_host_backdrop_for_optical_lens(
            IslandStyleMode::LiquidGlass,
            false,
            false
        )
    );
    assert!(
        !super::config::should_hide_island_host_backdrop_for_optical_lens(
            IslandStyleMode::Frosted,
            false,
            true
        )
    );
    let lens = super::config::compute_island_lens_rect_px(
        RectPx::new(500, 0, 1420, 320),
        1.0,
        [300.0, 16.0, 260.0, 44.0],
        &[Some([572.0, 16.0, 64.0, 44.0]), None],
    );
    assert_eq!(lens, [776, 0, 1160, 84]);
}

#[test]
fn fullscreen_shield_list_auto_games_and_edge_hide_policies() {
    use nano_config::IslandDisplayMode;
    use shell_win32::MonitorCoveringApp;

    let mut prefs = NanoIslandPreferences::default();
    let empty = IslandEcologySnapshot::default();
    assert!(!should_suppress_legacy_volume_hud(&prefs));
    assert!(should_suppress_island_for_ecology(&prefs, 1, &empty, 5));

    prefs.enabled = true;
    prefs.set_display_mode(IslandDisplayMode::HideInFullscreen);
    prefs.show_system_hud = true;
    assert!(should_suppress_legacy_volume_hud(&prefs));

    // Shield switch OFF: neither fullscreen apps, games, nor maximized apps suppress trigger bar.
    let fs_game = IslandEcologySnapshot {
        fullscreen_monitors: vec![1],
        covering_apps: vec![MonitorCoveringApp {
            monitor_id: 1,
            exe_name: "cs2.exe".into(),
            class_name: "SDL_app".into(),
            is_fullscreen: true,
            is_maximized: false,
            is_auto_detected_game: true,
        }],
        ..Default::default()
    };
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &fs_game, 5));
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &fs_game, 3));
    assert!(should_edge_hide_island_for_ecology(1, &fs_game, 5));
    assert!(!should_edge_hide_island_for_ecology(2, &fs_game, 5));

    // Shield switch ON: auto-detected games & user-added apps completely shield (no trigger bar)
    // on both fullscreen and maximized windows.
    prefs.shield_apps_enabled = true;
    assert!(should_suppress_island_for_ecology(&prefs, 1, &fs_game, 5));
    assert!(!should_suppress_island_for_ecology(&prefs, 2, &fs_game, 5));

    // Dismissing an auto-detected game lifts shielding for that game.
    prefs.ignore_auto_detected_shield_game("cs2.exe");
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &fs_game, 5));
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &fs_game, 3));

    // User-added app shields when maximized or fullscreen, while unlisted maximized app does not.
    let max_vlc = IslandEcologySnapshot {
        maximized_monitors: vec![1],
        covering_apps: vec![MonitorCoveringApp {
            monitor_id: 1,
            exe_name: "vlc.exe".into(),
            class_name: "Qt5QWindowIcon".into(),
            is_fullscreen: false,
            is_maximized: true,
            is_auto_detected_game: false,
        }],
        ..Default::default()
    };
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &max_vlc, 5));
    assert!(prefs.add_shield_app(r"C:\Program Files\VideoLAN\VLC\vlc.exe"));
    assert!(should_suppress_island_for_ecology(&prefs, 1, &max_vlc, 5));

    assert!(is_quns_fullscreen_or_presentation(3));
    assert!(is_quns_fullscreen_or_presentation(4));
    assert!(!is_quns_fullscreen_or_presentation(5));

    prefs.show_system_hud = false;
    assert!(!should_suppress_legacy_volume_hud(&prefs));
}

#[test]
fn detached_slots_clamp_cleanly_when_secondary_monitor_disconnects() {
    let mut prefs = NanoIslandPreferences::default();
    prefs.detached_plugins.push(DetachedIslandSlot {
        widget_id: "weather_air".to_owned(),
        monitor_id: "DISPLAY_2_999".to_owned(),
        x_dip: 2600,
        y_dip: 180,
        scale_percent: 100,
        pinned: false,
    });
    let primary_only = MonitorTopology::from_descriptors(vec![DisplayDescriptor {
        hmonitor: 1,
        is_primary: true,
        metrics: MonitorMetrics::from_raw(0, 0, 1920, 1080, 96),
    }]);
    assert!(clamp_detached_slots_for_topology(&mut prefs, &primary_only));
    let slot = &prefs.detached_plugins[0];
    assert_eq!(slot.monitor_id, "PRIMARY");
    assert!(slot.x_dip >= 0 && slot.x_dip + ISLAND_DETACHED_W_DIP as i32 <= 1920);
    assert!(slot.y_dip >= 0 && slot.y_dip + ISLAND_DETACHED_H_DIP as i32 <= 1080);
}

#[test]
fn all_sixty_three_headless_island_scenes_build_and_resolve_sizes() {
    assert_eq!(ISLAND_SCENES.len(), 63);
    for &(name, apply) in ISLAND_SCENES {
        let mut st = NanoIslandState::default();
        apply(&mut st);
        assert!(
            st.canvas_size_dip.0 > 0.0 && st.canvas_size_dip.1 > 0.0,
            "scene {name}"
        );
        let _tree = nano_island_view(&st);

        let cfg = IslandLaunchOptions {
            is_virtual_desktop: false,
            targeted_window: Some("nano-island".to_owned()),
            targeted_scene: Some(name.to_owned()),
            requested_size_dip: None,
        };
        let sz = resolve_headless_island_size_dip(true, &cfg);
        if name.starts_with("v2-expanded-agent-alert-") {
            assert_eq!(sz, ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP);
            assert_eq!(st.phase, IslandPhase::Expanded);
        } else if name.starts_with("v2-expanded-")
            || (name.starts_with("v3-") && !name.starts_with("v3-compact-"))
        {
            assert_eq!(sz, ISLAND_V2_EXPANDED_SCENE_SIZE_DIP);
            assert_eq!(st.phase, IslandPhase::Expanded);
        } else if name.starts_with("expanded-")
            || (name.starts_with("notch-") && !name.starts_with("notch-compact-"))
        {
            assert_eq!(sz, ISLAND_EXPANDED_SCENE_SIZE_DIP);
            assert_eq!(st.phase, IslandPhase::Expanded);
        } else if name.starts_with("vertical-") {
            assert_eq!(sz, ISLAND_VERTICAL_SCENE_SIZE_DIP);
            assert!(st.config.dock_mode.is_vertical());
        } else if name.starts_with("bridge-") {
            assert_eq!(sz, ISLAND_BRIDGE_SCENE_SIZE_DIP);
            assert_eq!(st.phase, IslandPhase::BridgingMerge);
        } else if name.starts_with("notch-compact-") {
            assert_eq!(sz, (300.0, 64.0));
            assert_eq!(st.phase, IslandPhase::Compact);
        } else {
            assert_eq!(sz, ISLAND_COMPACT_SCENE_SIZE_DIP);
            assert_eq!(st.phase, IslandPhase::Compact);
        }
        if name.starts_with("notch-") {
            assert!(st.config.shape_style.is_edge_notch());
        }
        if name.ends_with("-obsidian") || name.contains("-classic-") {
            assert_eq!(st.config.style_mode, IslandStyleMode::Classic);
        }
        if name.contains("-frosted-") {
            assert_eq!(st.config.style_mode, IslandStyleMode::Frosted);
        }
        if name.ends_with("-cream") {
            assert_eq!(st.config.style_mode, IslandStyleMode::CreamWarm);
        }
        if name.ends_with("-cloud") {
            assert_eq!(st.config.style_mode, IslandStyleMode::FloatingCloud);
        }
        if name.ends_with("-reduce-transparency") {
            assert!(st.reduce_transparency);
        }
    }

    let snap = IslandMediaSnapshot {
        active: true,
        is_playing: true,
        title: "Track".to_owned(),
        artist: "Artist".to_owned(),
        album: "Album".to_owned(),
        app_id: "Spotify".to_owned(),
        can_prev: true,
        can_next: true,
        can_toggle: true,
        position_ms: 42_000,
        duration_ms: 180_000,
        timeline_updated_unix_ms: 0,
        thumbnail_rgba: None,
    };
    let act = media_snapshot_to_island_activity(&snap, "Lyric").expect("active media");
    assert!(act.playing);
    assert_eq!(act.lyric_line, "Lyric");
}

#[test]
fn prefs_to_v2_config_maps_switches_orders_and_oled_shift() {
    let prefs = NanoIslandPreferences {
        enable_shelf_clip: true,
        enable_mail: false,
        enable_daily: true,
        enable_ai: false,
        enable_ai_quota: false,
        enable_ai_agents: false,
        enable_performance: true,
        enable_devices: false,
        oled_pixel_shift: true,
        exclude_from_capture: true,
        show_resident_clock: true,
        show_resident_lunar: true,
        show_resident_weather: false,
        page_order: vec!["__daily__".to_owned(), "__shelf_clip__".to_owned()],
        resident_order: vec![
            "clock".to_owned(),
            "invalid_key".to_owned(),
            "live_activity".to_owned(),
        ],
        ..NanoIslandPreferences::default()
    };
    let v2 = prefs_to_v2_config(&prefs);
    assert!(v2.enable_shelf_clip && !v2.enable_mail && v2.enable_daily && !v2.enable_ai);
    assert!(v2.enable_performance && !v2.enable_devices);
    assert!(v2.oled_pixel_shift && v2.exclude_from_capture);
    assert!(v2.show_resident_clock && v2.show_resident_lunar && !v2.show_resident_weather);
    assert_eq!(v2.page_order.len(), shell_island_core::DEFAULT_PAGE_ORDER.len());
    assert_eq!(
        &v2.page_order[..5],
        &[
            "__calendar__",
            "__todos__",
            "__health__",
            "__shelf__",
            "__clipboard__",
        ]
    );
    for &builtin in shell_island_core::DEFAULT_PAGE_ORDER {
        assert!(
            v2.page_order.iter().any(|id| id == builtin),
            "prefs_to_v2_config must backfill missing builtin key {builtin}"
        );
    }
    assert_eq!(
        v2.resident_order,
        vec![IslandResidentKind::Clock, IslandResidentKind::LiveActivity]
    );

    let mon = RectPx::new(0, 0, 1920, 1080);
    let base = RectPx::new(840, 10, 1080, 44);
    let (unchanged, zero_dip) = apply_compact_oled_shift_px(base, mon, 1.0, true, false);
    assert_eq!(unchanged, base);
    assert_eq!(zero_dip, (0.0, 0.0));
    let (shifted, _) = apply_compact_oled_shift_px(base, mon, 1.0, true, true);
    assert!(shifted.left >= mon.left && shifted.right <= mon.right);
    assert!(shifted.top >= mon.top && shifted.bottom <= mon.bottom);
}

#[test]
fn live_activity_bus_upsert_clamp_cancel_and_finish() {
    let bus = LiveActivityBus::new();
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancelled_cb = Arc::clone(&cancelled);
    bus.register_cancel_handler("pack-1", move || {
        cancelled_cb.store(true, Ordering::SeqCst);
    });
    bus.upsert_activity(LiveActivityEntry {
        task_id: "pack-1".to_owned(),
        kind: LiveActivityKind::Archive,
        title: "release.zip".to_owned(),
        detail: "打包中".to_owned(),
        progress_01: 1.5,
        cancellable: true,
    });
    let snap = bus.snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].progress_01, 1.0);
    assert!(bus.revision() >= 1);

    assert!(bus.cancel_activity("pack-1"));
    assert!(cancelled.load(Ordering::SeqCst));
    assert!(bus.snapshot().is_empty());

    bus.upsert_activity(LiveActivityEntry {
        task_id: "copy-2".to_owned(),
        kind: LiveActivityKind::FileCopy,
        title: "assets".to_owned(),
        detail: "复制中".to_owned(),
        progress_01: f32::NAN,
        cancellable: false,
    });
    assert_eq!(bus.snapshot()[0].progress_01, 0.0);
    assert!(bus.finish_activity("copy-2"));
    assert!(bus.snapshot().is_empty());
}

#[test]
fn module_hub_lazy_lifecycle_ics_bridge_and_protected_pid_guard() {
    let hub = Arc::new(IslandModuleHub::new(true));
    assert_eq!(hub.service_running_flags(), [false, false, false, false, false]);

    let mut prefs = NanoIslandPreferences {
        enabled: true,
        show_media_lyrics: false,
        enable_shelf_clip: true,
        enable_mail: false,
        enable_daily: true,
        enable_ai: false,
        enable_ai_quota: false,
        enable_ai_agents: false,
        enable_performance: false,
        enable_devices: false,
        enable_network: false,
        enable_messages: false,
        enable_privacy: false,
        ..NanoIslandPreferences::default()
    };
    hub.sync_preferences(&prefs);
    assert_eq!(hub.service_running_flags(), [true, false, true, false, false]);

    assert_eq!(
        hub.add_dropped_files(vec!["C:\\Temp\\demo.txt".to_owned()]),
        1
    );
    assert!(hub.dispatch_action(IslandAction::Shelf(ShelfAction::SwitchTab(
        ShelfSubTab::Clipboard
    ))));
    assert!(hub.dispatch_action(IslandAction::Daily(DailyAction::LogWater(250))));

    let raw_mail = concat!(
        "From: alice@example.com\r\n",
        "Subject: Weekly Sync Invite\r\n",
        "Content-Type: text/calendar; charset=utf-8\r\n",
        "\r\n",
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:bridge-test-evt-1@example.com\r\n",
        "SUMMARY:NanoIsland Architecture Sync\r\n",
        "DTSTART:20261222T080000Z\r\n",
        "DTEND:20261222T090000Z\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n"
    );
    let _ = hub
        .mail_service()
        .ingest_raw_message("acc1", "Work", 1, true, raw_mail.as_bytes());
    hub.drain_mail_side_effects();
    let _ = hub.dispatch_action(IslandAction::Daily(DailyAction::SelectDate {
        year: 2026,
        month: 12,
        day: 22,
    }));
    let snap = hub.snapshot();
    assert_eq!(snap.shelf.files.len(), 1);
    assert_eq!(snap.shelf.active_tab, ShelfSubTab::Clipboard);
    assert_eq!(snap.daily.health.water_drank_ml, 250);
    assert!(
        snap.daily
            .day_events
            .iter()
            .any(|ev| ev.title.contains("NanoIsland Architecture Sync"))
    );

    assert!(is_protected_dev_port_pid(0));
    assert!(is_protected_dev_port_pid(4));
    assert!(is_protected_dev_port_pid(std::process::id()));
    assert!(hub.dispatch_action(IslandAction::Sense(SenseAction::ReleaseDevPort {
        pid: std::process::id(),
        port: 8080,
    })));
    assert!(
        hub.snapshot()
            .active_alert
            .as_ref()
            .is_some_and(|a| a.title.contains("已拦截"))
    );

    prefs.enabled = false;
    hub.sync_preferences(&prefs);
    assert_eq!(hub.service_running_flags(), [false, false, false, false, false]);
    hub.shutdown();
}

#[test]
fn main_island_drag_follows_cursor_snaps_all_four_edges_and_auto_verticals() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    let prefs = NanoIslandPreferences {
        enabled: true,
        dock_mode: 0,
        ..Default::default()
    };
    ctrl.set_test_prefs(prefs);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.set_test_compact_rect(RectPx::new(820, 0, 1100, 66));

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Down, (960, 30), host.as_ref());
    ctrl.handle_drag_main_island_phase(IslandDragPhase::Move, (960, 420), host.as_ref());
    let mid = ctrl.last_window_rect_px().expect("moved window rect");
    assert!(
        mid.top > 300 && mid.top < 460,
        "window must follow cursor in screen interior, got {mid:?}"
    );

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Move, (18, 540), host.as_ref());
    assert_eq!(ctrl.prefs.dock_mode, 2);

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Move, (1904, 540), host.as_ref());
    assert_eq!(ctrl.prefs.dock_mode, 3);

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Move, (220, 1068), host.as_ref());
    assert_eq!(ctrl.prefs.dock_mode, 4);
    assert_eq!(ctrl.prefs.horizontal_align, 1);

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Move, (960, 12), host.as_ref());
    assert_eq!(ctrl.prefs.dock_mode, 0);

    ctrl.handle_drag_main_island_phase(IslandDragPhase::Move, (1600, 540), host.as_ref());
    ctrl.handle_drag_main_island_phase(IslandDragPhase::Up, (1600, 540), host.as_ref());
    assert_eq!(ctrl.prefs.dock_mode, 3);
}

#[test]
fn fixed_main_canvas_stays_identical_across_hidden_compact_and_expanded() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        auto_hide: true,
        dock_mode: 0,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    let (hidden_rect, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::HiddenEdge);
    let (compact_rect, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Compact);
    let (expanded_rect, _, _) = ctrl.compute_main_rect_px(host.as_ref(), IslandPhase::Expanded);

    assert_eq!(hidden_rect, compact_rect);
    assert_eq!(compact_rect, expanded_rect);
    assert_eq!((compact_rect.left + compact_rect.right) / 2, 960);
    assert!(compact_rect.width() >= 356 + (ISLAND_MAIN_CANVAS_PAD_DIP as i32) * 2);

    ctrl.on_phase_changed(IslandPhase::Expanded, host.as_ref());
    assert_eq!(ctrl.last_window_rect_px(), Some(expanded_rect));
    ctrl.on_phase_changed(IslandPhase::Compact, host.as_ref());
    assert_eq!(ctrl.last_window_rect_px(), Some(expanded_rect));
    ctrl.on_phase_changed(IslandPhase::HiddenEdge, host.as_ref());
    assert_eq!(ctrl.last_window_rect_px(), Some(expanded_rect));
}

#[test]
fn module_hub_cached_snapshot_never_blocks_and_tracks_updates() {
    let hub = Arc::new(IslandModuleHub::new(true));
    let prefs = NanoIslandPreferences {
        enabled: true,
        enable_shelf_clip: true,
        ..NanoIslandPreferences::default()
    };
    hub.sync_preferences(&prefs);
    let initial = hub.snapshot_cached();
    assert!(initial.shelf.files.is_empty());
    assert_eq!(hub.add_dropped_files(vec!["C:\\Temp\\cached.txt".into()]), 1);
    let refreshed = hub.snapshot();
    assert_eq!(refreshed.shelf.files.len(), 1);
    assert_eq!(hub.snapshot_cached().shelf.files.len(), 1);
    hub.shutdown();
}

#[test]
fn shield_app_suppresses_completely_while_hide_in_fullscreen_keeps_trigger_bar() {
    use nano_config::IslandDisplayMode;
    use shell_win32::MonitorCoveringApp;

    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    let mut prefs = NanoIslandPreferences {
        enabled: true,
        shield_apps_enabled: true,
        enable_mail: true,
        ..NanoIslandPreferences::default()
    };
    prefs.set_display_mode(IslandDisplayMode::HideInFullscreen);
    prefs.add_shield_app("vlc.exe");
    ctrl.set_test_prefs(prefs.clone());
    ctrl.active_monitor_hmon = 1;
    ctrl.module_hub().sync_preferences(&prefs);

    // Non-shielded fullscreen browser: NOT suppressed (trigger bar remains available for HideInFullscreen).
    let browser_fs = IslandEcologySnapshot {
        fullscreen_monitors: vec![1],
        covering_apps: vec![MonitorCoveringApp {
            monitor_id: 1,
            exe_name: "chrome.exe".into(),
            class_name: "Chrome_WidgetWin_1".into(),
            is_fullscreen: true,
            is_maximized: false,
            is_auto_detected_game: false,
        }],
        ..Default::default()
    };
    let _ = ctrl.sync_ecology_state(browser_fs, host.as_ref());
    assert!(
        ctrl.should_be_visible(),
        "unshielded fullscreen app must collapse to trigger bar instead of suppressing surface"
    );

    // Shielded app maximized on monitor 1: completely suppressed (no trigger bar).
    let vlc_max = IslandEcologySnapshot {
        maximized_monitors: vec![1],
        covering_apps: vec![MonitorCoveringApp {
            monitor_id: 1,
            exe_name: "vlc.exe".into(),
            class_name: "Qt5QWindowIcon".into(),
            is_fullscreen: false,
            is_maximized: true,
            is_auto_detected_game: false,
        }],
        ..Default::default()
    };
    let _ = ctrl.sync_ecology_state(vlc_max, host.as_ref());
    assert!(
        !ctrl.should_be_visible(),
        "shielded app must completely suppress island when maximized"
    );

    // Leaving the shielded app restores visibility immediately.
    let _ = ctrl.sync_ecology_state(IslandEcologySnapshot::default(), host.as_ref());
    assert!(ctrl.should_be_visible());
    ctrl.module_hub().shutdown();
}

#[test]
fn sync_menubar_avoidance_tracks_expanded_compact_and_hidden_spans() {
    use std::sync::Mutex;

    type AvoidanceSpan = Option<(isize, [f32; 2])>;

    struct AvoidanceRecordingBridge {
        inner: MockIslandHostBridge,
        recorded: Mutex<Vec<AvoidanceSpan>>,
    }

    impl IslandHostBridge for AvoidanceRecordingBridge {
        fn island_preferences(&self) -> NanoIslandPreferences {
            self.inner.island_preferences()
        }
        fn commit_island_preferences(
            &self,
            edit: Box<dyn FnOnce(&mut NanoIslandPreferences) + Send>,
        ) -> Result<NanoIslandPreferences, String> {
            self.inner.commit_island_preferences(edit)
        }
        fn locale(&self) -> nano_i18n::UiLocale {
            self.inner.locale()
        }
        fn sync_menubar_avoidance(&self, span: Option<(isize, [f32; 2])>) {
            self.recorded.lock().unwrap().push(span);
        }
        fn current_monitor_topology(&self) -> shell_win32::MonitorTopology {
            self.inner.current_monitor_topology()
        }
        fn current_overlay_layout(&self) -> crate::IslandOverlayLayout {
            self.inner.current_overlay_layout()
        }
    }

    let bridge = AvoidanceRecordingBridge {
        inner: MockIslandHostBridge::new(),
        recorded: Mutex::new(Vec::new()),
    };
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        auto_hide: true,
        dock_mode: 0,
        ..Default::default()
    });
    ctrl.active_monitor_hmon = 1;
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    // Expanded phase must publish the full expanded width (not just compact pill width).
    ctrl.on_phase_changed(IslandPhase::Expanded, &bridge);
    let expanded_span = bridge
        .recorded
        .lock()
        .unwrap()
        .last()
        .copied()
        .flatten()
        .expect("expanded phase must publish a menubar avoidance span");
    let expanded_w = expanded_span.1[1] - expanded_span.1[0];
    assert_eq!(expanded_span.0, 1);
    assert!(
        expanded_w >= 460.0,
        "expanded avoidance span must cover the full expanded island card, got width {expanded_w:.1} ({expanded_span:?})"
    );

    // Compact phase narrows the avoidance span back down to compact pill width.
    ctrl.on_phase_changed(IslandPhase::Compact, &bridge);
    let compact_span = bridge
        .recorded
        .lock()
        .unwrap()
        .last()
        .copied()
        .flatten()
        .expect("compact phase must publish a menubar avoidance span");
    let compact_w = compact_span.1[1] - compact_span.1[0];
    assert!(
        compact_w > 120.0 && compact_w + 80.0 < expanded_w,
        "compact avoidance width ({compact_w:.1}) must shrink well below expanded width ({expanded_w:.1})"
    );

    // HiddenEdge clears avoidance to None.
    ctrl.on_phase_changed(IslandPhase::HiddenEdge, &bridge);
    let hidden_span = bridge.recorded.lock().unwrap().last().copied().flatten();
    assert!(
        hidden_span.is_none(),
        "hidden island must clear menubar avoidance span, got {hidden_span:?}"
    );
}

#[test]
fn controller_compact_idle_shrink_reduces_hwnd_and_unshrinks_before_hover_or_expand() {
    let host = build_test_host();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        dock_mode: 0,
        horizontal_align: 0,
        shape_style: 1,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(host.as_ref(), true);

    let fixed_rect = ctrl
        .last_window_rect_px()
        .expect("initial fixed window rect");
    let before_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule screen rect before shrink");
    let flag = ctrl.compact_idle_shrunk_flag();
    assert!(!flag.load(std::sync::atomic::Ordering::Acquire));

    // Advance 28s: still full fixed canvas.
    for _ in 0..14 {
        assert!(!ctrl.advance_compact_idle(2.0, host.as_ref()));
    }
    assert_eq!(ctrl.last_window_rect_px(), Some(fixed_rect));
    assert!(!flag.load(std::sync::atomic::Ordering::Acquire));

    // Reaching 30s silently shrinks the HWND to tight parked bounds.
    assert!(ctrl.advance_compact_idle(2.0, host.as_ref()));
    assert!(flag.load(std::sync::atomic::Ordering::Acquire));
    let shrunk_rect = ctrl
        .last_window_rect_px()
        .expect("shrunk compact window rect");
    let fixed_area = f64::from(fixed_rect.width()) * f64::from(fixed_rect.height());
    let shrunk_area = f64::from(shrunk_rect.width()) * f64::from(shrunk_rect.height());
    assert!(
        shrunk_area / fixed_area <= 0.35,
        "shrunk HWND {shrunk_rect:?} must be <= 35% area of fixed {fixed_rect:?}"
    );

    // Physical screen-space capsule rect stays pixel-locked across shrink.
    let after_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule screen rect after shrink");
    assert!((before_cap.left - after_cap.left).abs() <= 1);
    assert!((before_cap.top - after_cap.top).abs() <= 1);
    assert!((before_cap.right - after_cap.right).abs() <= 1);
    assert!((before_cap.bottom - after_cap.bottom).abs() <= 1);

    // Cursor entering the compact capsule immediately unshrinks back to fixed_rect.
    let cx = (after_cap.left + after_cap.right) / 2;
    let cy = (after_cap.top + after_cap.bottom) / 2;
    ctrl.on_cursor_poller_tick(Some((cx, cy)), false, 31_000, host.as_ref());
    assert!(!flag.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(ctrl.last_window_rect_px(), Some(fixed_rect));

    // Re-shrink after cursor leaves, then verify phase transition to Expanded restores fixed_rect.
    ctrl.on_cursor_poller_tick(Some((10, 500)), false, 32_000, host.as_ref());
    assert!(ctrl.advance_compact_idle(30.0, host.as_ref()));
    assert_eq!(ctrl.last_window_rect_px(), Some(shrunk_rect));
    ctrl.on_phase_changed(IslandPhase::Expanded, host.as_ref());
    assert!(!flag.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(ctrl.last_window_rect_px(), Some(fixed_rect));
}

#[test]
fn display_mode_hide_in_fullscreen_and_always_show_state_transitions() {
    use nano_config::IslandDisplayMode;
    use crate::ui::NanoIslandConfig;

    let mut cfg = NanoIslandConfig {
        display_mode: IslandDisplayMode::HideInFullscreen,
        auto_hide: false,
        auto_hide_delay_secs: 4,
        ..NanoIslandConfig::default()
    };

    let mut st = NanoIslandState::new(cfg.clone());
    st.reduce_motion = true;
    assert_eq!(st.phase, IslandPhase::Compact);
    assert!(!st.should_auto_hide_now());

    // Entering fullscreen immediately collapses to HiddenEdge (edge trigger strip).
    assert!(st.set_ecology_fullscreen_active(true));
    assert_eq!(st.phase, IslandPhase::HiddenEdge);
    assert!(st.should_auto_hide_now());

    // Hovering trigger strip wakes to Compact; leaving re-hides after delay while still fullscreen.
    assert!(st.wake_from_edge_proximity());
    assert_eq!(st.phase, IslandPhase::Compact);
    st.on_pointer_leave();
    assert!(st.auto_hide_timer_secs.is_some());
    let _ = st.step(4.5);
    assert_eq!(st.phase, IslandPhase::HiddenEdge);

    // Exiting fullscreen wakes back to Compact automatically.
    assert!(st.set_ecology_fullscreen_active(false));
    assert_eq!(st.phase, IslandPhase::Compact);
    assert!(!st.should_auto_hide_now());

    // AlwaysShow stays visible even while fullscreen is active.
    cfg.display_mode = IslandDisplayMode::AlwaysShow;
    cfg.hide_in_fullscreen = false;
    st.apply_config(cfg);
    assert!(!st.set_ecology_fullscreen_active(true));
    assert_eq!(st.phase, IslandPhase::Compact);
    assert!(!st.should_auto_hide_now());
}

#[test]
fn dual_monitor_fullscreen_or_quns_on_one_display_never_hides_other_display() {
    use nano_config::IslandDisplayMode;
    use shell_win32::MonitorCoveringApp;

    let mut prefs = NanoIslandPreferences {
        enabled: true,
        shield_apps_enabled: true,
        ..NanoIslandPreferences::default()
    };
    prefs.set_display_mode(IslandDisplayMode::HideInFullscreen);
    prefs.add_shield_app("vlc.exe");

    // Monitor 1 has an exclusive D3D fullscreen game (quns == 3); Monitor 2 is normal desktop.
    let eco_fs_mon1 = IslandEcologySnapshot {
        fullscreen_monitors: vec![1],
        covering_apps: vec![MonitorCoveringApp {
            monitor_id: 1,
            exe_name: "cs2.exe".into(),
            class_name: "SDL_app".into(),
            is_fullscreen: true,
            is_maximized: false,
            is_auto_detected_game: true,
        }],
        foreground_monitor: Some(1),
        ..Default::default()
    };
    // Monitor 1 IS suppressed and edge-hidden; Monitor 2 MUST NOT be suppressed or edge-hidden,
    // even when system-wide QUNS reports D3D fullscreen (3) or presentation mode (4).
    assert!(should_suppress_island_for_ecology(&prefs, 1, &eco_fs_mon1, 3));
    assert!(should_edge_hide_island_for_ecology(1, &eco_fs_mon1, 3));
    assert!(!should_suppress_island_for_ecology(&prefs, 2, &eco_fs_mon1, 3));
    assert!(!should_edge_hide_island_for_ecology(2, &eco_fs_mon1, 3));
    assert!(!should_edge_hide_island_for_ecology(2, &eco_fs_mon1, 4));

    // Even if fullscreen_monitors is empty (exclusive D3D missed by EnumWindows), foreground_monitor
    // scopes QUNS strictly to Monitor 1, leaving Monitor 2 visible.
    let eco_quns_only_mon1 = IslandEcologySnapshot {
        foreground_monitor: Some(1),
        ..Default::default()
    };
    assert!(should_suppress_island_for_ecology(&prefs, 1, &eco_quns_only_mon1, 3));
    assert!(should_edge_hide_island_for_ecology(1, &eco_quns_only_mon1, 3));
    assert!(!should_suppress_island_for_ecology(&prefs, 2, &eco_quns_only_mon1, 3));
    assert!(!should_edge_hide_island_for_ecology(2, &eco_quns_only_mon1, 3));

    // Controller-level Follow-Cursor transition on a real 2-monitor topology:
    // suppressed on Monitor 1 -> cursor moves to Monitor 2 must lift suppression immediately
    // even though should_be_visible() was false on Monitor 1!
    let dual_topo = MonitorTopology::from_descriptors(vec![
        DisplayDescriptor {
            hmonitor: 1,
            is_primary: true,
            metrics: MonitorMetrics::from_raw(0, 0, 1920, 1080, 96),
        },
        DisplayDescriptor {
            hmonitor: 2,
            is_primary: false,
            metrics: MonitorMetrics::from_raw(1920, 0, 3840, 1080, 96),
        },
    ]);
    let mock = MockIslandHostBridge::new();
    mock.set_topology(dual_topo);
    let host: Arc<dyn IslandHostBridge> = Arc::new(mock);
    let mut ctrl = NanoIslandController::new(true);
    prefs.monitor_policy = 1;
    ctrl.set_test_prefs(prefs.clone());
    ctrl.active_monitor_hmon = 1;
    let _ = ctrl.sync_ecology_state(eco_fs_mon1.clone(), host.as_ref());
    assert!(
        !ctrl.should_be_visible(),
        "monitor 1 must be suppressed while shielded fullscreen game is on monitor 1"
    );

    // Simulate switching target monitor to Monitor 2 (non-fullscreen) and re-applying ecology.
    ctrl.active_monitor_hmon = 2;
    let _ = ctrl.apply_ecology_for_active_monitor(host.as_ref(), true);
    assert!(
        ctrl.should_be_visible(),
        "moving to monitor 2 must immediately lift suppression and show island"
    );
    assert!(
        !ctrl.ecology_fullscreen_active,
        "monitor 2 has no fullscreen app so edge-hide must also clear"
    );

    // Moving back to Monitor 1 re-suppresses immediately.
    ctrl.active_monitor_hmon = 1;
    let _ = ctrl.apply_ecology_for_active_monitor(host.as_ref(), true);
    assert!(!ctrl.should_be_visible());

    // Primary Display Only (monitor_policy == 0): Secondary Monitor 2 fullscreen never suppresses
    // Primary Monitor 1, even when active_monitor_hmon starts uninitialized (0).
    let mut primary_prefs = prefs.clone();
    primary_prefs.monitor_policy = 0;
    ctrl.set_test_prefs(primary_prefs);
    ctrl.active_monitor_hmon = 0;
    let eco_fs_mon2 = IslandEcologySnapshot {
        fullscreen_monitors: vec![2],
        covering_apps: vec![MonitorCoveringApp {
            monitor_id: 2,
            exe_name: "cs2.exe".into(),
            class_name: "SDL_app".into(),
            is_fullscreen: true,
            is_maximized: false,
            is_auto_detected_game: true,
        }],
        foreground_monitor: Some(2),
        ..Default::default()
    };
    let _ = ctrl.sync_ecology_state(eco_fs_mon2, host.as_ref());
    assert_eq!(ctrl.active_monitor_hmon, 1);
    assert!(
        ctrl.should_be_visible(),
        "fullscreen on secondary monitor 2 must never hide island on primary monitor 1"
    );
    ctrl.module_hub().shutdown();
}

#[test]
fn disabling_enable_health_clears_active_health_alert_and_stops_future_reminders() {
    use shell_island_core::{HealthKind, IslandAlertBanner, IslandAlertKind};

    let hub = Arc::new(IslandModuleHub::new(true));
    let mut prefs = NanoIslandPreferences {
        enabled: true,
        enable_calendar: true,
        enable_todos: true,
        enable_health: true,
        ..NanoIslandPreferences::default()
    };
    hub.sync_preferences(&prefs);

    // Seed an active sedentary health reminder banner.
    let alert = IslandAlertBanner {
        id: "health-sedentary-99999".into(),
        kind: IslandAlertKind::HealthReminder,
        title: "久坐提醒".into(),
        body: "已专注 45 分钟 · 起身活动一下".into(),
        action_label: Some("已活动".into()),
        action_payload: Some("health:ack:sedentary".into()),
        ttl_secs: 25,
    };
    {
        let mut st = hub.lock_state();
        st.active_alert = Some(alert.clone());
        st.active_alert_expires_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(25));
    }
    hub.bump_host_revision();
    assert!(hub.snapshot().active_alert.is_some());

    // 1. TriggerAlertAction dismisses the active health reminder immediately.
    assert!(hub.dispatch_action(IslandAction::TriggerAlertAction {
        alert_id: alert.id.clone(),
        payload: "health:ack:sedentary".into(),
    }));
    assert!(
        hub.snapshot().active_alert.is_none(),
        "TriggerAlertAction on HealthReminder must clear active_alert"
    );

    // 2. DailyAction::AckHealthReminder also dismisses a matching active HealthReminder banner.
    let alert2 = IslandAlertBanner {
        id: "health-sedentary-100000".into(),
        ..alert.clone()
    };
    {
        let mut st = hub.lock_state();
        st.active_alert = Some(alert2);
        st.active_alert_expires_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(25));
    }
    hub.bump_host_revision();
    assert!(hub.dispatch_action(IslandAction::Daily(DailyAction::AckHealthReminder(
        HealthKind::Sedentary
    ))));
    assert!(
        hub.snapshot().active_alert.is_none(),
        "AckHealthReminder must dismiss matching active HealthReminder banner"
    );

    // 3. Disabling `enable_health` (even while calendar/todos keep DailyService running)
    //    must immediately clear any active HealthReminder AND disable all health timers.
    let alert3 = IslandAlertBanner {
        id: "health-eyecare-100001".into(),
        kind: IslandAlertKind::HealthReminder,
        title: "护眼 20-20-20".into(),
        body: "用眼已满 20 分钟".into(),
        action_label: Some("已远眺".into()),
        action_payload: Some("health:ack:eye_care".into()),
        ttl_secs: 25,
    };
    {
        let mut st = hub.lock_state();
        st.active_alert = Some(alert3);
        st.active_alert_expires_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(25));
    }
    hub.bump_host_revision();
    prefs.enable_health = false;
    hub.sync_preferences(&prefs);
    let snap = hub.snapshot();
    assert!(
        snap.active_alert.is_none(),
        "disabling enable_health must immediately clear active HealthReminder"
    );
    assert_eq!(snap.daily.health.next_water_mins, 0);
    assert_eq!(snap.daily.health.next_sedentary_mins, 0);
    assert_eq!(snap.daily.health.next_eye_care_mins, 0);
    hub.shutdown();
}

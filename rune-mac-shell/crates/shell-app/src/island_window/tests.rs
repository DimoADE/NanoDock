//! Comprehensive unit tests for NanoIsland host lifecycle, Liquid Bridge hysteresis & VRAM
//! contraction, fullscreen/screenshot yield policy, monitor disconnect clamping, HUD deduplication,
//! and headless `--snap` scenes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use shell_compositor::{BackdropStyle, RectPx};
use shell_island_core::{
    DailyAction, IslandAction, IslandResidentKind, LiveActivityEntry, LiveActivityKind,
    SenseAction, ShelfAction, ShelfSubTab,
};
use shell_ui::UiLocale;
use shell_ui::island::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_SHADOW_PAD_DIP, ISLAND_DETACHED_W_DIP,
    ISLAND_MAIN_CANVAS_PAD_DIP, IslandPhase, IslandStyleMode, NanoIslandState, nano_island_view,
};
use shell_win32::{
    DetachedIslandSlot, DisplayDescriptor, MonitorMetrics, MonitorTopology, NanoIslandPreferences,
};

use crate::cli::ShellCliArgs;
use crate::startup::resolve_launch_config;

use super::bridge::BridgeSession;
use super::config::{
    apply_compact_oled_shift_px, is_quns_fullscreen_or_presentation, island_backdrop_style,
    prefs_to_v2_config, should_enable_island_backdrop, should_suppress_island_for_ecology,
};
use super::controller::NanoIslandController;
use super::data_bridge::{
    format_volume_hud_payload, media_snapshot_to_island_activity,
    should_suppress_legacy_volume_hud,
};
use super::detached_full_card::build_initial_detached_state;
use super::detached_pool::{
    DetachedPoolContext, card_rect_to_window_rect_px, clamp_detached_slots_for_topology,
    full_card_detached_size_px, slot_rect_px,
};
use super::ecosystem_bridge::is_protected_dev_port_pid;
use super::live_activity::LiveActivityBus;
use super::module_hub::IslandModuleHub;
use super::scenes::{
    ISLAND_BRIDGE_SCENE_SIZE_DIP, ISLAND_COMPACT_SCENE_SIZE_DIP, ISLAND_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_SCENES, ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP, ISLAND_V2_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_VERTICAL_SCENE_SIZE_DIP, resolve_headless_island_size_dip,
};

pub(super) fn build_test_runtime() -> std::sync::Arc<crate::state::ShellRuntime> {
    use rune::{App, AppSpec};
    use shell_ui::{DockState, MenuBarState, PopoverState, SpotlightState};
    use shell_win32::{PinStore, ShellSettingsStore};

    let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
        0, 0, 1920, 1080, 96,
    ));
    let mb_app = App::new(AppSpec::new("mb", (1920.0, 28.0), MenuBarState::default, |_, _| rune::el()));
    let dock_app = App::new(AppSpec::new("dk", (1920.0, 128.0), DockState::default, |_, _| rune::el()));
    let pop_app = App::new(AppSpec::new("pop", (320.0, 320.0), PopoverState::default, |_, _| rune::el()));
    let sp_app = App::new(AppSpec::new("sp", (620.0, 60.0), SpotlightState::default, |_, _| rune::el()));

    let tmp_dir = std::env::temp_dir().join(format!("island_host_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let pin_store = PinStore::load_or_seed_at(tmp_dir.join("pins.json"), Vec::new);
    let settings_store = ShellSettingsStore::load_or_default_at(tmp_dir.join("settings.json"));

    std::sync::Arc::new(crate::state::ShellRuntime::new(
        layout,
        true,
        std::sync::Arc::new(crate::state::UiIconStore::default()),
        mb_app.handle(),
        dock_app.handle(),
        pop_app.handle(),
        sp_app.handle(),
        Vec::new(),
        pin_store,
        settings_store,
        UiLocale::ZhCn,
        false,
        None,
    ))
}

#[test]
fn disabled_mode_stays_strictly_zero_overhead_and_ignores_pushes() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    assert!(!ctrl.is_enabled());
    assert!(!ctrl.should_be_visible());
    assert_eq!(ctrl.hwnd(), 0);
    assert!(ctrl.all_hwnds().is_empty());
    assert_eq!(ctrl.detached_pool_len(), 0);

    // Media, lyric, network, and HUD pushes are strict no-ops while disabled.
    ctrl.push_lyric(Some("test lyric".to_owned()));
    ctrl.push_network(128.0, 64.0);
    let hud = format_volume_hud_payload(60, false, UiLocale::ZhCn);
    assert!(!ctrl.push_hud(hud, &rt).0);
    assert_eq!(ctrl.hwnd(), 0);
    assert!(ctrl.last_window_rect_px().is_none());
}

#[test]
fn backdrop_enabled_for_liquid_and_frosted_glass_without_reduce_transparency() {
    assert!(should_enable_island_backdrop(IslandStyleMode::LiquidGlass, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::LiquidGlass, true));
    assert!(should_enable_island_backdrop(IslandStyleMode::Frosted, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::Frosted, true));
    assert!(should_enable_island_backdrop(IslandStyleMode::FloatingCloud, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::FloatingCloud, true));
    assert!(!should_enable_island_backdrop(IslandStyleMode::Classic, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::Classic, true));
    assert!(!should_enable_island_backdrop(IslandStyleMode::CreamWarm, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::CreamWarm, true));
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
}

#[test]
fn bridge_hysteresis_vram_contraction_and_cross_monitor_safety() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    let prefs = NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    };
    ctrl.set_test_prefs(prefs);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    let (fixed_rect, _, _) = ctrl.compute_main_rect_px(&rt, IslandPhase::Compact);
    ctrl.reposition_main_window(&rt, true);
    let main_capsule = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule screen rect");
    let center_x = (main_capsule.left + main_capsule.right) / 2;
    let det_size = (ISLAND_DETACHED_W_DIP as i32, ISLAND_DETACHED_H_DIP as i32);
    let half_h = det_size.1 / 2;

    // 1. Far away (120 DIP below actual compact capsule): bridge stays inactive, fixed canvas kept.
    let far = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 120 + half_h),
        det_size,
        &rt,
    );
    assert!(!far.bridging);
    assert!(far.same_monitor);
    assert!(far.gap_dip > 80.0);
    assert_eq!(far.canvas_rect_px, fixed_rect);

    // 2. Approach within <= 64 DIP (40 DIP gap): bridge activates and builds union canvas.
    let near = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 40 + half_h),
        det_size,
        &rt,
    );
    assert!(near.bridging);
    assert!(near.gap_dip <= 64.0);
    assert!(near.canvas_rect_px.height() > main_capsule.height());
    assert!(ctrl.bridge_session().is_some_and(|s| s.bridging));

    // 3. Hysteresis band (between 64 DIP and 80 DIP, 72 DIP gap): bridge MUST stay active!
    let hyst = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 72 + half_h),
        det_size,
        &rt,
    );
    assert!(hyst.bridging, "bridge must remain active in 64..=80 DIP hysteresis band");
    assert!(hyst.gap_dip > 64.0 && hyst.gap_dip <= 80.0);

    // 4. Pull beyond 80 DIP (96 DIP gap): bridge releases and restores fixed main canvas bounds.
    let released = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 96 + half_h),
        det_size,
        &rt,
    );
    assert!(!released.bridging);
    assert_eq!(released.canvas_rect_px, fixed_rect);
    assert_eq!(ctrl.last_window_rect_px(), Some(fixed_rect));

    // 5. Cross-monitor mixed-DPI safety: cursor on secondary monitor (x = -400) never bridges.
    let other_mon = ctrl.begin_or_update_detached_drag("focus_pomodoro", (-400, 60), det_size, &rt);
    assert!(!other_mon.same_monitor);
    assert!(!other_mon.bridging);
    assert_eq!(other_mon.canvas_rect_px, fixed_rect);

    // 6. Finish drag while bridging merges cleanly and clears bridge session.
    let _ = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (center_x, main_capsule.bottom + 30 + half_h),
        det_size,
        &rt,
    );
    assert!(ctrl.finish_detached_drag("focus_pomodoro", &rt));
    assert!(ctrl.bridge_session().is_none());
}

#[test]
fn fullscreen_maximized_quns_and_hud_dedup_policies() {
    let mut prefs = NanoIslandPreferences::default();
    assert!(!should_suppress_legacy_volume_hud(&prefs));
    assert!(should_suppress_island_for_ecology(&prefs, 1, &[], &[], 5));

    prefs.enabled = true;
    prefs.hide_in_fullscreen = true;
    prefs.hide_when_maximized = false;
    prefs.show_system_hud = true;
    assert!(should_suppress_legacy_volume_hud(&prefs));
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &[], &[1], 5));
    assert!(should_suppress_island_for_ecology(&prefs, 1, &[1], &[], 5));
    assert!(!should_suppress_island_for_ecology(&prefs, 1, &[2], &[], 5));
    assert!(is_quns_fullscreen_or_presentation(3));
    assert!(is_quns_fullscreen_or_presentation(4));
    assert!(!is_quns_fullscreen_or_presentation(5));
    assert!(should_suppress_island_for_ecology(&prefs, 1, &[], &[], 3));
    assert!(should_suppress_island_for_ecology(&prefs, 1, &[], &[], 4));

    prefs.hide_when_maximized = true;
    assert!(should_suppress_island_for_ecology(&prefs, 1, &[], &[1], 5));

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
fn all_thirty_headless_island_scenes_build_and_resolve_sizes() {
    assert_eq!(ISLAND_SCENES.len(), 60);
    for &(name, apply) in ISLAND_SCENES {
        let mut st = NanoIslandState::default();
        apply(&mut st);
        assert!(st.canvas_size_dip.0 > 0.0 && st.canvas_size_dip.1 > 0.0, "scene {name}");
        let _tree = nano_island_view(&st);

        let cli = ShellCliArgs::parse([
            "--window",
            "nano-island",
            "--scene",
            name,
            "--snap",
            "out.png",
        ]);
        let cfg = resolve_launch_config(&cli);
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

    let snap = crate::os_services::MediaPlaybackSnapshot {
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
        resident_order: vec!["clock".to_owned(), "invalid_key".to_owned(), "live_activity".to_owned()],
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

    // Feed a raw RFC822 message with an embedded `.ics` invite and verify auto-bridge to Daily.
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

    // Protected PID guard blocks self PID and PID 0/4.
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

    // Turning master switch off stops every service (zero background threads).
    prefs.enabled = false;
    hub.sync_preferences(&prefs);
    assert_eq!(hub.service_running_flags(), [false, false, false, false, false]);
    hub.shutdown();
}

#[test]
fn main_island_drag_follows_cursor_snaps_all_four_edges_and_auto_verticals() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    let prefs = NanoIslandPreferences {
        enabled: true,
        dock_mode: 0,
        ..Default::default()
    };
    ctrl.set_test_prefs(prefs);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.set_test_compact_rect(RectPx::new(820, 0, 1100, 66));

    // Start drag and move to interior -> window follows cursor smoothly instead of staying frozen.
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Down, (960, 30), &rt);
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Move, (960, 420), &rt);
    let mid = ctrl.last_window_rect_px().expect("moved window rect");
    assert!(mid.top > 300 && mid.top < 460, "window must follow cursor in screen interior, got {mid:?}");

    // Drag to left edge -> snaps to LeftVertical (mode 2).
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Move, (18, 540), &rt);
    assert_eq!(ctrl.prefs.dock_mode, 2);

    // Drag to right edge -> snaps to RightVertical (mode 3).
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Move, (1904, 540), &rt);
    assert_eq!(ctrl.prefs.dock_mode, 3);

    // Drag to bottom-left -> snaps to BottomEdge (mode 4) + Left align (1).
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Move, (220, 1068), &rt);
    assert_eq!(ctrl.prefs.dock_mode, 4);
    assert_eq!(ctrl.prefs.horizontal_align, 1);

    // Drag to top-center inside menubar -> upgrades cleanly to TopMenubarFusion (mode 0).
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Move, (960, 12), &rt);
    assert_eq!(ctrl.prefs.dock_mode, 0);

    // Drag into interior near right side and release -> snaps cleanly to nearest edge (RightVertical).
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Move, (1600, 540), &rt);
    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Up, (1600, 540), &rt);
    assert_eq!(ctrl.prefs.dock_mode, 3);
}

#[test]
fn fixed_main_canvas_stays_identical_across_hidden_compact_and_expanded() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        auto_hide: true,
        dock_mode: 0,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    let (hidden_rect, _, _) = ctrl.compute_main_rect_px(&rt, IslandPhase::HiddenEdge);
    let (compact_rect, _, _) = ctrl.compute_main_rect_px(&rt, IslandPhase::Compact);
    let (expanded_rect, _, _) = ctrl.compute_main_rect_px(&rt, IslandPhase::Expanded);

    assert_eq!(
        hidden_rect, compact_rect,
        "HiddenEdge must keep the fixed main canvas instead of shrinking to a 72x6 HWND"
    );
    assert_eq!(
        compact_rect, expanded_rect,
        "Compact and Expanded must share the exact same fixed main canvas bounds"
    );
    assert_eq!(
        (compact_rect.left + compact_rect.right) / 2,
        960,
        "fixed main canvas must stay centered on the physical monitor center"
    );
    assert!(
        compact_rect.width() >= 356 + (ISLAND_MAIN_CANVAS_PAD_DIP as i32) * 2,
        "fixed main canvas must include generous shadow/ear padding on both sides"
    );

    // Phase transitions across Expanded -> Compact -> HiddenEdge never resize the HWND.
    ctrl.on_phase_changed(IslandPhase::Expanded, &rt);
    assert_eq!(ctrl.last_window_rect_px(), Some(expanded_rect));
    ctrl.on_phase_changed(IslandPhase::Compact, &rt);
    assert_eq!(ctrl.last_window_rect_px(), Some(expanded_rect));
    ctrl.on_phase_changed(IslandPhase::HiddenEdge, &rt);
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
fn rect_px_origin_and_center_dip_converts_high_dpi_without_mixing_units() {
    use super::bridge::rect_px_origin_and_center_dip;

    // 1.0x DPI: 200x100 px at (400, 100) -> origin (400, 100), center (500, 150) DIP.
    assert_eq!(
        rect_px_origin_and_center_dip(RectPx::new(400, 100, 600, 200), 1.0),
        (400, 100, 500, 150)
    );
    // 2.0x DPI: 360x144 px (180x72 DIP) at (800, 200) px -> origin (400, 100), center (490, 136) DIP.
    assert_eq!(
        rect_px_origin_and_center_dip(RectPx::new(800, 200, 1160, 344), 2.0),
        (400, 100, 490, 136)
    );
    // 1.5x DPI: 270x108 px (180x72 DIP) at (300, 150) px -> origin (200, 100), center (290, 136) DIP.
    assert_eq!(
        rect_px_origin_and_center_dip(RectPx::new(300, 150, 570, 258), 1.5),
        (200, 100, 290, 136)
    );
}

#[test]
fn recall_all_detached_filters_builtin_pages_out_of_mounted_plugins() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    let mut prefs = NanoIslandPreferences {
        enabled: true,
        mounted_plugins: vec!["weather_air".to_owned()],
        ..Default::default()
    };
    prefs.detached_plugins = vec![
        DetachedIslandSlot {
            widget_id: "__media__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 100,
            y_dip: 100,
            scale_percent: 100,
            pinned: false,
        },
        DetachedIslandSlot {
            widget_id: "__shelf_clip__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 200,
            y_dip: 100,
            scale_percent: 100,
            pinned: false,
        },
        DetachedIslandSlot {
            widget_id: "network".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 300,
            y_dip: 100,
            scale_percent: 100,
            pinned: false,
        },
        DetachedIslandSlot {
            widget_id: "focus_pomodoro".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 400,
            y_dip: 100,
            scale_percent: 100,
            pinned: true,
        },
    ];
    ctrl.set_test_prefs(prefs);
    ctrl.recall_all_detached(&rt);

    assert!(ctrl.prefs.detached_plugins.is_empty());
    assert!(ctrl.prefs.mounted_plugins.iter().any(|id| id == "weather_air"));
    assert!(
        ctrl.prefs
            .mounted_plugins
            .iter()
            .any(|id| id == "focus_pomodoro")
    );
    assert!(
        !ctrl
            .prefs
            .mounted_plugins
            .iter()
            .any(|id| shell_win32::is_builtin_island_page_id(id)),
        "builtin pages must never pollute mounted_plugins: {:?}",
        ctrl.prefs.mounted_plugins
    );
}

#[test]
fn abort_active_bridge_and_drag_clears_sessions_and_restores_compact_phase() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(&rt, true);
    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule screen rect");
    let cx = (main_cap.left + main_cap.right) / 2;

    let det_size = (ISLAND_DETACHED_W_DIP as i32, ISLAND_DETACHED_H_DIP as i32);
    let outcome = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (cx, main_cap.bottom + 30 + det_size.1 / 2),
        det_size,
        &rt,
    );
    assert!(outcome.bridging);
    assert!(ctrl.bridge_session().is_some());

    ctrl.handle_drag_main_island_phase(shell_ui::island::IslandDragPhase::Down, (cx, 24), &rt);
    assert!(ctrl.main_drag_active());

    ctrl.abort_active_bridge_and_drag(&rt);
    assert!(ctrl.bridge_session().is_none());
    assert!(!ctrl.main_drag_active());
    assert_eq!(ctrl.phase, IslandPhase::Compact);
}

#[test]
fn push_hud_returns_false_when_user_hidden_or_ecology_suppressed() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    let app = rune::App::new(rune::AppSpec::new(
        "test-island",
        (420.0, 240.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        show_system_hud: true,
        ..Default::default()
    });
    let hud_flag = ctrl.visible_for_hud_flag();
    assert!(hud_flag.load(Ordering::Acquire));

    let hud = format_volume_hud_payload(75, false, UiLocale::ZhCn);
    assert!(ctrl.push_hud(hud.clone(), &rt).0);

    ctrl.set_test_hidden_or_suppressed(true, false);
    assert!(!hud_flag.load(Ordering::Acquire));
    assert!(!ctrl.push_hud(hud.clone(), &rt).0);

    ctrl.set_test_hidden_or_suppressed(false, true);
    assert!(!hud_flag.load(Ordering::Acquire));
    assert!(!ctrl.push_hud(hud, &rt).0);
}

#[test]
fn alert_rect_dip_is_included_in_hit_rects_and_backdrop_regions() {
    use super::placement::build_frame_hit_and_backdrop_regions;

    let alert = [72.0, 62.0, 276.0, 56.0];
    let snap = super::controller::IslandFrameSnapshot {
        style_mode: IslandStyleMode::LiquidGlass,
        reduce_transparency: false,
        phase: IslandPhase::Compact,
        edge_notch_active: false,
        has_bridge_drag: false,
        capsule_rect_dip: [80.0, 16.0, 260.0, 40.0],
        capsule_radius_dip: 20.0,
        detached_rect_dip: None,
        alert_rect_dip: Some(alert),
        im_wing_rect_dip: Some([346.0, 16.0, 52.0, 34.0]),
        animating_bounds: false,
    };
    let (hits, regions) = build_frame_hit_and_backdrop_regions(&snap, None);
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[1], alert);
    assert_eq!(hits[2], [346.0, 16.0, 52.0, 34.0]);
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[1].x, alert[0]);
    assert_eq!(regions[1].y, alert[1]);
    assert_eq!(regions[1].width, alert[2]);
    assert_eq!(regions[1].height, alert[3]);
    assert_eq!(regions[2].x, 346.0);
    assert_eq!(regions[2].width, 52.0);
}

#[test]
fn edge_notch_enforces_ear_padding_and_reports_actually_flush() {
    use shell_compositor::island_surface::IslandDockEdge;
    use super::placement::{EDGE_NOTCH_MIN_PAD_DIP, compute_surface_pad_dip};

    assert!(
        compute_surface_pad_dip(1, IslandDockEdge::TopMenubarFusion, IslandPhase::Compact)
            >= EDGE_NOTCH_MIN_PAD_DIP
    );

    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);

    // TopMenubarFusion + EdgeNotch sits flush at monitor top -> actually_flush == true.
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        shape_style: 1,
        dock_mode: 0,
        ..Default::default()
    });
    let (notch_rect, _, flush_top) = ctrl.compute_main_rect_px(&rt, IslandPhase::Compact);
    assert!(flush_top, "TopMenubarFusion EdgeNotch must be flush to monitor top");
    assert!(
        notch_rect.width() >= 220 + (ISLAND_MAIN_CANVAS_PAD_DIP as i32) * 2,
        "EdgeNotch surface must include generous concave ear & shadow padding on both sides"
    );

    // Legacy dock_mode = 1 (TopFloating) also anchors flush to monitor top (0 px gap, no blank top strip).
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        shape_style: 1,
        dock_mode: 1,
        ..Default::default()
    });
    let (floating_rect, _, flush_floating) = ctrl.compute_main_rect_px(&rt, IslandPhase::Compact);
    assert_eq!(
        floating_rect.top, 0,
        "Top docking must anchor directly to monitor top without leaving a blank top strip"
    );
    assert!(
        flush_floating,
        "Top EdgeNotch must preserve actually_flush == true (rect={floating_rect:?})"
    );
}

#[test]
fn asymmetric_menubar_gap_never_shifts_physical_monitor_center() {
    use shell_compositor::island_surface::{
        IslandDockEdge, IslandHorizontalAlign, IslandPlacementInput, compute_island_window_rect_px,
        compute_symmetric_safe_width_px,
    };

    let mon = RectPx::new(0, 0, 1920, 1080);
    // Heavily asymmetric safe gap: 660 px available left of center (960), 220 px right of center.
    let asym_gap = Some([300, 1180]);
    assert_eq!(compute_symmetric_safe_width_px(mon, asym_gap), Some(440));

    let rect = compute_island_window_rect_px(&IslandPlacementInput {
        monitor_bounds_px: mon,
        work_area_px: mon,
        menubar_height_px: 28,
        menubar_safe_center_gap_px: asym_gap,
        dock_edge: None,
        dock_rect_px: None,
        surface_size_px: (532, 378),
        island_edge: IslandDockEdge::TopMenubarFusion,
        align: IslandHorizontalAlign::Center,
        scale_factor: 1.0,
        flush_to_edge: true,
    });
    assert_eq!(
        (rect.left + rect.right) / 2,
        960,
        "asymmetric MenuBar gap must never shift the island off physical monitor center (rect={rect:?})"
    );
}

#[test]
fn card_rect_to_window_rect_px_adds_24_dip_shadow_margin() {
    let card = RectPx::new(
        400,
        200,
        400 + ISLAND_DETACHED_W_DIP as i32,
        200 + ISLAND_DETACHED_H_DIP as i32,
    );
    let pad_1x = ISLAND_DETACHED_SHADOW_PAD_DIP.round() as i32;
    assert_eq!(pad_1x, 24);
    assert_eq!(card.width(), 460);
    assert_eq!(card.height(), 268);

    let win_1x = card_rect_to_window_rect_px(card, 1.0);
    assert_eq!(
        win_1x,
        RectPx::new(
            card.left - 24,
            card.top - 24,
            card.right + 24,
            card.bottom + 24,
        )
    );
    assert_eq!(win_1x.width(), 508);
    assert_eq!(win_1x.height(), 316);

    let win_15x = card_rect_to_window_rect_px(card, 1.5);
    assert_eq!(
        win_15x,
        RectPx::new(
            card.left - 36,
            card.top - 36,
            card.right + 36,
            card.bottom + 36,
        )
    );

    let win_2x = card_rect_to_window_rect_px(card, 2.0);
    assert_eq!(
        win_2x,
        RectPx::new(
            card.left - 48,
            card.top - 48,
            card.right + 48,
            card.bottom + 48,
        )
    );
}

#[test]
fn on_detached_first_frame_ready_clears_awaiting_handoff_cleanly() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    let app = rune::App::new(rune::AppSpec::new(
        "test-island-handoff",
        (532.0, 378.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    let (expected_fixed, _, _) = ctrl.compute_main_rect_px(&rt, IslandPhase::Compact);

    ctrl.phase = IslandPhase::DraggingDetach;
    ctrl.bridge_session = Some(BridgeSession {
        widget_id: "focus_pomodoro".to_owned(),
        bridging: false,
        last_detached_rect_px: RectPx::new(730, 142, 1190, 410),
        canvas_rect_px: Some(RectPx::new(694, 0, 1226, 446)),
        animated_handoff: true,
        awaiting_detached_ready: true,
        main_capsule_px: RectPx::new(840, 4, 1080, 38),
        canvas_expanded_for_bridge: true,
        pending_hide_detached: false,
    });

    // Unrelated widget ID must not clear the pending handoff session.
    ctrl.on_detached_first_frame_ready("weather_air", &rt);
    assert!(
        ctrl.bridge_session()
            .is_some_and(|s| s.awaiting_detached_ready)
    );

    // Matching widget ID completes handoff, clears bridge session, and restores fixed canvas.
    ctrl.on_detached_first_frame_ready("focus_pomodoro", &rt);
    assert!(ctrl.bridge_session().is_none());
    assert_eq!(ctrl.phase, IslandPhase::Compact);
    assert_eq!(ctrl.last_window_rect_px(), Some(expected_fixed));
}

#[test]
fn detached_drag_measures_gap_from_main_capsule_and_updates_slot() {
    let rt = build_test_runtime();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);
    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    let mut prefs = NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        ..Default::default()
    };
    prefs.detached_plugins.push(DetachedIslandSlot {
        widget_id: "weather_air".to_owned(),
        monitor_id: "PRIMARY".to_owned(),
        x_dip: 320,
        y_dip: 280,
        scale_percent: 100,
        pinned: false,
    });
    ctrl.set_test_prefs(prefs);
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(&rt, true);
    ctrl.reconcile_detached_pool(&rt, &weak);

    let fixed_rect = ctrl.last_window_rect_px().expect("fixed main canvas");
    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("actual compact capsule rect");
    assert!(
        fixed_rect.bottom > main_cap.bottom + 100,
        "fixed transparent canvas ({fixed_rect:?}) must extend well below compact capsule ({main_cap:?})"
    );

    // Position detached full card (460×268) 110 DIP below the visible compact capsule (still
    // vertically overlapping the transparent fixed canvas): gap must be measured from `main_cap`,
    // NOT `fixed_rect`.
    let det_w = ISLAND_DETACHED_W_DIP as i32;
    let det_h = ISLAND_DETACHED_H_DIP as i32;
    let cx = (main_cap.left + main_cap.right) / 2;
    let target_top = main_cap.bottom + 110;
    let cy = target_top + det_h / 2;

    let out = ctrl.begin_or_update_detached_drag("weather_air", (cx, cy), (det_w, det_h), &rt);
    assert!(
        !out.bridging,
        "detached card 110 DIP below compact capsule must NOT falsely bridge against fixed canvas"
    );
    assert!(
        (out.gap_dip - 110.0).abs() <= 1.5,
        "expected gap ~110 DIP from actual main capsule, got {}",
        out.gap_dip
    );

    assert!(!ctrl.finish_detached_drag("weather_air", &rt));
    let updated = ctrl
        .prefs
        .detached_plugins
        .iter()
        .find(|s| s.widget_id == "weather_air")
        .expect("detached slot persisted");
    assert_eq!(updated.x_dip, cx - det_w / 2);
    assert_eq!(updated.y_dip, target_top);
    assert_eq!(updated.scale_percent, 100);
}

#[test]
fn top_edge_exclusion_isolates_island_wake_zone_and_bridge_canvas_stays_frozen() {
    let rt = build_test_runtime();
    let mut ctrl = NanoIslandController::new(true);
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        dock_mode: 0, // TopMenubarFusion
        enable_liquid_bridge: true,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(&rt, true);

    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule rect");
    let excl = *ctrl
        .top_edge_exclusion_handle()
        .read()
        .unwrap();
    let (_hmon, ex_l, ex_r) = excl.expect("top-docked visible island must reserve top-edge exclusion");
    assert!(
        ex_l <= main_cap.left && ex_r >= main_cap.right,
        "exclusion [{ex_l}, {ex_r}) must cover main capsule [{}, {})",
        main_cap.left,
        main_cap.right
    );

    // Full-card (460×268) bridge drag computes a static bridge envelope once and keeps it
    // completely frozen across consecutive mouse moves (zero per-frame SwapChain rebuild).
    let det_size = (ISLAND_DETACHED_W_DIP as i32, ISLAND_DETACHED_H_DIP as i32);
    let cx = (main_cap.left + main_cap.right) / 2;
    let first = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (cx, main_cap.bottom + 32 + det_size.1 / 2),
        det_size,
        &rt,
    );
    assert!(first.bridging);
    assert!(
        first.canvas_rect_px.left >= 0
            && first.canvas_rect_px.top >= 0
            && first.canvas_rect_px.right <= 1920
            && first.canvas_rect_px.bottom <= 1080,
        "bridge envelope must stay clamped inside monitor bounds: {:?}",
        first.canvas_rect_px
    );
    assert!(
        first.canvas_rect_px.width() >= det_size.0 + 72
            && first.canvas_rect_px.height() >= main_cap.height() + det_size.1 + 32,
        "bridge envelope must enclose full 460×268 detached card + main capsule + shadow pad: {:?}",
        first.canvas_rect_px
    );

    // Consecutive mouse moves keep exact same canvas_rect_px (zero per-frame SwapChain rebuild).
    let second = ctrl.begin_or_update_detached_drag(
        "focus_pomodoro",
        (cx + 12, main_cap.bottom + 46 + det_size.1 / 2),
        det_size,
        &rt,
    );
    assert!(second.bridging);
    assert_eq!(second.canvas_rect_px, first.canvas_rect_px);

    // Switching to LeftVertical clears top-edge exclusion so MenuBar regains full top edge.
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        dock_mode: 2, // LeftVertical
        ..Default::default()
    });
    ctrl.reposition_main_window(&rt, true);
    assert!(
        ctrl.top_edge_exclusion_handle().read().unwrap().is_none(),
        "non-top dock mode must not exclude top MenuBar wake edge"
    );
}

#[test]
fn full_card_detached_slot_clamping_and_rect_px_lock_scale_to_one() {
    assert_eq!(ISLAND_DETACHED_W_DIP, 460.0);
    assert_eq!(ISLAND_DETACHED_H_DIP, 268.0);
    assert_eq!(ISLAND_DETACHED_SHADOW_PAD_DIP, 24.0);
    assert_eq!(full_card_detached_size_px(1.0), (460, 268));
    assert_eq!(full_card_detached_size_px(1.5), (690, 402));

    // Legacy non-100% scale_percent values must be ignored; detached cards always lock to 1.0x.
    let slot_legacy = DetachedIslandSlot {
        widget_id: "__mail__".to_owned(),
        monitor_id: "PRIMARY".to_owned(),
        x_dip: 300,
        y_dip: 200,
        scale_percent: 140,
        pinned: true,
    };
    let card_1x = slot_rect_px(&slot_legacy, 1.0);
    assert_eq!(card_1x, RectPx::new(300, 200, 760, 468));
    let win_1x = card_rect_to_window_rect_px(card_1x, 1.0);
    assert_eq!(win_1x, RectPx::new(276, 176, 784, 492));
    assert_eq!(win_1x.width(), 508);
    assert_eq!(win_1x.height(), 316);

    let card_15x = slot_rect_px(&slot_legacy, 1.5);
    assert_eq!(card_15x.width(), 690);
    assert_eq!(card_15x.height(), 402);

    // Clamping locks to 460×268 even when prefs.scale_percent is 140.
    let mut prefs = NanoIslandPreferences {
        scale_percent: 140,
        detached_plugins: vec![DetachedIslandSlot {
            widget_id: "__daily__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 1850,
            y_dip: 1020,
            scale_percent: 140,
            pinned: false,
        }],
        ..Default::default()
    };
    let topo = MonitorTopology::from_descriptors(vec![DisplayDescriptor {
        hmonitor: 1,
        is_primary: true,
        metrics: MonitorMetrics::from_raw(0, 0, 1920, 1080, 96),
    }]);
    assert!(clamp_detached_slots_for_topology(&mut prefs, &topo));
    let clamped = &prefs.detached_plugins[0];
    assert!(clamped.x_dip >= 0 && clamped.x_dip <= 1920 - 460);
    assert!(clamped.y_dip >= 0 && clamped.y_dip <= 1080 - 268);
}

#[test]
fn full_card_liquid_bridge_animated_detach_and_merge_proximity() {
    let rt = build_test_runtime();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);
    let app = rune::App::new(rune::AppSpec::new(
        "test-full-card-bridge",
        (644.0, 340.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    ctrl.bind_handle(app.handle());
    ctrl.set_test_prefs(NanoIslandPreferences {
        enabled: true,
        enable_liquid_bridge: true,
        scale_percent: 130,
        ..Default::default()
    });
    ctrl.set_test_monitor_bounds(RectPx::new(0, 0, 1920, 1080), 1.0);
    ctrl.reposition_main_window(&rt, true);

    // 1. Animated detach from main island stretches a full 460×268 card (ignoring scale_percent=130).
    ctrl.request_animated_detach_from_main("__mail__", &rt, &weak);
    let sess = ctrl
        .bridge_session()
        .expect("animated detach bridge session active");
    assert!(sess.animated_handoff);
    assert_eq!(sess.last_detached_rect_px.width(), 460);
    assert_eq!(sess.last_detached_rect_px.height(), 268);
    let detach_canvas = sess.canvas_rect_px.expect("bridge canvas rect");
    assert!(
        detach_canvas.left >= 0
            && detach_canvas.top >= 0
            && detach_canvas.right <= 1920
            && detach_canvas.bottom <= 1080
    );
    assert!(
        detach_canvas.left <= sess.last_detached_rect_px.left
            && detach_canvas.right >= sess.last_detached_rect_px.right
            && detach_canvas.top <= sess.last_detached_rect_px.top
            && detach_canvas.bottom >= sess.last_detached_rect_px.bottom
    );

    // 2. Completing detach persists scale_percent == 100 and opens the full-card detached slot.
    ctrl.detach_module_from_main("__mail__", [120.0, 140.0], &rt, &weak);
    let slot = ctrl
        .prefs
        .detached_plugins
        .iter()
        .find(|s| s.widget_id == "__mail__")
        .expect("detached mail slot persisted");
    assert_eq!(slot.scale_percent, 100);
    assert_eq!(ctrl.detached_pool_len(), 1);

    // 3. Dragging the 460×268 detached card back within 64 DIP activates Liquid Bridge and merges on release.
    let main_cap = ctrl
        .main_capsule_screen_rect_px(IslandPhase::Compact)
        .expect("compact capsule rect");
    let cx = (main_cap.left + main_cap.right) / 2;
    let merge_approach = ctrl.begin_or_update_detached_drag(
        "__mail__",
        (cx, main_cap.bottom + 40 + 134),
        (460, 268),
        &rt,
    );
    assert!(merge_approach.bridging);
    assert!(merge_approach.gap_dip <= 64.0);
    assert!(ctrl.finish_detached_drag("__mail__", &rt));
    assert!(
        ctrl.bridge_session()
            .is_some_and(|s| s.animated_handoff && s.widget_id == "__mail__")
    );
    ctrl.merge_detached_module_back("__mail__", &rt);
    assert!(ctrl.bridge_session().is_none());
    assert_eq!(ctrl.detached_pool_len(), 0);
    assert!(ctrl.prefs.detached_plugins.is_empty());
}

#[test]
fn detached_full_card_initial_state_hydrates_hub_and_interactive_callbacks() {
    let rt = build_test_runtime();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);

    let (initial_state, hub) = {
        let mut ctrl = ctrl_arc.lock().expect("test controller lock");
        let prefs = NanoIslandPreferences {
            enabled: true,
            enable_shelf_clip: true,
            enable_daily: true,
            show_media_lyrics: true,
            show_network_speed: true,
            enabled_catalog_cards: vec!["sched.todos".to_owned(), "basic.music".to_owned()],
            ..Default::default()
        };
        ctrl.set_test_prefs(prefs.clone());
        let hub = ctrl.module_hub();
        hub.sync_preferences(&prefs);
        let _ = hub.add_dropped_files(vec!["C:\\Temp\\full_card.txt".to_owned()]);
        let hub_snap = hub.snapshot();
        let live_hwnds = ctrl.live_hwnds_handle();
        let ctx = DetachedPoolContext {
            appearance: ctrl.current_appearance(),
            is_headless: true,
            runtime: &rt,
            controller_weak: &weak,
            module_hub: hub.as_ref(),
            last_media: None,
            last_network: None,
            live_hwnds: &live_hwnds,
        };
        let slot = DetachedIslandSlot {
            widget_id: "__daily__".to_owned(),
            monitor_id: "PRIMARY".to_owned(),
            x_dip: 320,
            y_dip: 240,
            scale_percent: 130,
            pinned: true,
        };
        let state = build_initial_detached_state(&slot, &ctx, &hub_snap, &prefs);
        (state, hub)
    };

    assert_eq!(initial_state.size_dip(), (460.0, 268.0));
    assert_eq!(initial_state.window_size_dip(), (508.0, 316.0));
    assert_eq!(initial_state.scale_percent, 100);
    assert_eq!(initial_state.hub.shelf.files.len(), 1);
    assert!(
        initial_state.enabled_catalog_cards.is_empty(),
        "deprecated enabled_catalog_cards must not propagate into DetachedIslandState"
    );
    assert!(initial_state.show_media_lyrics);
    assert!(initial_state.show_network_speed);

    // Verify all 9 interactive callbacks are wired.
    assert!(initial_state.callbacks.on_merge_back.is_some());
    assert!(initial_state.callbacks.on_toggle_pin.is_some());
    assert!(initial_state.callbacks.on_drag_delta.is_some());
    assert!(initial_state.callbacks.on_drag_phase.is_some());
    assert!(initial_state.callbacks.on_widget_action.is_some());
    assert!(initial_state.callbacks.on_hub_action.is_some());
    assert!(initial_state.callbacks.on_media_prev.is_some());
    assert!(initial_state.callbacks.on_media_play_pause.is_some());
    assert!(initial_state.callbacks.on_media_next.is_some());

    // Dispatch a live hub action through the detached callback and verify IslandModuleHub updates.
    let on_hub = initial_state
        .callbacks
        .on_hub_action
        .as_ref()
        .expect("on_hub_action wired");
    on_hub(IslandAction::Daily(DailyAction::LogWater(300)));
    assert_eq!(hub.snapshot().daily.health.water_drank_ml, 300);
    hub.shutdown();
}

#[test]
fn hot_sync_preferences_clears_legacy_catalog_backfills_14_pages_and_falls_back_active_tab() {
    let rt = build_test_runtime();
    let ctrl_arc = std::sync::Arc::new(std::sync::Mutex::new(NanoIslandController::new(true)));
    let weak = std::sync::Arc::downgrade(&ctrl_arc);

    let mut ui_rt = rune::Runtime::new(
        NanoIslandState::default(),
        |s, _| nano_island_view(s),
        (460.0, 268.0),
        rune::Env::new(false, 1.0),
    );
    let app = rune::App::new(rune::AppSpec::new(
        "test-hot-sync-14",
        (460.0, 268.0),
        NanoIslandState::default,
        |_, _| rune::el(),
    ));
    let handle = app.handle();

    let mut ctrl = ctrl_arc.lock().expect("test controller lock");
    ctrl.bind_handle(handle);

    // Simulate a legacy user preferences.json with stale 22-item enabled_catalog_cards (missing
    // daily.health / ai.agents / devices.privacy) and an incomplete 6-item page_order.
    let mut legacy_prefs = NanoIslandPreferences {
        enabled: true,
        enabled_catalog_cards: [
            "basic.music",
            "sched.calendar",
            "sched.todos",
            "util.shelf",
            "util.clipboard",
            "ai.quota",
            "msg.wechat",
            "ctrl.bluetooth",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect(),
        page_order: vec![
            "__media__".into(),
            "__calendar__".into(),
            "__mail__".into(),
            "__ai_quota__".into(),
            "__performance__".into(),
            "__devices__".into(),
        ],
        ..NanoIslandPreferences::default()
    };
    legacy_prefs.normalize();
    assert!(legacy_prefs.enabled_catalog_cards.is_empty());
    assert_eq!(legacy_prefs.page_order.len(), 14);

    let _ = ctrl.sync_preferences(&legacy_prefs, &rt, &weak);
    let ui_cfg = super::config::prefs_to_ui_config(&legacy_prefs);
    let v2_cfg = prefs_to_v2_config(&legacy_prefs);
    ui_rt.state.enabled_catalog_cards.clear();
    ui_rt.state.apply_config(ui_cfg);
    ui_rt.state.set_v2_config(v2_cfg);
    let pages = ui_rt.state.available_page_ids();
    assert_eq!(pages.len(), 14, "all 14 enabled built-in islands must appear: {pages:?}");
    for expected in ["__health__", "__messages__", "__ai_agents__", "__privacy__", "__network__"] {
        assert!(pages.iter().any(|p| p == expected), "missing {expected}");
    }

    // Disabling the currently active page falls back active_tab_widget_id cleanly.
    ui_rt.state.active_tab_widget_id = Some("__health__".into());
    legacy_prefs.enable_health = false;
    ui_rt.state.set_v2_config(prefs_to_v2_config(&legacy_prefs));
    assert_ne!(
        ui_rt.state.active_tab_widget_id.as_deref(),
        Some("__health__")
    );
    assert!(ui_rt.state.active_tab_widget_id.is_some());
}

#[test]
fn build_network_proxy_summary_populates_network_name_and_geo_with_tun_and_direct() {
    use super::ecosystem_bridge::build_network_proxy_summary;
    use super::module_hub_media::NetworkProbeSnapshot;
    use shell_sysmon::{NetworkAdapterSummary, SystemSnapshot};

    let mut snap = SystemSnapshot::default();
    snap.network.adapters = vec![
        NetworkAdapterSummary {
            name: "vEthernet (WSL)".into(),
            is_up: true,
            is_connected: true,
            ipv4: "172.24.0.1".into(),
            ..Default::default()
        },
        NetworkAdapterSummary {
            name: "Intel(R) Wi-Fi 6E AX211".into(),
            is_up: true,
            is_connected: true,
            ipv4: "192.168.1.25".into(),
            rx_bytes_per_sec: 1024,
            ..Default::default()
        },
        NetworkAdapterSummary {
            name: "Mihomo-TUN".into(),
            is_up: true,
            is_connected: true,
            ipv4: "198.18.0.1".into(),
            ..Default::default()
        },
    ];
    let probe = NetworkProbeSnapshot {
        latency_ms: Some(38),
        public_ip: "203.0.113.42".into(),
        ip_location: "日本 · 东京".into(),
    };
    let tun_summary = build_network_proxy_summary(&snap, None, &probe);
    assert!(tun_summary.tun_active);
    assert_eq!(tun_summary.proxy_label, "Mihomo-TUN");
    assert_eq!(tun_summary.exit_region, "TUN");
    assert_eq!(tun_summary.network_name, "Intel(R) Wi-Fi 6E AX211");
    assert_eq!(tun_summary.latency_ms, Some(38));
    assert_eq!(tun_summary.public_ip, "203.0.113.42");
    assert_eq!(tun_summary.ip_location, "日本 · 东京");

    snap.network.adapters.pop();
    let direct_summary = build_network_proxy_summary(&snap, None, &probe);
    assert_eq!(direct_summary.network_name, "Intel(R) Wi-Fi 6E AX211");
    assert_eq!(direct_summary.public_ip, "203.0.113.42");
    assert_eq!(direct_summary.ip_location, "日本 · 东京");
}

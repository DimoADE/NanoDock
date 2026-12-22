//! Comprehensive unit tests for NanoIsland host lifecycle, Liquid Bridge hysteresis & VRAM
//! contraction, fullscreen/screenshot yield policy, monitor disconnect clamping, HUD deduplication,
//! and headless `--snap` scenes.

use shell_compositor::{BackdropStyle, RectPx};
use shell_ui::UiLocale;
use shell_ui::island::{
    IslandPhase, IslandStyleMode, NanoIslandState, nano_island_view,
};
use shell_win32::{
    DetachedIslandSlot, DisplayDescriptor, MonitorMetrics, MonitorTopology, NanoIslandPreferences,
};

use crate::cli::ShellCliArgs;
use crate::startup::resolve_launch_config;

use super::config::{
    is_quns_fullscreen_or_presentation, island_backdrop_style, should_enable_island_backdrop,
    should_suppress_island_for_ecology,
};
use super::controller::NanoIslandController;
use super::data_bridge::{
    format_volume_hud_payload, media_snapshot_to_island_activity,
    should_suppress_legacy_volume_hud,
};
use super::detached_pool::clamp_detached_slots_for_topology;
use super::scenes::{
    ISLAND_BRIDGE_SCENE_SIZE_DIP, ISLAND_COMPACT_SCENE_SIZE_DIP, ISLAND_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_SCENES, ISLAND_VERTICAL_SCENE_SIZE_DIP, resolve_headless_island_size_dip,
};

fn build_test_runtime() -> std::sync::Arc<crate::state::ShellRuntime> {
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
    assert!(!ctrl.push_hud(hud, &rt));
    assert_eq!(ctrl.hwnd(), 0);
    assert!(ctrl.last_window_rect_px().is_none());
}

#[test]
fn backdrop_enabled_for_liquid_and_frosted_glass_without_reduce_transparency() {
    assert!(should_enable_island_backdrop(IslandStyleMode::LiquidGlass, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::LiquidGlass, true));
    assert!(should_enable_island_backdrop(IslandStyleMode::Frosted, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::Frosted, true));
    assert!(!should_enable_island_backdrop(IslandStyleMode::Classic, false));
    assert!(!should_enable_island_backdrop(IslandStyleMode::Classic, true));
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::LiquidGlass),
        BackdropStyle::dock_liquid_glass(30)
    );
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::Frosted),
        BackdropStyle::regular_glass()
    );
    assert_eq!(
        island_backdrop_style(30, IslandStyleMode::Classic),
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

    let main_rect = RectPx::new(840, 10, 1080, 44);
    ctrl.set_test_compact_rect(main_rect);
    let det_size = (180, 72);

    // 1. Far away (120 DIP below main): bridge stays inactive, window stays tight compact size.
    let far = ctrl.begin_or_update_detached_drag("focus_pomodoro", (960, 200), det_size, &rt);
    assert!(!far.bridging);
    assert!(far.same_monitor);
    assert!(far.gap_dip > 80.0);
    assert_eq!(far.canvas_rect_px, main_rect);

    // 2. Approach within <= 64 DIP (e.g. 40 DIP gap): bridge activates and expands canvas tightly.
    // main.bottom = 44; detached top = cy - 36 -> for 40 DIP gap, top = 84 => cy = 120.
    let near = ctrl.begin_or_update_detached_drag("focus_pomodoro", (960, 120), det_size, &rt);
    assert!(near.bridging);
    assert!(near.gap_dip <= 64.0);
    assert!(near.canvas_rect_px.height() > main_rect.height());
    assert!(ctrl.bridge_session().is_some_and(|s| s.bridging));

    // 3. Hysteresis band (between 64 DIP and 80 DIP, e.g. 72 DIP gap => top=116 => cy=152):
    // bridge MUST stay active!
    let hyst = ctrl.begin_or_update_detached_drag("focus_pomodoro", (960, 152), det_size, &rt);
    assert!(hyst.bridging, "bridge must remain active in 64..=80 DIP hysteresis band");
    assert!(hyst.gap_dip > 64.0 && hyst.gap_dip <= 80.0);

    // 4. Pull beyond 80 DIP (e.g. 96 DIP gap => top=140 => cy=176): bridge releases and main window
    // IMMEDIATELY contracts back to tight compact bounds (freeing bridge canvas VRAM!).
    let released = ctrl.begin_or_update_detached_drag("focus_pomodoro", (960, 176), det_size, &rt);
    assert!(!released.bridging);
    assert_eq!(released.canvas_rect_px, main_rect);
    assert_eq!(ctrl.last_window_rect_px(), Some(main_rect));

    // 5. Cross-monitor mixed-DPI safety: cursor on secondary monitor (x = -400) never bridges.
    let other_mon = ctrl.begin_or_update_detached_drag("focus_pomodoro", (-400, 60), det_size, &rt);
    assert!(!other_mon.same_monitor);
    assert!(!other_mon.bridging);
    assert_eq!(other_mon.canvas_rect_px, main_rect);

    // 6. Finish drag while bridging merges cleanly and clears bridge session.
    let _ = ctrl.begin_or_update_detached_drag("focus_pomodoro", (960, 110), det_size, &rt);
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
    assert!(slot.x_dip >= 0 && slot.x_dip < 1920);
    assert!(slot.y_dip >= 0 && slot.y_dip < 1080);
}

#[test]
fn all_twenty_seven_headless_island_scenes_build_and_resolve_sizes() {
    assert_eq!(ISLAND_SCENES.len(), 27);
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
        if name.starts_with("expanded-")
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
        thumbnail_rgba: None,
    };
    let act = media_snapshot_to_island_activity(&snap, "Lyric").expect("active media");
    assert!(act.playing);
    assert_eq!(act.lyric_line, "Lyric");
}

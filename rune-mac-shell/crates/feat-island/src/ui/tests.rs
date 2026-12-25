use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use shell_widget_ir::{
    FontRole, KeyedWidgetNode, SemanticRole, WidgetBackground, WidgetNode, WidgetSize, WidgetTree,
};

use shell_ui::colors::{island_palette, island_palette_for_style};
use nano_i18n::UiLocale;
use shell_ui::motion::{
    SPRING_ISLAND_BRIDGE, SPRING_ISLAND_COLLAPSE, SPRING_ISLAND_DETACH, SPRING_ISLAND_EXPAND,
};

use super::*;

#[test]
fn initial_state_is_strict_zero_fps_idle() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    assert_eq!(s.phase, IslandPhase::Compact);
    let res = s.step(1.0 / 60.0);
    assert!(!res.needs_frame);
    assert_eq!(res.next_wake_secs, None);
    assert!(!res.structure_changed);

    // Pausing media keeps strict 0-fps idle.
    s.media = Some(IslandMediaActivity {
        playing: false,
        title: "Paused Track".into(),
        ..Default::default()
    });
    let res2 = s.step(1.0 / 60.0);
    assert!(!res2.needs_frame);
    assert_eq!(res2.next_wake_secs, None);
}

#[test]
fn hover_delay_reports_exact_next_wake_and_auto_expands() {
    let cfg = NanoIslandConfig {
        expand_trigger: IslandExpandTrigger::Hover,
        hover_expand_delay_ms: 250,
        ..Default::default()
    };
    // Under Reduce Motion, hover delay stays strictly 0-FPS idle and reports exact next_wake_secs.
    let mut rm_state = NanoIslandState::new(cfg.clone());
    rm_state.reduce_motion = true;
    rm_state.on_pointer_enter();
    let rm_first = rm_state.step(0.05);
    assert!(!rm_first.needs_frame);
    let rem = rm_first.next_wake_secs.expect("pending hover timer wake");
    assert!((rem - 0.20).abs() < 1e-4, "expected 0.20s remaining, got {rem}");

    // With motion enabled, hovering activates anticipatory hover-swell while counting down to expand.
    let mut s = NanoIslandState::new(cfg);
    let base_rect = s.current_capsule_rect_dip(480.0, 260.0);
    s.on_pointer_enter();
    assert_eq!(s.phase, IslandPhase::Compact);

    let first = s.step(0.05);
    assert!(first.needs_frame, "hover swell spring should animate smoothly during hover wait");
    assert!(s.hover_swell.value() > 0.0);
    let swelled_rect = s.current_capsule_rect_dip(480.0, 260.0);
    assert!(swelled_rect[2] > base_rect[2] && swelled_rect[3] > base_rect[3]);

    let trigger = s.step(0.21);
    assert_eq!(s.phase, IslandPhase::Expanded);
    assert!(trigger.structure_changed);
    assert!(trigger.needs_frame, "expand springs should animate");

    // Step until settled and verify strict 0-fps idle afterward.
    for _ in 0..120 {
        if !s.step(1.0 / 60.0).needs_frame {
            break;
        }
    }
    let settled = s.step(1.0 / 60.0);
    assert!(!settled.needs_frame);
    assert_eq!(settled.next_wake_secs, None);
}

#[test]
fn click_only_trigger_does_not_hover_expand() {
    let cfg = NanoIslandConfig {
        expand_trigger: IslandExpandTrigger::ClickOnly,
        ..Default::default()
    };
    let mut s = NanoIslandState::new(cfg);
    s.on_pointer_enter();
    assert!(s.hover_timer_secs.is_none());
    let res = s.step(1.0);
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(!res.needs_frame);

    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::Expanded);
    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::Compact);
}

#[test]
fn auto_hide_and_system_hud_wake_fall_back_to_hidden_edge() {
    let cfg = NanoIslandConfig {
        auto_hide: true,
        auto_hide_delay_secs: 4,
        ..Default::default()
    };
    let mut s = NanoIslandState::new(cfg);
    s.reduce_motion = true;

    let mid = s.step(1.5);
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(!mid.needs_frame);
    let rem = mid.next_wake_secs.expect("auto-hide timer");
    assert!((rem - 2.5).abs() < 1e-4);

    let hidden = s.step(2.6);
    assert_eq!(s.phase, IslandPhase::HiddenEdge);
    assert!(hidden.structure_changed);
    assert!(!hidden.needs_frame);

    // Trigger system HUD alert -> wakes temporarily for 3.0s.
    s.trigger_system_hud(IslandSystemHudActivity {
        kind: IslandHudKind::Volume,
        title: "Volume".into(),
        detail: "65%".into(),
        level_01: Some(0.65),
        expires_in_secs: 3.0,
    });
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(s.system_hud.is_some());

    let during_hud = s.step(1.0);
    assert_eq!(s.phase, IslandPhase::Compact);
    let hud_rem = during_hud.next_wake_secs.expect("HUD expiry wake");
    assert!((hud_rem - 2.0).abs() < 1e-4);

    let after_hud = s.step(2.1);
    assert!(s.system_hud.is_none());
    assert_eq!(s.phase, IslandPhase::HiddenEdge);
    assert!(after_hud.structure_changed);
    assert!(!after_hud.needs_frame);
    assert_eq!(after_hud.next_wake_secs, None);
}

#[test]
fn liquid_bridge_64_80_dip_hysteresis_and_finish_callbacks() {
    let merged_flag = Arc::new(AtomicBool::new(false));
    let detached_flag = Arc::new(AtomicBool::new(false));
    let merged_cb = Arc::clone(&merged_flag);
    let detached_cb = Arc::clone(&detached_flag);

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.callbacks.on_merge_module = Some(Arc::new(move |_| {
        merged_cb.store(true, Ordering::SeqCst);
    }));
    s.callbacks.on_detach_module = Some(Arc::new(move |_, _| {
        detached_cb.store(true, Ordering::SeqCst);
    }));

    s.begin_detach_drag("focus_pomodoro".into(), [120.0, 12.0, 196.0, 82.0]);
    assert_eq!(s.phase, IslandPhase::BridgingMerge);

    // Pull beyond 80 DIP -> releases bridge to DraggingDetach.
    s.update_bridge_proximity([120.0, 140.0, 196.0, 82.0], 85.0);
    assert_eq!(s.phase, IslandPhase::DraggingDetach);

    // Approach to 72 DIP (> 64 activate threshold) -> stays DraggingDetach.
    s.update_bridge_proximity([120.0, 118.0, 196.0, 82.0], 72.0);
    assert_eq!(s.phase, IslandPhase::DraggingDetach);

    // Cross <= 64 DIP -> activates BridgingMerge.
    s.update_bridge_proximity([120.0, 100.0, 196.0, 82.0], 60.0);
    assert_eq!(s.phase, IslandPhase::BridgingMerge);

    // Pull back to 72 DIP (<= 80 release threshold) -> hysteresis keeps BridgingMerge!
    s.update_bridge_proximity([120.0, 118.0, 196.0, 82.0], 72.0);
    assert_eq!(s.phase, IslandPhase::BridgingMerge);

    // Release while bridged -> merges back!
    assert!(s.finish_detach_drag());
    assert!(merged_flag.load(Ordering::SeqCst));
    assert!(!detached_flag.load(Ordering::SeqCst));
    assert_eq!(s.phase, IslandPhase::Compact);

    // Second drag released past 80 DIP -> detaches as standalone!
    s.begin_detach_drag("weather_air".into(), [120.0, 12.0, 196.0, 82.0]);
    s.update_bridge_proximity([260.0, 180.0, 196.0, 82.0], 92.0);
    assert_eq!(s.phase, IslandPhase::DraggingDetach);
    assert!(!s.finish_detach_drag());
    assert!(detached_flag.load(Ordering::SeqCst));
}

#[test]
fn reduce_motion_forces_zero_smooth_k_and_fast_80ms_bridge_fade() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.reduce_motion = true;
    s.begin_detach_drag("desk_hub".into(), [100.0, 52.0, 196.0, 82.0]);
    s.update_bridge_proximity([100.0, 52.0, 196.0, 82.0], 20.0);

    let main_rect = s.current_capsule_rect_dip(420.0, 240.0);
    let spec = build_liquid_bridge_spec(&s, main_rect, [100.0, 52.0, 196.0, 82.0], 20.0);
    assert_eq!(spec.smooth_k_pt, 0.0, "Reduce Motion must force smooth_k == 0.0");

    // Verify opacity spring settles from 0.0 -> 1.0 within <= 80ms!
    let dt = 1.0 / 240.0;
    let mut elapsed_ms = 0.0_f32;
    while s.bridge_opacity.is_animating() && elapsed_ms < 200.0 {
        s.step(dt);
        elapsed_ms += dt * 1000.0;
    }
    assert!(
        elapsed_ms <= 80.0 + 1e-3,
        "Reduce Motion bridge opacity fade took {elapsed_ms:.2}ms (must be <= 80ms)"
    );
    assert!((s.bridge_opacity.value() - 1.0).abs() < 1e-3);

    // Without Reduce Motion, gap=20 DIP produces positive smooth_k.
    s.reduce_motion = false;
    let glass_spec = build_liquid_bridge_spec(&s, main_rect, [100.0, 52.0, 196.0, 82.0], 20.0);
    assert!(glass_spec.smooth_k_pt > 5.0);
}

#[test]
fn top_menubar_fusion_clamps_width_to_safe_width() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        dock_mode: IslandDockMode::TopMenubarFusion,
        scale_percent: 120,
        ..Default::default()
    });
    assert!((s.effective_scale() - 1.0).abs() < 1e-6);
    let (unclamped_w, _) = s.compact_size_dip();
    assert!((unclamped_w - ISLAND_COMPACT_W_DIP).abs() < 1e-3);

    s.menubar_safe_width_dip = Some(168.0);
    let (clamped_w, _) = s.compact_size_dip();
    assert!(clamped_w <= 168.0 + 1e-3);
    assert!(clamped_w >= ISLAND_COMPACT_MIN_W_DIP);

    // TopFloating is not clamped by menubar_safe_width_dip.
    s.config.dock_mode = IslandDockMode::TopFloating;
    let (floating_w, _) = s.compact_size_dip();
    assert!((floating_w - ISLAND_COMPACT_W_DIP).abs() < 1e-3);
}

#[test]
fn left_and_right_dock_modes_report_vertical_dimensions() {
    for (pref, mode) in [
        (2, IslandDockMode::LeftVertical),
        (3, IslandDockMode::RightVertical),
    ] {
        assert_eq!(IslandDockMode::from_pref(pref), mode);
        assert!(mode.is_vertical());

        let s = NanoIslandState::new(NanoIslandConfig {
            dock_mode: mode,
            scale_percent: 100,
            ..Default::default()
        });
        let (w, h) = s.compact_size_dip();
        assert!((38.0..=42.0).contains(&w), "vertical width {w} out of 38..=42");
        assert!((140.0..=196.0).contains(&h), "vertical height {h} out of 140..=196");
    }
    assert!(!IslandDockMode::TopMenubarFusion.is_vertical());
    assert!(!IslandDockMode::TopFloating.is_vertical());
    assert!(!IslandDockMode::BottomEdge.is_vertical());
}

pub(super) fn sample_widget_tree() -> WidgetTree {
    WidgetTree {
        manifest_id: "focus_pomodoro".into(),
        size: WidgetSize::IslandExpanded,
        background: WidgetBackground::SystemGlass,
        root: KeyedWidgetNode::new(
            "root",
            WidgetNode::Text {
                value: "Focus 24:59".into(),
                font: FontRole::Title,
                size_dip: 14.0,
                bold: true,
                tabular_nums: true,
                max_lines: 1,
                role: SemanticRole::Primary,
            },
        ),
        next_refresh_secs: 60,
        smart_relevance_score: 0.8,
        skeleton_loading: false,
    }
}

#[test]
fn views_construct_cleanly_across_all_optical_modes_and_phases() {
    let modes = [
        (false, IslandStyleMode::LiquidGlass, false),
        (true, IslandStyleMode::LiquidGlass, false),
        (false, IslandStyleMode::Frosted, false),
        (true, IslandStyleMode::Frosted, false),
        (false, IslandStyleMode::Classic, false),
        (true, IslandStyleMode::Classic, false),
        (false, IslandStyleMode::LiquidGlass, true),
        (true, IslandStyleMode::LiquidGlass, true),
        (false, IslandStyleMode::Frosted, true),
        (true, IslandStyleMode::Classic, true),
    ];

    for (dark, style_mode, rt) in modes {
        let mut s = NanoIslandState::new(NanoIslandConfig {
            style_mode,
            ..Default::default()
        });
        s.dark_mode = dark;
        s.reduce_transparency = rt;
        s.media = Some(IslandMediaActivity {
            playing: true,
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: "Hurry Up".into(),
            lyric_line: "Waiting in a car".into(),
            progress_01: 0.42,
            elapsed_secs: 98,
            duration_secs: 243,
            thumbnail: None,
            audio_levels: [0.4, 0.8, 0.6, 0.5],
            ..Default::default()
        });
        s.network = Some(IslandNetworkActivity {
            down_kbps: 2450.0,
            up_kbps: 312.0,
        });
        s.mounted_cards.push(IslandPluginCard {
            widget_id: "focus_pomodoro".into(),
            title: "Focus".into(),
            summary: "25:00".into(),
            accent_rgb: [255, 159, 10],
            tree_compact: Some(sample_widget_tree()),
            tree_expanded: Some(sample_widget_tree()),
            tree_vertical: None,
            tree_detached: Some(sample_widget_tree()),
        });

        // HiddenEdge
        s.phase = IslandPhase::HiddenEdge;
        let _ = nano_island_view(&s);

        // Horizontal Compact
        s.phase = IslandPhase::Compact;
        let _ = nano_island_view(&s);

        // Vertical Compact
        s.config.dock_mode = IslandDockMode::LeftVertical;
        let _ = nano_island_view(&s);
        s.config.dock_mode = IslandDockMode::TopMenubarFusion;

        // Expanded (Media, Network, Plugin, HUD)
        s.phase = IslandPhase::Expanded;
        let _ = nano_island_view(&s);
        s.show_lyrics_panel = true;
        let _ = nano_island_view(&s);
        s.active_tab_widget_id = Some("__network__".into());
        let _ = nano_island_view(&s);
        s.active_tab_widget_id = Some("focus_pomodoro".into());
        let _ = nano_island_view(&s);
        s.active_tab_widget_id = None;
        s.system_hud = Some(IslandSystemHudActivity {
            kind: IslandHudKind::BluetoothBattery,
            title: "AirPods Pro".into(),
            detail: "88%".into(),
            level_01: Some(0.88),
            expires_in_secs: 2.5,
        });
        let _ = nano_island_view(&s);

        // BridgingMerge
        s.begin_detach_drag("focus_pomodoro".into(), [120.0, 56.0, 196.0, 82.0]);
        s.update_bridge_proximity([120.0, 56.0, 196.0, 82.0], 28.0);
        let _ = nano_island_view(&s);

        // Detached standalone card (tree + media + network fallback)
        let mut detached = DetachedIslandState::new("focus_pomodoro", "Focus");
        detached.dark_mode = dark;
        detached.style_mode = style_mode;
        detached.reduce_transparency = rt;
        detached.tree = Some(sample_widget_tree());
        let _ = detached_island_view(&detached);

        detached.tree = None;
        detached.media_fallback = s.media.clone();
        let _ = detached_island_view(&detached);

        detached.media_fallback = None;
        detached.network_fallback = s.network;
        let _ = detached_island_view(&detached);
    }
}

#[test]
fn copy_palettes_and_springs_match_invariants() {
    for locale in UiLocale::ALL {
        let c = island_copy(*locale);
        for field in [
            c.island_name,
            c.empty_idle,
            c.now_playing,
            c.not_playing,
            c.lyrics_toggle,
            c.lyrics_empty,
            c.detach_module,
            c.merge_back,
            c.recall_all,
            c.island_settings,
            c.widget_workshop,
            c.network_download,
            c.network_upload,
            c.merge_hint,
            c.prev_page,
            c.next_page,
        ] {
            assert!(!field.is_empty());
            assert!(!field.contains("DIP"));
            assert!(!field.contains("px"));
            assert!(!field.contains("::"));
        }
    }

    let light_glass = island_palette(false, false, false);
    let dark_glass = island_palette(true, false, false);
    let obsidian = island_palette(true, true, false);
    let classic_light = island_palette_for_style(false, IslandStyleMode::Classic, false);
    let frosted_light = island_palette_for_style(false, IslandStyleMode::Frosted, false);
    let frosted_dark = island_palette_for_style(true, IslandStyleMode::Frosted, false);
    let reduced_light = island_palette(false, false, true);
    assert!(obsidian.surface_bg.a >= 0.95);
    assert!(classic_light.surface_bg.a >= 0.97);
    assert_ne!(classic_light.surface_bg, obsidian.surface_bg);
    assert_ne!(frosted_light.surface_bg, frosted_dark.surface_bg);
    assert!(reduced_light.surface_bg.a >= 0.98);
    assert_ne!(light_glass.surface_bg, dark_glass.surface_bg);

    assert_eq!(IslandStyleMode::from_pref(0), IslandStyleMode::LiquidGlass);
    assert_eq!(IslandStyleMode::from_pref(1), IslandStyleMode::Classic);
    assert_eq!(IslandStyleMode::from_pref(2), IslandStyleMode::Frosted);
    assert_eq!(IslandColorScheme::from_pref(0), IslandColorScheme::System);
    assert_eq!(IslandColorScheme::from_pref(1), IslandColorScheme::Light);
    assert_eq!(IslandColorScheme::from_pref(2), IslandColorScheme::Dark);
    assert!(IslandColorScheme::System.resolve_dark(true));
    assert!(!IslandColorScheme::System.resolve_dark(false));
    assert!(!IslandColorScheme::Light.resolve_dark(true));
    assert!(IslandColorScheme::Dark.resolve_dark(false));

    assert!((SPRING_ISLAND_EXPAND.duration - 0.24).abs() < 1e-6);
    assert!((SPRING_ISLAND_EXPAND.bounce - 0.10).abs() < 1e-6);
    assert!((SPRING_ISLAND_COLLAPSE.duration - 0.18).abs() < 1e-6);
    assert_eq!(SPRING_ISLAND_COLLAPSE.bounce, 0.0);
    assert!((SPRING_ISLAND_DETACH.duration - 0.20).abs() < 1e-6);
    assert!((SPRING_ISLAND_DETACH.bounce - 0.08).abs() < 1e-6);
    assert!((SPRING_ISLAND_BRIDGE.duration - 0.16).abs() < 1e-6);
    assert_eq!(SPRING_ISLAND_BRIDGE.bounce, 0.0);
}

#[test]
fn wheel_arrows_dots_and_keyboard_switch_pages_with_cooldown_and_wrap() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.mounted_cards = vec![
        IslandPluginCard {
            widget_id: "focus_pomodoro".into(),
            title: "Pomodoro".into(),
            summary: "25:00".into(),
            accent_rgb: [255, 69, 58],
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        },
        IslandPluginCard {
            widget_id: "weather_air".into(),
            title: "Weather".into(),
            summary: "22°".into(),
            accent_rgb: [90, 200, 250],
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        },
    ];
    assert_eq!(
        s.available_page_ids(),
        vec![
            ISLAND_PAGE_MEDIA,
            ISLAND_PAGE_NETWORK,
            "focus_pomodoro",
            "weather_air"
        ]
    );
    assert_eq!(s.active_page_index(), 0);

    // Wheel switching is disabled by default: wheel never flips pages until opted in.
    assert!(!s.config.wheel_switch_enabled);
    assert!(!s.handle_wheel_page_flip(-1.0, 0.5));
    assert_eq!(s.active_page_index(), 0);

    // Enable wheel page switching: wheel down -> next page; rapid event inside 180ms cooldown ignored.
    s.config.wheel_switch_enabled = true;
    assert!(s.handle_wheel_page_flip(-1.0, 1.0));
    assert_eq!(s.active_page_id(), ISLAND_PAGE_NETWORK);
    assert!(!s.handle_wheel_page_flip(-1.0, 1.05));
    assert_eq!(s.active_page_id(), ISLAND_PAGE_NETWORK);

    // After cooldown, step forward into Pomodoro, then wrap backwards via Wheel up.
    assert!(s.handle_wheel_page_flip(-1.0, 1.25));
    assert_eq!(s.active_page_id(), "focus_pomodoro");
    assert!(s.handle_wheel_page_flip(1.0, 1.50));
    assert_eq!(s.active_page_id(), ISLAND_PAGE_NETWORK);

    // Keyboard shortcuts: Right, 4 -> Weather, Right wraps to Media, Escape collapses.
    assert!(s.handle_key_page_nav(&rune::Key::Right));
    assert_eq!(s.active_page_id(), "focus_pomodoro");
    assert!(s.handle_key_page_nav(&rune::Key::Text("4".into())));
    assert_eq!(s.active_page_id(), "weather_air");
    assert!(s.handle_key_page_nav(&rune::Key::Right));
    assert_eq!(s.active_page_id(), ISLAND_PAGE_MEDIA);

    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::Expanded);
    let _expanded_view = nano_island_view(&s);
    assert!(s.handle_key_page_nav(&rune::Key::Escape));
    assert_eq!(s.phase, IslandPhase::Compact);
}

#[test]
fn edge_notch_flush_geometry_and_notch_edge_codes_cover_all_edges() {
    assert_eq!(IslandShapeStyle::from_pref(0), IslandShapeStyle::Capsule);
    assert_eq!(IslandShapeStyle::from_pref(1), IslandShapeStyle::EdgeNotch);
    assert_eq!(IslandShapeStyle::from_pref(99), IslandShapeStyle::Capsule);
    assert!(!IslandShapeStyle::Capsule.is_edge_notch());
    assert!(IslandShapeStyle::EdgeNotch.is_edge_notch());

    assert_eq!(IslandDockMode::TopMenubarFusion.notch_edge_code(), 1);
    assert_eq!(IslandDockMode::TopFloating.notch_edge_code(), 1);
    assert_eq!(IslandDockMode::BottomEdge.notch_edge_code(), 2);
    assert_eq!(IslandDockMode::LeftVertical.notch_edge_code(), 3);
    assert_eq!(IslandDockMode::RightVertical.notch_edge_code(), 4);

    let (cw, ch) = (500.0_f32, 300.0_f32);

    // Top flush (`y == 0.0`) across Center / Left / Right alignments with canvas padding clearance.
    for (dock, align, expected_x) in [
        (IslandDockMode::TopMenubarFusion, IslandAlign::Center, (cw - ISLAND_COMPACT_W_DIP) * 0.5),
        (IslandDockMode::TopFloating, IslandAlign::Left, ISLAND_MAIN_CANVAS_PAD_DIP),
        (
            IslandDockMode::TopFloating,
            IslandAlign::Right,
            cw - ISLAND_COMPACT_W_DIP - ISLAND_MAIN_CANVAS_PAD_DIP,
        ),
    ] {
        let s = NanoIslandState::new(NanoIslandConfig {
            shape_style: IslandShapeStyle::EdgeNotch,
            dock_mode: dock,
            horizontal_align: align,
            ..Default::default()
        });
        let [x, y, w, h] = s.current_capsule_rect_dip(cw, ch);
        assert_eq!(y, 0.0, "{dock:?} {align:?} must sit flush at y=0.0");
        assert!((x - expected_x).abs() < 1e-3, "expected x={expected_x}, got {x}");
        assert!((w - ISLAND_COMPACT_W_DIP).abs() < 1e-3);
        assert!((h - ISLAND_COMPACT_H_DIP).abs() < 1e-3);
    }

    // Bottom flush (`y == ch - h`).
    let bottom = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        dock_mode: IslandDockMode::BottomEdge,
        ..Default::default()
    });
    let [bx, by, bw, bh] = bottom.current_capsule_rect_dip(cw, ch);
    assert!((by - (ch - bh)).abs() < 1e-3);
    assert!((bx - (cw - bw) * 0.5).abs() < 1e-3);

    // Left vertical flush (`x == 0.0`) & Right vertical flush (`x == cw - w`).
    let left = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        dock_mode: IslandDockMode::LeftVertical,
        ..Default::default()
    });
    let [lx, ly, _lw, lh] = left.current_capsule_rect_dip(cw, ch);
    assert_eq!(lx, 0.0);
    assert!((ly - (ch - lh) * 0.5).abs() < 1e-3);

    let right = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        dock_mode: IslandDockMode::RightVertical,
        ..Default::default()
    });
    let [rx, ry, rw, rh] = right.current_capsule_rect_dip(cw, ch);
    assert!((rx - (cw - rw)).abs() < 1e-3);
    assert!((ry - (ch - rh) * 0.5).abs() < 1e-3);

    // Capsule keeps floating gap (`y == 4.0` on TopMenubarFusion, `x == 8.0` on LeftVertical).
    let floating = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::Capsule,
        ..Default::default()
    });
    assert_eq!(floating.current_capsule_rect_dip(cw, ch)[1], 4.0);
}

#[test]
fn edge_notch_views_and_bridge_spec_render_cleanly_across_styles_and_phases() {
    let modes = [
        (false, IslandStyleMode::LiquidGlass, false),
        (true, IslandStyleMode::LiquidGlass, false),
        (false, IslandStyleMode::Frosted, false),
        (true, IslandStyleMode::Frosted, false),
        (false, IslandStyleMode::Classic, false),
        (true, IslandStyleMode::Classic, false),
        (false, IslandStyleMode::LiquidGlass, true),
        (true, IslandStyleMode::Classic, true),
    ];

    for (dark, style_mode, rt) in modes {
        let mut s = NanoIslandState::new(NanoIslandConfig {
            shape_style: IslandShapeStyle::EdgeNotch,
            style_mode,
            ..Default::default()
        });
        s.dark_mode = dark;
        s.reduce_transparency = rt;
        s.media = Some(IslandMediaActivity {
            playing: true,
            title: "Notch Track".into(),
            artist: "M83".into(),
            lyric_line: "Concave ears".into(),
            ..Default::default()
        });
        s.network = Some(IslandNetworkActivity {
            down_kbps: 5120.0,
            up_kbps: 640.0,
        });

        // Compact Top EdgeNotch
        s.phase = IslandPhase::Compact;
        let _ = nano_island_view(&s);

        // Expanded Top EdgeNotch
        s.phase = IslandPhase::Expanded;
        s.expand_progress.snap(1.0);
        let exp_rect = s.current_capsule_rect_dip(420.0, 240.0);
        assert_eq!(exp_rect[1], 0.0);
        let _ = nano_island_view(&s);

        let exp_spec = build_liquid_bridge_spec(&s, exp_rect, [100.0, 210.0, 160.0, 44.0], 20.0);
        assert_eq!(exp_spec.notch_edge, 1);
        assert!((exp_spec.radius_a_pt - 24.0).abs() < 1e-3);

        // Vertical Left/Right EdgeNotch
        s.phase = IslandPhase::Compact;
        s.expand_progress.snap(0.0);
        for (dock, code) in [
            (IslandDockMode::LeftVertical, 3u8),
            (IslandDockMode::RightVertical, 4u8),
            (IslandDockMode::BottomEdge, 2u8),
        ] {
            s.config.dock_mode = dock;
            let r = s.current_capsule_rect_dip(420.0, 240.0);
            let _ = nano_island_view(&s);
            let spec = build_liquid_bridge_spec(&s, r, [120.0, 96.0, 160.0, 44.0], 24.0);
            assert_eq!(spec.notch_edge, code);
            assert!((10.0..=16.0).contains(&spec.radius_a_pt));
        }

        // BridgingMerge on Top EdgeNotch
        s.config.dock_mode = IslandDockMode::TopMenubarFusion;
        s.begin_detach_drag("desk_hub".into(), [120.0, 56.0, 196.0, 82.0]);
        s.update_bridge_proximity([120.0, 56.0, 196.0, 82.0], 22.0);
        let _ = nano_island_view(&s);
    }
}

#[test]
fn hidden_edge_probe_rect_stays_strictly_inside_6dip_window_on_all_edges_and_animates_smoothly() {
    for shape in [IslandShapeStyle::Capsule, IslandShapeStyle::EdgeNotch] {
        for dock in [
            IslandDockMode::TopMenubarFusion,
            IslandDockMode::TopFloating,
            IslandDockMode::BottomEdge,
            IslandDockMode::LeftVertical,
            IslandDockMode::RightVertical,
        ] {
            let mut s = NanoIslandState::new(NanoIslandConfig {
                shape_style: shape,
                dock_mode: dock,
                auto_hide: true,
                ..Default::default()
            });
            s.phase = IslandPhase::HiddenEdge;
            s.edge_reveal.snap(0.0);
            let (cw, ch) = if dock.is_vertical() {
                (6.0, 72.0)
            } else {
                (72.0, 6.0)
            };
            let [x, y, w, h] = s.current_capsule_rect_dip(cw, ch);
            assert!(x >= 0.0 && y >= 0.0, "{shape:?} {dock:?} negative origin: [{x},{y},{w},{h}]");
            assert!(
                x + w <= cw + 1e-3 && y + h <= ch + 1e-3,
                "{shape:?} {dock:?} clipped outside probe ({cw}x{ch}): [{x},{y},{w},{h}]"
            );
            assert!(w > 0.0 && h > 0.0);
        }
    }

    // Continuous edge_reveal and expand_progress interpolation (monotonic, no sudden snap).
    let mut anim = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::Capsule,
        dock_mode: IslandDockMode::TopFloating,
        ..Default::default()
    });
    anim.edge_reveal.snap(1.0);
    let full = anim.current_capsule_rect_dip(420.0, 240.0);
    anim.edge_reveal.snap(0.5);
    let mid = anim.current_capsule_rect_dip(420.0, 240.0);
    anim.edge_reveal.snap(0.0);
    let hidden = anim.current_capsule_rect_dip(420.0, 240.0);
    assert!(full[2] > mid[2] && mid[2] > hidden[2]);
    assert!(full[3] > mid[3] && mid[3] > hidden[3]);
    assert!(full[1] > mid[1] && mid[1] > hidden[1]);

    // Continuous corner radius morph across expand_progress.
    anim.edge_reveal.snap(1.0);
    anim.expand_progress.snap(0.0);
    let r_compact = anim.capsule_corner_radius_dip(anim.current_capsule_rect_dip(420.0, 240.0));
    anim.expand_progress.snap(1.0);
    let r_expanded = anim.capsule_corner_radius_dip(anim.current_capsule_rect_dip(420.0, 240.0));
    assert!((r_compact - ISLAND_COMPACT_H_DIP * 0.5).abs() < 1e-3);
    assert!((r_expanded - 24.0).abs() < 1e-3);
}

#[test]
fn apply_config_hot_toggles_auto_hide_and_recovers_from_hidden_edge() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    assert!(s.auto_hide_timer_secs.is_none());

    // Enabling auto_hide at runtime immediately arms the countdown timer.
    let mut on_cfg = s.config.clone();
    on_cfg.auto_hide = true;
    on_cfg.auto_hide_delay_secs = 3;
    s.apply_config(on_cfg);
    assert_eq!(s.auto_hide_timer_secs, Some(3.0));

    // Stepping past delay transitions into HiddenEdge.
    s.reduce_motion = true;
    let _ = s.step(3.1);
    assert_eq!(s.phase, IslandPhase::HiddenEdge);

    // Disabling auto_hide immediately restores Compact and reveals capsule.
    let mut off_cfg = s.config.clone();
    off_cfg.auto_hide = false;
    s.apply_config(off_cfg);
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(s.auto_hide_timer_secs.is_none());
    assert!((s.edge_reveal.value() - 1.0).abs() < 1e-3);
}

#[test]
fn animated_liquid_bridge_detach_and_merge_choreography_complete_cleanly() {
    let detached = Arc::new(AtomicBool::new(false));
    let merged = Arc::new(AtomicBool::new(false));
    let det_cb = Arc::clone(&detached);
    let mrg_cb = Arc::clone(&merged);

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.canvas_size_dip = (440.0, 260.0);
    s.callbacks.on_detach_module = Some(Arc::new(move |_, _| {
        det_cb.store(true, Ordering::SeqCst);
    }));
    s.callbacks.on_merge_module = Some(Arc::new(move |_| {
        mrg_cb.store(true, Ordering::SeqCst);
    }));

    let main_anchor = [100.0, 24.0, 240.0, 34.0];
    s.start_animated_detach(
        "focus_pomodoro".into(),
        main_anchor,
        [122.0, 154.0],
        (ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP),
    );
    assert_eq!(s.phase, IslandPhase::BridgingMerge);
    assert_eq!(s.current_capsule_rect_dip(440.0, 260.0), main_anchor);

    let mut saw_dragging_detach = false;
    for _ in 0..180 {
        let _ = s.step(1.0 / 60.0);
        if s.phase == IslandPhase::DraggingDetach {
            saw_dragging_detach = true;
        }
        if detached.load(Ordering::SeqCst) {
            break;
        }
    }
    assert!(saw_dragging_detach, "detach spring must cross 80 DIP release into DraggingDetach");
    assert!(detached.load(Ordering::SeqCst), "animated detach must invoke on_detach_module");
    // Flicker-free handoff holds the separated pill on the main canvas until host confirms first paint.
    assert_eq!(s.phase, IslandPhase::DraggingDetach);
    let held = s.bridge_drag.as_ref().expect("bridge_drag held during detached handoff");
    assert!(held.is_awaiting_handoff());
    assert!(held.gap_dip > ISLAND_BRIDGE_RELEASE_GAP_DIP);
    assert!(s.complete_detached_handoff("focus_pomodoro"));
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(s.bridge_drag.is_none());

    // Now simulate animated merge-back suck-in.
    s.begin_detach_drag_anchored("focus_pomodoro".into(), [122.0, 96.0, 196.0, 82.0], Some(main_anchor));
    s.update_bridge_proximity([122.0, 96.0, 196.0, 82.0], 38.0);
    assert!(s.start_animated_merge());
    for _ in 0..180 {
        let _ = s.step(1.0 / 60.0);
        if merged.load(Ordering::SeqCst) {
            break;
        }
    }
    assert!(merged.load(Ordering::SeqCst), "animated merge must invoke on_merge_module");
    assert_eq!(s.phase, IslandPhase::Compact);

    // Detached window hidden_for_bridge stays mountable with zero visual chrome.
    let mut det = DetachedIslandState::new("focus_pomodoro", "Focus");
    det.hidden_for_bridge = true;
    let _ = detached_island_view(&det);
}

#[test]
fn bug07_click_does_not_leak_main_drag_and_threshold_emits_down_then_move() {
    use std::sync::Mutex;

    let events: Arc<Mutex<Vec<IslandDragPhase>>> = Arc::new(Mutex::new(Vec::new()));
    let ev_cb = Arc::clone(&events);

    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.callbacks.on_drag_main_island_phase = Some(Arc::new(move |phase, _| {
        ev_cb.lock().unwrap().push(phase);
    }));

    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (420.0, 240.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);

    // Simple click with < 4 DIP jitter: must NOT emit IslandDragPhase::Down/Move/Up.
    let rect = rt.state.current_capsule_rect_dip(420.0, 240.0);
    let cx = rect[0] + rect[2] * 0.5;
    let cy = rect[1] + rect[3] * 0.5;
    rt.pointer_down(cx, cy);
    rt.pointer_move(cx + 1.5, cy + 1.0);
    rt.pointer_up(cx + 1.5, cy + 1.0);
    rt.frame(0.016);
    assert!(
        events.lock().unwrap().is_empty(),
        "simple click must never fire on_drag_main_island_phase, got {:?}",
        *events.lock().unwrap()
    );

    // Reset back to Compact and perform a real >= 4 DIP drag.
    rt.update(|st, _| {
        st.collapse();
        st.expand_progress.snap(0.0);
    });
    rt.frame(0.032);

    let rect2 = rt.state.current_capsule_rect_dip(420.0, 240.0);
    let cx2 = rect2[0] + rect2[2] * 0.5;
    let cy2 = rect2[1] + rect2[3] * 0.5;
    rt.pointer_down(cx2, cy2);
    rt.pointer_move(cx2 + 2.0, cy2); // still under 4 DIP
    assert!(events.lock().unwrap().is_empty());
    rt.pointer_move(cx2 + 12.0, cy2 + 6.0); // crosses 4 DIP -> emits Down + Move
    rt.pointer_move(cx2 + 24.0, cy2 + 12.0); // subsequent Move
    rt.pointer_up(cx2 + 24.0, cy2 + 12.0); // emits Up
    rt.frame(0.048);

    let got = events.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            IslandDragPhase::Down,
            IslandDragPhase::Move,
            IslandDragPhase::Move,
            IslandDragPhase::Up,
        ]
    );
}

#[test]
fn bug08_wall_dt_timers_decoupled_from_spring_dt_and_zero_frame_jump() {
    let cfg = NanoIslandConfig {
        auto_hide: true,
        auto_hide_delay_secs: 30,
        ..Default::default()
    };
    let mut s = NanoIslandState::new(cfg);
    s.reduce_motion = false;
    assert_eq!(s.auto_hide_timer_secs, Some(30.0));

    // One long idle wake of 30.0s wall_dt with 1/30s spring_dt must complete auto_hide immediately
    // while starting edge_reveal cleanly at dt=0 (still at 1.0, not jumped!) and requesting a frame.
    let res = s.step_with_dts(30.0, 1.0 / 30.0);
    assert_eq!(s.phase, IslandPhase::HiddenEdge);
    assert!(res.structure_changed);
    assert!(res.needs_frame, "newly triggered edge_reveal spring must request next frame");
    assert!(
        (s.edge_reveal.value() - 1.0).abs() < 1e-4,
        "freshly triggered spring must start at value 1.0 on frame 0 without 33ms jump, got {}",
        s.edge_reveal.value()
    );

    // Next frame advances the spring cleanly.
    let next = s.step_with_dts(1.0 / 60.0, 1.0 / 60.0);
    assert!(next.needs_frame);
    assert!(s.edge_reveal.value() < 1.0);
}

#[test]
fn bug09_bug13_safe_bridge_cancel_disable_wake_guard_hysteresis_and_alert_pulse() {
    let detached = Arc::new(AtomicBool::new(false));
    let merged = Arc::new(AtomicBool::new(false));
    let det_cb = Arc::clone(&detached);
    let mrg_cb = Arc::clone(&merged);

    let mut s = NanoIslandState::new(NanoIslandConfig {
        auto_hide: true,
        auto_hide_delay_secs: 4,
        ..Default::default()
    });
    s.callbacks.on_detach_module = Some(Arc::new(move |_, _| {
        det_cb.store(true, Ordering::SeqCst);
    }));
    s.callbacks.on_merge_module = Some(Arc::new(move |_| {
        mrg_cb.store(true, Ordering::SeqCst);
    }));

    // Begin bridge drag -> toggle_expand must be ignored so bridge_drag is never silently dropped.
    s.begin_detach_drag("focus_pomodoro".into(), [100.0, 48.0, 196.0, 82.0]);
    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::BridgingMerge);
    assert!(s.bridge_drag.is_some());

    // Liquid bridge spec stays connected in 64..80 DIP hysteresis band and uses radius_b == 24.0.
    let main_rect = s.current_capsule_rect_dip(420.0, 240.0);
    let spec_72 = build_liquid_bridge_spec(&s, main_rect, [100.0, 110.0, 196.0, 82.0], 72.0);
    assert!(spec_72.smooth_k_pt > 0.0, "smooth_k must stay positive at 72 DIP inside 80 DIP band");
    assert!(
        (spec_72.radius_b_pt - ISLAND_DETACHED_RADIUS_DIP).abs() < 1e-4,
        "radius_b must match detached card radius {ISLAND_DETACHED_RADIUS_DIP}"
    );

    // Silent cancel must NOT fire on_detach_module or on_merge_module.
    s.cancel_bridge_visual();
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(s.bridge_drag.is_none());
    assert_eq!(s.bridge_opacity.value(), 0.0);
    assert!(!detached.load(Ordering::SeqCst));
    assert!(!merged.load(Ordering::SeqCst));

    // Wake timer guard: if user expands during temporary wake from HiddenEdge, wake expiry must NOT hide.
    s.phase = IslandPhase::HiddenEdge;
    s.edge_reveal.snap(0.0);
    s.wake_temporarily(2.0);
    assert_eq!(s.phase, IslandPhase::Compact);
    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::Expanded);
    let _ = s.step(3.0);
    assert_eq!(s.phase, IslandPhase::Expanded);

    // Alert pulse drives alert_pulse_phase & waveform_phase at 30 Hz without media playing.
    s.collapse();
    s.expand_progress.snap(0.0);
    s.expand_height_progress.snap(0.0);
    s.edge_reveal.snap(1.0);
    s.media = None;
    s.hub.active_alert = Some(shell_island_core::IslandAlertBanner {
        id: "ai-done".into(),
        kind: shell_island_core::IslandAlertKind::AiAgentDone,
        title: "Claude Code".into(),
        body: "Done".into(),
        action_label: None,
        action_payload: None,
        ttl_secs: 15,
    });
    let prev_pulse = s.alert_pulse_phase;
    let pulse_res = s.step(1.0 / 30.0);
    assert!(s.alert_pulse_phase > prev_pulse);
    assert!(s.waveform_phase > 0.0);
    assert!(pulse_res.next_wake_secs.is_some_and(|w| (w - 1.0 / 30.0).abs() < 1e-4));

    // reset_for_disable snaps everything cleanly back to settled Compact.
    s.keep_expanded = true;
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.reset_for_disable();
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(!s.keep_expanded);
    assert_eq!(s.expand_progress.value(), 0.0);
    assert_eq!(s.edge_reveal.value(), 1.0);
    assert_eq!(s.bridge_opacity.value(), 0.0);
    assert!(s.media.is_none());
    assert!(s.network.is_none());
    assert!(s.system_hud.is_none());
    assert!(s.auto_hide_timer_secs.is_none());
}

#[test]
fn bug12_stable_primary_shell_key_and_no_collapse_frame0_flash() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.canvas_size_dip = (460.0, 280.0);
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);

    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (460.0, 280.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-primary-shell").is_some());
    assert!(rt.find("island-expanded-content").is_some());

    // Begin collapsing: phase becomes Compact immediately, but expand_progress is still 1.0 (> 0.35),
    // so expanded content stays mounted with ZERO frame-0 flash of compact capsule!
    rt.update(|st, _| st.collapse());
    assert_eq!(rt.state.phase, IslandPhase::Compact);
    rt.frame(0.016);
    assert!(rt.find("island-primary-shell").is_some());
    assert!(
        rt.find("island-expanded-content").is_some(),
        "collapsing at expand_progress=1.0 must not flash compact content on frame 0"
    );

    // Once expand_progress drops <= 0.35, compact content mounts cleanly under the same shell key.
    rt.update(|st, _| st.expand_progress.snap(0.20));
    rt.frame(0.032);
    assert!(rt.find("island-primary-shell").is_some());
    assert!(rt.find("island-expanded-content").is_none());

    // HiddenEdge also reuses the same stable shell key.
    rt.update(|st, _| {
        st.phase = IslandPhase::HiddenEdge;
        st.edge_reveal.snap(0.0);
    });
    rt.frame(0.048);
    assert!(rt.find("island-primary-shell").is_some());
}

#[test]
fn bug03_bug15_bug20_catalog_filtering_page_order_hud_and_validated_jump() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    // Respect v2.page_order even when all 6 v2 toggles are off.
    s.v2.page_order = vec![ISLAND_PAGE_NETWORK.into(), ISLAND_PAGE_MEDIA.into()];
    assert_eq!(
        s.available_page_ids(),
        vec![ISLAND_PAGE_NETWORK, ISLAND_PAGE_MEDIA]
    );

    // The 14 independent enable switches are the single source of truth for built-in islands.
    s.v2 = NanoIslandV2Config::all_enabled();
    assert_eq!(s.available_page_ids().len(), 14);

    // Independent switches strictly control built-in page visibility (including Media even when
    // media telemetry is present).
    s.media = Some(IslandMediaActivity {
        playing: true,
        title: "Track".into(),
        ..Default::default()
    });
    s.config.show_media_lyrics = false;
    s.v2 = NanoIslandV2Config {
        enable_mail: true,
        enable_ai_quota: true,
        ..NanoIslandV2Config::default()
    };
    let filtered = s.available_page_ids();
    assert_eq!(filtered, vec![ISLAND_PAGE_MAIL, ISLAND_PAGE_AI_QUOTA]);

    // set_v2_config falls back active_tab_widget_id when the previously active page is turned off.
    s.active_tab_widget_id = Some(ISLAND_PAGE_MAIL.into());
    let mut only_quota = s.v2.clone();
    only_quota.enable_mail = false;
    s.set_v2_config(only_quota);
    assert_eq!(
        s.active_tab_widget_id.as_deref(),
        Some(ISLAND_PAGE_AI_QUOTA)
    );

    // Restore Mail + AI Quota for open_page_and_expand validation.
    let mut restored = s.v2.clone();
    restored.enable_mail = true;
    s.set_v2_config(restored);

    // open_page_and_expand validates page_id before setting active_tab_widget_id.
    assert!(!s.open_page_and_expand(ISLAND_PAGE_CALENDAR));
    assert_ne!(s.active_tab_widget_id.as_deref(), Some(ISLAND_PAGE_CALENDAR));
    assert!(s.open_page_and_expand(ISLAND_PAGE_AI_QUOTA));
    assert_eq!(s.active_tab_widget_id.as_deref(), Some(ISLAND_PAGE_AI_QUOTA));

    // Expanded system_hud remains visible even when active_tab_widget_id is Some.
    s.expand_progress.snap(1.0);
    s.system_hud = Some(IslandSystemHudActivity {
        kind: IslandHudKind::Volume,
        title: "Volume".into(),
        detail: "72%".into(),
        level_01: Some(0.72),
        expires_in_secs: 3.0,
    });
    s.canvas_size_dip = (500.0, 300.0);
    let mut rt = rune::Runtime::new(
        s,
        nano_island_window_view,
        (500.0, 300.0),
        rune::Env::new(false, 1.0),
    );
    rt.frame(0.0);
    assert!(
        rt.find("island-expanded-hud-body").is_some(),
        "system HUD must stay visible in Expanded state even when a tab is active"
    );

    // Unified plugin_instance_ids and DetachedIslandState full-card v3 fields construct cleanly.
    let mut det = DetachedIslandState::new(ISLAND_PAGE_CALENDAR, "Calendar");
    det.instance_id = Some(4242);
    det.blur_percent = 80;
    det.hub_summary = Some("14:00 Design Review · 2/5".into());
    det.album_accent_rgb = Some([255, 110, 80]);
    det.style_mode = IslandStyleMode::FloatingCloud;
    let (dw, dh) = det.window_size_dip();
    let mut det_rt = rune::Runtime::new(
        det,
        detached_island_window_view,
        (dw, dh),
        rune::Env::new(false, 1.0),
    );
    det_rt.frame(0.0);
    assert!(det_rt.find("island-page-calendar").is_some());
}

#[test]
fn bug21_alert_banner_rect_dip_places_cleanly_on_all_edges() {
    let alert = shell_island_core::IslandAlertBanner {
        id: "otp-1".into(),
        kind: shell_island_core::IslandAlertKind::OtpVerification,
        title: "GitHub".into(),
        body: "482910".into(),
        action_label: Some("copy_otp:482910".into()),
        action_payload: Some("copy_otp:482910".into()),
        ttl_secs: 30,
    };

    for (dock, cw, ch) in [
        (IslandDockMode::TopMenubarFusion, 340.0_f32, 130.0_f32),
        (IslandDockMode::TopFloating, 340.0, 130.0),
        (IslandDockMode::BottomEdge, 340.0, 130.0),
        (IslandDockMode::LeftVertical, 360.0, 220.0),
        (IslandDockMode::RightVertical, 360.0, 220.0),
    ] {
        let mut s = NanoIslandState::new(NanoIslandConfig {
            dock_mode: dock,
            ..Default::default()
        });
        s.hub.active_alert = Some(alert.clone());
        let cap = s.current_capsule_rect_dip(cw, ch);
        let banner = s
            .alert_banner_rect_dip(cw, ch)
            .expect("compact alert must have a deterministic rect");

        assert!(banner[0] >= 0.0 && banner[1] >= 0.0);
        assert!(banner[0] + banner[2] <= cw + 1e-3);
        assert!(banner[1] + banner[3] <= ch + 1e-3);
        match dock {
            IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => {
                assert!(banner[1] >= cap[1] + cap[3], "{dock:?}: banner must sit below capsule");
            }
            IslandDockMode::BottomEdge => {
                assert!(banner[1] + banner[3] <= cap[1], "BottomEdge: banner must sit above capsule");
            }
            IslandDockMode::LeftVertical => {
                assert!(banner[0] >= cap[0] + cap[2], "LeftVertical: banner must sit right of capsule");
            }
            IslandDockMode::RightVertical => {
                assert!(banner[0] + banner[2] <= cap[0], "RightVertical: banner must sit left of capsule");
            }
        }

        // Non-compact phases suppress floating compact alert banner rect.
        s.phase = IslandPhase::Expanded;
        assert!(s.alert_banner_rect_dip(cw, ch).is_none());
        s.phase = IslandPhase::HiddenEdge;
        assert!(s.alert_banner_rect_dip(cw, ch).is_none());
    }
}

#[test]
fn bug22_bug23_resident_bar_budget_priority_and_safe_scale_floors() {
    use shell_island_core::{
        AiQuotaEntry, ImAppKind, ImUnreadEntry, IslandResidentKind, WirelessDeviceEntry,
        WirelessTransport,
    };

    let mut s = NanoIslandState::new(NanoIslandConfig {
        scale_percent: 80,
        ..Default::default()
    });
    s.v2 = NanoIslandV2Config::all_enabled();
    // Scale is locked to 1.0; v2 expanded size stays canonical 460x268 regardless of scale_percent.
    let (ew80, eh80) = s.expanded_size_dip();
    assert!((ew80 - 460.0).abs() < 1e-3 && (eh80 - 268.0).abs() < 1e-3);

    s.config.scale_percent = 100;
    let (ew100, eh100) = s.expanded_size_dip();
    assert!((ew100 - 460.0).abs() < 1e-3 && (eh100 - 268.0).abs() < 1e-3);

    // Vertical compact rail dimensions stay consistent at 1.0 scale.
    s.config.dock_mode = IslandDockMode::LeftVertical;
    let (vw100, vh100) = s.compact_size_dip();
    s.config.scale_percent = 140;
    let (vw140, vh140) = s.compact_size_dip();
    assert!((vw140 - vw100).abs() < 1e-3 && (vh140 - vh100).abs() < 1e-3);
    s.config.dock_mode = IslandDockMode::TopMenubarFusion;

    // Populate many resident slots with Bluetooth placed first in resident_order to verify
    // priority budgeting keeps Privacy & ImUnread while dropping low-priority Bluetooth on tight widths.
    s.v2.resident_order = vec![
        IslandResidentKind::Bluetooth,
        IslandResidentKind::AiQuota,
        IslandResidentKind::Clock,
        IslandResidentKind::Weather,
        IslandResidentKind::ImUnread,
        IslandResidentKind::Privacy,
    ];
    s.hub.clock_text = "14:28".into();
    s.hub.weather_text = "22° 晴".into();
    s.hub.focus_remaining_text = "24:59".into();
    s.hub.devices.privacy.camera_active = true;
    s.hub.devices.im_unreads.push(ImUnreadEntry {
        id: "wx-1".into(),
        app: ImAppKind::WeChat,
        account_label: "WeChat".into(),
        unread_count: 3,
        preview_text: None,
        target_hwnd: 0,
    });
    s.hub.ai.quotas.push(AiQuotaEntry {
        account_id: "claude".into(),
        provider: shell_island_core::AiProviderKind::Claude,
        label: "Claude".into(),
        accent_rgb: [217, 119, 87],
        pin_on_resident_bar: true,
        primary_remaining_01: Some(0.8),
        primary_text: "80%".into(),
        secondary_text: String::new(),
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
        healthy: true,
        error_hint: None,
        updated_unix_secs: 0,
    });
    s.hub.devices.wireless_devices.push(WirelessDeviceEntry {
        device_id: "airpods".into(),
        name: "AirPods".into(),
        category: "audio".into(),
        transport: WirelessTransport::Bluetooth,
        battery_percent: Some(85),
        connected: true,
        low_battery: false,
        pin_on_resident_bar: true,
    });

    // With show_im_side_wing == true (default), ImUnread renders in external side-wing, not bar.
    let tight_h_wing = resident_bar::select_visible_horizontal_slots(&s, 124.0);
    assert!(tight_h_wing.contains(&IslandResidentKind::Privacy));
    assert!(!tight_h_wing.contains(&IslandResidentKind::ImUnread));
    assert!(!tight_h_wing.contains(&IslandResidentKind::Bluetooth));

    // With show_im_side_wing == false, ImUnread falls back inside the horizontal bar with high priority.
    s.v2.show_im_side_wing = false;
    let tight_h = resident_bar::select_visible_horizontal_slots(&s, 124.0);
    assert!(tight_h.contains(&IslandResidentKind::Privacy));
    assert!(tight_h.contains(&IslandResidentKind::ImUnread));
    assert!(!tight_h.contains(&IslandResidentKind::Bluetooth));

    let tight_v = resident_bar::select_visible_vertical_slots(&s, 96.0);
    assert!(tight_v.contains(&IslandResidentKind::Privacy));
    assert!(!tight_v.contains(&IslandResidentKind::Bluetooth));
}

#[test]
fn bug24_bug25_edge_notch_centering_actually_flush_and_skin_parity() {
    // EdgeNotch + Center must NOT shift right when cw is only slightly larger than w.
    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        dock_mode: IslandDockMode::TopMenubarFusion,
        horizontal_align: IslandAlign::Center,
        ..Default::default()
    });
    let cw = ISLAND_COMPACT_W_DIP + 8.0;
    let rect = s.current_capsule_rect_dip(cw, 80.0);
    assert!(
        (rect[0] - 4.0).abs() < 1e-3,
        "EdgeNotch+Center must center at (cw-w)*0.5=4.0, got {}",
        rect[0]
    );
    assert_eq!(rect[1], 0.0);

    // Setting actually_flush = false cleanly downgrades EdgeNotch to floating Capsule.
    s.actually_flush = false;
    assert!(!s.is_effective_edge_notch());
    let downgraded = s.current_capsule_rect_dip(420.0, 120.0);
    assert_eq!(downgraded[1], 4.0, "downgraded TopMenubarFusion must use Capsule y=4.0");
    let downgraded_spec = build_liquid_bridge_spec(&s, downgraded, [100.0, 90.0, 196.0, 82.0], 20.0);
    assert_eq!(downgraded_spec.notch_edge, 0, "downgraded EdgeNotch must emit notch_edge=0");

    // CreamWarm & FloatingCloud skin parity in LiquidBridgeSpec.
    s.actually_flush = true;
    s.dark_mode = true;
    s.config.style_mode = IslandStyleMode::CreamWarm;
    let cream_spec = build_liquid_bridge_spec(&s, rect, [100.0, 90.0, 196.0, 82.0], 20.0);
    assert!(
        cream_spec.fill_rgba[0] > 0.95 && cream_spec.fill_rgba[2] < 0.96,
        "CreamWarm bridge fill should carry warm ivory tint, got {:?}",
        cream_spec.fill_rgba
    );

    s.config.style_mode = IslandStyleMode::FloatingCloud;
    s.hub.album_accent_rgb = Some([240, 60, 180]);
    let cloud_a = build_liquid_bridge_spec(&s, rect, [100.0, 90.0, 196.0, 82.0], 20.0);
    s.hub.album_accent_rgb = Some([40, 220, 120]);
    let cloud_b = build_liquid_bridge_spec(&s, rect, [100.0, 90.0, 196.0, 82.0], 20.0);
    assert_ne!(
        cloud_a.fill_rgba, cloud_b.fill_rgba,
        "FloatingCloud bridge spec must reflect dynamic album_accent_rgb"
    );
    assert_ne!(cloud_a.rim_rgba, cloud_b.rim_rgba);
}

#[test]
fn fixed_canvas_and_zero_jump_anchoring_across_hidden_compact_expanded() {
    for shape in [IslandShapeStyle::Capsule, IslandShapeStyle::EdgeNotch] {
        for dock in [
            IslandDockMode::TopMenubarFusion,
            IslandDockMode::TopFloating,
            IslandDockMode::BottomEdge,
            IslandDockMode::LeftVertical,
            IslandDockMode::RightVertical,
        ] {
            let mut s = NanoIslandState::new(NanoIslandConfig {
                shape_style: shape,
                dock_mode: dock,
                ..Default::default()
            });
            s.v2 = NanoIslandV2Config::all_enabled();
            let (cw, ch) = s.fixed_canvas_size_dip();
            let (ew, eh) = s.expanded_size_dip();
            assert!(cw >= ew + ISLAND_MAIN_CANVAS_PAD_DIP);
            assert!(ch >= eh + ISLAND_MAIN_CANVAS_PAD_DIP);

            // HiddenEdge -> Compact -> Expanded keeps center anchor locked with zero jump.
            s.phase = IslandPhase::HiddenEdge;
            s.edge_reveal.snap(0.0);
            s.expand_progress.snap(0.0);
            let r_hid = s.current_capsule_rect_dip(cw, ch);

            s.phase = IslandPhase::Compact;
            s.edge_reveal.snap(1.0);
            let r_com = s.current_capsule_rect_dip(cw, ch);

            s.phase = IslandPhase::Expanded;
            s.expand_progress.snap(1.0);
            let r_exp = s.current_capsule_rect_dip(cw, ch);

            if dock.is_vertical() {
                let cy_hid = r_hid[1] + r_hid[3] * 0.5;
                let cy_com = r_com[1] + r_com[3] * 0.5;
                let cy_exp = r_exp[1] + r_exp[3] * 0.5;
                assert!((cy_hid - cy_com).abs() < 1e-3 && (cy_com - cy_exp).abs() < 1e-3);
            } else {
                let cx_hid = r_hid[0] + r_hid[2] * 0.5;
                let cx_com = r_com[0] + r_com[2] * 0.5;
                let cx_exp = r_exp[0] + r_exp[2] * 0.5;
                assert!((cx_hid - cx_com).abs() < 1e-3 && (cx_com - cx_exp).abs() < 1e-3);
            }
            for r in [r_hid, r_com, r_exp] {
                assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= cw + 1e-3 && r[1] + r[3] <= ch + 1e-3);
            }
        }
    }
}

#[test]
fn daozai_edge_wake_leave_debounce_and_external_focus_loss() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        auto_hide: true,
        expand_trigger: IslandExpandTrigger::Hover,
        hover_expand_delay_ms: 200,
        ..Default::default()
    });
    s.reduce_motion = true;
    s.phase = IslandPhase::HiddenEdge;
    s.edge_reveal.snap(0.0);

    // Edge proximity wakes HiddenEdge -> Compact and arms hover expand timer.
    assert!(s.wake_from_edge_proximity());
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(s.pointer_inside);
    assert!(s.hover_timer_secs.is_some());
    assert!(!s.wake_from_edge_proximity(), "already Compact returns false");

    // Hover timer expands the card.
    let _ = s.step(0.25);
    assert_eq!(s.phase, IslandPhase::Expanded);

    // Moving cursor outside arms 120ms leave_delay_secs; re-entering before 120ms cancels it.
    assert!(s.sync_external_cursor_presence(false, 1.0));
    assert_eq!(s.leave_delay_secs, Some(ISLAND_LEAVE_DELAY_SECS));
    let mid = s.step(0.06);
    assert_eq!(s.phase, IslandPhase::Expanded);
    assert!(mid.next_wake_secs.is_some_and(|w| (w - 0.06).abs() < 1e-3));
    assert!(s.sync_external_cursor_presence(true, 1.06));
    assert!(s.leave_delay_secs.is_none());
    let _ = s.step(0.20);
    assert_eq!(s.phase, IslandPhase::Expanded);

    // Leaving for >= 120ms collapses cleanly.
    assert!(s.sync_external_cursor_presence(false, 2.0));
    let collapsed = s.step(0.13);
    assert!(collapsed.structure_changed);
    assert_eq!(s.phase, IslandPhase::Compact);
    assert!(!s.pointer_inside);

    // External focus loss collapses unpinned Expanded, but respects keep_expanded.
    s.toggle_expand();
    assert_eq!(s.phase, IslandPhase::Expanded);
    s.keep_expanded = true;
    assert!(!s.collapse_from_external_focus_loss());
    assert_eq!(s.phase, IslandPhase::Expanded);
    s.keep_expanded = false;
    assert!(s.collapse_from_external_focus_loss());
    assert_eq!(s.phase, IslandPhase::Compact);
}

#[test]
fn preview_suppresses_im_wing_clamps_narrow_expand_morph_and_fits_compact_slots() {
    use super::bridge_layer::{MorphFrame, compute_expanded_layer_geom};

    let mut s = NanoIslandState::new(NanoIslandConfig {
        dock_mode: IslandDockMode::TopMenubarFusion,
        ..Default::default()
    });
    s.canvas_size_dip = (392.0, 420.0);
    s.menubar_safe_width_dip = Some(360.0);
    s.suppress_im_side_wing = true;
    s.v2.show_im_side_wing = true;
    s.hub = super::gallery::demo_island_hub_snapshot(UiLocale::ZhCn);
    s.sync_compact_width_target(true);

    // 1. Suppressing IM side-wing hides the satellite capsule without mutating v2.show_im_side_wing.
    assert!(s.v2.show_im_side_wing);
    assert!(s.im_wing_rect_dip(392.0, 420.0).is_none());

    // 2. Compact capsule width respects the preview stage safe budget.
    let (cw, _) = s.compact_size_dip();
    assert!(cw <= 360.0 + 1e-3, "compact width {cw} exceeded preview safe budget 360");

    // 3. Expanding inside a narrow preview canvas (392 < 460) clamps expanded content layer width
    //    to canvas width throughout the morph so content never clips left/right then snaps.
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(0.85);
    let rect_mid = s.current_capsule_rect_dip(392.0, 420.0);
    let morph_mid = MorphFrame::compute(&s, rect_mid[2], rect_mid[3]);
    let ([ex, _ey, ew, _eh], _) = compute_expanded_layer_geom(&s, morph_mid);
    assert!(
        ew <= 392.0 + 1e-3,
        "expanded layer width {ew} must clamp to preview canvas width 392"
    );
    assert!(
        rect_mid[2] < 392.0 - 1.0,
        "at expand_t=0.85 capsule should still be smoothly approaching 392 (got {})",
        rect_mid[2]
    );
    assert!(
        ex >= -(ew - rect_mid[2]) * 0.5 - 0.5,
        "expanded layer x offset {ex} must remain centered relative to clamped target width"
    );
}

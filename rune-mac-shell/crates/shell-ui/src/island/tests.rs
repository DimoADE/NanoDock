use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use shell_widget_ir::{
    FontRole, KeyedWidgetNode, SemanticRole, WidgetBackground, WidgetNode, WidgetSize, WidgetTree,
};

use crate::colors::{island_palette, island_palette_for_style};
use crate::i18n::UiLocale;
use crate::motion::{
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
    let mut s = NanoIslandState::new(cfg);
    s.on_pointer_enter();
    assert_eq!(s.phase, IslandPhase::Compact);

    let first = s.step(0.05);
    assert!(!first.needs_frame);
    let rem = first.next_wake_secs.expect("pending hover timer wake");
    assert!((rem - 0.20).abs() < 1e-4, "expected 0.20s remaining, got {rem}");

    let trigger = s.step(0.21);
    assert_eq!(s.phase, IslandPhase::Expanded);
    assert!(trigger.structure_changed);
    assert!(trigger.needs_frame, "expand spring should animate");

    // Step until settled and verify 0-fps idle afterward.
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
    let (unclamped_w, _) = s.compact_size_dip();
    assert!((unclamped_w - 288.0).abs() < 1e-3);

    s.menubar_safe_width_dip = Some(168.0);
    let (clamped_w, _) = s.compact_size_dip();
    assert!(clamped_w <= 168.0 + 1e-3);
    assert!(clamped_w >= ISLAND_COMPACT_MIN_W_DIP);

    // TopFloating is not clamped by menubar_safe_width_dip.
    s.config.dock_mode = IslandDockMode::TopFloating;
    let (floating_w, _) = s.compact_size_dip();
    assert!((floating_w - 288.0).abs() < 1e-3);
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

fn sample_widget_tree() -> WidgetTree {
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

    // Wheel down -> next page; rapid event inside 180ms cooldown ignored.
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

    // Top flush (`y == 0.0`) across Center / Left / Right alignments with ear clearance.
    for (dock, align, expected_x) in [
        (IslandDockMode::TopMenubarFusion, IslandAlign::Center, (cw - ISLAND_COMPACT_W_DIP) * 0.5),
        (IslandDockMode::TopFloating, IslandAlign::Left, 18.0),
        (IslandDockMode::TopFloating, IslandAlign::Right, cw - ISLAND_COMPACT_W_DIP - 18.0),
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
    let floating = NanoIslandState::new(NanoIslandConfig::default());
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

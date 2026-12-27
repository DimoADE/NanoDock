use super::*;
use crate::ui::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, IslandDockMode, IslandPhase, IslandPluginCard,
    IslandShapeStyle, NanoIslandConfig, nano_island_view,
};
use shell_widget_ir::{
    CrossAlign, FontRole, KeyedWidgetNode, SemanticRole, WidgetBackground, WidgetNode, WidgetSize,
    WidgetTree,
};

fn txt(key: &str, value: &str) -> KeyedWidgetNode {
    KeyedWidgetNode::new(
        key,
        WidgetNode::Text {
            value: value.into(),
            font: FontRole::Body,
            size_dip: 12.0,
            bold: false,
            tabular_nums: false,
            max_lines: 1,
            role: SemanticRole::Primary,
        },
    )
}

fn sample_weather_tree() -> WidgetTree {
    WidgetTree {
        manifest_id: "weather_air".into(),
        size: WidgetSize::IslandExpanded,
        background: WidgetBackground::default(),
        root: KeyedWidgetNode::new(
            "nw_root",
            WidgetNode::Column {
                gap_dip: 0.0,
                padding_dip: 0.0,
                align: CrossAlign::Stretch,
                children: vec![
                    KeyedWidgetNode::new(
                        "nw_hero_clear_0",
                        WidgetNode::Icon {
                            symbol: SfSymbol::Sparkles,
                            size_dip: 24.0,
                            role: SemanticRole::Primary,
                        },
                    ),
                    txt("nw_city", "成都"),
                    txt("nw_temp", "2°"),
                    txt("nw_cond", "晴夜"),
                    txt("nw_h_r0", "当地时间"),
                    txt("nw_ht0", "01:00"),
                ],
            },
        ),
        next_refresh_secs: 900,
        smart_relevance_score: 0.5,
        skeleton_loading: false,
    }
}

#[test]
fn weather_bridge_keeps_sky_backdrop_snaps_manual_drag_and_unifies_notch_ears() {
    let mut s = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::EdgeNotch,
        dock_mode: IslandDockMode::TopMenubarFusion,
        enable_liquid_bridge: true,
        ..Default::default()
    });
    s.actually_flush = true;
    s.canvas_size_dip = (540.0, 420.0);
    s.mounted_cards.push(IslandPluginCard {
        widget_id: "weather_air".into(),
        title: "天气".into(),
        summary: "成都 2°".into(),
        tree_compact: None,
        tree_expanded: Some(sample_weather_tree()),
        tree_vertical: None,
        tree_detached: None,
        accent_rgb: [56, 189, 248],
    });

    let nw = active_nodelane_weather(&s, "weather_air").expect("weather data");
    let pal = weather_island_palette(nw.scene, nw.is_day, false);
    assert_eq!(
        weather_notch_edge_color(&nw, IslandDockMode::TopMenubarFusion, false),
        pal.sky_top
    );
    assert_eq!(
        weather_notch_edge_color(&nw, IslandDockMode::BottomEdge, false),
        pal.sky_bottom
    );

    // Manual bridge drag snaps 1:1 with zero spring lag and renders weather sky backdrop!
    let main_rect = [160.0, 0.0, 220.0, 36.0];
    s.begin_detach_drag_anchored(
        "weather_air".into(),
        [40.0, 80.0, ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP],
        Some(main_rect),
    );
    let moved = [64.0, 72.0, ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP];
    s.update_bridge_proximity(moved, 36.0);
    let rendered = s.bridge_drag.as_ref().unwrap().rendered_detached_rect_dip();
    assert_eq!(
        rendered, moved,
        "manual bridge drag must snap 1:1 to cursor with zero spring lag"
    );

    let mut rt = rune::Runtime::new(
        s.clone(),
        |st, _| nano_island_view(st),
        (540.0, 420.0),
        rune::Env::new(true, 1.0),
    );
    rt.frame(0.0);
    assert!(rt.find("island-bridge-dragged-content").is_some());
    assert!(
        rt.find("nw-sky-backdrop").is_some(),
        "weather card inside liquid bridge must render its sky backdrop"
    );
    assert!(rt.find("island-merge-hint-pill").is_some());

    // Auto-detach starts nested inside the top pill (non-negative y, compact width) and
    // smoothly expands outward while suppressing the manual merge hint pill.
    s.start_animated_detach(
        "weather_air".into(),
        main_rect,
        [40.0, 140.0],
        (ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP),
    );
    let start_rect = s.bridge_drag.as_ref().unwrap().rendered_detached_rect_dip();
    assert!(
        start_rect[1] >= main_rect[1] && start_rect[2] < ISLAND_DETACHED_W_DIP,
        "animated detach must start nested inside main pill and expand outward, got {:?}",
        start_rect
    );
    assert_eq!(s.phase, IslandPhase::BridgingMerge);
    let mut rt_auto = rune::Runtime::new(
        s.clone(),
        |st, _| nano_island_view(st),
        (540.0, 420.0),
        rune::Env::new(true, 1.0),
    );
    rt_auto.frame(0.0);
    assert!(
        rt_auto.find("island-merge-hint-pill").is_none(),
        "auto-detach must not flash manual merge hint pill"
    );

    // Animated merge-back smoothly shrinks the card into the main capsule while keeping
    // content visible during the initial absorption phase (no black empty box flash).
    s.begin_detach_drag_anchored(
        "weather_air".into(),
        [40.0, 52.0, ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP],
        Some(main_rect),
    );
    s.update_bridge_proximity(
        [40.0, 52.0, ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP],
        16.0,
    );
    assert!(s.start_animated_merge());
    let (op_start, scale_start) = s
        .bridge_drag
        .as_ref()
        .unwrap()
        .content_opacity_and_scale(1.0, false);
    assert!(op_start >= 0.95 && scale_start >= 0.95);
    for _ in 0..8 {
        let _ = s.step(1.0 / 60.0);
    }
    let mid_rect = s.bridge_drag.as_ref().unwrap().rendered_detached_rect_dip();
    assert!(
        mid_rect[2] < ISLAND_DETACHED_W_DIP && mid_rect[3] < ISLAND_DETACHED_H_DIP,
        "animated merge must shrink card size toward main capsule, got {:?}",
        mid_rect
    );
}

#[test]
fn weather_expanded_header_aligns_with_other_island_pages() {
    let mut s_media = NanoIslandState::new(NanoIslandConfig::default());
    s_media.phase = IslandPhase::Expanded;
    s_media.expand_progress.snap_to(1.0);
    s_media.canvas_size_dip = (540.0, 320.0);
    s_media.mounted_cards.push(IslandPluginCard {
        widget_id: "weather_air".into(),
        title: "天气".into(),
        summary: "成都 2°".into(),
        tree_compact: None,
        tree_expanded: Some(sample_weather_tree()),
        tree_vertical: None,
        tree_detached: None,
        accent_rgb: [56, 189, 248],
    });
    let mut s_weather = s_media.clone();
    let weather_idx = s_weather
        .available_page_ids()
        .iter()
        .position(|id| id == "weather_air")
        .expect("weather_air page must be present");
    assert!(s_weather.select_page_by_index(weather_idx));

    let mut rt_media = rune::Runtime::new(
        s_media,
        |st, _| nano_island_view(st),
        (540.0, 320.0),
        rune::Env::new(true, 1.0),
    );
    rt_media.frame(0.0);
    let (_, media_hdr_y) = rt_media
        .find("island-expanded-header")
        .expect("media header");

    let mut rt_weather = rune::Runtime::new(
        s_weather,
        |st, _| nano_island_view(st),
        (540.0, 320.0),
        rune::Env::new(true, 1.0),
    );
    rt_weather.frame(0.0);
    let (_, weather_hdr_y) = rt_weather
        .find("island-expanded-header")
        .expect("weather header");

    assert!(
        (media_hdr_y - weather_hdr_y).abs() < 0.1,
        "weather header y ({weather_hdr_y}) must match standard island header y ({media_hdr_y})"
    );
}

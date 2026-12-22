//! Deterministic headless `--snap` scenes for `--window nano-island --scene <name>`.

use shell_ui::UiLocale;
use shell_ui::island::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, IslandColorScheme, IslandDockMode,
    IslandMediaActivity, IslandNetworkActivity, IslandPhase, IslandPluginCard, IslandShapeStyle,
    IslandStyleMode, NanoIslandConfig, NanoIslandState,
};

use crate::startup::StartupLaunchConfig;

pub(crate) type IslandSceneEntry = (&'static str, fn(&mut NanoIslandState));

pub(crate) const ISLAND_COMPACT_SCENE_SIZE_DIP: (f32, f32) = (280.0, 64.0);
pub(crate) const ISLAND_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (392.0, 224.0);
pub(crate) const ISLAND_VERTICAL_SCENE_SIZE_DIP: (f32, f32) = (76.0, 212.0);
pub(crate) const ISLAND_BRIDGE_SCENE_SIZE_DIP: (f32, f32) = (440.0, 200.0);

fn sample_media() -> IslandMediaActivity {
    IslandMediaActivity {
        playing: true,
        title: "Midnight Rain".to_owned(),
        artist: "Liquid Waves".to_owned(),
        album: "Tahoe Sessions".to_owned(),
        lyric_line: "晚风拂过海面，玻璃微光闪烁".to_owned(),
        progress_01: 0.42,
        elapsed_secs: 98,
        duration_secs: 234,
        thumbnail: None,
        audio_levels: [0.58, 0.92, 0.72, 0.46],
    }
}

fn sample_network() -> IslandNetworkActivity {
    IslandNetworkActivity {
        down_kbps: 14_848.0,
        up_kbps: 2_355.0,
    }
}

fn sample_cards() -> Vec<IslandPluginCard> {
    vec![
        IslandPluginCard {
            widget_id: "focus_pomodoro".to_owned(),
            title: "番茄钟".to_owned(),
            summary: "24:18 专注中".to_owned(),
            accent_rgb: [255, 69, 58],
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        },
        IslandPluginCard {
            widget_id: "weather_air".to_owned(),
            title: "天气".to_owned(),
            summary: "22° 晴朗 · 空气优".to_owned(),
            accent_rgb: [90, 200, 250],
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        },
    ]
}

fn configure_base_scene(
    s: &mut NanoIslandState,
    dark: bool,
    rt: bool,
    style: IslandStyleMode,
    dock_mode: IslandDockMode,
    canvas: (f32, f32),
) {
    s.config = NanoIslandConfig {
        style_mode: style,
        dock_mode,
        enable_liquid_bridge: true,
        show_media_lyrics: true,
        show_network_speed: true,
        show_system_hud: true,
        ..NanoIslandConfig::default()
    };
    s.locale = UiLocale::ZhCn;
    s.dark_mode = dark;
    s.reduce_transparency = rt;
    s.reduce_motion = true;
    s.canvas_size_dip = canvas;
    s.media = Some(sample_media());
    s.network = Some(sample_network());
    s.mounted_cards = sample_cards();
    s.waveform_phase = 0.8;
    s.bridge_drag = None;
    s.system_hud = None;
    s.phase = IslandPhase::Compact;
    s.expand_progress.snap(0.0);
    s.edge_reveal.snap(1.0);
    s.bridge_opacity.snap(0.0);
}

fn compact_scene(s: &mut NanoIslandState, dark: bool, rt: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        rt,
        style,
        IslandDockMode::TopFloating,
        ISLAND_COMPACT_SCENE_SIZE_DIP,
    );
}

fn expanded_scene(s: &mut NanoIslandState, dark: bool, rt: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        rt,
        style,
        IslandDockMode::TopFloating,
        ISLAND_EXPANDED_SCENE_SIZE_DIP,
    );
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.show_lyrics_panel = true;
}

fn vertical_scene(s: &mut NanoIslandState, dark: bool) {
    configure_base_scene(
        s,
        dark,
        false,
        IslandStyleMode::LiquidGlass,
        IslandDockMode::LeftVertical,
        ISLAND_VERTICAL_SCENE_SIZE_DIP,
    );
}

fn bridge_scene(s: &mut NanoIslandState, dark: bool, rt: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        rt,
        style,
        IslandDockMode::TopFloating,
        ISLAND_BRIDGE_SCENE_SIZE_DIP,
    );
    s.reduce_motion = false;
    let main_rect = s.current_capsule_rect_dip(
        ISLAND_BRIDGE_SCENE_SIZE_DIP.0,
        ISLAND_BRIDGE_SCENE_SIZE_DIP.1,
    );
    let detached_rect = [
        main_rect[0] + (main_rect[2] - ISLAND_DETACHED_W_DIP) * 0.5 + 32.0,
        main_rect[1] + main_rect[3] + 24.0,
        ISLAND_DETACHED_W_DIP,
        ISLAND_DETACHED_H_DIP,
    ];
    s.begin_detach_drag("focus_pomodoro".to_owned(), detached_rect);
    s.update_bridge_proximity(detached_rect, 24.0);
    s.bridge_opacity.snap(1.0);
}

/// All 27 deterministic headless `--snap` scenes for window `"nano-island"` covering
/// Liquid Glass, Frosted Glass, Classic (Light & Dark), Reduce Transparency, Vertical,
/// Liquid Bridge, and Edge Notch silhouettes.
pub(crate) const ISLAND_SCENES: &[IslandSceneEntry] = &[
    ("compact-light", |s| {
        compact_scene(s, false, false, IslandStyleMode::LiquidGlass);
    }),
    ("compact-dark", |s| {
        compact_scene(s, true, false, IslandStyleMode::LiquidGlass);
    }),
    ("compact-reduce-transparency", |s| {
        compact_scene(s, true, true, IslandStyleMode::LiquidGlass);
    }),
    ("compact-obsidian", |s| {
        compact_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("expanded-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::LiquidGlass);
    }),
    ("expanded-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::LiquidGlass);
    }),
    ("expanded-reduce-transparency", |s| {
        expanded_scene(s, true, true, IslandStyleMode::LiquidGlass);
    }),
    ("expanded-obsidian", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("expanded-frosted-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Light;
    }),
    ("expanded-frosted-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("expanded-classic-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Light;
    }),
    ("expanded-classic-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("vertical-light", |s| vertical_scene(s, false)),
    ("vertical-dark", |s| vertical_scene(s, true)),
    ("bridge-light", |s| {
        bridge_scene(s, false, false, IslandStyleMode::LiquidGlass);
    }),
    ("bridge-dark", |s| {
        bridge_scene(s, true, false, IslandStyleMode::LiquidGlass);
    }),
    ("bridge-reduce-transparency", |s| {
        bridge_scene(s, true, true, IslandStyleMode::LiquidGlass);
    }),
    ("bridge-obsidian", |s| {
        bridge_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("notch-compact-obsidian", |s| {
        compact_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-compact-light", |s| {
        compact_scene(s, false, false, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-obsidian", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-rt", |s| {
        expanded_scene(s, true, true, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-frosted-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Light;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-frosted-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-classic-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Light;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
];

/// Resolves the headless canvas `(width_dip, height_dip)` for `--window nano-island --scene ...`.
pub(crate) fn resolve_headless_island_size_dip(
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
) -> (f32, f32) {
    if is_headless {
        if let Some(explicit) = launch_cfg.requested_size_dip {
            return explicit;
        }
        if !launch_cfg.is_virtual_desktop
            && launch_cfg.targeted_window.as_deref() == Some("nano-island")
            && let Some(scene_name) = launch_cfg.targeted_scene.as_deref()
        {
            if scene_name.starts_with("expanded-")
                || (scene_name.starts_with("notch-") && !scene_name.starts_with("notch-compact-"))
            {
                return ISLAND_EXPANDED_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("vertical-") {
                return ISLAND_VERTICAL_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("bridge-") {
                return ISLAND_BRIDGE_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("notch-compact-") {
                return (300.0, 64.0);
            }
            return ISLAND_COMPACT_SCENE_SIZE_DIP;
        }
    }
    ISLAND_COMPACT_SCENE_SIZE_DIP
}

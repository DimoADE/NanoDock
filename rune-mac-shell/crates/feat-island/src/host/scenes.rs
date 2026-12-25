//! Deterministic headless `--snap` scenes for `--window nano-island --scene <name>`.
//!
//! Reuses [`crate::ui::demo_island_hub_snapshot`] as the single source of truth for the 14-page
//! NanoIsland demo hub data (T7.3 deduplication), preserving every existing `--snap` scene name,
//! canvas size, style mode, and visual state.

use nano_i18n::UiLocale;
use shell_island_core::{IslandAlertBanner, IslandAlertKind, IslandHubSnapshot};

use crate::ui::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA,
    ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH,
    ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK,
    ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF, ISLAND_PAGE_TODOS,
    IslandColorScheme, IslandDockMode, IslandMediaActivity, IslandNetworkActivity, IslandPhase,
    IslandPluginCard, IslandShapeStyle, IslandStyleMode, NanoIslandConfig, NanoIslandState,
    NanoIslandV2Config, demo_island_hub_snapshot,
};

use super::bridge_api::IslandLaunchOptions;

pub type IslandSceneEntry = (&'static str, fn(&mut NanoIslandState));

pub const ISLAND_COMPACT_SCENE_SIZE_DIP: (f32, f32) = (640.0, 64.0);
pub const ISLAND_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (392.0, 224.0);
pub const ISLAND_V2_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (580.0, 286.0);
pub const ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP: (f32, f32) = (580.0, 360.0);
pub const ISLAND_VERTICAL_SCENE_SIZE_DIP: (f32, f32) = (76.0, 212.0);
pub const ISLAND_BRIDGE_SCENE_SIZE_DIP: (f32, f32) = (440.0, 200.0);

fn sample_media() -> IslandMediaActivity {
    IslandMediaActivity {
        playing: true,
        title: "Midnight Rain".to_owned(),
        artist: "Liquid Waves".to_owned(),
        album: "Tahoe Sessions".to_owned(),
        lyric_line: "晚风拂过海面，玻璃微光闪烁".to_owned(),
        lyric_prev_line: "城市灯火在夜色中渐渐安静".to_owned(),
        lyric_next_line: "每一次呼吸都与节拍共振".to_owned(),
        lyric_prev_lines: vec![
            "雨滴敲打着午夜的窗棂".to_owned(),
            "城市灯火在夜色中渐渐安静".to_owned(),
        ],
        lyric_next_lines: vec![
            "每一次呼吸都与节拍共振".to_owned(),
            "直到天明前最后一缕余韵".to_owned(),
        ],
        lyric_loading: false,
        lyric_error: None,
        lyric_has_synced: true,
        progress_01: 0.42,
        elapsed_secs: 98,
        duration_secs: 234,
        thumbnail: None,
        audio_levels: [0.58, 0.92, 0.72, 0.46],
        volume_01: 0.72,
        muted: false,
        source_label: "网易云音乐".to_owned(),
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

/// Builds the shared 14-page demo hub snapshot via [`demo_island_hub_snapshot`] without
/// duplicating per-domain fixture structs.
fn sample_v2_hub_snapshot() -> IslandHubSnapshot {
    let mut hub = demo_island_hub_snapshot(UiLocale::ZhCn);
    hub.album_accent_rgb = None;
    hub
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
    s.set_media(Some(sample_media()));
    s.network = Some(sample_network());
    s.mounted_cards = sample_cards();
    s.waveform_phase = 0.8;
    s.bridge_drag = None;
    s.system_hud = None;
    s.phase = IslandPhase::Compact;
    s.expand_progress.snap(0.0);
    s.edge_reveal.snap(1.0);
    s.bridge_opacity.snap(0.0);
    s.sync_compact_width_target(true);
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
    s.set_v2_config(NanoIslandV2Config::all_enabled());
    s.set_hub_snapshot(sample_v2_hub_snapshot());
    s.sync_compact_width_target(true);
}

fn notch_compact_scene(s: &mut NanoIslandState, dark: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        false,
        style,
        IslandDockMode::TopFloating,
        (300.0, 64.0),
    );
    s.config.shape_style = IslandShapeStyle::EdgeNotch;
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

fn v2_expanded_scene(
    s: &mut NanoIslandState,
    dark: bool,
    style: IslandStyleMode,
    active_page: &'static str,
) {
    configure_base_scene(
        s,
        dark,
        false,
        style,
        IslandDockMode::TopFloating,
        ISLAND_V2_EXPANDED_SCENE_SIZE_DIP,
    );
    s.config.color_scheme = if dark {
        IslandColorScheme::Dark
    } else {
        IslandColorScheme::Light
    };
    let mut v2 = NanoIslandV2Config::all_enabled();
    v2.show_resident_lunar = true;
    s.set_v2_config(v2);
    s.set_hub_snapshot(sample_v2_hub_snapshot());
    s.sync_compact_width_target(true);
    s.active_tab_widget_id = Some(active_page.to_owned());
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
}

fn v2_agent_alert_scene(
    s: &mut NanoIslandState,
    dark: bool,
    rt: bool,
    style: IslandStyleMode,
    hovered: bool,
) {
    v2_expanded_scene(s, dark, style, ISLAND_PAGE_AI_AGENTS);
    s.reduce_transparency = rt;
    s.canvas_size_dip = ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP;
    s.hub.ai.active_subtab = 1;
    s.hub.active_alert = Some(IslandAlertBanner {
        id: "agent-done-scene".to_owned(),
        kind: IslandAlertKind::AiAgentDone,
        title: "Claude Code 已完成".to_owned(),
        body: "NanoDock · 重构与全部测试通过".to_owned(),
        action_label: Some("回到页面".to_owned()),
        action_payload: Some("focus_hwnd:12345".to_owned()),
        ttl_secs: 10,
    });
    s.alert_hovered = hovered;
}

/// All 60 deterministic headless `--snap` scenes for window `"nano-island"`.
pub const ISLAND_SCENES: &[IslandSceneEntry] = &[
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
    ("bridge-notch-obsidian", |s| {
        bridge_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        let main_rect = s.current_capsule_rect_dip(
            ISLAND_BRIDGE_SCENE_SIZE_DIP.0,
            ISLAND_BRIDGE_SCENE_SIZE_DIP.1,
        );
        let det = [
            main_rect[0] + main_rect[2] - 80.0,
            main_rect[1] + main_rect[3] + 10.0,
            ISLAND_DETACHED_W_DIP,
            ISLAND_DETACHED_H_DIP,
        ];
        s.begin_detach_drag("focus_pomodoro".to_owned(), det);
        s.update_bridge_proximity(det, 10.0);
        s.bridge_opacity.snap(1.0);
    }),
    ("bridge-notch-light", |s| {
        bridge_scene(s, false, false, IslandStyleMode::LiquidGlass);
        s.config.color_scheme = IslandColorScheme::Light;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("bridge-notch-rt", |s| {
        bridge_scene(s, true, true, IslandStyleMode::LiquidGlass);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-compact-obsidian", |s| {
        notch_compact_scene(s, true, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("notch-compact-light", |s| {
        notch_compact_scene(s, false, IslandStyleMode::LiquidGlass);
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
    ("v2-expanded-cream", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::CreamWarm, ISLAND_PAGE_AI_QUOTA);
    }),
    ("v2-expanded-ai-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_AI_QUOTA);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("v2-expanded-ai-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_AI_QUOTA);
        s.reduce_transparency = true;
    }),
    ("v2-expanded-ai-agents-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_AI_AGENTS);
        s.hub.ai.active_subtab = 1;
    }),
    ("v2-expanded-ai-agents-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_AI_AGENTS);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        s.hub.ai.active_subtab = 1;
    }),
    ("v2-expanded-ai-agents-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_AI_AGENTS);
        s.reduce_transparency = true;
        s.hub.ai.active_subtab = 1;
    }),
    ("v2-expanded-cloud", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::FloatingCloud, ISLAND_PAGE_SHELF);
    }),
    ("v2-expanded-liquid-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
    }),
    ("v2-expanded-mail", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_MAIL);
    }),
    ("v2-expanded-daily", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::Frosted, ISLAND_PAGE_CALENDAR);
    }),
    ("v2-expanded-devices", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::FloatingCloud, ISLAND_PAGE_DEVICES);
    }),
    ("v2-expanded-messages", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MESSAGES);
    }),
    ("v3-media-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.show_lyrics_panel = true;
    }),
    ("v3-media-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_MEDIA);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        s.show_lyrics_panel = true;
    }),
    ("v3-media-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.reduce_transparency = true;
        s.show_lyrics_panel = true;
    }),
    ("v3-media-mixer-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.media_volume_open = true;
        s.live_audio_levels = Some([0.74, 0.92, 0.64, 0.48]);
    }),
    ("v3-media-mixer-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_MEDIA);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        s.media_volume_open = true;
        s.live_audio_levels = Some([0.74, 0.92, 0.64, 0.48]);
    }),
    ("v3-media-mixer-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.reduce_transparency = true;
        s.media_volume_open = true;
        s.live_audio_levels = Some([0.74, 0.92, 0.64, 0.48]);
    }),
    ("v3-compact-lyric-dark", |s| {
        compact_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.v2.resident_lyric_takeover = true;
        s.sync_compact_width_target(true);
    }),
    ("v3-todos-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_TODOS);
    }),
    ("v3-health-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_HEALTH);
    }),
    ("v3-clipboard-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_CLIPBOARD);
    }),
    ("v3-network-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_NETWORK);
    }),
    ("v3-privacy-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_PRIVACY);
    }),
    ("v3-perf-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
    }),
    ("v3-perf-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
    }),
    ("v3-perf-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
        s.reduce_transparency = true;
    }),
    ("v2-expanded-agent-alert-light", |s| {
        v2_agent_alert_scene(s, false, false, IslandStyleMode::LiquidGlass, true);
    }),
    ("v2-expanded-agent-alert-dark", |s| {
        v2_agent_alert_scene(s, true, false, IslandStyleMode::LiquidGlass, true);
    }),
    ("v2-expanded-agent-alert-rt", |s| {
        v2_agent_alert_scene(s, true, true, IslandStyleMode::LiquidGlass, false);
    }),
];

/// Resolves the headless canvas `(width_dip, height_dip)` for `--window nano-island --scene ...`.
#[must_use]
pub fn resolve_headless_island_size_dip(
    is_headless: bool,
    launch_opts: &IslandLaunchOptions,
) -> (f32, f32) {
    if is_headless {
        if let Some(explicit) = launch_opts.requested_size_dip {
            return explicit;
        }
        if !launch_opts.is_virtual_desktop
            && launch_opts.targeted_window.as_deref() == Some("nano-island")
            && let Some(scene_name) = launch_opts.targeted_scene.as_deref()
        {
            if scene_name.starts_with("v2-expanded-agent-alert-") {
                return ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("v2-expanded-")
                || (scene_name.starts_with("v3-") && !scene_name.starts_with("v3-compact-"))
            {
                return ISLAND_V2_EXPANDED_SCENE_SIZE_DIP;
            }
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

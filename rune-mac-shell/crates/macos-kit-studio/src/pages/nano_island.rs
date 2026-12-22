//! `NanoIsland` interactive specimen page for `macos-kit-studio`:
//! 1. Interactive control bar (Phase picker, Liquid Glass / Obsidian OLED toggle, live
//!    `0..=96 DIP` Liquid Bridge Gap slider with live `smooth_k` readout);
//! 2. Live interactive stage (`nano_island_view` + side-by-side `detached_island_view` cards);
//! 3. Four-state optical matrix (`Light Glass`, `Dark Glass`, `Reduce Transparency`, `Obsidian OLED`).

use std::cell::RefCell;

use macos_kit::controls::{BadgeStyle, MacBadge, MacSegmentedControl, MacSlider};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::colors::srgb_rgba;
use macos_kit::tokens::typography::{MacTextRole, MacTextStyleExt, MacTypography};
use macos_kit::{ControlSize, MacLanguage};
use macos_optical::smooth_k_for_gap_dip;
use rune::{Color, El, Pixels, Spring, Transition, col, el, row, text};
use shell_ui::island::{
    DetachedIslandState, ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_DETACHED_H_DIP,
    ISLAND_DETACHED_W_DIP, IslandDockMode, IslandMediaActivity, IslandNetworkActivity, IslandPhase,
    IslandPluginCard, IslandStyleMode, NanoIslandConfig, NanoIslandState, detached_island_view,
    nano_island_view,
};
use shell_ui::{UiLocale, load_straight_rgba};

use crate::stage::{header_badge_theme, page_header, stage_card};
use crate::state::{StudioPageId, StudioState};

const MAIN_STAGE_SIZE: (f32, f32) = (468.0, 244.0);
const MATRIX_STAGE_SIZE: (f32, f32) = (420.0, 228.0);

thread_local! {
    static ALBUM_ART_CACHE: RefCell<Option<Pixels>> = const { RefCell::new(None) };
}

fn album_art_pixels() -> Pixels {
    ALBUM_ART_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(px) = guard.as_ref() {
            return px.clone();
        }
        let (w, h) = (96u32, 96u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            let fy = y as f32 / (h - 1) as f32;
            for x in 0..w {
                let fx = x as f32 / (w - 1) as f32;
                let dist = ((fx - 0.52).powi(2) + (fy - 0.44).powi(2)).sqrt();
                let glow = (1.0 - (dist / 0.56).min(1.0)).powf(1.8);
                let ring = ((dist - 0.30).abs() < 0.035) as u8 as f32 * 0.28;
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = (24.0 + fx * 128.0 + glow * 116.0 + ring * 200.0).min(255.0) as u8;
                rgba[i + 1] = (38.0 + (1.0 - fy) * 92.0 + glow * 88.0 + ring * 180.0).min(255.0) as u8;
                rgba[i + 2] = (96.0 + fy * 124.0 + (1.0 - fx) * 58.0 + glow * 44.0).min(255.0) as u8;
                rgba[i + 3] = 255;
            }
        }
        let px = Pixels::new();
        let _ = load_straight_rgba(&px, w, h, rgba);
        *guard = Some(px.clone());
        px
    })
}

#[inline]
fn ui_locale(lang: MacLanguage) -> UiLocale {
    match lang {
        MacLanguage::Zh => UiLocale::ZhCn,
        MacLanguage::En => UiLocale::EnUs,
    }
}

fn sample_media(locale: UiLocale, thumb: Pixels) -> IslandMediaActivity {
    let (title, album, lyric) = if locale.is_chinese() {
        ("午夜霓虹 · Midnight City", "液态玻璃原声", "霓虹沿着海岸线缓缓流淌，光影交错")
    } else {
        ("Midnight City", "Hurry Up, We're Dreaming", "Waiting in a car, waiting for a ride in the dark")
    };
    IslandMediaActivity {
        playing: true,
        title: title.into(),
        artist: "M83".into(),
        album: album.into(),
        lyric_line: lyric.into(),
        progress_01: 0.44,
        elapsed_secs: 106,
        duration_secs: 243,
        thumbnail: Some(thumb),
        audio_levels: [0.48, 0.88, 0.64, 0.76],
    }
}

#[inline]
fn sample_network() -> IslandNetworkActivity {
    IslandNetworkActivity { down_kbps: 14_848.0, up_kbps: 2_355.0 }
}

fn plugin_card(id: &str, title: &str, summary: &str, accent_rgb: [u8; 3]) -> IslandPluginCard {
    IslandPluginCard {
        widget_id: id.into(),
        title: title.into(),
        summary: summary.into(),
        accent_rgb,
        tree_compact: None,
        tree_expanded: None,
        tree_vertical: None,
        tree_detached: None,
    }
}

fn sample_mounted_cards(locale: UiLocale) -> Vec<IslandPluginCard> {
    if locale.is_chinese() {
        vec![plugin_card("focus_pomodoro", "专注", "番茄计时 · 剩余 24:59", [255, 159, 10])]
    } else {
        vec![plugin_card("focus_pomodoro", "Focus", "Pomodoro · 24:59 remaining", [255, 159, 10])]
    }
}

struct IslandSampleSpec {
    phase_idx: usize,
    dark: bool,
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
    reduce_motion: bool,
    gap_dip: f32,
    locale: UiLocale,
    canvas_size: (f32, f32),
}

fn build_island_state(spec: &IslandSampleSpec, art: Pixels) -> NanoIslandState {
    let dock_mode = match spec.phase_idx {
        0 => IslandDockMode::TopMenubarFusion,
        2 => IslandDockMode::LeftVertical,
        _ => IslandDockMode::TopFloating,
    };
    let mut island = NanoIslandState::new(NanoIslandConfig {
        style_mode: spec.style_mode,
        dock_mode,
        enable_liquid_bridge: true,
        show_media_lyrics: true,
        show_network_speed: true,
        show_system_hud: true,
        ..NanoIslandConfig::default()
    });
    island.locale = spec.locale;
    island.dark_mode = spec.dark;
    island.reduce_transparency = spec.reduce_transparency;
    island.reduce_motion = spec.reduce_motion;
    island.canvas_size_dip = spec.canvas_size;
    island.media = Some(sample_media(spec.locale, art));
    island.network = Some(sample_network());
    island.mounted_cards = sample_mounted_cards(spec.locale);
    island.waveform_phase = 1.15;

    match spec.phase_idx {
        1 => {
            island.phase = IslandPhase::Expanded;
            island.expand_progress.snap(1.0);
            island.show_lyrics_panel = true;
        }
        3 => {
            let main_rect = island.current_capsule_rect_dip(spec.canvas_size.0, spec.canvas_size.1);
            let det_x = ((spec.canvas_size.0 - ISLAND_DETACHED_W_DIP) * 0.5).max(8.0);
            let det_y = main_rect[1] + main_rect[3] + spec.gap_dip.clamp(0.0, 96.0);
            let det_rect = [det_x, det_y, ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP];
            island.begin_detach_drag("focus_pomodoro".into(), det_rect);
            if spec.gap_dip > ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
                island.phase = IslandPhase::DraggingDetach;
            }
            island.update_bridge_proximity(det_rect, spec.gap_dip);
            island.bridge_opacity.snap(1.0);
        }
        _ => {
            island.phase = IslandPhase::Compact;
            island.expand_progress.snap(0.0);
        }
    }
    island
}

fn framed_wallpaper_canvas(
    key: impl Into<String>,
    size: (f32, f32),
    radius: f32,
    dark_wallpaper: bool,
    hairline: f32,
    content: El,
) -> El {
    let (stops, top_glow, bot_glow, border) = if dark_wallpaper {
        (
            [
                (0.0, srgb_rgba(16, 30, 68, 1.0)),
                (0.5, srgb_rgba(44, 24, 86, 1.0)),
                (1.0, srgb_rgba(16, 48, 72, 1.0)),
            ],
            srgb_rgba(24, 152, 255, 0.72),
            srgb_rgba(255, 86, 148, 0.62),
            Color::WHITE.alpha(0.16),
        )
    } else {
        (
            [
                (0.0, srgb_rgba(176, 218, 255, 1.0)),
                (0.52, srgb_rgba(244, 210, 238, 1.0)),
                (1.0, srgb_rgba(188, 236, 234, 1.0)),
            ],
            srgb_rgba(0, 140, 255, 0.52),
            srgb_rgba(255, 132, 92, 0.48),
            Color::BLACK.alpha(0.12),
        )
    };
    let wallpaper = el().absolute(0.0, 0.0).w_full().h_full().a11y_hidden()
        .linear_gradient(2.2, stops)
        .child(el().pin(Some(-36.0), Some(-30.0), None, None).size(260.0, 215.0)
            .radial_gradient([0.5, 0.5], 0.5, [(0.0, top_glow), (1.0, Color::TRANSPARENT)]))
        .child(el().pin(None, None, Some(-30.0), Some(-24.0)).size(255.0, 215.0)
            .radial_gradient([0.5, 0.5], 0.5, [(0.0, bot_glow), (1.0, Color::TRANSPARENT)]));

    el().key(key).size(size.0, size.1).radius(radius).continuous_corners().clip_rounded(radius)
        .border(hairline, border).motion(Spring::NONE).transition(Transition::none())
        .child(wallpaper).child(content)
}

fn build_control_bar(state: &StudioState, effective_rm: bool) -> El {
    let theme = &state.theme;
    let palette = theme.palette();
    let phase_labels = [
        theme.tr("Compact", "紧凑胶囊"),
        theme.tr("Expanded", "展开卡片"),
        theme.tr("Vertical", "侧边竖栏"),
        theme.tr("Liquid Bridge", "液态融合桥"),
    ];
    let material_labels = [
        theme.tr("Liquid Glass", "液态玻璃"),
        theme.tr("Obsidian OLED", "曜石黑 OLED"),
    ];
    let smooth_k = smooth_k_for_gap_dip(state.island_bridge_gap_dip, effective_rm);
    let bridge_status = if state.island_bridge_gap_dip <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
        if effective_rm { theme.tr("Reduce Motion · Flat", "减弱动态 · 平面") }
        else { theme.tr("Metaball Bridging", "液态熔融吸附") }
    } else {
        theme.tr("Detached (> 64 DIP)", "已脱离 (> 64 DIP)")
    };

    let controls_top = row().key("island-controls-top-row").w_full().gaps(16.0, 10.0)
        .flex_wrap().items_center().justify_between()
        .child(row().gap(8.0).center_y()
            .child(text(theme.tr("Phase", "形态")).font(MacTypography::single_line(MacTextRole::Subheadline, true)).color(palette.label_secondary))
            .child(MacSegmentedControl::new(&phase_labels, Some(state.island_phase_idx.min(3)))
                .key("island-phase-seg").size(ControlSize::Small)
                .on_select(|s: &mut StudioState, idx| s.island_phase_idx = idx.min(3)).build(theme)))
        .child(row().gap(8.0).center_y()
            .child(text(theme.tr("Material", "材质")).font(MacTypography::single_line(MacTextRole::Subheadline, true)).color(palette.label_secondary))
            .child(MacSegmentedControl::new(&material_labels, Some(usize::from(state.island_obsidian)))
                .key("island-material-seg").size(ControlSize::Small)
                .on_select(|s: &mut StudioState, idx| s.island_obsidian = idx == 1).build(theme)));

    let gap_row = row().key("island-controls-gap-row").w_full().gaps(12.0, 8.0).flex_wrap().center_y()
        .child(text(theme.tr("Liquid Bridge Gap", "液态融合间距")).font(MacTypography::single_line(MacTextRole::Subheadline, true)).color(palette.label_secondary))
        .child(MacSlider::new("island-bridge-gap-slider", state.island_bridge_gap_dip)
            .label(theme.tr("Liquid Bridge Gap", "液态融合间距")).hide_label().range(0.0..=96.0)
            .width(240.0).dragging(state.island_bridge_gap_dragging).window_active(state.window_active)
            .on_change(|s: &mut StudioState, v, done| {
                s.island_bridge_gap_dip = v.clamp(0.0, 96.0);
                s.island_bridge_gap_dragging = !done;
            }).build(theme))
        .child(text(format!("{:.0} DIP  ·  smooth_k = {:.1} pt", state.island_bridge_gap_dip, smooth_k))
            .key("island-smooth-k-readout")
            .font(MacTypography::single_line(MacTextRole::Callout, true).tabular_nums())
            .color(palette.label_primary))
        .child(MacBadge::new(bridge_status).key("island-bridge-status-badge")
            .badge_style(if smooth_k > 0.0 { BadgeStyle::Accent } else { BadgeStyle::Neutral })
            .size(ControlSize::Small).build(theme));

    stage_card(
        theme.tr("1 · Interactive Specimen Controls", "1 · 灵动岛实时交互控制栏"),
        Some(theme.tr(
            "Switch capsule phase, compare Liquid Glass vs Obsidian OLED, and sweep the Liquid Bridge gap (0..96 DIP) to inspect GPU smooth-min fusion.",
            "实时切换紧凑/展开/竖栏/液态融合形态，对照液态玻璃与曜石黑 OLED，拖动 0..96 DIP 间距观察 GPU Smooth-Min 融合颈部。",
        )),
        theme,
        col().w_full().gap(12.0).child(controls_top).child(gap_row),
    )
}

fn build_live_stage_card(state: &StudioState, effective_rm: bool, art: Pixels) -> El {
    let theme = &state.theme;
    let locale = ui_locale(theme.language);
    let style_mode = if state.island_obsidian { IslandStyleMode::Classic } else { IslandStyleMode::LiquidGlass };
    let main_state = build_island_state(
        &IslandSampleSpec {
            phase_idx: state.island_phase_idx.min(3),
            dark: theme.dark,
            style_mode,
            reduce_transparency: theme.reduce_transparency,
            reduce_motion: effective_rm,
            gap_dip: state.island_bridge_gap_dip,
            locale,
            canvas_size: MAIN_STAGE_SIZE,
        },
        art.clone(),
    );
    let main_box = framed_wallpaper_canvas(
        "island-live-main-stage", MAIN_STAGE_SIZE, 16.0, theme.dark, theme.hairline_dip(),
        el().key("island-live-main-host").size(MAIN_STAGE_SIZE.0, MAIN_STAGE_SIZE.1).inert()
            .child(nano_island_view(&main_state)),
    );
    let make_detached = |id: &str, en: &str, zh: &str, rgb: [u8; 3], pinned: bool| {
        let mut d = DetachedIslandState::new(id, if locale.is_chinese() { zh } else { en });
        d.accent_rgb = rgb;
        d.style_mode = style_mode;
        d.locale = locale;
        d.dark_mode = theme.dark;
        d.reduce_transparency = theme.reduce_transparency;
        d.reduce_motion = effective_rm;
        d.pinned = pinned;
        d
    };
    let mut detached_media = make_detached("media_mini", "Now Playing", "正在播放", [255, 55, 95], true);
    detached_media.media_fallback = Some(sample_media(locale, art));
    let mut detached_net = make_detached("net_speed", "Network", "实时网速", [48, 209, 88], false);
    detached_net.network_fallback = Some(sample_network());
    let detached_box = framed_wallpaper_canvas(
        "island-live-detached-stage", (276.0, MAIN_STAGE_SIZE.1), 16.0, theme.dark, theme.hairline_dip(),
        col().key("island-live-detached-stack").w_full().h_full().center().gap(14.0).inert()
            .child(el().key("island-detached-media-host").child(detached_island_view(&detached_media)))
            .child(el().key("island-detached-net-host").child(detached_island_view(&detached_net))),
    );

    stage_card(
        theme.tr("2 · Live Interactive Stage & Detached Floating Cards", "2 · 实时交互主舞台与分离浮岛预览"),
        Some(theme.tr(
            "Left: live nano_island_view with media, synced .lrc lyrics, network telemetry & mounted plugins. Right: detached_island_view cards.",
            "左侧：搭载媒体、同步歌词、网速与插件卡片的实时 nano_island_view；右侧：分离浮岛 detached_island_view 预览。",
        )),
        theme,
        row().key("island-live-stage-row").w_full().gaps(16.0, 14.0).flex_wrap().items_start()
            .child(main_box).child(detached_box),
    )
}

fn build_four_state_matrix_card(state: &StudioState, effective_rm: bool, art: Pixels) -> El {
    let theme = &state.theme;
    let palette = theme.palette();
    let locale = ui_locale(theme.language);
    let variants: [(&str, &str, &str, bool, IslandStyleMode, bool); 6] = [
        ("light", "Light · Liquid Glass", "亮色 · 液态玻璃", false, IslandStyleMode::LiquidGlass, false),
        ("dark", "Dark · Liquid Glass", "暗色 · 液态玻璃", true, IslandStyleMode::LiquidGlass, false),
        ("frosted-light", "Light · Frosted Glass", "亮色 · 毛玻璃", false, IslandStyleMode::Frosted, false),
        ("frosted-dark", "Dark · Frosted Glass", "暗色 · 毛玻璃", true, IslandStyleMode::Frosted, false),
        ("rt", "Reduce Transparency", "降低透明度 (实色哑光)", theme.dark, IslandStyleMode::LiquidGlass, true),
        ("obsidian", "Classic Obsidian Dark", "经典暗色 OLED", true, IslandStyleMode::Classic, false),
    ];

    let mut grid = row().key("island-four-state-grid").w_full().gaps(14.0, 14.0).flex_wrap();
    for (slug, en_lbl, zh_lbl, dark, style_mode, rt) in variants {
        let sample = build_island_state(
            &IslandSampleSpec {
                phase_idx: state.island_phase_idx.min(3),
                dark,
                style_mode,
                reduce_transparency: rt,
                reduce_motion: effective_rm,
                gap_dip: state.island_bridge_gap_dip,
                locale,
                canvas_size: MATRIX_STAGE_SIZE,
            },
            art.clone(),
        );
        grid = grid.child(
            col().key(format!("island-matrix-tile-{slug}")).gap(6.0)
                .child(text(theme.tr(en_lbl, zh_lbl)).font(MacTypography::single_line(MacTextRole::Caption1, true)).color(palette.label_secondary))
                .child(framed_wallpaper_canvas(
                    format!("island-matrix-canvas-{slug}"), MATRIX_STAGE_SIZE, 14.0, dark && !style_mode.is_classic(), theme.hairline_dip(),
                    el().key(format!("island-matrix-host-{slug}")).size(MATRIX_STAGE_SIZE.0, MATRIX_STAGE_SIZE.1).inert()
                        .child(nano_island_view(&sample)),
                )),
        );
    }

    stage_card(
        theme.tr("3 · Four-State Optical Verification Matrix", "3 · 四态光学对比矩阵"),
        Some(theme.tr(
            "Side-by-side verification of Light Glass, Dark Glass, Reduce Transparency, and Classic Obsidian OLED under the active phase & bridge gap.",
            "在当前形态与融合间距下，一屏对比亮色液态玻璃、暗色液态玻璃、降低透明度与经典曜石黑 OLED 效果。",
        )),
        theme,
        grid,
    )
}

/// Builds the complete `StudioPageId::NanoIsland` specimen page.
pub fn build(state: &StudioState) -> El {
    let theme = &state.theme;
    let effective_rm = theme.reduce_motion || state.island_reduce_motion;
    let mode_label = if state.island_obsidian {
        theme.tr("Obsidian OLED", "曜石黑 OLED")
    } else if theme.reduce_transparency {
        theme.tr("Reduce Transparency", "降低透明度")
    } else if theme.dark {
        theme.tr("Dark · Liquid Glass", "暗色 · 液态玻璃")
    } else {
        theme.tr("Light · Liquid Glass", "亮色 · 液态玻璃")
    };
    let mode_badge = MacBadge::new(mode_label)
        .key("nano-island-mode-badge")
        .badge_style(BadgeStyle::OverGlass)
        .icon(&MacIcon::ISLAND_PILL)
        .size(ControlSize::Medium)
        .build(&header_badge_theme(state.backdrop, theme));
    let header = page_header(StudioPageId::NanoIsland, theme, state.backdrop, Some(mode_badge));
    let art = album_art_pixels();

    col().key("page-nano-island-root").w_full().gap(16.0)
        .child(header)
        .child(build_control_bar(state, effective_rm))
        .child(build_live_stage_card(state, effective_rm, art.clone()))
        .child(build_four_state_matrix_card(state, effective_rm, art))
}

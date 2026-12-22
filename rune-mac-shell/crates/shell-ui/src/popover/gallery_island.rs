//! WYSIWYG NanoIsland visual preview stage & configuration studio inside `gallery_window`.
#![forbid(unsafe_code)]

use std::sync::Arc;

use macos_kit::{MacTheme, controls::MacSlider, icons::MacIcon};
use macos_optical::smooth_k_for_gap_dip;
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, gallery_liquid_stage_gradient, popover_card_border},
    island::{
        ISLAND_BRIDGE_ACTIVATE_GAP_DIP, IslandAlign, IslandColorScheme, IslandDockMode,
        IslandExpandTrigger, IslandMediaActivity, IslandNetworkActivity, IslandPhase,
        IslandPluginCard, IslandShapeStyle, IslandStyleMode, NanoIslandConfig, NanoIslandState,
        nano_island_view,
    },
};

use super::gallery_island_controls::render_island_controls_scroll;
use super::gallery_window::Gallery;

/// Active live preview specimen mode displayed inside the NanoIsland visual stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GalleryIslandPreviewMode {
    #[default]
    Compact,
    Expanded,
    Vertical,
    LiquidBridge,
}

impl GalleryIslandPreviewMode {
    const ALL: [Self; 4] = [Self::Compact, Self::Expanded, Self::Vertical, Self::LiquidBridge];

    const fn key_slug(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Expanded => "expanded",
            Self::Vertical => "vertical",
            Self::LiquidBridge => "bridge",
        }
    }

    const fn label(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Compact, UiLocale::ZhCn) => "紧凑",
            (Self::Compact, UiLocale::ZhTw | UiLocale::ZhHk) => "緊湊",
            (Self::Compact, UiLocale::EnUs) => "Compact",
            (Self::Expanded, UiLocale::ZhCn) => "展开",
            (Self::Expanded, UiLocale::ZhTw | UiLocale::ZhHk) => "展開",
            (Self::Expanded, UiLocale::EnUs) => "Expanded",
            (Self::Vertical, UiLocale::ZhCn) => "竖排",
            (Self::Vertical, UiLocale::ZhTw) => "直排",
            (Self::Vertical, UiLocale::ZhHk) => "豎排",
            (Self::Vertical, UiLocale::EnUs) => "Vertical",
            (Self::LiquidBridge, UiLocale::ZhCn) => "液桥",
            (Self::LiquidBridge, UiLocale::ZhTw | UiLocale::ZhHk) => "液橋",
            (Self::LiquidBridge, UiLocale::EnUs) => "Bridge",
        }
    }
}

/// Complete declarative settings model synchronized between Widget Gallery and `shell-app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryIslandSettings {
    pub enabled: bool,
    pub shape_style: u32,
    pub style_mode: u32,
    pub color_scheme: u32,
    pub dock_mode: u32,
    pub horizontal_align: u32,
    pub scale_percent: u32,
    pub monitor_policy: u32,
    pub expand_trigger: u32,
    pub hover_expand_delay_ms: u32,
    pub auto_hide: bool,
    pub auto_hide_delay_secs: u32,
    pub hide_in_fullscreen: bool,
    pub hide_when_maximized: bool,
    pub enable_liquid_bridge: bool,
    pub show_media_lyrics: bool,
    pub show_network_speed: bool,
    pub show_system_hud: bool,
    pub mounted_plugins: Vec<String>,
    pub detached_count: usize,
}

impl Default for GalleryIslandSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shape_style: 0,
            style_mode: 0,
            color_scheme: 0,
            dock_mode: 0,
            horizontal_align: 0,
            scale_percent: 100,
            monitor_policy: 0,
            expand_trigger: 0,
            hover_expand_delay_ms: 220,
            auto_hide: false,
            auto_hide_delay_secs: 5,
            hide_in_fullscreen: true,
            hide_when_maximized: false,
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
            mounted_plugins: vec![
                "desk_hub".into(),
                "focus_pomodoro".into(),
                "weather_air".into(),
            ],
            detached_count: 0,
        }
    }
}

/// User actions emitted from the NanoIsland studio pane to the shell host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GalleryIslandAction {
    Update(GalleryIslandSettings),
    RecallAllDetached,
    OpenIslandWorkshop,
}

pub type GalleryIslandCallback = Arc<dyn Fn(GalleryIslandAction) + Send + Sync>;

/// State slice embedded inside [`Gallery`] for the NanoIsland visual studio.
#[derive(Clone)]
pub struct GalleryIslandState {
    pub active: bool,
    pub settings: GalleryIslandSettings,
    pub preview_mode: GalleryIslandPreviewMode,
    pub bridge_gap_dip: f32,
    pub on_action: Option<GalleryIslandCallback>,
}

impl Default for GalleryIslandState {
    fn default() -> Self {
        Self {
            active: false,
            settings: GalleryIslandSettings::default(),
            preview_mode: GalleryIslandPreviewMode::default(),
            bridge_gap_dip: 18.0,
            on_action: None,
        }
    }
}

impl Gallery {
    /// Activates the NanoIsland WYSIWYG configuration studio pane inside the Widget Gallery.
    pub fn select_island(&mut self) {
        self.island_studio.active = true;
        self.workshop.active = false;
        self.dragging = None;
        self.error = None;
    }
}

impl GalleryIslandState {
    /// Emits the current [`GalleryIslandSettings`] snapshot to `on_action`.
    pub fn emit_update(&self) {
        self.emit_action(GalleryIslandAction::Update(self.settings.clone()));
    }

    pub(super) fn emit_action(&self, action: GalleryIslandAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }

    pub(super) fn has_plugin(&self, id: &str) -> bool {
        self.settings.mounted_plugins.iter().any(|p| p == id)
    }

    pub(super) fn toggle_plugin(&mut self, id: &str) {
        if let Some(pos) = self.settings.mounted_plugins.iter().position(|p| p == id) {
            self.settings.mounted_plugins.remove(pos);
        } else {
            self.settings.mounted_plugins.push(id.to_owned());
        }
        self.emit_update();
    }
}

fn sample_media(locale: UiLocale) -> IslandMediaActivity {
    let (title, album, lyric) = match locale {
        UiLocale::ZhCn => ("午夜霓虹 · Midnight City", "液态玻璃原声", "霓虹沿着海岸线缓缓流淌，光影交错"),
        UiLocale::ZhTw | UiLocale::ZhHk => ("午夜霓虹 · Midnight City", "液態玻璃原聲", "霓虹沿著海岸線緩緩流淌，光影交錯"),
        UiLocale::EnUs => ("Midnight City", "Hurry Up, We're Dreaming", "Waiting in a car, waiting for a ride in the dark"),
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
        thumbnail: None,
        audio_levels: [0.48, 0.88, 0.64, 0.76],
    }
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

fn sample_mounted_cards(locale: UiLocale, mounted: &[String]) -> Vec<IslandPluginCard> {
    let zh_hant = matches!(locale, UiLocale::ZhTw | UiLocale::ZhHk);
    mounted
        .iter()
        .filter_map(|id| match id.as_str() {
            "focus_pomodoro" => Some(plugin_card(
                id,
                if locale == UiLocale::EnUs { "Pomodoro" } else if zh_hant { "番茄鐘" } else { "番茄钟" },
                if locale == UiLocale::EnUs { "Focus · 24:59 remaining" } else if zh_hant { "專注計時 · 剩餘 24:59" } else { "专注计时 · 剩余 24:59" },
                [255, 159, 10],
            )),
            "weather_air" => Some(plugin_card(
                id,
                if locale == UiLocale::EnUs { "Weather" } else if zh_hant { "天氣" } else { "天气" },
                if locale == UiLocale::EnUs { "Clear 23° · AQI 24" } else if zh_hant { "晴朗 23° · 空氣優" } else { "晴朗 23° · 空气优" },
                [56, 189, 248],
            )),
            "system_pulse" => Some(plugin_card(
                id,
                if locale == UiLocale::EnUs { "Pulse" } else if zh_hant { "效能" } else { "性能" },
                if locale == UiLocale::EnUs { "CPU 18% · Memory 46%" } else if zh_hant { "處理器 18% · 記憶體 46%" } else { "处理器 18% · 内存 46%" },
                [48, 209, 88],
            )),
            "desk_hub" => Some(plugin_card(
                id,
                if locale == UiLocale::EnUs { "Audio" } else if zh_hant { "音訊" } else { "音频" },
                if locale == UiLocale::EnUs { "Audio Hub · Stereo" } else if zh_hant { "系統混音 · 立體聲輸出" } else { "系统混音 · 立体声输出" },
                [255, 55, 95],
            )),
            _ => None,
        })
        .collect()
}

fn compute_detached_preview_rect(
    dock: IslandDockMode,
    main_rect: [f32; 4],
    canvas: (f32, f32),
    gap_dip: f32,
) -> [f32; 4] {
    let (det_w, det_h, gap) = (160.0_f32, 44.0_f32, gap_dip.clamp(0.0, 96.0));
    let [mx, my, mw, mh] = main_rect;
    let cx = (mx + (mw - det_w) * 0.5).clamp(8.0, (canvas.0 - det_w - 8.0).max(8.0));
    let cy = (my + (mh - det_h) * 0.5).clamp(4.0, (canvas.1 - det_h - 4.0).max(4.0));
    let (x, y) = match dock {
        IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => {
            (cx, (my + mh + gap).min((canvas.1 - det_h - 4.0).max(4.0)))
        }
        IslandDockMode::BottomEdge => (cx, (my - gap - det_h).max(4.0)),
        IslandDockMode::LeftVertical => ((mx + mw + gap).min((canvas.0 - det_w - 8.0).max(8.0)), cy),
        IslandDockMode::RightVertical => ((mx - gap - det_w).max(8.0), cy),
    };
    [x, y, det_w, det_h]
}

fn build_preview_island_state(s: &Gallery, canvas_size: (f32, f32)) -> NanoIslandState {
    let cfg = &s.island_studio.settings;
    let selected_dock = IslandDockMode::from_pref(cfg.dock_mode);
    let dock_mode = if s.island_studio.preview_mode == GalleryIslandPreviewMode::Vertical
        && !selected_dock.is_vertical()
    {
        IslandDockMode::LeftVertical
    } else {
        selected_dock
    };
    let mut island = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::from_pref(cfg.shape_style),
        style_mode: IslandStyleMode::from_pref(cfg.style_mode),
        color_scheme: IslandColorScheme::from_pref(cfg.color_scheme),
        dock_mode,
        horizontal_align: IslandAlign::from_pref(cfg.horizontal_align),
        scale_percent: cfg.scale_percent.clamp(80, 140),
        expand_trigger: IslandExpandTrigger::from_pref(cfg.expand_trigger),
        hover_expand_delay_ms: cfg.hover_expand_delay_ms.clamp(100, 800),
        auto_hide: cfg.auto_hide,
        auto_hide_delay_secs: cfg.auto_hide_delay_secs.clamp(2, 30),
        hide_in_fullscreen: cfg.hide_in_fullscreen,
        hide_when_maximized: cfg.hide_when_maximized,
        enable_liquid_bridge: cfg.enable_liquid_bridge,
        show_media_lyrics: cfg.show_media_lyrics,
        show_network_speed: cfg.show_network_speed,
        show_system_hud: cfg.show_system_hud,
    });
    island.locale = s.locale;
    island.dark_mode = s.dark;
    island.reduce_transparency = s.reduced;
    island.canvas_size_dip = canvas_size;
    island.media = Some(sample_media(s.locale));
    island.network = Some(IslandNetworkActivity { down_kbps: 14_848.0, up_kbps: 2_355.0 });
    island.mounted_cards = sample_mounted_cards(s.locale, &cfg.mounted_plugins);
    island.waveform_phase = 1.15;

    match s.island_studio.preview_mode {
        GalleryIslandPreviewMode::Expanded => {
            island.phase = IslandPhase::Expanded;
            island.expand_progress.snap(1.0);
            island.show_lyrics_panel = cfg.show_media_lyrics;
        }
        GalleryIslandPreviewMode::LiquidBridge => {
            let main_rect = island.current_capsule_rect_dip(canvas_size.0, canvas_size.1);
            let gap = s.island_studio.bridge_gap_dip.clamp(0.0, 96.0);
            let det_rect = compute_detached_preview_rect(dock_mode, main_rect, canvas_size, gap);
            let target_id = island
                .mounted_cards
                .first()
                .map_or_else(|| "focus_pomodoro".to_owned(), |c| c.widget_id.clone());
            island.begin_detach_drag(target_id, det_rect);
            if gap > ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
                island.phase = IslandPhase::DraggingDetach;
            }
            island.update_bridge_proximity(det_rect, gap);
            island.bridge_opacity.snap(1.0);
        }
        GalleryIslandPreviewMode::Compact | GalleryIslandPreviewMode::Vertical => {
            island.phase = IslandPhase::Compact;
            island.expand_progress.snap(0.0);
        }
    }
    island
}

fn render_stage_header(s: &Gallery, stage_dark: bool, theme: &MacTheme) -> El {
    let fg = fg_primary(stage_dark);
    let accent = theme.accent_color();
    let cfg = &s.island_studio.settings;
    let status_text = match (cfg.enabled, s.locale) {
        (true, UiLocale::ZhCn) => format!("已启用 · {}%", cfg.scale_percent),
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => format!("已啟用 · {}%", cfg.scale_percent),
        (true, UiLocale::EnUs) => format!("Enabled · {}%", cfg.scale_percent),
        (false, UiLocale::ZhCn) => format!("未启用 · {}%", cfg.scale_percent),
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => format!("未啟用 · {}%", cfg.scale_percent),
        (false, UiLocale::EnUs) => format!("Off · {}%", cfg.scale_percent),
    };
    let (status_bg, status_ink) = if cfg.enabled {
        (accent.alpha(0.18), accent)
    } else {
        (fg.alpha(0.08), fg_secondary(stage_dark))
    };

    let mut mode_bar = row().key("gallery-island-preview-modes").gap(4.0).center_y();
    for mode in GalleryIslandPreviewMode::ALL {
        let active = s.island_studio.preview_mode == mode;
        let lbl = mode.label(s.locale);
        let (bg, hover, ink) = if active { (accent, accent.alpha(0.88), Color::WHITE) } else { (fg.alpha(0.08), fg.alpha(0.16), fg) };
        mode_bar = mode_bar.child(
            row()
                .key(format!("gallery-island-mode-{}", mode.key_slug())).role("tab").label(lbl)
                .h(24.0).px(9.0).radius(12.0).center().fill(bg).hover(hover).hit()
                .on_press(move |g: &mut Gallery| g.island_studio.preview_mode = mode)
                .child(text(lbl).font(TextStyle::new(11.0, if active { 620.0 } else { 520.0 })).color(ink)),
        );
    }

    row()
        .key("gallery-island-stage-header").w_full().h(28.0).center_y().gap(8.0)
        .child(icon(&MacIcon::ISLAND_PILL, 14.0).color(accent))
        .child(text("NanoIsland").font(TextStyle::new(14.0, 660.0)).color(fg))
        .child(
            el().key("gallery-island-status-pill").h(20.0).px(8.0).radius(10.0).center().fill(status_bg)
                .child(text(status_text).font(TextStyle::new(10.5, 600.0).features("'tnum' 1")).color(status_ink)),
        )
        .child(spacer())
        .child(mode_bar)
}

fn render_bridge_gap_controls(s: &Gallery, stage_dark: bool, theme: &MacTheme) -> El {
    let fg = fg_primary(stage_dark);
    let accent = theme.accent_color();
    let gap = s.island_studio.bridge_gap_dip.clamp(0.0, 96.0);
    let bridged = s.island_studio.settings.enable_liquid_bridge && smooth_k_for_gap_dip(gap, false) > 0.0;
    let (title, state_lbl) = match s.locale {
        UiLocale::ZhCn => ("液桥间距", if bridged { "液态融合" } else { "已分离" }),
        UiLocale::ZhTw | UiLocale::ZhHk => ("液橋間距", if bridged { "液態融合" } else { "已分離" }),
        UiLocale::EnUs => ("Bridge Gap", if bridged { "Bridged" } else { "Detached" }),
    };

    let mut presets = row().gap(4.0).center_y();
    for val in [8u32, 24, 48, 84] {
        let active = (gap - val as f32).abs() <= 2.0;
        let (bg, hover, ink) = if active { (accent, accent.alpha(0.88), Color::WHITE) } else { (fg.alpha(0.08), fg.alpha(0.16), fg) };
        presets = presets.child(
            row()
                .key(format!("gallery-island-gap-{val}")).role("button").label(format!("{title} {val}"))
                .h(22.0).px(8.0).radius(11.0).center().fill(bg).hover(hover).hit()
                .on_press(move |g: &mut Gallery| g.island_studio.bridge_gap_dip = val as f32)
                .child(text(val.to_string()).font(TextStyle::new(10.5, 600.0).features("'tnum' 1")).color(ink)),
        );
    }

    row()
        .key("gallery-island-bridge-controls").w_full().h(28.0).center_y().gap(8.0)
        .child(text(title).font(TextStyle::new(11.5, 560.0)).color(fg_secondary(stage_dark)))
        .child(
            MacSlider::new("gallery-island-bridge-slider", gap).range(0.0..=96.0).step(2.0).width(150.0)
                .label(title).hide_label().value_text(format!("{gap:.0}"))
                .on_change(|g: &mut Gallery, v, _| g.island_studio.bridge_gap_dip = v.clamp(0.0, 96.0))
                .build(theme),
        )
        .child(presets)
        .child(spacer())
        .child(
            text(format!("{gap:.0} · {state_lbl}"))
                .font(TextStyle::new(11.0, 600.0).features("'tnum' 1"))
                .color(if bridged { accent } else { fg_secondary(stage_dark) }),
        )
}

fn render_preview_stage(s: &Gallery, pane_w: f32, theme: &MacTheme) -> El {
    let is_bridge = s.island_studio.preview_mode == GalleryIslandPreviewMode::LiquidBridge;
    let is_notch = IslandShapeStyle::from_pref(s.island_studio.settings.shape_style).is_edge_notch();
    let canvas_size = ((pane_w - 64.0).max(300.0), if is_bridge { 164.0 } else { 198.0 });
    let preview_state = build_preview_island_state(s, canvas_size);
    let stage_dark = preview_state.effective_dark();
    let (g_top, g_bot) = gallery_liquid_stage_gradient(stage_dark, s.reduced);
    let island_el = nano_island_view(&preview_state);

    let live_host = if is_notch {
        let screen_tint = if stage_dark {
            Color::BLACK.alpha(0.18)
        } else {
            Color::WHITE.alpha(0.22)
        };
        let mini_screen = el()
            .key("gallery-island-notch-frame")
            .size(canvas_size.0, canvas_size.1)
            .radius(12.0)
            .continuous_corners()
            .clip_rounded(12.0)
            .fill(screen_tint)
            .border(1.0, popover_card_border(stage_dark))
            .child(island_el);
        col()
            .key("gallery-island-live-host")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .inert()
            .child(mini_screen)
    } else {
        el().key("gallery-island-live-host")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .inert()
            .child(island_el)
    };

    let mut stage = col()
        .key("gallery-island-stage")
        .w_full()
        .h(254.0)
        .px(14.0)
        .py(10.0)
        .gap(6.0)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .gradient(g_top, g_bot)
        .border(1.0, popover_card_border(stage_dark))
        .child(render_stage_header(s, stage_dark, theme))
        .child(live_host);
    if is_bridge {
        stage = stage.child(render_bridge_gap_controls(s, stage_dark, theme));
    }
    stage
}

/// Renders the full NanoIsland WYSIWYG preview stage and scrollable settings pane inside Gallery.
pub(super) fn render_gallery_island_pane(s: &Gallery, pane_w: f32, body_h: f32, theme: &MacTheme) -> El {
    col()
        .key("gallery-island-pane").w(pane_w).h(body_h).min_h(0.0).px(18.0).py(14.0).gap(12.0)
        .child(render_preview_stage(s, pane_w, theme))
        .child(render_island_controls_scroll(s, theme))
}

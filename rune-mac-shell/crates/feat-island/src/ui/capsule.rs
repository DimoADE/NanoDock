//! Declarative NanoIsland `HiddenEdge` thin pill strip, horizontal compact capsule, and
//! vertical edge rail views (`LeftVertical` / `RightVertical`).

use macos_kit::icons::MacIcon;
use macos_optical::{LiquidBridgeSpec, MacosOpticalElExt, linear_to_srgb};
use rune::{
    Color, Drag, El, Phase, Shadow, Spring, SurfaceFit, TextStyle, Tx, col, el, icon, row, text,
};

use shell_ui::colors::{IslandPalette, island_rgb_color};
use shell_ui::surface_material::{
    DEFAULT_SURFACE_BLUR_PERCENT, GlobalSurfaceStyle, SurfaceMaterial, SurfaceShadow,
    frost_radius_for_blur,
};

use super::copy::island_copy;
use super::host_handlers::{
    island_hover, island_main_drag, island_pointer_move, island_press, island_wheel,
};
use super::state::{
    ISLAND_PAGE_MEDIA, ISLAND_PAGE_NETWORK, IslandDragPhase, IslandHudKind, IslandPhase,
    IslandStyleMode, NanoIslandState, format_network_rate,
};

/// Returns `true` when the unified GPU `liquid_bridge` layer is actively painting the merged
/// surface chrome for the main capsule (`rect_a`), so the primary capsule suppresses its own
/// duplicate border/fill and lets the metaball neck flow seamlessly without a seam.
#[inline]
pub(crate) fn is_liquid_bridge_covering_main(s: &NanoIslandState) -> bool {
    matches!(
        s.phase,
        IslandPhase::BridgingMerge | IslandPhase::DraggingDetach
    ) && s.config.enable_liquid_bridge
        && !s.reduce_motion
        && s.bridge_drag.is_some()
}

/// Shared main-island drag dispatcher wired onto both horizontal and vertical compact capsules
/// (and their inner resident chips) so four-edge magnetic snapping works symmetrically from any edge.
pub(crate) fn dispatch_main_island_drag(state: &mut NanoIslandState, d: &mut Drag, tx: &mut Tx) {
    match d.phase {
        Phase::Down => {
            d.data = 0.0;
        }
        Phase::Move => {
            if d.data <= 0.5 && d.dx.hypot(d.dy) >= 4.0 {
                d.data = 1.0;
                state.set_main_dragging(true);
                if let Some(cb) = &state.callbacks.on_drag_main_island_phase {
                    cb(IslandDragPhase::Down, [0.0, 0.0]);
                    cb(IslandDragPhase::Move, [d.dx, d.dy]);
                } else if let Some(cb) = &state.callbacks.on_drag_main_island {
                    cb([d.dx, d.dy]);
                }
                tx.wake_after(std::time::Duration::ZERO);
            } else if d.data > 0.5 {
                state.set_main_dragging(true);
                if let Some(cb) = &state.callbacks.on_drag_main_island_phase {
                    cb(IslandDragPhase::Move, [d.dx, d.dy]);
                } else if let Some(cb) = &state.callbacks.on_drag_main_island {
                    cb([d.dx, d.dy]);
                }
                tx.wake_after(std::time::Duration::ZERO);
            }
        }
        Phase::Up => {
            state.set_main_dragging(false);
            if d.data > 0.5
                && let Some(cb) = &state.callbacks.on_drag_main_island_phase
            {
                let phase = if d.cancelled() {
                    IslandDragPhase::Cancel
                } else {
                    IslandDragPhase::Up
                };
                cb(phase, [d.dx, d.dy]);
                tx.wake_after(std::time::Duration::ZERO);
            }
            d.data = 0.0;
        }
    }
}

#[inline]
fn color_to_bridge_rgba(c: Color) -> [f32; 4] {
    [
        linear_to_srgb(c.r),
        linear_to_srgb(c.g),
        linear_to_srgb(c.b),
        c.a.clamp(0.0, 1.0),
    ]
}

/// Aligns `LiquidBridgeSpec` fill, refraction, blur mix, and rim colors with the active
/// `IslandPalette`, global Clear/Tinted Liquid Glass preference, and Dock-aligned blur strength
/// so `EdgeNotch` and Liquid Bridge transitions showcase crisp Snell lens refraction rather than
/// flat opaque fill.
#[inline]
pub(crate) fn apply_skin_bridge_palette_styled(
    mut spec: LiquidBridgeSpec,
    style: IslandStyleMode,
    glass_tinted: bool,
    blur_percent: u32,
    palette: &IslandPalette,
) -> LiquidBridgeSpec {
    if style.is_cream_warm() || style.is_floating_cloud() {
        return spec.with_palette(
            color_to_bridge_rgba(palette.surface_bg),
            color_to_bridge_rgba(palette.surface_border),
        );
    }
    if style == IslandStyleMode::LiquidGlass && !spec.reduce_transparency {
        // Align EdgeNotch / LiquidBridge tonal density with Dock's `base_liquid_glass_spec`:
        // Light Tinted uses Dock's neutral `172.5/255` smoked-silver luminance target so the
        // notch stays crisp over white windows instead of washing into milky white, while Clear
        // matches Dock's `0.10` (dark) / `0.065` (light) translucent tint alphas.
        let fill = match (spec.dark_mode, glass_tinted) {
            (true, true) => [0.078, 0.082, 0.098, 0.46],
            (true, false) => [0.08, 0.09, 0.12, 0.10],
            (false, true) => [172.5 / 255.0, 174.0 / 255.0, 178.0 / 255.0, 0.36],
            (false, false) => [0.96, 0.97, 0.99, 0.065],
        };
        spec.refract_strength = 1.45;
        if blur_percent == 0 {
            spec.blur_mix = 0.0;
            spec = spec.with_frost_radius_pt(0.0);
        } else {
            // Match Dock's `base_liquid_glass_spec` 1:1: control frost strength via the Kawase
            // blur pyramid radius (`frost_radius_for_blur(blur_percent)` = `blur_percent * 0.4`)
            // and sample 100% blurred backdrop (`blur_mix = 1.0`) across the interior instead of
            // mixing sharp unblurred desktop pixels back over the glass.
            spec.blur_mix = 1.0;
            spec = spec.with_frost_radius_pt(frost_radius_for_blur(blur_percent));
        }
        spec = spec.with_dock_glass_optics(glass_tinted);
        return spec.with_palette(fill, spec.rim_rgba);
    }
    let fill = color_to_bridge_rgba(palette.surface_bg);
    spec.with_palette(fill, spec.rim_rgba)
}

/// Renders the GPU concave-eared Edge Notch surface silhouette via [`LiquidBridgeSpec`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn island_notch_background_styled(
    size: (f32, f32),
    corner_r: f32,
    notch_edge: u8,
    style: IslandStyleMode,
    dark: bool,
    reduce_transparency: bool,
    glass_tinted: bool,
    blur_percent: u32,
    palette: &IslandPalette,
) -> El {
    island_notch_background_styled_tinted(
        size,
        corner_r,
        notch_edge,
        style,
        dark,
        reduce_transparency,
        glass_tinted,
        blur_percent,
        palette,
        None,
    )
}

/// Renders the GPU concave-eared Edge Notch silhouette with an optional seamless fill override
/// (used so full-bleed atmospheric pages like the NodeLane Weather Island unify their concave
/// cat-ears with the sky gradient across all material styles).
#[allow(clippy::too_many_arguments)]
pub(crate) fn island_notch_background_styled_tinted(
    size: (f32, f32),
    corner_r: f32,
    notch_edge: u8,
    style: IslandStyleMode,
    dark: bool,
    reduce_transparency: bool,
    glass_tinted: bool,
    blur_percent: u32,
    palette: &IslandPalette,
    fill_override: Option<Color>,
) -> El {
    let (w, h) = size;
    let rect = [0.0, 0.0, w, h];
    let spec = if fill_override.is_some() {
        // Full-bleed atmospheric pages (e.g. Weather Island) use opaque matte cat-ears so the
        // ears match `sky_top`/`sky_bottom` with 0 color seam even in Liquid Glass / Frosted modes.
        LiquidBridgeSpec::classic(
            rect,
            corner_r,
            [0.0; 4],
            0.0,
            0.0,
            if style.is_cream_warm() { false } else { dark },
            reduce_transparency,
        )
    } else {
        match style {
            IslandStyleMode::LiquidGlass | IslandStyleMode::FloatingCloud => {
                LiquidBridgeSpec::liquid_glass(
                    rect,
                    corner_r,
                    [0.0; 4],
                    0.0,
                    0.0,
                    dark,
                    reduce_transparency,
                )
            }
            IslandStyleMode::Frosted => LiquidBridgeSpec::frosted_glass(
                rect,
                corner_r,
                [0.0; 4],
                0.0,
                0.0,
                dark,
                reduce_transparency,
            ),
            IslandStyleMode::Classic | IslandStyleMode::CreamWarm => LiquidBridgeSpec::classic(
                rect,
                corner_r,
                [0.0; 4],
                0.0,
                0.0,
                if style.is_cream_warm() { false } else { dark },
                reduce_transparency,
            ),
        }
    };
    let mut spec =
        apply_skin_bridge_palette_styled(spec, style, glass_tinted, blur_percent, palette)
            .with_notch_edge(notch_edge);
    if let Some(fill) = fill_override {
        spec.refract_strength = 0.0;
        spec.blur_mix = 0.0;
        spec.frost_radius_override_pt = 0.0;
        spec.dock_optics = false;
        spec = spec.with_palette(color_to_bridge_rgba(fill), spec.rim_rgba);
    }
    el().key("island-edge-notch-bg")
        .absolute(0.0, 0.0)
        .size(w.max(1.0), h.max(1.0))
        .liquid_bridge(spec)
        .inert()
}

/// Applies matching Liquid Glass (identical to Dock's optical lens shader & Clear/Tinted mode),
/// Frosted Glass, Classic, CreamWarm, FloatingCloud, or Reduce Transparency chrome.
#[allow(clippy::too_many_arguments)]
pub(crate) fn island_surface_chrome_styled(
    base: El,
    style: IslandStyleMode,
    dark: bool,
    reduce_transparency: bool,
    glass_tinted: bool,
    blur_percent: Option<u32>,
    low_cost_igpu: bool,
    radius: f32,
    palette: &IslandPalette,
) -> El {
    let shaped = base.radius(radius).continuous_corners();
    match style {
        IslandStyleMode::LiquidGlass => {
            let blur = blur_percent.unwrap_or(DEFAULT_SURFACE_BLUR_PERCENT);
            if reduce_transparency {
                let mat = SurfaceMaterial::card(
                    GlobalSurfaceStyle::from_flags(false, glass_tinted, blur),
                    dark,
                    true,
                )
                .with_shadow(SurfaceShadow::Card);
                mat.apply(shaped.fill(palette.surface_bg))
            } else {
                // Match Dock's canonical `SurfaceMaterial::dock` Liquid Glass lens directly
                // (zero opaque `.fill(palette.surface_bg)` smothering Snell bevel refraction).
                let mat = SurfaceMaterial::dock(
                    GlobalSurfaceStyle::from_flags(false, glass_tinted, blur)
                        .with_low_cost_igpu(low_cost_igpu),
                    dark,
                    false,
                )
                .with_shadow(SurfaceShadow::Card);
                mat.apply(shaped)
            }
        }
        IslandStyleMode::FloatingCloud => {
            let blur = blur_percent.unwrap_or(DEFAULT_SURFACE_BLUR_PERCENT);
            let mat = SurfaceMaterial::card(
                GlobalSurfaceStyle::from_flags(false, true, blur).with_low_cost_igpu(low_cost_igpu),
                dark,
                reduce_transparency,
            )
            .with_shadow(SurfaceShadow::Card);
            mat.apply(shaped.fill(palette.surface_bg))
        }
        IslandStyleMode::Frosted => {
            let blur = blur_percent.unwrap_or(65);
            let mat = SurfaceMaterial::card(
                GlobalSurfaceStyle::from_flags(true, true, blur),
                dark,
                reduce_transparency,
            )
            .with_auto_frosted_fill(true)
            .with_shadow(SurfaceShadow::Card);
            let frosted_base = if reduce_transparency {
                shaped.fill(palette.surface_bg)
            } else {
                shaped
            };
            mat.apply(frosted_base)
        }
        IslandStyleMode::Classic | IslandStyleMode::CreamWarm => shaped
            .fill(palette.surface_bg)
            .border(1.0, palette.surface_border)
            .box_shadow(Shadow::core_animation(
                0.0,
                4.0,
                12.0,
                Color::BLACK.alpha(if dark && !style.is_cream_warm() {
                    0.24
                } else {
                    0.11
                }),
            ))
            .box_shadow(Shadow::core_animation(
                0.0,
                1.0,
                3.0,
                Color::BLACK.alpha(if dark && !style.is_cream_warm() {
                    0.14
                } else {
                    0.07
                }),
            )),
    }
}

/// Applies matching Liquid Glass, Frosted Glass, Classic (Porcelain Light / Obsidian Dark),
/// CreamWarm, FloatingCloud, or Reduce Transparency chrome with an explicit blur percentage.
pub(crate) fn island_surface_chrome_with_blur(
    base: El,
    style: IslandStyleMode,
    dark: bool,
    reduce_transparency: bool,
    blur_percent: Option<u32>,
    radius: f32,
    palette: &IslandPalette,
) -> El {
    island_surface_chrome_styled(
        base,
        style,
        dark,
        reduce_transparency,
        true,
        blur_percent,
        false,
        radius,
        palette,
    )
}

/// Resolves the [`shell_widget_ir::WidgetBackground`] and effective dark-surface polarity matching
/// an island skin so embedded plugin widget trees preserve readable contrast across all 5 skins.
#[inline]
pub(crate) fn widget_background_for_island_style(
    style: IslandStyleMode,
    dark: bool,
) -> (shell_widget_ir::WidgetBackground, bool) {
    match style {
        IslandStyleMode::Classic => (
            shell_widget_ir::WidgetBackground::SolidRgb(if dark {
                [7, 7, 10]
            } else {
                [249, 250, 253]
            }),
            dark,
        ),
        IslandStyleMode::CreamWarm => (
            shell_widget_ir::WidgetBackground::SolidRgb([252, 247, 238]),
            false,
        ),
        IslandStyleMode::LiquidGlass
        | IslandStyleMode::Frosted
        | IslandStyleMode::FloatingCloud => (shell_widget_ir::WidgetBackground::SystemGlass, dark),
    }
}

/// Returns the SF-Symbols-style vector icon matching a transient [`IslandHudKind`].
pub(crate) fn hud_kind_icon(kind: IslandHudKind) -> &'static rune::Icon {
    match kind {
        IslandHudKind::Volume => &MacIcon::SPEAKER_WAVE,
        IslandHudKind::Brightness => &MacIcon::SUN,
        IslandHudKind::BluetoothBattery => &MacIcon::BLUETOOTH,
        IslandHudKind::DriveInserted => &MacIcon::HARD_DRIVE,
        IslandHudKind::ScreenshotSaved => &MacIcon::PHOTO,
        IslandHudKind::ToastAlert => &MacIcon::BELL,
    }
}

/// Renders the animated 4-bar audio waveform indicator driven by `audio_levels` and `phase`.
pub(crate) fn render_waveform_bars(
    levels: [f32; 4],
    phase: f32,
    playing: bool,
    reduce_motion: bool,
    max_height: f32,
    bar_color: Color,
) -> El {
    render_waveform_bars_ex(levels, phase, playing, false, reduce_motion, max_height, bar_color)
}

/// Renders the 4-bar audio waveform indicator, driving bar heights directly from live
/// per-process FFT bands when `real_fft` is `true` and falling back smoothly to synthetic wave
/// motion otherwise.
pub(crate) fn render_waveform_bars_ex(
    levels: [f32; 4],
    phase: f32,
    playing: bool,
    real_fft: bool,
    reduce_motion: bool,
    max_height: f32,
    bar_color: Color,
) -> El {
    let mut bars = row()
        .key("island-waveform")
        .gap(2.0)
        .h(max_height)
        .center_y();
    for (idx, level) in levels.into_iter().enumerate() {
        let animated = if playing && real_fft && !reduce_motion {
            let safe = if level.is_finite() {
                level.clamp(0.0, 1.0)
            } else {
                0.0
            };
            (0.18 + safe * 0.82).clamp(0.18, 1.0)
        } else {
            let base_lvl = if level.is_finite() {
                level.clamp(0.18, 1.0)
            } else {
                0.25
            };
            if playing && !reduce_motion {
                let wave = ((phase + idx as f32 * 1.15).sin() * 0.5 + 0.5).clamp(0.15, 1.0);
                (base_lvl * 0.55 + wave * 0.45).clamp(0.20, 1.0)
            } else if playing {
                base_lvl
            } else {
                0.24
            }
        };
        let h = (max_height * animated).max(3.0);
        bars = bars.child(
            el().key(format!("island-wave-bar-{idx}"))
                .size(2.5, h)
                .radius(1.25)
                .fill(bar_color)
                .motion(Spring::NONE),
        );
    }
    bars
}

/// Renders the `HiddenEdge` thin pill strip (`72 × 5 DIP` top/bottom, `5 × 72 DIP` left/right).
pub fn render_hidden_edge_strip(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let radius = w.min(h) * 0.5;
    el().key("island-primary-shell")
        .role("button")
        .label(copy.wake_island)
        .absolute(x, y)
        .size(w, h)
        .radius(radius)
        .fill(palette.edge_strip_fill)
        .border(0.75, palette.surface_border)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if inside {
                state.on_pointer_enter();
                tx.wake_after(std::time::Duration::ZERO);
            }
        }))
        .on_press(island_press(|state, tx| {
            state.on_pointer_enter();
            tx.wake_after(std::time::Duration::ZERO);
        }))
}

fn compact_leading_glyph(s: &NanoIslandState, palette: &IslandPalette, size: f32) -> El {
    if let Some(hud) = &s.system_hud
        && s.config.show_system_hud
    {
        return el()
            .key("island-compact-hud-icon")
            .size(size, size)
            .radius(size * 0.5)
            .fill(palette.accent_hud.alpha(0.20))
            .center()
            .child(icon(hud_kind_icon(hud.kind), size * 0.58).color(palette.accent_hud));
    }
    let active = s.active_page_id();
    if active == ISLAND_PAGE_NETWORK && s.config.show_network_speed {
        return el()
            .key("island-compact-net-badge")
            .size(size, size)
            .radius(6.0)
            .continuous_corners()
            .fill(palette.accent_network_down.alpha(0.20))
            .center()
            .child(
                icon(&MacIcon::SPEED_ARROW_UP_DOWN, size * 0.62)
                    .color(palette.accent_network_down),
            );
    }
    if active != ISLAND_PAGE_MEDIA
        && let Some(card) = s.mounted_cards.iter().find(|c| c.widget_id == active)
    {
        let accent = island_rgb_color(card.accent_rgb, 0.95);
        let glyph = match card.widget_id.as_str() {
            "focus_pomodoro" => &MacIcon::TIMER_RING,
            "system_pulse" => &MacIcon::SPEED_ARROW_UP_DOWN,
            _ => &MacIcon::ISLAND_PILL,
        };
        return el()
            .key(format!("island-compact-plugin-badge-{}", card.widget_id))
            .size(size, size)
            .radius(6.0)
            .continuous_corners()
            .fill(accent.alpha(0.20))
            .center()
            .child(icon(glyph, size * 0.60).color(accent));
    }
    if let Some(media) = &s.media {
        if let Some(px) = &media.thumbnail {
            return el()
                .key("island-compact-art")
                .size(size, size)
                .radius(6.0)
                .continuous_corners()
                .clip_rounded(6.0)
                .pixels_fit(px, SurfaceFit::Fit)
                .motion(Spring::NONE);
        }
        return el()
            .key("island-compact-music-badge")
            .size(size, size)
            .radius(6.0)
            .continuous_corners()
            .fill(palette.accent_media.alpha(0.22))
            .center()
            .child(icon(&MacIcon::WAVEFORM_MUSIC, size * 0.62).color(palette.accent_media));
    }
    if let Some(card) = s.mounted_cards.first() {
        let accent = island_rgb_color(card.accent_rgb, 0.95);
        return el()
            .key("island-compact-plugin-dot")
            .size(size * 0.55, size * 0.55)
            .radius(size * 0.275)
            .fill(accent);
    }
    el().key("island-compact-idle-icon")
        .size(size, size)
        .center()
        .child(icon(&MacIcon::ISLAND_PILL, size * 0.72).color(palette.text_secondary))
}

fn compact_headline_text(s: &NanoIslandState) -> String {
    let copy = island_copy(s.locale);
    if let Some(hud) = &s.system_hud
        && s.config.show_system_hud
    {
        return if hud.title.trim().is_empty() {
            copy.hud_alert.to_owned()
        } else {
            hud.title.clone()
        };
    }
    let active = s.active_page_id();
    if active == ISLAND_PAGE_NETWORK && s.config.show_network_speed {
        if let Some(net) = &s.network {
            return format!(
                "{} {} · {} {}",
                copy.network_download,
                format_network_rate(net.down_kbps),
                copy.network_upload,
                format_network_rate(net.up_kbps)
            );
        }
        return copy.network_tab.to_owned();
    }
    if active != ISLAND_PAGE_MEDIA
        && let Some(card) = s.mounted_cards.iter().find(|c| c.widget_id == active)
    {
        return if card.summary.trim().is_empty() {
            card.title.clone()
        } else {
            format!("{} · {}", card.title, card.summary)
        };
    }
    if let Some(media) = &s.media {
        if s.config.show_media_lyrics && !media.lyric_line.trim().is_empty() {
            return media.lyric_line.clone();
        }
        if !media.title.trim().is_empty() {
            return media.title.clone();
        }
        return copy.now_playing.to_owned();
    }
    if let Some(card) = s.mounted_cards.first()
        && !card.summary.trim().is_empty()
    {
        return card.summary.clone();
    }
    copy.empty_idle.to_owned()
}

fn compact_trailing_cluster(s: &NanoIslandState, palette: &IslandPalette, width: f32) -> Option<El> {
    let mut cluster = row().key("island-compact-trailing").gap(6.0).center_y();
    let mut has_child = false;
    let active = s.active_page_id();

    if active == ISLAND_PAGE_MEDIA
        && let Some(media) = &s.media
    {
        let (levels, real_fft) = match s.live_audio_levels {
            Some(real) if media.playing => (s.fx.fft_filter.levels(real), true),
            _ => (media.audio_levels, false),
        };
        cluster = cluster.child(render_waveform_bars_ex(
            levels,
            s.waveform_phase,
            media.playing,
            real_fft,
            s.reduce_motion,
            13.0,
            palette.waveform_bar,
        ));
        has_child = true;
    }

    if active != ISLAND_PAGE_NETWORK
        && width >= 205.0
        && s.config.show_network_speed
        && let Some(net) = &s.network
    {
        if has_child {
            cluster = cluster.child(
                el().key("island-compact-divider")
                    .size(1.0, 14.0)
                    .fill(palette.divider),
            );
        }
        let speed = format_network_rate(net.down_kbps);
        cluster = cluster.child(
            row()
                .key("island-compact-net-pill")
                .gap(3.0)
                .center_y()
                .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 11.0).color(palette.accent_network_down))
                .child(
                    text(speed)
                        .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
                        .color(palette.text_secondary)
                        .motion(Spring::NONE),
                ),
        );
        has_child = true;
    } else if width >= 205.0 && !s.mounted_cards.is_empty() && !has_child {
        let count_text = format!("{}", s.mounted_cards.len());
        cluster = cluster.child(
            el().key("island-compact-plugin-count")
                .px(6.0)
                .py(2.0)
                .radius(8.0)
                .fill(palette.pill_button_bg)
                .child(
                    text(count_text)
                        .font(TextStyle::new(10.0, 620.0).features("'tnum' 1"))
                        .color(palette.text_secondary),
                ),
        );
        has_child = true;
    }

    has_child.then_some(cluster)
}

/// Builds the horizontal compact inner content (without outer shell chrome) for unified
/// crossfade composition in [`super::bridge_layer::nano_island_view`].
pub(crate) fn render_compact_inner(
    s: &NanoIslandState,
    palette: &IslandPalette,
    w: f32,
    h: f32,
) -> El {
    let icon_size = (h - 12.0).clamp(16.0, 24.0);
    let headline = compact_headline_text(s);
    let use_v2_bar = (s.has_any_v2_module() || super::resident_bar::has_any_resident_slot(s))
        && !(s.config.show_system_hud && s.system_hud.is_some());

    if use_v2_bar {
        super::resident_bar::render_resident_slots(s, w, palette)
    } else {
        let mut legacy = row()
            .key("island-compact-row")
            .w_full()
            .h_full()
            .px(10.0)
            .gap(8.0)
            .center_y()
            .child(compact_leading_glyph(s, palette, icon_size))
            .child(
                text(headline)
                    .key("island-compact-headline")
                    .font(TextStyle::new(12.0, 580.0))
                    .color(palette.text_primary)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .motion(Spring::NONE),
            );
        if let Some(trailing) = compact_trailing_cluster(s, palette, w) {
            legacy = legacy.child(trailing);
        }
        legacy
    }
}

/// Renders the horizontal `Compact` NanoIsland capsule with adaptive truncation when
/// `menubar_safe_width_dip` is constrained.
pub fn render_compact_capsule(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let radius = s.capsule_corner_radius_dip(rect);
    let reveal_opacity = ((s.edge_reveal.value() - 0.15) / 0.85).clamp(0.0, 1.0);
    let collapse_opacity = if s.reduce_motion {
        1.0
    } else {
        ((0.45 - s.expand_progress.value()) / 0.25).clamp(0.0, 1.0)
    };
    let content_opacity = reveal_opacity.min(collapse_opacity);
    let content = render_compact_inner(s, palette, w, h);

    let base = el()
        .key("island-primary-shell")
        .role("button")
        .label(copy.expand_island)
        .absolute(x, y)
        .size(w, h)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if inside {
                state.on_pointer_enter();
            } else if state.phase != super::state::IslandPhase::Expanded {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .on_pointer_move_local_handler(island_pointer_move(move |state, ev, tx| {
            if state.phase == super::state::IslandPhase::Compact {
                state.set_pet_pointer_local(ev.x, ev.y, w, h);
                tx.wake_after(std::time::Duration::ZERO);
            }
        }))
        .on_press(island_press(|state, tx| {
            state.toggle_expand();
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .on_wheel_handler(island_wheel(|state, ev, tx| {
            if state.handle_wheel_page_flip(ev.dy, tx.clock()) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        }))
        .on_drag_handler(island_main_drag());

    let dark = s.effective_dark();
    let effective_notch = s.is_effective_edge_notch();
    let clipped_content = el()
        .key("island-compact-clip")
        .w_full()
        .h_full()
        .clip_rounded(radius)
        .opacity(content_opacity)
        .motion(Spring::NONE)
        .child(content);

    if is_liquid_bridge_covering_main(s) {
        return base.child(clipped_content);
    }

    if effective_notch {
        return base
            .child(island_notch_background_styled(
                (w, h),
                radius,
                s.config.dock_mode.notch_edge_code(),
                s.config.style_mode,
                dark,
                s.reduce_transparency,
                s.glass_tinted,
                s.blur_percent,
                palette,
            ))
            .child(clipped_content);
    }

    island_surface_chrome_styled(
        base.child(clipped_content),
        s.config.style_mode,
        dark,
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        radius,
        palette,
    )
}

/// Builds the vertical stacked compact inner content (without outer shell chrome) for unified
/// crossfade composition in [`super::bridge_layer::nano_island_view`].
pub(crate) fn render_vertical_inner(
    s: &NanoIslandState,
    palette: &IslandPalette,
    w: f32,
    h: f32,
) -> El {
    let glyph_size = (w - 14.0).clamp(18.0, 26.0);
    if s.has_any_v2_module() || super::resident_bar::has_any_resident_slot(s) {
        super::resident_bar::render_vertical_resident_slots(s, h, palette)
    } else {
        let mut legacy = col()
            .key("island-vertical-stack")
            .w_full()
            .h_full()
            .py(10.0)
            .gap(10.0)
            .center()
            .child(compact_leading_glyph(s, palette, glyph_size));

        if let Some(media) = &s.media {
            legacy = legacy.child(render_waveform_bars(
                media.audio_levels,
                s.waveform_phase,
                media.playing,
                s.reduce_motion,
                18.0,
                palette.waveform_bar,
            ));
        }

        if s.config.show_network_speed
            && let Some(net) = &s.network
        {
            let compact_rate = if net.down_kbps >= 1024.0 {
                format!("{:.0}M", net.down_kbps / 1024.0)
            } else {
                format!("{:.0}K", net.down_kbps.max(0.0))
            };
            legacy = legacy.child(
                col()
                    .key("island-vertical-net")
                    .gap(2.0)
                    .center()
                    .child(
                        icon(&MacIcon::SPEED_ARROW_UP_DOWN, 12.0).color(palette.accent_network_down),
                    )
                    .child(
                        text(compact_rate)
                            .font(TextStyle::new(9.5, 620.0).features("'tnum' 1"))
                            .color(palette.text_secondary)
                            .motion(Spring::NONE),
                    ),
            );
        }

        legacy.child(
            el().key("island-vertical-expand-dot")
                .size(16.0, 3.0)
                .radius(1.5)
                .fill(palette.divider),
        )
    }
}

/// Renders the vertical stacked compact rail (`38..42 × 140..196 DIP`) for `LeftVertical` and
/// `RightVertical` dock modes.
pub fn render_vertical_capsule(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let radius = s.capsule_corner_radius_dip(rect);
    let reveal_opacity = ((s.edge_reveal.value() - 0.15) / 0.85).clamp(0.0, 1.0);
    let collapse_opacity = if s.reduce_motion {
        1.0
    } else {
        ((0.45 - s.expand_progress.value()) / 0.25).clamp(0.0, 1.0)
    };
    let content_opacity = reveal_opacity.min(collapse_opacity);
    let stack = render_vertical_inner(s, palette, w, h);

    let base = el()
        .key("island-primary-shell")
        .role("button")
        .label(copy.expand_island)
        .absolute(x, y)
        .size(w, h)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if inside {
                state.on_pointer_enter();
            } else if state.phase != super::state::IslandPhase::Expanded {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .on_pointer_move_local_handler(island_pointer_move(move |state, ev, tx| {
            if state.phase == super::state::IslandPhase::Compact {
                state.set_pet_pointer_local(ev.x, ev.y, w, h);
                tx.wake_after(std::time::Duration::ZERO);
            }
        }))
        .on_press(island_press(|state, tx| {
            state.toggle_expand();
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .on_wheel_handler(island_wheel(|state, ev, tx| {
            if state.handle_wheel_page_flip(ev.dy, tx.clock()) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        }))
        .on_drag_handler(island_main_drag());

    let dark = s.effective_dark();
    let effective_notch = s.is_effective_edge_notch();
    let clipped_stack = el()
        .key("island-vertical-clip")
        .w_full()
        .h_full()
        .clip_rounded(radius)
        .opacity(content_opacity)
        .motion(Spring::NONE)
        .child(stack);

    if is_liquid_bridge_covering_main(s) {
        return base.child(clipped_stack);
    }

    if effective_notch {
        return base
            .child(island_notch_background_styled(
                (w, h),
                radius,
                s.config.dock_mode.notch_edge_code(),
                s.config.style_mode,
                dark,
                s.reduce_transparency,
                s.glass_tinted,
                s.blur_percent,
                palette,
            ))
            .child(clipped_stack);
    }

    island_surface_chrome_styled(
        base.child(clipped_stack),
        s.config.style_mode,
        dark,
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        radius,
        palette,
    )
}

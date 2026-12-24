use std::collections::HashMap;
use std::sync::Arc;

use rune::{Align, Color, El, Icon, Pixels, Shadow, SurfaceFit, TextStyle, col, el, icon, row, text};

use crate::colors::{
    GlassMaterialVariant, accent_blue_for, fallback_monogram, fallback_tile_gradient,
    glass_surface_gradient, srgb_rgba,
};
use crate::i18n::UiLocale;
use crate::i18n::files::files_strings;
use crate::tokens::{
    WINDOW_FAN_ARC_CORNER_RADIUS_DIP, WINDOW_FAN_ARC_TITLE_FADE_DIP, WINDOW_FAN_CARD_GAP_DIP,
    WINDOW_FAN_CARD_MIN_WIDTH_DIP, WINDOW_FAN_CARD_WIDTH_DIP, WINDOW_FAN_MAX_CARDS,
    WINDOW_FAN_MAX_WIDTH_DIP, WINDOW_FAN_PADDING_DIP,
};

use super::model::{PopoverState, RgbaImage};
use super::window_fan_layout::{
    FanCardPose, WindowFanArcLayout, animated_card_pose, compute_window_fan_arc_layout,
};

/// Canonical action ID prefix emitted when a card inside [`PopoverContent::WindowFan`] is clicked
/// and no dedicated `on_window_fan_select` callback is installed (`"window_fan:select:<hwnd>:<0|1>"`).
pub const WINDOW_FAN_SELECT_PREFIX: &str = "window_fan:select:";

/// Canonical action ID prefix emitted when a card's Maximize button is clicked and no dedicated
/// `on_window_fan_maximize` callback is installed (`"window_fan:maximize:<hwnd>:<0|1>"`).
pub const WINDOW_FAN_MAXIMIZE_PREFIX: &str = "window_fan:maximize:";

/// Canonical action ID prefix emitted when a card's Close button is clicked and no dedicated
/// `on_window_fan_close` callback is installed (`"window_fan:close:<hwnd>"`).
pub const WINDOW_FAN_CLOSE_PREFIX: &str = "window_fan:close:";

/// Crisp thin-stroke square vector glyph for the thumbnail card top-right Maximize button.
const FAN_MAXIMIZE_ICON: Icon = Icon {
    name: "window-fan-maximize",
    view: 10.0,
    body: r#"<rect x="1.5" y="1.5" width="7.0" height="7.0" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
};

/// Crisp thin-stroke cross vector glyph for the thumbnail card top-right Close button.
const FAN_CLOSE_ICON: Icon = Icon {
    name: "window-fan-close",
    view: 10.0,
    body: r#"<path d="M1.8 1.8L8.2 8.2M8.2 1.8L1.8 8.2" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
};

/// Parsed window selection payload emitted by clicking a [`PopoverContent::WindowFan`] card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowFanSelectAction {
    pub hwnd: isize,
    pub is_minimized: bool,
}

/// Parses a canonical Window Fan action ID (`"window_fan:select:<hwnd>:<0|1>"` or
/// `"window_fan:select:<hwnd>"`) into a typed [`WindowFanSelectAction`].
pub fn parse_window_fan_action(action_id: &str) -> Option<WindowFanSelectAction> {
    let rest = action_id.strip_prefix(WINDOW_FAN_SELECT_PREFIX)?;
    if let Some((hwnd_str, min_str)) = rest.split_once(':') {
        let hwnd = hwnd_str.parse::<isize>().ok()?;
        let is_minimized = matches!(min_str, "1" | "true");
        Some(WindowFanSelectAction { hwnd, is_minimized })
    } else {
        let hwnd = rest.parse::<isize>().ok()?;
        Some(WindowFanSelectAction {
            hwnd,
            is_minimized: false,
        })
    }
}

/// Callback invoked with `(hwnd, is_minimized)` when a card inside [`PopoverContent::WindowFan`]
/// is clicked so `shell-app` activates visible windows or Genie-restores minimized windows.
pub type WindowFanSelectCallback = Arc<dyn Fn(isize, bool) + Send + Sync>;

/// Callback invoked with `(hwnd)` when a card's top-right Close button inside
/// [`PopoverContent::WindowFan`] is clicked.
pub type WindowFanCloseCallback = Arc<dyn Fn(isize) + Send + Sync>;

/// One preview card rendered inside a [`PopoverContent::WindowFan`] arc flyout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowFanCard {
    pub hwnd: isize,
    /// Compact, regular or large preview (0, 1, 2). Shared by all cards in a bubble.
    pub preview_size: u32,
    pub title: String,
    pub is_active: bool,
    pub is_minimized: bool,
    /// Optional clamped `height / width * 1000` aspect ratio measured from live window bounds.
    pub aspect_ratio_milli: Option<u16>,
    /// Optional downscaled window preview thumbnail (straight-alpha RGBA8).
    pub thumbnail: Option<RgbaImage>,
    /// Optional application icon bitmap shown centered when `thumbnail` is `None`.
    pub app_icon: Option<RgbaImage>,
}

impl WindowFanCard {
    /// Creates a new [`WindowFanCard`] without thumbnail/icon textures attached yet.
    pub fn new(hwnd: isize, title: impl Into<String>, is_active: bool, is_minimized: bool) -> Self {
        Self {
            hwnd,
            preview_size: 1,
            title: title.into(),
            is_active,
            is_minimized,
            aspect_ratio_milli: None,
            thumbnail: None,
            app_icon: None,
        }
    }

    /// Sets the locked card aspect ratio (`height / width`) so async thumbnails never jump layout.
    pub fn with_aspect_ratio(mut self, aspect_h_over_w: f32) -> Self {
        if aspect_h_over_w.is_finite() && aspect_h_over_w > 0.1 {
            let clamped = aspect_h_over_w.clamp(0.50, 0.78);
            self.aspect_ratio_milli = Some((clamped * 1000.0).round() as u16);
        }
        self
    }

    /// Attaches a downscaled straight-alpha RGBA8 window preview thumbnail.
    pub fn with_thumbnail(mut self, thumbnail: Option<RgbaImage>) -> Self {
        self.thumbnail = thumbnail;
        self
    }

    /// Attaches a straight-alpha RGBA8 application icon fallback used when window capture is unavailable.
    pub fn with_app_icon(mut self, app_icon: Option<RgbaImage>) -> Self {
        self.app_icon = app_icon;
        self
    }
}

/// Hit-test result for a card inside [`PopoverContent::WindowFan`] in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFanCardHit {
    pub index: usize,
    pub hwnd: isize,
    pub is_active: bool,
    pub is_minimized: bool,
    pub rect_dip: [f32; 4],
}

/// Legacy width helper retained for callers/tests querying compact strip width bounds.
#[inline]
pub fn compute_window_fan_card_width_dip(card_count: usize) -> f32 {
    let n = card_count.clamp(1, WINDOW_FAN_MAX_CARDS);
    let max_inner_w = WINDOW_FAN_MAX_WIDTH_DIP
        - WINDOW_FAN_PADDING_DIP * 2.0
        - (n.saturating_sub(1) as f32) * WINDOW_FAN_CARD_GAP_DIP;
    (max_inner_w / n as f32)
        .floor()
        .clamp(WINDOW_FAN_CARD_MIN_WIDTH_DIP, WINDOW_FAN_CARD_WIDTH_DIP)
}

pub(super) struct WindowFanRenderCtx<'a> {
    pub app_id: &'a str,
    pub app_name: &'a str,
    pub thumbs: &'a HashMap<isize, Pixels>,
    pub icons: &'a HashMap<isize, Pixels>,
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub open_t: f32,
    pub hovered_idx: Option<usize>,
    pub top_idx: Option<usize>,
    pub lifts: &'a [f32],
}

fn card_inner_surface(
    idx: usize,
    card: &WindowFanCard,
    pose: &FanCardPose,
    ctx: &WindowFanRenderCtx<'_>,
) -> El {
    let (bg_top, bg_bot) = glass_surface_gradient(GlassMaterialVariant::Regular, ctx.dark, true);
    let mut inner = el()
        .key(format!("window-fan-thumb-{idx}"))
        .w_full()
        .h_full()
        .radius(WINDOW_FAN_ARC_CORNER_RADIUS_DIP)
        .clip_rounded(WINDOW_FAN_ARC_CORNER_RADIUS_DIP);

    if let Some(thumb_px) = ctx.thumbs.get(&card.hwnd) {
        let img = el()
            .key(format!("window-fan-thumb-img-{idx}"))
            .w_full()
            .h_full()
            .pixels_fit(thumb_px, SurfaceFit::Fit)
            .surface_anchor(Align::Center, Align::Center);
        inner = inner.child(img);
    } else {
        inner = inner.gradient(bg_top, bg_bot);
        let fallback_icon = if let Some(icon_px) = ctx.icons.get(&card.hwnd) {
            el().key(format!("window-fan-fallback-icon-{idx}"))
                .size(44.0, 44.0)
                .pixels_fit(icon_px, SurfaceFit::Fit)
                .surface_anchor(Align::Center, Align::Center)
        } else {
            let (top, bottom) = fallback_tile_gradient(ctx.app_id);
            let letter = fallback_monogram(ctx.app_name, ctx.app_id);
            el().key(format!("window-fan-fallback-monogram-{idx}"))
                .size(44.0, 44.0)
                .center()
                .radius(10.0)
                .continuous_corners()
                .gradient(top, bottom)
                .border_gradient(1.0, Color::WHITE.alpha(0.24), Color::WHITE.alpha(0.06))
                .child(
                    text(letter)
                        .font(TextStyle::new(20.0, 680.0))
                        .color(Color::WHITE.alpha(0.95)),
                )
        };
        inner = inner.child(
            el().w_full()
                .h_full()
                .pb(18.0)
                .center()
                .opacity(if card.is_minimized { 0.72 } else { 0.96 })
                .child(fallback_icon),
        );
    }

    let strings = ctx.locale.strings();
    let title_label = if card.title.trim().is_empty() {
        strings.window_fan_untitled
    } else {
        card.title.as_str()
    };

    // Bottom dark gradient scrim + centered window title (MacDock fan style).
    let title_scrim = el()
        .key(format!("window-fan-scrim-{idx}"))
        .absolute(0.0, (pose.height - WINDOW_FAN_ARC_TITLE_FADE_DIP).max(0.0))
        .size(pose.width, WINDOW_FAN_ARC_TITLE_FADE_DIP)
        .gradient(Color::TRANSPARENT, Color::BLACK.alpha(0.78))
        .child(
            row()
                .w_full()
                .h_full()
                .px(10.0)
                .pt(14.0)
                .center()
                .child(
                    text(title_label)
                        .key(format!("window-fan-title-{idx}"))
                        .truncate()
                        .font(TextStyle::new(12.0, if card.is_active { 660.0 } else { 580.0 }))
                        .color(Color::WHITE.alpha(if card.is_minimized { 0.84 } else { 0.98 })),
                ),
        );
    inner = inner.child(title_scrim);

    if card.is_active && pose.width >= 96.0 {
        inner = inner.child(
            row()
                .key(format!("window-fan-badge-active-{idx}"))
                .absolute(6.0, 6.0)
                .w(37.0)
                .h(16.0)
                .center()
                .radius(8.0)
                .fill(accent_blue_for(ctx.dark).alpha(0.92))
                .child(
                    text(strings.window_fan_active)
                        .font(TextStyle::new(9.5, 660.0))
                        .color(Color::WHITE),
                ),
        );
    }

    let is_hovered = ctx.hovered_idx == Some(idx);
    inner = inner.child(card_top_right_controls(idx, card, pose, is_hovered, ctx));

    inner
}

fn card_top_right_controls(
    idx: usize,
    card: &WindowFanCard,
    pose: &FanCardPose,
    is_hovered: bool,
    ctx: &WindowFanRenderCtx<'_>,
) -> El {
    let fstrings = files_strings(ctx.locale);
    let hwnd = card.hwnd;
    let is_minimized = card.is_minimized;
    let btn_size = 20.0_f32;
    let gap = 4.0_f32;
    let group_w = btn_size * 2.0 + gap;
    let base_fill = if ctx.reduce_transparency {
        srgb_rgba(0x24, 0x26, 0x2E, 1.0)
    } else {
        Color::BLACK.alpha(0.58)
    };
    let rim = if ctx.reduce_transparency {
        Color::WHITE.alpha(0.32)
    } else {
        Color::WHITE.alpha(0.24)
    };
    let max_hover = accent_blue_for(ctx.dark).alpha(if ctx.reduce_transparency { 1.0 } else { 0.92 });
    let close_hover = if ctx.reduce_transparency {
        srgb_rgba(0xD6, 0x2E, 0x33, 1.0)
    } else {
        srgb_rgba(0xE0, 0x38, 0x3D, 0.94)
    };

    let max_btn = el()
        .key(format!("window-fan-btn-max-{idx}"))
        .role("button")
        .label(fstrings.win_maximize)
        .size(btn_size, btn_size)
        .center()
        .radius(btn_size * 0.5)
        .fill(base_fill)
        .border(1.0, rim)
        .hover(max_hover)
        .hit()
        .on_press(move |state: &mut PopoverState| {
            state.emit_window_fan_maximize(hwnd, is_minimized);
        })
        .child(icon(&FAN_MAXIMIZE_ICON, 9.0).color(Color::WHITE.alpha(0.95)));

    let close_btn = el()
        .key(format!("window-fan-btn-close-{idx}"))
        .role("button")
        .label(fstrings.win_close)
        .size(btn_size, btn_size)
        .center()
        .radius(btn_size * 0.5)
        .fill(base_fill)
        .border(1.0, rim)
        .hover(close_hover)
        .hit()
        .on_press(move |state: &mut PopoverState| {
            state.emit_window_fan_close(hwnd);
        })
        .child(icon(&FAN_CLOSE_ICON, 9.0).color(Color::WHITE.alpha(0.95)));

    row()
        .key(format!("window-fan-actions-{idx}"))
        .absolute((pose.width - group_w - 6.0).max(4.0), 6.0)
        .gap(gap)
        .opacity(if is_hovered { 1.0 } else { 0.88 })
        .child(max_btn)
        .child(close_btn)
}

fn render_arc_fan_card(
    s: &PopoverState,
    idx: usize,
    total_cards: usize,
    card: &WindowFanCard,
    layout: &WindowFanArcLayout,
    ctx: &WindowFanRenderCtx<'_>,
) -> El {
    let lift = ctx.lifts.get(idx).copied().unwrap_or(0.0);
    let (pose, alpha) = animated_card_pose(layout, idx, ctx.open_t, lift);
    let left = pose.center_x - pose.width * 0.5;
    let top = pose.center_y - pose.height;
    let is_hovered = ctx.hovered_idx == Some(idx);
    let is_top = ctx.top_idx == Some(idx);

    let strings = ctx.locale.strings();
    let title_label = if card.title.trim().is_empty() {
        strings.window_fan_untitled
    } else {
        card.title.as_str()
    };

    let (border_w, border_color) = if is_hovered {
        (1.5, accent_blue_for(ctx.dark).alpha(0.96))
    } else if card.is_active {
        (1.25, accent_blue_for(ctx.dark).alpha(0.76))
    } else if ctx.reduce_transparency {
        (
            1.25,
            if ctx.dark {
                Color::WHITE.alpha(0.32)
            } else {
                Color::BLACK.alpha(0.28)
            },
        )
    } else if ctx.dark {
        (1.0, Color::WHITE.alpha(0.20))
    } else {
        (1.0, Color::BLACK.alpha(0.14))
    };

    let theme_shadow = if ctx.dark { 1.0 } else { 0.72 };
    let shadow_lift = if is_hovered { lift.max(0.85) } else { lift };
    let amb_y = 5.0 + 4.0 * shadow_lift;
    let amb_blur = 8.0 + 4.0 * shadow_lift;
    let amb_alpha = (0.28 + 0.14 * shadow_lift) * theme_shadow;
    let con_alpha = (0.14 + 0.06 * shadow_lift) * theme_shadow;

    let hwnd = card.hwnd;
    let is_minimized = card.is_minimized;
    let z_order = if is_top {
        (total_cards + 10) as i16
    } else {
        idx as i16
    };

    let mut card_el = col()
        .key(format!("window-fan-card-{idx}"))
        .absolute(left, top)
        .size(pose.width, pose.height)
        .origin(0.5, 1.0);
    if let Some(live) = s.window_fan_runtime().and_then(|rt| rt.live.get(idx)) {
        live.rect.snap([left, top, pose.width, pose.height]);
        live.rotation.snap(pose.angle_deg.to_radians());
        live.scale.snap(pose.scale);
        live.opacity.snap(alpha);
        card_el = card_el
            .live_rect(&live.rect)
            .live_rotation(&live.rotation)
            .live_scale(&live.scale)
            .live_opacity(&live.opacity);
    } else {
        card_el = card_el
            .rotate(pose.angle_deg.to_radians())
            .scale(pose.scale)
            .opacity(alpha);
    }
    card_el
        .role("button")
        .label(title_label.to_string())
        .paint_order(z_order)
        .radius(WINDOW_FAN_ARC_CORNER_RADIUS_DIP)
        .continuous_corners()
        .border(border_w, border_color)
        .box_shadow(Shadow::core_animation(
            0.0,
            amb_y,
            amb_blur,
            Color::BLACK.alpha(amb_alpha),
        ))
        .box_shadow(Shadow::core_animation(
            0.0,
            1.5,
            2.5,
            Color::BLACK.alpha(con_alpha),
        ))
        .hit()
        .on_press(move |state: &mut PopoverState| {
            state.emit_window_fan_select(hwnd, is_minimized);
        })
        .child(card_inner_surface(idx, card, &pose, ctx))
}

pub(super) fn window_fan_body(
    s: &PopoverState,
    app_id: &str,
    app_name: &str,
    windows: &[WindowFanCard],
    locale: UiLocale,
    dark: bool,
) -> El {
    let visible = &windows[..windows.len().min(WINDOW_FAN_MAX_CARDS)];
    let layout = compute_window_fan_arc_layout(visible);
    let empty_thumbs = HashMap::new();
    let empty_icons = HashMap::new();
    let (thumbs, icons, open_t, hovered_idx, top_idx) = match s.window_fan_runtime() {
        Some(rt) => (&rt.thumbs, &rt.icons, rt.open.pos, rt.hovered, rt.top),
        None => (&empty_thumbs, &empty_icons, 1.0, None, None),
    };
    let lifts = s.window_fan_lifts_pos();
    let ctx = WindowFanRenderCtx {
        app_id,
        app_name,
        thumbs,
        icons,
        locale,
        dark,
        reduce_transparency: s.reduce_transparency,
        open_t,
        hovered_idx,
        top_idx,
        lifts: &lifts,
    };

    let mut stage = el()
        .key("popover-window-fan")
        .size(layout.stage_w, layout.stage_h)
        .on_pointer_move_local(|state: &mut PopoverState, ev, tx| {
            if !state.update_window_fan_pointer(ev.x, ev.y, Some(tx)) {
                tx.live_only();
            }
        })
        .on_hover_change(|state: &mut PopoverState, inside, tx| {
            if inside || !state.clear_window_fan_hover(Some(tx)) {
                tx.live_only();
            }
        });

    for (idx, card) in visible.iter().enumerate() {
        stage = stage.child(render_arc_fan_card(
            s,
            idx,
            visible.len(),
            card,
            &layout,
            &ctx,
        ));
    }
    stage
}

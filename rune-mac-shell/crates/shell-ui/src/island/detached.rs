//! Standalone detached floating NanoIsland module state and declarative view.

use std::fmt;
use std::sync::Arc;

use macos_kit::icons::MacIcon;
use rune::{Cx, Drag, El, Phase, Spring, TextStyle, col, el, icon, row, spacer, text};
use shell_widget_ir::{CallbackToken, WidgetBackground, WidgetRenderMode, WidgetTree};

use crate::colors::{island_palette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::motion::SPRING_ISLAND_DETACH;
use crate::widget_renderer::{render_widget_tree_localized, resolve_widget_palette};

use super::capsule::island_surface_chrome;
use super::copy::island_copy;
use super::expanded::stable_widget_instance_id;
use super::state::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, IslandMediaActivity, IslandNetworkActivity,
    IslandStyleMode, format_network_rate,
};

pub type DetachedMergeCallback = Arc<dyn Fn(String) + Send + Sync>;
pub type DetachedPinCallback = Arc<dyn Fn(String, bool) + Send + Sync>;
pub type DetachedDragCallback = Arc<dyn Fn(String, [f32; 2]) + Send + Sync>;
pub type DetachedWidgetActionCallback = Arc<dyn Fn(CallbackToken) + Send + Sync>;

/// Host callback bindings for a detached floating NanoIsland window.
#[derive(Clone, Default)]
pub struct DetachedIslandCallbacks {
    pub on_merge_back: Option<DetachedMergeCallback>,
    pub on_toggle_pin: Option<DetachedPinCallback>,
    pub on_drag_delta: Option<DetachedDragCallback>,
    pub on_widget_action: Option<DetachedWidgetActionCallback>,
}

impl fmt::Debug for DetachedIslandCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DetachedIslandCallbacks")
            .field("on_merge_back", &self.on_merge_back.is_some())
            .field("on_toggle_pin", &self.on_toggle_pin.is_some())
            .field("on_drag_delta", &self.on_drag_delta.is_some())
            .field("on_widget_action", &self.on_widget_action.is_some())
            .finish()
    }
}

/// Complete declarative state for one standalone detached floating island module.
#[derive(Clone, Debug)]
pub struct DetachedIslandState {
    pub widget_id: String,
    pub title: String,
    pub summary: String,
    pub accent_rgb: [u8; 3],
    pub style_mode: IslandStyleMode,
    pub locale: UiLocale,
    pub dark_mode: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub pinned: bool,
    pub hovered: bool,
    pub merging_proximity: bool,
    pub scale_percent: u32,
    pub tree: Option<WidgetTree>,
    pub media_fallback: Option<IslandMediaActivity>,
    pub network_fallback: Option<IslandNetworkActivity>,
    pub callbacks: DetachedIslandCallbacks,
}

impl DetachedIslandState {
    /// Creates a standalone detached floating module state.
    pub fn new(widget_id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            widget_id: widget_id.into(),
            title: title.into(),
            summary: String::new(),
            accent_rgb: [10, 132, 255],
            style_mode: IslandStyleMode::LiquidGlass,
            locale: UiLocale::ZhCn,
            dark_mode: true,
            reduce_transparency: false,
            reduce_motion: false,
            pinned: false,
            hovered: false,
            merging_proximity: false,
            scale_percent: 100,
            tree: None,
            media_fallback: None,
            network_fallback: None,
            callbacks: DetachedIslandCallbacks::default(),
        }
    }

    /// Computes scaled `(width, height)` in DIP for this detached floating island.
    #[inline]
    pub fn size_dip(&self) -> (f32, f32) {
        let scale = self.scale_percent.clamp(80, 140) as f32 / 100.0;
        (ISLAND_DETACHED_W_DIP * scale, ISLAND_DETACHED_H_DIP * scale)
    }
}

fn render_detached_header(s: &DetachedIslandState) -> El {
    let copy = island_copy(s.locale);
    let palette = island_palette(s.dark_mode, s.style_mode.is_obsidian(), s.reduce_transparency);
    let accent = island_rgb_color(s.accent_rgb, 0.95);

    let drag_handle = row()
        .key("detached-drag-handle")
        .role("button")
        .label(copy.drag_module)
        .gap(5.0)
        .center_y()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .hit()
        .on_drag(|state: &mut DetachedIslandState, d: &mut Drag, _| {
            if d.phase == Phase::Move
                && let Some(cb) = &state.callbacks.on_drag_delta
            {
                cb(state.widget_id.clone(), [d.dx, d.dy]);
            }
        })
        .child(el().size(6.0, 6.0).radius(3.0).fill(accent))
        .child(
            text(s.title.clone())
                .font(TextStyle::new(11.0, 620.0))
                .color(palette.text_primary)
                .truncate()
                .motion(Spring::NONE),
        );

    let pin_btn = el()
        .key("detached-pin-btn")
        .role("button")
        .label(if s.pinned {
            copy.unpin_module
        } else {
            copy.pin_module
        })
        .size(20.0, 20.0)
        .radius(10.0)
        .fill(if s.pinned {
            palette.accent_hud.alpha(0.24)
        } else {
            palette.pill_button_bg
        })
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(|state: &mut DetachedIslandState| {
            state.pinned = !state.pinned;
            if let Some(cb) = &state.callbacks.on_toggle_pin {
                cb(state.widget_id.clone(), state.pinned);
            }
        })
        .child(icon(&MacIcon::PIN, 11.0).color(if s.pinned {
            palette.accent_hud
        } else {
            palette.text_secondary
        }));

    let merge_btn = el()
        .key("detached-merge-btn")
        .role("button")
        .label(copy.merge_back)
        .size(20.0, 20.0)
        .radius(10.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(|state: &mut DetachedIslandState| {
            if let Some(cb) = &state.callbacks.on_merge_back {
                cb(state.widget_id.clone());
            }
        })
        .child(icon(&MacIcon::MERGE_BACK, 11.0).color(palette.text_primary));

    row()
        .key("detached-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(drag_handle)
        .child(pin_btn)
        .child(merge_btn)
}

fn render_detached_body(s: &DetachedIslandState) -> El {
    let copy = island_copy(s.locale);
    let palette = island_palette(s.dark_mode, s.style_mode.is_obsidian(), s.reduce_transparency);

    if let Some(tree) = &s.tree {
        let dark_effective = s.dark_mode || s.style_mode.is_obsidian();
        let widget_palette = resolve_widget_palette(
            &WidgetBackground::SystemGlass,
            WidgetRenderMode::FullColor,
            dark_effective,
            s.reduce_transparency,
            s.hovered,
            false,
        );
        return el()
            .key(format!("detached-widget-tree-{}", s.widget_id))
            .w_full()
            .grow(1.0)
            .child(render_widget_tree_localized(
                stable_widget_instance_id(&s.widget_id),
                tree,
                &widget_palette,
                dark_effective,
                s.locale,
                s.callbacks.on_widget_action.clone(),
            ));
    }

    if let Some(media) = &s.media_fallback {
        let primary = if media.title.trim().is_empty() {
            copy.now_playing
        } else {
            media.title.as_str()
        };
        let secondary = if !media.lyric_line.trim().is_empty() {
            media.lyric_line.as_str()
        } else {
            media.artist.as_str()
        };
        return col()
            .key("detached-media-fallback")
            .w_full()
            .grow(1.0)
            .gap(2.0)
            .child(
                text(primary)
                    .font(TextStyle::new(12.0, 620.0))
                    .color(palette.text_primary)
                    .truncate(),
            )
            .child(
                text(secondary)
                    .font(TextStyle::new(10.5, 480.0))
                    .color(palette.text_secondary)
                    .truncate(),
            );
    }

    if let Some(net) = &s.network_fallback {
        return row()
            .key("detached-network-fallback")
            .w_full()
            .grow(1.0)
            .gap(8.0)
            .center_y()
            .child(
                text(format_network_rate(net.down_kbps))
                    .font(TextStyle::new(12.0, 640.0).features("'tnum' 1"))
                    .color(palette.accent_network_down),
            )
            .child(spacer())
            .child(
                text(format_network_rate(net.up_kbps))
                    .font(TextStyle::new(11.0, 560.0).features("'tnum' 1"))
                    .color(palette.accent_network_up),
            );
    }

    let fallback = if s.summary.trim().is_empty() {
        copy.empty_idle
    } else {
        s.summary.as_str()
    };
    text(fallback)
        .key("detached-summary-fallback")
        .font(TextStyle::new(11.5, 500.0))
        .color(palette.text_secondary)
        .truncate()
}

/// Declarative Rune view for a standalone detached floating NanoIsland module.
pub fn detached_island_view(s: &DetachedIslandState) -> El {
    let palette = island_palette(s.dark_mode, s.style_mode.is_obsidian(), s.reduce_transparency);
    let (w, h) = s.size_dip();

    let inner = col()
        .key(format!("detached-island-content-{}", s.widget_id))
        .w_full()
        .h_full()
        .padding(10.0)
        .gap(6.0)
        .child(render_detached_header(s))
        .child(render_detached_body(s));

    let base = el()
        .key(format!("detached-island-{}", s.widget_id))
        .size(w, h)
        .motion(if s.reduce_motion {
            Spring::NONE
        } else {
            SPRING_ISLAND_DETACH
        })
        .hit()
        .on_hover_change(|state: &mut DetachedIslandState, inside: bool, _| {
            state.hovered = inside;
        })
        .child(inner);

    island_surface_chrome(
        base,
        s.style_mode,
        s.dark_mode,
        s.reduce_transparency,
        20.0,
        &palette,
    )
}

/// Rune window entry adapter matching `fn(&DetachedIslandState, &mut Cx<DetachedIslandState>) -> El`.
pub fn detached_island_window_view(
    s: &DetachedIslandState,
    _cx: &mut Cx<DetachedIslandState>,
) -> El {
    detached_island_view(s)
}

//! Standalone detached floating NanoIsland module state and declarative view.

use std::fmt;
use std::sync::Arc;

use macos_kit::icons::MacIcon;
use rune::{Cx, Drag, El, Phase, Spring, TextStyle, Transition, col, el, icon, row, spacer, text};
use shell_widget_ir::{CallbackToken, WidgetRenderMode, WidgetTree};

use crate::colors::{island_palette_for_style_tinted, island_rgb_color};
use crate::i18n::UiLocale;
use crate::motion::SPRING_ISLAND_DETACH;
use crate::widget_renderer::{render_widget_tree_localized, resolve_widget_palette};

use super::capsule::{island_surface_chrome_with_blur, widget_background_for_island_style};
use super::copy::island_copy;
use super::expanded::stable_widget_instance_id;
pub use super::model::{ISLAND_DETACHED_RADIUS_DIP, ISLAND_DETACHED_SHADOW_PAD_DIP};
use super::state::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, IslandDragPhase, IslandMediaActivity,
    IslandNetworkActivity, IslandStyleMode, format_network_rate,
};

pub type DetachedMergeCallback = Arc<dyn Fn(String) + Send + Sync>;
pub type DetachedPinCallback = Arc<dyn Fn(String, bool) + Send + Sync>;
pub type DetachedDragCallback = Arc<dyn Fn(String, [f32; 2]) + Send + Sync>;
pub type DetachedDragPhaseCallback = Arc<dyn Fn(String, IslandDragPhase, [f32; 2]) + Send + Sync>;
pub type DetachedWidgetActionCallback = Arc<dyn Fn(CallbackToken) + Send + Sync>;

/// Host callback bindings for a detached floating NanoIsland window.
#[derive(Clone, Default)]
pub struct DetachedIslandCallbacks {
    pub on_merge_back: Option<DetachedMergeCallback>,
    pub on_toggle_pin: Option<DetachedPinCallback>,
    pub on_drag_delta: Option<DetachedDragCallback>,
    pub on_drag_phase: Option<DetachedDragPhaseCallback>,
    pub on_widget_action: Option<DetachedWidgetActionCallback>,
}

impl fmt::Debug for DetachedIslandCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DetachedIslandCallbacks")
            .field("on_merge_back", &self.on_merge_back.is_some())
            .field("on_toggle_pin", &self.on_toggle_pin.is_some())
            .field("on_drag_delta", &self.on_drag_delta.is_some())
            .field("on_drag_phase", &self.on_drag_phase.is_some())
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
    /// When `true`, the main island's unified GPU Liquid Bridge canvas is actively rendering this
    /// pill; the standalone window stays alive (preserving Win32 mouse capture) with zero visible
    /// chrome until the drag either merges or pulls apart past `80 DIP`.
    pub hidden_for_bridge: bool,
    pub scale_percent: u32,
    pub blur_percent: u32,
    pub instance_id: Option<u64>,
    pub album_accent_rgb: Option<[u8; 3]>,
    pub hub_summary: Option<String>,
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
            hidden_for_bridge: false,
            scale_percent: 100,
            blur_percent: 100,
            instance_id: None,
            album_accent_rgb: None,
            hub_summary: None,
            tree: None,
            media_fallback: None,
            network_fallback: None,
            callbacks: DetachedIslandCallbacks::default(),
        }
    }

    /// Computes scaled inner card `(width, height)` in DIP for this detached floating island.
    #[inline]
    pub fn size_dip(&self) -> (f32, f32) {
        let scale = self.scale_percent.clamp(80, 140) as f32 / 100.0;
        (ISLAND_DETACHED_W_DIP * scale, ISLAND_DETACHED_H_DIP * scale)
    }

    /// Computes outer transparent window canvas `(width, height)` in DIP including
    /// [`ISLAND_DETACHED_SHADOW_PAD_DIP`] on all four sides so elevation shadows never clip.
    #[inline]
    pub fn window_size_dip(&self) -> (f32, f32) {
        let (w, h) = self.size_dip();
        let pad = ISLAND_DETACHED_SHADOW_PAD_DIP;
        (w + pad * 2.0, h + pad * 2.0)
    }
}

fn dispatch_detached_drag(state: &mut DetachedIslandState, d: &mut Drag, tx: &mut rune::Tx) {
    match d.phase {
        Phase::Down => {
            d.data = 0.0;
        }
        Phase::Move => {
            if d.data <= 0.5 && d.dx.hypot(d.dy) >= 4.0 {
                d.data = 1.0;
                if let Some(cb) = &state.callbacks.on_drag_phase {
                    cb(state.widget_id.clone(), IslandDragPhase::Down, [0.0, 0.0]);
                    cb(
                        state.widget_id.clone(),
                        IslandDragPhase::Move,
                        [d.dx, d.dy],
                    );
                } else if let Some(cb) = &state.callbacks.on_drag_delta {
                    cb(state.widget_id.clone(), [d.dx, d.dy]);
                }
                tx.wake_after(std::time::Duration::ZERO);
            } else if d.data > 0.5 {
                if let Some(cb) = &state.callbacks.on_drag_phase {
                    cb(
                        state.widget_id.clone(),
                        IslandDragPhase::Move,
                        [d.dx, d.dy],
                    );
                } else if let Some(cb) = &state.callbacks.on_drag_delta {
                    cb(state.widget_id.clone(), [d.dx, d.dy]);
                }
                tx.wake_after(std::time::Duration::ZERO);
            }
        }
        Phase::Up => {
            if d.data > 0.5
                && let Some(cb) = &state.callbacks.on_drag_phase
            {
                let phase = if d.cancelled() {
                    IslandDragPhase::Cancel
                } else {
                    IslandDragPhase::Up
                };
                cb(state.widget_id.clone(), phase, [d.dx, d.dy]);
                tx.wake_after(std::time::Duration::ZERO);
            }
            d.data = 0.0;
        }
    }
}

fn render_detached_header(s: &DetachedIslandState) -> El {
    let copy = island_copy(s.locale);
    let palette = island_palette_for_style_tinted(
        s.dark_mode,
        s.style_mode,
        s.reduce_transparency,
        s.album_accent_rgb,
    );
    let accent = island_rgb_color(s.accent_rgb, 0.95);

    let drag_handle = row()
        .key("detached-drag-handle")
        .role("heading")
        .label(copy.drag_module)
        .gap(5.0)
        .center_y()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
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
    let palette = island_palette_for_style_tinted(
        s.dark_mode,
        s.style_mode,
        s.reduce_transparency,
        s.album_accent_rgb,
    );

    if let Some(tree) = &s.tree {
        let (widget_bg, surface_dark) =
            widget_background_for_island_style(s.style_mode, s.dark_mode);
        let widget_palette = resolve_widget_palette(
            &widget_bg,
            WidgetRenderMode::FullColor,
            surface_dark,
            s.reduce_transparency,
            s.hovered,
            false,
        );
        let inst_id = s
            .instance_id
            .unwrap_or_else(|| stable_widget_instance_id(&s.widget_id));
        return el()
            .key(format!("detached-widget-tree-{}", s.widget_id))
            .w_full()
            .grow(1.0)
            .child(render_widget_tree_localized(
                inst_id,
                tree,
                &widget_palette,
                surface_dark,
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

    if let Some(hub_text) = s
        .hub_summary
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return text(hub_text)
            .key("detached-hub-summary")
            .font(TextStyle::new(11.5, 540.0))
            .color(palette.text_primary)
            .truncate()
            .motion(Spring::NONE);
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
///
/// Always preserves the exact same root canvas & card DOM tree across `hidden_for_bridge` toggles
/// (using `.opacity(0.0)` instead of swapping elements) so active Rune `.on_drag` capture never
/// breaks when crossing the Liquid Bridge merge threshold.
pub fn detached_island_view(s: &DetachedIslandState) -> El {
    let (w, h) = s.size_dip();
    let (win_w, win_h) = s.window_size_dip();
    let pad = ISLAND_DETACHED_SHADOW_PAD_DIP;
    let palette = island_palette_for_style_tinted(
        s.dark_mode,
        s.style_mode,
        s.reduce_transparency,
        s.album_accent_rgb,
    );

    let inner = col()
        .key(format!("detached-island-content-{}", s.widget_id))
        .w_full()
        .h_full()
        .padding(10.0)
        .gap(6.0)
        .child(render_detached_header(s))
        .child(render_detached_body(s));

    let card_base = el()
        .key(format!("detached-island-card-{}", s.widget_id))
        .absolute(pad, pad)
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
        .on_drag(dispatch_detached_drag)
        .child(inner);

    let card = island_surface_chrome_with_blur(
        card_base,
        s.style_mode,
        s.dark_mode,
        s.reduce_transparency,
        Some(s.blur_percent),
        ISLAND_DETACHED_RADIUS_DIP,
        &palette,
    )
    .opacity(if s.hidden_for_bridge { 0.0 } else { 1.0 })
    .transition(Transition::none());

    el().key(format!("detached-island-{}", s.widget_id))
        .size(win_w, win_h)
        .motion(Spring::NONE)
        .child(card)
}

/// Rune window entry adapter matching `fn(&DetachedIslandState, &mut Cx<DetachedIslandState>) -> El`.
pub fn detached_island_window_view(
    s: &DetachedIslandState,
    _cx: &mut Cx<DetachedIslandState>,
) -> El {
    detached_island_view(s)
}

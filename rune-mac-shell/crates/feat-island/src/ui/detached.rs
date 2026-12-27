//! Standalone detached floating NanoIsland module state and declarative view.

use std::fmt;
use std::sync::Arc;

use macos_kit::icons::MacIcon;
use rune::{Cx, Drag, El, Key, KeyEvent, Phase, Spring, TextStyle, Transition, col, el, icon, row, text};
use shell_widget_ir::{CallbackToken, WidgetRenderMode, WidgetTree};

use shell_ui::colors::{island_palette_for_style_tinted, island_rgb_color};
use nano_i18n::UiLocale;
use shell_ui::widget_renderer::{render_widget_tree_localized, resolve_widget_palette};

use super::capsule::widget_background_for_island_style;
use super::copy::island_copy;
use super::expanded::{builtin_page_accent, render_page_body, stable_widget_instance_id};
pub use super::model::{ISLAND_DETACHED_RADIUS_DIP, ISLAND_DETACHED_SHADOW_PAD_DIP};
use super::state::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_AI_AGENTS,
    ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DAILY,
    ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    ISLAND_PAGE_SHELF, ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS, IslandDragPhase,
    IslandHubActionCallback, IslandMediaActivity, IslandNetworkActivity, IslandSimpleCallback,
    IslandStyleMode, NanoIslandConfig, NanoIslandState, NanoIslandV2Config,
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
    pub on_hub_action: Option<IslandHubActionCallback>,
    pub on_media_prev: Option<IslandSimpleCallback>,
    pub on_media_play_pause: Option<IslandSimpleCallback>,
    pub on_media_next: Option<IslandSimpleCallback>,
}

impl fmt::Debug for DetachedIslandCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DetachedIslandCallbacks")
            .field("on_merge_back", &self.on_merge_back.is_some())
            .field("on_toggle_pin", &self.on_toggle_pin.is_some())
            .field("on_drag_delta", &self.on_drag_delta.is_some())
            .field("on_drag_phase", &self.on_drag_phase.is_some())
            .field("on_widget_action", &self.on_widget_action.is_some())
            .field("on_hub_action", &self.on_hub_action.is_some())
            .field("on_media_prev", &self.on_media_prev.is_some())
            .field("on_media_play_pause", &self.on_media_play_pause.is_some())
            .field("on_media_next", &self.on_media_next.is_some())
            .finish()
    }
}

/// Complete declarative state for one standalone detached floating island full card (`460×268`).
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
    /// card; the standalone window stays alive (preserving Win32 mouse capture) with zero visible
    /// chrome until the drag either merges or pulls apart past `80 DIP`.
    pub hidden_for_bridge: bool,
    pub scale_percent: u32,
    pub blur_percent: u32,
    pub glass_tinted: bool,
    pub low_cost_igpu: bool,
    pub instance_id: Option<u64>,
    pub album_accent_rgb: Option<[u8; 3]>,
    pub hub_summary: Option<String>,
    pub hub: shell_island_core::IslandHubSnapshot,
    pub show_lyrics_panel: bool,
    pub media_volume_open: bool,
    pub media_lyric_font_size: u32,
    pub media_lyric_offset_ms: i32,
    pub todo_draft: rune::TextEdit,
    pub calendar_draft: rune::TextEdit,
    pub selected_ai_account_id: Option<String>,
    pub show_media_lyrics: bool,
    pub show_network_speed: bool,
    pub tree: Option<WidgetTree>,
    pub media_fallback: Option<IslandMediaActivity>,
    pub network_fallback: Option<IslandNetworkActivity>,
    pub callbacks: DetachedIslandCallbacks,
}

impl DetachedIslandState {
    /// Creates a standalone detached floating full-card module state.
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
            blur_percent: shell_ui::surface_material::DEFAULT_SURFACE_BLUR_PERCENT,
            glass_tinted: true,
            low_cost_igpu: false,
            instance_id: None,
            album_accent_rgb: None,
            hub_summary: None,
            hub: shell_island_core::IslandHubSnapshot::default(),
            show_lyrics_panel: false,
            media_volume_open: false,
            media_lyric_font_size: 12,
            media_lyric_offset_ms: 0,
            todo_draft: rune::TextEdit::default(),
            calendar_draft: rune::TextEdit::default(),
            selected_ai_account_id: None,
            show_media_lyrics: true,
            show_network_speed: true,
            tree: None,
            media_fallback: None,
            network_fallback: None,
            callbacks: DetachedIslandCallbacks::default(),
        }
    }

    /// Returns `true` when any embedded text input inside this detached card holds keyboard focus.
    #[inline]
    pub fn has_focused_text_input(&self) -> bool {
        self.todo_draft.focused || self.calendar_draft.focused
    }

    /// Blurs all embedded text inputs inside this detached card so Win32 `WS_EX_NOACTIVATE`
    /// can be restored cleanly.
    #[inline]
    pub fn clear_text_input_focus(&mut self) {
        self.todo_draft.focused = false;
        self.calendar_draft.focused = false;
    }

    /// Dispatches a modular v2 action locally (optimistic subtab/filter feedback) and forwards
    /// it to the host `ModuleHub` via `callbacks.on_hub_action`.
    pub fn dispatch_hub_action(&mut self, action: shell_island_core::IslandAction) {
        use shell_island_core::{
            AiAction, DailyAction, IslandAction, MailAction, SenseAction, ShelfAction,
        };
        match &action {
            IslandAction::MediaToggleLyricsPanel => {
                self.show_lyrics_panel = !self.show_lyrics_panel;
            }
            IslandAction::MediaAdjustLyricOffsetMs(delta) => {
                self.media_lyric_offset_ms = (self.media_lyric_offset_ms + *delta).clamp(-3000, 3000);
            }
            IslandAction::MediaSeekBps(bps) => {
                if let Some(m) = &mut self.media_fallback {
                    let frac = (f32::from((*bps).min(10_000)) / 10_000.0).clamp(0.0, 1.0);
                    m.progress_01 = frac;
                    if m.duration_secs > 0 {
                        m.elapsed_secs = (m.duration_secs as f32 * frac).round() as u32;
                    }
                }
            }
            IslandAction::MediaSetVolumePercent(pct) => {
                if let Some(m) = &mut self.media_fallback {
                    m.volume_01 = (f32::from((*pct).min(100)) / 100.0).clamp(0.0, 1.0);
                    m.muted = false;
                }
            }
            IslandAction::MediaToggleMute => {
                if let Some(m) = &mut self.media_fallback {
                    m.muted = !m.muted;
                }
            }
            IslandAction::Shelf(ShelfAction::SwitchTab(tab)) => self.hub.shelf.active_tab = *tab,
            IslandAction::Mail(MailAction::SetFilter(f)) => self.hub.mail.filter = *f,
            IslandAction::Daily(DailyAction::SetSubTab(tab)) => {
                self.hub.daily.active_subtab = *tab;
                self.clear_text_input_focus();
            }
            IslandAction::Daily(DailyAction::SetCalendarViewMode(mode)) => {
                let next_mode = (*mode).min(1);
                self.hub.daily.calendar_view_mode = next_mode;
                if next_mode == 0 {
                    self.calendar_draft.focused = false;
                }
            }
            IslandAction::Daily(DailyAction::SelectDate { year, month, day }) => {
                self.hub.daily.selected_year = *year;
                self.hub.daily.selected_month = *month;
                self.hub.daily.selected_day = *day;
                self.hub.daily.calendar_view_mode = 1;
            }
            IslandAction::Daily(DailyAction::SetTodoSortMode(mode)) => {
                self.hub.daily.todo_sort_mode = (*mode).min(1);
            }
            IslandAction::Daily(DailyAction::SelectHealthKind(kind)) => {
                self.hub.daily.health_kind = *kind;
            }
            IslandAction::Ai(AiAction::SetSubTab(tab)) => self.hub.ai.active_subtab = *tab,
            IslandAction::Sense(SenseAction::SetPerfSubTab(tab)) => {
                self.hub.perf.active_subtab = *tab;
            }
            IslandAction::Sense(SenseAction::SetDevicesSubTab(tab)) => {
                self.hub.devices.active_subtab = (*tab).min(1);
            }
            IslandAction::Sense(SenseAction::SetMessagesSubTab(tab)) => {
                self.hub.devices.messages_subtab = (*tab).min(1);
            }
            IslandAction::DismissAlert(id)
                if self.hub.active_alert.as_ref().is_some_and(|a| a.id == *id) =>
            {
                self.hub.active_alert = None;
            }
            _ => {}
        }
        if let Some(cb) = &self.callbacks.on_hub_action {
            cb(action);
        }
    }

    /// Computes inner full-card `(width, height)` in DIP (`460×268`, scale locked to `1.0`).
    #[inline]
    pub fn size_dip(&self) -> (f32, f32) {
        (ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP)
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
    let accent = builtin_page_accent(&s.widget_id, &palette)
        .unwrap_or_else(|| island_rgb_color(s.accent_rgb, 0.95));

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
                .font(TextStyle::new(11.5, 650.0))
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
        .size(22.0, 22.0)
        .radius(11.0)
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
        .child(icon(&MacIcon::PIN, 11.5).color(if s.pinned {
            palette.accent_hud
        } else {
            palette.text_secondary
        }));

    let merge_btn = el()
        .key("detached-merge-btn")
        .role("button")
        .label(copy.merge_back)
        .size(22.0, 22.0)
        .radius(11.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(|state: &mut DetachedIslandState| {
            if let Some(cb) = &state.callbacks.on_merge_back {
                cb(state.widget_id.clone());
            }
        })
        .child(icon(&MacIcon::MERGE_BACK, 11.5).color(palette.text_primary));

    row()
        .key("detached-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(drag_handle)
        .child(pin_btn)
        .child(merge_btn)
}

#[inline]
fn is_builtin_page_id(widget_id: &str) -> bool {
    matches!(
        widget_id,
        ISLAND_PAGE_MEDIA
            | "media"
            | ISLAND_PAGE_CALENDAR
            | ISLAND_PAGE_TODOS
            | ISLAND_PAGE_HEALTH
            | ISLAND_PAGE_SHELF
            | ISLAND_PAGE_CLIPBOARD
            | ISLAND_PAGE_MAIL
            | ISLAND_PAGE_AI_QUOTA
            | ISLAND_PAGE_AI_AGENTS
            | ISLAND_PAGE_PERFORMANCE
            | ISLAND_PAGE_DEVICES
            | ISLAND_PAGE_NETWORK
            | "network"
            | ISLAND_PAGE_MESSAGES
            | ISLAND_PAGE_PRIVACY
            | ISLAND_PAGE_SHELF_CLIP
            | ISLAND_PAGE_DAILY
            | ISLAND_PAGE_AI
    )
}

fn build_detached_card_adapter(s: &DetachedIslandState) -> NanoIslandState {
    let mut view = NanoIslandState::new(NanoIslandConfig {
        style_mode: s.style_mode,
        show_media_lyrics: s.show_media_lyrics,
        show_network_speed: s.show_network_speed,
        media_lyric_font_size: s.media_lyric_font_size,
        media_lyric_offset_ms: s.media_lyric_offset_ms,
        ..Default::default()
    });
    view.v2 = NanoIslandV2Config::all_enabled();
    view.hub = s.hub.clone();
    view.locale = s.locale;
    view.dark_mode = s.dark_mode;
    view.reduce_transparency = s.reduce_transparency;
    view.reduce_motion = s.reduce_motion;
    view.blur_percent = s.blur_percent;
    view.glass_tinted = s.glass_tinted;
    view.low_cost_igpu = s.low_cost_igpu;
    view.show_lyrics_panel = s.show_lyrics_panel;
    view.media_volume_open = s.media_volume_open;
    view.todo_draft = s.todo_draft.clone();
    view.calendar_draft = s.calendar_draft.clone();
    view.selected_ai_account_id = s.selected_ai_account_id.clone();
    view.media = s.media_fallback.clone();
    view.network = s.network_fallback;
    view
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
        if s.widget_id == "weather_air"
            && let Some(nw) = super::pages::weather_nodelane::extract_nodelane_weather(tree)
        {
            let mut adapter = build_detached_card_adapter(s);
            adapter.callbacks.on_widget_action = s.callbacks.on_widget_action.clone();
            return super::pages::weather_nodelane::render_nodelane_weather_body(&adapter, &nw);
        }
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

    let inner_w = (ISLAND_DETACHED_W_DIP - 28.0).max(200.0);
    if is_builtin_page_id(&s.widget_id) {
        let adapter = build_detached_card_adapter(s);
        return render_page_body(&adapter, &s.widget_id, &palette, inner_w);
    }

    if s.media_fallback.is_some() {
        let adapter = build_detached_card_adapter(s);
        return render_page_body(&adapter, ISLAND_PAGE_MEDIA, &palette, inner_w);
    }

    if s.network_fallback.is_some() {
        let adapter = build_detached_card_adapter(s);
        return render_page_body(&adapter, ISLAND_PAGE_NETWORK, &palette, inner_w);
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

    let detached_weather = (s.widget_id == "weather_air")
        .then(|| s.tree.as_ref().and_then(super::pages::weather_nodelane::extract_nodelane_weather))
        .flatten();
    let inner = if let Some(nw) = detached_weather {
        let mut adapter = build_detached_card_adapter(s);
        adapter.callbacks.on_widget_action = s.callbacks.on_widget_action.clone();
        el().key(format!("detached-island-content-{}", s.widget_id))
            .w_full()
            .h_full()
            .clip_rounded(ISLAND_DETACHED_RADIUS_DIP)
            .motion(Spring::NONE)
            .child(super::pages::weather_nodelane::render_nodelane_weather_backdrop(
                &nw,
                s.reduce_transparency,
            ))
            .child(
                col()
                    .w_full()
                    .h_full()
                    .px(16.0)
                    .py(14.0)
                    .motion(Spring::NONE)
                    .child(super::pages::weather_nodelane::render_nodelane_weather_body(
                        &adapter, &nw,
                    )),
            )
    } else {
        col()
            .key(format!("detached-island-content-{}", s.widget_id))
            .w_full()
            .h_full()
            .px(14.0)
            .py(12.0)
            .gap(8.0)
            .child(render_detached_header(s))
            .child(render_detached_body(s))
    };

    let card_base = el()
        .key(format!("detached-island-card-{}", s.widget_id))
        .absolute(pad, pad)
        .size(w, h)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change(|state: &mut DetachedIslandState, inside: bool, _| {
            state.hovered = inside;
        })
        .on_key_preview(|state: &mut DetachedIslandState, ev: &KeyEvent, tx| {
            if state.has_focused_text_input() && matches!(ev.key, Key::Escape) {
                state.clear_text_input_focus();
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        })
        .on_drag(dispatch_detached_drag)
        .child(inner);

    let card = super::capsule::island_surface_chrome_styled(
        card_base,
        s.style_mode,
        s.dark_mode,
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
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

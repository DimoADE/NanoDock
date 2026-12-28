//! Reactive UI state, hit/backdrop region derivation, and motion-preserving card sync for
//! desktop widgets (`DesktopWidgetsState`).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use rune::{ElementInfo, Pixels};
use shell_compositor::DesktopWidgetsSurfaceWakeHandle;
use shell_ui::i18n::UiLocale;
use shell_ui::motion::AnalyticSpring1D;
use shell_ui::state::load_straight_rgba;
use shell_ui::surface_material::{DEFAULT_SURFACE_BLUR_PERCENT, GlobalSurfaceStyle};
use shell_ui::widget_renderer::primitives::WidgetNodeActionCallback;
use shell_ui::widget_renderer::DesktopWidgetItemView;
use shell_widget_ir::{
    WidgetAppearancePolicy, WidgetCardStyle, WidgetRenderMode, WidgetSize, WidgetTree,
};

use super::grid::{CardRectDip, compute_stack_dot_center_x};
use super::view::{
    ClockTickMode, collect_tree_value_springs, compute_any_card_skeleton_loading,
    compute_cards_clock_mode,
};

/// Top-level desktop card (`entries.len() == 1`) or Smart Stack (`entries.len() > 1`).
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopWidgetCardView {
    pub card_id: u64,
    pub x_dip: f32,
    pub y_dip: f32,
    pub size: WidgetSize,
    pub mode_override: Option<WidgetRenderMode>,
    pub smart_rotate_enabled: bool,
    pub active_index: usize,
    pub entries: Vec<DesktopWidgetItemView>,
}

impl DesktopWidgetCardView {
    /// Returns indices of enabled entries in this card/stack (falling back to `[0]` if all were disabled).
    pub fn enabled_entry_indices(&self) -> Vec<usize> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        let enabled: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.enabled.then_some(i))
            .collect();
        if enabled.is_empty() {
            vec![0]
        } else {
            enabled
        }
    }

    /// Resolves the effective visible entry index, skipping disabled entries whenever another entry is enabled.
    pub fn effective_active_index(&self) -> Option<usize> {
        if self.entries.is_empty() {
            return None;
        }
        let enabled = self.enabled_entry_indices();
        let raw = self.active_index % self.entries.len();
        if enabled.contains(&raw) {
            Some(raw)
        } else {
            enabled
                .iter()
                .copied()
                .find(|&idx| idx > raw)
                .or_else(|| enabled.first().copied())
        }
    }

    /// Returns the currently visible widget entry in this card or Smart Stack.
    pub fn active_entry(&self) -> Option<&DesktopWidgetItemView> {
        self.effective_active_index()
            .and_then(|idx| self.entries.get(idx))
    }

    /// True when two or more widgets share this card slot as a Smart Stack.
    pub fn is_stack(&self) -> bool {
        self.entries.len() > 1
    }

    /// True when two or more enabled pages can be flipped through on the desktop.
    pub fn has_multiple_enabled_pages(&self) -> bool {
        self.entries.iter().filter(|e| e.enabled).take(2).count() > 1
    }
}

/// Live pointer drag session tracking desktop grid preview and same-size merge highlight.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetDragSession {
    pub card_id: u64,
    pub start_card_x: f32,
    pub start_card_y: f32,
    pub live_x: f32,
    pub live_y: f32,
    pub merge_target_card_id: Option<u64>,
    pub cross_monitor_hidden: bool,
}

/// Maximum number of decoded local photo textures retained in `DesktopWidgetsState.photo_cache`.
pub const MAX_WIDGET_PHOTO_CACHE_ENTRIES: usize = 12;

/// Callback emitted when a pointer drag begins on a desktop widget card (`card_id`).
pub type WidgetCardDragStartCallback = Arc<dyn Fn(u64) + Send + Sync>;
/// Callback emitted once a post-drag snap spring and cooldown settle so a tight surface may contract.
pub type WidgetCardDragSettledCallback = Arc<dyn Fn() + Send + Sync>;
/// Callback emitted when a pointer drag commits a snapped move or same-size merge.
pub type WidgetMoveCommitCallback = Arc<dyn Fn(u64, f32, f32, Option<u64>) + Send + Sync>;
/// Callback emitted during pointer drag move (`(card_id, screen_px) -> crossed_to_other_monitor`).
pub type WidgetCardDragMoveCallback =
    Arc<dyn Fn(u64, Option<(i32, i32)>) -> bool + Send + Sync>;
/// Callback emitted when pointer drag ends (`(card_id, screen_px, cancelled) -> handled_cross_monitor`).
pub type WidgetCardDragEndCallback =
    Arc<dyn Fn(u64, Option<(i32, i32)>, bool) -> bool + Send + Sync>;
/// Callback emitted when a user secondary-clicks (right-clicks) a desktop widget card.
pub type WidgetContextMenuCallback = Arc<dyn Fn(u64, f32, f32) + Send + Sync>;

/// Callbacks bridging user pointer interactions on desktop widget cards back to the host controller.
#[derive(Clone, Default)]
pub struct DesktopWidgetsCallbacks {
    pub on_node_action: Option<WidgetNodeActionCallback>,
    pub on_select_stack_page: Option<Arc<dyn Fn(u64, usize) + Send + Sync>>,
    pub on_card_drag_start: Option<WidgetCardDragStartCallback>,
    pub on_card_drag_settled: Option<WidgetCardDragSettledCallback>,
    pub on_commit_card_move: Option<WidgetMoveCommitCallback>,
    pub on_card_drag_move: Option<WidgetCardDragMoveCallback>,
    pub on_card_drag_end: Option<WidgetCardDragEndCallback>,
    pub on_open_context_menu: Option<WidgetContextMenuCallback>,
    pub on_open_inspector: Option<Arc<dyn Fn(u64) + Send + Sync>>,
    pub on_retry_instance: Option<Arc<dyn Fn(u64) + Send + Sync>>,
}

impl fmt::Debug for DesktopWidgetsCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopWidgetsCallbacks")
            .finish_non_exhaustive()
    }
}

/// In-flight Smart Stack vertical relay transition keeping both outgoing & incoming pages live.
#[derive(Clone, Debug)]
pub struct StackRelayTransition {
    pub from_entry: DesktopWidgetItemView,
    pub to_instance_id: u64,
    pub spring: AnalyticSpring1D,
    pub direction: f32,
}

/// Live desktop preview while dragging a widget card out of Widget Gallery or Stack Editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalWidgetDragPreview {
    pub widget_id: String,
    pub display_name: String,
    pub size: WidgetSize,
    pub tree: Option<WidgetTree>,
    pub live_x: f32,
    pub live_y: f32,
    pub snapped_x: f32,
    pub snapped_y: f32,
    pub merge_target_card_id: Option<u64>,
}

/// Root reactive state owned by the transparent `desktop_widgets` GPU window.
#[derive(Clone, Debug)]
pub struct DesktopWidgetsState {
    pub cards: Vec<DesktopWidgetCardView>,
    pub appearance_policy: WidgetAppearancePolicy,
    pub card_style: WidgetCardStyle,
    pub blur_percent: u32,
    pub glass_tinted: bool,
    pub frosted: bool,
    pub allow_screenshots: bool,
    pub desktop_focused: bool,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub low_cost_igpu: bool,
    pub host_backdrop_unavailable: bool,
    pub aod_mode: bool,
    /// True when the desktop widgets canvas is completely covered by a foreground window,
    /// suspending continuous sweep clock ticks and skeleton shimmer (`0 fps`).
    pub occluded: bool,
    pub dev_mode: bool,
    pub wireframe_on: bool,
    pub locale: UiLocale,
    pub work_area: [f32; 4],
    /// Physical-pixel screen origin of this monitor's `work_area` for converting live HWND rects.
    pub work_area_origin_px: (i32, i32),
    /// Top-left offset of the desktop widgets surface relative to monitor `work_area` in DIP.
    /// `[0.0, 0.0]` when expanded to full work area; non-zero when tightly cropped to visible cards.
    pub canvas_origin_dip: [f32; 2],
    /// Active surface dimensions in logical DIP matching the physical HWND/SwapChain rect.
    pub canvas_size_dip: [f32; 2],
    /// Cached monitor DPI scale for screen-space drag stability across surface resizes.
    pub dpi_scale: f32,
    /// Optional live Win32 surface handle exposing the exact applied `HWND` rect atomically so
    /// Rune never renders a frame using a future `canvas_origin_dip` before `SetWindowPos` lands.
    pub(crate) live_surface_wake: Option<DesktopWidgetsSurfaceWakeHandle>,
    pub(crate) drag_start_canvas_origin: [f32; 2],
    pub(crate) drag_start_screen_px: Option<(i32, i32)>,
    pub(crate) drag_surface_expanded: bool,
    pub(crate) drag_contract_pending: bool,
    pub(crate) drag_contract_at: Option<f64>,
    pub now_s: f64,
    pub local_utc_offset_secs: i32,
    pub clock_live_enabled: bool,
    pub live_clock_secs_of_day: Option<f64>,
    pub(crate) cached_clock_mode: Option<ClockTickMode>,
    pub(crate) has_skeleton_loading: bool,
    pub(crate) cards_cache_synced: bool,
    pub hovered_card_id: Option<u64>,
    pub dots_hovered_card_id: Option<u64>,
    pub dots_visible_until: BTreeMap<u64, f64>,
    pub stack_dots_opacity: BTreeMap<u64, AnalyticSpring1D>,
    pub wheel_cooldown_until: BTreeMap<u64, f64>,
    pub card_pos_springs: BTreeMap<u64, (AnalyticSpring1D, AnalyticSpring1D)>,
    pub stack_relay_transitions: BTreeMap<u64, StackRelayTransition>,
    pub value_springs: BTreeMap<String, AnalyticSpring1D>,
    pub drag_session: Option<WidgetDragSession>,
    pub external_drag_preview: Option<ExternalWidgetDragPreview>,
    pub photo_cache: HashMap<String, Pixels>,
    pub photo_cache_order: VecDeque<String>,
    pub flash_rect: Option<(u64, [f32; 4], f64)>,
    pub last_elements: Vec<ElementInfo>,
    pub callbacks: DesktopWidgetsCallbacks,
}

impl DesktopWidgetsState {
    /// Initializes an empty desktop widget canvas spanning `work_area`.
    pub fn new(work_area: [f32; 4], dark: bool, reduce_transparency: bool) -> Self {
        Self {
            cards: Vec::new(),
            appearance_policy: WidgetAppearancePolicy::AlwaysFullColor,
            card_style: WidgetCardStyle::LiquidGlass,
            blur_percent: DEFAULT_SURFACE_BLUR_PERCENT,
            glass_tinted: true,
            frosted: false,
            allow_screenshots: true,
            desktop_focused: false,
            dark,
            reduce_transparency,
            reduce_motion: false,
            low_cost_igpu: false,
            host_backdrop_unavailable: false,
            aod_mode: false,
            occluded: false,
            dev_mode: false,
            wireframe_on: false,
            locale: UiLocale::ZhCn,
            work_area,
            work_area_origin_px: (0, 0),
            canvas_origin_dip: [0.0, 0.0],
            canvas_size_dip: [work_area[2].max(1.0), work_area[3].max(1.0)],
            dpi_scale: 1.0,
            live_surface_wake: None,
            drag_start_canvas_origin: [0.0, 0.0],
            drag_start_screen_px: None,
            drag_surface_expanded: false,
            drag_contract_pending: false,
            drag_contract_at: None,
            now_s: 0.0,
            local_utc_offset_secs: 0,
            clock_live_enabled: false,
            live_clock_secs_of_day: None,
            cached_clock_mode: None,
            has_skeleton_loading: false,
            cards_cache_synced: false,
            hovered_card_id: None,
            dots_hovered_card_id: None,
            dots_visible_until: BTreeMap::new(),
            stack_dots_opacity: BTreeMap::new(),
            wheel_cooldown_until: BTreeMap::new(),
            card_pos_springs: BTreeMap::new(),
            stack_relay_transitions: BTreeMap::new(),
            value_springs: BTreeMap::new(),
            drag_session: None,
            external_drag_preview: None,
            photo_cache: HashMap::new(),
            photo_cache_order: VecDeque::new(),
            flash_rect: None,
            last_elements: Vec::new(),
            callbacks: DesktopWidgetsCallbacks::default(),
        }
    }

    /// Updates whether the desktop widgets canvas is fully occluded by foreground windows.
    ///
    /// Returns `true` when the occlusion state changed. While occluded, continuous sweep-hand
    /// clock ticks and skeleton shimmer wakeups are completely suspended (`0 fps`).
    pub fn set_occluded(&mut self, occluded: bool) -> bool {
        if self.occluded == occluded {
            return false;
        }
        self.occluded = occluded;
        true
    }

    pub(crate) fn refresh_card_poll_cache(&mut self) {
        self.cached_clock_mode = compute_cards_clock_mode(&self.cards);
        self.has_skeleton_loading = compute_any_card_skeleton_loading(&self.cards);
        self.cards_cache_synced = true;
    }

    /// Returns the propagated global surface material style for desktop widgets.
    #[inline]
    pub fn surface_style(&self) -> GlobalSurfaceStyle {
        GlobalSurfaceStyle::from_flags(self.frosted, self.glass_tinted, self.blur_percent)
            .with_low_cost_igpu(self.low_cost_igpu)
            .with_host_backdrop_unavailable(self.host_backdrop_unavailable)
    }

    /// Stores a decoded local photo texture in a bounded 12-entry LRU cache.
    pub fn set_photo_rgba(&mut self, path: String, width: u32, height: u32, rgba: Vec<u8>) {
        if path.is_empty() || width == 0 || height == 0 {
            return;
        }
        let px = self.photo_cache.entry(path.clone()).or_default();
        if load_straight_rgba(px, width, height, rgba) {
            self.photo_cache_order.retain(|p| p != &path);
            self.photo_cache_order.push_back(path);
            while self.photo_cache_order.len() > MAX_WIDGET_PHOTO_CACHE_ENTRIES {
                if let Some(evicted) = self.photo_cache_order.pop_front() {
                    self.photo_cache.remove(&evicted);
                }
            }
        }
    }

    /// Synchronizes `cards` from the controller while preserving real-time spring physics for
    /// card grid-snap moves, Smart Stack relay slides, and smooth gauge/ring value transitions.
    pub fn sync_cards_preserving_motion(&mut self, next_cards: Vec<DesktopWidgetCardView>) {
        let prev_map: HashMap<u64, DesktopWidgetCardView> = self
            .cards
            .iter()
            .map(|c| (c.card_id, c.clone()))
            .collect();
        let reduce = self.reduce_motion;
        let mut live_card_ids = HashSet::with_capacity(next_cards.len());
        let mut live_val_keys = HashSet::new();

        for card in &next_cards {
            live_card_ids.insert(card.card_id);
            let is_dragging = self
                .drag_session
                .as_ref()
                .is_some_and(|d| d.card_id == card.card_id);
            if !is_dragging {
                if let Some((sx, sy)) = self.card_pos_springs.get_mut(&card.card_id) {
                    sx.set_target_with_motion(card.x_dip, reduce);
                    sy.set_target_with_motion(card.y_dip, reduce);
                } else {
                    self.card_pos_springs.insert(
                        card.card_id,
                        (
                            AnalyticSpring1D::new(card.x_dip),
                            AnalyticSpring1D::new(card.y_dip),
                        ),
                    );
                }
            }

            if card.is_stack() {
                self.stack_dots_opacity
                    .entry(card.card_id)
                    .or_insert_with(|| AnalyticSpring1D::normalized(0.0));
            } else {
                self.stack_dots_opacity.remove(&card.card_id);
                self.stack_relay_transitions.remove(&card.card_id);
            }

            if let Some(prev_card) = prev_map.get(&card.card_id)
                && prev_card.is_stack()
                && card.is_stack()
                && prev_card.active_index != card.active_index
                && !reduce
                && let Some(from_entry) = prev_card.active_entry().cloned()
                && let Some(next_entry) = card.active_entry()
                && from_entry.instance_id != next_entry.instance_id
            {
                let already_targeting = self
                    .stack_relay_transitions
                    .get(&card.card_id)
                    .is_some_and(|t| t.to_instance_id == next_entry.instance_id);
                if !already_targeting {
                    let prev_len = prev_card.entries.len().max(1);
                    let forward = (prev_card.active_index + 1) % prev_len == card.active_index;
                    let mut sp = AnalyticSpring1D::normalized(0.0);
                    sp.retarget_unit_progress(1.0);
                    self.stack_relay_transitions.insert(
                        card.card_id,
                        StackRelayTransition {
                            from_entry,
                            to_instance_id: next_entry.instance_id,
                            spring: sp,
                            direction: if forward { 1.0 } else { -1.0 },
                        },
                    );
                }
            }

            if let Some(entry) = card.active_entry()
                && let Some(tree) = &entry.tree
            {
                collect_tree_value_springs(
                    entry.instance_id,
                    &tree.root,
                    reduce,
                    &mut self.value_springs,
                    &mut live_val_keys,
                );
            }
        }

        self.card_pos_springs
            .retain(|id, _| live_card_ids.contains(id));
        self.stack_relay_transitions
            .retain(|id, _| live_card_ids.contains(id));
        self.stack_dots_opacity
            .retain(|id, _| live_card_ids.contains(id));
        self.value_springs.retain(|k, _| live_val_keys.contains(k));
        self.cards = next_cards;
        self.refresh_card_poll_cache();
    }

    /// Binds a live Win32 [`DesktopWidgetsSurfaceWakeHandle`] so canvas origin/size always track
    /// the actual applied `HWND` bounds rather than racing ahead of `SetWindowPos`.
    pub fn bind_live_surface_wake(
        &mut self,
        wake: DesktopWidgetsSurfaceWakeHandle,
        work_area_origin_px: (i32, i32),
    ) {
        self.live_surface_wake = Some(wake);
        self.work_area_origin_px = work_area_origin_px;
        let _ = self.sync_canvas_geometry_from_live_surface();
    }

    /// Returns `(canvas_origin_dip, canvas_size_dip)` derived from the actual applied Win32 `HWND`
    /// rect when bound, falling back to the stored fields in headless/unit-test sessions.
    #[inline]
    pub fn effective_canvas_geometry_dip(&self) -> ([f32; 2], [f32; 2]) {
        if let Some(wake) = &self.live_surface_wake
            && let Some(rect_px) = wake.live_rect_px()
            && rect_px.width() > 0
            && rect_px.height() > 0
        {
            let scale = wake.cached_dpi_scale().max(0.5);
            let origin = [
                self.work_area[0] + (rect_px.left - self.work_area_origin_px.0) as f32 / scale,
                self.work_area[1] + (rect_px.top - self.work_area_origin_px.1) as f32 / scale,
            ];
            let size = [
                (rect_px.width() as f32 / scale).max(1.0),
                (rect_px.height() as f32 / scale).max(1.0),
            ];
            return (origin, size);
        }
        (self.canvas_origin_dip, self.canvas_size_dip)
    }

    /// Returns the live surface-to-work-area origin offset in logical DIP.
    #[inline]
    pub fn effective_canvas_origin_dip(&self) -> [f32; 2] {
        self.effective_canvas_geometry_dip().0
    }

    /// Returns the live surface dimensions in logical DIP.
    #[inline]
    pub fn effective_canvas_size_dip(&self) -> [f32; 2] {
        self.effective_canvas_geometry_dip().1
    }

    /// Mirrors live `HWND` geometry into `canvas_origin_dip` / `canvas_size_dip`, returning `true`
    /// when either changed so the current poll forces a clean redraw at the new origin.
    pub(crate) fn sync_canvas_geometry_from_live_surface(&mut self) -> bool {
        let (origin, size) = self.effective_canvas_geometry_dip();
        let origin_changed = (self.canvas_origin_dip[0] - origin[0]).abs() > 1e-4
            || (self.canvas_origin_dip[1] - origin[1]).abs() > 1e-4;
        let size_changed = (self.canvas_size_dip[0] - size[0]).abs() > 1e-4
            || (self.canvas_size_dip[1] - size[1]).abs() > 1e-4;
        if origin_changed || size_changed {
            self.canvas_origin_dip = origin;
            self.canvas_size_dip = size;
            true
        } else {
            false
        }
    }

    /// True while any card's grid-snap position spring is still animating.
    #[inline]
    pub(crate) fn has_active_card_position_motion(&self) -> bool {
        self.card_pos_springs
            .values()
            .any(|(sx, sy)| !sx.settled || !sy.settled)
    }

    /// Converts monitor work-area logical DIP coordinates `(x, y)` into surface-local DIP.
    #[inline]
    pub fn work_to_surface_dip(&self, x: f32, y: f32) -> (f32, f32) {
        let origin = self.effective_canvas_origin_dip();
        (x - origin[0], y - origin[1])
    }

    /// Converts surface-local DIP coordinates `(lx, ly)` back into monitor work-area logical DIP.
    #[inline]
    pub fn surface_to_work_dip(&self, lx: f32, ly: f32) -> (f32, f32) {
        let origin = self.effective_canvas_origin_dip();
        (lx + origin[0], ly + origin[1])
    }

    /// Returns the live DIP rectangle for `card` in monitor work-area coordinates.
    pub fn card_rect_dip(&self, card: &DesktopWidgetCardView) -> CardRectDip {
        let (w, h) = card.size.dimensions_dip();
        if let Some(sess) = &self.drag_session
            && sess.card_id == card.card_id
        {
            return CardRectDip {
                x: sess.live_x,
                y: sess.live_y,
                w,
                h,
            };
        }
        let (x, y) = self
            .card_pos_springs
            .get(&card.card_id)
            .map_or((card.x_dip, card.y_dip), |(sx, sy)| (sx.pos, sy.pos));
        CardRectDip { x, y, w, h }
    }

    /// Returns the live DIP rectangle for `card` translated into surface-local coordinates.
    #[inline]
    pub fn card_rect_surface_dip(&self, card: &DesktopWidgetCardView) -> CardRectDip {
        let r = self.card_rect_dip(card);
        let (x, y) = self.work_to_surface_dip(r.x, r.y);
        CardRectDip { x, y, w: r.w, h: r.h }
    }

    /// Returns whether Smart Stack `card_id` should currently reveal its floating dots.
    pub fn should_show_stack_dots(&self, card: &DesktopWidgetCardView) -> bool {
        if !card.has_multiple_enabled_pages() {
            return false;
        }
        self.hovered_card_id == Some(card.card_id)
            || self.dots_hovered_card_id == Some(card.card_id)
            || self
                .dots_visible_until
                .get(&card.card_id)
                .is_some_and(|&until| self.now_s <= until)
            || self.stack_relay_transitions.contains_key(&card.card_id)
    }

    /// Current interpolated opacity `[0.0..=1.0]` for Smart Stack floating dots beside `card`.
    pub fn stack_dots_alpha(&self, card: &DesktopWidgetCardView) -> f32 {
        if !card.has_multiple_enabled_pages() {
            return 0.0;
        }
        if let Some(sp) = self.stack_dots_opacity.get(&card.card_id) {
            sp.pos.clamp(0.0, 1.0)
        } else if self.should_show_stack_dots(card) {
            1.0
        } else {
            0.0
        }
    }

    /// Returns whether Smart Stack floating page dots should currently appear beside `card`.
    pub fn dots_visible_for(&self, card: &DesktopWidgetCardView) -> bool {
        card.has_multiple_enabled_pages() && self.stack_dots_alpha(card) > 0.02
    }

    /// Triggers a 2Hz diagnostic flash box on `instance_id` for `2.5s`.
    pub fn trigger_flash(&mut self, instance_id: u64, rect_dip: [f32; 4]) {
        self.flash_rect = Some((instance_id, rect_dip, self.now_s + 2.5));
    }

    /// Clears active card/stack-dot hover state when the pointer exits the widget surface
    /// (including when `WS_EX_TRANSPARENT` re-engages before Win32 posts `WM_MOUSELEAVE`).
    pub fn clear_pointer_hover(&mut self) -> bool {
        let prev_card = self.hovered_card_id.take();
        let prev_dots = self.dots_hovered_card_id.take();
        if prev_card.is_none() && prev_dots.is_none() {
            return false;
        }
        for id in [prev_card, prev_dots].into_iter().flatten() {
            self.dots_visible_until.remove(&id);
            if let Some(sp) = self.stack_dots_opacity.get_mut(&id) {
                sp.retarget_unit_progress(0.0);
            }
        }
        true
    }

    /// Returns clickable surface-local DIP rectangles (`card_rect` + visible stack dots) so
    /// regions outside return `HTTRANSPARENT` and fall straight through to desktop / apps.
    pub fn compute_hit_rects_dip(&self) -> Vec<[f32; 4]> {
        let mut out = Vec::with_capacity(self.cards.len() * 2);
        let work_right = self.work_area[0] + self.work_area[2];
        for card in &self.cards {
            let r = self.card_rect_dip(card);
            let (lx, ly) = self.work_to_surface_dip(r.x, r.y);
            out.push([lx, ly, r.w, r.h]);
            if self.dots_visible_for(card) {
                let others: Vec<CardRectDip> = self
                    .cards
                    .iter()
                    .filter(|c| c.card_id != card.card_id)
                    .map(|c| self.card_rect_dip(c))
                    .collect();
                let dot_cx = compute_stack_dot_center_x(r, &others, work_right);
                let enabled_len = card.enabled_entry_indices().len();
                let total_h = (enabled_len as f32) * 10.0;
                let dot_y = r.y + (r.h - total_h) * 0.5;
                let dot_left = (dot_cx - 7.0).min(r.x + r.w);
                let dot_right = dot_cx + 7.0;
                let (dlx, dly) = self.work_to_surface_dip(dot_left, dot_y - 2.0);
                out.push([
                    dlx,
                    dly,
                    (dot_right - dot_left).max(14.0),
                    total_h + 4.0,
                ]);
            }
        }
        out
    }

    /// Returns DComp glass backdrop geometry `(surface_rect_dip, corner_radius_dip, skip_glass)`
    /// for each visible card slot (plus any active cross-window external drag preview).
    pub fn compute_backdrop_regions(&self) -> Vec<([f32; 4], f32, bool)> {
        let mut out: Vec<([f32; 4], f32, bool)> = self
            .cards
            .iter()
            .filter(|card| {
                !self
                    .drag_session
                    .as_ref()
                    .is_some_and(|d| d.card_id == card.card_id && d.cross_monitor_hidden)
            })
            .map(|card| {
                let r = self.card_rect_surface_dip(card);
                let skip_glass = self.reduce_transparency
                    || self.card_style == WidgetCardStyle::OriginalCard;
                ([r.x, r.y, r.w, r.h], card.size.outer_radius_dip(), skip_glass)
            })
            .collect();
        if let Some(preview) = &self.external_drag_preview {
            let (pw, ph) = preview.size.dimensions_dip();
            let (lx, ly) = self.work_to_surface_dip(preview.live_x, preview.live_y);
            let skip_glass =
                self.reduce_transparency || self.card_style == WidgetCardStyle::OriginalCard;
            out.push((
                [lx, ly, pw, ph],
                preview.size.outer_radius_dip(),
                skip_glass,
            ));
        }
        out
    }
}

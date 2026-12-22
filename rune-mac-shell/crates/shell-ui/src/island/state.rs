//! Pure declarative state machine, spring choreography, proximity hysteresis, and strict
//! zero-FPS poll driver for NanoIsland.

use std::time::Duration;

use macos_kit::{Spring1D, Spring2D};
use rune::{Key, Tx};

use crate::i18n::UiLocale;

pub use super::model::*;

const ISLAND_EDGE_INSET_DIP: f32 = 8.0;
const ISLAND_EXPAND_RESPONSE_S: f32 = 0.24;
const ISLAND_EXPAND_DAMPING: f32 = 0.90;
const ISLAND_COLLAPSE_RESPONSE_S: f32 = 0.18;
const ISLAND_BRIDGE_RESPONSE_S: f32 = 0.16;
const ISLAND_REDUCE_MOTION_FADE_RESPONSE_S: f32 = 0.024;
const ISLAND_DETACH_SPRING_RESPONSE_S: f32 = 0.20;
const ISLAND_DETACH_SPRING_DAMPING: f32 = 0.92;

/// Complete declarative state for the main NanoIsland surface.
#[derive(Clone, Debug)]
pub struct NanoIslandState {
    pub config: NanoIslandConfig,
    pub v2: NanoIslandV2Config,
    pub hub: shell_island_core::IslandHubSnapshot,
    pub keep_expanded: bool,
    pub oled_shift_dip: (f32, f32),
    pub locale: UiLocale,
    pub dark_mode: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub phase: IslandPhase,
    pub expand_progress: Spring1D,
    pub edge_reveal: Spring1D,
    pub bridge_opacity: Spring1D,
    pub hover_timer_secs: Option<f32>,
    pub auto_hide_timer_secs: Option<f32>,
    pub wake_banner_timer_secs: Option<f32>,
    pub pointer_inside: bool,
    pub menubar_safe_width_dip: Option<f32>,
    pub active_tab_widget_id: Option<String>,
    pub show_lyrics_panel: bool,
    pub media: Option<IslandMediaActivity>,
    pub network: Option<IslandNetworkActivity>,
    pub system_hud: Option<IslandSystemHudActivity>,
    pub mounted_cards: Vec<IslandPluginCard>,
    pub bridge_drag: Option<IslandBridgeDragState>,
    pub waveform_phase: f32,
    pub canvas_size_dip: (f32, f32),
    pub callbacks: IslandCallbacks,
    last_poll_now: Option<f64>,
    last_wheel_flip_at: Option<f64>,
    return_to_hidden_after_wake: bool,
}

impl Default for NanoIslandState {
    fn default() -> Self {
        Self::new(NanoIslandConfig::default())
    }
}

impl NanoIslandState {
    /// Creates a new settled [`NanoIslandState`] starting in [`IslandPhase::Compact`] at 0 fps.
    pub fn new(config: NanoIslandConfig) -> Self {
        let auto_hide_timer_secs = if config.auto_hide {
            Some(config.auto_hide_delay_secs.clamp(2, 30) as f32)
        } else {
            None
        };
        Self {
            config,
            v2: NanoIslandV2Config::default(),
            hub: shell_island_core::IslandHubSnapshot::default(),
            keep_expanded: false,
            oled_shift_dip: (0.0, 0.0),
            locale: UiLocale::ZhCn,
            dark_mode: true,
            reduce_transparency: false,
            reduce_motion: false,
            phase: IslandPhase::Compact,
            expand_progress: Spring1D::from_apple(0.0, ISLAND_EXPAND_RESPONSE_S, ISLAND_EXPAND_DAMPING),
            edge_reveal: Spring1D::critically_damped(1.0, ISLAND_COLLAPSE_RESPONSE_S),
            bridge_opacity: Spring1D::critically_damped(0.0, ISLAND_BRIDGE_RESPONSE_S),
            hover_timer_secs: None,
            auto_hide_timer_secs,
            wake_banner_timer_secs: None,
            pointer_inside: false,
            menubar_safe_width_dip: None,
            active_tab_widget_id: None,
            show_lyrics_panel: false,
            media: None,
            network: None,
            system_hud: None,
            mounted_cards: Vec::new(),
            bridge_drag: None,
            waveform_phase: 0.0,
            canvas_size_dip: (420.0, 240.0),
            callbacks: IslandCallbacks::default(),
            last_poll_now: None,
            last_wheel_flip_at: None,
            return_to_hidden_after_wake: false,
        }
    }

    #[inline]
    pub fn effective_dark(&self) -> bool {
        self.config.color_scheme.resolve_dark(self.dark_mode)
    }

    #[inline]
    pub fn effective_scale(&self) -> f32 {
        self.config.scale_percent.clamp(80, 140) as f32 / 100.0
    }

    /// Returns the ordered carousel page IDs currently active on NanoIsland (Media, Network,
    /// enabled v2 modular pages in `v2.page_order`, and mounted plugin cards).
    /// Always returns at least one page (`ISLAND_PAGE_MEDIA`).
    pub fn available_page_ids(&self) -> Vec<String> {
        let mut pages = Vec::with_capacity(8 + self.mounted_cards.len());
        let v2_any = self.v2.enable_shelf_clip
            || self.v2.enable_mail
            || self.v2.enable_daily
            || self.v2.enable_ai
            || self.v2.enable_performance
            || self.v2.enable_devices;

        if v2_any {
            let order = if self.v2.page_order.is_empty() {
                shell_island_core::DEFAULT_PAGE_ORDER
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect::<Vec<_>>()
            } else {
                self.v2.page_order.clone()
            };
            for id in order {
                let enabled = match id.as_str() {
                    ISLAND_PAGE_MEDIA => self.config.show_media_lyrics || self.media.is_some(),
                    ISLAND_PAGE_SHELF_CLIP => self.v2.enable_shelf_clip,
                    ISLAND_PAGE_MAIL => self.v2.enable_mail,
                    ISLAND_PAGE_DAILY => self.v2.enable_daily,
                    ISLAND_PAGE_AI => self.v2.enable_ai,
                    ISLAND_PAGE_PERFORMANCE => self.v2.enable_performance,
                    ISLAND_PAGE_DEVICES => self.v2.enable_devices,
                    ISLAND_PAGE_NETWORK => self.config.show_network_speed,
                    _ => false,
                };
                if enabled && !pages.iter().any(|p| p == &id) {
                    pages.push(id);
                }
            }
            if self.config.show_network_speed
                && !pages.iter().any(|p| p == ISLAND_PAGE_NETWORK)
            {
                pages.push(ISLAND_PAGE_NETWORK.to_owned());
            }
        } else {
            if self.config.show_media_lyrics || self.media.is_some() {
                pages.push(ISLAND_PAGE_MEDIA.to_owned());
            }
            if self.config.show_network_speed {
                pages.push(ISLAND_PAGE_NETWORK.to_owned());
            }
        }

        for card in &self.mounted_cards {
            if !card.widget_id.is_empty() && !pages.iter().any(|id| id == &card.widget_id) {
                pages.push(card.widget_id.clone());
            }
        }
        if pages.is_empty() {
            pages.push(ISLAND_PAGE_MEDIA.to_owned());
        }
        pages
    }

    /// Toggles the Daozai-style "keep expanded" pin so moving the pointer away keeps the card open.
    pub fn toggle_keep_expanded(&mut self) {
        self.keep_expanded = !self.keep_expanded;
        if self.keep_expanded && self.phase != IslandPhase::Expanded {
            self.toggle_expand();
        }
    }

    /// Replaces the live aggregated v2 snapshot pushed from `shell-app`'s `ModuleHub`.
    pub fn set_hub_snapshot(&mut self, snapshot: shell_island_core::IslandHubSnapshot) {
        self.hub = snapshot;
    }

    /// Dispatches a modular v2 action locally (for instant optimistic tab/pin feedback) and
    /// forwards it to the host `ModuleHub` via `callbacks.on_hub_action`.
    pub fn dispatch_hub_action(&mut self, action: shell_island_core::IslandAction) {
        match &action {
            shell_island_core::IslandAction::ToggleKeepExpanded => {
                self.toggle_keep_expanded();
            }
            shell_island_core::IslandAction::Shelf(
                shell_island_core::ShelfAction::SwitchTab(tab),
            ) => {
                self.hub.shelf.active_tab = *tab;
            }
            shell_island_core::IslandAction::Mail(
                shell_island_core::MailAction::SetFilter(filter),
            ) => {
                self.hub.mail.filter = *filter;
            }
            shell_island_core::IslandAction::Daily(
                shell_island_core::DailyAction::SetSubTab(tab),
            ) => {
                self.hub.daily.active_subtab = *tab;
            }
            shell_island_core::IslandAction::Ai(shell_island_core::AiAction::SetSubTab(tab)) => {
                self.hub.ai.active_subtab = *tab;
            }
            shell_island_core::IslandAction::Sense(
                shell_island_core::SenseAction::SetPerfSubTab(tab),
            ) => {
                self.hub.perf.active_subtab = *tab;
            }
            shell_island_core::IslandAction::Sense(
                shell_island_core::SenseAction::SetDevicesSubTab(tab),
            ) => {
                self.hub.devices.active_subtab = *tab;
            }
            shell_island_core::IslandAction::DismissAlert(id) => {
                if self
                    .hub
                    .active_alert
                    .as_ref()
                    .is_some_and(|a| a.id == *id)
                {
                    self.hub.active_alert = None;
                }
            }
            _ => {}
        }
        if let Some(cb) = &self.callbacks.on_hub_action {
            cb(action);
        }
    }

    /// Resolves the active carousel page ID against [`Self::available_page_ids`].
    pub fn active_page_id(&self) -> String {
        let pages = self.available_page_ids();
        if let Some(active) = &self.active_tab_widget_id
            && pages.iter().any(|id| id == active)
        {
            return active.clone();
        }
        pages.into_iter().next().unwrap_or_else(|| ISLAND_PAGE_MEDIA.to_owned())
    }

    /// Returns the 0-based index of the currently active carousel page.
    pub fn active_page_index(&self) -> usize {
        let pages = self.available_page_ids();
        let active = self.active_page_id();
        pages.iter().position(|id| id == &active).unwrap_or(0)
    }

    /// Selects a carousel page directly by its 0-based index. Returns `true` when changed.
    pub fn select_page_by_index(&mut self, index: usize) -> bool {
        let pages = self.available_page_ids();
        let Some(target) = pages.get(index) else {
            return false;
        };
        let changed = self.active_tab_widget_id.as_deref() != Some(target.as_str());
        self.active_tab_widget_id = Some(target.clone());
        changed
    }

    /// Steps the active carousel page by `delta` (wrapping cleanly across both ends).
    pub fn step_page(&mut self, delta: isize) -> bool {
        let pages = self.available_page_ids();
        if pages.len() <= 1 || delta == 0 {
            return false;
        }
        let len = pages.len() as isize;
        let cur = self.active_page_index() as isize;
        let next = ((cur + delta).rem_euclid(len)) as usize;
        self.select_page_by_index(next)
    }

    /// Handles a mouse-wheel / precision-trackpad vertical scroll gesture (`dy`) to step pages
    /// with a `180 ms` cooldown preventing high-resolution trackpad multi-skips.
    pub fn handle_wheel_page_flip(&mut self, delta_y: f32, now: f64) -> bool {
        if !delta_y.is_finite() || delta_y.abs() < 0.1 {
            return false;
        }
        if self
            .last_wheel_flip_at
            .is_some_and(|prev| now >= prev && (now - prev) < ISLAND_WHEEL_FLIP_COOLDOWN_SECS)
        {
            return false;
        }
        let step = if delta_y < 0.0 { 1 } else { -1 };
        if self.step_page(step) {
            self.last_wheel_flip_at = Some(now);
            true
        } else {
            false
        }
    }

    /// Handles keyboard page navigation (`Left`/`Right` arrows, `1..=9` direct jump, `Escape`
    /// collapse when expanded). Returns `true` if handled.
    pub fn handle_key_page_nav(&mut self, key: &Key) -> bool {
        match key {
            Key::Left => self.step_page(-1),
            Key::Right => self.step_page(1),
            Key::Escape if self.phase == IslandPhase::Expanded => {
                self.collapse();
                true
            }
            Key::Text(txt) if txt.chars().count() == 1 => {
                if let Some(ch) = txt.chars().next()
                    && ('1'..='9').contains(&ch)
                {
                    let idx = (ch as usize) - ('1' as usize);
                    return self.select_page_by_index(idx);
                }
                false
            }
            _ => false,
        }
    }

    /// Computes the compact capsule `(width, height)` in DIP, honoring vertical edge rails and
    /// `menubar_safe_width_dip` when fused inside the top MenuBar.
    pub fn compact_size_dip(&self) -> (f32, f32) {
        let scale = self.effective_scale();
        if self.config.dock_mode.is_vertical() {
            let w = (ISLAND_VERTICAL_W_DIP * scale).clamp(38.0, 42.0);
            let h = (ISLAND_VERTICAL_H_DIP * scale).clamp(140.0, 196.0);
            return (w, h);
        }
        let mut w = ISLAND_COMPACT_W_DIP * scale;
        let h = ISLAND_COMPACT_H_DIP * scale;
        if self.config.dock_mode == IslandDockMode::TopMenubarFusion
            && let Some(safe_w) = self.menubar_safe_width_dip
            && safe_w.is_finite()
        {
            w = w.min(safe_w.max(ISLAND_COMPACT_MIN_W_DIP.min(safe_w.max(48.0))));
        }
        (w.max(48.0), h.max(24.0))
    }

    /// Computes the expanded interactive card `(width, height)` in DIP.
    #[inline]
    pub fn expanded_size_dip(&self) -> (f32, f32) {
        let scale = self.effective_scale();
        let v2_any = self.v2.enable_shelf_clip
            || self.v2.enable_mail
            || self.v2.enable_daily
            || self.v2.enable_ai
            || self.v2.enable_performance
            || self.v2.enable_devices;
        if v2_any {
            (436.0 * scale, 224.0 * scale)
        } else {
            (ISLAND_EXPANDED_W_DIP * scale, ISLAND_EXPANDED_H_DIP * scale)
        }
    }

    /// Computes the current capsule/card `[x, y, w, h]` inside `(canvas_w, canvas_h)` DIPs.
    pub fn current_capsule_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> [f32; 4] {
        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let (w, h) = if self.phase == IslandPhase::HiddenEdge && self.edge_reveal.value() <= 0.05 {
            if self.config.dock_mode.is_vertical() {
                (ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EDGE_STRIP_LONG_DIP)
            } else {
                (ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP)
            }
        } else {
            let (compact_w, compact_h) = self.compact_size_dip();
            let (exp_w, exp_h) = self.expanded_size_dip();
            let t = self.expand_progress.value().clamp(0.0, 1.0);
            (
                lerp(compact_w, exp_w, t).min(cw),
                lerp(compact_h, exp_h, t).min(ch),
            )
        };

        if self.config.shape_style.is_edge_notch() {
            let x = match self.config.dock_mode {
                IslandDockMode::LeftVertical => 0.0,
                IslandDockMode::RightVertical => (cw - w).max(0.0),
                IslandDockMode::TopMenubarFusion
                | IslandDockMode::TopFloating
                | IslandDockMode::BottomEdge => match self.config.horizontal_align {
                    IslandAlign::Center => ((cw - w) * 0.5).max(16.0).min((cw - w).max(0.0)),
                    IslandAlign::Left => 18.0_f32.min((cw - w).max(0.0)),
                    IslandAlign::Right => (cw - w - 18.0).max(0.0),
                },
            };
            let y = match self.config.dock_mode {
                IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => 0.0,
                IslandDockMode::BottomEdge => (ch - h).max(0.0),
                IslandDockMode::LeftVertical | IslandDockMode::RightVertical => {
                    ((ch - h) * 0.5).max(0.0)
                }
            };
            return [x, y, w, h];
        }

        let x = match self.config.dock_mode {
            IslandDockMode::LeftVertical => ISLAND_EDGE_INSET_DIP,
            IslandDockMode::RightVertical => (cw - w - ISLAND_EDGE_INSET_DIP).max(0.0),
            IslandDockMode::TopMenubarFusion
            | IslandDockMode::TopFloating
            | IslandDockMode::BottomEdge => match self.config.horizontal_align {
                IslandAlign::Center => ((cw - w) * 0.5).max(0.0),
                IslandAlign::Left => ISLAND_EDGE_INSET_DIP.min((cw - w).max(0.0)),
                IslandAlign::Right => (cw - w - ISLAND_EDGE_INSET_DIP).max(0.0),
            },
        };
        let y = match self.config.dock_mode {
            IslandDockMode::TopMenubarFusion => 4.0,
            IslandDockMode::TopFloating => ISLAND_EDGE_INSET_DIP,
            IslandDockMode::BottomEdge => (ch - h - ISLAND_EDGE_INSET_DIP).max(0.0),
            IslandDockMode::LeftVertical | IslandDockMode::RightVertical => {
                ((ch - h) * 0.5).max(0.0)
            }
        };
        [x, y, w, h]
    }

    fn set_phase(&mut self, next: IslandPhase) -> bool {
        if self.phase == next {
            return false;
        }
        self.phase = next;
        if let Some(cb) = &self.callbacks.on_phase_changed {
            cb(next);
        }
        true
    }

    fn apply_expand_target(&mut self, target: f32) {
        if target > 0.5 {
            self.expand_progress
                .set_apple_params(ISLAND_EXPAND_RESPONSE_S, ISLAND_EXPAND_DAMPING);
        } else {
            self.expand_progress
                .set_apple_params(ISLAND_COLLAPSE_RESPONSE_S, 1.0);
        }
        self.expand_progress
            .set_target_with_motion(target, self.reduce_motion);
    }

    fn apply_bridge_opacity_target(&mut self, target: f32) {
        let response = if self.reduce_motion {
            ISLAND_REDUCE_MOTION_FADE_RESPONSE_S
        } else {
            ISLAND_BRIDGE_RESPONSE_S
        };
        self.bridge_opacity.set_apple_params(response, 1.0);
        self.bridge_opacity.set_target(target.clamp(0.0, 1.0));
    }

    /// Handles pointer entering the island capsule or edge strip.
    pub fn on_pointer_enter(&mut self) {
        self.pointer_inside = true;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        if self.phase == IslandPhase::HiddenEdge {
            self.set_phase(IslandPhase::Compact);
            self.edge_reveal
                .set_target_with_motion(1.0, self.reduce_motion);
        }
        if self.phase == IslandPhase::Compact
            && self.config.expand_trigger == IslandExpandTrigger::Hover
        {
            let delay = self.config.hover_expand_delay_ms.clamp(100, 800) as f32 / 1000.0;
            self.hover_timer_secs = Some(delay);
        }
    }

    /// Handles pointer leaving the island capsule or expanded card.
    pub fn on_pointer_leave(&mut self) {
        self.pointer_inside = false;
        self.hover_timer_secs = None;
        if self.phase == IslandPhase::Expanded && !self.keep_expanded {
            self.collapse();
        }
        if !self.keep_expanded {
            self.arm_auto_hide_if_enabled();
        }
    }

    /// Toggles between [`IslandPhase::Compact`] and [`IslandPhase::Expanded`].
    pub fn toggle_expand(&mut self) {
        self.hover_timer_secs = None;
        if self.phase == IslandPhase::Expanded {
            self.collapse();
            return;
        }
        self.auto_hide_timer_secs = None;
        self.edge_reveal
            .set_target_with_motion(1.0, self.reduce_motion);
        self.set_phase(IslandPhase::Expanded);
        self.apply_expand_target(1.0);
    }

    /// Collapses back to [`IslandPhase::Compact`].
    pub fn collapse(&mut self) {
        self.hover_timer_secs = None;
        if self.phase == IslandPhase::Expanded {
            self.set_phase(IslandPhase::Compact);
        }
        self.apply_expand_target(0.0);
        if !self.pointer_inside {
            self.arm_auto_hide_if_enabled();
        }
    }

    /// Temporarily wakes the island from [`IslandPhase::HiddenEdge`] for `secs` seconds.
    pub fn wake_temporarily(&mut self, secs: f32) {
        let dur = if secs.is_finite() { secs.max(0.1) } else { 3.0 };
        if self.phase == IslandPhase::HiddenEdge {
            self.return_to_hidden_after_wake = true;
            self.set_phase(IslandPhase::Compact);
            self.edge_reveal
                .set_target_with_motion(1.0, self.reduce_motion);
        }
        self.auto_hide_timer_secs = None;
        self.wake_banner_timer_secs = Some(
            self.wake_banner_timer_secs
                .map_or(dur, |prev| prev.max(dur)),
        );
    }

    /// Displays a transient system HUD alert, waking cleanly from [`IslandPhase::HiddenEdge`]
    /// for `hud.expires_in_secs` and falling back once expired.
    pub fn trigger_system_hud(&mut self, mut hud: IslandSystemHudActivity) {
        let expires = if hud.expires_in_secs.is_finite() {
            hud.expires_in_secs.clamp(0.5, 15.0)
        } else {
            3.0
        };
        hud.expires_in_secs = expires;
        self.system_hud = Some(hud);
        if self.config.show_system_hud {
            self.wake_temporarily(expires);
        }
    }

    /// Enters [`IslandPhase::BridgingMerge`] for `widget_id` starting at `start_rect_dip`.
    pub fn begin_detach_drag(&mut self, widget_id: String, start_rect_dip: [f32; 4]) {
        self.hover_timer_secs = None;
        self.auto_hide_timer_secs = None;
        self.apply_expand_target(0.0);
        self.edge_reveal
            .set_target_with_motion(1.0, self.reduce_motion);
        let spring = Spring2D::from_apple(
            [start_rect_dip[0], start_rect_dip[1]],
            ISLAND_DETACH_SPRING_RESPONSE_S,
            ISLAND_DETACH_SPRING_DAMPING,
        )
        .dip();
        self.bridge_drag = Some(IslandBridgeDragState {
            widget_id,
            detached_rect_dip: start_rect_dip,
            gap_dip: 0.0,
            bridge_t: 1.0,
            spring,
        });
        self.set_phase(IslandPhase::BridgingMerge);
        self.apply_bridge_opacity_target(1.0);
    }

    /// Updates detached capsule position & gap with strict `64 DIP` activate / `80 DIP` release
    /// hysteresis for the GPU liquid merge bridge.
    pub fn update_bridge_proximity(&mut self, detached_rect_dip: [f32; 4], gap_dip: f32) {
        let safe_gap = if gap_dip.is_finite() {
            gap_dip.max(0.0)
        } else {
            f32::INFINITY
        };
        let currently_bridging = self.phase == IslandPhase::BridgingMerge;
        let next_bridging = if currently_bridging {
            safe_gap <= ISLAND_BRIDGE_RELEASE_GAP_DIP
        } else {
            safe_gap <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP
        };
        let bridge_t = if next_bridging {
            ((ISLAND_BRIDGE_RELEASE_GAP_DIP - safe_gap) / ISLAND_BRIDGE_RELEASE_GAP_DIP)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };
        let reduce_motion = self.reduce_motion;
        if let Some(drag) = &mut self.bridge_drag {
            drag.detached_rect_dip = detached_rect_dip;
            drag.gap_dip = safe_gap;
            drag.bridge_t = bridge_t;
            drag.spring
                .set_target_with_motion([detached_rect_dip[0], detached_rect_dip[1]], reduce_motion);
        }
        if next_bridging {
            self.set_phase(IslandPhase::BridgingMerge);
            self.apply_bridge_opacity_target(1.0);
        } else {
            self.set_phase(IslandPhase::DraggingDetach);
            self.apply_bridge_opacity_target(0.0);
        }
    }

    /// Completes an active detach/merge drag. Returns `true` if merged back into the main island,
    /// or `false` if detached as a standalone floating island.
    pub fn finish_detach_drag(&mut self) -> bool {
        let merged = self.phase == IslandPhase::BridgingMerge;
        if let Some(drag) = self.bridge_drag.take() {
            if merged {
                if let Some(cb) = &self.callbacks.on_merge_module {
                    cb(drag.widget_id);
                }
            } else if let Some(cb) = &self.callbacks.on_detach_module {
                cb(
                    drag.widget_id,
                    [drag.detached_rect_dip[0], drag.detached_rect_dip[1]],
                );
            }
        }
        self.set_phase(IslandPhase::Compact);
        self.apply_bridge_opacity_target(0.0);
        if !self.pointer_inside {
            self.arm_auto_hide_if_enabled();
        }
        merged
    }

    fn arm_auto_hide_if_enabled(&mut self) {
        if self.config.auto_hide && self.phase == IslandPhase::Compact && !self.pointer_inside {
            self.auto_hide_timer_secs = Some(self.config.auto_hide_delay_secs.clamp(2, 30) as f32);
        }
    }

    fn step_timers(&mut self, dt: f32) -> bool {
        let mut structure_changed = false;
        if let Some(rem) = self.hover_timer_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.hover_timer_secs = None;
                if self.pointer_inside && self.phase == IslandPhase::Compact {
                    structure_changed |= self.set_phase(IslandPhase::Expanded);
                    self.apply_expand_target(1.0);
                }
            }
        }
        if let Some(hud) = self.system_hud.as_mut() {
            hud.expires_in_secs -= dt;
            if hud.expires_in_secs <= 0.0 {
                self.system_hud = None;
                structure_changed = true;
            }
        }
        if let Some(rem) = self.wake_banner_timer_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.wake_banner_timer_secs = None;
                if self.return_to_hidden_after_wake && !self.pointer_inside {
                    self.return_to_hidden_after_wake = false;
                    structure_changed |= self.set_phase(IslandPhase::HiddenEdge);
                    self.edge_reveal
                        .set_target_with_motion(0.0, self.reduce_motion);
                } else {
                    self.arm_auto_hide_if_enabled();
                }
            }
        }
        if let Some(rem) = self.auto_hide_timer_secs.as_mut() {
            *rem -= dt;
            if *rem <= 0.0 {
                self.auto_hide_timer_secs = None;
                if self.config.auto_hide
                    && !self.pointer_inside
                    && self.phase == IslandPhase::Compact
                    && self.wake_banner_timer_secs.is_none()
                {
                    structure_changed |= self.set_phase(IslandPhase::HiddenEdge);
                    self.edge_reveal
                        .set_target_with_motion(0.0, self.reduce_motion);
                }
            }
        }
        structure_changed
    }

    fn step_springs(&mut self, dt: f32) -> (bool, bool) {
        let rm = self.reduce_motion;
        let mut needs_frame = false;
        let mut structure_changed = false;

        if self.expand_progress.is_animating() {
            let prev = self.expand_progress.value();
            self.expand_progress.step_with_motion(dt, rm);
            structure_changed |= (self.expand_progress.value() - prev).abs() > 1e-4;
            needs_frame |= self.expand_progress.is_animating();
        }
        if self.edge_reveal.is_animating() {
            let prev = self.edge_reveal.value();
            self.edge_reveal.step_with_motion(dt, rm);
            structure_changed |= (self.edge_reveal.value() - prev).abs() > 1e-4;
            needs_frame |= self.edge_reveal.is_animating();
        }
        if self.bridge_opacity.is_animating() {
            let prev = self.bridge_opacity.value();
            self.bridge_opacity.step_unit_clamped(dt);
            structure_changed |= (self.bridge_opacity.value() - prev).abs() > 1e-4;
            needs_frame |= self.bridge_opacity.is_animating();
        }
        if let Some(drag) = &mut self.bridge_drag
            && (drag.spring.x.is_animating() || drag.spring.y.is_animating())
        {
            drag.spring.x.step_with_motion(dt, rm);
            drag.spring.y.step_with_motion(dt, rm);
            structure_changed = true;
            needs_frame |= drag.spring.x.is_animating() || drag.spring.y.is_animating();
        }
        (needs_frame, structure_changed)
    }

    /// Advances springs, timers, and waveform phase deterministically by `dt` seconds.
    ///
    /// Strictly zero-FPS idle: returns `needs_frame == false` and `next_wake_secs == None` when
    /// settled with no pending timers and no actively playing media waveform.
    pub fn step(&mut self, dt: f32) -> IslandStepResult {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let timer_changed = self.step_timers(dt);
        let (needs_frame, spring_changed) = self.step_springs(dt);
        let mut structure_changed = timer_changed || spring_changed;

        let media_playing = self.media.as_ref().is_some_and(|m| m.playing)
            && self.phase != IslandPhase::HiddenEdge
            && !self.reduce_motion;
        let waveform_wake_secs = if media_playing {
            self.waveform_phase = (self.waveform_phase + dt * std::f32::consts::TAU * 1.4)
                % std::f32::consts::TAU;
            structure_changed = true;
            // Keep full 120fps while springs are animating; pace steady ambient waveform bars to
            // 30 Hz once all springs settle so idle media playback uses ~75% less CPU/GPU work.
            Some(1.0 / 30.0)
        } else {
            None
        };

        let next_wake_secs = if needs_frame {
            None
        } else {
            min_positive_timer([
                self.hover_timer_secs,
                self.auto_hide_timer_secs,
                self.wake_banner_timer_secs,
                self.system_hud.as_ref().map(|h| h.expires_in_secs),
                waveform_wake_secs,
            ])
        };

        IslandStepResult {
            needs_frame,
            next_wake_secs,
            structure_changed,
        }
    }
}

/// Strict zero-FPS Rune poll driver for [`NanoIslandState`].
pub fn nano_island_poll(s: &mut NanoIslandState, now: f64, tx: &mut Tx) -> bool {
    let dt = match s.last_poll_now {
        Some(prev) if now > prev => (now - prev).clamp(0.0, 0.25) as f32,
        _ => 0.0,
    };
    s.last_poll_now = Some(now);

    let res = s.step(dt);
    if res.needs_frame {
        tx.wake_after(Duration::ZERO);
    } else if let Some(rem) = res.next_wake_secs {
        tx.wake_at(now + f64::from(rem).max(1.0 / 360.0));
    } else {
        s.last_poll_now = None;
    }
    res.structure_changed
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn min_positive_timer(timers: [Option<f32>; 5]) -> Option<f32> {
    timers
        .into_iter()
        .flatten()
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(None, |acc: Option<f32>, v| {
            Some(acc.map_or(v, |cur| cur.min(v)))
        })
}

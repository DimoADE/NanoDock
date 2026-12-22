//! Pure declarative state machine, page catalog/order filtering, and bridge interaction
//! transitions for NanoIsland.

use std::collections::HashMap;

use macos_kit::{Spring1D, Spring2D};
use rune::Key;

use crate::i18n::UiLocale;

pub use super::model::*;
pub use super::motion::nano_island_poll;

use super::motion::{
    ISLAND_BRIDGE_RESPONSE_S, ISLAND_COLLAPSE_RESPONSE_S, ISLAND_DETACH_SPRING_DAMPING,
    ISLAND_DETACH_SPRING_RESPONSE_S, ISLAND_EXPAND_DAMPING, ISLAND_EXPAND_RESPONSE_S,
};

/// Complete declarative state for the main NanoIsland surface.
#[derive(Clone, Debug)]
pub struct NanoIslandState {
    pub config: NanoIslandConfig,
    pub v2: NanoIslandV2Config,
    pub hub: shell_island_core::IslandHubSnapshot,
    pub enabled_catalog_cards: Vec<String>,
    pub actually_flush: bool,
    pub plugin_instance_ids: HashMap<String, u64>,
    pub alert_pulse_phase: f32,
    pub keep_expanded: bool,
    pub oled_shift_dip: (f32, f32),
    pub locale: UiLocale,
    pub dark_mode: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    /// Glass/Frosted surface blur percentage (default `100`), shared identically with detached windows.
    pub blur_percent: u32,
    pub phase: IslandPhase,
    pub expand_progress: Spring1D,
    pub edge_reveal: Spring1D,
    pub bridge_opacity: Spring1D,
    pub hover_timer_secs: Option<f32>,
    /// Daozai-aligned debounce timer before collapsing an unpinned expanded card on pointer exit.
    pub leave_delay_secs: Option<f32>,
    pub auto_hide_timer_secs: Option<f32>,
    pub wake_banner_timer_secs: Option<f32>,
    pub expand_grace_secs: f32,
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
    pub(super) last_poll_now: Option<f64>,
    last_wheel_flip_at: Option<f64>,
    pub(super) return_to_hidden_after_wake: bool,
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
            enabled_catalog_cards: Vec::new(),
            actually_flush: true,
            plugin_instance_ids: HashMap::new(),
            alert_pulse_phase: 0.0,
            keep_expanded: false,
            oled_shift_dip: (0.0, 0.0),
            locale: UiLocale::ZhCn,
            dark_mode: true,
            reduce_transparency: false,
            reduce_motion: false,
            blur_percent: 100,
            phase: IslandPhase::Compact,
            expand_progress: Spring1D::from_apple(
                0.0,
                ISLAND_EXPAND_RESPONSE_S,
                ISLAND_EXPAND_DAMPING,
            ),
            edge_reveal: Spring1D::critically_damped(1.0, ISLAND_COLLAPSE_RESPONSE_S),
            bridge_opacity: Spring1D::critically_damped(0.0, ISLAND_BRIDGE_RESPONSE_S),
            hover_timer_secs: None,
            leave_delay_secs: None,
            auto_hide_timer_secs,
            wake_banner_timer_secs: None,
            expand_grace_secs: 0.0,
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

    #[inline]
    pub(super) fn has_any_v2_module(&self) -> bool {
        self.v2.enable_shelf_clip
            || self.v2.enable_mail
            || self.v2.enable_daily
            || self.v2.enable_ai
            || self.v2.enable_performance
            || self.v2.enable_devices
    }

    /// Returns `true` when `card_id` is enabled in `enabled_catalog_cards` (empty list allows all).
    #[inline]
    pub fn is_catalog_card_enabled(&self, card_id: &str) -> bool {
        self.enabled_catalog_cards.is_empty()
            || self
                .enabled_catalog_cards
                .iter()
                .any(|id| id.eq_ignore_ascii_case(card_id))
    }

    fn catalog_allows_page(&self, page_id: &str) -> bool {
        if self.enabled_catalog_cards.is_empty() {
            return true;
        }
        let ids: &[&str] = match page_id {
            ISLAND_PAGE_MEDIA => &["basic.music", ISLAND_PAGE_MEDIA],
            ISLAND_PAGE_SHELF_CLIP => &["util.shelf", "util.clipboard", ISLAND_PAGE_SHELF_CLIP],
            ISLAND_PAGE_MAIL => &[
                "mail.gmail",
                "mail.qq",
                "mail.netease",
                "mail.outlook",
                "mail.otp",
                ISLAND_PAGE_MAIL,
            ],
            ISLAND_PAGE_DAILY => &[
                "basic.pomodoro",
                "basic.alarm",
                "basic.calendar",
                "daily.health",
                "sched.calendar",
                "sched.todos",
                "sched.feishu",
                "sched.dingtalk",
                "sched.wecom",
                ISLAND_PAGE_DAILY,
            ],
            ISLAND_PAGE_AI => &[
                "ai.quota",
                "ai.tokens",
                "ai.chatgpt",
                "ai.claude",
                "ai.antigravity",
                "ai.dimo",
                ISLAND_PAGE_AI,
            ],
            ISLAND_PAGE_PERFORMANCE => &[
                "util.hardware",
                "perf.ports",
                "ctrl.wifi",
                ISLAND_PAGE_PERFORMANCE,
            ],
            ISLAND_PAGE_DEVICES => &[
                "msg.qq",
                "msg.wechat",
                "msg.feishu",
                "msg.wecom",
                "msg.dingtalk",
                "ctrl.bluetooth",
                "devices.privacy",
                ISLAND_PAGE_DEVICES,
            ],
            ISLAND_PAGE_NETWORK => &["ctrl.wifi", ISLAND_PAGE_NETWORK],
            _ => return true,
        };
        ids.iter().any(|id| self.is_catalog_card_enabled(id))
    }

    fn catalog_allows_plugin(&self, widget_id: &str) -> bool {
        if self.enabled_catalog_cards.is_empty() {
            return true;
        }
        let linked = match widget_id.to_ascii_lowercase().as_str() {
            "desk_hub" => Some("basic.music"),
            "focus_pomodoro" => Some("basic.pomodoro"),
            "world_clock" => Some("basic.alarm"),
            "holidays_countdown" => Some("basic.calendar"),
            "weather_air" => Some("basic.weather"),
            "quick_translate" => Some("util.clipboard"),
            "system_pulse" => Some("util.hardware"),
            _ => None,
        };
        match linked {
            Some(card_id) => {
                self.is_catalog_card_enabled(card_id) || self.is_catalog_card_enabled(widget_id)
            }
            None => true,
        }
    }

    /// Hot-applies updated [`NanoIslandConfig`] while keeping `auto_hide` timers and
    /// `HiddenEdge` recovery immediately consistent at runtime.
    pub fn apply_config(&mut self, next: NanoIslandConfig) {
        let prev_auto_hide = self.config.auto_hide;
        let prev_delay = self.config.auto_hide_delay_secs;
        self.config = next;

        if self.config.auto_hide {
            let delay_changed = prev_delay != self.config.auto_hide_delay_secs;
            if (!prev_auto_hide || delay_changed)
                && self.phase == IslandPhase::Compact
                && !self.pointer_inside
                && !self.keep_expanded
                && self.wake_banner_timer_secs.is_none()
            {
                self.auto_hide_timer_secs =
                    Some(self.config.auto_hide_delay_secs.clamp(2, 30) as f32);
            }
        } else {
            self.auto_hide_timer_secs = None;
            self.return_to_hidden_after_wake = false;
            if self.phase == IslandPhase::HiddenEdge {
                self.set_phase(IslandPhase::Compact);
                self.edge_reveal
                    .set_target_with_motion(1.0, self.reduce_motion);
            }
        }
    }

    /// Silently cancels any in-flight liquid bridge visual state without firing `on_detach_module`
    /// or `on_merge_module`.
    pub fn cancel_bridge_visual(&mut self) {
        self.bridge_drag = None;
        self.bridge_opacity.snap(0.0);
        if matches!(
            self.phase,
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
        ) {
            self.phase = IslandPhase::Compact;
        }
    }

    /// Resets transient runtime state, timers, and springs cleanly when NanoIsland is disabled.
    pub fn reset_for_disable(&mut self) {
        self.bridge_drag = None;
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.wake_banner_timer_secs = None;
        self.expand_grace_secs = 0.0;
        self.pointer_inside = false;
        self.keep_expanded = false;
        self.media = None;
        self.network = None;
        self.system_hud = None;
        self.return_to_hidden_after_wake = false;
        self.last_poll_now = None;
        self.last_wheel_flip_at = None;
        self.waveform_phase = 0.0;
        self.alert_pulse_phase = 0.0;
        self.phase = IslandPhase::Compact;
        self.expand_progress.snap(0.0);
        self.edge_reveal.snap(1.0);
        self.bridge_opacity.snap(0.0);
    }

    /// Pauses hover-expand and auto-hide timers during an active main-island edge drag, and
    /// re-arms auto-hide cleanly when the drag finishes.
    pub fn set_main_dragging(&mut self, dragging: bool) {
        if dragging {
            self.hover_timer_secs = None;
            self.auto_hide_timer_secs = None;
        } else if !self.pointer_inside && !self.keep_expanded {
            self.arm_auto_hide_if_enabled();
        }
    }

    /// Returns the ordered carousel page IDs currently active on NanoIsland (respecting
    /// `v2.page_order` consistently, `enabled_catalog_cards`, and mounted plugin cards).
    /// Always returns at least one page (`ISLAND_PAGE_MEDIA`).
    pub fn available_page_ids(&self) -> Vec<String> {
        let mut pages = Vec::with_capacity(8 + self.mounted_cards.len());
        let order: Vec<String> = if self.v2.page_order.is_empty() {
            shell_island_core::DEFAULT_PAGE_ORDER
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        } else {
            self.v2.page_order.clone()
        };

        for id in order {
            let enabled = match id.as_str() {
                ISLAND_PAGE_MEDIA => {
                    (self.config.show_media_lyrics || self.media.is_some())
                        && self.catalog_allows_page(ISLAND_PAGE_MEDIA)
                }
                ISLAND_PAGE_SHELF_CLIP => {
                    self.v2.enable_shelf_clip && self.catalog_allows_page(ISLAND_PAGE_SHELF_CLIP)
                }
                ISLAND_PAGE_MAIL => {
                    self.v2.enable_mail && self.catalog_allows_page(ISLAND_PAGE_MAIL)
                }
                ISLAND_PAGE_DAILY => {
                    self.v2.enable_daily && self.catalog_allows_page(ISLAND_PAGE_DAILY)
                }
                ISLAND_PAGE_AI => self.v2.enable_ai && self.catalog_allows_page(ISLAND_PAGE_AI),
                ISLAND_PAGE_PERFORMANCE => {
                    self.v2.enable_performance
                        && self.catalog_allows_page(ISLAND_PAGE_PERFORMANCE)
                }
                ISLAND_PAGE_DEVICES => {
                    self.v2.enable_devices && self.catalog_allows_page(ISLAND_PAGE_DEVICES)
                }
                ISLAND_PAGE_NETWORK => {
                    self.config.show_network_speed && self.catalog_allows_page(ISLAND_PAGE_NETWORK)
                }
                other => {
                    self.mounted_cards.iter().any(|c| c.widget_id == other)
                        && self.catalog_allows_plugin(other)
                }
            };
            if enabled && !pages.iter().any(|p| p == &id) {
                pages.push(id);
            }
        }

        if (self.config.show_media_lyrics || self.media.is_some())
            && self.catalog_allows_page(ISLAND_PAGE_MEDIA)
            && !pages.iter().any(|p| p == ISLAND_PAGE_MEDIA)
        {
            pages.push(ISLAND_PAGE_MEDIA.to_owned());
        }
        if self.config.show_network_speed
            && self.catalog_allows_page(ISLAND_PAGE_NETWORK)
            && !pages.iter().any(|p| p == ISLAND_PAGE_NETWORK)
        {
            pages.push(ISLAND_PAGE_NETWORK.to_owned());
        }
        for card in &self.mounted_cards {
            if !card.widget_id.is_empty()
                && self.catalog_allows_plugin(&card.widget_id)
                && !pages.iter().any(|id| id == &card.widget_id)
            {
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
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        self.keep_expanded = !self.keep_expanded;
        if self.keep_expanded && self.phase != IslandPhase::Expanded {
            self.toggle_expand();
        }
    }

    /// Validates `page_id` against [`Self::available_page_ids`], selects it when available, clears
    /// pending wake auto-hide timers, and expands the island unless a bridge drag is in flight.
    pub fn open_page_and_expand(&mut self, page_id: &str) -> bool {
        if self.bridge_drag.is_some()
            || matches!(
                self.phase,
                IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
            )
        {
            return false;
        }
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        let pages = self.available_page_ids();
        let matched = pages.iter().any(|id| id == page_id);
        if matched {
            self.active_tab_widget_id = Some(page_id.to_owned());
        }
        if self.phase != IslandPhase::Expanded {
            self.toggle_expand();
        }
        matched
    }

    /// Replaces the live aggregated v2 snapshot pushed from `shell-app`'s `ModuleHub`.
    pub fn set_hub_snapshot(&mut self, snapshot: shell_island_core::IslandHubSnapshot) {
        self.hub = snapshot;
    }

    /// Dispatches a modular v2 action locally (for instant optimistic tab/pin feedback) and
    /// forwards it to the host `ModuleHub` via `callbacks.on_hub_action`.
    pub fn dispatch_hub_action(&mut self, action: shell_island_core::IslandAction) {
        use shell_island_core::{
            AiAction, DailyAction, IslandAction, MailAction, SenseAction, ShelfAction,
        };
        match &action {
            IslandAction::ToggleKeepExpanded => self.toggle_keep_expanded(),
            IslandAction::Shelf(ShelfAction::SwitchTab(tab)) => self.hub.shelf.active_tab = *tab,
            IslandAction::Mail(MailAction::SetFilter(f)) => self.hub.mail.filter = *f,
            IslandAction::Daily(DailyAction::SetSubTab(tab)) => {
                self.hub.daily.active_subtab = *tab;
            }
            IslandAction::Ai(AiAction::SetSubTab(tab)) => self.hub.ai.active_subtab = *tab,
            IslandAction::Sense(SenseAction::SetPerfSubTab(tab)) => {
                self.hub.perf.active_subtab = *tab;
            }
            IslandAction::Sense(SenseAction::SetDevicesSubTab(tab)) => {
                self.hub.devices.active_subtab = *tab;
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

    /// Resolves the active carousel page ID against [`Self::available_page_ids`].
    pub fn active_page_id(&self) -> String {
        let pages = self.available_page_ids();
        if let Some(active) = &self.active_tab_widget_id
            && pages.iter().any(|id| id == active)
        {
            return active.clone();
        }
        pages
            .into_iter()
            .next()
            .unwrap_or_else(|| ISLAND_PAGE_MEDIA.to_owned())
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

    pub(super) fn set_phase(&mut self, next: IslandPhase) -> bool {
        if self.phase == next {
            return false;
        }
        self.phase = next;
        if let Some(cb) = &self.callbacks.on_phase_changed {
            cb(next);
        }
        true
    }

    /// Handles pointer entering the island capsule or edge strip.
    pub fn on_pointer_enter(&mut self) {
        self.pointer_inside = true;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        if self.phase == IslandPhase::HiddenEdge {
            self.set_phase(IslandPhase::Compact);
            self.edge_reveal
                .set_target_with_motion(1.0, self.reduce_motion);
        }
        if self.phase == IslandPhase::Compact
            && self.bridge_drag.is_none()
            && self.config.expand_trigger == IslandExpandTrigger::Hover
        {
            let delay = self.config.hover_expand_delay_ms.clamp(100, 800) as f32 / 1000.0;
            self.hover_timer_secs = Some(delay);
        }
    }

    /// Wakes a hidden-edge island cleanly when the host detects cursor proximity along the edge.
    pub fn wake_from_edge_proximity(&mut self) -> bool {
        if self.phase != IslandPhase::HiddenEdge || self.bridge_drag.is_some() {
            return false;
        }
        self.pointer_inside = true;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        self.set_phase(IslandPhase::Compact);
        self.edge_reveal
            .set_target_with_motion(1.0, self.reduce_motion);
        if self.config.expand_trigger == IslandExpandTrigger::Hover {
            let delay = self.config.hover_expand_delay_ms.clamp(100, 800) as f32 / 1000.0;
            self.hover_timer_secs = Some(delay);
        }
        true
    }

    /// Immediately collapses an unpinned expanded island when external focus is lost (e.g. click
    /// outside or foreground window change).
    pub fn collapse_from_external_focus_loss(&mut self) -> bool {
        if self.phase != IslandPhase::Expanded
            || self.keep_expanded
            || self.bridge_drag.is_some()
        {
            return false;
        }
        self.pointer_inside = false;
        self.leave_delay_secs = None;
        self.expand_grace_secs = 0.0;
        self.collapse();
        true
    }

    /// Synchronizes host-sampled cursor presence against the island hit rect using Daozai's
    /// 120ms leave-debounce so missed `WM_MOUSELEAVE` events can never strand the card open.
    pub fn sync_external_cursor_presence(&mut self, inside_island: bool, _now_secs: f64) -> bool {
        if self.bridge_drag.is_some() {
            return false;
        }
        match self.phase {
            IslandPhase::Expanded => {
                if self.keep_expanded {
                    let changed = self.leave_delay_secs.take().is_some();
                    self.pointer_inside = inside_island;
                    return changed;
                }
                if inside_island {
                    let changed = !self.pointer_inside || self.leave_delay_secs.is_some();
                    self.pointer_inside = true;
                    self.leave_delay_secs = None;
                    self.auto_hide_timer_secs = None;
                    changed
                } else if self.leave_delay_secs.is_none() {
                    self.leave_delay_secs = Some(ISLAND_LEAVE_DELAY_SECS);
                    true
                } else {
                    false
                }
            }
            IslandPhase::Compact => {
                if inside_island && !self.pointer_inside {
                    self.on_pointer_enter();
                    true
                } else if !inside_island && self.pointer_inside {
                    self.on_pointer_leave();
                    true
                } else {
                    false
                }
            }
            IslandPhase::HiddenEdge => {
                if inside_island {
                    self.wake_from_edge_proximity()
                } else {
                    false
                }
            }
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge => false,
        }
    }

    /// Handles pointer leaving from a declarative Rune element's `on_hover_change(false)` handler.
    /// During the brief post-expand window-resize grace window, ignores stale client-coordinate
    /// leave notifications caused by the HWND growing/shifting underneath a stationary cursor.
    pub fn on_ui_hover_leave(&mut self) {
        if self.phase == IslandPhase::Expanded && self.expand_grace_secs > 0.0 {
            return;
        }
        self.on_pointer_leave();
    }

    /// Handles pointer leaving the island capsule or expanded card.
    pub fn on_pointer_leave(&mut self) {
        self.pointer_inside = false;
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.expand_grace_secs = 0.0;
        if self.phase == IslandPhase::Expanded && !self.keep_expanded {
            self.collapse();
        }
        if !self.keep_expanded {
            self.arm_auto_hide_if_enabled();
        }
    }

    /// Toggles between [`IslandPhase::Compact`] and [`IslandPhase::Expanded`].
    /// Ignored while an active bridge drag or liquid-bridge handoff animation is in flight.
    pub fn toggle_expand(&mut self) {
        if self.bridge_drag.is_some()
            || matches!(
                self.phase,
                IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
            )
        {
            return;
        }
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        if self.phase == IslandPhase::Expanded {
            self.collapse();
            return;
        }
        self.auto_hide_timer_secs = None;
        self.expand_grace_secs = 0.28;
        self.edge_reveal
            .set_target_with_motion(1.0, self.reduce_motion);
        self.set_phase(IslandPhase::Expanded);
        self.apply_expand_target(1.0);
    }

    /// Collapses back to [`IslandPhase::Compact`].
    pub fn collapse(&mut self) {
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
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
        self.begin_detach_drag_anchored(widget_id, start_rect_dip, None);
    }

    /// Enters [`IslandPhase::BridgingMerge`] with an optional anchored `main_rect_dip` inside an
    /// expanded cross-window bridge canvas so the main capsule stays pixel-locked.
    pub fn begin_detach_drag_anchored(
        &mut self,
        widget_id: String,
        start_rect_dip: [f32; 4],
        main_rect_dip: Option<[f32; 4]>,
    ) {
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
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
            main_rect_dip,
            gap_dip: 0.0,
            bridge_t: 1.0,
            spring,
            auto_anim: None,
            detach_dispatched: false,
            handoff_hold_secs: None,
        });
        self.set_phase(IslandPhase::BridgingMerge);
        self.apply_bridge_opacity_target(1.0);
    }

    /// Launches a smooth spring-choreographed Liquid Bridge detachment out of `main_rect_dip`
    /// toward `target_xy_dip` (`detached_size_dip`), stretching and cleanly snapping the metaball
    /// neck before invoking `callbacks.on_detach_module`.
    pub fn start_animated_detach(
        &mut self,
        widget_id: String,
        main_rect_dip: [f32; 4],
        target_xy_dip: [f32; 2],
        detached_size_dip: (f32, f32),
    ) {
        let start_x = main_rect_dip[0] + (main_rect_dip[2] - detached_size_dip.0) * 0.5;
        let start_y = main_rect_dip[1] + (main_rect_dip[3] - detached_size_dip.1) * 0.5;
        let start_rect = [start_x, start_y, detached_size_dip.0, detached_size_dip.1];
        self.begin_detach_drag_anchored(widget_id, start_rect, Some(main_rect_dip));
        self.expand_progress.snap(0.0);
        if self.reduce_motion || !self.config.enable_liquid_bridge {
            let final_rect = [
                target_xy_dip[0],
                target_xy_dip[1],
                detached_size_dip.0,
                detached_size_dip.1,
            ];
            let gap = rect_edge_gap_dip_f32(main_rect_dip, final_rect)
                .max(ISLAND_BRIDGE_RELEASE_GAP_DIP + 1.0);
            self.update_bridge_proximity(final_rect, gap);
            let _ = self.finish_detach_drag();
            return;
        }
        if let Some(drag) = &mut self.bridge_drag {
            drag.detached_rect_dip = [
                target_xy_dip[0],
                target_xy_dip[1],
                detached_size_dip.0,
                detached_size_dip.1,
            ];
            drag.spring.set_target_with_motion(target_xy_dip, false);
            drag.auto_anim = Some(IslandBridgeAutoAnim::Detaching { target_xy_dip });
        }
    }

    /// Smoothly pulls an active bridged pill into the main capsule center before finalizing merge
    /// via `callbacks.on_merge_module`.
    pub fn start_animated_merge(&mut self) -> bool {
        let main_rect =
            self.current_capsule_rect_dip(self.canvas_size_dip.0, self.canvas_size_dip.1);
        if self.reduce_motion || !self.config.enable_liquid_bridge {
            return self.finish_detach_drag();
        }
        let Some(drag) = &mut self.bridge_drag else {
            return false;
        };
        let target_xy = [
            main_rect[0] + (main_rect[2] - drag.detached_rect_dip[2]) * 0.5,
            main_rect[1] + (main_rect[3] - drag.detached_rect_dip[3]) * 0.5,
        ];
        drag.spring.set_target_with_motion(target_xy, false);
        drag.auto_anim = Some(IslandBridgeAutoAnim::Merging {
            target_xy_dip: target_xy,
        });
        self.set_phase(IslandPhase::BridgingMerge);
        self.apply_bridge_opacity_target(1.0);
        true
    }

    /// Updates the anchored `main_rect_dip` of an active bridge drag without resetting springs.
    pub fn set_bridge_main_rect(&mut self, main_rect_dip: Option<[f32; 4]>) {
        if let Some(drag) = &mut self.bridge_drag {
            drag.main_rect_dip = main_rect_dip;
        }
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
            drag.spring.set_target_with_motion(
                [detached_rect_dip[0], detached_rect_dip[1]],
                reduce_motion,
            );
        }
        if next_bridging {
            self.set_phase(IslandPhase::BridgingMerge);
            self.apply_bridge_opacity_target(1.0);
        } else {
            self.set_phase(IslandPhase::DraggingDetach);
            self.apply_bridge_opacity_target(0.0);
        }
    }

    /// Finalizes a pending detached-window handoff the exact frame the standalone detached HWND
    /// paints its first frame, clearing the held pill from the main canvas without flicker.
    pub fn complete_detached_handoff(&mut self, widget_id: &str) -> bool {
        let matches_pending = self.bridge_drag.as_ref().is_some_and(|drag| {
            drag.is_awaiting_handoff() && (widget_id.is_empty() || drag.widget_id == widget_id)
        });
        if !matches_pending {
            return false;
        }
        self.bridge_drag = None;
        self.bridge_opacity.snap(0.0);
        self.set_phase(IslandPhase::Compact);
        if !self.pointer_inside {
            self.arm_auto_hide_if_enabled();
        }
        true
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
            } else if !drag.detach_dispatched
                && let Some(cb) = &self.callbacks.on_detach_module
            {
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

    pub(super) fn arm_auto_hide_if_enabled(&mut self) {
        if self.config.auto_hide
            && self.phase == IslandPhase::Compact
            && !self.pointer_inside
            && !self.keep_expanded
            && self.bridge_drag.is_none()
        {
            self.auto_hide_timer_secs =
                Some(self.config.auto_hide_delay_secs.clamp(2, 30) as f32);
        }
    }
}

//! Pure declarative state machine, page catalog/order filtering, and bridge interaction
//! transitions for NanoIsland.

use std::collections::HashMap;

use macos_kit::Spring1D;
use rune::Key;

use nano_i18n::UiLocale;

pub use super::model::*;
pub use super::motion::nano_island_poll;

use super::motion::{
    ISLAND_ALERT_DRAG_DAMPING, ISLAND_ALERT_DRAG_RESPONSE_S, ISLAND_ALERT_REVEAL_DAMPING,
    ISLAND_ALERT_REVEAL_RESPONSE_S, ISLAND_BRIDGE_RESPONSE_S, ISLAND_EXPAND_DAMPING,
    ISLAND_EXPAND_H_DAMPING, ISLAND_EXPAND_H_RESPONSE_S, ISLAND_EXPAND_RESPONSE_S,
    ISLAND_REVEAL_DAMPING, ISLAND_REVEAL_RESPONSE_S, ISLAND_SWELL_DAMPING, ISLAND_SWELL_RESPONSE_S,
    IslandLiveMotion,
};
use super::motion_effects::IslandMotionExtras;

/// Complete declarative state for the main NanoIsland surface.
#[derive(Clone, Debug)]
pub struct NanoIslandState {
    pub config: NanoIslandConfig,
    pub v2: NanoIslandV2Config,
    pub hub: shell_island_core::IslandHubSnapshot,
    pub actually_flush: bool,
    pub plugin_instance_ids: HashMap<String, u64>,
    pub alert_pulse_phase: f32,
    /// Live horizontal swipe-to-dismiss offset (DIP) for the floating external alert banner.
    pub alert_drag_offset_x: f32,
    /// True while the pointer hovers the floating external alert banner (reveals top-right `×`).
    pub alert_hovered: bool,
    pub keep_expanded: bool,
    pub oled_shift_dip: (f32, f32),
    pub locale: UiLocale,
    pub dark_mode: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    /// Glass/Frosted surface blur percentage (default `25`, matching Dock), shared identically with detached windows.
    pub blur_percent: u32,
    /// Global Liquid Glass tint style (`true` = Tinted, `false` = Clear), matching Dock.
    pub glass_tinted: bool,
    /// Integrated / low-bandwidth GPU hint propagated from `IslandOpticalLensProbe`.
    pub low_cost_igpu: bool,
    pub phase: IslandPhase,
    pub expand_progress: Spring1D,
    /// Independent vertical expand spring (slightly softer than `expand_progress` on open for
    /// organic drop-down elasticity; critically damped in lockstep on collapse).
    pub expand_height_progress: Spring1D,
    /// Anticipatory hover-swell spring (`0.0 -> 1.0`) while hovering a compact Hover-trigger pill.
    pub hover_swell: Spring1D,
    pub edge_reveal: Spring1D,
    pub bridge_opacity: Spring1D,
    pub compact_width_spring: Spring1D,
    /// Entrance spring (`0.0 -> 1.0`) for floating external alert banners.
    pub alert_reveal: Spring1D,
    /// Horizontal swipe-dismiss spring returning released sub-threshold alert drags smoothly to `0`.
    pub alert_drag_spring: Spring1D,
    /// Whether the pointer currently hovers the expanded media progress seek bar.
    pub seek_bar_hovered: bool,
    pub resident_rotation_epoch: usize,
    pub resident_rotation_timer_secs: Option<f32>,
    pub hover_timer_secs: Option<f32>,
    /// Daozai-aligned debounce timer before collapsing an unpinned expanded card on pointer exit.
    pub leave_delay_secs: Option<f32>,
    pub auto_hide_timer_secs: Option<f32>,
    pub wake_banner_timer_secs: Option<f32>,
    pub expand_grace_secs: f32,
    pub pointer_inside: bool,
    /// True while an external OS file drag (`IDropTarget::DragEnter`..`DragLeave`/`Drop`) is
    /// hovering NanoIsland with the Drop Shelf component enabled.
    pub file_drag_hovering: bool,
    pub(super) file_drag_auto_expanded: bool,
    pub menubar_safe_width_dip: Option<f32>,
    pub active_tab_widget_id: Option<String>,
    pub show_lyrics_panel: bool,
    pub media_volume_open: bool,
    /// Toggles the compact hook installer panel on the AI Agents page.
    pub show_agent_hooks_panel: bool,
    /// Real per-process WASAPI loopback FFT levels (`[bass, low-mid, high-mid, presence]`),
    /// `None` when silent or unavailable (falls back seamlessly to synthetic waveform).
    pub live_audio_levels: Option<[f32; 4]>,
    pub todo_draft: rune::TextEdit,
    pub calendar_draft: rune::TextEdit,
    pub selected_ai_account_id: Option<String>,
    pub media: Option<IslandMediaActivity>,
    pub network: Option<IslandNetworkActivity>,
    pub system_hud: Option<IslandSystemHudActivity>,
    pub mounted_cards: Vec<IslandPluginCard>,
    pub im_app_icons: HashMap<shell_island_core::ImAppKind, rune::Pixels>,
    /// Suppresses the external IM side-wing capsule (used by the Widget Gallery preview stage so
    /// the satellite pill never occludes preview chrome while keeping user settings intact).
    pub suppress_im_side_wing: bool,
    pub bridge_drag: Option<IslandBridgeDragState>,
    pub waveform_phase: f32,
    pub canvas_size_dip: (f32, f32),
    pub compact_idle_shrunk: bool,
    pub compact_idle_elapsed_secs: f32,
    pub callbacks: IslandCallbacks,
    pub(super) last_poll_now: Option<f64>,
    last_wheel_flip_at: Option<f64>,
    pub(super) return_to_hidden_after_wake: bool,
    pub(super) live_motion: IslandLiveMotion,
    pub(crate) fx: IslandMotionExtras,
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
            actually_flush: true,
            plugin_instance_ids: HashMap::new(),
            alert_pulse_phase: 0.0,
            alert_drag_offset_x: 0.0,
            alert_hovered: false,
            keep_expanded: false,
            oled_shift_dip: (0.0, 0.0),
            locale: UiLocale::ZhCn,
            dark_mode: true,
            reduce_transparency: false,
            reduce_motion: false,
            blur_percent: shell_ui::surface_material::DEFAULT_SURFACE_BLUR_PERCENT,
            glass_tinted: true,
            low_cost_igpu: false,
            phase: IslandPhase::Compact,
            expand_progress: Spring1D::from_apple(
                0.0,
                ISLAND_EXPAND_RESPONSE_S,
                ISLAND_EXPAND_DAMPING,
            ),
            expand_height_progress: Spring1D::from_apple(
                0.0,
                ISLAND_EXPAND_H_RESPONSE_S,
                ISLAND_EXPAND_H_DAMPING,
            ),
            hover_swell: Spring1D::from_apple(
                0.0,
                ISLAND_SWELL_RESPONSE_S,
                ISLAND_SWELL_DAMPING,
            ),
            edge_reveal: Spring1D::from_apple(
                1.0,
                ISLAND_REVEAL_RESPONSE_S,
                ISLAND_REVEAL_DAMPING,
            ),
            bridge_opacity: Spring1D::critically_damped(0.0, ISLAND_BRIDGE_RESPONSE_S),
            compact_width_spring: Spring1D::from_apple(ISLAND_COMPACT_W_DIP, 0.30, 0.86).dip(),
            alert_reveal: Spring1D::from_apple(
                1.0,
                ISLAND_ALERT_REVEAL_RESPONSE_S,
                ISLAND_ALERT_REVEAL_DAMPING,
            ),
            alert_drag_spring: Spring1D::from_apple(
                0.0,
                ISLAND_ALERT_DRAG_RESPONSE_S,
                ISLAND_ALERT_DRAG_DAMPING,
            )
            .dip(),
            seek_bar_hovered: false,
            resident_rotation_epoch: 0,
            resident_rotation_timer_secs: None,
            hover_timer_secs: None,
            leave_delay_secs: None,
            auto_hide_timer_secs,
            wake_banner_timer_secs: None,
            expand_grace_secs: 0.0,
            pointer_inside: false,
            file_drag_hovering: false,
            file_drag_auto_expanded: false,
            menubar_safe_width_dip: None,
            active_tab_widget_id: None,
            show_lyrics_panel: false,
            media_volume_open: false,
            show_agent_hooks_panel: false,
            live_audio_levels: None,
            todo_draft: rune::TextEdit::default(),
            calendar_draft: rune::TextEdit::default(),
            selected_ai_account_id: None,
            media: None,
            network: None,
            system_hud: None,
            mounted_cards: Vec::new(),
            im_app_icons: HashMap::new(),
            suppress_im_side_wing: false,
            bridge_drag: None,
            waveform_phase: 0.0,
            canvas_size_dip: (420.0, 240.0),
            compact_idle_shrunk: false,
            compact_idle_elapsed_secs: 0.0,
            callbacks: IslandCallbacks::default(),
            last_poll_now: None,
            last_wheel_flip_at: None,
            return_to_hidden_after_wake: false,
            live_motion: IslandLiveMotion::default(),
            fx: IslandMotionExtras::default(),
        }
    }

    #[inline]
    pub fn effective_dark(&self) -> bool {
        self.config.color_scheme.resolve_dark(self.dark_mode)
    }

    #[inline]
    pub fn effective_scale(&self) -> f32 {
        1.0
    }

    #[inline]
    pub(super) fn has_any_v2_module(&self) -> bool {
        self.v2.enable_calendar
            || self.v2.enable_todos
            || self.v2.enable_health
            || self.v2.enable_shelf
            || self.v2.enable_clipboard
            || self.v2.enable_mail
            || self.v2.enable_ai_quota
            || self.v2.enable_ai_agents
            || self.v2.enable_performance
            || self.v2.enable_devices
            || self.v2.enable_network
            || self.v2.enable_messages
            || self.v2.enable_privacy
            || self.v2.enable_shelf_clip
            || self.v2.enable_daily
            || self.v2.enable_ai
    }

    /// Hot-applies updated [`NanoIslandConfig`] while keeping `auto_hide` timers and
    /// `HiddenEdge` recovery immediately consistent at runtime.
    pub fn apply_config(&mut self, next: NanoIslandConfig) {
        self.reset_compact_idle_shrink();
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
                self.apply_edge_reveal_target(1.0);
            }
        }
        self.sync_compact_width_target(self.reduce_motion);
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
        self.file_drag_hovering = false;
        self.file_drag_auto_expanded = false;
        self.keep_expanded = false;
        self.media = None;
        self.live_audio_levels = None;
        self.network = None;
        self.system_hud = None;
        self.return_to_hidden_after_wake = false;
        self.last_poll_now = None;
        self.last_wheel_flip_at = None;
        self.waveform_phase = 0.0;
        self.alert_pulse_phase = 0.0;
        self.alert_drag_offset_x = 0.0;
        self.alert_hovered = false;
        self.phase = IslandPhase::Compact;
        self.expand_progress.snap(0.0);
        self.expand_height_progress.snap(0.0);
        self.hover_swell.snap(0.0);
        self.edge_reveal.snap(1.0);
        self.bridge_opacity.snap(0.0);
        self.compact_width_spring.snap(ISLAND_COMPACT_W_DIP);
        self.alert_reveal.snap(1.0);
        self.alert_drag_spring.snap(0.0);
        self.seek_bar_hovered = false;
        self.fx.reset();
        self.resident_rotation_epoch = 0;
        self.resident_rotation_timer_secs = None;
        self.reset_compact_idle_shrink();
    }

    /// Pauses hover-expand and auto-hide timers during an active main-island edge drag, and
    /// re-arms auto-hide cleanly when the drag finishes.
    pub fn set_main_dragging(&mut self, dragging: bool) {
        self.fx.drag_physics.set_dragging(dragging, self.reduce_motion);
        if dragging {
            self.reset_compact_idle_shrink();
            self.hover_timer_secs = None;
            self.auto_hide_timer_secs = None;
            self.apply_hover_swell_target(0.0);
        } else if !self.pointer_inside && !self.keep_expanded {
            self.arm_auto_hide_if_enabled();
        }
    }

    /// Toggles the Daozai-style "keep expanded" pin so moving the pointer away keeps the card open.
    pub fn toggle_keep_expanded(&mut self) {
        self.reset_compact_idle_shrink();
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
        self.reset_compact_idle_shrink();
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        let canonical = if page_id == ISLAND_PAGE_SHELF_CLIP {
            ISLAND_PAGE_SHELF
        } else {
            page_id
        };
        let pages = self.available_page_ids();
        let prev_page = self.active_page_id();
        let prev_idx = pages.iter().position(|id| id == &prev_page).unwrap_or(0);
        let target_idx = pages.iter().position(|id| id == canonical);
        let matched = target_idx.is_some();
        if let Some(next_idx) = target_idx {
            self.active_tab_widget_id = Some(canonical.to_owned());
            if self.phase == IslandPhase::Expanded && prev_page != canonical {
                let dir = if next_idx >= prev_idx { 1.0 } else { -1.0 };
                self.fx
                    .page_turn
                    .start(prev_page, canonical, dir, self.reduce_motion);
            }
            self.fx
                .pagination_dots
                .sync_targets(pages.len(), next_idx, self.reduce_motion);
        }
        if self.phase != IslandPhase::Expanded {
            self.toggle_expand();
        }
        matched
    }

    /// Updates real per-process WASAPI FFT spectrum levels without cloning full media state.
    pub fn set_live_audio_levels(&mut self, levels: Option<[f32; 4]>) -> bool {
        let next = levels.map(|arr| {
            arr.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
        });
        let changed = match (self.live_audio_levels, next) {
            (None, None) => false,
            (Some(a), Some(b)) => a
                .iter()
                .zip(b.iter())
                .any(|(x, y)| (*x - *y).abs() > 0.015),
            _ => true,
        };
        if changed {
            self.live_audio_levels = next;
            if next.is_none() {
                self.fx.fft_filter.reset();
            } else {
                self.fx
                    .fft_filter
                    .update(next, 1.0 / 30.0, self.reduce_motion);
            }
        }
        changed
    }

    /// Replaces the live aggregated v2 snapshot pushed from `shell-app`'s `ModuleHub`.
    pub fn set_hub_snapshot(&mut self, snapshot: shell_island_core::IslandHubSnapshot) {
        let prev_alert_id = self.hub.active_alert.as_ref().map(|a| a.id.clone());
        let next_alert_id = snapshot.active_alert.as_ref().map(|a| a.id.clone());
        if prev_alert_id != next_alert_id {
            self.alert_drag_offset_x = 0.0;
            self.alert_drag_spring.snap(0.0);
            self.alert_hovered = false;
            self.fx.last_alert_id_for_reveal = next_alert_id.clone();
            if next_alert_id.is_some() {
                if self.reduce_motion {
                    self.alert_reveal.snap(1.0);
                } else {
                    self.alert_reveal.snap(0.0);
                    self.alert_reveal.set_target(1.0);
                }
            } else {
                self.alert_reveal.snap(0.0);
            }
        }
        let im_total: u32 = snapshot
            .devices
            .im_unreads
            .iter()
            .fold(0u32, |acc, item| acc.saturating_add(item.unread_count));
        let latest_im = snapshot
            .devices
            .im_unreads
            .iter()
            .find(|e| e.unread_count > 0)
            .map(|e| e.app);
        self.fx.edge_sweep.observe_snapshot(
            snapshot.active_alert.as_ref(),
            im_total,
            latest_im,
            self.reduce_motion,
        );
        self.fx
            .pet
            .observe_snapshot(&snapshot, im_total, self.reduce_motion);
        self.fx
            .accent_fade
            .set_target(snapshot.album_accent_rgb, self.reduce_motion);
        self.fx.sync_daily_metrics(&snapshot, self.reduce_motion);
        if snapshot.active_alert.is_some() || im_total > 0 {
            self.reset_compact_idle_shrink();
        }
        self.hub = snapshot;
        self.sync_compact_width_target(self.reduce_motion);
    }

    /// Uploads a real extracted Win32 IM application icon (straight-alpha RGBA8) into the island
    /// icon cache for `app`. Returns `true` when `img` is valid and uploaded.
    pub fn set_im_app_icon_rgba(
        &mut self,
        app: shell_island_core::ImAppKind,
        img: &shell_ui::RgbaImage,
    ) -> bool {
        if !img.is_valid() {
            return false;
        }
        let px = rune::Pixels::new();
        if shell_ui::state::load_straight_rgba(&px, img.width, img.height, img.rgba.clone()) {
            self.im_app_icons.insert(app, px);
            true
        } else {
            false
        }
    }

    /// Dispatches a modular v2 action locally (for instant optimistic tab/pin feedback) and
    /// forwards it to the host `ModuleHub` via `callbacks.on_hub_action`.
    pub fn dispatch_hub_action(&mut self, action: shell_island_core::IslandAction) {
        use shell_island_core::{
            AiAction, DailyAction, IslandAction, MailAction, SenseAction, ShelfAction,
        };
        match &action {
            IslandAction::ToggleKeepExpanded => self.toggle_keep_expanded(),
            IslandAction::MediaToggleLyricsPanel => {
                self.show_lyrics_panel = !self.show_lyrics_panel;
            }
            IslandAction::MediaToggleIslandLyrics => {
                self.v2.resident_lyric_takeover = !self.v2.resident_lyric_takeover;
                self.sync_compact_width_target(self.reduce_motion);
            }
            IslandAction::MediaAdjustLyricOffsetMs(delta) => {
                self.config.media_lyric_offset_ms =
                    (self.config.media_lyric_offset_ms + *delta).clamp(-3000, 3000);
            }
            IslandAction::MediaSeekBps(bps) => {
                if let Some(m) = &mut self.media {
                    let frac = (f32::from((*bps).min(10_000)) / 10_000.0).clamp(0.0, 1.0);
                    m.progress_01 = frac;
                    if m.duration_secs > 0 {
                        m.elapsed_secs = (m.duration_secs as f32 * frac).round() as u32;
                    }
                }
            }
            IslandAction::MediaSetVolumePercent(pct) => {
                if let Some(m) = &mut self.media {
                    m.volume_01 = (f32::from((*pct).min(100)) / 100.0).clamp(0.0, 1.0);
                    m.muted = false;
                }
            }
            IslandAction::MediaToggleMute => {
                if let Some(m) = &mut self.media {
                    m.muted = !m.muted;
                }
            }
            IslandAction::Shelf(ShelfAction::SwitchTab(tab)) => self.hub.shelf.active_tab = *tab,
            IslandAction::Mail(MailAction::SetFilter(f)) => self.hub.mail.filter = *f,
            IslandAction::Daily(DailyAction::SetSubTab(tab)) => {
                self.hub.daily.active_subtab = *tab;
            }
            IslandAction::Daily(DailyAction::SetCalendarViewMode(mode)) => {
                self.hub.daily.calendar_view_mode = (*mode).min(1);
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
            IslandAction::Daily(DailyAction::LogWater(_)) => {
                self.fx.pet.trigger_satisfied(self.reduce_motion);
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
            IslandAction::Sense(SenseAction::ToggleCaptureExclude) => {
                self.v2.exclude_from_capture = !self.v2.exclude_from_capture;
            }
            IslandAction::DismissAlert(id)
                if self.hub.active_alert.as_ref().is_some_and(|a| a.id == *id) =>
            {
                self.hub.active_alert = None;
                self.alert_drag_offset_x = 0.0;
                self.alert_hovered = false;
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
        let Some(target) = pages.get(index).cloned() else {
            return false;
        };
        let prev_page = self.active_page_id();
        let prev_idx = pages.iter().position(|id| id == &prev_page).unwrap_or(0);
        let dir = if index >= prev_idx { 1.0 } else { -1.0 };
        self.select_page_with_dir(pages.len(), index, prev_page, target, dir)
    }

    /// Steps the active carousel page by `delta` (wrapping cleanly across both ends).
    pub fn step_page(&mut self, delta: isize) -> bool {
        let pages = self.available_page_ids();
        if pages.len() <= 1 || delta == 0 {
            return false;
        }
        let len = pages.len() as isize;
        let prev_page = self.active_page_id();
        let cur = pages.iter().position(|id| id == &prev_page).unwrap_or(0) as isize;
        let next = ((cur + delta).rem_euclid(len)) as usize;
        let Some(target) = pages.get(next).cloned() else {
            return false;
        };
        let dir = if delta > 0 { 1.0 } else { -1.0 };
        self.select_page_with_dir(pages.len(), next, prev_page, target, dir)
    }

    fn select_page_with_dir(
        &mut self,
        page_count: usize,
        next_idx: usize,
        prev_page: String,
        target: String,
        dir: f32,
    ) -> bool {
        let changed = self.active_tab_widget_id.as_deref() != Some(target.as_str());
        self.active_tab_widget_id = Some(target.clone());
        if changed && self.phase == IslandPhase::Expanded && prev_page != target {
            self.fx
                .page_turn
                .start(prev_page, &target, dir, self.reduce_motion);
        }
        self.fx
            .pagination_dots
            .sync_targets(page_count, next_idx, self.reduce_motion);
        changed
    }

    /// Returns `true` when the currently active expanded page hosts an internal vertical scroll
    /// list (Clipboard, AI Quota, AI Agents, Shelf, Mail, Todos, Calendar, Devices, IM Messages,
    /// Performance Procs/Ports). Vertical wheel gestures over those pages scroll the list instead
    /// of flipping islands.
    pub fn active_page_has_scroll_list(&self) -> bool {
        if self.config.show_system_hud && self.system_hud.is_some() {
            return false;
        }
        match self.active_page_id().as_str() {
            ISLAND_PAGE_CLIPBOARD
            | ISLAND_PAGE_AI_QUOTA
            | ISLAND_PAGE_AI_AGENTS
            | ISLAND_PAGE_SHELF
            | ISLAND_PAGE_MAIL
            | ISLAND_PAGE_TODOS
            | ISLAND_PAGE_CALENDAR
            | ISLAND_PAGE_DEVICES
            | ISLAND_PAGE_MESSAGES
            | ISLAND_PAGE_SHELF_CLIP
            | ISLAND_PAGE_AI => true,
            ISLAND_PAGE_DAILY => self.hub.daily.active_subtab != 2,
            ISLAND_PAGE_PERFORMANCE => self.hub.perf.active_subtab == 1,
            _ => false,
        }
    }

    /// Routes wheel gestures reaching the expanded island shell (outside any inner scroll list, or
    /// horizontal / `Shift + wheel` gestures bubbled from a scroll list):
    /// - When `config.wheel_switch_enabled` is `false` (default), wheel gestures never flip pages.
    /// - When `config.wheel_switch_enabled` is `true`, wheel gestures outside the list viewport
    ///   (header, top toolbar, side margins, pagination dots, non-list pages) and explicit
    ///   horizontal / `Shift + wheel` gestures flip pages cleanly.
    pub fn handle_expanded_shell_wheel(
        &mut self,
        dx: f32,
        dy: f32,
        _shift: bool,
        now: f64,
    ) -> bool {
        if !self.config.wheel_switch_enabled {
            return false;
        }
        let safe_dx = if dx.is_finite() { dx } else { 0.0 };
        let safe_dy = if dy.is_finite() { dy } else { 0.0 };
        let delta = if safe_dx.abs() > safe_dy.abs() {
            safe_dx
        } else {
            safe_dy
        };
        self.handle_wheel_page_flip(delta, now)
    }

    /// Handles a mouse-wheel / precision-trackpad scroll gesture (`delta_y`) to step pages
    /// with a `180 ms` cooldown preventing high-resolution trackpad multi-skips.
    ///
    /// Respects [`NanoIslandConfig::wheel_switch_enabled`]: returns `false` when disabled.
    pub fn handle_wheel_page_flip(&mut self, delta_y: f32, now: f64) -> bool {
        if !self.config.wheel_switch_enabled {
            return false;
        }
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
        if next != IslandPhase::Compact {
            self.reset_compact_idle_shrink();
        }
        self.phase = next;
        if let Some(cb) = &self.callbacks.on_phase_changed {
            cb(next);
        }
        true
    }

    /// Handles pointer entering the island capsule or edge strip.
    pub fn on_pointer_enter(&mut self) {
        self.reset_compact_idle_shrink();
        self.pointer_inside = true;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        if self.phase == IslandPhase::HiddenEdge {
            self.set_phase(IslandPhase::Compact);
            self.apply_edge_reveal_target(1.0);
        }
        if self.phase == IslandPhase::Compact
            && self.bridge_drag.is_none()
            && self.config.expand_trigger == IslandExpandTrigger::Hover
        {
            let delay = self.config.hover_expand_delay_ms.clamp(100, 800) as f32 / 1000.0;
            self.hover_timer_secs = Some(delay);
            self.apply_hover_swell_target(1.0);
        }
    }

    /// Wakes a hidden-edge island cleanly when the host detects cursor proximity along the edge.
    pub fn wake_from_edge_proximity(&mut self) -> bool {
        if self.phase != IslandPhase::HiddenEdge || self.bridge_drag.is_some() {
            return false;
        }
        self.reset_compact_idle_shrink();
        self.pointer_inside = true;
        self.leave_delay_secs = None;
        self.auto_hide_timer_secs = None;
        self.return_to_hidden_after_wake = false;
        self.set_phase(IslandPhase::Compact);
        self.apply_edge_reveal_target(1.0);
        if self.config.expand_trigger == IslandExpandTrigger::Hover {
            let delay = self.config.hover_expand_delay_ms.clamp(100, 800) as f32 / 1000.0;
            self.hover_timer_secs = Some(delay);
            self.apply_hover_swell_target(1.0);
        }
        true
    }

    /// Immediately collapses an unpinned expanded island when external focus is lost (e.g. click
    /// outside or foreground window change).
    pub fn collapse_from_external_focus_loss(&mut self) -> bool {
        if self.phase != IslandPhase::Expanded
            || self.keep_expanded
            || self.file_drag_hovering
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
        if self.file_drag_hovering {
            self.pointer_inside = true;
            return self.leave_delay_secs.take().is_some();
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
    /// During the brief post-expand grace window, ignores stale client-coordinate leave
    /// notifications; when `Expanded`, routes through the 120ms leave debounce instead of
    /// collapsing immediately so brief boundary gaps never cause collapse/re-expand flicker.
    pub fn on_ui_hover_leave(&mut self) {
        if self.file_drag_hovering {
            return;
        }
        if self.phase == IslandPhase::Expanded {
            if self.expand_grace_secs > 0.0 || self.keep_expanded {
                return;
            }
            let _ = self.sync_external_cursor_presence(false, 0.0);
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
        self.apply_hover_swell_target(0.0);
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
        self.reset_compact_idle_shrink();
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.return_to_hidden_after_wake = false;
        self.wake_banner_timer_secs = None;
        self.apply_hover_swell_target(0.0);
        if self.phase == IslandPhase::Expanded {
            self.collapse();
            return;
        }
        self.auto_hide_timer_secs = None;
        self.expand_grace_secs = 0.28;
        self.apply_edge_reveal_target(1.0);
        self.set_phase(IslandPhase::Expanded);
        let pages = self.available_page_ids();
        let active_idx = self.active_page_index();
        self.fx
            .pagination_dots
            .sync_targets(pages.len(), active_idx, true);
        self.apply_expand_target(1.0);
    }

    /// Collapses back to [`IslandPhase::Compact`].
    pub fn collapse(&mut self) {
        self.hover_timer_secs = None;
        self.leave_delay_secs = None;
        self.apply_hover_swell_target(0.0);
        self.fx.page_turn.clear();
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
        self.reset_compact_idle_shrink();
        let dur = if secs.is_finite() { secs.max(0.1) } else { 3.0 };
        if self.phase == IslandPhase::HiddenEdge {
            self.return_to_hidden_after_wake = true;
            self.set_phase(IslandPhase::Compact);
            self.apply_edge_reveal_target(1.0);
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
        self.reset_compact_idle_shrink();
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

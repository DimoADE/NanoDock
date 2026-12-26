//! `NanoIslandController`: lazy zero-overhead lifecycle, preferences & appearance sync,
//! media/network/HUD/widget feeds, ecology avoidance, and bridge/drag abort coordination.
//! Surface attachment, multi-edge placement, monitor/OLED tracking, and `HostBackdrop` sync live
//! in [`super::placement`] & [`super::placement_surface`]; cross-window Liquid Bridge & dragging
//! live in [`super::bridge`] & [`super::main_drag`].

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use nano_config::NanoIslandPreferences;
use nano_i18n::UiLocale;
use rune::{AppHandle, WindowHandle};
use shell_compositor::RectPx;
use shell_compositor::island_surface::IslandSurfaceController;

use crate::plugin_registry::{IslandPluginRegistry, IslandSnapshotCache};
use crate::ui::{
    IslandColorScheme, IslandMediaActivity, IslandNetworkActivity, IslandPhase, IslandStyleMode,
    IslandSystemHudActivity, NanoIslandState,
};

use super::bridge::BridgeSession;
use super::bridge_api::{
    IslandAudioBackend, IslandBackdropCaptureHandle, IslandHostBridge, IslandOpticalLensProbe,
    NoopIslandAudioBackend, NoopIslandOpticalLensProbe,
};
use super::config::{
    compute_island_menubar_avoidance_dip, prefs_to_ui_config, prefs_to_v2_config,
    should_suppress_island_for_ecology,
};
use super::cursor_hit::IslandCursorHitCache;
use super::data_bridge::{ImAppIconCache, try_build_plugin_cards_and_ids};
use super::detached_pool::{
    DetachedAppearance, DetachedIslandPool, DetachedPoolContext, clamp_detached_slots_for_topology,
};
use super::main_drag::MainIslandDragState;
use super::module_hub::IslandModuleHub;
use super::placement::{CompactIdleState, MainWindowOp};

/// Central `Send` controller coordinating the main NanoIsland overlay window and its detached
/// floating module pool.
pub struct NanoIslandController {
    pub(super) island_handle: Option<AppHandle<NanoIslandState>>,
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) surface: Option<IslandSurfaceController>,
    pub(super) capture: Option<Box<dyn IslandBackdropCaptureHandle>>,
    pub(super) optical_probe: Arc<dyn IslandOpticalLensProbe>,
    pub(super) ole_drop_target: Option<shell_win32::OleDropTargetGuard>,
    pub(super) prefs: NanoIslandPreferences,
    pub(super) is_headless: bool,
    dark_mode: bool,
    reduce_transparency: bool,
    pub(super) reduce_motion: bool,
    pub(super) blur_percent: u32,
    pub(super) glass_tinted: bool,
    pub(super) allow_screenshots: bool,
    locale: UiLocale,
    pub(super) phase: IslandPhase,
    user_toggled_hidden: bool,
    ecology_suppressed: bool,
    pub(super) screenshot_yielded: bool,
    pub(super) active_monitor_hmon: isize,
    pub(super) active_monitor_bounds_px: RectPx,
    pub(super) active_dpi_scale: f32,
    pub(super) last_actually_flush: bool,
    pub(super) last_safe_width_dip: Option<f32>,
    pub(super) last_window_rect_px: Option<RectPx>,
    pub(super) last_compact_rect_px: Option<RectPx>,
    pub(super) last_hit_rects_dip: Vec<[f32; 4]>,
    pub(super) cached_compact_rect_dip: Option<[f32; 4]>,
    pub(super) cached_expanded_rect_dip: Option<[f32; 4]>,
    pub(super) cached_wake_zone_px: Option<RectPx>,
    pub(super) last_im_wing_rect_dip: Option<[f32; 4]>,
    pub(super) last_alert_rect_dip: Option<[f32; 4]>,
    pub(super) last_polled_cursor_inside: Option<bool>,
    pub(super) shared_polled_inside: Arc<AtomicU8>,
    pub(super) cursor_hit_cache: Arc<RwLock<IslandCursorHitCache>>,
    pub(super) bridge_session: Option<BridgeSession>,
    pub(super) main_drag: Option<MainIslandDragState>,
    pub(super) detached_pool: DetachedIslandPool,
    pub(super) module_hub: Arc<IslandModuleHub>,
    pub(super) visible_for_hud: Arc<AtomicBool>,
    pub(super) live_hwnds: Arc<RwLock<Vec<isize>>>,
    pub(super) top_edge_exclusion: Arc<RwLock<Option<(isize, i32, i32)>>>,
    pub(super) pending_show: bool,
    last_lyric_line: String,
    pub(super) last_media: Option<IslandMediaActivity>,
    pub(super) last_network: Option<IslandNetworkActivity>,
    im_app_icon_cache: ImAppIconCache,
    pub(super) compact_idle: CompactIdleState,
}

impl NanoIslandController {
    /// Creates a dormant [`NanoIslandController`] (`enabled == false` => 0 HWND, 0 GPU).
    #[must_use]
    pub fn new(is_headless: bool) -> Self {
        Self::new_with_backends(
            is_headless,
            Arc::new(NoopIslandAudioBackend),
            Arc::new(IslandPluginRegistry::new()),
            Arc::new(IslandSnapshotCache::new()),
        )
    }

    /// Creates a dormant [`NanoIslandController`] wired with caller-supplied audio backend,
    /// [`IslandPluginRegistry`], and [`IslandSnapshotCache`].
    #[must_use]
    pub fn new_with_backends(
        is_headless: bool,
        audio_backend: Arc<dyn IslandAudioBackend>,
        plugin_registry: Arc<IslandPluginRegistry>,
        snapshot_cache: Arc<IslandSnapshotCache>,
    ) -> Self {
        Self {
            island_handle: None,
            window_handle: None,
            surface: None,
            capture: None,
            optical_probe: Arc::new(NoopIslandOpticalLensProbe),
            ole_drop_target: None,
            prefs: NanoIslandPreferences::default(),
            is_headless,
            dark_mode: true,
            reduce_transparency: false,
            reduce_motion: false,
            blur_percent: shell_ui::DEFAULT_SURFACE_BLUR_PERCENT,
            glass_tinted: true,
            allow_screenshots: false,
            locale: UiLocale::ZhCn,
            phase: IslandPhase::Compact,
            user_toggled_hidden: false,
            ecology_suppressed: false,
            screenshot_yielded: false,
            active_monitor_hmon: 0,
            active_monitor_bounds_px: RectPx::new(0, 0, 1920, 1080),
            active_dpi_scale: 1.0,
            last_actually_flush: true,
            last_safe_width_dip: None,
            last_window_rect_px: None,
            last_compact_rect_px: None,
            last_hit_rects_dip: Vec::new(),
            cached_compact_rect_dip: None,
            cached_expanded_rect_dip: None,
            cached_wake_zone_px: None,
            last_im_wing_rect_dip: None,
            last_alert_rect_dip: None,
            last_polled_cursor_inside: None,
            shared_polled_inside: Arc::new(AtomicU8::new(0)),
            cursor_hit_cache: Arc::new(RwLock::new(IslandCursorHitCache::default())),
            bridge_session: None,
            main_drag: None,
            detached_pool: DetachedIslandPool::default(),
            module_hub: Arc::new(IslandModuleHub::new_with_backends(
                is_headless,
                audio_backend,
                plugin_registry,
                snapshot_cache,
            )),
            visible_for_hud: Arc::new(AtomicBool::new(false)),
            live_hwnds: Arc::new(RwLock::new(Vec::new())),
            top_edge_exclusion: Arc::new(RwLock::new(None)),
            pending_show: false,
            last_lyric_line: String::new(),
            last_media: None,
            last_network: None,
            im_app_icon_cache: ImAppIconCache::default(),
            compact_idle: CompactIdleState::default(),
        }
    }

    /// Binds the Rune [`AppHandle<NanoIslandState>`] after `App` creation.
    pub(crate) fn bind_handle(&mut self, handle: AppHandle<NanoIslandState>) {
        self.island_handle = Some(handle);
    }

    /// Binds the live desktop lens capture worker and optical probe created alongside the Rune
    /// `OpticalCompositor` so Liquid Glass receives real desktop pixels for Snell refraction.
    pub(crate) fn bind_optical_lens(
        &mut self,
        capture: Option<Box<dyn IslandBackdropCaptureHandle>>,
        optical_probe: Arc<dyn IslandOpticalLensProbe>,
    ) {
        self.capture = capture;
        self.optical_probe = optical_probe;
    }

    /// Returns a cloned [`AppHandle<NanoIslandState>`] so callers can run [`MainWindowOp::apply`]
    /// after dropping the controller mutex.
    pub(crate) fn app_handle_clone(&self) -> Option<AppHandle<NanoIslandState>> {
        self.island_handle.clone()
    }

    /// Returns the shared NanoIsland [`IslandModuleHub`].
    #[must_use]
    pub fn module_hub(&self) -> Arc<IslandModuleHub> {
        Arc::clone(&self.module_hub)
    }

    /// Returns the shared lock-free HUD visibility indicator.
    pub(crate) fn visible_for_hud_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.visible_for_hud)
    }

    /// Returns the shared live HWND registry read lock-free by `all_island_hwnds`.
    pub(crate) fn live_hwnds_handle(&self) -> Arc<RwLock<Vec<isize>>> {
        Arc::clone(&self.live_hwnds)
    }

    /// Returns the shared top-edge exclusion span `(hmonitor, left_px, right_px)`.
    pub(crate) fn top_edge_exclusion_handle(&self) -> Arc<RwLock<Option<(isize, i32, i32)>>> {
        Arc::clone(&self.top_edge_exclusion)
    }

    #[inline]
    pub(super) fn sync_shared_hud_visibility(&self) {
        let vis = self.should_be_visible();
        self.visible_for_hud.store(vis, Ordering::Release);
        self.module_hub.set_ui_visibility(vis, self.phase);
        self.sync_cursor_hit_cache_active();
        if !vis {
            *self
                .top_edge_exclusion
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// Returns `true` only when NanoIsland is enabled in user preferences.
    #[inline]
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.prefs.enabled
    }

    /// Returns `true` when the main NanoIsland window should currently be visible on screen.
    #[inline]
    #[must_use]
    pub fn should_be_visible(&self) -> bool {
        self.prefs.enabled && !self.user_toggled_hidden && !self.ecology_suppressed
    }

    /// Returns the currently attached Win32 `HWND` (`0` when windowless/disabled).
    #[inline]
    #[must_use]
    pub fn hwnd(&self) -> isize {
        self.surface.as_ref().map_or(0, IslandSurfaceController::hwnd)
    }

    /// Returns every live NanoIsland HWND (main + detached floating modules).
    #[must_use]
    pub fn all_hwnds(&self) -> Vec<isize> {
        let mut out = self.detached_pool.all_hwnds();
        let main = self.hwnd();
        if main != 0 {
            out.push(main);
        }
        out
    }

    #[inline]
    pub(super) fn effective_scale_percent(&self) -> u32 {
        100
    }

    #[inline]
    pub(super) fn current_appearance(&self) -> DetachedAppearance {
        let dark_mode =
            IslandColorScheme::from_pref(self.prefs.color_scheme).resolve_dark(self.dark_mode);
        let album_accent_rgb = self.module_hub.album_accent_rgb_cached();
        DetachedAppearance {
            style_mode: IslandStyleMode::from_pref(self.prefs.style_mode),
            locale: self.locale,
            dark_mode,
            reduce_transparency: self.reduce_transparency,
            reduce_motion: self.reduce_motion,
            blur_percent: self.blur_percent,
            glass_tinted: self.glass_tinted,
            allow_screenshots: self.allow_screenshots,
            exclude_from_capture: self.prefs.exclude_from_capture,
            suppressed: !self.should_be_visible(),
            album_accent_rgb,
        }
    }

    pub(super) fn reconcile_detached_pool(
        &mut self,
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let ctx = DetachedPoolContext {
            appearance: self.current_appearance(),
            is_headless: self.is_headless,
            host,
            controller_weak: self_weak,
            module_hub: &self.module_hub,
            last_media: self.last_media.as_ref(),
            last_network: self.last_network,
            live_hwnds: &self.live_hwnds,
        };
        self.detached_pool
            .reconcile_slots(&self.prefs.detached_plugins, &ctx);
        let has_detached_perf = self.should_be_visible()
            && self.prefs.detached_plugins.iter().any(|s| {
                matches!(
                    s.widget_id.trim().to_ascii_lowercase().as_str(),
                    "__performance__" | "__network__" | "network"
                )
            });
        self.module_hub.set_has_detached_perf(has_detached_perf);
    }

    /// Safely aborts any active cross-window Liquid Bridge or main-island drag session.
    pub(crate) fn abort_active_bridge_and_drag(&mut self, host: &dyn IslandHostBridge) {
        let had_bridge = self.bridge_session.take().is_some();
        let had_drag = self.main_drag.take().is_some();
        let had_phase = matches!(
            self.phase,
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
        );
        let had_active = had_bridge || had_drag || had_phase;
        self.detached_pool.restore_all_hidden_for_bridge();
        if let Some(surf) = self.surface.as_ref() {
            let _ = surf.end_pointer_drag_capture();
        }
        if had_phase {
            self.phase = IslandPhase::Compact;
        }
        self.set_polled_cursor_inside(None);
        self.clear_compact_idle_state();
        self.sync_cursor_hit_cache_active();
        if let Some(h) = &self.island_handle {
            h.update(|st, _| {
                st.set_main_dragging(false);
                st.cancel_bridge_visual();
            });
        }
        if had_active && self.should_be_visible() {
            self.reposition_main_window(host, true);
        }
    }

    /// Hot-syncs persisted `NanoIslandPreferences` immediately, lazily opening or fully releasing
    /// the HWND/GPU surface when `enabled` flips.
    pub(crate) fn sync_preferences(
        &mut self,
        next: &NanoIslandPreferences,
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        let was_enabled = self.prefs.enabled;
        let prev_dock_mode = self.prefs.dock_mode;
        let prev_liquid_bridge = self.prefs.enable_liquid_bridge;
        let prev_show_media = self.prefs.show_media_lyrics;
        let prev_show_network = self.prefs.show_network_speed;

        self.prefs = next.clone();
        self.clear_compact_idle_state();
        self.cached_compact_rect_dip = None;
        self.cached_expanded_rect_dip = None;
        self.refresh_cached_appearance(host.as_ref());
        self.module_hub.sync_preferences(&self.prefs);

        if !self.prefs.enabled {
            self.ecology_suppressed = false;
            self.user_toggled_hidden = false;
            self.phase = IslandPhase::Compact;
            self.last_safe_width_dip = None;
            self.cached_compact_rect_dip = None;
            self.cached_wake_zone_px = None;
            self.last_im_wing_rect_dip = None;
            self.set_polled_cursor_inside(None);
            self.last_media = None;
            self.last_lyric_line.clear();
            self.last_network = None;
            self.im_app_icon_cache.clear();
            self.abort_active_bridge_and_drag(host.as_ref());
            if let Some(h) = &self.island_handle {
                h.update(|st, _| st.reset_for_disable());
            }
            self.detached_pool.close_all(host.as_ref());
            self.sync_shared_hud_visibility();
            host.sync_menubar_avoidance(None);
            return self.hide_main_surface(true);
        }

        if prev_dock_mode != self.prefs.dock_mode
            || prev_liquid_bridge != self.prefs.enable_liquid_bridge
        {
            self.abort_active_bridge_and_drag(host.as_ref());
        }
        if prev_show_media && !self.prefs.show_media_lyrics {
            self.clear_media();
        }
        if prev_show_network && !self.prefs.show_network_speed {
            self.clear_network();
        }
        if !self.prefs.hide_in_fullscreen
            && !self.prefs.hide_when_maximized
            && self.ecology_suppressed
        {
            self.ecology_suppressed = false;
            self.detached_pool.set_suppressed(false);
        }
        if !self.prefs.auto_hide && self.phase == IslandPhase::HiddenEdge {
            self.phase = IslandPhase::Compact;
            self.set_polled_cursor_inside(None);
        }
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.set_exclude_from_capture(self.prefs.exclude_from_capture);
        }
        self.sync_file_drop_target();

        if !was_enabled {
            self.user_toggled_hidden = false;
            let topo = host.current_monitor_topology();
            if clamp_detached_slots_for_topology(&mut self.prefs, &topo) {
                let clamped = self.prefs.detached_plugins.clone();
                let _ = host.commit_island_preferences(Box::new(move |island| {
                    island.detached_plugins = clamped;
                }));
            }
        }

        self.sync_shared_hud_visibility();
        self.push_config_and_cards_to_ui(host.as_ref());
        let op = if self.should_be_visible() {
            self.ensure_main_window_shown(host.as_ref())
        } else {
            host.sync_menubar_avoidance(None);
            self.hide_main_surface(false)
        };
        self.reconcile_detached_pool(host, self_weak);
        op
    }

    /// Retained for API compatibility; scale is fixed at 100%.
    pub(crate) fn preview_scale(
        &mut self,
        _scale_percent: Option<u32>,
        _host: &dyn IslandHostBridge,
    ) {
    }

    /// Toggles NanoIsland from the global `ShortcutAction::ToggleIsland` hotkey.
    pub(crate) fn toggle_from_shortcut(
        &mut self,
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            let mut next = self.prefs.clone();
            next.enabled = true;
            let _ = host.commit_island_preferences(Box::new(|island| island.enabled = true));
            if next.show_media_lyrics {
                host.set_media_collection_enabled(true);
            }
            host.refresh_finder_services();
            host.sync_island_plugin_mounts();
            host.reload_shortcuts();
            let op = self.sync_preferences(&next, host, self_weak);
            host.refresh_settings_window();
            return op;
        }

        self.abort_active_bridge_and_drag(host.as_ref());
        if self.user_toggled_hidden {
            self.user_toggled_hidden = false;
            self.sync_shared_hud_visibility();
            let suppressed = !self.should_be_visible();
            self.detached_pool.set_suppressed(suppressed);
            if let Some(h) = &self.island_handle {
                h.update(|_, tx| tx.wake_after(Duration::ZERO));
            }
            if !suppressed {
                return self.ensure_main_window_shown(host.as_ref());
            }
        } else if let Some(h) = self.island_handle.clone() {
            if self.phase == IslandPhase::Expanded {
                self.user_toggled_hidden = true;
                self.phase = IslandPhase::Compact;
                self.set_polled_cursor_inside(None);
                self.sync_shared_hud_visibility();
                h.update(|st, tx| {
                    st.collapse();
                    st.expand_progress.snap(0.0);
                    tx.wake_after(Duration::ZERO);
                });
                self.detached_pool.set_suppressed(true);
                host.sync_menubar_avoidance(None);
                return self.hide_main_surface(false);
            }
            let _ = self.unshrink_compact_canvas(host.as_ref());
            h.update(|st, tx| {
                st.toggle_expand();
                tx.wake_after(Duration::ZERO);
            });
            self.phase = IslandPhase::Expanded;
            self.set_polled_cursor_inside(None);
            self.module_hub
                .set_ui_visibility(self.should_be_visible(), self.phase);
            if self.last_window_rect_px.is_none() {
                self.reposition_main_window(host.as_ref(), true);
            } else {
                self.refresh_cursor_hit_cache(host.as_ref());
                if !self.screenshot_yielded
                    && let Some(surf) = self.surface.as_ref()
                {
                    let _ = surf.ensure_topmost();
                }
            }
        }
        MainWindowOp::None
    }

    /// Reacts to `IslandPhase` transitions reported by `NanoIslandState`.
    pub(crate) fn on_phase_changed(&mut self, next: IslandPhase, host: &dyn IslandHostBridge) {
        if !self.prefs.enabled {
            return;
        }
        self.sync_im_app_icons_to_ui(host);
        let prev = self.phase;
        self.phase = next;
        self.set_polled_cursor_inside(None);
        self.module_hub
            .set_ui_visibility(self.should_be_visible(), next);
        if self.bridge_session.is_some() || self.main_drag.is_some() || !self.should_be_visible() {
            self.sync_cursor_hit_cache_active();
            return;
        }
        let unshrunk = next != IslandPhase::Compact && self.unshrink_compact_canvas(host);
        if !unshrunk && self.last_window_rect_px.is_none() {
            self.reposition_main_window(host, true);
        } else if !unshrunk {
            self.sync_top_edge_exclusion(host);
            self.refresh_cursor_hit_cache(host);
        }
        if prev == IslandPhase::HiddenEdge
            && matches!(next, IslandPhase::Compact | IslandPhase::Expanded)
            && !self.screenshot_yielded
            && let Some(surf) = self.surface.as_ref()
        {
            let _ = surf.ensure_topmost();
        }
    }

    /// Collapses an unpinned expanded NanoIsland immediately when an external foreground window
    /// takes focus.
    pub(crate) fn on_external_foreground_changed(&mut self) {
        if !self.prefs.enabled
            || !self.should_be_visible()
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
            || self.phase != IslandPhase::Expanded
        {
            return;
        }
        self.set_polled_cursor_inside(Some(false));
        if let Some(h) = &self.island_handle {
            h.update(|st, tx| {
                if st.collapse_from_external_focus_loss() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Synchronizes global dark/light theme, Reduce Transparency, Reduce Motion, blur, and locale.
    pub(crate) fn sync_appearance(
        &mut self,
        host: &Arc<dyn IslandHostBridge>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        self.refresh_cached_appearance(host.as_ref());
        let dark = self.dark_mode;
        let rt_flag = self.reduce_transparency;
        let rm_flag = self.reduce_motion;
        let blur = self.blur_percent;
        let glass_tinted = self.glass_tinted;
        let low_cost_igpu = self.optical_probe.is_low_cost_igpu();
        let locale = self.locale;
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.dark_mode = dark;
                st.reduce_transparency = rt_flag;
                st.reduce_motion = rm_flag;
                st.blur_percent = blur;
                st.glass_tinted = glass_tinted;
                st.low_cost_igpu = low_cost_igpu;
                st.locale = locale;
            });
        }
        self.reconcile_detached_pool(host, self_weak);
    }

    /// Pushes live media playback state (no-op when disabled or `show_media_lyrics == false`).
    pub(crate) fn push_media(&mut self, mut media: IslandMediaActivity) {
        if !self.prefs.enabled || !self.prefs.show_media_lyrics {
            return;
        }
        if media.lyric_line.is_empty() && !self.last_lyric_line.is_empty() {
            media.lyric_line = self.last_lyric_line.clone();
        }
        self.last_media = Some(media.clone());
        self.detached_pool.push_media(&media);
        if let Some(h) = &self.island_handle {
            h.update(move |st, tx| {
                st.set_media(Some(media));
                if st.is_bounds_animating() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Clears stale media playback and synced lyric state across main and detached windows.
    pub(crate) fn clear_media(&mut self) {
        self.last_media = None;
        self.last_lyric_line.clear();
        self.detached_pool.clear_media();
        if let Some(h) = &self.island_handle {
            h.update(|st, tx| {
                st.set_media(None);
                if st.is_bounds_animating() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Clears cached network throughput telemetry across main and detached windows.
    pub(crate) fn clear_network(&mut self) {
        self.last_network = None;
        self.detached_pool.clear_network();
        if let Some(h) = &self.island_handle {
            h.update(|st, tx| {
                st.network = None;
                st.sync_compact_width_target(false);
                if st.is_bounds_animating() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Pushes live `.lrc` lyric text (no-op when disabled or `show_media_lyrics == false`).
    pub(crate) fn push_lyric(&mut self, lyric: Option<String>) {
        if !self.prefs.enabled || !self.prefs.show_media_lyrics {
            return;
        }
        let next = lyric.unwrap_or_default();
        if next == self.last_lyric_line {
            return;
        }
        self.last_lyric_line = next.clone();
        if let Some(media) = &mut self.last_media {
            media.lyric_line = next.clone();
            self.detached_pool.push_media(media);
        }
        if let Some(h) = &self.island_handle {
            h.update(move |st, tx| {
                if let Some(media) = &mut st.media {
                    media.lyric_line = next;
                }
                st.sync_compact_width_target(false);
                if st.is_bounds_animating() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Pushes live `(down_kbps, up_kbps)` throughput.
    pub(crate) fn push_network(&mut self, down_kbps: f32, up_kbps: f32) {
        if !self.prefs.enabled || !self.prefs.show_network_speed {
            return;
        }
        let net = IslandNetworkActivity { down_kbps, up_kbps };
        if self.last_network == Some(net) {
            return;
        }
        self.last_network = Some(net);
        self.detached_pool.push_network(net);
        if let Some(h) = &self.island_handle {
            h.update(move |st, tx| {
                st.network = Some(net);
                st.sync_compact_width_target(false);
                if st.is_bounds_animating() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Displays a transient system HUD notification inside NanoIsland.
    pub(crate) fn push_hud(
        &mut self,
        hud: IslandSystemHudActivity,
        host: &dyn IslandHostBridge,
    ) -> (bool, MainWindowOp) {
        if !self.should_be_visible() || !self.prefs.show_system_hud {
            return (false, MainWindowOp::None);
        }
        self.clear_compact_idle_state();
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.trigger_system_hud(hud));
            let op = self.ensure_main_window_shown(host);
            (true, op)
        } else {
            (false, MainWindowOp::None)
        }
    }

    /// Refreshes mounted & detached widget plugin trees via [`IslandHostBridge`].
    pub(crate) fn sync_widget_trees(&mut self, host: &dyn IslandHostBridge) {
        if !self.prefs.enabled {
            return;
        }
        self.sync_im_app_icons_to_ui(host);
        if let Some((cards, ids)) =
            try_build_plugin_cards_and_ids(&self.prefs.mounted_plugins, host, self.locale)
            && let Some(h) = &self.island_handle
        {
            h.update(move |st, _| {
                st.mounted_cards = cards;
                st.plugin_instance_ids = ids;
            });
        }
        self.detached_pool.refresh_widget_trees(host, self.locale);
    }

    /// Updates fullscreen & maximized avoidance state across main & detached island surfaces.
    pub(crate) fn sync_ecology_state(
        &mut self,
        fullscreen_monitors: &[isize],
        maximized_monitors: &[isize],
        host: &dyn IslandHostBridge,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            return MainWindowOp::None;
        }
        self.sync_im_app_icons_to_ui(host);
        let quns = if self.is_headless {
            5
        } else {
            host.query_user_notification_state()
        };
        let mut suppressed = should_suppress_island_for_ecology(
            &self.prefs,
            self.active_monitor_hmon,
            fullscreen_monitors,
            maximized_monitors,
            quns,
        );
        if suppressed && self.module_hub.has_piercing_alert() {
            suppressed = false;
        }
        if suppressed == self.ecology_suppressed {
            return MainWindowOp::None;
        }
        self.ecology_suppressed = suppressed;
        self.sync_shared_hud_visibility();
        if suppressed {
            self.abort_active_bridge_and_drag(host);
            self.detached_pool.set_suppressed(true);
            host.sync_menubar_avoidance(None);
            self.hide_main_surface(false)
        } else {
            self.detached_pool.set_suppressed(false);
            if self.should_be_visible() {
                self.ensure_main_window_shown(host)
            } else {
                MainWindowOp::None
            }
        }
    }

    /// Removes a zombie detached entry closed externally (e.g. OS/Alt+F4) from memory & settings.
    pub(crate) fn on_detached_window_closed_externally(
        &mut self,
        widget_id: &str,
        generation: u64,
        host: &dyn IslandHostBridge,
    ) {
        if !self
            .detached_pool
            .remove_externally_closed_entry(widget_id, generation, host)
        {
            return;
        }
        let before = self.prefs.detached_plugins.len();
        self.prefs
            .detached_plugins
            .retain(|s| !s.widget_id.eq_ignore_ascii_case(widget_id));
        if self.prefs.detached_plugins.len() != before {
            let wid = widget_id.to_owned();
            let _ = host.commit_island_preferences(Box::new(move |island| {
                island
                    .detached_plugins
                    .retain(|s| !s.widget_id.eq_ignore_ascii_case(&wid));
            }));
            host.refresh_settings_window();
        }
    }

    /// Tears down main and detached island windows during shell exit WITHOUT shutting down
    /// `module_hub` under the controller lock.
    pub(crate) fn shutdown(&mut self, host: &dyn IslandHostBridge) -> MainWindowOp {
        self.bridge_session = None;
        self.main_drag = None;
        self.clear_compact_idle_state();
        self.user_toggled_hidden = true;
        self.sync_shared_hud_visibility();
        if let Some(surf) = self.surface.as_ref() {
            let _ = surf.end_pointer_drag_capture();
        }
        self.detached_pool.close_all(host);
        host.sync_menubar_avoidance(None);
        self.hide_main_surface(true)
    }

    fn refresh_cached_appearance(&mut self, host: &dyn IslandHostBridge) {
        self.dark_mode = host.effective_dark_theme();
        self.reduce_transparency = host.effective_reduce_transparency();
        self.reduce_motion = host.effective_reduce_motion();
        self.locale = host.locale();
        self.blur_percent = host.blur_percent();
        self.glass_tinted = host.glass_tinted();
        self.allow_screenshots = host.allow_screenshots();
    }

    /// Extracts and pushes newly seen real Win32 / Dock / Launcher icons for active IM unreads.
    pub(crate) fn sync_im_app_icons_to_ui(&mut self, host: &dyn IslandHostBridge) {
        if !self.prefs.enabled {
            return;
        }
        let unreads = self.module_hub.im_unreads_cached();
        if unreads.is_empty() {
            return;
        }
        let icons = self
            .im_app_icon_cache
            .collect_new_icons_for_unreads(&unreads, host);
        if !icons.is_empty()
            && let Some(h) = &self.island_handle
        {
            h.update(move |st, _| {
                for (app, img) in &icons {
                    let _ = st.set_im_app_icon_rgba(*app, img);
                }
            });
        }
    }

    fn push_config_and_cards_to_ui(&mut self, host: &dyn IslandHostBridge) {
        self.sync_im_app_icons_to_ui(host);
        let mut ui_cfg = prefs_to_ui_config(&self.prefs);
        ui_cfg.scale_percent = self.effective_scale_percent();
        let v2_cfg = prefs_to_v2_config(&self.prefs);
        let hub_snap = self.module_hub.snapshot_cached();
        let dark = self.dark_mode;
        let rt_flag = self.reduce_transparency;
        let rm_flag = self.reduce_motion;
        let blur = self.blur_percent;
        let glass_tinted = self.glass_tinted;
        let low_cost_igpu = self.optical_probe.is_low_cost_igpu();
        let locale = self.locale;
        let cards_and_ids =
            try_build_plugin_cards_and_ids(&self.prefs.mounted_plugins, host, locale);
        if let Some(h) = &self.island_handle {
            h.update(move |st, tx| {
                st.dark_mode = dark;
                st.reduce_transparency = rt_flag;
                st.reduce_motion = rm_flag;
                st.blur_percent = blur;
                st.glass_tinted = glass_tinted;
                st.low_cost_igpu = low_cost_igpu;
                st.locale = locale;
                st.apply_config(ui_cfg);
                st.set_v2_config(v2_cfg);
                st.set_hub_snapshot(hub_snap);
                if let Some((cards, ids)) = cards_and_ids {
                    st.mounted_cards = cards;
                    st.plugin_instance_ids = ids;
                }
                if let Some(active) = &st.active_tab_widget_id {
                    let pages = st.available_page_ids();
                    if !pages.iter().any(|id| id == active) {
                        st.active_tab_widget_id = pages.into_iter().next();
                    }
                }
                st.sync_compact_width_target(false);
                if st.auto_hide_timer_secs.is_some() || st.is_bounds_animating() {
                    tx.wake_after(Duration::ZERO);
                }
            });
        }
    }

    /// Synchronizes the live top-edge NanoIsland horizontal footprint into `MenuBarState` so tray
    /// icons, quick launchers, and status capsules skip or collect around the island in BOTH
    /// `Compact` and `Expanded` phases (and immediately clear when hidden/disabled).
    pub(super) fn sync_menubar_avoidance(&self, host: &dyn IslandHostBridge) {
        let cap_px = match self.phase {
            IslandPhase::Expanded => {
                let target = self.main_capsule_screen_rect_px(IslandPhase::Expanded);
                let live = self.live_capsule_screen_rect_px();
                match (live, target) {
                    (Some(a), Some(b)) => Some(RectPx::new(
                        a.left.min(b.left),
                        a.top.min(b.top),
                        a.right.max(b.right),
                        a.bottom.max(b.bottom),
                    )),
                    (a, b) => a.or(b),
                }
            }
            IslandPhase::Compact => {
                let target = self.main_capsule_screen_rect_px(IslandPhase::Compact);
                let live = self.live_capsule_screen_rect_px();
                match (live, target) {
                    (Some(l), Some(t)) if l.height() <= t.height() + 24 => Some(l),
                    (_, Some(t)) => Some(t),
                    (l, None) => l,
                }
            }
            _ => self.main_capsule_screen_rect_px(IslandPhase::Compact),
        };
        let span = compute_island_menubar_avoidance_dip(
            self.prefs.enabled,
            self.should_be_visible(),
            self.screenshot_yielded,
            self.phase,
            self.prefs.dock_mode,
            self.prefs.shape_style == 1 && self.last_actually_flush,
            self.active_monitor_hmon,
            self.active_monitor_bounds_px,
            self.active_dpi_scale,
            cap_px,
            self.im_wing_screen_rect_px(),
        );
        host.sync_menubar_avoidance(span);
    }

    #[cfg(test)]
    pub(crate) fn set_test_monitor_bounds(&mut self, bounds: RectPx, dpi_scale: f32) {
        self.active_monitor_bounds_px = bounds;
        self.active_dpi_scale = dpi_scale;
    }

    #[cfg(test)]
    pub(crate) fn set_test_prefs(&mut self, prefs: NanoIslandPreferences) {
        self.prefs = prefs;
        self.sync_shared_hud_visibility();
    }

    #[cfg(test)]
    pub(crate) fn set_test_compact_rect(&mut self, rect: RectPx) {
        self.last_compact_rect_px = Some(rect);
        self.last_window_rect_px = Some(rect);
    }

    #[cfg(test)]
    pub(crate) fn set_test_hidden_or_suppressed(&mut self, user_hidden: bool, suppressed: bool) {
        self.user_toggled_hidden = user_hidden;
        self.ecology_suppressed = suppressed;
        self.sync_shared_hud_visibility();
    }

    #[cfg(test)]
    pub(crate) fn last_window_rect_px(&self) -> Option<RectPx> {
        self.last_window_rect_px
    }

    #[cfg(test)]
    pub(crate) fn bridge_session(&self) -> Option<&BridgeSession> {
        self.bridge_session.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn main_drag_active(&self) -> bool {
        self.main_drag.is_some()
    }

    #[cfg(test)]
    pub(crate) fn detached_pool_len(&self) -> usize {
        self.detached_pool.len()
    }
}

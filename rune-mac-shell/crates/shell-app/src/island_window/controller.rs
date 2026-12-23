//! `NanoIslandController`: lazy zero-overhead lifecycle, preferences & appearance sync,
//! media/network/HUD/widget feeds, ecology avoidance, and bridge/drag abort coordination.
//! Surface attachment, multi-edge placement, monitor/OLED tracking, and `HostBackdrop` sync live
//! in [`super::placement`]; cross-window Liquid Bridge & dragging live in [`super::bridge`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use rune::{AppHandle, WindowHandle};
use shell_compositor::RectPx;
use shell_compositor::island_surface::IslandSurfaceController;
use shell_ui::UiLocale;
use shell_ui::island::{
    IslandColorScheme, IslandMediaActivity, IslandNetworkActivity, IslandPhase, IslandStyleMode,
    IslandSystemHudActivity, NanoIslandState,
};
use shell_win32::NanoIslandPreferences;

use crate::os_services::wpn::query_user_notification_state;
use crate::state::ShellRuntime;

use super::bridge::{BridgeSession, MainIslandDragState};
use super::config::{
    prefs_to_ui_config, prefs_to_v2_config, should_suppress_island_for_ecology,
};
use super::data_bridge::{ImAppIconCache, try_build_plugin_cards_and_ids};
use super::detached_pool::{
    DetachedAppearance, DetachedIslandPool, DetachedPoolContext, clamp_detached_slots_for_topology,
};
use super::module_hub::IslandModuleHub;
pub(crate) use super::placement::{
    IslandFrameSnapshot, MainWindowOp, register_live_hwnd, unregister_live_hwnd,
};

/// Central `Send` controller coordinating the main NanoIsland overlay window and its detached
/// floating module pool.
pub struct NanoIslandController {
    pub(super) island_handle: Option<AppHandle<NanoIslandState>>,
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) surface: Option<IslandSurfaceController>,
    pub(super) ole_drop_target: Option<shell_win32::OleDropTargetGuard>,
    pub(super) prefs: NanoIslandPreferences,
    pub(super) is_headless: bool,
    dark_mode: bool,
    reduce_transparency: bool,
    pub(super) reduce_motion: bool,
    pub(super) blur_percent: u32,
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
    pub(super) last_im_wing_rect_dip: Option<[f32; 4]>,
    pub(super) last_alert_rect_dip: Option<[f32; 4]>,
    pub(super) last_polled_cursor_inside: Option<bool>,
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
}

impl NanoIslandController {
    /// Creates a dormant [`NanoIslandController`] (`enabled == false` => 0 HWND, 0 GPU).
    pub fn new(is_headless: bool) -> Self {
        Self {
            island_handle: None,
            window_handle: None,
            surface: None,
            ole_drop_target: None,
            prefs: NanoIslandPreferences::default(),
            is_headless,
            dark_mode: true,
            reduce_transparency: false,
            reduce_motion: false,
            blur_percent: 100,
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
            last_im_wing_rect_dip: None,
            last_alert_rect_dip: None,
            last_polled_cursor_inside: None,
            bridge_session: None,
            main_drag: None,
            detached_pool: DetachedIslandPool::default(),
            module_hub: Arc::new(IslandModuleHub::new(is_headless)),
            visible_for_hud: Arc::new(AtomicBool::new(false)),
            live_hwnds: Arc::new(RwLock::new(Vec::new())),
            top_edge_exclusion: Arc::new(RwLock::new(None)),
            pending_show: false,
            last_lyric_line: String::new(),
            last_media: None,
            last_network: None,
            im_app_icon_cache: ImAppIconCache::default(),
        }
    }

    /// Binds the Rune [`AppHandle<NanoIslandState>`] after `App` creation.
    pub(crate) fn bind_handle(&mut self, handle: AppHandle<NanoIslandState>) {
        self.island_handle = Some(handle);
    }

    /// Returns a cloned [`AppHandle<NanoIslandState>`] so callers can run [`MainWindowOp::apply`]
    /// after dropping the controller mutex.
    pub(crate) fn app_handle_clone(&self) -> Option<AppHandle<NanoIslandState>> {
        self.island_handle.clone()
    }

    /// Returns the shared NanoIsland v2 [`IslandModuleHub`].
    pub(crate) fn module_hub(&self) -> Arc<IslandModuleHub> {
        Arc::clone(&self.module_hub)
    }

    /// Returns the shared lock-free HUD visibility indicator for `LiveIslandHooks`.
    pub(crate) fn visible_for_hud_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.visible_for_hud)
    }

    /// Returns the shared live HWND registry read lock-free by `LiveIslandHooks::all_island_hwnds`.
    pub(crate) fn live_hwnds_handle(&self) -> Arc<RwLock<Vec<isize>>> {
        Arc::clone(&self.live_hwnds)
    }

    /// Returns the shared top-edge exclusion span `(hmonitor, left_px, right_px)` read by
    /// MenuBar auto-hide edge peek so hovering NanoIsland never wakes the top tray/MenuBar.
    pub(crate) fn top_edge_exclusion_handle(&self) -> Arc<RwLock<Option<(isize, i32, i32)>>> {
        Arc::clone(&self.top_edge_exclusion)
    }

    #[inline]
    pub(super) fn sync_shared_hud_visibility(&self) {
        let vis = self.should_be_visible();
        self.visible_for_hud.store(vis, Ordering::Release);
        if !vis {
            *self
                .top_edge_exclusion
                .write()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// Returns `true` only when NanoIsland is enabled in user preferences.
    #[cfg(test)]
    #[inline]
    pub(crate) fn is_enabled(&self) -> bool {
        self.prefs.enabled
    }

    /// Returns `true` when the main NanoIsland window should currently be visible on screen.
    #[inline]
    pub(crate) fn should_be_visible(&self) -> bool {
        self.prefs.enabled && !self.user_toggled_hidden && !self.ecology_suppressed
    }

    /// Returns the currently attached Win32 `HWND` (`0` when windowless/disabled).
    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub(crate) fn hwnd(&self) -> isize {
        self.surface.as_ref().map_or(0, IslandSurfaceController::hwnd)
    }

    /// Returns every live NanoIsland HWND (main + detached floating modules).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn all_hwnds(&self) -> Vec<isize> {
        let mut out = self.detached_pool.all_hwnds();
        let main = self.hwnd();
        if main != 0 {
            out.push(main);
        }
        out
    }

    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub(super) fn effective_scale_percent(&self) -> u32 {
        100
    }

    #[inline]
    pub(super) fn current_appearance(&self) -> DetachedAppearance {
        let dark_mode =
            IslandColorScheme::from_pref(self.prefs.color_scheme).resolve_dark(self.dark_mode);
        let album_accent_rgb = self.module_hub.snapshot_cached().album_accent_rgb;
        DetachedAppearance {
            style_mode: IslandStyleMode::from_pref(self.prefs.style_mode),
            locale: self.locale,
            dark_mode,
            reduce_transparency: self.reduce_transparency,
            reduce_motion: self.reduce_motion,
            blur_percent: self.blur_percent,
            exclude_from_capture: self.prefs.exclude_from_capture,
            suppressed: !self.should_be_visible(),
            album_accent_rgb,
        }
    }

    pub(super) fn reconcile_detached_pool(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let ctx = DetachedPoolContext {
            appearance: self.current_appearance(),
            is_headless: self.is_headless,
            runtime,
            controller_weak: self_weak,
            module_hub: &self.module_hub,
            last_media: self.last_media.as_ref(),
            last_network: self.last_network,
            live_hwnds: &self.live_hwnds,
        };
        self.detached_pool
            .reconcile_slots(&self.prefs.detached_plugins, &ctx);
    }

    /// Safely aborts any active cross-window Liquid Bridge or main-island drag session without
    /// firing bogus detach/merge callbacks, restoring detached window visibility and releasing
    /// Win32 pointer-drag mouse capture.
    pub(crate) fn abort_active_bridge_and_drag(&mut self, runtime: &ShellRuntime) {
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
        self.last_polled_cursor_inside = None;
        if let Some(h) = &self.island_handle {
            h.update(|st, _| {
                st.set_main_dragging(false);
                st.cancel_bridge_visual();
            });
        }
        if had_active && self.should_be_visible() {
            self.reposition_main_window(runtime, true);
        }
    }

    /// Hot-syncs persisted `NanoIslandPreferences` immediately, lazily opening or fully releasing
    /// the HWND/GPU surface when `enabled` flips. Returns a [`MainWindowOp`] that MUST be applied
    /// after releasing the controller mutex.
    pub(crate) fn sync_preferences(
        &mut self,
        next: &NanoIslandPreferences,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        let was_enabled = self.prefs.enabled;
        let prev_dock_mode = self.prefs.dock_mode;
        let prev_liquid_bridge = self.prefs.enable_liquid_bridge;
        let prev_show_media = self.prefs.show_media_lyrics;
        let prev_show_network = self.prefs.show_network_speed;

        self.prefs = next.clone();
        self.refresh_cached_appearance(runtime);
        self.module_hub.sync_preferences(&self.prefs);

        if !self.prefs.enabled {
            self.ecology_suppressed = false;
            self.user_toggled_hidden = false;
            self.phase = IslandPhase::Compact;
            self.last_safe_width_dip = None;
            self.last_im_wing_rect_dip = None;
            self.last_polled_cursor_inside = None;
            self.last_media = None;
            self.last_lyric_line.clear();
            self.last_network = None;
            self.im_app_icon_cache.clear();
            self.abort_active_bridge_and_drag(runtime);
            if let Some(h) = &self.island_handle {
                h.update(|st, _| st.reset_for_disable());
            }
            self.detached_pool.close_all(runtime);
            self.sync_shared_hud_visibility();
            return self.hide_main_surface(true);
        }

        if prev_dock_mode != self.prefs.dock_mode
            || prev_liquid_bridge != self.prefs.enable_liquid_bridge
        {
            self.abort_active_bridge_and_drag(runtime);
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
            self.last_polled_cursor_inside = None;
        }
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.set_exclude_from_capture(self.prefs.exclude_from_capture);
        }
        self.sync_file_drop_target();

        if !was_enabled {
            self.user_toggled_hidden = false;
            let topo = runtime.current_monitor_topology();
            if clamp_detached_slots_for_topology(&mut self.prefs, &topo) {
                let clamped = self.prefs.detached_plugins.clone();
                let _ = runtime.commit_settings(|cfg| {
                    cfg.preferences.island.detached_plugins = clamped;
                });
            }
        }

        self.sync_shared_hud_visibility();
        self.push_config_and_cards_to_ui(runtime);
        let op = if self.should_be_visible() {
            self.ensure_main_window_shown(runtime)
        } else {
            self.hide_main_surface(false)
        };
        self.reconcile_detached_pool(runtime, self_weak);
        op
    }

    /// Retained for `IslandRuntimeHooks` compatibility; scale is fixed at 100%.
    pub(crate) fn preview_scale(&mut self, _scale_percent: Option<u32>, _runtime: &ShellRuntime) {}

    /// Toggles NanoIsland from the global `ShortcutAction::ToggleIsland` hotkey.
    pub(crate) fn toggle_from_shortcut(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            let mut next = self.prefs.clone();
            next.enabled = true;
            let _ = runtime.commit_settings(|cfg| cfg.preferences.island.enabled = true);
            if next.show_media_lyrics
                && let Some(hub) = runtime.os_services_hub()
            {
                hub.set_media_collection(true);
            }
            runtime.refresh_finder_services();
            runtime.sync_island_plugin_mounts();
            if let Some(cb) = std::sync::OnceLock::get(&runtime.shortcut_reload_cb) {
                cb();
            }
            let op = self.sync_preferences(&next, runtime, self_weak);
            runtime.refresh_settings_window();
            return op;
        }

        self.abort_active_bridge_and_drag(runtime);
        if self.user_toggled_hidden {
            self.user_toggled_hidden = false;
            self.sync_shared_hud_visibility();
            let suppressed = !self.should_be_visible();
            self.detached_pool.set_suppressed(suppressed);
            if let Some(h) = &self.island_handle {
                h.update(|_, tx| tx.wake_after(Duration::ZERO));
            }
            if !suppressed {
                return self.ensure_main_window_shown(runtime);
            }
        } else if let Some(h) = &self.island_handle {
            if self.phase == IslandPhase::Expanded {
                self.user_toggled_hidden = true;
                self.phase = IslandPhase::Compact;
                self.last_polled_cursor_inside = None;
                self.sync_shared_hud_visibility();
                h.update(|st, tx| {
                    st.collapse();
                    st.expand_progress.snap(0.0);
                    tx.wake_after(Duration::ZERO);
                });
                self.detached_pool.set_suppressed(true);
                return self.hide_main_surface(false);
            } else {
                h.update(|st, tx| {
                    st.toggle_expand();
                    tx.wake_after(Duration::ZERO);
                });
                self.phase = IslandPhase::Expanded;
                self.last_polled_cursor_inside = None;
                if self.last_window_rect_px.is_none() {
                    self.reposition_main_window(runtime, true);
                } else if !self.screenshot_yielded
                    && let Some(surf) = self.surface.as_ref()
                {
                    let _ = surf.ensure_topmost();
                }
            }
        }
        MainWindowOp::None
    }

    /// Reacts to `IslandPhase` transitions reported by `NanoIslandState`.
    ///
    /// Because the main HWND uses a fixed generous transparent canvas across
    /// `HiddenEdge <-> Compact <-> Expanded`, normal phase changes never resize or relocate the
    /// HWND; waking out of `HiddenEdge` only re-asserts topmost Z-order above the top MenuBar.
    pub(crate) fn on_phase_changed(&mut self, next: IslandPhase, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        self.sync_im_app_icons_to_ui(runtime);
        let prev = self.phase;
        self.phase = next;
        self.last_polled_cursor_inside = None;
        if self.bridge_session.is_some() || self.main_drag.is_some() || !self.should_be_visible() {
            return;
        }
        if self.last_window_rect_px.is_none() {
            self.reposition_main_window(runtime, true);
        } else {
            self.sync_top_edge_exclusion(runtime);
        }
        if prev == IslandPhase::HiddenEdge
            && matches!(next, IslandPhase::Compact | IslandPhase::Expanded)
            && !self.screenshot_yielded
            && let Some(surf) = self.surface.as_ref()
        {
            let _ = surf.ensure_topmost();
        }
    }

    /// Processes coalesced cursor & mouse-press ticks from the global `autohide_poller`:
    /// - `HiddenEdge`: wakes cleanly when the cursor enters the generous edge wake hot-zone.
    /// - `Expanded`: collapses immediately on outside click, and drives Daozai's 120ms hover-leave
    ///   watchdog via `sync_external_cursor_presence` ONLY on inside/outside edge transitions.
    /// - `Compact`: reliably drives hover entry even if MenuBar briefly raced Z-order.
    pub(crate) fn on_cursor_poller_tick(
        &mut self,
        cursor_px: Option<(i32, i32)>,
        mouse_pressed_edge: bool,
        now_ms: u64,
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled
            || !self.should_be_visible()
            || self.bridge_session.is_some()
            || self.main_drag.is_some()
        {
            return;
        }
        let dpi = self.active_dpi_scale.max(0.5);
        let now_secs = now_ms as f64 / 1000.0;
        match self.phase {
            IslandPhase::HiddenEdge => {
                let inside_wake = cursor_px.is_some_and(|(cx, cy)| {
                    self.compute_wake_zone_screen_rect_px(runtime)
                        .contains(cx, cy)
                });
                if self.last_polled_cursor_inside == Some(inside_wake) {
                    return;
                }
                self.last_polled_cursor_inside = Some(inside_wake);
                if inside_wake {
                    if !self.screenshot_yielded
                        && let Some(surf) = self.surface.as_ref()
                    {
                        let _ = surf.ensure_topmost();
                    }
                    if let Some(h) = &self.island_handle {
                        h.update(|st, tx| {
                            if st.wake_from_edge_proximity() {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
            }
            IslandPhase::Expanded => {
                let cap_rect = match (
                    self.live_capsule_screen_rect_px(),
                    self.main_capsule_screen_rect_px(IslandPhase::Expanded),
                ) {
                    (Some(a), Some(b)) => RectPx::new(
                        a.left.min(b.left),
                        a.top.min(b.top),
                        a.right.max(b.right),
                        a.bottom.max(b.bottom),
                    ),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => return,
                };
                if mouse_pressed_edge
                    && cursor_px.is_some_and(|(cx, cy)| {
                        !cap_rect.contains(cx, cy)
                            && !self
                                .im_wing_screen_rect_px()
                                .is_some_and(|w| w.contains(cx, cy))
                            && !self
                                .alert_screen_rect_px()
                                .is_some_and(|a| a.contains(cx, cy))
                    })
                {
                    self.last_polled_cursor_inside = Some(false);
                    if let Some(h) = &self.island_handle {
                        h.update(|st, tx| {
                            if st.collapse_from_external_focus_loss() {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                    return;
                }
                let tol = (8.0 * dpi).round() as i32;
                let inside_with_tol = cursor_px.is_some_and(|(cx, cy)| {
                    self.cursor_inside_island_or_im_wing_px(cap_rect, cx, cy, tol, true)
                });
                if self.last_polled_cursor_inside != Some(inside_with_tol) {
                    self.last_polled_cursor_inside = Some(inside_with_tol);
                    if let Some(h) = &self.island_handle {
                        h.update(move |st, tx| {
                            if st.sync_external_cursor_presence(inside_with_tol, now_secs) {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
            }
            IslandPhase::Compact => {
                // Use the settled Compact capsule footprint rather than the live shrinking
                // Expanded rect so a cursor outside the compact pill cannot falsely re-enter
                // mid-collapse and bounce the card back open.
                let Some(cap_rect) = self
                    .main_capsule_screen_rect_px(IslandPhase::Compact)
                    .or_else(|| self.live_capsule_screen_rect_px())
                else {
                    return;
                };
                let wake_zone = self.compute_wake_zone_screen_rect_px(runtime);
                let inside = cursor_px.is_some_and(|(cx, cy)| {
                    self.cursor_inside_island_or_im_wing_px(cap_rect, cx, cy, 0, false)
                        || wake_zone.contains(cx, cy)
                });
                if self.last_polled_cursor_inside != Some(inside) {
                    self.last_polled_cursor_inside = Some(inside);
                    if inside
                        && !self.screenshot_yielded
                        && let Some(surf) = self.surface.as_ref()
                    {
                        let _ = surf.ensure_topmost();
                    }
                    if let Some(h) = &self.island_handle {
                        h.update(move |st, tx| {
                            if st.sync_external_cursor_presence(inside, now_secs) {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
            }
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge => {}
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
        self.last_polled_cursor_inside = Some(false);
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
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        self.refresh_cached_appearance(runtime);
        let dark = self.dark_mode;
        let rt_flag = self.reduce_transparency;
        let rm_flag = self.reduce_motion;
        let blur = self.blur_percent;
        let locale = self.locale;
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.dark_mode = dark;
                st.reduce_transparency = rt_flag;
                st.reduce_motion = rm_flag;
                st.blur_percent = blur;
                st.locale = locale;
            });
        }
        self.reconcile_detached_pool(runtime, self_weak);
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

    /// Pushes live `(down_kbps, up_kbps)` throughput (no-op when disabled or feature off).
    pub(crate) fn push_network(&mut self, down_kbps: f32, up_kbps: f32) {
        if !self.prefs.enabled || !self.prefs.show_network_speed {
            return;
        }
        let net = IslandNetworkActivity { down_kbps, up_kbps };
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

    /// Displays a transient system HUD notification inside NanoIsland; returns `(handled, MainWindowOp)`.
    pub(crate) fn push_hud(
        &mut self,
        hud: IslandSystemHudActivity,
        runtime: &ShellRuntime,
    ) -> (bool, MainWindowOp) {
        if !self.should_be_visible() || !self.prefs.show_system_hud {
            return (false, MainWindowOp::None);
        }
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.trigger_system_hud(hud));
            let op = self.ensure_main_window_shown(runtime);
            (true, op)
        } else {
            (false, MainWindowOp::None)
        }
    }

    /// Refreshes mounted & detached widget plugin trees from `DesktopWidgetsController` without
    /// clobbering existing trees on lock contention.
    pub(crate) fn sync_widget_trees(&mut self, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        self.sync_im_app_icons_to_ui(runtime);
        if let Some((cards, ids)) =
            try_build_plugin_cards_and_ids(&self.prefs.mounted_plugins, runtime, self.locale)
            && let Some(h) = &self.island_handle
        {
            h.update(move |st, _| {
                st.mounted_cards = cards;
                st.plugin_instance_ids = ids;
            });
        }
        self.detached_pool
            .refresh_widget_trees(runtime, self.locale);
    }

    /// Updates fullscreen & maximized avoidance state across main & detached island surfaces,
    /// honoring piercing alert exemptions.
    pub(crate) fn sync_ecology_state(
        &mut self,
        fullscreen_monitors: &[isize],
        maximized_monitors: &[isize],
        runtime: &ShellRuntime,
    ) -> MainWindowOp {
        if !self.prefs.enabled {
            return MainWindowOp::None;
        }
        self.sync_im_app_icons_to_ui(runtime);
        let quns = if self.is_headless {
            5
        } else {
            query_user_notification_state()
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
            self.abort_active_bridge_and_drag(runtime);
            self.detached_pool.set_suppressed(true);
            self.hide_main_surface(false)
        } else {
            self.detached_pool.set_suppressed(false);
            if self.should_be_visible() {
                self.ensure_main_window_shown(runtime)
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
        runtime: &ShellRuntime,
    ) {
        if !self
            .detached_pool
            .remove_externally_closed_entry(widget_id, generation, runtime)
        {
            return;
        }
        let before = self.prefs.detached_plugins.len();
        self.prefs
            .detached_plugins
            .retain(|s| !s.widget_id.eq_ignore_ascii_case(widget_id));
        if self.prefs.detached_plugins.len() != before {
            let wid = widget_id.to_owned();
            let _ = runtime.commit_settings(|cfg| {
                cfg.preferences
                    .island
                    .detached_plugins
                    .retain(|s| !s.widget_id.eq_ignore_ascii_case(&wid));
            });
            runtime.refresh_settings_window();
        }
    }

    /// Tears down main and detached island windows during shell exit WITHOUT shutting down
    /// `module_hub` under the controller lock (callers invoke `module_hub.shutdown()` unlocked).
    pub(crate) fn shutdown(&mut self, runtime: &ShellRuntime) -> MainWindowOp {
        self.bridge_session = None;
        self.main_drag = None;
        self.user_toggled_hidden = true;
        self.sync_shared_hud_visibility();
        if let Some(surf) = self.surface.as_ref() {
            let _ = surf.end_pointer_drag_capture();
        }
        self.detached_pool.close_all(runtime);
        self.hide_main_surface(true)
    }

    fn refresh_cached_appearance(&mut self, runtime: &ShellRuntime) {
        self.dark_mode = runtime.effective_dark_theme();
        self.reduce_transparency = runtime.effective_reduce_transparency();
        self.reduce_motion = runtime.effective_reduce_motion();
        self.locale = runtime.locale();
        self.blur_percent = runtime
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .blur;
    }

    /// Extracts and pushes newly seen real Win32 / Dock / Launcher icons for active IM unreads
    /// into [`NanoIslandState`] at most once per `ImAppKind`.
    pub(crate) fn sync_im_app_icons_to_ui(&mut self, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        let snap = self.module_hub.snapshot_cached();
        let icons = self
            .im_app_icon_cache
            .collect_new_icons_for_unreads(&snap.devices.im_unreads, runtime);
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

    fn push_config_and_cards_to_ui(&mut self, runtime: &ShellRuntime) {
        self.sync_im_app_icons_to_ui(runtime);
        let mut ui_cfg = prefs_to_ui_config(&self.prefs);
        ui_cfg.scale_percent = self.effective_scale_percent();
        let v2_cfg = prefs_to_v2_config(&self.prefs);
        let hub_snap = self.module_hub.snapshot_cached();
        let dark = self.dark_mode;
        let rt_flag = self.reduce_transparency;
        let rm_flag = self.reduce_motion;
        let blur = self.blur_percent;
        let locale = self.locale;
        let cards_and_ids =
            try_build_plugin_cards_and_ids(&self.prefs.mounted_plugins, runtime, locale);
        if let Some(h) = &self.island_handle {
            h.update(move |st, tx| {
                st.dark_mode = dark;
                st.reduce_transparency = rt_flag;
                st.reduce_motion = rm_flag;
                st.blur_percent = blur;
                st.locale = locale;
                st.enabled_catalog_cards.clear();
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

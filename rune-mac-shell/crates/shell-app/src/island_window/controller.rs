//! `NanoIslandController`: lazy zero-overhead lifecycle, Win32 `IslandSurfaceController`
//! attachment, frame-locked `HostBackdrop` + precision `WM_NCHITTEST` hit-region sync, multi-edge
//! physical-pixel placement, cross-window GPU Liquid Bridge coordination with 64/80 DIP hysteresis
//! & immediate VRAM contraction, and fullscreen/screenshot cooperation.

use std::sync::{Arc, Mutex, Weak};

use rune::{AppHandle, WindowHandle};
use shell_compositor::island_surface::{
    IslandDockEdge, IslandPlacementInput, IslandSurfaceController,
    compute_auto_hide_probe_rect_px, compute_island_window_rect_px,
};
use shell_compositor::{BackdropRegion, RectPx};
use shell_ui::UiLocale;
use shell_ui::island::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, IslandColorScheme, IslandDockMode,
    IslandMediaActivity, IslandPhase, IslandStyleMode, IslandSystemHudActivity, NanoIslandState,
};
use shell_win32::{DisplayDescriptor, NanoIslandPreferences, get_cursor_pos_px, log_warn};

use crate::os_services::wpn::query_user_notification_state;
use crate::state::ShellRuntime;

use super::bridge::BridgeSession;
use super::config::{
    align_to_compositor_align, apply_compact_oled_shift_px, compute_menubar_safe_center_gap_px,
    dock_edge_to_island_edge, dock_mode_to_compositor_edge, island_backdrop_style,
    prefs_to_ui_config, prefs_to_v2_config, should_enable_island_backdrop,
    should_suppress_island_for_ecology,
};
use super::data_bridge::build_plugin_cards_for_island;
use super::detached_pool::{
    DetachedAppearance, DetachedIslandPool, clamp_detached_slots_for_topology,
};
use super::module_hub::IslandModuleHub;

/// Outer shadow breathing margin (DIP) around the compact/expanded capsule inside the main window.
const MAIN_WINDOW_SHADOW_PAD_DIP: f32 = 16.0;

/// Per-frame visual state snapshot read in `.on_frame_drawn` without re-locking Rune state.
#[derive(Clone, Debug)]
pub(crate) struct IslandFrameSnapshot {
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) reduce_transparency: bool,
    pub(crate) phase: IslandPhase,
    pub(crate) capsule_rect_dip: [f32; 4],
    pub(crate) detached_rect_dip: Option<[f32; 4]>,
}

/// Central `Send` controller coordinating the main NanoIsland overlay window and its detached
/// floating module pool.
pub struct NanoIslandController {
    pub(super) island_handle: Option<AppHandle<NanoIslandState>>,
    window_handle: Option<WindowHandle>,
    surface: Option<IslandSurfaceController>,
    pub(super) prefs: NanoIslandPreferences,
    pub(super) is_headless: bool,
    dark_mode: bool,
    reduce_transparency: bool,
    reduce_motion: bool,
    blur_percent: u32,
    locale: UiLocale,
    phase: IslandPhase,
    user_toggled_hidden: bool,
    ecology_suppressed: bool,
    screenshot_yielded: bool,
    active_monitor_hmon: isize,
    pub(super) active_monitor_bounds_px: RectPx,
    pub(super) active_dpi_scale: f32,
    pub(super) last_window_rect_px: Option<RectPx>,
    pub(super) last_compact_rect_px: Option<RectPx>,
    last_hit_rects_dip: Vec<[f32; 4]>,
    pub(super) bridge_session: Option<BridgeSession>,
    pub(super) detached_pool: DetachedIslandPool,
    module_hub: Arc<IslandModuleHub>,
    pending_show: bool,
    preview_scale_override: Option<u32>,
    last_lyric_line: String,
}

impl NanoIslandController {
    /// Creates a dormant [`NanoIslandController`] (`enabled == false` => 0 HWND, 0 GPU).
    pub fn new(is_headless: bool) -> Self {
        Self {
            island_handle: None,
            window_handle: None,
            surface: None,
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
            last_window_rect_px: None,
            last_compact_rect_px: None,
            last_hit_rects_dip: Vec::new(),
            bridge_session: None,
            detached_pool: DetachedIslandPool::default(),
            module_hub: Arc::new(IslandModuleHub::new(is_headless)),
            pending_show: false,
            preview_scale_override: None,
            last_lyric_line: String::new(),
        }
    }

    /// Binds the Rune [`AppHandle<NanoIslandState>`] after `App` creation.
    pub(crate) fn bind_handle(&mut self, handle: AppHandle<NanoIslandState>) {
        self.island_handle = Some(handle);
    }

    /// Returns the shared NanoIsland v2 [`IslandModuleHub`].
    pub(crate) fn module_hub(&self) -> Arc<IslandModuleHub> {
        Arc::clone(&self.module_hub)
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
    #[inline]
    pub(crate) fn hwnd(&self) -> isize {
        self.surface.as_ref().map_or(0, IslandSurfaceController::hwnd)
    }

    /// Returns every live NanoIsland HWND (main + detached floating modules).
    pub(crate) fn all_hwnds(&self) -> Vec<isize> {
        let mut out = self.detached_pool.all_hwnds();
        let main = self.hwnd();
        if main != 0 {
            out.push(main);
        }
        out
    }

    /// Returns the expected physical-pixel size of a detached floating pill on the active monitor.
    pub(crate) fn detached_size_px(&self) -> (i32, i32) {
        let scale = self.effective_scale_percent() as f32 / 100.0;
        let dpi = self.active_dpi_scale.max(0.5);
        (
            (ISLAND_DETACHED_W_DIP * scale * dpi).round().max(1.0) as i32,
            (ISLAND_DETACHED_H_DIP * scale * dpi).round().max(1.0) as i32,
        )
    }

    #[inline]
    pub(super) fn effective_scale_percent(&self) -> u32 {
        self.preview_scale_override
            .unwrap_or(self.prefs.scale_percent)
            .clamp(80, 140)
    }

    #[inline]
    pub(super) fn current_appearance(&self) -> DetachedAppearance {
        let dark_mode =
            IslandColorScheme::from_pref(self.prefs.color_scheme).resolve_dark(self.dark_mode);
        DetachedAppearance {
            style_mode: IslandStyleMode::from_pref(self.prefs.style_mode),
            locale: self.locale,
            dark_mode,
            reduce_transparency: self.reduce_transparency,
            reduce_motion: self.reduce_motion,
            blur_percent: self.blur_percent,
        }
    }

    /// Attaches [`IslandSurfaceController`] on the newly created Rune windowless HWND.
    /// Strict zero-overhead guard: if `enabled == false`, hides immediately without attaching GPU.
    pub(crate) fn attach_hwnd(
        &mut self,
        handle: &WindowHandle,
        hwnd: isize,
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled {
            self.pending_show = false;
            if let Some(app_h) = &self.island_handle {
                app_h.hide();
            }
            return;
        }
        self.window_handle = Some(handle.clone());
        runtime.set_island_hwnd(hwnd);

        let style = island_backdrop_style(
            self.blur_percent,
            IslandStyleMode::from_pref(self.prefs.style_mode),
        );
        let event_hook = self
            .module_hub
            .build_surface_event_hook(self.island_handle.clone());
        match IslandSurfaceController::attach_with_event_hook(hwnd, style, Some(event_hook)) {
            Ok(mut surf) => {
                self.active_dpi_scale = surf.dpi_scale().max(0.5);
                let _ = surf.set_exclude_from_capture(self.prefs.exclude_from_capture);
                surf.set_file_drop_enabled(self.prefs.enable_shelf_clip);
                self.surface = Some(surf);
            }
            Err(err) => {
                log_warn(format!("nano-island IslandSurfaceController::attach failed: {err}"));
                self.surface = None;
            }
        }

        if self.should_be_visible() {
            self.pending_show = false;
            self.reposition_main_window(runtime, true);
        } else {
            self.hide_main_surface(false);
        }
    }

    /// Cleans up [`IslandSurfaceController`] and unregisters own HWND when Rune releases it.
    pub(crate) fn on_hwnd_released(&mut self, runtime: &ShellRuntime) {
        if let Some(surface) = self.surface.take() {
            let old_hwnd = surface.hwnd();
            drop(surface);
            if old_hwnd != 0 {
                runtime.set_island_hwnd(0);
                runtime.unregister_own_hwnd(old_hwnd);
            }
        }
        self.window_handle = None;
        if !self.pending_show {
            self.last_window_rect_px = None;
        }
    }

    /// Frame-locked `HostBackdrop` & precision `WM_NCHITTEST` hit-region sync invoked from
    /// Rune's `.on_frame_drawn`. Disables `HostBackdrop` cleanly in Obsidian OLED or Reduce
    /// Transparency mode.
    pub(crate) fn sync_frame_backdrop(&mut self, snap: &IslandFrameSnapshot) {
        if !self.prefs.enabled {
            return;
        }
        let mut hit_rects = vec![snap.capsule_rect_dip];
        let mut backdrop_regions = Vec::with_capacity(2);
        let cap_r = capsule_corner_radius(snap.phase, snap.capsule_rect_dip);
        backdrop_regions.push(BackdropRegion::new(
            snap.capsule_rect_dip[0],
            snap.capsule_rect_dip[1],
            snap.capsule_rect_dip[2],
            snap.capsule_rect_dip[3],
            cap_r,
        ));
        if let Some(det) = snap.detached_rect_dip {
            hit_rects.push(det);
            backdrop_regions.push(BackdropRegion::new(det[0], det[1], det[2], det[3], 20.0));
        }
        self.sync_hit_regions(&hit_rects);

        let enable_bd = should_enable_island_backdrop(snap.style_mode, snap.reduce_transparency);
        let style = island_backdrop_style(self.blur_percent, snap.style_mode);
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.sync_backdrop_regions(&backdrop_regions, style, enable_bd);
        }
    }

    /// Forwards exact client-local DIP interactive hit rects in physical pixels to
    /// [`IslandSurfaceController::update_hit_regions`] so transparent canvas outside the pill
    /// passes clicks straight through (`HTTRANSPARENT`).
    pub(crate) fn sync_hit_regions(&mut self, rects_dip: &[[f32; 4]]) {
        self.last_hit_rects_dip = rects_dip.to_vec();
        let Some(surf) = self.surface.as_ref() else {
            return;
        };
        let scale = self.active_dpi_scale.max(0.5);
        let rects_px: Vec<RectPx> = rects_dip
            .iter()
            .filter(|r| r[2] > 0.5 && r[3] > 0.5)
            .map(|r| RectPx::from_dip(r[0], r[1], r[2], r[3], scale))
            .collect();
        surf.update_hit_regions(rects_px);
    }

    /// Hot-syncs persisted `NanoIslandPreferences` immediately, lazily opening or fully releasing
    /// the HWND/GPU surface when `enabled` flips.
    pub(crate) fn sync_preferences(
        &mut self,
        next: &NanoIslandPreferences,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        let was_enabled = self.prefs.enabled;
        self.prefs = next.clone();
        self.preview_scale_override = None;
        self.refresh_cached_appearance(runtime);
        self.module_hub.sync_preferences(&self.prefs);

        if !self.prefs.enabled {
            self.bridge_session = None;
            self.user_toggled_hidden = false;
            self.detached_pool.close_all(runtime);
            self.hide_main_surface(true);
            return;
        }
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.set_exclude_from_capture(self.prefs.exclude_from_capture);
            surf.set_file_drop_enabled(self.prefs.enable_shelf_clip);
        }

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

        self.push_config_and_cards_to_ui(runtime);
        if self.should_be_visible() {
            self.ensure_main_window_shown(runtime);
        } else {
            self.hide_main_surface(false);
        }
        self.detached_pool.reconcile_slots(
            &self.prefs.detached_plugins,
            self.current_appearance(),
            self.is_headless,
            runtime,
            self_weak,
        );
    }

    /// Live-previews scale (`80..=140`) without touching disk (`None` restores saved preference).
    pub(crate) fn preview_scale(&mut self, scale_percent: Option<u32>, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        self.preview_scale_override = scale_percent.map(|v| v.clamp(80, 140));
        let eff = self.effective_scale_percent();
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.config.scale_percent = eff);
        }
        if self.should_be_visible() {
            self.reposition_main_window(runtime, true);
        }
    }

    /// Toggles NanoIsland from the global `ShortcutAction::ToggleIsland` hotkey.
    pub(crate) fn toggle_from_shortcut(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            let mut next = self.prefs.clone();
            next.enabled = true;
            let _ = runtime.commit_settings(|cfg| cfg.preferences.island.enabled = true);
            self.sync_preferences(&next, runtime, self_weak);
            runtime.refresh_settings_window();
            return;
        }
        if self.user_toggled_hidden {
            self.user_toggled_hidden = false;
            if self.should_be_visible() {
                self.ensure_main_window_shown(runtime);
            }
        } else if let Some(h) = &self.island_handle {
            if self.phase == IslandPhase::Expanded {
                self.user_toggled_hidden = true;
                h.update(|st, _| st.collapse());
                self.hide_main_surface(false);
            } else {
                h.update(|st, _| st.toggle_expand());
                self.phase = IslandPhase::Expanded;
                self.reposition_main_window(runtime, true);
            }
        }
    }

    /// Reacts to `IslandPhase` transitions reported by `NanoIslandState` (expanding/contracting
    /// physical bounds tightly to match compact, expanded, or edge-strip geometry).
    pub(crate) fn on_phase_changed(&mut self, next: IslandPhase, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        self.phase = next;
        if self.bridge_session.is_none() && self.should_be_visible() {
            self.reposition_main_window(runtime, true);
        }
    }

    /// Synchronizes global dark/light theme, Reduce Transparency, Reduce Motion, blur, and locale.
    pub(crate) fn sync_appearance(&mut self, runtime: &Arc<ShellRuntime>, self_weak: &Weak<Mutex<Self>>) {
        if !self.prefs.enabled {
            return;
        }
        self.refresh_cached_appearance(runtime);
        let dark = self.dark_mode;
        let rt_flag = self.reduce_transparency;
        let rm_flag = self.reduce_motion;
        let locale = self.locale;
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.dark_mode = dark;
                st.reduce_transparency = rt_flag;
                st.reduce_motion = rm_flag;
                st.locale = locale;
            });
        }
        self.detached_pool.reconcile_slots(
            &self.prefs.detached_plugins,
            self.current_appearance(),
            self.is_headless,
            runtime,
            self_weak,
        );
    }

    /// Pushes live media playback state (no-op when disabled or `show_media_lyrics == false`).
    pub(crate) fn push_media(&mut self, mut media: IslandMediaActivity) {
        if !self.prefs.enabled || !self.prefs.show_media_lyrics {
            return;
        }
        if media.lyric_line.is_empty() && !self.last_lyric_line.is_empty() {
            media.lyric_line = self.last_lyric_line.clone();
        }
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.media = Some(media);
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
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                if let Some(media) = &mut st.media {
                    media.lyric_line = next;
                }
            });
        }
    }

    /// Pushes live `(down_kbps, up_kbps)` throughput (no-op when disabled or feature off).
    pub(crate) fn push_network(&mut self, down_kbps: f32, up_kbps: f32) {
        if !self.prefs.enabled || !self.prefs.show_network_speed {
            return;
        }
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.network = Some(shell_ui::island::IslandNetworkActivity { down_kbps, up_kbps });
            });
        }
    }

    /// Displays a transient system HUD notification inside NanoIsland; returns `true` if handled.
    pub(crate) fn push_hud(&mut self, hud: IslandSystemHudActivity, runtime: &ShellRuntime) -> bool {
        if !self.prefs.enabled || !self.prefs.show_system_hud || self.ecology_suppressed {
            return false;
        }
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.trigger_system_hud(hud));
            if self.should_be_visible() {
                self.ensure_main_window_shown(runtime);
            }
            true
        } else {
            false
        }
    }

    /// Refreshes mounted widget plugin trees from `DesktopWidgetsController` (no-op when disabled).
    pub(crate) fn sync_widget_trees(&mut self, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        let cards = build_plugin_cards_for_island(&self.prefs.mounted_plugins, runtime, self.locale);
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| st.mounted_cards = cards);
        }
    }

    /// Updates fullscreen & maximized avoidance state across main & detached island surfaces.
    pub(crate) fn sync_ecology_state(
        &mut self,
        fullscreen_monitors: &[isize],
        maximized_monitors: &[isize],
        runtime: &ShellRuntime,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let quns = if self.is_headless {
            5
        } else {
            query_user_notification_state()
        };
        let suppressed = should_suppress_island_for_ecology(
            &self.prefs,
            self.active_monitor_hmon,
            fullscreen_monitors,
            maximized_monitors,
            quns,
        );
        if suppressed == self.ecology_suppressed {
            return;
        }
        self.ecology_suppressed = suppressed;
        if suppressed {
            self.hide_main_surface(false);
            self.detached_pool.set_suppressed(true);
        } else {
            self.detached_pool.set_suppressed(false);
            if self.should_be_visible() {
                self.ensure_main_window_shown(runtime);
            }
        }
    }

    /// Applies screenshot yield (`yield_below_screenshot` / `ensure_topmost`) across main &
    /// detached island surfaces.
    #[allow(dead_code)]
    pub(crate) fn apply_screenshot_yield(&mut self, yielded: bool, target: Option<isize>) {
        self.screenshot_yielded = yielded;
        if !self.prefs.enabled {
            return;
        }
        if let Some(surf) = self.surface.as_ref()
            && surf.is_visible()
        {
            if yielded {
                let _ = surf.yield_below_screenshot(target);
            } else {
                let _ = surf.ensure_topmost();
            }
        }
        self.detached_pool.apply_screenshot_yield(yielded, target);
    }

    /// Re-clamps detached slots and repositions main island on monitor topology / DPI changes.
    pub(crate) fn on_display_topology_changed(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if !self.prefs.enabled {
            return;
        }
        let topo = runtime.current_monitor_topology();
        if clamp_detached_slots_for_topology(&mut self.prefs, &topo) {
            let clamped = self.prefs.detached_plugins.clone();
            let _ = runtime.commit_settings(|cfg| {
                cfg.preferences.island.detached_plugins = clamped;
            });
        }
        self.detached_pool.reconcile_slots(
            &self.prefs.detached_plugins,
            self.current_appearance(),
            self.is_headless,
            runtime,
            self_weak,
        );
        if self.should_be_visible() {
            self.reposition_main_window(runtime, true);
        }
    }

    /// Cleanly tears down main and detached island windows during shell exit.
    pub(crate) fn shutdown(&mut self, runtime: &ShellRuntime) {
        self.module_hub.shutdown();
        self.bridge_session = None;
        self.detached_pool.close_all(runtime);
        self.hide_main_surface(true);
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

    fn push_config_and_cards_to_ui(&mut self, runtime: &ShellRuntime) {
        let mut ui_cfg = prefs_to_ui_config(&self.prefs);
        ui_cfg.scale_percent = self.effective_scale_percent();
        let v2_cfg = prefs_to_v2_config(&self.prefs);
        let hub_snap = self.module_hub.snapshot();
        let dark = self.dark_mode;
        let rt_flag = self.reduce_transparency;
        let rm_flag = self.reduce_motion;
        let locale = self.locale;
        let cards = build_plugin_cards_for_island(&self.prefs.mounted_plugins, runtime, locale);
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.config = ui_cfg;
                st.v2 = v2_cfg;
                st.set_hub_snapshot(hub_snap);
                st.dark_mode = dark;
                st.reduce_transparency = rt_flag;
                st.reduce_motion = rm_flag;
                st.locale = locale;
                st.mounted_cards = cards;
            });
        }
    }

    fn ensure_main_window_shown(&mut self, runtime: &ShellRuntime) {
        if !self.prefs.enabled {
            return;
        }
        if self.surface.is_none() {
            let (rect_px, _) = self.compute_main_rect_px(runtime, self.phase);
            self.last_window_rect_px = Some(rect_px);
            self.pending_show = true;
            if let Some(h) = &self.island_handle {
                h.set_position((rect_px.left, rect_px.top));
                h.show();
            }
            return;
        }
        if let Some(h) = &self.island_handle {
            h.show();
        }
        self.reposition_main_window(runtime, true);
    }

    fn hide_main_surface(&mut self, release_gpu: bool) {
        self.pending_show = false;
        if let Some(surf) = self.surface.as_mut() {
            let _ = surf.hide();
        }
        if release_gpu && let Some(h) = &self.island_handle {
            h.hide();
        }
    }

    pub(super) fn apply_main_bounds_px(&mut self, rect_px: RectPx, show: bool) {
        self.last_window_rect_px = Some(rect_px);
        if let Some(surf) = self.surface.as_mut() {
            surf.set_dpi_scale(self.active_dpi_scale);
            let _ = surf.set_bounds_px(rect_px, show);
        }
    }

    pub(super) fn reposition_main_window(&mut self, runtime: &ShellRuntime, show: bool) {
        let (base_rect_px, safe_width_dip) = self.compute_main_rect_px(runtime, self.phase);
        let dpi = self.active_dpi_scale.max(0.5);
        let horizontal = !IslandDockMode::from_pref(self.prefs.dock_mode).is_vertical();
        let (rect_px, oled_dip) = apply_compact_oled_shift_px(
            base_rect_px,
            self.active_monitor_bounds_px,
            dpi,
            horizontal,
            self.prefs.oled_pixel_shift && self.phase == IslandPhase::Compact,
        );
        if self.phase == IslandPhase::Compact {
            self.last_compact_rect_px = Some(rect_px);
        }
        let canvas_dip = (rect_px.width() as f32 / dpi, rect_px.height() as f32 / dpi);
        if let Some(h) = &self.island_handle {
            h.update(move |st, _| {
                st.canvas_size_dip = canvas_dip;
                st.menubar_safe_width_dip = safe_width_dip;
                st.oled_shift_dip = oled_dip;
            });
        }
        self.apply_main_bounds_px(rect_px, show);
    }

    fn resolve_target_monitor(&self, runtime: &ShellRuntime) -> Option<DisplayDescriptor> {
        let topo = runtime.current_monitor_topology();
        if self.prefs.monitor_policy == 1
            && let Some((cx, cy)) = get_cursor_pos_px()
            && let Some(&desc) = topo.monitor_at_point(cx, cy)
        {
            return Some(desc);
        }
        topo.primary().copied().or_else(|| topo.monitors().first().copied())
    }

    pub(super) fn compute_main_rect_px(
        &mut self,
        runtime: &ShellRuntime,
        phase: IslandPhase,
    ) -> (RectPx, Option<f32>) {
        let mon = self.resolve_target_monitor(runtime);
        let (hmon, is_primary, mon_bounds, work_area, dpi_scale) = match mon {
            Some(desc) => {
                let (l, t, r, b) = desc.metrics.monitor_rect_px();
                let (wl, wt, wr, wb) = desc.work_rect_px();
                (
                    desc.hmonitor,
                    desc.is_primary,
                    RectPx::new(l, t, r, b),
                    RectPx::new(wl, wt, wr, wb),
                    desc.metrics.scale.max(0.5),
                )
            }
            None => (
                0,
                true,
                self.active_monitor_bounds_px,
                self.active_monitor_bounds_px,
                self.active_dpi_scale.max(0.5),
            ),
        };
        self.active_monitor_hmon = hmon;
        self.active_monitor_bounds_px = mon_bounds;
        self.active_dpi_scale = dpi_scale;

        let edge = dock_mode_to_compositor_edge(self.prefs.dock_mode);
        let align = align_to_compositor_align(self.prefs.horizontal_align);
        if phase == IslandPhase::HiddenEdge {
            let probe = compute_auto_hide_probe_rect_px(edge, align, mon_bounds, dpi_scale);
            return (probe, None);
        }

        let layout = runtime.current_layout();
        let menubar_h_px = layout.menubar_size_px.1 as i32;
        let safe_gap_px = if edge == IslandDockEdge::TopMenubarFusion {
            compute_menubar_safe_center_gap_px(hmon, is_primary, mon_bounds, dpi_scale)
        } else {
            None
        };
        let safe_width_dip = safe_gap_px.map(|[l, r]| ((r - l).max(0) as f32) / dpi_scale);

        let mut probe_state = NanoIslandState::new(prefs_to_ui_config(&self.prefs));
        probe_state.v2 = prefs_to_v2_config(&self.prefs);
        probe_state.config.scale_percent = self.effective_scale_percent();
        probe_state.menubar_safe_width_dip = safe_width_dip;
        let (body_w_dip, body_h_dip) = match phase {
            IslandPhase::Expanded => probe_state.expanded_size_dip(),
            _ => probe_state.compact_size_dip(),
        };
        let pad = if edge == IslandDockEdge::TopMenubarFusion && phase == IslandPhase::Compact {
            8.0
        } else {
            MAIN_WINDOW_SHADOW_PAD_DIP
        };
        let surf_w_px = ((body_w_dip + pad * 2.0) * dpi_scale).ceil().max(1.0) as i32;
        let surf_h_px = ((body_h_dip + pad * 2.0) * dpi_scale).ceil().max(1.0) as i32;

        let dock_layout = runtime.current_dock_layout();
        let same_dock_mon =
            hmon == 0 || runtime.active_dock_monitor() == 0 || runtime.active_dock_monitor() == hmon;
        let (dock_edge, dock_rect_px) = if same_dock_mon {
            let (dl, dt, dr, db) = dock_layout.dock_rect_px();
            (
                Some(dock_edge_to_island_edge(runtime.dock_position())),
                Some(RectPx::new(dl, dt, dr, db)),
            )
        } else {
            (None, None)
        };

        let rect = compute_island_window_rect_px(&IslandPlacementInput {
            monitor_bounds_px: mon_bounds,
            work_area_px: work_area,
            menubar_height_px: menubar_h_px,
            menubar_safe_center_gap_px: safe_gap_px,
            dock_edge,
            dock_rect_px,
            surface_size_px: (surf_w_px, surf_h_px),
            island_edge: edge,
            align,
            scale_factor: dpi_scale,
            flush_to_edge: self.prefs.shape_style == 1,
        });
        (rect, safe_width_dip)
    }

    #[cfg(test)]
    pub(crate) fn set_test_monitor_bounds(&mut self, bounds: RectPx, dpi_scale: f32) {
        self.active_monitor_bounds_px = bounds;
        self.active_dpi_scale = dpi_scale;
    }

    #[cfg(test)]
    pub(crate) fn set_test_prefs(&mut self, prefs: NanoIslandPreferences) {
        self.prefs = prefs;
    }

    #[cfg(test)]
    pub(crate) fn set_test_compact_rect(&mut self, rect: RectPx) {
        self.last_compact_rect_px = Some(rect);
        self.last_window_rect_px = Some(rect);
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
    pub(crate) fn detached_pool_len(&self) -> usize {
        self.detached_pool.len()
    }
}

#[inline]
fn capsule_corner_radius(phase: IslandPhase, rect_dip: [f32; 4]) -> f32 {
    match phase {
        IslandPhase::Expanded => 24.0,
        _ => rect_dip[2].min(rect_dip[3]) * 0.5,
    }
}

//! Dynamic pool of standalone detached floating NanoIsland windows (`rune::open_window`),
//! drag capture, bridge visibility handoff, external-close recovery, and recall-all teardown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use nano_config::{DetachedIslandSlot, NanoIslandPreferences};
use nano_i18n::UiLocale;
use rune::{App, AppHandle, AppSpec, WindowHandle, WindowSpec};
use shell_compositor::RectPx;
use shell_compositor::island_surface::IslandSurfaceController;
use shell_island_core::IslandHubSnapshot;

use crate::ui::{
    DetachedIslandState, IslandMediaActivity, IslandNetworkActivity, IslandStyleMode,
    detached_island_window_view,
};

use super::bridge_api::{
    IslandBackdropCaptureHandle, IslandHostBridge, IslandOpticalLensProbe,
    NoopIslandOpticalLensProbe, extract_win32_hwnd, island_overlay_window_options,
};
use super::config::{
    should_hide_island_host_backdrop_for_optical_lens, should_use_island_optical_lens,
};
use super::controller::NanoIslandController;
use super::data_bridge::plugin_metadata;
pub(crate) use super::detached_full_card::{
    card_rect_to_window_rect_px, full_card_detached_size_px, slot_rect_px,
};
use super::detached_full_card::{
    build_initial_detached_state, detached_card_hit_rect_px, is_media_detached_key,
    is_network_detached_key, try_resolve_detached_tree,
};
pub(crate) use super::detached_surface::{
    PendingDetachedBackdrop, clamp_detached_slots_for_topology,
};
use super::detached_surface::{
    DetachedSharedState, apply_suppressed_to_surface, clear_pending_backdrop,
    handle_detached_frame_drawn, handle_detached_window_attached, handle_detached_window_released,
    resolve_slot_dpi_scale, sync_detached_backdrop,
};
use super::module_hub::IslandModuleHub;
use super::page_summary::format_builtin_page_summary;
use super::placement::unregister_live_hwnd;

static NEXT_DETACHED_ENTRY_GEN: AtomicU64 = AtomicU64::new(1);

/// Appearance & visibility snapshot propagated to detached floating island windows.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DetachedAppearance {
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) locale: UiLocale,
    pub(crate) dark_mode: bool,
    pub(crate) reduce_transparency: bool,
    pub(crate) reduce_motion: bool,
    pub(crate) blur_percent: u32,
    pub(crate) glass_tinted: bool,
    pub(crate) allow_screenshots: bool,
    pub(crate) exclude_from_capture: bool,
    pub(crate) suppressed: bool,
    pub(crate) album_accent_rgb: Option<[u8; 3]>,
}

/// Bundled reconciliation context passed from [`NanoIslandController`] into [`DetachedIslandPool`].
pub(crate) struct DetachedPoolContext<'a> {
    pub(crate) appearance: DetachedAppearance,
    pub(crate) is_headless: bool,
    pub(crate) host: &'a Arc<dyn IslandHostBridge>,
    pub(crate) controller_weak: &'a Weak<Mutex<NanoIslandController>>,
    pub(crate) module_hub: &'a IslandModuleHub,
    pub(crate) last_media: Option<&'a IslandMediaActivity>,
    pub(crate) last_network: Option<IslandNetworkActivity>,
    pub(crate) live_hwnds: &'a Arc<RwLock<Vec<isize>>>,
}

pub(crate) struct DetachedWindowEntry {
    pub(crate) generation: u64,
    pub(crate) slot: DetachedIslandSlot,
    pub(crate) app_handle: Option<AppHandle<DetachedIslandState>>,
    pub(crate) window_handle: Option<WindowHandle>,
    pub(crate) surface: Arc<Mutex<Option<IslandSurfaceController>>>,
    pub(crate) capture: Arc<Mutex<Option<Box<dyn IslandBackdropCaptureHandle>>>>,
    pub(crate) optical_probe: Arc<dyn IslandOpticalLensProbe>,
    pub(crate) hwnd: Arc<AtomicIsize>,
    pub(crate) live_hwnds: Arc<RwLock<Vec<isize>>>,
    pub(crate) closing_intentionally: Arc<AtomicBool>,
    pub(crate) released_or_failed: Arc<AtomicBool>,
    pub(crate) suppressed: Arc<AtomicBool>,
    pub(crate) last_win_rect_px: Arc<Mutex<RectPx>>,
    pub(crate) allow_screenshots_flag: Arc<AtomicBool>,
    pub(crate) pending_backdrop: Arc<Mutex<Option<PendingDetachedBackdrop>>>,
    pub(crate) hidden_for_bridge: bool,
    pub(crate) drag_grab_offset_px: Option<(i32, i32)>,
    pub(crate) dpi_scale: f32,
    pub(crate) last_rect_px: RectPx,
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) reduce_transparency: bool,
    pub(crate) blur_percent: u32,
    pub(crate) exclude_from_capture: bool,
    pub(crate) allow_screenshots: bool,
}

impl DetachedWindowEntry {
    fn current_hwnd(&self) -> isize {
        self.hwnd.load(Ordering::Acquire)
    }

    fn is_zombie(&self, is_headless: bool) -> bool {
        !is_headless
            && self.released_or_failed.load(Ordering::Acquire)
            && self.current_hwnd() == 0
            && self.surface.lock().is_ok_and(|g| g.is_none())
    }
}

/// Manages all currently detached standalone floating NanoIsland windows.
#[derive(Default)]
pub(crate) struct DetachedIslandPool {
    entries: HashMap<String, DetachedWindowEntry>,
}

#[cfg(test)]
impl DetachedIslandPool {
    pub(crate) fn insert_test_entry(&mut self, widget_id: String, entry: DetachedWindowEntry) {
        self.entries.insert(widget_id, entry);
    }
}

impl DetachedIslandPool {
    /// Returns the number of active detached entries in the pool.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when `widget_id` already has a live (non-zombie) detached entry in the pool.
    pub(crate) fn has_live_entry(&self, widget_id: &str, is_headless: bool) -> bool {
        self.entries
            .get(&widget_id.to_ascii_lowercase())
            .is_some_and(|e| !e.is_zombie(is_headless))
    }

    /// Returns all currently attached Win32 HWNDs across detached floating windows.
    pub(crate) fn all_hwnds(&self) -> Vec<isize> {
        self.entries
            .values()
            .filter_map(|e| {
                let h = e.current_hwnd();
                (h != 0).then_some(h)
            })
            .collect()
    }

    /// Reconciles live detached windows against `slots`.
    pub(crate) fn reconcile_slots(
        &mut self,
        slots: &[DetachedIslandSlot],
        ctx: &DetachedPoolContext<'_>,
    ) {
        let wanted: Vec<String> = slots
            .iter()
            .map(|s| s.widget_id.to_ascii_lowercase())
            .collect();
        let stale: Vec<String> = self
            .entries
            .keys()
            .filter(|k| !wanted.contains(k))
            .cloned()
            .collect();
        for key in stale {
            self.close_slot_key(&key, ctx.host.as_ref());
        }

        let topo = ctx.host.current_monitor_topology();
        let fallback_scale = (ctx.host.current_overlay_layout().scale as f32).max(0.5);
        let (hub_snap, _) = ctx.module_hub.snapshot_arc();
        let island_prefs = ctx.host.island_preferences();
        for slot in slots {
            let key = slot.widget_id.to_ascii_lowercase();
            let mon_scale = resolve_slot_dpi_scale(slot, &topo, fallback_scale);
            let rect_px = slot_rect_px(slot, mon_scale);
            if self
                .entries
                .get(&key)
                .is_some_and(|e| e.is_zombie(ctx.is_headless))
            {
                self.close_slot_key(&key, ctx.host.as_ref());
            }
            if let Some(entry) = self.entries.get_mut(&key) {
                Self::reconcile_existing_entry(
                    entry,
                    slot,
                    rect_px,
                    mon_scale,
                    ctx,
                    &hub_snap,
                    &island_prefs,
                );
                continue;
            }
            let entry =
                self.spawn_detached_entry(slot, rect_px, mon_scale, ctx, &hub_snap, &island_prefs);
            self.entries.insert(key, entry);
        }
    }

    fn reconcile_existing_entry(
        entry: &mut DetachedWindowEntry,
        slot: &DetachedIslandSlot,
        rect_px: RectPx,
        mon_scale: f32,
        ctx: &DetachedPoolContext<'_>,
        hub_snap: &IslandHubSnapshot,
        island_prefs: &NanoIslandPreferences,
    ) {
        entry.slot = slot.clone();
        entry.slot.scale_percent = 100;
        entry.dpi_scale = mon_scale;
        entry.last_rect_px = rect_px;
        entry.style_mode = ctx.appearance.style_mode;
        entry.reduce_transparency = ctx.appearance.reduce_transparency;
        entry.blur_percent = ctx.appearance.blur_percent;
        entry.exclude_from_capture = ctx.appearance.exclude_from_capture;
        entry.allow_screenshots = ctx.appearance.allow_screenshots;
        entry.allow_screenshots_flag.store(
            !ctx.appearance.exclude_from_capture && ctx.appearance.allow_screenshots,
            Ordering::Release,
        );
        if let Ok(mut wr) = entry.last_win_rect_px.lock() {
            *wr = card_rect_to_window_rect_px(rect_px, mon_scale);
        }
        entry
            .suppressed
            .store(ctx.appearance.suppressed, Ordering::Release);
        Self::push_state_update(entry, ctx, hub_snap, island_prefs);
        if let Ok(mut surf_guard) = entry.surface.lock()
            && let Some(surf) = surf_guard.as_mut()
        {
            clear_pending_backdrop(&entry.pending_backdrop);
            let _ = surf.set_exclude_from_capture(ctx.appearance.exclude_from_capture);
            surf.set_dpi_scale(mon_scale);
            surf.update_hit_regions(vec![detached_card_hit_rect_px(rect_px, mon_scale)]);
            if !entry.hidden_for_bridge {
                let s = mon_scale.max(0.5);
                let hide_for_lens = ctx.appearance.blur_percent > 0
                    && should_hide_island_host_backdrop_for_optical_lens(
                        ctx.appearance.style_mode,
                        ctx.appearance.reduce_transparency,
                        entry.optical_probe.has_live_lens_frame(),
                    );
                let bd = PendingDetachedBackdrop {
                    card_dip: (rect_px.width() as f32 / s, rect_px.height() as f32 / s),
                    style_mode: ctx.appearance.style_mode,
                    reduce_transparency: ctx.appearance.reduce_transparency,
                    blur_percent: ctx.appearance.blur_percent,
                    hidden: hide_for_lens,
                    keyboard_focusable: surf.is_keyboard_focusable() && !ctx.appearance.suppressed,
                };
                apply_suppressed_to_surface(
                    surf,
                    rect_px,
                    mon_scale,
                    bd,
                    ctx.appearance.suppressed,
                );
            }
        }
        if let Ok(mut cap_g) = entry.capture.lock()
            && let Some(cap) = cap_g.as_mut()
        {
            let hwnd = entry.current_hwnd();
            let want = !ctx.appearance.suppressed
                && !entry.hidden_for_bridge
                && hwnd != 0
                && ctx.appearance.blur_percent > 0
                && should_use_island_optical_lens(
                    ctx.appearance.style_mode,
                    ctx.appearance.reduce_transparency,
                );
            if want {
                let w = card_rect_to_window_rect_px(rect_px, mon_scale);
                cap.sync_with_lens(
                    hwnd,
                    (w.left, w.top),
                    (w.width(), w.height()),
                    Some([w.left, w.top, w.right, w.bottom]),
                    true,
                    !ctx.appearance.exclude_from_capture && ctx.appearance.allow_screenshots,
                );
            } else {
                cap.stop();
            }
        }
    }

    fn push_state_update(
        entry: &DetachedWindowEntry,
        ctx: &DetachedPoolContext<'_>,
        hub_snap: &IslandHubSnapshot,
        island_prefs: &NanoIslandPreferences,
    ) {
        let Some(handle) = &entry.app_handle else {
            return;
        };
        let appearance = ctx.appearance;
        let key = entry.slot.widget_id.to_ascii_lowercase();
        let (title, summary, accent_rgb) =
            plugin_metadata(&entry.slot.widget_id, appearance.locale);
        let tree_update =
            try_resolve_detached_tree(&entry.slot.widget_id, appearance.locale, ctx.host.as_ref());
        let hub_summary = format_builtin_page_summary(&entry.slot.widget_id, hub_snap);
        let hub = hub_snap.clone();
        let album_accent = hub_snap.album_accent_rgb.or(appearance.album_accent_rgb);
        let show_media_lyrics = island_prefs.show_media_lyrics;
        let show_network_speed = island_prefs.show_network_speed;
        let media_update = is_media_detached_key(&key)
            .then(|| show_media_lyrics.then(|| ctx.last_media.cloned()).flatten());
        let network_update = is_network_detached_key(&key)
            .then(|| show_network_speed.then_some(ctx.last_network).flatten());
        let pinned = entry.slot.pinned;
        let low_cost_igpu = entry.optical_probe.is_low_cost_igpu();
        handle.update(move |st, _| {
            st.title = title;
            st.summary = summary;
            st.accent_rgb = accent_rgb;
            st.style_mode = appearance.style_mode;
            st.locale = appearance.locale;
            st.dark_mode = appearance.dark_mode;
            st.reduce_transparency = appearance.reduce_transparency;
            st.reduce_motion = appearance.reduce_motion;
            st.blur_percent = appearance.blur_percent;
            st.glass_tinted = appearance.glass_tinted;
            st.low_cost_igpu = low_cost_igpu;
            st.album_accent_rgb = album_accent;
            st.hub_summary = hub_summary;
            st.hub = hub;
            st.show_media_lyrics = show_media_lyrics;
            st.show_network_speed = show_network_speed;
            st.scale_percent = 100;
            st.pinned = pinned;
            if let Some(media) = media_update {
                st.media_fallback = media;
            }
            if let Some(net) = network_update {
                st.network_fallback = net;
            }
            if let Some((tree, inst_id)) = tree_update {
                st.instance_id = Some(inst_id);
                st.tree = tree;
            }
        });
    }

    /// Refreshes live `.rn` plugin `WidgetTree`s across all detached windows.
    pub(crate) fn refresh_widget_trees(&self, host: &dyn IslandHostBridge, locale: UiLocale) {
        if self.entries.is_empty() {
            return;
        }
        for entry in self.entries.values() {
            let Some(handle) = &entry.app_handle else {
                continue;
            };
            let Some((tree, inst_id)) =
                try_resolve_detached_tree(&entry.slot.widget_id, locale, host)
            else {
                continue;
            };
            handle.update(move |st, _| {
                st.instance_id = Some(inst_id);
                st.tree = tree;
            });
        }
    }

    fn build_detached_shared_state(
        probe: &Arc<dyn IslandOpticalLensProbe>,
        win_rect_init: RectPx,
        appearance: DetachedAppearance,
        live_hwnds: &Arc<RwLock<Vec<isize>>>,
    ) -> DetachedSharedState {
        let allow_ss_init = !appearance.exclude_from_capture && appearance.allow_screenshots;
        DetachedSharedState {
            surface: Arc::new(Mutex::new(None)),
            capture: Arc::new(Mutex::new(None)),
            optical_probe: Arc::clone(probe),
            hwnd: Arc::new(AtomicIsize::new(0)),
            live_hwnds: Arc::clone(live_hwnds),
            closing_intentionally: Arc::new(AtomicBool::new(false)),
            released_or_failed: Arc::new(AtomicBool::new(false)),
            suppressed: Arc::new(AtomicBool::new(appearance.suppressed)),
            last_win_rect_px: Arc::new(Mutex::new(win_rect_init)),
            allow_screenshots: Arc::new(AtomicBool::new(allow_ss_init)),
            pending_backdrop: Arc::new(Mutex::new(None)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_live_detached_window(
        slot: &DetachedIslandSlot,
        rect_px: RectPx,
        win_rect_px: RectPx,
        dpi_scale: f32,
        generation: u64,
        ctx: &DetachedPoolContext<'_>,
        hub_snap: &IslandHubSnapshot,
        island_prefs: &NanoIslandPreferences,
    ) -> (
        AppHandle<DetachedIslandState>,
        WindowHandle,
        DetachedSharedState,
        Arc<dyn IslandOpticalLensProbe>,
    ) {
        let appearance = ctx.appearance;
        let initial = build_initial_detached_state(slot, ctx, hub_snap, island_prefs);
        let card_size_dip = initial.size_dip();
        let spec = AppSpec::new(
            "Rune NanoIsland Detached",
            initial.window_size_dip(),
            move || DetachedIslandState::new("", ""),
            detached_island_window_view,
        );
        let lens_surface = rune::NativeSurface::new();
        let (app, probe) = ctx.host.attach_detached_compositor(
            App::new(spec).frame_latency(1).init(move || initial),
            Some(lens_surface.clone()),
        );
        let shared =
            Self::build_detached_shared_state(&probe, win_rect_px, appearance, ctx.live_hwnds);
        let s_win = shared.clone();
        let host_win = Arc::clone(ctx.host);
        let s_drawn = shared.clone();
        let first_frame = Arc::new(AtomicBool::new(false));
        let host_drawn = Arc::clone(ctx.host);
        let ctrl_drawn = Weak::clone(ctx.controller_weak);
        let wid_drawn = slot.widget_id.clone();
        let s_rel = shared.clone();
        let host_rel = Arc::clone(ctx.host);
        let ctrl_rel = Weak::clone(ctx.controller_weak);
        let wid_rel = slot.widget_id.clone();

        let app = app
            .on_window(move |wh| {
                if let Some(hwnd) = extract_win32_hwnd(wh) {
                    handle_detached_window_attached(
                        hwnd,
                        &s_win,
                        &host_win,
                        appearance,
                        dpi_scale,
                        rect_px,
                        card_size_dip,
                    );
                }
            })
            .on_frame_drawn(move |rt_frame| {
                handle_detached_frame_drawn(
                    &rt_frame.state,
                    &s_drawn,
                    &first_frame,
                    &host_drawn,
                    &ctrl_drawn,
                    &wid_drawn,
                );
            })
            .on_window_released(move |_| {
                handle_detached_window_released(
                    &s_rel,
                    &host_rel,
                    &ctrl_rel,
                    &wid_rel,
                    generation,
                );
            });
        let handle = app.handle();
        let wake_handle = handle.clone();
        if let Ok(mut g) = shared.capture.lock() {
            *g = ctx
                .host
                .start_backdrop_capture(lens_surface, Arc::new(move || wake_handle.wake()));
        }
        let opts = island_overlay_window_options(
            (win_rect_px.left, win_rect_px.top),
            Some((
                win_rect_px.width().max(1) as u32,
                win_rect_px.height().max(1) as u32,
            )),
            true,
            !appearance.suppressed,
        );
        let win_spec = WindowSpec::from_app(
            format!("nano-island-detached-{}", slot.widget_id),
            app,
        )
        .options(opts);
        (handle, rune::open_window(win_spec), shared, probe)
    }

    fn spawn_detached_entry(
        &self,
        slot: &DetachedIslandSlot,
        rect_px: RectPx,
        dpi_scale: f32,
        ctx: &DetachedPoolContext<'_>,
        hub_snap: &IslandHubSnapshot,
        island_prefs: &NanoIslandPreferences,
    ) -> DetachedWindowEntry {
        let generation = NEXT_DETACHED_ENTRY_GEN.fetch_add(1, Ordering::Relaxed);
        let appearance = ctx.appearance;
        let win_rect_init = card_rect_to_window_rect_px(rect_px, dpi_scale);
        let (app_handle, window_handle, shared, optical_probe) = if ctx.is_headless {
            let probe: Arc<dyn IslandOpticalLensProbe> = Arc::new(NoopIslandOpticalLensProbe);
            let shared =
                Self::build_detached_shared_state(&probe, win_rect_init, appearance, ctx.live_hwnds);
            (None, None, shared, probe)
        } else {
            let (h, wh, sh, probe) = Self::spawn_live_detached_window(
                slot,
                rect_px,
                win_rect_init,
                dpi_scale,
                generation,
                ctx,
                hub_snap,
                island_prefs,
            );
            (Some(h), Some(wh), sh, probe)
        };
        let mut normalized_slot = slot.clone();
        normalized_slot.scale_percent = 100;
        DetachedWindowEntry {
            generation,
            slot: normalized_slot,
            app_handle,
            window_handle,
            surface: shared.surface,
            capture: shared.capture,
            optical_probe,
            hwnd: shared.hwnd,
            live_hwnds: shared.live_hwnds,
            closing_intentionally: shared.closing_intentionally,
            released_or_failed: shared.released_or_failed,
            suppressed: shared.suppressed,
            last_win_rect_px: shared.last_win_rect_px,
            allow_screenshots_flag: shared.allow_screenshots,
            pending_backdrop: shared.pending_backdrop,
            hidden_for_bridge: false,
            drag_grab_offset_px: None,
            dpi_scale,
            last_rect_px: rect_px,
            style_mode: appearance.style_mode,
            reduce_transparency: appearance.reduce_transparency,
            blur_percent: appearance.blur_percent,
            exclude_from_capture: appearance.exclude_from_capture,
            allow_screenshots: appearance.allow_screenshots,
        }
    }

    pub(crate) fn update_slot_position_and_monitor(
        &mut self,
        widget_id: &str,
        x_dip: i32,
        y_dip: i32,
        monitor_id: &str,
    ) {
        if let Some(entry) = self.entries.get_mut(&widget_id.to_ascii_lowercase()) {
            entry.slot.x_dip = x_dip;
            entry.slot.y_dip = y_dip;
            entry.slot.monitor_id = monitor_id.to_owned();
        }
    }

    pub(crate) fn set_slot_pinned(&mut self, widget_id: &str, pinned: bool) {
        if let Some(entry) = self.entries.get_mut(&widget_id.to_ascii_lowercase()) {
            entry.slot.pinned = pinned;
        }
    }

    pub(crate) fn begin_drag_grab(&mut self, widget_id: &str, cursor_px: (i32, i32)) {
        let key = widget_id.to_ascii_lowercase();
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.drag_grab_offset_px = Some((
                entry.last_rect_px.left - cursor_px.0,
                entry.last_rect_px.top - cursor_px.1,
            ));
        }
    }

    pub(crate) fn ensure_drag_grab(&mut self, widget_id: &str, cursor_px: (i32, i32)) {
        let key = widget_id.to_ascii_lowercase();
        if let Some(entry) = self.entries.get_mut(&key)
            && entry.drag_grab_offset_px.is_none()
        {
            entry.drag_grab_offset_px = Some((
                entry.last_rect_px.left - cursor_px.0,
                entry.last_rect_px.top - cursor_px.1,
            ));
        }
    }

    pub(crate) fn drag_grab_offset_px(&self, widget_id: &str) -> Option<(i32, i32)> {
        self.entries
            .get(&widget_id.to_ascii_lowercase())
            .and_then(|e| e.drag_grab_offset_px)
    }

    pub(crate) fn clear_drag_grab(&mut self, widget_id: &str) {
        if let Some(entry) = self.entries.get_mut(&widget_id.to_ascii_lowercase()) {
            entry.drag_grab_offset_px = None;
        }
    }

    pub(crate) fn restore_all_hidden_for_bridge(&mut self) {
        let keys: Vec<String> = self.entries.keys().cloned().collect();
        for key in keys {
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.drag_grab_offset_px = None;
            }
            self.set_window_hidden_for_bridge(&key, false);
        }
    }

    pub(crate) fn set_window_hidden_for_bridge(&mut self, widget_id: &str, hidden: bool) {
        let key = widget_id.to_ascii_lowercase();
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        if entry.hidden_for_bridge == hidden {
            return;
        }
        entry.hidden_for_bridge = hidden;
        if let Some(h) = &entry.app_handle {
            h.update(move |st, tx| {
                st.hidden_for_bridge = hidden;
                tx.wake_after(std::time::Duration::ZERO);
            });
        }
        if let Ok(mut g) = entry.surface.lock()
            && let Some(surf) = g.as_mut()
        {
            clear_pending_backdrop(&entry.pending_backdrop);
            let s = entry.dpi_scale.max(0.5);
            let card_dip = (
                entry.last_rect_px.width() as f32 / s,
                entry.last_rect_px.height() as f32 / s,
            );
            if hidden {
                if let Ok(mut g) = entry.capture.lock()
                    && let Some(cap) = g.as_mut()
                {
                    cap.stop();
                }
                sync_detached_backdrop(
                    surf,
                    PendingDetachedBackdrop {
                        card_dip,
                        style_mode: entry.style_mode,
                        reduce_transparency: entry.reduce_transparency,
                        blur_percent: entry.blur_percent,
                        hidden: true,
                        keyboard_focusable: false,
                    },
                );
            } else if !entry.suppressed.load(Ordering::Acquire) {
                let win_rect_px =
                    card_rect_to_window_rect_px(entry.last_rect_px, entry.dpi_scale);
                surf.update_hit_regions(vec![detached_card_hit_rect_px(
                    entry.last_rect_px,
                    entry.dpi_scale,
                )]);
                let _ = surf.set_bounds_px(win_rect_px, true);
            }
        }
    }

    pub(crate) fn push_hub_snapshot(&self, snap: &IslandHubSnapshot) {
        for entry in self.entries.values() {
            if entry.suppressed.load(Ordering::Acquire) {
                continue;
            }
            let Some(h) = &entry.app_handle else {
                continue;
            };
            let next_hub = snap.clone();
            let next_summary = format_builtin_page_summary(&entry.slot.widget_id, snap);
            let accent = snap.album_accent_rgb;
            let key = entry.slot.widget_id.to_ascii_lowercase();
            h.update_if(move |st, _| {
                let slice_changed = detached_hub_slice_changed(&key, &st.hub, &next_hub);
                let summary_changed = st.hub_summary != next_summary;
                let accent_changed = accent.is_some() && st.album_accent_rgb != accent;
                if !slice_changed && !summary_changed && !accent_changed {
                    return false;
                }
                st.hub = next_hub;
                st.hub_summary = next_summary;
                if accent.is_some() {
                    st.album_accent_rgb = accent;
                }
                true
            });
        }
    }

    pub(crate) fn push_media(&self, media: &IslandMediaActivity) {
        for (key, entry) in &self.entries {
            if !entry.suppressed.load(Ordering::Acquire)
                && is_media_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                let payload = media.clone();
                h.update(move |st, _| st.media_fallback = Some(payload));
            }
        }
    }

    pub(crate) fn clear_media(&self) {
        for (key, entry) in &self.entries {
            if is_media_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                h.update_if(|st, _| st.media_fallback.take().is_some());
            }
        }
    }

    pub(crate) fn push_network(&self, net: IslandNetworkActivity) {
        for (key, entry) in &self.entries {
            if !entry.suppressed.load(Ordering::Acquire)
                && is_network_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                h.update_if(move |st, _| {
                    if st.network_fallback == Some(net) {
                        false
                    } else {
                        st.network_fallback = Some(net);
                        true
                    }
                });
            }
        }
    }

    pub(crate) fn clear_network(&self) {
        for (key, entry) in &self.entries {
            if is_network_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                h.update_if(|st, _| st.network_fallback.take().is_some());
            }
        }
    }

    pub(crate) fn move_detached_window_px(&mut self, widget_id: &str, card_rect_px: RectPx) {
        let key = widget_id.to_ascii_lowercase();
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        entry.last_rect_px = card_rect_px;
        let s = entry.dpi_scale.max(0.5);
        entry.slot.x_dip = (card_rect_px.left as f32 / s).round() as i32;
        entry.slot.y_dip = (card_rect_px.top as f32 / s).round() as i32;
        if let Ok(g) = entry.surface.lock()
            && let Some(surf) = g.as_ref()
        {
            let win_rect_px = card_rect_to_window_rect_px(card_rect_px, entry.dpi_scale);
            if let Ok(mut wr) = entry.last_win_rect_px.lock() {
                *wr = win_rect_px;
            }
            let _ = surf.set_bounds_px(win_rect_px, true);
            if let Ok(mut cg) = entry.capture.lock()
                && let Some(cap) = cg.as_mut()
                && !entry.hidden_for_bridge
                && !entry.suppressed.load(Ordering::Acquire)
                && entry.blur_percent > 0
                && should_use_island_optical_lens(entry.style_mode, entry.reduce_transparency)
            {
                let hwnd = entry.current_hwnd();
                cap.sync_with_lens(
                    hwnd,
                    (win_rect_px.left, win_rect_px.top),
                    (win_rect_px.width(), win_rect_px.height()),
                    Some([
                        win_rect_px.left,
                        win_rect_px.top,
                        win_rect_px.right,
                        win_rect_px.bottom,
                    ]),
                    true,
                    !entry.exclude_from_capture && entry.allow_screenshots,
                );
            }
        }
    }

    pub(crate) fn set_suppressed(&mut self, suppressed: bool) {
        for entry in self.entries.values_mut() {
            entry.suppressed.store(suppressed, Ordering::Release);
            clear_pending_backdrop(&entry.pending_backdrop);
            if suppressed
                && let Ok(mut cg) = entry.capture.lock()
                && let Some(cap) = cg.as_mut()
            {
                cap.stop();
            }
            if entry.hidden_for_bridge {
                continue;
            }
            if let Ok(mut g) = entry.surface.lock()
                && let Some(surf) = g.as_mut()
            {
                let s = entry.dpi_scale.max(0.5);
                let bd = PendingDetachedBackdrop {
                    card_dip: (
                        entry.last_rect_px.width() as f32 / s,
                        entry.last_rect_px.height() as f32 / s,
                    ),
                    style_mode: entry.style_mode,
                    reduce_transparency: entry.reduce_transparency,
                    blur_percent: entry.blur_percent,
                    hidden: false,
                    keyboard_focusable: surf.is_keyboard_focusable() && !suppressed,
                };
                apply_suppressed_to_surface(
                    surf,
                    entry.last_rect_px,
                    entry.dpi_scale,
                    bd,
                    suppressed,
                );
            }
        }
    }

    pub(crate) fn apply_screenshot_yield(&self, yielded: bool, target: Option<isize>) {
        for entry in self.entries.values() {
            if let Ok(g) = entry.surface.lock()
                && let Some(surf) = g.as_ref()
                && surf.is_visible()
            {
                if yielded {
                    let _ = surf.yield_below_screenshot(target);
                } else {
                    let _ = surf.ensure_topmost();
                }
            }
        }
    }

    pub(crate) fn remove_externally_closed_entry(
        &mut self,
        widget_id: &str,
        generation: u64,
        host: &dyn IslandHostBridge,
    ) -> bool {
        let key = widget_id.to_ascii_lowercase();
        let matches = self
            .entries
            .get(&key)
            .is_some_and(|e| e.generation == generation);
        if !matches {
            return false;
        }
        self.close_slot_key(&key, host);
        true
    }

    pub(crate) fn close_slot(&mut self, widget_id: &str, host: &dyn IslandHostBridge) {
        self.close_slot_key(&widget_id.to_ascii_lowercase(), host);
    }

    fn close_slot_key(&mut self, key: &str, host: &dyn IslandHostBridge) {
        if let Some(mut entry) = self.entries.remove(key) {
            entry.closing_intentionally.store(true, Ordering::Release);
            clear_pending_backdrop(&entry.pending_backdrop);
            if let Ok(mut cg) = entry.capture.lock()
                && let Some(cap) = cg.as_mut()
            {
                cap.stop();
            }
            if let Ok(mut g) = entry.surface.lock()
                && let Some(mut surf) = g.take()
            {
                let _ = surf.hide();
            }
            let hwnd = entry.hwnd.swap(0, Ordering::AcqRel);
            if hwnd != 0 {
                unregister_live_hwnd(&entry.live_hwnds, hwnd);
                host.unregister_own_hwnd(hwnd);
            }
            if let Some(wh) = entry.window_handle.take() {
                wh.close();
            }
        }
    }

    pub(crate) fn close_all(&mut self, host: &dyn IslandHostBridge) {
        let keys: Vec<String> = self.entries.keys().cloned().collect();
        for key in keys {
            self.close_slot_key(&key, host);
        }
    }
}

fn detached_hub_slice_changed(
    widget_key: &str,
    prev: &IslandHubSnapshot,
    next: &IslandHubSnapshot,
) -> bool {
    match widget_key {
        "__media__" | "media" => prev.audio_sessions != next.audio_sessions,
        "__calendar__" | "__todos__" | "__health__" | "__daily__" => {
            prev.daily != next.daily
                || prev.clock_text != next.clock_text
                || prev.lunar_short != next.lunar_short
                || prev.weather_text != next.weather_text
                || prev.focus_remaining_text != next.focus_remaining_text
        }
        "__shelf__" | "__clipboard__" | "__shelf_clip__" => prev.shelf != next.shelf,
        "__mail__" => prev.mail != next.mail,
        "__ai_quota__" | "__ai_agents__" | "__ai__" => prev.ai != next.ai,
        "__performance__" | "__network__" | "network" => prev.perf != next.perf,
        "__devices__" | "__messages__" | "__privacy__" => {
            prev.devices != next.devices || prev.live_activities != next.live_activities
        }
        _ => prev != next,
    }
}

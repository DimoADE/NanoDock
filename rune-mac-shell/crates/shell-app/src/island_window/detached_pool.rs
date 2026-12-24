//! Dynamic pool of standalone detached floating NanoIsland windows (`rune::open_window`),
//! monitor-topology work-area clamping, per-monitor DPI scaling, capture exclusion, drag capture,
//! bridge visibility handoff, external-close recovery, and recall-all teardown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use rune::{App, AppHandle, AppSpec, WindowHandle, WindowSpec};
use shell_compositor::island_surface::IslandSurfaceController;
use shell_compositor::{BackdropRegion, BackdropStyle, RectPx};
use shell_island_core::IslandHubSnapshot;
use shell_ui::UiLocale;
use shell_ui::island::{
    DetachedIslandState, ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_RADIUS_DIP,
    ISLAND_DETACHED_SHADOW_PAD_DIP, ISLAND_DETACHED_W_DIP, IslandMediaActivity,
    IslandNetworkActivity, IslandStyleMode, detached_island_window_view,
};
use shell_win32::{DetachedIslandSlot, MonitorTopology, NanoIslandPreferences, log_warn};

use crate::app::bootstrap::{extract_win32_hwnd, shell_overlay_window_options};
use crate::state::ShellRuntime;

use super::config::{island_backdrop_style, should_enable_island_backdrop};
use super::controller::{NanoIslandController, register_live_hwnd, unregister_live_hwnd};
use super::data_bridge::plugin_metadata;
pub(crate) use super::detached_full_card::{
    card_rect_to_window_rect_px, full_card_detached_size_px, slot_rect_px,
};
use super::detached_full_card::{
    build_initial_detached_state, detached_card_hit_rect_px, is_media_detached_key,
    is_network_detached_key, resolve_detached_tree_from_ctrl, try_resolve_detached_tree,
};
use super::ecosystem_bridge::format_builtin_page_summary;
use super::module_hub::IslandModuleHub;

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
    pub(crate) exclude_from_capture: bool,
    pub(crate) suppressed: bool,
    pub(crate) album_accent_rgb: Option<[u8; 3]>,
}

/// Bundled reconciliation context passed from [`NanoIslandController`] into [`DetachedIslandPool`].
pub(crate) struct DetachedPoolContext<'a> {
    pub(crate) appearance: DetachedAppearance,
    pub(crate) is_headless: bool,
    pub(crate) runtime: &'a Arc<ShellRuntime>,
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
    pub(crate) hwnd: Arc<AtomicIsize>,
    pub(crate) live_hwnds: Arc<RwLock<Vec<isize>>>,
    pub(crate) closing_intentionally: Arc<AtomicBool>,
    pub(crate) released_or_failed: Arc<AtomicBool>,
    pub(crate) suppressed: Arc<AtomicBool>,
    pub(crate) pending_backdrop: Arc<Mutex<Option<PendingDetachedBackdrop>>>,
    pub(crate) hidden_for_bridge: bool,
    pub(crate) drag_grab_offset_px: Option<(i32, i32)>,
    pub(crate) dpi_scale: f32,
    pub(crate) last_rect_px: RectPx,
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) reduce_transparency: bool,
    pub(crate) blur_percent: u32,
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

/// Converts a live [`MonitorTopology`] into `(monitor_id, work_area_dip)` pairs for clamping.
pub(crate) fn topology_work_areas_dip(topology: &MonitorTopology) -> Vec<(String, [i32; 4])> {
    topology
        .monitors()
        .iter()
        .enumerate()
        .map(|(idx, desc)| {
            let scale = desc.metrics.scale.max(0.5);
            let id = if desc.is_primary {
                "PRIMARY".to_owned()
            } else {
                format!("DISPLAY_{}_{}", idx + 1, desc.hmonitor)
            };
            let (l, t, r, b) = desc.work_rect_px();
            let rect_dip = [
                (l as f32 / scale).round() as i32,
                (t as f32 / scale).round() as i32,
                (r as f32 / scale).round() as i32,
                (b as f32 / scale).round() as i32,
            ];
            (id, rect_dip)
        })
        .collect()
}

/// Resolves the DPI scale factor of `slot.monitor_id` from `topology` (falling back to primary).
fn resolve_slot_dpi_scale(
    slot: &DetachedIslandSlot,
    topology: &MonitorTopology,
    fallback: f32,
) -> f32 {
    let target = slot.monitor_id.trim();
    for (idx, desc) in topology.monitors().iter().enumerate() {
        let id = if desc.is_primary {
            "PRIMARY".to_owned()
        } else {
            format!("DISPLAY_{}_{}", idx + 1, desc.hmonitor)
        };
        if id.eq_ignore_ascii_case(target) {
            return desc.metrics.scale.max(0.5);
        }
    }
    topology
        .primary()
        .or_else(|| topology.monitors().first())
        .map(|d| d.metrics.scale.max(0.5))
        .unwrap_or_else(|| fallback.max(0.5))
}

/// Clamps all persisted detached full-card slots (`460×268 DIP`, locked scale `1.0`) into
/// visible monitor work areas and returns `true` if any slot moved or changed monitor assignment.
pub(crate) fn clamp_detached_slots_for_topology(
    prefs: &mut NanoIslandPreferences,
    topology: &MonitorTopology,
) -> bool {
    let areas = topology_work_areas_dip(topology);
    let slot_w = ISLAND_DETACHED_W_DIP.round() as i32;
    let slot_h = ISLAND_DETACHED_H_DIP.round() as i32;
    prefs.clamp_detached_slots_to_work_areas(&areas, slot_w, slot_h)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PendingDetachedBackdrop {
    card_dip: (f32, f32),
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
    blur_percent: u32,
    hidden: bool,
}

#[inline]
fn queue_pending_backdrop(slot: &Mutex<Option<PendingDetachedBackdrop>>, next: PendingDetachedBackdrop) -> bool {
    slot.lock().map(|mut p| p.replace(next).is_none()).unwrap_or(false)
}

#[inline]
fn clear_pending_backdrop(slot: &Mutex<Option<PendingDetachedBackdrop>>) {
    if let Ok(mut p) = slot.lock() {
        *p = None;
    }
}

trait DetachedSurfaceOps {
    fn hide_surface(&mut self);
    fn apply_hit_regions(&self, rects: Vec<RectPx>);
    fn apply_bounds_px(&self, rect: RectPx, show: bool);
    fn apply_backdrop_regions(&mut self, regions: &[BackdropRegion], style: BackdropStyle, enable: bool);
}

impl DetachedSurfaceOps for IslandSurfaceController {
    fn hide_surface(&mut self) { let _ = self.hide(); }
    fn apply_hit_regions(&self, rects: Vec<RectPx>) { self.update_hit_regions(rects); }
    fn apply_bounds_px(&self, rect: RectPx, show: bool) { let _ = self.set_bounds_px(rect, show); }
    fn apply_backdrop_regions(&mut self, regions: &[BackdropRegion], style: BackdropStyle, enable: bool) {
        let _ = self.sync_backdrop_regions(regions, style, enable);
    }
}

#[inline]
fn sync_detached_backdrop<S: DetachedSurfaceOps>(
    surf: &mut S,
    card_dip: (f32, f32),
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
    blur_percent: u32,
    hidden: bool,
) {
    let style = island_backdrop_style(blur_percent, style_mode);
    if !hidden && should_enable_island_backdrop(style_mode, reduce_transparency) {
        let reg = BackdropRegion::new(
            ISLAND_DETACHED_SHADOW_PAD_DIP,
            ISLAND_DETACHED_SHADOW_PAD_DIP,
            card_dip.0,
            card_dip.1,
            ISLAND_DETACHED_RADIUS_DIP,
        );
        surf.apply_backdrop_regions(&[reg], style, true);
    } else {
        surf.apply_backdrop_regions(&[], style, false);
    }
}

fn apply_suppressed_to_surface<S: DetachedSurfaceOps>(
    surf: &mut S,
    last_rect_px: RectPx,
    dpi_scale: f32,
    bd: PendingDetachedBackdrop,
    suppressed: bool,
) {
    if suppressed {
        surf.hide_surface();
    } else {
        let win_rect_px = card_rect_to_window_rect_px(last_rect_px, dpi_scale);
        surf.apply_hit_regions(vec![detached_card_hit_rect_px(last_rect_px, dpi_scale)]);
        surf.apply_bounds_px(win_rect_px, true);
        sync_detached_backdrop(surf, bd.card_dip, bd.style_mode, bd.reduce_transparency, bd.blur_percent, false);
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
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn all_hwnds(&self) -> Vec<isize> {
        self.entries
            .values()
            .filter_map(|e| {
                let h = e.current_hwnd();
                (h != 0).then_some(h)
            })
            .collect()
    }

    /// Reconciles live detached windows against `slots` (opening missing windows in live mode,
    /// respawning externally-closed zombie entries, updating existing ones, and closing removed ones).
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
            self.close_slot_key(&key, ctx.runtime);
        }

        let topo = ctx.runtime.current_monitor_topology();
        let fallback_scale = (ctx.runtime.current_layout().scale as f32).max(0.5);
        let hub_snap = ctx.module_hub.snapshot();
        let island_prefs = ctx.runtime.island_preferences();
        for slot in slots {
            let key = slot.widget_id.to_ascii_lowercase();
            let mon_scale = resolve_slot_dpi_scale(slot, &topo, fallback_scale);
            let rect_px = slot_rect_px(slot, mon_scale);

            if self
                .entries
                .get(&key)
                .is_some_and(|e| e.is_zombie(ctx.is_headless))
            {
                self.close_slot_key(&key, ctx.runtime);
            }

            if let Some(entry) = self.entries.get_mut(&key) {
                entry.slot = slot.clone();
                entry.slot.scale_percent = 100;
                entry.dpi_scale = mon_scale;
                entry.last_rect_px = rect_px;
                entry.style_mode = ctx.appearance.style_mode;
                entry.reduce_transparency = ctx.appearance.reduce_transparency;
                entry.blur_percent = ctx.appearance.blur_percent;
                entry
                    .suppressed
                    .store(ctx.appearance.suppressed, Ordering::Release);
                Self::push_state_update(entry, ctx, &hub_snap, &island_prefs);
                if let Ok(mut surf_guard) = entry.surface.lock()
                    && let Some(surf) = surf_guard.as_mut()
                {
                    clear_pending_backdrop(&entry.pending_backdrop);
                    let _ = surf.set_exclude_from_capture(ctx.appearance.exclude_from_capture);
                    surf.set_dpi_scale(mon_scale);
                    surf.update_hit_regions(vec![detached_card_hit_rect_px(rect_px, mon_scale)]);
                    if !entry.hidden_for_bridge {
                        if ctx.appearance.suppressed {
                            let _ = surf.hide();
                        } else {
                            let win_rect_px = card_rect_to_window_rect_px(rect_px, mon_scale);
                            let _ = surf.set_bounds_px(win_rect_px, true);
                            let s = mon_scale.max(0.5);
                            let card_dip = (rect_px.width() as f32 / s, rect_px.height() as f32 / s);
                            sync_detached_backdrop(surf, card_dip, ctx.appearance.style_mode, ctx.appearance.reduce_transparency, ctx.appearance.blur_percent, false);
                        }
                    }
                }
                continue;
            }
            let entry =
                self.spawn_detached_entry(slot, rect_px, mon_scale, ctx, &hub_snap, &island_prefs);
            self.entries.insert(key, entry);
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
            try_resolve_detached_tree(&entry.slot.widget_id, appearance.locale, ctx.runtime);
        let hub_summary = format_builtin_page_summary(&entry.slot.widget_id, hub_snap);
        let hub = hub_snap.clone();
        let album_accent = hub_snap.album_accent_rgb.or(appearance.album_accent_rgb);
        let show_media_lyrics = island_prefs.show_media_lyrics;
        let show_network_speed = island_prefs.show_network_speed;
        let media_update = if is_media_detached_key(&key) {
            Some(if show_media_lyrics {
                ctx.last_media.cloned()
            } else {
                None
            })
        } else {
            None
        };
        let network_update = if is_network_detached_key(&key) {
            Some(if show_network_speed {
                ctx.last_network
            } else {
                None
            })
        } else {
            None
        };
        let pinned = entry.slot.pinned;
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
            st.album_accent_rgb = album_accent;
            st.hub_summary = hub_summary;
            st.hub = hub;
            st.enabled_catalog_cards.clear();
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

    /// Refreshes live `.rn` plugin `WidgetTree`s across all detached windows (preferring
    /// `WidgetSize::IslandExpanded` with fallback to `WidgetSize::IslandDetached`, no-op on lock
    /// contention so live trees are never clobbered with `None`).
    pub(crate) fn refresh_widget_trees(&self, runtime: &ShellRuntime, locale: UiLocale) {
        if self.entries.is_empty() {
            return;
        }
        let Some(ctrl_arc) = crate::widgets::resolve_widgets_controller(runtime) else {
            return;
        };
        let Ok(ctrl) = ctrl_arc.try_lock() else {
            return;
        };
        for entry in self.entries.values() {
            let Some(handle) = &entry.app_handle else {
                continue;
            };
            let (tree, inst_id) =
                resolve_detached_tree_from_ctrl(&ctrl, &entry.slot.widget_id, locale);
            handle.update(move |st, _| {
                st.instance_id = Some(inst_id);
                st.tree = tree;
            });
        }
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
        let surface_slot: Arc<Mutex<Option<IslandSurfaceController>>> = Arc::new(Mutex::new(None));
        let hwnd_atom = Arc::new(AtomicIsize::new(0));
        let closing_intentionally = Arc::new(AtomicBool::new(false));
        let released_or_failed = Arc::new(AtomicBool::new(false));
        let suppressed_atom = Arc::new(AtomicBool::new(appearance.suppressed));
        let pending_backdrop: Arc<Mutex<Option<PendingDetachedBackdrop>>> =
            Arc::new(Mutex::new(None));
        let (app_handle, window_handle) = if ctx.is_headless {
            (None, None)
        } else {
            let initial = build_initial_detached_state(slot, ctx, hub_snap, island_prefs);

            let card_size_dip = initial.size_dip();
            let win_rect_px = card_rect_to_window_rect_px(rect_px, dpi_scale);
            let spec = AppSpec::new(
                "Rune NanoIsland Detached",
                initial.window_size_dip(),
                move || DetachedIslandState::new("", ""),
                detached_island_window_view,
            );
            let surf_on_win = Arc::clone(&surface_slot);
            let hwnd_on_win = Arc::clone(&hwnd_atom);
            let live_hwnds_win = Arc::clone(ctx.live_hwnds);
            let rt_on_win = Arc::downgrade(ctx.runtime);
            let suppressed_win = Arc::clone(&suppressed_atom);
            let failed_win = Arc::clone(&released_or_failed);
            let style_on_win = island_backdrop_style(appearance.blur_percent, appearance.style_mode);

            let surf_drawn = Arc::clone(&surface_slot);
            let pending_bd_drawn = Arc::clone(&pending_backdrop);
            let suppressed_drawn = Arc::clone(&suppressed_atom);
            let first_frame_notified = Arc::new(AtomicBool::new(false));
            let rt_drawn = Arc::downgrade(ctx.runtime);
            let ctrl_drawn = Weak::clone(ctx.controller_weak);
            let wid_drawn = slot.widget_id.clone();

            let surf_rel = Arc::clone(&surface_slot);
            let hwnd_rel = Arc::clone(&hwnd_atom);
            let live_hwnds_rel = Arc::clone(ctx.live_hwnds);
            let rt_rel = Arc::downgrade(ctx.runtime);
            let ctrl_rel = Weak::clone(ctx.controller_weak);
            let closing_rel = Arc::clone(&closing_intentionally);
            let released_rel = Arc::clone(&released_or_failed);
            let wid_rel = slot.widget_id.clone();

            let app = App::new(spec)
                .compositor(macos_optical::OpticalCompositor::new())
                .frame_latency(1)
                .init(move || initial)
                .on_window(move |wh| {
                    if let Some(hwnd) = extract_win32_hwnd(wh) {
                        hwnd_on_win.store(hwnd, Ordering::Release);
                        register_live_hwnd(&live_hwnds_win, hwnd);
                        if let Some(rt) = rt_on_win.upgrade() {
                            rt.register_own_hwnd(hwnd);
                        }
                        match IslandSurfaceController::attach(hwnd, style_on_win) {
                            Ok(mut surf) => {
                                let _ = surf.set_exclude_from_capture(appearance.exclude_from_capture);
                                surf.set_dpi_scale(dpi_scale);
                                surf.update_hit_regions(vec![detached_card_hit_rect_px(rect_px, dpi_scale)]);
                                if suppressed_win.load(Ordering::Acquire) {
                                    let _ = surf.hide();
                                } else {
                                    // Position & show the HWND so Rune paints frame 1, but defer
                                    // `HostBackdrop` blur until `.on_frame_drawn` so no bare glass
                                    // rectangle flashes before card content is composited.
                                    let _ = surf.set_bounds_px(win_rect_px, true);
                                    sync_detached_backdrop(&mut surf, card_size_dip, appearance.style_mode, appearance.reduce_transparency, appearance.blur_percent, true);
                                }
                                if let Ok(mut g) = surf_on_win.lock() {
                                    *g = Some(surf);
                                }
                            }
                            Err(err) => {
                                failed_win.store(true, Ordering::Release);
                                log_warn(format!("detached island attach failed: {err}"));
                            }
                        }
                    }
                })
                .on_frame_drawn(move |rt_frame| {
                    let st = &rt_frame.state;
                    let bd = PendingDetachedBackdrop {
                        card_dip: st.size_dip(),
                        style_mode: st.style_mode,
                        reduce_transparency: st.reduce_transparency,
                        blur_percent: st.blur_percent,
                        hidden: st.hidden_for_bridge,
                    };
                    if let Ok(mut g) = surf_drawn.try_lock() {
                        clear_pending_backdrop(&pending_bd_drawn);
                        if let Some(surf) = g.as_mut() {
                            let hidden = bd.hidden || suppressed_drawn.load(Ordering::Acquire);
                            sync_detached_backdrop(surf, bd.card_dip, bd.style_mode, bd.reduce_transparency, bd.blur_percent, hidden);
                        }
                    } else if queue_pending_backdrop(&pending_bd_drawn, bd)
                        && let Some(rt) = rt_drawn.upgrade()
                    {
                        let surf_flush = Arc::clone(&surf_drawn);
                        let pending_flush = Arc::clone(&pending_bd_drawn);
                        let suppressed_flush = Arc::clone(&suppressed_drawn);
                        rt.menubar_handle.update_if(move |_, _| {
                            if let Some(latest_bd) = pending_flush.lock().ok().and_then(|mut g| g.take())
                                && let Ok(mut g) = surf_flush.lock()
                                && let Some(surf) = g.as_mut()
                            {
                                let hidden = latest_bd.hidden || suppressed_flush.load(Ordering::Acquire);
                                sync_detached_backdrop(surf, latest_bd.card_dip, latest_bd.style_mode, latest_bd.reduce_transparency, latest_bd.blur_percent, hidden);
                            }
                            false
                        });
                    }
                    if !first_frame_notified.swap(true, Ordering::AcqRel)
                        && let (Some(rt), Some(ctrl_arc)) = (rt_drawn.upgrade(), ctrl_drawn.upgrade())
                    {
                        let wid = wid_drawn.clone();
                        let rt_ui = Arc::clone(&rt);
                        rt.menubar_handle.update_if(move |_, _| {
                            if let Ok(mut ctrl) = ctrl_arc.lock() {
                                ctrl.on_detached_first_frame_ready(&wid, &rt_ui);
                            }
                            false
                        });
                    }
                })
                .on_window_released(move |_| {
                    let old = hwnd_rel.swap(0, Ordering::AcqRel);
                    released_rel.store(true, Ordering::Release);
                    if let Ok(mut g) = surf_rel.lock() {
                        g.take();
                    }
                    unregister_live_hwnd(&live_hwnds_rel, old);
                    if let Some(rt) = rt_rel.upgrade() {
                        if old != 0 {
                            rt.unregister_own_hwnd(old);
                        }
                        if !closing_rel.load(Ordering::Acquire)
                            && let Some(ctrl_arc) = ctrl_rel.upgrade()
                        {
                            let wid = wid_rel.clone();
                            let rt_ui = Arc::clone(&rt);
                            rt.menubar_handle.update_if(move |_, _| {
                                if let Ok(mut ctrl) = ctrl_arc.lock() {
                                    ctrl.on_detached_window_closed_externally(&wid, generation, &rt_ui);
                                }
                                false
                            });
                        }
                    }
                });
            let handle = app.handle();
            let opts = shell_overlay_window_options(
                (win_rect_px.left, win_rect_px.top),
                Some((win_rect_px.width().max(1) as u32, win_rect_px.height().max(1) as u32)),
                true,
                !appearance.suppressed,
            );
            let win_spec = WindowSpec::from_app(format!("nano-island-detached-{}", slot.widget_id), app).options(opts);
            (Some(handle), Some(rune::open_window(win_spec)))
        };
        let mut normalized_slot = slot.clone();
        normalized_slot.scale_percent = 100;
        DetachedWindowEntry {
            generation,
            slot: normalized_slot,
            app_handle,
            window_handle,
            surface: surface_slot,
            hwnd: hwnd_atom,
            live_hwnds: Arc::clone(ctx.live_hwnds),
            closing_intentionally,
            released_or_failed,
            suppressed: suppressed_atom,
            pending_backdrop,
            hidden_for_bridge: false,
            drag_grab_offset_px: None,
            dpi_scale,
            last_rect_px: rect_px,
            style_mode: appearance.style_mode,
            reduce_transparency: appearance.reduce_transparency,
            blur_percent: appearance.blur_percent,
        }
    }

    /// Updates the in-memory `slot` coordinates & monitor ID after a drag completes.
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

    /// Updates the in-memory `slot.pinned` flag when toggled from the detached header button.
    pub(crate) fn set_slot_pinned(&mut self, widget_id: &str, pinned: bool) {
        if let Some(entry) = self.entries.get_mut(&widget_id.to_ascii_lowercase()) {
            entry.slot.pinned = pinned;
        }
    }

    /// Records the pointer grab offset `(card_origin - cursor)` at `Phase::Down` without engaging
    /// conflicting Win32 `SetCapture` so Rune/winit keeps uninterrupted pointer drag ownership.
    pub(crate) fn begin_drag_grab(&mut self, widget_id: &str, cursor_px: (i32, i32)) {
        let key = widget_id.to_ascii_lowercase();
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.drag_grab_offset_px = Some((
                entry.last_rect_px.left - cursor_px.0,
                entry.last_rect_px.top - cursor_px.1,
            ));
        }
    }

    /// Lazily initializes the pointer grab offset on the first `Phase::Move` if `Phase::Down` was
    /// missed, preventing the card from snapping its center onto the cursor.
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

    /// Returns the stored pointer grab offset for `widget_id`, if a drag is active.
    pub(crate) fn drag_grab_offset_px(&self, widget_id: &str) -> Option<(i32, i32)> {
        self.entries
            .get(&widget_id.to_ascii_lowercase())
            .and_then(|e| e.drag_grab_offset_px)
    }

    /// Clears the stored pointer grab offset when a detached drag ends.
    pub(crate) fn clear_drag_grab(&mut self, widget_id: &str) {
        if let Some(entry) = self.entries.get_mut(&widget_id.to_ascii_lowercase()) {
            entry.drag_grab_offset_px = None;
        }
    }

    /// Restores every detached window that was temporarily hidden for cross-window Liquid Bridge
    /// takeover and clears any active drag grab state.
    pub(crate) fn restore_all_hidden_for_bridge(&mut self) {
        let keys: Vec<String> = self.entries.keys().cloned().collect();
        for key in keys {
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.drag_grab_offset_px = None;
            }
            self.set_window_hidden_for_bridge(&key, false);
        }
    }

    /// Hides or restores a detached floating window's chrome during cross-window Liquid Bridge
    /// takeover WITHOUT calling `SW_HIDE`, so Rune pointer drag tracking stays uninterrupted
    /// through `Phase::Move` and `Phase::Up`.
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
            let card_dip = (entry.last_rect_px.width() as f32 / s, entry.last_rect_px.height() as f32 / s);
            if hidden {
                sync_detached_backdrop(surf, card_dip, entry.style_mode, entry.reduce_transparency, entry.blur_percent, true);
            } else if !entry.suppressed.load(Ordering::Acquire) {
                let win_rect_px = card_rect_to_window_rect_px(entry.last_rect_px, entry.dpi_scale);
                surf.update_hit_regions(vec![detached_card_hit_rect_px(entry.last_rect_px, entry.dpi_scale)]);
                let _ = surf.set_bounds_px(win_rect_px, true);
                // Backdrop blur is re-enabled inside `.on_frame_drawn` on the exact frame Rune
                // repaints `hidden_for_bridge == false`, eliminating empty glass rectangle flicker.
            }
        }
    }

    /// Pushes a live [`IslandHubSnapshot`] into visible detached full-card windows, redrawing
    /// each window strictly when the snapshot slice relevant to its `widget_id` actually changed.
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

    /// Forwards live media activity into any visible detached Media full card.
    pub(crate) fn push_media(&self, media: &IslandMediaActivity) {
        for (key, entry) in &self.entries {
            if entry.suppressed.load(Ordering::Acquire) {
                continue;
            }
            if is_media_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                let payload = media.clone();
                h.update(move |st, _| st.media_fallback = Some(payload));
            }
        }
    }

    /// Clears stale media playback state across all detached Media full cards.
    pub(crate) fn clear_media(&self) {
        for (key, entry) in &self.entries {
            if is_media_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                h.update_if(|st, _| {
                    if st.media_fallback.is_none() {
                        return false;
                    }
                    st.media_fallback = None;
                    true
                });
            }
        }
    }

    /// Forwards live network speed telemetry into visible detached Network / Performance cards
    /// only when throughput values actually changed.
    pub(crate) fn push_network(&self, net: IslandNetworkActivity) {
        for (key, entry) in &self.entries {
            if entry.suppressed.load(Ordering::Acquire) {
                continue;
            }
            if is_network_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                h.update_if(move |st, _| {
                    if st.network_fallback == Some(net) {
                        return false;
                    }
                    st.network_fallback = Some(net);
                    true
                });
            }
        }
    }

    /// Clears cached network throughput telemetry across detached Network / Performance cards.
    pub(crate) fn clear_network(&self) {
        for (key, entry) in &self.entries {
            if is_network_detached_key(key.as_str())
                && let Some(h) = &entry.app_handle
            {
                h.update_if(|st, _| {
                    if st.network_fallback.is_none() {
                        return false;
                    }
                    st.network_fallback = None;
                    true
                });
            }
        }
    }

    /// Moves a detached window so its visible card sits at `card_rect_px` in physical screen
    /// coordinates (expanding outward by [`ISLAND_DETACHED_SHADOW_PAD_DIP`] for the Win32 HWND).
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
            let _ = surf.set_bounds_px(win_rect_px, true);
        }
    }

    /// Applies fullscreen, shortcut-hidden, or ecology visibility suppression across all detached
    /// floating windows.
    pub(crate) fn set_suppressed(&mut self, suppressed: bool) {
        for entry in self.entries.values_mut() {
            entry.suppressed.store(suppressed, Ordering::Release);
            clear_pending_backdrop(&entry.pending_backdrop);
            if entry.hidden_for_bridge {
                continue;
            }
            if let Ok(mut g) = entry.surface.lock()
                && let Some(surf) = g.as_mut()
            {
                let s = entry.dpi_scale.max(0.5);
                let bd = PendingDetachedBackdrop {
                    card_dip: (entry.last_rect_px.width() as f32 / s, entry.last_rect_px.height() as f32 / s),
                    style_mode: entry.style_mode,
                    reduce_transparency: entry.reduce_transparency,
                    blur_percent: entry.blur_percent,
                    hidden: false,
                };
                apply_suppressed_to_surface(surf, entry.last_rect_px, entry.dpi_scale, bd, suppressed);
            }
        }
    }

    /// Yields or restores topmost Z-order across all detached floating windows during screenshots.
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

    /// Removes an externally-closed detached entry only if its `generation` still matches the
    /// live map entry (preventing stale callbacks from removing a newly respawned window).
    pub(crate) fn remove_externally_closed_entry(
        &mut self,
        widget_id: &str,
        generation: u64,
        runtime: &ShellRuntime,
    ) -> bool {
        let key = widget_id.to_ascii_lowercase();
        let matches = self
            .entries
            .get(&key)
            .is_some_and(|e| e.generation == generation);
        if !matches {
            return false;
        }
        self.close_slot_key(&key, runtime);
        true
    }

    /// Closes a single detached floating window by `widget_id`.
    pub(crate) fn close_slot(&mut self, widget_id: &str, runtime: &ShellRuntime) {
        self.close_slot_key(&widget_id.to_ascii_lowercase(), runtime);
    }

    fn close_slot_key(&mut self, key: &str, runtime: &ShellRuntime) {
        if let Some(mut entry) = self.entries.remove(key) {
            entry.closing_intentionally.store(true, Ordering::Release);
            clear_pending_backdrop(&entry.pending_backdrop);
            if let Ok(mut g) = entry.surface.lock()
                && let Some(mut surf) = g.take()
            {
                let _ = surf.hide();
            }
            let hwnd = entry.hwnd.swap(0, Ordering::AcqRel);
            if hwnd != 0 {
                unregister_live_hwnd(&entry.live_hwnds, hwnd);
                runtime.unregister_own_hwnd(hwnd);
            }
            if let Some(wh) = entry.window_handle.take() {
                wh.close();
            }
        }
    }

    /// Closes every detached floating window cleanly.
    pub(crate) fn close_all(&mut self, runtime: &ShellRuntime) {
        let keys: Vec<String> = self.entries.keys().cloned().collect();
        for key in keys {
            self.close_slot_key(&key, runtime);
        }
    }
}

/// Returns `true` only when the slice of [`IslandHubSnapshot`] actually rendered by the
/// detached card identified by `widget_key` (lowercased) differs between `prev` and `next`.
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

#[cfg(test)]
mod detached_pool_tests {
    use super::*;

    #[derive(Default)]
    struct RecordedSurfaceCalls {
        hidden_calls: usize,
        hit_regions: Vec<Vec<RectPx>>,
        bounds_calls: Vec<(RectPx, bool)>,
        backdrop_calls: Vec<(Vec<BackdropRegion>, BackdropStyle, bool)>,
    }

    struct RecordingDetachedSurface {
        inner: Mutex<RecordedSurfaceCalls>,
    }

    impl RecordingDetachedSurface {
        fn new() -> Self {
            Self {
                inner: Mutex::new(RecordedSurfaceCalls::default()),
            }
        }
    }

    impl DetachedSurfaceOps for RecordingDetachedSurface {
        fn hide_surface(&mut self) {
            self.inner.lock().unwrap().hidden_calls += 1;
        }

        fn apply_hit_regions(&self, rects: Vec<RectPx>) {
            self.inner.lock().unwrap().hit_regions.push(rects);
        }

        fn apply_bounds_px(&self, rect: RectPx, show: bool) {
            self.inner.lock().unwrap().bounds_calls.push((rect, show));
        }

        fn apply_backdrop_regions(
            &mut self,
            regions: &[BackdropRegion],
            style: BackdropStyle,
            enable: bool,
        ) {
            self.inner
                .lock()
                .unwrap()
                .backdrop_calls
                .push((regions.to_vec(), style, enable));
        }
    }

    #[test]
    fn unsuppress_restores_hit_regions_bounds_and_backdrop_after_fullscreen() {
        let card_rect_px = RectPx::new(150, 120, 150 + 690, 120 + 402);
        let dpi = 1.5;
        let bd = PendingDetachedBackdrop {
            card_dip: (460.0, 268.0),
            style_mode: IslandStyleMode::LiquidGlass,
            reduce_transparency: false,
            blur_percent: 60,
            hidden: false,
        };
        let mut surf = RecordingDetachedSurface::new();

        apply_suppressed_to_surface(&mut surf, card_rect_px, dpi, bd, true);
        {
            let rec = surf.inner.lock().unwrap();
            assert_eq!(rec.hidden_calls, 1);
            assert!(rec.hit_regions.is_empty());
            assert!(rec.bounds_calls.is_empty());
            assert!(rec.backdrop_calls.is_empty());
        }

        apply_suppressed_to_surface(&mut surf, card_rect_px, dpi, bd, false);
        let rec = surf.inner.lock().unwrap();
        assert_eq!(rec.hidden_calls, 1);
        assert_eq!(
            rec.hit_regions,
            vec![vec![detached_card_hit_rect_px(card_rect_px, dpi)]]
        );
        assert_eq!(
            rec.bounds_calls,
            vec![(card_rect_to_window_rect_px(card_rect_px, dpi), true)]
        );
        assert_eq!(rec.backdrop_calls.len(), 1);
        let (regions, style, enabled) = &rec.backdrop_calls[0];
        assert!(*enabled);
        assert_eq!(*style, island_backdrop_style(60, IslandStyleMode::LiquidGlass));
        assert_eq!(regions.len(), 1);
        assert!((regions[0].x - ISLAND_DETACHED_SHADOW_PAD_DIP).abs() < 1e-3);
        assert!((regions[0].y - ISLAND_DETACHED_SHADOW_PAD_DIP).abs() < 1e-3);
        assert!((regions[0].width - 460.0).abs() < 1e-3);
        assert!((regions[0].height - 268.0).abs() < 1e-3);
        assert!((regions[0].corner_radius - ISLAND_DETACHED_RADIUS_DIP).abs() < 1e-3);
    }

    #[test]
    fn unsuppress_disables_backdrop_when_reduce_transparency_or_classic() {
        let card_rect_px = RectPx::new(100, 100, 560, 368);
        let mut surf = RecordingDetachedSurface::new();
        let bd_rt = PendingDetachedBackdrop {
            card_dip: (460.0, 268.0),
            style_mode: IslandStyleMode::LiquidGlass,
            reduce_transparency: true,
            blur_percent: 80,
            hidden: false,
        };
        let bd_classic = PendingDetachedBackdrop {
            card_dip: (460.0, 268.0),
            style_mode: IslandStyleMode::Classic,
            reduce_transparency: false,
            blur_percent: 80,
            hidden: false,
        };
        apply_suppressed_to_surface(&mut surf, card_rect_px, 1.0, bd_rt, false);
        apply_suppressed_to_surface(&mut surf, card_rect_px, 1.0, bd_classic, false);
        let rec = surf.inner.lock().unwrap();
        assert_eq!(rec.hit_regions.len(), 2);
        assert_eq!(rec.bounds_calls.len(), 2);
        assert_eq!(rec.backdrop_calls.len(), 2);
        assert!(rec.backdrop_calls.iter().all(|(r, _, en)| r.is_empty() && !*en));
    }

    #[test]
    fn pending_detached_backdrop_coalesces_to_latest_and_clears_cleanly() {
        let slot: Mutex<Option<PendingDetachedBackdrop>> = Mutex::new(None);
        let first = PendingDetachedBackdrop {
            card_dip: (460.0, 268.0),
            style_mode: IslandStyleMode::LiquidGlass,
            reduce_transparency: false,
            blur_percent: 40,
            hidden: false,
        };
        let second = PendingDetachedBackdrop {
            card_dip: (460.0, 268.0),
            style_mode: IslandStyleMode::Frosted,
            reduce_transparency: true,
            blur_percent: 90,
            hidden: true,
        };
        assert!(queue_pending_backdrop(&slot, first));
        assert!(!queue_pending_backdrop(&slot, second));
        assert_eq!(*slot.lock().unwrap(), Some(second));

        clear_pending_backdrop(&slot);
        assert!(slot.lock().unwrap().is_none());
        assert!(queue_pending_backdrop(&slot, first));
    }
}

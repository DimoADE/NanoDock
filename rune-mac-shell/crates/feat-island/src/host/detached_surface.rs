//! Surface backdrop sync, Win32 lifecycle handlers, and monitor-topology work-area clamping
//! for standalone detached floating NanoIsland windows.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use nano_config::{DetachedIslandSlot, NanoIslandPreferences};
use shell_compositor::island_surface::IslandSurfaceController;
use shell_compositor::{BackdropRegion, BackdropStyle, RectPx};
use shell_win32::{MonitorTopology, log_warn};

use crate::ui::{
    DetachedIslandState, ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_RADIUS_DIP,
    ISLAND_DETACHED_SHADOW_PAD_DIP, ISLAND_DETACHED_W_DIP, IslandStyleMode,
};

use super::bridge_api::{IslandBackdropCaptureHandle, IslandHostBridge, IslandOpticalLensProbe};
use super::config::{
    island_backdrop_style, should_enable_island_backdrop,
    should_hide_island_host_backdrop_for_optical_lens, should_use_island_optical_lens,
};
use super::controller::NanoIslandController;
use super::detached_full_card::{card_rect_to_window_rect_px, detached_card_hit_rect_px};
use super::detached_pool::DetachedAppearance;
use super::placement::{register_live_hwnd, unregister_live_hwnd};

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
pub(super) fn resolve_slot_dpi_scale(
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
    pub(crate) card_dip: (f32, f32),
    pub(crate) style_mode: IslandStyleMode,
    pub(crate) reduce_transparency: bool,
    pub(crate) blur_percent: u32,
    pub(crate) hidden: bool,
    pub(crate) keyboard_focusable: bool,
}

#[inline]
pub(super) fn queue_pending_backdrop(
    slot: &Mutex<Option<PendingDetachedBackdrop>>,
    next: PendingDetachedBackdrop,
) -> bool {
    slot.lock()
        .map(|mut p| p.replace(next).is_none())
        .unwrap_or(false)
}

#[inline]
pub(super) fn clear_pending_backdrop(slot: &Mutex<Option<PendingDetachedBackdrop>>) {
    if let Ok(mut p) = slot.lock() {
        *p = None;
    }
}

pub(super) trait DetachedSurfaceOps {
    fn hide_surface(&mut self);
    fn apply_hit_regions(&self, rects: Vec<RectPx>);
    fn apply_bounds_px(&self, rect: RectPx, show: bool);
    fn apply_backdrop_regions(
        &mut self,
        regions: &[BackdropRegion],
        style: BackdropStyle,
        enable: bool,
    );
    fn set_keyboard_focusable_surface(&mut self, focusable: bool);
}

impl DetachedSurfaceOps for IslandSurfaceController {
    fn hide_surface(&mut self) {
        let _ = self.hide();
    }
    fn apply_hit_regions(&self, rects: Vec<RectPx>) {
        self.update_hit_regions(rects);
    }
    fn apply_bounds_px(&self, rect: RectPx, show: bool) {
        let _ = self.set_bounds_px(rect, show);
    }
    fn apply_backdrop_regions(
        &mut self,
        regions: &[BackdropRegion],
        style: BackdropStyle,
        enable: bool,
    ) {
        let _ = self.sync_backdrop_regions(regions, style, enable);
    }
    fn set_keyboard_focusable_surface(&mut self, focusable: bool) {
        let _ = self.set_keyboard_focusable(focusable);
    }
}

#[inline]
pub(super) fn sync_detached_backdrop<S: DetachedSurfaceOps>(
    surf: &mut S,
    bd: PendingDetachedBackdrop,
) {
    surf.set_keyboard_focusable_surface(bd.keyboard_focusable);
    let style = island_backdrop_style(bd.blur_percent, bd.style_mode);
    if !bd.hidden && should_enable_island_backdrop(bd.style_mode, bd.reduce_transparency) {
        let reg = BackdropRegion::new(
            ISLAND_DETACHED_SHADOW_PAD_DIP,
            ISLAND_DETACHED_SHADOW_PAD_DIP,
            bd.card_dip.0,
            bd.card_dip.1,
            ISLAND_DETACHED_RADIUS_DIP,
        );
        surf.apply_backdrop_regions(&[reg], style, true);
    } else {
        surf.apply_backdrop_regions(&[], style, false);
    }
}

pub(super) fn apply_suppressed_to_surface<S: DetachedSurfaceOps>(
    surf: &mut S,
    last_rect_px: RectPx,
    dpi_scale: f32,
    mut bd: PendingDetachedBackdrop,
    suppressed: bool,
) {
    if suppressed {
        surf.hide_surface();
    } else {
        let win_rect_px = card_rect_to_window_rect_px(last_rect_px, dpi_scale);
        surf.apply_hit_regions(vec![detached_card_hit_rect_px(last_rect_px, dpi_scale)]);
        surf.apply_bounds_px(win_rect_px, true);
        bd.hidden = false;
        sync_detached_backdrop(surf, bd);
    }
}

#[derive(Clone)]
pub(super) struct DetachedSharedState {
    pub(super) surface: Arc<Mutex<Option<IslandSurfaceController>>>,
    pub(super) capture: Arc<Mutex<Option<Box<dyn IslandBackdropCaptureHandle>>>>,
    pub(super) optical_probe: Arc<dyn IslandOpticalLensProbe>,
    pub(super) hwnd: Arc<AtomicIsize>,
    pub(super) live_hwnds: Arc<RwLock<Vec<isize>>>,
    pub(super) closing_intentionally: Arc<AtomicBool>,
    pub(super) released_or_failed: Arc<AtomicBool>,
    pub(super) suppressed: Arc<AtomicBool>,
    pub(super) last_win_rect_px: Arc<Mutex<RectPx>>,
    pub(super) allow_screenshots: Arc<AtomicBool>,
    pub(super) pending_backdrop: Arc<Mutex<Option<PendingDetachedBackdrop>>>,
}

fn sync_detached_capture_state(
    shared: &DetachedSharedState,
    style_mode: IslandStyleMode,
    reduce_transparency: bool,
    blur_percent: u32,
    hidden: bool,
) {
    let Ok(mut g) = shared.capture.try_lock() else {
        return;
    };
    let Some(cap) = g.as_mut() else {
        return;
    };
    let hwnd = shared.hwnd.load(Ordering::Acquire);
    let want = !hidden
        && !shared.suppressed.load(Ordering::Acquire)
        && hwnd != 0
        && blur_percent > 0
        && should_use_island_optical_lens(style_mode, reduce_transparency);
    if want
        && let Ok(win) = shared.last_win_rect_px.lock()
    {
        let allow_ss = shared.allow_screenshots.load(Ordering::Acquire);
        cap.sync_with_lens(
            hwnd,
            (win.left, win.top),
            (win.width(), win.height()),
            Some([win.left, win.top, win.right, win.bottom]),
            true,
            allow_ss,
        );
    } else {
        cap.stop();
    }
}

pub(super) fn handle_detached_window_attached(
    hwnd: isize,
    shared: &DetachedSharedState,
    host: &Arc<dyn IslandHostBridge>,
    appearance: DetachedAppearance,
    dpi_scale: f32,
    rect_px: RectPx,
    card_size_dip: (f32, f32),
) {
    shared.hwnd.store(hwnd, Ordering::Release);
    register_live_hwnd(&shared.live_hwnds, hwnd);
    host.register_own_hwnd(hwnd);
    let style = island_backdrop_style(appearance.blur_percent, appearance.style_mode);
    match IslandSurfaceController::attach(hwnd, style) {
        Ok(mut surf) => {
            let _ = surf.set_exclude_from_capture(appearance.exclude_from_capture);
            surf.set_dpi_scale(dpi_scale);
            surf.update_hit_regions(vec![detached_card_hit_rect_px(rect_px, dpi_scale)]);
            if shared.suppressed.load(Ordering::Acquire) {
                let _ = surf.hide();
            } else {
                let _ = surf.set_bounds_px(card_rect_to_window_rect_px(rect_px, dpi_scale), true);
                sync_detached_backdrop(
                    &mut surf,
                    PendingDetachedBackdrop {
                        card_dip: card_size_dip,
                        style_mode: appearance.style_mode,
                        reduce_transparency: appearance.reduce_transparency,
                        blur_percent: appearance.blur_percent,
                        hidden: true,
                        keyboard_focusable: false,
                    },
                );
            }
            if let Ok(mut g) = shared.surface.lock() {
                *g = Some(surf);
            }
        }
        Err(err) => {
            shared.released_or_failed.store(true, Ordering::Release);
            log_warn(format!("detached island attach failed: {err}"));
        }
    }
}

pub(super) fn handle_detached_frame_drawn(
    st: &DetachedIslandState,
    shared: &DetachedSharedState,
    first_frame_notified: &AtomicBool,
    host: &Arc<dyn IslandHostBridge>,
    ctrl_weak: &Weak<Mutex<NanoIslandController>>,
    wid: &str,
) {
    sync_detached_capture_state(
        shared,
        st.style_mode,
        st.reduce_transparency,
        st.blur_percent,
        st.hidden_for_bridge,
    );
    let hide_for_lens = st.blur_percent > 0
        && should_hide_island_host_backdrop_for_optical_lens(
            st.style_mode,
            st.reduce_transparency,
            shared.optical_probe.has_live_lens_frame(),
        );
    let mut bd = PendingDetachedBackdrop {
        card_dip: st.size_dip(),
        style_mode: st.style_mode,
        reduce_transparency: st.reduce_transparency,
        blur_percent: st.blur_percent,
        hidden: st.hidden_for_bridge || hide_for_lens,
        keyboard_focusable: st.has_focused_text_input() && !st.hidden_for_bridge,
    };
    if let Ok(mut g) = shared.surface.try_lock() {
        clear_pending_backdrop(&shared.pending_backdrop);
        if let Some(surf) = g.as_mut() {
            let suppressed = shared.suppressed.load(Ordering::Acquire);
            bd.hidden |= suppressed;
            bd.keyboard_focusable &= !suppressed;
            sync_detached_backdrop(surf, bd);
        }
    } else if queue_pending_backdrop(&shared.pending_backdrop, bd) {
        let s_flush = shared.clone();
        host.run_on_ui_thread(Box::new(move || {
            if let Some(mut latest) = s_flush
                .pending_backdrop
                .lock()
                .ok()
                .and_then(|mut g| g.take())
                && let Ok(mut g) = s_flush.surface.lock()
                && let Some(surf) = g.as_mut()
            {
                let suppressed = s_flush.suppressed.load(Ordering::Acquire);
                latest.hidden |= suppressed;
                latest.keyboard_focusable &= !suppressed;
                sync_detached_backdrop(surf, latest);
            }
        }));
    }
    if !first_frame_notified.swap(true, Ordering::AcqRel)
        && let Some(ctrl_arc) = ctrl_weak.upgrade()
    {
        let wid = wid.to_owned();
        let host_ui = Arc::clone(host);
        host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_detached_first_frame_ready(&wid, host_ui.as_ref());
            }
        }));
    }
}

pub(super) fn handle_detached_window_released(
    shared: &DetachedSharedState,
    host: &Arc<dyn IslandHostBridge>,
    ctrl_weak: &Weak<Mutex<NanoIslandController>>,
    wid: &str,
    generation: u64,
) {
    let old = shared.hwnd.swap(0, Ordering::AcqRel);
    shared.released_or_failed.store(true, Ordering::Release);
    if let Ok(mut g) = shared.capture.lock()
        && let Some(cap) = g.as_mut()
    {
        cap.stop();
    }
    if let Ok(mut g) = shared.surface.lock() {
        g.take();
    }
    unregister_live_hwnd(&shared.live_hwnds, old);
    if old != 0 {
        host.unregister_own_hwnd(old);
    }
    if !shared.closing_intentionally.load(Ordering::Acquire)
        && let Some(ctrl_arc) = ctrl_weak.upgrade()
    {
        let wid = wid.to_owned();
        let host_ui = Arc::clone(host);
        host.run_on_ui_thread(Box::new(move || {
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.on_detached_window_closed_externally(&wid, generation, host_ui.as_ref());
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordedSurfaceCalls {
        hidden_calls: usize,
        hit_regions: Vec<Vec<RectPx>>,
        bounds_calls: Vec<(RectPx, bool)>,
        backdrop_calls: Vec<(Vec<BackdropRegion>, BackdropStyle, bool)>,
        keyboard_focusable_calls: Vec<bool>,
    }

    struct RecordingDetachedSurface(Mutex<RecordedSurfaceCalls>);

    impl DetachedSurfaceOps for RecordingDetachedSurface {
        fn hide_surface(&mut self) {
            self.0.lock().unwrap().hidden_calls += 1;
        }
        fn apply_hit_regions(&self, rects: Vec<RectPx>) {
            self.0.lock().unwrap().hit_regions.push(rects);
        }
        fn apply_bounds_px(&self, rect: RectPx, show: bool) {
            self.0.lock().unwrap().bounds_calls.push((rect, show));
        }
        fn apply_backdrop_regions(
            &mut self,
            regions: &[BackdropRegion],
            style: BackdropStyle,
            enable: bool,
        ) {
            self.0
                .lock()
                .unwrap()
                .backdrop_calls
                .push((regions.to_vec(), style, enable));
        }
        fn set_keyboard_focusable_surface(&mut self, focusable: bool) {
            self.0
                .lock()
                .unwrap()
                .keyboard_focusable_calls
                .push(focusable);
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
            keyboard_focusable: false,
        };
        let mut surf = RecordingDetachedSurface(Mutex::new(RecordedSurfaceCalls::default()));

        apply_suppressed_to_surface(&mut surf, card_rect_px, dpi, bd, true);
        assert_eq!(surf.0.lock().unwrap().hidden_calls, 1);

        apply_suppressed_to_surface(&mut surf, card_rect_px, dpi, bd, false);
        let rec = surf.0.lock().unwrap();
        assert_eq!(
            rec.hit_regions,
            vec![vec![detached_card_hit_rect_px(card_rect_px, dpi)]]
        );
        assert_eq!(
            rec.bounds_calls,
            vec![(card_rect_to_window_rect_px(card_rect_px, dpi), true)]
        );
        let (regions, style, enabled) = &rec.backdrop_calls[0];
        assert!(*enabled);
        assert_eq!(
            *style,
            island_backdrop_style(60, IslandStyleMode::LiquidGlass)
        );
        assert_eq!(regions.len(), 1);
        assert!((regions[0].x - ISLAND_DETACHED_SHADOW_PAD_DIP).abs() < 1e-3);
        assert!((regions[0].width - 460.0).abs() < 1e-3);
        assert!((regions[0].height - 268.0).abs() < 1e-3);
        assert!((regions[0].corner_radius - ISLAND_DETACHED_RADIUS_DIP).abs() < 1e-3);
    }

    #[test]
    fn unsuppress_disables_backdrop_when_reduce_transparency_or_classic() {
        let card_rect_px = RectPx::new(100, 100, 560, 368);
        let mut surf = RecordingDetachedSurface(Mutex::new(RecordedSurfaceCalls::default()));
        for (style_mode, rt) in [
            (IslandStyleMode::LiquidGlass, true),
            (IslandStyleMode::Classic, false),
        ] {
            apply_suppressed_to_surface(
                &mut surf,
                card_rect_px,
                1.0,
                PendingDetachedBackdrop {
                    card_dip: (460.0, 268.0),
                    style_mode,
                    reduce_transparency: rt,
                    blur_percent: 80,
                    hidden: false,
                    keyboard_focusable: false,
                },
                false,
            );
        }
        let rec = surf.0.lock().unwrap();
        assert!(
            rec.backdrop_calls
                .iter()
                .all(|(r, _, en)| r.is_empty() && !*en)
        );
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
            keyboard_focusable: false,
        };
        let second = PendingDetachedBackdrop {
            card_dip: (460.0, 268.0),
            style_mode: IslandStyleMode::Frosted,
            reduce_transparency: true,
            blur_percent: 90,
            hidden: true,
            keyboard_focusable: true,
        };
        assert!(queue_pending_backdrop(&slot, first));
        assert!(!queue_pending_backdrop(&slot, second));
        assert_eq!(*slot.lock().unwrap(), Some(second));
        clear_pending_backdrop(&slot);
        assert!(slot.lock().unwrap().is_none());
        assert!(queue_pending_backdrop(&slot, first));
    }

    #[test]
    fn sync_detached_backdrop_preserves_keyboard_focusable_when_optical_lens_hides_host_backdrop() {
        let mut surf = RecordingDetachedSurface(Mutex::new(RecordedSurfaceCalls::default()));
        sync_detached_backdrop(
            &mut surf,
            PendingDetachedBackdrop {
                card_dip: (460.0, 268.0),
                style_mode: IslandStyleMode::LiquidGlass,
                reduce_transparency: false,
                blur_percent: 60,
                hidden: true,
                keyboard_focusable: true,
            },
        );
        let rec = surf.0.lock().unwrap();
        assert_eq!(rec.keyboard_focusable_calls, vec![true]);
        assert!(rec.backdrop_calls[0].0.is_empty() && !rec.backdrop_calls[0].2);
    }
}

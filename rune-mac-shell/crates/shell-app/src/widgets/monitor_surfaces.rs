//! Per-monitor desktop widget surface registry, monitor-scoped card filtering, external preview
//! target visibility, and multi-monitor `DesktopWidgetsState` / `DesktopWidgetsSurfaceTarget` sync.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rune::AppHandle;
use shell_compositor::{DesktopWidgetsSurfaceTarget, DesktopWidgetsSurfaceWakeHandle, RectPx};
use shell_ui::widget_renderer::{
    DesktopWidgetCardView, DesktopWidgetsState, ExternalWidgetDragPreview,
};
use shell_widgets::WidgetCommand;
use shell_win32::{DisplayDescriptor, MonitorMetrics};

use crate::state::ShellRuntime;

use super::controller::DesktopWidgetsController;
use super::layout_store::{
    PersistedWidgetCard, monitor_key_for_descriptor, reconcile_layout_cards_where,
    resolve_monitor_id_for_card_key,
};

/// Live per-display surface handles for one non-primary monitor's `desktop_widgets` GPU overlay.
#[derive(Clone)]
pub struct SecondaryWidgetSurfaceEntry {
    pub monitor_id: isize,
    pub descriptor: DisplayDescriptor,
    pub monitor_key: String,
    pub work_area_dip: [f32; 4],
    pub work_area_origin_px: (i32, i32),
    pub dpi_scale: f32,
    pub app_handle: AppHandle<DesktopWidgetsState>,
    pub surface_wake: DesktopWidgetsSurfaceWakeHandle,
}

/// Geometry and persistence affinity descriptor for whichever monitor (primary or secondary)
/// is targeted by a menu action, gallery mount, card resize, or cross-monitor drag.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetMonitorTarget {
    pub monitor_id: isize,
    pub is_primary: bool,
    pub monitor_key: Option<String>,
    pub work_area_dip: [f32; 4],
    pub work_area_origin_px: (i32, i32),
    pub dpi_scale: f32,
}

impl WidgetMonitorTarget {
    pub fn window_rect_px(&self) -> RectPx {
        let w = (self.work_area_dip[2] * self.dpi_scale).round().max(1.0) as i32;
        let h = (self.work_area_dip[3] * self.dpi_scale).round().max(1.0) as i32;
        RectPx::new(
            self.work_area_origin_px.0,
            self.work_area_origin_px.1,
            self.work_area_origin_px.0 + w,
            self.work_area_origin_px.1 + h,
        )
    }
}

fn squared_distance_to_rect(px: i32, py: i32, ox: i32, oy: i32, w: i32, h: i32) -> i64 {
    let rx1 = ox;
    let ry1 = oy;
    let rx2 = ox + w.max(1);
    let ry2 = oy + h.max(1);
    let dx = if px < rx1 {
        (rx1 - px) as i64
    } else if px >= rx2 {
        (px - rx2 + 1) as i64
    } else {
        0
    };
    let dy = if py < ry1 {
        (ry1 - py) as i64
    } else if py >= ry2 {
        (py - ry2 + 1) as i64
    } else {
        0
    };
    dx * dx + dy * dy
}

fn compute_hit_rects_for_cards(cards: &[DesktopWidgetCardView]) -> Vec<[f32; 4]> {
    cards
        .iter()
        .map(|c| {
            let (w, h) = c.size.dimensions_dip();
            [c.x_dip, c.y_dip, w, h]
        })
        .collect()
}

/// Tiny `2x2` hidden bounds anchored at a monitor's `work_area_origin_px` so an empty/disabled
/// `desktop_widgets` HWND stays on its own monitor (preserving DPI) without retaining a
/// full-screen D3D12 swapchain.
#[inline]
pub(crate) fn hidden_widget_surface_rect_px(origin_px: (i32, i32)) -> RectPx {
    RectPx::new(origin_px.0, origin_px.1, origin_px.0 + 2, origin_px.1 + 2)
}

/// Blur halo padding (in DIP, scaled by DPI) around the visible liquid-glass card union so
/// dual-filter Kawase blur taps and bezel refraction rays stay strictly inside the cropped
/// backdrop texture with zero edge darkening.
const WIDGET_BACKDROP_HALO_PAD_DIP: f32 = 64.0;
/// When the padded card union exceeds 80% of the monitor window area, fall back to capturing
/// the full window viewport so marginal savings don't pay extra crop churn during card drags.
const WIDGET_BACKDROP_FULLSCREEN_FALLBACK_RATIO: f64 = 0.80;

/// Cropped wallpaper capture geometry for a desktop widgets window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WidgetBackdropCropPlan {
    /// Screen-space `(left, top)` of the captured sub-rectangle.
    pub capture_pos_px: (i32, i32),
    /// Physical `(width, height)` of the captured sub-rectangle.
    pub capture_size_px: (i32, i32),
    /// Window-relative `[origin_x, origin_y]` in physical pixels (`capture_pos_px - win_rect.tl`).
    pub lens_origin_px: [i32; 2],
    /// Tight card union `[left, top, right, bottom]` in screen pixels (clamped to `win_rect`).
    pub lens_probe_px: [i32; 4],
}

/// Computes the cropped wallpaper capture sub-rectangle covering all visible liquid-glass widget
/// cards plus blur-halo padding, clamped to `win_rect`, naturally falling back to the full window
/// when the padded footprint exceeds 80% of the monitor surface.
pub(crate) fn plan_widget_backdrop_crop(
    win_rect: RectPx,
    backdrop_specs_dip: &[([f32; 4], f32, bool)],
    dpi_scale: f32,
) -> Option<WidgetBackdropCropPlan> {
    let win_w = win_rect.width();
    let win_h = win_rect.height();
    if win_w <= 0 || win_h <= 0 {
        return None;
    }
    let scale = dpi_scale.max(0.5);
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for &(r, _, skip) in backdrop_specs_dip {
        if skip {
            continue;
        }
        let l = win_rect.left + (r[0] * scale).floor() as i32;
        let t = win_rect.top + (r[1] * scale).floor() as i32;
        let ri = win_rect.left + ((r[0] + r[2]) * scale).ceil() as i32;
        let b = win_rect.top + ((r[1] + r[3]) * scale).ceil() as i32;
        min_x = min_x.min(l);
        min_y = min_y.min(t);
        max_x = max_x.max(ri);
        max_y = max_y.max(b);
    }
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let cl = min_x.max(win_rect.left);
    let ct = min_y.max(win_rect.top);
    let cr = max_x.min(win_rect.right);
    let cb = max_y.min(win_rect.bottom);
    if cr <= cl || cb <= ct {
        return None;
    }

    let pad_px = (WIDGET_BACKDROP_HALO_PAD_DIP * scale).ceil().max(64.0) as i32;
    let crop_l = cl.saturating_sub(pad_px).max(win_rect.left);
    let crop_t = ct.saturating_sub(pad_px).max(win_rect.top);
    let crop_r = cr.saturating_add(pad_px).min(win_rect.right);
    let crop_b = cb.saturating_add(pad_px).min(win_rect.bottom);
    let crop_w = crop_r - crop_l;
    let crop_h = crop_b - crop_t;
    let crop_area = (crop_w as f64) * (crop_h as f64);
    let win_area = (win_w as f64) * (win_h as f64);

    if crop_area > win_area * WIDGET_BACKDROP_FULLSCREEN_FALLBACK_RATIO {
        Some(WidgetBackdropCropPlan {
            capture_pos_px: (win_rect.left, win_rect.top),
            capture_size_px: (win_w, win_h),
            lens_origin_px: [0, 0],
            lens_probe_px: [cl, ct, cr, cb],
        })
    } else {
        Some(WidgetBackdropCropPlan {
            capture_pos_px: (crop_l, crop_t),
            capture_size_px: (crop_w, crop_h),
            lens_origin_px: [crop_l - win_rect.left, crop_t - win_rect.top],
            lens_probe_px: [cl, ct, cr, cb],
        })
    }
}

/// Synchronizes the wallpaper-only Liquid Glass [`BackdropCapture`] for a desktop widgets surface.
///
/// Crops the capture to the union bounding box of visible liquid-glass cards + blur halo padding
/// (registered with `macos_optical::set_hwnd_lens_subrect_px` for exact UV alignment), falling
/// back to full-window capture only when cards span >80% of the monitor surface.
pub(super) fn sync_widget_backdrop_capture(
    state: &DesktopWidgetsState,
    surf: &shell_compositor::DesktopWidgetsSurfaceController,
    backdrop_specs_dip: &[([f32; 4], f32, bool)],
    dpi_scale: f32,
    capture_slot: &std::sync::Arc<
        std::sync::Mutex<
            Option<crate::os_services::live_window_capture::dock::worker::BackdropCapture>,
        >,
    >,
) {
    let Ok(mut guard) = capture_slot.try_lock() else {
        return;
    };
    let Some(capture) = guard.as_mut() else {
        return;
    };
    let hwnd = surf.hwnd();
    let want_liquid = surf.is_visible()
        && !state.reduce_transparency
        && !state.frosted
        && state.card_style.is_liquid_glass()
        && backdrop_specs_dip.iter().any(|(_, _, skip)| !*skip);
    let Some(plan) = surf
        .last_rect_px()
        .filter(|_| want_liquid && hwnd != 0)
        .and_then(|win_rect| plan_widget_backdrop_crop(win_rect, backdrop_specs_dip, dpi_scale))
    else {
        macos_optical::set_hwnd_lens_subrect_px(hwnd, None);
        capture.stop();
        return;
    };
    macos_optical::set_hwnd_lens_subrect_px(
        hwnd,
        Some(macos_optical::LensSubrectPx {
            origin_px: plan.lens_origin_px,
            size_px: [plan.capture_size_px.0 as u32, plan.capture_size_px.1 as u32],
        }),
    );
    capture.sync_with_lens(
        hwnd,
        plan.capture_pos_px,
        plan.capture_size_px,
        Some(plan.lens_probe_px),
        true,
        state.allow_screenshots,
    );
}

impl DesktopWidgetsController {
    #[inline]
    pub(crate) fn primary_backdrop_capture_slot(
        &self,
    ) -> std::sync::Arc<
        std::sync::Mutex<
            Option<crate::os_services::live_window_capture::dock::worker::BackdropCapture>,
        >,
    > {
        std::sync::Arc::clone(&self.primary_backdrop_capture)
    }
    /// Synthesizes the [`DisplayDescriptor`] for the primary display from live controller geometry.
    pub fn primary_display_descriptor(&self) -> DisplayDescriptor {
        let scale = self.dpi_scale.max(0.5);
        let w_px = (self.work_area_dip[2] * scale).round().max(1.0) as i32;
        let h_px = (self.work_area_dip[3] * scale).round().max(1.0) as i32;
        let ox = self.work_area_origin_px.0;
        let oy = self.work_area_origin_px.1;
        DisplayDescriptor {
            hmonitor: self.primary_monitor_id,
            is_primary: true,
            metrics: MonitorMetrics {
                origin_phys: (ox, oy),
                size_phys: (w_px, h_px),
                work_rect_px: (ox, oy, ox + w_px, oy + h_px),
                dpi: (scale * 96.0).round() as u32,
                scale,
                size_dip: (self.work_area_dip[2], self.work_area_dip[3]),
            },
        }
    }

    /// Returns all currently mounted widget displays (primary + active secondary surfaces).
    pub fn active_displays(&self) -> Vec<DisplayDescriptor> {
        let mut out = Vec::with_capacity(1 + self.secondary_surfaces.len());
        out.push(self.primary_display_descriptor());
        let mut sec_ids: Vec<isize> = self.secondary_surfaces.keys().copied().collect();
        sec_ids.sort_unstable();
        for id in sec_ids {
            if let Some(sec) = self.secondary_surfaces.get(&id) {
                out.push(sec.descriptor);
            }
        }
        out
    }

    /// Returns the primary monitor target snapshot.
    pub fn primary_monitor_target(&self) -> WidgetMonitorTarget {
        WidgetMonitorTarget {
            monitor_id: self.primary_monitor_id,
            is_primary: true,
            monitor_key: None,
            work_area_dip: self.work_area_dip,
            work_area_origin_px: self.work_area_origin_px,
            dpi_scale: self.dpi_scale.max(0.5),
        }
    }

    /// Resolves `monitor_id` to a mounted [`WidgetMonitorTarget`], falling back to primary.
    pub fn monitor_target_for_id(&self, monitor_id: Option<isize>) -> WidgetMonitorTarget {
        if let Some(id) = monitor_id
            && id != 0
            && id != self.primary_monitor_id
            && let Some(sec) = self.secondary_surfaces.get(&id)
        {
            return WidgetMonitorTarget {
                monitor_id: sec.monitor_id,
                is_primary: false,
                monitor_key: Some(sec.monitor_key.clone()),
                work_area_dip: sec.work_area_dip,
                work_area_origin_px: sec.work_area_origin_px,
                dpi_scale: sec.dpi_scale.max(0.5),
            };
        }
        self.primary_monitor_target()
    }

    /// Resolves whichever mounted widget display contains (or is closest to) virtual-screen `(sx, sy)`.
    pub fn monitor_target_at_screen_px(
        &self,
        sx: i32,
        sy: i32,
        runtime: &ShellRuntime,
    ) -> WidgetMonitorTarget {
        if !self.secondary_surfaces.is_empty() {
            let displays = self.active_displays();
            if let Some(best) = displays.iter().min_by_key(|d| {
                squared_distance_to_rect(
                    sx,
                    sy,
                    d.metrics.origin_phys.0,
                    d.metrics.origin_phys.1,
                    d.metrics.size_phys.0,
                    d.metrics.size_phys.1,
                )
            }) {
                return self.monitor_target_for_id(Some(best.hmonitor));
            }
        }
        let topo = runtime.current_monitor_topology();
        if let Some(desc) = topo.monitor_at_point(sx, sy) {
            return self.monitor_target_for_id(Some(desc.hmonitor));
        }
        self.primary_monitor_target()
    }

    /// Resolves which currently connected monitor (`Some(hmonitor)`) owns `card_id`, or `None`
    /// if `card_id` belongs to an unplugged secondary monitor.
    pub fn card_monitor_id(&self, card_id: u64) -> Option<isize> {
        let pcard = self.layout.cards.iter().find(|c| c.card_id == card_id)?;
        let displays = self.active_displays();
        resolve_monitor_id_for_card_key(
            pcard.monitor_key.as_deref(),
            &displays,
            self.primary_monitor_id,
        )
    }

    /// Filters hydrated `DesktopWidgetCardView`s belonging to `monitor_id`.
    pub fn cards_for_monitor(
        &self,
        monitor_id: isize,
        displays: &[DisplayDescriptor],
    ) -> Vec<DesktopWidgetCardView> {
        let card_map: HashMap<u64, &PersistedWidgetCard> =
            self.layout.cards.iter().map(|c| (c.card_id, c)).collect();
        self.cards
            .iter()
            .filter(|view| {
                card_map.get(&view.card_id).is_some_and(|pcard| {
                    resolve_monitor_id_for_card_key(
                        pcard.monitor_key.as_deref(),
                        displays,
                        self.primary_monitor_id,
                    ) == Some(monitor_id)
                })
            })
            .cloned()
            .collect()
    }

    /// Returns `true` when at least one card is mounted on any currently connected display.
    pub fn has_any_active_visible_cards(&self) -> bool {
        let displays = self.active_displays();
        self.layout.cards.iter().any(|pcard| {
            resolve_monitor_id_for_card_key(
                pcard.monitor_key.as_deref(),
                &displays,
                self.primary_monitor_id,
            )
            .is_some()
        })
    }

    /// Updates the known primary `HMONITOR` handle when display topology refreshes.
    pub fn set_primary_monitor_id(&mut self, monitor_id: isize) {
        if monitor_id != 0 && self.primary_monitor_id != monitor_id {
            let old_primary = self.primary_monitor_id;
            self.primary_monitor_id = monitor_id;
            if self.last_active_widget_monitor_id == old_primary
                || self.last_active_widget_monitor_id == 0
            {
                self.last_active_widget_monitor_id = monitor_id;
            }
            if self.active_preview_monitor_id == Some(old_primary) {
                self.active_preview_monitor_id = Some(monitor_id);
            }
        }
    }

    /// Registers a newly spawned secondary monitor widget surface and reconciles any persisted
    /// cards assigned to that secondary monitor against its `work_area_dip`.
    pub fn register_secondary_surface(&mut self, entry: SecondaryWidgetSurfaceEntry) {
        let mon_id = entry.monitor_id;
        let work_area = entry.work_area_dip;
        self.secondary_surfaces.insert(mon_id, entry);
        let displays = self.active_displays();
        let primary_id = self.primary_monitor_id;
        if reconcile_layout_cards_where(
            &mut self.layout,
            |c| {
                resolve_monitor_id_for_card_key(c.monitor_key.as_deref(), &displays, primary_id)
                    == Some(mon_id)
            },
            None,
            work_area,
            false,
        ) {
            self.rebuild_views_from_layout();
            self.persist_layout();
        }
        self.sync_ui_and_surface_with_zorder();
    }

    /// Updates an existing secondary monitor surface after a resolution, origin, or DPI change.
    pub fn update_secondary_surface_geometry(
        &mut self,
        monitor_id: isize,
        desc: DisplayDescriptor,
        work_area_dip: [f32; 4],
        origin_px: (i32, i32),
        dpi_scale: f32,
    ) {
        let prev_work_area = self
            .secondary_surfaces
            .get(&monitor_id)
            .map(|s| s.work_area_dip);
        let new_key = monitor_key_for_descriptor(&desc).unwrap_or_default();
        let old_key = self
            .secondary_surfaces
            .get(&monitor_id)
            .map(|s| s.monitor_key.clone());
        if let Some(sec) = self.secondary_surfaces.get_mut(&monitor_id) {
            sec.descriptor = desc;
            sec.monitor_key = new_key.clone();
            sec.work_area_dip = work_area_dip;
            sec.work_area_origin_px = origin_px;
            sec.dpi_scale = dpi_scale.max(0.5);
        }
        let mut key_updated = false;
        if let Some(prev_k) = old_key
            && prev_k != new_key
            && !new_key.is_empty()
        {
            for card in &mut self.layout.cards {
                if card.monitor_key.as_deref() == Some(prev_k.as_str()) {
                    card.monitor_key = Some(new_key.clone());
                    key_updated = true;
                }
            }
        }
        let displays = self.active_displays();
        let primary_id = self.primary_monitor_id;
        let pos_updated = reconcile_layout_cards_where(
            &mut self.layout,
            |c| {
                resolve_monitor_id_for_card_key(c.monitor_key.as_deref(), &displays, primary_id)
                    == Some(monitor_id)
            },
            prev_work_area,
            work_area_dip,
            false,
        );
        if pos_updated {
            self.rebuild_views_from_layout();
        }
        if key_updated || pos_updated {
            self.persist_layout();
        }
        self.sync_ui_and_surface_with_zorder();
    }

    /// Unregisters an unplugged secondary monitor surface while keeping its persisted cards
    /// intact in `self.layout.cards` so re-plugging restores them automatically.
    pub fn unregister_secondary_surface(&mut self, monitor_id: isize) {
        self.secondary_surfaces.remove(&monitor_id);
        if self.active_preview_monitor_id == Some(monitor_id) {
            self.active_preview_monitor_id = None;
        }
        if self.last_active_widget_monitor_id == monitor_id {
            self.last_active_widget_monitor_id = self.primary_monitor_id;
        }
        self.sync_ui_and_surface();
    }

    /// Sets `external_drag_preview` on `target_monitor_id` (making even an empty target monitor
    /// visible immediately) while clearing `external_drag_preview` on all other monitors.
    pub fn set_active_external_preview(
        &mut self,
        target_monitor_id: Option<isize>,
        preview: Option<ExternalWidgetDragPreview>,
    ) {
        let resolved_target = target_monitor_id.map(|id| self.monitor_target_for_id(Some(id)).monitor_id);
        let next_preview_mon = if preview.is_some() {
            resolved_target
        } else {
            None
        };
        let prev_preview_mon = self.active_preview_monitor_id;
        self.active_preview_monitor_id = next_preview_mon;

        let primary_id = self.primary_monitor_id;
        if let Some(app) = &self.app_handle {
            let p_for_primary = if next_preview_mon == Some(primary_id) {
                preview.clone()
            } else {
                None
            };
            app.update_if(move |st, tx| {
                if st.external_drag_preview != p_for_primary {
                    st.external_drag_preview = p_for_primary;
                    tx.wake_after(Duration::ZERO);
                    true
                } else {
                    false
                }
            });
        }
        for (&sec_id, sec) in &self.secondary_surfaces {
            let p_for_sec = if next_preview_mon == Some(sec_id) {
                preview.clone()
            } else {
                None
            };
            sec.app_handle.update_if(move |st, tx| {
                if st.external_drag_preview != p_for_sec {
                    st.external_drag_preview = p_for_sec;
                    tx.wake_after(Duration::ZERO);
                    true
                } else {
                    false
                }
            });
        }

        if prev_preview_mon != next_preview_mon {
            self.publish_all_surface_targets(false);
        }
    }

    /// Broadcasts a decoded local photo RGBA texture to primary and all secondary widget surfaces.
    pub(crate) fn broadcast_decoded_photo(
        &self,
        path: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) {
        if let Some(app) = &self.app_handle {
            let p = path.clone();
            let buf = rgba.clone();
            app.update(move |st, tx| {
                st.set_photo_rgba(p, width, height, buf);
                tx.wake_after(Duration::ZERO);
            });
        }
        for sec in self.secondary_surfaces.values() {
            let p = path.clone();
            let buf = rgba.clone();
            sec.app_handle.update(move |st, tx| {
                st.set_photo_rgba(p, width, height, buf);
                tx.wake_after(Duration::ZERO);
            });
        }
    }

    /// Updates the propagated global surface material style (Liquid Glass / Frosted, tint, blur)
    /// across primary and all secondary desktop widget surfaces.
    pub fn set_surface_style(&mut self, style: shell_ui::GlobalSurfaceStyle) {
        if self.surface_style == style {
            return;
        }
        self.surface_style = style;
        self.sync_all_monitor_surfaces(false);
    }

    /// Updates whether desktop widget Liquid Glass capture must remain screenshot-visible.
    pub fn set_allow_screenshots(&mut self, allow: bool) {
        if self.allow_screenshots == allow {
            return;
        }
        self.allow_screenshots = allow;
        self.sync_all_monitor_surfaces(false);
    }

    /// Publishes updated `DesktopWidgetsState` and Win32 `DesktopWidgetsSurfaceTarget` across
    /// primary and all connected secondary monitors.
    pub(crate) fn sync_all_monitor_surfaces(&mut self, force_zorder_check: bool) {
        let displays = self.active_displays();
        let show = self.layout.show_desktop_widgets;
        let policy = self.layout.appearance_policy;
        let card_style = self.layout.desktop_card_style;
        let surface_style = self.surface_style;
        let allow_screenshots = self.allow_screenshots;
        let dark = self.dark;
        let rt_trans = self.reduce_transparency;
        let r_motion = self.reduce_motion;
        let focused = self.desktop_focused;
        let dev = self.dev_mode;
        let wire = self.wireframe_on;
        let locale = self.locale;
        let aod = self.layout.aod_mode;
        let utc_off = shell_win32::local_utc_offset_secs();

        let primary_cards = if show {
            self.cards_for_monitor(self.primary_monitor_id, &displays)
        } else {
            Vec::new()
        };
        let primary_work_area = self.work_area_dip;
        if let Some(handle) = &self.app_handle {
            handle.update(move |st, tx| {
                st.reduce_motion = r_motion;
                st.local_utc_offset_secs = utc_off;
                st.clock_live_enabled = true;
                st.locale = locale;
                st.sync_cards_preserving_motion(primary_cards);
                st.appearance_policy = policy;
                st.card_style = card_style;
                st.blur_percent = surface_style.blur_percent;
                st.glass_tinted = surface_style.glass_tinted;
                st.frosted = surface_style.is_frosted();
                st.allow_screenshots = allow_screenshots;
                st.dark = dark;
                st.reduce_transparency = rt_trans;
                st.desktop_focused = focused;
                st.dev_mode = dev;
                st.wireframe_on = wire;
                st.work_area = primary_work_area;
                st.aod_mode = aod;
                tx.wake_after(Duration::ZERO);
            });
        }

        let sec_ids: Vec<isize> = self.secondary_surfaces.keys().copied().collect();
        for sec_id in sec_ids {
            let sec_cards = if show {
                self.cards_for_monitor(sec_id, &displays)
            } else {
                Vec::new()
            };
            if let Some(sec) = self.secondary_surfaces.get(&sec_id) {
                let sec_work_area = sec.work_area_dip;
                sec.app_handle.update(move |st, tx| {
                    st.reduce_motion = r_motion;
                    st.local_utc_offset_secs = utc_off;
                    st.clock_live_enabled = true;
                    st.locale = locale;
                    st.sync_cards_preserving_motion(sec_cards);
                    st.appearance_policy = policy;
                    st.card_style = card_style;
                    st.blur_percent = surface_style.blur_percent;
                    st.glass_tinted = surface_style.glass_tinted;
                    st.frosted = surface_style.is_frosted();
                    st.allow_screenshots = allow_screenshots;
                    st.dark = dark;
                    st.reduce_transparency = rt_trans;
                    st.desktop_focused = focused;
                    st.dev_mode = dev;
                    st.wireframe_on = wire;
                    st.work_area = sec_work_area;
                    st.aod_mode = aod;
                    tx.wake_after(Duration::ZERO);
                });
            }
        }

        self.publish_all_surface_targets(force_zorder_check);
        self.sync_active_worker_instances(self.last_nc_open_for_worker);
    }

    /// Incrementally updates ONLY `monitor_id`'s `AppHandle` + `DesktopWidgetsSurfaceTarget`
    /// when a background `widget-worker` tick modifies a card on that specific display,
    /// leaving all other monitors completely idle (`0 FPS`).
    pub(crate) fn sync_single_monitor_surface(&mut self, monitor_id: isize) {
        let displays = self.active_displays();
        let show = self.layout.show_desktop_widgets;
        let policy = self.layout.appearance_policy;
        let card_style = self.layout.desktop_card_style;
        let surface_style = self.surface_style;
        let allow_screenshots = self.allow_screenshots;
        let dark = self.dark;
        let rt_trans = self.reduce_transparency;
        let r_motion = self.reduce_motion;
        let focused = self.desktop_focused;
        let dev = self.dev_mode;
        let wire = self.wireframe_on;
        let locale = self.locale;
        let aod = self.layout.aod_mode;
        let utc_off = shell_win32::local_utc_offset_secs();

        if monitor_id == self.primary_monitor_id || !self.secondary_surfaces.contains_key(&monitor_id)
        {
            let primary_cards = if show {
                self.cards_for_monitor(self.primary_monitor_id, &displays)
            } else {
                Vec::new()
            };
            let primary_hits = compute_hit_rects_for_cards(&primary_cards);
            let primary_work_area = self.work_area_dip;
            if let Some(handle) = &self.app_handle {
                handle.update(move |st, tx| {
                    st.reduce_motion = r_motion;
                    st.local_utc_offset_secs = utc_off;
                    st.clock_live_enabled = true;
                    st.locale = locale;
                    st.sync_cards_preserving_motion(primary_cards);
                    st.appearance_policy = policy;
                    st.card_style = card_style;
                    st.blur_percent = surface_style.blur_percent;
                    st.glass_tinted = surface_style.glass_tinted;
                    st.frosted = surface_style.is_frosted();
                    st.allow_screenshots = allow_screenshots;
                    st.dark = dark;
                    st.reduce_transparency = rt_trans;
                    st.desktop_focused = focused;
                    st.dev_mode = dev;
                    st.wireframe_on = wire;
                    st.work_area = primary_work_area;
                    st.aod_mode = aod;
                    tx.wake_after(Duration::ZERO);
                });
            }
            let primary_has_preview =
                self.active_preview_monitor_id == Some(self.primary_monitor_id);
            let primary_visible = (show && !primary_hits.is_empty()) || primary_has_preview;
            let primary_rect_px = if primary_visible {
                self.work_area_window_rect_px()
            } else {
                hidden_widget_surface_rect_px(self.work_area_origin_px)
            };
            self.surface_wake.publish_target(DesktopWidgetsSurfaceTarget {
                visible: primary_visible,
                rect_px: primary_rect_px,
                hit_rects_dip: primary_hits,
                reduce_transparency: rt_trans,
                force_zorder_check: false,
            });
            return;
        }

        let sec_cards = if show {
            self.cards_for_monitor(monitor_id, &displays)
        } else {
            Vec::new()
        };
        let sec_hits = compute_hit_rects_for_cards(&sec_cards);
        let sec_has_preview = self.active_preview_monitor_id == Some(monitor_id);
        if let Some(sec) = self.secondary_surfaces.get(&monitor_id) {
            let sec_work_area = sec.work_area_dip;
            let sec_target = WidgetMonitorTarget {
                monitor_id: sec.monitor_id,
                is_primary: false,
                monitor_key: Some(sec.monitor_key.clone()),
                work_area_dip: sec_work_area,
                work_area_origin_px: sec.work_area_origin_px,
                dpi_scale: sec.dpi_scale,
            };
            sec.app_handle.update(move |st, tx| {
                st.reduce_motion = r_motion;
                st.local_utc_offset_secs = utc_off;
                st.clock_live_enabled = true;
                st.locale = locale;
                st.sync_cards_preserving_motion(sec_cards);
                st.appearance_policy = policy;
                st.card_style = card_style;
                st.blur_percent = surface_style.blur_percent;
                st.glass_tinted = surface_style.glass_tinted;
                st.frosted = surface_style.is_frosted();
                st.allow_screenshots = allow_screenshots;
                st.dark = dark;
                st.reduce_transparency = rt_trans;
                st.desktop_focused = focused;
                st.dev_mode = dev;
                st.wireframe_on = wire;
                st.work_area = sec_work_area;
                st.aod_mode = aod;
                tx.wake_after(Duration::ZERO);
            });
            let sec_visible = (show && !sec_hits.is_empty()) || sec_has_preview;
            let sec_rect_px = if sec_visible {
                sec_target.window_rect_px()
            } else {
                hidden_widget_surface_rect_px(sec.work_area_origin_px)
            };
            sec.surface_wake.publish_target(DesktopWidgetsSurfaceTarget {
                visible: sec_visible,
                rect_px: sec_rect_px,
                hit_rects_dip: sec_hits,
                reduce_transparency: rt_trans,
                force_zorder_check: false,
            });
        }
    }

    /// Computes the live set of visible/active widget instances for the `widget-worker`.
    pub(crate) fn compute_active_worker_instances(&self, nc_open: bool) -> HashSet<u64> {
        let mut active = HashSet::new();
        if self.layout.show_desktop_widgets {
            let displays = self.active_displays();
            for pcard in &self.layout.cards {
                if resolve_monitor_id_for_card_key(
                    pcard.monitor_key.as_deref(),
                    &displays,
                    self.primary_monitor_id,
                )
                .is_none()
                {
                    continue;
                }
                if pcard.entries.is_empty() {
                    continue;
                }
                if pcard.smart_rotate_enabled && pcard.entries.len() > 1 {
                    for entry in &pcard.entries {
                        if entry.enabled {
                            active.insert(entry.instance_id);
                        }
                    }
                    if active.is_empty()
                        && let Some(first) = pcard.entries.first()
                    {
                        active.insert(first.instance_id);
                    }
                } else {
                    let eff_idx = pcard.active_index % pcard.entries.len();
                    if let Some(cur) = pcard.entries.get(eff_idx).filter(|e| e.enabled) {
                        active.insert(cur.instance_id);
                    } else if let Some(first_en) = pcard.entries.iter().find(|e| e.enabled) {
                        active.insert(first_en.instance_id);
                    } else if let Some(first) = pcard.entries.first() {
                        active.insert(first.instance_id);
                    }
                }
            }
        }
        if nc_open {
            for acc in &self.layout.accessory_slots {
                active.insert(acc.instance_id);
            }
        }
        active.extend(self.island_plugins.mounted_instances.keys().copied());
        active
    }

    /// Computes and pushes the live set of visible/active widget instances to `widget-worker`
    /// so hidden stack pages, unplugged monitor cards, and closed Notification Center slots sleep at 0 Hz.
    pub(crate) fn sync_active_worker_instances(&mut self, nc_open: bool) {
        self.last_nc_open_for_worker = nc_open;
        let Some(handle) = &self.runtime_handle else {
            return;
        };
        let active = self.compute_active_worker_instances(nc_open);
        if active != self.last_active_worker_instances {
            self.last_active_worker_instances = active.clone();
            handle.send(WidgetCommand::SetActiveInstances(active));
        }
    }

    pub(crate) fn publish_all_surface_targets(&self, force_zorder_check: bool) {
        let displays = self.active_displays();
        let show = self.layout.show_desktop_widgets;

        let primary_cards = if show {
            self.cards_for_monitor(self.primary_monitor_id, &displays)
        } else {
            Vec::new()
        };
        let primary_hits = compute_hit_rects_for_cards(&primary_cards);
        let primary_has_preview = self.active_preview_monitor_id == Some(self.primary_monitor_id);
        let primary_visible = (show && !primary_hits.is_empty()) || primary_has_preview;
        let primary_rect_px = if primary_visible {
            self.work_area_window_rect_px()
        } else {
            hidden_widget_surface_rect_px(self.work_area_origin_px)
        };
        self.surface_wake.publish_target(DesktopWidgetsSurfaceTarget {
            visible: primary_visible,
            rect_px: primary_rect_px,
            hit_rects_dip: primary_hits,
            reduce_transparency: self.reduce_transparency,
            force_zorder_check,
        });

        for (&sec_id, sec) in &self.secondary_surfaces {
            let sec_cards = if show {
                self.cards_for_monitor(sec_id, &displays)
            } else {
                Vec::new()
            };
            let sec_hits = compute_hit_rects_for_cards(&sec_cards);
            let sec_has_preview = self.active_preview_monitor_id == Some(sec_id);
            let sec_target = WidgetMonitorTarget {
                monitor_id: sec.monitor_id,
                is_primary: false,
                monitor_key: Some(sec.monitor_key.clone()),
                work_area_dip: sec.work_area_dip,
                work_area_origin_px: sec.work_area_origin_px,
                dpi_scale: sec.dpi_scale,
            };
            let sec_visible = (show && !sec_hits.is_empty()) || sec_has_preview;
            let sec_rect_px = if sec_visible {
                sec_target.window_rect_px()
            } else {
                hidden_widget_surface_rect_px(sec.work_area_origin_px)
            };
            sec.surface_wake.publish_target(DesktopWidgetsSurfaceTarget {
                visible: sec_visible,
                rect_px: sec_rect_px,
                hit_rects_dip: sec_hits,
                reduce_transparency: self.reduce_transparency,
                force_zorder_check,
            });
        }
    }
}

#[cfg(test)]
mod backdrop_crop_tests {
    use super::*;

    #[test]
    fn widget_backdrop_crop_tightly_bounds_corner_cards_with_halo_padding() {
        // 4K monitor at 2.0x DPI (`1920x1080` DIP = `3840x2160` px), offset on secondary display.
        let win = RectPx::new(1920, 0, 1920 + 3840, 2160);
        // Two cards clustered in the top-right (`x=1600..1860, y=40..420` DIP) + one skipped card.
        let specs = [
            ([1600.0, 40.0, 260.0, 160.0], 24.0, false),
            ([1600.0, 220.0, 260.0, 200.0], 24.0, false),
            ([20.0, 800.0, 300.0, 200.0], 24.0, true), // skipped (non-liquid-glass)
        ];
        let plan = plan_widget_backdrop_crop(win, &specs, 2.0)
            .expect("visible liquid-glass cards must produce a crop plan");

        // Tight card union in window px: x=3200..3720, y=80..840 -> screen x=5120..5640, y=80..840.
        assert_eq!(plan.lens_probe_px, [1920 + 3200, 80, 1920 + 3720, 840]);
        // Halo pad at 2.0x = 128 px, clamped to win_rect `[1920..5760, 0..2160]`.
        // x: 3200-128 = 3072 .. min(3720+128, 3840) = 3840 -> width = 768.
        // y: max(80-128, 0) = 0 .. 840+128 = 968 -> height = 968.
        assert_eq!(plan.lens_origin_px, [3072, 0]);
        assert_eq!(plan.capture_pos_px, (1920 + 3072, 0));
        assert_eq!(plan.capture_size_px, (768, 968));
        // Massive VRAM savings: 768*968 / (3840*2160) ~= 9% of full screen!
        let area_ratio = (plan.capture_size_px.0 as f64 * plan.capture_size_px.1 as f64)
            / (3840.0 * 2160.0);
        assert!(area_ratio < 0.15, "expected >85% area savings, got ratio {area_ratio}");
    }

    #[test]
    fn widget_backdrop_crop_falls_back_to_full_window_above_80_percent_coverage() {
        let win = RectPx::new(0, 0, 1920, 1080);
        // Two cards in opposite corners so union covers >80% of screen.
        let specs = [
            ([20.0, 20.0, 200.0, 200.0], 20.0, false),
            ([1700.0, 860.0, 200.0, 200.0], 20.0, false),
        ];
        let plan = plan_widget_backdrop_crop(win, &specs, 1.0)
            .expect("spanning cards must fall back cleanly to full window");
        assert_eq!(plan.capture_pos_px, (0, 0));
        assert_eq!(plan.capture_size_px, (1920, 1080));
        assert_eq!(plan.lens_origin_px, [0, 0]);
    }

    #[test]
    fn widget_backdrop_crop_returns_none_when_all_cards_skipped_or_offscreen() {
        let win = RectPx::new(0, 0, 1920, 1080);
        assert!(plan_widget_backdrop_crop(win, &[([10.0, 10.0, 100.0, 100.0], 16.0, true)], 1.0).is_none());
        assert!(plan_widget_backdrop_crop(win, &[], 1.0).is_none());
        assert!(plan_widget_backdrop_crop(win, &[([2500.0, 10.0, 100.0, 100.0], 16.0, false)], 1.0).is_none());
    }
}

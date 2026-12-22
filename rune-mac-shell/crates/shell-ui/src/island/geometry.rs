//! Pure layout geometry, multi-edge capsule placement, corner radius interpolation, and
//! compact/piercing alert banner rect computation for NanoIsland.

use shell_island_core::IslandAlertKind;

use super::model::{
    ISLAND_COMPACT_H_DIP, ISLAND_COMPACT_MIN_W_DIP, ISLAND_COMPACT_W_DIP,
    ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EXPANDED_H_DIP,
    ISLAND_EXPANDED_W_DIP, ISLAND_MAIN_CANVAS_PAD_DIP, ISLAND_VERTICAL_H_DIP,
    ISLAND_VERTICAL_W_DIP, IslandAlign, IslandDockMode, IslandPhase,
};
use super::overlays::should_render_compact_banner;
use super::state::NanoIslandState;

const ISLAND_EDGE_INSET_DIP: f32 = 8.0;
const ISLAND_V2_EXPANDED_W_DIP: f32 = 460.0;
const ISLAND_V2_EXPANDED_H_DIP: f32 = 268.0;
const ISLAND_V2_EXPANDED_MIN_W_DIP: f32 = 390.0;
const ISLAND_V2_EXPANDED_MIN_H_DIP: f32 = 232.0;
const ISLAND_LEGACY_EXPANDED_MIN_W_DIP: f32 = 312.0;
const ISLAND_LEGACY_EXPANDED_MIN_H_DIP: f32 = 180.0;
const ISLAND_ALERT_GAP_DIP: f32 = 6.0;
const ISLAND_ALERT_HORIZONTAL_HEADROOM_DIP: f32 = 74.0;
const ISLAND_ALERT_VERTICAL_HEADROOM_DIP: f32 = 220.0;
const ISLAND_ALERT_MIN_CANVAS_W_DIP: f32 = 284.0;

impl NanoIslandState {
    /// Returns `true` when NanoIsland should render with flush `EdgeNotch` geometry & concave ears.
    /// Downgrades cleanly to floating `Capsule` when the same-side Dock pushes the island off the
    /// screen edge (`actually_flush == false`).
    #[inline]
    pub fn is_effective_edge_notch(&self) -> bool {
        self.config.shape_style.is_edge_notch() && self.actually_flush
    }

    /// Smoothly interpolated corner radius (DIP) between compact pill (`min(w, h) * 0.5`) and
    /// expanded card (`24.0`), shared by both UI chrome and `HostBackdrop` clip geometry.
    #[inline]
    pub fn capsule_corner_radius_dip(&self, rect: [f32; 4]) -> f32 {
        let min_half = rect[2].min(rect[3]) * 0.5;
        let t = self.expand_progress.value().clamp(0.0, 1.0);
        lerp(min_half, 24.0_f32.min(min_half), t)
    }

    /// Computes the compact capsule `(width, height)` in DIP, honoring vertical edge rails and
    /// `menubar_safe_width_dip` when fused inside the top MenuBar.
    pub fn compact_size_dip(&self) -> (f32, f32) {
        let scale = self.effective_scale();
        if self.config.dock_mode.is_vertical() {
            let w = (ISLAND_VERTICAL_W_DIP * scale).clamp(38.0, 50.0);
            let h = (ISLAND_VERTICAL_H_DIP * scale).clamp(140.0, 224.0);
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

    /// Computes the expanded interactive card `(width, height)` in DIP with safe minimum floors so
    /// 6-week calendars and multi-column controls never clip even at 80% scale.
    #[inline]
    pub fn expanded_size_dip(&self) -> (f32, f32) {
        let scale = self.effective_scale();
        if self.has_any_v2_module() {
            (
                (ISLAND_V2_EXPANDED_W_DIP * scale).max(ISLAND_V2_EXPANDED_MIN_W_DIP),
                (ISLAND_V2_EXPANDED_H_DIP * scale).max(ISLAND_V2_EXPANDED_MIN_H_DIP),
            )
        } else {
            (
                (ISLAND_EXPANDED_W_DIP * scale).max(ISLAND_LEGACY_EXPANDED_MIN_W_DIP),
                (ISLAND_EXPANDED_H_DIP * scale).max(ISLAND_LEGACY_EXPANDED_MIN_H_DIP),
            )
        }
    }

    /// Computes a fixed, generous transparent canvas `(width, height)` in DIP that accommodates
    /// `HiddenEdge`, `Compact`, compact alert banners, and `Expanded` cards without resizing the
    /// HWND during transitions, while preserving [`ISLAND_MAIN_CANVAS_PAD_DIP`] on every free side
    /// (`0.0` on the flush screen edge in `EdgeNotch` mode).
    pub fn fixed_canvas_size_dip(&self) -> (f32, f32) {
        let (cw_c, ch_c) = self.compact_size_dip();
        let (ew, eh) = self.expanded_size_dip();
        let pad = ISLAND_MAIN_CANVAS_PAD_DIP;
        let notch = self.is_effective_edge_notch();

        if self.config.dock_mode.is_vertical() {
            let body_w = ew.max(cw_c + ISLAND_ALERT_VERTICAL_HEADROOM_DIP);
            let body_h = eh.max(ch_c);
            let pad_w = if notch { pad } else { pad * 2.0 };
            (body_w + pad_w, body_h + pad * 2.0)
        } else {
            let body_w = ew.max(cw_c).max(ISLAND_ALERT_MIN_CANVAS_W_DIP);
            let body_h = eh.max(ch_c + ISLAND_ALERT_HORIZONTAL_HEADROOM_DIP);
            let pad_h = if notch { pad } else { pad * 2.0 };
            (body_w + pad * 2.0, body_h + pad_h)
        }
    }

    /// Computes the current capsule/card `[x, y, w, h]` inside `(canvas_w, canvas_h)` DIPs.
    ///
    /// Continuously interpolates size and edge insets across `edge_reveal` (`HiddenEdge <-> Compact`)
    /// and `expand_progress` (`Compact <-> Expanded`), keeps a rock-solid anchor across
    /// `HiddenEdge -> Compact -> Expanded` inside the fixed generous canvas, degrades cleanly on
    /// narrow `6 DIP` probe canvases, and honors `bridge_drag.main_rect_dip` anchoring during
    /// Liquid Bridge canvas expansion.
    pub fn current_capsule_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> [f32; 4] {
        if matches!(
            self.phase,
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
        ) && let Some(drag) = &self.bridge_drag
            && let Some(anchored) = drag.main_rect_dip
        {
            return anchored;
        }

        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let reveal = self.edge_reveal.value().clamp(0.0, 1.0);
        let (strip_w, strip_h) = if self.config.dock_mode.is_vertical() {
            (ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EDGE_STRIP_LONG_DIP)
        } else {
            (ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP)
        };
        let (compact_w, compact_h) = self.compact_size_dip();
        let (exp_w, exp_h) = self.expanded_size_dip();
        let base_w = lerp(strip_w, compact_w, reveal);
        let base_h = lerp(strip_h, compact_h, reveal);
        let t = self.expand_progress.value().clamp(0.0, 1.0);
        let (w, h) = (lerp(base_w, exp_w, t).min(cw), lerp(base_h, exp_h, t).min(ch));

        let pad_in = ISLAND_MAIN_CANVAS_PAD_DIP
            .min(((cw - w) * 0.5).max(0.0));

        if self.is_effective_edge_notch() {
            let x = match self.config.dock_mode {
                IslandDockMode::LeftVertical => 0.0,
                IslandDockMode::RightVertical => (cw - w).max(0.0),
                IslandDockMode::TopMenubarFusion
                | IslandDockMode::TopFloating
                | IslandDockMode::BottomEdge => match self.config.horizontal_align {
                    IslandAlign::Center => ((cw - w) * 0.5).max(0.0),
                    IslandAlign::Left => pad_in,
                    IslandAlign::Right => (cw - w - pad_in).max(0.0),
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

        let inset_edge = lerp(1.0, ISLAND_EDGE_INSET_DIP, reveal);
        let x = match self.config.dock_mode {
            IslandDockMode::LeftVertical => inset_edge.min((cw - w).max(0.0)),
            IslandDockMode::RightVertical => {
                (cw - w - inset_edge.min((cw - w).max(0.0))).max(0.0)
            }
            IslandDockMode::TopMenubarFusion
            | IslandDockMode::TopFloating
            | IslandDockMode::BottomEdge => match self.config.horizontal_align {
                IslandAlign::Center => ((cw - w) * 0.5).max(0.0),
                IslandAlign::Left => pad_in,
                IslandAlign::Right => (cw - w - pad_in).max(0.0),
            },
        };
        let y = match self.config.dock_mode {
            IslandDockMode::TopMenubarFusion => {
                lerp(0.5, 4.0, reveal).min((ch - h).max(0.0))
            }
            IslandDockMode::TopFloating => inset_edge.min((ch - h).max(0.0)),
            IslandDockMode::BottomEdge => {
                (ch - h - inset_edge.min((ch - h).max(0.0))).max(0.0)
            }
            IslandDockMode::LeftVertical | IslandDockMode::RightVertical => {
                ((ch - h) * 0.5).max(0.0)
            }
        };
        [x, y, w, h]
    }

    /// Computes the deterministic canvas-local `[x, y, w, h]` rect (DIP) of the compact/piercing
    /// floating alert banner when visible in non-Expanded, non-HiddenEdge, non-bridging phase.
    ///
    /// Shared by `bridge_layer.rs` for positioning and `shell-app` for `WM_NCHITTEST` hit-testing.
    pub fn alert_banner_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> Option<[f32; 4]> {
        if matches!(
            self.phase,
            IslandPhase::Expanded
                | IslandPhase::HiddenEdge
                | IslandPhase::DraggingDetach
                | IslandPhase::BridgingMerge
        ) || self.bridge_drag.is_some()
        {
            return None;
        }
        let alert = self.hub.active_alert.as_ref()?;
        if !should_render_compact_banner(alert) {
            return None;
        }

        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let capsule = self.current_capsule_rect_dip(cw, ch);
        let (target_w, target_h) = match alert.kind {
            IslandAlertKind::InputHud => (200.0_f32, 36.0_f32),
            IslandAlertKind::OtpVerification => (276.0_f32, 62.0_f32),
            _ => (276.0_f32, 56.0_f32),
        };
        let bw = target_w.min((cw - 8.0).max(120.0)).min(cw);
        let bh = target_h.min(ch);
        let max_x = (cw - bw).max(0.0);
        let max_y = (ch - bh).max(0.0);

        let (bx, by) = match self.config.dock_mode {
            IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => {
                let x = (capsule[0] + (capsule[2] - bw) * 0.5).clamp(4.0_f32.min(max_x), max_x);
                let y = (capsule[1] + capsule[3] + ISLAND_ALERT_GAP_DIP).clamp(0.0, max_y);
                (x, y)
            }
            IslandDockMode::BottomEdge => {
                let x = (capsule[0] + (capsule[2] - bw) * 0.5).clamp(4.0_f32.min(max_x), max_x);
                let y = (capsule[1] - ISLAND_ALERT_GAP_DIP - bh).clamp(0.0, max_y);
                (x, y)
            }
            IslandDockMode::LeftVertical => {
                let x = (capsule[0] + capsule[2] + ISLAND_ALERT_GAP_DIP).clamp(0.0, max_x);
                let y = (capsule[1] + (capsule[3] - bh) * 0.5).clamp(4.0_f32.min(max_y), max_y);
                (x, y)
            }
            IslandDockMode::RightVertical => {
                let x = (capsule[0] - ISLAND_ALERT_GAP_DIP - bw).clamp(0.0, max_x);
                let y = (capsule[1] + (capsule[3] - bh) * 0.5).clamp(4.0_f32.min(max_y), max_y);
                (x, y)
            }
        };
        Some([bx, by, bw, bh])
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

//! Pure layout geometry, multi-edge capsule placement, corner radius interpolation, and
//! compact/piercing alert banner rect computation for NanoIsland.

use shell_island_core::IslandAlertKind;

use super::model::{
    ISLAND_BRIDGE_RELEASE_GAP_DIP, ISLAND_COMPACT_H_DIP, ISLAND_COMPACT_IDLE_SHRINK_SECS,
    ISLAND_COMPACT_MIN_W_DIP, ISLAND_COMPACT_PARK_PAD_DIP, ISLAND_DETACHED_H_DIP,
    ISLAND_DETACHED_W_DIP, ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP,
    ISLAND_EXPANDED_H_DIP, ISLAND_EXPANDED_W_DIP, ISLAND_MAIN_CANVAS_PAD_DIP,
    ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD,
    ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    ISLAND_PAGE_SHELF, ISLAND_PAGE_TODOS, ISLAND_VERTICAL_H_DIP, ISLAND_VERTICAL_W_DIP,
    IslandAlign, IslandDockMode, IslandMediaActivity, IslandPhase, NanoIslandV2Config,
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
/// Symmetrical horizontal headroom per side (DIP) reserving space for the IM side-wing + shadow.
const ISLAND_IM_WING_SIDE_HEADROOM_DIP: f32 = 46.0;

impl NanoIslandState {
    /// Updates the elastic compact-width spring target to match active resident slots.
    pub fn sync_compact_width_target(&mut self, snap: bool) {
        let target = super::resident_bar::desired_compact_width_dip(self);
        if (target - self.compact_width_spring.value()).abs() > 2.0
            || (target - self.compact_width_spring.target).abs() > 2.0
        {
            self.reset_compact_idle_shrink();
        }
        if snap {
            self.compact_width_spring.snap(target);
            let pet_ctx = super::pet_face::pet_context_for(self);
            self.fx.pet.snap_to_context(pet_ctx);
        } else {
            self.compact_width_spring
                .set_target_with_motion(target, self.reduce_motion);
        }
    }

    /// Replaces the v2 configuration, reconciles `active_tab_widget_id` against still-enabled
    /// pages, and updates the elastic compact-width spring target.
    pub fn set_v2_config(&mut self, v2: NanoIslandV2Config) {
        self.reset_compact_idle_shrink();
        self.v2 = v2;
        if let Some(active) = &self.active_tab_widget_id {
            let pages = self.available_page_ids();
            if !pages.iter().any(|id| id == active) {
                self.active_tab_widget_id = pages.into_iter().next();
            }
        }
        self.sync_compact_width_target(self.reduce_motion);
    }

    /// Replaces active media telemetry, triggers synced lyric micro-lift when the active lyric
    /// line advances, and updates the elastic compact-width spring target.
    pub fn set_media(&mut self, media: Option<IslandMediaActivity>) {
        let next_line = media
            .as_ref()
            .map(|m| m.lyric_line.trim())
            .unwrap_or_default();
        if !next_line.is_empty()
            && !self.fx.last_lyric_line_seen.is_empty()
            && next_line != self.fx.last_lyric_line_seen
        {
            self.fx.lyric_fade.trigger(self.reduce_motion);
        }
        self.fx.last_lyric_line_seen.clear();
        self.fx.last_lyric_line_seen.push_str(next_line);
        self.media = media;
        self.sync_compact_width_target(self.reduce_motion);
    }

    /// Expands the island directly onto `page_id` when available (alias for `open_page_and_expand`).
    #[inline]
    pub fn expand_to_page(&mut self, page_id: &str) -> bool {
        self.open_page_and_expand(page_id)
    }

    /// Returns the ordered carousel page IDs currently active on NanoIsland (strictly filtering
    /// out redundant `"desk_hub"`, normalizing legacy `v2.page_order` keys via
    /// `shell_island_core::expand_legacy_page_order`, and using the 14 independent module switches
    /// as the single source of truth for built-in islands plus mounted plugin cards).
    /// Always returns at least one page (`ISLAND_PAGE_MEDIA`) as a last-resort fallback.
    pub fn available_page_ids(&self) -> Vec<String> {
        let mut pages = Vec::with_capacity(14 + self.mounted_cards.len());
        let order = shell_island_core::expand_legacy_page_order(&self.v2.page_order);
        let has_v2 = self.has_any_v2_module();

        for id in order {
            if id.eq_ignore_ascii_case("desk_hub") {
                continue;
            }
            let enabled = match id.as_str() {
                ISLAND_PAGE_MEDIA => self.config.show_media_lyrics,
                ISLAND_PAGE_CALENDAR => self.v2.enable_calendar,
                ISLAND_PAGE_TODOS => self.v2.enable_todos,
                ISLAND_PAGE_HEALTH => self.v2.enable_health,
                ISLAND_PAGE_SHELF => self.v2.enable_shelf,
                ISLAND_PAGE_CLIPBOARD => self.v2.enable_clipboard,
                ISLAND_PAGE_MAIL => self.v2.enable_mail,
                ISLAND_PAGE_AI_QUOTA => self.v2.enable_ai_quota,
                ISLAND_PAGE_AI_AGENTS => self.v2.enable_ai_agents,
                ISLAND_PAGE_PERFORMANCE => self.v2.enable_performance,
                ISLAND_PAGE_DEVICES => self.v2.enable_devices,
                ISLAND_PAGE_NETWORK => {
                    if has_v2 {
                        self.v2.enable_network
                    } else {
                        self.config.show_network_speed
                    }
                }
                ISLAND_PAGE_MESSAGES => self.v2.enable_messages,
                ISLAND_PAGE_PRIVACY => self.v2.enable_privacy,
                other => {
                    self.mounted_cards.iter().any(|c| c.widget_id == other)
                        && self.catalog_allows_plugin(other)
                }
            };
            if enabled && !pages.iter().any(|p| p == &id) {
                pages.push(id);
            }
        }

        for card in &self.mounted_cards {
            if !card.widget_id.is_empty()
                && !card.widget_id.eq_ignore_ascii_case("desk_hub")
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

    pub(super) fn catalog_allows_plugin(&self, widget_id: &str) -> bool {
        !widget_id.eq_ignore_ascii_case("desk_hub")
    }
    /// Returns `true` when NanoIsland should render with flush `EdgeNotch` geometry & concave ears.
    /// Downgrades cleanly to floating `Capsule` when the same-side Dock pushes the island off the
    /// screen edge (`actually_flush == false`).
    #[inline]
    pub fn is_effective_edge_notch(&self) -> bool {
        self.config.shape_style.is_edge_notch() && self.actually_flush
    }

    /// Smoothly interpolated corner radius (DIP) between compact pill/notch and expanded card
    /// (`24.0`), shared by UI chrome, `EdgeNotch` concave-ear geometry, `LiquidBridgeSpec`, and
    /// DirectComposition `HostBackdrop` clip geometry so zero radius pop occurs during transitions.
    #[inline]
    pub fn capsule_corner_radius_dip(&self, rect: [f32; 4]) -> f32 {
        let min_half = rect[2].min(rect[3]) * 0.5;
        let t = self.expand_progress.value().clamp(0.0, 1.0);
        let compact_r = if self.is_effective_edge_notch() {
            let (cw, ch) = self.compact_size_dip();
            if self.config.dock_mode.is_vertical() {
                (cw * 0.40).clamp(12.0, 18.0).min(min_half)
            } else {
                (cw.min(ch) * 0.44).clamp(10.0, 16.0).min(min_half)
            }
        } else {
            min_half
        };
        lerp(compact_r, 24.0_f32.min(min_half), t)
    }

    /// Computes the elastic compact capsule `(width, height)` in DIP, honoring vertical edge rails,
    /// `compact_width_spring`, and `menubar_safe_width_dip` when fused inside the top MenuBar.
    pub fn compact_size_dip(&self) -> (f32, f32) {
        if self.config.dock_mode.is_vertical() {
            return (ISLAND_VERTICAL_W_DIP, ISLAND_VERTICAL_H_DIP);
        }
        let max_w = super::resident_bar::compact_max_width_dip(self);
        let min_w = ISLAND_COMPACT_MIN_W_DIP.min(max_w).max(48.0);
        let spring_w = self.compact_width_spring.value();
        let w = if spring_w.is_finite() {
            spring_w.clamp(min_w, max_w)
        } else {
            min_w
        };
        (w.max(48.0), ISLAND_COMPACT_H_DIP)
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
    /// `HiddenEdge`, elastic `Compact`, compact alert banners, external IM side-wing capsules, and
    /// `Expanded` cards without resizing the HWND during transitions, while preserving
    /// [`ISLAND_MAIN_CANVAS_PAD_DIP`] on every free side (`0.0` on the flush screen edge in
    /// `EdgeNotch` mode).
    pub fn fixed_canvas_size_dip(&self) -> (f32, f32) {
        let (cw_c, ch_c) = self.compact_size_dip();
        let (ew, eh) = self.expanded_size_dip();
        let pad = ISLAND_MAIN_CANVAS_PAD_DIP;
        let notch = self.is_effective_edge_notch();

        if self.config.dock_mode.is_vertical() {
            let bridge_w = if self.config.enable_liquid_bridge {
                ISLAND_VERTICAL_W_DIP + ISLAND_BRIDGE_RELEASE_GAP_DIP + ISLAND_DETACHED_W_DIP + 28.0
            } else {
                0.0
            };
            let body_w = if self.has_any_v2_module() {
                (ew + ISLAND_ALERT_VERTICAL_HEADROOM_DIP).max(bridge_w)
            } else {
                ew.max(cw_c + ISLAND_ALERT_VERTICAL_HEADROOM_DIP).max(bridge_w)
            };
            let body_h = eh.max(ch_c).max(if self.config.enable_liquid_bridge {
                ISLAND_DETACHED_H_DIP * 2.0 + 180.0
            } else {
                0.0
            });
            let pad_w = if notch { pad } else { pad * 2.0 };
            (body_w + pad_w, body_h + pad * 2.0)
        } else {
            let max_compact = if self.has_any_v2_module() {
                super::resident_bar::compact_max_width_dip(self)
            } else {
                cw_c
            };
            // Reserve full horizontal & vertical Liquid Bridge merge/detach corridor inside the
            // fixed transparent canvas so bridging NEVER resizes or shifts the main Win32 HWND
            // (zero SwapChain rebuild, zero top-pill teleport, zero clipped corner artifacts).
            let (bridge_w, bridge_h) = if self.config.enable_liquid_bridge {
                (
                    ISLAND_DETACHED_W_DIP * 2.0 + 220.0,
                    ISLAND_COMPACT_H_DIP + ISLAND_BRIDGE_RELEASE_GAP_DIP + ISLAND_DETACHED_H_DIP
                        + 40.0,
                )
            } else {
                (0.0, 0.0)
            };
            let body_w = (ew
                .max(cw_c)
                .max(max_compact)
                .max(ISLAND_ALERT_MIN_CANVAS_W_DIP)
                + ISLAND_IM_WING_SIDE_HEADROOM_DIP * 2.0)
                .max(bridge_w);
            let body_h = if self.has_any_v2_module() {
                (eh + ISLAND_ALERT_HORIZONTAL_HEADROOM_DIP).max(bridge_h)
            } else {
                eh.max(ch_c + ISLAND_ALERT_HORIZONTAL_HEADROOM_DIP).max(bridge_h)
            };
            let pad_h = if notch { pad } else { pad * 2.0 };
            (body_w + pad * 2.0, body_h + pad_h)
        }
    }

    /// Returns `true` ONLY when NanoIsland is settled in `Compact` phase with no hover, alert
    /// banner, system HUD, file/bridge drag, IM side-wing, or active geometry spring motion.
    #[inline]
    pub fn can_shrink_compact_canvas(&self) -> bool {
        self.phase == IslandPhase::Compact
            && !self.pointer_inside
            && !self.file_drag_hovering
            && !self.alert_hovered
            && self.hover_timer_secs.is_none()
            && self.wake_banner_timer_secs.is_none()
            && self.hub.active_alert.is_none()
            && self.system_hud.is_none()
            && self.bridge_drag.is_none()
            && !super::im_wing::should_show_im_side_wing(self)
            && !self.is_bounds_animating()
            && self.expand_progress.value() <= 0.01
            && self.edge_reveal.value() >= 0.99
            && self.hover_swell.value() <= 0.01
    }

    /// Resets the compact idle countdown and immediately unshrinks a parked canvas.
    /// Returns `true` when `compact_idle_shrunk` transitioned from `true` to `false`.
    #[inline]
    pub fn reset_compact_idle_shrink(&mut self) -> bool {
        self.compact_idle_elapsed_secs = 0.0;
        let was_shrunk = self.compact_idle_shrunk;
        self.compact_idle_shrunk = false;
        was_shrunk
    }

    /// Advances the 30-second compact idle shrink clock by `dt_secs` (driven by low-frequency
    /// host ticks, preserving strict 0 FPS idle).
    ///
    /// Returns `true` ONLY when `compact_idle_shrunk` flips (`false -> true` at `>= 30s` or
    /// `true -> false` immediately when eligibility is lost).
    pub fn advance_compact_idle(&mut self, dt_secs: f32) -> bool {
        let dt = if dt_secs.is_finite() {
            dt_secs.max(0.0)
        } else {
            0.0
        };
        if !self.can_shrink_compact_canvas() {
            return self.reset_compact_idle_shrink();
        }
        if self.compact_idle_shrunk {
            return false;
        }
        self.compact_idle_elapsed_secs += dt;
        if self.compact_idle_elapsed_secs >= ISLAND_COMPACT_IDLE_SHRINK_SECS {
            self.compact_idle_shrunk = true;
            return true;
        }
        false
    }

    /// Computes the tight parked transparent canvas `(width, height)` in DIP for settled compact
    /// idle mode, preserving [`ISLAND_COMPACT_PARK_PAD_DIP`] shadow/swell headroom and keeping
    /// the compact capsule at the exact same screen-space coordinates across all dock modes and
    /// horizontal alignments.
    pub fn compact_parked_canvas_size_dip(&self) -> (f32, f32) {
        let (fixed_w, fixed_h) = self.fixed_canvas_size_dip();
        let (compact_w, compact_h) = self.compact_size_dip();
        let pad = ISLAND_COMPACT_PARK_PAD_DIP;
        let notch = self.is_effective_edge_notch();
        let align_even = |v: f32| (v * 0.5).ceil() * 2.0;

        let (parked_w, parked_h) = if self.config.dock_mode.is_vertical() {
            let pad_w = if notch { pad } else { pad * 2.0 };
            (compact_w + pad_w, align_even(compact_h + pad * 2.0))
        } else {
            // Left/Right horizontal alignments anchor the capsule at `ISLAND_MAIN_CANVAS_PAD_DIP`
            // inside the canvas (`place_capsule_in_canvas`), so keeping `ISLAND_MAIN_CANVAS_PAD_DIP`
            // on horizontal flanks guarantees 0.0 DIP screen-space X drift on shrink/unshrink.
            let pad_w = match self.config.horizontal_align {
                IslandAlign::Center => pad * 2.0,
                IslandAlign::Left | IslandAlign::Right => ISLAND_MAIN_CANVAS_PAD_DIP * 2.0,
            };
            let pad_h = if notch { pad } else { pad * 2.0 };
            (align_even(compact_w + pad_w), compact_h + pad_h)
        };
        (parked_w.min(fixed_w), parked_h.min(fixed_h))
    }

    /// Returns the live effective main-window canvas `(width, height)` in DIP:
    /// [`Self::compact_parked_canvas_size_dip`] when idle-parked in settled compact mode,
    /// otherwise [`Self::fixed_canvas_size_dip`].
    #[inline]
    pub fn effective_canvas_size_dip(&self) -> (f32, f32) {
        if self.compact_idle_shrunk && self.can_shrink_compact_canvas() {
            self.compact_parked_canvas_size_dip()
        } else {
            self.fixed_canvas_size_dip()
        }
    }

    /// Computes the deterministic canvas-local `[x, y, w, h]` rect (DIP) of the external Daozai
    /// IM unread side-wing capsule when visible.
    ///
    /// Shared by `bridge_layer.rs` for positioning and `shell-app` for `WM_NCHITTEST` hit-testing.
    #[inline]
    pub fn im_wing_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> Option<[f32; 4]> {
        super::im_wing::compute_im_wing_rect_dip(self, canvas_w, canvas_h)
    }

    /// Computes the current capsule/card `[x, y, w, h]` inside `(canvas_w, canvas_h)` DIPs.
    ///
    /// Continuously interpolates size and edge insets across `edge_reveal` (`HiddenEdge <-> Compact`)
    /// and `expand_progress` (`Compact <-> Expanded`), keeps a rock-solid anchor across
    /// `HiddenEdge -> Compact -> Expanded` inside the fixed generous canvas, degrades cleanly on
    /// narrow `6 DIP` probe canvases, and honors `bridge_drag.main_rect_dip` anchoring during
    /// Liquid Bridge canvas expansion.
    pub fn current_capsule_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> [f32; 4] {
        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        if matches!(
            self.phase,
            IslandPhase::DraggingDetach | IslandPhase::BridgingMerge
        ) && let Some(drag) = &self.bridge_drag
        {
            return drag
                .main_rect_dip
                .unwrap_or_else(|| self.settled_compact_rect_dip(cw, ch));
        }

        let reveal_raw = self.edge_reveal.value().clamp(0.0, 1.08);
        let reveal = reveal_raw.clamp(0.0, 1.0);
        let (strip_w, strip_h) = if self.config.dock_mode.is_vertical() {
            (ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EDGE_STRIP_LONG_DIP)
        } else {
            (ISLAND_EDGE_STRIP_LONG_DIP, ISLAND_EDGE_STRIP_THICK_DIP)
        };
        let (raw_compact_w, raw_compact_h) = self.compact_size_dip();
        let (raw_exp_w, raw_exp_h) = self.expanded_size_dip();
        let (compact_w, compact_h) = (raw_compact_w.min(cw), raw_compact_h.min(ch));
        let (exp_w, exp_h) = (raw_exp_w.min(cw), raw_exp_h.min(ch));
        let t_w_raw = self.expand_progress.value().clamp(0.0, 1.08);
        let t_h_raw = self.effective_expand_height_t().clamp(0.0, 1.08);
        let swell = if self.reduce_motion {
            0.0
        } else {
            self.hover_swell.value().clamp(0.0, 1.15) * (1.0 - t_w_raw.clamp(0.0, 1.0))
        };
        let (swell_w, swell_h) = if self.config.dock_mode.is_vertical() {
            (1.0 + 0.115 * swell, 1.0 + 0.055 * swell)
        } else {
            (1.0 + 0.055 * swell, 1.0 + 0.115 * swell)
        };
        let base_w = lerp(strip_w, (compact_w * swell_w).min(cw), reveal_raw);
        let base_h = lerp(strip_h, (compact_h * swell_h).min(ch), reveal_raw);
        let min_w = strip_w.min(compact_w).min(cw);
        let min_h = strip_h.min(compact_h).min(ch);
        // When a wide resident bar expands into a narrower card, couple width narrowing to height
        // progress with an ease-out curve so no awkward wide-and-tall box flashes mid-transition.
        let raw_w = if !self.config.dock_mode.is_vertical()
            && base_w > exp_w + 1.0
            && (t_w_raw > 0.005 || t_h_raw > 0.005)
        {
            let k = t_h_raw.clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - k) * (1.0 - k);
            lerp(base_w, exp_w, ease)
        } else {
            lerp(base_w, exp_w, t_w_raw)
        };
        let raw_h = lerp(base_h, exp_h, t_h_raw);
        let (drag_sw, drag_sh) = self
            .fx
            .drag_physics
            .scale_wh(self.config.dock_mode.is_vertical(), self.reduce_motion);
        let (w, h) = (
            (raw_w * drag_sw).clamp(min_w, cw),
            (raw_h * drag_sh).clamp(min_h, ch),
        );
        self.place_capsule_in_canvas(cw, ch, w, h, reveal)
    }

    /// Settled canvas-local `[x, y, w, h]` of the expanded card (`expand = 1.0, reveal = 1.0`,
    /// zero spring overshoot / hover-swell / drag-squish). Used to pin expanded inner content
    /// at fixed canvas coordinates while the elastic outer glass shell morphs around it.
    pub fn settled_expanded_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> [f32; 4] {
        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let (raw_exp_w, raw_exp_h) = self.expanded_size_dip();
        let (ew, eh) = (raw_exp_w.min(cw), raw_exp_h.min(ch));
        self.place_capsule_in_canvas(cw, ch, ew, eh, 1.0)
    }

    /// Settled canvas-local `[x, y, w, h]` of the compact capsule (`expand = 0.0, reveal = 1.0`,
    /// zero hover-swell / drag-squish). Used to keep compact inner content anchored during
    /// expand crossfade without jumping or reflowing.
    pub fn settled_compact_rect_dip(&self, canvas_w: f32, canvas_h: f32) -> [f32; 4] {
        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let (raw_cw, raw_ch) = self.compact_size_dip();
        let (w, h) = (raw_cw.min(cw), raw_ch.min(ch));
        self.place_capsule_in_canvas(cw, ch, w, h, 1.0)
    }

    fn place_capsule_in_canvas(
        &self,
        cw: f32,
        ch: f32,
        w: f32,
        h: f32,
        reveal: f32,
    ) -> [f32; 4] {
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
            IslandPhase::HiddenEdge
                | IslandPhase::DraggingDetach
                | IslandPhase::BridgingMerge
        ) || self.bridge_drag.is_some()
        {
            return None;
        }
        let alert = self.hub.active_alert.as_ref()?;
        if self.phase == IslandPhase::Expanded
            && !matches!(
                alert.kind,
                IslandAlertKind::AiAgentDone
                    | IslandAlertKind::AiAgentApproval
                    | IslandAlertKind::HealthReminder
            )
        {
            return None;
        }
        if !should_render_compact_banner(alert) {
            return None;
        }

        let cw = canvas_w.max(1.0);
        let ch = canvas_h.max(1.0);
        let capsule = self.current_capsule_rect_dip(cw, ch);
        let (target_w, target_h) = match alert.kind {
            IslandAlertKind::InputHud => (200.0_f32, 36.0_f32),
            IslandAlertKind::OtpVerification => (276.0_f32, 62.0_f32),
            IslandAlertKind::HealthReminder => (320.0_f32, 56.0_f32),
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

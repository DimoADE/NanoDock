//! Pure layout geometry, multi-edge capsule placement, corner radius interpolation, and
//! compact/piercing alert banner rect computation for NanoIsland.

use shell_island_core::IslandAlertKind;

use super::model::{
    ISLAND_COMPACT_H_DIP, ISLAND_COMPACT_MIN_W_DIP, ISLAND_EDGE_STRIP_LONG_DIP,
    ISLAND_EDGE_STRIP_THICK_DIP, ISLAND_EXPANDED_H_DIP, ISLAND_EXPANDED_W_DIP,
    ISLAND_MAIN_CANVAS_PAD_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA,
    ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES,
    ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES,
    ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF,
    ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS, ISLAND_VERTICAL_H_DIP, ISLAND_VERTICAL_W_DIP,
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
        if snap {
            self.compact_width_spring.snap(target);
        } else {
            self.compact_width_spring
                .set_target_with_motion(target, self.reduce_motion);
        }
    }

    /// Replaces the v2 configuration and updates the elastic compact-width spring target.
    pub fn set_v2_config(&mut self, v2: NanoIslandV2Config) {
        self.v2 = v2;
        self.sync_compact_width_target(self.reduce_motion);
    }

    /// Replaces active media telemetry and updates the elastic compact-width spring target.
    pub fn set_media(&mut self, media: Option<IslandMediaActivity>) {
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
    /// `shell_island_core::expand_legacy_page_order`, and respecting all 14 independent module
    /// switches, `enabled_catalog_cards`, and mounted plugin cards).
    /// Always returns at least one page (`ISLAND_PAGE_MEDIA`).
    pub fn available_page_ids(&self) -> Vec<String> {
        let mut pages = Vec::with_capacity(14 + self.mounted_cards.len());
        let order = shell_island_core::expand_legacy_page_order(&self.v2.page_order);
        let has_v2 = self.has_any_v2_module();

        for id in order {
            if id.eq_ignore_ascii_case("desk_hub") {
                continue;
            }
            let enabled = match id.as_str() {
                ISLAND_PAGE_MEDIA => {
                    (self.config.show_media_lyrics || self.media.is_some())
                        && self.catalog_allows_page(ISLAND_PAGE_MEDIA)
                }
                ISLAND_PAGE_CALENDAR => {
                    self.v2.enable_calendar && self.catalog_allows_page(ISLAND_PAGE_CALENDAR)
                }
                ISLAND_PAGE_TODOS => {
                    self.v2.enable_todos && self.catalog_allows_page(ISLAND_PAGE_TODOS)
                }
                ISLAND_PAGE_HEALTH => {
                    self.v2.enable_health && self.catalog_allows_page(ISLAND_PAGE_HEALTH)
                }
                ISLAND_PAGE_SHELF => {
                    self.v2.enable_shelf && self.catalog_allows_page(ISLAND_PAGE_SHELF)
                }
                ISLAND_PAGE_CLIPBOARD => {
                    self.v2.enable_clipboard && self.catalog_allows_page(ISLAND_PAGE_CLIPBOARD)
                }
                ISLAND_PAGE_MAIL => {
                    self.v2.enable_mail && self.catalog_allows_page(ISLAND_PAGE_MAIL)
                }
                ISLAND_PAGE_AI_QUOTA => {
                    self.v2.enable_ai_quota && self.catalog_allows_page(ISLAND_PAGE_AI_QUOTA)
                }
                ISLAND_PAGE_AI_AGENTS => {
                    self.v2.enable_ai_agents && self.catalog_allows_page(ISLAND_PAGE_AI_AGENTS)
                }
                ISLAND_PAGE_PERFORMANCE => {
                    self.v2.enable_performance
                        && self.catalog_allows_page(ISLAND_PAGE_PERFORMANCE)
                }
                ISLAND_PAGE_DEVICES => {
                    self.v2.enable_devices && self.catalog_allows_page(ISLAND_PAGE_DEVICES)
                }
                ISLAND_PAGE_NETWORK => {
                    let net_on = if has_v2 {
                        self.v2.enable_network
                    } else {
                        self.config.show_network_speed
                    };
                    net_on && self.catalog_allows_page(ISLAND_PAGE_NETWORK)
                }
                ISLAND_PAGE_MESSAGES => {
                    self.v2.enable_messages && self.catalog_allows_page(ISLAND_PAGE_MESSAGES)
                }
                ISLAND_PAGE_PRIVACY => {
                    self.v2.enable_privacy && self.catalog_allows_page(ISLAND_PAGE_PRIVACY)
                }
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

    pub(super) fn catalog_allows_page(&self, page_id: &str) -> bool {
        if self.enabled_catalog_cards.is_empty() {
            return true;
        }
        let ids: &[&str] = match page_id {
            ISLAND_PAGE_MEDIA => &["basic.music", ISLAND_PAGE_MEDIA],
            ISLAND_PAGE_CALENDAR => &[
                "basic.calendar",
                "sched.calendar",
                "sched.feishu",
                "sched.dingtalk",
                "sched.wecom",
                ISLAND_PAGE_CALENDAR,
                ISLAND_PAGE_DAILY,
            ],
            ISLAND_PAGE_TODOS => &[
                "basic.pomodoro",
                "basic.alarm",
                "sched.todos",
                ISLAND_PAGE_TODOS,
                ISLAND_PAGE_DAILY,
            ],
            ISLAND_PAGE_HEALTH => &["daily.health", ISLAND_PAGE_HEALTH, ISLAND_PAGE_DAILY],
            ISLAND_PAGE_SHELF => &["util.shelf", ISLAND_PAGE_SHELF, ISLAND_PAGE_SHELF_CLIP],
            ISLAND_PAGE_CLIPBOARD => &[
                "util.clipboard",
                ISLAND_PAGE_CLIPBOARD,
                ISLAND_PAGE_SHELF_CLIP,
            ],
            ISLAND_PAGE_MAIL => &[
                "mail.gmail",
                "mail.qq",
                "mail.netease",
                "mail.outlook",
                "mail.otp",
                ISLAND_PAGE_MAIL,
            ],
            ISLAND_PAGE_AI_QUOTA => &[
                "ai.quota",
                "ai.tokens",
                "ai.chatgpt",
                "ai.claude",
                "ai.antigravity",
                "ai.dimo",
                ISLAND_PAGE_AI_QUOTA,
                ISLAND_PAGE_AI,
            ],
            ISLAND_PAGE_AI_AGENTS => &["ai.agents", ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI],
            ISLAND_PAGE_PERFORMANCE => &[
                "util.hardware",
                "perf.ports",
                ISLAND_PAGE_PERFORMANCE,
            ],
            ISLAND_PAGE_DEVICES => &["ctrl.bluetooth", ISLAND_PAGE_DEVICES],
            ISLAND_PAGE_NETWORK => &["ctrl.wifi", ISLAND_PAGE_NETWORK],
            ISLAND_PAGE_MESSAGES => &[
                "msg.qq",
                "msg.wechat",
                "msg.feishu",
                "msg.wecom",
                "msg.dingtalk",
                ISLAND_PAGE_MESSAGES,
            ],
            ISLAND_PAGE_PRIVACY => &["devices.privacy", ISLAND_PAGE_PRIVACY],
            ISLAND_PAGE_SHELF_CLIP => &["util.shelf", "util.clipboard", ISLAND_PAGE_SHELF_CLIP],
            ISLAND_PAGE_DAILY => &[
                "basic.pomodoro",
                "basic.alarm",
                "basic.calendar",
                "daily.health",
                "sched.calendar",
                "sched.todos",
                "sched.feishu",
                "sched.dingtalk",
                "sched.wecom",
                ISLAND_PAGE_DAILY,
            ],
            ISLAND_PAGE_AI => &[
                "ai.quota",
                "ai.tokens",
                "ai.chatgpt",
                "ai.claude",
                "ai.antigravity",
                "ai.dimo",
                ISLAND_PAGE_AI,
            ],
            _ => return true,
        };
        ids.iter().any(|id| self.is_catalog_card_enabled(id))
    }

    pub(super) fn catalog_allows_plugin(&self, widget_id: &str) -> bool {
        if widget_id.eq_ignore_ascii_case("desk_hub") {
            return false;
        }
        if self.enabled_catalog_cards.is_empty() {
            return true;
        }
        let linked = match widget_id.to_ascii_lowercase().as_str() {
            "focus_pomodoro" => Some("basic.pomodoro"),
            "world_clock" => Some("basic.alarm"),
            "holidays_countdown" => Some("basic.calendar"),
            "weather_air" => Some("basic.weather"),
            "quick_translate" => Some("util.clipboard"),
            "system_pulse" => Some("util.hardware"),
            _ => None,
        };
        match linked {
            Some(card_id) => {
                self.is_catalog_card_enabled(card_id) || self.is_catalog_card_enabled(widget_id)
            }
            None => true,
        }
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
            let body_w = if self.has_any_v2_module() {
                ew + ISLAND_ALERT_VERTICAL_HEADROOM_DIP
            } else {
                ew.max(cw_c + ISLAND_ALERT_VERTICAL_HEADROOM_DIP)
            };
            let body_h = eh.max(ch_c);
            let pad_w = if notch { pad } else { pad * 2.0 };
            (body_w + pad_w, body_h + pad * 2.0)
        } else {
            let max_compact = if self.has_any_v2_module() {
                super::resident_bar::compact_max_width_dip(self)
            } else {
                cw_c
            };
            let body_w = ew
                .max(cw_c)
                .max(max_compact)
                .max(ISLAND_ALERT_MIN_CANVAS_W_DIP)
                + ISLAND_IM_WING_SIDE_HEADROOM_DIP * 2.0;
            let body_h = if self.has_any_v2_module() {
                eh + ISLAND_ALERT_HORIZONTAL_HEADROOM_DIP
            } else {
                eh.max(ch_c + ISLAND_ALERT_HORIZONTAL_HEADROOM_DIP)
            };
            let pad_h = if notch { pad } else { pad * 2.0 };
            (body_w + pad * 2.0, body_h + pad_h)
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
            IslandPhase::HiddenEdge
                | IslandPhase::DraggingDetach
                | IslandPhase::BridgingMerge
        ) || self.bridge_drag.is_some()
        {
            return None;
        }
        let alert = self.hub.active_alert.as_ref()?;
        if self.phase == IslandPhase::Expanded && alert.kind != IslandAlertKind::AiAgentDone {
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

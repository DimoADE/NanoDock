//! Pure data models, geometry constants, configuration mirror, and callback signatures for
//! NanoIsland (zero Win32 dependencies).

use std::fmt;
use std::sync::Arc;

use macos_kit::{Spring1D, Spring2D};
use shell_widget_ir::{CallbackToken, WidgetTree};

/// Built-in page ID for the Media & Lyrics carousel page.
pub const ISLAND_PAGE_MEDIA: &str = "__media__";
/// Built-in page ID for the dedicated Calendar page.
pub const ISLAND_PAGE_CALENDAR: &str = "__calendar__";
/// Built-in page ID for the dedicated Repeating Todos page.
pub const ISLAND_PAGE_TODOS: &str = "__todos__";
/// Built-in page ID for the dedicated Health Rhythm page.
pub const ISLAND_PAGE_HEALTH: &str = "__health__";
/// Built-in page ID for the dedicated File Drop Shelf page.
pub const ISLAND_PAGE_SHELF: &str = "__shelf__";
/// Built-in page ID for the dedicated Rich Clipboard History page.
pub const ISLAND_PAGE_CLIPBOARD: &str = "__clipboard__";
/// Built-in page ID for the Multi-Account IMAP Mail & OTP page.
pub const ISLAND_PAGE_MAIL: &str = "__mail__";
/// Built-in page ID for the dedicated AI Quota Monitor page.
pub const ISLAND_PAGE_AI_QUOTA: &str = "__ai_quota__";
/// Built-in page ID for the dedicated Local AI Coding Agents Board page.
pub const ISLAND_PAGE_AI_AGENTS: &str = "__ai_agents__";
/// Built-in page ID for the System Performance, Top Processes & Dev Ports page.
pub const ISLAND_PAGE_PERFORMANCE: &str = "__performance__";
/// Built-in page ID for the dedicated Wireless Peripherals page.
pub const ISLAND_PAGE_DEVICES: &str = "__devices__";
/// Built-in page ID for the dedicated Live Network & Proxy page.
pub const ISLAND_PAGE_NETWORK: &str = "__network__";
/// Built-in page ID for the dedicated IM Unread Messages page.
pub const ISLAND_PAGE_MESSAGES: &str = "__messages__";
/// Built-in page ID for the dedicated Hardware Privacy Guard page.
pub const ISLAND_PAGE_PRIVACY: &str = "__privacy__";
/// Legacy combined page ID kept for v2 -> v3 migration compatibility.
pub const ISLAND_PAGE_SHELF_CLIP: &str = "__shelf_clip__";
/// Legacy combined page ID kept for v2 -> v3 migration compatibility.
pub const ISLAND_PAGE_DAILY: &str = "__daily__";
/// Legacy combined page ID kept for v2 -> v3 migration compatibility.
pub const ISLAND_PAGE_AI: &str = "__ai__";
/// Cooldown (seconds) between discrete wheel page flips to prevent trackpad multi-skip.
pub const ISLAND_WHEEL_FLIP_COOLDOWN_SECS: f64 = 0.18;
/// Daozai-aligned debounce (seconds) before collapsing an unpinned expanded card when the cursor
/// moves outside the island rect.
pub const ISLAND_LEAVE_DELAY_SECS: f32 = 0.12;
/// Safety fallback timeout (seconds) for keeping the separated detached pill painted on the main
/// canvas while waiting for the standalone detached HWND to paint its first frame.
pub const ISLAND_DETACH_HANDOFF_TIMEOUT_SECS: f32 = 0.40;
/// Generous transparent shadow & concave-ear canvas padding (DIP) around the main NanoIsland.
pub const ISLAND_MAIN_CANVAS_PAD_DIP: f32 = 36.0;
/// Continuous settled `Compact` idle duration (seconds) before silently shrinking the main HWND
/// canvas to tight parked bounds to cut SwapChain VRAM by 4×–6×.
pub const ISLAND_COMPACT_IDLE_SHRINK_SECS: f32 = 30.0;
/// Transparent shadow & hover-swell padding (DIP) around the compact capsule when idle-parked.
pub const ISLAND_COMPACT_PARK_PAD_DIP: f32 = 24.0;
/// Transparent shadow padding (DIP) on each side of a standalone detached island window.
pub const ISLAND_DETACHED_SHADOW_PAD_DIP: f32 = 24.0;
/// Corner radius (DIP) for standalone detached island cards (matches main Expanded card radius).
pub const ISLAND_DETACHED_RADIUS_DIP: f32 = 24.0;

/// Edge-to-edge proximity distance (DIP) that activates the liquid merge bridge.
pub const ISLAND_BRIDGE_ACTIVATE_GAP_DIP: f32 = 64.0;
/// Edge-to-edge proximity distance (DIP) that releases the liquid merge bridge (hysteresis).
pub const ISLAND_BRIDGE_RELEASE_GAP_DIP: f32 = 80.0;
/// Long edge length of the `HiddenEdge` thin pill strip in DIP.
pub const ISLAND_EDGE_STRIP_LONG_DIP: f32 = 72.0;
/// Thickness of the `HiddenEdge` thin pill strip in DIP.
pub const ISLAND_EDGE_STRIP_THICK_DIP: f32 = 5.0;
/// Default horizontal compact capsule width in DIP.
pub const ISLAND_COMPACT_W_DIP: f32 = 240.0;
/// Default horizontal compact capsule height in DIP.
pub const ISLAND_COMPACT_H_DIP: f32 = 34.0;
/// Minimum horizontal compact capsule width when menubar center space is tight.
pub const ISLAND_COMPACT_MIN_W_DIP: f32 = 124.0;
/// Maximum elastic horizontal compact capsule width in DIP before overflow pagination activates.
pub const ISLAND_COMPACT_MAX_W_DIP: f32 = 480.0;
/// Default vertical compact capsule width in DIP (`38..=42`).
pub const ISLAND_VERTICAL_W_DIP: f32 = 40.0;
/// Default vertical compact capsule height in DIP (`140..=196`).
pub const ISLAND_VERTICAL_H_DIP: f32 = 168.0;
/// Default expanded interactive card width in DIP.
pub const ISLAND_EXPANDED_W_DIP: f32 = 356.0;
/// Default expanded interactive card height in DIP (includes bottom pagination dots).
pub const ISLAND_EXPANDED_H_DIP: f32 = 200.0;
/// Default standalone detached floating full-card width in DIP (matches v2 Expanded card).
pub const ISLAND_DETACHED_W_DIP: f32 = 460.0;
/// Default standalone detached floating full-card height in DIP (matches v2 Expanded card).
pub const ISLAND_DETACHED_H_DIP: f32 = 268.0;
/// Gap (DIP) between the primary island capsule/card and the external IM unread side-wing capsule.
pub const ISLAND_IM_WING_GAP_DIP: f32 = 6.0;
/// Width (DIP) of the vertical IM unread side-wing capsule when the main island is Expanded.
pub const ISLAND_IM_WING_EXPANDED_W_DIP: f32 = 32.0;
/// Rotation interval (seconds) for cycling overflowing compact resident bar pages.
pub const ISLAND_RESIDENT_ROTATE_SECS: f32 = 8.0;

/// Visual & interaction lifecycle phase of NanoIsland.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandPhase {
    HiddenEdge,
    #[default]
    Compact,
    Expanded,
    DraggingDetach,
    BridgingMerge,
}

/// Silhouette shape of NanoIsland: floating rounded capsule vs flush screen-edge notch with
/// concave outer ears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandShapeStyle {
    #[default]
    Capsule,
    EdgeNotch,
}

impl IslandShapeStyle {
    #[inline]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            1 => Self::EdgeNotch,
            _ => Self::Capsule,
        }
    }

    #[inline]
    pub const fn is_edge_notch(self) -> bool {
        matches!(self, Self::EdgeNotch)
    }
}

/// Optical material theme for NanoIsland surfaces (SSOT in `nano-config`).
pub use nano_config::IslandStyleMode;

/// Appearance polarity override for NanoIsland surfaces (System / Light / Dark).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

impl IslandColorScheme {
    #[inline]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            1 => Self::Light,
            2 => Self::Dark,
            _ => Self::System,
        }
    }

    #[inline]
    pub const fn resolve_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

/// Screen edge & menubar placement mode for NanoIsland.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandDockMode {
    #[default]
    TopMenubarFusion,
    TopFloating,
    LeftVertical,
    RightVertical,
    BottomEdge,
}

impl IslandDockMode {
    #[inline]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            2 => Self::LeftVertical,
            3 => Self::RightVertical,
            4 => Self::BottomEdge,
            _ => Self::TopMenubarFusion,
        }
    }

    #[inline]
    pub const fn is_vertical(&self) -> bool {
        matches!(self, Self::LeftVertical | Self::RightVertical)
    }

    /// Returns the `LiquidBridgeSpec::with_notch_edge` edge code (`1`=Top, `2`=Bottom,
    /// `3`=Left, `4`=Right).
    #[inline]
    pub const fn notch_edge_code(self) -> u8 {
        match self {
            Self::TopMenubarFusion | Self::TopFloating => 1,
            Self::BottomEdge => 2,
            Self::LeftVertical => 3,
            Self::RightVertical => 4,
        }
    }
}

/// Horizontal alignment along top/bottom screen edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandAlign {
    #[default]
    Center,
    Left,
    Right,
}

impl IslandAlign {
    #[inline]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            1 => Self::Left,
            2 => Self::Right,
            _ => Self::Center,
        }
    }
}

/// Pointer trigger policy for expanding the compact capsule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandExpandTrigger {
    #[default]
    Hover,
    ClickOnly,
}

impl IslandExpandTrigger {
    #[inline]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            1 => Self::ClickOnly,
            _ => Self::Hover,
        }
    }
}

/// Category of transient system HUD alert rendered inside NanoIsland.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IslandHudKind {
    Volume,
    Brightness,
    BluetoothBattery,
    DriveInserted,
    ScreenshotSaved,
    ToastAlert,
}

/// Live media session & synced `.lrc` lyric state.
#[derive(Clone, Debug)]
pub struct IslandMediaActivity {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyric_line: String,
    pub lyric_prev_line: String,
    pub lyric_next_line: String,
    pub lyric_prev_lines: Vec<String>,
    pub lyric_next_lines: Vec<String>,
    pub lyric_loading: bool,
    pub lyric_error: Option<String>,
    pub lyric_has_synced: bool,
    pub progress_01: f32,
    pub elapsed_secs: u32,
    pub duration_secs: u32,
    pub thumbnail: Option<rune::Pixels>,
    pub audio_levels: [f32; 4],
    pub volume_01: f32,
    pub muted: bool,
    pub source_label: String,
}

impl Default for IslandMediaActivity {
    fn default() -> Self {
        Self {
            playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            lyric_line: String::new(),
            lyric_prev_line: String::new(),
            lyric_next_line: String::new(),
            lyric_prev_lines: Vec::new(),
            lyric_next_lines: Vec::new(),
            lyric_loading: false,
            lyric_error: None,
            lyric_has_synced: false,
            progress_01: 0.0,
            elapsed_secs: 0,
            duration_secs: 0,
            thumbnail: None,
            audio_levels: [0.0; 4],
            volume_01: 0.7,
            muted: false,
            source_label: String::new(),
        }
    }
}

/// Live network throughput telemetry in KiB/s.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IslandNetworkActivity {
    pub down_kbps: f32,
    pub up_kbps: f32,
}

/// Transient system HUD notification (volume, brightness, bluetooth battery, drive, NanoShot).
#[derive(Clone, Debug, PartialEq)]
pub struct IslandSystemHudActivity {
    pub kind: IslandHudKind,
    pub title: String,
    pub detail: String,
    pub level_01: Option<f32>,
    pub expires_in_secs: f32,
}

/// Mounted `shell-widget-ir` plugin card available inside NanoIsland.
#[derive(Clone, Debug)]
pub struct IslandPluginCard {
    pub widget_id: String,
    pub title: String,
    pub summary: String,
    pub accent_rgb: [u8; 3],
    pub tree_compact: Option<WidgetTree>,
    pub tree_expanded: Option<WidgetTree>,
    pub tree_vertical: Option<WidgetTree>,
    pub tree_detached: Option<WidgetTree>,
}

/// Gesture lifecycle phase forwarded from declarative Rune `.on_drag` handlers to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IslandDragPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// Autonomous spring choreography driving animated Liquid Bridge detach or merge-back handoffs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IslandBridgeAutoAnim {
    /// Expands and glides the newly detached card out of `start_rect_dip` (nested inside the main
    /// capsule) through the `0..64..80 DIP` liquid neck break zone to `target_rect_dip`.
    Detaching {
        start_rect_dip: [f32; 4],
        target_rect_dip: [f32; 4],
    },
    /// Pulls and shrinks a released card smoothly from `start_rect_dip` into `target_rect_dip`
    /// (nested inside the main capsule) before finalizing merge-back.
    Merging {
        start_rect_dip: [f32; 4],
        target_rect_dip: [f32; 4],
    },
}

/// Active detach/merge drag telemetry driving the GPU liquid metaball bridge.
#[derive(Clone, Debug)]
pub struct IslandBridgeDragState {
    pub widget_id: String,
    pub detached_rect_dip: [f32; 4],
    pub main_rect_dip: Option<[f32; 4]>,
    pub gap_dip: f32,
    pub bridge_t: f32,
    pub spring: Spring2D,
    /// Unit-progress spring (`0.0 -> 1.0`) driving smooth card size morphing during autonomous
    /// detach expansion and merge-back absorption.
    pub morph_spring: Spring1D,
    pub auto_anim: Option<IslandBridgeAutoAnim>,
    /// Guards `callbacks.on_detach_module` so it fires at most once during animated detach handoff.
    pub detach_dispatched: bool,
    /// Remaining safety timeout (seconds) holding the separated pill on the main canvas until
    /// `complete_detached_handoff` confirms the detached HWND has painted its first frame.
    pub handoff_hold_secs: Option<f32>,
}

/// Outcome returned by [`IslandBridgeDragState::step_auto_anim`].
#[derive(Clone, Debug, Default)]
pub(crate) struct BridgeAutoAnimStep {
    pub needs_frame: bool,
    pub structure_changed: bool,
    pub enter_detach_phase: bool,
    pub dispatch_detach: Option<(String, [f32; 2])>,
    pub auto_finish: bool,
}

impl IslandBridgeDragState {
    /// Returns the spring-smoothed detached card `[x, y, w, h]` in canvas-local DIPs.
    ///
    /// During manual dragging (`auto_anim.is_none()`), `spring` tracks top-left `(x, y)` 1:1 with
    /// full card size. During autonomous detach/merge, `spring` tracks card center `(cx, cy)` while
    /// `morph_spring` smoothly interpolates `(w, h)` between nested capsule and full card sizes.
    #[inline]
    pub fn rendered_detached_rect_dip(&self) -> [f32; 4] {
        match self.auto_anim {
            Some(
                IslandBridgeAutoAnim::Detaching {
                    start_rect_dip,
                    target_rect_dip,
                }
                | IslandBridgeAutoAnim::Merging {
                    start_rect_dip,
                    target_rect_dip,
                },
            ) => {
                let t = self.morph_spring.value().clamp(0.0, 1.0);
                let w = (start_rect_dip[2] + (target_rect_dip[2] - start_rect_dip[2]) * t).max(1.0);
                let h = (start_rect_dip[3] + (target_rect_dip[3] - start_rect_dip[3]) * t).max(1.0);
                let cx = self.spring.x.value();
                let cy = self.spring.y.value();
                [cx - w * 0.5, cy - h * 0.5, w, h]
            }
            None => [
                self.spring.x.value(),
                self.spring.y.value(),
                self.detached_rect_dip[2],
                self.detached_rect_dip[3],
            ],
        }
    }

    /// Computes `(content_opacity, content_scale)` for smooth non-reflowing card content
    /// transitions during detach expansion and merge-back absorption.
    #[inline]
    pub fn content_opacity_and_scale(&self, base_opacity: f32, reduce_motion: bool) -> (f32, f32) {
        if reduce_motion {
            return (base_opacity, 1.0);
        }
        let dr = self.rendered_detached_rect_dip();
        match self.auto_anim {
            Some(IslandBridgeAutoAnim::Detaching {
                target_rect_dip, ..
            }) => {
                let t = self.morph_spring.value().clamp(0.0, 1.0);
                let fade = ((t - 0.14) / 0.44).clamp(0.0, 1.0);
                let smooth_fade = fade * fade * (3.0 - 2.0 * fade);
                let sx = dr[2] / target_rect_dip[2].max(1.0);
                let sy = dr[3] / target_rect_dip[3].max(1.0);
                (base_opacity * smooth_fade, sx.min(sy).clamp(0.32, 1.0))
            }
            Some(IslandBridgeAutoAnim::Merging { start_rect_dip, .. }) => {
                let t = self.morph_spring.value().clamp(0.0, 1.0);
                let out = ((t - 0.28) / 0.52).clamp(0.0, 1.0);
                let smooth_out = out * out * (3.0 - 2.0 * out);
                let sx = dr[2] / start_rect_dip[2].max(1.0);
                let sy = dr[3] / start_rect_dip[3].max(1.0);
                (
                    base_opacity * (1.0 - smooth_out),
                    sx.min(sy).clamp(0.32, 1.0),
                )
            }
            None => (base_opacity, 1.0),
        }
    }

    /// Returns `true` when any position or size morph spring is still actively animating.
    #[inline]
    pub fn is_animating(&self) -> bool {
        self.spring.x.is_animating()
            || self.spring.y.is_animating()
            || self.morph_spring.is_animating()
    }

    /// Advances autonomous detach/merge position & size springs by `dt`.
    pub(crate) fn step_auto_anim(
        &mut self,
        main_rect: [f32; 4],
        phase: IslandPhase,
        dt: f32,
        rm: bool,
    ) -> BridgeAutoAnimStep {
        let mut out = BridgeAutoAnimStep::default();
        if self.spring.x.is_animating() || self.spring.y.is_animating() {
            self.spring.x.step_with_motion(dt, rm);
            self.spring.y.step_with_motion(dt, rm);
            out.structure_changed = true;
        }
        if self.morph_spring.is_animating() {
            self.morph_spring.step_with_motion(dt, rm);
            out.structure_changed = true;
        }
        let still = self.is_animating();
        out.needs_frame = still;

        if let Some(auto_kind) = self.auto_anim {
            let rendered = self.rendered_detached_rect_dip();
            let live_gap = rect_edge_gap_dip_f32(main_rect, rendered);
            self.gap_dip = live_gap;
            match auto_kind {
                IslandBridgeAutoAnim::Detaching {
                    target_rect_dip, ..
                } => {
                    let keep = if phase == IslandPhase::BridgingMerge {
                        live_gap <= ISLAND_BRIDGE_RELEASE_GAP_DIP
                    } else {
                        live_gap <= ISLAND_BRIDGE_ACTIVATE_GAP_DIP
                    };
                    self.bridge_t = if keep {
                        ((ISLAND_BRIDGE_RELEASE_GAP_DIP - live_gap) / ISLAND_BRIDGE_RELEASE_GAP_DIP)
                            .clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    if !keep && phase != IslandPhase::DraggingDetach {
                        out.enter_detach_phase = true;
                    }
                    let target_cx = target_rect_dip[0] + target_rect_dip[2] * 0.5;
                    let target_cy = target_rect_dip[1] + target_rect_dip[3] * 0.5;
                    let dist = (self.spring.x.value() - target_cx)
                        .hypot(self.spring.y.value() - target_cy);
                    if !still || (dist <= 1.25 && self.morph_spring.value() >= 0.96) {
                        let target_xy = [target_rect_dip[0], target_rect_dip[1]];
                        self.spring.snap(target_xy);
                        self.morph_spring.snap(1.0);
                        self.detached_rect_dip = target_rect_dip;
                        self.gap_dip = ISLAND_BRIDGE_RELEASE_GAP_DIP + 16.0;
                        self.bridge_t = 0.0;
                        self.auto_anim = None;
                        self.handoff_hold_secs = Some(ISLAND_DETACH_HANDOFF_TIMEOUT_SECS);
                        if !self.detach_dispatched {
                            self.detach_dispatched = true;
                            out.dispatch_detach = Some((self.widget_id.clone(), target_xy));
                        }
                        out.enter_detach_phase = true;
                        out.needs_frame = false;
                        out.structure_changed = true;
                    }
                }
                IslandBridgeAutoAnim::Merging {
                    target_rect_dip, ..
                } => {
                    self.bridge_t = ((ISLAND_BRIDGE_RELEASE_GAP_DIP - live_gap)
                        / ISLAND_BRIDGE_RELEASE_GAP_DIP)
                        .clamp(0.0, 1.0);
                    let target_cx = target_rect_dip[0] + target_rect_dip[2] * 0.5;
                    let target_cy = target_rect_dip[1] + target_rect_dip[3] * 0.5;
                    let dist = (self.spring.x.value() - target_cx)
                        .hypot(self.spring.y.value() - target_cy);
                    if !still || (dist <= 2.0 && self.morph_spring.value() >= 0.94) {
                        out.auto_finish = true;
                    }
                }
            }
        }
        out
    }

    /// Returns `true` while holding the separated pill after `on_detach_module` was dispatched,
    /// waiting for the detached HWND first-frame handoff or safety timeout.
    #[inline]
    pub fn is_awaiting_handoff(&self) -> bool {
        self.detach_dispatched && self.handoff_hold_secs.is_some()
    }
}

pub type IslandSimpleCallback = Arc<dyn Fn() + Send + Sync>;
pub type IslandWidgetActionCallback = Arc<dyn Fn(CallbackToken) + Send + Sync>;
pub type IslandDetachCallback = Arc<dyn Fn(String, [f32; 2]) + Send + Sync>;
pub type IslandStringCallback = Arc<dyn Fn(String) + Send + Sync>;
pub type IslandPointCallback = Arc<dyn Fn([f32; 2]) + Send + Sync>;
pub type IslandMainDragCallback = Arc<dyn Fn(IslandDragPhase, [f32; 2]) + Send + Sync>;
pub type IslandHitRectsCallback = Arc<dyn Fn(Vec<[f32; 4]>) + Send + Sync>;
pub type IslandPhaseCallback = Arc<dyn Fn(IslandPhase) + Send + Sync>;
pub type IslandHubActionCallback = Arc<dyn Fn(shell_island_core::IslandAction) + Send + Sync>;

/// Host callback bindings invoked by declarative NanoIsland interactions.
#[derive(Clone, Default)]
pub struct IslandCallbacks {
    pub on_media_prev: Option<IslandSimpleCallback>,
    pub on_media_play_pause: Option<IslandSimpleCallback>,
    pub on_media_next: Option<IslandSimpleCallback>,
    pub on_widget_action: Option<IslandWidgetActionCallback>,
    pub on_request_detach_module: Option<IslandStringCallback>,
    pub on_detach_module: Option<IslandDetachCallback>,
    pub on_merge_module: Option<IslandStringCallback>,
    pub on_drag_main_island: Option<IslandPointCallback>,
    pub on_drag_main_island_phase: Option<IslandMainDragCallback>,
    pub on_open_settings: Option<IslandSimpleCallback>,
    pub on_open_module_config: Option<IslandStringCallback>,
    pub on_open_workshop: Option<IslandSimpleCallback>,
    pub on_recall_all_detached: Option<IslandSimpleCallback>,
    pub on_hit_rects_changed: Option<IslandHitRectsCallback>,
    pub on_phase_changed: Option<IslandPhaseCallback>,
    pub on_hub_action: Option<IslandHubActionCallback>,
}

impl fmt::Debug for IslandCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IslandCallbacks")
            .field("on_media_prev", &self.on_media_prev.is_some())
            .field("on_media_play_pause", &self.on_media_play_pause.is_some())
            .field("on_media_next", &self.on_media_next.is_some())
            .field("on_widget_action", &self.on_widget_action.is_some())
            .field("on_request_detach_module", &self.on_request_detach_module.is_some())
            .field("on_detach_module", &self.on_detach_module.is_some())
            .field("on_merge_module", &self.on_merge_module.is_some())
            .field("on_drag_main_island", &self.on_drag_main_island.is_some())
            .field("on_drag_main_island_phase", &self.on_drag_main_island_phase.is_some())
            .field("on_open_settings", &self.on_open_settings.is_some())
            .field("on_open_module_config", &self.on_open_module_config.is_some())
            .field("on_open_workshop", &self.on_open_workshop.is_some())
            .field("on_recall_all_detached", &self.on_recall_all_detached.is_some())
            .field("on_hit_rects_changed", &self.on_hit_rects_changed.is_some())
            .field("on_phase_changed", &self.on_phase_changed.is_some())
            .field("on_hub_action", &self.on_hub_action.is_some())
            .finish()
    }
}

/// Pure-Rust mirror of `NanoIslandPreferences` visual & interaction settings (zero Win32 deps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NanoIslandConfig {
    pub shape_style: IslandShapeStyle,
    pub style_mode: IslandStyleMode,
    pub color_scheme: IslandColorScheme,
    pub dock_mode: IslandDockMode,
    pub horizontal_align: IslandAlign,
    pub scale_percent: u32,
    pub expand_trigger: IslandExpandTrigger,
    pub hover_expand_delay_ms: u32,
    pub wheel_switch_enabled: bool,
    pub display_mode: nano_config::IslandDisplayMode,
    pub auto_hide: bool,
    pub auto_hide_delay_secs: u32,
    pub hide_in_fullscreen: bool,
    pub hide_when_maximized: bool,
    pub enable_liquid_bridge: bool,
    pub show_media_lyrics: bool,
    pub show_network_speed: bool,
    pub show_system_hud: bool,
    pub media_source_mode: u32,
    pub media_lyric_font_size: u32,
    pub media_lyric_offset_ms: i32,
    pub media_online_lyrics: bool,
}

impl NanoIslandConfig {
    /// Projects persisted [`nano_config::NanoIslandPreferences`] into pure-UI [`NanoIslandConfig`].
    pub fn from_preferences(prefs: &nano_config::NanoIslandPreferences) -> Self {
        Self {
            shape_style: IslandShapeStyle::from_pref(prefs.shape_style),
            style_mode: IslandStyleMode::from_pref(prefs.style_mode),
            color_scheme: IslandColorScheme::from_pref(prefs.color_scheme),
            dock_mode: IslandDockMode::from_pref(prefs.dock_mode),
            horizontal_align: IslandAlign::from_pref(prefs.horizontal_align),
            scale_percent: 100,
            expand_trigger: IslandExpandTrigger::from_pref(prefs.expand_trigger),
            hover_expand_delay_ms: prefs.hover_expand_delay_ms.clamp(100, 800),
            wheel_switch_enabled: prefs.wheel_switch_enabled,
            display_mode: prefs.display_mode(),
            auto_hide: prefs.auto_hide,
            auto_hide_delay_secs: prefs.auto_hide_delay_secs.clamp(2, 30),
            hide_in_fullscreen: prefs.hide_in_fullscreen,
            hide_when_maximized: prefs.hide_when_maximized,
            enable_liquid_bridge: prefs.enable_liquid_bridge,
            show_media_lyrics: prefs.show_media_lyrics,
            show_network_speed: prefs.show_network_speed,
            show_system_hud: prefs.show_system_hud,
            media_source_mode: prefs.media_source_mode.min(6),
            media_lyric_font_size: prefs.media_lyric_font_size.clamp(10, 18),
            media_lyric_offset_ms: prefs.media_lyric_offset_ms.clamp(-5000, 5000),
            media_online_lyrics: prefs.media_online_lyrics,
        }
    }
}

impl Default for NanoIslandConfig {
    fn default() -> Self {
        Self {
            shape_style: IslandShapeStyle::EdgeNotch,
            style_mode: IslandStyleMode::Classic,
            color_scheme: IslandColorScheme::Dark,
            dock_mode: IslandDockMode::TopMenubarFusion,
            horizontal_align: IslandAlign::Center,
            scale_percent: 100,
            expand_trigger: IslandExpandTrigger::Hover,
            hover_expand_delay_ms: 220,
            wheel_switch_enabled: false,
            display_mode: nano_config::IslandDisplayMode::HideInFullscreen,
            auto_hide: false,
            auto_hide_delay_secs: 5,
            hide_in_fullscreen: true,
            hide_when_maximized: false,
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
            media_source_mode: 0,
            media_lyric_font_size: 12,
            media_lyric_offset_ms: 0,
            media_online_lyrics: true,
        }
    }
}

/// NanoIsland v2/v3 modular page switches, resident bar ordering, and privacy/OLED toggles.
/// Kept separate from [`NanoIslandConfig`] so existing callers stay source-compatible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NanoIslandV2Config {
    pub enable_calendar: bool,
    pub enable_todos: bool,
    pub enable_health: bool,
    pub enable_shelf: bool,
    pub enable_clipboard: bool,
    pub enable_mail: bool,
    pub enable_ai_quota: bool,
    pub enable_ai_agents: bool,
    pub enable_performance: bool,
    pub enable_devices: bool,
    pub enable_network: bool,
    pub enable_messages: bool,
    pub enable_privacy: bool,
    /// Legacy combined switches retained for migration compatibility.
    pub enable_shelf_clip: bool,
    pub enable_daily: bool,
    pub enable_ai: bool,
    pub oled_pixel_shift: bool,
    pub exclude_from_capture: bool,
    pub show_resident_pet: bool,
    pub show_resident_clock: bool,
    pub show_resident_lunar: bool,
    pub show_resident_weather: bool,
    pub show_resident_music_wave: bool,
    pub resident_lyric_takeover: bool,
    pub show_resident_ai: bool,
    pub show_resident_focus: bool,
    pub show_resident_performance: bool,
    pub show_resident_bluetooth: bool,
    pub show_resident_live_activity: bool,
    pub resident_overflow_rotate: bool,
    pub show_im_side_wing: bool,
    pub page_order: Vec<String>,
    pub resident_order: Vec<shell_island_core::IslandResidentKind>,
}

impl NanoIslandV2Config {
    /// Projects persisted [`nano_config::NanoIslandPreferences`] modular switches, ordering, and
    /// display protection flags into pure-UI [`NanoIslandV2Config`].
    pub fn from_preferences(prefs: &nano_config::NanoIslandPreferences) -> Self {
        let page_order = shell_island_core::expand_legacy_page_order(&prefs.page_order);
        let mut resident_order: Vec<shell_island_core::IslandResidentKind> = prefs
            .resident_order
            .iter()
            .filter_map(|key| shell_island_core::IslandResidentKind::from_key(key))
            .collect();
        if resident_order.is_empty() {
            resident_order = shell_island_core::DEFAULT_RESIDENT_ORDER.to_vec();
        } else if prefs.show_resident_pet
            && resident_order.len() + 1 == shell_island_core::DEFAULT_RESIDENT_ORDER.len()
            && !resident_order.contains(&shell_island_core::IslandResidentKind::Pet)
        {
            resident_order.insert(0, shell_island_core::IslandResidentKind::Pet);
        }
        let enable_shelf_clip = prefs.enable_shelf || prefs.enable_clipboard;
        let enable_daily = prefs.enable_calendar || prefs.enable_todos || prefs.enable_health;
        let enable_ai = prefs.enable_ai_quota || prefs.enable_ai_agents;
        Self {
            enable_calendar: prefs.enable_calendar,
            enable_todos: prefs.enable_todos,
            enable_health: prefs.enable_health,
            enable_shelf: prefs.enable_shelf,
            enable_clipboard: prefs.enable_clipboard,
            enable_mail: prefs.enable_mail,
            enable_ai_quota: prefs.enable_ai_quota,
            enable_ai_agents: prefs.enable_ai_agents,
            enable_performance: prefs.enable_performance,
            enable_devices: prefs.enable_devices,
            enable_network: prefs.enable_network,
            enable_messages: prefs.enable_messages,
            enable_privacy: prefs.enable_privacy,
            enable_shelf_clip,
            enable_daily,
            enable_ai,
            oled_pixel_shift: prefs.oled_pixel_shift,
            exclude_from_capture: prefs.exclude_from_capture,
            show_resident_pet: prefs.show_resident_pet,
            show_resident_clock: prefs.show_resident_clock,
            show_resident_lunar: prefs.show_resident_lunar,
            show_resident_weather: prefs.show_resident_weather,
            show_resident_music_wave: prefs.show_resident_music_wave,
            resident_lyric_takeover: prefs.resident_lyric_takeover,
            show_resident_ai: prefs.show_resident_ai,
            show_resident_focus: prefs.show_resident_focus,
            show_resident_performance: prefs.show_resident_performance,
            show_resident_bluetooth: prefs.show_resident_bluetooth,
            show_resident_live_activity: prefs.show_resident_live_activity,
            resident_overflow_rotate: prefs.resident_overflow_rotate,
            show_im_side_wing: prefs.show_im_side_wing,
            page_order,
            resident_order,
        }
    }
}

impl Default for NanoIslandV2Config {
    fn default() -> Self {
        Self {
            enable_calendar: false,
            enable_todos: false,
            enable_health: false,
            enable_shelf: false,
            enable_clipboard: false,
            enable_mail: false,
            enable_ai_quota: false,
            enable_ai_agents: false,
            enable_performance: false,
            enable_devices: false,
            enable_network: false,
            enable_messages: false,
            enable_privacy: false,
            enable_shelf_clip: false,
            enable_daily: false,
            enable_ai: false,
            oled_pixel_shift: false,
            exclude_from_capture: false,
            show_resident_pet: true,
            show_resident_clock: true,
            show_resident_lunar: false,
            show_resident_weather: true,
            show_resident_music_wave: true,
            resident_lyric_takeover: false,
            show_resident_ai: true,
            show_resident_focus: true,
            show_resident_performance: true,
            show_resident_bluetooth: true,
            show_resident_live_activity: true,
            resident_overflow_rotate: true,
            show_im_side_wing: true,
            page_order: shell_island_core::DEFAULT_PAGE_ORDER
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            resident_order: shell_island_core::DEFAULT_RESIDENT_ORDER.to_vec(),
        }
    }
}

impl NanoIslandV2Config {
    /// Returns a preset with all 14 modular v3 pages enabled (used by runtime defaults & studio).
    pub fn all_enabled() -> Self {
        Self {
            enable_calendar: true,
            enable_todos: true,
            enable_health: true,
            enable_shelf: true,
            enable_clipboard: true,
            enable_mail: true,
            enable_ai_quota: true,
            enable_ai_agents: true,
            enable_performance: true,
            enable_devices: true,
            enable_network: true,
            enable_messages: true,
            enable_privacy: true,
            enable_shelf_clip: true,
            enable_daily: true,
            enable_ai: true,
            ..Self::default()
        }
    }
}

/// Deterministic advance outcome returned by [`super::state::NanoIslandState::step`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IslandStepResult {
    pub needs_frame: bool,
    pub next_wake_secs: Option<f32>,
    pub structure_changed: bool,
}

/// Formats seconds as `mm:ss` for media progress readouts.
#[inline]
pub fn format_media_time(secs: u32) -> String {
    let m = secs / 60;
    let s = secs % 60;
    format!("{m:02}:{s:02}")
}

/// Formats throughput in KiB/s into a compact tabular string (`420 KB/s` or `12.4 MB/s`).
#[inline]
pub fn format_network_rate(kbps: f32) -> String {
    let val = if kbps.is_finite() { kbps.max(0.0) } else { 0.0 };
    if val >= 1024.0 {
        format!("{:.1} MB/s", val / 1024.0)
    } else {
        format!("{:.0} KB/s", val)
    }
}

/// Computes the Euclidean edge-to-edge gap (DIP) between two `[x, y, w, h]` rectangles.
#[inline]
pub fn rect_edge_gap_dip_f32(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dx = if a[0] + a[2] < b[0] {
        b[0] - (a[0] + a[2])
    } else if b[0] + b[2] < a[0] {
        a[0] - (b[0] + b[2])
    } else {
        0.0
    };
    let dy = if a[1] + a[3] < b[1] {
        b[1] - (a[1] + a[3])
    } else if b[1] + b[3] < a[1] {
        a[1] - (b[1] + b[3])
    } else {
        0.0
    };
    dx.hypot(dy)
}

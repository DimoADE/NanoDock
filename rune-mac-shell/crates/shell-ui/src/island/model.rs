//! Pure data models, geometry constants, configuration mirror, and callback signatures for
//! NanoIsland (zero Win32 dependencies).

use std::fmt;
use std::sync::Arc;

use macos_kit::Spring2D;
use shell_widget_ir::{CallbackToken, WidgetTree};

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
/// Default vertical compact capsule width in DIP (`38..=42`).
pub const ISLAND_VERTICAL_W_DIP: f32 = 40.0;
/// Default vertical compact capsule height in DIP (`140..=196`).
pub const ISLAND_VERTICAL_H_DIP: f32 = 168.0;
/// Default expanded interactive card width in DIP.
pub const ISLAND_EXPANDED_W_DIP: f32 = 356.0;
/// Default expanded interactive card height in DIP.
pub const ISLAND_EXPANDED_H_DIP: f32 = 188.0;
/// Default standalone detached floating module width in DIP.
pub const ISLAND_DETACHED_W_DIP: f32 = 196.0;
/// Default standalone detached floating module height in DIP.
pub const ISLAND_DETACHED_H_DIP: f32 = 82.0;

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

/// Optical material theme for NanoIsland surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IslandStyleMode {
    #[default]
    LiquidGlass,
    ObsidianOled,
}

impl IslandStyleMode {
    #[inline]
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            1 => Self::ObsidianOled,
            _ => Self::LiquidGlass,
        }
    }

    #[inline]
    pub const fn is_obsidian(self) -> bool {
        matches!(self, Self::ObsidianOled)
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
            1 => Self::TopFloating,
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
#[derive(Clone, Debug, Default)]
pub struct IslandMediaActivity {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyric_line: String,
    pub progress_01: f32,
    pub elapsed_secs: u32,
    pub duration_secs: u32,
    pub thumbnail: Option<rune::Pixels>,
    pub audio_levels: [f32; 4],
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

/// Active detach/merge drag telemetry driving the GPU liquid metaball bridge.
#[derive(Clone, Debug)]
pub struct IslandBridgeDragState {
    pub widget_id: String,
    pub detached_rect_dip: [f32; 4],
    pub gap_dip: f32,
    pub bridge_t: f32,
    pub spring: Spring2D,
}

pub type IslandSimpleCallback = Arc<dyn Fn() + Send + Sync>;
pub type IslandWidgetActionCallback = Arc<dyn Fn(CallbackToken) + Send + Sync>;
pub type IslandDetachCallback = Arc<dyn Fn(String, [f32; 2]) + Send + Sync>;
pub type IslandStringCallback = Arc<dyn Fn(String) + Send + Sync>;
pub type IslandPointCallback = Arc<dyn Fn([f32; 2]) + Send + Sync>;
pub type IslandHitRectsCallback = Arc<dyn Fn(Vec<[f32; 4]>) + Send + Sync>;
pub type IslandPhaseCallback = Arc<dyn Fn(IslandPhase) + Send + Sync>;

/// Host callback bindings invoked by declarative NanoIsland interactions.
#[derive(Clone, Default)]
pub struct IslandCallbacks {
    pub on_media_prev: Option<IslandSimpleCallback>,
    pub on_media_play_pause: Option<IslandSimpleCallback>,
    pub on_media_next: Option<IslandSimpleCallback>,
    pub on_widget_action: Option<IslandWidgetActionCallback>,
    pub on_detach_module: Option<IslandDetachCallback>,
    pub on_merge_module: Option<IslandStringCallback>,
    pub on_drag_main_island: Option<IslandPointCallback>,
    pub on_open_settings: Option<IslandSimpleCallback>,
    pub on_open_workshop: Option<IslandSimpleCallback>,
    pub on_recall_all_detached: Option<IslandSimpleCallback>,
    pub on_hit_rects_changed: Option<IslandHitRectsCallback>,
    pub on_phase_changed: Option<IslandPhaseCallback>,
}

impl fmt::Debug for IslandCallbacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IslandCallbacks")
            .field("on_media_prev", &self.on_media_prev.is_some())
            .field("on_media_play_pause", &self.on_media_play_pause.is_some())
            .field("on_media_next", &self.on_media_next.is_some())
            .field("on_widget_action", &self.on_widget_action.is_some())
            .field("on_detach_module", &self.on_detach_module.is_some())
            .field("on_merge_module", &self.on_merge_module.is_some())
            .field("on_drag_main_island", &self.on_drag_main_island.is_some())
            .field("on_open_settings", &self.on_open_settings.is_some())
            .field("on_open_workshop", &self.on_open_workshop.is_some())
            .field("on_recall_all_detached", &self.on_recall_all_detached.is_some())
            .field("on_hit_rects_changed", &self.on_hit_rects_changed.is_some())
            .field("on_phase_changed", &self.on_phase_changed.is_some())
            .finish()
    }
}

/// Pure-Rust mirror of `NanoIslandPreferences` visual & interaction settings (zero Win32 deps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NanoIslandConfig {
    pub style_mode: IslandStyleMode,
    pub dock_mode: IslandDockMode,
    pub horizontal_align: IslandAlign,
    pub scale_percent: u32,
    pub expand_trigger: IslandExpandTrigger,
    pub hover_expand_delay_ms: u32,
    pub auto_hide: bool,
    pub auto_hide_delay_secs: u32,
    pub hide_in_fullscreen: bool,
    pub hide_when_maximized: bool,
    pub enable_liquid_bridge: bool,
    pub show_media_lyrics: bool,
    pub show_network_speed: bool,
    pub show_system_hud: bool,
}

impl Default for NanoIslandConfig {
    fn default() -> Self {
        Self {
            style_mode: IslandStyleMode::LiquidGlass,
            dock_mode: IslandDockMode::TopMenubarFusion,
            horizontal_align: IslandAlign::Center,
            scale_percent: 100,
            expand_trigger: IslandExpandTrigger::Hover,
            hover_expand_delay_ms: 220,
            auto_hide: false,
            auto_hide_delay_secs: 5,
            hide_in_fullscreen: true,
            hide_when_maximized: false,
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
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

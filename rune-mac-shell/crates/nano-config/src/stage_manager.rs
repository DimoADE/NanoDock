//! Pure-data Stage Manager configuration schema (`StageManagerConfig`, `StageAnimMode`,
//! `StageSpringPreset`) shared across Layer 0 (`nano-config`), Layer 1 (`shell-ui` Control Center),
//! and Layer 3 (`feat-stage-manager`).

use serde::{Deserialize, Serialize};

/// Expansion & 3D spatial transition mode for sidebar multi-window groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum StageAnimMode {
    /// macOS restrained 3D parallax micro-expansion (`expandOnHover = false`, default).
    #[default]
    Native,
    /// Horizontal linear strip fan-out (`expandOnHover = true`).
    Strip,
    /// Progressive 3D arc fan-out with stepped pitch/Y offsets (`arcAmp = 1.35`).
    Arc,
}

impl StageAnimMode {
    #[inline]
    #[must_use]
    pub const fn expand_on_hover(self) -> bool {
        !matches!(self, Self::Native)
    }

    #[inline]
    #[must_use]
    pub const fn flight_arc_amp(self) -> f32 {
        match self {
            Self::Arc => 1.35,
            Self::Native | Self::Strip => 1.0,
        }
    }

    #[inline]
    #[must_use]
    pub const fn step_x_dip(self) -> f32 {
        match self {
            Self::Native => 0.0,
            Self::Strip => 166.0,
            Self::Arc => 148.0,
        }
    }
}

/// 2nd-order damped spring physics preset driving Stage Manager hover, fan, and flight springs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum StageSpringPreset {
    /// Balanced macOS feel (`k = 400.0`, `zeta = 0.90`).
    #[default]
    Apple,
    /// Crisp underdamped bounce (`k = 480.0`, `zeta = 0.54`).
    Bouncy,
    /// Soft slightly overdamped glide (`k = 190.0`, `zeta = 1.04`).
    Smooth,
}

impl StageSpringPreset {
    /// Returns `(stiffness_k, damping_ratio_zeta)`.
    #[inline]
    #[must_use]
    pub const fn stiffness_and_zeta(self) -> (f32, f32) {
        match self {
            Self::Apple => (400.0, 0.90),
            Self::Bouncy => (480.0, 0.54),
            Self::Smooth => (190.0, 1.04),
        }
    }

    #[inline]
    #[must_use]
    pub const fn hover_params(self) -> (f32, f32) {
        self.stiffness_and_zeta()
    }

    #[inline]
    #[must_use]
    pub const fn fan_params(self) -> (f32, f32) {
        let (k, z) = self.stiffness_and_zeta();
        (k * 0.92, z)
    }

    #[inline]
    #[must_use]
    pub fn incoming_group_flight_params(self, card_index: usize) -> (f32, f32) {
        match self {
            Self::Apple => ((300.0 - (card_index as f32) * 14.0).max(180.0), 0.56),
            Self::Bouncy => ((380.0 - (card_index as f32) * 14.0).max(200.0), 0.44),
            Self::Smooth => ((190.0 * 0.82 - (card_index as f32) * 16.0).max(160.0), 1.04),
        }
    }

    #[inline]
    #[must_use]
    pub fn incoming_single_flight_params(self) -> (f32, f32) {
        match self {
            Self::Apple => (320.0, 0.54),
            Self::Bouncy => (400.0, 0.42),
            Self::Smooth => (160.0, 1.04),
        }
    }

    #[inline]
    #[must_use]
    pub fn outgoing_flight_params(self, card_index: usize) -> (f32, f32) {
        match self {
            Self::Apple => ((300.0 - (card_index as f32) * 14.0).max(180.0), 0.72),
            Self::Bouncy => ((340.0 - (card_index as f32) * 14.0).max(180.0), 0.56),
            Self::Smooth => ((190.0 * 0.78 - (card_index as f32) * 14.0).max(150.0), 1.04),
        }
    }
}

/// Persistent user configuration for Stage Manager (`%APPDATA%\rune-mac-shell\stage_manager.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageManagerConfig {
    pub enabled: bool,
    /// Shows the left/right 3D recent-apps sidebar strip when true.
    pub show_recent_apps_sidebar: bool,
    /// Clicking empty desktop wallpaper temporarily reveals desktop icons and hides active stage.
    pub click_wallpaper_to_reveal_desktop: bool,
    /// `true`: All windows of the same app automatically join the same group (All at Once).
    /// `false`: New windows open individually (One at a Time) unless explicitly combined.
    pub group_same_app_windows_together: bool,
    /// Forces every monitor's sidebar to dock on the left edge even on interior seams.
    pub force_left_on_all_monitors: bool,
    /// Sidebar group expansion & 3D transition style (`Native` / `Strip` / `Arc`).
    pub anim_mode: StageAnimMode,
    /// 2nd-order damped spring physics preset (`Apple` / `Bouncy` / `Smooth`).
    pub spring_preset: StageSpringPreset,
    /// Renders real window preview thumbnails on sidebar cards when `true`; when `false`,
    /// skips WGC thumbnail capture to minimize memory usage and shows frosted icon cards.
    pub show_thumbnails: bool,
    /// Keeps live WGC thumbnail streams running for visible sidebar windows when `true`;
    /// when `false`, freezes static snapshots after capture to save GPU/RAM.
    pub live_thumbnails: bool,
}

impl Default for StageManagerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            show_recent_apps_sidebar: true,
            click_wallpaper_to_reveal_desktop: true,
            group_same_app_windows_together: true,
            force_left_on_all_monitors: false,
            anim_mode: StageAnimMode::Native,
            spring_preset: StageSpringPreset::Apple,
            show_thumbnails: true,
            live_thumbnails: true,
        }
    }
}

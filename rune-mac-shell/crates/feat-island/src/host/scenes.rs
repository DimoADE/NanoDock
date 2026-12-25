//! Headless `--snap` scene contracts and canvas sizing for `--window nano-island`.
//!
//! Full 60-scene deterministic fixture table lives in `scenes_dev` and is compiled only under
//! `#[cfg(any(test, feature = "dev-tooling"))]`; release builds without `dev-tooling` export an
//! empty [`ISLAND_SCENES`] slice so offline fixture code is stripped from the final binary.

use crate::ui::NanoIslandState;

use super::bridge_api::IslandLaunchOptions;

pub type IslandSceneEntry = (&'static str, fn(&mut NanoIslandState));

pub const ISLAND_COMPACT_SCENE_SIZE_DIP: (f32, f32) = (640.0, 64.0);
pub const ISLAND_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (392.0, 224.0);
pub const ISLAND_V2_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (580.0, 286.0);
pub const ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP: (f32, f32) = (580.0, 360.0);
pub const ISLAND_VERTICAL_SCENE_SIZE_DIP: (f32, f32) = (76.0, 212.0);
pub const ISLAND_BRIDGE_SCENE_SIZE_DIP: (f32, f32) = (440.0, 200.0);

#[cfg(any(test, feature = "dev-tooling"))]
pub use super::scenes_dev::ISLAND_SCENES;

/// Empty headless scene slice when `dev-tooling` is disabled in Release builds.
#[cfg(not(any(test, feature = "dev-tooling")))]
pub const ISLAND_SCENES: &[IslandSceneEntry] = &[];

/// Resolves the headless canvas `(width_dip, height_dip)` for `--window nano-island --scene ...`.
#[must_use]
pub fn resolve_headless_island_size_dip(
    is_headless: bool,
    launch_opts: &IslandLaunchOptions,
) -> (f32, f32) {
    if is_headless {
        if let Some(explicit) = launch_opts.requested_size_dip {
            return explicit;
        }
        if !launch_opts.is_virtual_desktop
            && launch_opts.targeted_window.as_deref() == Some("nano-island")
            && let Some(scene_name) = launch_opts.targeted_scene.as_deref()
        {
            if scene_name.starts_with("v2-expanded-agent-alert-") {
                return ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("v2-expanded-")
                || (scene_name.starts_with("v3-") && !scene_name.starts_with("v3-compact-"))
            {
                return ISLAND_V2_EXPANDED_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("expanded-")
                || (scene_name.starts_with("notch-") && !scene_name.starts_with("notch-compact-"))
            {
                return ISLAND_EXPANDED_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("vertical-") {
                return ISLAND_VERTICAL_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("bridge-") {
                return ISLAND_BRIDGE_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("notch-compact-") {
                return (300.0, 64.0);
            }
            return ISLAND_COMPACT_SCENE_SIZE_DIP;
        }
    }
    ISLAND_COMPACT_SCENE_SIZE_DIP
}

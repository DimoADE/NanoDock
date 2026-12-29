//! Layer 3 NanoIsland host controller, decoupled [`IslandHostBridge`] & [`IslandAudioBackend`]
//! contracts, strongly-typed [`IslandHostHandle`], DirectComposition surface placement,
//! cross-window Liquid Bridge, revision-diff [`IslandModuleHub`], Named Pipe bridge server,
//! and headless `--snap` scenes.

pub mod audio_bridge;
pub mod bridge;
pub mod bridge_api;
pub mod bridge_server;
pub mod cli_activity;
pub mod config;
pub mod controller;
pub mod cursor_hit;
pub mod data_bridge;
pub mod detached_full_card;
pub mod detached_pool;
pub mod detached_surface;
pub mod ecosystem_bridge;
pub mod file_drop;
pub mod host_handle;
pub mod host_wire;
pub mod live_activity;
pub mod main_drag;
pub mod media_bridge;
pub mod module_hub;
pub mod module_hub_accounts;
pub mod module_hub_dispatch;
pub mod module_hub_media;
pub mod module_hub_snapshot;
pub mod network_probe;
pub mod page_summary;
pub mod perf_bridge;
pub mod placement;
pub mod placement_surface;
pub mod scenes;
#[cfg(any(test, feature = "dev-tooling"))]
mod scenes_dev;
mod shared_shelf_sync;

#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bridge;

pub use bridge_api::{
    CachedWeatherLookup, IslandAudioBackend, IslandAudioSessionSnapshot,
    IslandAudioVisualizerHandle, IslandAudioWatcherHandle, IslandBackdropCaptureHandle,
    IslandHostBridge, IslandLaunchOptions, IslandMediaSnapshot, IslandNetworkStatus,
    IslandOpticalLensProbe, IslandOverlayLayout, IslandPluginTreeSet, IslandPowerSample,
    MockIslandHostBridge, NoopIslandAudioBackend, NoopIslandOpticalLensProbe, extract_win32_hwnd,
    island_overlay_window_options, island_widget_instance_id,
};
pub use config::IslandEcologySnapshot;
pub use controller::NanoIslandController;
pub use data_bridge::{matches_im_app_entry, matches_im_app_text};
pub use host_handle::IslandHostHandle;
pub use host_wire::{build_island_app, build_island_window_spec, wire_callbacks_and_hooks};
pub use live_activity::LiveActivityBus;
pub use media_bridge::format_volume_hud_payload;
pub use module_hub::IslandModuleHub;
pub use scenes::{
    ISLAND_BRIDGE_SCENE_SIZE_DIP, ISLAND_COMPACT_SCENE_SIZE_DIP, ISLAND_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_SCENES, ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP, ISLAND_V2_EXPANDED_SCENE_SIZE_DIP,
    ISLAND_VERTICAL_SCENE_SIZE_DIP, IslandSceneEntry, resolve_headless_island_size_dip,
};

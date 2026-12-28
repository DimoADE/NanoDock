#![deny(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical feature crate for NanoIsland (`feat-island`).
//!
//! Provides the open-closed [`IslandPluginRegistry`], revision-diff zero-deep-copy
//! [`IslandSnapshotCache`], built-in [`nano_shell_api::IslandCardPlugin`] adapters for the five
//! decoupled island domain services (`AiHubService`, `DailyService`, `MailService`,
//! `SenseService`, `ShelfService`), Layer 2 [`IslandFeature`] microkernel integration, the
//! declarative Rune UI & Gallery workbench ([`ui`]), and the complete decoupled host runtime
//! ([`host`]).

pub mod feature;
pub mod host;
pub mod plugin_registry;
pub mod plugins;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    ISLAND_FEATURE_ID, ISLAND_SETTINGS_PAGE_GENERAL, ISLAND_VERB_FINISH_LIVE_ACTIVITY,
    ISLAND_VERB_INGEST_IM_NOTIFICATION, ISLAND_VERB_INGEST_IM_WINDOW_FLASH,
    ISLAND_VERB_OPEN_GALLERY, ISLAND_VERB_PUSH_LIVE_ACTIVITY, ISLAND_VERB_RECALL_DETACHED,
    ISLAND_VERB_ROUTE_PLUGIN_ACTION, ISLAND_VERB_SET_CARD_ENABLED, ISLAND_VERB_TOGGLE,
    IslandFeature, IslandHandledCommand,
};
pub use host::{
    CachedWeatherLookup, ISLAND_BRIDGE_SCENE_SIZE_DIP, ISLAND_COMPACT_SCENE_SIZE_DIP,
    ISLAND_EXPANDED_SCENE_SIZE_DIP, ISLAND_SCENES, ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP,
    ISLAND_V2_EXPANDED_SCENE_SIZE_DIP, ISLAND_VERTICAL_SCENE_SIZE_DIP, IslandAudioBackend,
    IslandAudioSessionSnapshot, IslandAudioVisualizerHandle, IslandAudioWatcherHandle,
    IslandBackdropCaptureHandle, IslandEcologySnapshot, IslandHostBridge, IslandHostHandle,
    IslandLaunchOptions,
    IslandMediaSnapshot, IslandModuleHub, IslandNetworkStatus, IslandOpticalLensProbe,
    IslandOverlayLayout, IslandPluginTreeSet, IslandPowerSample, IslandSceneEntry, LiveActivityBus,
    MockIslandHostBridge, NanoIslandController, NoopIslandAudioBackend,
    NoopIslandOpticalLensProbe, build_island_app, build_island_window_spec, extract_win32_hwnd,
    format_volume_hud_payload, island_overlay_window_options, island_widget_instance_id,
    matches_im_app_entry, matches_im_app_text, resolve_headless_island_size_dip,
    wire_callbacks_and_hooks,
};
pub use plugin_registry::{
    GalleryPluginEntry, IslandPluginRegistry, IslandPollSnapshot, IslandSnapshotCache,
    UNKNOWN_ISLAND_PLUGIN_ID,
};
pub use plugins::{
    AI_HUB_PLUGIN_ID, AI_HUB_PLUGIN_KEY, AiHubPlugin, BuiltinIslandPlugins, BuiltinIslandServices,
    DAILY_PLUGIN_ID, DAILY_PLUGIN_KEY, DailyPlugin, MAIL_PLUGIN_ID, MAIL_PLUGIN_KEY, MailPlugin,
    SENSE_PLUGIN_ID, SENSE_PLUGIN_KEY, SHELF_PLUGIN_ID, SHELF_PLUGIN_KEY, SensePlugin, ShelfPlugin,
    register_builtin_service_plugins,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use ui::populate_demo_island_hub;
pub use ui::{
    DetachedIslandState, IslandHudKind, IslandMediaActivity, IslandPhase, IslandSystemHudActivity,
    NanoIslandState, demo_island_hub_snapshot, register_gallery_island_ui,
};

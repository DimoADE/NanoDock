//! NanoIsland host window pool, Win32 DirectComposition lifecycle, cross-window Liquid Bridge
//! coordination, v2 modular service hub, live activity bus, zero-redundancy data bridge, and
//! headless `--snap` scene builders.

pub(crate) mod audio_bridge;
pub(crate) mod bridge;
pub(crate) mod bridge_server;
pub(crate) mod config;
pub(crate) mod controller;
pub(crate) mod cursor_hit;
pub(crate) mod data_bridge;
pub(crate) mod detached_full_card;
pub(crate) mod detached_pool;
pub(crate) mod ecosystem_bridge;
pub(crate) mod host;
pub(crate) mod live_activity;
pub(crate) mod module_hub;
pub(crate) mod module_hub_accounts;
pub(crate) mod module_hub_dispatch;
pub(crate) mod module_hub_media;
pub(crate) mod perf_bridge;
pub(crate) mod placement;
pub(crate) mod scenes;

#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod tests;

pub(crate) use controller::NanoIslandController;
pub(crate) use host::{
    build_island_app, build_island_window_spec, wire_island_callbacks_and_hooks,
};
#[allow(unused_imports)]
pub(crate) use live_activity::LiveActivityBus;
#[allow(unused_imports)]
pub(crate) use module_hub::IslandModuleHub;

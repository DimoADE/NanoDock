//! NanoIsland host window pool, Win32 DirectComposition lifecycle, cross-window Liquid Bridge
//! coordination, zero-redundancy data bridge, and headless `--snap` scene builders.

pub(crate) mod bridge;
pub(crate) mod config;
pub(crate) mod controller;
pub(crate) mod data_bridge;
pub(crate) mod detached_pool;
pub(crate) mod host;
pub(crate) mod scenes;

#[cfg(test)]
mod tests;

pub(crate) use controller::NanoIslandController;
pub(crate) use host::{
    build_island_app, build_island_window_spec, wire_island_callbacks_and_hooks,
};

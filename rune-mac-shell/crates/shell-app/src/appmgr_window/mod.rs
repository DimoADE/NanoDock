//! NanoAppManager lazy Rune host window (`"app_manager"`), backend inventory/action bridge,
//! on-demand UAC elevation routing, and NanoDock ecosystem integration.

mod actions;
mod controller;
mod enricher;
mod host;
mod operations;
mod projection;
mod scenes;

#[cfg(test)]
mod tests;

pub use host::window_spec;

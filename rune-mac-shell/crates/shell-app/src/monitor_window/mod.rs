//! Standalone NanoMonitor window host, tiered on-demand telemetry/Governor service,
//! pure view-model mapper, action dispatcher, live takeover controller, and `--snap` scenes.

pub(crate) mod actions;
pub(crate) mod authorization;
mod host;
mod inspection;
mod inspection_elevation;
mod inspection_task;
mod mapper;
mod scenes;
mod service;
pub(crate) mod takeover;

#[cfg(test)]
mod tests;

pub use host::window_spec;
pub(crate) use inspection_elevation::dispatch_helper as dispatch_inspection_helper;
#[allow(unused_imports)]
pub use service::MonitorService;
pub use takeover::start_live_takeover_and_auto_open;

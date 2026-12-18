//! Shared GPU vector chart primitives for `shell-ui` (NanoMonitor telemetry views and
//! desktop widgets).

pub mod bar;
pub mod gauge;
pub mod geometry;
pub mod ring;
pub mod sparkline;

#[cfg(test)]
mod tests;

pub use bar::render_bar_chart;
pub use gauge::{
    CoreBarItem, render_core_load_bars, render_linear_gauge, render_segmented_pressure_bar,
};
pub use geometry::{
    catmull_rom_subdivide, circle_arc_points, circle_fill_points, normalize_series, scale_alpha,
};
pub use ring::{ProgressRingParams, render_progress_ring};
pub use sparkline::{
    DualSparklineSpec, SparklineStyle, render_dual_sparkline, render_sparkline,
};

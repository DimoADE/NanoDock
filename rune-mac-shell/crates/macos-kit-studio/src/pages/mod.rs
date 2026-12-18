//! All 13 component gallery, Motion Lab, NanoFiles Specimen, NanoShot Specimen, and NanoMonitor pages in `macos-kit-studio`.

pub mod buttons;
pub mod containers;
pub mod foundations;
pub mod inputs;
pub mod motion_lab;
pub mod nanofiles;
pub mod nanomonitor;
pub mod nanoshot;
pub mod overlays;
pub mod overview;
pub mod progress;
pub mod sliders;
pub mod toggles;

mod render;

pub use render::render_page;

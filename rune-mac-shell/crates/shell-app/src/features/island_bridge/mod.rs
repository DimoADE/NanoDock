//! Thin Layer 4 adapter bridging [`crate::state::ShellRuntime`] and `os_services` to the
//! self-contained `feat-island` vertical feature crate (`IslandHostBridge`, `IslandAudioBackend`,
//! `IslandHostHandle`, `IslandFeature`, and NanoIsland Rune UI + Gallery hooks).
//!
//! Provides symmetric `#[cfg(feature = "feat-island")]` and
//! `#[cfg(not(feature = "feat-island"))]` entry points so disabling `feat-island` compiles cleanly
//! with 0 errors and 0 warnings.

#[cfg(feature = "feat-island")]
mod bridge;
#[cfg(not(feature = "feat-island"))]
mod disabled;
#[cfg(feature = "feat-island")]
mod dispatch;

#[cfg(feature = "feat-island")]
pub use bridge::ShellRuntimeIslandBridge;
#[cfg(not(feature = "feat-island"))]
pub use disabled::*;
#[cfg(feature = "feat-island")]
pub use dispatch::*;

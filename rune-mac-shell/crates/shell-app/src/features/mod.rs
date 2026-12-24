//! Thin host bridge adapters connecting Layer 3 vertical feature crates (`feat-archive`,
//! `feat-appmgr`, ...) to `ShellRuntime` and the Layer 2 `FeatureRegistry`.

#[cfg(feature = "feat-appmgr")]
pub mod appmgr_bridge;
pub mod archive_bridge;

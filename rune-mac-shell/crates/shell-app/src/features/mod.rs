//! Thin host bridge adapters connecting Layer 3 vertical feature crates (`feat-archive`,
//! `feat-appmgr`, `feat-capture`, `feat-sysmon`, `feat-search`, ...) to `ShellRuntime` and
//! the Layer 2 `FeatureRegistry`.

#[cfg(feature = "feat-appmgr")]
pub mod appmgr_bridge;
pub mod archive_bridge;
pub mod capture_bridge;
pub mod search_bridge;
pub mod sysmon_bridge;

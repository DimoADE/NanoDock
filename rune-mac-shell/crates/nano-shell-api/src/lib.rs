#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 2 pure microkernel extension contracts and [`FeatureRegistry`] for NanoDock.
//!
//! Contains zero Win32 dependencies and zero unsafe code. Defines the 6 core microkernel
//! extension traits ([`ShellFeature`], [`SettingsContributor`], [`SpotlightProvider`],
//! [`MenuBarClusterProvider`], [`MinimizeArbitrator`], [`IslandCardPlugin`]), strongly-typed
//! [`AppCommand`] dispatch contracts, and the thread-safe [`FeatureRegistry`].

pub mod command;
pub mod feature;
pub mod island;
pub mod menubar;
pub mod minimize;
pub mod registry;
pub mod settings;
pub mod spotlight;
pub mod telemetry;
pub mod tool_ipc;

#[cfg(test)]
mod tests;

pub use command::{
    AppCommand, CommandDispatchFn, CommandHandled, DisplayInfo, DisplayRect, DisplayTopology,
    FeatureError, FeatureId, FeatureInitCtx, FeatureRuntimeCtx, WindowFocusAction,
    WindowSurfaceKind,
};
pub use feature::ShellFeature;
pub use island::{
    IslandCardDescriptor, IslandCardPlugin, IslandCardPriority, IslandCardSnapshot, IslandError,
    IslandPluginAction, IslandRenderCtx, SharedShelfHub, SharedShelfItem, SharedShelfListener,
    SharedShelfOrigin, SharedShelfSnapshot, global_shared_shelf_hub,
};
pub use menubar::{MenuBarClusterProvider, MenuBarClusterSide, MenuBarPillEntry, MenuBarRenderCtx};
pub use minimize::{MinimizeArbitrator, MinimizeDecision, MinimizeSource};
pub use registry::FeatureRegistry;
pub use settings::{SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx};
pub use spotlight::{
    ChildDirSizeSummary, DirectorySearchCategory, DirectorySearchHit, DirectorySearchMatchSpan,
    DirectorySearchRequest, DirectorySearchScope, DirectorySearchService, DirectorySearchSort,
    SpotlightHit, SpotlightHitKind, SpotlightProvider, SpotlightQuery,
};
pub use telemetry::TelemetrySnapshot;
pub use tool_ipc::{
    NANODOCK_TOOLS_EXE_NAME, OUT_OF_PROCESS_TOOLS_ENV, OutOfProcessMode, OutOfProcessToolKind,
    TOOL_IPC_MAX_LINE_BYTES, ToolLaunchRequest,
};

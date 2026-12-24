//! Contract #1: [`ShellFeature`] lifecycle and command-handling microkernel extension trait.

use std::sync::Arc;

use nano_config::ShellSettings;

use crate::command::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx,
};

/// Top-level microkernel feature contract mounted into [`crate::FeatureRegistry`].
///
/// Features are initialized in registration order via [`crate::FeatureRegistry::init_all`] and
/// torn down in strict reverse registration order via [`crate::FeatureRegistry::shutdown_all`].
pub trait ShellFeature: Send + Sync {
    /// Stable unique identifier of this feature.
    fn id(&self) -> FeatureId;

    /// Initializes the feature once during shell startup.
    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        let _ = ctx;
        Ok(())
    }

    /// Handles a strongly-typed [`AppCommand`], returning [`CommandHandled::Handled`] to stop
    /// propagation or [`CommandHandled::Ignored`] to let downstream features inspect it.
    fn handle_command(&self, cmd: &AppCommand, ctx: &FeatureRuntimeCtx) -> CommandHandled {
        let _ = (cmd, ctx);
        CommandHandled::Ignored
    }

    /// Notifies the feature when persisted [`ShellSettings`] have been committed.
    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        let _ = settings;
    }

    /// Notifies the feature when monitor count, work area, or DPI scale changes.
    fn on_display_topology_changed(&self, topology: &DisplayTopology) {
        let _ = topology;
    }

    /// Releases resources and stops background workers during shell teardown.
    fn shutdown(&self) {}
}

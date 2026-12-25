//! Microkernel [`ShellBuildProfile`] (`Lite` / `Full` / `Custom`) and deterministic
//! [`ShellKernel`] lifecycle coordinator.

use std::sync::Arc;

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, DisplayTopology, FeatureError, FeatureInitCtx, FeatureRegistry, FeatureRuntimeCtx,
    ShellFeature,
};

use crate::command_bus::{AppCommandBus, AppCommandSender, CommandBusError, DrainReport};

/// Canonical count of optional Layer 3 vertical feature suites in the Full build.
pub const FULL_FEATURE_SUITE_COUNT: usize = 9;

/// Compile-time product distribution mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellBuildMode {
    /// Core desktop shell only (Dock + MenuBar + ControlCenter + NotificationCenter + Launchpad
    /// + Spotlight) with zero optional Layer 3 vertical feature crates compiled in.
    Lite,
    /// Complete suite with all 9 optional Layer 3 vertical feature crates compiled in.
    Full,
    /// Custom subset of optional Layer 3 vertical feature crates.
    Custom,
}

impl ShellBuildMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lite => "lite",
            Self::Full => "full",
            Self::Custom => "custom",
        }
    }
}

/// Compile-time manifest describing which optional vertical feature suites and dev-tooling
/// harnesses are linked into the active executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellBuildProfile {
    pub version: &'static str,
    pub dev_tooling: bool,
    pub enabled_features: Vec<&'static str>,
}

impl ShellBuildProfile {
    #[must_use]
    pub fn new(
        version: &'static str,
        dev_tooling: bool,
        enabled_features: Vec<&'static str>,
    ) -> Self {
        let mut deduped = Vec::with_capacity(enabled_features.len());
        for feature in enabled_features {
            if !deduped.contains(&feature) {
                deduped.push(feature);
            }
        }
        Self {
            version,
            dev_tooling,
            enabled_features: deduped,
        }
    }

    #[must_use]
    pub fn mode(&self) -> ShellBuildMode {
        if self.enabled_features.is_empty() {
            ShellBuildMode::Lite
        } else if self.enabled_features.len() >= FULL_FEATURE_SUITE_COUNT {
            ShellBuildMode::Full
        } else {
            ShellBuildMode::Custom
        }
    }

    #[must_use]
    pub fn is_lite(&self) -> bool {
        self.mode() == ShellBuildMode::Lite
    }

    #[must_use]
    pub fn is_full(&self) -> bool {
        self.mode() == ShellBuildMode::Full
    }

    #[must_use]
    pub fn has_feature(&self, name: &str) -> bool {
        self.enabled_features.contains(&name)
    }

    /// Formats a concise diagnostic summary line printed by `--version` / `--print-profile`.
    #[must_use]
    pub fn summary_line(&self) -> String {
        let feats = if self.enabled_features.is_empty() {
            "none".to_owned()
        } else {
            self.enabled_features.join(",")
        };
        format!(
            "NanoDock {} [mode={}, dev-tooling={}, features={}]",
            self.version,
            self.mode().as_str(),
            self.dev_tooling,
            feats
        )
    }
}

/// Pure Layer 2 microkernel kernel owning [`FeatureRegistry`], [`AppCommandBus`], and
/// [`ShellBuildProfile`].
pub struct ShellKernel {
    profile: ShellBuildProfile,
    registry: Arc<FeatureRegistry>,
    command_bus: AppCommandBus,
}

impl ShellKernel {
    #[must_use]
    pub fn new(profile: ShellBuildProfile) -> Self {
        Self {
            profile,
            registry: Arc::new(FeatureRegistry::new()),
            command_bus: AppCommandBus::new(),
        }
    }

    #[must_use]
    pub fn profile(&self) -> &ShellBuildProfile {
        &self.profile
    }

    #[must_use]
    pub fn registry(&self) -> &Arc<FeatureRegistry> {
        &self.registry
    }

    #[must_use]
    pub fn command_sender(&self) -> AppCommandSender {
        self.command_bus.sender()
    }

    pub fn register_feature(&self, feature: Arc<dyn ShellFeature>) -> Result<(), FeatureError> {
        self.registry.register_feature(feature)
    }

    pub fn init_all(
        &self,
        settings: Arc<ShellSettings>,
        locale: UiLocale,
        topology: Arc<DisplayTopology>,
    ) -> Result<(), FeatureError> {
        let ctx = FeatureInitCtx::new(settings, locale, topology)
            .with_dispatcher(self.command_bus.sender().into_dispatch_fn());
        self.registry.init_all(&ctx)
    }

    pub fn enqueue(&self, cmd: AppCommand) -> Result<(), CommandBusError> {
        self.command_bus.sender().try_send(cmd)
    }

    pub fn drain_commands(
        &self,
        settings: Arc<ShellSettings>,
        locale: UiLocale,
        displays: Arc<DisplayTopology>,
        max_batch: usize,
    ) -> DrainReport {
        let ctx = FeatureRuntimeCtx::new(settings, locale, displays)
            .with_dispatcher(self.command_bus.sender().into_dispatch_fn());
        self.command_bus.drain_into(&self.registry, &ctx, max_batch)
    }

    pub fn broadcast_settings(&self, settings: &Arc<ShellSettings>) {
        self.registry.broadcast_settings(settings);
    }

    pub fn shutdown_all(&self) {
        self.registry.shutdown_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use nano_config::ShellSettings;
    use nano_i18n::UiLocale;
    use nano_shell_api::{
        AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
        FeatureRuntimeCtx, ShellFeature,
    };

    use super::{ShellBuildMode, ShellBuildProfile, ShellKernel};

    struct ProbeFeature {
        initialized: Arc<AtomicBool>,
        shutdown: Arc<AtomicBool>,
        handled: Arc<AtomicBool>,
    }

    impl ShellFeature for ProbeFeature {
        fn id(&self) -> FeatureId {
            FeatureId::new("probe")
        }

        fn init(&self, _ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
            self.initialized.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
            if matches!(cmd, AppCommand::ToggleDarkTheme) {
                self.handled.store(true, Ordering::SeqCst);
                CommandHandled::Handled
            } else {
                CommandHandled::Ignored
            }
        }

        fn shutdown(&self) {
            self.shutdown.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn build_profile_classifies_lite_custom_and_full_modes() {
        let lite = ShellBuildProfile::new("0.3.0", false, vec![]);
        assert_eq!(lite.mode(), ShellBuildMode::Lite);
        assert!(lite.is_lite());
        assert!(!lite.is_full());
        assert!(lite.summary_line().contains("mode=lite"));
        assert!(lite.summary_line().contains("features=none"));

        let custom = ShellBuildProfile::new("0.3.0", false, vec!["feat-island", "feat-search"]);
        assert_eq!(custom.mode(), ShellBuildMode::Custom);
        assert!(custom.has_feature("feat-island"));
        assert!(!custom.has_feature("feat-files"));

        let full = ShellBuildProfile::new(
            "0.3.0",
            true,
            vec![
                "feat-archive",
                "feat-appmgr",
                "feat-capture",
                "feat-sysmon",
                "feat-search",
                "feat-files",
                "feat-widgets",
                "feat-stage-manager",
                "feat-island",
            ],
        );
        assert_eq!(full.mode(), ShellBuildMode::Full);
        assert!(full.is_full());
        assert!(full.summary_line().contains("mode=full"));
    }

    #[test]
    fn build_profile_deduplicates_enabled_features_before_mode_classification() {
        let duped = ShellBuildProfile::new(
            "0.3.0",
            false,
            vec![
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-island",
                "feat-search",
                "feat-island",
            ],
        );
        assert_eq!(duped.enabled_features, vec!["feat-island", "feat-search"]);
        assert_eq!(duped.mode(), ShellBuildMode::Custom);
        assert!(!duped.is_full());
    }

    #[test]
    fn shell_kernel_runs_full_init_drain_and_shutdown_lifecycle() {
        let kernel = ShellKernel::new(ShellBuildProfile::new("0.3.0", false, vec!["probe"]));
        let initialized = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let handled = Arc::new(AtomicBool::new(false));
        kernel
            .register_feature(Arc::new(ProbeFeature {
                initialized: Arc::clone(&initialized),
                shutdown: Arc::clone(&shutdown),
                handled: Arc::clone(&handled),
            }))
            .expect("register probe feature");

        let settings = Arc::new(ShellSettings::default());
        let topology = Arc::new(DisplayTopology::default());
        kernel
            .init_all(Arc::clone(&settings), UiLocale::ZhCn, Arc::clone(&topology))
            .expect("init_all");
        assert!(initialized.load(Ordering::SeqCst));

        kernel.enqueue(AppCommand::ToggleDarkTheme).expect("enqueue");
        let report = kernel.drain_commands(
            Arc::clone(&settings),
            UiLocale::ZhCn,
            topology,
            16,
        );
        assert_eq!(report.processed, 1);
        assert_eq!(report.handled, 1);
        assert!(handled.load(Ordering::SeqCst));

        kernel.broadcast_settings(&settings);
        kernel.shutdown_all();
        assert!(shutdown.load(Ordering::SeqCst));
    }
}

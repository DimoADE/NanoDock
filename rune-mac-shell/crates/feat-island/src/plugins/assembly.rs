//! One-shot assembly helper registering all five built-in NanoIsland domain services into an
//! [`IslandPluginRegistry`].

use std::sync::Arc;

use nano_shell_api::{FeatureError, IslandCardPlugin};
use shell_island_ai::AiHubService;
use shell_island_core::{IslandHubSnapshot, IslandServiceProvider};
use shell_island_daily::DailyService;
use shell_island_mail::MailService;
use shell_island_sense::SenseService;
use shell_island_shelf::ShelfService;

use crate::plugin_registry::IslandPluginRegistry;
use crate::plugins::{AiHubPlugin, DailyPlugin, MailPlugin, SensePlugin, ShelfPlugin};

/// Bundle of the five decoupled NanoIsland domain services passed to
/// [`register_builtin_service_plugins`].
pub struct BuiltinIslandServices {
    pub ai: Arc<AiHubService>,
    pub daily: Arc<DailyService>,
    pub mail: Arc<MailService>,
    pub sense: Arc<SenseService>,
    pub shelf: Arc<ShelfService>,
}

/// Handles to the five registered built-in [`IslandCardPlugin`] adapters.
#[derive(Clone)]
pub struct BuiltinIslandPlugins {
    pub ai: Arc<AiHubPlugin>,
    pub daily: Arc<DailyPlugin>,
    pub mail: Arc<MailPlugin>,
    pub sense: Arc<SensePlugin>,
    pub shelf: Arc<ShelfPlugin>,
}

impl BuiltinIslandPlugins {
    /// Starts all five underlying domain services.
    pub fn start_all(&self) {
        self.shelf.service().start();
        self.mail.service().start();
        self.daily.service().start();
        self.ai.service().start();
        self.sense.service().start();
    }

    /// Stops all five underlying domain services in reverse order.
    pub fn stop_all(&self) {
        self.sense.service().stop();
        self.ai.service().stop();
        self.daily.service().stop();
        self.mail.service().stop();
        self.shelf.service().stop();
    }

    /// Rebuilds an [`IslandHubSnapshot`] by projecting the five built-in service snapshots onto
    /// `base` (preserving host-supplied clock/weather/live-activity/audio fields).
    #[must_use]
    pub fn build_hub_snapshot(&self, base: &IslandHubSnapshot) -> IslandHubSnapshot {
        IslandHubSnapshot {
            shelf: self.shelf.domain_snapshot(),
            mail: self.mail.domain_snapshot(),
            daily: self.daily.domain_snapshot(),
            ai: self.ai.domain_snapshot(),
            devices: self.sense.domain_snapshot(),
            ..base.clone()
        }
    }
}

/// Wraps all five built-in NanoIsland domain services into [`IslandCardPlugin`] adapters and
/// registers them into `registry`.
pub fn register_builtin_service_plugins(
    registry: &IslandPluginRegistry,
    services: BuiltinIslandServices,
) -> Result<BuiltinIslandPlugins, FeatureError> {
    let ai = Arc::new(AiHubPlugin::new(services.ai));
    let daily = Arc::new(DailyPlugin::new(services.daily));
    let mail = Arc::new(MailPlugin::new(services.mail));
    let sense = Arc::new(SensePlugin::new(services.sense));
    let shelf = Arc::new(ShelfPlugin::new(services.shelf));

    registry.register(Arc::clone(&ai) as Arc<dyn IslandCardPlugin>)?;
    registry.register(Arc::clone(&daily) as Arc<dyn IslandCardPlugin>)?;
    registry.register(Arc::clone(&mail) as Arc<dyn IslandCardPlugin>)?;
    registry.register(Arc::clone(&sense) as Arc<dyn IslandCardPlugin>)?;
    registry.register(Arc::clone(&shelf) as Arc<dyn IslandCardPlugin>)?;

    Ok(BuiltinIslandPlugins {
        ai,
        daily,
        mail,
        sense,
        shelf,
    })
}

//! Comprehensive unit and acceptance tests for `feat-island`:
//! - Wave 7 Acceptance #1 (Open-Closed Principle): pure test `MockIslandPlugin` integrates into
//!   carousel, gallery, revision-diff snapshot cache (zero deep-copy `Arc::ptr_eq`), and dynamic
//!   action routing with zero edits to any central enum or `match`.
//! - Built-in 5-service adapter suite (`AiHubPlugin`, `DailyPlugin`, `MailPlugin`, `SensePlugin`,
//!   `ShelfPlugin`) and one-shot `register_builtin_service_plugins` assembly.
//! - Layer 2 `IslandFeature` lifecycle (`FeatureRegistry`, `AppCommand` routing, 4-locale
//!   Settings contributor without Simplified Hanzi leakage, `rune::Runtime` rendering, and
//!   deterministic `shutdown`).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nano_config::{NanoIslandPreferences, ShellSettings, ShortcutAction};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRegistry, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin, IslandCardPriority,
    IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx, SettingsContributor,
    SettingsGroup, SettingsRenderCtx, ShellFeature, WindowSurfaceKind,
};
use rune::{El, Env, Runtime, text};
use shell_island_ai::{AdapterRegistry, AiAgentWatcher, AiHubService, MemoryCredentialStore};
use shell_island_core::IslandHubSnapshot;
use shell_island_daily::DailyService;
use shell_island_mail::{MailService, MemoryVault};
use shell_island_sense::{SenseService, SenseServiceConfig};
use shell_island_shelf::ShelfService;

use crate::{
    AI_HUB_PLUGIN_KEY, BuiltinIslandServices, DAILY_PLUGIN_KEY, ISLAND_FEATURE_ID,
    ISLAND_SETTINGS_PAGE_GENERAL, ISLAND_VERB_ROUTE_PLUGIN_ACTION, ISLAND_VERB_SET_CARD_ENABLED,
    IslandFeature, IslandHandledCommand, IslandPluginRegistry, IslandSnapshotCache,
    MAIL_PLUGIN_KEY, SENSE_PLUGIN_KEY, SHELF_PLUGIN_KEY, register_builtin_service_plugins,
};

struct MockIslandPlugin {
    id: FeatureId,
    plugin_key: &'static str,
    display_name: &'static str,
    priority: IslandCardPriority,
    revision: AtomicU64,
    snapshot_calls: AtomicUsize,
    handled_actions: Mutex<Vec<IslandPluginAction>>,
}

impl MockIslandPlugin {
    fn new(
        id: FeatureId,
        plugin_key: &'static str,
        display_name: &'static str,
        priority: IslandCardPriority,
    ) -> Self {
        Self {
            id,
            plugin_key,
            display_name,
            priority,
            revision: AtomicU64::new(1),
            snapshot_calls: AtomicUsize::new(0),
            handled_actions: Mutex::new(Vec::new()),
        }
    }

    fn bump(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn snapshot_call_count(&self) -> usize {
        self.snapshot_calls.load(Ordering::Acquire)
    }

    fn recorded_actions(&self) -> Vec<IslandPluginAction> {
        self.handled_actions.lock().unwrap().clone()
    }
}

impl IslandCardPlugin for MockIslandPlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: self.id,
            plugin_key: self.plugin_key,
            display_name: self.display_name.to_owned(),
            default_priority: self.priority,
            supports_detach: true,
            supports_live_activity: true,
        }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn snapshot(&self) -> IslandCardSnapshot {
        self.snapshot_calls.fetch_add(1, Ordering::AcqRel);
        let rev = self.revision();
        IslandCardSnapshot {
            revision: rev,
            visible: true,
            active: true,
            priority: self.priority,
            compact_title: self.display_name.to_owned(),
            compact_subtitle: Some(format!("rev-{rev}")),
            progress: Some(0.5),
            badge_count: Some(rev as u32),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        if action.verb == "fail" {
            return Err(IslandError::InvalidAction("forced mock error".to_owned()));
        }
        self.handled_actions.lock().unwrap().push(action.clone());
        self.bump();
        Ok(())
    }

    fn render_compact(&self, _ctx: &IslandRenderCtx) -> Option<El> {
        Some(text(self.display_name))
    }

    fn render_expanded(&self, _ctx: &IslandRenderCtx) -> Option<El> {
        Some(text(format!("{} expanded", self.display_name)))
    }
}

fn make_runtime_ctx() -> FeatureRuntimeCtx {
    FeatureRuntimeCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::EnUs,
        Arc::new(DisplayTopology::default()),
    )
}

#[test]
fn open_closed_mock_plugin_works_in_carousel_gallery_cache_and_action_routing() {
    let registry = IslandPluginRegistry::new();
    let cache = IslandSnapshotCache::new();
    let rt_ctx = make_runtime_ctx();

    let normal_plugin = Arc::new(MockIslandPlugin::new(
        FeatureId::new("mock.stock_ticker"),
        "mock_stock",
        "Stock Ticker",
        IslandCardPriority::Normal,
    ));
    let urgent_plugin = Arc::new(MockIslandPlugin::new(
        FeatureId::new("mock.flight_gate"),
        "mock_flight",
        "Flight Gate",
        IslandCardPriority::Urgent,
    ));

    registry
        .register(Arc::clone(&normal_plugin) as Arc<dyn IslandCardPlugin>)
        .expect("register normal mock plugin");
    registry
        .register(Arc::clone(&urgent_plugin) as Arc<dyn IslandCardPlugin>)
        .expect("register urgent mock plugin");

    // Duplicate registration must be rejected cleanly.
    assert!(matches!(
        registry.register(Arc::clone(&normal_plugin) as Arc<dyn IslandCardPlugin>),
        Err(FeatureError::AlreadyRegistered(id)) if id == FeatureId::new("mock.stock_ticker")
    ));

    // Carousel ordering respects priority + card_enabled without editing any central enum.
    let mut prefs = NanoIslandPreferences::default();
    let visible = registry.visible_in_carousel(&prefs);
    let keys: Vec<&str> = visible.iter().map(|p| p.descriptor().plugin_key).collect();
    assert_eq!(keys, vec!["mock_flight", "mock_stock"]);

    // Disabling a custom plugin via BTreeMap hides it from carousel while keeping it in gallery.
    prefs.set_card_enabled("mock_flight", false);
    let visible_after_disable = registry.visible_in_carousel(&prefs);
    assert_eq!(visible_after_disable.len(), 1);
    assert_eq!(
        visible_after_disable[0].descriptor().plugin_key,
        "mock_stock"
    );

    let gallery = registry.gallery_entries(&prefs);
    assert_eq!(gallery.len(), 2);
    assert!(gallery.iter().any(|g| g.plugin_key == "mock_stock" && g.enabled));
    assert!(gallery.iter().any(|g| g.plugin_key == "mock_flight" && !g.enabled));

    // Initial poll snapshots both plugins once and builds the shared Arc<IslandHubSnapshot>.
    let rebuild_calls = AtomicUsize::new(0);
    let poll1 = cache.poll_if_changed(&registry, |cards, base| {
        rebuild_calls.fetch_add(1, Ordering::AcqRel);
        let mut next = base.clone();
        next.weather_text = format!("cards={}", cards.len());
        next
    });
    assert!(poll1.changed);
    assert_eq!(poll1.hub_revision, 1);
    assert_eq!(poll1.updated_plugins.len(), 2);
    assert_eq!(rebuild_calls.load(Ordering::Acquire), 1);
    assert_eq!(normal_plugin.snapshot_call_count(), 1);
    assert_eq!(urgent_plugin.snapshot_call_count(), 1);

    let stock_snap_1 = cache
        .card_snapshot("mock_stock")
        .expect("cached stock snapshot");
    let flight_snap_1 = cache
        .card_snapshot("mock_flight")
        .expect("cached flight snapshot");

    // Idle poll: 0 snapshot calls, 0 hub rebuilds, Arc::ptr_eq == true (0 deep copies!).
    let poll2 = cache.poll_if_changed(&registry, |_, _| {
        rebuild_calls.fetch_add(1, Ordering::AcqRel);
        IslandHubSnapshot::default()
    });
    assert!(!poll2.changed);
    assert_eq!(poll2.hub_revision, 1);
    assert!(poll2.updated_plugins.is_empty());
    assert!(
        Arc::ptr_eq(&poll1.hub, &poll2.hub),
        "idle poll must return exact same Arc<IslandHubSnapshot> with zero deep copy"
    );
    assert_eq!(rebuild_calls.load(Ordering::Acquire), 1);
    assert_eq!(normal_plugin.snapshot_call_count(), 1);
    assert_eq!(urgent_plugin.snapshot_call_count(), 1);

    // Dynamic action routing dispatches to mock_stock and increments only its revision.
    registry
        .route_action(
            "mock_stock",
            &IslandPluginAction::new("refresh", "NVDA"),
            &rt_ctx,
        )
        .expect("route action to mock_stock");
    assert_eq!(
        normal_plugin.recorded_actions(),
        vec![IslandPluginAction::new("refresh", "NVDA")]
    );

    // Next poll only re-snapshots mock_stock; mock_flight keeps its existing cached Arc pointer.
    let poll3 = cache.poll_if_changed(&registry, |cards, base| {
        rebuild_calls.fetch_add(1, Ordering::AcqRel);
        let mut next = base.clone();
        next.clock_text = cards
            .get("mock_stock")
            .and_then(|c| c.compact_subtitle.clone())
            .unwrap_or_default();
        next
    });
    assert!(poll3.changed);
    assert_eq!(poll3.hub_revision, 2);
    assert_eq!(poll3.updated_plugins, vec!["mock_stock"]);
    assert!(!Arc::ptr_eq(&poll2.hub, &poll3.hub));
    assert_eq!(poll3.hub.clock_text, "rev-2");
    assert_eq!(normal_plugin.snapshot_call_count(), 2);
    assert_eq!(
        urgent_plugin.snapshot_call_count(),
        1,
        "unchanged plugin must not be re-snapshotted"
    );

    let stock_snap_3 = cache.card_snapshot("mock_stock").unwrap();
    let flight_snap_3 = cache.card_snapshot("mock_flight").unwrap();
    assert!(!Arc::ptr_eq(&stock_snap_1, &stock_snap_3));
    assert!(
        Arc::ptr_eq(&flight_snap_1, &flight_snap_3),
        "unchanged plugin card snapshot Arc must be reused without cloning"
    );

    // Unregistering cleans up index and triggers cache diff on next poll.
    assert!(registry.unregister("mock_flight").is_some());
    assert!(registry.get_by_key("mock_flight").is_none());
    let poll4 = cache.poll_if_changed(&registry, |_, base| base.clone());
    assert!(poll4.changed);
    assert!(cache.card_snapshot("mock_flight").is_none());
}

#[test]
fn builtin_five_service_plugins_assemble_route_actions_and_render() {
    let registry = IslandPluginRegistry::new();
    let cache = IslandSnapshotCache::new();
    let rt_ctx = make_runtime_ctx();

    let services = BuiltinIslandServices {
        ai: Arc::new(AiHubService::with_components(
            Vec::new(),
            AdapterRegistry::new(),
            Arc::new(MemoryCredentialStore::new()),
            AiAgentWatcher::new(),
        )),
        daily: Arc::new(DailyService::new_in_memory()),
        mail: Arc::new(MailService::with_vault(Arc::new(MemoryVault::new()))),
        sense: Arc::new(SenseService::new(SenseServiceConfig {
            enable_im_monitor: false,
            enable_privacy_monitor: false,
            enable_wireless_monitor: false,
            enable_input_hud: false,
            enable_online_lyrics: false,
            ..SenseServiceConfig::default()
        })),
        shelf: Arc::new(ShelfService::new(None)),
    };

    let builtins = register_builtin_service_plugins(&registry, services)
        .expect("register all 5 builtin service plugins");
    assert_eq!(registry.len(), 5);
    for key in [
        AI_HUB_PLUGIN_KEY,
        DAILY_PLUGIN_KEY,
        MAIL_PLUGIN_KEY,
        SENSE_PLUGIN_KEY,
        SHELF_PLUGIN_KEY,
    ] {
        assert!(
            registry.get_by_key(key).is_some(),
            "missing builtin plugin `{key}`"
        );
    }

    let before_daily_rev = builtins.daily.revision();
    registry
        .route_action(
            DAILY_PLUGIN_KEY,
            &IslandPluginAction::new("log_water", "250"),
            &rt_ctx,
        )
        .expect("route log_water to daily plugin");
    assert!(builtins.daily.revision() > before_daily_rev);
    assert_eq!(builtins.daily.domain_snapshot().health.water_drank_ml, 250);

    let before_shelf_rev = builtins.shelf.revision();
    registry
        .route_action(
            SHELF_PLUGIN_KEY,
            &IslandPluginAction::new("clear_files", ""),
            &rt_ctx,
        )
        .expect("route clear_files to shelf plugin");
    assert!(builtins.shelf.revision() > before_shelf_rev);

    let first = cache.poll_if_changed(&registry, |_, base| builtins.build_hub_snapshot(base));
    assert!(first.changed);
    assert_eq!(first.hub.daily.health.water_drank_ml, 250);

    let second = cache.poll_if_changed(&registry, |_, base| builtins.build_hub_snapshot(base));
    assert!(!second.changed);
    assert!(Arc::ptr_eq(&first.hub, &second.hub));

    // Verify every built-in plugin renders compact and expanded views for all 4 locales.
    for &locale in UiLocale::ALL {
        let render_ctx = IslandRenderCtx::new(locale, true, false, false, 1.0, false, 320.0, 180.0);
        for plugin in registry.list_plugins() {
            assert!(plugin.render_compact(&render_ctx).is_some());
            assert!(plugin.render_expanded(&render_ctx).is_some());
        }
    }
}

#[test]
fn island_feature_lifecycle_commands_settings_and_four_locale_no_simplified_leakage() {
    let feature_registry = FeatureRegistry::new();
    let feat = Arc::new(IslandFeature::new());
    let shutdown_hits = Arc::new(AtomicUsize::new(0));
    let shutdown_counter = Arc::clone(&shutdown_hits);
    feat.set_on_shutdown(move || {
        shutdown_counter.fetch_add(1, Ordering::AcqRel);
    });

    // Register a mock plugin into IslandFeature's plugin registry.
    let mock = Arc::new(MockIslandPlugin::new(
        FeatureId::new("mock.timer"),
        "mock_timer",
        "Pomodoro Timer",
        IslandCardPriority::High,
    ));
    feat.registry()
        .register(Arc::clone(&mock) as Arc<dyn IslandCardPlugin>)
        .expect("register mock timer");

    feature_registry
        .register_feature(Arc::clone(&feat) as Arc<dyn ShellFeature>)
        .expect("register IslandFeature");
    feature_registry
        .register_settings_contributor(
            ISLAND_FEATURE_ID,
            Arc::clone(&feat) as Arc<dyn SettingsContributor>,
        )
        .expect("register SettingsContributor");

    let mut initial_settings = ShellSettings::default();
    initial_settings.preferences.island.enabled = true;
    let init_ctx = FeatureInitCtx::new(
        Arc::new(initial_settings),
        UiLocale::ZhCn,
        Arc::new(DisplayTopology {
            generation: 5,
            displays: Vec::new(),
        }),
    );
    feature_registry.init_all(&init_ctx).expect("init_all");
    assert!(feat.is_initialized());
    assert!(feat.is_visible());
    assert_eq!(feat.latest_topology().generation, 5);

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);
    assert_eq!(
        feature_registry.dispatch_command(
            &AppCommand::TriggerShortcut {
                action: ShortcutAction::ToggleIsland
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert!(!feat.is_visible());
    assert_eq!(
        feat.last_handled_command(),
        Some(IslandHandledCommand::ToggleIsland { visible: false })
    );

    // Route plugin action through AppCommand::Custom without any central enum change.
    assert_eq!(
        feature_registry.dispatch_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_ROUTE_PLUGIN_ACTION.to_owned(),
                payload: r#"{"plugin_key":"mock_timer","verb":"start","payload":"25m"}"#.to_owned(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        mock.recorded_actions(),
        vec![IslandPluginAction::new("start", "25m")]
    );

    // Toggle custom card enabled state through AppCommand::Custom.
    assert_eq!(
        feature_registry.dispatch_command(
            &AppCommand::Custom {
                feature: ISLAND_FEATURE_ID,
                verb: ISLAND_VERB_SET_CARD_ENABLED.to_owned(),
                payload: "mock_timer=false".to_owned(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert!(
        !feat
            .latest_settings()
            .preferences
            .island
            .is_card_enabled("mock_timer")
    );

    // Verify 4-locale Settings navigation & rendering + click emits ToggleWindow(Island).
    assert_eq!(feat.group(), SettingsGroup::Island);
    assert!(feat.owns_page(ISLAND_SETTINGS_PAGE_GENERAL));
    assert!(!feat.owns_page("widgets.general"));

    const SIMPLIFIED_ONLY: &[char] = &['灵', '动', '胶', '实', '设', '置', '关', '闭', '启'];
    for &locale in UiLocale::ALL {
        let items = feat.nav_items(locale);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].page_id, ISLAND_SETTINGS_PAGE_GENERAL);
        match locale {
            UiLocale::EnUs => {
                assert!(items[0].title.is_ascii());
                assert!(items[0].subtitle.as_deref().unwrap_or("").is_ascii());
            }
            UiLocale::ZhTw | UiLocale::ZhHk => {
                let combined = format!(
                    "{} {}",
                    items[0].title,
                    items[0].subtitle.as_deref().unwrap_or("")
                );
                assert!(
                    !combined.chars().any(|c| SIMPLIFIED_ONLY.contains(&c)),
                    "{locale:?} settings nav leaked Simplified Hanzi: `{combined}`"
                );
            }
            UiLocale::ZhCn => {}
        }

        let emitted = Arc::new(Mutex::new(Vec::<AppCommand>::new()));
        let sink = Arc::clone(&emitted);
        let render_ctx = SettingsRenderCtx::new(
            feat.latest_settings(),
            locale,
            true,
            false,
            false,
            640.0,
        )
        .with_dispatcher(Arc::new(move |cmd| {
            sink.lock().unwrap().push(cmd);
            Ok(())
        }));

        struct Harness {
            feat: Arc<IslandFeature>,
            ctx: SettingsRenderCtx,
        }
        fn render(h: &Harness, _cx: &mut rune::Cx<Harness>) -> El {
            h.feat.render_page(ISLAND_SETTINGS_PAGE_GENERAL, &h.ctx)
        }
        let mut rt = Runtime::new(
            Harness {
                feat: Arc::clone(&feat),
                ctx: render_ctx,
            },
            render,
            (640.0, 480.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt
            .find("feat-island-settings-toggle-btn")
            .expect("toggle button must render in Settings");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            *emitted.lock().unwrap(),
            vec![AppCommand::ToggleWindow(WindowSurfaceKind::Island)]
        );
    }

    feature_registry.shutdown_all();
    assert!(!feat.is_initialized());
    assert!(feat.is_shutdown());
    assert_eq!(shutdown_hits.load(Ordering::Acquire), 1);
}

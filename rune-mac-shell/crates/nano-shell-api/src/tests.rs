//! Comprehensive unit tests for Layer 2 microkernel contracts and [`FeatureRegistry`].

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nano_config::{ShellSettings, ShortcutAction};
use nano_i18n::UiLocale;
use rune::El;

use crate::{
    AppCommand, CommandHandled, DisplayInfo, DisplayRect, DisplayTopology, FeatureError, FeatureId,
    FeatureInitCtx, FeatureRegistry, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin,
    IslandCardPriority, IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx,
    MenuBarClusterProvider, MenuBarClusterSide, MenuBarRenderCtx, MinimizeArbitrator,
    MinimizeDecision, MinimizeSource, SettingsContributor, SettingsGroup, SettingsNavItem,
    SettingsRenderCtx, ShellFeature, SpotlightHit, SpotlightHitKind, SpotlightProvider,
    SpotlightQuery, WindowSurfaceKind,
};

fn default_init_ctx() -> FeatureInitCtx {
    FeatureInitCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::ZhCn,
        Arc::new(DisplayTopology {
            generation: 1,
            displays: vec![DisplayInfo {
                id: "primary".to_string(),
                primary: true,
                scale: 2.0,
                bounds_px: DisplayRect {
                    x: 0,
                    y: 0,
                    width: 3840,
                    height: 2160,
                },
                work_area_px: DisplayRect {
                    x: 0,
                    y: 56,
                    width: 3840,
                    height: 2104,
                },
            }],
        }),
    )
}

struct RecordingFeature {
    id: FeatureId,
    events: Arc<Mutex<Vec<String>>>,
    fail_init: bool,
    claim_command: Option<&'static str>,
    settings_updates: Arc<AtomicUsize>,
    topology_generations: Arc<Mutex<Vec<u64>>>,
}

impl RecordingFeature {
    fn new(id: FeatureId, events: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            id,
            events,
            fail_init: false,
            claim_command: None,
            settings_updates: Arc::new(AtomicUsize::new(0)),
            topology_generations: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl ShellFeature for RecordingFeature {
    fn id(&self) -> FeatureId {
        self.id
    }

    fn init(&self, _ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        self.events
            .lock()
            .unwrap()
            .push(format!("init:{}", self.id));
        if self.fail_init {
            return Err(FeatureError::Internal(format!("init failed: {}", self.id)));
        }
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        self.events
            .lock()
            .unwrap()
            .push(format!("cmd:{}", self.id));
        match (self.claim_command, cmd) {
            (
                Some(verb),
                AppCommand::Custom {
                    verb: incoming, ..
                },
            ) if incoming == verb => CommandHandled::Handled,
            (Some("spotlight"), AppCommand::OpenWindow(WindowSurfaceKind::Spotlight)) => {
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, _settings: &Arc<ShellSettings>) {
        self.settings_updates.fetch_add(1, Ordering::SeqCst);
    }

    fn on_display_topology_changed(&self, topology: &DisplayTopology) {
        self.topology_generations
            .lock()
            .unwrap()
            .push(topology.generation);
    }

    fn shutdown(&self) {
        self.events
            .lock()
            .unwrap()
            .push(format!("shutdown:{}", self.id));
    }
}

struct MockSettingsContributor {
    group: SettingsGroup,
    page_id: &'static str,
    order: i32,
    render_hits: Arc<AtomicUsize>,
}

impl SettingsContributor for MockSettingsContributor {
    fn group(&self) -> SettingsGroup {
        self.group
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        let title = match locale {
            UiLocale::EnUs => format!("Page {}", self.page_id),
            _ => format!("页面 {}", self.page_id),
        };
        vec![SettingsNavItem {
            page_id: self.page_id.to_string(),
            group: self.group,
            order: self.order,
            title,
            subtitle: None,
            icon_name: "gear".to_string(),
            keywords: vec![self.page_id.to_string()],
        }]
    }

    fn render_page(&self, page_id: &str, _ctx: &SettingsRenderCtx) -> El {
        self.render_hits.fetch_add(1, Ordering::SeqCst);
        rune::el::text(format!("settings:{page_id}"))
    }
}

struct MockSpotlightProvider {
    provider_id: &'static str,
    hits: Vec<SpotlightHit>,
    cancel_on_query: bool,
    activated: Arc<Mutex<Vec<String>>>,
}

impl SpotlightProvider for MockSpotlightProvider {
    fn provider_id(&self) -> &'static str {
        self.provider_id
    }

    fn query(&self, req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit> {
        if self.cancel_on_query {
            cancel.fetch_add(1, Ordering::Release);
        }
        if req.is_cancelled(cancel) {
            return Vec::new();
        }
        self.hits
            .iter()
            .filter(|h| {
                h.title
                    .to_ascii_lowercase()
                    .contains(&req.text.to_ascii_lowercase())
            })
            .cloned()
            .collect()
    }

    fn activate(&self, hit: &SpotlightHit, _ctx: &FeatureRuntimeCtx) -> Result<(), FeatureError> {
        self.activated.lock().unwrap().push(hit.item_id.clone());
        Ok(())
    }
}

struct MockMenuBarProvider {
    slot_id: &'static str,
    side: MenuBarClusterSide,
    priority: i32,
    revision: u64,
    visible: bool,
}

impl MenuBarClusterProvider for MockMenuBarProvider {
    fn slot_id(&self) -> &'static str {
        self.slot_id
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn render_pill(&self, _ctx: &MenuBarRenderCtx) -> Option<El> {
        self.visible.then(|| rune::el::text(self.slot_id))
    }

    fn side(&self) -> MenuBarClusterSide {
        self.side
    }

    fn priority(&self) -> i32 {
        self.priority
    }
}

struct MockMinimizeArbitrator {
    managed_hwnd: isize,
    decision: MinimizeDecision,
}

impl MinimizeArbitrator for MockMinimizeArbitrator {
    fn claim_minimize(&self, hwnd: isize, _source: MinimizeSource) -> MinimizeDecision {
        if hwnd == self.managed_hwnd {
            self.decision
        } else {
            MinimizeDecision::PassThrough
        }
    }

    fn is_window_managed(&self, hwnd: isize) -> bool {
        hwnd == self.managed_hwnd
    }
}

struct MockIslandPlugin {
    id: FeatureId,
    revision: AtomicU64,
    actions: Arc<Mutex<Vec<IslandPluginAction>>>,
}

impl IslandCardPlugin for MockIslandPlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: self.id,
            plugin_key: self.id.as_str(),
            display_name: format!("Island {}", self.id),
            default_priority: IslandCardPriority::High,
            supports_detach: true,
            supports_live_activity: true,
        }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn snapshot(&self) -> IslandCardSnapshot {
        IslandCardSnapshot {
            revision: self.revision(),
            visible: true,
            active: true,
            priority: IslandCardPriority::High,
            compact_title: "Now Playing".to_string(),
            compact_subtitle: Some("NanoDock".to_string()),
            progress: Some(0.5),
            badge_count: Some(1),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        if action.verb == "invalid" {
            return Err(IslandError::InvalidAction(action.verb.clone()));
        }
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.actions.lock().unwrap().push(action.clone());
        Ok(())
    }

    fn render_compact(&self, _ctx: &IslandRenderCtx) -> Option<El> {
        Some(rune::el::text("compact"))
    }

    fn render_expanded(&self, _ctx: &IslandRenderCtx) -> Option<El> {
        Some(rune::el::text("expanded"))
    }
}

#[test]
fn register_deduplicates_by_feature_id_and_preserves_order() {
    let registry = FeatureRegistry::new();
    let log = Arc::new(Mutex::new(Vec::new()));

    let a = FeatureId::new("feature.alpha");
    let b = FeatureId::new("feature.beta");
    let c = FeatureId::new("feature.gamma");

    registry
        .register_feature(Arc::new(RecordingFeature::new(a, Arc::clone(&log))))
        .unwrap();
    registry
        .register_feature(Arc::new(RecordingFeature::new(b, Arc::clone(&log))))
        .unwrap();
    registry
        .register_feature(Arc::new(RecordingFeature::new(c, Arc::clone(&log))))
        .unwrap();

    let dup = registry.register_feature(Arc::new(RecordingFeature::new(b, Arc::clone(&log))));
    assert_eq!(dup, Err(FeatureError::AlreadyRegistered(b)));
    assert_eq!(registry.feature_count(), 3);
    assert_eq!(registry.feature_ids(), vec![a, b, c]);
}

#[test]
fn shutdown_all_executes_in_strict_reverse_registration_order() {
    let registry = FeatureRegistry::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let init_ctx = default_init_ctx();

    for id in ["core.a", "core.b", "core.c"] {
        registry
            .register_feature(Arc::new(RecordingFeature::new(
                FeatureId::new(id),
                Arc::clone(&log),
            )))
            .unwrap();
    }

    registry.init_all(&init_ctx).unwrap();
    registry.shutdown_all();

    let recorded = log.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![
            "init:core.a",
            "init:core.b",
            "init:core.c",
            "shutdown:core.c",
            "shutdown:core.b",
            "shutdown:core.a",
        ]
    );
}

#[test]
fn init_all_rolls_back_started_features_in_reverse_order_on_failure() {
    let registry = FeatureRegistry::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let init_ctx = default_init_ctx();

    registry
        .register_feature(Arc::new(RecordingFeature::new(
            FeatureId::new("boot.1"),
            Arc::clone(&log),
        )))
        .unwrap();
    registry
        .register_feature(Arc::new(RecordingFeature::new(
            FeatureId::new("boot.2"),
            Arc::clone(&log),
        )))
        .unwrap();
    let mut failing = RecordingFeature::new(FeatureId::new("boot.3"), Arc::clone(&log));
    failing.fail_init = true;
    registry.register_feature(Arc::new(failing)).unwrap();

    let res = registry.init_all(&init_ctx);
    assert!(matches!(res, Err(FeatureError::Internal(_))));
    assert_eq!(
        log.lock().unwrap().as_slice(),
        &[
            "init:boot.1",
            "init:boot.2",
            "init:boot.3",
            "shutdown:boot.2",
            "shutdown:boot.1",
        ]
    );
}

#[test]
fn dispatch_command_short_circuits_on_first_handled_feature() {
    let registry = FeatureRegistry::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let runtime_ctx = FeatureRuntimeCtx::from_init(&default_init_ctx());

    let f1 = RecordingFeature::new(FeatureId::new("f1"), Arc::clone(&log));
    let mut f2 = RecordingFeature::new(FeatureId::new("f2"), Arc::clone(&log));
    f2.claim_command = Some("ping");
    let f3 = RecordingFeature::new(FeatureId::new("f3"), Arc::clone(&log));

    registry.register_feature(Arc::new(f1)).unwrap();
    registry.register_feature(Arc::new(f2)).unwrap();
    registry.register_feature(Arc::new(f3)).unwrap();

    let custom_cmd = AppCommand::Custom {
        feature: FeatureId::new("f2"),
        verb: "ping".to_string(),
        payload: "{}".to_string(),
    };
    assert_eq!(
        registry.dispatch_command(&custom_cmd, &runtime_ctx),
        CommandHandled::Handled
    );
    assert_eq!(log.lock().unwrap().as_slice(), &["cmd:f1", "cmd:f2"]);

    log.lock().unwrap().clear();
    let unhandled = AppCommand::TriggerShortcut {
        action: ShortcutAction::OpenDock,
    };
    assert_eq!(
        registry.dispatch_command(&unhandled, &runtime_ctx),
        CommandHandled::Ignored
    );
    assert_eq!(
        log.lock().unwrap().as_slice(),
        &["cmd:f1", "cmd:f2", "cmd:f3"]
    );
}

#[test]
fn broadcast_settings_and_display_topology_reach_all_features() {
    let registry = FeatureRegistry::new();
    let log = Arc::new(Mutex::new(Vec::new()));

    let f1 = Arc::new(RecordingFeature::new(
        FeatureId::new("disp.1"),
        Arc::clone(&log),
    ));
    let f2 = Arc::new(RecordingFeature::new(
        FeatureId::new("disp.2"),
        Arc::clone(&log),
    ));
    let s1 = Arc::clone(&f1.settings_updates);
    let s2 = Arc::clone(&f2.settings_updates);
    let t1 = Arc::clone(&f1.topology_generations);
    let t2 = Arc::clone(&f2.topology_generations);

    registry.register_feature(f1).unwrap();
    registry.register_feature(f2).unwrap();

    let settings = Arc::new(ShellSettings::default());
    registry.broadcast_settings(&settings);
    assert_eq!(s1.load(Ordering::SeqCst), 1);
    assert_eq!(s2.load(Ordering::SeqCst), 1);

    let topology = DisplayTopology {
        generation: 42,
        displays: Vec::new(),
    };
    registry.broadcast_display_topology(&topology);
    assert_eq!(t1.lock().unwrap().as_slice(), &[42]);
    assert_eq!(t2.lock().unwrap().as_slice(), &[42]);
}

#[test]
fn settings_contributors_sort_nav_items_and_render_owned_pages() {
    let registry = FeatureRegistry::new();
    let dock_hits = Arc::new(AtomicUsize::new(0));
    let gen_hits = Arc::new(AtomicUsize::new(0));

    registry
        .register_settings_contributor(
            FeatureId::new("settings.dock"),
            Arc::new(MockSettingsContributor {
                group: SettingsGroup::Dock,
                page_id: "dock",
                order: 10,
                render_hits: Arc::clone(&dock_hits),
            }),
        )
        .unwrap();
    registry
        .register_settings_contributor(
            FeatureId::new("settings.general"),
            Arc::new(MockSettingsContributor {
                group: SettingsGroup::General,
                page_id: "general",
                order: 5,
                render_hits: Arc::clone(&gen_hits),
            }),
        )
        .unwrap();
    assert_eq!(
        registry.register_settings_contributor(
            FeatureId::new("settings.dock"),
            Arc::new(MockSettingsContributor {
                group: SettingsGroup::Dock,
                page_id: "dock",
                order: 1,
                render_hits: Arc::clone(&dock_hits),
            }),
        ),
        Err(FeatureError::AlreadyRegistered(FeatureId::new(
            "settings.dock"
        )))
    );

    let items = registry.settings_nav_items(UiLocale::EnUs);
    let page_ids: Vec<&str> = items.iter().map(|i| i.page_id.as_str()).collect();
    assert_eq!(page_ids, vec!["general", "dock"]);

    let render_ctx = SettingsRenderCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::EnUs,
        true,
        false,
        false,
        720.0,
    );
    assert!(registry.render_settings_page("dock", &render_ctx).is_some());
    assert_eq!(dock_hits.load(Ordering::SeqCst), 1);
    assert!(registry.render_settings_page("missing", &render_ctx).is_none());
}

#[test]
fn spotlight_providers_aggregate_rank_cancel_and_activate() {
    let registry = FeatureRegistry::new();
    let activated_apps = Arc::new(Mutex::new(Vec::new()));
    let activated_files = Arc::new(Mutex::new(Vec::new()));

    registry
        .register_spotlight_provider(
            FeatureId::new("spotlight.apps"),
            Arc::new(MockSpotlightProvider {
                provider_id: "apps",
                hits: vec![
                    SpotlightHit {
                        provider_id: "apps",
                        item_id: "app.term".to_string(),
                        title: "Terminal".to_string(),
                        subtitle: None,
                        icon_hint: None,
                        kind: SpotlightHitKind::App,
                        score: 90,
                        payload: "wt.exe".to_string(),
                    },
                    SpotlightHit {
                        provider_id: "apps",
                        item_id: "app.notes".to_string(),
                        title: "TermNotes".to_string(),
                        subtitle: None,
                        icon_hint: None,
                        kind: SpotlightHitKind::App,
                        score: 40,
                        payload: "notes.exe".to_string(),
                    },
                ],
                cancel_on_query: false,
                activated: Arc::clone(&activated_apps),
            }),
        )
        .unwrap();

    registry
        .register_spotlight_provider(
            FeatureId::new("spotlight.files"),
            Arc::new(MockSpotlightProvider {
                provider_id: "files",
                hits: vec![SpotlightHit {
                    provider_id: "files",
                    item_id: "file.term".to_string(),
                    title: "TerminalGuide.md".to_string(),
                    subtitle: Some("Docs".to_string()),
                    icon_hint: None,
                    kind: SpotlightHitKind::File,
                    score: 120,
                    payload: "C:\\docs\\TerminalGuide.md".to_string(),
                }],
                cancel_on_query: false,
                activated: Arc::clone(&activated_files),
            }),
        )
        .unwrap();

    let cancel = AtomicU64::new(7);
    let req = SpotlightQuery::new("term", UiLocale::EnUs, 2, 7);
    let hits = registry.query_spotlight(&req, &cancel);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].item_id, "file.term");
    assert_eq!(hits[1].item_id, "app.term");

    let runtime_ctx = FeatureRuntimeCtx::from_init(&default_init_ctx());
    registry
        .activate_spotlight_hit(&hits[0], &runtime_ctx)
        .unwrap();
    assert_eq!(
        activated_files.lock().unwrap().as_slice(),
        &["file.term".to_string()]
    );

    // Pre-cancelled query aborts immediately.
    cancel.store(8, Ordering::Release);
    assert!(registry.query_spotlight(&req, &cancel).is_empty());

    // Mid-query cancellation aborts cleanly.
    registry
        .register_spotlight_provider(
            FeatureId::new("spotlight.canceller"),
            Arc::new(MockSpotlightProvider {
                provider_id: "canceller",
                hits: Vec::new(),
                cancel_on_query: true,
                activated: Arc::new(Mutex::new(Vec::new())),
            }),
        )
        .unwrap();
    let req2 = SpotlightQuery::new("term", UiLocale::EnUs, 10, 8);
    assert!(registry.query_spotlight(&req2, &cancel).is_empty());
}

#[test]
fn menubar_pills_filter_hidden_and_sort_by_side_and_priority() {
    let registry = FeatureRegistry::new();
    registry
        .register_menubar_provider(
            FeatureId::new("mb.trailing_late"),
            Arc::new(MockMenuBarProvider {
                slot_id: "battery",
                side: MenuBarClusterSide::Trailing,
                priority: 20,
                revision: 3,
                visible: true,
            }),
        )
        .unwrap();
    registry
        .register_menubar_provider(
            FeatureId::new("mb.leading"),
            Arc::new(MockMenuBarProvider {
                slot_id: "apple",
                side: MenuBarClusterSide::Leading,
                priority: 1,
                revision: 1,
                visible: true,
            }),
        )
        .unwrap();
    registry
        .register_menubar_provider(
            FeatureId::new("mb.hidden"),
            Arc::new(MockMenuBarProvider {
                slot_id: "hidden",
                side: MenuBarClusterSide::Trailing,
                priority: 0,
                revision: 9,
                visible: false,
            }),
        )
        .unwrap();
    registry
        .register_menubar_provider(
            FeatureId::new("mb.trailing_early"),
            Arc::new(MockMenuBarProvider {
                slot_id: "wifi",
                side: MenuBarClusterSide::Trailing,
                priority: 5,
                revision: 2,
                visible: true,
            }),
        )
        .unwrap();

    let ctx = MenuBarRenderCtx::new(UiLocale::ZhCn, true, false, false, 28.0, 2.0);
    let pills = registry.render_menubar_pills(&ctx);
    let slots: Vec<&str> = pills.iter().map(|p| p.slot_id).collect();
    assert_eq!(slots, vec!["apple", "wifi", "battery"]);
    assert_eq!(pills[1].revision, 2);
}

#[test]
fn minimize_arbitrators_short_circuit_and_report_managed_windows() {
    let registry = FeatureRegistry::new();
    let stage_id = FeatureId::new("stage_manager");
    let genie_id = FeatureId::new("genie");

    registry
        .register_minimize_arbitrator(
            stage_id,
            Arc::new(MockMinimizeArbitrator {
                managed_hwnd: 1001,
                decision: MinimizeDecision::ClaimedBy { owner: stage_id },
            }),
        )
        .unwrap();
    registry
        .register_minimize_arbitrator(
            genie_id,
            Arc::new(MockMinimizeArbitrator {
                managed_hwnd: 1001,
                decision: MinimizeDecision::Suppress,
            }),
        )
        .unwrap();

    assert_eq!(
        registry.arbitrate_minimize(1001, MinimizeSource::TitlebarButton),
        MinimizeDecision::ClaimedBy { owner: stage_id }
    );
    assert_eq!(
        registry.arbitrate_minimize(9999, MinimizeSource::Shortcut),
        MinimizeDecision::PassThrough
    );
    assert!(registry.is_window_managed(1001));
    assert!(!registry.is_window_managed(9999));
}

#[test]
fn island_plugins_register_snapshot_action_and_render() {
    let registry = FeatureRegistry::new();
    let id = FeatureId::new("island.media");
    let actions = Arc::new(Mutex::new(Vec::new()));

    registry
        .register_island_plugin(Arc::new(MockIslandPlugin {
            id,
            revision: AtomicU64::new(1),
            actions: Arc::clone(&actions),
        }))
        .unwrap();
    assert_eq!(
        registry.register_island_plugin(Arc::new(MockIslandPlugin {
            id,
            revision: AtomicU64::new(2),
            actions: Arc::clone(&actions),
        })),
        Err(FeatureError::AlreadyRegistered(id))
    );

    assert_eq!(registry.island_descriptors().len(), 1);
    let runtime_ctx = FeatureRuntimeCtx::from_init(&default_init_ctx());
    let play_action = IslandPluginAction::new("toggle_play", "");
    registry
        .dispatch_island_action(id, &play_action, &runtime_ctx)
        .unwrap();
    assert_eq!(actions.lock().unwrap().as_slice(), &[play_action]);
    assert_eq!(registry.island_snapshots()[0].1.revision, 2);

    let bad = IslandPluginAction::new("invalid", "");
    assert!(matches!(
        registry.dispatch_island_action(id, &bad, &runtime_ctx),
        Err(IslandError::InvalidAction(_))
    ));
    assert_eq!(
        registry.dispatch_island_action(FeatureId::new("island.missing"), &bad, &runtime_ctx),
        Err(IslandError::NotFound(FeatureId::new("island.missing")))
    );

    let render_ctx = IslandRenderCtx::new(
        UiLocale::ZhCn,
        true,
        false,
        false,
        2.0,
        false,
        220.0,
        36.0,
    );
    assert!(registry.render_island_compact(id, &render_ctx).is_some());
    assert!(registry.render_island_expanded(id, &render_ctx).is_some());
}

#[test]
fn context_emit_routes_through_attached_dispatcher() {
    let emitted = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&emitted);
    let init_ctx = default_init_ctx().with_dispatcher(Arc::new(move |cmd| {
        sink.lock().unwrap().push(cmd);
        Ok(())
    }));

    init_ctx.emit(AppCommand::DismissPopover).unwrap();
    let runtime_ctx = FeatureRuntimeCtx::from_init(&init_ctx);
    runtime_ctx.emit(AppCommand::ToggleDarkTheme).unwrap();

    assert_eq!(
        emitted.lock().unwrap().as_slice(),
        &[AppCommand::DismissPopover, AppCommand::ToggleDarkTheme]
    );
}

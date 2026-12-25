//! Integration & contract tests for [`crate::SysmonFeature`] covering `FeatureRegistry`
//! registration, `ShellFeature` command routing, `MenuBarClusterProvider` (Light/Dark/RT/hidden),
//! live `TelemetrySnapshot` pub/sub, 4-locale `SettingsContributor`, and `shutdown_all` release
//! of the strongly-typed [`crate::MonitorServiceController`].

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nano_config::{NanoMonitorPreferences, ProcessRuleAction, ProcessRuleEntry, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureId, FeatureInitCtx, FeatureRegistry,
    FeatureRuntimeCtx, MenuBarClusterProvider, MenuBarClusterSide, MenuBarRenderCtx,
    SettingsContributor, SettingsGroup, SettingsRenderCtx, ShellFeature, TelemetrySnapshot,
    WindowSurfaceKind,
};
use rune::{Env, Runtime};

use crate::feature::{
    SYSMON_FEATURE_ID, SYSMON_MENUBAR_SLOT_ID, SYSMON_SETTINGS_PAGE_GENERAL,
    SYSMON_SETTINGS_PAGE_GOVERNOR, SYSMON_VERB_EXPORT_AUDIT, SYSMON_VERB_LAUNCH_NATIVE_TASKMGR,
    SYSMON_VERB_OPEN_NEW, SYSMON_VERB_REFRESH, SYSMON_VERB_RESTORE_TASKMGR,
    SYSMON_VERB_SET_ADMIN_AUTH, SYSMON_VERB_SET_IFEO, SYSMON_VERB_SET_MENUBAR_TELEMETRY,
    SYSMON_VERB_TOGGLE_MENUBAR_TELEMETRY, SysmonFeature, SysmonHandledCommand,
};
use crate::host::{
    HeadlessSysmonBridge, SysmonWindowBuildOptions, build_monitor_window,
};
use crate::menubar_pill::SYSMON_MENUBAR_PILL_KEY;
use crate::ui::MonitorTab;

fn sample_snapshot(cpu: f32, mem: f32) -> TelemetrySnapshot {
    TelemetrySnapshot {
        revision: 0,
        cpu_percent: cpu,
        memory_percent: mem,
        memory_used_bytes: 12 * 1024 * 1024 * 1024,
        memory_total_bytes: 32 * 1024 * 1024 * 1024,
        net_rx_bytes_per_sec: 128 * 1024,
        net_tx_bytes_per_sec: 64 * 1024,
        gpu_percent: Some(22.0),
        timestamp_ms: 1_700_000_000_000,
    }
}

fn init_ctx_with(settings: ShellSettings) -> FeatureInitCtx {
    FeatureInitCtx::new(
        Arc::new(settings),
        UiLocale::ZhCn,
        Arc::new(DisplayTopology::default()),
    )
}

fn runtime_ctx_with(settings: ShellSettings) -> FeatureRuntimeCtx {
    FeatureRuntimeCtx::new(
        Arc::new(settings),
        UiLocale::ZhCn,
        Arc::new(DisplayTopology::default()),
    )
}

struct DownstreamSyncObserver {
    sync_count: Arc<AtomicUsize>,
}

impl ShellFeature for DownstreamSyncObserver {
    fn id(&self) -> FeatureId {
        FeatureId::new("test.downstream")
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        if matches!(cmd, AppCommand::SyncSettings(_)) {
            self.sync_count.fetch_add(1, Ordering::SeqCst);
        }
        CommandHandled::Ignored
    }
}

#[test]
fn feature_registry_lifecycle_commands_and_ordered_shutdown_release_service_controller() {
    let (_spec, host) = build_monitor_window(
        Arc::new(HeadlessSysmonBridge),
        SysmonWindowBuildOptions {
            visible: false,
            open_on_start: false,
        },
    );
    let feature = Arc::new(SysmonFeature::new(host));
    assert!(feature.service_controller().is_some());
    assert!(feature.host().is_some());

    let downstream_syncs = Arc::new(AtomicUsize::new(0));
    let registry = FeatureRegistry::new();
    registry
        .register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>)
        .expect("register sysmon feature");
    registry
        .register_feature(Arc::new(DownstreamSyncObserver {
            sync_count: Arc::clone(&downstream_syncs),
        }))
        .expect("register downstream observer");
    registry
        .register_settings_contributor(
            SYSMON_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register settings contributor");
    registry
        .register_menubar_provider(
            SYSMON_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn MenuBarClusterProvider>,
        )
        .expect("register menubar provider");

    assert_eq!(feature.id(), FeatureId::new("feat.sysmon"));
    assert_eq!(registry.feature_count(), 2);

    let init_ctx = init_ctx_with(ShellSettings::default());
    registry.init_all(&init_ctx).expect("init_all succeeds");
    assert!(feature.is_initialized());
    assert!(!feature.is_shutdown());

    let rt_ctx = runtime_ctx_with(ShellSettings::default());
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::OpenWindow(WindowSurfaceKind::Monitor {
                tab: Some("processes".to_owned()),
            }),
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(SysmonHandledCommand::Open {
            tab: Some(MonitorTab::Processes),
            force_new: false,
        })
    );

    assert_eq!(
        registry.dispatch_command(
            &AppCommand::CloseWindow(WindowSurfaceKind::Monitor { tab: None }),
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(SysmonHandledCommand::Close)
    );

    // SyncSettings must update SysmonFeature AND continue to downstream features.
    let mut updated = ShellSettings {
        show_cpu: true,
        show_memory: true,
        ..ShellSettings::default()
    };
    updated.preferences.nano_monitor.sample_interval_ms = 500;
    updated.preferences.nano_monitor.governor_enabled = true;
    let _ = registry.dispatch_command(&AppCommand::SyncSettings(Arc::new(updated)), &rt_ctx);
    assert_eq!(feature.latest_preferences().sample_interval_ms, 500);
    assert!(feature.latest_preferences().governor_enabled);
    assert!(feature.is_menubar_telemetry_enabled());
    assert_eq!(downstream_syncs.load(Ordering::SeqCst), 1);

    // Custom feature commands
    for (verb, payload, expected) in [
        (SYSMON_VERB_REFRESH, "", SysmonHandledCommand::Refresh),
        (
            SYSMON_VERB_OPEN_NEW,
            "ports",
            SysmonHandledCommand::Open {
                tab: Some(MonitorTab::Ports),
                force_new: true,
            },
        ),
        (
            SYSMON_VERB_SET_MENUBAR_TELEMETRY,
            "false",
            SysmonHandledCommand::SetMenuBarTelemetry(false),
        ),
        (
            SYSMON_VERB_TOGGLE_MENUBAR_TELEMETRY,
            "",
            SysmonHandledCommand::SetMenuBarTelemetry(true),
        ),
        (
            SYSMON_VERB_EXPORT_AUDIT,
            "",
            SysmonHandledCommand::ExportAudit,
        ),
        (
            SYSMON_VERB_RESTORE_TASKMGR,
            "",
            SysmonHandledCommand::RestoreTaskMgr,
        ),
        (
            SYSMON_VERB_LAUNCH_NATIVE_TASKMGR,
            "",
            SysmonHandledCommand::LaunchNativeTaskMgr,
        ),
        (SYSMON_VERB_SET_IFEO, "true", SysmonHandledCommand::SetIfeo(true)),
        (
            SYSMON_VERB_SET_ADMIN_AUTH,
            "false",
            SysmonHandledCommand::SetAdminAuth(false),
        ),
    ] {
        assert_eq!(
            registry.dispatch_command(
                &AppCommand::Custom {
                    feature: SYSMON_FEATURE_ID,
                    verb: verb.to_owned(),
                    payload: payload.to_owned(),
                },
                &rt_ctx,
            ),
            CommandHandled::Handled,
            "verb `{verb}` must be handled"
        );
        assert_eq!(feature.last_handled_command(), Some(expected));
    }

    // Unrelated feature commands are ignored.
    assert_eq!(
        registry.dispatch_command(&AppCommand::DismissPopover, &rt_ctx),
        CommandHandled::Ignored
    );

    // shutdown_all deterministically shuts down and releases strong host + MonitorServiceController.
    registry.shutdown_all();
    assert!(!feature.is_initialized());
    assert!(feature.is_shutdown());
    assert!(feature.host().is_none());
    assert!(feature.service_controller().is_none());
}

#[test]
fn menubar_cluster_provider_renders_light_dark_rt_and_hides_when_disabled_or_unpopulated() {
    let feature = Arc::new(SysmonFeature::detached());
    let registry = FeatureRegistry::new();
    registry
        .register_menubar_provider(
            SYSMON_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn MenuBarClusterProvider>,
        )
        .expect("register menubar provider");

    assert_eq!(feature.slot_id(), SYSMON_MENUBAR_SLOT_ID);
    assert_eq!(feature.side(), MenuBarClusterSide::Trailing);

    let dark_ctx = MenuBarRenderCtx::new(UiLocale::ZhCn, true, false, false, 28.0, 1.0);
    // Disabled + unpopulated -> hidden (`None`).
    assert!(registry.render_menubar_pills(&dark_ctx).is_empty());

    // Enabled but still unpopulated -> hidden (`None`).
    let rev0 = feature.revision();
    feature.set_menubar_telemetry_enabled(true);
    let rev1 = feature.revision();
    assert!(rev1 > rev0);
    assert!(registry.render_menubar_pills(&dark_ctx).is_empty());

    // Publish a live telemetry sample -> visible with strictly increasing revision.
    let published = feature.publish_telemetry(sample_snapshot(41.6, 67.2));
    assert_eq!(published.revision, 1);
    let rev2 = feature.revision();
    assert!(rev2 > rev1);

    struct PillHarness {
        feature: Arc<SysmonFeature>,
        ctx: MenuBarRenderCtx,
    }

    fn render_pill_harness(st: &PillHarness, _cx: &mut rune::Cx<PillHarness>) -> rune::El {
        st.feature
            .render_pill(&st.ctx)
            .expect("pill element present")
    }

    // Verify rendering across Dark, Light, Light-Wallpaper, and Reduce Transparency modes.
    let variants = [
        ("dark", true, false, false),
        ("light", false, false, true),
        ("rt-dark", true, true, false),
        ("rt-light", false, true, false),
    ];
    for (name, dark, rt_mode, light_wp) in variants {
        let dispatched = Arc::new(Mutex::new(Vec::<AppCommand>::new()));
        let sink = Arc::clone(&dispatched);
        let ctx = MenuBarRenderCtx::new(UiLocale::EnUs, dark, rt_mode, light_wp, 28.0, 1.25)
            .with_dispatcher(Arc::new(move |cmd| {
                sink.lock().unwrap().push(cmd);
                Ok(())
            }));
        let pills = registry.render_menubar_pills(&ctx);
        assert_eq!(pills.len(), 1, "pill must render in {name} mode");
        assert_eq!(pills[0].slot_id, SYSMON_MENUBAR_SLOT_ID);
        assert_eq!(pills[0].revision, rev2);

        let harness = PillHarness {
            feature: Arc::clone(&feature),
            ctx: ctx.clone(),
        };
        let mut rt = Runtime::new(
            harness,
            render_pill_harness,
            (260.0, 28.0),
            Env::new(dark, 1.0),
        );
        rt.frame(0.0);
        assert!(
            rt.find(SYSMON_MENUBAR_PILL_KEY).is_some(),
            "expected key `{SYSMON_MENUBAR_PILL_KEY}` in {name} mode"
        );
        assert!(rt.find("sysmon-menubar-pill-cpu").is_some());
        assert!(rt.find("sysmon-menubar-pill-ram").is_some());
        rt.click(SYSMON_MENUBAR_PILL_KEY);
        assert_eq!(
            dispatched.lock().unwrap().as_slice(),
            &[AppCommand::OpenWindow(WindowSurfaceKind::Monitor {
                tab: Some("overview".to_owned()),
            })]
        );
    }

    // Disabling hides the pill again and bumps revision.
    feature.set_menubar_telemetry_enabled(false);
    let rev3 = feature.revision();
    assert!(rev3 > rev2);
    assert!(registry.render_menubar_pills(&dark_ctx).is_empty());
}

#[test]
fn telemetry_snapshot_pub_sub_broadcasts_live_samples_to_subscribers_and_readers() {
    let (_spec, host) = build_monitor_window(
        Arc::new(HeadlessSysmonBridge),
        SysmonWindowBuildOptions {
            visible: false,
            open_on_start: false,
        },
    );
    let feature = SysmonFeature::new(host.clone());
    assert!(!feature.latest_telemetry().is_populated());

    let observed_rev = Arc::new(AtomicU64::new(0));
    let observed_cpu = Arc::new(Mutex::new(0.0_f32));
    let rev_cb = Arc::clone(&observed_rev);
    let cpu_cb = Arc::clone(&observed_cpu);
    feature.subscribe_telemetry(Arc::new(move |snap| {
        rev_cb.store(snap.revision, Ordering::Release);
        *cpu_cb.lock().unwrap() = snap.cpu_percent;
    }));

    let s1 = feature.publish_telemetry(sample_snapshot(28.5, 52.0));
    assert_eq!(s1.revision, 1);
    assert_eq!(observed_rev.load(Ordering::Acquire), 1);
    assert!((*observed_cpu.lock().unwrap() - 28.5).abs() < 0.01);
    assert_eq!(host.latest_telemetry().revision, 1);

    let s2 = host.publish_telemetry(sample_snapshot(76.0, 81.5));
    assert_eq!(s2.revision, 2);
    assert_eq!(feature.latest_telemetry().revision, 2);
    assert!((feature.latest_telemetry().memory_percent - 81.5).abs() < 0.01);
    assert_eq!(observed_rev.load(Ordering::Acquire), 2);
}

#[test]
fn settings_contributor_renders_four_locales_and_both_pages_across_themes() {
    let feature = Arc::new(SysmonFeature::detached());
    let registry = FeatureRegistry::new();
    registry
        .register_settings_contributor(
            SYSMON_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register settings contributor");

    assert_eq!(feature.group(), SettingsGroup::System);
    assert!(feature.owns_page(SYSMON_SETTINGS_PAGE_GENERAL));
    assert!(feature.owns_page(SYSMON_SETTINGS_PAGE_GOVERNOR));
    assert!(!feature.owns_page("unknown.page"));

    let mut settings = ShellSettings::default();
    settings.preferences.nano_monitor = NanoMonitorPreferences {
        governor_enabled: true,
        governor_dry_run: false,
        governor_cpu_threshold: 80,
        app_rules: vec![ProcessRuleEntry {
            process_name: "indexer.exe".to_owned(),
            action: ProcessRuleAction::EcoQos,
            affinity_mask: Some(0xF0),
            enabled: true,
        }],
        ..NanoMonitorPreferences::default()
    };
    let settings = Arc::new(settings);

    struct SettingsHarness {
        registry: Arc<FeatureRegistry>,
        page_id: String,
        ctx: SettingsRenderCtx,
    }

    fn render_settings_harness(st: &SettingsHarness, _cx: &mut rune::Cx<SettingsHarness>) -> rune::El {
        st.registry
            .render_settings_page(&st.page_id, &st.ctx)
            .expect("rendered settings page")
    }

    let registry = Arc::new(registry);
    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let nav = registry.settings_nav_items(locale);
        assert_eq!(nav.len(), 2);
        assert_eq!(nav[0].page_id, SYSMON_SETTINGS_PAGE_GENERAL);
        assert_eq!(nav[1].page_id, SYSMON_SETTINGS_PAGE_GOVERNOR);
        assert!(!nav[0].title.is_empty());
        assert!(!nav[1].title.is_empty());
        assert!(!nav[0].keywords.is_empty());

        for (dark, rt_mode) in [(true, false), (false, false), (true, true)] {
            let ctx = SettingsRenderCtx::new(
                Arc::clone(&settings),
                locale,
                dark,
                rt_mode,
                false,
                640.0,
            );
            for (page_id, expected_key) in [
                (SYSMON_SETTINGS_PAGE_GENERAL, "feat-sysmon-settings-general"),
                (
                    SYSMON_SETTINGS_PAGE_GOVERNOR,
                    "feat-sysmon-settings-governor",
                ),
            ] {
                let harness = SettingsHarness {
                    registry: Arc::clone(&registry),
                    page_id: page_id.to_owned(),
                    ctx: ctx.clone(),
                };
                let mut rt = Runtime::new(
                    harness,
                    render_settings_harness,
                    (640.0, 520.0),
                    Env::new(dark, 1.0),
                );
                rt.frame(0.0);
                assert!(
                    rt.find(expected_key).is_some(),
                    "expected `{expected_key}` for {locale:?} dark={dark} rt={rt_mode}"
                );
            }
        }
    }
}

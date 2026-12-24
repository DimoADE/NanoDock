//! Unit tests for [`ArchiveFeature`]'s Layer 2 microkernel contracts (`ShellFeature`,
//! `SettingsContributor`, and `FeatureRegistry` end-to-end registration, dispatch, settings
//! broadcast, 4-locale page rendering, and reverse-order shutdown).

use std::sync::Arc;

use nano_config::{NanoArchivePreferences, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRegistry, FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsRenderCtx,
    ShellFeature, WindowSurfaceKind,
};
use rune::{Env, Runtime};

use crate::feature::{
    ARCHIVE_FEATURE_ID, ARCHIVE_SETTINGS_PAGE_ASSOCIATION, ARCHIVE_SETTINGS_PAGE_GENERAL,
    ArchiveFeature,
};
use crate::host::{ArchiveHostBridge, ArchiveWindowBuildOptions, build_archive_windows};

struct HeadlessTestBridge {
    prefs: NanoArchivePreferences,
}

impl ArchiveHostBridge for HeadlessTestBridge {
    fn archive_preferences(&self) -> NanoArchivePreferences {
        self.prefs.clone()
    }

    fn is_headless(&self) -> bool {
        true
    }
}

fn default_init_ctx() -> FeatureInitCtx {
    FeatureInitCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::ZhCn,
        Arc::new(DisplayTopology::default()),
    )
}

#[test]
fn archive_feature_registers_inits_dispatches_commands_and_shuts_down_cleanly() {
    let bridge = Arc::new(HeadlessTestBridge {
        prefs: NanoArchivePreferences {
            open_dest_after_extract: false,
            ..Default::default()
        },
    });
    let (_specs, host) = build_archive_windows(
        bridge,
        ArchiveWindowBuildOptions {
            headless: true,
            ..Default::default()
        },
    );
    let feature = Arc::new(ArchiveFeature::new(host.clone()));
    assert_eq!(feature.id(), ARCHIVE_FEATURE_ID);
    assert!(!feature.is_initialized());

    let registry = FeatureRegistry::new();
    registry
        .register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>)
        .expect("register ArchiveFeature");
    assert_eq!(
        registry.register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>),
        Err(FeatureError::AlreadyRegistered(ARCHIVE_FEATURE_ID))
    );

    let init_ctx = default_init_ctx();
    registry.init_all(&init_ctx).expect("init_all succeeds");
    assert!(feature.is_initialized());
    assert!(
        !host.has_live_ipc_server(),
        "headless host must never spawn a Win32 IPC window during init"
    );

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);

    // 1. OpenWindow & CloseWindow targeting Archive are handled.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::OpenWindow(WindowSurfaceKind::Archive { path: None }),
            &rt_ctx
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::CloseWindow(WindowSurfaceKind::Archive { path: None }),
            &rt_ctx
        ),
        CommandHandled::Handled
    );

    // 2. Unrelated window surfaces are ignored.
    assert_eq!(
        registry.dispatch_command(&AppCommand::OpenWindow(WindowSurfaceKind::Spotlight), &rt_ctx),
        CommandHandled::Ignored
    );

    // 3. Custom verbs targeting `feat.archive` (`extract`, `compress`, `test`, `smart_extract`).
    for (verb, payload) in [
        ("extract", ""),
        ("compress", r#"{"sources":[],"wizard":true}"#),
        ("test", ""),
        ("smart_extract", ""),
    ] {
        let cmd = AppCommand::Custom {
            feature: ARCHIVE_FEATURE_ID,
            verb: verb.to_owned(),
            payload: payload.to_owned(),
        };
        assert_eq!(
            registry.dispatch_command(&cmd, &rt_ctx),
            CommandHandled::Handled,
            "verb `{verb}` must be handled by ArchiveFeature"
        );
    }

    // 4. Unknown verb or different feature ID returns Ignored.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: ARCHIVE_FEATURE_ID,
                verb: "unknown_verb".to_owned(),
                payload: String::new(),
            },
            &rt_ctx
        ),
        CommandHandled::Ignored
    );
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: FeatureId::new("feat.other"),
                verb: "extract".to_owned(),
                payload: String::new(),
            },
            &rt_ctx
        ),
        CommandHandled::Ignored
    );

    // 5. Settings broadcast propagates into ArchiveFeature snapshot.
    let mut updated = ShellSettings::default();
    updated.preferences.archive.max_parallel_tasks = 3;
    updated.preferences.archive.default_create_format = 1;
    let updated_arc = Arc::new(updated);
    registry.broadcast_settings(&updated_arc);
    assert_eq!(
        feature
            .latest_settings()
            .preferences
            .archive
            .max_parallel_tasks,
        3
    );

    // 6. Reverse-order shutdown tears down feature cleanly.
    registry.shutdown_all();
    assert!(!feature.is_initialized());
    assert!(!host.has_live_ipc_server());
}

#[test]
fn archive_settings_contributor_exposes_four_locales_and_renders_all_themes() {
    let feature = Arc::new(ArchiveFeature::detached());
    assert_eq!(feature.group(), SettingsGroup::Productivity);
    assert!(feature.owns_page(ARCHIVE_SETTINGS_PAGE_GENERAL));
    assert!(feature.owns_page(ARCHIVE_SETTINGS_PAGE_ASSOCIATION));
    assert!(!feature.owns_page("unrelated.page"));

    let registry = FeatureRegistry::new();
    registry
        .register_settings_contributor(
            ARCHIVE_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register ArchiveFeature settings contributor");

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let items = registry.settings_nav_items(locale);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].page_id, ARCHIVE_SETTINGS_PAGE_GENERAL);
        assert_eq!(items[1].page_id, ARCHIVE_SETTINGS_PAGE_ASSOCIATION);
        assert_eq!(items[0].group, SettingsGroup::Productivity);
        assert!(!items[0].title.is_empty());
        assert!(!items[1].title.is_empty());
        assert!(!items[0].keywords.is_empty());
    }

    struct SettingsHarness {
        feature: Arc<ArchiveFeature>,
        page_id: &'static str,
        ctx: SettingsRenderCtx,
    }

    fn render_settings_harness(
        st: &SettingsHarness,
        _cx: &mut rune::Cx<SettingsHarness>,
    ) -> rune::El {
        st.feature.render_page(st.page_id, &st.ctx)
    }

    let settings = Arc::new(ShellSettings::default());
    for (dark, reduce_tp) in [(false, false), (true, false), (true, true)] {
        for page_id in [
            ARCHIVE_SETTINGS_PAGE_GENERAL,
            ARCHIVE_SETTINGS_PAGE_ASSOCIATION,
        ] {
            let ctx = SettingsRenderCtx::new(
                Arc::clone(&settings),
                UiLocale::ZhCn,
                dark,
                reduce_tp,
                false,
                640.0,
            );
            assert!(
                registry.render_settings_page(page_id, &ctx).is_some(),
                "owned archive settings page `{page_id}` must render via FeatureRegistry"
            );
            let mut rt = Runtime::new(
                SettingsHarness {
                    feature: Arc::clone(&feature),
                    page_id,
                    ctx,
                },
                render_settings_harness,
                (640.0, 480.0),
                Env::new(dark, 1.0),
            );
            rt.frame(0.0);
            let expected_key = if page_id == ARCHIVE_SETTINGS_PAGE_GENERAL {
                "feat-archive-settings-general"
            } else {
                "feat-archive-settings-association"
            };
            assert!(
                rt.find(expected_key).is_some(),
                "rendered page `{page_id}` must expose root key `{expected_key}`"
            );
        }
    }
}

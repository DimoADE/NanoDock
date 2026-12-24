//! Unit tests covering [`AppMgrFeature`], [`ShellFeature`], [`SettingsContributor`],
//! [`FeatureRegistry`] integration, and controller delegation.

use std::sync::{Arc, Mutex};

use nano_config::{NanoAppManagerPreferences, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureId, FeatureInitCtx, FeatureRegistry,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{Env, Runtime};

use crate::feature::{
    APPMGR_FEATURE_ID, APPMGR_SETTINGS_PAGE_ID, APPMGR_VERB_REFRESH, APPMGR_VERB_UNINSTALL,
    AppMgrFeature, AppMgrHandledCommand,
};
use crate::host::{AppMgrFocusRequest, AppMgrLaunchConfig, build_app_and_controller};

fn init_ctx_with_settings(settings: ShellSettings, locale: UiLocale) -> FeatureInitCtx {
    FeatureInitCtx::new(
        Arc::new(settings),
        locale,
        Arc::new(DisplayTopology::default()),
    )
}

#[test]
fn appmgr_feature_registers_in_registry_and_handles_lifecycle_and_commands() {
    let registry = FeatureRegistry::new();
    let feature = Arc::new(AppMgrFeature::new());
    assert_eq!(feature.id(), FeatureId::new("feat.appmgr"));
    assert!(!feature.is_initialized());
    assert!(!feature.is_shutdown());

    registry
        .register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>)
        .expect("register AppMgrFeature");
    registry
        .register_settings_contributor(
            APPMGR_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register AppMgrFeature as SettingsContributor");

    let mut initial_settings = ShellSettings::default();
    initial_settings.preferences.app_manager.quarantine_retention_days = 45;
    let init_ctx = init_ctx_with_settings(initial_settings, UiLocale::ZhCn);
    registry.init_all(&init_ctx).expect("init_all");
    assert!(feature.is_initialized());
    assert_eq!(feature.latest_preferences().quarantine_retention_days, 45);

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);

    // 1. OpenWindow(AppManager) with focus_app_id -> Handled.
    let open_cmd = AppCommand::OpenWindow(WindowSurfaceKind::AppManager {
        focus_app_id: Some("wechat".to_owned()),
    });
    assert_eq!(
        registry.dispatch_command(&open_cmd, &rt_ctx),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(AppMgrHandledCommand::Open {
            focus: Some(AppMgrFocusRequest::from_query("wechat")),
        })
    );

    // 2. Custom { feature: "feat.appmgr", verb: "uninstall", payload } -> Handled (JSON payload).
    let json_payload = serde_json::to_string(&AppMgrFocusRequest {
        title: "Visual Studio Code".into(),
        app_id: Some("win32:vscode".into()),
        exe_path: None,
        aumid: None,
    })
    .expect("serialize focus request");
    let uninstall_cmd = AppCommand::Custom {
        feature: APPMGR_FEATURE_ID,
        verb: APPMGR_VERB_UNINSTALL.to_owned(),
        payload: json_payload,
    };
    assert_eq!(
        registry.dispatch_command(&uninstall_cmd, &rt_ctx),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(AppMgrHandledCommand::Uninstall {
            focus: Some(AppMgrFocusRequest {
                title: "Visual Studio Code".into(),
                app_id: Some("win32:vscode".into()),
                exe_path: None,
                aumid: None,
            }),
        })
    );

    // 3. Custom { feature: "feat.appmgr", verb: "refresh", payload: "" } -> Handled.
    let refresh_cmd = AppCommand::Custom {
        feature: APPMGR_FEATURE_ID,
        verb: APPMGR_VERB_REFRESH.to_owned(),
        payload: String::new(),
    };
    assert_eq!(
        registry.dispatch_command(&refresh_cmd, &rt_ctx),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(AppMgrHandledCommand::Refresh)
    );

    // 4. Unknown verb & unrelated commands must be Ignored.
    let unknown_verb = AppCommand::Custom {
        feature: APPMGR_FEATURE_ID,
        verb: "unknown_verb".to_owned(),
        payload: String::new(),
    };
    assert_eq!(
        registry.dispatch_command(&unknown_verb, &rt_ctx),
        CommandHandled::Ignored
    );
    let other_window = AppCommand::OpenWindow(WindowSurfaceKind::Settings { page: None });
    assert_eq!(
        registry.dispatch_command(&other_window, &rt_ctx),
        CommandHandled::Ignored
    );

    // 5. on_settings_changed updates snapshot cleanly.
    let mut updated = ShellSettings::default();
    updated.preferences.app_manager.auto_quarantine_before_delete = false;
    updated.preferences.app_manager.default_sort = 2;
    registry.broadcast_settings(&Arc::new(updated));
    assert!(!feature.latest_preferences().auto_quarantine_before_delete);
    assert_eq!(feature.latest_preferences().default_sort, 2);

    // 6. shutdown tears down cleanly.
    registry.shutdown_all();
    assert!(feature.is_shutdown());
}

#[test]
fn settings_contributor_exposes_four_locale_nav_items_and_renders_page_cleanly() {
    let registry = Arc::new(FeatureRegistry::new());
    let feature = Arc::new(AppMgrFeature::new());
    assert_eq!(feature.group(), SettingsGroup::Productivity);
    assert!(feature.owns_page(APPMGR_SETTINGS_PAGE_ID));
    assert!(!feature.owns_page("unrelated.page"));

    registry
        .register_settings_contributor(
            APPMGR_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register settings contributor");

    // Verify all 4 locales produce localized navigation metadata.
    let cn = registry.settings_nav_items(UiLocale::ZhCn);
    let tw = registry.settings_nav_items(UiLocale::ZhTw);
    let hk = registry.settings_nav_items(UiLocale::ZhHk);
    let en = registry.settings_nav_items(UiLocale::EnUs);
    assert_eq!(cn.len(), 1);
    assert_eq!(cn[0].page_id, APPMGR_SETTINGS_PAGE_ID);
    assert_eq!(cn[0].group, SettingsGroup::Productivity);
    assert_eq!(cn[0].title, "应用管理");
    assert_eq!(tw[0].title, "應用程式管理");
    assert_eq!(hk[0].title, "應用程式管理");
    assert_eq!(en[0].title, "App Manager");
    assert!(
        en[0].title
            .chars()
            .all(|c| !('\u{4E00}'..='\u{9FFF}').contains(&c))
    );
    assert!(
        en[0]
            .subtitle
            .as_deref()
            .is_some_and(|s| s.chars().all(|c| !('\u{4E00}'..='\u{9FFF}').contains(&c)))
    );

    // Render settings page inside a state-agnostic Rune Runtime<()> across all 3 visual modes.
    let dispatched = Arc::new(Mutex::new(Vec::<AppCommand>::new()));
    struct SettingsHarness {
        registry: Arc<FeatureRegistry>,
        ctx: SettingsRenderCtx,
    }

    fn render_settings_harness(st: &SettingsHarness, _cx: &mut rune::Cx<SettingsHarness>) -> rune::El {
        st.registry
            .render_settings_page(APPMGR_SETTINGS_PAGE_ID, &st.ctx)
            .expect("rendered settings page")
    }

    let dispatched_sink = Arc::clone(&dispatched);
    let settings = Arc::new(ShellSettings::default());
    for (dark, rt_mode) in [(false, false), (true, false), (true, true)] {
        let render_ctx = SettingsRenderCtx::new(
            Arc::clone(&settings),
            UiLocale::EnUs,
            dark,
            rt_mode,
            false,
            720.0,
        )
        .with_dispatcher(Arc::new({
            let sink = Arc::clone(&dispatched_sink);
            move |cmd| {
                sink.lock().unwrap().push(cmd);
                Ok(())
            }
        }));
        let harness = SettingsHarness {
            registry: Arc::clone(&registry),
            ctx: render_ctx.clone(),
        };
        let mut rt = Runtime::new(
            harness,
            render_settings_harness,
            (720.0, 560.0),
            Env::new(dark, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("feat-appmgr-settings-page").is_some());
        assert!(rt.find("feat-appmgr-settings-open-btn").is_some());
        assert!(rt.find("feat-appmgr-settings-card").is_some());
        render_ctx
            .emit(AppCommand::OpenWindow(WindowSurfaceKind::AppManager {
                focus_app_id: None,
            }))
            .expect("emit command through render ctx");
    }
    assert_eq!(dispatched.lock().unwrap().len(), 3);
    assert!(
        registry
            .render_settings_page(
                "missing.page",
                &SettingsRenderCtx::new(settings, UiLocale::EnUs, false, false, false, 720.0),
            )
            .is_none()
    );
}

#[test]
fn attached_headless_controller_receives_settings_and_shutdown() {
    let (_app, controller) = build_app_and_controller(
        None,
        AppMgrLaunchConfig {
            prefs: NanoAppManagerPreferences::default(),
            locale: UiLocale::EnUs,
            dark: true,
            headless: true,
            ..Default::default()
        },
    );
    let feature = AppMgrFeature::with_controller(Arc::downgrade(&controller));

    let mut updated = ShellSettings::default();
    updated.preferences.app_manager.quarantine_retention_days = 60;
    feature.on_settings_changed(&Arc::new(updated));
    assert_eq!(feature.latest_preferences().quarantine_retention_days, 60);

    feature.shutdown();
    assert!(feature.is_shutdown());
    assert!(!controller.lock().unwrap().is_open());
}

//! Layer 2 microkernel contract tests for [`crate::WidgetsFeature`]:
//! `FeatureRegistry` registration/deduplication, `init_all`, command dispatch, settings sync,
//! 4-locale Settings navigation & rendering via `rune::Runtime`, typed `WidgetsHostHandle`
//! lifecycle, and reverse-order `shutdown_all`.

use std::sync::{Arc, Mutex};

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureInitCtx, FeatureRegistry,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{Env, Runtime};
use shell_widget_ir::WidgetAppearancePolicy;

use crate::feature::{
    WIDGETS_FEATURE_ID, WIDGETS_SETTINGS_PAGE_GENERAL, WIDGETS_VERB_OPEN_GALLERY,
    WIDGETS_VERB_OPEN_ISLAND_STUDIO, WIDGETS_VERB_OPEN_WORKSHOP, WIDGETS_VERB_POPULATE_EMPTY,
    WIDGETS_VERB_RELOAD_ALL, WIDGETS_VERB_SET_APPEARANCE_POLICY, WIDGETS_VERB_SYNC_ISLAND_MOUNTS,
    WIDGETS_VERB_TOGGLE_DESKTOP, WIDGETS_VERB_TOGGLE_DEV_MODE, WidgetsFeature,
    WidgetsHandledCommand,
};
use crate::host::{
    DesktopWidgetsInitLayout, NoopWidgetsHostBridge, init_desktop_widgets_surface,
};

#[test]
fn feature_registry_lifecycle_command_routing_and_shutdown() {
    let registry = FeatureRegistry::new();
    let feat = Arc::new(WidgetsFeature::detached());
    assert!(
        registry
            .register_feature(Arc::clone(&feat) as Arc<dyn ShellFeature>)
            .is_ok()
    );
    assert!(matches!(
        registry.register_feature(Arc::clone(&feat) as Arc<dyn ShellFeature>),
        Err(FeatureError::AlreadyRegistered(id)) if id == WIDGETS_FEATURE_ID
    ));
    assert!(
        registry
            .register_settings_contributor(
                WIDGETS_FEATURE_ID,
                Arc::clone(&feat) as Arc<dyn SettingsContributor>,
            )
            .is_ok()
    );

    let settings = Arc::new(ShellSettings::default());
    let topology = Arc::new(DisplayTopology {
        generation: 3,
        displays: Vec::new(),
    });
    let init_ctx =
        FeatureInitCtx::new(Arc::clone(&settings), UiLocale::ZhCn, Arc::clone(&topology));
    registry.init_all(&init_ctx).expect("init_all");
    assert!(feat.is_initialized());
    assert_eq!(feat.latest_topology().generation, 3);

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::OpenWindow(WindowSurfaceKind::WidgetGallery),
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feat.last_handled_command(),
        Some(WidgetsHandledCommand::OpenGallery { nc: false })
    );

    for (verb, payload, expected) in [
        (
            WIDGETS_VERB_OPEN_GALLERY,
            "nc",
            WidgetsHandledCommand::OpenGallery { nc: true },
        ),
        (
            WIDGETS_VERB_OPEN_WORKSHOP,
            "",
            WidgetsHandledCommand::OpenWorkshop,
        ),
        (
            WIDGETS_VERB_OPEN_ISLAND_STUDIO,
            "",
            WidgetsHandledCommand::OpenIslandStudio,
        ),
        (
            WIDGETS_VERB_TOGGLE_DESKTOP,
            "",
            WidgetsHandledCommand::ToggleDesktop { show: false },
        ),
        (
            WIDGETS_VERB_TOGGLE_DEV_MODE,
            "",
            WidgetsHandledCommand::ToggleDevMode { dev_mode: true },
        ),
        (
            WIDGETS_VERB_RELOAD_ALL,
            "",
            WidgetsHandledCommand::ReloadAll,
        ),
        (
            WIDGETS_VERB_SYNC_ISLAND_MOUNTS,
            "",
            WidgetsHandledCommand::SyncIslandMounts,
        ),
        (
            WIDGETS_VERB_SET_APPEARANCE_POLICY,
            "tinted",
            WidgetsHandledCommand::SetAppearancePolicy(WidgetAppearancePolicy::AlwaysTinted),
        ),
        (
            WIDGETS_VERB_POPULATE_EMPTY,
            "",
            WidgetsHandledCommand::PopulateEmptyDesktop,
        ),
    ] {
        assert_eq!(
            registry.dispatch_command(
                &AppCommand::Custom {
                    feature: WIDGETS_FEATURE_ID,
                    verb: verb.to_owned(),
                    payload: payload.to_owned(),
                },
                &rt_ctx,
            ),
            CommandHandled::Handled
        );
        assert_eq!(feat.last_handled_command(), Some(expected));
    }

    assert_eq!(
        feat.summary().appearance_policy,
        WidgetAppearancePolicy::AlwaysTinted
    );
    assert!(feat.summary().dev_mode);
    assert!(!feat.summary().show_desktop_widgets);

    // ScreenshotYield broadcasts without short-circuiting other features.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::ScreenshotYield {
                active: true,
                target_hwnd: None,
            },
            &rt_ctx,
        ),
        CommandHandled::Ignored
    );
    assert_eq!(
        feat.last_handled_command(),
        Some(WidgetsHandledCommand::ScreenshotYield { active: true })
    );

    registry.shutdown_all();
    assert!(!feat.is_initialized());
    assert!(feat.is_shutdown());
}

#[test]
fn settings_contributor_renders_four_locales_and_emits_gallery_command() {
    let feat = WidgetsFeature::detached();
    assert_eq!(feat.group(), SettingsGroup::Desktop);
    assert!(feat.owns_page(WIDGETS_SETTINGS_PAGE_GENERAL));
    assert!(!feat.owns_page("files.general"));

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let items = feat.nav_items(locale);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].page_id, WIDGETS_SETTINGS_PAGE_GENERAL);
        if locale == UiLocale::EnUs {
            assert!(
                items[0].title.is_ascii(),
                "English title must not leak CJK characters: {}",
                items[0].title
            );
        }

        let emitted = Arc::new(Mutex::new(Vec::<AppCommand>::new()));
        let sink = Arc::clone(&emitted);
        let ctx = SettingsRenderCtx::new(
            Arc::new(ShellSettings::default()),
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
            feat: WidgetsFeature,
            ctx: SettingsRenderCtx,
        }
        fn render(h: &Harness, _cx: &mut rune::Cx<Harness>) -> rune::El {
            h.feat.render_page(WIDGETS_SETTINGS_PAGE_GENERAL, &h.ctx)
        }
        let mut rt = Runtime::new(
            Harness {
                feat: WidgetsFeature::detached(),
                ctx,
            },
            render,
            (640.0, 480.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt
            .find("feat-widgets-settings-open-gallery-btn")
            .expect("gallery button must render");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            emitted.lock().unwrap().as_slice(),
            &[AppCommand::OpenWindow(WindowSurfaceKind::WidgetGallery)]
        );
    }
}

#[test]
fn typed_host_handle_mounts_headless_widgets_without_dyn_any() {
    let (_app, _handle, host_handle) = init_desktop_widgets_surface(
        true,
        false,
        false,
        DesktopWidgetsInitLayout {
            monitor_origin_px: (0, 0),
            monitor_size_px: (1280, 800),
            dpi_scale: 1.0,
        },
        Arc::new(NoopWidgetsHostBridge),
    );
    let weak = host_handle.downgrade();
    assert!(weak.upgrade().is_some());

    let feat = WidgetsFeature::new(host_handle);
    assert!(feat.host().is_some());
    assert!(feat.summary().show_desktop_widgets);
    feat.shutdown();
    assert!(feat.is_shutdown());
}

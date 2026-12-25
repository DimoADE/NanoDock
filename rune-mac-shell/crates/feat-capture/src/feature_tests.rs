//! Contract and lifecycle unit tests for [`crate::feature::CaptureFeature`] and
//! [`crate::host::NanoShotController`] mounted against headless [`CaptureHostBridge`] doubles.

use std::sync::{Arc, Mutex};

use nano_config::{ShellSettings, ShortcutAction};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DisplayTopology, FeatureInitCtx, FeatureRegistry,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{Cx, El, Env, Runtime};

use crate::feature::{
    CAPTURE_FEATURE_ID, CAPTURE_SETTINGS_PAGE_GENERAL, CAPTURE_SETTINGS_PAGE_RECORDING,
    CAPTURE_VERB_CAPTURE, CAPTURE_VERB_CLEAR_HISTORY, CAPTURE_VERB_OPEN_HISTORY,
    CAPTURE_VERB_PIN_CLIPBOARD, CAPTURE_VERB_RESTORE_PIN, CAPTURE_VERB_TOGGLE_HISTORY,
    CAPTURE_VERB_TOGGLE_PINS, CaptureFeature, CaptureHandledCommand,
};
use crate::host::{CaptureHostBridge, NanoShotController, UiDispatcher};

#[derive(Default)]
struct RecordingBridge {
    emitted: Mutex<Vec<AppCommand>>,
    headless: bool,
}

impl CaptureHostBridge for RecordingBridge {
    fn is_headless(&self) -> bool {
        self.headless
    }

    fn emit_command(&self, cmd: AppCommand) {
        self.emitted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(cmd);
    }

    fn begin_pending_capture(&self) -> Option<Box<dyn Send + Sync>> {
        // Reject live OS screen grabbing inside isolated unit tests while still verifying
        // controller command routing and yield teardown deterministically.
        None
    }
}

fn make_ctx() -> (FeatureInitCtx, FeatureRuntimeCtx) {
    let settings = Arc::new(ShellSettings::default());
    let topology = Arc::new(DisplayTopology::default());
    let init = FeatureInitCtx::new(settings, UiLocale::ZhCn, topology);
    let rt = FeatureRuntimeCtx::from_init(&init);
    (init, rt)
}

#[test]
fn capture_feature_lifecycle_and_settings_sync() {
    let feature = CaptureFeature::detached();
    assert_eq!(feature.id(), CAPTURE_FEATURE_ID);
    assert!(!feature.is_initialized());
    assert!(!feature.is_shutdown());

    let (init_ctx, rt_ctx) = make_ctx();
    feature.init(&init_ctx).expect("init capture feature");
    assert!(feature.is_initialized());
    assert!(!feature.is_shutdown());

    let mut updated = ShellSettings::default();
    updated.preferences.shot.history_limit = 12;
    updated.preferences.shot.record_fps = 60;
    let updated_arc = Arc::new(updated);

    // Broadcast SyncSettings updates latest_preferences while returning Ignored so other
    // features in FeatureRegistry still receive the broadcast.
    let res = feature.handle_command(&AppCommand::SyncSettings(Arc::clone(&updated_arc)), &rt_ctx);
    assert_eq!(res, CommandHandled::Ignored);
    assert_eq!(
        feature.last_handled_command(),
        Some(CaptureHandledCommand::SyncSettings)
    );
    assert_eq!(feature.latest_preferences().history_limit, 12);
    assert_eq!(feature.latest_preferences().record_fps, 60);

    feature.shutdown();
    assert!(!feature.is_initialized());
    assert!(feature.is_shutdown());
}

#[test]
fn capture_feature_handles_window_shortcut_and_custom_commands() {
    let feature = CaptureFeature::detached();
    let (_init_ctx, rt_ctx) = make_ctx();

    let cases: &[(AppCommand, CommandHandled, Option<CaptureHandledCommand>)] = &[
        (
            AppCommand::OpenWindow(WindowSurfaceKind::ShotOverlay),
            CommandHandled::Handled,
            Some(CaptureHandledCommand::StartCapture),
        ),
        (
            AppCommand::CloseWindow(WindowSurfaceKind::ShotOverlay),
            CommandHandled::Handled,
            Some(CaptureHandledCommand::CloseOverlay),
        ),
        (
            AppCommand::OpenWindow(WindowSurfaceKind::ShotHistory),
            CommandHandled::Handled,
            Some(CaptureHandledCommand::OpenHistory),
        ),
        (
            AppCommand::CloseWindow(WindowSurfaceKind::ShotHistory),
            CommandHandled::Handled,
            Some(CaptureHandledCommand::CloseHistory),
        ),
        (
            AppCommand::ToggleWindow(WindowSurfaceKind::ShotHistory),
            CommandHandled::Handled,
            Some(CaptureHandledCommand::ToggleHistory),
        ),
        (
            AppCommand::TriggerShortcut {
                action: ShortcutAction::CaptureScreenshot,
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::StartCapture),
        ),
        (
            AppCommand::TriggerShortcut {
                action: ShortcutAction::OpenShotHistory,
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::ToggleHistory),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_CAPTURE.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::StartCapture),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_PIN_CLIPBOARD.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::PinClipboard),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_TOGGLE_PINS.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::TogglePinsVisibility),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_RESTORE_PIN.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::RestoreClosedPin),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_OPEN_HISTORY.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::OpenHistory),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_TOGGLE_HISTORY.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::ToggleHistory),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: CAPTURE_VERB_CLEAR_HISTORY.to_owned(),
                payload: String::new(),
            },
            CommandHandled::Handled,
            Some(CaptureHandledCommand::ClearHistory),
        ),
        (
            AppCommand::Custom {
                feature: CAPTURE_FEATURE_ID,
                verb: "unknown_verb".to_owned(),
                payload: String::new(),
            },
            CommandHandled::Ignored,
            None,
        ),
        (
            AppCommand::OpenWindow(WindowSurfaceKind::Spotlight),
            CommandHandled::Ignored,
            None,
        ),
    ];

    for (cmd, expected_handled, expected_trace) in cases {
        let got = feature.handle_command(cmd, &rt_ctx);
        assert_eq!(got, *expected_handled, "command={cmd:?}");
        if let Some(expected) = expected_trace {
            assert_eq!(feature.last_handled_command(), Some(*expected));
        }
    }
}

#[test]
fn capture_feature_attached_controller_emits_yield_off_on_close_overlay() {
    let bridge = Arc::new(RecordingBridge {
        emitted: Mutex::new(Vec::new()),
        headless: true,
    });
    let ui_dispatcher: UiDispatcher = Arc::new(|job| job());
    let controller = NanoShotController::new(Arc::clone(&bridge) as Arc<dyn CaptureHostBridge>, ui_dispatcher);
    let feature = CaptureFeature::new(controller);
    let (_init_ctx, rt_ctx) = make_ctx();

    let handled = feature.handle_command(
        &AppCommand::CloseWindow(WindowSurfaceKind::ShotOverlay),
        &rt_ctx,
    );
    assert_eq!(handled, CommandHandled::Handled);

    let cmds = bridge
        .emitted
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    assert!(cmds.contains(&AppCommand::ScreenshotYield {
        active: false,
        target_hwnd: None,
    }));

    feature.shutdown();
    assert!(feature.is_shutdown());
}

#[test]
fn capture_settings_contributor_supports_four_locales_and_renders_both_pages() {
    struct SettingsPagePreview {
        registry: Arc<FeatureRegistry>,
        page_id: &'static str,
        ctx: SettingsRenderCtx,
    }

    fn render_preview(state: &SettingsPagePreview, _cx: &mut Cx<SettingsPagePreview>) -> El {
        state
            .registry
            .render_settings_page(state.page_id, &state.ctx)
            .expect("capture settings page should render")
    }

    let registry = Arc::new(FeatureRegistry::new());
    let feature = Arc::new(CaptureFeature::detached());
    registry
        .register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>)
        .expect("register capture feature");
    registry
        .register_settings_contributor(
            CAPTURE_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register capture settings contributor");

    assert_eq!(feature.group(), SettingsGroup::Productivity);
    assert!(feature.owns_page(CAPTURE_SETTINGS_PAGE_GENERAL));
    assert!(feature.owns_page(CAPTURE_SETTINGS_PAGE_RECORDING));
    assert!(!feature.owns_page("capture.nonexistent"));

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let items = registry.settings_nav_items(locale);
        assert_eq!(items.len(), 2, "expected 2 nav items for {locale:?}");
        assert_eq!(items[0].page_id, CAPTURE_SETTINGS_PAGE_GENERAL);
        assert_eq!(items[1].page_id, CAPTURE_SETTINGS_PAGE_RECORDING);
        assert!(!items[0].title.is_empty());
        assert!(!items[1].title.is_empty());
        assert!(!items[0].keywords.is_empty());
        assert!(!items[1].keywords.is_empty());

        for (page_id, root_key, card_key) in [
            (
                CAPTURE_SETTINGS_PAGE_GENERAL,
                "feat-capture-settings-general",
                "feat-capture-settings-capture-card",
            ),
            (
                CAPTURE_SETTINGS_PAGE_RECORDING,
                "feat-capture-settings-recording",
                "feat-capture-settings-record-card",
            ),
        ] {
            for (dark, reduce_tp) in [(false, false), (true, false), (true, true)] {
                let ctx = SettingsRenderCtx::new(
                    Arc::new(ShellSettings::default()),
                    locale,
                    dark,
                    reduce_tp,
                    false,
                    580.0,
                );
                let preview = SettingsPagePreview {
                    registry: Arc::clone(&registry),
                    page_id,
                    ctx,
                };
                let mut rt = Runtime::new(
                    preview,
                    render_preview,
                    (580.0, 480.0),
                    Env::new(dark, 1.0),
                );
                rt.frame(0.0);
                let (root_rect, _) = rt
                    .presented(root_key)
                    .unwrap_or_else(|| panic!("expected root node {root_key} for {page_id} {locale:?}"));
                assert!(
                    root_rect[2] > 0.0 && root_rect[3] > 0.0,
                    "rendered settings root must have positive size for {page_id} {locale:?}: {root_rect:?}"
                );
                let (card_rect, _) = rt
                    .presented(card_key)
                    .unwrap_or_else(|| panic!("expected card node {card_key} for {page_id} {locale:?}"));
                assert!(
                    card_rect[2] > 0.0 && card_rect[3] > 0.0,
                    "rendered settings card must have positive size for {page_id} {locale:?}: {card_rect:?}"
                );
            }
        }
    }
}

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

struct ReentrantWidgetsBridge {
    hidden: Mutex<Vec<String>>,
    allow_screenshots: std::sync::atomic::AtomicBool,
    feature: std::sync::OnceLock<std::sync::Weak<WidgetsFeature>>,
    commit_calls: std::sync::atomic::AtomicUsize,
    rollback_calls: std::sync::atomic::AtomicUsize,
    reentrant_syncs: std::sync::atomic::AtomicUsize,
    wake_registered: std::sync::atomic::AtomicBool,
    handle_registered: std::sync::atomic::AtomicBool,
}

impl ReentrantWidgetsBridge {
    fn new(initial_hidden: Vec<String>, allow_screenshots: bool) -> Self {
        Self {
            hidden: Mutex::new(initial_hidden),
            allow_screenshots: std::sync::atomic::AtomicBool::new(allow_screenshots),
            feature: std::sync::OnceLock::new(),
            commit_calls: std::sync::atomic::AtomicUsize::new(0),
            rollback_calls: std::sync::atomic::AtomicUsize::new(0),
            reentrant_syncs: std::sync::atomic::AtomicUsize::new(0),
            wake_registered: std::sync::atomic::AtomicBool::new(false),
            handle_registered: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn notify_reentrant_settings(&self, hidden: Vec<String>) {
        use std::sync::atomic::Ordering;
        if let Some(feat) =
            std::sync::OnceLock::get(&self.feature).and_then(std::sync::Weak::upgrade)
        {
            self.reentrant_syncs.fetch_add(1, Ordering::AcqRel);
            let settings = ShellSettings {
                dock_allow_screenshots: self.allow_screenshots.load(Ordering::Acquire),
                hidden_notification_widgets: hidden,
                ..ShellSettings::default()
            };
            feat.on_settings_changed(&Arc::new(settings));
        }
    }
}

impl crate::host::WidgetsHostBridge for ReentrantWidgetsBridge {
    fn is_headless(&self) -> bool {
        true
    }
    fn locale(&self) -> UiLocale {
        UiLocale::ZhCn
    }
    fn effective_dark_theme(&self) -> bool {
        true
    }
    fn effective_reduce_transparency(&self) -> bool {
        false
    }
    fn effective_reduce_motion(&self) -> bool {
        false
    }
    fn active_foreground_hwnd(&self) -> isize {
        0
    }
    fn ui_font_family(&self) -> &'static str {
        "system-ui"
    }
    fn surface_style(&self) -> shell_ui::GlobalSurfaceStyle {
        shell_ui::GlobalSurfaceStyle::default()
    }
    fn allow_screenshots(&self) -> bool {
        self.allow_screenshots
            .load(std::sync::atomic::Ordering::Acquire)
    }
    fn hardware_telemetry_enabled(&self) -> bool {
        false
    }
    fn auto_widgets_enabled(&self) -> bool {
        false
    }
    fn tiled_sidebar(&self) -> bool {
        false
    }
    fn nano_monitor_enabled(&self) -> bool {
        false
    }
    fn files_enabled(&self) -> bool {
        false
    }
    fn hidden_notification_widgets(&self) -> Vec<String> {
        self.hidden.lock().unwrap().clone()
    }
    fn commit_hidden_notification_widgets(
        &self,
        next: Vec<String>,
    ) -> Result<Vec<String>, String> {
        self.commit_calls
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let prev = std::mem::replace(&mut *self.hidden.lock().unwrap(), next.clone());
        self.notify_reentrant_settings(next);
        Ok(prev)
    }
    fn rollback_hidden_notification_widgets(&self, prev: Vec<String>) -> Result<(), String> {
        self.rollback_calls
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        *self.hidden.lock().unwrap() = prev.clone();
        self.notify_reentrant_settings(prev);
        Ok(())
    }
    fn refresh_settings_window(&self) {}
    fn open_settings_page(&self, _page: usize) {}
    fn open_monitor_window(&self) {}
    fn open_files(&self, _dir: std::path::PathBuf) -> bool {
        false
    }
    fn primary_monitor_id(&self) -> isize {
        0
    }
    fn active_focus_monitor(&self) -> isize {
        0
    }
    fn current_monitor_descriptors(&self) -> Vec<shell_win32::DisplayDescriptor> {
        Vec::new()
    }
    fn monitor_at_point(&self, _sx: i32, _sy: i32) -> Option<shell_win32::DisplayDescriptor> {
        None
    }
    fn refresh_monitor_topology(&self, _displays: Vec<shell_win32::DisplayDescriptor>) {}
    fn mark_display_dirty(&self) {}
    fn set_widget_summary(&self, _summary: crate::host::WidgetRuntimeSummary) {}
    fn set_desktop_widgets_hwnd(&self, _hwnd: isize) {}
    fn set_desktop_widgets_surface_wake(
        &self,
        _wake: shell_compositor::DesktopWidgetsSurfaceWakeHandle,
    ) {
        self.wake_registered
            .store(true, std::sync::atomic::Ordering::Release);
    }
    fn set_desktop_widgets_handle(&self, _handle: rune::AppHandle<crate::DesktopWidgetsState>) {
        self.handle_registered
            .store(true, std::sync::atomic::Ordering::Release);
    }
    fn register_secondary_desktop_widgets_surface(
        &self,
        _monitor_id: isize,
        _wake: shell_compositor::DesktopWidgetsSurfaceWakeHandle,
        _handle: rune::AppHandle<crate::DesktopWidgetsState>,
        _hwnd: isize,
    ) {
    }
    fn unregister_secondary_desktop_widgets_surface(&self, _monitor_id: isize) {}
    fn desktop_widgets_surfaces_snapshot(&self) -> Vec<crate::host::WidgetSurfaceSnapshotEntry> {
        Vec::new()
    }
    fn is_notification_center_open(&self) -> bool {
        false
    }
    fn refresh_notification_center(&self) {}
    fn recent_notification_summaries(&self, _max: usize) -> Vec<(String, String)> {
        Vec::new()
    }
    fn active_popover_monitor_id(&self) -> Option<isize> {
        None
    }
    fn show_popover_on_monitor(
        &self,
        _source: crate::host::WidgetPopoverSource,
        _anchor: shell_compositor::PopoverAnchor,
        _monitor_id: Option<isize>,
        _content: shell_ui::PopoverContent,
        _keyboard_focusable: bool,
    ) {
    }
    fn close_popover(&self) {}
    fn set_popover_keyboard_focusable(&self, _focusable: bool) {}
    fn set_popover_dismiss_guard_override(&self, _override_on: bool) {}
    fn resume_popover_dismiss_guard_after_sheet(&self) {}
    fn is_screen_point_inside_popover_card(&self, _sx: i32, _sy: i32) -> bool {
        false
    }
    fn update_popover_state(
        &self,
        _edit: Box<dyn FnOnce(&mut shell_ui::PopoverState) -> bool + Send>,
    ) {
    }
    fn has_dedicated_gallery_window(&self) -> bool {
        false
    }
    fn is_gallery_window_visible(&self) -> bool {
        false
    }
    fn update_gallery_window(
        &self,
        _edit: Box<dyn FnOnce(&mut shell_ui::popover::gallery_window::Gallery, &mut rune::Tx) + Send>,
    ) {
    }
    fn present_gallery_window(&self) {}
    fn sample_network_kbps(&self) -> (u32, u32) {
        (0, 0)
    }
    fn connected_bluetooth_devices(&self) -> Vec<crate::host::WidgetBtDeviceSample> {
        Vec::new()
    }
    fn cached_system_status(&self) -> shell_win32::SystemStatus {
        NoopWidgetsHostBridge.cached_system_status()
    }
    fn cached_media_sample(&self) -> crate::host::WidgetMediaSample {
        crate::host::WidgetMediaSample::default()
    }
    fn apply_user_volume_input(&self, _scalar: f32, _show_hud: bool) {}
    fn apply_user_mute_toggle(&self) {}
    fn media_toggle_play_pause(&self) {}
    fn media_skip_next(&self) {}
    fn media_skip_previous(&self) {}
    fn island_preferences(&self) -> nano_config::NanoIslandPreferences {
        nano_config::NanoIslandPreferences::default()
    }
    fn apply_gallery_island_update(&self, _next: nano_config::NanoIslandPreferences) {}
    fn sync_island_widget_trees(&self) {}
    fn recall_all_detached_islands(&self) {}
    fn island_mail_account_summaries(&self) -> Vec<shell_island_core::MailAccountSummary> {
        Vec::new()
    }
    fn island_calendar_account_summaries(
        &self,
    ) -> Vec<shell_island_core::CalendarAccountSummary> {
        Vec::new()
    }
    fn island_ai_account_summaries(&self) -> Vec<shell_island_core::AiAccountSummary> {
        Vec::new()
    }
    fn dispatch_island_account_action(
        &self,
        _action: shell_ui::popover::gallery_island::GalleryIslandAction,
    ) -> Option<String> {
        None
    }
    fn run_on_ui_thread(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        task();
    }
    fn submit_mta(&self, task: Box<dyn FnOnce() + Send + 'static>) {
        let _ = std::thread::Builder::new()
            .name("widgets-test-mta".into())
            .spawn(task);
    }
}

#[test]
fn gallery_save_hidden_notification_widgets_reentrant_settings_sync_never_deadlocks() {
    use std::sync::atomic::Ordering;

    use shell_ui::popover::gallery_window::Item;
    use shell_widget_ir::WidgetSize;

    use crate::host::WidgetsHostBridge;

    let tmp_dir = std::env::temp_dir().join(format!(
        "feat-widgets-gallery-reentrant-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let layout_file = tmp_dir.join("layout.json");

    let bridge = Arc::new(ReentrantWidgetsBridge::new(
        vec!["builtin.weather".to_owned()],
        true,
    ));
    let bridge_dyn: Arc<dyn WidgetsHostBridge> = Arc::clone(&bridge) as _;
    let (_app, _handle, host_handle) = init_desktop_widgets_surface(
        true,
        false,
        false,
        DesktopWidgetsInitLayout {
            monitor_origin_px: (0, 0),
            monitor_size_px: (1280, 800),
            dpi_scale: 1.0,
        },
        Arc::clone(&bridge_dyn),
    );
    host_handle.lock().layout_path = layout_file.clone();

    let feat = Arc::new(WidgetsFeature::new(host_handle.clone()));
    let _ = bridge.feature.set(Arc::downgrade(&feat));

    // 1. Happy path: adding hidden NC widget commits hidden list & triggers synchronous
    //    `WidgetsFeature::on_settings_changed` without deadlocking on `widgets.lock()`.
    let gallery = host_handle.lock().gallery_snapshot(&bridge_dyn, true);
    let mut draft = gallery.draft.clone();
    draft.accessories.push(Item {
        existing: None,
        widget: "builtin.weather".to_owned(),
        size: WidgetSize::Small,
        name: "Weather".to_owned(),
    });
    let save_fn = gallery.save.expect("gallery save callback");
    save_fn(&draft).expect("gallery save must succeed without deadlock");
    assert!(bridge.hidden_notification_widgets().is_empty());
    assert_eq!(bridge.commit_calls.load(Ordering::Acquire), 1);
    assert_eq!(bridge.reentrant_syncs.load(Ordering::Acquire), 1);
    assert!(layout_file.exists());

    // 2. Rollback path: if `save_layout_atomic` fails (target path is a directory),
    //    `rollback_hidden_notification_widgets` runs unlocked and never deadlocks.
    let bad_dir = tmp_dir.join("unwritable_dir_as_file");
    std::fs::create_dir_all(&bad_dir).unwrap();
    *bridge.hidden.lock().unwrap() = vec!["builtin.clock".to_owned()];
    host_handle.lock().layout_path = bad_dir.clone();
    let gallery2 = host_handle.lock().gallery_snapshot(&bridge_dyn, true);
    let mut draft2 = gallery2.draft.clone();
    draft2.accessories.push(Item {
        existing: None,
        widget: "builtin.clock".to_owned(),
        size: WidgetSize::Small,
        name: "Clock".to_owned(),
    });
    let res = (gallery2.save.expect("gallery save callback"))(&draft2);
    assert!(res.is_err(), "saving over directory path must fail and rollback");
    assert_eq!(bridge.rollback_calls.load(Ordering::Acquire), 1);
    assert_eq!(
        bridge.hidden_notification_widgets(),
        vec!["builtin.clock".to_owned()]
    );

    // 3. Direct re-entrancy while `host_handle.lock()` is held must defer safely instead of deadlocking.
    let next_settings = ShellSettings {
        dock_allow_screenshots: false,
        ..ShellSettings::default()
    };
    {
        let _held = host_handle.lock();
        feat.on_settings_changed(&Arc::new(next_settings));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while host_handle.lock().allow_screenshots {
        assert!(
            std::time::Instant::now() < deadline,
            "deferred allow_screenshots update did not apply after releasing lock"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn screenshot_yield_preserves_user_allow_screenshots_false_and_initializes_from_bridge() {
    use std::sync::atomic::Ordering;

    let bridge = Arc::new(ReentrantWidgetsBridge::new(Vec::new(), false));
    let (_app, _handle, host_handle) = init_desktop_widgets_surface(
        true,
        false,
        false,
        DesktopWidgetsInitLayout {
            monitor_origin_px: (0, 0),
            monitor_size_px: (1280, 800),
            dpi_scale: 1.0,
        },
        Arc::clone(&bridge) as Arc<dyn crate::host::WidgetsHostBridge>,
    );
    assert!(
        !host_handle.lock().allow_screenshots,
        "init_desktop_widgets_surface must honor bridge.allow_screenshots() == false"
    );

    let feat = WidgetsFeature::new(host_handle.clone());
    let init_ctx = FeatureInitCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::ZhCn,
        Arc::new(DisplayTopology::default()),
    );
    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);

    feat.handle_command(
        &AppCommand::ScreenshotYield {
            active: true,
            target_hwnd: None,
        },
        &rt_ctx,
    );
    assert!(!host_handle.lock().allow_screenshots);

    // Ending screenshot yield must NOT overwrite user's `allow_screenshots == false` to `true`.
    feat.handle_command(
        &AppCommand::ScreenshotYield {
            active: false,
            target_hwnd: None,
        },
        &rt_ctx,
    );
    assert!(
        !host_handle.lock().allow_screenshots,
        "ScreenshotYield(false) must preserve user privacy setting allow_screenshots == false"
    );

    // When user enables screenshots, ending screenshot yield restores `allow_screenshots == true`.
    bridge.allow_screenshots.store(true, Ordering::Release);
    feat.handle_command(
        &AppCommand::ScreenshotYield {
            active: true,
            target_hwnd: None,
        },
        &rt_ctx,
    );
    assert!(!host_handle.lock().allow_screenshots);
    feat.handle_command(
        &AppCommand::ScreenshotYield {
            active: false,
            target_hwnd: None,
        },
        &rt_ctx,
    );
    assert!(host_handle.lock().allow_screenshots);
}

#[test]
fn init_desktop_widgets_surface_registers_primary_wake_and_handle() {
    let bridge = Arc::new(ReentrantWidgetsBridge::new(Vec::new(), false));
    let (_app, _handle, host_handle) = init_desktop_widgets_surface(
        false,
        false,
        false,
        DesktopWidgetsInitLayout {
            monitor_origin_px: (0, 0),
            monitor_size_px: (1280, 800),
            dpi_scale: 1.0,
        },
        Arc::clone(&bridge) as Arc<dyn crate::host::WidgetsHostBridge>,
    );
    assert!(
        bridge
            .wake_registered
            .load(std::sync::atomic::Ordering::Acquire),
        "primary desktop widgets surface must register DesktopWidgetsSurfaceWakeHandle for click-through sync"
    );
    assert!(
        bridge
            .handle_registered
            .load(std::sync::atomic::Ordering::Acquire),
        "primary desktop widgets surface must register AppHandle for hover clearing & occlusion sync"
    );
    host_handle.lock().shutdown();
}

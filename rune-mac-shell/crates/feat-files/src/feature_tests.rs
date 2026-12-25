//! Layer 2 microkernel contract tests for [`crate::FilesFeature`]:
//! `FeatureRegistry` registration/deduplication, `init_all`, command dispatch, settings sync,
//! 4-locale Settings navigation & rendering via `rune::Runtime`, L2 Archive/Search decoupling,
//! and reverse-order `shutdown_all`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, DirectorySearchHit, DirectorySearchRequest,
    DirectorySearchService, DisplayTopology, FeatureError, FeatureInitCtx, FeatureRegistry,
    FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{Env, Runtime};
use shell_files::fs_listing::{IndexSearchProvider, SearchOptions};

use crate::feature::{
    FILES_FEATURE_ID, FILES_SETTINGS_PAGE_GENERAL, FILES_VERB_CLOSE, FILES_VERB_OPEN,
    FILES_VERB_OPEN_NEW, FILES_VERB_REVEAL, FILES_VERB_TOGGLE, FilesFeature, FilesHandledCommand,
};
use crate::host::{
    DirectorySearchServiceAdapter, FilesHostBridge, FilesWindowBuildOptions,
    HeadlessFilesHostBridge, TARGET_ARCHIVE_FEATURE_ID, build_files_window,
};

struct RecordingBridge {
    commands: Mutex<Vec<AppCommand>>,
    search_svc: Option<Arc<dyn DirectorySearchService>>,
}

impl RecordingBridge {
    fn new(search_svc: Option<Arc<dyn DirectorySearchService>>) -> Self {
        Self {
            commands: Mutex::new(Vec::new()),
            search_svc,
        }
    }

    fn take_commands(&self) -> Vec<AppCommand> {
        std::mem::take(&mut *self.commands.lock().unwrap())
    }
}

impl FilesHostBridge for RecordingBridge {
    fn is_headless(&self) -> bool {
        true
    }

    fn emit_command(&self, cmd: AppCommand) -> Result<(), FeatureError> {
        self.commands.lock().unwrap().push(cmd);
        Ok(())
    }

    fn directory_search_service(&self) -> Option<Arc<dyn DirectorySearchService>> {
        self.search_svc.clone()
    }
}

struct StubDirectorySearchService {
    ready: bool,
    hits: Vec<DirectorySearchHit>,
}

impl DirectorySearchService for StubDirectorySearchService {
    fn is_index_ready(&self) -> bool {
        self.ready
    }

    fn search_directory(
        &self,
        _req: &DirectorySearchRequest,
    ) -> Result<Vec<DirectorySearchHit>, FeatureError> {
        Ok(self.hits.clone())
    }
}

#[test]
fn feature_registry_lifecycle_command_routing_and_shutdown() {
    let registry = FeatureRegistry::new();
    let feat = Arc::new(FilesFeature::detached());
    assert!(
        registry
            .register_feature(Arc::clone(&feat) as Arc<dyn ShellFeature>)
            .is_ok()
    );
    assert!(matches!(
        registry.register_feature(Arc::clone(&feat) as Arc<dyn ShellFeature>),
        Err(FeatureError::AlreadyRegistered(id)) if id == FILES_FEATURE_ID
    ));
    assert!(
        registry
            .register_settings_contributor(
                FILES_FEATURE_ID,
                Arc::clone(&feat) as Arc<dyn SettingsContributor>,
            )
            .is_ok()
    );

    let settings = Arc::new(ShellSettings::default());
    let topology = Arc::new(DisplayTopology {
        generation: 7,
        displays: Vec::new(),
    });
    let init_ctx = FeatureInitCtx::new(Arc::clone(&settings), UiLocale::ZhCn, Arc::clone(&topology));
    registry.init_all(&init_ctx).expect("init_all");
    assert!(feat.is_initialized());
    assert_eq!(feat.latest_topology().generation, 7);

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::OpenWindow(WindowSurfaceKind::Files {
                path: Some(r"C:\Work".to_owned()),
            }),
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feat.last_handled_command(),
        Some(FilesHandledCommand::Open {
            path: Some(r"C:\Work".to_owned()),
        })
    );

    assert_eq!(
        registry.dispatch_command(
            &AppCommand::ToggleWindow(WindowSurfaceKind::Files { path: None }),
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feat.last_handled_command(),
        Some(FilesHandledCommand::Toggle { path: None })
    );

    assert_eq!(
        registry.dispatch_command(
            &AppCommand::CloseWindow(WindowSurfaceKind::Files { path: None }),
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(feat.last_handled_command(), Some(FilesHandledCommand::Close));

    // Custom verbs: open, open_new, reveal, toggle, close.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: FILES_FEATURE_ID,
                verb: FILES_VERB_OPEN_NEW.to_owned(),
                payload: r#"{"path":"D:\\Projects"}"#.to_owned(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feat.last_handled_command(),
        Some(FilesHandledCommand::OpenNew {
            path: Some(r"D:\Projects".to_owned()),
        })
    );

    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: FILES_FEATURE_ID,
                verb: FILES_VERB_REVEAL.to_owned(),
                payload: r#"{"dir":"C:\\Docs","select":"C:\\Docs\\spec.md"}"#.to_owned(),
            },
            &rt_ctx,
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feat.last_handled_command(),
        Some(FilesHandledCommand::Reveal {
            dir: r"C:\Docs".to_owned(),
            select: Some(r"C:\Docs\spec.md".to_owned()),
        })
    );

    for (verb, expected) in [
        (
            FILES_VERB_OPEN,
            FilesHandledCommand::Open {
                path: Some(r"C:\Temp".to_owned()),
            },
        ),
        (
            FILES_VERB_TOGGLE,
            FilesHandledCommand::Toggle {
                path: Some(r"C:\Temp".to_owned()),
            },
        ),
        (FILES_VERB_CLOSE, FilesHandledCommand::Close),
    ] {
        assert_eq!(
            registry.dispatch_command(
                &AppCommand::Custom {
                    feature: FILES_FEATURE_ID,
                    verb: verb.to_owned(),
                    payload: r"C:\Temp".to_owned(),
                },
                &rt_ctx,
            ),
            CommandHandled::Handled
        );
        assert_eq!(feat.last_handled_command(), Some(expected));
    }

    // Settings broadcast propagates updated preferences while remaining non-consuming.
    let mut updated = ShellSettings::default();
    updated.preferences.files.open_in_new_tab = false;
    updated.preferences.files.default_view = 2;
    let updated = Arc::new(updated);
    assert_eq!(
        registry.dispatch_command(&AppCommand::SyncSettings(Arc::clone(&updated)), &rt_ctx),
        CommandHandled::Ignored
    );
    assert!(!feat.latest_settings().preferences.files.open_in_new_tab);
    assert_eq!(feat.latest_settings().preferences.files.default_view, 2);

    registry.shutdown_all();
    assert!(!feat.is_initialized());
    assert!(feat.is_shutdown());
}

#[test]
fn settings_contributor_renders_all_four_locales_and_emits_open_command() {
    let feat = FilesFeature::detached();
    assert_eq!(feat.group(), SettingsGroup::Productivity);
    assert!(feat.owns_page(FILES_SETTINGS_PAGE_GENERAL));
    assert!(!feat.owns_page("archive.general"));

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let items = feat.nav_items(locale);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].page_id, FILES_SETTINGS_PAGE_GENERAL);
        assert!(!items[0].title.is_empty());
        if locale == UiLocale::EnUs {
            assert!(
                items[0].title.is_ascii(),
                "English navigation title must not leak CJK characters: {}",
                items[0].title
            );
        }

        let emitted = Arc::new(Mutex::new(Vec::<AppCommand>::new()));
        let sink = Arc::clone(&emitted);
        let ctx = SettingsRenderCtx::new(
            Arc::new(ShellSettings::default()),
            locale,
            false,
            false,
            false,
            640.0,
        )
        .with_dispatcher(Arc::new(move |cmd| {
            sink.lock().unwrap().push(cmd);
            Ok(())
        }));
        struct PageHarness {
            feat: FilesFeature,
            ctx: SettingsRenderCtx,
        }
        fn render_harness(h: &PageHarness, _cx: &mut rune::Cx<PageHarness>) -> rune::El {
            h.feat.render_page(FILES_SETTINGS_PAGE_GENERAL, &h.ctx)
        }
        let mut rt = Runtime::new(
            PageHarness {
                feat: FilesFeature::detached(),
                ctx,
            },
            render_harness,
            (640.0, 520.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt
            .find("feat-files-settings-open-btn")
            .expect("open NanoFiles button must render");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            emitted.lock().unwrap().as_slice(),
            &[AppCommand::OpenWindow(WindowSurfaceKind::Files {
                path: None,
            })]
        );
    }
}

#[test]
fn files_bridge_routes_archive_and_directory_search_via_layer2_contracts() {
    let search_svc = Arc::new(StubDirectorySearchService {
        ready: true,
        hits: vec![DirectorySearchHit {
            path: r"C:\Work\Quarterly.pdf".to_owned(),
            name: "Quarterly.pdf".to_owned(),
            is_dir: false,
            size_bytes: 4096,
            modified_unix_secs: Some(1_735_689_600),
        }],
    });
    let bridge = Arc::new(RecordingBridge::new(Some(search_svc)));
    bridge.open_archive_window(Path::new(r"C:\Work\demo.zip").to_path_buf());
    bridge.open_archive_smart_extract(Path::new(r"C:\Work\demo.zip").to_path_buf());
    bridge.trigger_archive_quick_compress(vec![Path::new(r"C:\Work\a.txt").to_path_buf()], true);
    bridge.trigger_archive_extract_subfolder(Path::new(r"C:\Work\demo.zip").to_path_buf());
    bridge.trigger_archive_test(Path::new(r"C:\Work\demo.zip").to_path_buf());

    let cmds = bridge.take_commands();
    assert_eq!(cmds.len(), 5);
    assert!(matches!(
        &cmds[0],
        AppCommand::OpenWindow(WindowSurfaceKind::Archive { path: Some(p) }) if p.ends_with("demo.zip")
    ));
    for (idx, verb) in [
        (1, "smart_extract"),
        (2, "compress"),
        (3, "extract"),
        (4, "test"),
    ] {
        assert!(matches!(
            &cmds[idx],
            AppCommand::Custom { feature, verb: v, .. }
                if *feature == TARGET_ARCHIVE_FEATURE_ID && v == verb
        ));
    }

    // L2 DirectorySearchService -> shell-files IndexSearchProvider adapter works with zero feat-search dep.
    let provider = bridge
        .index_search_provider()
        .expect("index search provider adapted");
    let entries = provider
        .search_indexed(Path::new(r"C:\Work"), &SearchOptions::default())
        .expect("indexed search hits");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Quarterly.pdf");
    assert_eq!(entries[0].size_bytes, Some(4096));

    // Unready service returns None cleanly so NanoFiles falls back to local enumeration.
    let unready = DirectorySearchServiceAdapter::new(Arc::new(StubDirectorySearchService {
        ready: false,
        hits: Vec::new(),
    }));
    assert!(
        unready
            .search_indexed(Path::new(r"C:\Work"), &SearchOptions::default())
            .is_none()
    );

    // Headless build_files_window + attach_host smoke check.
    let (_spec, host_handle) = build_files_window(
        Arc::new(HeadlessFilesHostBridge),
        FilesWindowBuildOptions {
            headless: true,
            ..Default::default()
        },
    );
    let feature = FilesFeature::new(host_handle);
    assert!(feature.host().is_some());
    feature.shutdown();
    assert!(feature.is_shutdown());
}

//! Comprehensive unit tests for [`SearchFeature`] covering Layer 2 microkernel contracts:
//! `FeatureRegistry` registration, `ShellFeature` commands & teardown, `SpotlightProvider`
//! ranking / `AtomicU64` cancellation / activation, `DirectorySearchService` scoped queries &
//! unready handling, and 4-locale `SettingsContributor` navigation & Rune rendering.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, ChildDirSizeSummary, CommandHandled, DirectorySearchCategory,
    DirectorySearchMatchSpan, DirectorySearchRequest, DirectorySearchScope, DirectorySearchService,
    DirectorySearchSort, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRegistry, FeatureRuntimeCtx, SettingsContributor, SettingsGroup, SettingsRenderCtx,
    ShellFeature, SpotlightHitKind, SpotlightProvider, SpotlightQuery, WindowSurfaceKind,
};
use rune::{Env, Runtime};
use shell_files::fs_listing::{IndexSearchProvider, SearchOptions};
use shell_files::{FilterSpec, SearchCategoryFilter, SearchScope};
use shell_search::service::{
    MatchSpan, SearchCategory, SearchEngine, SearchEngineConfig, SearchHit, SearchQueryRequest,
    SearchSortColumn,
};

use crate::feature::{
    IndexedQueryOutput, SEARCH_FEATURE_ID, SEARCH_SETTINGS_PAGE_GENERAL,
    SEARCH_SETTINGS_PAGE_INDEX, SEARCH_SPOTLIGHT_PROVIDER_ID, SEARCH_VERB_CLEAR_CACHE,
    SEARCH_VERB_REBUILD_INDEX, SEARCH_VERB_START_INDEXING, SearchFeature, SearchHandledCommand,
    SearchIndexSource,
};
use crate::host::{HeadlessSearchHostBridge, NanoFilesSearchAdapter, build_search_window};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "feat_search_test_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    fs::create_dir_all(&base).expect("create temp dir");
    base
}

fn wait_until_indexed(engine: &SearchEngine, min_entries: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let st = engine.status();
        if !st.is_scanning && st.total_entries >= min_entries {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn init_ctx_with_settings(settings: ShellSettings, locale: UiLocale) -> FeatureInitCtx {
    FeatureInitCtx::new(
        Arc::new(settings),
        locale,
        Arc::new(DisplayTopology::default()),
    )
}

struct SyntheticIndexSource {
    ready: AtomicBool,
    hits: Vec<SearchHit>,
    opened: Mutex<Vec<PathBuf>>,
    query_calls: AtomicUsize,
    cancel_to_trip: Option<Arc<AtomicU64>>,
    last_advanced_req: Mutex<Option<SearchQueryRequest>>,
    similar_fallback: AtomicBool,
    child_dir_sizes: Mutex<Option<Vec<ChildDirSizeSummary>>>,
}

impl SyntheticIndexSource {
    fn new(ready: bool, hits: Vec<SearchHit>) -> Self {
        Self {
            ready: AtomicBool::new(ready),
            hits,
            opened: Mutex::new(Vec::new()),
            query_calls: AtomicUsize::new(0),
            cancel_to_trip: None,
            last_advanced_req: Mutex::new(None),
            similar_fallback: AtomicBool::new(false),
            child_dir_sizes: Mutex::new(None),
        }
    }

    fn with_mid_query_cancel(mut self, cancel: Arc<AtomicU64>) -> Self {
        self.cancel_to_trip = Some(cancel);
        self
    }

    fn with_similar_fallback(self, fallback: bool) -> Self {
        self.similar_fallback.store(fallback, Ordering::Release);
        self
    }

    fn with_child_dir_sizes(self, sizes: Vec<ChildDirSizeSummary>) -> Self {
        *self.child_dir_sizes.lock().unwrap() = Some(sizes);
        self
    }

    fn last_advanced_request(&self) -> Option<SearchQueryRequest> {
        self.last_advanced_req.lock().unwrap().clone()
    }

    fn opened_paths(&self) -> Vec<PathBuf> {
        self.opened.lock().unwrap().clone()
    }
}

impl SearchIndexSource for SyntheticIndexSource {
    fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    fn query_spotlight(&self, _query: &str, limit: usize, _timeout_ms: u64) -> Vec<SearchHit> {
        self.query_calls.fetch_add(1, Ordering::AcqRel);
        if let Some(cancel) = &self.cancel_to_trip {
            cancel.fetch_add(1, Ordering::AcqRel);
        }
        self.hits.iter().take(limit).cloned().collect()
    }

    fn query_directory(
        &self,
        root: &Path,
        query: &str,
        max_results: usize,
        _max_depth: usize,
        _show_hidden: bool,
    ) -> Option<Vec<SearchHit>> {
        if !self.is_ready() {
            return None;
        }
        let root_lower = root.to_string_lossy().to_ascii_lowercase();
        let q_lower = query.to_ascii_lowercase();
        let matched: Vec<SearchHit> = self
            .hits
            .iter()
            .filter(|h| {
                let p = h.full_path.to_string_lossy().to_ascii_lowercase();
                p.starts_with(&root_lower) && h.name.to_ascii_lowercase().contains(&q_lower)
            })
            .take(max_results)
            .cloned()
            .collect();
        Some(matched)
    }

    fn query_advanced(&self, req: &SearchQueryRequest) -> Option<IndexedQueryOutput> {
        if !self.is_ready() {
            return None;
        }
        *self.last_advanced_req.lock().unwrap() = Some(req.clone());
        let parent_lower = req
            .parent_filter
            .as_ref()
            .map(|p| p.to_string_lossy().to_ascii_lowercase());
        let hits: Vec<SearchHit> = self
            .hits
            .iter()
            .filter(|h| {
                parent_lower.as_ref().is_none_or(|prefix| {
                    h.full_path
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .starts_with(prefix)
                })
            })
            .take(req.limit)
            .cloned()
            .collect();
        Some(IndexedQueryOutput {
            hits,
            is_similar_fallback: self.similar_fallback.load(Ordering::Acquire),
        })
    }

    fn query_child_dir_sizes(&self, _parent_dir: &Path) -> Option<Vec<ChildDirSizeSummary>> {
        if !self.is_ready() {
            return None;
        }
        self.child_dir_sizes.lock().unwrap().clone()
    }

    fn record_open(&self, path: &Path) {
        self.opened.lock().unwrap().push(path.to_path_buf());
    }
}

fn synthetic_hit(
    node_id: u32,
    name: &str,
    parent: &str,
    is_dir: bool,
    score: i32,
    run_count: u32,
) -> SearchHit {
    let full_path = PathBuf::from(parent).join(name);
    SearchHit {
        node_id,
        name: name.to_owned(),
        parent_path: parent.to_owned(),
        full_path,
        extension: Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_owned(),
        is_dir,
        is_hidden: false,
        size_bytes: (!is_dir).then_some(4096),
        modified_epoch_secs: Some(1_760_000_000),
        score,
        run_count,
        name_spans: Vec::new(),
        path_spans: Vec::new(),
    }
}

#[test]
fn search_feature_registers_handles_commands_settings_and_shutdown_all() {
    let registry = FeatureRegistry::new();
    let feature = Arc::new(SearchFeature::new());
    assert_eq!(feature.id(), FeatureId::new("feat.search"));
    assert!(!feature.is_initialized());
    assert!(!feature.is_shutdown());

    registry
        .register_feature(Arc::clone(&feature) as Arc<dyn ShellFeature>)
        .expect("register SearchFeature");
    registry
        .register_settings_contributor(
            SEARCH_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register SettingsContributor");
    registry
        .register_spotlight_provider(
            SEARCH_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SpotlightProvider>,
        )
        .expect("register SpotlightProvider");

    let mut initial = ShellSettings::default();
    initial.preferences.search.max_spotlight_results = 8;
    let init_ctx = init_ctx_with_settings(initial, UiLocale::ZhCn);
    registry.init_all(&init_ctx).expect("init_all");
    assert!(feature.is_initialized());
    assert_eq!(feature.latest_preferences().max_spotlight_results, 8);

    let rt_ctx = FeatureRuntimeCtx::from_init(&init_ctx);

    // 1. OpenWindow(Search { query }) -> Handled.
    let open_cmd = AppCommand::OpenWindow(WindowSurfaceKind::Search {
        query: Some("ext:rs".to_owned()),
    });
    assert_eq!(
        registry.dispatch_command(&open_cmd, &rt_ctx),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(SearchHandledCommand::Open {
            query: Some("ext:rs".to_owned()),
        })
    );

    // 2. CloseWindow(Search) -> Handled.
    assert_eq!(
        registry.dispatch_command(
            &AppCommand::CloseWindow(WindowSurfaceKind::Search { query: None }),
            &rt_ctx
        ),
        CommandHandled::Handled
    );
    assert_eq!(
        feature.last_handled_command(),
        Some(SearchHandledCommand::Close)
    );

    // 3. Custom("feat.search", ...) verbs -> Handled; unknown verb -> Ignored.
    for (verb, expected) in [
        (SEARCH_VERB_REBUILD_INDEX, SearchHandledCommand::RebuildIndex),
        (SEARCH_VERB_CLEAR_CACHE, SearchHandledCommand::ClearCache),
        (SEARCH_VERB_START_INDEXING, SearchHandledCommand::StartIndexing),
    ] {
        let cmd = AppCommand::Custom {
            feature: SEARCH_FEATURE_ID,
            verb: verb.to_owned(),
            payload: String::new(),
        };
        assert_eq!(
            registry.dispatch_command(&cmd, &rt_ctx),
            CommandHandled::Handled
        );
        assert_eq!(feature.last_handled_command(), Some(expected));
    }

    assert_eq!(
        registry.dispatch_command(
            &AppCommand::Custom {
                feature: SEARCH_FEATURE_ID,
                verb: "unknown".to_owned(),
                payload: String::new(),
            },
            &rt_ctx
        ),
        CommandHandled::Ignored
    );

    // 4. SyncSettings updates preferences without blocking other features.
    let mut updated = ShellSettings::default();
    updated.preferences.search.match_pinyin_initials = false;
    updated.preferences.search.max_spotlight_results = 6;
    assert_eq!(
        registry.dispatch_command(&AppCommand::SyncSettings(Arc::new(updated)), &rt_ctx),
        CommandHandled::Ignored
    );
    assert!(!feature.latest_preferences().match_pinyin_initials);
    assert_eq!(feature.latest_preferences().max_spotlight_results, 6);

    // 5. shutdown_all runs orderly shutdown.
    registry.shutdown_all();
    assert!(feature.is_shutdown());
}

#[test]
fn spotlight_provider_ranks_results_honors_cancellation_and_activates_with_frecency() {
    let hits = vec![
        synthetic_hit(1, "low_score.md", r"C:\Work\Docs", false, 100, 0),
        synthetic_hit(2, "high_frecency.md", r"C:\Work\Docs", false, 120, 10),
        synthetic_hit(3, "Projects", r"C:\Work", true, 150, 1),
    ];
    let source = Arc::new(SyntheticIndexSource::new(true, hits.clone()));
    let feature = Arc::new(SearchFeature::with_index_source(
        Arc::clone(&source) as Arc<dyn SearchIndexSource>
    ));

    let registry = FeatureRegistry::new();
    registry
        .register_spotlight_provider(
            SEARCH_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SpotlightProvider>,
        )
        .expect("register SpotlightProvider");

    // 1. Live query ranks by score + frecency boost and tags kind = File.
    let cancel = AtomicU64::new(7);
    let req = SpotlightQuery::new("docs", UiLocale::EnUs, 10, 7);
    let results = registry.query_spotlight(&req, &cancel);
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].provider_id, SEARCH_SPOTLIGHT_PROVIDER_ID);
    assert_eq!(results[0].kind, SpotlightHitKind::File);
    // high_frecency.md has 120 + 10*25 = 370 > Projects (150 + 25 = 175) > low_score.md (100).
    assert_eq!(results[0].title, "high_frecency.md");
    assert_eq!(results[1].title, "Projects");
    assert_eq!(results[2].title, "low_score.md");
    assert!(
        results[1]
            .subtitle
            .as_deref()
            .is_some_and(|s| s.starts_with("Folder · "))
    );

    // 2. Pre-cancelled token returns immediately without querying the index source.
    let before_calls = source.query_calls.load(Ordering::Acquire);
    let stale_req = SpotlightQuery::new("docs", UiLocale::ZhCn, 10, 6);
    assert!(feature.query(&stale_req, &cancel).is_empty());
    assert_eq!(source.query_calls.load(Ordering::Acquire), before_calls);

    // 3. Mid-query cancellation token flip aborts early and drops partial results.
    let mid_cancel = Arc::new(AtomicU64::new(10));
    let cancelling_source =
        Arc::new(SyntheticIndexSource::new(true, hits).with_mid_query_cancel(Arc::clone(&mid_cancel)));
    let cancelling_feature = SearchFeature::with_index_source(cancelling_source);
    let mid_req = SpotlightQuery::new("docs", UiLocale::ZhCn, 10, 10);
    assert!(
        cancelling_feature.query(&mid_req, &mid_cancel).is_empty(),
        "mid-query cancellation must discard results immediately"
    );

    // 4. Activating a directory hit records frecency AND emits OpenWindow(Files { path }).
    let emitted = Arc::new(Mutex::new(Vec::<AppCommand>::new()));
    let rt_ctx = FeatureRuntimeCtx::new(
        Arc::new(ShellSettings::default()),
        UiLocale::EnUs,
        Arc::new(DisplayTopology::default()),
    )
    .with_dispatcher(Arc::new({
        let sink = Arc::clone(&emitted);
        move |cmd| {
            sink.lock().unwrap().push(cmd);
            Ok(())
        }
    }));

    registry
        .activate_spotlight_hit(&results[1], &rt_ctx)
        .expect("activate folder hit");
    assert_eq!(source.opened_paths(), vec![PathBuf::from(r"C:\Work\Projects")]);
    assert_eq!(
        emitted.lock().unwrap().as_slice(),
        &[AppCommand::OpenWindow(WindowSurfaceKind::Files {
            path: Some(r"C:\Work\Projects".to_owned()),
        })]
    );

    // 5. Activating a file hit also records frecency and dispatches parent folder reveal in
    //    headless/dispatcher mode.
    registry
        .activate_spotlight_hit(&results[0], &rt_ctx)
        .expect("activate file hit");
    assert_eq!(source.opened_paths().len(), 2);
    assert_eq!(
        source.opened_paths()[1],
        PathBuf::from(r"C:\Work\Docs\high_frecency.md")
    );
}

#[test]
fn directory_search_service_end_to_end_real_engine_scoping_and_unready_errors() {
    // 1. Unready feature cleanly reports is_index_ready() == false and Err(Unavailable).
    let detached = SearchFeature::new();
    assert!(!detached.is_index_ready());
    let err = detached
        .search_directory(&DirectorySearchRequest::new(r"C:\Work", "report", 20))
        .expect_err("unready index must return Unavailable");
    assert!(matches!(err, FeatureError::Unavailable(_)));

    // Empty root_dir returns InvalidArgument.
    let bad_arg = detached
        .search_directory(&DirectorySearchRequest::new("   ", "report", 20))
        .expect_err("empty root_dir must return InvalidArgument");
    assert!(matches!(bad_arg, FeatureError::InvalidArgument(_)));

    // 2. Real SearchEngine Tier C fallback indexing over a temp directory tree.
    let root = unique_temp_dir("dir_service");
    let alpha = root.join("alpha");
    let nested = alpha.join("nested");
    let beta = root.join("beta");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&beta).unwrap();
    fs::write(alpha.join("report_top.md"), b"top level").unwrap();
    fs::write(nested.join("report_deep.md"), b"deep nested").unwrap();
    fs::write(beta.join("report_other.md"), b"other sibling").unwrap();

    let engine = SearchEngine::new(SearchEngineConfig {
        prefer_ntfs_service: false,
        fallback_roots: vec![root.to_string_lossy().into_owned()],
        ..Default::default()
    });
    engine.start_background_indexing();
    wait_until_indexed(&engine, 5);

    let feature = SearchFeature::with_engine(Arc::clone(&engine));
    assert!(feature.is_index_ready());

    // Recursive search under `alpha` finds both `report_top.md` and `report_deep.md`,
    // strictly excluding `beta/report_other.md`.
    let recursive_hits = feature
        .search_directory(&DirectorySearchRequest::new(
            alpha.to_string_lossy().into_owned(),
            "report",
            50,
        ))
        .expect("recursive scoped query");
    let mut names: Vec<String> = recursive_hits.iter().map(|h| h.name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["report_deep.md", "report_top.md"]);

    // Non-recursive search under `alpha` finds ONLY direct child `report_top.md`.
    let mut shallow_req =
        DirectorySearchRequest::new(alpha.to_string_lossy().into_owned(), "report", 50);
    shallow_req.recursive = false;
    let shallow_hits = feature
        .search_directory(&shallow_req)
        .expect("shallow scoped query");
    assert_eq!(shallow_hits.len(), 1);
    assert_eq!(shallow_hits[0].name, "report_top.md");

    // End-to-end SpotlightProvider query against real SearchEngine also finds `report_deep.md`.
    let cancel = AtomicU64::new(1);
    let spot_hits = feature.query(
        &SpotlightQuery::new("report_deep", UiLocale::EnUs, 5, 1),
        &cancel,
    );
    assert_eq!(spot_hits.len(), 1);
    assert_eq!(spot_hits[0].title, "report_deep.md");
    assert_eq!(spot_hits[0].kind, SpotlightHitKind::File);

    // Disabling acceleration flips is_index_ready() to false immediately.
    let mut disabled = ShellSettings::default();
    disabled.preferences.search.accelerate_nanofiles_search = false;
    feature.on_settings_changed(&Arc::new(disabled));
    assert!(!feature.is_index_ready());

    engine.shutdown();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn settings_contributor_four_locales_and_rune_rendering() {
    let registry = Arc::new(FeatureRegistry::new());
    let feature = Arc::new(SearchFeature::new());
    assert_eq!(feature.group(), SettingsGroup::Productivity);
    assert!(feature.owns_page(SEARCH_SETTINGS_PAGE_GENERAL));
    assert!(feature.owns_page(SEARCH_SETTINGS_PAGE_INDEX));
    assert!(!feature.owns_page("unrelated.page"));

    registry
        .register_settings_contributor(
            SEARCH_FEATURE_ID,
            Arc::clone(&feature) as Arc<dyn SettingsContributor>,
        )
        .expect("register settings contributor");

    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let items = registry.settings_nav_items(locale);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].page_id, SEARCH_SETTINGS_PAGE_GENERAL);
        assert_eq!(items[1].page_id, SEARCH_SETTINGS_PAGE_INDEX);
        if locale == UiLocale::EnUs {
            for item in &items {
                assert!(
                    item.title
                        .chars()
                        .all(|c| !('\u{4E00}'..='\u{9FFF}').contains(&c)),
                    "English title must not leak CJK: {}",
                    item.title
                );
                assert!(
                    item.subtitle
                        .as_deref()
                        .is_some_and(|s| s.chars().all(|c| !('\u{4E00}'..='\u{9FFF}').contains(&c))),
                    "English subtitle must not leak CJK"
                );
            }
        }
    }

    struct SettingsHarness {
        registry: Arc<FeatureRegistry>,
        page_id: &'static str,
        ctx: SettingsRenderCtx,
    }

    fn render_harness(st: &SettingsHarness, _cx: &mut rune::Cx<SettingsHarness>) -> rune::El {
        st.registry
            .render_settings_page(st.page_id, &st.ctx)
            .expect("rendered search settings page")
    }

    let settings = Arc::new(ShellSettings::default());
    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        for (page_id, root_key, btn_key) in [
            (
                SEARCH_SETTINGS_PAGE_GENERAL,
                "feat-search-settings-general-page",
                "feat-search-settings-open-btn",
            ),
            (
                SEARCH_SETTINGS_PAGE_INDEX,
                "feat-search-settings-index-page",
                "feat-search-settings-rebuild-btn",
            ),
        ] {
            let ctx = SettingsRenderCtx::new(
                Arc::clone(&settings),
                locale,
                false,
                false,
                false,
                720.0,
            );
            let mut rt = Runtime::new(
                SettingsHarness {
                    registry: Arc::clone(&registry),
                    page_id,
                    ctx,
                },
                render_harness,
                (720.0, 520.0),
                Env::new(false, 1.0),
            );
            rt.frame(0.0);
            assert!(rt.find(root_key).is_some(), "missing {root_key}");
            assert!(rt.find(btn_key).is_some(), "missing {btn_key}");
        }
    }
}

#[test]
fn headless_host_window_builds_and_tears_down_cleanly() {
    let bridge = Arc::new(HeadlessSearchHostBridge);
    let (_spec, host) = build_search_window(bridge, false);
    let feature = SearchFeature::with_host(host);
    let init_ctx = init_ctx_with_settings(ShellSettings::default(), UiLocale::EnUs);
    feature.init(&init_ctx).expect("init with headless host");
    assert!(feature.is_initialized());
    feature.shutdown();
    assert!(feature.is_shutdown());
}

#[test]
fn directory_search_service_forwards_all_l2_fields_spans_and_similar_fallback() {
    let mut hit = synthetic_hit(7, "report_final.md", r"C:\Work\Docs", false, 240, 2);
    hit.name_spans = vec![MatchSpan { start: 0, end: 6 }, MatchSpan { start: 7, end: 12 }];

    let source = Arc::new(
        SyntheticIndexSource::new(true, vec![hit])
            .with_similar_fallback(true)
            .with_child_dir_sizes(vec![ChildDirSizeSummary {
                path: r"C:\Work\Docs".to_owned(),
                total_bytes: 8_192,
                file_count: 3,
                dir_count: 1,
            }]),
    );
    let feature = SearchFeature::with_index_source(Arc::clone(&source) as Arc<dyn SearchIndexSource>);

    let req = DirectorySearchRequest {
        root_dir: r"C:\Work".to_owned(),
        query: "ext:md report".to_owned(),
        max_results: 25,
        recursive: true,
        scope: DirectorySearchScope::CurrentFolder,
        category: DirectorySearchCategory::Document,
        match_case: true,
        match_path: true,
        use_regex: true,
        fuzzy: false,
        show_hidden: true,
        sort_by: DirectorySearchSort::Size,
        sort_asc: true,
        offset: 5,
    };

    let hits = feature
        .search_directory(&req)
        .expect("full-field L2 search request");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].name, "report_final.md");
    assert_eq!(
        hits[0].match_spans,
        vec![
            DirectorySearchMatchSpan { start: 0, end: 6 },
            DirectorySearchMatchSpan { start: 7, end: 12 },
        ]
    );
    assert!(hits[0].is_similar_fallback);

    let captured = source
        .last_advanced_request()
        .expect("advanced request captured");
    assert_eq!(captured.query, "ext:md report");
    assert_eq!(captured.category, SearchCategory::Document);
    assert!(captured.match_case);
    assert!(captured.match_path);
    assert!(captured.use_regex);
    assert!(!captured.fuzzy);
    assert!(captured.show_hidden);
    assert_eq!(captured.sort_by, SearchSortColumn::Size);
    assert!(captured.sort_asc);
    assert_eq!(captured.offset, 5);
    assert_eq!(captured.limit, 25);
    assert_eq!(captured.parent_filter, Some(PathBuf::from(r"C:\Work")));
    assert_eq!(captured.max_depth, Some(64));

    // Verify every category and sort enum maps cleanly without dropping variants.
    for (dir_cat, expected_cat) in [
        (DirectorySearchCategory::All, SearchCategory::All),
        (DirectorySearchCategory::Folder, SearchCategory::Folder),
        (DirectorySearchCategory::Document, SearchCategory::Document),
        (DirectorySearchCategory::Picture, SearchCategory::Picture),
        (DirectorySearchCategory::Video, SearchCategory::Video),
        (DirectorySearchCategory::Audio, SearchCategory::Audio),
        (DirectorySearchCategory::Archive, SearchCategory::Archive),
        (
            DirectorySearchCategory::Application,
            SearchCategory::Application,
        ),
    ] {
        let mut r = DirectorySearchRequest::new(r"C:\Work", "report", 10);
        r.category = dir_cat;
        let _ = feature.search_directory(&r).expect("category query");
        assert_eq!(source.last_advanced_request().unwrap().category, expected_cat);
    }

    for (dir_sort, expected_sort) in [
        (DirectorySearchSort::Relevance, SearchSortColumn::Relevance),
        (DirectorySearchSort::Name, SearchSortColumn::Name),
        (DirectorySearchSort::Path, SearchSortColumn::Path),
        (DirectorySearchSort::Size, SearchSortColumn::Size),
        (DirectorySearchSort::Modified, SearchSortColumn::Modified),
    ] {
        let mut r = DirectorySearchRequest::new(r"C:\Work", "report", 10);
        r.sort_by = dir_sort;
        let _ = feature.search_directory(&r).expect("sort query");
        assert_eq!(source.last_advanced_request().unwrap().sort_by, expected_sort);
    }

    // CurrentLevelOnly always enforces max_depth = Some(1) even when recursive is true.
    let mut level_req = DirectorySearchRequest::new(r"C:\Work", "report", 10);
    level_req.recursive = true;
    level_req.scope = DirectorySearchScope::CurrentLevelOnly;
    let _ = feature
        .search_directory(&level_req)
        .expect("current level only query");
    let level_captured = source.last_advanced_request().unwrap();
    assert_eq!(level_captured.parent_filter, Some(PathBuf::from(r"C:\Work")));
    assert_eq!(level_captured.max_depth, Some(1));

    // GlobalAllDrives accepts empty root_dir and sets parent_filter = None, max_depth = None.
    let mut global_req = DirectorySearchRequest::new("", "report", 10);
    global_req.scope = DirectorySearchScope::GlobalAllDrives;
    let global_hits = feature
        .search_directory(&global_req)
        .expect("global search with empty root_dir");
    assert_eq!(global_hits.len(), 1);
    let global_captured = source.last_advanced_request().unwrap();
    assert_eq!(global_captured.parent_filter, None);
    assert_eq!(global_captured.max_depth, None);

    // query_child_dir_sizes forwards through SearchIndexSource and guards empty/unready inputs.
    let sizes = feature
        .query_child_dir_sizes(r"C:\Work")
        .expect("synthetic child dir sizes");
    assert_eq!(sizes.len(), 1);
    assert_eq!(sizes[0].total_bytes, 8_192);
    assert_eq!(sizes[0].file_count, 3);
    assert_eq!(sizes[0].dir_count, 1);
    assert!(feature.query_child_dir_sizes("   ").is_none());
}

#[test]
fn directory_search_service_and_adapter_real_engine_global_level_and_dir_sizes() {
    let root = unique_temp_dir("l2_full_contract");
    let alpha = root.join("alpha");
    let nested = alpha.join("nested");
    let beta = root.join("beta");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&beta).unwrap();
    fs::write(alpha.join("report_top.md"), b"123456789").unwrap();
    fs::write(nested.join("report_deep.md"), b"12345678901").unwrap();
    fs::write(beta.join("report_other.md"), b"1234567890123").unwrap();
    fs::write(beta.join("测试报告.md"), b"cjk").unwrap();

    let engine = SearchEngine::new(SearchEngineConfig {
        prefer_ntfs_service: false,
        fallback_roots: vec![root.to_string_lossy().into_owned()],
        ..Default::default()
    });
    engine.start_background_indexing();
    wait_until_indexed(&engine, 6);

    let feature = SearchFeature::with_engine(Arc::clone(&engine));
    assert!(feature.is_index_ready());

    // 1. GlobalAllDrives with empty root_dir finds hits across both alpha and beta.
    let mut global_req = DirectorySearchRequest::new("", "ext:md report", 50);
    global_req.scope = DirectorySearchScope::GlobalAllDrives;
    let global_hits = feature
        .search_directory(&global_req)
        .expect("real engine global search");
    let mut global_names: Vec<String> = global_hits.iter().map(|h| h.name.clone()).collect();
    global_names.sort();
    assert_eq!(
        global_names,
        vec!["report_deep.md", "report_other.md", "report_top.md"]
    );
    assert!(
        global_hits.iter().all(|h| !h.match_spans.is_empty()),
        "matched hits must carry highlight spans"
    );

    // 2. CurrentLevelOnly under alpha returns only direct child report_top.md.
    let mut level_req =
        DirectorySearchRequest::new(alpha.to_string_lossy().into_owned(), "report", 50);
    level_req.scope = DirectorySearchScope::CurrentLevelOnly;
    let level_hits = feature
        .search_directory(&level_req)
        .expect("real engine current-level-only search");
    assert_eq!(level_hits.len(), 1);
    assert_eq!(level_hits[0].name, "report_top.md");

    // 3. Pinyin initial matching (测试报告 -> csbg) and regex matching pass through L2.
    let mut pinyin_req =
        DirectorySearchRequest::new(beta.to_string_lossy().into_owned(), "csbg", 10);
    pinyin_req.scope = DirectorySearchScope::CurrentFolder;
    let pinyin_hits = feature
        .search_directory(&pinyin_req)
        .expect("pinyin initial query");
    assert_eq!(pinyin_hits.len(), 1);
    assert_eq!(pinyin_hits[0].name, "测试报告.md");

    let mut regex_req = DirectorySearchRequest::new("", r"^report_(top|other)\.md$", 20);
    regex_req.scope = DirectorySearchScope::GlobalAllDrives;
    regex_req.use_regex = true;
    regex_req.sort_by = DirectorySearchSort::Name;
    regex_req.sort_asc = true;
    let regex_hits = feature
        .search_directory(&regex_req)
        .expect("regex global query");
    let regex_names: Vec<&str> = regex_hits.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(regex_names, vec!["report_other.md", "report_top.md"]);

    // 4. Pagination (offset + limit) and category filtering (Folder only).
    let mut paged_req = regex_req;
    paged_req.offset = 1;
    paged_req.max_results = 1;
    let paged_hits = feature.search_directory(&paged_req).expect("paged query");
    assert_eq!(paged_hits.len(), 1);
    assert_eq!(paged_hits[0].name, "report_top.md");

    let mut folder_req =
        DirectorySearchRequest::new(alpha.to_string_lossy().into_owned(), "nested", 10);
    folder_req.category = DirectorySearchCategory::Folder;
    let folder_hits = feature
        .search_directory(&folder_req)
        .expect("folder category query");
    assert_eq!(folder_hits.len(), 1);
    assert!(folder_hits[0].is_dir);
    assert_eq!(folder_hits[0].name, "nested");

    // 5. SR-P2-01: DirectorySearchService::query_child_dir_sizes aggregates indexed subtrees.
    let dir_sizes = feature
        .query_child_dir_sizes(&root.to_string_lossy())
        .expect("indexed child dir sizes under root");
    let alpha_size = dir_sizes
        .iter()
        .find(|s| Path::new(&s.path).file_name().and_then(|n| n.to_str()) == Some("alpha"))
        .expect("alpha child dir size");
    assert_eq!(alpha_size.total_bytes, 20);
    assert_eq!(alpha_size.file_count, 2);
    assert!(alpha_size.dir_count >= 1);

    let beta_size = dir_sizes
        .iter()
        .find(|s| Path::new(&s.path).file_name().and_then(|n| n.to_str()) == Some("beta"))
        .expect("beta child dir size");
    assert_eq!(beta_size.total_bytes, 16);
    assert_eq!(beta_size.file_count, 2);

    // 6. NanoFilesSearchAdapter implements IndexSearchProvider (scoped, global, sizes, is_ready).
    let slot = Arc::new(OnceLock::new());
    let _ = slot.set(Arc::clone(&engine));
    let enabled = Arc::new(AtomicBool::new(true));
    let adapter = NanoFilesSearchAdapter::new(slot, Arc::clone(&enabled));
    let provider: &dyn IndexSearchProvider = &adapter;
    assert!(provider.is_ready());

    let level_opts = SearchOptions {
        filter: FilterSpec {
            query: "report".to_owned(),
            ..Default::default()
        },
        scope: SearchScope::CurrentLevelOnly,
        category: SearchCategoryFilter::Document,
        ..SearchOptions::default()
    };
    let adapter_level = provider
        .search_indexed(&alpha, &level_opts)
        .expect("adapter current-level search");
    assert_eq!(adapter_level.len(), 1);
    assert_eq!(adapter_level[0].name, "report_top.md");
    assert!(!adapter_level[0].match_spans.is_empty());

    let global_opts = SearchOptions {
        filter: FilterSpec {
            query: "report".to_owned(),
            ..Default::default()
        },
        scope: SearchScope::Global,
        ..SearchOptions::default()
    };
    let adapter_global = provider
        .search_global(&global_opts)
        .expect("adapter global search");
    assert_eq!(adapter_global.len(), 3);

    let adapter_sizes = provider
        .query_child_dir_sizes(&root)
        .expect("adapter child dir sizes");
    let adapter_alpha = adapter_sizes
        .iter()
        .find(|s| s.path.file_name().and_then(|n| n.to_str()) == Some("alpha"))
        .expect("adapter alpha size");
    assert_eq!(adapter_alpha.total_bytes, 20);
    assert_eq!(adapter_alpha.file_count, 2);
    assert!(!adapter_alpha.cancelled);

    enabled.store(false, Ordering::Release);
    assert!(!provider.is_ready());
    assert!(provider.search_global(&global_opts).is_none());
    assert!(provider.query_child_dir_sizes(&root).is_none());

    engine.shutdown();
    let _ = fs::remove_dir_all(&root);
}

//! End-to-end `FilesEngine` integration tests covering Module 2 (`SR-P0-01`..`SR-P2-03`):
//! - Streaming `SearchSnapshotChunk` + `SearchCompleted` with tags, DSL, `content:`, and Similar fallback
//! - Global all-volume search (`search_global` & `BrowseLocation::GlobalSearch`) with ready/unready index
//! - Archive (`search_archive`) and in-memory (`search_in_memory`) unified DSL + fuzzy search
//! - Index-accelerated `request_child_dir_sizes` (`from_index: true`) + volume LRU cache fallback
//!   (`from_index: false`) + IOCP/explicit cache invalidation
//! - Saved dynamic Smart Folders (`smart_folders` / `save_smart_folder` / `remove_smart_folder`)
//!   with `SmartFoldersUpdated` events and cross-restart JSON persistence.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use shell_files::{
    ArchiveUri, BrowseLocation, DirSizeCache, FileEntry, FilesEngine, FilesEvent, FilterSpec,
    FolderSizeResult, IndexSearchProvider, RemoteUri, SearchCategoryFilter, SearchOptions,
    SearchScope, SearchTokenKind, SmartFolderDef, SmartFolderStore, SortSpec, append_search_token,
    parse_search_tokens, remove_search_token, shared_dir_size_cache,
};

static E2E_M2_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let seq = E2E_M2_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-e2e-m2-{}-{tag}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn new_isolated_engine(data_dir: PathBuf) -> FilesEngine {
    FilesEngine::with_data_dir(None, data_dir).expect("FilesEngine::with_data_dir")
}

fn wait_for_event<T, F>(engine: &FilesEngine, timeout: Duration, mut pred: F) -> Option<T>
where
    F: FnMut(FilesEvent) -> Option<T>,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for ev in engine.poll_events() {
            if let Some(found) = pred(ev) {
                return Some(found);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

fn make_synthetic_entry(path: PathBuf, name: &str, size_bytes: u64, modified: i64) -> FileEntry {
    FileEntry::new(
        path,
        name.to_string(),
        false,
        false,
        Some(size_bytes),
        modified,
        modified,
        name.starts_with('.'),
        false,
        false,
    )
}

fn write_zip_fixture(zip_path: &Path, items: &[(&str, &[u8])]) {
    let file = File::create(zip_path).expect("create zip fixture");
    let mut writer = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for &(name, data) in items {
        writer.start_file(name, opts).expect("start zip entry");
        writer.write_all(data).expect("write zip entry");
    }
    writer.finish().expect("finish zip fixture");
}

struct StubIndexProvider {
    ready: AtomicBool,
    global_entries: Vec<FileEntry>,
    child_sizes: Option<Vec<FolderSizeResult>>,
}

impl StubIndexProvider {
    fn ready_with(
        global_entries: Vec<FileEntry>,
        child_sizes: Option<Vec<FolderSizeResult>>,
    ) -> Self {
        Self {
            ready: AtomicBool::new(true),
            global_entries,
            child_sizes,
        }
    }

    fn not_ready() -> Self {
        Self {
            ready: AtomicBool::new(false),
            global_entries: Vec::new(),
            child_sizes: None,
        }
    }
}

impl IndexSearchProvider for StubIndexProvider {
    fn search_indexed(&self, _root: &Path, _options: &SearchOptions) -> Option<Vec<FileEntry>> {
        None
    }

    fn search_global(&self, _options: &SearchOptions) -> Option<Vec<FileEntry>> {
        self.is_ready().then(|| self.global_entries.clone())
    }

    fn query_child_dir_sizes(&self, _parent: &Path) -> Option<Vec<FolderSizeResult>> {
        if !self.is_ready() {
            return None;
        }
        self.child_sizes.clone()
    }

    fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------------------
// 1. Streaming Search: SearchSnapshotChunk + SearchCompleted + DSL + content: + Similar
// ---------------------------------------------------------------------------

#[test]
fn engine_streaming_search_emits_chunks_tags_content_and_similar_fallback() {
    let tmp = TempDir::new("stream-search");
    let root = tmp.path().join("workspace");
    let nested = root.join("nested");
    fs::create_dir_all(&nested).expect("mkdir nested");

    for idx in 0..90usize {
        let dir = if idx.is_multiple_of(2) { &root } else { &nested };
        let body = format!("line 1\npayload marker_{idx:03} verified\n");
        fs::write(dir.join(format!("item_{idx:03}.txt")), body).expect("write txt");
    }
    fs::write(
        root.join("quarterly_budget_report.rs"),
        "pub fn budget_total() -> u64 { 42 }\n",
    )
    .expect("write rust file");

    let tagged_path = root.join("item_000.txt");
    let mut engine = new_isolated_engine(tmp.path().join("_engine_data"));
    engine.add_file_tag(&tagged_path, "blue").expect("add tag");
    let _ = engine.poll_events();

    // Streaming search with 90 matches must emit >= 1 partial chunk before SearchCompleted
    let gen_id = engine.search_streaming(
        root.clone(),
        SearchOptions {
            filter: FilterSpec {
                query: "ext:txt".to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );

    let mut chunks = Vec::new();
    let mut final_snap = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while final_snap.is_none() && Instant::now() < deadline {
        for ev in engine.poll_events() {
            match ev {
                FilesEvent::SearchSnapshotChunk(chunk) if chunk.generation == gen_id => {
                    assert!(chunk.is_partial);
                    assert!(!chunk.entries.is_empty());
                    chunks.push(chunk);
                }
                FilesEvent::SearchCompleted(snap) if snap.generation == gen_id => {
                    assert!(!snap.is_partial);
                    final_snap = Some(snap);
                }
                FilesEvent::SearchError { generation, error } if generation == gen_id => {
                    panic!("unexpected streaming search error: {error}");
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }

    assert!(
        !chunks.is_empty(),
        "expected at least one SearchSnapshotChunk for 90 matches"
    );
    let snap = final_snap.expect("expected SearchCompleted");
    assert_eq!(snap.entries.len(), 90);
    let tagged_hit = snap
        .entries
        .iter()
        .find(|e| e.name == "item_000.txt")
        .expect("item_000.txt in results");
    assert!(
        tagged_hit.tags.iter().any(|t| t == "blue"),
        "expected tag_store tag attached to SearchCompleted entry"
    );

    // Content search through FilesEngine::search (which shares the streaming path)
    let content_gen = engine.search(
        root.clone(),
        SearchOptions {
            filter: FilterSpec {
                query: r#"ext:txt content:"marker_042""#.to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );
    let content_snap = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == content_gen => Some(s),
        _ => None,
    })
    .expect("content search completed");
    assert_eq!(content_snap.entries.len(), 1);
    assert_eq!(content_snap.entries[0].name, "item_042.txt");
    assert!(
        content_snap.entries[0]
            .content_snippet
            .as_deref()
            .is_some_and(|s| s.contains("marker_042")),
        "expected content_snippet with matched needle"
    );

    // Fuzzy / Similar fallback when exact matches are empty
    let fuzzy_gen = engine.search_streaming(
        root,
        SearchOptions {
            filter: FilterSpec {
                query: "qbrpt".to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );
    let fuzzy_snap = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == fuzzy_gen => Some(s),
        _ => None,
    })
    .expect("fuzzy fallback completed");
    assert!(fuzzy_snap.is_similar_fallback);
    assert_eq!(fuzzy_snap.entries.len(), 1);
    assert_eq!(fuzzy_snap.entries[0].name, "quarterly_budget_report.rs");
    assert!(!fuzzy_snap.entries[0].match_spans.is_empty());
}

// ---------------------------------------------------------------------------
// 2. Global Search: search_global + BrowseLocation::GlobalSearch navigation
// ---------------------------------------------------------------------------

#[test]
fn engine_global_search_handles_unready_index_and_ready_provider() {
    let tmp = TempDir::new("global-search");
    let mut engine = new_isolated_engine(tmp.path().join("_engine_data"));

    // No provider installed -> SearchError and DirLoadError
    let g_err = engine.search_global(SearchOptions {
        filter: FilterSpec {
            query: "alpha".to_string(),
            ..FilterSpec::default()
        },
        ..SearchOptions::default()
    });
    let err_msg = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::SearchError { generation, error } if generation == g_err => Some(error),
        _ => None,
    })
    .expect("expected SearchError when index provider is missing");
    assert!(!err_msg.is_empty());

    // Unready provider -> DirLoadError on BrowseLocation::GlobalSearch navigation
    engine.set_index_search_provider(Some(Arc::new(StubIndexProvider::not_ready())));
    let nav_err_gen = engine.navigate(
        BrowseLocation::GlobalSearch {
            query: "alpha".to_string(),
        },
        SortSpec::default(),
        FilterSpec::default(),
    );
    let nav_err = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirLoadError {
            generation,
            location: BrowseLocation::GlobalSearch { .. },
            error,
        } if generation == nav_err_gen => Some(error),
        _ => None,
    })
    .expect("expected DirLoadError when index provider is not ready");
    assert!(!nav_err.is_empty());

    // Attach ready provider and tag one indexed file
    let alpha_path = tmp.path().join("alpha_design_spec.md");
    fs::write(&alpha_path, "# Alpha Design\n").expect("write alpha");
    let beta_path = tmp.path().join("beta_archive.bin");
    fs::write(&beta_path, b"bin").expect("write beta");

    engine.add_file_tag(&alpha_path, "green").expect("tag alpha");
    let _ = engine.poll_events();

    let provider = StubIndexProvider::ready_with(
        vec![
            make_synthetic_entry(alpha_path.clone(), "alpha_design_spec.md", 2048, 1_773_576_000),
            make_synthetic_entry(beta_path, "beta_archive.bin", 512, 1_773_576_000),
        ],
        None,
    );
    engine.set_index_search_provider(Some(Arc::new(provider)));

    // Direct search_global
    let g_ok = engine.search_global(SearchOptions {
        filter: FilterSpec {
            query: "alpha ext:md".to_string(),
            ..FilterSpec::default()
        },
        ..SearchOptions::default()
    });
    let snap = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == g_ok => Some(s),
        _ => None,
    })
    .expect("global search completed");
    assert!(matches!(snap.location, BrowseLocation::GlobalSearch { .. }));
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(snap.entries[0].name, "alpha_design_spec.md");
    assert!(snap.entries[0].tags.iter().any(|t| t == "green"));

    // BrowseLocation::GlobalSearch navigation
    let nav_ok = engine.navigate(
        BrowseLocation::GlobalSearch {
            query: "ext:md".to_string(),
        },
        SortSpec::default(),
        FilterSpec::default(),
    );
    let nav_snap = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::DirLoaded(s) if s.generation == nav_ok => Some(s),
        _ => None,
    })
    .expect("global search navigation DirLoaded");
    assert!(matches!(
        nav_snap.location,
        BrowseLocation::GlobalSearch { .. }
    ));
    assert_eq!(nav_snap.entries.len(), 1);
    assert_eq!(nav_snap.entries[0].path, alpha_path);
}

// ---------------------------------------------------------------------------
// 3. Archive & In-Memory Unified Search (SR-P2-03)
// ---------------------------------------------------------------------------

#[test]
fn engine_archive_and_in_memory_search_support_dsl_and_fuzzy() {
    let tmp = TempDir::new("archive-mem");
    let zip_path = tmp.path().join("project_bundle.zip");
    write_zip_fixture(
        &zip_path,
        &[
            ("docs/annual_report_2026.pdf", b"pdf"),
            ("src/search/query_dsl.rs", b"pub fn parse() {}"),
            ("src/search/helper.rs", b"pub fn help() {}"),
            ("media/cover.png", b"png"),
        ],
    );

    let mut engine = new_isolated_engine(tmp.path().join("_engine_data"));
    let uri = ArchiveUri::new(zip_path, "");

    // Archive DSL search
    let arc_gen = engine.search_archive(
        uri.clone(),
        SearchOptions {
            filter: FilterSpec {
                query: "ext:rs query".to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );
    let arc_snap = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == arc_gen => Some(s),
        _ => None,
    })
    .expect("archive search completed");
    assert!(matches!(arc_snap.location, BrowseLocation::Archive(_)));
    assert_eq!(arc_snap.entries.len(), 1);
    assert_eq!(arc_snap.entries[0].name, "query_dsl.rs");

    // Archive fuzzy fallback
    let arc_fuzzy_gen = engine.search_archive(
        uri,
        SearchOptions {
            filter: FilterSpec {
                query: "arpt26".to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );
    let arc_fuzzy = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == arc_fuzzy_gen => Some(s),
        _ => None,
    })
    .expect("archive fuzzy search completed");
    assert!(arc_fuzzy.is_similar_fallback);
    assert_eq!(arc_fuzzy.entries.len(), 1);
    assert_eq!(arc_fuzzy.entries[0].name, "annual_report_2026.pdf");

    // In-memory remote search (DSL + fuzzy)
    let remote_loc = BrowseLocation::Remote(RemoteUri::new(
        "sftp-prod",
        shell_files::RemoteProtocol::Sftp,
        "prod.local",
        22,
        "/releases",
    ));
    let mem_entries = vec![
        make_synthetic_entry(
            PathBuf::from("/releases/invoice_q4_2026.pdf"),
            "invoice_q4_2026.pdf",
            8192,
            1_773_576_000,
        ),
        make_synthetic_entry(
            PathBuf::from("/releases/deploy_script.sh"),
            "deploy_script.sh",
            512,
            1_773_576_000,
        ),
        make_synthetic_entry(
            PathBuf::from("/releases/metrics_dashboard.json"),
            "metrics_dashboard.json",
            4096,
            1_773_576_000,
        ),
    ];

    let mem_gen = engine.search_in_memory(
        remote_loc.clone(),
        mem_entries.clone(),
        SearchOptions {
            filter: FilterSpec {
                query: "invoice ext:pdf size:>1kb".to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );
    let mem_snap = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == mem_gen => Some(s),
        _ => None,
    })
    .expect("in-memory search completed");
    assert_eq!(mem_snap.location, remote_loc);
    assert_eq!(mem_snap.entries.len(), 1);
    assert_eq!(mem_snap.entries[0].name, "invoice_q4_2026.pdf");
    assert!(!mem_snap.entries[0].match_spans.is_empty());

    let mem_fuzzy_gen = engine.search_in_memory(
        remote_loc,
        mem_entries,
        SearchOptions {
            filter: FilterSpec {
                query: "mdsh".to_string(),
                ..FilterSpec::default()
            },
            ..SearchOptions::default()
        },
    );
    let mem_fuzzy = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::SearchCompleted(s) if s.generation == mem_fuzzy_gen => Some(s),
        _ => None,
    })
    .expect("in-memory fuzzy search completed");
    assert!(mem_fuzzy.is_similar_fallback);
    assert_eq!(mem_fuzzy.entries[0].name, "metrics_dashboard.json");
}

// ---------------------------------------------------------------------------
// 4. Child Dir Sizes: Index Fast Path + LRU Cache Fallback + Auto Invalidation (SR-P2-01)
// ---------------------------------------------------------------------------

#[test]
fn engine_child_dir_sizes_index_fast_path_cache_fallback_and_invalidation() {
    let tmp = TempDir::new("child-sizes");
    let parent = tmp.path().join("root");
    let sub_a = parent.join("sub_a");
    let sub_b = parent.join("sub_b");
    fs::create_dir_all(&sub_a).expect("mkdir sub_a");
    fs::create_dir_all(&sub_b).expect("mkdir sub_b");
    fs::write(sub_a.join("a.bin"), vec![1u8; 1024]).expect("write a.bin");
    fs::write(sub_b.join("b.bin"), vec![2u8; 2048]).expect("write b.bin");

    let mut engine = new_isolated_engine(tmp.path().join("_engine_data"));
    engine.invalidate_dir_size_cache(&parent);

    // 4a. Index fast path (zero disk I/O — even works for a virtual unmounted path)
    let virtual_parent = tmp.path().join("virtual_indexed_only");
    let expected_indexed = vec![FolderSizeResult {
        path: virtual_parent.join("indexed_child"),
        total_bytes: 99_999,
        file_count: 12,
        dir_count: 3,
        cancelled: false,
    }];
    engine.set_index_search_provider(Some(Arc::new(StubIndexProvider::ready_with(
        Vec::new(),
        Some(expected_indexed.clone()),
    ))));

    let _cancel_idx = engine.request_child_dir_sizes(virtual_parent.clone(), Vec::new());
    let (idx_sizes, from_idx) = wait_for_event(&engine, Duration::from_secs(3), |ev| match ev {
        FilesEvent::ChildDirSizesComputed {
            parent: p,
            sizes,
            from_index,
        } if p == virtual_parent => Some((sizes, from_index)),
        _ => None,
    })
    .expect("index child dir sizes event");
    assert!(from_idx, "expected from_index == true on index fast path");
    assert_eq!(idx_sizes, expected_indexed);

    // 4b. Fallback path via shared_dir_size_cache() when index provider is cleared
    engine.set_index_search_provider(None);
    let _cancel_fb =
        engine.request_child_dir_sizes(parent.clone(), vec![sub_a.clone(), sub_b.clone()]);
    let (fb_sizes, from_idx_fb) = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::ChildDirSizesComputed {
            parent: p,
            sizes,
            from_index,
        } if p == parent => Some((sizes, from_index)),
        _ => None,
    })
    .expect("fallback child dir sizes event");
    assert!(!from_idx_fb, "expected from_index == false on cache fallback");
    assert_eq!(fb_sizes.len(), 2);
    assert_eq!(
        fb_sizes
            .iter()
            .find(|r| r.path == sub_a)
            .expect("sub_a size")
            .total_bytes,
        1024
    );
    assert_eq!(
        fb_sizes
            .iter()
            .find(|r| r.path == sub_b)
            .expect("sub_b size")
            .total_bytes,
        2048
    );
    assert_eq!(
        shared_dir_size_cache()
            .get_cached(&sub_a)
            .expect("sub_a cached")
            .total_bytes,
        1024
    );

    // 4c. Explicit invalidation + recomputation after mutation
    fs::write(sub_a.join("a2.bin"), vec![3u8; 512]).expect("write a2.bin");
    engine.invalidate_dir_size_cache(&sub_a);
    assert!(shared_dir_size_cache().get_cached(&sub_a).is_none());

    let _cancel_recompute =
        engine.request_child_dir_sizes(parent.clone(), vec![sub_a.clone()]);
    let (updated_sizes, _) = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::ChildDirSizesComputed {
            parent: p,
            sizes,
            from_index,
        } if p == parent && !from_index => Some((sizes, from_index)),
        _ => None,
    })
    .expect("recomputed child dir size");
    assert_eq!(updated_sizes[0].total_bytes, 1536);

    // 4d. Watcher auto-invalidation when a watched directory receives a filesystem change
    let watch_gen = engine.navigate(
        BrowseLocation::Local(sub_a.clone()),
        SortSpec::default(),
        FilterSpec::default(),
    );
    wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::DirLoaded(s) if s.generation == watch_gen => Some(()),
        _ => None,
    })
    .expect("watched sub_a DirLoaded");
    assert!(
        shared_dir_size_cache().get_cached(&sub_a).is_some(),
        "sub_a should still be cached before disk write"
    );

    fs::write(sub_a.join("watched_delta.bin"), vec![9u8; 256]).expect("trigger watcher delta");
    let saw_change = wait_for_event(&engine, Duration::from_secs(5), |ev| match ev {
        FilesEvent::DirectoryChanged(_) | FilesEvent::DirDeltaApplied(_) => Some(true),
        _ => None,
    });
    assert!(
        saw_change.unwrap_or(false),
        "expected IOCP watcher DirectoryChanged or DirDeltaApplied"
    );
    assert!(
        shared_dir_size_cache().get_cached(&sub_a).is_none(),
        "expected watcher event to auto-invalidate shared_dir_size_cache for sub_a"
    );
    engine.stop_watching();
}

// ---------------------------------------------------------------------------
// 5. Smart Folders CRUD + Cross-Restart Persistence + Corrupt File Recovery (SR-P2-02)
// ---------------------------------------------------------------------------

#[test]
fn engine_smart_folders_crud_events_persistence_and_corrupt_recovery() {
    let tmp = TempDir::new("smart-folders");
    let data_dir = tmp.path().join("_engine_data");

    let def_rust = SmartFolderDef {
        id: "sf-rust-large".to_string(),
        name: "Large Rust Sources".to_string(),
        query: "ext:rs size:>10kb".to_string(),
        root: Some(tmp.path().to_path_buf()),
        scope: SearchScope::CurrentFolder,
        category: SearchCategoryFilter::Document,
        use_regex: false,
        match_case: false,
    };
    let def_recent = SmartFolderDef {
        id: "sf-recent-pdf".to_string(),
        name: "Recent PDFs".to_string(),
        query: "dm:7d ext:pdf".to_string(),
        root: None,
        scope: SearchScope::Global,
        category: SearchCategoryFilter::Document,
        use_regex: false,
        match_case: false,
    };

    {
        let mut engine = new_isolated_engine(data_dir.clone());
        assert!(engine.smart_folders().is_empty());

        engine
            .save_smart_folder(def_rust.clone())
            .expect("save def_rust");
        let ev1 = wait_for_event(&engine, Duration::from_secs(2), |ev| match ev {
            FilesEvent::SmartFoldersUpdated(list) => Some(list),
            _ => None,
        })
        .expect("SmartFoldersUpdated after first save");
        assert_eq!(ev1, vec![def_rust.clone()]);

        // Upsert update + insert second folder
        let mut updated_rust = def_rust.clone();
        updated_rust.name = "Big Rust Files".to_string();
        engine
            .save_smart_folder(updated_rust.clone())
            .expect("update def_rust");
        engine
            .save_smart_folder(def_recent.clone())
            .expect("save def_recent");
        assert_eq!(engine.smart_folders(), vec![updated_rust, def_recent.clone()]);
    }

    // Reload in a brand-new FilesEngine instance pointing to the same data_dir
    {
        let mut engine2 = new_isolated_engine(data_dir.clone());
        let loaded = engine2.smart_folders();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "Big Rust Files");
        assert_eq!(loaded[1].id, "sf-recent-pdf");

        // Remove missing id returns false and does not emit an event
        assert!(!engine2.remove_smart_folder("does-not-exist").expect("remove missing"));
        assert!(engine2.poll_events().is_empty());

        // Remove existing id returns true and broadcasts SmartFoldersUpdated
        assert!(engine2.remove_smart_folder("sf-rust-large").expect("remove existing"));
        let ev_after_remove = wait_for_event(&engine2, Duration::from_secs(2), |ev| match ev {
            FilesEvent::SmartFoldersUpdated(list) => Some(list),
            _ => None,
        })
        .expect("SmartFoldersUpdated after remove");
        assert_eq!(ev_after_remove, vec![def_recent.clone()]);
    }

    // Confirm deletion persisted across restart
    {
        let engine3 = new_isolated_engine(data_dir.clone());
        assert_eq!(engine3.smart_folders(), vec![def_recent]);
    }

    // Corrupt smart_folders.json must fall back gracefully instead of failing engine boot
    fs::write(data_dir.join("smart_folders.json"), "{ invalid json !!!").expect("corrupt json");
    let recovered = new_isolated_engine(data_dir);
    assert!(recovered.smart_folders().is_empty());
}

// ---------------------------------------------------------------------------
// 6. Crate-Root Re-Exports Smoke Verification
// ---------------------------------------------------------------------------

#[test]
fn crate_root_module2_reexports_are_usable() {
    let q = append_search_token("report", "ext:pdf");
    let q = append_search_token(&q, "size:>1mb");
    let tokens = parse_search_tokens(&q);
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens[0].kind, SearchTokenKind::Ext);
    assert_eq!(tokens[1].kind, SearchTokenKind::Size);
    assert_eq!(remove_search_token(&q, "ext:pdf"), "report size:>1mb");

    let local_cache = DirSizeCache::with_capacity(8);
    assert!(local_cache.is_empty());
    assert!(!SmartFolderStore::default_presets().is_empty());
}

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::service::engine::SearchEngine;
use crate::service::types::{
    IndexBackendTier, SearchCategory, SearchEngineConfig, SearchQueryRequest, SearchSortColumn,
};

fn unique_temp_dir(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "nanosearch_engine_{tag}_{}_{}",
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
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn search_engine_end_to_end_fallback_spotlight_subdir_frecency_and_snapshot() {
    let root = unique_temp_dir("e2e");
    let sub = root.join("src");
    fs::create_dir_all(&sub).unwrap();
    let f1 = sub.join("alpha_report.md");
    let f2 = sub.join("beta_report.md");
    let f3 = sub.join("财务报表.xlsx");
    fs::write(&f1, b"hello world").unwrap();
    fs::write(&f2, b"second file").unwrap();
    fs::write(&f3, b"xlsx payload").unwrap();

    let snap_path = root.join("index.nsidx");
    let frecency_path = root.join("frecency.json");

    let cfg = SearchEngineConfig {
        prefer_ntfs_service: false,
        fallback_roots: vec![sub.to_string_lossy().to_string()],
        snapshot_path: Some(snap_path.clone()),
        frecency_path: Some(frecency_path.clone()),
        ..Default::default()
    };

    let engine = SearchEngine::new(cfg.clone());
    engine.start_background_indexing();
    wait_until_indexed(&engine, 3);

    let st = engine.status();
    assert_eq!(st.tier, IndexBackendTier::TierCPortableFallback);
    assert!(st.total_entries >= 3);

    // 1. Standard query + Chinese pinyin initials.
    let py_resp = engine.query(&SearchQueryRequest {
        query: "cwbb".to_string(),
        parent_filter: Some(sub.clone()),
        ..Default::default()
    });
    assert_eq!(py_resp.hits.len(), 1);
    assert_eq!(py_resp.hits[0].name, "财务报表.xlsx");

    // 2. Spotlight bounded query.
    let spot = engine.query_spotlight("report", 5, 50);
    assert!(spot.hits.len() >= 2);

    // 3. NanoFiles directory-scoped query.
    assert!(engine.is_path_indexed(&sub));
    let sub_hits = engine
        .query_under_directory(&sub, "alpha", 50, 4, false)
        .expect("indexed sub dir");
    assert_eq!(sub_hits.len(), 1);
    assert_eq!(sub_hits[0].name, "alpha_report.md");

    // 4. Viewport hydration.
    let hydrated = engine.hydrate_paths(&[sub_hits[0].node_id]);
    assert_eq!(hydrated.len(), 1);
    assert_eq!(hydrated[0].1, Some(11));

    // 5. Frecency boosts beta_report.md above alpha_report.md.
    engine.record_open(&f2);
    engine.record_open(&f2);
    let ranked = engine.query(&SearchQueryRequest {
        query: "report".to_string(),
        category: SearchCategory::Document,
        sort_by: SearchSortColumn::Relevance,
        parent_filter: Some(sub.clone()),
        ..Default::default()
    });
    assert_eq!(ranked.hits.len(), 2);
    assert_eq!(ranked.hits[0].name, "beta_report.md");
    assert!(ranked.hits[0].run_count >= 2);

    // 6. Snapshot persistence and cold-start instant reload.
    engine.shutdown();
    assert!(snap_path.exists());
    assert!(frecency_path.exists());

    let reloaded = SearchEngine::new(cfg);
    let instant = reloaded.query(&SearchQueryRequest {
        query: "beta_report".to_string(),
        parent_filter: Some(sub.clone()),
        ..Default::default()
    });
    assert_eq!(instant.hits.len(), 1);
    assert_eq!(instant.hits[0].name, "beta_report.md");

    reloaded.clear_frecency_and_snapshot();
    assert!(!snap_path.exists());
    assert!(!frecency_path.exists());

    let _ = fs::remove_dir_all(&root);
}

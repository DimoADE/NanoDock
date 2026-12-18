use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use crate::fallback::walk_scanner::scan_fallback_roots;
use crate::fallback::watcher::apply_fallback_path_event;
use crate::index::volume_index::ExcludeFilter;
use crate::query::executor::execute_query;
use crate::query::frecency::FrecencyStore;
use crate::service::types::SearchQueryRequest;

fn unique_temp_dir(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "nanosearch_fallback_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    fs::create_dir_all(&base).expect("create temp dir");
    base
}

#[test]
fn fallback_scanner_indexes_tree_pinyin_metadata_and_excludes() {
    let root = unique_temp_dir("scan");
    let docs = root.join("docs");
    let skipped = root.join("node_modules");
    fs::create_dir_all(&docs).unwrap();
    fs::create_dir_all(&skipped).unwrap();

    fs::write(docs.join("nanosearch-spec.md"), b"hello nanosearch").unwrap();
    fs::write(docs.join("项目计划.xlsx"), b"0123456789").unwrap();
    fs::write(skipped.join("ignored-lib.js"), b"should skip").unwrap();

    let exclude = ExcludeFilter::from_patterns(&["node_modules".to_string()]);
    let cancel = AtomicBool::new(false);
    let vols = scan_fallback_roots(std::slice::from_ref(&root), &exclude, &cancel, true);
    assert_eq!(vols.len(), 1);

    let arc_vols: Vec<Arc<_>> = vols.into_iter().map(Arc::new).collect();
    let frecency = FrecencyStore::new();
    let gen_counter = AtomicU64::new(1);

    let req = SearchQueryRequest {
        query: "xmjh".to_string(),
        parent_filter: Some(root.clone()),
        ..Default::default()
    };
    let resp = execute_query(&arc_vols, &req, &frecency, true, &gen_counter, 1);
    assert_eq!(resp.hits.len(), 1);
    assert_eq!(resp.hits[0].name, "项目计划.xlsx");
    assert!(!resp.needs_hydration);
    assert_eq!(resp.hits[0].size_bytes, Some(10));
    assert!(resp.hits[0].modified_epoch_secs.is_some());
    let rows = crate::hydrate::worker::hydrate_nodes(&arc_vols, &[resp.hits[0].node_id]);
    assert_eq!(rows[0].1, Some(10));

    let req_ignored = SearchQueryRequest {
        query: "ignored-lib".to_string(),
        parent_filter: Some(root.clone()),
        ..Default::default()
    };
    let resp_ignored = execute_query(&arc_vols, &req_ignored, &frecency, true, &gen_counter, 1);
    assert!(resp_ignored.hits.is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fallback_incremental_event_adds_updates_and_removes_entries() {
    let root = unique_temp_dir("event");
    let exclude = ExcludeFilter::default();
    let cancel = AtomicBool::new(false);
    let mut vols = scan_fallback_roots(std::slice::from_ref(&root), &exclude, &cancel, true);
    assert_eq!(vols.len(), 1);
    let vol = &mut vols[0];

    let created = root.join("live-added.txt");
    fs::write(&created, b"12345").unwrap();
    assert!(apply_fallback_path_event(vol, &created, false, &exclude, true));

    let frecency = FrecencyStore::new();
    let gen_counter = AtomicU64::new(1);
    let req = SearchQueryRequest {
        query: "live-added".to_string(),
        parent_filter: Some(root.clone()),
        ..Default::default()
    };
    assert!(vol.live_count >= 1);
    fs::remove_file(&created).unwrap();
    assert!(apply_fallback_path_event(vol, &created, true, &exclude, true));

    let arc_vols = vec![Arc::new(vols.remove(0))];
    let resp = execute_query(&arc_vols, &req, &frecency, true, &gen_counter, 1);
    assert!(resp.hits.is_empty());

    let _ = fs::remove_dir_all(&root);
}

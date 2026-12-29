//! Integration test suite for Module 2 Wave 1 (`SR-P1-03`, `SR-P1-04`, `SR-P2-01`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use shell_search::index::dir_sizes::{IndexedChildDirSize, compute_child_dir_sizes};
use shell_search::index::tree_path::{build_full_path, find_node_by_path};
use shell_search::index::volume_index::{ExcludeFilter, LazyMeta, PARENT_ROOT, VolumeIndex};
use shell_search::query::executor::execute_query;
use shell_search::query::frecency::FrecencyStore;
use shell_search::query::fuzzy::{ascii_char_mask, fuzzy_match_subsequence};
use shell_search::query::pinyin::extract_pinyin_initials_string;
use shell_search::service::engine::SearchEngine;
use shell_search::service::types::{
    SearchEngineConfig, SearchQueryRequest, SearchQueryResponse,
};
use shell_search::snapshot::mmap_store::{
    MMAP_COLUMN_ALIGN, MMAP_SNAPSHOT_MAGIC, load_mapped_snapshot, open_mapped_snapshot,
    save_mapped_snapshot_atomic,
};
use shell_search::snapshot::store::{load_snapshot, save_snapshot_atomic};
use shell_search::usn::types::{Fid, VolumeFsKind, file_attr};

fn unique_temp_path(tag: &str, ext: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!(
        "nanosearch_sr_m2_{tag}_{}_{nanos}.{ext}",
        std::process::id()
    ))
}

fn unique_temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "nanosearch_sr_m2_{tag}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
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

// ===========================================================================
// SR-P1-03: ASCII char_mask, fuzzy_match_subsequence, Similar Results fallback
// ===========================================================================

#[test]
fn sr_p1_03_ascii_char_mask_bit_layout_and_containment() {
    assert_eq!(ascii_char_mask(""), 0);
    assert_eq!(ascii_char_mask("a"), 1u32 << 0);
    assert_eq!(ascii_char_mask("A"), 1u32 << 0);
    assert_eq!(ascii_char_mask("z"), 1u32 << 25);
    assert_eq!(ascii_char_mask("Z"), 1u32 << 25);

    // Digits 0..=9 map into bits 26..=30.
    let all_digits = ascii_char_mask("0123456789");
    assert_eq!(all_digits, 0b11111u32 << 26);

    // Punctuation and non-ASCII map into bit 31.
    assert_eq!(ascii_char_mask("_-./"), 1u32 << 31);
    assert_eq!(ascii_char_mask("项目"), 1u32 << 31);

    // Necessary-condition containment property for subsequence & substring matching.
    let hay_mask = ascii_char_mask("nanofiles_transfer.rs");
    let ndl_mask = ascii_char_mask("nftr");
    assert_eq!(hay_mask & ndl_mask, ndl_mask);

    let miss_mask = ascii_char_mask("xyz");
    assert_ne!(hay_mask & miss_mask, miss_mask);
}

#[test]
fn sr_p1_03_fuzzy_subsequence_scoring_boundaries_and_utf8_spans() {
    let m = fuzzy_match_subsequence("nanofiles_transfer.rs", "nftr")
        .expect("nftr must match nanofiles_transfer.rs");
    assert!(m.score > 0);
    assert!(!m.spans.is_empty());
    // Every span must be valid UTF-8 boundaries and reconstruct the matched characters.
    let mut joined = String::new();
    for sp in &m.spans {
        assert!(sp.start < sp.end && sp.end <= "nanofiles_transfer.rs".len());
        joined.push_str(&"nanofiles_transfer.rs"[sp.start..sp.end]);
    }
    assert!(joined.eq_ignore_ascii_case("nftr"));

    // Prefix + CamelCase/word-boundary matches must outscore mid-word scattered matches.
    let camel = fuzzy_match_subsequence("NanoFilesTransfer.rs", "nft").expect("camel match");
    let scattered = fuzzy_match_subsequence("unfiltered_extra_data.rs", "nft").expect("scattered");
    assert!(
        camel.score > scattered.score,
        "boundary/prefix match ({}) should beat scattered ({})",
        camel.score,
        scattered.score
    );

    // Consecutive prefix match merges into a single contiguous span.
    let exact = fuzzy_match_subsequence("cargo_workspace.toml", "cargo").expect("prefix");
    assert_eq!(exact.spans.len(), 1);
    assert_eq!(exact.spans[0].start, 0);
    assert_eq!(exact.spans[0].end, 5);

    // Unicode / CJK filenames produce valid UTF-8 byte offsets.
    let uni = "项目_NanoFiles_传输.rs";
    let um = fuzzy_match_subsequence(uni, "项nf传").expect("unicode subsequence");
    for sp in &um.spans {
        assert!(uni.is_char_boundary(sp.start));
        assert!(uni.is_char_boundary(sp.end));
    }

    assert!(fuzzy_match_subsequence("alpha.rs", "zzz").is_none());
    assert!(fuzzy_match_subsequence("", "a").is_none());
}

#[test]
fn sr_p1_03_volume_index_char_masks_sync_across_mutations_and_compaction() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{mask-sync}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    let skip = vol.push_resolved_record(Fid::from_ntfs(1), PARENT_ROOT, "skip_me", 0, None);
    let keep = vol.push_resolved_record(Fid::from_ntfs(2), PARENT_ROOT, "alpha.rs", 0, None);
    assert_eq!(vol.char_mask_of(skip), ascii_char_mask("skip_me"));
    assert_eq!(vol.char_mask_of(keep), ascii_char_mask("alpha.rs"));

    vol.update_node_in_place(keep, PARENT_ROOT, "nanofiles_transfer.rs", 0, None);
    assert_eq!(vol.char_mask_of(keep), ascii_char_mask("nanofiles_transfer.rs"));

    vol.apply_exclude_filter(&ExcludeFilter::from_patterns(&["skip_me".to_string()]));
    assert_eq!(vol.len(), 1);
    assert_eq!(vol.char_masks.len(), 1);
    assert_eq!(vol.char_mask_of(0), ascii_char_mask("nanofiles_transfer.rs"));

    vol.mark_deleted(0);
    assert_eq!(vol.char_mask_of(0), 0);
}

#[test]
fn sr_p1_03_executor_similar_fallback_subsequence_typo_and_opt_out() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{fuzzy-exec}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    let src = vol.push_resolved_record(
        Fid::from_ntfs(10),
        PARENT_ROOT,
        "src",
        file_attr::DIRECTORY,
        None,
    );
    vol.push_resolved_record(Fid::from_ntfs(20), src, "nanofiles_transfer.rs", 0, None);
    vol.push_resolved_record(Fid::from_ntfs(21), src, "NanoDock.exe", 0, None);
    vol.push_resolved_record(Fid::from_ntfs(22), src, "readme.md", 0, None);
    let cn = "项目计划.xlsx";
    let py = extract_pinyin_initials_string(cn);
    vol.push_resolved_record(Fid::from_ntfs(23), src, cn, 0, Some(&py));

    let vols = [Arc::new(vol)];
    let frecency = FrecencyStore::new();
    let gen_c = AtomicU64::new(1);

    // 1. Exact substring match does NOT trigger similar fallback.
    let exact = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "transfer".to_string(),
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(!exact.is_similar_fallback);
    assert_eq!(exact.hits.len(), 1);
    assert_eq!(exact.hits[0].name, "nanofiles_transfer.rs");

    // 2. Pinyin exact match still works (never falsely pruned by char_mask).
    let pinyin_resp = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "xmjh".to_string(),
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(!pinyin_resp.is_similar_fallback);
    assert_eq!(pinyin_resp.hits.len(), 1);
    assert_eq!(pinyin_resp.hits[0].name, "项目计划.xlsx");

    // 3. Exact 0 hits + fuzzy=true -> subsequence similar fallback ("nftr" -> nanofiles_transfer.rs).
    let fuzzy_resp = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "nftr ext:rs".to_string(),
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(fuzzy_resp.is_similar_fallback);
    assert_eq!(fuzzy_resp.hits.len(), 1);
    assert_eq!(fuzzy_resp.hits[0].name, "nanofiles_transfer.rs");
    assert!(!fuzzy_resp.hits[0].name_spans.is_empty());

    // 4. Typo tolerance ("nanodocm" -> "NanoDock.exe").
    let typo_resp = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "nanodocm".to_string(),
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(typo_resp.is_similar_fallback);
    assert_eq!(typo_resp.hits.len(), 1);
    assert_eq!(typo_resp.hits[0].name, "NanoDock.exe");

    // 5. fuzzy=false disables similar-results fallback.
    let disabled = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "nftr".to_string(),
            fuzzy: false,
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(!disabled.is_similar_fallback);
    assert!(disabled.hits.is_empty());

    // 6. Pure operator query with 0 hits must NOT trigger similar fallback.
    let pure_op = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "ext:nonexistent".to_string(),
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(!pure_op.is_similar_fallback);
    assert!(pure_op.hits.is_empty());

    // 7. Regex mode with 0 hits must NOT trigger similar fallback.
    let re_miss = execute_query(
        &vols,
        &SearchQueryRequest {
            query: "^nftr$".to_string(),
            use_regex: true,
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert!(!re_miss.is_similar_fallback);
    assert!(re_miss.hits.is_empty());
}

// ===========================================================================
// SR-P1-04: Zero-copy Win32 mmap columnar snapshot (NSIDX02M) + compatibility
// ===========================================================================

#[test]
fn sr_p1_04_mmap_snapshot_zero_copy_roundtrip_alignment_and_corruption_checks() {
    // Build 2 volumes: NTFS (with tombstone, pinyin, USN, live mtime) + FallbackWalk (dense meta).
    let mut ntfs = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{mmap-ntfs}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    ntfs.usn_journal_id = 0x1234_5678_9ABC;
    ntfs.last_usn = 98_765;
    let gone = ntfs.push_resolved_record(Fid::from_ntfs(1), PARENT_ROOT, "deleted.tmp", 0, None);
    let dir = ntfs.push_resolved_record(
        Fid::from_ntfs(10),
        PARENT_ROOT,
        "Workspace",
        file_attr::DIRECTORY,
        None,
    );
    let f_rs = ntfs.push_resolved_record(Fid::from_ntfs(20), dir, "nanofiles_transfer.rs", 0, None);
    let cn_name = "设计文档.md";
    let cn_py = extract_pinyin_initials_string(cn_name);
    let f_cn = ntfs.push_resolved_record(Fid::from_ntfs(21), dir, cn_name, 0, Some(&cn_py));
    ntfs.set_node_usn(f_rs, 50_000);
    ntfs.set_node_modified_secs(f_cn, 1_795_000_000);
    ntfs.mark_deleted(gone);

    let mut walk = VolumeIndex::new(
        1,
        r"D:\".to_string(),
        "fallback://D:".to_string(),
        "Data".to_string(),
        VolumeFsKind::FallbackWalk,
    );
    let w_dir = walk.push_resolved_record(
        Fid((0xABCDu128 << 64) | 1),
        PARENT_ROOT,
        "Media",
        file_attr::DIRECTORY,
        None,
    );
    let w_file = walk.push_resolved_record(
        Fid((0xABCDu128 << 64) | 2),
        w_dir,
        "clip.mp4",
        0,
        None,
    );
    walk.set_node_known_meta(w_file, 1_048_576, 1_796_000_000);

    let mmap_path = unique_temp_path("mmap_rt", "nsidxm");
    let _ = fs::remove_file(&mmap_path);
    save_mapped_snapshot_atomic(&mmap_path, &[Arc::new(ntfs), Arc::new(walk)])
        .expect("save NSIDX02M");

    // 1. Open via Win32 CreateFileMappingW + MapViewOfFile and verify zero-copy aligned columns.
    {
        let mapped = open_mapped_snapshot(&mmap_path)
            .expect("open ok")
            .expect("valid mapped snapshot");
        assert_eq!(&mapped.as_bytes()[..8], MMAP_SNAPSHOT_MAGIC);
        assert_eq!(mapped.volume_count(), 2);

        let v0 = mapped.volume(0).expect("vol 0");
        assert_eq!(v0.mount_point(), r"C:\");
        assert_eq!(v0.usn_journal_id(), 0x1234_5678_9ABC);
        assert_eq!(v0.last_usn(), 98_765);
        // Deleted tombstone was compacted out on write -> 3 live nodes.
        assert_eq!(v0.node_count(), 3);
        assert_eq!(v0.parent_ids().len(), 3);
        assert_eq!(v0.attr_bits().len(), 3);
        assert_eq!(v0.ext_ids().len(), 3);
        assert_eq!(v0.char_masks().len(), 3);
        assert_eq!(v0.name_spans().len(), 3);
        assert_eq!(v0.name_of(0), "Workspace");
        assert_eq!(v0.name_of(1), "nanofiles_transfer.rs");
        assert_eq!(v0.name_of(2), "设计文档.md");
        assert_eq!(v0.parent_ids()[1], 0);
        assert_eq!(v0.parent_ids()[2], 0);
        assert_eq!(v0.char_masks()[1], ascii_char_mask("nanofiles_transfer.rs"));

        // Verify 8-byte alignment of mapped column pointers.
        assert_eq!((v0.parent_ids().as_ptr() as usize) % MMAP_COLUMN_ALIGN, 0);
        assert_eq!((v0.char_masks().as_ptr() as usize) % MMAP_COLUMN_ALIGN, 0);
        assert_eq!((v0.name_spans().as_ptr() as usize) % MMAP_COLUMN_ALIGN, 0);

        // Materialize to VolumeIndex and verify full query & path fidelity.
        let loaded = mapped.to_volume_indexes().expect("to_volume_indexes");
        assert_eq!(loaded.len(), 2);
        let mut full = String::new();
        build_full_path(&loaded[0], 2, &mut full);
        assert_eq!(full, r"C:\Workspace\设计文档.md");
        assert_eq!(loaded[0].pinyin_of(2), Some(cn_py.as_str()));
        assert_eq!(loaded[0].node_usn_of(1), 50_000);
        assert_eq!(loaded[0].modified_epoch_of(2), Some(1_795_000_000));
        assert_eq!(loaded[1].size_bytes_of(1), Some(1_048_576));
        assert_eq!(loaded[1].modified_epoch_of(1), Some(1_796_000_000));
    }

    // 2. Unified `load_snapshot` transparently loads NSIDX02M files.
    let via_unified = load_snapshot(&mmap_path)
        .expect("unified load ok")
        .expect("unified valid");
    assert_eq!(via_unified.len(), 2);
    assert_eq!(via_unified[0].live_count, 3);

    // 3. Corrupted byte fails CRC32 check and returns Ok(None) safely.
    let mut raw = fs::read(&mmap_path).expect("read mapped bytes");
    let last = raw.len() - 1;
    raw[last] ^= 0x55;
    fs::write(&mmap_path, &raw).expect("write corrupted bytes");
    assert!(open_mapped_snapshot(&mmap_path).expect("no err").is_none());
    assert!(load_mapped_snapshot(&mmap_path).expect("no err").is_none());

    // 4. Existing NSIDX02 compressed snapshot format remains 100% compatible.
    let legacy_path = unique_temp_path("legacy_nsidx02", "nsidx");
    let mut simple = VolumeIndex::new(
        0,
        r"E:\".to_string(),
        r"\\?\Volume{legacy02}\".to_string(),
        "Legacy".to_string(),
        VolumeFsKind::Ntfs,
    );
    simple.push_resolved_record(Fid::from_ntfs(5), PARENT_ROOT, "compat.txt", 0, None);
    save_snapshot_atomic(&legacy_path, &[Arc::new(simple)]).expect("save NSIDX02");
    let loaded_legacy = load_snapshot(&legacy_path)
        .expect("load NSIDX02 ok")
        .expect("valid NSIDX02");
    assert_eq!(loaded_legacy.len(), 1);
    assert_eq!(loaded_legacy[0].name_of(0), "compat.txt");

    let _ = fs::remove_file(&mmap_path);
    let _ = fs::remove_file(&legacy_path);
}

// ===========================================================================
// SR-P2-01: Single-pass in-memory subtree folder size aggregation
// ===========================================================================

#[test]
fn sr_p2_01_compute_child_dir_sizes_single_pass_nested_deleted_and_mixed_meta() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{dirsize}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    let work = vol.push_resolved_record(
        Fid::from_ntfs(10),
        PARENT_ROOT,
        "Work",
        file_attr::DIRECTORY,
        None,
    );
    let alpha = vol.push_resolved_record(
        Fid::from_ntfs(11),
        work,
        "Alpha",
        file_attr::DIRECTORY,
        None,
    );
    let alpha_sub = vol.push_resolved_record(
        Fid::from_ntfs(12),
        alpha,
        "Nested",
        file_attr::DIRECTORY,
        None,
    );
    let beta = vol.push_resolved_record(
        Fid::from_ntfs(13),
        work,
        "Beta",
        file_attr::DIRECTORY,
        None,
    );
    let empty_dir = vol.push_resolved_record(
        Fid::from_ntfs(14),
        work,
        "Empty",
        file_attr::DIRECTORY,
        None,
    );
    let deleted_dir = vol.push_resolved_record(
        Fid::from_ntfs(15),
        work,
        "Removed",
        file_attr::DIRECTORY,
        None,
    );

    // Sibling file directly under Work (must NOT be attributed to Alpha/Beta/Empty).
    let sibling_file = vol.push_resolved_record(Fid::from_ntfs(20), work, "notes.txt", 0, None);
    vol.set_meta(
        sibling_file,
        LazyMeta {
            size_bytes: 99_999,
            modified_epoch_secs: 100,
        },
    );

    // Files under Alpha (one via meta_cache, one deeply nested via dense known meta).
    let a1 = vol.push_resolved_record(Fid::from_ntfs(21), alpha, "a1.bin", 0, None);
    let a2 = vol.push_resolved_record(Fid::from_ntfs(22), alpha_sub, "a2.bin", 0, None);
    let a_del = vol.push_resolved_record(Fid::from_ntfs(23), alpha_sub, "gone.bin", 0, None);
    vol.set_meta(
        a1,
        LazyMeta {
            size_bytes: 1_000,
            modified_epoch_secs: 100,
        },
    );
    vol.set_node_known_meta(a2, 2_500, 200);
    vol.set_node_known_meta(a_del, 50_000, 200);
    vol.mark_deleted(a_del);

    // File under Beta.
    let b1 = vol.push_resolved_record(Fid::from_ntfs(24), beta, "big.iso", 0, None);
    vol.set_meta(
        b1,
        LazyMeta {
            size_bytes: 10_000,
            modified_epoch_secs: 300,
        },
    );

    // File under deleted_dir (must be excluded when deleted_dir is marked deleted).
    let d1 = vol.push_resolved_record(Fid::from_ntfs(25), deleted_dir, "orphan.dat", 0, None);
    vol.set_node_known_meta(d1, 8_000, 100);
    vol.mark_deleted(deleted_dir);

    let _ = empty_dir;
    let sizes = compute_child_dir_sizes(&vol, work);
    assert_eq!(
        sizes,
        vec![
            IndexedChildDirSize {
                path: PathBuf::from(r"C:\Work\Beta"),
                total_bytes: 10_000,
                file_count: 1,
                dir_count: 0,
            },
            IndexedChildDirSize {
                path: PathBuf::from(r"C:\Work\Alpha"),
                total_bytes: 3_500,
                file_count: 2,
                dir_count: 1,
            },
            IndexedChildDirSize {
                path: PathBuf::from(r"C:\Work\Empty"),
                total_bytes: 0,
                file_count: 0,
                dir_count: 0,
            },
        ]
    );

    // Also verify aggregation at volume root (PARENT_ROOT).
    let root_sizes = compute_child_dir_sizes(&vol, PARENT_ROOT);
    assert_eq!(root_sizes.len(), 1);
    assert_eq!(root_sizes[0].path, PathBuf::from(r"C:\Work"));
    // Under Work: sibling_file (99_999) + a1 (1_000) + a2 (2_500) + b1 (10_000) = 113_499.
    assert_eq!(root_sizes[0].total_bytes, 113_499);
    assert_eq!(root_sizes[0].file_count, 4);
    assert_eq!(root_sizes[0].dir_count, 4); // Alpha, Nested, Beta, Empty

    // Verify find_node_by_path resolves Work cleanly.
    assert_eq!(find_node_by_path(&vol, Path::new(r"C:\Work")), Some(work));
}

#[test]
fn sr_p2_01_search_engine_query_child_dir_sizes_and_query_with_request_e2e() {
    let root = unique_temp_dir("engine_dir_sizes");
    let sub_a = root.join("Assets");
    let sub_a_nested = sub_a.join("Icons");
    let sub_b = root.join("Code");
    fs::create_dir_all(&sub_a_nested).unwrap();
    fs::create_dir_all(&sub_b).unwrap();

    fs::write(sub_a.join("hero.png"), vec![0u8; 4_096]).unwrap();
    fs::write(sub_a_nested.join("app.ico"), vec![1u8; 1_024]).unwrap();
    fs::write(sub_b.join("nanofiles_transfer.rs"), vec![b'x'; 512]).unwrap();

    let cfg = SearchEngineConfig {
        prefer_ntfs_service: false,
        fallback_roots: vec![root.to_string_lossy().to_string()],
        ..Default::default()
    };
    let engine = SearchEngine::new(cfg);
    engine.start_background_indexing();
    wait_until_indexed(&engine, 5);

    // 1. Zero-disk-scan child folder size aggregation via SearchEngine.
    let child_sizes = engine
        .query_child_dir_sizes(&root)
        .expect("indexed root must return child dir sizes");
    assert_eq!(child_sizes.len(), 2);
    assert_eq!(child_sizes[0].path, sub_a);
    assert_eq!(child_sizes[0].total_bytes, 5_120);
    assert_eq!(child_sizes[0].file_count, 2);
    assert_eq!(child_sizes[0].dir_count, 1);

    assert_eq!(child_sizes[1].path, sub_b);
    assert_eq!(child_sizes[1].total_bytes, 512);
    assert_eq!(child_sizes[1].file_count, 1);
    assert_eq!(child_sizes[1].dir_count, 0);

    // Querying a file path or unindexed path returns None.
    assert!(engine.query_child_dir_sizes(&sub_b.join("nanofiles_transfer.rs")).is_none());
    assert!(engine.query_child_dir_sizes(Path::new(r"Z:\definitely_not_indexed_9999")).is_none());

    // 2. `SearchEngine::query_with_request` exposes `is_similar_fallback` and `name_spans`.
    let resp: SearchQueryResponse = engine.query_with_request(&SearchQueryRequest {
        query: "nftr".to_string(),
        parent_filter: Some(root.clone()),
        ..Default::default()
    });
    assert!(resp.is_similar_fallback);
    assert_eq!(resp.hits.len(), 1);
    assert_eq!(resp.hits[0].name, "nanofiles_transfer.rs");
    assert!(!resp.hits[0].name_spans.is_empty());

    engine.shutdown();
    let _ = fs::remove_dir_all(&root);
}

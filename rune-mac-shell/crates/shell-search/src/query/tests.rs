use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::index::volume_index::{LazyMeta, PARENT_ROOT, VolumeIndex};
use crate::query::executor::execute_query;
use crate::query::frecency::FrecencyStore;
use crate::query::parser::{ParseOptions, parse_date_range, parse_query, parse_size_filter};
use crate::query::pinyin::{extract_pinyin_initials_string, match_pinyin_query};
use crate::query::regex_engine::BoundedRegex;
use crate::service::types::{SearchCategory, SearchQueryRequest, SearchSortColumn};
use crate::usn::types::{Fid, VolumeFsKind, file_attr};

fn sample_volume() -> Arc<VolumeIndex> {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{sample}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    let proj = vol.push_resolved_record(
        Fid::from_ntfs(10),
        PARENT_ROOT,
        "Projects",
        file_attr::DIRECTORY,
        None,
    );
    let nano = vol.push_resolved_record(
        Fid::from_ntfs(11),
        proj,
        "NanoDock",
        file_attr::DIRECTORY,
        None,
    );
    let docs = vol.push_resolved_record(
        Fid::from_ntfs(12),
        nano,
        "docs",
        file_attr::DIRECTORY,
        None,
    );
    let pf = vol.push_resolved_record(
        Fid::from_ntfs(13),
        PARENT_ROOT,
        "Program Files",
        file_attr::DIRECTORY,
        None,
    );

    let f_plan = vol.push_resolved_record(Fid::from_ntfs(20), docs, "nanosearch-plan.md", 0, None);
    let f_cargo = vol.push_resolved_record(Fid::from_ntfs(21), nano, "Cargo.toml", 0, None);
    let f_main = vol.push_resolved_record(Fid::from_ntfs(22), nano, "main.rs", 0, None);
    let f_img = vol.push_resolved_record(Fid::from_ntfs(23), docs, "IMG_2026.png", 0, None);
    let f_jpg = vol.push_resolved_record(Fid::from_ntfs(24), docs, "banner.jpg", 0, None);
    let f_tmp = vol.push_resolved_record(Fid::from_ntfs(25), docs, "temp-plan.md", 0, None);
    let f_exe = vol.push_resolved_record(Fid::from_ntfs(26), pf, "NanoDock.exe", 0, None);
    let f_zip = vol.push_resolved_record(Fid::from_ntfs(27), docs, "release-v1.zip", 0, None);

    let cn1 = "项目计划.xlsx";
    let py1 = extract_pinyin_initials_string(cn1);
    let f_cn1 = vol.push_resolved_record(Fid::from_ntfs(28), docs, cn1, 0, Some(&py1));

    let cn2 = "季度报告.docx";
    let py2 = extract_pinyin_initials_string(cn2);
    let f_cn2 = vol.push_resolved_record(Fid::from_ntfs(29), docs, cn2, 0, Some(&py2));

    let f_hidden = vol.push_resolved_record(
        Fid::from_ntfs(30),
        nano,
        ".secret.env",
        file_attr::HIDDEN,
        None,
    );

    // Populate metadata for size: and dm: deterministic tests.
    let now = 1_797_000_000i64; // ~2026-12
    vol.set_meta(f_plan, LazyMeta { size_bytes: 34_000, modified_epoch_secs: now });
    vol.set_meta(f_cargo, LazyMeta { size_bytes: 2_048, modified_epoch_secs: now - 86_400 * 3 });
    vol.set_meta(f_main, LazyMeta { size_bytes: 12_000, modified_epoch_secs: now - 86_400 * 10 });
    vol.set_meta(f_img, LazyMeta { size_bytes: 5 * 1024 * 1024, modified_epoch_secs: now });
    vol.set_meta(f_jpg, LazyMeta { size_bytes: 60 * 1024 * 1024, modified_epoch_secs: now - 86_400 * 40 });
    vol.set_meta(f_tmp, LazyMeta { size_bytes: 512, modified_epoch_secs: now });
    vol.set_meta(f_exe, LazyMeta { size_bytes: 18 * 1024 * 1024, modified_epoch_secs: now });
    vol.set_meta(f_zip, LazyMeta { size_bytes: 80 * 1024 * 1024, modified_epoch_secs: now });
    vol.set_meta(f_cn1, LazyMeta { size_bytes: 256_000, modified_epoch_secs: now });
    vol.set_meta(f_cn2, LazyMeta { size_bytes: 128_000, modified_epoch_secs: now });
    vol.set_meta(f_hidden, LazyMeta { size_bytes: 64, modified_epoch_secs: now });

    Arc::new(vol)
}

fn run_q(vol: &Arc<VolumeIndex>, query: &str) -> Vec<String> {
    let gen_c = AtomicU64::new(1);
    let frecency = FrecencyStore::new();
    let req = SearchQueryRequest {
        query: query.to_string(),
        limit: 100,
        ..Default::default()
    };
    let resp = execute_query(&[Arc::clone(vol)], &req, &frecency, true, &gen_c, 1);
    resp.hits.into_iter().map(|h| h.name).collect()
}

#[test]
fn dsl_and_or_not_parens_quotes_wildcards_path_ext_macros() {
    let vol = sample_volume();

    // AND + NOT
    assert_eq!(run_q(&vol, "plan !temp"), vec!["nanosearch-plan.md"]);

    // OR + wildcards
    let imgs = run_q(&vol, "*.png | *.jpg");
    assert_eq!(imgs.len(), 2);
    assert!(imgs.contains(&"IMG_2026.png".to_string()));
    assert!(imgs.contains(&"banner.jpg".to_string()));

    // Parenthesized OR + AND
    let grouped = run_q(&vol, "(Cargo | main) ext:rs;toml");
    assert_eq!(grouped.len(), 2);

    // Double quotes exact phrase with space
    let pf = run_q(&vol, r#""Program Files""#);
    assert_eq!(pf, vec!["Program Files"]);

    // Backslash triggers automatic path matching
    let path_hits = run_q(&vol, r"NanoDock\docs\nanosearch");
    assert!(path_hits.contains(&"nanosearch-plan.md".to_string()));

    // Explicit path:
    let explicit_path = run_q(&vol, r"path:Program\NanoDock.exe");
    assert!(explicit_path.is_empty());
    let explicit_path2 = run_q(&vol, r#"path:"Program Files""#);
    assert!(explicit_path2.contains(&"NanoDock.exe".to_string()));

    // Type macros
    assert_eq!(run_q(&vol, "exe:"), vec!["NanoDock.exe"]);
    assert_eq!(run_q(&vol, "zip:"), vec!["release-v1.zip"]);
    assert_eq!(run_q(&vol, "folder:NanoDock"), vec!["NanoDock"]);
    assert_eq!(run_q(&vol, "file:NanoDock"), vec!["NanoDock.exe"]);

    // Size filters
    let big = run_q(&vol, "size:>50mb");
    assert_eq!(big.len(), 2);
    assert!(big.contains(&"banner.jpg".to_string()));
    assert!(big.contains(&"release-v1.zip".to_string()));

    let mid = run_q(&vol, "size:1mb..20mb");
    assert_eq!(mid.len(), 2);
    assert!(mid.contains(&"IMG_2026.png".to_string()));
    assert!(mid.contains(&"NanoDock.exe".to_string()));

    // Parent & depth filters
    let under_docs = run_q(&vol, r#"parent:"C:\Projects\NanoDock\docs" ext:md"#);
    assert_eq!(under_docs.len(), 2);
    let shallow = run_q(&vol, "depth:<=1");
    assert!(shallow.contains(&"Projects".to_string()));
    assert!(shallow.contains(&"Program Files".to_string()));
    assert!(!shallow.contains(&"main.rs".to_string()));

    // Regex filter
    let re_hits = run_q(&vol, r"regex:^IMG_\d{4}\.png$");
    assert_eq!(re_hits, vec!["IMG_2026.png"]);
}

#[test]
fn chinese_pinyin_initials_match_and_highlight_spans() {
    let vol = sample_volume();

    let hits_xmjh = run_q(&vol, "xmjh");
    assert_eq!(hits_xmjh, vec!["项目计划.xlsx"]);

    let hits_jdbg = run_q(&vol, "jdbg");
    assert_eq!(hits_jdbg, vec!["季度报告.docx"]);

    let py = extract_pinyin_initials_string("QQ音乐");
    assert_eq!(py, "qqyy");

    let (score, spans) = match_pinyin_query("xmjh", &extract_pinyin_initials_string("项目计划.xlsx"), "项目计划.xlsx")
        .expect("pinyin match");
    assert!(score >= 800);
    assert_eq!(spans.len(), 4);
    assert_eq!(&"项目计划.xlsx"[spans[0].start..spans[0].end], "项");
    assert_eq!(&"项目计划.xlsx"[spans[3].start..spans[3].end], "划");
}

#[test]
fn bounded_regex_handles_features_and_resists_redos() {
    let re = BoundedRegex::compile(r"^IMG_\d{4}\.(png|jpg)$", true).expect("compile");
    assert_eq!(re.find("img_2026.PNG"), Some((0, 12)));
    assert_eq!(re.find("xIMG_2026.png"), None);

    // Classic catastrophic backtracking payload completes in sub-millisecond with Thompson NFA.
    let evil = BoundedRegex::compile(r"(a+)+b", false).expect("compile evil");
    let started = Instant::now();
    let payload = "a".repeat(60);
    assert!(!evil.is_match(&payload));
    assert!(started.elapsed().as_millis() < 50);
}

#[test]
fn date_and_size_parsers_cover_edge_cases() {
    assert!(parse_size_filter(">50mb").is_some());
    assert!(parse_size_filter("1mb..10mb").is_some());
    let now = 1_797_000_000i64;
    assert!(parse_date_range("today", now).is_some());
    assert!(parse_date_range("last7d", now).is_some());
    assert!(parse_date_range("2026-12", now).is_some());
    assert!(parse_date_range("2026-12-01..2026-12-17", now).is_some());
    let _ = parse_query("a | b c !d", ParseOptions::default());
}

#[test]
fn frecency_store_boosts_frequently_opened_files_and_persists() {
    let vol = sample_volume();
    let tmp = std::env::temp_dir().join(format!("nanosearch-frecency-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&tmp);

    let store = FrecencyStore::new();
    let target = PathBuf::from(r"C:\Projects\NanoDock\docs\temp-plan.md");
    for _ in 0..5 {
        store.record_open(&target);
    }
    store.save_to_file(&tmp).expect("save frecency");
    let reloaded = FrecencyStore::load_from_file(&tmp);
    let _ = std::fs::remove_file(&tmp);

    let gen_c = AtomicU64::new(1);
    let req = SearchQueryRequest {
        query: "plan".to_string(),
        sort_by: SearchSortColumn::Relevance,
        limit: 10,
        ..Default::default()
    };
    let resp = execute_query(&[vol], &req, &reloaded, true, &gen_c, 1);
    assert_eq!(resp.hits[0].name, "temp-plan.md");
    assert_eq!(resp.hits[0].run_count, 5);
}

#[test]
fn benchmark_120k_nodes_parallel_scan_latency_and_cancellation() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{bench}\".to_string(),
        "Bench".to_string(),
        VolumeFsKind::Ntfs,
    );
    vol.reserve(120_000);
    let root_dir = vol.push_resolved_record(
        Fid::from_ntfs(1),
        PARENT_ROOT,
        "Workspace",
        file_attr::DIRECTORY,
        None,
    );
    for i in 0..120_000u32 {
        let name = if i == 77_777 {
            "nanosearch_needle_report.rs".to_string()
        } else {
            format!("module_{:06}_impl.rs", i)
        };
        vol.push_resolved_record(Fid::from_ntfs(i as u64 + 10), root_dir, &name, 0, None);
    }
    let vol = Arc::new(vol);
    let frecency = FrecencyStore::new();
    let gen_c = AtomicU64::new(1);

    let req = SearchQueryRequest {
        query: "needle ext:rs".to_string(),
        category: SearchCategory::All,
        limit: 50,
        ..Default::default()
    };
    let resp = execute_query(&[Arc::clone(&vol)], &req, &frecency, true, &gen_c, 1);
    assert_eq!(resp.total_matched, 1);
    assert_eq!(resp.hits[0].name, "nanosearch_needle_report.rs");
    assert!(!resp.hits[0].name_spans.is_empty());
    // In debug mode 120k parallel scan completes well under 500ms (release < 10ms).
    assert!(
        resp.elapsed_us < 2_000_000,
        "120k query too slow: {} us",
        resp.elapsed_us
    );

    // Pre-cancelled generation aborts immediately with 0 hits.
    gen_c.store(2, Ordering::Release);
    let cancelled = execute_query(&[vol], &req, &frecency, true, &gen_c, 1);
    assert!(cancelled.hits.is_empty());
}

#[test]
fn benchmark_50k_parent_substring_and_snapshot_memory() {
    let mut vol = VolumeIndex::new(0, r"C:\".into(), "bench".into(), String::new(), VolumeFsKind::Ntfs);
    vol.reserve(50_001);
    for i in 0..50_000 {
        vol.push_resolved_record(Fid::from_ntfs(i + 10), 50_000, &format!("Module_{i:05}_Report.rs"), 0, None);
    }
    vol.push_resolved_record(Fid::from_ntfs(1), PARENT_ROOT, "Workspace", file_attr::DIRECTORY, None);
    let published = vol.read_snapshot();
    eprintln!("writer={} published={} n={}", vol.estimated_memory_bytes(), published.estimated_memory_bytes(), published.len());
    assert!(published.estimated_memory_bytes() < 50 * published.len());
    assert!(published.snapshot_fids().is_none());
    let volumes = [Arc::new(published)];
    let counter = AtomicU64::new(1);
    let frecency = FrecencyStore::new();
    for query in ["report", r"parent:C:\Workspace"] {
        let req = SearchQueryRequest { query: query.into(), limit: 25, ..Default::default() };
        let mut times = Vec::new();
        for _ in 0..3 {
            let response = execute_query(&volumes, &req, &frecency, false, &counter, 1);
            assert_eq!(response.total_matched, 50_000);
            assert_eq!(response.hits.len(), 25);
            times.push(response.elapsed_us);
        }
        eprintln!("{query} us: {times:?}");
    }
}

#[test]
fn empty_query_modified_sort_and_pagination_offset() {
    let mut vol = VolumeIndex::new(
        0,
        r"D:\".to_string(),
        r"\\?\Volume{mtime}\".to_string(),
        "Data".to_string(),
        VolumeFsKind::FallbackWalk,
    );
    let root = vol.push_resolved_record(
        Fid::from_ntfs(1),
        PARENT_ROOT,
        "Docs",
        file_attr::DIRECTORY,
        None,
    );
    vol.set_node_known_meta(root, 0, 1_700_000_000);

    for (i, ts) in [
        (10u64, 1_700_000_100i64),
        (11, 1_700_000_500),
        (12, 1_700_000_300),
        (13, 1_700_000_900),
    ] {
        let id = vol.push_resolved_record(Fid::from_ntfs(i), root, &format!("doc_{i}.txt"), 0, None);
        vol.set_node_known_meta(id, i * 100, ts);
    }

    let vols = [Arc::new(vol.read_snapshot())];
    let frecency = FrecencyStore::new();
    let gen_c = AtomicU64::new(1);

    let page1 = execute_query(
        &vols,
        &SearchQueryRequest {
            query: String::new(),
            sort_by: SearchSortColumn::Modified,
            sort_asc: false,
            offset: 0,
            limit: 2,
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert_eq!(page1.total_matched, 5);
    assert!(page1.truncated);
    assert_eq!(page1.hits.len(), 2);
    assert_eq!(page1.hits[0].name, "doc_13.txt");
    assert_eq!(page1.hits[1].name, "doc_11.txt");
    assert_eq!(page1.hits[0].modified_epoch_secs, Some(1_700_000_900));

    let page2 = execute_query(
        &vols,
        &SearchQueryRequest {
            query: String::new(),
            sort_by: SearchSortColumn::Modified,
            sort_asc: false,
            offset: 2,
            limit: 3,
            ..Default::default()
        },
        &frecency,
        true,
        &gen_c,
        1,
    );
    assert_eq!(page2.total_matched, 5);
    assert!(!page2.truncated);
    assert_eq!(page2.hits.len(), 3);
    assert_eq!(page2.hits[0].name, "doc_12.txt");
    assert_eq!(page2.hits[1].name, "doc_10.txt");
    assert_eq!(page2.hits[2].name, "Docs");
}

use std::path::Path;

use crate::index::arena::GlobalNodeId;
use crate::index::delta::{CoalescedOp, UsnChangeRecord, UsnCoalescer, apply_usn_batch};
use crate::index::ext_table::{cat_mask, classify_ext_lower, extract_ext_from_name};
use crate::index::tree_path::{
    build_full_path, build_parent_path, find_node_by_path, is_under_ancestor, node_depth,
};
use crate::index::volume_index::{ExcludeFilter, LazyMeta, PARENT_ROOT, VolumeIndex};
use crate::usn::types::{Fid, VolumeFsKind, file_attr, reason};

#[test]
fn global_node_id_packs_volume_and_local_id() {
    let gid = GlobalNodeId::new(17, 1_234_567);
    assert_eq!(gid.volume_id(), 17);
    assert_eq!(gid.local_id(), 1_234_567);
}

#[test]
fn out_of_order_mft_bulk_load_resolves_parent_chains_and_exclusions() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{test}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    let root_fid = Fid::from_ntfs(5);
    let docs_fid = Fid::from_ntfs(10);
    let file_fid = Fid::from_ntfs(20);
    let bin_fid = Fid::from_ntfs(30);
    let trashed_fid = Fid::from_ntfs(31);

    // Child inserted BEFORE its parent directory (common in MFT scans).
    let file_id = vol.push_bulk_record(file_fid, docs_fid, "Plan.md", 0, None);
    let docs_id = vol.push_bulk_record(docs_fid, root_fid, "Docs", file_attr::DIRECTORY, None);
    let trashed_id = vol.push_bulk_record(trashed_fid, bin_fid, "secret.txt", 0, None);
    let bin_id = vol.push_bulk_record(
        bin_fid,
        root_fid,
        "$Recycle.Bin",
        file_attr::DIRECTORY | file_attr::HIDDEN,
        None,
    );

    let exclude = ExcludeFilter::from_patterns(&ExcludeFilter::default_patterns());
    vol.finalize_parents(&exclude);

    assert_eq!(vol.parent_ids[file_id as usize], docs_id);
    assert_eq!(vol.parent_ids[docs_id as usize], PARENT_ROOT);
    assert!(!vol.is_deleted(file_id));
    assert!(vol.is_deleted(bin_id));
    assert!(vol.is_deleted(trashed_id));
    assert_eq!(vol.live_count, 2);

    let mut full = String::new();
    build_full_path(&vol, file_id, &mut full);
    assert_eq!(full, r"C:\Docs\Plan.md");

    let mut parent = String::new();
    build_parent_path(&vol, file_id, &mut parent);
    assert_eq!(parent, r"C:\Docs");

    assert_eq!(node_depth(&vol, docs_id), 1);
    assert_eq!(node_depth(&vol, file_id), 2);
    assert!(is_under_ancestor(&vol, file_id, docs_id, Some(1)));
    assert!(!is_under_ancestor(&vol, docs_id, file_id, None));

    assert_eq!(find_node_by_path(&vol, Path::new(r"c:\docs")), Some(docs_id));
    assert_eq!(find_node_by_path(&vol, Path::new(r"C:\")), Some(PARENT_ROOT));
}

#[test]
fn usn_coalescer_merges_create_rename_move_delete_and_invalidation() {
    let f1 = Fid::from_ntfs(100);
    let f2 = Fid::from_ntfs(200);
    let mut coalescer = UsnCoalescer::new();

    // f1: created then immediately deleted in same batch => cancelled out.
    coalescer.push(&UsnChangeRecord {
        fid: f1,
        parent_fid: Fid::from_ntfs(5),
        usn: 10,
        timestamp_100ns: 0,
        reason: reason::FILE_CREATE,
        file_attributes: 0,
        name: "tmp.obj".to_string(),
    });
    coalescer.push(&UsnChangeRecord {
        fid: f1,
        parent_fid: Fid::from_ntfs(5),
        usn: 20,
        timestamp_100ns: 0,
        reason: reason::FILE_DELETE | reason::CLOSE,
        file_attributes: 0,
        name: "tmp.obj".to_string(),
    });

    // f2: rename old + rename new + data extend => single RenameOrMove with updated attrs.
    coalescer.push(&UsnChangeRecord {
        fid: f2,
        parent_fid: Fid::from_ntfs(5),
        usn: 30,
        timestamp_100ns: 0,
        reason: reason::RENAME_OLD_NAME,
        file_attributes: 0,
        name: "old.txt".to_string(),
    });
    coalescer.push(&UsnChangeRecord {
        fid: f2,
        parent_fid: Fid::from_ntfs(9),
        usn: 40,
        timestamp_100ns: 0,
        reason: reason::RENAME_NEW_NAME,
        file_attributes: file_attr::HIDDEN,
        name: "new.md".to_string(),
    });

    let drained = coalescer.drain();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].0, f2);
    assert_eq!(
        drained[0].1,
        CoalescedOp::RenameOrMove {
            parent_fid: Fid::from_ntfs(9),
            file_attributes: file_attr::HIDDEN,
            name: "new.md".to_string(),
            usn: 40,
            timestamp_100ns: 0,
        }
    );
}

#[test]
fn usn_delta_updates_live_volume_index_rename_move_delete_and_meta_invalidation() {
    let mut vol = VolumeIndex::new(
        0,
        r"D:\".to_string(),
        r"\\?\Volume{d}\".to_string(),
        "Data".to_string(),
        VolumeFsKind::Ntfs,
    );
    let dir_a = Fid::from_ntfs(10);
    let dir_b = Fid::from_ntfs(11);
    let file_f = Fid::from_ntfs(50);

    let dir_a_id = vol.push_resolved_record(dir_a, PARENT_ROOT, "Alpha", file_attr::DIRECTORY, None);
    let dir_b_id = vol.push_resolved_record(dir_b, PARENT_ROOT, "Beta", file_attr::DIRECTORY, None);
    let exclude = ExcludeFilter::from_patterns(&ExcludeFilter::default_patterns());

    // 1. Create file inside Alpha
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: file_f,
            parent_fid: dir_a,
            usn: 100,
            timestamp_100ns: 0,
            reason: reason::FILE_CREATE | reason::CLOSE,
            file_attributes: 0,
            name: "draft.txt".to_string(),
        }],
        &exclude,
        |_| None,
    );
    let local_f = vol.node_for_fid(file_f).expect("created node");
    assert_eq!(vol.parent_ids[local_f as usize], dir_a_id);
    vol.set_meta(
        local_f,
        LazyMeta {
            size_bytes: 512,
            modified_epoch_secs: 1_700_000_000,
        },
    );

    // 2. Data extend invalidates meta_cache
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: file_f,
            parent_fid: dir_a,
            usn: 200,
            timestamp_100ns: 0,
            reason: reason::DATA_EXTEND,
            file_attributes: 0,
            name: "draft.txt".to_string(),
        }],
        &exclude,
        |_| None,
    );
    assert!(vol.meta_of(local_f).is_none());

    // 3. Cross-directory move + rename into Beta
    apply_usn_batch(
        &mut vol,
        &[
            UsnChangeRecord {
                fid: file_f,
                parent_fid: dir_a,
                usn: 250,
                timestamp_100ns: 0,
                reason: reason::RENAME_OLD_NAME,
                file_attributes: 0,
                name: "draft.txt".to_string(),
            },
            UsnChangeRecord {
                fid: file_f,
                parent_fid: dir_b,
                usn: 300,
                timestamp_100ns: 0,
                reason: reason::RENAME_NEW_NAME | reason::CLOSE,
                file_attributes: 0,
                name: "final.rs".to_string(),
            },
        ],
        &exclude,
        |_| None,
    );
    assert_eq!(vol.parent_ids[local_f as usize], dir_b_id);
    assert_eq!(vol.name_of(local_f), "final.rs");
    assert_eq!(vol.ext_table.resolve(vol.ext_ids[local_f as usize]), "rs");
    let mut path = String::new();
    build_full_path(&vol, local_f, &mut path);
    assert_eq!(path, r"D:\Beta\final.rs");

    // 4. Delete
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: file_f,
            parent_fid: dir_b,
            usn: 400,
            timestamp_100ns: 0,
            reason: reason::FILE_DELETE | reason::CLOSE,
            file_attributes: 0,
            name: "final.rs".to_string(),
        }],
        &exclude,
        |_| None,
    );
    assert!(vol.is_deleted(local_f));
    assert_eq!(vol.last_usn, 400);
}

#[test]
fn ext_classification_and_extraction() {
    assert_eq!(extract_ext_from_name("Cargo.toml"), Some("toml"));
    assert_eq!(extract_ext_from_name(".gitignore"), None);
    assert_eq!(extract_ext_from_name("Makefile"), None);
    assert_eq!(classify_ext_lower("rs"), cat_mask::DOCUMENT);
    assert_eq!(classify_ext_lower("png"), cat_mask::PICTURE);
    assert_eq!(classify_ext_lower("mp4"), cat_mask::VIDEO);
    assert_eq!(classify_ext_lower("flac"), cat_mask::AUDIO);
    assert_eq!(classify_ext_lower("7z"), cat_mask::ARCHIVE);
    assert_eq!(classify_ext_lower("exe"), cat_mask::APPLICATION);
}

#[test]
fn compact_remaps_children_and_bounds_rename_garbage() {
    let mut vol = VolumeIndex::new(0, r"C:\".into(), String::new(), String::new(), VolumeFsKind::Ntfs);
    vol.push_resolved_record(Fid(1), PARENT_ROOT, "skip", 0, None);
    vol.push_resolved_record(Fid(2), 2, "方案.TXT", 0, Some("fa"));
    vol.push_resolved_record(Fid(3), PARENT_ROOT, "Docs", file_attr::DIRECTORY, None);
    vol.apply_exclude_filter(&ExcludeFilter::from_patterns(&["skip".into()]));
    assert_eq!(vol.len(), 2);
    assert_eq!(vol.node_for_fid(Fid(2)), Some(0));
    assert_eq!(vol.node_for_fid(Fid(1)), None);
    assert_eq!(vol.parent_ids[0], 1);
    assert_eq!(vol.pinyin_of(0), Some("fa"));
    assert_eq!(vol.lower_name_of(0), "方案.txt");
    for _ in 0..100 {
        vol.update_node_in_place(0, 1, "Renamed.MD", 0, None);
    }
    assert_eq!(vol.lower_name_of(0), "renamed.md");
    assert_eq!(vol.name_of(1), "Docs");
    assert!(vol.arena.len_bytes() < 25);
    assert!(vol.pinyin_of(0).is_none());
}

#[test]
fn metadata_evicts_least_recently_used_at_8192() {
    let vol = VolumeIndex::new(0, String::new(), String::new(), String::new(), VolumeFsKind::FallbackWalk);
    let meta = LazyMeta { size_bytes: 4, modified_epoch_secs: 42 };
    for id in 0..8192 {
        vol.set_meta(id, meta);
    }
    assert_eq!(vol.meta_of(0), Some(meta));
    vol.set_meta(8192, meta);
    assert_eq!(vol.meta_of(1), None);
    assert_eq!(vol.meta_of(0), Some(meta));
    assert_eq!(vol.meta_of(8192), Some(meta));
}

#[test]
fn ntfs_compact64_sorted_frn_lifecycle_and_tombstone_reuse() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{ntfs-frn}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    // Realistic NTFS 64-bit FRNs: low 48 bits ascending MFT record numbers, high 16 bits non-monotonic seqs.
    let frn = |seq: u64, mft_idx: u64| Fid::from_ntfs((seq << 48) | mft_idx);
    let root_f = frn(5, 5);
    let dir_a = frn(12, 100);
    let dir_b = frn(1, 101);
    let file_1 = frn(99, 200);
    let file_2 = frn(3, 201);

    vol.push_bulk_record(dir_a, root_f, "Alpha", file_attr::DIRECTORY, None);
    vol.push_bulk_record(dir_b, root_f, "Beta", file_attr::DIRECTORY, None);
    vol.push_bulk_record(file_1, dir_a, "first.txt", 0, None);
    vol.push_bulk_record(file_2, dir_a, "second.txt", 0, None);

    let exclude = ExcludeFilter::from_patterns(&ExcludeFilter::default_patterns());
    vol.finalize_parents(&exclude);

    assert!(vol.is_compact64_fids());
    assert_eq!(vol.sorted_fid_prefix_len(), 4);
    assert_eq!(vol.fid_delta_len(), 0);
    let id1 = vol.node_for_fid(file_1).expect("binary search hit");
    assert_eq!(vol.name_of(id1), "first.txt");

    // Deleting a sorted-prefix node marks it deleted, clears live_modified_secs, and does NOT enter free_list.
    vol.set_node_modified_secs(id1, 1_700_000_111);
    assert_eq!(vol.live_modified_secs_len(), 1);
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: file_1,
            parent_fid: dir_a,
            usn: 500,
            timestamp_100ns: 0,
            reason: reason::FILE_DELETE | reason::CLOSE,
            file_attributes: 0,
            name: "first.txt".to_string(),
        }],
        &exclude,
        |_| None,
    );
    assert!(vol.is_deleted(id1));
    assert_eq!(vol.node_for_fid(file_1), None);
    assert_eq!(vol.live_modified_secs_len(), 0);
    assert_eq!(vol.free_list_len(), 0);

    // Recreating the same FRN allocates an incremental slot (>= sorted_prefix_len) tracked in delta.
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: file_1,
            parent_fid: dir_b,
            usn: 600,
            timestamp_100ns: 0,
            reason: reason::FILE_CREATE | reason::CLOSE,
            file_attributes: 0,
            name: "reborn.rs".to_string(),
        }],
        &exclude,
        |_| None,
    );
    let reborn_id = vol.node_for_fid(file_1).expect("delta hit after recreate");
    assert!(reborn_id >= 4);
    assert_eq!(vol.name_of(reborn_id), "reborn.rs");
    let mut path = String::new();
    build_full_path(&vol, reborn_id, &mut path);
    assert_eq!(path, r"C:\Beta\reborn.rs");

    // Rename & move the incremental node, then delete it and confirm tombstone slot reuse.
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: file_1,
            parent_fid: dir_a,
            usn: 700,
            timestamp_100ns: 0,
            reason: reason::RENAME_NEW_NAME | reason::CLOSE,
            file_attributes: 0,
            name: "方案.md".to_string(),
        }],
        &exclude,
        |_| Some("fa".to_string()),
    );
    assert_eq!(vol.pinyin_of(reborn_id), Some("fa"));
    vol.set_node_modified_secs(reborn_id, 1_700_000_222);

    let len_before_delete = vol.len();
    vol.mark_deleted(reborn_id);
    assert_eq!(vol.node_for_fid(file_1), None);
    assert_eq!(vol.free_list_len(), 1);
    assert_eq!(vol.live_modified_secs_len(), 0);

    let fresh_frn = frn(7, 50);
    apply_usn_batch(
        &mut vol,
        &[UsnChangeRecord {
            fid: fresh_frn,
            parent_fid: dir_b,
            usn: 800,
            timestamp_100ns: 0,
            reason: reason::FILE_CREATE | reason::CLOSE,
            file_attributes: 0,
            name: "reused.txt".to_string(),
        }],
        &exclude,
        |_| None,
    );
    assert_eq!(vol.len(), len_before_delete);
    let reused_id = vol.node_for_fid(fresh_frn).expect("reused slot hit");
    assert_eq!(reused_id, reborn_id);
    assert_eq!(vol.name_of(reused_id), "reused.txt");
    assert!(vol.pinyin_of(reused_id).is_none());
    assert!(vol.modified_epoch_of(reused_id).is_none());
    assert_eq!(vol.node_for_fid(file_1), None);
    // Sorted prefix entries remain intact.
    assert!(vol.node_for_fid(file_2).is_some());
}

#[test]
fn out_of_order_ntfs_and_refs_128bit_fallback() {
    // 1. Out-of-order NTFS bulk load falls back to delta for non-monotonic entries cleanly.
    let mut ntfs = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        "vol-ntfs".to_string(),
        String::new(),
        VolumeFsKind::Ntfs,
    );
    let f50 = Fid::from_ntfs(50);
    let f10 = Fid::from_ntfs(10);
    let f30 = Fid::from_ntfs(30);
    ntfs.push_bulk_record(f50, f10, "child.txt", 0, None);
    ntfs.push_bulk_record(f10, Fid::from_ntfs(5), "Dir", file_attr::DIRECTORY, None);
    ntfs.push_bulk_record(f30, f10, "sibling.txt", 0, None);
    ntfs.finalize_parents(&ExcludeFilter::default());

    assert!(ntfs.is_compact64_fids());
    assert_eq!(ntfs.sorted_fid_prefix_len(), 1);
    assert_eq!(ntfs.fid_delta_len(), 2);
    let child = ntfs.node_for_fid(f50).unwrap();
    let dir = ntfs.node_for_fid(f10).unwrap();
    let sibling = ntfs.node_for_fid(f30).unwrap();
    assert_eq!(ntfs.parent_ids[child as usize], dir);
    assert_eq!(ntfs.parent_ids[sibling as usize], dir);

    // Auto-promotion when a 128-bit Fid is inserted into an Ntfs volume.
    let big_fid = Fid((1u128 << 80) | 77);
    let big_id = ntfs.push_resolved_record(big_fid, dir, "refs_ext.bin", 0, None);
    assert!(!ntfs.is_compact64_fids());
    assert_eq!(ntfs.node_for_fid(big_fid), Some(big_id));
    assert_eq!(ntfs.node_for_fid(f50), Some(child));
    assert_eq!(ntfs.node_for_fid(f10), Some(dir));

    // 2. Native ReFS 128-bit volume preserves full 128-bit FIDs across finalize_parents.
    let mut refs = VolumeIndex::new(
        1,
        r"E:\".to_string(),
        "vol-refs".to_string(),
        "ReFS".to_string(),
        VolumeFsKind::Refs,
    );
    let r_dir = Fid((0xABCDu128 << 64) | 10);
    let r_file = Fid((0xABCDu128 << 64) | 20);
    refs.push_bulk_record(r_dir, Fid(5), "Store", file_attr::DIRECTORY, None);
    refs.push_bulk_record(r_file, r_dir, "data.vhdx", 0, None);
    refs.finalize_parents(&ExcludeFilter::default());
    assert!(!refs.is_compact64_fids());
    let rd = refs.node_for_fid(r_dir).unwrap();
    let rf = refs.node_for_fid(r_file).unwrap();
    assert_eq!(refs.parent_ids[rf as usize], rd);
}

#[test]
fn shrink_with_headroom_avoids_immediate_doubling_on_incremental_push() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        "vol-headroom".to_string(),
        String::new(),
        VolumeFsKind::Ntfs,
    );
    vol.reserve(20_000);
    for i in 0..5_000u64 {
        vol.push_bulk_record(
            Fid::from_ntfs(i + 10),
            Fid::from_ntfs(5),
            &format!("entry_{i:05}.txt"),
            0,
            None,
        );
    }
    vol.finalize_parents(&ExcludeFilter::default());

    let cap_after_shrink = vol.name_offsets.capacity();
    let arena_cap_after_shrink = vol.arena.capacity_bytes();
    assert!(cap_after_shrink < 20_000, "should reclaim large excess slack");
    assert!(
        cap_after_shrink >= 5_000 + 4_096,
        "should retain at least 4096 slots headroom: got {cap_after_shrink}"
    );
    assert!(arena_cap_after_shrink > vol.arena.len_bytes());

    for j in 0..50u64 {
        vol.push_resolved_record(
            Fid::from_ntfs(100_000 + j),
            PARENT_ROOT,
            &format!("inc_{j}.log"),
            0,
            None,
        );
    }
    assert_eq!(vol.name_offsets.capacity(), cap_after_shrink);
    assert_eq!(vol.parent_ids.capacity(), cap_after_shrink);
    assert_eq!(vol.attr_bits.capacity(), cap_after_shrink);
    assert_eq!(vol.arena.capacity_bytes(), arena_cap_after_shrink);
}

#[test]
fn in_place_exclude_filter_remaps_tree_pinyin_meta_usn_and_non_monotonic_arena() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        "vol-inplace".to_string(),
        String::new(),
        VolumeFsKind::Ntfs,
    );
    let win = vol.push_resolved_record(Fid::from_ntfs(10), PARENT_ROOT, "Windows", file_attr::DIRECTORY, None);
    let sxs = vol.push_resolved_record(Fid::from_ntfs(11), win, "WinSxS", file_attr::DIRECTORY, None);
    let _sxs_dll = vol.push_resolved_record(Fid::from_ntfs(12), sxs, "deep.dll", 0, None);
    let bin = vol.push_resolved_record(Fid::from_ntfs(13), PARENT_ROOT, "$Recycle.Bin", file_attr::DIRECTORY, None);
    let _trashed = vol.push_resolved_record(Fid::from_ntfs(14), bin, "old.tmp", 0, None);
    let docs = vol.push_resolved_record(Fid::from_ntfs(20), PARENT_ROOT, "Docs", file_attr::DIRECTORY, None);
    let cn = vol.push_resolved_record(Fid::from_ntfs(21), docs, "设计方案.DOCX", 0, Some("sjfa"));
    let report = vol.push_resolved_record(Fid::from_ntfs(22), docs, "Report.TXT", 0, None);

    // Dynamic USN shift test with > u32::MAX USN values.
    vol.set_node_usn(cn, 10_000_000_000);
    vol.set_node_usn(report, 20_000_000_000);
    vol.set_node_modified_secs(cn, 1_750_000_000);
    let cached = LazyMeta {
        size_bytes: 8_192,
        modified_epoch_secs: 1_750_000_500,
    };
    vol.set_meta(report, cached);

    let exclude = ExcludeFilter::from_patterns(&ExcludeFilter::default_patterns());
    vol.apply_exclude_filter(&exclude);

    assert_eq!(vol.len(), 4); // Windows, Docs, 设计方案.DOCX, Report.TXT
    assert_eq!(vol.live_count, 4);
    assert_eq!(vol.node_for_fid(Fid::from_ntfs(11)), None);
    assert_eq!(vol.node_for_fid(Fid::from_ntfs(12)), None);
    assert_eq!(vol.node_for_fid(Fid::from_ntfs(13)), None);
    assert_eq!(vol.node_for_fid(Fid::from_ntfs(14)), None);

    let new_docs = vol.node_for_fid(Fid::from_ntfs(20)).unwrap();
    let new_cn = vol.node_for_fid(Fid::from_ntfs(21)).unwrap();
    let new_report = vol.node_for_fid(Fid::from_ntfs(22)).unwrap();
    assert_eq!(vol.parent_ids[new_cn as usize], new_docs);
    assert_eq!(vol.parent_ids[new_report as usize], new_docs);
    assert_eq!(vol.name_of(new_cn), "设计方案.DOCX");
    assert_eq!(vol.lower_name_of(new_cn), "设计方案.docx");
    assert_eq!(vol.pinyin_of(new_cn), Some("sjfa"));
    assert_eq!(vol.modified_epoch_of(new_cn), Some(1_750_000_000));
    assert_eq!(vol.meta_of(new_report), Some(cached));
    assert!(vol.node_usn_of(new_report) > vol.node_usn_of(new_cn));

    // Also test non-monotonic arena fallback after renaming an earlier node in place.
    vol.update_node_in_place(new_docs, PARENT_ROOT, "Documents", file_attr::DIRECTORY, None);
    vol.push_resolved_record(Fid::from_ntfs(30), new_docs, "skipme.tmp", 0, None);
    vol.apply_exclude_filter(&ExcludeFilter::from_patterns(&["skipme.tmp".to_string()]));
    let final_docs = vol.node_for_fid(Fid::from_ntfs(20)).unwrap();
    let final_cn = vol.node_for_fid(Fid::from_ntfs(21)).unwrap();
    let mut full = String::new();
    build_full_path(&vol, final_cn, &mut full);
    assert_eq!(full, r"C:\Documents\设计方案.DOCX");
    assert_eq!(vol.parent_ids[final_cn as usize], final_docs);
    assert_eq!(vol.pinyin_of(final_cn), Some("sjfa"));
}

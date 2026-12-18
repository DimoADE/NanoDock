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

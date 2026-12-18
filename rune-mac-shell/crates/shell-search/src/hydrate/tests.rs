use std::fs;
use std::sync::Arc;

use crate::hydrate::worker::{
    filetime_to_epoch_secs, hydrate_nodes, invalidate_node, query_file_meta,
};
use crate::index::arena::GlobalNodeId;
use crate::index::volume_index::{PARENT_ROOT, VolumeIndex};
use crate::usn::types::{Fid, VolumeFsKind};

#[test]
fn filetime_conversion_matches_unix_epoch() {
    // 1970-01-01T00:00:00Z => 116444736000000000
    let epoch: u64 = 116_444_736_000_000_000;
    assert_eq!(
        filetime_to_epoch_secs(epoch as u32, (epoch >> 32) as u32),
        0
    );
    let plus_one_day = epoch + 86_400 * 10_000_000;
    assert_eq!(
        filetime_to_epoch_secs(plus_one_day as u32, (plus_one_day >> 32) as u32),
        86_400
    );
}

#[test]
fn hydrates_real_temp_file_caches_and_invalidates() {
    let dir = std::env::temp_dir().join(format!("nanosearch-hydrate-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let file_name = "sample.bin";
    let file_path = dir.join(file_name);
    fs::write(&file_path, vec![0xABu8; 4096]).expect("write sample");

    let meta = query_file_meta(&file_path).expect("query_file_meta");
    assert_eq!(meta.size_bytes, 4096);
    assert!(meta.modified_epoch_secs > 1_500_000_000);

    let mut vol = VolumeIndex::new(
        2,
        dir.to_string_lossy().into_owned(),
        "test-vol".to_string(),
        "Temp".to_string(),
        VolumeFsKind::FallbackWalk,
    );
    let local_id = vol.push_resolved_record(Fid::from_ntfs(1), PARENT_ROOT, file_name, 0, None);
    let vol = Arc::new(vol);

    let gid = GlobalNodeId::new(2, local_id).raw();
    let res = hydrate_nodes(&[Arc::clone(&vol)], &[gid]);
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].0, gid);
    assert_eq!(res[0].1, Some(4096));
    assert!(res[0].2.is_some());
    assert!(vol.meta_of(local_id).is_some());

    invalidate_node(&vol, local_id);
    assert!(vol.meta_of(local_id).is_none());

    let _ = fs::remove_dir_all(&dir);
}

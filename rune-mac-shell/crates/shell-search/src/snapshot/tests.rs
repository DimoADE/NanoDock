use std::fs;
use std::sync::Arc;

use crate::index::tree_path::build_full_path;
use crate::index::volume_index::{PARENT_ROOT, VolumeIndex};
use crate::query::pinyin::extract_pinyin_initials_string;
use crate::snapshot::codec::{decode_snapshot, encode_snapshot};
use crate::snapshot::crc32::crc32_ieee;
use crate::snapshot::store::{load_snapshot, save_snapshot_atomic};
use crate::usn::types::{Fid, VolumeFsKind, file_attr};

#[test]
fn crc32_matches_standard_ieee_vector() {
    assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
}

#[test]
fn snapshot_roundtrip_and_corruption_recovery() {
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{snap}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    vol.usn_journal_id = 0xDEAD_BEEF_1234_5678;
    vol.last_usn = 999_888;
    let d = vol.push_resolved_record(Fid::from_ntfs(10), PARENT_ROOT, "Docs", file_attr::DIRECTORY, None);
    let cn = "方案设计.md";
    let py = extract_pinyin_initials_string(cn);
    let f = vol.push_resolved_record(Fid::from_ntfs(20), d, cn, 0, Some(&py));
    let vol = Arc::new(vol);

    let encoded = encode_snapshot(&[Arc::clone(&vol)]).expect("encode");
    let decoded = decode_snapshot(&encoded)
        .expect("decode ok")
        .expect("some volumes");
    assert_eq!(decoded.len(), 1);
    let dv = &decoded[0];
    assert_eq!(dv.usn_journal_id, 0xDEAD_BEEF_1234_5678);
    assert_eq!(dv.last_usn, 999_888);
    assert_eq!(dv.name_of(f), "方案设计.md");
    assert_eq!(dv.pinyin_of(f), Some(py.as_str()));
    assert_eq!(dv.node_for_fid(Fid::from_ntfs(20)), Some(f));
    let mut p = String::new();
    build_full_path(dv, f, &mut p);
    assert_eq!(p, r"C:\Docs\方案设计.md");

    // 1. Corrupted magic -> Ok(None)
    let mut bad_magic = encoded.clone();
    bad_magic[0] = b'X';
    assert!(decode_snapshot(&bad_magic).expect("no err").is_none());

    // 2. Flipped payload byte (CRC mismatch) -> Ok(None)
    let mut bad_crc = encoded.clone();
    let last = bad_crc.len() - 1;
    bad_crc[last] ^= 0xFF;
    assert!(decode_snapshot(&bad_crc).expect("no err").is_none());

    // 3. Truncated snapshot -> Ok(None)
    assert!(decode_snapshot(&encoded[..20]).expect("no err").is_none());

    // 4. Schema mismatch -> Ok(None)
    let mut bad_ver = encoded.clone();
    bad_ver[8..12].copy_from_slice(&99u32.to_le_bytes());
    assert!(decode_snapshot(&bad_ver).expect("no err").is_none());

    // 5. Atomic save & load roundtrip on disk
    let snap_path = std::env::temp_dir().join(format!("nanosearch-snap-{}.nsidx", std::process::id()));
    let _ = fs::remove_file(&snap_path);
    save_snapshot_atomic(&snap_path, &[vol]).expect("atomic save");
    let loaded = load_snapshot(&snap_path).expect("load").expect("valid");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].live_count, 2);

    // Overwriting with corrupt bytes returns Ok(None) safely
    fs::write(&snap_path, b"corrupt data").expect("corrupt write");
    assert!(load_snapshot(&snap_path).expect("safe").is_none());
    let _ = fs::remove_file(&snap_path);
}

#[test]
fn published_snapshot_uses_original_fid_prefix_and_skips_tombstones() {
    use crate::snapshot::codec::{PublishedVolume, encode_published};
    let mut writer = VolumeIndex::new(0, r"C:\".into(), "vol".into(), String::new(), VolumeFsKind::Ntfs);
    writer.push_resolved_record(Fid(1), PARENT_ROOT, "gone", 0, None);
    writer.push_resolved_record(Fid(2), PARENT_ROOT, "Dir", file_attr::DIRECTORY, None);
    writer.push_resolved_record(Fid(3), 1, "File.RS", 0, None);
    writer.mark_deleted(0);
    let published = PublishedVolume::new(&writer);
    writer.push_resolved_record(Fid(4), 1, "later", 0, None);
    let mut bytes = encode_published(&[published]).unwrap();
    let vols = decode_snapshot(&bytes).unwrap().unwrap();
    assert_eq!(vols[0].len(), 2);
    assert_eq!(vols[0].parent_ids[1], 0);
    assert_eq!(vols[0].node_for_fid(Fid(3)), Some(1));
    assert_eq!(vols[0].node_for_fid(Fid(4)), None);
    bytes[..8].copy_from_slice(b"NSIDX01\0");
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    assert!(decode_snapshot(&bytes).unwrap().is_none());
}

#[test]
fn published_volume_shares_single_allocation_and_shrink_reclaims_slack() {
    use crate::snapshot::codec::PublishedVolume;
    let mut vol = VolumeIndex::new(0, r"C:\".into(), "vol".into(), String::new(), VolumeFsKind::Ntfs);
    vol.reserve(4_096);
    vol.push_resolved_record(Fid(1), PARENT_ROOT, "alpha.txt", 0, None);
    let before_cap = vol.name_offsets.capacity();
    assert!(before_cap >= 4_096);
    vol.shrink_to_fit();
    assert!(vol.name_offsets.capacity() < before_cap);

    let shared = PublishedVolume::from_volume(vol);
    let reader = shared.as_volume_ref();
    {
        let mut w = shared.inner.write();
        w.push_resolved_record(Fid(2), PARENT_ROOT, "beta.txt", 0, None);
    }
    let guard = reader.read();
    assert_eq!(guard.len(), 2);
    assert_eq!(guard.name_of(1), "beta.txt");
}

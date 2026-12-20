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

#[test]
fn ntfs_snapshot_never_allocates_dense_meta_for_new_or_legacy_sparse_meta() {
    use crate::index::volume_index::{LazyMeta, UNKNOWN_MODIFIED_SECS, UNKNOWN_SIZE_BYTES};
    use crate::snapshot::codec::{SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION};
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    // 1. New codec: NTFS volume with LRU hydrated meta + live_modified_secs must never serialize LRU size
    //    or allocate dense size_bytes/modified_secs on decode.
    let mut vol = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{ntfs-meta}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    for i in 0..64u64 {
        vol.push_resolved_record(
            Fid::from_ntfs(100 + i),
            PARENT_ROOT,
            &format!("item_{i:02}.rs"),
            0,
            None,
        );
    }
    vol.set_meta(
        3,
        LazyMeta {
            size_bytes: 4_096,
            modified_epoch_secs: 1_760_000_000,
        },
    );
    vol.set_node_modified_secs(7, 1_760_001_234);

    let encoded = encode_snapshot(&[Arc::new(vol)]).expect("encode ntfs");
    let decoded = decode_snapshot(&encoded).expect("decode ok").expect("some");
    let dv = &decoded[0];
    assert!(dv.size_bytes.is_empty());
    assert!(dv.modified_secs.is_empty());
    assert!(dv.size_bytes_of(3).is_none());
    assert_eq!(dv.modified_epoch_of(7), Some(1_760_001_234));
    assert!(dv.is_compact64_fids());
    assert_eq!(dv.sorted_fid_prefix_len(), 64);
    assert_eq!(dv.fid_delta_len(), 0);

    // 2. Legacy NSIDX02 payload on disk: NTFS rows with sparse (modified_secs, size_bytes) must
    //    decode into bounded LRU meta_cache without allocating dense vectors.
    let mut raw = Vec::new();
    raw.extend_from_slice(&[0u8, VolumeFsKind::Ntfs.to_u8()]);
    for s in [r"C:\", r"\\?\Volume{legacy}\", "Legacy"] {
        raw.extend_from_slice(&(s.len() as u16).to_le_bytes());
        raw.extend_from_slice(s.as_bytes());
    }
    raw.extend_from_slice(&42u64.to_le_bytes()); // usn_journal_id
    raw.extend_from_slice(&1000i64.to_le_bytes()); // last_usn
    raw.extend_from_slice(&2u32.to_le_bytes()); // live_count
    // Row 0: legacy hydrated row with BOTH mtime and size
    raw.extend_from_slice(&Fid::from_ntfs(10).raw().to_le_bytes());
    raw.extend_from_slice(&PARENT_ROOT.to_le_bytes());
    raw.extend_from_slice(&0u16.to_le_bytes()); // attrs
    raw.extend_from_slice(&500i64.to_le_bytes()); // node_usn
    raw.extend_from_slice(&1_770_000_000i64.to_le_bytes()); // modified_secs
    raw.extend_from_slice(&12_345u64.to_le_bytes()); // size_bytes
    raw.extend_from_slice(&(5u16).to_le_bytes());
    raw.extend_from_slice(b"a.txt");
    raw.extend_from_slice(&0u16.to_le_bytes());
    // Row 1: ordinary row with unknown meta
    raw.extend_from_slice(&Fid::from_ntfs(20).raw().to_le_bytes());
    raw.extend_from_slice(&PARENT_ROOT.to_le_bytes());
    raw.extend_from_slice(&0u16.to_le_bytes());
    raw.extend_from_slice(&600i64.to_le_bytes());
    raw.extend_from_slice(&UNKNOWN_MODIFIED_SECS.to_le_bytes());
    raw.extend_from_slice(&UNKNOWN_SIZE_BYTES.to_le_bytes());
    raw.extend_from_slice(&(5u16).to_le_bytes());
    raw.extend_from_slice(b"b.txt");
    raw.extend_from_slice(&0u16.to_le_bytes());

    let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw).unwrap();
    let payload = enc.finish().unwrap();
    let mut legacy_bytes = vec![0u8; SNAPSHOT_HEADER_BYTES];
    legacy_bytes[..8].copy_from_slice(SNAPSHOT_MAGIC);
    legacy_bytes[8..12].copy_from_slice(&SNAPSHOT_SCHEMA_VERSION.to_le_bytes());
    legacy_bytes[12..16].copy_from_slice(&1u32.to_le_bytes());
    legacy_bytes[16..18].copy_from_slice(&1u16.to_le_bytes());
    legacy_bytes[20..24].copy_from_slice(&crc32_ieee(&payload).to_le_bytes());
    legacy_bytes[32..40].copy_from_slice(&(raw.len() as u64).to_le_bytes());
    legacy_bytes.extend_from_slice(&payload);

    let legacy_decoded = decode_snapshot(&legacy_bytes)
        .expect("legacy decode ok")
        .expect("legacy valid");
    let lv = &legacy_decoded[0];
    assert!(lv.size_bytes.is_empty(), "NTFS must not allocate dense size_bytes");
    assert!(lv.modified_secs.is_empty(), "NTFS must not allocate dense modified_secs");
    assert_eq!(
        lv.meta_of(0),
        Some(LazyMeta {
            size_bytes: 12_345,
            modified_epoch_secs: 1_770_000_000,
        })
    );
    assert!(lv.meta_of(1).is_none());
}

#[test]
fn streaming_snapshot_disk_roundtrip_preserves_multivolume_ntfs_refs_and_fallback() {
    use crate::snapshot::codec::PublishedVolume;
    use crate::snapshot::store::save_published;

    // Volume 0: NTFS with sorted FRNs, tombstone, pinyin, live mtime, and large >u32::MAX USN.
    let mut ntfs = VolumeIndex::new(
        0,
        r"C:\".to_string(),
        r"\\?\Volume{stream-ntfs}\".to_string(),
        "OS".to_string(),
        VolumeFsKind::Ntfs,
    );
    ntfs.usn_journal_id = 777;
    ntfs.last_usn = 50_000_000_000;
    let gone = ntfs.push_resolved_record(Fid::from_ntfs(1), PARENT_ROOT, "deleted.tmp", 0, None);
    let dir = ntfs.push_resolved_record(
        Fid::from_ntfs((4 << 48) | 10),
        PARENT_ROOT,
        "Work",
        file_attr::DIRECTORY,
        None,
    );
    let cn = ntfs.push_resolved_record(
        Fid::from_ntfs((1 << 48) | 20),
        dir,
        "总结报告.md",
        0,
        Some("zjbg"),
    );
    ntfs.set_node_usn(dir, 10_000_000_000);
    ntfs.set_node_usn(cn, 40_000_000_000);
    ntfs.set_node_modified_secs(cn, 1_780_000_000);
    ntfs.mark_deleted(gone);

    // Volume 1: ReFS with 128-bit FIDs.
    let mut refs = VolumeIndex::new(
        1,
        r"E:\".to_string(),
        r"\\?\Volume{stream-refs}\".to_string(),
        "ReFS".to_string(),
        VolumeFsKind::Refs,
    );
    let r_fid = Fid((0xBEEFu128 << 64) | 99);
    refs.push_resolved_record(r_fid, PARENT_ROOT, "archive.7z", 0, None);

    // Volume 2: FallbackWalk with dense known size + modified_secs.
    let mut walk = VolumeIndex::new(
        2,
        r"D:\".to_string(),
        "fallback://D:".to_string(),
        "Portable".to_string(),
        VolumeFsKind::FallbackWalk,
    );
    let w_id = walk.push_resolved_record(Fid((0x1234u128 << 64) | 1), PARENT_ROOT, "notes.txt", 0, None);
    walk.set_node_known_meta(w_id, 2_048, 1_790_000_000);

    let snap_path = std::env::temp_dir().join(format!(
        "nanosearch-stream-rt-{}.nsidx",
        std::process::id()
    ));
    let _ = fs::remove_file(&snap_path);

    let published = vec![
        PublishedVolume::from_volume(ntfs),
        PublishedVolume::from_volume(refs),
        PublishedVolume::from_volume(walk),
    ];
    save_published(&snap_path, &published).expect("streaming save");

    let loaded = load_snapshot(&snap_path)
        .expect("load ok")
        .expect("valid snapshot");
    let _ = fs::remove_file(&snap_path);

    assert_eq!(loaded.len(), 3);
    // Check NTFS volume
    let v0 = &loaded[0];
    assert_eq!(v0.len(), 2);
    assert!(v0.size_bytes.is_empty());
    assert!(v0.modified_secs.is_empty());
    assert!(v0.is_compact64_fids());
    assert_eq!(v0.sorted_fid_prefix_len(), 2);
    assert_eq!(v0.fid_delta_len(), 0);
    assert!(v0.name_offsets.capacity() > v0.len());
    let cn_new = v0.node_for_fid(Fid::from_ntfs((1 << 48) | 20)).unwrap();
    let dir_new = v0.node_for_fid(Fid::from_ntfs((4 << 48) | 10)).unwrap();
    assert_eq!(v0.parent_ids[cn_new as usize], dir_new);
    assert_eq!(v0.pinyin_of(cn_new), Some("zjbg"));
    assert_eq!(v0.modified_epoch_of(cn_new), Some(1_780_000_000));
    assert!(v0.node_usn_of(cn_new) > v0.node_usn_of(dir_new));
    let mut full = String::new();
    build_full_path(v0, cn_new, &mut full);
    assert_eq!(full, r"C:\Work\总结报告.md");

    // Check ReFS volume
    let v1 = &loaded[1];
    assert!(!v1.is_compact64_fids());
    assert_eq!(v1.node_for_fid(r_fid), Some(0));
    assert_eq!(v1.name_of(0), "archive.7z");

    // Check FallbackWalk volume keeps dense metadata
    let v2 = &loaded[2];
    assert_eq!(v2.size_bytes_of(0), Some(2_048));
    assert_eq!(v2.modified_epoch_of(0), Some(1_790_000_000));
    assert_eq!(v2.size_bytes.len(), 1);
    assert_eq!(v2.modified_secs.len(), 1);
}

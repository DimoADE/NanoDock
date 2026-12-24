use std::io;

use crate::usn::journal::parse_usn_record_buffer;
use crate::usn::types::{Fid, file_attr, reason};
use crate::usn::volume::{
    VolumeHandle, is_process_elevated, list_local_volumes, normalize_volume_device_path,
    validate_volume_guid_path,
};

fn build_v2_record(
    fid: u64,
    parent_fid: u64,
    usn: i64,
    ts: i64,
    reason_bits: u32,
    attrs: u32,
    name: &str,
) -> Vec<u8> {
    let utf16: Vec<u16> = name.encode_utf16().collect();
    let name_bytes = utf16.len() * 2;
    let raw_len = 60 + name_bytes;
    let padded_len = (raw_len + 7) & !7;
    let mut rec = vec![0u8; padded_len];
    rec[0..4].copy_from_slice(&(padded_len as u32).to_le_bytes());
    rec[4..6].copy_from_slice(&2u16.to_le_bytes());
    rec[8..16].copy_from_slice(&fid.to_le_bytes());
    rec[16..24].copy_from_slice(&parent_fid.to_le_bytes());
    rec[24..32].copy_from_slice(&usn.to_le_bytes());
    rec[32..40].copy_from_slice(&ts.to_le_bytes());
    rec[40..44].copy_from_slice(&reason_bits.to_le_bytes());
    rec[52..56].copy_from_slice(&attrs.to_le_bytes());
    rec[56..58].copy_from_slice(&(name_bytes as u16).to_le_bytes());
    rec[58..60].copy_from_slice(&60u16.to_le_bytes());
    for (idx, unit) in utf16.iter().enumerate() {
        let pos = 60 + idx * 2;
        rec[pos..pos + 2].copy_from_slice(&unit.to_le_bytes());
    }
    rec
}

fn build_v3_record(
    fid: u128,
    parent_fid: u128,
    usn: i64,
    ts: i64,
    reason_bits: u32,
    attrs: u32,
    name: &str,
) -> Vec<u8> {
    let utf16: Vec<u16> = name.encode_utf16().collect();
    let name_bytes = utf16.len() * 2;
    let raw_len = 76 + name_bytes;
    let padded_len = (raw_len + 7) & !7;
    let mut rec = vec![0u8; padded_len];
    rec[0..4].copy_from_slice(&(padded_len as u32).to_le_bytes());
    rec[4..6].copy_from_slice(&3u16.to_le_bytes());
    rec[8..24].copy_from_slice(&fid.to_le_bytes());
    rec[24..40].copy_from_slice(&parent_fid.to_le_bytes());
    rec[40..48].copy_from_slice(&usn.to_le_bytes());
    rec[48..56].copy_from_slice(&ts.to_le_bytes());
    rec[56..60].copy_from_slice(&reason_bits.to_le_bytes());
    rec[68..72].copy_from_slice(&attrs.to_le_bytes());
    rec[72..74].copy_from_slice(&(name_bytes as u16).to_le_bytes());
    rec[74..76].copy_from_slice(&76u16.to_le_bytes());
    for (idx, unit) in utf16.iter().enumerate() {
        let pos = 76 + idx * 2;
        rec[pos..pos + 2].copy_from_slice(&unit.to_le_bytes());
    }
    rec
}

#[test]
fn parses_mixed_v2_and_v3_records_zero_alloc() {
    let mut buf = Vec::new();
    buf.extend_from_slice(&987654321i64.to_le_bytes());
    buf.extend_from_slice(&build_v2_record(
        101,
        5,
        1000,
        133_000_000_000,
        reason::FILE_CREATE | reason::CLOSE,
        file_attr::HIDDEN,
        "报告.docx",
    ));
    buf.extend_from_slice(&build_v3_record(
        0x1122_3344_5566_7788_99AA_BBCC_DDEE_FF01,
        0x0000_0000_0000_0005,
        2000,
        133_000_000_500,
        reason::RENAME_NEW_NAME,
        file_attr::DIRECTORY,
        "Projects",
    ));

    let mut seen = Vec::new();
    let (cursor, count) = parse_usn_record_buffer(&buf, &mut |rec| {
        seen.push((
            rec.fid,
            rec.parent_fid,
            rec.usn,
            rec.reason,
            rec.file_attributes,
            String::from_utf16_lossy(rec.name_utf16),
        ));
    })
    .expect("parse buffer");

    assert_eq!(cursor, 987654321);
    assert_eq!(count, 2);
    assert_eq!(seen[0].0, Fid::from_ntfs(101));
    assert_eq!(seen[0].1, Fid::from_ntfs(5));
    assert_eq!(seen[0].5, "报告.docx");
    assert_eq!(seen[1].0, Fid(0x1122_3344_5566_7788_99AA_BBCC_DDEE_FF01));
    assert_eq!(seen[1].4, file_attr::DIRECTORY);
    assert_eq!(seen[1].5, "Projects");
}

#[test]
fn handles_truncated_and_corrupt_usn_buffers_safely() {
    assert!(parse_usn_record_buffer(&[1, 2, 3], &mut |_| {}).is_err());

    let mut buf = Vec::new();
    buf.extend_from_slice(&42i64.to_le_bytes());
    buf.extend_from_slice(&999u32.to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    let mut count = 0;
    let (cursor, n) = parse_usn_record_buffer(&buf, &mut |_| count += 1).expect("graceful stop");
    assert_eq!(cursor, 42);
    assert_eq!(n, 0);
    assert_eq!(count, 0);
}

#[test]
fn normalizes_volume_device_paths() {
    assert_eq!(normalize_volume_device_path(r"C:\").unwrap(), r"\\.\C:");
    assert_eq!(normalize_volume_device_path("D:").unwrap(), r"\\.\D:");
    assert_eq!(normalize_volume_device_path("e").unwrap(), r"\\.\e:");
    assert_eq!(normalize_volume_device_path(r"\\.\F:").unwrap(), r"\\.\F:");
    assert_eq!(
        normalize_volume_device_path(r"\\?\Volume{12345678-1234-5678-9abc-def012345678}\")
            .unwrap(),
        r"\\?\Volume{12345678-1234-5678-9abc-def012345678}"
    );
    assert_eq!(
        normalize_volume_device_path(r"\\?\Volume{12345678-1234-5678-9ABC-DEF012345678}")
            .unwrap(),
        r"\\?\Volume{12345678-1234-5678-9ABC-DEF012345678}"
    );
}

#[test]
fn rejects_unsafe_and_malformed_volume_paths() {
    let invalid_device_paths = [
        "",
        "..",
        r"\\attacker\share\x",
        r"\\.\PhysicalDrive0",
        r"\\?\PhysicalDrive0",
        r"\\?\UNC\attacker\share\x",
        r"\\?\GLOBALROOT\Device\Harddisk0\DR0",
        r"C:\Windows\System32",
        r"\\.\C:\Windows",
        r"C:\\",
        r"\\?\Volume{1234-5678}\",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\subpath",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\..\other",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}\\",
        r"\\?\Volume{11111111-1111-1111-1111-111111111111}/",
        r"\\?\Volume{zzzzzzzz-1111-1111-1111-111111111111}",
        r" \\?\Volume{11111111-1111-1111-1111-111111111111}",
        "\\\\?\\Volume{11111111-1111-1111-1111-111111111111}\0",
    ];

    for bad in invalid_device_paths {
        let Err(err) = normalize_volume_device_path(bad) else {
            panic!("normalize_volume_device_path should reject: {bad:?}");
        };
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "input: {bad:?}");

        let Err(guid_err) = validate_volume_guid_path(bad) else {
            panic!("validate_volume_guid_path should reject: {bad:?}");
        };
        assert_eq!(
            guid_err.kind(),
            io::ErrorKind::InvalidInput,
            "input: {bad:?}"
        );

        let Err(open_err) = VolumeHandle::open_read_only(bad) else {
            panic!("VolumeHandle::open_read_only should reject: {bad:?}");
        };
        assert_eq!(
            open_err.kind(),
            io::ErrorKind::InvalidInput,
            "input: {bad:?}"
        );
    }

    // Drive roots are rejected by strict GUID-only validator even though device normalizer allows them.
    for drive_root in [r"C:\", "D:", "e", r"\\.\F:"] {
        let Err(err) = validate_volume_guid_path(drive_root) else {
            panic!("validate_volume_guid_path should reject drive root: {drive_root:?}");
        };
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}

#[test]
fn discovers_local_volumes_and_checks_elevation_without_panicking() {
    let _elevated = is_process_elevated();
    let vols = list_local_volumes(false).expect("list_local_volumes");
    assert!(!vols.is_empty(), "expected at least one local NTFS/ReFS volume on Windows");
    assert!(vols.iter().any(|v| v.mount_point.ends_with('\\')));
}

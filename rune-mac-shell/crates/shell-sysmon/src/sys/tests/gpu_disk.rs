use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_0, PDH_FMT_COUNTERVALUE_ITEM_W,
};
use windows::core::PWSTR;

use super::*;

#[test]
fn utf16_gpu_engine_parsers_cover_case_overflow_and_non_ascii() {
    let cases: &[(&str, Option<u32>, bool, bool, bool)] = &[
        (
            "PID_12345_luid_0x00000000_0x0001_phys_0_eng_0_engtype_3D",
            Some(12345),
            true,
            false,
            false,
        ),
        ("pid_42_engtype_VideoDecode", Some(42), false, true, false),
        ("Pid_0_engtype_COPY", Some(0), false, false, true),
        ("pid_987654321", Some(987_654_321), false, false, false),
        // u32::MAX = 4294967295
        ("pid_4294967295_engtype_3d", Some(u32::MAX), true, false, false),
        // Overflow u32 -> None
        ("pid_4294967296_engtype_3d", None, true, false, false),
        // Empty digits / invalid chars / wrong prefix
        ("pid__engtype_3d", None, true, false, false),
        ("pid_12a3_engtype_3d", None, true, false, false),
        ("other_99_engtype_copy", None, false, false, true),
        ("pid_", None, false, false, false),
        ("", None, false, false, false),
        // Non-ASCII prefix must not match ASCII needle
        ("进程_pid_10_engtype_3d", None, true, false, false),
    ];

    for &(text, expected_pid, is_3d, is_video, is_copy) in cases {
        let wide: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(parse_pdh_gpu_pid_utf16(&wide), expected_pid, "text={text}");
        assert_eq!(utf16_contains_ascii_icase(&wide, b"engtype_3d"), is_3d, "text={text}");
        assert_eq!(utf16_contains_ascii_icase(&wide, b"engtype_video"), is_video, "text={text}");
        assert_eq!(utf16_contains_ascii_icase(&wide, b"engtype_copy"), is_copy, "text={text}");
    }

    // Empty needle always matches; needle longer than haystack never matches.
    let short: Vec<u16> = "ab".encode_utf16().collect();
    assert!(utf16_contains_ascii_icase(&short, b""));
    assert!(!utf16_contains_ascii_icase(&short, b"abcd"));
}

#[test]
fn format_dxgi_umd_version_and_bus_type_label_decode_correctly() {
    assert_eq!(format_dxgi_umd_version(0), "");
    let packed: u64 = (31u64 << 48) | (15u64 << 16) | 5161u64;
    assert_eq!(format_dxgi_umd_version(packed as i64), "31.0.15.5161");

    let bus_cases = [
        (1, "SCSI/SAS"),
        (10, "SCSI/SAS"),
        (7, "USB"),
        (8, "RAID"),
        (11, "SATA"),
        (17, "NVMe"),
        (0, ""),
        (99, ""),
        (-1, ""),
    ];
    for (code, expected) in bus_cases {
        assert_eq!(bus_type_label(code), expected, "bus_code={code}");
    }
}

#[test]
fn aggregate_gpu_engine_items_sums_clamps_and_filters_invalid_counters() {
    let mut names: Vec<Vec<u16>> = [
        "pid_100_luid_0_engtype_3D",
        "pid_100_luid_0_engtype_Copy",
        "pid_200_luid_0_engtype_VideoDecode",
        "pid_300_luid_0_engtype_3D",      // bad CStatus -> skipped
        "pid_400_luid_0_engtype_3D",      // NaN -> skipped
        "pid_500_luid_0_engtype_Copy",    // negative -> skipped
        "pid_600_luid_0_engtype_3D",      // pushes 3D total over 100 -> clamped
    ]
    .iter()
    .map(|s| s.encode_utf16().chain(std::iter::once(0)).collect())
    .collect();

    let make_item = |buf: &mut Vec<u16>, status: u32, val: f64| PDH_FMT_COUNTERVALUE_ITEM_W {
        szName: PWSTR(buf.as_mut_ptr()),
        FmtValue: PDH_FMT_COUNTERVALUE {
            CStatus: status,
            Anonymous: PDH_FMT_COUNTERVALUE_0 { doubleValue: val },
        },
    };

    let items = vec![
        make_item(&mut names[0], 0, 35.5),
        make_item(&mut names[1], 0, 12.5),
        make_item(&mut names[2], 0, 44.0),
        make_item(&mut names[3], 1, 99.0),
        make_item(&mut names[4], 0, f64::NAN),
        make_item(&mut names[5], 0, -10.0),
        make_item(&mut names[6], 0, 80.0),
    ];

    let mut sample = GpuEngineSample::default();
    aggregate_gpu_engine_items(&items, &mut sample);

    assert!((sample.engine_3d_percent - 100.0).abs() < 0.01);
    assert!((sample.engine_video_percent - 44.0).abs() < 0.01);
    assert!((sample.engine_copy_percent - 12.5).abs() < 0.01);

    // PID 100 accumulated 35.5 + 12.5 = 48.0 and kept first non-empty engine label ("3D")
    let (p100_pct, p100_eng) = sample.per_pid[&100];
    assert!((p100_pct - 48.0).abs() < 0.01);
    assert_eq!(p100_eng, "3D");

    assert_eq!(sample.per_pid[&200], (44.0, "Video"));
    assert_eq!(sample.per_pid[&600], (80.0, "3D"));
    assert!(!sample.per_pid.contains_key(&300));
    assert!(!sample.per_pid.contains_key(&400));
    assert!(!sample.per_pid.contains_key(&500));
}

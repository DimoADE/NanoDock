use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::time::Duration;

use super::*;

#[test]
fn utf16_roundtrip_handles_cjk_and_interior_nul() {
    let wide = to_wide_nul("NanoDock-测试");
    assert_eq!(*wide.last().unwrap(), 0);
    assert_eq!(decode_utf16_nul(&wide), "NanoDock-测试");

    let with_extra = [b'A' as u16, b'B' as u16, 0, b'C' as u16];
    assert_eq!(decode_utf16_nul(&with_extra), "AB");
}

#[test]
fn dpapi_protect_unprotect_roundtrip_and_wrong_entropy_rejected() {
    let secret = b"nanodock-foundation-secret-token";
    let entropy = b"nanodock-unit-entropy";
    let cipher = dpapi_protect(secret, Some(entropy)).expect("dpapi protect");
    assert_ne!(cipher, secret);

    let plain = dpapi_unprotect(&cipher, Some(entropy)).expect("dpapi unprotect");
    assert_eq!(plain, secret);

    assert!(
        dpapi_unprotect(&cipher, Some(b"wrong-entropy")).is_err(),
        "mismatched DPAPI entropy must fail"
    );
}

#[test]
fn zeroize_bytes_clears_buffer() {
    let mut buf = b"top-secret".to_vec();
    zeroize_bytes(&mut buf);
    assert!(buf.iter().all(|&b| b == 0));
}

#[test]
fn atomic_write_bytes_and_json_create_and_replace_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("nested").join("state.json");

    atomic_write_bytes(&target, b"v1").expect("write v1");
    assert_eq!(std::fs::read(&target).unwrap(), b"v1");

    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Sample {
        version: u32,
        name: String,
    }
    let val = Sample {
        version: 2,
        name: "wave2".to_owned(),
    };
    atomic_write_json(&target, &val).expect("write json");
    let decoded: Sample = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    assert_eq!(decoded, val);
    assert!(!app_data_dir().as_os_str().is_empty());
}

#[test]
fn validate_safe_windows_path_blocks_traversal_unc_and_dos_names() {
    assert!(validate_safe_windows_path(Path::new(r"C:\Users\demo\notes.txt")).is_ok());
    assert!(validate_safe_windows_path(Path::new("")).is_err());
    assert!(validate_safe_windows_path(Path::new(r"\\attacker\share\file")).is_err());
    assert!(validate_safe_windows_path(Path::new(r"\\.\PhysicalDrive0")).is_err());
    assert!(validate_safe_windows_path(Path::new(r"C:\Temp\..\Windows\System32")).is_err());
    assert!(validate_safe_windows_path(Path::new(r"C:\Temp\CON.txt")).is_err());
    assert!(validate_safe_windows_path(Path::new("C:\\Temp\\bad\0name")).is_err());
}

#[test]
fn owned_library_load_system_loads_kernel32_and_rejects_paths() {
    assert!(OwnedLibrary::load_system("kernel32.dll").is_some());
    assert!(OwnedLibrary::load_system(r"..\kernel32.dll").is_none());
    assert!(OwnedLibrary::load_system(r"C:\Windows\System32\kernel32.dll").is_none());
}

#[test]
fn ssrf_guard_blocks_ipv4_mapped_ipv6_and_private_ranges() {
    // ::ffff:127.0.0.1 and ::ffff:10.0.0.1 and ::ffff:169.254.169.254
    let mapped_loopback = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x7f00, 0x0001);
    let mapped_private = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x0a00, 0x0001);
    let mapped_imds = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0xa9fe, 0xa9fe);
    let mapped_public = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x0101, 0x0101);

    assert!(is_ssrf_blocked_ip(IpAddr::V6(mapped_loopback)));
    assert!(is_ssrf_blocked_ip(IpAddr::V6(mapped_private)));
    assert!(is_ssrf_blocked_ip(IpAddr::V6(mapped_imds)));
    assert!(is_ssrf_blocked_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
    assert!(is_ssrf_blocked_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    assert!(!is_ssrf_blocked_ip(IpAddr::V6(mapped_public)));
    assert!(!is_ssrf_blocked_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
}

#[test]
fn redirect_hop_blocks_https_downgrade_and_detects_cross_origin() {
    assert!(
        validate_redirect_hop("https://cal.example.com/a", "http://cal.example.com/b", false)
            .is_err(),
        "HTTPS to HTTP downgrade must be rejected"
    );
    assert_eq!(
        validate_redirect_hop(
            "https://cal.example.com/a",
            "https://cal.example.com/b",
            false
        ),
        Ok(true)
    );
    assert_eq!(
        validate_redirect_hop(
            "https://cal.example.com/a",
            "https://cdn.other.com/b",
            false
        ),
        Ok(false)
    );
    assert!(
        validate_redirect_hop(
            "https://cal.example.com/a",
            "https://[::ffff:127.0.0.1]/secret",
            true
        )
        .is_err()
    );
    let _agent = build_platform_tls_agent(Duration::from_secs(5));
}

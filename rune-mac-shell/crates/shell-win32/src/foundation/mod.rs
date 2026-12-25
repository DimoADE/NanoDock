//! Unified Layer 1 Windows platform foundation shared across NanoDock crates:
//! - Windows Credential Manager & DPAPI with volatile memory zeroization ([`credentials`])
//! - Atomic file writes (`MoveFileExW`) and NanoDock app-data path ([`fs_io`])
//! - UTF-16 NUL-terminated encoding/decoding helpers ([`utf16`])
//! - Shared Win32 RAII guards ([`raii`])
//! - Safe Windows path validation ([`path_guard`])
//! - Platform TLS HTTP agent + SSRF (`Ipv6Addr::to_ipv4_mapped`) & redirect verification ([`http_tls`])

pub mod credentials;
pub mod fs_io;
pub mod http_tls;
pub mod path_guard;
pub mod raii;
pub mod utf16;

#[cfg(test)]
mod tests;

pub use credentials::{
    CredentialVaultError, MAX_CREDENTIAL_BLOB_BYTES, WindowsCredentialVault, dpapi_protect,
    dpapi_unprotect, zeroize_bytes,
};
pub use fs_io::{app_data_dir, atomic_write_bytes, atomic_write_json};
pub use http_tls::{
    build_platform_tls_agent, is_same_http_origin, is_ssrf_blocked_ip, parse_http_origin,
    validate_redirect_hop, validate_url_ssrf,
};
pub use path_guard::validate_safe_windows_path;
pub use raii::{
    ClipboardGuard, HdropFinishGuard, OwnedHandle, OwnedLibrary, OwnedScHandle, WinHttpHandle,
};
pub use utf16::{decode_utf16_nul, to_wide_nul};

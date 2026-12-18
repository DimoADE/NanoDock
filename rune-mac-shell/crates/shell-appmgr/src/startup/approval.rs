//! Pure encoder and decoder for Windows `Explorer\StartupApproved` 12-byte binary flags.
//!
//! Layout used by Windows Task Manager and Shell:
//! - Bytes `0..4`: little-endian `u32` status flags. An even low byte (`0x02`, `0x06`, ...)
//!   means enabled; an odd low byte (`0x03`, `0x07`, ...) means disabled.
//! - Bytes `4..12`: little-endian `u64` Windows `FILETIME` (100-nanosecond ticks since
//!   1601-01-01 UTC) recording when the entry was disabled, or `0` when enabled.

/// Decodes whether a `StartupApproved` binary value marks the entry as enabled.
///
/// An empty slice defaults to `true` (Windows treats entries without an explicit
/// `StartupApproved` record as enabled). Even first byte (`0x02`, `0x06`, ...) is enabled;
/// odd first byte (`0x03`, `0x07`, ...) is disabled.
#[inline]
pub fn decode_startup_approved_enabled(bytes: &[u8]) -> bool {
    match bytes.first() {
        Some(&first) => (first & 0x01) == 0,
        None => true,
    }
}

/// Decodes the trailing 8-byte little-endian `FILETIME` timestamp from a 12-byte
/// `StartupApproved` binary value, if at least 12 bytes are present.
#[inline]
pub fn decode_startup_approved_filetime(bytes: &[u8]) -> Option<u64> {
    let slice = bytes.get(4..12)?;
    let arr: [u8; 8] = slice.try_into().ok()?;
    Some(u64::from_le_bytes(arr))
}

/// Encodes a Task-Manager-compatible 12-byte `StartupApproved` binary value.
///
/// Writes `0x02` for enabled or `0x03` for disabled in byte 0, zero padding in bytes `1..4`,
/// and `filetime` as little-endian `u64` in bytes `4..12`.
#[inline]
pub fn encode_startup_approved_bytes(enabled: bool, filetime: u64) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0] = if enabled { 0x02 } else { 0x03 };
    let ts = filetime.to_le_bytes();
    out[4..12].copy_from_slice(&ts);
    out
}

/// Returns the current system timestamp as a Windows `FILETIME` (`u64` in 100ns ticks).
#[inline]
pub fn current_windows_filetime_u64() -> u64 {
    shell_win32::current_windows_filetime().max(0) as u64
}

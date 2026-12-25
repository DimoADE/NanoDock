//! UTF-16 Win32 string encoding and decoding helpers.

/// Encodes a UTF-8 string slice into a NUL-terminated UTF-16 buffer for Win32 `*W` APIs.
pub fn to_wide_nul(input: &str) -> Vec<u16> {
    input.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Decodes a NUL-terminated (or full-slice) UTF-16 buffer into a Rust `String`.
pub fn decode_utf16_nul(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

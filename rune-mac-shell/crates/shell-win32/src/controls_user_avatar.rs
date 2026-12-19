//! Windows user account avatar discovery and circular RGBA decoding for the Nano Start Menu.

use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use windows::Win32::Security::{
    GetSidIdentifierAuthority, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
    IsValidSid, PSID, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows_registry::LOCAL_MACHINE;

use crate::raii::OwnedHandle;

/// Target square pixel resolution for decoded user avatars (crisp at 26 DIP up to 350% DPI).
const AVATAR_TARGET_PX: u32 = 96;
/// Safety cap on avatar file size (16 MiB) to guard against corrupt or oversized files.
const MAX_AVATAR_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Preferred registry value names under
/// `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\<SID>`.
const ACCOUNT_PICTURE_VALUE_NAMES: &[&str] = &[
    "Image192",
    "Image208",
    "Image240",
    "Image96",
    "Image448",
    "Image424",
    "Image64",
    "Image48",
    "Image40",
    "Image32",
    "Image1080",
];

/// Returns the current process user SID formatted as `"S-1-..."`.
fn current_process_user_sid_string() -> Option<String> {
    let token = OwnedHandle::query_process_token(unsafe { GetCurrentProcess() }).ok()?;

    let mut needed: u32 = 0;
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) };
    if needed == 0 || needed > 64 * 1024 {
        return None;
    }

    let words = (needed as usize).div_ceil(std::mem::size_of::<u64>());
    let mut buf = vec![0u64; words];
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .ok()?;

    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    format_sid_string(user.User.Sid)
}

fn format_sid_string(psid: PSID) -> Option<String> {
    if psid.0.is_null() || !unsafe { IsValidSid(psid) }.as_bool() {
        return None;
    }
    let auth_ptr = unsafe { GetSidIdentifierAuthority(psid) };
    let count_ptr = unsafe { GetSidSubAuthorityCount(psid) };
    if auth_ptr.is_null() || count_ptr.is_null() {
        return None;
    }
    let auth = unsafe { &*auth_ptr }.Value;
    let authority = ((auth[0] as u64) << 40)
        | ((auth[1] as u64) << 32)
        | ((auth[2] as u64) << 24)
        | ((auth[3] as u64) << 16)
        | ((auth[4] as u64) << 8)
        | (auth[5] as u64);
    let sub_count = unsafe { *count_ptr } as u32;
    let mut out = format!("S-1-{authority}");
    for idx in 0..sub_count {
        let sub_ptr = unsafe { GetSidSubAuthority(psid, idx) };
        if sub_ptr.is_null() {
            return None;
        }
        let sub = unsafe { *sub_ptr };
        out.push('-');
        out.push_str(&sub.to_string());
    }
    Some(out)
}

/// Returns `true` when `path` points to Windows' built-in generic silhouette placeholder
/// (`%ProgramData%\Microsoft\User Account Pictures\user*.png` / `guest*.png`).
fn is_generic_default_avatar_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    if !lower.contains("\\microsoft\\user account pictures\\") {
        return false;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let stem = stem.to_ascii_lowercase();
    stem == "user"
        || stem.starts_with("user-")
        || stem == "guest"
        || stem.starts_with("guest-")
}

/// Resolves the on-disk file path for the current Windows user's real account picture, if one
/// exists. Returns `None` when no custom/real user avatar is present.
pub fn current_windows_user_avatar_path() -> Option<PathBuf> {
    if let Some(sid) = current_process_user_sid_string() {
        let subkey = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{sid}"
        );
        if let Ok(key) = LOCAL_MACHINE.open(&subkey) {
            for value_name in ACCOUNT_PICTURE_VALUE_NAMES {
                if let Ok(raw_path) = key.get_string(value_name) {
                    let trimmed = raw_path.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let path = PathBuf::from(trimmed);
                    if !is_generic_default_avatar_path(&path) && path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }

    let appdata = std::env::var_os("APPDATA")?;
    let dir = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("AccountPictures");
    let entries = std::fs::read_dir(&dir).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || is_generic_default_avatar_path(&path) {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        let supported = matches!(
            ext.as_deref(),
            Some("jpg" | "jpeg" | "png" | "bmp" | "accountpicture-ms")
        );
        if !supported {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(prev, _)| modified > *prev) {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

/// Extracts the largest embedded JPEG (`FF D8 FF ... FF D9`) slice from a Windows
/// `.accountpicture-ms` container file.
fn extract_largest_embedded_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    let mut best: Option<&[u8]> = None;
    let mut pos = 0usize;
    while pos + 4 < bytes.len() {
        if bytes[pos] == 0xFF && bytes[pos + 1] == 0xD8 && bytes[pos + 2] == 0xFF {
            let mut end = pos + 3;
            while end + 1 < bytes.len() {
                if bytes[end] == 0xFF && bytes[end + 1] == 0xD9 {
                    let candidate = &bytes[pos..=end + 1];
                    if best.is_none_or(|prev| candidate.len() > prev.len()) {
                        best = Some(candidate);
                    }
                    pos = end + 2;
                    break;
                }
                end += 1;
            }
            if end + 1 >= bytes.len() {
                break;
            }
        } else {
            pos += 1;
        }
    }
    best
}

fn apply_circular_alpha_mask(rgba: &mut [u8], size: u32) {
    let n = size as usize;
    if rgba.len() != n * n * 4 || size == 0 {
        return;
    }
    let center = (size as f32 - 1.0) * 0.5;
    let radius = (size as f32) * 0.5 - 0.5;
    for y in 0..n {
        let dy = y as f32 - center;
        for x in 0..n {
            let dx = x as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let coverage = (radius + 0.5 - dist).clamp(0.0, 1.0);
            let idx = (y * n + x) * 4 + 3;
            rgba[idx] = ((rgba[idx] as f32) * coverage).round() as u8;
        }
    }
}

fn decode_avatar_bytes(bytes: &[u8], is_accountpicture_ms: bool) -> Option<(u32, u32, Vec<u8>)> {
    let img_bytes = if is_accountpicture_ms {
        extract_largest_embedded_jpeg(bytes)?
    } else {
        bytes
    };
    let decoded = image::load_from_memory(img_bytes).ok()?;
    let (w, h) = (decoded.width(), decoded.height());
    if w == 0 || h == 0 {
        return None;
    }
    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = decoded.crop_imm(x0, y0, side, side);
    let resized = if side == AVATAR_TARGET_PX {
        cropped.to_rgba8()
    } else {
        cropped
            .resize_exact(AVATAR_TARGET_PX, AVATAR_TARGET_PX, FilterType::Lanczos3)
            .to_rgba8()
    };
    let mut rgba = resized.into_raw();
    apply_circular_alpha_mask(&mut rgba, AVATAR_TARGET_PX);
    Some((AVATAR_TARGET_PX, AVATAR_TARGET_PX, rgba))
}

/// Decodes a Windows account picture file into a circularly masked straight-alpha RGBA8 buffer.
pub fn load_windows_user_avatar_rgba_from_path(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_AVATAR_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let is_ms = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("accountpicture-ms"));
    decode_avatar_bytes(&bytes, is_ms)
}

/// Loads the current Windows user's real account picture as a circularly masked RGBA8 buffer.
/// Returns `None` if no real avatar is configured or decoding fails.
pub fn current_windows_user_avatar_rgba() -> Option<(u32, u32, Vec<u8>)> {
    let path = current_windows_user_avatar_path()?;
    load_windows_user_avatar_rgba_from_path(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_process_sid_formats_valid_windows_sid() {
        let sid = current_process_user_sid_string().expect("current process user SID");
        assert!(sid.starts_with("S-1-"), "unexpected SID format: {sid}");
        assert!(sid.split('-').count() >= 4, "SID too short: {sid}");
    }

    #[test]
    fn generic_default_avatar_paths_are_rejected_while_user_pictures_are_kept() {
        assert!(is_generic_default_avatar_path(Path::new(
            r"C:\ProgramData\Microsoft\User Account Pictures\user-192.png"
        )));
        assert!(is_generic_default_avatar_path(Path::new(
            r"C:\ProgramData\Microsoft\User Account Pictures\guest.png"
        )));
        assert!(!is_generic_default_avatar_path(Path::new(
            r"C:\Users\Public\AccountPictures\S-1-5-21-1-2-3-1001\{GUID}-Image192.jpg"
        )));
    }

    #[test]
    fn extract_largest_embedded_jpeg_picks_largest_payload() {
        let mut blob = Vec::new();
        blob.extend_from_slice(b"HEADER");
        blob.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0, 0x01, 0xFF, 0xD9]);
        blob.extend_from_slice(b"GAP");
        let large = [0xFF, 0xD8, 0xFF, 0xE0, 0x10, 0x20, 0x30, 0x40, 0xFF, 0xD9];
        blob.extend_from_slice(&large);
        assert_eq!(extract_largest_embedded_jpeg(&blob), Some(&large[..]));
    }

    #[test]
    fn decode_avatar_applies_circular_mask_with_transparent_corners_and_opaque_center() {
        let mut png = Vec::new();
        let img = image::RgbaImage::from_pixel(32, 24, image::Rgba([40, 120, 220, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");
        let (w, h, rgba) = decode_avatar_bytes(&png, false).expect("decode avatar");
        assert_eq!((w, h), (AVATAR_TARGET_PX, AVATAR_TARGET_PX));
        // Top-left corner must be clipped transparent.
        assert_eq!(rgba[3], 0);
        // Center pixel must remain fully opaque.
        let center_idx = ((AVATAR_TARGET_PX / 2) * AVATAR_TARGET_PX + (AVATAR_TARGET_PX / 2)) as usize * 4;
        assert_eq!(rgba[center_idx + 3], 255);
    }

    #[test]
    fn live_windows_user_avatar_loads_cleanly_when_present() {
        if let Some(path) = current_windows_user_avatar_path() {
            let (w, h, rgba) = load_windows_user_avatar_rgba_from_path(&path)
                .expect("configured Windows avatar should decode cleanly");
            assert_eq!((w, h), (AVATAR_TARGET_PX, AVATAR_TARGET_PX));
            assert_eq!(rgba.len(), (w * h * 4) as usize);
        }
    }
}

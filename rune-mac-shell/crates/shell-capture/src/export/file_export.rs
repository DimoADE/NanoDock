use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::model::{ExportFormat, ExportOptions, RgbaBuffer};

static EXPORT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Converts Unix seconds into `(year, month, day, hour, minute, second)` in civil UTC calendar
/// using Howard Hinnant's exact civil-from-days algorithm.
fn unix_secs_to_civil(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400) as u32;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    let year = y + i64::from(m <= 2);

    (year, m, d, hour, minute, second)
}

/// Converts local system wall-clock time to equivalent civil Unix seconds for default file naming.
fn local_wall_clock_unix_secs() -> i64 {
    let st = unsafe { GetLocalTime() };
    let y = i64::from(st.wYear) - i64::from(st.wMonth <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(st.wMonth);
    let d = u64::from(st.wDay);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    days * 86_400
        + i64::from(st.wHour) * 3_600
        + i64::from(st.wMinute) * 60
        + i64::from(st.wSecond)
}

fn sanitize_file_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let illegal = matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            || (ch as u32) < 0x20;
        if illegal {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim_matches(|c: char| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "NanoShot".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Formats a screenshot file name from a template containing `{YYYY}`, `{MM}`, `{DD}`,
/// `{YYYYMMDD}`, `{HH}`, `{mm}`, `{SS}`, `{HHMMSS}` placeholders and appends the format extension.
#[must_use]
pub fn format_file_name(template: &str, unix_secs: i64, format: ExportFormat) -> String {
    let (year, month, day, hour, minute, second) = unix_secs_to_civil(unix_secs);
    let yyyy = format!("{year:04}");
    let mm_month = format!("{month:02}");
    let dd = format!("{day:02}");
    let yyyymmdd = format!("{yyyy}{mm_month}{dd}");
    let hh = format!("{hour:02}");
    let mm_min = format!("{minute:02}");
    let ss = format!("{second:02}");
    let hhmmss = format!("{hh}{mm_min}{ss}");

    let base_tpl = if template.trim().is_empty() {
        "NanoShot_{YYYYMMDD}_{HHMMSS}"
    } else {
        template
    };

    let expanded = base_tpl
        .replace("{YYYYMMDD}", &yyyymmdd)
        .replace("{HHMMSS}", &hhmmss)
        .replace("{YYYY}", &yyyy)
        .replace("{MM}", &mm_month)
        .replace("{DD}", &dd)
        .replace("{HH}", &hh)
        .replace("{mm}", &mm_min)
        .replace("{SS}", &ss);

    let sanitized = sanitize_file_name(&expanded);
    let ext = format.extension();
    let expected_suffix = format!(".{ext}");

    let has_ext = sanitized
        .rsplit_once('.')
        .is_some_and(|(_, existing)| existing.eq_ignore_ascii_case(ext));
    if has_ext {
        sanitized
    } else {
        format!("{sanitized}{expected_suffix}")
    }
}

/// Returns the default screenshot save directory (`%USERPROFILE%\Pictures\NanoShot`).
#[must_use]
pub fn default_save_directory() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Pictures").join("NanoShot")
}

/// Encodes an [`RgbaBuffer`] into lossless PNG bytes optimized for low-latency clipboard & history
/// persistence (`Compression::Fast` + `FilterType::Sub` with pre-allocated output buffer).
pub(crate) fn encode_png_fast(image: &RgbaBuffer) -> Result<Vec<u8>, String> {
    if image.is_empty() {
        return Err("cannot encode empty image".to_string());
    }
    let mut buf = Vec::with_capacity((image.pixels.len() / 2).max(1024));
    let mut encoder = png::Encoder::new(&mut buf, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Sub);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("PNG header encode error: {e}"))?;
    writer
        .write_image_data(&image.pixels)
        .map_err(|e| format!("PNG data encode error: {e}"))?;
    drop(writer);
    Ok(buf)
}

/// Encodes an [`RgbaBuffer`] in pure Rust into PNG, JPEG, or lossless WebP bytes.
pub fn encode_image(
    image: &RgbaBuffer,
    format: ExportFormat,
    jpeg_quality: u32,
) -> Result<Vec<u8>, String> {
    if image.is_empty() {
        return Err("cannot encode empty image".to_string());
    }
    match format {
        ExportFormat::Png => {
            // User file exports preserve default balanced PNG compression ratio.
            let mut buf = Vec::with_capacity((image.pixels.len() / 3).max(1024));
            let mut encoder = png::Encoder::new(&mut buf, image.width, image.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|e| format!("PNG header encode error: {e}"))?;
            writer
                .write_image_data(&image.pixels)
                .map_err(|e| format!("PNG data encode error: {e}"))?;
            drop(writer);
            Ok(buf)
        }
        ExportFormat::Jpeg => {
            // Composite straight RGBA onto white background for opaque RGB JPEG output.
            let mut rgb = Vec::with_capacity((image.width as usize) * (image.height as usize) * 3);
            for px in image.pixels.as_chunks::<4>().0 {
                let a = u16::from(px[3]);
                let inv = 255 - a;
                let r = ((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8;
                let g = ((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8;
                let b = ((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8;
                rgb.extend_from_slice(&[r, g, b]);
            }
            let mut buf = Vec::new();
            let quality = jpeg_quality.clamp(1, 100) as u8;
            let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality);
            encoder
                .encode(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG encode error: {e}"))?;
            Ok(buf)
        }
        ExportFormat::WebP => {
            let mut buf = Vec::new();
            let encoder = WebPEncoder::new_lossless(&mut buf);
            encoder
                .encode(
                    &image.pixels,
                    image.width,
                    image.height,
                    ExtendedColorType::Rgba8,
                )
                .map_err(|e| format!("WebP encode error: {e}"))?;
            Ok(buf)
        }
    }
}

fn resolve_unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("NanoShot");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png");

    for suffix in 1u32..=10_000 {
        let next = dir.join(format!("{stem}_{suffix}.{ext}"));
        if !next.exists() {
            return next;
        }
    }
    let seq = EXPORT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("{stem}_{seq}.{ext}"))
}

/// Encodes and atomically writes `image` to disk, creating missing directories and avoiding
/// filename collisions by appending `_1`, `_2`, ... suffixes.
pub fn save_image_to_file(image: &RgbaBuffer, opts: &ExportOptions) -> Result<PathBuf, String> {
    let dir = if opts.directory.as_os_str().is_empty() {
        default_save_directory()
    } else {
        opts.directory.clone()
    };
    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create export dir `{}`: {e}", dir.display()))?;

    let bytes = encode_image(image, opts.format, opts.jpeg_quality)?;
    let name = format_file_name(
        &opts.file_name_template,
        local_wall_clock_unix_secs(),
        opts.format,
    );
    let dest = resolve_unique_path(&dir, &name);

    let seq = EXPORT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".nanoshot_export_{seq}.tmp"));
    fs::write(&tmp_path, &bytes)
        .map_err(|e| format!("failed to write temp export file: {e}"))?;
    fs::rename(&tmp_path, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("failed to move export file to `{}`: {e}", dest.display())
    })?;
    Ok(dest)
}

fn split_command_tokens(template: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut quote_char = '"';

    for ch in template.chars() {
        if in_quotes {
            if ch == quote_char {
                in_quotes = false;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            in_quotes = true;
            quote_char = ch;
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Asynchronously launches a user-configured external command template, substituting `{path}` with
/// `saved_path`. An empty or whitespace-only template is a no-op returning `Ok(())`.
pub fn run_custom_send_command(template: &str, saved_path: &Path) -> Result<(), String> {
    if template.trim().is_empty() {
        return Ok(());
    }
    let path_str = saved_path.to_string_lossy();
    let tokens: Vec<String> = split_command_tokens(template)
        .into_iter()
        .map(|tok| tok.replace("{path}", &path_str))
        .collect();
    let Some((program, args)) = tokens.split_first() else {
        return Ok(());
    };
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_child| ())
        .map_err(|e| format!("failed to spawn custom send command `{program}`: {e}"))
}

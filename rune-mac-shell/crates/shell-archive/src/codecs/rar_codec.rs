//! Pure-Rust RAR4 & RAR5 header parser with native Store extraction and external-7z fallback.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Instant;

use crate::codecs::dispatch::{
    compute_stats, dos_datetime_to_unix, should_extract_entry, write_stream_checked,
};
use crate::codecs::external_probe::{
    extract_with_external_7z_checked, list_with_external_7z, probe_external_7z,
    test_with_external_7z,
};
use crate::encoding::{detect_codepage, normalize_decoded_path, redecode_index};
use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveIndex, ArchiveResult, Codepage,
    ExtractOptions, ExtractSummary, TestIssue, TestReport,
};
use crate::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use crate::security::{StreamBombGuard, check_zip_bomb, resolve_safe_extract_path};
use crate::smart_extract::{ConflictResolution, plan_smart_extract, resolve_conflict_path};
use crate::volumes::{MultiVolumeReader, discover_volumes};

const RAR5_SIG: &[u8; 8] = b"Rar!\x1A\x07\x01\x00";
const RAR4_SIG: &[u8; 7] = b"Rar!\x1A\x07\x00";
const COPY_BUF_SIZE: usize = 64 * 1024;

struct RarLoc {
    entry: ArchiveEntry,
    data_offset: u64,
    data_size: u64,
    is_store: bool,
}

#[derive(Default)]
struct ParsedRar {
    locations: Vec<RarLoc>,
    is_solid: bool,
    is_multi_volume: bool,
    has_encrypted_headers: bool,
}

/// Opens a RAR4/RAR5 archive and parses its entry headers in pure Rust.
pub fn open_rar(
    path: &Path,
    password: Option<&str>,
    preferred_locale: &str,
) -> ArchiveResult<ArchiveIndex> {
    open_rar_with_external(path, password, preferred_locale, None)
}

/// Opens a RAR4/RAR5 archive with an optional external `7z.exe` path for encrypted headers.
pub fn open_rar_with_external(
    path: &Path,
    password: Option<&str>,
    preferred_locale: &str,
    external_7z_path: Option<&Path>,
) -> ArchiveResult<ArchiveIndex> {
    let volumes = discover_volumes(path)?;
    let (mut reader, _) = MultiVolumeReader::open_discovered(path)?;
    let archive_file_bytes = reader.total_len();
    let parsed = parse_rar_stream(&mut reader)?;

    if parsed.has_encrypted_headers {
        if let Some(exe) = probe_external_7z(external_7z_path).detected_path {
            let entries = list_with_external_7z(&exe, path, password)?;
            let stats = compute_stats(&entries, archive_file_bytes, parsed.is_solid, true, volumes.len());
            return Ok(ArchiveIndex {
                archive_path: path.to_path_buf(), format: ArchiveFormat::Rar, detected_codepage: Codepage::Utf8,
                active_codepage: Codepage::Auto, comment: None, volume_paths: volumes, stats, entries,
            });
        }
        return Err(if password.is_some() {
            ArchiveError::ExternalBackendRequired("encrypted RAR headers require 7z.exe".into())
        } else {
            ArchiveError::PasswordRequired
        });
    }

    let entries: Vec<ArchiveEntry> = parsed.locations.into_iter().map(|l| l.entry).collect();
    let detected = detect_codepage(&entries, preferred_locale);
    let mut stats = compute_stats(&entries, archive_file_bytes, parsed.is_solid, false, volumes.len());
    stats.is_multi_volume |= parsed.is_multi_volume;
    let mut index = ArchiveIndex {
        archive_path: path.to_path_buf(), format: ArchiveFormat::Rar, detected_codepage: detected,
        active_codepage: Codepage::Auto, comment: None, volume_paths: volumes, stats, entries,
    };
    redecode_index(&mut index, Codepage::Auto);
    Ok(index)
}

/// Reads an uncompressed (Store) RAR entry up to `max_bytes`.
pub fn read_rar_entry_bytes(path: &Path, entry_path: &str, max_bytes: usize) -> ArchiveResult<Vec<u8>> {
    let target = normalize_decoded_path(entry_path);
    let (mut reader, _) = MultiVolumeReader::open_discovered(path)?;
    let parsed = parse_rar_stream(&mut reader)?;
    let loc = parsed
        .locations
        .iter()
        .find(|l| l.entry.path == target)
        .ok_or_else(|| ArchiveError::Other(format!("RAR entry not found: {target}")))?;
    if loc.entry.is_encrypted || !loc.is_store {
        return Err(ArchiveError::ExternalBackendRequired(format!(
            "RAR entry `{}` ({}) requires external 7z.exe",
            loc.entry.path, loc.entry.method
        )));
    }
    reader.seek(SeekFrom::Start(loc.data_offset))?;
    let want = usize::try_from(loc.data_size).map_or(max_bytes, |n| n.min(max_bytes));
    let mut out = vec![0u8; want];
    reader.read_exact(&mut out)?;
    Ok(out)
}

/// Extracts Store RAR entries natively or delegates compressed/encrypted RARs to `7z.exe`
/// through the staged security pipeline (conflict policy, symlink rejection, MOTW, and quotas).
pub fn extract_rar(
    path: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    let mut index = open_rar_with_external(
        path,
        options.password.as_deref(),
        "zh-CN",
        options.external_7z_path.as_deref(),
    )?;
    redecode_index(&mut index, options.codepage);
    if options.zip_bomb_guard {
        check_zip_bomb(&index, &options.dest_parent)
            .map_err(|a| ArchiveError::SecurityBlocked(Box::new(a)))?;
    }
    let plan = plan_smart_extract(path, &index.entries, options.mode, &options.dest_parent, options.ignore_os_junk);
    let (mut reader, _) = MultiVolumeReader::open_discovered(path)?;
    let parsed = parse_rar_stream(&mut reader)?;
    if parsed.has_encrypted_headers
        || parsed.locations.iter().any(|l| !l.entry.is_dir && (!l.is_store || l.entry.is_encrypted))
    {
        if let Some(exe) = probe_external_7z(options.external_7z_path.as_deref()).detected_path {
            return extract_with_external_7z_checked(
                &exe,
                path,
                &plan.target_dir,
                options,
                cancel,
                pause,
                progress,
            );
        }
        return Err(ArchiveError::ExternalBackendRequired(
            "compressed or encrypted RAR extraction requires external 7z.exe".into(),
        ));
    }

    fs::create_dir_all(&plan.target_dir)?;
    progress.set_totals(parsed.locations.len(), parsed.locations.iter().map(|l| l.data_size).sum());
    let mut summary = ExtractSummary { output_dir: plan.target_dir.clone(), ..ExtractSummary::default() };
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut bomb_guard = options.zip_bomb_guard.then(|| {
        StreamBombGuard::with_default_policy(path, index.stats.archive_file_bytes, &plan.target_dir)
    });

    for (loc, meta) in parsed.locations.iter().zip(&index.entries) {
        pause.wait_or_cancel(cancel)?;
        let Some(rel_str) = should_extract_entry(&meta.path, options) else { continue };
        let target = resolve_safe_extract_path(&plan.target_dir, &rel_str)?;
        if loc.entry.is_symlink {
            summary.blocked_symlinks += 1;
            progress.advance_item(&rel_str);
            continue;
        }
        if loc.entry.is_dir {
            fs::create_dir_all(&target)?;
            summary.extracted_dirs += 1;
            progress.advance_item(&rel_str);
            continue;
        }
        let write_path = match resolve_conflict_path(&target, options.conflict_policy, loc.entry.modified_unix_secs) {
            ConflictResolution::Write(p) => p,
            ConflictResolution::Skip | ConflictResolution::AskUser => {
                summary.skipped_conflicts += 1;
                progress.advance_item(&rel_str);
                continue;
            }
        };
        reader.seek(SeekFrom::Start(loc.data_offset))?;
        let mut slice_reader = (&mut reader).take(loc.data_size);
        let _ = write_stream_checked(
            path,
            &write_path,
            &mut slice_reader,
            &mut buf,
            options.inherit_motw_zone,
            bomb_guard.as_mut(),
            Some(loc.data_size),
            cancel,
            pause,
            progress,
            &mut summary,
        )?;
        progress.advance_item(&rel_str);
    }
    Ok(summary)
}

/// Tests a RAR archive (verifying Store entries natively or delegating to external `7z.exe`).
pub fn test_rar(
    path: &Path,
    password: Option<&str>,
    external_7z_path: Option<&Path>,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<TestReport> {
    let start = Instant::now();
    let (mut reader, _) = MultiVolumeReader::open_discovered(path)?;
    let parsed = parse_rar_stream(&mut reader)?;
    if parsed.has_encrypted_headers
        || parsed.locations.iter().any(|l| !l.entry.is_dir && (!l.is_store || l.entry.is_encrypted))
    {
        if let Some(exe) = probe_external_7z(external_7z_path).detected_path {
            return test_with_external_7z(&exe, path, password);
        }
        return Err(ArchiveError::ExternalBackendRequired(
            "testing compressed or encrypted RAR requires external 7z.exe".into(),
        ));
    }

    let mut report = TestReport {
        archive_path: path.to_path_buf(), format: Some(ArchiveFormat::Rar),
        total_entries: parsed.locations.len(), ..TestReport::default()
    };
    progress.set_totals(parsed.locations.len(), reader.total_len());
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    for loc in &parsed.locations {
        pause.wait_or_cancel(cancel)?;
        if !loc.entry.is_dir {
            reader.seek(SeekFrom::Start(loc.data_offset))?;
            let mut rem = loc.data_size;
            while rem > 0 {
                pause.wait_or_cancel(cancel)?;
                let want = (rem as usize).min(buf.len());
                match reader.read(&mut buf[..want]) {
                    Ok(0) => {
                        report.issues.push(TestIssue { entry_path: loc.entry.path.clone(), reason: "unexpected EOF in RAR payload".into() });
                        break;
                    }
                    Ok(n) => { rem -= n as u64; report.total_bytes_verified += n as u64; progress.add_bytes(n as u64); }
                    Err(e) => {
                        report.issues.push(TestIssue { entry_path: loc.entry.path.clone(), reason: e.to_string() });
                        break;
                    }
                }
            }
            report.tested_files += 1;
        }
        progress.advance_item(&loc.entry.path);
    }
    report.elapsed_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

fn parse_rar_stream<R: Read + Seek>(reader: &mut R) -> ArchiveResult<ParsedRar> {
    let mut sig = [0u8; 8];
    reader.seek(SeekFrom::Start(0))?;
    let n = reader.read(&mut sig)?;
    if n >= 8 && &sig == RAR5_SIG {
        parse_rar5_blocks(reader)
    } else if n >= 7 && &sig[..7] == RAR4_SIG {
        reader.seek(SeekFrom::Start(7))?;
        parse_rar4_blocks(reader)
    } else {
        Err(ArchiveError::CorruptArchive("invalid RAR4/RAR5 signature".into()))
    }
}

fn parse_rar5_blocks<R: Read + Seek>(reader: &mut R) -> ArchiveResult<ParsedRar> {
    let mut out = ParsedRar::default();
    loop {
        let mut crc_buf = [0u8; 4];
        match reader.read_exact(&mut crc_buf) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(ArchiveError::Io(e)),
        }
        let header_size_u64 = read_vint_reader(reader)?;
        if header_size_u64 == 0 || header_size_u64 > 16 * 1024 * 1024 {
            return Err(ArchiveError::CorruptArchive("invalid RAR5 header size".into()));
        }
        let header_size = usize::try_from(header_size_u64)
            .map_err(|_| ArchiveError::CorruptArchive("RAR5 header size overflow".into()))?;
        let mut hdr = vec![0u8; header_size];
        reader.read_exact(&mut hdr)?;
        let data_offset = reader.stream_position()?;

        let mut cur = 0usize;
        let htype = read_vint(&hdr, &mut cur)?;
        let hflags = read_vint(&hdr, &mut cur)?;
        let extra_size = if (hflags & 1) != 0 { read_vint(&hdr, &mut cur)? } else { 0 };
        let data_size = if (hflags & 2) != 0 { read_vint(&hdr, &mut cur)? } else { 0 };

        match htype {
            1 => {
                let aflags = read_vint(&hdr, &mut cur)?;
                out.is_multi_volume |= (aflags & 1) != 0;
                out.is_solid |= (aflags & 4) != 0;
            }
            4 => {
                out.has_encrypted_headers = true;
                break;
            }
            2 => {
                if let Some(loc) =
                    parse_rar5_file(&hdr, cur, extra_size, data_offset, data_size, out.locations.len())?
                {
                    out.locations.push(loc);
                }
            }
            5 => break,
            _ => {}
        }
        if data_size > 0 {
            let next_offset = data_offset
                .checked_add(data_size)
                .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 data offset overflow".into()))?;
            reader.seek(SeekFrom::Start(next_offset))?;
        }
    }
    Ok(out)
}

fn parse_rar5_file(
    hdr: &[u8],
    mut cur: usize,
    extra_size: u64,
    data_offset: u64,
    data_size: u64,
    index: usize,
) -> ArchiveResult<Option<RarLoc>> {
    let fflags = read_vint(hdr, &mut cur)?;
    let unpacked_size = read_vint(hdr, &mut cur)?;
    let _attrs = read_vint(hdr, &mut cur)?;
    let mtime = if (fflags & 2) != 0 { i64::from(read_u32_le(hdr, &mut cur)?) } else { 0 };
    let crc32 = if (fflags & 4) != 0 { Some(read_u32_le(hdr, &mut cur)?) } else { None };
    let comp_info = read_vint(hdr, &mut cur)?;
    let _host_os = read_vint(hdr, &mut cur)?;
    let name_len_u64 = read_vint(hdr, &mut cur)?;
    let name_len = usize::try_from(name_len_u64)
        .map_err(|_| ArchiveError::CorruptArchive("RAR5 filename length overflow".into()))?;
    let name_end = cur
        .checked_add(name_len)
        .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 filename offset overflow".into()))?;
    if name_end > hdr.len() {
        return Err(ArchiveError::CorruptArchive("RAR5 filename out of bounds".into()));
    }
    let raw_name = hdr[cur..name_end].to_vec();
    cur = name_end;

    let extra_len = usize::try_from(extra_size)
        .map_err(|_| ArchiveError::CorruptArchive("RAR5 extra area length overflow".into()))?;
    let extra_end = cur
        .checked_add(extra_len)
        .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 extra area offset overflow".into()))?;
    if extra_end > hdr.len() {
        return Err(ArchiveError::CorruptArchive("RAR5 extra area out of bounds".into()));
    }
    let (is_encrypted, is_symlink) = rar5_parse_extra(&hdr[cur..extra_end])?;
    let method_id = (comp_info >> 7) & 7;
    let is_store = method_id == 0;
    let path = normalize_decoded_path(&String::from_utf8_lossy(&raw_name));
    if path.is_empty() {
        return Ok(None);
    }
    Ok(Some(RarLoc {
        entry: ArchiveEntry {
            index, path, raw_name_bytes: raw_name, name_is_utf8: true,
            is_dir: (fflags & 1) != 0, is_symlink, symlink_target: None,
            size_bytes: unpacked_size, compressed_bytes: Some(data_size),
            modified_unix_secs: mtime, is_encrypted, crc32,
            method: if is_store { "Store".into() } else { format!("RAR5-m{method_id}") },
        },
        data_offset, data_size, is_store,
    }))
}

fn rar5_parse_extra(extra: &[u8]) -> ArchiveResult<(bool, bool)> {
    let mut cur = 0usize;
    let mut is_encrypted = false;
    let mut is_symlink = false;
    while cur < extra.len() {
        let rec_size_u64 = read_vint(extra, &mut cur)?;
        let rec_size = usize::try_from(rec_size_u64)
            .map_err(|_| ArchiveError::CorruptArchive("RAR5 extra record size overflow".into()))?;
        let end = cur
            .checked_add(rec_size)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 extra record offset overflow".into()))?;
        if end > extra.len() {
            return Err(ArchiveError::CorruptArchive("RAR5 extra record out of bounds".into()));
        }
        let mut inner = cur;
        if inner < end {
            let rec_type = read_vint(&extra[..end], &mut inner)?;
            if rec_type == 1 {
                is_encrypted = true;
            } else if rec_type == 5 {
                is_symlink = true;
            }
        }
        cur = end;
    }
    Ok((is_encrypted, is_symlink))
}

fn parse_rar4_blocks<R: Read + Seek>(reader: &mut R) -> ArchiveResult<ParsedRar> {
    let mut out = ParsedRar::default();
    loop {
        let start = reader.stream_position()?;
        let mut base = [0u8; 7];
        match reader.read_exact(&mut base) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(ArchiveError::Io(e)),
        }
        let (htype, hflags, hsize) = (base[2], u16::from_le_bytes([base[3], base[4]]), u16::from_le_bytes([base[5], base[6]]) as usize);
        let Some(body_len) = hsize.checked_sub(7) else {
            return Err(ArchiveError::CorruptArchive("invalid RAR4 header size".into()));
        };
        let mut body = vec![0u8; body_len];
        reader.read_exact(&mut body)?;
        let mut add_size = 0u64;
        let data_offset = start
            .checked_add(hsize as u64)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR4 data offset overflow".into()))?;

        match htype {
            0x73 => {
                out.is_multi_volume |= (hflags & 1) != 0;
                out.is_solid |= (hflags & 8) != 0;
                out.has_encrypted_headers |= (hflags & 0x80) != 0;
                if out.has_encrypted_headers { break; }
            }
            0x74 if body.len() >= 25 => {
                let (loc, pack_size) = parse_rar4_file(&body, hflags, data_offset, out.locations.len())?;
                add_size = pack_size;
                if let Some(l) = loc { out.locations.push(l); }
            }
            0x7B => break,
            _ if (hflags & 0x8000) != 0 && body.len() >= 4 => {
                add_size = u64::from(u32::from_le_bytes([body[0], body[1], body[2], body[3]]));
            }
            _ => {}
        }
        let next_pos = data_offset
            .checked_add(add_size)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR4 block offset overflow".into()))?;
        reader.seek(SeekFrom::Start(next_pos))?;
    }
    Ok(out)
}

fn parse_rar4_file(body: &[u8], hflags: u16, data_offset: u64, index: usize) -> ArchiveResult<(Option<RarLoc>, u64)> {
    let pack_low = u64::from(u32::from_le_bytes([body[0], body[1], body[2], body[3]]));
    let unp_low = u64::from(u32::from_le_bytes([body[4], body[5], body[6], body[7]]));
    let crc32 = u32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    let ftime = u32::from_le_bytes([body[13], body[14], body[15], body[16]]);
    let method_byte = body[18];
    let name_size = u16::from_le_bytes([body[19], body[20]]) as usize;
    let mut off = 25usize;
    let (pack_size, unp_size) = if (hflags & 0x0100) != 0 {
        let high_end = off
            .checked_add(8)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR4 high-size offset overflow".into()))?;
        if body.len() >= high_end {
            let hp = u64::from(u32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]]));
            let hu = u64::from(u32::from_le_bytes([body[off + 4], body[off + 5], body[off + 6], body[off + 7]]));
            off = high_end;
            (pack_low | (hp << 32), unp_low | (hu << 32))
        } else {
            (pack_low, unp_low)
        }
    } else {
        (pack_low, unp_low)
    };
    let name_end = off
        .checked_add(name_size)
        .ok_or_else(|| ArchiveError::CorruptArchive("RAR4 filename offset overflow".into()))?
        .min(body.len());
    if off > name_end {
        return Err(ArchiveError::CorruptArchive("RAR4 filename out of bounds".into()));
    }
    let raw_name = body[off..name_end].to_vec();
    let path = normalize_decoded_path(&String::from_utf8_lossy(&raw_name));
    let is_store = method_byte == 0x30;
    let loc = (!path.is_empty()).then(|| RarLoc {
        entry: ArchiveEntry {
            index, path, raw_name_bytes: raw_name, name_is_utf8: false,
            is_dir: (hflags & 0x00E0) == 0x00E0, is_symlink: false, symlink_target: None,
            size_bytes: unp_size, compressed_bytes: Some(pack_size),
            modified_unix_secs: dos_datetime_to_unix((ftime >> 16) as u16, (ftime & 0xFFFF) as u16),
            is_encrypted: (hflags & 4) != 0, crc32: Some(crc32),
            method: if is_store { "Store".into() } else { format!("RAR4-0x{method_byte:02X}") },
        },
        data_offset, data_size: pack_size, is_store,
    });
    Ok((loc, pack_size))
}

fn read_vint_reader<R: Read>(reader: &mut R) -> ArchiveResult<u64> {
    let (mut val, mut shift, mut byte) = (0u64, 0u32, [0u8; 1]);
    for idx in 0..10 {
        reader.read_exact(&mut byte)?;
        let b = byte[0];
        if idx == 9 && (b & 0xFE) != 0 {
            return Err(ArchiveError::CorruptArchive("RAR5 vint u64 overflow".into()));
        }
        let part = u64::from(b & 0x7F)
            .checked_shl(shift)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 vint shift overflow".into()))?;
        val |= part;
        if (b & 0x80) == 0 {
            return Ok(val);
        }
        shift = shift
            .checked_add(7)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 vint shift overflow".into()))?;
    }
    Err(ArchiveError::CorruptArchive("RAR5 vint overflow".into()))
}

fn read_vint(buf: &[u8], cur: &mut usize) -> ArchiveResult<u64> {
    let (mut val, mut shift) = (0u64, 0u32);
    for idx in 0..10 {
        let b = *buf.get(*cur).ok_or_else(|| ArchiveError::CorruptArchive("truncated RAR5 vint".into()))?;
        *cur = cur
            .checked_add(1)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 vint cursor overflow".into()))?;
        if idx == 9 && (b & 0xFE) != 0 {
            return Err(ArchiveError::CorruptArchive("RAR5 vint u64 overflow".into()));
        }
        let part = u64::from(b & 0x7F)
            .checked_shl(shift)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 vint shift overflow".into()))?;
        val |= part;
        if (b & 0x80) == 0 {
            return Ok(val);
        }
        shift = shift
            .checked_add(7)
            .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 vint shift overflow".into()))?;
    }
    Err(ArchiveError::CorruptArchive("RAR5 vint overflow".into()))
}

fn read_u32_le(buf: &[u8], cur: &mut usize) -> ArchiveResult<u32> {
    let end = cur
        .checked_add(4)
        .ok_or_else(|| ArchiveError::CorruptArchive("RAR5 u32 offset overflow".into()))?;
    if end > buf.len() {
        return Err(ArchiveError::CorruptArchive("truncated RAR5 u32".into()));
    }
    let val = u32::from_le_bytes([buf[*cur], buf[*cur + 1], buf[*cur + 2], buf[*cur + 3]]);
    *cur = end;
    Ok(val)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn encode_vint_u64(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    #[test]
    fn parse_rar5_file_rejects_overflowing_name_len_and_extra_size() {
        // 1. Huge name_len (u64::MAX) that would wrap cur + name_len without checked_add.
        let mut hdr = Vec::new();
        encode_vint_u64(0, &mut hdr); // fflags
        encode_vint_u64(0, &mut hdr); // unpacked_size
        encode_vint_u64(0, &mut hdr); // attrs
        encode_vint_u64(0, &mut hdr); // comp_info
        encode_vint_u64(0, &mut hdr); // host_os
        encode_vint_u64(u64::MAX, &mut hdr); // malformed huge name_len
        let err = parse_rar5_file(&hdr, 0, 0, 64, 0, 0)
            .err()
            .expect("u64::MAX name_len must return Err");
        assert!(matches!(err, ArchiveError::CorruptArchive(_)));

        // 2. Valid filename, but extra_size = u64::MAX that would wrap cur + extra_size.
        let mut hdr2 = Vec::new();
        encode_vint_u64(0, &mut hdr2); // fflags
        encode_vint_u64(4, &mut hdr2); // unpacked_size
        encode_vint_u64(0, &mut hdr2); // attrs
        encode_vint_u64(0, &mut hdr2); // comp_info
        encode_vint_u64(0, &mut hdr2); // host_os
        encode_vint_u64(5, &mut hdr2); // name_len = 5
        hdr2.extend_from_slice(b"a.txt");
        let err2 = parse_rar5_file(&hdr2, 0, u64::MAX, 64, 0, 0)
            .err()
            .expect("u64::MAX extra_size must return Err");
        assert!(matches!(err2, ArchiveError::CorruptArchive(_)));

        // 3. 10th vint byte overflowing bit 63 (0x7F at shift 63) must return Err.
        let mut cur = 0usize;
        let bad_vint = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7F];
        assert!(matches!(
            read_vint(&bad_vint, &mut cur),
            Err(ArchiveError::CorruptArchive(_))
        ));
        let mut rdr = Cursor::new(bad_vint);
        assert!(matches!(
            read_vint_reader(&mut rdr),
            Err(ArchiveError::CorruptArchive(_))
        ));
    }
}

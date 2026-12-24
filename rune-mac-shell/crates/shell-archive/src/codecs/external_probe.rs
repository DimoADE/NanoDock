//! Optional isolated external `7z.exe` probe and bridge for edge-case/compressed RAR archives.

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

use crate::codecs::dispatch::{compute_stats, should_extract_entry, write_stream_checked};
use crate::detect::{detect_archive_format, strip_archive_stem};
use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveIndex, ArchiveResult, Codepage,
    ConflictPolicy, ExternalCodecStatus, ExtractMode, ExtractOptions, ExtractSummary,
    SecurityAlert, TaskKind, TestIssue, TestReport,
};
use crate::ops::queue::{CancelToken, PauseFlag, ProgressReporter};
use crate::security::{
    StreamBombGuard, check_zip_bomb, resolve_safe_extract_path, sanitize_archive_rel_path,
};
use crate::smart_extract::{ConflictResolution, resolve_conflict_path};
use crate::volumes::MultiVolumeReader;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Fast, non-intrusive detection of common third-party archive managers installed on this machine
/// (pure filesystem path checks; spawns zero child processes).
#[must_use]
pub fn detect_installed_archive_tools() -> Vec<String> {
    let mut found = Vec::new();
    #[cfg(windows)]
    {
        let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let program_files = [
            PathBuf::from(r"C:\Program Files"),
            PathBuf::from(r"C:\Program Files (x86)"),
        ];
        let specs: &[(&str, &[&str])] = &[
            ("7-Zip", &[r"7-Zip\7zFM.exe", r"7-Zip\7z.exe"]),
            ("WinRAR", &[r"WinRAR\WinRAR.exe", r"WinRAR\Rar.exe"]),
            ("Bandizip", &[r"Bandizip\Bandizip.exe"]),
            ("PeaZip", &[r"PeaZip\peazip.exe"]),
        ];
        for (name, rels) in specs {
            let hit = program_files.iter().any(|root| {
                rels.iter().any(|rel| root.join(rel).is_file())
            }) || local.as_ref().is_some_and(|loc| {
                rels.iter().any(|rel| loc.join("Programs").join(rel).is_file())
            });
            if hit {
                found.push((*name).to_owned());
            }
        }
        if let Some(ref loc) = local
            && loc.join(r"Microsoft\WindowsApps\NanaZip.exe").is_file()
        {
            found.push("NanaZip".to_owned());
        }
    }
    found
}

/// Probes for an external `7z` binary (user override, standard Windows install paths, then `PATH`).
#[must_use]
pub fn probe_external_7z(override_path: Option<&Path>) -> ExternalCodecStatus {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = override_path {
        candidates.push(p.to_path_buf());
    }
    #[cfg(windows)]
    {
        candidates.push(PathBuf::from(r"C:\Program Files\7-Zip\7z.exe"));
        candidates.push(PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe"));
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join(r"Programs\7-Zip\7z.exe"));
        }
    }
    if let Some(path_var) = env::var_os("PATH") {
        let exe_name = if cfg!(windows) { "7z.exe" } else { "7z" };
        for dir in env::split_paths(&path_var) {
            candidates.push(dir.join(exe_name));
        }
    }

    for candidate in candidates {
        if candidate.is_file() {
            let version_hint = probe_version_line(&candidate);
            return ExternalCodecStatus {
                detected_path: Some(candidate),
                version_hint,
                available: true,
            };
        }
    }
    ExternalCodecStatus::default()
}

/// Lists archive entries using an external `7z` executable (`7z l -slt -ba`).
pub fn list_with_external_7z(
    exe: &Path,
    archive_path: &Path,
    password: Option<&str>,
) -> ArchiveResult<Vec<ArchiveEntry>> {
    let mut cmd = build_isolated_command(exe);
    cmd.arg("l").arg("-slt").arg("-ba").arg("-sccUTF-8");
    push_password_arg(&mut cmd, password);
    cmd.arg("--").arg(archive_path);

    let had_password = password.is_some_and(|pw| !pw.is_empty());
    let output = run_checked_command(cmd, "list", had_password)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_7z_slt_output(&stdout))
}

/// Validates external `7z -slt` entries before spawning extraction: blocks Zip Slip paths
/// and rejects any symbolic link or hard link entries.
pub fn validate_external_7z_entries(
    archive_path: &Path,
    entries: &[ArchiveEntry],
) -> ArchiveResult<()> {
    let mut first_link_path: Option<&str> = None;
    let mut link_count = 0usize;
    for entry in entries {
        sanitize_archive_rel_path(&entry.path)?;
        if entry.is_symlink {
            if first_link_path.is_none() {
                first_link_path = Some(entry.path.as_str());
            }
            link_count += 1;
        }
    }
    if link_count > 0 {
        let sample = first_link_path.unwrap_or("<unknown>");
        return Err(ArchiveError::SecurityBlocked(Box::new(SecurityAlert {
            archive_path: archive_path.to_path_buf(),
            compressed_bytes: 0,
            estimated_uncompressed_bytes: 0,
            expansion_ratio: 0.0,
            available_disk_bytes: None,
            unsafe_path_count: 0,
            symlink_escape_count: link_count,
            reason: format!(
                "external 7z rejected {link_count} symlink/hardlink entry(s), e.g. `{sample}`"
            ),
        })));
    }
    Ok(())
}

/// Inspects every path component of `staged_path` beneath `staging_root` with `symlink_metadata`
/// (and OS reparse-point / hard-link checks) to reject any symlink, junction, or hard link before
/// promoting staged files into the user's target directory.
pub fn verify_staged_entry_not_link(
    archive_path: &Path,
    staging_root: &Path,
    staged_path: &Path,
) -> ArchiveResult<Option<fs::Metadata>> {
    let rel = staged_path.strip_prefix(staging_root).map_err(|_| {
        ArchiveError::ZipSlipBlocked(format!(
            "staged path escapes staging root: {}",
            staged_path.display()
        ))
    })?;

    let mut cur = staging_root.to_path_buf();
    let mut last_meta = None;
    for comp in rel.components() {
        cur.push(comp);
        let meta = match fs::symlink_metadata(&cur) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(ArchiveError::Io(e)),
        };
        if meta.file_type().is_symlink() {
            return Err(staged_link_blocked_err(archive_path, &cur, "symbolic link"));
        }
        check_os_reparse_or_hardlink(archive_path, &cur, &meta)?;
        last_meta = Some(meta);
    }
    Ok(last_meta)
}

/// Extracts an archive into `dest_dir` via isolated external `7z` using the full staged security
/// pipeline (path validation, symlink/hardlink rejection, Zip Bomb quota, and MOTW propagation).
pub fn extract_with_external_7z(
    exe: &Path,
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
) -> ArchiveResult<ExtractSummary> {
    let options = ExtractOptions {
        mode: ExtractMode::Here,
        dest_parent: dest_dir.to_path_buf(),
        conflict_policy: ConflictPolicy::OverwriteAll,
        codepage: Codepage::Auto,
        password: password.map(str::to_string),
        selected_entries: None,
        strip_prefix: None,
        ignore_os_junk: false,
        zip_bomb_guard: true,
        inherit_motw_zone: true,
        external_7z_path: Some(exe.to_path_buf()),
    };
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut progress = ProgressReporter::noop(TaskKind::Extract);
    extract_with_external_7z_checked(
        exe,
        archive_path,
        dest_dir,
        &options,
        &cancel,
        &pause,
        &mut progress,
    )
}

/// Safely extracts an archive via external `7z.exe` into an isolated staging folder first, then
/// applies NanoArchive's entry filtering, `strip_prefix`, Zip Slip path validation, symlink and
/// hard-link rejection, Zip Bomb quotas, conflict resolution, MOTW zone propagation, and
/// cancel/pause hooks when moving into `target_dir`.
pub fn extract_with_external_7z_checked(
    exe: &Path,
    archive_path: &Path,
    target_dir: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    let entries = list_with_external_7z(exe, archive_path, options.password.as_deref())?;
    validate_external_7z_entries(archive_path, &entries)?;
    let archive_file_bytes = query_archive_total_bytes(archive_path);
    if options.zip_bomb_guard {
        let stats = compute_stats(&entries, archive_file_bytes, false, false, 1);
        let precheck_index = ArchiveIndex {
            archive_path: archive_path.to_path_buf(),
            format: detect_archive_format(archive_path).unwrap_or(ArchiveFormat::SevenZ),
            detected_codepage: Codepage::Utf8,
            active_codepage: Codepage::Utf8,
            comment: None,
            volume_paths: Vec::new(),
            stats,
            entries: entries.clone(),
        };
        check_zip_bomb(&precheck_index, target_dir)
            .map_err(|a| ArchiveError::SecurityBlocked(Box::new(a)))?;
    }

    let staging_dir = make_external_staging_dir(target_dir, archive_path);
    fs::create_dir_all(&staging_dir)?;

    let res = run_external_7z_staged_copy(
        exe,
        archive_path,
        archive_file_bytes,
        &staging_dir,
        target_dir,
        &entries,
        options,
        cancel,
        pause,
        progress,
    );
    let _ = fs::remove_dir_all(&staging_dir);
    res
}

#[allow(clippy::too_many_arguments)]
fn run_external_7z_staged_copy(
    exe: &Path,
    archive_path: &Path,
    archive_file_bytes: u64,
    staging_dir: &Path,
    target_dir: &Path,
    entries: &[ArchiveEntry],
    options: &ExtractOptions,
    cancel: &CancelToken,
    pause: &PauseFlag,
    progress: &mut ProgressReporter,
) -> ArchiveResult<ExtractSummary> {
    pause.wait_or_cancel(cancel)?;
    let mut cmd = build_isolated_command(exe);
    cmd.arg("x").arg("-y").arg("-bb0");
    push_password_arg(&mut cmd, options.password.as_deref());
    let mut out_arg = std::ffi::OsString::from("-o");
    out_arg.push(staging_dir.as_os_str());
    cmd.arg(out_arg).arg("--").arg(archive_path);

    let had_password = options.password.as_deref().is_some_and(|pw| !pw.is_empty());
    let _ = run_checked_command(cmd, "extract", had_password)?;

    fs::create_dir_all(target_dir)?;
    let total_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    progress.set_totals(entries.len(), total_bytes);
    let mut summary = ExtractSummary {
        output_dir: target_dir.to_path_buf(),
        ..ExtractSummary::default()
    };
    let mut buf = vec![0u8; 64 * 1024];
    let mut bomb_guard = options
        .zip_bomb_guard
        .then(|| StreamBombGuard::with_default_policy(archive_path, archive_file_bytes, target_dir));

    for entry in entries {
        pause.wait_or_cancel(cancel)?;
        if entry.is_symlink {
            return Err(staged_link_blocked_err(
                archive_path,
                Path::new(&entry.path),
                "symlink/hardlink archive entry",
            ));
        }
        let Some(rel_str) = should_extract_entry(&entry.path, options) else {
            continue;
        };
        let target = resolve_safe_extract_path(target_dir, &rel_str)?;
        let staged = resolve_safe_extract_path(staging_dir, &entry.path)?;
        let Some(staged_meta) = verify_staged_entry_not_link(archive_path, staging_dir, &staged)?
        else {
            continue;
        };
        if entry.is_dir {
            if staged_meta.file_type().is_dir() {
                fs::create_dir_all(&target)?;
                summary.extracted_dirs += 1;
            }
            progress.advance_item(&rel_str);
            continue;
        }
        if !staged_meta.file_type().is_file() {
            continue;
        }
        let write_path =
            match resolve_conflict_path(&target, options.conflict_policy, entry.modified_unix_secs) {
                ConflictResolution::Write(p) => p,
                ConflictResolution::Skip | ConflictResolution::AskUser => {
                    summary.skipped_conflicts += 1;
                    progress.advance_item(&rel_str);
                    continue;
                }
            };
        let mut src = File::open(&staged)?;
        let _ = write_stream_checked(
            archive_path,
            &write_path,
            &mut src,
            &mut buf,
            options.inherit_motw_zone,
            bomb_guard.as_mut(),
            None,
            cancel,
            pause,
            progress,
            &mut summary,
        )?;
        progress.advance_item(&rel_str);
    }
    Ok(summary)
}

fn query_archive_total_bytes(archive_path: &Path) -> u64 {
    MultiVolumeReader::open_discovered(archive_path)
        .map(|(r, _)| r.total_len())
        .unwrap_or_else(|_| fs::metadata(archive_path).map_or(0, |m| m.len()))
}

fn staged_link_blocked_err(archive_path: &Path, path: &Path, kind: &str) -> ArchiveError {
    ArchiveError::SecurityBlocked(Box::new(SecurityAlert {
        archive_path: archive_path.to_path_buf(),
        compressed_bytes: 0,
        estimated_uncompressed_bytes: 0,
        expansion_ratio: 0.0,
        available_disk_bytes: None,
        unsafe_path_count: 0,
        symlink_escape_count: 1,
        reason: format!("blocked {kind} during staged extraction: {}", path.display()),
    }))
}

#[cfg(windows)]
fn check_os_reparse_or_hardlink(
    archive_path: &Path,
    path: &Path,
    meta: &fs::Metadata,
) -> ArchiveResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, OPEN_EXISTING,
    };
    use windows::core::PCWSTR;

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Handle was opened by `CreateFileW` and is owned exclusively by this guard.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return Err(staged_link_blocked_err(
            archive_path,
            path,
            "reparse point / junction",
        ));
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path; flags open without following reparse points.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(|e| ArchiveError::Other(format!("CreateFileW failed for {}: {e}", path.display())))?;
    let owned = OwnedHandle(handle);

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `owned.0` is a valid open file handle and `info` is a valid out pointer.
    unsafe { GetFileInformationByHandle(owned.0, &mut info) }.map_err(|e| {
        ArchiveError::Other(format!(
            "GetFileInformationByHandle failed for {}: {e}",
            path.display()
        ))
    })?;

    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return Err(staged_link_blocked_err(
            archive_path,
            path,
            "reparse point / symlink",
        ));
    }
    if !meta.file_type().is_dir() && info.nNumberOfLinks > 1 {
        return Err(staged_link_blocked_err(archive_path, path, "hard link"));
    }
    Ok(())
}

#[cfg(unix)]
fn check_os_reparse_or_hardlink(
    archive_path: &Path,
    path: &Path,
    meta: &fs::Metadata,
) -> ArchiveResult<()> {
    use std::os::unix::fs::MetadataExt;
    if !meta.file_type().is_dir() && meta.nlink() > 1 {
        return Err(staged_link_blocked_err(archive_path, path, "hard link"));
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
fn check_os_reparse_or_hardlink(
    _archive_path: &Path,
    _path: &Path,
    _meta: &fs::Metadata,
) -> ArchiveResult<()> {
    Ok(())
}

fn make_external_staging_dir(target_dir: &Path, archive_path: &Path) -> PathBuf {
    let parent = target_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(env::temp_dir, Path::to_path_buf);
    parent.join(format!(
        ".nanoarchive-ext7z-{}-{}-{}",
        std::process::id(),
        strip_archive_stem(archive_path),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ))
}

/// Tests archive integrity using external `7z t`.
pub fn test_with_external_7z(
    exe: &Path,
    archive_path: &Path,
    password: Option<&str>,
) -> ArchiveResult<TestReport> {
    let start = Instant::now();
    let entries = list_with_external_7z(exe, archive_path, password)?;

    let mut cmd = build_isolated_command(exe);
    cmd.arg("t").arg("-y");
    push_password_arg(&mut cmd, password);
    cmd.arg("--").arg(archive_path);

    let output = cmd.output()?;
    let mut issues = Vec::new();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let reason = if !stderr.is_empty() { stderr } else { stdout };
        if is_wrong_password_output(&reason) {
            return Err(if password.is_some_and(|pw| !pw.is_empty()) {
                ArchiveError::WrongPassword
            } else {
                ArchiveError::PasswordRequired
            });
        }
        issues.push(TestIssue {
            entry_path: archive_path.to_string_lossy().into_owned(),
            reason,
        });
    }

    let tested_files = entries.iter().filter(|e| !e.is_dir).count();
    let total_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    let blocked_symlinks = entries.iter().filter(|e| e.is_symlink).count();
    Ok(TestReport {
        archive_path: archive_path.to_path_buf(),
        format: detect_archive_format(archive_path),
        total_entries: entries.len(),
        tested_files,
        total_bytes_verified: total_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
        blocked_unsafe_paths: 0,
        blocked_symlinks,
        issues,
    })
}

fn build_isolated_command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn push_password_arg(cmd: &mut Command, password: Option<&str>) {
    match password {
        Some(pw) if !pw.is_empty() => {
            cmd.arg(format!("-p{pw}"));
        }
        _ => {
            cmd.arg("-p");
        }
    }
}

fn probe_version_line(exe: &Path) -> Option<String> {
    let mut cmd = build_isolated_command(exe);
    cmd.arg("i");
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

fn run_checked_command(mut cmd: Command, verb: &str, had_password: bool) -> ArchiveResult<Output> {
    let output = cmd.output()?;
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stderr}\n{stdout}");
    if is_wrong_password_output(&combined) {
        return Err(if had_password {
            ArchiveError::WrongPassword
        } else {
            ArchiveError::PasswordRequired
        });
    }
    Err(ArchiveError::Other(format!(
        "external 7z {verb} failed: {}",
        combined.trim()
    )))
}

fn is_wrong_password_output(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("wrong password")
        || lower.contains("can not open encrypted archive")
        || lower.contains("enter password")
}

#[derive(Default)]
struct SltEntryBuilder {
    cur_path: Option<String>,
    is_dir: bool,
    is_symlink: bool,
    symlink_target: Option<String>,
    size_bytes: u64,
    packed_bytes: Option<u64>,
    encrypted: bool,
    crc32: Option<u32>,
    method: String,
}

impl SltEntryBuilder {
    fn flush(&mut self, entries: &mut Vec<ArchiveEntry>) {
        if let Some(p) = self.cur_path.take() {
            let norm = p.replace('\\', "/").trim_matches('/').to_string();
            if !norm.is_empty() {
                let idx = entries.len();
                entries.push(ArchiveEntry {
                    index: idx,
                    path: norm,
                    raw_name_bytes: Vec::new(),
                    name_is_utf8: true,
                    is_dir: self.is_dir,
                    is_symlink: self.is_symlink,
                    symlink_target: self.symlink_target.take(),
                    size_bytes: self.size_bytes,
                    compressed_bytes: self.packed_bytes,
                    modified_unix_secs: 0,
                    is_encrypted: self.encrypted,
                    crc32: self.crc32,
                    method: std::mem::take(&mut self.method),
                });
            }
        }
        *self = Self::default();
    }
}

/// Parses `7z l -slt -ba` technical listing output into [`ArchiveEntry`] records, including
/// symbolic link and hard link metadata (`Symbolic Link`, `Hard Link`, `Attributes`, `Mode`).
#[must_use]
pub fn parse_7z_slt_output(stdout: &str) -> Vec<ArchiveEntry> {
    let mut entries = Vec::new();
    let mut builder = SltEntryBuilder::default();

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            builder.flush(&mut entries);
            continue;
        }
        if let Some((raw_k, raw_v)) = line.split_once('=') {
            let key = raw_k.trim();
            let val = raw_v.trim();
            match key {
                "Path" => builder.cur_path = Some(val.to_string()),
                "Folder" => builder.is_dir = val == "+",
                "Size" => builder.size_bytes = val.parse().unwrap_or(0),
                "Packed Size" => builder.packed_bytes = val.parse().ok(),
                "Encrypted" => builder.encrypted = val == "+",
                "CRC" => builder.crc32 = u32::from_str_radix(val, 16).ok(),
                "Method" => builder.method = val.to_string(),
                "Symbolic Link" if !val.is_empty() => {
                    builder.is_symlink = true;
                    builder.symlink_target = Some(val.to_string());
                }
                "Hard Link" if !val.is_empty() => {
                    builder.is_symlink = true;
                    if builder.symlink_target.is_none() {
                        builder.symlink_target = Some(val.to_string());
                    }
                }
                "Attributes" if attributes_indicate_symlink(val) => {
                    builder.is_symlink = true;
                }
                "Mode" if mode_indicates_symlink(val) => {
                    builder.is_symlink = true;
                }
                _ => {}
            }
        }
    }
    builder.flush(&mut entries);
    entries
}

fn attributes_indicate_symlink(val: &str) -> bool {
    val.split_whitespace().any(|token| {
        mode_indicates_symlink(token)
            || token
                .split('_')
                .filter(|part| !part.is_empty())
                .any(|part| mode_indicates_symlink(part) || is_windows_reparse_attr_flags(part))
    })
}

fn is_windows_reparse_attr_flags(token: &str) -> bool {
    !token.is_empty()
        && token.contains('L')
        && token.bytes().all(|b| {
            matches!(
                b,
                b'D' | b'R'
                    | b'H'
                    | b'S'
                    | b'A'
                    | b'I'
                    | b'N'
                    | b'T'
                    | b'P'
                    | b'L'
                    | b'C'
                    | b'O'
                    | b'E'
                    | b'.'
            )
        })
}

fn mode_indicates_symlink(val: &str) -> bool {
    val.split_whitespace().any(|token| {
        is_posix_symlink_perms(token)
            || is_octal_symlink_mode(token)
            || is_hex_symlink_mode(token)
    })
}

fn is_posix_symlink_perms(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() == 10
        && matches!(bytes[0], b'l' | b'L')
        && bytes[1..].iter().all(|b| {
            matches!(
                b,
                b'r' | b'w' | b'x' | b'-' | b's' | b'S' | b't' | b'T'
            )
        })
}

fn is_octal_symlink_mode(token: &str) -> bool {
    (6..=7).contains(&token.len())
        && token.bytes().all(|b| (b'0'..=b'7').contains(&b))
        && u32::from_str_radix(token, 8)
            .is_ok_and(|mode| (mode & 0o170_000) == 0o120_000)
}

fn is_hex_symlink_mode(token: &str) -> bool {
    token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .is_some_and(|mode| (mode & 0xF000) == 0xA000)
}

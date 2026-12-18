//! Optional isolated external `7z.exe` probe and bridge for edge-case/compressed RAR archives.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

use crate::model::{
    ArchiveEntry, ArchiveError, ArchiveFormat, ArchiveResult, ExternalCodecStatus, ExtractSummary,
    TestIssue, TestReport,
};
use crate::security::sanitize_archive_rel_path;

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

    let output = run_checked_command(cmd, "list")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_7z_slt_output(&stdout))
}

/// Extracts an archive into `dest_dir` via isolated external `7z` after validating entry paths.
pub fn extract_with_external_7z(
    exe: &Path,
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
) -> ArchiveResult<ExtractSummary> {
    let entries = list_with_external_7z(exe, archive_path, password)?;
    for entry in &entries {
        sanitize_archive_rel_path(&entry.path)?;
    }
    fs::create_dir_all(dest_dir)?;

    let mut cmd = build_isolated_command(exe);
    cmd.arg("x").arg("-y").arg("-bb0");
    push_password_arg(&mut cmd, password);
    let mut out_arg = std::ffi::OsString::from("-o");
    out_arg.push(dest_dir.as_os_str());
    cmd.arg(out_arg).arg("--").arg(archive_path);

    let _ = run_checked_command(cmd, "extract")?;

    let mut summary = ExtractSummary {
        output_dir: dest_dir.to_path_buf(),
        ..ExtractSummary::default()
    };
    for e in &entries {
        if e.is_dir {
            summary.extracted_dirs += 1;
        } else {
            summary.extracted_files += 1;
            summary.extracted_bytes = summary.extracted_bytes.saturating_add(e.size_bytes);
        }
    }
    Ok(summary)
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
            return Err(if password.is_some() {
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
    Ok(TestReport {
        archive_path: archive_path.to_path_buf(),
        format: Some(ArchiveFormat::Rar),
        total_entries: entries.len(),
        tested_files,
        total_bytes_verified: total_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
        blocked_unsafe_paths: 0,
        blocked_symlinks: 0,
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

fn run_checked_command(mut cmd: Command, verb: &str) -> ArchiveResult<Output> {
    let output = cmd.output()?;
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stderr}\n{stdout}");
    if is_wrong_password_output(&combined) {
        return Err(ArchiveError::WrongPassword);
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

fn parse_7z_slt_output(stdout: &str) -> Vec<ArchiveEntry> {
    let mut entries = Vec::new();
    let mut cur_path: Option<String> = None;
    let mut is_dir = false;
    let mut size_bytes = 0u64;
    let mut packed_bytes: Option<u64> = None;
    let mut encrypted = false;
    let mut crc32: Option<u32> = None;
    let mut method = String::new();

    let flush = |entries: &mut Vec<ArchiveEntry>,
                 cur_path: &mut Option<String>,
                 is_dir: &mut bool,
                 size_bytes: &mut u64,
                 packed_bytes: &mut Option<u64>,
                 encrypted: &mut bool,
                 crc32: &mut Option<u32>,
                 method: &mut String| {
        if let Some(p) = cur_path.take() {
            let norm = p.replace('\\', "/").trim_matches('/').to_string();
            if !norm.is_empty() {
                let idx = entries.len();
                entries.push(ArchiveEntry {
                    index: idx,
                    path: norm,
                    raw_name_bytes: Vec::new(),
                    name_is_utf8: true,
                    is_dir: *is_dir,
                    is_symlink: false,
                    symlink_target: None,
                    size_bytes: *size_bytes,
                    compressed_bytes: *packed_bytes,
                    modified_unix_secs: 0,
                    is_encrypted: *encrypted,
                    crc32: *crc32,
                    method: std::mem::take(method),
                });
            }
        }
        *is_dir = false;
        *size_bytes = 0;
        *packed_bytes = None;
        *encrypted = false;
        *crc32 = None;
        method.clear();
    };

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            flush(
                &mut entries,
                &mut cur_path,
                &mut is_dir,
                &mut size_bytes,
                &mut packed_bytes,
                &mut encrypted,
                &mut crc32,
                &mut method,
            );
            continue;
        }
        if let Some((k, v)) = line.split_once(" = ") {
            match k {
                "Path" => cur_path = Some(v.to_string()),
                "Folder" => is_dir = v == "+",
                "Size" => size_bytes = v.parse().unwrap_or(0),
                "Packed Size" => packed_bytes = v.parse().ok(),
                "Encrypted" => encrypted = v == "+",
                "CRC" => crc32 = u32::from_str_radix(v, 16).ok(),
                "Method" => method = v.to_string(),
                _ => {}
            }
        }
    }
    flush(
        &mut entries,
        &mut cur_path,
        &mut is_dir,
        &mut size_bytes,
        &mut packed_bytes,
        &mut encrypted,
        &mut crc32,
        &mut method,
    );
    entries
}

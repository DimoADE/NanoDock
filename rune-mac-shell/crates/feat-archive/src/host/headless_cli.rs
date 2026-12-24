//! Zero-GPU headless console CLI (`--archive-cli <list|test|extract|compress> ... [--json]`).

use std::path::{Path, PathBuf};

use serde::Serialize;
use shell_archive::codecs::open_archive;
use shell_archive::encoding::redecode_index;
use shell_archive::ops::{
    CancelToken, PauseFlag, ProgressReporter, run_compress, run_extract, run_test,
};
use shell_archive::{
    Codepage, CompressFormat, CompressLevel, CompressSpec, ConflictPolicy, EncryptionSpec,
    ExtractMode, ExtractOptions, SplitPreset, TaskKind,
};

#[derive(Serialize)]
struct CliErrorOutput {
    ok: bool,
    error: String,
}

#[derive(Serialize)]
struct CliCompressOutput {
    ok: bool,
    output_path: PathBuf,
    volumes: Vec<PathBuf>,
    format: String,
    source_count: usize,
}

/// Runs the zero-GPU headless `--archive-cli` subcommand and returns process exit code (`0`/`1`).
pub fn run_headless_archive_cli(args: &[String]) -> i32 {
    let want_json = args.iter().any(|a| a == "--json");
    let Some((subcmd, rest)) = args.split_first() else {
        emit_cli_error(
            want_json,
            "missing subcommand (expected: list | test | extract | compress)",
        );
        return 1;
    };
    let result = match subcmd.as_str() {
        "list" => run_cli_list(rest, want_json),
        "test" => run_cli_test(rest, want_json),
        "extract" => run_cli_extract(rest, want_json),
        "compress" => run_cli_compress(rest, want_json),
        other => Err(format!(
            "unknown --archive-cli subcommand `{other}` (expected: list | test | extract | compress)"
        )),
    };
    match result {
        Ok(()) => 0,
        Err(msg) => {
            emit_cli_error(want_json, &msg);
            1
        }
    }
}

fn emit_cli_error(json: bool, msg: &str) {
    if json {
        let out = CliErrorOutput {
            ok: false,
            error: msg.to_owned(),
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&out)
                .unwrap_or_else(|_| format!(r#"{{"ok":false,"error":"{msg}"}}"#))
        );
    } else {
        eprintln!("[nanoarchive-cli] error: {msg}");
    }
}

fn parse_codepage_token(raw: &str) -> Codepage {
    match raw.trim().to_ascii_lowercase().as_str() {
        "utf8" | "utf-8" => Codepage::Utf8,
        "gbk" | "cp936" | "gb18030" => Codepage::Gbk,
        "big5" | "cp950" => Codepage::Big5,
        "shiftjis" | "shift-jis" | "sjis" | "cp932" => Codepage::ShiftJis,
        "euckr" | "euc-kr" | "cp949" => Codepage::EucKr,
        "win1252" | "windows-1252" | "cp1252" => Codepage::Windows1252,
        _ => Codepage::Auto,
    }
}

fn parse_compress_format_token(raw: &str, out_path: &Path) -> Result<CompressFormat, String> {
    if !raw.is_empty() {
        return match raw.trim().to_ascii_lowercase().as_str() {
            "zip" => Ok(CompressFormat::Zip),
            "7z" | "sevenz" => Ok(CompressFormat::SevenZ),
            "tar" => Ok(CompressFormat::Tar),
            "tar.gz" | "tgz" => Ok(CompressFormat::TarGz),
            "tar.xz" | "txz" => Ok(CompressFormat::TarXz),
            other => Err(format!(
                "unsupported format `{other}` (expected: zip | 7z | tar | tar.gz | tar.xz)"
            )),
        };
    }
    let lower = out_path.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".7z") {
        Ok(CompressFormat::SevenZ)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Ok(CompressFormat::TarXz)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Ok(CompressFormat::TarGz)
    } else if lower.ends_with(".tar") {
        Ok(CompressFormat::Tar)
    } else {
        Ok(CompressFormat::Zip)
    }
}

fn parse_split_token(raw: &str) -> Result<SplitPreset, String> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "" | "none" | "0" => Ok(SplitPreset::None),
        "10m" | "10mb" => Ok(SplitPreset::Email10Mb),
        "100m" | "100mb" => Ok(SplitPreset::Part100Mb),
        "700m" | "700mb" => Ok(SplitPreset::Cd700Mb),
        "4g" | "4gb" => Ok(SplitPreset::Fat32_4Gb),
        _ => {
            let bytes = lower
                .parse::<u64>()
                .map_err(|_| format!("invalid --split size `{raw}`"))?;
            Ok(SplitPreset::CustomBytes(bytes))
        }
    }
}

fn run_cli_list(args: &[String], want_json: bool) -> Result<(), String> {
    let mut archive: Option<PathBuf> = None;
    let mut password: Option<String> = None;
    let mut codepage = Codepage::Auto;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {}
            "--password" => {
                i += 1;
                password = args.get(i).cloned();
            }
            "--codepage" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    codepage = parse_codepage_token(v);
                }
            }
            other if !other.starts_with("--") && archive.is_none() => {
                archive = Some(PathBuf::from(other));
            }
            _ => {}
        }
        i += 1;
    }
    let path = archive.ok_or_else(|| "usage: --archive-cli list <archive> [--json]".to_owned())?;
    let mut index = open_archive(&path, password.as_deref(), "zh-CN").map_err(|e| e.to_string())?;
    if codepage != Codepage::Auto {
        redecode_index(&mut index, codepage);
    }
    if want_json {
        let json = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
        println!("{json}");
    } else {
        println!(
            "{} [{} · {} entries · {} bytes]",
            index.archive_path.display(),
            index.format.badge(),
            index.entries.len(),
            index.stats.total_uncompressed_bytes
        );
        for entry in &index.entries {
            let kind = if entry.is_dir { "D" } else { "F" };
            println!("  [{kind}] {:>10}  {}", entry.size_bytes, entry.path);
        }
    }
    Ok(())
}

fn run_cli_test(args: &[String], want_json: bool) -> Result<(), String> {
    let mut archive: Option<PathBuf> = None;
    let mut password: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {}
            "--password" => {
                i += 1;
                password = args.get(i).cloned();
            }
            other if !other.starts_with("--") && archive.is_none() => {
                archive = Some(PathBuf::from(other));
            }
            _ => {}
        }
        i += 1;
    }
    let path = archive.ok_or_else(|| "usage: --archive-cli test <archive> [--json]".to_owned())?;
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Test);
    let report = run_test(&path, password.as_deref(), None, &cancel, &pause, &mut reporter)
        .map_err(|e| e.to_string())?;
    if want_json {
        let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        println!("{json}");
    } else {
        println!(
            "{}: {} ({} files, {} bytes, {} ms, {} issues)",
            report.archive_path.display(),
            if report.is_ok() { "OK" } else { "FAILED" },
            report.tested_files,
            report.total_bytes_verified,
            report.elapsed_ms,
            report.issues.len()
        );
    }
    if report.is_ok() {
        Ok(())
    } else {
        Err(format!("{} integrity issue(s) detected", report.issues.len()))
    }
}

fn run_cli_extract(args: &[String], want_json: bool) -> Result<(), String> {
    let mut archive: Option<PathBuf> = None;
    let mut dest: Option<PathBuf> = None;
    let mut mode = ExtractMode::Smart;
    let mut policy = ConflictPolicy::AutoRename;
    let mut password: Option<String> = None;
    let mut codepage = Codepage::Auto;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {}
            "--smart" => mode = ExtractMode::Smart,
            "--here" => mode = ExtractMode::Here,
            "--folder" => mode = ExtractMode::Subfolder,
            "--overwrite" => policy = ConflictPolicy::OverwriteAll,
            "--skip" => policy = ConflictPolicy::SkipExisting,
            "--rename" => policy = ConflictPolicy::AutoRename,
            "--to" => {
                i += 1;
                dest = args.get(i).map(PathBuf::from);
            }
            "--password" => {
                i += 1;
                password = args.get(i).cloned();
            }
            "--codepage" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    codepage = parse_codepage_token(v);
                }
            }
            other if !other.starts_with("--") && archive.is_none() => {
                archive = Some(PathBuf::from(other));
            }
            _ => {}
        }
        i += 1;
    }
    let path = archive.ok_or_else(|| {
        "usage: --archive-cli extract <archive> [--to <dir>] [--smart|--here|--folder] [--password <pw>] [--json]".to_owned()
    })?;
    let dest_parent = dest.unwrap_or_else(|| {
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    });
    let options = ExtractOptions {
        mode,
        dest_parent,
        conflict_policy: policy,
        codepage,
        password,
        selected_entries: None,
        strip_prefix: None,
        ignore_os_junk: true,
        zip_bomb_guard: true,
        inherit_motw_zone: true,
        external_7z_path: None,
    };
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Extract);
    let summary = run_extract(&path, &options, &cancel, &pause, &mut reporter)
        .map_err(|e| e.to_string())?;
    if want_json {
        let json = serde_json::to_string_pretty(&summary).map_err(|e| e.to_string())?;
        println!("{json}");
    } else {
        println!(
            "Extracted {} files ({} bytes) to {}",
            summary.extracted_files,
            summary.extracted_bytes,
            summary.output_dir.display()
        );
    }
    Ok(())
}

fn run_cli_compress(args: &[String], want_json: bool) -> Result<(), String> {
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut format_token = String::new();
    let mut level = CompressLevel::Normal;
    let mut password: Option<String> = None;
    let mut encrypt_names = true;
    let mut split = SplitPreset::None;
    let mut exclude_os_junk = true;
    let mut exclude_dev = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {}
            "--encrypt-names" => encrypt_names = true,
            "--no-encrypt-names" => encrypt_names = false,
            "--exclude-junk" => exclude_os_junk = true,
            "--exclude-dev" => exclude_dev = true,
            "--format" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    format_token = v.clone();
                }
            }
            "--level" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    let parsed = v.parse::<u32>().map_err(|_| format!("invalid --level `{v}`"))?;
                    level = CompressLevel::from_u32(parsed);
                }
            }
            "--password" => {
                i += 1;
                password = args.get(i).cloned();
            }
            "--split" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    split = parse_split_token(v)?;
                }
            }
            other if !other.starts_with("--") => positional.push(PathBuf::from(other)),
            _ => {}
        }
        i += 1;
    }
    if positional.len() < 2 {
        return Err(
            "usage: --archive-cli compress <out> <sources...> [--format zip|7z|tar|tar.gz|tar.xz] [--level 0..4] [--password <pw>] [--json]".to_owned(),
        );
    }
    let output_path = positional.remove(0);
    let format = parse_compress_format_token(&format_token, &output_path)?;
    let encryption = password.filter(|p| !p.is_empty()).map(|pw| EncryptionSpec {
        password: pw,
        use_aes256: true,
        encrypt_file_names: encrypt_names,
    });
    let spec = CompressSpec {
        sources: positional,
        output_path: output_path.clone(),
        format,
        level,
        encryption,
        split,
        exclude_os_junk,
        exclude_dev_build_dirs: exclude_dev,
        comment: None,
        flatten_roots: false,
    };
    let source_count = spec.sources.len();
    let cancel = CancelToken::new();
    let pause = PauseFlag::new();
    let mut reporter = ProgressReporter::noop(TaskKind::Compress);
    let volumes = run_compress(&spec, &cancel, &pause, &mut reporter).map_err(|e| e.to_string())?;
    if want_json {
        let payload = CliCompressOutput {
            ok: true,
            output_path,
            volumes,
            format: format.to_archive_format().badge().to_owned(),
            source_count,
        };
        let json = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{json}");
    } else {
        println!(
            "Created {} ({} volume(s), {} source(s))",
            output_path.display(),
            volumes.len(),
            source_count
        );
    }
    Ok(())
}

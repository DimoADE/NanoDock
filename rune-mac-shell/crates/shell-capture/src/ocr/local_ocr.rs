//! Local external bridge OCR & PP-OCRv4 offline worker engines ported from RustPin
//! (`rustpin-ocr/src/local_ocr.rs` & `pp_ocr.rs`).

use std::cmp::Ordering;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::export::encode_image;
use crate::model::{ExportFormat, OcrError, OcrLine, OcrResult, RgbaBuffer};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Configuration for local CLI bridge or local OCR component paths.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocalOcrConfig {
    pub ocr_exe_path: Option<PathBuf>,
    pub runtime_dir: Option<PathBuf>,
    pub bridge_exe: Option<PathBuf>,
}

/// Configuration for PP-OCRv4 external offline worker process.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PpOcrConfig {
    pub worker_exe: Option<PathBuf>,
    pub model_dir: Option<PathBuf>,
    pub threads: usize,
}

impl Default for PpOcrConfig {
    fn default() -> Self {
        Self {
            worker_exe: None,
            model_dir: None,
            threads: 4,
        }
    }
}

/// Auto-discovered local OCR paths on the current machine.
#[derive(Debug, Clone, Default)]
pub struct DetectedLocalOcr {
    pub bridge_exe: Option<PathBuf>,
    pub ocr_exe_path: Option<PathBuf>,
    pub runtime_dir: Option<PathBuf>,
}

/// Scans standard application directories for local OCR bridges or components.
#[must_use]
pub fn detect_local_ocr_paths() -> DetectedLocalOcr {
    let bridge_exe = detect_bridge_exe();
    let mut ocr_candidates = Vec::new();
    let targets = ["WeChatOCR.exe", "wxocr.dll"];
    for env_key in ["APPDATA", "LOCALAPPDATA"] {
        if let Ok(base_str) = std::env::var(env_key) {
            let base = PathBuf::from(&base_str).join("Tencent");
            collect_matching_files(
                &base.join("WeChat").join("XPlugin").join("Plugins").join("WeChatOCR"),
                &targets,
                4,
                &mut ocr_candidates,
            );
            collect_matching_files(&base.join("xwechat"), &targets, 8, &mut ocr_candidates);
        }
    }
    ocr_candidates.sort_by(|a, b| natural_path_cmp(a, b));
    let ocr_exe_path = ocr_candidates.pop();
    DetectedLocalOcr {
        bridge_exe,
        ocr_exe_path,
        runtime_dir: None,
    }
}

fn detect_bridge_exe() -> Option<PathBuf> {
    let names = [
        "local-ocr-bridge.exe",
        "ocr-bridge.exe",
        "wechat-ocr-cli.exe",
        "wcocr.exe",
    ];
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(p) = exe.parent()
    {
        dirs.push(p.to_path_buf());
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(&appdata).join("NanoDock").join("NanoShot"));
        dirs.push(PathBuf::from(appdata).join("RustPin"));
    }
    for dir in dirs {
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn collect_matching_files(dir: &Path, targets: &[&str], depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_matching_files(&path, targets, depth - 1, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && targets.iter().any(|t| t.eq_ignore_ascii_case(name))
        {
            out.push(path);
        }
    }
}

fn natural_path_cmp(a: &Path, b: &Path) -> Ordering {
    let ab = a.to_string_lossy();
    let bb = b.to_string_lossy();
    let ab = ab.as_bytes();
    let bb = bb.as_bytes();
    let (mut i, mut j) = (0usize, 0usize);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let (i0, j0) = (i, j);
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let ta = trim_zeros(&ab[i0..i]);
            let tb = trim_zeros(&bb[j0..j]);
            let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let ord = ab[i].to_ascii_lowercase().cmp(&bb[j].to_ascii_lowercase());
            if ord != Ordering::Equal {
                return ord;
            }
            i += 1;
            j += 1;
        }
    }
    ab.len().cmp(&bb.len())
}

fn trim_zeros(digits: &[u8]) -> &[u8] {
    let pos = digits.iter().position(|&b| b != b'0').unwrap_or(digits.len());
    &digits[pos..]
}

fn is_runnable_cli(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| {
                e.eq_ignore_ascii_case("exe")
                    || e.eq_ignore_ascii_case("bat")
                    || e.eq_ignore_ascii_case("cmd")
            })
}

fn write_temp_png(image: &RgbaBuffer, prefix: &str) -> Result<PathBuf, OcrError> {
    let png = encode_image(image, ExportFormat::Png, 100)
        .map_err(|e| OcrError::RecognitionFailed(format!("PNG encode failed: {e}")))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("nanoshot_{prefix}_{nanos}.png"));
    fs::write(&path, png)
        .map_err(|e| OcrError::RecognitionFailed(format!("write temp png failed: {e}")))?;
    Ok(path)
}

fn run_cli_ocr(mut cmd: Command, label: &str, tag: &str) -> Result<OcrResult, OcrError> {
    let output = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| OcrError::RecognitionFailed(format!("{label} spawn failed: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let detail = if stderr.is_empty() {
            format!("exit code {:?}", output.status.code())
        } else {
            stderr
        };
        return Err(OcrError::RecognitionFailed(format!("{label} failed: {detail}")));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_cli_ocr_output(&stdout, tag))
}

fn parse_cli_ocr_output(stdout: &str, tag: &str) -> OcrResult {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return OcrResult {
            language_tag: tag.to_owned(),
            full_text: String::new(),
            lines: Vec::new(),
        };
    }

    let mut extracted = Vec::new();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(val) = serde_json::from_str::<Value>(trimmed)
    {
        collect_json_text_fields(&val, &mut extracted);
    }
    if extracted.is_empty() {
        extracted = trimmed
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect();
    }
    let full_text = extracted.join("\n");
    let lines = extracted
        .into_iter()
        .map(|text| OcrLine {
            text,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            words: Vec::new(),
        })
        .collect();
    OcrResult {
        language_tag: tag.to_owned(),
        full_text,
        lines,
    }
}

fn collect_json_text_fields(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Object(map) => {
            if let Some(Value::String(s)) = map.get("text")
                && !s.trim().is_empty()
            {
                out.push(s.clone());
            }
            for v in map.values() {
                collect_json_text_fields(v, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_json_text_fields(v, out);
            }
        }
        _ => {}
    }
}

/// Runs local bridge CLI OCR if configured.
pub fn recognize_local_cli(image: &RgbaBuffer, cfg: &LocalOcrConfig) -> Result<OcrResult, OcrError> {
    let exe = cfg
        .bridge_exe
        .as_ref()
        .filter(|p| is_runnable_cli(p))
        .or_else(|| {
            cfg.ocr_exe_path.as_ref().filter(|p| {
                is_runnable_cli(p)
                    && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("WeChatOCR.exe"))
            })
        })
        .ok_or_else(|| {
            OcrError::EngineUnavailable("local OCR bridge executable is not configured".to_owned())
        })?;

    let temp_png = write_temp_png(image, "local_ocr")?;
    let mut cmd = Command::new(exe);
    cmd.arg(&temp_png);
    if let Some(ocr_exe) = cfg.ocr_exe_path.as_ref().filter(|p| p.is_file()) {
        cmd.arg("--ocr-exe").arg(ocr_exe);
    }
    if let Some(dir) = cfg.runtime_dir.as_ref().filter(|p| p.is_dir()) {
        cmd.arg("--runtime-dir").arg(dir);
    }
    let res = run_cli_ocr(cmd, "Local OCR", "local-ocr");
    let _ = fs::remove_file(&temp_png);
    res
}

/// Runs PP-OCRv4 offline worker CLI if configured.
pub fn recognize_pp_ocr(image: &RgbaBuffer, cfg: &PpOcrConfig) -> Result<OcrResult, OcrError> {
    let exe = cfg
        .worker_exe
        .as_ref()
        .filter(|p| is_runnable_cli(p))
        .ok_or_else(|| {
            OcrError::EngineUnavailable("PP-OCRv4 worker executable is not configured".to_owned())
        })?;
    let model_dir = cfg
        .model_dir
        .as_ref()
        .filter(|p| p.is_dir())
        .ok_or_else(|| {
            OcrError::EngineUnavailable("PP-OCRv4 model directory is not configured".to_owned())
        })?;

    let temp_png = write_temp_png(image, "pp_ocr")?;
    let mut cmd = Command::new(exe);
    cmd.arg("--image")
        .arg(&temp_png)
        .arg("--models")
        .arg(model_dir)
        .arg("--threads")
        .arg(cfg.threads.max(1).to_string());
    let res = run_cli_ocr(cmd, "PP-OCRv4", "pp-ocr");
    let _ = fs::remove_file(&temp_png);
    res
}

//! Typed JSON request/result exchange protocol and anti-injection validators for on-demand UAC elevation.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{AppMgrError, AppMgrResult, ElevatedOpRequest, ElevatedOpResult, LeftoverKind};
use crate::uninstall::{is_protected_registry_path, is_protected_system_path};

/// CLI flag passed to the elevated helper instance (`<exe> --appmgr-elevated <req.json> <res.json>`).
pub const ELEVATED_CLI_FLAG: &str = "--appmgr-elevated";

const EXCHANGE_DIR_NAME: &str = "NanoDockAppMgrElevated";
const FORBIDDEN_SHELL_CHARS: [char; 11] = ['\0', '\r', '\n', '"', '&', '|', ';', '`', '$', '<', '>'];

static EXCHANGE_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Pair of uniquely named temporary JSON files used to pass a request to and receive a result from
/// the elevated helper process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElevatedExchangeFiles {
    pub request_path: PathBuf,
    pub result_path: PathBuf,
}

impl ElevatedExchangeFiles {
    /// Allocates unique request/result file paths inside the system temporary exchange directory.
    pub fn allocate_default() -> AppMgrResult<Self> {
        let dir = std::env::temp_dir().join(EXCHANGE_DIR_NAME);
        Self::allocate_in(&dir)
    }

    /// Allocates unique request/result file paths inside `dir`.
    pub fn allocate_in(dir: &Path) -> AppMgrResult<Self> {
        std::fs::create_dir_all(dir)?;
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = EXCHANGE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let stem = format!("elev_{pid}_{nanos}_{seq}");
        Ok(Self {
            request_path: dir.join(format!("{stem}_req.json")),
            result_path: dir.join(format!("{stem}_res.json")),
        })
    }

    /// Best-effort cleanup of both temporary exchange files.
    pub fn cleanup(&self) {
        let _ = std::fs::remove_file(&self.request_path);
        let _ = std::fs::remove_file(&self.result_path);
    }
}

/// Serializes an [`ElevatedOpRequest`] to a JSON file after running full security validation.
pub fn write_request_file(path: &Path, req: &ElevatedOpRequest) -> AppMgrResult<()> {
    validate_elevated_request(req)?;
    validate_exchange_file_path(path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(req)
        .map_err(|e| AppMgrError::InvalidInput(format!("serialize elevated request: {e}")))?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Reads and validates an [`ElevatedOpRequest`] from a JSON file.
pub fn read_request_file(path: &Path) -> AppMgrResult<ElevatedOpRequest> {
    validate_exchange_file_path(path)?;
    let raw = std::fs::read_to_string(path)?;
    let req: ElevatedOpRequest = serde_json::from_str(&raw)
        .map_err(|e| AppMgrError::InvalidInput(format!("parse elevated request: {e}")))?;
    validate_elevated_request(&req)?;
    Ok(req)
}

/// Serializes an [`ElevatedOpResult`] to a JSON file atomically.
pub fn write_result_file(path: &Path, res: &ElevatedOpResult) -> AppMgrResult<()> {
    validate_exchange_file_path(path)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(res)
        .map_err(|e| AppMgrError::Io(format!("serialize elevated result: {e}")))?;
    let staging = path.with_extension("json.staging");
    std::fs::write(&staging, json)?;
    std::fs::rename(&staging, path)?;
    Ok(())
}

/// Reads an [`ElevatedOpResult`] produced by the elevated helper process.
pub fn read_result_file(path: &Path) -> AppMgrResult<ElevatedOpResult> {
    validate_exchange_file_path(path)?;
    if !path.is_file() {
        return Err(AppMgrError::NotFound(format!(
            "elevated helper did not produce result file: {}",
            path.display()
        )));
    }
    let raw = std::fs::read_to_string(path)?;
    serde_json::from_str(&raw)
        .map_err(|e| AppMgrError::InvalidInput(format!("parse elevated result: {e}")))
}

/// Removes an exchange file if present.
pub fn cleanup_exchange_file(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Validates that `exe_path` is a safe absolute `.exe` path without control characters or quotes.
pub fn validate_helper_exe_path(exe_path: &Path) -> AppMgrResult<()> {
    let text = exe_path.to_str().ok_or_else(|| {
        AppMgrError::InvalidInput("elevated helper executable path is not valid UTF-8".into())
    })?;
    if !exe_path.is_absolute()
        || text.contains(['"', '\0', '\r', '\n'])
        || !exe_path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(AppMgrError::InvalidInput(format!(
            "invalid elevated helper executable path: {text}"
        )));
    }
    if !exe_path.is_file() {
        return Err(AppMgrError::NotFound(format!(
            "elevated helper executable does not exist: {text}"
        )));
    }
    Ok(())
}

/// Builds the CLI argument string for the elevated helper after validating both exchange paths.
pub fn format_elevated_helper_args(req_path: &Path, res_path: &Path) -> AppMgrResult<String> {
    validate_exchange_file_path(req_path)?;
    validate_exchange_file_path(res_path)?;
    let req_s = req_path.to_string_lossy();
    let res_s = res_path.to_string_lossy();
    Ok(format!("{ELEVATED_CLI_FLAG} \"{req_s}\" \"{res_s}\""))
}

/// Performs strict input validation and anti-injection / protected-path checks on `req`.
pub fn validate_elevated_request(req: &ElevatedOpRequest) -> AppMgrResult<()> {
    match req {
        ElevatedOpRequest::ToggleMachineStartup {
            entry_id,
            backing_location,
            ..
        } => {
            validate_safe_identifier("entry_id", entry_id)?;
            validate_safe_command_token("backing_location", backing_location)?;
            Ok(())
        }
        ElevatedOpRequest::SetFirewallBlock {
            rule_name,
            executable_path,
            ..
        } => {
            validate_safe_command_token("rule_name", rule_name)?;
            validate_absolute_clean_path("executable_path", executable_path)?;
            if !executable_path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                return Err(AppMgrError::InvalidInput(
                    "firewall rule target must be an .exe file".into(),
                ));
            }
            Ok(())
        }
        ElevatedOpRequest::CleanLeftovers {
            app_id,
            app_name,
            items,
            quarantine_dir,
        } => {
            validate_safe_identifier("app_id", app_id)?;
            validate_non_empty_no_ctrl("app_name", app_name)?;
            validate_absolute_clean_path("quarantine_dir", quarantine_dir)?;
            if is_protected_system_path(quarantine_dir) {
                return Err(AppMgrError::ProtectedTarget(format!(
                    "quarantine_dir targets protected system path: {}",
                    quarantine_dir.display()
                )));
            }
            for item in items.iter().filter(|i| !i.auto_skipped) {
                validate_non_empty_no_ctrl("leftover.path", &item.path)?;
                match item.kind {
                    LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut => {
                        if is_protected_system_path(Path::new(&item.path)) {
                            return Err(AppMgrError::ProtectedTarget(format!(
                                "refusing elevated cleanup of protected path: {}",
                                item.path
                            )));
                        }
                    }
                    LeftoverKind::RegistryKey => {
                        if is_protected_registry_path(&item.path) {
                            return Err(AppMgrError::ProtectedTarget(format!(
                                "refusing elevated cleanup of protected registry key: {}",
                                item.path
                            )));
                        }
                    }
                    LeftoverKind::ScheduledTask => {}
                }
            }
            Ok(())
        }
        ElevatedOpRequest::RestoreQuarantine { batch_dir } => {
            validate_absolute_clean_path("batch_dir", batch_dir)?;
            if is_protected_system_path(batch_dir) {
                return Err(AppMgrError::ProtectedTarget(format!(
                    "batch_dir targets protected system path: {}",
                    batch_dir.display()
                )));
            }
            if batch_dir.parent().is_none() || batch_dir.file_name().is_none() {
                return Err(AppMgrError::InvalidInput(
                    "batch_dir must specify a quarantine batch subdirectory".into(),
                ));
            }
            Ok(())
        }
        ElevatedOpRequest::ForceRemoveRegistryEntry { registry_key_path } => {
            validate_non_empty_no_ctrl("registry_key_path", registry_key_path)?;
            if is_protected_registry_path(registry_key_path) {
                return Err(AppMgrError::ProtectedTarget(format!(
                    "refusing elevated removal of protected registry key: {registry_key_path}"
                )));
            }
            Ok(())
        }
    }
}

fn validate_exchange_file_path(path: &Path) -> AppMgrResult<()> {
    validate_absolute_clean_path("exchange_file", path)?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err(AppMgrError::InvalidInput(format!(
            "elevated exchange file must end with .json: {}",
            path.display()
        )));
    }
    Ok(())
}

fn validate_absolute_clean_path(field: &str, path: &Path) -> AppMgrResult<()> {
    let text = path.to_str().ok_or_else(|| {
        AppMgrError::InvalidInput(format!("{field} is not valid UTF-8"))
    })?;
    if !path.is_absolute()
        || text.is_empty()
        || text.contains(['"', '\0', '\r', '\n'])
        || text.contains("..")
    {
        return Err(AppMgrError::InvalidInput(format!(
            "{field} must be a clean absolute path without quotes or traversal: {text}"
        )));
    }
    Ok(())
}

fn validate_safe_identifier(field: &str, value: &str) -> AppMgrResult<()> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 256
        || trimmed.contains(FORBIDDEN_SHELL_CHARS)
    {
        return Err(AppMgrError::InvalidInput(format!(
            "{field} contains forbidden characters or is empty"
        )));
    }
    Ok(())
}

fn validate_safe_command_token(field: &str, value: &str) -> AppMgrResult<()> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed.contains(FORBIDDEN_SHELL_CHARS)
    {
        return Err(AppMgrError::InvalidInput(format!(
            "{field} contains potential injection characters or is empty"
        )));
    }
    Ok(())
}

fn validate_non_empty_no_ctrl(field: &str, value: &str) -> AppMgrResult<()> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains(['\0', '\r', '\n']) {
        return Err(AppMgrError::InvalidInput(format!(
            "{field} is empty or contains forbidden control characters"
        )));
    }
    Ok(())
}

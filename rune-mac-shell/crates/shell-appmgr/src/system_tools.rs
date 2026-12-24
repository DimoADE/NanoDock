//! Trusted Windows `System32` binary path resolution to prevent `PATH` hijacking.
//!
//! Resolves the system directory via `SHGetKnownFolderPath(FOLDERID_System)` (backed by
//! `shell_win32::OwnedCoTaskMemPwstr` for zero-leak COM memory management) with a defensive
//! `%SystemRoot%\System32` fallback.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

static SYSTEM32_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Returns the canonical Windows `System32` directory path (e.g. `C:\Windows\System32`).
pub fn system32_dir() -> &'static Path {
    SYSTEM32_DIR.get_or_init(resolve_system32_dir).as_path()
}

/// Builds a trusted absolute path to a binary under `System32` (e.g. `schtasks.exe`, `sc.exe`,
/// `netsh.exe`, `reg.exe`, `msiexec.exe`, or `WindowsPowerShell\v1.0\powershell.exe`).
pub fn system32_tool_path(tool_rel: &str) -> PathBuf {
    let mut path = system32_dir().to_path_buf();
    for comp in Path::new(tool_rel).components() {
        if let Component::Normal(seg) = comp {
            path.push(seg);
        }
    }
    path
}

/// Resolves bare names of well-known Windows system binaries (such as `msiexec.exe`,
/// `powershell.exe`, `schtasks.exe`, `sc.exe`, `netsh.exe`, `reg.exe`, `cmd.exe`,
/// `rundll32.exe`) into trusted absolute `System32` paths. Already-absolute paths and
/// non-system executables are returned unchanged.
pub fn resolve_known_system_executable(raw_exe: &str) -> String {
    let trimmed = raw_exe.trim().trim_matches('"');
    if trimmed.is_empty() || Path::new(trimmed).is_absolute() {
        return trimmed.to_owned();
    }
    if trimmed.contains(['\\', '/']) {
        return trimmed.to_owned();
    }
    let resolved = match trimmed.to_ascii_lowercase().as_str() {
        "msiexec" | "msiexec.exe" => Some(system32_tool_path("msiexec.exe")),
        "powershell" | "powershell.exe" => {
            Some(system32_tool_path(r"WindowsPowerShell\v1.0\powershell.exe"))
        }
        "schtasks" | "schtasks.exe" => Some(system32_tool_path("schtasks.exe")),
        "sc" | "sc.exe" => Some(system32_tool_path("sc.exe")),
        "netsh" | "netsh.exe" => Some(system32_tool_path("netsh.exe")),
        "reg" | "reg.exe" => Some(system32_tool_path("reg.exe")),
        "cmd" | "cmd.exe" => Some(system32_tool_path("cmd.exe")),
        "rundll32" | "rundll32.exe" => Some(system32_tool_path("rundll32.exe")),
        _ => None,
    };
    resolved
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| trimmed.to_owned())
}

fn resolve_system32_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(dir) = query_known_system32_dir() {
        return dir;
    }

    if let Some(sys_root) = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return sys_root.join("System32");
    }

    PathBuf::from(r"C:\Windows\System32")
}

#[cfg(windows)]
fn query_known_system32_dir() -> Option<PathBuf> {
    use shell_win32::OwnedCoTaskMemPwstr;
    use windows::Win32::UI::Shell::{FOLDERID_System, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    // SAFETY: `FOLDERID_System` is a valid static KNOWNFOLDERID GUID and `SHGetKnownFolderPath`
    // returns a CoTaskMem-allocated UTF-16 string that is immediately wrapped in
    // `OwnedCoTaskMemPwstr` for RAII deallocation.
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_System, KF_FLAG_DEFAULT, None) }.ok()?;
    let owned = OwnedCoTaskMemPwstr::from_raw(raw)?;
    let text = owned.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    path.is_absolute().then_some(path)
}

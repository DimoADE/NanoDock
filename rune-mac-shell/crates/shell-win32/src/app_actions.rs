//! Real Win32 application actions for Launchpad: file properties dialog, shortcut target
//! resolution, registry uninstaller lookup & execution, and file timestamp helpers.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use crate::{ComGuard, Result, ShellWin32Error, shell_execute_with_result};

const UNINSTALL_SUBKEYS: [(&Key, &str); 3] = [
    (
        LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
];

/// Returns `true` if `path` is a supported executable or shortcut file that can be added
/// directly to Launchpad (`.exe`, `.lnk`, `.url`, `.appref-ms`).
pub fn is_supported_launcher_add_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    ext.eq_ignore_ascii_case("exe")
        || ext.eq_ignore_ascii_case("lnk")
        || ext.eq_ignore_ascii_case("url")
        || ext.eq_ignore_ascii_case("appref-ms")
}

/// Resolves a `.lnk` shortcut to its existing target executable path, or returns `None`
/// if `path` is not a shortcut or the target no longer exists.
pub fn resolve_shortcut_target_path(path: &Path) -> Option<PathBuf> {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
    {
        return None;
    }
    let meta = crate::resolve_shortcut_target_meta(path);
    meta.exe_path.filter(|p| p.exists())
}

/// Returns the best filesystem timestamp (creation time, falling back to modified time) in
/// milliseconds since the Unix epoch, or `0` if unavailable.
pub fn file_added_timestamp_ms(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    let time = meta.created().or_else(|_| meta.modified()).ok();
    time.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

/// Opens the native Windows File Properties dialog (`ShellExecuteExW` with `verb = "properties"`
/// and `SEE_MASK_INVOKEIDLIST`) for `path`.
pub fn show_file_properties(owner_hwnd: isize, path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() {
        return Err(ShellWin32Error::InvalidState(
            "show_file_properties path cannot be empty".into(),
        ));
    }
    let _com = ComGuard::init_sta();
    let wide_path = HSTRING::from(path.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        hwnd: if owner_hwnd != 0 {
            HWND(owner_hwnd as *mut c_void)
        } else {
            HWND::default()
        },
        lpVerb: w!("properties"),
        lpFile: PCWSTR::from_raw(wide_path.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|e| ShellWin32Error::win32("ShellExecuteExW(properties)", e))
}

/// Searches standard Windows Uninstall registry hives for the best matching Win32 uninstaller
/// command line (`UninstallString`) for an application given its display `title` and optional
/// target executable/shortcut path.
pub fn find_win32_uninstall_command(title: &str, target_path: Option<&Path>) -> Option<String> {
    let title_norm = normalize_match_token(title);
    let resolved_target = target_path.map(|p| {
        resolve_shortcut_target_path(p).unwrap_or_else(|| p.to_path_buf())
    });
    let target_lower = resolved_target
        .as_deref()
        .map(|p| p.to_string_lossy().trim().to_ascii_lowercase());
    let target_dir_lower = resolved_target
        .as_deref()
        .and_then(Path::parent)
        .map(|p| p.to_string_lossy().trim_end_matches('\\').to_ascii_lowercase())
        .filter(|d| d.len() > 4);
    let target_stem = resolved_target
        .as_deref()
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .map(normalize_match_token)
        .filter(|s| s.len() >= 3);

    let mut best: Option<(i32, String)> = None;
    for &(root, subkey_path) in &UNINSTALL_SUBKEYS {
        let Ok(parent) = root.open(subkey_path) else {
            continue;
        };
        let Ok(names) = parent.keys() else {
            continue;
        };
        for sub_name in names {
            let Ok(entry) = parent.open(&sub_name) else {
                continue;
            };
            if entry.get_u32("SystemComponent").ok() == Some(1) {
                continue;
            }
            let Ok(uninstall) = entry.get_string("UninstallString") else {
                continue;
            };
            let uninstall = uninstall.trim().to_owned();
            if uninstall.is_empty() {
                continue;
            }
            let display_name = entry.get_string("DisplayName").unwrap_or_default();
            let install_loc = entry
                .get_string("InstallLocation")
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .trim_end_matches('\\')
                .to_ascii_lowercase();
            let display_icon = entry
                .get_string("DisplayIcon")
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .to_ascii_lowercase();

            let mut score = 0i32;
            if let Some(ref tgt) = target_lower {
                if !display_icon.is_empty() && display_icon == *tgt {
                    score += 120;
                }
                if !install_loc.is_empty() && install_loc.len() > 4 && tgt.starts_with(&install_loc)
                {
                    score += 90;
                }
            }
            if let Some(ref dir) = target_dir_lower
                && !display_icon.is_empty()
                && display_icon.starts_with(dir)
            {
                score += 65;
            }
            let dn_norm = normalize_match_token(&display_name);
            if !title_norm.is_empty() && !dn_norm.is_empty() {
                if dn_norm == title_norm {
                    score += 100;
                } else if dn_norm.starts_with(&title_norm) || title_norm.starts_with(&dn_norm) {
                    score += 55;
                } else if title_norm.len() >= 4 && dn_norm.contains(&title_norm) {
                    score += 35;
                }
            }
            if let Some(ref stem) = target_stem
                && !dn_norm.is_empty()
                && dn_norm == *stem
            {
                score += 40;
            }
            if score >= 55 && best.as_ref().is_none_or(|(best_score, _)| score > *best_score) {
                best = Some((score, uninstall));
            }
        }
    }
    best.map(|(_, cmd)| cmd)
}

/// Splits a Windows `UninstallString` command line into `(executable, optional_arguments)`.
pub fn parse_uninstall_command(command: &str) -> Option<(String, Option<String>)> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = rest[..end].trim().to_owned();
        let args = rest[end + 1..].trim();
        let args = (!args.is_empty()).then(|| args.to_owned());
        return (!exe.is_empty()).then_some((exe, args));
    }
    // Handle unquoted paths containing spaces if they end with `.exe` / `.bat` / `.cmd` / `.msi`.
    let lower = trimmed.to_ascii_lowercase();
    for ext in [".exe", ".msi", ".bat", ".cmd"] {
        if let Some(idx) = lower.find(ext) {
            let split = idx + ext.len();
            let exe = trimmed[..split].trim().to_owned();
            let args = trimmed[split..].trim();
            let args = (!args.is_empty()).then(|| args.to_owned());
            if !exe.is_empty() {
                return Some((exe, args));
            }
        }
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let exe = parts.next()?.trim().to_owned();
    let args = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    (!exe.is_empty()).then_some((exe, args))
}

/// Executes a parsed Windows `UninstallString` via `ShellExecuteExW`.
pub fn run_uninstall_command(command: &str) -> Result<()> {
    let (exe, args) = parse_uninstall_command(command).ok_or_else(|| {
        ShellWin32Error::InvalidState(format!("invalid uninstall command: {command}"))
    })?;
    let _ = shell_execute_with_result(None, &exe, args.as_deref())?;
    Ok(())
}

fn normalize_match_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.' | '®' | '™'))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_and_unquoted_uninstall_commands() {
        assert_eq!(
            parse_uninstall_command(r#""C:\Program Files\App\unins000.exe" /SILENT"#),
            Some((
                r"C:\Program Files\App\unins000.exe".into(),
                Some("/SILENT".into())
            ))
        );
        assert_eq!(
            parse_uninstall_command(r"MsiExec.exe /X{1234-5678}"),
            Some(("MsiExec.exe".into(), Some("/X{1234-5678}".into())))
        );
        assert_eq!(
            parse_uninstall_command(r"C:\Program Files\My App\Uninstall.exe /S"),
            Some((
                r"C:\Program Files\My App\Uninstall.exe".into(),
                Some("/S".into())
            ))
        );
        assert_eq!(parse_uninstall_command("   "), None);
    }

    #[test]
    fn filters_supported_launcher_add_extensions() {
        assert!(is_supported_launcher_add_path(Path::new("app.exe")));
        assert!(is_supported_launcher_add_path(Path::new("shortcut.LNK")));
        assert!(is_supported_launcher_add_path(Path::new("game.url")));
        assert!(is_supported_launcher_add_path(Path::new("clickonce.appref-ms")));
        assert!(!is_supported_launcher_add_path(Path::new("readme.txt")));
    }
}

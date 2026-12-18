//! Safe handoff to verified Inno Setup installer or portable upgrade helper.
//!
//! Always re-verifies SHA-256 immediately before spawning and restores the native Windows
//! taskbar / AppBar state cleanly via `shell_win32::emergency_restore_all` before exit.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::client::sha256_file;
use super::model::{AvailableUpdate, InstallMode, is_valid_sha256_hex};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Detects whether the current executable belongs to an Inno Setup installation or a portable
/// extracted folder.
pub fn detect_install_mode() -> InstallMode {
    let Ok(exe) = std::env::current_exe() else {
        return InstallMode::Installer;
    };
    detect_install_mode_from_exe(&exe)
}

pub(crate) fn detect_install_mode_from_exe(exe_path: &Path) -> InstallMode {
    let Some(dir) = exe_path.parent() else {
        return InstallMode::Portable;
    };
    if dir.join("unins000.exe").is_file() || dir.join("unins001.exe").is_file() {
        InstallMode::Installer
    } else {
        InstallMode::Portable
    }
}

/// Re-verifies the downloaded package checksum and launches the appropriate upgrade flow.
///
/// On success this function spawns the detached installer / helper process; the caller should
/// then cleanly exit NanoDock via `rune::fast_exit(shell_win32::emergency_restore_all)`.
pub fn spawn_verified_update(update: &AvailableUpdate, staged_path: &Path) -> Result<(), String> {
    let asset = update
        .asset
        .as_ref()
        .ok_or_else(|| "no downloadable package in update metadata".to_string())?;
    let expected = asset.sha256.trim().to_ascii_lowercase();
    if !is_valid_sha256_hex(&expected) {
        return Err("missing SHA-256 digest; refusing to execute unverified package".into());
    }
    let actual = sha256_file(staged_path)?;
    if actual != expected {
        return Err("package checksum changed on disk; update aborted".into());
    }

    match update.mode {
        InstallMode::Installer => spawn_inno_setup_silent(staged_path),
        InstallMode::Portable => spawn_portable_updater(staged_path),
    }
}

fn spawn_inno_setup_silent(installer_exe: &Path) -> Result<(), String> {
    Command::new(installer_exe)
        .args([
            "/SILENT",
            "/CLOSEAPPLICATIONS",
            "/NORESTART",
            "/AUTOUPDATE=1",
        ])
        .spawn()
        .map_err(|e| format!("failed to launch installer: {e}"))?;
    Ok(())
}

fn spawn_portable_updater(portable_zip: &Path) -> Result<(), String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("failed resolving current executable: {e}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "cannot resolve installation directory".to_string())?;
    let script_path = portable_zip
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("apply-portable-update.ps1");
    let relaunch_exe = if install_dir.join("NanoDock.exe").is_file() {
        install_dir.join("NanoDock.exe")
    } else {
        current_exe.clone()
    };

    let script = build_portable_update_script(
        std::process::id(),
        portable_zip,
        install_dir,
        &relaunch_exe,
        &script_path,
    );
    fs::write(&script_path, script)
        .map_err(|e| format!("failed writing portable update script: {e}"))?;

    Command::new(powershell_exe_path())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("failed launching portable updater: {e}"))?;
    Ok(())
}

fn powershell_exe_path() -> PathBuf {
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    sys_root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

fn escape_ps_single_quoted(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

pub(crate) fn build_portable_update_script(
    parent_pid: u32,
    zip_path: &Path,
    target_dir: &Path,
    relaunch_exe: &Path,
    self_script: &Path,
) -> String {
    let zip = escape_ps_single_quoted(zip_path);
    let dst = escape_ps_single_quoted(target_dir);
    let exe = escape_ps_single_quoted(relaunch_exe);
    let me = escape_ps_single_quoted(self_script);
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $pidToWait = {parent_pid}\n\
         for ($i = 0; $i -lt 120; $i++) {{\n\
           if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\n\
           Start-Sleep -Milliseconds 250\n\
         }}\n\
         Start-Sleep -Milliseconds 300\n\
         Expand-Archive -LiteralPath '{zip}' -DestinationPath '{dst}' -Force\n\
         if (Test-Path -LiteralPath '{exe}') {{\n\
           Start-Process -FilePath '{exe}'\n\
         }}\n\
         Remove-Item -LiteralPath '{me}' -Force -ErrorAction SilentlyContinue\n"
    )
}

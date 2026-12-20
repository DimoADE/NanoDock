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
    const ERROR_ELEVATION_REQUIRED_RAW: i32 = 740;
    const SILENT_ARGS: [&str; 4] = [
        "/SILENT",
        "/CLOSEAPPLICATIONS",
        "/NORESTART",
        "/AUTOUPDATE=1",
    ];
    match Command::new(installer_exe).args(SILENT_ARGS).spawn() {
        Ok(_) => Ok(()),
        Err(err) if err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED_RAW) => {
            spawn_inno_setup_elevated(installer_exe, &SILENT_ARGS.join(" "))
        }
        Err(err) => Err(format!("failed to launch installer: {err}")),
    }
}

fn spawn_inno_setup_elevated(installer_exe: &Path, params: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let wide_file: Vec<u16> = installer_exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let wide_params = HSTRING::from(params);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(wide_file.as_ptr()),
        lpParameters: PCWSTR(wide_params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `wide_file` and `wide_params` remain valid across the synchronous `ShellExecuteExW` call.
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|e| format!("failed to launch elevated installer: {e}"))?;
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
    build_portable_update_script_with_wait(
        parent_pid,
        zip_path,
        target_dir,
        relaunch_exe,
        self_script,
        120,
        250,
    )
}

pub(crate) fn build_portable_update_script_with_wait(
    parent_pid: u32,
    zip_path: &Path,
    target_dir: &Path,
    relaunch_exe: &Path,
    self_script: &Path,
    max_wait_iters: u32,
    wait_step_ms: u32,
) -> String {
    let zip = escape_ps_single_quoted(zip_path);
    let dst = escape_ps_single_quoted(target_dir);
    let exe = escape_ps_single_quoted(relaunch_exe);
    let me = escape_ps_single_quoted(self_script);
    let log_path = escape_ps_single_quoted(&self_script.with_extension("log"));
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $pidToWait = {parent_pid}\n\
         $zipPath = '{zip}'\n\
         $targetDir = '{dst}'\n\
         $relaunchExe = '{exe}'\n\
         $selfScript = '{me}'\n\
         $logPath = '{log_path}'\n\
         function Write-UpdateLog([string]$msg) {{\n\
           Add-Content -LiteralPath $logPath -Value \"$([DateTime]::UtcNow.ToString('o')) $msg\" -ErrorAction SilentlyContinue\n\
         }}\n\
         $exited = $false\n\
         for ($i = 0; $i -lt {max_wait_iters}; $i++) {{\n\
           if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{\n\
             $exited = $true\n\
             break\n\
           }}\n\
           Start-Sleep -Milliseconds {wait_step_ms}\n\
         }}\n\
         if (-not $exited -and (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{\n\
           Write-UpdateLog \"Timed out waiting for pid $pidToWait to exit; aborting portable update without modifying $targetDir\"\n\
           exit 1\n\
         }}\n\
         Start-Sleep -Milliseconds 300\n\
         $stageDir = Join-Path ([System.IO.Path]::GetTempPath()) (\"NanoDock-update-stage-\" + $pidToWait + \"-\" + [Guid]::NewGuid().ToString('N'))\n\
         $backupDir = Join-Path ([System.IO.Path]::GetTempPath()) (\"NanoDock-update-backup-\" + $pidToWait + \"-\" + [Guid]::NewGuid().ToString('N'))\n\
         $backedUp = New-Object System.Collections.Generic.List[string]\n\
         $createdNew = New-Object System.Collections.Generic.List[string]\n\
         try {{\n\
           New-Item -ItemType Directory -Path $stageDir -Force | Out-Null\n\
           Expand-Archive -LiteralPath $zipPath -DestinationPath $stageDir -Force\n\
           $expectedExeName = [System.IO.Path]::GetFileName($relaunchExe)\n\
           $stagedRoot = $stageDir\n\
           if (-not (Test-Path -LiteralPath (Join-Path $stagedRoot $expectedExeName))) {{\n\
             $subDirs = @(Get-ChildItem -LiteralPath $stageDir -Directory)\n\
             if ($subDirs.Count -eq 1 -and (Test-Path -LiteralPath (Join-Path $subDirs[0].FullName $expectedExeName))) {{\n\
               $stagedRoot = $subDirs[0].FullName\n\
             }} else {{\n\
               throw \"Staged archive is missing expected executable: $expectedExeName\"\n\
             }}\n\
           }}\n\
           New-Item -ItemType Directory -Path $backupDir -Force | Out-Null\n\
           $stagedFiles = @(Get-ChildItem -LiteralPath $stagedRoot -Recurse -File)\n\
           if ($stagedFiles.Count -eq 0) {{ throw 'Staged archive contains no files' }}\n\
           foreach ($sf in $stagedFiles) {{\n\
             $rel = $sf.FullName.Substring($stagedRoot.Length).TrimStart('\\', '/')\n\
             $dstFile = Join-Path $targetDir $rel\n\
             $dstParent = Split-Path -Parent $dstFile\n\
             if ($dstParent -and -not (Test-Path -LiteralPath $dstParent)) {{\n\
               New-Item -ItemType Directory -Path $dstParent -Force | Out-Null\n\
             }}\n\
             if (Test-Path -LiteralPath $dstFile) {{\n\
               $bakFile = Join-Path $backupDir $rel\n\
               $bakParent = Split-Path -Parent $bakFile\n\
               if ($bakParent -and -not (Test-Path -LiteralPath $bakParent)) {{\n\
                 New-Item -ItemType Directory -Path $bakParent -Force | Out-Null\n\
               }}\n\
               Copy-Item -LiteralPath $dstFile -Destination $bakFile -Force\n\
               $backedUp.Add($rel) | Out-Null\n\
             }} else {{\n\
               $createdNew.Add($rel) | Out-Null\n\
             }}\n\
             Copy-Item -LiteralPath $sf.FullName -Destination $dstFile -Force\n\
           }}\n\
           Remove-Item -LiteralPath $backupDir -Recurse -Force -ErrorAction SilentlyContinue\n\
           Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue\n\
           if (Test-Path -LiteralPath $relaunchExe) {{\n\
             Start-Process -FilePath $relaunchExe\n\
           }}\n\
           Remove-Item -LiteralPath $selfScript -Force -ErrorAction SilentlyContinue\n\
         }} catch {{\n\
           $errMsg = $_.Exception.Message\n\
           Write-UpdateLog \"Portable update failed: $errMsg; restoring previous installation\"\n\
           $restoreFailed = $false\n\
           foreach ($rel in $createdNew) {{\n\
             $dstFile = Join-Path $targetDir $rel\n\
             Remove-Item -LiteralPath $dstFile -Force -ErrorAction SilentlyContinue\n\
           }}\n\
           foreach ($rel in $backedUp) {{\n\
             $bakFile = Join-Path $backupDir $rel\n\
             $dstFile = Join-Path $targetDir $rel\n\
             try {{\n\
               if (Test-Path -LiteralPath $bakFile) {{\n\
                 Copy-Item -LiteralPath $bakFile -Destination $dstFile -Force\n\
               }}\n\
             }} catch {{\n\
               $restoreFailed = $true\n\
               Write-UpdateLog \"Failed to restore $rel from backup: $($_.Exception.Message)\"\n\
             }}\n\
           }}\n\
           Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue\n\
           if (-not $restoreFailed) {{\n\
             Remove-Item -LiteralPath $backupDir -Recurse -Force -ErrorAction SilentlyContinue\n\
           }} else {{\n\
             Write-UpdateLog \"Backup preserved at $backupDir\"\n\
           }}\n\
           exit 1\n\
         }}\n"
    )
}

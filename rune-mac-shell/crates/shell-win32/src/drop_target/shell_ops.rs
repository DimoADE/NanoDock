//! Shell file operations for dropped files: `SHFileOperationW` Recycle Bin deletion and
//! UWP/Win32 target app file launch routing.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
    FOF_WANTNUKEWARNING, IApplicationActivationManager, SHCreateShellItemArrayFromIDLists,
    SHFILEOPSTRUCTW, SHFileOperationW, SHParseDisplayName,
};
use windows::core::{HSTRING, PCWSTR};

use crate::raii::OwnedCoTaskMemPtr;
use crate::{ComGuard, Result, ShellWin32Error};

/// Encodes `files` into a Win32 double-NUL terminated UTF-16 buffer for `SHFileOperationW`
/// and `CF_HDROP` `DROPFILES` payloads.
pub fn format_double_null_file_list(files: &[PathBuf]) -> Vec<u16> {
    let mut out = Vec::new();
    for path in files {
        let text = path.to_string_lossy();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        out.extend(trimmed.encode_utf16());
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

/// Moves `files` to the Windows Recycle Bin (`SHFileOperationW(FO_DELETE, FOF_ALLOWUNDO)`).
pub fn recycle_files(files: &[PathBuf]) -> Result<()> {
    let valid_count = files
        .iter()
        .filter(|p| !p.to_string_lossy().trim().is_empty())
        .count();
    if valid_count == 0 {
        return Err(ShellWin32Error::InvalidState(
            "recycle_files requires at least one non-empty path".into(),
        ));
    }
    let _com = ComGuard::init_sta();
    let double_null = format_double_null_file_list(files);
    let mut op = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(double_null.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_WANTNUKEWARNING.0) as u16,
        ..Default::default()
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(ShellWin32Error::InvalidState(format!(
            "SHFileOperationW(FO_DELETE | FOF_ALLOWUNDO) failed with code {rc}"
        )));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err(ShellWin32Error::InvalidState(
            "SHFileOperationW(FO_DELETE | FOF_ALLOWUNDO) was aborted by user".into(),
        ));
    }
    Ok(())
}

pub(super) fn resolve_packaged_aumid(
    exe_or_launch: Option<&Path>,
    explicit_aumid: Option<&str>,
) -> Option<String> {
    let normalize = |raw: &str| -> Option<String> {
        let trimmed = raw.trim();
        let stripped = if trimmed
            .get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case("aumid:"))
        {
            &trimmed[6..]
        } else if trimmed
            .get(..17)
            .is_some_and(|p| p.eq_ignore_ascii_case("shell:appsfolder\\"))
        {
            &trimmed[17..]
        } else {
            trimmed
        };
        let clean = stripped.trim();
        (clean.contains('!') && !clean.is_empty()).then(|| clean.to_string())
    };

    if let Some(raw) = explicit_aumid
        && let Some(aumid) = normalize(raw)
    {
        return Some(aumid);
    }
    if let Some(path) = exe_or_launch {
        let s = path.to_string_lossy();
        if let Some(aumid) = normalize(&s) {
            return Some(aumid);
        }
        if let Some(resolved) = crate::icons::resolve_app_exec_alias(path)
            && !resolved.aumid.is_empty()
        {
            return Some(resolved.aumid);
        }
    }
    None
}

fn activate_packaged_app_for_files(aumid: &str, files: &[PathBuf]) -> Result<()> {
    let _com = ComGuard::init_sta();
    let manager: IApplicationActivationManager =
        unsafe { CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER) }
            .map_err(|e| {
                ShellWin32Error::win32("CoCreateInstance(ApplicationActivationManager)", e)
            })?;

    let mut pidls: Vec<OwnedCoTaskMemPtr<ITEMIDLIST>> = Vec::with_capacity(files.len());
    for file in files {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        let path_w = HSTRING::from(file.as_os_str());
        if unsafe { SHParseDisplayName(&path_w, None, &mut pidl, 0, None) }.is_ok()
            && let Some(owned) = OwnedCoTaskMemPtr::from_raw(pidl)
        {
            pidls.push(owned);
        }
    }

    if pidls.is_empty() {
        return Err(ShellWin32Error::InvalidState(
            "SHParseDisplayName produced no valid PIDLs for dropped files".into(),
        ));
    }

    let const_pidls: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| p.as_ptr()).collect();
    let activate_res = match unsafe { SHCreateShellItemArrayFromIDLists(&const_pidls) } {
        Ok(arr) => unsafe {
            manager.ActivateForFile(
                &HSTRING::from(aumid),
                &arr,
                &HSTRING::from("open"),
            )
        }
        .map_err(|e| ShellWin32Error::win32("IApplicationActivationManager::ActivateForFile", e)),
        Err(e) => Err(ShellWin32Error::win32(
            "SHCreateShellItemArrayFromIDLists",
            e,
        )),
    };

    drop(pidls);
    let _pid = activate_res?;
    Ok(())
}

/// Opens dropped `files` with a Dock app target (`IApplicationActivationManager::ActivateForFile`
/// for Store/UWP/AppExecLink packaged apps, or `open_files_with_app` / `open_path_safely` fallback).
pub fn open_files_with_target(
    exe_or_launch: Option<&Path>,
    aumid: Option<&str>,
    files: &[PathBuf],
) -> Result<()> {
    let non_empty: Vec<PathBuf> = files
        .iter()
        .filter(|p| !p.to_string_lossy().trim().is_empty())
        .cloned()
        .collect();
    if non_empty.is_empty() {
        return Err(ShellWin32Error::InvalidState(
            "open_files_with_target requires at least one file".into(),
        ));
    }

    if let Some(resolved_aumid) = resolve_packaged_aumid(exe_or_launch, aumid)
        && activate_packaged_app_for_files(&resolved_aumid, &non_empty).is_ok()
    {
        return Ok(());
    }

    if let Some(target) = exe_or_launch
        && !target.as_os_str().is_empty()
    {
        let raw = target.to_string_lossy();
        let is_shell_folder = raw
            .get(..17)
            .is_some_and(|p| p.eq_ignore_ascii_case("shell:appsfolder\\"));
        if !is_shell_folder {
            return crate::dock_click::open_files_with_app(target, &non_empty);
        }
    }

    for file in &non_empty {
        crate::controls::open_path_safely(file)?;
    }
    Ok(())
}

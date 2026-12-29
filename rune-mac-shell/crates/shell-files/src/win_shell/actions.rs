//! STA Windows Shell actions: Recycle Bin deletion (`IFileOperation`), open/open-with,
//! properties dialog (`ShellExecuteExW`), and opening directories in a terminal.

use std::collections::HashSet;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_NO_ASSOCIATION, HWND};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, IDataObject};
use windows::Win32::UI::Shell::{
    ASSOC_FILTER, ASSOC_FILTER_NONE, ASSOC_FILTER_RECOMMENDED, BHID_DataObject, FO_DELETE,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FileOperation, IAssocHandler,
    IFileOperation, IShellItem, OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO,
    SEE_MASK_FLAG_LOG_USAGE, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC,
    SHAssocEnumHandlers, SHCreateItemFromParsingName, SHFILEOPSTRUCTW, SHFileOperationW,
    SHOpenWithDialog, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, PWSTR};

use crate::model::path_ext::{
    encode_wide_extended_path, needs_extended_prefix, to_extended_win32_path,
};
use crate::model::{OpenWithApp, TerminalKind};

/// Moves `paths` into the Windows Recycle Bin using `IFileOperation` on the STA thread,
/// falling back to `SHFileOperationW` (`FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT`).
pub(super) fn delete_to_trash_sta(paths: &[PathBuf]) -> io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    if delete_via_ifile_operation(paths).is_ok() {
        return Ok(());
    }
    delete_via_shfile_operation(paths)
}

fn delete_via_ifile_operation(paths: &[PathBuf]) -> windows::core::Result<()> {
    // SAFETY: Invoked exclusively on the STA Shell worker thread with COM initialized.
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
        op.SetOperationFlags(flags)?;
        for path in paths {
            let wide = to_wide_nul(path);
            let item: IShellItem =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
            op.DeleteItem(&item, None)?;
        }
        op.PerformOperations()?;
    }
    Ok(())
}

fn delete_via_shfile_operation(paths: &[PathBuf]) -> io::Result<()> {
    let mut double_nul: Vec<u16> = Vec::new();
    for path in paths {
        let io_path = if needs_extended_prefix(path) {
            to_extended_win32_path(path)
        } else {
            path.clone()
        };
        double_nul.extend(io_path.as_os_str().encode_wide());
        double_nul.push(0);
    }
    double_nul.push(0);

    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(double_nul.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };

    // SAFETY: `double_nul` is double-NUL terminated and outlives the `SHFileOperationW` call.
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 && !op.fAnyOperationsAborted.as_bool() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "SHFileOperationW recycle failed with code {rc}"
        )))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellOpenErrorKind {
    Cancelled,
    NoAssociation,
    Other,
}

fn classify_shell_open_error(hresult_or_win32: u32, h_inst_app: isize) -> ShellOpenErrorKind {
    const SE_ERR_NOASSOC: isize = 31;
    let win32_code = if (hresult_or_win32 & 0xFFFF_0000) == 0x8007_0000 {
        hresult_or_win32 & 0x0000_FFFF
    } else {
        hresult_or_win32
    };
    if win32_code == ERROR_CANCELLED.0 {
        ShellOpenErrorKind::Cancelled
    } else if win32_code == ERROR_NO_ASSOCIATION.0 || h_inst_app == SE_ERR_NOASSOC {
        ShellOpenErrorKind::NoAssociation
    } else {
        ShellOpenErrorKind::Other
    }
}

/// Opens `path` using Windows Explorer's default shell verb (`lpVerb = NULL`, supporting
/// `DelegateExecute`, Office/WPS, and UWP/Store handlers), automatically falling back to the
/// native Windows "Open With" chooser (`SHOpenWithDialog`) when no default app is associated.
pub(super) fn open_file_sta(path: &Path) -> io::Result<()> {
    let io_path = if needs_extended_prefix(path) {
        to_extended_win32_path(path)
    } else {
        path.to_path_buf()
    };
    let wide_file = to_wide_nul(&io_path);
    let wide_dir = io_path
        .is_file()
        .then(|| path.parent())
        .flatten()
        .filter(|p| !p.as_os_str().is_empty())
        .map(to_wide_nul);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_LOG_USAGE | SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR::null(),
        lpFile: PCWSTR(wide_file.as_ptr()),
        lpDirectory: wide_dir
            .as_ref()
            .map_or(PCWSTR::null(), |dir| PCWSTR(dir.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };

    // SAFETY: `wide_file` and `wide_dir` remain valid for the duration of `ShellExecuteExW` on the
    // STA thread; `SEE_MASK_NOASYNC` guarantees synchronous completion before returning.
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(()),
        Err(err) => match classify_shell_open_error(err.code().0 as u32, info.hInstApp.0 as isize) {
            ShellOpenErrorKind::Cancelled => Ok(()),
            ShellOpenErrorKind::NoAssociation => open_with_dialog_sta(path),
            ShellOpenErrorKind::Other => Err(io::Error::other(err.to_string())),
        },
    }
}

/// Opens the native Windows "Open With" dialog (`SHOpenWithDialog`) for `path`.
pub(super) fn open_with_dialog_sta(path: &Path) -> io::Result<()> {
    let wide_file = to_wide_nul(path);
    let info = OPENASINFO {
        pcszFile: PCWSTR(wide_file.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION,
    };
    // SAFETY: `wide_file` outlives the synchronous `SHOpenWithDialog` call on the STA thread.
    match unsafe { SHOpenWithDialog(Some(HWND::default()), &info) } {
        Ok(()) => Ok(()),
        Err(e)
            if classify_shell_open_error(e.code().0 as u32, 0) == ShellOpenErrorKind::Cancelled =>
        {
            Ok(())
        }
        Err(e) => Err(io::Error::other(format!("SHOpenWithDialog failed: {e}"))),
    }
}

fn take_com_pwstr(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` was allocated by COM (`CoTaskMemAlloc`) and is NUL-terminated UTF-16.
    let s = unsafe { ptr.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    s.trim().to_owned()
}

fn extension_with_dot_wide(path: &Path) -> Option<Vec<u16>> {
    let ext = path.extension()?.to_str()?.trim();
    if ext.is_empty() {
        return None;
    }
    let dotted = format!(".{ext}");
    Some(dotted.encode_utf16().chain(std::iter::once(0)).collect())
}

fn collect_assoc_handlers(
    ext_wide: &[u16],
    filter: ASSOC_FILTER,
    recommended_pass: bool,
    seen_ids: &mut HashSet<String>,
    seen_names: &mut HashSet<String>,
    out: &mut Vec<OpenWithApp>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    // SAFETY: Invoked on the initialized STA Shell worker thread; `ext_wide` is NUL-terminated.
    let Ok(enumerator) = (unsafe { SHAssocEnumHandlers(PCWSTR(ext_wide.as_ptr()), filter) }) else {
        return;
    };
    let mut batch: [Option<IAssocHandler>; 8] = Default::default();
    loop {
        if out.len() >= limit {
            break;
        }
        let mut fetched = 0u32;
        let hr = unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) };
        if hr.is_err() || fetched == 0 {
            break;
        }
        for slot in batch.iter_mut().take(fetched as usize) {
            let Some(handler) = slot.take() else {
                continue;
            };
            let id = unsafe { handler.GetName() }.map(take_com_pwstr).unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let ui_name = unsafe { handler.GetUIName() }
                .map(take_com_pwstr)
                .unwrap_or_default();
            let display_name = if !ui_name.is_empty() {
                ui_name
            } else {
                Path::new(&id)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&id)
                    .to_owned()
            };
            let id_key = id.to_ascii_lowercase();
            let name_key = display_name.to_ascii_lowercase();
            if !seen_ids.insert(id_key) || !seen_names.insert(name_key) {
                continue;
            }
            let is_rec = recommended_pass || unsafe { handler.IsRecommended() }.is_ok();
            let mut icon_path_ptr = PWSTR::null();
            let mut icon_index = 0i32;
            let icon_path = unsafe { handler.GetIconLocation(&mut icon_path_ptr, &mut icon_index) }
                .ok()
                .map(|()| take_com_pwstr(icon_path_ptr))
                .filter(|s| !s.is_empty());
            out.push(OpenWithApp {
                id,
                name: display_name,
                recommended: is_rec,
                icon_path,
                icon_index,
            });
            if out.len() >= limit {
                break;
            }
        }
    }
}

/// Queries associated applications for `path` using Windows Shell `SHAssocEnumHandlers` on STA.
pub(super) fn query_open_with_apps_sta(path: &Path) -> io::Result<Vec<OpenWithApp>> {
    let check_path = if needs_extended_prefix(path) {
        to_extended_win32_path(path)
    } else {
        path.to_path_buf()
    };
    if check_path.is_dir() {
        return Ok(Vec::new());
    }
    let Some(ext_wide) = extension_with_dot_wide(path) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();
    collect_assoc_handlers(
        &ext_wide,
        ASSOC_FILTER_RECOMMENDED,
        true,
        &mut seen_ids,
        &mut seen_names,
        &mut out,
        12,
    );
    if out.len() < 8 {
        collect_assoc_handlers(
            &ext_wide,
            ASSOC_FILTER_NONE,
            false,
            &mut seen_ids,
            &mut seen_names,
            &mut out,
            12,
        );
    }
    Ok(out)
}

/// Opens `path` using a specific associated handler (`handler_id` from [`query_open_with_apps_sta`]).
pub(super) fn open_with_app_sta(path: &Path, handler_id: &str) -> io::Result<()> {
    let wide_file = to_wide_nul(path);
    if let Some(ext_wide) = extension_with_dot_wide(path) {
        // SAFETY: STA thread with COM initialized; `wide_file` and `ext_wide` are NUL-terminated.
        if let Ok(item) =
            (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide_file.as_ptr()), None) })
            && let Ok(data_obj) = (unsafe { item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject) })
        {
            for filter in [ASSOC_FILTER_RECOMMENDED, ASSOC_FILTER_NONE] {
                let Ok(enumerator) =
                    (unsafe { SHAssocEnumHandlers(PCWSTR(ext_wide.as_ptr()), filter) })
                else {
                    continue;
                };
                let mut batch: [Option<IAssocHandler>; 8] = Default::default();
                loop {
                    let mut fetched = 0u32;
                    let hr = unsafe { enumerator.Next(&mut batch, Some(&mut fetched)) };
                    if hr.is_err() || fetched == 0 {
                        break;
                    }
                    for slot in batch.iter_mut().take(fetched as usize) {
                        let Some(handler) = slot.take() else {
                            continue;
                        };
                        let id = unsafe { handler.GetName() }
                            .map(take_com_pwstr)
                            .unwrap_or_default();
                        if id.eq_ignore_ascii_case(handler_id) {
                            return unsafe { handler.Invoke(&data_obj) }
                                .map_err(|e| io::Error::other(format!("IAssocHandler::Invoke failed: {e}")));
                        }
                    }
                }
            }
        }
    }
    // Fallback for direct executable path handlers.
    let exe_path = Path::new(handler_id);
    if exe_path.is_file() {
        let launch_arg = if needs_extended_prefix(path) {
            to_extended_win32_path(path)
        } else {
            path.to_path_buf()
        };
        Command::new(exe_path).arg(launch_arg).spawn()?;
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("associated handler not found: {handler_id}"),
    ))
}

/// Shows the native Windows Properties dialog for `path` (`verb = "properties"`).
pub(super) fn show_properties_sta(path: &Path) -> io::Result<()> {
    shell_execute_verb(path, "properties", SEE_MASK_INVOKEIDLIST)
}

/// Launches the requested terminal pointing at `dir` (`wt.exe`, `powershell.exe`, or `cmd.exe`).
pub fn open_in_terminal(dir: &Path, terminal: TerminalKind) -> io::Result<()> {
    let check_dir = if needs_extended_prefix(dir) {
        to_extended_win32_path(dir)
    } else {
        dir.to_path_buf()
    };
    let target_dir = if check_dir.is_dir() {
        dir
    } else {
        dir.parent().unwrap_or(dir)
    };

    match terminal {
        TerminalKind::WindowsTerminal => {
            let wt = Command::new("wt.exe")
                .arg("-d")
                .arg(target_dir)
                .spawn();
            match wt {
                Ok(_) => Ok(()),
                Err(_) => launch_powershell(target_dir),
            }
        }
        TerminalKind::PowerShell => launch_powershell(target_dir),
        TerminalKind::Cmd => {
            Command::new("cmd.exe")
                .current_dir(target_dir)
                .args(["/K"])
                .spawn()?;
            Ok(())
        }
    }
}

fn launch_powershell(dir: &Path) -> io::Result<()> {
    Command::new("powershell.exe")
        .current_dir(dir)
        .args(["-NoExit"])
        .spawn()?;
    Ok(())
}

pub(super) fn eject_disk_sta(path: &Path) -> io::Result<()> {
    if path.parent().is_some() || !path.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Expected a drive root"));
    }
    shell_execute_verb(path, "eject", SEE_MASK_INVOKEIDLIST)
}

fn shell_execute_verb(path: &Path, verb: &str, mask: u32) -> io::Result<()> {
    let wide_verb: Vec<u16> = verb.encode_utf16().chain(std::iter::once(0)).collect();
    let wide_file = to_wide_nul(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: mask,
        lpVerb: PCWSTR(wide_verb.as_ptr()),
        lpFile: PCWSTR(wide_file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };

    // SAFETY: `wide_verb` and `wide_file` remain valid for the duration of `ShellExecuteExW`.
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| io::Error::other(e.to_string()))
}

pub(super) fn to_wide_nul(path: &Path) -> Vec<u16> {
    if needs_extended_prefix(path) {
        encode_wide_extended_path(path)
    } else {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_shell_open_error_recognizes_no_assoc_and_cancel() {
        assert_eq!(
            classify_shell_open_error(0x8007_0483, 0),
            ShellOpenErrorKind::NoAssociation
        );
        assert_eq!(
            classify_shell_open_error(ERROR_NO_ASSOCIATION.0, 0),
            ShellOpenErrorKind::NoAssociation
        );
        assert_eq!(
            classify_shell_open_error(0x8000_4005, 31),
            ShellOpenErrorKind::NoAssociation
        );
        assert_eq!(
            classify_shell_open_error(0x8007_04C7, 0),
            ShellOpenErrorKind::Cancelled
        );
        assert_eq!(
            classify_shell_open_error(ERROR_CANCELLED.0, 0),
            ShellOpenErrorKind::Cancelled
        );
        assert_eq!(
            classify_shell_open_error(0x8007_0002, 2),
            ShellOpenErrorKind::Other
        );
    }
}

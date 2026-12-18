//! Default NanoFiles quick context actions plus on-demand Windows `IContextMenu` query.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CMF_EXPLORE, CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, IShellFolder, SHBindToParent,
    SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
    MFS_DISABLED, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, SW_SHOWNORMAL,
};
use windows::core::{PCSTR, PCWSTR};

use crate::model::ShellMenuItem;

use super::actions::to_wide_nul;

const CMD_ID_FIRST: u32 = 1;
const CMD_ID_LAST: u32 = 0x7FFF;
const MAX_SYSTEM_MENU_ITEMS: usize = 64;

struct PidlGuard(*mut ITEMIDLIST);

impl Drop for PidlGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: PIDL allocated by `SHParseDisplayName` must be freed via `CoTaskMemFree`.
            unsafe {
                CoTaskMemFree(Some(self.0.cast()));
            }
        }
    }
}

struct PopupMenuGuard(HMENU);

impl Drop for PopupMenuGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was created by `CreatePopupMenu`.
            unsafe {
                let _ = DestroyMenu(self.0);
            }
        }
    }
}

/// Returns the fast, crash-proof native NanoFiles quick action list for right-click menus.
#[must_use]
pub fn default_quick_actions(is_dir: bool, is_archive: bool) -> Vec<ShellMenuItem> {
    let mut items = vec![
        quick_item("open", "Open"),
        quick_item("open_with", "Open With..."),
    ];
    if is_dir {
        items.push(quick_item("open_in_terminal", "Open in Terminal"));
    }
    if is_archive {
        items.push(quick_item("extract_here", "Extract Here"));
    }
    items.push(separator());
    items.push(quick_item("copy", "Copy"));
    items.push(quick_item("cut", "Cut"));
    items.push(quick_item("rename", "Rename"));
    items.push(quick_item("compress_zip", "Compress to ZIP"));
    items.push(quick_item("add_to_shelf", "Add to Drop Shelf"));
    items.push(separator());
    items.push(quick_item("properties", "Properties"));
    items.push(quick_item("delete_to_trash", "Move to Recycle Bin"));
    items
}

/// Queries Windows Shell context menu extension items for `path` on the STA worker thread.
pub(super) fn query_system_context_menu_sta(path: &Path) -> io::Result<Vec<ShellMenuItem>> {
    let (_pidl, menu_iface) = bind_context_menu(path)?;
    // SAFETY: STA COM thread; popup menu is destroyed by `PopupMenuGuard`.
    let hmenu = unsafe { CreatePopupMenu() }.map_err(|e| io::Error::other(e.to_string()))?;
    let _menu_guard = PopupMenuGuard(hmenu);

    // SAFETY: `menu_iface` is a valid `IContextMenu` on the STA thread.
    let hr = unsafe {
        menu_iface.QueryContextMenu(hmenu, 0, CMD_ID_FIRST, CMD_ID_LAST, CMF_NORMAL | CMF_EXPLORE)
    };
    if hr.is_err() {
        return Ok(Vec::new());
    }

    // SAFETY: `hmenu` is a live popup menu handle.
    let count = unsafe { GetMenuItemCount(Some(hmenu)) };
    if count <= 0 {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    let limit = (count as usize).min(MAX_SYSTEM_MENU_ITEMS);
    for idx in 0..limit {
        let mut text_buf = [0u16; 256];
        let mut info = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_ID | MIIM_FTYPE | MIIM_STATE | MIIM_STRING,
            dwTypeData: windows::core::PWSTR(text_buf.as_mut_ptr()),
            cch: text_buf.len() as u32,
            ..Default::default()
        };
        // SAFETY: `info` points to stack buffer `text_buf` with accurate `cch`.
        let ok = unsafe { GetMenuItemInfoW(hmenu, idx as u32, true, &mut info) };
        if ok.is_err() {
            continue;
        }
        if (info.fType & MFT_SEPARATOR) == MFT_SEPARATOR {
            out.push(ShellMenuItem {
                id: format!("sys-sep-{idx}"),
                label: String::new(),
                command_id: None,
                is_separator: true,
                enabled: false,
                is_system_extension: true,
            });
            continue;
        }
        let len = (info.cch as usize).min(text_buf.len());
        let label = OsString::from_wide(&text_buf[..len])
            .to_string_lossy()
            .replace('&', "")
            .trim()
            .to_string();
        if label.is_empty() {
            continue;
        }
        let cmd = info.wID.checked_sub(CMD_ID_FIRST);
        out.push(ShellMenuItem {
            id: format!("sys-cmd-{}", info.wID),
            label,
            command_id: cmd,
            is_separator: false,
            enabled: (info.fState & MFS_DISABLED) != MFS_DISABLED,
            is_system_extension: true,
        });
    }
    Ok(out)
}

/// Invokes a Windows Shell context menu command offset previously queried on the STA thread.
pub(super) fn invoke_system_context_menu_sta(path: &Path, command_id: u32) -> io::Result<()> {
    let (_pidl, menu_iface) = bind_context_menu(path)?;
    // SAFETY: STA COM thread; popup menu is destroyed by `PopupMenuGuard`.
    let hmenu = unsafe { CreatePopupMenu() }.map_err(|e| io::Error::other(e.to_string()))?;
    let _menu_guard = PopupMenuGuard(hmenu);

    // SAFETY: `QueryContextMenu` initializes the command ID mapping before `InvokeCommand`.
    unsafe {
        let _ = menu_iface.QueryContextMenu(
            hmenu,
            0,
            CMD_ID_FIRST,
            CMD_ID_LAST,
            CMF_NORMAL | CMF_EXPLORE,
        );
        let invoke = CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            lpVerb: PCSTR(command_id as usize as *const u8),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        menu_iface
            .InvokeCommand(&invoke)
            .map_err(|e| io::Error::other(e.to_string()))
    }
}

fn bind_context_menu(path: &Path) -> io::Result<(PidlGuard, IContextMenu)> {
    let wide = to_wide_nul(path);
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated; returned `pidl` is immediately wrapped in `PidlGuard`.
    unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None) }
        .map_err(|e| io::Error::other(e.to_string()))?;
    let guard = PidlGuard(pidl);

    let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `guard.0` is a valid absolute PIDL; `child_pidl` borrows a tail pointer inside `guard.0`.
    let parent: IShellFolder = unsafe { SHBindToParent(guard.0, Some(&mut child_pidl)) }
        .map_err(|e| io::Error::other(e.to_string()))?;

    let child_arr = [child_pidl.cast_const()];
    // SAFETY: `child_arr` contains one valid child PIDL belonging to `parent`.
    let menu: IContextMenu = unsafe { parent.GetUIObjectOf(HWND::default(), &child_arr, None) }
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok((guard, menu))
}

fn quick_item(id: &str, label: &str) -> ShellMenuItem {
    ShellMenuItem {
        id: id.to_string(),
        label: label.to_string(),
        command_id: None,
        is_separator: false,
        enabled: true,
        is_system_extension: false,
    }
}

fn separator() -> ShellMenuItem {
    ShellMenuItem {
        id: "sep".to_string(),
        label: String::new(),
        command_id: None,
        is_separator: true,
        enabled: false,
        is_system_extension: false,
    }
}

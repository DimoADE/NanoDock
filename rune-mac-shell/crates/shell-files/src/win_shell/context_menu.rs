//! Default NanoFiles quick context actions, recursive Windows `IContextMenu` enumeration,
//! cached command invocation, and native `TrackPopupMenuEx` fallback.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::Once;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CMF_EXPLORE, CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, IContextMenu2, IContextMenu3,
    IShellFolder, SHBindToParent, SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, GWLP_USERDATA,
    GetMenuItemCount, GetMenuItemInfoW, GetWindowLongPtrW, HMENU, MENUITEMINFOW, MFS_DISABLED,
    MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, PostMessageW,
    RegisterClassW, SW_SHOWNORMAL, SetForegroundWindow, SetWindowLongPtrW, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN, TrackPopupMenuEx, WM_DRAWITEM, WM_INITMENUPOPUP,
    WM_MEASUREITEM, WM_MENUCHAR, WM_NULL, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Interface, PCSTR, PCWSTR, PWSTR};

use crate::model::ShellMenuItem;

use super::actions::to_wide_nul;

const CMD_ID_FIRST: u32 = 1;
const CMD_ID_LAST: u32 = 0x7FFF;
const MAX_SYSTEM_MENU_ITEMS: usize = 128;
const MAX_SUBMENU_DEPTH: usize = 3;

const NATIVE_MENU_CLASS_WIDE: &[u16] = &[
    b'N' as u16, b'a' as u16, b'n' as u16, b'o' as u16, b'F' as u16, b'i' as u16, b'l' as u16,
    b'e' as u16, b's' as u16, b'N' as u16, b'a' as u16, b't' as u16, b'i' as u16, b'v' as u16,
    b'e' as u16, b'M' as u16, b'e' as u16, b'n' as u16, b'u' as u16, 0,
];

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

struct HiddenMenuWindowGuard(HWND);

impl HiddenMenuWindowGuard {
    fn create(x_px: i32, y_px: i32) -> io::Result<Self> {
        static REGISTER_ONCE: Once = Once::new();
        let class_name = PCWSTR(NATIVE_MENU_CLASS_WIDE.as_ptr());
        REGISTER_ONCE.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(native_menu_wnd_proc),
                hInstance: HINSTANCE::default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            // SAFETY: `NATIVE_MENU_CLASS_WIDE` has `'static` lifetime and is NUL-terminated.
            unsafe {
                let _ = RegisterClassW(&wc);
            }
        });
        // SAFETY: Lightweight hidden popup owner window created on the STA thread for
        // `TrackPopupMenuEx`; destroyed deterministically on `Drop`.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name,
                PCWSTR::null(),
                WS_POPUP,
                x_px,
                y_px,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|e| io::Error::other(format!("CreateWindowExW failed: {e}")))?;
        Ok(Self(hwnd))
    }
}

impl Drop for HiddenMenuWindowGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Detaches any transient `GWLP_USERDATA` pointer before destroying `self.0`.
            unsafe {
                SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

struct MenuMsgHost {
    cm2: Option<IContextMenu2>,
    cm3: Option<IContextMenu3>,
}

struct MenuMsgHostBinding {
    hwnd: HWND,
}

impl MenuMsgHostBinding {
    fn attach(hwnd: HWND, host: &MenuMsgHost) -> Self {
        // SAFETY: `host` lives on the stack for the entire lifetime of `Self`, which clears
        // `GWLP_USERDATA` in `Drop` before `host` goes out of scope.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&raw const *host) as isize);
        }
        Self { hwnd }
    }
}

impl Drop for MenuMsgHostBinding {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            // SAFETY: Clears the stack pointer stored in `GWLP_USERDATA` before unwinding.
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            }
        }
    }
}

unsafe extern "system" fn native_menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(
        msg,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    ) {
        // SAFETY: `GWLP_USERDATA` holds either 0 or a valid `&MenuMsgHost` attached during
        // `TrackPopupMenuEx` on this STA thread.
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const MenuMsgHost;
        if !ptr.is_null() {
            let host = unsafe { &*ptr };
            if let Some(cm3) = host.cm3.as_ref() {
                let mut lresult = LRESULT(0);
                if unsafe { cm3.HandleMenuMsg2(msg, wparam, lparam, Some(&raw mut lresult)) }
                    .is_ok()
                {
                    return lresult;
                }
            } else if msg != WM_MENUCHAR
                && let Some(cm2) = host.cm2.as_ref()
                && unsafe { cm2.HandleMenuMsg(msg, wparam, lparam) }.is_ok()
            {
                return LRESULT(0);
            }
        }
    }
    // SAFETY: Standard Win32 default window procedure fallback.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// STA-local cached `IContextMenu` session so invoking a command reuses the exact menu instance
/// queried when the context menu opened (eliminating dynamic command-ID offset drift).
///
/// Field drop order is significant: `_hmenu` and `menu_iface` drop before `_pidl`.
pub(super) struct CachedContextMenu {
    path: PathBuf,
    _hmenu: PopupMenuGuard,
    menu_iface: IContextMenu,
    _pidl: PidlGuard,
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

/// Queries Windows Shell context menu extension items (including cascading submenus) for `path`
/// on the STA worker thread, caching the live `IContextMenu` session in `cache`.
pub(super) fn query_system_context_menu_sta(
    path: &Path,
    cache: &mut Option<CachedContextMenu>,
) -> io::Result<Vec<ShellMenuItem>> {
    *cache = None;
    let (pidl, menu_iface) = bind_context_menu(path)?;
    // SAFETY: STA COM thread; popup menu is destroyed by `PopupMenuGuard`.
    let hmenu = unsafe { CreatePopupMenu() }.map_err(|e| {
        eprintln!(
            "[shell-files] CreatePopupMenu failed for '{}': {e}",
            path.display()
        );
        io::Error::other(e.to_string())
    })?;
    let menu_guard = PopupMenuGuard(hmenu);

    // SAFETY: `menu_iface` is a valid `IContextMenu` on the STA thread.
    let hr = unsafe {
        menu_iface.QueryContextMenu(hmenu, 0, CMD_ID_FIRST, CMD_ID_LAST, CMF_NORMAL | CMF_EXPLORE)
    };
    if hr.is_err() {
        eprintln!(
            "[shell-files] QueryContextMenu failed for '{}': HRESULT(0x{:08X})",
            path.display(),
            hr.0 as u32
        );
        return Ok(Vec::new());
    }

    let cm2 = menu_iface.cast::<IContextMenu2>().ok();
    let cm3 = menu_iface.cast::<IContextMenu3>().ok();
    let mut collect_ctx = CollectCtx {
        cm2: cm2.as_ref(),
        cm3: cm3.as_ref(),
        visited: HashSet::new(),
        total_items: 0,
    };
    let raw = collect_hmenu_items(hmenu, 0, &[], &mut collect_ctx);
    let cleaned = clean_menu_separators(raw);

    *cache = Some(CachedContextMenu {
        path: path.to_path_buf(),
        _hmenu: menu_guard,
        menu_iface,
        _pidl: pidl,
    });
    Ok(cleaned)
}

/// Invokes a Windows Shell context menu command offset previously queried on the STA thread.
///
/// Prefers the cached `IContextMenu` session for `path` to prevent command-offset drift on dynamic
/// shell extensions, falling back to a fresh bind + `QueryContextMenu` when the cache is cold.
pub(super) fn invoke_system_context_menu_sta(
    path: &Path,
    command_id: u32,
    cache: &mut Option<CachedContextMenu>,
) -> io::Result<()> {
    if let Some(cached) = cache.take()
        && paths_equal_ci(&cached.path, path)
    {
        return invoke_command_on_iface(&cached.menu_iface, path, command_id);
    }

    let (_pidl, menu_iface) = bind_context_menu(path)?;
    // SAFETY: STA COM thread; popup menu is destroyed by `PopupMenuGuard`.
    let hmenu = unsafe { CreatePopupMenu() }.map_err(|e| io::Error::other(e.to_string()))?;
    let _menu_guard = PopupMenuGuard(hmenu);

    // SAFETY: `QueryContextMenu` initializes the command ID mapping before `InvokeCommand`.
    let hr = unsafe {
        menu_iface.QueryContextMenu(hmenu, 0, CMD_ID_FIRST, CMD_ID_LAST, CMF_NORMAL | CMF_EXPLORE)
    };
    if hr.is_err() {
        eprintln!(
            "[shell-files] QueryContextMenu (invoke fallback) failed for '{}': HRESULT(0x{:08X})",
            path.display(),
            hr.0 as u32
        );
        return Err(io::Error::other(format!(
            "QueryContextMenu failed: HRESULT(0x{:08X})",
            hr.0 as u32
        )));
    }
    invoke_command_on_iface(&menu_iface, path, command_id)
}

/// Displays the full native Windows Shell context menu via `TrackPopupMenuEx` at physical screen
/// coordinates `(screen_x_px, screen_y_px)` on the STA worker thread, forwarding `IContextMenu2` /
/// `IContextMenu3` messages through a temporary STA-owned hidden window.
///
/// Returns `Ok(true)` if the user selected and invoked a command, or `Ok(false)` if dismissed.
pub(super) fn show_native_context_menu_sta(
    path: &Path,
    screen_x_px: i32,
    screen_y_px: i32,
    cache: &mut Option<CachedContextMenu>,
) -> io::Result<bool> {
    *cache = None;
    let (_pidl, menu_iface) = bind_context_menu(path)?;
    // SAFETY: STA COM thread; popup menu is destroyed by `PopupMenuGuard`.
    let hmenu = unsafe { CreatePopupMenu() }.map_err(|e| io::Error::other(e.to_string()))?;
    let _menu_guard = PopupMenuGuard(hmenu);

    // SAFETY: `menu_iface` is a valid `IContextMenu` on the STA thread.
    let hr = unsafe {
        menu_iface.QueryContextMenu(hmenu, 0, CMD_ID_FIRST, CMD_ID_LAST, CMF_NORMAL | CMF_EXPLORE)
    };
    if hr.is_err() {
        eprintln!(
            "[shell-files] QueryContextMenu (native popup) failed for '{}': HRESULT(0x{:08X})",
            path.display(),
            hr.0 as u32
        );
        return Err(io::Error::other(format!(
            "QueryContextMenu failed: HRESULT(0x{:08X})",
            hr.0 as u32
        )));
    }

    let owner = HiddenMenuWindowGuard::create(screen_x_px, screen_y_px)?;
    let msg_host = MenuMsgHost {
        cm2: menu_iface.cast::<IContextMenu2>().ok(),
        cm3: menu_iface.cast::<IContextMenu3>().ok(),
    };
    let selected_cmd = {
        let _binding = MenuMsgHostBinding::attach(owner.0, &msg_host);
        let flags = (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN).0;
        // SAFETY: `owner.0` belongs to this STA thread; `SetForegroundWindow` before and
        // `PostMessageW(WM_NULL)` after follow Win32 KB135788 so outside clicks dismiss cleanly.
        let selected = unsafe {
            let _ = SetForegroundWindow(owner.0);
            let chosen = TrackPopupMenuEx(hmenu, flags, screen_x_px, screen_y_px, owner.0, None);
            let _ = PostMessageW(Some(owner.0), WM_NULL, WPARAM(0), LPARAM(0));
            chosen
        };
        selected.0
    };

    if selected_cmd <= 0 {
        return Ok(false);
    }
    let cmd_u32 = selected_cmd as u32;
    if let Some(offset) = cmd_u32.checked_sub(CMD_ID_FIRST) {
        invoke_command_on_iface(&menu_iface, path, offset)?;
        return Ok(true);
    }
    Ok(false)
}

fn invoke_command_on_iface(
    menu_iface: &IContextMenu,
    path: &Path,
    command_offset: u32,
) -> io::Result<()> {
    let invoke = CMINVOKECOMMANDINFO {
        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
        // Use a null owner HWND rather than a transient hidden popup window so modeless / async
        // extension dialogs (WinRAR, TortoiseSVN, Properties) outlive this call cleanly.
        hwnd: HWND::default(),
        lpVerb: PCSTR(command_offset as usize as *const u8),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `menu_iface` is initialized by `QueryContextMenu` on the current STA thread.
    unsafe { menu_iface.InvokeCommand(&invoke) }.map_err(|e| {
        eprintln!(
            "[shell-files] InvokeCommand(offset={command_offset}) failed for '{}': {e}",
            path.display()
        );
        io::Error::other(e.to_string())
    })
}

fn init_lazy_submenu(
    sub_hmenu: HMENU,
    item_idx: usize,
    cm2: Option<&IContextMenu2>,
    cm3: Option<&IContextMenu3>,
) {
    let wparam = WPARAM(sub_hmenu.0 as usize);
    let lparam = LPARAM((item_idx as u16) as isize);
    if let Some(iface) = cm3 {
        // SAFETY: Notifies shell extensions (e.g. TortoiseSVN) that lazily populate submenus.
        let _ = unsafe { iface.HandleMenuMsg2(WM_INITMENUPOPUP, wparam, lparam, None) };
    } else if let Some(iface) = cm2 {
        // SAFETY: Fallback `IContextMenu2` notification for lazy submenu population.
        let _ = unsafe { iface.HandleMenuMsg(WM_INITMENUPOPUP, wparam, lparam) };
    }
}

struct CollectCtx<'a> {
    cm2: Option<&'a IContextMenu2>,
    cm3: Option<&'a IContextMenu3>,
    visited: HashSet<usize>,
    total_items: usize,
}

enum RawMenuItem {
    Separator,
    Entry {
        label: String,
        enabled: bool,
        command_id: Option<u32>,
        w_id: u32,
        submenu: Option<HMENU>,
    },
}

fn read_menu_item_info(hmenu: HMENU, idx: usize) -> Option<RawMenuItem> {
    let mut text_buf = [0u16; 256];
    let mut info = MENUITEMINFOW {
        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_ID | MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
        dwTypeData: PWSTR(text_buf.as_mut_ptr()),
        cch: text_buf.len() as u32,
        ..Default::default()
    };
    // SAFETY: `info` points to stack buffer `text_buf` with accurate `cch`.
    if unsafe { GetMenuItemInfoW(hmenu, idx as u32, true, &mut info) }.is_err() {
        return None;
    }
    if (info.fType & MFT_SEPARATOR) == MFT_SEPARATOR {
        return Some(RawMenuItem::Separator);
    }
    let len = (info.cch as usize).min(text_buf.len());
    let raw_label = OsString::from_wide(&text_buf[..len])
        .to_string_lossy()
        .into_owned();
    let label = sanitize_menu_label(&raw_label);
    if label.is_empty() {
        return None;
    }
    Some(RawMenuItem::Entry {
        label,
        enabled: (info.fState & MFS_DISABLED).0 == 0,
        command_id: info.wID.checked_sub(CMD_ID_FIRST),
        w_id: info.wID,
        submenu: (!info.hSubMenu.is_invalid()).then_some(info.hSubMenu),
    })
}

fn collect_hmenu_items(
    hmenu: HMENU,
    depth: usize,
    ancestor_path: &[String],
    ctx: &mut CollectCtx<'_>,
) -> Vec<ShellMenuItem> {
    if hmenu.is_invalid()
        || depth > MAX_SUBMENU_DEPTH
        || ctx.total_items >= MAX_SYSTEM_MENU_ITEMS
        || !ctx.visited.insert(hmenu.0 as usize)
    {
        return Vec::new();
    }
    // SAFETY: `hmenu` is a live menu handle validated above.
    let count = unsafe { GetMenuItemCount(Some(hmenu)) };
    if count <= 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    for idx in 0..(count as usize) {
        if ctx.total_items >= MAX_SYSTEM_MENU_ITEMS {
            break;
        }
        let Some(entry) = read_menu_item_info(hmenu, idx) else {
            continue;
        };
        match entry {
            RawMenuItem::Separator => out.push(ShellMenuItem {
                id: format!("sys-sep-{depth}-{idx}"),
                label: String::new(),
                command_id: None,
                is_separator: true,
                enabled: false,
                is_system_extension: true,
                submenu_path: ancestor_path.to_vec(),
                children: Vec::new(),
            }),
            RawMenuItem::Entry {
                label,
                enabled,
                submenu: Some(sub_hmenu),
                ..
            } => {
                if depth < MAX_SUBMENU_DEPTH && ctx.total_items < MAX_SYSTEM_MENU_ITEMS {
                    init_lazy_submenu(sub_hmenu, idx, ctx.cm2, ctx.cm3);
                    let mut child_path = ancestor_path.to_vec();
                    child_path.push(label.clone());
                    let children = collect_hmenu_items(sub_hmenu, depth + 1, &child_path, ctx);
                    if !children.is_empty() {
                        out.push(ShellMenuItem {
                            id: format!("sys-sub-{depth}-{idx}"),
                            label,
                            command_id: None,
                            is_separator: false,
                            enabled,
                            is_system_extension: true,
                            submenu_path: ancestor_path.to_vec(),
                            children,
                        });
                    }
                }
            }
            RawMenuItem::Entry {
                label,
                enabled,
                command_id,
                w_id,
                submenu: None,
            } => {
                ctx.total_items += 1;
                out.push(ShellMenuItem {
                    id: format!("sys-cmd-{w_id}"),
                    label,
                    command_id,
                    is_separator: false,
                    enabled,
                    is_system_extension: true,
                    submenu_path: ancestor_path.to_vec(),
                    children: Vec::new(),
                });
            }
        }
    }
    out
}

/// Removes Win32 mnemonic `&` prefixes while preserving escaped literal `&&` as `&`.
pub(crate) fn sanitize_menu_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            if chars.peek() == Some(&'&') {
                let _ = chars.next();
                out.push('&');
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

/// Recursively drops leading, trailing, and consecutive duplicate separators across a menu tree.
pub(crate) fn clean_menu_separators(items: Vec<ShellMenuItem>) -> Vec<ShellMenuItem> {
    let mut out = Vec::with_capacity(items.len());
    for mut item in items {
        if item.is_separator {
            if out.last().is_some_and(|prev: &ShellMenuItem| !prev.is_separator) {
                out.push(item);
            }
            continue;
        }
        if !item.children.is_empty() {
            item.children = clean_menu_separators(item.children);
            if item.children.is_empty() && item.command_id.is_none() {
                continue;
            }
        }
        out.push(item);
    }
    while out.last().is_some_and(|item| item.is_separator) {
        out.pop();
    }
    out
}

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

fn bind_context_menu(path: &Path) -> io::Result<(PidlGuard, IContextMenu)> {
    let wide = to_wide_nul(path);
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated; returned `pidl` is immediately wrapped in `PidlGuard`.
    unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None) }.map_err(|e| {
        eprintln!(
            "[shell-files] SHParseDisplayName failed for '{}': {e}",
            path.display()
        );
        io::Error::other(e.to_string())
    })?;
    let guard = PidlGuard(pidl);

    let mut child_pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: `guard.0` is a valid absolute PIDL; `child_pidl` borrows a tail pointer inside `guard.0`.
    let parent: IShellFolder = unsafe { SHBindToParent(guard.0, Some(&mut child_pidl)) }.map_err(
        |e| {
            eprintln!(
                "[shell-files] SHBindToParent failed for '{}': {e}",
                path.display()
            );
            io::Error::other(e.to_string())
        },
    )?;

    let child_arr = [child_pidl.cast_const()];
    // SAFETY: `child_arr` contains one valid child PIDL belonging to `parent`.
    let menu: IContextMenu = unsafe { parent.GetUIObjectOf(HWND::default(), &child_arr, None) }
        .map_err(|e| {
            eprintln!(
                "[shell-files] GetUIObjectOf(IContextMenu) failed for '{}': {e}",
                path.display()
            );
            io::Error::other(e.to_string())
        })?;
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
        submenu_path: Vec::new(),
        children: Vec::new(),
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
        submenu_path: Vec::new(),
        children: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, MF_DISABLED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    };

    fn wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn append_str(menu: HMENU, id: u32, label: &str, disabled: bool) {
        let w = wide_z(label);
        let flags = if disabled {
            MF_STRING | MF_DISABLED
        } else {
            MF_STRING
        };
        unsafe { AppendMenuW(menu, flags, id as usize, PCWSTR(w.as_ptr())).unwrap() };
    }

    fn append_sub(parent: HMENU, sub: HMENU, label: &str) {
        let w = wide_z(label);
        unsafe { AppendMenuW(parent, MF_POPUP, sub.0 as usize, PCWSTR(w.as_ptr())).unwrap() };
    }

    fn append_sep(menu: HMENU) {
        unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()).unwrap() };
    }

    #[test]
    fn recursive_submenu_collection_captures_nested_extensions_and_cleans_separators() {
        let root = unsafe { CreatePopupMenu().unwrap() };
        let _guard = PopupMenuGuard(root);
        append_sep(root);
        append_str(root, CMD_ID_FIRST + 10, "Open with &Code", false);
        append_sep(root);
        append_sep(root);

        let svn = unsafe { CreatePopupMenu().unwrap() };
        append_str(svn, CMD_ID_FIRST + 20, "SVN &Update", false);
        append_str(svn, CMD_ID_FIRST + 21, "SVN &Commit...", false);
        let svn_more = unsafe { CreatePopupMenu().unwrap() };
        append_str(svn_more, CMD_ID_FIRST + 22, "Clean && &Repair", false);
        append_sub(svn, svn_more, "More");
        append_sub(root, svn, "TortoiseSVN");

        let winrar = unsafe { CreatePopupMenu().unwrap() };
        append_str(winrar, CMD_ID_FIRST + 30, "&Add to archive...", false);
        append_str(winrar, CMD_ID_FIRST + 31, "Disabled Item", true);
        append_sub(root, winrar, "WinRAR");
        append_sep(root);

        let mut ctx = CollectCtx {
            cm2: None,
            cm3: None,
            visited: HashSet::new(),
            total_items: 0,
        };
        let items = clean_menu_separators(collect_hmenu_items(root, 0, &[], &mut ctx));

        assert_eq!(items.len(), 4);
        assert_eq!(items[0].label, "Open with Code");
        assert_eq!(items[0].command_id, Some(10));
        assert!(items[1].is_separator);
        assert_eq!(items[2].label, "TortoiseSVN");
        assert_eq!(items[2].children.len(), 3);
        assert_eq!(items[2].children[0].submenu_path, vec!["TortoiseSVN"]);
        assert_eq!(items[2].children[0].command_id, Some(20));
        assert_eq!(items[2].children[2].label, "More");
        assert_eq!(items[2].children[2].children[0].label, "Clean & Repair");
        assert_eq!(
            items[2].children[2].children[0].submenu_path,
            vec!["TortoiseSVN", "More"]
        );
        assert_eq!(items[3].label, "WinRAR");
        assert_eq!(items[3].children.len(), 2);
        assert!(items[3].children[0].enabled);
        assert!(!items[3].children[1].enabled);
    }

    #[test]
    fn recursive_collection_enforces_depth_and_total_item_caps() {
        // Depth cap: nesting beyond MAX_SUBMENU_DEPTH stops cleanly.
        let root = unsafe { CreatePopupMenu().unwrap() };
        let _guard = PopupMenuGuard(root);
        let mut parent = root;
        for level in 1..=6 {
            let sub = unsafe { CreatePopupMenu().unwrap() };
            append_str(sub, CMD_ID_FIRST + level, &format!("Item L{level}"), false);
            append_sub(parent, sub, &format!("Level {level}"));
            parent = sub;
        }
        let mut ctx = CollectCtx {
            cm2: None,
            cm3: None,
            visited: HashSet::new(),
            total_items: 0,
        };
        let tree = collect_hmenu_items(root, 0, &[], &mut ctx);
        assert_eq!(ctx.total_items, MAX_SUBMENU_DEPTH);
        assert_eq!(tree[0].label, "Level 1");

        // Total item cap: never exceeds MAX_SYSTEM_MENU_ITEMS.
        let wide_root = unsafe { CreatePopupMenu().unwrap() };
        let _wide_guard = PopupMenuGuard(wide_root);
        for i in 0..(MAX_SYSTEM_MENU_ITEMS as u32 + 40) {
            append_str(wide_root, CMD_ID_FIRST + i, &format!("Cmd {i}"), false);
        }
        let mut ctx2 = CollectCtx {
            cm2: None,
            cm3: None,
            visited: HashSet::new(),
            total_items: 0,
        };
        let flat = collect_hmenu_items(wide_root, 0, &[], &mut ctx2);
        assert_eq!(ctx2.total_items, MAX_SYSTEM_MENU_ITEMS);
        assert_eq!(flat.len(), MAX_SYSTEM_MENU_ITEMS);
    }

    #[test]
    fn sanitize_label_and_case_insensitive_path_matching() {
        assert_eq!(sanitize_menu_label("  &Extract Here  "), "Extract Here");
        assert_eq!(sanitize_menu_label("Copy && &Paste"), "Copy & Paste");
        assert!(paths_equal_ci(
            Path::new(r"C:\Work\Demo\"),
            Path::new("c:/work/demo")
        ));
        assert!(!paths_equal_ci(Path::new(r"C:\A"), Path::new(r"C:\B")));
    }
}

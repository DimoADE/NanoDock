//! Existing Dock OLE `IDropTarget` implementation and shared inbound OLE helper utilities.

use std::ffi::c_void;
use std::mem::{ManuallyDrop, size_of};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HWND, POINT, POINTL, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget,
    IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{PCWSTR, Ref, implement, w};

use crate::raii::OwnedStgMedium;
use crate::{Result, ShellWin32Error, utf16_slice_to_string};

use super::files_inbound::{FilesDropHandler, register_files_drop_target};

/// Drag cursor feedback effect returned by the Dock OLE drop callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropZoneEffect {
    None,
    PinItem,
    OpenApp,
    RecycleBin,
}

impl DropZoneEffect {
    /// Converts a logical Dock zone effect to Win32 `DROPEFFECT` for `DragEnter` / `DragOver`
    /// cursor feedback.
    #[inline]
    pub const fn to_dropeffect(self) -> DROPEFFECT {
        match self {
            Self::None => DROPEFFECT_NONE,
            Self::OpenApp | Self::PinItem => DROPEFFECT_COPY,
            Self::RecycleBin => DROPEFFECT_MOVE,
        }
    }

    /// Returns the final `*pdwEffect` reported from `IDropTarget::Drop`.
    ///
    /// Per the Win32 Shell OLE Optimized Move contract, when the drop target itself moves/recycles
    /// the dropped files (`SHFileOperationW(FO_DELETE | FOF_ALLOWUNDO)`), `Drop` MUST return
    /// `DROPEFFECT_NONE` (alongside `CFSTR_PERFORMEDDROPEFFECT = DROPEFFECT_NONE`) so `Explorer.exe`
    /// does not perform an unoptimized source `DeleteFile` that races with or bypasses `$Recycle.Bin`.
    #[inline]
    pub const fn to_drop_completion_effect(self) -> DROPEFFECT {
        match self {
            Self::None | Self::RecycleBin => DROPEFFECT_NONE,
            Self::OpenApp | Self::PinItem => DROPEFFECT_COPY,
        }
    }
}

/// Keep the original launch path so shortcut arguments and URL associations
/// survive pinning. Directories are stored independently in settings.
pub enum DroppedPin {
    App(crate::PinnedShortcut),
    Folder(PathBuf),
}

pub fn resolve_dropped_pin(path: &Path) -> Option<DroppedPin> {
    if !path.is_absolute() {
        return None;
    }
    let metadata = path.metadata().ok()?;
    if metadata.is_dir() {
        return Some(DroppedPin::Folder(path.to_owned()));
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !metadata.is_file() || !matches!(ext.as_str(), "exe" | "lnk" | "url") {
        return None;
    }
    let meta = crate::resolve_shortcut_target_meta(path);
    let exe_path = if ext == "exe" {
        Some(path.to_owned())
    } else {
        meta.exe_path
    };
    let mut app_id = meta
        .aumid
        .as_deref()
        .map(crate::window_tracker::normalize_app_id)
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| crate::normalize_path_key(exe_path.as_deref().unwrap_or(path)));
    if let Some(profile) = &meta.profile_directory {
        app_id.push_str("::profile=");
        app_id.push_str(profile);
    }
    Some(DroppedPin::App(crate::PinnedShortcut {
        app_id,
        title: path.file_stem()?.to_string_lossy().into_owned(),
        launch_path: path.to_owned(),
        exe_path,
        profile_directory: meta.profile_directory,
    }))
}

/// Event delivered synchronously on the Dock UI thread by [`OleDropTargetGuard`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropTargetEvent {
    DragEnter {
        client_x_px: i32,
        client_y_px: i32,
    },
    DragOver {
        client_x_px: i32,
        client_y_px: i32,
    },
    DragLeave,
    Drop {
        client_x_px: i32,
        client_y_px: i32,
        files: Vec<PathBuf>,
    },
}

/// Callback deciding the visual highlight & `DROPEFFECT` for an active OLE file drag over Dock.
pub type DropTargetHandler = Arc<dyn Fn(DropTargetEvent) -> DropZoneEffect + Send + Sync>;

pub(super) fn cf_hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

pub(super) fn has_hdrop_data(data: Option<&IDataObject>) -> bool {
    let Some(data) = data else {
        return false;
    };
    let fmt = cf_hdrop_format();
    unsafe { data.QueryGetData(&fmt) }.is_ok()
}

fn set_data_object_dword(data: &IDataObject, format_name: PCWSTR, value: u32) {
    let cf = unsafe { RegisterClipboardFormatW(format_name) };
    if cf == 0 || cf > u32::from(u16::MAX) {
        return;
    }
    let Ok(hglobal) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>()) }) else {
        return;
    };
    if hglobal.is_invalid() {
        return;
    }
    let mut medium_guard = OwnedStgMedium(STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: hglobal },
        pUnkForRelease: ManuallyDrop::new(None),
    });
    let ptr = unsafe { GlobalLock(hglobal) } as *mut u32;
    if ptr.is_null() {
        return;
    }
    unsafe {
        ptr.write_unaligned(value);
        let _ = GlobalUnlock(hglobal);
    }
    let fmt = FORMATETC {
        cfFormat: cf as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // With `fRelease = true`, `IDataObject::SetData` takes ownership of `medium` on `Ok(())`;
    // defuse the guard on success, otherwise `Drop` calls `ReleaseStgMedium` automatically.
    if unsafe { data.SetData(&fmt, &medium_guard.0, true) }.is_ok() {
        medium_guard.defuse();
    }
}

/// Marks an OLE Optimized Move on `data` (`CFSTR_PERFORMEDDROPEFFECT = DROPEFFECT_NONE` and
/// `CFSTR_LOGICALPERFORMEDDROPEFFECT = DROPEFFECT_MOVE`) so `Explorer.exe` knows the logical move
/// succeeded without deleting the original files before the drop target moves/recycles them.
pub(super) fn mark_optimized_move_performed(data: Option<&IDataObject>) {
    let Some(data) = data else {
        return;
    };
    set_data_object_dword(data, w!("Performed DropEffect"), DROPEFFECT_NONE.0);
    set_data_object_dword(data, w!("Logical Performed DropEffect"), DROPEFFECT_MOVE.0);
}

pub(super) fn extract_dropped_files(data: Option<&IDataObject>) -> Vec<PathBuf> {
    let Some(data) = data else {
        return Vec::new();
    };
    let fmt = cf_hdrop_format();
    let mut out = Vec::new();
    unsafe {
        let Ok(medium) = data.GetData(&fmt) else {
            return out;
        };
        let medium = OwnedStgMedium(medium);
        if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return out;
        }
        let hdrop = HDROP(medium.0.u.hGlobal.0);
        if !hdrop.0.is_null() {
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for idx in 0..count {
                let len = DragQueryFileW(hdrop, idx, None) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                let copied = DragQueryFileW(hdrop, idx, Some(&mut buf)) as usize;
                if copied > 0 {
                    let s = utf16_slice_to_string(&buf[..copied.min(buf.len())]);
                    if !s.is_empty() {
                        out.push(PathBuf::from(s));
                    }
                }
            }
        }
    }
    out
}

pub(super) fn screen_point_to_client_px(hwnd: isize, pt: &POINTL) -> (i32, i32) {
    let mut p = POINT { x: pt.x, y: pt.y };
    if hwnd != 0 {
        let hwnd_win = HWND(hwnd as *mut c_void);
        if unsafe { IsWindow(Some(hwnd_win)) }.as_bool() {
            unsafe {
                let _ = ScreenToClient(hwnd_win, &mut p);
            }
        }
    }
    (p.x, p.y)
}

#[implement(IDropTarget)]
pub(super) struct DockOleDropTarget {
    pub(super) hwnd: isize,
    pub(super) has_files: AtomicBool,
    pub(super) handler: DropTargetHandler,
}

impl IDropTarget_Impl for DockOleDropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _key_state: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let mapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let has_files = has_hdrop_data(data.as_ref());
            self.has_files.store(has_files, Ordering::Release);
            if has_files {
                let (client_x_px, client_y_px) = screen_point_to_client_px(self.hwnd, pt);
                (self.handler)(DropTargetEvent::DragEnter {
                    client_x_px,
                    client_y_px,
                })
            } else {
                let _ = (self.handler)(DropTargetEvent::DragLeave);
                DropZoneEffect::None
            }
        }))
        .unwrap_or(DropZoneEffect::None);
        if !effect.is_null() {
            unsafe {
                *effect = mapped.to_dropeffect();
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _key_state: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let mapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let has_files = self.has_files.load(Ordering::Acquire);
            if has_files {
                let (client_x_px, client_y_px) = screen_point_to_client_px(self.hwnd, pt);
                (self.handler)(DropTargetEvent::DragOver {
                    client_x_px,
                    client_y_px,
                })
            } else {
                DropZoneEffect::None
            }
        }))
        .unwrap_or(DropZoneEffect::None);
        if !effect.is_null() {
            unsafe {
                *effect = mapped.to_dropeffect();
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.has_files.store(false, Ordering::Release);
            let _ = (self.handler)(DropTargetEvent::DragLeave);
        }));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _key_state: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let mapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let was_files = self.has_files.swap(false, Ordering::AcqRel);
            let files = if was_files || has_hdrop_data(data.as_ref()) {
                extract_dropped_files(data.as_ref())
            } else {
                Vec::new()
            };
            let mapped = if !files.is_empty() {
                let (client_x_px, client_y_px) = screen_point_to_client_px(self.hwnd, pt);
                (self.handler)(DropTargetEvent::Drop {
                    client_x_px,
                    client_y_px,
                    files,
                })
            } else {
                let _ = (self.handler)(DropTargetEvent::DragLeave);
                DropZoneEffect::None
            };
            if mapped == DropZoneEffect::RecycleBin {
                mark_optimized_move_performed(data.as_ref());
            }
            mapped
        }))
        .unwrap_or(DropZoneEffect::None);
        if !effect.is_null() {
            unsafe {
                *effect = mapped.to_drop_completion_effect();
            }
        }
        Ok(())
    }
}

/// RAII OLE Single-Threaded Apartment (STA) guard for a UI thread.
///
/// Claims the thread's COM/OLE apartment early so GPU/DX12 drivers or child libraries cannot
/// switch an uninitialized thread to MTA (`COINIT_MULTITHREADED`), and pairs `OleUninitialize()`
/// strictly when `OleInitialize(None)` incremented the thread's OLE reference count.
pub struct OleThreadGuard {
    ole_initialized: bool,
}

impl OleThreadGuard {
    /// Initializes OLE STA on the calling thread (`OleInitialize(None)`).
    pub fn init() -> Result<Self> {
        match unsafe { OleInitialize(None) } {
            Ok(()) => Ok(Self {
                ole_initialized: true,
            }),
            Err(err) if err.code() == RPC_E_CHANGED_MODE => Err(ShellWin32Error::win32(
                "OleInitialize(RPC_E_CHANGED_MODE)",
                err,
            )),
            Err(err) => Err(ShellWin32Error::win32("OleInitialize", err)),
        }
    }
}

impl Drop for OleThreadGuard {
    fn drop(&mut self) {
        if self.ole_initialized {
            unsafe {
                OleUninitialize();
            }
            self.ole_initialized = false;
        }
    }
}

/// RAII registration guard owning an OLE `IDropTarget` bound to a live `HWND`.
///
/// Calls `RevokeDragDrop(hwnd)` strictly before `_ole` drops (`OleUninitialize()`) so Window
/// teardown never leaks COM references.
pub struct OleDropTargetGuard {
    hwnd: isize,
    _ole: OleThreadGuard,
}

impl OleDropTargetGuard {
    /// Registers an OLE `CF_HDROP` `IDropTarget` on `hwnd` (must run on the window's STA thread).
    pub fn register(hwnd: isize, handler: DropTargetHandler) -> Result<Self> {
        let target: IDropTarget = DockOleDropTarget {
            hwnd,
            has_files: AtomicBool::new(false),
            handler,
        }
        .into();
        Self::register_com_target(hwnd, target)
    }

    /// Registers a NanoFiles OLE `CF_HDROP` `IDropTarget` delivering modifier key state
    /// (`Ctrl` / `Shift` / `Alt`) and allowed `DROPEFFECT` flags on every drag callback.
    pub fn register_with_modifiers(hwnd: isize, handler: FilesDropHandler) -> Result<Self> {
        register_files_drop_target(hwnd, handler)
    }

    pub(super) fn register_com_target(hwnd: isize, target: IDropTarget) -> Result<Self> {
        if hwnd == 0 {
            return Err(ShellWin32Error::InvalidState(
                "OleDropTargetGuard::register hwnd cannot be 0".into(),
            ));
        }
        let hwnd_win = HWND(hwnd as *mut c_void);
        if !unsafe { IsWindow(Some(hwnd_win)) }.as_bool() {
            return Err(ShellWin32Error::InvalidState(
                "OleDropTargetGuard::register target is not a live HWND".into(),
            ));
        }

        let ole = OleThreadGuard::init()?;
        let guard = Self { hwnd, _ole: ole };

        if let Err(first_err) = unsafe { RegisterDragDrop(hwnd_win, &target) } {
            // If Rune's default `DropTarget` was installed first on frame 1, revoke it and take
            // ownership so custom cursor feedback and modifier-aware handling work reliably.
            unsafe {
                let _ = RevokeDragDrop(hwnd_win);
            }
            if let Err(retry_err) = unsafe { RegisterDragDrop(hwnd_win, &target) } {
                drop(guard);
                return Err(ShellWin32Error::win32(
                    "RegisterDragDrop",
                    format!("{first_err} (retry: {retry_err})"),
                ));
            }
        }

        Ok(guard)
    }
}

impl Drop for OleDropTargetGuard {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            let hwnd_win = HWND(self.hwnd as *mut c_void);
            if unsafe { IsWindow(Some(hwnd_win)) }.as_bool() {
                unsafe {
                    let _ = RevokeDragDrop(hwnd_win);
                }
            }
            self.hwnd = 0;
        }
    }
}

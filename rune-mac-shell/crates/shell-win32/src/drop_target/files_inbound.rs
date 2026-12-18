//! Modifier-aware OLE `IDropTarget` for NanoFiles windows (supporting Copy/Move/Link feedback
//! based on `Ctrl` / `Shift` / `Alt` modifier keys without breaking Dock's `DropTargetEvent`).

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{POINTL, S_OK};
use windows::Win32::System::Com::{
    CoTaskMemFree, DATADIR_GET, FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, MK_ALT,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::HDROP;
use windows::core::{Ref, implement};

use crate::Result;
use crate::raii::OwnedStgMedium;
use super::virtual_files;

use super::clipboard_files::{
    parse_existing_file_paths_from_text, read_hdrop_paths, read_hglobal_unicode_text,
};
use super::dock_inbound::{
    OleDropTargetGuard, cf_hdrop_format, mark_optimized_move_performed, screen_point_to_client_px,
};

/// Keyboard modifier state captured from Win32 `grfKeyState` during OLE drag-and-drop callbacks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DropKeyState {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl DropKeyState {
    /// Decodes `Ctrl`, `Shift`, and `Alt` modifier bits from Win32 `MODIFIERKEYS_FLAGS`.
    #[inline]
    pub const fn from_modifier_flags(flags: MODIFIERKEYS_FLAGS) -> Self {
        Self {
            ctrl: (flags.0 & MK_CONTROL.0) != 0,
            shift: (flags.0 & MK_SHIFT.0) != 0,
            alt: (flags.0 & MK_ALT) != 0,
        }
    }
}

/// Cursor feedback and completion semantics returned by a NanoFiles [`FilesDropHandler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesDropEffect {
    None,
    Copy,
    Move,
    /// Reports `DROPEFFECT_MOVE` cursor during hover, and performs an OLE Optimized Move on Drop
    /// (`CFSTR_PERFORMEDDROPEFFECT = DROPEFFECT_NONE`, `CFSTR_LOGICALPERFORMEDDROPEFFECT = MOVE`)
    /// so `Explorer.exe` does not double-delete files already moved by NanoFiles.
    OptimizedMove,
    Link,
}

impl FilesDropEffect {
    /// Converts to Win32 `DROPEFFECT` for `DragEnter` / `DragOver` cursor feedback.
    #[inline]
    pub const fn to_dropeffect(self) -> DROPEFFECT {
        match self {
            Self::None => DROPEFFECT_NONE,
            Self::Copy => DROPEFFECT_COPY,
            Self::Move | Self::OptimizedMove => DROPEFFECT_MOVE,
            Self::Link => DROPEFFECT_LINK,
        }
    }

    /// Converts to the final `*pdwEffect` reported on `IDropTarget::Drop`.
    #[inline]
    pub const fn to_drop_completion_effect(self) -> DROPEFFECT {
        match self {
            Self::None | Self::OptimizedMove => DROPEFFECT_NONE,
            Self::Copy => DROPEFFECT_COPY,
            Self::Move => DROPEFFECT_MOVE,
            Self::Link => DROPEFFECT_LINK,
        }
    }
}

/// Modifier-aware OLE drop event delivered synchronously on a NanoFiles window's STA UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesDropEvent {
    DragEnter {
        client_x_px: i32,
        client_y_px: i32,
        keys: DropKeyState,
        allowed_effects: u32,
    },
    DragOver {
        client_x_px: i32,
        client_y_px: i32,
        keys: DropKeyState,
        allowed_effects: u32,
    },
    DragLeave,
    Drop {
        client_x_px: i32,
        client_y_px: i32,
        keys: DropKeyState,
        allowed_effects: u32,
        files: Vec<PathBuf>,
    },
}

/// Callback handling inbound OLE drags with keyboard modifiers for NanoFiles windows.
pub type FilesDropHandler = Arc<dyn Fn(FilesDropEvent) -> FilesDropEffect + Send + Sync>;

#[implement(IDropTarget)]
pub(super) struct FilesOleDropTarget {
    pub(super) hwnd: isize,
    pub(super) has_files: AtomicBool,
    pub(super) attachments: Mutex<Vec<tempfile::TempDir>>,
    pub(super) handler: FilesDropHandler,
}

fn cf_unicodetext_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_UNICODETEXT.0,
        ..cf_hdrop_format()
    }
}

fn enum_advertises_files(data: &IDataObject, descriptor: u16) -> bool {
    let Ok(enumerator) = (unsafe { data.EnumFormatEtc(DATADIR_GET.0 as u32) }) else {
        return false;
    };
    let mut fmts = [FORMATETC::default(); 8];
    let mut found = false;
    for _ in 0..8 {
        let mut fetched = 0u32;
        let hr = unsafe { enumerator.Next(&mut fmts, Some(&mut fetched)) };
        let count = (fetched as usize).min(fmts.len());
        for fmt in &mut fmts[..count] {
            let tymed_ok = fmt.tymed == 0 || (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0;
            if tymed_ok && [CF_HDROP.0, CF_UNICODETEXT.0, descriptor].contains(&fmt.cfFormat) {
                found = true;
            }
            if !fmt.ptd.is_null() {
                unsafe {
                    CoTaskMemFree(Some(fmt.ptd as *const c_void));
                }
                fmt.ptd = std::ptr::null_mut();
            }
        }
        if found || hr != S_OK || count == 0 {
            break;
        }
    }
    found
}

/// Detects paths, text or virtual-file metadata via `QueryGetData`,
/// `EnumFormatEtc`, or a defensive `GetData` probe (for third-party apps such as WeChat/QQ whose
/// `QueryGetData` may return an error even though `GetData` succeeds).
pub(super) fn has_files_drop_data(data: Option<&IDataObject>) -> bool {
    let Some(data) = data else {
        return false;
    };
    let hdrop_fmt = cf_hdrop_format();
    if unsafe { data.QueryGetData(&hdrop_fmt) } == S_OK {
        return true;
    }
    let text_fmt = cf_unicodetext_format();
    if unsafe { data.QueryGetData(&text_fmt) } == S_OK {
        return true;
    }
    let descriptor = virtual_files::descriptor_format();
    if unsafe { data.QueryGetData(&descriptor) } == S_OK
        || enum_advertises_files(data, descriptor.cfFormat)
    {
        return true;
    }
    for fmt in [&hdrop_fmt, &text_fmt, &descriptor] {
        if let Ok(medium) = unsafe { data.GetData(fmt) } {
            let medium = OwnedStgMedium(medium);
            if medium.0.tymed == TYMED_HGLOBAL.0 as u32
                && !unsafe { medium.0.u.hGlobal.0 }.is_null()
            {
                return true;
            }
        }
    }
    false
}

/// Extracts dropped file/folder paths from `data`, preferring `CF_HDROP` and falling back to
/// existing local file paths parsed from `CF_UNICODETEXT` when `CF_HDROP` is unavailable.
pub(super) fn extract_files_drop_paths(
    data: Option<&IDataObject>,
    allowed_effects: u32,
) -> (Vec<PathBuf>, u32) {
    let Some(data) = data else {
        return (Vec::new(), 0);
    };
    let hdrop_fmt = cf_hdrop_format();
    if let Ok(medium) = unsafe { data.GetData(&hdrop_fmt) } {
        let medium = OwnedStgMedium(medium);
        if medium.0.tymed == TYMED_HGLOBAL.0 as u32 {
            let paths = read_hdrop_paths(HDROP(unsafe { medium.0.u.hGlobal.0 }));
            if !paths.is_empty() {
                return (paths, allowed_effects);
            }
        }
    }
    let text_fmt = cf_unicodetext_format();
    if let Ok(medium) = unsafe { data.GetData(&text_fmt) } {
        let medium = OwnedStgMedium(medium);
        if medium.0.tymed == TYMED_HGLOBAL.0 as u32
            && let Some(text) = read_hglobal_unicode_text(unsafe { medium.0.u.hGlobal })
        {
            // A path in selected text is a reference, never permission to move that file.
            let safe_effects = allowed_effects & (DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0);
            return (parse_existing_file_paths_from_text(&text), safe_effects);
        }
    }
    (Vec::new(), allowed_effects & DROPEFFECT_COPY.0)
}

// Returning MOVE can ask the drag source to delete its originals. Only an explicit
// Move / OptimizedMove action may choose MOVE, never a fallback for a staging operation.
const fn fallback_allowed_effect(allowed_effects: u32) -> DROPEFFECT {
    if (allowed_effects & DROPEFFECT_COPY.0) != 0 {
        DROPEFFECT_COPY
    } else if (allowed_effects & DROPEFFECT_LINK.0) != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

/// Intersects the handler's hover `FilesDropEffect` with the drag source's `allowed_effects`.
pub(super) const fn resolve_hover_dropeffect(
    effect: FilesDropEffect,
    allowed_effects: u32,
) -> DROPEFFECT {
    if matches!(effect, FilesDropEffect::None) || allowed_effects == 0 {
        return DROPEFFECT_NONE;
    }
    let desired = effect.to_dropeffect();
    if (desired.0 & allowed_effects) != 0 {
        desired
    } else {
        fallback_allowed_effect(allowed_effects)
    }
}

/// Intersects the handler's Drop completion `FilesDropEffect` with `allowed_effects` and decides
/// whether OLE Optimized Move metadata (`CFSTR_PERFORMEDDROPEFFECT`) should be written back.
///
/// Optimized Move is only signaled when `allowed_effects` actually permits `DROPEFFECT_MOVE`;
/// otherwise (e.g., WeChat permitting only `DROPEFFECT_COPY` or `DROPEFFECT_LINK`) we report the
/// matching allowed effect so the source completes the drop instead of cancelling it.
pub(super) const fn resolve_drop_completion_effect(
    effect: FilesDropEffect,
    allowed_effects: u32,
) -> (DROPEFFECT, bool) {
    if matches!(effect, FilesDropEffect::None) || allowed_effects == 0 {
        return (DROPEFFECT_NONE, false);
    }
    if matches!(effect, FilesDropEffect::OptimizedMove) {
        if (allowed_effects & DROPEFFECT_MOVE.0) != 0 {
            return (DROPEFFECT_NONE, true);
        }
        return (fallback_allowed_effect(allowed_effects), false);
    }
    let desired = effect.to_drop_completion_effect();
    if (desired.0 & allowed_effects) != 0 {
        (desired, false)
    } else {
        (fallback_allowed_effect(allowed_effects), false)
    }
}

fn read_allowed_effects(effect: *mut DROPEFFECT) -> u32 {
    if effect.is_null() {
        0
    } else {
        unsafe { (*effect).0 }
    }
}

impl IDropTarget_Impl for FilesOleDropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        key_state: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let allowed_effects = read_allowed_effects(effect);
        let keys = DropKeyState::from_modifier_flags(key_state);
        let mapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let has_files = has_files_drop_data(data.as_ref());
            self.has_files.store(has_files, Ordering::Release);
            if has_files {
                let (client_x_px, client_y_px) = screen_point_to_client_px(self.hwnd, pt);
                (self.handler)(FilesDropEvent::DragEnter {
                    client_x_px,
                    client_y_px,
                    keys,
                    allowed_effects,
                })
            } else {
                let _ = (self.handler)(FilesDropEvent::DragLeave);
                FilesDropEffect::None
            }
        }))
        .unwrap_or(FilesDropEffect::None);
        if !effect.is_null() {
            unsafe {
                *effect = resolve_hover_dropeffect(mapped, allowed_effects);
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        key_state: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let allowed_effects = read_allowed_effects(effect);
        let keys = DropKeyState::from_modifier_flags(key_state);
        let mapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if self.has_files.load(Ordering::Acquire) {
                let (client_x_px, client_y_px) = screen_point_to_client_px(self.hwnd, pt);
                (self.handler)(FilesDropEvent::DragOver {
                    client_x_px,
                    client_y_px,
                    keys,
                    allowed_effects,
                })
            } else {
                FilesDropEffect::None
            }
        }))
        .unwrap_or(FilesDropEffect::None);
        if !effect.is_null() {
            unsafe {
                *effect = resolve_hover_dropeffect(mapped, allowed_effects);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.has_files.store(false, Ordering::Release);
            let _ = (self.handler)(FilesDropEvent::DragLeave);
        }));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        key_state: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let allowed_effects = read_allowed_effects(effect);
        let keys = DropKeyState::from_modifier_flags(key_state);
        let completion = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.has_files.store(false, Ordering::Release);
            let (client_x_px, client_y_px) = screen_point_to_client_px(self.hwnd, pt);
            let (mut files, mut allowed_effects) = extract_files_drop_paths(data.as_ref(), allowed_effects);
            let mut attachments = None;
            if files.is_empty() && allowed_effects & DROPEFFECT_COPY.0 != 0 {
                // Ask the actual drop zone before fetching any delayed attachment data.
                allowed_effects = DROPEFFECT_COPY.0;
                let hover = (self.handler)(FilesDropEvent::DragOver {
                    client_x_px, client_y_px, keys, allowed_effects,
                });
                if hover == FilesDropEffect::Copy
                    && let Some((dir, paths)) = data.as_ref().and_then(virtual_files::receive)
                {
                    files = paths;
                    attachments = Some(dir);
                }
            }
            let mapped = if !files.is_empty() && allowed_effects != 0 {
                (self.handler)(FilesDropEvent::Drop {
                    client_x_px,
                    client_y_px,
                    keys,
                    allowed_effects,
                    files,
                })
            } else {
                let _ = (self.handler)(FilesDropEvent::DragLeave);
                FilesDropEffect::None
            };
            let (completion_effect, mark_opt_move) =
                resolve_drop_completion_effect(mapped, allowed_effects);
            if completion_effect == DROPEFFECT_COPY && let Some(dir) = attachments {
                self.attachments.lock().unwrap_or_else(|e| e.into_inner()).push(dir);
            }
            if mark_opt_move {
                mark_optimized_move_performed(data.as_ref());
            }
            completion_effect
        }))
        .unwrap_or(DROPEFFECT_NONE);
        if !effect.is_null() {
            unsafe {
                *effect = completion;
            }
        }
        Ok(())
    }
}

/// Registers a modifier-aware OLE file and attachment target for a NanoFiles window.
///
/// Must be called on the window's OLE STA thread (where `OleInitialize` is active).
pub fn register_files_drop_target(
    hwnd: isize,
    handler: FilesDropHandler,
) -> Result<OleDropTargetGuard> {
    let target: IDropTarget = FilesOleDropTarget {
        hwnd,
        has_files: AtomicBool::new(false),
        attachments: Mutex::default(),
        handler,
    }
    .into();
    OleDropTargetGuard::register_com_target(hwnd, target)
}

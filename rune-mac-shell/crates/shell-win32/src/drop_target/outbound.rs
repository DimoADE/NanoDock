//! Safe outbound OLE drag-and-drop (`CF_HDROP` `IDataObject` + `IDropSource` + `DoDragDrop`).
//!
//! # Threading & Event-Loop Safety Contract
//! `start_file_drag_drop` invokes Win32 `DoDragDrop`, which runs a **synchronous modal OLE message
//! loop** and **MUST ONLY** be called:
//! 1. On an STA thread where `OleInitialize` has already been executed (for example, under a live
//!    [`super::OleThreadGuard`]); never on an MTA pool thread.
//! 2. From the outer `winit` / host event loop outside re-entrant UI render or input-dispatch
//!    callbacks, after pausing hover/animation state.

use std::mem::{ManuallyDrop, size_of};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Foundation::{
    DATA_S_SAMEFORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    DV_E_FORMATETC, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, OLE_E_ADVISENOTSUPPORTED,
    POINT, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumFORMATETC_Impl, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
    DoDragDrop, IDropSource, IDropSource_Impl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::DROPFILES;
use windows::core::{BOOL, HRESULT, Ref, implement};

use crate::raii::OwnedHGlobal;
use crate::{Result, ShellWin32Error};

use super::dock_inbound::cf_hdrop_format;
use super::shell_ops::format_double_null_file_list;

/// Result of a completed or cancelled outbound OLE file drag-and-drop session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundDragResult {
    Copied,
    Moved,
    Linked,
    Cancelled,
}

/// Packs `paths` into raw Win32 `CF_HDROP` memory bytes: a `DROPFILES` header (`fWide = TRUE`,
/// `pFiles = size_of::<DROPFILES>()`) followed immediately by a double-NUL-terminated UTF-16LE
/// file path list.
///
/// Returns `None` when `paths` contains no non-empty path entries.
pub fn build_hdrop_payload_bytes(paths: &[PathBuf]) -> Option<Vec<u8>> {
    let has_non_empty = paths
        .iter()
        .any(|p| !p.to_string_lossy().trim().is_empty());
    if !has_non_empty {
        return None;
    }

    let wide_list = format_double_null_file_list(paths);
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: BOOL(0),
        fWide: BOOL(1),
    };

    let header_bytes = size_of::<DROPFILES>();
    let utf16_bytes = wide_list.len().checked_mul(size_of::<u16>())?;
    let mut payload = Vec::with_capacity(header_bytes + utf16_bytes);

    // SAFETY: `DROPFILES` is a plain Win32 C struct (`u32`, `POINT(i32, i32)`, `BOOL`, `BOOL`)
    // with no padding holes on x86/x64/ARM64 (`4 + 8 + 4 + 4 = 20` bytes).
    let raw_header = unsafe {
        std::slice::from_raw_parts((&header as *const DROPFILES).cast::<u8>(), header_bytes)
    };
    payload.extend_from_slice(raw_header);
    for unit in wide_list {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    Some(payload)
}

fn matches_hdrop_format(fmt: *const FORMATETC) -> bool {
    if fmt.is_null() {
        return false;
    }
    let f = unsafe { &*fmt };
    f.cfFormat == CF_HDROP.0
        && f.dwAspect == DVASPECT_CONTENT.0
        && (f.lindex == -1 || f.lindex == 0)
        && (f.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
}

#[implement(IEnumFORMATETC)]
struct SingleFormatEtcEnum {
    index: AtomicUsize,
}

impl IEnumFORMATETC_Impl for SingleFormatEtcEnum_Impl {
    fn Next(&self, celt: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
        if rgelt.is_null() {
            return E_POINTER;
        }
        if celt > 1 && pceltfetched.is_null() {
            return E_INVALIDARG;
        }
        let mut fetched = 0u32;
        if celt > 0
            && self
                .index
                .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            unsafe {
                rgelt.write(cf_hdrop_format());
            }
            fetched = 1;
        }
        if !pceltfetched.is_null() {
            unsafe {
                *pceltfetched = fetched;
            }
        }
        if fetched == celt { S_OK } else { S_FALSE }
    }

    fn Skip(&self, celt: u32) -> windows::core::Result<()> {
        if celt == 0 {
            return Ok(());
        }
        let prev = self.index.swap(1, Ordering::AcqRel);
        if prev == 0 && celt == 1 {
            Ok(())
        } else {
            Err(S_FALSE.into())
        }
    }

    fn Reset(&self) -> windows::core::Result<()> {
        self.index.store(0, Ordering::Release);
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IEnumFORMATETC> {
        let cloned: IEnumFORMATETC = SingleFormatEtcEnum {
            index: AtomicUsize::new(self.index.load(Ordering::Acquire)),
        }
        .into();
        Ok(cloned)
    }
}

#[implement(IDataObject)]
struct FileListDataObject {
    hdrop_bytes: Vec<u8>,
}

impl IDataObject_Impl for FileListDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        if !matches_hdrop_format(pformatetcin) {
            return Err(DV_E_FORMATETC.into());
        }
        let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE, self.hdrop_bytes.len()) }
            .map_err(|_| windows::core::Error::from(E_OUTOFMEMORY))?;
        let mut owned = OwnedHGlobal::new(hglobal);
        if owned.handle().0.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        let ptr = unsafe { GlobalLock(owned.handle()) }.cast::<u8>();
        if ptr.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(self.hdrop_bytes.as_ptr(), ptr, self.hdrop_bytes.len());
            let _ = GlobalUnlock(owned.handle());
        }
        let transferred = owned.defuse().unwrap_or_default();
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 {
                hGlobal: transferred,
            },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if matches_hdrop_format(pformatetc) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if pformatetcout.is_null() {
            return E_POINTER;
        }
        unsafe {
            if !pformatectin.is_null() {
                *pformatetcout = *pformatectin;
            } else {
                *pformatetcout = FORMATETC::default();
            }
            (*pformatetcout).ptd = std::ptr::null_mut();
        }
        DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let enumerator: IEnumFORMATETC = SingleFormatEtcEnum {
            index: AtomicUsize::new(0),
        }
        .into();
        Ok(enumerator)
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Ref<'_, IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct FileListDropSource;

impl IDropSource_Impl for FileListDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        let left_down = (grfkeystate.0 & MK_LBUTTON.0) != 0;
        let right_down = (grfkeystate.0 & MK_RBUTTON.0) != 0;
        if !left_down && !right_down {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Creates a minimal compliant COM `IDataObject` serving `paths` in `CF_HDROP` format.
pub fn create_file_list_data_object(paths: &[PathBuf]) -> Result<IDataObject> {
    let hdrop_bytes = build_hdrop_payload_bytes(paths).ok_or_else(|| {
        ShellWin32Error::InvalidState(
            "create_file_list_data_object requires at least one non-empty path".into(),
        )
    })?;
    Ok(FileListDataObject { hdrop_bytes }.into())
}

/// Starts a native Win32 OLE outbound file drag-and-drop session (`DoDragDrop`) for `paths`.
///
/// # Safety / Threading Requirements
/// - **Must ONLY be called on an STA thread where `OleInitialize` has already succeeded** (e.g.,
///   the UI thread guarded by [`super::OleThreadGuard`]).
/// - `DoDragDrop` runs a synchronous modal message loop; callers in `shell-app` MUST dispatch
///   this from the safe outer event loop (never inside re-entrant UI render or input callbacks).
pub fn start_file_drag_drop(
    paths: &[PathBuf],
    allowed_copy: bool,
    allowed_move: bool,
) -> Result<OutboundDragResult> {
    let mut allowed = DROPEFFECT_NONE;
    if allowed_copy {
        allowed |= DROPEFFECT_COPY;
    }
    if allowed_move {
        allowed |= DROPEFFECT_MOVE;
    }
    if allowed == DROPEFFECT_NONE {
        return Err(ShellWin32Error::InvalidState(
            "start_file_drag_drop requires allowed_copy or allowed_move".into(),
        ));
    }

    let data_obj = create_file_list_data_object(paths)?;
    let drop_source: IDropSource = FileListDropSource.into();
    let mut final_effect = DROPEFFECT_NONE;

    let hr = unsafe { DoDragDrop(&data_obj, &drop_source, allowed, &mut final_effect) };
    if hr == DRAGDROP_S_DROP {
        if (final_effect.0 & DROPEFFECT_MOVE.0) != 0 {
            Ok(OutboundDragResult::Moved)
        } else if (final_effect.0 & DROPEFFECT_COPY.0) != 0 {
            Ok(OutboundDragResult::Copied)
        } else if (final_effect.0 & DROPEFFECT_LINK.0) != 0 {
            Ok(OutboundDragResult::Linked)
        } else {
            Ok(OutboundDragResult::Cancelled)
        }
    } else if hr == DRAGDROP_S_CANCEL {
        Ok(OutboundDragResult::Cancelled)
    } else {
        Err(ShellWin32Error::win32(
            "DoDragDrop",
            windows::core::Error::from_hresult(hr),
        ))
    }
}

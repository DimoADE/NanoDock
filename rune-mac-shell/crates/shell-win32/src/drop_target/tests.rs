use std::mem::{ManuallyDrop, size_of};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use windows::Win32::Foundation::{
    DV_E_FORMATETC, E_NOTIMPL, HWND, POINTL, RPC_E_CHANGED_MODE, S_OK,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
    IDropTarget, MK_ALT,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::DROPFILES;
use windows::core::{HSTRING, PCWSTR, implement, w};

use crate::raii::{OwnedHGlobal, OwnedStgMedium};

use super::*;

#[test]
fn drop_zone_effect_maps_to_expected_win32_dropeffect() {
    assert_eq!(DropZoneEffect::PinItem.to_dropeffect(), DROPEFFECT_COPY);
    assert_eq!(DropZoneEffect::PinItem.to_drop_completion_effect(), DROPEFFECT_COPY);
    assert_eq!(DropZoneEffect::None.to_dropeffect(), DROPEFFECT_NONE);
    assert_eq!(DropZoneEffect::OpenApp.to_dropeffect(), DROPEFFECT_COPY);
    assert_eq!(DropZoneEffect::RecycleBin.to_dropeffect(), DROPEFFECT_MOVE);

    // Completion effect on `IDropTarget::Drop` must use Optimized Move (`DROPEFFECT_NONE`)
    // for RecycleBin so Explorer never permanently deletes source files itself.
    assert_eq!(
        DropZoneEffect::None.to_drop_completion_effect(),
        DROPEFFECT_NONE
    );
    assert_eq!(
        DropZoneEffect::OpenApp.to_drop_completion_effect(),
        DROPEFFECT_COPY
    );
    assert_eq!(
        DropZoneEffect::RecycleBin.to_drop_completion_effect(),
        DROPEFFECT_NONE
    );
}

#[test]
fn external_pins_keep_the_original_launch_path_and_reject_documents() {
    let dir = std::env::temp_dir().join(format!("dock-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(matches!(resolve_dropped_pin(&dir), Some(DroppedPin::Folder(_))));
    for ext in ["EXE", "Url", "lnk", "txt"] {
        let path = dir.join(format!("Example.{ext}"));
        std::fs::write(&path, b"").unwrap();
        if ext == "txt" {
            assert!(resolve_dropped_pin(&path).is_none());
        } else {
            let Some(DroppedPin::App(pin)) = resolve_dropped_pin(&path) else { panic!("missing {ext}") };
            assert_eq!(pin.launch_path, path);
            assert_eq!(pin.title, "Example");
        }
        std::fs::remove_file(path).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn ole_recycle_bin_drop_marks_optimized_move_on_real_shell_data_object() {
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};

    std::thread::spawn(|| {
        let _ole = OleThreadGuard::init().expect("OleThreadGuard::init");
        let tmp_path = std::env::temp_dir().join(format!(
            "rune_ole_opt_move_test_{}.txt",
            std::process::id()
        ));
        std::fs::write(&tmp_path, b"ole recycle bin optimized move test")
            .expect("write temp file");

        let wide_path = HSTRING::from(tmp_path.as_os_str());
        let shell_item: IShellItem =
            unsafe { SHCreateItemFromParsingName(&wide_path, None) }.expect("SHCreateItem");
        let data_obj: IDataObject =
            unsafe { shell_item.BindToHandler(None, &BHID_DataObject) }.expect("BHID_DataObject");

        let seen_files = Arc::new(std::sync::Mutex::new(Vec::<PathBuf>::new()));
        let seen_cb = Arc::clone(&seen_files);
        let target: IDropTarget = DockOleDropTarget {
            hwnd: 0,
            has_files: AtomicBool::new(false),
            handler: Arc::new(move |ev| match ev {
                DropTargetEvent::DragEnter { .. } | DropTargetEvent::DragOver { .. } => {
                    DropZoneEffect::RecycleBin
                }
                DropTargetEvent::Drop { files, .. } => {
                    *seen_cb.lock().unwrap() = files;
                    DropZoneEffect::RecycleBin
                }
                DropTargetEvent::DragLeave => DropZoneEffect::None,
            }),
        }
        .into();

        let pt = POINTL { x: 100, y: 20 };
        let mut enter_effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe {
            target
                .DragEnter(&data_obj, MODIFIERKEYS_FLAGS(0), pt, &mut enter_effect)
                .expect("DragEnter");
        }
        assert_eq!(
            enter_effect, DROPEFFECT_MOVE,
            "DragEnter over RecycleBin must show DROPEFFECT_MOVE cursor"
        );

        let mut over_effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe {
            target
                .DragOver(MODIFIERKEYS_FLAGS(0), pt, &mut over_effect)
                .expect("DragOver");
        }
        assert_eq!(
            over_effect, DROPEFFECT_MOVE,
            "DragOver RecycleBin must preserve DROPEFFECT_MOVE cursor"
        );

        let mut drop_effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe {
            target
                .Drop(&data_obj, MODIFIERKEYS_FLAGS(0), pt, &mut drop_effect)
                .expect("Drop");
        }
        assert_eq!(
            drop_effect, DROPEFFECT_NONE,
            "Drop on RecycleBin must return DROPEFFECT_NONE (Optimized Move) so Explorer never unlinks source"
        );
        assert_eq!(
            seen_files.lock().unwrap().as_slice(),
            std::slice::from_ref(&tmp_path)
        );
        assert!(
            tmp_path.exists(),
            "source file must remain intact on disk until recycle_files() moves it to $Recycle.Bin"
        );

        // Verify CFSTR_PERFORMEDDROPEFFECT == DROPEFFECT_NONE (0) and
        // CFSTR_LOGICALPERFORMEDDROPEFFECT == DROPEFFECT_MOVE (2) on the real Shell IDataObject!
        let read_dword_fmt = |name: PCWSTR| -> Option<u32> {
            let cf = unsafe { RegisterClipboardFormatW(name) };
            let fmt = FORMATETC {
                cfFormat: cf as u16,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let stg = OwnedStgMedium(unsafe { data_obj.GetData(&fmt) }.ok()?);
            let ptr = unsafe { GlobalLock(stg.0.u.hGlobal) } as *const u32;
            let val = (!ptr.is_null()).then(|| unsafe { ptr.read_unaligned() });
            if !ptr.is_null() {
                unsafe {
                    let _ = GlobalUnlock(stg.0.u.hGlobal);
                }
            }
            val
        };
        assert_eq!(
            read_dword_fmt(w!("Performed DropEffect")),
            Some(DROPEFFECT_NONE.0)
        );
        assert_eq!(
            read_dword_fmt(w!("Logical Performed DropEffect")),
            Some(DROPEFFECT_MOVE.0)
        );

        let _ = std::fs::remove_file(&tmp_path);
    })
    .join()
    .expect("ole_recycle_bin_drop test thread");
}

#[test]
fn format_double_null_file_list_separates_items_and_double_terminates() {
    let encoded = format_double_null_file_list(&[
        PathBuf::from(r"C:\Temp\a.txt"),
        PathBuf::from(""),
        PathBuf::from(r"D:\Work\b.png"),
    ]);
    let expected: Vec<u16> = "C:\\Temp\\a.txt\0D:\\Work\\b.png\0\0"
        .encode_utf16()
        .collect();
    assert_eq!(encoded, expected);

    assert_eq!(format_double_null_file_list(&[]), vec![0u16, 0u16]);
}

#[test]
fn recycle_and_open_reject_empty_file_lists_safely() {
    assert!(recycle_files(&[]).is_err());
    assert!(recycle_files(&[PathBuf::from("   ")]).is_err());
    assert!(open_files_with_target(None, None, &[]).is_err());
    assert!(open_files_with_target(None, None, &[PathBuf::from("")]).is_err());
}

#[test]
fn resolve_packaged_aumid_parses_prefixes_and_ignores_plain_exes() {
    assert_eq!(
        resolve_packaged_aumid(
            Some(Path::new(r"shell:AppsFolder\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App")),
            None
        ),
        Some("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".into())
    );
    assert_eq!(
        resolve_packaged_aumid(
            None,
            Some("aumid:Microsoft.Windows.Photos_8wekyb3d8bbwe!App")
        ),
        Some("Microsoft.Windows.Photos_8wekyb3d8bbwe!App".into())
    );
    assert_eq!(
        resolve_packaged_aumid(Some(Path::new(r"C:\Windows\notepad.exe")), None),
        None
    );

    // Byte offsets 6 and 17 inside UTF-8 CJK characters must never panic.
    let byte6_cjk = Path::new(r"D:\a软件\app.exe");
    let byte17_cjk = Path::new(r"C:\Users\张三丰\AppData\Local\Temp\demo.exe");
    assert_eq!(
        resolve_packaged_aumid(Some(byte6_cjk), Some("张三丰!App")),
        Some("张三丰!App".into())
    );
    assert_eq!(resolve_packaged_aumid(Some(byte17_cjk), Some("a张三")), None);
    let dummy_file = PathBuf::from(r"C:\Windows\System32\RuneNonExistentDropTest.txt");
    let _ = open_files_with_target(Some(byte6_cjk), None, std::slice::from_ref(&dummy_file));
    let _ = open_files_with_target(Some(byte17_cjk), None, &[dummy_file]);
}

#[test]
fn ole_thread_guard_blocks_mta_hijack_and_allows_backdrop_and_drop_target() {
    let _gui_serial = crate::raii::PROCESS_GUI_SINGLETON_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    use std::sync::Once;
    use shell_compositor::{
        BackdropStyle, HostBackdropController, release_thread_backdrop_state,
    };
    use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };
    use windows::core::w;

    unsafe extern "system" fn test_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    static REG_ONCE: Once = Once::new();

    std::thread::spawn(|| {
        let _ole_main = OleThreadGuard::init().expect("OleThreadGuard::init");

        let mta_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert_eq!(
            mta_hr, RPC_E_CHANGED_MODE,
            "MTA hijack must fail with RPC_E_CHANGED_MODE after OleThreadGuard::init"
        );

        let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap_or_default() }.into();
        REG_ONCE.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_wnd_proc),
                hInstance: hinst,
                lpszClassName: w!("RuneOleDropTestWnd"),
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassW(&wc);
            }
        });

        let menubar_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("RuneOleDropTestWnd"),
                w!("MenuBarOleTest"),
                WS_POPUP,
                0,
                0,
                64,
                28,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("CreateWindowExW(menubar)")
        };
        let dock_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("RuneOleDropTestWnd"),
                w!("DockOleTest"),
                WS_POPUP,
                0,
                40,
                128,
                64,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("CreateWindowExW(dock)")
        };

        let menubar_backdrop = HostBackdropController::attach_with_style(
            menubar_hwnd.0 as isize,
            BackdropStyle::dock_and_menubar(),
        )
        .expect("menubar backdrop");
        let dock_drop = OleDropTargetGuard::register(
            dock_hwnd.0 as isize,
            Arc::new(|_| DropZoneEffect::None),
        )
        .expect("dock OleDropTargetGuard");
        let dock_backdrop = HostBackdropController::attach_with_style(
            dock_hwnd.0 as isize,
            BackdropStyle::dock_and_menubar(),
        )
        .expect("dock backdrop");

        drop(dock_backdrop);
        drop(dock_drop);
        drop(menubar_backdrop);
        unsafe {
            let _ = DestroyWindow(dock_hwnd);
            let _ = DestroyWindow(menubar_hwnd);
        }
        release_thread_backdrop_state();
        drop(_ole_main);
    })
    .join()
    .expect("ole_thread_guard test thread");
}

#[test]
fn drop_key_state_and_files_drop_effect_map_modifiers_cleanly() {
    let none = DropKeyState::from_modifier_flags(MODIFIERKEYS_FLAGS(0));
    assert_eq!(none, DropKeyState::default());

    let all = DropKeyState::from_modifier_flags(MODIFIERKEYS_FLAGS(
        MK_CONTROL.0 | MK_SHIFT.0 | MK_ALT,
    ));
    assert!(all.ctrl && all.shift && all.alt);

    let ctrl_only = DropKeyState::from_modifier_flags(MK_CONTROL);
    assert!(ctrl_only.ctrl && !ctrl_only.shift && !ctrl_only.alt);

    assert_eq!(FilesDropEffect::None.to_dropeffect(), DROPEFFECT_NONE);
    assert_eq!(FilesDropEffect::Copy.to_dropeffect(), DROPEFFECT_COPY);
    assert_eq!(FilesDropEffect::Move.to_dropeffect(), DROPEFFECT_MOVE);
    assert_eq!(
        FilesDropEffect::OptimizedMove.to_dropeffect(),
        DROPEFFECT_MOVE
    );
    assert_eq!(
        FilesDropEffect::OptimizedMove.to_drop_completion_effect(),
        DROPEFFECT_NONE
    );
    assert_eq!(FilesDropEffect::Link.to_dropeffect(), DROPEFFECT_LINK);
}

#[test]
fn outbound_cf_hdrop_payload_and_data_object_roundtrip() {
    assert!(build_hdrop_payload_bytes(&[]).is_none());
    assert!(build_hdrop_payload_bytes(&[PathBuf::from("   ")]).is_none());
    assert!(create_file_list_data_object(&[]).is_err());
    assert!(start_file_drag_drop(&[PathBuf::from(r"C:\a.txt")], false, false).is_err());

    let paths = vec![
        PathBuf::from(r"C:\Users\Demo\Report.pdf"),
        PathBuf::from(r"D:\资料\截图 01.png"),
    ];
    let payload = build_hdrop_payload_bytes(&paths).expect("CF_HDROP payload");
    let header_size = size_of::<DROPFILES>();
    assert!(payload.len() > header_size);

    let p_files = u32::from_le_bytes(payload[0..4].try_into().unwrap());
    let f_wide = u32::from_le_bytes(payload[16..20].try_into().unwrap());
    assert_eq!(p_files as usize, header_size);
    assert_eq!(f_wide, 1, "DROPFILES.fWide must be TRUE for UTF-16LE paths");

    let expected_utf16 = format_double_null_file_list(&paths);
    let actual_utf16: Vec<u16> = payload[header_size..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[lo, hi]| u16::from_le_bytes([lo, hi]))
        .collect();
    assert_eq!(actual_utf16, expected_utf16);

    // Round-trip through our COM IDataObject implementation + EnumFormatEtc + DragQueryFileW!
    let data_obj = create_file_list_data_object(&paths).expect("create_file_list_data_object");
    let extracted = extract_dropped_files(Some(&data_obj));
    assert_eq!(extracted, paths);

    let enumerator = unsafe { data_obj.EnumFormatEtc(DATADIR_GET.0 as u32) }.expect("EnumFormatEtc");
    let mut fmts = [FORMATETC::default(); 2];
    let mut fetched = 0u32;
    let hr = unsafe { enumerator.Next(&mut fmts, Some(&mut fetched)) };
    assert!(hr.is_ok());
    assert_eq!(fetched, 1);
    assert_eq!(fmts[0].cfFormat, CF_HDROP.0);
}

#[test]
fn files_ole_drop_target_propagates_modifiers_and_extracts_hdrop_files() {
    let paths = vec![PathBuf::from(r"C:\Temp\demo_file.txt")];
    let data_obj = create_file_list_data_object(&paths).expect("data object");

    let captured = Arc::new(std::sync::Mutex::new(Vec::<FilesDropEvent>::new()));
    let captured_cb = Arc::clone(&captured);
    let target: IDropTarget = FilesOleDropTarget {
        hwnd: 0,
        has_files: AtomicBool::new(false),
        attachments: Default::default(),
        handler: Arc::new(move |ev| {
            let effect = match &ev {
                FilesDropEvent::DragEnter { keys, .. }
                | FilesDropEvent::DragOver { keys, .. }
                | FilesDropEvent::Drop { keys, .. } => {
                    if keys.ctrl {
                        FilesDropEffect::Copy
                    } else if keys.shift {
                        FilesDropEffect::OptimizedMove
                    } else {
                        FilesDropEffect::Link
                    }
                }
                FilesDropEvent::DragLeave => FilesDropEffect::None,
            };
            captured_cb.lock().unwrap().push(ev);
            effect
        }),
    }
    .into();

    let pt = POINTL { x: 42, y: 84 };
    let mut eff = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    unsafe {
        target
            .DragEnter(&data_obj, MK_CONTROL, pt, &mut eff)
            .expect("DragEnter");
    }
    assert_eq!(eff, DROPEFFECT_COPY);

    let mut over_eff = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    unsafe {
        target
            .DragOver(MK_SHIFT, pt, &mut over_eff)
            .expect("DragOver");
    }
    assert_eq!(over_eff, DROPEFFECT_MOVE);

    let mut drop_eff = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    unsafe {
        target
            .Drop(&data_obj, MK_SHIFT, pt, &mut drop_eff)
            .expect("Drop");
    }
    assert_eq!(drop_eff, DROPEFFECT_NONE);

    let events = captured.lock().unwrap();
    assert_eq!(events.len(), 3);
    assert!(matches!(
        events[0],
        FilesDropEvent::DragEnter {
            keys: DropKeyState {
                ctrl: true,
                shift: false,
                alt: false
            },
            ..
        }
    ));
    assert!(matches!(
        events[1],
        FilesDropEvent::DragOver {
            keys: DropKeyState {
                ctrl: false,
                shift: true,
                alt: false
            },
            ..
        }
    ));
    match &events[2] {
        FilesDropEvent::Drop { keys, files, .. } => {
            assert!(keys.shift);
            assert_eq!(files, &paths);
        }
        other => panic!("expected Drop event, got {other:?}"),
    }
}

#[implement(IDataObject)]
struct MockExternalDataObject {
    hdrop_payload: Option<Vec<u8>>,
    unicode_text: Option<String>,
    fail_query_get_data: bool,
    attachments: Option<(Vec<u8>, Arc<std::sync::atomic::AtomicUsize>)>,
}

impl MockExternalDataObject {
    fn alloc_bytes(bytes: &[u8]) -> windows::core::Result<STGMEDIUM> {
        let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }?;
        let mut owned = OwnedHGlobal::new(hglobal);
        let ptr = unsafe { GlobalLock(hglobal) } as *mut u8;
        if ptr.is_null() {
            return Err(E_NOTIMPL.into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            let _ = GlobalUnlock(hglobal);
        }
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 {
                hGlobal: owned.defuse().expect("GlobalAlloc returned a valid handle"),
            },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }
}

impl IDataObject_Impl for MockExternalDataObject_Impl {
    fn GetData(&self, fmt: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        let Some(fmt) = (unsafe { fmt.as_ref() }) else {
            return Err(DV_E_FORMATETC.into());
        };
        if let Some((bytes, reads)) = &self.attachments {
            if fmt.cfFormat == virtual_files::descriptor_format().cfFormat {
                return MockExternalDataObject::alloc_bytes(bytes);
            }
            if fmt.cfFormat == unsafe { RegisterClipboardFormatW(w!("FileContents")) } as u16 {
                reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return match fmt.lindex {
                    0 => MockExternalDataObject::alloc_bytes(b"one\0padding"),
                    1 => Ok(STGMEDIUM {
                        tymed: windows::Win32::System::Com::TYMED_ISTREAM.0 as u32,
                        u: STGMEDIUM_0 {
                            pstm: ManuallyDrop::new(unsafe {
                                windows::Win32::UI::Shell::SHCreateMemStream(Some(b"two"))
                            }),
                        },
                        pUnkForRelease: ManuallyDrop::new(None),
                    }),
                    _ => Err(DV_E_FORMATETC.into()),
                };
            }
        }
        if (fmt.tymed & TYMED_HGLOBAL.0 as u32) == 0 {
            return Err(DV_E_FORMATETC.into());
        }
        if fmt.cfFormat == CF_HDROP.0
            && let Some(bytes) = &self.hdrop_payload
        {
            return MockExternalDataObject::alloc_bytes(bytes);
        }
        if fmt.cfFormat == CF_UNICODETEXT.0
            && let Some(text) = &self.unicode_text
        {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes: Vec<u8> = wide.iter().flat_map(|w| w.to_le_bytes()).collect();
            return MockExternalDataObject::alloc_bytes(&bytes);
        }
        Err(DV_E_FORMATETC.into())
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, fmt: *const FORMATETC) -> windows::core::HRESULT {
        if self.fail_query_get_data {
            return E_NOTIMPL;
        }
        let Some(fmt) = (unsafe { fmt.as_ref() }) else {
            return DV_E_FORMATETC;
        };
        if (fmt.tymed & TYMED_HGLOBAL.0 as u32) == 0 {
            return DV_E_FORMATETC;
        }
        if (fmt.cfFormat == CF_HDROP.0 && self.hdrop_payload.is_some())
            || (fmt.cfFormat == CF_UNICODETEXT.0 && self.unicode_text.is_some())
        {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _: *const FORMATETC,
        _: *mut FORMATETC,
    ) -> windows::core::HRESULT {
        E_NOTIMPL
    }

    fn SetData(
        &self,
        _: *const FORMATETC,
        _: *const STGMEDIUM,
        _: windows::core::BOOL,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, _: u32) -> windows::core::Result<IEnumFORMATETC> {
        Err(E_NOTIMPL.into())
    }

    fn DAdvise(
        &self,
        _: *const FORMATETC,
        _: u32,
        _: windows::core::Ref<'_, IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(E_NOTIMPL.into())
    }
}

#[test]
fn parse_existing_file_paths_from_text_trims_quotes_filters_missing_and_deduplicates() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "rune-clip-path-parse-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let file_a = tmp_dir.join("alpha doc.txt");
    let file_b = tmp_dir.join("中文报告.pdf");
    std::fs::write(&file_a, b"a").expect("write file_a");
    std::fs::write(&file_b, b"b").expect("write file_b");

    let missing = tmp_dir.join("does_not_exist.txt");
    let raw = format!(
        "  \"{}\"  \r\n\n{}\n{}\r\n\"{}\"\nnot a path at all\n  \"{}\"  \n",
        file_a.display(),
        missing.display(),
        file_b.display(),
        file_a.display().to_string().to_uppercase(),
        tmp_dir.display(),
    );
    let parsed = parse_existing_file_paths_from_text(&raw);
    assert_eq!(parsed, vec![file_a.clone(), file_b.clone(), tmp_dir.clone()]);

    assert!(parse_existing_file_paths_from_text(".\n..\nCargo.toml").is_empty());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn files_drop_effect_intersects_allowed_effects_for_external_apps() {
    let copy_only = DROPEFFECT_COPY.0;
    let link_only = DROPEFFECT_LINK.0;
    let copy_move = (DROPEFFECT_COPY | DROPEFFECT_MOVE).0;

    // A staging operation may never instruct a move-only source to delete the original.
    for effect in [FilesDropEffect::Copy, FilesDropEffect::Link] {
        assert_eq!(
            resolve_hover_dropeffect(effect, DROPEFFECT_MOVE.0),
            DROPEFFECT_NONE
        );
        assert_eq!(
            resolve_drop_completion_effect(effect, DROPEFFECT_MOVE.0),
            (DROPEFFECT_NONE, false)
        );
    }

    // External app (e.g. WeChat) permitting only DROPEFFECT_COPY:
    // even if handler requests OptimizedMove/Move/Link, hover & drop resolve to COPY (not NONE).
    assert_eq!(
        resolve_hover_dropeffect(FilesDropEffect::OptimizedMove, copy_only),
        DROPEFFECT_COPY
    );
    assert_eq!(
        resolve_drop_completion_effect(FilesDropEffect::OptimizedMove, copy_only),
        (DROPEFFECT_COPY, false)
    );
    assert_eq!(
        resolve_drop_completion_effect(FilesDropEffect::Link, copy_only),
        (DROPEFFECT_COPY, false)
    );

    // Source permitting only DROPEFFECT_LINK:
    assert_eq!(
        resolve_hover_dropeffect(FilesDropEffect::Copy, link_only),
        DROPEFFECT_LINK
    );
    assert_eq!(
        resolve_drop_completion_effect(FilesDropEffect::OptimizedMove, link_only),
        (DROPEFFECT_LINK, false)
    );

    // Explorer permitting COPY | MOVE keeps OptimizedMove contract (DROPEFFECT_NONE + mark).
    assert_eq!(
        resolve_hover_dropeffect(FilesDropEffect::OptimizedMove, copy_move),
        DROPEFFECT_MOVE
    );
    assert_eq!(
        resolve_drop_completion_effect(FilesDropEffect::OptimizedMove, copy_move),
        (DROPEFFECT_NONE, true)
    );

    // Explicit FilesDropEffect::None always stays DROPEFFECT_NONE.
    assert_eq!(
        resolve_hover_dropeffect(FilesDropEffect::None, copy_move),
        DROPEFFECT_NONE
    );
    assert_eq!(
        resolve_drop_completion_effect(FilesDropEffect::None, copy_move),
        (DROPEFFECT_NONE, false)
    );
}

#[test]
fn files_ole_drop_target_accepts_wechat_style_query_failure_and_unicode_text_fallback() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "rune-ole-external-compat-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let real_file = tmp_dir.join("wechat_attachment.png");
    std::fs::write(&real_file, b"png").expect("write attachment");

    // 1. QueryGetData fails with E_NOTIMPL, EnumFormatEtc fails, but GetData(CF_HDROP) succeeds;
    //    allowed_effects is COPY-only while handler returns OptimizedMove.
    let hdrop_payload = build_hdrop_payload_bytes(std::slice::from_ref(&real_file));
    let quirky_hdrop: IDataObject = MockExternalDataObject {
        attachments: None,
        hdrop_payload,
        unicode_text: None,
        fail_query_get_data: true,
    }
    .into();
    assert!(has_files_drop_data(Some(&quirky_hdrop)));
    assert_eq!(
        extract_files_drop_paths(Some(&quirky_hdrop), DROPEFFECT_COPY.0),
        (vec![real_file.clone()], DROPEFFECT_COPY.0)
    );

    let captured = Arc::new(std::sync::Mutex::new(Vec::<PathBuf>::new()));
    let captured_cb = Arc::clone(&captured);
    let target: IDropTarget = FilesOleDropTarget {
        hwnd: 0,
        has_files: AtomicBool::new(false),
        attachments: Default::default(),
        handler: Arc::new(move |ev| match ev {
            FilesDropEvent::DragEnter { .. } | FilesDropEvent::DragOver { .. } => {
                FilesDropEffect::OptimizedMove
            }
            FilesDropEvent::Drop { files, .. } => {
                *captured_cb.lock().unwrap() = files;
                FilesDropEffect::OptimizedMove
            }
            FilesDropEvent::DragLeave => FilesDropEffect::None,
        }),
    }
    .into();

    let pt = POINTL { x: 10, y: 20 };
    let mut enter_eff = DROPEFFECT_COPY;
    unsafe {
        target
            .DragEnter(&quirky_hdrop, MODIFIERKEYS_FLAGS(0), pt, &mut enter_eff)
            .expect("DragEnter");
    }
    assert_eq!(enter_eff, DROPEFFECT_COPY);

    let mut drop_eff = DROPEFFECT_COPY;
    unsafe {
        target
            .Drop(&quirky_hdrop, MODIFIERKEYS_FLAGS(0), pt, &mut drop_eff)
            .expect("Drop");
    }
    assert_eq!(
        drop_eff, DROPEFFECT_COPY,
        "COPY-only source must receive DROPEFFECT_COPY instead of OptimizedMove NONE"
    );
    assert_eq!(*captured.lock().unwrap(), vec![real_file.clone()]);

    // 2. CF_HDROP missing, CF_UNICODETEXT carries quoted existing path + missing line.
    let text_data: IDataObject = MockExternalDataObject {
        attachments: None,
        hdrop_payload: None,
        unicode_text: Some(format!(
            "\"{}\"\r\nC:\\DefinitelyMissing\\nope.bin\r\n",
            real_file.display()
        )),
        fail_query_get_data: false,
    }
    .into();
    assert!(has_files_drop_data(Some(&text_data)));
    assert_eq!(
        extract_files_drop_paths(Some(&text_data), (DROPEFFECT_COPY | DROPEFFECT_MOVE).0),
        (vec![real_file.clone()], DROPEFFECT_COPY.0)
    );

    captured.lock().unwrap().clear();
    let mut text_enter_eff = DROPEFFECT_LINK;
    unsafe {
        target
            .DragEnter(&text_data, MODIFIERKEYS_FLAGS(0), pt, &mut text_enter_eff)
            .expect("DragEnter text");
    }
    assert_eq!(text_enter_eff, DROPEFFECT_LINK);

    let mut text_drop_eff = DROPEFFECT_LINK;
    unsafe {
        target
            .Drop(&text_data, MODIFIERKEYS_FLAGS(0), pt, &mut text_drop_eff)
            .expect("Drop text");
    }
    assert_eq!(text_drop_eff, DROPEFFECT_LINK);
    assert_eq!(*captured.lock().unwrap(), vec![real_file.clone()]);

    // Selecting path text and dragging with Shift must not move the actual file.
    captured.lock().unwrap().clear();
    let mut move_only = DROPEFFECT_MOVE;
    unsafe {
        target
            .Drop(&text_data, MK_SHIFT, pt, &mut move_only)
            .expect("Drop move-only text");
    }
    assert_eq!(move_only, DROPEFFECT_NONE);
    assert!(captured.lock().unwrap().is_empty());

    // 3. CF_UNICODETEXT with non-path plain text yields DragLeave and DROPEFFECT_NONE on Drop.
    let plain_text_data: IDataObject = MockExternalDataObject {
        attachments: None,
        hdrop_payload: None,
        unicode_text: Some("just some selected text".into()),
        fail_query_get_data: false,
    }
    .into();
    let mut plain_drop_eff = DROPEFFECT_COPY;
    unsafe {
        target
            .Drop(&plain_text_data, MODIFIERKEYS_FLAGS(0), pt, &mut plain_drop_eff)
            .expect("Drop plain text");
    }
    assert_eq!(plain_drop_eff, DROPEFFECT_NONE);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn virtual_attachments_are_lazy_unique_and_live_until_the_drop_target_closes() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::Win32::UI::Shell::{FD_FILESIZE, FILEDESCRIPTORW};

    let reads = Arc::new(AtomicUsize::new(0));
    let offer = |name: &str, len: u32| -> IDataObject {
        let mut descriptor = FILEDESCRIPTORW {
            dwFlags: FD_FILESIZE.0 as u32,
            nFileSizeLow: len,
            ..Default::default()
        };
        let mut wide = [0; 260];
        for (slot, ch) in wide.iter_mut().zip(name.encode_utf16()) {
            *slot = ch;
        }
        descriptor.cFileName = wide;
        let mut bytes = 2u32.to_le_bytes().to_vec();
        // SAFETY: FILEDESCRIPTORW is packed and fully initialized.
        let record = unsafe {
            std::slice::from_raw_parts((&raw const descriptor).cast::<u8>(), size_of::<FILEDESCRIPTORW>())
        };
        bytes.extend_from_slice(record);
        bytes.extend_from_slice(record);
        MockExternalDataObject {
            hdrop_payload: None,
            unicode_text: None,
            fail_query_get_data: true,
            attachments: Some((bytes, reads.clone())),
        }.into()
    };
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = captured.clone();
    let target: IDropTarget = FilesOleDropTarget {
        hwnd: 0,
        has_files: AtomicBool::new(false),
        attachments: Default::default(),
        handler: Arc::new(move |ev| {
            if let FilesDropEvent::Drop { files, .. } = ev {
                *sink.lock().unwrap() = files;
            }
            FilesDropEffect::Copy
        }),
    }.into();
    let data = offer("附件.txt", 3);
    let point = POINTL::default();
    let mut effect = DROPEFFECT_COPY;
    unsafe {
        target.DragEnter(&data, MK_CONTROL, point, &mut effect).unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        target.DragLeave().unwrap();
        assert_eq!(reads.load(Ordering::Relaxed), 0);
        target.DragEnter(&data, MK_CONTROL, point, &mut effect).unwrap();
        target.Drop(&data, MK_CONTROL, point, &mut effect).unwrap();
    }
    assert_eq!(effect, DROPEFFECT_COPY);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    let files = captured.lock().unwrap().clone();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].file_name(), files[1].file_name());
    assert_eq!(std::fs::read(&files[0]).unwrap(), b"one");
    assert_eq!(std::fs::read(&files[1]).unwrap(), b"two");
    drop(target);
    assert!(files.iter().all(|path| !path.exists()));
    assert!(virtual_files::receive(&offer("../outside", 3)).is_none());
    assert!(virtual_files::receive(&offer("short.txt", 4)).is_none());
}

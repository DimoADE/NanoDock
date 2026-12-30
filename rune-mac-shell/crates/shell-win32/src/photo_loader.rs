//! Win32 Known Folder resolution, native `IFileOpenDialog` folder picker, local photo directory
//! enumeration, and bounded WIC image decoding/downscaling for the Photos Memories widget.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode,
    IWICBitmapSource, IWICImagingFactory, IWICPalette, IWICStream, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICBitmapTransformFlipHorizontal,
    WICBitmapTransformFlipVertical, WICBitmapTransformOptions, WICBitmapTransformRotate0,
    WICBitmapTransformRotate90, WICBitmapTransformRotate180, WICBitmapTransformRotate270,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM, GetFileAttributesW,
    INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Downloads, FOLDERID_Pictures, FOS_FORCEFILESYSTEM,
    FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, PCWSTR};

use crate::raii::OwnedCoTaskMemPwstr;
use crate::{ComGuard, Result, ShellWin32Error};

const MAX_PHOTO_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_WIC_SOURCE_EDGE_PX: u32 = 16_384;
const MAX_PHOTO_LIST_LIMIT: usize = 128;
const EXIF_HEADER_READ_LIMIT_BYTES: usize = 128 * 1024;

/// Discrete thumbnail edge tiers (`QL-P0-04`) so varying DPIs and zoom steps share cache entries.
pub const THUMBNAIL_TIERS_PX: [u32; 3] = [96, 192, 384];

/// Process-wide decoded pixel allocation budget ceiling (`96 MiB`) preventing concurrent large
/// PNG/TIFF decodes from OOMing the shell process.
pub const MAX_DECODE_ALLOC_BYTES: usize = 96 * 1024 * 1024;

/// Snaps any requested thumbnail target size to the nearest discrete tier in
/// [`THUMBNAIL_TIERS_PX`] (`<= 96 -> 96`, `<= 192 -> 192`, `> 192 -> 384`).
#[inline]
pub fn snap_thumbnail_tier_px(target_px: u32) -> u32 {
    if target_px <= THUMBNAIL_TIERS_PX[0] {
        THUMBNAIL_TIERS_PX[0]
    } else if target_px <= THUMBNAIL_TIERS_PX[1] {
        THUMBNAIL_TIERS_PX[1]
    } else {
        THUMBNAIL_TIERS_PX[2]
    }
}

/// Process-wide blocking byte budget for concurrent image decodes (`Mutex<usize>` + `Condvar`).
pub struct DecodeMemoryBudget {
    max_bytes: usize,
    in_use: Mutex<usize>,
    available: Condvar,
}

/// RAII reservation guard returned by [`DecodeMemoryBudget::acquire`] / `try_acquire`.
/// Automatically releases reserved bytes and wakes waiting decoders on drop.
pub struct DecodeMemoryPermit<'a> {
    budget: &'a DecodeMemoryBudget,
    reserved_bytes: usize,
}

impl DecodeMemoryPermit<'_> {
    /// Returns the number of bytes reserved by this permit.
    #[inline]
    pub fn reserved_bytes(&self) -> usize { self.reserved_bytes }
}

impl Drop for DecodeMemoryPermit<'_> {
    fn drop(&mut self) {
        if self.reserved_bytes == 0 {
            return;
        }
        let mut used = self.budget.in_use.lock().unwrap_or_else(|e| e.into_inner());
        *used = used.saturating_sub(self.reserved_bytes);
        self.budget.available.notify_all();
    }
}

impl DecodeMemoryBudget {
    /// Creates a new decode memory budget capped at `max_bytes`.
    pub fn new(max_bytes: usize) -> Self {
        Self { max_bytes: max_bytes.max(1), in_use: Mutex::new(0), available: Condvar::new() }
    }

    /// Returns the process-wide decode budget capped at [`MAX_DECODE_ALLOC_BYTES`] (`96 MiB`).
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<DecodeMemoryBudget> = OnceLock::new();
        GLOBAL.get_or_init(|| Self::new(MAX_DECODE_ALLOC_BYTES))
    }

    /// Returns the hard byte ceiling of this budget.
    #[inline]
    pub fn max_bytes(&self) -> usize { self.max_bytes }

    /// Returns the number of bytes currently reserved across active permits.
    #[inline]
    pub fn in_use_bytes(&self) -> usize { *self.in_use.lock().unwrap_or_else(|e| e.into_inner()) }

    /// Blocks until `requested_bytes` (clamped to `max_bytes` so a single huge image never
    /// deadlocks) fits under the ceiling, returning an RAII [`DecodeMemoryPermit`].
    pub fn acquire(&self, requested_bytes: usize) -> DecodeMemoryPermit<'_> {
        let reserve = requested_bytes.min(self.max_bytes);
        if reserve == 0 {
            return DecodeMemoryPermit { budget: self, reserved_bytes: 0 };
        }
        let mut used = self.in_use.lock().unwrap_or_else(|e| e.into_inner());
        while used.saturating_add(reserve) > self.max_bytes {
            used = self.available.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used = used.saturating_add(reserve);
        DecodeMemoryPermit { budget: self, reserved_bytes: reserve }
    }

    /// Attempts to reserve `requested_bytes` without blocking.
    pub fn try_acquire(&self, requested_bytes: usize) -> Option<DecodeMemoryPermit<'_>> {
        let reserve = requested_bytes.min(self.max_bytes);
        if reserve == 0 {
            return Some(DecodeMemoryPermit { budget: self, reserved_bytes: 0 });
        }
        let mut used = self.in_use.lock().unwrap_or_else(|e| e.into_inner());
        if used.saturating_add(reserve) > self.max_bytes {
            return None;
        }
        *used = used.saturating_add(reserve);
        Some(DecodeMemoryPermit { budget: self, reserved_bytes: reserve })
    }
}

/// Metadata for a single local image file enumerated by [`list_photos_in_folder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoFileEntry {
    pub path: PathBuf,
    pub stem: String,
    pub modified_unix_secs: u64,
}

/// Decoded straight-alpha RGBA8 bitmap ready for GPU upload via `load_straight_rgba`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedPhotoRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Opens the native Win32 COM `IFileOpenDialog` in folder-picker mode (`FOS_PICKFOLDERS`).
///
/// Must be called from a dedicated STA worker thread (`ComGuard::init_sta()`) while any host
/// popover dismiss guard is temporarily paused so modal interaction never dismisses the sheet.
pub fn pick_folder_dialog(owner_hwnd: isize, title: &str) -> Option<PathBuf> {
    let _com = ComGuard::init_sta();
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;

    let existing_opts = unsafe { dialog.GetOptions() }.ok()?;
    let opts = existing_opts
        | FOS_PICKFOLDERS
        | FOS_FORCEFILESYSTEM
        | FOS_PATHMUSTEXIST
        | FOS_NOCHANGEDIR;
    unsafe { dialog.SetOptions(opts) }.ok()?;

    if !title.trim().is_empty() {
        let title_h = HSTRING::from(title.trim());
        let _ = unsafe { dialog.SetTitle(&title_h) };
    }

    let owner = if owner_hwnd != 0 {
        Some(HWND(owner_hwnd as *mut c_void))
    } else {
        None
    };
    unsafe { dialog.Show(owner) }.ok()?;

    let item = unsafe { dialog.GetResult() }.ok()?;
    let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let pwstr_guard = OwnedCoTaskMemPwstr::from_raw(pwstr)?;
    let path_str = pwstr_guard.to_string_lossy();
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// Resolves standard Windows Known Folders (`"pictures"`, `"desktop"`, `"downloads"`).
pub fn known_user_dir(kind: &str) -> Option<PathBuf> {
    let (folder_id, fallback_sub) = match kind.trim().to_ascii_lowercase().as_str() {
        "pictures" => (&FOLDERID_Pictures, "Pictures"),
        "desktop" => (&FOLDERID_Desktop, "Desktop"),
        "downloads" => (&FOLDERID_Downloads, "Downloads"),
        _ => return None,
    };

    let _com = ComGuard::init_sta();
    if let Ok(pwstr) = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }
        && let Some(guard) = OwnedCoTaskMemPwstr::from_raw(pwstr)
    {
        let path_str = guard.to_string_lossy();
        let trimmed = path_str.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }

    std::env::var_os("USERPROFILE").map(|profile| PathBuf::from(profile).join(fallback_sub))
}

fn is_supported_photo_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif")
        })
}

fn system_time_to_unix_nanos(t: Option<SystemTime>) -> u128 {
    t.and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

struct CachedPhotoWic {
    factory: Option<IWICImagingFactory>,
    _com: Option<ComGuard>,
}

impl CachedPhotoWic {
    fn new() -> Result<Self> {
        let com = ComGuard::init_sta_or_retain();
        let factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| {
                    ShellWin32Error::win32("CoCreateInstance(CLSID_WICImagingFactory)", e)
                })?;
        Ok(Self {
            factory: Some(factory),
            _com: Some(com),
        })
    }
}

impl Drop for CachedPhotoWic {
    fn drop(&mut self) {
        if crate::is_process_shutting_down() {
            std::mem::forget(self.factory.take());
            std::mem::forget(self._com.take());
            return;
        }
        let _ = self.factory.take();
        let _ = self._com.take();
    }
}

thread_local! {
    static THREAD_PHOTO_WIC: RefCell<Option<Rc<CachedPhotoWic>>> = const { RefCell::new(None) };
}

fn thread_wic_factory() -> Result<Rc<CachedPhotoWic>> {
    if let Ok(Some(existing)) = THREAD_PHOTO_WIC.try_with(|cell| cell.borrow().clone()) {
        return Ok(existing);
    }
    let created = Rc::new(CachedPhotoWic::new()?);
    let _ = THREAD_PHOTO_WIC.try_with(|cell| {
        *cell.borrow_mut() = Some(Rc::clone(&created));
    });
    Ok(created)
}

struct TopKPhotoItem {
    effective_ns: u128,
    stem_lower: String,
    entry: PhotoFileEntry,
}

impl PartialEq for TopKPhotoItem {
    fn eq(&self, other: &Self) -> bool {
        self.effective_ns == other.effective_ns && self.stem_lower == other.stem_lower
    }
}

impl Eq for TopKPhotoItem {}

impl Ord for TopKPhotoItem {
    /// Orders worse items as `Greater` so `BinaryHeap::peek()` holds the worst of the top-K,
    /// and `into_sorted_vec()` yields newest-first with ascending case-insensitive stem tie-break.
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .effective_ns
            .cmp(&self.effective_ns)
            .then_with(|| self.stem_lower.cmp(&other.stem_lower))
    }
}

impl PartialOrd for TopKPhotoItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Lists non-hidden image files inside `dir`, sorted newest-first with deterministic filename tie-break.
pub fn list_photos_in_folder(dir: &Path, limit: usize) -> Vec<PhotoFileEntry> {
    let cap = limit.min(MAX_PHOTO_LIST_LIMIT);
    if cap == 0 || !dir.is_dir() {
        return Vec::new();
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let hidden_or_system = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;
    let mut heap: BinaryHeap<TopKPhotoItem> = BinaryHeap::with_capacity(cap + 1);

    for dir_entry in read_dir.flatten() {
        let name = dir_entry.file_name().to_string_lossy().into_owned();
        if name.is_empty()
            || name.starts_with('.')
            || name.eq_ignore_ascii_case("desktop.ini")
        {
            continue;
        }
        let path = dir_entry.path();
        if !is_supported_photo_extension(&path) {
            continue;
        }
        let Ok(meta) = dir_entry.metadata() else {
            continue;
        };
        if !meta.is_file() || (meta.file_attributes() & hidden_or_system) != 0 {
            continue;
        }
        let mtime_ns = system_time_to_unix_nanos(meta.modified().ok());
        let ctime_ns = system_time_to_unix_nanos(meta.created().ok());
        let effective_ns = mtime_ns.max(ctime_ns);

        if heap.len() == cap
            && let Some(worst) = heap.peek()
            && effective_ns < worst.effective_ns
        {
            continue;
        }

        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&name)
            .to_string();
        let stem_lower = stem.to_ascii_lowercase();
        let candidate = TopKPhotoItem {
            effective_ns,
            stem_lower,
            entry: PhotoFileEntry {
                path,
                stem,
                modified_unix_secs: (effective_ns / 1_000_000_000) as u64,
            },
        };
        if heap.len() < cap {
            heap.push(candidate);
        } else if let Some(worst) = heap.peek()
            && candidate < *worst
        {
            let _ = heap.pop();
            heap.push(candidate);
        }
    }

    heap.into_sorted_vec()
        .into_iter()
        .map(|item| item.entry)
        .collect()
}

fn is_jpeg_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg"))
}

fn read_tiff_u16(tiff: &[u8], off: usize, le: bool) -> Option<u16> {
    let b: [u8; 2] = tiff.get(off..off.checked_add(2)?)?.try_into().ok()?;
    Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
}

fn read_tiff_u32(tiff: &[u8], off: usize, le: bool) -> Option<u32> {
    let b: [u8; 4] = tiff.get(off..off.checked_add(4)?)?.try_into().ok()?;
    Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
}

fn read_tiff_ifd_scalar(tiff: &[u8], entry_off: usize, le: bool) -> Option<u32> {
    match read_tiff_u16(tiff, entry_off.checked_add(2)?, le)? {
        3 => Some(u32::from(read_tiff_u16(tiff, entry_off.checked_add(8)?, le)?)),
        4 => read_tiff_u32(tiff, entry_off.checked_add(8)?, le),
        _ => None,
    }
}

fn tiff_byte_order(tiff: &[u8]) -> Option<bool> {
    match tiff.get(0..4)? {
        [b'I', b'I', 0x2A, 0x00] => Some(true),
        [b'M', b'M', 0x00, 0x2A] => Some(false),
        _ => None,
    }
}

fn parse_tiff_ifd0_orientation_and_next(tiff: &[u8], le: bool) -> Option<(Option<u16>, usize)> {
    let ifd0_off = read_tiff_u32(tiff, 4, le)? as usize;
    let count0 = usize::from(read_tiff_u16(tiff, ifd0_off, le)?).min(256);
    let entries0 = ifd0_off.checked_add(2)?;
    let mut orientation = None;
    for i in 0..count0 {
        let e = entries0.checked_add(i * 12)?;
        if read_tiff_u16(tiff, e, le)? == 0x0112 {
            let orient = read_tiff_u16(tiff, e + 8, le)?;
            if (1..=8).contains(&orient) {
                orientation = Some(orient);
            }
        }
    }
    let next_ifd = read_tiff_u32(tiff, entries0.checked_add(count0.checked_mul(12)?)?, le)
        .unwrap_or(0) as usize;
    Some((orientation, next_ifd))
}

fn parse_tiff_exif_orientation(tiff: &[u8]) -> Option<u16> {
    let le = tiff_byte_order(tiff)?;
    parse_tiff_ifd0_orientation_and_next(tiff, le)?.0
}

fn parse_tiff_exif_ifd1_thumbnail(tiff: &[u8]) -> Option<(Vec<u8>, u16)> {
    let le = tiff_byte_order(tiff)?;
    let (orient_opt, ifd1_off) = parse_tiff_ifd0_orientation_and_next(tiff, le)?;
    if ifd1_off == 0 {
        return None;
    }
    let count1 = usize::from(read_tiff_u16(tiff, ifd1_off, le)?).min(256);
    let entries1 = ifd1_off.checked_add(2)?;
    let (mut thumb_off, mut thumb_len) = (None, None);
    for i in 0..count1 {
        let e = entries1.checked_add(i * 12)?;
        match read_tiff_u16(tiff, e, le)? {
            0x0201 => thumb_off = read_tiff_ifd_scalar(tiff, e, le).map(|v| v as usize),
            0x0202 => thumb_len = read_tiff_ifd_scalar(tiff, e, le).map(|v| v as usize),
            _ => {}
        }
    }
    let (off, len) = (thumb_off?, thumb_len?);
    if len < 64 {
        return None;
    }
    let slice = tiff.get(off..off.checked_add(len)?)?;
    slice.starts_with(&[0xFF, 0xD8]).then(|| (slice.to_vec(), orient_opt.unwrap_or(1)))
}

fn find_jpeg_app1_exif_tiff(bytes: &[u8]) -> Option<&[u8]> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut pos = 2usize;
    while pos + 4 <= bytes.len() && bytes[pos] == 0xFF {
        let marker = bytes[pos + 1];
        if marker == 0xFF {
            pos += 1;
            continue;
        }
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            pos += 2;
            continue;
        }
        let seg_len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        if seg_len < 2 || pos + 2 + seg_len > bytes.len() {
            break;
        }
        if marker == 0xE1 && seg_len >= 8 && &bytes[pos + 4..pos + 10] == b"Exif\0\0" {
            return Some(&bytes[pos + 10..pos + 2 + seg_len]);
        }
        pos += 2 + seg_len;
    }
    None
}

/// Returns `true` when `path` is a Windows cloud online-only placeholder (`FS-P0-04`).
/// Uses `GetFileAttributesW` only so it never opens a handle or triggers cloud hydration.
pub fn is_cloud_online_only(path: &Path) -> bool {
    const ONLINE_MASK: u32 = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
        | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
        | FILE_ATTRIBUTE_OFFLINE.0;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path.
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & ONLINE_MASK) != 0
}

/// Fast-path JPEG EXIF embedded-thumbnail extractor (`QL-P0-04`).
///
/// Reads at most the first `128 KiB` of `path`, parses APP1 Exif TIFF IFD0 (orientation) +
/// IFD1 (`0x0201` `JPEGInterchangeFormat` + `0x0202` `JPEGInterchangeFormatLength`), and returns
/// `(embedded_jpeg_bytes, exif_orientation)` when present.
pub fn extract_jpeg_exif_thumbnail_bytes(path: &Path) -> Option<(Vec<u8>, u16)> {
    if is_cloud_online_only(path) {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut buf = Vec::with_capacity(32 * 1024);
    file.take(EXIF_HEADER_READ_LIMIT_BYTES as u64)
        .read_to_end(&mut buf)
        .ok()?;
    parse_tiff_exif_ifd1_thumbnail(find_jpeg_app1_exif_tiff(&buf)?)
}

fn is_black_letterbox_row(rgba: &[u8], width: usize, row: usize) -> bool {
    let start = row * width * 4;
    rgba[start..start + width * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .all(|px| px[0] <= 14 && px[1] <= 14 && px[2] <= 14 && px[3] >= 240)
}

fn is_black_letterbox_col(rgba: &[u8], width: usize, height: usize, col: usize) -> bool {
    (0..height).all(|y| {
        let i = (y * width + col) * 4;
        rgba[i] <= 14 && rgba[i + 1] <= 14 && rgba[i + 2] <= 14 && rgba[i + 3] >= 240
    })
}

fn trim_uniform_black_letterbox(photo: DecodedPhotoRgba, orientation: u16) -> DecodedPhotoRgba {
    let (w, h) = (photo.width as usize, photo.height as usize);
    if w < 16 || h < 16 || photo.rgba.len() != w * h * 4 {
        return photo;
    }
    if !matches!(orientation, 5..=8) {
        let top = (0..h / 4).take_while(|&r| is_black_letterbox_row(&photo.rgba, w, r)).count();
        let bot = (0..h / 4).take_while(|&r| is_black_letterbox_row(&photo.rgba, w, h - 1 - r)).count();
        if top >= 2 && bot >= 2 && top.abs_diff(bot) <= 4 && h > top + bot + h / 2 {
            let new_h = h - top - bot;
            return DecodedPhotoRgba {
                width: photo.width,
                height: new_h as u32,
                rgba: photo.rgba[top * w * 4..(top + new_h) * w * 4].to_vec(),
            };
        }
        return photo;
    }
    let left = (0..w / 4).take_while(|&c| is_black_letterbox_col(&photo.rgba, w, h, c)).count();
    let right = (0..w / 4).take_while(|&c| is_black_letterbox_col(&photo.rgba, w, h, w - 1 - c)).count();
    if left >= 2 && right >= 2 && left.abs_diff(right) <= 4 && w > left + right + w / 2 {
        let new_w = w - left - right;
        let mut cropped = Vec::with_capacity(new_w * h * 4);
        for y in 0..h {
            let start = (y * w + left) * 4;
            cropped.extend_from_slice(&photo.rgba[start..start + new_w * 4]);
        }
        return DecodedPhotoRgba { width: new_w as u32, height: photo.height, rgba: cropped };
    }
    photo
}

pub(crate) fn extract_exif_orientation(bytes: &[u8], frame: Option<&IWICBitmapFrameDecode>) -> u16 {
    // 1. Direct JPEG APP1 (`FF E1 <len> "Exif\0\0"`) scan.
    if let Some(tiff) = find_jpeg_app1_exif_tiff(bytes)
        && let Some(orient) = parse_tiff_exif_orientation(tiff)
    {
        return orient;
    }
    // 2. Direct WebP RIFF `EXIF` chunk scan.
    if bytes.len() >= 20 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        let mut pos = 12usize;
        while pos + 8 <= bytes.len() {
            let chunk_id = &bytes[pos..pos + 4];
            let chunk_len = u32::from_le_bytes([
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]) as usize;
            let payload_start = pos + 8;
            let Some(payload_end) = payload_start.checked_add(chunk_len) else {
                break;
            };
            if payload_end > bytes.len() {
                break;
            }
            if chunk_id == b"EXIF" {
                let payload = &bytes[payload_start..payload_end];
                let tiff = payload.strip_prefix(b"Exif\0\0").unwrap_or(payload);
                if let Some(orient) = parse_tiff_exif_orientation(tiff) {
                    return orient;
                }
            }
            pos = payload_end + (chunk_len & 1);
        }
    }
    // 3. Fallback to WIC metadata query reader.
    if let Some(f) = frame
        && let Ok(reader) = unsafe { f.GetMetadataQueryReader() }
    {
        for query in ["/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
            let q = HSTRING::from(query);
            let mut prop = PROPVARIANT::default();
            if unsafe { reader.GetMetadataByName(&q, &mut prop) }.is_ok()
                && let Ok(v) = prop.to_string().trim().parse::<u16>()
                && (1..=8).contains(&v)
            {
                return v;
            }
        }
    }
    1
}

pub(crate) fn exif_orientation_to_wic_transform(orientation: u16) -> WICBitmapTransformOptions {
    match orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(
            WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
        ),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(
            WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0,
        ),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

pub(crate) fn unpremultiply_pbgra_to_straight_rgba(pbgra: &[u8]) -> Vec<u8> {
    let pixels = pbgra.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &[b_pm, g_pm, r_pm, a] in pixels {
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[r_pm, g_pm, b_pm, 255]);
        } else {
            let a32 = u32::from(a);
            let half = a32 / 2;
            let r = ((u32::from(r_pm) * 255 + half) / a32).min(255) as u8;
            let g = ((u32::from(g_pm) * 255 + half) / a32).min(255) as u8;
            let b = ((u32::from(b_pm) * 255 + half) / a32).min(255) as u8;
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    rgba
}

fn estimate_decode_budget_bytes(
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    is_jpeg_dct: bool,
) -> usize {
    let dst_bytes = (dst_w as usize).saturating_mul(dst_h as usize).saturating_mul(4);
    let dct_div = if is_jpeg_dct {
        match src_w.max(src_h).max(1) / dst_w.max(dst_h).max(1) {
            8.. => 8usize,
            4..=7 => 4,
            2..=3 => 2,
            _ => 1,
        }
    } else {
        1
    };
    let w = (src_w as usize).div_ceil(dct_div);
    let h = (src_h as usize).div_ceil(dct_div);
    w.saturating_mul(h).saturating_mul(4).saturating_add(dst_bytes.saturating_mul(2))
}

fn scaled_dimensions(width: u32, height: u32, cap: u32) -> (u32, u32, bool) {
    let max_dim = width.max(height);
    if max_dim <= cap {
        return (width, height, false);
    }
    let scale = f64::from(cap) / f64::from(max_dim);
    let tw = ((f64::from(width) * scale).round() as u32).max(1);
    let th = ((f64::from(height) * scale).round() as u32).max(1);
    (tw, th, true)
}

fn wic_scale(
    factory: &IWICImagingFactory,
    source: IWICBitmapSource,
    tw: u32,
    th: u32,
    needs_scale: bool,
) -> Result<IWICBitmapSource> {
    if !needs_scale {
        return Ok(source);
    }
    let scaler = unsafe { factory.CreateBitmapScaler() }
        .map_err(|e| ShellWin32Error::win32("IWICImagingFactory::CreateBitmapScaler", e))?;
    unsafe { scaler.Initialize(&source, tw, th, WICBitmapInterpolationModeFant) }
        .map_err(|e| ShellWin32Error::win32("IWICBitmapScaler::Initialize", e))?;
    Ok(scaler.into())
}

fn wic_rotate(
    factory: &IWICImagingFactory,
    source: IWICBitmapSource,
    transform: WICBitmapTransformOptions,
) -> Result<IWICBitmapSource> {
    if transform == WICBitmapTransformRotate0 {
        return Ok(source);
    }
    let rotator = unsafe { factory.CreateBitmapFlipRotator() }
        .map_err(|e| ShellWin32Error::win32("IWICImagingFactory::CreateBitmapFlipRotator", e))?;
    if unsafe { rotator.Initialize(&source, transform) }.is_ok() {
        Ok(rotator.into())
    } else {
        Ok(source)
    }
}

fn wic_to_pbgra(
    factory: &IWICImagingFactory,
    source: IWICBitmapSource,
) -> Result<IWICBitmapSource> {
    let converter = unsafe { factory.CreateFormatConverter() }
        .map_err(|e| ShellWin32Error::win32("IWICImagingFactory::CreateFormatConverter", e))?;
    unsafe {
        converter.Initialize(
            &source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
    }
    .map_err(|e| ShellWin32Error::win32("IWICFormatConverter::Initialize(32bppPBGRA)", e))?;
    Ok(converter.into())
}

fn build_wic_pipeline(
    factory: &IWICImagingFactory,
    frame: IWICBitmapFrameDecode,
    transform: WICBitmapTransformOptions,
    cap: u32,
    is_jpeg: bool,
) -> Result<(u32, u32, u32, u32, IWICBitmapSource)> {
    let mut src_w: u32 = 0;
    let mut src_h: u32 = 0;
    unsafe { frame.GetSize(&mut src_w, &mut src_h) }
        .map_err(|e| ShellWin32Error::win32("IWICBitmapFrameDecode::GetSize", e))?;
    if src_w == 0 || src_h == 0 || src_w > MAX_WIC_SOURCE_EDGE_PX || src_h > MAX_WIC_SOURCE_EDGE_PX {
        return Err(ShellWin32Error::InvalidState(format!(
            "unsupported photo dimensions {src_w}x{src_h}"
        )));
    }
    let (tw, th, needs_scale) = scaled_dimensions(src_w, src_h, cap);
    let src: IWICBitmapSource = frame.into();

    // JPEG (opaque): attach scaler directly to frame so WIC runs native DCT 1/2, 1/4, 1/8 downscale.
    // Non-JPEG: convert to premultiplied 32bppPBGRA before scaling to prevent dark transparent halos.
    let pipeline_source = if is_jpeg {
        let s = wic_scale(factory, src, tw, th, needs_scale)?;
        let r = wic_rotate(factory, s, transform)?;
        wic_to_pbgra(factory, r)?
    } else {
        let p = wic_to_pbgra(factory, src)?;
        let s = wic_scale(factory, p, tw, th, needs_scale)?;
        wic_rotate(factory, s, transform)?
    };

    let mut dst_w: u32 = 0;
    let mut dst_h: u32 = 0;
    unsafe { pipeline_source.GetSize(&mut dst_w, &mut dst_h) }
        .map_err(|e| ShellWin32Error::win32("IWICBitmapSource::GetSize", e))?;
    Ok((src_w, src_h, dst_w, dst_h, pipeline_source))
}

fn decode_photo_bytes_rgba_inner(
    bytes: &[u8],
    max_edge_px: u32,
    override_orientation: Option<u16>,
) -> Result<(DecodedPhotoRgba, u32, u32)> {
    if bytes.is_empty() {
        return Err(ShellWin32Error::InvalidState("empty photo bytes".into()));
    }
    let cached_wic = thread_wic_factory()?;
    let factory = cached_wic
        .factory
        .as_ref()
        .ok_or_else(|| ShellWin32Error::InvalidState("WIC factory unavailable".into()))?;
    let stream: IWICStream = unsafe { factory.CreateStream() }
        .map_err(|e| ShellWin32Error::win32("IWICImagingFactory::CreateStream", e))?;
    unsafe { stream.InitializeFromMemory(bytes) }
        .map_err(|e| ShellWin32Error::win32("IWICStream::InitializeFromMemory", e))?;
    let decoder = unsafe {
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    }
    .map_err(|e| ShellWin32Error::win32("IWICImagingFactory::CreateDecoderFromStream", e))?;
    let frame = unsafe { decoder.GetFrame(0) }
        .map_err(|e| ShellWin32Error::win32("IWICBitmapDecoder::GetFrame(0)", e))?;

    let orientation =
        override_orientation.unwrap_or_else(|| extract_exif_orientation(bytes, Some(&frame)));
    let transform = exif_orientation_to_wic_transform(orientation);
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8]);
    let (src_w, src_h, dst_w, dst_h, final_source) =
        build_wic_pipeline(factory, frame, transform, max_edge_px.max(16), is_jpeg)?;
    let (orig_w, orig_h) = if (transform.0 & 1) != 0 {
        (src_h, src_w)
    } else {
        (src_w, src_h)
    };

    let stride = dst_w
        .checked_mul(4)
        .ok_or_else(|| ShellWin32Error::InvalidState("photo stride overflow".into()))?;
    let total_bytes = (stride as usize)
        .checked_mul(dst_h as usize)
        .ok_or_else(|| ShellWin32Error::InvalidState("photo byte size overflow".into()))?;
    let _budget_permit = DecodeMemoryBudget::global()
        .acquire(estimate_decode_budget_bytes(src_w, src_h, dst_w, dst_h, is_jpeg));

    let mut pbgra = vec![0u8; total_bytes];
    unsafe { final_source.CopyPixels(std::ptr::null(), stride, &mut pbgra) }
        .map_err(|e| ShellWin32Error::win32("IWICBitmapSource::CopyPixels", e))?;
    Ok((
        DecodedPhotoRgba {
            width: dst_w,
            height: dst_h,
            rgba: unpremultiply_pbgra_to_straight_rgba(&pbgra),
        },
        orig_w,
        orig_h,
    ))
}

/// Decodes in-memory image bytes (JPEG, PNG, WebP, TIFF, BMP, GIF, ICO, or embedded RAW/PSD/archive
/// JPEG previews) via Win32 WIC, honoring EXIF orientation, using native JPEG DCT downscaling and
/// the process-wide [`DecodeMemoryBudget`], and returning straight-alpha RGBA8 pixels.
pub fn decode_photo_bytes_rgba(bytes: &[u8], max_edge_px: u32) -> Result<DecodedPhotoRgba> {
    decode_photo_bytes_rgba_inner(bytes, max_edge_px, None).map(|(decoded, _, _)| decoded)
}

/// Decodes a local image file via Win32 WIC, applying EXIF orientation and scaling down
/// proportionally so `max(w, h) <= max_edge_px`, returning `(decoded, orig_w, orig_h)` where
/// `(orig_w, orig_h)` are the EXIF-oriented source dimensions prior to downscaling.
pub fn decode_photo_file_rgba_with_source_size(
    path: &Path,
    max_edge_px: u32,
) -> Result<(DecodedPhotoRgba, u32, u32)> {
    if is_cloud_online_only(path) {
        return Err(ShellWin32Error::InvalidState(
            "photo is a cloud online-only placeholder".into(),
        ));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| ShellWin32Error::InvalidState(format!("photo metadata failed: {e}")))?;
    if !meta.is_file() {
        return Err(ShellWin32Error::InvalidState("photo path is not a file".into()));
    }
    if meta.len() == 0 {
        return Err(ShellWin32Error::InvalidState("photo file is empty".into()));
    }
    if meta.len() > MAX_PHOTO_FILE_BYTES {
        return Err(ShellWin32Error::InvalidState(format!(
            "photo file size out of range ({} bytes)",
            meta.len()
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| ShellWin32Error::InvalidState(format!("photo read failed: {e}")))?;
    decode_photo_bytes_rgba_inner(&bytes, max_edge_px, None)
}

/// Decodes a local image file via Win32 WIC, applying EXIF orientation and scaling down
/// proportionally so `max(w, h) <= max_edge_px`, returning straight-alpha RGBA8 pixels.
///
/// For JPEG files requested at `max_edge_px <= 192`, attempts the EXIF IFD1 embedded thumbnail
/// fast path first (reading at most `128 KiB` and trimming symmetric black letterbox bars).
pub fn decode_photo_file_rgba(path: &Path, max_edge_px: u32) -> Result<DecodedPhotoRgba> {
    if is_cloud_online_only(path) {
        return Err(ShellWin32Error::InvalidState(
            "photo is a cloud online-only placeholder".into(),
        ));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| ShellWin32Error::InvalidState(format!("photo metadata failed: {e}")))?;
    if !meta.is_file() {
        return Err(ShellWin32Error::InvalidState("photo path is not a file".into()));
    }
    if meta.len() == 0 {
        return Err(ShellWin32Error::InvalidState("photo file is empty".into()));
    }

    if max_edge_px <= THUMBNAIL_TIERS_PX[1]
        && is_jpeg_extension(path)
        && let Some((thumb_bytes, orientation)) = extract_jpeg_exif_thumbnail_bytes(path)
        && let Ok((decoded, _, _)) =
            decode_photo_bytes_rgba_inner(&thumb_bytes, max_edge_px, Some(orientation))
    {
        let trimmed = trim_uniform_black_letterbox(decoded, orientation);
        if trimmed.width.max(trimmed.height) >= max_edge_px.min(120) {
            return Ok(trimmed);
        }
    }

    if meta.len() > MAX_PHOTO_FILE_BYTES {
        return Err(ShellWin32Error::InvalidState(format!(
            "photo file size out of range ({} bytes)",
            meta.len()
        )));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| ShellWin32Error::InvalidState(format!("photo read failed: {e}")))?;
    decode_photo_bytes_rgba(&bytes, max_edge_px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_and_decode_local_png_round_trip_and_downscale() {
        let tmp = std::env::temp_dir().join(format!(
            "rune_photo_loader_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("create temp dir");

        let mut pixels = Vec::with_capacity(128 * 64 * 4);
        for y in 0..64u8 {
            for x in 0..128u8 {
                pixels.extend_from_slice(&[x.saturating_mul(2), y.saturating_mul(4), 180, 255]);
            }
        }
        let png = crate::encode_rgba_png_wic(128, 64, &pixels).expect("encode PNG");
        let photo_path = tmp.join("mountain_sunset.png");
        std::fs::write(&photo_path, png).expect("write PNG");
        std::fs::write(tmp.join("desktop.ini"), b"[.ShellClassInfo]").expect("write desktop.ini");
        std::fs::write(tmp.join("notes.txt"), b"ignored").expect("write txt");

        let list = list_photos_in_folder(&tmp, 16);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].stem, "mountain_sunset");
        assert_eq!(list[0].path, photo_path);

        let full = decode_photo_file_rgba(&photo_path, 512).expect("decode full");
        assert_eq!((full.width, full.height), (128, 64));
        assert_eq!(full.rgba.len(), 128 * 64 * 4);

        let scaled = decode_photo_file_rgba(&photo_path, 64).expect("decode downscaled");
        assert_eq!((scaled.width, scaled.height), (64, 32));
        assert_eq!(scaled.rgba.len(), 64 * 32 * 4);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extract_exif_orientation_parses_jpeg_app1_and_unpremultiplies_cleanly() {
        // Minimal JPEG SOI + APP1 Exif (little-endian TIFF IFD0 with 1 tag: 0x0112 SHORT count=1 val=6).
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let mut app1 = Vec::new();
        app1.extend_from_slice(b"Exif\0\0");
        app1.extend_from_slice(b"II"); // little-endian
        app1.extend_from_slice(&42u16.to_le_bytes());
        app1.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset = 8
        app1.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        app1.extend_from_slice(&0x0112u16.to_le_bytes()); // Orientation tag
        app1.extend_from_slice(&3u16.to_le_bytes()); // Type = SHORT
        app1.extend_from_slice(&1u32.to_le_bytes()); // Count = 1
        app1.extend_from_slice(&6u16.to_le_bytes()); // Value = 6 (Rotate 90 CW)
        app1.extend_from_slice(&0u16.to_le_bytes()); // padding
        app1.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        let seg_len = (app1.len() + 2) as u16;
        jpeg.extend_from_slice(&seg_len.to_be_bytes());
        jpeg.extend_from_slice(&app1);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);

        assert_eq!(extract_exif_orientation(&jpeg, None), 6);
        assert_eq!(
            exif_orientation_to_wic_transform(6),
            WICBitmapTransformRotate90
        );

        // Premultiplied PBGRA [B=0, G=64, R=128, A=128] -> straight RGBA [R=255, G=128, B=0, A=128],
        // and transparent [0, 0, 0, 0] stays [0, 0, 0, 0].
        let rgba = unpremultiply_pbgra_to_straight_rgba(&[0, 64, 128, 128, 0, 0, 0, 0]);
        assert_eq!(rgba, vec![255, 128, 0, 128, 0, 0, 0, 0]);
    }
}

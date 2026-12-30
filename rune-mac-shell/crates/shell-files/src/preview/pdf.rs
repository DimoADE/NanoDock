//! Native Windows WinRT PDF page rasterizer (`Windows.Data.Pdf.PdfDocument`) with a cross-tab
//! shared bounded LRU page cache (`QL-P1-02`).
//!
//! Uses `std::future::IntoFuture` + `mpsc::sync_channel` with strict timeouts instead of blocking
//! WinRT synchronous wait calls.

use std::collections::{HashMap, VecDeque};
use std::fmt::Display;
use std::fs::File;
use std::future::IntoFuture;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant, UNIX_EPOCH};

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{
    Buffer, DataReader, DataWriter, InMemoryRandomAccessStream, InputStreamOptions,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx};
use windows::core::GUID;

use crate::model::PdfPagePreview;
use crate::model::path_ext::to_extended_win32_path;
use crate::win_shell::cloud::is_online_only_path;

/// Maximum number of rasterized PDF pages retained in the shared cross-tab LRU cache.
pub const MAX_PDF_CACHE_PAGES: usize = 24;
/// Maximum total RGBA pixel bytes retained in the shared cross-tab LRU cache (64 MiB).
pub const MAX_PDF_CACHE_BYTES: usize = 64 * 1024 * 1024;

const MAX_PDF_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_RENDERED_STREAM_BYTES: usize = 64 * 1024 * 1024;
const MIN_RENDER_WIDTH_PX: u32 = 200;
const MAX_RENDER_WIDTH_PX: u32 = 1_600;
const DEFAULT_FIRST_PAGE_WIDTH_PX: u32 = 900;
const WINRT_PDF_TIMEOUT: Duration = Duration::from_secs(8);
/// Windows WIC BMP encoder CLSID (`BitmapEncoder::BmpEncoderId`).
const BMP_ENCODER_CLSID: GUID = GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782);

static MTA_KEEPALIVE: OnceLock<isize> = OnceLock::new();
static SHARED_PDF_CACHE: OnceLock<Mutex<PdfPageCache>> = OnceLock::new();

thread_local! {
    static THREAD_COM_READY: AtomicBool = const { AtomicBool::new(false) };
}

/// Cache key identifying a rasterized PDF page at a quantized render width.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PdfPageCacheKey {
    pub source_key: String,
    pub mtime_secs: i64,
    pub page_index: u32,
    pub width_bucket: u32,
}

impl PdfPageCacheKey {
    /// Builds a normalized cache key, snapping `target_width_px` to 64 px buckets inside
    /// `200..=1600` to maximize cache hits across minor inspector resizes.
    #[must_use]
    pub fn new(source_key: String, mtime_secs: i64, page_index: u32, target_width_px: u32) -> Self {
        Self {
            source_key,
            mtime_secs,
            page_index,
            width_bucket: quantize_pdf_width(target_width_px),
        }
    }
}

/// Quantizes requested PDF render width into `200..=1600` px rounded to 64 px steps.
#[must_use]
pub fn quantize_pdf_width(target_width_px: u32) -> u32 {
    let clamped = target_width_px.clamp(MIN_RENDER_WIDTH_PX, MAX_RENDER_WIDTH_PX);
    clamped.div_ceil(64).saturating_mul(64).min(MAX_RENDER_WIDTH_PX)
}

/// Bounded cross-tab LRU cache of rasterized PDF page bitmaps (`QL-P1-02`).
#[derive(Debug)]
pub struct PdfPageCache {
    max_pages: usize,
    max_bytes: usize,
    total_bytes: usize,
    order: VecDeque<PdfPageCacheKey>,
    entries: HashMap<PdfPageCacheKey, PdfPagePreview>,
}

impl Default for PdfPageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PdfPageCache {
    /// Creates a cache bounded by `MAX_PDF_CACHE_PAGES` (24) and `MAX_PDF_CACHE_BYTES` (64 MiB).
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(MAX_PDF_CACHE_PAGES, MAX_PDF_CACHE_BYTES)
    }

    /// Creates a cache with custom page-count and byte limits.
    #[must_use]
    pub fn with_limits(max_pages: usize, max_bytes: usize) -> Self {
        Self {
            max_pages: max_pages.max(1),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    /// Looks up a cached page and promotes it to most-recently-used.
    pub fn lookup(&mut self, key: &PdfPageCacheKey) -> Option<PdfPagePreview> {
        let page = self.entries.get(key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(item) = self.order.remove(pos)
        {
            self.order.push_back(item);
        }
        Some(page)
    }

    /// Inserts or replaces a rasterized page, evicting least-recently-used pages to stay within
    /// both `max_pages` and `max_bytes`.
    pub fn insert(&mut self, key: PdfPageCacheKey, page: PdfPagePreview) {
        let entry_bytes = page.rgba.len();
        if entry_bytes > self.max_bytes {
            return;
        }
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.rgba.len());
            self.order.retain(|k| k != &key);
        }

        while self.entries.len() >= self.max_pages
            || self.total_bytes.saturating_add(entry_bytes) > self.max_bytes
        {
            let Some(oldest) = self.order.pop_front() else { break };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.rgba.len());
            }
        }

        self.total_bytes = self.total_bytes.saturating_add(entry_bytes);
        self.order.push_back(key.clone());
        self.entries.insert(key, page);
    }

    /// Returns the number of cached PDF pages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the cache contains no pages.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the total RGBA pixel bytes currently retained in cache.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Clears all cached pages.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.total_bytes = 0;
    }
}

/// Returns the process-wide shared PDF page cache (`24` pages / `64 MiB` max).
#[must_use]
pub fn shared_pdf_page_cache() -> &'static Mutex<PdfPageCache> {
    SHARED_PDF_CACHE.get_or_init(|| Mutex::new(PdfPageCache::new()))
}

/// Renders a PDF page from disk with strict `OnlineOnly` guard and shared cross-tab LRU caching.
pub fn render_pdf_page_cached(
    path: &Path,
    page_index: u32,
    target_width_px: u32,
) -> io::Result<PdfPagePreview> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before rendering PDF",
        ));
    }

    let meta = std::fs::metadata(&io_path)?;
    if meta.len() > MAX_PDF_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("PDF exceeds {MAX_PDF_FILE_BYTES} byte preview limit"),
        ));
    }

    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    let cache_key = PdfPageCacheKey::new(
        path.to_string_lossy().to_ascii_lowercase(),
        mtime_secs,
        page_index,
        target_width_px,
    );

    if let Ok(mut guard) = shared_pdf_page_cache().lock()
        && let Some(hit) = guard.lookup(&cache_key)
    {
        return Ok(hit);
    }

    let mut file = File::open(&io_path)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.by_ref().take(MAX_PDF_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_PDF_FILE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "PDF file exceeded read cap"));
    }

    let rendered = render_pdf_page_from_bytes(&bytes, page_index, cache_key.width_bucket)?;
    if let Ok(mut guard) = shared_pdf_page_cache().lock() {
        guard.insert(cache_key, rendered.clone());
    }
    Ok(rendered)
}

/// Renders the first page (index `0`) of an in-memory PDF byte slice (e.g. from an archive entry)
/// and returns `(total_pages, Option<PdfPagePreview>)` with zero disk writes.
pub fn render_pdf_first_page_from_bytes(
    bytes: &[u8],
    target_width_px: u32,
) -> io::Result<(u32, Option<PdfPagePreview>)> {
    let width = if target_width_px == 0 {
        DEFAULT_FIRST_PAGE_WIDTH_PX
    } else {
        target_width_px
    };
    let doc = load_pdf_document_from_bytes(bytes)?;
    let total_pages = doc.PageCount().map_err(|e| win_err("PdfDocument::PageCount", e))?;
    if total_pages == 0 {
        return Ok((0, None));
    }
    let page = render_pdf_page_from_doc(&doc, 0, total_pages, width)?;
    Ok((total_pages, Some(page)))
}

/// Renders the requested 0-based `page_index` of an in-memory PDF byte slice at `target_width_px`
/// (clamped to `200..=1600` px) into a straight-alpha RGBA8 `PdfPagePreview`.
pub fn render_pdf_page_from_bytes(
    bytes: &[u8],
    page_index: u32,
    target_width_px: u32,
) -> io::Result<PdfPagePreview> {
    let doc = load_pdf_document_from_bytes(bytes)?;
    let total_pages = doc.PageCount().map_err(|e| win_err("PdfDocument::PageCount", e))?;
    if page_index >= total_pages {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("PDF page index {page_index} out of bounds (total {total_pages})"),
        ));
    }
    render_pdf_page_from_doc(&doc, page_index, total_pages, target_width_px)
}

fn win_err(ctx: &str, err: impl Display) -> io::Error {
    io::Error::other(format!("{ctx} failed: {err}"))
}

fn ensure_winrt_com_mta() -> io::Result<()> {
    let _ = MTA_KEEPALIVE.get_or_init(|| {
        // SAFETY: `CoIncrementMTAUsage` is thread-safe and keeps the process MTA alive.
        unsafe { CoIncrementMTAUsage() }
            .map(|cookie| cookie.0 as isize)
            .unwrap_or(0)
    });

    THREAD_COM_READY.with(|ready| {
        if ready.load(Ordering::Relaxed) {
            return Ok(());
        }
        // SAFETY: Initializes COM MTA for the current worker thread if not yet initialized.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() || hr == RPC_E_CHANGED_MODE {
            ready.store(true, Ordering::Relaxed);
            Ok(())
        } else {
            Err(io::Error::other(format!("CoInitializeEx failed: {hr:?}")))
        }
    })
}

struct ChannelWaker(mpsc::SyncSender<()>);

impl Wake for ChannelWaker {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

/// Awaits any WinRT `IAsyncOperation` / `IAsyncAction` / `IAsyncOperationWithProgress` via its
/// `IntoFuture` completion handler + `mpsc::sync_channel` with a bounded timeout (non-blocking).
fn await_winrt_future<F, T>(op: F, timeout: Duration) -> io::Result<T>
where
    F: IntoFuture<Output = windows::core::Result<T>>,
{
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    let waker = Waker::from(Arc::new(ChannelWaker(tx)));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(op.into_future());
    let deadline = Instant::now() + timeout;

    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(Ok(val)) => return Ok(val),
            Poll::Ready(Err(err)) => return Err(win_err("WinRT PDF async", err)),
            Poll::Pending => {
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "WinRT PDF async operation timed out",
                    ));
                };
                match rx.recv_timeout(remaining) {
                    Ok(()) => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "WinRT PDF async operation timed out",
                        ));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(io::Error::other(
                            "WinRT PDF completion channel disconnected unexpectedly",
                        ));
                    }
                }
            }
        }
    }
}

fn load_pdf_document_from_bytes(bytes: &[u8]) -> io::Result<PdfDocument> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_PDF_FILE_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid PDF byte length"));
    }
    ensure_winrt_com_mta()?;

    let writer = DataWriter::new().map_err(|e| win_err("DataWriter::new", e))?;
    writer.WriteBytes(bytes).map_err(|e| win_err("DataWriter::WriteBytes", e))?;
    let ibuf = writer.DetachBuffer().map_err(|e| win_err("DataWriter::DetachBuffer", e))?;

    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| win_err("InMemoryRandomAccessStream::new", e))?;
    let write_op = stream.WriteAsync(&ibuf).map_err(|e| win_err("stream::WriteAsync", e))?;
    let _ = await_winrt_future(write_op, WINRT_PDF_TIMEOUT)?;
    let flush_op = stream.FlushAsync().map_err(|e| win_err("stream::FlushAsync", e))?;
    let _ = await_winrt_future(flush_op, WINRT_PDF_TIMEOUT)?;
    stream.Seek(0).map_err(|e| win_err("stream::Seek", e))?;

    let load_op = PdfDocument::LoadFromStreamAsync(&stream)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("LoadFromStreamAsync: {e}")))?;
    await_winrt_future(load_op, WINRT_PDF_TIMEOUT)
}

fn render_pdf_page_from_doc(
    doc: &PdfDocument,
    page_index: u32,
    total_pages: u32,
    target_width_px: u32,
) -> io::Result<PdfPagePreview> {
    let page = doc.GetPage(page_index).map_err(|e| win_err("PdfDocument::GetPage", e))?;
    let page_size = page.Size().map_err(|e| win_err("PdfPage::Size", e))?;
    let clamped_w = target_width_px.clamp(MIN_RENDER_WIDTH_PX, MAX_RENDER_WIDTH_PX);
    let aspect = if page_size.Width > 1.0 && page_size.Height > 1.0 {
        f64::from(page_size.Height) / f64::from(page_size.Width)
    } else {
        1.414
    };
    let dest_h = ((f64::from(clamped_w) * aspect).round() as u32).clamp(64, 3_200);

    let options = PdfPageRenderOptions::new().map_err(|e| win_err("PdfPageRenderOptions", e))?;
    options.SetDestinationWidth(clamped_w).map_err(|e| win_err("SetDestinationWidth", e))?;
    options.SetDestinationHeight(dest_h).map_err(|e| win_err("SetDestinationHeight", e))?;
    options.SetBitmapEncoderId(BMP_ENCODER_CLSID).map_err(|e| win_err("SetBitmapEncoderId", e))?;

    let out_stream = InMemoryRandomAccessStream::new()
        .map_err(|e| win_err("out InMemoryRandomAccessStream::new", e))?;
    let render_op = page
        .RenderWithOptionsToStreamAsync(&out_stream, &options)
        .map_err(|e| win_err("RenderWithOptionsToStreamAsync", e))?;
    await_winrt_future(render_op, WINRT_PDF_TIMEOUT)?;

    let bmp_bytes = read_stream_bytes(&out_stream)?;
    let _ = page.Close();

    let (width, height, rgba) = decode_bmp_to_rgba(&bmp_bytes)?;
    Ok(PdfPagePreview {
        page_index,
        total_pages,
        width,
        height,
        rgba,
    })
}

fn read_stream_bytes(stream: &InMemoryRandomAccessStream) -> io::Result<Vec<u8>> {
    let size = stream.Size().map_err(|e| win_err("stream::Size", e))? as usize;
    if size == 0 || size > MAX_RENDERED_STREAM_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("rendered PDF bitmap stream size out of bounds: {size}"),
        ));
    }
    stream.Seek(0).map_err(|e| win_err("out stream::Seek", e))?;
    let buf = Buffer::Create(size as u32).map_err(|e| win_err("Buffer::Create", e))?;
    let read_op = stream
        .ReadAsync(&buf, size as u32, InputStreamOptions::None)
        .map_err(|e| win_err("out stream::ReadAsync", e))?;
    let filled = await_winrt_future(read_op, WINRT_PDF_TIMEOUT)?;
    let filled_len = filled.Length().map_err(|e| win_err("IBuffer::Length", e))? as usize;
    let reader = DataReader::FromBuffer(&filled).map_err(|e| win_err("DataReader::FromBuffer", e))?;
    let mut raw = vec![0u8; filled_len];
    reader.ReadBytes(&mut raw).map_err(|e| win_err("DataReader::ReadBytes", e))?;
    Ok(raw)
}

/// Decodes a 24-bit or 32-bit uncompressed/bitfields Windows BMP into straight-alpha RGBA8 pixels.
pub(crate) fn decode_bmp_to_rgba(bmp: &[u8]) -> io::Result<(u32, u32, Vec<u8>)> {
    if bmp.len() < 54 || &bmp[0..2] != b"BM" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid BMP header"));
    }
    let pixel_offset = u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]) as usize;
    let dib_size = u32::from_le_bytes([bmp[14], bmp[15], bmp[16], bmp[17]]) as usize;
    let raw_w = i32::from_le_bytes([bmp[18], bmp[19], bmp[20], bmp[21]]);
    let raw_h = i32::from_le_bytes([bmp[22], bmp[23], bmp[24], bmp[25]]);
    let bpp = u16::from_le_bytes([bmp[28], bmp[29]]);
    let compression = u32::from_le_bytes([bmp[30], bmp[31], bmp[32], bmp[33]]);

    if dib_size < 40
        || pixel_offset >= bmp.len()
        || raw_w <= 0
        || raw_h == 0
        || raw_w > 8_192
        || raw_h.unsigned_abs() > 8_192
        || !matches!(bpp, 24 | 32)
        || !matches!(compression, 0 | 3)
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported BMP layout"));
    }

    let width = raw_w as usize;
    let height = raw_h.unsigned_abs() as usize;
    let top_down = raw_h < 0;
    let bpp_bytes = usize::from(bpp / 8);
    let stride = (width * bpp_bytes).div_ceil(4) * 4;
    let needed = pixel_offset
        .checked_add(stride.checked_mul(height).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "BMP stride overflow")
        })?)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "BMP offset overflow"))?;
    if needed > bmp.len() {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated BMP payload"));
    }

    let mut rgba = vec![0u8; width * height * 4];
    let mut saw_alpha = false;
    for row in 0..height {
        let src_row = if top_down { row } else { height - 1 - row };
        let src_base = pixel_offset + src_row * stride;
        let dst_base = row * width * 4;
        for col in 0..width {
            let (s, d) = (src_base + col * bpp_bytes, dst_base + col * 4);
            rgba[d] = bmp[s + 2];
            rgba[d + 1] = bmp[s + 1];
            rgba[d + 2] = bmp[s];
            let a = if bpp_bytes == 4 { bmp[s + 3] } else { 0xFF };
            saw_alpha |= a != 0;
            rgba[d + 3] = a;
        }
    }
    if bpp_bytes == 4 && !saw_alpha {
        for px in rgba.as_chunks_mut::<4>().0 {
            px[3] = 0xFF;
        }
    }
    Ok((width as u32, height as u32, rgba))
}

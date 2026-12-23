//! Click-through, capture-excluded Win32 layered selection-border overlay for NanoShot region
//! screen recording.
//!
//! Draws a crisp high-contrast dual-layer outer border with thickened corner L-brackets strictly
//! outside the selected recording region (zero occlusion of recorded pixels), submitted once per
//! state transition via `CreateDIBSection` + `UpdateLayeredWindow` (0 GPU cost, 0 polling).
//! Excludes itself from screen capture via `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` and
//! passes all pointer input through (`WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE |
//! WS_EX_TOOLWINDOW | WS_EX_TOPMOST` + `WM_NCHITTEST => HTTRANSPARENT`).

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Once};

use shell_capture::SelectionRect;
use shell_win32::MonitorTopology;
use shell_win32::dpi::ThreadDpiAwarenessGuard;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, HBRUSH, HDC, HGDIOBJ,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HMENU,
    HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE, MSG, PostMessageW, PostThreadMessageW,
    RegisterClassExW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetWindowDisplayAffinity, SetWindowPos, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE, WM_APP, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCHITTEST,
    WM_QUIT, WNDCLASSEXW, WNDCLASS_STYLES, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_core::{Owned, w};

use crate::state::ShellRuntime;

/// Default outer border band width in physical pixels (2px accent + 1px dark contrast halo along
/// straight edges; 3px thickened L-bracket + 1px dark halo at corners).
pub(crate) const DEFAULT_RECORD_BORDER_PX: i32 = 4;

const RECORD_BORDER_EX_STYLE: u32 = WS_EX_LAYERED.0
    | WS_EX_TRANSPARENT.0
    | WS_EX_NOACTIVATE.0
    | WS_EX_TOOLWINDOW.0
    | WS_EX_TOPMOST.0;

const WM_BORDER_REFRESH: u32 = WM_APP + 1;
const WM_BORDER_CLOSE: u32 = WM_APP + 2;

static BORDER_CLASS_ONCE: Once = Once::new();

/// Visual state reflected by the recording region border color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum RecordBorderVisualState {
    /// Preview / ready-to-record state before countdown or capture begins.
    Idle = 0,
    /// Pre-recording countdown is ticking down.
    Countdown = 1,
    /// Recording is actively capturing frames.
    Recording = 2,
    /// Recording is paused.
    Paused = 3,
}

impl RecordBorderVisualState {
    #[inline]
    const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Countdown,
            2 => Self::Recording,
            3 => Self::Paused,
            _ => Self::Idle,
        }
    }

    /// Returns `(dark_outline, dark_corner_outline, accent, inner_highlight)` in straight RGBA.
    #[inline]
    const fn palette(self) -> ([u8; 4], [u8; 4], [u8; 4], [u8; 4]) {
        match self {
            Self::Idle => (
                [14, 18, 26, 215],
                [10, 14, 22, 238],
                [10, 132, 255, 245],
                [84, 178, 255, 252],
            ),
            Self::Countdown => (
                [24, 16, 8, 220],
                [18, 12, 6, 240],
                [255, 149, 0, 250],
                [255, 194, 78, 255],
            ),
            Self::Recording => (
                [24, 10, 10, 225],
                [16, 6, 6, 245],
                [255, 59, 48, 255],
                [255, 114, 106, 255],
            ),
            Self::Paused => (
                [24, 20, 8, 210],
                [18, 15, 6, 232],
                [255, 204, 0, 232],
                [255, 228, 102, 240],
            ),
        }
    }
}

/// Computes the outer border window rectangle `(left, top, width, height)` in physical pixels
/// strictly surrounding `selection` by `border_px` on every side.
///
/// Uses saturating arithmetic so negative multi-monitor coordinates (e.g. `(-1920, 7)`) and
/// extreme coordinate bounds never overflow.
#[must_use]
pub(crate) fn compute_record_border_outer_rect(
    selection: SelectionRect,
    border_px: i32,
) -> (i32, i32, i32, i32) {
    let sel = selection.normalized();
    let pad = border_px.clamp(1, 32);
    let left = sel.left.saturating_sub(pad);
    let top = sel.top.saturating_sub(pad);
    let right = sel.right.saturating_add(pad);
    let bottom = sel.bottom.saturating_add(pad);
    let width = right.saturating_sub(left).max(1);
    let height = bottom.saturating_sub(top).max(1);
    (left, top, width, height)
}

/// Clamps an outer border rectangle `(left, top, width, height)` cleanly inside `bounds` so a
/// selection flush against a display edge remains visible on-screen without overflowing.
#[must_use]
pub(crate) fn clamp_record_border_rect(
    outer: (i32, i32, i32, i32),
    bounds: SelectionRect,
) -> (i32, i32, i32, i32) {
    let bounds = bounds.normalized();
    if bounds.width() == 0 || bounds.height() == 0 {
        return outer;
    }
    let o_left = outer.0;
    let o_top = outer.1;
    let o_right = o_left.saturating_add(outer.2.max(1));
    let o_bottom = o_top.saturating_add(outer.3.max(1));
    let max_left = bounds.right.saturating_sub(1);
    let max_top = bounds.bottom.saturating_sub(1);
    let left = o_left.clamp(bounds.left, max_left);
    let top = o_top.clamp(bounds.top, max_top);
    let right = o_right.clamp(left.saturating_add(1), bounds.right);
    let bottom = o_bottom.clamp(top.saturating_add(1), bounds.bottom);
    (
        left,
        top,
        right.saturating_sub(left).max(1),
        bottom.saturating_sub(top).max(1),
    )
}

/// Converts straight RGBA `[r, g, b, a]` to a little-endian premultiplied BGRA `u32` pixel for
/// Win32 32-bit `CreateDIBSection` + `UpdateLayeredWindow(ULW_ALPHA)`.
#[inline]
#[must_use]
pub(crate) const fn premul_bgra(rgba: [u8; 4]) -> u32 {
    let a = rgba[3] as u32;
    let r = ((rgba[0] as u32) * a + 127) / 255;
    let g = ((rgba[1] as u32) * a + 127) / 255;
    let b = ((rgba[2] as u32) * a + 127) / 255;
    (a << 24) | (r << 16) | (g << 8) | b
}

/// Renders a high-contrast outer recording border with thickened corner L-brackets into `pixels`
/// (premultiplied BGRA `u32`, row-major top-down). All interior selection pixels strictly inside
/// `[border_px .. width - border_px) × [border_px .. height - border_px)` remain `0x0000_0000`
/// (100% transparent).
pub(crate) fn render_record_border_bgra(
    width: i32,
    height: i32,
    border_px: i32,
    state: RecordBorderVisualState,
    pixels: &mut [u32],
) {
    if width <= 0 || height <= 0 {
        return;
    }
    let w = width as usize;
    let h = height as usize;
    let Some(total) = w.checked_mul(h) else {
        return;
    };
    if pixels.len() < total {
        return;
    }
    pixels[..total].fill(0);

    let pad = border_px.clamp(1, 32).min(width.min(height).max(1));
    let corner_len = (width.min(height) / 5)
        .clamp(pad.saturating_mul(2), 18)
        .min(width.min(height));
    let palette = BorderPalettePx::from_state(state);

    for y in 0..height {
        let dy = y.min(height - 1 - y);
        let row_offset = (y as usize) * w;
        if dy < pad {
            for x in 0..width {
                let dx = x.min(width - 1 - x);
                let d = dx.min(dy);
                let in_corner = dx < corner_len && dy < corner_len;
                pixels[row_offset + x as usize] = palette.pick(d, pad, in_corner);
            }
        } else {
            let left_end = pad.min(width);
            for x in 0..left_end {
                let in_corner = dy < corner_len;
                pixels[row_offset + x as usize] = palette.pick(x, pad, in_corner);
            }
            let right_start = (width - pad).max(left_end);
            for x in right_start..width {
                let d = width - 1 - x;
                let in_corner = dy < corner_len;
                pixels[row_offset + x as usize] = palette.pick(d, pad, in_corner);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct BorderPalettePx {
    dark_edge: u32,
    dark_corner: u32,
    accent: u32,
    inner: u32,
}

impl BorderPalettePx {
    #[inline]
    const fn from_state(state: RecordBorderVisualState) -> Self {
        let (dark_edge, dark_corner, accent, inner) = state.palette();
        Self {
            dark_edge: premul_bgra(dark_edge),
            dark_corner: premul_bgra(dark_corner),
            accent: premul_bgra(accent),
            inner: premul_bgra(inner),
        }
    }

    #[inline]
    const fn pick(self, d: i32, pad: i32, in_corner: bool) -> u32 {
        if pad <= 1 {
            return self.accent;
        }
        if pad == 2 {
            return if d == 0 {
                if in_corner {
                    self.dark_corner
                } else {
                    self.dark_edge
                }
            } else if in_corner {
                self.inner
            } else {
                self.accent
            };
        }
        if pad == 3 {
            return match d {
                0 => {
                    if in_corner {
                        self.dark_corner
                    } else {
                        self.dark_edge
                    }
                }
                1 => self.accent,
                _ => self.inner,
            };
        }
        let edge_dark = pad - 3;
        let corner_dark = pad - 4;
        if in_corner {
            if d < corner_dark {
                0
            } else if d == corner_dark {
                self.dark_corner
            } else if d == pad - 1 {
                self.inner
            } else {
                self.accent
            }
        } else if d < edge_dark {
            0
        } else if d == edge_dark {
            self.dark_edge
        } else if d == pad - 1 {
            self.inner
        } else {
            self.accent
        }
    }
}

struct BorderShared {
    state: AtomicU8,
    closed: AtomicBool,
    hwnd: AtomicIsize,
    thread_id: AtomicU32,
}

/// Live selection-border overlay bound to one active NanoShot region recording session.
///
/// Dropping or calling [`Self::stop`] deterministically closes and destroys the Win32 overlay
/// window on its owning thread.
pub(crate) struct ActiveRecordBorder {
    shared: Arc<BorderShared>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

impl ActiveRecordBorder {
    /// Spawns the lightweight Win32 layered border overlay around `selection`.
    pub(crate) fn start(
        runtime: Arc<ShellRuntime>,
        selection: SelectionRect,
        initial_state: RecordBorderVisualState,
        bar_hwnd: isize,
    ) -> Self {
        let shared = Arc::new(BorderShared {
            state: AtomicU8::new(initial_state.to_u8()),
            closed: AtomicBool::new(false),
            hwnd: AtomicIsize::new(0),
            thread_id: AtomicU32::new(0),
        });
        if runtime.is_headless {
            return Self {
                shared,
                join_handle: None,
            };
        }

        let rect_px = resolve_live_border_rect(selection, DEFAULT_RECORD_BORDER_PX);
        let shared_thread = Arc::clone(&shared);
        let join_handle = std::thread::Builder::new()
            .name("nanoshot-record-border".into())
            .spawn(move || {
                run_border_window_thread(runtime, shared_thread, rect_px, bar_hwnd);
            })
            .ok();

        Self {
            shared,
            join_handle,
        }
    }

    /// Updates the border visual state (`Idle` / `Countdown` / `Recording` / `Paused`) and triggers
    /// a single non-blocking `UpdateLayeredWindow` redraw on the border thread.
    pub(crate) fn set_visual_state(&self, state: RecordBorderVisualState) {
        let prev = self.shared.state.swap(state.to_u8(), Ordering::AcqRel);
        if prev == state.to_u8() || self.shared.closed.load(Ordering::Acquire) {
            return;
        }
        let raw = self.shared.hwnd.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_BORDER_REFRESH,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    /// Deterministically destroys the border overlay window and joins its lightweight thread.
    pub(crate) fn stop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        let raw = self.shared.hwnd.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_BORDER_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        let tid = self.shared.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(join_handle) = self.join_handle.take()
            && join_handle.thread().id() != std::thread::current().id()
        {
            let _ = join_handle.join();
        }
    }
}

impl Drop for ActiveRecordBorder {
    fn drop(&mut self) {
        self.stop();
    }
}

fn resolve_live_border_rect(selection: SelectionRect, border_px: i32) -> (i32, i32, i32, i32) {
    let sel = selection.normalized();
    let outer = compute_record_border_outer_rect(sel, border_px);
    let topo = MonitorTopology::enumerate_live();
    if topo.is_empty() {
        return outer;
    }

    // If the selection is contained within a single display, clamp to that display so a
    // screen-edge selection stays visible on the same monitor and never bleeds onto a neighbor.
    for mon in topo.monitors() {
        let m_left = mon.metrics.origin_phys.0;
        let m_top = mon.metrics.origin_phys.1;
        let m_right = m_left.saturating_add(mon.metrics.size_phys.0);
        let m_bottom = m_top.saturating_add(mon.metrics.size_phys.1);
        if sel.left >= m_left && sel.top >= m_top && sel.right <= m_right && sel.bottom <= m_bottom
        {
            return clamp_record_border_rect(
                outer,
                SelectionRect {
                    left: m_left,
                    top: m_top,
                    right: m_right,
                    bottom: m_bottom,
                },
            );
        }
    }

    // Otherwise clamp to the virtual desktop union across all attached monitors.
    let mut v_left = i32::MAX;
    let mut v_top = i32::MAX;
    let mut v_right = i32::MIN;
    let mut v_bottom = i32::MIN;
    for mon in topo.monitors() {
        let m_left = mon.metrics.origin_phys.0;
        let m_top = mon.metrics.origin_phys.1;
        let m_right = m_left.saturating_add(mon.metrics.size_phys.0);
        let m_bottom = m_top.saturating_add(mon.metrics.size_phys.1);
        v_left = v_left.min(m_left);
        v_top = v_top.min(m_top);
        v_right = v_right.max(m_right);
        v_bottom = v_bottom.max(m_bottom);
    }
    clamp_record_border_rect(
        outer,
        SelectionRect {
            left: v_left,
            top: v_top,
            right: v_right,
            bottom: v_bottom,
        },
    )
}

struct BorderWindowGuard {
    hwnd: HWND,
    runtime: Arc<ShellRuntime>,
    shared: Arc<BorderShared>,
}

impl Drop for BorderWindowGuard {
    fn drop(&mut self) {
        self.shared.hwnd.store(0, Ordering::Release);
        self.shared.thread_id.store(0, Ordering::Release);
        self.runtime.unregister_own_hwnd(self.hwnd.0 as isize);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

struct CompatibleDcGuard {
    dc: HDC,
    old: Option<HGDIOBJ>,
}

impl Drop for CompatibleDcGuard {
    fn drop(&mut self) {
        unsafe {
            if let Some(old) = self.old.take() {
                let _ = SelectObject(self.dc, old);
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

fn run_border_window_thread(
    runtime: Arc<ShellRuntime>,
    shared: Arc<BorderShared>,
    rect_px: (i32, i32, i32, i32),
    bar_hwnd: isize,
) {
    let _dpi_guard = ThreadDpiAwarenessGuard::enter_per_monitor_v2();
    let tid = unsafe { GetCurrentThreadId() };
    shared.thread_id.store(tid, Ordering::Release);
    if shared.closed.load(Ordering::Acquire) {
        shared.thread_id.store(0, Ordering::Release);
        return;
    }

    let Some(hwnd) = create_border_hwnd(rect_px) else {
        shared.thread_id.store(0, Ordering::Release);
        return;
    };

    let raw_hwnd = hwnd.0 as isize;
    runtime.register_own_hwnd(raw_hwnd);
    shared.hwnd.store(raw_hwnd, Ordering::Release);
    let _guard = BorderWindowGuard {
        hwnd,
        runtime,
        shared: Arc::clone(&shared),
    };
    if shared.closed.load(Ordering::Acquire) {
        return;
    }

    let initial_state = present_initial_border(hwnd, rect_px, &shared, bar_hwnd);
    run_border_message_loop(hwnd, rect_px, &shared, initial_state);
}

fn create_border_hwnd(rect_px: (i32, i32, i32, i32)) -> Option<HWND> {
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(None) }
        .unwrap_or_default()
        .into();
    ensure_border_window_class(hinst);
    let (x, y, width, height) = rect_px;
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(RECORD_BORDER_EX_STYLE),
            w!("NanoShotRecordBorderOverlay"),
            w!("NanoShot Recording Border"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            Some(HMENU::default()),
            Some(hinst),
            None,
        )
    }
    .ok()
}

fn present_initial_border(
    hwnd: HWND,
    rect_px: (i32, i32, i32, i32),
    shared: &BorderShared,
    bar_hwnd: isize,
) -> RecordBorderVisualState {
    let (x, y, width, height) = rect_px;
    unsafe {
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    }

    let mut rendered = RecordBorderVisualState::from_u8(shared.state.load(Ordering::Acquire));
    let _ = upload_border_bitmap(hwnd, rect_px, DEFAULT_RECORD_BORDER_PX, rendered);

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
        );
        if bar_hwnd != 0 {
            let _ = SetWindowPos(
                HWND(bar_hwnd as *mut _),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }

    let current = RecordBorderVisualState::from_u8(shared.state.load(Ordering::Acquire));
    if current != rendered {
        let _ = upload_border_bitmap(hwnd, rect_px, DEFAULT_RECORD_BORDER_PX, current);
        rendered = current;
    }
    rendered
}

fn run_border_message_loop(
    hwnd: HWND,
    rect_px: (i32, i32, i32, i32),
    shared: &BorderShared,
    mut last_state: RecordBorderVisualState,
) {
    let mut msg = MSG::default();
    while !shared.closed.load(Ordering::Acquire) {
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if status <= 0 || msg.message == WM_BORDER_CLOSE {
            break;
        }
        if msg.message == WM_BORDER_REFRESH {
            let next = RecordBorderVisualState::from_u8(shared.state.load(Ordering::Acquire));
            if next != last_state {
                let _ = upload_border_bitmap(hwnd, rect_px, DEFAULT_RECORD_BORDER_PX, next);
                last_state = next;
            }
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn upload_border_bitmap(
    hwnd: HWND,
    rect_px: (i32, i32, i32, i32),
    border_px: i32,
    state: RecordBorderVisualState,
) -> Result<(), ()> {
    let (x, y, width, height) = rect_px;
    if width <= 0 || height <= 0 {
        return Err(());
    }
    let len = (width as usize).checked_mul(height as usize).ok_or(())?;
    if len > (u32::MAX as usize).min(isize::MAX as usize) / size_of::<u32>() {
        return Err(());
    }

    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let pt_dst = POINT { x, y };
    let pt_src = POINT { x: 0, y: 0 };
    let size = SIZE {
        cx: width,
        cy: height,
    };

    let mut bits = std::ptr::null_mut();
    unsafe {
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|_| ())?;
        let bitmap = Owned::new(bitmap);
        if bits.is_null() {
            return Err(());
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), len);
        render_record_border_bgra(width, height, border_px, state, pixels);

        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(());
        }
        let mut dc_guard = CompatibleDcGuard { dc, old: None };
        let old = SelectObject(dc, (*bitmap).into());
        if old.is_invalid() {
            return Err(());
        }
        dc_guard.old = Some(old);

        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&pt_dst),
            Some(&size),
            Some(dc),
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
        .map_err(|_| ())
    }
}

fn ensure_border_window_class(hinst: HINSTANCE) {
    BORDER_CLASS_ONCE.call_once(|| unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(record_border_wnd_proc),
            hInstance: hinst,
            hbrBackground: HBRUSH::default(),
            lpszClassName: w!("NanoShotRecordBorderOverlay"),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
    });
}

unsafe extern "system" fn record_border_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }))
    .unwrap_or(LRESULT(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_rect_supports_positive_and_negative_multimonitor_coords() {
        let pos = SelectionRect {
            left: 120,
            top: 80,
            right: 520,
            bottom: 380,
        };
        assert_eq!(
            compute_record_border_outer_rect(pos, DEFAULT_RECORD_BORDER_PX),
            (116, 76, 408, 308)
        );

        let neg = SelectionRect {
            left: -1920,
            top: 7,
            right: -1120,
            bottom: 607,
        };
        assert_eq!(
            compute_record_border_outer_rect(neg, DEFAULT_RECORD_BORDER_PX),
            (-1924, 3, 808, 608)
        );
    }

    #[test]
    fn clamp_keeps_screen_edge_selection_within_monitor_bounds_without_overflow() {
        let display2 = SelectionRect {
            left: -1920,
            top: 7,
            right: 0,
            bottom: 1087,
        };
        let flush_sel = SelectionRect {
            left: -1920,
            top: 7,
            right: -1120,
            bottom: 607,
        };
        let outer = compute_record_border_outer_rect(flush_sel, DEFAULT_RECORD_BORDER_PX);
        assert_eq!(clamp_record_border_rect(outer, display2), (-1920, 7, 804, 604));

        // Fullscreen primary display clamps cleanly to exact monitor bounds.
        let primary = SelectionRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let full_outer = compute_record_border_outer_rect(primary, DEFAULT_RECORD_BORDER_PX);
        assert_eq!(
            clamp_record_border_rect(full_outer, primary),
            (0, 0, 1920, 1080)
        );

        // Extreme coordinates saturate safely instead of overflowing.
        let extreme = SelectionRect {
            left: i32::MIN,
            top: i32::MIN,
            right: i32::MIN + 100,
            bottom: i32::MIN + 100,
        };
        let (x, y, w, h) = compute_record_border_outer_rect(extreme, DEFAULT_RECORD_BORDER_PX);
        assert_eq!((x, y), (i32::MIN, i32::MIN));
        assert!(w > 0 && h > 0);
    }

    #[test]
    fn rendered_border_keeps_interior_fully_transparent_and_draws_high_contrast_outer_ring() {
        let pad = DEFAULT_RECORD_BORDER_PX;
        let w = 80;
        let h = 60;
        let mut pixels = vec![0xDEAD_BEEFu32; (w * h) as usize];
        render_record_border_bgra(w, h, pad, RecordBorderVisualState::Recording, &mut pixels);

        // Every pixel inside the recorded selection region must remain strictly alpha = 0.
        for y in pad..(h - pad) {
            for x in pad..(w - pad) {
                assert_eq!(
                    pixels[(y * w + x) as usize],
                    0,
                    "interior pixel ({x}, {y}) must be 100% transparent"
                );
            }
        }

        // Straight top edge (x = 40): d=1 dark halo, d=2 vivid red accent, d=3 bright inner red.
        let halo = pixels[(w + 40) as usize];
        let accent = pixels[(2 * w + 40) as usize];
        let inner = pixels[(3 * w + 40) as usize];
        assert!((halo >> 24) >= 200, "dark outline alpha must be visible");
        assert!(((halo >> 16) & 0xFF) < 40, "dark outline must be dark");
        assert_eq!(accent >> 24, 255, "recording accent must be fully opaque");
        assert!(
            ((accent >> 16) & 0xFF) > 220,
            "recording accent must be vivid red"
        );
        assert_eq!(inner >> 24, 255);

        // Corner L-bracket (x = 1, y = 1) steps outward into d = 1 with vivid accent, whereas
        // straight edge at (x = 40, y = 0) stays transparent.
        assert_eq!(pixels[40], 0);
        assert_ne!(pixels[0], 0, "corner outer halo pixel must be drawn");
        assert_eq!(pixels[(w + 1) as usize], accent);
    }

    #[test]
    fn visual_state_transitions_produce_distinct_border_colors() {
        let w = 48;
        let h = 48;
        let sample = |state: RecordBorderVisualState| -> u32 {
            let mut buf = vec![0u32; (w * h) as usize];
            render_record_border_bgra(w, h, DEFAULT_RECORD_BORDER_PX, state, &mut buf);
            buf[(2 * w + 24) as usize]
        };

        let idle = sample(RecordBorderVisualState::Idle);
        let countdown = sample(RecordBorderVisualState::Countdown);
        let recording = sample(RecordBorderVisualState::Recording);
        let paused = sample(RecordBorderVisualState::Paused);

        assert_ne!(idle, countdown);
        assert_ne!(countdown, recording);
        assert_ne!(recording, paused);
        assert_ne!(idle, recording);
        assert_ne!(idle, paused);
        assert_ne!(countdown, paused);
    }
}

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, GetLastError, HWND, SetLastError};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetWindowLongPtrW,
    IsWindow, IsWindowVisible, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY,
    SetLayeredWindowAttributes, SetWindowLongPtrW, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP,
};
use windows::core::PCWSTR;

/// Alpha byte written by [`try_cloak_via_layered_alpha`] (`1/255 ≈ 0.39%` — invisible to the
/// human eye while keeping the window live and capturable by Windows.Graphics.Capture).
pub const CLOAK_LAYERED_ALPHA: u8 = 1;

/// `WS_EX_LAYERED` bitmask as `isize` for platform-independent tests and style checks.
pub const WS_EX_LAYERED_BIT: isize = WS_EX_LAYERED.0 as isize;

/// `WS_EX_NOREDIRECTIONBITMAP` bitmask as `isize` (DirectComposition windows without GDI
/// redirection surfaces ignore or misbehave under `SetLayeredWindowAttributes`).
pub const WS_EX_NOREDIRECTIONBITMAP_BIT: isize = WS_EX_NOREDIRECTIONBITMAP.0 as isize;

/// `LWA_ALPHA` flag value (`0x0000_0002`).
pub const LWA_ALPHA_FLAG: u32 = LWA_ALPHA.0;

/// `LWA_COLORKEY` flag value (`0x0000_0001`).
pub const LWA_COLORKEY_FLAG: u32 = LWA_COLORKEY.0;

#[inline]
fn ascii_starts_with_ignore_case(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Identifies WeChat 4.0's Qt5/MMUI hardware-accelerated render child windows
/// (`MMUIRenderSubWindowHW`, `MMUIRenderSubWindow*`), which host `WS_EX_LAYERED |
/// WS_EX_TRANSPARENT` DirectComposition surfaces that can freeze when a parent HWND receives
/// external `WS_EX_LAYERED` toggling or synchronous `PrintWindow(PW_RENDERFULLCONTENT)`.
#[inline]
pub fn is_mmui_hw_render_child(child_class_name: &str) -> bool {
    child_class_name.eq_ignore_ascii_case("MMUIRenderSubWindowHW")
        || ascii_starts_with_ignore_case(child_class_name, "MMUIRenderSubWindow")
}

/// Identifies Electron / Chromium / Gecko / DComp-child hosts whose GPU child visuals can remain
/// visible, detach, or freeze when cloaked solely via top-level `WS_EX_LAYERED` + `LWA_ALPHA`.
#[inline]
pub fn is_dcomp_layered_unreliable_window(class_name: &str, has_dcomp_child: bool) -> bool {
    has_dcomp_child
        || class_name.eq_ignore_ascii_case("Chrome_WidgetWin_1")
        || class_name.eq_ignore_ascii_case("Chrome_WidgetWin_0")
        || class_name.eq_ignore_ascii_case("MozillaWindowClass")
}

/// Maximum descendant depth probed by [`window_has_unreliable_layered_dcomp`] (`1` = direct
/// child, `4` = great-great-grandchild, covering nested Wails / WebView2 / Electron / WinUI hosts
/// such as `WailsWebviewWindow -> Chrome_WidgetWin_0 -> Chrome_WidgetWin_1 -> Intermediate D3D Window`).
pub(crate) const DCOMP_DESCENDANT_MAX_DEPTH: usize = 4;

/// Maximum total descendant windows inspected per top-level probe to guarantee bounded latency.
pub(crate) const DCOMP_DESCENDANT_MAX_VISITED: usize = 96;

/// Pure classification of child/descendant window class names known to host DirectComposition or
/// Chromium/WebView2 GPU swapchains whose visuals detach or freeze under top-level `LWA_ALPHA`.
///
/// Note: `Chrome_WidgetWin_0` is intentionally NOT matched directly as a child class because
/// WebView2 uses it as an intermediate wrapper container; bounded descendant traversal continues
/// beneath it to detect `Chrome_WidgetWin_1` / `Chrome_RenderWidgetHostHWND` /
/// `Intermediate D3D Window` without misclassifying unrelated non-DComp windows.
#[inline]
pub(crate) fn is_dcomp_layered_unreliable_child_class(child_class_name: &str) -> bool {
    child_class_name.eq_ignore_ascii_case("Intermediate D3D Window")
        || child_class_name.eq_ignore_ascii_case("D3DProxyWindow")
        || child_class_name.eq_ignore_ascii_case("Chrome_RenderWidgetHostHWND")
        || child_class_name.eq_ignore_ascii_case("Chrome_WidgetWin_1")
        || is_mmui_hw_render_child(child_class_name)
}

/// Identifies child or descendant windows using DirectComposition / GPU / independent layered
/// surfaces (e.g., Chromium/WebView2 `Intermediate D3D Window`, `D3DProxyWindow`,
/// `Chrome_RenderWidgetHostHWND`, `Chrome_WidgetWin_1`, WeChat 4.0 `MMUIRenderSubWindowHW`, or any
/// visible child carrying `WS_EX_LAYERED` / `WS_EX_NOREDIRECTIONBITMAP`) whose visuals remain
/// visible or freeze when the parent is cloaked via top-level `WS_EX_LAYERED` + `LWA_ALPHA`.
#[inline]
pub fn is_dcomp_layered_unreliable_child(
    child_class_name: &str,
    child_visible: bool,
    child_ex_style: u32,
) -> bool {
    if is_dcomp_layered_unreliable_child_class(child_class_name) {
        return true;
    }
    child_visible && (child_ex_style & (WS_EX_LAYERED.0 | WS_EX_NOREDIRECTIONBITMAP.0)) != 0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChildWindowProbe {
    pub hwnd: isize,
    pub class_name: String,
    pub visible: bool,
    pub ex_style: u32,
}

/// Bounded iterative BFS over descendant windows of `root_hwnd` (`<= max_depth` levels deep and
/// `<= max_visited` unique descendants inspected, cycle-safe via a visited set).
pub(crate) fn probe_unreliable_dcomp_descendants_bfs<F>(
    root_hwnd: isize,
    max_depth: usize,
    max_visited: usize,
    mut for_each_direct_child: F,
) -> bool
where
    F: FnMut(isize, &mut dyn FnMut(ChildWindowProbe) -> bool),
{
    if root_hwnd == 0 || max_depth == 0 || max_visited == 0 {
        return false;
    }
    let mut queue = VecDeque::new();
    let mut seen = HashSet::new();
    seen.insert(root_hwnd);
    queue.push_back((root_hwnd, 0usize));

    let mut visited = 0usize;
    while let Some((parent, depth)) = queue.pop_front() {
        if visited >= max_visited {
            break;
        }
        if depth >= max_depth {
            continue;
        }
        let next_depth = depth + 1;
        let mut found = false;
        for_each_direct_child(parent, &mut |child| {
            if child.hwnd == 0 || !seen.insert(child.hwnd) {
                return true;
            }
            visited += 1;
            if is_dcomp_layered_unreliable_child(&child.class_name, child.visible, child.ex_style) {
                found = true;
                return false;
            }
            if next_depth < max_depth && visited < max_visited {
                queue.push_back((child.hwnd, next_depth));
            }
            visited < max_visited
        });
        if found {
            return true;
        }
    }
    false
}

fn read_window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        String::new()
    } else {
        crate::utf16_slice_to_string(&buf[..len as usize])
    }
}

/// Probes `hwnd` and bounded descendants (BFS up to depth 4, max 96 descendants) for
/// DirectComposition / Chromium / WebView2 / hardware layered surfaces where mutating top-level
/// `WS_EX_LAYERED` + `LWA_ALPHA` is unsafe or ineffective.
pub fn window_has_unreliable_layered_dcomp(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let class_name = read_window_class_name(hwnd);
    if is_dcomp_layered_unreliable_window(&class_name, false) {
        return true;
    }
    let has_dcomp_child = probe_unreliable_dcomp_descendants_bfs(
        hwnd_raw,
        DCOMP_DESCENDANT_MAX_DEPTH,
        DCOMP_DESCENDANT_MAX_VISITED,
        |parent_raw, visit| {
            let parent = HWND(parent_raw as *mut c_void);
            let mut child = HWND::default();
            for _ in 0..DCOMP_DESCENDANT_MAX_VISITED {
                let next = unsafe {
                    FindWindowExW(
                        Some(parent),
                        (!child.0.is_null()).then_some(child),
                        PCWSTR::null(),
                        PCWSTR::null(),
                    )
                };
                let Ok(next_hwnd) = next else {
                    break;
                };
                if next_hwnd.0.is_null() {
                    break;
                }
                let probe = ChildWindowProbe {
                    hwnd: next_hwnd.0 as isize,
                    class_name: read_window_class_name(next_hwnd),
                    visible: unsafe { IsWindowVisible(next_hwnd).as_bool() },
                    ex_style: unsafe { GetWindowLongPtrW(next_hwnd, GWL_EXSTYLE) } as u32,
                };
                if !visit(probe) {
                    break;
                }
                child = next_hwnd;
            }
        },
    );
    is_dcomp_layered_unreliable_window(&class_name, has_dcomp_child)
}

/// Probes direct child windows of `hwnd_raw` for WeChat 4.0 `MMUIRenderSubWindow*` hardware
/// render hosts where synchronous `PrintWindow(PW_RENDERFULLCONTENT)` should be bypassed.
pub fn window_has_mmui_hw_render_child(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let mut child = HWND::default();
    for _ in 0..64 {
        let next = unsafe {
            FindWindowExW(
                Some(hwnd),
                (!child.0.is_null()).then_some(child),
                PCWSTR::null(),
                PCWSTR::null(),
            )
        };
        let Ok(next_hwnd) = next else {
            break;
        };
        if next_hwnd.0.is_null() {
            break;
        }
        let child_class = read_window_class_name(next_hwnd);
        if is_mmui_hw_render_child(&child_class) {
            return true;
        }
        child = next_hwnd;
    }
    false
}

/// Saved `GetLayeredWindowAttributes` state for a window that already had `WS_EX_LAYERED`
/// prior to cloaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedLayeredAttributes {
    pub color_key: u32,
    pub alpha: u8,
    pub flags: u32,
}

/// Recorded pre-cloak state for a tracked HWND inside [`LayeredCloakLedger`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveLayeredCloak {
    pub hwnd: isize,
    pub orig_ex_style: isize,
    /// `Some(saved)` when `WS_EX_LAYERED` was already set and `GetLayeredWindowAttributes`
    /// succeeded; `None` when `WS_EX_LAYERED` was temporarily added during cloaking.
    pub original_layered: Option<SavedLayeredAttributes>,
}

/// Platform abstraction over Win32 extended-style and layered-window attribute calls.
pub trait LayeredWindowOps: Send + Sync + 'static {
    /// Returns `true` when `hwnd` refers to a live window (`IsWindow`).
    fn is_window(&self, hwnd: isize) -> bool;

    /// Reads `GWL_EXSTYLE` using `SetLastError(ERROR_SUCCESS)` + `GetWindowLongPtrW`.
    /// Returns `None` on Win32 failure.
    fn get_ex_style(&self, hwnd: isize) -> Option<isize>;

    /// Writes `GWL_EXSTYLE` using `SetLastError(ERROR_SUCCESS)` + `SetWindowLongPtrW`.
    /// Returns `false` if the Win32 call fails (e.g., UIPI `ERROR_ACCESS_DENIED`).
    fn set_ex_style(&self, hwnd: isize, ex_style: isize) -> bool;

    /// Reads `(color_key, alpha, flags)` via `GetLayeredWindowAttributes`.
    /// Returns `None` when the call fails (including all `UpdateLayeredWindow`-drawn windows).
    fn get_layered_attributes(&self, hwnd: isize) -> Option<SavedLayeredAttributes>;

    /// Writes `(color_key, alpha, flags)` via `SetLayeredWindowAttributes`.
    /// Returns `false` if the Win32 call fails (e.g., UIPI denial).
    fn set_layered_attributes(
        &self,
        hwnd: isize,
        color_key: u32,
        alpha: u8,
        flags: u32,
    ) -> bool;

    /// Returns `true` when `hwnd` (or a direct child) uses DirectComposition / hardware layered
    /// child surfaces (such as WeChat 4.0 `MMUIRenderSubWindowHW`, Chromium `Intermediate D3D Window`,
    /// or a visible `WS_EX_LAYERED` / `WS_EX_NOREDIRECTIONBITMAP` child) where dynamically toggling
    /// top-level `WS_EX_LAYERED` + `LWA_ALPHA` can break DWM composition or freeze rendering.
    fn has_unreliable_layered_surface(&self, _hwnd: isize) -> bool {
        false
    }
}

/// Live Win32 implementation of [`LayeredWindowOps`].
#[derive(Debug, Default, Clone, Copy)]
pub struct Win32LayeredWindowOps;

impl LayeredWindowOps for Win32LayeredWindowOps {
    fn is_window(&self, hwnd: isize) -> bool {
        hwnd != 0 && unsafe { IsWindow(Some(HWND(hwnd as *mut c_void))) }.as_bool()
    }

    fn get_ex_style(&self, hwnd: isize) -> Option<isize> {
        if hwnd == 0 {
            return None;
        }
        let handle = HWND(hwnd as *mut c_void);
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let style = GetWindowLongPtrW(handle, GWL_EXSTYLE);
            if style == 0 && GetLastError() != ERROR_SUCCESS {
                return None;
            }
            Some(style)
        }
    }

    fn set_ex_style(&self, hwnd: isize, ex_style: isize) -> bool {
        if hwnd == 0 {
            return false;
        }
        let handle = HWND(hwnd as *mut c_void);
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let prev = SetWindowLongPtrW(handle, GWL_EXSTYLE, ex_style);
            !(prev == 0 && GetLastError() != ERROR_SUCCESS)
        }
    }

    fn get_layered_attributes(&self, hwnd: isize) -> Option<SavedLayeredAttributes> {
        if hwnd == 0 {
            return None;
        }
        let handle = HWND(hwnd as *mut c_void);
        let mut cr = COLORREF(0);
        let mut alpha = 0u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        let ok = unsafe {
            GetLayeredWindowAttributes(
                handle,
                Some(&mut cr),
                Some(&mut alpha),
                Some(&mut flags),
            )
        }
        .is_ok();
        ok.then_some(SavedLayeredAttributes {
            color_key: cr.0,
            alpha,
            flags: flags.0,
        })
    }

    fn set_layered_attributes(
        &self,
        hwnd: isize,
        color_key: u32,
        alpha: u8,
        flags: u32,
    ) -> bool {
        if hwnd == 0 {
            return false;
        }
        let handle = HWND(hwnd as *mut c_void);
        unsafe {
            SetLayeredWindowAttributes(
                handle,
                COLORREF(color_key),
                alpha,
                LAYERED_WINDOW_ATTRIBUTES_FLAGS(flags),
            )
        }
        .is_ok()
    }

    fn has_unreliable_layered_surface(&self, hwnd: isize) -> bool {
        window_has_unreliable_layered_dcomp(hwnd)
    }
}

#[derive(Debug)]
struct ActiveHwndCloakEntry {
    record: ActiveLayeredCloak,
    tokens: HashSet<u64>,
}

#[derive(Debug, Default)]
struct LayeredCloakInner {
    next_token_id: u64,
    emergency_seq: u64,
    by_hwnd: HashMap<isize, ActiveHwndCloakEntry>,
    token_to_hwnd: HashMap<u64, isize>,
    /// HWNDs currently mid-probe/mid-cloak OR mid-restore outside the lock so concurrent cloak
    /// calls on the same HWND serialize cleanly and never observe transitional layered state.
    in_flight_hwnds: HashSet<isize>,
    /// Records currently being restored outside the lock by `release_token` (or Phase-3 emergency
    /// rollback) so a concurrent `emergency_restore_all()` still restores them synchronously
    /// before returning (mirroring `MinAnimateInner::restoring_original`).
    restoring_records: HashMap<isize, ActiveLayeredCloak>,
}

/// Thread-safe registry tracking active `LWA_ALPHA = 1` window cloaks for normal RAII restoration
/// and idempotent emergency recovery.
pub struct LayeredCloakLedger<O: LayeredWindowOps + Send + Sync + 'static> {
    ops: O,
    inner: Mutex<LayeredCloakInner>,
    cvar: Condvar,
}

impl<O: LayeredWindowOps + Send + Sync + 'static> fmt::Debug for LayeredCloakLedger<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("LayeredCloakLedger")
            .field("active_hwnds", &guard.by_hwnd.len())
            .field("restoring_hwnds", &guard.restoring_records.len())
            .field("active_tokens", &guard.token_to_hwnd.len())
            .field("emergency_seq", &guard.emergency_seq)
            .finish()
    }
}

/// Drop guard removing `hwnd` from `in_flight_hwnds` (and any `restoring_records` entry) even if
/// a Win32/mock op unwinds.
struct CloakInFlightCleanup<'a, O: LayeredWindowOps + Send + Sync + 'static> {
    ledger: &'a LayeredCloakLedger<O>,
    hwnd: isize,
    clear_restoring: bool,
    active: bool,
}

impl<O: LayeredWindowOps + Send + Sync + 'static> Drop for CloakInFlightCleanup<'_, O> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut guard = self.ledger.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.in_flight_hwnds.remove(&self.hwnd);
        if self.clear_restoring {
            guard.restoring_records.remove(&self.hwnd);
        }
        drop(guard);
        self.ledger.cvar.notify_all();
    }
}

fn restore_record_via_ops<O: LayeredWindowOps>(ops: &O, record: &ActiveLayeredCloak) {
    if !ops.is_window(record.hwnd) {
        return;
    }
    match record.original_layered {
        Some(saved) => {
            // Window already had WS_EX_LAYERED prior to cloaking; restore exact saved attributes
            // without stripping WS_EX_LAYERED.
            let _ = ops.set_layered_attributes(
                record.hwnd,
                saved.color_key,
                saved.alpha,
                saved.flags,
            );
        }
        None => {
            // We temporarily added WS_EX_LAYERED; restore full opacity FIRST, then restore
            // original GWL_EXSTYLE (removing WS_EX_LAYERED).
            let _ = ops.set_layered_attributes(record.hwnd, 0, 255, LWA_ALPHA_FLAG);
            let _ = ops.set_ex_style(record.hwnd, record.orig_ex_style);
        }
    }
}

impl<O: LayeredWindowOps + Send + Sync + 'static> LayeredCloakLedger<O> {
    /// Creates an isolated [`LayeredCloakLedger`] backed by `ops`.
    pub fn new(ops: O) -> Arc<Self> {
        Arc::new(Self {
            ops,
            inner: Mutex::new(LayeredCloakInner::default()),
            cvar: Condvar::new(),
        })
    }

    /// Returns a reference to the underlying [`LayeredWindowOps`].
    #[inline]
    pub fn ops(&self) -> &O {
        &self.ops
    }

    /// Returns the number of currently cloaked HWNDs tracked in this ledger.
    pub fn active_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_hwnd
            .len()
    }

    /// Returns `true` if `hwnd` is currently tracked as cloaked in this ledger.
    pub fn is_cloaked(&self, hwnd: isize) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_hwnd
            .contains_key(&hwnd)
    }

    /// Returns a copy of the tracked [`ActiveLayeredCloak`] record for `hwnd`, if active.
    pub fn active_record(&self, hwnd: isize) -> Option<ActiveLayeredCloak> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_hwnd
            .get(&hwnd)
            .map(|entry| entry.record)
    }

    /// Attempts to cloak `hwnd` to `LWA_ALPHA = 1` while keeping it live for WGC capture.
    ///
    /// - Rejects `hwnd == 0` or `!IsWindow(hwnd)`.
    /// - **Iron rule for self-drawn / DirectComposition windows (WeChat 3.x `UpdateLayeredWindow`,
    ///   WeChat 4.0 `MMUIRenderSubWindowHW`, `WS_EX_NOREDIRECTIONBITMAP`, Chromium/Electron DComp
    ///   hosts, or visible layered direct children):** immediately returns `None` WITHOUT ever
    ///   calling `SetLayeredWindowAttributes` or `SetWindowLongPtrW`, routing Genie cleanly onto
    ///   its zero-style-mutation Path B (`Uncloakable`) handoff.
    /// - **UIPI rollback:** If adding `WS_EX_LAYERED` succeeds but `SetLayeredWindowAttributes`
    ///   fails, rolls back `GWL_EXSTYLE` to `orig_ex_style` and returns `None`.
    pub fn try_cloak(self: &Arc<Self>, hwnd: isize) -> Option<LayeredRestoreGuard<O>> {
        self.try_cloak_with_alpha_checked(hwnd, CLOAK_LAYERED_ALPHA, true)
    }

    /// Attempts to cloak `hwnd` to an arbitrary `LWA_ALPHA = alpha` (e.g. `0` for completely
    /// invisible short-lived Explorer handoff pre-cloaking) without the long-lived DComp child
    /// guard.
    pub(crate) fn try_cloak_with_alpha(
        self: &Arc<Self>,
        hwnd: isize,
        alpha: u8,
    ) -> Option<LayeredRestoreGuard<O>> {
        self.try_cloak_with_alpha_checked(hwnd, alpha, false)
    }

    fn try_cloak_with_alpha_checked(
        self: &Arc<Self>,
        hwnd: isize,
        alpha: u8,
        enforce_dcomp_guard: bool,
    ) -> Option<LayeredRestoreGuard<O>> {
        if hwnd == 0 || !self.ops.is_window(hwnd) {
            return None;
        }

        // Phase 1: Under lock, either attach to an already-cloaked HWND (preserving its true
        // pre-cloak state) or claim exclusive cold-cloak ownership via `in_flight_hwnds`.
        let my_emergency_seq = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            while guard.in_flight_hwnds.contains(&hwnd) {
                guard = self.cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }

            if guard.by_hwnd.contains_key(&hwnd) {
                let token_id = alloc_token_id(&mut guard.next_token_id);
                if let Some(entry) = guard.by_hwnd.get_mut(&hwnd) {
                    entry.tokens.insert(token_id);
                }
                guard.token_to_hwnd.insert(token_id, hwnd);
                return Some(LayeredRestoreGuard {
                    ledger: Arc::clone(self),
                    token_id,
                    hwnd,
                    restored: false,
                });
            }

            guard.in_flight_hwnds.insert(hwnd);
            guard.emergency_seq
        };

        let mut in_flight_cleanup = CloakInFlightCleanup {
            ledger: self,
            hwnd,
            clear_restoring: false,
            active: true,
        };

        // Phase 2: Perform all Win32 probes and style/alpha mutations STRICTLY OUTSIDE any mutex.
        let orig_ex_style = self.ops.get_ex_style(hwnd)?;
        if enforce_dcomp_guard
            && ((orig_ex_style & WS_EX_NOREDIRECTIONBITMAP_BIT) != 0
                || self.ops.has_unreliable_layered_surface(hwnd))
        {
            return None;
        }
        let already_layered = (orig_ex_style & WS_EX_LAYERED_BIT) != 0;

        let record = if already_layered {
            // Iron rule: probe GetLayeredWindowAttributes first. If it fails (UpdateLayeredWindow
            // self-drawn window such as WeChat, or UIPI denial), NEVER call
            // SetLayeredWindowAttributes or SetWindowLongPtrW.
            let saved = self.ops.get_layered_attributes(hwnd)?;
            if !self.ops.set_layered_attributes(
                hwnd,
                saved.color_key,
                alpha,
                (saved.flags & LWA_COLORKEY_FLAG) | LWA_ALPHA_FLAG,
            ) {
                return None;
            }
            ActiveLayeredCloak {
                hwnd,
                orig_ex_style,
                original_layered: Some(saved),
            }
        } else {
            let layered_ex_style = orig_ex_style | WS_EX_LAYERED_BIT;
            if !self.ops.set_ex_style(hwnd, layered_ex_style) {
                return None;
            }
            if !self
                .ops
                .set_layered_attributes(hwnd, 0, alpha, LWA_ALPHA_FLAG)
            {
                // UIPI / unexpected failure after adding WS_EX_LAYERED: roll back cleanly.
                let _ = self.ops.set_ex_style(hwnd, orig_ex_style);
                return None;
            }
            ActiveLayeredCloak {
                hwnd,
                orig_ex_style,
                original_layered: None,
            }
        };

        // Phase 3: Re-lock only to register the active cloak (or detect a concurrent emergency
        // recovery that occurred while our Win32 calls were in flight).
        let registration = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.emergency_seq != my_emergency_seq {
                // Keep `hwnd` in `in_flight_hwnds` and record it in `restoring_records` until the
                // out-of-lock rollback completes so neither a concurrent `try_cloak` nor a second
                // `emergency_restore_all()` can miss or race with the undo.
                guard.restoring_records.insert(hwnd, record);
                in_flight_cleanup.clear_restoring = true;
                None
            } else {
                guard.in_flight_hwnds.remove(&hwnd);
                in_flight_cleanup.active = false;
                let token_id = alloc_token_id(&mut guard.next_token_id);
                let mut tokens = HashSet::with_capacity(1);
                tokens.insert(token_id);
                guard.by_hwnd.insert(hwnd, ActiveHwndCloakEntry { record, tokens });
                guard.token_to_hwnd.insert(token_id, hwnd);
                Some(token_id)
            }
        };

        match registration {
            Some(token_id) => {
                self.cvar.notify_all();
                Some(LayeredRestoreGuard {
                    ledger: Arc::clone(self),
                    token_id,
                    hwnd,
                    restored: false,
                })
            }
            None => {
                // Emergency restore raced while cloaking was in flight: immediately undo outside
                // lock while `in_flight_cleanup` keeps `hwnd` serialized and emergency-tracked.
                restore_record_via_ops(&self.ops, &record);
                None
            }
        }
    }

    fn release_token(&self, token_id: u64) {
        let record_to_restore = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(hwnd) = guard.token_to_hwnd.remove(&token_id) else {
                return;
            };
            let remove_entry = match guard.by_hwnd.get_mut(&hwnd) {
                Some(entry) => {
                    entry.tokens.remove(&token_id);
                    entry.tokens.is_empty()
                }
                None => false,
            };
            if remove_entry {
                guard.by_hwnd.remove(&hwnd).map(|entry| {
                    // Hold `hwnd` in `in_flight_hwnds` and track in `restoring_records` across the
                    // unlocked Win32 restore so concurrent `try_cloak(hwnd)` waits for the clean
                    // restored style and concurrent `emergency_restore_all()` still restores
                    // synchronously before returning.
                    guard.in_flight_hwnds.insert(hwnd);
                    guard.restoring_records.insert(hwnd, entry.record);
                    entry.record
                })
            } else {
                None
            }
        };

        // CRITICAL: perform Win32 restoration outside any mutex.
        if let Some(record) = record_to_restore {
            let _cleanup = CloakInFlightCleanup {
                ledger: self,
                hwnd: record.hwnd,
                clear_restoring: true,
                active: true,
            };
            restore_record_via_ops(&self.ops, &record);
        }
    }

    /// Drains every active (and in-flight restoring) cloak from the registry, releases the mutex
    /// BEFORE any Win32 call, and restores original opacity/layered attributes and `GWL_EXSTYLE`
    /// for each tracked HWND.
    ///
    /// 100% idempotent and safe from panic hooks, console ctrl handlers, hotkey handlers, or `Drop`.
    pub fn emergency_restore_all(&self) {
        let records: Vec<ActiveLayeredCloak> = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.emergency_seq = guard.emergency_seq.wrapping_add(1);
            guard.token_to_hwnd.clear();
            let mut drained: Vec<ActiveLayeredCloak> = guard
                .by_hwnd
                .drain()
                .map(|(_, entry)| entry.record)
                .collect();
            for (_, rec) in guard.restoring_records.drain() {
                if !drained.iter().any(|existing| existing.hwnd == rec.hwnd) {
                    drained.push(rec);
                }
            }
            drained
        };

        // CRITICAL: mutex has been dropped before any Win32 call!
        for record in &records {
            restore_record_via_ops(&self.ops, record);
        }
    }
}

#[inline]
fn alloc_token_id(counter: &mut u64) -> u64 {
    *counter = counter.wrapping_add(1).max(1);
    *counter
}

/// Generic RAII restoration token returned by [`LayeredCloakLedger::try_cloak`] and
/// [`try_cloak_via_layered_alpha_with_ops`].
pub struct LayeredRestoreGuard<O: LayeredWindowOps + Send + Sync + 'static> {
    ledger: Arc<LayeredCloakLedger<O>>,
    token_id: u64,
    hwnd: isize,
    restored: bool,
}

impl<O: LayeredWindowOps + Send + Sync + 'static> fmt::Debug for LayeredRestoreGuard<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayeredRestoreGuard")
            .field("hwnd", &self.hwnd)
            .field("token_id", &self.token_id)
            .field("restored", &self.restored)
            .finish()
    }
}

impl<O: LayeredWindowOps + Send + Sync + 'static> LayeredRestoreGuard<O> {
    /// Returns the `HWND` cloaked by this guard.
    #[inline]
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Consumes this guard and immediately restores the window's original opacity/layered
    /// attributes and `GWL_EXSTYLE` (100% idempotent).
    pub fn restore(mut self) {
        self.restore_inner();
    }

    fn restore_inner(&mut self) {
        if self.restored {
            return;
        }
        self.restored = true;
        self.ledger.release_token(self.token_id);
    }
}

impl<O: LayeredWindowOps + Send + Sync + 'static> Drop for LayeredRestoreGuard<O> {
    fn drop(&mut self) {
        self.restore_inner();
    }
}

/// Testable helper forwarding directly to [`LayeredCloakLedger::try_cloak`].
pub fn try_cloak_via_layered_alpha_with_ops<O: LayeredWindowOps + Send + Sync + 'static>(
    ledger: &Arc<LayeredCloakLedger<O>>,
    hwnd: isize,
) -> Option<LayeredRestoreGuard<O>> {
    ledger.try_cloak(hwnd)
}

static GLOBAL_LAYERED_CLOAK_LEDGER: OnceLock<Arc<LayeredCloakLedger<Win32LayeredWindowOps>>> =
    OnceLock::new();

fn global_layered_cloak_ledger() -> &'static Arc<LayeredCloakLedger<Win32LayeredWindowOps>> {
    GLOBAL_LAYERED_CLOAK_LEDGER.get_or_init(|| LayeredCloakLedger::new(Win32LayeredWindowOps))
}

/// RAII token representing a window cloaked at `LWA_ALPHA = 1` via [`try_cloak_via_layered_alpha`].
///
/// Calling [`LayeredRestoreToken::restore`] or dropping the token idempotently restores the
/// window's original opacity/layered attributes and `GWL_EXSTYLE`. Every live token is also
/// tracked in the process-global emergency registry drained by
/// [`emergency_restore_all_layered_cloaks`] / [`crate::explorer_guard::emergency_restore_all`].
pub struct LayeredRestoreToken {
    inner: LayeredRestoreGuard<Win32LayeredWindowOps>,
}

impl fmt::Debug for LayeredRestoreToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayeredRestoreToken")
            .field("hwnd", &self.inner.hwnd())
            .finish()
    }
}

impl LayeredRestoreToken {
    /// Returns the `HWND` protected by this restoration token.
    #[inline]
    pub fn hwnd(&self) -> isize {
        self.inner.hwnd()
    }

    /// Consumes this token and restores original opacity/layered attributes and `GWL_EXSTYLE`.
    pub fn restore(self) {
        self.inner.restore();
    }
}

/// Attempts to cloak `hwnd` to `LWA_ALPHA = 1` (invisible yet live for WGC capture), returning a
/// [`LayeredRestoreToken`] on success.
///
/// Returns `None` without modifying the window when `hwnd` is invalid, uses `UpdateLayeredWindow`
/// (`WS_EX_LAYERED` set with `GetLayeredWindowAttributes` failing), or is protected by UIPI
/// (automatically rolling back `GWL_EXSTYLE` if `SetLayeredWindowAttributes` fails).
pub fn try_cloak_via_layered_alpha(hwnd: isize) -> Option<LayeredRestoreToken> {
    global_layered_cloak_ledger()
        .try_cloak(hwnd)
        .map(|inner| LayeredRestoreToken { inner })
}

/// Attempts to cloak `hwnd` to full transparency (`LWA_ALPHA = 0`) so fresh Explorer windows
/// remain 100% invisible (zero flash, zero shadow) during handoff while staying live for COM
/// automation and tracked in the emergency restoration ledger.
pub(crate) fn try_cloak_via_layered_zero_alpha(hwnd: isize) -> Option<LayeredRestoreToken> {
    global_layered_cloak_ledger()
        .try_cloak_with_alpha(hwnd, 0)
        .map(|inner| LayeredRestoreToken { inner })
}

/// Re-applies `WS_EX_LAYERED` + `LWA_ALPHA = 0` for an `hwnd` already tracked in the global cloak
/// ledger (for example if Explorer strips `WS_EX_LAYERED` during `ShowWindow`). Performs zero
/// Win32 calls if `hwnd` is not currently cloaked.
pub(crate) fn reassert_layered_zero_alpha(hwnd: isize) {
    let ledger = global_layered_cloak_ledger();
    let record = ledger.active_record(hwnd);
    let Some(record) = record else {
        return;
    };
    if !ledger.ops.is_window(hwnd) {
        return;
    }
    if let Some(cur_ex) = ledger.ops.get_ex_style(hwnd)
        && (cur_ex & WS_EX_LAYERED_BIT) == 0
    {
        let _ = ledger.ops.set_ex_style(hwnd, cur_ex | WS_EX_LAYERED_BIT);
    }
    let (color_key, flags) = match record.original_layered {
        Some(saved) => (saved.color_key, (saved.flags & LWA_COLORKEY_FLAG) | LWA_ALPHA_FLAG),
        None => (0, LWA_ALPHA_FLAG),
    };
    let _ = ledger.ops.set_layered_attributes(hwnd, color_key, 0, flags);
}

/// Immediately and idempotently restores every window currently cloaked by
/// [`try_cloak_via_layered_alpha`], releasing the global registry lock BEFORE invoking any Win32
/// API.
///
/// Always invoked from [`crate::explorer_guard::emergency_restore_all`].
pub fn emergency_restore_all_layered_cloaks() {
    global_layered_cloak_ledger().emergency_restore_all();
}

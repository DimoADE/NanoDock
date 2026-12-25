//! Fullscreen permanent click-through 3D flight transition canvas ([`StageFlightCanvasWindow`]).
//!
//! Architecture invariants:
//! - Hardcodes `WS_EX_TRANSPARENT` inside [`STAGE_FLIGHT_WINDOW_EX_STYLE`] at creation and
//!   NEVER removes it — zero risk of locking external windows or mouse input!
//! - Stays hidden (`SW_HIDE`) whenever no flight transition is active (zero DWM hit/compositing cost).
//! - Z-ordered strictly below shell overlays (`MenuBar`, `Dock`, `Popover`) via
//!   [`super::overlay_wnd::ensure_swap_geometry`].

use std::mem::{size_of, zeroed};
use std::sync::Once;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11ShaderResourceView};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HMENU, HTTRANSPARENT, LoadCursorW,
    IDC_ARROW, MA_NOACTIVATE, RegisterClassExW, SW_HIDE, ShowWindow, WM_MOUSEACTIVATE,
    WM_NCHITTEST, WNDCLASSEXW, WNDCLASS_STYLES, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WINDOW_EX_STYLE,
};
use windows_core::w;

use super::overlay_scene::{
    StageBadgeGroupDrawCmd, StageCardDrawCmd, StageGpuShared, clear_swap_transparent,
    create_dcomp_swap_chain, draw_stage_scene, position_stage_window_below_shell_overlays,
    prepare_swap_geometry, recreate_swap_rtv, reveal_stage_window,
};
use crate::ui::Rect2D;

/// Immutable extended window style bits locked onto every [`StageFlightCanvasWindow`].
pub const STAGE_FLIGHT_WINDOW_EX_STYLE: u32 = WS_EX_NOREDIRECTIONBITMAP.0
    | WS_EX_LAYERED.0
    | WS_EX_TRANSPARENT.0
    | WS_EX_TOPMOST.0
    | WS_EX_TOOLWINDOW.0
    | WS_EX_NOACTIVATE.0;

static FLIGHT_CLASS_ONCE: Once = Once::new();

/// Delay before shrinking a hidden fullscreen flight swapchain back to `1x1` on discrete GPUs
/// so back-to-back Stage Manager switches avoid synchronous `Flush() + ResizeBuffers` stalls.
pub(crate) const FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY: Duration = Duration::from_secs(8);

/// Tighter idle shrink delay (`3 s`) active when [`nano_core::RenderRuntimeSignals::is_low_cost_igpu`]
/// reports a bandwidth/VRAM-constrained integrated or virtual GPU.
pub(crate) const FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY_IGPU: Duration = Duration::from_secs(3);

/// Resolves the idle flight swapchain shrink delay for the current GPU optical quality tier.
#[inline]
pub(crate) const fn flight_idle_shrink_delay(low_cost_igpu: bool) -> Duration {
    if low_cost_igpu {
        FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY_IGPU
    } else {
        FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY
    }
}

/// Pure policy deciding whether a hidden flight canvas swapchain should be shrunk to `1x1`
/// against an explicit idle threshold `delay`.
#[inline]
pub(crate) fn should_shrink_idle_flight_with_delay(
    visible: bool,
    size_phys: (u32, u32),
    has_rtv: bool,
    idle_elapsed: Option<Duration>,
    delay: Duration,
) -> bool {
    !visible && (size_phys != (1, 1) || has_rtv) && idle_elapsed.is_some_and(|e| e >= delay)
}

/// Pure policy deciding whether a hidden flight canvas swapchain should be shrunk to `1x1`.
#[inline]
#[cfg(test)]
pub(crate) fn should_shrink_idle_flight(
    visible: bool,
    size_phys: (u32, u32),
    has_rtv: bool,
    idle_elapsed: Option<Duration>,
) -> bool {
    should_shrink_idle_flight_with_delay(
        visible,
        size_phys,
        has_rtv,
        idle_elapsed,
        FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY,
    )
}

/// Per-monitor flight transition input payload rendered in true monitor physical pixels.
pub(super) struct StageFlightRenderInput {
    pub(super) origin_phys: (i32, i32),
    pub(super) size_phys: (u32, u32),
    pub(super) view_coords_px: (f32, f32),
    pub(super) solid_pills: Vec<(Rect2D, f32, [f32; 4])>,
    pub(super) cards: Vec<StageCardDrawCmd>,
    pub(super) badge_groups: Vec<StageBadgeGroupDrawCmd>,
    pub(super) shell_anchors: std::sync::Arc<Vec<isize>>,
}

/// Per-monitor permanent click-through flight overlay shown strictly during ~240ms flights,
/// with its DirectComposition root detached while hidden so DWM incurs zero compositing cost.
pub(super) struct StageFlightCanvasWindow {
    pub(super) hwnd: HWND,
    swap: IDXGISwapChain1,
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
    visual_attached: bool,
    rtv: Option<ID3D11RenderTargetView>,
    origin_phys: (i32, i32),
    size_phys: (u32, u32),
    visible: bool,
    idle_since: Option<Instant>,
}

impl StageFlightCanvasWindow {
    pub(super) fn new(
        gpu: &StageGpuShared,
        origin_phys: (i32, i32),
        size_phys: (u32, u32),
    ) -> Result<Self, String> {
        ensure_flight_window_class(gpu.hinst);
        let w = size_phys.0.max(8);
        let h = size_phys.1.max(8);
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(STAGE_FLIGHT_WINDOW_EX_STYLE),
                w!("RuneMacShellStageFlight"),
                w!("Rune Stage Manager Flight Canvas"),
                WS_POPUP,
                origin_phys.0,
                origin_phys.1,
                w as i32,
                h as i32,
                Some(HWND::default()),
                Some(HMENU::default()),
                Some(gpu.hinst),
                None,
            )
        }
        .map_err(|e| format!("CreateWindowExW(StageFlight): {e}"))?;

        let (swap, target, visual) = match create_dcomp_swap_chain(gpu, hwnd, w, h) {
            Ok(t) => t,
            Err(e) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return Err(e);
            }
        };

        let mut win = Self {
            hwnd,
            swap,
            target,
            visual,
            visual_attached: true,
            rtv: None,
            origin_phys,
            size_phys: (w, h),
            visible: false,
            idle_since: Some(Instant::now()),
        };
        win.rtv = Some(recreate_swap_rtv(&win.swap, &gpu.device)?);
        clear_swap_transparent(&win.swap, win.rtv.as_ref(), gpu);
        unsafe {
            let _ = win.target.SetRoot(None);
        }
        win.visual_attached = false;
        gpu.commit_dcomp();
        Ok(win)
    }

    /// Hides the flight HWND and detaches its DComp visual tree while deferring swapchain
    /// shrinking for [`FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY`] (`8 s`) so back-to-back flights on
    /// integrated GPUs never stall on `Flush() + ResizeBuffers(1, 1)` every transition.
    pub(super) fn hide(&mut self, _gpu: &StageGpuShared) -> bool {
        let mut changed = false;
        if self.visual_attached {
            unsafe {
                let _ = self.target.SetRoot(None);
            }
            self.visual_attached = false;
            changed = true;
        }
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
            changed = true;
        }
        if self.size_phys != (1, 1) || self.rtv.is_some() {
            self.idle_since.get_or_insert_with(Instant::now);
        }
        changed
    }

    /// Shrinks a hidden fullscreen flight swapchain to `1x1` once it has remained idle for at
    /// least [`flight_idle_shrink_delay`] (`3 s` on low-cost iGPU / `8 s` on discrete GPU),
    /// reclaiming VRAM without stalling consecutive flight animations.
    pub(crate) fn shrink_if_idle(
        &mut self,
        gpu: &StageGpuShared,
        now: Instant,
        low_cost_igpu: bool,
    ) -> bool {
        if self.visible {
            self.idle_since = None;
            return false;
        }
        let delay = flight_idle_shrink_delay(low_cost_igpu);
        let elapsed = self.idle_since.map(|t| now.saturating_duration_since(t));
        if !should_shrink_idle_flight_with_delay(
            self.visible,
            self.size_phys,
            self.rtv.is_some(),
            elapsed,
            delay,
        ) {
            return false;
        }
        let _ctx_guard = super::overlay_scene::StageContextLockGuard::enter(&gpu.context);
        unsafe {
            gpu.context.OMSetRenderTargets(None, None);
        }
        self.rtv = None;
        unsafe {
            gpu.context.Flush();
        }
        let resized = unsafe {
            self.swap
                .ResizeBuffers(
                    2,
                    1,
                    1,
                    windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN,
                    windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0),
                )
                .is_ok()
        };
        if resized {
            // Keep `size_phys` in sync with the shrunk swapchain so `prepare_swap_geometry`
            // detects `(1, 1) != (w, h)` and resizes back to the monitor on the next flight.
            self.size_phys = (1, 1);
        }
        self.idle_since = None;
        true
    }

    /// Returns milliseconds remaining until [`Self::shrink_if_idle`] is due, or `None` when active
    /// or already shrunk.
    pub(super) fn next_shrink_wait_ms(&self, now: Instant, low_cost_igpu: bool) -> Option<u32> {
        if self.visible || (self.size_phys == (1, 1) && self.rtv.is_none()) {
            return None;
        }
        let since = self.idle_since?;
        let delay = flight_idle_shrink_delay(low_cost_igpu);
        let dl = since + delay;
        let rem = dl.saturating_duration_since(now).as_millis();
        Some(rem.clamp(16, delay.as_millis()) as u32)
    }

    #[inline]
    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(super) fn demote_below_screenshot(&self, non_topmost_target: Option<isize>) {
        if self.visible {
            let _ = shell_compositor::yield_shell_overlay_below_screenshot(
                self.hwnd.0 as isize,
                non_topmost_target,
            );
        }
    }

    pub(super) fn restore_zorder_below_shell(&self, anchors: &[isize]) {
        if self.visible {
            position_stage_window_below_shell_overlays(
                self.hwnd,
                anchors,
                self.origin_phys.0,
                self.origin_phys.1,
                self.size_phys.0 as i32,
                self.size_phys.1 as i32,
                false,
            );
        }
    }

    pub(super) fn render_frame(
        &mut self,
        gpu: &StageGpuShared,
        icon_array_srv: &ID3D11ShaderResourceView,
        input: &StageFlightRenderInput,
    ) -> Result<(), String> {
        if input.cards.is_empty() && input.badge_groups.is_empty() && input.solid_pills.is_empty() {
            let _ = self.hide(gpu);
            return Ok(());
        }
        self.idle_since = None;
        let was_visible = self.visible;
        // Frame-0-First invariant: resize & draw BEFORE attaching DComp visual or calling
        // ShowWindow so DWM never composites an uninitialized/black swapchain buffer.
        // Do NOT overwrite `self.size_phys` before `prepare_swap_geometry`: a hidden canvas has
        // `self.size_phys == (1, 1)` matching its shrunk swapchain, and `prepare_swap_geometry`
        // relies on `*cur_size != (w, h)` to call `ResizeBuffers` back to monitor resolution.
        prepare_swap_geometry(
            self.hwnd,
            gpu,
            &self.swap,
            &mut self.rtv,
            &mut self.origin_phys,
            &mut self.size_phys,
            input.origin_phys,
            input.size_phys,
            &input.shell_anchors,
            was_visible,
            true,
        )?;

        let rtv = match &self.rtv {
            Some(r) => r,
            None => {
                self.rtv = Some(recreate_swap_rtv(&self.swap, &gpu.device)?);
                self.rtv.as_ref().ok_or_else(|| "missing flight RTV".to_string())?
            }
        };

        draw_stage_scene(
            gpu,
            rtv,
            &self.swap,
            self.hwnd,
            icon_array_srv,
            self.size_phys,
            input.view_coords_px,
            &input.solid_pills,
            &input.cards,
            &input.badge_groups,
        )?;

        if !self.visual_attached {
            unsafe {
                let _ = self.target.SetRoot(&self.visual);
            }
            self.visual_attached = true;
            gpu.commit_dcomp();
        }
        if !was_visible {
            reveal_stage_window(
                self.hwnd,
                self.origin_phys,
                self.size_phys,
                &input.shell_anchors,
                true,
            );
            self.visible = true;
        }
        Ok(())
    }
}

impl Drop for StageFlightCanvasWindow {
    fn drop(&mut self) {
        self.rtv = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn ensure_flight_window_class(hinst: windows::Win32::Foundation::HINSTANCE) {
    FLIGHT_CLASS_ONCE.call_once(|| unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(stage_flight_wnd_proc),
            hInstance: hinst,
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszClassName: w!("RuneMacShellStageFlight"),
            ..zeroed()
        };
        let _ = RegisterClassExW(&wc);
    });
}

unsafe extern "system" fn stage_flight_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }))
    .unwrap_or(LRESULT(0))
}

#[cfg(test)]
mod idle_shrink_tests {
    use super::*;

    #[test]
    fn flight_swapchain_shrink_waits_for_eight_seconds_idle() {
        assert!(!should_shrink_idle_flight(
            true,
            (1920, 1080),
            true,
            Some(Duration::from_secs(10)),
        ));
        assert!(!should_shrink_idle_flight(
            false,
            (1920, 1080),
            true,
            Some(Duration::from_secs(7)),
        ));
        assert!(should_shrink_idle_flight(
            false,
            (1920, 1080),
            true,
            Some(FLIGHT_SWAPCHAIN_IDLE_SHRINK_DELAY),
        ));
        assert!(!should_shrink_idle_flight(
            false,
            (1, 1),
            false,
            Some(Duration::from_secs(20)),
        ));
    }
}

//! A click-through DWM surface below the popover keeps its WGC crop and hit region small.
use shell_compositor::{CenterMistStyle, HostBackdropController, MonitorBoundsPx, RectPx};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsWindow, IsWindowVisible, LWA_ALPHA, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
        SetWindowPos, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
};
use windows_core::w;

use crate::state::ShellRuntime;

use super::state::PopoverController;

pub(super) struct CenterMist {
    hwnd: isize,
    bounds: RectPx,
    style: CenterMistStyle,
    backdrop: Option<HostBackdropController>,
    visible: bool,
}

fn resolve_center_mist_style(runtime: Option<&ShellRuntime>) -> CenterMistStyle {
    let Some(rt) = runtime else {
        return CenterMistStyle::default();
    };
    let dark = rt.effective_dark_theme();
    let (frosted, tinted, blur_percent) = {
        let store = rt
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cfg = store.settings();
        (
            cfg.preferences.frosted,
            cfg.glass_style == shell_win32::dock_store::GlassStyle::Tinted,
            cfg.preferences.blur,
        )
    };
    CenterMistStyle {
        dark,
        frosted,
        tinted,
        blur_percent,
    }
}

fn mist_bounds(screen: MonitorBoundsPx) -> RectPx {
    let height = ((screen.bottom - screen.top) as f32 * 0.96).round() as i32;
    let width = ((height as f32 * 0.72).round() as i32).min(screen.right - screen.left);
    RectPx {
        left: screen.right - width,
        top: screen.top,
        right: screen.right,
        bottom: screen.top + height,
    }
}

/// Ensures the feathered top-right mist always extends comfortably past `card.left` (e.g. for
/// standalone MenuBar Network/Battery sheets anchored left of Control Center on compact screens).
fn mist_bounds_for_card(screen: MonitorBoundsPx, card: RectPx) -> RectPx {
    let base = mist_bounds(screen);
    let feather_pad = (card.width() / 2).max(120);
    let min_left = card.left.saturating_sub(feather_pad).max(screen.left);
    RectPx {
        left: base.left.min(min_left),
        top: base.top,
        right: base.right,
        bottom: base.bottom,
    }
}

/// Keeps `mist_hwnd` immediately behind `popover_hwnd` in Z-order without activating or moving
/// either window (used during screenshot yield demotion and topmost restoration).
pub(crate) fn keep_center_mist_behind_popover(mist_hwnd: isize, popover_hwnd: isize) {
    if mist_hwnd == 0 || popover_hwnd == 0 || mist_hwnd == popover_hwnd {
        return;
    }
    let mist = HWND(mist_hwnd as *mut _);
    let pop = HWND(popover_hwnd as *mut _);
    unsafe {
        if !IsWindow(Some(mist)).as_bool()
            || !IsWindowVisible(mist).as_bool()
            || !IsWindow(Some(pop)).as_bool()
            || !IsWindowVisible(pop).as_bool()
        {
            return;
        }
        let _ = SetWindowPos(
            mist,
            Some(pop),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

impl CenterMist {
    pub(super) fn tint_rgba(&self) -> [f32; 4] {
        self.style.tint_rgba()
    }

    fn new(bounds: RectPx, style: CenterMistStyle) -> Result<Self, String> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|e| e.to_string())?;
        let mut mist = Self {
            hwnd: hwnd.0 as isize,
            bounds,
            style,
            backdrop: None,
            visible: false,
        };
        // Initialize per-window opacity before the first SWP_SHOWWINDOW. The
        // feathered alpha mask blends the single-pass tinted blur smoothly into the desktop.
        // Intentionally do NOT set `WDA_EXCLUDEFROMCAPTURE` on the mist surface so
        // screenshots capture the mist halo cleanly alongside the popover cards.
        unsafe { SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA) }
            .map_err(|e| e.to_string())?;
        mist.backdrop = Some(
            HostBackdropController::attach_center_mist_styled(
                mist.hwnd,
                bounds.width(),
                bounds.height(),
                style,
            )
            .map_err(|e| e.to_string())?,
        );
        Ok(mist)
    }

    pub(super) fn show_behind(&mut self, popover: isize) -> Result<(), String> {
        let rect = self.bounds;
        unsafe {
            SetWindowPos(
                HWND(self.hwnd as *mut _),
                Some(HWND(popover as *mut _)),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .map_err(|e| e.to_string())?;
        self.visible = true;
        Ok(())
    }

    fn ensure_behind_if_visible(&self, popover: isize) {
        if self.visible {
            keep_center_mist_behind_popover(self.hwnd, popover);
        }
    }
}

impl Drop for CenterMist {
    fn drop(&mut self) {
        self.backdrop = None;
        unsafe {
            let _ = DestroyWindow(HWND(self.hwnd as *mut _));
        }
    }
}

/// Pure predicate deciding whether `CenterMist` (a near-fullscreen D2D1 backdrop window) should
/// be suppressed to avoid triple-blur bandwidth exhaustion on iGPUs or unsupported Win10 hosts.
#[inline]
pub(super) const fn should_suppress_center_mist_for_env(
    low_cost_igpu: bool,
    host_backdrop_supported: bool,
) -> bool {
    low_cost_igpu || !host_backdrop_supported
}

/// Returns `true` when `CenterMist` should be skipped for the live runtime environment.
#[inline]
pub(super) fn should_suppress_center_mist(runtime: Option<&ShellRuntime>) -> bool {
    let low_cost_igpu = runtime.is_some_and(ShellRuntime::is_low_cost_igpu);
    should_suppress_center_mist_for_env(
        low_cost_igpu,
        shell_compositor::is_host_backdrop_supported(),
    )
}

impl PopoverController {
    pub(super) fn sync_center_mist(
        &mut self,
        monitor: MonitorBoundsPx,
        card: RectPx,
        runtime: Option<&ShellRuntime>,
        defer_show: bool,
    ) -> Result<(), String> {
        if should_suppress_center_mist(runtime) {
            self.mist = None;
            self.pending_mist_reveal = false;
            if let Some(rt) = runtime {
                rt.set_center_mist_hwnd(0);
            }
            return Ok(());
        }
        let bounds = mist_bounds_for_card(monitor, card);
        let style = resolve_center_mist_style(runtime);
        let recreated = self
            .mist
            .as_ref()
            .is_none_or(|mist| mist.bounds != bounds || mist.style != style);
        if recreated {
            self.mist = Some(CenterMist::new(bounds, style)?);
        }
        let should_defer = defer_show || self.pending_mist_reveal;
        let popover_hwnd = self.hwnd;
        if let Some(mist) = self.mist.as_mut() {
            if let Some(rt) = runtime {
                rt.set_center_mist_hwnd(mist.hwnd);
            }
            if should_defer && !mist.visible {
                self.pending_mist_reveal = true;
            } else if !mist.visible {
                self.pending_mist_reveal = false;
                mist.show_behind(popover_hwnd)?;
            } else {
                self.pending_mist_reveal = false;
                mist.ensure_behind_if_visible(popover_hwnd);
            }
        }
        Ok(())
    }

    /// Reveals a deferred `CenterMist` surface on the exact vsync that Rune uncloaks the lazily
    /// created `PopoverWindow` after Frame 0 presents, eliminating the pre-frame dark veil flash.
    pub fn on_frame_drawn(&mut self) {
        if !self.pending_mist_reveal {
            return;
        }
        self.pending_mist_reveal = false;
        let popover_hwnd = self.hwnd;
        if popover_hwnd == 0 || self.active_source.is_none() {
            return;
        }
        if let Some(mist) = self.mist.as_mut()
            && !mist.visible
            && let Err(err) = mist.show_behind(popover_hwnd)
        {
            eprintln!("[shell-app] desktop mist deferred reveal: {err}");
        }
    }
}

/// Computes the mist-lens signal for `OpticalCompositor` on `CenterMist`-backed panels.
///
/// Whenever `CenterMist` is active behind the popover window (both `allow_screenshots == true`
/// per-window WGC capture and `allow_screenshots == false` monitor capture), signaling a non-zero
/// `LensBackdropTint` switches untinted desktop-lens cards into the decoupled mist-lens shader
/// path: the flat interior stays translucent so the real radially-feathered DWM `CenterMist`
/// shines directly through (never a milky white sheet and never an opaque black slab), while the
/// curved glass bezel refracts the sharp captured desktop via 3D Snell-Descartes optics.
#[inline]
pub(super) fn resolve_mist_lens_backdrop_tint(
    mist_active: bool,
    _allow_screenshots: bool,
    mist_tint: Option<[f32; 4]>,
) -> [f32; 4] {
    if mist_active {
        mist_tint.unwrap_or([0.0; 4])
    } else {
        [0.0; 4]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_mist_suppressed_on_igpu_or_unsupported_host_backdrop() {
        assert!(!should_suppress_center_mist_for_env(false, true));
        assert!(should_suppress_center_mist_for_env(true, true));
        assert!(should_suppress_center_mist_for_env(false, false));
        assert!(should_suppress_center_mist_for_env(true, false));
    }

    #[test]
    fn mist_lens_tint_activates_whenever_center_mist_is_active() {
        let mist = [10.0 / 255.0, 11.0 / 255.0, 15.0 / 255.0, 0.76];
        assert_eq!(resolve_mist_lens_backdrop_tint(true, true, Some(mist)), mist);
        assert_eq!(resolve_mist_lens_backdrop_tint(true, false, Some(mist)), mist);
        assert_eq!(
            resolve_mist_lens_backdrop_tint(false, true, Some(mist)),
            [0.0; 4]
        );
        assert_eq!(resolve_mist_lens_backdrop_tint(true, true, None), [0.0; 4]);
    }

    use shell_compositor::{
        PopoverAnchor, compute_popover_rect_px, expand_card_rect_with_shadow_margin_px,
    };
    use shell_ui::{PopoverContent, compute_popover_size_dip};

    fn top_right_crop(bounds: MonitorBoundsPx, scale: f32, content: PopoverContent) -> RectPx {
        let mut controller = PopoverController::new(String::new(), true);
        let size = compute_popover_size_dip(&content);
        controller.active_content = Some(content);
        let card = compute_popover_rect_px(
            PopoverAnchor::TopRight {
                margin_right_dip: 8.,
                menubar_height_dip: shell_ui::MENUBAR_HEIGHT_DIP,
            },
            size,
            bounds,
            scale,
        );
        let margin = controller.active_shadow_margin();
        let (outer, inner) = expand_card_rect_with_shadow_margin_px(card, margin, scale);
        assert_eq!(inner.left + outer.left, card.left);
        assert!(controller.is_window_point_in_card_dip(margin + 1., margin + 1.));
        assert!(!controller.is_window_point_in_card_dip(margin - 1., margin + 1.));
        outer
    }

    #[test]
    fn center_capture_including_the_shadow_stays_inside_the_trigger_monitor() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let bounds = MonitorBoundsPx::new(-2560, -200, 0, 1240);
            for content in [
                PopoverContent::ControlCenter(Default::default()),
                PopoverContent::NotificationCenter(Default::default()),
            ] {
                let outer = top_right_crop(bounds, scale, content);
                assert!(
                    outer.left >= bounds.left && outer.right <= bounds.right,
                    "{outer:?}"
                );
                assert!(
                    outer.top >= bounds.top && outer.bottom <= bounds.bottom,
                    "{outer:?}"
                );
            }
        }
    }

    // Requires an unlocked interactive Windows desktop with monitor capture enabled.
    // Only inspect shared texture dimensions. No desktop pixels are mapped or saved.
    #[test]
    #[ignore = "live Windows Graphics Capture"]
    fn wgc_publishes_client_sized_center_textures_at_the_screen_edge() {
        use crate::os_services::live_window_capture::dock::worker::BackdropCapture;
        use std::time::Duration;

        let bounds = shell_compositor::get_primary_monitor_bounds_px();
        let host = CenterMist::new(mist_bounds(bounds), CenterMistStyle::default()).unwrap();
        let hwnd = HWND(host.hwnd as *mut _);
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::WDA_NONE,
            )
        }
        .unwrap();
        let surface = rune::NativeSurface::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut worker = BackdropCapture::start(surface.clone(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        for content in [
            PopoverContent::ControlCenter(Default::default()),
            PopoverContent::NotificationCenter(Default::default()),
        ] {
            let rect = top_right_crop(bounds, 1., content);
            worker.sync(
                host.hwnd,
                (rect.left, rect.top),
                (rect.width(), rect.height()),
                true,
                false,
            );
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .unwrap();
                if surface
                    .latest()
                    .is_some_and(|frame| frame.size == [rect.width() as u32, rect.height() as u32])
                {
                    break;
                }
            }
        }
        worker.stop();
        drop(worker);
        while surface.latest().is_some() {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
    }

    #[test]
    fn hidden_mist_attaches_blur_and_releases_its_native_window() {
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};
        let bounds = mist_bounds(MonitorBoundsPx {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        });
        let mist = CenterMist::new(bounds, CenterMistStyle::default()).unwrap();
        let hwnd = HWND(mist.hwnd as *mut _);
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert!(mist.backdrop.as_ref().unwrap().uses_effect_brush());
        drop(mist);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn mist_is_anchored_to_the_trigger_display_even_at_negative_origins() {
        let bounds = mist_bounds(MonitorBoundsPx {
            left: -1920,
            top: -180,
            right: 0,
            bottom: 900,
        });
        assert_eq!((bounds.right, bounds.top), (0, -180));
        assert!(bounds.width() > 700 && bounds.height() > 1000);
        assert!(bounds.left >= -1920 && bounds.bottom <= 900);

        // Standalone Network / Battery sheet positioned further left still stays inside mist.
        let compact = MonitorBoundsPx::new(0, 0, 1280, 720);
        let left_card = RectPx::new(620, 34, 940, 452);
        let expanded = mist_bounds_for_card(compact, left_card);
        assert_eq!(expanded.right, compact.right);
        assert!(expanded.left < left_card.left);
        assert!(expanded.left >= compact.left);
    }
}

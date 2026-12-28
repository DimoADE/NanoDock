//! Rune `WindowSpec`, `WindowOptions`, surface bootstrap, and interactive UI callback wiring
//! for the transparent `desktop_widgets` GPU window, decoupled via [`WidgetsHostBridge`].

use std::sync::{Arc, Mutex};

use rune::{AnyWindowSpec, App, AppHandle, AppSpec, NativeSurface, WindowOptions, WindowSpec};
use shell_compositor::{DesktopWidgetsSurfaceController, DesktopWidgetsSurfaceWakeHandle};

use crate::ui::{
    DesktopWidgetsCallbacks, DesktopWidgetsState, desktop_widgets_poll, desktop_widgets_view,
};

use super::bridge::{WidgetOpticalLensProbe, WidgetsHostBridge};
use super::controller::DesktopWidgetsController;
use super::handle::WidgetsHostHandle;
use super::popover_routing::build_desktop_widgets_callbacks_for_monitor;
use super::scenes::DESKTOP_WIDGET_SCENES;

fn default_widget_state() -> DesktopWidgetsState {
    DesktopWidgetsState::new([0.0, 0.0, 1280.0, 800.0], true, false)
}

/// Primary monitor geometry passed to [`init_desktop_widgets_surface`].
#[derive(Clone, Copy, Debug)]
pub struct DesktopWidgetsInitLayout {
    pub monitor_origin_px: (i32, i32),
    pub monitor_size_px: (u32, u32),
    pub dpi_scale: f32,
}

/// Builds Win32 bottom-most transparent `WindowOptions` for the desktop widget canvas.
pub fn shell_desktop_widgets_window_options(
    pos_px: (i32, i32),
    size_px: Option<(u32, u32)>,
) -> WindowOptions {
    let mut opts = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .resizable(false)
        .always_on_top(false)
        .min_size((0.0, 0.0))
        .windows(|w| {
            w.no_activate(true)
                .tool_window(true)
                .composition_topmost(true)
        })
        .position(pos_px);
    if let Some(sz) = size_px {
        opts = opts.physical_size(sz);
    }
    opts
}

/// Constructs the Rune `App<DesktopWidgetsState>` with optical compositor + lens probe via `bridge`.
pub(crate) fn build_desktop_widgets_app_with_lens_bridge(
    dev_mode: bool,
    work_area_dip: [f32; 4],
    dark: bool,
    reduce_transparency: bool,
    lens_surface: Option<NativeSurface>,
    bridge: &dyn WidgetsHostBridge,
) -> (
    App<DesktopWidgetsState>,
    AppHandle<DesktopWidgetsState>,
    Arc<dyn WidgetOpticalLensProbe>,
) {
    let app_spec = AppSpec {
        scenes: DESKTOP_WIDGET_SCENES,
        poll: Some(desktop_widgets_poll),
        ..AppSpec::new(
            "Rune Desktop Widgets",
            (work_area_dip[2].max(800.0), work_area_dip[3].max(600.0)),
            default_widget_state,
            desktop_widgets_view,
        )
    };
    let host_backdrop_unavailable = !shell_compositor::is_host_backdrop_supported();
    let low_cost_igpu = bridge.detected_low_cost_igpu().unwrap_or(false);
    let allow_screenshots = bridge.allow_screenshots();
    let raw_app = App::new(app_spec).frame_latency(1).init(move || {
        let mut st = DesktopWidgetsState::new(work_area_dip, dark, reduce_transparency);
        st.dev_mode = dev_mode;
        st.host_backdrop_unavailable = host_backdrop_unavailable;
        st.low_cost_igpu = low_cost_igpu;
        st.allow_screenshots = allow_screenshots;
        st
    });
    let (app, lens_probe) = bridge.attach_widgets_compositor(raw_app, lens_surface);
    let handle = app.handle();
    (app, handle, lens_probe)
}

/// Attaches HWND creation, DPI tracking, and frame-drawn DComp backdrop synchronization.
pub fn build_desktop_widgets_window_spec(
    is_headless: bool,
    use_layout_px: bool,
    mut app: App<DesktopWidgetsState>,
    bridge: &Arc<dyn WidgetsHostBridge>,
    controller: &Arc<Mutex<DesktopWidgetsController>>,
    extract_hwnd: fn(&rune::WindowHandle) -> Option<isize>,
) -> AnyWindowSpec {
    let surface_slot: Arc<Mutex<Option<DesktopWidgetsSurfaceController>>> =
        Arc::new(Mutex::new(None));
    let capture_slot = controller
        .lock()
        .map(|c| c.primary_backdrop_capture_slot())
        .unwrap_or_else(|_| Arc::new(Mutex::new(None)));
    let surface_wake = controller
        .lock()
        .map(|c| c.surface_wake())
        .unwrap_or_else(|_| DesktopWidgetsSurfaceWakeHandle::new(1.0));
    let optical_lens = controller
        .lock()
        .map(|c| Arc::clone(&c.primary_optical_lens))
        .unwrap_or_else(|_| Arc::new(super::bridge::NoopOpticalLensProbe));

    if !is_headless {
        let b_drawn = Arc::clone(bridge);
        let ctrl_drawn = Arc::clone(controller);
        let slot_drawn = Arc::clone(&surface_slot);
        let wake_drawn = surface_wake.clone();
        let cap_drawn = Arc::clone(&capture_slot);
        let lens_drawn = optical_lens;
        app = app.on_frame_drawn(move |rt| {
            DesktopWidgetsController::handle_desktop_widgets_frame_drawn(
                rt,
                b_drawn.as_ref(),
                &ctrl_drawn,
                &slot_drawn,
                &wake_drawn,
                &cap_drawn,
                Some(lens_drawn.as_ref()),
            );
        });
    }

    let (origin_px, win_rect_px) = if let Ok(ctrl) = controller.lock() {
        let rect = if is_headless {
            ctrl.work_area_window_rect_px()
        } else {
            ctrl.primary_initial_window_rect_px()
        };
        ((rect.left, rect.top), rect)
    } else {
        ((0, 0), shell_compositor::RectPx::new(0, 0, 1280, 800))
    };
    let size_px = (
        win_rect_px.width().max(1) as u32,
        win_rect_px.height().max(1) as u32,
    );

    let b_created = Arc::clone(bridge);
    let ctrl_created = Arc::clone(controller);
    let slot_created = Arc::clone(&surface_slot);
    let wake_created = surface_wake;
    WindowSpec::from_app("desktop_widgets", app)
        .options(shell_desktop_widgets_window_options(
            origin_px,
            use_layout_px.then_some(size_px),
        ))
        .on_created(move |handle| {
            if !is_headless && let Some(hwnd) = extract_hwnd(&handle) {
                DesktopWidgetsController::attach_desktop_widgets_surface_on_ui_thread(
                    hwnd,
                    &b_created,
                    &ctrl_created,
                    &slot_created,
                    &wake_created,
                );
            }
        })
        .boxed()
}

/// Initializes desktop widgets `App`, `AppHandle`, and typed [`WidgetsHostHandle`].
pub fn init_desktop_widgets_surface(
    is_headless: bool,
    is_virtual_desktop: bool,
    dev_mode: bool,
    layout: DesktopWidgetsInitLayout,
    bridge: Arc<dyn WidgetsHostBridge>,
) -> (
    App<DesktopWidgetsState>,
    AppHandle<DesktopWidgetsState>,
    WidgetsHostHandle,
) {
    let scale = layout.dpi_scale.max(0.5);
    let work_area_dip = [
        0.0,
        0.0,
        (layout.monitor_size_px.0 as f32 / scale).max(800.0),
        (layout.monitor_size_px.1 as f32 / scale).max(600.0),
    ];
    let dark = bridge.effective_dark_theme();
    let rt_trans = bridge.effective_reduce_transparency();
    let allow_screenshots = bridge.allow_screenshots();
    let ctrl = DesktopWidgetsController::new_shared(
        is_headless,
        dev_mode,
        work_area_dip,
        layout.monitor_origin_px,
        scale,
        dark,
        rt_trans,
    );
    if let Ok(mut c) = ctrl.lock() {
        c.allow_screenshots = allow_screenshots;
    }
    let lens_surface = (!is_headless).then(NativeSurface::new);
    let (app, handle, optical_lens) = build_desktop_widgets_app_with_lens_bridge(
        dev_mode,
        work_area_dip,
        dark,
        rt_trans,
        lens_surface.clone(),
        bridge.as_ref(),
    );
    if !is_headless {
        if let Ok(mut c) = ctrl.lock() {
            c.primary_optical_lens = optical_lens;
            if let Some(surface) = lens_surface {
                let wake_handle = handle.clone();
                if let Ok(mut cap) = c.primary_backdrop_capture.lock() {
                    *cap = bridge
                        .start_backdrop_capture(surface, Arc::new(move || wake_handle.wake()));
                }
            }
            if bridge.auto_widgets_enabled() {
                c.populate_empty_desktop(bridge.as_ref());
            }
            c.locale = bridge.locale();
            c.set_primary_monitor_id(bridge.primary_monitor_id());
            c.rebuild_views_from_layout();
            let wake_bind = c.surface_wake();
            let origin_bind = layout.monitor_origin_px;
            handle.update(move |st, _| {
                st.bind_live_surface_wake(wake_bind, origin_bind);
            });
            c.set_app_handle(handle.clone());
            bridge.set_desktop_widgets_surface_wake(c.surface_wake());
            bridge.set_desktop_widgets_handle(handle.clone());
            bridge.set_widget_summary(c.build_runtime_summary());
        }
    } else if is_virtual_desktop && let Ok(mut c) = ctrl.lock() {
        c.seed_virtual_desktop(dev_mode, handle.clone(), bridge.as_ref());
    }
    let host_handle = WidgetsHostHandle::new(ctrl, bridge);
    (app, handle, host_handle)
}

/// Wires pointer drag, Smart Stack paging, context menus, and Dev Mode callbacks to the controller.
pub fn build_desktop_widgets_callbacks(
    bridge: Arc<dyn WidgetsHostBridge>,
    controller: Arc<Mutex<DesktopWidgetsController>>,
) -> DesktopWidgetsCallbacks {
    build_desktop_widgets_callbacks_for_monitor(None, bridge, controller)
}

impl DesktopWidgetsController {
    /// Stops the background worker and publishes hidden zero-hit targets on all mounted monitors.
    pub fn shutdown(&mut self) {
        super::smart_stack::clear_builtin_preview_cache();
        if let Some(handle) = self.runtime_handle.take() {
            handle.shutdown();
        }
        self.surface_wake
            .publish_target(shell_compositor::DesktopWidgetsSurfaceTarget {
                visible: false,
                rect_px: self.work_area_window_rect_px(),
                hit_rects_dip: Vec::new(),
                reduce_transparency: self.reduce_transparency,
                force_zorder_check: false,
            });
        for sec in self.secondary_surfaces.values() {
            let w = (sec.work_area_dip[2] * sec.dpi_scale).round().max(1.0) as i32;
            let h = (sec.work_area_dip[3] * sec.dpi_scale).round().max(1.0) as i32;
            sec.surface_wake
                .publish_target(shell_compositor::DesktopWidgetsSurfaceTarget {
                    visible: false,
                    rect_px: shell_compositor::RectPx::new(
                        sec.work_area_origin_px.0,
                        sec.work_area_origin_px.1,
                        sec.work_area_origin_px.0 + w,
                        sec.work_area_origin_px.1 + h,
                    ),
                    hit_rects_dip: Vec::new(),
                    reduce_transparency: self.reduce_transparency,
                    force_zorder_check: false,
                });
        }
    }

    /// Evaluates initial built-in cards & Accessory items on an 8 MiB stack for `--desktop`.
    pub fn seed_virtual_desktop(
        &mut self,
        dev_mode: bool,
        handle: AppHandle<DesktopWidgetsState>,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let locale = bridge.locale();
        let (cards, accessories) = std::thread::Builder::new()
            .name("widget-virtual-desktop-seed".to_string())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                (
                    super::scenes::build_scene_cards_on_worker(dev_mode, locale),
                    super::scenes::build_scene_accessory_items_on_worker(locale),
                )
            })
            .ok()
            .and_then(|jh| jh.join().ok())
            .unwrap_or_default();
        self.virtual_desktop_mode = true;
        self.occlusion_park.clear_all();
        self.locale = locale;
        self.desktop_focused = true;
        self.cards = cards;
        self.accessory_items = accessories;
        self.set_app_handle(handle);
        self.sync_runtime_summary(bridge);
        bridge.seed_virtual_desktop_notifications();
    }
}

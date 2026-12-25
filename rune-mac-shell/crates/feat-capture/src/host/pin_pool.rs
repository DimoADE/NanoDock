//! Floating borderless topmost pinned screenshot window pool (`PinWindowPool`, RustPin-enhanced).
//!
//! Supports non-destructive re-annotation, rotate 90° CW/CCW, flip H/V, fold/unfold thumbnail,
//! click-through (`WS_EX_TRANSPARENT`), hide/show all pins, closed-pin recovery archive stack,
//! blue-glow vs soft-gray shadow preference, and multi-engine OCR directly on pins.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nano_config::NanoShotPreferences;
use rune::{App, AppHandle, AppSpec, WindowHandle, WindowOptions, WindowSpec};
use shell_capture::{
    AnnotationItem, PinArchiveStack, RgbaBuffer, composite_annotations, copy_image_to_clipboard,
    copy_text_to_clipboard, flip_rgba_horizontal, flip_rgba_vertical, recognize_with_config,
    rotate_rgba_ccw, rotate_rgba_cw, save_image_to_file,
};
use shell_compositor::{
    configure_spotlight_window, notify_window_geometry_sync, position_window_px,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetWindowPos, ShowWindow,
};

use crate::ui::{ShotFloatCallback, ShotPinCallbacks, ShotPinState, ShotSimpleCallback};

use super::bridge::CaptureHostBridge;
use super::capture_bridge::{
    ShotImageWithItemsCallback, export_options_from_prefs, multi_ocr_config_from_prefs,
    rgba_buffer_into_pixels,
};
use super::pin_interaction::{
    PIN_FOLDED_DIP, PIN_MIN_DIP_H, PIN_MIN_DIP_W, PIN_OPACITY_MAX, PIN_OPACITY_MIN, PIN_ZOOM_MAX,
    PIN_ZOOM_MIN, current_hwnd_origin, pin_host_view, set_hwnd_click_through,
};
use super::window_util::extract_win32_hwnd;

static NEXT_PIN_ID: AtomicU64 = AtomicU64::new(1);

/// Host callbacks supplied by `NanoShotController` to coordinate pin reflow and completion toasts.
#[derive(Clone)]
pub(crate) struct PinPoolHostHooks {
    pub(crate) on_reannotate: ShotImageWithItemsCallback,
    pub(crate) on_export_done: Arc<dyn Fn(RgbaBuffer, bool, Option<PathBuf>) + Send + Sync>,
    pub(crate) read_prefs: Arc<dyn Fn() -> NanoShotPreferences + Send + Sync>,
}

/// Parameters required to spawn a new floating pinned screenshot window.
pub(crate) struct PinCreateRequest {
    pub(crate) base_image: RgbaBuffer,
    pub(crate) annotations: Vec<AnnotationItem>,
    pub(crate) history_id: Option<String>,
    pub(crate) origin_px: (i32, i32),
    pub(crate) dpi_scale: f32,
}

struct PinWindowEntry {
    hwnd: isize,
    window_handle: Option<WindowHandle>,
    app_handle: AppHandle<ShotPinState>,
    base_image: RgbaBuffer,
    annotations: Vec<AnnotationItem>,
    history_id: Option<String>,
    origin_px: (i32, i32),
    base_size_dip: (f32, f32),
    dpi_scale: f32,
    zoom_percent: u32,
    opacity_percent: u32,
    folded: bool,
    click_through: bool,
}

/// Manages all currently open borderless topmost pinned screenshot windows + closed pin archive.
pub(crate) struct PinWindowPool {
    bridge: Arc<dyn CaptureHostBridge>,
    hooks: PinPoolHostHooks,
    entries: Mutex<HashMap<u64, PinWindowEntry>>,
    archive: Mutex<PinArchiveStack>,
    all_hidden: AtomicBool,
}

impl PinWindowPool {
    pub(crate) fn new(bridge: Arc<dyn CaptureHostBridge>, hooks: PinPoolHostHooks) -> Arc<Self> {
        Arc::new(Self {
            bridge,
            hooks,
            entries: Mutex::new(HashMap::new()),
            archive: Mutex::new(PinArchiveStack::default()),
            all_hidden: AtomicBool::new(false),
        })
    }

    /// Creates and presents a new topmost borderless pin window on the Rune STA UI thread.
    pub(crate) fn spawn_pin_on_ui_thread(self: &Arc<Self>, req: PinCreateRequest) -> Option<u64> {
        if req.base_image.is_empty() {
            return None;
        }
        let pin_id = NEXT_PIN_ID.fetch_add(1, Ordering::Relaxed);
        let prefs = (self.hooks.read_prefs)();
        let scale = req.dpi_scale.clamp(0.5, 4.0);
        let base_w_dip = ((req.base_image.width as f32) / scale).max(PIN_MIN_DIP_W);
        let base_h_dip = ((req.base_image.height as f32) / scale).max(PIN_MIN_DIP_H);
        let init_size_px = (
            (base_w_dip * scale).round().max(1.0) as u32,
            (base_h_dip * scale).round().max(1.0) as u32,
        );
        let opacity = prefs
            .pin_default_opacity
            .clamp(PIN_OPACITY_MIN, PIN_OPACITY_MAX);
        let (app_handle, win_spec) = self.build_pin_window_spec(
            pin_id,
            &req,
            (base_w_dip, base_h_dip),
            init_size_px,
            opacity,
            prefs.pin_keep_shadow,
            prefs.pin_glow_style == 0,
        );

        let entry = PinWindowEntry {
            hwnd: 0,
            window_handle: None,
            app_handle,
            base_image: req.base_image,
            annotations: req.annotations,
            history_id: req.history_id,
            origin_px: req.origin_px,
            base_size_dip: (base_w_dip, base_h_dip),
            dpi_scale: scale,
            zoom_percent: 100,
            opacity_percent: opacity,
            folded: false,
            click_through: false,
        };
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(pin_id, entry);

        let wh = rune::open_window(win_spec);
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.get_mut(&pin_id) {
            slot.window_handle = Some(wh);
        } else {
            drop(guard);
            wh.close();
        }
        Some(pin_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_pin_window_spec(
        self: &Arc<Self>,
        pin_id: u64,
        req: &PinCreateRequest,
        size_dip: (f32, f32),
        size_px: (u32, u32),
        opacity: u32,
        keep_shadow: bool,
        glow_shadow: bool,
    ) -> (AppHandle<ShotPinState>, WindowSpec<ShotPinState>) {
        let vis = self.bridge.appearance();
        let composited = composite_annotations(&req.base_image, &req.annotations);
        let initial_state = ShotPinState {
            image_pixels: rgba_buffer_into_pixels(composited),
            width_dip: size_dip.0,
            height_dip: size_dip.1,
            zoom_percent: 100,
            opacity_percent: opacity,
            keep_shadow,
            glow_shadow,
            folded: false,
            click_through: false,
            hovered: false,
            bar_hovered: false,
            hud_text: None,
            menu_open: false,
            menu_pos_dip: (16.0, 16.0),
            theme_dark: vis.dark,
            reduce_transparency: vis.reduce_transparency,
            locale: vis.locale,
            callbacks: self.build_callbacks(pin_id),
        };
        let app_spec = AppSpec::new(
            "NanoShot Pin",
            size_dip,
            ShotPinState::default,
            pin_host_view,
        );
        let app = self
            .bridge
            .attach_pin_compositor(App::new(app_spec).frame_latency(1).init(move || initial_state));
        let app_handle = app.handle();

        let origin_px = req.origin_px;
        let weak_pool = Arc::downgrade(self);
        let opts = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .always_on_top(true)
            .visible(true)
            .resizable(false)
            .position(origin_px)
            .physical_size(size_px)
            .min_size((0.0, 0.0))
            .windows(|w| {
                w.tool_window(true)
                    .no_activate(false)
                    .composition_topmost(true)
            });

        let win_spec = WindowSpec::from_app(format!("nanoshot_pin_{pin_id}"), app)
            .options(opts)
            .on_created(move |wh| {
                if let Some(pool) = weak_pool.upgrade()
                    && let Some(hwnd) = extract_win32_hwnd(&wh)
                {
                    pool.attach_created_hwnd(pin_id, hwnd, origin_px, size_px);
                }
            });
        (app_handle, win_spec)
    }

    fn attach_created_hwnd(
        &self,
        pin_id: u64,
        hwnd: isize,
        origin_px: (i32, i32),
        size_px: (u32, u32),
    ) {
        self.bridge.register_own_hwnd(hwnd);
        if let Err(err) = configure_spotlight_window(hwnd) {
            shell_win32::log_warn(format!("[nanoshot] pin configure_spotlight_window: {err}"));
        }
        let _ = position_window_px(
            hwnd,
            origin_px.0,
            origin_px.1,
            size_px.0 as i32,
            size_px.1 as i32,
        );
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd as *mut _),
                None,
                origin_px.0,
                origin_px.1,
                size_px.0 as i32,
                size_px.1 as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
        }
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.get_mut(&pin_id) {
            slot.hwnd = hwnd;
        }
    }

    fn build_callbacks(self: &Arc<Self>, pin_id: u64) -> ShotPinCallbacks {
        let cb = |f: fn(&PinWindowPool, u64)| {
            let w = Arc::downgrade(self);
            Some(Arc::new(move || {
                if let Some(p) = w.upgrade() {
                    f(&p, pin_id);
                }
            }) as ShotSimpleCallback)
        };
        let fcb = |f: fn(&PinWindowPool, u64, u32)| {
            let w = Arc::downgrade(self);
            Some(Arc::new(move |val: f32| {
                if let Some(p) = w.upgrade() {
                    f(&p, pin_id, val.round() as u32);
                }
            }) as ShotFloatCallback)
        };
        ShotPinCallbacks {
            on_copy: cb(Self::copy_pin_to_clipboard),
            on_save: cb(Self::save_pin_to_file),
            on_ocr: cb(Self::run_pin_ocr),
            on_reannotate: cb(Self::handle_pin_double_or_edit),
            on_rotate_cw: cb(|p, id| p.transform_pin_image(id, rotate_rgba_cw, "90°")),
            on_rotate_ccw: cb(|p, id| p.transform_pin_image(id, rotate_rgba_ccw, "-90°")),
            on_flip_h: cb(|p, id| p.transform_pin_image(id, flip_rgba_horizontal, "⇄")),
            on_flip_v: cb(|p, id| p.transform_pin_image(id, flip_rgba_vertical, "⇅")),
            on_toggle_fold: cb(Self::toggle_pin_fold),
            on_toggle_click_through: cb(Self::toggle_pin_click_through),
            on_reset_zoom: cb(|p, id| p.set_pin_zoom(id, 100)),
            on_adjust_opacity: fcb(Self::set_pin_opacity),
            on_adjust_zoom: fcb(Self::set_pin_zoom),
            on_close: cb(Self::close_pin),
        }
    }

    fn handle_pin_double_or_edit(&self, pin_id: u64) {
        let action = (self.hooks.read_prefs)().pin_double_click_action;
        match action {
            1 => self.close_pin(pin_id),
            2 => self.copy_pin_to_clipboard(pin_id),
            _ => self.reannotate_pin(pin_id),
        }
    }

    fn transform_pin_image(
        &self,
        pin_id: u64,
        op: fn(&RgbaBuffer) -> RgbaBuffer,
        hud_badge: &'static str,
    ) {
        let update = {
            let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&pin_id) else {
                return;
            };
            let baked = composite_annotations(&entry.base_image, &entry.annotations);
            let transformed = op(&baked);
            if transformed.is_empty() {
                return;
            }
            entry.base_image = transformed.clone();
            entry.annotations.clear();
            let base_w = ((transformed.width as f32) / entry.dpi_scale).max(PIN_MIN_DIP_W);
            let base_h = ((transformed.height as f32) / entry.dpi_scale).max(PIN_MIN_DIP_H);
            entry.base_size_dip = (base_w, base_h);
            let (w_dip, h_dip) = if entry.folded {
                (PIN_FOLDED_DIP, PIN_FOLDED_DIP)
            } else {
                let factor = entry.zoom_percent as f32 / 100.0;
                (
                    (base_w * factor).max(PIN_MIN_DIP_W),
                    (base_h * factor).max(PIN_MIN_DIP_H),
                )
            };
            let w_px = (w_dip * entry.dpi_scale).round().max(1.0) as i32;
            let h_px = (h_dip * entry.dpi_scale).round().max(1.0) as i32;
            let origin = current_hwnd_origin(entry.hwnd).unwrap_or(entry.origin_px);
            entry.origin_px = origin;
            (
                entry.hwnd,
                origin,
                w_px,
                h_px,
                w_dip,
                h_dip,
                rgba_buffer_into_pixels(transformed),
                entry.app_handle.clone(),
            )
        };
        let (hwnd, origin, w_px, h_px, w_dip, h_dip, pixels, handle) = update;
        if hwnd != 0 {
            let _ = position_window_px(hwnd, origin.0, origin.1, w_px, h_px);
            let _ = notify_window_geometry_sync(hwnd, w_px, h_px, None);
        }
        handle.update(move |st, _| {
            st.image_pixels = pixels;
            st.width_dip = w_dip;
            st.height_dip = h_dip;
            st.hud_text = Some(hud_badge.to_owned());
        });
    }

    fn toggle_pin_fold(&self, pin_id: u64) {
        let update = {
            let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&pin_id) else {
                return;
            };
            entry.folded = !entry.folded;
            let (w_dip, h_dip) = if entry.folded {
                (PIN_FOLDED_DIP, PIN_FOLDED_DIP)
            } else {
                let factor = entry.zoom_percent as f32 / 100.0;
                (
                    (entry.base_size_dip.0 * factor).max(PIN_MIN_DIP_W),
                    (entry.base_size_dip.1 * factor).max(PIN_MIN_DIP_H),
                )
            };
            let w_px = (w_dip * entry.dpi_scale).round().max(1.0) as i32;
            let h_px = (h_dip * entry.dpi_scale).round().max(1.0) as i32;
            let origin = current_hwnd_origin(entry.hwnd).unwrap_or(entry.origin_px);
            entry.origin_px = origin;
            (
                entry.hwnd,
                origin,
                w_px,
                h_px,
                w_dip,
                h_dip,
                entry.folded,
                entry.app_handle.clone(),
            )
        };
        let (hwnd, origin, w_px, h_px, w_dip, h_dip, folded, handle) = update;
        if hwnd != 0 {
            let _ = position_window_px(hwnd, origin.0, origin.1, w_px, h_px);
            let _ = notify_window_geometry_sync(hwnd, w_px, h_px, None);
        }
        handle.update(move |st, _| {
            st.folded = folded;
            st.width_dip = w_dip;
            st.height_dip = h_dip;
            st.hud_text = None;
        });
    }

    fn toggle_pin_click_through(&self, pin_id: u64) {
        let update = {
            let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&pin_id) else {
                return;
            };
            entry.click_through = !entry.click_through;
            (entry.hwnd, entry.click_through, entry.app_handle.clone())
        };
        let (hwnd, enabled, handle) = update;
        set_hwnd_click_through(hwnd, enabled);
        handle.update(move |st, _| {
            st.click_through = enabled;
        });
    }

    /// Toggles visibility of all active pins (hide/show all).
    pub(crate) fn toggle_all_visibility(&self) -> bool {
        let next_hidden = !self.all_hidden.load(Ordering::Acquire);
        self.all_hidden.store(next_hidden, Ordering::Release);
        let hwnds: Vec<isize> = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|e| e.hwnd)
            .filter(|&h| h != 0)
            .collect();
        let cmd = if next_hidden {
            SW_HIDE
        } else {
            SW_SHOWNOACTIVATE
        };
        for hwnd in hwnds {
            unsafe {
                let _ = ShowWindow(HWND(hwnd as *mut _), cmd);
            }
        }
        next_hidden
    }

    /// Restores the most recently closed pin from the compressed PNG archive stack.
    pub(crate) fn restore_last_closed_on_ui_thread(self: &Arc<Self>) -> bool {
        let restored = self
            .archive
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop();
        let Some(payload) = restored else {
            return false;
        };
        self.spawn_pin_on_ui_thread(PinCreateRequest {
            base_image: payload.image,
            annotations: payload.annotations,
            history_id: payload.history_id,
            origin_px: payload.origin_px,
            dpi_scale: payload.dpi_scale,
        })
        .is_some()
    }

    fn snapshot_composited(&self, pin_id: u64) -> Option<(RgbaBuffer, AppHandle<ShotPinState>)> {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.get(&pin_id)?;
        let img = composite_annotations(&entry.base_image, &entry.annotations);
        Some((img, entry.app_handle.clone()))
    }

    fn copy_pin_to_clipboard(&self, pin_id: u64) {
        let Some((img, handle)) = self.snapshot_composited(pin_id) else {
            return;
        };
        let on_done = Arc::clone(&self.hooks.on_export_done);
        let zh = self.bridge.appearance().locale.is_chinese();
        self.bridge.submit_background(Box::new(move || {
            let msg = match copy_image_to_clipboard(&img) {
                Ok(()) => {
                    on_done(img, true, None);
                    if zh { "已复制" } else { "Copied" }
                }
                Err(_) => {
                    if zh { "复制失败" } else { "Copy Failed" }
                }
            };
            handle.update(move |st, _| {
                st.hud_text = Some(msg.to_owned());
            });
        }));
    }

    fn save_pin_to_file(&self, pin_id: u64) {
        let Some((img, handle)) = self.snapshot_composited(pin_id) else {
            return;
        };
        let prefs = (self.hooks.read_prefs)();
        let opts = export_options_from_prefs(&prefs);
        let on_done = Arc::clone(&self.hooks.on_export_done);
        let zh = self.bridge.appearance().locale.is_chinese();
        self.bridge.submit_background(Box::new(move || {
            let msg = match save_image_to_file(&img, &opts) {
                Ok(path) => {
                    on_done(img, false, Some(path));
                    if zh { "已保存" } else { "Saved" }
                }
                Err(_) => {
                    if zh { "保存失败" } else { "Save Failed" }
                }
            };
            handle.update(move |st, _| {
                st.hud_text = Some(msg.to_owned());
            });
        }));
    }

    fn run_pin_ocr(&self, pin_id: u64) {
        let Some((img, handle)) = self.snapshot_composited(pin_id) else {
            return;
        };
        let prefs = (self.hooks.read_prefs)();
        let ocr_cfg = multi_ocr_config_from_prefs(&prefs);
        let zh = self.bridge.appearance().locale.is_chinese();
        handle.update(move |st, _| {
            st.hud_text = Some(if zh { "正在识别..." } else { "Recognizing..." }.to_owned());
        });
        self.bridge.submit_background(Box::new(move || {
            let hud = match recognize_with_config(&img, &ocr_cfg) {
                Ok((res, _provider)) if !res.full_text.trim().is_empty() => {
                    let _ = copy_text_to_clipboard(&res.full_text);
                    let chars = res.full_text.chars().count();
                    if zh {
                        format!("OCR 已复制 ({chars} 字)")
                    } else {
                        format!("OCR Copied ({chars} chars)")
                    }
                }
                Ok(_) => if zh { "未识别到文字" } else { "No Text Found" }.to_owned(),
                Err(shell_capture::OcrError::NoLanguageAvailable) => {
                    if zh { "缺少 OCR 语言包" } else { "Missing OCR Pack" }.to_owned()
                }
                Err(_) => if zh { "OCR 识别失败" } else { "OCR Failed" }.to_owned(),
            };
            handle.update(move |st, _| {
                st.hud_text = Some(hud);
            });
        }));
    }

    fn reannotate_pin(&self, pin_id: u64) {
        let removed = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&pin_id);
        let Some(entry) = removed else {
            return;
        };
        close_pin_entry_unlocked(
            self.bridge.as_ref(),
            entry.hwnd,
            entry.window_handle,
            &entry.app_handle,
        );
        (self.hooks.on_reannotate)(entry.base_image, entry.annotations, entry.history_id, None);
    }

    fn set_pin_zoom(&self, pin_id: u64, requested_zoom: u32) {
        let zoom = requested_zoom.clamp(PIN_ZOOM_MIN, PIN_ZOOM_MAX);
        let update = {
            let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&pin_id) else {
                return;
            };
            entry.zoom_percent = zoom;
            entry.folded = false;
            let factor = zoom as f32 / 100.0;
            let next_w_dip = (entry.base_size_dip.0 * factor).max(PIN_MIN_DIP_W);
            let next_h_dip = (entry.base_size_dip.1 * factor).max(PIN_MIN_DIP_H);
            let next_w_px = (next_w_dip * entry.dpi_scale).round().max(1.0) as i32;
            let next_h_px = (next_h_dip * entry.dpi_scale).round().max(1.0) as i32;
            let origin = current_hwnd_origin(entry.hwnd).unwrap_or(entry.origin_px);
            entry.origin_px = origin;
            (
                entry.hwnd,
                origin,
                next_w_px,
                next_h_px,
                next_w_dip,
                next_h_dip,
                entry.app_handle.clone(),
            )
        };
        let (hwnd, origin, w_px, h_px, w_dip, h_dip, app_handle) = update;
        if hwnd != 0 {
            let _ = position_window_px(hwnd, origin.0, origin.1, w_px, h_px);
            let _ = notify_window_geometry_sync(hwnd, w_px, h_px, None);
        }
        app_handle.update(move |st, _| {
            st.folded = false;
            st.width_dip = w_dip;
            st.height_dip = h_dip;
            st.zoom_percent = zoom;
            st.hud_text = Some(format!("{zoom}%"));
        });
    }

    fn set_pin_opacity(&self, pin_id: u64, requested_opacity: u32) {
        let opacity = requested_opacity.clamp(PIN_OPACITY_MIN, PIN_OPACITY_MAX);
        let handle = {
            let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&pin_id) else {
                return;
            };
            entry.opacity_percent = opacity;
            entry.app_handle.clone()
        };
        handle.update(move |st, _| {
            st.opacity_percent = opacity;
            st.hud_text = Some(format!("{opacity}%"));
        });
    }

    /// Closes a single pinned window, archives its composited image for recovery, and frees memory.
    pub(crate) fn close_pin(&self, pin_id: u64) {
        let removed = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&pin_id);
        if let Some(entry) = removed {
            let origin = current_hwnd_origin(entry.hwnd).unwrap_or(entry.origin_px);
            self.archive
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(
                    &entry.base_image,
                    entry.annotations,
                    entry.history_id,
                    origin,
                    entry.dpi_scale,
                );
            close_pin_entry_unlocked(
                self.bridge.as_ref(),
                entry.hwnd,
                entry.window_handle,
                &entry.app_handle,
            );
        }
    }

    /// Closes every active pinned window safely outside the pool lock (used on app shutdown).
    pub(crate) fn close_all(&self) {
        let drained: Vec<PinWindowEntry> = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, v)| v)
            .collect();
        for entry in drained {
            close_pin_entry_unlocked(
                self.bridge.as_ref(),
                entry.hwnd,
                entry.window_handle,
                &entry.app_handle,
            );
        }
    }

    /// Updates theme/shadow preferences on all live pin windows.
    pub(crate) fn sync_preferences(&self, prefs: &NanoShotPreferences) {
        let keep_shadow = prefs.pin_keep_shadow;
        let glow_shadow = prefs.pin_glow_style == 0;
        let vis = self.bridge.appearance();
        let handles: Vec<AppHandle<ShotPinState>> = self
            .entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|e| e.app_handle.clone())
            .collect();
        for handle in handles {
            handle.update(move |st, _| {
                st.keep_shadow = keep_shadow;
                st.glow_shadow = glow_shadow;
                st.theme_dark = vis.dark;
                st.reduce_transparency = vis.reduce_transparency;
                st.locale = vis.locale;
            });
        }
    }
}

fn close_pin_entry_unlocked(
    bridge: &dyn CaptureHostBridge,
    hwnd: isize,
    window_handle: Option<WindowHandle>,
    app_handle: &AppHandle<ShotPinState>,
) {
    app_handle.update(|st, _| {
        st.image_pixels = None;
    });
    if let Some(wh) = window_handle {
        wh.close();
    }
    if hwnd != 0 {
        bridge.unregister_own_hwnd(hwnd);
    }
}

//! Per-monitor fullscreen Rune overlay host (`OverlaySessionHost`) for NanoShot capture &
//! annotation sessions (RustPin-enhanced with background UIA element snapping, scroll stitch,
//! and region recording handoffs).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rune::{App, AppSpec, Cx, El, WindowHandle, WindowOptions, WindowSpec};
use shell_capture::{
    AnnotationItem, CapturedMonitor, RgbaBuffer, SelectionRect, SnapWindowEntry, VirtualCanvas,
    collect_window_uia_elements,
};
use shell_compositor::{
    RectPx, configure_spotlight_window, position_window_px, set_shell_overlay_fullscreen_hidden,
    show_spotlight_window,
};
use shell_ui::UiLocale;
use shell_ui::shot::{ShotOverlayState, ShotPhase, ShotToolKind, shot_overlay_view};
use shell_win32::{NanoShotPreferences, VisibleWindowRect, get_cursor_pos_px};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetWindowPos,
};

use crate::app::bootstrap::extract_win32_hwnd;
use crate::app::event_loop::set_internal_shot_active;
use crate::os_services::thread_pool::submit_mta;
use crate::state::ShellRuntime;

use super::annotation_draft::SelectedStyleChange;
use super::capture_bridge::{
    AnnotationLayerSurface, LoupeGridSurface, ShotExportPayload, ShotPinSelectionCallback,
};
use super::ocr_worker::OcrWorker;
use super::overlay_sync::{
    ActiveOverlaySession, MonitorOverlaySlot, build_initial_overlay_state,
    load_recent_color_history, restore_hidden_shell_hwnds, sync_all_monitors_ui,
};
use super::session_state::{ShotSessionState, StepBackAction};

static OVERLAY_WINDOW_GEN: AtomicU64 = AtomicU64::new(1);

/// Host callbacks bridging overlay completion and mode-switch actions back to `NanoShotController`.
#[derive(Clone)]
pub(crate) struct OverlayHostHooks {
    pub(crate) on_pin_selection: ShotPinSelectionCallback,
    pub(crate) on_export_done: Arc<dyn Fn(RgbaBuffer, bool, Option<PathBuf>) + Send + Sync>,
    pub(crate) on_history_changed: Arc<dyn Fn() + Send + Sync>,
    pub(crate) on_open_history: Arc<dyn Fn() + Send + Sync>,
    pub(crate) on_remember_selection: Arc<dyn Fn(SelectionRect) + Send + Sync>,
    pub(crate) on_start_scroll_stitch: Arc<dyn Fn(SelectionRect) + Send + Sync>,
    pub(crate) on_start_recording: Arc<dyn Fn(SelectionRect) + Send + Sync>,
}

/// Complete launch parameters for opening a multi-monitor NanoShot overlay session.
pub(crate) struct OverlaySessionLaunch {
    pub(crate) canvas: VirtualCanvas,
    pub(crate) window_rects: Vec<VisibleWindowRect>,
    pub(crate) prefs: NanoShotPreferences,
    pub(crate) initial_selection: Option<SelectionRect>,
    pub(crate) last_remembered_selection: Option<SelectionRect>,
    pub(crate) initial_annotations: Vec<AnnotationItem>,
    pub(crate) history_id: Option<String>,
    pub(crate) source_app: Option<String>,
    pub(crate) reedit_mode: bool,
    pub(crate) hidden_shell_hwnds: Vec<isize>,
}

/// Manages one active multi-monitor NanoShot overlay session.
pub(crate) struct OverlaySessionHost {
    pub(super) runtime: Arc<ShellRuntime>,
    pub(super) hooks: OverlayHostHooks,
    pub(super) ocr: OcrWorker,
    pub(super) active: Mutex<Option<ActiveOverlaySession>>,
}

impl OverlaySessionHost {
    pub(crate) fn new(runtime: Arc<ShellRuntime>, hooks: OverlayHostHooks) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            hooks,
            ocr: OcrWorker::new(),
            active: Mutex::new(None),
        })
    }

    /// Temporarily hides visible shell overlays prior to frame capture when configured.
    pub(crate) fn hide_shell_overlays_for_capture(&self) -> Vec<isize> {
        let mut hidden = Vec::new();
        let mut candidates: Vec<isize> = self
            .runtime
            .all_menubar_hwnds_with_monitors()
            .into_iter()
            .map(|(_, hwnd)| hwnd)
            .collect();
        candidates.push(self.runtime.dock_hwnd());
        candidates.extend(
            self.runtime
                .all_home_indicator_hwnds_with_monitors()
                .into_iter()
                .map(|(_, hwnd)| hwnd),
        );
        candidates.extend(self.runtime.all_island_hwnds());
        for hwnd in candidates {
            if hwnd != 0
                && !hidden.contains(&hwnd)
                && unsafe { IsWindowVisible(HWND(hwnd as *mut _)).as_bool() }
            {
                let _ = set_shell_overlay_fullscreen_hidden(hwnd, true, None, None);
                hidden.push(hwnd);
            }
        }
        hidden
    }

    /// Opens one native-DPI fullscreen Rune overlay window per monitor on the Rune STA UI thread.
    pub(crate) fn open_session_on_ui_thread(self: &Arc<Self>, launch: OverlaySessionLaunch) {
        self.end_session();
        if launch.canvas.monitors.is_empty() {
            restore_hidden_shell_hwnds(&launch.hidden_shell_hwnds);
            set_internal_shot_active(false);
            self.runtime.notify_autohide_poller();
            return;
        }

        set_internal_shot_active(true);
        self.runtime.notify_autohide_poller();

        let blur_percent = self
            .runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .effective_dock_blur();
        let visual = (
            self.runtime.effective_dark_theme(),
            self.runtime.effective_reduce_transparency(),
            blur_percent,
            self.runtime.locale(),
        );
        let cursor_px = get_cursor_pos_px();
        let color_history = load_recent_color_history();

        let uia_entries: Arc<Mutex<Vec<SnapWindowEntry>>> = Arc::new(Mutex::new(Vec::new()));
        let uia_cancel = Arc::new(AtomicBool::new(false));
        if launch.prefs.auto_snap_windows
            && launch.prefs.smart_ui_element_snap
            && !launch.reedit_mode
            && !launch.window_rects.is_empty()
        {
            spawn_uia_background_collector(
                &launch.window_rects,
                Arc::clone(&uia_entries),
                Arc::clone(&uia_cancel),
            );
        }

        let session_state = ShotSessionState::new(
            launch.canvas,
            launch.window_rects,
            uia_entries,
            launch.prefs,
            launch.initial_selection,
            launch.last_remembered_selection,
            launch.initial_annotations,
            launch.history_id,
            launch.source_app,
            launch.reedit_mode,
        );

        let mut slots = Vec::with_capacity(session_state.canvas.monitors.len());
        let mut specs_to_open = Vec::with_capacity(session_state.canvas.monitors.len());
        let focus_idx = cursor_px
            .and_then(|(cx, cy)| {
                session_state
                    .canvas
                    .monitors
                    .iter()
                    .position(|mon| mon.rect().contains_point(cx, cy))
            })
            .unwrap_or(0);

        for (idx, mon) in session_state.canvas.monitors.iter().enumerate() {
            let (slot, win_spec) = self.build_monitor_slot(
                idx,
                mon,
                &session_state,
                visual,
                color_history.clone(),
                idx == focus_idx,
            );
            slots.push(slot);
            specs_to_open.push((idx, win_spec));
        }

        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveOverlaySession {
            slots,
            state: session_state,
            hidden_shell_hwnds: launch.hidden_shell_hwnds,
            uia_cancel,
        });

        self.mount_opened_windows(specs_to_open, focus_idx);
    }

    fn mount_opened_windows(
        &self,
        specs_to_open: Vec<(usize, WindowSpec<ShotOverlayState>)>,
        focus_idx: usize,
    ) {
        let mut opened: Vec<(usize, WindowHandle)> = Vec::with_capacity(specs_to_open.len());
        for (idx, spec) in specs_to_open {
            opened.push((idx, rune::open_window(spec)));
        }
        let mut focus_wh = None;
        let mut stale_to_close = Vec::new();
        {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = guard.as_mut() {
                for (idx, wh) in opened {
                    if idx == focus_idx {
                        focus_wh = Some(wh.clone());
                    }
                    if let Some(slot) = sess.slots.get_mut(idx) {
                        slot.window_handle = Some(wh);
                    } else {
                        stale_to_close.push(wh);
                    }
                }
            } else {
                stale_to_close.extend(opened.into_iter().map(|(_, wh)| wh));
            }
        }
        for wh in stale_to_close {
            wh.close();
        }
        if let Some(wh) = focus_wh {
            wh.focus();
        }
    }

    fn build_monitor_slot(
        self: &Arc<Self>,
        idx: usize,
        mon: &CapturedMonitor,
        session_state: &ShotSessionState,
        visual: (bool, bool, u32, UiLocale),
        color_history: Vec<String>,
        is_focus_monitor: bool,
    ) -> (MonitorOverlaySlot, WindowSpec<ShotOverlayState>) {
        let scale = mon.scale.clamp(0.5, 4.0);
        let vw = (mon.width as f32 / scale).max(1.0);
        let vh = (mon.height as f32 / scale).max(1.0);
        let mut ann_surface = AnnotationLayerSurface::default();
        let init_state = build_initial_overlay_state(
            mon,
            session_state,
            &mut ann_surface,
            visual,
            color_history,
            self.build_monitor_callbacks(idx),
        );

        let app_spec = AppSpec::new(
            "NanoShot Overlay",
            (vw, vh),
            ShotOverlayState::default,
            overlay_host_view,
        );
        let app = App::new(app_spec)
            .compositor(macos_optical::OpticalCompositor::new())
            .frame_latency(1)
            .init(move || init_state);
        let app_handle = app.handle();

        let origin_px = (mon.origin_x, mon.origin_y);
        let size_px = (mon.width.max(1), mon.height.max(1));
        let weak_host = Arc::downgrade(self);
        let gen_id = OVERLAY_WINDOW_GEN.fetch_add(1, Ordering::Relaxed);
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

        let app_handle_for_focus = app_handle.clone();
        let win_spec = WindowSpec::from_app(format!("nanoshot_ov_{gen_id}_{idx}"), app)
            .options(opts)
            .on_created(move |wh| {
                if let Some(host) = weak_host.upgrade()
                    && let Some(hwnd) = extract_win32_hwnd(&wh)
                {
                    host.attach_monitor_hwnd(
                        idx,
                        hwnd,
                        origin_px,
                        size_px,
                        scale,
                        is_focus_monitor,
                    );
                    if is_focus_monitor {
                        wh.focus();
                        app_handle_for_focus.update(|_st, tx| {
                            tx.focus("shot-overlay-root", false);
                        });
                    }
                }
            });

        let slot = MonitorOverlaySlot {
            hmonitor: mon.hmonitor,
            dpi_scale: scale,
            hwnd: 0,
            window_handle: None,
            app_handle,
            annotation_surface: ann_surface,
            loupe_surface: LoupeGridSurface::default(),
            loupe_visible: false,
        };
        (slot, win_spec)
    }

    fn attach_monitor_hwnd(
        &self,
        slot_idx: usize,
        hwnd: isize,
        origin_px: (i32, i32),
        size_px: (u32, u32),
        dpi_scale: f32,
        is_focus_monitor: bool,
    ) {
        self.runtime.register_own_hwnd(hwnd);
        let _ = configure_spotlight_window(hwnd);
        if is_focus_monitor {
            let rect_px = RectPx::new(
                origin_px.0,
                origin_px.1,
                origin_px.0 + size_px.0 as i32,
                origin_px.1 + size_px.1 as i32,
            );
            let _ = show_spotlight_window(hwnd, rect_px, 0.0, dpi_scale, None);
        } else {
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
                    0,
                    0,
                    SWP_NOSIZE
                        | SWP_NOZORDER
                        | SWP_NOACTIVATE
                        | SWP_SHOWWINDOW
                        | SWP_NOOWNERZORDER,
                );
            }
        }
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut()
            && let Some(slot) = sess.slots.get_mut(slot_idx)
        {
            slot.hwnd = hwnd;
        }
    }

    /// Terminates the active overlay session, cancels UIA/OCR tasks, closes every window outside
    /// locks, releases all GPU textures, and restores shell Z-order yield.
    pub(crate) fn end_session(&self) {
        self.ocr.cancel_all();
        let taken = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        set_internal_shot_active(false);
        self.runtime.notify_autohide_poller();

        let Some(mut sess) = taken else {
            return;
        };
        sess.uia_cancel.store(true, Ordering::Release);
        restore_hidden_shell_hwnds(&sess.hidden_shell_hwnds);
        for slot in &mut sess.slots {
            slot.annotation_surface.release();
            slot.loupe_surface.release();
            slot.loupe_visible = false;
            slot.app_handle.update(|st, _| {
                st.phase = ShotPhase::Idle;
                st.frozen_pixels = None;
                st.annotation_layer_pixels = None;
                st.loupe.grid_pixels = None;
            });
            if let Some(wh) = slot.window_handle.take() {
                wh.close();
            }
            if slot.hwnd != 0 {
                self.runtime.unregister_own_hwnd(slot.hwnd);
            }
        }
        drop(sess);
        shell_capture::clear_render_caches();
    }

    pub(super) fn handle_pointer_down(&self, mon_idx: usize, x_dip: f32, y_dip: f32) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.on_pointer_down(mon_idx, x_dip, y_dip) {
            sync_all_monitors_ui(sess, true, None);
        }
    }

    pub(super) fn handle_double_click(&self, mon_idx: usize, x_dip: f32, y_dip: f32) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.finish_active_polyline() {
            sync_all_monitors_ui(sess, true, None);
            return;
        }
        if sess.state.on_pointer_down(mon_idx, x_dip, y_dip) {
            sync_all_monitors_ui(sess, true, None);
        }
    }

    pub(super) fn clear_selected_annotation_if_any(&self) -> bool {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return false;
        };
        if sess.state.selected_annotation_id.take().is_some() {
            sync_all_monitors_ui(sess, false, None);
            true
        } else {
            false
        }
    }

    pub(super) fn handle_delete_selected_annotation(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.delete_selected_annotation() {
            sync_all_monitors_ui(sess, true, None);
        }
    }

    pub(super) fn handle_pointer_move(&self, mon_idx: usize, x_dip: f32, y_dip: f32) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        let out = sess.state.on_pointer_move(mon_idx, x_dip, y_dip);
        if out.selection_changed
            || out.annotations_changed
            || out.snap_changed
            || out.loupe_sample.is_some()
        {
            sync_all_monitors_ui(sess, out.annotations_changed, out.loupe_sample);
        }
    }

    pub(super) fn handle_pointer_up(&self) {
        let finish_now = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_mut() else {
                return;
            };
            let out = sess.state.on_pointer_up();
            if out.selection_changed || out.annotations_changed {
                sync_all_monitors_ui(sess, out.annotations_changed, None);
            }
            out.finish_immediately
        };
        if finish_now {
            self.finish_copy();
        }
    }

    pub(super) fn confirm_snap_selection(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.confirm_current_snap_selection() {
            sync_all_monitors_ui(sess, false, None);
        }
    }

    pub(super) fn finish_active_polyline_if_needed(&self) -> bool {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return false;
        };
        if sess.state.finish_active_polyline() {
            sync_all_monitors_ui(sess, true, None);
            true
        } else {
            false
        }
    }

    pub(super) fn handle_step_back(&self) {
        let action = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_mut() else {
                return;
            };
            let act = sess.state.handle_step_back();
            if let StepBackAction::StateUpdated {
                rerender_annotations,
            } = act
            {
                sync_all_monitors_ui(sess, rerender_annotations, None);
            }
            act
        };
        if action == StepBackAction::CloseSession {
            self.end_session();
        }
    }

    pub(super) fn handle_wheel(&self, delta: f32) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        let had_selected = sess.state.selected_annotation_id.is_some();
        if sess.state.on_wheel(delta) {
            sync_all_monitors_ui(sess, had_selected, None);
        }
    }

    pub(super) fn set_active_tool(&self, tool: ShotToolKind) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        let finished_poly = sess.state.active_tool != tool && sess.state.finish_active_polyline();
        sess.state.active_tool = tool;
        if tool != ShotToolKind::Select
            && sess
                .state
                .selected_annotation_tool()
                .is_some_and(|sel_tool| sel_tool != tool)
        {
            sess.state.selected_annotation_id = None;
        }
        if sess.state.phase == ShotPhase::Selecting && sess.state.selection.is_some() {
            sess.state.phase = ShotPhase::Annotating;
        }
        sync_all_monitors_ui(sess, finished_poly, None);
    }

    pub(super) fn update_style_param(&self, f: impl FnOnce(&mut ShotSessionState)) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        f(&mut sess.state);
        sync_all_monitors_ui(sess, false, None);
    }

    pub(super) fn update_annotation_style_param(
        &self,
        change: SelectedStyleChange,
        f: impl FnOnce(&mut ShotSessionState),
    ) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        f(&mut sess.state);
        let rerender = sess.state.apply_style_change_to_selected(change);
        sync_all_monitors_ui(sess, rerender, None);
    }

    pub(super) fn handle_undo(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.doc.undo() {
            sess.state.sync_selected_annotation_valid();
            sync_all_monitors_ui(sess, true, None);
        }
    }

    pub(super) fn handle_redo(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.doc.redo() {
            sess.state.sync_selected_annotation_valid();
            sync_all_monitors_ui(sess, true, None);
        }
    }

    pub(super) fn handle_clear_annotations(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        sess.state.doc.clear();
        sess.state.selected_annotation_id = None;
        sess.state.hovered_annotation_id = None;
        sync_all_monitors_ui(sess, true, None);
    }

    pub(super) fn handle_commit_text(&self, mon_idx: usize, content: &str) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        let scale = sess.slots.get(mon_idx).map_or(1.0, |s| s.dpi_scale);
        let added = sess.state.commit_text(content, scale);
        sync_all_monitors_ui(sess, added, None);
    }

    pub(super) fn nudge_selection(&self, dx: i32, dy: i32) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.nudge_selected_annotation(dx, dy) {
            sync_all_monitors_ui(sess, true, None);
            return;
        }
        if sess.state.nudge_selection(dx, dy) {
            sync_all_monitors_ui(sess, !sess.state.doc.items().is_empty(), None);
        }
    }

    pub(super) fn resize_selection(&self, dw: i32, dh: i32) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.state.resize_selection_by_key(dw, dh) {
            sync_all_monitors_ui(sess, !sess.state.doc.items().is_empty(), None);
        }
    }

    pub(super) fn broadcast_status_hint(&self, hint: String) {
        let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_ref() {
            for slot in &sess.slots {
                let msg = hint.clone();
                slot.app_handle.update(move |st, _| {
                    st.status_hint = Some(msg);
                });
            }
        }
    }

    pub(super) fn take_export_payload(&self) -> Option<ShotExportPayload> {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let sess = guard.as_mut()?;
        let _ = sess.state.finish_active_polyline();
        let (base, items, selection) = sess.state.extract_selected_base_and_items()?;
        let source_app = sess.state.resolve_source_app_for_selection(selection);
        Some(ShotExportPayload {
            base,
            items,
            selection,
            prefs: sess.state.prefs.clone(),
            history_id: sess.state.history_id.clone(),
            source_app,
        })
    }
}

fn spawn_uia_background_collector(
    window_rects: &[VisibleWindowRect],
    sink: Arc<Mutex<Vec<SnapWindowEntry>>>,
    cancel: Arc<AtomicBool>,
) {
    let meta: Vec<(isize, String, SelectionRect)> = window_rects
        .iter()
        .take(12)
        .map(|w| {
            (
                w.hwnd,
                w.title.clone(),
                SelectionRect::new(w.rect.left, w.rect.top, w.rect.right, w.rect.bottom),
            )
        })
        .collect();
    submit_mta(move || {
        let targets: Vec<(isize, SelectionRect)> =
            meta.iter().map(|(hwnd, _, rect)| (*hwnd, *rect)).collect();
        let elem_lists = collect_window_uia_elements(&targets, &cancel);
        if !cancel.load(Ordering::Acquire) {
            let entries: Vec<SnapWindowEntry> = meta
                .into_iter()
                .zip(elem_lists)
                .map(|((hwnd, title, bounds), elements)| SnapWindowEntry {
                    hwnd,
                    title,
                    bounds,
                    elements,
                })
                .collect();
            *sink.lock().unwrap_or_else(|e| e.into_inner()) = entries;
        }
    });
}

fn overlay_host_view(state: &ShotOverlayState, _cx: &mut Cx<ShotOverlayState>) -> El {
    shot_overlay_view(state)
}

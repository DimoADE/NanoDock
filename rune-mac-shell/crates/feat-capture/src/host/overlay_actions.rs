//! Overlay callback wiring, full RustPin hotkey parity, multi-engine OCR & on-demand
//! translation, color copy + history, scroll stitch & recording handoffs, and export pipelines.

use std::sync::{Arc, Weak};

use rune::{AppHandle, Key, KeyEvent};
use shell_capture::{
    ColorHistoryStore, composite_annotations, copy_image_to_clipboard, copy_text_to_clipboard,
    parse_hex_color, run_custom_send_command, save_image_to_file,
};
use shell_win32::get_cursor_pos_px;
use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;

use crate::ui::{ShotCallbacks, ShotOcrState, ShotOverlayState, ShotPhase};

use super::annotation_draft::{SelectedStyleChange, shortcut_char_to_tool};
use super::capture_bridge::{
    RenderCacheCleanupGuard, export_options_from_prefs, multi_ocr_config_from_prefs,
    translator_config_from_prefs,
};
use super::ocr_worker::open_ocr_language_settings;
use super::overlay_host::OverlaySessionHost;
use super::overlay_sync::persist_history;

impl OverlaySessionHost {
    pub(super) fn build_monitor_callbacks(self: &Arc<Self>, mon_idx: usize) -> ShotCallbacks {
        let mut cbs = build_canvas_callbacks(self, mon_idx);
        attach_export_and_history_callbacks(self, &mut cbs);
        cbs
    }

    pub(super) fn handle_key_event(&self, ev: &KeyEvent) {
        let (phase, cur_hex, cur_rgb, show_rgb_primary) = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_ref() else {
                return;
            };
            (
                sess.state.phase,
                sess.state.last_cursor_hex.clone(),
                sess.state.last_cursor_rgb.clone(),
                sess.state.show_rgb_primary,
            )
        };
        if phase == ShotPhase::EditingText {
            return;
        }
        let step = if ev.mods.shift { 10 } else { 1 };
        match &ev.key {
            Key::Escape => {
                if !self.finish_active_polyline_if_needed()
                    && !self.clear_selected_annotation_if_any()
                {
                    self.end_session();
                }
            }
            Key::Delete | Key::Backspace if phase == ShotPhase::Annotating => {
                self.handle_delete_selected_annotation();
            }
            Key::Enter if phase == ShotPhase::Annotating => {
                let _ = self.finish_active_polyline_if_needed();
                self.finish_copy();
            }
            Key::Enter if phase == ShotPhase::Selecting => self.confirm_snap_selection(),
            Key::Tab => self.toggle_snap_mode_with_hint(),
            Key::Left if ev.mods.ctrl => self.resize_selection(-step, 0),
            Key::Right if ev.mods.ctrl => self.resize_selection(step, 0),
            Key::Up if ev.mods.ctrl => self.resize_selection(0, -step),
            Key::Down if ev.mods.ctrl => self.resize_selection(0, step),
            Key::Left => self.nudge_selection(-step, 0),
            Key::Right => self.nudge_selection(step, 0),
            Key::Up => self.nudge_selection(0, -step),
            Key::Down => self.nudge_selection(0, step),
            Key::Function(2) => self.finish_as_pin(),
            Key::Modifier { .. } if ev.mods.shift && !ev.mods.ctrl && !ev.mods.alt => {
                self.update_style_param(|st| st.show_rgb_primary = !st.show_rgb_primary);
            }
            Key::Command('a') => self.select_full_desktop(),
            Key::Command('z') if ev.mods.shift => self.handle_redo(),
            Key::Command('z') => self.handle_undo(),
            Key::Command('y') => self.handle_redo(),
            Key::Command('s') => self.finish_save_only(),
            Key::Command('c') => self.finish_copy(),
            Key::Text(t) if !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt => {
                let Some(ch) = t.chars().next() else {
                    return;
                };
                self.handle_text_hotkey(
                    ch,
                    ev.mods.shift,
                    phase,
                    cur_hex,
                    cur_rgb,
                    show_rgb_primary,
                );
            }
            _ => {}
        }
    }

    fn handle_text_hotkey(
        &self,
        ch: char,
        shift: bool,
        phase: ShotPhase,
        cur_hex: Option<String>,
        cur_rgb: Option<String>,
        show_rgb_primary: bool,
    ) {
        if phase == ShotPhase::Selecting && !shift {
            let delta = match ch.to_ascii_uppercase() {
                'W' => Some((0, -1)),
                'S' => Some((0, 1)),
                'A' => Some((-1, 0)),
                'D' => Some((1, 0)),
                _ => None,
            };
            if let Some((dx, dy)) = delta {
                if let Some((cx, cy)) = get_cursor_pos_px() {
                    let _ = unsafe { SetCursorPos(cx + dx, cy + dy) };
                }
                return;
            }
        }

        match ch.to_ascii_uppercase() {
            'C' => {
                if let Some(hex) = cur_hex {
                    let value = if show_rgb_primary {
                        cur_rgb.unwrap_or_else(|| hex.clone())
                    } else {
                        hex.clone()
                    };
                    self.copy_picked_color(hex, value);
                }
            }
            'F' if shift => {
                self.update_style_param(|st| st.show_rgb_primary = !st.show_rgb_primary);
            }
            'M' => self.toggle_pixel_ruler(),
            'R' => {
                let restored = {
                    let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(sess) = guard.as_mut()
                        && sess.state.restore_last_selection()
                    {
                        super::overlay_sync::sync_all_monitors_ui(sess, false, None);
                        true
                    } else {
                        false
                    }
                };
                if restored && shift {
                    self.finish_copy();
                }
            }
            'L' => self.start_scroll_stitch_from_selection(),
            'G' => self.start_recording_from_selection(),
            'T' | 'O' => self.trigger_ocr(),
            ',' | '.' => {
                self.end_session();
                (self.hooks.on_open_history)();
            }
            _ => {
                if let Some(tool) = shortcut_char_to_tool(ch) {
                    self.set_active_tool(tool);
                }
            }
        }
    }

    pub(super) fn toggle_snap_mode_with_hint(&self) {
        let mode_uia = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_mut() else {
                return;
            };
            let _ = sess.state.toggle_snap_mode();
            let is_uia = sess.state.uia_snap_mode;
            super::overlay_sync::sync_all_monitors_ui(sess, false, None);
            is_uia
        };
        let zh = self.bridge.appearance().locale.is_chinese();
        let msg = match (zh, mode_uia) {
            (true, true) => "吸附模式：UI 控件 + 窗口（滚轮切换层级）",
            (true, false) => "吸附模式：仅窗口外框",
            (false, true) => "Snap Mode: UI Element + Window (Wheel cycles level)",
            (false, false) => "Snap Mode: Window Only",
        };
        self.broadcast_status_hint(msg.to_owned());
    }

    pub(super) fn toggle_pixel_ruler(&self) {
        self.update_style_param(|st| st.ruler_enabled = !st.ruler_enabled);
    }

    pub(super) fn select_full_desktop(&self) {
        let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_mut()
            && sess.state.select_full_virtual_desktop()
        {
            super::overlay_sync::sync_all_monitors_ui(sess, false, None);
        }
    }

    pub(super) fn copy_picked_color(&self, hex: String, copied_value: String) {
        let zh = self.bridge.appearance().locale.is_chinese();
        let hint = if zh {
            format!("已复制色值 {copied_value}")
        } else {
            format!("Copied {copied_value}")
        };
        let hex_for_store = hex.clone();
        let value_for_clip = copied_value;
        self.bridge.submit_background(Box::new(move || {
            let _ = copy_text_to_clipboard(&value_for_clip);
            if let Some((_, rgba)) = parse_hex_color(&hex_for_store) {
                let _ = ColorHistoryStore::default_store().push(rgba);
            }
        }));
        let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = guard.as_ref() {
            for slot in &sess.slots {
                let h = hex.clone();
                let msg = hint.clone();
                slot.app_handle.update(move |st, _| {
                    st.color_history_hex
                        .retain(|x| !x.eq_ignore_ascii_case(&h));
                    st.color_history_hex.insert(0, h);
                    st.color_history_hex.truncate(10);
                    st.status_hint = Some(msg);
                });
            }
        }
    }

    pub(super) fn start_scroll_stitch_from_selection(&self) {
        let sel = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            guard.as_ref().and_then(|s| s.state.selection)
        };
        let Some(rect) = sel else {
            return;
        };
        (self.hooks.on_remember_selection)(rect);
        self.end_session();
        (self.hooks.on_start_scroll_stitch)(rect);
    }

    pub(super) fn start_recording_from_selection(&self) {
        let sel = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            guard.as_ref().and_then(|s| s.state.selection)
        };
        let Some(rect) = sel else {
            return;
        };
        (self.hooks.on_remember_selection)(rect);
        self.end_session();
        (self.hooks.on_start_recording)(rect);
    }

    pub(super) fn trigger_ocr(&self) {
        let payload = {
            let mut guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_mut() else {
                return;
            };
            let Some((base, items, sel)) = sess.state.extract_selected_base_and_items() else {
                return;
            };
            sess.state.phase = ShotPhase::OcrOverlay;
            let scale = sess
                .state
                .canvas
                .monitor_at(sel.left, sel.top)
                .map_or(1.0, |m| m.scale);
            let ocr_cfg = multi_ocr_config_from_prefs(&sess.state.prefs);
            let handles: Vec<AppHandle<ShotOverlayState>> =
                sess.slots.iter().map(|s| s.app_handle.clone()).collect();
            for h in &handles {
                h.update(|st, _| {
                    st.phase = ShotPhase::OcrOverlay;
                    st.ocr = ShotOcrState {
                        loading: true,
                        ..Default::default()
                    };
                });
            }
            (composite_annotations(&base, &items), ocr_cfg, scale, handles)
        };
        let (composited, ocr_cfg, scale, handles) = payload;
        let ocr_ref = self.ocr.clone();
        self.ocr.request_ocr(composited, ocr_cfg, scale, move |res| {
            if ocr_ref.current_generation() != res.generation {
                return;
            }
            for h in handles {
                let cloned = res.clone();
                h.update(move |st, _| {
                    cloned.apply_to_ui(&mut st.ocr);
                });
            }
        });
    }

    pub(super) fn request_ocr_translation(&self) {
        let payload = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_ref() else {
                return;
            };
            let (kind, ai_cfg) = translator_config_from_prefs(&sess.state.prefs);
            let handles: Vec<AppHandle<ShotOverlayState>> =
                sess.slots.iter().map(|s| s.app_handle.clone()).collect();
            let first = handles.first().cloned();
            (kind, ai_cfg, handles, first)
        };
        let (kind, ai_cfg, handles, Some(first)) = payload else {
            return;
        };
        let ocr_ref = self.ocr.clone();
        first.update(move |st, _| {
            let full_text = if st.ocr.text_edit.text.trim().is_empty() {
                st.ocr.full_text.clone()
            } else {
                st.ocr.text_edit.text.clone()
            };
            let lines: Vec<String> = st.ocr.lines.iter().map(|l| l.text.clone()).collect();
            if full_text.trim().is_empty() {
                st.ocr.translating = false;
                return;
            }
            st.ocr.translating = true;
            st.ocr.translation_error = None;
            let ocr_worker = ocr_ref.clone();
            let handles_cb = handles.clone();
            ocr_ref.request_translate(full_text, lines, kind, ai_cfg.clone(), move |tr| {
                if ocr_worker.current_generation() != tr.generation {
                    return;
                }
                for h in handles_cb {
                    let cloned = tr.clone();
                    h.update(move |s, _| {
                        cloned.apply_to_ui(&mut s.ocr);
                    });
                }
            });
        });
    }

    pub(super) fn copy_ocr_text(&self, text: String, translated: bool) {
        let zh = self.bridge.appearance().locale.is_chinese();
        self.bridge.submit_background(Box::new(move || {
            let _ = copy_text_to_clipboard(&text);
        }));
        let msg = match (zh, translated) {
            (true, true) => "已复制译文",
            (true, false) => "已复制识别文字",
            (false, true) => "Translation copied",
            (false, false) => "OCR text copied",
        };
        self.broadcast_status_hint(msg.to_owned());
    }

    pub(super) fn finish_copy(&self) {
        let extracted = self.take_export_payload();
        self.end_session();
        let Some(payload) = extracted else {
            return;
        };
        let (base, items, sel, prefs, history_id, source_app) = (
            payload.base,
            payload.items,
            payload.selection,
            payload.prefs,
            payload.history_id,
            payload.source_app,
        );
        (self.hooks.on_remember_selection)(sel);
        let on_done = Arc::clone(&self.hooks.on_export_done);
        let on_hist = Arc::clone(&self.hooks.on_history_changed);
        self.bridge.submit_background(Box::new(move || {
            let _render_cache_guard = RenderCacheCleanupGuard;
            let composited = composite_annotations(&base, &items);
            let copied = copy_image_to_clipboard(&composited).is_ok();
            persist_history(
                &base,
                &items,
                history_id.as_deref(),
                &source_app,
                prefs.history_limit,
            );
            on_hist();
            let saved_path = if prefs.copy_also_saves {
                let opts = export_options_from_prefs(&prefs);
                save_image_to_file(&composited, &opts).ok()
            } else {
                None
            };
            if let Some(ref p) = saved_path {
                let _ = run_custom_send_command(&prefs.custom_send_command, p);
            }
            on_done(composited, copied, saved_path);
        }));
    }

    pub(super) fn finish_save_only(&self) {
        let extracted = self.take_export_payload();
        self.end_session();
        let Some(payload) = extracted else {
            return;
        };
        let (base, items, sel, prefs, history_id, source_app) = (
            payload.base,
            payload.items,
            payload.selection,
            payload.prefs,
            payload.history_id,
            payload.source_app,
        );
        (self.hooks.on_remember_selection)(sel);
        let on_done = Arc::clone(&self.hooks.on_export_done);
        let on_hist = Arc::clone(&self.hooks.on_history_changed);
        self.bridge.submit_background(Box::new(move || {
            let _render_cache_guard = RenderCacheCleanupGuard;
            let composited = composite_annotations(&base, &items);
            persist_history(
                &base,
                &items,
                history_id.as_deref(),
                &source_app,
                prefs.history_limit,
            );
            on_hist();
            let opts = export_options_from_prefs(&prefs);
            if let Ok(path) = save_image_to_file(&composited, &opts) {
                let _ = run_custom_send_command(&prefs.custom_send_command, &path);
                on_done(composited, false, Some(path));
            }
        }));
    }

    pub(super) fn finish_as_pin(&self) {
        let payload = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sess) = guard.as_ref() else {
                return;
            };
            let Some((base, items, sel)) = sess.state.extract_selected_base_and_items() else {
                return;
            };
            let source_app = sess.state.resolve_source_app_for_selection(sel);
            let scale = sess
                .state
                .canvas
                .monitor_at(sel.left, sel.top)
                .map_or(1.0, |m| m.scale);
            (
                base,
                items,
                sel,
                sess.state.history_id.clone(),
                source_app,
                sess.state.prefs.history_limit,
                scale,
            )
        };
        self.end_session();
        let (base, items, sel, history_id, source_app, history_limit, scale) = payload;
        (self.hooks.on_remember_selection)(sel);
        let base_hist = base.clone();
        let items_hist = items.clone();
        let hist_id_bg = history_id.clone();
        let on_hist = Arc::clone(&self.hooks.on_history_changed);
        self.bridge.submit_background(Box::new(move || {
            persist_history(
                &base_hist,
                &items_hist,
                hist_id_bg.as_deref(),
                &source_app,
                history_limit,
            );
            on_hist();
        }));
        (self.hooks.on_pin_selection)(base, items, history_id, (sel.left, sel.top), scale);
    }
}

fn weak_cb(
    host: &Arc<OverlaySessionHost>,
    f: impl Fn(&Arc<OverlaySessionHost>) + Send + Sync + 'static,
) -> Arc<dyn Fn() + Send + Sync> {
    let weak: Weak<OverlaySessionHost> = Arc::downgrade(host);
    Arc::new(move || {
        if let Some(h) = weak.upgrade() {
            f(&h);
        }
    })
}

fn build_canvas_callbacks(host: &Arc<OverlaySessionHost>, mon_idx: usize) -> ShotCallbacks {
    let w_down = Arc::downgrade(host);
    let w_dbl = Arc::downgrade(host);
    let w_move = Arc::downgrade(host);
    let w_sec = Arc::downgrade(host);
    let w_wheel = Arc::downgrade(host);
    let w_tool = Arc::downgrade(host);
    let w_color = Arc::downgrade(host);
    let w_custom = Arc::downgrade(host);
    let w_stroke = Arc::downgrade(host);
    let w_fill = Arc::downgrade(host);
    let w_radius = Arc::downgrade(host);
    let w_arrow = Arc::downgrade(host);
    let w_line = Arc::downgrade(host);
    let w_marker = Arc::downgrade(host);
    let w_strength = Arc::downgrade(host);
    let w_text = Arc::downgrade(host);
    let w_key = Arc::downgrade(host);

    ShotCallbacks {
        on_pointer_down: Some(Arc::new(move |x, y| {
            if let Some(h) = w_down.upgrade() {
                h.handle_pointer_down(mon_idx, x, y);
            }
        })),
        on_double_click: Some(Arc::new(move |x, y| {
            if let Some(h) = w_dbl.upgrade() {
                h.handle_double_click(mon_idx, x, y);
            }
        })),
        on_pointer_move: Some(Arc::new(move |x, y| {
            if let Some(h) = w_move.upgrade() {
                h.handle_pointer_move(mon_idx, x, y);
            }
        })),
        on_pointer_up: Some({
            let w_up = Arc::downgrade(host);
            Arc::new(move |_x, _y| {
                if let Some(h) = w_up.upgrade() {
                    h.handle_pointer_up();
                }
            })
        }),
        on_secondary_click: Some(Arc::new(move |_x, _y| {
            if let Some(h) = w_sec.upgrade() {
                h.handle_step_back();
            }
        })),
        on_wheel_event: Some(Arc::new(move |delta, _ctrl| {
            if let Some(h) = w_wheel.upgrade() {
                h.handle_wheel(delta);
            }
        })),
        on_select_tool: Some(Arc::new(move |tool| {
            if let Some(h) = w_tool.upgrade() {
                h.set_active_tool(tool);
            }
        })),
        on_select_color: Some(Arc::new(move |idx| {
            if let Some(h) = w_color.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::Color, move |st| {
                    st.color_idx = idx.min(7);
                    st.custom_color_active = false;
                });
            }
        })),
        on_select_custom_color: Some(Arc::new(move |rgba| {
            if let Some(h) = w_custom.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::Color, move |st| {
                    st.custom_color_rgba = rgba;
                    st.custom_color_active = true;
                });
            }
        })),
        on_select_stroke: Some(Arc::new(move |idx| {
            if let Some(h) = w_stroke.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::StrokeWidth, move |st| {
                    st.stroke_width_idx = idx.min(2);
                });
            }
        })),
        on_toggle_fill: Some(Arc::new(move |filled| {
            if let Some(h) = w_fill.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::Filled, move |st| {
                    st.filled = filled;
                });
            }
        })),
        on_set_corner_radius: Some(Arc::new(move |radius| {
            if let Some(h) = w_radius.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::CornerRadius, move |st| {
                    st.corner_radius = radius.max(0.0);
                });
            }
        })),
        on_select_arrow_style: Some(Arc::new(move |idx| {
            if let Some(h) = w_arrow.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::ArrowStyle, move |st| {
                    st.arrow_style_idx = idx.min(6);
                });
            }
        })),
        on_select_line_style: Some(Arc::new(move |idx| {
            if let Some(h) = w_line.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::LineStyle, move |st| {
                    st.line_style_idx = idx.min(4);
                });
            }
        })),
        on_select_marker_style: Some(Arc::new(move |idx| {
            if let Some(h) = w_marker.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::MarkerStyle, move |st| {
                    st.marker_style_idx = idx.min(4);
                });
            }
        })),
        on_effect_strength: Some(Arc::new(move |v| {
            if let Some(h) = w_strength.upgrade() {
                h.update_annotation_style_param(SelectedStyleChange::EffectStrength, move |st| {
                    st.effect_strength = v.clamp(0.0, 1.0);
                });
            }
        })),
        on_commit_text: Some(Arc::new(move |content: &str| {
            if let Some(h) = w_text.upgrade() {
                h.handle_commit_text(mon_idx, content);
            }
        })),
        on_key_event: Some(Arc::new(move |ev: &KeyEvent| {
            if let Some(h) = w_key.upgrade() {
                h.handle_key_event(ev);
            }
        })),
        ..Default::default()
    }
}

fn attach_export_and_history_callbacks(host: &Arc<OverlaySessionHost>, cbs: &mut ShotCallbacks) {
    let w_copy_ocr = Arc::downgrade(host);
    let w_copy_tr = Arc::downgrade(host);
    let bridge_lang = Arc::clone(&host.bridge);
    cbs.on_undo = Some(weak_cb(host, |h| h.handle_undo()));
    cbs.on_redo = Some(weak_cb(host, |h| h.handle_redo()));
    cbs.on_clear_annotations = Some(weak_cb(host, |h| h.handle_clear_annotations()));
    cbs.on_toggle_ruler = Some(weak_cb(host, |h| h.toggle_pixel_ruler()));
    cbs.on_start_scroll_stitch = Some(weak_cb(host, |h| h.start_scroll_stitch_from_selection()));
    cbs.on_start_recording = Some(weak_cb(host, |h| h.start_recording_from_selection()));
    cbs.on_trigger_ocr = Some(weak_cb(host, |h| h.trigger_ocr()));
    cbs.on_request_translate = Some(weak_cb(host, |h| h.request_ocr_translation()));
    cbs.on_copy_ocr_text = Some(Arc::new(move |txt: &str| {
        if let Some(h) = w_copy_ocr.upgrade() {
            h.copy_ocr_text(txt.to_owned(), false);
        }
    }));
    cbs.on_copy_translated_text = Some(Arc::new(move |txt: &str| {
        if let Some(h) = w_copy_tr.upgrade() {
            h.copy_ocr_text(txt.to_owned(), true);
        }
    }));
    cbs.on_open_language_settings = Some(Arc::new(move || {
        open_ocr_language_settings(bridge_lang.as_ref());
    }));
    cbs.on_pin = Some(weak_cb(host, |h| h.finish_as_pin()));
    cbs.on_save = Some(weak_cb(host, |h| h.finish_save_only()));
    cbs.on_copy = Some(weak_cb(host, |h| h.finish_copy()));
    cbs.on_cancel = Some(weak_cb(host, |h| h.end_session()));
    cbs.on_open_history = Some(weak_cb(host, |h| {
        h.end_session();
        (h.hooks.on_open_history)();
    }));
    cbs.on_open_settings = Some(weak_cb(host, |h| {
        h.end_session();
        h.bridge.open_shot_settings();
    }));
}

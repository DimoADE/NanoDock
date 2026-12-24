//! Overlay UI state synchronization, incremental annotation rendering, history persistence,
//! and synthetic re-edit canvas construction for `OverlaySessionHost`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rune::{AppHandle, TextEdit};
use shell_capture::{
    AnnotationItem, CapturedMonitor, ColorHistoryStore, EyedropperSample, MAX_HISTORY_ENTRIES,
    RgbaBuffer, SelectionRect, ShotHistoryStore, VirtualCanvas, default_save_directory,
};
use shell_compositor::set_shell_overlay_fullscreen_hidden;
use shell_ui::UiLocale;
use shell_ui::shot::{
    ShotCallbacks, ShotLoupeState, ShotOcrState, ShotOverlayState, ShotPhase,
};
use shell_win32::{DisplayDescriptor, NanoShotPreferences};

use super::annotation_draft::local_rect_phys_to_monitor_dip;
use super::capture_bridge::{
    AnnotationLayerSurface, LoupeGridSurface, rgba_buffer_to_pixels, selection_phys_to_monitor_dip,
};
use super::session_state::ShotSessionState;

/// Builds the initial [`ShotOverlayState`] for a single monitor overlay window.
pub(crate) fn build_initial_overlay_state(
    mon: &CapturedMonitor,
    session_state: &ShotSessionState,
    ann_surface: &mut AnnotationLayerSurface,
    visual: (bool, bool, u32, UiLocale),
    color_history_hex: Vec<String>,
    callbacks: ShotCallbacks,
) -> ShotOverlayState {
    let (dark, reduce_tp, blur_percent, locale) = visual;
    let scale = mon.scale.clamp(0.5, 4.0);
    let init_ann_pixels = session_state.selection.and_then(|sel| {
        let items = session_state.render_items_snapshot();
        ann_surface.render_for_monitor(mon, sel, &items)
    });
    ShotOverlayState {
        phase: session_state.phase,
        viewport_w_dip: (mon.width as f32 / scale).max(1.0),
        viewport_h_dip: (mon.height as f32 / scale).max(1.0),
        dpi_scale: scale,
        theme_dark: dark,
        reduce_transparency: reduce_tp,
        blur_percent,
        locale,
        frozen_pixels: rgba_buffer_to_pixels(&mon.image),
        annotation_layer_pixels: init_ann_pixels,
        selection: session_state
            .selection
            .and_then(|sel| selection_phys_to_monitor_dip(sel, mon)),
        selected_annotation_rect: session_state
            .selection
            .zip(session_state.selected_annotation_bounds_local())
            .and_then(|(sel, local_r)| local_rect_phys_to_monitor_dip(local_r, sel, mon)),
        selected_annotation_tool: session_state.selected_annotation_tool(),
        annotation_hovered: session_state.hovered_annotation_id.is_some(),
        annotation_dragging: session_state.is_dragging_annotation(),
        snap_rect: None,
        snap_window_title: String::new(),
        snap_is_uia: session_state.snap_is_uia,
        snap_hierarchy_label: String::new(),
        active_tool: session_state.active_tool,
        stroke_width_idx: session_state.stroke_width_idx,
        color_idx: session_state.color_idx,
        custom_color_rgba: session_state.custom_color_rgba,
        custom_color_active: session_state.custom_color_active,
        color_picker_open: false,
        color_history_hex,
        filled: session_state.filled,
        corner_radius: session_state.corner_radius,
        arrow_style_idx: session_state.arrow_style_idx,
        line_style_idx: session_state.line_style_idx,
        marker_style_idx: session_state.marker_style_idx,
        effect_strength: session_state.effect_strength,
        ruler_enabled: session_state.ruler_enabled,
        show_shortcut_hints: session_state.show_shortcut_hints,
        cursor_dip: None,
        hovered_tooltip: None,
        can_undo: session_state.doc.can_undo(),
        can_redo: session_state.doc.can_redo(),
        annotation_count: session_state.doc.items().len(),
        text_draft: TextEdit::new(""),
        text_anchor_dip: None,
        loupe: ShotLoupeState::default(),
        ocr: ShotOcrState::default(),
        status_hint: None,
        callbacks,
    }
}

pub(crate) struct MonitorOverlaySlot {
    pub(crate) hmonitor: isize,
    pub(crate) dpi_scale: f32,
    pub(crate) hwnd: isize,
    pub(crate) window_handle: Option<rune::WindowHandle>,
    pub(crate) app_handle: AppHandle<ShotOverlayState>,
    pub(crate) annotation_surface: AnnotationLayerSurface,
    pub(crate) loupe_surface: LoupeGridSurface,
    pub(crate) loupe_visible: bool,
}

pub(crate) struct ActiveOverlaySession {
    pub(crate) slots: Vec<MonitorOverlaySlot>,
    pub(crate) state: ShotSessionState,
    pub(crate) hidden_shell_hwnds: Vec<isize>,
    pub(crate) uia_cancel: Arc<AtomicBool>,
}

/// Pushes updated selection, tool, style, ruler, UIA snap, undo/redo, loupe, and incremental
/// annotation textures to every active per-monitor overlay window.
pub(crate) fn sync_all_monitors_ui(
    sess: &mut ActiveOverlaySession,
    rerender_annotations: bool,
    loupe: Option<(isize, f32, f32, EyedropperSample)>,
) {
    let items_snapshot = rerender_annotations.then(|| sess.state.render_items_snapshot());
    let phase = sess.state.phase;
    let active_tool = sess.state.active_tool;
    let stroke_width_idx = sess.state.stroke_width_idx;
    let color_idx = sess.state.color_idx;
    let custom_color_rgba = sess.state.custom_color_rgba;
    let custom_color_active = sess.state.custom_color_active;
    let filled = sess.state.filled;
    let corner_radius = sess.state.corner_radius;
    let arrow_style_idx = sess.state.arrow_style_idx;
    let line_style_idx = sess.state.line_style_idx;
    let marker_style_idx = sess.state.marker_style_idx;
    let effect_strength = sess.state.effect_strength;
    let ruler_enabled = sess.state.ruler_enabled;
    let show_shortcut_hints = sess.state.show_shortcut_hints;
    let show_rgb_primary = sess.state.show_rgb_primary;
    let can_undo = sess.state.doc.can_undo();
    let can_redo = sess.state.doc.can_redo();
    let annotation_count = sess.state.doc.items().len();
    let selection_phys = sess.state.selection;
    let selected_ann_local = sess.state.selected_annotation_bounds_local();
    let selected_annotation_tool = sess.state.selected_annotation_tool();
    let annotation_hovered = sess.state.hovered_annotation_id.is_some();
    let annotation_dragging = sess.state.is_dragging_annotation();
    let snap_hmon = sess.state.snap_monitor_hmon;
    let snap_rect_dip = sess.state.snap_rect_dip;
    let snap_title = sess.state.snap_title.clone();
    let snap_is_uia = sess.state.snap_is_uia;
    let snap_hierarchy_label = sess.state.snap_hierarchy_label.clone();
    let text_anchor_view = sess.state.text_anchor_view;

    for (idx, slot) in sess.slots.iter_mut().enumerate() {
        let Some(mon) = sess.state.canvas.monitors.get(idx) else {
            continue;
        };
        let mon_sel = selection_phys.and_then(|sel| selection_phys_to_monitor_dip(sel, mon));
        let mon_ann_sel = selection_phys
            .zip(selected_ann_local)
            .and_then(|(sel, local_r)| local_rect_phys_to_monitor_dip(local_r, sel, mon));
        let next_ann = if let Some(ref items) = items_snapshot {
            Some(if let Some(sel) = selection_phys {
                slot.annotation_surface.render_for_monitor(mon, sel, items)
            } else {
                slot.annotation_surface.release();
                None
            })
        } else {
            None
        };
        let mon_snap = (snap_hmon == Some(slot.hmonitor))
            .then_some(snap_rect_dip)
            .flatten();
        let mon_snap_title = if mon_snap.is_some() {
            snap_title.clone()
        } else {
            String::new()
        };
        let mon_snap_hier = if mon_snap.is_some() {
            snap_hierarchy_label.clone()
        } else {
            String::new()
        };
        let mon_text_anchor = text_anchor_view
            .filter(|(hmon, _, _)| *hmon == slot.hmonitor)
            .map(|(_, x, y)| (x, y));

        let next_loupe = match &loupe {
            Some((hmon, cx, cy, sample)) if *hmon == slot.hmonitor => {
                slot.loupe_visible = true;
                let grid_pixels = slot.loupe_surface.update(&sample.grid);
                Some(ShotLoupeState {
                    visible: true,
                    cursor_x_dip: *cx,
                    cursor_y_dip: *cy,
                    phys_x: sample.vx,
                    phys_y: sample.vy,
                    hex_label: sample.hex.clone(),
                    rgb_label: sample.rgb_text.clone(),
                    show_rgb_primary,
                    grid_pixels,
                })
            }
            _ if slot.loupe_visible => {
                slot.loupe_visible = false;
                Some(ShotLoupeState::default())
            }
            _ => None,
        };

        slot.app_handle.update(move |st, _| {
            st.phase = phase;
            st.selection = mon_sel;
            st.selected_annotation_rect = mon_ann_sel;
            st.selected_annotation_tool = selected_annotation_tool;
            st.annotation_hovered = annotation_hovered;
            st.annotation_dragging = annotation_dragging;
            st.snap_rect = mon_snap;
            st.snap_window_title = mon_snap_title;
            st.snap_is_uia = snap_is_uia;
            st.snap_hierarchy_label = mon_snap_hier;
            st.active_tool = active_tool;
            st.stroke_width_idx = stroke_width_idx;
            st.color_idx = color_idx;
            st.custom_color_rgba = custom_color_rgba;
            st.custom_color_active = custom_color_active;
            st.filled = filled;
            st.corner_radius = corner_radius;
            st.arrow_style_idx = arrow_style_idx;
            st.line_style_idx = line_style_idx;
            st.marker_style_idx = marker_style_idx;
            st.effect_strength = effect_strength;
            st.ruler_enabled = ruler_enabled;
            st.show_shortcut_hints = show_shortcut_hints;
            st.can_undo = can_undo;
            st.can_redo = can_redo;
            st.annotation_count = annotation_count;
            if phase == ShotPhase::EditingText && st.text_anchor_dip != mon_text_anchor {
                st.text_draft = TextEdit::new("");
            }
            st.text_anchor_dip = mon_text_anchor;
            if let Some(mon_loupe) = next_loupe {
                st.loupe = mon_loupe;
            }
            if let Some(ann_opt) = next_ann {
                st.annotation_layer_pixels = ann_opt;
            }
        });
    }
}

pub(crate) fn restore_hidden_shell_hwnds(hwnds: &[isize]) {
    for &hwnd in hwnds {
        let _ = set_shell_overlay_fullscreen_hidden(hwnd, false, None, None);
    }
}

pub(crate) fn load_recent_color_history() -> Vec<String> {
    ColorHistoryStore::default_store()
        .list()
        .into_iter()
        .map(|e| e.hex)
        .collect()
}

pub(crate) fn persist_history(
    base: &RgbaBuffer,
    items: &[AnnotationItem],
    existing_id: Option<&str>,
    source_app: &str,
    history_limit: u32,
) {
    if history_limit == 0 {
        return;
    }
    let root = ShotHistoryStore::default_store().root_dir().to_path_buf();
    let store = ShotHistoryStore::with_dir_and_limit(
        root,
        history_limit.min(shell_capture::MAX_HISTORY_ENTRIES as u32) as usize,
    );
    if let Some(id) = existing_id {
        if let Some(existing) = store.load_entry_meta(id) {
            let root_parent_id = existing.parent_id.unwrap_or(existing.id);
            let inherited_app = if !source_app.trim().is_empty() {
                source_app
            } else {
                existing.source_app.as_str()
            };
            if items.is_empty() {
                let _ = store.update_annotations(id, items);
            } else {
                // Save as a new derived annotated image nested under the original root capture.
                let _ = store.save_entry_with_meta(
                    base,
                    items,
                    Some(inherited_app),
                    Some(&root_parent_id),
                );
            }
            return;
        }
        if store.update_annotations(id, items).is_ok() {
            return;
        }
    }

    if items.is_empty() {
        let _ = store.save_entry_with_meta(base, &[], Some(source_app), None);
    } else if let Ok(orig) = store.save_entry_with_meta(base, &[], Some(source_app), None) {
        let _ = store.save_entry_with_meta(base, items, Some(source_app), Some(&orig.id));
    }
}

/// Persists a completed MP4/GIF screen recording entry (thumbnail + external path metadata) into
/// `ShotHistoryStore`. Returns `true` when an entry was written.
pub(crate) fn persist_recording_history(
    preview_frame: Option<&RgbaBuffer>,
    media_path: &Path,
    is_gif: bool,
    width: u32,
    height: u32,
    elapsed_secs: f32,
    history_limit: u32,
) -> bool {
    if history_limit == 0 {
        return false;
    }
    let fallback;
    let frame = match preview_frame {
        Some(f) if !f.is_empty() => f,
        _ => {
            fallback = RgbaBuffer::new_filled(4, 4, [24, 26, 34, 255]);
            &fallback
        }
    };
    let root = ShotHistoryStore::default_store().root_dir().to_path_buf();
    let limit = history_limit.min(MAX_HISTORY_ENTRIES as u32) as usize;
    let store = ShotHistoryStore::with_dir_and_limit(root, limit);
    store
        .save_recording_entry(frame, media_path, is_gif, width, height, elapsed_secs, None)
        .is_ok()
}

/// Resolves the effective recording output directory from [`NanoShotPreferences`]:
/// prefers `record_save_directory`, falls back to `save_directory`, then `default_save_directory()`.
pub(crate) fn resolve_record_save_directory(prefs: &NanoShotPreferences) -> PathBuf {
    prefs
        .effective_record_save_dir()
        .map(PathBuf::from)
        .unwrap_or_else(default_save_directory)
}

/// Converts a top-down BGRA frame buffer into an opaque RGBA [`RgbaBuffer`] for thumbnailing.
pub(crate) fn bgra_to_rgba_buffer(bgra: &[u8], width: u32, height: u32) -> Option<RgbaBuffer> {
    let need = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if need == 0 || bgra.len() < need {
        return None;
    }
    let mut rgba = vec![0u8; need];
    for (src, dst) in bgra[..need]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
    {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }
    RgbaBuffer::from_raw(width, height, rgba)
}

/// Builds a synthetic single-monitor [`VirtualCanvas`] centered around `base` so historical or
/// pinned images reopen seamlessly inside the full-viewport annotation editor.
pub(crate) fn build_reedit_canvas_and_selection(
    base: &RgbaBuffer,
    desc: &DisplayDescriptor,
) -> (VirtualCanvas, SelectionRect) {
    let mon_w = (desc.metrics.size_phys.0.max(1) as u32).max(base.width);
    let mon_h = (desc.metrics.size_phys.1.max(1) as u32).max(base.height);
    let mut backdrop = RgbaBuffer::new_filled(mon_w, mon_h, [18, 18, 22, 255]);
    let pad_x = (mon_w - base.width) / 2;
    let pad_y = (mon_h - base.height) / 2;
    let dst_stride = (mon_w as usize) * 4;
    let src_stride = (base.width as usize) * 4;
    for y in 0..base.height as usize {
        let s = y * src_stride;
        let d = (pad_y as usize + y) * dst_stride + (pad_x as usize) * 4;
        if s + src_stride <= base.pixels.len() && d + src_stride <= backdrop.pixels.len() {
            backdrop.pixels[d..d + src_stride].copy_from_slice(&base.pixels[s..s + src_stride]);
        }
    }
    let mon = CapturedMonitor {
        hmonitor: desc.hmonitor,
        origin_x: desc.metrics.origin_phys.0,
        origin_y: desc.metrics.origin_phys.1,
        width: mon_w,
        height: mon_h,
        dpi: desc.metrics.dpi,
        scale: desc.metrics.scale.clamp(0.5, 4.0),
        is_primary: desc.is_primary,
        image: backdrop,
    };
    let sel = SelectionRect::from_xywh(
        mon.origin_x + pad_x as i32,
        mon.origin_y + pad_y as i32,
        base.width as i32,
        base.height as i32,
    );
    (VirtualCanvas::from_monitors(vec![mon]), sel)
}

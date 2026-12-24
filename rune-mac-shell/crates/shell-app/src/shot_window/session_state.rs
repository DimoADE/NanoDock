//! Pure capture & annotation session state machine for NanoShot (RustPin-enhanced).
//!
//! Coordinates virtual-desktop selection rectangles, 8-handle resize drag, DWM+UIA hierarchy
//! snapping (wheel cycling + `Tab` toggle), pixel ruler, arrow-key nudging & resizing, all 16
//! vector/redaction tools (including polyline, diagonal watermark, Gaussian blur, and eraser),
//! right-click step-back, and undo/redo without touching Win32 or Rune window handles.

use std::sync::{Arc, Mutex};

use shell_capture::{
    AnnotationDocument, AnnotationItem, EyedropperSample, PointF, RectF, ResizeEdge, RgbaBuffer,
    SelectionRect, SnapWindowEntry, VirtualCanvas,
};
use shell_ui::shot::{ShotPhase, ShotRectDip, ShotToolKind};
use shell_win32::{
    NanoShotPreferences, VisibleWindowRect, find_window_rect_at_point, resolve_window_app_name,
};

use super::annotation_draft::{
    SelectedStyleChange, create_draft_item, hit_test_selection_handle, is_draft_item_meaningful,
    tool_allows_direct_pick, update_draft_item,
};
use super::capture_bridge::{
    MonitorGeometry, SessionStyleParams, build_annotation_style_full, monitor_dip_to_virtual_phys,
    mosaic_block_to_effect_strength, resolve_snap_for_monitor, selection_phys_to_geom_dip,
    stroke_width_pref_to_idx,
};

const MIN_SELECTION_PX: i32 = 12;
const CLICK_DRAG_THRESHOLD_PX: i32 = 3;

#[derive(Clone, Debug)]
enum PointerOp {
    Idle,
    SelectingNew {
        start_vx: i32,
        start_vy: i32,
        click_snap: Option<SelectionRect>,
        dragged: bool,
    },
    MovingSelection {
        last_vx: i32,
        last_vy: i32,
    },
    ResizingSelection {
        edge: ResizeEdge,
        last_vx: i32,
        last_vy: i32,
    },
    DrawingAnnotation {
        anchor_local: PointF,
    },
    DrawingPolyline,
    Erasing,
    MovingAnnotation {
        item_id: u64,
        last_local: PointF,
        total_dx: f32,
        total_dy: f32,
    },
}

/// Incremental state-change report returned by pointer move handling.
#[derive(Default)]
pub(crate) struct PointerMoveOutcome {
    pub(crate) selection_changed: bool,
    pub(crate) annotations_changed: bool,
    pub(crate) snap_changed: bool,
    pub(crate) loupe_sample: Option<(isize, f32, f32, EyedropperSample)>,
}

/// Outcome returned when the user releases the primary mouse button.
#[derive(Default)]
pub(crate) struct PointerUpOutcome {
    pub(crate) selection_changed: bool,
    pub(crate) annotations_changed: bool,
    pub(crate) finish_immediately: bool,
}

/// Result of step-back (`Esc` or right-click) handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepBackAction {
    /// Updated internal state (finished polyline, closed OCR, exited tool, or cleared selection).
    StateUpdated { rerender_annotations: bool },
    /// No inner step remaining -> close the capture session.
    CloseSession,
}

/// Complete mutable interaction state for one active NanoShot overlay session.
pub(crate) struct ShotSessionState {
    pub(crate) canvas: VirtualCanvas,
    pub(crate) window_rects: Vec<VisibleWindowRect>,
    pub(crate) uia_entries: Arc<Mutex<Vec<SnapWindowEntry>>>,
    pub(crate) prefs: NanoShotPreferences,
    pub(crate) phase: ShotPhase,
    pub(crate) selection: Option<SelectionRect>,
    pub(crate) last_remembered_selection: Option<SelectionRect>,
    pub(crate) snap_monitor_hmon: Option<isize>,
    pub(crate) snap_rect_dip: Option<ShotRectDip>,
    pub(crate) snap_title: String,
    pub(crate) snap_rect_phys: Option<SelectionRect>,
    pub(crate) snap_is_uia: bool,
    pub(crate) uia_snap_mode: bool,
    pub(crate) snap_hierarchy_idx: usize,
    pub(crate) snap_hierarchy_count: usize,
    pub(crate) snap_hierarchy_label: String,
    pub(crate) last_hover_vx: i32,
    pub(crate) last_hover_vy: i32,
    pub(crate) last_hover_mon_idx: usize,
    pub(crate) doc: AnnotationDocument,
    pub(crate) active_tool: ShotToolKind,
    pub(crate) stroke_width_idx: usize,
    pub(crate) color_idx: usize,
    pub(crate) custom_color_rgba: [u8; 4],
    pub(crate) custom_color_active: bool,
    pub(crate) filled: bool,
    pub(crate) corner_radius: f32,
    pub(crate) arrow_style_idx: usize,
    pub(crate) line_style_idx: usize,
    pub(crate) marker_style_idx: usize,
    pub(crate) effect_strength: f32,
    pub(crate) ruler_enabled: bool,
    pub(crate) show_shortcut_hints: bool,
    pub(crate) show_rgb_primary: bool,
    pub(crate) draft_annotation: Option<AnnotationItem>,
    pub(crate) selected_annotation_id: Option<u64>,
    pub(crate) hovered_annotation_id: Option<u64>,
    pub(crate) text_anchor_local: Option<PointF>,
    pub(crate) text_anchor_view: Option<(isize, f32, f32)>,
    pub(crate) history_id: Option<String>,
    pub(crate) source_app: Option<String>,
    pub(crate) reedit_mode: bool,
    pub(crate) last_cursor_hex: Option<String>,
    pub(crate) last_cursor_rgb: Option<String>,
    pointer_op: PointerOp,
}

impl ShotSessionState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        canvas: VirtualCanvas,
        window_rects: Vec<VisibleWindowRect>,
        uia_entries: Arc<Mutex<Vec<SnapWindowEntry>>>,
        prefs: NanoShotPreferences,
        initial_selection: Option<SelectionRect>,
        last_remembered_selection: Option<SelectionRect>,
        initial_annotations: Vec<AnnotationItem>,
        history_id: Option<String>,
        source_app: Option<String>,
        reedit_mode: bool,
    ) -> Self {
        let phase = if initial_selection.is_some() {
            ShotPhase::Annotating
        } else {
            ShotPhase::Selecting
        };
        let stroke_width_idx = stroke_width_pref_to_idx(prefs.default_stroke_width);
        let color_idx = (prefs.default_accent_color as usize).min(7);
        let effect_strength = mosaic_block_to_effect_strength(prefs.mosaic_block_size);
        let uia_snap_mode = prefs.smart_ui_element_snap;
        let ruler_enabled = prefs.show_pixel_ruler;
        let show_shortcut_hints = prefs.show_shortcut_hint_card;
        let corner_radius = prefs.default_corner_radius as f32;
        let arrow_style_idx = (prefs.default_arrow_style as usize).min(6);
        let line_style_idx = (prefs.default_line_style as usize).min(4);
        let marker_style_idx = (prefs.default_marker_style as usize).min(4);
        let doc = if initial_annotations.is_empty() {
            AnnotationDocument::new()
        } else {
            AnnotationDocument::from_items(initial_annotations)
        };
        Self {
            canvas,
            window_rects,
            uia_entries,
            prefs,
            phase,
            selection: initial_selection,
            last_remembered_selection,
            snap_monitor_hmon: None,
            snap_rect_dip: None,
            snap_title: String::new(),
            snap_rect_phys: None,
            snap_is_uia: false,
            uia_snap_mode,
            snap_hierarchy_idx: 0,
            snap_hierarchy_count: 0,
            snap_hierarchy_label: String::new(),
            last_hover_vx: 0,
            last_hover_vy: 0,
            last_hover_mon_idx: 0,
            doc,
            active_tool: ShotToolKind::Select,
            stroke_width_idx,
            color_idx,
            custom_color_rgba: [255, 59, 48, 255],
            custom_color_active: false,
            filled: false,
            corner_radius,
            arrow_style_idx,
            line_style_idx,
            marker_style_idx,
            effect_strength,
            ruler_enabled,
            show_shortcut_hints,
            show_rgb_primary: false,
            draft_annotation: None,
            selected_annotation_id: None,
            hovered_annotation_id: None,
            text_anchor_local: None,
            text_anchor_view: None,
            history_id,
            source_app,
            reedit_mode,
            last_cursor_hex: None,
            last_cursor_rgb: None,
            pointer_op: PointerOp::Idle,
        }
    }

    pub(crate) fn style_params(&self, dpi_scale: f32) -> SessionStyleParams {
        SessionStyleParams {
            color_idx: self.color_idx,
            custom_color_rgba: self.custom_color_rgba,
            custom_color_active: self.custom_color_active,
            stroke_width_idx: self.stroke_width_idx,
            filled: self.filled,
            corner_radius: self.corner_radius,
            arrow_style_idx: self.arrow_style_idx,
            line_style_idx: self.line_style_idx,
            marker_style_idx: self.marker_style_idx,
            effect_strength: self.effect_strength,
            dpi_scale,
        }
    }

    #[inline]
    fn monitor_geometry(&self, mon_idx: usize) -> Option<MonitorGeometry> {
        self.canvas
            .monitors
            .get(mon_idx)
            .map(MonitorGeometry::from_monitor)
    }

    /// Handles primary pointer down at monitor-local DIP `(x_dip, y_dip)`.
    pub(crate) fn on_pointer_down(&mut self, mon_idx: usize, x_dip: f32, y_dip: f32) -> bool {
        let Some(mon) = self.monitor_geometry(mon_idx) else {
            return false;
        };
        let (vx, vy) = monitor_dip_to_virtual_phys(x_dip, y_dip, mon);

        if self.phase == ShotPhase::Selecting || self.selection.is_none() {
            let click_snap = if self.snap_monitor_hmon == Some(mon.hmonitor) {
                self.snap_rect_phys
            } else {
                None
            };
            self.pointer_op = PointerOp::SelectingNew {
                start_vx: vx,
                start_vy: vy,
                click_snap,
                dragged: false,
            };
            return false;
        }

        let Some(sel) = self.selection else {
            return false;
        };

        // If continuing a multi-vertex Polyline, click appends a new vertex.
        if matches!(self.pointer_op, PointerOp::DrawingPolyline) {
            let local = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
            if let Some(AnnotationItem::Polyline { points, .. }) = self.draft_annotation.as_mut() {
                if let Some(last) = points.last_mut() {
                    *last = local;
                }
                points.push(local);
                return true;
            }
        }

        if let Some(sel_dip) = selection_phys_to_geom_dip(sel, mon)
            && let Some(edge) = hit_test_selection_handle(sel_dip, x_dip, y_dip)
        {
            self.selected_annotation_id = None;
            self.pointer_op = PointerOp::ResizingSelection {
                edge,
                last_vx: vx,
                last_vy: vy,
            };
            return false;
        }

        let local = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
        if sel.contains_point(vx, vy) && tool_allows_direct_pick(self.active_tool) {
            let include_watermark = self.active_tool == ShotToolKind::Select;
            if let Some(hit_id) =
                self.doc
                    .hit_test_scaled(local.x, local.y, mon.scale, include_watermark)
            {
                self.selected_annotation_id = Some(hit_id);
                self.hovered_annotation_id = Some(hit_id);
                self.sync_style_from_selected_annotation(mon.scale);
                self.pointer_op = PointerOp::MovingAnnotation {
                    item_id: hit_id,
                    last_local: local,
                    total_dx: 0.0,
                    total_dy: 0.0,
                };
                return true;
            }
        }

        let had_selected = self.selected_annotation_id.take().is_some();
        if self.active_tool == ShotToolKind::Select {
            if sel.contains_point(vx, vy) {
                self.pointer_op = PointerOp::MovingSelection {
                    last_vx: vx,
                    last_vy: vy,
                };
            }
            return had_selected;
        }

        if !sel.contains_point(vx, vy) {
            return had_selected;
        }
        self.begin_tool_stroke(mon, x_dip, y_dip, local) || had_selected
    }

    fn begin_tool_stroke(
        &mut self,
        mon: MonitorGeometry,
        x_dip: f32,
        y_dip: f32,
        local: PointF,
    ) -> bool {
        let style = build_annotation_style_full(self.style_params(mon.scale));
        match self.active_tool {
            ShotToolKind::Select => false,
            ShotToolKind::Eraser => {
                self.pointer_op = PointerOp::Erasing;
                if let Some(hit_id) = self.doc.hit_test_scaled(local.x, local.y, mon.scale, true) {
                    if self.selected_annotation_id == Some(hit_id) {
                        self.selected_annotation_id = None;
                    }
                    self.doc.remove_item(hit_id).is_some()
                } else {
                    false
                }
            }
            ShotToolKind::StepMarker => {
                let id = self.doc.push_item(AnnotationItem::StepMarker {
                    id: 0,
                    center: local,
                    number: 0,
                    style,
                });
                self.selected_annotation_id = Some(id);
                true
            }
            ShotToolKind::Text => {
                self.phase = ShotPhase::EditingText;
                self.text_anchor_local = Some(local);
                self.text_anchor_view = Some((mon.hmonitor, x_dip, y_dip));
                true
            }
            ShotToolKind::Polyline => {
                self.draft_annotation = Some(create_draft_item(
                    ShotToolKind::Polyline,
                    local,
                    style,
                    self.effect_strength,
                    &self.prefs.watermark_text,
                ));
                self.pointer_op = PointerOp::DrawingPolyline;
                true
            }
            tool => {
                self.draft_annotation = Some(create_draft_item(
                    tool,
                    local,
                    style,
                    self.effect_strength,
                    &self.prefs.watermark_text,
                ));
                self.pointer_op = PointerOp::DrawingAnnotation {
                    anchor_local: local,
                };
                true
            }
        }
    }

    /// Handles pointer hover or active drag move on monitor `mon_idx`.
    pub(crate) fn on_pointer_move(
        &mut self,
        mon_idx: usize,
        x_dip: f32,
        y_dip: f32,
    ) -> PointerMoveOutcome {
        let mut out = PointerMoveOutcome::default();
        let Some(mon) = self.monitor_geometry(mon_idx) else {
            return out;
        };
        let (vx, vy) = monitor_dip_to_virtual_phys(x_dip, y_dip, mon);
        self.last_hover_vx = vx;
        self.last_hover_vy = vy;
        self.last_hover_mon_idx = mon_idx;

        if self.should_sample_loupe()
            && let Some(sample) = self.canvas.sample_eyedropper(vx, vy)
        {
            self.last_cursor_hex = Some(sample.hex.clone());
            self.last_cursor_rgb = Some(sample.rgb_text.clone());
            out.loupe_sample = Some((mon.hmonitor, x_dip, y_dip, sample));
        }

        if matches!(self.pointer_op, PointerOp::Idle) {
            out.snap_changed = self.update_hover_snap(mon, vx, vy);
            if self.phase == ShotPhase::Annotating {
                let next_hover = self
                    .selection
                    .filter(|sel| {
                        sel.contains_point(vx, vy) && tool_allows_direct_pick(self.active_tool)
                    })
                    .and_then(|sel| {
                        let local = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
                        let include_wm = self.active_tool == ShotToolKind::Select;
                        self.doc
                            .hit_test_scaled(local.x, local.y, mon.scale, include_wm)
                    });
                if next_hover != self.hovered_annotation_id {
                    self.hovered_annotation_id = next_hover;
                    out.selection_changed = true;
                }
            }
        } else {
            self.apply_active_pointer_drag(vx, vy, &mut out);
        }
        out
    }

    fn should_sample_loupe(&self) -> bool {
        self.prefs.show_magnifier_loupe
            && (self.phase == ShotPhase::Selecting
                || matches!(
                    self.pointer_op,
                    PointerOp::SelectingNew { .. } | PointerOp::ResizingSelection { .. }
                ))
    }

    pub(crate) fn refresh_hover_snap(&mut self) -> bool {
        let Some(mon) = self.monitor_geometry(self.last_hover_mon_idx) else {
            return false;
        };
        self.update_hover_snap(mon, self.last_hover_vx, self.last_hover_vy)
    }

    fn update_hover_snap(&mut self, mon: MonitorGeometry, vx: i32, vy: i32) -> bool {
        if self.phase != ShotPhase::Selecting || !self.prefs.auto_snap_windows {
            return false;
        }
        let prev_phys = self.snap_rect_phys;
        let prev_label = self.snap_hierarchy_label.clone();
        let uia_guard = self.uia_entries.lock().unwrap_or_else(|e| e.into_inner());
        let hit = resolve_snap_for_monitor(
            &self.window_rects,
            &uia_guard,
            vx,
            vy,
            self.uia_snap_mode,
            self.snap_hierarchy_idx,
            mon,
        );
        drop(uia_guard);

        if let Some(h) = hit {
            self.snap_monitor_hmon = Some(mon.hmonitor);
            self.snap_rect_dip = Some(h.dip);
            self.snap_title = h.title;
            self.snap_rect_phys = Some(h.phys);
            self.snap_is_uia = h.is_uia;
            self.snap_hierarchy_idx = h.level_idx;
            self.snap_hierarchy_count = h.level_count;
            self.snap_hierarchy_label = if h.level_count > 1 {
                format!("{}/{}", h.level_idx + 1, h.level_count)
            } else {
                String::new()
            };
        } else {
            self.clear_snap();
        }
        self.snap_rect_phys != prev_phys || self.snap_hierarchy_label != prev_label
    }

    /// Handles mouse wheel: cycles UIA snap hierarchy while selecting, or cycles stroke width while annotating.
    pub(crate) fn on_wheel(&mut self, delta: f32) -> bool {
        if self.phase == ShotPhase::Selecting && self.selection.is_none() {
            if self.snap_hierarchy_count > 1 {
                if delta > 0.0 {
                    self.snap_hierarchy_idx =
                        (self.snap_hierarchy_idx + 1).min(self.snap_hierarchy_count - 1);
                } else {
                    self.snap_hierarchy_idx = self.snap_hierarchy_idx.saturating_sub(1);
                }
                return self.refresh_hover_snap();
            }
            return false;
        }
        let prop_tool = self.selected_annotation_tool().unwrap_or(self.active_tool);
        if self.phase == ShotPhase::Annotating && prop_tool.uses_stroke_and_color() {
            let next = if delta > 0.0 {
                (self.stroke_width_idx + 1).min(2)
            } else {
                self.stroke_width_idx.saturating_sub(1)
            };
            if next != self.stroke_width_idx {
                self.stroke_width_idx = next;
                let _ = self.apply_style_change_to_selected(SelectedStyleChange::StrokeWidth);
                return true;
            }
        }
        false
    }

    /// Toggles between UIA element snapping and top-level window snapping (`Tab`).
    pub(crate) fn toggle_snap_mode(&mut self) -> bool {
        self.uia_snap_mode = !self.uia_snap_mode;
        self.snap_hierarchy_idx = 0;
        self.refresh_hover_snap()
    }

    /// Returns `true` when the user is actively placing vertices of a multi-segment polyline.
    #[cfg(test)]
    #[inline]
    pub(crate) fn is_drawing_polyline(&self) -> bool {
        matches!(self.pointer_op, PointerOp::DrawingPolyline)
    }

    /// Exits active polyline drawing mode, dropping the live rubber-band tail vertex and
    /// committing the polyline if it contains at least one meaningful segment.
    pub(crate) fn finish_active_polyline(&mut self) -> bool {
        if !matches!(self.pointer_op, PointerOp::DrawingPolyline) {
            return false;
        }
        self.pointer_op = PointerOp::Idle;
        if let Some(mut draft) = self.draft_annotation.take() {
            if let AnnotationItem::Polyline { points, .. } = &mut draft
                && points.len() >= 3
            {
                points.pop(); // drop live rubber-band tail vertex
            }
            if is_draft_item_meaningful(&draft) {
                let id = self.doc.push_item(draft);
                self.selected_annotation_id = Some(id);
            }
        }
        true
    }

    /// Handles progressive RustPin step-back (right-click).
    pub(crate) fn handle_step_back(&mut self) -> StepBackAction {
        if self.finish_active_polyline() {
            return StepBackAction::StateUpdated {
                rerender_annotations: true,
            };
        }
        if self.phase == ShotPhase::OcrOverlay {
            self.phase = ShotPhase::Annotating;
            return StepBackAction::StateUpdated {
                rerender_annotations: false,
            };
        }
        if self.phase == ShotPhase::EditingText {
            self.phase = ShotPhase::Annotating;
            self.text_anchor_local = None;
            self.text_anchor_view = None;
            return StepBackAction::StateUpdated {
                rerender_annotations: false,
            };
        }
        if self.selected_annotation_id.take().is_some() {
            return StepBackAction::StateUpdated {
                rerender_annotations: false,
            };
        }
        if self.active_tool != ShotToolKind::Select {
            self.active_tool = ShotToolKind::Select;
            return StepBackAction::StateUpdated {
                rerender_annotations: false,
            };
        }
        if self.selection.is_some() && !self.reedit_mode {
            self.selection = None;
            self.doc.clear();
            self.draft_annotation = None;
            self.phase = ShotPhase::Selecting;
            return StepBackAction::StateUpdated {
                rerender_annotations: true,
            };
        }
        StepBackAction::CloseSession
    }

    /// Restores the last remembered selection rectangle (`R` key).
    pub(crate) fn restore_last_selection(&mut self) -> bool {
        let Some(prev) = self.last_remembered_selection else {
            return false;
        };
        let clamped = prev.clamp_to_bounds(self.canvas.bounds());
        if !is_valid_selection_size(clamped) {
            return false;
        }
        self.clear_snap();
        self.selection = Some(clamped);
        self.phase = ShotPhase::Annotating;
        true
    }

    /// Selects the entire virtual desktop (`Ctrl+A`).
    pub(crate) fn select_full_virtual_desktop(&mut self) -> bool {
        let bounds = self.canvas.bounds();
        if !is_valid_selection_size(bounds) {
            return false;
        }
        self.clear_snap();
        self.selection = Some(bounds);
        self.phase = ShotPhase::Annotating;
        true
    }

    /// Confirms the currently hovered snapped window rectangle and enters annotation mode so the
    /// floating toolbar appears below the selection.
    pub(crate) fn confirm_current_snap_selection(&mut self) -> bool {
        if self.phase != ShotPhase::Selecting || self.selection.is_some() {
            return false;
        }
        let Some(snap) = self.snap_rect_phys.filter(|r| is_valid_selection_size(*r)) else {
            return false;
        };
        self.clear_snap();
        self.selection = Some(snap);
        self.phase = ShotPhase::Annotating;
        true
    }

    fn apply_active_pointer_drag(&mut self, vx: i32, vy: i32, out: &mut PointerMoveOutcome) {
        let bounds = self.canvas.bounds();
        match &mut self.pointer_op {
            PointerOp::Idle => {}
            PointerOp::SelectingNew {
                start_vx,
                start_vy,
                dragged,
                ..
            } => {
                if (vx - *start_vx).abs() > CLICK_DRAG_THRESHOLD_PX
                    || (vy - *start_vy).abs() > CLICK_DRAG_THRESHOLD_PX
                {
                    *dragged = true;
                    let rect = SelectionRect::new(*start_vx, *start_vy, vx, vy)
                        .normalized()
                        .clamp_to_bounds(bounds);
                    self.selection = Some(rect);
                    self.snap_rect_dip = None;
                    self.snap_rect_phys = None;
                    out.selection_changed = true;
                }
            }
            PointerOp::MovingSelection { last_vx, last_vy } => {
                if let Some(sel) = self.selection {
                    let (dx, dy) = (vx - *last_vx, vy - *last_vy);
                    if dx != 0 || dy != 0 {
                        self.selection = Some(sel.nudge(dx, dy, bounds));
                        *last_vx = vx;
                        *last_vy = vy;
                        out.selection_changed = true;
                        out.annotations_changed = !self.doc.items().is_empty();
                    }
                }
            }
            PointerOp::ResizingSelection {
                edge,
                last_vx,
                last_vy,
            } => {
                if let Some(sel) = self.selection {
                    let (dx, dy) = (vx - *last_vx, vy - *last_vy);
                    if dx != 0 || dy != 0 {
                        self.selection =
                            Some(sel.resize_edge(*edge, dx, dy, MIN_SELECTION_PX, bounds));
                        *last_vx = vx;
                        *last_vy = vy;
                        out.selection_changed = true;
                        out.annotations_changed = !self.doc.items().is_empty();
                    }
                }
            }
            PointerOp::DrawingAnnotation { anchor_local } => {
                if let (Some(sel), Some(draft)) = (self.selection, self.draft_annotation.as_mut()) {
                    let cur = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
                    update_draft_item(draft, *anchor_local, cur);
                    out.annotations_changed = true;
                }
            }
            PointerOp::DrawingPolyline => {
                if let (Some(sel), Some(draft)) = (self.selection, self.draft_annotation.as_mut()) {
                    let cur = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
                    update_draft_item(draft, cur, cur);
                    out.annotations_changed = true;
                }
            }
            PointerOp::Erasing => {
                if let Some(sel) = self.selection {
                    let cur = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
                    if let Some(hit_id) = self.doc.hit_test(cur.x, cur.y)
                        && self.doc.remove_item(hit_id).is_some()
                    {
                        out.annotations_changed = true;
                    }
                }
            }
            PointerOp::MovingAnnotation {
                last_local,
                total_dx,
                total_dy,
                ..
            } => {
                if let Some(sel) = self.selection {
                    let cur = PointF::new((vx - sel.left) as f32, (vy - sel.top) as f32);
                    let (dx, dy) = (cur.x - last_local.x, cur.y - last_local.y);
                    if dx.abs() > 0.1 || dy.abs() > 0.1 {
                        *total_dx += dx;
                        *total_dy += dy;
                        *last_local = cur;
                        out.annotations_changed = true;
                    }
                }
            }
        }
    }

    /// Finalizes the active pointer drag/click interaction.
    pub(crate) fn on_pointer_up(&mut self) -> PointerUpOutcome {
        let mut out = PointerUpOutcome::default();
        if matches!(self.pointer_op, PointerOp::DrawingPolyline) {
            return out;
        }
        let op = std::mem::replace(&mut self.pointer_op, PointerOp::Idle);
        match op {
            PointerOp::Idle
            | PointerOp::MovingSelection { .. }
            | PointerOp::ResizingSelection { .. }
            | PointerOp::DrawingPolyline
            | PointerOp::Erasing => {}
            PointerOp::SelectingNew {
                click_snap,
                dragged,
                ..
            } => {
                if !dragged
                    && let Some(snap) = click_snap
                    && is_valid_selection_size(snap)
                {
                    self.selection = Some(snap);
                    out.selection_changed = true;
                }
                if self.selection.is_some_and(is_valid_selection_size) {
                    self.clear_snap();
                    self.phase = ShotPhase::Annotating;
                    out.selection_changed = true;
                    // Always present the floating annotation toolbar below the selection rather
                    // than committing immediately on pointer release; users finish with Enter or ✓.
                    out.finish_immediately = false;
                } else {
                    self.selection = None;
                    self.phase = ShotPhase::Selecting;
                    out.selection_changed = true;
                }
            }
            PointerOp::DrawingAnnotation { .. } => {
                if let Some(draft) = self.draft_annotation.take()
                    && is_draft_item_meaningful(&draft)
                {
                    let id = self.doc.push_item(draft);
                    self.selected_annotation_id = Some(id);
                    out.annotations_changed = true;
                }
            }
            PointerOp::MovingAnnotation {
                item_id,
                total_dx,
                total_dy,
                ..
            } => {
                out.selection_changed = true;
                if total_dx.abs() > 0.5 || total_dy.abs() > 0.5 {
                    self.doc.move_item(item_id, total_dx, total_dy);
                    out.annotations_changed = true;
                }
            }
        }
        out
    }

    /// Commits an inline text annotation at the recorded anchor position.
    pub(crate) fn commit_text(&mut self, content: &str, dpi_scale: f32) -> bool {
        self.phase = ShotPhase::Annotating;
        let trimmed = content.trim();
        let Some(origin) = self.text_anchor_local.take() else {
            return false;
        };
        self.text_anchor_view = None;
        if trimmed.is_empty() {
            return false;
        }
        let style = build_annotation_style_full(self.style_params(dpi_scale));
        let id = self.doc.push_item(AnnotationItem::Text {
            id: 0,
            origin,
            content: trimmed.to_owned(),
            style,
        });
        self.selected_annotation_id = Some(id);
        true
    }

    /// Returns `true` while dragging an existing annotation item.
    #[inline]
    pub(crate) fn is_dragging_annotation(&self) -> bool {
        matches!(self.pointer_op, PointerOp::MovingAnnotation { .. })
    }

    /// Returns the live selection-local physical bounding rect of the currently selected annotation.
    pub(crate) fn selected_annotation_bounds_local(&self) -> Option<RectF> {
        let id = self.selected_annotation_id?;
        let mut rect = self.doc.item_bounds(id)?;
        if let PointerOp::MovingAnnotation {
            item_id,
            total_dx,
            total_dy,
            ..
        } = self.pointer_op
            && item_id == id
        {
            rect = rect.translated(total_dx, total_dy);
        }
        Some(rect)
    }

    /// Clears stale selection/hover IDs after undo, redo, or clear.
    pub(crate) fn sync_selected_annotation_valid(&mut self) {
        if let Some(id) = self.selected_annotation_id {
            if self.doc.item_by_id(id).is_none() {
                self.selected_annotation_id = None;
            } else {
                self.sync_style_from_selected_annotation(self.active_selection_dpi_scale());
            }
        }
        if let Some(id) = self.hovered_annotation_id
            && !self.doc.items().iter().any(|it| it.id() == id)
        {
            self.hovered_annotation_id = None;
        }
    }

    /// Removes the currently selected annotation, returning `true` when removed.
    pub(crate) fn delete_selected_annotation(&mut self) -> bool {
        let Some(id) = self.selected_annotation_id.take() else {
            return false;
        };
        if self.hovered_annotation_id == Some(id) {
            self.hovered_annotation_id = None;
        }
        self.doc.remove_item(id).is_some()
    }

    /// Nudges the selected annotation (if any) by `(dx, dy)` physical pixels, returning `true`
    /// when an annotation was moved.
    pub(crate) fn nudge_selected_annotation(&mut self, dx: i32, dy: i32) -> bool {
        let Some(id) = self.selected_annotation_id else {
            return false;
        };
        self.doc.move_item(id, dx as f32, dy as f32)
    }

    /// Nudges the active selection rectangle by `(dx, dy)` physical pixels within virtual bounds.
    pub(crate) fn nudge_selection(&mut self, dx: i32, dy: i32) -> bool {
        let Some(sel) = self.selection else {
            return false;
        };
        let next = sel.nudge(dx, dy, self.canvas.bounds());
        if next != sel {
            self.selection = Some(next);
            true
        } else {
            false
        }
    }

    /// Resizes the active selection's south-east edge by `(dw, dh)` physical pixels (`Ctrl+Arrows`).
    pub(crate) fn resize_selection_by_key(&mut self, dw: i32, dh: i32) -> bool {
        let Some(sel) = self.selection else {
            return false;
        };
        let next = sel.resize_edge(
            ResizeEdge::SouthEast,
            dw,
            dh,
            MIN_SELECTION_PX,
            self.canvas.bounds(),
        );
        if next != sel {
            self.selection = Some(next);
            true
        } else {
            false
        }
    }

    /// Returns all committed annotations merged with any active drag draft or live move offset.
    pub(crate) fn render_items_snapshot(&self) -> Vec<AnnotationItem> {
        let mut items = self.doc.items().to_vec();
        if let PointerOp::MovingAnnotation {
            item_id,
            total_dx,
            total_dy,
            ..
        } = self.pointer_op
            && let Some(item) = items.iter_mut().find(|it| it.id() == item_id)
        {
            item.translate(total_dx, total_dy);
        }
        if let Some(draft) = &self.draft_annotation {
            items.push(draft.clone());
        }
        items
    }

    /// Crops the selected region base image and returns `(base_rgba, annotations, selection_rect)`.
    pub(crate) fn extract_selected_base_and_items(
        &self,
    ) -> Option<(RgbaBuffer, Vec<AnnotationItem>, SelectionRect)> {
        let sel = self.selection?;
        let base = self.canvas.crop_rect(&sel)?;
        Some((base, self.doc.items().to_vec(), sel))
    }

    /// Resolves the best-effort source application name for `sel`.
    pub(crate) fn resolve_source_app_for_selection(&self, sel: SelectionRect) -> String {
        if let Some(existing) = self
            .source_app
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return existing.to_owned();
        }
        let cx = sel.left + (sel.width() as i32) / 2;
        let cy = sel.top + (sel.height() as i32) / 2;
        if let Some(win) = find_window_rect_at_point(&self.window_rects, cx, cy) {
            if let Some(app) = resolve_window_app_name(win.hwnd)
                && !app.trim().is_empty()
            {
                return app;
            }
            let title = win.title.trim();
            if !title.is_empty() {
                return title.chars().take(28).collect();
            }
        }
        String::new()
    }

    fn clear_snap(&mut self) {
        self.snap_monitor_hmon = None;
        self.snap_rect_dip = None;
        self.snap_title.clear();
        self.snap_rect_phys = None;
        self.snap_is_uia = false;
        self.snap_hierarchy_count = 0;
        self.snap_hierarchy_label.clear();
    }
}

#[inline]
fn is_valid_selection_size(sel: SelectionRect) -> bool {
    sel.width() >= MIN_SELECTION_PX as u32 && sel.height() >= MIN_SELECTION_PX as u32
}

#[cfg(test)]
mod tests {
    use shell_capture::CapturedMonitor;
    use shell_win32::ScreenRectPx;

    use super::*;

    fn test_canvas() -> VirtualCanvas {
        VirtualCanvas::from_monitors(vec![CapturedMonitor {
            hmonitor: 1,
            origin_x: 0,
            origin_y: 0,
            width: 1280,
            height: 720,
            dpi: 96,
            scale: 1.0,
            is_primary: true,
            image: RgbaBuffer::new_filled(1280, 720, [30, 40, 50, 255]),
        }])
    }

    #[test]
    fn releasing_selection_enters_annotating_for_toolbar_instead_of_auto_finishing() {
        let prefs = NanoShotPreferences {
            finish_on_release: true, // Even legacy true must still show toolbar.
            ..NanoShotPreferences::default()
        };
        let mut st = ShotSessionState::new(
            test_canvas(),
            Vec::new(),
            Arc::new(Mutex::new(Vec::new())),
            prefs,
            None,
            None,
            Vec::new(),
            None,
            None,
            false,
        );
        assert_eq!(st.phase, ShotPhase::Selecting);
        st.on_pointer_down(0, 100.0, 120.0);
        st.on_pointer_move(0, 420.0, 360.0);
        let up = st.on_pointer_up();
        assert!(!up.finish_immediately);
        assert_eq!(st.phase, ShotPhase::Annotating);
        assert!(st.selection.is_some());
    }

    #[test]
    fn esc_finish_active_polyline_commits_segments_and_returns_to_idle() {
        let mut st = ShotSessionState::new(
            test_canvas(),
            Vec::new(),
            Arc::new(Mutex::new(Vec::new())),
            NanoShotPreferences::default(),
            Some(SelectionRect::new(100, 100, 500, 400)),
            None,
            Vec::new(),
            None,
            None,
            false,
        );
        st.active_tool = ShotToolKind::Polyline;
        assert!(st.on_pointer_down(0, 140.0, 140.0));
        assert!(st.is_drawing_polyline());
        let _ = st.on_pointer_move(0, 220.0, 180.0);
        assert!(st.on_pointer_down(0, 220.0, 180.0));
        let _ = st.on_pointer_move(0, 300.0, 240.0);
        assert!(st.on_pointer_down(0, 300.0, 240.0));
        let _ = st.on_pointer_move(0, 340.0, 260.0);

        // First Esc exits polyline drawing cleanly and commits the placed segments.
        assert!(st.finish_active_polyline());
        assert!(!st.is_drawing_polyline());
        assert_eq!(st.doc.items().len(), 1);
        // Second Esc returns false so OverlaySessionHost exits the capture session.
        assert!(!st.finish_active_polyline());
    }

    #[test]
    fn drawn_shapes_can_be_selected_and_dragged_even_with_shape_tool_active() {
        let mut st = ShotSessionState::new(
            test_canvas(),
            Vec::new(),
            Arc::new(Mutex::new(Vec::new())),
            NanoShotPreferences::default(),
            Some(SelectionRect::new(100, 100, 700, 500)),
            None,
            Vec::new(),
            None,
            None,
            false,
        );
        // Draw a rectangle while Rectangle tool is active.
        st.active_tool = ShotToolKind::Rectangle;
        assert!(st.on_pointer_down(0, 150.0, 150.0));
        let _ = st.on_pointer_move(0, 250.0, 230.0);
        let up = st.on_pointer_up();
        assert!(up.annotations_changed);
        assert_eq!(st.doc.items().len(), 1);
        let rect_id = st.selected_annotation_id.expect("rect should be selected");

        // Still on Rectangle tool: clicking the drawn rectangle border grabs & moves it instead of drawing a new one.
        assert!(st.on_pointer_down(0, 200.0, 150.0));
        assert!(st.is_dragging_annotation());
        let mv = st.on_pointer_move(0, 240.0, 180.0);
        assert!(mv.annotations_changed);
        let up2 = st.on_pointer_up();
        assert!(up2.annotations_changed);
        assert_eq!(st.doc.items().len(), 1);
        assert_eq!(st.selected_annotation_id, Some(rect_id));
        if let AnnotationItem::Rectangle { rect, .. } = &st.doc.items()[0] {
            let n = rect.normalized();
            assert!((n.x - 90.0).abs() < 1.0);
            assert!((n.y - 80.0).abs() < 1.0);
        } else {
            panic!("expected rectangle");
        }
    }

    #[test]
    fn pointer_hover_snap_and_resize_work_across_scaled_multi_monitor_without_cloning_canvas() {
        let canvas = VirtualCanvas::from_monitors(vec![
            CapturedMonitor {
                hmonitor: 101,
                origin_x: -1920,
                origin_y: 0,
                width: 1920,
                height: 1080,
                dpi: 96,
                scale: 1.0,
                is_primary: false,
                image: RgbaBuffer::new_filled(1920, 1080, [10, 20, 30, 255]),
            },
            CapturedMonitor {
                hmonitor: 202,
                origin_x: 0,
                origin_y: 0,
                width: 1500,
                height: 900,
                dpi: 144,
                scale: 1.5,
                is_primary: true,
                image: RgbaBuffer::new_filled(1500, 900, [40, 80, 120, 255]),
            },
        ]);
        let ptr_before = canvas.monitors[1].image.pixels.as_ptr();
        let win_rects = vec![VisibleWindowRect {
            hwnd: 55,
            title: "Demo Window".into(),
            rect: ScreenRectPx::new(150, 90, 750, 540),
        }];
        let mut st = ShotSessionState::new(
            canvas,
            win_rects,
            Arc::new(Mutex::new(Vec::new())),
            NanoShotPreferences::default(),
            None,
            None,
            Vec::new(),
            None,
            None,
            false,
        );

        // Hover over monitor 1 (scale 1.5) at DIP (200, 120) -> phys (300, 180) inside Demo Window.
        let mv = st.on_pointer_move(1, 200.0, 120.0);
        assert!(mv.snap_changed);
        assert_eq!(st.snap_monitor_hmon, Some(202));
        assert_eq!(st.snap_rect_phys, Some(SelectionRect::new(150, 90, 750, 540)));
        assert_eq!(st.snap_title, "Demo Window");
        assert!(mv.loupe_sample.is_some());

        // Toggle snap mode refreshes using MonitorGeometry without panicking or losing the hit.
        let _ = st.toggle_snap_mode();
        assert_eq!(st.snap_rect_phys, Some(SelectionRect::new(150, 90, 750, 540)));

        // Click to accept snapped window, then grab its SouthEast handle at DIP (500, 360) to resize.
        st.on_pointer_down(1, 200.0, 120.0);
        let up = st.on_pointer_up();
        assert!(up.selection_changed);
        assert_eq!(st.phase, ShotPhase::Annotating);
        assert_eq!(st.selection, Some(SelectionRect::new(150, 90, 750, 540)));

        // SE handle in DIP is (750/1.5, 540/1.5) = (500.0, 360.0). Drag to (600.0, 420.0) -> phys (900, 630).
        st.on_pointer_down(1, 500.0, 360.0);
        let resize_mv = st.on_pointer_move(1, 600.0, 420.0);
        assert!(resize_mv.selection_changed);
        st.on_pointer_up();
        assert_eq!(st.selection, Some(SelectionRect::new(150, 90, 900, 630)));

        // Out-of-bounds monitor index fails gracefully.
        assert!(!st.on_pointer_down(99, 10.0, 10.0));
        assert_eq!(st.canvas.monitors[1].image.pixels.as_ptr(), ptr_before);
    }
}

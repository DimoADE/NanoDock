//! Secondary editing operations on [`ShotSessionState`]: wheel cycling, progressive step-back,
//! polyline completion, keyboard nudge/resize, text commit, render snapshotting, and export crop.

use shell_capture::{AnnotationItem, RectF, ResizeEdge, RgbaBuffer, SelectionRect};
use shell_win32::{find_window_rect_at_point, resolve_window_app_name};

use crate::ui::{ShotPhase, ShotToolKind};

use super::annotation_draft::{SelectedStyleChange, is_draft_item_meaningful};
use super::capture_bridge::build_annotation_style_full;
use super::session_state::{
    MIN_SELECTION_PX, PointerOp, ShotSessionState, StepBackAction, is_valid_selection_size,
};

impl ShotSessionState {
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
                points.pop();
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

    /// Confirms the currently hovered snapped window rectangle and enters annotation mode.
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

    /// Nudges the selected annotation (if any) by `(dx, dy)` physical pixels.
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
}

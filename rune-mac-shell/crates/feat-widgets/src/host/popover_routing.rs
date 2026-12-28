//! Multi-monitor popover anchoring, per-monitor desktop widget callbacks, and live cross-monitor
//! card drag-and-drop / Smart Stack merge handoff.

use std::sync::{Arc, Mutex};

use shell_compositor::PopoverAnchor;
use shell_ui::{
    MENUBAR_HEIGHT_DIP, PopoverContent, WidgetDevInspectorState, WidgetInspectorTab,
};
use shell_widget_ir::WidgetDevAction;

use crate::ui::{
    DesktopWidgetsCallbacks, ExternalWidgetDragPreview, WidgetCardDragEndCallback,
    WidgetCardDragMoveCallback, WidgetCardDragSettledCallback, WidgetCardDragStartCallback,
    WidgetContextMenuCallback, WidgetMoveCommitCallback,
};

use super::bridge::{WidgetPopoverSource, WidgetUiStage, WidgetsHostBridge};
use super::controller::DesktopWidgetsController;

/// Resolves the best target `HMONITOR` for a menu/popover trigger (`explicit -> active popover -> active focus`).
pub(crate) fn resolve_effective_trigger_monitor_id(
    explicit_monitor_id: Option<isize>,
    bridge: &dyn WidgetsHostBridge,
) -> Option<isize> {
    if let Some(id) = explicit_monitor_id.filter(|&id| id != 0) {
        return Some(id);
    }
    if let Some(id) = bridge.active_popover_monitor_id() {
        return Some(id);
    }
    let focus = bridge.active_focus_monitor();
    (focus != 0).then_some(focus)
}

impl DesktopWidgetsController {
    /// Computes a horizontally centered `BelowMenuBar` anchor on `monitor_id` (falling back to primary).
    pub fn centered_anchor_for_monitor(
        &self,
        monitor_id: Option<isize>,
        panel_w: f32,
    ) -> PopoverAnchor {
        let target = self.monitor_target_for_id(monitor_id);
        let cx = ((target.work_area_dip[2] - panel_w) * 0.5).max(16.0);
        PopoverAnchor::BelowMenuBar {
            anchor_x_dip: cx,
            menubar_height_dip: MENUBAR_HEIGHT_DIP + 24.0,
        }
    }

    /// Resolves which monitor owns `instance_id` (if mounted inside a desktop card).
    pub fn instance_monitor_id(&self, instance_id: u64) -> Option<isize> {
        let pcard = self
            .layout
            .cards
            .iter()
            .find(|c| c.entries.iter().any(|e| e.instance_id == instance_id))?;
        self.card_monitor_id(pcard.card_id)
    }

    /// Updates live cross-monitor preview while dragging desktop card `card_id`.
    /// Returns `true` when the cursor is currently over a DIFFERENT monitor than `card_id`'s owner.
    pub fn handle_card_cross_monitor_drag_move(
        &mut self,
        card_id: u64,
        screen_px_opt: Option<(i32, i32)>,
        bridge: &dyn WidgetsHostBridge,
    ) -> bool {
        let Some((sx, sy)) = screen_px_opt else {
            self.set_active_external_preview(None, None);
            return false;
        };
        let src_mon = self
            .card_monitor_id(card_id)
            .unwrap_or(self.primary_monitor_id);
        let dst_target = self.monitor_target_at_screen_px(sx, sy, bridge);
        if dst_target.monitor_id == src_mon {
            self.set_active_external_preview(None, None);
            return false;
        }
        let Some(card_view) = self.cards.iter().find(|c| c.card_id == card_id).cloned() else {
            self.set_active_external_preview(None, None);
            return false;
        };
        let (widget_id, display_name, tree) = card_view
            .active_entry()
            .map(|e| (e.widget_id.clone(), e.display_name.clone(), e.tree.clone()))
            .unwrap_or_else(|| ("clock_calendar".to_string(), String::new(), None));
        let place = self.compute_external_drop_target_on_monitor(
            &dst_target,
            sx,
            sy,
            card_view.size,
            Some(card_id),
        );
        let preview = ExternalWidgetDragPreview {
            widget_id,
            display_name,
            size: card_view.size,
            tree,
            live_x: place.live_x,
            live_y: place.live_y,
            snapped_x: place.snapped_x,
            snapped_y: place.snapped_y,
            merge_target_card_id: place.merge_target_card_id,
        };
        self.set_active_external_preview(Some(dst_target.monitor_id), Some(preview));
        true
    }

    /// Commits or cancels a cross-monitor desktop card drag on mouse release.
    /// Returns `true` when `card_id` was dropped onto a different monitor and handled here.
    pub fn handle_card_cross_monitor_drag_end(
        &mut self,
        card_id: u64,
        screen_px_opt: Option<(i32, i32)>,
        cancelled: bool,
        bridge: &dyn WidgetsHostBridge,
    ) -> bool {
        self.set_active_external_preview(None, None);
        if cancelled {
            let prev_drag_mon = self.active_drag_monitor_id.take();
            if let Some(mon_id) = prev_drag_mon {
                self.settling_drag_monitors.remove(&mon_id);
                self.sync_single_monitor_surface(mon_id);
            }
            return false;
        }
        let Some((sx, sy)) = screen_px_opt else {
            return false;
        };
        let src_mon = self
            .card_monitor_id(card_id)
            .unwrap_or(self.primary_monitor_id);
        let dst_target = self.monitor_target_at_screen_px(sx, sy, bridge);
        if dst_target.monitor_id == src_mon {
            return false;
        }
        self.active_drag_monitor_id = None;
        self.settling_drag_monitors.remove(&src_mon);
        let Some(card_size) = self
            .layout
            .cards
            .iter()
            .find(|c| c.card_id == card_id)
            .map(|c| c.size)
        else {
            return false;
        };
        let place = self.compute_external_drop_target_on_monitor(
            &dst_target,
            sx,
            sy,
            card_size,
            Some(card_id),
        );
        if let Some(target_id) = place.merge_target_card_id
            && target_id != card_id
        {
            let src_idx = self.layout.cards.iter().position(|c| c.card_id == card_id);
            let dst_idx = self.layout.cards.iter().position(|c| c.card_id == target_id);
            if let (Some(si), Some(di)) = (src_idx, dst_idx)
                && self.layout.cards[si].size == self.layout.cards[di].size
            {
                let moved_card = self.layout.cards.remove(si);
                let new_di = if si < di { di - 1 } else { di };
                self.layout.cards[new_di].smart_rotate_enabled = true;
                self.layout.cards[new_di].entries.extend(moved_card.entries);
                self.rebuild_views_from_layout();
                self.persist_layout();
                self.sync_runtime_summary(bridge);
                self.sync_ui_and_surface();
                return true;
            }
        }

        if let Some(pcard) = self.layout.cards.iter_mut().find(|c| c.card_id == card_id) {
            pcard.monitor_key = dst_target.monitor_key.clone();
            pcard.x_dip = place.snapped_x;
            pcard.y_dip = place.snapped_y;
        }
        self.rebuild_views_from_layout();
        self.persist_layout();
        self.sync_runtime_summary(bridge);
        self.sync_ui_and_surface();
        true
    }
}

/// Wires pointer drag (including cross-monitor drag handoff), Smart Stack paging, monitor-aware
/// context menus, and Dev Mode callbacks for a specific display (`surface_monitor_id`).
pub fn build_desktop_widgets_callbacks_for_monitor(
    surface_monitor_id: Option<isize>,
    bridge: Arc<dyn WidgetsHostBridge>,
    controller: Arc<Mutex<DesktopWidgetsController>>,
) -> DesktopWidgetsCallbacks {
    let ctrl_node = Arc::clone(&controller);
    let b_node = Arc::clone(&bridge);
    let on_node_action = Some(Arc::new(move |token| {
        let _stage = b_node.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        if let Ok(ctrl) = ctrl_node.lock() {
            ctrl.invoke_callback(token);
        }
    }) as Arc<dyn Fn(shell_widget_ir::CallbackToken) + Send + Sync>);

    let ctrl_page = Arc::clone(&controller);
    let b_page = Arc::clone(&bridge);
    let on_select_stack_page = Some(Arc::new(move |card_id, page_idx| {
        let _stage = b_page.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        if let Ok(mut ctrl) = ctrl_page.lock() {
            ctrl.select_stack_page(card_id, page_idx);
        }
    }) as Arc<dyn Fn(u64, usize) + Send + Sync>);

    let ctrl_drag_start = Arc::clone(&controller);
    let b_drag_start = Arc::clone(&bridge);
    let on_card_drag_start = Some(Arc::new(move |card_id| {
        let _stage = b_drag_start.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        if let Ok(mut ctrl) = ctrl_drag_start.lock() {
            ctrl.handle_card_drag_start(card_id);
        }
    }) as WidgetCardDragStartCallback);

    let ctrl_drag_settled = Arc::clone(&controller);
    let b_drag_settled = Arc::clone(&bridge);
    let on_card_drag_settled = Some(Arc::new(move || {
        let _stage = b_drag_settled.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        if let Ok(mut ctrl) = ctrl_drag_settled.lock() {
            ctrl.handle_card_drag_settled(surface_monitor_id);
        }
    }) as WidgetCardDragSettledCallback);

    let ctrl_move = Arc::clone(&controller);
    let b_move = Arc::clone(&bridge);
    let on_commit_card_move = Some(Arc::new(move |card_id, x, y, merge_target| {
        let _stage = b_move.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        if let Ok(mut ctrl) = ctrl_move.lock() {
            ctrl.commit_card_move(card_id, x, y, merge_target);
        }
    }) as WidgetMoveCommitCallback);

    let ctrl_drag_mv = Arc::clone(&controller);
    let b_drag_mv = Arc::clone(&bridge);
    let on_card_drag_move = Some(Arc::new(move |card_id, screen_px| {
        let _stage = b_drag_mv.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        ctrl_drag_mv
            .lock()
            .map(|mut ctrl| {
                ctrl.handle_card_cross_monitor_drag_move(card_id, screen_px, b_drag_mv.as_ref())
            })
            .unwrap_or(false)
    }) as WidgetCardDragMoveCallback);

    let ctrl_drag_end = Arc::clone(&controller);
    let b_drag_end = Arc::clone(&bridge);
    let on_card_drag_end = Some(Arc::new(move |card_id, screen_px, cancelled| {
        let _stage = b_drag_end.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        ctrl_drag_end
            .lock()
            .map(|mut ctrl| {
                ctrl.handle_card_cross_monitor_drag_end(
                    card_id,
                    screen_px,
                    cancelled,
                    b_drag_end.as_ref(),
                )
            })
            .unwrap_or(false)
    }) as WidgetCardDragEndCallback);

    let ctrl_ctx = Arc::clone(&controller);
    let b_ctx = Arc::clone(&bridge);
    let on_open_context_menu = Some(Arc::new(move |card_id, x_dip: f32, y_dip: f32| {
        let _stage = b_ctx.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        let locale = b_ctx.locale();
        let payload = ctrl_ctx.lock().ok().and_then(|c| {
            let mon_id = surface_monitor_id.or_else(|| c.card_monitor_id(card_id));
            c.build_context_menu_for_card(card_id, locale)
                .map(|content| (content, mon_id))
        });
        if let Some((content, mon_id)) = payload {
            let anchor = PopoverAnchor::BelowMenuBar {
                anchor_x_dip: x_dip.max(8.0),
                menubar_height_dip: y_dip.max(MENUBAR_HEIGHT_DIP),
            };
            b_ctx.show_popover_on_monitor(
                WidgetPopoverSource::WidgetCardMenu(card_id),
                anchor,
                mon_id,
                content,
                false,
            );
        }
    }) as WidgetContextMenuCallback);

    let ctrl_insp = Arc::clone(&controller);
    let b_insp = Arc::clone(&bridge);
    let on_open_inspector = Some(Arc::new(move |inst_id: u64| {
        let _stage = b_insp.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        let payload = ctrl_insp.lock().ok().and_then(|c| {
            let mon_id = surface_monitor_id.or_else(|| c.instance_monitor_id(inst_id));
            c.dev_snapshot_for(inst_id).map(|snap| {
                (
                    snap,
                    c.wireframe_on,
                    c.centered_anchor_for_monitor(mon_id, 440.0),
                    mon_id,
                )
            })
        });
        if let Some((snapshot, wireframe_on, anchor, mon_id)) = payload {
            let content = PopoverContent::WidgetInspector(WidgetDevInspectorState {
                snapshot,
                active_tab: WidgetInspectorTab::Diagnostics,
                wireframe_on,
                locale: b_insp.locale(),
            });
            b_insp.show_popover_on_monitor(
                WidgetPopoverSource::WidgetInspector(inst_id),
                anchor,
                mon_id,
                content,
                false,
            );
        }
    }) as Arc<dyn Fn(u64) + Send + Sync>);

    let ctrl_retry = controller;
    let b_retry = bridge;
    let on_retry_instance = Some(Arc::new(move |inst_id: u64| {
        let _stage = b_retry.enter_ui_stage(WidgetUiStage::WindowLifecycle);
        if let Ok(mut ctrl) = ctrl_retry.lock() {
            ctrl.apply_dev_action(WidgetDevAction::ReloadScript(inst_id), b_retry.as_ref());
        }
    }) as Arc<dyn Fn(u64) + Send + Sync>);

    DesktopWidgetsCallbacks {
        on_node_action,
        on_select_stack_page,
        on_card_drag_start,
        on_card_drag_settled,
        on_commit_card_move,
        on_card_drag_move,
        on_card_drag_end,
        on_open_context_menu,
        on_open_inspector,
        on_retry_instance,
    }
}

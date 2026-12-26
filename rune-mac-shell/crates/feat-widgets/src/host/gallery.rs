//! Widget Gallery snapshot construction, atomic draft commit, and NanoIsland studio action
//! routing decoupled through [`WidgetsHostBridge`].

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use nano_i18n::{AppUserError, UiLocale};
use shell_ui::popover::gallery_island::{
    GalleryIslandAction, GalleryIslandCallback, GalleryIslandSettings, GalleryIslandState,
};
use shell_ui::popover::gallery_window::{Draft, Gallery, Item};
use shell_widgets::{WidgetCommand, WidgetMountSpec};

use crate::ui::{CardRectDip, resolve_non_overlapping_position};

use super::bridge::WidgetsHostBridge;
use super::controller::DesktopWidgetsController;
use super::island_bridge::apply_gallery_island_update;
use super::layout_store::{
    PersistedAccessorySlot, PersistedWidgetCard, PersistedWidgetItem, WidgetsLayoutFile,
    save_layout_atomic, script_path_for,
};
use super::monitor_surfaces::WidgetMonitorTarget;

impl DesktopWidgetsController {
    fn sync_visible_gallery_island_state(
        &self,
        bridge: &Arc<dyn WidgetsHostBridge>,
        select_mode: impl FnOnce(&mut Gallery) + Send + 'static,
    ) {
        let font = bridge.ui_font_family();
        let tiled_sidebar = bridge.tiled_sidebar();
        let island_settings = bridge.island_preferences();
        let mail_accounts = bridge.island_mail_account_summaries();
        let calendar_accounts = bridge.island_calendar_account_summaries();
        let ai_accounts = bridge.island_ai_account_summaries();
        let weak_bridge = Arc::downgrade(bridge);
        let weak_ctrl = Weak::clone(&self.self_weak);
        bridge.update_gallery_window(Box::new(move |s, tx| {
            tx.set_font_families(font, "Consolas");
            s.tiled_sidebar = tiled_sidebar;
            s.island_studio.sync_committed_settings(island_settings);
            s.island_studio.mail_accounts = mail_accounts;
            s.island_studio.calendar_accounts = calendar_accounts;
            s.island_studio.ai_accounts = ai_accounts;
            if s.island_studio.on_action.is_none()
                && let Some(b_ref) = weak_bridge.upgrade()
            {
                s.island_studio.on_action =
                    Some(build_island_action_callback(&b_ref, Weak::clone(&weak_ctrl)));
            }
            select_mode(s);
            tx.wake_after(Duration::ZERO);
        }));
    }

    /// Opens the dedicated Widget Gallery window on the Desktop or Notification Center tab.
    pub fn open_gallery(&self, bridge: &Arc<dyn WidgetsHostBridge>, nc: bool) {
        if !bridge.has_dedicated_gallery_window() {
            return;
        }
        let font = bridge.ui_font_family();
        if bridge.is_gallery_window_visible() {
            self.sync_visible_gallery_island_state(bridge, move |s| s.select(nc, None));
        } else {
            let snapshot = self.gallery_snapshot(bridge, nc);
            bridge.update_gallery_window(Box::new(move |s, tx| {
                tx.set_font_families(font, "Consolas");
                *s = snapshot;
                tx.wake_after(Duration::ZERO);
            }));
        }
        bridge.present_gallery_window();
    }

    /// Opens the Widget Gallery directly on the Workshop / DIY Studio tab.
    pub fn open_gallery_workshop(&self, bridge: &Arc<dyn WidgetsHostBridge>) {
        if !bridge.has_dedicated_gallery_window() {
            return;
        }
        let font = bridge.ui_font_family();
        if bridge.is_gallery_window_visible() {
            self.sync_visible_gallery_island_state(bridge, |s| s.select_workshop());
        } else {
            let mut snapshot = self.gallery_snapshot(bridge, false);
            snapshot.select_workshop();
            bridge.update_gallery_window(Box::new(move |s, tx| {
                tx.set_font_families(font, "Consolas");
                *s = snapshot;
                tx.wake_after(Duration::ZERO);
            }));
        }
        bridge.present_gallery_window();
    }

    /// Opens the Widget Gallery directly on the NanoIsland WYSIWYG configuration studio tab.
    pub fn open_gallery_island(&self, bridge: &Arc<dyn WidgetsHostBridge>) {
        self.open_gallery_island_page(bridge, None);
    }

    /// Opens the Widget Gallery directly on the NanoIsland studio tab, optionally pre-selecting
    /// the configuration form for a specific island page (e.g. `"__mail__"`, `"__ai_quota__"`).
    pub fn open_gallery_island_page(
        &self,
        bridge: &Arc<dyn WidgetsHostBridge>,
        page_id: Option<&str>,
    ) {
        if !bridge.has_dedicated_gallery_window() {
            return;
        }
        let target_cat = page_id
            .and_then(shell_ui::popover::gallery_island_catalog::IslandCatalogCategory::from_page_id);
        let font = bridge.ui_font_family();
        if bridge.is_gallery_window_visible() {
            self.sync_visible_gallery_island_state(bridge, move |s| {
                s.select_island();
                if let Some(cat) = target_cat {
                    s.island_studio.selected_category = Some(cat);
                }
            });
        } else {
            let mut snapshot = self.gallery_snapshot(bridge, false);
            snapshot.select_island();
            if let Some(cat) = target_cat {
                snapshot.island_studio.selected_category = Some(cat);
            }
            bridge.update_gallery_window(Box::new(move |s, tx| {
                tx.set_font_families(font, "Consolas");
                *s = snapshot;
                tx.wake_after(Duration::ZERO);
            }));
        }
        bridge.present_gallery_window();
    }

    /// Builds a complete [`Gallery`] window snapshot bound to `bridge`.
    pub fn gallery_snapshot(&self, bridge: &Arc<dyn WidgetsHostBridge>, nc: bool) -> Gallery {
        let locale = bridge.locale();
        let target = self.monitor_target_for_id(Some(self.last_active_widget_monitor_id));
        let hidden = bridge.hidden_notification_widgets();
        let style = bridge.surface_style();
        let mut gallery = Gallery {
            locale,
            dark: bridge.effective_dark_theme(),
            reduced: bridge.effective_reduce_transparency(),
            tiled_sidebar: bridge.tiled_sidebar(),
            blur_percent: style.blur_percent,
            glass_tinted: style.glass_tinted,
            frosted: style.mode == shell_ui::GlobalMaterialMode::Frosted,
            notifications: nc,
            templates: self.collect_templates(locale),
            island_studio: self.build_island_studio_state(bridge),
            workshop: self.build_workshop_state(bridge),
            ..Default::default()
        };
        gallery.draft.desktop_style = self.layout.desktop_card_style;
        gallery.draft.nc_style = self.layout.nc_card_style;
        for t in &gallery.templates {
            for &size in &t.supported_sizes {
                if let Some(tree) = self.evaluate_preview_tree(&t.widget_id, size, locale) {
                    gallery.trees.insert((t.widget_id.clone(), size), tree);
                }
            }
        }
        for card in &self.cards {
            if self.card_monitor_id(card.card_id) != Some(target.monitor_id) {
                continue;
            }
            let Some(item) = card.active_entry().or_else(|| card.entries.first()) else {
                continue;
            };
            gallery.draft.desktop.push(Item {
                existing: Some(card.card_id),
                widget: item.widget_id.clone(),
                size: card.size,
                name: item.display_name.clone(),
            });
            if let Some(tree) = &item.tree {
                gallery
                    .live_trees
                    .insert((false, card.card_id), tree.clone());
            }
        }
        for (slot, item) in self
            .layout
            .accessory_slots
            .iter()
            .zip(&self.accessory_items)
        {
            if hidden.contains(&item.widget_id) {
                continue;
            }
            gallery.draft.accessories.push(Item {
                existing: Some(item.instance_id),
                widget: item.widget_id.clone(),
                size: slot.size,
                name: item.display_name.clone(),
            });
            if let Some(tree) = &item.tree {
                gallery
                    .live_trees
                    .insert((true, item.instance_id), tree.clone());
            }
        }
        gallery.notices = bridge.recent_notification_summaries(3);
        let base = gallery.draft.clone();
        let weak_bridge = Arc::downgrade(bridge);
        let weak_ctrl = Weak::clone(&self.self_weak);
        gallery.save = Some(Arc::new(move |draft| {
            let b = weak_bridge
                .upgrade()
                .ok_or_else(|| AppUserError::WorkshopRuntimeClosed.localize(locale))?;
            let widgets = weak_ctrl.upgrade().ok_or_else(|| {
                AppUserError::WorkshopControllerUninitialized.localize(b.locale())
            })?;
            commit_gallery_unlocked(&widgets, &base, draft, &target, b.as_ref())?;
            b.refresh_settings_window();
            Ok(())
        }));
        gallery
    }

    fn prepare_gallery_commit(
        &mut self,
        base: &Draft,
        draft: &Draft,
        target: &WidgetMonitorTarget,
        bridge: &dyn WidgetsHostBridge,
    ) -> Result<Option<PreparedGalleryCommit>, String> {
        if base == draft {
            return Ok(None);
        }
        let locale = bridge.locale();
        let old_hidden = bridge.hidden_notification_widgets();
        let mut next_hidden = old_hidden.clone();
        let mut next = self.layout.clone();
        next.desktop_card_style = draft.desktop_style;
        next.nc_card_style = draft.nc_style;

        if base.desktop != draft.desktop {
            let live = self
                .cards
                .iter()
                .filter(|card| self.card_monitor_id(card.card_id) == Some(target.monitor_id))
                .map(|c| c.card_id)
                .collect::<Vec<_>>();
            if live
                != base
                    .desktop
                    .iter()
                    .filter_map(|item| item.existing)
                    .collect::<Vec<_>>()
            {
                return Err(AppUserError::WidgetDesktopLayoutChanged.localize(locale));
            }
            let updated = self.monitor_target_for_id(Some(target.monitor_id));
            if updated.monitor_id != target.monitor_id {
                return Err(AppUserError::WidgetMonitorDisconnected.localize(locale));
            }
            let packed = self.pack_desktop(&draft.desktop, &updated, locale)?;
            next.cards.retain(|card| !live.contains(&card.card_id));
            next.cards.extend(packed);
            if !draft.desktop.is_empty() {
                next.show_desktop_widgets = true;
            }
        }
        if base.accessories != draft.accessories {
            let live = self
                .layout
                .accessory_slots
                .iter()
                .filter(|slot| !old_hidden.contains(&slot.widget_id))
                .map(|s| s.instance_id);
            if !live.eq(base.accessories.iter().filter_map(|item| item.existing)) {
                return Err(AppUserError::WidgetNotificationLayoutChanged.localize(locale));
            }
            next.accessory_slots.clear();
            for item in &draft.accessories {
                let slot = if let Some(id) = item.existing {
                    self.layout
                        .accessory_slots
                        .iter()
                        .find(|s| s.instance_id == id)
                        .cloned()
                        .ok_or_else(|| AppUserError::WidgetAlreadyRemoved.localize(locale))?
                } else {
                    PersistedAccessorySlot {
                        instance_id: self.alloc_id(),
                        widget_id: item.widget.clone(),
                        size: item.size,
                        settings: BTreeMap::new(),
                    }
                };
                next.accessory_slots.push(slot);
            }
            next_hidden.retain(|id| !draft.accessories.iter().any(|v| &v.widget == id));
            next.accessory_slots.extend(
                self.layout
                    .accessory_slots
                    .iter()
                    .filter(|s| next_hidden.contains(&s.widget_id))
                    .cloned(),
            );
        }

        let hidden_update = (next_hidden != old_hidden).then_some((old_hidden, next_hidden));
        Ok(Some(PreparedGalleryCommit {
            layout_path: self.layout_path.clone(),
            next_layout: next,
            hidden_update,
        }))
    }

    fn pack_desktop(
        &mut self,
        items: &[Item],
        target: &WidgetMonitorTarget,
        locale: UiLocale,
    ) -> Result<Vec<PersistedWidgetCard>, String> {
        let mut occupied = Vec::new();
        let mut result = Vec::new();
        for item in items {
            let (x, y) = resolve_non_overlapping_position(
                24.0,
                44.0,
                item.size,
                &occupied,
                target.work_area_dip,
            );
            let (w, h) = item.size.dimensions_dip();
            let rect = CardRectDip { x, y, w, h };
            if occupied.iter().any(|other| rect.overlap_ratio(*other) > 0.0)
                || x + w > target.work_area_dip[0] + target.work_area_dip[2] + 1.0
                || y + h > target.work_area_dip[1] + target.work_area_dip[3] + 1.0
            {
                return Err(AppUserError::WidgetDesktopSpaceInsufficient.localize(locale));
            }
            occupied.push(rect);
            let mut card = if let Some(id) = item.existing {
                self.layout
                    .cards
                    .iter()
                    .find(|c| c.card_id == id)
                    .cloned()
                    .ok_or_else(|| AppUserError::WidgetAlreadyRemoved.localize(locale))?
            } else {
                PersistedWidgetCard {
                    card_id: self.alloc_id(),
                    x_dip: x,
                    y_dip: y,
                    size: item.size,
                    monitor_key: target.monitor_key.clone(),
                    mode_override: None,
                    smart_rotate_enabled: false,
                    active_index: 0,
                    entries: vec![PersistedWidgetItem {
                        instance_id: self.alloc_id(),
                        widget_id: item.widget.clone(),
                        enabled: true,
                        settings: BTreeMap::new(),
                    }],
                }
            };
            card.x_dip = x;
            card.y_dip = y;
            result.push(card);
        }
        Ok(result)
    }

    fn apply_gallery(&mut self, next: WidgetsLayoutFile, bridge: &dyn WidgetsHostBridge) -> bool {
        if let Some(handle) = &self.runtime_handle {
            let old = instances(&self.layout);
            let new = instances(&next);
            for &id in old.difference(&new) {
                handle.send(WidgetCommand::Unmount(id));
            }
            for card in &next.cards {
                for entry in &card.entries {
                    if !old.contains(&entry.instance_id) {
                        handle.send(WidgetCommand::Mount(WidgetMountSpec {
                            instance_id: entry.instance_id,
                            widget_id: entry.widget_id.clone(),
                            script_path: script_path_for(&self.scripts_dir, &entry.widget_id),
                            size: card.size,
                            settings: entry.settings.clone(),
                        }));
                    }
                }
            }
            for slot in &next.accessory_slots {
                if !old.contains(&slot.instance_id) {
                    handle.send(WidgetCommand::Mount(WidgetMountSpec {
                        instance_id: slot.instance_id,
                        widget_id: slot.widget_id.clone(),
                        script_path: script_path_for(&self.scripts_dir, &slot.widget_id),
                        size: slot.size,
                        settings: slot.settings.clone(),
                    }));
                }
            }
        }
        self.layout = next;
        self.rebuild_views_from_layout();
        self.sync_active_worker_instances(bridge.is_notification_center_open());
        self.sync_runtime_summary(bridge);
        self.sync_ui_and_surface();
        bridge.is_notification_center_open()
    }

    fn build_island_studio_state(&self, bridge: &Arc<dyn WidgetsHostBridge>) -> GalleryIslandState {
        let settings = bridge.island_preferences();
        let on_action = build_island_action_callback(bridge, Weak::clone(&self.self_weak));
        let mut studio = GalleryIslandState {
            committed_settings: settings.clone(),
            settings,
            mail_accounts: bridge.island_mail_account_summaries(),
            calendar_accounts: bridge.island_calendar_account_summaries(),
            ai_accounts: bridge.island_ai_account_summaries(),
            on_action: Some(on_action),
            ..Default::default()
        };
        studio.sync_live_island_appearance(
            bridge.locale(),
            bridge.effective_dark_theme(),
            bridge.effective_reduce_transparency(),
            bridge.surface_style().blur_percent,
        );
        studio
    }
}

struct PreparedGalleryCommit {
    layout_path: PathBuf,
    next_layout: WidgetsLayoutFile,
    hidden_update: Option<(Vec<String>, Vec<String>)>,
}

/// Two-phase gallery draft commit that strictly drops the [`DesktopWidgetsController`] mutex
/// before invoking `commit_hidden_notification_widgets` / `rollback_hidden_notification_widgets`
/// so synchronous `commit_settings -> broadcast_settings -> WidgetsFeature::on_settings_changed`
/// callbacks can never re-enter a held lock.
fn commit_gallery_unlocked(
    widgets: &Arc<Mutex<DesktopWidgetsController>>,
    base: &Draft,
    draft: &Draft,
    target: &WidgetMonitorTarget,
    bridge: &dyn WidgetsHostBridge,
) -> Result<(), String> {
    let prepared = {
        let mut ctrl = widgets.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.prepare_gallery_commit(base, draft, target, bridge)?
    };
    let Some(prepared) = prepared else {
        return Ok(());
    };
    let prev_hidden = if let Some((_old_hidden, next_hidden)) = prepared.hidden_update {
        Some(bridge.commit_hidden_notification_widgets(next_hidden)?)
    } else {
        None
    };
    if let Err(err) = save_layout_atomic(&prepared.layout_path, &prepared.next_layout) {
        if let Some(prev) = prev_hidden {
            bridge
                .rollback_hidden_notification_widgets(prev)
                .map_err(|e| format!("{err} · {e}"))?;
        }
        return Err(err.to_string());
    }
    let should_refresh_nc = {
        let mut ctrl = widgets.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.apply_gallery(prepared.next_layout, bridge)
    };
    if should_refresh_nc {
        bridge.refresh_notification_center();
    }
    Ok(())
}

fn build_island_action_callback(
    bridge: &Arc<dyn WidgetsHostBridge>,
    weak_ctrl: Weak<std::sync::Mutex<DesktopWidgetsController>>,
) -> GalleryIslandCallback {
    let weak = Arc::downgrade(bridge);
    let save_tx = if bridge.is_headless() {
        None
    } else {
        let (tx, rx) = std::sync::mpsc::channel::<GalleryIslandSettings>();
        let worker_bridge = weak.clone();
        let _ = std::thread::Builder::new()
            .name("gallery-island-prefs".into())
            .spawn(move || {
                while let Ok(mut next) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        next = newer;
                    }
                    let Some(b) = worker_bridge.upgrade() else {
                        break;
                    };
                    apply_gallery_island_update(b.as_ref(), next);
                }
            });
        Some(tx)
    };
    Arc::new(move |action: GalleryIslandAction| {
        let Some(b) = weak.upgrade() else {
            return;
        };
        match action {
            GalleryIslandAction::Update(next) => {
                if let Some(tx) = &save_tx {
                    let _ = tx.send(next);
                } else {
                    apply_gallery_island_update(b.as_ref(), next);
                }
            }
            GalleryIslandAction::RecallAllDetached => {
                let detached_ids: Vec<String> = b
                    .island_preferences()
                    .detached_plugins
                    .into_iter()
                    .map(|slot| slot.widget_id)
                    .filter(|id| !id.is_empty() && !shell_win32::is_builtin_island_page_id(id))
                    .collect();
                b.recall_all_detached_islands();
                if let Some(ctrl_arc) = weak_ctrl.upgrade()
                    && let Ok(mut ctrl) = ctrl_arc.lock()
                {
                    ctrl.sync_island_plugin_mounts_from_bridge(b.as_ref());
                }
                if b.has_dedicated_gallery_window() {
                    b.update_gallery_window(Box::new(move |s, tx| {
                        s.island_studio.settings.detached_plugins.clear();
                        for id in detached_ids {
                            if !s
                                .island_studio
                                .settings
                                .mounted_plugins
                                .iter()
                                .any(|m| m.eq_ignore_ascii_case(&id))
                            {
                                s.island_studio.settings.mounted_plugins.push(id);
                            }
                        }
                        tx.wake_after(Duration::ZERO);
                    }));
                }
            }
            GalleryIslandAction::OpenIslandWorkshop => {
                if let Some(ctrl_arc) = weak_ctrl.upgrade()
                    && let Ok(ctrl) = ctrl_arc.lock()
                {
                    ctrl.open_gallery_workshop(&b);
                }
            }
            GalleryIslandAction::OpenIslandSettings => {
                b.open_settings_page(shell_ui::settings_window::PAGE_ISLAND_GENERAL);
            }
            GalleryIslandAction::OpenExternalUrl(url) => {
                let trimmed = url.trim();
                if trimmed
                    .get(..8)
                    .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
                    && !b.is_headless()
                {
                    let _ = shell_win32::open_path_safely(std::path::Path::new(trimmed));
                }
            }
            account_action => {
                dispatch_gallery_island_account_action(b, account_action);
            }
        }
    })
}

fn push_gallery_island_accounts_feedback(
    bridge: &dyn WidgetsHostBridge,
    feedback: Option<String>,
) {
    let mail_accounts = bridge.island_mail_account_summaries();
    let calendar_accounts = bridge.island_calendar_account_summaries();
    let ai_accounts = bridge.island_ai_account_summaries();
    if bridge.has_dedicated_gallery_window() {
        bridge.update_gallery_window(Box::new(move |s, tx| {
            s.island_studio.mail_accounts = mail_accounts;
            s.island_studio.calendar_accounts = calendar_accounts;
            s.island_studio.ai_accounts = ai_accounts;
            s.island_studio.account_feedback = feedback;
            tx.wake_after(Duration::ZERO);
        }));
    }
}

fn dispatch_gallery_island_account_action(
    bridge: Arc<dyn WidgetsHostBridge>,
    action: GalleryIslandAction,
) {
    let is_headless = bridge.is_headless();
    let run = move || {
        let feedback = bridge.dispatch_island_account_action(action);
        push_gallery_island_accounts_feedback(bridge.as_ref(), feedback);
    };
    if is_headless {
        run();
    } else {
        let _ = std::thread::Builder::new()
            .name("gallery-island-acct".into())
            .spawn(run);
    }
}

fn instances(layout: &WidgetsLayoutFile) -> HashSet<u64> {
    layout
        .cards
        .iter()
        .flat_map(|c| c.entries.iter().map(|i| i.instance_id))
        .chain(layout.accessory_slots.iter().map(|s| s.instance_id))
        .collect()
}

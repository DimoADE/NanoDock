//! Library editing keeps the staged order separate from mounted instances.
use super::{
    DesktopWidgetsController,
    layout_store::{
        PersistedAccessorySlot, PersistedWidgetCard, PersistedWidgetItem, WidgetsLayoutFile,
        save_layout_atomic, script_path_for,
    },
    monitor_surfaces::WidgetMonitorTarget,
};
use crate::state::ShellRuntime;
use shell_ui::{
    popover::{
        gallery_island::{GalleryIslandAction, GalleryIslandSettings, GalleryIslandState},
        gallery_window::{Draft, Gallery, Item},
    },
    widget_renderer::{CardRectDip, resolve_non_overlapping_position},
};
use shell_widgets::{WidgetCommand, WidgetMountSpec};
use shell_win32::NanoIslandPreferences;
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

impl DesktopWidgetsController {
    pub fn open_gallery(&self, rt: &Arc<ShellRuntime>, nc: bool) {
        let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) else {
            return;
        };
        if handle.is_visible() {
            let tiled_sidebar = rt
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .tiled_sidebar;
            handle.update(move |s, _| {
                s.tiled_sidebar = tiled_sidebar;
                s.select(nc, None);
            });
        } else {
            let snapshot = self.gallery_snapshot(rt, nc);
            handle.update(move |s, _| *s = snapshot);
        }
        crate::state::window_focus::present_own_app_window(handle, shell_win32::OWN_APP_ID_WIDGETS);
    }

    /// Opens the Widget Gallery directly on the Workshop / DIY Studio tab (e.g. from NanoIsland).
    pub fn open_gallery_workshop(&self, rt: &Arc<ShellRuntime>) {
        let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) else {
            return;
        };
        if handle.is_visible() {
            let tiled_sidebar = rt
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .tiled_sidebar;
            handle.update(move |s, _| {
                s.tiled_sidebar = tiled_sidebar;
                s.select_workshop();
            });
        } else {
            let mut snapshot = self.gallery_snapshot(rt, false);
            snapshot.select_workshop();
            handle.update(move |s, _| *s = snapshot);
        }
        crate::state::window_focus::present_own_app_window(handle, shell_win32::OWN_APP_ID_WIDGETS);
    }

    /// Opens the Widget Gallery directly on the NanoIsland WYSIWYG configuration studio tab.
    pub fn open_gallery_island(&self, rt: &Arc<ShellRuntime>) {
        let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) else {
            return;
        };
        if handle.is_visible() {
            let (tiled_sidebar, island_settings) = {
                let store = rt
                    .settings_store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let prefs = &store.settings().preferences;
                (
                    prefs.tiled_sidebar,
                    island_prefs_to_gallery_settings(&prefs.island),
                )
            };
            handle.update(move |s, _| {
                s.tiled_sidebar = tiled_sidebar;
                s.island_studio.settings = island_settings;
                s.select_island();
            });
        } else {
            let mut snapshot = self.gallery_snapshot(rt, false);
            snapshot.select_island();
            handle.update(move |s, _| *s = snapshot);
        }
        crate::state::window_focus::present_own_app_window(handle, shell_win32::OWN_APP_ID_WIDGETS);
    }

    pub fn gallery_snapshot(&self, rt: &Arc<ShellRuntime>, nc: bool) -> Gallery {
        let locale = rt.locale();
        let target = self.monitor_target_for_id(Some(self.last_active_widget_monitor_id));
        let (hidden, blur_percent, glass_tinted, frosted, tiled_sidebar) = {
            let store = rt
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let cfg = store.settings();
            (
                cfg.hidden_notification_widgets.clone(),
                cfg.preferences.blur,
                cfg.glass_style == shell_win32::dock_store::GlassStyle::Tinted,
                cfg.preferences.frosted,
                cfg.preferences.tiled_sidebar,
            )
        };
        let mut gallery = Gallery {
            locale,
            dark: rt.effective_dark_theme(),
            reduced: rt.effective_reduce_transparency(),
            tiled_sidebar,
            blur_percent,
            glass_tinted,
            frosted,
            notifications: nc,
            templates: self.collect_templates(locale),
            island_studio: self.build_island_studio_state(rt),
            workshop: self.build_workshop_state(rt),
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
        gallery.notices = rt
            .last_notifications
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .iter()
            .take(3)
            .map(|n| (n.app_name.clone(), n.title.clone()))
            .collect();
        let base = gallery.draft.clone();
        let weak = Arc::downgrade(rt);
        gallery.save = Some(Arc::new(move |draft| {
            let rt = weak.upgrade().ok_or("NanoDock")?;
            let widgets = super::resolve_widgets_controller(&rt).ok_or("Widgets")?;
            {
                let mut ctrl = widgets.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.commit_gallery(&base, draft, &target, &rt)?;
            }
            rt.refresh_settings_window();
            Ok(())
        }));
        gallery
    }

    fn commit_gallery(
        &mut self,
        base: &Draft,
        draft: &Draft,
        target: &WidgetMonitorTarget,
        rt: &ShellRuntime,
    ) -> Result<(), String> {
        if base == draft {
            return Ok(());
        }
        let mut settings = rt.settings_store.lock().unwrap_or_else(|e| e.into_inner());
        let old = settings.settings().clone();
        let mut cfg = old.clone();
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
                return Err("桌面布局已改变，请重新打开小组件库".into());
            }
            let updated = self.monitor_target_for_id(Some(target.monitor_id));
            if updated.monitor_id != target.monitor_id {
                return Err("显示器已断开".into());
            }
            let packed = self.pack_desktop(&draft.desktop, &updated)?;
            next.cards.retain(|card| !live.contains(&card.card_id));
            next.cards.extend(packed);
            if !draft.desktop.is_empty() {
                next.show_desktop_widgets = true;
            }
        }
        if base.accessories != draft.accessories {
            let hidden = &old.hidden_notification_widgets;
            let live = self
                .layout
                .accessory_slots
                .iter()
                .filter(|slot| !hidden.contains(&slot.widget_id))
                .map(|s| s.instance_id);
            if !live.eq(base.accessories.iter().filter_map(|item| item.existing)) {
                return Err("通知中心布局已改变，请重新打开小组件库".into());
            }
            next.accessory_slots.clear();
            for item in &draft.accessories {
                let slot = if let Some(id) = item.existing {
                    self.layout
                        .accessory_slots
                        .iter()
                        .find(|s| s.instance_id == id)
                        .cloned()
                        .ok_or("小组件已移除")?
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
            cfg.hidden_notification_widgets
                .retain(|id| !draft.accessories.iter().any(|v| &v.widget == id));
            next.accessory_slots.extend(
                self.layout
                    .accessory_slots
                    .iter()
                    .filter(|s| cfg.hidden_notification_widgets.contains(&s.widget_id))
                    .cloned(),
            );
        }
        let changed = cfg != old;
        if changed {
            settings.update(cfg).map_err(|e| e.to_string())?;
        }
        if let Err(err) = save_layout_atomic(&self.layout_path, &next) {
            if changed {
                settings.update(old).map_err(|e| format!("{err} · {e}"))?;
            }
            return Err(err.to_string());
        }
        drop(settings);
        if changed {
            rt.record_self_settings_write();
        }
        self.apply_gallery(next, rt);
        Ok(())
    }

    fn pack_desktop(
        &mut self,
        items: &[Item],
        target: &WidgetMonitorTarget,
    ) -> Result<Vec<PersistedWidgetCard>, String> {
        let mut occupied = Vec::new();
        let mut result = Vec::new();
        for item in items {
            let (x, y) = resolve_non_overlapping_position(
                24.,
                44.,
                item.size,
                &occupied,
                target.work_area_dip,
            );
            let (w, h) = item.size.dimensions_dip();
            let rect = CardRectDip { x, y, w, h };
            if occupied.iter().any(|other| rect.overlap_ratio(*other) > 0.)
                || x + w > target.work_area_dip[0] + target.work_area_dip[2] + 1.
                || y + h > target.work_area_dip[1] + target.work_area_dip[3] + 1.
            {
                return Err("桌面空间不足，请移除小组件或选择较小尺寸".into());
            }
            occupied.push(rect);
            let mut card = if let Some(id) = item.existing {
                self.layout
                    .cards
                    .iter()
                    .find(|c| c.card_id == id)
                    .cloned()
                    .ok_or("小组件已移除")?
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

    fn apply_gallery(&mut self, next: WidgetsLayoutFile, rt: &ShellRuntime) {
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
        self.sync_active_worker_instances(rt.is_notification_center_open());
        self.sync_runtime_summary(rt);
        self.sync_ui_and_surface();
        if rt.is_notification_center_open() {
            let next_nc = crate::popovers::build_notification_center_state(rt);
            rt.popover_handle.update(move |st, tx| {
                st.update_notification_center(next_nc);
                tx.wake_after(std::time::Duration::ZERO);
            });
        }
    }
    fn build_island_studio_state(&self, rt: &Arc<ShellRuntime>) -> GalleryIslandState {
        let settings = island_prefs_to_gallery_settings(&rt.island_preferences());
        let weak = Arc::downgrade(rt);
        let save_tx = if rt.is_headless {
            None
        } else {
            let (tx, rx) = std::sync::mpsc::channel::<GalleryIslandSettings>();
            let worker_rt = weak.clone();
            let _ = std::thread::Builder::new()
                .name("gallery-island-prefs".into())
                .spawn(move || {
                    while let Ok(mut next) = rx.recv() {
                        while let Ok(newer) = rx.try_recv() {
                            next = newer;
                        }
                        let Some(rt) = worker_rt.upgrade() else {
                            break;
                        };
                        apply_gallery_island_update(&rt, next);
                    }
                });
            Some(tx)
        };
        let on_action = Arc::new(move |action: GalleryIslandAction| {
            let Some(rt) = weak.upgrade() else {
                return;
            };
            match action {
                GalleryIslandAction::Update(next) => {
                    if let Some(tx) = &save_tx {
                        let _ = tx.send(next);
                    } else {
                        apply_gallery_island_update(&rt, next);
                    }
                }
                GalleryIslandAction::RecallAllDetached => {
                    let detached_ids: Vec<String> = rt
                        .island_preferences()
                        .detached_plugins
                        .into_iter()
                        .map(|slot| slot.widget_id)
                        .filter(|id| !id.is_empty())
                        .collect();
                    rt.recall_all_detached_islands();
                    if let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) {
                        handle.update(move |s, _| {
                            s.island_studio.settings.detached_count = 0;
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
                        });
                    }
                }
                GalleryIslandAction::OpenIslandWorkshop => {}
            }
        });
        GalleryIslandState {
            settings,
            on_action: Some(on_action),
            ..Default::default()
        }
    }
}

fn island_prefs_to_gallery_settings(island: &NanoIslandPreferences) -> GalleryIslandSettings {
    GalleryIslandSettings {
        enabled: island.enabled,
        shape_style: island.shape_style,
        style_mode: island.style_mode,
        color_scheme: island.color_scheme,
        dock_mode: island.dock_mode,
        horizontal_align: island.horizontal_align,
        scale_percent: island.scale_percent,
        monitor_policy: island.monitor_policy,
        expand_trigger: island.expand_trigger,
        hover_expand_delay_ms: island.hover_expand_delay_ms,
        auto_hide: island.auto_hide,
        auto_hide_delay_secs: island.auto_hide_delay_secs,
        hide_in_fullscreen: island.hide_in_fullscreen,
        hide_when_maximized: island.hide_when_maximized,
        enable_liquid_bridge: island.enable_liquid_bridge,
        show_media_lyrics: island.show_media_lyrics,
        show_network_speed: island.show_network_speed,
        show_system_hud: island.show_system_hud,
        mounted_plugins: island.mounted_plugins.clone(),
        detached_count: island.detached_plugins.len(),
    }
}

fn apply_gallery_settings_to_island_prefs(
    island: &mut NanoIslandPreferences,
    next: &GalleryIslandSettings,
) {
    island.enabled = next.enabled;
    island.shape_style = next.shape_style;
    island.style_mode = next.style_mode;
    island.color_scheme = next.color_scheme;
    island.dock_mode = next.dock_mode;
    island.horizontal_align = next.horizontal_align;
    island.scale_percent = next.scale_percent;
    island.monitor_policy = next.monitor_policy;
    island.expand_trigger = next.expand_trigger;
    island.hover_expand_delay_ms = next.hover_expand_delay_ms;
    island.auto_hide = next.auto_hide;
    island.auto_hide_delay_secs = next.auto_hide_delay_secs;
    island.hide_in_fullscreen = next.hide_in_fullscreen;
    island.hide_when_maximized = next.hide_when_maximized;
    island.enable_liquid_bridge = next.enable_liquid_bridge;
    island.show_media_lyrics = next.show_media_lyrics;
    island.show_network_speed = next.show_network_speed;
    island.show_system_hud = next.show_system_hud;
    island.mounted_plugins = next.mounted_plugins.clone();
    island.normalize();
}

fn apply_gallery_island_update(rt: &ShellRuntime, next: GalleryIslandSettings) {
    let Ok(commit) = rt.commit_settings(|cfg| {
        apply_gallery_settings_to_island_prefs(&mut cfg.preferences.island, &next);
    }) else {
        return;
    };
    if !commit.changed {
        return;
    }
    rt.sync_island_preferences();
    let before = &commit.previous.preferences;
    let after = &commit.saved.preferences;
    if before.island.enabled != after.island.enabled
        || before.island.show_media_lyrics != after.island.show_media_lyrics
        || before.island.show_network_speed != after.island.show_network_speed
    {
        if let Some(hub) = rt.os_services_hub() {
            hub.set_media_collection(
                after.media || (after.island.enabled && after.island.show_media_lyrics),
            );
        }
        rt.refresh_finder_services();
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

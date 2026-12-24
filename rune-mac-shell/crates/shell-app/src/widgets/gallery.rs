//! Library editing keeps the staged order separate from mounted instances.
use super::{
    DesktopWidgetsController,
    island_bridge::{
        apply_gallery_island_update, island_prefs_to_gallery_settings,
        sync_island_plugin_mounts_for_runtime,
    },
    layout_store::{
        PersistedAccessorySlot, PersistedWidgetCard, PersistedWidgetItem, WidgetsLayoutFile,
        save_layout_atomic, script_path_for,
    },
    monitor_surfaces::WidgetMonitorTarget,
};
use crate::state::ShellRuntime;
use shell_ui::{
    popover::{
        gallery_island::{
            GalleryIslandAction, GalleryIslandCallback, GalleryIslandSettings, GalleryIslandState,
        },
        gallery_window::{Draft, Gallery, Item},
    },
    widget_renderer::{CardRectDip, resolve_non_overlapping_position},
};
use shell_widgets::{WidgetCommand, WidgetMountSpec};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};

fn resolved_ui_font(rt: &ShellRuntime) -> &'static str {
    let font_pref = rt
        .settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .font;
    match font_pref {
        1 => "Segoe UI",
        2 => "Microsoft YaHei",
        _ => "system-ui",
    }
}

impl DesktopWidgetsController {
    fn sync_visible_gallery_island_state(
        &self,
        rt: &Arc<ShellRuntime>,
        handle: &rune::AppHandle<Gallery>,
        select_mode: impl FnOnce(&mut Gallery) + Send + 'static,
    ) {
        let (tiled_sidebar, font, island_settings) = {
            let store = rt
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let prefs = &store.settings().preferences;
            let font = match prefs.font {
                1 => "Segoe UI",
                2 => "Microsoft YaHei",
                _ => "system-ui",
            };
            (
                prefs.tiled_sidebar,
                font,
                island_prefs_to_gallery_settings(&prefs.island),
            )
        };
        let mail_accounts = rt.island_mail_account_summaries();
        let calendar_accounts = rt.island_calendar_account_summaries();
        let ai_accounts = rt.island_ai_account_summaries();
        let weak_rt = Arc::downgrade(rt);
        handle.update(move |s, tx| {
            tx.set_font_families(font, "Consolas");
            s.tiled_sidebar = tiled_sidebar;
            s.island_studio.sync_committed_settings(island_settings);
            s.island_studio.mail_accounts = mail_accounts;
            s.island_studio.calendar_accounts = calendar_accounts;
            s.island_studio.ai_accounts = ai_accounts;
            if s.island_studio.on_action.is_none()
                && let Some(rt_ref) = weak_rt.upgrade()
            {
                s.island_studio.on_action = Some(build_island_action_callback(&rt_ref));
            }
            select_mode(s);
            tx.wake_after(Duration::ZERO);
        });
    }

    pub fn open_gallery(&self, rt: &Arc<ShellRuntime>, nc: bool) {
        let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) else {
            return;
        };
        let font = resolved_ui_font(rt);
        if handle.is_visible() {
            self.sync_visible_gallery_island_state(rt, handle, move |s| s.select(nc, None));
        } else {
            let snapshot = self.gallery_snapshot(rt, nc);
            handle.update(move |s, tx| {
                tx.set_font_families(font, "Consolas");
                *s = snapshot;
                tx.wake_after(Duration::ZERO);
            });
        }
        crate::state::window_focus::present_own_app_window(handle, shell_win32::OWN_APP_ID_WIDGETS);
    }

    /// Opens the Widget Gallery directly on the Workshop / DIY Studio tab (e.g. from NanoIsland).
    pub fn open_gallery_workshop(&self, rt: &Arc<ShellRuntime>) {
        let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) else {
            return;
        };
        let font = resolved_ui_font(rt);
        if handle.is_visible() {
            self.sync_visible_gallery_island_state(rt, handle, |s| s.select_workshop());
        } else {
            let mut snapshot = self.gallery_snapshot(rt, false);
            snapshot.select_workshop();
            handle.update(move |s, tx| {
                tx.set_font_families(font, "Consolas");
                *s = snapshot;
                tx.wake_after(Duration::ZERO);
            });
        }
        crate::state::window_focus::present_own_app_window(handle, shell_win32::OWN_APP_ID_WIDGETS);
    }

    /// Opens the Widget Gallery directly on the NanoIsland WYSIWYG configuration studio tab.
    pub fn open_gallery_island(&self, rt: &Arc<ShellRuntime>) {
        let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) else {
            return;
        };
        let font = resolved_ui_font(rt);
        if handle.is_visible() {
            self.sync_visible_gallery_island_state(rt, handle, |s| s.select_island());
        } else {
            let mut snapshot = self.gallery_snapshot(rt, false);
            snapshot.select_island();
            handle.update(move |s, tx| {
                tx.set_font_families(font, "Consolas");
                *s = snapshot;
                tx.wake_after(Duration::ZERO);
            });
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
        let on_action = build_island_action_callback(rt);
        let mut studio = GalleryIslandState {
            committed_settings: settings.clone(),
            settings,
            mail_accounts: rt.island_mail_account_summaries(),
            calendar_accounts: rt.island_calendar_account_summaries(),
            ai_accounts: rt.island_ai_account_summaries(),
            on_action: Some(on_action),
            ..Default::default()
        };
        studio.sync_live_island_appearance(
            rt.locale(),
            rt.effective_dark_theme(),
            rt.effective_reduce_transparency(),
            rt.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .blur,
        );
        studio
    }
}

fn build_island_action_callback(rt: &Arc<ShellRuntime>) -> GalleryIslandCallback {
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
    Arc::new(move |action: GalleryIslandAction| {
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
                    .filter(|id| {
                        !id.is_empty() && !shell_win32::is_builtin_island_page_id(id)
                    })
                    .collect();
                rt.recall_all_detached_islands();
                sync_island_plugin_mounts_for_runtime(&rt);
                if let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) {
                    handle.update(move |s, tx| {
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
                        tx.wake_after(Duration::ZERO);
                    });
                }
            }
            GalleryIslandAction::OpenIslandWorkshop => {
                if let Some(ctrl_arc) = super::resolve_widgets_controller(&rt)
                    && let Ok(ctrl) = ctrl_arc.lock()
                {
                    ctrl.open_gallery_workshop(&rt);
                }
            }
            GalleryIslandAction::OpenIslandSettings => {
                rt.open_settings_page(shell_ui::settings_window::PAGE_ISLAND_GENERAL);
            }
            GalleryIslandAction::OpenExternalUrl(url) => {
                let trimmed = url.trim();
                if trimmed
                    .get(..8)
                    .is_some_and(|head| head.eq_ignore_ascii_case("https://"))
                    && !rt.is_headless
                {
                    let _ = shell_win32::open_path_safely(std::path::Path::new(trimmed));
                }
            }
            account_action => {
                dispatch_gallery_island_account_action(rt, account_action);
            }
        }
    })
}

fn push_gallery_island_accounts_feedback(rt: &ShellRuntime, feedback: Option<String>) {
    let mail_accounts = rt.island_mail_account_summaries();
    let calendar_accounts = rt.island_calendar_account_summaries();
    let ai_accounts = rt.island_ai_account_summaries();
    if let Some(handle) = std::sync::OnceLock::get(&rt.widget_gallery) {
        handle.update(move |s, tx| {
            s.island_studio.mail_accounts = mail_accounts;
            s.island_studio.calendar_accounts = calendar_accounts;
            s.island_studio.ai_accounts = ai_accounts;
            s.island_studio.account_feedback = feedback;
            tx.wake_after(Duration::ZERO);
        });
    }
}

fn dispatch_gallery_island_account_action(rt: Arc<ShellRuntime>, action: GalleryIslandAction) {
    let is_headless = rt.is_headless;
    let run = move || {
        let is_zh = rt.locale().is_chinese();
        let feedback = match action {
            GalleryIslandAction::UpsertMailAccount { config, password } => {
                match rt.island_upsert_mail_account(config, password) {
                    Ok(()) => Some(if is_zh {
                        "邮箱账号已保存并开始同步".to_owned()
                    } else {
                        "Mail account saved and syncing".to_owned()
                    }),
                    Err(e) => Some(e),
                }
            }
            GalleryIslandAction::DeleteMailAccount(id) => {
                rt.island_delete_mail_account(&id);
                Some(if is_zh {
                    "已移除邮箱账号".to_owned()
                } else {
                    "Mail account removed".to_owned()
                })
            }
            GalleryIslandAction::SyncMailNow => {
                rt.island_sync_mail_now();
                Some(if is_zh {
                    "已触发邮箱同步".to_owned()
                } else {
                    "Mail sync triggered".to_owned()
                })
            }
            GalleryIslandAction::UpsertCalendarAccount {
                account_id,
                label,
                provider,
                endpoint_url,
                username,
                password,
            } => match rt.island_upsert_calendar_account(
                account_id,
                label,
                provider,
                endpoint_url,
                username,
                password,
            ) {
                Ok(()) => Some(if is_zh {
                    "日历源已保存并开始同步".to_owned()
                } else {
                    "Calendar source saved and syncing".to_owned()
                }),
                Err(e) => Some(e),
            },
            GalleryIslandAction::DeleteCalendarAccount(id) => {
                rt.island_delete_calendar_account(&id);
                Some(if is_zh {
                    "已移除日历源".to_owned()
                } else {
                    "Calendar source removed".to_owned()
                })
            }
            GalleryIslandAction::SyncCalendarNow => {
                rt.island_sync_calendar_now();
                Some(if is_zh {
                    "已触发日历同步".to_owned()
                } else {
                    "Calendar sync triggered".to_owned()
                })
            }
            GalleryIslandAction::UpsertAiAccount {
                account_id,
                label,
                provider,
                endpoint_url,
                api_key,
                pin_on_resident_bar,
            } => match rt.island_upsert_ai_account(
                account_id,
                label,
                provider,
                endpoint_url,
                api_key,
                pin_on_resident_bar,
            ) {
                Ok(()) => Some(if is_zh {
                    "AI 账号已保存并刷新额度".to_owned()
                } else {
                    "AI account saved and refreshing quota".to_owned()
                }),
                Err(e) => Some(e),
            },
            GalleryIslandAction::DeleteAiAccount(id) => {
                rt.island_delete_ai_account(&id);
                Some(if is_zh {
                    "已移除 AI 账号".to_owned()
                } else {
                    "AI account removed".to_owned()
                })
            }
            GalleryIslandAction::SyncAiNow => {
                rt.island_sync_ai_now();
                Some(if is_zh {
                    "已触发 AI 额度刷新".to_owned()
                } else {
                    "AI quota refresh triggered".to_owned()
                })
            }
            _ => None,
        };
        push_gallery_island_accounts_feedback(&rt, feedback);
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

//! Independent per-widget settings orchestration, live IP geolocation, and Open-Meteo city search
//! decoupled through [`WidgetsHostBridge`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nano_i18n::{UiLocale, loc3};
use shell_ui::{
    PopoverContent, WIDGET_SETTINGS_WIDTH_DIP, WidgetSettingsAction, WidgetSettingsCityItem,
    WidgetSettingsState,
};
use shell_widget_ir::WidgetSize;
use shell_widgets::{
    WidgetCommand, detect_current_location_for_locale, localize_city_name,
    search_weather_cities_for_locale, timezone_city_coords,
};

use crate::ui::reflow_cards_after_resize;

use super::bridge::{WidgetPopoverSource, WidgetsHostBridge};
use super::controller::DesktopWidgetsController;
use super::display_helpers::localized_widget_display_name;
use super::layout_store::resolve_monitor_id_for_card_key;

const WEATHER_SHARED_KEYS: [&str; 6] = [
    "location_mode",
    "city",
    "lat",
    "lon",
    "unit",
    "show_details",
];

pub(super) fn desktop_card_supported_sizes(
    raw: Vec<WidgetSize>,
    fallback: WidgetSize,
) -> Vec<WidgetSize> {
    let filtered: Vec<WidgetSize> = raw
        .into_iter()
        .filter(|sz| {
            matches!(
                sz,
                WidgetSize::Small | WidgetSize::Medium | WidgetSize::Large | WidgetSize::XLarge
            )
        })
        .collect();
    if filtered.is_empty() {
        vec![fallback]
    } else {
        filtered
    }
}

impl DesktopWidgetsController {
    /// Builds [`WidgetSettingsState`] for desktop card `card_id`'s currently visible widget.
    pub fn build_settings_state_for_card(
        &self,
        card_id: u64,
        locale: UiLocale,
    ) -> Option<WidgetSettingsState> {
        let pcard = self.layout.cards.iter().find(|c| c.card_id == card_id)?;
        let active_idx = pcard.active_index % pcard.entries.len().max(1);
        let item = pcard.entries.get(active_idx)?;
        let view = self
            .cards
            .iter()
            .find(|c| c.card_id == card_id)
            .and_then(|c| c.entries.iter().find(|e| e.instance_id == item.instance_id));
        let view_name = view.map(|v| v.display_name.as_str());
        let display_name = localized_widget_display_name(&item.widget_id, view_name, locale);
        let supported_sizes = desktop_card_supported_sizes(
            self.collect_templates(locale)
                .into_iter()
                .find(|t| t.widget_id == item.widget_id)
                .map(|t| t.supported_sizes)
                .unwrap_or_default(),
            pcard.size,
        );
        Some(WidgetSettingsState {
            card_id: Some(card_id),
            instance_id: item.instance_id,
            widget_id: item.widget_id.clone(),
            display_name,
            current_size: pcard.size,
            supported_sizes,
            settings: item.settings.clone(),
            weather_detecting: false,
            weather_searching: false,
            weather_status_hint: None,
            weather_search_results: Vec::new(),
            locale,
        })
    }

    /// Builds [`WidgetSettingsState`] for any mounted widget (desktop or Notification Center slot).
    pub fn build_settings_state_for_instance(
        &self,
        instance_id: u64,
        locale: UiLocale,
    ) -> Option<WidgetSettingsState> {
        for pcard in &self.layout.cards {
            if let Some(item) = pcard.entries.iter().find(|e| e.instance_id == instance_id) {
                let view_name = self
                    .cards
                    .iter()
                    .find(|c| c.card_id == pcard.card_id)
                    .and_then(|c| c.entries.iter().find(|e| e.instance_id == instance_id))
                    .map(|v| v.display_name.as_str());
                let display_name =
                    localized_widget_display_name(&item.widget_id, view_name, locale);
                let supported_sizes = desktop_card_supported_sizes(
                    self.collect_templates(locale)
                        .into_iter()
                        .find(|t| t.widget_id == item.widget_id)
                        .map(|t| t.supported_sizes)
                        .unwrap_or_default(),
                    pcard.size,
                );
                return Some(WidgetSettingsState {
                    card_id: Some(pcard.card_id),
                    instance_id,
                    widget_id: item.widget_id.clone(),
                    display_name,
                    current_size: pcard.size,
                    supported_sizes,
                    settings: item.settings.clone(),
                    weather_detecting: false,
                    weather_searching: false,
                    weather_status_hint: None,
                    weather_search_results: Vec::new(),
                    locale,
                });
            }
        }
        if let Some(acc) = self
            .layout
            .accessory_slots
            .iter()
            .find(|a| a.instance_id == instance_id)
        {
            let view_name = self
                .accessory_items
                .iter()
                .find(|a| a.instance_id == instance_id)
                .map(|v| v.display_name.as_str());
            let display_name = localized_widget_display_name(&acc.widget_id, view_name, locale);
            return Some(WidgetSettingsState {
                card_id: None,
                instance_id,
                widget_id: acc.widget_id.clone(),
                display_name,
                current_size: acc.size,
                supported_sizes: vec![acc.size],
                settings: acc.settings.clone(),
                weather_detecting: false,
                weather_searching: false,
                weather_status_hint: None,
                weather_search_results: Vec::new(),
                locale,
            });
        }
        None
    }

    /// Opens the unified standalone Widget Settings window (or falls back to popover in headless
    /// tests) focused on desktop card `card_id`'s active widget.
    pub fn open_widget_settings_for_card_on_monitor(
        &self,
        card_id: u64,
        monitor_id: Option<isize>,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        let Some(ws) = self.build_settings_state_for_card(card_id, bridge.locale()) else {
            return;
        };
        let inst_id = ws.instance_id;
        if self.open_unified_widget_settings_window(Some(inst_id), bridge) {
            return;
        }
        let anchor = self.centered_anchor_for_monitor(monitor_id, WIDGET_SETTINGS_WIDTH_DIP);
        bridge.show_popover_on_monitor(
            WidgetPopoverSource::WidgetSettings(inst_id),
            anchor,
            monitor_id,
            PopoverContent::WidgetSettings(ws),
            true,
        );
    }

    /// Opens the unified standalone Widget Settings window focused on `instance_id`.
    pub fn open_widget_settings_for_instance_on_monitor(
        &self,
        instance_id: u64,
        monitor_id: Option<isize>,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        if self.open_unified_widget_settings_window(Some(instance_id), bridge) {
            return;
        }
        let Some(ws) = self.build_settings_state_for_instance(instance_id, bridge.locale()) else {
            return;
        };
        let anchor = self.centered_anchor_for_monitor(monitor_id, WIDGET_SETTINGS_WIDTH_DIP);
        bridge.show_popover_on_monitor(
            WidgetPopoverSource::WidgetSettings(instance_id),
            anchor,
            monitor_id,
            PopoverContent::WidgetSettings(ws),
            true,
        );
    }

    /// Opens the unified standalone Widget Settings window for Notification Center accessory `widget_id`.
    pub fn open_accessory_settings_on_monitor(
        &self,
        widget_id: &str,
        monitor_id: Option<isize>,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        let Some(slot) = self
            .layout
            .accessory_slots
            .iter()
            .find(|a| a.widget_id == widget_id)
        else {
            return;
        };
        self.open_widget_settings_for_instance_on_monitor(slot.instance_id, monitor_id, bridge);
    }

    /// Applies one [`WidgetSettingsAction`] emitted by the open `WidgetSettings` sheet.
    pub fn apply_widget_settings_action(
        &mut self,
        controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
        action: WidgetSettingsAction,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        match action {
            WidgetSettingsAction::SetOption {
                instance_id,
                key,
                value,
            } => self.apply_set_option_action(controller_arc, instance_id, key, value, bridge),
            WidgetSettingsAction::SetCardSize { card_id, size } => {
                self.apply_set_card_size_action(card_id, size, bridge.as_ref());
            }
            WidgetSettingsAction::SelectWeatherCity {
                instance_id,
                city,
                lat,
                lon,
            } => self.apply_select_weather_city_action(
                instance_id,
                city,
                lat,
                lon,
                bridge.as_ref(),
            ),
            WidgetSettingsAction::DetectWeatherLocation { instance_id } => {
                let next_gen = self
                    .weather_loc_gen
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                    .wrapping_add(1);
                spawn_weather_location_detection(
                    controller_arc,
                    Arc::clone(&self.weather_loc_gen),
                    next_gen,
                    instance_id,
                    bridge,
                );
            }
            WidgetSettingsAction::SearchWeatherCity { instance_id, query } => {
                let next_gen = self
                    .weather_search_gen
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                    .wrapping_add(1);
                spawn_weather_city_search(
                    Arc::clone(&self.weather_search_gen),
                    next_gen,
                    instance_id,
                    query,
                    bridge,
                );
            }
            WidgetSettingsAction::AddReminderTask { instance_id, text } => {
                self.apply_add_reminder_task(instance_id, &text, bridge.as_ref());
            }
            WidgetSettingsAction::RemoveReminderTask { instance_id, index } => {
                self.apply_remove_reminder_task(instance_id, index, bridge.as_ref());
            }
            WidgetSettingsAction::AddNoteItem { instance_id, text } => {
                self.apply_add_note_item(instance_id, &text, bridge.as_ref());
            }
            WidgetSettingsAction::RemoveNoteItem { instance_id, index } => {
                self.apply_remove_note_item(instance_id, index, bridge.as_ref());
            }
            WidgetSettingsAction::PinNoteItem { instance_id, index } => {
                self.apply_pin_note_item(instance_id, index, bridge.as_ref());
            }
            WidgetSettingsAction::PickPhotoFolder { instance_id } => {
                spawn_photo_folder_picker(controller_arc, instance_id, bridge);
            }
            WidgetSettingsAction::SelectKnownPhotoDir { instance_id, kind } => {
                if let Some(dir) = shell_win32::known_user_dir(&kind) {
                    let dir_s = dir.to_string_lossy().to_string();
                    self.mutate_and_sync_setting(instance_id, bridge.as_ref(), |cfg| {
                        cfg.insert("photo_dir".to_string(), dir_s.clone());
                    });
                }
            }
            WidgetSettingsAction::ClearPhotoFolder { instance_id } => {
                self.mutate_and_sync_setting(instance_id, bridge.as_ref(), |cfg| {
                    cfg.remove("photo_dir");
                });
            }
            WidgetSettingsAction::CommitInlineEditor(commit) => {
                self.apply_commit_inline_editor(
                    commit.instance_id,
                    &commit.kind,
                    commit.target_index,
                    &commit.primary,
                    &commit.secondary,
                    bridge.as_ref(),
                );
            }
            WidgetSettingsAction::DeleteInlineItem {
                instance_id,
                kind,
                index,
            } => {
                self.apply_delete_inline_item(instance_id, &kind, index, bridge.as_ref());
            }
            WidgetSettingsAction::ResetDefaults { instance_id } => {
                self.mutate_and_sync_setting(instance_id, bridge.as_ref(), |cfg| cfg.clear());
            }
            WidgetSettingsAction::Close => {
                bridge.close_popover();
            }
        }
    }

    fn apply_set_option_action(
        &mut self,
        controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
        instance_id: u64,
        key: String,
        value: String,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        if key == "location_mode" && value != "auto" {
            self.weather_loc_gen
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        self.mutate_instance_settings(instance_id, |cfg| {
            cfg.insert(key.clone(), value.clone());
        });
        if WEATHER_SHARED_KEYS.contains(&key.as_str()) {
            self.sync_shared_weather_key(&key, &value);
        }
        self.persist_layout();
        self.sync_popover_settings_snapshot(instance_id, bridge.as_ref());
        if key == "location_mode" && value == "auto" {
            let next_gen = self
                .weather_loc_gen
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
                .wrapping_add(1);
            spawn_weather_location_detection(
                controller_arc,
                Arc::clone(&self.weather_loc_gen),
                next_gen,
                instance_id,
                bridge,
            );
        }
    }

    fn apply_set_card_size_action(
        &mut self,
        card_id: u64,
        size: WidgetSize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.resize_card_in_place(card_id, size);
        if let Some(ws) = self.build_settings_state_for_card(card_id, bridge.locale()) {
            bridge.update_popover_state(Box::new(move |st| {
                if let PopoverContent::WidgetSettings(cur) = &mut st.content {
                    cur.current_size = ws.current_size;
                    return true;
                }
                false
            }));
        }
    }

    fn apply_select_weather_city_action(
        &mut self,
        instance_id: u64,
        city: String,
        lat: f64,
        lon: f64,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.weather_loc_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.weather_search_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let lat_s = format!("{lat:.4}");
        let lon_s = format!("{lon:.4}");
        let updates = [
            ("location_mode".to_string(), "manual".to_string()),
            ("city".to_string(), city.clone()),
            ("lat".to_string(), lat_s),
            ("lon".to_string(), lon_s),
        ];
        self.apply_shared_weather_updates(instance_id, &updates);
        self.persist_layout();
        let selected_hint = match bridge.locale() {
            UiLocale::ZhCn => format!("已设为 {city}"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("已設為 {city}"),
            UiLocale::EnUs => format!("Selected {city}"),
        };
        bridge.update_popover_state(Box::new(move |st| {
            if let PopoverContent::WidgetSettings(cur) = &mut st.content
                && cur.instance_id == instance_id
            {
                cur.settings
                    .insert("location_mode".to_string(), "manual".to_string());
                cur.settings.insert("city".to_string(), city.clone());
                cur.weather_search_results.clear();
                cur.weather_status_hint = Some(selected_hint);
                return true;
            }
            false
        }));
    }

    fn apply_add_reminder_task(
        &mut self,
        instance_id: u64,
        text: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        self.mutate_and_sync_setting(instance_id, bridge, |cfg| {
            let mut list = read_tasks_list(cfg, loc);
            if !text.trim().is_empty() && list.len() < 12 {
                list.push(text.trim().to_string());
            }
            cfg.insert("tasks_list".to_string(), list.join("\n"));
        });
    }

    fn apply_remove_reminder_task(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        self.mutate_and_sync_setting(instance_id, bridge, |cfg| {
            let mut list = read_tasks_list(cfg, loc);
            if index < list.len() {
                list.remove(index);
            }
            cfg.insert("tasks_list".to_string(), list.join("\n"));
        });
    }

    pub(crate) fn apply_add_reminder_task_public(
        &mut self,
        instance_id: u64,
        text: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.apply_add_reminder_task(instance_id, text, bridge);
    }

    pub(crate) fn apply_remove_reminder_task_public(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.apply_remove_reminder_task(instance_id, index, bridge);
    }

    pub(crate) fn apply_add_note_item_public(
        &mut self,
        instance_id: u64,
        text: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.apply_add_note_item(instance_id, text, bridge);
    }

    pub(crate) fn apply_remove_note_item_public(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.apply_remove_note_item(instance_id, index, bridge);
    }

    pub(crate) fn mutate_and_sync_setting_public<F>(
        &mut self,
        instance_id: u64,
        bridge: &dyn WidgetsHostBridge,
        f: F,
    ) where
        F: FnMut(&mut BTreeMap<String, String>),
    {
        self.mutate_and_sync_setting(instance_id, bridge, f);
    }

    pub(crate) fn sync_open_widget_settings_views(
        &self,
        instance_id: Option<u64>,
        bridge: &dyn WidgetsHostBridge,
    ) {
        if let Some(id) = instance_id {
            self.sync_popover_settings_snapshot(id, bridge);
        }
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn apply_add_note_item(
        &mut self,
        instance_id: u64,
        text: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        self.mutate_and_sync_setting(instance_id, bridge, |cfg| {
            let mut list = read_notes_raw_list(cfg, loc);
            if !text.trim().is_empty() && list.len() < 12 {
                list.insert(0, text.trim().to_string());
            }
            cfg.insert("notes_list".to_string(), list.join("\n"));
        });
    }

    fn apply_remove_note_item(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        self.mutate_and_sync_setting(instance_id, bridge, |cfg| {
            let mut list = read_notes_raw_list(cfg, loc);
            if index < list.len() && list.len() > 1 {
                list.remove(index);
            }
            cfg.insert("notes_list".to_string(), list.join("\n"));
        });
    }

    fn apply_pin_note_item(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        self.mutate_and_sync_setting(instance_id, bridge, |cfg| {
            let mut list = read_notes_raw_list(cfg, loc);
            if index < list.len() && index > 0 {
                let chosen = list.remove(index);
                list.insert(0, chosen);
            }
            cfg.insert("notes_list".to_string(), list.join("\n"));
        });
    }

    fn mutate_and_sync_setting<F>(
        &mut self,
        instance_id: u64,
        bridge: &dyn WidgetsHostBridge,
        f: F,
    ) where
        F: FnMut(&mut BTreeMap<String, String>),
    {
        self.mutate_instance_settings(instance_id, f);
        self.persist_layout();
        self.sync_open_widget_settings_views(Some(instance_id), bridge);
    }

    pub(crate) fn resize_card_in_place(&mut self, card_id: u64, sz: WidgetSize) {
        if sz.is_accessory() || sz.is_island() {
            return;
        }
        let Some(allowed) = self.supported_desktop_sizes_for_card(card_id) else {
            return;
        };
        if !allowed.contains(&sz) {
            return;
        }
        let card_mon = self
            .card_monitor_id(card_id)
            .unwrap_or(self.primary_monitor_id);
        let target = self.monitor_target_for_id(Some(card_mon));
        let displays = self.active_displays();
        let primary_id = self.primary_monitor_id;
        if let Some(p) = self.layout.cards.iter_mut().find(|c| c.card_id == card_id) {
            p.size = sz;
        }
        let mut rects: Vec<(u64, f32, f32, WidgetSize)> = self
            .layout
            .cards
            .iter()
            .filter(|c| {
                resolve_monitor_id_for_card_key(c.monitor_key.as_deref(), &displays, primary_id)
                    == Some(target.monitor_id)
            })
            .map(|c| (c.card_id, c.x_dip, c.y_dip, c.size))
            .collect();
        reflow_cards_after_resize(&mut rects, card_id, target.work_area_dip);
        for (cid, nx, ny, _) in rects {
            if let Some(p) = self.layout.cards.iter_mut().find(|c| c.card_id == cid) {
                p.x_dip = nx;
                p.y_dip = ny;
            }
        }
        if let Some(card) = self.cards.iter().find(|c| c.card_id == card_id)
            && let Some(h) = &self.runtime_handle
        {
            for entry in &card.entries {
                h.send(WidgetCommand::Resize {
                    instance_id: entry.instance_id,
                    size: sz,
                });
            }
        }
        self.rebuild_views_from_layout();
        self.persist_layout();
        self.sync_ui_and_surface();
    }

    pub(super) fn supported_desktop_sizes_for_card(&self, card_id: u64) -> Option<Vec<WidgetSize>> {
        let card = self.layout.cards.iter().find(|c| c.card_id == card_id)?;
        let active_idx = card.active_index % card.entries.len().max(1);
        let item = card.entries.get(active_idx)?;
        let raw = self
            .collect_templates(self.locale)
            .into_iter()
            .find(|t| t.widget_id == item.widget_id)
            .map(|t| t.supported_sizes)
            .unwrap_or_default();
        Some(desktop_card_supported_sizes(raw, card.size))
    }

    fn find_instance_settings(&self, instance_id: u64) -> Option<&BTreeMap<String, String>> {
        for card in &self.layout.cards {
            if let Some(item) = card.entries.iter().find(|e| e.instance_id == instance_id) {
                return Some(&item.settings);
            }
        }
        self.layout
            .accessory_slots
            .iter()
            .find(|a| a.instance_id == instance_id)
            .map(|a| &a.settings)
    }

    pub(crate) fn mutate_instance_settings<F>(
        &mut self,
        instance_id: u64,
        mut f: F,
    ) -> Option<BTreeMap<String, String>>
    where
        F: FnMut(&mut BTreeMap<String, String>),
    {
        let mut updated: Option<BTreeMap<String, String>> = None;
        for card in &mut self.layout.cards {
            if let Some(item) = card.entries.iter_mut().find(|e| e.instance_id == instance_id) {
                f(&mut item.settings);
                updated = Some(item.settings.clone());
            }
        }
        for acc in &mut self.layout.accessory_slots {
            if acc.instance_id == instance_id {
                f(&mut acc.settings);
                updated = Some(acc.settings.clone());
            }
        }
        if let (Some(cfg), Some(h)) = (&updated, &self.runtime_handle) {
            h.send(WidgetCommand::UpdateSettings {
                instance_id,
                settings: cfg.clone(),
            });
        }
        updated
    }

    pub(crate) fn sync_shared_weather_key(&mut self, key: &str, value: &str) {
        self.apply_shared_weather_updates(0, &[(key.to_string(), value.to_string())]);
    }

    pub(crate) fn apply_shared_weather_updates(&mut self, _origin_id: u64, pairs: &[(String, String)]) {
        let mut pushed_ids = Vec::new();
        for card in &mut self.layout.cards {
            for item in &mut card.entries {
                if item.widget_id == "weather_air" {
                    for (k, v) in pairs {
                        item.settings.insert(k.clone(), v.clone());
                    }
                    pushed_ids.push((item.instance_id, item.settings.clone()));
                }
            }
        }
        for acc in &mut self.layout.accessory_slots {
            if acc.widget_id == "weather_air" {
                for (k, v) in pairs {
                    acc.settings.insert(k.clone(), v.clone());
                }
                pushed_ids.push((acc.instance_id, acc.settings.clone()));
            }
        }
        if let Some(h) = &self.runtime_handle {
            for (id, cfg) in pushed_ids {
                h.send(WidgetCommand::UpdateSettings {
                    instance_id: id,
                    settings: cfg,
                });
            }
        }
    }

    fn sync_popover_settings_snapshot(&self, instance_id: u64, bridge: &dyn WidgetsHostBridge) {
        if let Some(ws) = self.build_settings_state_for_instance(instance_id, bridge.locale()) {
            bridge.update_popover_state(Box::new(move |st| {
                if let PopoverContent::WidgetSettings(cur) = &mut st.content
                    && cur.instance_id == instance_id
                {
                    cur.settings = ws.settings;
                    return true;
                }
                false
            }));
        }
    }
}

fn spawn_weather_location_detection(
    controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
    loc_gen: Arc<std::sync::atomic::AtomicU64>,
    expected_gen: u64,
    instance_id: u64,
    bridge: &Arc<dyn WidgetsHostBridge>,
) {
    let ctrl_weak = Arc::downgrade(controller_arc);
    let b_bg = Arc::clone(bridge);
    let loc = bridge.locale();
    let fallback_city = localize_city_name(shell_win32::local_timezone_city_label(), loc);
    std::thread::spawn(move || {
        let detected_msg = loc3(
            loc,
            "已通过网络自动识别当前位置",
            "已透過網路自動偵測目前位置",
            "Location auto-detected via network",
        );
        let resolved = match detect_current_location_for_locale(&fallback_city, loc.code()) {
            Ok(mut c) => {
                c.name = localize_city_name(&c.name, loc);
                (c, Some(detected_msg.to_string()))
            }
            Err(err_hint) => {
                let mut c = timezone_city_coords(&fallback_city);
                c.name = localize_city_name(&c.name, loc);
                (c, Some(err_hint))
            }
        };
        if loc_gen.load(std::sync::atomic::Ordering::Acquire) != expected_gen {
            return;
        }
        let (cand, hint) = resolved;
        let lat_s = format!("{:.4}", cand.lat);
        let lon_s = format!("{:.4}", cand.lon);
        let updates = [
            ("location_mode".to_string(), "auto".to_string()),
            ("city".to_string(), cand.name.clone()),
            ("lat".to_string(), lat_s.clone()),
            ("lon".to_string(), lon_s.clone()),
        ];
        if let Some(arc) = ctrl_weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            if ctrl.weather_loc_gen.load(std::sync::atomic::Ordering::Acquire) != expected_gen {
                return;
            }
            let switched_manual = ctrl
                .find_instance_settings(instance_id)
                .and_then(|m| m.get("location_mode"))
                .is_some_and(|mode| mode == "manual");
            if switched_manual {
                return;
            }
            ctrl.apply_shared_weather_updates(instance_id, &updates);
            ctrl.persist_layout();
        }
        let loc_gen_ui = Arc::clone(&loc_gen);
        b_bg.update_popover_state(Box::new(move |st| {
            if loc_gen_ui.load(std::sync::atomic::Ordering::Acquire) != expected_gen {
                return false;
            }
            if let PopoverContent::WidgetSettings(cur) = &mut st.content
                && cur.instance_id == instance_id
                && cur.settings.get("location_mode").map(String::as_str) != Some("manual")
            {
                cur.weather_detecting = false;
                cur.settings
                    .insert("location_mode".to_string(), "auto".to_string());
                cur.settings.insert("city".to_string(), cand.name);
                cur.settings.insert("lat".to_string(), lat_s);
                cur.settings.insert("lon".to_string(), lon_s);
                cur.weather_status_hint = hint;
                return true;
            }
            false
        }));
    });
}

fn spawn_weather_city_search(
    search_gen: Arc<std::sync::atomic::AtomicU64>,
    expected_gen: u64,
    instance_id: u64,
    query: String,
    bridge: &Arc<dyn WidgetsHostBridge>,
) {
    let b_bg = Arc::clone(bridge);
    let loc = bridge.locale();
    std::thread::spawn(move || {
        let res = search_weather_cities_for_locale(&query, loc.code());
        if search_gen.load(std::sync::atomic::Ordering::Acquire) != expected_gen {
            return;
        }
        b_bg.update_popover_state(Box::new(move |st| {
            if search_gen.load(std::sync::atomic::Ordering::Acquire) != expected_gen {
                return false;
            }
            if let PopoverContent::WidgetSettings(cur) = &mut st.content
                && cur.instance_id == instance_id
            {
                cur.weather_searching = false;
                match res {
                    Ok(list) if list.is_empty() => {
                        cur.weather_search_results.clear();
                        cur.weather_status_hint = Some(
                            match loc {
                                UiLocale::ZhCn => "未找到匹配城市，请尝试中英文名称",
                                UiLocale::ZhTw | UiLocale::ZhHk => {
                                    "找不到符合的城市，請嘗試中英文名稱"
                                }
                                UiLocale::EnUs => "No matching city found. Try another name.",
                            }
                            .to_string(),
                        );
                    }
                    Ok(list) => {
                        cur.weather_search_results = list
                            .into_iter()
                            .map(|c| {
                                let subtitle = [c.admin, c.country]
                                    .into_iter()
                                    .filter(|s| !s.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                WidgetSettingsCityItem {
                                    name: c.name,
                                    subtitle,
                                    lat: c.lat,
                                    lon: c.lon,
                                }
                            })
                            .collect();
                        cur.weather_status_hint = None;
                    }
                    Err(err) => {
                        cur.weather_status_hint = Some(err);
                    }
                }
                return true;
            }
            false
        }));
    });
}

fn read_tasks_list(cfg: &BTreeMap<String, String>, locale: UiLocale) -> Vec<String> {
    let raw = cfg.get("tasks_list").map(String::as_str).unwrap_or("");
    if raw.trim().is_empty() {
        return match locale {
            UiLocale::ZhCn => vec![
                "整理今日工作清单".to_string(),
                "回复重要团队消息".to_string(),
                "下午项目同步会".to_string(),
            ],
            UiLocale::ZhTw | UiLocale::ZhHk => vec![
                "整理今日工作清單".to_string(),
                "回覆重要團隊訊息".to_string(),
                "下午專案同步會".to_string(),
            ],
            UiLocale::EnUs => vec![
                "Daily tasks".to_string(),
                "Reply to team".to_string(),
                "Project sync".to_string(),
            ],
        };
    }
    raw.split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn read_notes_raw_list(cfg: &BTreeMap<String, String>, locale: UiLocale) -> Vec<String> {
    let raw = cfg.get("notes_list").map(String::as_str).unwrap_or("");
    if raw.trim().is_empty() {
        return match locale {
            UiLocale::ZhCn => vec![
                "产品评审要点|对齐桌面小组件视觉叠放、流畅接替动画与拖拽手感。".to_string(),
                "本周迭代计划|补齐备忘录组件，完善本地相册目录读取与预览性能优化。".to_string(),
                "生活灵感清单|周末整理书桌与摄影素材文件夹，挑选壁纸主题。".to_string(),
                "阅读摘录笔记|好的界面应当安静退后，把信息与操作自然交到用户手中。".to_string(),
            ],
            UiLocale::ZhTw | UiLocale::ZhHk => vec![
                "產品評審要點|對齊桌面小元件視覺疊放、流暢接替動畫與拖曳手感。".to_string(),
                "本週迭代計畫|補齊備忘錄與本機相簿目錄讀取，最佳化預覽效能。".to_string(),
                "生活靈感清單|週末整理書桌與攝影素材資料夾，挑選桌布主題。".to_string(),
                "閱讀摘錄筆記|好的介面應當安靜退後，把資訊與操作自然交到使用者手中。".to_string(),
            ],
            UiLocale::EnUs => vec![
                "Design Review|Refine stack relay motion and drag feel.".to_string(),
                "Sprint Plan|Ship Notes widget and fast local photo loading.".to_string(),
                "Ideas List|Organize desk setup and weekend photo library.".to_string(),
                "Reading Note|Good interfaces recede quietly behind content.".to_string(),
            ],
        };
    }
    raw.split('\n')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn spawn_photo_folder_picker(
    controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
    instance_id: u64,
    bridge: &Arc<dyn WidgetsHostBridge>,
) {
    let ctrl_weak = Arc::downgrade(controller_arc);
    let b_bg = Arc::clone(bridge);
    let dialog_title = match bridge.locale() {
        UiLocale::ZhCn => "选择照片目录",
        UiLocale::ZhTw | UiLocale::ZhHk => "選擇照片目錄",
        UiLocale::EnUs => "Choose Photo Folder",
    };
    let _ = std::thread::Builder::new()
        .name("photo-folder-picker".into())
        .spawn(move || {
            b_bg.set_popover_dismiss_guard_override(true);
            let picked = shell_win32::pick_folder_dialog(0, dialog_title);
            if let Some(dir_path) = picked {
                let dir_str = dir_path.to_string_lossy().to_string();
                if let Some(arc) = ctrl_weak.upgrade()
                    && let Ok(mut ctrl) = arc.lock()
                {
                    ctrl.mutate_instance_settings(instance_id, |cfg| {
                        cfg.insert("photo_dir".to_string(), dir_str.clone());
                    });
                    ctrl.persist_layout();
                    ctrl.sync_popover_settings_snapshot(instance_id, b_bg.as_ref());
                }
            }
            b_bg.set_popover_dismiss_guard_override(false);
            b_bg.resume_popover_dismiss_guard_after_sheet();
        });
}

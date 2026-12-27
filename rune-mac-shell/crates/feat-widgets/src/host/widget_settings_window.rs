//! Host orchestration for the standalone unified Widget Settings window:
//! dynamic sidebar composition from live desktop cards + Smart Stacks + Notification Center slots,
//! real-time sync on layout/settings/theme/locale changes, and async weather / folder actions.

use std::sync::{Arc, Mutex};

use nano_i18n::{UiLocale, loc3};
use shell_ui::popover::WidgetSettingsCityItem;
use shell_ui::widget_settings_window::{
    WidgetPlacementKind, WidgetSettingsEntry, WidgetSettingsWindowAction,
    WidgetSettingsWindowState,
};
use shell_widget_ir::WidgetRenderMode;
use shell_widgets::{
    WidgetCommand, detect_current_location_for_locale, localize_city_name,
    search_weather_cities_for_locale, timezone_city_coords,
};

use super::bridge::WidgetsHostBridge;
use super::controller::DesktopWidgetsController;
use super::display_helpers::localized_widget_display_name;
use super::settings_actions::desktop_card_supported_sizes;

const WEATHER_SHARED_KEYS: [&str; 6] = [
    "location_mode",
    "city",
    "lat",
    "lon",
    "unit",
    "show_details",
];

fn monitor_label_for_card(monitor_key: Option<&str>, locale: UiLocale) -> String {
    match monitor_key {
        None | Some("" | "primary") => loc3(locale, "主显示器", "主顯示器", "Primary Display").to_string(),
        Some(_) => loc3(locale, "副显示器", "副顯示器", "Secondary Display").to_string(),
    }
}

fn normalize_symbol_token(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    if clean.is_empty() || clean.len() > 16 {
        None
    } else {
        Some(clean)
    }
}

impl DesktopWidgetsController {
    /// Builds the ordered sidebar page list for the unified Widget Settings window from all
    /// currently mounted desktop cards/stacks and Notification Center slots.
    pub fn build_widget_settings_window_entries(
        &self,
        locale: UiLocale,
    ) -> Vec<WidgetSettingsEntry> {
        let templates = self.collect_templates(locale);
        let mut entries = Vec::new();

        for pcard in &self.layout.cards {
            let mon_label = monitor_label_for_card(pcard.monitor_key.as_deref(), locale);
            let stack_total = pcard.entries.len();
            for (idx, item) in pcard.entries.iter().enumerate() {
                let view_name = self
                    .cards
                    .iter()
                    .find(|c| c.card_id == pcard.card_id)
                    .and_then(|c| c.entries.iter().find(|e| e.instance_id == item.instance_id))
                    .map(|v| v.display_name.as_str());
                let display_name =
                    localized_widget_display_name(&item.widget_id, view_name, locale);
                let supported_sizes = desktop_card_supported_sizes(
                    templates
                        .iter()
                        .find(|t| t.widget_id == item.widget_id)
                        .map(|t| t.supported_sizes.clone())
                        .unwrap_or_default(),
                    pcard.size,
                );
                entries.push(WidgetSettingsEntry {
                    instance_id: item.instance_id,
                    widget_id: item.widget_id.clone(),
                    display_name,
                    placement: WidgetPlacementKind::DesktopCard {
                        card_id: pcard.card_id,
                        monitor_label: mon_label.clone(),
                        stack_position: (stack_total > 1).then_some((idx + 1, stack_total)),
                    },
                    current_size: pcard.size,
                    supported_sizes,
                    mode_override: pcard.mode_override,
                    settings: item.settings.clone(),
                    weather_detecting: false,
                    weather_searching: false,
                    weather_status_hint: None,
                    weather_search_results: Vec::new(),
                });
            }
        }

        for acc in &self.layout.accessory_slots {
            let view_name = self
                .accessory_items
                .iter()
                .find(|a| a.instance_id == acc.instance_id)
                .map(|v| v.display_name.as_str());
            let display_name = localized_widget_display_name(&acc.widget_id, view_name, locale);
            entries.push(WidgetSettingsEntry {
                instance_id: acc.instance_id,
                widget_id: acc.widget_id.clone(),
                display_name,
                placement: WidgetPlacementKind::NotificationCenter,
                current_size: acc.size,
                supported_sizes: vec![acc.size],
                mode_override: None,
                settings: acc.settings.clone(),
                weather_detecting: false,
                weather_searching: false,
                weather_status_hint: None,
                weather_search_results: Vec::new(),
            });
        }

        entries
    }

    /// Builds a full standalone [`WidgetSettingsWindowState`] snapshot (used for initial window
    /// setup and headless `--snap` visual verification).
    pub fn widget_settings_window_snapshot(
        &self,
        bridge: &Arc<dyn WidgetsHostBridge>,
        focus_instance_id: Option<u64>,
    ) -> WidgetSettingsWindowState {
        let locale = bridge.locale();
        let entries = self.build_widget_settings_window_entries(locale);
        let mut st = WidgetSettingsWindowState {
            dark: bridge.effective_dark_theme(),
            reduce_transparency: bridge.effective_reduce_transparency(),
            tiled_sidebar: bridge.tiled_sidebar(),
            locale,
            ..WidgetSettingsWindowState::default()
        };
        st.sync_entries(entries, focus_instance_id);
        st.sync_inputs_for_selected();
        st
    }

    /// Opens or focuses the unified standalone Widget Settings window selected on `focus_instance_id`.
    pub fn open_unified_widget_settings_window(
        &self,
        focus_instance_id: Option<u64>,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) -> bool {
        if !bridge.has_widget_settings_window() {
            return false;
        }
        bridge.close_popover();
        let locale = bridge.locale();
        let entries = self.build_widget_settings_window_entries(locale);
        let dark = bridge.effective_dark_theme();
        let rt = bridge.effective_reduce_transparency();
        let tiled = bridge.tiled_sidebar();
        let font = bridge.ui_font_family();

        let ctrl_weak = self.self_weak.clone();
        let bridge_cb = Arc::clone(bridge);
        let on_action: shell_ui::widget_settings_window::WidgetSettingsWindowCallback =
            Arc::new(move |act| {
                let Some(ctrl_arc) = ctrl_weak.upgrade() else {
                    return;
                };
                if let Ok(mut ctrl) = ctrl_arc.lock() {
                    ctrl.apply_widget_settings_window_action(&ctrl_arc, act, &bridge_cb);
                }
            });

        bridge.update_widget_settings_window(Box::new(move |st, tx| {
            st.dark = dark;
            st.reduce_transparency = rt;
            st.tiled_sidebar = tiled;
            st.locale = locale;
            st.on_action = Some(on_action);
            st.sync_entries(entries, focus_instance_id);
            tx.set_font_families(font, "Consolas");
            tx.wake_after(std::time::Duration::ZERO);
        }));
        bridge.present_widget_settings_window();
        true
    }

    /// Live-synchronizes an already visible unified Widget Settings window after any layout,
    /// settings, locale, or theme update.
    pub fn sync_unified_widget_settings_window(
        &self,
        focus_instance_id: Option<u64>,
        bridge: &dyn WidgetsHostBridge,
    ) {
        if !bridge.is_widget_settings_window_visible() {
            return;
        }
        let locale = bridge.locale();
        let entries = self.build_widget_settings_window_entries(locale);
        let dark = bridge.effective_dark_theme();
        let rt = bridge.effective_reduce_transparency();
        let tiled = bridge.tiled_sidebar();
        let font = bridge.ui_font_family();
        bridge.update_widget_settings_window(Box::new(move |st, tx| {
            st.dark = dark;
            st.reduce_transparency = rt;
            st.tiled_sidebar = tiled;
            st.locale = locale;
            st.sync_entries(entries, focus_instance_id);
            tx.set_font_families(font, "Consolas");
            tx.wake_after(std::time::Duration::ZERO);
        }));
    }

    /// Applies one action emitted by the standalone unified Widget Settings window.
    pub fn apply_widget_settings_window_action(
        &mut self,
        controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
        action: WidgetSettingsWindowAction,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        match action {
            WidgetSettingsWindowAction::SetOption {
                instance_id,
                key,
                value,
            } => {
                if key == "location_mode" && value != "auto" {
                    self.weather_loc_gen
                        .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                }
                self.mutate_instance_settings(instance_id, |cfg| {
                    if value.is_empty() {
                        cfg.remove(&key);
                    } else {
                        cfg.insert(key.clone(), value.clone());
                    }
                });
                if WEATHER_SHARED_KEYS.contains(&key.as_str()) {
                    self.sync_shared_weather_key(&key, &value);
                }
                self.persist_layout();
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
                if key == "location_mode" && value == "auto" {
                    self.spawn_unified_weather_detect(controller_arc, instance_id, bridge);
                }
            }
            WidgetSettingsWindowAction::SetCardSize { card_id, size } => {
                self.resize_card_in_place(card_id, size);
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
            }
            WidgetSettingsWindowAction::SetCardMode { card_id, mode } => {
                self.apply_card_mode_override(card_id, mode);
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
            }
            WidgetSettingsWindowAction::SelectWeatherCity {
                instance_id,
                city,
                lat,
                lon,
            } => {
                self.weather_loc_gen
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                self.weather_search_gen
                    .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                let updates = [
                    ("location_mode".to_string(), "manual".to_string()),
                    ("city".to_string(), city.clone()),
                    ("lat".to_string(), format!("{lat:.4}")),
                    ("lon".to_string(), format!("{lon:.4}")),
                ];
                self.apply_shared_weather_updates(instance_id, &updates);
                self.persist_layout();
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
            }
            WidgetSettingsWindowAction::DetectWeatherLocation { instance_id } => {
                self.spawn_unified_weather_detect(controller_arc, instance_id, bridge);
            }
            WidgetSettingsWindowAction::SearchWeatherCity { instance_id, query } => {
                self.spawn_unified_weather_search(instance_id, query, bridge);
            }
            WidgetSettingsWindowAction::AddCustomStockSymbol {
                instance_id,
                symbol,
            } => self.add_custom_stock_symbol(instance_id, &symbol, bridge.as_ref()),
            WidgetSettingsWindowAction::RemoveCustomStockSymbol {
                instance_id,
                symbol,
            } => self.remove_custom_stock_symbol(instance_id, &symbol, bridge.as_ref()),
            WidgetSettingsWindowAction::AddWorldCity { instance_id, entry } => {
                self.add_world_city(instance_id, &entry, bridge.as_ref());
            }
            WidgetSettingsWindowAction::RemoveWorldCity { instance_id, index } => {
                self.remove_world_city(instance_id, index, bridge.as_ref());
            }
            WidgetSettingsWindowAction::AddCountdownEvent {
                instance_id,
                title,
                date,
            } => self.add_countdown_event(instance_id, &title, &date, bridge.as_ref()),
            WidgetSettingsWindowAction::RemoveCountdownEvent { instance_id, index } => {
                self.remove_countdown_event(instance_id, index, bridge.as_ref());
            }
            WidgetSettingsWindowAction::PickPhotoFolder { instance_id } => {
                spawn_unified_photo_folder_picker(controller_arc, instance_id, bridge);
            }
            WidgetSettingsWindowAction::SelectKnownPhotoDir { instance_id, kind } => {
                if let Some(dir) = shell_win32::known_user_dir(&kind) {
                    let dir_s = dir.to_string_lossy().to_string();
                    self.mutate_instance_settings(instance_id, |cfg| {
                        cfg.insert("photo_dir".to_string(), dir_s.clone());
                    });
                    self.persist_layout();
                    self.sync_unified_widget_settings_window(None, bridge.as_ref());
                }
            }
            WidgetSettingsWindowAction::ClearPhotoFolder { instance_id } => {
                self.mutate_instance_settings(instance_id, |cfg| {
                    cfg.remove("photo_dir");
                });
                self.persist_layout();
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
            }
            WidgetSettingsWindowAction::ResetDefaults { instance_id } => {
                self.mutate_instance_settings(instance_id, |cfg| cfg.clear());
                self.persist_layout();
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
            }
            WidgetSettingsWindowAction::RemoveWidget { instance_id } => {
                self.remove_widget_instance_by_id(instance_id, bridge.as_ref());
                self.sync_unified_widget_settings_window(None, bridge.as_ref());
            }
            WidgetSettingsWindowAction::OpenWidgetGallery => {
                self.open_gallery(bridge, false);
            }
        }
    }

    fn add_custom_stock_symbol(
        &mut self,
        instance_id: u64,
        symbol: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let Some(norm) = normalize_symbol_token(symbol) else {
            return;
        };
        self.mutate_instance_settings(instance_id, |cfg| {
            let raw = cfg.get("custom_symbols").map(String::as_str).unwrap_or("");
            let mut list: Vec<String> = raw
                .split([',', '\n', ';', ' ', '，'])
                .filter_map(normalize_symbol_token)
                .collect();
            if !list.contains(&norm) && list.len() < 8 {
                list.push(norm.clone());
            }
            cfg.insert("custom_symbols".to_string(), list.join(", "));
            cfg.insert("watchlist".to_string(), "custom".to_string());
        });
        self.persist_layout();
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn remove_custom_stock_symbol(
        &mut self,
        instance_id: u64,
        symbol: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let target = symbol.trim().to_ascii_uppercase();
        self.mutate_instance_settings(instance_id, |cfg| {
            let raw = cfg.get("custom_symbols").map(String::as_str).unwrap_or("");
            let list: Vec<String> = raw
                .split([',', '\n', ';', ' ', '，'])
                .filter_map(normalize_symbol_token)
                .filter(|s| s != &target)
                .collect();
            if list.is_empty() {
                cfg.remove("custom_symbols");
                if cfg.get("watchlist").map(String::as_str) == Some("custom") {
                    cfg.insert("watchlist".to_string(), "tech".to_string());
                }
            } else {
                cfg.insert("custom_symbols".to_string(), list.join(", "));
            }
        });
        self.persist_layout();
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn add_world_city(&mut self, instance_id: u64, entry: &str, bridge: &dyn WidgetsHostBridge) {
        let clean = entry.trim().to_string();
        if clean.is_empty() {
            return;
        }
        self.mutate_instance_settings(instance_id, |cfg| {
            let mut list = read_world_cities(cfg.get("cities").map(String::as_str).unwrap_or(""));
            if list.len() < 6 && !list.iter().any(|x| x == &clean) {
                list.push(clean.clone());
            }
            cfg.insert("cities".to_string(), list.join("\n"));
        });
        self.persist_layout();
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn remove_world_city(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.mutate_instance_settings(instance_id, |cfg| {
            let mut list = read_world_cities(cfg.get("cities").map(String::as_str).unwrap_or(""));
            if index < list.len() && list.len() > 1 {
                list.remove(index);
            }
            cfg.insert("cities".to_string(), list.join("\n"));
        });
        self.persist_layout();
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn add_countdown_event(
        &mut self,
        instance_id: u64,
        title: &str,
        date: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let (t, d) = (title.trim(), date.trim());
        if t.is_empty() || d.is_empty() {
            return;
        }
        let line = format!("{t}|{d}");
        self.mutate_instance_settings(instance_id, |cfg| {
            let raw = cfg.get("custom_events").map(String::as_str).unwrap_or("");
            let mut list: Vec<String> = raw
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect();
            if list.len() < 8 {
                list.push(line.clone());
            }
            cfg.insert("custom_events".to_string(), list.join("\n"));
        });
        self.persist_layout();
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn remove_countdown_event(
        &mut self,
        instance_id: u64,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        self.mutate_instance_settings(instance_id, |cfg| {
            let raw = cfg.get("custom_events").map(String::as_str).unwrap_or("");
            let mut list: Vec<String> = raw
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect();
            if index < list.len() {
                list.remove(index);
            }
            if list.is_empty() {
                cfg.remove("custom_events");
            } else {
                cfg.insert("custom_events".to_string(), list.join("\n"));
            }
        });
        self.persist_layout();
        self.sync_unified_widget_settings_window(None, bridge);
    }

    fn apply_card_mode_override(&mut self, card_id: u64, mode: Option<WidgetRenderMode>) {
        if let Some(pcard) = self.layout.cards.iter_mut().find(|c| c.card_id == card_id) {
            pcard.mode_override = mode;
        }
        if let Some(card) = self.cards.iter_mut().find(|c| c.card_id == card_id) {
            card.mode_override = mode;
        }
        self.persist_layout();
        self.sync_ui_and_surface();
    }

    fn remove_widget_instance_by_id(&mut self, instance_id: u64, bridge: &dyn WidgetsHostBridge) {
        let mut removed = false;
        self.layout.cards.retain_mut(|card| {
            let before = card.entries.len();
            card.entries.retain(|e| e.instance_id != instance_id);
            if card.entries.len() != before {
                removed = true;
                if !card.entries.is_empty() {
                    card.active_index %= card.entries.len();
                }
            }
            !card.entries.is_empty()
        });
        if !removed {
            let before = self.layout.accessory_slots.len();
            self.layout
                .accessory_slots
                .retain(|a| a.instance_id != instance_id);
            removed = self.layout.accessory_slots.len() != before;
        }
        if removed {
            if let Some(h) = &self.runtime_handle {
                h.send(WidgetCommand::Unmount(instance_id));
            }
            self.rebuild_views_from_layout();
            self.persist_layout();
            self.sync_runtime_summary(bridge);
            self.sync_ui_and_surface();
        }
    }

    fn spawn_unified_weather_detect(
        &self,
        controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
        instance_id: u64,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        let next_gen = self
            .weather_loc_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            .wrapping_add(1);
        let gen_flag = Arc::clone(&self.weather_loc_gen);
        let ctrl_arc = Arc::clone(controller_arc);
        let bridge_w = Arc::clone(bridge);
        let locale = bridge.locale();
        std::thread::spawn(move || {
            let tz_city = shell_win32::local_timezone_city_label();
            let loc_tag = locale.code();
            let detected = detect_current_location_for_locale(tz_city, loc_tag).unwrap_or_else(|_| {
                let mut fb = timezone_city_coords(tz_city);
                fb.name = localize_city_name(&fb.name, shell_widgets::WidgetLocale::from_tag(loc_tag));
                fb
            });
            if gen_flag.load(std::sync::atomic::Ordering::Acquire) != next_gen {
                return;
            }
            let updates = [
                ("location_mode".to_string(), "auto".to_string()),
                ("city".to_string(), detected.name.clone()),
                ("lat".to_string(), format!("{:.4}", detected.lat)),
                ("lon".to_string(), format!("{:.4}", detected.lon)),
            ];
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.apply_shared_weather_updates(instance_id, &updates);
                ctrl.persist_layout();
                ctrl.sync_unified_widget_settings_window(None, bridge_w.as_ref());
            }
            let hint = match locale {
                UiLocale::ZhCn => format!("已定位到 {}", detected.name),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("已定位至 {}", detected.name),
                UiLocale::EnUs => format!("Located {}", detected.name),
            };
            bridge_w.update_widget_settings_window(Box::new(move |st, tx| {
                if let Some(e) = st.entry_mut(instance_id) {
                    e.weather_detecting = false;
                    e.weather_status_hint = Some(hint);
                }
                tx.wake_after(std::time::Duration::ZERO);
            }));
        });
    }

    fn spawn_unified_weather_search(
        &self,
        instance_id: u64,
        query: String,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) {
        let next_gen = self
            .weather_search_gen
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            .wrapping_add(1);
        let gen_flag = Arc::clone(&self.weather_search_gen);
        let bridge_w = Arc::clone(bridge);
        let locale = bridge.locale();
        std::thread::spawn(move || {
            let res = search_weather_cities_for_locale(&query, locale.code());
            if gen_flag.load(std::sync::atomic::Ordering::Acquire) != next_gen {
                return;
            }
            let (items, hint) = match res {
                Ok(list) if !list.is_empty() => {
                    let mapped: Vec<WidgetSettingsCityItem> = list
                        .into_iter()
                        .map(|c| WidgetSettingsCityItem {
                            name: c.name,
                            subtitle: if c.admin.is_empty() {
                                c.country
                            } else if c.country.is_empty() {
                                c.admin
                            } else {
                                format!("{}, {}", c.admin, c.country)
                            },
                            lat: c.lat,
                            lon: c.lon,
                        })
                        .collect();
                    let h = match locale {
                        UiLocale::ZhCn => format!("找到 {} 个匹配城市", mapped.len()),
                        UiLocale::ZhTw | UiLocale::ZhHk => format!("找到 {} 個相符城市", mapped.len()),
                        UiLocale::EnUs => format!("Found {} matching cities", mapped.len()),
                    };
                    (mapped, h)
                }
                _ => (
                    Vec::new(),
                    loc3(locale, "未找到匹配城市，请尝试英文或拼音", "找不到相符城市，請嘗試英文或拼音", "No matching cities found").to_string(),
                ),
            };
            bridge_w.update_widget_settings_window(Box::new(move |st, tx| {
                if let Some(e) = st.entry_mut(instance_id) {
                    e.weather_searching = false;
                    e.weather_search_results = items;
                    e.weather_status_hint = Some(hint);
                }
                tx.wake_after(std::time::Duration::ZERO);
            }));
        });
    }
}

fn spawn_unified_photo_folder_picker(
    controller_arc: &Arc<Mutex<DesktopWidgetsController>>,
    instance_id: u64,
    bridge: &Arc<dyn WidgetsHostBridge>,
) {
    let ctrl_arc = Arc::clone(controller_arc);
    let bridge_w = Arc::clone(bridge);
    let title = loc3(
        bridge.locale(),
        "选择小组件本地照片文件夹",
        "選擇小元件本機照片資料夾",
        "Choose Local Photo Folder for Widget",
    )
    .to_string();
    std::thread::spawn(move || {
        if let Some(path) = shell_win32::pick_folder_dialog(0, &title) {
            let dir_s = path.to_string_lossy().to_string();
            if let Ok(mut ctrl) = ctrl_arc.lock() {
                ctrl.mutate_instance_settings(instance_id, |cfg| {
                    cfg.insert("photo_dir".to_string(), dir_s.clone());
                });
                ctrl.persist_layout();
                ctrl.sync_unified_widget_settings_window(None, bridge_w.as_ref());
            }
        }
    });
}

fn read_world_cities(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        vec![
            "北京|+8|0".to_string(),
            "东京|+9|0".to_string(),
            "伦敦|0|BST".to_string(),
            "纽约|-5|EDT".to_string(),
        ]
    } else {
        raw.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::bridge::NoopWidgetsHostBridge;

    fn test_controller() -> (Arc<Mutex<DesktopWidgetsController>>, Arc<dyn WidgetsHostBridge>) {
        let ctrl = DesktopWidgetsController::new_shared(
            true,
            false,
            [0.0, 0.0, 1920.0, 1080.0],
            (0, 0),
            1.0,
            true,
            false,
        );
        let bridge: Arc<dyn WidgetsHostBridge> = Arc::new(NoopWidgetsHostBridge);
        (ctrl, bridge)
    }

    #[test]
    fn unified_settings_window_custom_stocks_and_inline_task_crud() {
        let (ctrl_arc, bridge) = test_controller();
        let (stocks_id, todo_id, first_card_id) = {
            let mut ctrl = ctrl_arc.lock().unwrap();
            let c1 = ctrl.layout.cards.first().expect("default card").card_id;
            let stocks_id = ctrl.alloc_id();
            let todo_id = ctrl.alloc_id();
            let stocks_card_id = ctrl.alloc_id();
            let todo_card_id = ctrl.alloc_id();
            ctrl.layout.cards.push(crate::host::layout_store::PersistedWidgetCard {
                card_id: stocks_card_id,
                x_dip: 40.0,
                y_dip: 40.0,
                size: shell_widget_ir::WidgetSize::Medium,
                mode_override: None,
                monitor_key: None,
                smart_rotate_enabled: false,
                active_index: 0,
                entries: vec![crate::host::layout_store::PersistedWidgetItem {
                    instance_id: stocks_id,
                    widget_id: "stocks_crypto".to_string(),
                    settings: Default::default(),
                    enabled: true,
                }],
            });
            ctrl.layout.cards.push(crate::host::layout_store::PersistedWidgetCard {
                card_id: todo_card_id,
                x_dip: 40.0,
                y_dip: 240.0,
                size: shell_widget_ir::WidgetSize::Medium,
                mode_override: None,
                monitor_key: None,
                smart_rotate_enabled: false,
                active_index: 0,
                entries: vec![crate::host::layout_store::PersistedWidgetItem {
                    instance_id: todo_id,
                    widget_id: "reminders_tasks".to_string(),
                    settings: Default::default(),
                    enabled: true,
                }],
            });
            ctrl.rebuild_views_from_layout();
            (stocks_id, todo_id, c1)
        };

        // 1. Add custom stock symbol + switch color scheme via unified settings window action.
        {
            let mut ctrl = ctrl_arc.lock().unwrap();
            ctrl.apply_widget_settings_window_action(
                &ctrl_arc,
                WidgetSettingsWindowAction::AddCustomStockSymbol {
                    instance_id: stocks_id,
                    symbol: "600519".to_string(),
                },
                &bridge,
            );
            ctrl.apply_widget_settings_window_action(
                &ctrl_arc,
                WidgetSettingsWindowAction::SetOption {
                    instance_id: stocks_id,
                    key: "color_scheme".to_string(),
                    value: "cn".to_string(),
                },
                &bridge,
            );
            ctrl.apply_widget_settings_window_action(
                &ctrl_arc,
                WidgetSettingsWindowAction::SetCardMode {
                    card_id: first_card_id,
                    mode: Some(WidgetRenderMode::Clear),
                },
                &bridge,
            );

            let entries = ctrl.build_widget_settings_window_entries(UiLocale::ZhCn);
            let stocks = entries
                .iter()
                .find(|e| e.instance_id == stocks_id)
                .expect("stocks entry");
            assert_eq!(
                stocks.settings.get("watchlist").map(String::as_str),
                Some("custom")
            );
            assert_eq!(
                stocks.settings.get("custom_symbols").map(String::as_str),
                Some("600519")
            );
            assert_eq!(
                stocks.settings.get("color_scheme").map(String::as_str),
                Some("cn")
            );
            assert_eq!(
                ctrl.layout
                    .cards
                    .iter()
                    .find(|c| c.card_id == first_card_id)
                    .and_then(|c| c.mode_override),
                Some(WidgetRenderMode::Clear)
            );
        }

        // 2. Direct in-place task Add / Edit / Delete via inline editor commit.
        {
            let mut ctrl = ctrl_arc.lock().unwrap();
            ctrl.apply_commit_inline_editor(
                todo_id,
                "add_task",
                None,
                "买咖啡",
                "",
                bridge.as_ref(),
            );
            let tasks_after_add = ctrl
                .layout
                .cards
                .iter()
                .flat_map(|c| &c.entries)
                .find(|e| e.instance_id == todo_id)
                .and_then(|e| e.settings.get("tasks_list"))
                .cloned()
                .unwrap_or_default();
            assert!(tasks_after_add.contains("买咖啡"), "got: {tasks_after_add}");

            ctrl.apply_commit_inline_editor(
                todo_id,
                "edit_task",
                Some(0),
                "买拿铁",
                "",
                bridge.as_ref(),
            );
            let tasks_after_edit = ctrl
                .layout
                .cards
                .iter()
                .flat_map(|c| &c.entries)
                .find(|e| e.instance_id == todo_id)
                .and_then(|e| e.settings.get("tasks_list"))
                .cloned()
                .unwrap_or_default();
            assert!(
                tasks_after_edit.starts_with("买拿铁"),
                "got: {tasks_after_edit}"
            );

            ctrl.apply_delete_inline_item(todo_id, "edit_task", 0, bridge.as_ref());
            let tasks_after_del = ctrl
                .layout
                .cards
                .iter()
                .flat_map(|c| &c.entries)
                .find(|e| e.instance_id == todo_id)
                .and_then(|e| e.settings.get("tasks_list"))
                .cloned()
                .unwrap_or_default();
            assert!(
                !tasks_after_del.contains("买拿铁"),
                "got: {tasks_after_del}"
            );
        }
    }
}

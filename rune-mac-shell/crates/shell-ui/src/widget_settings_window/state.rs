//! Reactive state and typed actions for the unified standalone Widget Settings window.

use std::collections::BTreeMap;
use std::sync::Arc;

use rune::TextEdit;
use shell_widget_ir::{SfSymbol, WidgetRenderMode, WidgetSize};

use crate::i18n::UiLocale;
use crate::popover::WidgetSettingsCityItem;

/// Default logical dimensions `(width, height)` matching NanoDock's main Settings window family.
pub const WIDGET_SETTINGS_WINDOW_SIZE: (f32, f32) = (860., 620.);
/// Minimum logical dimensions `(width, height)`.
pub const WIDGET_SETTINGS_WINDOW_MIN_SIZE: (f32, f32) = (720., 460.);

/// Where a configured widget instance currently lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WidgetPlacementKind {
    DesktopCard {
        card_id: u64,
        monitor_label: String,
        stack_position: Option<(usize, usize)>,
    },
    NotificationCenter,
}

/// Snapshot of one mounted desktop or Notification Center widget instance shown as a sidebar page.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetSettingsEntry {
    pub instance_id: u64,
    pub widget_id: String,
    pub display_name: String,
    pub placement: WidgetPlacementKind,
    pub current_size: WidgetSize,
    pub supported_sizes: Vec<WidgetSize>,
    pub mode_override: Option<WidgetRenderMode>,
    pub settings: BTreeMap<String, String>,
    pub weather_detecting: bool,
    pub weather_searching: bool,
    pub weather_status_hint: Option<String>,
    pub weather_search_results: Vec<WidgetSettingsCityItem>,
}

impl WidgetSettingsEntry {
    /// Returns the desktop `card_id` when this entry lives on a desktop card.
    pub fn desktop_card_id(&self) -> Option<u64> {
        match self.placement {
            WidgetPlacementKind::DesktopCard { card_id, .. } => Some(card_id),
            WidgetPlacementKind::NotificationCenter => None,
        }
    }

    /// Returns the canonical SF Symbol representing this widget in the sidebar & header.
    pub fn symbol(&self) -> SfSymbol {
        match self.widget_id.as_str() {
            "weather_air" => SfSymbol::CloudSun,
            "clock_calendar" => SfSymbol::Clock,
            "batteries_devices" => SfSymbol::Battery100,
            "reminders_tasks" => SfSymbol::ListBullet,
            "notes_quick" => SfSymbol::NoteText,
            "system_pulse" => SfSymbol::Cpu,
            "focus_pomodoro" => SfSymbol::Timer,
            "desk_hub" => SfSymbol::MusicNote,
            "stocks_crypto" => SfSymbol::ChartLineUp,
            "photos_memories" => SfSymbol::Photo,
            "shortcuts_quick" => SfSymbol::Bolt,
            "world_clock" => SfSymbol::Globe,
            "holidays_countdown" => SfSymbol::Calendar,
            "quick_translate" => SfSymbol::QuoteBubble,
            _ => SfSymbol::Sparkles,
        }
    }
}

/// Strongly typed mutation emitted by [`WidgetSettingsWindowState`] back to `feat-widgets`.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetSettingsWindowAction {
    SetOption {
        instance_id: u64,
        key: String,
        value: String,
    },
    SetCardSize {
        card_id: u64,
        size: WidgetSize,
    },
    SetCardMode {
        card_id: u64,
        mode: Option<WidgetRenderMode>,
    },
    DetectWeatherLocation {
        instance_id: u64,
    },
    SearchWeatherCity {
        instance_id: u64,
        query: String,
    },
    SelectWeatherCity {
        instance_id: u64,
        city: String,
        lat: f64,
        lon: f64,
    },
    AddCustomStockSymbol {
        instance_id: u64,
        symbol: String,
    },
    RemoveCustomStockSymbol {
        instance_id: u64,
        symbol: String,
    },
    AddWorldCity {
        instance_id: u64,
        entry: String,
    },
    RemoveWorldCity {
        instance_id: u64,
        index: usize,
    },
    AddCountdownEvent {
        instance_id: u64,
        title: String,
        date: String,
    },
    RemoveCountdownEvent {
        instance_id: u64,
        index: usize,
    },
    PickPhotoFolder {
        instance_id: u64,
    },
    SelectKnownPhotoDir {
        instance_id: u64,
        kind: String,
    },
    ClearPhotoFolder {
        instance_id: u64,
    },
    ResetDefaults {
        instance_id: u64,
    },
    RemoveWidget {
        instance_id: u64,
    },
    OpenWidgetGallery,
}

/// Callback dispatching unified widget settings mutations into `feat-widgets`.
pub type WidgetSettingsWindowCallback = Arc<dyn Fn(WidgetSettingsWindowAction) + Send + Sync>;

/// Root reactive state for the standalone unified Widget Settings window.
pub struct WidgetSettingsWindowState {
    pub dark: bool,
    pub reduce_transparency: bool,
    pub tiled_sidebar: bool,
    pub locale: UiLocale,
    pub entries: Vec<WidgetSettingsEntry>,
    pub selected_instance_id: Option<u64>,
    pub search_query: TextEdit,
    pub input_primary: TextEdit,
    pub input_secondary: TextEdit,
    pub open_popup: Option<String>,
    pub on_action: Option<WidgetSettingsWindowCallback>,
}

impl Default for WidgetSettingsWindowState {
    fn default() -> Self {
        let mut search_query = TextEdit::default();
        search_query.set_single_line(true);
        let mut input_primary = TextEdit::default();
        input_primary.set_single_line(true);
        let mut input_secondary = TextEdit::default();
        input_secondary.set_single_line(true);
        Self {
            dark: true,
            reduce_transparency: false,
            tiled_sidebar: false,
            locale: UiLocale::ZhCn,
            entries: Vec::new(),
            selected_instance_id: None,
            search_query,
            input_primary,
            input_secondary,
            open_popup: None,
            on_action: None,
        }
    }
}

impl WidgetSettingsWindowState {
    /// Selects `instance_id`, clearing transient dropdown & text buffers.
    pub fn select_instance(&mut self, instance_id: u64) {
        if self.selected_instance_id != Some(instance_id) {
            self.selected_instance_id = Some(instance_id);
            self.open_popup = None;
            self.sync_inputs_for_selected();
        }
    }

    /// Replaces mounted entries while preserving selection (or selecting `focus_instance_id` when given)
    /// and preserving in-flight weather search results / hints on matching instances.
    pub fn sync_entries(
        &mut self,
        mut next_entries: Vec<WidgetSettingsEntry>,
        focus_instance_id: Option<u64>,
    ) {
        for next in &mut next_entries {
            if let Some(prev) = self
                .entries
                .iter()
                .find(|e| e.instance_id == next.instance_id)
            {
                next.weather_detecting = prev.weather_detecting;
                next.weather_searching = prev.weather_searching;
                if next.weather_status_hint.is_none() {
                    next.weather_status_hint = prev.weather_status_hint.clone();
                }
                if next.weather_search_results.is_empty() {
                    next.weather_search_results = prev.weather_search_results.clone();
                }
            }
        }
        self.entries = next_entries;
        let prev_sel = self.selected_instance_id;
        if let Some(target) = focus_instance_id
            && self.entries.iter().any(|e| e.instance_id == target)
        {
            self.selected_instance_id = Some(target);
        } else if self
            .selected_instance_id
            .is_none_or(|id| !self.entries.iter().any(|e| e.instance_id == id))
        {
            self.selected_instance_id = self.entries.first().map(|e| e.instance_id);
        }
        if self.selected_instance_id != prev_sel {
            self.open_popup = None;
            self.sync_inputs_for_selected();
        }
    }

    /// Returns the currently selected entry (falling back to first entry if any).
    pub fn active_entry(&self) -> Option<&WidgetSettingsEntry> {
        self.selected_instance_id
            .and_then(|id| self.entries.iter().find(|e| e.instance_id == id))
            .or_else(|| self.entries.first())
    }

    /// Returns mutable access to entry `instance_id`.
    pub fn entry_mut(&mut self, instance_id: u64) -> Option<&mut WidgetSettingsEntry> {
        self.entries
            .iter_mut()
            .find(|e| e.instance_id == instance_id)
    }

    /// Pre-populates transient text inputs when switching active widget pages.
    pub fn sync_inputs_for_selected(&mut self) {
        let (p, s) = match self.active_entry() {
            Some(e) if e.widget_id == "photos_memories" => (
                e.settings.get("caption").cloned().unwrap_or_default(),
                e.settings.get("photo_dir").cloned().unwrap_or_default(),
            ),
            Some(e) if e.widget_id == "reminders_tasks" => (
                e.settings.get("list_title").cloned().unwrap_or_default(),
                String::new(),
            ),
            Some(e) if e.widget_id == "holidays_countdown" => (
                e.settings.get("custom_title").cloned().unwrap_or_default(),
                e.settings.get("custom_date").cloned().unwrap_or_default(),
            ),
            _ => (String::new(), String::new()),
        };
        self.input_primary = TextEdit::new(&p);
        self.input_primary.set_single_line(true);
        self.input_secondary = TextEdit::new(&s);
        self.input_secondary.set_single_line(true);
    }

    /// Optimistically applies an action locally and dispatches it through `on_action`.
    pub fn emit(&mut self, act: WidgetSettingsWindowAction) {
        self.open_popup = None;
        match &act {
            WidgetSettingsWindowAction::SetOption {
                instance_id,
                key,
                value,
            } => {
                if let Some(e) = self.entry_mut(*instance_id) {
                    if value.is_empty() {
                        e.settings.remove(key);
                    } else {
                        e.settings.insert(key.clone(), value.clone());
                    }
                }
            }
            WidgetSettingsWindowAction::SetCardSize { card_id, size } => {
                for e in &mut self.entries {
                    if e.desktop_card_id() == Some(*card_id) {
                        e.current_size = *size;
                    }
                }
            }
            WidgetSettingsWindowAction::SetCardMode { card_id, mode } => {
                for e in &mut self.entries {
                    if e.desktop_card_id() == Some(*card_id) {
                        e.mode_override = *mode;
                    }
                }
            }
            WidgetSettingsWindowAction::SelectWeatherCity {
                instance_id,
                city,
                lat,
                lon,
            } => {
                let loc = self.locale;
                if let Some(e) = self.entry_mut(*instance_id) {
                    e.settings
                        .insert("location_mode".to_string(), "manual".to_string());
                    e.settings.insert("city".to_string(), city.clone());
                    e.settings.insert("lat".to_string(), format!("{lat:.4}"));
                    e.settings.insert("lon".to_string(), format!("{lon:.4}"));
                    e.weather_search_results.clear();
                    e.weather_status_hint = Some(match loc {
                        UiLocale::ZhCn => format!("已切换到 {city}"),
                        UiLocale::ZhTw | UiLocale::ZhHk => format!("已切換至 {city}"),
                        UiLocale::EnUs => format!("Switched to {city}"),
                    });
                }
            }
            WidgetSettingsWindowAction::DetectWeatherLocation { instance_id } => {
                let hint = loc3(
                    self.locale,
                    "正在自动识别当前位置…",
                    "正在自動偵測目前位置…",
                    "Detecting current location…",
                )
                .to_string();
                if let Some(e) = self.entry_mut(*instance_id) {
                    e.weather_detecting = true;
                    e.weather_status_hint = Some(hint);
                }
            }
            WidgetSettingsWindowAction::SearchWeatherCity { instance_id, query } => {
                let hint = match self.locale {
                    UiLocale::ZhCn => format!("正在搜索「{query}」…"),
                    UiLocale::ZhTw | UiLocale::ZhHk => format!("正在搜尋「{query}」…"),
                    UiLocale::EnUs => format!("Searching \"{query}\"…"),
                };
                if let Some(e) = self.entry_mut(*instance_id) {
                    e.weather_searching = true;
                    e.weather_status_hint = Some(hint);
                }
            }
            WidgetSettingsWindowAction::ClearPhotoFolder { instance_id } => {
                if let Some(e) = self.entry_mut(*instance_id) {
                    e.settings.remove("photo_dir");
                }
            }
            WidgetSettingsWindowAction::ResetDefaults { instance_id } => {
                if let Some(e) = self.entry_mut(*instance_id) {
                    e.settings.clear();
                }
                self.sync_inputs_for_selected();
            }
            _ => {}
        }
        if let Some(cb) = self.on_action.clone() {
            cb(act);
        }
    }
}

pub(super) fn loc3(
    locale: UiLocale,
    cn: &'static str,
    tw: &'static str,
    en: &'static str,
) -> &'static str {
    match locale {
        UiLocale::ZhCn => cn,
        UiLocale::ZhTw | UiLocale::ZhHk => tw,
        UiLocale::EnUs => en,
    }
}

pub(super) fn setting_or<'a>(
    e: &'a WidgetSettingsEntry,
    key: &str,
    default: &'a str,
) -> &'a str {
    e.settings
        .get(key)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(default)
}

pub(super) fn setting_bool(e: &WidgetSettingsEntry, key: &str, default: bool) -> bool {
    e.settings
        .get(key)
        .and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        })
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn sample_entry(instance_id: u64, widget_id: &str, name: &str) -> WidgetSettingsEntry {
        WidgetSettingsEntry {
            instance_id,
            widget_id: widget_id.to_string(),
            display_name: name.to_string(),
            placement: WidgetPlacementKind::DesktopCard {
                card_id: instance_id,
                monitor_label: "主显示器".to_string(),
                stack_position: None,
            },
            current_size: WidgetSize::Medium,
            supported_sizes: vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
            mode_override: None,
            settings: BTreeMap::new(),
            weather_detecting: false,
            weather_searching: false,
            weather_status_hint: None,
            weather_search_results: Vec::new(),
        }
    }

    #[test]
    fn sync_entries_preserves_selection_and_falls_back_when_removed() {
        let mut st = WidgetSettingsWindowState::default();
        let e1 = sample_entry(10, "stocks_crypto", "行情观察");
        let e2 = sample_entry(20, "quick_translate", "快捷翻译");
        st.sync_entries(vec![e1.clone(), e2.clone()], Some(20));
        assert_eq!(st.selected_instance_id, Some(20));

        // Removing instance 20 falls back to first remaining entry.
        st.sync_entries(vec![e1], None);
        assert_eq!(st.selected_instance_id, Some(10));
    }

    #[test]
    fn emit_updates_local_settings_and_dispatches_callback() {
        let mut st = WidgetSettingsWindowState::default();
        st.sync_entries(vec![sample_entry(10, "stocks_crypto", "行情观察")], Some(10));
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&received);
        st.on_action = Some(Arc::new(move |act| {
            sink.lock().unwrap().push(act);
        }));

        st.emit(WidgetSettingsWindowAction::SetOption {
            instance_id: 10,
            key: "color_scheme".to_string(),
            value: "cn".to_string(),
        });
        assert_eq!(
            st.active_entry()
                .and_then(|e| e.settings.get("color_scheme"))
                .map(String::as_str),
            Some("cn")
        );
        assert_eq!(received.lock().unwrap().len(), 1);
    }
}

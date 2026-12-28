//! Settings presentation. The shell owns persistence, OS services and native dialogs.
use crate::UiLocale;
use crate::i18n::dock_menu::{DockMenuEdit, DockMenuEntry};
pub use crate::i18n::settings::Label;
use Label::*;
use macos_kit::MacTheme;
use macos_kit::chrome::{
    MacSidebarItem, MacSidebarSection, MacToolbar, MacWindowChrome,
    WindowChromeConfig,
};
use macos_kit::containers::{MacFormRow, MacGroupedForm};
use macos_kit::controls::{MacPopUpButton, MacSlider, MacSwitch};
use macos_kit::icons::MacIcon;
use rune::{Cx, El, ScrollSpec, Tx, col};
use std::sync::Arc;

#[path = "settings_archive_prompt.rs"]
mod archive_prompt;
#[path = "settings_components.rs"]
mod components;
#[path = "settings_nav.rs"]
mod nav;
#[path = "settings_search.rs"]
mod search;
#[path = "settings_shortcuts.rs"]
mod shortcuts;

pub use archive_prompt::ArchiveRecommendPrompt;
pub use nav::{window_frame, window_frame_with_controls};
pub use shortcuts::{
    RadialOptionData, ShortcutControlData, ShortcutStatus, handle_recording_key,
    key_event_to_chord, middle_hold_token_text, sector_direction_badge,
};

pub const SIZE: (f32, f32) = (880., 640.);
pub const PAGE_MONITOR_GENERAL: usize = 23;
pub const PAGE_MONITOR_GOVERNOR: usize = 24;
pub const PAGE_SEARCH_GENERAL: usize = 25;
pub const PAGE_SEARCH_INDEX: usize = 26;
pub const PAGE_ARCHIVE_GENERAL: usize = 27;
pub const PAGE_ARCHIVE_ASSOCIATION: usize = 28;
pub const PAGE_APPMGR_GENERAL: usize = 29;
pub const PAGE_COMPONENTS: usize = 30;
pub const PAGE_ISLAND_GENERAL: usize = 31;
pub const PAGE_ISLAND_APPEARANCE: usize = 32;
pub const PAGE_ISLAND_ADVANCED: usize = 33;
pub const PAGE_DOCK_STAGE_MANAGER: usize = 34;
// Keep the original scene and deep-link indices stable.
pub const PAGES: [Label; 35] = [
    General,
    Common,
    Common,
    Launcher,
    Advanced,
    Notifications,
    Exclusions,
    About,
    DockItems,
    Services,
    Features,
    Controls,
    Time,
    Data,
    DockBlock,
    NotificationBlock,
    DockContextMenu,
    Shortcuts,
    FilesGeneral,
    FilesBehavior,
    FilesIntegration,
    ShotGeneral,
    ShotAnnotation,
    MonitorGeneral,
    MonitorGovernor,
    SearchGeneral,
    SearchIndex,
    ArchiveGeneral,
    ArchiveAssociation,
    AppMgrGeneral,
    Components,
    IslandGeneral,
    IslandAppearance,
    IslandAdvanced,
    Stage,
];

fn parent(page: usize) -> Option<usize> {
    match page {
        6 => Some(0),
        8 | 14 => Some(4),
        15 => Some(5),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub enum Change {
    Set(Label, u32),
    ToggleTray(String, bool),
    ToggleAccessory(String, bool),
    ConfigureAccessory(String),
    RemoveEntry(Label, String),
    DropApps(Vec<std::path::PathBuf>),
    ControlEnabled(usize, bool),
    ControlCard(usize, bool),
    DockAction(String, Label),
    EditDockMenu(&'static str, DockMenuEdit),
    StackChoice(String, Label, usize),
    ToggleShortcut(usize, bool),
    SetShortcutChord(usize, String),
    ToggleRadialOption(String),
    RemoveRadialCustom(String),
    DropRadialApps(Vec<std::path::PathBuf>),
    ToggleMonitorRule(String, bool),
    RemoveMonitorRule(String),
    RemoveIslandShieldApp {
        exe_name: String,
        auto_detected: bool,
    },
    DropIslandShieldApps(Vec<std::path::PathBuf>),
    ArchiveEnableAndReplace,
    ArchiveDismissRecommendation,
    SaveComponents(crate::onboarding::OnboardingSelection),
    DismissFirstRunSetup,
    Command(Label),
}

#[derive(Clone)]
pub enum Control {
    Section,
    Navigate(usize),
    Link(String),
    ConfirmAction,
    CenterItem(usize, bool, bool),
    MenuEntry {
        entry: DockMenuEntry,
        first: bool,
        last: bool,
    },
    Switch(bool),
    LockedSwitch(bool),
    Choice(usize, Vec<&'static str>),
    ChoiceOwned(usize, Vec<String>),
    Step(u32, u32, u32, u32),
    Stops(u32, Vec<u32>),
    Command,
    Detail(String),
    TrayIcon(String, String, bool),
    Accessory(String, String, bool),
    Excluded(String),
    Stack(String, usize, [Label; 3]),
    DockApp {
        id: String,
        title: String,
        actions: Vec<Label>,
    },
    ShortcutBinding(ShortcutControlData),
    RadialOption(RadialOptionData),
    ProcessRule {
        process_name: String,
        action_summary: String,
        enabled: bool,
    },
    ShieldApp {
        title: String,
        subtitle: String,
        exe_name: String,
        auto_detected: bool,
    },
}

pub fn dock_menu_controls(locale: UiLocale, saved: &[(String, bool)]) -> Vec<(Label, Control)> {
    let entries = crate::i18n::dock_menu::dock_menu_entries(locale, saved);
    let mut controls = vec![
        (RestoreDockMenu, Control::Command),
        (DockMenuItems, Control::Section),
    ];
    for (index, &entry) in entries.iter().enumerate() {
        controls.push((
            DockContextMenu,
            Control::MenuEntry {
                entry,
                first: index == 0,
                last: index + 1 == entries.len(),
            },
        ));
    }
    controls.push((
        DockPreferences,
        Control::Detail(AlwaysAvailable.text(locale).to_owned()),
    ));
    controls
}

#[derive(Clone)]
pub struct SettingsData {
    pub locale: UiLocale,
    pub tiled_sidebar: bool,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub components: crate::onboarding::OnboardingSelection,
    pub onboarding_completed: bool,
    pub pages: [Vec<(Label, Control)>; PAGES.len()],
}

pub type SliderPreview = Arc<dyn Fn(Label, Option<u32>) + Send + Sync>;

#[derive(Default)]
pub struct SettingsState {
    pub data: SettingsData,
    pub page: usize,
    pub query: rune::TextEdit,
    pub search_target: Option<(usize, usize)>,
    pub on_change: Option<Arc<dyn Fn(Change) + Send + Sync>>,
    pub on_preview: Option<SliderPreview>,
    pub error: Option<String>,
    pub confirming: Option<Label>,
    pub open_list: Option<String>,
    pub sliding: Option<(Label, u32)>,
    pub recording_shortcut: Option<usize>,
    pub on_recording_changed: Option<Arc<dyn Fn(Option<usize>) + Send + Sync>>,
    pub archive_recommend_prompt: Option<ArchiveRecommendPrompt>,
    pub component_draft: crate::onboarding::OnboardingSelection,
    pub first_run_setup_locked: bool,
    pub lock_notice: Option<String>,
    pub components_saved_feedback: bool,
}

impl SettingsState {
    pub fn enter_first_run_components(&mut self) {
        self.page = PAGE_COMPONENTS;
        self.first_run_setup_locked = true;
        self.component_draft = crate::onboarding::OnboardingSelection::all_enabled();
        self.lock_notice = None;
        self.components_saved_feedback = false;
        self.query = rune::TextEdit::default();
        self.search_target = None;
        self.confirming = None;
        self.open_list = None;
        self.sliding = None;
        self.error = None;
        self.archive_recommend_prompt = None;
    }

    pub fn set_recording_shortcut(&mut self, action: Option<usize>) {
        if self.recording_shortcut != action {
            self.recording_shortcut = action;
            if let Some(cb) = &self.on_recording_changed {
                cb(action);
            }
        }
    }

    fn cancel_preview(&mut self) {
        if let Some((label, _)) = self.sliding.take()
            && let Some(preview) = &self.on_preview
        {
            preview(label, None);
        }
    }

    pub fn navigate(&mut self, page: usize) {
        if self.first_run_setup_locked && page != PAGE_COMPONENTS {
            self.lock_notice = Some(components::locked_prompt_text(self.data.locale).to_owned());
            self.page = PAGE_COMPONENTS;
            return;
        }
        self.cancel_preview();
        self.set_recording_shortcut(None);
        self.page = page;
        self.search_target = None;
        self.confirming = None;
        self.open_list = None;
        self.sliding = None;
        self.error = None;
        self.lock_notice = None;
        if page == PAGE_COMPONENTS {
            self.components_saved_feedback = false;
        }
    }

    fn send(&mut self, change: Change) {
        self.set_recording_shortcut(None);
        self.confirming = None;
        self.open_list = None;
        self.sliding = None;
        self.error = None;
        if let Some(callback) = &self.on_change {
            callback(change);
        }
    }

    fn list(
        &self,
        key: &str,
        options: &[&str],
        selected: Option<usize>,
        theme: &MacTheme,
        layer: &mut Vec<El>,
        change: impl Fn(usize) -> Change + Clone + 'static,
    ) -> El {
        let open = self.open_list.as_deref() == Some(key);
        let id = key.to_owned();
        let max_w = options.iter().map(|s| s.chars().map(|c| if c.is_ascii() { 7.2 } else { 13.5 }).sum::<f32>()).fold(0.0f32, f32::max);
        let width = if selected.is_none() { 104. } else { (max_w + 46.).clamp(188., 244.) };
        MacPopUpButton::new(format!("{key}-list"), options, selected)
            .placeholder(AppActions.text(self.data.locale))
            .width(width)
            .open(open)
            .on_toggle(move |s: &mut Self| s.open_list = (!open).then(|| id.clone()))
            .on_close(|s: &mut Self| s.open_list = None)
            .on_select(move |s: &mut Self, i, _| s.send(change(i)))
            .build_with_layer(theme, layer)
    }

    fn slider(&self, label: Label, key: &str, value: u32, stops: Vec<u32>, theme: &MacTheme) -> El {
        let sliding = self.sliding.filter(|(active, _)| *active == label);
        let current = sliding.map_or(value, |(_, v)| v);
        let selected = stops
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.abs_diff(current))
            .map_or(0, |(i, _)| i);
        let shown = stops.get(selected).copied().unwrap_or(value);
        let count = stops.len();
        let slider = MacSlider::new(format!("{key}-slider"), selected as f32)
            .range(0.0..=count.saturating_sub(1).max(1) as f32)
            .step(1.)
            .ticks((2..=12).contains(&count).then_some(count))
            .width(196.)
            .label(label.text(self.data.locale))
            .hide_label()
            .value_text(shown.to_string())
            .dragging(sliding.is_some())
            .disabled(count < 2)
            .on_change(move |s: &mut Self, position, done| {
                let Some(&next) =
                    stops.get((position.round() as usize).min(count.saturating_sub(1)))
                else {
                    return;
                };
                if done && next == value {
                    s.cancel_preview();
                    return;
                }
                if s.sliding != Some((label, next))
                    && let Some(preview) = &s.on_preview
                {
                    preview(label, Some(next));
                }
                if done {
                    s.send(Change::Set(label, next));
                } else {
                    s.sliding = Some((label, next));
                }
            })
            .build(theme);
        rune::row()
            .gap(12.)
            .center_y()
            .child(rune::text(shown.to_string()).color(theme.palette().label_primary))
            .child(slider)
    }

    fn form_row(
        &self,
        label: Label,
        control: &Control,
        theme: &MacTheme,
        index: usize,
        layer: &mut Vec<El>,
    ) -> MacFormRow {
        let locale = self.data.locale;
        let name = label.text(locale);
        let key = format!("settings-{:?}-{index}", label);
        let mut row = MacFormRow::new(name);
        if label == Label::MonitorAdminAuthorization {
            let caption = if matches!(control, Control::LockedSwitch(_)) {
                match locale {
                    UiLocale::ZhCn => "正在等待管理员授权确认…",
                    UiLocale::ZhTw | UiLocale::ZhHk => "正在等待系統管理員授權確認…",
                    UiLocale::EnUs => "Waiting for administrator authorization…",
                }
            } else {
                match locale {
                    UiLocale::ZhCn => "授予一次后可深度检查高权限进程且无需重复 UAC 弹窗",
                    UiLocale::ZhTw | UiLocale::ZhHk => "授予一次後可深度檢查高權限處理程序且無需重複 UAC 彈窗",
                    UiLocale::EnUs => "Grant once to inspect elevated processes without repeated UAC prompts",
                }
            };
            row = row.subtitle(caption);
        } else if label == Label::IslandShieldAppsEnabled {
            row = row.subtitle(match locale {
                UiLocale::ZhCn => "开启后生效；自动识别已安装与运行中的游戏，也可手动添加其他应用",
                UiLocale::ZhTw | UiLocale::ZhHk => "開啟後生效；自動識別已安裝與執行中的遊戲，也可手動新增其他應用程式",
                UiLocale::EnUs => "Active when enabled; auto-detects installed & running games, or add apps below",
            });
        }
        match control {
            Control::Switch(on) => {
                let next = u32::from(!*on);
                row = row.trailing(
                    MacSwitch::new(*on)
                        .key(format!("{key}-switch"))
                        .label(name)
                        .hide_label()
                        .on_toggle(move |s: &mut Self| s.send(Change::Set(label, next)))
                        .build(theme),
                );
            }
            Control::LockedSwitch(on) => {
                row = row.trailing(
                    rune::row()
                        .gap(8.)
                        .center_y()
                        .child(
                            rune::icon(&MacIcon::LOCK, 12.)
                                .color(theme.palette().label_tertiary),
                        )
                        .child(
                            MacSwitch::new(*on)
                                .key(format!("{key}-locked-switch"))
                                .label(name)
                                .hide_label()
                                .disabled(true)
                                .build(theme),
                        ),
                );
            }
            Control::Choice(selected, options) => {
                row = row.trailing(self.list(
                    &key,
                    options,
                    Some(*selected),
                    theme,
                    layer,
                    move |i| Change::Set(label, i as u32),
                ));
            }
            Control::ChoiceOwned(selected, options) => {
                let refs: Vec<&str> = options.iter().map(String::as_str).collect();
                let active =
                    (!refs.is_empty()).then_some((*selected).min(refs.len().saturating_sub(1)));
                row = row.trailing(self.list(
                    &key,
                    &refs,
                    active,
                    theme,
                    layer,
                    move |i| Change::Set(label, i as u32),
                ));
            }
            Control::Step(value, min, max, step) => {
                let mut stops: Vec<_> = (*min..=*max).step_by((*step).max(1) as usize).collect();
                if stops.last() != Some(max) {
                    stops.push(*max);
                }
                row = row.trailing(self.slider(label, &key, *value, stops, theme));
            }
            Control::Stops(value, stops) => {
                row = row.trailing(self.slider(label, &key, *value, stops.clone(), theme));
            }
            Control::Command => {
                row = row
                    .chevron(true)
                    .on_press(move |s: &mut Self| s.send(Change::Command(label)))
            }
            Control::Detail(value) => row = row.detail(value.clone()),
            Control::ProcessRule {
                process_name,
                action_summary,
                enabled,
            } => {
                return self.process_rule_row(process_name, action_summary, *enabled, theme, key);
            }
            Control::ShieldApp {
                title,
                subtitle,
                exe_name,
                auto_detected,
            } => {
                return self.shield_app_row(title, subtitle, exe_name, *auto_detected, theme, key);
            }
            extra => return self.extra_row(label, extra, theme, key, layer),
        }
        row.key(key)
    }

    fn extra_row(
        &self,
        label: Label,
        control: &Control,
        theme: &MacTheme,
        key: String,
        layer: &mut Vec<El>,
    ) -> MacFormRow {
        let locale = self.data.locale;
        let name = label.text(locale);
        let mut row = MacFormRow::new(name);
        match control {
            Control::Section => unreachable!(),
            Control::Navigate(page) => {
                let page = *page;
                row = row
                    .chevron(true)
                    .on_press(move |s: &mut Self| s.navigate(page));
            }
            Control::Link(detail) => {
                row = row
                    .detail(detail.clone())
                    .chevron(true)
                    .on_press(move |s: &mut Self| s.send(Change::Command(label)));
            }
            Control::ConfirmAction => {
                row = self.confirm_action_row(label, theme, &key);
            }
            Control::MenuEntry { entry, first, last } => {
                row = self.dock_menu_row(*entry, *first, *last, theme);
            }
            Control::CenterItem(id, enabled, card) => {
                let (id, enabled) = (*id, *enabled);
                let mut controls = rune::row().gap(14.).center_y();
                if enabled {
                    controls = controls.child(self.list(
                        &key,
                        &[IconOnly.text(locale), Card.text(locale)],
                        Some(*card as usize),
                        theme,
                        layer,
                        move |i| Change::ControlCard(id, i == 1),
                    ));
                }
                row = row.trailing(
                    controls.child(
                        MacSwitch::new(enabled)
                            .key(format!("{key}-enabled"))
                            .label(name)
                            .hide_label()
                            .on_toggle(move |s: &mut Self| {
                                s.send(Change::ControlEnabled(id, !enabled))
                            })
                            .build(theme),
                    ),
                );
            }
            Control::Switch(_)
            | Control::LockedSwitch(_)
            | Control::Choice(..)
            | Control::ChoiceOwned(..)
            | Control::Step(..)
            | Control::Stops(..)
            | Control::Command
            | Control::Detail(_)
            | Control::ProcessRule { .. }
            | Control::ShieldApp { .. } => unreachable!(),
            Control::Stack(path, selected, labels) => {
                let path = path.clone();
                let options = labels.map(|item| item.text(locale));
                row = row.trailing(self.list(
                    &key,
                    &options,
                    Some(*selected),
                    theme,
                    layer,
                    move |i| Change::StackChoice(path.clone(), label, i),
                ));
            }
            Control::DockApp { id, title, actions } => {
                let options: Vec<_> = actions.iter().map(|a| a.text(locale)).collect();
                let actions = actions.clone();
                let id = id.clone();
                row = MacFormRow::new(title.clone()).trailing(self.list(
                    &key,
                    &options,
                    None,
                    theme,
                    layer,
                    move |i| Change::DockAction(id.clone(), actions[i]),
                ));
            }
            Control::Excluded(process) => {
                let process = process.clone();
                row = MacFormRow::new(process.clone())
                    .detail(Remove.text(locale))
                    .on_press(move |s: &mut Self| {
                        s.send(Change::RemoveEntry(label, process.clone()))
                    });
            }
            Control::Accessory(id, caption, shown) => {
                return self.accessory_row(id, caption, *shown, theme, key);
            }
            Control::TrayIcon(id, caption, pinned) => {
                let id = id.clone();
                let next = !*pinned;
                row = MacFormRow::new(caption.clone()).trailing(
                    MacSwitch::new(*pinned)
                        .key(format!("{key}-tray"))
                        .label(caption.clone())
                        .hide_label()
                        .on_toggle(move |s: &mut Self| s.send(Change::ToggleTray(id.clone(), next)))
                        .build(theme),
                );
            }
            Control::ShortcutBinding(data) => {
                return shortcuts::shortcut_row(self, label, data, theme, key);
            }
            Control::RadialOption(data) => {
                return shortcuts::radial_option_row(self, data, theme, key);
            }
        }
        row.key(key)
    }

    fn confirm_action_row(&self, label: Label, theme: &MacTheme, key: &str) -> MacFormRow {
        let locale = self.data.locale;
        let row = MacFormRow::new(label.text(locale));
        if self.confirming != Some(label) {
            return row
                .chevron(true)
                .on_press(move |s: &mut Self| s.confirming = Some(label));
        }
        let mut buttons = rune::row()
            .key(format!("{key}-confirm-actions"))
            .gap(16.)
            .center_y()
            .shrink_by(0.0);
        for action in [Cancel, Confirm] {
            let name = action.text(locale);
            buttons = buttons.child(
                rune::row()
                    .key(format!("{key}-{action:?}"))
                    .h(28.)
                    .px(6.)
                    .shrink_by(0.0)
                    .center()
                    .role("button")
                    .label(name)
                    .hit()
                    .on_press(move |s: &mut Self| {
                        s.confirming = None;
                        if action == Confirm {
                            s.send(Change::Command(label));
                        }
                    })
                    .child(rune::text(name).color(if action == Confirm {
                        rune::Color::p3(0.87, 0.19, 0.16)
                    } else {
                        theme.accent_color()
                    })),
            );
        }
        row.trailing(buttons)
    }

    fn process_rule_row(
        &self,
        process_name: &str,
        action_summary: &str,
        enabled: bool,
        theme: &MacTheme,
        key: String,
    ) -> MacFormRow {
        let locale = self.data.locale;
        let toggle_name = process_name.to_owned();
        let remove_name = process_name.to_owned();
        let remove_label = Remove.text(locale);
        let trailing = rune::row()
            .gap(10.)
            .center_y()
            .child(
                MacSwitch::new(enabled)
                    .key(format!("{key}-enabled"))
                    .label(process_name.to_owned())
                    .hide_label()
                    .on_toggle(move |s: &mut Self| {
                        s.send(Change::ToggleMonitorRule(toggle_name.clone(), !enabled))
                    })
                    .build(theme),
            )
            .child(
                rune::row()
                    .key(format!("{key}-remove"))
                    .role("button")
                    .label(format!("{remove_label} · {process_name}"))
                    .size(26., 26.)
                    .radius(7.)
                    .center()
                    .hover(theme.palette().label_primary.alpha(0.10))
                    .hit()
                    .on_press(move |s: &mut Self| {
                        s.send(Change::RemoveMonitorRule(remove_name.clone()))
                    })
                    .child(
                        rune::icon(&MacIcon::TRASH, 13.).color(theme.palette().label_secondary),
                    ),
            );
        MacFormRow::new(process_name.to_owned())
            .subtitle(action_summary.to_owned())
            .trailing(trailing)
            .key(key)
    }

    fn shield_app_row(
        &self,
        title: &str,
        subtitle: &str,
        exe_name: &str,
        auto_detected: bool,
        theme: &MacTheme,
        key: String,
    ) -> MacFormRow {
        let remove_exe = exe_name.to_owned();
        let remove_label = Remove.text(self.data.locale);
        let trailing = rune::row()
            .key(format!("{key}-remove"))
            .role("button")
            .label(format!("{remove_label} · {title}"))
            .size(26., 26.)
            .radius(7.)
            .center()
            .hover(theme.palette().label_primary.alpha(0.10))
            .hit()
            .on_press(move |s: &mut Self| {
                s.send(Change::RemoveIslandShieldApp {
                    exe_name: remove_exe.clone(),
                    auto_detected,
                })
            })
            .child(rune::icon(&MacIcon::TRASH, 13.).color(theme.palette().label_secondary));
        MacFormRow::new(title.to_owned())
            .subtitle(subtitle.to_owned())
            .trailing(trailing)
            .key(key)
    }

    fn dock_menu_row(
        &self,
        entry: DockMenuEntry,
        first: bool,
        last: bool,
        theme: &MacTheme,
    ) -> MacFormRow {
        let locale = self.data.locale;
        let DockMenuEntry { id, title, visible } = entry;
        let mut actions = rune::row().gap(6.).center_y();
        for (action, icon, change, disabled) in [
            (MoveUp, &MacIcon::CHEVRON_UP, DockMenuEdit::Up, first),
            (MoveDown, &MacIcon::CHEVRON_DOWN, DockMenuEdit::Down, last),
        ] {
            let help = action.text(locale);
            let button = rune::row()
                .key(format!("dock-menu-{id}-{action:?}"))
                .size(28., 28.)
                .center()
                .radius(8.)
                .role("button")
                .label(format!("{help} · {title}"))
                .help(help)
                .child(rune::icon(icon, 13.).color(theme.palette().label_primary));
            actions = actions.child(if disabled {
                button.opacity(0.25).inert()
            } else {
                button
                    .hover(theme.accent_color().alpha(0.14))
                    .on_press(move |s: &mut Self| s.send(Change::EditDockMenu(id, change)))
            });
        }
        MacFormRow::new(title).trailing(
            actions.child(
                MacSwitch::new(visible)
                    .key(format!("dock-menu-{id}-enabled"))
                    .label(title)
                    .hide_label()
                    .on_toggle(move |s: &mut Self| {
                        s.send(Change::EditDockMenu(id, DockMenuEdit::Visible(!visible)))
                    })
                    .build(theme),
            ),
        )
    }

    fn accessory_row(
        &self,
        id: &str,
        caption: &str,
        shown: bool,
        theme: &MacTheme,
        key: String,
    ) -> MacFormRow {
        let locale = self.data.locale;
        let configure = id.to_owned();
        let toggle = id.to_owned();
        let next = !shown;
        let options = WidgetOptions.text(locale);
        let row = MacFormRow::new(caption.to_owned()).trailing(
            rune::row()
                .gap(12.0)
                .center_y()
                .child(
                    rune::row()
                        .key(format!("{key}-configure"))
                        .role("button")
                        .label(options)
                        .h(28.0)
                        .center()
                        .hit()
                        .on_press(move |s: &mut Self| {
                            s.send(Change::ConfigureAccessory(configure.clone()))
                        })
                        .child(
                            rune::text(options).color(crate::colors::accent_blue_for(theme.dark)),
                        ),
                )
                .child(
                    MacSwitch::new(shown)
                        .key(format!("{key}-shown"))
                        .label(caption.to_owned())
                        .hide_label()
                        .on_toggle(move |s: &mut Self| {
                            s.send(Change::ToggleAccessory(toggle.clone(), next))
                        })
                        .build(theme),
                ),
        );
        row.key(key)
    }
}

fn build_standard_page_content(
    s: &SettingsState,
    page: usize,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> El {
    let locale = s.data.locale;
    let mut viewport = col()
        .key(format!("settings-page-{page}"))
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_fade(rune::ScrollFade::feather(16.));
    if page == 2 {
        viewport = viewport.on_drop_files(|s: &mut SettingsState, paths, _| {
            s.send(Change::DropApps(paths.to_vec()))
        });
    } else if page == 17 {
        viewport = viewport.on_drop_files(|s: &mut SettingsState, paths, _| {
            s.send(Change::DropRadialApps(paths.to_vec()))
        });
    } else if page == PAGE_ISLAND_GENERAL {
        viewport = viewport.on_drop_files(|s: &mut SettingsState, paths, _| {
            s.send(Change::DropIslandShieldApps(paths.to_vec()))
        });
    }
    // Keep the bottom inset inside the measured scroll content.
    let mut content = col().w_full().padding(22.).gap(16.);
    if let Some(up) = parent(page) {
        content = content.child(
            MacGroupedForm::new()
                .key("settings-back")
                .row(
                    MacFormRow::new(format!(
                        "‹  {} · {}",
                        Back.text(locale),
                        PAGES[up].text(locale)
                    ))
                    .key("settings-parent")
                    .on_press(move |s: &mut SettingsState| s.navigate(up)),
                )
                .build(theme),
        );
    }
    if let Some(error) = &s.error {
        content = content.child(
            MacGroupedForm::new()
                .key("settings-error")
                .row(MacFormRow::new(Failed.text(locale)).subtitle(error.clone()))
                .build(theme),
        );
    }
    let mut form = MacGroupedForm::new().key(format!("settings-form-{page}"));
    let mut filled = false;
    for (i, (label, control)) in s.data.pages[page].iter().enumerate() {
        if matches!(control, Control::Section) {
            if filled {
                content = content.child(form.build(theme));
            }
            form = MacGroupedForm::new()
                .key(format!("settings-group-{page}-{label:?}"))
                .header(label.text(locale));
            filled = false;
        } else {
            let mut row = s.form_row(*label, control, theme, i, layer);
            if s.search_target == Some((page, i)) {
                row = row.leading(rune::el().size(4., 18.).radius(2.).fill(theme.accent_color()));
            }
            form = form.row(row);
            filled = true;
        }
    }
    if filled {
        content = content.child(form.build(theme));
    }
    viewport.child(content)
}

pub fn view(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    cx.zoom(crate::tokens::shell_scale() as f32);
    let locale = s.data.locale;
    let theme = MacTheme {
        dark: s.data.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: s.data.reduce_transparency,
        ..Default::default()
    };
    let page = if s.first_run_setup_locked {
        PAGE_COMPONENTS
    } else {
        s.page.min(PAGES.len() - 1)
    };
    let mut layer = Vec::new();
    let title = search::page_name(page, locale);
    let main_content = if page == PAGE_COMPONENTS {
        components::build_components_content(s, &theme)
    } else {
        build_standard_page_content(s, page, &theme, &mut layer)
    };
    let chrome = MacWindowChrome::new(WindowChromeConfig::UnifiedToolbar)
        .key("settings-window")
        .title(title)
        .shadow_headroom(Some(0.))
        .hide_traffic_lights(true)
        .toolbar(MacToolbar::new().trailing_inset(crate::win_controls::WIN_CTRL_GROUP_W_DIP))
        .sidebar(nav::navigation(s, &theme).h_full().min_h(0.))
        .content(main_content)
        .build(&theme);
    let win_controls = crate::win_controls::pin_top_right_controls(
        "settings-win-controls-top-right",
        crate::win_controls::build_caption_controls(
            "settings",
            crate::win_controls::WinControlsStyle {
                locale,
                dark: s.data.dark,
                reduce_transparency: s.data.reduce_transparency,
                window_active: true,
            },
            |_: &mut SettingsState, tx: &mut Tx| tx.minimize(),
            |_: &mut SettingsState, tx: &mut Tx| tx.toggle_maximized(),
            |s: &mut SettingsState, tx: &mut Tx| {
                s.cancel_preview();
                s.set_recording_shortcut(None);
                if s.first_run_setup_locked {
                    s.first_run_setup_locked = false;
                    s.lock_notice = None;
                    s.send(Change::DismissFirstRunSetup);
                }
                tx.close_window();
            },
        ),
    );
    if !s.first_run_setup_locked
        && let Some(modal) = archive_prompt::build_overlay(s, &theme)
    {
        layer.push(modal);
    }
    window_frame_with_controls(chrome, win_controls, layer, &theme)
        .on_key_preview(shortcuts::handle_recording_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::Mutex;

    fn click(rt: &mut Runtime<SettingsState>, t: &mut f64, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        *t += 0.25;
        rt.frame(*t);
    }

    #[test]
    fn nanoshot_pages_preserve_existing_indices_and_support_choice_owned() {
        assert_eq!(PAGES.len(), 35);
        assert_eq!(PAGES[0], Label::General);
        assert_eq!(PAGES[17], Label::Shortcuts);
        assert_eq!(PAGES[18], Label::FilesGeneral);
        assert_eq!(PAGES[21], Label::ShotGeneral);
        assert_eq!(PAGES[22], Label::ShotAnnotation);
        assert_eq!(PAGES[23], Label::MonitorGeneral);
        assert_eq!(PAGES[24], Label::MonitorGovernor);
        assert_eq!(PAGES[PAGE_SEARCH_GENERAL], Label::SearchGeneral);
        assert_eq!(PAGES[PAGE_SEARCH_INDEX], Label::SearchIndex);
        assert_eq!(PAGES[PAGE_ARCHIVE_GENERAL], Label::ArchiveGeneral);
        assert_eq!(PAGES[PAGE_ARCHIVE_ASSOCIATION], Label::ArchiveAssociation);
        assert_eq!(PAGES[PAGE_APPMGR_GENERAL], Label::AppMgrGeneral);
        assert_eq!(PAGES[PAGE_COMPONENTS], Label::Components);
        assert_eq!(PAGES[PAGE_ISLAND_GENERAL], Label::IslandGeneral);
        assert_eq!(PAGES[PAGE_ISLAND_APPEARANCE], Label::IslandAppearance);
        assert_eq!(PAGES[PAGE_ISLAND_ADVANCED], Label::IslandAdvanced);
        assert_eq!(PAGES[PAGE_DOCK_STAGE_MANAGER], Label::Stage);

        let events = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&events);
        let mut state = SettingsState {
            page: 22,
            on_change: Some(Arc::new(move |ev| log.lock().unwrap().push(ev))),
            ..Default::default()
        };
        state.data.pages[21] = vec![
            (Label::ShotCaptureSection, Control::Section),
            (Label::ShotEnabled, Control::Switch(true)),
            (
                Label::ShotSaveDirectory,
                Control::Detail("C:\\Screenshots".into()),
            ),
            (Label::ShotChooseSaveDirectory, Control::Command),
        ];
        state.data.pages[22] = vec![
            (Label::ShotOcrSection, Control::Section),
            (
                Label::ShotOcrLanguage,
                Control::ChoiceOwned(
                    0,
                    vec![
                        "跟随系统首选语言".into(),
                        "简体中文 (zh-Hans-CN)".into(),
                        "English (en-US)".into(),
                    ],
                ),
            ),
            (Label::ShotClearHistory, Control::ConfirmAction),
        ];
        state.data.pages[PAGE_APPMGR_GENERAL] = vec![
            (Label::General, Control::Section),
            (Label::AppMgrEnabled, Control::Switch(true)),
            (Label::AppMgrScanLeftovers, Control::Switch(true)),
        ];

        let mut rt = Runtime::new(state, view, SIZE, Env::new(true, 1.0));
        let mut t = 0.0;
        rt.frame(t);

        // Sidebar exposes the dedicated NanoShot, NanoSearch, NanoArchive & NanoAppManager groups.
        assert!(rt.find("settings-nav-ShotGroup").is_some());
        assert!(rt.find("settings-tab-21").is_some());
        assert!(rt.find("settings-tab-22").is_some());
        assert!(rt.find("settings-nav-NanoSearch").is_some());
        assert!(rt.find("settings-tab-25").is_some());
        assert!(rt.find("settings-tab-26").is_some());
        assert!(rt.find("settings-nav-NanoArchive").is_some());
        assert!(rt.find("settings-tab-27").is_some());
        assert!(rt.find("settings-tab-28").is_some());
        assert!(rt.find("settings-nav-NanoAppManager").is_some());
        assert!(rt.find("settings-tab-29").is_some());

        // Selecting an owned dynamic OCR option emits Change::Set(ShotOcrLanguage, idx).
        click(&mut rt, &mut t, "settings-ShotOcrLanguage-1-list");
        assert!(rt.state.open_list.is_some());
        click(&mut rt, &mut t, "popup-opt-2");
        assert!(rt.state.open_list.is_none());

        // ConfirmAction requires two clicks (enter confirm -> click Confirm).
        click(&mut rt, &mut t, "settings-ShotClearHistory-2");
        assert_eq!(rt.state.confirming, Some(Label::ShotClearHistory));
        click(&mut rt, &mut t, "settings-ShotClearHistory-2-Confirm");
        assert_eq!(rt.state.confirming, None);

        // Search matches owned dynamic choice strings on page 22 and NanoAppManager keywords on page 29.
        rt.state.query = rune::TextEdit::new("zh-Hans");
        let hits = search::matches_for(&rt.state);
        assert!(
            hits.iter().any(|(page, idx, _)| *page == 22 && *idx == 1),
            "expected ChoiceOwned OCR option to be searchable, got {hits:?}"
        );
        for keyword in ["卸载", "残留", "应用管理"] {
            rt.state.query = rune::TextEdit::new(keyword);
            let app_hits = search::matches_for(&rt.state);
            assert!(
                app_hits.iter().any(|(page, _, _)| *page == PAGE_APPMGR_GENERAL),
                "expected keyword `{keyword}` to hit PAGE_APPMGR_GENERAL, got {app_hits:?}"
            );
        }
        rt.state.data.locale = UiLocale::EnUs;
        rt.state.query = rune::TextEdit::new("App Manager");
        assert!(
            search::matches_for(&rt.state)
                .iter()
                .any(|(page, _, _)| *page == PAGE_APPMGR_GENERAL)
        );

        let log = events.lock().unwrap();
        assert!(
            matches!(log.first(), Some(Change::Set(Label::ShotOcrLanguage, 2))),
            "{log:?}"
        );
        assert!(
            matches!(log.get(1), Some(Change::Command(Label::ShotClearHistory))),
            "{log:?}"
        );
    }

    #[test]
    fn dock_stage_manager_page_tab_and_four_locale_labels() {
        for &locale in UiLocale::ALL {
            for label in [
                Label::StageSectionThumbnails, Label::StageShowThumbnails, Label::StageLiveThumbnails,
                Label::StageSectionAnimation, Label::StageAnimMode, Label::StageSpringPreset,
                Label::StageSectionBehavior, Label::StageShowRecentApps, Label::StageClickWallpaperDesktop,
                Label::StageWindowGrouping, Label::StageForceLeftMonitors,
            ] {
                assert!(!label.text(locale).trim().is_empty(), "{label:?} empty for {locale:?}");
            }
        }
        let mut state = SettingsState { page: PAGE_DOCK_STAGE_MANAGER, ..Default::default() };
        state.data.pages[PAGE_DOCK_STAGE_MANAGER] = vec![(Label::Stage, Control::Switch(true))];
        let mut rt = Runtime::new(state, view, SIZE, Env::new(true, 1.));
        rt.frame(0.);
        assert!(rt.find("settings-tab-34").is_some());
        assert!(rt.find("settings-Stage-0-switch").is_some());
    }
}

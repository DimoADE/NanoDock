//! Standalone windowless Rune host spec for the unified Desktop & Notification Center
//! Widget Settings window (`"widget_settings"`), matching NanoDock's main Settings window chrome.

use crate::app::standalone;
use shell_ui::widget_settings_window::{
    WIDGET_SETTINGS_WINDOW_MIN_SIZE, WIDGET_SETTINGS_WINDOW_SIZE, WidgetSettingsWindowState, view,
};

type WidgetSettingsScene = (&'static str, fn(&mut WidgetSettingsWindowState));

const WIDGET_SETTINGS_SCENES: &[WidgetSettingsScene] = &[
    ("wset-light", |s: &mut WidgetSettingsWindowState| {
        s.dark = false;
        s.reduce_transparency = false;
    }),
    ("wset-dark", |s: &mut WidgetSettingsWindowState| {
        s.dark = true;
        s.reduce_transparency = false;
    }),
    ("wset-rt", |s: &mut WidgetSettingsWindowState| {
        s.dark = true;
        s.reduce_transparency = true;
    }),
    ("wset-stocks-dark", |s: &mut WidgetSettingsWindowState| {
        s.dark = true;
        s.reduce_transparency = false;
        if !s.entries.iter().any(|e| e.widget_id == "stocks_crypto") {
            seed_snapshot_entries_for_headless(s);
        }
        if let Some(e) = s.entries.iter().find(|e| e.widget_id == "stocks_crypto") {
            let id = e.instance_id;
            s.select_instance(id);
        }
    }),
    ("wset-translate-light", |s: &mut WidgetSettingsWindowState| {
        s.dark = false;
        s.reduce_transparency = false;
        if !s.entries.iter().any(|e| e.widget_id == "quick_translate") {
            seed_snapshot_entries_for_headless(s);
        }
        if let Some(e) = s.entries.iter().find(|e| e.widget_id == "quick_translate") {
            let id = e.instance_id;
            s.select_instance(id);
        }
    }),
];

#[cfg(feature = "feat-widgets")]
pub(crate) fn widget_settings_spec(
    runtime: &std::sync::Arc<crate::state::ShellRuntime>,
    visible: bool,
    widgets_host: &crate::features::widgets_bridge::WidgetsHostHandle,
) -> rune::AnyWindowSpec {
    let spec = rune::AppSpec {
        scenes: WIDGET_SETTINGS_SCENES,
        ..rune::AppSpec::new(
            "NanoDock · Widget Settings",
            WIDGET_SETTINGS_WINDOW_SIZE,
            WidgetSettingsWindowState::default,
            view,
        )
    };
    let initial = if runtime.is_headless && visible {
        let mut snap = widgets_host
            .lock()
            .widget_settings_window_snapshot(widgets_host.bridge(), None);
        if snap.entries.is_empty() {
            seed_snapshot_entries_for_headless(&mut snap);
        }
        snap
    } else {
        WidgetSettingsWindowState::default()
    };
    let mut app = standalone::app(spec).init(move || initial);
    if !runtime.is_headless {
        let tracked_hwnd = std::sync::Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let tracked_open = std::sync::Arc::clone(&tracked_hwnd);
        let rt_open = std::sync::Arc::downgrade(runtime);
        let tracked_rel = std::sync::Arc::clone(&tracked_hwnd);
        let rt_rel = std::sync::Arc::downgrade(runtime);
        app = app
            .windowless()
            .release_gpu_when_closed()
            .on_window(move |handle| {
                if let Some(hwnd) = crate::app::bootstrap::extract_win32_hwnd(handle) {
                    standalone::prepare_window(hwnd);
                    let prev = tracked_open.swap(hwnd, std::sync::atomic::Ordering::AcqRel);
                    if prev != 0 && prev != hwnd {
                        shell_win32::unregister_own_app_window(prev);
                        crate::state::window_focus::unregister_focus_window(
                            "widget_settings",
                            prev,
                        );
                    }
                    shell_win32::register_own_app_window(
                        hwnd,
                        shell_win32::OwnAppWindowSpec::new(
                            shell_win32::OWN_APP_ID_WIDGETS,
                            "NanoDock · Widget Settings",
                        ),
                    );
                    crate::state::window_focus::register_focus_window("widget_settings", hwnd);
                    if let Some(rt) = rt_open.upgrade() {
                        rt.request_tracker_refresh(false);
                        if prev != 0 && prev != hwnd {
                            rt.notify_stage_manager_own_app_closed(prev);
                        }
                        rt.notify_stage_manager_own_app_shown(hwnd);
                    }
                }
            })
            .on_window_released(move |_handle| {
                let prev = tracked_rel.swap(0, std::sync::atomic::Ordering::AcqRel);
                if prev != 0 {
                    shell_win32::unregister_own_app_window(prev);
                    crate::state::window_focus::unregister_focus_window("widget_settings", prev);
                    if let Some(rt) = rt_rel.upgrade() {
                        rt.request_tracker_refresh(false);
                        rt.notify_stage_manager_own_app_closed(prev);
                    }
                }
            });
    }
    let handle = app.handle();
    let initial_font = runtime
        .stores
        .settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .font;
    let font = match initial_font {
        1 => "Segoe UI",
        2 => "Microsoft YaHei",
        _ => "system-ui",
    };
    handle.update(move |_, tx| tx.set_font_families(font, "Consolas"));
    let _ = runtime.windows.widget_settings.set(handle);
    rune::WindowSpec::from_app("widget_settings", app)
        .options(standalone::options(
            runtime,
            WIDGET_SETTINGS_WINDOW_SIZE,
            WIDGET_SETTINGS_WINDOW_MIN_SIZE,
            visible,
            0,
        ))
        .boxed()
}

#[cfg(feature = "feat-widgets")]
pub(crate) fn has_widget_settings_window(runtime: &crate::state::ShellRuntime) -> bool {
    std::sync::OnceLock::get(&runtime.windows.widget_settings).is_some()
}

#[cfg(feature = "feat-widgets")]
pub(crate) fn is_widget_settings_window_visible(runtime: &crate::state::ShellRuntime) -> bool {
    std::sync::OnceLock::get(&runtime.windows.widget_settings)
        .is_some_and(rune::AppHandle::is_visible)
}

#[cfg(feature = "feat-widgets")]
pub(crate) fn update_widget_settings_window(
    runtime: &crate::state::ShellRuntime,
    edit: feat_widgets::host::bridge::WidgetSettingsWindowEditFn,
) {
    if let Some(handle) = std::sync::OnceLock::get(&runtime.windows.widget_settings) {
        let edit = std::sync::Mutex::new(Some(edit));
        handle.update(move |s, tx| {
            if let Ok(mut g) = edit.lock()
                && let Some(f) = g.take()
            {
                f(s, tx);
            }
        });
    }
}

#[cfg(feature = "feat-widgets")]
pub(crate) fn present_widget_settings_window(runtime: &crate::state::ShellRuntime) {
    if let Some(handle) = std::sync::OnceLock::get(&runtime.windows.widget_settings) {
        let hwnd = crate::state::window_focus::last_focused_hwnd("widget_settings");
        crate::state::window_focus::present_window_handle(handle, hwnd);
        if hwnd != 0 {
            runtime.notify_stage_manager_own_app_shown(hwnd);
        }
    }
}

#[cfg(feature = "feat-widgets")]
fn seed_snapshot_entries_for_headless(st: &mut WidgetSettingsWindowState) {
    use shell_ui::widget_settings_window::{WidgetPlacementKind, WidgetSettingsEntry};
    use shell_widget_ir::WidgetSize;
    use std::collections::BTreeMap;

    let mut stocks_cfg = BTreeMap::new();
    stocks_cfg.insert("color_scheme".to_string(), "cn".to_string());
    stocks_cfg.insert("watchlist".to_string(), "custom".to_string());
    stocks_cfg.insert("custom_symbols".to_string(), "AAPL, NVDA, 600519, 0700.HK".to_string());

    let mut wx_cfg = BTreeMap::new();
    wx_cfg.insert("location_mode".to_string(), "auto".to_string());
    wx_cfg.insert("city".to_string(), "上海".to_string());

    let entries = vec![
        WidgetSettingsEntry {
            instance_id: 101,
            widget_id: "weather_air".to_string(),
            display_name: "天气与空气".to_string(),
            placement: WidgetPlacementKind::DesktopCard {
                card_id: 1,
                monitor_label: "主显示器".to_string(),
                stack_position: None,
            },
            current_size: WidgetSize::Medium,
            supported_sizes: vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
            mode_override: None,
            settings: wx_cfg,
            weather_detecting: false,
            weather_searching: false,
            weather_status_hint: None,
            weather_search_results: Vec::new(),
        },
        WidgetSettingsEntry {
            instance_id: 102,
            widget_id: "stocks_crypto".to_string(),
            display_name: "行情观察".to_string(),
            placement: WidgetPlacementKind::DesktopCard {
                card_id: 2,
                monitor_label: "主显示器".to_string(),
                stack_position: None,
            },
            current_size: WidgetSize::Medium,
            supported_sizes: vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large],
            mode_override: None,
            settings: stocks_cfg,
            weather_detecting: false,
            weather_searching: false,
            weather_status_hint: None,
            weather_search_results: Vec::new(),
        },
        WidgetSettingsEntry {
            instance_id: 103,
            widget_id: "quick_translate".to_string(),
            display_name: "快捷翻译".to_string(),
            placement: WidgetPlacementKind::DesktopCard {
                card_id: 3,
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
        },
        WidgetSettingsEntry {
            instance_id: 104,
            widget_id: "reminders_tasks".to_string(),
            display_name: "待办事项".to_string(),
            placement: WidgetPlacementKind::DesktopCard {
                card_id: 4,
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
        },
        WidgetSettingsEntry {
            instance_id: 201,
            widget_id: "clock_calendar".to_string(),
            display_name: "时钟与日程".to_string(),
            placement: WidgetPlacementKind::NotificationCenter,
            current_size: WidgetSize::AccRect,
            supported_sizes: vec![WidgetSize::AccRect],
            mode_override: None,
            settings: BTreeMap::new(),
            weather_detecting: false,
            weather_searching: false,
            weather_status_hint: None,
            weather_search_results: Vec::new(),
        },
    ];
    st.sync_entries(entries, Some(101));
}

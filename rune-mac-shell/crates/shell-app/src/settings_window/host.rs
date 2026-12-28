use crate::{
    app::standalone,
    popovers::{PopoverController, apply_locale_everywhere},
    spotlight::SpotlightController,
    state::ShellRuntime,
};
use rune::{AnyWindowSpec, AppSpec, WindowSpec};
use shell_ui::{
    UiLocale,
    settings_window::{self, Change, Label, SettingsState},
};
use std::sync::{Arc, Mutex};

type OpenSettingsWindowFn = Arc<dyn Fn(Option<usize>) + Send + Sync>;

static OPEN_SETTINGS_WINDOW_HOOK: Mutex<Option<OpenSettingsWindowFn>> = Mutex::new(None);

/// Opens a new standalone NanoDock Settings window at `page`, returning `true` when wired.
pub fn open_settings_window_now(page: Option<usize>) -> bool {
    let cb = OPEN_SETTINGS_WINDOW_HOOK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(open) = cb {
        open(page);
        true
    } else {
        false
    }
}

/// Clears the Settings window factory hook on shell teardown.
pub fn clear_settings_window_hook() {
    *OPEN_SETTINGS_WINDOW_HOOK
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
}

fn handle_change(
    change: Change,
    rt: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
    spot: &Arc<Mutex<SpotlightController>>,
) -> Result<(), String> {
    match change {
        Change::Set(Label::Language, i) => {
            if let Some(locale) = UiLocale::ALL.get(i as usize) {
                apply_locale_everywhere(*locale, rt, pop, spot);
            }
        }
        Change::Set(label, v)
            if crate::state::settings_pages::stage_pages::is_stage_manager_setting(label) =>
        {
            crate::state::settings_pages::stage_pages::handle_stage_manager_setting_change(
                label, v, rt,
            );
        }
        Change::ToggleTray(id, on) => {
            rt.set_tray_pinned(&id, on);
        }
        Change::Command(Label::NotificationSettings) => {
            shell_win32::open_settings_uri("ms-settings:notifications")
                .map_err(|e| e.to_string())?;
        }
        Change::ConfigureAccessory(id) => {
            #[cfg(feature = "feat-widgets")]
            if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
                host.lock()
                    .open_accessory_settings_on_monitor(&id, None, host.bridge());
            }
            #[cfg(not(feature = "feat-widgets"))]
            let _ = id;
        }
        Change::Set(Label::WidgetMono, value) => {
            #[cfg(feature = "feat-widgets")]
            if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
                host.set_aod_mode(value != 0);
            }
            #[cfg(not(feature = "feat-widgets"))]
            let _ = value;
        }
        Change::Command(Label::EditAccessories) => {
            #[cfg(feature = "feat-widgets")]
            if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
                host.open_gallery(true);
            }
        }
        Change::Command(Label::WidgetGallery) | Change::Set(Label::Widgets, _) => {
            let action = if matches!(change, Change::Command(_)) {
                "widgets:gallery"
            } else {
                "widgets:toggle_desktop"
            };
            #[cfg(feature = "feat-widgets")]
            if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
                host.handle_widgets_menu_action_on_monitor(action, None);
            }
            #[cfg(not(feature = "feat-widgets"))]
            let _ = action;
        }
        Change::Command(
            label @ (Label::Repo | Label::License | Label::Changelog | Label::Contact),
        ) => {
            let url = match label {
                Label::License => "https://github.com/DimoADE/NanoDock/blob/HEAD/LICENSE",
                Label::Changelog => "https://github.com/DimoADE/NanoDock/blob/HEAD/CHANGELOG.md",
                Label::Contact => "mailto:xiexing1001@gmail.com",
                _ => "https://github.com/DimoADE/NanoDock",
            };
            shell_win32::open_settings_uri(url).map_err(|e| e.to_string())?;
        }
        Change::Command(Label::OpenFolder) => {
            if let Some(path) = shell_win32::ShellSettingsStore::default_path()
                && let Some(folder) = path.parent()
            {
                if rt.files_preferences().enabled {
                    rt.open_files(Some(folder.to_path_buf()));
                } else {
                    shell_win32::open_path_safely(folder).map_err(|e| e.to_string())?;
                }
            }
        }
        Change::Command(Label::MonitorOpenNow) => {
            rt.open_monitor_window(None);
        }
        Change::Set(Label::MonitorReplaceTaskMgrIfeo, value) => {
            crate::features::sysmon_bridge::spawn_set_ifeo_takeover(value != 0);
        }
        Change::Set(Label::MonitorAdminAuthorization, value) => {
            crate::features::sysmon_bridge::authorization_change(value != 0);
            return Ok(());
        }
        Change::Command(Label::MonitorRestoreNativeTaskMgr) => {
            crate::features::sysmon_bridge::spawn_restore_native_taskmgr();
        }
        Change::Command(Label::MonitorLaunchNativeTaskMgr) => {
            crate::features::sysmon_bridge::spawn_launch_native_taskmgr_bypass();
        }
        Change::Command(Label::ArchiveOpenDefaultApps) => {
            shell_archive::win_assoc::open_windows_default_apps_page()
                .map_err(|e| e.to_string())?;
        }
        Change::Command(Label::AppMgrOpenWindow) => {
            rt.open_app_manager_window(None, false);
        }
        Change::Command(Label::CheckForUpdates) => {
            crate::updater::check_for_updates_manual(rt);
        }
        Change::Command(Label::DownloadAndInstallUpdate) => {
            crate::updater::download_and_install_update(rt)?;
        }
        Change::Command(Label::SkipThisVersion) => {
            crate::updater::skip_available_version(rt)?;
        }
        Change::Command(Label::OpenReleasePage) => {
            crate::updater::open_release_page();
        }
        Change::Command(Label::IslandResetDetached) => {
            rt.recall_all_detached_islands();
        }
        Change::Command(Label::IslandOpenWorkshop) => {
            #[cfg(feature = "feat-widgets")]
            if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
                host.open_gallery_island();
            }
        }
        other => return rt.change_preference(other),
    }
    rt.refresh_settings_window();
    Ok(())
}

// Keep transient slider changes out of the persistent store and layout tracker.
fn preview_slider(rt: &ShellRuntime, label: Label, value: Option<u32>) {
    use Label::{Blur, DockBlur, Size, Zoom};
    if !matches!(label, Blur | DockBlur | Size | Zoom) {
        return;
    }
    let store = rt.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = store.settings();
    let p = &cfg.preferences;
    let popover_blur = (label == Blur).then(|| value.unwrap_or(p.blur));
    let next = match label {
        Size => value.unwrap_or(cfg.dock_icon_size_dip),
        Zoom => value.unwrap_or(cfg.dock_magnify_percent),
        Blur => value.unwrap_or(p.blur) * p.dock_blur / 100,
        _ => value.unwrap_or(p.dock_blur) * p.blur / 100,
    };
    drop(store);
    rt.windows.dock_handle.update(move |dock, _| match label {
        Size => dock.set_base_icon_size_dip(next as f32),
        Zoom => dock.set_max_scale(next as f32 / 100.0),
        _ => dock.blur_percent = next,
    });
    if matches!(label, Blur | DockBlur) {
        #[cfg(feature = "feat-widgets")]
        if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
            let next_style = host.lock().surface_style().with_blur_percent(next);
            host.set_surface_style(next_style);
        }
        #[cfg(feature = "feat-island")]
        if let Some(island) = crate::features::island_bridge::active_island_handle() {
            island.app_handle().update(move |st, _| {
                st.blur_percent = next;
            });
        }
    }
    if let Some(blur) = popover_blur {
        let visible = rt.is_popover_open();
        rt.windows.popover_handle.update_if(move |pop, _| {
            let changed = pop.blur_percent != blur;
            pop.blur_percent = blur;
            visible && changed
        });
        if let Some(gallery) = std::sync::OnceLock::get(&rt.windows.widget_gallery) {
            gallery.update(move |g, _| {
                g.blur_percent = blur;
            });
        }
        rt.sync_shot_appearance();
        let mb_blur = blur.min(100);
        rt.broadcast_to_all_menubars(move |mb| {
            mb.blur_percent = mb_blur;
        });
        rt.wake_all_menubar_surfaces();
    }
    rt.wake_dock_surface();
}

fn handled_by_window(change: &Change) -> bool {
    matches!(
        change,
        Change::Set(label, _)
            if matches!(
                label,
                Label::Language | Label::WidgetMono | Label::Widgets
                    | Label::MonitorAdminAuthorization
            ) || crate::state::settings_pages::stage_pages::is_stage_manager_setting(*label)
    ) || matches!(
        change,
        Change::ToggleTray(..)
            | Change::ConfigureAccessory(_)
            | Change::Command(
                Label::NotificationSettings
                    | Label::EditAccessories
                    | Label::WidgetGallery
                    | Label::Repo
                    | Label::License
                    | Label::Changelog
                    | Label::Contact
                    | Label::OpenFolder
                    | Label::MonitorOpenNow
                    | Label::ArchiveOpenDefaultApps
                    | Label::AppMgrOpenWindow
                    | Label::CheckForUpdates
                    | Label::DownloadAndInstallUpdate
                    | Label::SkipThisVersion
                    | Label::OpenReleasePage
                    | Label::IslandResetDetached
                    | Label::IslandOpenWorkshop
            )
    )
}

type SettingsScene = (&'static str, fn(&mut SettingsState));

const SETTINGS_SCENES: &[SettingsScene] = &[
    ("settings-dark", |s: &mut SettingsState| {
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-light", |s: &mut SettingsState| {
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-rt", |s: &mut SettingsState| {
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-general", |s: &mut SettingsState| s.page = 0),
    ("settings-components-first-run-dark", |s: &mut SettingsState| {
        s.data.dark = true;
        s.data.reduce_transparency = false;
        s.enter_first_run_components();
    }),
    ("settings-components-first-run-light", |s: &mut SettingsState| {
        s.data.dark = false;
        s.data.reduce_transparency = false;
        s.enter_first_run_components();
    }),
    ("settings-components-first-run-rt", |s: &mut SettingsState| {
        s.data.dark = true;
        s.data.reduce_transparency = true;
        s.enter_first_run_components();
    }),
    ("settings-components-dark", |s: &mut SettingsState| {
        s.data.dark = true;
        s.data.reduce_transparency = false;
        s.first_run_setup_locked = false;
        s.page = settings_window::PAGE_COMPONENTS;
    }),
    ("settings-components-light", |s: &mut SettingsState| {
        s.data.dark = false;
        s.data.reduce_transparency = false;
        s.first_run_setup_locked = false;
        s.page = settings_window::PAGE_COMPONENTS;
    }),
    ("settings-components-rt", |s: &mut SettingsState| {
        s.data.dark = true;
        s.data.reduce_transparency = true;
        s.first_run_setup_locked = false;
        s.page = settings_window::PAGE_COMPONENTS;
    }),
    ("settings-dock", |s: &mut SettingsState| s.page = 1),
    ("settings-dock-light", |s| {
        s.page = 1;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-dock-dark", |s| {
        s.page = 1;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-dock-rt", |s| {
        s.page = 1;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-dock-apps", |s: &mut SettingsState| s.page = 8),
    ("settings-search", |s: &mut SettingsState| {
        s.query = rune::TextEdit::new("模糊");
    }),
    ("settings-dock-menu", |s: &mut SettingsState| s.page = 16),
    ("settings-stage-manager-light", |s| {
        s.page = settings_window::PAGE_DOCK_STAGE_MANAGER;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-stage-manager-dark", |s| {
        s.page = settings_window::PAGE_DOCK_STAGE_MANAGER;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-stage-manager-rt", |s| {
        s.page = settings_window::PAGE_DOCK_STAGE_MANAGER;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-menu", |s: &mut SettingsState| s.page = 2),
    ("settings-launcher", |s: &mut SettingsState| s.page = 3),
    ("settings-corners", |s: &mut SettingsState| s.page = 4),
    ("settings-widgets", |s: &mut SettingsState| s.page = 10),
    ("settings-tiled", |s: &mut SettingsState| {
        s.data.tiled_sidebar = true;
        if let Some((_, settings_window::Control::Choice(selected, _))) = s.data.pages[0]
            .iter_mut()
            .find(|(label, _)| *label == Label::MenuStyle)
        {
            *selected = 1;
        }
    }),
    ("settings-options", |s: &mut SettingsState| {
        s.open_list = Some("settings-Theme-4".into())
    }),
    ("settings-services", |s: &mut SettingsState| s.page = 9),
    ("settings-controls", |s: &mut SettingsState| s.page = 11),
    ("settings-notifications", |s: &mut SettingsState| s.page = 5),
    ("settings-time", |s: &mut SettingsState| s.page = 12),
    ("settings-data", |s: &mut SettingsState| s.page = 13),
    ("settings-excluded", |s: &mut SettingsState| s.page = 6),
    ("settings-about", |s: &mut SettingsState| s.page = 7),
    ("settings-shortcuts", |s: &mut SettingsState| s.page = 17),
    ("settings-shortcuts-dark", |s: &mut SettingsState| {
        s.page = 17;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-shortcuts-light", |s: &mut SettingsState| {
        s.page = 17;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-shortcuts-rt", |s: &mut SettingsState| {
        s.page = 17;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-files-integration-light", |s| {
        s.page = 20;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-files-integration-dark", |s| {
        s.page = 20;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-files-integration-rt", |s| {
        s.page = 20;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-files-light", |s: &mut SettingsState| {
        s.page = 18;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-files-dark", |s: &mut SettingsState| {
        s.page = 18;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-files-rt", |s: &mut SettingsState| {
        s.page = 18;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-shot-dark", |s: &mut SettingsState| {
        s.page = 21;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-shot-light", |s: &mut SettingsState| {
        s.page = 21;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-shot-rt", |s: &mut SettingsState| {
        s.page = 21;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-shot-annotation-dark", |s: &mut SettingsState| {
        s.page = 22;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-shot-annotation-light", |s: &mut SettingsState| {
        s.page = 22;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-shot-annotation-rt", |s: &mut SettingsState| {
        s.page = 22;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-monitor-general-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_MONITOR_GENERAL;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-monitor-general-light", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_MONITOR_GENERAL;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-monitor-general-rt", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_MONITOR_GENERAL;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-monitor-governor-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_MONITOR_GOVERNOR;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-monitor-governor-light", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_MONITOR_GOVERNOR;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-monitor-governor-rt", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_MONITOR_GOVERNOR;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-archive-general-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ARCHIVE_GENERAL;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-archive-general-light", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ARCHIVE_GENERAL;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-archive-assoc-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ARCHIVE_ASSOCIATION;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-archive-prompt-light", |s: &mut SettingsState| {
        s.page = 0;
        s.data.dark = false;
        s.data.reduce_transparency = false;
        s.archive_recommend_prompt = Some(settings_window::ArchiveRecommendPrompt {
            detected_tools: vec!["7-Zip".into()],
        });
    }),
    ("settings-archive-prompt-dark", |s: &mut SettingsState| {
        s.page = 0;
        s.data.dark = true;
        s.data.reduce_transparency = false;
        s.archive_recommend_prompt = Some(settings_window::ArchiveRecommendPrompt {
            detected_tools: vec!["7-Zip".into()],
        });
    }),
    ("settings-archive-prompt-rt", |s: &mut SettingsState| {
        s.page = 0;
        s.data.dark = true;
        s.data.reduce_transparency = true;
        s.archive_recommend_prompt = Some(settings_window::ArchiveRecommendPrompt {
            detected_tools: vec!["7-Zip".into()],
        });
    }),
    ("settings-appmgr-light", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_APPMGR_GENERAL;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-appmgr-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_APPMGR_GENERAL;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-appmgr-rt", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_APPMGR_GENERAL;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-island-light", |s: &mut SettingsState| {
        seed_island_general_snap(s, false, false);
    }),
    ("settings-island-dark", |s: &mut SettingsState| {
        seed_island_general_snap(s, true, false);
    }),
    ("settings-island-rt", |s: &mut SettingsState| {
        seed_island_general_snap(s, true, true);
    }),
    ("settings-island-appearance-light", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ISLAND_APPEARANCE;
        s.data.dark = false;
        s.data.reduce_transparency = false;
    }),
    ("settings-island-appearance-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ISLAND_APPEARANCE;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
    ("settings-island-appearance-rt", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ISLAND_APPEARANCE;
        s.data.dark = true;
        s.data.reduce_transparency = true;
    }),
    ("settings-island-advanced-dark", |s: &mut SettingsState| {
        s.page = settings_window::PAGE_ISLAND_ADVANCED;
        s.data.dark = true;
        s.data.reduce_transparency = false;
    }),
];

fn seed_island_general_snap(s: &mut SettingsState, dark: bool, reduce_transparency: bool) {
    let mut isl = shell_win32::NanoIslandPreferences {
        enabled: true,
        shield_apps_enabled: true,
        ..shell_win32::NanoIslandPreferences::default()
    };
    isl.set_display_mode(shell_win32::IslandDisplayMode::HideInFullscreen);
    isl.add_shield_app("vlc.exe");
    let sample_games = [
        shell_win32::DetectedGameApp {
            display_name: "Counter-Strike 2".into(),
            exe_name: "cs2.exe".into(),
            source: "Steam",
        },
        shell_win32::DetectedGameApp {
            display_name: "Genshin Impact".into(),
            exe_name: "YuanShen.exe".into(),
            source: "Installed",
        },
    ];
    s.page = settings_window::PAGE_ISLAND_GENERAL;
    s.data.dark = dark;
    s.data.reduce_transparency = reduce_transparency;
    s.data.pages[settings_window::PAGE_ISLAND_GENERAL] =
        crate::state::settings_pages::island_pages::island_general_page(
            &isl,
            &sample_games,
            s.data.locale,
        );
}

pub fn window_spec(
    runtime: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
    spot: &Arc<Mutex<SpotlightController>>,
    visible: bool,
) -> AnyWindowSpec {
    wire_tray_launchers(runtime, pop, spot);
    let weak = Arc::downgrade(runtime);
    let pop_ref = Arc::downgrade(pop);
    let spot_ref = Arc::downgrade(spot);
    *OPEN_SETTINGS_WINDOW_HOOK
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(move |page| {
        let (Some(rt), Some(pop), Some(spot)) = (weak.upgrade(), pop_ref.upgrade(), spot_ref.upgrade())
            else { return };
        let ui = rt.windows.menubar_handle.clone();
        ui.update_if(move |_, _| {
            let spec = settings_spec(&rt, &pop, &spot, true, page, false);
            rune::open_window(spec).focus();
            false
        });
    }));
    settings_spec(runtime, pop, spot, visible, None, true).boxed()
}

fn spawn_preference_worker(
    runtime: &Arc<ShellRuntime>,
    worker_handle: rune::AppHandle<SettingsState>,
) -> std::sync::mpsc::Sender<Change> {
    let (preference_tx, preference_rx) = std::sync::mpsc::channel();
    if !runtime.is_headless {
        let worker = Arc::downgrade(runtime);
        let _ = std::thread::Builder::new()
            .name("settings-preferences".into())
            .spawn(move || {
                while let Ok(change) = preference_rx.recv() {
                    let Some(rt) = worker.upgrade() else { break };
                    let clear = matches!(change, Change::Command(Label::ClearData));
                    let slider = match &change {
                        Change::Set(label, _) => Some(*label),
                        _ => None,
                    };
                    let result = rt.change_preference(change).and_then(|()| {
                        if clear {
                            reset_widget_layout(&rt)?;
                        }
                        Ok(())
                    });
                    if let Err(error) = result {
                        if let Some(label) = slider {
                            preview_slider(&rt, label, None);
                        }
                        let data = rt.settings_data();
                        worker_handle.update(move |s, _| {
                            s.data = data;
                            s.error = Some(error);
                        });
                    }
                }
            });
    }
    preference_tx
}

fn build_initial_settings_state(
    runtime: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
    spot: &Arc<Mutex<SpotlightController>>,
    page: Option<usize>,
    preference_tx: std::sync::mpsc::Sender<Change>,
    change_handle: rune::AppHandle<SettingsState>,
) -> SettingsState {
    let rt = Arc::downgrade(runtime);
    let pop = Arc::downgrade(pop);
    let spot = Arc::downgrade(spot);
    let preview = rt.clone();
    let data = runtime.settings_data();
    let first_run_locked = !data.onboarding_completed && !runtime.is_headless;
    let archive_recommend_prompt = if first_run_locked {
        None
    } else {
        runtime.pending_archive_recommend_prompt()
    };
    let component_draft = if first_run_locked {
        shell_ui::onboarding::OnboardingSelection::all_enabled()
    } else {
        data.components
    };
    SettingsState {
        page: if first_run_locked {
            settings_window::PAGE_COMPONENTS
        } else {
            page.filter(|&i| i < data.pages.len()).unwrap_or_default()
        },
        component_draft,
        first_run_setup_locked: first_run_locked,
        data,
        archive_recommend_prompt,
        on_recording_changed: Some(Arc::new(|action| {
            crate::shortcuts::set_shortcut_recording_now(action);
        })),
        on_preview: Some(Arc::new(move |label, value| {
            if let Some(rt) = preview.upgrade()
                && !rt.is_headless
            {
                preview_slider(&rt, label, value);
            }
        })),
        on_change: Some(Arc::new(move |change| {
            if !handled_by_window(&change) && preference_tx.send(change.clone()).is_ok() {
                return;
            }
            if let (Some(rt), Some(pop), Some(spot)) = (rt.upgrade(), pop.upgrade(), spot.upgrade())
                && !rt.is_headless
                && let Err(error) = handle_change(change, &rt, &pop, &spot)
            {
                change_handle.update(move |s, _| s.error = Some(error));
            }
        })),
        ..Default::default()
    }
}

fn settings_spec(
    runtime: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
    spot: &Arc<Mutex<SpotlightController>>,
    visible: bool,
    page: Option<usize>,
    primary: bool,
) -> WindowSpec<SettingsState> {
    let spec = AppSpec {
        scenes: SETTINGS_SCENES,
        ..AppSpec::new(
            "NanoDock",
            settings_window::SIZE,
            SettingsState::default,
            settings_window::view,
        )
    };
    let app = standalone::app(spec).on_key_capture(settings_window::handle_recording_key);
    let handle = app.handle();
    let preference_tx = spawn_preference_worker(runtime, handle.clone());
    let initial = build_initial_settings_state(
        runtime,
        pop,
        spot,
        page,
        preference_tx,
        handle.clone(),
    );
    let mut app = app.init(move || initial);
    if !runtime.is_headless {
        let tracked_hwnd = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let tracked_open = Arc::clone(&tracked_hwnd);
        let rt_open = Arc::downgrade(runtime);
        let tracked_rel = Arc::clone(&tracked_hwnd);
        let rt_rel = Arc::downgrade(runtime);
        let live = handle.clone();
        if primary {
            app = app.windowless().release_gpu_when_closed();
        }
        app = app
            .on_focus(|_, focused, tx| {
                if focused && let Some(key) = tx.window_key() {
                    standalone::record_focus_window(key);
                }
            })
            .on_window(move |handle| {
                if let Some(hwnd) = crate::app::bootstrap::extract_win32_hwnd(handle) {
                    standalone::prepare_window(hwnd);
                    let prev = tracked_open.swap(hwnd, std::sync::atomic::Ordering::AcqRel);
                    if prev != 0 && prev != hwnd {
                        shell_win32::unregister_own_app_window(prev);
                    }
                    shell_win32::register_own_app_window(
                        hwnd,
                        shell_win32::OwnAppWindowSpec::new(
                            shell_win32::OWN_APP_ID_SETTINGS,
                            "NanoDock",
                        ),
                    );
                    standalone::register_focus_window(handle.key(), hwnd);
                    if let Some(rt) = rt_open.upgrade() {
                        let mut windows = rt.windows.settings_windows.lock().unwrap_or_else(|e| e.into_inner());
                        windows.remove(&prev);
                        windows.insert(hwnd, live.clone());
                        drop(windows);
                        rt.request_tracker_refresh(false);
                        if prev != 0 && prev != hwnd {
                            rt.notify_stage_manager_own_app_closed(prev);
                        }
                        rt.notify_stage_manager_own_app_shown(hwnd);
                    }
                }
            })
            .on_window_released(move |handle| {
                let prev = tracked_rel.swap(0, std::sync::atomic::Ordering::AcqRel);
                if prev != 0 {
                    standalone::unregister_focus_window(handle.key(), prev);
                    shell_win32::unregister_own_app_window(prev);
                    if let Some(rt) = rt_rel.upgrade() {
                        rt.windows.settings_windows.lock().unwrap_or_else(|e| e.into_inner()).remove(&prev);
                        rt.notify_stage_manager_own_app_closed(prev);
                        crate::shortcuts::set_shortcut_recording_now(None);
                        if !rt.is_onboarding_completed() {
                            let rt_done = Arc::clone(&rt);
                            crate::os_services::thread_pool::submit_mta(move || {
                                rt_done.complete_first_run_with_all_enabled();
                            });
                        }
                        rt.request_tracker_refresh(false);
                    }
                }
            });
    }
    let initial_font = runtime
        .stores.settings_store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .settings()
        .preferences
        .font;
    if initial_font != 0 {
        let font = match initial_font {
            1 => "Segoe UI",
            2 => "Microsoft YaHei",
            _ => "system-ui",
        };
        handle.update(move |_, tx| tx.set_font_families(font, "Consolas"));
    }
    if primary {
        let _ = runtime.windows.settings_window.set(handle);
    }
    let mut opts = standalone::options(runtime, settings_window::SIZE, (760., 440.), visible, 0);
    let count = runtime.windows.settings_windows.lock().unwrap_or_else(|e| e.into_inner()).len();
    let key = window_key("settings", primary, count, &mut opts);
    WindowSpec::from_app(key, app).options(opts)
}

pub(crate) fn window_key(prefix: &str, primary: bool, count: usize, opts: &mut rune::WindowOptions) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    if primary { return prefix.to_owned(); }
    if let Some((x, y)) = opts.position {
        let offset = (count % 8) as i32 * 28;
        opts.position = Some((x + offset, y + offset));
    }
    format!("{prefix}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

pub fn start_hotkey(runtime: &Arc<ShellRuntime>) -> Option<shell_compositor::GlobalHotkeyGuard> {
    use shell_compositor::{
        CompositorHotkeySpec, GlobalHotkeyGuard, HOTKEY_MOD_CONTROL, HOTKEY_MOD_NOREPEAT,
    };
    let spec = CompositorHotkeySpec::new(
        0x5345,
        HOTKEY_MOD_CONTROL | HOTKEY_MOD_NOREPEAT,
        0xBC,
        "Ctrl+,",
    );
    let weak = Arc::downgrade(runtime);
    GlobalHotkeyGuard::start(
        vec![spec],
        Arc::new(move |_| {
            if let Some(rt) = weak.upgrade() {
                rt.open_settings_window();
            }
        }),
    )
    .map_err(|e| eprintln!("[shell-app] Ctrl+, {e}"))
    .ok()
}

fn wire_tray_launchers(
    runtime: &Arc<ShellRuntime>,
    pop: &Arc<Mutex<PopoverController>>,
    spot: &Arc<Mutex<SpotlightController>>,
) {
    let rt = Arc::downgrade(runtime);
    let pop = Arc::downgrade(pop);
    let spot = Arc::downgrade(spot);
    let callback: shell_ui::popover::PopoverMenuActionCallback = Arc::new(move |id| {
        let Some(runtime) = rt.upgrade() else {
            return;
        };
        match id {
            "search" => {
                if let (Some(spot), Some(pop)) = (spot.upgrade(), pop.upgrade()) {
                    let _ = SpotlightController::open_on_monitor(&spot, None, &runtime, &pop);
                }
            }
            "brightness" => {
                let _ = shell_win32::open_settings_uri("ms-settings:display");
            }
            "monitor" | "monitor:cpu" | "monitor:memory" | "monitor:network" | "monitor:disk" => {
                let use_monitor = {
                    let store = runtime
                        .stores.settings_store
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let mon = &store.settings().preferences.nano_monitor;
                    mon.enabled && mon.menubar_click_opens_monitor
                };
                if use_monitor {
                    let tab = match id {
                        "monitor:cpu" => Some(2),
                        "monitor:memory" => Some(3),
                        "monitor:disk" => Some(5),
                        "monitor:network" => Some(6),
                        _ => None,
                    };
                    runtime.open_monitor_window(tab);
                } else {
                    crate::os_services::thread_pool::submit_mta(|| {
                        let _ = shell_win32::open_task_manager();
                    });
                }
            }
            path => {
                let allowed = runtime
                    .stores.settings_store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .settings()
                    .preferences
                    .tray_apps
                    .iter()
                    .any(|p| p == path);
                if allowed {
                    let p = std::path::Path::new(path);
                    if p.is_dir() && runtime.files_preferences().enabled {
                        runtime.open_files(Some(p.to_path_buf()));
                    } else {
                        let _ = shell_win32::open_path_safely(p);
                    }
                }
            }
        }
    });
    runtime.broadcast_to_all_menubars(move |s| s.on_tray_launcher = Some(callback.clone()));
}

fn reset_widget_layout(rt: &ShellRuntime) -> Result<(), String> {
    #[cfg(feature = "feat-widgets")]
    if let Some(host) = crate::features::widgets_bridge::active_widgets_handle() {
        host.lock()
            .reset_layout_to_default(host.bridge().as_ref())?;
    }
    rt.refresh_settings_window();
    Ok(())
}

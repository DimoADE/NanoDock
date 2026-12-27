use crate::app::standalone;
use shell_ui::popover::gallery_window::{Gallery, SIZE, gallery_poll, view};

type GalleryScene = (&'static str, fn(&mut Gallery));

const GALLERY_SCENES: &[GalleryScene] = &[
    ("library-light", |s: &mut Gallery| s.dark = false),
    ("library-dark", |s: &mut Gallery| s.dark = true),
    ("library-rt", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = true;
    }),
    ("library-tiled-light", |s: &mut Gallery| {
        s.dark = false;
        s.tiled_sidebar = true;
    }),
    ("library-tiled-dark", |s: &mut Gallery| {
        s.dark = true;
        s.tiled_sidebar = true;
    }),
    ("library-tiled-rt", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = true;
        s.tiled_sidebar = true;
    }),
    ("library-nc", |s: &mut Gallery| s.select(true, None)),
    ("library-original", |s: &mut Gallery| {
        s.dark = true;
        s.set_active_card_style(shell_widget_ir::WidgetCardStyle::OriginalCard);
    }),
    ("library-island-light", |s: &mut Gallery| {
        s.dark = false;
        s.reduced = false;
        s.island_studio.settings.enabled = true;
        s.select_island();
    }),
    ("library-island-dark", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = false;
        s.island_studio.settings.enabled = true;
        s.select_island();
    }),
    ("library-island-rt", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = true;
        s.island_studio.settings.enabled = true;
        s.select_island();
    }),
    ("library-island-notch-dark", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = false;
        s.island_studio.settings.enabled = true;
        s.island_studio.settings.shape_style = 1;
        s.island_studio.settings.style_mode = 1;
        s.island_studio.settings.color_scheme = 2;
        s.select_island();
    }),
    ("library-island-ai-dark", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = false;
        s.desktop_expanded = false;
        s.nc_expanded = false;
        s.island_studio.settings.enabled = true;
        s.select_island_category(Some(
            shell_ui::popover::gallery_island_catalog::IslandCatalogCategory::AiQuota,
        ));
    }),
    ("library-island-media-dark", |s: &mut Gallery| {
        s.dark = true;
        s.reduced = false;
        s.desktop_expanded = false;
        s.nc_expanded = false;
        s.island_studio.settings.enabled = true;
        s.select_island_category(Some(
            shell_ui::popover::gallery_island_catalog::IslandCatalogCategory::Media,
        ));
    }),
    ("library-island-mail-light", |s: &mut Gallery| {
        s.dark = false;
        s.reduced = false;
        s.desktop_expanded = false;
        s.nc_expanded = false;
        s.island_studio.settings.enabled = true;
        s.select_island_category(Some(
            shell_ui::popover::gallery_island_catalog::IslandCatalogCategory::Mail,
        ));
    }),
];

#[cfg(feature = "feat-widgets")]
pub(crate) fn gallery_spec(
    runtime: &std::sync::Arc<crate::state::ShellRuntime>,
    visible: bool,
    widgets_host: &crate::features::widgets_bridge::WidgetsHostHandle,
) -> rune::AnyWindowSpec {
    let spec = rune::AppSpec {
        poll: Some(gallery_poll),
        scenes: GALLERY_SCENES,
        ..rune::AppSpec::new("NanoDock · Widgets", SIZE, Gallery::default, view)
    };
    let initial = if runtime.is_headless && visible {
        widgets_host
            .lock()
            .gallery_snapshot(widgets_host.bridge(), false)
    } else {
        Gallery::default()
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
                    }
                    shell_win32::register_own_app_window(
                        hwnd,
                        shell_win32::OwnAppWindowSpec::new(
                            shell_win32::OWN_APP_ID_WIDGETS,
                            "NanoDock · Widgets",
                        ),
                    );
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
                    if let Some(rt) = rt_rel.upgrade() {
                        rt.request_tracker_refresh(false);
                        rt.notify_stage_manager_own_app_closed(prev);
                    }
                }
            });
    }
    let handle = app.handle();
    let initial_font = runtime
        .stores.settings_store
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
    let _ = runtime.windows.widget_gallery.set(handle);
    rune::WindowSpec::from_app("widget_library", app)
        // Leave room for both columns of preview cards beside the library.
        .options(standalone::options(runtime, SIZE, (990., 500.), visible, 0))
        .boxed()
}

#[cfg(feature = "feat-widgets")]
pub(crate) fn dispatch_gallery_island_account_action(
    runtime: &std::sync::Arc<crate::state::ShellRuntime>,
    action: shell_ui::popover::gallery_island::GalleryIslandAction,
) -> Option<String> {
    use nano_i18n::AppUserError;
    use shell_ui::popover::gallery_island::GalleryIslandAction;
    use std::time::Duration;

    let rt = std::sync::Arc::clone(runtime);
    let run = move || {
        let locale = rt.locale();
        let feedback = match action {
            GalleryIslandAction::UpsertMailAccount { config, password } => {
                match rt.island_upsert_mail_account(config, password) {
                    Ok(()) => Some(AppUserError::IslandMailAccountSaved.localize(locale)),
                    Err(e) => Some(e),
                }
            }
            GalleryIslandAction::DeleteMailAccount(id) => {
                rt.island_delete_mail_account(&id);
                Some(AppUserError::IslandMailAccountRemoved.localize(locale))
            }
            GalleryIslandAction::SyncMailNow => {
                rt.island_sync_mail_now();
                Some(AppUserError::IslandMailSyncTriggered.localize(locale))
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
                Ok(()) => Some(AppUserError::IslandCalendarAccountSaved.localize(locale)),
                Err(e) => Some(e),
            },
            GalleryIslandAction::DeleteCalendarAccount(id) => {
                rt.island_delete_calendar_account(&id);
                Some(AppUserError::IslandCalendarAccountRemoved.localize(locale))
            }
            GalleryIslandAction::SyncCalendarNow => {
                rt.island_sync_calendar_now();
                Some(AppUserError::IslandCalendarSyncTriggered.localize(locale))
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
                Ok(()) => Some(AppUserError::IslandAiAccountSaved.localize(locale)),
                Err(e) => Some(e),
            },
            GalleryIslandAction::DeleteAiAccount(id) => {
                rt.island_delete_ai_account(&id);
                Some(AppUserError::IslandAiAccountRemoved.localize(locale))
            }
            GalleryIslandAction::SyncAiNow => {
                rt.island_sync_ai_now();
                Some(AppUserError::IslandAiSyncTriggered.localize(locale))
            }
            _ => None,
        };
        let mail_accounts = rt.island_mail_account_summaries();
        let calendar_accounts = rt.island_calendar_account_summaries();
        let ai_accounts = rt.island_ai_account_summaries();
        if let Some(handle) = std::sync::OnceLock::get(&rt.windows.widget_gallery) {
            handle.update(move |s, tx| {
                s.island_studio.mail_accounts = mail_accounts;
                s.island_studio.calendar_accounts = calendar_accounts;
                s.island_studio.ai_accounts = ai_accounts;
                s.island_studio.account_feedback = feedback;
                tx.wake_after(Duration::ZERO);
            });
        }
    };
    if runtime.is_headless {
        run();
    } else {
        let _ = std::thread::Builder::new()
            .name("gallery-island-acct".into())
            .spawn(run);
    }
    None
}

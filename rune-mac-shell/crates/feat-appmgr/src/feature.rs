//! Layer 2 microkernel integration for NanoAppManager: [`AppMgrFeature`] implementing
//! [`nano_shell_api::ShellFeature`] and [`nano_shell_api::SettingsContributor`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use nano_config::{NanoAppManagerPreferences, ShellSettings};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, FeatureError, FeatureId, FeatureInitCtx, FeatureRuntimeCtx,
    SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, row, spacer, text};
use shell_ui::colors::{files_colors, monitor_palette};

use crate::host::{AppMgrFocusRequest, AppMgrWindowController};
use crate::ui::app_mgr_strings;
use crate::ui::widgets::{PillTone, group_card, group_row, status_pill};

/// Stable microkernel [`FeatureId`] identifying the NanoAppManager vertical feature crate.
pub const APPMGR_FEATURE_ID: FeatureId = FeatureId::new("feat.appmgr");

/// Stable settings page identifier contributed to the unified NanoDock Settings window.
pub const APPMGR_SETTINGS_PAGE_ID: &str = "app_manager.general";

/// Custom command verb opening NanoAppManager directly into the Uninstall Wizard.
pub const APPMGR_VERB_UNINSTALL: &str = "uninstall";

/// Custom command verb triggering an asynchronous inventory refresh.
pub const APPMGR_VERB_REFRESH: &str = "refresh";

/// Last command handled by [`AppMgrFeature`], observable in diagnostics and headless unit tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppMgrHandledCommand {
    Open {
        focus: Option<AppMgrFocusRequest>,
    },
    Close,
    Toggle {
        focus: Option<AppMgrFocusRequest>,
    },
    Uninstall {
        focus: Option<AppMgrFocusRequest>,
    },
    Refresh,
}

/// Self-contained Layer 3 microkernel feature for NanoAppManager.
///
/// Implements [`ShellFeature`] for lifecycle & [`AppCommand`] dispatch and
/// [`SettingsContributor`] for contributing the 4-locale App Manager page to Settings.
pub struct AppMgrFeature {
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
    controller: Mutex<Option<Weak<Mutex<AppMgrWindowController>>>>,
    latest_prefs: RwLock<NanoAppManagerPreferences>,
    last_command: Mutex<Option<AppMgrHandledCommand>>,
}

impl Default for AppMgrFeature {
    fn default() -> Self {
        Self::new()
    }
}

impl AppMgrFeature {
    /// Creates a new detached [`AppMgrFeature`] instance.
    #[must_use]
    pub fn new() -> Self {
        Self {
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
            controller: Mutex::new(None),
            latest_prefs: RwLock::new(NanoAppManagerPreferences::default()),
            last_command: Mutex::new(None),
        }
    }

    /// Creates an [`AppMgrFeature`] pre-bound to a live [`AppMgrWindowController`].
    #[must_use]
    pub fn with_controller(controller: Weak<Mutex<AppMgrWindowController>>) -> Self {
        let feature = Self::new();
        *feature.controller.lock().unwrap_or_else(PoisonError::into_inner) = Some(controller);
        feature
    }

    /// Binds (or replaces) the live [`AppMgrWindowController`] controlled by this feature.
    pub fn attach_controller(&self, controller: &Arc<Mutex<AppMgrWindowController>>) {
        let weak = Arc::downgrade(controller);
        *self.controller.lock().unwrap_or_else(PoisonError::into_inner) = Some(weak);
    }

    /// Returns `true` after [`ShellFeature::init`] has completed.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Returns `true` after [`ShellFeature::shutdown`] has executed.
    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.shutdown_called.load(Ordering::Acquire)
    }

    /// Returns a cloned snapshot of the latest synchronized [`NanoAppManagerPreferences`].
    #[must_use]
    pub fn latest_preferences(&self) -> NanoAppManagerPreferences {
        self.latest_prefs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the most recent command consumed by [`ShellFeature::handle_command`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<AppMgrHandledCommand> {
        self.last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record_command(&self, record: AppMgrHandledCommand) {
        *self.last_command.lock().unwrap_or_else(PoisonError::into_inner) = Some(record);
    }

    fn weak_controller(&self) -> Option<Weak<Mutex<AppMgrWindowController>>> {
        self.controller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn with_live_controller(&self, f: impl FnOnce(&mut AppMgrWindowController, &Weak<Mutex<AppMgrWindowController>>)) {
        if let Some(weak) = self.weak_controller()
            && let Some(arc) = weak.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            f(&mut ctrl, &weak);
        }
    }
}

impl ShellFeature for AppMgrFeature {
    fn id(&self) -> FeatureId {
        APPMGR_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        let prefs = ctx.settings.preferences.app_manager.clone();
        *self.latest_prefs.write().unwrap_or_else(PoisonError::into_inner) = prefs.clone();
        self.shutdown_called.store(false, Ordering::Release);
        self.initialized.store(true, Ordering::Release);
        self.with_live_controller(|ctrl, weak| {
            ctrl.apply_preferences(&prefs, weak);
        });
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::AppManager { focus_app_id }) => {
                let focus = focus_app_id
                    .as_deref()
                    .and_then(AppMgrFocusRequest::from_payload);
                self.record_command(AppMgrHandledCommand::Open {
                    focus: focus.clone(),
                });
                self.with_live_controller(|ctrl, weak| {
                    ctrl.open_window(focus, false, weak);
                });
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::AppManager { .. }) => {
                self.record_command(AppMgrHandledCommand::Close);
                self.with_live_controller(|ctrl, _| ctrl.hide_window());
                CommandHandled::Handled
            }
            AppCommand::ToggleWindow(WindowSurfaceKind::AppManager { focus_app_id }) => {
                let focus = focus_app_id
                    .as_deref()
                    .and_then(AppMgrFocusRequest::from_payload);
                self.record_command(AppMgrHandledCommand::Toggle {
                    focus: focus.clone(),
                });
                self.with_live_controller(|ctrl, weak| {
                    if ctrl.is_open() {
                        ctrl.hide_window();
                    } else {
                        ctrl.open_window(focus, false, weak);
                    }
                });
                CommandHandled::Handled
            }
            AppCommand::Custom {
                feature,
                verb,
                payload,
            } if *feature == APPMGR_FEATURE_ID => match verb.as_str() {
                APPMGR_VERB_UNINSTALL => {
                    let focus = AppMgrFocusRequest::from_payload(payload);
                    self.record_command(AppMgrHandledCommand::Uninstall {
                        focus: focus.clone(),
                    });
                    self.with_live_controller(|ctrl, weak| {
                        ctrl.open_window(focus, true, weak);
                    });
                    CommandHandled::Handled
                }
                APPMGR_VERB_REFRESH => {
                    self.record_command(AppMgrHandledCommand::Refresh);
                    self.with_live_controller(|ctrl, weak| {
                        ctrl.trigger_async_refresh(weak);
                    });
                    CommandHandled::Handled
                }
                _ => CommandHandled::Ignored,
            },
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        let prefs = settings.preferences.app_manager.clone();
        *self.latest_prefs.write().unwrap_or_else(PoisonError::into_inner) = prefs.clone();
        self.with_live_controller(|ctrl, weak| {
            ctrl.apply_preferences(&prefs, weak);
        });
    }

    fn shutdown(&self) {
        self.shutdown_called.store(true, Ordering::Release);
        self.with_live_controller(|ctrl, _| ctrl.shutdown());
    }
}

impl SettingsContributor for AppMgrFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Productivity
    }

    fn owns_page(&self, page_id: &str) -> bool {
        page_id == APPMGR_SETTINGS_PAGE_ID
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        let s = app_mgr_strings(locale);
        let subtitle = match locale {
            UiLocale::ZhCn => "卸载清理、隔离区恢复与数据搬家",
            UiLocale::ZhTw | UiLocale::ZhHk => "解除安裝清理、隔離區還原與資料搬移",
            UiLocale::EnUs => "Uninstall cleanup, quarantine recovery, and data relocation",
        };
        let keywords: Vec<String> = match locale {
            UiLocale::ZhCn => vec![
                "应用管理",
                "卸载",
                "残留清理",
                "隔离区",
                "开机自启",
                "数据搬家",
                "app manager",
                "uninstall",
            ],
            UiLocale::ZhTw | UiLocale::ZhHk => vec![
                "應用程式管理",
                "解除安裝",
                "殘留清理",
                "隔離區",
                "開機自啟",
                "資料搬移",
                "app manager",
                "uninstall",
            ],
            UiLocale::EnUs => vec![
                "app manager",
                "uninstall",
                "leftovers",
                "quarantine",
                "startup",
                "relocate",
                "migration",
            ],
        }
        .into_iter()
        .map(str::to_owned)
        .collect();

        vec![SettingsNavItem {
            page_id: APPMGR_SETTINGS_PAGE_ID.to_owned(),
            group: SettingsGroup::Productivity,
            order: 20,
            title: s.window_title.to_owned(),
            subtitle: Some(subtitle.to_owned()),
            icon_name: "app.badge".to_owned(),
            keywords,
        }]
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        if page_id != APPMGR_SETTINGS_PAGE_ID {
            return el().key("feat-appmgr-settings-unknown");
        }
        render_appmgr_settings_page(ctx)
    }
}

fn render_appmgr_settings_page(ctx: &SettingsRenderCtx) -> El {
    let s = app_mgr_strings(ctx.locale);
    let theme = MacTheme {
        dark: ctx.dark,
        reduce_transparency: ctx.reduce_transparency,
        reduce_motion: ctx.reduce_motion,
        ..Default::default()
    };
    let colors = files_colors(ctx.dark, ctx.reduce_transparency);
    let mon = monitor_palette(ctx.dark, ctx.reduce_transparency);
    let p = theme.palette();
    let prefs = &ctx.settings.preferences.app_manager;

    let open_label = match ctx.locale {
        UiLocale::ZhCn => "打开应用管理",
        UiLocale::ZhTw | UiLocale::ZhHk => "開啟應用程式管理",
        UiLocale::EnUs => "Open App Manager",
    };
    let emit_ctx = ctx.clone();
    let open_btn = MacButton::new(open_label)
        .key("feat-appmgr-settings-open-btn")
        .icon(&MacIcon::APP_BADGE)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(&theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::AppManager {
                focus_app_id: None,
            }));
        }));

    let header = row()
        .key("feat-appmgr-settings-header")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(s.settings_page_title)
                        .font(TextStyle::new(15.5, 680.0))
                        .color(p.label_primary),
                )
                .child(
                    text(s.settings_page_sub)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        )
        .child(spacer())
        .child(open_btn);

    let on_off = |enabled: bool| -> (&'static str, PillTone) {
        let (lbl, tone) = if enabled {
            (s.perm_allowed, PillTone::Ok)
        } else {
            (s.perm_denied, PillTone::Neutral)
        };
        (lbl, tone)
    };

    let (scan_lbl, scan_tone) = on_off(prefs.scan_leftovers_after_uninstall);
    let (quar_lbl, quar_tone) = on_off(prefs.auto_quarantine_before_delete);
    let retention_lbl = format!(
        "{} {} {}",
        s.quarantine_days_prefix, prefs.quarantine_retention_days, s.quarantine_days_suffix
    );

    let rows = vec![
        status_setting_row(
            "feat-appmgr-row-scan",
            s.pref_auto_scan_title,
            s.pref_auto_scan_desc,
            scan_lbl,
            scan_tone,
            &theme,
            &mon,
        ),
        status_setting_row(
            "feat-appmgr-row-quarantine",
            s.pref_quarantine_title,
            s.pref_quarantine_desc,
            quar_lbl,
            quar_tone,
            &theme,
            &mon,
        ),
        status_setting_row(
            "feat-appmgr-row-retention",
            s.quarantine_page_title,
            s.quarantine_page_sub,
            &retention_lbl,
            PillTone::Accent,
            &theme,
            &mon,
        ),
        status_setting_row(
            "feat-appmgr-row-migration",
            s.pref_migrate_root_title,
            &prefs.default_migration_root,
            s.volume_ready_pill,
            PillTone::Ok,
            &theme,
            &mon,
        ),
    ];

    col()
        .key("feat-appmgr-settings-page")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(header)
        .child(group_card(
            "feat-appmgr-settings-card",
            rows,
            &theme,
            &colors,
            &mon,
        ))
}

fn status_setting_row(
    key: &'static str,
    title: &str,
    desc: &str,
    badge: &str,
    tone: PillTone,
    theme: &MacTheme,
    mon: &shell_ui::colors::MonitorPalette,
) -> El {
    let p = theme.palette();
    group_row(
        key,
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(title)
                    .font(TextStyle::new(12.5, 580.0))
                    .color(p.label_primary),
            )
            .child(
                text(desc)
                    .font(TextStyle::new(11.0, 450.0))
                    .color(p.label_secondary)
                    .truncate(),
            ),
        status_pill(badge, None, tone, theme, mon),
    )
}

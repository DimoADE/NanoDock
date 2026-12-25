//! Four-locale `SettingsContributor` navigation items and declarative settings pages
//! (`monitor.general` and `monitor.governor`) for [`crate::SysmonFeature`].

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use nano_config::NanoMonitorPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, SettingsGroup, SettingsNavItem, SettingsRenderCtx, WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, icon, row, spacer, text};
use shell_ui::colors::{MonitorPalette, monitor_palette};

use crate::feature::{SYSMON_SETTINGS_PAGE_GENERAL, SYSMON_SETTINGS_PAGE_GOVERNOR};
use crate::host::{rule_action_to_slug, tab_from_pref_index};
use crate::ui::{AdminAuthorization, format_sample_interval};

/// Builds the localized Settings sidebar navigation items contributed by `feat-sysmon`.
#[must_use]
pub fn sysmon_nav_items(locale: UiLocale) -> Vec<SettingsNavItem> {
    let (gen_title, gen_sub, gen_kw) = match locale {
        UiLocale::ZhCn => (
            "NanoMonitor 系统监视器",
            "采样频率、任务管理器接管与菜单栏遥测",
            vec![
                "监视器",
                "任务管理器",
                "进程",
                "性能",
                "cpu",
                "内存",
                "遥测",
                "monitor",
            ],
        ),
        UiLocale::ZhTw => (
            "NanoMonitor 系統監視器",
            "取樣頻率、工作管理員接管與選單列遙測",
            vec![
                "監視器",
                "工作管理員",
                "處理程序",
                "效能",
                "cpu",
                "記憶體",
                "遙測",
                "monitor",
            ],
        ),
        UiLocale::ZhHk => (
            "NanoMonitor 系統監視器",
            "取樣頻率、工作管理員接管與選單列遙測",
            vec![
                "監視器",
                "工作管理員",
                "進程",
                "效能",
                "cpu",
                "記憶體",
                "遙測",
                "monitor",
            ],
        ),
        UiLocale::EnUs => (
            "NanoMonitor",
            "Sampling cadence, Task Manager takeover, and MenuBar telemetry",
            vec![
                "monitor",
                "task manager",
                "process",
                "cpu",
                "memory",
                "telemetry",
                "performance",
            ],
        ),
    };

    let (gov_title, gov_sub, gov_kw) = match locale {
        UiLocale::ZhCn => (
            "资源调度器",
            "后台节能调度、前台保护与进程规则",
            vec!["调度", "节能", "ecoqos", "规则", "governor", "throttle"],
        ),
        UiLocale::ZhTw => (
            "資源排程器",
            "背景節能排程、前景保護與處理程序規則",
            vec!["排程", "節能", "ecoqos", "規則", "governor", "throttle"],
        ),
        UiLocale::ZhHk => (
            "資源調度器",
            "背景節能調度、前景保護與進程規則",
            vec!["調度", "節能", "ecoqos", "規則", "governor", "throttle"],
        ),
        UiLocale::EnUs => (
            "Resource Governor",
            "Background EcoQoS throttling, foreground protection, and app rules",
            vec!["governor", "ecoqos", "throttle", "affinity", "rules"],
        ),
    };

    vec![
        SettingsNavItem {
            page_id: SYSMON_SETTINGS_PAGE_GENERAL.to_owned(),
            group: SettingsGroup::System,
            order: 10,
            title: gen_title.to_owned(),
            subtitle: Some(gen_sub.to_owned()),
            icon_name: "gauge".to_owned(),
            keywords: gen_kw.into_iter().map(str::to_owned).collect(),
        },
        SettingsNavItem {
            page_id: SYSMON_SETTINGS_PAGE_GOVERNOR.to_owned(),
            group: SettingsGroup::System,
            order: 11,
            title: gov_title.to_owned(),
            subtitle: Some(gov_sub.to_owned()),
            icon_name: "cpu".to_owned(),
            keywords: gov_kw.into_iter().map(str::to_owned).collect(),
        },
    ]
}

/// Renders either the `monitor.general` or `monitor.governor` settings page.
#[must_use]
pub fn render_sysmon_settings_page(
    page_id: &str,
    ctx: &SettingsRenderCtx,
    admin_auth: AdminAuthorization,
    menubar_telemetry_enabled: bool,
) -> El {
    let theme = MacTheme {
        dark: ctx.dark,
        reduce_transparency: ctx.reduce_transparency,
        reduce_motion: ctx.reduce_motion,
        ..Default::default()
    };
    let mon = monitor_palette(ctx.dark, ctx.reduce_transparency);
    let prefs = &ctx.settings.preferences.nano_monitor;

    match page_id {
        SYSMON_SETTINGS_PAGE_GOVERNOR => {
            render_governor_settings_page(prefs, ctx, &theme, &mon)
        }
        SYSMON_SETTINGS_PAGE_GENERAL => render_general_settings_page(
            prefs,
            ctx,
            admin_auth,
            menubar_telemetry_enabled,
            &theme,
            &mon,
        ),
        _ => el().key("feat-sysmon-settings-unknown"),
    }
}

fn render_general_settings_page(
    prefs: &NanoMonitorPreferences,
    ctx: &SettingsRenderCtx,
    admin_auth: AdminAuthorization,
    menubar_telemetry_enabled: bool,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let locale = ctx.locale;
    let on_off = |enabled: bool| localized_on_off(locale, enabled);
    let interval = format_sample_interval(prefs.sample_interval_ms, false, locale);
    let default_tab = tab_from_pref_index(prefs.default_tab)
        .label()
        .text(locale);
    let admin_label = if admin_auth.pending {
        localized_pending(locale)
    } else {
        on_off(admin_auth.enabled)
    };
    let open_label = match locale {
        UiLocale::ZhCn => "打开系统监视器",
        UiLocale::ZhTw | UiLocale::ZhHk => "開啟系統監視器",
        UiLocale::EnUs => "Open NanoMonitor",
    };

    let emit_ctx = ctx.clone();
    let open_btn = MacButton::new(open_label)
        .key("feat-sysmon-settings-open-btn")
        .icon(&MacIcon::GAUGE_SPEED)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::Monitor {
                tab: None,
            }));
        }));

    let (title, subtitle) = match locale {
        UiLocale::ZhCn => ("NanoMonitor 系统监视器", "实时硬件遥测、进程检查与任务管理器接管"),
        UiLocale::ZhTw => ("NanoMonitor 系統監視器", "即時硬體遙測、處理程序檢查與工作管理員接管"),
        UiLocale::ZhHk => ("NanoMonitor 系統監視器", "即時硬件遙測、進程檢查與工作管理員接管"),
        UiLocale::EnUs => (
            "NanoMonitor",
            "Live hardware telemetry, process inspection, and Task Manager takeover",
        ),
    };

    col()
        .key("feat-sysmon-settings-general")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(12.0)
        .child(settings_header(
            title,
            subtitle,
            &MacIcon::GAUGE_SPEED,
            open_btn,
            theme,
        ))
        .child(settings_card(
            "feat-sysmon-settings-sampling-card",
            vec![
                settings_kv_row(
                    localized_field(locale, "启用监视器", "啟用監視器", "Enable NanoMonitor"),
                    on_off(prefs.enabled),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "采样频率", "取樣頻率", "Sampling Interval"),
                    &interval,
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "默认视图", "預設檢視", "Default Tab"),
                    default_tab,
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "菜单栏遥测胶囊", "選單列遙測膠囊", "MenuBar Telemetry Pill"),
                    on_off(menubar_telemetry_enabled),
                    theme,
                ),
            ],
            theme,
            mon,
        ))
        .child(settings_card(
            "feat-sysmon-settings-takeover-card",
            vec![
                settings_kv_row(
                    localized_field(locale, "接管 Ctrl+Shift+Esc", "接管 Ctrl+Shift+Esc", "Intercept Ctrl+Shift+Esc"),
                    on_off(prefs.intercept_ctrl_shift_esc),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "替换系统任务管理器 (IFEO)", "替換系統工作管理員 (IFEO)", "Replace Task Manager (IFEO)"),
                    on_off(prefs.replace_system_taskmgr_ifeo),
                    theme,
                ),
                settings_kv_row(
                    localized_field(
                        locale,
                        "管理员深度检查授权",
                        "管理員深度檢查授權",
                        "Authorized Deep Inspection",
                    ),
                    admin_label,
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "结束进程前确认", "結束處理程序前確認", "Confirm Before Force Quit"),
                    on_off(prefs.confirm_before_kill),
                    theme,
                ),
            ],
            theme,
            mon,
        ))
}

fn render_governor_settings_page(
    prefs: &NanoMonitorPreferences,
    ctx: &SettingsRenderCtx,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let locale = ctx.locale;
    let on_off = |enabled: bool| localized_on_off(locale, enabled);
    let open_label = match locale {
        UiLocale::ZhCn => "打开资源调度器",
        UiLocale::ZhTw => "開啟資源排程器",
        UiLocale::ZhHk => "開啟資源調度器",
        UiLocale::EnUs => "Open Governor",
    };

    let emit_ctx = ctx.clone();
    let open_btn = MacButton::new(open_label)
        .key("feat-sysmon-settings-open-governor-btn")
        .icon(&MacIcon::BOLT_ECO)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::Monitor {
                tab: Some("governor".to_owned()),
            }));
        }));

    let (title, subtitle) = match locale {
        UiLocale::ZhCn => ("资源调度器", "自动约束后台高占用进程并保护前台流畅度"),
        UiLocale::ZhTw => ("資源排程器", "自動約束背景高佔用處理程序並保護前景流暢度"),
        UiLocale::ZhHk => ("資源調度器", "自動約束背景高佔用進程並保護前景流暢度"),
        UiLocale::EnUs => (
            "Resource Governor",
            "Automatically tame heavy background processes while protecting foreground responsiveness",
        ),
    };

    let rules_summary = if prefs.app_rules.is_empty() {
        "0".to_owned()
    } else {
        prefs
            .app_rules
            .iter()
            .take(3)
            .map(|r| format!("{} ({})", r.process_name, rule_action_to_slug(r.action)))
            .collect::<Vec<_>>()
            .join(" · ")
    };

    col()
        .key("feat-sysmon-settings-governor")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(12.0)
        .child(settings_header(
            title,
            subtitle,
            &MacIcon::CPU_CHIP,
            open_btn,
            theme,
        ))
        .child(settings_card(
            "feat-sysmon-settings-governor-card",
            vec![
                settings_kv_row(
                    localized_field(locale, "启用后台调度", "啟用背景排程", "Enable Governor"),
                    on_off(prefs.governor_enabled),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "演练模式 (Dry-Run)", "演練模式 (Dry-Run)", "Dry-Run Mode"),
                    on_off(prefs.governor_dry_run),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "CPU 触发阈值", "CPU 觸發閾值", "CPU Trigger Threshold"),
                    &format!("{}%", prefs.governor_cpu_threshold),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "保护前台应用", "保護前景應用程式", "Protect Foreground Window"),
                    on_off(prefs.governor_protect_foreground),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "使用 EcoQoS 节能模式", "使用 EcoQoS 節能模式", "Use EcoQoS Efficiency Mode"),
                    on_off(prefs.governor_use_eco_qos),
                    theme,
                ),
                settings_kv_row(
                    localized_field(locale, "已配置进程规则", "已設定規則", "Configured App Rules"),
                    &rules_summary,
                    theme,
                ),
            ],
            theme,
            mon,
        ))
}

fn settings_header(
    title: &str,
    subtitle: &str,
    glyph: &'static rune::Icon,
    trailing: El,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            el().size(32.0, 32.0)
                .radius(8.0)
                .continuous_corners()
                .fill(theme.accent_color().alpha(if theme.dark { 0.22 } else { 0.12 }))
                .center()
                .child(icon(glyph, 16.0).color(theme.accent_color()).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(TextStyle::new(15.0, 640.0))
                        .color(p.label_primary)
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        )
        .child(spacer())
        .child(trailing)
}

fn settings_card(key: &'static str, rows: Vec<El>, theme: &MacTheme, mon: &MonitorPalette) -> El {
    let mut card = col()
        .key(key)
        .w_full()
        .px(14.0)
        .py(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border);
    let total = rows.len();
    for (idx, item) in rows.into_iter().enumerate() {
        card = card.child(item);
        if idx + 1 < total {
            card = card.child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(mon.card_border)
                    .a11y_hidden(),
            );
        }
    }
    card
}

fn settings_kv_row(label: &str, value: &str, theme: &MacTheme) -> El {
    let p = theme.palette();
    row()
        .w_full()
        .h(30.0)
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .font(TextStyle::new(12.5, 500.0))
                .color(p.label_primary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(spacer())
        .child(
            text(value)
                .font(TextStyle::new(12.0, 520.0).tabular_nums())
                .color(p.label_secondary)
                .truncate(),
        )
}

fn localized_on_off(locale: UiLocale, enabled: bool) -> &'static str {
    match (locale, enabled) {
        (UiLocale::EnUs, true) => "Enabled",
        (UiLocale::EnUs, false) => "Disabled",
        (UiLocale::ZhTw | UiLocale::ZhHk, true) => "已啟用",
        (UiLocale::ZhTw | UiLocale::ZhHk, false) => "已停用",
        (UiLocale::ZhCn, true) => "已启用",
        (UiLocale::ZhCn, false) => "已停用",
    }
}

fn localized_pending(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::EnUs => "Updating…",
        UiLocale::ZhTw | UiLocale::ZhHk => "更新中…",
        UiLocale::ZhCn => "更新中…",
    }
}

fn localized_field(
    locale: UiLocale,
    zh_cn: &'static str,
    zh_hant: &'static str,
    en_us: &'static str,
) -> &'static str {
    match locale {
        UiLocale::ZhCn => zh_cn,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::EnUs => en_us,
    }
}

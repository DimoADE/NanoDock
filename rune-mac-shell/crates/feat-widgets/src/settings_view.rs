//! Localized Settings navigation items and declarative Rune Settings page for
//! [`crate::WidgetsFeature`].

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::tokens::ControlSize;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, SettingsGroup, SettingsNavItem, SettingsRenderCtx, WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, row, spacer, text};
use shell_widget_ir::WidgetAppearancePolicy;

use crate::feature::WIDGETS_SETTINGS_PAGE_GENERAL;
use crate::host::WidgetRuntimeSummary;

/// Builds localized Settings sidebar navigation items for Desktop Widgets.
pub(crate) fn build_settings_nav_items(locale: UiLocale) -> Vec<SettingsNavItem> {
    let (title, subtitle, keywords) = match locale {
        UiLocale::ZhCn => (
            "桌面小组件",
            "桌面液态玻璃小组件、智能叠放、工坊脚本与通知中心组件",
            vec!["小组件", "桌面", "智能叠放", "工坊", "widgets", "gallery"],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "桌面小工具",
            "桌面液態玻璃小工具、智慧堆疊、工坊腳本與通知中心元件",
            vec!["小工具", "桌面", "智慧堆疊", "工坊", "widgets", "gallery"],
        ),
        UiLocale::EnUs => (
            "Desktop Widgets",
            "Liquid Glass desktop widgets, Smart Stacks, Workshop DIY scripts, and accessories",
            vec!["widgets", "desktop", "smart stack", "workshop", "gallery"],
        ),
    };

    vec![SettingsNavItem {
        page_id: WIDGETS_SETTINGS_PAGE_GENERAL.to_owned(),
        group: SettingsGroup::Desktop,
        order: 10,
        title: title.to_owned(),
        subtitle: Some(subtitle.to_owned()),
        icon_name: "square.grid.2x2".to_owned(),
        keywords: keywords.into_iter().map(str::to_owned).collect(),
    }]
}

/// Renders the Desktop Widgets preferences page inside unified NanoDock Settings.
pub(crate) fn render_widgets_settings_page(
    ctx: &SettingsRenderCtx,
    summary: &WidgetRuntimeSummary,
) -> El {
    let theme = MacTheme {
        dark: ctx.dark,
        reduce_transparency: ctx.reduce_transparency,
        reduce_motion: ctx.reduce_motion,
        ..Default::default()
    };
    let (title, subtitle, open_label, rows_copy) = page_copy(ctx.locale);

    let emit_ctx = ctx.clone();
    let gallery_btn = MacButton::new(open_label)
        .key("feat-widgets-settings-open-gallery-btn")
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(&theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::WidgetGallery));
        }));

    let header = settings_page_header(
        "feat-widgets-settings-header",
        title,
        subtitle,
        gallery_btn,
        &theme,
    );

    let rows = vec![
        settings_info_row(
            "feat-widgets-row-show-desktop",
            rows_copy[0].0,
            rows_copy[0].1,
            bool_label(summary.show_desktop_widgets, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-widgets-row-policy",
            rows_copy[1].0,
            rows_copy[1].1,
            appearance_policy_label(summary.appearance_policy, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-widgets-row-dev-mode",
            rows_copy[2].0,
            rows_copy[2].1,
            bool_label(summary.dev_mode, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-widgets-row-aod",
            rows_copy[3].0,
            rows_copy[3].1,
            bool_label(summary.aod_mode, ctx.locale),
            &theme,
        ),
    ];

    col()
        .key("feat-widgets-settings-page")
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(14.0)
        .child(header)
        .child(settings_card("feat-widgets-settings-card", rows, &theme))
}

fn settings_page_header(
    key: &'static str,
    title: &str,
    subtitle: &str,
    action_btn: El,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    row()
        .key(key)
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
                    text(title)
                        .font(TextStyle::new(15.5, 680.0))
                        .color(p.label_primary),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        )
        .child(spacer())
        .child(action_btn)
}

fn settings_card(key: &'static str, rows: Vec<El>, theme: &MacTheme) -> El {
    let p = theme.palette();
    let mut card = col()
        .key(key)
        .w_full()
        .radius(12.0)
        .fill(p.fill_quaternary)
        .border(theme.hairline_dip(), p.table_column_separator);
    for (idx, item) in rows.into_iter().enumerate() {
        if idx > 0 {
            card = card.child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(p.table_column_separator),
            );
        }
        card = card.child(item);
    }
    card
}

fn settings_info_row(
    key: &'static str,
    title: &str,
    desc: &str,
    value: &str,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    let mut left = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
        text(title)
            .font(TextStyle::new(12.5, 580.0))
            .color(p.label_primary),
    );
    if !desc.is_empty() {
        left = left.child(
            text(desc)
                .font(TextStyle::new(11.0, 450.0))
                .color(p.label_secondary)
                .truncate(),
        );
    }
    row()
        .key(key)
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .child(left)
        .child(
            text(value)
                .font(TextStyle::new(12.0, 540.0))
                .color(p.label_secondary),
        )
}

fn bool_label(enabled: bool, locale: UiLocale) -> &'static str {
    match (enabled, locale) {
        (true, UiLocale::ZhCn) => "已启用",
        (false, UiLocale::ZhCn) => "已关闭",
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => "已啟用",
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => "已關閉",
        (true, UiLocale::EnUs) => "Enabled",
        (false, UiLocale::EnUs) => "Disabled",
    }
}

fn appearance_policy_label(policy: WidgetAppearancePolicy, locale: UiLocale) -> &'static str {
    match (policy, locale) {
        (WidgetAppearancePolicy::Auto, UiLocale::ZhCn) => "自动适应",
        (WidgetAppearancePolicy::AlwaysFullColor, UiLocale::ZhCn) => "始终全彩",
        (WidgetAppearancePolicy::AlwaysVibrant, UiLocale::ZhCn) => "始终单色通透",
        (WidgetAppearancePolicy::AlwaysClear, UiLocale::ZhCn) => "始终透明玻璃",
        (WidgetAppearancePolicy::AlwaysTinted, UiLocale::ZhCn) => "始终染色玻璃",
        (WidgetAppearancePolicy::Auto, UiLocale::ZhTw | UiLocale::ZhHk) => "自動適應",
        (WidgetAppearancePolicy::AlwaysFullColor, UiLocale::ZhTw | UiLocale::ZhHk) => "始終全彩",
        (WidgetAppearancePolicy::AlwaysVibrant, UiLocale::ZhTw | UiLocale::ZhHk) => "始終單色通透",
        (WidgetAppearancePolicy::AlwaysClear, UiLocale::ZhTw | UiLocale::ZhHk) => "始終透明玻璃",
        (WidgetAppearancePolicy::AlwaysTinted, UiLocale::ZhTw | UiLocale::ZhHk) => "始終染色玻璃",
        (WidgetAppearancePolicy::Auto, UiLocale::EnUs) => "Automatic",
        (WidgetAppearancePolicy::AlwaysFullColor, UiLocale::EnUs) => "Full Color",
        (WidgetAppearancePolicy::AlwaysVibrant, UiLocale::EnUs) => "Monochrome Vibrant",
        (WidgetAppearancePolicy::AlwaysClear, UiLocale::EnUs) => "Clear Glass",
        (WidgetAppearancePolicy::AlwaysTinted, UiLocale::EnUs) => "Tinted Glass",
    }
}

type CopyTable = (
    &'static str,
    &'static str,
    &'static str,
    [(&'static str, &'static str); 4],
);

fn page_copy(locale: UiLocale) -> CopyTable {
    match locale {
        UiLocale::ZhCn => (
            "桌面小组件",
            "管理桌面与通知中心小组件、智能叠放及工坊自定义脚本",
            "打开小组件库",
            [
                ("显示桌面小组件", "在桌面壁纸层渲染已固定的小组件卡片与智能叠放"),
                ("小组件色彩样式", "控制非焦点状态下全彩/通透/透明玻璃自动过渡策略"),
                ("开发者模式", "开启布局标尺、性能遥测与 4 标签诊断检查器（Ctrl+Shift+D）"),
                ("息屏微亮（AOD）", "在低功耗/息屏场景下保持精简轮廓显示"),
            ],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "桌面小工具",
            "管理桌面與通知中心小工具、智慧堆疊及工坊自訂腳本",
            "開啟小工具庫",
            [
                ("顯示桌面小工具", "在桌面桌布層算繪已固定的小工具卡片與智慧堆疊"),
                ("小工具色彩樣式", "控制非焦點狀態下全彩/通透/透明玻璃自動過渡策略"),
                ("開發者模式", "開啟版面標尺、效能遙測與 4 分頁診斷檢查器（Ctrl+Shift+D）"),
                ("息屏微亮（AOD）", "在低功耗/息屏情境下保持精簡輪廓顯示"),
            ],
        ),
        UiLocale::EnUs => (
            "Desktop Widgets",
            "Manage desktop and Notification Center widgets, Smart Stacks, and Workshop DIY scripts",
            "Open Widget Gallery",
            [
                ("Show Desktop Widgets", "Render pinned widget cards and Smart Stacks on the wallpaper layer"),
                ("Widget Appearance", "Automatic or forced Full Color, Vibrant, Clear, or Tinted style"),
                ("Developer Mode", "Enable layout calipers, perf counters, and 4-tab inspector (Ctrl+Shift+D)"),
                ("Always-On Dimming (AOD)", "Keep simplified low-power widget outlines when dimmed"),
            ],
        ),
    }
}

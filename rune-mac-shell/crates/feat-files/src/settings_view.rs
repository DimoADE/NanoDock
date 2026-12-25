//! Localized Settings navigation items and declarative Rune Settings page for
//! [`crate::FilesFeature`].

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::tokens::ControlSize;
use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, SettingsGroup, SettingsNavItem, SettingsRenderCtx, WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, row, spacer, text};

use crate::feature::FILES_SETTINGS_PAGE_GENERAL;

/// Builds localized Settings sidebar navigation items for NanoFiles.
pub(crate) fn build_settings_nav_items(locale: UiLocale) -> Vec<SettingsNavItem> {
    let (title, subtitle, keywords) = match locale {
        UiLocale::ZhCn => (
            "NanoFiles 文件管理",
            "多标签液态玻璃文件浏览器、Drop Shelf 与快捷键接管",
            vec![
                "文件",
                "访达",
                "finder",
                "nanofiles",
                "win+e",
                "标签页",
                "暂存架",
            ],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "NanoFiles 檔案管理",
            "多分頁液態玻璃檔案瀏覽器、Drop Shelf 與快速鍵接管",
            vec![
                "檔案",
                "訪達",
                "finder",
                "nanofiles",
                "win+e",
                "分頁",
                "暫存架",
            ],
        ),
        UiLocale::EnUs => (
            "NanoFiles",
            "Multi-tab Liquid Glass file manager, Drop Shelf, and Explorer routing",
            vec![
                "files",
                "finder",
                "explorer",
                "nanofiles",
                "win+e",
                "tabs",
                "shelf",
            ],
        ),
    };

    vec![SettingsNavItem {
        page_id: FILES_SETTINGS_PAGE_GENERAL.to_owned(),
        group: SettingsGroup::Productivity,
        order: 10,
        title: title.to_owned(),
        subtitle: Some(subtitle.to_owned()),
        icon_name: "folder.fill".to_owned(),
        keywords: keywords.into_iter().map(str::to_owned).collect(),
    }]
}

/// Renders the NanoFiles preferences page inside unified NanoDock Settings.
pub(crate) fn render_files_settings_page(
    ctx: &SettingsRenderCtx,
    prefs: &NanoFilesPreferences,
) -> El {
    let theme = MacTheme {
        dark: ctx.dark,
        reduce_transparency: ctx.reduce_transparency,
        reduce_motion: ctx.reduce_motion,
        ..Default::default()
    };
    let (title, subtitle, open_label, rows_copy) = page_copy(ctx.locale);

    let emit_ctx = ctx.clone();
    let open_btn = MacButton::new(open_label)
        .key("feat-files-settings-open-btn")
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(&theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::Files {
                path: None,
            }));
        }));

    let header = settings_page_header(
        "feat-files-settings-header",
        title,
        subtitle,
        open_btn,
        &theme,
    );

    let rows = vec![
        settings_info_row(
            "feat-files-row-enabled",
            rows_copy[0].0,
            rows_copy[0].1,
            bool_label(prefs.enabled, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-files-row-view",
            rows_copy[1].0,
            rows_copy[1].1,
            view_mode_label(prefs.default_view, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-files-row-win-e",
            rows_copy[2].0,
            rows_copy[2].1,
            bool_label(prefs.intercept_win_e, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-files-row-dock-finder",
            rows_copy[3].0,
            rows_copy[3].1,
            bool_label(prefs.intercept_dock_finder, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-files-row-shelf",
            rows_copy[4].0,
            rows_copy[4].1,
            bool_label(prefs.show_drop_shelf, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-files-row-new-tab",
            rows_copy[5].0,
            rows_copy[5].1,
            bool_label(prefs.open_in_new_tab, ctx.locale),
            &theme,
        ),
    ];

    col()
        .key("feat-files-settings-page")
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(14.0)
        .child(header)
        .child(settings_card("feat-files-settings-card", rows, &theme))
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

fn view_mode_label(view: u32, locale: UiLocale) -> &'static str {
    match (view, locale) {
        (1, UiLocale::ZhCn) => "网格视图",
        (2, UiLocale::ZhCn) => "分栏视图",
        (_, UiLocale::ZhCn) => "列表视图",
        (1, UiLocale::ZhTw | UiLocale::ZhHk) => "網格檢視",
        (2, UiLocale::ZhTw | UiLocale::ZhHk) => "分欄檢視",
        (_, UiLocale::ZhTw | UiLocale::ZhHk) => "列表檢視",
        (1, UiLocale::EnUs) => "Icon Grid",
        (2, UiLocale::EnUs) => "Columns",
        (_, UiLocale::EnUs) => "List",
    }
}

type CopyTable = (
    &'static str,
    &'static str,
    &'static str,
    [(&'static str, &'static str); 6],
);

fn page_copy(locale: UiLocale) -> CopyTable {
    match locale {
        UiLocale::ZhCn => (
            "NanoFiles 文件管理",
            "支持多标签浏览、OLE 跨窗口拖拽、分栏预览与 Drop Shelf 暂存",
            "打开 NanoFiles",
            [
                ("启用 NanoFiles", "作为 NanoDock 生态默认文件管理窗口运行"),
                ("默认浏览视图", "新建标签页或打开目录时使用的初始布局模式"),
                ("接管 Win+E 快捷键", "按下 Win+E 时直接打开 NanoFiles"),
                ("接管 Dock 访达入口", "点击 Dock 访达图标时启动 NanoFiles"),
                ("侧边栏 Drop Shelf", "在侧边栏底部展示跨目录临时文件暂存架"),
                ("新标签页打开文件夹", "从外部入口打开目录时优先复用窗口并新建标签"),
            ],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "NanoFiles 檔案管理",
            "支援多分頁瀏覽、OLE 跨視窗拖曳、分欄預覽與 Drop Shelf 暫存",
            "開啟 NanoFiles",
            [
                ("啟用 NanoFiles", "作為 NanoDock 生態預設檔案管理視窗執行"),
                ("預設瀏覽檢視", "新建分頁或開啟目錄時使用的初始版面模式"),
                ("接管 Win+E 快速鍵", "按下 Win+E 時直接開啟 NanoFiles"),
                ("接管 Dock 訪達入口", "點擊 Dock 訪達圖示時啟動 NanoFiles"),
                ("側邊欄 Drop Shelf", "在側邊欄底部顯示跨目錄暫存檔案架"),
                ("新分頁開啟資料夾", "從外部入口開啟目錄時優先複用視窗並新建分頁"),
            ],
        ),
        UiLocale::EnUs => (
            "NanoFiles",
            "Multi-tab file browser with OLE drag-and-drop, column preview, and Drop Shelf",
            "Open NanoFiles",
            [
                ("Enable NanoFiles", "Run NanoFiles as the default NanoDock file manager"),
                ("Default View", "Initial presentation layout for new tabs and folders"),
                ("Intercept Win+E", "Open NanoFiles when pressing the Win+E shortcut"),
                ("Route Dock Finder", "Launch NanoFiles from the Dock Finder icon"),
                ("Sidebar Drop Shelf", "Show temporary multi-folder staging shelf in sidebar"),
                ("Open Folders in New Tab", "Reuse existing window and append a new tab"),
            ],
        ),
    }
}

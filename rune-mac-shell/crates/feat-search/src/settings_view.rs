//! Localized Settings navigation items and declarative Rune Settings pages for [`crate::SearchFeature`].

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, SettingsGroup, SettingsNavItem, SettingsRenderCtx, WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, row, spacer, text};
use shell_search::service::{IndexBackendTier, IndexStatusSnapshot};
use shell_ui::colors::search_colors;

use crate::feature::{
    SEARCH_FEATURE_ID, SEARCH_SETTINGS_PAGE_GENERAL, SEARCH_SETTINGS_PAGE_INDEX,
    SEARCH_VERB_REBUILD_INDEX,
};
use crate::ui::{format_thousands, search_strings};

/// Builds localized Settings sidebar navigation items for NanoSearch General & Index pages.
pub(crate) fn build_settings_nav_items(locale: UiLocale) -> Vec<SettingsNavItem> {
    let (gen_sub, idx_title, idx_sub, gen_kw, idx_kw) = match locale {
        UiLocale::ZhCn => (
            "全盘瞬时搜索、拼音首字母与 Spotlight 联动",
            "搜索索引与服务",
            "NTFS USN 实时后台服务、卷统计与排除规则",
            vec![
                "搜索",
                "全盘搜索",
                "拼音",
                "文件检索",
                "spotlight",
                "nanosearch",
            ],
            vec!["索引", "usn", "ntfs", "服务", "重建索引", "排除规则"],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "全碟瞬時搜尋、拼音首字母與 Spotlight 連動",
            "搜尋索引與服務",
            "NTFS USN 即時背景服務、磁碟區統計與排除規則",
            vec![
                "搜尋",
                "全碟搜尋",
                "拼音",
                "檔案檢索",
                "spotlight",
                "nanosearch",
            ],
            vec!["索引", "usn", "ntfs", "服務", "重建索引", "排除規則"],
        ),
        UiLocale::EnUs => (
            "Instant file search, pinyin initials, and Spotlight integration",
            "Search Index & Service",
            "NTFS USN live service, volume telemetry, and exclusion rules",
            vec!["search", "files", "pinyin", "spotlight", "nanosearch"],
            vec!["index", "usn", "ntfs", "service", "rebuild", "exclusions"],
        ),
    };

    vec![
        SettingsNavItem {
            page_id: SEARCH_SETTINGS_PAGE_GENERAL.to_owned(),
            group: SettingsGroup::Productivity,
            order: 10,
            title: "NanoSearch".to_owned(),
            subtitle: Some(gen_sub.to_owned()),
            icon_name: "magnifyingglass".to_owned(),
            keywords: gen_kw.into_iter().map(str::to_owned).collect(),
        },
        SettingsNavItem {
            page_id: SEARCH_SETTINGS_PAGE_INDEX.to_owned(),
            group: SettingsGroup::Productivity,
            order: 11,
            title: idx_title.to_owned(),
            subtitle: Some(idx_sub.to_owned()),
            icon_name: "externaldrive.badge.checkmark".to_owned(),
            keywords: idx_kw.into_iter().map(str::to_owned).collect(),
        },
    ]
}

/// Renders the NanoSearch general preferences page inside unified Settings.
pub(crate) fn render_general_settings_page(ctx: &SettingsRenderCtx) -> El {
    let s = search_strings(ctx.locale);
    let theme = settings_theme(ctx);
    let colors = search_colors(ctx.dark, ctx.reduce_transparency);
    let prefs = &ctx.settings.preferences.search;
    let (subtitle, open_label, row_labels) = general_page_copy(ctx.locale);

    let emit_ctx = ctx.clone();
    let open_btn = MacButton::new(open_label)
        .key("feat-search-settings-open-btn")
        .icon(&MacIcon::SEARCH)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(&theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::OpenWindow(WindowSurfaceKind::Search {
                query: None,
            }));
        }));

    let header = settings_page_header(
        "feat-search-settings-header",
        s.app_title,
        subtitle,
        open_btn,
        &theme,
    );

    let rows = vec![
        settings_info_row(
            "feat-search-row-enabled",
            row_labels[0].0,
            row_labels[0].1,
            settings_bool_label(prefs.enabled, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-search-row-pinyin",
            row_labels[1].0,
            row_labels[1].1,
            settings_bool_label(prefs.match_pinyin_initials, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-search-row-spotlight",
            row_labels[2].0,
            row_labels[2].1,
            settings_bool_label(prefs.integrate_spotlight, ctx.locale),
            &theme,
        ),
        settings_info_row(
            "feat-search-row-files",
            row_labels[3].0,
            row_labels[3].1,
            settings_bool_label(prefs.accelerate_nanofiles_search, ctx.locale),
            &theme,
        ),
    ];

    col()
        .key("feat-search-settings-general-page")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(header)
        .child(settings_card(
            "feat-search-settings-general-card",
            rows,
            &theme,
            &colors,
        ))
}

/// Renders the NanoSearch indexing & service telemetry page inside unified Settings.
pub(crate) fn render_index_settings_page(
    ctx: &SettingsRenderCtx,
    status: Option<IndexStatusSnapshot>,
) -> El {
    let theme = settings_theme(ctx);
    let colors = search_colors(ctx.dark, ctx.reduce_transparency);
    let prefs = &ctx.settings.preferences.search;
    let (title, subtitle, rebuild_label, tier_row_title, stats_row_title, excl_row_title) =
        index_page_copy(ctx.locale);
    let (tier_val, stats_val) = format_index_telemetry(status, ctx.locale);

    let emit_ctx = ctx.clone();
    let rebuild_btn = MacButton::new(rebuild_label)
        .key("feat-search-settings-rebuild-btn")
        .icon(&MacIcon::REFRESH)
        .role(ButtonRole::Default)
        .size(ControlSize::Small)
        .build(&theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::Custom {
                feature: SEARCH_FEATURE_ID,
                verb: SEARCH_VERB_REBUILD_INDEX.to_owned(),
                payload: String::new(),
            });
        }));

    let header = settings_page_header(
        "feat-search-settings-index-header",
        title,
        subtitle,
        rebuild_btn,
        &theme,
    );

    let excl_val = prefs.excluded_patterns.len().to_string();
    let rows = vec![
        settings_info_row("feat-search-row-tier", tier_row_title, "", &tier_val, &theme),
        settings_info_row(
            "feat-search-row-stats",
            stats_row_title,
            "",
            &stats_val,
            &theme,
        ),
        settings_info_row(
            "feat-search-row-exclusions",
            excl_row_title,
            "",
            &excl_val,
            &theme,
        ),
    ];

    col()
        .key("feat-search-settings-index-page")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(header)
        .child(settings_card(
            "feat-search-settings-index-card",
            rows,
            &theme,
            &colors,
        ))
}

fn settings_theme(ctx: &SettingsRenderCtx) -> MacTheme {
    MacTheme {
        dark: ctx.dark,
        reduce_transparency: ctx.reduce_transparency,
        reduce_motion: ctx.reduce_motion,
        ..Default::default()
    }
}

fn settings_bool_label(enabled: bool, locale: UiLocale) -> &'static str {
    match (enabled, locale) {
        (true, UiLocale::ZhCn) => "已开启",
        (false, UiLocale::ZhCn) => "已关闭",
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => "已開啟",
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => "已關閉",
        (true, UiLocale::EnUs) => "Enabled",
        (false, UiLocale::EnUs) => "Disabled",
    }
}

fn general_page_copy(
    locale: UiLocale,
) -> (&'static str, &'static str, [(&'static str, &'static str); 4]) {
    match locale {
        UiLocale::ZhCn => (
            "毫秒级全盘文件索引、中文拼音首字母与 Spotlight 深度联动",
            "打开 NanoSearch",
            [
                ("启用全盘搜索", "允许在后台维护文件索引与瞬时查询"),
                ("中文拼音首字母", "支持通过拼音首字母匹配中文文件名"),
                ("接入 Spotlight 搜索", "在 Spotlight 结果中显示高相关文件命中"),
                ("加速 NanoFiles 目录搜索", "使用内存索引替代目录递归遍历"),
            ],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "毫秒級全碟檔案索引、中文拼音首字母與 Spotlight 深度連動",
            "開啟 NanoSearch",
            [
                ("啟用全碟搜尋", "允許在背景維護檔案索引與瞬時查詢"),
                ("中文拼音首字母", "支援透過拼音首字母比對中文檔名"),
                ("接入 Spotlight 搜尋", "在 Spotlight 結果中顯示高相關檔案項目"),
                ("加速 NanoFiles 目錄搜尋", "使用記憶體索引取代目錄遞迴掃描"),
            ],
        ),
        UiLocale::EnUs => (
            "Instant local file indexing, pinyin initials, and Spotlight integration",
            "Open NanoSearch",
            [
                (
                    "Enable NanoSearch",
                    "Maintain instant in-memory file index in the background",
                ),
                (
                    "Pinyin Initials",
                    "Match Chinese filenames using pinyin initials",
                ),
                (
                    "Spotlight Integration",
                    "Surface ranked file matches directly in Spotlight",
                ),
                (
                    "Accelerate NanoFiles",
                    "Use instant index for scoped directory searches",
                ),
            ],
        ),
    }
}

fn index_page_copy(
    locale: UiLocale,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match locale {
        UiLocale::ZhCn => (
            "搜索索引与服务",
            "查看索引后端层级、条目规模并按需重建索引",
            "重建索引",
            "索引引擎模式",
            "已索引规模",
            "排除模式数量",
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "搜尋索引與服務",
            "檢視索引後端層級、項目規模並按需重建索引",
            "重建索引",
            "索引引擎模式",
            "已索引規模",
            "排除模式數量",
        ),
        UiLocale::EnUs => (
            "Search Index & Service",
            "Inspect active backend tier, index telemetry, and rebuild on demand",
            "Rebuild Index",
            "Backend Tier",
            "Indexed Entries",
            "Excluded Patterns",
        ),
    }
}

fn format_index_telemetry(
    status: Option<IndexStatusSnapshot>,
    locale: UiLocale,
) -> (String, String) {
    let Some(st) = status else {
        let standby = match locale {
            UiLocale::EnUs => "Standby",
            UiLocale::ZhTw | UiLocale::ZhHk => "待機中",
            UiLocale::ZhCn => "待机中",
        };
        return (standby.to_owned(), "--".to_owned());
    };

    let tier_str = match (st.tier, locale) {
        (IndexBackendTier::TierANtfsService, UiLocale::EnUs) => "NTFS USN Service (Tier A)",
        (IndexBackendTier::TierANtfsService, UiLocale::ZhTw | UiLocale::ZhHk) => {
            "NTFS USN 即時服務 (Tier A)"
        }
        (IndexBackendTier::TierANtfsService, UiLocale::ZhCn) => "NTFS USN 实时服务 (Tier A)",
        (IndexBackendTier::TierBDirectUsn, UiLocale::EnUs) => "Direct USN (Tier B)",
        (IndexBackendTier::TierBDirectUsn, UiLocale::ZhTw | UiLocale::ZhHk) => {
            "管理員直連 USN (Tier B)"
        }
        (IndexBackendTier::TierBDirectUsn, UiLocale::ZhCn) => "管理员直连 USN (Tier B)",
        (IndexBackendTier::TierCPortableFallback, UiLocale::EnUs) => "Portable Fallback (Tier C)",
        (IndexBackendTier::TierCPortableFallback, UiLocale::ZhTw | UiLocale::ZhHk) => {
            "可攜索引模式 (Tier C)"
        }
        (IndexBackendTier::TierCPortableFallback, UiLocale::ZhCn) => "便携索引模式 (Tier C)",
    };

    let mem_mb = st.indexed_bytes_estimate as f64 / (1024.0 * 1024.0);
    let stats_str = match locale {
        UiLocale::EnUs => format!(
            "{} vols · {} entries · {:.1} MB",
            st.volume_count,
            format_thousands(st.total_entries),
            mem_mb
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => format!(
            "{} 磁碟區 · {} 項 · {:.1} MB",
            st.volume_count,
            format_thousands(st.total_entries),
            mem_mb
        ),
        UiLocale::ZhCn => format!(
            "{} 卷 · {} 项 · {:.1} MB",
            st.volume_count,
            format_thousands(st.total_entries),
            mem_mb
        ),
    };
    (tier_str.to_owned(), stats_str)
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

fn settings_card(
    key: &'static str,
    rows: Vec<El>,
    theme: &MacTheme,
    colors: &shell_ui::colors::SearchColors,
) -> El {
    let mut card = col()
        .key(key)
        .w_full()
        .radius(12.0)
        .fill(colors.inspector_bg)
        .border(theme.hairline_dip(), colors.hairline);
    for (idx, item) in rows.into_iter().enumerate() {
        if idx > 0 {
            card = card.child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(colors.hairline),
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

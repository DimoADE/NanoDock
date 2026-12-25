//! Localized Settings navigation items and declarative Rune Settings page for
//! [`crate::StageManagerFeature`].

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::tokens::ControlSize;
use macos_optical::OpticalQualityTier;
use nano_i18n::UiLocale;
use nano_shell_api::{AppCommand, SettingsGroup, SettingsNavItem, SettingsRenderCtx};
use rune::{El, TextStyle, TxHandler, col, el, row, spacer, text};

use crate::feature::{
    STAGE_MANAGER_FEATURE_ID, STAGE_MANAGER_SETTINGS_PAGE_GENERAL, STAGE_MANAGER_VERB_TOGGLE,
};
use crate::ui::{StageAnimMode, StageManagerConfig, StageSpringPreset};

/// Builds localized Settings sidebar navigation items for Stage Manager.
pub(crate) fn build_settings_nav_items(locale: UiLocale) -> Vec<SettingsNavItem> {
    let (title, subtitle, keywords) = match locale {
        UiLocale::ZhCn => (
            "台前调度",
            "3D 透视侧栏分组、手势飞行过渡与桌面点击显示",
            vec![
                "台前调度",
                "窗口分组",
                "侧栏",
                "飞行动画",
                "最小化",
                "stage manager",
            ],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "幕前調度",
            "3D 透視側欄分組、飛行動畫過渡與點擊桌面顯示",
            vec![
                "幕前調度",
                "視窗分組",
                "側欄",
                "飛行動畫",
                "最小化",
                "stage manager",
            ],
        ),
        UiLocale::EnUs => (
            "Stage Manager",
            "3D perspective sidebar groups, flight transitions, and desktop reveal",
            vec![
                "stage manager",
                "window groups",
                "sidebar",
                "flight",
                "minimize",
                "desktop",
            ],
        ),
    };

    vec![SettingsNavItem {
        page_id: STAGE_MANAGER_SETTINGS_PAGE_GENERAL.to_owned(),
        group: SettingsGroup::Desktop,
        order: 20,
        title: title.to_owned(),
        subtitle: Some(subtitle.to_owned()),
        icon_name: "squares.leading.rectangle".to_owned(),
        keywords: keywords.into_iter().map(str::to_owned).collect(),
    }]
}

/// Renders the Stage Manager preferences page inside unified NanoDock Settings.
pub(crate) fn render_stage_manager_settings_page(
    ctx: &SettingsRenderCtx,
    cfg: &StageManagerConfig,
    quality_tier: OpticalQualityTier,
) -> El {
    let theme = MacTheme {
        dark: ctx.dark,
        reduce_transparency: ctx.reduce_transparency,
        reduce_motion: ctx.reduce_motion,
        ..Default::default()
    };
    let (title, subtitle, toggle_label, row_copy) = page_copy(ctx.locale, cfg.enabled);

    let emit_ctx = ctx.clone();
    let toggle_btn = MacButton::new(toggle_label)
        .key("feat-stage-manager-settings-toggle-btn")
        .role(if cfg.enabled {
            ButtonRole::Default
        } else {
            ButtonRole::Prominent
        })
        .size(ControlSize::Small)
        .build(&theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_ctx.emit(AppCommand::Custom {
                feature: STAGE_MANAGER_FEATURE_ID,
                verb: STAGE_MANAGER_VERB_TOGGLE.to_owned(),
                payload: String::new(),
            });
        }));

    let header = settings_page_header(
        "feat-stage-manager-settings-header",
        title,
        subtitle,
        toggle_btn,
        &theme,
    );
    let rows = build_settings_rows(ctx, cfg, quality_tier, &row_copy, &theme);

    col()
        .key("feat-stage-manager-settings-general-page")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(header)
        .child(settings_card(
            "feat-stage-manager-settings-card",
            rows,
            &theme,
        ))
}

fn build_settings_rows(
    ctx: &SettingsRenderCtx,
    cfg: &StageManagerConfig,
    quality_tier: OpticalQualityTier,
    row_copy: &[(&str, &str); 9],
    theme: &MacTheme,
) -> Vec<El> {
    let mut rows = vec![
        settings_info_row(
            "feat-stage-manager-row-enabled",
            row_copy[0].0,
            row_copy[0].1,
            bool_label(cfg.enabled, ctx.locale),
            theme,
        ),
        settings_info_row(
            "feat-stage-manager-row-show-thumbnails",
            row_copy[1].0,
            row_copy[1].1,
            bool_label(cfg.show_thumbnails, ctx.locale),
            theme,
        ),
    ];
    if cfg.show_thumbnails {
        rows.push(settings_info_row(
            "feat-stage-manager-row-live-thumbnails",
            row_copy[2].0,
            row_copy[2].1,
            bool_label(cfg.live_thumbnails, ctx.locale),
            theme,
        ));
    }
    rows.extend([
        settings_info_row(
            "feat-stage-manager-row-sidebar",
            row_copy[3].0,
            row_copy[3].1,
            bool_label(cfg.show_recent_apps_sidebar, ctx.locale),
            theme,
        ),
        settings_info_row(
            "feat-stage-manager-row-wallpaper",
            row_copy[4].0,
            row_copy[4].1,
            bool_label(cfg.click_wallpaper_to_reveal_desktop, ctx.locale),
            theme,
        ),
        settings_info_row(
            "feat-stage-manager-row-grouping",
            row_copy[5].0,
            row_copy[5].1,
            grouping_label(cfg.group_same_app_windows_together, ctx.locale),
            theme,
        ),
        settings_info_row(
            "feat-stage-manager-row-anim-mode",
            row_copy[6].0,
            row_copy[6].1,
            anim_mode_label(cfg.anim_mode, ctx.locale),
            theme,
        ),
        settings_info_row(
            "feat-stage-manager-row-spring",
            row_copy[7].0,
            row_copy[7].1,
            spring_preset_label(cfg.spring_preset, ctx.locale),
            theme,
        ),
        settings_info_row(
            "feat-stage-manager-row-optical-tier",
            row_copy[8].0,
            row_copy[8].1,
            optical_tier_label(quality_tier, ctx.locale),
            theme,
        ),
    ]);
    rows
}

fn page_copy(
    locale: UiLocale,
    enabled: bool,
) -> (
    &'static str,
    &'static str,
    &'static str,
    [(&'static str, &'static str); 9],
) {
    match locale {
        UiLocale::ZhCn => (
            "台前调度",
            "自动整理应用窗口组、3D 侧栏预览并接管窗口最小化飞行过渡",
            if enabled { "关闭台前调度" } else { "开启台前调度" },
            [
                ("台前调度状态", "接管桌面窗口分组与最小化仲裁，避免重复 Dock 磁贴"),
                ("侧栏窗口缩略图", "在侧栏卡片上渲染窗口画面预览，关闭后仅显示磨砂图标以节省内存"),
                ("实时刷新缩略图", "持续更新可见侧栏窗口预览；关闭后在收起时保留静态快照以降低显存与功耗"),
                ("显示最近使用的 App 侧栏", "在显示器外侧显示 3D 透视最近窗口组"),
                ("点击壁纸显示桌面", "轻点空白桌面临时收起当前舞台并展示桌面图标"),
                ("同应用窗口分组", "控制同一应用的新窗口是合并到同组还是逐个展示"),
                ("侧栏展开模式", "切换原生透视微展、水平展开或 3D 扇形弧展"),
                ("弹簧物理手感", "调整悬停、扇形展开与 3D 飞行过渡的阻尼曲线"),
                ("3D 预览光学档位", "与 RenderRuntimeSignals 联动的 GPU 渲染质量档位"),
            ],
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "幕前調度",
            "自動整理應用程式視窗組、3D 側欄預覽並接管視窗最小化飛行動畫",
            if enabled { "關閉幕前調度" } else { "開啟幕前調度" },
            [
                ("幕前調度狀態", "接管桌面視窗分組與最小化仲裁，避免重複 Dock 磚塊"),
                ("側欄視窗縮圖", "在側欄卡片上算繪視窗畫面預覽，關閉後僅顯示霧面圖示以節省記憶體"),
                ("即時更新縮圖", "持續更新可見側欄視窗預覽；關閉後於收起時保留靜態快照以降低顯存與耗電"),
                ("顯示最近使用的 App 側欄", "在螢幕外側顯示 3D 透視最近視窗組"),
                ("點擊背景顯示桌面", "輕點空白桌面暫時收起目前舞台並顯示桌面圖示"),
                ("同應用程式視窗分組", "控制同一應用程式的新視窗是一併顯示或逐個顯示"),
                ("側欄展開模式", "切換原生透視微展、水平展開或 3D 扇形弧展"),
                ("彈簧物理手感", "調整懸停、扇形展開與 3D 飛行過渡的阻尼曲線"),
                ("3D 預覽光學檔位", "與 RenderRuntimeSignals 連動的 GPU 算繪品質檔位"),
            ],
        ),
        UiLocale::EnUs => (
            "Stage Manager",
            "Organize active app groups with a 3D perspective sidebar and unified minimize flights",
            if enabled {
                "Turn Off Stage Manager"
            } else {
                "Turn On Stage Manager"
            },
            [
                (
                    "Stage Manager Status",
                    "Arbitrates window minimize flights and suppresses duplicate Dock tiles",
                ),
                (
                    "Sidebar Window Thumbnails",
                    "Render real window previews on sidebar cards; disable for frosted icon cards",
                ),
                (
                    "Live Thumbnail Updates",
                    "Keep live WGC capture running for visible sidebar cards instead of static snapshots",
                ),
                (
                    "Recent Apps Sidebar",
                    "Show the 3D perspective strip of recent window groups along the monitor edge",
                ),
                (
                    "Click Wallpaper to Reveal Desktop",
                    "Click empty desktop space to temporarily tuck away the active stage",
                ),
                (
                    "Window Grouping",
                    "Show all windows from an application at once or one at a time",
                ),
                (
                    "Sidebar Expansion Mode",
                    "Choose Native parallax, horizontal Strip, or 3D Arc fan layout",
                ),
                (
                    "Spring Physics Preset",
                    "Controls hover, fan expansion, and 3D flight damping curves",
                ),
                (
                    "3D Preview Optical Tier",
                    "GPU quality tier synchronized with RenderRuntimeSignals",
                ),
            ],
        ),
    }
}

fn bool_label(value: bool, locale: UiLocale) -> &'static str {
    match (value, locale) {
        (true, UiLocale::ZhCn) => "已开启",
        (false, UiLocale::ZhCn) => "已关闭",
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => "已開啟",
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => "已關閉",
        (true, UiLocale::EnUs) => "Enabled",
        (false, UiLocale::EnUs) => "Disabled",
    }
}

fn grouping_label(all_at_once: bool, locale: UiLocale) -> &'static str {
    match (all_at_once, locale) {
        (true, UiLocale::ZhCn) => "全部同时显示",
        (false, UiLocale::ZhCn) => "逐个显示",
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => "全部同時顯示",
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => "逐個顯示",
        (true, UiLocale::EnUs) => "All at Once",
        (false, UiLocale::EnUs) => "One at a Time",
    }
}

fn anim_mode_label(mode: StageAnimMode, locale: UiLocale) -> &'static str {
    match (mode, locale) {
        (StageAnimMode::Native, UiLocale::ZhCn) => "原生透视",
        (StageAnimMode::Native, UiLocale::ZhTw | UiLocale::ZhHk) => "原生透視",
        (StageAnimMode::Native, UiLocale::EnUs) => "Native",
        (StageAnimMode::Strip, UiLocale::ZhCn) => "水平展开",
        (StageAnimMode::Strip, UiLocale::ZhTw | UiLocale::ZhHk) => "水平展開",
        (StageAnimMode::Strip, UiLocale::EnUs) => "Strip",
        (StageAnimMode::Arc, UiLocale::ZhCn) => "3D 弧形扇展",
        (StageAnimMode::Arc, UiLocale::ZhTw | UiLocale::ZhHk) => "3D 弧形扇展",
        (StageAnimMode::Arc, UiLocale::EnUs) => "Arc",
    }
}

fn spring_preset_label(preset: StageSpringPreset, locale: UiLocale) -> &'static str {
    match (preset, locale) {
        (StageSpringPreset::Apple, UiLocale::ZhCn) => "Apple 均衡",
        (StageSpringPreset::Apple, UiLocale::ZhTw | UiLocale::ZhHk) => "Apple 均衡",
        (StageSpringPreset::Apple, UiLocale::EnUs) => "Apple",
        (StageSpringPreset::Bouncy, UiLocale::ZhCn) => "灵动回弹",
        (StageSpringPreset::Bouncy, UiLocale::ZhTw | UiLocale::ZhHk) => "靈動回彈",
        (StageSpringPreset::Bouncy, UiLocale::EnUs) => "Bouncy",
        (StageSpringPreset::Smooth, UiLocale::ZhCn) => "柔滑阻尼",
        (StageSpringPreset::Smooth, UiLocale::ZhTw | UiLocale::ZhHk) => "柔滑阻尼",
        (StageSpringPreset::Smooth, UiLocale::EnUs) => "Smooth",
    }
}

fn optical_tier_label(tier: OpticalQualityTier, locale: UiLocale) -> &'static str {
    match (tier, locale) {
        (OpticalQualityTier::Full, UiLocale::ZhCn) => "全质量 (独显)",
        (OpticalQualityTier::Full, UiLocale::ZhTw | UiLocale::ZhHk) => "全品質 (獨顯)",
        (OpticalQualityTier::Full, UiLocale::EnUs) => "Full Quality",
        (OpticalQualityTier::IntegratedGpu, UiLocale::ZhCn) => "核显节能档位",
        (OpticalQualityTier::IntegratedGpu, UiLocale::ZhTw | UiLocale::ZhHk) => "內顯節能檔位",
        (OpticalQualityTier::IntegratedGpu, UiLocale::EnUs) => "Integrated GPU",
    }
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

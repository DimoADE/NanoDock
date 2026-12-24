use std::collections::BTreeMap;

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};
use shell_ui::UiLocale;
use shell_ui::popover::gallery_window::{self, Draft, Gallery, Item};
use shell_ui::widget_renderer::WidgetGalleryTemplate;
use shell_widget_ir::{
    CrossAlign, FontRole, KeyedWidgetNode, SemanticRole, SfSymbol, WidgetBackground,
    WidgetCardStyle, WidgetCategory, WidgetNode, WidgetSize, WidgetTree,
};

use crate::helpers::{snapshot_output_dir, write_png};

fn make_tree(
    id: &str,
    size: WidgetSize,
    bg: WidgetBackground,
    symbol: SfSymbol,
    title: &str,
    value: &str,
    sub: &str,
) -> WidgetTree {
    let is_acc = size.is_accessory();
    let pad = size.inner_padding_dip();
    let header = KeyedWidgetNode::new(
        "hdr",
        WidgetNode::Row {
            gap_dip: 5.0,
            padding_dip: 0.0,
            align: CrossAlign::Center,
            children: vec![
                KeyedWidgetNode::new(
                    "ic",
                    WidgetNode::Icon {
                        symbol,
                        size_dip: if is_acc { 13.0 } else { 15.0 },
                        role: SemanticRole::Accent,
                    },
                ),
                KeyedWidgetNode::new(
                    "ttl",
                    WidgetNode::Text {
                        value: title.into(),
                        font: FontRole::Caption,
                        size_dip: if is_acc { 11.5 } else { 12.5 },
                        bold: true,
                        tabular_nums: false,
                        max_lines: 1,
                        role: SemanticRole::Secondary,
                    },
                ),
            ],
        },
    );
    let metric = KeyedWidgetNode::new(
        "val",
        WidgetNode::Text {
            value: value.into(),
            font: if is_acc { FontRole::Title } else { FontRole::Display },
            size_dip: if is_acc { 18.0 } else { 28.0 },
            bold: true,
            tabular_nums: true,
            max_lines: 1,
            role: SemanticRole::Primary,
        },
    );
    let mut children = vec![header, metric];
    if !is_acc {
        children.push(KeyedWidgetNode::new(
            "sub",
            WidgetNode::Text {
                value: sub.into(),
                font: FontRole::Caption,
                size_dip: 11.5,
                bold: false,
                tabular_nums: false,
                max_lines: 1,
                role: SemanticRole::Secondary,
            },
        ));
    }
    WidgetTree {
        manifest_id: id.into(),
        size,
        background: bg,
        root: KeyedWidgetNode::new(
            "root",
            WidgetNode::Column {
                gap_dip: if is_acc { 4.0 } else { 6.0 },
                padding_dip: pad,
                align: CrossAlign::Start,
                children,
            },
        ),
        next_refresh_secs: 60,
        smart_relevance_score: 0.8,
        skeleton_loading: false,
    }
}

fn demo_gallery(dark: bool, reduced: bool, nc: bool, style: WidgetCardStyle) -> Gallery {
    use WidgetCategory::*;
    let specs = [
        ("clock_calendar", "时钟与日程", Clock, SfSymbol::Clock, WidgetBackground::SystemGlass, "09:41", "周一 · 3 项日程", vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("weather_air", "天气与空气", Weather, SfSymbol::CloudSun, WidgetBackground::Gradient { from_rgb: [46, 128, 212], to_rgb: [28, 78, 152], angle_deg: 155.0 }, "22°", "上海 · 晴朗 AQI 28", vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("batteries_devices", "电池与设备", System, SfSymbol::Battery100, WidgetBackground::SystemGlass, "92%", "设备电量充足", vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("system_pulse", "系统监控", System, SfSymbol::Cpu, WidgetBackground::SystemGlass, "18%", "CPU · 内存 42%", vec![WidgetSize::Small, WidgetSize::Medium, WidgetSize::AccRect]),
        ("focus_pomodoro", "专注番茄钟", Productivity, SfSymbol::Timer, WidgetBackground::SystemGlass, "25:00", "准备开始专注", vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("notes_quick", "快捷便签", Utilities, SfSymbol::NoteText, WidgetBackground::SystemGlass, "3 条", "今日设计待办", vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("desk_hub", "桌面媒体", Media, SfSymbol::MusicNote, WidgetBackground::Gradient { from_rgb: [58, 24, 68], to_rgb: [22, 16, 36], angle_deg: 148.0 }, "播放中", "Ambient Piano", vec![WidgetSize::Medium, WidgetSize::AccRect]),
        ("stocks_crypto", "行情自选", Finance, SfSymbol::ChartLineUp, WidgetBackground::SystemGlass, "+2.4%", "AAPL · 234.50", vec![WidgetSize::Small, WidgetSize::AccRect]),
        ("photos_memories", "精选影集", Photos, SfSymbol::Photo, WidgetBackground::PhotoPalette { theme_id: "alpine".into(), scrim_alpha: 0.4 }, "山川", "精选回忆", vec![WidgetSize::Small]),
    ];
    let mut templates = Vec::new();
    let mut trees = BTreeMap::new();
    for (id, name, category, sym, bg, val, sub, sizes) in specs {
        for &sz in &sizes {
            let tree_bg = if sz.is_accessory() && id == "weather_air" {
                WidgetBackground::SystemGlass
            } else {
                bg.clone()
            };
            trees.insert((id.into(), sz), make_tree(id, sz, tree_bg, sym, name, val, sub));
        }
        templates.push(WidgetGalleryTemplate {
            widget_id: id.into(),
            display_name: name.into(),
            description: String::new(),
            category,
            default_size: sizes[0],
            supported_sizes: sizes,
            builtin: true,
        });
    }
    let draft = Draft {
        desktop: vec![
            Item { existing: None, widget: "clock_calendar".into(), size: WidgetSize::Small, name: "时钟与日程".into() },
            Item { existing: None, widget: "weather_air".into(), size: WidgetSize::Small, name: "天气与空气".into() },
            Item { existing: None, widget: "notes_quick".into(), size: WidgetSize::Small, name: "快捷便签".into() },
            Item { existing: None, widget: "desk_hub".into(), size: WidgetSize::Medium, name: "桌面媒体".into() },
        ],
        accessories: vec![
            Item { existing: None, widget: "clock_calendar".into(), size: WidgetSize::AccRect, name: "时钟与日程".into() },
            Item { existing: None, widget: "weather_air".into(), size: WidgetSize::AccRect, name: "天气与空气".into() },
            Item { existing: None, widget: "batteries_devices".into(), size: WidgetSize::AccRect, name: "电池与设备".into() },
            Item { existing: None, widget: "notes_quick".into(), size: WidgetSize::AccRect, name: "快捷便签".into() },
        ],
        desktop_style: style,
        nc_style: style,
    };
    Gallery {
        locale: UiLocale::ZhCn,
        dark,
        reduced,
        templates,
        trees,
        draft,
        notices: vec![
            ("日历".into(), "下午 14:30 产品设计评审".into()),
            ("邮件".into(), "新版本小组件库已更新".into()),
        ],
        notifications: nc,
        ..Default::default()
    }
}

#[test]
fn widget_gallery_visual_snapshots() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping widget_gallery snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = gallery_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);
    let cases = [
        ("widget_gallery_dark_liquid.png", true, false, false, WidgetCardStyle::LiquidGlass),
        ("widget_gallery_dark_original.png", true, false, false, WidgetCardStyle::OriginalCard),
        ("widget_gallery_light_liquid.png", false, false, false, WidgetCardStyle::LiquidGlass),
        ("widget_gallery_light_original.png", false, false, false, WidgetCardStyle::OriginalCard),
        ("widget_gallery_rt_dark.png", true, true, false, WidgetCardStyle::LiquidGlass),
        ("widget_gallery_nc_dark_liquid.png", true, false, true, WidgetCardStyle::LiquidGlass),
        ("widget_gallery_nc_dark_original.png", true, false, true, WidgetCardStyle::OriginalCard),
    ];
    for (filename, dark, reduced, nc, style) in cases {
        let state = demo_gallery(dark, reduced, nc, style);
        let mut rt = Runtime::new(state, gallery_window::view, size, Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        let pixels = target.read(&gpu.device);
        write_png(&dir.join(filename), w, h, &pixels);
    }
}

#[test]
fn widget_workshop_visual_snapshots() {
    use shell_ui::popover::gallery_workshop::{
        CustomWidgetStatusView, WorkshopCatalogItemView, WorkshopPendingReview, WorkshopState,
    };

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping widget_workshop snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = gallery_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);

    let cases = [
        ("widget_workshop_light.png", false, false),
        ("widget_workshop_dark.png", true, false),
        ("widget_workshop_rt_dark.png", true, true),
    ];
    for (filename, dark, reduced) in cases {
        let mut state = demo_gallery(dark, reduced, false, WidgetCardStyle::LiquidGlass);
        state.workshop = WorkshopState {
            active: true,
            dev_mode: true,
            custom_widgets: vec![CustomWidgetStatusView {
                widget_id: "diy_habit_counter".into(),
                display_name: "习惯打卡计数器".into(),
                description: "点击 +1 / 重置，数据本地 KV 持久化".into(),
                sizes: vec![WidgetSize::Small, WidgetSize::Medium],
                permissions: vec!["storage.kv".into()],
                compile_error: None,
            }],
            catalog: vec![
                WorkshopCatalogItemView {
                    id: "workshop_year_progress".into(),
                    name: "年度进度与倒计时".into(),
                    description: "液态玻璃渐变卡片与环形进度仪表".into(),
                    author: "NanoDock Community".into(),
                    version: "1.0.0".into(),
                    permissions: vec!["time".into()],
                    allow_domains: Vec::new(),
                    sizes: vec![WidgetSize::Small, WidgetSize::Medium],
                    installed: false,
                    script_url: String::new(),
                },
                WorkshopCatalogItemView {
                    id: "workshop_github_pulse".into(),
                    name: "GitHub 仓库星标看板".into(),
                    description: "通过白名单 HTTPS 拉取仓库 Star 与 Fork".into(),
                    author: "NanoDock Community".into(),
                    version: "1.0.0".into(),
                    permissions: vec!["net.http".into(), "deep_link".into()],
                    allow_domains: vec!["api.github.com".into()],
                    sizes: vec![WidgetSize::Small, WidgetSize::Medium],
                    installed: false,
                    script_url: String::new(),
                },
            ],
            pending_review: Some(WorkshopPendingReview {
                widget_id: "workshop_github_pulse".into(),
                display_name: "GitHub 仓库星标看板".into(),
                author: "NanoDock Community".into(),
                description: "通过白名单 HTTPS 拉取公开仓库 Star 与 Fork 数据".into(),
                permissions: vec!["net.http".into(), "deep_link".into()],
                allow_domains: vec!["api.github.com".into()],
                source_ref: "workshop_github_pulse".into(),
                is_url: false,
            }),
            notice: Some("已同步社区创意工坊与本地自定义脚本".into()),
            ..Default::default()
        };
        let mut rt = Runtime::new(state, gallery_window::view, size, Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        let pixels = target.read(&gpu.device);
        write_png(&dir.join(filename), w, h, &pixels);
    }
}

#[test]
fn snapshot_settings_about_updater_modes() {
    use shell_ui::settings_window::{self, Control, Label, SettingsState};

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping settings_about_updater snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = settings_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);

    let variants = [
        ("settings_about_updater_light.png", false, false),
        ("settings_about_updater_dark.png", true, false),
        ("settings_about_updater_rt.png", true, true),
    ];

    for (filename, dark, reduced) in variants {
        let mut state = SettingsState {
            page: 7,
            ..Default::default()
        };
        state.data.locale = UiLocale::ZhCn;
        state.data.dark = dark;
        state.data.reduce_transparency = reduced;
        state.data.pages[7] = vec![
            (Label::Version, Control::Detail("0.1.6".into())),
            (Label::Repo, Control::Link("github.com/DimoADE/NanoDock".into())),
            (Label::License, Control::Link("GPL-3.0".into())),
            (Label::Changelog, Control::Command),
            (Label::Contact, Control::Link("xiexing1001@gmail.com".into())),
            (Label::UpdateSection, Control::Section),
            (Label::AutoCheckUpdates, Control::Switch(true)),
            (
                Label::UpdateStatus,
                Control::Detail("发现新版本 v0.1.7（当前 v0.1.6）".into()),
            ),
            (Label::CheckForUpdates, Control::Command),
            (Label::DownloadAndInstallUpdate, Control::Command),
            (Label::SkipThisVersion, Control::Command),
            (Label::OpenReleasePage, Control::Command),
        ];

        let mut rt = Runtime::new(state, settings_window::view, size, Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        let pixels = target.read(&gpu.device);
        write_png(&dir.join(filename), w, h, &pixels);
    }
}

#[test]
fn snapshot_settings_shot_record_border_modes() {
    use shell_ui::settings_window::{self, Control, Label, SettingsState};

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping settings_shot_record_border snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = settings_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);

    let variants = [
        ("settings_shot_record_border_light.png", false, false),
        ("settings_shot_record_border_dark.png", true, false),
        ("settings_shot_record_border_rt.png", true, true),
    ];

    for (filename, dark, reduced) in variants {
        let mut state = SettingsState {
            page: 21,
            ..Default::default()
        };
        state.data.locale = UiLocale::ZhCn;
        state.data.dark = dark;
        state.data.reduce_transparency = reduced;
        state.data.pages[21] = vec![
            (Label::ShotRecordSection, Control::Section),
            (
                Label::ShotRecordFormat,
                Control::Choice(0, vec!["MP4 (H.264)", "GIF"]),
            ),
            (Label::ShotRecordFps, Control::Stops(30, vec![15, 24, 30, 60])),
            (Label::ShotRecordDelay, Control::Stops(3, vec![0, 3, 5, 10])),
            (
                Label::ShotRecordAudio,
                Control::Choice(0, vec!["无音频", "系统音频", "麦克风", "系统+麦克风"]),
            ),
            (Label::ShotRecordShowCursor, Control::Switch(true)),
            (Label::ShotRecordShowHud, Control::Switch(true)),
            (Label::ShotRecordShowSelectionBorder, Control::Switch(true)),
            (
                Label::ShotRecordSaveDirectory,
                Control::Detail(r"D:\Videos\NanoShot".into()),
            ),
            (Label::ShotChooseRecordSaveDirectory, Control::Command),
            (Label::ShotIntegrationSection, Control::Section),
            (Label::ShotShowCompletionToast, Control::Switch(true)),
        ];

        let mut rt = Runtime::new(state, settings_window::view, size, Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        let pixels = target.read(&gpu.device);
        write_png(&dir.join(filename), w, h, &pixels);
    }
}

#[test]
fn snapshot_stitch_toolbar_and_archive_7z_modes() {
    use shell_ui::archive::{
        ArchiveFormatPreset, CompressWizardWindowState, WizardSourceItem,
        compress_wizard_window_view,
    };
    use shell_ui::shot::{
        STITCH_TOOLBAR_WIN_H_DIP, STITCH_TOOLBAR_WIN_W_DIP, ShotStitchToolbarState,
        shot_stitch_toolbar_view,
    };

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping stitch/archive snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    for (tag, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", true, true),
    ] {
        let (sw, sh) = (
            STITCH_TOOLBAR_WIN_W_DIP as u32,
            STITCH_TOOLBAR_WIN_H_DIP as u32,
        );
        let st = ShotStitchToolbarState {
            theme_dark: dark,
            reduce_transparency: reduced,
            locale: UiLocale::ZhCn,
            tooltip_below: true,
            hovered_button: Some(3),
            ..ShotStitchToolbarState::default()
        };
        let mut rt = Runtime::new(
            st,
            |s, _| shot_stitch_toolbar_view(s),
            (STITCH_TOOLBAR_WIN_W_DIP, STITCH_TOOLBAR_WIN_H_DIP),
            Env::new(dark, 1.0),
        );
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, sw, sh);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("stitch_toolbar_{tag}.png")),
            sw,
            sh,
            &target.read(&gpu.device),
        );

        let wiz_size = (460.0f32, 420.0f32);
        let mut wiz = CompressWizardWindowState {
            dark,
            reduce_transparency: reduced,
            locale: UiLocale::ZhCn,
            window_active: true,
            ..CompressWizardWindowState::default()
        };
        wiz.wizard.format = ArchiveFormatPreset::SevenZ;
        wiz.wizard.output_name = rune::TextEdit::new("Release_v0.2.7");
        wiz.wizard.output_dir = r"D:\Exports".to_owned();
        wiz.wizard.source_paths = vec![r"D:\Work\NanoDock".to_owned()];
        wiz.wizard.source_total_bytes = 24 * 1024 * 1024;
        wiz.wizard.preview_items = vec![WizardSourceItem {
            path: r"D:\Work\NanoDock".to_owned(),
            name: "NanoDock".to_owned(),
            is_dir: true,
            size_bytes: 24 * 1024 * 1024,
        }];
        let mut wrt = Runtime::new(wiz, compress_wizard_window_view, wiz_size, Env::new(dark, 1.0));
        wrt.set_transparent(true);
        wrt.frame(0.0);
        let wtarget = Offscreen::new(&gpu.device, wiz_size.0 as u32, wiz_size.1 as u32);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &wtarget,
            &mut wrt,
        );
        write_png(
            &dir.join(format!("archive_wizard_7z_{tag}.png")),
            wiz_size.0 as u32,
            wiz_size.1 as u32,
            &wtarget.read(&gpu.device),
        );
    }
}

#[test]
fn snapshot_gallery_island_ai_quota_modes() {
    use shell_ui::popover::gallery_island::AiProviderConnectMode;
    use shell_ui::popover::gallery_island_catalog::IslandCatalogCategory;

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping gallery_island_ai_quota snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = gallery_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);

    let variants = [
        ("gallery_ai_quota_sub_light.png", false, false, AiProviderConnectMode::LocalSubscription),
        ("gallery_ai_quota_sub_dark.png", true, false, AiProviderConnectMode::LocalSubscription),
        ("gallery_ai_quota_sub_rt.png", true, true, AiProviderConnectMode::LocalSubscription),
        ("gallery_ai_quota_official_dark.png", true, false, AiProviderConnectMode::OfficialApiKey),
        ("gallery_ai_quota_relay_dark.png", true, false, AiProviderConnectMode::CustomRelay),
    ];

    for (filename, dark, reduced, mode) in variants {
        let mut g = Gallery {
            locale: UiLocale::ZhCn,
            dark,
            reduced,
            ..Default::default()
        };
        g.select_island_category(Some(IslandCatalogCategory::AiQuota));
        g.island_studio.ai_draft.apply_connect_mode(mode);

        let mut rt = Runtime::new(g, gallery_window::view, size, Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(&dir.join(filename), w, h, &target.read(&gpu.device));
    }
}

#[test]
fn snapshot_mail_guide_and_im_messages_modes() {
    use shell_island_core::{ImAppKind, ImUnreadEntry, MailProviderKind};
    use shell_ui::island::{
        ISLAND_PAGE_MESSAGES, NanoIslandState, render_island_full_card,
    };
    use shell_ui::popover::gallery_island_catalog::IslandCatalogCategory;

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping mail/im snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = gallery_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);

    // 1. Mail onboarding form with quick-jump authorization button across Light / Dark / RT.
    for (tag, dark, reduced, provider) in [
        ("light", false, false, MailProviderKind::Qq),
        ("dark", true, false, MailProviderKind::Gmail),
        ("rt", true, true, MailProviderKind::Qq),
    ] {
        let mut g = Gallery {
            locale: UiLocale::ZhCn,
            dark,
            reduced,
            ..Default::default()
        };
        g.select_island_category(Some(IslandCatalogCategory::Mail));
        g.island_studio.mail_draft.apply_provider_preset(provider);

        let mut rt = Runtime::new(g, gallery_window::view, size, Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, w, h);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("gallery_mail_guide_{tag}.png")),
            w,
            h,
            &target.read(&gpu.device),
        );
    }

    // 2. IM Messages island card (multi-instance WeChat + QQ preview) across Light / Dark / RT.
    const CARD_W: f32 = 460.0;
    const CARD_H: f32 = 268.0;
    let (cw, ch) = (CARD_W as u32, CARD_H as u32);
    for (tag, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", true, true),
    ] {
        let mut island = NanoIslandState::default();
        island.locale = UiLocale::ZhCn;
        island.dark_mode = dark;
        island.config.color_scheme = if dark {
            shell_ui::island::IslandColorScheme::Dark
        } else {
            shell_ui::island::IslandColorScheme::Light
        };
        island.reduce_transparency = reduced;
        island.hub.devices.im_unreads = vec![
            ImUnreadEntry {
                id: "wechat:1001".into(),
                app: ImAppKind::WeChat,
                account_label: "微信 #1".into(),
                unread_count: 4,
                preview_text: None,
                target_hwnd: 1001,
            },
            ImUnreadEntry {
                id: "wechat:1002".into(),
                app: ImAppKind::WeChat,
                account_label: "微信 #2".into(),
                unread_count: 1,
                preview_text: None,
                target_hwnd: 1002,
            },
            ImUnreadEntry {
                id: "qq:2001".into(),
                app: ImAppKind::Qq,
                account_label: "QQ".into(),
                unread_count: 2,
                preview_text: Some("产品群：新版本已发布，请验收".into()),
                target_hwnd: 2001,
            },
        ];
        let mut rt = Runtime::new(
            island,
            |s, _cx| render_island_full_card(s, ISLAND_PAGE_MESSAGES, CARD_W),
            (CARD_W, CARD_H),
            Env::new(dark, 1.0),
        );
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, cw, ch);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(
            &dir.join(format!("island_im_messages_{tag}.png")),
            cw,
            ch,
            &target.read(&gpu.device),
        );
    }
}

#[test]
fn snapshot_media_island_single_and_split_modes() {
    use shell_ui::island::{
        ISLAND_PAGE_MEDIA, IslandColorScheme, IslandMediaActivity, NanoIslandState,
        render_island_full_card,
    };

    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping media snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("shell-ui-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    const CARD_W: f32 = 460.0;
    const CARD_H: f32 = 268.0;
    let (cw, ch) = (CARD_W as u32, CARD_H as u32);

    let variants = [
        ("island_media_single_dark.png", true, false, false),
        ("island_media_single_light.png", false, false, false),
        ("island_media_single_rt.png", true, true, false),
        ("island_media_split_dark.png", true, false, true),
    ];

    for (filename, dark, reduced, split) in variants {
        let mut island = NanoIslandState::default();
        island.locale = UiLocale::ZhCn;
        island.dark_mode = dark;
        island.config.color_scheme = if dark {
            IslandColorScheme::Dark
        } else {
            IslandColorScheme::Light
        };
        island.reduce_transparency = reduced;
        island.show_lyrics_panel = split;
        island.hub.clock_text = "16:50".into();
        island.media = Some(IslandMediaActivity {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            source_label: "网易云音乐".into(),
            playing: true,
            progress_01: 0.42,
            elapsed_secs: 112,
            duration_secs: 269,
            lyric_prev_line: "故事的小黄花".into(),
            lyric_line: "从出生那年就飘着".into(),
            lyric_next_line: "童年的荡秋千 随记忆一直晃到现在".into(),
            ..IslandMediaActivity::default()
        });

        let mut rt = Runtime::new(
            island,
            |s, _cx| render_island_full_card(s, ISLAND_PAGE_MEDIA, CARD_W),
            (CARD_W, CARD_H),
            Env::new(dark, 1.0),
        );
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, cw, ch);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &target,
            &mut rt,
        );
        write_png(&dir.join(filename), cw, ch, &target.read(&gpu.device));
    }
}

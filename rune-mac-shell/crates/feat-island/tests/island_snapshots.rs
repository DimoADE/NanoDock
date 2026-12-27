//! Offscreen GPU visual snapshot tests for NanoIsland cards and the NanoIsland Gallery workbench.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use feat_island::register_gallery_island_ui;
use feat_island::ui::gallery::{apply_ai_connect_mode, apply_mail_provider_preset};
use feat_island::ui::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES,
    IslandAlign, IslandColorScheme, IslandDockMode, IslandMediaActivity, IslandPhase,
    IslandPluginCard, IslandShapeStyle, NanoIslandConfig, NanoIslandState, nano_island_view,
    render_island_full_card,
};
use nano_i18n::UiLocale;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};
use shell_island_core::{
    ImAppKind, ImUnreadEntry, IslandAlertBanner, IslandAlertKind, MailProviderKind,
};
use shell_ui::popover::gallery_island::AiProviderConnectMode;
use shell_ui::popover::gallery_island_catalog::IslandCatalogCategory;
use shell_ui::popover::gallery_window::{self, Gallery};

fn snapshot_output_dir(subdir: &str) -> PathBuf {
    std::env::var("SHELL_UI_SNAPSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("windowsex-test-artifacts").join(subdir))
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create snapshot output dir");
    }
    let file = File::create(path).expect("create png file");
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().expect("write png header");
    png_writer.write_image_data(rgba).expect("write png pixels");
}

#[test]
fn snapshot_gallery_island_ai_quota_modes() {
    register_gallery_island_ui();
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping gallery_island_ai_quota snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-island-snapshots");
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
        apply_ai_connect_mode(&mut g.island_studio.ai_draft, mode);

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
    register_gallery_island_ui();
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping mail/im snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-island-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let size = gallery_window::SIZE;
    let (w, h) = (size.0 as u32, size.1 as u32);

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
        apply_mail_provider_preset(&mut g.island_studio.mail_draft, provider);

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
            IslandColorScheme::Dark
        } else {
            IslandColorScheme::Light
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
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping media snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-island-snapshots");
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

#[test]
fn snapshot_im_empty_health_toast_and_bottom_corner_modes() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping im-empty / health-toast / bottom-corner snapshots: no headless GPU");
        return;
    };
    let dir = snapshot_output_dir("feat-island-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    let health_alert = IslandAlertBanner {
        id: "health-water-1766414280".into(),
        kind: IslandAlertKind::HealthReminder,
        title: "饮水提醒".into(),
        body: "今日 1000/2000 ml · 补充一杯吧".into(),
        action_label: Some("喝水 +250ml".into()),
        action_payload: Some("health:water:250".into()),
        ttl_secs: 25,
    };

    for (tag, dark, reduced) in [("light", false, false), ("dark", true, false), ("rt", true, true)] {
        let color_scheme = if dark {
            IslandColorScheme::Dark
        } else {
            IslandColorScheme::Light
        };

        // 1. Empty IM Messages page (no manual setup CTA)
        let mut im_empty = NanoIslandState::default();
        im_empty.locale = UiLocale::ZhCn;
        im_empty.dark_mode = dark;
        im_empty.config.color_scheme = color_scheme;
        im_empty.reduce_transparency = reduced;
        let (cw, ch) = (460u32, 268u32);
        let mut rt = Runtime::new(
            im_empty,
            |s, _cx| render_island_full_card(s, ISLAND_PAGE_MESSAGES, 460.0),
            (460.0, 268.0),
            Env::new(dark, 1.0),
        );
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, cw, ch);
        macos_optical::render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
        write_png(&dir.join(format!("island_im_empty_{tag}.png")), cw, ch, &target.read(&gpu.device));

        // 2. Top compact island with floating HealthReminder toast below
        let mut top = NanoIslandState::new(NanoIslandConfig {
            color_scheme,
            shape_style: IslandShapeStyle::EdgeNotch,
            dock_mode: IslandDockMode::TopMenubarFusion,
            ..Default::default()
        });
        top.locale = UiLocale::ZhCn;
        top.dark_mode = dark;
        top.reduce_transparency = reduced;
        top.reduce_motion = true;
        top.actually_flush = true;
        top.hub.clock_text = "22:45".into();
        top.hub.active_alert = Some(health_alert.clone());
        top.canvas_size_dip = (420.0, 140.0);
        top.sync_compact_width_target(true);
        let mut rt = Runtime::new(top, |s, _cx| nano_island_view(s), (420.0, 140.0), Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, 420, 140);
        macos_optical::render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
        write_png(&dir.join(format!("island_health_toast_top_{tag}.png")), 420, 140, &target.read(&gpu.device));

        // 3. Bottom-Left flush EdgeNotch island with floating HealthReminder toast above
        let mut bot = NanoIslandState::new(NanoIslandConfig {
            color_scheme,
            shape_style: IslandShapeStyle::EdgeNotch,
            dock_mode: IslandDockMode::BottomEdge,
            horizontal_align: IslandAlign::Left,
            ..Default::default()
        });
        bot.locale = UiLocale::ZhCn;
        bot.dark_mode = dark;
        bot.reduce_transparency = reduced;
        bot.reduce_motion = true;
        bot.actually_flush = true;
        bot.phase = IslandPhase::Compact;
        bot.hub.clock_text = "22:45".into();
        bot.hub.active_alert = Some(health_alert.clone());
        bot.canvas_size_dip = (420.0, 140.0);
        bot.sync_compact_width_target(true);
        let mut rt = Runtime::new(bot, |s, _cx| nano_island_view(s), (420.0, 140.0), Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, 420, 140);
        macos_optical::render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
        write_png(&dir.join(format!("island_bottom_left_health_toast_{tag}.png")), 420, 140, &target.read(&gpu.device));
    }
}

#[test]
fn snapshot_weather_notch_ears_and_liquid_bridge_modes() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping weather notch/bridge snapshots: no headless GPU");
        return;
    };
    let dir = snapshot_output_dir("feat-island-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);

    let txt = |key: &str, value: &str| {
        shell_widget_ir::KeyedWidgetNode::new(
            key,
            shell_widget_ir::WidgetNode::Text {
                value: value.into(),
                font: shell_widget_ir::FontRole::Body,
                size_dip: 12.0,
                bold: false,
                tabular_nums: false,
                max_lines: 1,
                role: shell_widget_ir::SemanticRole::Primary,
            },
        )
    };
    let weather_tree = shell_widget_ir::WidgetTree {
        manifest_id: "weather_air".into(),
        size: shell_widget_ir::WidgetSize::IslandExpanded,
        background: shell_widget_ir::WidgetBackground::default(),
        root: shell_widget_ir::KeyedWidgetNode::new(
            "nw_root",
            shell_widget_ir::WidgetNode::Column {
                gap_dip: 0.0,
                padding_dip: 0.0,
                align: shell_widget_ir::CrossAlign::Stretch,
                children: vec![
                    shell_widget_ir::KeyedWidgetNode::new(
                        "nw_hero_clear_0",
                        shell_widget_ir::WidgetNode::Icon {
                            symbol: shell_widget_ir::SfSymbol::Sparkles,
                            size_dip: 24.0,
                            role: shell_widget_ir::SemanticRole::Primary,
                        },
                    ),
                    txt("nw_city", "成都"),
                    txt("nw_temp", "2°"),
                    txt("nw_cond", "晴夜"),
                    txt("nw_feels", "体感 -1°"),
                    txt("nw_lo_k", "最低"),
                    txt("nw_hi_k", "最高"),
                    txt("nw_lo_v", "-1°"),
                    txt("nw_hi_v", "11°"),
                    txt("nw_h_r0", "当地时间"),
                    txt("nw_h_r1", "天气"),
                    txt("nw_h_r2", "气温"),
                    txt("nw_h_r3", "降水概率"),
                    txt("nw_h_r4", "雨量 mm"),
                    txt("nw_ht0", "01:00"),
                    txt("nw_hv0", "2°"),
                    txt("nw_hp0", "0%"),
                    txt("nw_hm0", "0.0"),
                    txt("nw_ht1", "02:00"),
                    txt("nw_hv1", "1°"),
                    txt("nw_hp1", "0%"),
                    txt("nw_hm1", "0.0"),
                    txt("nw_ht2", "03:00"),
                    txt("nw_hv2", "1°"),
                    txt("nw_hp2", "0%"),
                    txt("nw_hm2", "0.0"),
                ],
            },
        ),
        next_refresh_secs: 900,
        smart_relevance_score: 0.5,
        skeleton_loading: false,
    };

    for (tag, dark, reduced) in [("light", false, false), ("dark", true, false), ("rt", true, true)] {
        let color_scheme = if dark {
            IslandColorScheme::Dark
        } else {
            IslandColorScheme::Light
        };
        let mut s = NanoIslandState::new(NanoIslandConfig {
            color_scheme,
            shape_style: IslandShapeStyle::EdgeNotch,
            dock_mode: IslandDockMode::TopMenubarFusion,
            enable_liquid_bridge: true,
            ..Default::default()
        });
        s.locale = UiLocale::ZhCn;
        s.dark_mode = dark;
        s.reduce_transparency = reduced;
        s.actually_flush = true;
        s.hub.clock_text = "00:42".into();
        s.mounted_cards.push(IslandPluginCard {
            widget_id: "weather_air".into(),
            title: "天气".into(),
            summary: "成都 2°".into(),
            tree_compact: None,
            tree_expanded: Some(weather_tree.clone()),
            tree_vertical: None,
            tree_detached: None,
            accent_rgb: [56, 189, 248],
        });

        // 1. Expanded EdgeNotch Weather Island (cat-ears unified with sky)
        let mut exp = s.clone();
        exp.reduce_motion = true;
        exp.canvas_size_dip = (520.0, 300.0);
        exp.open_page_and_expand("weather_air");
        let mut rt = Runtime::new(exp, |st, _| nano_island_view(st), (520.0, 300.0), Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, 520, 300);
        macos_optical::render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
        write_png(&dir.join(format!("weather_notch_ears_{tag}.png")), 520, 300, &target.read(&gpu.device));

        // 2. Weather Island inside Liquid Bridge (sky backdrop preserved!)
        let mut br = s;
        br.canvas_size_dip = (540.0, 380.0);
        br.sync_compact_width_target(true);
        let main_rect = [160.0, 0.0, 220.0, 36.0];
        let det_rect = [40.0, 68.0, ISLAND_DETACHED_W_DIP, ISLAND_DETACHED_H_DIP];
        br.begin_detach_drag_anchored("weather_air".into(), det_rect, Some(main_rect));
        br.update_bridge_proximity(det_rect, 32.0);
        let mut rt = Runtime::new(br, |st, _| nano_island_view(st), (540.0, 380.0), Env::new(dark, 1.0));
        rt.set_transparent(true);
        rt.frame(0.0);
        let target = Offscreen::new(&gpu.device, 540, 380);
        macos_optical::render_runtime_to_offscreen(&mut renderer, &gpu.device, &gpu.queue, &target, &mut rt);
        write_png(&dir.join(format!("weather_liquid_bridge_{tag}.png")), 540, 380, &target.read(&gpu.device));
    }
}

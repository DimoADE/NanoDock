//! Offscreen GPU visual snapshot tests for NanoIsland cards and the NanoIsland Gallery workbench.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use feat_island::register_gallery_island_ui;
use feat_island::ui::gallery::{apply_ai_connect_mode, apply_mail_provider_preset};
use feat_island::ui::{
    ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, IslandColorScheme, IslandMediaActivity,
    NanoIslandState, render_island_full_card,
};
use nano_i18n::UiLocale;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};
use shell_island_core::{ImAppKind, ImUnreadEntry, MailProviderKind};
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

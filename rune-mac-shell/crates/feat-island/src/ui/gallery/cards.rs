//! Left-hand 1:1 configuration workbench for all 14 real NanoIsland v3 pages inside
//! `gallery_window`: root overview/ordering list + per-island dedicated settings panels
//! built with unified `macos_kit` grouped forms, switches, and segmented controls.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{
    MacTheme,
    containers::{FORM_HORIZONTAL_INSET_DIP, MacFormRow, MacGroupedForm},
    controls::{ButtonRole, MacButton, MacIconButton, MacSwitch},
    icons::MacIcon,
    tokens::{
        sizes::ControlSize,
        typography::{FONT_WEIGHT_MEDIUM, MacTextRole, MacTypography},
    },
};
use nano_i18n::loc3 as loc;
use rune::{El, Icon, ScrollFade, ScrollSpec, TextStyle, Tx, col, icon, row, text};
use shell_ui::popover::gallery_island::GalleryIslandAction;
use shell_ui::popover::gallery_window::Gallery;

use super::{
    catalog::{
        IslandCatalogCategory, active_enabled_pages, is_builtin_page_enabled, move_builtin_page,
        normalized_builtin_page_order, toggle_builtin_page,
    },
    forms::{
        PresetGridSpec, SegmentedRowSpec, catalog_accent_color, config_info_card,
        mac_preset_grid_row, mac_segmented_row, mac_switch_row, render_calendar_config_sections,
        render_mail_config_sections,
    },
    forms_ai::render_ai_quota_config_sections,
    preview::render_right_preview_pane,
};

fn order_icon_btn(
    key: String,
    glyph: &'static Icon,
    label: &'static str,
    enabled: bool,
    theme: &MacTheme,
    on_press: impl Fn(&mut Gallery) + 'static,
) -> El {
    MacIconButton::new(glyph)
        .key(key)
        .role(ButtonRole::Borderless)
        .size(ControlSize::Small)
        .label(label)
        .help(label)
        .disabled(!enabled)
        .on_press_tx(move |g: &mut Gallery, tx: &mut Tx| {
            on_press(g);
            tx.wake_after(Duration::ZERO);
        })
        .build(theme)
}

fn render_overview_island_row(
    s: &Gallery,
    cat: IslandCatalogCategory,
    index: usize,
    total: usize,
    theme: &MacTheme,
) -> El {
    let pal = theme.palette();
    let page_id = cat.page_id();
    let slug = cat.key_slug();
    let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
    let locale = s.locale;
    let title_style = TextStyle { weight: FONT_WEIGHT_MEDIUM, ..MacTypography::style(MacTextRole::Body, false) };
    let sub_style = TextStyle { weight: FONT_WEIGHT_MEDIUM, ..MacTypography::style(MacTextRole::Subheadline, false) };

    let open_btn = row()
        .key(format!("island-overview-open-{slug}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(9.0)
        .center_y()
        .py(4.0)
        .px(4.0)
        .radius(8.0)
        .role("button")
        .label(cat.label(locale))
        .hover(pal.fill_quaternary)
        .hit()
        .on_press(move |g: &mut Gallery, tx: &mut Tx| {
            g.select_island_category(Some(cat));
            tx.wake_after(Duration::ZERO);
        })
        .child(text(format!("{:02}", index + 1)).font(TextStyle::new(10.5, 560.0).features("'tnum' 1")).color(pal.label_tertiary))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.5)
                .child(text(cat.label(locale)).font(title_style).color(if enabled { pal.label_primary } else { pal.label_secondary }).truncate())
                .child(text(cat.description(locale)).font(sub_style).color(pal.label_secondary).truncate()),
        )
        .child(icon(&MacIcon::CHEVRON_RIGHT, 10.0).color(pal.label_tertiary));

    let toggle_switch = MacSwitch::new(enabled)
        .key(format!("island-overview-toggle-{slug}"))
        .label(cat.label(locale))
        .hide_label()
        .on_toggle_tx(move |g: &mut Gallery, tx: &mut Tx| {
            toggle_builtin_page(&mut g.island_studio.settings, page_id);
            g.island_studio.mark_draft_changed();
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);

    let trailing = row()
        .gap(4.0)
        .center_y()
        .child(order_icon_btn(
            format!("island-overview-up-{slug}"),
            &MacIcon::CHEVRON_UP,
            loc(locale, "上移轮播顺序", "上移輪播順序", "Move up"),
            index > 0,
            theme,
            move |g| { if move_builtin_page(&mut g.island_studio.settings, page_id, -1) { g.island_studio.mark_draft_changed(); } },
        ))
        .child(order_icon_btn(
            format!("island-overview-down-{slug}"),
            &MacIcon::CHEVRON_DOWN,
            loc(locale, "下移轮播顺序", "下移輪播順序", "Move down"),
            index + 1 < total,
            theme,
            move |g| { if move_builtin_page(&mut g.island_studio.settings, page_id, 1) { g.island_studio.mark_draft_changed(); } },
        ))
        .child(toggle_switch);

    row()
        .key(format!("island-overview-row-{slug}"))
        .w_full()
        .min_h(44.0)
        .px(FORM_HORIZONTAL_INSET_DIP)
        .py(3.0)
        .gap(8.0)
        .center_y()
        .child(open_btn)
        .child(trailing)
}

fn render_overview_left_pane(s: &Gallery, lib_w: f32, body_h: f32, theme: &MacTheme) -> El {
    let pal = theme.palette();
    let locale = s.locale;
    let order = normalized_builtin_page_order(&s.island_studio.settings);
    let enabled_count = active_enabled_pages(&s.island_studio.settings).len();

    let header = row()
        .key("island-overview-header")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon(&MacIcon::ISLAND_PILL, 15.0).color(theme.accent_color()))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.5)
                .child(text(loc(locale, "全部 14 岛概览与排序", "全部 14 島概覽與排序", "All 14 NanoIslands")).font(TextStyle::new(14.0, 650.0)).color(pal.label_primary))
                .child(
                    text(if locale.is_chinese() {
                        format!("已启用 {enabled_count}/14 个真实岛 · 点击任意一项进入专属配置")
                    } else {
                        format!("{enabled_count}/14 islands active · Click any island to configure")
                    })
                    .font(TextStyle::new(11.0, 460.0))
                    .color(pal.label_secondary)
                    .truncate(),
                ),
        );

    let mut form = MacGroupedForm::new().key("island-overview-list-form");
    let total = order.len();
    for (idx, page_id) in order.iter().enumerate() {
        if let Some(cat) = IslandCatalogCategory::from_page_id(page_id) {
            form = form.custom_row(render_overview_island_row(s, cat, idx, total, theme));
        }
    }

    let scroll = col()
        .key("island-overview-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(col().w_full().pb(14.0).child(form.build(theme)));

    let footer = row()
        .key("island-overview-footer")
        .w_full()
        .gap(8.0)
        .pb(12.0)
        .child(
            col().grow(1.0).shrink().min_w(0.0).child(
                MacButton::new(loc(locale, "打开灵动岛设置…", "開啟靈動島設定…", "Island Settings…"))
                    .key("island-overview-open-settings")
                    .icon(&MacIcon::SLIDERS_HORIZONTAL)
                    .role(ButtonRole::Default)
                    .size(ControlSize::Medium)
                    .fill_width(true)
                    .on_press_tx(|g: &mut Gallery, tx: &mut Tx| {
                        g.island_studio
                            .emit_action(GalleryIslandAction::OpenIslandSettings);
                        tx.wake_after(Duration::ZERO);
                    })
                    .build(theme),
            ),
        )
        .child(
            col().grow(1.0).shrink().min_w(0.0).child(
                MacButton::new(loc(locale, "打开小组件工坊…", "開啟小工具工坊…", "Widget Workshop…"))
                    .key("island-overview-open-workshop")
                    .icon(&MacIcon::SPARKLES)
                    .role(ButtonRole::Default)
                    .size(ControlSize::Medium)
                    .fill_width(true)
                    .on_press_tx(|g: &mut Gallery, tx: &mut Tx| {
                        g.island_studio
                            .emit_action(GalleryIslandAction::OpenIslandWorkshop);
                        tx.wake_after(Duration::ZERO);
                    })
                    .build(theme),
            ),
        );

    col()
        .key("gallery-island-overview-pane")
        .w(lib_w)
        .h(body_h)
        .min_h(0.0)
        .px(16.0)
        .pt(12.0)
        .gap(10.0)
        .child(header)
        .child(scroll)
        .child(footer)
}

fn render_island_header_card(s: &Gallery, cat: IslandCatalogCategory, theme: &MacTheme) -> El {
    let page_id = cat.page_id();
    let slug = cat.key_slug();
    let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
    let locale = s.locale;
    let order = normalized_builtin_page_order(&s.island_studio.settings);
    let pos = order.iter().position(|p| p == page_id).unwrap_or(0);
    let total = order.len();

    let enable_switch = MacSwitch::new(enabled)
        .key(format!("island-config-enable-{slug}"))
        .label(cat.label(locale))
        .hide_label()
        .on_toggle_tx(move |g: &mut Gallery, tx: &mut Tx| {
            toggle_builtin_page(&mut g.island_studio.settings, page_id);
            g.island_studio.mark_draft_changed();
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);

    let order_controls = row()
        .gap(4.0)
        .center_y()
        .child(order_icon_btn(
            format!("island-config-order-up-{slug}"),
            &MacIcon::CHEVRON_UP,
            loc(locale, "轮播前移", "輪播前移", "Move earlier"),
            pos > 0,
            theme,
            move |g| { if move_builtin_page(&mut g.island_studio.settings, page_id, -1) { g.island_studio.mark_draft_changed(); } },
        ))
        .child(order_icon_btn(
            format!("island-config-order-down-{slug}"),
            &MacIcon::CHEVRON_DOWN,
            loc(locale, "轮播后移", "輪播後移", "Move later"),
            pos + 1 < total,
            theme,
            move |g| { if move_builtin_page(&mut g.island_studio.settings, page_id, 1) { g.island_studio.mark_draft_changed(); } },
        ));

    MacGroupedForm::new()
        .key(format!("island-config-header-{slug}"))
        .row(
            MacFormRow::new(cat.label(locale))
                .subtitle(cat.description(locale))
                .trailing(enable_switch),
        )
        .row(
            MacFormRow::new(loc(locale, "轮播顺序", "輪播順序", "Carousel Order"))
                .detail(if locale.is_chinese() { format!("第 {} / {total} 位", pos + 1) } else { format!("#{} / {total}", pos + 1) })
                .trailing(order_controls),
        )
        .build(theme)
}

fn render_media_offset_row(s: &Gallery, theme: &MacTheme) -> MacFormRow {
    let locale = s.locale;
    let offset_ms = s.island_studio.settings.media_lyric_offset_ms;
    let offset_text = if offset_ms > 0 { format!("+{offset_ms} ms") } else { format!("{offset_ms} ms") };
    let step_btn = |key: &'static str, lbl: &'static str, delta: Option<i32>| {
        MacButton::new(lbl)
            .key(key)
            .role(ButtonRole::Default)
            .size(ControlSize::Small)
            .on_press_tx(move |g: &mut Gallery, tx: &mut Tx| {
                let next = match delta {
                    Some(d) => (g.island_studio.settings.media_lyric_offset_ms + d).clamp(-5000, 5000),
                    None => 0,
                };
                g.island_studio.settings.media_lyric_offset_ms = next;
                g.island_studio.mark_draft_changed();
                tx.wake_after(Duration::ZERO);
            })
            .build(theme)
    };
    MacFormRow::new(loc(locale, "歌词时间偏移", "歌詞時間偏移", "Lyric Offset"))
        .key("island-media-offset-row")
        .subtitle(offset_text)
        .trailing(
            row().gap(4.0).center_y()
                .child(step_btn("island-media-offset-minus", "-0.5s", Some(-500)))
                .child(step_btn("island-media-offset-reset", loc(locale, "归零", "歸零", "Reset"), None))
                .child(step_btn("island-media-offset-plus", "+0.5s", Some(500))),
        )
}

fn render_media_lyrics_card(s: &Gallery, theme: &MacTheme) -> El {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let font_sizes: [(&'static str, u32); 4] = [("11", 11), ("12", 12), ("14", 14), ("16", 16)];
    MacGroupedForm::new()
        .key("island-media-lyrics-card")
        .header(loc(locale, "歌词显示与同步", "歌詞顯示與同步", "Lyrics & Sync"))
        .footer(loc(locale, "提示：左侧调整字号、偏移、歌词与单行模式将实时反映在右侧预览。", "提示：左側調整字號、偏移、歌詞與單行模式將即時反映於右側預覽。", "Tip: Font size, offset, and lyric switches update the live preview immediately."))
        .row(mac_switch_row(
            "island-media-show-lyrics",
            loc(locale, "展开态显示分栏歌词", "展開態顯示分欄歌詞", "Show Split Lyrics Panel"),
            Some(loc(locale, "右侧展示多行滚动同步歌词", "右側展示多行捲動同步歌詞", "Multi-line synced lyrics beside playback controls")),
            is_builtin_page_enabled(cfg, crate::ui::ISLAND_PAGE_MEDIA),
            theme,
            |g| {
                toggle_builtin_page(&mut g.island_studio.settings, crate::ui::ISLAND_PAGE_MEDIA);
                g.island_studio.mark_draft_changed();
            },
        ))
        .row(mac_switch_row(
            "island-media-island-lyrics",
            loc(locale, "收起态岛上单行歌词", "收合態島上單行歌詞", "Compact Single-Line Lyrics"),
            Some(loc(locale, "播放时在紧凑胶囊滚动显示当前歌词", "播放時於精簡膠囊捲動顯示目前歌詞", "Scroll active lyric line inside compact pill")),
            cfg.resident_lyric_takeover,
            theme,
            |g| { g.island_studio.settings.resident_lyric_takeover = !g.island_studio.settings.resident_lyric_takeover; g.island_studio.mark_draft_changed(); },
        ))
        .row(mac_segmented_row(
            SegmentedRowSpec {
                key: "island-media-font-size",
                title: loc(locale, "歌词字号", "歌詞字號", "Lyric Font Size"),
                subtitle: None,
                options: &font_sizes,
                current: cfg.media_lyric_font_size,
            },
            theme,
            |g, sz| { g.island_studio.settings.media_lyric_font_size = sz; g.island_studio.mark_draft_changed(); },
        ))
        .row(render_media_offset_row(s, theme))
        .row(mac_switch_row(
            "island-media-online-lyrics",
            loc(locale, "在线歌词自动补全", "線上歌詞自動補全", "Online Lyrics Lookup"),
            Some(loc(locale, "无本地 .lrc 时自动检索网易云 / QQ / LRCLIB", "無本機 .lrc 時自動檢索網易雲 / QQ / LRCLIB", "Fetch synced lyrics online when local .lrc is missing")),
            cfg.media_online_lyrics,
            theme,
            |g| { g.island_studio.settings.media_online_lyrics = !g.island_studio.settings.media_online_lyrics; g.island_studio.mark_draft_changed(); },
        ))
        .build(theme)
}

fn render_media_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let sources: [(&'static str, u32); 7] = [
        (loc(locale, "全部", "全部", "All"), 0),
        (loc(locale, "仅音乐软件", "僅音樂軟體", "Music Only"), 1),
        (loc(locale, "网易云", "網易雲", "NetEase"), 2),
        (loc(locale, "QQ音乐", "QQ音樂", "QQ Music"), 3),
        (loc(locale, "酷狗", "酷狗", "Kugou"), 4),
        (loc(locale, "汽水", "汽水", "Soda"), 5),
        ("Spotify/Apple", 6),
    ];
    vec![
        MacGroupedForm::new()
            .key("island-media-source-card")
            .header(loc(locale, "媒体源与常驻胶囊", "媒體來源與常駐膠囊", "Media Source & Resident Slot"))
            .custom_row(mac_preset_grid_row(
                PresetGridSpec {
                    key_prefix: "island-media-source",
                    title: loc(locale, "允许接管的媒体源", "允許接管的媒體來源", "Media Source Filter"),
                    options: &sources,
                    current: cfg.media_source_mode,
                    per_row: 3,
                },
                theme,
                |g, mode| { g.island_studio.settings.media_source_mode = mode; g.island_studio.mark_draft_changed(); },
            ))
            .row(mac_switch_row(
                "island-media-resident-wave",
                loc(locale, "常驻音乐波形槽", "常駐音樂波形槽", "Resident Music Waveform"),
                None,
                cfg.show_resident_music_wave,
                theme,
                |g| { g.island_studio.settings.show_resident_music_wave = !g.island_studio.settings.show_resident_music_wave; g.island_studio.mark_draft_changed(); },
            ))
            .build(theme),
        render_media_lyrics_card(s, theme),
    ]
}

fn render_health_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let goals: [(&'static str, u32); 4] = [("1.5L", 1500), ("2.0L", 2000), ("2.5L", 2500), ("3.0L", 3000)];
    let cups: [(&'static str, u32); 3] = [("200ml", 200), ("250ml", 250), ("350ml", 350)];
    let sed_opts: [(&'static str, u32); 3] = [
        (loc(locale, "30分", "30分", "30m"), 30),
        (loc(locale, "45分", "45分", "45m"), 45),
        (loc(locale, "60分", "60分", "60m"), 60),
    ];
    let eye_opts: [(&'static str, u32); 3] = [
        (loc(locale, "20分", "20分", "20m"), 20),
        (loc(locale, "30分", "30分", "30m"), 30),
        (loc(locale, "45分", "45分", "45m"), 45),
    ];
    vec![
        MacGroupedForm::new()
            .key("island-health-water-card")
            .header(loc(locale, "饮水目标与单杯水量", "飲水目標與單杯水量", "Hydration Targets"))
            .row(mac_segmented_row(
                SegmentedRowSpec { key: "island-health-goal", title: loc(locale, "每日饮水目标", "每日飲水目標", "Daily Water Goal"), subtitle: None, options: &goals, current: cfg.health_water_goal_ml },
                theme,
                |g, v| { g.island_studio.settings.health_water_goal_ml = v; g.island_studio.mark_draft_changed(); },
            ))
            .row(mac_segmented_row(
                SegmentedRowSpec { key: "island-health-cup", title: loc(locale, "单杯水量", "單杯水量", "Cup Increment"), subtitle: None, options: &cups, current: cfg.health_water_cup_ml },
                theme,
                |g, v| { g.island_studio.settings.health_water_cup_ml = v; g.island_studio.mark_draft_changed(); },
            ))
            .build(theme),
        MacGroupedForm::new()
            .key("island-health-intervals-card")
            .header(loc(locale, "久坐与护眼节奏", "久坐與護眼節奏", "Break & Eye-Care Intervals"))
            .row(mac_segmented_row(
                SegmentedRowSpec { key: "island-health-sedentary", title: loc(locale, "久坐提醒间隔", "久坐提醒間隔", "Sedentary Interval"), subtitle: None, options: &sed_opts, current: cfg.health_sedentary_mins },
                theme,
                |g, v| { g.island_studio.settings.health_sedentary_mins = v; g.island_studio.mark_draft_changed(); },
            ))
            .row(mac_segmented_row(
                SegmentedRowSpec { key: "island-health-eyecare", title: loc(locale, "护眼提醒间隔", "護眼提醒間隔", "Eye-Care Interval"), subtitle: None, options: &eye_opts, current: cfg.health_eye_care_mins },
                theme,
                |g, v| { g.island_studio.settings.health_eye_care_mins = v; g.island_studio.mark_draft_changed(); },
            ))
            .build(theme),
    ]
}

fn render_messages_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    vec![
        MacGroupedForm::new()
            .key("island-im-display-card")
            .header(loc(locale, "消息显示与侧翼联动", "訊息顯示與側翼聯動", "Alerts & Side-Wing"))
            .row(mac_switch_row(
                "island-im-side-wing",
                loc(locale, "未读消息外部侧翼胶囊", "未讀訊息外部側翼膠囊", "External IM Side-Wing"),
                Some(loc(locale, "收起态旁独立展示未读角标，点击直达消息岛", "收合態旁獨立展示未讀角標，點擊直達訊息島", "Standalone badge pill beside compact capsule")),
                cfg.show_im_side_wing,
                theme,
                |g| { g.island_studio.settings.show_im_side_wing = !g.island_studio.settings.show_im_side_wing; g.island_studio.mark_draft_changed(); },
            ))
            .row(mac_switch_row(
                "island-im-show-preview",
                loc(locale, "卡片与通知显示正文预览", "卡片與通知顯示正文預覽", "Show Message Preview"),
                Some(loc(locale, "开启后显示 QQ 等系统通知的发送人与正文（自动遮罩验证码）；微信仅靠任务栏闪动提醒，不读取聊天正文", "開啟後顯示 QQ 等系統通知的傳送人與正文（自動遮罩驗證碼）；微信僅靠工作列閃動提醒，不讀取聊天正文", "Show sender & masked body for system toasts (e.g. QQ); WeChat never reads chat content")),
                cfg.im_show_preview,
                theme,
                |g| { g.island_studio.settings.im_show_preview = !g.island_studio.settings.im_show_preview; g.island_studio.mark_draft_changed(); },
            ))
            .build(theme),
        MacGroupedForm::new()
            .key("island-im-clients-card")
            .header(loc(locale, "分客户端监控开关", "分客戶端監控開關", "Monitored IM Clients"))
            .row(mac_switch_row("island-im-wechat", loc(locale, "微信（支持多开）", "微信（支援多開）", "WeChat (Multi-Instance)"), None, cfg.im_enable_wechat, theme, |g| { g.island_studio.settings.im_enable_wechat = !g.island_studio.settings.im_enable_wechat; g.island_studio.mark_draft_changed(); }))
            .row(mac_switch_row("island-im-qq", "QQ", None, cfg.im_enable_qq, theme, |g| { g.island_studio.settings.im_enable_qq = !g.island_studio.settings.im_enable_qq; g.island_studio.mark_draft_changed(); }))
            .row(mac_switch_row("island-im-wecom", loc(locale, "企业微信", "企業微信", "WeCom"), None, cfg.im_enable_wecom, theme, |g| { g.island_studio.settings.im_enable_wecom = !g.island_studio.settings.im_enable_wecom; g.island_studio.mark_draft_changed(); }))
            .row(mac_switch_row("island-im-feishu", loc(locale, "飞书", "飛書", "Feishu"), None, cfg.im_enable_feishu, theme, |g| { g.island_studio.settings.im_enable_feishu = !g.island_studio.settings.im_enable_feishu; g.island_studio.mark_draft_changed(); }))
            .row(mac_switch_row("island-im-dingtalk", loc(locale, "钉钉", "釘釘", "DingTalk"), None, cfg.im_enable_dingtalk, theme, |g| { g.island_studio.settings.im_enable_dingtalk = !g.island_studio.settings.im_enable_dingtalk; g.island_studio.mark_draft_changed(); }))
            .build(theme),
    ]
}

struct ResidentInfoSpec<'a> {
    form_key: &'static str,
    header: &'a str,
    switch_key: &'static str,
    switch_title: &'a str,
    checked: bool,
    info_key: &'static str,
    glyph: &'static Icon,
    info_title: &'a str,
    info_body: &'a str,
}

fn render_resident_with_info(
    spec: ResidentInfoSpec<'_>,
    accent: rune::Color,
    theme: &MacTheme,
    on_toggle: impl Fn(&mut Gallery) + 'static,
) -> Vec<El> {
    vec![
        MacGroupedForm::new()
            .key(spec.form_key)
            .header(spec.header)
            .row(mac_switch_row(spec.switch_key, spec.switch_title, None, spec.checked, theme, on_toggle))
            .build(theme),
        config_info_card(spec.info_key, spec.glyph, accent, spec.info_title, spec.info_body, theme),
    ]
}

fn render_devices_network_privacy(s: &Gallery, cat: IslandCatalogCategory, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    match cat {
        IslandCatalogCategory::Devices => {
            let thresholds: [(&'static str, u32); 4] = [("10%", 10), ("15%", 15), ("20%", 20), ("30%", 30)];
            vec![
                MacGroupedForm::new()
                    .key("island-devices-config-card")
                    .header(loc(locale, "无线外设与低电量预警", "無線周邊與低電量預警", "Wireless & Low-Battery Alert"))
                    .row(mac_switch_row("island-devices-resident-bt", loc(locale, "常驻栏显示蓝牙电量槽", "常駐列顯示藍牙電量槽", "Show Bluetooth Battery on Bar"), None, cfg.show_resident_bluetooth, theme, |g| { g.island_studio.settings.show_resident_bluetooth = !g.island_studio.settings.show_resident_bluetooth; g.island_studio.mark_draft_changed(); }))
                    .row(mac_segmented_row(
                        SegmentedRowSpec { key: "island-devices-threshold", title: loc(locale, "低电量预警阈值", "低電量預警門檻", "Low-Battery Threshold"), subtitle: None, options: &thresholds, current: cfg.wireless_low_battery_threshold },
                        theme,
                        |g, pct| { g.island_studio.settings.wireless_low_battery_threshold = pct; g.island_studio.mark_draft_changed(); },
                    ))
                    .build(theme),
            ]
        }
        IslandCatalogCategory::Network => vec![
            MacGroupedForm::new()
                .key("island-network-config-card")
                .header(loc(locale, "网速与代理显示", "網速與代理顯示", "Throughput & Proxy Display"))
                .row(mac_switch_row("island-network-speed-switch", loc(locale, "显示实时上下行网速", "顯示即時上下行網速", "Show Live Network Speed"), None, cfg.show_network_speed, theme, |g| { g.island_studio.settings.show_network_speed = !g.island_studio.settings.show_network_speed; g.island_studio.mark_draft_changed(); }))
                .row(mac_switch_row("island-network-resident-perf", loc(locale, "常驻栏显示性能与网速槽", "常駐列顯示效能與網速槽", "Show Network Speed on Bar"), None, cfg.show_resident_performance, theme, |g| { g.island_studio.settings.show_resident_performance = !g.island_studio.settings.show_resident_performance; g.island_studio.mark_draft_changed(); }))
                .build(theme),
        ],
        IslandCatalogCategory::Privacy => vec![
            MacGroupedForm::new()
                .key("island-privacy-config-card")
                .header(loc(locale, "隐私与屏幕保护", "隱私與螢幕保護", "Privacy & Display Protection"))
                .row(mac_switch_row("island-privacy-exclude-capture", loc(locale, "防截屏 / 录屏隐藏灵动岛", "防截圖 / 錄影隱藏靈動島", "Hide from Screen Capture"), Some(loc(locale, "开启后录屏与共享屏幕将自动隐藏岛体", "開啟後錄影與分享螢幕將自動隱藏島體", "Excludes island surface from screenshots and screen shares")), cfg.exclude_from_capture, theme, |g| { g.island_studio.settings.exclude_from_capture = !g.island_studio.settings.exclude_from_capture; g.island_studio.mark_draft_changed(); }))
                .row(mac_switch_row("island-privacy-oled-shift", loc(locale, "OLED 防烧屏像素微移", "OLED 防烙印像素微移", "OLED Anti-Burn-In Shift"), Some(loc(locale, "周期性微幅平移岛体保护 OLED 面板", "週期性微幅平移島體保護 OLED 面板", "Subtly shifts island pixels over time to protect OLED displays")), cfg.oled_pixel_shift, theme, |g| { g.island_studio.settings.oled_pixel_shift = !g.island_studio.settings.oled_pixel_shift; g.island_studio.mark_draft_changed(); }))
                .build(theme),
        ],
        _ => Vec::new(),
    }
}

fn render_simple_island_sections(s: &Gallery, cat: IslandCatalogCategory, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let cat_accent = catalog_accent_color(cat.accent_rgb(), theme.dark);
    let locale = s.locale;
    match cat {
        IslandCatalogCategory::Todos => render_resident_with_info(
            ResidentInfoSpec {
                form_key: "island-todos-config-card",
                header: loc(locale, "常驻专注槽", "常駐專注槽", "Resident Focus Slot"),
                switch_key: "island-todos-resident-focus",
                switch_title: loc(locale, "常驻栏显示专注倒计时", "常駐列顯示專注倒數", "Show Focus Timer on Bar"),
                checked: cfg.show_resident_focus,
                info_key: "island-todos-info",
                glyph: &MacIcon::CHECKMARK_CIRCLE,
                info_title: loc(locale, "快捷待办与重复规则", "快速待辦與重複規則", "Quick Capture & Repeat Rules"),
                info_body: loc(locale, "在待办岛内可直接键入新事项并按回车添加，支持原始/提醒排序与专注勿扰联动。", "於待辦島內可直接輸入新事項並按 Enter 新增，支援原始/提醒排序與專注勿擾聯動。", "Type new todos directly inside the island card with manual/reminder sorting and Focus DND."),
            },
            cat_accent,
            theme,
            |g| { g.island_studio.settings.show_resident_focus = !g.island_studio.settings.show_resident_focus; g.island_studio.mark_draft_changed(); },
        ),
        IslandCatalogCategory::Shelf => render_resident_with_info(
            ResidentInfoSpec {
                form_key: "island-shelf-config-card",
                header: loc(locale, "常驻实况活动", "常駐即時活動", "Resident Live Activity"),
                switch_key: "island-shelf-resident-la",
                switch_title: loc(locale, "常驻栏显示打包/传输实况进度", "常駐列顯示封存/傳輸即時進度", "Show Live Activity Ring"),
                checked: cfg.show_resident_live_activity,
                info_key: "island-shelf-info",
                glyph: &MacIcon::SHELF_TRAY,
                info_title: loc(locale, "拖放暂存与一键打包", "拖放暫存與一鍵封存", "Drag-Drop Staging & Archive"),
                info_body: loc(locale, "将文件拖至顶部灵动岛即可暂存；支持单击打开、NanoFiles 定位、ZIP 打包与图片 OCR/贴图。", "將檔案拖至頂部靈動島即可暫存；支援單擊開啟、NanoFiles 定位、ZIP 封存與圖片 OCR/貼圖。", "Drop files onto the island to stage them, reveal in NanoFiles, archive to ZIP, or OCR images."),
            },
            cat_accent,
            theme,
            |g| { g.island_studio.settings.show_resident_live_activity = !g.island_studio.settings.show_resident_live_activity; g.island_studio.mark_draft_changed(); },
        ),
        IslandCatalogCategory::Clipboard => vec![config_info_card(
            "island-clip-info",
            &MacIcon::CLIPBOARD_TEXT,
            cat_accent,
            loc(locale, "富文本 / 图片 / 文件历史捕获", "富文字 / 圖片 / 檔案歷史擷取", "Text, Image & File Capture"),
            loc(locale, "自动记录最近复制的文本、CF_DIB 截图与 CF_HDROP 文件列表，支持置顶固定、图片还原复制、OCR 与密码管理器自动跳过。", "自動記錄近期複製的文字、CF_DIB 截圖與 CF_HDROP 檔案清單，支援釘選固定、圖片還原複製、OCR 與密碼管理器自動略過。", "Captures copied text, CF_DIB screenshots, and CF_HDROP file lists with pinning, OCR, and password-manager exclusion."),
            theme,
        )],
        IslandCatalogCategory::AiAgents => render_resident_with_info(
            ResidentInfoSpec {
                form_key: "island-agents-config-card",
                header: loc(locale, "常驻实况状态", "常駐即時狀態", "Resident Agent Pulse"),
                switch_key: "island-agents-resident-la",
                switch_title: loc(locale, "常驻栏显示 Agent 运行脉冲", "常駐列顯示 Agent 執行脈衝", "Show Agent Pulse on Bar"),
                checked: cfg.show_resident_live_activity,
                info_key: "island-agents-info",
                glyph: &MacIcon::TERMINAL,
                info_title: loc(locale, "本地编码 Agent 自动探测", "本機編碼 Agent 自動偵測", "Automatic Local Agent Detection"),
                info_body: loc(locale, "自动探测本机运行中的 Claude Code、Codex CLI、Antigravity、Cursor 与 Windsurf 会话，实时感知思考/待审批/完工状态并一键切窗。", "自動偵測本機執行中的 Claude Code、Codex CLI、Antigravity、Cursor 與 Windsurf 工作階段，即時感知狀態並一鍵切窗。", "Automatically monitors local Claude Code, Codex CLI, Antigravity, Cursor, and Windsurf sessions with one-click window focus."),
            },
            cat_accent,
            theme,
            |g| { g.island_studio.settings.show_resident_live_activity = !g.island_studio.settings.show_resident_live_activity; g.island_studio.mark_draft_changed(); },
        ),
        IslandCatalogCategory::Performance => render_resident_with_info(
            ResidentInfoSpec {
                form_key: "island-perf-config-card",
                header: loc(locale, "常驻性能槽", "常駐效能槽", "Resident Telemetry"),
                switch_key: "island-perf-resident-switch",
                switch_title: loc(locale, "常驻栏显示性能与网速槽", "常駐列顯示效能與網速槽", "Show Performance Slot on Bar"),
                checked: cfg.show_resident_performance,
                info_key: "island-perf-info",
                glyph: &MacIcon::CPU_PERF,
                info_title: loc(locale, "硬件遥测与开发端口释放", "硬體遙測與開發埠釋放", "Hardware Telemetry & Dev Ports"),
                info_body: loc(locale, "与 NanoMonitor 共享零重复采样数据，提供 CPU/GPU/内存/磁盘液位与本地监听端口一键释放。", "與 NanoMonitor 共享零重複採樣資料，提供 CPU/GPU/記憶體/磁碟液位與本機監聽埠一鍵釋放。", "Shares zero-overhead NanoMonitor telemetry with CPU/GPU/RAM/Disk gauges and one-click dev port release."),
            },
            cat_accent,
            theme,
            |g| { g.island_studio.settings.show_resident_performance = !g.island_studio.settings.show_resident_performance; g.island_studio.mark_draft_changed(); },
        ),
        _ => render_devices_network_privacy(s, cat, theme),
    }
}

fn render_island_config_left_pane(
    s: &Gallery,
    cat: IslandCatalogCategory,
    lib_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let sections = match cat {
        IslandCatalogCategory::Media => render_media_config_sections(s, theme),
        IslandCatalogCategory::Mail => render_mail_config_sections(s, theme),
        IslandCatalogCategory::Calendar => render_calendar_config_sections(s, theme),
        IslandCatalogCategory::AiQuota => render_ai_quota_config_sections(s, theme),
        IslandCatalogCategory::Health => render_health_config_sections(s, theme),
        IslandCatalogCategory::Messages => render_messages_config_sections(s, theme),
        _ => render_simple_island_sections(s, cat, theme),
    };

    let mut content = col().w_full().gap(14.0).pb(20.0);
    for section in sections {
        content = content.child(section);
    }

    let scroll = col()
        .key(format!("island-config-scroll-{}", cat.key_slug()))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(content);

    col()
        .key(format!("gallery-island-config-pane-{}", cat.key_slug()))
        .w(lib_w)
        .h(body_h)
        .min_h(0.0)
        .px(16.0)
        .pt(12.0)
        .gap(12.0)
        .child(render_island_header_card(s, cat, theme))
        .child(scroll)
}

/// Renders the two-column NanoIsland 1:1 workbench: left dedicated configuration (or 14-island
/// overview & ordering when root is selected) + right real-time interactive NanoIsland preview.
pub(super) fn render_island_catalog_workspace(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let preview_w = 452.0_f32.min(pane_w * 0.49).max(376.0);
    let lib_w = (pane_w - preview_w).max(260.0);
    let left_pane = match s.island_studio.selected_category {
        Some(cat) => render_island_config_left_pane(s, cat, lib_w, body_h, theme),
        None => render_overview_left_pane(s, lib_w, body_h, theme),
    };
    row()
        .key("gallery-island-catalog-workspace")
        .w(pane_w)
        .h(body_h)
        .min_h(0.0)
        .child(left_pane)
        .child(render_right_preview_pane(s, preview_w, body_h, theme))
}

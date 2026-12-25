//! Regression tests for the 14-island NanoIsland configuration workbench, account onboarding
//! forms, interactive live preview, and zero-FPS poll gating registered via
//! [`feat_island::register_gallery_island_ui`].

use std::sync::{Arc, Mutex};

use feat_island::register_gallery_island_ui;
use feat_island::ui::gallery::{
    apply_ai_connect_mode, apply_mail_provider_preset, ensure_gallery_live_preview_mut,
    gallery_live_preview_ref, submit_ai_draft, submit_calendar_draft,
};
use feat_island::ui::{
    ISLAND_PAGE_CALENDAR, ISLAND_PAGE_MESSAGES, IslandPhase, IslandStyleMode,
};
use nano_i18n::UiLocale;
use rune::{Env, Runtime};
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    MailAccountSummary, MailProviderKind,
};
use shell_ui::popover::gallery_island::{
    AiProviderConnectMode, GalleryIslandAction, GalleryIslandState, is_gallery_island_registered,
};
use shell_ui::popover::gallery_island_catalog::IslandCatalogCategory;
use shell_ui::popover::gallery_window::{self, Gallery};

fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.016);
}

fn rect_of<S: 'static>(rt: &Runtime<S>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing presented rect for {key}"))
        .0
}

#[test]
fn gallery_island_fourteen_islands_config_and_account_forms_work_cleanly() {
    register_gallery_island_ui();
    assert!(is_gallery_island_registered());

    let actions = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&actions);
    let state = Gallery {
        locale: UiLocale::ZhCn,
        island_studio: GalleryIslandState {
            on_action: Some(Arc::new(move |act| log.lock().unwrap().push(act))),
            mail_accounts: vec![MailAccountSummary {
                account_id: "mail:demo@qq.com".into(),
                label: "QQ 主邮箱".into(),
                provider: MailProviderKind::Qq,
                email: "demo@qq.com".into(),
                imap_host: "imap.qq.com".into(),
                imap_port: 993,
                use_windows_proxy: false,
                enabled: true,
                status_text: "已同步".into(),
                healthy: true,
            }],
            calendar_accounts: vec![CalendarAccountSummary {
                account_id: "cal:feishu:me".into(),
                label: "飞书日历".into(),
                provider: CalendarProviderKind::Feishu,
                endpoint_url: "https://caldav.feishu.cn/".into(),
                username: "me@corp.cn".into(),
                enabled: true,
                status_text: "已同步".into(),
                healthy: true,
            }],
            ai_accounts: vec![AiAccountSummary {
                account_id: "ai:claude:max".into(),
                label: "Claude Max".into(),
                provider: AiProviderKind::Claude,
                endpoint_url: String::new(),
                enabled: true,
                pin_on_resident_bar: true,
                auto_discovered: true,
                status_text: "78%".into(),
                healthy: true,
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(
        state.island_studio.settings.mounted_plugins.is_empty(),
        "desk_hub must never be mounted by default"
    );
    assert_eq!(state.island_studio.settings.page_order.len(), 14);

    let mut rt = Runtime::new(
        state,
        gallery_window::view,
        gallery_window::SIZE,
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    // Sidebar lists root NanoIsland + all 14 real islands 1:1.
    assert!(rt.find("gallery-island").is_some());
    for cat in IslandCatalogCategory::ALL {
        let key = format!("gallery-island-cat-{}", cat.key_slug());
        rt.update(|_, tx| tx.scroll_into_view(&key));
        rt.frame(0.016);
        assert!(rt.find(&key).is_some(), "missing sidebar island {key}");
    }

    // Root overview renders 14-island ordering & MacSwitch toggles.
    rt.update(|g, _| g.select_island());
    rt.frame(0.016);
    assert!(rt.find("gallery-island-overview-pane").is_some());
    assert!(rt.find("island-overview-list-form").is_some());
    assert!(rt.find("island-overview-row-media").is_some());
    assert!(rt.find("island-card-ai.dimo").is_none());
    click(&mut rt, "island-overview-toggle-calendar");
    assert!(!rt.state.island_studio.settings.enable_calendar);
    click(&mut rt, "island-overview-toggle-calendar");
    assert!(rt.state.island_studio.settings.enable_calendar);

    // Media island config: MacSegmentedControl font size, offset, MacSwitch lyrics.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Media)));
    rt.frame(0.016);
    assert!(rt.find("gallery-island-config-pane-media").is_some());
    assert!(rt.find("island-preview-live-host").is_some());
    assert!(rt.find("island-full-cards-section").is_none());
    let media_pane = rect_of(&rt, "gallery-island-config-pane-media");
    for i in 0..7 {
        let chip_r = rect_of(&rt, &format!("island-media-source-{i}"));
        assert!(
            chip_r[0] + chip_r[2] <= media_pane[0] + media_pane[2] + 1.0,
            "media source chip {i} overflows left pane: chip={chip_r:?} pane={media_pane:?}"
        );
    }
    click(&mut rt, "island-media-source-2");
    assert_eq!(rt.state.island_studio.settings.media_source_mode, 2);
    rt.update(|_, tx| tx.scroll_into_view("island-media-font-size-segment-2"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-media-font-size-segment-2");
    assert_eq!(rt.state.island_studio.settings.media_lyric_font_size, 14);
    rt.update(|_, tx| tx.scroll_into_view("island-media-offset-plus"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-media-offset-plus");
    assert_eq!(rt.state.island_studio.settings.media_lyric_offset_ms, 500);
    click(&mut rt, "island-media-offset-reset");
    assert_eq!(rt.state.island_studio.settings.media_lyric_offset_ms, 0);
    rt.update(|_, tx| tx.scroll_into_view("island-media-island-lyrics"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-media-island-lyrics");
    assert!(rt.state.island_studio.settings.resident_lyric_takeover);

    // Health island config: header MacSwitch + 4 MacSegmentedControl rows.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Health)));
    rt.frame(0.016);
    click(&mut rt, "island-config-enable-health");
    assert!(!rt.state.island_studio.settings.enable_health);
    click(&mut rt, "island-config-enable-health");
    assert!(rt.state.island_studio.settings.enable_health);
    click(&mut rt, "island-health-goal-segment-2");
    assert_eq!(rt.state.island_studio.settings.health_water_goal_ml, 2500);
    click(&mut rt, "island-health-cup-segment-2");
    assert_eq!(rt.state.island_studio.settings.health_water_cup_ml, 350);
    click(&mut rt, "island-health-sedentary-segment-2");
    assert_eq!(rt.state.island_studio.settings.health_sedentary_mins, 60);
    click(&mut rt, "island-health-eyecare-segment-1");
    assert_eq!(rt.state.island_studio.settings.health_eye_care_mins, 30);

    // Messages & Devices config.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Messages)));
    rt.frame(0.016);
    click(&mut rt, "island-im-show-preview");
    assert!(rt.state.island_studio.settings.im_show_preview);
    click(&mut rt, "island-im-wechat");
    assert!(!rt.state.island_studio.settings.im_enable_wechat);
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Devices)));
    rt.frame(0.016);
    click(&mut rt, "island-devices-threshold-segment-3");
    assert_eq!(rt.state.island_studio.settings.wireless_low_battery_threshold, 30);

    // Mail island config.
    rt.update(|g, _| g.select_island_category(Some(IslandCatalogCategory::Mail)));
    rt.frame(0.016);
    assert!(rt.find("gallery-island-config-pane-mail").is_some());
    assert!(rt.find("island-mail-otp-card").is_some());
    let mail_pane = rect_of(&rt, "gallery-island-config-pane-mail");
    for i in 0..8 {
        rt.update(|_, tx| tx.scroll_into_view(format!("island-mail-provider-{i}")));
        rt.frame(0.016);
        let chip_r = rect_of(&rt, &format!("island-mail-provider-{i}"));
        assert!(
            chip_r[0] + chip_r[2] <= mail_pane[0] + mail_pane[2] + 1.0,
            "mail provider chip {i} overflows left pane: chip={chip_r:?} pane={mail_pane:?}"
        );
    }
    click(&mut rt, "island-mail-provider-4");
    assert_eq!(rt.state.island_studio.mail_draft.provider, MailProviderKind::Outlook);
    assert_eq!(rt.state.island_studio.mail_draft.imap_host.text, "outlook.office365.com");
    assert!(rt.find("island-mail-outlook-oauth-tip").is_some());
    rt.update(|_, tx| tx.scroll_into_view("island-mail-input-password"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "reveal");
    assert!(rt.state.island_studio.mail_draft.password_revealed);
    assert!(rt.state.island_studio.mail_draft.password.is_revealed());
    rt.update(|g, _| {
        g.island_studio.mail_draft.email = rune::TextEdit::new("alice@outlook.com");
        g.island_studio.mail_draft.password = rune::TextEdit::new("app-code-1234");
    });
    rt.frame(0.016);
    rt.update(|_, tx| tx.scroll_into_view("island-mail-submit-btn"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-submit-btn");
    assert!(!rt.state.island_studio.mail_draft.password_revealed);
    rt.update(|_, tx| tx.scroll_into_view("island-mail-otp-enabled"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-otp-enabled");
    assert!(!rt.state.island_studio.settings.mail_otp_enabled);
    assert!(
        rt.find("island-mail-otp-card").is_none(),
        "turning off mail_otp_enabled must immediately hide the preview OTP side card"
    );
    rt.update(|_, tx| tx.scroll_into_view("island-mail-otp-hide-segment-2"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-otp-hide-segment-2");
    assert_eq!(rt.state.island_studio.settings.mail_otp_auto_hide_secs, 300);
    rt.update(|_, tx| tx.scroll_into_view("island-mail-acct-sync-0"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-acct-sync-0");
    click(&mut rt, "island-mail-acct-del-0");

    // Mail quick-jump link + Calendar & AI Quota onboarding forms.
    rt.update(|g, _| {
        g.select_island_category(Some(IslandCatalogCategory::Mail));
        apply_mail_provider_preset(&mut g.island_studio.mail_draft, MailProviderKind::Gmail);
    });
    rt.frame(0.016);
    assert!(rt.find("island-mail-provider-guide").is_some() && rt.find("island-mail-auth-link-btn").is_some());
    rt.update(|_, tx| tx.scroll_into_view("island-mail-auth-link-btn"));
    for _ in 0..4 {
        rt.frame(0.05);
    }
    click(&mut rt, "island-mail-auth-link-btn");
    rt.update(|g, _| {
        apply_mail_provider_preset(&mut g.island_studio.mail_draft, MailProviderKind::CustomImap);
    });
    rt.frame(0.016);
    assert!(rt.find("island-mail-auth-link-btn").is_none());

    rt.update(|g, _| {
        g.select_island_category(Some(IslandCatalogCategory::Calendar));
        g.island_studio.calendar_draft.username = rune::TextEdit::new("bob@feishu.cn");
        g.island_studio.calendar_draft.password = rune::TextEdit::new("cal-token");
        submit_calendar_draft(&mut g.island_studio, UiLocale::ZhCn);
        g.select_island_category(Some(IslandCatalogCategory::AiQuota));
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-input-endpoint").is_none() && rt.find("island-ai-input-key").is_none());
    rt.update(|g, _| {
        assert!(submit_ai_draft(&mut g.island_studio, UiLocale::ZhCn));
        apply_ai_connect_mode(&mut g.island_studio.ai_draft, AiProviderConnectMode::OfficialApiKey);
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-input-endpoint").is_none() && rt.find("island-ai-input-key").is_some());
    rt.update(|g, _| {
        assert!(!submit_ai_draft(&mut g.island_studio, UiLocale::ZhCn));
        g.island_studio.ai_draft.api_key = rune::TextEdit::new("sk-test-key");
        assert!(submit_ai_draft(&mut g.island_studio, UiLocale::ZhCn));
        apply_ai_connect_mode(&mut g.island_studio.ai_draft, AiProviderConnectMode::CustomRelay);
    });
    rt.frame(0.016);
    assert!(rt.find("island-ai-input-endpoint").is_some() && rt.find("island-ai-input-key").is_some());
    rt.update(|g, _| {
        assert!(!submit_ai_draft(&mut g.island_studio, UiLocale::ZhCn));
        g.island_studio.ai_draft.endpoint_url = rune::TextEdit::new("https://relay.example.com");
        assert!(!submit_ai_draft(&mut g.island_studio, UiLocale::ZhCn));
        g.island_studio.ai_draft.api_key = rune::TextEdit::new("sk-relay-key");
        assert!(submit_ai_draft(&mut g.island_studio, UiLocale::ZhCn));
    });
    rt.frame(0.016);
    click(&mut rt, "island-action-settings");

    // Draft edits remain uncommitted until Save is clicked.
    assert!(rt.state.island_studio.is_dirty());
    assert!(
        actions
            .lock()
            .unwrap()
            .iter()
            .all(|a| !matches!(a, GalleryIslandAction::Update(_))),
        "draft edits must not commit to desktop NanoIsland before clicking Save"
    );
    click(&mut rt, "gallery-island-save");
    assert!(!rt.state.island_studio.is_dirty());

    let captured = actions.lock().unwrap();
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::Update(s) if s.media_source_mode == 2 && s.media_lyric_font_size == 14 && s.health_water_goal_ml == 2500 && s.health_water_cup_ml == 350 && s.health_sedentary_mins == 60 && s.health_eye_care_mins == 30 && s.im_show_preview && !s.im_enable_wechat && s.wireless_low_battery_threshold == 30 && !s.mail_otp_enabled && s.mail_otp_auto_hide_secs == 300)));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertMailAccount { config, .. } if config.email == "alice@outlook.com")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::SyncMailNow)));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::DeleteMailAccount(id) if id == "mail:demo@qq.com")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::OpenExternalUrl(url) if url == "https://myaccount.google.com/apppasswords")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertCalendarAccount { username, .. } if username == "bob@feishu.cn")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertAiAccount { provider: AiProviderKind::Claude, endpoint_url, api_key, .. } if endpoint_url.is_empty() && api_key.is_empty())));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertAiAccount { provider: AiProviderKind::GlmCodingPlan, endpoint_url, api_key, .. } if endpoint_url.is_empty() && api_key == "sk-test-key")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::UpsertAiAccount { provider: AiProviderKind::RelayCustom, endpoint_url, api_key, .. } if endpoint_url == "https://relay.example.com" && api_key == "sk-relay-key")));
    assert!(captured.iter().any(|a| matches!(a, GalleryIslandAction::OpenIslandSettings)));

    // Render overview and representative config panels across Light, Dark, and Reduce Transparency.
    for (dark, reduced) in [(false, false), (true, false), (true, true)] {
        for target in [
            None,
            Some(IslandCatalogCategory::Media),
            Some(IslandCatalogCategory::Mail),
            Some(IslandCatalogCategory::Health),
            Some(IslandCatalogCategory::Messages),
            Some(IslandCatalogCategory::AiQuota),
        ] {
            let mut g = Gallery { locale: UiLocale::ZhCn, dark, reduced, ..Default::default() };
            g.select_island_category(target);
            let mut prt = Runtime::new(g, gallery_window::view, gallery_window::SIZE, Env::new(dark, 1.0));
            prt.frame(0.0);
            if let Some(cat) = target {
                assert!(prt.find(&format!("gallery-island-config-pane-{}", cat.key_slug())).is_some());
            } else {
                assert!(prt.find("gallery-island-overview-pane").is_some());
                assert!(prt.find("island-overview-list-form").is_some());
            }
            assert!(prt.find("island-right-live-capsule").is_some());
        }
    }
}

#[test]
fn gallery_island_interactive_preview_page_flip_reorder_and_poll_idle() {
    register_gallery_island_ui();

    let actions = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&actions);
    let mut state = Gallery {
        locale: UiLocale::ZhCn,
        dark: true,
        island_studio: GalleryIslandState {
            on_action: Some(Arc::new(move |act| log.lock().unwrap().push(act))),
            ..Default::default()
        },
        ..Default::default()
    };
    state.select_island();
    let mut rt = Runtime::new(state, gallery_window::view, gallery_window::SIZE, Env::new(true, 1.0));
    rt.frame(0.0);

    assert!(rt.find("island-full-cards-section").is_none());
    assert!(rt.find("island-preview-material-segment").is_some());
    assert!(rt.find("gallery-island-preview-scroll").is_some());
    assert!(rt.find("gallery-island-cancel").is_some() && rt.find("gallery-island-save").is_some());
    assert!(rt.find("gallery-island-cat-media-icon").is_some());

    // Clicking the real IM side-wing capsule expands the live NanoIsland directly onto IM Messages.
    assert_eq!(
        ensure_gallery_live_preview_mut(&mut rt.state).live_island.phase,
        IslandPhase::Compact
    );
    assert!(rt.find("island-im-side-wing").is_some());
    click(&mut rt, "island-im-side-wing");
    let live = gallery_live_preview_ref(&rt.state).expect("live preview");
    assert_eq!(live.live_island.phase, IslandPhase::Expanded);
    assert_eq!(live.live_island.active_page_id(), ISLAND_PAGE_MESSAGES);

    let mut t = 0.05;
    let step_poll = |rt: &mut Runtime<Gallery>, t: &mut f64, n: usize| {
        for _ in 0..n {
            *t += 1.0 / 60.0;
            let now = *t;
            rt.update(move |s, tx| {
                let _ = gallery_window::gallery_poll(s, now, tx);
            });
        }
        rt.frame(*t);
    };
    step_poll(&mut rt, &mut t, 45);
    assert_eq!(
        gallery_live_preview_ref(&rt.state).unwrap().live_island.phase,
        IslandPhase::Expanded
    );
    click(&mut rt, "island-action-collapse");
    assert_eq!(
        gallery_live_preview_ref(&rt.state).unwrap().live_island.phase,
        IslandPhase::Compact
    );

    // Top-right material switcher updates draft + live preview immediately without committing yet.
    click(&mut rt, "island-preview-material-segment-segment-0");
    assert_eq!(rt.state.island_studio.settings.style_mode, 0);
    assert_eq!(
        gallery_live_preview_ref(&rt.state).unwrap().live_island.config.style_mode,
        IslandStyleMode::LiquidGlass
    );
    assert!(actions.lock().unwrap().is_empty());

    // Clicking the real compact capsule expands it again, and clicking Detach triggers liquid bridge.
    step_poll(&mut rt, &mut t, 45);
    click(&mut rt, "island-primary-shell");
    assert_eq!(
        gallery_live_preview_ref(&rt.state).unwrap().live_island.phase,
        IslandPhase::Expanded
    );
    step_poll(&mut rt, &mut t, 45);
    click(&mut rt, "island-action-detach");
    assert!(matches!(
        gallery_live_preview_ref(&rt.state).unwrap().live_island.phase,
        IslandPhase::BridgingMerge | IslandPhase::DraggingDetach
    ));
    for _ in 0..90 {
        t += 1.0 / 60.0;
        let now = t;
        rt.update(move |s, tx| {
            let _ = gallery_window::gallery_poll(s, now, tx);
        });
        if gallery_live_preview_ref(&rt.state)
            .is_some_and(|l| l.preview_detached.is_some())
        {
            break;
        }
    }
    assert!(gallery_live_preview_ref(&rt.state).unwrap().preview_detached.is_some());
    rt.frame(t);
    click(&mut rt, "island-preview-detached-recall");
    let live = gallery_live_preview_ref(&rt.state).unwrap();
    assert!(live.preview_detached.is_none());
    assert_eq!(live.live_island.phase, IslandPhase::BridgingMerge);

    // Overview reorder updates draft; Cancel discards; re-applying + Save commits Update.
    click(&mut rt, "island-overview-up-calendar");
    assert_eq!(rt.state.island_studio.settings.page_order[0], ISLAND_PAGE_CALENDAR);
    assert!(actions.lock().unwrap().is_empty());
    click(&mut rt, "gallery-island-cancel");
    assert_ne!(rt.state.island_studio.settings.page_order[0], ISLAND_PAGE_CALENDAR);
    assert!(actions.lock().unwrap().is_empty());

    click(&mut rt, "island-overview-up-calendar");
    click(&mut rt, "gallery-island-save");
    assert!(actions.lock().unwrap().iter().any(|a| matches!(a, GalleryIslandAction::Update(s) if s.page_order[0] == ISLAND_PAGE_CALENDAR)));

    // Leaving NanoIsland stops gallery_poll immediately (strict 0-FPS idle).
    let mut tx = rune::Tx::default();
    rt.state.select(false, None);
    assert!(!gallery_window::gallery_poll(&mut rt.state, t + 0.15, &mut tx));
}

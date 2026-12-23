//! Verifies NanoIsland expanded pages render beyond legacy 3/4-item scroll truncation caps.

use rune::{Env, Runtime};
use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiProviderKind, AiQuotaEntry, ClipboardItem,
    ClipboardKind, ImAppKind, ImUnreadEntry, ListeningPortEntry, MailSummary, ShelfFileEntry,
    ShelfSubTab, TopProcessEntry, WirelessDeviceEntry, WirelessTransport,
};
use shell_ui::island::{
    ISLAND_PAGE_AI, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL, ISLAND_PAGE_MESSAGES,
    ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP, IslandPhase, NanoIslandConfig,
    NanoIslandState, NanoIslandV2Config, nano_island_window_view,
};

#[test]
fn nano_island_expanded_pages_render_past_legacy_scroll_caps() {
    let mut s = NanoIslandState::new(NanoIslandConfig::default());
    s.v2 = NanoIslandV2Config::all_enabled();
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.canvas_size_dip = (520.0, 340.0);

    s.hub.shelf.files = (0..8)
        .map(|i| ShelfFileEntry {
            id: format!("f{i}"),
            path: format!("C:\\tmp\\file-{i}.txt"),
            display_name: format!("file-{i}.txt"),
            extension: "txt".into(),
            is_dir: false,
            is_image: false,
            size_bytes: 1024,
            added_unix_secs: 0,
        })
        .collect();
    s.hub.shelf.clipboard_items = (0..10)
        .map(|i| ClipboardItem {
            id: format!("c{i}"),
            kind: ClipboardKind::Text,
            preview: format!("clip-{i}"),
            payload: format!("clip-{i}"),
            source_app: "App".into(),
            pinned: false,
            captured_unix_secs: 0,
        })
        .collect();
    s.hub.ai.quotas = (0..7)
        .map(|i| AiQuotaEntry {
            account_id: format!("q{i}"),
            provider: AiProviderKind::Claude,
            label: format!("Quota {i}"),
            accent_rgb: [99, 102, 241],
            pin_on_resident_bar: false,
            primary_remaining_01: Some(0.5),
            primary_text: "50%".into(),
            secondary_text: "Weekly".into(),
            reset_countdown_text: "2h".into(),
            quota_bars: Vec::new(),
            healthy: true,
            error_hint: None,
            updated_unix_secs: 0,
        })
        .collect();
    s.hub.ai.agents = (0..6)
        .map(|i| AiAgentEntry {
            session_id: format!("a{i}"),
            kind: AiAgentKind::ClaudeCode,
            title: format!("Agent {i}"),
            workspace_name: "NanoDock".into(),
            status: AiAgentStatus::Thinking,
            status_detail: "Working".into(),
            target_hwnd: 0,
            updated_unix_secs: 0,
        })
        .collect();
    s.hub.devices.wireless_devices = (0..6)
        .map(|i| WirelessDeviceEntry {
            device_id: format!("d{i}"),
            name: format!("Device {i}"),
            category: "Mouse".into(),
            transport: WirelessTransport::Bluetooth,
            connected: true,
            battery_percent: Some(80),
            low_battery: false,
            pin_on_resident_bar: false,
        })
        .collect();
    s.hub.devices.im_unreads = (0..6)
        .map(|i| ImUnreadEntry {
            id: format!("im{i}"),
            app: ImAppKind::WeChat,
            account_label: format!("Chat {i}"),
            unread_count: 1,
            target_hwnd: 0,
            preview_text: None,
        })
        .collect();
    s.hub.perf.top_processes = (0..6)
        .map(|i| TopProcessEntry {
            pid: 100 + i,
            name: format!("proc-{i}.exe"),
            cpu_percent: 5.0,
            memory_mb: 128,
        })
        .collect();
    s.hub.perf.dev_ports = (0..6)
        .map(|i| ListeningPortEntry {
            protocol: "TCP".into(),
            port: 3000 + i as u16,
            pid: 200 + i,
            process_name: format!("srv-{i}"),
        })
        .collect();
    s.hub.mail.messages = (0..8)
        .map(|i| MailSummary {
            mail_id: format!("m{i}"),
            account_id: "acc".into(),
            account_label: "Mail".into(),
            uid: i,
            sender: format!("Sender {i}"),
            subject: format!("Subject {i}"),
            snippet: String::new(),
            received_unix_secs: 0,
            unread: true,
            in_trash: false,
            otp_code: None,
            has_calendar_invite: false,
            invite_ignored: false,
        })
        .collect();

    let render_page = |mut st: NanoIslandState, page: &str, setup: fn(&mut NanoIslandState)| {
        st.active_tab_widget_id = Some(page.to_owned());
        setup(&mut st);
        let mut rt = Runtime::new(st, nano_island_window_view, (520.0, 340.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    };

    let rt = render_page(s.clone(), ISLAND_PAGE_SHELF_CLIP, |st| {
        st.hub.shelf.active_tab = ShelfSubTab::Shelf;
    });
    assert!(rt.find("island-shelf-card-7").is_some());
    let rt = render_page(s.clone(), ISLAND_PAGE_SHELF_CLIP, |st| {
        st.hub.shelf.active_tab = ShelfSubTab::Clipboard;
    });
    assert!(rt.find("island-clip-row-9").is_some());

    let rt = render_page(s.clone(), ISLAND_PAGE_AI, |st| st.hub.ai.active_subtab = 0);
    assert!(rt.find("island-ai-quota-card-6").is_some());
    let rt = render_page(s.clone(), ISLAND_PAGE_AI, |st| st.hub.ai.active_subtab = 1);
    assert!(rt.find("island-ai-agent-card-5").is_some());

    let rt = render_page(s.clone(), ISLAND_PAGE_DEVICES, |st| st.hub.devices.active_subtab = 0);
    assert!(rt.find("island-wireless-card-5").is_some());
    let rt = render_page(s.clone(), ISLAND_PAGE_MESSAGES, |st| st.hub.devices.messages_subtab = 0);
    assert!(rt.find("island-im-row-5").is_some());

    let rt = render_page(s.clone(), ISLAND_PAGE_PERFORMANCE, |st| st.hub.perf.active_subtab = 1);
    assert!(rt.find("island-perf-proc-5").is_some());
    assert!(rt.find("island-perf-port-5").is_some());

    let rt = render_page(s, ISLAND_PAGE_MAIL, |_| {});
    assert!(rt.find("island-mail-row-7").is_some());
}

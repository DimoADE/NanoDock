//! Localized NanoIsland v3 demo snapshots and WYSIWYG preview state builders for `gallery_window`.
#![forbid(unsafe_code)]

use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiHubSnapshot, AiProviderKind, AiQuotaBar,
    AiQuotaEntry, CalendarEvent, CalendarProviderKind, ClipboardItem, ClipboardKind,
    DailyHealthSnapshot, HealthKind, HealthState, ImAppKind, ImUnreadEntry, IslandHubSnapshot,
    ListeningPortEntry, LiveActivityEntry, LiveActivityKind, LunarInfo, MailFilterMode,
    MailSnapshot, MailSummary, NetworkProxySummary, OtpCard, PrivacyIndicatorState,
    SenseDevicesSnapshot, ShelfClipSnapshot, ShelfFileEntry, ShelfSubTab, SysPerfSnapshot,
    TodoItem, TodoRepeatRule, TopProcessEntry, WirelessDeviceEntry, WirelessTransport,
};

use crate::{
    UiLocale,
    island::{
        ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA,
        ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH,
        ISLAND_PAGE_MAIL, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE,
        ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF, ISLAND_PAGE_TODOS, IslandAlign, IslandColorScheme,
        IslandDockMode, IslandExpandTrigger, IslandMediaActivity, IslandNetworkActivity,
        IslandPhase, IslandPluginCard, IslandShapeStyle, IslandStyleMode, NanoIslandConfig,
        NanoIslandState, NanoIslandV2Config, compute_oled_shift_dip,
    },
};

use super::gallery_island::{
    GalleryIslandPreviewMode, GalleryIslandSettings, media_source_label,
};
use super::gallery_window::Gallery;

fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

fn demo_shelf_snapshot(locale: UiLocale) -> ShelfClipSnapshot {
    let mk_file = |id: &str, path: &str, name: &str, ext: &str, is_image: bool, size_bytes: u64| {
        ShelfFileEntry {
            id: id.into(),
            path: path.into(),
            display_name: name.into(),
            extension: ext.into(),
            is_dir: false,
            is_image,
            size_bytes,
            added_unix_secs: 1_766_381_200,
        }
    };
    ShelfClipSnapshot {
        active_tab: ShelfSubTab::Shelf,
        files: vec![
            mk_file("f1", "D:\\Work\\NanoIsland-v3.pdf", "NanoIsland-v3.pdf", "pdf", false, 2_480_000),
            mk_file("f2", "D:\\Design\\LiquidGlass.png", "LiquidGlass.png", "png", true, 1_120_000),
            mk_file("f3", "D:\\Release\\notes-v3.md", "notes-v3.md", "md", false, 18_432),
        ],
        clipboard_items: vec![
            ClipboardItem {
                id: "c1".into(),
                kind: ClipboardKind::Text,
                preview: "cargo gc test -p shell-ui".into(),
                payload: "cargo gc test -p shell-ui".into(),
                source_app: "Windows Terminal".into(),
                pinned: true,
                captured_unix_secs: 1_766_382_000,
            },
            ClipboardItem {
                id: "c2".into(),
                kind: ClipboardKind::ImageThumb,
                preview: loc(locale, "1920x1080 PNG 截图", "1920x1080 PNG 截圖", "1920x1080 PNG Screenshot").into(),
                payload: "screenshot.png".into(),
                source_app: "NanoShot".into(),
                pinned: false,
                captured_unix_secs: 1_766_382_300,
            },
            ClipboardItem {
                id: "c3".into(),
                kind: ClipboardKind::Text,
                preview: "https://nanodock.app/island-v3".into(),
                payload: "https://nanodock.app/island-v3".into(),
                source_app: "Edge".into(),
                pinned: false,
                captured_unix_secs: 1_766_382_500,
            },
        ],
        clipboard_enabled: true,
        last_feedback: None,
    }
}

fn demo_mail_snapshot(locale: UiLocale) -> MailSnapshot {
    MailSnapshot {
        connected_accounts: 2,
        unread_count: 3,
        filter: MailFilterMode::All,
        active_otp: Some(OtpCard {
            mail_id: "m1".into(),
            account_id: "acc_qq".into(),
            code: "482910".into(),
            sender: "GitHub".into(),
            subject: loc(locale, "设备登录验证码", "裝置登入驗證碼", "Device verification code").into(),
            received_unix_secs: 1_766_383_000,
            auto_hide_remaining_secs: 60,
            masked: false,
        }),
        messages: vec![
            MailSummary {
                mail_id: "m1".into(),
                account_id: "acc_qq".into(),
                account_label: loc(locale, "QQ 邮箱", "QQ 郵箱", "QQ Mail").into(),
                uid: 1081,
                sender: "GitHub".into(),
                subject: loc(locale, "您的登录验证码为 482910", "您的登入驗證碼為 482910", "Your sign-in code is 482910").into(),
                snippet: loc(locale, "请在 10 分钟内输入 482910 完成验证。", "請在 10 分鐘內輸入 482910 完成驗證。", "Enter 482910 within 10 minutes.").into(),
                received_unix_secs: 1_766_383_000,
                unread: true,
                in_trash: false,
                otp_code: Some("482910".into()),
                has_calendar_invite: false,
                invite_ignored: false,
            },
            MailSummary {
                mail_id: "m2".into(),
                account_id: "acc_icloud".into(),
                account_label: "iCloud".into(),
                uid: 1082,
                sender: loc(locale, "设计团队", "設計團隊", "Design Team").into(),
                subject: loc(locale, "会议邀请：NanoIsland v3 视觉评审", "會議邀請：NanoIsland v3 視覺評審", "Invite: NanoIsland v3 Visual Review").into(),
                snippet: loc(locale, "今日 15:30 · Tahoe 会议室", "今日 15:30 · Tahoe 會議室", "Today 15:30 · Room Tahoe").into(),
                received_unix_secs: 1_766_381_800,
                unread: true,
                in_trash: false,
                otp_code: None,
                has_calendar_invite: true,
                invite_ignored: false,
            },
        ],
        selected_detail: None,
        sync_actions_to_server: false,
        otp_only_notify: false,
        otp_enabled: true,
        last_sync_status: loc(locale, "刚刚已同步", "剛剛已同步", "Synced just now").into(),
    }
}

fn demo_daily_snapshot(locale: UiLocale) -> DailyHealthSnapshot {
    DailyHealthSnapshot {
        selected_year: 2026,
        selected_month: 12,
        selected_day: 22,
        active_subtab: 0,
        calendar_view_mode: 0,
        todo_sort_mode: 0,
        health_kind: HealthKind::Water,
        lunar: LunarInfo {
            month_day_text: loc(locale, "冬月十三", "冬月十三", "Lunar Nov 13").into(),
            solar_term: Some(loc(locale, "冬至", "冬至", "Solstice").into()),
            festival: None,
        },
        days_with_events: vec![18, 22, 24, 28],
        day_events: vec![
            CalendarEvent {
                id: "ev1".into(),
                dedup_key: "ev1".into(),
                source: CalendarProviderKind::Feishu,
                source_label: loc(locale, "飞书", "飛書", "Feishu").into(),
                title: loc(locale, "NanoIsland v3 视觉评审", "NanoIsland v3 視覺評審", "NanoIsland v3 Design Review").into(),
                location: "15:30 · Tahoe".into(),
                start_unix_secs: 1_766_388_600,
                end_unix_secs: 1_766_392_200,
                all_day: false,
                accent_rgb: [59, 130, 246],
                meeting_url: Some("https://vc.feishu.cn/j/nanodock".into()),
                ignored: false,
            },
            CalendarEvent {
                id: "ev2".into(),
                dedup_key: "ev2".into(),
                source: CalendarProviderKind::Local,
                source_label: loc(locale, "本地", "本地", "Local").into(),
                title: loc(locale, "发布 0.3.0 验收清单", "發布 0.3.0 驗收清單", "Release 0.3.0 Checklist").into(),
                location: "17:00".into(),
                start_unix_secs: 1_766_394_000,
                end_unix_secs: 1_766_395_800,
                all_day: false,
                accent_rgb: [175, 82, 222],
                meeting_url: None,
                ignored: false,
            },
        ],
        selected_event_id: Some("ev1".into()),
        todos: vec![
            TodoItem {
                id: "t1".into(),
                title: loc(locale, "三态检查 14 岛视觉对比度", "三態檢查 14 島視覺對比度", "Verify 14 islands in Light/Dark/RT").into(),
                completed: false,
                repeat: TodoRepeatRule::Once,
                remind_at_unix_secs: None,
                source_tag: "NanoDock".into(),
            },
            TodoItem {
                id: "t2".into(),
                title: loc(locale, "补充 250ml 温水", "補充 250ml 溫水", "Drink 250ml warm water").into(),
                completed: true,
                repeat: TodoRepeatRule::Daily,
                remind_at_unix_secs: None,
                source_tag: loc(locale, "健康", "健康", "Health").into(),
            },
        ],
        health: HealthState {
            water_drank_ml: 1250,
            water_goal_ml: 2000,
            water_cup_ml: 250,
            water_records_today: vec![250, 250, 250, 250, 250],
            next_water_mins: 24,
            next_sedentary_mins: 45,
            next_eye_care_mins: 20,
            focus_dnd_active: false,
        },
        sync_status: loc(locale, "飞书 · iCloud 已同步", "飛書 · iCloud 已同步", "Feishu · iCloud synced").into(),
        remind_before_mins: 15,
        tz_offset_secs: Some(28_800),
    }
}

fn demo_ai_snapshot(locale: UiLocale) -> AiHubSnapshot {
    let mk_quota = |id: &str, provider: AiProviderKind, label: &str, pin: bool, rem: Option<f32>, p: &str, s: &str, rst: &str| AiQuotaEntry {
        account_id: id.into(),
        provider,
        label: label.into(),
        accent_rgb: provider.default_accent_rgb(),
        pin_on_resident_bar: pin,
        primary_remaining_01: rem,
        primary_text: p.into(),
        secondary_text: s.into(),
        reset_countdown_text: rst.into(),
        quota_bars: Vec::new(),
        healthy: true,
        error_hint: None,
        updated_unix_secs: 1_766_383_000,
    };
    let mk_bar = |label: &str, rem: f32, pct: &str, rst: &str, p: AiProviderKind| AiQuotaBar {
        label: label.into(),
        remaining_01: rem,
        percent_text: pct.into(),
        reset_countdown_text: rst.into(),
        accent_rgb: Some(p.default_accent_rgb()),
    };
    AiHubSnapshot {
        active_subtab: 0,
        quotas: vec![
            AiQuotaEntry {
                account_id: "auto:antigravity".into(),
                provider: AiProviderKind::Antigravity,
                label: "Antigravity".into(),
                accent_rgb: AiProviderKind::Antigravity.default_accent_rgb(),
                pin_on_resident_bar: true,
                primary_remaining_01: Some(0.92),
                primary_text: loc(locale, "5h 剩余 92%", "5h 剩餘 92%", "5h 92% left").into(),
                secondary_text: String::new(),
                reset_countdown_text: "4h20m".into(),
                quota_bars: vec![
                    mk_bar("Gemini 5h", 0.98, "98%", "4h50m", AiProviderKind::Gemini),
                    mk_bar("Gemini 1 week", 0.61, "61%", "4d9h", AiProviderKind::Gemini),
                    mk_bar("Claude & GPT 5h", 0.92, "92%", "3h15m", AiProviderKind::Claude),
                    mk_bar("Claude & GPT 1 week", 0.54, "54%", "5d14h", AiProviderKind::Claude),
                ],
                healthy: true,
                error_hint: None,
                updated_unix_secs: 1_766_383_000,
            },
            mk_quota(
                "ai_claude",
                AiProviderKind::Claude,
                "Claude Max",
                true,
                Some(0.78),
                loc(locale, "5h 剩余 78%", "5h 剩餘 78%", "5h 78% left"),
                loc(locale, "周额度 64%", "週額度 64%", "Weekly 64%"),
                "2h15m",
            ),
            mk_quota(
                "ai_codex",
                AiProviderKind::Codex,
                "Codex Pro",
                false,
                Some(0.64),
                loc(locale, "5h 剩余 64%", "5h 剩餘 64%", "5h 64% left"),
                loc(locale, "周额度 82%", "週額度 82%", "Weekly 82%"),
                "3h40m",
            ),
        ],
        agents: vec![
            AiAgentEntry {
                session_id: "ag1".into(),
                kind: AiAgentKind::ClaudeCode,
                title: "Claude Code".into(),
                workspace_name: "NanoDock".into(),
                status: AiAgentStatus::Thinking,
                status_detail: loc(locale, "正在编辑 gallery_island.rs", "正在編輯 gallery_island.rs", "Editing gallery_island.rs").into(),
                target_hwnd: 0,
                updated_unix_secs: 1_766_383_000,
            },
            AiAgentEntry {
                session_id: "ag2".into(),
                kind: AiAgentKind::CodexCli,
                title: "Codex CLI".into(),
                workspace_name: "shell-ui".into(),
                status: AiAgentStatus::Completed,
                status_detail: loc(locale, "单元测试全部通过", "單元測試全部通過", "All unit tests passed").into(),
                target_hwnd: 0,
                updated_unix_secs: 1_766_382_900,
            },
        ],
        pending_approvals: vec![shell_island_core::AgentApprovalCard {
            moment_id: "demo-apr-1".into(),
            session_id: "ag1".into(),
            agent: AiAgentKind::ClaudeCode,
            kind: shell_island_core::AgentApprovalKind::Permission,
            workspace_name: "NanoDock".into(),
            tool_name: "Bash".into(),
            headline: "cargo gc test -p shell-island-ai".into(),
            detail: loc(locale, "运行 AI 模块单元测试", "執行 AI 模組單元測試", "Run AI module unit tests").into(),
            body_preview: String::new(),
            choices: vec![
                shell_island_core::AgentApprovalChoice {
                    id: "allow".into(),
                    label: loc(locale, "允许", "允許", "Allow").into(),
                    tone: 1,
                },
                shell_island_core::AgentApprovalChoice {
                    id: "always".into(),
                    label: loc(locale, "始终允许", "始終允許", "Always").into(),
                    tone: 0,
                },
                shell_island_core::AgentApprovalChoice {
                    id: "deny".into(),
                    label: loc(locale, "拒绝", "拒絕", "Deny").into(),
                    tone: 2,
                },
            ],
            can_focus_terminal: true,
            created_unix_secs: 1_766_383_010,
        }],
        terminal_notices: vec![shell_island_core::TerminalCommandNotice {
            notice_id: "demo-cmd-1".into(),
            shell: "powershell".into(),
            command: "cargo gc build --release".into(),
            exit_code: 0,
            duration_secs: 42,
            target_hwnd: 0,
            finished_unix_secs: 1_766_383_005,
        }],
        hook_status: shell_island_core::AgentHookInstallStatus {
            bridge_available: true,
            claude_installed: true,
            codex_installed: false,
            opencode_installed: false,
            powershell_installed: true,
            bash_installed: false,
            last_message: String::new(),
        },
        refreshing: false,
    }
}

fn demo_perf_snapshot(locale: UiLocale) -> SysPerfSnapshot {
    const GIB: u64 = 1024 * 1024 * 1024;
    SysPerfSnapshot {
        active_subtab: 0,
        cpu_percent: 22.4,
        gpu_percent: 31.0,
        gpu_vram_text: "3.4 / 12 GB".into(),
        memory_percent: 48.0,
        memory_text: "15.4 / 32 GB".into(),
        disk_percent: 14.0,
        disk_io_text: "84 MB/s".into(),
        down_kbps: 14_848.0,
        up_kbps: 2_355.0,
        top_processes: vec![
            TopProcessEntry { pid: 4120, name: "shell-app.exe".into(), cpu_percent: 4.2, memory_mb: 186 },
            TopProcessEntry { pid: 8824, name: "rust-analyzer.exe".into(), cpu_percent: 11.6, memory_mb: 1420 },
            TopProcessEntry { pid: 5312, name: "Code.exe".into(), cpu_percent: 3.1, memory_mb: 640 },
        ],
        dev_ports: vec![
            ListeningPortEntry { protocol: "TCP".into(), port: 3000, pid: 9120, process_name: "node.exe".into() },
            ListeningPortEntry { protocol: "TCP".into(), port: 5173, pid: 9410, process_name: "vite".into() },
            ListeningPortEntry { protocol: "TCP".into(), port: 8080, pid: 7742, process_name: "api-server".into() },
        ],
        proxy: NetworkProxySummary {
            tun_active: true,
            proxy_label: "Clash TUN".into(),
            exit_region: "Tokyo".into(),
            latency_ms: Some(38),
            network_name: "Office-WiFi-5G".into(),
            public_ip: "198.51.100.88".into(),
            ip_location: loc(locale, "日本 · 东京", "日本 · 東京", "Tokyo, JP").into(),
        },
        cpu_model: "Core Ultra 9 285K".into(),
        cpu_kernel_percent: 5.4,
        cpu_freq_ghz: Some(4.85),
        cpu_temp_c: Some(54.0),
        cpu_power_w: Some(38.0),
        cpu_p_cores: 8,
        cpu_e_cores: 16,
        cpu_logical_cores: 24,
        cpu_peak_core_index: 2,
        cpu_peak_core_percent: 46.2,
        cpu_history: vec![18.0, 21.0, 19.5, 26.0, 31.2, 24.8, 20.5, 22.4, 25.0, 22.4],
        cpu_kernel_history: vec![4.2, 5.0, 4.8, 6.1, 7.2, 5.5, 4.9, 5.1, 5.8, 5.4],
        mem_used_bytes: 15_400_000_000,
        mem_total_bytes: 32 * GIB,
        mem_cached_bytes: 7 * GIB,
        mem_compressed_bytes: 1_800_000_000,
        mem_committed_bytes: 19 * GIB,
        mem_commit_limit_bytes: 36 * GIB,
        mem_speed_mhz: Some(6000),
        mem_pressure: 0,
        mem_history: vec![45.0, 46.2, 47.0, 47.5, 48.1, 47.8, 48.0, 48.3, 47.9, 48.0],
        gpu_name: "RTX 4070 Super".into(),
        gpu_engine_3d_percent: 28.0,
        gpu_engine_video_percent: 6.0,
        gpu_engine_copy_percent: 4.0,
        gpu_temp_c: Some(49.0),
        gpu_power_w: Some(62.0),
        gpu_vram_used_bytes: 3_650_000_000,
        gpu_vram_budget_bytes: 12 * GIB,
        gpu_shared_vram_used_bytes: 512 * 1024 * 1024,
        gpu_history: vec![22.0, 25.0, 29.0, 34.0, 38.0, 33.0, 29.5, 31.0, 32.0, 31.0],
        disk_read_bps: 64 * 1024 * 1024,
        disk_write_bps: 20 * 1024 * 1024,
        disk_drive_count: 2,
        disk_primary_name: "NVMe0 · Samsung 990 Pro".into(),
        disk_primary_active_percent: 14.0,
        disk_primary_temp_c: Some(41.0),
        disk_primary_wear_percent: Some(3),
        disk_primary_avg_latency_ms: 0.4,
        disk_read_history: vec![32.0, 48.0, 72.0, 56.0, 44.0, 61.0, 78.0, 68.0, 58.0, 64.0],
        disk_write_history: vec![12.0, 18.0, 25.0, 19.0, 14.0, 22.0, 29.0, 24.0, 18.0, 20.0],
    }
}

fn demo_devices_snapshot(
    locale: UiLocale,
    cfg: &GalleryIslandSettings,
) -> SenseDevicesSnapshot {
    let threshold = cfg.wireless_low_battery_threshold.clamp(5, 50) as u8;
    let mk_dev = |id: &str, name: &str, cat: &str, transport: WirelessTransport, pct: u8, pin: bool| {
        WirelessDeviceEntry {
            device_id: id.into(),
            name: name.into(),
            category: cat.into(),
            transport,
            connected: true,
            battery_percent: Some(pct),
            low_battery: pct <= threshold,
            pin_on_resident_bar: pin,
        }
    };
    let mut im_unreads = Vec::new();
    if cfg.im_enable_wechat {
        im_unreads.push(ImUnreadEntry {
            id: "im_wx".into(),
            app: ImAppKind::WeChat,
            account_label: loc(locale, "微信", "微信", "WeChat").into(),
            unread_count: 3,
            target_hwnd: 0,
            preview_text: cfg.im_show_preview.then(|| {
                loc(locale, "林默：已更新玻璃规范…", "林默：已更新玻璃規範…", "Alex: Updated the glass spec...").into()
            }),
        });
    }
    if cfg.im_enable_qq {
        im_unreads.push(ImUnreadEntry {
            id: "im_qq".into(),
            app: ImAppKind::Qq,
            account_label: "QQ".into(),
            unread_count: 1,
            target_hwnd: 0,
            preview_text: cfg.im_show_preview.then(|| {
                loc(locale, "产品群：新版本已打包", "產品群：新版本已封裝", "Product: Build is ready").into()
            }),
        });
    }
    if cfg.im_enable_feishu {
        im_unreads.push(ImUnreadEntry {
            id: "im_fs".into(),
            app: ImAppKind::Feishu,
            account_label: loc(locale, "飞书", "飛書", "Feishu").into(),
            unread_count: 2,
            target_hwnd: 0,
            preview_text: cfg.im_show_preview.then(|| {
                loc(locale, "视觉评审 15 分钟后开始", "視覺評審 15 分鐘後開始", "Design Sync starts in 15m").into()
            }),
        });
    }
    if cfg.im_enable_wecom {
        im_unreads.push(ImUnreadEntry {
            id: "im_wc".into(),
            app: ImAppKind::WeCom,
            account_label: loc(locale, "企业微信", "企業微信", "WeCom").into(),
            unread_count: 1,
            target_hwnd: 0,
            preview_text: cfg.im_show_preview.then(|| {
                loc(locale, "周会纪要已同步", "週會紀要已同步", "Weekly notes synced").into()
            }),
        });
    }
    if cfg.im_enable_dingtalk {
        im_unreads.push(ImUnreadEntry {
            id: "im_dt".into(),
            app: ImAppKind::DingTalk,
            account_label: loc(locale, "钉钉", "釘釘", "DingTalk").into(),
            unread_count: 1,
            target_hwnd: 0,
            preview_text: cfg.im_show_preview.then(|| {
                loc(locale, "考勤提醒：下午好", "考勤提醒：午安", "Check-in reminder").into()
            }),
        });
    }
    SenseDevicesSnapshot {
        active_subtab: 0,
        messages_subtab: 0,
        wireless_devices: vec![
            mk_dev("bt_airpods", "AirPods Pro 2", loc(locale, "耳机", "耳機", "Audio"), WirelessTransport::Bluetooth, 86, true),
            mk_dev("bt_mouse", "MX Master 3S", loc(locale, "鼠标", "滑鼠", "Mouse"), WirelessTransport::Receiver24Ghz, 18, true),
            mk_dev("bt_kb", "Keychron Q1 Pro", loc(locale, "键盘", "鍵盤", "Keyboard"), WirelessTransport::Bluetooth, 62, false),
        ],
        im_unreads,
        privacy: PrivacyIndicatorState {
            camera_active: false,
            camera_process: None,
            mic_active: true,
            mic_process: Some("Feishu.exe".into()),
            screen_share_active: false,
            screen_share_process: None,
        },
        caps_lock_on: false,
        ime_label: loc(locale, "中", "中", "EN").into(),
    }
}

/// Builds a realistic localized [`IslandHubSnapshot`] populated with all 14 v3 module domains.
pub fn demo_island_hub_snapshot(locale: UiLocale) -> IslandHubSnapshot {
    let default_cfg = GalleryIslandSettings::default();
    IslandHubSnapshot {
        shelf: demo_shelf_snapshot(locale),
        mail: demo_mail_snapshot(locale),
        daily: demo_daily_snapshot(locale),
        ai: demo_ai_snapshot(locale),
        perf: demo_perf_snapshot(locale),
        devices: demo_devices_snapshot(locale, &default_cfg),
        live_activities: vec![LiveActivityEntry {
            task_id: "la1".into(),
            kind: LiveActivityKind::Archive,
            title: "NanoArchive".into(),
            detail: "release-v3.7z".into(),
            progress_01: 0.72,
            cancellable: true,
        }],
        audio_sessions: vec![
            shell_island_core::AudioAppSessionEntry {
                group_id: 1,
                name: "Spotify".into(),
                volume_01: 0.78,
                muted: false,
                active: true,
                is_current_media: true,
            },
            shell_island_core::AudioAppSessionEntry {
                group_id: 2,
                name: "Chrome".into(),
                volume_01: 0.45,
                muted: false,
                active: true,
                is_current_media: false,
            },
        ],
        active_alert: None,
        clock_text: "14:28".into(),
        lunar_short: loc(locale, "冬月十三", "冬月十三", "Nov 13").into(),
        weather_text: loc(locale, "23° 晴", "23° 晴", "23° Clear").into(),
        focus_remaining_text: "24:59".into(),
        album_accent_rgb: Some([104, 146, 255]),
    }
}

/// Populates `island.hub` with realistic localized NanoIsland v3 demo data (usable from crates
/// like `macos-kit-studio` without requiring a direct dependency on `shell-island-core`).
pub fn populate_demo_island_hub(island: &mut NanoIslandState, locale: UiLocale) {
    island.set_hub_snapshot(demo_island_hub_snapshot(locale));
}

fn sample_media(
    locale: UiLocale,
    playing: bool,
    cfg: &GalleryIslandSettings,
) -> IslandMediaActivity {
    let has_synced = cfg.media_online_lyrics;
    IslandMediaActivity {
        playing,
        title: loc(locale, "午夜霓虹 · Midnight City", "午夜霓虹 · Midnight City", "Midnight City").into(),
        artist: "M83".into(),
        album: loc(locale, "液态玻璃原声", "液態玻璃原聲", "Hurry Up, We're Dreaming").into(),
        lyric_prev_line: if has_synced {
            loc(locale, "海风轻抚过午夜的高架桥", "海風輕撫過午夜的高架橋", "Waiting in a car, waiting for a ride").into()
        } else {
            String::new()
        },
        lyric_line: if has_synced {
            loc(
                locale,
                "霓虹沿着海岸线缓缓流淌，光影交错",
                "霓虹沿著海岸線緩緩流淌，光影交錯",
                "The city is my church, it wraps me in its blinding twilight",
            )
            .into()
        } else {
            String::new()
        },
        lyric_next_line: if has_synced {
            loc(locale, "沉入星辰与城市脉搏的回响", "沉入星辰與城市脈搏的迴響", "Looking at the sky, neon lights glowing").into()
        } else {
            String::new()
        },
        lyric_loading: false,
        lyric_error: None,
        lyric_has_synced: has_synced,
        progress_01: 0.44,
        elapsed_secs: 106,
        duration_secs: 243,
        thumbnail: None,
        audio_levels: [0.48, 0.88, 0.64, 0.76],
        volume_01: 0.72,
        muted: false,
        source_label: media_source_label(cfg.media_source_mode, locale).into(),
    }
}

fn plugin_card(id: &str, title: &str, summary: &str, accent_rgb: [u8; 3]) -> IslandPluginCard {
    IslandPluginCard {
        widget_id: id.into(),
        title: title.into(),
        summary: summary.into(),
        accent_rgb,
        tree_compact: None,
        tree_expanded: None,
        tree_vertical: None,
        tree_detached: None,
    }
}

fn sample_mounted_cards(locale: UiLocale, mounted: &[String]) -> Vec<IslandPluginCard> {
    mounted
        .iter()
        .filter_map(|id| match id.as_str() {
            "focus_pomodoro" => Some(plugin_card(
                id,
                loc(locale, "番茄钟", "番茄鐘", "Pomodoro"),
                loc(locale, "专注计时 · 剩余 24:59", "專注計時 · 剩餘 24:59", "Focus · 24:59 remaining"),
                [255, 159, 10],
            )),
            "weather_air" => Some(plugin_card(
                id,
                loc(locale, "天气", "天氣", "Weather"),
                loc(locale, "晴朗 23° · 空气优", "晴朗 23° · 空氣優", "Clear 23° · AQI 24"),
                [56, 189, 248],
            )),
            "system_pulse" => Some(plugin_card(
                id,
                loc(locale, "性能", "效能", "Pulse"),
                loc(locale, "处理器 18% · 内存 46%", "處理器 18% · 記憶體 46%", "CPU 18% · Memory 46%"),
                [48, 209, 88],
            )),
            _ => None,
        })
        .collect()
}

fn compute_detached_preview_rect(
    dock: IslandDockMode,
    main_rect: [f32; 4],
    canvas: (f32, f32),
    gap_dip: f32,
) -> [f32; 4] {
    let (det_w, det_h, gap) = (160.0_f32, 44.0_f32, gap_dip.clamp(0.0, 96.0));
    let [mx, my, mw, mh] = main_rect;
    let cx = (mx + (mw - det_w) * 0.5).clamp(8.0, (canvas.0 - det_w - 8.0).max(8.0));
    let cy = (my + (mh - det_h) * 0.5).clamp(4.0, (canvas.1 - det_h - 4.0).max(4.0));
    let (x, y) = match dock {
        IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => {
            (cx, (my + mh + gap).min((canvas.1 - det_h - 4.0).max(4.0)))
        }
        IslandDockMode::BottomEdge => (cx, (my - gap - det_h).max(4.0)),
        IslandDockMode::LeftVertical => ((mx + mw + gap).min((canvas.0 - det_w - 8.0).max(8.0)), cy),
        IslandDockMode::RightVertical => ((mx - gap - det_w).max(8.0), cy),
    };
    [x, y, det_w, det_h]
}

fn force_preview_page_visible(v2: &mut NanoIslandV2Config, page_id: &str) {
    match page_id {
        ISLAND_PAGE_CALENDAR => v2.enable_calendar = true,
        ISLAND_PAGE_TODOS => v2.enable_todos = true,
        ISLAND_PAGE_HEALTH => v2.enable_health = true,
        ISLAND_PAGE_SHELF => v2.enable_shelf = true,
        ISLAND_PAGE_CLIPBOARD => v2.enable_clipboard = true,
        ISLAND_PAGE_MAIL => v2.enable_mail = true,
        ISLAND_PAGE_AI_QUOTA => v2.enable_ai_quota = true,
        ISLAND_PAGE_AI_AGENTS => v2.enable_ai_agents = true,
        ISLAND_PAGE_PERFORMANCE => v2.enable_performance = true,
        ISLAND_PAGE_DEVICES => v2.enable_devices = true,
        ISLAND_PAGE_NETWORK => v2.enable_network = true,
        ISLAND_PAGE_MESSAGES => v2.enable_messages = true,
        ISLAND_PAGE_PRIVACY => v2.enable_privacy = true,
        _ => {}
    }
}

pub(super) fn build_preview_island_state(s: &Gallery, canvas_size: (f32, f32)) -> NanoIslandState {
    let studio = &s.island_studio;
    let cfg = &studio.settings;
    let dock_mode = if studio.preview_mode == GalleryIslandPreviewMode::Vertical {
        IslandDockMode::LeftVertical
    } else {
        IslandDockMode::TopMenubarFusion
    };
    let preview_scale = ((canvas_size.0 / 460.0) * 100.0).round().clamp(80.0, 100.0) as u32;
    let mut island = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::from_pref(cfg.shape_style),
        style_mode: IslandStyleMode::from_pref(cfg.style_mode),
        color_scheme: IslandColorScheme::from_pref(cfg.color_scheme),
        dock_mode,
        horizontal_align: IslandAlign::Center,
        scale_percent: preview_scale,
        expand_trigger: IslandExpandTrigger::from_pref(cfg.expand_trigger),
        hover_expand_delay_ms: cfg.hover_expand_delay_ms.clamp(100, 800),
        wheel_switch_enabled: cfg.wheel_switch_enabled,
        auto_hide: false,
        auto_hide_delay_secs: cfg.auto_hide_delay_secs.clamp(2, 30),
        hide_in_fullscreen: cfg.hide_in_fullscreen,
        hide_when_maximized: cfg.hide_when_maximized,
        enable_liquid_bridge: cfg.enable_liquid_bridge,
        show_media_lyrics: cfg.show_media_lyrics,
        show_network_speed: cfg.show_network_speed,
        show_system_hud: cfg.show_system_hud,
        media_source_mode: cfg.media_source_mode,
        media_lyric_font_size: cfg.media_lyric_font_size.clamp(10, 18),
        media_lyric_offset_ms: cfg.media_lyric_offset_ms.clamp(-5000, 5000),
        media_online_lyrics: cfg.media_online_lyrics,
    });
    island.v2 = cfg.to_v2_config();
    island.enabled_catalog_cards = Vec::new();
    island.actually_flush = true;
    island.blur_percent = s.blur_percent;
    island.oled_shift_dip = if cfg.oled_pixel_shift {
        compute_oled_shift_dip(2, !dock_mode.is_vertical())
    } else {
        (0.0, 0.0)
    };
    island.locale = s.locale;
    island.dark_mode = s.dark;
    island.reduce_transparency = s.reduced;
    island.canvas_size_dip = canvas_size;
    island.media = Some(sample_media(s.locale, studio.preview_media_playing, cfg));
    island.network = Some(IslandNetworkActivity {
        down_kbps: 14_848.0,
        up_kbps: 2_355.0,
    });
    island.mounted_cards = sample_mounted_cards(s.locale, &cfg.mounted_plugins);
    island.waveform_phase = studio.preview_waveform_phase;

    let mut hub = demo_island_hub_snapshot(s.locale);
    hub.mail.filter = match studio.preview_subtabs.mail_filter {
        1 => MailFilterMode::Unread,
        2 => MailFilterMode::Trash,
        _ => MailFilterMode::All,
    };
    hub.mail.otp_enabled = cfg.mail_otp_enabled;
    hub.mail.otp_only_notify = cfg.mail_otp_only_notify;
    hub.mail.sync_actions_to_server = cfg.mail_sync_to_server;
    if let Some(otp) = &mut hub.mail.active_otp {
        otp.auto_hide_remaining_secs = cfg.mail_otp_auto_hide_secs;
    }
    hub.daily.calendar_view_mode = studio.preview_subtabs.calendar_view_mode.min(1);
    hub.daily.todo_sort_mode = studio.preview_subtabs.todo_sort_mode.min(1);
    hub.daily.health_kind = studio.preview_subtabs.health_kind;
    hub.daily.remind_before_mins = cfg.daily_remind_before_mins;
    hub.daily.health.water_goal_ml = cfg.health_water_goal_ml;
    hub.daily.health.water_cup_ml = cfg.health_water_cup_ml;
    hub.daily.health.next_sedentary_mins = cfg.health_sedentary_mins;
    hub.daily.health.next_eye_care_mins = cfg.health_eye_care_mins;
    hub.perf.active_subtab = studio.preview_subtabs.perf_tab.min(1);
    hub.devices = demo_devices_snapshot(s.locale, cfg);
    island.set_hub_snapshot(hub);

    let active_page = studio.active_preview_page_id();
    force_preview_page_visible(&mut island.v2, &active_page);
    island.active_tab_widget_id = Some(active_page.clone());

    match studio.preview_mode {
        GalleryIslandPreviewMode::LiquidBridge => {
            island.phase = IslandPhase::Compact;
            island.expand_progress.snap(0.0);
            let main_rect = island.current_capsule_rect_dip(canvas_size.0, canvas_size.1);
            let gap = studio.preview_bridge_spring.value().clamp(0.0, 96.0);
            let det_rect = compute_detached_preview_rect(dock_mode, main_rect, canvas_size, gap);
            island.begin_detach_drag(active_page, det_rect);
            if gap > ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
                island.phase = IslandPhase::DraggingDetach;
            }
            island.update_bridge_proximity(det_rect, gap);
            island.bridge_opacity.snap(1.0);
        }
        GalleryIslandPreviewMode::Expanded
        | GalleryIslandPreviewMode::Compact
        | GalleryIslandPreviewMode::Vertical => {
            let expand_t = studio.preview_expand_spring.value().clamp(0.0, 1.0);
            island.expand_progress.snap(expand_t);
            island.phase = if expand_t > 0.35
                || studio.preview_mode == GalleryIslandPreviewMode::Expanded
            {
                IslandPhase::Expanded
            } else {
                IslandPhase::Compact
            };
            island.show_lyrics_panel = false;
        }
    }
    island
}

/// Builds a settled expanded [`NanoIslandState`] populated with live/sample data for rendering
/// standalone full component cards via [`crate::island::render_island_full_card`].
pub(super) fn build_full_card_island_state(s: &Gallery, card_w: f32) -> NanoIslandState {
    let mut island = build_preview_island_state(s, (card_w.max(320.0), 232.0));
    island.config.shape_style = IslandShapeStyle::Capsule;
    island.config.dock_mode = IslandDockMode::TopFloating;
    island.phase = IslandPhase::Expanded;
    island.expand_progress.snap(1.0);
    island.show_lyrics_panel = false;
    island
}

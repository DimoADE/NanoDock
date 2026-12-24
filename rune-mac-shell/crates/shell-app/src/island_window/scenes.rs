//! Deterministic headless `--snap` scenes for `--window nano-island --scene <name>`.

use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiHubSnapshot, AiProviderKind, AiQuotaBar,
    AiQuotaEntry, CalendarEvent, CalendarProviderKind, ClipboardItem, ClipboardKind,
    DailyHealthSnapshot, HealthKind, HealthState, ImAppKind, ImUnreadEntry, IslandAlertBanner,
    IslandAlertKind, IslandHubSnapshot, ListeningPortEntry, LiveActivityEntry, LiveActivityKind,
    LunarInfo, MailFilterMode, MailSnapshot, NetworkProxySummary, OtpCard, PrivacyIndicatorState,
    SenseDevicesSnapshot, ShelfClipSnapshot, ShelfFileEntry, ShelfSubTab, SysPerfSnapshot,
    TodoItem, TodoRepeatRule, TopProcessEntry, WirelessDeviceEntry, WirelessTransport,
};
use shell_ui::UiLocale;
use shell_ui::island::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_W_DIP, ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA,
    ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD, ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH,
    ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK,
    ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF, ISLAND_PAGE_TODOS,
    IslandColorScheme, IslandDockMode, IslandMediaActivity, IslandNetworkActivity, IslandPhase,
    IslandPluginCard, IslandShapeStyle, IslandStyleMode, NanoIslandConfig, NanoIslandState,
    NanoIslandV2Config,
};

use crate::startup::StartupLaunchConfig;

pub(crate) type IslandSceneEntry = (&'static str, fn(&mut NanoIslandState));

pub(crate) const ISLAND_COMPACT_SCENE_SIZE_DIP: (f32, f32) = (640.0, 64.0);
pub(crate) const ISLAND_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (392.0, 224.0);
pub(crate) const ISLAND_V2_EXPANDED_SCENE_SIZE_DIP: (f32, f32) = (580.0, 286.0);
pub(crate) const ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP: (f32, f32) = (580.0, 360.0);
pub(crate) const ISLAND_VERTICAL_SCENE_SIZE_DIP: (f32, f32) = (76.0, 212.0);
pub(crate) const ISLAND_BRIDGE_SCENE_SIZE_DIP: (f32, f32) = (440.0, 200.0);

fn sample_media() -> IslandMediaActivity {
    IslandMediaActivity {
        playing: true,
        title: "Midnight Rain".to_owned(),
        artist: "Liquid Waves".to_owned(),
        album: "Tahoe Sessions".to_owned(),
        lyric_line: "晚风拂过海面，玻璃微光闪烁".to_owned(),
        lyric_prev_line: "城市灯火在夜色中渐渐安静".to_owned(),
        lyric_next_line: "每一次呼吸都与节拍共振".to_owned(),
        lyric_prev_lines: vec![
            "雨滴敲打着午夜的窗棂".to_owned(),
            "城市灯火在夜色中渐渐安静".to_owned(),
        ],
        lyric_next_lines: vec![
            "每一次呼吸都与节拍共振".to_owned(),
            "直到天明前最后一缕余韵".to_owned(),
        ],
        lyric_loading: false,
        lyric_error: None,
        lyric_has_synced: true,
        progress_01: 0.42,
        elapsed_secs: 98,
        duration_secs: 234,
        thumbnail: None,
        audio_levels: [0.58, 0.92, 0.72, 0.46],
        volume_01: 0.72,
        muted: false,
        source_label: "网易云音乐".to_owned(),
    }
}

fn sample_network() -> IslandNetworkActivity {
    IslandNetworkActivity {
        down_kbps: 14_848.0,
        up_kbps: 2_355.0,
    }
}

fn sample_cards() -> Vec<IslandPluginCard> {
    vec![
        IslandPluginCard {
            widget_id: "focus_pomodoro".to_owned(),
            title: "番茄钟".to_owned(),
            summary: "24:18 专注中".to_owned(),
            accent_rgb: [255, 69, 58],
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        },
        IslandPluginCard {
            widget_id: "weather_air".to_owned(),
            title: "天气".to_owned(),
            summary: "22° 晴朗 · 空气优".to_owned(),
            accent_rgb: [90, 200, 250],
            tree_compact: None,
            tree_expanded: None,
            tree_vertical: None,
            tree_detached: None,
        },
    ]
}

fn configure_base_scene(
    s: &mut NanoIslandState,
    dark: bool,
    rt: bool,
    style: IslandStyleMode,
    dock_mode: IslandDockMode,
    canvas: (f32, f32),
) {
    s.config = NanoIslandConfig {
        style_mode: style,
        dock_mode,
        enable_liquid_bridge: true,
        show_media_lyrics: true,
        show_network_speed: true,
        show_system_hud: true,
        ..NanoIslandConfig::default()
    };
    s.locale = UiLocale::ZhCn;
    s.dark_mode = dark;
    s.reduce_transparency = rt;
    s.reduce_motion = true;
    s.canvas_size_dip = canvas;
    s.set_media(Some(sample_media()));
    s.network = Some(sample_network());
    s.mounted_cards = sample_cards();
    s.waveform_phase = 0.8;
    s.bridge_drag = None;
    s.system_hud = None;
    s.phase = IslandPhase::Compact;
    s.expand_progress.snap(0.0);
    s.edge_reveal.snap(1.0);
    s.bridge_opacity.snap(0.0);
    s.sync_compact_width_target(true);
}

fn compact_scene(s: &mut NanoIslandState, dark: bool, rt: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        rt,
        style,
        IslandDockMode::TopFloating,
        ISLAND_COMPACT_SCENE_SIZE_DIP,
    );
    s.set_v2_config(NanoIslandV2Config::all_enabled());
    s.set_hub_snapshot(sample_v2_hub_snapshot());
    s.sync_compact_width_target(true);
}

fn notch_compact_scene(s: &mut NanoIslandState, dark: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        false,
        style,
        IslandDockMode::TopFloating,
        (300.0, 64.0),
    );
    s.config.shape_style = IslandShapeStyle::EdgeNotch;
}

fn expanded_scene(s: &mut NanoIslandState, dark: bool, rt: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        rt,
        style,
        IslandDockMode::TopFloating,
        ISLAND_EXPANDED_SCENE_SIZE_DIP,
    );
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
    s.show_lyrics_panel = true;
}

fn vertical_scene(s: &mut NanoIslandState, dark: bool) {
    configure_base_scene(
        s,
        dark,
        false,
        IslandStyleMode::LiquidGlass,
        IslandDockMode::LeftVertical,
        ISLAND_VERTICAL_SCENE_SIZE_DIP,
    );
}

fn bridge_scene(s: &mut NanoIslandState, dark: bool, rt: bool, style: IslandStyleMode) {
    configure_base_scene(
        s,
        dark,
        rt,
        style,
        IslandDockMode::TopFloating,
        ISLAND_BRIDGE_SCENE_SIZE_DIP,
    );
    s.reduce_motion = false;
    let main_rect = s.current_capsule_rect_dip(
        ISLAND_BRIDGE_SCENE_SIZE_DIP.0,
        ISLAND_BRIDGE_SCENE_SIZE_DIP.1,
    );
    let detached_rect = [
        main_rect[0] + (main_rect[2] - ISLAND_DETACHED_W_DIP) * 0.5 + 32.0,
        main_rect[1] + main_rect[3] + 24.0,
        ISLAND_DETACHED_W_DIP,
        ISLAND_DETACHED_H_DIP,
    ];
    s.begin_detach_drag("focus_pomodoro".to_owned(), detached_rect);
    s.update_bridge_proximity(detached_rect, 24.0);
    s.bridge_opacity.snap(1.0);
}

fn sample_v2_shelf() -> ShelfClipSnapshot {
    ShelfClipSnapshot {
        active_tab: ShelfSubTab::Shelf,
        files: vec![
            ShelfFileEntry {
                id: "f1".to_owned(),
                path: "C:\\Users\\Demo\\Desktop\\NanoDock_Spec.pdf".to_owned(),
                display_name: "NanoDock_Spec.pdf".to_owned(),
                extension: "pdf".to_owned(),
                is_dir: false,
                is_image: false,
                size_bytes: 2_458_000,
                added_unix_secs: 1_766_380_000,
            },
            ShelfFileEntry {
                id: "f2".to_owned(),
                path: "C:\\Users\\Demo\\Pictures\\Tahoe_Preview.png".to_owned(),
                display_name: "Tahoe_Preview.png".to_owned(),
                extension: "png".to_owned(),
                is_dir: false,
                is_image: true,
                size_bytes: 912_400,
                added_unix_secs: 1_766_380_120,
            },
        ],
        clipboard_items: vec![ClipboardItem {
            id: "c1".to_owned(),
            kind: ClipboardKind::Text,
            preview: "cargo gc test -p shell-app --test architecture_lints".to_owned(),
            payload: "cargo gc test -p shell-app --test architecture_lints".to_owned(),
            source_app: "WindowsTerminal".to_owned(),
            pinned: true,
            captured_unix_secs: 1_766_380_200,
        }],
        clipboard_enabled: true,
        last_feedback: Some("已暂存 2 项文件".to_owned()),
    }
}

fn sample_v2_mail() -> MailSnapshot {
    MailSnapshot {
        connected_accounts: 2,
        unread_count: 3,
        filter: MailFilterMode::All,
        active_otp: Some(OtpCard {
            mail_id: "m1".to_owned(),
            account_id: "qq".to_owned(),
            code: "482910".to_owned(),
            sender: "GitHub".to_owned(),
            subject: "验证码 482910 - 登录确认".to_owned(),
            received_unix_secs: 1_766_380_240,
            auto_hide_remaining_secs: 45,
            masked: false,
        }),
        messages: Vec::new(),
        selected_detail: None,
        sync_actions_to_server: false,
        otp_enabled: true,
        otp_only_notify: false,
        last_sync_status: "已同步 2 个邮箱".to_owned(),
    }
}

fn sample_v2_daily() -> DailyHealthSnapshot {
    DailyHealthSnapshot {
        selected_year: 2026,
        selected_month: 12,
        selected_day: 22,
        active_subtab: 0,
        calendar_view_mode: 0,
        todo_sort_mode: 0,
        health_kind: HealthKind::Water,
        lunar: LunarInfo {
            month_day_text: "冬月十四".to_owned(),
            solar_term: Some("冬至".to_owned()),
            festival: None,
        },
        days_with_events: vec![22, 24, 28],
        day_events: vec![CalendarEvent {
            id: "ev1".to_owned(),
            dedup_key: "ev1".to_owned(),
            source: CalendarProviderKind::Feishu,
            source_label: "飞书日历".to_owned(),
            title: "NanoIsland v2 视觉验收".to_owned(),
            location: "线上会议室".to_owned(),
            start_unix_secs: 1_766_383_200,
            end_unix_secs: 1_766_386_800,
            all_day: false,
            accent_rgb: [51, 112, 255],
            meeting_url: Some("https://vc.feishu.cn/j/123456".to_owned()),
            ignored: false,
        }],
        selected_event_id: Some("ev1".to_owned()),
        todos: vec![TodoItem {
            id: "t1".to_owned(),
            title: "完成 NanoIsland v2 视觉回归截图".to_owned(),
            completed: false,
            repeat: TodoRepeatRule::Daily,
            remind_at_unix_secs: None,
            source_tag: "local".to_owned(),
        }],
        health: HealthState {
            water_drank_ml: 1250,
            water_goal_ml: 2000,
            water_cup_ml: 250,
            water_records_today: vec![250, 250, 250, 250, 250],
            next_water_mins: 28,
            next_sedentary_mins: 19,
            next_eye_care_mins: 12,
            focus_dnd_active: true,
        },
        sync_status: "已同步飞书日历".to_owned(),
        remind_before_mins: 15,
        tz_offset_secs: Some(8 * 3600),
    }
}

fn sample_v2_ai() -> AiHubSnapshot {
    AiHubSnapshot {
        active_subtab: 0,
        quotas: vec![AiQuotaEntry {
            account_id: "auto:antigravity".to_owned(),
            provider: AiProviderKind::Antigravity,
            label: "Antigravity".to_owned(),
            accent_rgb: AiProviderKind::Antigravity.default_accent_rgb(),
            pin_on_resident_bar: true,
            primary_remaining_01: Some(0.98),
            primary_text: "5h 剩余 98%".to_owned(),
            secondary_text: String::new(),
            reset_countdown_text: "4h50m 重置".to_owned(),
            quota_bars: vec![
                AiQuotaBar {
                    label: "Gemini 5h".to_owned(),
                    remaining_01: 0.98,
                    percent_text: "98%".to_owned(),
                    reset_countdown_text: "4h50m 重置".to_owned(),
                    accent_rgb: Some(AiProviderKind::Gemini.default_accent_rgb()),
                },
                AiQuotaBar {
                    label: "Gemini 1 week".to_owned(),
                    remaining_01: 0.61,
                    percent_text: "61%".to_owned(),
                    reset_countdown_text: "4d9h 重置".to_owned(),
                    accent_rgb: Some(AiProviderKind::Gemini.default_accent_rgb()),
                },
                AiQuotaBar {
                    label: "Claude & GPT 5h".to_owned(),
                    remaining_01: 0.86,
                    percent_text: "86%".to_owned(),
                    reset_countdown_text: "3h12m 重置".to_owned(),
                    accent_rgb: Some(AiProviderKind::Claude.default_accent_rgb()),
                },
                AiQuotaBar {
                    label: "Claude & GPT 1 week".to_owned(),
                    remaining_01: 0.54,
                    percent_text: "54%".to_owned(),
                    reset_countdown_text: "5d14h 重置".to_owned(),
                    accent_rgb: Some(AiProviderKind::Claude.default_accent_rgb()),
                },
            ],
            healthy: true,
            error_hint: None,
            updated_unix_secs: 1_766_380_300,
        }],
        agents: vec![AiAgentEntry {
            session_id: "ag1".to_owned(),
            kind: AiAgentKind::Antigravity,
            title: "Antigravity".to_owned(),
            workspace_name: "NanoDock".to_owned(),
            status: AiAgentStatus::Thinking,
            status_detail: "正在运行分析任务".to_owned(),
            target_hwnd: 12345,
            updated_unix_secs: 1_766_380_300,
        }],
        pending_approvals: vec![shell_island_core::AgentApprovalCard {
            moment_id: "snap-apr-1".to_owned(),
            session_id: "ag1".to_owned(),
            agent: AiAgentKind::ClaudeCode,
            kind: shell_island_core::AgentApprovalKind::Permission,
            workspace_name: "NanoDock".to_owned(),
            tool_name: "Bash".to_owned(),
            headline: "cargo gc test -p shell-island-ai".to_owned(),
            detail: "运行单元测试".to_owned(),
            body_preview: String::new(),
            choices: vec![
                shell_island_core::AgentApprovalChoice {
                    id: "allow".to_owned(),
                    label: "允许".to_owned(),
                    tone: 1,
                },
                shell_island_core::AgentApprovalChoice {
                    id: "always".to_owned(),
                    label: "始终允许".to_owned(),
                    tone: 0,
                },
                shell_island_core::AgentApprovalChoice {
                    id: "deny".to_owned(),
                    label: "拒绝".to_owned(),
                    tone: 2,
                },
            ],
            can_focus_terminal: true,
            created_unix_secs: 1_766_380_310,
        }],
        terminal_notices: vec![shell_island_core::TerminalCommandNotice {
            notice_id: "snap-cmd-1".to_owned(),
            shell: "powershell".to_owned(),
            command: "cargo gc build --release".to_owned(),
            exit_code: 0,
            duration_secs: 38,
            target_hwnd: 12345,
            finished_unix_secs: 1_766_380_305,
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

fn sample_v2_perf() -> SysPerfSnapshot {
    const GIB: u64 = 1024 * 1024 * 1024;
    SysPerfSnapshot {
        active_subtab: 0,
        cpu_percent: 24.5,
        gpu_percent: 16.0,
        gpu_vram_text: "3.2/12.0 GB".to_owned(),
        memory_percent: 58.0,
        memory_text: "18.6/32.0 GB".to_owned(),
        disk_percent: 8.0,
        disk_io_text: "R 42.0 / W 14.5 MB/s".to_owned(),
        down_kbps: 14_848.0,
        up_kbps: 2_355.0,
        top_processes: vec![TopProcessEntry {
            pid: 4210,
            name: "rust-analyzer.exe".to_owned(),
            cpu_percent: 11.4,
            memory_mb: 1_420,
        }],
        dev_ports: vec![ListeningPortEntry {
            protocol: "TCP".to_owned(),
            port: 5173,
            pid: 8820,
            process_name: "node.exe".to_owned(),
        }],
        proxy: NetworkProxySummary {
            tun_active: true,
            proxy_label: "Mihomo TUN".to_owned(),
            exit_region: "JP".to_owned(),
            latency_ms: Some(48),
            network_name: "Studio-5G".to_owned(),
            public_ip: "198.51.100.24".to_owned(),
            ip_location: "日本 · 东京".to_owned(),
        },
        cpu_model: "Core Ultra 9 285K".to_owned(),
        cpu_kernel_percent: 5.8,
        cpu_freq_ghz: Some(4.92),
        cpu_temp_c: Some(58.0),
        cpu_power_w: Some(42.0),
        cpu_p_cores: 8,
        cpu_e_cores: 16,
        cpu_logical_cores: 24,
        cpu_peak_core_index: 1,
        cpu_peak_core_percent: 52.4,
        cpu_history: vec![
            18.0, 21.5, 26.0, 24.0, 29.5, 34.0, 28.0, 23.0, 25.5, 22.0, 26.5, 24.5,
        ],
        cpu_kernel_history: vec![
            4.5, 5.2, 6.0, 5.4, 7.0, 8.2, 6.5, 5.0, 5.8, 5.1, 6.1, 5.8,
        ],
        mem_used_bytes: 19_970_000_000,
        mem_total_bytes: 32 * GIB,
        mem_cached_bytes: 6 * GIB,
        mem_compressed_bytes: 2_100_000_000,
        mem_committed_bytes: 22 * GIB,
        mem_commit_limit_bytes: 36 * GIB,
        mem_speed_mhz: Some(6000),
        mem_pressure: 0,
        mem_history: vec![
            54.0, 55.2, 55.8, 56.4, 57.0, 57.5, 58.2, 57.8, 57.9, 58.1, 57.7, 58.0,
        ],
        gpu_name: "RTX 4070 Super".to_owned(),
        gpu_engine_3d_percent: 15.0,
        gpu_engine_video_percent: 4.0,
        gpu_engine_copy_percent: 2.0,
        gpu_temp_c: Some(47.0),
        gpu_power_w: Some(46.0),
        gpu_vram_used_bytes: 3_435_000_000,
        gpu_vram_budget_bytes: 12 * GIB,
        gpu_shared_vram_used_bytes: 640 * 1024 * 1024,
        gpu_history: vec![
            12.0, 14.5, 19.0, 22.0, 18.5, 15.0, 17.5, 21.0, 18.0, 15.5, 16.5, 16.0,
        ],
        disk_read_bps: 44_040_192,
        disk_write_bps: 15_204_352,
        disk_drive_count: 2,
        disk_primary_name: "NVMe0 · 990 PRO".to_owned(),
        disk_primary_active_percent: 8.0,
        disk_primary_temp_c: Some(40.0),
        disk_primary_wear_percent: Some(2),
        disk_primary_avg_latency_ms: 0.3,
        disk_read_history: vec![
            18.0, 28.0, 46.0, 62.0, 38.0, 30.0, 44.0, 54.0, 48.0, 36.0, 40.0, 42.0,
        ],
        disk_write_history: vec![
            8.0, 12.0, 19.0, 24.0, 15.0, 11.0, 17.0, 21.0, 16.0, 13.0, 15.0, 14.5,
        ],
    }
}

fn sample_v2_devices() -> SenseDevicesSnapshot {
    SenseDevicesSnapshot {
        active_subtab: 0,
        messages_subtab: 0,
        wireless_devices: vec![WirelessDeviceEntry {
            device_id: "bt1".to_owned(),
            name: "AirPods Pro 2".to_owned(),
            category: "耳机".to_owned(),
            transport: WirelessTransport::Bluetooth,
            connected: true,
            battery_percent: Some(85),
            low_battery: false,
            pin_on_resident_bar: true,
        }],
        im_unreads: vec![
            ImUnreadEntry {
                id: "im1".to_owned(),
                app: ImAppKind::WeChat,
                account_label: "微信".to_owned(),
                unread_count: 2,
                preview_text: None,
                target_hwnd: 0,
            },
            ImUnreadEntry {
                id: "im2".to_owned(),
                app: ImAppKind::Feishu,
                account_label: "飞书".to_owned(),
                unread_count: 3,
                preview_text: None,
                target_hwnd: 0,
            },
        ],
        privacy: PrivacyIndicatorState {
            camera_active: false,
            camera_process: None,
            mic_active: true,
            mic_process: Some("Feishu.exe".to_owned()),
            screen_share_active: false,
            screen_share_process: None,
        },
        caps_lock_on: false,
        ime_label: "中".to_owned(),
    }
}

fn sample_v2_hub_snapshot() -> IslandHubSnapshot {
    IslandHubSnapshot {
        shelf: sample_v2_shelf(),
        mail: sample_v2_mail(),
        daily: sample_v2_daily(),
        ai: sample_v2_ai(),
        perf: sample_v2_perf(),
        devices: sample_v2_devices(),
        live_activities: vec![LiveActivityEntry {
            task_id: "pack-1".to_owned(),
            kind: LiveActivityKind::Archive,
            title: "NanoDock_Release.zip".to_owned(),
            detail: "正在压缩 18/24 项".to_owned(),
            progress_01: 0.74,
            cancellable: true,
        }],
        audio_sessions: vec![
            shell_island_core::AudioAppSessionEntry {
                group_id: 1,
                name: "Spotify".to_owned(),
                volume_01: 0.80,
                muted: false,
                active: true,
                is_current_media: true,
            },
            shell_island_core::AudioAppSessionEntry {
                group_id: 2,
                name: "Chrome".to_owned(),
                volume_01: 0.45,
                muted: false,
                active: true,
                is_current_media: false,
            },
        ],
        active_alert: None,
        clock_text: "14:36".to_owned(),
        lunar_short: "冬至".to_owned(),
        weather_text: "22° 晴".to_owned(),
        focus_remaining_text: "24:18".to_owned(),
        album_accent_rgb: None,
    }
}

fn v2_expanded_scene(
    s: &mut NanoIslandState,
    dark: bool,
    style: IslandStyleMode,
    active_page: &'static str,
) {
    configure_base_scene(
        s,
        dark,
        false,
        style,
        IslandDockMode::TopFloating,
        ISLAND_V2_EXPANDED_SCENE_SIZE_DIP,
    );
    s.config.color_scheme = if dark {
        IslandColorScheme::Dark
    } else {
        IslandColorScheme::Light
    };
    let mut v2 = NanoIslandV2Config::all_enabled();
    v2.show_resident_lunar = true;
    s.set_v2_config(v2);
    s.set_hub_snapshot(sample_v2_hub_snapshot());
    s.sync_compact_width_target(true);
    s.active_tab_widget_id = Some(active_page.to_owned());
    s.phase = IslandPhase::Expanded;
    s.expand_progress.snap(1.0);
}

fn v2_agent_alert_scene(
    s: &mut NanoIslandState,
    dark: bool,
    rt: bool,
    style: IslandStyleMode,
    hovered: bool,
) {
    v2_expanded_scene(s, dark, style, ISLAND_PAGE_AI_AGENTS);
    s.reduce_transparency = rt;
    s.canvas_size_dip = ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP;
    s.hub.ai.active_subtab = 1;
    s.hub.active_alert = Some(IslandAlertBanner {
        id: "agent-done-scene".to_owned(),
        kind: IslandAlertKind::AiAgentDone,
        title: "Claude Code 已完成".to_owned(),
        body: "NanoDock · 重构与全部测试通过".to_owned(),
        action_label: Some("回到页面".to_owned()),
        action_payload: Some("focus_hwnd:12345".to_owned()),
        ttl_secs: 10,
    });
    s.alert_hovered = hovered;
}

/// All deterministic headless `--snap` scenes for window `"nano-island"` covering
/// Liquid Glass, Frosted Glass, Classic (Light & Dark), Cream Warm, Floating Cloud,
/// Reduce Transparency, Vertical, Liquid Bridge, Edge Notch, and NanoIsland v2 modular cards.
pub(crate) const ISLAND_SCENES: &[IslandSceneEntry] = &[
    ("compact-light", |s| {
        compact_scene(s, false, false, IslandStyleMode::LiquidGlass);
    }),
    ("compact-dark", |s| {
        compact_scene(s, true, false, IslandStyleMode::LiquidGlass);
    }),
    ("compact-reduce-transparency", |s| {
        compact_scene(s, true, true, IslandStyleMode::LiquidGlass);
    }),
    ("compact-obsidian", |s| {
        compact_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("expanded-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::LiquidGlass);
    }),
    ("expanded-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::LiquidGlass);
    }),
    ("expanded-reduce-transparency", |s| {
        expanded_scene(s, true, true, IslandStyleMode::LiquidGlass);
    }),
    ("expanded-obsidian", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("expanded-frosted-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Light;
    }),
    ("expanded-frosted-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("expanded-classic-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Light;
    }),
    ("expanded-classic-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("vertical-light", |s| vertical_scene(s, false)),
    ("vertical-dark", |s| vertical_scene(s, true)),
    ("bridge-light", |s| {
        bridge_scene(s, false, false, IslandStyleMode::LiquidGlass);
    }),
    ("bridge-dark", |s| {
        bridge_scene(s, true, false, IslandStyleMode::LiquidGlass);
    }),
    ("bridge-reduce-transparency", |s| {
        bridge_scene(s, true, true, IslandStyleMode::LiquidGlass);
    }),
    ("bridge-obsidian", |s| {
        bridge_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("bridge-notch-obsidian", |s| {
        bridge_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        let main_rect = s.current_capsule_rect_dip(
            ISLAND_BRIDGE_SCENE_SIZE_DIP.0,
            ISLAND_BRIDGE_SCENE_SIZE_DIP.1,
        );
        let det = [
            main_rect[0] + main_rect[2] - 80.0,
            main_rect[1] + main_rect[3] + 10.0,
            ISLAND_DETACHED_W_DIP,
            ISLAND_DETACHED_H_DIP,
        ];
        s.begin_detach_drag("focus_pomodoro".to_owned(), det);
        s.update_bridge_proximity(det, 10.0);
        s.bridge_opacity.snap(1.0);
    }),
    ("bridge-notch-light", |s| {
        bridge_scene(s, false, false, IslandStyleMode::LiquidGlass);
        s.config.color_scheme = IslandColorScheme::Light;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("bridge-notch-rt", |s| {
        bridge_scene(s, true, true, IslandStyleMode::LiquidGlass);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-compact-obsidian", |s| {
        notch_compact_scene(s, true, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
    }),
    ("notch-compact-light", |s| {
        notch_compact_scene(s, false, IslandStyleMode::LiquidGlass);
    }),
    ("notch-expanded-obsidian", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-expanded-rt", |s| {
        expanded_scene(s, true, true, IslandStyleMode::LiquidGlass);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-frosted-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Light;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-frosted-dark", |s| {
        expanded_scene(s, true, false, IslandStyleMode::Frosted);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("notch-classic-light", |s| {
        expanded_scene(s, false, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Light;
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("v2-expanded-cream", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::CreamWarm, ISLAND_PAGE_AI_QUOTA);
    }),
    ("v2-expanded-ai-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_AI_QUOTA);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
    }),
    ("v2-expanded-ai-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_AI_QUOTA);
        s.reduce_transparency = true;
    }),
    ("v2-expanded-ai-agents-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_AI_AGENTS);
        s.hub.ai.active_subtab = 1;
    }),
    ("v2-expanded-ai-agents-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_AI_AGENTS);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        s.hub.ai.active_subtab = 1;
    }),
    ("v2-expanded-ai-agents-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_AI_AGENTS);
        s.reduce_transparency = true;
        s.hub.ai.active_subtab = 1;
    }),
    ("v2-expanded-cloud", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::FloatingCloud, ISLAND_PAGE_SHELF);
    }),
    ("v2-expanded-liquid-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
    }),
    ("v2-expanded-mail", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_MAIL);
    }),
    ("v2-expanded-daily", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::Frosted, ISLAND_PAGE_CALENDAR);
    }),
    ("v2-expanded-devices", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::FloatingCloud, ISLAND_PAGE_DEVICES);
    }),
    ("v2-expanded-messages", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MESSAGES);
    }),
    ("v3-media-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.show_lyrics_panel = true;
    }),
    ("v3-media-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_MEDIA);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        s.show_lyrics_panel = true;
    }),
    ("v3-media-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.reduce_transparency = true;
        s.show_lyrics_panel = true;
    }),
    ("v3-media-mixer-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.media_volume_open = true;
        s.live_audio_levels = Some([0.74, 0.92, 0.64, 0.48]);
    }),
    ("v3-media-mixer-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_MEDIA);
        s.config.shape_style = IslandShapeStyle::EdgeNotch;
        s.media_volume_open = true;
        s.live_audio_levels = Some([0.74, 0.92, 0.64, 0.48]);
    }),
    ("v3-media-mixer-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_MEDIA);
        s.reduce_transparency = true;
        s.media_volume_open = true;
        s.live_audio_levels = Some([0.74, 0.92, 0.64, 0.48]);
    }),
    ("v3-compact-lyric-dark", |s| {
        compact_scene(s, true, false, IslandStyleMode::Classic);
        s.config.color_scheme = IslandColorScheme::Dark;
        s.v2.resident_lyric_takeover = true;
        s.sync_compact_width_target(true);
    }),
    ("v3-todos-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_TODOS);
    }),
    ("v3-health-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_HEALTH);
    }),
    ("v3-clipboard-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_CLIPBOARD);
    }),
    ("v3-network-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_NETWORK);
    }),
    ("v3-privacy-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::Classic, ISLAND_PAGE_PRIVACY);
    }),
    ("v3-perf-light", |s| {
        v2_expanded_scene(s, false, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
    }),
    ("v3-perf-dark", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
    }),
    ("v3-perf-rt", |s| {
        v2_expanded_scene(s, true, IslandStyleMode::LiquidGlass, ISLAND_PAGE_PERFORMANCE);
        s.reduce_transparency = true;
    }),
    ("v2-expanded-agent-alert-light", |s| {
        v2_agent_alert_scene(s, false, false, IslandStyleMode::LiquidGlass, true);
    }),
    ("v2-expanded-agent-alert-dark", |s| {
        v2_agent_alert_scene(s, true, false, IslandStyleMode::LiquidGlass, true);
    }),
    ("v2-expanded-agent-alert-rt", |s| {
        v2_agent_alert_scene(s, true, true, IslandStyleMode::LiquidGlass, false);
    }),
];

/// Resolves the headless canvas `(width_dip, height_dip)` for `--window nano-island --scene ...`.
pub(crate) fn resolve_headless_island_size_dip(
    is_headless: bool,
    launch_cfg: &StartupLaunchConfig,
) -> (f32, f32) {
    if is_headless {
        if let Some(explicit) = launch_cfg.requested_size_dip {
            return explicit;
        }
        if !launch_cfg.is_virtual_desktop
            && launch_cfg.targeted_window.as_deref() == Some("nano-island")
            && let Some(scene_name) = launch_cfg.targeted_scene.as_deref()
        {
            if scene_name.starts_with("v2-expanded-agent-alert-") {
                return ISLAND_V2_AGENT_ALERT_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("v2-expanded-")
                || (scene_name.starts_with("v3-") && !scene_name.starts_with("v3-compact-"))
            {
                return ISLAND_V2_EXPANDED_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("expanded-")
                || (scene_name.starts_with("notch-") && !scene_name.starts_with("notch-compact-"))
            {
                return ISLAND_EXPANDED_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("vertical-") {
                return ISLAND_VERTICAL_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("bridge-") {
                return ISLAND_BRIDGE_SCENE_SIZE_DIP;
            }
            if scene_name.starts_with("notch-compact-") {
                return (300.0, 64.0);
            }
            return ISLAND_COMPACT_SCENE_SIZE_DIP;
        }
    }
    ISLAND_COMPACT_SCENE_SIZE_DIP
}

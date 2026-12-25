//! Comprehensive contract, protocol, serialization, migration, and bus tests
//! for `shell-island-core`.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use shell_island_core::{
    AgentApprovalCard, AgentApprovalChoice, AgentApprovalKind, AgentHookEnvelope,
    AgentHookInstallStatus, AiAccountSummary, AiAction, AiAgentEntry, AiAgentKind, AiAgentStatus,
    AiHubSnapshot, AiProviderKind, AiQuotaBar, AiQuotaEntry, AiRelayScriptConfig,
    AudioAppSessionEntry, BRIDGE_MAX_PAYLOAD_BYTES, BRIDGE_PROTOCOL_VERSION, BridgeAgentSource,
    BridgeFrame, BridgeProcessOrigin, BridgeRequest, BridgeResponse, CalendarAccountSummary,
    CalendarEvent, CalendarProviderKind, CliActivityPhase, CliActivityUpdate, ClipboardItem,
    ClipboardKind, DEFAULT_PAGE_ORDER, DEFAULT_RESIDENT_ORDER, DailyAction, DailyHealthSnapshot,
    HealthKind, HealthReminderConfig, HealthState, ImAppKind, ImUnreadEntry, IslandAction,
    IslandAlertBanner, IslandAlertKind, IslandHubSnapshot, IslandModuleId, IslandPageMeta,
    IslandResidentKind, IslandServiceProvider, IslandServiceStatus, IslandSkinPreset,
    ListeningPortEntry, LiveActivityEntry, LiveActivityKind, LunarInfo, MailAccountConfig,
    MailAccountSummary, MailAction, MailDetail, MailFilterMode, MailProviderKind, MailSnapshot,
    MailSummary, NetworkProxySummary, OtpCard, PrivacyIndicatorState, SenseAction,
    SenseDevicesSnapshot, ShelfAction, ShelfClipSnapshot, ShelfFileEntry, ShelfSubTab,
    ShellFinishedReport, SysPerfSnapshot, TerminalCommandNotice, TodoItem, TodoRepeatRule,
    TopProcessEntry, WirelessDeviceEntry, WirelessTransport, bridge_pipe_name_for_user,
    default_bridge_pipe_name, expand_legacy_page_order, sanitize_bridge_text,
    sanitize_bridge_token,
};

fn roundtrip<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let encoded = serde_json::to_string(value).expect("serialize to JSON");
    let decoded: T = serde_json::from_str(&encoded).expect("deserialize from JSON");
    assert_eq!(&decoded, value);
    decoded
}

// ---------------------------------------------------------------------------
// bridge_ipc.rs
// ---------------------------------------------------------------------------

#[test]
fn bridge_constants_and_agent_source_contracts() {
    assert_eq!(BRIDGE_PROTOCOL_VERSION, 1);
    assert_eq!(BRIDGE_MAX_PAYLOAD_BYTES, 4 * 1024 * 1024);
    assert_eq!(BridgeAgentSource::default(), BridgeAgentSource::Claude);

    let cases = [
        (BridgeAgentSource::Claude, "claude", "claude", "Claude Code"),
        (BridgeAgentSource::Codex, "codex", "codex", "Codex"),
        (BridgeAgentSource::OpenCode, "opencode", "open_code", "OpenCode"),
    ];
    for (variant, expected_str, expected_wire, expected_name) in cases {
        assert_eq!(variant.as_str(), expected_str);
        assert_eq!(variant.display_name(), expected_name);
        let wire = serde_json::to_string(&variant).unwrap();
        assert_eq!(wire, format!("\"{expected_wire}\""));
        assert_eq!(roundtrip(&variant), variant);
    }

    assert!(serde_json::from_str::<BridgeAgentSource>("\"cursor\"").is_err());
    assert!(serde_json::from_str::<BridgeAgentSource>("\"CLAUDE\"").is_err());
}

#[test]
fn bridge_process_origin_defaults_and_roundtrip() {
    let empty: BridgeProcessOrigin = serde_json::from_str("{}").expect("default origin");
    assert_eq!(empty, BridgeProcessOrigin::default());
    assert!(empty.parents.is_empty());
    assert_eq!(empty.console_hwnd, 0);

    let populated = BridgeProcessOrigin {
        parents: vec![1001, 502, 4],
        console_hwnd: 0x001A_2B3C,
    };
    roundtrip(&populated);

    let negative_hwnd = BridgeProcessOrigin {
        parents: vec![42],
        console_hwnd: -1,
    };
    roundtrip(&negative_hwnd);
}

#[test]
fn bridge_request_all_variants_and_frame_envelope() {
    let origin = BridgeProcessOrigin {
        parents: vec![404, 100],
        console_hwnd: 8192,
    };

    let ping = BridgeFrame {
        version: BRIDGE_PROTOCOL_VERSION,
        request: BridgeRequest::Ping,
    };
    let ping_json: Value = serde_json::to_value(&ping).unwrap();
    assert_eq!(ping_json["version"], 1);
    assert_eq!(ping_json["request"]["kind"], "ping");
    roundtrip(&ping);

    let hook = BridgeFrame {
        version: BRIDGE_PROTOCOL_VERSION,
        request: BridgeRequest::AgentHook(AgentHookEnvelope {
            agent: BridgeAgentSource::OpenCode,
            blocking: true,
            mode: Some("ask".to_owned()),
            event: json!({
                "hook_event_name": "PermissionRequest",
                "tool_name": "Bash",
                "tool_input": { "command": "cargo test", "nested": [1, true, null] }
            }),
            origin: origin.clone(),
        }),
    };
    let hook_json: Value = serde_json::to_value(&hook).unwrap();
    assert_eq!(hook_json["request"]["kind"], "agent_hook");
    assert_eq!(hook_json["request"]["agent"], "open_code");
    roundtrip(&hook);

    let finished = BridgeFrame {
        version: BRIDGE_PROTOCOL_VERSION,
        request: BridgeRequest::ShellFinished(ShellFinishedReport {
            shell: "powershell".to_owned(),
            command: "cargo gc test".to_owned(),
            exit_code: -1_073_741_510,
            duration_secs: 92,
            cwd: r"C:\Work\NanoDock".to_owned(),
            origin,
        }),
    };
    let fin_json: Value = serde_json::to_value(&finished).unwrap();
    assert_eq!(fin_json["request"]["kind"], "shell_finished");
    roundtrip(&finished);

    for kind in [
        LiveActivityKind::Archive,
        LiveActivityKind::FileCopy,
        LiveActivityKind::AppUpdate,
        LiveActivityKind::AppClean,
        LiveActivityKind::Build,
        LiveActivityKind::Script,
    ] {
        let activity = BridgeFrame {
            version: BRIDGE_PROTOCOL_VERSION,
            request: BridgeRequest::LiveActivity(CliActivityUpdate {
                id: format!("job-{kind:?}"),
                source: Some("pwsh".to_owned()),
                title: Some("Task".to_owned()),
                detail: Some("Step 1/2".to_owned()),
                progress: Some(0.75),
                phase: CliActivityPhase::Running,
                kind: Some(kind),
                linger_ms: Some(4_500),
                keep: true,
                end: false,
            }),
        };
        let v: Value = serde_json::to_value(&activity).unwrap();
        assert_eq!(v["request"]["kind"], "live_activity");
        assert!(v["request"]["activity_kind"].is_string());
        roundtrip(&activity);
    }
}

#[test]
fn bridge_request_defaults_version_compat_and_invalid_inputs() {
    // Missing optional/defaulted fields in AgentHookEnvelope & ShellFinishedReport & CliActivityUpdate
    let hook_minimal: BridgeFrame = serde_json::from_value(json!({
        "version": 1,
        "request": {
            "kind": "agent_hook",
            "agent": "claude",
            "event": {"hook_event_name": "Stop"},
            "future_extra_field": "ignored"
        }
    }))
    .expect("minimal agent hook");
    match hook_minimal.request {
        BridgeRequest::AgentHook(env) => {
            assert_eq!(env.agent, BridgeAgentSource::Claude);
            assert!(!env.blocking);
            assert_eq!(env.mode, None);
            assert_eq!(env.origin, BridgeProcessOrigin::default());
        }
        other => panic!("unexpected request: {other:?}"),
    }

    let finished_minimal: BridgeFrame = serde_json::from_value(json!({
        "version": 2,
        "request": {
            "kind": "shell_finished",
            "shell": "bash",
            "command": "make",
            "exit_code": 0,
            "duration_secs": 15
        }
    }))
    .expect("future version frame deserializes for server version check");
    assert_eq!(finished_minimal.version, 2);
    match finished_minimal.request {
        BridgeRequest::ShellFinished(rep) => {
            assert!(rep.cwd.is_empty());
            assert_eq!(rep.origin, BridgeProcessOrigin::default());
        }
        other => panic!("unexpected request: {other:?}"),
    }

    let activity_minimal: CliActivityUpdate =
        serde_json::from_str(r#"{"id":"sync","unknown_future":123}"#).expect("minimal activity");
    assert_eq!(activity_minimal.id, "sync");
    assert_eq!(activity_minimal.phase, CliActivityPhase::Running);
    assert_eq!(activity_minimal.source, None);
    assert_eq!(activity_minimal.kind, None);
    assert_eq!(activity_minimal.linger_ms, None);
    assert!(!activity_minimal.keep);
    assert!(!activity_minimal.end);

    // Invalid frames & missing required fields must be rejected cleanly.
    assert!(serde_json::from_str::<BridgeFrame>(r#"{"request":{"kind":"ping"}}"#).is_err());
    assert!(
        serde_json::from_str::<BridgeFrame>(r#"{"version":1,"request":{"kind":"unknown"}}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<BridgeFrame>(
            r#"{"version":1,"request":{"kind":"agent_hook","agent":"claude"}}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<BridgeFrame>(
            r#"{"version":1,"request":{"kind":"shell_finished","shell":"bash"}}"#
        )
        .is_err()
    );
    assert!(serde_json::from_str::<CliActivityPhase>("\"paused\"").is_err());
    assert_eq!(CliActivityPhase::default(), CliActivityPhase::Running);
    for phase in [
        CliActivityPhase::Running,
        CliActivityPhase::Done,
        CliActivityPhase::Failed,
    ] {
        roundtrip(&phase);
    }
}

#[test]
fn bridge_response_variants_and_invalid_inputs() {
    let ack = BridgeResponse::Ack;
    assert_eq!(serde_json::to_value(&ack).unwrap()["status"], "ack");
    roundtrip(&ack);

    let decision = BridgeResponse::AgentDecision {
        output_json: r#"{"hookSpecificOutput":{"decision":{"behavior":"allow"}}}"#.to_owned(),
    };
    assert_eq!(
        serde_json::to_value(&decision).unwrap()["status"],
        "agent_decision"
    );
    roundtrip(&decision);

    let no_decision = BridgeResponse::NoDecision;
    assert_eq!(
        serde_json::to_value(&no_decision).unwrap()["status"],
        "no_decision"
    );
    roundtrip(&no_decision);

    let err = BridgeResponse::Error {
        message: "unsupported protocol version 99".to_owned(),
    };
    assert_eq!(serde_json::to_value(&err).unwrap()["status"], "error");
    roundtrip(&err);

    assert!(serde_json::from_str::<BridgeResponse>(r#"{"status":"unknown"}"#).is_err());
    assert!(serde_json::from_str::<BridgeResponse>(r#"{"status":"agent_decision"}"#).is_err());
    assert!(serde_json::from_str::<BridgeResponse>(r#"{"status":"error"}"#).is_err());
}

#[test]
fn bridge_pipe_name_and_sanitizers_handle_boundaries() {
    assert_eq!(
        bridge_pipe_name_for_user("Alice"),
        r"\\.\pipe\nanodock-island-bridge-alice"
    );
    assert_eq!(
        bridge_pipe_name_for_user(""),
        r"\\.\pipe\nanodock-island-bridge-default"
    );
    assert_eq!(
        bridge_pipe_name_for_user(r"..\Admin User/测试!"),
        r"\\.\pipe\nanodock-island-bridge-___admin_user____"
    );

    let long_user = "A".repeat(64);
    let pipe = bridge_pipe_name_for_user(&long_user);
    let suffix = pipe
        .strip_prefix(r"\\.\pipe\nanodock-island-bridge-")
        .expect("pipe prefix");
    assert_eq!(suffix.len(), 48);
    assert!(suffix.bytes().all(|b| b == b'a'));

    let default_pipe = default_bridge_pipe_name();
    assert!(!default_pipe.trim().is_empty());

    // sanitize_bridge_token
    assert_eq!(
        sanitize_bridge_token("  Build_Job-1.2!@# ", 48),
        Some("build_job-1.2".to_owned())
    );
    assert_eq!(
        sanitize_bridge_token("abcdef", 3),
        Some("abc".to_owned())
    );
    assert_eq!(sanitize_bridge_token("   ", 16), None);
    assert_eq!(sanitize_bridge_token("中文/\\:*?", 16), None);
    assert_eq!(sanitize_bridge_token("valid", 0), None);

    // sanitize_bridge_text
    assert_eq!(
        sanitize_bridge_text("  Hello\t\r\n\x00世界  ", 32),
        "Hello世界"
    );
    assert_eq!(sanitize_bridge_text("中文字符截断测试", 4), "中文字符");
    assert_eq!(sanitize_bridge_text("anything", 0), "");
    assert_eq!(sanitize_bridge_text("\n\r\t", 10), "");
}

// ---------------------------------------------------------------------------
// module.rs
// ---------------------------------------------------------------------------

#[test]
fn island_module_id_keys_aliases_and_serde() {
    let builtins = [
        (IslandModuleId::Media, "__media__"),
        (IslandModuleId::Calendar, "__calendar__"),
        (IslandModuleId::Todos, "__todos__"),
        (IslandModuleId::Health, "__health__"),
        (IslandModuleId::Shelf, "__shelf__"),
        (IslandModuleId::Clipboard, "__clipboard__"),
        (IslandModuleId::Mail, "__mail__"),
        (IslandModuleId::AiQuota, "__ai_quota__"),
        (IslandModuleId::AiAgents, "__ai_agents__"),
        (IslandModuleId::Performance, "__performance__"),
        (IslandModuleId::Devices, "__devices__"),
        (IslandModuleId::Network, "__network__"),
        (IslandModuleId::Messages, "__messages__"),
        (IslandModuleId::Privacy, "__privacy__"),
        (IslandModuleId::ShelfClip, "__shelf_clip__"),
        (IslandModuleId::Daily, "__daily__"),
        (IslandModuleId::Ai, "__ai__"),
    ];

    for (id, expected_key) in builtins {
        assert_eq!(id.key(), expected_key);
        assert_eq!(IslandModuleId::from_key(expected_key), Some(id.clone()));
        assert_eq!(
            IslandModuleId::from_key(&format!("  {expected_key}  ")),
            Some(id.clone())
        );
        roundtrip(&id);
    }

    assert_eq!(IslandModuleId::from_key("media"), Some(IslandModuleId::Media));
    assert_eq!(
        IslandModuleId::from_key("network"),
        Some(IslandModuleId::Network)
    );

    let plugin = IslandModuleId::Plugin("pomodoro".to_owned());
    assert_eq!(plugin.key(), "plugin:pomodoro");
    assert_eq!(
        IslandModuleId::from_key("plugin:pomodoro"),
        Some(plugin.clone())
    );
    assert_eq!(IslandModuleId::from_key("pomodoro"), Some(plugin.clone()));
    roundtrip(&plugin);

    assert_eq!(IslandModuleId::from_key(""), None);
    assert_eq!(IslandModuleId::from_key("   "), None);
    assert_eq!(IslandModuleId::from_key("plugin:"), None);
    assert_eq!(IslandModuleId::from_key("plugin:   "), None);

    assert_eq!(DEFAULT_PAGE_ORDER.len(), 14);
    let unique: HashSet<&str> = DEFAULT_PAGE_ORDER.iter().copied().collect();
    assert_eq!(unique.len(), 14);
    for &key in DEFAULT_PAGE_ORDER {
        let parsed = IslandModuleId::from_key(key).expect("default page key parses");
        assert!(!matches!(parsed, IslandModuleId::Plugin(_)));
    }
}

#[test]
fn expand_legacy_page_order_v2_vs_v3_split_semantics() {
    // Without v3 split keys, __devices__ pulls __network__ and __messages__ pulls __privacy__.
    let v2 = vec![
        "".to_owned(),
        "  ".to_owned(),
        "__devices__".to_owned(),
        "__messages__".to_owned(),
        "DESK_HUB".to_owned(),
    ];
    let expanded_v2 = expand_legacy_page_order(&v2);
    assert_eq!(
        &expanded_v2[..4],
        &["__devices__", "__network__", "__messages__", "__privacy__"]
    );
    assert_eq!(expanded_v2.len(), DEFAULT_PAGE_ORDER.len());

    // When any v3 split key is already present, __devices__ does NOT force __network__ inline.
    let v3 = vec![
        "__devices__".to_owned(),
        "__calendar__".to_owned(),
        "__messages__".to_owned(),
    ];
    let expanded_v3 = expand_legacy_page_order(&v3);
    assert_eq!(
        &expanded_v3[..3],
        &["__devices__", "__calendar__", "__messages__"]
    );
    assert_eq!(expanded_v3.len(), DEFAULT_PAGE_ORDER.len());
    assert!(expanded_v3.iter().any(|k| k == "__network__"));
    assert!(expanded_v3.iter().any(|k| k == "__privacy__"));
}

#[test]
fn resident_kinds_skin_presets_and_page_meta() {
    assert_eq!(DEFAULT_RESIDENT_ORDER.len(), 11);
    assert_eq!(DEFAULT_RESIDENT_ORDER[0], IslandResidentKind::Pet);
    let mut keys = HashSet::new();
    for &kind in DEFAULT_RESIDENT_ORDER {
        let key = kind.key();
        assert!(keys.insert(key), "duplicate resident key {key}");
        assert_eq!(IslandResidentKind::from_key(key), Some(kind));
        assert_eq!(IslandResidentKind::from_key(&format!(" {key} ")), Some(kind));
        roundtrip(&kind);
    }
    assert_eq!(IslandResidentKind::from_key("unknown_slot"), None);

    assert_eq!(IslandSkinPreset::default(), IslandSkinPreset::LiquidGlass);
    for (pref, expected) in [
        (0, IslandSkinPreset::LiquidGlass),
        (1, IslandSkinPreset::ObsidianOled),
        (2, IslandSkinPreset::CreamWarm),
        (3, IslandSkinPreset::FloatingCloud),
    ] {
        assert_eq!(IslandSkinPreset::from_pref(pref), expected);
        assert_eq!(expected.to_pref(), pref);
        roundtrip(&expected);
    }
    assert_eq!(IslandSkinPreset::from_pref(4), IslandSkinPreset::LiquidGlass);
    assert_eq!(
        IslandSkinPreset::from_pref(u32::MAX),
        IslandSkinPreset::LiquidGlass
    );

    let meta = IslandPageMeta {
        id: IslandModuleId::Mail,
        title: "Mail".to_owned(),
        badge_count: 7,
        accent_rgb: [10, 132, 255],
        enabled: true,
    };
    roundtrip(&meta);
}

// ---------------------------------------------------------------------------
// bus.rs
// ---------------------------------------------------------------------------

#[test]
fn alert_priority_ordering_and_avoidance_piercing() {
    assert_eq!(IslandAlertKind::default(), IslandAlertKind::Info);

    let expected_desc = [
        (IslandAlertKind::OtpVerification, 100, true),
        (IslandAlertKind::AiAgentApproval, 95, true),
        (IslandAlertKind::PrivacyWarning, 90, false),
        (IslandAlertKind::MeetingReminder, 80, true),
        (IslandAlertKind::AiAgentDone, 70, false),
        (IslandAlertKind::TerminalCommandDone, 65, false),
        (IslandAlertKind::HealthReminder, 60, false),
        (IslandAlertKind::ImMessage, 50, false),
        (IslandAlertKind::InputHud, 40, false),
        (IslandAlertKind::Info, 10, false),
    ];

    for (kind, prio, pierces) in expected_desc {
        assert_eq!(kind.priority(), prio);
        assert_eq!(kind.pierces_avoidance(), pierces);
        roundtrip(&kind);
    }

    // Build banners in scrambled order and verify priority sorting surfaces OTP first.
    let mut banners: Vec<IslandAlertBanner> = expected_desc
        .iter()
        .rev()
        .enumerate()
        .map(|(idx, &(kind, _, _))| IslandAlertBanner {
            id: format!("alert-{idx}"),
            kind,
            title: format!("Title {idx}"),
            body: "Body".to_owned(),
            action_label: (kind == IslandAlertKind::OtpVerification).then(|| "Copy".to_owned()),
            action_payload: (kind == IslandAlertKind::OtpVerification).then(|| "482910".to_owned()),
            ttl_secs: 30,
        })
        .collect();
    banners.sort_by_key(|b| Reverse(b.kind.priority()));

    let sorted_kinds: Vec<IslandAlertKind> = banners.iter().map(|b| b.kind).collect();
    let expected_kinds: Vec<IslandAlertKind> = expected_desc.iter().map(|(k, _, _)| *k).collect();
    assert_eq!(sorted_kinds, expected_kinds);
    roundtrip(&banners[0]);
}

#[test]
fn island_action_all_variants_and_hub_snapshot_contracts() {
    let actions = vec![
        IslandAction::ToggleKeepExpanded,
        IslandAction::MediaSeekBps(5_000),
        IslandAction::MediaSetVolumePercent(72),
        IslandAction::MediaToggleMute,
        IslandAction::MediaSetAppVolume {
            group_id: 99,
            percent: 45,
        },
        IslandAction::MediaToggleAppMute(99),
        IslandAction::MediaToggleLyricsPanel,
        IslandAction::MediaToggleIslandLyrics,
        IslandAction::MediaAdjustLyricOffsetMs(-250),
        IslandAction::MediaRetryLyrics,
        IslandAction::MediaLaunchPlayer,
        IslandAction::Shelf(ShelfAction::ClearUnpinnedClips),
        IslandAction::Mail(MailAction::RefreshAll),
        IslandAction::Daily(DailyAction::JumpToToday),
        IslandAction::Ai(AiAction::RefreshAll),
        IslandAction::Sense(SenseAction::MuteMic),
        IslandAction::DismissAlert("a-1".to_owned()),
        IslandAction::TriggerAlertAction {
            alert_id: "a-2".to_owned(),
            payload: "copy:123456".to_owned(),
        },
    ];
    for action in actions {
        let v = serde_json::to_value(&action).unwrap();
        assert!(v["module"].is_string());
        roundtrip(&action);
    }

    let snap = IslandHubSnapshot {
        clock_text: "09:41".to_owned(),
        lunar_short: "初八".to_owned(),
        weather_text: "24°C".to_owned(),
        focus_remaining_text: "18:00".to_owned(),
        album_accent_rgb: Some([255, 45, 85]),
        live_activities: vec![LiveActivityEntry {
            task_id: "build-1".to_owned(),
            kind: LiveActivityKind::Build,
            title: "Cargo".to_owned(),
            detail: "Linking".to_owned(),
            progress_01: 0.8,
            cancellable: true,
        }],
        audio_sessions: vec![AudioAppSessionEntry {
            group_id: 7,
            name: "Spotify".to_owned(),
            volume_01: 0.65,
            muted: false,
            active: true,
            is_current_media: true,
        }],
        active_alert: Some(IslandAlertBanner {
            id: "otp-1".to_owned(),
            kind: IslandAlertKind::OtpVerification,
            title: "OTP".to_owned(),
            body: "123456".to_owned(),
            action_label: Some("Copy".to_owned()),
            action_payload: Some("123456".to_owned()),
            ttl_secs: 60,
        }),
        ..Default::default()
    };
    roundtrip(&snap);

    // Backward compatibility: audio_sessions omitted in older snapshot JSON.
    let mut val = serde_json::to_value(&snap).unwrap();
    val.as_object_mut().unwrap().remove("audio_sessions");
    let compat: IslandHubSnapshot = serde_json::from_value(val).expect("default audio_sessions");
    assert!(compat.audio_sessions.is_empty());
}

struct MockService {
    id: IslandModuleId,
    running: AtomicBool,
    handled: Mutex<Vec<IslandAction>>,
}

impl MockService {
    fn new(id: IslandModuleId) -> Self {
        Self {
            id,
            running: AtomicBool::new(false),
            handled: Mutex::new(Vec::new()),
        }
    }

    fn handled_count(&self) -> usize {
        self.handled.lock().unwrap().len()
    }
}

impl IslandServiceProvider for MockService {
    fn module_id(&self) -> IslandModuleId {
        self.id.clone()
    }

    fn start(&self) {
        self.running.store(true, Ordering::SeqCst);
    }

    fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    fn status(&self) -> IslandServiceStatus {
        let running = self.running.load(Ordering::SeqCst);
        IslandServiceStatus {
            running,
            healthy: running,
            message: if running { "ok".to_owned() } else { "stopped".to_owned() },
        }
    }

    fn handle_action(&self, action: &IslandAction) -> bool {
        if !self.running.load(Ordering::SeqCst) {
            return false;
        }
        let matches = matches!(
            (&self.id, action),
            (IslandModuleId::Mail, IslandAction::Mail(_))
                | (IslandModuleId::Ai, IslandAction::Ai(_))
        );
        if matches {
            self.handled.lock().unwrap().push(action.clone());
        }
        matches
    }
}

#[test]
fn service_provider_lifecycle_routing_and_unsubscribe() {
    let mut providers: Vec<Box<dyn IslandServiceProvider>> = vec![
        Box::new(MockService::new(IslandModuleId::Mail)),
        Box::new(MockService::new(IslandModuleId::Ai)),
    ];

    // Before start, providers are stopped and reject actions.
    assert_eq!(IslandServiceStatus::default(), IslandServiceStatus {
        running: false,
        healthy: false,
        message: String::new(),
    });
    for p in &providers {
        assert!(!p.status().running);
        assert!(!p.handle_action(&IslandAction::Mail(MailAction::RefreshAll)));
    }

    for p in &providers {
        p.start();
        assert!(p.status().running);
        assert!(p.status().healthy);
    }

    let dispatch = |list: &[Box<dyn IslandServiceProvider>], act: &IslandAction| -> Vec<IslandModuleId> {
        list.iter()
            .filter(|p| p.handle_action(act))
            .map(|p| p.module_id())
            .collect()
    };

    assert_eq!(
        dispatch(&providers, &IslandAction::Mail(MailAction::MarkAllRead)),
        vec![IslandModuleId::Mail]
    );
    assert_eq!(
        dispatch(&providers, &IslandAction::Ai(AiAction::RefreshAll)),
        vec![IslandModuleId::Ai]
    );
    assert!(dispatch(&providers, &IslandAction::ToggleKeepExpanded).is_empty());

    // Unsubscribe (stop + remove) Mail provider; subsequent mail actions have no consumer.
    providers[0].stop();
    assert!(!providers[0].status().running);
    providers.retain(|p| p.module_id() != IslandModuleId::Mail);
    assert!(dispatch(&providers, &IslandAction::Mail(MailAction::RefreshAll)).is_empty());

    // Direct concrete check on handled counter.
    let concrete = MockService::new(IslandModuleId::Ai);
    concrete.start();
    assert!(concrete.handle_action(&IslandAction::Ai(AiAction::SetSubTab(1))));
    assert_eq!(concrete.handled_count(), 1);
    roundtrip(&concrete.status());
}

// ---------------------------------------------------------------------------
// ai.rs
// ---------------------------------------------------------------------------

#[test]
fn ai_providers_agents_approvals_and_actions_roundtrip() {
    assert_eq!(AiProviderKind::default(), AiProviderKind::Codex);
    let providers = [
        AiProviderKind::Codex,
        AiProviderKind::Claude,
        AiProviderKind::Kimi,
        AiProviderKind::GrokBot,
        AiProviderKind::Gemini,
        AiProviderKind::GlmCodingPlan,
        AiProviderKind::WorkBuddy,
        AiProviderKind::DeepSeek,
        AiProviderKind::Kiro,
        AiProviderKind::Doubao,
        AiProviderKind::OpenCodeGo,
        AiProviderKind::MiniMaxCodingPlan,
        AiProviderKind::Antigravity,
        AiProviderKind::RelayCustom,
    ];
    let mut wire_names = HashSet::new();
    for p in providers {
        assert!(!p.display_name().is_empty());
        assert_ne!(p.default_accent_rgb(), [0, 0, 0]);
        let wire = serde_json::to_string(&p).unwrap();
        assert!(wire_names.insert(wire));
        roundtrip(&p);
    }

    roundtrip(&AiRelayScriptConfig {
        endpoint_url: "https://relay.example/v1/quota".to_owned(),
        json_remaining_path: "data.remaining".to_owned(),
        json_used_path: "data.used".to_owned(),
        currency_symbol: "$".to_owned(),
        allow_localhost: false,
    });

    // skip_serializing_if = "Vec::is_empty" on quota_bars
    let empty_bars_entry = AiQuotaEntry {
        account_id: "acc-1".to_owned(),
        provider: AiProviderKind::DeepSeek,
        label: "DeepSeek".to_owned(),
        accent_rgb: AiProviderKind::DeepSeek.default_accent_rgb(),
        pin_on_resident_bar: true,
        primary_remaining_01: None,
        primary_text: "¥42.50".to_owned(),
        secondary_text: String::new(),
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
        healthy: true,
        error_hint: None,
        updated_unix_secs: 1_700_000_000,
    };
    let val = serde_json::to_value(&empty_bars_entry).unwrap();
    assert!(val.get("quota_bars").is_none());
    roundtrip(&empty_bars_entry);

    let bar_minimal: AiQuotaBar =
        serde_json::from_str(r#"{"label":"5h","remaining_01":0.75,"percent_text":"75%"}"#)
            .expect("quota bar defaults");
    assert!(bar_minimal.reset_countdown_text.is_empty());
    assert_eq!(bar_minimal.accent_rgb, None);

    assert_eq!(AiAgentKind::default(), AiAgentKind::ClaudeCode);
    for kind in [
        AiAgentKind::ClaudeCode,
        AiAgentKind::CodexCli,
        AiAgentKind::OpenCode,
        AiAgentKind::Cursor,
        AiAgentKind::Antigravity,
        AiAgentKind::Windsurf,
    ] {
        roundtrip(&kind);
    }
    assert_eq!(AiAgentStatus::default(), AiAgentStatus::Idle);
    for status in [
        AiAgentStatus::Idle,
        AiAgentStatus::Thinking,
        AiAgentStatus::NeedsApproval,
        AiAgentStatus::Completed,
    ] {
        roundtrip(&status);
    }
    assert_eq!(AgentApprovalKind::default(), AgentApprovalKind::Permission);
    for kind in [
        AgentApprovalKind::Permission,
        AgentApprovalKind::Question,
        AgentApprovalKind::Plan,
        AgentApprovalKind::McpForm,
        AgentApprovalKind::FailedTurn,
    ] {
        roundtrip(&kind);
    }

    let card = AgentApprovalCard {
        moment_id: "m-1".to_owned(),
        session_id: "s-1".to_owned(),
        agent: AiAgentKind::ClaudeCode,
        kind: AgentApprovalKind::Permission,
        workspace_name: "NanoDock".to_owned(),
        tool_name: "Bash".to_owned(),
        headline: "cargo gc test".to_owned(),
        detail: "Bash · 1 line".to_owned(),
        body_preview: "cargo gc test -p shell-island-core".to_owned(),
        choices: vec![
            AgentApprovalChoice {
                id: "allow".to_owned(),
                label: "Allow".to_owned(),
                tone: 1,
            },
            AgentApprovalChoice {
                id: "deny".to_owned(),
                label: "Deny".to_owned(),
                tone: 2,
            },
        ],
        can_focus_terminal: true,
        created_unix_secs: 1_700_000_001,
    };
    roundtrip(&card);

    // Backward-compatible AiHubSnapshot missing newer #[serde(default)] fields.
    let legacy_ai: AiHubSnapshot = serde_json::from_value(json!({
        "active_subtab": 1,
        "quotas": [],
        "agents": [],
        "refreshing": false
    }))
    .expect("legacy AiHubSnapshot");
    assert!(legacy_ai.pending_approvals.is_empty());
    assert!(legacy_ai.terminal_notices.is_empty());
    assert_eq!(legacy_ai.hook_status, AgentHookInstallStatus::default());

    roundtrip(&TerminalCommandNotice {
        notice_id: "n-1".to_owned(),
        shell: "pwsh".to_owned(),
        command: "cargo build".to_owned(),
        exit_code: 0,
        duration_secs: 28,
        target_hwnd: 1234,
        finished_unix_secs: 1_700_000_100,
    });
    roundtrip(&AiAgentEntry {
        session_id: "s-2".to_owned(),
        kind: AiAgentKind::CodexCli,
        title: "Refactor".to_owned(),
        workspace_name: "NanoDock".to_owned(),
        status: AiAgentStatus::Thinking,
        status_detail: "Editing".to_owned(),
        target_hwnd: 5678,
        updated_unix_secs: 1_700_000_200,
    });
    roundtrip(&AiAccountSummary::default());

    let ai_actions = [
        AiAction::SetSubTab(1),
        AiAction::RefreshAll,
        AiAction::RefreshAccount("acc-1".to_owned()),
        AiAction::ToggleResidentPin("acc-1".to_owned()),
        AiAction::FocusAgentWindow(4096),
        AiAction::DismissCompletedAgent("s-1".to_owned()),
        AiAction::ResolveApproval {
            moment_id: "m-1".to_owned(),
            decision_id: "allow".to_owned(),
        },
        AiAction::FocusApprovalTerminal("m-1".to_owned()),
        AiAction::DismissTerminalNotice("n-1".to_owned()),
        AiAction::ToggleAgentHook {
            target: "claude".to_owned(),
            enable: true,
        },
    ];
    for action in ai_actions {
        roundtrip(&action);
    }
}

// ---------------------------------------------------------------------------
// mail.rs
// ---------------------------------------------------------------------------

#[test]
fn mail_providers_configs_snapshot_defaults_and_actions() {
    assert_eq!(MailProviderKind::default(), MailProviderKind::Qq);
    let providers = [
        (MailProviderKind::Qq, "imap.qq.com", 993, false, true),
        (MailProviderKind::NetEase163, "imap.163.com", 993, false, true),
        (MailProviderKind::NetEase126, "imap.126.com", 993, false, true),
        (MailProviderKind::TencentExmail, "imap.exmail.qq.com", 993, false, true),
        (MailProviderKind::ICloud, "imap.mail.me.com", 993, false, true),
        (MailProviderKind::Gmail, "imap.gmail.com", 993, false, true),
        (MailProviderKind::Outlook, "outlook.office365.com", 993, true, true),
        (MailProviderKind::CustomImap, "", 993, false, false),
    ];
    for (p, host, port, oauth2, has_url) in providers {
        assert_eq!(p.default_host_port(), (host, port));
        assert!(!p.display_name().is_empty());
        assert_eq!(p.requires_oauth2(), oauth2);
        assert_eq!(p.setup_url().is_some(), has_url);
        if let Some(url) = p.setup_url() {
            assert!(url.starts_with("https://"));
        }
        roundtrip(&p);
    }

    let cfg_default = MailAccountConfig::default();
    assert_eq!(cfg_default.provider, MailProviderKind::Qq);
    assert_eq!(cfg_default.imap_host, "imap.qq.com");
    assert_eq!(cfg_default.imap_port, 993);
    assert!(cfg_default.enabled);
    assert!(!cfg_default.use_windows_proxy);

    let cfg_partial: MailAccountConfig =
        serde_json::from_str(r#"{"account_id":"m1","email":"u@example.com"}"#).unwrap();
    assert_eq!(cfg_partial.imap_port, 993);
    assert!(cfg_partial.enabled);
    roundtrip(&cfg_partial);
    roundtrip(&MailAccountSummary::default());

    assert_eq!(MailFilterMode::default(), MailFilterMode::All);
    for mode in [
        MailFilterMode::All,
        MailFilterMode::Unread,
        MailFilterMode::Trash,
    ] {
        roundtrip(&mode);
    }

    // Derived Default sets otp_enabled = false, while serde default_true sets true when omitted.
    assert!(!MailSnapshot::default().otp_enabled);
    let legacy_mail_snap: MailSnapshot = serde_json::from_value(json!({
        "connected_accounts": 1,
        "unread_count": 2,
        "filter": "unread",
        "active_otp": null,
        "messages": [],
        "selected_detail": null,
        "sync_actions_to_server": true,
        "otp_only_notify": false,
        "last_sync_status": "synced"
    }))
    .expect("MailSnapshot default_true");
    assert!(legacy_mail_snap.otp_enabled);

    let full_snap = MailSnapshot {
        connected_accounts: 2,
        unread_count: 1,
        filter: MailFilterMode::All,
        active_otp: Some(OtpCard {
            mail_id: "m-1".to_owned(),
            account_id: "a-1".to_owned(),
            code: "482910".to_owned(),
            sender: "noreply@github.com".to_owned(),
            subject: "Verification code".to_owned(),
            received_unix_secs: 1_700_000_000,
            auto_hide_remaining_secs: 60,
            masked: false,
        }),
        messages: vec![MailSummary {
            mail_id: "m-1".to_owned(),
            account_id: "a-1".to_owned(),
            account_label: "Work".to_owned(),
            uid: 42,
            sender: "noreply@github.com".to_owned(),
            subject: "Verification code".to_owned(),
            snippet: "Your code is 482910".to_owned(),
            received_unix_secs: 1_700_000_000,
            unread: true,
            in_trash: false,
            otp_code: Some("482910".to_owned()),
            has_calendar_invite: false,
            invite_ignored: false,
        }],
        selected_detail: Some(MailDetail {
            mail_id: "m-1".to_owned(),
            sender: "noreply@github.com".to_owned(),
            subject: "Verification code".to_owned(),
            received_text: "09:41".to_owned(),
            paragraphs: vec!["Code: 482910".to_owned()],
            links: vec![("Verify".to_owned(), "https://github.com".to_owned())],
            otp_code: Some("482910".to_owned()),
            has_calendar_invite: false,
        }),
        sync_actions_to_server: true,
        otp_only_notify: false,
        otp_enabled: true,
        last_sync_status: "ok".to_owned(),
    };
    roundtrip(&full_snap);

    let mail_actions = [
        MailAction::RefreshAll,
        MailAction::SetFilter(MailFilterMode::Trash),
        MailAction::CopyOtp("482910".to_owned()),
        MailAction::RevealOtp("m-1".to_owned()),
        MailAction::OpenMessage("m-1".to_owned()),
        MailAction::CloseDetail,
        MailAction::OpenFullReaderWindow("m-1".to_owned()),
        MailAction::ToggleRead("m-1".to_owned()),
        MailAction::MarkAllRead,
        MailAction::MoveToTrash("m-1".to_owned()),
        MailAction::RestoreFromTrash("m-1".to_owned()),
        MailAction::IgnoreInvite("m-1".to_owned()),
        MailAction::RestoreInvite("m-1".to_owned()),
        MailAction::OpenLink("https://example.com".to_owned()),
    ];
    for action in mail_actions {
        roundtrip(&action);
    }
}

// ---------------------------------------------------------------------------
// daily.rs
// ---------------------------------------------------------------------------

#[test]
fn daily_calendar_todos_health_and_actions() {
    assert_eq!(CalendarProviderKind::default(), CalendarProviderKind::Local);
    for provider in [
        CalendarProviderKind::Local,
        CalendarProviderKind::Feishu,
        CalendarProviderKind::DingTalk,
        CalendarProviderKind::WeCom,
        CalendarProviderKind::ICloud,
        CalendarProviderKind::CalDav,
        CalendarProviderKind::ExchangeActiveSync,
        CalendarProviderKind::MailInvite,
        CalendarProviderKind::IcsImport,
    ] {
        roundtrip(&provider);
    }

    assert_eq!(TodoRepeatRule::default(), TodoRepeatRule::Once);
    for rule in [
        TodoRepeatRule::Once,
        TodoRepeatRule::Daily,
        TodoRepeatRule::WeeklyMask(0),
        TodoRepeatRule::WeeklyMask(0b001_1111),
        TodoRepeatRule::WeeklyMask(0b111_1111),
    ] {
        roundtrip(&rule);
    }

    assert_eq!(HealthKind::default(), HealthKind::Water);
    for hk in [HealthKind::Water, HealthKind::Sedentary, HealthKind::EyeCare] {
        roundtrip(&hk);
    }

    let cfg = HealthReminderConfig::default();
    assert!(cfg.water_enabled && cfg.sedentary_enabled && cfg.eye_care_enabled);
    assert_eq!(cfg.water_daily_goal_ml, 2000);
    assert_eq!(cfg.water_cup_ml, 250);
    assert_eq!(cfg.water_interval_mins, 60);
    assert_eq!((cfg.active_start_hour, cfg.active_end_hour), (9, 22));
    assert_eq!(cfg.sedentary_interval_mins, 45);
    assert_eq!(cfg.eye_care_interval_mins, 20);

    let partial_cfg: HealthReminderConfig =
        serde_json::from_str(r#"{"water_daily_goal_ml":2500}"#).unwrap();
    assert_eq!(partial_cfg.water_daily_goal_ml, 2500);
    assert_eq!(partial_cfg.water_cup_ml, 250);
    assert!(partial_cfg.eye_care_enabled);
    roundtrip(&partial_cfg);

    let daily_snap = DailyHealthSnapshot {
        selected_year: 2026,
        selected_month: 12,
        selected_day: 25,
        active_subtab: 0,
        calendar_view_mode: 1,
        todo_sort_mode: 1,
        health_kind: HealthKind::EyeCare,
        lunar: LunarInfo {
            month_day_text: "冬月十七".to_owned(),
            solar_term: Some("冬至".to_owned()),
            festival: None,
        },
        days_with_events: vec![1, 15, 25],
        day_events: vec![CalendarEvent {
            id: "ev-1".to_owned(),
            dedup_key: "uid-1".to_owned(),
            source: CalendarProviderKind::CalDav,
            source_label: "Work".to_owned(),
            title: "Architecture Review".to_owned(),
            location: "Room 3".to_owned(),
            start_unix_secs: 1_700_000_000,
            end_unix_secs: 1_700_003_600,
            all_day: false,
            accent_rgb: [0, 122, 255],
            meeting_url: Some("https://meet.example/abc".to_owned()),
            ignored: false,
        }],
        selected_event_id: Some("ev-1".to_owned()),
        todos: vec![TodoItem {
            id: "t-1".to_owned(),
            title: "Ship Wave 7".to_owned(),
            completed: false,
            repeat: TodoRepeatRule::WeeklyMask(0b001_1111),
            remind_at_unix_secs: Some(1_700_001_000),
            source_tag: "local".to_owned(),
        }],
        health: HealthState {
            water_drank_ml: 750,
            water_goal_ml: 2000,
            water_cup_ml: 250,
            water_records_today: vec![250, 250, 250],
            next_water_mins: 35,
            next_sedentary_mins: 20,
            next_eye_care_mins: 12,
            focus_dnd_active: true,
        },
        sync_status: "synced".to_owned(),
        remind_before_mins: 10,
        tz_offset_secs: Some(28_800),
    };
    roundtrip(&daily_snap);
    roundtrip(&CalendarAccountSummary::default());

    // Legacy DailyHealthSnapshot without optional v3 fields.
    let mut val = serde_json::to_value(&daily_snap).unwrap();
    let obj = val.as_object_mut().unwrap();
    obj.remove("calendar_view_mode");
    obj.remove("todo_sort_mode");
    obj.remove("health_kind");
    obj.remove("tz_offset_secs");
    let compat: DailyHealthSnapshot = serde_json::from_value(val).expect("legacy DailyHealthSnapshot");
    assert_eq!(compat.calendar_view_mode, 0);
    assert_eq!(compat.todo_sort_mode, 0);
    assert_eq!(compat.health_kind, HealthKind::Water);
    assert_eq!(compat.tz_offset_secs, None);

    let daily_actions = [
        DailyAction::SetSubTab(2),
        DailyAction::SetCalendarViewMode(1),
        DailyAction::SetTodoSortMode(1),
        DailyAction::SelectHealthKind(HealthKind::Sedentary),
        DailyAction::JumpToToday,
        DailyAction::SelectDate {
            year: 2026,
            month: 12,
            day: 25,
        },
        DailyAction::StepMonth(-1),
        DailyAction::SelectEvent("ev-1".to_owned()),
        DailyAction::OpenMeetingUrl("https://meet.example/abc".to_owned()),
        DailyAction::RefreshCalendars,
        DailyAction::AddLocalEvent {
            title: "Standup".to_owned(),
            start_unix_secs: 100,
            end_unix_secs: 200,
            all_day: false,
        },
        DailyAction::AddTodo {
            title: "Review PR".to_owned(),
            repeat: TodoRepeatRule::Daily,
            remind_at_unix_secs: None,
        },
        DailyAction::ToggleTodo("t-1".to_owned()),
        DailyAction::DeleteTodo("t-1".to_owned()),
        DailyAction::LogWater(250),
        DailyAction::UndoWater,
        DailyAction::AckHealthReminder(HealthKind::Water),
        DailyAction::ToggleFocusDnd,
    ];
    for action in daily_actions {
        roundtrip(&action);
    }
}

// ---------------------------------------------------------------------------
// sense.rs
// ---------------------------------------------------------------------------

#[test]
fn sense_privacy_truth_table_telemetry_compat_and_actions() {
    assert_eq!(ImAppKind::default(), ImAppKind::WeChat);
    for app in [
        ImAppKind::WeChat,
        ImAppKind::Qq,
        ImAppKind::Feishu,
        ImAppKind::DingTalk,
        ImAppKind::WeCom,
    ] {
        assert!(!app.display_name().is_empty());
        roundtrip(&app);
    }

    // Exhaustive 8-state truth table for PrivacyIndicatorState::any_active.
    for mask in 0u8..8 {
        let state = PrivacyIndicatorState {
            camera_active: (mask & 1) != 0,
            camera_process: ((mask & 1) != 0).then(|| "zoom.exe".to_owned()),
            mic_active: (mask & 2) != 0,
            mic_process: ((mask & 2) != 0).then(|| "discord.exe".to_owned()),
            screen_share_active: (mask & 4) != 0,
            screen_share_process: ((mask & 4) != 0).then(|| "obs64.exe".to_owned()),
        };
        assert_eq!(state.any_active(), mask != 0);
        roundtrip(&state);
    }

    assert_eq!(WirelessTransport::default(), WirelessTransport::Bluetooth);
    roundtrip(&WirelessTransport::Bluetooth);
    roundtrip(&WirelessTransport::Receiver24Ghz);

    // Minimal legacy SysPerfSnapshot without rich NanoMonitor fields deserializes cleanly.
    let legacy_perf: SysPerfSnapshot = serde_json::from_value(json!({
        "active_subtab": 0,
        "cpu_percent": 12.5,
        "gpu_percent": 4.0,
        "gpu_vram_text": "1.2 GB",
        "memory_percent": 55.0,
        "memory_text": "17.6 / 32 GB",
        "disk_percent": 3.0,
        "disk_io_text": "12 MB/s",
        "down_kbps": 120.5,
        "up_kbps": 24.0,
        "top_processes": [{"pid": 100, "name": "rust-analyzer", "cpu_percent": 8.0, "memory_mb": 1024}],
        "dev_ports": [{"protocol": "TCP", "port": 3000, "pid": 200, "process_name": "node.exe"}],
        "proxy": {"tun_active": true, "proxy_label": "Clash", "exit_region": "JP", "latency_ms": 42}
    }))
    .expect("legacy SysPerfSnapshot");
    assert_eq!(legacy_perf.top_processes.len(), 1);
    assert_eq!(legacy_perf.dev_ports[0].port, 3000);
    assert!(legacy_perf.proxy.tun_active);
    assert!(legacy_perf.proxy.network_name.is_empty());
    assert!(legacy_perf.cpu_history.is_empty());
    assert_eq!(legacy_perf.mem_pressure, 0);

    let full_devices = SenseDevicesSnapshot {
        active_subtab: 1,
        messages_subtab: 1,
        wireless_devices: vec![WirelessDeviceEntry {
            device_id: "bt-1".to_owned(),
            name: "AirPods Pro".to_owned(),
            category: "audio".to_owned(),
            transport: WirelessTransport::Bluetooth,
            connected: true,
            battery_percent: Some(85),
            low_battery: false,
            pin_on_resident_bar: true,
        }],
        im_unreads: vec![ImUnreadEntry {
            id: "im-1".to_owned(),
            app: ImAppKind::WeChat,
            account_label: "Main".to_owned(),
            unread_count: 3,
            preview_text: Some("Hi".to_owned()),
            target_hwnd: 0x1234,
        }],
        privacy: PrivacyIndicatorState {
            mic_active: true,
            mic_process: Some("teams.exe".to_owned()),
            ..Default::default()
        },
        caps_lock_on: true,
        ime_label: "中".to_owned(),
    };
    roundtrip(&full_devices);
    roundtrip(&NetworkProxySummary::default());
    roundtrip(&TopProcessEntry {
        pid: 12,
        name: "cargo.exe".to_owned(),
        cpu_percent: 99.5,
        memory_mb: 512,
    });
    roundtrip(&ListeningPortEntry {
        protocol: "UDP".to_owned(),
        port: 5353,
        pid: 88,
        process_name: "mdns".to_owned(),
    });

    let sense_actions = [
        SenseAction::SetPerfSubTab(1),
        SenseAction::SetDevicesSubTab(1),
        SenseAction::SetMessagesSubTab(1),
        SenseAction::OpenNanoMonitor,
        SenseAction::ReleaseDevPort {
            pid: 200,
            port: 3000,
        },
        SenseAction::FocusImWindow(999),
        SenseAction::FocusImApp {
            app: ImAppKind::Feishu,
            hwnd: 1024,
        },
        SenseAction::ClearImUnread("im-1".to_owned()),
        SenseAction::ClearAllImUnreads,
        SenseAction::ToggleWirelessPin("bt-1".to_owned()),
        SenseAction::RefreshWireless,
        SenseAction::RefreshNetworkProxy,
        SenseAction::MuteMic,
        SenseAction::ToggleCaptureExclude,
        SenseAction::CancelLiveActivity("job-1".to_owned()),
    ];
    for action in sense_actions {
        roundtrip(&action);
    }
}

// ---------------------------------------------------------------------------
// shelf.rs
// ---------------------------------------------------------------------------

#[test]
fn shelf_snapshot_models_and_all_actions_roundtrip() {
    assert_eq!(ShelfSubTab::default(), ShelfSubTab::Shelf);
    assert_eq!(ClipboardKind::default(), ClipboardKind::Text);
    roundtrip(&ShelfSubTab::Shelf);
    roundtrip(&ShelfSubTab::Clipboard);
    roundtrip(&ClipboardKind::Text);
    roundtrip(&ClipboardKind::ImageThumb);

    let snap = ShelfClipSnapshot {
        active_tab: ShelfSubTab::Clipboard,
        files: vec![ShelfFileEntry {
            id: "f-1".to_owned(),
            path: r"C:\Users\demo\report.pdf".to_owned(),
            display_name: "report.pdf".to_owned(),
            extension: "pdf".to_owned(),
            is_dir: false,
            is_image: false,
            size_bytes: 128_000,
            added_unix_secs: 1_700_000_000,
        }],
        clipboard_items: vec![
            ClipboardItem {
                id: "c-1".to_owned(),
                kind: ClipboardKind::Text,
                preview: "hello world".to_owned(),
                payload: "hello world".to_owned(),
                source_app: "Code.exe".to_owned(),
                pinned: true,
                captured_unix_secs: 1_700_000_010,
            },
            ClipboardItem {
                id: "c-2".to_owned(),
                kind: ClipboardKind::ImageThumb,
                preview: "1920x1080 PNG".to_owned(),
                payload: r"C:\Temp\thumb.png".to_owned(),
                source_app: "NanoShot".to_owned(),
                pinned: false,
                captured_unix_secs: 1_700_000_020,
            },
        ],
        clipboard_enabled: true,
        last_feedback: Some("Copied".to_owned()),
    };
    roundtrip(&snap);
    assert_eq!(ShelfClipSnapshot::default().active_tab, ShelfSubTab::Shelf);

    let shelf_actions = [
        ShelfAction::SwitchTab(ShelfSubTab::Clipboard),
        ShelfAction::AddFiles(vec![r"C:\a.txt".to_owned(), r"C:\b.png".to_owned()]),
        ShelfAction::OpenFile("f-1".to_owned()),
        ShelfAction::RevealInNanoFiles("f-1".to_owned()),
        ShelfAction::CopyFilePath("f-1".to_owned()),
        ShelfAction::RemoveFile("f-1".to_owned()),
        ShelfAction::ClearFiles,
        ShelfAction::PackFilesArchive {
            format: "zip".to_owned(),
        },
        ShelfAction::SyncToNanoFilesShelf,
        ShelfAction::OcrExtractText {
            path_or_clip_id: "c-2".to_owned(),
        },
        ShelfAction::PinImageToDesktop {
            path_or_clip_id: "c-2".to_owned(),
        },
        ShelfAction::CopyClipItem("c-1".to_owned()),
        ShelfAction::TogglePinClipItem("c-1".to_owned()),
        ShelfAction::DeleteClipItem("c-2".to_owned()),
        ShelfAction::ClearUnpinnedClips,
    ];
    for action in shelf_actions {
        roundtrip(&action);
    }
}

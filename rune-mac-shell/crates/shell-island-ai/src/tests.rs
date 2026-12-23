//! Unit tests covering all 14 provider adapters, billing/relay JSON parsers, SSRF localhost
//! policy enforcement, DPAPI encrypted session storage, read-only local cache ingestion,
//! `AiAgentWatcher` state transitions, and `AiHubService` resident-bar pinning.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use shell_island_core::{
    AiAction, AiAgentKind, AiAgentStatus, AiProviderKind, AiQuotaEntry, AiRelayScriptConfig,
    IslandAction, IslandAlertKind, IslandModuleId, IslandServiceProvider,
};
use uuid::Uuid;

use crate::adapter::{
    ALL_PROVIDERS, AdapterRegistry, AiAccountConfig, AiQuotaAdapter, QuotaQueryContext,
    format_reset_countdown, format_thousands,
};
use crate::agent_probe_win::{
    AGENT_THINKING_MTIME_SECS, AgentActivityMtimes, ProcessAgentSpec, ProcessSnapshot,
    build_process_activity_hint, latest_activity_mtime_secs, probe_agents_from_snapshot,
};
use crate::agent_watcher::{
    AgentHintSignal, AiAgentWatcher, ObservedWindow, classify_window, read_hint_files_in_dir,
};
use crate::credentials::{
    AiSecretPayload, CredentialStore, MemoryCredentialStore, read_encrypted_session_file,
    write_encrypted_session_file,
};
use crate::providers::antigravity_cli::{
    agy_group_selector_for_account, antigravity_cli_state_dir, find_agy_executable,
    parse_agy_usage_json,
};
use crate::providers::api_billing::{
    parse_coding_plan_json, parse_deepseek_balance_json, parse_minimax_coding_plan_json,
};
use crate::providers::local_clients::{
    parse_antigravity_cache_json, parse_claude_cache_json, parse_codex_cache_json,
    parse_generic_session_quota, parse_kiro_cache_json,
};
use crate::providers::local_probe::{probe_claude_local_dir, probe_codex_local_dir};
use crate::providers::relay::{
    RelayDialect, RelayUrlPolicy, extract_json_f64, extract_json_path, parse_relay_response,
    validate_relay_url,
};
use crate::service::{
    AiHubService, DEFAULT_ACCOUNTS_FILE_NAME, default_accounts_storage_path,
    discover_local_ai_accounts,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("shell-island-ai-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn registry_covers_all_14_providers_and_routes_cleanly() {
    let registry = AdapterRegistry::with_builtin_adapters();
    let supported = registry.supported_providers();
    assert_eq!(supported.len(), 14);
    for provider in ALL_PROVIDERS {
        assert!(
            registry.adapter(provider).is_some(),
            "missing built-in adapter for {provider:?}"
        );
    }

    // Verify routing every provider without configured secrets/caches degrades gracefully
    // instead of panicking.
    let creds = MemoryCredentialStore::new();
    let missing_file = std::env::temp_dir().join(format!("nonexistent-{}.json", Uuid::new_v4()));
    for provider in ALL_PROVIDERS {
        let mut account = AiAccountConfig::new(provider, provider.display_name());
        account.local_cache_override = Some(missing_file.clone());
        let ctx = QuotaQueryContext {
            account: &account,
            credentials: &creds,
            now_unix_secs: 1_750_000_000,
        };
        let entry = registry.fetch_for_account(&ctx);
        assert_eq!(entry.provider, provider);
        assert_eq!(entry.account_id, account.account_id);
        assert!(!entry.primary_text.is_empty());
    }
}

#[test]
fn deepseek_balance_parser_handles_cny_breakdown_and_unavailable_state() {
    let payload = json!({
        "is_available": true,
        "balance_infos": [
            {
                "currency": "USD",
                "total_balance": "5.00",
                "granted_balance": "0.00",
                "topped_up_balance": "5.00"
            },
            {
                "currency": "CNY",
                "total_balance": "42.50",
                "granted_balance": "10.00",
                "topped_up_balance": "32.50"
            }
        ]
    });

    let parsed = parse_deepseek_balance_json(&payload).expect("parse deepseek CNY balance");
    assert_eq!(parsed.primary_remaining_01, None);
    assert_eq!(parsed.primary_text, "余额 ¥42.50");
    assert_eq!(parsed.secondary_text, "充值 ¥32.50 · 赠送 ¥10.00");

    let empty = json!({
        "is_available": false,
        "balance_infos": [
            {
                "currency": "USD",
                "total_balance": "0.00",
                "granted_balance": "0.00",
                "topped_up_balance": "0.00"
            }
        ]
    });
    let depleted = parse_deepseek_balance_json(&empty).expect("parse depleted balance");
    assert_eq!(depleted.primary_text, "余额不足 $0.00");
}

#[test]
fn coding_plan_and_minimax_parsers_format_ratio_and_countdown() {
    let now = 1_750_000_000i64;
    let glm = json!({
        "data": {
            "remaining": 720,
            "total": 1000,
            "unit": "次",
            "window_label": "5h",
            "plan_name": "GLM Pro",
            "reset_at": now + 2 * 3600 + 15 * 60
        }
    });
    let parsed_glm = parse_coding_plan_json(AiProviderKind::GlmCodingPlan, &glm, now)
        .expect("parse GLM coding plan");
    assert!((parsed_glm.primary_remaining_01.unwrap() - 0.72).abs() < 0.001);
    assert_eq!(parsed_glm.primary_text, "5h 剩余 72%");
    assert_eq!(parsed_glm.secondary_text, "720 / 1,000 次 · GLM Pro");
    assert_eq!(parsed_glm.reset_countdown_text, "2h15m 重置");

    let minimax = json!({
        "base_resp": { "status_code": 0, "status_msg": "success" },
        "model_remains": [
            {
                "model_name": "MiniMax-M2.5",
                "current_interval_total_count": 300,
                "current_interval_usage_count": 210,
                "remains_time": 5_400_000
            }
        ]
    });
    let parsed_mm = parse_minimax_coding_plan_json(&minimax, now).expect("parse MiniMax");
    assert!((parsed_mm.primary_remaining_01.unwrap() - 0.70).abs() < 0.001);
    assert_eq!(parsed_mm.primary_text, "5h 剩余 70%");
    assert_eq!(parsed_mm.secondary_text, "210 / 300 · MiniMax-M2.5");
    assert_eq!(parsed_mm.reset_countdown_text, "1h30m 重置");
}

#[test]
fn relay_parsers_cover_one_api_new_api_sub2api_and_custom_json_path() {
    let now = 1_750_000_000i64;
    let default_cfg = AiRelayScriptConfig {
        endpoint_url: "https://relay.example.com/api/user/self".to_owned(),
        currency_symbol: "$".to_owned(),
        ..AiRelayScriptConfig::default()
    };

    let new_api_json = json!({
        "success": true,
        "data": {
            "quota": 2_500_000,
            "used_quota": 7_500_000,
            "bonus_quota": 500_000,
            "aff_quota": 0
        }
    });
    let (dialect, parsed) =
        parse_relay_response(&new_api_json, &default_cfg, now).expect("parse New API");
    assert_eq!(dialect, RelayDialect::NewApi);
    assert!((parsed.primary_remaining_01.unwrap() - 0.25).abs() < 0.001);
    assert_eq!(parsed.primary_text, "余额 $5.00");
    assert!(parsed.secondary_text.contains("已用 $15.00"));
    assert!(parsed.secondary_text.contains("赠送 $1.00"));
    assert!(parsed.secondary_text.contains("New API"));

    let sub2api_json = json!({
        "subscription": {
            "remaining": 30.0,
            "used": 20.0,
            "total": 50.0,
            "reset_at": now + 3600
        }
    });
    let (dialect, parsed) =
        parse_relay_response(&sub2api_json, &default_cfg, now).expect("parse Sub2API");
    assert_eq!(dialect, RelayDialect::Sub2Api);
    assert!((parsed.primary_remaining_01.unwrap() - 0.60).abs() < 0.001);
    assert_eq!(parsed.primary_text, "剩余 $30.00");
    assert_eq!(parsed.reset_countdown_text, "1h 重置");

    let custom_cfg = AiRelayScriptConfig {
        endpoint_url: "https://custom.example.com/quota".to_owned(),
        json_remaining_path: "$.data.wallets[0].remaining".to_owned(),
        json_used_path: "data.wallets[0].used".to_owned(),
        currency_symbol: "¥".to_owned(),
        allow_localhost: false,
    };
    let custom_json = json!({
        "data": {
            "wallets": [
                { "remaining": "60.50", "used": "39.50" }
            ]
        }
    });
    assert!(extract_json_path(&custom_json, "$.data.wallets[0].remaining").is_some());
    assert_eq!(
        extract_json_f64(&custom_json, "data.wallets[0].used"),
        Some(39.5)
    );
    let (dialect, parsed) =
        parse_relay_response(&custom_json, &custom_cfg, now).expect("parse custom JSON path");
    assert_eq!(dialect, RelayDialect::CustomPath);
    assert!((parsed.primary_remaining_01.unwrap() - 0.605).abs() < 0.001);
    assert_eq!(parsed.primary_text, "剩余 ¥60.50");
    assert!(parsed.secondary_text.contains("已用 ¥39.50"));
}

#[test]
fn ssrf_policy_enforces_localhost_opt_in_and_blocks_private_networks() {
    let strict = RelayUrlPolicy {
        allow_localhost: false,
    };
    let local_ok = RelayUrlPolicy {
        allow_localhost: true,
    };

    for loopback_url in [
        "http://localhost:8080/api/user/self",
        "http://127.0.0.1:3000/quota",
        "http://[::1]:8000/quota",
        "https://localhost:8443/quota",
    ] {
        assert!(
            validate_relay_url(loopback_url, strict).is_err(),
            "loopback URL {loopback_url} must be blocked when allow_localhost=false"
        );
        assert!(
            validate_relay_url(loopback_url, local_ok).is_ok(),
            "loopback URL {loopback_url} must be permitted when allow_localhost=true"
        );
    }

    // Private LAN, metadata, link-local, ULA, and IPv4-mapped IPv6 MUST ALWAYS be blocked.
    for private_url in [
        "http://192.168.1.10/api",
        "https://10.0.0.1/api",
        "https://172.16.0.5/api",
        "http://169.254.169.254/latest/meta-data/",
        "https://[::ffff:127.0.0.1]/api",
        "https://[fc00::1]/api",
        "https://printer.local/quota",
        "http://8.8.8.8/plaintext-public-disallowed",
    ] {
        assert!(
            validate_relay_url(private_url, strict).is_err(),
            "{private_url} must be blocked in strict mode"
        );
        assert!(
            validate_relay_url(private_url, local_ok).is_err(),
            "{private_url} must remain blocked even when allow_localhost=true"
        );
    }

    assert!(validate_relay_url("https://8.8.8.8/api/user/self", strict).is_ok());
}

#[test]
fn readonly_local_cache_adapters_parse_claude_antigravity_codex_kiro_without_modifying_files() {
    let temp = TempDirGuard::new("local-cache");
    let now = 1_750_000_000i64;

    // 1. Claude read-only cache file
    let claude_path = temp.path().join("claude_usage.json");
    let claude_content = serde_json::to_string_pretty(&json!({
        "plan": "Max 5x",
        "five_hour": {
            "utilization": 22.0,
            "resets_at": now + 2 * 3600 + 15 * 60
        },
        "seven_day": {
            "utilization": 36.0
        }
    }))
    .unwrap();
    fs::write(&claude_path, &claude_content).unwrap();

    let registry = AdapterRegistry::with_builtin_adapters();
    let creds = MemoryCredentialStore::new();
    let mut claude_acc = AiAccountConfig::with_id("acc-claude", AiProviderKind::Claude, "Claude 主力");
    claude_acc.local_cache_override = Some(claude_path.clone());
    let claude_entry = registry.fetch_for_account(&QuotaQueryContext {
        account: &claude_acc,
        credentials: &creds,
        now_unix_secs: now,
    });
    assert!(claude_entry.healthy);
    assert!((claude_entry.primary_remaining_01.unwrap() - 0.78).abs() < 0.001);
    assert_eq!(claude_entry.primary_text, "5h 剩余 78%");
    assert_eq!(claude_entry.secondary_text, "周额度 64% · Max 5x");
    assert_eq!(claude_entry.reset_countdown_text, "2h15m 重置");
    assert_eq!(
        fs::read_to_string(&claude_path).unwrap(),
        claude_content,
        "Claude cache file must remain strictly untouched"
    );

    // 2. Antigravity read-only cache file
    let agy_path = temp.path().join("antigravity_quota.json");
    let agy_content = serde_json::to_string_pretty(&json!({
        "plan": "Team Premium",
        "credits_remaining": 1240,
        "credits_total": 2000,
        "next_reset_unix": now + 45 * 60
    }))
    .unwrap();
    fs::write(&agy_path, &agy_content).unwrap();

    let mut agy_acc =
        AiAccountConfig::with_id("acc-agy", AiProviderKind::Antigravity, "Antigravity CLI");
    agy_acc.local_cache_override = Some(agy_path.clone());
    let agy_entry = registry.fetch_for_account(&QuotaQueryContext {
        account: &agy_acc,
        credentials: &creds,
        now_unix_secs: now,
    });
    assert!(agy_entry.healthy);
    assert!((agy_entry.primary_remaining_01.unwrap() - 0.62).abs() < 0.001);
    assert_eq!(agy_entry.primary_text, "剩余 1,240 积分");
    assert_eq!(agy_entry.secondary_text, "总额度 2,000 · Team Premium");
    assert_eq!(agy_entry.reset_countdown_text, "45m 重置");
    assert_eq!(
        fs::read_to_string(&agy_path).unwrap(),
        agy_content,
        "Antigravity cache file must remain strictly untouched"
    );

    // 3. Direct parser checks for Codex, Kiro, and expired Kimi session hint
    let codex_parsed = parse_codex_cache_json(
        &json!({
            "plan_type": "Pro",
            "rate_limits": {
                "primary": { "used_percent": 15.0, "resets_at": now + 3600 },
                "secondary": { "used_percent": 40.0 }
            }
        }),
        now,
    )
    .expect("parse codex cache");
    assert_eq!(codex_parsed.primary_text, "5h 剩余 85%");
    assert_eq!(codex_parsed.secondary_text, "周额度 60% · Pro");

    let kiro_parsed = parse_kiro_cache_json(
        &json!({
            "vibe_credits": 300,
            "spec_credits": 120,
            "credits_limit": 500
        }),
        now,
    )
    .expect("parse kiro cache");
    assert_eq!(kiro_parsed.primary_text, "剩余 420 / 500 点");
    assert_eq!(kiro_parsed.secondary_text, "Vibe 300 · Spec 120");

    let expired_kimi =
        parse_generic_session_quota(AiProviderKind::Kimi, &json!({ "expired": true }), now);
    assert!(expired_kimi.is_err());
    assert!(parse_claude_cache_json(&json!({ "logged_in": false }), now).is_err());
    assert!(parse_antigravity_cache_json(&json!({ "status": "expired" }), now).is_err());
}

#[test]
fn dpapi_encrypted_session_file_roundtrip_never_writes_plaintext() {
    let temp = TempDirGuard::new("dpapi");
    let file_path = temp.path().join("acc-secret.dpapi.json");
    let secret = AiSecretPayload {
        api_key: Some("sk-super-secret-deepseek-998877".to_owned()),
        cookie: Some("session_id=top_secret_cookie_xyz".to_owned()),
        access_token: Some("eyJhbGciOiJIUzI1NiJ9.payload.sig".to_owned()),
        extra_headers: vec![("New-Api-User".to_owned(), "42".to_owned())],
    };

    // Debug output must redact raw secrets.
    let debug_str = format!("{secret:?}");
    assert!(!debug_str.contains("sk-super-secret-deepseek-998877"));
    assert!(!debug_str.contains("top_secret_cookie_xyz"));

    write_encrypted_session_file(&file_path, "acc-secret", &secret)
        .expect("write DPAPI encrypted session");
    let raw_on_disk = fs::read_to_string(&file_path).expect("read ciphertext envelope");
    assert!(!raw_on_disk.contains("sk-super-secret-deepseek-998877"));
    assert!(!raw_on_disk.contains("top_secret_cookie_xyz"));
    assert!(!raw_on_disk.contains("eyJhbGciOiJIUzI1NiJ9"));

    let restored = read_encrypted_session_file(&file_path, "acc-secret")
        .expect("decrypt DPAPI session")
        .expect("session exists");
    assert_eq!(restored, secret);

    // Wrong account entropy must fail decryption.
    assert!(read_encrypted_session_file(&file_path, "wrong-account").is_err());
}

#[test]
fn agent_watcher_detects_all_5_agents_and_emits_alerts_on_thinking_transitions() {
    let now = 1_750_000_000i64;
    let windows = vec![
        ObservedWindow {
            hwnd: 1001,
            title: "⠋ Claude Code - NanoDock".to_owned(),
            class_name: "CASCADIA_HOSTING_WINDOW_CLASS".to_owned(),
            process_id: 10,
        },
        ObservedWindow {
            hwnd: 1002,
            title: "codex cli thinking - backend".to_owned(),
            class_name: "ConsoleWindowClass".to_owned(),
            process_id: 11,
        },
        ObservedWindow {
            hwnd: 1003,
            title: "lib.rs - NanoDock - Cursor".to_owned(),
            class_name: "Chrome_WidgetWin_1".to_owned(),
            process_id: 12,
        },
        ObservedWindow {
            hwnd: 1004,
            title: "Antigravity - Workspace".to_owned(),
            class_name: "Chrome_WidgetWin_1".to_owned(),
            process_id: 13,
        },
        ObservedWindow {
            hwnd: 1005,
            title: "app.tsx - web - Windsurf".to_owned(),
            class_name: "Chrome_WidgetWin_1".to_owned(),
            process_id: 14,
        },
    ];

    assert_eq!(
        classify_window(&windows[0], now).unwrap().kind,
        AiAgentKind::ClaudeCode
    );
    assert_eq!(
        classify_window(&windows[1], now).unwrap().kind,
        AiAgentKind::CodexCli
    );
    assert_eq!(
        classify_window(&windows[2], now).unwrap().kind,
        AiAgentKind::Cursor
    );
    assert_eq!(
        classify_window(&windows[3], now).unwrap().kind,
        AiAgentKind::Antigravity
    );
    assert_eq!(
        classify_window(&windows[4], now).unwrap().kind,
        AiAgentKind::Windsurf
    );

    let mut watcher = AiAgentWatcher::with_hint_dirs(Vec::new());
    let first_alerts = watcher.ingest_observations(&windows, &[], now);
    assert!(first_alerts.is_empty(), "initial Thinking poll must not emit alerts");
    assert_eq!(watcher.entries().len(), 5);

    // Transition Claude Code: Thinking -> Completed, Codex CLI: Thinking -> NeedsApproval.
    let updated_windows = vec![
        ObservedWindow {
            hwnd: 1001,
            title: "✓ Claude Code - NanoDock".to_owned(),
            class_name: "CASCADIA_HOSTING_WINDOW_CLASS".to_owned(),
            process_id: 10,
        },
        ObservedWindow {
            hwnd: 1002,
            title: "codex cli [Needs Approval] - backend".to_owned(),
            class_name: "ConsoleWindowClass".to_owned(),
            process_id: 11,
        },
    ];
    let alerts = watcher.ingest_observations(&updated_windows, &[], now + 5);
    assert_eq!(alerts.len(), 2);
    assert!(alerts.iter().all(|a| a.kind == IslandAlertKind::AiAgentDone));
    assert!(
        alerts
            .iter()
            .any(|a| a.title == "Claude Code 已完成"
                && a.action_payload.as_deref() == Some("focus_hwnd:1001"))
    );
    assert!(
        alerts
            .iter()
            .any(|a| a.title == "Codex CLI 等待审批"
                && a.action_payload.as_deref() == Some("focus_hwnd:1002"))
    );

    // Repeated poll in the same Completed / NeedsApproval state must NOT duplicate alerts.
    let repeat_alerts = watcher.ingest_observations(&updated_windows, &[], now + 10);
    assert!(repeat_alerts.is_empty());

    // Dismissing completed Claude Code removes it from visible list.
    let claude_session_id = watcher
        .entries()
        .iter()
        .find(|e| e.kind == AiAgentKind::ClaudeCode)
        .unwrap()
        .session_id
        .clone();
    assert!(watcher.dismiss_completed(&claude_session_id));
    assert!(
        watcher
            .entries()
            .iter()
            .all(|e| e.session_id != claude_session_id)
    );

    // Read-only hint file ingestion test.
    let hint_dir = TempDirGuard::new("agent-hints");
    let hint = AgentHintSignal {
        session_id: "hint-agy-1".to_owned(),
        kind: AiAgentKind::Antigravity,
        workspace_name: "NanoDock".to_owned(),
        status: AiAgentStatus::Thinking,
        status_detail: "正在编译验证".to_owned(),
        target_hwnd: Some(2048),
        updated_unix_secs: now + 20,
    };
    fs::write(
        hint_dir.path().join("agy.json"),
        serde_json::to_string(&hint).unwrap(),
    )
    .unwrap();
    let read_back = read_hint_files_in_dir(hint_dir.path(), now + 25);
    assert_eq!(read_back.len(), 1);
    assert_eq!(read_back[0].session_id, "hint-agy-1");
}

struct CountingStubAdapter {
    provider: AiProviderKind,
    calls: Arc<AtomicUsize>,
}

impl AiQuotaAdapter for CountingStubAdapter {
    fn provider(&self) -> AiProviderKind {
        self.provider
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        AiQuotaEntry {
            account_id: ctx.account.account_id.clone(),
            provider: ctx.account.provider,
            label: ctx.account.label.clone(),
            accent_rgb: ctx.account.accent_rgb,
            pin_on_resident_bar: ctx.account.pin_on_resident_bar,
            primary_remaining_01: Some(0.82),
            primary_text: format!("5h 剩余 82% (#{n})"),
            secondary_text: "测试适配器".to_owned(),
            reset_countdown_text: format_reset_countdown(ctx.now_unix_secs + 3600, ctx.now_unix_secs),
            quota_bars: Vec::new(),
            healthy: true,
            error_hint: None,
            updated_unix_secs: ctx.now_unix_secs,
        }
    }
}

#[test]
fn hub_service_handles_resident_pin_subtabs_debounce_and_agent_alerts() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = AdapterRegistry::with_builtin_adapters();
    registry.register(Arc::new(CountingStubAdapter {
        provider: AiProviderKind::Claude,
        calls: Arc::clone(&calls),
    }));

    let mut acc = AiAccountConfig::with_id("claude-main", AiProviderKind::Claude, "Claude 工作号");
    acc.accent_rgb = [255, 120, 60];
    acc.pin_on_resident_bar = false;

    let service = AiHubService::with_components(
        vec![acc],
        registry,
        Arc::new(MemoryCredentialStore::new()),
        AiAgentWatcher::with_hint_dirs(Vec::new()),
    );
    service.set_debounce_window(Duration::from_secs(60), Duration::from_secs(60));
    assert_eq!(service.module_id(), IslandModuleId::Ai);

    // First debounced RefreshAll triggers adapter; immediate second RefreshAll is debounced.
    assert!(service.handle_action(&IslandAction::Ai(AiAction::RefreshAll)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(service.handle_action(&IslandAction::Ai(AiAction::RefreshAll)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Toggle resident bar pin via IslandAction bus.
    assert!(service.pinned_quotas().is_empty());
    assert!(service.handle_action(&IslandAction::Ai(AiAction::ToggleResidentPin(
        "claude-main".to_owned()
    ))));
    let pinned = service.pinned_quotas();
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].account_id, "claude-main");
    assert_eq!(pinned[0].accent_rgb, [255, 120, 60]);
    assert!(pinned[0].pin_on_resident_bar);

    // Subtab switching clamps to 0..=1.
    assert!(service.handle_action(&IslandAction::Ai(AiAction::SetSubTab(1))));
    assert_eq!(service.snapshot().active_subtab, 1);

    // Agent alert propagation through AiHubService::take_alerts().
    let t0 = 1_750_000_100i64;
    let w_thinking = [ObservedWindow {
        hwnd: 9001,
        title: "⏳ Antigravity - NanoDock".to_owned(),
        class_name: "Chrome_WidgetWin_1".to_owned(),
        process_id: 99,
    }];
    let w_done = [ObservedWindow {
        hwnd: 9001,
        title: "✅ Antigravity - NanoDock".to_owned(),
        class_name: "Chrome_WidgetWin_1".to_owned(),
        process_id: 99,
    }];
    assert!(service.ingest_agent_observations(&w_thinking, &[], t0).is_empty());
    let new_alerts = service.ingest_agent_observations(&w_done, &[], t0 + 10);
    assert_eq!(new_alerts.len(), 1);
    let drained = service.take_alerts();
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].kind, IslandAlertKind::AiAgentDone);
    assert!(service.take_alerts().is_empty());

    assert_eq!(format_thousands(1_240_500), "1,240,500");
}

#[test]
fn ai_accounts_persistence_roundtrip_across_mutations_and_default_path() {
    let default_path = default_accounts_storage_path();
    assert_eq!(
        default_path.file_name().and_then(|n| n.to_str()),
        Some(DEFAULT_ACCOUNTS_FILE_NAME)
    );
    assert_eq!(
        default_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str()),
        Some("rune-mac-shell")
    );

    let temp = TempDirGuard::new("ai-accounts-store");
    let store_path = temp.path().join("island_ai_accounts.json");

    let svc = AiHubService::with_components_and_storage(
        Vec::new(),
        AdapterRegistry::with_builtin_adapters(),
        Arc::new(MemoryCredentialStore::new()),
        AiAgentWatcher::with_hint_dirs(Vec::new()),
        Some(store_path.clone()),
    );

    let acc1 = AiAccountConfig::with_id("deepseek-1", AiProviderKind::DeepSeek, "DeepSeek 主力");
    let mut acc2 = AiAccountConfig::with_id("relay-1", AiProviderKind::RelayCustom, "中转站");
    acc2.relay = Some(AiRelayScriptConfig {
        endpoint_url: "https://relay.example.com/api/user/self".to_owned(),
        currency_symbol: "$".to_owned(),
        ..AiRelayScriptConfig::default()
    });

    svc.save_account_secret(
        "deepseek-1",
        &AiSecretPayload {
            api_key: Some("sk-never-write-to-accounts-json".to_owned()),
            ..AiSecretPayload::default()
        },
    )
    .expect("save secret");
    svc.upsert_account(acc1);
    svc.upsert_account(acc2);
    assert!(svc.set_account_appearance(
        "deepseek-1",
        Some("DeepSeek 生产".to_owned()),
        Some([12, 180, 240]),
    ));
    assert_eq!(svc.toggle_resident_pin("deepseek-1"), Some(true));

    let raw_json = fs::read_to_string(&store_path).expect("persisted ai accounts json");
    assert!(!raw_json.contains("sk-never-write-to-accounts-json"));
    assert!(raw_json.contains("DeepSeek 生产"));
    assert!(raw_json.contains("relay-1"));

    // Reload via `AiHubService::new_with_storage` and verify all metadata survived.
    let reloaded = AiHubService::new_with_storage(store_path.clone());
    let loaded_accounts = reloaded.accounts();
    assert_eq!(loaded_accounts.len(), 2);
    assert_eq!(loaded_accounts[0].account_id, "deepseek-1");
    assert_eq!(loaded_accounts[0].label, "DeepSeek 生产");
    assert_eq!(loaded_accounts[0].accent_rgb, [12, 180, 240]);
    assert!(loaded_accounts[0].pin_on_resident_bar);
    assert_eq!(loaded_accounts[1].account_id, "relay-1");

    // Removing an account updates the persisted file atomically.
    assert!(reloaded.remove_account("relay-1"));
    let reloaded_after_remove = AiHubService::new_with_storage(store_path);
    assert_eq!(reloaded_after_remove.accounts().len(), 1);
    assert_eq!(reloaded_after_remove.accounts()[0].account_id, "deepseek-1");
}

#[test]
fn ai_poll_agents_sync_reads_hints_outside_state_lock() {
    let hint_dir = TempDirGuard::new("agent-poll-unlocked");
    let now = crate::adapter::now_unix_secs();
    let hint = AgentHintSignal {
        session_id: "hint-unlocked-1".to_owned(),
        kind: AiAgentKind::ClaudeCode,
        workspace_name: "NanoDock".to_owned(),
        status: AiAgentStatus::Thinking,
        status_detail: "检查无锁轮询".to_owned(),
        target_hwnd: None,
        updated_unix_secs: now,
    };
    fs::write(
        hint_dir.path().join("claude.json"),
        serde_json::to_string(&hint).unwrap(),
    )
    .unwrap();

    let svc = AiHubService::with_components(
        Vec::new(),
        AdapterRegistry::with_builtin_adapters(),
        Arc::new(MemoryCredentialStore::new()),
        AiAgentWatcher::with_hint_dirs(vec![hint_dir.path().to_path_buf()]),
    );
    let _ = svc.poll_agents_sync();
    let snap = svc.snapshot();
    assert!(
        snap.agents
            .iter()
            .any(|a| a.session_id == "hint-unlocked-1" && a.status == AiAgentStatus::Thinking)
    );
}

#[test]
fn parse_agy_usage_json_extracts_gemini_and_3p_groups_with_countdowns() {
    let payload = json!({
        "status": "SUCCESS",
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.6278,
                                "reset_time": "2026-12-27T01:00:41Z"
                            },
                            {
                                "id": "gemini-5h",
                                "window": "5h",
                                "remaining_fraction": 0.8999,
                                "reset_time": "2026-12-22T17:03:19Z"
                            }
                        ]
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {
                                "id": "3p-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.5,
                                "reset_time": "2026-12-29T11:06:12Z"
                            },
                            {
                                "id": "3p-5h",
                                "window": "5h",
                                "remaining_fraction": 0.0,
                                "reset_time": "2026-12-22T16:06:12Z"
                            }
                        ]
                    }
                ]
            }
        }
    });

    // 2026-12-22T15:48:19Z -> 1h15m before 17:03:19Z, ~18m before 16:06:12Z
    let now = crate::adapter::parse_reset_timestamp("2026-12-22T15:48:19Z").unwrap();

    // Unified default parse returns all 4 bars (Gemini 5h/1 week + Claude & GPT 5h/1 week).
    let unified = parse_agy_usage_json(&payload, None, now).expect("parse unified Antigravity");
    assert_eq!(unified.quota_bars.len(), 4);
    assert_eq!(unified.quota_bars[0].label, "Gemini 5h");
    assert_eq!(unified.quota_bars[0].percent_text, "90%");
    assert_eq!(unified.quota_bars[0].reset_countdown_text, "1h15m 重置");
    assert_eq!(unified.quota_bars[1].label, "Gemini 1 week");
    assert_eq!(unified.quota_bars[1].percent_text, "63%");
    assert_eq!(unified.quota_bars[2].label, "Claude & GPT 5h");
    assert_eq!(unified.quota_bars[2].percent_text, "0%");
    assert_eq!(unified.quota_bars[2].reset_countdown_text, "18m 重置");
    assert_eq!(unified.quota_bars[3].label, "Claude & GPT 1 week");
    assert_eq!(unified.quota_bars[3].percent_text, "50%");

    let gemini =
        parse_agy_usage_json(&payload, Some("group:gemini"), now).expect("parse Gemini group");
    assert!((gemini.primary_remaining_01.unwrap() - 0.8999).abs() < 0.0005);
    assert_eq!(gemini.primary_text, "5h 剩余 90%");
    assert_eq!(gemini.secondary_text, "周额度 63%");
    assert_eq!(gemini.reset_countdown_text, "1h15m 重置");

    let third_party =
        parse_agy_usage_json(&payload, Some("group:3p"), now).expect("parse 3p group");
    assert!((third_party.primary_remaining_01.unwrap() - 0.0).abs() < 0.0005);
    assert_eq!(third_party.primary_text, "5h 剩余 0%");
    assert_eq!(third_party.secondary_text, "周额度 50%");
    assert_eq!(third_party.reset_countdown_text, "18m 重置");

    // Weekly-only fallback produces multi-day countdown.
    let weekly_only = json!({
        "status": "SUCCESS",
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.6278,
                                "reset_time": "2026-12-27T01:00:41Z"
                            }
                        ]
                    }
                ]
            }
        }
    });
    let parsed_weekly =
        parse_agy_usage_json(&weekly_only, Some("group:gemini"), now).expect("parse weekly only");
    assert_eq!(parsed_weekly.primary_text, "周额度 63%");
    assert_eq!(parsed_weekly.reset_countdown_text, "4d9h 重置");

    // Non-success status errors cleanly.
    assert!(parse_agy_usage_json(&json!({ "status": "UNAUTHENTICATED" }), None, now).is_err());

    // Account group selector convention checks.
    let acc_unified =
        AiAccountConfig::with_id("auto:antigravity", AiProviderKind::Antigravity, "Antigravity");
    let acc_gemini =
        AiAccountConfig::with_id("auto:antigravity:gemini", AiProviderKind::Antigravity, "G");
    let acc_3p_id =
        AiAccountConfig::with_id("auto:antigravity:3p", AiProviderKind::Antigravity, "3P");
    let mut acc_3p_custom =
        AiAccountConfig::with_id("custom-agy", AiProviderKind::Antigravity, "3P");
    acc_3p_custom.custom_endpoint = Some("group:3p".to_owned());
    assert_eq!(agy_group_selector_for_account(&acc_unified), "group:all");
    assert_eq!(agy_group_selector_for_account(&acc_gemini), "group:gemini");
    assert_eq!(agy_group_selector_for_account(&acc_3p_id), "group:3p");
    assert_eq!(agy_group_selector_for_account(&acc_3p_custom), "group:3p");
}

#[test]
fn hub_service_polls_immediately_on_start_and_notifies_on_change() {
    let calls = Arc::new(AtomicUsize::new(0));
    let on_change_hits = Arc::new(AtomicUsize::new(0));

    let mut registry = AdapterRegistry::with_builtin_adapters();
    registry.register(Arc::new(CountingStubAdapter {
        provider: AiProviderKind::Antigravity,
        calls: Arc::clone(&calls),
    }));

    let acc = AiAccountConfig::with_id(
        "auto:antigravity:gemini",
        AiProviderKind::Antigravity,
        "Antigravity · Gemini",
    );
    let svc = AiHubService::with_components(
        vec![acc],
        registry,
        Arc::new(MemoryCredentialStore::new()),
        AiAgentWatcher::with_hint_dirs(Vec::new()),
    );
    // Long interval proves startup poll fires immediately without waiting 300s.
    svc.set_poll_intervals(Duration::from_secs(300), Duration::from_secs(60));
    let hits_clone = Arc::clone(&on_change_hits);
    svc.set_on_change(move || {
        hits_clone.fetch_add(1, Ordering::SeqCst);
    });

    svc.start();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while calls.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    svc.stop();

    assert!(
        calls.load(Ordering::SeqCst) >= 1,
        "background worker must perform an immediate initial quota poll on start"
    );
    assert!(
        on_change_hits.load(Ordering::SeqCst) >= 1,
        "set_on_change callback must fire after quota refresh"
    );
    let snap = svc.snapshot();
    assert_eq!(snap.quotas.len(), 1);
    assert!(snap.quotas[0].primary_text.starts_with("5h 剩余 82%"));
}

#[test]
fn local_auto_discovery_respects_in_memory_isolation_and_dismissed_auto_ids() {
    // In-memory `AiHubService::new()` must stay empty and not be polluted by host CLIs.
    let in_mem = AiHubService::new();
    assert!(in_mem.accounts().is_empty());

    let temp = TempDirGuard::new("auto-discover-dismiss");
    let store_path = temp.path().join("island_ai_accounts.json");
    let svc = AiHubService::with_components_and_storage(
        Vec::new(),
        AdapterRegistry::with_builtin_adapters(),
        Arc::new(MemoryCredentialStore::new()),
        AiAgentWatcher::with_hint_dirs(Vec::new()),
        Some(store_path.clone()),
    );

    let fake_discovered = vec![
        AiAccountConfig::with_id(
            "auto:antigravity",
            AiProviderKind::Antigravity,
            "Antigravity",
        ),
        AiAccountConfig::with_id("auto:claude", AiProviderKind::Claude, "Claude"),
    ];
    assert_eq!(svc.merge_discovered_accounts(fake_discovered.clone()), 2);
    assert_eq!(svc.accounts().len(), 2);

    // Removing an auto account records it as dismissed so future discovery does not re-add it.
    assert!(svc.remove_account("auto:claude"));
    assert_eq!(svc.merge_discovered_accounts(fake_discovered.clone()), 0);
    assert_eq!(svc.accounts().len(), 1);

    // Reloading preserves the dismissed list across restarts.
    let reloaded = AiHubService::new_with_storage(store_path.clone());
    assert_eq!(reloaded.merge_discovered_accounts(fake_discovered), 0);
    assert_eq!(reloaded.accounts().len(), 1);
    assert_eq!(reloaded.accounts()[0].account_id, "auto:antigravity");

    // Legacy split Antigravity accounts on disk migrate into a single unified account.
    let legacy_path = temp.path().join("legacy_split_accounts.json");
    let legacy_accounts = vec![
        AiAccountConfig::with_id(
            "auto:antigravity:gemini",
            AiProviderKind::Antigravity,
            "Antigravity · Gemini",
        ),
        AiAccountConfig::with_id(
            "auto:antigravity:3p",
            AiProviderKind::Antigravity,
            "Antigravity · Claude/GPT",
        ),
    ];
    fs::write(&legacy_path, serde_json::to_string(&legacy_accounts).unwrap()).unwrap();
    let migrated = AiHubService::new_with_storage(legacy_path);
    assert_eq!(migrated.accounts().len(), 1);
    assert_eq!(migrated.accounts()[0].account_id, "auto:antigravity");
    assert_eq!(migrated.accounts()[0].label, "Antigravity");

    // If `agy.exe` + `~/.gemini/antigravity-cli` exist on this host, discovery returns one unified account.
    if find_agy_executable().is_some() && antigravity_cli_state_dir().is_some() {
        let live = discover_local_ai_accounts();
        let agy_accounts: Vec<_> = live
            .iter()
            .filter(|a| a.provider == AiProviderKind::Antigravity)
            .collect();
        assert_eq!(agy_accounts.len(), 1);
        assert_eq!(agy_accounts[0].account_id, "auto:antigravity");
        assert_eq!(agy_accounts[0].label, "Antigravity");
        assert!(agy_accounts[0].pin_on_resident_bar);
    }
}

#[test]
fn dimo_window_and_process_activity_hints_transition_thinking_to_completed_and_idle() {
    let now = 1_750_000_500i64;
    let dimo_win = ObservedWindow {
        hwnd: 7777,
        title: "NanoDock | Dimo".to_owned(),
        class_name: "Chrome_WidgetWin_1".to_owned(),
        process_id: 4200,
    };

    let classified = classify_window(&dimo_win, now).expect("classify Dimo host window");
    assert_eq!(classified.kind, AiAgentKind::Antigravity);
    assert_eq!(classified.workspace_name, "NanoDock");
    assert_eq!(classified.target_hwnd, 7777);

    // Activity mtime scan on a real temp directory.
    let act_dir = TempDirGuard::new("agent-mtime");
    let sub = act_dir.path().join("conversations");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("session.pb"), b"live").unwrap();
    assert!(latest_activity_mtime_secs(&[(sub, 1)]).is_some());

    // Recent mtime -> Thinking; stale mtime -> Idle; coexisting Claude hint does not clobber Antigravity.
    let agy_spec = ProcessAgentSpec {
        session_id: "proc:antigravity",
        kind: AiAgentKind::Antigravity,
        default_workspace: "Antigravity CLI",
        thinking_detail: "Antigravity 正在推理与执行",
        idle_detail: "Antigravity CLI 运行中",
    };
    let agy_thinking = build_process_activity_hint(agy_spec, Some(&dimo_win), Some(now - 5), now);
    assert_eq!(agy_thinking.status, AiAgentStatus::Thinking);
    assert_eq!(agy_thinking.workspace_name, "NanoDock");
    assert_eq!(agy_thinking.target_hwnd, Some(7777));

    let claude_spec = ProcessAgentSpec {
        session_id: "proc:claude-code",
        kind: AiAgentKind::ClaudeCode,
        default_workspace: "Claude Code",
        thinking_detail: "Claude Code 正在推理与执行",
        idle_detail: "Claude Code 运行中",
    };
    let claude_idle = build_process_activity_hint(
        claude_spec,
        Some(&dimo_win),
        Some(now - AGENT_THINKING_MTIME_SECS - 40),
        now,
    );
    assert_eq!(claude_idle.status, AiAgentStatus::Idle);

    let mut watcher = AiAgentWatcher::with_hint_dirs(Vec::new());
    let a0 = watcher.ingest_observations(
        std::slice::from_ref(&dimo_win),
        &[agy_thinking, claude_idle.clone()],
        now,
    );
    assert!(a0.is_empty());
    assert_eq!(watcher.entries().len(), 2, "Antigravity and Claude must not clobber each other");
    assert!(watcher.entries().iter().any(|e| {
        e.kind == AiAgentKind::Antigravity
            && e.status == AiAgentStatus::Thinking
            && e.target_hwnd == 7777
    }));
    assert!(watcher.entries().iter().any(|e| {
        e.kind == AiAgentKind::ClaudeCode && e.status == AiAgentStatus::Idle
    }));

    // Activity stops (mtime ages past 20s -> Idle) => promotes to Completed for 60s + emits 1 alert.
    let agy_idle = build_process_activity_hint(agy_spec, Some(&dimo_win), Some(now - 5), now + 30);
    assert_eq!(agy_idle.status, AiAgentStatus::Idle);

    let a1 = watcher.ingest_observations(
        std::slice::from_ref(&dimo_win),
        &[agy_idle.clone(), claude_idle.clone()],
        now + 30,
    );
    assert_eq!(a1.len(), 1);
    assert_eq!(a1[0].kind, IslandAlertKind::AiAgentDone);
    assert_eq!(a1[0].title, "Antigravity 已完成");
    assert_eq!(a1[0].action_payload.as_deref(), Some("focus_hwnd:7777"));
    assert!(watcher.entries().iter().any(|e| {
        e.kind == AiAgentKind::Antigravity && e.status == AiAgentStatus::Completed
    }));

    // Within 60s hold window: remains Completed without re-emitting alert.
    let a2 = watcher.ingest_observations(
        std::slice::from_ref(&dimo_win),
        &[agy_idle.clone(), claude_idle.clone()],
        now + 60,
    );
    assert!(a2.is_empty());
    assert!(watcher.entries().iter().any(|e| {
        e.kind == AiAgentKind::Antigravity && e.status == AiAgentStatus::Completed
    }));

    // After 60s hold window expires: calmly settles back to Idle.
    let a3 = watcher.ingest_observations(std::slice::from_ref(&dimo_win), &[agy_idle, claude_idle], now + 95);
    assert!(a3.is_empty());
    assert!(watcher.entries().iter().any(|e| {
        e.kind == AiAgentKind::Antigravity && e.status == AiAgentStatus::Idle
    }));
}

#[test]
fn component_library_account_management_api_summaries_upsert_delete_and_arc_callback() {
    let temp = TempDirGuard::new("gallery-account-api");
    let store_path = temp.path().join("island_ai_accounts.json");
    let creds = Arc::new(MemoryCredentialStore::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = AdapterRegistry::with_builtin_adapters();
    registry.register(Arc::new(CountingStubAdapter {
        provider: AiProviderKind::DeepSeek,
        calls: Arc::clone(&calls),
    }));

    let svc = AiHubService::with_components_and_storage(
        Vec::new(),
        registry,
        Arc::clone(&creds) as Arc<dyn crate::credentials::CredentialStore>,
        AiAgentWatcher::with_hint_dirs(Vec::new()),
        Some(store_path),
    );
    let change_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&change_hits);
    svc.set_on_change_arc(Arc::new(move || {
        hits_clone.fetch_add(1, Ordering::SeqCst);
    }));

    // Upsert API-key account with secret.
    let mut ds = AiAccountConfig::with_id("ds-1", AiProviderKind::DeepSeek, "DeepSeek 生产");
    ds.custom_endpoint = Some("https://api.deepseek.com/user/balance".to_owned());
    ds.pin_on_resident_bar = true;
    svc.upsert_account_with_secret(ds, Some("sk-test-deepseek-key"))
        .expect("upsert with api key");
    let saved_ds = creds.load_secret("ds-1").unwrap().expect("secret stored");
    assert_eq!(saved_ds.api_key.as_deref(), Some("sk-test-deepseek-key"));

    // Upsert cookie-based account detects cookie format cleanly.
    let mut kimi = AiAccountConfig::with_id("kimi-1", AiProviderKind::Kimi, "");
    kimi.custom_endpoint = Some("https://kimi.example.com/quota".to_owned());
    svc.upsert_account_with_secret(kimi, Some("session=abc; token=xyz"))
        .expect("upsert with cookie");
    let saved_kimi = creds.load_secret("kimi-1").unwrap().expect("cookie stored");
    assert_eq!(saved_kimi.cookie.as_deref(), Some("session=abc; token=xyz"));

    // Refresh updates summary status_text & healthy state.
    let _ = svc.refresh_account_sync("ds-1");
    let summaries = svc.account_summaries();
    assert_eq!(summaries.len(), 2);
    assert_eq!(summaries[0].account_id, "ds-1");
    assert_eq!(summaries[0].label, "DeepSeek 生产");
    assert_eq!(
        summaries[0].endpoint_url,
        "https://api.deepseek.com/user/balance"
    );
    assert!(summaries[0].pin_on_resident_bar);
    assert!(!summaries[0].auto_discovered);
    assert!(summaries[0].healthy);
    assert!(summaries[0].status_text.starts_with("5h 剩余 82%"));
    assert_eq!(summaries[1].label, "Kimi");
    assert_eq!(summaries[1].status_text, "待刷新");

    // Delete account clears both config and stored secret.
    svc.delete_account("ds-1").expect("delete ds-1");
    assert!(creds.load_secret("ds-1").unwrap().is_none());
    assert_eq!(svc.account_summaries().len(), 1);
    assert!(svc.delete_account("nonexistent").is_err());
    assert!(change_hits.load(Ordering::SeqCst) >= 3);
}

#[test]
fn claude_and_codex_local_parsers_keep_only_real_subscription_quotas() {
    let now = 1_750_000_000i64;

    // 1. Historical `~/.claude/stats-cache.json` contains only session/token counts, NOT quota.
    let stats_cache = json!({
        "version": 1,
        "lastComputedDate": "2026-03-10",
        "dailyActivity": [
            { "date": "2026-03-09", "messageCount": 42, "sessionCount": 3, "toolCallCount": 18 },
            { "date": "2026-03-10", "messageCount": 15, "sessionCount": 1, "toolCallCount": 7 }
        ],
        "modelUsage": {
            "claude-sonnet-4-5": {
                "inputTokens": 120000,
                "outputTokens": 35000,
                "cacheReadInputTokens": 450000,
                "costUSD": 1.25
            }
        },
        "totalSessions": 18,
        "totalMessages": 420
    });
    assert!(
        parse_claude_cache_json(&stats_cache, now).is_err(),
        "stats-cache.json without real quota ratios must not spoof a quota card"
    );

    // 2. Claude Code statusLine / daozai-usage.json (`rate_limits.five_hour.used_percentage`)
    let statusline = json!({
        "version": 1,
        "at": now - 10,
        "rate_limits": {
            "five_hour": { "used_percentage": 23.5, "resets_at": now + 3600 },
            "seven_day": { "used_percentage": 41.0, "resets_at": now + 86400 }
        }
    });
    let parsed_sl = parse_claude_cache_json(&statusline, now).expect("parse statusline");
    assert!((parsed_sl.primary_remaining_01.unwrap() - 0.765).abs() < 0.002);
    assert_eq!(parsed_sl.primary_text, "5h 剩余 77%");
    assert_eq!(parsed_sl.secondary_text, "周额度 59%");
    assert_eq!(parsed_sl.reset_countdown_text, "1h 重置");
    assert_eq!(parsed_sl.quota_bars.len(), 2);
    assert_eq!(parsed_sl.quota_bars[0].label, "5h");
    assert_eq!(parsed_sl.quota_bars[0].percent_text, "77%");
    assert_eq!(parsed_sl.quota_bars[1].label, "周额度");
    assert_eq!(parsed_sl.quota_bars[1].percent_text, "59%");

    // 3. Claude Desktop `plan-usage-history.json` (clean quota text, no noisy suffix)
    let history = json!({
        "version": 2,
        "samples": [
            { "t": (now - 120) * 1000, "org": "org-1", "u": { "fh": 18, "sd": 62 } }
        ]
    });
    let parsed_hist = parse_claude_cache_json(&history, now).expect("parse plan-usage-history");
    assert!((parsed_hist.primary_remaining_01.unwrap() - 0.82).abs() < 0.001);
    assert_eq!(parsed_hist.primary_text, "5h 剩余 82%");
    assert_eq!(parsed_hist.secondary_text, "周额度 38%");
    assert_eq!(parsed_hist.quota_bars.len(), 2);

    // 4. Local `~/.claude` directory with only sessions/settings (no quota cache) returns None
    let claude_dir = TempDirGuard::new("claude-dir-probe");
    fs::create_dir_all(claude_dir.path().join("sessions")).unwrap();
    fs::write(claude_dir.path().join("sessions").join("s1.json"), "{}").unwrap();
    fs::write(claude_dir.path().join("settings.json"), "{}").unwrap();
    assert!(
        probe_claude_local_dir(claude_dir.path(), now).is_none(),
        "session/settings files without real quota cache must return None"
    );

    // Adding a real statusline.json with rate_limits makes probe_claude_local_dir succeed
    fs::write(
        claude_dir.path().join("statusline.json"),
        serde_json::to_string(&statusline).unwrap(),
    )
    .unwrap();
    let claude_real = probe_claude_local_dir(claude_dir.path(), now).expect("real claude quota");
    assert_eq!(claude_real.primary_text, "5h 剩余 77%");

    // 5. Local `~/.codex` directory probe: ignores session/model/token-only files, reads real rate_limits
    let codex_dir = TempDirGuard::new("codex-dir-probe");
    let rollout_dir = codex_dir.path().join("sessions").join("2026").join("03");
    fs::create_dir_all(&rollout_dir).unwrap();
    fs::write(codex_dir.path().join("config.toml"), "model = \"gpt-5.4\"\n").unwrap();
    fs::write(
        codex_dir.path().join("session_index.jsonl"),
        "{\"id\":\"s1\"}\n{\"id\":\"s2\"}\n",
    )
    .unwrap();

    // Case A: config.toml + session_index.jsonl without rollout rate limits -> None
    assert!(
        probe_codex_local_dir(codex_dir.path(), now).is_none(),
        "Codex session counts and model config must not spoof a quota card"
    );

    // Case B: rollout JSONL with token_usage only -> None
    let rollout_path = rollout_dir.join("rollout-001.jsonl");
    let token_line = json!({
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "info": {
                "total_token_usage": { "input_tokens": 30000, "output_tokens": 12500, "total_tokens": 42500 }
            }
        }
    });
    fs::write(&rollout_path, format!("{token_line}\n")).unwrap();
    assert!(
        probe_codex_local_dir(codex_dir.path(), now).is_none(),
        "Codex token usage without rate_limits must return None"
    );

    // Case C: rollout JSONL with real rate_limits -> succeeds with 5h + weekly quota bars
    let rate_line = json!({
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "rate_limits": {
                "primary": { "used_percent": 20.0, "resets_at": now + 7200 },
                "secondary": { "used_percent": 35.0 }
            }
        }
    });
    fs::write(&rollout_path, format!("{token_line}\n{rate_line}\n")).unwrap();
    let codex_rate = probe_codex_local_dir(codex_dir.path(), now).expect("codex rollout rate_limits");
    assert!((codex_rate.primary_remaining_01.unwrap() - 0.80).abs() < 0.001);
    assert_eq!(codex_rate.primary_text, "5h 剩余 80%");
    assert_eq!(codex_rate.reset_countdown_text, "2h 重置");
    assert_eq!(codex_rate.quota_bars.len(), 2);
    assert_eq!(codex_rate.quota_bars[0].label, "5h");
    assert_eq!(codex_rate.quota_bars[1].label, "周额度");
}

#[test]
fn agent_probe_detects_hosted_node_pwsh_wt_sessions_and_cursor_windsurf() {
    let now = 1_750_000_000i64;
    let mut procs = ProcessSnapshot::default();
    // Simulate Windows Terminal (pid 100) -> pwsh.exe (pid 200) -> node.exe (pid 300)
    procs.pid_to_exe.insert(100, "windowsterminal.exe".to_owned());
    procs.pid_to_exe.insert(200, "pwsh.exe".to_owned());
    procs.pid_to_exe.insert(300, "node.exe".to_owned());
    procs.pid_to_exe.insert(400, "powershell.exe".to_owned());
    procs.pid_to_exe.insert(500, "cursor.exe".to_owned());
    procs.pid_to_exe.insert(600, "windsurf.exe".to_owned());
    procs.children_by_parent.insert(100, vec![200]);
    procs.children_by_parent.insert(200, vec![300]);
    for exe in procs.pid_to_exe.values().cloned().collect::<Vec<_>>() {
        procs.running_exes.insert(exe);
    }

    let windows = vec![
        ObservedWindow {
            hwnd: 5001,
            title: "PS C:\\Users\\dev\\projects\\NanoDock".to_owned(),
            class_name: "CASCADIA_HOSTING_WINDOW_CLASS".to_owned(),
            process_id: 100,
        },
        ObservedWindow {
            hwnd: 5002,
            title: "codex cli - BackendAPI - PowerShell".to_owned(),
            class_name: "ConsoleWindowClass".to_owned(),
            process_id: 400,
        },
        ObservedWindow {
            hwnd: 5003,
            title: "main.rs - MyApp - Cursor".to_owned(),
            class_name: "Chrome_WidgetWin_1".to_owned(),
            process_id: 500,
        },
        ObservedWindow {
            hwnd: 5004,
            title: "index.ts - WebPortal - Windsurf".to_owned(),
            class_name: "Chrome_WidgetWin_1".to_owned(),
            process_id: 600,
        },
    ];

    let hints = probe_agents_from_snapshot(
        &procs,
        &windows,
        AgentActivityMtimes {
            antigravity: Some(now - 3600), // stale, should not trigger phantom Antigravity
            claude: Some(now - 5),         // active within 20s -> Thinking, picks WT with node child!
            codex: Some(now - 120),        // matched by powershell title -> Idle
            cursor: Some(now - 4),         // active -> Thinking
            windsurf: Some(now - 300),     // Idle
        },
        now,
    );

    assert!(
        hints.iter().all(|h| h.kind != AiAgentKind::Antigravity),
        "stale Antigravity mtime without direct process/window must not false-positive"
    );

    let claude = hints
        .iter()
        .find(|h| h.kind == AiAgentKind::ClaudeCode)
        .expect("hosted node.exe Claude Code detected");
    assert_eq!(claude.status, AiAgentStatus::Thinking);
    assert_eq!(claude.target_hwnd, Some(5001));
    assert_eq!(claude.workspace_name, "NanoDock");

    let codex = hints
        .iter()
        .find(|h| h.kind == AiAgentKind::CodexCli)
        .expect("hosted powershell Codex CLI detected");
    assert_eq!(codex.status, AiAgentStatus::Idle);
    assert_eq!(codex.target_hwnd, Some(5002));
    assert_eq!(codex.workspace_name, "BackendAPI");

    let cursor = hints
        .iter()
        .find(|h| h.kind == AiAgentKind::Cursor)
        .expect("Cursor IDE detected");
    assert_eq!(cursor.status, AiAgentStatus::Thinking);
    assert_eq!(cursor.workspace_name, "MyApp");

    let windsurf = hints
        .iter()
        .find(|h| h.kind == AiAgentKind::Windsurf)
        .expect("Windsurf IDE detected");
    assert_eq!(windsurf.status, AiAgentStatus::Idle);
    assert_eq!(windsurf.workspace_name, "WebPortal");
}

struct MissingLocalStubAdapter(AiProviderKind);

impl AiQuotaAdapter for MissingLocalStubAdapter {
    fn provider(&self) -> AiProviderKind {
        self.0
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        crate::adapter::build_error_entry(
            ctx,
            "未检测到本地缓存",
            "未找到本机 Claude Desktop / Claude Code 只读用量缓存，请先登录客户端",
        )
    }
}

#[test]
fn snapshot_hides_pure_auto_discovered_account_when_local_agent_is_missing() {
    let mut registry = AdapterRegistry::with_builtin_adapters();
    registry.register(Arc::new(MissingLocalStubAdapter(AiProviderKind::Claude)));
    let accounts = vec![AiAccountConfig::with_id(
        "auto:claude:local",
        AiProviderKind::Claude,
        "Claude 本地",
    )];
    let svc = AiHubService::with_components(
        accounts,
        registry,
        Arc::new(MemoryCredentialStore::new()),
        AiAgentWatcher::with_hint_dirs(Vec::new()),
    );
    let _ = svc.refresh_all_sync();
    let snap = svc.snapshot();
    assert!(
        snap.quotas.is_empty(),
        "pure auto-discovered account reporting missing local cache must be omitted from snapshot: {:?}",
        snap.quotas
    );
}

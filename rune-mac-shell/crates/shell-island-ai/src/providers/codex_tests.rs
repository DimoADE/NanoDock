//! Unit tests for Codex multi-window quota parsing (Plus dual-window, Pro weekly-only,
//! `codex app-server` camelCase JSON-RPC, ChatGPT `wham/usage`, and local rollout probing).

use std::fs;

use serde_json::json;
use uuid::Uuid;

use super::parse_codex_cache_json;
use crate::providers::local_probe::probe_codex_local_dir;

struct TempCodexDir(std::path::PathBuf);

impl TempCodexDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("shell-island-ai-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempCodexDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn codex_parser_supports_pro_weekly_only_app_server_wham_and_extended_schemas() {
    let now = 1_750_000_000i64;

    // 1. Pro weekly-only plan: `primary: null`, only `secondary` populated
    let pro_secondary_only = json!({
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "rate_limits": {
                "limit_id": "codex",
                "primary": null,
                "secondary": {
                    "used_percent": 25.0,
                    "window_minutes": 10080,
                    "resets_at": now + 3 * 86400
                },
                "plan_type": "pro"
            }
        }
    });
    let parsed = parse_codex_cache_json(&pro_secondary_only, now)
        .expect("Pro weekly-only secondary must parse cleanly");
    assert!((parsed.primary_remaining_01.unwrap() - 0.75).abs() < 0.001);
    assert_eq!(parsed.primary_text, "周额度 75%");
    assert_eq!(parsed.secondary_text, "Codex Pro");
    assert_eq!(parsed.reset_countdown_text, "3d 重置");
    assert_eq!(parsed.quota_bars.len(), 1);
    assert_eq!(parsed.quota_bars[0].label, "周额度");
    assert_eq!(parsed.quota_bars[0].percent_text, "75%");
    assert_eq!(parsed.quota_bars[0].reset_countdown_text, "3d 重置");

    // 2. Single weekly window placed in `primary` with `window_minutes: 10080`
    let primary_is_weekly = json!({
        "plan_type": "pro",
        "rate_limits": {
            "primary": {
                "used_percent": 12.0,
                "window_minutes": 10080,
                "resets_at": now + 2 * 86400 + 4 * 3600
            },
            "secondary": null
        }
    });
    let parsed_pw = parse_codex_cache_json(&primary_is_weekly, now)
        .expect("primary carrying 7d window_minutes must classify as weekly");
    assert_eq!(parsed_pw.primary_text, "周额度 88%");
    assert_eq!(parsed_pw.quota_bars.len(), 1);
    assert_eq!(parsed_pw.quota_bars[0].label, "周额度");
    assert_eq!(parsed_pw.reset_countdown_text, "2d4h 重置");

    // 3. `codex app-server` `account/rateLimits/read` JSON-RPC camelCase payload (dual + weekly-only)
    let app_server_dual = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "result": {
            "rateLimits": {
                "primary": {
                    "usedPercent": 30.0,
                    "windowMinutes": 300,
                    "resetsAt": now + 3600
                },
                "secondary": {
                    "usedPercent": 55.0,
                    "windowMinutes": 10080,
                    "resetsAt": now + 5 * 86400
                },
                "planType": "plus"
            }
        }
    });
    let parsed_rpc = parse_codex_cache_json(&app_server_dual, now)
        .expect("parse codex app-server camelCase rateLimits");
    assert_eq!(parsed_rpc.primary_text, "5h 剩余 70%");
    assert_eq!(parsed_rpc.secondary_text, "周额度 45% · Plus");
    assert_eq!(parsed_rpc.reset_countdown_text, "1h 重置");
    assert_eq!(parsed_rpc.quota_bars.len(), 2);
    assert_eq!(parsed_rpc.quota_bars[0].label, "5h");
    assert_eq!(parsed_rpc.quota_bars[0].percent_text, "70%");
    assert_eq!(parsed_rpc.quota_bars[1].label, "周额度");
    assert_eq!(parsed_rpc.quota_bars[1].percent_text, "45%");
    assert_eq!(parsed_rpc.quota_bars[1].reset_countdown_text, "5d 重置");

    let app_server_by_id = json!({
        "id": 2,
        "result": {
            "rateLimits": null,
            "rateLimitsByLimitId": {
                "codex": {
                    "primary": null,
                    "secondary": {
                        "usedPercent": 40.0,
                        "windowMinutes": 10080,
                        "resetsAt": now + 86400
                    },
                    "planType": "pro"
                }
            }
        }
    });
    let parsed_by_id = parse_codex_cache_json(&app_server_by_id, now)
        .expect("parse rateLimitsByLimitId.codex weekly-only");
    assert_eq!(parsed_by_id.primary_text, "周额度 60%");
    assert_eq!(parsed_by_id.secondary_text, "Codex Pro");
    assert_eq!(parsed_by_id.quota_bars.len(), 1);
    assert_eq!(parsed_by_id.quota_bars[0].label, "周额度");

    // 4. Official `wham/usage` response (`rate_limit.{primary_window, secondary_window}`)
    let wham_weekly_only = json!({
        "plan_type": "pro",
        "rate_limit": {
            "allowed": true,
            "limit_reached": false,
            "primary_window": {
                "used_percent": 18,
                "limit_window_seconds": 604800,
                "reset_after_seconds": 172800,
                "reset_at": now + 172800
            },
            "secondary_window": null
        }
    });
    let parsed_wham = parse_codex_cache_json(&wham_weekly_only, now)
        .expect("parse wham/usage weekly-only primary_window");
    assert_eq!(parsed_wham.primary_text, "周额度 82%");
    assert_eq!(parsed_wham.secondary_text, "Codex Pro");
    assert_eq!(parsed_wham.reset_countdown_text, "2d 重置");
    assert_eq!(parsed_wham.quota_bars.len(), 1);
    assert_eq!(parsed_wham.quota_bars[0].label, "周额度");

    // 5. Extended flat `weekly` nested object format
    let weekly_only_flat = json!({
        "weekly": { "remaining_pct": 66.0, "reset_after_seconds": 43200 }
    });
    let parsed_flat =
        parse_codex_cache_json(&weekly_only_flat, now).expect("parse weekly-only nested object");
    assert_eq!(parsed_flat.primary_text, "周额度 66%");
    assert_eq!(parsed_flat.reset_countdown_text, "12h 重置");

    // 6. Both null windows must still fail cleanly (never spoof quota)
    let both_null = json!({
        "payload": {
            "rate_limits": {
                "limit_id": "codex",
                "primary": null,
                "secondary": null
            }
        }
    });
    assert!(parse_codex_cache_json(&both_null, now).is_err());

    // 7. JSON-RPC error response surfaces message cleanly
    let rpc_err = json!({
        "id": 2,
        "error": { "code": -32600, "message": "codex account authentication required to read rate limits" }
    });
    assert!(
        parse_codex_cache_json(&rpc_err, now)
            .unwrap_err()
            .contains("authentication required")
    );
}

#[test]
fn probe_codex_local_dir_skips_null_rollouts_and_reads_pro_weekly_only_rollout() {
    let now = 1_750_000_000i64;
    let codex_dir = TempCodexDir::new("codex-pro-rollout");
    let rollout_dir = codex_dir.path().join("sessions").join("2026").join("12");
    fs::create_dir_all(&rollout_dir).unwrap();

    // Older rollout file containing a Pro weekly-only rate_limits snapshot
    let valid_path = rollout_dir.join("rollout-000-valid.jsonl");
    let pro_line = json!({
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "rate_limits": {
                "limit_id": "codex",
                "primary": null,
                "secondary": { "used_percent": 32.0, "window_minutes": 10080, "resets_at": now + 86400 },
                "plan_type": "pro"
            }
        }
    });
    fs::write(&valid_path, format!("{pro_line}\n")).unwrap();

    // 4 newer rollout files containing only `primary: null, secondary: null`
    let null_line = json!({
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "rate_limits": { "limit_id": "codex", "primary": null, "secondary": null }
        }
    });
    for i in 1..=4 {
        let p = rollout_dir.join(format!("rollout-00{i}-empty.jsonl"));
        fs::write(&p, format!("{null_line}\n")).unwrap();
    }

    let probed = probe_codex_local_dir(codex_dir.path(), now)
        .expect("probe must look past >3 null rollouts and parse Pro weekly-only snapshot");
    assert_eq!(probed.primary_text, "周额度 68%");
    assert_eq!(probed.secondary_text, "Codex Pro");
    assert_eq!(probed.quota_bars.len(), 1);
    assert_eq!(probed.quota_bars[0].label, "周额度");
}

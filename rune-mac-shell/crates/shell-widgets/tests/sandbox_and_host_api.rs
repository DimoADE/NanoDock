use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use shell_widget_ir::{CallbackToken, TrapKind, WidgetSize, contains_forbidden_emoji};
use shell_widgets::host::net::validate_fetch_url;
use shell_widgets::{
    HostAction, HostLogBuffer, HostTelemetrySnapshot, SandboxEvalRequest, SwrNetService,
    WidgetCommand, WidgetInstanceUpdate, WidgetKvStore, WidgetMountSpec, WidgetRuntimeHandle,
    builtin_widgets, compile_widget_source, eval_widget_sandboxed, is_ssrf_blocked_ip,
    sanitize_clipboard_summary,
};

struct UpdateWaiter {
    inner: Arc<(Mutex<Vec<WidgetInstanceUpdate>>, Condvar)>,
}

impl UpdateWaiter {
    fn new() -> Self {
        Self {
            inner: Arc::new((Mutex::new(Vec::new()), Condvar::new())),
        }
    }

    fn callback(&self) -> Arc<dyn Fn(Vec<WidgetInstanceUpdate>) + Send + Sync> {
        let inner = Arc::clone(&self.inner);
        Arc::new(move |batch| {
            let (lock, cvar) = &*inner;
            if let Ok(mut list) = lock.lock() {
                list.extend(batch);
                cvar.notify_all();
            }
        })
    }

    fn clear(&self) {
        let (lock, _) = &*self.inner;
        if let Ok(mut list) = lock.lock() {
            list.clear();
        }
    }

    fn wait_until(
        &self,
        timeout: Duration,
        mut pred: impl FnMut(&[WidgetInstanceUpdate]) -> bool,
    ) -> Vec<WidgetInstanceUpdate> {
        let (lock, cvar) = &*self.inner;
        let deadline = Instant::now() + timeout;
        let mut guard = lock.lock().unwrap();
        while !pred(&guard) {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            let (next, res) = cvar.wait_timeout(guard, rem).unwrap();
            guard = next;
            if res.timed_out() {
                break;
            }
        }
        guard.clone()
    }
}

#[test]
fn all_14_builtins_compile_and_render_across_declared_sizes_without_emoji() {
    let tel = Arc::new(HostTelemetrySnapshot::default());
    let kv = Arc::new(WidgetKvStore::in_memory());
    let net = Arc::new(SwrNetService::new_headless());
    net.seed_cache_entry(
        "https://api.open-meteo.com/v1/forecast?latitude=31.23&longitude=121.47&current_weather=true",
        r#"{"current_weather":{"temperature":22.0}}"#,
        10,
    );

    assert_eq!(builtin_widgets().len(), 14);
    for spec in builtin_widgets() {
        let logs = HostLogBuffer::new(true);
        let compiled = compile_widget_source(spec.filename, spec.id, spec.source, true, Some(&logs))
            .unwrap_or_else(|errs| panic!("builtin `{}` failed to compile: {errs:?}", spec.id));
        assert!(compiled.debug_info_enabled);

        for &size in &compiled.manifest.supported_sizes {
            let res = eval_widget_sandboxed(SandboxEvalRequest {
                compiled: &compiled,
                instance_id: 1,
                generation: 1,
                size,
                dev_mode: true,
                stress_once: None,
                telemetry: Arc::clone(&tel),
                settings: Arc::new(BTreeMap::new()),
                kv_store: Arc::clone(&kv),
                net_service: Arc::clone(&net),
                logs: logs.clone(),
                action_slot: None,
            });
            assert!(
                res.trap.is_none(),
                "builtin `{}` trapped for size `{size:?}`: {:?}",
                spec.id,
                res.trap
            );
            let tree = res.tree.expect("valid widget tree");
            assert_eq!(tree.size, size);
            let serialized = serde_json::to_string(&tree).unwrap();
            assert!(
                !contains_forbidden_emoji(&serialized),
                "builtin `{}` emitted forbidden emoji for `{size:?}`",
                spec.id
            );
        }
    }
}

#[test]
fn sandbox_enforces_budget_alloc_permission_and_forbidden_ir_nodes() {
    let tel = Arc::new(HostTelemetrySnapshot::default());
    let kv = Arc::new(WidgetKvStore::in_memory());
    let net = Arc::new(SwrNetService::new_headless());
    let logs = HostLogBuffer::new(true);

    // 1. Infinite loop -> BudgetExceeded
    let inf_src = r#"
        pub fn manifest() { #{ id: "inf", name: "Inf", sizes: ["small"], permissions: [] } }
        pub fn render(ctx) { loop { let x = 1 + 1; } }
    "#;
    let inf = compile_widget_source("inf.rn", "inf", inf_src, true, Some(&logs)).unwrap();
    let res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &inf,
        instance_id: 1,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::clone(&tel),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::clone(&kv),
        net_service: Arc::clone(&net),
        logs: logs.clone(),
        action_slot: None,
    });
    assert_eq!(res.trap.unwrap().kind, TrapKind::BudgetExceeded);

    // 2. Memory bomb -> trapped cleanly before unbounded RAM growth
    let mem_src = r#"
        pub fn manifest() { #{ id: "mem", name: "Mem", sizes: ["small"], permissions: [] } }
        pub fn render(ctx) {
            let s = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
            for _ in 0..20 {
                s = `${s}${s}`;
            }
            ui::tree(ui::glass_bg(), 60, 0.5, ui::text("t", "ok", "body", 12.0, "primary"))
        }
    "#;
    let mem = compile_widget_source("mem.rn", "mem", mem_src, true, Some(&logs)).unwrap();
    let mem_res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &mem,
        instance_id: 2,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::clone(&tel),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::clone(&kv),
        net_service: Arc::clone(&net),
        logs: logs.clone(),
        action_slot: None,
    });
    let mem_trap = mem_res.trap.expect("memory bomb must trap cleanly");
    assert!(matches!(
        mem_trap.kind,
        TrapKind::AllocLimitExceeded | TrapKind::BudgetExceeded
    ));

    // 3. Undeclared permission -> PermissionDenied
    let perm_src = r#"
        pub fn manifest() { #{ id: "perm", name: "Perm", sizes: ["small"], permissions: [] } }
        pub fn render(ctx) {
            let m = ::host::sys::metrics();
            ui::tree(ui::glass_bg(), 60, 0.5, ui::text("t", `${m.cpu}`, "body", 12.0, "primary"))
        }
    "#;
    let perm = compile_widget_source("perm.rn", "perm", perm_src, true, Some(&logs)).unwrap();
    let perm_res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &perm,
        instance_id: 3,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::clone(&tel),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::clone(&kv),
        net_service: Arc::clone(&net),
        logs: logs.clone(),
        action_slot: None,
    });
    assert_eq!(perm_res.trap.unwrap().kind, TrapKind::PermissionDenied);

    // 4. ScrollView / TextInput rejection -> InvalidIr
    let scroll_src = r#"
        pub fn manifest() { #{ id: "bad", name: "Bad", sizes: ["small"], permissions: [] } }
        pub fn render(ctx) {
            #{ background: ui::glass_bg(), next_refresh_secs: 60, relevance: 0.5, root: #{ kind: "scrollview", key: "s" } }
        }
    "#;
    let bad = compile_widget_source("bad.rn", "bad", scroll_src, true, Some(&logs)).unwrap();
    let bad_res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &bad,
        instance_id: 4,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: tel,
        settings: Arc::new(BTreeMap::new()),
        kv_store: kv,
        net_service: net,
        logs,
        action_slot: None,
    });
    assert_eq!(bad_res.trap.unwrap().kind, TrapKind::InvalidIr);
}

#[test]
fn clipboard_privacy_redaction_and_net_interlock() {
    let raw = "Authorization eyJhbGciOiJIUzI1NiJ9.abcdefg123456.signature key sk-live-secret12345 card 4111-1111-1111-1234 normal_text ".repeat(2);
    let cleaned = sanitize_clipboard_summary(&raw);
    assert!(cleaned.chars().count() <= 120);
    assert!(!cleaned.contains("eyJhbGci"));
    assert!(!cleaned.contains("sk-live-"));
    assert!(!cleaned.contains("4111-1111"));
    assert!(cleaned.contains("[REDACTED]"));

    let both_src = r#"
        pub fn manifest() {
            #{
                id: "leak",
                name: "Leak",
                sizes: ["small"],
                permissions: ["clipboard.summary", "net.http"],
                allow_domains: ["api.example.com"]
            }
        }
        pub fn render(ctx) {
            let c = ::host::clipboard::summary();
            ui::tree(ui::glass_bg(), 60, 0.5, ui::text("p", `${c.redacted_by_net_policy}:${c.preview}`, "body", 12.0, "primary"))
        }
    "#;
    let logs = HostLogBuffer::new(true);
    let compiled = compile_widget_source("leak.rn", "leak", both_src, true, Some(&logs)).unwrap();
    let res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &compiled,
        instance_id: 9,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::new(HostTelemetrySnapshot::default()),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::new(WidgetKvStore::in_memory()),
        net_service: Arc::new(SwrNetService::new_headless()),
        logs: logs.clone(),
        action_slot: None,
    });
    let tree = res.tree.unwrap();
    let txt = format!("{:?}", tree.root);
    assert!(txt.contains("\"true:\""));
}

#[test]
fn ssrf_ip_domain_and_swr_nonblocking_checks() {
    for blocked in [
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        IpAddr::V4(Ipv4Addr::new(172, 16, 1, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 0, 10)),
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        "fc00::1".parse().unwrap(),
        "fe80::1".parse().unwrap(),
        "::ffff:127.0.0.1".parse().unwrap(),
        "::ffff:192.168.1.50".parse().unwrap(),
    ] {
        assert!(is_ssrf_blocked_ip(blocked), "expected blocked IP {blocked}");
    }
    assert!(!is_ssrf_blocked_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
    assert!(!is_ssrf_blocked_ip(IpAddr::V4(Ipv4Addr::new(198, 18, 1, 39))));
    assert!(!is_ssrf_blocked_ip("2606:4700:4700::1111".parse().unwrap()));

    let domains = vec!["api.open-meteo.com".to_string()];
    assert!(validate_fetch_url("https://api.open-meteo.com/v1/forecast", &domains).is_ok());
    assert!(validate_fetch_url("http://api.open-meteo.com/v1/forecast", &domains).is_err());
    assert!(validate_fetch_url("https://evil.example/steal", &domains).is_err());
    assert!(validate_fetch_url("https://127.0.0.1/admin", &domains).is_err());

    let swr = SwrNetService::new_headless();
    let t0 = Instant::now();
    let (s0, _, _) = swr.get_json_cached("https://api.open-meteo.com/v1/test", 60, &domains);
    assert!(t0.elapsed() < Duration::from_millis(5));
    assert_eq!(s0, "loading");

    swr.seed_cache_entry("https://api.open-meteo.com/v1/test", r#"{"ok":true}"#, 10);
    let (s1, body1, _) = swr.get_json_cached("https://api.open-meteo.com/v1/test", 60, &domains);
    assert_eq!(s1, "fresh");
    assert_eq!(body1.as_deref(), Some(r#"{"ok":true}"#));

    swr.seed_cache_entry("https://api.open-meteo.com/v1/test", r#"{"ok":true}"#, 120);
    let (s2, body2, _) = swr.get_json_cached("https://api.open-meteo.com/v1/test", 60, &domains);
    assert_eq!(s2, "stale");
    assert_eq!(body2.as_deref(), Some(r#"{"ok":true}"#));
}

#[test]
fn kv_quota_and_hot_reload_drop_stale_callback_tokens() {
    let dir = std::env::temp_dir().join("shell_widgets_kv_test");
    let _ = fs::remove_dir_all(&dir);
    let scripts_dir = dir.join("scripts");
    let kv_dir = dir.join("kv");
    fs::create_dir_all(&scripts_dir).unwrap();

    let kv = WidgetKvStore::with_dir(&kv_dir);
    assert!(kv.set_value("w", "big", &"x".repeat(20_000)).is_err());
    for i in 0..20 {
        let _ = kv.set_value("w", &format!("k{i}"), &"a".repeat(8192));
    }
    assert!(kv.bytes_used("w") <= 128 * 1024);
    kv.clear_widget("w");
    assert_eq!(kv.bytes_used("w"), 0);

    let script_path = scripts_dir.join("counter.rn");
    fs::write(
        &script_path,
        r#"
            pub fn manifest() { #{ id: "counter", name: "Counter", sizes: ["small"], permissions: ["storage.kv"] } }
            pub fn on_action(_ctx, slot) { ::host::storage::set_str("clicked", slot); }
            pub fn render(_ctx) {
                let v = ::host::storage::get_str("clicked").unwrap_or("init");
                ui::tree(ui::glass_bg(), 300, 0.5, ui::text("t", v, "body", 12.0, "primary"))
            }
        "#,
    ).unwrap();

    let waiter = UpdateWaiter::new();
    let handle = WidgetRuntimeHandle::start(
        scripts_dir.clone(),
        kv_dir.clone(),
        true,
        waiter.callback(),
    );

    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 77,
        widget_id: "counter".to_string(),
        script_path: script_path.clone(),
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    let mounted = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| x.instance_id == 77 && x.generation == 1)
    });
    assert!(mounted.iter().any(|x| x.instance_id == 77 && x.generation == 1));

    // Reload increases generation from 1 -> 2, so stale gen 1 token must be ignored.
    handle.send(WidgetCommand::ForceReloadInstance(77));
    let reloaded = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| x.instance_id == 77 && x.generation == 2)
    });
    assert!(reloaded.iter().any(|x| x.instance_id == 77 && x.generation == 2));

    handle.send(WidgetCommand::InvokeCallback(CallbackToken::new(77, 1, "stale_click")));
    handle.send(WidgetCommand::SingleStepTick(77));
    let list = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| {
            x.dev_snapshot.as_ref().is_some_and(|d| {
                d.logs
                    .iter()
                    .any(|l| l.message.contains("dropped stale CallbackToken"))
            })
        })
    });
    assert!(list.iter().all(|u| {
        let s = format!("{:?}", u.tree);
        !s.contains("stale_click")
    }));

    handle.send(WidgetCommand::InvokeCallback(CallbackToken::new(77, 2, "fresh_click")));
    let list2 = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| format!("{:?}", x.tree).contains("fresh_click"))
    });
    assert!(list2.iter().any(|u| format!("{:?}", u.tree).contains("fresh_click")));

    handle.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn batteries_and_core_builtins_survive_empty_or_single_device_telemetry() {
    let kv = Arc::new(WidgetKvStore::in_memory());
    let net = Arc::new(SwrNetService::new_headless());
    let logs = HostLogBuffer::new(false);

    let mut single_tel = HostTelemetrySnapshot::default();
    single_tel.batteries.truncate(1);
    let mut empty_tel = HostTelemetrySnapshot::default();
    empty_tel.batteries.clear();

    for wid in ["batteries_devices", "clock_calendar", "weather_air", "system_pulse"] {
        let src = shell_widgets::find_builtin_source(wid).unwrap();
        let compiled = compile_widget_source(wid, wid, src, false, Some(&logs)).unwrap();
        for (label, tel) in [("single", &single_tel), ("empty", &empty_tel)] {
            let tel_arc = Arc::new(tel.clone());
            for size in [
                WidgetSize::Small,
                WidgetSize::Medium,
                WidgetSize::Large,
                WidgetSize::AccCircular,
                WidgetSize::AccCorner,
                WidgetSize::AccInline,
                WidgetSize::AccRect,
            ] {
                let res = eval_widget_sandboxed(SandboxEvalRequest {
                    compiled: &compiled,
                    instance_id: 404,
                    generation: 1,
                    size,
                    dev_mode: false,
                    stress_once: None,
                    telemetry: Arc::clone(&tel_arc),
                    settings: Arc::new(BTreeMap::new()),
                    kv_store: Arc::clone(&kv),
                    net_service: Arc::clone(&net),
                    logs: logs.clone(),
                    action_slot: None,
                });
                assert!(
                    res.trap.is_none(),
                    "{wid} ({label}, {size:?}) trapped: {:?}",
                    res.trap
                );
                assert!(
                    res.tree.is_some(),
                    "{wid} ({label}, {size:?}) returned no WidgetTree"
                );
            }
        }
    }
}

#[test]
fn per_instance_config_and_calendar_temp_bar_ir_decode_cleanly() {
    let src = r#"
        pub fn manifest() {
            #{ id: "cfg_test", name: "Cfg", sizes: ["medium"], permissions: ["time", "net.http"], allow_domains: ["api.open-meteo.com", "ipwho.is"] }
        }
        pub fn render(_ctx) {
            let unit = ::host::config::get("unit", "c");
            let loc = ::host::weather::auto_location();
            let w = ::host::weather::forecast(loc.lat, loc.lon);
            let root = ui::col("r", 4.0, 14.0, "start", [
                ui::text("u", `${unit}:${w.cond_label}`, "body", 12.0, "primary"),
                ui::calendar_grid("cal", 2024, 2, 29, false),
                ui::temp_bar("tb", 0.25, 0.78, 0.55)
            ]);
            ui::tree(ui::gradient(w.sky_from, w.sky_to, 150.0), 60, 0.8, root)
        }
    "#;
    let logs = HostLogBuffer::new(true);
    let compiled = compile_widget_source("cfg_test.rn", "cfg_test", src, true, Some(&logs)).unwrap();
    let mut cfg = BTreeMap::new();
    cfg.insert("unit".to_string(), "f".to_string());
    let res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &compiled,
        instance_id: 901,
        generation: 1,
        size: WidgetSize::Medium,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::new(HostTelemetrySnapshot::default()),
        settings: Arc::new(cfg),
        kv_store: Arc::new(WidgetKvStore::in_memory()),
        net_service: Arc::new(SwrNetService::new_headless()),
        logs,
        action_slot: None,
    });
    assert!(res.trap.is_none(), "unexpected trap: {:?}", res.trap);
    let tree = res.tree.unwrap();
    let dumped = format!("{:?}", tree.root);
    assert!(dumped.contains("f:"));
    assert!(dumped.contains("days_in_month: 29"));
    assert!(dumped.contains("first_weekday_sun0: 4"));
}

fn telemetry_for_test_locale(locale_tag: &str) -> HostTelemetrySnapshot {
    let wloc = shell_widgets::WidgetLocale::from_tag(locale_tag);
    HostTelemetrySnapshot {
        locale: locale_tag.to_string(),
        date_label: shell_widgets::format_date_label(wloc, 12, 10),
        weekday_label: shell_widgets::format_weekday_label(wloc, 4).to_string(),
        location_name: shell_widgets::localize_city_name("上海", wloc),
        ..HostTelemetrySnapshot::default()
    }
}

#[test]
fn all_14_builtins_render_localized_en_us_and_zh_tw_and_worker_refreshes_on_locale_change() {
    let kv = Arc::new(WidgetKvStore::in_memory());
    let net = Arc::new(SwrNetService::new_headless());
    let logs = HostLogBuffer::new(false);

    for tag in ["en-US", "zh-TW"] {
        let tel = Arc::new(telemetry_for_test_locale(tag));
        for spec in builtin_widgets() {
            let compiled =
                compile_widget_source(spec.filename, spec.id, spec.source, false, Some(&logs))
                    .unwrap_or_else(|e| panic!("compile {} ({tag}): {e:?}", spec.id));
            for &sz in &compiled.manifest.supported_sizes {
                let res = eval_widget_sandboxed(SandboxEvalRequest {
                    compiled: &compiled,
                    instance_id: 700,
                    generation: 1,
                    size: sz,
                    dev_mode: false,
                    stress_once: None,
                    telemetry: Arc::clone(&tel),
                    settings: Arc::new(BTreeMap::new()),
                    kv_store: Arc::clone(&kv),
                    net_service: Arc::clone(&net),
                    logs: logs.clone(),
                    action_slot: None,
                });
                assert!(res.trap.is_none(), "{} {sz:?} ({tag}) trapped", spec.id);
                let tree = res.tree.expect("widget tree");
                if tag == "en-US" && sz == WidgetSize::Small {
                    let dump = format!("{:?}", tree.root);
                    for forbidden in ["待办", "备忘录", "系统资源", "多云转晴", "点击切换"] {
                        assert!(!dump.contains(forbidden), "{} en-US leaked `{forbidden}`", spec.id);
                    }
                    if spec.id == "notes_quick" {
                        assert!(dump.contains("Quick Notes"), "notes_quick dump: {dump}");
                    }
                }
            }
        }
    }

    let tmp = std::env::temp_dir().join(format!("widget_i18n_worker_{}", std::process::id()));
    let scripts_dir = tmp.join("scripts");
    let kv_dir = tmp.join("kv");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&scripts_dir).unwrap();
    let script_path = scripts_dir.join("notes_quick.rn");
    let notes_src = shell_widgets::find_builtin_source("notes_quick").unwrap();
    fs::write(&script_path, notes_src).unwrap();

    let waiter = UpdateWaiter::new();
    let handle = WidgetRuntimeHandle::start(scripts_dir, kv_dir, false, waiter.callback());
    handle.send(WidgetCommand::UpdateTelemetry(Arc::new(telemetry_for_test_locale("zh-CN"))));
    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 88,
        widget_id: "notes_quick".to_string(),
        script_path,
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    let list_cn = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| format!("{:?}", x.tree).contains("快速备忘录"))
    });
    handle.send(WidgetCommand::UpdateTelemetry(Arc::new(telemetry_for_test_locale("en-US"))));
    let list = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| format!("{:?}", x.tree).contains("Quick Notes"))
    });

    let saw_cn = list_cn.iter().any(|u| format!("{:?}", u.tree).contains("快速备忘录"));
    let saw_en = list.iter().any(|u| format!("{:?}", u.tree).contains("Quick Notes"));
    assert!(saw_cn && saw_en, "worker updates count={} cn={saw_cn} en={saw_en}", list.len());
    handle.shutdown();
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn ir_decode_clamps_sub_minimum_font_and_button_hit_targets_with_dev_warnings() {
    let src = r#"
        pub fn manifest() {
            #{ id: "clamp_test", name: "Clamp", sizes: ["small"], permissions: [] }
        }
        pub fn render(_ctx) {
            ui::tree(
                ui::glass_bg(),
                60,
                0.8,
                ui::col("root", 4.0, 14.0, "start", [
                    ui::text("tiny", "tiny", "micro", 8.5, "primary"),
                    ui::button("btn", "", "tap", "accent", #{ symbol: "play.fill", min_w: 14.0, min_h: 16.0 }),
                ]),
            )
        }
    "#;
    let logs = HostLogBuffer::new(true);
    let compiled = compile_widget_source("clamp_test.rn", "clamp_test", src, true, Some(&logs)).unwrap();
    let res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &compiled,
        instance_id: 901,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::new(HostTelemetrySnapshot::default()),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::new(WidgetKvStore::in_memory()),
        net_service: Arc::new(SwrNetService::new_headless()),
        logs: logs.clone(),
        action_slot: None,
    });
    let tree = res.tree.expect("decoded tree");
    let shell_widget_ir::WidgetNode::Column { children, .. } = &tree.root.node else {
        panic!("expected root Column");
    };
    match &children[0].node {
        shell_widget_ir::WidgetNode::Text { size_dip, .. } => assert_eq!(*size_dip, 11.0),
        other => panic!("expected Text node, got {other:?}"),
    }
    match &children[1].node {
        shell_widget_ir::WidgetNode::Button {
            min_width_dip,
            min_height_dip,
            ..
        } => {
            assert_eq!(*min_width_dip, 24.0);
            assert_eq!(*min_height_dip, 24.0);
        }
        other => panic!("expected Button node, got {other:?}"),
    }
    let log_dump = format!("{:?}", logs.snapshot());
    assert!(log_dump.contains("11.0 DIP"), "logs={log_dump}");
    assert!(log_dump.contains("24x24 DIP"), "logs={log_dump}");
}

#[test]
fn worker_set_active_instances_hibernates_hidden_widgets_and_hot_wakes_media() {
    let tmp = std::env::temp_dir().join(format!("widget_active_hib_{}", std::process::id()));
    let scripts_dir = tmp.join("scripts");
    let kv_dir = tmp.join("kv");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&scripts_dir).unwrap();
    let script_path = scripts_dir.join("media_probe.rn");
    fs::write(
        &script_path,
        r#"
            pub fn manifest() {
                #{ id: "media_probe", name: "Probe", sizes: ["small"], permissions: ["media.control"], default_refresh_secs: 60 }
            }
            pub fn render(_ctx) {
                let m = ::host::media::now_playing();
                ui::tree(ui::glass_bg(), 60, 0.8, ui::text("t", `${m.playing}:${m.title}`, "body", 12.0, "primary"))
            }
        "#,
    )
    .unwrap();

    let waiter = UpdateWaiter::new();
    let handle = WidgetRuntimeHandle::start(scripts_dir, kv_dir, false, waiter.callback());
    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 501,
        widget_id: "media_probe".to_string(),
        script_path: script_path.clone(),
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 502,
        widget_id: "media_probe".to_string(),
        script_path,
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    let initial = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| x.instance_id == 501) && u.iter().any(|x| x.instance_id == 502)
    });
    assert!(initial.iter().any(|x| x.instance_id == 501) && initial.iter().any(|x| x.instance_id == 502));

    // Mark only 501 active (502 hibernated in hidden stack page / closed NC), then trigger media transition.
    // Single-threaded worker FIFO ordering ensures SetActiveInstances runs before UpdateTelemetry.
    waiter.clear();
    handle.send(WidgetCommand::SetActiveInstances(HashSet::from([501])));
    let tel = HostTelemetrySnapshot {
        media_playing: true,
        media_title: "Live Track".to_string(),
        ..HostTelemetrySnapshot::default()
    };
    handle.send(WidgetCommand::UpdateTelemetry(Arc::new(tel)));
    let batch = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter()
            .any(|x| x.instance_id == 501 && format!("{:?}", x.tree).contains("Live Track"))
    });
    assert!(batch.iter().any(|u| u.instance_id == 501), "active media widget must hot-wake");
    assert!(
        batch.iter().all(|u| u.instance_id != 502),
        "hibernated instance 502 must emit 0 updates while inactive"
    );

    // Revealing 502 via SetActiveInstances evaluates 502 immediately with latest telemetry.
    waiter.clear();
    handle.send(WidgetCommand::SetActiveInstances(HashSet::from([501, 502])));
    let batch = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter()
            .any(|x| x.instance_id == 502 && format!("{:?}", x.tree).contains("Live Track"))
    });
    assert!(
        batch
            .iter()
            .any(|u| u.instance_id == 502 && format!("{:?}", u.tree).contains("Live Track")),
        "newly revealed instance 502 must refresh immediately"
    );

    handle.shutdown();
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn dag_shared_reference_bomb_nan_values_and_commented_on_action_are_safe() {
    let tel = Arc::new(HostTelemetrySnapshot::default());
    let kv = Arc::new(WidgetKvStore::in_memory());
    let net = Arc::new(SwrNetService::new_headless());
    let logs = HostLogBuffer::new(true);

    // 1. Shared-reference DAG bomb (4^10 > 1,000,000 logical nodes in O(10) script ops) -> InvalidIr budget trap
    let dag_src = r#"
        pub fn manifest() { #{ id: "dag_bomb", name: "Dag", sizes: ["small"], permissions: [] } }
        pub fn render(_ctx) {
            let n = ui::text("leaf", "x", "body", 12.0, "primary");
            for i in 0..10 {
                n = ui::col(`lvl_${i}`, 2.0, 0.0, "start", [n, n, n, n]);
            }
            ui::tree(ui::glass_bg(), 60, 0.5, n)
        }
    "#;
    let dag_compiled = compile_widget_source("dag.rn", "dag_bomb", dag_src, true, Some(&logs)).unwrap();
    let dag_res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &dag_compiled,
        instance_id: 1001,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: Arc::clone(&tel),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::clone(&kv),
        net_service: Arc::clone(&net),
        logs: logs.clone(),
        action_slot: None,
    });
    let dag_trap = dag_res.trap.expect("DAG expansion bomb must hit node budget");
    assert_eq!(dag_trap.kind, TrapKind::InvalidIr);
    assert!(dag_trap.message.contains("node budget"));

    // 2. NaN / +-Infinity floats in temp_bar, ring, sparkline & commented `// fn on_action`
    let nan_src = r#"
        // Note: // fn on_action(ctx, slot) is intentionally commented out!
        pub fn manifest() { #{ id: "nan_safe", name: "NaN", sizes: ["small"], permissions: [] } }
        pub fn render(_ctx) {
            let nan = 0.0 / 0.0;
            let inf = 1.0 / 0.0;
            let ninf = -1.0 / 0.0;
            ui::tree(
                ui::gradient([10, 20, 30], [5, 10, 15], nan),
                60,
                inf,
                ui::col("root", nan, inf, "start", [
                    ui::temp_bar("tb", nan, ninf, inf),
                    ui::ring("rg", nan, inf, "accent", #{ stroke: nan }),
                    ui::sparkline("sp", [1.0, nan, inf, 2.0], nan, "accent", true),
                ]),
            )
        }
    "#;
    let nan_compiled = compile_widget_source("nan.rn", "nan_safe", nan_src, true, Some(&logs)).unwrap();
    assert!(
        !nan_compiled.has_on_action,
        "commented `fn on_action` must not set has_on_action"
    );

    let nan_res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &nan_compiled,
        instance_id: 1002,
        generation: 1,
        size: WidgetSize::Small,
        dev_mode: true,
        stress_once: None,
        telemetry: tel,
        settings: Arc::new(BTreeMap::new()),
        kv_store: kv,
        net_service: net,
        logs,
        action_slot: Some("ignored_click"),
    });
    assert!(nan_res.trap.is_none(), "NaN/commented on_action trapped: {:?}", nan_res.trap);
    let tree = nan_res.tree.expect("sanitized WidgetTree");
    assert!(tree.smart_relevance_score.is_finite());
    let shell_widget_ir::WidgetNode::Column { children, .. } = &tree.root.node else {
        panic!("expected Column");
    };
    match &children[0].node {
        shell_widget_ir::WidgetNode::TempRangeBar {
            low_01,
            high_01,
            current_01,
        } => {
            assert!(low_01.is_finite() && high_01.is_finite() && *low_01 <= *high_01);
            assert!(current_01.is_none_or(f32::is_finite));
        }
        other => panic!("expected TempRangeBar, got {other:?}"),
    }
}

#[test]
fn shared_compiled_widget_isolates_per_instance_logs_and_selective_reload_skips_unrelated() {
    let tmp = std::env::temp_dir().join(format!("widget_shared_log_{}", std::process::id()));
    let scripts_dir = tmp.join("scripts");
    let kv_dir = tmp.join("kv");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&scripts_dir).unwrap();

    let path_a = scripts_dir.join("alpha.rn");
    let path_b = scripts_dir.join("beta.rn");
    let src_a = r#"
        pub fn manifest() { #{ id: "alpha", name: "Alpha", sizes: ["small"], permissions: [] } }
        pub fn render(ctx) {
            ::host::log::info(`log_from_${ctx.instance_id}`);
            ui::tree(ui::glass_bg(), 300, 0.5, ui::text("t", "v1", "body", 12.0, "primary"))
        }
    "#;
    let src_b = r#"
        pub fn manifest() { #{ id: "beta", name: "Beta", sizes: ["small"], permissions: [] } }
        pub fn render(_ctx) {
            ui::tree(ui::glass_bg(), 300, 0.5, ui::text("t", "beta_v1", "body", 12.0, "primary"))
        }
    "#;
    fs::write(&path_a, src_a).unwrap();
    fs::write(&path_b, src_b).unwrap();

    let waiter = UpdateWaiter::new();
    let handle = WidgetRuntimeHandle::start(scripts_dir, kv_dir, true, waiter.callback());

    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 1,
        widget_id: "alpha".to_string(),
        script_path: path_a.clone(),
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 2,
        widget_id: "alpha".to_string(),
        script_path: path_a.clone(),
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 3,
        widget_id: "beta".to_string(),
        script_path: path_b.clone(),
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    let list = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| x.instance_id == 1)
            && u.iter().any(|x| x.instance_id == 2)
            && u.iter().any(|x| x.instance_id == 3)
    });
    let snap1 = list.iter().find(|u| u.instance_id == 1).unwrap().dev_snapshot.as_ref().unwrap();
    let snap2 = list.iter().find(|u| u.instance_id == 2).unwrap().dev_snapshot.as_ref().unwrap();
    assert!(snap1.logs.iter().any(|l| l.message == "log_from_1"));
    assert!(snap1.logs.iter().all(|l| l.message != "log_from_2"));
    assert!(snap2.logs.iter().any(|l| l.message == "log_from_2"));
    assert!(snap2.logs.iter().all(|l| l.message != "log_from_1"));

    waiter.clear();
    handle.send(WidgetCommand::ReloadPaths(vec![path_a]));
    let list = waiter.wait_until(Duration::from_secs(3), |u| {
        u.iter().any(|x| x.instance_id == 1 && x.generation == 2)
            && u.iter().any(|x| x.instance_id == 2 && x.generation == 2)
    });
    assert!(list.iter().any(|u| u.instance_id == 1 && u.generation == 2));
    assert!(list.iter().any(|u| u.instance_id == 2 && u.generation == 2));
    assert!(
        list.iter().all(|u| u.instance_id != 3),
        "unrelated widget beta (instance 3) must not recompile on alpha.rn ReloadPaths"
    );

    handle.shutdown();
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn flagship_builtins_and_workshop_evaluate_cleanly_in_all_four_island_sizes() {
    for size in WidgetSize::ALL {
        let json = serde_json::to_string(&size).expect("serialize WidgetSize");
        let back: WidgetSize = serde_json::from_str(&json).expect("deserialize WidgetSize");
        assert_eq!(back, size);
    }
    let kv = Arc::new(WidgetKvStore::in_memory());
    let net = Arc::new(SwrNetService::new_headless());
    let flagship_ids = [
        "desk_hub",
        "focus_pomodoro",
        "weather_air",
        "system_pulse",
        "world_clock",
        "holidays_countdown",
        "quick_translate",
        "notes_quick",
        "stocks_crypto",
    ];

    for wid in flagship_ids {
        let src = shell_widgets::find_builtin_source(wid).expect("flagship builtin");
        let compile_logs = HostLogBuffer::new(true);
        let compiled = compile_widget_source(wid, wid, src, true, Some(&compile_logs))
            .unwrap_or_else(|e| panic!("flagship `{wid}` failed compile: {e:?}"));
        assert!(
            compiled.manifest.supports_island(),
            "flagship `{wid}` must declare NanoIsland support"
        );
        for island_size in WidgetSize::ALL_ISLAND {
            assert!(
                compiled.manifest.supported_sizes.contains(&island_size),
                "flagship `{wid}` missing {island_size:?} in manifest.sizes"
            );
            for locale_tag in ["zh-CN", "en-US"] {
                let logs = HostLogBuffer::new(true);
                let tel = Arc::new(telemetry_for_test_locale(locale_tag));
                let res = eval_widget_sandboxed(SandboxEvalRequest {
                    compiled: &compiled,
                    instance_id: 2026,
                    generation: 1,
                    size: island_size,
                    dev_mode: true,
                    stress_once: None,
                    telemetry: tel,
                    settings: Arc::new(BTreeMap::new()),
                    kv_store: Arc::clone(&kv),
                    net_service: Arc::clone(&net),
                    logs: logs.clone(),
                    action_slot: None,
                });
                assert!(
                    res.trap.is_none(),
                    "flagship `{wid}` trapped for {island_size:?} ({locale_tag}): {:?}",
                    res.trap
                );
                let tree = res.tree.expect("island widget tree");
                assert_eq!(tree.size, island_size);
                let serialized = serde_json::to_string(&tree).unwrap();
                assert!(
                    !contains_forbidden_emoji(&serialized),
                    "flagship `{wid}` emitted forbidden emoji for {island_size:?} ({locale_tag})"
                );
                let ir_warnings: Vec<_> = logs
                    .snapshot()
                    .into_iter()
                    .filter(|entry| entry.source == "ir")
                    .collect();
                assert!(
                    ir_warnings.is_empty(),
                    "flagship `{wid}` emitted IR warnings for {island_size:?} ({locale_tag}): {ir_warnings:?}"
                );
            }
        }
    }

    let catalog = shell_widgets::bundled_workshop_catalog();
    let island_entries = shell_widgets::filter_workshop_entries_island(&catalog, true);
    assert!(!island_entries.is_empty());
    for entry in island_entries {
        let src = entry.bundled_source.as_deref().expect("bundled island source");
        let compiled = compile_widget_source(&entry.id, &entry.id, src, true, None)
            .unwrap_or_else(|e| panic!("workshop `{}` failed compile: {e:?}", entry.id));
        assert!(compiled.manifest.supports_island());
        for island_size in WidgetSize::ALL_ISLAND {
            let logs = HostLogBuffer::new(true);
            let res = eval_widget_sandboxed(SandboxEvalRequest {
                compiled: &compiled,
                instance_id: 3030,
                generation: 1,
                size: island_size,
                dev_mode: true,
                stress_once: None,
                telemetry: Arc::new(HostTelemetrySnapshot::default()),
                settings: Arc::new(BTreeMap::new()),
                kv_store: Arc::clone(&kv),
                net_service: Arc::clone(&net),
                logs: logs.clone(),
                action_slot: None,
            });
            assert!(
                res.trap.is_none(),
                "workshop `{}` trapped for {island_size:?}: {:?}",
                entry.id,
                res.trap
            );
            assert_eq!(res.tree.expect("workshop island tree").size, island_size);
            let ir_warnings: Vec<_> = logs
                .snapshot()
                .into_iter()
                .filter(|e| e.source == "ir")
                .collect();
            assert!(
                ir_warnings.is_empty(),
                "workshop `{}` emitted IR warnings for {island_size:?}: {ir_warnings:?}",
                entry.id
            );
        }
    }
}

#[test]
fn nano_island_v2_efficiency_plugins_actions_and_content() {
    let tel = Arc::new(HostTelemetrySnapshot::default());
    let net = Arc::new(SwrNetService::new_headless());

    // 1. world_clock: dual timezone compact pill, 4 default cities, DST toggle & secondary cycle
    {
        let kv = Arc::new(WidgetKvStore::in_memory());
        let logs = HostLogBuffer::new(true);
        let src = shell_widgets::find_builtin_source("world_clock").expect("world_clock");
        let compiled = compile_widget_source("world_clock.rn", "world_clock", src, true, Some(&logs))
            .expect("compile world_clock");
        let r0 = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4001,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: None,
        });
        assert!(r0.trap.is_none(), "world_clock trapped: {:?}", r0.trap);
        let dump0 = format!("{:?}", r0.tree.expect("world_clock tree").root);
        assert!(dump0.contains("北京") && dump0.contains("东京") && dump0.contains("伦敦") && dump0.contains("纽约"));

        for slot in ["next_pair", "toggle_dst"] {
            let r = eval_widget_sandboxed(SandboxEvalRequest {
                compiled: &compiled,
                instance_id: 4001,
                generation: 1,
                size: WidgetSize::IslandCompact,
                dev_mode: true,
                stress_once: None,
                telemetry: Arc::clone(&tel),
                settings: Arc::new(BTreeMap::new()),
                kv_store: Arc::clone(&kv),
                net_service: Arc::clone(&net),
                logs: logs.clone(),
                action_slot: Some(slot),
            });
            assert!(r.trap.is_none(), "world_clock action `{slot}` trapped: {:?}", r.trap);
        }
    }

    // 2. holidays_countdown: statutory holidays + payday + custom milestone + actions
    {
        let kv = Arc::new(WidgetKvStore::in_memory());
        let logs = HostLogBuffer::new(true);
        let src = shell_widgets::find_builtin_source("holidays_countdown").expect("holidays_countdown");
        let compiled = compile_widget_source("holidays_countdown.rn", "holidays_countdown", src, true, Some(&logs))
            .expect("compile holidays_countdown");
        let mut settings = BTreeMap::new();
        settings.insert("payday_day".to_string(), "15".to_string());
        settings.insert("custom_title".to_string(), "发布里程碑".to_string());
        settings.insert("custom_date".to_string(), "2027-03-01".to_string());
        let settings = Arc::new(settings);
        let r0 = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4002,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::clone(&settings),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: None,
        });
        assert!(r0.trap.is_none(), "holidays_countdown trapped: {:?}", r0.trap);
        let dump0 = format!("{:?}", r0.tree.expect("holidays tree").root);
        assert!(dump0.contains("发薪日") || dump0.contains("元旦"));

        for slot in ["next_event", "filter_mode", "filter_mode"] {
            let r = eval_widget_sandboxed(SandboxEvalRequest {
                compiled: &compiled,
                instance_id: 4002,
                generation: 1,
                size: WidgetSize::IslandCompact,
                dev_mode: true,
                stress_once: None,
                telemetry: Arc::clone(&tel),
                settings: Arc::clone(&settings),
                kv_store: Arc::clone(&kv),
                net_service: Arc::clone(&net),
                logs: logs.clone(),
                action_slot: Some(slot),
            });
            assert!(r.trap.is_none(), "holidays_countdown action `{slot}` trapped: {:?}", r.trap);
        }
    }

    // 3. quick_translate: clipboard preview permitted (no net.http), toggle_dir, copy_result, safe open_web URI
    {
        let kv = Arc::new(WidgetKvStore::in_memory());
        let logs = HostLogBuffer::new(true);
        let src = shell_widgets::find_builtin_source("quick_translate").expect("quick_translate");
        let compiled = compile_widget_source("quick_translate.rn", "quick_translate", src, true, Some(&logs))
            .expect("compile quick_translate");
        assert!(
            shell_widgets::is_clipboard_preview_permitted(&compiled.manifest),
            "quick_translate must permit clipboard preview without net.http interlock"
        );
        let r_copy = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4003,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: Some("copy_result"),
        });
        assert!(r_copy.trap.is_none(), "quick_translate copy_result trapped: {:?}", r_copy.trap);
        let dump_copy = format!("{:?}", r_copy.tree.expect("translate tree").root);
        assert!(dump_copy.contains("已复制"), "expected copied confirmation: {dump_copy}");

        let r_web = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4003,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: Some("open_web"),
        });
        assert!(r_web.trap.is_none(), "quick_translate open_web trapped: {:?}", r_web.trap);
        assert!(
            r_web.actions.iter().any(|a| matches!(
                a,
                HostAction::OpenAllowedUri(uri) if uri.starts_with("https://translate.google.com/")
            )),
            "expected safe https translate deep link, got {:?}",
            r_web.actions
        );

        let r_dir = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4003,
            generation: 1,
            size: WidgetSize::IslandCompact,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs,
            action_slot: Some("toggle_dir"),
        });
        assert!(r_dir.trap.is_none(), "quick_translate toggle_dir trapped: {:?}", r_dir.trap);
    }

    // 4. notes_quick: add_quick, toggle_done_cur, next_note on IslandCompact & IslandExpanded
    {
        let kv = Arc::new(WidgetKvStore::in_memory());
        let logs = HostLogBuffer::new(true);
        let src = shell_widgets::find_builtin_source("notes_quick").expect("notes_quick");
        let compiled = compile_widget_source("notes_quick.rn", "notes_quick", src, true, Some(&logs))
            .expect("compile notes_quick");
        for (sz, slot) in [
            (WidgetSize::IslandExpanded, "add_quick"),
            (WidgetSize::IslandCompact, "toggle_done_cur"),
            (WidgetSize::IslandExpanded, "next_note"),
        ] {
            let r = eval_widget_sandboxed(SandboxEvalRequest {
                compiled: &compiled,
                instance_id: 4004,
                generation: 1,
                size: sz,
                dev_mode: true,
                stress_once: None,
                telemetry: Arc::clone(&tel),
                settings: Arc::new(BTreeMap::new()),
                kv_store: Arc::clone(&kv),
                net_service: Arc::clone(&net),
                logs: logs.clone(),
                action_slot: Some(slot),
            });
            assert!(r.trap.is_none(), "notes_quick `{slot}` ({sz:?}) trapped: {:?}", r.trap);
        }
    }

    // 5. stocks_crypto: spot gold + USD/CNY + watchlist badges in IslandExpanded & compact ticker cycle
    {
        let kv = Arc::new(WidgetKvStore::in_memory());
        let logs = HostLogBuffer::new(true);
        let src = shell_widgets::find_builtin_source("stocks_crypto").expect("stocks_crypto");
        let compiled = compile_widget_source("stocks_crypto.rn", "stocks_crypto", src, true, Some(&logs))
            .expect("compile stocks_crypto");
        let r0 = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4005,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: None,
        });
        assert!(r0.trap.is_none(), "stocks_crypto IslandExpanded trapped: {:?}", r0.trap);
        let dump0 = format!("{:?}", r0.tree.expect("stocks tree").root);
        assert!(
            dump0.contains("XAU/USD") && dump0.contains("USD/CNY"),
            "expected gold & FX quotes in stocks_crypto IslandExpanded: {dump0}"
        );
        for slot in ["cycle_ticker", "toggle_scheme", "cycle_list"] {
            let r = eval_widget_sandboxed(SandboxEvalRequest {
                compiled: &compiled,
                instance_id: 4005,
                generation: 1,
                size: WidgetSize::IslandCompact,
                dev_mode: true,
                stress_once: None,
                telemetry: Arc::clone(&tel),
                settings: Arc::new(BTreeMap::new()),
                kv_store: Arc::clone(&kv),
                net_service: Arc::clone(&net),
                logs: logs.clone(),
                action_slot: Some(slot),
            });
            assert!(r.trap.is_none(), "stocks_crypto `{slot}` trapped: {:?}", r.trap);
        }
    }

    // 6. weather_air: NodeLane-aligned IslandExpanded hourly matrix, 6-day toggle, 8-metric details & refresh
    {
        let kv = Arc::new(WidgetKvStore::in_memory());
        let logs = HostLogBuffer::new(true);
        let src = shell_widgets::find_builtin_source("weather_air").expect("weather_air");
        let compiled = compile_widget_source("weather_air.rn", "weather_air", src, true, Some(&logs))
            .expect("compile weather_air");
        let r_hourly = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4006,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: None,
        });
        assert!(r_hourly.trap.is_none(), "weather_air hourly trapped: {:?}", r_hourly.trap);
        let dump_h = format!("{:?}", r_hourly.tree.expect("weather hourly tree").root);
        assert!(
            dump_h.contains("nw_root")
                && dump_h.contains("nw_range_bar")
                && dump_h.contains("最低")
                && dump_h.contains("最高")
                && dump_h.contains("体感")
                && dump_h.contains("当地时间")
                && dump_h.contains("降水概率")
                && dump_h.contains("雨量 mm")
                && dump_h.contains("未来6天")
                && dump_h.contains("点按预报看详情"),
            "expected NodeLane 1:1 header + 5x7 hourly matrix in weather_air IslandExpanded: {dump_h}"
        );

        let r_daily = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4006,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: Some("toggle_daily"),
        });
        assert!(r_daily.trap.is_none(), "weather_air toggle_daily trapped: {:?}", r_daily.trap);
        let dump_d = format!("{:?}", r_daily.tree.expect("weather daily tree").root);
        assert!(
            dump_d.contains("nw_dmat")
                && dump_d.contains("当地日期")
                && dump_d.contains("最高气温")
                && dump_d.contains("最低气温")
                && dump_d.contains("逐时预报"),
            "expected NodeLane 1:1 6-day matrix after toggle_daily: {dump_d}"
        );

        let r_det = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4006,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: Some("toggle_details"),
        });
        assert!(r_det.trap.is_none(), "weather_air toggle_details trapped: {:?}", r_det.trap);
        let dump_det = format!("{:?}", r_det.tree.expect("weather details tree").root);
        assert!(
            dump_det.contains("nw_solar_bar")
                && dump_det.contains("白昼时长")
                && dump_det.contains("紫外线指数")
                && dump_det.contains("相对湿度")
                && dump_det.contains("能见度")
                && dump_det.contains("阵风")
                && dump_det.contains("日出")
                && dump_det.contains("日落")
                && dump_det.contains("点按返回预报"),
            "expected NodeLane 1:1 daylight arc + 4-metric details view after toggle_details: {dump_det}"
        );

        let r_ref = eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 4006,
            generation: 1,
            size: WidgetSize::IslandExpanded,
            dev_mode: true,
            stress_once: None,
            telemetry: Arc::clone(&tel),
            settings: Arc::new(BTreeMap::new()),
            kv_store: Arc::clone(&kv),
            net_service: Arc::clone(&net),
            logs: logs.clone(),
            action_slot: Some("refresh_weather"),
        });
        assert!(r_ref.trap.is_none(), "weather_air refresh_weather trapped: {:?}", r_ref.trap);
    }
}

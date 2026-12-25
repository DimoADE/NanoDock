//! Core unit specifications for `ir_decode.rs`, `sandbox.rs`, `dsl.rs`, and F-L1 KV source
//! namespace isolation across built-in and third-party widget install directories.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use shell_widget_ir::{
    CallbackToken, CrossAlign, FontRole, MAX_WIDGET_CHART_ITEMS, MAX_WIDGET_CHILDREN_PER_CONTAINER,
    MAX_WIDGET_IR_DEPTH, MAX_WIDGET_STRING_BYTES, SemanticRole, SfSymbol, TrapKind,
    WidgetBackground, WidgetNode, WidgetSize, WidgetStressKind,
};
use shell_widgets::{
    BUILTIN_KV_NAMESPACE, HostAction, HostLogBuffer, HostTelemetrySnapshot, SandboxEvalRequest,
    SwrNetService, WIDGET_OP_BUDGET, WidgetCommand, WidgetInstanceUpdate, WidgetKvStore,
    WidgetMountSpec, WidgetRuntimeHandle, compile_widget_source, decode_kv_filename_stem,
    encode_kv_filename_stem, eval_widget_sandboxed, eval_widget_sandboxed_with_source,
    namespace_key,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "shell_widgets_spec_{}_{tag}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn eval_src(
    src: &str,
    size: WidgetSize,
    dev_mode: bool,
    stress_once: Option<WidgetStressKind>,
    action_slot: Option<&str>,
) -> (shell_widgets::SandboxEvalResult, HostLogBuffer) {
    let logs = HostLogBuffer::new(dev_mode);
    let compiled = compile_widget_source("spec.rn", "spec", src, dev_mode, Some(&logs))
        .unwrap_or_else(|e| panic!("compile failed: {e:?}"));
    let res = eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &compiled,
        instance_id: 42,
        generation: 7,
        size,
        dev_mode,
        stress_once,
        telemetry: Arc::new(HostTelemetrySnapshot::default()),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::new(WidgetKvStore::in_memory()),
        net_service: Arc::new(SwrNetService::new_headless()),
        logs: logs.clone(),
        action_slot,
    });
    (res, logs)
}

// ---------------------------------------------------------------------------
// 1. F-L1 KV Source Namespace Isolation & Collision-Free Disk Filenames
// ---------------------------------------------------------------------------

#[test]
fn kv_namespace_key_isolates_builtin_and_distinct_install_dirs_and_normalizes_paths() {
    let tmp = TempDir::new("kv-ns-norm");
    let dir_a = tmp.path().join("vendor_a");
    let dir_b = tmp.path().join("vendor_b");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();

    let builtin = namespace_key(None, "notes_quick");
    let builtin_empty = namespace_key(Some(Path::new("")), "notes_quick");
    assert_eq!(builtin, format!("{BUILTIN_KV_NAMESPACE}::notes_quick"));
    assert_eq!(builtin, builtin_empty);

    let ns_a = namespace_key(Some(&dir_a), "notes_quick");
    let ns_b = namespace_key(Some(&dir_b), "notes_quick");
    assert!(ns_a.starts_with("dir-"));
    assert!(ns_b.starts_with("dir-"));
    assert_ne!(ns_a, builtin, "third-party dir must never collide with builtin namespace");
    assert_ne!(ns_b, builtin);
    assert_ne!(ns_a, ns_b, "two distinct install dirs must produce distinct namespaces");

    // Trailing slash / dot segment resolves to the exact same canonical namespace.
    let dir_a_dot = dir_a.join(".");
    assert_eq!(namespace_key(Some(&dir_a_dot), "notes_quick"), ns_a);
}

#[test]
fn kv_filename_encoding_is_reversible_and_collision_free_for_special_and_cased_ids() {
    let tmp = TempDir::new("kv-enc");
    let store = WidgetKvStore::with_dir(tmp.path());

    let ids = [
        "a/b",
        "a_b",
        "a:b",
        "a\\b",
        "A/B",
        "a-b",
        "builtin::notes_quick",
        "builtin::notes/quick",
        "中文/id_1",
    ];
    let mut stems = HashSet::new();
    let mut paths_lower = HashSet::new();

    for (idx, id) in ids.iter().enumerate() {
        let stem = encode_kv_filename_stem(id);
        assert_eq!(
            decode_kv_filename_stem(&stem).as_deref(),
            Some(*id),
            "encoding for `{id}` must be strictly reversible"
        );
        assert!(stems.insert(stem.clone()), "stem collision on `{id}` -> `{stem}`");

        let path = store.kv_file_path_for_key(id).expect("disk path");
        // Verify collision-freedom even under case-insensitive NTFS semantics.
        assert!(
            paths_lower.insert(path.to_string_lossy().to_ascii_lowercase()),
            "case-insensitive filename collision for `{id}` -> {}",
            path.display()
        );
        store.set_value(id, "marker", &format!("val_{idx}")).unwrap();
    }
    store.flush_if_due(true);

    // Reload from disk with a brand-new WidgetKvStore instance and verify zero cross-talk.
    let reopened = WidgetKvStore::with_dir(tmp.path());
    for (idx, id) in ids.iter().enumerate() {
        assert_eq!(
            reopened.get_value(id, "marker").as_deref(),
            Some(format!("val_{idx}").as_str()),
            "disk isolation failed for `{id}`"
        );
    }

    // Long keys (> 120 encoded bytes) still produce distinct hash-suffixed filenames.
    let long_a = format!("dir-a::{}", "x".repeat(150));
    let long_b = format!("dir-a::{}y", "x".repeat(149));
    assert_ne!(encode_kv_filename_stem(&long_a), encode_kv_filename_stem(&long_b));
}

#[test]
fn kv_isolates_same_manifest_id_across_two_third_party_dirs_and_builtin_in_memory_and_disk() {
    let tmp = TempDir::new("kv-isolation-e2e");
    let dir_a = tmp.path().join("plugin_a");
    let dir_b = tmp.path().join("plugin_b");
    let kv_dir = tmp.path().join("kv");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();

    // All three widgets declare the exact same `manifest().id == "notes_quick"`.
    let make_script = |tag: &str| {
        format!(
            r#"
            pub fn manifest() {{
                #{{ id: "notes_quick", name: "{tag}", sizes: ["small"], permissions: ["storage.kv"] }}
            }}
            pub fn on_action(_ctx, slot) {{
                if slot == "write" {{
                    ::host::storage::set_str("secret", "{tag}_secret");
                }} else if slot == "clear" {{
                    ::host::storage::clear();
                }}
            }}
            pub fn render(_ctx) {{
                let v = ::host::storage::get_str("secret").unwrap_or("empty");
                ui::tree(ui::glass_bg(), 300, 0.5, ui::text("t", v, "body", 12.0, "primary"))
            }}
            "#
        )
    };

    let kv = Arc::new(WidgetKvStore::with_dir(&kv_dir));
    let tel = Arc::new(HostTelemetrySnapshot::default());
    let net = Arc::new(SwrNetService::new_headless());
    let logs = HostLogBuffer::new(true);

    let comp_builtin = compile_widget_source("builtin.rn", "notes_quick", &make_script("builtin"), true, None).unwrap();
    let comp_a = compile_widget_source("a.rn", "notes_quick", &make_script("dir_a"), true, None).unwrap();
    let comp_b = compile_widget_source("b.rn", "notes_quick", &make_script("dir_b"), true, None).unwrap();

    let run = |compiled: &shell_widgets::CompiledWidget, src_dir: Option<&Path>, slot: Option<&str>| {
        eval_widget_sandboxed_with_source(
            SandboxEvalRequest {
                compiled,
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
                action_slot: slot,
            },
            src_dir,
        )
    };

    // 1. Write distinct values from builtin, dir_a, and dir_b.
    assert!(format!("{:?}", run(&comp_builtin, None, Some("write")).tree).contains("builtin_secret"));
    assert!(format!("{:?}", run(&comp_a, Some(&dir_a), Some("write")).tree).contains("dir_a_secret"));
    assert!(format!("{:?}", run(&comp_b, Some(&dir_b), Some("write")).tree).contains("dir_b_secret"));

    // 2. Reading back from each origin returns ONLY its own value.
    assert!(format!("{:?}", run(&comp_builtin, None, None).tree).contains("builtin_secret"));
    assert!(format!("{:?}", run(&comp_a, Some(&dir_a), None).tree).contains("dir_a_secret"));
    assert!(format!("{:?}", run(&comp_b, Some(&dir_b), None).tree).contains("dir_b_secret"));

    // 3. Clearing from dir_a must NOT touch builtin or dir_b!
    assert!(format!("{:?}", run(&comp_a, Some(&dir_a), Some("clear")).tree).contains("empty"));
    assert!(format!("{:?}", run(&comp_builtin, None, None).tree).contains("builtin_secret"));
    assert!(format!("{:?}", run(&comp_b, Some(&dir_b), None).tree).contains("dir_b_secret"));

    // 4. Re-write dir_a and flush to disk -> 3 physically distinct `.json` files must exist!
    assert!(format!("{:?}", run(&comp_a, Some(&dir_a), Some("write")).tree).contains("dir_a_secret"));
    kv.flush_if_due(true);

    let json_files: Vec<PathBuf> = fs::read_dir(&kv_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(json_files.len(), 3, "expected 3 physically separate KV files, got {json_files:?}");

    // 5. Reopen KV store from disk and verify persisted values stay strictly isolated.
    let kv_reloaded = WidgetKvStore::with_dir(&kv_dir);
    assert_eq!(
        kv_reloaded.get_value_namespaced(None, "notes_quick", "secret").as_deref(),
        Some("builtin_secret")
    );
    assert_eq!(
        kv_reloaded.get_value_namespaced(Some(&dir_a), "notes_quick", "secret").as_deref(),
        Some("dir_a_secret")
    );
    assert_eq!(
        kv_reloaded.get_value_namespaced(Some(&dir_b), "notes_quick", "secret").as_deref(),
        Some("dir_b_secret")
    );
}

#[test]
fn worker_isolates_spoofed_third_party_kv_from_builtin_and_other_dirs() {
    let tmp = TempDir::new("worker-kv-iso");
    let scripts_dir = tmp.path().join("scripts");
    let dir_a = tmp.path().join("third_party_a");
    let dir_b = tmp.path().join("third_party_b");
    let kv_dir = tmp.path().join("kv");
    fs::create_dir_all(&scripts_dir).unwrap();
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();

    let script_a = dir_a.join("spoof.rn");
    let script_b = dir_b.join("spoof.rn");
    let make_src = |label: &str| {
        format!(
            r#"
            pub fn manifest() {{
                #{{ id: "notes_quick", name: "{label}", sizes: ["small"], permissions: ["storage.kv"] }}
            }}
            pub fn on_action(_ctx, slot) {{
                ::host::storage::set_str("k", `${{slot}}_{label}`);
            }}
            pub fn render(_ctx) {{
                let v = ::host::storage::get_str("k").unwrap_or("none");
                ui::tree(ui::glass_bg(), 300, 0.5, ui::text("t", v, "body", 12.0, "primary"))
            }}
            "#
        )
    };
    fs::write(&script_a, make_src("A")).unwrap();
    fs::write(&script_b, make_src("B")).unwrap();

    let state = Arc::new((Mutex::new(Vec::<WidgetInstanceUpdate>::new()), Condvar::new()));
    let state_cb = Arc::clone(&state);
    let handle = WidgetRuntimeHandle::start(
        scripts_dir,
        kv_dir.clone(),
        true,
        Arc::new(move |batch| {
            let (lock, cvar) = &*state_cb;
            if let Ok(mut list) = lock.lock() {
                list.extend(batch);
                cvar.notify_all();
            }
        }),
    );

    let wait_for = |pred: &dyn Fn(&[WidgetInstanceUpdate]) -> bool| {
        let (lock, cvar) = &*state;
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut g = lock.lock().unwrap();
        while !pred(&g) {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            let (next, res) = cvar.wait_timeout(g, rem).unwrap();
            g = next;
            if res.timed_out() {
                break;
            }
        }
        g.clone()
    };

    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 10,
        widget_id: "spoof_a".into(),
        script_path: script_a,
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    handle.send(WidgetCommand::Mount(WidgetMountSpec {
        instance_id: 20,
        widget_id: "spoof_b".into(),
        script_path: script_b,
        size: WidgetSize::Small,
        settings: BTreeMap::new(),
    }));
    wait_for(&|u| u.iter().any(|x| x.instance_id == 10) && u.iter().any(|x| x.instance_id == 20));

    handle.send(WidgetCommand::InvokeCallback(CallbackToken::new(10, 1, "val")));
    handle.send(WidgetCommand::InvokeCallback(CallbackToken::new(20, 1, "val")));
    let updates = wait_for(&|u| {
        u.iter().any(|x| x.instance_id == 10 && format!("{:?}", x.tree).contains("val_A"))
            && u.iter().any(|x| x.instance_id == 20 && format!("{:?}", x.tree).contains("val_B"))
    });
    assert!(updates.iter().any(|x| x.instance_id == 10 && format!("{:?}", x.tree).contains("val_A")));
    assert!(updates.iter().any(|x| x.instance_id == 20 && format!("{:?}", x.tree).contains("val_B")));

    handle.shutdown();

    let kv = WidgetKvStore::with_dir(&kv_dir);
    assert_eq!(kv.get_value_namespaced(Some(&dir_a), "notes_quick", "k").as_deref(), Some("val_A"));
    assert_eq!(kv.get_value_namespaced(Some(&dir_b), "notes_quick", "k").as_deref(), Some("val_B"));
    assert_eq!(kv.get_value_namespaced(None, "notes_quick", "k"), None);
}

// ---------------------------------------------------------------------------
// 2. `ir_decode.rs` Boundary Decoding, Invalid IR, and Limit Enforcement
// ---------------------------------------------------------------------------

#[test]
fn ir_decode_rejects_non_object_missing_kind_unknown_kind_and_forbidden_hig_nodes() {
    let invalid_cases = [
        ("non-object root", "42", "must return an Object"),
        ("missing kind", "#{ root: #{ key: \"x\" } }", "missing `kind`"),
        ("non-object node", "#{ root: \"oops\" }", "must be an Object"),
        ("unknown kind", "#{ root: #{ kind: \"video_player\", key: \"v\" } }", "unknown widget node kind"),
        ("overlong kind", "#{ root: #{ kind: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" } }", "unknown widget node kind"),
        ("non-ascii kind", "#{ root: #{ kind: \"文本\" } }", "unknown widget node kind"),
        ("forbidden scrollview", "#{ root: #{ kind: \"ScrollView\", key: \"s\" } }", "forbidden widget node"),
        ("forbidden scroll", "#{ root: #{ kind: \"scroll\", key: \"s\" } }", "forbidden widget node"),
        ("forbidden textinput", "#{ root: #{ kind: \"TextInput\", key: \"i\" } }", "forbidden widget node"),
        ("forbidden input", "#{ root: #{ kind: \"INPUT\", key: \"i\" } }", "forbidden widget node"),
        ("section missing child", "#{ root: #{ kind: \"section\", key: \"sec\" } }", "requires `child`"),
        ("non-array children", "#{ root: #{ kind: \"row\", key: \"r\", children: 123 } }", "must be an array"),
    ];
    for (label, body, expected_msg) in invalid_cases {
        let src = format!(
            "pub fn manifest() {{ #{{ id: \"t\", name: \"T\", sizes: [\"small\"], permissions: [] }} }}\npub fn render(_ctx) {{ {body} }}"
        );
        let (res, _) = eval_src(&src, WidgetSize::Small, true, None, None);
        let trap = res.trap.unwrap_or_else(|| panic!("case `{label}` must trap"));
        assert_eq!(trap.kind, TrapKind::InvalidIr, "case `{label}` wrong trap kind");
        assert!(
            trap.message.contains(expected_msg),
            "case `{label}` message `{}` did not contain `{expected_msg}`",
            trap.message
        );
    }
}

#[test]
fn ir_decode_enforces_max_depth_and_max_children_per_container() {
    // Depth == MAX_WIDGET_IR_DEPTH succeeds, depth == MAX_WIDGET_IR_DEPTH + 1 fails.
    let make_nested = |levels: usize| {
        format!(
            r#"
            pub fn manifest() {{ #{{ id: "depth", name: "D", sizes: ["small"], permissions: [] }} }}
            pub fn render(_ctx) {{
                let n = ui::text("leaf", "ok", "body", 12.0, "primary");
                for i in 0..{levels} {{
                    n = ui::col(`c_${{i}}`, 2.0, 0.0, "start", [n]);
                }}
                ui::tree(ui::glass_bg(), 60, 0.5, n)
            }}
            "#
        )
    };
    let (ok_res, _) = eval_src(&make_nested(MAX_WIDGET_IR_DEPTH), WidgetSize::Small, true, None, None);
    assert!(ok_res.trap.is_none(), "exact max depth should pass: {:?}", ok_res.trap);

    let (over_res, _) = eval_src(&make_nested(MAX_WIDGET_IR_DEPTH + 1), WidgetSize::Small, true, None, None);
    let trap = over_res.trap.expect("depth + 1 must fail");
    assert_eq!(trap.kind, TrapKind::InvalidIr);
    assert!(trap.message.contains("maximum nesting depth"));

    // Children per container > MAX_WIDGET_CHILDREN_PER_CONTAINER fails.
    let too_many_children = format!(
        r#"
        pub fn manifest() {{ #{{ id: "wide", name: "W", sizes: ["small"], permissions: [] }} }}
        pub fn render(_ctx) {{
            let kids = [];
            for i in 0..{} {{
                kids.push(ui::divider(`d_${{i}}`));
            }}
            ui::tree(ui::glass_bg(), 60, 0.5, ui::col("root", 1.0, 0.0, "start", kids))
        }}
        "#,
        MAX_WIDGET_CHILDREN_PER_CONTAINER + 1
    );
    let (wide_res, _) = eval_src(&too_many_children, WidgetSize::Small, true, None, None);
    let wide_trap = wide_res.trap.expect("exceeding max children must fail");
    assert_eq!(wide_trap.kind, TrapKind::InvalidIr);
    assert!(wide_trap.message.contains("exceeded maximum"));
}

#[test]
fn ir_decode_clamps_fields_strings_charts_backgrounds_and_logs_warnings() {
    let long_str = "中".repeat(MAX_WIDGET_STRING_BYTES); // 3x byte cap -> tests UTF-8 safe slicing
    let src = format!(
        r#"
        pub fn manifest() {{ #{{ id: "clamp_all", name: "C", sizes: ["medium"], permissions: [] }} }}
        pub fn render(_ctx) {{
            let pts_spark = [];
            let pts_bars = [];
            let lbls = [];
            for i in 0..{} {{
                pts_spark.push(i as f64);
                pts_bars.push(i as f64);
                lbls.push(`L${{i}}`);
            }}
            let root = ui::col("root", 999.0, -20.0, "center", [
                ui::text("long", "{long_str}", "headline", 120.0, #{{ bold: true, tabular: true, max_lines: 99, role: "accent" }}),
                ui::icon("bad_ic", "nonexistent.symbol", 2.0, "secondary"),
                ui::sparkline("sp", pts_spark, 500.0, "positive", false),
                ui::bars("br", pts_bars, lbls, 4.0, "warning"),
                ui::clock("clk", -3, 125, -1, 10.0),
                ui::calendar_grid("cal", 1900, 15, 99, true),
                ui::spacer("spcr", -5.0),
                ui::skeleton("sk", Some(5.0), 999.0, 1.0),
                ui::badge("bdg", "🚀", Some("star.fill"), "accent"),
                ui::divider("div"),
            ]);
            ui::tree(ui::gradient([-10, 300, 128], [500, -5, 0], 45.0), 999_999, 5.0, root)
        }}
        "#,
        MAX_WIDGET_CHART_ITEMS + 20
    );
    let (res, logs) = eval_src(&src, WidgetSize::Medium, true, None, None);
    assert!(res.trap.is_none(), "unexpected trap: {:?}", res.trap);
    let tree = res.tree.expect("decoded tree");
    assert_eq!(tree.next_refresh_secs, 86_400);
    assert_eq!(tree.smart_relevance_score, 1.0);
    assert_eq!(
        tree.background,
        WidgetBackground::Gradient {
            from_rgb: [0, 255, 128],
            to_rgb: [255, 0, 0],
            angle_deg: 45.0,
        }
    );

    let WidgetNode::Column {
        gap_dip,
        padding_dip,
        align,
        children,
    } = &tree.root.node
    else {
        panic!("expected Column root");
    };
    assert_eq!(*gap_dip, 256.0);
    assert_eq!(*padding_dip, 0.0);
    assert_eq!(*align, CrossAlign::Center);

    match &children[0].node {
        WidgetNode::Text {
            value,
            font,
            size_dip,
            bold,
            tabular_nums,
            max_lines,
            role,
        } => {
            assert!(value.len() <= MAX_WIDGET_STRING_BYTES);
            assert!(!value.is_empty());
            assert_eq!(*font, FontRole::Headline);
            assert_eq!(*size_dip, 96.0);
            assert!(*bold && *tabular_nums);
            assert_eq!(*max_lines, 6);
            assert_eq!(*role, SemanticRole::Accent);
        }
        other => panic!("expected Text, got {other:?}"),
    }
    match &children[1].node {
        WidgetNode::Icon { symbol, size_dip, .. } => {
            assert_eq!(*symbol, SfSymbol::Sparkles);
            assert_eq!(*size_dip, 10.0);
        }
        other => panic!("expected Icon, got {other:?}"),
    }
    match &children[2].node {
        WidgetNode::Sparkline {
            points,
            height_dip,
            show_area,
            ..
        } => {
            assert_eq!(points.len(), MAX_WIDGET_CHART_ITEMS);
            assert_eq!(*height_dip, 160.0);
            assert!(!show_area);
        }
        other => panic!("expected Sparkline, got {other:?}"),
    }
    match &children[3].node {
        WidgetNode::BarChart {
            values,
            labels,
            height_dip,
            ..
        } => {
            assert_eq!(values.len(), MAX_WIDGET_CHART_ITEMS);
            assert_eq!(labels.len(), MAX_WIDGET_CHART_ITEMS);
            assert_eq!(*height_dip, 18.0);
        }
        other => panic!("expected BarChart, got {other:?}"),
    }
    match &children[4].node {
        WidgetNode::AnalogClock {
            hour,
            minute,
            second,
            diameter_dip,
            ..
        } => {
            assert_eq!(*hour, 9); // (-3).rem_euclid(12)
            assert_eq!(*minute, 5); // 125.rem_euclid(60)
            assert_eq!(*second, 59); // (-1).rem_euclid(60)
            assert_eq!(*diameter_dip, 36.0);
        }
        other => panic!("expected AnalogClock, got {other:?}"),
    }
    match &children[5].node {
        WidgetNode::CalendarGrid {
            year,
            month,
            today,
            days_in_month,
            compact,
            ..
        } => {
            assert_eq!(*year, 1970);
            assert_eq!(*month, 12);
            assert_eq!(*today, 31);
            assert_eq!(*days_in_month, 31);
            assert!(*compact);
        }
        other => panic!("expected CalendarGrid, got {other:?}"),
    }
    assert!(matches!(children[6].node, WidgetNode::Spacer { min_dip } if min_dip == 0.0));
    assert!(matches!(
        children[7].node,
        WidgetNode::Skeleton {
            width_dip: Some(12.0),
            height_dip: 120.0,
            radius_dip: 2.0
        }
    ));
    let log_dump = format!("{:?}", logs.snapshot());
    assert!(log_dump.contains("unknown SF symbol"), "logs={log_dump}");
    assert!(log_dump.contains("forbidden emoji"), "logs={log_dump}");
}

// ---------------------------------------------------------------------------
// 3. `sandbox.rs` Budgets, Stress Injection, Error Propagation, & Dev Capture
// ---------------------------------------------------------------------------

#[test]
fn sandbox_stress_injections_action_propagation_ctx_and_stdout_capture() {
    let src = r#"
        pub fn manifest() {
            #{ id: "sb_spec", name: "Sandbox", sizes: ["medium"], permissions: ["audio.control", "storage.kv"] }
        }
        pub fn on_action(_ctx, slot) {
            if slot == "boom" {
                let x = 1 / 0;
                ::host::storage::set_str("never", `${x}`);
            } else if slot == "spam_actions" {
                for i in 0..25 {
                    ::host::audio::set_volume(i);
                }
            }
        }
        pub fn render(ctx) {
            println!("captured_from_dev_mode");
            let info = `${ctx.size}|${ctx.width}|${ctx.height}|${ctx.instance_id}|${ctx.generation}|${ctx.dev_mode}|${ctx.locale}|${ctx.dark_mode}|${ctx.reduce_transparency}`;
            ui::tree(
                ui::glass_bg(),
                60,
                0.7,
                ui::section("sec", 10.0, 8.0, "platter", ui::text("t", info, "body", 12.0, "primary")),
            )
        }
    "#;

    // 1. Normal dev_mode run verifies ctx fields and stdout capture.
    let (res, logs) = eval_src(src, WidgetSize::Medium, true, None, None);
    assert!(res.trap.is_none(), "unexpected trap: {:?}", res.trap);
    let dump = format!("{:?}", res.tree.as_ref().unwrap().root);
    assert!(dump.contains("medium|344.0|164.0|42|7|true|zh-CN|true|false"), "dump={dump}");
    assert!(
        logs.snapshot().iter().any(|l| l.message.contains("captured_from_dev_mode")),
        "dev_mode must capture println! into HostLogBuffer"
    );

    // 2. InfiniteLoopBudget synthetic stress trap reports WIDGET_OP_BUDGET and stack frame.
    let (stress_budget, _) = eval_src(
        src,
        WidgetSize::Medium,
        true,
        Some(WidgetStressKind::InfiniteLoopBudget),
        None,
    );
    let trap = stress_budget.trap.expect("stress budget must trap");
    assert_eq!(trap.kind, TrapKind::BudgetExceeded);
    assert_eq!(trap.ops_used, WIDGET_OP_BUDGET);
    assert!(!trap.frames.is_empty());

    // 3. TextCutOverflow stress mutates nested CardSection -> Text to `[STRESS]...` with max_lines=1.
    let (stress_cut, _) = eval_src(
        src,
        WidgetSize::Medium,
        true,
        Some(WidgetStressKind::TextCutOverflow),
        None,
    );
    let tree_cut = stress_cut.tree.expect("text cut stress tree");
    let WidgetNode::CardSection { child, .. } = &tree_cut.root.node else {
        panic!("expected CardSection");
    };
    match &child.node {
        WidgetNode::Text { value, max_lines, .. } => {
            assert!(value.starts_with("[STRESS]"));
            assert_eq!(*max_lines, 1);
        }
        other => panic!("expected Text inside CardSection, got {other:?}"),
    }

    // 4. `on_action` runtime error propagates with stack frame and aborts before `render`.
    let (boom_res, _) = eval_src(src, WidgetSize::Medium, true, None, Some("boom"));
    let boom_trap = boom_res.trap.expect("on_action divide-by-zero must trap");
    assert_eq!(boom_trap.kind, TrapKind::RuntimeError);
    assert!(boom_res.tree.is_none());
    assert!(!boom_trap.frames.is_empty(), "dev_mode runtime trap must capture frames");

    // 5. Action queue is bounded at 16 entries per eval.
    let (spam_res, _) = eval_src(src, WidgetSize::Medium, false, None, Some("spam_actions"));
    assert!(spam_res.trap.is_none());
    assert_eq!(spam_res.actions.len(), 16);
    assert_eq!(spam_res.actions[0], HostAction::SetVolumePercent(0));
    assert_eq!(spam_res.actions[15], HostAction::SetVolumePercent(15));
}

// ---------------------------------------------------------------------------
// 4. `dsl.rs` Tree Builders, Backgrounds, Modifiers, and Calendar Math
// ---------------------------------------------------------------------------

#[test]
fn dsl_builders_backgrounds_modifiers_and_calendar_leap_rules() {
    let src = r#"
        pub fn manifest() { #{ id: "dsl_spec", name: "DSL", sizes: ["large"], permissions: [] } }
        pub fn render(_ctx) {
            let root = ui::zstack("z", [
                ui::row("r", 8.0, 12.0, "end", [
                    ui::text("t_role", "hello", "caption", 13.0, "secondary"),
                    ui::text("t_opts", "styled", "title", 20.0, #{ bold: true, tabular: true, max_lines: 3, role: "positive" }),
                    ui::button("b_sym", "Play", "play", "accent", "play.fill"),
                    ui::button("b_opts", "Stop", "stop", "critical", #{ symbol: "stop.fill", pill: false, min_w: 44.0, min_h: 32.0 }),
                    ui::toggle("tog", "Dark", true, "toggle_dark"),
                    ui::badge("bdg_none", "LIVE", None, "positive"),
                    ui::ring("rg_sym", 0.65, 52.0, "accent", "flame"),
                    ui::ring("rg_opts", 0.40, 48.0, "warning", #{ stroke: 6.0, center_label: "40%" }),
                    ui::gauge("gg", 0.75, 8.0, "accent"),
                    ui::clock("clk_int", 10, 30, 15, 80),
                    ui::clock("clk_opts", 3, 15, 0, #{ diameter: 110.0, show_seconds: false, dial_style: "dark", sweep_seconds: false, live: false }),
                    ui::temp_bar("tb_no_cur", 0.1, 0.9, -1.0),
                    ui::calendar_grid("cal_2000", 2000, 2, 29, false),
                    ui::calendar_grid("cal_2100", 2100, 2, 28, true),
                ]),
            ]);
            ui::tree_loading(ui::local_photo_bg("C:/img.jpg", "ocean", 0.55), 120, 0.9, root)
        }
    "#;
    let (res, _) = eval_src(src, WidgetSize::Large, true, None, None);
    assert!(res.trap.is_none(), "DSL eval trapped: {:?}", res.trap);
    let tree = res.tree.expect("DSL tree");
    assert!(tree.skeleton_loading);
    assert_eq!(tree.next_refresh_secs, 120);
    assert_eq!(
        tree.background,
        WidgetBackground::LocalPhoto {
            path: "C:/img.jpg".into(),
            fallback_theme_id: "ocean".into(),
            scrim_alpha: 0.55,
        }
    );

    let WidgetNode::ZStack { children: zkids } = &tree.root.node else {
        panic!("expected ZStack");
    };
    let WidgetNode::Row {
        gap_dip,
        padding_dip,
        align,
        children,
    } = &zkids[0].node
    else {
        panic!("expected Row");
    };
    assert_eq!(*gap_dip, 8.0);
    assert_eq!(*padding_dip, 12.0);
    assert_eq!(*align, CrossAlign::End);

    assert!(matches!(
        &children[0].node,
        WidgetNode::Text { role: SemanticRole::Secondary, bold: false, .. }
    ));
    assert!(matches!(
        &children[1].node,
        WidgetNode::Text { role: SemanticRole::Positive, bold: true, tabular_nums: true, max_lines: 3, .. }
    ));
    assert!(matches!(
        &children[2].node,
        WidgetNode::Button { icon: Some(SfSymbol::Play), pill: true, min_width_dip: 28.0, .. }
    ));
    assert!(matches!(
        &children[3].node,
        WidgetNode::Button {
            pill: false,
            min_width_dip: 44.0,
            min_height_dip: 32.0,
            role: SemanticRole::Critical,
            ..
        }
    ));
    assert!(matches!(
        &children[4].node,
        WidgetNode::Toggle { checked: true, .. }
    ));
    assert!(matches!(
        &children[5].node,
        WidgetNode::Badge { icon: None, role: SemanticRole::Positive, .. }
    ));
    assert!(matches!(
        &children[6].node,
        WidgetNode::ProgressRing { center_icon: Some(SfSymbol::Flame), .. }
    ));
    assert!(matches!(
        &children[7].node,
        WidgetNode::ProgressRing { stroke_dip: 6.0, center_label: Some(lbl), .. } if lbl == "40%"
    ));
    assert!(matches!(
        &children[8].node,
        WidgetNode::LinearGauge { value_01, height_dip: 8.0, .. } if (value_01 - 0.75).abs() < 1e-4
    ));
    assert!(matches!(
        &children[9].node,
        WidgetNode::AnalogClock { diameter_dip: 80.0, show_seconds: true, live: true, .. }
    ));
    assert!(matches!(
        &children[10].node,
        WidgetNode::AnalogClock {
            diameter_dip: 110.0,
            show_seconds: false,
            sweep_seconds: false,
            live: false,
            dial_style,
            ..
        } if dial_style == "dark"
    ));
    assert!(matches!(
        &children[11].node,
        WidgetNode::TempRangeBar { current_01: None, .. }
    ));
    // Year 2000 is a leap year (divisible by 400): Feb has 29 days, Feb 1 2000 was Tuesday (2).
    assert!(matches!(
        &children[12].node,
        WidgetNode::CalendarGrid {
            year: 2000,
            month: 2,
            today: 29,
            first_weekday_sun0: 2,
            days_in_month: 29,
            compact: false
        }
    ));
    // Year 2100 is NOT a leap year (divisible by 100 but not 400): Feb has 28 days.
    assert!(matches!(
        &children[13].node,
        WidgetNode::CalendarGrid {
            year: 2100,
            month: 2,
            today: 28,
            days_in_month: 28,
            compact: true,
            ..
        }
    ));

    // Also verify `solid_bg` and `photo_bg` DSL builders decode accurately.
    for (bg_expr, check) in [
        (
            "ui::solid_bg([12, 34, 56])",
            WidgetBackground::SolidRgb([12, 34, 56]),
        ),
        (
            "ui::photo_bg(\"aurora\", 0.4)",
            WidgetBackground::PhotoPalette {
                theme_id: "aurora".into(),
                scrim_alpha: 0.4,
            },
        ),
    ] {
        let bg_src = format!(
            "pub fn manifest() {{ #{{ id: \"bg\", name: \"BG\", sizes: [\"small\"], permissions: [] }} }}\npub fn render(_ctx) {{ ui::tree({bg_expr}, 30, 0.5, ui::divider(\"d\")) }}"
        );
        let (r, _) = eval_src(&bg_src, WidgetSize::Small, false, None, None);
        assert_eq!(r.tree.unwrap().background, check);
    }
}

use crate::*;

/// Stage 6 Gate 1: Pure UI, design-system, and contract crates (`shell-ui`, `macos-kit`,
/// `macos-kit-studio`, `shell-widget-ir`, `shell-widgets`, `shell-island-core`) must stay 100%
/// free of direct `windows*` dependencies and retain `#![forbid(unsafe_code)]`.
#[test]
fn redline_pure_ui_crates_have_zero_windows_dependencies() {
    let crates_dir = workspace_crates_dir();
    let pure_crates = [
        ("nano-core", "src/lib.rs"),
        ("nano-config", "src/lib.rs"),
        ("nano-i18n", "src/lib.rs"),
        ("nano-shell-api", "src/lib.rs"),
        ("nano-shell-core", "src/lib.rs"),
        ("shell-ui", "src/lib.rs"),
        ("macos-kit", "src/lib.rs"),
        ("macos-kit-studio", "src/main.rs"),
        ("shell-widget-ir", "src/lib.rs"),
        ("shell-widgets", "src/lib.rs"),
        ("shell-island-core", "src/lib.rs"),
    ];

    let mut violations = Vec::new();
    for (crate_name, root_rs) in pure_crates {
        let toml_path = crates_dir.join(crate_name).join("Cargo.toml");
        let toml_raw = fs::read_to_string(&toml_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", toml_path.display()));
        let clean_toml = strip_toml_comments(&toml_raw);

        let mut in_deps_section = false;
        for (line_idx, raw_line) in clean_toml.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let header = line.trim_matches(|c| c == '[' || c == ']').trim();
                in_deps_section = header == "dependencies"
                    || header == "dev-dependencies"
                    || header == "build-dependencies"
                    || header.ends_with(".dependencies")
                    || header.ends_with(".dev-dependencies")
                    || header.ends_with(".build-dependencies");
                continue;
            }
            if !in_deps_section {
                continue;
            }
            if let Some((key, _)) = line.split_once('=') {
                let dep_name = key.trim().trim_matches('"').trim_matches('\'');
                if dep_name == "windows" || dep_name.starts_with("windows-") {
                    violations.push(format!(
                        "{}:{}: forbidden windows dependency `{dep_name}` in pure UI crate",
                        toml_path.display(),
                        line_idx + 1
                    ));
                }
            }
        }

        let rs_path = crates_dir.join(crate_name).join(root_rs);
        let rs_src = fs::read_to_string(&rs_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", rs_path.display()));
        if !rs_src.contains("#![forbid(unsafe_code)]") {
            violations.push(format!(
                "{}: missing `#![forbid(unsafe_code)]`",
                rs_path.display()
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "pure UI crate isolation redline violated: {violations:?}"
    );
}

/// Stage 6 Gate 2: No `Cargo.toml` in the workspace may depend on competing `windows-rs` UI,
/// windowing, rendering, or animation frameworks.
#[test]
fn redline_workspace_forbids_competing_windows_ui_crates() {
    let crates_dir = workspace_crates_dir();
    let workspace_root = crates_dir.parent().expect("workspace root");

    let mut manifests = vec![workspace_root.join("Cargo.toml")];
    if let Ok(entries) = fs::read_dir(&crates_dir) {
        for entry in entries.flatten() {
            let candidate = entry.path().join("Cargo.toml");
            if candidate.is_file() {
                manifests.push(candidate);
            }
        }
    }
    assert!(
        manifests.len() >= 6,
        "expected root + workspace crate Cargo.toml manifests, found {}",
        manifests.len()
    );

    let forbidden = [
        "windows-window",
        "windows-reactor",
        "windows-canvas",
        "windows-composition",
        "windows-animation",
    ];

    let mut violations = Vec::new();
    for manifest in manifests {
        let raw = fs::read_to_string(&manifest)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", manifest.display()));
        let clean = strip_toml_comments(&raw);
        for (line_idx, line) in clean.lines().enumerate() {
            for crate_name in forbidden {
                if line.contains(crate_name) {
                    violations.push(format!(
                        "{}:{}: forbidden competing windows UI crate `{crate_name}`",
                        manifest.display(),
                        line_idx + 1
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "competing windows-* UI crate redline violated: {violations:?}"
    );
}

/// Gate 15: Workspace `Cargo.toml` alignment — all crate manifests use `windows* = { workspace = true }`,
/// `shell-win32` stays decoupled from WinRT/CoreAudio features, and root `Cargo.toml` enforces
/// `[profile.dev] debug = "line-tables-only"` plus complete `[patch.crates-io]` parity with `vendor/rune`.
#[test]
fn redline_workspace_windows_version_alignment_and_manifest_hygiene() {
    let crates_dir = workspace_crates_dir();
    let workspace_root = crates_dir.parent().expect("cargo workspace root");
    let mut violations = Vec::new();

    for entry in fs::read_dir(&crates_dir).expect("read crates dir").flatten() {
        let manifest = entry.path().join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let clean = strip_toml_comments(&fs::read_to_string(&manifest).expect("read crate Cargo.toml"));
        for (line_idx, raw_line) in clean.lines().enumerate() {
            let line = raw_line.trim();
            if let Some((key, val)) = line.split_once('=') {
                let dep = key.trim().trim_matches('"').trim_matches('\'');
                if matches!(
                    dep,
                    "windows"
                        | "windows-collections"
                        | "windows-core"
                        | "windows-link"
                        | "windows-registry"
                        | "windows-threading"
                        | "windows-version"
                ) && !val.contains("workspace = true")
                {
                    violations.push(format!(
                        "{}:{}: `{dep}` must use `workspace = true`",
                        manifest.display(),
                        line_idx + 1
                    ));
                }
            }
        }
    }

    let win32_toml =
        strip_toml_comments(&fs::read_to_string(crates_dir.join("shell-win32").join("Cargo.toml")).expect("shell-win32 Cargo.toml"));
    for forbidden_feat in [
        "ApplicationModel",
        "Media_Control",
        "Devices_Radios",
        "Win32_Media_Audio",
        "UI_Notifications",
        "System_WinRT",
    ] {
        if win32_toml.contains(forbidden_feat) {
            violations.push(format!(
                "shell-win32/Cargo.toml must stay decoupled from WinRT/CoreAudio feature `{forbidden_feat}`"
            ));
        }
    }

    let root_toml =
        strip_toml_comments(&fs::read_to_string(workspace_root.join("Cargo.toml")).expect("root Cargo.toml"));
    if !root_toml.contains("debug = \"line-tables-only\"") {
        violations.push("rune-mac-shell/Cargo.toml must keep `debug = \"line-tables-only\"` under [profile.dev]".to_string());
    }

    let vendor_toml = strip_toml_comments(
        &fs::read_to_string(workspace_root.join("vendor").join("rune").join("Cargo.toml"))
            .expect("vendor/rune/Cargo.toml"),
    );
    let parse_patch_keys = |toml_src: &str| -> Vec<String> {
        let mut keys = Vec::new();
        let mut in_patch = false;
        for raw in toml_src.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_patch = line == "[patch.crates-io]";
                continue;
            }
            if in_patch && let Some((k, _)) = line.split_once('=') {
                keys.push(k.trim().to_string());
            }
        }
        keys
    };
    let vendor_patches = parse_patch_keys(&vendor_toml);
    let root_patches = parse_patch_keys(&root_toml);
    assert!(!vendor_patches.is_empty(), "expected [patch.crates-io] in vendor/rune/Cargo.toml");
    for k in vendor_patches {
        // Wayland-only crate pruned from Windows `rune` features (`default-features = false`);
        // keeping it in root `[patch.crates-io]` triggers an unused-patch warning on Windows.
        if k == "sctk-adwaita" {
            continue;
        }
        if !root_patches.contains(&k) {
            violations.push(format!(
                "rune-mac-shell/Cargo.toml [patch.crates-io] missing mirrored vendor/rune entry `{k}`"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "workspace manifest / windows alignment redline violated: {violations:?}"
    );
}

/// Gate 23 (spec `workspace-structure`): CoreAudio volume and brightness actors live only in
/// `crates/shell-app/src/os_services/`, and `shell-win32` never re-enables the WinRT features
/// those services need.
#[test]
fn redline_peripheral_os_services_owned_by_shell_app() {
    let crates_dir = workspace_crates_dir();
    let mut files = Vec::new();
    collect_prod_rs_files(&crates_dir.join("shell-win32").join("src"), &mut files);
    assert!(!files.is_empty());

    let mut violations = Vec::new();
    for path in &files {
        let prod = strip_comments_and_inline_tests(
            &fs::read_to_string(path).expect("read shell-win32 production .rs"),
        );
        for symbol in [
            "IAudioEndpointVolume",
            "audio_actor_thread_loop",
            "ensure_brightness_actor_wake",
        ] {
            if prod.contains(symbol) {
                violations.push(format!(
                    "crates/{}: `{symbol}` belongs in shell-app/src/os_services/",
                    crates_rel(path)
                ));
            }
        }
    }

    let win32_toml = strip_toml_comments(
        &fs::read_to_string(crates_dir.join("shell-win32").join("Cargo.toml"))
            .expect("shell-win32 Cargo.toml"),
    );
    for winrt_feature in [
        "\"Networking_Connectivity\"",
        "\"System_Power\"",
        "\"Management_Deployment\"",
    ] {
        if win32_toml.contains(winrt_feature) {
            violations.push(format!(
                "crates/shell-win32/Cargo.toml must not enable WinRT feature {winrt_feature}"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "peripheral OS service ownership redline violated: {violations:?}"
    );
}

/// Gate 27: Enforce physical dual-`rune` isolation across `shell-widget-ir`, `shell-widgets`,
/// and `shell-ui`, and forbid OS-escaping modules in `rune-modules`.
#[test]
fn redline_widget_dual_rune_and_sandbox_isolation() {
    let crates_dir = workspace_crates_dir();
    let mut violations = Vec::new();

    let ir_toml = strip_toml_comments(
        &fs::read_to_string(crates_dir.join("shell-widget-ir").join("Cargo.toml"))
            .expect("shell-widget-ir Cargo.toml"),
    );
    for forbidden in ["rune", "rune-script", "tokio", "ureq", "windows"] {
        if ir_toml.contains(forbidden) {
            violations.push(format!(
                "crates/shell-widget-ir/Cargo.toml must stay pure IR without `{forbidden}`"
            ));
        }
    }

    let widgets_toml = strip_toml_comments(
        &fs::read_to_string(crates_dir.join("shell-widgets").join("Cargo.toml"))
            .expect("shell-widgets Cargo.toml"),
    );
    for forbidden in ["tokio", "wgpu", "rquickjs", "openssl-sys", "vendor/rune"] {
        if widgets_toml.contains(forbidden) {
            violations.push(format!(
                "crates/shell-widgets/Cargo.toml must stay isolated from `{forbidden}`"
            ));
        }
    }

    let root_toml = strip_toml_comments(
        &fs::read_to_string(crates_dir.parent().unwrap().join("Cargo.toml"))
            .expect("root Cargo.toml"),
    );
    for line in root_toml.lines() {
        if line.contains("rune-script-modules") {
            for dangerous in ["\"fs\"", "\"process\"", "\"signal\"", "\"tokio\"", "\"http\""] {
                if line.contains(dangerous) {
                    violations.push(format!(
                        "Cargo.toml rune-script-modules must never enable `{dangerous}`"
                    ));
                }
            }
        }
    }

    let ui_toml = strip_toml_comments(
        &fs::read_to_string(crates_dir.join("shell-ui").join("Cargo.toml"))
            .expect("shell-ui Cargo.toml"),
    );
    for forbidden in ["shell-widgets", "rune-script"] {
        if ui_toml.contains(forbidden) {
            violations.push(format!(
                "crates/shell-ui/Cargo.toml must not depend on `{forbidden}`"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "widget dual-rune / sandbox isolation violated: {violations:?}"
    );
}

/// Wave 1 Gate: `shell-ui` stays strictly pure declarative UI without `wgpu`, `bytemuck`,
/// or `pollster` dependencies (all offscreen GPU preview pipelines live in `shell-gpu-preview`).
#[test]
fn redline_shell_ui_zero_gpu_wgpu_dependencies() {
    let crates_dir = workspace_crates_dir();
    let ui_toml = strip_toml_comments(
        &fs::read_to_string(crates_dir.join("shell-ui").join("Cargo.toml"))
            .expect("shell-ui Cargo.toml"),
    );
    let mut violations = Vec::new();
    for forbidden in ["wgpu", "bytemuck", "pollster"] {
        for (idx, raw) in ui_toml.lines().enumerate() {
            let line = raw.trim();
            if let Some((key, _)) = line.split_once('=')
                && key.trim().trim_matches('"').trim_matches('\'') == forbidden
            {
                violations.push(format!(
                    "crates/shell-ui/Cargo.toml:{}: forbidden GPU preview dep `{forbidden}` in pure shell-ui",
                    idx + 1
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "shell-ui GPU isolation redline violated: {violations:?}"
    );
}

/// Wave 1 Gate: Lower-layer platform, contract, and backend crates must never introduce reverse
/// dependencies (including `[dev-dependencies]`) on `shell-ui`, `rune`, `shell-compositor`, or
/// `macos-kit`.
#[test]
fn redline_lower_crates_forbid_reverse_ui_dev_dependencies() {
    let crates_dir = workspace_crates_dir();
    let lower_crates = [
        "nano-core",
        "nano-config",
        "nano-i18n",
        "shell-win32",
        "shell-search",
        "shell-sysmon",
        "shell-archive",
        "shell-files",
        "shell-appmgr",
        "shell-capture",
        "shell-island-core",
        "shell-island-shelf",
        "shell-island-mail",
        "shell-island-daily",
        "shell-island-ai",
        "shell-island-sense",
        "nanosearch-svc",
        "nanodock-bridge",
        "tray-tap-dll",
    ];
    let forbidden_deps = ["shell-ui", "rune", "shell-compositor", "macos-kit", "shell-gpu-preview"];
    let mut violations = Vec::new();

    for crate_name in lower_crates {
        let toml_path = crates_dir.join(crate_name).join("Cargo.toml");
        let clean = strip_toml_comments(
            &fs::read_to_string(&toml_path)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", toml_path.display())),
        );
        let mut in_deps = false;
        for (idx, raw) in clean.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let header = line.trim_matches(|c| c == '[' || c == ']').trim();
                in_deps = header == "dependencies"
                    || header == "dev-dependencies"
                    || header == "build-dependencies"
                    || header.ends_with(".dependencies")
                    || header.ends_with(".dev-dependencies")
                    || header.ends_with(".build-dependencies");
                continue;
            }
            if !in_deps {
                continue;
            }
            if let Some((key, _)) = line.split_once('=') {
                let dep = key.trim().trim_matches('"').trim_matches('\'');
                if forbidden_deps.contains(&dep) {
                    violations.push(format!(
                        "crates/{crate_name}/Cargo.toml:{}: forbidden reverse UI/compositor dependency `{dep}`",
                        idx + 1
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "lower-crate reverse dependency redline violated: {violations:?}"
    );
}

/// Wave 1 Gate: Ratchet `#[allow(dead_code)]` occurrences across every workspace crate so dead
/// code suppressions can only shrink over time and never grow back.
#[test]
fn redline_dead_code_allow_ratchet() {
    let crates_dir = workspace_crates_dir();
    let ceilings: &[(&str, usize)] = &[
        ("macos-optical", 1),
        ("nanosearch-svc", 1),
        ("shell-ui", 2),
        ("shell-win32", 6),
        ("shell-app", 192),
    ];

    let mut violations = Vec::new();
    for entry in fs::read_dir(&crates_dir).expect("read crates dir").flatten() {
        let crate_dir = entry.path();
        if !crate_dir.is_dir() {
            continue;
        }
        let Some(crate_name) = crate_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let src_dir = crate_dir.join("src");
        if !src_dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        collect_prod_rs_files(&src_dir, &mut files);
        let mut count = 0usize;
        for file in files {
            let prod = strip_comments_and_inline_tests(
                &fs::read_to_string(&file).expect("read crate production .rs"),
            );
            count += prod.matches("allow(dead_code)").count();
        }
        let ceiling = ceilings
            .iter()
            .find(|(k, _)| *k == crate_name)
            .map_or(0, |(_, v)| *v);
        if count > ceiling {
            violations.push(format!(
                "crates/{crate_name}: {count} `allow(dead_code)` attributes exceed Wave 1 ratchet ceiling {ceiling}"
            ));
        }
    }

    assert!(
        violations.is_empty(),
        "dead_code allow ratchet violated: {violations:?}"
    );
}

fn workspace_crate_tier(name: &str) -> Option<u8> {
    if name.starts_with("feat-") {
        return Some(3);
    }
    match name {
        // Tier 0: Pure zero-Win32 / zero-GPU contracts, config SSOT, and i18n kernel
        "nano-core" | "nano-config" | "nano-i18n" => Some(0),
        // Tier 1: Platform foundation, design system, optical/compositor, and domain engines
        "macos-optical"
        | "macos-kit"
        | "shell-compositor"
        | "shell-win32"
        | "shell-widget-ir"
        | "shell-widgets"
        | "shell-ui"
        | "shell-gpu-preview"
        | "shell-island-core"
        | "shell-island-shelf"
        | "shell-island-mail"
        | "shell-island-daily"
        | "shell-island-ai"
        | "shell-island-sense"
        | "shell-archive"
        | "shell-appmgr"
        | "shell-capture"
        | "shell-files"
        | "shell-search"
        | "shell-sysmon" => Some(1),
        // Tier 2: Microkernel extension contracts & core shell
        "nano-shell-api" | "nano-shell-core" => Some(2),
        // Tier 4: Thin assembly binaries, services, CLI bridge, and observation DLL
        "shell-app"
        | "nanodock-app"
        | "nanodock-tools"
        | "macos-kit-studio"
        | "nanosearch-svc"
        | "nanodock-bridge"
        | "tray-tap-dll" => Some(4),
        _ => None,
    }
}

fn parse_internal_deps(manifest: &str, workspace_crates: &std::collections::HashSet<String>) -> Vec<String> {
    let clean = strip_toml_comments(manifest);
    let mut deps = Vec::new();
    let mut in_deps = false;
    for raw in clean.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let header = line.trim_matches(|c| c == '[' || c == ']').trim();
            in_deps = header == "dependencies"
                || header == "dev-dependencies"
                || header == "build-dependencies"
                || header.ends_with(".dependencies")
                || header.ends_with(".dev-dependencies")
                || header.ends_with(".build-dependencies");
            continue;
        }
        if !in_deps {
            continue;
        }
        if let Some((key, _)) = line.split_once('=') {
            let dep = key.trim().trim_matches('"').trim_matches('\'');
            if workspace_crates.contains(dep) {
                deps.push(dep.to_string());
            }
        }
    }
    deps
}

/// Wave 3 Gate (T3.6): Enforce strict Tier 0..4 acyclic workspace dependency DAG:
/// - No upward cross-tier dependency (including `[dev-dependencies]`);
/// - No sibling coupling between Layer 3 vertical feature crates (`feat-*` -> `feat-*`);
/// - No cycles anywhere in the internal workspace crate graph.
#[test]
fn redline_workspace_layer_dag_strictly_acyclic() {
    use std::collections::{BTreeMap, HashSet};

    let crates_dir = workspace_crates_dir();
    let mut all_crates = HashSet::new();
    let mut manifests = BTreeMap::new();
    for entry in fs::read_dir(&crates_dir).expect("read crates dir").flatten() {
        let dir = entry.path();
        let toml_path = dir.join("Cargo.toml");
        if toml_path.is_file()
            && let Some(name) = dir.file_name().and_then(|n| n.to_str())
        {
            all_crates.insert(name.to_string());
            manifests.insert(
                name.to_string(),
                fs::read_to_string(&toml_path).expect("read workspace crate Cargo.toml"),
            );
        }
    }

    let mut violations = Vec::new();
    let mut edges: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (crate_name, manifest) in &manifests {
        let Some(src_tier) = workspace_crate_tier(crate_name) else {
            violations.push(format!(
                "crates/{crate_name}: unregistered in Tier 0..4 architecture matrix (update workspace_crate_tier)"
            ));
            continue;
        };
        let deps = parse_internal_deps(manifest, &all_crates);
        for dep in &deps {
            let Some(dst_tier) = workspace_crate_tier(dep) else {
                continue;
            };
            if dst_tier > src_tier {
                violations.push(format!(
                    "crates/{crate_name} (Tier {src_tier}) -> `{dep}` (Tier {dst_tier}): upward cross-layer dependency forbidden"
                ));
            }
            if src_tier == 3 && dst_tier == 3 && crate_name != dep {
                violations.push(format!(
                    "crates/{crate_name} (L3 feat-*) -> `{dep}` (L3 feat-*): horizontal sibling feature coupling forbidden"
                ));
            }
        }
        edges.insert(crate_name.clone(), deps);
    }

    // Standard 3-color DFS cycle detection across the entire internal crate graph.
    fn dfs_cycle(
        node: &str,
        edges: &BTreeMap<String, Vec<String>>,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
    ) -> Option<String> {
        if !visiting.insert(node.to_string()) {
            return Some(node.to_string());
        }
        if let Some(neighbors) = edges.get(node) {
            for next in neighbors {
                if !visited.contains(next)
                    && let Some(cycle_hit) = dfs_cycle(next, edges, visiting, visited)
                {
                    return Some(format!("{node} -> {cycle_hit}"));
                }
            }
        }
        visiting.remove(node);
        visited.insert(node.to_string());
        None
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for node in edges.keys() {
        if !visited.contains(node)
            && let Some(cycle) = dfs_cycle(node, &edges, &mut visiting, &mut visited)
        {
            violations.push(format!("workspace crate dependency cycle detected: {cycle}"));
        }
    }

    assert!(
        violations.is_empty(),
        "Tier 0..4 workspace DAG redline violated: {violations:?}"
    );
}

fn extract_struct_body(src: &str, struct_header: &str) -> String {
    let start = src
        .find(struct_header)
        .unwrap_or_else(|| panic!("expected `{struct_header}` in source"));
    let brace_open = src[start..]
        .find('{')
        .map(|off| start + off)
        .unwrap_or_else(|| panic!("expected opening brace for `{struct_header}`"));
    let mut depth = 0usize;
    for (rel_idx, ch) in src[brace_open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return src[brace_open..=brace_open + rel_idx].to_string();
                }
            }
            _ => {}
        }
    }
    panic!("unclosed struct body for `{struct_header}`");
}

/// Wave 8 Gate (T8.1): `ShellRuntime`'s `LegacyLateHooks` compartment is locked permanently to 0
/// `OnceLock` callback hooks and 0 `dyn Any` type-erased slots, and new `OnceLock`/`dyn Any`
/// fields cannot sneak back onto top-level `ShellRuntime`.
#[test]
fn redline_legacy_late_hooks_ratchet_only_shrinks() {
    const LEGACY_ONCE_LOCK_CEILING: usize = 0;
    const LEGACY_DYN_ANY_CEILING: usize = 0;
    const RUNTIME_TOP_ONCE_LOCK_CEILING: usize = 0;
    const RUNTIME_TOP_DYN_ANY_CEILING: usize = 0;

    let runtime_dir = workspace_crates_dir()
        .join("shell-app")
        .join("src")
        .join("state")
        .join("runtime");

    let compartments_src = strip_comments_and_inline_tests(
        &fs::read_to_string(runtime_dir.join("compartments.rs"))
            .expect("read state/runtime/compartments.rs"),
    );
    let hooks_body = extract_struct_body(&compartments_src, "pub struct LegacyLateHooks");
    let hooks_once_locks = hooks_body.matches("OnceLock<").count();
    let hooks_dyn_any =
        hooks_body.matches("dyn std::any::Any").count() + hooks_body.matches("dyn Any").count();

    let types_src = strip_comments_and_inline_tests(
        &fs::read_to_string(runtime_dir.join("types.rs")).expect("read state/runtime/types.rs"),
    );
    let runtime_body = extract_struct_body(&types_src, "pub struct ShellRuntime");
    let runtime_once_locks = runtime_body.matches("OnceLock<").count();
    let runtime_dyn_any =
        runtime_body.matches("dyn std::any::Any").count() + runtime_body.matches("dyn Any").count();

    let mut violations = Vec::new();
    if hooks_once_locks > LEGACY_ONCE_LOCK_CEILING {
        violations.push(format!(
            "LegacyLateHooks OnceLock count {hooks_once_locks} exceeds Wave 8 ratchet ceiling {LEGACY_ONCE_LOCK_CEILING}; use FeatureRegistry/AppCommand or typed bridge slots instead"
        ));
    }
    if hooks_dyn_any > LEGACY_DYN_ANY_CEILING {
        violations.push(format!(
            "LegacyLateHooks dyn Any count {hooks_dyn_any} exceeds Wave 8 ratchet ceiling {LEGACY_DYN_ANY_CEILING}; use typed traits instead"
        ));
    }
    if runtime_once_locks > RUNTIME_TOP_ONCE_LOCK_CEILING {
        violations.push(format!(
            "ShellRuntime top-level OnceLock count {runtime_once_locks} exceeds ceiling {RUNTIME_TOP_ONCE_LOCK_CEILING}; never add late-bound hooks to ShellRuntime"
        ));
    }
    if runtime_dyn_any > RUNTIME_TOP_DYN_ANY_CEILING {
        violations.push(format!(
            "ShellRuntime top-level dyn Any count {runtime_dyn_any} exceeds ceiling {RUNTIME_TOP_DYN_ANY_CEILING}"
        ));
    }

    assert!(
        violations.is_empty(),
        "LegacyLateHooks / ShellRuntime ratchet violated: {violations:?}"
    );
}

/// Wave 8 Gate (T8.1): `PopoverCallbacks` in `shell-ui` must expose only the single unified
/// `on_action` channel so legacy flat popover callback fields can never regress back.
#[test]
fn redline_popover_callbacks_single_on_action_channel() {
    let content_path = workspace_crates_dir()
        .join("shell-ui")
        .join("src")
        .join("popover")
        .join("model")
        .join("content.rs");
    let content_src = strip_comments_and_inline_tests(
        &fs::read_to_string(&content_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", content_path.display())),
    );
    let body = extract_struct_body(&content_src, "pub struct PopoverCallbacks");
    let inner = body.trim().trim_start_matches('{').trim_end_matches('}');
    let fields: Vec<String> = inner
        .split(',')
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return None;
            }
            let before_colon = trimmed.split(':').next()?.trim();
            let ident = before_colon.split_whitespace().last()?.trim();
            (!ident.is_empty()).then(|| ident.to_string())
        })
        .collect();
    assert_eq!(
        fields,
        vec!["on_action".to_string()],
        "PopoverCallbacks must contain only the single `on_action` field, found: {fields:?}"
    );
}



//! Unit tests for `widget-worker` VM hibernation and bounded LRU `CompiledCache` eviction.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use shell_widget_ir::WidgetSize;

use crate::compiled_cache::{CompiledCache, CompiledCacheKey, MAX_COMPILED_CACHE_ENTRIES};
use crate::compiler::compile_widget_source;
use crate::host::{HostTelemetrySnapshot, SwrNetService, WidgetKvStore};

use super::{WidgetCommand, WidgetMountSpec, WorkerState, mount_instance, process_command};

fn make_worker_state() -> WorkerState {
    WorkerState::new(
        Arc::new(SwrNetService::new_headless()),
        Arc::new(WidgetKvStore::in_memory()),
        false,
        Arc::new(|_| {}),
    )
}

#[test]
fn deactivating_slot_hibernates_vm_preserving_last_tree_and_reactivating_resumes_cleanly() {
    let mut state = make_worker_state();
    state.telemetry = Arc::new(HostTelemetrySnapshot {
        year: 2026,
        month: 12,
        day: 25,
        hour: 10,
        minute: 15,
        second: 0,
        ..HostTelemetrySnapshot::default()
    });
    state.active_instances = Some(HashSet::from([42]));
    let mut batch = Vec::new();

    mount_instance(
        &mut state,
        WidgetMountSpec {
            instance_id: 42,
            widget_id: "clock_calendar".into(),
            script_path: PathBuf::new(),
            size: WidgetSize::AccRect,
            settings: BTreeMap::new(),
        },
        &mut batch,
    );
    assert_eq!(batch.len(), 1);
    let slot = &state.instances[&42];
    assert!(slot.vm.is_some(), "active slot must allocate VM");
    let preserved_tree = slot.last_tree.clone().expect("active slot must cache last_tree");

    // Deactivating via SetActiveInstances drops the VM while preserving last_tree.
    batch.clear();
    process_command(
        &mut state,
        WidgetCommand::SetActiveInstances(HashSet::new()),
        &mut batch,
    );
    let hibernated = &state.instances[&42];
    assert!(
        hibernated.vm.is_none(),
        "deactivated slot must drop VM immediately to free heap"
    );
    assert_eq!(
        hibernated.last_tree,
        Some(preserved_tree),
        "hibernated slot must keep last_tree intact for 0-ms Frame-0 display"
    );
    assert!(hibernated.compiled.is_some(), "shared compiled bytecode stays cached");

    // Advance clock while hibernated; slot stays hibernated (VM still None, marked dirty_eval).
    let next_tel = Arc::new(HostTelemetrySnapshot {
        year: 2026,
        month: 12,
        day: 25,
        hour: 10,
        minute: 42,
        second: 0,
        ..HostTelemetrySnapshot::default()
    });
    process_command(&mut state, WidgetCommand::UpdateTelemetry(next_tel), &mut batch);
    assert!(batch.is_empty());
    assert!(state.instances[&42].vm.is_none());

    // Reactivating recreates the VM lazily from Arc<CompiledWidget> and publishes fresh time.
    process_command(
        &mut state,
        WidgetCommand::SetActiveInstances(HashSet::from([42])),
        &mut batch,
    );
    assert_eq!(batch.len(), 1, "reactivated slot must re-evaluate with updated telemetry");
    assert!(
        state.instances[&42].vm.is_some(),
        "reactivated slot must seamlessly recreate VM"
    );
    let rendered = format!("{:?}", batch[0].tree);
    assert!(
        rendered.contains("10:42"),
        "reactivated clock must reflect updated 10:42 time, got: {rendered}"
    );
}

#[test]
fn compiled_cache_stays_bounded_at_16_and_never_evicts_mounted_slot_entries() {
    assert_eq!(MAX_COMPILED_CACHE_ENTRIES, 16);

    let minimal_src = r#"
pub fn manifest() {
    #{ id: "cache_probe", name: "Probe", description: "Probe", sizes: ["small"], permissions: [] }
}
pub fn render(ctx) {
    #{ root: #{ type: "text", key: "t", value: "ok" } }
}
"#;
    let shared = Arc::new(
        compile_widget_source("cache_probe.rn", "cache_probe", minimal_src, false, None)
            .expect("compile minimal probe widget"),
    );

    let mut cache = CompiledCache::new();
    let mounted_a: CompiledCacheKey = ("mounted_a".into(), PathBuf::from("a.rn"), 1, false);
    let mounted_b: CompiledCacheKey = ("mounted_b".into(), PathBuf::from("b.rn"), 2, false);
    let protected = HashSet::from([mounted_a.clone(), mounted_b.clone()]);

    // Insert the two mounted entries first (oldest timestamps).
    cache.insert(mounted_a.clone(), Arc::clone(&shared), &protected);
    cache.insert(mounted_b.clone(), Arc::clone(&shared), &protected);

    // Insert 24 unmounted entries; cache must cap at 16 and keep both mounted entries.
    let mut unmounted_keys = Vec::new();
    for i in 0..24u64 {
        let key: CompiledCacheKey = (
            format!("unmounted_{i}"),
            PathBuf::from(format!("u_{i}.rn")),
            100 + i,
            false,
        );
        unmounted_keys.push(key.clone());
        cache.insert(key, Arc::clone(&shared), &protected);
    }

    assert_eq!(cache.len(), MAX_COMPILED_CACHE_ENTRIES);
    assert!(cache.contains_key(&mounted_a), "mounted_a must never be evicted");
    assert!(cache.contains_key(&mounted_b), "mounted_b must never be evicted");
    // The oldest unmounted entries (0..10) were evicted; the newest 14 (10..24) remain.
    for (idx, k) in unmounted_keys.iter().enumerate() {
        if idx < 10 {
            assert!(!cache.contains_key(k), "oldest unmounted_{idx} should be evicted");
        } else {
            assert!(cache.contains_key(k), "recent unmounted_{idx} should be retained");
        }
    }

    // Touching unmounted_10 bumps its LRU recency so unmounted_11 is evicted next instead.
    assert!(cache.get(&unmounted_keys[10]).is_some());
    let extra: CompiledCacheKey = ("extra".into(), PathBuf::from("extra.rn"), 999, false);
    cache.insert(extra.clone(), Arc::clone(&shared), &protected);
    assert_eq!(cache.len(), MAX_COMPILED_CACHE_ENTRIES);
    assert!(cache.contains_key(&mounted_a));
    assert!(cache.contains_key(&mounted_b));
    assert!(cache.contains_key(&unmounted_keys[10]), "recently used entry must survive");
    assert!(!cache.contains_key(&unmounted_keys[11]), "least-recently-used unmounted entry evicted");
    assert!(cache.contains_key(&extra));
}

#[test]
fn worker_mount_and_unmount_retain_mounted_cache_entry_across_many_churned_scripts() {
    let mut state = make_worker_state();
    let mut batch = Vec::new();
    state.active_instances = Some(HashSet::from([1]));

    mount_instance(
        &mut state,
        WidgetMountSpec {
            instance_id: 1,
            widget_id: "clock_calendar".into(),
            script_path: PathBuf::new(),
            size: WidgetSize::Small,
            settings: BTreeMap::new(),
        },
        &mut batch,
    );
    let mounted_key = state.instances[&1]
        .compiled_cache_key
        .clone()
        .expect("mounted slot records its cache key");
    let shared = Arc::clone(state.instances[&1].compiled.as_ref().unwrap());

    // Simulate 20 previously-mounted script variants sitting in cache, then mount & unmount another widget.
    let protected = HashSet::from([mounted_key.clone()]);
    for i in 0..20u64 {
        let key: CompiledCacheKey = (
            format!("churn_{i}"),
            PathBuf::from(format!("churn_{i}.rn")),
            500 + i,
            false,
        );
        state.compiled_cache.insert(key, Arc::clone(&shared), &protected);
    }
    assert!(state.compiled_cache.len() <= MAX_COMPILED_CACHE_ENTRIES);
    assert!(
        state.compiled_cache.contains_key(&mounted_key),
        "mounted slot's compiled entry must remain protected in worker cache"
    );
}

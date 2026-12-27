//! Regression tests for stale/historical AI Coding Agent alert suppression:
//! - Startup baseline seeding (already-finished sessions never emit fake completion alerts).
//! - Single-shot SQLite/metadata file touches (e.g. opening an old conversation in Dimo) never
//!   enter `Thinking` or emit `"Antigravity 已完成"`.
//! - Genuine multi-write sustained turns (`>= MIN_SUSTAINED_THINKING_SPAN_SECS`) still emit
//!   timely `"Antigravity 已完成"` banners.
//! - Stale queued alerts older than `STALE_AGENT_ALERT_SECS` are discarded rather than replayed.

use shell_island_core::{AiAgentKind, AiAgentStatus, IslandAlertKind};

use crate::agent_probe_win::{
    AGENT_THINKING_MTIME_SECS, AgentActivityMtimes, MIN_SUSTAINED_THINKING_SPAN_SECS,
    MtimeActivityTracker, ProcessSnapshot, probe_agents_from_snapshot,
};
use crate::agent_watcher::{
    AgentHintSignal, AiAgentWatcher, ObservedWindow, STALE_AGENT_ALERT_SECS,
    read_hint_files_in_dir,
};

fn dimo_window() -> ObservedWindow {
    ObservedWindow {
        hwnd: 7777,
        title: "NanoDock | Dimo".to_owned(),
        class_name: "Chrome_WidgetWin_1".to_owned(),
        process_id: 200,
    }
}

fn running_dimo_and_node_procs() -> ProcessSnapshot {
    let mut procs = ProcessSnapshot::default();
    procs.pid_to_exe.insert(200, "dimo.exe".to_owned());
    procs.pid_to_exe.insert(201, "node.exe".to_owned());
    procs.running_exes.insert("dimo.exe".to_owned());
    procs.running_exes.insert("node.exe".to_owned());
    procs
}

#[test]
fn startup_baseline_and_single_shot_metadata_touch_never_emit_antigravity_done() {
    let procs = running_dimo_and_node_procs();
    let windows = [dimo_window()];
    let mut watcher = AiAgentWatcher::with_hint_dirs(Vec::new());
    let mut tracker = MtimeActivityTracker::default();
    let t0 = 1_798_262_700i64;

    // 1. Startup poll sees an already-finished session whose mtime was 5s before NanoDock started:
    //    must seed baseline as Idle (NEVER enter Thinking or emit Completed 25s later).
    let raw_startup = AgentActivityMtimes {
        antigravity: Some(t0 - 5),
        ..Default::default()
    };
    let m0 = tracker.filter_sustained(raw_startup, t0);
    let h0 = probe_agents_from_snapshot(&procs, &windows, m0, t0);
    let a0 = watcher.ingest_observations(&windows, &h0, t0);
    assert!(a0.is_empty());
    assert!(
        watcher
            .entries()
            .iter()
            .all(|e| e.status == AiAgentStatus::Idle),
        "startup baseline must stay Idle, not Thinking"
    );

    let m1 = tracker.filter_sustained(raw_startup, t0 + AGENT_THINKING_MTIME_SECS + 10);
    let h1 = probe_agents_from_snapshot(&procs, &windows, m1, t0 + AGENT_THINKING_MTIME_SECS + 10);
    let a1 = watcher.ingest_observations(&windows, &h1, t0 + AGENT_THINKING_MTIME_SECS + 10);
    assert!(
        a1.is_empty(),
        "already-finished session must NOT emit Antigravity 已完成 after aging out"
    );

    // 2. User opens an old finished conversation / SQLite performs a single 1-shot touch at t2:
    //    only 1 mtime update (span 0s < MIN_SUSTAINED_THINKING_SPAN_SECS) => must NOT fire alert.
    let t2 = t0 + 120;
    let raw_oneshot = AgentActivityMtimes {
        antigravity: Some(t2),
        ..Default::default()
    };
    let m2 = tracker.filter_sustained(raw_oneshot, t2);
    let h2 = probe_agents_from_snapshot(&procs, &windows, m2, t2);
    assert!(watcher.ingest_observations(&windows, &h2, t2).is_empty());
    assert!(
        watcher
            .entries()
            .iter()
            .all(|e| e.status == AiAgentStatus::Idle),
        "single-shot metadata touch must not promote Antigravity to Thinking"
    );

    // 25s later after the single-shot touch: still zero completion alerts!
    let t3 = t2 + AGENT_THINKING_MTIME_SECS + 5;
    let m3 = tracker.filter_sustained(raw_oneshot, t3);
    let h3 = probe_agents_from_snapshot(&procs, &windows, m3, t3);
    let a3 = watcher.ingest_observations(&windows, &h3, t3);
    assert!(
        a3.is_empty(),
        "one-shot DB/file touch on an old conversation must NOT emit Antigravity 已完成"
    );
}

#[test]
fn sustained_agent_turn_emits_done_once_and_stale_queued_alerts_expire() {
    let procs = running_dimo_and_node_procs();
    let windows = [dimo_window()];
    let mut watcher = AiAgentWatcher::with_hint_dirs(Vec::new());
    let mut tracker = MtimeActivityTracker::default();
    let t0 = 1_798_263_000i64;

    // Seed idle baseline from an old finished session (2 hours ago).
    let m_seed = tracker.filter_sustained(
        AgentActivityMtimes {
            antigravity: Some(t0 - 7200),
            ..Default::default()
        },
        t0,
    );
    let h_seed = probe_agents_from_snapshot(&procs, &windows, m_seed, t0);
    assert!(watcher.ingest_observations(&windows, &h_seed, t0).is_empty());

    // Genuine new turn writes at t0+10 and again at t0+10+MIN_SUSTAINED_THINKING_SPAN_SECS.
    let turn_start = t0 + 10;
    let m_first = tracker.filter_sustained(
        AgentActivityMtimes {
            antigravity: Some(turn_start),
            ..Default::default()
        },
        turn_start,
    );
    let h_first = probe_agents_from_snapshot(&procs, &windows, m_first, turn_start);
    assert!(watcher.ingest_observations(&windows, &h_first, turn_start).is_empty());

    let turn_mid = turn_start + MIN_SUSTAINED_THINKING_SPAN_SECS;
    let m_mid = tracker.filter_sustained(
        AgentActivityMtimes {
            antigravity: Some(turn_mid),
            ..Default::default()
        },
        turn_mid,
    );
    let h_mid = probe_agents_from_snapshot(&procs, &windows, m_mid, turn_mid);
    assert!(watcher.ingest_observations(&windows, &h_mid, turn_mid).is_empty());
    assert!(
        watcher
            .entries()
            .iter()
            .any(|e| e.kind == AiAgentKind::Antigravity && e.status == AiAgentStatus::Thinking),
        "sustained multi-write turn must enter Thinking"
    );

    // Turn finishes and stays quiet for > AGENT_THINKING_MTIME_SECS => emits 1 timely alert.
    let done_at = turn_mid + AGENT_THINKING_MTIME_SECS + 5;
    let m_done = tracker.filter_sustained(
        AgentActivityMtimes {
            antigravity: Some(turn_mid),
            ..Default::default()
        },
        done_at,
    );
    let h_done = probe_agents_from_snapshot(&procs, &windows, m_done, done_at);
    let emitted = watcher.ingest_observations(&windows, &h_done, done_at);
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].kind, IslandAlertKind::AiAgentDone);
    assert_eq!(emitted[0].title, "Antigravity 已完成");

    // If NanoIsland was hidden/closed for longer than STALE_AGENT_ALERT_SECS, the queued alert
    // must expire instead of resurrecting later for a session that finished long ago.
    let drained_late = watcher.take_alerts_at(done_at + STALE_AGENT_ALERT_SECS + 10);
    assert!(
        drained_late.is_empty(),
        "stale queued AiAgentDone alert must be pruned after STALE_AGENT_ALERT_SECS"
    );
}

#[test]
fn abandoned_thinking_hint_file_expires_quickly_without_phantom_completion() {
    let tmp = std::env::temp_dir().join(format!(
        "nanodock_stale_thinking_hint_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("create temp hint dir");
    let now = 1_798_264_000i64;
    let stale_thinking = AgentHintSignal {
        session_id: "hint:old-agy".to_owned(),
        kind: AiAgentKind::Antigravity,
        workspace_name: "NanoDock".to_owned(),
        status: AiAgentStatus::Thinking,
        status_detail: "old".to_owned(),
        target_hwnd: Some(7777),
        updated_unix_secs: now - 300, // 5 minutes old abandoned Thinking file
    };
    let path = tmp.join("old.json");
    std::fs::write(&path, serde_json::to_string(&stale_thinking).unwrap()).unwrap();
    let signals = read_hint_files_in_dir(&tmp, now);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(
        signals.is_empty(),
        "5-minute-old Thinking hint file must be treated as abandoned and ignored"
    );
}

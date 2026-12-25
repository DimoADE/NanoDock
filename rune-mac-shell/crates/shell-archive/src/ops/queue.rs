//! Cancellation token, condvar pause flag, 50ms-throttled progress reporter, and task queue.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::model::{ArchiveError, ArchiveResult, TaskKind, TaskSnapshot, TaskState};

const DEFAULT_THROTTLE_MS: u64 = 50;
const PAUSE_POLL_TIMEOUT_MS: u64 = 100;
/// Maximum number of completed/cancelled/failed task records retained for snapshot queries.
/// Older terminal records are evicted so `records` never grows without bound.
const MAX_COMPLETED_RECORDS: usize = 128;

/// Cooperative cancellation handle shared between UI and background archive workers.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    #[must_use]
    pub fn new() -> Self { Self::default() }
    pub fn cancel(&self) { self.cancelled.store(true, Ordering::SeqCst); }
    #[must_use]
    pub fn is_cancelled(&self) -> bool { self.cancelled.load(Ordering::SeqCst) }
}

/// Condvar-backed pause barrier (zero busy-spinning).
#[derive(Debug, Clone, Default)]
pub struct PauseFlag {
    inner: Arc<(Mutex<bool>, Condvar)>,
}

impl PauseFlag {
    #[must_use]
    pub fn new() -> Self { Self::default() }
    pub fn pause(&self) { if let Ok(mut p) = self.inner.0.lock() { *p = true; } }
    pub fn resume(&self) { if let Ok(mut p) = self.inner.0.lock() { *p = false; self.inner.1.notify_all(); } }
    pub fn wake_all(&self) { self.inner.1.notify_all(); }
    #[must_use]
    pub fn is_paused(&self) -> bool { self.inner.0.lock().map(|g| *g).unwrap_or(false) }

    /// Blocks while paused without spinning; returns `Err(ArchiveError::Cancelled)` if cancelled.
    pub fn wait_or_cancel(&self, cancel: &CancelToken) -> ArchiveResult<()> {
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let Ok(mut paused) = self.inner.0.lock() else {
            return Ok(());
        };
        while *paused {
            if cancel.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            let (guard, _) = self
                .inner
                .1
                .wait_timeout(paused, Duration::from_millis(PAUSE_POLL_TIMEOUT_MS))
                .unwrap_or_else(|p| p.into_inner());
            paused = guard;
        }
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        Ok(())
    }
}

/// Throttled (`50ms`) progress emitter computing smooth throughput and ETA snapshots.
pub struct ProgressReporter {
    snapshot: TaskSnapshot,
    started_at: Instant,
    last_emit: Instant,
    throttle: Duration,
    callback: Box<dyn FnMut(&TaskSnapshot) + Send>,
}

impl ProgressReporter {
    pub fn new<F>(
        task_id: u64,
        kind: TaskKind,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        callback: F,
    ) -> Self
    where
        F: FnMut(&TaskSnapshot) + Send + 'static,
    {
        let now = Instant::now();
        Self {
            snapshot: empty_snapshot(task_id, kind, title.into(), subtitle.into(), TaskState::Running),
            started_at: now,
            last_emit: now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
            throttle: Duration::from_millis(DEFAULT_THROTTLE_MS),
            callback: Box::new(callback),
        }
    }

    #[must_use]
    pub fn noop(kind: TaskKind) -> Self {
        Self::new(0, kind, String::new(), String::new(), |_| {})
    }

    pub fn set_totals(&mut self, total_items: usize, total_bytes: u64) {
        self.snapshot.total_items = total_items;
        self.snapshot.total_bytes = total_bytes;
        self.maybe_emit(true);
    }

    pub fn set_current_entry(&mut self, entry: impl Into<String>) {
        self.snapshot.current_entry = entry.into();
        self.maybe_emit(false);
    }

    pub fn add_bytes(&mut self, delta: u64) {
        self.snapshot.completed_bytes = self.snapshot.completed_bytes.saturating_add(delta);
        self.maybe_emit(false);
    }

    pub fn advance_item(&mut self, entry: impl Into<String>) {
        self.snapshot.completed_items = self.snapshot.completed_items.saturating_add(1);
        self.snapshot.current_entry = entry.into();
        self.maybe_emit(false);
    }

    pub fn set_state(&mut self, state: TaskState) { self.snapshot.state = state; self.maybe_emit(true); }
    pub fn finish_ok(&mut self, output_path: Option<PathBuf>) { self.snapshot.state = TaskState::Completed; self.snapshot.output_path = output_path; self.snapshot.eta_secs = Some(0); self.maybe_emit(true); }
    pub fn finish_cancelled(&mut self) { self.snapshot.state = TaskState::Cancelled; self.snapshot.eta_secs = None; self.maybe_emit(true); }
    pub fn finish_err(&mut self, msg: impl Into<String>) { self.snapshot.state = TaskState::Failed; self.snapshot.error_message = Some(msg.into()); self.snapshot.eta_secs = None; self.maybe_emit(true); }
    #[must_use]
    pub fn snapshot(&self) -> &TaskSnapshot { &self.snapshot }

    pub fn maybe_emit(&mut self, force: bool) {
        let now = Instant::now();
        if !force && now.duration_since(self.last_emit) < self.throttle {
            return;
        }
        self.last_emit = now;
        let elapsed_secs = now.duration_since(self.started_at).as_secs_f64();
        if elapsed_secs > 0.02 {
            let speed = (self.snapshot.completed_bytes as f64 / elapsed_secs) as u64;
            self.snapshot.speed_bytes_per_sec = speed;
            self.snapshot.eta_secs = if speed > 0 && self.snapshot.total_bytes > self.snapshot.completed_bytes {
                Some((self.snapshot.total_bytes - self.snapshot.completed_bytes) / speed)
            } else if self.snapshot.state == TaskState::Completed {
                Some(0)
            } else {
                None
            };
        }
        (self.callback)(&self.snapshot);
    }
}

type TaskClosure = Box<
    dyn FnOnce(CancelToken, PauseFlag, &mut ProgressReporter) -> ArchiveResult<Option<PathBuf>>
        + Send
        + 'static,
>;
type SnapshotObserver = Arc<dyn Fn(TaskSnapshot) + Send + Sync>;

struct QueuedJob {
    task_id: u64,
    kind: TaskKind,
    title: String,
    subtitle: String,
    cancel: CancelToken,
    pause: PauseFlag,
    run: TaskClosure,
}

struct TaskRecord {
    snapshot: TaskSnapshot,
    cancel: CancelToken,
    pause: PauseFlag,
}

struct QueueState {
    pending: VecDeque<QueuedJob>,
    records: HashMap<u64, TaskRecord>,
    observer: Option<SnapshotObserver>,
    shutdown: bool,
}

struct QueueInner {
    state: Mutex<QueueState>,
    work_cv: Condvar,
    done_cv: Condvar,
    next_id: AtomicU64,
}

/// Bounded background archive task queue (serial `1` by default, configurable `1..=3`).
pub struct ArchiveTaskQueue {
    inner: Arc<QueueInner>,
    workers: Vec<JoinHandle<()>>,
    max_parallel: usize,
}

impl ArchiveTaskQueue {
    /// Creates a new task queue with `max_parallel` clamped to `1..=3`.
    #[must_use]
    pub fn new(max_parallel: usize) -> Self {
        let clamped = max_parallel.clamp(1, 3);
        let inner = Arc::new(QueueInner {
            state: Mutex::new(QueueState { pending: VecDeque::new(), records: HashMap::new(), observer: None, shutdown: false }),
            work_cv: Condvar::new(), done_cv: Condvar::new(), next_id: AtomicU64::new(1),
        });
        let mut workers = Vec::with_capacity(clamped);
        for idx in 0..clamped {
            let shared = Arc::clone(&inner);
            match thread::Builder::new()
                .name(format!("nanoarchive-worker-{idx}"))
                .spawn(move || worker_loop(shared))
            {
                Ok(handle) => workers.push(handle),
                Err(err) => {
                    eprintln!("[shell-archive::queue] spawn archive worker {idx} failed: {err}");
                }
            }
        }
        Self { inner, workers, max_parallel: clamped }
    }

    #[must_use]
    pub const fn max_parallel(&self) -> usize {
        self.max_parallel
    }

    pub fn set_on_update(&self, observer: SnapshotObserver) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.observer = Some(observer);
        }
    }

    pub fn submit<F>(
        &self,
        kind: TaskKind,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        job: F,
    ) -> u64
    where
        F: FnOnce(CancelToken, PauseFlag, &mut ProgressReporter) -> ArchiveResult<Option<PathBuf>>
            + Send
            + 'static,
    {
        let task_id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (title_str, subtitle_str) = (title.into(), subtitle.into());
        let (cancel, pause) = (CancelToken::new(), PauseFlag::new());
        let snap = empty_snapshot(task_id, kind, title_str.clone(), subtitle_str.clone(), TaskState::Queued);

        let obs = {
            let mut st = self
                .inner
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.records.insert(task_id, TaskRecord { snapshot: snap.clone(), cancel: cancel.clone(), pause: pause.clone() });
            st.pending.push_back(QueuedJob { task_id, kind, title: title_str, subtitle: subtitle_str, cancel, pause, run: Box::new(job) });
            self.inner.work_cv.notify_one();
            st.observer.clone()
        };
        if let Some(cb) = obs {
            cb(snap);
        }
        task_id
    }

    pub fn pause_task(&self, task_id: u64) -> bool {
        self.mutate_task_state(task_id, |rec| {
            if matches!(rec.snapshot.state, TaskState::Running | TaskState::Queued) {
                rec.pause.pause();
                rec.snapshot.state = TaskState::Paused;
                true
            } else {
                false
            }
        })
    }

    pub fn resume_task(&self, task_id: u64) -> bool {
        self.mutate_task_state(task_id, |rec| {
            if rec.snapshot.state == TaskState::Paused {
                rec.pause.resume();
                rec.snapshot.state = TaskState::Running;
                true
            } else {
                false
            }
        })
    }

    pub fn cancel_task(&self, task_id: u64) -> bool {
        let changed = self.mutate_task_state(task_id, |rec| {
            if matches!(rec.snapshot.state, TaskState::Queued | TaskState::Running | TaskState::Paused) {
                rec.cancel.cancel();
                rec.pause.wake_all();
                if rec.snapshot.state == TaskState::Queued { rec.snapshot.state = TaskState::Cancelled; }
                true
            } else {
                false
            }
        });
        if changed { self.inner.done_cv.notify_all(); }
        changed
    }

    #[must_use]
    pub fn snapshot(&self, task_id: u64) -> Option<TaskSnapshot> {
        self.inner.state.lock().ok()?.records.get(&task_id).map(|r| r.snapshot.clone())
    }

    #[must_use]
    pub fn all_snapshots(&self) -> Vec<TaskSnapshot> {
        let Ok(st) = self.inner.state.lock() else { return Vec::new() };
        let mut out: Vec<TaskSnapshot> = st.records.values().map(|r| r.snapshot.clone()).collect();
        out.sort_by_key(|s| s.task_id);
        out
    }

    #[must_use]
    pub fn wait_task(&self, task_id: u64) -> Option<TaskSnapshot> {
        let mut st = self.inner.state.lock().ok()?;
        loop {
            let rec = st.records.get(&task_id)?;
            if matches!(rec.snapshot.state, TaskState::Completed | TaskState::Cancelled | TaskState::Failed) {
                return Some(rec.snapshot.clone());
            }
            st = self.inner.done_cv.wait(st).ok()?;
        }
    }

    fn mutate_task_state(&self, task_id: u64, f: impl FnOnce(&mut TaskRecord) -> bool) -> bool {
        let notify = {
            let mut st = self
                .inner
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(rec) = st.records.get_mut(&task_id) else {
                return false;
            };
            if !f(rec) {
                return false;
            }
            let snap = rec.snapshot.clone();
            st.observer.clone().map(|cb| (cb, snap))
        };
        if let Some((cb, snap)) = notify {
            cb(snap);
        }
        true
    }
}

impl Default for ArchiveTaskQueue {
    fn default() -> Self {
        Self::new(1)
    }
}

impl Drop for ArchiveTaskQueue {
    fn drop(&mut self) {
        if let Ok(mut st) = self.inner.state.lock() {
            st.shutdown = true;
            for rec in st.records.values() {
                rec.cancel.cancel();
                rec.pause.wake_all();
            }
            self.inner.work_cv.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

fn empty_snapshot(task_id: u64, kind: TaskKind, title: String, subtitle: String, state: TaskState) -> TaskSnapshot {
    TaskSnapshot {
        task_id, kind, title, subtitle, state, current_entry: String::new(),
        completed_bytes: 0, total_bytes: 0, completed_items: 0, total_items: 0,
        speed_bytes_per_sec: 0, eta_secs: None, output_path: None, error_message: None,
    }
}

fn evict_old_terminal_records(st: &mut QueueState) {
    let is_terminal = |rec: &TaskRecord| {
        matches!(
            rec.snapshot.state,
            TaskState::Completed | TaskState::Cancelled | TaskState::Failed
        )
    };
    let terminal_count = st.records.values().filter(|rec| is_terminal(rec)).count();
    if terminal_count <= MAX_COMPLETED_RECORDS {
        return;
    }
    let mut terminal_ids: Vec<u64> = st
        .records
        .iter()
        .filter(|(_, rec)| is_terminal(rec))
        .map(|(&id, _)| id)
        .collect();
    terminal_ids.sort_unstable();
    let to_remove = terminal_count - MAX_COMPLETED_RECORDS;
    for id in terminal_ids.into_iter().take(to_remove) {
        st.records.remove(&id);
    }
}

fn worker_loop(inner: Arc<QueueInner>) {
    loop {
        let job = {
            let mut st = inner.state.lock().unwrap_or_else(|p| p.into_inner());
            while st.pending.is_empty() && !st.shutdown {
                st = inner.work_cv.wait(st).unwrap_or_else(|p| p.into_inner());
            }
            if st.shutdown && st.pending.is_empty() {
                return;
            }
            st.pending.pop_front()
        };
        if let Some(job) = job {
            execute_job(&inner, job);
        }
    }
}

fn execute_job(inner: &Arc<QueueInner>, job: QueuedJob) {
    let task_id = job.task_id;
    let shared_cb = Arc::clone(inner);
    let mut reporter = ProgressReporter::new(task_id, job.kind, job.title, job.subtitle, move |s| {
        let obs = {
            let mut st = shared_cb.state.lock().unwrap_or_else(|p| p.into_inner());
            let mut patched = s.clone();
            if let Some(rec) = st.records.get_mut(&task_id) {
                if rec.pause.is_paused() && patched.state == TaskState::Running {
                    patched.state = TaskState::Paused;
                }
                rec.snapshot = patched.clone();
            }
            st.observer.clone().map(|cb| (cb, patched))
        };
        if let Some((cb, snap)) = obs {
            cb(snap);
        }
    });

    if job.pause.wait_or_cancel(&job.cancel).is_err() {
        reporter.finish_cancelled();
        if let Ok(mut st) = inner.state.lock() {
            evict_old_terminal_records(&mut st);
        }
        inner.done_cv.notify_all();
        return;
    }
    reporter.set_state(TaskState::Running);
    match (job.run)(job.cancel.clone(), job.pause.clone(), &mut reporter) {
        Ok(out) => reporter.finish_ok(out),
        Err(ArchiveError::Cancelled) => reporter.finish_cancelled(),
        Err(err) => reporter.finish_err(err.to_string()),
    }
    if let Ok(mut st) = inner.state.lock() {
        evict_old_terminal_records(&mut st);
    }
    inner.done_cv.notify_all();
}

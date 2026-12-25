//! Pure-safe external CLI Live Activity board (`CliActivityBoard`) enforcing per-source quota,
//! global cap, finish linger, and stale expiration before mirroring into [`LiveActivityBus`].

use std::time::{Duration, Instant};

use shell_island_core::{
    CliActivityPhase, CliActivityUpdate, LiveActivityEntry, LiveActivityKind,
    sanitize_bridge_text, sanitize_bridge_token,
};

use super::live_activity::LiveActivityBus;

const CLI_ACTIVITY_PREFIX: &str = "cli:";
const CLI_MAX_PER_SOURCE: usize = 3;
const CLI_MAX_TOTAL: usize = 8;
const CLI_DONE_LINGER: Duration = Duration::from_secs(6);
const CLI_FAILED_LINGER: Duration = Duration::from_secs(20);
const CLI_STALE_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
struct CliActivitySlot {
    id: String,
    source: String,
    title: String,
    detail: String,
    progress: f32,
    phase: CliActivityPhase,
    kind: LiveActivityKind,
    keep: bool,
    heard_at: Instant,
    gone_at: Option<Instant>,
}

/// Manages external CLI script live activities (per-source quota, global cap, finish linger,
/// and stale expiration) and mirrors them into [`LiveActivityBus`].
#[derive(Default)]
pub(crate) struct CliActivityBoard {
    slots: Vec<CliActivitySlot>,
}

impl CliActivityBoard {
    pub(crate) fn apply(
        &mut self,
        update: CliActivityUpdate,
        now: Instant,
        bus: &LiveActivityBus,
    ) -> Result<(), String> {
        let Some(id) = sanitize_bridge_token(&update.id, 48) else {
            return Err("invalid activity id".to_owned());
        };
        let task_id = format!("{CLI_ACTIVITY_PREFIX}{id}");
        if update.end {
            self.slots.retain(|s| s.id != id);
            let _ = bus.finish_activity(&task_id);
            return Ok(());
        }

        let source = update
            .source
            .as_deref()
            .and_then(|s| sanitize_bridge_token(s, 32))
            .unwrap_or_else(|| "script".to_owned());

        let pos = match self.slots.iter().position(|s| s.id == id) {
            Some(idx) => idx,
            None => {
                while self.slots.iter().filter(|s| s.source == source).count() >= CLI_MAX_PER_SOURCE
                {
                    if let Some(evicted_id) = self.evict(|s| s.source == source) {
                        let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{evicted_id}"));
                    } else {
                        break;
                    }
                }
                while self.slots.len() >= CLI_MAX_TOTAL {
                    if let Some(evicted_id) = self.evict(|_| true) {
                        let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{evicted_id}"));
                    } else {
                        break;
                    }
                }
                self.slots.push(CliActivitySlot {
                    id: id.clone(),
                    source: source.clone(),
                    title: id.clone(),
                    detail: String::new(),
                    progress: 0.0,
                    phase: CliActivityPhase::Running,
                    kind: LiveActivityKind::Script,
                    keep: false,
                    heard_at: now,
                    gone_at: None,
                });
                self.slots.len() - 1
            }
        };

        let slot = &mut self.slots[pos];
        if slot.phase != CliActivityPhase::Running && update.phase == CliActivityPhase::Running {
            slot.gone_at = None;
            slot.progress = 0.0;
        }
        if let Some(title) = update.title.as_deref() {
            let clean = sanitize_bridge_text(title, 64);
            if !clean.is_empty() {
                slot.title = clean;
            }
        }
        if let Some(detail) = update.detail.as_deref() {
            slot.detail = sanitize_bridge_text(detail, 96);
        }
        if let Some(progress) = update.progress
            && progress.is_finite()
        {
            slot.progress = progress.clamp(0.0, 1.0);
        }
        if let Some(kind) = update.kind {
            slot.kind = kind;
        }
        slot.keep = update.keep;
        slot.heard_at = now;
        slot.phase = update.phase;
        if update.phase != CliActivityPhase::Running {
            if update.phase == CliActivityPhase::Done && update.progress.is_none() {
                slot.progress = 1.0;
            }
            let linger = update
                .linger_ms
                .map(|ms| Duration::from_millis(ms.min(60_000)))
                .unwrap_or(if update.phase == CliActivityPhase::Done {
                    CLI_DONE_LINGER
                } else {
                    CLI_FAILED_LINGER
                });
            slot.gone_at = Some(now + linger);
        }

        let detail = match slot.phase {
            CliActivityPhase::Running => slot.detail.clone(),
            CliActivityPhase::Done => {
                if slot.detail.is_empty() {
                    "已完成".to_owned()
                } else {
                    format!("已完成 · {}", slot.detail)
                }
            }
            CliActivityPhase::Failed => {
                if slot.detail.is_empty() {
                    "执行失败".to_owned()
                } else {
                    format!("失败 · {}", slot.detail)
                }
            }
        };
        bus.upsert_activity(LiveActivityEntry {
            task_id,
            kind: slot.kind,
            title: slot.title.clone(),
            detail,
            progress_01: slot.progress,
            cancellable: true,
        });
        Ok(())
    }

    pub(crate) fn expire_due(&mut self, now: Instant, bus: &LiveActivityBus) {
        let mut expired = Vec::new();
        self.slots.retain(|slot| {
            let gone = slot.gone_at.is_some_and(|at| at <= now)
                || (slot.phase == CliActivityPhase::Running
                    && !slot.keep
                    && now.saturating_duration_since(slot.heard_at) >= CLI_STALE_TIMEOUT);
            if gone {
                expired.push(slot.id.clone());
            }
            !gone
        });
        for id in expired {
            let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{id}"));
        }
    }

    pub(crate) fn remove_by_task_id(&mut self, task_id: &str) {
        if let Some(id) = task_id.strip_prefix(CLI_ACTIVITY_PREFIX) {
            self.slots.retain(|s| s.id != id);
        }
    }

    pub(crate) fn clear(&mut self, bus: &LiveActivityBus) {
        for slot in self.slots.drain(..) {
            let _ = bus.finish_activity(&format!("{CLI_ACTIVITY_PREFIX}{}", slot.id));
        }
    }

    fn evict(&mut self, pred: impl Fn(&CliActivitySlot) -> bool) -> Option<String> {
        let idx = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| pred(s))
            .min_by_key(|(_, s)| (s.phase == CliActivityPhase::Running, s.heard_at))
            .map(|(i, _)| i)?;
        Some(self.slots.remove(idx).id)
    }
}

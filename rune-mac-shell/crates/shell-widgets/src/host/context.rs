use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rune_script::runtime::{Object, Vec as RuneVec};
use rune_script::ToValue;
use shell_widget_ir::WidgetManifest;

use crate::host::actions::HostAction;
use crate::host::log::HostLogBuffer;
use crate::host::net::SwrNetService;
use crate::host::storage::WidgetKvStore;
use crate::host::telemetry::HostTelemetrySnapshot;

/// Shared slot bound cleanly around each bounded VM invocation so compiled units never hold
/// stale snapshots across ticks.
pub type HostExecSlot = Arc<Mutex<Option<HostExecContext>>>;

thread_local! {
    static TLS_EXEC_CTX: RefCell<Option<HostExecContext>> = const { RefCell::new(None) };
    static TLS_FALLBACK_LOG: RefCell<Option<HostLogBuffer>> = const { RefCell::new(None) };
    static TLS_STDOUT_CAPTURE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// RAII guard binding a [`HostExecContext`] to the current thread for the duration of a VM call.
pub(crate) struct HostExecGuard {
    prev: Option<HostExecContext>,
}

impl Drop for HostExecGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        let _ = TLS_EXEC_CTX.try_with(|cell| {
            *cell.borrow_mut() = prev;
        });
    }
}

/// Installs `ctx` into the current thread-local slot and restores the previous context on drop.
pub(crate) fn enter_exec_ctx(ctx: HostExecContext) -> HostExecGuard {
    let prev = TLS_EXEC_CTX.with(|cell| cell.borrow_mut().replace(ctx));
    HostExecGuard { prev }
}

/// RAII guard binding a fallback [`HostLogBuffer`] during `manifest()` evaluation.
pub(crate) struct FallbackLogGuard {
    prev: Option<HostLogBuffer>,
}

impl Drop for FallbackLogGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        let _ = TLS_FALLBACK_LOG.try_with(|cell| {
            *cell.borrow_mut() = prev;
        });
    }
}

pub(crate) fn enter_fallback_log(log_buf: Option<HostLogBuffer>) -> FallbackLogGuard {
    let prev = TLS_FALLBACK_LOG.with(|cell| std::mem::replace(&mut *cell.borrow_mut(), log_buf));
    FallbackLogGuard { prev }
}

pub(crate) fn current_fallback_log() -> Option<HostLogBuffer> {
    TLS_FALLBACK_LOG.with(|cell| cell.borrow().clone())
}

/// RAII guard capturing `::std::io::{print,println,dbg}` output on the current thread in Dev Mode.
pub(crate) struct StdoutCaptureGuard {
    prev: Option<String>,
}

impl StdoutCaptureGuard {
    pub(crate) fn enter() -> Self {
        let prev = TLS_STDOUT_CAPTURE
            .with(|cell| cell.borrow_mut().replace(String::new()));
        Self { prev }
    }

    pub(crate) fn finish(mut self) -> String {
        let prev = self.prev.take();
        TLS_STDOUT_CAPTURE
            .with(|cell| std::mem::replace(&mut *cell.borrow_mut(), prev))
            .unwrap_or_default()
    }
}

impl Drop for StdoutCaptureGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        let _ = TLS_STDOUT_CAPTURE.try_with(|cell| {
            *cell.borrow_mut() = prev;
        });
    }
}

/// Appends captured stdout text when a Dev Mode [`StdoutCaptureGuard`] is active on this thread.
#[inline]
pub(crate) fn append_captured_stdout(text: &str, newline: bool) {
    let _ = TLS_STDOUT_CAPTURE.try_with(|cell| {
        if let Some(buf) = cell.borrow_mut().as_mut() {
            const MAX_CAPTURE_BYTES: usize = 16 * 1024;
            if buf.len() < MAX_CAPTURE_BYTES {
                let rem = MAX_CAPTURE_BYTES - buf.len();
                if text.len() <= rem {
                    buf.push_str(text);
                } else {
                    let mut end = rem;
                    while end > 0 && !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    buf.push_str(&text[..end]);
                }
                if newline && buf.len() < MAX_CAPTURE_BYTES {
                    buf.push('\n');
                }
            }
        }
    });
}

/// Helper cloning the currently active [`HostExecContext`] inside native module callbacks.
/// Prefers the lock-free thread-local slot and falls back to `slot` for legacy callers.
pub fn current_exec_ctx(slot: &HostExecSlot) -> Option<HostExecContext> {
    if let Some(ctx) = TLS_EXEC_CTX.with(|cell| cell.borrow().clone()) {
        return Some(ctx);
    }
    slot.lock().ok().and_then(|g| g.clone())
}

/// Panic-free helper inserting a `ToValue`-convertible field into a Rune [`Object`].
pub(crate) fn obj_insert<T: ToValue>(obj: &mut Object, key: &str, val: T) {
    if let Ok(k) = rune_script::alloc::String::try_from(key)
        && let Ok(v) = val.to_value()
    {
        let _ = obj.insert(k, v);
    }
}

/// Panic-free helper pushing a `ToValue`-convertible item onto a Rune [`RuneVec`].
pub(crate) fn vec_push<T: ToValue>(vec: &mut RuneVec, val: T) {
    if let Ok(v) = val.to_value() {
        let _ = vec.push(v);
    }
}

/// Immutable snapshot wrapper + scoped capability state injected per script execution.
#[derive(Clone)]
pub struct HostExecContext {
    pub instance_id: u64,
    pub generation: u64,
    pub dev_mode: bool,
    pub manifest: Arc<WidgetManifest>,
    /// Isolated KV storage key derived from `(source_dir, manifest.id)`.
    pub kv_namespace: String,
    pub telemetry: Arc<HostTelemetrySnapshot>,
    pub settings: Arc<BTreeMap<String, String>>,
    pub actions_out: Arc<Mutex<Vec<HostAction>>>,
    pub logs: HostLogBuffer,
    pub kv_store: Arc<WidgetKvStore>,
    pub net_service: Arc<SwrNetService>,
}

impl HostExecContext {
    /// Checks permission or records a permission denial diagnostic + returns an error message.
    pub fn require_permission(&self, perm: &str) -> Result<(), String> {
        if self.manifest.permissions.iter().any(|p| p == perm) {
            return Ok(());
        }
        let msg = format!(
            "permission denied: widget `{}` did not declare `{perm}` in manifest()",
            self.manifest.id
        );
        self.logs.push_error("host.perm", msg.clone());
        Err(msg)
    }

    /// Queues a bounded host action dispatched asynchronously outside VM execution.
    pub fn queue_action(&self, action: HostAction) {
        if let Ok(mut queue) = self.actions_out.lock()
            && queue.len() < 16
        {
            queue.push(action);
        }
    }
}

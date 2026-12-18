use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationCondition,
    TreeScope_Element, UIA_AutomationIdPropertyId, UIA_ClassNamePropertyId, UIA_NamePropertyId,
};

use crate::ComGuard;

use super::super::types::monotonic_ms_now;

static TRAY_UIA_LIFECYCLE_LOCK: Mutex<()> = Mutex::new(());
static LAST_TRAY_UIA_UNAVAILABLE_WARN_MS: AtomicU64 = AtomicU64::new(0);

/// Per-thread cached UIAutomation client, `TrueCondition`, and owning COM apartment guard.
///
/// Field drop order inside [`Drop`] is load-bearing: `cond` and `uia` MUST drop strictly before
/// `_com` (`CoUninitialize`) so STA/MTA COM proxies are never released on a torn-down apartment,
/// and creation/teardown are serialized via [`TRAY_UIA_LIFECYCLE_LOCK`] so concurrent process-MTA
/// `CoUninitialize` transitions on sibling threads cannot race `CUIAutomation` initialization.
struct CachedTrayUia {
    uia: Option<IUIAutomation>,
    cond: Option<IUIAutomationCondition>,
    hints_cache_req: Option<IUIAutomationCacheRequest>,
    _com: Option<ComGuard>,
}

fn build_hints_cache_request(uia: &IUIAutomation) -> windows::core::Result<IUIAutomationCacheRequest> {
    unsafe {
        let req = uia.CreateCacheRequest()?;
        req.AddProperty(UIA_ClassNamePropertyId)?;
        req.AddProperty(UIA_AutomationIdPropertyId)?;
        req.AddProperty(UIA_NamePropertyId)?;
        req.SetTreeScope(TreeScope_Element)?;
        Ok(req)
    }
}

impl CachedTrayUia {
    fn new() -> Option<Self> {
        let _serial = TRAY_UIA_LIFECYCLE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let com = ComGuard::init_sta_or_retain();
        for _attempt in 0..2 {
            let Ok(uia) = (unsafe {
                CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            }) else {
                continue;
            };
            if let Ok(cond) = unsafe { uia.CreateTrueCondition() }
                && let Ok(hints_cache_req) = build_hints_cache_request(&uia)
            {
                return Some(Self {
                    uia: Some(uia),
                    cond: Some(cond),
                    hints_cache_req: Some(hints_cache_req),
                    _com: Some(com),
                });
            }
            drop(uia);
        }
        None
    }
}

impl Drop for CachedTrayUia {
    fn drop(&mut self) {
        if crate::is_process_shutting_down() {
            std::mem::forget(self.hints_cache_req.take());
            std::mem::forget(self.cond.take());
            std::mem::forget(self.uia.take());
            std::mem::forget(self._com.take());
            return;
        }
        let _serial = TRAY_UIA_LIFECYCLE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _ = self.hints_cache_req.take();
        let _ = self.cond.take();
        let _ = self.uia.take();
        let _ = self._com.take();
    }
}

thread_local! {
    static THREAD_TRAY_UIA: std::cell::RefCell<Option<std::rc::Rc<CachedTrayUia>>> =
        const { std::cell::RefCell::new(None) };
}

fn get_or_init_thread_tray_uia() -> Option<std::rc::Rc<CachedTrayUia>> {
    let cached = THREAD_TRAY_UIA
        .try_with(|cell| {
            let mut guard = cell.borrow_mut();
            if guard.is_none() {
                *guard = CachedTrayUia::new().map(std::rc::Rc::new);
            }
            guard.clone()
        })
        .ok()
        .flatten();
    if cached.is_none() {
        // Never silent: a shell process that cannot create IUIAutomation would otherwise make
        // every Explorer-delivered click fail with no trace at all.
        let now_ms = monotonic_ms_now();
        let last = LAST_TRAY_UIA_UNAVAILABLE_WARN_MS.load(Ordering::Acquire);
        if last == 0 || now_ms.saturating_sub(last) > 5_000 {
            let _ = LAST_TRAY_UIA_UNAVAILABLE_WARN_MS.compare_exchange(
                last,
                now_ms,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            crate::logger::log_warn(format!(
                "tray UIA unavailable on thread {:?}: CoInitialize / CoCreateInstance(CUIAutomation) failed",
                thread::current().name()
            ));
        }
    }
    cached
}

pub(in crate::tray) fn with_thread_tray_uia<R>(
    f: impl FnOnce(&IUIAutomation, &IUIAutomationCondition) -> R,
) -> Option<R> {
    let cached = get_or_init_thread_tray_uia()?;
    let uia = cached.uia.as_ref()?;
    let cond = cached.cond.as_ref()?;
    Some(f(uia, cond))
}

pub(in crate::tray) fn with_thread_tray_uia_hints<R>(
    f: impl FnOnce(&IUIAutomation, &IUIAutomationCondition, &IUIAutomationCacheRequest) -> R,
) -> Option<R> {
    let cached = get_or_init_thread_tray_uia()?;
    let uia = cached.uia.as_ref()?;
    let cond = cached.cond.as_ref()?;
    let cache_req = cached.hints_cache_req.as_ref()?;
    Some(f(uia, cond, cache_req))
}

/// Explicitly drops the calling thread's cached `IUIAutomation` + `TrueCondition` + owning
/// `ComGuard` before an enclosing `OleUninitialize()` / `CoUninitialize()` or short-lived worker
/// thread exit.
pub fn release_thread_tray_uia() {
    let _ = THREAD_TRAY_UIA.try_with(|cell| {
        let _ = cell.borrow_mut().take();
    });
}

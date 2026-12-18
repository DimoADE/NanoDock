//! The retained UIA objects stay on the reader's MTA thread.
use super::{MenuEntry, Owner};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationCondition,
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    TreeScope_Children, TreeScope_Element, UIA_AutomationIdPropertyId, UIA_CONTROLTYPE_ID,
    UIA_ControlTypePropertyId, UIA_DataGridControlTypeId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_ExpandCollapsePatternId, UIA_ImageControlTypeId,
    UIA_InvokePatternId, UIA_IsEnabledPropertyId, UIA_MenuBarControlTypeId,
    UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_ScrollBarControlTypeId,
    UIA_TextControlTypeId,
};

const MAX_MENU_BAR_BFS_DEPTH: usize = 8;
const MAX_MENU_BAR_BFS_VISITED: usize = 320;
const MAX_CHILDREN_PER_LEVEL: i32 = 64;

struct CachedMenuUia {
    client: Option<IUIAutomation2>,
    true_cond: Option<IUIAutomationCondition>,
    menu_items_cond: Option<IUIAutomationCondition>,
    item_cache_req: Option<IUIAutomationCacheRequest>,
}

impl CachedMenuUia {
    fn new() -> windows_core::Result<Self> {
        // SAFETY: the caller initializes COM on this thread; UIA timeouts are local to this client.
        unsafe {
            let client: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            client.SetConnectionTimeout(120)?;
            client.SetTransactionTimeout(120)?;
            let true_cond = client.CreateTrueCondition()?;
            let menu_items_cond = client.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_MenuItemControlTypeId.0),
            )?;
            let item_cache_req = client.CreateCacheRequest()?;
            item_cache_req.AddProperty(UIA_NamePropertyId)?;
            item_cache_req.AddProperty(UIA_IsEnabledPropertyId)?;
            item_cache_req.AddProperty(UIA_ControlTypePropertyId)?;
            item_cache_req.AddProperty(UIA_AutomationIdPropertyId)?;
            item_cache_req.SetTreeScope(TreeScope_Element)?;
            Ok(Self {
                client: Some(client),
                true_cond: Some(true_cond),
                menu_items_cond: Some(menu_items_cond),
                item_cache_req: Some(item_cache_req),
            })
        }
    }
}

impl Drop for CachedMenuUia {
    fn drop(&mut self) {
        if crate::is_process_shutting_down() {
            std::mem::forget(self.item_cache_req.take());
            std::mem::forget(self.menu_items_cond.take());
            std::mem::forget(self.true_cond.take());
            std::mem::forget(self.client.take());
            return;
        }
        let _ = self.item_cache_req.take();
        let _ = self.menu_items_cond.take();
        let _ = self.true_cond.take();
        let _ = self.client.take();
    }
}

thread_local! {
    static THREAD_MENU_UIA: RefCell<Option<Rc<CachedMenuUia>>> = const { RefCell::new(None) };
}

fn get_or_init_menu_uia() -> windows_core::Result<Rc<CachedMenuUia>> {
    if let Ok(Some(existing)) = THREAD_MENU_UIA.try_with(|cell| cell.borrow().clone()) {
        return Ok(existing);
    }
    let created = Rc::new(CachedMenuUia::new()?);
    let _ = THREAD_MENU_UIA.try_with(|cell| {
        *cell.borrow_mut() = Some(Rc::clone(&created));
    });
    Ok(created)
}

#[inline]
fn should_skip_bfs_subtree(control_type: UIA_CONTROLTYPE_ID) -> bool {
    control_type == UIA_DocumentControlTypeId
        || control_type == UIA_EditControlTypeId
        || control_type == UIA_TextControlTypeId
        || control_type == UIA_ImageControlTypeId
        || control_type == UIA_ScrollBarControlTypeId
        || control_type == UIA_DataGridControlTypeId
}

#[derive(Default)]
pub(super) struct Targets(Vec<(IUIAutomationElement, String)>);

impl Targets {
    pub(super) fn invoke(&self, owner: Owner, index: usize) -> bool {
        let Some((element, label)) = self.0.get(index) else {
            return false;
        };
        // SAFETY: these apartment-bound COM references never leave the MTA reader.
        unsafe {
            if element.CurrentProcessId().ok() != Some(owner.pid as i32)
                || !element
                    .CurrentIsEnabled()
                    .is_ok_and(|enabled| enabled.as_bool())
                || !element
                    .CurrentName()
                    .is_ok_and(|name| name.to_string().trim() == label)
                || Owner::foreground(owner.hwnd) != Some(owner)
            {
                return false;
            }
            if let Ok(invoke) =
                element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            {
                return invoke.Invoke().is_ok();
            }
            element
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .and_then(|pattern| pattern.Expand())
                .is_ok()
        }
    }
}

fn is_system_menu_bar(automation_id: &str, name: &str) -> bool {
    let auto = automation_id.trim();
    if auto.eq_ignore_ascii_case("SystemMenuBar") {
        return true;
    }
    let trimmed = name.trim();
    trimmed.eq_ignore_ascii_case("System")
        || trimmed == "系统"
        || trimmed == "系統"
        || trimmed.eq_ignore_ascii_case("System Menu Bar")
}

fn find_menu_bar_shallow_bfs(
    root: &IUIAutomationElement,
    true_cond: &IUIAutomationCondition,
    cache_req: &IUIAutomationCacheRequest,
    deadline: Instant,
) -> Option<IUIAutomationElement> {
    let mut queue = VecDeque::with_capacity(32);
    queue.push_back((root.clone(), 0usize));
    let mut visited = 0usize;

    while let Some((node, depth)) = queue.pop_front() {
        if Instant::now() >= deadline || visited >= MAX_MENU_BAR_BFS_VISITED {
            break;
        }
        // SAFETY: enumeration uses the live node and condition/cache request from the same UIA client.
        let Ok(children) = (unsafe { node.FindAllBuildCache(TreeScope_Children, true_cond, cache_req) })
        else {
            continue;
        };
        let count = unsafe { children.Length() }
            .unwrap_or_default()
            .min(MAX_CHILDREN_PER_LEVEL);
        for idx in 0..count {
            if Instant::now() >= deadline || visited >= MAX_MENU_BAR_BFS_VISITED {
                return None;
            }
            visited += 1;
            let Ok(child) = (unsafe { children.GetElement(idx) }) else {
                continue;
            };
            let Ok(ctrl_type) = (unsafe { child.CachedControlType() }) else {
                continue;
            };
            if ctrl_type == UIA_MenuBarControlTypeId {
                let auto_id = unsafe { child.CachedAutomationId() }
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let name = unsafe { child.CachedName() }
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if !is_system_menu_bar(&auto_id, &name) {
                    return Some(child);
                }
                continue;
            }
            if depth + 1 < MAX_MENU_BAR_BFS_DEPTH && !should_skip_bfs_subtree(ctrl_type) {
                queue.push_back((child, depth + 1));
            }
        }
    }
    None
}

pub(super) fn read(owner: Owner) -> windows_core::Result<(Vec<MenuEntry>, Targets)> {
    let deadline = Instant::now() + Duration::from_millis(450);
    let mut targets = Targets::default();
    let cached = get_or_init_menu_uia()?;
    let (Some(client), Some(true_cond), Some(menu_items), Some(cache_req)) = (
        cached.client.as_ref(),
        cached.true_cond.as_ref(),
        cached.menu_items_cond.as_ref(),
        cached.item_cache_req.as_ref(),
    ) else {
        return Ok((Vec::new(), targets));
    };
    // SAFETY: the caller initializes COM on this thread; UIA objects stay thread-local.
    let root = unsafe { client.ElementFromHandle(HWND(owner.hwnd as _)) }?;
    let Some(bar) = find_menu_bar_shallow_bfs(&root, true_cond, cache_req, deadline) else {
        return Ok((Vec::new(), targets));
    };
    let entries = targets.children(&bar, menu_items, cache_req, deadline, 0);
    Ok((entries, targets))
}

impl Targets {
    fn children(
        &mut self,
        parent: &IUIAutomationElement,
        condition: &IUIAutomationCondition,
        cache_req: &IUIAutomationCacheRequest,
        deadline: Instant,
        depth: usize,
    ) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        if depth >= 4 || Instant::now() >= deadline {
            return entries;
        }
        // SAFETY: enumeration uses the live parent and a condition/cache request from the same UIA client.
        unsafe {
            let Ok(children) = parent.FindAllBuildCache(TreeScope_Children, condition, cache_req)
            else {
                return entries;
            };
            for index in 0..children
                .Length()
                .unwrap_or_default()
                .min(MAX_CHILDREN_PER_LEVEL)
            {
                if self.0.len() >= 256 || Instant::now() >= deadline {
                    break;
                }
                let Ok(item) = children.GetElement(index) else {
                    continue;
                };
                let Ok(name) = item.CachedName() else {
                    continue;
                };
                let label = name.to_string().trim().to_owned();
                if label.is_empty() {
                    continue;
                }
                let enabled = item.CachedIsEnabled().is_ok_and(|value| value.as_bool());
                let nested = self.children(&item, condition, cache_req, deadline, depth + 1);
                let action = (enabled && nested.is_empty()).then(|| {
                    self.0.push((item, label.clone()));
                    self.0.len() - 1
                });
                entries.push(MenuEntry {
                    label,
                    enabled,
                    action,
                    children: nested,
                    ..Default::default()
                });
            }
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Accessibility::{UIA_PaneControlTypeId, UIA_WindowControlTypeId};

    #[test]
    fn bfs_skips_document_and_edit_content_containers_but_traverses_chrome() {
        assert!(should_skip_bfs_subtree(UIA_DocumentControlTypeId));
        assert!(should_skip_bfs_subtree(UIA_EditControlTypeId));
        assert!(!should_skip_bfs_subtree(UIA_PaneControlTypeId));
        assert!(!should_skip_bfs_subtree(UIA_WindowControlTypeId));
        assert!(!should_skip_bfs_subtree(UIA_MenuBarControlTypeId));
    }

    #[test]
    fn skips_standard_system_menu_bars_and_keeps_app_bars() {
        assert!(is_system_menu_bar("SystemMenuBar", ""));
        assert!(is_system_menu_bar("MenuBar", "System"));
        assert!(is_system_menu_bar("MenuBar", "系统"));
        assert!(is_system_menu_bar("MenuBar", "系統"));
        assert!(!is_system_menu_bar("MenuBar", "Application"));
        assert!(!is_system_menu_bar("", "菜单栏"));
    }
}

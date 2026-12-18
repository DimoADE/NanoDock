use super::automation;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMenu, GetMenuItemCount, GetMenuItemInfoW, GetWindowThreadProcessId,
    HMENU, IsWindow, MENUITEMINFOW, MFS_CHECKED, MFS_GRAYED, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID,
    MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT,
    SendMessageTimeoutW, WM_COMMAND, WM_NULL,
};
use windows_core::PWSTR;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuEntry {
    pub label: String,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub checked: bool,
    pub separator: bool,
    pub children: Vec<Self>,
    pub action: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub(super) hwnd: isize,
    pub(super) pid: u32,
}

impl Owner {
    pub(super) fn foreground(hwnd: isize) -> Option<Self> {
        let mut pid = 0;
        let handle = HWND(hwnd as _);
        // SAFETY: USER32 checks the HWND; no cross-process pointer is dereferenced.
        unsafe {
            if hwnd == 0
                || GetForegroundWindow() != handle
                || GetWindowThreadProcessId(handle, Some(&mut pid)) == 0
                || pid == std::process::id()
                || pid == 0
            {
                return None;
            }
        }
        Some(Self { hwnd, pid })
    }

    fn send(self, message: u32, arg: usize) -> bool {
        if Self::foreground(self.hwnd) != Some(self) {
            return false;
        }
        // SAFETY: only WM_NULL and a validated numeric WM_COMMAND are sent.
        unsafe {
            SendMessageTimeoutW(
                HWND(self.hwnd as _),
                message,
                WPARAM(arg),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                60,
                None,
            )
            .0 != 0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Command {
    path: Vec<u32>,
    id: u32,
    label: String,
}

#[derive(Default)]
struct NativeSnapshot {
    items: Vec<MenuEntry>,
    actions: Vec<Command>,
}

fn split_caption(raw: &str) -> (String, Option<String>) {
    let (label, shortcut) = raw
        .split_once('\t')
        .map_or((raw, None), |(l, s)| (l, Some(s.trim().to_owned())));
    let mut caption = String::new();
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            caption.push(ch);
        } else if chars.peek() == Some(&'&') {
            chars.next();
            caption.push('&');
        }
    }
    (caption.trim().to_owned(), shortcut)
}

fn read_item(menu: HMENU, index: u32) -> Option<(MENUITEMINFOW, String)> {
    let mut buf = [0u16; 512];
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_SUBMENU | MIIM_STRING,
        dwTypeData: PWSTR(buf.as_mut_ptr()),
        cch: buf.len() as u32,
        ..Default::default()
    };
    // SAFETY: the writable UTF-16 buffer lives through the call, and is never returned.
    unsafe { GetMenuItemInfoW(menu, index, true, &mut info) }.ok()?;
    info.dwTypeData = PWSTR::null();
    let label = String::from_utf16_lossy(&buf[..(info.cch as usize).min(buf.len())]);
    Some((info, label))
}

fn native_items(
    menu: HMENU,
    path: &mut Vec<u32>,
    actions: &mut Vec<Command>,
    budget: &mut usize,
) -> Vec<MenuEntry> {
    if menu.is_invalid() || path.len() >= 6 {
        return Vec::new();
    }
    // SAFETY: USER32 checks the borrowed menu handle including if its owner closed.
    let count = unsafe { GetMenuItemCount(Some(menu)) }.clamp(0, 128) as u32;
    let mut entries = Vec::new();
    for index in 0..count {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let Some((info, raw)) = read_item(menu, index) else {
            continue;
        };
        if info.fType.contains(MFT_SEPARATOR) {
            if !path.is_empty() {
                entries.push(MenuEntry {
                    separator: true,
                    ..Default::default()
                });
            }
            continue;
        }
        let (label, shortcut) = split_caption(&raw);
        if label.is_empty() {
            continue;
        }
        path.push(index);
        let children = native_items(info.hSubMenu, path, actions, budget);
        let mut enabled = info.fState.0 & MFS_GRAYED.0 == 0;
        let action = if enabled && info.hSubMenu.is_invalid() && info.wID <= u16::MAX as u32 {
            actions.push(Command {
                path: path.clone(),
                id: info.wID,
                label: label.clone(),
            });
            Some(actions.len() - 1)
        } else {
            enabled &= !children.is_empty();
            None
        };
        path.pop();
        entries.push(MenuEntry {
            label,
            shortcut,
            enabled,
            checked: info.fState.contains(MFS_CHECKED),
            children,
            action,
            separator: false,
        });
    }
    entries
}

fn still_enabled(mut menu: HMENU, command: &Command) -> bool {
    for (depth, &index) in command.path.iter().enumerate() {
        let Some((info, raw)) = read_item(menu, index) else {
            return false;
        };
        if info.fState.0 & MFS_GRAYED.0 != 0 || info.fType.contains(MFT_SEPARATOR) {
            return false;
        }
        if depth + 1 == command.path.len() {
            return info.hSubMenu.is_invalid()
                && info.wID == command.id
                && split_caption(&raw).0 == command.label;
        }
        menu = info.hSubMenu;
    }
    false
}

enum Actions {
    Native(Vec<Command>),
    Automation(automation::Targets),
}

const POSITIVE_CACHE_TTL: Duration = Duration::from_secs(2);
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(30);
const MAX_CACHED_MENUS: usize = 16;

struct CachedMenu {
    owner: Owner,
    created: Instant,
    items: Vec<MenuEntry>,
    actions: Actions,
}

impl CachedMenu {
    fn is_fresh(&self, now: Instant) -> bool {
        let ttl = if self.items.is_empty() {
            NEGATIVE_CACHE_TTL
        } else {
            POSITIVE_CACHE_TTL
        };
        if now.saturating_duration_since(self.created) >= ttl {
            return false;
        }
        // Invalidate promptly if the cached window was destroyed.
        unsafe { IsWindow(Some(HWND(self.owner.hwnd as _))) }.as_bool()
    }
}

#[derive(Default)]
pub struct MenuReader {
    cache: VecDeque<CachedMenu>,
}

impl MenuReader {
    /// Positive and negative results share a small bounded cache, never across PID changes.
    pub fn read(&mut self, hwnd: isize) -> Vec<MenuEntry> {
        let Some(owner) = Owner::foreground(hwnd) else {
            return Vec::new();
        };
        let now = Instant::now();
        self.cache.retain(|menu| menu.is_fresh(now));
        if let Some(hit) = self.cache.iter().find(|menu| menu.owner == owner) {
            return hit.items.clone();
        }
        if !owner.send(WM_NULL, 0) {
            return Vec::new();
        }
        // SAFETY: the owner was just validated; the menu is borrowed, never modified.
        let menu = unsafe { GetMenu(HWND(hwnd as _)) };
        let mut native = NativeSnapshot::default();
        native.items = native_items(menu, &mut Vec::new(), &mut native.actions, &mut 512);
        let (items, actions) = if native.items.is_empty() {
            let (items, targets) = automation::read(owner).unwrap_or_default();
            (items, Actions::Automation(targets))
        } else {
            (native.items, Actions::Native(native.actions))
        };
        if Owner::foreground(hwnd) != Some(owner) {
            return Vec::new();
        }
        self.cache.retain(|m| m.owner.hwnd != owner.hwnd);
        self.cache.truncate(MAX_CACHED_MENUS.saturating_sub(1));
        self.cache.push_front(CachedMenu {
            owner,
            created: Instant::now(),
            items: items.clone(),
            actions,
        });
        items
    }

    /// The action index comes from the displayed snapshot, never from a native command ID.
    pub fn invoke(&mut self, hwnd: isize, index: usize) -> bool {
        let Some(owner) = Owner::foreground(hwnd) else {
            return false;
        };
        let Some(position) = self.cache.iter().position(|menu| menu.owner == owner) else {
            return false;
        };
        let Some(cached) = self.cache.remove(position) else {
            return false;
        };
        match cached.actions {
            Actions::Native(actions) => {
                let Some(command) = actions.get(index) else {
                    return false;
                };
                // SAFETY: re-read the live menu and verify the entire path before dispatch.
                let menu = unsafe { GetMenu(HWND(hwnd as _)) };
                still_enabled(menu, command) && owner.send(WM_COMMAND, command.id as usize)
            }
            Actions::Automation(targets) => targets.invoke(owner, index),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_preserve_escaped_ampersands_and_shortcuts() {
        assert_eq!(
            split_caption("&Save && E&xit\tAlt+F4"),
            ("Save & Exit".into(), Some("Alt+F4".into()))
        );
        assert_eq!(split_caption("文件(&F)"), ("文件(F)".into(), None));
    }

    #[test]
    fn invalid_owner_cannot_supply_or_execute_commands() {
        let mut reader = MenuReader::default();
        assert!(reader.read(0).is_empty());
        assert!(!reader.invoke(0, 0));
    }
}

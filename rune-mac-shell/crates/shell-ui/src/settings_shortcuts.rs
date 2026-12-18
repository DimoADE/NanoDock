//! Shortcut key-recorder rows, occupancy badges, and radial quick-menu ordering rows for Settings.

use macos_kit::MacTheme;
use macos_kit::containers::MacFormRow;
use macos_kit::controls::{BadgeStyle, CheckState, KeycapStyle, MacBadge, MacCheckbox, MacKeycap, MacSwitch};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::sizes::ControlSize;
use rune::{El, Key, KeyEvent, PhysicalKeyCode, TextStyle, Tx, dom_code, icon, row, text};

use crate::UiLocale;

use super::{Change, Label, SettingsState};

/// Live conflict / occupancy status shown next to each global shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutStatus {
    Available,
    OccupiedBySystem,
    ConflictWithApp(String),
    Disabled,
    Invalid,
}

/// View payload for a single configurable global shortcut row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutControlData {
    pub action_index: usize,
    pub enabled: bool,
    pub chord: String,
    pub keycaps: Vec<String>,
    pub status: ShortcutStatus,
    pub allows_middle_hold: bool,
}

/// View payload for a single checkable radial quick-menu item row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadialOptionData {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    /// `Some(0..4)` when checked (0=Top, 1=Right, 2=Bottom, 3=Left).
    pub slot_order: Option<usize>,
    /// Whether this row can currently be toggled on (`true` if already checked or `< 4` checked).
    pub can_check: bool,
    /// `true` for user-uploaded `.lnk` / `.exe` entries.
    pub removable: bool,
}

pub fn middle_hold_token_text(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "鼠标滚轮按住",
        UiLocale::ZhTw | UiLocale::ZhHk => "滑鼠滾輪按住",
        UiLocale::EnUs => "Middle Hold",
    }
}

pub fn sector_direction_badge(locale: UiLocale, order: usize) -> String {
    let dir = match (locale, order) {
        (UiLocale::EnUs, 0) => "Top",
        (UiLocale::EnUs, 1) => "Right",
        (UiLocale::EnUs, 2) => "Bottom",
        (UiLocale::EnUs, _) => "Left",
        (_, 0) => "上",
        (_, 1) => "右",
        (_, 2) => "下",
        (_, _) => "左",
    };
    format!("{} · {dir}", order + 1)
}

fn status_badge_spec(locale: UiLocale, status: &ShortcutStatus) -> (String, BadgeStyle) {
    match status {
        ShortcutStatus::Available => (
            match locale {
                UiLocale::ZhCn => "可用",
                UiLocale::ZhTw | UiLocale::ZhHk => "可用",
                UiLocale::EnUs => "Active",
            }
            .to_owned(),
            BadgeStyle::Success,
        ),
        ShortcutStatus::OccupiedBySystem => (
            match locale {
                UiLocale::ZhCn => "已被占用",
                UiLocale::ZhTw | UiLocale::ZhHk => "已被佔用",
                UiLocale::EnUs => "Occupied",
            }
            .to_owned(),
            BadgeStyle::Destructive,
        ),
        ShortcutStatus::ConflictWithApp(other) => (
            match locale {
                UiLocale::ZhCn => format!("与「{other}」冲突"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("與「{other}」衝突"),
                UiLocale::EnUs => format!("Conflicts: {other}"),
            },
            BadgeStyle::Warning,
        ),
        ShortcutStatus::Disabled => (
            match locale {
                UiLocale::ZhCn => "已停用",
                UiLocale::ZhTw | UiLocale::ZhHk => "已停用",
                UiLocale::EnUs => "Off",
            }
            .to_owned(),
            BadgeStyle::Neutral,
        ),
        ShortcutStatus::Invalid => (
            match locale {
                UiLocale::ZhCn => "无效",
                UiLocale::ZhTw | UiLocale::ZhHk => "無效",
                UiLocale::EnUs => "Invalid",
            }
            .to_owned(),
            BadgeStyle::Destructive,
        ),
    }
}

fn recording_prompt(locale: UiLocale, allows_middle_hold: bool) -> &'static str {
    if allows_middle_hold {
        match locale {
            UiLocale::ZhCn => "按组合键或 Alt+滚轮…",
            UiLocale::ZhTw | UiLocale::ZhHk => "按組合鍵或 Alt+滾輪…",
            UiLocale::EnUs => "Press shortcut or Alt+Wheel…",
        }
    } else {
        match locale {
            UiLocale::ZhCn => "请按下快捷键…",
            UiLocale::ZhTw | UiLocale::ZhHk => "請按下快捷鍵…",
            UiLocale::EnUs => "Press shortcut…",
        }
    }
}

fn unchecked_slot_hint(locale: UiLocale, can_check: bool) -> &'static str {
    if can_check {
        match locale {
            UiLocale::ZhCn => "未选",
            UiLocale::ZhTw | UiLocale::ZhHk => "未選",
            UiLocale::EnUs => "Unused",
        }
    } else {
        match locale {
            UiLocale::ZhCn => "已满 4 项",
            UiLocale::ZhTw | UiLocale::ZhHk => "已滿 4 項",
            UiLocale::EnUs => "4/4 full",
        }
    }
}

pub(super) fn shortcut_row(
    s: &SettingsState,
    label: Label,
    data: &ShortcutControlData,
    theme: &MacTheme,
    key: String,
) -> MacFormRow {
    let locale = s.data.locale;
    let name = label.text(locale);
    let recording = s.recording_shortcut == Some(data.action_index);
    let action_index = data.action_index;
    let enabled = data.enabled;
    let (badge_text, badge_style) = status_badge_spec(locale, &data.status);

    let recorder_label = if recording {
        recording_prompt(locale, data.allows_middle_hold).to_owned()
    } else {
        data.keycaps.join(" + ")
    };

    let recorder_inner: El = if recording {
        text(recording_prompt(locale, data.allows_middle_hold))
            .font(TextStyle::new(12.0, 510.0))
            .color(theme.accent_color())
    } else {
        let caps: Vec<&str> = data.keycaps.iter().map(String::as_str).collect();
        MacKeycap::new(&caps)
            .key(format!("{key}-caps"))
            .size(ControlSize::Small)
            .keycap_style(KeycapStyle::Surface)
            .keep_case(true)
            .build(theme)
    };

    let record_key = format!("{key}-record");
    let focus_key = record_key.clone();
    let recorder = row()
        .key(record_key)
        .role("button")
        .label(format!("{name} · {recorder_label}"))
        .h(28.0)
        .px(8.0)
        .radius(7.0)
        .center_y()
        .fill(if recording {
            theme.accent_color().alpha(0.14)
        } else {
            theme.palette().label_primary.alpha(0.05)
        })
        .border(
            1.0,
            if recording {
                theme.accent_color()
            } else {
                theme.palette().label_primary.alpha(0.12)
            },
        )
        .hover(theme.accent_color().alpha(0.12))
        .focusable(true)
        .hit()
        .on_press(move |state: &mut SettingsState, tx: &mut Tx| {
            let next = if state.recording_shortcut == Some(action_index) {
                None
            } else {
                Some(action_index)
            };
            state.set_recording_shortcut(next);
            if next.is_some() {
                tx.focus(&focus_key, false);
            }
        })
        .child(recorder_inner);

    let trailing = row()
        .gap(10.0)
        .center_y()
        .child(
            MacBadge::new(badge_text)
                .key(format!("{key}-status"))
                .size(ControlSize::Small)
                .badge_style(badge_style)
                .build(theme),
        )
        .child(recorder)
        .child(
            MacSwitch::new(enabled)
                .key(format!("{key}-enabled"))
                .label(name)
                .hide_label()
                .on_toggle(move |state: &mut SettingsState| {
                    state.send(Change::ToggleShortcut(action_index, !enabled));
                })
                .build(theme),
        );

    MacFormRow::new(name).trailing(trailing).key(key)
}

pub(super) fn radial_option_row(
    s: &SettingsState,
    data: &RadialOptionData,
    theme: &MacTheme,
    key: String,
) -> MacFormRow {
    let locale = s.data.locale;
    let id = data.id.clone();
    let checked = data.slot_order.is_some();
    let disabled = !checked && !data.can_check;

    let checkbox = MacCheckbox::new(if checked {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    })
    .key(format!("{key}-check"))
    .label(data.title.clone())
    .hide_label()
    .disabled(disabled)
    .on_toggle(move |state: &mut SettingsState| {
        state.send(Change::ToggleRadialOption(id.clone()));
    })
    .build(theme);

    let badge = if let Some(order) = data.slot_order {
        MacBadge::new(sector_direction_badge(locale, order))
            .key(format!("{key}-order"))
            .size(ControlSize::Small)
            .badge_style(BadgeStyle::Accent)
            .build(theme)
    } else {
        MacBadge::new(unchecked_slot_hint(locale, data.can_check))
            .key(format!("{key}-unused"))
            .size(ControlSize::Small)
            .badge_style(BadgeStyle::Subtle)
            .build(theme)
    };

    let mut trailing = row().gap(8.0).center_y().child(badge);
    if data.removable {
        let remove_id = data.id.clone();
        let remove_label = Label::Remove.text(locale);
        trailing = trailing.child(
            row()
                .key(format!("{key}-remove"))
                .role("button")
                .label(format!("{remove_label} · {}", data.title))
                .size(26.0, 26.0)
                .radius(7.0)
                .center()
                .hover(theme.palette().label_primary.alpha(0.10))
                .hit()
                .on_press(move |state: &mut SettingsState| {
                    state.send(Change::RemoveRadialCustom(remove_id.clone()));
                })
                .child(
                    icon(&MacIcon::TRASH, 13.0)
                        .color(theme.palette().label_secondary),
                ),
        );
    }

    let mut form_row = MacFormRow::new(data.title.clone())
        .leading(checkbox)
        .trailing(trailing);
    if let Some(sub) = &data.subtitle {
        form_row = form_row.subtitle(sub.clone());
    }
    if !disabled {
        let row_id = data.id.clone();
        form_row = form_row.on_press(move |state: &mut SettingsState| {
            state.send(Change::ToggleRadialOption(row_id.clone()));
        });
    }
    form_row.key(key)
}

/// Captures a keyboard shortcut chord while the user is recording a binding in Settings.
///
/// Installed both on the Settings window (`App::on_key_capture`) so key presses are received
/// regardless of focus state, and on the root view (`El::on_key_preview`) for headless tests.
pub fn handle_recording_key(s: &mut SettingsState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(action_index) = s.recording_shortcut else {
        return false;
    };
    if ev.key == Key::Escape {
        s.set_recording_shortcut(None);
        return true;
    }
    if matches!(ev.key, Key::Modifier { .. }) || is_modifier_physical(tx.physical_key()) {
        return true;
    }
    if let Some(chord) = key_event_to_chord_with_context(ev, tx.key_base(), tx.physical_key()) {
        s.set_recording_shortcut(None);
        s.send(Change::SetShortcutChord(action_index, chord));
    }
    true
}

fn is_modifier_physical(phys: Option<PhysicalKeyCode>) -> bool {
    matches!(
        phys,
        Some(
            PhysicalKeyCode::ControlLeft
                | PhysicalKeyCode::ControlRight
                | PhysicalKeyCode::AltLeft
                | PhysicalKeyCode::AltRight
                | PhysicalKeyCode::ShiftLeft
                | PhysicalKeyCode::ShiftRight
                | PhysicalKeyCode::SuperLeft
                | PhysicalKeyCode::SuperRight
                | PhysicalKeyCode::Meta
                | PhysicalKeyCode::Hyper
        )
    )
}

/// Converts a Rune [`KeyEvent`] with at least one modifier into a canonical chord string.
pub fn key_event_to_chord(ev: &KeyEvent) -> Option<String> {
    key_event_to_chord_with_context(ev, None, None)
}

fn key_event_to_chord_with_context(
    ev: &KeyEvent,
    key_base: Option<char>,
    physical: Option<PhysicalKeyCode>,
) -> Option<String> {
    let mut parts = Vec::with_capacity(5);
    let ctrl = ev.mods.ctrl || (ev.mods.cmd && !ev.mods.logo);
    if ctrl {
        parts.push("Ctrl".to_owned());
    }
    if ev.mods.alt {
        parts.push("Alt".to_owned());
    }
    if ev.mods.shift {
        parts.push("Shift".to_owned());
    }
    if ev.mods.logo {
        parts.push("Win".to_owned());
    }
    let key_token = named_key_to_token(&ev.key)
        .or_else(|| char_key_to_token(&ev.key, ctrl))
        .or_else(|| key_base.and_then(|ch| ascii_char_to_token(ch, ctrl)))
        .or_else(|| physical.and_then(physical_key_to_token))?;
    let allow_standalone = matches!(
        key_token.as_str(),
        "F1" | "F2"
            | "F3"
            | "F4"
            | "F5"
            | "F6"
            | "F7"
            | "F8"
            | "F9"
            | "F10"
            | "F11"
            | "F12"
            | "PrintScreen"
            | "Insert"
    );
    if parts.is_empty() && !allow_standalone {
        return None;
    }
    parts.push(key_token);
    Some(parts.join("+"))
}

fn named_key_to_token(key: &Key) -> Option<String> {
    match key {
        Key::Function(n) if (1..=24).contains(n) => Some(format!("F{n}")),
        Key::PrintScreen => Some("PrintScreen".to_owned()),
        Key::Tab => Some("Tab".to_owned()),
        Key::Enter => Some("Enter".to_owned()),
        Key::Backspace => Some("Backspace".to_owned()),
        Key::Insert => Some("Insert".to_owned()),
        Key::Delete => Some("Delete".to_owned()),
        Key::Home => Some("Home".to_owned()),
        Key::End => Some("End".to_owned()),
        Key::PageUp => Some("PageUp".to_owned()),
        Key::PageDown => Some("PageDown".to_owned()),
        Key::Left => Some("Left".to_owned()),
        Key::Right => Some("Right".to_owned()),
        Key::Up => Some("Up".to_owned()),
        Key::Down => Some("Down".to_owned()),
        _ => None,
    }
}

fn char_key_to_token(key: &Key, ctrl: bool) -> Option<String> {
    match key {
        Key::Command(ch) => ascii_char_to_token(*ch, ctrl),
        Key::Text(txt) if txt.chars().count() == 1 => ascii_char_to_token(txt.chars().next()?, ctrl),
        _ => None,
    }
}

fn physical_key_to_token(phys: PhysicalKeyCode) -> Option<String> {
    let code = dom_code(phys)?;
    if let Some(letter) = code.strip_prefix("Key")
        && letter.len() == 1
        && letter.as_bytes()[0].is_ascii_uppercase()
    {
        return Some(letter.to_owned());
    }
    if let Some(digit) = code.strip_prefix("Digit")
        && digit.len() == 1
        && digit.as_bytes()[0].is_ascii_digit()
    {
        return Some(digit.to_owned());
    }
    if let Some(rest) = code.strip_prefix('F')
        && let Ok(n) = rest.parse::<u8>()
        && (1..=24).contains(&n)
    {
        return Some(code.to_owned());
    }
    let token = match code {
        "Space" => "Space",
        "Tab" => "Tab",
        "Enter" => "Enter",
        "Backspace" => "Backspace",
        "PrintScreen" => "PrintScreen",
        "Insert" => "Insert",
        "Delete" => "Delete",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "Backquote" => "~",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        _ => return None,
    };
    Some(token.to_owned())
}

fn ascii_char_to_token(ch: char, ctrl: bool) -> Option<String> {
    // Windows delivers Ctrl+A..Z as ASCII C0 control characters (0x01..=0x1A) on some layouts.
    if ctrl && ('\u{1}'..='\u{1a}').contains(&ch) {
        return Some(char::from(b'A' + (ch as u8) - 1).to_string());
    }
    let ch = ch.to_ascii_uppercase();
    match ch {
        'A'..='Z' | '0'..='9' => Some(ch.to_string()),
        '!' => Some("1".to_owned()),
        '@' => Some("2".to_owned()),
        '#' => Some("3".to_owned()),
        '$' => Some("4".to_owned()),
        '%' => Some("5".to_owned()),
        '^' => Some("6".to_owned()),
        '&' => Some("7".to_owned()),
        '*' => Some("8".to_owned()),
        '(' => Some("9".to_owned()),
        ')' => Some("0".to_owned()),
        ' ' => Some("Space".to_owned()),
        '`' | '~' => Some("~".to_owned()),
        '-' | '_' => Some("-".to_owned()),
        '=' | '+' => Some("=".to_owned()),
        '[' | '{' => Some("[".to_owned()),
        ']' | '}' => Some("]".to_owned()),
        '\\' | '|' => Some("\\".to_owned()),
        ';' | ':' => Some(";".to_owned()),
        '\'' | '"' => Some("'".to_owned()),
        ',' | '<' => Some(",".to_owned()),
        '.' | '>' => Some(".".to_owned()),
        '/' | '?' => Some("/".to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_window::{Control, SIZE, view};
    use rune::{Env, Mods, Runtime};
    use std::sync::{Arc, Mutex};

    fn click_key(rt: &mut Runtime<SettingsState>, t: &mut f64, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        *t += 0.25;
        rt.frame(*t);
    }

    #[test]
    fn clicking_shortcut_recorder_focuses_and_captures_keyboard_chords() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&events);
        let mut state = SettingsState {
            page: 17,
            on_change: Some(Arc::new(move |ev| log.lock().unwrap().push(ev))),
            ..Default::default()
        };
        state.data.pages[17] = vec![
            (Label::GlobalShortcuts, Control::Section),
            (
                Label::ShortcutCaptureScreenshot,
                Control::ShortcutBinding(ShortcutControlData {
                    action_index: 7,
                    enabled: true,
                    chord: "Ctrl+Shift+A".into(),
                    keycaps: vec!["Ctrl".into(), "Shift".into(), "A".into()],
                    status: ShortcutStatus::Available,
                    allows_middle_hold: false,
                }),
            ),
        ];

        let mut rt = Runtime::new(state, view, SIZE, Env::new(true, 1.0));
        let mut t = 0.0;
        rt.frame(t);

        click_key(&mut rt, &mut t, "settings-ShortcutCaptureScreenshot-1-record");
        assert_eq!(rt.state.recording_shortcut, Some(7));
        rt.key(KeyEvent {
            key: Key::Command('!'),
            mods: Mods { ctrl: true, cmd: true, shift: true, ..Mods::default() },
        });
        t += 0.1;
        rt.frame(t);
        assert_eq!(rt.state.recording_shortcut, None);

        click_key(&mut rt, &mut t, "settings-ShortcutCaptureScreenshot-1-record");
        assert_eq!(rt.state.recording_shortcut, Some(7));
        rt.key(KeyEvent {
            key: Key::Text("\u{12}".into()),
            mods: Mods { ctrl: true, cmd: true, ..Mods::default() },
        });
        t += 0.1;
        rt.frame(t);
        assert_eq!(rt.state.recording_shortcut, None);

        click_key(&mut rt, &mut t, "settings-ShortcutCaptureScreenshot-1-record");
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        t += 0.1;
        rt.frame(t);
        assert_eq!(rt.state.recording_shortcut, None);

        click_key(&mut rt, &mut t, "settings-ShortcutCaptureScreenshot-1-record");
        rt.key_with(
            KeyEvent {
                key: Key::Text("中".into()),
                mods: Mods { alt: true, ..Mods::default() },
            },
            PhysicalKeyCode::KeyD,
            None,
        );
        t += 0.1;
        rt.frame(t);
        assert_eq!(rt.state.recording_shortcut, None);

        let log = events.lock().unwrap();
        assert_eq!(log.len(), 3, "{log:?}");
        assert!(matches!(&log[0], Change::SetShortcutChord(7, c) if c == "Ctrl+Shift+1"), "{log:?}");
        assert!(matches!(&log[1], Change::SetShortcutChord(7, c) if c == "Ctrl+R"), "{log:?}");
        assert!(matches!(&log[2], Change::SetShortcutChord(7, c) if c == "Alt+D"), "{log:?}");
    }
}

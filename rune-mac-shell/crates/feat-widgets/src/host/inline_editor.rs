//! Direct on-widget CRUD support: handles `HostAction::SetWidgetSetting`,
//! `HostAction::OpenInlineEditor`, and card-anchored inline editor commits/deletions
//! without requiring the user to open the Widget Settings window for everyday edits.

use nano_i18n::{UiLocale, loc3};
use shell_compositor::PopoverAnchor;
use shell_ui::{
    MENUBAR_HEIGHT_DIP, PopoverContent, WIDGET_INLINE_EDITOR_WIDTH_DIP, WidgetInlineEditorState,
};

use super::bridge::{WidgetPopoverSource, WidgetsHostBridge};
use super::controller::DesktopWidgetsController;

fn default_tasks_for_locale(locale: UiLocale) -> Vec<String> {
    vec![
        loc3(locale, "整理今日工作清单", "整理今日工作清單", "Daily tasks").to_string(),
        loc3(locale, "回复重要团队消息", "回覆重要團隊訊息", "Reply to team").to_string(),
        loc3(locale, "下午项目同步会", "下午專案同步會", "Project sync").to_string(),
    ]
}

fn default_notes_for_locale(locale: UiLocale) -> Vec<String> {
    vec![
        format!(
            "{}|{}",
            loc3(locale, "产品评审要点", "產品評審要點", "Design Review"),
            loc3(
                locale,
                "对齐桌面小组件视觉叠放、流畅接替动画与拖拽手感。",
                "對齊桌面小工具視覺疊放、流暢接替動畫與拖曳手感。",
                "Smart Stack carousel, relay motion & drag."
            )
        ),
        format!(
            "{}|{}",
            loc3(locale, "本周迭代计划", "本週迭代計畫", "Sprint Plan"),
            loc3(
                locale,
                "直接在桌面小组件上新增、编辑和整理灵感便签。",
                "直接在桌面小工具上新增、編輯與整理靈感便籤。",
                "Direct add, edit & pin notes right on the widget."
            )
        ),
        format!(
            "{}|{}",
            loc3(locale, "生活灵感清单", "生活靈感清單", "Ideas List"),
            loc3(
                locale,
                "周末整理书桌与摄影素材文件夹，挑选壁纸主题。",
                "週末整理書桌與攝影素材資料夾，挑選桌布主題。",
                "Organize workspace desk & wallpaper sets."
            )
        ),
        format!(
            "{}|{}",
            loc3(locale, "阅读摘录笔记", "閱讀摘錄筆記", "Reading Note"),
            loc3(
                locale,
                "好的界面应当安静退后，把信息与操作自然交到用户手中。",
                "好的介面應當安靜退後，把資訊與操作自然交到使用者手中。",
                "Calm interfaces stay out of your way."
            )
        ),
    ]
}

fn strip_done_prefix(line: &str) -> (bool, &str) {
    let t = line.trim();
    if let Some(rest) = t.strip_prefix("[x] ").or_else(|| t.strip_prefix("[X] ")) {
        (true, rest.trim())
    } else if let Some(rest) = t.strip_prefix("[ ] ") {
        (false, rest.trim())
    } else {
        (false, t)
    }
}

fn parse_note_parts(line: &str) -> (bool, String, String) {
    let (done, body_all) = strip_done_prefix(line);
    if let Some((t, b)) = body_all.split_once('|') {
        (done, t.trim().to_string(), b.trim().to_string())
    } else {
        (done, body_all.trim().to_string(), String::new())
    }
}

impl DesktopWidgetsController {
    fn instance_settings_clone(
        &self,
        instance_id: u64,
    ) -> Option<std::collections::BTreeMap<String, String>> {
        for card in &self.layout.cards {
            if let Some(item) = card.entries.iter().find(|e| e.instance_id == instance_id) {
                return Some(item.settings.clone());
            }
        }
        self.layout
            .accessory_slots
            .iter()
            .find(|a| a.instance_id == instance_id)
            .map(|a| a.settings.clone())
    }

    fn anchor_for_instance_inline_editor(
        &self,
        instance_id: u64,
        panel_w: f32,
    ) -> (Option<isize>, PopoverAnchor) {
        if let Some(pcard) = self
            .layout
            .cards
            .iter()
            .find(|c| c.entries.iter().any(|e| e.instance_id == instance_id))
        {
            let mon_id = self.card_monitor_id(pcard.card_id);
            let target = self.monitor_target_for_id(mon_id);
            let (cw, _) = pcard.size.dimensions_dip();
            let max_x = (target.work_area_dip[2] - panel_w - 12.0).max(8.0);
            let ax = (pcard.x_dip + (cw - panel_w) * 0.5).clamp(8.0, max_x);
            let ay = (pcard.y_dip + 36.0).clamp(
                MENUBAR_HEIGHT_DIP + 6.0,
                (target.work_area_dip[3] - 180.0).max(MENUBAR_HEIGHT_DIP + 6.0),
            );
            return (
                mon_id,
                PopoverAnchor::BelowMenuBar {
                    anchor_x_dip: ax,
                    menubar_height_dip: ay,
                },
            );
        }
        let mon_id = self.instance_monitor_id(instance_id);
        (mon_id, self.centered_anchor_for_monitor(mon_id, panel_w))
    }

    /// Persists a setting written directly by a widget's on-card action (`::host::config::set`),
    /// updates the running worker slot, and live-syncs any open settings UI.
    pub(crate) fn apply_widget_host_setting(
        &mut self,
        instance_id: u64,
        key: String,
        value: String,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let changed = self
            .mutate_instance_settings(instance_id, |cfg| {
                if value.is_empty() {
                    cfg.remove(&key);
                } else {
                    cfg.insert(key.clone(), value.clone());
                }
            })
            .is_some();
        if changed {
            self.persist_layout();
            self.sync_open_widget_settings_views(Some(instance_id), bridge);
        }
    }

    /// Opens the sleek card-anchored inline editor directly above `instance_id`'s desktop card.
    pub(crate) fn open_inline_editor_for_instance(
        &self,
        instance_id: u64,
        kind: &str,
        target_index: Option<usize>,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        let settings = self.instance_settings_clone(instance_id).unwrap_or_default();

        let (title, ph1, init1, ph2, init2, allow_delete, allow_clear) = match kind {
            "add_task" => (
                loc3(loc, "新增待办事项", "新增待辦事項", "New Task"),
                loc3(loc, "输入待办内容，按 Enter 保存…", "輸入待辦內容，按 Enter 儲存…", "Enter task, press Enter…"),
                String::new(),
                None,
                String::new(),
                false,
                false,
            ),
            "edit_task" => {
                let raw = settings.get("tasks_list").map(String::as_str).unwrap_or("");
                let lines: Vec<String> = if raw.trim().is_empty() {
                    default_tasks_for_locale(loc)
                } else {
                    raw.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
                };
                let existing = target_index
                    .and_then(|i| lines.get(i))
                    .map(|l| strip_done_prefix(l).1.to_string())
                    .unwrap_or_default();
                (
                    loc3(loc, "编辑待办事项", "編輯待辦事項", "Edit Task"),
                    loc3(loc, "修改待办内容…", "修改待辦內容…", "Edit task…"),
                    existing,
                    None,
                    String::new(),
                    target_index.is_some(),
                    false,
                )
            }
            "search_task" | "search_note" => {
                let existing = settings.get("search_query").cloned().unwrap_or_default();
                (
                    loc3(loc, "搜索筛选", "搜尋篩選", "Search & Filter"),
                    loc3(loc, "输入关键词（留空显示全部）…", "輸入關鍵字（留空顯示全部）…", "Keyword (empty shows all)…"),
                    existing,
                    None,
                    String::new(),
                    false,
                    true,
                )
            }
            "add_note" => (
                loc3(loc, "新建备忘笔记", "新建備忘筆記", "New Note"),
                loc3(loc, "输入笔记标题…", "輸入筆記標題…", "Note title…"),
                String::new(),
                Some(loc3(loc, "输入正文详情（可选）…", "輸入內文詳情（可選）…", "Details (optional)…").to_string()),
                String::new(),
                false,
                false,
            ),
            "edit_note" => {
                let raw = settings.get("notes_list").map(String::as_str).unwrap_or("");
                let lines: Vec<String> = if raw.trim().is_empty() {
                    default_notes_for_locale(loc)
                } else {
                    raw.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
                };
                let (_, t, b) = target_index
                    .and_then(|i| lines.get(i))
                    .map(|l| parse_note_parts(l))
                    .unwrap_or_default();
                (
                    loc3(loc, "编辑备忘笔记", "編輯備忘筆記", "Edit Note"),
                    loc3(loc, "笔记标题…", "筆記標題…", "Note title…"),
                    t,
                    Some(loc3(loc, "笔记正文…", "筆記內文…", "Note details…").to_string()),
                    b,
                    target_index.is_some(),
                    false,
                )
            }
            "add_event" => (
                loc3(loc, "新增倒数日目标", "新增倒數日目標", "New Countdown Event"),
                loc3(loc, "事件名称（如 结婚纪念日 / 发版日）…", "事件名稱（如 紀念日 / 發版日）…", "Event name…"),
                String::new(),
                Some(loc3(loc, "目标日期（YYYY-MM-DD 或 MM-DD）…", "目標日期（YYYY-MM-DD 或 MM-DD）…", "Date (YYYY-MM-DD or MM-DD)…").to_string()),
                String::new(),
                false,
                false,
            ),
            "translate_input" => {
                let existing = settings.get("manual_text").cloned().unwrap_or_default();
                (
                    loc3(loc, "输入待翻译文本", "輸入待翻譯文字", "Quick Translate Input"),
                    loc3(loc, "输入中文或英文（留空恢复监听剪贴板）…", "輸入中文或英文（留空恢復監聽剪貼簿）…", "Type text (empty resumes clipboard)…"),
                    existing,
                    None,
                    String::new(),
                    false,
                    true,
                )
            }
            _ => return,
        };

        let ed = WidgetInlineEditorState {
            instance_id,
            kind: kind.to_string(),
            target_index,
            title: title.to_string(),
            primary_placeholder: ph1.to_string(),
            initial_primary: init1,
            secondary_placeholder: ph2,
            initial_secondary: init2,
            allow_delete,
            allow_clear,
            locale: loc,
        };
        let (mon_id, anchor) =
            self.anchor_for_instance_inline_editor(instance_id, WIDGET_INLINE_EDITOR_WIDTH_DIP);
        bridge.show_popover_on_monitor(
            WidgetPopoverSource::WidgetSettings(instance_id),
            anchor,
            mon_id,
            PopoverContent::WidgetInlineEditor(ed),
            true,
        );
    }

    /// Commits an inline quick-editor submission directly into `instance_id`'s persisted config.
    pub(crate) fn apply_commit_inline_editor(
        &mut self,
        instance_id: u64,
        kind: &str,
        target_index: Option<usize>,
        primary: &str,
        secondary: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let loc = bridge.locale();
        let p = primary.trim();
        let s = secondary.trim();
        match kind {
            "add_task" => {
                if !p.is_empty() {
                    self.apply_add_reminder_task_public(instance_id, p, bridge);
                }
            }
            "edit_task" => {
                if let Some(idx) = target_index
                    && !p.is_empty()
                {
                    self.mutate_and_sync_setting_public(instance_id, bridge, |cfg| {
                        let raw = cfg.get("tasks_list").map(String::as_str).unwrap_or("");
                        let mut list: Vec<String> = if raw.trim().is_empty() {
                            default_tasks_for_locale(loc)
                        } else {
                            raw.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
                        };
                        if idx < list.len() {
                            let (done, _) = strip_done_prefix(&list[idx]);
                            list[idx] = if done { format!("[x] {p}") } else { p.to_string() };
                            cfg.insert("tasks_list".to_string(), list.join("\n"));
                        }
                    });
                }
            }
            "search_task" | "search_note" => {
                self.mutate_and_sync_setting_public(instance_id, bridge, |cfg| {
                    if p.is_empty() {
                        cfg.remove("search_query");
                    } else {
                        cfg.insert("search_query".to_string(), p.to_string());
                    }
                });
            }
            "add_note" => {
                if !p.is_empty() {
                    let combined = if s.is_empty() {
                        p.to_string()
                    } else {
                        format!("{p}|{s}")
                    };
                    self.apply_add_note_item_public(instance_id, &combined, bridge);
                }
            }
            "edit_note" => {
                if let Some(idx) = target_index
                    && !p.is_empty()
                {
                    self.mutate_and_sync_setting_public(instance_id, bridge, |cfg| {
                        let raw = cfg.get("notes_list").map(String::as_str).unwrap_or("");
                        let mut list: Vec<String> = if raw.trim().is_empty() {
                            default_notes_for_locale(loc)
                        } else {
                            raw.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
                        };
                        if idx < list.len() {
                            let (done, _, old_body) = parse_note_parts(&list[idx]);
                            let next_body = if s.is_empty() { old_body } else { s.to_string() };
                            let pfx = if done { "[x] " } else { "" };
                            list[idx] = if next_body.is_empty() {
                                format!("{pfx}{p}")
                            } else {
                                format!("{pfx}{p}|{next_body}")
                            };
                            cfg.insert("notes_list".to_string(), list.join("\n"));
                        }
                    });
                }
            }
            "add_event" => {
                if !p.is_empty() && !s.is_empty() {
                    let entry = format!("{p}|{s}");
                    self.mutate_and_sync_setting_public(instance_id, bridge, |cfg| {
                        let raw = cfg.get("custom_events").map(String::as_str).unwrap_or("");
                        let mut list: Vec<String> = raw
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .map(str::to_string)
                            .collect();
                        if list.len() < 8 {
                            list.push(entry.clone());
                        }
                        cfg.insert("custom_events".to_string(), list.join("\n"));
                    });
                }
            }
            "translate_input" => {
                self.mutate_and_sync_setting_public(instance_id, bridge, |cfg| {
                    if p.is_empty() {
                        cfg.remove("manual_text");
                    } else {
                        cfg.insert("manual_text".to_string(), p.to_string());
                    }
                });
            }
            _ => {}
        }
    }

    /// Deletes an item from the inline editor's delete button.
    pub(crate) fn apply_delete_inline_item(
        &mut self,
        instance_id: u64,
        kind: &str,
        index: usize,
        bridge: &dyn WidgetsHostBridge,
    ) {
        match kind {
            "edit_task" => self.apply_remove_reminder_task_public(instance_id, index, bridge),
            "edit_note" => self.apply_remove_note_item_public(instance_id, index, bridge),
            _ => {}
        }
    }
}

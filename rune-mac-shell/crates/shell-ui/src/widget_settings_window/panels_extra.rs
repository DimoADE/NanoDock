//! Grouped macOS-Settings-style domain panels for productivity, media, system, and photo widgets:
//! `reminders_tasks`, `notes_quick`, `holidays_countdown`, `focus_pomodoro`, `system_pulse`,
//! `batteries_devices`, `desk_hub`, `photos_memories`, `shortcuts_quick`, and custom workshop scripts.

use macos_kit::MacTheme;
use macos_kit::containers::{MacFormRow, MacGroupedForm};
use rune::{El, TextStyle, col, icon, row, text};
use shell_widget_ir::SfSymbol;

use crate::widget_renderer::icon_for_sf_symbol;

use super::state::{
    WidgetSettingsEntry, WidgetSettingsWindowAction, WidgetSettingsWindowState, loc3, setting_bool,
    setting_or,
};
use super::view::{
    action_pill_button, chip_bar, hint_banner_row, inline_input_action_bar, popup_button,
    quick_chip, removable_list_row, switch_option_row,
};

pub(super) fn render_extra_widget_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    match entry.widget_id.as_str() {
        "reminders_tasks" => render_reminders_groups(s, entry, theme),
        "notes_quick" => render_notes_groups(s, entry, theme, layer),
        "holidays_countdown" => render_holidays_groups(s, entry, theme, layer),
        "focus_pomodoro" => render_pomodoro_groups(s, entry, theme, layer),
        "system_pulse" => render_system_groups(s, entry, theme, layer),
        "batteries_devices" => render_batteries_groups(s, entry, theme, layer),
        "desk_hub" => render_desk_hub_groups(s, entry, theme),
        "photos_memories" => render_photos_groups(s, entry, theme, layer),
        "shortcuts_quick" => render_shortcuts_groups(s, entry, theme, layer),
        _ => render_custom_workshop_groups(s, entry, theme),
    }
}

fn render_reminders_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let hide_done = setting_bool(entry, "hide_completed", false);
    let show_prog = setting_bool(entry, "show_progress", true);

    let form = MacGroupedForm::new()
        .key(format!("wset-rem-{inst_id}"))
        .header(loc3(loc, "清单显示与行为", "清單顯示與行為", "Checklist Display & Behavior"))
        .row(hint_banner_row(
            SfSymbol::Sparkles,
            loc3(loc, "支持在桌面小组件上直接增删改查", "支援在桌面小元件上直接增刪改查", "Direct on-widget Add, Edit, Search & Delete"),
            loc3(
                loc,
                "点击卡片上的 +、搜索、编辑或删除图标即可即时管理待办，无需打开设置窗口。",
                "點擊卡片上的 +、搜尋、編輯或刪除圖示即可即時管理待辦，無需開啟設定視窗。",
                "Use +, Search, Edit, or Trash directly on the desktop card for daily task edits.",
            ),
            theme,
        ))
        .row(
            MacFormRow::new(loc3(loc, "清单标题", "清單標題", "List Title"))
                .subtitle(loc3(loc, "留空使用默认「今日待办」", "留空使用預設「今日待辦」", "Leave empty for default title"))
                .trailing(row().w(240.).child(inline_input_action_bar(
                    &format!("wset-rem-ttl-{inst_id}"),
                    s,
                    false,
                    loc3(loc, "如：工作清单 / 采购清单…", "如：工作清單 / 採購清單…", "e.g. Work / Errands…"),
                    loc3(loc, "保存", "儲存", "Save"),
                    theme,
                    move |st, val| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "list_title".to_string(),
                            value: val,
                        });
                    },
                ))),
        )
        .row(switch_option_row(
            &format!("wset-rem-hide-{inst_id}"),
            loc3(loc, "自动隐藏已完成待办", "自動隱藏已完成待辦", "Hide completed tasks"),
            None,
            hide_done,
            inst_id,
            "hide_completed",
            theme,
        ))
        .row(switch_option_row(
            &format!("wset-rem-prog-{inst_id}"),
            loc3(loc, "在大尺寸卡片显示完成进度条", "在大尺寸卡片顯示完成進度條", "Show completion progress bar (Large)"),
            None,
            show_prog,
            inst_id,
            "show_progress",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_notes_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let folder = setting_or(entry, "folder_name", "__quick__");
    let view_mode = setting_or(entry, "view_mode", "list");

    let folders = ["__quick__", "__work__", "__idea__"];
    let folder_opts = vec![
        loc3(loc, "快速备忘录", "快速備忘錄", "Quick Notes").to_string(),
        loc3(loc, "工作笔记", "工作筆記", "Work Notes").to_string(),
        loc3(loc, "灵感收集", "靈感收集", "Ideas").to_string(),
    ];
    let folder_sel = match folder {
        "__work__" | "工作笔记" => 1,
        "__idea__" | "灵感收集" => 2,
        _ => 0,
    };

    let modes = ["list", "pinned"];
    let mode_opts = vec![
        loc3(loc, "笔记列表视图", "筆記列表檢視", "Notes List").to_string(),
        loc3(loc, "置顶详情视图", "置頂詳情檢視", "Pinned Note").to_string(),
    ];
    let mode_sel = usize::from(view_mode == "pinned");

    let form = MacGroupedForm::new()
        .key(format!("wset-note-{inst_id}"))
        .header(loc3(loc, "备忘录分组与视图", "備忘錄分組與檢視", "Folder & Layout"))
        .row(hint_banner_row(
            SfSymbol::Sparkles,
            loc3(loc, "支持在桌面小组件上直接新建、编辑、置顶与删除", "支援在桌面小元件上直接新建、編輯、置頂與刪除", "Direct on-widget Add, Edit, Pin & Delete"),
            loc3(
                loc,
                "日常便签操作请直接使用小组件右上角的快捷按钮；此处仅保留低频视图配置。",
                "日常便籤操作請直接使用小元件右上角的快捷按鈕；此處僅保留低頻檢視設定。",
                "Use the quick toolbar buttons directly on the card for daily note edits.",
            ),
            theme,
        ))
        .row(
            MacFormRow::new(loc3(loc, "文件夹分组", "資料夾分組", "Notes Folder")).trailing(
                popup_button(
                    s,
                    &format!("wset-note-fld-{inst_id}"),
                    folder_opts,
                    Some(folder_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "folder_name".to_string(),
                            value: folders.get(idx).copied().unwrap_or("__quick__").to_string(),
                        });
                    },
                ),
            ),
        )
        .row(
            MacFormRow::new(loc3(loc, "中尺寸显示模式", "中尺寸顯示模式", "Medium Card Layout"))
                .trailing(popup_button(
                    s,
                    &format!("wset-note-mode-{inst_id}"),
                    mode_opts,
                    Some(mode_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "view_mode".to_string(),
                            value: modes.get(idx).copied().unwrap_or("list").to_string(),
                        });
                    },
                )),
        )
        .build(theme);

    vec![form]
}

fn render_holidays_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let payday = setting_or(entry, "payday_day", "15");
    let show_holidays = setting_bool(entry, "show_holidays", true);
    let extra_raw = setting_or(entry, "custom_events", "");
    let events: Vec<(String, String)> = extra_raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            let (t, d) = l.split_once('|')?;
            Some((t.trim().to_string(), d.trim().to_string()))
        })
        .collect();

    let payday_vals = ["1", "5", "10", "15", "20", "25", "28"];
    let payday_opts: Vec<String> = payday_vals
        .iter()
        .map(|d| match loc {
            UiLocale::EnUs => format!("Day {d} of month"),
            _ => format!("每月 {d} 日"),
        })
        .collect();
    let payday_sel = payday_vals.iter().position(|&d| d == payday).unwrap_or(3);

    let base_form = MacGroupedForm::new()
        .key(format!("wset-hc-base-{inst_id}"))
        .header(loc3(loc, "法定假日与发薪日", "法定假日與發薪日", "Holidays & Payday"))
        .row(switch_option_row(
            &format!("wset-hc-sh-{inst_id}"),
            loc3(loc, "显示法定节假日倒计时", "顯示法定節假日倒數計時", "Show statutory holiday countdowns"),
            None,
            show_holidays,
            inst_id,
            "show_holidays",
            theme,
        ))
        .row(
            MacFormRow::new(loc3(loc, "每月发薪日", "每月發薪日", "Monthly Payday")).trailing(
                popup_button(
                    s,
                    &format!("wset-hc-pay-{inst_id}"),
                    payday_opts,
                    Some(payday_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "payday_day".to_string(),
                            value: payday_vals.get(idx).copied().unwrap_or("15").to_string(),
                        });
                    },
                ),
            ),
        )
        .row(
            MacFormRow::new(loc3(loc, "主纪念日名称", "主紀念日名稱", "Primary Anniversary"))
                .trailing(row().w(240.).child(inline_input_action_bar(
                    &format!("wset-hc-ct-{inst_id}"),
                    s,
                    false,
                    loc3(loc, "如：重要纪念日 / 生日…", "如：重要紀念日 / 生日…", "e.g. Anniversary…"),
                    loc3(loc, "保存", "儲存", "Save"),
                    theme,
                    move |st, val| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "custom_title".to_string(),
                            value: val,
                        });
                    },
                ))),
        )
        .row(
            MacFormRow::new(loc3(loc, "主纪念日日期", "主紀念日日期", "Anniversary Date"))
                .subtitle(loc3(loc, "支持 YYYY-MM-DD 或 MM-DD", "支援 YYYY-MM-DD 或 MM-DD", "YYYY-MM-DD or MM-DD"))
                .trailing(row().w(240.).child(inline_input_action_bar(
                    &format!("wset-hc-cd-{inst_id}"),
                    s,
                    true,
                    "05-20 / 2027-01-01",
                    loc3(loc, "保存", "儲存", "Save"),
                    theme,
                    move |st, val| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "custom_date".to_string(),
                            value: val,
                        });
                    },
                ))),
        )
        .build(theme);

    let mut custom_form = MacGroupedForm::new()
        .key(format!("wset-hc-extra-{inst_id}"))
        .header(loc3(loc, "自定义倒数日（也可在卡片点 + 新增）", "自訂倒數日（也可在卡片點 + 新增）", "Custom Countdown Events"));

    if events.is_empty() {
        custom_form = custom_form.row(
            MacFormRow::new(loc3(loc, "暂无额外自定义倒数日", "暫無額外自訂倒數日", "No extra countdown events"))
                .subtitle(loc3(
                    loc,
                    "点击桌面小组件右上角 + 按钮即可随时添加自定义目标日。",
                    "點擊桌面小元件右上角 + 按鈕即可隨時新增自訂目標日。",
                    "Tap + on the desktop widget to add custom target dates anytime.",
                )),
        );
    } else {
        for (idx, (t, d)) in events.into_iter().enumerate() {
            custom_form = custom_form.row(removable_list_row(
                &format!("wset-hc-ev-{inst_id}-{idx}"),
                t,
                Some(d),
                loc3(loc, "删除倒数日", "刪除倒數日", "Remove Event"),
                theme,
                move |st| {
                    st.emit(WidgetSettingsWindowAction::RemoveCountdownEvent {
                        instance_id: inst_id,
                        index: idx,
                    });
                },
            ));
        }
    }

    vec![base_form, custom_form.build(theme)]
}

fn render_pomodoro_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let focus_m = setting_or(entry, "focus_mins", "25");
    let break_m = setting_or(entry, "break_mins", "5");
    let auto_switch = setting_bool(entry, "auto_switch", false);

    let focus_vals = ["15", "25", "45", "60"];
    let focus_opts: Vec<String> = focus_vals
        .iter()
        .map(|m| match loc {
            UiLocale::EnUs => format!("{m} minutes"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("{m} 分鐘"),
            UiLocale::ZhCn => format!("{m} 分钟"),
        })
        .collect();
    let focus_sel = focus_vals.iter().position(|&m| m == focus_m).unwrap_or(1);

    let break_vals = ["5", "10", "15"];
    let break_opts: Vec<String> = break_vals
        .iter()
        .map(|m| match loc {
            UiLocale::EnUs => format!("{m} minutes"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("{m} 分鐘"),
            UiLocale::ZhCn => format!("{m} 分钟"),
        })
        .collect();
    let break_sel = break_vals.iter().position(|&m| m == break_m).unwrap_or(0);

    let form = MacGroupedForm::new()
        .key(format!("wset-pomo-{inst_id}"))
        .header(loc3(loc, "专注与休息节奏", "專注與休息節奏", "Focus & Break Schedule"))
        .row(
            MacFormRow::new(loc3(loc, "单轮专注时长", "單輪專注時長", "Focus Session")).trailing(
                popup_button(
                    s,
                    &format!("wset-pomo-f-{inst_id}"),
                    focus_opts,
                    Some(focus_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "focus_mins".to_string(),
                            value: focus_vals.get(idx).copied().unwrap_or("25").to_string(),
                        });
                    },
                ),
            ),
        )
        .row(
            MacFormRow::new(loc3(loc, "休息间隔时长", "休息間隔時長", "Break Duration")).trailing(
                popup_button(
                    s,
                    &format!("wset-pomo-b-{inst_id}"),
                    break_opts,
                    Some(break_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "break_mins".to_string(),
                            value: break_vals.get(idx).copied().unwrap_or("5").to_string(),
                        });
                    },
                ),
            ),
        )
        .row(switch_option_row(
            &format!("wset-pomo-as-{inst_id}"),
            loc3(loc, "倒计时结束后自动切换专注/休息阶段", "倒數結束後自動切換專注/休息階段", "Auto-switch Focus/Break when finished"),
            None,
            auto_switch,
            inst_id,
            "auto_switch",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_system_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let refresh = setting_or(entry, "refresh_secs", "1");
    let show_disk = setting_bool(entry, "show_disk", true);

    let vals = ["1", "2", "5"];
    let opts = vec![
        loc3(loc, "1 秒（实时）", "1 秒（即時）", "1s (Live)").to_string(),
        loc3(loc, "2 秒（标准）", "2 秒（標準）", "2s (Standard)").to_string(),
        loc3(loc, "5 秒（节能）", "5 秒（節能）", "5s (Eco)").to_string(),
    ];
    let sel = vals.iter().position(|&v| v == refresh).unwrap_or(0);

    let form = MacGroupedForm::new()
        .key(format!("wset-sys-{inst_id}"))
        .header(loc3(loc, "系统遥测选项", "系統遙測選項", "Telemetry Options"))
        .row(
            MacFormRow::new(loc3(loc, "数据采样频率", "資料取樣頻率", "Sampling Interval"))
                .trailing(popup_button(
                    s,
                    &format!("wset-sys-ref-{inst_id}"),
                    opts,
                    Some(sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "refresh_secs".to_string(),
                            value: vals.get(idx).copied().unwrap_or("1").to_string(),
                        });
                    },
                )),
        )
        .row(switch_option_row(
            &format!("wset-sys-disk-{inst_id}"),
            loc3(loc, "显示本地磁盘 C: 占用条", "顯示本機磁碟 C: 使用條", "Show Local Disk C: Bar"),
            None,
            show_disk,
            inst_id,
            "show_disk",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_batteries_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let thresh = setting_or(entry, "low_threshold", "20");
    let show_names = setting_bool(entry, "show_names", true);

    let vals = ["15", "20", "30"];
    let opts = vec!["15%".to_string(), "20%".to_string(), "30%".to_string()];
    let sel = vals.iter().position(|&v| v == thresh).unwrap_or(1);

    let form = MacGroupedForm::new()
        .key(format!("wset-bat-{inst_id}"))
        .header(loc3(loc, "电池告警与外设显示", "電池警示與周邊顯示", "Battery Alerts & Display"))
        .row(
            MacFormRow::new(loc3(loc, "低电量告警阈值", "低電量警示閾值", "Low Battery Threshold"))
                .trailing(popup_button(
                    s,
                    &format!("wset-bat-th-{inst_id}"),
                    opts,
                    Some(sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "low_threshold".to_string(),
                            value: vals.get(idx).copied().unwrap_or("20").to_string(),
                        });
                    },
                )),
        )
        .row(switch_option_row(
            &format!("wset-bat-nm-{inst_id}"),
            loc3(loc, "显示设备名称标签", "顯示裝置名稱標籤", "Show device names"),
            None,
            show_names,
            inst_id,
            "show_names",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_desk_hub_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let show_clip = setting_bool(entry, "show_clipboard", false);

    let form = MacGroupedForm::new()
        .key(format!("wset-hub-{inst_id}"))
        .header(loc3(loc, "媒体与剪贴板显示", "媒體與剪貼簿顯示", "Media & Clipboard"))
        .row(switch_option_row(
            &format!("wset-hub-clip-{inst_id}"),
            loc3(loc, "在卡片底部显示剪贴板摘要", "在卡片底部顯示剪貼簿摘要", "Show clipboard preview at bottom"),
            None,
            show_clip,
            inst_id,
            "show_clipboard",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_photos_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let photo_dir = setting_or(entry, "photo_dir", "");
    let interval = setting_or(entry, "interval_secs", "180");
    let show_caption = setting_bool(entry, "show_caption", true);
    let theme_val = setting_or(entry, "theme", "sunset");

    let dir_sub = if photo_dir.is_empty() {
        loc3(loc, "未指定目录（当前展示内置渐变主题）", "未指定目錄（目前顯示內建漸層主題）", "No folder set (showing gradient theme)")
    } else {
        photo_dir
    };

    let mut folder_actions = row().gap(6.).items_center().child(action_pill_button(
        &format!("wset-ph-pick-{inst_id}"),
        loc3(loc, "选择目录…", "選擇目錄…", "Choose…"),
        true,
        false,
        theme,
        move |st| st.emit(WidgetSettingsWindowAction::PickPhotoFolder { instance_id: inst_id }),
    ));
    if !photo_dir.is_empty() {
        folder_actions = folder_actions.child(action_pill_button(
            &format!("wset-ph-clr-{inst_id}"),
            loc3(loc, "清除", "清除", "Clear"),
            false,
            true,
            theme,
            move |st| st.emit(WidgetSettingsWindowAction::ClearPhotoFolder { instance_id: inst_id }),
        ));
    }

    let folder_form = MacGroupedForm::new()
        .key(format!("wset-ph-dir-{inst_id}"))
        .header(loc3(loc, "本地照片目录", "本機照片目錄", "Local Photo Folder"))
        .row(
            MacFormRow::new(loc3(loc, "当前相册路径", "目前相簿路徑", "Photo Folder"))
                .subtitle(dir_sub)
                .leading(icon(icon_for_sf_symbol(SfSymbol::Folder), 15.).color(theme.accent_color()))
                .trailing(folder_actions),
        )
        .row(
            MacFormRow::new(loc3(loc, "手动粘贴路径", "手動貼上路徑", "Paste Folder Path"))
                .trailing(row().w(260.).child(inline_input_action_bar(
                    &format!("wset-ph-path-{inst_id}"),
                    s,
                    true,
                    loc3(loc, "粘贴文件夹完整路径…", "貼上資料夾完整路徑…", "Paste folder path…"),
                    loc3(loc, "应用", "套用", "Apply"),
                    theme,
                    move |st, p| {
                        if !p.is_empty() {
                            st.emit(WidgetSettingsWindowAction::SetOption {
                                instance_id: inst_id,
                                key: "photo_dir".to_string(),
                                value: p,
                            });
                        }
                    },
                ))),
        )
        .build(theme);

    let quick_dirs = col()
        .w_full()
        .gap(6.)
        .child(
            text(loc3(loc, "常用系统目录直达", "常用系統目錄直達", "Quick System Folders"))
                .font(TextStyle::new(12., 600.))
                .color(theme.palette().label_secondary)
                .px(4.),
        )
        .child(chip_bar(vec![
            quick_chip(&format!("wset-ph-pic-{inst_id}"), loc3(loc, "图片目录", "圖片目錄", "Pictures"), false, theme, move |st| {
                st.emit(WidgetSettingsWindowAction::SelectKnownPhotoDir { instance_id: inst_id, kind: "pictures".to_string() });
            }),
            quick_chip(&format!("wset-ph-dsk-{inst_id}"), loc3(loc, "桌面", "桌面", "Desktop"), false, theme, move |st| {
                st.emit(WidgetSettingsWindowAction::SelectKnownPhotoDir { instance_id: inst_id, kind: "desktop".to_string() });
            }),
            quick_chip(&format!("wset-ph-dl-{inst_id}"), loc3(loc, "下载", "下載", "Downloads"), false, theme, move |st| {
                st.emit(WidgetSettingsWindowAction::SelectKnownPhotoDir { instance_id: inst_id, kind: "downloads".to_string() });
            }),
        ]));

    let style_form = render_photos_style_form(s, inst_id, interval, show_caption, theme_val, theme, layer);
    vec![folder_form, quick_dirs, style_form]
}

fn render_photos_style_form(
    s: &WidgetSettingsWindowState,
    inst_id: u64,
    interval: &str,
    show_caption: bool,
    theme_val: &str,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> El {
    let loc = s.locale;
    let int_vals = ["30", "180", "600", "0"];
    let int_opts = vec![
        loc3(loc, "30 秒", "30 秒", "30 seconds").to_string(),
        loc3(loc, "3 分钟", "3 分鐘", "3 minutes").to_string(),
        loc3(loc, "10 分钟", "10 分鐘", "10 minutes").to_string(),
        loc3(loc, "仅手动切换", "僅手動切換", "Manual only").to_string(),
    ];
    let int_sel = int_vals.iter().position(|&v| v == interval).unwrap_or(1);

    let theme_vals = ["sunset", "alpine", "forest", "midnight"];
    let theme_opts = vec![
        loc3(loc, "晚霞", "晚霞", "Sunset").to_string(),
        loc3(loc, "雪山", "雪山", "Alpine").to_string(),
        loc3(loc, "森境", "森境", "Forest").to_string(),
        loc3(loc, "极夜", "極夜", "Midnight").to_string(),
    ];
    let theme_sel = theme_vals.iter().position(|&v| v == theme_val).unwrap_or(0);

    MacGroupedForm::new()
        .key(format!("wset-ph-sty-{inst_id}"))
        .header(loc3(loc, "轮播与标题风格", "輪播與標題風格", "Slideshow & Style"))
        .row(
            MacFormRow::new(loc3(loc, "轮播切换周期", "輪播切換週期", "Slideshow Interval"))
                .trailing(popup_button(
                    s,
                    &format!("wset-ph-int-{inst_id}"),
                    int_opts,
                    Some(int_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "interval_secs".to_string(),
                            value: int_vals.get(idx).copied().unwrap_or("180").to_string(),
                        });
                    },
                )),
        )
        .row(switch_option_row(
            &format!("wset-ph-cap-sw-{inst_id}"),
            loc3(loc, "在照片底部显示标题与日期", "在照片底部顯示標題與日期", "Show caption and date overlay"),
            None,
            show_caption,
            inst_id,
            "show_caption",
            theme,
        ))
        .row(
            MacFormRow::new(loc3(loc, "无照片时兜底渐变主题", "無照片時兜底漸層主題", "Fallback Gradient Theme"))
                .trailing(popup_button(
                    s,
                    &format!("wset-ph-thm-{inst_id}"),
                    theme_opts,
                    Some(theme_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "theme".to_string(),
                            value: theme_vals.get(idx).copied().unwrap_or("sunset").to_string(),
                        });
                    },
                )),
        )
        .row(
            MacFormRow::new(loc3(loc, "自定义首图标题", "自訂首圖標題", "Custom Caption"))
                .trailing(row().w(240.).child(inline_input_action_bar(
                    &format!("wset-ph-cap-{inst_id}"),
                    s,
                    false,
                    loc3(loc, "输入回忆卡片标题…", "輸入回憶卡片標題…", "Enter photo caption…"),
                    loc3(loc, "保存", "儲存", "Save"),
                    theme,
                    move |st, cap| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "caption".to_string(),
                            value: cap,
                        });
                    },
                ))),
        )
        .build(theme)
}

fn render_shortcuts_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let preset = setting_or(entry, "preset", "system");

    let vals = ["system", "dev"];
    let opts = vec![
        loc3(loc, "系统日常（Wi-Fi / 蓝牙 / 声音 / 显示）", "系統日常（Wi-Fi / 藍牙 / 聲音 / 顯示）", "System Daily").to_string(),
        loc3(loc, "效率开发（开发者 / 更新 / 应用 / 代理）", "效率開發（開發者 / 更新 / 應用 / 代理）", "Developer Tools").to_string(),
    ];
    let sel = usize::from(preset == "dev");

    let form = MacGroupedForm::new()
        .key(format!("wset-sc-{inst_id}"))
        .header(loc3(loc, "快捷指令预设", "捷徑指令預設", "Shortcut Preset"))
        .row(
            MacFormRow::new(loc3(loc, "按钮预设组", "按鈕預設群組", "Button Group")).trailing(
                popup_button(
                    s,
                    &format!("wset-sc-pre-{inst_id}"),
                    opts,
                    Some(sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "preset".to_string(),
                            value: vals.get(idx).copied().unwrap_or("system").to_string(),
                        });
                    },
                ),
            ),
        )
        .build(theme);

    vec![form]
}

fn render_custom_workshop_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
) -> Vec<El> {
    let loc = s.locale;
    let form = MacGroupedForm::new()
        .key(format!("wset-custom-{}", entry.instance_id))
        .header(loc3(loc, "自定义脚本小组件", "自訂腳本小元件", "Custom Script Widget"))
        .row(
            MacFormRow::new(loc3(loc, "脚本标识", "腳本識別碼", "Widget ID"))
                .subtitle(entry.widget_id.clone()),
        )
        .row(hint_banner_row(
            SfSymbol::Wrench,
            loc3(loc, "由工坊脚本驱动", "由工坊腳本驅動", "Driven by Workshop Script"),
            loc3(
                loc,
                "可在下方调整卡片尺寸、单卡液态玻璃风格或恢复默认配置。",
                "可在下方調整卡片尺寸、單卡液態玻璃風格或回復預設設定。",
                "Adjust card size, Liquid Glass appearance, or reset defaults below.",
            ),
            theme,
        ))
        .build(theme);

    vec![form]
}

use crate::i18n::UiLocale;

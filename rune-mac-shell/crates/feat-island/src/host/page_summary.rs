//! Built-in page summary formatters, plain-text mail reader rendering, and UI-offload action
//! classification for NanoIsland.

use shell_island_core::{
    AiAction, AiAgentStatus, DailyAction, IslandAction, IslandHubSnapshot, MailAction, MailDetail,
    SenseAction, ShelfAction,
};

/// Formats a sanitized plain-text view of a [`MailDetail`] for opening in the OS default reader.
pub(crate) fn format_mail_reader_text(detail: &MailDetail) -> String {
    let mut out = String::with_capacity(512);
    let subject = sanitize_plain_text(&detail.subject);
    let sender = sanitize_plain_text(&detail.sender);
    let received = sanitize_plain_text(&detail.received_text);

    out.push_str("主题: ");
    out.push_str(if subject.is_empty() {
        "(无主题)"
    } else {
        &subject
    });
    out.push('\n');
    out.push_str("发件人: ");
    out.push_str(if sender.is_empty() { "-" } else { &sender });
    out.push('\n');
    out.push_str("时间: ");
    out.push_str(if received.is_empty() { "-" } else { &received });
    out.push_str("\n----------------------------------------\n\n");

    for para in &detail.paragraphs {
        let clean = sanitize_plain_text(para);
        if !clean.is_empty() {
            out.push_str(&clean);
            out.push_str("\n\n");
        }
    }

    if !detail.links.is_empty() {
        out.push_str("----------------------------------------\n链接:\n");
        for (label, url) in &detail.links {
            let clean_label = sanitize_plain_text(label);
            let clean_url = sanitize_plain_text(url);
            if clean_url.is_empty() {
                continue;
            }
            if clean_label.is_empty() {
                out.push_str(&format!("- {clean_url}\n"));
            } else {
                out.push_str(&format!("- {clean_label}: {clean_url}\n"));
            }
        }
    }
    out
}

fn sanitize_plain_text(raw: &str) -> String {
    raw.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&ch| ch == '\n' || ch == '\t' || !ch.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Formats a live concise summary string for detached NanoIsland v2/v3 built-in modules.
pub(crate) fn format_builtin_page_summary(
    widget_id: &str,
    snap: &IslandHubSnapshot,
) -> Option<String> {
    let key = widget_id.trim().to_ascii_lowercase();
    match key.as_str() {
        "__shelf__" => Some(if snap.shelf.files.is_empty() {
            "拖入文件暂存".to_owned()
        } else {
            format!("{} 个暂存文件", snap.shelf.files.len())
        }),
        "__clipboard__" => Some(if snap.shelf.clipboard_items.is_empty() {
            "剪贴板历史就绪".to_owned()
        } else {
            format!("{} 条剪贴板记录", snap.shelf.clipboard_items.len())
        }),
        "__shelf_clip__" => {
            let files = snap.shelf.files.len();
            let clips = snap.shelf.clipboard_items.len();
            Some(if files == 0 && clips == 0 {
                "文件暂存与剪贴板就绪".to_owned()
            } else {
                format!("{files} 个文件 · {clips} 条剪贴板")
            })
        }
        "__mail__" => Some(format_mail_page_summary(snap)),
        "__calendar__" | "__todos__" | "__health__" | "__daily__" => {
            format_daily_page_summary(key.as_str(), snap)
        }
        "__ai_quota__" | "__ai_agents__" | "__ai__" => format_ai_page_summary(key.as_str(), snap),
        "__performance__" | "__devices__" | "__network__" | "network" | "__messages__"
        | "__privacy__" => format_sense_page_summary(key.as_str(), snap),
        _ => None,
    }
}

fn format_mail_page_summary(snap: &IslandHubSnapshot) -> String {
    if let Some(otp) = &snap.mail.active_otp {
        let shown = if otp.masked {
            "••••••"
        } else {
            otp.code.as_str()
        };
        format!("验证码 {shown} · {} 未读", snap.mail.unread_count)
    } else if snap.mail.unread_count > 0 {
        format!("{} 封未读邮件", snap.mail.unread_count)
    } else if snap.mail.connected_accounts > 0 {
        format!("{} 个邮箱已连接 · 暂无未读", snap.mail.connected_accounts)
    } else {
        "收件箱暂无未读".to_owned()
    }
}

fn format_daily_page_summary(key: &str, snap: &IslandHubSnapshot) -> Option<String> {
    match key {
        "__calendar__" => Some(if snap.daily.day_events.is_empty() {
            "今日暂无日程".to_owned()
        } else {
            format!("今日 {} 项日程", snap.daily.day_events.len())
        }),
        "__todos__" => {
            let open_todos = snap.daily.todos.iter().filter(|t| !t.completed).count();
            Some(format!("待办 {open_todos}/{}", snap.daily.todos.len()))
        }
        "__health__" => Some(format!(
            "饮水 {}/{}ml",
            snap.daily.health.water_drank_ml,
            snap.daily.health.water_goal_ml.max(1)
        )),
        "__daily__" => {
            let open_todos = snap.daily.todos.iter().filter(|t| !t.completed).count();
            Some(if snap.daily.health.focus_dnd_active {
                format!(
                    "专注中 · {} 日程 · {open_todos} 待办",
                    snap.daily.day_events.len()
                )
            } else {
                format!(
                    "{} 日程 · {open_todos} 待办 · 饮水 {}ml",
                    snap.daily.day_events.len(),
                    snap.daily.health.water_drank_ml
                )
            })
        }
        _ => None,
    }
}

fn format_ai_page_summary(key: &str, snap: &IslandHubSnapshot) -> Option<String> {
    let active_agents = snap
        .ai
        .agents
        .iter()
        .filter(|a| {
            matches!(
                a.status,
                AiAgentStatus::Thinking | AiAgentStatus::NeedsApproval
            )
        })
        .count();
    match key {
        "__ai_quota__" => Some(if let Some(first) = snap.ai.quotas.first() {
            format!("{} {}", first.label, first.primary_text)
        } else {
            "AI 额度监控就绪".to_owned()
        }),
        "__ai_agents__" => Some(if active_agents > 0 {
            format!("{active_agents} 个智能体运行中")
        } else if !snap.ai.agents.is_empty() {
            format!("{} 个本地智能体", snap.ai.agents.len())
        } else {
            "本地 Agent 监控就绪".to_owned()
        }),
        "__ai__" => Some(if active_agents > 0 {
            format!(
                "{active_agents} 个智能体运行中 · {} 项配额",
                snap.ai.quotas.len()
            )
        } else if let Some(first) = snap.ai.quotas.first() {
            format!("{} {}", first.label, first.primary_text)
        } else if !snap.ai.agents.is_empty() {
            format!("{} 个本地智能体", snap.ai.agents.len())
        } else {
            "AI 配额与智能体就绪".to_owned()
        }),
        _ => None,
    }
}

fn format_sense_page_summary(key: &str, snap: &IslandHubSnapshot) -> Option<String> {
    match key {
        "__performance__" => Some(format!(
            "CPU {:.0}% · 内存 {:.0}% · 端口 {}",
            snap.perf.cpu_percent,
            snap.perf.memory_percent,
            snap.perf.dev_ports.len()
        )),
        "__devices__" => {
            let connected = snap
                .devices
                .wireless_devices
                .iter()
                .filter(|d| d.connected)
                .count();
            Some(format!("{connected} 台无线外设已连接"))
        }
        "__network__" | "network" => {
            let net_tag = if snap.perf.proxy.tun_active {
                snap.perf.proxy.exit_region.as_str()
            } else {
                "直连"
            };
            Some(match snap.perf.proxy.latency_ms {
                Some(ms) => format!("{net_tag} · {ms} ms"),
                None => format!("网络{net_tag}"),
            })
        }
        "__messages__" => {
            let unread_im: u32 = snap.devices.im_unreads.iter().map(|u| u.unread_count).sum();
            Some(if unread_im > 0 {
                format!("{unread_im} 条未读 IM 消息")
            } else {
                "暂无未读 IM 消息".to_owned()
            })
        }
        "__privacy__" => Some(if snap.devices.privacy.any_active() {
            "隐私硬件占用中".to_owned()
        } else {
            "隐私守护中".to_owned()
        }),
        _ => None,
    }
}

/// Returns `true` when `action` performs potentially blocking I/O, network, OCR, or hardware
/// queries and should be offloaded off the UI thread.
pub(crate) fn should_offload_ui_action(action: &IslandAction) -> bool {
    matches!(
        action,
        IslandAction::Daily(DailyAction::RefreshCalendars)
            | IslandAction::Mail(
                MailAction::RefreshAll
                    | MailAction::OpenMessage(_)
                    | MailAction::OpenFullReaderWindow(_)
                    | MailAction::ToggleRead(_)
                    | MailAction::MarkAllRead
                    | MailAction::MoveToTrash(_)
                    | MailAction::RestoreFromTrash(_)
            )
            | IslandAction::Shelf(
                ShelfAction::OcrExtractText { .. }
                    | ShelfAction::PackFilesArchive { .. }
                    | ShelfAction::PinImageToDesktop { .. }
                    | ShelfAction::OpenFile(_)
                    | ShelfAction::RevealInNanoFiles(_)
                    | ShelfAction::SyncToNanoFilesShelf
            )
            | IslandAction::Sense(
                SenseAction::SetPerfSubTab(_)
                    | SenseAction::ReleaseDevPort { .. }
                    | SenseAction::RefreshWireless
                    | SenseAction::RefreshNetworkProxy
            )
            | IslandAction::Ai(AiAction::RefreshAll | AiAction::RefreshAccount(_))
    )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, RwLock};

    use nano_config::NanoIslandPreferences;
    use nano_i18n::{AppUserError, UiLocale};
    use shell_island_shelf::ShelfEcosystemBridge;

    use super::*;
    use crate::host::ecosystem_bridge::{NanoDockShelfBridge, decode_image_rgba};
    use crate::host::live_activity::LiveActivityBus;
    use crate::host::module_hub::IslandModuleHub;

    #[test]
    fn format_mail_reader_text_sanitizes_control_chars_and_includes_links() {
        let detail = MailDetail {
            mail_id: "m1".into(),
            sender: "alice@example.com\0".into(),
            subject: "周会纪要\r\n".into(),
            received_text: "2026-12-22 10:00".into(),
            paragraphs: vec!["第一段\x07内容".into(), "第二段".into()],
            links: vec![("会议链接".into(), "https://example.com/meet".into())],
            otp_code: None,
            has_calendar_invite: false,
        };
        let rendered = format_mail_reader_text(&detail);
        assert!(rendered.contains("主题: 周会纪要"));
        assert!(rendered.contains("发件人: alice@example.com"));
        assert!(rendered.contains("第一段内容"));
        assert!(!rendered.contains('\0'));
        assert!(!rendered.contains('\x07'));
        assert!(rendered.contains("- 会议链接: https://example.com/meet"));
    }

    #[test]
    fn format_builtin_page_summary_covers_all_six_v2_modules() {
        let snap = IslandHubSnapshot::default();
        for id in [
            "__shelf_clip__",
            "__mail__",
            "__daily__",
            "__ai__",
            "__performance__",
            "__devices__",
        ] {
            let summary = format_builtin_page_summary(id, &snap);
            assert!(
                summary.is_some_and(|s| !s.is_empty()),
                "missing summary for {id}"
            );
        }
        assert!(format_builtin_page_summary("unknown_widget", &snap).is_none());
    }

    #[test]
    fn module_hub_alert_routing_and_full_reader_and_piercing_flags_work() {
        let hub = Arc::new(IslandModuleHub::new(true));
        let prefs = NanoIslandPreferences {
            enabled: true,
            enable_mail: true,
            ..Default::default()
        };
        hub.sync_preferences(&prefs);

        let raw = b"From: bot@example.com\r\nSubject: Login Code\r\n\r\nYour verification code is 654321.\r\n";
        let summary = hub
            .mail_service()
            .ingest_raw_message("acc1", "QQ", 42, true, raw)
            .expect("ingested mail");
        let snap = hub.snapshot();
        assert!(snap.active_alert.is_some());
        assert!(hub.has_active_compact_alert());
        assert!(hub.has_piercing_alert());

        assert!(hub.dispatch_action(IslandAction::TriggerAlertAction {
            alert_id: "a-url".into(),
            payload: "HTTPS://example.com/join".into(),
        }));
        assert!(hub.dispatch_action(IslandAction::TriggerAlertAction {
            alert_id: "a-mail".into(),
            payload: format!("open_mail:{}", summary.mail_id),
        }));
        assert_eq!(
            hub.snapshot()
                .mail
                .selected_detail
                .as_ref()
                .map(|d| d.mail_id.as_str()),
            Some(summary.mail_id.as_str())
        );

        hub.dispatch_action_for_ui(IslandAction::Mail(MailAction::OpenFullReaderWindow(
            summary.mail_id.clone(),
        )));
        let reader_path = std::env::temp_dir().join("NanoDock_MailReader.txt");
        let reader_txt = std::fs::read_to_string(&reader_path).expect("reader file created");
        assert!(reader_txt.contains("Login Code"));
        assert!(hub.has_active_compact_alert());
        assert!(!hub.has_piercing_alert());
        assert!(hub.summary_for_builtin_page("__mail__").is_some());

        hub.shutdown();
        assert!(!hub.has_active_compact_alert());
    }

    #[test]
    fn shelf_bridge_errors_localize_across_all_four_locales() {
        let bridge = NanoDockShelfBridge::new(
            Arc::new(RwLock::new(None)),
            Arc::new(LiveActivityBus::new()),
        );
        assert_eq!(
            bridge.open_file("   ").unwrap_err(),
            AppUserError::IslandFilePathEmpty.localize(UiLocale::ZhCn)
        );
        assert_eq!(
            bridge.sync_to_nano_files_shelf(&[]).unwrap_err(),
            AppUserError::IslandShelfEmptyNothingToSync.localize(UiLocale::ZhCn)
        );
        assert_eq!(
            decode_image_rgba("  ", UiLocale::EnUs).unwrap_err(),
            "Image path is empty"
        );
        assert_eq!(
            decode_image_rgba("  ", UiLocale::ZhTw).unwrap_err(),
            "圖片路徑為空"
        );
        assert_eq!(
            AppUserError::IslandShelfSyncedWithClipboard(2).localize(UiLocale::EnUs),
            "Synced 2 item(s) to NanoFiles and copied to clipboard"
        );
        assert_eq!(
            AppUserError::IslandPinImageSuccess.localize(UiLocale::ZhTw),
            "已透過 NanoShot 釘選到桌面"
        );
        assert_eq!(
            AppUserError::IslandPinImageSuccess.localize(UiLocale::ZhHk),
            "已透過 NanoShot 貼圖到桌面"
        );
    }
}

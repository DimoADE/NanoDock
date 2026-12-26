//! NanoIsland v3 Page 9: Full-Duplex Local AI Coding Agents & Approval Center.
//!
//! Surfaces:
//! 1. Blocking interactive approval / question / plan / MCP confirmation cards from
//!    `nanodock-bridge` (Allow / Always / Deny / Terminal) with secret-scrubbed previews;
//! 2. Completed long-running terminal command notices (PowerShell / Bash hooks);
//! 3. Live local Coding Agent sessions (Claude Code, Codex, OpenCode, Cursor, Antigravity,
//!    Windsurf) with 1-click window focus;
//! 4. Toggleable 1-click Hook Installer bar for Claude Code, Codex, OpenCode, PowerShell & Bash.

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, TextStyle, Tx, TxHandler, col, el, icon, row, spacer, text};
use shell_island_core::{
    AgentApprovalCard, AgentApprovalChoice, AgentApprovalKind, AiAction, AiAgentEntry, AiAgentKind,
    AiAgentStatus, IslandAction, TerminalCommandNotice,
};

use shell_ui::brand_icons::render_ai_agent_icon;
use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{press_hub_action, render_quick_config_cta, wheel_scroll_list};
use crate::ui::model::ISLAND_PAGE_AI_AGENTS;

const MAX_VISIBLE_AGENTS: usize = 10;
const MAX_VISIBLE_APPROVALS: usize = 4;
const MAX_VISIBLE_NOTICES: usize = 4;

fn agent_kind_label(kind: AiAgentKind) -> &'static str {
    match kind {
        AiAgentKind::ClaudeCode => "Claude Code",
        AiAgentKind::CodexCli => "Codex",
        AiAgentKind::OpenCode => "OpenCode",
        AiAgentKind::Cursor => "Cursor",
        AiAgentKind::Antigravity => "Antigravity",
        AiAgentKind::Windsurf => "Windsurf",
    }
}

fn agent_status_visual(
    status: AiAgentStatus,
    palette: &IslandPalette,
    locale: UiLocale,
) -> (Color, &'static str) {
    match status {
        AiAgentStatus::Thinking => (
            palette.accent_ai,
            loc4(locale, "思考中", "思考中", "思考中", "Thinking"),
        ),
        AiAgentStatus::NeedsApproval => (
            palette.accent_warning,
            loc4(locale, "待审批", "待核准", "待審批", "Approval"),
        ),
        AiAgentStatus::Completed => (
            palette.accent_privacy_cam,
            loc4(locale, "已完成", "已完成", "已完成", "Done"),
        ),
        AiAgentStatus::Idle => (
            palette.text_muted,
            loc4(locale, "空闲", "閒置", "空閒", "Idle"),
        ),
    }
}

fn press_toggle_hooks_panel() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            state.show_agent_hooks_panel = !state.show_agent_hooks_panel;
            tx.wake_after(Duration::ZERO);
        }
    })
}

fn render_top_bar(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let pending_n = s.hub.ai.pending_approvals.len();
    let total = s.hub.ai.agents.len();
    let active_count = s
        .hub
        .ai
        .agents
        .iter()
        .filter(|a| !matches!(a.status, AiAgentStatus::Idle))
        .count();

    let summary = if pending_n > 0 {
        if locale == UiLocale::EnUs {
            format!("{pending_n} awaiting approval")
        } else {
            format!(
                "{pending_n} {}",
                loc4(locale, "项待审批", "項待核准", "項待審批", "pending")
            )
        }
    } else if total == 0 {
        loc4(
            locale,
            "暂无活跃 Agent",
            "尚無活躍 Agent",
            "暫無活躍 Agent",
            "No active agents",
        )
        .to_owned()
    } else if locale == UiLocale::EnUs {
        format!("{active_count} active · {total} total")
    } else {
        format!(
            "{active_count} {} · {} {total} {}",
            loc4(locale, "运行中", "執行中", "運行中", "active"),
            loc4(locale, "共", "共", "共", ""),
            loc4(locale, "项", "項", "項", "total"),
        )
    };

    let hooks_lbl = loc4(locale, "Hook 接入", "Hook 接入", "Hook 接入", "Hooks");
    let refresh_lbl = loc4(locale, "刷新", "重新整理", "重新整理", "Refresh");

    row()
        .key("island-ai-agents-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text(summary)
                .font(TextStyle::new(10.5, if pending_n > 0 { 660.0 } else { 560.0 }).features("'tnum' 1"))
                .color(if pending_n > 0 {
                    palette.accent_warning
                } else {
                    palette.text_secondary
                })
                .truncate(),
        )
        .child(spacer())
        .child(
            row()
                .key("island-ai-agents-hooks-toggle")
                .role("button")
                .label(hooks_lbl)
                .h(22.0)
                .px(6.5)
                .gap(3.5)
                .radius(7.0)
                .fill(if s.show_agent_hooks_panel {
                    palette.chip_active_bg
                } else {
                    Color::TRANSPARENT
                })
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_toggle_hooks_panel())
                .child(icon(&MacIcon::TERMINAL, 10.5).color(palette.text_secondary))
                .child(
                    text(hooks_lbl)
                        .font(TextStyle::new(10.0, 580.0))
                        .color(palette.text_secondary),
                ),
        )
        .child(
            row()
                .key("island-ai-agents-refresh")
                .role("button")
                .label(refresh_lbl)
                .h(22.0)
                .px(6.0)
                .gap(3.5)
                .radius(7.0)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Ai(AiAction::RefreshAll)))
                .child(icon(&MacIcon::REFRESH, 11.0).color(palette.text_secondary))
                .child(
                    text(refresh_lbl)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(palette.text_secondary),
                ),
        )
}

fn render_hook_chip(
    key: &'static str,
    target: &'static str,
    label: &'static str,
    installed: bool,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let state_txt = if installed {
        loc4(locale, "已接入", "已接入", "已接入", "On")
    } else {
        loc4(locale, "接入", "接入", "接入", "Off")
    };
    row()
        .key(key)
        .role("switch")
        .label(format!("{label} {state_txt}"))
        .h(22.0)
        .px(7.0)
        .gap(4.0)
        .radius(7.0)
        .fill(if installed {
            palette.accent_privacy_cam.alpha(0.18)
        } else {
            palette.pill_button_bg
        })
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(AiAction::ToggleAgentHook {
            target: target.to_owned(),
            enable: !installed,
        })))
        .child(
            el().size(5.0, 5.0)
                .radius(2.5)
                .fill(if installed {
                    palette.accent_privacy_cam
                } else {
                    palette.text_muted
                }),
        )
        .child(
            text(label)
                .font(TextStyle::new(10.0, 600.0))
                .color(if installed {
                    palette.text_primary
                } else {
                    palette.text_secondary
                }),
        )
}

fn render_hooks_panel(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let hs = &s.hub.ai.hook_status;
    let hint = if !hs.last_message.trim().is_empty() {
        hs.last_message.clone()
    } else if !hs.bridge_available {
        loc4(
            locale,
            "未检测到 nanodock-bridge.exe（请与主程序同目录放置）",
            "未偵測到 nanodock-bridge.exe（請與主程式同目錄放置）",
            "未偵測到 nanodock-bridge.exe（請與主程式同目錄放置）",
            "nanodock-bridge.exe not found beside NanoDock",
        )
        .to_owned()
    } else {
        loc4(
            locale,
            "点击一键安装/移除 Coding Agent 审批与 Shell 长命令提醒 Hook",
            "點擊一鍵安裝/移除 Coding Agent 核准與 Shell 長命令提醒 Hook",
            "點擊一鍵安裝/移除 Coding Agent 審批與 Shell 長命令提醒 Hook",
            "Click to install or remove Agent approval & Shell long-command hooks",
        )
        .to_owned()
    };

    col()
        .key("island-ai-hooks-panel")
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(5.0)
        .radius(9.0)
        .fill(palette.card_subtle_bg)
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(render_hook_chip(
                    "island-hook-claude",
                    "claude",
                    "Claude",
                    hs.claude_installed,
                    palette,
                    locale,
                ))
                .child(render_hook_chip(
                    "island-hook-codex",
                    "codex",
                    "Codex",
                    hs.codex_installed,
                    palette,
                    locale,
                ))
                .child(render_hook_chip(
                    "island-hook-opencode",
                    "opencode",
                    "OpenCode",
                    hs.opencode_installed,
                    palette,
                    locale,
                ))
                .child(render_hook_chip(
                    "island-hook-pwsh",
                    "powershell",
                    "PowerShell",
                    hs.powershell_installed,
                    palette,
                    locale,
                ))
                .child(render_hook_chip(
                    "island-hook-bash",
                    "bash",
                    "Bash",
                    hs.bash_installed,
                    palette,
                    locale,
                )),
        )
        .child(
            text(hint)
                .font(TextStyle::new(9.5, 480.0))
                .color(palette.text_muted)
                .truncate(),
        )
}

fn render_approval_choice_btn(
    moment_id: &str,
    choice: &AgentApprovalChoice,
    idx: usize,
    palette: &IslandPalette,
) -> El {
    let (bg, fg) = match choice.tone {
        1 => (palette.accent_privacy_cam.alpha(0.22), palette.accent_privacy_cam),
        2 => (palette.accent_danger.alpha(0.20), palette.accent_danger),
        _ => (palette.pill_button_bg, palette.text_primary),
    };
    el().key(format!("island-approval-choice-{moment_id}-{idx}"))
        .role("button")
        .label(choice.label.clone())
        .h(22.0)
        .px(8.0)
        .radius(6.5)
        .fill(bg)
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(
            AiAction::ResolveApproval {
                moment_id: moment_id.to_owned(),
                decision_id: choice.id.clone(),
            },
        )))
        .child(
            text(&choice.label)
                .font(TextStyle::new(10.0, 640.0))
                .color(fg),
        )
}

fn render_approval_card(
    card: &AgentApprovalCard,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let accent = match card.kind {
        AgentApprovalKind::FailedTurn => palette.accent_danger,
        AgentApprovalKind::Plan => palette.accent_ai,
        _ => palette.accent_warning,
    };
    let header_title = if card.workspace_name.trim().is_empty() {
        format!("{} · {}", agent_kind_label(card.agent), card.tool_name)
    } else {
        format!(
            "{} · {} · {}",
            agent_kind_label(card.agent),
            card.workspace_name.trim(),
            card.tool_name
        )
    };

    let mut actions = row().w_full().gap(5.0).center_y();
    for (c_idx, choice) in card.choices.iter().enumerate() {
        actions = actions.child(render_approval_choice_btn(
            &card.moment_id,
            choice,
            c_idx,
            palette,
        ));
    }
    actions = actions.child(spacer());
    if card.can_focus_terminal {
        let term_lbl = loc4(locale, "终端", "終端", "終端", "Terminal");
        actions = actions.child(
            row()
                .key(format!("island-approval-term-{idx}"))
                .role("button")
                .label(term_lbl)
                .h(22.0)
                .px(6.5)
                .gap(3.0)
                .radius(6.5)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Ai(
                    AiAction::FocusApprovalTerminal(card.moment_id.clone()),
                )))
                .child(icon(&MacIcon::TERMINAL, 10.0).color(palette.text_secondary))
                .child(
                    text(term_lbl)
                        .font(TextStyle::new(9.5, 580.0))
                        .color(palette.text_secondary),
                ),
        );
    }

    let mut box_col = col()
        .key(format!("island-approval-card-{idx}"))
        .w_full()
        .px(7.0)
        .py(7.0)
        .gap(4.0)
        .radius(9.0)
        .fill(palette.card_subtle_bg)
        .border(0.75, accent.alpha(0.45))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(render_ai_agent_icon(card.agent, 16.0, 4.0))
                .child(
                    text(header_title)
                        .font(TextStyle::new(10.0, 620.0))
                        .color(accent)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(
            text(&card.headline)
                .font(TextStyle::new(11.5, 640.0))
                .color(palette.text_primary)
                .truncate(),
        );

    if !card.detail.trim().is_empty() {
        box_col = box_col.child(
            text(&card.detail)
                .font(TextStyle::new(9.5, 500.0))
                .color(palette.text_secondary)
                .truncate(),
        );
    }
    if !card.body_preview.trim().is_empty() {
        let excerpt: String = card.body_preview.lines().take(3).collect::<Vec<_>>().join("\n");
        box_col = box_col.child(
            el().w_full()
                .px(6.0)
                .py(4.0)
                .radius(6.0)
                .fill(palette.pill_button_bg)
                .child(
                    text(excerpt)
                        .font(TextStyle::new(9.5, 480.0))
                        .color(palette.text_secondary)
                        .wrap(),
                ),
        );
    }
    box_col.child(actions)
}

fn format_notice_duration(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h{}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m{}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

fn render_terminal_notice_row(
    notice: &TerminalCommandNotice,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let ok = notice.exit_code == 0;
    let tint = if ok {
        palette.accent_privacy_cam
    } else {
        palette.accent_danger
    };
    let badge = if ok {
        format!("✓ {}", format_notice_duration(notice.duration_secs))
    } else {
        format!(
            "✕ {} ({})",
            format_notice_duration(notice.duration_secs),
            notice.exit_code
        )
    };

    let focus_part = row()
        .key(format!("island-term-notice-focus-{idx}"))
        .role("button")
        .label(format!("{} {}", notice.shell, notice.command))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(5.0)
        .py(4.0)
        .gap(6.0)
        .radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(
            AiAction::FocusAgentWindow(notice.target_hwnd),
        )))
        .child(icon(&MacIcon::TERMINAL, 13.0).color(tint))
        .child(
            text(&notice.command)
                .font(TextStyle::new(10.5, 560.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(badge)
                .font(TextStyle::new(9.5, 620.0).features("'tnum' 1"))
                .color(tint),
        );

    row()
        .key(format!("island-term-notice-{idx}"))
        .w_full()
        .gap(4.0)
        .center_y()
        .child(focus_part)
        .child(
            el().key(format!("island-term-notice-dismiss-{idx}"))
                .role("button")
                .label(loc4(locale, "关闭", "關閉", "關閉", "Dismiss"))
                .size(20.0, 20.0)
                .radius(6.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(press_hub_action(IslandAction::Ai(
                    AiAction::DismissTerminalNotice(notice.notice_id.clone()),
                )))
                .child(icon(&MacIcon::XMARK, 10.5).color(palette.text_muted)),
        )
}

fn render_agent_dismiss_btn(
    session_id: String,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    el().key(format!("island-ai-agent-dismiss-{idx}"))
        .role("button")
        .label(loc4(locale, "清除已完成", "清除已完成", "清除已完成", "Dismiss"))
        .size(22.0, 22.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(
            AiAction::DismissCompletedAgent(session_id),
        )))
        .child(icon(&MacIcon::XMARK, 11.0).color(palette.text_muted))
}

fn render_agent_status_pill(status_color: Color, status_text: &'static str) -> El {
    row()
        .px(6.0)
        .py(1.5)
        .gap(4.0)
        .radius(6.0)
        .fill(status_color.alpha(0.16))
        .center_y()
        .child(el().size(5.0, 5.0).radius(2.5).fill(status_color))
        .child(
            text(status_text)
                .font(TextStyle::new(9.5, 640.0))
                .color(status_color),
        )
}

fn render_agent_row(
    agent: &AiAgentEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let (status_color, status_text) = agent_status_visual(agent.status, palette, locale);
    let kind_name = agent_kind_label(agent.kind);
    let headline = if agent.workspace_name.trim().is_empty() {
        agent.title.clone()
    } else {
        format!("{kind_name} · {}", agent.workspace_name.trim())
    };
    let detail = if agent.status_detail.trim().is_empty() {
        agent.title.clone()
    } else {
        agent.status_detail.clone()
    };

    let focus_row = row()
        .key(format!("island-ai-agent-focus-{idx}"))
        .role("button")
        .label(format!(
            "{} {headline}",
            loc4(locale, "切到窗口", "切回視窗", "切回視窗", "Focus")
        ))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(5.0)
        .py(4.5)
        .gap(8.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(
            AiAction::FocusAgentWindow(agent.target_hwnd),
        )))
        .child(render_ai_agent_icon(agent.kind, 22.0, 6.0))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(headline)
                                .font(TextStyle::new(11.5, 620.0))
                                .color(palette.text_primary)
                                .truncate()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(render_agent_status_pill(status_color, status_text)),
                )
                .child(
                    text(detail)
                        .font(TextStyle::new(10.5, 480.0))
                        .color(palette.text_secondary)
                        .truncate(),
                ),
        );

    let mut card = row()
        .key(format!("island-ai-agent-card-{idx}"))
        .w_full()
        .gap(4.0)
        .center_y()
        .child(focus_row);
    if agent.status == AiAgentStatus::Completed {
        card = card.child(render_agent_dismiss_btn(
            agent.session_id.clone(),
            idx,
            palette,
            locale,
        ));
    }
    card
}

/// Renders the dedicated NanoIsland v3 Local AI Coding Agents & Full-Duplex Approval Center page.
pub fn render_ai_agents_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let approvals = &s.hub.ai.pending_approvals;
    let notices = &s.hub.ai.terminal_notices;
    let agents = &s.hub.ai.agents;
    let empty_all = approvals.is_empty() && notices.is_empty() && agents.is_empty();

    let body = if empty_all {
        col()
            .key("island-ai-agents-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(icon(&MacIcon::TERMINAL, 19.0).color(palette.accent_ai))
            .child(
                text(loc4(
                    locale,
                    "暂未检测到运行中的 Coding Agent",
                    "尚未偵測到執行中的 Coding Agent",
                    "暫未偵測到運行中的 Coding Agent",
                    "No local AI Coding Agents detected",
                ))
                .font(TextStyle::new(12.0, 600.0))
                .color(palette.text_primary),
            )
            .child(
                text(loc4(
                    locale,
                    "点击下方快捷配置开启全双工审批与长命令提醒",
                    "點擊下方快捷設定開啟全雙工核准與長命令提醒",
                    "點擊下方快捷設定開啟全雙工審批與長命令提醒",
                    "Configure full-duplex approvals & long-command hooks below",
                ))
                .font(TextStyle::new(10.0, 480.0))
                .color(palette.text_muted),
            )
            .child(render_quick_config_cta(
                "island-ai-agents-setup-btn",
                loc4(locale, "去配置 Agent", "前往設定 Agent", "去設定 Agent", "Configure Agents"),
                ISLAND_PAGE_AI_AGENTS,
                palette.accent_ai,
                palette,
            ))
    } else {
        let mut list = col().key("island-ai-agents-list").w_full().gap(5.0);
        for (idx, card) in approvals.iter().take(MAX_VISIBLE_APPROVALS).enumerate() {
            list = list.child(render_approval_card(card, idx, palette, locale));
        }
        for (idx, notice) in notices.iter().take(MAX_VISIBLE_NOTICES).enumerate() {
            list = list.child(render_terminal_notice_row(notice, idx, palette, locale));
        }
        for (idx, agent) in agents.iter().take(MAX_VISIBLE_AGENTS).enumerate() {
            if idx > 0 || !approvals.is_empty() || !notices.is_empty() {
                list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.6)));
            }
            list = list.child(render_agent_row(agent, idx, palette, locale));
        }
        col()
            .key("island-ai-agents-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-ai-agents-scroll"))
            .child(list)
    };

    let mut root = col()
        .key("island-page-ai-agents")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_top_bar(s, palette, locale));
    if s.show_agent_hooks_panel {
        root = root.child(render_hooks_panel(s, palette, locale));
    }
    root.child(body)
}

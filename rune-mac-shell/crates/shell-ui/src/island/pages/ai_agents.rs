//! NanoIsland v3 Page 9: Dedicated Local AI Coding Agent Board Island.
//!
//! Monitors Claude Code, Codex CLI, Cursor, Antigravity & Windsurf sessions with 1-click focus
//! and crisp vector brand icons.

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{AiAction, AiAgentEntry, AiAgentKind, AiAgentStatus, IslandAction};

use crate::brand_icons::render_ai_agent_icon;
use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::press_hub_action;

const MAX_VISIBLE_AGENTS: usize = 12;

fn agent_kind_label(kind: AiAgentKind) -> &'static str {
    match kind {
        AiAgentKind::ClaudeCode => "Claude Code",
        AiAgentKind::CodexCli => "Codex",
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

fn render_top_bar(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let total = s.hub.ai.agents.len();
    let active_count = s
        .hub
        .ai
        .agents
        .iter()
        .filter(|a| !matches!(a.status, AiAgentStatus::Idle))
        .count();
    let summary = if total == 0 {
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
    let refresh_lbl = loc4(locale, "刷新", "重新整理", "重新整理", "Refresh");

    row()
        .key("island-ai-agents-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text(summary)
                .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
                .color(palette.text_secondary)
                .truncate(),
        )
        .child(spacer())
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

/// Renders the dedicated NanoIsland v3 Local AI Coding Agents Board page.
pub fn render_ai_agents_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let agents = &s.hub.ai.agents;
    let body = if agents.is_empty() {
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
                    "自动感知 Claude Code / Codex / Cursor / Antigravity / Windsurf",
                    "自動偵測 Claude Code / Codex / Cursor / Antigravity / Windsurf",
                    "自動偵測 Claude Code / Codex / Cursor / Antigravity / Windsurf",
                    "Watches Claude Code, Codex, Cursor, Antigravity & Windsurf",
                ))
                .font(TextStyle::new(10.0, 480.0))
                .color(palette.text_muted),
            )
    } else {
        let mut list = col().key("island-ai-agents-list").w_full().gap(4.0);
        for (idx, agent) in agents.iter().take(MAX_VISIBLE_AGENTS).enumerate() {
            if idx > 0 {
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
            .child(list)
    };

    col()
        .key("island-page-ai-agents")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_top_bar(s, palette, locale))
        .child(body)
}

//! NanoIsland v2 Page: AI Quota Monitor (13+ providers) & Local AI Coding Agent Hub.
//!
//! Pure declarative Rune UI (zero inline RGBA, Gate 20 compliant).

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Spring, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    AiAction, AiAgentEntry, AiAgentKind, AiAgentStatus, AiQuotaEntry, IslandAction,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::island::state::NanoIslandState;

const MAX_VISIBLE_QUOTAS: usize = 4;
const MAX_VISIBLE_AGENTS: usize = 3;

#[inline]
fn is_en(locale: UiLocale) -> bool {
    matches!(locale, UiLocale::EnUs)
}

#[inline]
fn unit_ratio(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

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
    en: bool,
) -> (Color, &'static str) {
    match status {
        AiAgentStatus::Thinking => (palette.accent_ai, if en { "Thinking" } else { "思考中" }),
        AiAgentStatus::NeedsApproval => (
            palette.accent_warning,
            if en { "Approval" } else { "待审批" },
        ),
        AiAgentStatus::Completed => (
            palette.accent_privacy_cam,
            if en { "Done" } else { "已完成" },
        ),
        AiAgentStatus::Idle => (palette.text_muted, if en { "Idle" } else { "空闲" }),
    }
}

fn render_progress_bar(
    key: String,
    ratio_01: f32,
    fill_color: Color,
    track_color: Color,
) -> El {
    let ratio = unit_ratio(ratio_01);
    let mut track = row()
        .key(key)
        .w_full()
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(track_color);

    if ratio >= 0.999 {
        track = track.child(
            el().grow(1.0).h(4.0).radius(2.0).fill(fill_color).motion(Spring::NONE),
        );
    } else if ratio > 0.005 {
        track = track
            .child(el().grow(ratio).h(4.0).radius(2.0).fill(fill_color).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(4.0));
    }
    track
}

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    target_tab: u8,
    active: bool,
    badge: Option<(String, Color)>,
    palette: &IslandPalette,
) -> El {
    let mut chip = row()
        .key(key)
        .role("tab")
        .label(label)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .radius(11.0)
        .fill(if active { palette.chip_active_bg } else { palette.card_subtle_bg })
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Ai(AiAction::SetSubTab(target_tab)));
            tx.wake_after(Duration::ZERO);
        })
        .child(
            text(label)
                .font(TextStyle::new(11.0, if active { 640.0 } else { 520.0 }))
                .color(if active { palette.text_primary } else { palette.text_secondary }),
        );

    if let Some((count_str, dot_color)) = badge {
        chip = chip.child(
            row()
                .gap(3.0)
                .center_y()
                .child(el().size(5.0, 5.0).radius(2.5).fill(dot_color))
                .child(
                    text(count_str)
                        .font(TextStyle::new(10.5, 620.0).features("'tnum' 1"))
                        .color(dot_color),
                ),
        );
    }
    chip
}

fn render_refresh_btn(refreshing: bool, palette: &IslandPalette, en: bool) -> El {
    let label = if refreshing {
        if en { "Syncing" } else { "刷新中" }
    } else if en {
        "Refresh"
    } else {
        "刷新"
    };
    let fg = if refreshing { palette.accent_ai } else { palette.text_secondary };

    row()
        .key("island-ai-refresh-btn")
        .role("button")
        .label(label)
        .h(22.0)
        .px(7.0)
        .gap(4.0)
        .radius(11.0)
        .fill(if refreshing { palette.accent_ai.alpha(0.18) } else { palette.pill_button_bg })
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Ai(AiAction::RefreshAll));
            tx.wake_after(Duration::ZERO);
        })
        .child(icon(&MacIcon::REFRESH, 11.5).color(fg))
        .child(text(label).font(TextStyle::new(10.5, 560.0)).color(fg))
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let subtab = s.hub.ai.active_subtab;
    let active_agents = s
        .hub
        .ai
        .agents
        .iter()
        .filter(|a| matches!(a.status, AiAgentStatus::Thinking | AiAgentStatus::NeedsApproval))
        .count();
    let badge = if active_agents > 0 {
        let urgent = s.hub.ai.agents.iter().any(|a| a.status == AiAgentStatus::NeedsApproval);
        let color = if urgent { palette.accent_warning } else { palette.accent_ai };
        Some((active_agents.to_string(), color))
    } else {
        None
    };

    row()
        .key("island-ai-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(render_subtab_chip(
            "island-ai-tab-quota",
            if en { "AI Quotas" } else { "AI 额度" },
            0,
            subtab == 0,
            None,
            palette,
        ))
        .child(render_subtab_chip(
            "island-ai-tab-agents",
            if en { "Agents" } else { "Agent 状态" },
            1,
            subtab == 1,
            badge,
            palette,
        ))
        .child(spacer())
        .child(render_refresh_btn(s.hub.ai.refreshing, palette, en))
}

fn render_quota_header(
    entry: &AiQuotaEntry,
    idx: usize,
    compact: bool,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let accent = island_rgb_color(entry.accent_rgb, 0.95);
    let provider_name = entry.provider.display_name();
    let title = if entry.label.trim().is_empty() {
        provider_name.to_owned()
    } else {
        entry.label.trim().to_owned()
    };
    let account_id = entry.account_id.clone();
    let pinned = entry.pin_on_resident_bar;
    let pin_label = if pinned {
        if en { "Unpin from bar" } else { "取消常驻栏置顶" }
    } else if en {
        "Pin to bar"
    } else {
        "置顶到常驻栏"
    };

    let mut top = row()
        .w_full()
        .gap(5.0)
        .center_y()
        .child(el().size(6.0, 6.0).radius(3.0).fill(accent))
        .child(
            text(title.clone())
                .font(TextStyle::new(11.5, 630.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if !compact && !title.eq_ignore_ascii_case(provider_name) {
        top = top.child(
            text(provider_name).font(TextStyle::new(10.5, 500.0)).color(palette.text_muted),
        );
    }

    top.child(
        el().key(format!("island-ai-pin-{idx}"))
            .role("button")
            .label(pin_label)
            .size(20.0, 20.0)
            .radius(6.0)
            .fill(if pinned { accent.alpha(0.22) } else { palette.pill_button_bg })
            .hover(palette.pill_button_hover)
            .center()
            .hit()
            .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                state.dispatch_hub_action(IslandAction::Ai(AiAction::ToggleResidentPin(
                    account_id.clone(),
                )));
                tx.wake_after(Duration::ZERO);
            })
            .child(icon(&MacIcon::PIN_TACK, 11.0).color(if pinned {
                accent
            } else {
                palette.text_muted
            })),
    )
}

fn render_quota_card(
    entry: &AiQuotaEntry,
    idx: usize,
    compact: bool,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let accent = island_rgb_color(entry.accent_rgb, 0.95);
    let border_color = if entry.healthy {
        accent.alpha(0.28)
    } else {
        palette.accent_danger.alpha(0.52)
    };
    let mut card = col()
        .key(format!("island-ai-quota-card-{idx}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .py(if compact { 5.0 } else { 7.0 })
        .gap(if compact { 3.0 } else { 4.0 })
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, border_color)
        .child(render_quota_header(entry, idx, compact, palette, en));

    if let Some(ratio) = entry.primary_remaining_01 {
        let bar_fill = if entry.healthy { accent } else { palette.accent_danger };
        card = card.child(render_progress_bar(
            format!("island-ai-quota-bar-{idx}"),
            ratio,
            bar_fill,
            palette.progress_track,
        ));
    }

    card = card.child(
        row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(
                text(entry.primary_text.clone())
                    .font(TextStyle::new(11.0, 620.0).features("'tnum' 1"))
                    .color(palette.text_primary)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                text(entry.reset_countdown_text.clone())
                    .font(TextStyle::new(10.5, 500.0).features("'tnum' 1"))
                    .color(palette.text_muted),
            ),
    );

    if let Some(err) = entry.error_hint.as_deref().filter(|s| !s.trim().is_empty()) {
        card = card.child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(icon(&MacIcon::EXCLAMATION_TRIANGLE, 11.0).color(palette.accent_danger))
                .child(
                    text(err.to_owned())
                        .font(TextStyle::new(10.5, 540.0))
                        .color(palette.accent_danger)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                ),
        );
    } else if !entry.secondary_text.trim().is_empty() {
        card = card.child(
            text(entry.secondary_text.clone())
                .font(TextStyle::new(10.5, 480.0).features("'tnum' 1"))
                .color(palette.text_secondary)
                .truncate(),
        );
    }
    card
}

fn render_quotas_tab(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let quotas = &s.hub.ai.quotas;
    if quotas.is_empty() {
        return col()
            .key("island-ai-quotas-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(
                el().size(32.0, 32.0)
                    .radius(16.0)
                    .fill(palette.accent_ai.alpha(0.18))
                    .center()
                    .child(icon(&MacIcon::SPARKLES_AI, 16.0).color(palette.accent_ai)),
            )
            .child(
                text(if en { "No AI quota accounts yet" } else { "暂未接入 AI 额度账号" })
                    .font(TextStyle::new(12.0, 600.0))
                    .color(palette.text_primary),
            )
            .child(
                text(if en {
                    "Supports Claude, Codex, Gemini, DeepSeek & relays"
                } else {
                    "支持 Claude / Codex / Gemini / DeepSeek 等 13+ 平台"
                })
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
            );
    }

    let visible: Vec<&AiQuotaEntry> = quotas.iter().take(MAX_VISIBLE_QUOTAS).collect();
    if visible.len() <= 2 {
        let mut list = col().key("island-ai-quotas-list").w_full().grow(1.0).gap(6.0);
        for (idx, entry) in visible.into_iter().enumerate() {
            list = list.child(render_quota_card(entry, idx, false, palette, en));
        }
        return list;
    }

    let mut top_row = row().w_full().grow(1.0).gap(6.0);
    let mut bot_row = row().w_full().grow(1.0).gap(6.0);
    for (idx, entry) in visible.into_iter().enumerate() {
        let card = render_quota_card(entry, idx, true, palette, en);
        if idx < 2 {
            top_row = top_row.child(card);
        } else {
            bot_row = bot_row.child(card);
        }
    }
    col().key("island-ai-quotas-grid").w_full().grow(1.0).gap(6.0).child(top_row).child(bot_row)
}

fn render_agent_actions(
    agent: &AiAgentEntry,
    idx: usize,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let mut actions = row().gap(4.0).center_y();
    if agent.status == AiAgentStatus::Completed {
        let session_id = agent.session_id.clone();
        actions = actions.child(
            el().key(format!("island-ai-agent-dismiss-{idx}"))
                .role("button")
                .label(if en { "Dismiss" } else { "清除已完成" })
                .size(22.0, 22.0)
                .radius(7.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Ai(AiAction::DismissCompletedAgent(
                        session_id.clone(),
                    )));
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::XMARK, 11.0).color(palette.text_muted)),
        );
    }

    if agent.target_hwnd != 0 {
        let hwnd = agent.target_hwnd;
        let focus_text = if en { "Focus" } else { "切回窗口" };
        actions = actions.child(
            row()
                .key(format!("island-ai-agent-focus-{idx}"))
                .role("button")
                .label(focus_text)
                .h(22.0)
                .px(7.0)
                .gap(3.0)
                .radius(8.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center_y()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Ai(AiAction::FocusAgentWindow(hwnd)));
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::DETACH_FLOAT, 11.0).color(palette.text_primary))
                .child(text(focus_text).font(TextStyle::new(10.5, 580.0)).color(palette.text_primary)),
        );
    }
    actions
}

fn render_agent_card(
    agent: &AiAgentEntry,
    idx: usize,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let (status_color, status_text) = agent_status_visual(agent.status, palette, en);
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

    let pulse_dot = el()
        .size(14.0, 14.0)
        .radius(7.0)
        .fill(status_color.alpha(0.22))
        .center()
        .child(el().size(6.0, 6.0).radius(3.0).fill(status_color));

    let status_pill = el().px(6.0).py(1.5).radius(7.0).fill(status_color.alpha(0.18)).child(
        text(status_text).font(TextStyle::new(10.5, 620.0)).color(status_color),
    );

    let info = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(
                    text(headline)
                        .font(TextStyle::new(11.5, 630.0))
                        .color(palette.text_primary)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(status_pill),
        )
        .child(
            text(detail)
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_secondary)
                .truncate(),
        );

    row()
        .key(format!("island-ai-agent-card-{idx}"))
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(7.0)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, status_color.alpha(0.30))
        .center_y()
        .child(pulse_dot)
        .child(info)
        .child(render_agent_actions(agent, idx, palette, en))
}

fn render_agents_tab(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let agents = &s.hub.ai.agents;
    if agents.is_empty() {
        return col()
            .key("island-ai-agents-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(
                el().size(32.0, 32.0)
                    .radius(16.0)
                    .fill(palette.accent_ai.alpha(0.18))
                    .center()
                    .child(icon(&MacIcon::TERMINAL, 15.0).color(palette.accent_ai)),
            )
            .child(
                text(if en {
                    "No local AI Coding Agents detected"
                } else {
                    "暂未检测到运行中的 AI Coding Agent"
                })
                .font(TextStyle::new(12.0, 600.0))
                .color(palette.text_primary),
            )
            .child(
                text(if en {
                    "Watches Claude Code, Codex, Cursor, Antigravity & Windsurf"
                } else {
                    "自动感知 Claude Code / Codex / Cursor / Antigravity / Windsurf"
                })
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
            );
    }

    let mut list = col().key("island-ai-agents-list").w_full().grow(1.0).gap(5.0);
    for (idx, agent) in agents.iter().take(MAX_VISIBLE_AGENTS).enumerate() {
        list = list.child(render_agent_card(agent, idx, palette, en));
    }
    list
}

/// Renders the NanoIsland v2 AI Quota & Local AI Coding Agent Hub page.
pub fn render_ai_hub_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let en = is_en(s.locale);
    let body = if s.hub.ai.active_subtab == 1 {
        render_agents_tab(s, palette, en)
    } else {
        render_quotas_tab(s, palette, en)
    };

    col()
        .key("island-page-ai-hub")
        .w_full()
        .h_full()
        .grow(1.0)
        .gap(7.0)
        .child(render_header(s, palette, en))
        .child(body)
}

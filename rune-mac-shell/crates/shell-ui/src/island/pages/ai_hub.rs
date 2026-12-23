//! NanoIsland v2 Page: AI Quota Monitor (13+ providers) & Local AI Coding Agent Hub.
//!
//! Content-first borderless minimalism — pure declarative Rune UI (zero inline RGBA, Gate 20).

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, Spring, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{
    AiAction, AiAgentEntry, AiAgentKind, AiAgentStatus, AiQuotaBar, AiQuotaEntry, IslandAction,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::press_hub_action;

const MAX_VISIBLE_QUOTAS: usize = 12;
const MAX_VISIBLE_AGENTS: usize = 10;

#[inline]
fn unit_ratio(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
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

fn render_divider(palette: &IslandPalette) -> El {
    el().w_full().h(0.75).fill(palette.divider)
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
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(track_color);

    if ratio >= 0.999 {
        track = track.child(
            el().grow(1.0).h(3.5).radius(1.75).fill(fill_color).motion(Spring::NONE),
        );
    } else if ratio > 0.005 {
        track = track
            .child(el().grow(ratio).h(3.5).radius(1.75).fill(fill_color).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(3.5));
    }
    track
}

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    target_tab: u8,
    active: bool,
    palette: &IslandPalette,
) -> El {
    let label_row = row().gap(4.0).center_y().child(
        text(label)
            .font(TextStyle::new(11.0, if active { 650.0 } else { 500.0 }))
            .color(if active { palette.text_primary } else { palette.text_secondary }),
    );

    let indicator = if active {
        el().w(14.0).h(2.0).radius(1.0).fill(palette.accent_ai)
    } else {
        el().w(14.0).h(2.0)
    };

    col()
        .key(key)
        .role("tab")
        .label(label)
        .h(24.0)
        .px(6.0)
        .gap(2.0)
        .radius(7.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(AiAction::SetSubTab(target_tab))))
        .child(label_row)
        .child(indicator)
}

fn render_refresh_btn(refreshing: bool, palette: &IslandPalette, locale: UiLocale) -> El {
    let label = if refreshing {
        loc4(locale, "刷新中", "同步中", "同步中", "Syncing")
    } else {
        loc4(locale, "刷新", "重新整理", "重新整理", "Refresh")
    };
    let fg = if refreshing { palette.accent_ai } else { palette.text_secondary };

    row()
        .key("island-ai-refresh-btn")
        .role("button")
        .label(label)
        .h(22.0)
        .px(6.0)
        .gap(4.0)
        .radius(7.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(AiAction::RefreshAll)))
        .child(icon(&MacIcon::REFRESH, 11.5).color(fg))
        .child(text(label).font(TextStyle::new(10.5, 560.0)).color(fg))
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let subtab = s.hub.ai.active_subtab;

    row()
        .key("island-ai-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(render_subtab_chip(
            "island-ai-tab-quota",
            loc4(locale, "额度与 Token", "額度與 Token", "額度與 Token", "Quotas & Tokens"),
            0,
            subtab == 0,
            palette,
        ))
        .child(render_subtab_chip(
            "island-ai-tab-agents",
            loc4(locale, "Agent 看板", "Agent 看板", "Agent 看板", "Agents"),
            1,
            subtab == 1,
            palette,
        ))
        .child(spacer())
        .child(render_refresh_btn(s.hub.ai.refreshing, palette, locale))
}

fn render_quota_header(
    entry: &AiQuotaEntry,
    idx: usize,
    compact: bool,
    palette: &IslandPalette,
    locale: UiLocale,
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
        loc4(
            locale,
            "取消常驻栏置顶",
            "取消常駐列釘選",
            "取消常駐欄置頂",
            "Unpin from bar",
        )
    } else {
        loc4(locale, "置顶到常驻栏", "釘選至常駐列", "置頂至常駐欄", "Pin to bar")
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
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(press_hub_action(IslandAction::Ai(AiAction::ToggleResidentPin(account_id))))
            .child(icon(&MacIcon::PIN_TACK, 11.5).color(if pinned {
                accent
            } else {
                palette.text_muted
            })),
    )
}

fn render_quota_bar_cell(
    bar: &AiQuotaBar,
    entry_idx: usize,
    bar_idx: usize,
    default_accent: Color,
    healthy: bool,
    palette: &IslandPalette,
) -> El {
    let fill = if !healthy {
        palette.accent_danger
    } else if let Some(rgb) = bar.accent_rgb {
        island_rgb_color(rgb, 0.95)
    } else {
        default_accent
    };

    let mut cell = col()
        .key(format!("island-ai-quota-bar-cell-{entry_idx}-{bar_idx}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    text(bar.label.clone())
                        .font(TextStyle::new(10.5, 580.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(bar.percent_text.clone())
                        .font(TextStyle::new(10.5, 640.0).features("'tnum' 1"))
                        .color(if healthy { palette.text_primary } else { palette.accent_danger }),
                ),
        )
        .child(render_progress_bar(
            format!("island-ai-quota-subbar-{entry_idx}-{bar_idx}"),
            bar.remaining_01,
            fill,
            palette.progress_track,
        ));

    if !bar.reset_countdown_text.trim().is_empty() {
        cell = cell.child(
            text(bar.reset_countdown_text.clone())
                .font(TextStyle::new(9.5, 480.0).features("'tnum' 1"))
                .color(palette.text_muted)
                .truncate(),
        );
    }
    cell
}

fn render_quota_item(
    entry: &AiQuotaEntry,
    idx: usize,
    compact: bool,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let accent = island_rgb_color(entry.accent_rgb, 0.95);
    let mut item = col()
        .key(format!("island-ai-quota-card-{idx}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(2.0)
        .py(if compact { 2.5 } else { 4.0 })
        .gap(if compact { 3.0 } else { 5.0 })
        .child(render_quota_header(entry, idx, compact, palette, locale));

    if !entry.quota_bars.is_empty() {
        let mut bars_grid = col()
            .key(format!("island-ai-quota-bars-grid-{idx}"))
            .w_full()
            .gap(7.0);
        for (row_idx, pair) in entry.quota_bars.chunks(2).enumerate() {
            let mut line = row()
                .key(format!("island-ai-quota-bars-row-{idx}-{row_idx}"))
                .w_full()
                .gap(12.0);
            for (col_idx, bar) in pair.iter().enumerate() {
                let bar_idx = row_idx * 2 + col_idx;
                line = line.child(render_quota_bar_cell(
                    bar,
                    idx,
                    bar_idx,
                    accent,
                    entry.healthy,
                    palette,
                ));
            }
            if pair.len() == 1 {
                line = line.child(el().grow(1.0).shrink().min_w(0.0));
            }
            bars_grid = bars_grid.child(line);
        }
        item = item.child(bars_grid);

        if let Some(err) = entry.error_hint.as_deref().filter(|s| !s.trim().is_empty()) {
            item = item.child(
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
        }
        return item;
    }

    if let Some(ratio) = entry.primary_remaining_01 {
        let bar_fill = if entry.healthy { accent } else { palette.accent_danger };
        item = item.child(render_progress_bar(
            format!("island-ai-quota-bar-{idx}"),
            ratio,
            bar_fill,
            palette.progress_track,
        ));
    }

    item = item.child(
        row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(
                text(entry.primary_text.clone())
                    .font(TextStyle::new(11.0, 620.0).features("'tnum' 1"))
                    .color(if entry.healthy { palette.text_primary } else { palette.accent_danger })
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
        item = item.child(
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
        item = item.child(
            text(entry.secondary_text.clone())
                .font(TextStyle::new(10.5, 480.0).features("'tnum' 1"))
                .color(palette.text_secondary)
                .truncate(),
        );
    }
    item
}

fn render_quotas_tab(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let quotas = &s.hub.ai.quotas;
    if quotas.is_empty() {
        return col()
            .key("island-ai-quotas-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(icon(&MacIcon::SPARKLES_AI, 20.0).color(palette.accent_ai))
            .child(
                text(loc4(
                    locale,
                    "暂未接入 AI 额度账号",
                    "尚未接入 AI 額度帳號",
                    "暫未接入 AI 額度帳戶",
                    "No AI quota accounts yet",
                ))
                .font(TextStyle::new(12.0, 600.0))
                .color(palette.text_primary),
            )
            .child(
                text(loc4(
                    locale,
                    "支持 Claude / Codex / Gemini / DeepSeek 等 13+ 平台",
                    "支援 Claude / Codex / Gemini / DeepSeek 等 13+ 平台",
                    "支援 Claude / Codex / Gemini / DeepSeek 等 13+ 平台",
                    "Supports Claude, Codex, Gemini, DeepSeek & relays",
                ))
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
            );
    }

    let visible: Vec<&AiQuotaEntry> = quotas.iter().take(MAX_VISIBLE_QUOTAS).collect();
    if visible.len() <= 2 {
        let mut list = col()
            .key("island-ai-quotas-list")
            .w_full()
            .grow(1.0)
            .gap(6.0);
        for (idx, entry) in visible.into_iter().enumerate() {
            if idx > 0 {
                list = list.child(render_divider(palette));
            }
            list = list.child(render_quota_item(entry, idx, false, palette, locale));
        }
        return list;
    }

    let mut grid = col().key("island-ai-quotas-grid").w_full().gap(6.0);
    let mut has_rows = false;
    let mut pending_single: Option<(usize, &AiQuotaEntry)> = None;

    for (idx, entry) in visible.into_iter().enumerate() {
        if !entry.quota_bars.is_empty() {
            if let Some((p_idx, p_entry)) = pending_single.take() {
                if has_rows {
                    grid = grid.child(render_divider(palette));
                }
                let line = row()
                    .w_full()
                    .gap(14.0)
                    .child(render_quota_item(p_entry, p_idx, true, palette, locale))
                    .child(el().grow(1.0).shrink().min_w(0.0));
                grid = grid.child(line);
                has_rows = true;
            }
            if has_rows {
                grid = grid.child(render_divider(palette));
            }
            grid = grid.child(render_quota_item(entry, idx, false, palette, locale));
            has_rows = true;
        } else if let Some((p_idx, p_entry)) = pending_single.take() {
            if has_rows {
                grid = grid.child(render_divider(palette));
            }
            let line = row()
                .w_full()
                .gap(14.0)
                .child(render_quota_item(p_entry, p_idx, true, palette, locale))
                .child(render_quota_item(entry, idx, true, palette, locale));
            grid = grid.child(line);
            has_rows = true;
        } else {
            pending_single = Some((idx, entry));
        }
    }

    if let Some((p_idx, p_entry)) = pending_single {
        if has_rows {
            grid = grid.child(render_divider(palette));
        }
        let line = row()
            .w_full()
            .gap(14.0)
            .child(render_quota_item(p_entry, p_idx, true, palette, locale))
            .child(el().grow(1.0).shrink().min_w(0.0));
        grid = grid.child(line);
    }
    grid
}

fn render_agent_dismiss_btn(
    agent: &AiAgentEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let session_id = agent.session_id.clone();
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
        .child(icon(&MacIcon::XMARK, 11.5).color(palette.text_muted))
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

    let info = col()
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
                .child(
                    text(status_text).font(TextStyle::new(10.5, 620.0)).color(status_color),
                ),
        )
        .child(
            text(detail)
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_secondary)
                .truncate(),
        );

    let mut card = row()
        .key(format!("island-ai-agent-card-{idx}"))
        .w_full()
        .px(4.0)
        .py(5.0)
        .gap(8.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(el().size(7.0, 7.0).radius(3.5).fill(status_color))
        .child(info);

    if agent.status == AiAgentStatus::Completed {
        card = card.child(render_agent_dismiss_btn(agent, idx, palette, locale));
    }
    card
}

fn render_agents_tab(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let agents = &s.hub.ai.agents;
    if agents.is_empty() {
        return col()
            .key("island-ai-agents-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(icon(&MacIcon::TERMINAL, 19.0).color(palette.accent_ai))
            .child(
                text(loc4(
                    locale,
                    "暂未检测到运行中的 AI Coding Agent",
                    "尚未偵測到執行中的 AI Coding Agent",
                    "暫未偵測到運行中的 AI Coding Agent",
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
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
            );
    }

    let mut list = col().key("island-ai-agents-list").w_full().gap(4.0);
    for (idx, agent) in agents.iter().take(MAX_VISIBLE_AGENTS).enumerate() {
        if idx > 0 {
            list = list.child(render_divider(palette));
        }
        list = list.child(render_agent_row(agent, idx, palette, locale));
    }
    list
}

/// Renders the NanoIsland v2 AI Quota & Local AI Coding Agent Hub page.
pub fn render_ai_hub_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let body = if s.hub.ai.active_subtab == 1 {
        render_agents_tab(s, palette, locale)
    } else {
        render_quotas_tab(s, palette, locale)
    };
    let scroll_body = col()
        .key(format!("island-ai-scroll-{}", s.hub.ai.active_subtab))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body);

    col()
        .key("island-page-ai-hub")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_header(s, palette, locale))
        .child(scroll_body)
}

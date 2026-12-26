//! NanoIsland v3 Page 8: Dedicated AI Quota Monitor Island (unified vertical quota list).
//!
//! Pure declarative Rune UI displaying all configured/discovered AI subscriptions side-by-side
//! in a compact scrollable list with crisp vector brand icons and core quota metrics only.

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, Spring, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{AiAction, AiQuotaBar, AiQuotaEntry, IslandAction};

use shell_ui::brand_icons::render_ai_provider_icon;
use shell_ui::colors::{IslandPalette, island_rgb_color};
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{press_hub_action, render_quick_config_cta, wheel_scroll_list};
use crate::ui::model::ISLAND_PAGE_AI_QUOTA;

#[inline]
fn unit_ratio(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Returns `true` when `entry` represents a local AI Agent / subscription whose client or cache
/// was not found on this machine and therefore should stay hidden from the AI Quota island.
pub(crate) fn is_unfound_agent_quota(entry: &AiQuotaEntry) -> bool {
    if entry.healthy || entry.primary_remaining_01.is_some() || !entry.quota_bars.is_empty() {
        return false;
    }
    let primary = entry.primary_text.trim();
    let hint = entry.error_hint.as_deref().unwrap_or("").trim();
    let combined = format!("{primary} {hint}").to_ascii_lowercase();
    if entry.account_id.starts_with("auto:") {
        return true;
    }
    const UNFOUND_TERMS: &[&str] = &[
        "未检测到本地缓存",
        "未检测到",
        "未找到本机",
        "未找到",
        "未登录 / 未配置",
        "not found",
        "missing local",
    ];
    UNFOUND_TERMS.iter().any(|term| combined.contains(term))
}

fn is_non_quota_noise(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    const NOISE_TERMS: &[&str] = &[
        "token",
        "会话",
        "會話",
        "消息",
        "项目",
        "項目",
        "模型",
        "本地统计",
        "本地統計",
        "session",
        "message",
    ];
    NOISE_TERMS.iter().any(|term| lower.contains(term))
}

fn extract_core_metric_text(entry: &AiQuotaEntry) -> String {
    if !entry.healthy {
        let primary = entry.primary_text.trim();
        return if !primary.is_empty() && !is_non_quota_noise(primary) {
            primary.to_owned()
        } else {
            "--".to_owned()
        };
    }

    let primary = entry.primary_text.trim();
    if primary.contains('¥')
        || primary.contains('$')
        || primary.contains('€')
        || primary.contains('£')
    {
        let compact = primary
            .strip_prefix("余额 ")
            .or_else(|| primary.strip_prefix("剩余 "))
            .unwrap_or(primary);
        return compact.to_owned();
    }

    if let Some(ratio) = entry.primary_remaining_01 {
        return format!("{}%", (unit_ratio(ratio) * 100.0).round() as u32);
    }

    if let Some(first_bar) = entry.quota_bars.first() {
        return first_bar.percent_text.clone();
    }

    if !is_non_quota_noise(primary) {
        let compact = primary
            .strip_prefix("余额 ")
            .or_else(|| primary.strip_prefix("剩余 "))
            .unwrap_or(primary);
        return compact.to_owned();
    }

    "--".to_owned()
}

fn render_progress_bar(key: String, ratio_01: f32, height: f32, fill: Color, track: Color) -> El {
    let ratio = unit_ratio(ratio_01);
    let r = height * 0.5;
    let mut bar = row()
        .key(key)
        .w_full()
        .h(height)
        .radius(r)
        .clip_rounded(r)
        .fill(track);
    if ratio >= 0.999 {
        bar = bar.child(
            el().grow(1.0)
                .h(height)
                .radius(r)
                .fill(fill)
                .motion(Spring::NONE),
        );
    } else if ratio > 0.005 {
        bar = bar
            .child(
                el().grow(ratio)
                    .h(height)
                    .radius(r)
                    .fill(fill)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - ratio).h(height));
    }
    bar
}

fn render_top_toolbar(
    s: &NanoIslandState,
    visible_count: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let count = visible_count;
    let summary = if count == 0 {
        loc4(locale, "暂无订阅", "尚無訂閱", "暫無訂閱", "No subscriptions").to_owned()
    } else if locale == UiLocale::EnUs {
        if count == 1 {
            "1 subscription".to_owned()
        } else {
            format!("{count} subscriptions")
        }
    } else {
        format!(
            "{} {count} {}",
            loc4(locale, "共", "共", "共", ""),
            loc4(locale, "个订阅", "個訂閱", "個訂閱", "subscriptions")
        )
    };

    let refresh_lbl = if s.hub.ai.refreshing {
        loc4(locale, "同步中", "同步中", "同步中", "Syncing")
    } else {
        loc4(locale, "刷新", "重新整理", "重新整理", "Refresh")
    };

    let refresh_btn = row()
        .key("island-ai-refresh-btn")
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
        .child(icon(&MacIcon::REFRESH, 11.0).color(if s.hub.ai.refreshing {
            palette.accent_ai
        } else {
            palette.text_secondary
        }))
        .child(
            text(refresh_lbl)
                .font(TextStyle::new(10.5, 560.0))
                .color(palette.text_secondary),
        );

    row()
        .key("island-ai-quota-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(summary)
                .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
                .color(palette.text_secondary)
                .truncate(),
        )
        .child(spacer())
        .child(refresh_btn)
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
    let cell_key = if entry_idx == 0 {
        format!("island-ai-quota-bar-cell-{bar_idx}")
    } else {
        format!("island-ai-quota-bar-cell-{entry_idx}-{bar_idx}")
    };
    let mut cell = col()
        .key(cell_key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(
                    text(bar.label.clone())
                        .font(TextStyle::new(9.5, 560.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(bar.percent_text.clone())
                        .font(TextStyle::new(9.5, 660.0).features("'tnum' 1"))
                        .color(if healthy {
                            palette.text_primary
                        } else {
                            palette.accent_danger
                        }),
                ),
        )
        .child(render_progress_bar(
            format!("island-ai-quota-subbar-{entry_idx}-{bar_idx}"),
            bar.remaining_01,
            3.5,
            fill,
            palette.progress_track,
        ));

    if !bar.reset_countdown_text.trim().is_empty() {
        cell = cell.child(
            text(bar.reset_countdown_text.clone())
                .font(TextStyle::new(9.0, 460.0).features("'tnum' 1"))
                .color(palette.text_muted)
                .truncate(),
        );
    }
    cell
}

fn render_quota_bars_grid(
    bars: &[AiQuotaBar],
    entry_idx: usize,
    default_accent: Color,
    healthy: bool,
    palette: &IslandPalette,
) -> El {
    let mut grid = col()
        .key(format!("island-ai-quota-bars-{entry_idx}"))
        .w_full()
        .gap(5.0);
    for (pair_idx, pair) in bars.chunks(2).enumerate() {
        let base = pair_idx * 2;
        let mut pair_row = row().w_full().gap(8.0);
        for (offset, bar) in pair.iter().enumerate() {
            pair_row = pair_row.child(render_quota_bar_cell(
                bar,
                entry_idx,
                base + offset,
                default_accent,
                healthy,
                palette,
            ));
        }
        grid = grid.child(pair_row);
    }
    grid
}

fn render_pin_button(
    entry: &AiQuotaEntry,
    idx: usize,
    accent: Color,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let pinned = entry.pin_on_resident_bar;
    let pin_label = if pinned {
        loc4(locale, "取消常驻置顶", "取消常駐釘選", "取消常駐置頂", "Unpin from Bar")
    } else {
        loc4(locale, "置顶到常驻栏", "釘選至常駐列", "置頂至常駐欄", "Pin to Bar")
    };
    el().key(format!("island-ai-pin-{idx}"))
        .role("switch")
        .label(pin_label)
        .size(20.0, 20.0)
        .radius(6.0)
        .fill(if pinned {
            accent.alpha(0.18)
        } else {
            Color::TRANSPARENT
        })
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Ai(
            AiAction::ToggleResidentPin(entry.account_id.clone()),
        )))
        .child(
            icon(&MacIcon::PIN_TACK, 10.5).color(if pinned {
                accent
            } else {
                palette.text_muted
            }),
        )
}

fn render_quota_row_header(
    entry: &AiQuotaEntry,
    idx: usize,
    accent: Color,
    has_bars: bool,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let title = if entry.label.trim().is_empty() {
        entry.provider.display_name().to_owned()
    } else {
        entry.label.trim().to_owned()
    };
    let metric = extract_core_metric_text(entry);
    let metric_color = if !entry.healthy {
        palette.accent_danger
    } else if entry
        .primary_remaining_01
        .is_some_and(|r| unit_ratio(r) <= 0.15)
    {
        palette.accent_warning
    } else {
        palette.text_primary
    };

    let mut top_line = row()
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text(title)
                .font(TextStyle::new(11.5, 640.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if !has_bars && !entry.reset_countdown_text.trim().is_empty() {
        top_line = top_line.child(
            text(entry.reset_countdown_text.clone())
                .font(TextStyle::new(9.5, 480.0).features("'tnum' 1"))
                .color(palette.text_muted)
                .truncate(),
        );
    }

    top_line
        .child(
            text(metric)
                .font(TextStyle::new(11.5, 680.0).features("'tnum' 1"))
                .color(metric_color),
        )
        .child(render_pin_button(entry, idx, accent, palette, locale))
}

fn render_quota_row(
    entry: &AiQuotaEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let accent = if entry.healthy {
        island_rgb_color(entry.accent_rgb, 0.95)
    } else {
        palette.accent_danger
    };
    let has_bars = !entry.quota_bars.is_empty();

    let mut content = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .child(render_quota_row_header(
            entry, idx, accent, has_bars, palette, locale,
        ));

    if has_bars {
        content = content.child(render_quota_bars_grid(
            &entry.quota_bars,
            idx,
            accent,
            entry.healthy,
            palette,
        ));
    } else if let Some(ratio) = entry.primary_remaining_01 {
        content = content.child(render_progress_bar(
            format!("island-ai-primary-bar-{idx}"),
            ratio,
            4.0,
            accent,
            palette.progress_track,
        ));
    } else if !entry.healthy
        && let Some(err) = entry.error_hint.as_deref().filter(|v| !v.trim().is_empty())
    {
        content = content.child(
            text(err.to_owned())
                .font(TextStyle::new(9.5, 500.0))
                .color(palette.accent_danger)
                .truncate(),
        );
    }

    row()
        .key(format!("island-ai-quota-row-{idx}"))
        .w_full()
        .px(4.0)
        .py(5.0)
        .gap(8.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .child(render_ai_provider_icon(entry.provider, 22.0, 6.0))
        .child(content)
}

/// Renders the dedicated NanoIsland v3 AI Quota Monitor page as a compact unified list.
pub fn render_ai_quota_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let quotas: Vec<&AiQuotaEntry> = s
        .hub
        .ai
        .quotas
        .iter()
        .filter(|entry| !is_unfound_agent_quota(entry))
        .collect();

    let body = if quotas.is_empty() {
        col()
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
                    "在组件库接入 Claude / Codex / Gemini / DeepSeek 等平台",
                    "在組件庫接入 Claude / Codex / Gemini / DeepSeek 等平台",
                    "在組件庫接入 Claude / Codex / Gemini / DeepSeek 等平台",
                    "Connect Claude, Codex, Gemini, DeepSeek & relays",
                ))
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
            )
            .child(render_quick_config_cta(
                "island-ai-quota-setup-btn",
                loc4(
                    locale,
                    "去接入 AI 平台",
                    "前往接入 AI 平台",
                    "去接入 AI 平台",
                    "Connect AI Accounts",
                ),
                ISLAND_PAGE_AI_QUOTA,
                palette.accent_ai,
                palette,
            ))
    } else {
        let mut list = col().key("island-ai-quota-list").w_full().gap(2.0);
        for (idx, entry) in quotas.iter().enumerate() {
            if idx > 0 {
                list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
            }
            list = list.child(render_quota_row(entry, idx, palette, locale));
        }
        col()
            .key("island-ai-quota-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-ai-quota-scroll"))
            .child(list)
    };

    col()
        .key("island-page-ai-quota")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_top_toolbar(s, quotas.len(), palette, locale))
        .child(body)
}

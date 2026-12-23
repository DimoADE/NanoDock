//! NanoIsland v3 Page 8: Dedicated AI Quota Monitor Island (Daozai ring + multi-model bars).
//!
//! Pure declarative Rune UI aligned with `shell-island-core::ai` quota snapshots and actions.

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, Spring, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{AiAction, AiQuotaBar, AiQuotaEntry, IslandAction};

use crate::charts::{ProgressRingParams, render_progress_ring};
use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::{press_hub_action, press_select_ai_account};

#[inline]
fn unit_ratio(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn render_progress_bar(key: String, ratio_01: f32, fill: Color, track: Color) -> El {
    let ratio = unit_ratio(ratio_01);
    let mut bar = row()
        .key(key)
        .w_full()
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(track);
    if ratio >= 0.999 {
        bar = bar.child(el().grow(1.0).h(4.0).radius(2.0).fill(fill).motion(Spring::NONE));
    } else if ratio > 0.005 {
        bar = bar
            .child(el().grow(ratio).h(4.0).radius(2.0).fill(fill).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(4.0));
    }
    bar
}

fn render_top_account_bar(
    s: &NanoIslandState,
    active_id: Option<&str>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let mut pills = row()
        .key("island-ai-quota-pills")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .center_y()
        .clip_x();

    for (idx, q) in s.hub.ai.quotas.iter().enumerate() {
        let active = active_id == Some(q.account_id.as_str());
        let accent = island_rgb_color(q.accent_rgb, 0.95);
        let name = if q.label.trim().is_empty() {
            q.provider.display_name().to_owned()
        } else {
            q.label.trim().to_owned()
        };
        pills = pills.child(
            row()
                .key(format!("island-ai-acct-pill-{idx}"))
                .role("tab")
                .label(name.clone())
                .h(22.0)
                .px(7.0)
                .gap(4.0)
                .radius(11.0)
                .fill(if active {
                    palette.chip_active_bg
                } else {
                    palette.card_subtle_bg
                })
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_select_ai_account(q.account_id.clone()))
                .child(el().size(5.5, 5.5).radius(2.75).fill(accent))
                .child(
                    text(name)
                        .font(TextStyle::new(10.5, if active { 650.0 } else { 520.0 }))
                        .color(if active {
                            palette.text_primary
                        } else {
                            palette.text_secondary
                        })
                        .max_w(72.0)
                        .truncate(),
                ),
        );
    }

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
        .child(pills)
        .child(refresh_btn)
}

fn render_quota_bar_row(
    bar: &AiQuotaBar,
    idx: usize,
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
        .key(format!("island-ai-quota-bar-cell-{idx}"))
        .w_full()
        .gap(2.5)
        .child(
            row()
                .w_full()
                .gap(5.0)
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
                        .font(TextStyle::new(10.5, 660.0).features("'tnum' 1"))
                        .color(if healthy {
                            palette.text_primary
                        } else {
                            palette.accent_danger
                        }),
                ),
        )
        .child(render_progress_bar(
            format!("island-ai-quota-subbar-{idx}"),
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

fn render_quota_left_ring(
    entry: &AiQuotaEntry,
    accent: Color,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let ring_ratio = entry
        .primary_remaining_01
        .or_else(|| entry.quota_bars.first().map(|b| b.remaining_01))
        .map(unit_ratio)
        .unwrap_or(1.0);
    let ring_pct_str = entry
        .primary_remaining_01
        .or_else(|| entry.quota_bars.first().map(|b| b.remaining_01))
        .map(|r| format!("{}%", (unit_ratio(r) * 100.0).round() as u32));
    let pinned = entry.pin_on_resident_bar;
    let pin_label = if pinned {
        loc4(locale, "已置顶常驻栏", "已釘選常駐列", "已置頂常駐欄", "Pinned")
    } else {
        loc4(locale, "置顶到常驻栏", "釘選至常駐列", "置頂至常駐欄", "Pin to Bar")
    };

    col()
        .key("island-ai-quota-ring-col")
        .w(112.0).h_full().gap(8.0).center()
        .child(render_progress_ring(
            "island-ai-quota-ring",
            ProgressRingParams {
                value_01: ring_ratio,
                diameter_dip: 82.0,
                stroke_dip: 7.0,
                fg_color: accent,
                track_color: palette.progress_track,
                center_color: palette.text_primary,
                center_label: ring_pct_str.as_deref(),
                center_icon: if ring_pct_str.is_none() { Some(&MacIcon::SPARKLES_AI) } else { None },
            },
        ))
        .child(
            row()
                .key("island-ai-pin-active").role("switch").label(pin_label)
                .px(7.0).py(2.5).gap(3.5).radius(7.0)
                .fill(if pinned { accent.alpha(0.20) } else { palette.card_subtle_bg })
                .hover(palette.pill_button_bg).center_y().hit()
                .on_press(press_hub_action(IslandAction::Ai(AiAction::ToggleResidentPin(entry.account_id.clone()))))
                .child(icon(&MacIcon::PIN_TACK, 10.5).color(if pinned { accent } else { palette.text_muted }))
                .child(
                    text(if pinned { loc4(locale, "已常驻", "已常駐", "已常駐", "Pinned") } else { loc4(locale, "常驻置顶", "常駐釘選", "常駐置頂", "Pin") })
                        .font(TextStyle::new(10.0, 580.0))
                        .color(if pinned { accent } else { palette.text_secondary }),
                ),
        )
}

fn render_quota_right_bars(entry: &AiQuotaEntry, accent: Color, palette: &IslandPalette) -> El {
    let title = if entry.label.trim().is_empty() {
        entry.provider.display_name().to_owned()
    } else {
        entry.label.trim().to_owned()
    };
    let mut right = col()
        .key("island-ai-quota-detail-col")
        .grow(1.0).shrink().min_w(0.0).gap(6.0)
        .child(
            row().w_full().gap(5.0).center_y()
                .child(text(title).font(TextStyle::new(12.5, 680.0)).color(palette.text_primary).truncate())
                .child(text(entry.provider.display_name()).font(TextStyle::new(10.0, 520.0)).color(palette.text_muted))
                .child(spacer())
                .child(text(entry.reset_countdown_text.clone()).font(TextStyle::new(10.0, 520.0).features("'tnum' 1")).color(palette.text_muted)),
        );

    if !entry.quota_bars.is_empty() {
        let mut bars = col().w_full().gap(6.0);
        for (idx, bar) in entry.quota_bars.iter().take(4).enumerate() {
            bars = bars.child(render_quota_bar_row(bar, idx, accent, entry.healthy, palette));
        }
        right = right.child(col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(bars));
    } else {
        if let Some(r) = entry.primary_remaining_01 {
            right = right.child(render_progress_bar("island-ai-primary-bar".to_owned(), r, accent, palette.progress_track));
        }
        right = right.child(
            text(entry.primary_text.clone())
                .font(TextStyle::new(13.0, 680.0).features("'tnum' 1"))
                .color(if entry.healthy { palette.text_primary } else { palette.accent_danger })
                .truncate(),
        );
        if !entry.secondary_text.trim().is_empty() {
            right = right.child(text(entry.secondary_text.clone()).font(TextStyle::new(10.5, 500.0).features("'tnum' 1")).color(palette.text_secondary).truncate());
        }
    }

    if let Some(err) = entry.error_hint.as_deref().filter(|v| !v.trim().is_empty()) {
        right = right.child(
            row().w_full().gap(4.0).center_y()
                .child(icon(&MacIcon::EXCLAMATION_TRIANGLE, 11.0).color(palette.accent_danger))
                .child(text(err.to_owned()).font(TextStyle::new(10.0, 540.0)).color(palette.accent_danger).truncate().grow(1.0).shrink().min_w(0.0)),
        );
    }
    right
}

fn render_selected_quota_detail(
    entry: &AiQuotaEntry,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let accent = if entry.healthy {
        island_rgb_color(entry.accent_rgb, 0.95)
    } else {
        palette.accent_danger
    };
    row()
        .key("island-ai-quota-body")
        .w_full().grow(1.0).min_h(0.0).gap(10.0).center_y()
        .child(render_quota_left_ring(entry, accent, palette, locale))
        .child(el().w(0.75).h_full().fill(palette.divider))
        .child(render_quota_right_bars(entry, accent, palette))
}

/// Renders the dedicated NanoIsland v3 AI Quota Monitor page.
pub fn render_ai_quota_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let quotas = &s.hub.ai.quotas;
    let selected = s
        .selected_ai_account_id
        .as_deref()
        .and_then(|id| quotas.iter().find(|q| q.account_id == id))
        .or_else(|| quotas.first());

    let body = if let Some(entry) = selected {
        render_selected_quota_detail(entry, palette, locale)
    } else {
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
                    "在组件库接入 Claude / Codex / Gemini / DeepSeek 等 13+ 平台",
                    "在組件庫接入 Claude / Codex / Gemini / DeepSeek 等平台",
                    "在組件庫接入 Claude / Codex / Gemini / DeepSeek 等平台",
                    "Connect Claude, Codex, Gemini, DeepSeek & relays",
                ))
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
            )
    };

    col()
        .key("island-page-ai-quota")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_account_bar(
            s,
            selected.map(|e| e.account_id.as_str()),
            palette,
            locale,
        ))
        .child(body)
}

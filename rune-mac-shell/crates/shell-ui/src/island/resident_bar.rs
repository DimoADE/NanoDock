//! Reorderable compact resident status bar (`render_resident_slots`), vertical edge micro-rail
//! (`render_vertical_resident_slots`), and OLED pixel-shift helper (`compute_oled_shift_dip`).
//!
//! Pure declarative Rune UI with zero `unsafe`, zero platform imports, and zero inline color
//! literals (all colors come from [`IslandPalette`] or [`island_rgb_color`]).

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Spring, SurfaceFit, TextStyle, Tx, col, el, icon, row, text};
use shell_island_core::{
    AiQuotaEntry, IslandResidentKind, LiveActivityKind, WirelessDeviceEntry,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;

use super::capsule::{render_waveform_bars, render_waveform_bars_ex};
use super::copy::island_copy;
use super::host_handlers::{island_main_drag, island_press};
use super::im_wing::total_im_unread;
use super::pages::press_media_play_pause;
use super::state::{
    ISLAND_COMPACT_MAX_W_DIP, ISLAND_COMPACT_MIN_W_DIP, ISLAND_COMPACT_W_DIP,
    ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    ISLAND_PAGE_TODOS, IslandDockMode, IslandPhase, NanoIslandState, format_network_rate,
};

/// Computes a slow, balanced OLED burn-in prevention pixel offset (`1..=3` DIP) from a coarse
/// tick bucket. Horizontal bars drift up to `±3 DIP` on X (`±1` on Y); vertical rails swap axes.
pub fn compute_oled_shift_dip(tick_bucket: u64, horizontal: bool) -> (f32, f32) {
    const RING: [(f32, f32); 12] = [
        (1.0, 0.0), (2.0, 0.0), (3.0, 1.0), (2.0, 1.0), (1.0, 1.0), (0.0, 1.0),
        (-1.0, 0.0), (-2.0, 0.0), (-3.0, -1.0), (-2.0, -1.0), (-1.0, -1.0), (0.0, -1.0),
    ];
    let (primary, secondary) = RING[(tick_bucket % RING.len() as u64) as usize];
    if horizontal { (primary, secondary) } else { (secondary, primary) }
}

const RESIDENT_H_PAD_DIP: f32 = 24.0;
const SLOT_GAP_DIP: f32 = 8.0;
const COMPACT_ELASTIC_MIN_W_DIP: f32 = 140.0;
const LYRIC_TAKEOVER_SLOT_W_DIP: f32 = 284.0;
const RESIDENT_V_PAD_DIP: f32 = 16.0;
const RESIDENT_V_GAP_DIP: f32 = 6.0;

/// Returns `true` when compact single-line island lyrics mode is actively taking over the compact bar.
#[inline]
pub(crate) fn is_lyric_takeover_active(s: &NanoIslandState) -> bool {
    s.v2.resident_lyric_takeover
        && s.config.show_media_lyrics
        && s.media.as_ref().is_some_and(|m| {
            m.playing && (!m.lyric_line.trim().is_empty() || !m.title.trim().is_empty())
        })
}

/// Returns the maximum horizontal compact capsule width (DIP), capped by `menubar_safe_width_dip`
/// when fused inside the top MenuBar.
#[inline]
pub(crate) fn compact_max_width_dip(s: &NanoIslandState) -> f32 {
    let mut max_w = ISLAND_COMPACT_MAX_W_DIP;
    if s.config.dock_mode == IslandDockMode::TopMenubarFusion
        && let Some(safe_w) = s.menubar_safe_width_dip
        && safe_w.is_finite()
    {
        max_w = max_w.min(safe_w.max(ISLAND_COMPACT_MIN_W_DIP.min(safe_w.max(48.0))));
    }
    max_w.max(48.0)
}

#[inline]
const fn resident_priority(kind: IslandResidentKind) -> u8 {
    match kind {
        IslandResidentKind::Privacy => 0,
        IslandResidentKind::ImUnread => 1,
        IslandResidentKind::LiveActivity => 2,
        IslandResidentKind::MediaLyric => 3,
        IslandResidentKind::Clock => 4,
        IslandResidentKind::Weather => 5,
        IslandResidentKind::Focus => 6,
        IslandResidentKind::Performance => 7,
        IslandResidentKind::AiQuota => 8,
        IslandResidentKind::Bluetooth => 9,
    }
}

fn estimate_horizontal_slot_width(s: &NanoIslandState, kind: IslandResidentKind) -> Option<f32> {
    match kind {
        IslandResidentKind::Privacy => {
            let p = &s.hub.devices.privacy;
            let n = usize::from(p.camera_active) + usize::from(p.mic_active) + usize::from(p.screen_share_active);
            (n > 0).then_some(8.0 + n as f32 * 10.5)
        }
        IslandResidentKind::ImUnread => (!s.v2.show_im_side_wing && total_im_unread(s) > 0).then_some(44.0),
        IslandResidentKind::LiveActivity => (s.v2.show_resident_live_activity && !s.hub.live_activities.is_empty()).then_some(74.0),
        IslandResidentKind::MediaLyric => {
            if is_lyric_takeover_active(s) {
                Some(LYRIC_TAKEOVER_SLOT_W_DIP)
            } else if s.v2.show_resident_music_wave && s.media.as_ref().is_some_and(|m| m.playing) {
                let has_thumb = s.media.as_ref().is_some_and(|m| m.thumbnail.is_some());
                Some(if has_thumb { 46.0 } else { 24.0 })
            } else {
                None
            }
        }
        IslandResidentKind::Clock => {
            if !s.v2.show_resident_clock || s.hub.clock_text.trim().is_empty() {
                return None;
            }
            let has_lunar = s.v2.show_resident_lunar
                && (!s.hub.lunar_short.trim().is_empty() || !s.hub.daily.lunar.month_day_text.trim().is_empty());
            Some(if has_lunar { 94.0 } else { 44.0 })
        }
        IslandResidentKind::Weather => (s.v2.show_resident_weather && !s.hub.weather_text.trim().is_empty()).then_some(48.0),
        IslandResidentKind::Focus => (s.v2.show_resident_focus && !s.hub.focus_remaining_text.trim().is_empty()).then_some(58.0),
        IslandResidentKind::Performance => {
            if !s.v2.show_resident_performance {
                return None;
            }
            let has_perf = s.v2.enable_performance || s.hub.perf.cpu_percent > 0.0;
            let has_net = s.config.show_network_speed && (s.network.is_some() || s.hub.perf.down_kbps > 0.0);
            (has_perf || has_net).then_some(if has_perf && has_net { 122.0 } else { 64.0 })
        }
        IslandResidentKind::AiQuota => {
            if !s.v2.show_resident_ai {
                return None;
            }
            let n = s.hub.ai.quotas.iter().filter(|q| q.pin_on_resident_bar).take(3).count();
            (n > 0).then_some(8.0 + n as f32 * 38.0 + n.saturating_sub(1) as f32 * 4.0)
        }
        IslandResidentKind::Bluetooth => {
            if !s.v2.show_resident_bluetooth {
                return None;
            }
            let n = s.hub.devices.wireless_devices.iter().filter(|d| d.pin_on_resident_bar && d.connected).take(2).count();
            (n > 0).then_some(8.0 + n as f32 * 40.0 + n.saturating_sub(1) as f32 * 4.0)
        }
    }
}

fn horizontal_candidates(s: &NanoIslandState) -> Vec<(IslandResidentKind, f32)> {
    let ordered = deduped_order(&s.v2.resident_order);
    if is_lyric_takeover_active(s) {
        return ordered
            .into_iter()
            .filter(|k| matches!(k, IslandResidentKind::Privacy | IslandResidentKind::MediaLyric))
            .filter_map(|k| estimate_horizontal_slot_width(s, k).map(|w| (k, w)))
            .collect();
    }
    ordered
        .into_iter()
        .filter_map(|k| estimate_horizontal_slot_width(s, k).map(|w| (k, w)))
        .collect()
}

/// Returns `true` when at least one horizontal resident micro-slot has live content to render.
#[inline]
pub(crate) fn has_any_resident_slot(s: &NanoIslandState) -> bool {
    !horizontal_candidates(s).is_empty()
}

/// Computes the elastic target width (DIP) for the horizontal compact capsule from enabled
/// resident slots plus horizontal padding (`24 DIP`), clamped to `[140.0, max_w]` where `max_w`
/// honors `ISLAND_COMPACT_MAX_W_DIP` (`480.0`) and `menubar_safe_width_dip` in `TopMenubarFusion`.
pub fn desired_compact_width_dip(s: &NanoIslandState) -> f32 {
    let max_w = compact_max_width_dip(s);
    let min_w = COMPACT_ELASTIC_MIN_W_DIP.min(max_w);
    if s.config.show_system_hud && s.system_hud.is_some() {
        return ISLAND_COMPACT_W_DIP.clamp(min_w, max_w);
    }
    let candidates = horizontal_candidates(s);
    if candidates.is_empty() {
        return if s.has_any_v2_module() {
            min_w
        } else {
            ISLAND_COMPACT_W_DIP.min(max_w).max(48.0)
        };
    }
    let slots_sum: f32 = candidates.iter().map(|(_, w)| *w).sum();
    let gaps = SLOT_GAP_DIP * candidates.len().saturating_sub(1) as f32;
    (slots_sum + gaps + RESIDENT_H_PAD_DIP).clamp(min_w, max_w)
}

fn pack_rotatable_pages(
    rotatable: Vec<(IslandResidentKind, f32)>,
    page_budget: f32,
    has_pinned: bool,
) -> Vec<Vec<IslandResidentKind>> {
    let mut pages: Vec<Vec<IslandResidentKind>> = Vec::new();
    let mut cur_page: Vec<IslandResidentKind> = Vec::new();
    let mut used = 0.0_f32;
    for (kind, w) in rotatable {
        let extra = if cur_page.is_empty() { w } else { SLOT_GAP_DIP + w };
        if !cur_page.is_empty() && used + extra > page_budget {
            pages.push(std::mem::take(&mut cur_page));
            used = 0.0;
        }
        let next_extra = if cur_page.is_empty() { w } else { SLOT_GAP_DIP + w };
        if cur_page.is_empty() && next_extra > page_budget && has_pinned && page_budget < 24.0 {
            continue;
        }
        cur_page.push(kind);
        used += next_extra;
    }
    if !cur_page.is_empty() {
        pages.push(cur_page);
    }
    pages
}

fn paginate_horizontal_slots(
    s: &NanoIslandState,
    avail_w_dip: f32,
) -> (Vec<IslandResidentKind>, Vec<Vec<IslandResidentKind>>) {
    let candidates = horizontal_candidates(s);
    if candidates.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let budget = if avail_w_dip.is_finite() {
        (avail_w_dip - RESIDENT_H_PAD_DIP).max(0.0)
    } else {
        0.0
    };
    let total_w: f32 = candidates.iter().map(|(_, w)| *w).sum::<f32>()
        + SLOT_GAP_DIP * candidates.len().saturating_sub(1) as f32;
    if total_w <= budget {
        return (Vec::new(), vec![candidates.into_iter().map(|(k, _)| k).collect()]);
    }

    let mut by_prio = candidates;
    by_prio.sort_by_key(|(k, _)| resident_priority(*k));

    if is_lyric_takeover_active(s) {
        let mut used = 0.0_f32;
        let mut page = Vec::new();
        for (kind, w) in by_prio {
            let extra = if page.is_empty() { w } else { SLOT_GAP_DIP + w };
            if used + extra <= budget || (page.is_empty() && budget >= 24.0) {
                used += extra;
                page.push(kind);
            }
        }
        return (Vec::new(), if page.is_empty() { Vec::new() } else { vec![page] });
    }

    let mut pinned: Vec<(IslandResidentKind, f32)> = Vec::new();
    let mut rotatable: Vec<(IslandResidentKind, f32)> = Vec::new();
    for (kind, w) in by_prio {
        if kind == IslandResidentKind::Privacy {
            pinned.push((kind, w));
        } else {
            rotatable.push((kind, w));
        }
    }
    let pinned_w = |items: &[(IslandResidentKind, f32)]| -> f32 {
        items.iter().map(|(_, w)| *w).sum::<f32>()
            + SLOT_GAP_DIP * items.len().saturating_sub(1) as f32
    };
    if let Some(clock_idx) = rotatable.iter().position(|(k, _)| *k == IslandResidentKind::Clock)
        && rotatable.len() >= 3
    {
        let clock_w = rotatable[clock_idx].1;
        let next_w = if pinned.is_empty() { clock_w } else { pinned_w(&pinned) + SLOT_GAP_DIP + clock_w };
        if budget - next_w - SLOT_GAP_DIP >= 56.0 {
            pinned.push(rotatable.remove(clock_idx));
        }
    }

    let page_budget = if pinned.is_empty() {
        budget
    } else {
        (budget - pinned_w(&pinned) - SLOT_GAP_DIP).max(0.0)
    };
    let pages = pack_rotatable_pages(rotatable, page_budget, !pinned.is_empty());
    (pinned.into_iter().map(|(k, _)| k).collect(), pages)
}

/// Returns `true` when enabled horizontal resident slots overflow `available_w` and require
/// multi-page rotation.
pub fn resident_bar_has_overflow(s: &NanoIslandState, available_w: f32) -> bool {
    if is_lyric_takeover_active(s) {
        return false;
    }
    let (_, pages) = paginate_horizontal_slots(s, available_w);
    pages.len() > 1
}

fn estimate_vertical_slot_height(s: &NanoIslandState, kind: IslandResidentKind) -> Option<f32> {
    match kind {
        IslandResidentKind::Privacy => s.hub.devices.privacy.any_active().then_some(18.0),
        IslandResidentKind::ImUnread => (!s.v2.show_im_side_wing && total_im_unread(s) > 0).then_some(32.0),
        IslandResidentKind::LiveActivity => (s.v2.show_resident_live_activity && !s.hub.live_activities.is_empty()).then_some(32.0),
        IslandResidentKind::MediaLyric => (s.v2.show_resident_music_wave && s.media.as_ref().is_some_and(|m| m.playing)).then_some(24.0),
        IslandResidentKind::Clock => (s.v2.show_resident_clock && !s.hub.clock_text.trim().is_empty()).then_some(30.0),
        IslandResidentKind::Weather => (s.v2.show_resident_weather && !s.hub.weather_text.trim().is_empty()).then_some(32.0),
        IslandResidentKind::Focus => (s.v2.show_resident_focus && !s.hub.focus_remaining_text.trim().is_empty()).then_some(32.0),
        IslandResidentKind::Performance => (s.v2.show_resident_performance && (s.v2.enable_performance || (s.config.show_network_speed && s.network.is_some()))).then_some(32.0),
        IslandResidentKind::AiQuota => (s.v2.show_resident_ai && s.hub.ai.quotas.iter().any(|q| q.pin_on_resident_bar)).then_some(28.0),
        IslandResidentKind::Bluetooth => (s.v2.show_resident_bluetooth && s.hub.devices.wireless_devices.iter().any(|d| d.pin_on_resident_bar && d.connected)).then_some(32.0),
    }
}

/// Selects the deterministic subset of horizontal resident slots that fit inside `avail_w_dip`
/// (with priority pinning and optional 8s overflow pagination via `s.resident_rotation_epoch`),
/// preserving `s.v2.resident_order` among admitted slots.
pub(crate) fn select_visible_horizontal_slots(
    s: &NanoIslandState,
    avail_w_dip: f32,
) -> Vec<IslandResidentKind> {
    let ordered = deduped_order(&s.v2.resident_order);
    let (pinned, pages) = paginate_horizontal_slots(s, avail_w_dip);
    let mut admitted = pinned;
    if !pages.is_empty() {
        let page_idx = if s.v2.resident_overflow_rotate && pages.len() > 1 {
            s.resident_rotation_epoch % pages.len()
        } else {
            0
        };
        if let Some(page) = pages.get(page_idx) {
            admitted.extend(page.iter().copied());
        }
    }
    ordered
        .into_iter()
        .filter(|k| admitted.contains(k))
        .collect()
}

/// Selects the deterministic subset of vertical resident slots that fit inside `avail_h_dip`
/// ordered by priority, stopping once remaining vertical budget cannot fit the next chip.
pub(crate) fn select_visible_vertical_slots(
    s: &NanoIslandState,
    avail_h_dip: f32,
) -> Vec<IslandResidentKind> {
    let ordered = deduped_order(&s.v2.resident_order);
    let mut candidates: Vec<(IslandResidentKind, f32)> = ordered
        .iter()
        .filter_map(|&k| estimate_vertical_slot_height(s, k).map(|h| (k, h)))
        .collect();
    candidates.sort_by_key(|(k, _)| resident_priority(*k));

    let budget = if avail_h_dip.is_finite() {
        (avail_h_dip - RESIDENT_V_PAD_DIP).max(0.0)
    } else {
        0.0
    };
    let mut used = 0.0_f32;
    let mut admitted: Vec<IslandResidentKind> = Vec::with_capacity(candidates.len());
    for (kind, est_h) in candidates {
        let extra = if admitted.is_empty() {
            est_h
        } else {
            RESIDENT_V_GAP_DIP + est_h
        };
        if used + extra <= budget || (admitted.is_empty() && budget >= 20.0) {
            used += extra;
            admitted.push(kind);
        } else {
            break;
        }
    }
    ordered
        .into_iter()
        .filter(|k| admitted.contains(k))
        .collect()
}

/// Renders the reorderable horizontal compact resident slot bar within `avail_w_dip` DIP budget
/// using crisp `8 DIP` Daozai spacing (zero vertical dividers).
pub fn render_resident_slots(
    s: &NanoIslandState,
    avail_w_dip: f32,
    palette: &IslandPalette,
) -> El {
    let mut strip = row()
        .key("island-resident-bar")
        .w_full()
        .h_full()
        .px(12.0)
        .gap(SLOT_GAP_DIP)
        .center()
        .shrink()
        .min_w(0.0)
        .motion(Spring::NONE);
    let mut rendered = 0usize;
    for kind in select_visible_horizontal_slots(s, avail_w_dip) {
        if let Some(slot) = render_horizontal_slot(s, kind, palette) {
            strip = strip.child(slot);
            rendered += 1;
        }
    }
    if rendered == 0 {
        strip = strip.child(
            row().key("island-resident-idle").gap(5.0).center_y()
                .child(icon(&MacIcon::ISLAND_PILL, 13.0).color(palette.text_secondary))
                .child(text(island_copy(s.locale).island_name).font(TextStyle::new(11.0, 560.0)).color(palette.text_secondary).truncate().motion(Spring::NONE)),
        );
    }
    strip
}

/// Renders the vertical stacked micro-rail for `LeftVertical` and `RightVertical` docks within
/// `avail_h_dip` DIP height budget.
pub fn render_vertical_resident_slots(
    s: &NanoIslandState,
    avail_h_dip: f32,
    palette: &IslandPalette,
) -> El {
    let mut stack = col()
        .key("island-vertical-resident-bar").w_full().h_full().py(8.0).gap(6.0)
        .center().motion(Spring::NONE);
    let mut rendered = 0usize;
    for kind in select_visible_vertical_slots(s, avail_h_dip) {
        if let Some(slot) = render_vertical_slot(s, kind, palette) {
            stack = stack.child(slot);
            rendered += 1;
        }
    }
    if rendered == 0 {
        stack = stack.child(
            el().key("island-vertical-resident-idle").size(24.0, 24.0).center()
                .child(icon(&MacIcon::ISLAND_PILL, 14.0).color(palette.text_secondary)),
        );
    }
    stack
}

fn deduped_order(order: &[IslandResidentKind]) -> Vec<IslandResidentKind> {
    let mut seen = 0u16;
    let mut out = Vec::with_capacity(order.len());
    for &kind in order {
        let bit = 1u16 << match kind {
            IslandResidentKind::Clock => 0,
            IslandResidentKind::Weather => 1,
            IslandResidentKind::AiQuota => 2,
            IslandResidentKind::MediaLyric => 3,
            IslandResidentKind::Focus => 4,
            IslandResidentKind::Performance => 5,
            IslandResidentKind::Bluetooth => 6,
            IslandResidentKind::ImUnread => 7,
            IslandResidentKind::Privacy => 8,
            IslandResidentKind::LiveActivity => 9,
        };
        if (seen & bit) == 0 {
            seen |= bit;
            out.push(kind);
        }
    }
    out
}

fn expand_only(state: &mut NanoIslandState, tx: &mut Tx) {
    if state.phase != IslandPhase::Expanded {
        state.toggle_expand();
    }
    tx.wake_after(std::time::Duration::ZERO);
}

fn open_page_and_expand(state: &mut NanoIslandState, page_id: &'static str, tx: &mut Tx) {
    let _ = state.open_page_and_expand(page_id);
    tx.wake_after(std::time::Duration::ZERO);
}

fn tnum_text(value: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(value.into())
        .font(TextStyle::new(size, weight).features("'tnum' 1"))
        .color(color)
        .motion(Spring::NONE)
}

fn micro_bar(width: f32, ratio: f32, fill: Color, track: Color) -> El {
    let clamped = if ratio.is_finite() { ratio.clamp(0.0, 1.0) } else { 0.0 };
    el().size(width, 4.0).radius(2.0).fill(track)
        .child(el().size((width * clamped).max(2.0), 4.0).radius(2.0).fill(fill))
}

fn chip_shell(key: &'static str, label: &'static str, palette: &IslandPalette) -> El {
    row().key(key).role("button").label(label).h(22.0).px(4.0).gap(4.0)
        .radius(8.0).continuous_corners().hover(palette.pill_button_bg)
        .center_y().hit().on_drag_handler(island_main_drag()).motion(Spring::NONE)
}

fn vchip_shell(key: &'static str, label: &'static str, palette: &IslandPalette) -> El {
    col().key(key).role("button").label(label).w(36.0).py(3.0).gap(2.0)
        .radius(8.0).continuous_corners().hover(palette.pill_button_bg)
        .center().hit().on_drag_handler(island_main_drag()).motion(Spring::NONE)
}

fn privacy_dots(s: &NanoIslandState, palette: &IslandPalette, prefix: &'static str) -> Option<El> {
    let p = &s.hub.devices.privacy;
    if !p.any_active() {
        return None;
    }
    let mut dots = row().gap(3.5).center();
    if p.camera_active {
        dots = dots.child(el().key(format!("{prefix}-cam")).size(7.0, 7.0).radius(3.5).fill(palette.accent_privacy_cam));
    }
    if p.mic_active {
        dots = dots.child(el().key(format!("{prefix}-mic")).size(7.0, 7.0).radius(3.5).fill(palette.accent_privacy_mic));
    }
    if p.screen_share_active {
        dots = dots.child(el().key(format!("{prefix}-rec")).size(7.0, 7.0).radius(3.5).fill(palette.accent_danger));
    }
    Some(dots)
}

fn badge_count_text(count: u32) -> String {
    if count > 99 { "99+".to_owned() } else { count.to_string() }
}

fn render_horizontal_slot(
    s: &NanoIslandState,
    kind: IslandResidentKind,
    palette: &IslandPalette,
) -> Option<El> {
    match kind {
        IslandResidentKind::Privacy => slot_privacy(s, palette),
        IslandResidentKind::ImUnread => slot_im_unread(s, palette),
        IslandResidentKind::Clock => slot_clock(s, palette),
        IslandResidentKind::Weather => slot_weather(s, palette),
        IslandResidentKind::AiQuota => slot_ai_quota(s, palette),
        IslandResidentKind::MediaLyric => slot_media_lyric(s, palette),
        IslandResidentKind::Focus => slot_focus(s, palette),
        IslandResidentKind::Performance => slot_performance(s, palette),
        IslandResidentKind::Bluetooth => slot_bluetooth(s, palette),
        IslandResidentKind::LiveActivity => slot_live_activity(s, palette),
    }
}

fn slot_privacy(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let dots = privacy_dots(s, palette, "island-privacy-lamp")?;
    Some(
        chip_shell("island-slot-privacy", slot_label(s.locale, IslandResidentKind::Privacy), palette)
            .child(dots)
            .on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_PRIVACY, tx))),
    )
}

fn slot_im_unread(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    if s.v2.show_im_side_wing {
        return None;
    }
    let total = total_im_unread(s);
    if total == 0 {
        return None;
    }
    let badge = row().key("island-slot-im-badge").gap(3.0).center_y()
        .child(el().size(5.0, 5.0).radius(2.5).fill(palette.accent_danger))
        .child(tnum_text(badge_count_text(total), 10.5, 680.0, palette.accent_danger));

    Some(
        chip_shell("island-slot-im-unread", slot_label(s.locale, IslandResidentKind::ImUnread), palette)
            .child(icon(&MacIcon::MESSAGE_DOT, 12.0).color(palette.accent_im))
            .child(badge)
            .on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_MESSAGES, tx))),
    )
}

fn slot_clock(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let clock = s.hub.clock_text.trim();
    if !s.v2.show_resident_clock || clock.is_empty() {
        return None;
    }
    let mut chip = chip_shell("island-slot-clock", slot_label(s.locale, IslandResidentKind::Clock), palette)
        .child(tnum_text(clock, 11.0, 620.0, palette.text_primary));
    if s.v2.show_resident_lunar {
        let lunar = if !s.hub.lunar_short.trim().is_empty() {
            s.hub.lunar_short.trim()
        } else {
            s.hub.daily.lunar.month_day_text.trim()
        };
        if !lunar.is_empty() {
            chip = chip.child(
                text(lunar).font(TextStyle::new(10.5, 500.0)).color(palette.text_muted)
                    .truncate().max_w(54.0).motion(Spring::NONE),
            );
        }
    }
    Some(chip.on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_CALENDAR, tx))))
}

fn slot_weather(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let weather = s.hub.weather_text.trim();
    if !s.v2.show_resident_weather || weather.is_empty() {
        return None;
    }
    let compact_w = weather.split_whitespace().next().unwrap_or(weather);
    Some(
        chip_shell("island-slot-weather", slot_label(s.locale, IslandResidentKind::Weather), palette)
            .child(icon(&MacIcon::SUN, 11.5).color(palette.accent_timer))
            .child(tnum_text(compact_w, 10.5, 580.0, palette.text_secondary).truncate().max_w(36.0))
            .on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_CALENDAR, tx))),
    )
}

fn slot_ai_quota(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_ai {
        return None;
    }
    let pinned: Vec<&AiQuotaEntry> = s.hub.ai.quotas.iter().filter(|q| q.pin_on_resident_bar).take(3).collect();
    if pinned.is_empty() {
        return None;
    }
    let mut chip = chip_shell("island-slot-ai-quota", slot_label(s.locale, IslandResidentKind::AiQuota), palette).gap(4.0);
    for (idx, q) in pinned.into_iter().enumerate() {
        let accent = island_rgb_color(q.accent_rgb, 0.95);
        let mut item = row().key(format!("island-slot-ai-item-{idx}")).gap(3.0).center_y()
            .child(el().size(6.0, 6.0).radius(3.0).fill(accent));
        if let Some(r) = q.primary_remaining_01 {
            let pct = format!("{}%", (if r.is_finite() { r.clamp(0.0, 1.0) } else { 0.0 } * 100.0).round() as u32);
            item = item.child(tnum_text(pct, 10.5, 620.0, palette.text_secondary));
        } else if !q.primary_text.trim().is_empty() {
            item = item.child(tnum_text(q.primary_text.trim(), 10.5, 580.0, palette.text_secondary).truncate().max_w(36.0));
        }
        chip = chip.child(item);
    }
    Some(chip.on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_AI_QUOTA, tx))))
}

fn render_five_dot_spectrum(
    levels: [f32; 4],
    phase: f32,
    playing: bool,
    real_fft: bool,
    reduce_motion: bool,
    color: Color,
) -> El {
    let mut dots = row().key("island-lyric-spectrum-dots").gap(2.5).h(12.0).center_y();
    for idx in 0..5usize {
        let base = if idx == 4 {
            (levels[1] + levels[3]) * 0.5
        } else {
            levels[idx]
        };
        let h = if playing && real_fft && !reduce_motion {
            let safe = if base.is_finite() { base.clamp(0.0, 1.0) } else { 0.0 };
            2.6 + safe * 6.4
        } else {
            let base_c = if base.is_finite() { base.clamp(0.2, 1.0) } else { 0.35 };
            if playing && !reduce_motion {
                let w = ((phase * 1.15 + idx as f32 * 0.95).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                2.6 + (base_c * 0.45 + w * 0.55) * 6.4
            } else {
                3.0
            }
        };
        dots = dots.child(
            el().key(format!("island-lyric-dot-{idx}")).size(2.6, h.clamp(2.6, 9.0))
                .radius(1.3).fill(color).motion(Spring::NONE),
        );
    }
    dots
}

fn slot_media_lyric(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let media = s.media.as_ref()?;
    if is_lyric_takeover_active(s) {
        let copy = island_copy(s.locale);
        let line = if !media.lyric_line.trim().is_empty() { media.lyric_line.trim() } else { media.title.trim() };
        let thumb = if let Some(px) = &media.thumbnail {
            el().key("island-lyric-takeover-art").size(20.0, 20.0).radius(6.0)
                .continuous_corners().clip_rounded(6.0).pixels_fit(px, SurfaceFit::Fit).motion(Spring::NONE)
        } else {
            el().key("island-lyric-takeover-art").size(20.0, 20.0).radius(6.0)
                .continuous_corners().fill(palette.pill_button_bg).center()
                .child(icon(&MacIcon::MUSIC_NOTE, 11.5).color(palette.text_primary))
        };
        let play_btn = el().key("island-lyric-takeover-play-pause").role("button")
            .label(if media.playing { copy.pause } else { copy.play })
            .size(20.0, 20.0).radius(6.0).hover(palette.pill_button_hover).center().hit()
            .on_press(press_media_play_pause())
            .child(icon(if media.playing { &MacIcon::PAUSE } else { &MacIcon::PLAY }, 11.0).color(palette.text_primary));
        let text_btn = row().key("island-lyric-takeover-text-btn").role("button")
            .label(slot_label(s.locale, IslandResidentKind::MediaLyric))
            .grow(1.0).shrink().min_w(0.0).center().hit()
            .on_drag_handler(island_main_drag())
            .on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_MEDIA, tx)))
            .child(text(line).font(TextStyle::new(11.5, 660.0)).color(palette.text_primary).truncate().max_w(196.0).min_w(0.0).motion(Spring::NONE));
        let (levels, real_fft) = match s.live_audio_levels {
            Some(real) if media.playing => (real, true),
            _ => (media.audio_levels, false),
        };
        let dots = render_five_dot_spectrum(levels, s.waveform_phase, media.playing, real_fft, s.reduce_motion, palette.text_primary.alpha(0.88));
        return Some(
            row().key("island-slot-media-lyric-takeover").w_full().h(24.0).gap(7.0)
                .center_y().shrink().min_w(0.0).motion(Spring::NONE)
                .child(thumb).child(play_btn).child(text_btn).child(dots),
        );
    }
    if !s.v2.show_resident_music_wave || !media.playing {
        return None;
    }
    let mut chip = chip_shell("island-slot-media-lyric", slot_label(s.locale, IslandResidentKind::MediaLyric), palette)
        .px(3.0)
        .gap(5.0);
    if let Some(px) = &media.thumbnail {
        chip = chip.child(
            el().key("island-slot-media-art")
                .size(18.0, 18.0)
                .radius(5.0)
                .continuous_corners()
                .clip_rounded(5.0)
                .pixels_fit(px, SurfaceFit::Fit)
                .motion(Spring::NONE),
        );
    }
    let (levels, real_fft) = match s.live_audio_levels {
        Some(real) => (real, true),
        None => (media.audio_levels, false),
    };
    Some(
        chip.child(render_waveform_bars_ex(levels, s.waveform_phase, true, real_fft, s.reduce_motion, 12.0, palette.waveform_bar))
            .on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_MEDIA, tx))),
    )
}

fn slot_focus(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_focus {
        return None;
    }
    let rem = s.hub.focus_remaining_text.trim();
    if rem.is_empty() {
        return None;
    }
    Some(
        chip_shell("island-slot-focus", slot_label(s.locale, IslandResidentKind::Focus), palette)
            .child(icon(&MacIcon::TIMER_RING, 11.5).color(palette.accent_timer))
            .child(tnum_text(rem, 10.5, 640.0, palette.accent_timer))
            .on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_TODOS, tx))),
    )
}

fn slot_performance(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_performance {
        return None;
    }
    let has_perf = s.v2.enable_performance || s.hub.perf.cpu_percent > 0.0;
    let has_net = s.config.show_network_speed && (s.network.is_some() || s.hub.perf.down_kbps > 0.0);
    if !has_perf && !has_net {
        return None;
    }
    let cpu = if s.hub.perf.cpu_percent.is_finite() { s.hub.perf.cpu_percent.clamp(0.0, 100.0) } else { 0.0 };
    let down = s.network.map(|n| n.down_kbps).unwrap_or(s.hub.perf.down_kbps);
    let mut chip = chip_shell("island-slot-performance", slot_label(s.locale, IslandResidentKind::Performance), palette).gap(5.0);
    if has_perf {
        chip = chip.child(row().gap(2.5).center_y().child(icon(&MacIcon::CPU_PERF, 11.0).color(palette.accent_hud)).child(tnum_text(format!("{cpu:.0}%"), 10.5, 600.0, palette.text_secondary)));
    }
    if has_net {
        chip = chip.child(row().gap(2.5).center_y().child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 10.5).color(palette.accent_network_down)).child(tnum_text(format_network_rate(down), 10.5, 580.0, palette.text_secondary)));
    }
    Some(chip.on_press(island_press(|state, tx| {
        let target = if state.v2.enable_performance { ISLAND_PAGE_PERFORMANCE } else { ISLAND_PAGE_NETWORK };
        open_page_and_expand(state, target, tx);
    })))
}

fn bt_device_tint_pct(dev: &WirelessDeviceEntry, palette: &IslandPalette) -> (Color, String) {
    let low = dev.low_battery || dev.battery_percent.is_some_and(|p| p <= 20);
    let tint = if low { palette.accent_danger } else { palette.text_secondary };
    let pct = dev.battery_percent.map_or_else(|| "--".to_owned(), |p| format!("{p}%"));
    (tint, pct)
}

fn slot_bluetooth(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_bluetooth {
        return None;
    }
    let pinned: Vec<&WirelessDeviceEntry> = s.hub.devices.wireless_devices.iter()
        .filter(|d| d.pin_on_resident_bar && d.connected).take(2).collect();
    if pinned.is_empty() {
        return None;
    }
    let mut chip = chip_shell("island-slot-bluetooth", slot_label(s.locale, IslandResidentKind::Bluetooth), palette).gap(4.0);
    for (idx, dev) in pinned.into_iter().enumerate() {
        let (tint, pct) = bt_device_tint_pct(dev, palette);
        chip = chip.child(
            row().key(format!("island-slot-bt-item-{idx}")).gap(2.5).center_y()
                .child(icon(&MacIcon::HEADPHONES_BT, 11.0).color(tint))
                .child(tnum_text(pct, 10.5, 600.0, tint)),
        );
    }
    Some(chip.on_press(island_press(|state, tx| open_page_and_expand(state, ISLAND_PAGE_DEVICES, tx))))
}

fn live_activity_icon(kind: LiveActivityKind) -> &'static Icon {
    match kind {
        LiveActivityKind::Archive => &MacIcon::ARCHIVE_BOX,
        LiveActivityKind::FileCopy => &MacIcon::DOC,
        LiveActivityKind::AppUpdate => &MacIcon::DOWNLOAD_CIRCLE,
        LiveActivityKind::AppClean => &MacIcon::BROOM_CLEAN,
        LiveActivityKind::Build | LiveActivityKind::Script => &MacIcon::TERMINAL,
    }
}

fn slot_live_activity(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_live_activity {
        return None;
    }
    let act = s.hub.live_activities.first()?;
    let ratio = if act.progress_01.is_finite() { act.progress_01.clamp(0.0, 1.0) } else { 0.0 };
    let pct = format!("{}%", (ratio * 100.0).round() as u32);
    Some(
        chip_shell("island-slot-live-activity", slot_label(s.locale, IslandResidentKind::LiveActivity), palette)
            .child(icon(live_activity_icon(act.kind), 11.0).color(palette.accent_hud))
            .child(micro_bar(16.0, ratio, palette.accent_hud, palette.progress_track))
            .child(tnum_text(pct, 10.5, 620.0, palette.text_primary))
            .on_press(island_press(expand_only)),
    )
}

fn vslot_badge(key: &'static str, label: &'static str, glyph_el: El, val_el: El, palette: &IslandPalette) -> El {
    vchip_shell(key, label, palette).child(glyph_el).child(val_el)
}

fn render_vertical_slot(
    s: &NanoIslandState,
    kind: IslandResidentKind,
    palette: &IslandPalette,
) -> Option<El> {
    let lbl = slot_label(s.locale, kind);
    match kind {
        IslandResidentKind::Privacy => Some(
            vchip_shell("island-vslot-privacy", lbl, palette)
                .child(privacy_dots(s, palette, "island-v-privacy")?)
                .on_press(island_press(|st, tx| open_page_and_expand(st, ISLAND_PAGE_PRIVACY, tx))),
        ),
        IslandResidentKind::ImUnread => {
            if s.v2.show_im_side_wing {
                return None;
            }
            let total = total_im_unread(s);
            (total > 0).then(|| {
                vslot_badge("island-vslot-im", lbl, icon(&MacIcon::MESSAGE_DOT, 12.0).color(palette.accent_im), tnum_text(badge_count_text(total), 10.5, 680.0, palette.accent_danger), palette)
                    .on_press(island_press(|st, tx| open_page_and_expand(st, ISLAND_PAGE_MESSAGES, tx)))
            })
        }
        IslandResidentKind::Clock => {
            let c = s.hub.clock_text.trim();
            (s.v2.show_resident_clock && !c.is_empty()).then(|| {
                let mut shell = vchip_shell("island-vslot-clock", lbl, palette).gap(0.5);
                if let Some((hh, mm)) = c.split_once(':') {
                    shell = shell
                        .child(tnum_text(hh.trim(), 10.0, 660.0, palette.text_primary))
                        .child(tnum_text(mm.trim(), 9.5, 560.0, palette.text_secondary));
                } else {
                    shell = shell.child(
                        tnum_text(c, 9.5, 620.0, palette.text_primary).truncate().max_w(36.0),
                    );
                }
                shell.on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_CALENDAR, tx)
                }))
            })
        }
        IslandResidentKind::Weather => {
            let w = s.hub.weather_text.trim();
            (s.v2.show_resident_weather && !w.is_empty()).then(|| {
                let compact_w = w.split_whitespace().next().unwrap_or(w);
                vslot_badge(
                    "island-vslot-weather",
                    lbl,
                    icon(&MacIcon::SUN, 11.5).color(palette.accent_timer),
                    tnum_text(compact_w, 9.5, 560.0, palette.text_secondary)
                        .truncate()
                        .max_w(36.0),
                    palette,
                )
                .on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_CALENDAR, tx)
                }))
            })
        }
        IslandResidentKind::AiQuota => vslot_ai_quota(s, lbl, palette),
        IslandResidentKind::MediaLyric => {
            if !s.v2.show_resident_music_wave {
                return None;
            }
            let m = s.media.as_ref().filter(|m| m.playing)?;
            Some(
                vchip_shell("island-vslot-media", lbl, palette)
                    .child(render_waveform_bars(m.audio_levels, s.waveform_phase, m.playing, s.reduce_motion, 14.0, palette.waveform_bar))
                    .on_press(island_press(|st, tx| open_page_and_expand(st, ISLAND_PAGE_MEDIA, tx))),
            )
        }
        IslandResidentKind::Focus => {
            if !s.v2.show_resident_focus {
                return None;
            }
            let rem = s.hub.focus_remaining_text.trim();
            (!rem.is_empty()).then(|| {
                vslot_badge(
                    "island-vslot-focus",
                    lbl,
                    icon(&MacIcon::TIMER_RING, 11.5).color(palette.accent_timer),
                    tnum_text(rem, 9.5, 640.0, palette.accent_timer)
                        .truncate()
                        .max_w(36.0),
                    palette,
                )
                .on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_TODOS, tx)
                }))
            })
        }
        IslandResidentKind::Performance => vslot_performance(s, lbl, palette),
        IslandResidentKind::Bluetooth => vslot_bluetooth(s, lbl, palette),
        IslandResidentKind::LiveActivity => vslot_live_activity(s, lbl, palette),
    }
}

fn vslot_ai_quota(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_ai {
        return None;
    }
    let mut dots = row().gap(3.0).center();
    let mut count = 0usize;
    for (idx, q) in s.hub.ai.quotas.iter().filter(|q| q.pin_on_resident_bar).take(3).enumerate() {
        dots = dots.child(el().key(format!("island-vslot-ai-dot-{idx}")).size(6.0, 6.0).radius(3.0).fill(island_rgb_color(q.accent_rgb, 0.95)));
        count += 1;
    }
    (count > 0).then(|| {
        vslot_badge("island-vslot-ai", lbl, icon(&MacIcon::SPARKLES_AI, 11.5).color(palette.accent_ai), dots, palette)
            .on_press(island_press(|st, tx| open_page_and_expand(st, ISLAND_PAGE_AI_QUOTA, tx)))
    })
}

fn vslot_performance(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_performance {
        return None;
    }
    if !s.v2.enable_performance && !(s.config.show_network_speed && s.network.is_some()) {
        return None;
    }
    let cpu = if s.hub.perf.cpu_percent.is_finite() { s.hub.perf.cpu_percent.clamp(0.0, 100.0) } else { 0.0 };
    Some(
        vslot_badge("island-vslot-perf", lbl, icon(&MacIcon::CPU_PERF, 11.5).color(palette.accent_hud), tnum_text(format!("{cpu:.0}%"), 10.5, 600.0, palette.text_secondary), palette)
            .on_press(island_press(|st, tx| {
                let target = if st.v2.enable_performance { ISLAND_PAGE_PERFORMANCE } else { ISLAND_PAGE_NETWORK };
                open_page_and_expand(st, target, tx);
            })),
    )
}

fn vslot_bluetooth(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_bluetooth {
        return None;
    }
    let dev = s.hub.devices.wireless_devices.iter().find(|d| d.pin_on_resident_bar && d.connected)?;
    let (tint, pct) = bt_device_tint_pct(dev, palette);
    Some(
        vslot_badge("island-vslot-bt", lbl, icon(&MacIcon::HEADPHONES_BT, 11.5).color(tint), tnum_text(pct, 10.5, 600.0, tint), palette)
            .on_press(island_press(|st, tx| open_page_and_expand(st, ISLAND_PAGE_DEVICES, tx))),
    )
}

fn vslot_live_activity(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_live_activity {
        return None;
    }
    let act = s.hub.live_activities.first()?;
    let ratio = if act.progress_01.is_finite() { act.progress_01.clamp(0.0, 1.0) } else { 0.0 };
    Some(
        vslot_badge("island-vslot-live", lbl, icon(live_activity_icon(act.kind), 11.5).color(palette.accent_hud), tnum_text(format!("{}%", (ratio * 100.0).round() as u32), 10.5, 620.0, palette.text_primary), palette)
            .on_press(island_press(expand_only)),
    )
}

const fn slot_label(locale: UiLocale, kind: IslandResidentKind) -> &'static str {
    let (zh_cn, zh_tw, en) = match kind {
        IslandResidentKind::Privacy => ("隐私指示灯", "隱私指示燈", "Privacy Indicators"),
        IslandResidentKind::ImUnread => ("未读消息", "未讀訊息", "IM Unread"),
        IslandResidentKind::Clock => ("时钟", "時鐘", "Clock"),
        IslandResidentKind::Weather => ("天气", "天氣", "Weather"),
        IslandResidentKind::AiQuota => ("AI 额度", "AI 額度", "AI Quota"),
        IslandResidentKind::MediaLyric => ("媒体", "媒體", "Media"),
        IslandResidentKind::Focus => ("专注计时", "專注計時", "Focus Timer"),
        IslandResidentKind::Performance => ("性能监控", "效能監控", "Performance"),
        IslandResidentKind::Bluetooth => ("无线电量", "無線電量", "Wireless Battery"),
        IslandResidentKind::LiveActivity => ("实时活动", "即時活動", "Live Activity"),
    };
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_tw,
        UiLocale::ZhCn => zh_cn,
    }
}

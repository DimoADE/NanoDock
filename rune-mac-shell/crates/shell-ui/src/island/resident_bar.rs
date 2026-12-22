//! Reorderable compact resident status bar (`render_resident_slots`), vertical edge micro-rail
//! (`render_vertical_resident_slots`), and OLED pixel-shift helper (`compute_oled_shift_dip`).
//!
//! Pure declarative Rune UI with zero `unsafe`, zero platform imports, and zero inline color
//! literals (all colors come from [`IslandPalette`] or [`island_rgb_color`]).

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Spring, TextStyle, Tx, col, el, icon, row, text};
use shell_island_core::{
    AiQuotaEntry, IslandAction, IslandResidentKind, LiveActivityKind, SenseAction,
    WirelessDeviceEntry,
};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::i18n::UiLocale;

use super::capsule::render_waveform_bars;
use super::copy::island_copy;
use super::state::{
    ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MEDIA, ISLAND_PAGE_NETWORK,
    ISLAND_PAGE_PERFORMANCE, IslandPhase, NanoIslandState, format_network_rate,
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

/// Renders the reorderable horizontal compact resident slot bar according to `s.v2.resident_order`.
pub fn render_resident_slots(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let mut strip = row()
        .key("island-resident-bar").gap(5.0).center_y().shrink().min_w(0.0).motion(Spring::NONE);
    let mut rendered = 0usize;
    for kind in deduped_order(&s.v2.resident_order) {
        if let Some(slot) = render_horizontal_slot(s, kind, palette) {
            strip = strip.child(slot);
            rendered += 1;
        }
    }
    if rendered == 0 {
        strip = strip.child(
            row().key("island-resident-idle").gap(5.0).center_y()
                .child(icon(&MacIcon::ISLAND_PILL, 13.0).color(palette.text_secondary))
                .child(
                    text(island_copy(s.locale).island_name)
                        .font(TextStyle::new(11.0, 560.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .motion(Spring::NONE),
                ),
        );
    }
    strip
}

/// Renders the vertical stacked micro-capsule bar for `LeftVertical` and `RightVertical` docks.
pub fn render_vertical_resident_slots(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let mut stack = col()
        .key("island-vertical-resident-bar").w_full().gap(6.0).center().motion(Spring::NONE);
    let mut rendered = 0usize;
    for kind in deduped_order(&s.v2.resident_order) {
        if let Some(slot) = render_vertical_slot(s, kind, palette) {
            stack = stack.child(slot);
            rendered += 1;
        }
    }
    if rendered == 0 {
        stack = stack.child(
            el().key("island-vertical-resident-idle").size(28.0, 28.0).radius(14.0)
                .fill(palette.card_subtle_bg).center()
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
    state.active_tab_widget_id = Some(page_id.to_owned());
    expand_only(state, tx);
}

fn open_devices_subtab(state: &mut NanoIslandState, subtab: u8, tx: &mut Tx) {
    state.dispatch_hub_action(IslandAction::Sense(SenseAction::SetDevicesSubTab(subtab)));
    open_page_and_expand(state, ISLAND_PAGE_DEVICES, tx);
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

fn chip_shell(key: &'static str, label: &'static str, bg: Color, palette: &IslandPalette) -> El {
    row().key(key).role("button").label(label).h(22.0).px(7.0).gap(4.0)
        .radius(11.0).continuous_corners().fill(bg).hover(palette.pill_button_hover)
        .center_y().hit().motion(Spring::NONE)
}

fn vchip_shell(key: &'static str, label: &'static str, bg: Color, palette: &IslandPalette) -> El {
    col().key(key).role("button").label(label).w(32.0).py(4.0).gap(2.0)
        .radius(10.0).continuous_corners().fill(bg).hover(palette.pill_button_hover)
        .center().hit().motion(Spring::NONE)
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

fn total_im_unread(s: &NanoIslandState) -> u32 {
    s.hub.devices.im_unreads.iter().fold(0u32, |a, i| a.saturating_add(i.unread_count))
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
        chip_shell("island-slot-privacy", slot_label(s.locale, IslandResidentKind::Privacy), palette.card_subtle_bg, palette)
            .child(dots)
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_devices_subtab(state, 2, tx)),
    )
}

fn slot_im_unread(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let total = total_im_unread(s);
    if total == 0 {
        return None;
    }
    let badge = row().key("island-slot-im-badge").h(16.0).px(5.0).gap(3.0).radius(8.0)
        .fill(palette.accent_danger.alpha(0.18))
        .border(0.75, palette.accent_danger.alpha(0.55))
        .center_y()
        .child(el().size(4.5, 4.5).radius(2.25).fill(palette.accent_danger))
        .child(tnum_text(badge_count_text(total), 10.5, 680.0, palette.accent_danger));

    Some(
        chip_shell("island-slot-im-unread", slot_label(s.locale, IslandResidentKind::ImUnread), palette.card_subtle_bg, palette)
            .child(icon(&MacIcon::MESSAGE_DOT, 12.0).color(palette.accent_im))
            .child(badge)
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_devices_subtab(state, 1, tx)),
    )
}

fn slot_clock(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let clock = s.hub.clock_text.trim();
    if !s.v2.show_resident_clock || clock.is_empty() {
        return None;
    }
    let mut chip = chip_shell("island-slot-clock", slot_label(s.locale, IslandResidentKind::Clock), palette.card_subtle_bg, palette)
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
    Some(chip.on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(state, ISLAND_PAGE_DAILY, tx)))
}

fn slot_weather(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let weather = s.hub.weather_text.trim();
    if !s.v2.show_resident_weather || weather.is_empty() {
        return None;
    }
    Some(
        chip_shell("island-slot-weather", slot_label(s.locale, IslandResidentKind::Weather), palette.card_subtle_bg, palette)
            .child(icon(&MacIcon::SUN, 11.5).color(palette.accent_timer))
            .child(tnum_text(weather, 10.5, 560.0, palette.text_secondary).truncate().max_w(64.0))
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(state, ISLAND_PAGE_DAILY, tx)),
    )
}

fn slot_ai_quota(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let pinned: Vec<&AiQuotaEntry> = s.hub.ai.quotas.iter().filter(|q| q.pin_on_resident_bar).take(3).collect();
    if pinned.is_empty() {
        return None;
    }
    let mut chip = chip_shell("island-slot-ai-quota", slot_label(s.locale, IslandResidentKind::AiQuota), palette.card_subtle_bg, palette).gap(6.0);
    for (idx, q) in pinned.into_iter().enumerate() {
        let accent = island_rgb_color(q.accent_rgb, 0.95);
        let mut item = row().key(format!("island-slot-ai-item-{idx}")).gap(3.5).center_y()
            .child(el().size(6.0, 6.0).radius(3.0).fill(accent));
        if let Some(r) = q.primary_remaining_01 {
            let pct = format!("{}%", (if r.is_finite() { r.clamp(0.0, 1.0) } else { 0.0 } * 100.0).round() as u32);
            item = item.child(micro_bar(18.0, r, accent, palette.progress_track))
                .child(tnum_text(pct, 10.5, 600.0, palette.text_secondary));
        } else if !q.primary_text.trim().is_empty() {
            item = item.child(tnum_text(q.primary_text.trim(), 10.5, 580.0, palette.text_secondary).truncate().max_w(48.0));
        }
        chip = chip.child(item);
    }
    Some(chip.on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(state, ISLAND_PAGE_AI, tx)))
}

fn slot_media_lyric(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let media = s.media.as_ref()?;
    let line = if s.config.show_media_lyrics && !media.lyric_line.trim().is_empty() {
        media.lyric_line.trim()
    } else if !media.title.trim().is_empty() {
        media.title.trim()
    } else {
        island_copy(s.locale).now_playing
    };
    let leading = if media.playing {
        render_waveform_bars(media.audio_levels, s.waveform_phase, true, s.reduce_motion, 12.0, palette.waveform_bar)
    } else {
        icon(&MacIcon::WAVEFORM_MUSIC, 11.5).color(palette.accent_media)
    };
    Some(
        chip_shell("island-slot-media-lyric", slot_label(s.locale, IslandResidentKind::MediaLyric), palette.card_subtle_bg, palette)
            .shrink().min_w(0.0).child(leading)
            .child(text(line).font(TextStyle::new(11.0, 560.0)).color(palette.text_primary).truncate().max_w(132.0).min_w(0.0).motion(Spring::NONE))
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(state, ISLAND_PAGE_MEDIA, tx)),
    )
}

fn slot_focus(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let rem = s.hub.focus_remaining_text.trim();
    if rem.is_empty() {
        return None;
    }
    Some(
        chip_shell("island-slot-focus", slot_label(s.locale, IslandResidentKind::Focus), palette.accent_timer.alpha(0.15), palette)
            .child(icon(&MacIcon::TIMER_RING, 11.5).color(palette.accent_timer))
            .child(tnum_text(rem, 10.5, 640.0, palette.accent_timer))
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(state, ISLAND_PAGE_DAILY, tx)),
    )
}

fn slot_performance(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let has_perf = s.v2.enable_performance || s.hub.perf.cpu_percent > 0.0;
    let has_net = s.config.show_network_speed && (s.network.is_some() || s.hub.perf.down_kbps > 0.0);
    if !has_perf && !has_net {
        return None;
    }
    let cpu = if s.hub.perf.cpu_percent.is_finite() { s.hub.perf.cpu_percent.clamp(0.0, 100.0) } else { 0.0 };
    let down = s.network.map(|n| n.down_kbps).unwrap_or(s.hub.perf.down_kbps);
    Some(
        chip_shell("island-slot-performance", slot_label(s.locale, IslandResidentKind::Performance), palette.card_subtle_bg, palette)
            .child(icon(&MacIcon::CPU_PERF, 11.0).color(palette.accent_hud))
            .child(tnum_text(format!("{cpu:.0}%"), 10.5, 600.0, palette.text_secondary))
            .child(el().size(1.0, 10.0).fill(palette.divider))
            .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 10.5).color(palette.accent_network_down))
            .child(tnum_text(format_network_rate(down), 10.5, 580.0, palette.text_secondary))
            .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
                let target = if state.v2.enable_performance { ISLAND_PAGE_PERFORMANCE } else { ISLAND_PAGE_NETWORK };
                open_page_and_expand(state, target, tx);
            }),
    )
}

fn bt_device_tint_pct(dev: &WirelessDeviceEntry, palette: &IslandPalette) -> (Color, String) {
    let low = dev.low_battery || dev.battery_percent.is_some_and(|p| p <= 20);
    let tint = if low { palette.accent_danger } else { palette.text_secondary };
    let pct = dev.battery_percent.map_or_else(|| "--".to_owned(), |p| format!("{p}%"));
    (tint, pct)
}

fn slot_bluetooth(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let pinned: Vec<&WirelessDeviceEntry> = s.hub.devices.wireless_devices.iter()
        .filter(|d| d.pin_on_resident_bar && d.connected).take(2).collect();
    if pinned.is_empty() {
        return None;
    }
    let mut chip = chip_shell("island-slot-bluetooth", slot_label(s.locale, IslandResidentKind::Bluetooth), palette.card_subtle_bg, palette).gap(5.0);
    for (idx, dev) in pinned.into_iter().enumerate() {
        let (tint, pct) = bt_device_tint_pct(dev, palette);
        chip = chip.child(
            row().key(format!("island-slot-bt-item-{idx}")).gap(2.5).center_y()
                .child(icon(&MacIcon::HEADPHONES_BT, 11.0).color(tint))
                .child(tnum_text(pct, 10.5, 600.0, tint)),
        );
    }
    Some(chip.on_press(|state: &mut NanoIslandState, tx: &mut Tx| open_devices_subtab(state, 0, tx)))
}

fn live_activity_icon(kind: LiveActivityKind) -> &'static Icon {
    match kind {
        LiveActivityKind::Archive => &MacIcon::ARCHIVE_BOX,
        LiveActivityKind::FileCopy => &MacIcon::DOC,
        LiveActivityKind::AppUpdate => &MacIcon::DOWNLOAD_CIRCLE,
        LiveActivityKind::AppClean => &MacIcon::BROOM_CLEAN,
    }
}

fn slot_live_activity(s: &NanoIslandState, palette: &IslandPalette) -> Option<El> {
    let act = s.hub.live_activities.first()?;
    let ratio = if act.progress_01.is_finite() { act.progress_01.clamp(0.0, 1.0) } else { 0.0 };
    let pct = format!("{}%", (ratio * 100.0).round() as u32);
    Some(
        chip_shell("island-slot-live-activity", slot_label(s.locale, IslandResidentKind::LiveActivity), palette.accent_hud.alpha(0.15), palette)
            .child(icon(live_activity_icon(act.kind), 11.0).color(palette.accent_hud))
            .child(micro_bar(18.0, ratio, palette.accent_hud, palette.progress_track))
            .child(tnum_text(pct, 10.5, 620.0, palette.text_primary))
            .on_press(expand_only),
    )
}

fn vslot_badge(
    key: &'static str,
    label: &'static str,
    bg: Color,
    glyph_el: El,
    val_el: El,
    palette: &IslandPalette,
) -> El {
    vchip_shell(key, label, bg, palette).child(glyph_el).child(val_el)
}

fn render_vertical_slot(
    s: &NanoIslandState,
    kind: IslandResidentKind,
    palette: &IslandPalette,
) -> Option<El> {
    let lbl = slot_label(s.locale, kind);
    match kind {
        IslandResidentKind::Privacy => Some(
            vchip_shell("island-vslot-privacy", lbl, palette.card_subtle_bg, palette)
                .child(privacy_dots(s, palette, "island-v-privacy")?)
                .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_devices_subtab(st, 2, tx)),
        ),
        IslandResidentKind::ImUnread => {
            let total = total_im_unread(s);
            (total > 0).then(|| {
                vslot_badge("island-vslot-im", lbl, palette.card_subtle_bg, icon(&MacIcon::MESSAGE_DOT, 12.0).color(palette.accent_im), tnum_text(badge_count_text(total), 10.5, 680.0, palette.accent_danger), palette)
                    .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_devices_subtab(st, 1, tx))
            })
        }
        IslandResidentKind::Clock => {
            let c = s.hub.clock_text.trim();
            (s.v2.show_resident_clock && !c.is_empty()).then(|| {
                vchip_shell("island-vslot-clock", lbl, palette.card_subtle_bg, palette)
                    .child(tnum_text(c, 10.5, 620.0, palette.text_primary).truncate().max_w(30.0))
                    .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(st, ISLAND_PAGE_DAILY, tx))
            })
        }
        IslandResidentKind::Weather => {
            let w = s.hub.weather_text.trim();
            (s.v2.show_resident_weather && !w.is_empty()).then(|| {
                vslot_badge("island-vslot-weather", lbl, palette.card_subtle_bg, icon(&MacIcon::SUN, 11.5).color(palette.accent_timer), tnum_text(w, 10.5, 560.0, palette.text_secondary).truncate().max_w(30.0), palette)
                    .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(st, ISLAND_PAGE_DAILY, tx))
            })
        }
        IslandResidentKind::AiQuota => vslot_ai_quota(s, lbl, palette),
        IslandResidentKind::MediaLyric => {
            let m = s.media.as_ref()?;
            Some(
                vchip_shell("island-vslot-media", lbl, palette.card_subtle_bg, palette)
                    .child(render_waveform_bars(m.audio_levels, s.waveform_phase, m.playing, s.reduce_motion, 14.0, palette.waveform_bar))
                    .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(st, ISLAND_PAGE_MEDIA, tx)),
            )
        }
        IslandResidentKind::Focus => {
            let rem = s.hub.focus_remaining_text.trim();
            (!rem.is_empty()).then(|| {
                vslot_badge("island-vslot-focus", lbl, palette.accent_timer.alpha(0.15), icon(&MacIcon::TIMER_RING, 11.5).color(palette.accent_timer), tnum_text(rem, 10.5, 640.0, palette.accent_timer).truncate().max_w(30.0), palette)
                    .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(st, ISLAND_PAGE_DAILY, tx))
            })
        }
        IslandResidentKind::Performance => vslot_performance(s, lbl, palette),
        IslandResidentKind::Bluetooth => vslot_bluetooth(s, lbl, palette),
        IslandResidentKind::LiveActivity => vslot_live_activity(s, lbl, palette),
    }
}

fn vslot_ai_quota(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    let mut dots = row().gap(3.0).center();
    let mut count = 0usize;
    for (idx, q) in s.hub.ai.quotas.iter().filter(|q| q.pin_on_resident_bar).take(3).enumerate() {
        dots = dots.child(el().key(format!("island-vslot-ai-dot-{idx}")).size(6.0, 6.0).radius(3.0).fill(island_rgb_color(q.accent_rgb, 0.95)));
        count += 1;
    }
    (count > 0).then(|| {
        vslot_badge("island-vslot-ai", lbl, palette.card_subtle_bg, icon(&MacIcon::SPARKLES_AI, 11.5).color(palette.accent_ai), dots, palette)
            .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_page_and_expand(st, ISLAND_PAGE_AI, tx))
    })
}

fn vslot_performance(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.enable_performance && !(s.config.show_network_speed && s.network.is_some()) {
        return None;
    }
    let cpu = if s.hub.perf.cpu_percent.is_finite() { s.hub.perf.cpu_percent.clamp(0.0, 100.0) } else { 0.0 };
    Some(
        vslot_badge("island-vslot-perf", lbl, palette.card_subtle_bg, icon(&MacIcon::CPU_PERF, 11.5).color(palette.accent_hud), tnum_text(format!("{cpu:.0}%"), 10.5, 600.0, palette.text_secondary), palette)
            .on_press(|st: &mut NanoIslandState, tx: &mut Tx| {
                let target = if st.v2.enable_performance { ISLAND_PAGE_PERFORMANCE } else { ISLAND_PAGE_NETWORK };
                open_page_and_expand(st, target, tx);
            }),
    )
}

fn vslot_bluetooth(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    let dev = s.hub.devices.wireless_devices.iter().find(|d| d.pin_on_resident_bar && d.connected)?;
    let (tint, pct) = bt_device_tint_pct(dev, palette);
    Some(
        vslot_badge("island-vslot-bt", lbl, palette.card_subtle_bg, icon(&MacIcon::HEADPHONES_BT, 11.5).color(tint), tnum_text(pct, 10.5, 600.0, tint), palette)
            .on_press(|st: &mut NanoIslandState, tx: &mut Tx| open_devices_subtab(st, 0, tx)),
    )
}

fn vslot_live_activity(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    let act = s.hub.live_activities.first()?;
    let ratio = if act.progress_01.is_finite() { act.progress_01.clamp(0.0, 1.0) } else { 0.0 };
    Some(
        vslot_badge("island-vslot-live", lbl, palette.accent_hud.alpha(0.15), icon(live_activity_icon(act.kind), 11.5).color(palette.accent_hud), tnum_text(format!("{}%", (ratio * 100.0).round() as u32), 10.5, 620.0, palette.text_primary), palette)
            .on_press(expand_only),
    )
}

const fn slot_label(locale: UiLocale, kind: IslandResidentKind) -> &'static str {
    let (zh_cn, zh_tw, en) = match kind {
        IslandResidentKind::Privacy => ("隐私指示灯", "隱私指示燈", "Privacy Indicators"),
        IslandResidentKind::ImUnread => ("未读消息", "未讀訊息", "IM Unread"),
        IslandResidentKind::Clock => ("时钟", "時鐘", "Clock"),
        IslandResidentKind::Weather => ("天气", "天氣", "Weather"),
        IslandResidentKind::AiQuota => ("AI 额度", "AI 額度", "AI Quota"),
        IslandResidentKind::MediaLyric => ("媒体与歌词", "媒體與歌詞", "Media & Lyrics"),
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

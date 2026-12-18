//! One-time Liquid Glass recommendation modal shown when opening NanoDock Settings
//! while NanoArchive is disabled so existing system archivers (e.g. 7-Zip) are never
//! silently preempted without explicit user consent.

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};

use crate::UiLocale;
use crate::colors::{
    FloatingElevation, apply_floating_elevation_shadow,
    apply_popover_dual_hairline_bezel_with_accessibility, files_colors,
};

use super::{Change, SettingsState};

/// Data driving the one-time NanoArchive recommendation modal inside Settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveRecommendPrompt {
    /// Names of third-party archivers detected on this machine (e.g. `"7-Zip"`, `"WinRAR"`).
    pub detected_tools: Vec<String>,
}

struct PromptCopy {
    title: &'static str,
    badge: &'static str,
    detected_prefix: &'static str,
    detected_suffix: &'static str,
    body: &'static str,
    bullet_1: &'static str,
    bullet_2: &'static str,
    bullet_3: &'static str,
    btn_later: &'static str,
    btn_enable: &'static str,
}

const fn copy_for(locale: UiLocale) -> PromptCopy {
    match locale {
        UiLocale::EnUs => PromptCopy {
            title: "Try NanoArchive",
            badge: "Pure Rust · Zero Preemption",
            detected_prefix: "Detected on this PC:",
            detected_suffix: "— left disabled to avoid conflicts",
            body: "We recommend NanoArchive, a fast and efficient pure-Rust archive manager with Smart Extract, anti-garbled encoding recovery, and deep NanoFiles integration. Enable it and replace your system archiver in one click?",
            bullet_1: "Registers per-user file associations (ZIP / 7z / RAR / TAR.ZST) without admin UAC",
            bullet_2: "Adds Explorer & NanoFiles right-click Smart Extract and Quick Compress actions",
            bullet_3: "Automatically backs up existing associations so you can restore anytime",
            btn_later: "Not Now",
            btn_enable: "Enable & Replace",
        },
        UiLocale::ZhTw | UiLocale::ZhHk => PromptCopy {
            title: "推薦使用 NanoArchive",
            badge: "純 Rust 高效能 · 不搶占現有軟體",
            detected_prefix: "偵測到本機已安裝：",
            detected_suffix: "· 暫未預設啟用",
            body: "推薦使用高效能、高效率的純 Rust 原生壓縮軟體 NanoArchive，支援智慧防套娃解壓、防亂碼編碼切換與 NanoFiles 深度聯動。是否一鍵啟用並替換系統壓縮軟體？",
            bullet_1: "寫入使用者級系統登錄檔並關聯常見格式（ZIP / 7z / RAR / TAR.ZST 等），免管理員權限",
            bullet_2: "立即開啟資源管理器與 NanoFiles 右鍵「智慧解壓 / 快速解壓 / 快速壓縮 / 智慧壓縮」",
            bullet_3: "自動備份原有系統關聯，隨時可在設定頁一鍵還原",
            btn_later: "暫不啟用",
            btn_enable: "一鍵啟用並替換",
        },
        UiLocale::ZhCn => PromptCopy {
            title: "推荐使用 NanoArchive",
            badge: "纯 Rust 高性能 · 尊重现有软件",
            detected_prefix: "检测到本机已安装：",
            detected_suffix: "· 暂未默认启用",
            body: "推荐使用高性能高效率的纯 Rust 原生压缩软件 NanoArchive，支持智能防套娃解压、防乱码编码切换与 NanoFiles 深度联动。是否一键启用并替换系统压缩软件？",
            bullet_1: "自动注册用户级系统注册表并关联常见压缩格式（ZIP / 7z / RAR / TAR.ZST 等），免管理员权限",
            bullet_2: "立即开启资源管理器与 NanoFiles 右键「智能解压 / 快速解压 / 快速压缩 / 智能压缩」",
            bullet_3: "自动备份原有系统关联，随时可在 NanoArchive 设置页一键恢复",
            btn_later: "暂不启用",
            btn_enable: "一键启用并替换",
        },
    }
}

/// Builds the centered Liquid Glass recommendation modal overlay when `s.archive_recommend_prompt`
/// is active.
pub(super) fn build_overlay(s: &SettingsState, theme: &MacTheme) -> Option<El> {
    let prompt = s.archive_recommend_prompt.as_ref()?;
    let copy = copy_for(s.data.locale);
    let p = theme.palette();
    let accent = theme.accent_color();
    let colors = files_colors(theme.dark, theme.reduce_transparency);
    let green = MacAccent::Green.color(theme.dark, theme.high_contrast);
    let amber = MacAccent::Orange.color(theme.dark, theme.high_contrast);

    let header = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(
            el().size(42.0, 42.0)
                .radius(11.0)
                .continuous_corners()
                .fill(accent.alpha(if theme.dark { 0.24 } else { 0.14 }))
                .center()
                .child(icon(&MacIcon::ARCHIVE_BOX, 22.0).color(accent).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(copy.title)
                        .font(TextStyle::new(15.5, 650.0))
                        .color(p.label_primary),
                )
                .child(
                    text(copy.badge)
                        .font(TextStyle::new(11.5, 520.0))
                        .color(accent),
                ),
        );

    let mut content = col()
        .key("settings-archive-prompt-body")
        .w_full()
        .px(20.0)
        .py(18.0)
        .gap(12.0)
        .child(header);

    if !prompt.detected_tools.is_empty() {
        let joined = prompt.detected_tools.join(" / ");
        let banner_text = if s.data.locale == UiLocale::EnUs {
            format!("{} {joined} {}", copy.detected_prefix, copy.detected_suffix)
        } else {
            format!("{}{joined} {}", copy.detected_prefix, copy.detected_suffix)
        };
        content = content.child(
            row()
                .key("settings-archive-prompt-detected")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(7.0)
                .center_y()
                .radius(8.0)
                .fill(amber.alpha(if theme.dark { 0.18 } else { 0.11 }))
                .border(theme.hairline_dip(), amber.alpha(0.32))
                .child(icon(&MacIcon::INFO_CIRCLE, 13.0).color(amber).a11y_hidden())
                .child(
                    text(banner_text)
                        .font(TextStyle::new(11.5, 540.0))
                        .color(p.label_primary)
                        .wrap()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    content = content
        .child(
            text(copy.body)
                .font(TextStyle::new(12.5, 450.0))
                .color(p.label_secondary)
                .wrap()
                .w_full()
                .min_w(0.0),
        )
        .child(
            col()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(7.0)
                .radius(10.0)
                .continuous_corners()
                .fill(colors.input_well_bg)
                .border(theme.hairline_dip(), colors.hairline)
                .child(bullet_row(copy.bullet_1, green, theme))
                .child(bullet_row(copy.bullet_2, green, theme))
                .child(bullet_row(copy.bullet_3, green, theme)),
        )
        .child(
            row()
                .key("settings-archive-prompt-actions")
                .w_full()
                .pt(4.0)
                .gap(8.0)
                .center_y()
                .child(spacer())
                .child(
                    MacButton::new(copy.btn_later)
                        .key("settings-archive-prompt-dismiss")
                        .on_press(|st: &mut SettingsState| {
                            st.archive_recommend_prompt = None;
                            st.send(Change::ArchiveDismissRecommendation);
                        })
                        .build(theme),
                )
                .child(
                    MacButton::new(copy.btn_enable)
                        .key("settings-archive-prompt-enable")
                        .icon(&MacIcon::SPARKLES)
                        .role(ButtonRole::Prominent)
                        .on_press(|st: &mut SettingsState| {
                            st.archive_recommend_prompt = None;
                            st.send(Change::ArchiveEnableAndReplace);
                        })
                        .build(theme),
                ),
        );

    let card = el()
        .key("settings-archive-prompt-card")
        .w(456.0)
        .radius(16.0)
        .continuous_corners()
        .fill(theme.window_bg());
    let card = apply_floating_elevation_shadow(card, FloatingElevation::Panel, theme.dark);
    let card = apply_popover_dual_hairline_bezel_with_accessibility(
        card,
        theme.dpi_scale,
        theme.dark,
        theme.reduce_transparency,
    )
    .child(content);

    Some(
        el().key("settings-archive-prompt-backdrop")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(Color::BLACK.alpha(if theme.dark { 0.44 } else { 0.24 }))
            .center()
            .child(card),
    )
}

fn bullet_row(label: &'static str, tint: Color, theme: &MacTheme) -> El {
    row()
        .w_full()
        .gap(7.0)
        .center_y()
        .child(icon(&MacIcon::CHECKMARK_CIRCLE, 12.5).color(tint).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(11.5, 460.0))
                .color(theme.palette().label_primary)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rune::{Env, Runtime};

    use super::*;
    use crate::settings_window::{SIZE, view};

    #[test]
    fn recommend_modal_renders_all_modes_and_emits_enable_and_dismiss_changes() {
        for (dark, rt_mode) in [(false, false), (true, false), (true, true)] {
            let events = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&events);
            let mut state = SettingsState {
                on_change: Some(Arc::new(move |ev| log.lock().unwrap().push(ev))),
                archive_recommend_prompt: Some(ArchiveRecommendPrompt {
                    detected_tools: vec!["7-Zip".into()],
                }),
                ..Default::default()
            };
            state.data.dark = dark;
            state.data.reduce_transparency = rt_mode;

            let mut rt = Runtime::new(state, view, SIZE, Env::new(dark, 1.0));
            rt.frame(0.0);
            assert!(rt.find("settings-archive-prompt-card").is_some());
            assert!(rt.find("settings-archive-prompt-detected").is_some());

            // Clicking Enable & Replace emits ArchiveEnableAndReplace and closes modal.
            let (x, y) = rt.find("settings-archive-prompt-enable").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.1);
            assert!(rt.state.archive_recommend_prompt.is_none());
            assert!(matches!(
                events.lock().unwrap().last(),
                Some(Change::ArchiveEnableAndReplace)
            ));

            // Re-open and click Not Now -> emits ArchiveDismissRecommendation and closes modal.
            rt.update(|st, _| {
                st.archive_recommend_prompt = Some(ArchiveRecommendPrompt {
                    detected_tools: vec!["7-Zip".into(), "WinRAR".into()],
                });
            });
            rt.frame(0.2);
            let (dx, dy) = rt.find("settings-archive-prompt-dismiss").unwrap();
            rt.pointer_down(dx, dy);
            rt.pointer_up(dx, dy);
            rt.frame(0.3);
            assert!(rt.state.archive_recommend_prompt.is_none());
            assert!(matches!(
                events.lock().unwrap().last(),
                Some(Change::ArchiveDismissRecommendation)
            ));
        }
    }
}

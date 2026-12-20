//! Centered Liquid Glass software-update modal dialog triggered when clicking the top-right
//! NanoDock update reminder notification card.
//!
//! Pure declarative Rune UI (`#![forbid(unsafe_code)]`, zero Win32 dependencies):
//! - Shows version upgrade summary (`vCurrent → vNext`) and scrollable release notes.
//! - Left footer: native `MacCheckbox` for `"下次自动更新，不再提醒"`.
//! - Right footer: `"跳过本次更新"` and prominent `"更新并重启"` buttons.

use std::sync::Arc;

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, CheckState, MacButton, MacCheckbox};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use rune::{Color, Cx, El, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use crate::UiLocale;
use crate::colors::{
    FloatingElevation, apply_floating_elevation_shadow,
    apply_popover_dual_hairline_bezel_with_accessibility, files_colors, popover_separator,
};
use crate::RgbaImage;

/// Renders the official Porcelain Minimal NanoDock brand icon (`nanodock.svg` geometry) as a
/// straight-alpha `96×96` RGBA bitmap via deterministic 4×4 supersampled SDF evaluation.
///
/// Maps the canonical `[16..240]` icon body full-bleed onto the tile so it aligns cleanly with
/// Liquid Glass Toast Banner icon clipping while obeying Gate 24 (zero embedded raster assets).
pub fn nanodock_brand_icon_rgba() -> RgbaImage {
    const SIZE: u32 = 96;
    const OFFSETS: [f32; 4] = [-0.375, -0.125, 0.125, 0.375];
    const BG_TOP: [f32; 3] = [1.0, 1.0, 1.0];
    const BG_BOT: [f32; 3] = [231.0 / 255.0, 229.0 / 255.0, 228.0 / 255.0];
    const CHARCOAL: [f32; 3] = [24.0 / 255.0, 24.0 / 255.0, 27.0 / 255.0];
    const ACCENT_ORANGE: [f32; 3] = [234.0 / 255.0, 88.0 / 255.0, 12.0 / 255.0];

    #[inline]
    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    #[inline]
    fn blend_over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
        let out_a = src[3] + dst[3] * (1.0 - src[3]);
        if out_a <= 1e-6 {
            return [0.0; 4];
        }
        let inv = 1.0 - src[3];
        [
            (src[0] * src[3] + dst[0] * dst[3] * inv) / out_a,
            (src[1] * src[3] + dst[1] * dst[3] * inv) / out_a,
            (src[2] * src[3] + dst[2] * dst[3] * inv) / out_a,
            out_a,
        ]
    }

    #[inline]
    fn sd_rounded_rect(x: f32, y: f32, left: f32, top: f32, w: f32, h: f32, r: f32) -> f32 {
        let cx = left + w * 0.5;
        let cy = top + h * 0.5;
        let qx = (x - cx).abs() - (w * 0.5 - r);
        let qy = (y - cy).abs() - (h * 0.5 - r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }

    #[inline]
    fn sample(x: f32, y: f32, aa: f32) -> [f32; 4] {
        let t_y = ((y - 16.0) / 224.0).clamp(0.0, 1.0);
        let mut col = [
            BG_TOP[0] + (BG_BOT[0] - BG_TOP[0]) * t_y,
            BG_TOP[1] + (BG_BOT[1] - BG_TOP[1]) * t_y,
            BG_TOP[2] + (BG_BOT[2] - BG_TOP[2]) * t_y,
            1.0,
        ];
        // Subtle charcoal rim along inner edge of the rounded tile.
        let d_rim = sd_rounded_rect(x, y, 17.5, 17.5, 221.0, 221.0, 52.5).abs() - 1.5;
        let rim_cov = 1.0 - smoothstep(-aa, aa, d_rim);
        if rim_cov > 0.0 {
            col = blend_over(col, [CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], 0.11 * rim_cov]);
        }
        // Minimal charcoal Dock pill: x=48..208, y=146..190, rx=22.
        let dock_cov = 1.0 - smoothstep(-aa, aa, sd_rounded_rect(x, y, 48.0, 146.0, 160.0, 44.0, 22.0));
        if dock_cov > 0.0 {
            col = blend_over(col, [CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], dock_cov]);
        }
        // Left & right monochrome tiles: y=102, 30x30, rx=9, charcoal @ 22%.
        for left in [66.0_f32, 160.0_f32] {
            let cov = 1.0 - smoothstep(-aa, aa, sd_rounded_rect(x, y, left, 102.0, 30.0, 30.0, 9.0));
            if cov > 0.0 {
                col = blend_over(col, [CHARCOAL[0], CHARCOAL[1], CHARCOAL[2], 0.22 * cov]);
            }
        }
        // Center warm orange focal tile: x=108, y=88, 40x40, rx=12, #EA580C.
        let mid_cov = 1.0 - smoothstep(-aa, aa, sd_rounded_rect(x, y, 108.0, 88.0, 40.0, 40.0, 12.0));
        if mid_cov > 0.0 {
            col = blend_over(
                col,
                [ACCENT_ORANGE[0], ACCENT_ORANGE[1], ACCENT_ORANGE[2], mid_cov],
            );
        }
        // Crisp white active dot inside dark dock pill: cx=128, cy=168, r=6.
        let dot_cov = 1.0 - smoothstep(-aa, aa, (x - 128.0).hypot(y - 168.0) - 6.0);
        if dot_cov > 0.0 {
            col = blend_over(col, [1.0, 1.0, 1.0, dot_cov]);
        }
        col
    }

    let scale = 224.0 / SIZE as f32;
    let aa = 0.65 * scale;
    let mut out = vec![0u8; (SIZE as usize) * (SIZE as usize) * 4];
    for py in 0..SIZE {
        for px in 0..SIZE {
            let (mut ar, mut ag, mut ab, mut aa_sum) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for oy in OFFSETS {
                let y = 16.0 + (py as f32 + 0.5 + oy) * scale;
                for ox in OFFSETS {
                    let x = 16.0 + (px as f32 + 0.5 + ox) * scale;
                    let s = sample(x, y, aa);
                    ar += s[0] * s[3];
                    ag += s[1] * s[3];
                    ab += s[2] * s[3];
                    aa_sum += s[3];
                }
            }
            let a_avg = aa_sum * (1.0 / 16.0);
            let (r, g, b) = if aa_sum > 1e-6 {
                (
                    (ar / aa_sum).clamp(0.0, 1.0),
                    (ag / aa_sum).clamp(0.0, 1.0),
                    (ab / aa_sum).clamp(0.0, 1.0),
                )
            } else {
                (0.0, 0.0, 0.0)
            };
            let idx = ((py * SIZE + px) * 4) as usize;
            out[idx] = (r * 255.0).round() as u8;
            out[idx + 1] = (g * 255.0).round() as u8;
            out[idx + 2] = (b * 255.0).round() as u8;
            out[idx + 3] = (a_avg.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    RgbaImage::new(SIZE, SIZE, out).expect("96x96 RGBA buffer length matches dimensions")
}

/// Logical card dimensions (excluding transparent outer shadow margin).
pub const UPDATE_PROMPT_CARD_SIZE_DIP: (f32, f32) = (520.0, 420.0);

/// Outer transparent margin so elevation shadows never clip against the borderless HWND.
pub const UPDATE_PROMPT_SHADOW_MARGIN_DIP: f32 = 28.0;

/// Full borderless canvas dimensions of the centered `"update_prompt"` window.
pub const UPDATE_PROMPT_SIZE_DIP: (f32, f32) = (
    UPDATE_PROMPT_CARD_SIZE_DIP.0 + UPDATE_PROMPT_SHADOW_MARGIN_DIP * 2.0,
    UPDATE_PROMPT_CARD_SIZE_DIP.1 + UPDATE_PROMPT_SHADOW_MARGIN_DIP * 2.0,
);

/// Semantic actions emitted by [`update_prompt_view`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePromptAction {
    /// User toggled `"下次自动更新，不再提醒"`.
    ToggleAutoInstall(bool),
    /// User clicked `"跳过本次更新"`.
    SkipVersion { auto_install_next_time: bool },
    /// User clicked `"更新并重启"`.
    UpdateAndRestart { auto_install_next_time: bool },
    /// User dismissed the dialog via the close button without skipping this release.
    Close,
}

/// Callback invoked when the user interacts with the centered update modal.
pub type UpdatePromptActionCallback = Arc<dyn Fn(UpdatePromptAction) + Send + Sync>;

/// Live execution phase displayed inside the centered update dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdatePromptPhase {
    #[default]
    Ready,
    Downloading {
        percent: u8,
    },
    Verifying,
    Installing,
    Error(String),
}

impl UpdatePromptPhase {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Downloading { .. } | Self::Verifying | Self::Installing
        )
    }
}

/// State backing the centered software-update prompt window.
#[derive(Clone)]
pub struct UpdatePromptState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub current_version: String,
    pub target_version: String,
    pub target_tag: String,
    pub published_at: String,
    pub release_notes: String,
    pub auto_install_next_time: bool,
    pub phase: UpdatePromptPhase,
    pub on_action: Option<UpdatePromptActionCallback>,
}

impl Default for UpdatePromptState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: false,
            reduce_transparency: false,
            current_version: "0.1.6".into(),
            target_version: "0.2.0".into(),
            target_tag: "v0.2.0".into(),
            published_at: String::new(),
            release_notes: String::new(),
            auto_install_next_time: false,
            phase: UpdatePromptPhase::Ready,
            on_action: None,
        }
    }
}

impl UpdatePromptState {
    /// Populates realistic sample update notes for offline snapshots & visual review.
    pub fn sample(locale: UiLocale, dark: bool, reduce_transparency: bool) -> Self {
        let notes = match locale {
            UiLocale::EnUs => concat!(
                "### What's New\n",
                "- Optimized Settings Component Manager with spacious two-column cards and NanoSearch support\n",
                "- Localized sidebar section titles for clearer everyday navigation\n",
                "- Added hourly background update polling with centered release notes dialog and silent auto-update option\n",
                "### Fixes & Polish\n",
                "- Improved Liquid Glass contrast under Light, Dark, and Reduce Transparency modes"
            ),
            UiLocale::ZhTw | UiLocale::ZhHk => concat!(
                "### 本次更新重點\n",
                "- 最佳化「設定 - 組件管理」雙欄寬敞卡片版面，新增 NanoCenter 與 NanoSearch 開關\n",
                "- 設定左側導覽分組全面中文化，檔案管理員、工作管理員、截圖工具一目了然\n",
                "- 新增每小時自動輪詢檢查更新，點擊右上角通知卡片即可檢視版本公告並一鍵更新重啟\n",
                "### 修復與改進\n",
                "- 提升亮色、暗色與降低透明度三種外觀下的視覺層次與對比度"
            ),
            UiLocale::ZhCn => concat!(
                "### 本次更新亮点\n",
                "- 优化「设置 - 组件管理」双栏舒展卡片布局，新增 NanoCenter 开始菜单与 NanoSearch 全局文件搜索\n",
                "- 设置左侧栏分组全面中文化，文件管理器、任务管理器、截图工具一目了然\n",
                "- 新增每小时一次自动轮询检查更新，点击右上角通知卡片查看更新公告并支持一键更新重启\n",
                "### 修复与体验优化\n",
                "- 优化亮色、暗色与降低透明度三种外观下的液态玻璃层次与对比度"
            ),
        };
        Self {
            locale,
            dark,
            reduce_transparency,
            current_version: "0.1.6".into(),
            target_version: "0.2.0".into(),
            target_tag: "v0.2.0".into(),
            published_at: "2026-12-20T08:00:00Z".into(),
            release_notes: notes.into(),
            auto_install_next_time: false,
            phase: UpdatePromptPhase::Ready,
            on_action: None,
        }
    }

    fn emit(&self, action: UpdatePromptAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }
}

struct PromptCopy {
    title: &'static str,
    current_prefix: &'static str,
    notes_heading: &'static str,
    empty_notes: &'static str,
    checkbox_auto_install: &'static str,
    btn_skip: &'static str,
    btn_update_restart: &'static str,
    btn_updating: &'static str,
    close_label: &'static str,
}

const fn copy_for(locale: UiLocale) -> PromptCopy {
    match locale {
        UiLocale::EnUs => PromptCopy {
            title: "NanoDock Update Available",
            current_prefix: "Current",
            notes_heading: "Release Notes",
            empty_notes: "This release includes stability improvements and bug fixes.",
            checkbox_auto_install: "Auto-update next time, don't remind me",
            btn_skip: "Skip This Update",
            btn_update_restart: "Update & Restart",
            btn_updating: "Updating…",
            close_label: "Close",
        },
        UiLocale::ZhTw | UiLocale::ZhHk => PromptCopy {
            title: "發現 NanoDock 新版本",
            current_prefix: "目前版本",
            notes_heading: "更新公告",
            empty_notes: "本次更新包含功能最佳化與已知問題修復，建議立即升級以獲得最佳體驗。",
            checkbox_auto_install: "下次自動更新，不再提醒",
            btn_skip: "跳過本次更新",
            btn_update_restart: "更新並重啟",
            btn_updating: "正在更新…",
            close_label: "關閉",
        },
        UiLocale::ZhCn => PromptCopy {
            title: "发现 NanoDock 新版本",
            current_prefix: "当前版本",
            notes_heading: "更新公告",
            empty_notes: "本次更新包含体验优化与稳定性修复，建议立即更新以获得最新功能。",
            checkbox_auto_install: "下次自动更新，不再提醒",
            btn_skip: "跳过本次更新",
            btn_update_restart: "更新并重启",
            btn_updating: "正在更新…",
            close_label: "关闭",
        },
    }
}

fn phase_status_text(phase: &UpdatePromptPhase, locale: UiLocale, tag: &str) -> Option<(String, Option<f32>, bool)> {
    match phase {
        UpdatePromptPhase::Ready => None,
        UpdatePromptPhase::Downloading { percent } => {
            let msg = match locale {
                UiLocale::ZhCn => format!("正在下载 {tag} 安装包 ({percent}%)…"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("正在下載 {tag} 安裝檔 ({percent}%)…"),
                UiLocale::EnUs => format!("Downloading {tag} ({percent}%)…"),
            };
            Some((msg, Some((*percent as f32 / 100.0).clamp(0.0, 1.0)), false))
        }
        UpdatePromptPhase::Verifying => {
            let msg = match locale {
                UiLocale::ZhCn => format!("正在校验 {tag} 安装包完整性…"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("正在驗證 {tag} 安裝檔完整性…"),
                UiLocale::EnUs => format!("Verifying {tag} package integrity…"),
            };
            Some((msg, Some(1.0), false))
        }
        UpdatePromptPhase::Installing => {
            let msg = match locale {
                UiLocale::ZhCn => "准备完成，正在启动更新程序并重启 NanoDock…".into(),
                UiLocale::ZhTw | UiLocale::ZhHk => "準備完成，正在啟動更新程式並重啟 NanoDock…".into(),
                UiLocale::EnUs => "Launching updater and restarting NanoDock…".into(),
            };
            Some((msg, Some(1.0), false))
        }
        UpdatePromptPhase::Error(err) => {
            let msg = match locale {
                UiLocale::ZhCn => format!("更新失败：{err}"),
                UiLocale::ZhTw | UiLocale::ZhHk => format!("更新失敗：{err}"),
                UiLocale::EnUs => format!("Update failed: {err}"),
            };
            Some((msg, None, true))
        }
    }
}

fn short_date(published_at: &str) -> Option<&str> {
    let trimmed = published_at.trim();
    if trimmed.len() >= 10 && trimmed.is_char_boundary(10) {
        let prefix = &trimmed[..10];
        if prefix.as_bytes().get(4) == Some(&b'-') && prefix.as_bytes().get(7) == Some(&b'-') {
            return Some(prefix);
        }
    }
    None
}

fn render_notes_lines(notes: &str, fallback: &str, theme: &MacTheme) -> El {
    let p = theme.palette();
    let accent = theme.accent_color();
    let trimmed = notes.trim();
    let source = if trimmed.is_empty() { fallback } else { trimmed };

    let mut stack = col().w_full().gap(6.0);
    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(heading) = line
            .strip_prefix("### ")
            .or_else(|| line.strip_prefix("## "))
            .or_else(|| line.strip_prefix("# "))
        {
            stack = stack.child(
                text(heading.trim())
                    .font(TextStyle::new(12.5, 650.0))
                    .color(p.label_primary)
                    .pt(2.0)
                    .wrap()
                    .w_full()
                    .min_w(0.0),
            );
        } else if let Some(bullet) = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("• "))
        {
            stack = stack.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .child(
                        el().mt(6.0)
                            .size(5.0, 5.0)
                            .radius(2.5)
                            .fill(accent.alpha(0.85))
                            .a11y_hidden(),
                    )
                    .child(
                        text(bullet.trim())
                            .font(TextStyle::new(12.5, 450.0))
                            .color(p.label_secondary)
                            .wrap()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    ),
            );
        } else {
            stack = stack.child(
                text(line)
                    .font(TextStyle::new(12.5, 450.0))
                    .color(p.label_secondary)
                    .wrap()
                    .w_full()
                    .min_w(0.0),
            );
        }
    }
    stack
}

fn build_header(
    s: &UpdatePromptState,
    copy: &PromptCopy,
    display_tag: &str,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    let accent = theme.accent_color();
    let current_ver = format!(
        "{} v{}",
        copy.current_prefix,
        s.current_version.trim().trim_start_matches('v')
    );

    let mut version_row = row()
        .gap(7.0)
        .center_y()
        .child(
            text(current_ver)
                .font(TextStyle::new(12.0, 480.0))
                .color(p.label_secondary),
        )
        .child(
            text("→")
                .font(TextStyle::new(12.0, 500.0))
                .color(p.label_tertiary),
        )
        .child(
            row()
                .key("update-prompt-version-badge")
                .px(8.0)
                .py(2.0)
                .radius(999.0)
                .center_y()
                .fill(accent.alpha(if theme.dark { 0.24 } else { 0.14 }))
                .border(
                    theme.hairline_dip(),
                    accent.alpha(if theme.dark { 0.36 } else { 0.26 }),
                )
                .child(
                    text(display_tag)
                        .font(TextStyle::new(11.5, 640.0))
                        .color(accent),
                ),
        );
    if let Some(date) = short_date(&s.published_at) {
        version_row = version_row.child(
            text(format!("· {date}"))
                .font(TextStyle::new(11.5, 450.0))
                .color(p.label_tertiary),
        );
    }

    let close_btn = el()
        .key("update-prompt-close")
        .role("button")
        .label(copy.close_label)
        .size(26.0, 26.0)
        .radius(13.0)
        .center()
        .fill(p.label_primary.alpha(if theme.dark { 0.08 } else { 0.055 }))
        .hover(p.label_primary.alpha(if theme.dark { 0.15 } else { 0.11 }))
        .no_window_drag()
        .hit()
        .on_press(|st: &mut UpdatePromptState, tx: &mut Tx| {
            st.emit(UpdatePromptAction::Close);
            tx.close_window();
        })
        .child(
            icon(&MacIcon::XMARK, 10.5)
                .color(p.label_secondary)
                .a11y_hidden(),
        );

    row()
        .key("update-prompt-header")
        .w_full()
        .px(22.0)
        .pt(20.0)
        .pb(14.0)
        .gap(13.0)
        .center_y()
        .window_drag()
        .child(
            el().size(44.0, 44.0)
                .radius(12.0)
                .continuous_corners()
                .fill(accent.alpha(if theme.dark { 0.24 } else { 0.14 }))
                .border(
                    theme.hairline_dip(),
                    accent.alpha(if theme.dark { 0.36 } else { 0.24 }),
                )
                .center()
                .child(
                    icon(&MacIcon::DOWNLOAD_CIRCLE, 23.0)
                        .color(accent)
                        .a11y_hidden(),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(copy.title)
                        .font(TextStyle::new(16.0, 660.0))
                        .color(p.label_primary),
                )
                .child(version_row),
        )
        .child(close_btn)
}

fn build_body(
    s: &UpdatePromptState,
    copy: &PromptCopy,
    display_tag: &str,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    let accent = theme.accent_color();
    let colors = files_colors(theme.dark, theme.reduce_transparency);

    let notes_scroll = col()
        .key("update-prompt-notes-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(14.0)
        .py(12.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(rune::ScrollFade::feather(10.0))
        .child(render_notes_lines(&s.release_notes, copy.empty_notes, theme));

    let notes_box = col()
        .key("update-prompt-notes-box")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(12.0)
        .continuous_corners()
        .fill(colors.input_well_bg)
        .border(theme.hairline_dip(), colors.hairline)
        .child(notes_scroll);

    let mut body = col()
        .key("update-prompt-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(22.0)
        .pb(16.0)
        .gap(8.0)
        .child(
            text(copy.notes_heading)
                .font(TextStyle::new(12.0, 600.0))
                .color(p.label_secondary),
        )
        .child(notes_box);

    if let Some((status_msg, progress_opt, is_error)) =
        phase_status_text(&s.phase, s.locale, display_tag)
    {
        let status_tint = if is_error {
            MacAccent::Red.color(theme.dark, theme.high_contrast)
        } else {
            accent
        };
        let mut status_col = col()
            .key("update-prompt-status")
            .w_full()
            .px(12.0)
            .py(9.0)
            .gap(6.0)
            .radius(10.0)
            .continuous_corners()
            .fill(status_tint.alpha(if theme.dark { 0.16 } else { 0.10 }))
            .border(theme.hairline_dip(), status_tint.alpha(0.32))
            .child(
                row()
                    .w_full()
                    .gap(7.0)
                    .center_y()
                    .child(
                        icon(
                            if is_error {
                                &MacIcon::INFO_CIRCLE
                            } else {
                                &MacIcon::SPARKLES
                            },
                            12.5,
                        )
                        .color(status_tint)
                        .a11y_hidden(),
                    )
                    .child(
                        text(status_msg)
                            .font(TextStyle::new(11.5, 540.0))
                            .color(p.label_primary)
                            .wrap()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    ),
            );
        if let Some(frac) = progress_opt {
            let track_w = UPDATE_PROMPT_CARD_SIZE_DIP.0 - 44.0 - 24.0;
            let fill_w = (track_w * frac).max(8.0);
            status_col = status_col.child(
                el().w_full()
                    .h(4.0)
                    .radius(2.0)
                    .fill(p.label_primary.alpha(if theme.dark { 0.14 } else { 0.10 }))
                    .child(el().w(fill_w).h(4.0).radius(2.0).fill(accent)),
            );
        }
        body = body.child(status_col);
    }
    body
}

fn build_footer(s: &UpdatePromptState, copy: &PromptCopy, theme: &MacTheme) -> El {
    let busy = s.phase.is_busy();
    let check_state = if s.auto_install_next_time {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    };
    let auto_checkbox = MacCheckbox::new(check_state)
        .key("update-prompt-auto-checkbox")
        .label(copy.checkbox_auto_install)
        .on_toggle(|st: &mut UpdatePromptState| {
            st.auto_install_next_time = !st.auto_install_next_time;
            st.emit(UpdatePromptAction::ToggleAutoInstall(
                st.auto_install_next_time,
            ));
        })
        .build(theme);

    let skip_btn = MacButton::new(copy.btn_skip)
        .key("update-prompt-skip")
        .disabled(busy)
        .on_press_tx(|st: &mut UpdatePromptState, tx: &mut Tx| {
            if st.phase.is_busy() {
                return;
            }
            st.emit(UpdatePromptAction::SkipVersion {
                auto_install_next_time: st.auto_install_next_time,
            });
            tx.close_window();
        })
        .build(theme);

    let update_label = if busy {
        copy.btn_updating
    } else {
        copy.btn_update_restart
    };
    let install_btn = MacButton::new(update_label)
        .key("update-prompt-install")
        .role(ButtonRole::Prominent)
        .disabled(busy)
        .on_press(|st: &mut UpdatePromptState| {
            if st.phase.is_busy() {
                return;
            }
            st.phase = UpdatePromptPhase::Downloading { percent: 0 };
            st.emit(UpdatePromptAction::UpdateAndRestart {
                auto_install_next_time: st.auto_install_next_time,
            });
        })
        .build(theme);

    row()
        .key("update-prompt-footer")
        .w_full()
        .px(22.0)
        .py(15.0)
        .gap(10.0)
        .center_y()
        .child(auto_checkbox)
        .child(spacer())
        .child(skip_btn)
        .child(install_btn)
}

/// Renders the centered macOS 27 Liquid Glass software-update dialog.
pub fn update_prompt_view(s: &UpdatePromptState, _cx: &mut Cx<UpdatePromptState>) -> El {
    let mut theme = if s.dark {
        MacTheme::dark()
    } else {
        MacTheme::light()
    };
    theme.reduce_transparency = s.reduce_transparency;
    let copy = copy_for(s.locale);

    let display_tag = if s.target_tag.trim().is_empty() {
        format!("v{}", s.target_version.trim().trim_start_matches('v'))
    } else {
        s.target_tag.clone()
    };

    let card_bg = if theme.reduce_transparency {
        if theme.dark {
            Color::p3(0.145, 0.145, 0.16)
        } else {
            Color::p3(0.975, 0.975, 0.985)
        }
    } else {
        theme.window_bg()
    };

    let card = el()
        .key("update-prompt-card")
        .size(UPDATE_PROMPT_CARD_SIZE_DIP.0, UPDATE_PROMPT_CARD_SIZE_DIP.1)
        .radius(18.0)
        .continuous_corners()
        .fill(card_bg);
    let card = apply_floating_elevation_shadow(card, FloatingElevation::Panel, theme.dark);
    let card = apply_popover_dual_hairline_bezel_with_accessibility(
        card,
        theme.dpi_scale,
        theme.dark,
        theme.reduce_transparency,
    )
    .child(
        col()
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(build_header(s, &copy, &display_tag, &theme))
            .child(build_body(s, &copy, &display_tag, &theme))
            .child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(popover_separator(theme.dark))
                    .a11y_hidden(),
            )
            .child(build_footer(s, &copy, &theme)),
    );

    el().key("update-prompt-root")
        .w_full()
        .h_full()
        .center()
        .child(card)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rune::{Env, Runtime};

    use super::*;

    fn click_key(rt: &mut Runtime<UpdatePromptState>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
    }

    #[test]
    fn update_prompt_renders_all_modes_and_emits_checkbox_skip_and_install_actions() {
        for (dark, reduced) in [(false, false), (true, false), (true, true)] {
            let log = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&log);
            let mut st = UpdatePromptState::sample(UiLocale::ZhCn, dark, reduced);
            st.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));

            let mut rt = Runtime::new(st, update_prompt_view, UPDATE_PROMPT_SIZE_DIP, Env::new(dark, 1.0));
            rt.frame(0.0);
            assert!(rt.find("update-prompt-card").is_some());
            assert!(rt.find("update-prompt-notes-box").is_some());
            assert!(rt.find("update-prompt-auto-checkbox").is_some());
            assert!(rt.find("update-prompt-skip").is_some());
            assert!(rt.find("update-prompt-install").is_some());

            // 1. Toggle "下次自动更新，不再提醒"
            click_key(&mut rt, "update-prompt-auto-checkbox");
            assert!(rt.state.auto_install_next_time);

            // 2. Click "跳过本次更新"
            click_key(&mut rt, "update-prompt-skip");
            assert_eq!(
                log.lock().unwrap().as_slice(),
                &[
                    UpdatePromptAction::ToggleAutoInstall(true),
                    UpdatePromptAction::SkipVersion {
                        auto_install_next_time: true,
                    },
                ]
            );

            // 3. Click "更新并重启"
            log.lock().unwrap().clear();
            click_key(&mut rt, "update-prompt-install");
            assert!(rt.state.phase.is_busy());
            assert_eq!(
                log.lock().unwrap().as_slice(),
                &[UpdatePromptAction::UpdateAndRestart {
                    auto_install_next_time: true,
                }]
            );
        }
    }
}

//! Shared crisp vector brand icons for supported IM apps (WeChat, QQ, Feishu, DingTalk, WeCom)
//! and semantic system notification glyphs (Bluetooth, Removable Drive, Security, Wi-Fi, Battery,
//! Mail/OTP, Calendar/Reminder, Screenshot/Camera, and generic System Bell).
//!
//! Pure declarative Rune SVG/gradient rendering with zero inline sRGB RGBA literals (Gate 20)
//! and zero hardcoded springs.

use rune::{Color, El, Icon, Pixels, Spring, SurfaceFit, TextStyle, el, icon, text};
use shell_island_core::{AiAgentKind, AiProviderKind, ImAppKind};

use crate::colors::{fallback_monogram, fallback_tile_gradient, island_rgb_color};

/// Overlapping twin speech bubbles (classic WeChat silhouette) with cutout eye dots.
pub static IM_WECHAT_ICON: Icon = Icon {
    name: "brand-im-wechat",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M9.4 4.2c-3.75 0-6.8 2.48-6.8 5.54 0 1.72.96 3.26 2.48 4.28l-.7 2.24 2.45-1.22c.8.23 1.66.35 2.57.35.42 0 .83-.03 1.23-.09a5.4 5.4 0 0 1-.43-2.1c0-3.04 2.86-5.48 6.4-5.48.2 0 .4.01.6.03C16.36 5.65 13.18 4.2 9.4 4.2ZM7.1 8.85a.92.92 0 1 1 0-1.84.92.92 0 0 1 0 1.84Zm4.55 0a.92.92 0 1 1 0-1.84.92.92 0 0 1 0 1.84Z" fill="currentColor" opacity="0.86"/><path fill-rule="evenodd" d="M15.8 9.7c-3.1 0-5.6 2.02-5.6 4.52 0 2.5 2.5 4.53 5.6 4.53.72 0 1.42-.11 2.06-.31l2.06 1.04-.57-1.84c1.24-.84 2.05-2.06 2.05-3.42 0-2.5-2.5-4.52-5.6-4.52Zm-1.9 3.88a.78.78 0 1 1 0-1.56.78.78 0 0 1 0 1.56Zm3.8 0a.78.78 0 1 1 0-1.56.78.78 0 0 1 0 1.56Z" fill="currentColor"/>"#,
};

/// Classic QQ penguin silhouette (rounded head, body, scarf band & side flippers).
pub static IM_QQ_ICON: Icon = Icon {
    name: "brand-im-qq",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M12 3.1c-3.35 0-5.55 2.45-5.55 5.8 0 .78.1 1.48.3 2.08-1.58 1.2-2.65 3.05-2.65 4.65 0 .88.58 1.32 1.28 1.12.5-.14 1.0-.54 1.38-1.12.42 1.58 1.48 2.86 3.05 3.38-.48.38-.78.88-.78 1.38 0 .72.82 1.12 1.92 1.12.96 0 1.72-.28 2.05-.76.33.48 1.09.76 2.05.76 1.1 0 1.92-.4 1.92-1.12 0-.5-.3-1.0-.78-1.38 1.57-.52 2.63-1.8 3.05-3.38.38.58.88.98 1.38 1.12.7.2 1.28-.24 1.28-1.12 0-1.6-1.07-3.45-2.65-4.65.2-.6.3-1.3.3-2.08 0-3.35-2.2-5.8-5.55-5.8ZM9.85 8.55a.85 1.05 0 1 1 0-2.1.85 1.05 0 0 1 0 2.1Zm4.3 0a.85 1.05 0 1 1 0-2.1.85 1.05 0 0 1 0 2.1Zm-6.85 2.75q4.7 1.65 9.4 0l-.38 1.22q-4.32 1.55-8.64 0l-.38-1.22Z" fill="currentColor"/>"#,
};

/// Classic Feishu / Lark geometric origami folded wing silhouette.
pub static IM_FEISHU_ICON: Icon = Icon {
    name: "brand-im-feishu",
    view: 24.0,
    body: r#"<path d="M4.2 5.2L19.8 10.6L12.6 13.4L4.2 5.2Z" fill="currentColor"/><path d="M4.2 5.2L12.6 13.4L10.4 19.6L6.6 13.2L4.2 5.2Z" fill="currentColor" opacity="0.82"/><path d="M12.6 13.4L19.8 10.6L10.4 19.6L12.6 13.4Z" fill="currentColor" opacity="0.62"/>"#,
};

/// Classic DingTalk swift wing with crisp lightning bolt cutout.
pub static IM_DINGTALK_ICON: Icon = Icon {
    name: "brand-im-dingtalk",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M4.6 5.6c5.4 1.2 10.6 1.8 14.8.8-.3 3.2-2.0 5.5-4.3 6.8l2.5.4c-1.8 2.8-5.0 4.6-8.6 5.2l1.6-3.7-3.4-.2C5.0 13.1 4.1 9.6 4.6 5.6Zm8.5 2.5-3.4 4.8h2.4l-1.1 3.5 3.8-5.0h-2.4l.7-3.3Z" fill="currentColor"/>"#,
};

/// Classic WeCom rounded speech shield/bubble with crisp internal checkmark.
pub static IM_WECOM_ICON: Icon = Icon {
    name: "brand-im-wecom",
    view: 24.0,
    body: r#"<path d="M5.4 4.6h13.2A2.4 2.4 0 0 1 21 7v8.2a2.4 2.4 0 0 1-2.4 2.4h-7.6l-3.7 2.6a.6.6 0 0 1-.95-.48V17.6H5.4A2.4 2.4 0 0 1 3 15.2V7a2.4 2.4 0 0 1 2.4-2.4Z" fill="currentColor" opacity="0.20"/><path d="M5.4 4.6h13.2A2.4 2.4 0 0 1 21 7v8.2a2.4 2.4 0 0 1-2.4 2.4h-7.6l-3.7 2.6a.6.6 0 0 1-.95-.48V17.6H5.4A2.4 2.4 0 0 1 3 15.2V7a2.4 2.4 0 0 1 2.4-2.4Z" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round"/><path d="M8.4 11.3l2.4 2.4 4.9-4.9" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Crisp macOS Bluetooth glyph for system notifications.
pub static NOTIF_BLUETOOTH_ICON: Icon = Icon {
    name: "notif-semantic-bluetooth",
    view: 24.0,
    body: r#"<path d="M7.2 7.4l9.6 9.2-4.8 4.1V3.3l4.8 4.1-9.6 9.2" fill="none" stroke="currentColor" stroke-width="2.05" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Crisp removable USB / external drive glyph for storage notifications.
pub static NOTIF_DRIVE_ICON: Icon = Icon {
    name: "notif-semantic-drive",
    view: 24.0,
    body: r#"<rect x="4" y="7" width="16" height="10" rx="2.6" fill="currentColor" opacity="0.22"/><rect x="4" y="7" width="16" height="10" rx="2.6" fill="none" stroke="currentColor" stroke-width="1.9"/><circle cx="16.4" cy="12" r="1.4" fill="currentColor"/><path d="M7.4 12h5.2" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>"#,
};

/// Crisp security shield glyph for Defender / Firewall notifications.
pub static NOTIF_SECURITY_ICON: Icon = Icon {
    name: "notif-semantic-security",
    view: 24.0,
    body: r#"<path d="M12 3.2L5.2 6.0v5.4c0 4.6 2.9 7.8 6.8 9.4 3.9-1.6 6.8-4.8 6.8-9.4V6.0L12 3.2Z" fill="currentColor" opacity="0.20"/><path d="M12 3.2L5.2 6.0v5.4c0 4.6 2.9 7.8 6.8 9.4 3.9-1.6 6.8-4.8 6.8-9.4V6.0L12 3.2Z" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M8.8 12.1l2.2 2.2 4.4-4.4" fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Crisp Wi-Fi waves glyph for network & proxy notifications.
pub static NOTIF_WIFI_ICON: Icon = Icon {
    name: "notif-semantic-wifi",
    view: 24.0,
    body: r#"<path d="M3.2 9.4a12.5 12.5 0 0 1 17.6 0M6.5 12.9a7.8 7.8 0 0 1 11.0 0M9.8 16.3a3.1 3.1 0 0 1 4.4 0" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/><circle cx="12" cy="19.1" r="1.55" fill="currentColor"/>"#,
};

/// Crisp battery glyph for power & charging notifications.
pub static NOTIF_BATTERY_ICON: Icon = Icon {
    name: "notif-semantic-battery",
    view: 24.0,
    body: r#"<rect x="3.2" y="7.0" width="15.4" height="10.0" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.85"/><rect x="5.6" y="9.4" width="9.8" height="5.2" rx="1.1" fill="currentColor"/><path d="M20.6 10.1v3.8" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/>"#,
};

/// Crisp envelope glyph for mail & OTP notifications.
pub static NOTIF_MAIL_ICON: Icon = Icon {
    name: "notif-semantic-mail",
    view: 24.0,
    body: r#"<rect x="3.5" y="5.5" width="17" height="13" rx="2.4" fill="currentColor" opacity="0.18"/><rect x="3.5" y="5.5" width="17" height="13" rx="2.4" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M4.5 7.2L12 12.8l7.5-5.6" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Crisp calendar glyph for schedule, alarm, timer & health reminders.
pub static NOTIF_CALENDAR_ICON: Icon = Icon {
    name: "notif-semantic-calendar",
    view: 24.0,
    body: r#"<rect x="3.8" y="5.4" width="16.4" height="14.8" rx="2.5" fill="none" stroke="currentColor" stroke-width="1.85"/><path d="M3.8 10.0h16.4M8.4 3.6v3.4M15.6 3.6v3.4" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/><circle cx="8.8" cy="13.8" r="1.15" fill="currentColor"/><circle cx="12.0" cy="13.8" r="1.15" fill="currentColor"/><circle cx="15.2" cy="13.8" r="1.15" fill="currentColor"/><circle cx="8.8" cy="17.0" r="1.15" fill="currentColor"/><circle cx="12.0" cy="17.0" r="1.15" fill="currentColor"/>"#,
};

/// Crisp camera / screenshot glyph for NanoShot & screen capture notifications.
pub static NOTIF_CAMERA_ICON: Icon = Icon {
    name: "notif-semantic-camera",
    view: 24.0,
    body: r#"<path d="M4.2 8.2h2.7l1.4-2.2h7.4l1.4 2.2h2.7a1.8 1.8 0 0 1 1.8 1.8v8.0a1.8 1.8 0 0 1-1.8 1.8H4.2a1.8 1.8 0 0 1-1.8-1.8V10a1.8 1.8 0 0 1 1.8-1.8Z" fill="currentColor" opacity="0.18"/><path d="M4.2 8.2h2.7l1.4-2.2h7.4l1.4 2.2h2.7a1.8 1.8 0 0 1 1.8 1.8v8.0a1.8 1.8 0 0 1-1.8 1.8H4.2a1.8 1.8 0 0 1-1.8-1.8V10a1.8 1.8 0 0 1 1.8-1.8Z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/><circle cx="12" cy="13.8" r="3.2" fill="none" stroke="currentColor" stroke-width="1.8"/>"#,
};

/// Crisp macOS notification bell glyph for generic system notifications.
pub static NOTIF_SYSTEM_BELL_ICON: Icon = Icon {
    name: "notif-semantic-system-bell",
    view: 24.0,
    body: r#"<path d="M18 15.2V10a6 6 0 1 0-12 0v5.2l-1.5 1.9a.7.7 0 0 0 .54 1.15h13.92a.7.7 0 0 0 .54-1.15L18 15.2Z" fill="currentColor" opacity="0.22"/><path d="M18 15.2V10a6 6 0 1 0-12 0v5.2l-1.5 1.9a.7.7 0 0 0 .54 1.15h13.92a.7.7 0 0 0 .54-1.15L18 15.2Z" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round"/><path d="M9.8 18.8a2.3 2.3 0 0 0 4.4 0" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round"/>"#,
};

/// Anthropic / Claude iconic 12-ray starburst emblem.
pub static AI_CLAUDE_ICON: Icon = Icon {
    name: "brand-ai-claude",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="2.1" fill="currentColor"/><path d="M12.00 9.40L12.00 3.00M13.30 9.75L15.40 6.11M14.25 10.70L19.79 7.50M14.60 12.00L18.80 12.00M14.25 13.30L19.79 16.50M13.30 14.25L15.40 17.89M12.00 14.60L12.00 21.00M10.70 14.25L8.60 17.89M9.75 13.30L4.21 16.50M9.40 12.00L5.20 12.00M9.75 10.70L4.21 7.50M10.70 9.75L8.60 6.11" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>"#,
};

/// OpenAI / Codex iconic 6-petal interwoven spiral knot emblem.
pub static AI_CODEX_ICON: Icon = Icon {
    name: "brand-ai-codex",
    view: 24.0,
    body: r#"<path d="M9.88 13.22L9.88 6.86A3.60 3.60 0 1 1 17.07 7.11M9.88 10.78L15.39 7.59A3.60 3.60 0 1 1 18.77 13.95M12.00 9.55L17.51 12.73A3.60 3.60 0 1 1 13.70 18.83M14.12 10.78L14.12 17.14A3.60 3.60 0 1 1 6.93 16.89M14.12 13.22L8.61 16.41A3.60 3.60 0 1 1 5.23 10.05M12.00 14.45L6.49 11.27A3.60 3.60 0 1 1 10.30 5.17" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Antigravity ascending levitation A-peak with orbital arc emblem.
pub static AI_ANTIGRAVITY_ICON: Icon = Icon {
    name: "brand-ai-antigravity",
    view: 24.0,
    body: r#"<path d="M12 3.2L19.4 18.8L15.7 18.8L12 10.6L8.3 18.8L4.6 18.8L12 3.2Z" fill="currentColor"/><path d="M4.2 15.6C7.6 12.6 16.4 12.6 19.8 15.6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" opacity="0.72"/><circle cx="12" cy="17.2" r="1.5" fill="currentColor" opacity="0.9"/>"#,
};

/// Google Gemini iconic four-point concave sparkle star emblem.
pub static AI_GEMINI_ICON: Icon = Icon {
    name: "brand-ai-gemini",
    view: 24.0,
    body: r#"<path d="M12 2.4C12.5 7.9 16.1 11.5 21.6 12C16.1 12.5 12.5 16.1 12 21.6C11.5 16.1 7.9 12.5 2.4 12C7.9 11.5 11.5 7.9 12 2.4Z" fill="currentColor"/>"#,
};

/// DeepSeek deep-sea whale silhouette emblem.
pub static AI_DEEPSEEK_ICON: Icon = Icon {
    name: "brand-ai-deepseek",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M14.2 6.0c-3.9 0-6.8 2.4-7.4 5.7-.9-.3-2.2-.8-3.0-2.0-.4 1.6-.1 3.3.9 4.5-1.0.5-1.5 1.2-1.7 1.9 1.3.4 2.8.1 3.9-.6 1.4 1.6 3.7 2.5 6.4 2.5 4.4 0 7.7-2.5 7.7-6.0 0-3.5-2.8-6.0-6.8-6.0Zm2.5 5.1a1.05 1.05 0 1 1 0-2.1 1.05 1.05 0 0 1 0 2.1Z" fill="currentColor"/><path d="M13.6 14.8c1.7.5 3.6.3 4.8-.6" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" opacity="0.55"/>"#,
};

/// Moonshot / Kimi geometric K with crescent star emblem.
pub static AI_KIMI_ICON: Icon = Icon {
    name: "brand-ai-kimi",
    view: 24.0,
    body: r#"<path d="M6.4 5.2v13.6M15.6 6.2L8.4 12.2l7.6 6.6" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/><path d="M18.4 4.2a2.6 2.6 0 1 0 2.4 3.6 2.1 2.1 0 0 1-2.4-3.6Z" fill="currentColor"/>"#,
};

/// Grok slashed singularity ring emblem.
pub static AI_GROK_ICON: Icon = Icon {
    name: "brand-ai-grok",
    view: 24.0,
    body: r#"<path d="M16.9 7.1A7.0 7.0 0 1 0 18.8 13.4" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/><path d="M5.4 18.8L19.0 5.0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/><circle cx="12.0" cy="12.0" r="1.9" fill="currentColor" opacity="0.72"/>"#,
};

/// Zhipu GLM hexagonal matrix emblem.
pub static AI_GLM_ICON: Icon = Icon {
    name: "brand-ai-glm",
    view: 24.0,
    body: r#"<path d="M12.00 3.40L19.45 7.70L19.45 16.30L12.00 20.60L4.55 16.30L4.55 7.70Z" fill="currentColor" opacity="0.18"/><path d="M12.00 3.40L19.45 7.70L19.45 16.30L12.00 20.60L4.55 16.30L4.55 7.70Z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/><path d="M8.4 9.0h7.2l-7.2 6.0h7.2" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Kiro friendly ghost silhouette emblem.
pub static AI_KIRO_ICON: Icon = Icon {
    name: "brand-ai-kiro",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M12 3.6c-4.1 0-7.0 3.0-7.0 7.1v8.2c0 .6.7.9 1.2.6l2.1-1.6 1.9 1.5c.5.4 1.2.4 1.6 0l1.9-1.5 2.1 1.6c.5.3 1.2 0 1.2-.6v-8.2c0-4.1-2.9-7.1-7.0-7.1Zm-2.4 7.7a1.15 1.15 0 1 1 0-2.3 1.15 1.15 0 0 1 0 2.3Zm4.8 0a1.15 1.15 0 1 1 0-2.3 1.15 1.15 0 0 1 0 2.3Z" fill="currentColor"/>"#,
};

/// Doubao rounded bean chat emblem.
pub static AI_DOUBAO_ICON: Icon = Icon {
    name: "brand-ai-doubao",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M12 3.8c-4.7 0-8.4 3.4-8.4 7.7 0 2.3 1.0 4.3 2.7 5.7l-.9 2.7 3.0-1.3c1.1.4 2.3.6 3.6.6 4.7 0 8.4-3.4 8.4-7.7S16.7 3.8 12 3.8Zm-2.7 8.2a1.15 1.15 0 1 1 0-2.3 1.15 1.15 0 0 1 0 2.3Zm5.4 0a1.15 1.15 0 1 1 0-2.3 1.15 1.15 0 0 1 0 2.3Zm-5.1 2.2q2.4 1.7 4.8 0l-.5.9q-1.9 1.3-3.8 0l-.5-.9Z" fill="currentColor"/>"#,
};

/// MiniMax tri-peak acoustic wave emblem.
pub static AI_MINIMAX_ICON: Icon = Icon {
    name: "brand-ai-minimax",
    view: 24.0,
    body: r#"<path d="M4.6 15.2V9.8M8.3 17.8V6.2M12.0 15.6V8.4M15.7 17.8V6.2M19.4 15.2V9.8" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/>"#,
};

/// OpenCode Go terminal prompt `>_` emblem.
pub static AI_OPENCODE_ICON: Icon = Icon {
    name: "brand-ai-opencode",
    view: 24.0,
    body: r#"<rect x="3.4" y="4.8" width="17.2" height="14.4" rx="3.0" fill="currentColor" opacity="0.16"/><rect x="3.4" y="4.8" width="17.2" height="14.4" rx="3.0" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M7.6 9.4l3.2 2.6-3.2 2.6M12.6 14.6h3.8" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// WorkBuddy interlocked collaboration diamonds emblem.
pub static AI_WORKBUDDY_ICON: Icon = Icon {
    name: "brand-ai-workbuddy",
    view: 24.0,
    body: r#"<path d="M9.4 6.0L15.4 12.0L9.4 18.0L3.4 12.0Z" fill="currentColor" opacity="0.72"/><path d="M14.6 6.0L20.6 12.0L14.6 18.0L8.6 12.0Z" fill="currentColor" opacity="0.94"/>"#,
};

/// Relay Custom routing nodes emblem.
pub static AI_RELAY_ICON: Icon = Icon {
    name: "brand-ai-relay",
    view: 24.0,
    body: r#"<path d="M7.6 12.0h4.2l4.4-4.6M11.8 12.0l4.4 4.6" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/><circle cx="5.8" cy="12.0" r="2.2" fill="currentColor"/><circle cx="17.6" cy="6.6" r="2.1" fill="currentColor"/><circle cx="17.6" cy="17.4" r="2.1" fill="currentColor"/>"#,
};

/// Cursor isometric 3D cube with directional cursor facet emblem.
pub static AI_CURSOR_ICON: Icon = Icon {
    name: "brand-ai-cursor",
    view: 24.0,
    body: r#"<path d="M12.0 3.0L19.8 7.5v9.0L12.0 21.0L4.2 16.5v-9.0L12.0 3.0Z" fill="currentColor" opacity="0.22"/><path d="M12.0 3.0L19.8 7.5v9.0L12.0 21.0L4.2 16.5v-9.0L12.0 3.0Z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/><path d="M12.0 3.4L19.4 7.7L12.0 12.0L4.6 7.7Z" fill="currentColor" opacity="0.52"/><path d="M12.0 12.0L19.4 7.7L12.0 20.4Z" fill="currentColor"/>"#,
};

/// Windsurf triple flowing wind-wave sails emblem.
pub static AI_WINDSURF_ICON: Icon = Icon {
    name: "brand-ai-windsurf",
    view: 24.0,
    body: r#"<path d="M4.2 8.8c2.6-2.4 5.2-2.4 7.8 0s5.2 2.4 7.8 0M4.2 12.8c2.6-2.4 5.2-2.4 7.8 0s5.2 2.4 7.8 0M4.2 16.8c2.6-2.4 5.2-2.4 7.8 0s5.2 2.4 7.8 0" fill="none" stroke="currentColor" stroke-width="2.0" stroke-linecap="round"/>"#,
};

/// Returns `(svg_icon, top_rgb, bot_rgb)` for any supported [`AiProviderKind`].
#[inline]
pub fn ai_provider_brand_icon(provider: AiProviderKind) -> (&'static Icon, [u8; 3], [u8; 3]) {
    match provider {
        AiProviderKind::Claude => (&AI_CLAUDE_ICON, [224, 126, 92], [198, 96, 62]),
        AiProviderKind::Codex => (&AI_CODEX_ICON, [26, 184, 144], [12, 138, 106]),
        AiProviderKind::Antigravity => (&AI_ANTIGRAVITY_ICON, [118, 122, 255], [76, 78, 224]),
        AiProviderKind::Gemini => (&AI_GEMINI_ICON, [82, 148, 255], [126, 88, 246]),
        AiProviderKind::DeepSeek => (&AI_DEEPSEEK_ICON, [88, 82, 242], [58, 52, 206]),
        AiProviderKind::Kimi => (&AI_KIMI_ICON, [68, 144, 255], [38, 102, 232]),
        AiProviderKind::GrokBot => (&AI_GROK_ICON, [168, 88, 248], [118, 50, 214]),
        AiProviderKind::GlmCodingPlan => (&AI_GLM_ICON, [24, 174, 244], [8, 122, 212]),
        AiProviderKind::Kiro => (&AI_KIRO_ICON, [148, 102, 255], [104, 60, 224]),
        AiProviderKind::Doubao => (&AI_DOUBAO_ICON, [250, 82, 114], [216, 44, 82]),
        AiProviderKind::MiniMaxCodingPlan => (&AI_MINIMAX_ICON, [242, 84, 162], [204, 46, 126]),
        AiProviderKind::OpenCodeGo => (&AI_OPENCODE_ICON, [248, 168, 28], [214, 124, 8]),
        AiProviderKind::WorkBuddy => (&AI_WORKBUDDY_ICON, [42, 204, 112], [18, 160, 80]),
        AiProviderKind::RelayCustom => (&AI_RELAY_ICON, [28, 196, 180], [12, 148, 138]),
    }
}

/// Returns `(svg_icon, top_rgb, bot_rgb)` for a monitored local [`AiAgentKind`].
#[inline]
pub fn ai_agent_brand_icon(kind: AiAgentKind) -> (&'static Icon, [u8; 3], [u8; 3]) {
    match kind {
        AiAgentKind::ClaudeCode => ai_provider_brand_icon(AiProviderKind::Claude),
        AiAgentKind::CodexCli => ai_provider_brand_icon(AiProviderKind::Codex),
        AiAgentKind::Antigravity => ai_provider_brand_icon(AiProviderKind::Antigravity),
        AiAgentKind::Cursor => (&AI_CURSOR_ICON, [64, 74, 96], [30, 36, 52]),
        AiAgentKind::Windsurf => (&AI_WINDSURF_ICON, [22, 204, 176], [10, 146, 144]),
    }
}

fn render_brand_squircle_badge(
    svg: &'static Icon,
    top: [u8; 3],
    bot: [u8; 3],
    size_dip: f32,
    radius_dip: f32,
) -> El {
    el().size(size_dip, size_dip)
        .center()
        .radius(radius_dip)
        .continuous_corners()
        .gradient(island_rgb_color(top, 1.0), island_rgb_color(bot, 1.0))
        .border(0.75, Color::WHITE.alpha(0.18))
        .motion(Spring::NONE)
        .child(
            icon(svg, size_dip * 0.64)
                .color(Color::WHITE.alpha(0.97))
                .motion(Spring::NONE),
        )
}

/// Renders a crisp vector squircle brand icon for an [`AiProviderKind`].
pub fn render_ai_provider_icon(provider: AiProviderKind, size_dip: f32, radius_dip: f32) -> El {
    let (svg, top, bot) = ai_provider_brand_icon(provider);
    render_brand_squircle_badge(svg, top, bot, size_dip, radius_dip)
}

/// Renders a crisp vector squircle brand icon for a local [`AiAgentKind`].
pub fn render_ai_agent_icon(kind: AiAgentKind, size_dip: f32, radius_dip: f32) -> El {
    let (svg, top, bot) = ai_agent_brand_icon(kind);
    render_brand_squircle_badge(svg, top, bot, size_dip, radius_dip)
}

/// Returns `(svg_icon, top_rgb, bot_rgb)` for a supported IM application's squircle badge.
#[inline]
pub fn im_brand_icon(app: ImAppKind) -> (&'static Icon, [u8; 3], [u8; 3]) {
    match app {
        ImAppKind::WeChat => (&IM_WECHAT_ICON, [32, 212, 108], [7, 178, 84]),
        ImAppKind::Qq => (&IM_QQ_ICON, [44, 198, 255], [14, 150, 240]),
        ImAppKind::Feishu => (&IM_FEISHU_ICON, [18, 218, 192], [0, 176, 168]),
        ImAppKind::DingTalk => (&IM_DINGTALK_ICON, [40, 152, 255], [0, 104, 232]),
        ImAppKind::WeCom => (&IM_WECOM_ICON, [64, 148, 255], [32, 102, 235]),
    }
}

/// Renders either the real extracted Win32 IM application icon (`real_icon`) or a crisp macOS
/// squircle vector brand badge (never a bare single-character monogram).
pub fn render_im_app_icon(
    app: ImAppKind,
    real_icon: Option<&Pixels>,
    size_dip: f32,
    radius_dip: f32,
) -> El {
    if let Some(px) = real_icon {
        return el()
            .size(size_dip, size_dip)
            .radius(radius_dip)
            .continuous_corners()
            .clip_rounded(radius_dip)
            .pixels_fit(px, SurfaceFit::Fit)
            .motion(Spring::NONE);
    }
    let (svg, top, bot) = im_brand_icon(app);
    render_brand_squircle_badge(svg, top, bot, size_dip, radius_dip)
}

#[inline]
fn matches_any(fields: [&str; 3], needles: &[&str]) -> bool {
    needles
        .iter()
        .any(|needle| fields.iter().any(|field| field.contains(needle)))
}

type SystemIconRule = (&'static [&'static str], &'static Icon, [u8; 3], [u8; 3]);

const SYSTEM_ICON_RULES: &[SystemIconRule] = &[
    (
        &[
            "bluetooth",
            "bth",
            "蓝牙",
            "藍牙",
            "airpods",
            "xiaomi air",
            "headphone",
            "earbud",
        ],
        &NOTIF_BLUETOOTH_ICON,
        [56, 152, 255],
        [10, 102, 240],
    ),
    (
        &[
            "removablestorage",
            "autoplay",
            "usb",
            "移动磁盘",
            "移動磁碟",
            "磁盘",
            "磁碟",
            "drive connected",
            "u盘",
        ],
        &NOTIF_DRIVE_ICON,
        [142, 152, 168],
        [94, 104, 120],
    ),
    (
        &["sechealth", "security", "defender", "安全中心", "防火墙", "安全"],
        &NOTIF_SECURITY_ICON,
        [46, 204, 138],
        [16, 156, 102],
    ),
    (
        &["wifi", "wlan", "network", "网络", "網路", "vpn", "proxy"],
        &NOTIF_WIFI_ICON,
        [52, 178, 255],
        [16, 122, 232],
    ),
    (
        &["battery", "power", "电量", "電量", "低电", "充电"],
        &NOTIF_BATTERY_ICON,
        [52, 211, 108],
        [22, 168, 76],
    ),
    (
        &["mail", "outlook", "gmail", "foxmail", "邮箱", "信箱", "验证码", "驗證碼", "otp"],
        &NOTIF_MAIL_ICON,
        [58, 156, 255],
        [22, 108, 236],
    ),
    (
        &[
            "calendar",
            "alarm",
            "timer",
            "日程",
            "会议",
            "鬧鐘",
            "闹钟",
            "提醒",
            "番茄",
            "饮水",
            "喝水",
        ],
        &NOTIF_CALENDAR_ICON,
        [255, 104, 96],
        [228, 62, 66],
    ),
    (
        &["nanoshot", "screenshot", "snip", "截图", "截圖", "录屏"],
        &NOTIF_CAMERA_ICON,
        [138, 114, 255],
        [96, 74, 232],
    ),
    (
        &[
            "系统通知",
            "系統通知",
            "system notification",
            "windows.systemtoast",
            "nanodock.",
            "system",
            "windows",
        ],
        &NOTIF_SYSTEM_BELL_ICON,
        [104, 132, 172],
        [68, 92, 128],
    ),
];

/// Classifies a notification's `(aumid_or_key, app_name, title)` into a crisp IM brand or
/// semantic system icon + squircle gradient, returning `None` for unknown third-party apps.
pub fn classify_notification_semantic_icon(
    aumid_or_key: &str,
    app_name: &str,
    title: &str,
) -> Option<(&'static Icon, [u8; 3], [u8; 3])> {
    let key = aumid_or_key.trim().to_lowercase();
    let app = app_name.trim().to_lowercase();
    let ttl = title.trim().to_lowercase();
    let fields = [key.as_str(), app.as_str(), ttl.as_str()];

    // 1. IM apps first (WeCom BEFORE WeChat so `企业微信` never collides with `微信`).
    if matches_any(fields, &["wecom", "wxwork", "企业微信", "企業微信"]) {
        return Some(im_brand_icon(ImAppKind::WeCom));
    }
    if matches_any(fields, &["wechat", "weixin", "com.tencent.xin", "微信"]) {
        return Some(im_brand_icon(ImAppKind::WeChat));
    }
    if matches_any(fields, &["feishu", "lark", "飞书", "飛書"]) {
        return Some(im_brand_icon(ImAppKind::Feishu));
    }
    if matches_any(fields, &["dingtalk", "钉钉", "釘釘"]) {
        return Some(im_brand_icon(ImAppKind::DingTalk));
    }
    if matches_any(fields, &["tencent.qq", "qq.exe", "tim.exe"]) || app == "qq" {
        return Some(im_brand_icon(ImAppKind::Qq));
    }

    // 2. System & hardware categories.
    for &(needles, svg, top, bot) in SYSTEM_ICON_RULES {
        if matches_any(fields, needles) {
            return Some((svg, top, bot));
        }
    }
    None
}

/// Renders a crisp semantic vector squircle badge when a notification matches a known IM or
/// system category, falling back cleanly to a deterministic monogram tile for unknown apps.
pub fn render_notification_fallback_badge(
    key: Option<String>,
    aumid_or_key: &str,
    app_name: &str,
    title: &str,
    size_dip: f32,
    radius_dip: f32,
    dark: bool,
) -> El {
    let border_color = if dark {
        Color::WHITE.alpha(0.18)
    } else {
        Color::BLACK.alpha(0.12)
    };
    let mut tile = el()
        .size(size_dip, size_dip)
        .center()
        .radius(radius_dip)
        .continuous_corners()
        .border(1.0, border_color)
        .motion(Spring::NONE);
    if let Some(k) = key {
        tile = tile.key(k);
    }

    if let Some((svg, top_rgb, bot_rgb)) =
        classify_notification_semantic_icon(aumid_or_key, app_name, title)
    {
        return tile
            .gradient(
                island_rgb_color(top_rgb, 1.0),
                island_rgb_color(bot_rgb, 1.0),
            )
            .child(
                icon(svg, size_dip * 0.56)
                    .color(Color::WHITE.alpha(0.96))
                    .motion(Spring::NONE),
            );
    }

    let monogram = fallback_monogram(app_name, aumid_or_key);
    let seed = if !app_name.trim().is_empty() {
        app_name
    } else {
        aumid_or_key
    };
    let (top, bot) = fallback_tile_gradient(seed);
    let font_size = (size_dip * 0.50).clamp(9.0, 16.0);
    tile.gradient(top, bot).child(
        text(monogram)
            .font(TextStyle::new(font_size, 660.0))
            .color(Color::WHITE.alpha(0.96))
            .motion(Spring::NONE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_and_drive_notifications_classify_semantically() {
        let bt = classify_notification_semantic_icon("NanoDock.Bluetooth", "系统通知", "蓝牙设备已连接")
            .expect("bluetooth semantic icon");
        assert_eq!(bt.0.name, NOTIF_BLUETOOTH_ICON.name);

        let drive = classify_notification_semantic_icon(
            "NanoDock.RemovableStorage",
            "系统通知",
            "移动磁盘已连接",
        )
        .expect("removable drive semantic icon");
        assert_eq!(drive.0.name, NOTIF_DRIVE_ICON.name);
    }

    #[test]
    fn generic_system_notification_uses_bell_icon_not_monogram() {
        let sys = classify_notification_semantic_icon("Windows.SystemToast.Generic", "系统通知", "操作已完成")
            .expect("system bell semantic icon");
        assert_eq!(sys.0.name, NOTIF_SYSTEM_BELL_ICON.name);

        let sys_plain = classify_notification_semantic_icon("", "系统通知", "通知")
            .expect("plain system notification bell");
        assert_eq!(sys_plain.0.name, NOTIF_SYSTEM_BELL_ICON.name);
    }

    #[test]
    fn all_five_im_apps_classify_distinctly_without_wecom_wechat_collision() {
        let wecom = classify_notification_semantic_icon("wxwork.exe", "企业微信", "审批提醒")
            .expect("WeCom");
        let wechat = classify_notification_semantic_icon("com.tencent.xin", "微信", "新消息")
            .expect("WeChat");
        let feishu = classify_notification_semantic_icon("Lark.App", "飞书", "文档评论")
            .expect("Feishu");
        let dingtalk = classify_notification_semantic_icon("DingTalk", "钉钉", "打卡提醒")
            .expect("DingTalk");
        let qq = classify_notification_semantic_icon("", "QQ", "好友消息").expect("QQ");

        assert_eq!(wecom.0.name, IM_WECOM_ICON.name);
        assert_eq!(wechat.0.name, IM_WECHAT_ICON.name);
        assert_eq!(feishu.0.name, IM_FEISHU_ICON.name);
        assert_eq!(dingtalk.0.name, IM_DINGTALK_ICON.name);
        assert_eq!(qq.0.name, IM_QQ_ICON.name);
        assert_ne!(wecom.0.name, wechat.0.name);
    }

    #[test]
    fn unknown_third_party_app_falls_back_to_monogram() {
        assert!(
            classify_notification_semantic_icon("com.acme.studio", "Acme Studio", "Export ready")
                .is_none()
        );
    }

    #[test]
    fn all_ai_providers_and_agents_have_distinct_brand_icons() {
        use std::collections::HashSet;

        let providers = [
            AiProviderKind::Codex,
            AiProviderKind::Claude,
            AiProviderKind::Kimi,
            AiProviderKind::GrokBot,
            AiProviderKind::Gemini,
            AiProviderKind::GlmCodingPlan,
            AiProviderKind::WorkBuddy,
            AiProviderKind::DeepSeek,
            AiProviderKind::Kiro,
            AiProviderKind::Doubao,
            AiProviderKind::OpenCodeGo,
            AiProviderKind::MiniMaxCodingPlan,
            AiProviderKind::Antigravity,
            AiProviderKind::RelayCustom,
        ];
        let mut names = HashSet::new();
        for p in providers {
            let (svg, _, _) = ai_provider_brand_icon(p);
            assert!(!svg.body.is_empty(), "empty SVG for {p:?}");
            assert!(names.insert(svg.name), "duplicate AI provider icon {}", svg.name);
        }
        assert_eq!(names.len(), 14);

        assert_eq!(
            ai_agent_brand_icon(AiAgentKind::ClaudeCode).0.name,
            AI_CLAUDE_ICON.name
        );
        assert_eq!(
            ai_agent_brand_icon(AiAgentKind::CodexCli).0.name,
            AI_CODEX_ICON.name
        );
        assert_eq!(
            ai_agent_brand_icon(AiAgentKind::Antigravity).0.name,
            AI_ANTIGRAVITY_ICON.name
        );
        assert_eq!(
            ai_agent_brand_icon(AiAgentKind::Cursor).0.name,
            AI_CURSOR_ICON.name
        );
        assert_eq!(
            ai_agent_brand_icon(AiAgentKind::Windsurf).0.name,
            AI_WINDSURF_ICON.name
        );
    }
}

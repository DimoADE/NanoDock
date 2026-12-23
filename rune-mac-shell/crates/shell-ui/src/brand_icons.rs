//! Shared crisp vector brand icons for supported IM apps (WeChat, QQ, Feishu, DingTalk, WeCom)
//! and semantic system notification glyphs (Bluetooth, Removable Drive, Security, Wi-Fi, Battery,
//! Mail/OTP, Calendar/Reminder, Screenshot/Camera, and generic System Bell).
//!
//! Pure declarative Rune SVG/gradient rendering with zero inline sRGB RGBA literals (Gate 20)
//! and zero hardcoded springs.

use rune::{Color, El, Icon, Pixels, Spring, SurfaceFit, TextStyle, el, icon, text};
use shell_island_core::{AiAgentKind, AiProviderKind, ImAppKind};

use crate::colors::{fallback_monogram, fallback_tile_gradient, island_rgb_color};

/// Official WeChat dual speech bubbles icon (Simple Icons `wechat.svg`).
pub static IM_WECHAT_ICON: Icon = Icon {
    name: "brand-im-wechat",
    view: 24.0,
    body: r#"<path d="M8.691 2.188C3.891 2.188 0 5.476 0 9.53c0 2.212 1.17 4.203 3.002 5.55a.59.59 0 0 1 .213.665l-.39 1.48c-.019.07-.048.141-.048.213 0 .163.13.295.29.295a.326.326 0 0 0 .167-.054l1.903-1.114a.864.864 0 0 1 .717-.098 10.16 10.16 0 0 0 2.837.403c.276 0 .543-.027.811-.05-.857-2.578.157-4.972 1.932-6.446 1.703-1.415 3.882-1.98 5.853-1.838-.576-3.583-4.196-6.348-8.596-6.348zM5.785 5.991c.642 0 1.162.529 1.162 1.18a1.17 1.17 0 0 1-1.162 1.178A1.17 1.17 0 0 1 4.623 7.17c0-.651.52-1.18 1.162-1.18zm5.813 0c.642 0 1.162.529 1.162 1.18a1.17 1.17 0 0 1-1.162 1.178 1.17 1.17 0 0 1-1.162-1.178c0-.651.52-1.18 1.162-1.18zm5.34 2.867c-1.797-.052-3.746.512-5.28 1.786-1.72 1.428-2.687 3.72-1.78 6.22.942 2.453 3.666 4.229 6.884 4.229.826 0 1.622-.12 2.361-.336a.722.722 0 0 1 .598.082l1.584.926a.272.272 0 0 0 .14.047c.134 0 .24-.111.24-.247 0-.06-.023-.12-.038-.177l-.327-1.233a.582.582 0 0 1-.023-.156.49.49 0 0 1 .201-.398C23.024 18.48 24 16.82 24 14.98c0-3.21-2.931-5.837-6.656-6.088V8.89c-.135-.01-.27-.027-.407-.03zm-2.53 3.274c.535 0 .969.44.969.982a.976.976 0 0 1-.969.983.976.976 0 0 1-.969-.983c0-.542.434-.982.97-.982zm4.844 0c.535 0 .969.44.969.982a.976.976 0 0 1-.969.983.976.976 0 0 1-.969-.983c0-.542.434-.982.969-.982z" fill="currentColor"/>"#,
};

/// Official Tencent QQ penguin silhouette (Simple Icons `tencentqq.svg`).
pub static IM_QQ_ICON: Icon = Icon {
    name: "brand-im-qq",
    view: 24.0,
    body: r#"<path d="M21.395 15.035a40 40 0 0 0-.803-2.264l-1.079-2.695c.001-.032.014-.562.014-.836C19.526 4.632 17.351 0 12 0S4.474 4.632 4.474 9.241c0 .274.013.804.014.836l-1.08 2.695a39 39 0 0 0-.802 2.264c-1.021 3.283-.69 4.643-.438 4.673.54.065 2.103-2.472 2.103-2.472 0 1.469.756 3.387 2.394 4.771-.612.188-1.363.479-1.845.835-.434.32-.379.646-.301.778.343.578 5.883.369 7.482.189 1.6.18 7.14.389 7.483-.189.078-.132.132-.458-.301-.778-.483-.356-1.233-.646-1.846-.836 1.637-1.384 2.393-3.302 2.393-4.771 0 0 1.563 2.537 2.103 2.472.251-.03.581-1.39-.438-4.673" fill="currentColor"/>"#,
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

/// Official Anthropic / Claude starburst emblem (Simple Icons `claude.svg`).
pub static AI_CLAUDE_ICON: Icon = Icon {
    name: "brand-ai-claude",
    view: 24.0,
    body: r#"<path d="m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z" fill="currentColor"/>"#,
};

/// Official OpenAI / Codex blossom emblem (Simple Icons `openai.svg`).
pub static AI_CODEX_ICON: Icon = Icon {
    name: "brand-ai-codex",
    view: 24.0,
    body: r#"<path d="M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z" fill="currentColor"/>"#,
};

/// Official Google Antigravity brand mark (LobeHub `antigravity.svg`).
pub static AI_ANTIGRAVITY_ICON: Icon = Icon {
    name: "brand-ai-antigravity",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z" fill="currentColor"/>"#,
};

/// Official Google Gemini sparkle star emblem (Simple Icons `googlegemini.svg`).
pub static AI_GEMINI_ICON: Icon = Icon {
    name: "brand-ai-gemini",
    view: 24.0,
    body: r#"<path d="M11.04 19.32Q12 21.51 12 24q0-2.49.93-4.68.96-2.19 2.58-3.81t3.81-2.55Q21.51 12 24 12q-2.49 0-4.68-.93a12.3 12.3 0 0 1-3.81-2.58 12.3 12.3 0 0 1-2.58-3.81Q12 2.49 12 0q0 2.49-.96 4.68-.93 2.19-2.55 3.81a12.3 12.3 0 0 1-3.81 2.58Q2.49 12 0 12q2.49 0 4.68.96 2.19.93 3.81 2.55t2.55 3.81" fill="currentColor"/>"#,
};

/// Official DeepSeek whale emblem (LobeHub `deepseek.svg`).
pub static AI_DEEPSEEK_ICON: Icon = Icon {
    name: "brand-ai-deepseek",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M23.748 4.482c-.254-.124-.364.113-.512.234-.051.039-.094.09-.137.136-.372.397-.806.657-1.373.626-.829-.046-1.537.214-2.163.848-.133-.782-.575-1.248-1.247-1.548-.352-.156-.708-.311-.955-.65-.172-.241-.219-.51-.305-.774-.055-.16-.11-.323-.293-.35-.2-.031-.278.136-.356.276-.313.572-.434 1.202-.422 1.84.027 1.436.633 2.58 1.838 3.393.137.093.172.187.129.323-.082.28-.18.552-.266.833-.055.179-.137.217-.329.14a5.526 5.526 0 01-1.736-1.18c-.857-.828-1.631-1.742-2.597-2.458a11.365 11.365 0 00-.689-.471c-.985-.957.13-1.743.388-1.836.27-.098.093-.432-.779-.428-.872.004-1.67.295-2.687.684a3.055 3.055 0 01-.465.137 9.597 9.597 0 00-2.883-.102c-1.885.21-3.39 1.102-4.497 2.623C.082 8.606-.231 10.684.152 12.85c.403 2.284 1.569 4.175 3.36 5.653 1.858 1.533 3.997 2.284 6.438 2.14 1.482-.085 3.133-.284 4.994-1.86.47.234.962.327 1.78.397.63.059 1.236-.03 1.705-.128.735-.156.684-.837.419-.961-2.155-1.004-1.682-.595-2.113-.926 1.096-1.296 2.746-2.642 3.392-7.003.05-.347.007-.565 0-.845-.004-.17.035-.237.23-.256a4.173 4.173 0 001.545-.475c1.396-.763 1.96-2.015 2.093-3.517.02-.23-.004-.467-.247-.588zM11.581 18c-2.089-1.642-3.102-2.183-3.52-2.16-.392.024-.321.471-.235.763.09.288.207.486.371.739.114.167.192.416-.113.603-.673.416-1.842-.14-1.897-.167-1.361-.802-2.5-1.86-3.301-3.307-.774-1.393-1.224-2.887-1.298-4.482-.02-.386.093-.522.477-.592a4.696 4.696 0 011.529-.039c2.132.312 3.946 1.265 5.468 2.774.868.86 1.525 1.887 2.202 2.891.72 1.066 1.494 2.082 2.48 2.914.348.292.625.514.891.677-.802.09-2.14.11-3.054-.614zm1-6.44a.306.306 0 01.415-.287.302.302 0 01.2.288.306.306 0 01-.31.307.303.303 0 01-.304-.308zm3.11 1.596c-.2.081-.399.151-.59.16a1.245 1.245 0 01-.798-.254c-.274-.23-.47-.358-.552-.758a1.73 1.73 0 01.016-.588c.07-.327-.008-.537-.239-.727-.187-.156-.426-.199-.688-.199a.559.559 0 01-.254-.078c-.11-.054-.2-.19-.114-.358.028-.054.16-.186.192-.21.356-.202.767-.136 1.146.016.352.144.618.408 1.001.782.391.451.462.576.685.914.176.265.336.537.445.848.067.195-.019.354-.25.452z" fill="currentColor"/>"#,
};

/// Official Moonshot Kimi brand mark (LobeHub `kimi.svg`).
pub static AI_KIMI_ICON: Icon = Icon {
    name: "brand-ai-kimi",
    view: 24.0,
    body: r#"<path d="M21.846 0a1.923 1.923 0 110 3.846H20.15a.226.226 0 01-.227-.226V1.923C19.923.861 20.784 0 21.846 0z" fill="currentColor"/><path d="M11.065 11.199l7.257-7.2c.137-.136.06-.41-.116-.41H14.3a.164.164 0 00-.117.051l-7.82 7.756c-.122.12-.302.013-.302-.179V3.82c0-.127-.083-.23-.185-.23H3.186c-.103 0-.186.103-.186.23V19.77c0 .128.083.23.186.23h2.69c.103 0 .186-.102.186-.23v-3.25c0-.069.025-.135.069-.178l2.424-2.406a.158.158 0 01.205-.023l6.484 4.772a7.677 7.677 0 003.453 1.283c.108.012.2-.095.2-.23v-3.06c0-.117-.07-.212-.164-.227a5.028 5.028 0 01-2.027-.807l-5.613-4.064c-.117-.078-.132-.279-.028-.381z" fill="currentColor"/>"#,
};

/// Official xAI Grok emblem (LobeHub `grok.svg`).
pub static AI_GROK_ICON: Icon = Icon {
    name: "brand-ai-grok",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815" fill="currentColor"/>"#,
};

/// Official Zhipu GLM emblem (LobeHub `zhipu.svg`).
pub static AI_GLM_ICON: Icon = Icon {
    name: "brand-ai-glm",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M11.991 23.503a.24.24 0 00-.244.248.24.24 0 00.244.249.24.24 0 00.245-.249.24.24 0 00-.22-.247l-.025-.001zM9.671 5.365a1.697 1.697 0 011.099 2.132l-.071.172-.016.04-.018.054c-.07.16-.104.32-.104.498-.035.71.47 1.279 1.186 1.314h.366c1.309.053 2.338 1.173 2.286 2.523-.052 1.332-1.152 2.38-2.478 2.327h-.174c-.715.018-1.274.64-1.239 1.368 0 .124.018.23.053.337.209.373.54.658.96.8.75.23 1.517-.125 1.9-.782l.018-.035c.402-.64 1.17-.96 1.92-.711.854.284 1.378 1.226 1.099 2.167a1.661 1.661 0 01-2.077 1.102 1.711 1.711 0 01-.907-.711l-.017-.035c-.2-.323-.463-.58-.851-.711l-.056-.018a1.646 1.646 0 00-1.954.746 1.66 1.66 0 01-1.065.764 1.677 1.677 0 01-1.989-1.279c-.209-.906.332-1.83 1.257-2.043a1.51 1.51 0 01.296-.035h.018c.68-.071 1.151-.622 1.116-1.333a1.307 1.307 0 00-.227-.693 2.515 2.515 0 01-.366-1.403 2.39 2.39 0 01.366-1.208c.14-.195.21-.444.227-.693.018-.71-.506-1.261-1.186-1.332l-.07-.018a1.43 1.43 0 01-.299-.07l-.05-.019a1.7 1.7 0 01-1.047-2.114 1.68 1.68 0 012.094-1.101zm-5.575 10.11c.26-.264.639-.367.994-.27.355.096.633.379.728.74.095.362-.007.748-.267 1.013-.402.41-1.053.41-1.455 0a1.062 1.062 0 010-1.482zm14.845-.294c.359-.09.738.024.992.297.254.274.344.665.237 1.025-.107.36-.396.634-.756.718-.551.128-1.1-.22-1.23-.781a1.05 1.05 0 01.757-1.26zm-.064-4.39c.314.32.49.753.49 1.206 0 .452-.176.886-.49 1.206-.315.32-.74.5-1.185.5-.444 0-.87-.18-1.184-.5a1.727 1.727 0 010-2.412 1.654 1.654 0 012.369 0zm-11.243.163c.364.484.447 1.128.218 1.691a1.665 1.665 0 01-2.188.923c-.855-.36-1.26-1.358-.907-2.228a1.68 1.68 0 011.33-1.038c.593-.08 1.183.169 1.547.652zm11.545-4.221c.368 0 .708.2.892.524.184.324.184.724 0 1.048a1.026 1.026 0 01-.892.524c-.568 0-1.03-.47-1.03-1.048 0-.579.462-1.048 1.03-1.048zm-14.358 0c.368 0 .707.2.891.524.184.324.184.724 0 1.048a1.026 1.026 0 01-.891.524c-.569 0-1.03-.47-1.03-1.048 0-.579.461-1.048 1.03-1.048zm10.031-1.475c.925 0 1.675.764 1.675 1.706s-.75 1.705-1.675 1.705-1.674-.763-1.674-1.705c0-.942.75-1.706 1.674-1.706zm-2.626-.684c.362-.082.653-.356.761-.718a1.062 1.062 0 00-.238-1.028 1.017 1.017 0 00-.996-.294c-.547.14-.881.7-.752 1.257.13.558.675.907 1.225.783zm0 16.876c.359-.087.644-.36.75-.72a1.062 1.062 0 00-.237-1.019 1.018 1.018 0 00-.985-.301 1.037 1.037 0 00-.762.717c-.108.361-.017.754.239 1.028.245.263.606.377.953.305l.043-.01zM17.19 3.5a.631.631 0 00.628-.64c0-.355-.279-.64-.628-.64a.631.631 0 00-.628.64c0 .355.28.64.628.64zm-10.38 0a.631.631 0 00.628-.64c0-.355-.28-.64-.628-.64a.631.631 0 00-.628.64c0 .355.279.64.628.64zm-5.182 7.852a.631.631 0 00-.628.64c0 .354.28.639.628.639a.63.63 0 00.627-.606l.001-.034a.62.62 0 00-.628-.64zm5.182 9.13a.631.631 0 00-.628.64c0 .355.279.64.628.64a.631.631 0 00.628-.64c0-.355-.28-.64-.628-.64zm10.38.018a.631.631 0 00-.628.64c0 .355.28.64.628.64a.631.631 0 00.628-.64c0-.355-.279-.64-.628-.64zm5.182-9.148a.631.631 0 00-.628.64c0 .354.279.639.628.639a.631.631 0 00.628-.64c0-.355-.28-.64-.628-.64zm-.384-4.992a.24.24 0 00.244-.249.24.24 0 00-.244-.249.24.24 0 00-.244.249c0 .142.122.249.244.249zM11.991.497a.24.24 0 00.245-.248A.24.24 0 0011.99 0a.24.24 0 00-.244.249c0 .133.108.236.223.247l.021.001zM2.011 6.36a.24.24 0 00.245-.249.24.24 0 00-.244-.249.24.24 0 00-.244.249.24.24 0 00.244.249zm0 11.263a.24.24 0 00-.243.248.24.24 0 00.244.249.24.24 0 00.244-.249.252.252 0 00-.244-.248zm19.995-.018a.24.24 0 00-.245.248.24.24 0 00.245.25.24.24 0 00.244-.25.252.252 0 00-.244-.248z" fill="currentColor"/>"#,
};

/// Kiro friendly ghost silhouette emblem.
pub static AI_KIRO_ICON: Icon = Icon {
    name: "brand-ai-kiro",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M12 3.6c-4.1 0-7.0 3.0-7.0 7.1v8.2c0 .6.7.9 1.2.6l2.1-1.6 1.9 1.5c.5.4 1.2.4 1.6 0l1.9-1.5 2.1 1.6c.5.3 1.2 0 1.2-.6v-8.2c0-4.1-2.9-7.1-7.0-7.1Zm-2.4 7.7a1.15 1.15 0 1 1 0-2.3 1.15 1.15 0 0 1 0 2.3Zm4.8 0a1.15 1.15 0 1 1 0-2.3 1.15 1.15 0 0 1 0 2.3Z" fill="currentColor"/>"#,
};

/// Doubao rounded bean chat emblem.
/// Official Doubao brand emblem (LobeHub `doubao.svg`).
pub static AI_DOUBAO_ICON: Icon = Icon {
    name: "brand-ai-doubao",
    view: 24.0,
    body: r#"<path d="M5.31 15.756c.172-3.75 1.883-5.999 2.549-6.739-3.26 2.058-5.425 5.658-6.358 8.308v1.12C1.501 21.513 4.226 24 7.59 24a6.59 6.59 0 002.2-.375c.353-.12.7-.248 1.039-.378.913-.899 1.65-1.91 2.243-2.992-4.877 2.431-7.974.072-7.763-4.5l.002.001z" fill="currentColor" opacity="0.5"/><path d="M22.57 10.283c-1.212-.901-4.109-2.404-7.397-2.8.295 3.792.093 8.766-2.1 12.773a12.782 12.782 0 01-2.244 2.992c3.764-1.448 6.746-3.457 8.596-5.219 2.82-2.683 3.353-5.178 3.361-6.66a2.737 2.737 0 00-.216-1.084v-.002zM14.303 1.867C12.955.7 11.248 0 9.39 0 7.532 0 5.883.677 4.545 1.807 2.791 3.29 1.627 5.557 1.5 8.125v9.201c.932-2.65 3.097-6.25 6.357-8.307.5-.318 1.025-.595 1.569-.829 1.883-.801 3.878-.932 5.746-.706-.222-2.83-.718-5.002-.87-5.617h.001z" fill="currentColor"/><path d="M17.305 4.961a199.47 199.47 0 01-1.08-1.094c-.202-.213-.398-.419-.586-.622l-1.333-1.378c.151.615.648 2.786.869 5.617 3.288.395 6.185 1.898 7.396 2.8-1.306-1.275-3.475-3.487-5.266-5.323z" fill="currentColor" opacity="0.5"/>"#,
};

/// Official MiniMax acoustic wave emblem (LobeHub `minimax.svg`).
pub static AI_MINIMAX_ICON: Icon = Icon {
    name: "brand-ai-minimax",
    view: 24.0,
    body: r#"<path fill-rule="evenodd" d="M16.278 2c1.156 0 2.093.927 2.093 2.07v12.501a.74.74 0 00.744.709.74.74 0 00.743-.709V9.099a2.06 2.06 0 012.071-2.049A2.06 2.06 0 0124 9.1v6.561a.649.649 0 01-.652.645.649.649 0 01-.653-.645V9.1a.762.762 0 00-.766-.758.762.762 0 00-.766.758v7.472a2.037 2.037 0 01-2.048 2.026 2.037 2.037 0 01-2.048-2.026v-12.5a.785.785 0 00-.788-.753.785.785 0 00-.789.752l-.001 15.904A2.037 2.037 0 0113.441 22a2.037 2.037 0 01-2.048-2.026V18.04c0-.356.292-.645.652-.645.36 0 .652.289.652.645v1.934c0 .263.142.506.372.638.23.131.514.131.744 0a.734.734 0 00.372-.638V4.07c0-1.143.937-2.07 2.093-2.07zm-5.674 0c1.156 0 2.093.927 2.093 2.07v11.523a.648.648 0 01-.652.645.648.648 0 01-.652-.645V4.07a.785.785 0 00-.789-.78.785.785 0 00-.789.78v14.013a2.06 2.06 0 01-2.07 2.048 2.06 2.06 0 01-2.071-2.048V9.1a.762.762 0 00-.766-.758.762.762 0 00-.766.758v3.8a2.06 2.06 0 01-2.071 2.049A2.06 2.06 0 010 12.9v-1.378c0-.357.292-.646.652-.646.36 0 .653.29.653.646V12.9c0 .418.343.757.766.757s.766-.339.766-.757V9.099a2.06 2.06 0 012.07-2.048 2.06 2.06 0 012.071 2.048v8.984c0 .419.343.758.767.758.423 0 .766-.339.766-.758V4.07c0-1.143.937-2.07 2.093-2.07z" fill="currentColor"/>"#,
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

/// Official Cursor 3D isometric cursor emblem (Simple Icons `cursor.svg`).
pub static AI_CURSOR_ICON: Icon = Icon {
    name: "brand-ai-cursor",
    view: 24.0,
    body: r#"<path d="M11.503.131 1.891 5.678a.84.84 0 0 0-.42.726v11.188c0 .3.162.575.42.724l9.609 5.55a1 1 0 0 0 .998 0l9.61-5.55a.84.84 0 0 0 .42-.724V6.404a.84.84 0 0 0-.42-.726L12.497.131a1.01 1.01 0 0 0-.996 0M2.657 6.338h18.55c.263 0 .43.287.297.515L12.23 22.918c-.062.107-.229.064-.229-.06V12.335a.59.59 0 0 0-.295-.51l-9.11-5.257c-.109-.063-.064-.23.061-.23" fill="currentColor"/>"#,
};

/// Official Windsurf ribbon emblem (Simple Icons `windsurf.svg`).
pub static AI_WINDSURF_ICON: Icon = Icon {
    name: "brand-ai-windsurf",
    view: 24.0,
    body: r#"<path d="M23.55 5.067c-1.2038-.002-2.1806.973-2.1806 2.1765v4.8676c0 .972-.8035 1.7594-1.7597 1.7594-.568 0-1.1352-.286-1.4718-.7659l-4.9713-7.1003c-.4125-.5896-1.0837-.941-1.8103-.941-1.1334 0-2.1533.9635-2.1533 2.153v4.8957c0 .972-.7969 1.7594-1.7596 1.7594-.57 0-1.1363-.286-1.4728-.7658L.4076 5.1598C.2822 4.9798 0 5.0688 0 5.2882v4.2452c0 .2147.0656.4228.1884.599l5.4748 7.8183c.3234.462.8006.8052 1.3509.9298 1.3771.313 2.6446-.747 2.6446-2.0977v-4.893c0-.972.7875-1.7593 1.7596-1.7593h.003a1.798 1.798 0 0 1 1.4718.7658l4.9723 7.0994c.4135.5905 1.05.941 1.8093.941 1.1587 0 2.1515-.9645 2.1515-2.153v-4.8948c0-.972.7875-1.7594 1.7596-1.7594h.194a.22.22 0 0 0 .2204-.2202v-4.622a.22.22 0 0 0-.2203-.2203Z" fill="currentColor"/>"#,
};

/// Returns `(svg_icon, top_rgb, bot_rgb)` for any supported [`AiProviderKind`].
#[inline]
pub fn ai_provider_brand_icon(provider: AiProviderKind) -> (&'static Icon, [u8; 3], [u8; 3]) {
    match provider {
        AiProviderKind::Claude => (&AI_CLAUDE_ICON, [217, 119, 87], [198, 96, 62]),
        AiProviderKind::Codex => (&AI_CODEX_ICON, [16, 163, 127], [12, 138, 106]),
        AiProviderKind::Antigravity => (&AI_ANTIGRAVITY_ICON, [66, 133, 244], [49, 134, 255]),
        AiProviderKind::Gemini => (&AI_GEMINI_ICON, [71, 150, 227], [139, 92, 246]),
        AiProviderKind::DeepSeek => (&AI_DEEPSEEK_ICON, [77, 107, 254], [58, 82, 228]),
        AiProviderKind::Kimi => (&AI_KIMI_ICON, [68, 144, 255], [38, 102, 232]),
        AiProviderKind::GrokBot => (&AI_GROK_ICON, [196, 181, 253], [168, 85, 247]),
        AiProviderKind::GlmCodingPlan => (&AI_GLM_ICON, [56, 89, 255], [38, 122, 244]),
        AiProviderKind::Kiro => (&AI_KIRO_ICON, [148, 102, 255], [104, 60, 224]),
        AiProviderKind::Doubao => (&AI_DOUBAO_ICON, [250, 82, 114], [216, 44, 82]),
        AiProviderKind::MiniMaxCodingPlan => (&AI_MINIMAX_ICON, [242, 84, 162], [226, 22, 126]),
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
        AiAgentKind::OpenCode => ai_provider_brand_icon(AiProviderKind::OpenCodeGo),
        AiAgentKind::Antigravity => ai_provider_brand_icon(AiProviderKind::Antigravity),
        AiAgentKind::Cursor => (&AI_CURSOR_ICON, [186, 196, 214], [140, 152, 174]),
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

fn render_clean_brand_glyph(svg: &'static Icon, rgb: [u8; 3], size_dip: f32) -> El {
    el().size(size_dip, size_dip)
        .center()
        .motion(Spring::NONE)
        .child(
            icon(svg, size_dip * 0.86)
                .color(island_rgb_color(rgb, 1.0))
                .motion(Spring::NONE),
        )
}

/// Renders a clean, frameless official vector brand icon for an [`AiProviderKind`].
pub fn render_ai_provider_icon(provider: AiProviderKind, size_dip: f32, _radius_dip: f32) -> El {
    let (svg, color_rgb, _) = ai_provider_brand_icon(provider);
    render_clean_brand_glyph(svg, color_rgb, size_dip)
}

/// Renders a clean, frameless official vector brand icon for a local [`AiAgentKind`].
pub fn render_ai_agent_icon(kind: AiAgentKind, size_dip: f32, _radius_dip: f32) -> El {
    let (svg, color_rgb, _) = ai_agent_brand_icon(kind);
    render_clean_brand_glyph(svg, color_rgb, size_dip)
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

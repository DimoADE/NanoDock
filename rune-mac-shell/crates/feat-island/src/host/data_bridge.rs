//! Plugin metadata, widget-tree bridging via [`IslandHostBridge`], cached weather extraction,
//! and IM app icon resolution for NanoIsland.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use nano_i18n::{UiLocale, loc3};
use shell_island_core::{ImAppKind, ImUnreadEntry};
use shell_ui::RgbaImage;
use shell_widget_ir::{CallbackToken, KeyedWidgetNode, WidgetNode, WidgetSize, WidgetTree};

use crate::ui::IslandPluginCard;

use super::bridge_api::{CachedWeatherLookup, IslandHostBridge, island_widget_instance_id};
use super::media_bridge::has_ascii_token;

struct PluginMetaSpec {
    keys: &'static [&'static str],
    title: (&'static str, &'static str, &'static str),
    summary: (&'static str, &'static str, &'static str),
    accent: [u8; 3],
}

const PLUGIN_META_TABLE: &[PluginMetaSpec] = &[
    PluginMetaSpec {
        keys: &["focus_pomodoro"],
        title: ("Pomodoro", "番茄鐘", "番茄钟"),
        summary: ("25:00 Focus", "25:00 專注計時", "25:00 专注计时"),
        accent: [255, 69, 58],
    },
    PluginMetaSpec {
        keys: &["weather_air"],
        title: ("Weather", "天氣", "天气"),
        summary: ("Live forecast", "即時天氣與空氣", "实时天气与空气"),
        accent: [90, 200, 250],
    },
    PluginMetaSpec {
        keys: &["system_pulse"],
        title: ("System Pulse", "系統脈動", "系统脉搏"),
        summary: ("CPU & Memory", "CPU 與記憶體負載", "CPU 与内存负载"),
        accent: [48, 209, 88],
    },
    PluginMetaSpec {
        keys: &["__media__", "media"],
        title: ("Media", "媒體", "媒体"),
        summary: ("Now playing & synced lyrics", "正在播放與同步歌詞", "正在播放与同步歌词"),
        accent: [255, 55, 95],
    },
    PluginMetaSpec {
        keys: &["__calendar__"],
        title: ("Calendar", "日程", "日程"),
        summary: ("Month calendar & meetings", "月曆、農曆與會議", "月历、农历与会议"),
        accent: [255, 69, 58],
    },
    PluginMetaSpec {
        keys: &["__todos__"],
        title: ("Todos", "待辦", "待办"),
        summary: ("Quick tasks & reminders", "快捷待辦與提醒", "快捷待办与提醒"),
        accent: [48, 209, 88],
    },
    PluginMetaSpec {
        keys: &["__health__"],
        title: ("Health", "健康提醒", "健康提醒"),
        summary: ("Water, sedentary & eye care", "喝水、久坐與護眼", "喝水、久坐与护眼"),
        accent: [50, 173, 230],
    },
    PluginMetaSpec {
        keys: &["__shelf__"],
        title: ("Shelf", "置物架", "置物架"),
        summary: ("Drop files, pack & OCR", "拖放暫存、打包與識別", "拖放暂存、打包与识别"),
        accent: [255, 159, 10],
    },
    PluginMetaSpec {
        keys: &["__clipboard__"],
        title: ("Clipboard", "剪貼簿", "剪贴板"),
        summary: ("Rich text, image & file history", "文字、圖片與檔案歷史", "文本、图片与文件历史"),
        accent: [255, 179, 64],
    },
    PluginMetaSpec {
        keys: &["__mail__"],
        title: ("Mail & OTP", "郵箱與驗證碼", "邮箱与验证码"),
        summary: ("Inbox & verification codes", "收件匣與驗證碼", "收件箱与验证码"),
        accent: [88, 86, 214],
    },
    PluginMetaSpec {
        keys: &["__ai_quota__"],
        title: ("AI Quota", "AI 額度", "AI 额度"),
        summary: ("Multi-provider usage & limits", "多服務額度與重置倒計時", "多服务额度与重置倒计时"),
        accent: [175, 82, 222],
    },
    PluginMetaSpec {
        keys: &["__ai_agents__"],
        title: ("Agent Board", "Agent 看板", "Agent 看板"),
        summary: ("Local coding agents status", "本機編碼智能體狀態", "本地编码智能体状态"),
        accent: [99, 102, 241],
    },
    PluginMetaSpec {
        keys: &["__performance__"],
        title: ("Performance", "系統效能", "系统性能"),
        summary: ("CPU, GPU & dev ports", "處理器、顯示卡與連接埠", "处理器、显卡与端口"),
        accent: [10, 132, 255],
    },
    PluginMetaSpec {
        keys: &["__devices__"],
        title: ("Wireless Devices", "無線裝置", "无线设备"),
        summary: ("Bluetooth & 2.4G battery", "藍牙與無線外設電量", "蓝牙与无线外设电量"),
        accent: [10, 132, 255],
    },
    PluginMetaSpec {
        keys: &["__network__", "network"],
        title: ("Network & Proxy", "網路與代理", "网络与代理"),
        summary: ("Live speed, TUN & latency", "即時網速、代理與延遲", "实时网速、代理与延迟"),
        accent: [10, 132, 255],
    },
    PluginMetaSpec {
        keys: &["__messages__"],
        title: ("IM Messages", "IM 訊息", "IM 消息"),
        summary: ("WeChat, QQ, Feishu & DingTalk", "微信、QQ、飛書與釘釘未讀", "微信、QQ、飞书与钉钉未读"),
        accent: [52, 199, 89],
    },
    PluginMetaSpec {
        keys: &["__privacy__"],
        title: ("Privacy Guard", "隱私守護", "隐私守护"),
        summary: ("Camera, mic & screen share", "相機、麥克風與螢幕共用", "摄像头、麦克风与屏幕共享"),
        accent: [255, 149, 0],
    },
    PluginMetaSpec {
        keys: &["__shelf_clip__"],
        title: ("Shelf & Clipboard", "置物與剪貼簿", "置物与剪贴板"),
        summary: ("Drop files & clips", "檔案暫存與剪貼簿", "文件暂存与剪贴板"),
        accent: [255, 159, 10],
    },
    PluginMetaSpec {
        keys: &["__daily__"],
        title: ("Daily & Health", "日程與健康", "日程与健康"),
        summary: ("Calendar, todos & rhythm", "日程、待辦與健康", "日程、待办与健康"),
        accent: [48, 209, 88],
    },
    PluginMetaSpec {
        keys: &["__ai__"],
        title: ("AI Quota & Tokens", "AI 額度與 Token", "AI 额度与 Token"),
        summary: ("Quotas, tokens & agents", "額度、Token 與 Agent", "额度、Token 与 Agent"),
        accent: [175, 82, 222],
    },
];

/// Returns `(localized_title, fallback_summary, accent_rgb)` for a NanoIsland module or plugin ID.
pub(crate) fn plugin_metadata(widget_id: &str, locale: UiLocale) -> (String, String, [u8; 3]) {
    let key = widget_id.trim().to_ascii_lowercase();
    if let Some(spec) = PLUGIN_META_TABLE
        .iter()
        .find(|s| s.keys.contains(&key.as_str()))
    {
        return (
            loc3(locale, spec.title.2, spec.title.1, spec.title.0).to_owned(),
            loc3(locale, spec.summary.2, spec.summary.1, spec.summary.0).to_owned(),
            spec.accent,
        );
    }
    (
        key.trim_matches('_').replace('_', " "),
        loc3(locale, "自定义小组件", "自訂小元件", "Custom plugin").to_owned(),
        [191, 90, 242],
    )
}

/// Attempts to build mounted [`IslandPluginCard`] snapshots and a lookup map of expanded widget
/// instance IDs (keyed by lowercased widget ID) without blocking.
///
/// Returns `None` when the host widget controller is currently contended, signaling callers to
/// retain their live `mounted_cards` instead of overwriting them with empty `None` trees.
pub(crate) fn try_build_plugin_cards_and_ids(
    mounted_ids: &[String],
    bridge: &dyn IslandHostBridge,
    locale: UiLocale,
) -> Option<(Vec<IslandPluginCard>, HashMap<String, u64>)> {
    let mut tree_map = bridge.resolve_mounted_plugin_trees(mounted_ids, locale)?;
    let mut cards = Vec::with_capacity(mounted_ids.len());
    let mut ids = HashMap::with_capacity(mounted_ids.len());
    for raw_id in mounted_ids {
        let widget_id = raw_id.trim();
        if widget_id.is_empty() {
            continue;
        }
        let key_lower = widget_id.to_ascii_lowercase();
        ids.insert(
            key_lower.clone(),
            island_widget_instance_id(widget_id, WidgetSize::IslandExpanded),
        );
        let (title, summary, accent_rgb) = plugin_metadata(widget_id, locale);
        let trees = tree_map
            .remove(widget_id)
            .or_else(|| tree_map.remove(&key_lower))
            .unwrap_or_default();
        cards.push(IslandPluginCard {
            widget_id: widget_id.to_owned(),
            title,
            summary,
            accent_rgb,
            tree_compact: trees.compact,
            tree_expanded: trees.expanded,
            tree_vertical: trees.vertical,
            tree_detached: trees.detached,
        });
    }
    Some((cards, ids))
}

/// Extracts a concise live weather summary (e.g. `"22° 晴"`) from any already-evaluated
/// `"weather_air"` [`WidgetTree`] via [`IslandHostBridge`], performing zero extra network
/// requests. Returns `None` if the host widget controller lock is contended.
pub(crate) fn extract_cached_weather_text(
    bridge: &dyn IslandHostBridge,
) -> Option<Option<String>> {
    match bridge.resolve_cached_weather_tree() {
        CachedWeatherLookup::Ready(tree) => Some(tree.as_ref().and_then(summarize_weather_tree)),
        CachedWeatherLookup::Busy => None,
    }
}

fn summarize_weather_tree(tree: &WidgetTree) -> Option<String> {
    if tree.skeleton_loading {
        return None;
    }
    let mut temp: Option<String> = None;
    let mut cond: Option<String> = None;
    let mut inline_txt: Option<String> = None;
    collect_weather_fields(&tree.root, &mut temp, &mut cond, &mut inline_txt);

    if let Some(raw_temp) = temp {
        let t = raw_temp.trim();
        if !t.is_empty() {
            if let Some(raw_cond) = cond {
                let c = raw_cond.trim();
                if !c.is_empty() {
                    let short_t = t
                        .strip_suffix("°C")
                        .or_else(|| t.strip_suffix("°F"))
                        .map(|n| format!("{n}°"))
                        .unwrap_or_else(|| t.to_owned());
                    return Some(format!("{short_t} {c}"));
                }
            }
            return Some(t.to_owned());
        }
    }
    inline_txt.and_then(|raw| {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn collect_weather_fields(
    keyed: &KeyedWidgetNode,
    temp: &mut Option<String>,
    cond: &mut Option<String>,
    inline_txt: &mut Option<String>,
) {
    match &keyed.node {
        WidgetNode::Text { value, .. } => match keyed.key.as_str() {
            "tp" | "temp" if temp.is_none() => *temp = Some(value.clone()),
            "cd" | "cond" if cond.is_none() => *cond = Some(value.clone()),
            "txt" if inline_txt.is_none() => *inline_txt = Some(value.clone()),
            _ => {}
        },
        WidgetNode::ProgressRing {
            center_label: Some(lbl),
            ..
        } if temp.is_none() && lbl.contains('°') => {
            *temp = Some(lbl.clone());
        }
        WidgetNode::Column { children, .. }
        | WidgetNode::Row { children, .. }
        | WidgetNode::ZStack { children } => {
            for child in children {
                collect_weather_fields(child, temp, cond, inline_txt);
            }
        }
        WidgetNode::CardSection { child, .. } => {
            collect_weather_fields(child, temp, cond, inline_txt);
        }
        _ => {}
    }
}

/// Routes a NanoIsland widget interactive [`CallbackToken`] through [`IslandHostBridge`].
pub(crate) fn dispatch_island_widget_action(token: CallbackToken, bridge: &dyn IslandHostBridge) {
    bridge.invoke_widget_callback(token);
}

const IM_ICON_RETRY_COOLDOWN: Duration = Duration::from_secs(15);

/// Returns `true` when `raw` (lowercased) clearly belongs to a non-IM sibling of `app` (for
/// example `QQMusic.exe` / `"QQ音乐"` for `ImAppKind::Qq`, or `"企业微信"` for `ImAppKind::WeChat`).
fn is_excluded_sibling_text(app: ImAppKind, lower: &str) -> bool {
    match app {
        ImAppKind::WeChat => {
            lower.contains("wxwork") || lower.contains("wecom") || lower.contains("企业微信")
        }
        ImAppKind::Qq => {
            lower.contains("music")
                || lower.contains("qmusic")
                || lower.contains("音乐")
                || lower.contains("browser")
                || lower.contains("浏览器")
                || lower.contains("game")
                || lower.contains("游戏")
                || lower.contains("mail")
                || lower.contains("邮箱")
                || lower.contains("player")
                || lower.contains("影音")
                || lower.contains("pinyin")
                || lower.contains("输入法")
                || lower.contains("pcmgr")
                || lower.contains("管家")
                || lower.contains("qqlive")
                || lower.contains("腾讯视频")
        }
        _ => false,
    }
}

/// Returns `true` when an app ID, title, AUMID, or executable path matches `app` without
/// cross-matching sibling apps (e.g., `WeCom` vs `WeChat` or `QQMusic` vs `QQ`).
#[must_use]
pub fn matches_im_app_text(app: ImAppKind, raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() || is_excluded_sibling_text(app, &lower) {
        return false;
    }
    match app {
        ImAppKind::WeChat => {
            lower.contains("wechat") || lower.contains("weixin") || lower.contains("微信")
        }
        ImAppKind::Qq => {
            lower.contains("tencent.qq")
                || lower.contains("qqnt")
                || has_ascii_token(&lower, "qq")
                || has_ascii_token(&lower, "tim")
        }
        ImAppKind::Feishu => {
            lower.contains("feishu") || lower.contains("lark") || lower.contains("飞书")
        }
        ImAppKind::DingTalk => lower.contains("dingtalk") || lower.contains("钉钉"),
        ImAppKind::WeCom => {
            lower.contains("wxwork") || lower.contains("wecom") || lower.contains("企业微信")
        }
    }
}

/// Evaluates an entire app entry (`app_id`, `title`, `aumid`, `exe_path`, `launch_path`) together:
/// if ANY field indicates a sibling app (such as `QQMusic.exe` or `"QQ音乐"` alongside an
/// ambiguous ID/folder), the entire entry is rejected before positive matching.
#[must_use]
pub fn matches_im_app_entry(app: ImAppKind, fields: &[&str]) -> bool {
    let mut matched = false;
    for &raw in fields {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if is_excluded_sibling_text(app, &lower) {
            return false;
        }
        if matches_im_app_text(app, &lower) {
            matched = true;
        }
    }
    matched
}

/// Per-[`ImAppKind`] extraction cache with negative retry cooldown so real Win32 IM app icons are
/// extracted at most once per app (retrying immediately if a non-zero `target_hwnd` newly appears).
#[derive(Default)]
pub(crate) struct ImAppIconCache {
    resolved: HashMap<ImAppKind, RgbaImage>,
    last_miss: HashMap<ImAppKind, (isize, Instant)>,
}

impl ImAppIconCache {
    pub(crate) fn clear(&mut self) {
        self.resolved.clear();
        self.last_miss.clear();
    }

    pub(crate) fn collect_new_icons_for_unreads(
        &mut self,
        unreads: &[ImUnreadEntry],
        bridge: &dyn IslandHostBridge,
    ) -> Vec<(ImAppKind, RgbaImage)> {
        if unreads.is_empty() {
            return Vec::new();
        }
        let mut newly_loaded = Vec::new();
        for entry in unreads {
            if self.resolved.contains_key(&entry.app) {
                continue;
            }
            if let Some(&(prev_hwnd, last_at)) = self.last_miss.get(&entry.app) {
                let got_new_hwnd = entry.target_hwnd != 0 && entry.target_hwnd != prev_hwnd;
                if !got_new_hwnd && last_at.elapsed() < IM_ICON_RETRY_COOLDOWN {
                    continue;
                }
            }
            if let Some(img) = bridge.resolve_im_app_icon_rgba(entry.app, entry.target_hwnd) {
                self.last_miss.remove(&entry.app);
                self.resolved.insert(entry.app, img.clone());
                newly_loaded.push((entry.app, img));
            } else {
                self.last_miss
                    .insert(entry.app, (entry.target_hwnd, Instant::now()));
            }
        }
        newly_loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_widget_ir::{CrossAlign, FontRole, SemanticRole, WidgetBackground};

    #[test]
    fn plugin_metadata_localizes_traditional_chinese_distinctly_from_simplified() {
        for id in [
            "__shelf_clip__",
            "__mail__",
            "__daily__",
            "__ai__",
            "__performance__",
            "__devices__",
            "focus_pomodoro",
            "weather_air",
            "system_pulse",
            "__media__",
            "__network__",
        ] {
            let (t_cn, s_cn, _) = plugin_metadata(id, UiLocale::ZhCn);
            let (t_tw, s_tw, _) = plugin_metadata(id, UiLocale::ZhTw);
            let (t_hk, s_hk, _) = plugin_metadata(id, UiLocale::ZhHk);
            let (t_en, s_en, _) = plugin_metadata(id, UiLocale::EnUs);
            assert_eq!(t_tw, t_hk);
            assert_eq!(s_tw, s_hk);
            assert_ne!(t_en, t_cn);
            assert_ne!(s_en, s_cn);
            assert!(
                t_tw != t_cn || s_tw != s_cn,
                "ZhTw should localize title or summary for {id}: ({t_tw}, {s_tw})"
            );
        }
    }

    #[test]
    fn summarize_weather_tree_extracts_compact_temp_and_condition_and_skips_loading() {
        let mk_text = |key: &str, value: &str| {
            KeyedWidgetNode::new(
                key,
                WidgetNode::Text {
                    value: value.to_owned(),
                    font: FontRole::Caption,
                    size_dip: 12.0,
                    bold: true,
                    tabular_nums: true,
                    max_lines: 1,
                    role: SemanticRole::OnColor,
                },
            )
        };
        let tree = WidgetTree {
            manifest_id: "weather_air".into(),
            size: WidgetSize::IslandCompact,
            background: WidgetBackground::default(),
            root: KeyedWidgetNode::new(
                "ic",
                WidgetNode::Row {
                    gap_dip: 6.0,
                    padding_dip: 6.0,
                    align: CrossAlign::Center,
                    children: vec![
                        mk_text("city", "上海"),
                        mk_text("tp", "22°C"),
                        mk_text("cd", "晴"),
                    ],
                },
            ),
            next_refresh_secs: 600,
            smart_relevance_score: 0.9,
            skeleton_loading: false,
        };
        assert_eq!(summarize_weather_tree(&tree).as_deref(), Some("22° 晴"));

        let mut loading_tree = tree;
        loading_tree.skeleton_loading = true;
        assert_eq!(summarize_weather_tree(&loading_tree), None);
    }

    #[test]
    fn matches_im_app_text_separates_wechat_wecom_and_excludes_qq_siblings() {
        assert!(matches_im_app_text(
            ImAppKind::WeChat,
            r"C:\Apps\WeChat\WeChat.exe"
        ));
        assert!(matches_im_app_text(ImAppKind::WeChat, "微信"));
        assert!(!matches_im_app_text(ImAppKind::WeChat, "企业微信"));
        assert!(!matches_im_app_text(ImAppKind::WeChat, "WXWork.exe"));
        assert!(matches_im_app_text(ImAppKind::WeCom, "企业微信"));
        assert!(matches_im_app_text(ImAppKind::WeCom, "WXWork.exe"));
        assert!(matches_im_app_text(ImAppKind::Qq, r"C:\Tencent\QQ\QQ.exe"));
        assert!(matches_im_app_text(ImAppKind::Qq, "TIM.exe"));
        assert!(!matches_im_app_text(ImAppKind::Qq, "QQ音乐"));
        assert!(!matches_im_app_text(ImAppKind::Qq, "QQBrowser.exe"));
        assert!(!matches_im_app_text(ImAppKind::Qq, "DateTime"));
        assert!(matches_im_app_text(ImAppKind::Feishu, "Lark.exe"));
        assert!(matches_im_app_text(ImAppKind::Feishu, "飞书"));
        assert!(matches_im_app_text(ImAppKind::DingTalk, "DingTalk.exe"));
        assert!(matches_im_app_text(ImAppKind::DingTalk, "钉钉"));

        // Whole-entry matching rejects QQ Music even if one ambiguous field mentions "qq".
        assert!(!matches_im_app_entry(
            ImAppKind::Qq,
            &["qq", "QQ音乐", r"C:\Tencent\QQMusic\QQMusic.exe", ""]
        ));
        assert!(!matches_im_app_entry(
            ImAppKind::Qq,
            &["tencent.qq", "QQ", r"C:\Program Files\QQMusic\QQMusic.exe", ""]
        ));
        assert!(matches_im_app_entry(
            ImAppKind::Qq,
            &["tencent.qq", "QQ", r"C:\Program Files\Tencent\QQNT\QQ.exe", ""]
        ));
        assert!(!matches_im_app_entry(
            ImAppKind::WeChat,
            &["wechat", "企业微信", r"C:\WXWork\WXWork.exe", ""]
        ));
    }
}

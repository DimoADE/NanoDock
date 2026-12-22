//! Starter DIY `.rn` templates and offline curated Workshop catalog entries.

use serde::{Deserialize, Serialize};
use shell_widget_ir::WidgetSize;

/// Built-in starter scaffolds users can generate with one click from the Widget Workshop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkshopTemplateKind {
    Counter,
    Countdown,
    ApiPulse,
}

impl WorkshopTemplateKind {
    pub const ALL: [Self; 3] = [Self::Counter, Self::Countdown, Self::ApiPulse];

    pub fn default_id(self) -> &'static str {
        match self {
            Self::Counter => "diy_habit_counter",
            Self::Countdown => "diy_countdown",
            Self::ApiPulse => "diy_api_pulse",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Counter => "互动打卡计数器",
            Self::Countdown => "目标倒数日卡片",
            Self::ApiPulse => "HTTPS API 实时数据",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Counter => "Interactive Counter",
            Self::Countdown => "Goal Countdown",
            Self::ApiPulse => "HTTPS API Pulse",
        }
    }

    pub fn summary_zh(self) -> &'static str {
        match self {
            Self::Counter => "演示 storage.kv 持久化存储与按钮交互回调 on_action",
            Self::Countdown => "演示渐变玻璃卡片、环形进度条与时间计算",
            Self::ApiPulse => "演示 net.http 域名白名单与异步 SWR JSON 拉取",
        }
    }

    pub fn summary_en(self) -> &'static str {
        match self {
            Self::Counter => "Demonstrates storage.kv persistence and on_action button clicks",
            Self::Countdown => "Demonstrates gradient glass surfaces, progress rings, and time APIs",
            Self::ApiPulse => "Demonstrates allowlisted HTTPS net.http SWR JSON fetching",
        }
    }

    /// Renders a valid `.rn` starter script personalized with `widget_id` and `display_name`.
    pub fn render_source(self, widget_id: &str, display_name: &str) -> String {
        let safe_name = escape_rune_str(display_name);
        match self {
            Self::Counter => TEMPLATE_COUNTER
                .replace("__WIDGET_ID__", widget_id)
                .replace("__WIDGET_NAME__", &safe_name),
            Self::Countdown => TEMPLATE_COUNTDOWN
                .replace("__WIDGET_ID__", widget_id)
                .replace("__WIDGET_NAME__", &safe_name),
            Self::ApiPulse => TEMPLATE_API_PULSE
                .replace("__WIDGET_ID__", widget_id)
                .replace("__WIDGET_NAME__", &safe_name),
        }
    }
}

/// Community or curated Workshop item parsed from `registry.json` or bundled offline fallback.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopCatalogEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub name_en: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub description_en: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub sizes: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub allow_domains: Vec<String>,
    #[serde(default)]
    pub script_url: String,
    /// Optional embedded source for offline curated samples (skipped in remote registry JSON).
    #[serde(default, skip_serializing)]
    pub bundled_source: Option<String>,
}

impl WorkshopCatalogEntry {
    /// Returns `true` when any declared size identifier parses to a NanoIsland form factor.
    pub fn supports_island(&self) -> bool {
        self.sizes
            .iter()
            .filter_map(|s| WidgetSize::from_str_id(s))
            .any(WidgetSize::is_island)
    }
}

/// Curated offline catalog mirrored by `docs/widget-workshop/registry.json` so Workshop works
/// out of the box even without internet access.
pub fn bundled_workshop_catalog() -> Vec<WorkshopCatalogEntry> {
    vec![
        WorkshopCatalogEntry {
            id: "workshop_habit_counter".into(),
            name: "习惯打卡计数器".into(),
            name_en: "Habit Counter".into(),
            description: "点击 +1 / 重置记录每日喝水、提交代码或专注次数，数据本地持久化。".into(),
            description_en: "Tap +1 or reset to track daily habits with local KV persistence.".into(),
            author: "NanoDock Community".into(),
            version: "1.0.0".into(),
            category: "productivity".into(),
            sizes: vec![
                "small".into(),
                "medium".into(),
                "acc_rect".into(),
                "island_compact".into(),
                "island_expanded".into(),
                "island_vertical".into(),
                "island_detached".into(),
            ],
            permissions: vec!["storage.kv".into()],
            allow_domains: Vec::new(),
            script_url: "https://raw.githubusercontent.com/DimoADE/NanoDock/main/docs/widget-workshop/samples/workshop_habit_counter.rn".into(),
            bundled_source: Some(WorkshopTemplateKind::Counter.render_source(
                "workshop_habit_counter",
                "习惯打卡计数器",
            )),
        },
        WorkshopCatalogEntry {
            id: "workshop_year_progress".into(),
            name: "年度进度与倒计时".into(),
            name_en: "Year Progress".into(),
            description: "以液态玻璃渐变卡片与环形仪表实时追踪年度时间进度。".into(),
            description_en: "Track annual time progress with a Liquid Glass gradient card and ring gauge.".into(),
            author: "NanoDock Community".into(),
            version: "1.0.0".into(),
            category: "clock".into(),
            sizes: vec!["small".into(), "medium".into(), "acc_rect".into()],
            permissions: vec!["time".into()],
            allow_domains: Vec::new(),
            script_url: "https://raw.githubusercontent.com/DimoADE/NanoDock/main/docs/widget-workshop/samples/workshop_year_progress.rn".into(),
            bundled_source: Some(WorkshopTemplateKind::Countdown.render_source(
                "workshop_year_progress",
                "年度进度与倒计时",
            )),
        },
        WorkshopCatalogEntry {
            id: "workshop_github_pulse".into(),
            name: "GitHub 仓库星标看板".into(),
            name_en: "GitHub Repo Pulse".into(),
            description: "通过域名白名单拉取 GitHub 公开仓库的 Star、Fork 与 Open Issues 数据。".into(),
            description_en: "Fetch public GitHub stars, forks, and open issues via allowlisted HTTPS.".into(),
            author: "NanoDock Community".into(),
            version: "1.0.0".into(),
            category: "utilities".into(),
            sizes: vec!["small".into(), "medium".into()],
            permissions: vec!["net.http".into(), "deep_link".into()],
            allow_domains: vec!["api.github.com".into()],
            script_url: "https://raw.githubusercontent.com/DimoADE/NanoDock/main/docs/widget-workshop/samples/workshop_github_pulse.rn".into(),
            bundled_source: Some(WorkshopTemplateKind::ApiPulse.render_source(
                "workshop_github_pulse",
                "GitHub 仓库星标看板",
            )),
        },
    ]
}

fn escape_rune_str(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    if out.trim().is_empty() {
        "My Widget".into()
    } else {
        out
    }
}

const TEMPLATE_COUNTER: &str = r#"pub fn manifest() {
    #{
        id: "__WIDGET_ID__",
        name: "__WIDGET_NAME__",
        description: "可交互本地打卡计数器（支持点击 +1 / 重置与 KV 持久化）",
        author: "DIY Creator",
        category: "productivity",
        icon: "checkmark.circle.fill",
        accent_rgb: [10, 132, 255],
        sizes: [
            "small",
            "medium",
            "acc_rect",
            "island_compact",
            "island_expanded",
            "island_vertical",
            "island_detached",
        ],
        permissions: ["storage.kv"],
        allow_domains: [],
        default_refresh_secs: 600,
    }
}

fn read_count() {
    match ::host::storage::get_str("count") {
        Some(raw) => {
            let acc = 0;
            for ch in raw.chars() {
                if ch >= '0' && ch <= '9' {
                    let d = match ch {
                        '0' => 0, '1' => 1, '2' => 2, '3' => 3, '4' => 4,
                        '5' => 5, '6' => 6, '7' => 7, '8' => 8, _ => 9,
                    };
                    acc = acc * 10 + d;
                }
            }
            acc
        }
        None => 0,
    }
}

pub fn on_action(slot_id, _ctx) {
    let cur = read_count();
    if slot_id == "inc" {
        let next = cur + 1;
        ::host::storage::set_str("count", `${next}`);
    } else if slot_id == "reset" {
        ::host::storage::set_str("count", "0");
    }
}

pub fn render(ctx) {
    let count = read_count();
    let goal = 8;
    let progress = if count >= goal { 1.0 } else { (count as f64) / (goal as f64) };
    let title = ::host::i18n::tr("__WIDGET_NAME__", "__WIDGET_NAME__", "__WIDGET_NAME__");
    let sub = ::host::i18n::tr(`今日目标 ${count}/${goal}`, `今日目標 ${count}/${goal}`, `Goal ${count}/${goal}`);

    if ctx.size == "island_compact" {
        let root = ::ui::row("ic", 6.0, 6.0, "center", [
            ::ui::icon("ico", "checkmark.circle.fill", 14.0, "accent"),
            ::ui::text("t", title, "caption", 11.5, #{ role: "primary", bold: true }),
            ::ui::spacer("sp", 4.0),
            ::ui::text("v", `${count}/${goal}`, "mono", 12.0, #{ role: "accent", bold: true, tabular: true }),
            ::ui::button("inc_btn", "", "inc", "accent", #{ symbol: "plus", min_w: 24.0, min_h: 24.0 }),
        ]);
        return ::ui::tree(::ui::glass_bg(), 600, 0.72, root);
    }

    if ctx.size == "island_vertical" {
        let root = ::ui::col("iv", 6.0, 6.0, "center", [
            ::ui::icon("ico", "checkmark.circle.fill", 14.0, "accent"),
            ::ui::ring("ring", progress, 26.0, "accent", #{ stroke: 3.0 }),
            ::ui::text("v", `${count}/${goal}`, "micro", 11.0, #{ role: "primary", bold: true, tabular: true }),
            ::ui::spacer("sp", 2.0),
            ::ui::button("inc_btn", "", "inc", "accent", #{ symbol: "plus", min_w: 26.0, min_h: 26.0 }),
        ]);
        return ::ui::tree(::ui::glass_bg(), 600, 0.72, root);
    }

    if ctx.size == "island_detached" {
        let root = ::ui::row("id", 8.0, 10.0, "center", [
            ::ui::ring("ring", progress, 44.0, "accent", #{ stroke: 4.5, center_label: `${count}` }),
            ::ui::col("txt", 4.0, 0.0, "start", [
                ::ui::text("t", title, "caption", 12.0, #{ role: "primary", bold: true }),
                ::ui::row("btns", 6.0, 0.0, "center", [
                    ::ui::button("inc_btn", "+1", "inc", "accent", #{ symbol: "plus", min_w: 44.0, min_h: 24.0 }),
                    ::ui::button("rst_btn", "", "reset", "secondary", #{ symbol: "arrow.clockwise", min_w: 24.0, min_h: 24.0 }),
                ]),
            ]),
        ]);
        return ::ui::tree(::ui::glass_bg(), 600, 0.72, root);
    }

    if ctx.size == "acc_rect" {
        let root = ::ui::row("acc", 8.0, 6.0, "center", [
            ::ui::ring("ring", progress, 28.0, "accent", #{ thickness: 3.5 }),
            ::ui::col("txt", 2.0, 0.0, "start", [
                ::ui::text("t", title, "display", 12.0, "primary"),
                ::ui::text("v", `${count} / ${goal}`, "mono", 11.0, "secondary"),
            ]),
        ]);
        return ::ui::tree(::ui::glass_bg(), 600, 0.5, root);
    }

    let actions = ::ui::row("btns", 8.0, 0.0, "center", [
        ::ui::button("inc_btn", "+1", "inc", "accent", "plus"),
        ::ui::button("rst_btn", ::host::i18n::tr("重置", "重設", "Reset"), "reset", "secondary", "arrow.clockwise"),
    ]);

    let root = ::ui::col("root", 8.0, 14.0, "start", [
        ::ui::row("head", 6.0, 0.0, "center", [
            ::ui::icon("ico", "checkmark.circle.fill", 15.0, "accent"),
            ::ui::text("title", title, "display", 13.0, "primary"),
            ::ui::spacer("sp", 4.0),
            ::ui::badge("b", `${count}`, None, "accent"),
        ]),
        ::ui::row("body", 12.0, 0.0, "center", [
            ::ui::ring("ring", progress, 52.0, "accent", #{ thickness: 5.5, label: `${count}` }),
            ::ui::col("meta", 4.0, 0.0, "start", [
                ::ui::text("num", `${count}`, "display", 26.0, "primary"),
                ::ui::text("sub", sub, "body", 11.5, "secondary"),
            ]),
        ]),
        ::ui::spacer("sp2", 2.0),
        actions,
    ]);

    ::ui::tree(::ui::gradient([24, 92, 186], [42, 168, 224], 138.0), 600, 0.72, root)
}
"#;

const TEMPLATE_COUNTDOWN: &str = r#"pub fn manifest() {
    #{
        id: "__WIDGET_ID__",
        name: "__WIDGET_NAME__",
        description: "实时追踪年度进度与每日时间流逝的液态玻璃卡片",
        author: "DIY Creator",
        category: "clock",
        icon: "clock",
        accent_rgb: [94, 92, 230],
        sizes: ["small", "medium", "acc_rect"],
        permissions: ["time"],
        allow_domains: [],
        default_refresh_secs: 60,
    }
}

pub fn render(ctx) {
    let dt = ::host::time::now();
    let day_of_year = ((dt.month - 1) * 30 + dt.day).min(365);
    let pct_num = ((day_of_year * 100) / 365).min(100);
    let progress = (day_of_year as f64) / 365.0;
    let left_days = (365 - day_of_year).max(0);
    let title = ::host::i18n::tr("__WIDGET_NAME__", "__WIDGET_NAME__", "__WIDGET_NAME__");
    let left_label = ::host::i18n::tr(
        `今年剩余 ${left_days} 天`,
        `今年剩餘 ${left_days} 天`,
        `${left_days} days left`,
    );

    if ctx.size == "acc_rect" {
        let root = ::ui::row("acc", 8.0, 6.0, "center", [
            ::ui::ring("r", progress, 28.0, "accent", #{ thickness: 3.5 }),
            ::ui::col("c", 2.0, 0.0, "start", [
                ::ui::text("t", title, "display", 12.0, "primary"),
                ::ui::text("s", `${pct_num}% · ${left_label}`, "body", 10.5, "secondary"),
            ]),
        ]);
        return ::ui::tree(::ui::glass_bg(), 300, 0.6, root);
    }

    let root = ::ui::col("root", 8.0, 14.0, "start", [
        ::ui::row("hdr", 6.0, 0.0, "center", [
            ::ui::icon("ico", "clock", 14.0, "accent"),
            ::ui::text("title", title, "display", 13.0, "primary"),
            ::ui::spacer("sp", 4.0),
            ::ui::badge("yr", `${dt.year}`, None, "secondary"),
        ]),
        ::ui::row("mid", 12.0, 0.0, "center", [
            ::ui::ring("ring", progress, 56.0, "accent", #{ thickness: 6.0, label: `${pct_num}%` }),
            ::ui::col("info", 3.0, 0.0, "start", [
                ::ui::text("pct", `${pct_num}%`, "display", 24.0, "primary"),
                ::ui::text("left", left_label, "body", 11.5, "secondary"),
            ]),
        ]),
        ::ui::spacer("sp2", 2.0),
        ::ui::text("date", `${dt.year}-${dt.month}-${dt.day}`, "mono", 11.0, "secondary"),
    ]);

    ::ui::tree(::ui::gradient([58, 48, 152], [116, 86, 232], 142.0), 300, 0.68, root)
}
"#;

const TEMPLATE_API_PULSE: &str = r#"pub fn manifest() {
    #{
        id: "__WIDGET_ID__",
        name: "__WIDGET_NAME__",
        description: "通过白名单 HTTPS 接口拉取 GitHub 仓库实时 Star 与 Fork 状态",
        author: "DIY Creator",
        category: "utilities",
        icon: "sparkles",
        accent_rgb: [48, 209, 88],
        sizes: ["small", "medium"],
        permissions: ["net.http", "deep_link"],
        allow_domains: ["api.github.com"],
        default_refresh_secs: 600,
    }
}

pub fn on_action(slot_id, _ctx) {
    if slot_id == "open_repo" {
        ::host::actions::open_uri("https://github.com/DimoADE/NanoDock");
    }
}

pub fn render(_ctx) {
    let url = "https://api.github.com/repos/DimoADE/NanoDock";
    let resp = ::host::net::get_json_cached(url, 600);
    let stars = "--";
    let forks = "--";
    let status = ::host::i18n::tr("同步中…", "同步中…", "Syncing...");

    if resp.data_json.len() > 0 {
        if let Ok(data) = json::from_string(resp.data_json) {
            if let Some(s) = data.get("stargazers_count") {
                stars = `${s}`;
            }
            if let Some(f) = data.get("forks_count") {
                forks = `${f}`;
            }
            status = ::host::i18n::tr("实时已同步", "即時已同步", "Live synced");
        }
    }

    let root = ::ui::col("root", 8.0, 14.0, "start", [
        ::ui::row("hdr", 6.0, 0.0, "center", [
            ::ui::icon("ico", "sparkles", 14.0, "accent"),
            ::ui::text("title", "__WIDGET_NAME__", "display", 13.0, "primary"),
        ]),
        ::ui::text("repo", "DimoADE/NanoDock", "mono", 11.5, "secondary"),
        ::ui::row("stats", 14.0, 0.0, "center", [
            ::ui::col("s_col", 2.0, 0.0, "start", [
                ::ui::text("s_val", stars, "display", 22.0, "primary"),
                ::ui::text("s_lbl", "Stars", "body", 10.5, "secondary"),
            ]),
            ::ui::col("f_col", 2.0, 0.0, "start", [
                ::ui::text("f_val", forks, "display", 22.0, "primary"),
                ::ui::text("f_lbl", "Forks", "body", 10.5, "secondary"),
            ]),
        ]),
        ::ui::spacer("sp", 2.0),
        ::ui::row("foot", 6.0, 0.0, "center", [
            ::ui::text("st", status, "body", 10.5, "secondary"),
            ::ui::spacer("sp2", 4.0),
            ::ui::button("open", ::host::i18n::tr("打开", "開啟", "Open"), "open_repo", "accent", "arrow.up.right"),
        ]),
    ]);

    ::ui::tree(::ui::gradient([14, 78, 66], [30, 148, 120], 140.0), 600, 0.65, root)
}
"#;

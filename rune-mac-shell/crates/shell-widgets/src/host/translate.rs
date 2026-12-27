//! Sandboxed non-blocking SWR translation host API (`::host::translate`) backed by trusted
//! public translation endpoints with automatic failover and offline glossary fallback.
//!
//! Exposing translation as a dedicated host capability preserves the `clipboard.summary` +
//! `net.http` privacy interlock for arbitrary third-party scripts while giving `quick_translate`
//! accurate, responsive online & offline translation.

use rune_script::runtime::{Object, VmError, VmResult};
use rune_script::{ContextError, Module};

use crate::host::context::{HostExecSlot, current_exec_ctx, obj_insert};
use crate::host::weather_geo::percent_encode_component;

const TRANSLATE_TTL_SECS: u64 = 1800;
const MAX_TRANSLATE_INPUT_CHARS: usize = 200;

fn translate_allow_domains() -> Vec<String> {
    vec![
        "translate.googleapis.com".to_string(),
        "api.mymemory.translated.net".to_string(),
    ]
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|ch| ('\u{4E00}'..='\u{9FFF}').contains(&ch))
}

fn resolve_direction(text: &str, dir_mode: &str) -> &'static str {
    match dir_mode.trim() {
        "zh2en" => "zh2en",
        "en2zh" => "en2zh",
        _ => {
            if has_cjk(text) {
                "zh2en"
            } else {
                "en2zh"
            }
        }
    }
}

fn clamp_chars(raw: &str, max_chars: usize) -> String {
    raw.trim().chars().take(max_chars).collect()
}

fn build_google_api_url(text: &str, resolved_dir: &str) -> String {
    let (sl, tl) = if resolved_dir == "zh2en" {
        ("zh-CN", "en")
    } else {
        ("en", "zh-CN")
    };
    let q = percent_encode_component(text);
    format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl={sl}&tl={tl}&dt=t&q={q}"
    )
}

fn build_mymemory_api_url(text: &str, resolved_dir: &str) -> String {
    let pair = if resolved_dir == "zh2en" {
        "zh-CN%7Cen"
    } else {
        "en%7Czh-CN"
    };
    let q = percent_encode_component(text);
    format!("https://api.mymemory.translated.net/get?q={q}&langpair={pair}")
}

/// Parses Google Translate `gtx` JSON array `[[["译文","原文",...], ...], ...]`.
pub(crate) fn parse_google_translate_json(body: &str) -> Option<String> {
    let root: serde_json::Value = serde_json::from_str(body).ok()?;
    let sentences = root.as_array()?.first()?.as_array()?;
    let mut out = String::new();
    for seg in sentences {
        if let Some(part) = seg.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()) {
            out.push_str(part);
        }
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Parses MyMemory JSON `{"responseData":{"translatedText":"..."}}`.
pub(crate) fn parse_mymemory_json(body: &str) -> Option<String> {
    let root: serde_json::Value = serde_json::from_str(body).ok()?;
    let status = root.get("responseStatus").and_then(|v| v.as_i64()).unwrap_or(200);
    if status != 200 {
        return None;
    }
    let txt = root
        .get("responseData")?
        .get("translatedText")?
        .as_str()?
        .trim();
    if txt.is_empty() || txt.starts_with("MYMEMORY WARNING") {
        return None;
    }
    Some(txt.to_string())
}

const OFFLINE_GLOSSARY: &[(&str, &str)] = &[
    ("hello", "你好"),
    ("world", "世界"),
    ("hello world", "你好，世界"),
    ("thank you", "谢谢"),
    ("thanks", "谢谢"),
    ("good morning", "早上好"),
    ("good afternoon", "下午好"),
    ("good evening", "晚上好"),
    ("good night", "晚安"),
    ("please", "请"),
    ("sorry", "抱歉"),
    ("welcome", "欢迎"),
    ("meeting", "会议"),
    ("schedule", "日程"),
    ("deadline", "截止日期"),
    ("summary", "摘要"),
    ("translate", "翻译"),
    ("translation", "译文"),
    ("clipboard", "剪贴板"),
    ("widget", "小组件"),
    ("widgets", "桌面小组件"),
    ("design", "设计"),
    ("developer", "开发者"),
    ("development", "开发"),
    ("apple", "苹果"),
    ("windows", "视窗系统"),
    ("human", "人机"),
    ("interface", "界面"),
    ("guidelines", "规范指南"),
    ("settings", "设置"),
    ("preferences", "偏好设置"),
    ("network", "网络"),
    ("update", "更新"),
    ("release", "发布版本"),
    ("performance", "性能"),
    ("memory", "内存"),
    ("storage", "存储"),
    ("battery", "电池"),
    ("weather", "天气"),
    ("calendar", "日历"),
    ("focus", "专注"),
    ("notes", "备忘录"),
    ("reminders", "待办提醒"),
    ("search", "搜索"),
    ("error", "错误"),
    ("warning", "警告"),
    ("success", "成功"),
    ("confirm", "确认"),
    ("cancel", "取消"),
    ("delete", "删除"),
    ("remove", "移除"),
    ("edit", "编辑"),
    ("save", "保存"),
    ("close", "关闭"),
    ("open", "打开"),
    ("refresh", "刷新"),
    ("download", "下载"),
    ("upload", "上传"),
    ("copy", "复制"),
    ("paste", "粘贴"),
    ("window", "窗口"),
    ("desktop", "桌面"),
    ("system", "系统"),
    ("security", "安全"),
    ("privacy", "隐私"),
    ("sandbox", "沙盒"),
    ("plugin", "插件"),
    ("project", "项目"),
    ("review", "评审"),
    ("commit", "提交"),
    ("branch", "分支"),
    ("merge", "合并"),
    ("feature", "功能"),
    ("bug", "缺陷"),
    ("fix", "修复"),
    ("build", "构建"),
    ("test", "测试"),
    ("market", "市场"),
    ("stock", "股票"),
    ("price", "价格"),
    ("today", "今天"),
    ("tomorrow", "明天"),
    ("yesterday", "昨天"),
    ("holiday", "节假日"),
    ("countdown", "倒数日"),
    ("clock", "时钟"),
    ("photo", "照片"),
    ("folder", "文件夹"),
    ("shortcut", "快捷方式"),
    ("notification", "通知"),
    ("liquid glass", "液态玻璃"),
];

pub(crate) fn lookup_offline_glossary(clean: &str, resolved_dir: &str) -> Option<String> {
    let to_zh = resolved_dir == "en2zh";
    let lower = clean.to_ascii_lowercase();
    for &(en, zh) in OFFLINE_GLOSSARY {
        if to_zh && en == lower {
            return Some(zh.to_string());
        }
        if !to_zh && zh == clean {
            return Some(en.to_string());
        }
    }
    let mut hits: Vec<&str> = Vec::new();
    if to_zh {
        for tok in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
            if tok.is_empty() || matches!(tok, "http" | "https" | "www" | "com" | "org") {
                continue;
            }
            if let Some(&(_, zh)) = OFFLINE_GLOSSARY.iter().find(|&&(en, _)| en == tok)
                && !hits.contains(&zh)
            {
                hits.push(zh);
                if hits.len() >= 5 {
                    break;
                }
            }
        }
    } else {
        for &(en, zh) in OFFLINE_GLOSSARY {
            if clean.contains(zh) && !hits.contains(&en) {
                hits.push(en);
                if hits.len() >= 5 {
                    break;
                }
            }
        }
    }
    (!hits.is_empty()).then(|| hits.join(" · "))
}

/// Builds a properly percent-encoded HTTPS web translation deep link.
pub fn build_web_translate_url(raw: &str, resolved_dir: &str, engine: &str) -> String {
    let clean = clamp_chars(raw, MAX_TRANSLATE_INPUT_CHARS);
    let q = percent_encode_component(&clean);
    match engine.trim() {
        "bing" => {
            let (from_l, to_l) = if resolved_dir == "zh2en" {
                ("zh-Hans", "en")
            } else {
                ("en", "zh-Hans")
            };
            format!("https://www.bing.com/translator?from={from_l}&to={to_l}&text={q}")
        }
        "baidu" => {
            let (from_l, to_l) = if resolved_dir == "zh2en" {
                ("zh", "en")
            } else {
                ("en", "zh")
            };
            format!("https://fanyi.baidu.com/#{from_l}/{to_l}/{q}")
        }
        "youdao" => format!("https://fanyi.youdao.com/#/TextTranslate?text={q}"),
        _ => {
            let (sl, tl) = if resolved_dir == "zh2en" {
                ("zh-CN", "en")
            } else {
                ("en", "zh-CN")
            };
            format!("https://translate.google.com/?sl={sl}&tl={tl}&op=translate&text={q}")
        }
    }
}

fn resolve_translation(
    host: &crate::host::context::HostExecContext,
    raw_text: &str,
    dir_mode: &str,
    engine: &str,
) -> Object {
    let clean = clamp_chars(raw_text, MAX_TRANSLATE_INPUT_CHARS);
    let resolved_dir = resolve_direction(&clean, dir_mode);
    let mut obj = Object::new();
    obj_insert(&mut obj, "resolved_dir", resolved_dir);

    if clean.is_empty() {
        obj_insert(&mut obj, "status", "empty");
        obj_insert(&mut obj, "result", "");
        obj_insert(&mut obj, "provider", "none");
        return obj;
    }

    let allow = translate_allow_domains();
    let prefer_mymemory = matches!(engine.trim(), "mymemory" | "baidu" | "bing");

    let primary_is_mm = prefer_mymemory;
    let try_provider = |use_mm: bool| -> (String, Option<String>) {
        let url = if use_mm {
            build_mymemory_api_url(&clean, resolved_dir)
        } else {
            build_google_api_url(&clean, resolved_dir)
        };
        let (st, body, _) = host.net_service.get_json_for_instance(
            host.instance_id,
            &url,
            TRANSLATE_TTL_SECS,
            &allow,
        );
        let parsed = body.as_deref().and_then(|b| {
            if use_mm {
                parse_mymemory_json(b)
            } else {
                parse_google_translate_json(b)
            }
        });
        (st, parsed)
    };

    if host.net_service.is_live() {
        let (st1, res1) = try_provider(primary_is_mm);
        if let Some(translated) = res1 {
            obj_insert(&mut obj, "status", st1.as_str());
            obj_insert(&mut obj, "result", translated.as_str());
            obj_insert(
                &mut obj,
                "provider",
                if primary_is_mm { "mymemory" } else { "google" },
            );
            return obj;
        }
        if st1 == "loading" {
            if let Some(gloss) = lookup_offline_glossary(&clean, resolved_dir) {
                obj_insert(&mut obj, "status", "loading");
                obj_insert(&mut obj, "result", gloss.as_str());
                obj_insert(&mut obj, "provider", "glossary");
            } else {
                obj_insert(&mut obj, "status", "loading");
                obj_insert(&mut obj, "result", "");
                obj_insert(&mut obj, "provider", "none");
            }
            return obj;
        }
        // Primary failed -> failover to secondary online engine automatically.
        let (st2, res2) = try_provider(!primary_is_mm);
        if let Some(translated) = res2 {
            obj_insert(&mut obj, "status", st2.as_str());
            obj_insert(&mut obj, "result", translated.as_str());
            obj_insert(
                &mut obj,
                "provider",
                if !primary_is_mm { "mymemory" } else { "google" },
            );
            return obj;
        }
        if st2 == "loading" {
            if let Some(gloss) = lookup_offline_glossary(&clean, resolved_dir) {
                obj_insert(&mut obj, "status", "loading");
                obj_insert(&mut obj, "result", gloss.as_str());
                obj_insert(&mut obj, "provider", "glossary");
            } else {
                obj_insert(&mut obj, "status", "loading");
                obj_insert(&mut obj, "result", "");
                obj_insert(&mut obj, "provider", "none");
            }
            return obj;
        }
    }

    if let Some(gloss) = lookup_offline_glossary(&clean, resolved_dir) {
        obj_insert(&mut obj, "status", "offline");
        obj_insert(&mut obj, "result", gloss.as_str());
        obj_insert(&mut obj, "provider", "glossary");
    } else {
        obj_insert(&mut obj, "status", "offline");
        obj_insert(&mut obj, "result", "");
        obj_insert(&mut obj, "provider", "none");
    }
    obj
}

/// Installs `::host::translate` (`translate(text, dir_mode, engine)`, `web_url(text, dir, engine)`).
pub fn install_translate_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["translate"])?;

    let s_tr = exec_slot.clone();
    m.function(
        "translate",
        move |text: &str, dir_mode: &str, engine: &str| -> VmResult<Object> {
            let Some(host) = current_exec_ctx(&s_tr) else {
                return VmResult::Ok(Object::new());
            };
            if let Err(err) = host.require_permission("clipboard.summary") {
                return VmResult::Err(VmError::panic(err));
            }
            VmResult::Ok(resolve_translation(&host, text, dir_mode, engine))
        },
    )
    .build()?;

    m.function(
        "web_url",
        move |text: &str, resolved_dir: &str, engine: &str| -> VmResult<String> {
            let Some(host) = current_exec_ctx(&exec_slot) else {
                return VmResult::Ok(String::new());
            };
            if let Err(err) = host.require_permission("deep_link") {
                return VmResult::Err(VmError::panic(err));
            }
            VmResult::Ok(build_web_translate_url(text, resolved_dir, engine))
        },
    )
    .build()?;

    ctx.install(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_and_mymemory_payloads_and_encodes_urls() {
        let g = r#"[[["你好，世界","Hello, world",null,null,10]],null,"en"]"#;
        assert_eq!(parse_google_translate_json(g).as_deref(), Some("你好，世界"));

        let mm = r#"{"responseData":{"translatedText":"Good morning"},"responseStatus":200}"#;
        assert_eq!(parse_mymemory_json(mm).as_deref(), Some("Good morning"));

        let url = build_web_translate_url("你好 世界", "zh2en", "google");
        assert!(url.starts_with("https://translate.google.com/?sl=zh-CN&tl=en"));
        assert!(url.contains("%E4%BD%A0%E5%A5%BD%20%E4%B8%96%E7%95%8C"));
        assert!(!url.contains(".."));
    }

    #[test]
    fn offline_glossary_handles_exact_and_token_matches() {
        assert_eq!(
            lookup_offline_glossary("liquid glass", "en2zh").as_deref(),
            Some("液态玻璃")
        );
        assert_eq!(
            lookup_offline_glossary("剪贴板", "zh2en").as_deref(),
            Some("clipboard")
        );
    }
}

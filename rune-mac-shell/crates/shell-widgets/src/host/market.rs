//! Sandboxed non-blocking SWR real-time market quotes host API (`::host::market`).
//!
//! Supports US Tech, China A-Shares, HK Tech, Gold & FX, Major Crypto, Index ETFs, and arbitrary
//! user-defined custom stock symbols (e.g. `AAPL`, `600519`, `000001.SZ`, `0700.HK`, `BTC-USD`),
//! powered by non-blocking EastMoney Push2 + CoinGecko SWR fetches with clean offline fallbacks.

use std::collections::HashMap;

use rune_script::runtime::{Object, Vec as RuneVec, VmError, VmResult};
use rune_script::{ContextError, Module};

use crate::host::context::{HostExecSlot, current_exec_ctx, obj_insert, vec_push};
use crate::host::i18n::{WidgetLocale, pick3};

const MARKET_TTL_SECS: u64 = 60;
const MAX_CUSTOM_SYMBOLS: usize = 8;

fn market_allow_domains() -> Vec<String> {
    vec![
        "push2.eastmoney.com".to_string(),
        "api.coingecko.com".to_string(),
    ]
}

#[derive(Clone, Debug)]
struct PresetSymbol {
    display_sym: &'static str,
    em_secids: &'static [&'static str],
    cn_name: &'static str,
    tw_name: &'static str,
    en_name: &'static str,
    currency: &'static str,
    decimals: usize,
    fallback_price: f64,
    fallback_pct: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedQuote {
    pub sym: String,
    pub sub: String,
    pub price_text: String,
    pub chg_text: String,
    pub pct: f64,
    pub up: bool,
    pub series: Vec<f64>,
}

const PRESET_TECH: &[PresetSymbol] = &[
    PresetSymbol { display_sym: "AAPL", em_secids: &["105.AAPL"], cn_name: "苹果", tw_name: "蘋果", en_name: "Apple", currency: "$", decimals: 2, fallback_price: 228.40, fallback_pct: 1.4 },
    PresetSymbol { display_sym: "NVDA", em_secids: &["105.NVDA"], cn_name: "英伟达", tw_name: "輝達", en_name: "NVIDIA", currency: "$", decimals: 2, fallback_price: 138.60, fallback_pct: 2.8 },
    PresetSymbol { display_sym: "MSFT", em_secids: &["105.MSFT"], cn_name: "微软", tw_name: "微軟", en_name: "Microsoft", currency: "$", decimals: 2, fallback_price: 432.10, fallback_pct: 0.9 },
    PresetSymbol { display_sym: "TSLA", em_secids: &["105.TSLA"], cn_name: "特斯拉", tw_name: "特斯拉", en_name: "Tesla", currency: "$", decimals: 2, fallback_price: 318.50, fallback_pct: -0.8 },
    PresetSymbol { display_sym: "AMZN", em_secids: &["105.AMZN"], cn_name: "亚马逊", tw_name: "亞馬遜", en_name: "Amazon", currency: "$", decimals: 2, fallback_price: 215.30, fallback_pct: 1.2 },
];

const PRESET_CN_A: &[PresetSymbol] = &[
    PresetSymbol { display_sym: "000001.SS", em_secids: &["1.000001"], cn_name: "上证指数", tw_name: "上證指數", en_name: "SSE Comp", currency: "", decimals: 2, fallback_price: 3368.20, fallback_pct: 0.7 },
    PresetSymbol { display_sym: "399001.SZ", em_secids: &["0.399001"], cn_name: "深证成指", tw_name: "深證成指", en_name: "SZSE Comp", currency: "", decimals: 2, fallback_price: 10685.40, fallback_pct: 1.1 },
    PresetSymbol { display_sym: "600519", em_secids: &["1.600519"], cn_name: "贵州茅台", tw_name: "貴州茅台", en_name: "Moutai", currency: "¥", decimals: 2, fallback_price: 1548.00, fallback_pct: 0.5 },
    PresetSymbol { display_sym: "300750", em_secids: &["0.300750"], cn_name: "宁德时代", tw_name: "寧德時代", en_name: "CATL", currency: "¥", decimals: 2, fallback_price: 262.40, fallback_pct: 1.9 },
    PresetSymbol { display_sym: "601318", em_secids: &["1.601318"], cn_name: "中国平安", tw_name: "中國平安", en_name: "Ping An", currency: "¥", decimals: 2, fallback_price: 54.80, fallback_pct: -0.4 },
];

const PRESET_HK_TECH: &[PresetSymbol] = &[
    PresetSymbol { display_sym: "0700.HK", em_secids: &["116.00700"], cn_name: "腾讯控股", tw_name: "騰訊控股", en_name: "Tencent", currency: "HK$", decimals: 2, fallback_price: 418.60, fallback_pct: 1.6 },
    PresetSymbol { display_sym: "9988.HK", em_secids: &["116.09988"], cn_name: "阿里巴巴", tw_name: "阿里巴巴", en_name: "Alibaba", currency: "HK$", decimals: 2, fallback_price: 96.20, fallback_pct: 2.1 },
    PresetSymbol { display_sym: "3690.HK", em_secids: &["116.03690"], cn_name: "美团", tw_name: "美團", en_name: "Meituan", currency: "HK$", decimals: 2, fallback_price: 168.40, fallback_pct: 1.3 },
    PresetSymbol { display_sym: "1810.HK", em_secids: &["116.01810"], cn_name: "小米集团", tw_name: "小米集團", en_name: "Xiaomi", currency: "HK$", decimals: 2, fallback_price: 31.85, fallback_pct: 3.2 },
    PresetSymbol { display_sym: "9888.HK", em_secids: &["116.09888"], cn_name: "百度集团", tw_name: "百度集團", en_name: "Baidu", currency: "HK$", decimals: 2, fallback_price: 88.50, fallback_pct: -0.6 },
];

const PRESET_FX_GOLD: &[PresetSymbol] = &[
    PresetSymbol { display_sym: "XAU/USD", em_secids: &["101.GC00Y"], cn_name: "现货黄金", tw_name: "現貨黃金", en_name: "Spot Gold", currency: "$", decimals: 1, fallback_price: 2684.5, fallback_pct: 0.8 },
    PresetSymbol { display_sym: "Au99.99", em_secids: &["118.AU9999"], cn_name: "沪金克价", tw_name: "滬金克價", en_name: "Gold CNY/g", currency: "¥", decimals: 2, fallback_price: 626.40, fallback_pct: 0.6 },
    PresetSymbol { display_sym: "USD/CNY", em_secids: &["133.USDCNH"], cn_name: "美元汇率", tw_name: "美元匯率", en_name: "USD/CNY", currency: "", decimals: 4, fallback_price: 7.2480, fallback_pct: -0.2 },
    PresetSymbol { display_sym: "EUR/USD", em_secids: &["119.EURUSD"], cn_name: "欧元美元", tw_name: "歐元美元", en_name: "EUR/USD", currency: "", decimals: 4, fallback_price: 1.0560, fallback_pct: 0.2 },
    PresetSymbol { display_sym: "USD/JPY", em_secids: &["119.USDJPY"], cn_name: "美元日元", tw_name: "美元日圓", en_name: "USD/JPY", currency: "", decimals: 2, fallback_price: 152.40, fallback_pct: -0.3 },
];

const PRESET_ETF: &[PresetSymbol] = &[
    PresetSymbol { display_sym: "QQQ", em_secids: &["105.QQQ"], cn_name: "纳指 100", tw_name: "那指 100", en_name: "Nasdaq 100", currency: "$", decimals: 2, fallback_price: 518.60, fallback_pct: 1.3 },
    PresetSymbol { display_sym: "SPY", em_secids: &["107.SPY", "106.SPY"], cn_name: "标普 500", tw_name: "標普 500", en_name: "S&P 500", currency: "$", decimals: 2, fallback_price: 602.40, fallback_pct: 0.9 },
    PresetSymbol { display_sym: "DIA", em_secids: &["107.DIA", "106.DIA"], cn_name: "道琼斯", tw_name: "道瓊", en_name: "Dow Jones", currency: "$", decimals: 2, fallback_price: 441.20, fallback_pct: 0.4 },
    PresetSymbol { display_sym: "IWM", em_secids: &["107.IWM", "106.IWM"], cn_name: "罗素 2000", tw_name: "羅素 2000", en_name: "Russell 2000", currency: "$", decimals: 2, fallback_price: 238.90, fallback_pct: -0.5 },
    PresetSymbol { display_sym: "510300", em_secids: &["1.510300"], cn_name: "沪深300ETF", tw_name: "滬深300ETF", en_name: "CSI 300 ETF", currency: "¥", decimals: 3, fallback_price: 4.120, fallback_pct: 0.8 },
];

struct CryptoSpec {
    sym: &'static str,
    cg_id: &'static str,
    cn_name: &'static str,
    tw_name: &'static str,
    en_name: &'static str,
    decimals: usize,
    fallback_price: f64,
    fallback_pct: f64,
}

const PRESET_CRYPTO: &[CryptoSpec] = &[
    CryptoSpec { sym: "BTC", cg_id: "bitcoin", cn_name: "比特币", tw_name: "比特幣", en_name: "Bitcoin", decimals: 0, fallback_price: 96420.0, fallback_pct: 2.4 },
    CryptoSpec { sym: "ETH", cg_id: "ethereum", cn_name: "以太坊", tw_name: "以太坊", en_name: "Ethereum", decimals: 1, fallback_price: 3580.5, fallback_pct: 1.9 },
    CryptoSpec { sym: "SOL", cg_id: "solana", cn_name: "Solana", tw_name: "Solana", en_name: "Solana", decimals: 2, fallback_price: 224.50, fallback_pct: 4.2 },
    CryptoSpec { sym: "BNB", cg_id: "binancecoin", cn_name: "币安币", tw_name: "幣安幣", en_name: "BNB", decimals: 1, fallback_price: 658.2, fallback_pct: 0.8 },
    CryptoSpec { sym: "XRP", cg_id: "ripple", cn_name: "瑞波币", tw_name: "瑞波幣", en_name: "Ripple", decimals: 3, fallback_price: 2.380, fallback_pct: -1.1 },
];

#[derive(Clone, Debug)]
pub(crate) struct EastMoneyEntry {
    name: String,
    price: f64,
    pct: f64,
    prev_close: f64,
}

pub(crate) fn parse_eastmoney_ulist(body: &str) -> HashMap<String, EastMoneyEntry> {
    let mut map = HashMap::new();
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return map;
    };
    let Some(diff) = root.get("data").and_then(|d| d.get("diff")).and_then(|v| v.as_array()) else {
        return map;
    };
    for item in diff {
        let Some(code) = item.get("f12").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(market) = item.get("f13").and_then(|v| v.as_i64()) else {
            continue;
        };
        let Some(price) = item.get("f2").and_then(|v| v.as_f64()) else {
            continue;
        };
        if !price.is_finite() || price <= 0.0 {
            continue;
        }
        let pct = item.get("f3").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let prev_close = item
            .get("f18")
            .and_then(|v| v.as_f64())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| {
                let denom = 1.0 + pct / 100.0;
                if denom.abs() > 0.01 { price / denom } else { price }
            });
        let name = item
            .get("f14")
            .and_then(|v| v.as_str())
            .unwrap_or(code)
            .trim()
            .to_string();
        let secid = format!("{market}.{code}");
        map.insert(
            secid,
            EastMoneyEntry {
                name,
                price,
                pct,
                prev_close,
            },
        );
    }
    map
}

pub(crate) fn parse_coingecko_simple(body: &str) -> HashMap<String, (f64, f64)> {
    let mut map = HashMap::new();
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body) else {
        return map;
    };
    let Some(obj) = root.as_object() else {
        return map;
    };
    for (id, val) in obj {
        if let Some(usd) = val.get("usd").and_then(|v| v.as_f64())
            && usd.is_finite()
            && usd > 0.0
        {
            let chg = val.get("usd_24h_change").and_then(|v| v.as_f64()).unwrap_or(0.0);
            map.insert(id.clone(), (usd, chg));
        }
    }
    map
}

fn format_price(currency: &str, price: f64, decimals: usize) -> String {
    if decimals == 0 {
        format!("{currency}{}", format_with_commas(price.round() as i64))
    } else if price >= 1000.0 && decimals <= 2 {
        let int_part = price.trunc() as i64;
        let frac = ((price.fract().abs()) * 10_f64.powi(decimals as i32)).round() as i64;
        format!(
            "{currency}{}.{:0width$}",
            format_with_commas(int_part),
            frac,
            width = decimals
        )
    } else {
        format!("{currency}{price:.decimals$}")
    }
}

fn format_with_commas(val: i64) -> String {
    let neg = val < 0;
    let s = val.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if neg {
        out.push('-');
    }
    out.chars().rev().collect()
}

fn format_pct(pct: f64) -> String {
    let r = (pct * 100.0).round() / 100.0;
    if r >= 0.0 {
        format!("+{r:.2}%")
    } else {
        format!("{r:.2}%")
    }
}

fn synth_intraday_series(prev_close: f64, live_price: f64, seed: u64) -> Vec<f64> {
    let base = if prev_close > 0.0 && prev_close.is_finite() {
        prev_close
    } else {
        live_price * 0.995
    };
    let delta = live_price - base;
    let wobble = (delta.abs()).max(base * 0.0025);
    let phase = ((seed % 7) as f64) * 0.45;
    let weights = [0.0, 0.16, 0.28, 0.48, 0.62, 0.78, 0.91, 1.0];
    weights
        .iter()
        .enumerate()
        .map(|(i, &w)| {
            if i == 0 {
                base
            } else if i == 7 {
                live_price
            } else {
                let wave = ((i as f64) * 1.3 + phase).sin() * wobble * 0.22;
                (base + delta * w + wave).max(0.0001)
            }
        })
        .collect()
}

fn symbol_seed(s: &str) -> u64 {
    s.bytes().fold(17u64, |acc, b| acc.wrapping_mul(31).wrapping_add(u64::from(b)))
}

#[derive(Clone, Debug)]
struct CustomTarget {
    display: String,
    em_secids: Vec<String>,
    cg_id: Option<&'static str>,
    currency: &'static str,
    decimals: usize,
}

fn normalize_custom_symbol(raw: &str) -> Option<CustomTarget> {
    let cleaned = raw.trim().to_ascii_uppercase();
    if cleaned.is_empty() || cleaned.len() > 20 {
        return None;
    }
    // Crypto shorthands
    let crypto_match = match cleaned.as_str() {
        "BTC" | "BTC-USD" | "BTCUSDT" => Some(("BTC", "bitcoin", 0usize)),
        "ETH" | "ETH-USD" | "ETHUSDT" => Some(("ETH", "ethereum", 1)),
        "SOL" | "SOL-USD" | "SOLUSDT" => Some(("SOL", "solana", 2)),
        "BNB" | "BNB-USD" | "BNBUSDT" => Some(("BNB", "binancecoin", 1)),
        "XRP" | "XRP-USD" | "XRPUSDT" => Some(("XRP", "ripple", 3)),
        "DOGE" | "DOGE-USD" | "DOGEUSDT" => Some(("DOGE", "dogecoin", 4)),
        "ADA" | "ADA-USD" | "ADAUSDT" => Some(("ADA", "cardano", 3)),
        _ => None,
    };
    if let Some((disp, cg, dec)) = crypto_match {
        return Some(CustomTarget {
            display: disp.to_string(),
            em_secids: Vec::new(),
            cg_id: Some(cg),
            currency: "$",
            decimals: dec,
        });
    }
    // Explicit .SS / .SH / .SZ / .HK suffixes
    if let Some(code) = cleaned.strip_suffix(".SS").or_else(|| cleaned.strip_suffix(".SH")) {
        return Some(CustomTarget {
            display: cleaned.clone(),
            em_secids: vec![format!("1.{code}")],
            cg_id: None,
            currency: if code.starts_with("000") { "" } else { "¥" },
            decimals: 2,
        });
    }
    if let Some(code) = cleaned.strip_suffix(".SZ") {
        return Some(CustomTarget {
            display: cleaned.clone(),
            em_secids: vec![format!("0.{code}")],
            cg_id: None,
            currency: if code.starts_with("399") { "" } else { "¥" },
            decimals: 2,
        });
    }
    if let Some(code) = cleaned.strip_suffix(".HK") {
        let digits: String = code.chars().filter(char::is_ascii_digit).collect();
        if !digits.is_empty() && digits.len() <= 5 {
            let padded = format!("{digits:0>5}");
            return Some(CustomTarget {
                display: format!("{}.HK", digits.trim_start_matches('0').max("0")),
                em_secids: vec![format!("116.{padded}")],
                cg_id: None,
                currency: "HK$",
                decimals: 2,
            });
        }
    }
    // Bare 6-digit A-share code (6xxxxx / 5xxxxx -> SH, 0xxxxx / 3xxxxx / 1xxxxx -> SZ)
    if cleaned.len() == 6 && cleaned.chars().all(|c| c.is_ascii_digit()) {
        let mkt = if cleaned.starts_with('6') || cleaned.starts_with('5') {
            "1"
        } else {
            "0"
        };
        return Some(CustomTarget {
            display: cleaned.clone(),
            em_secids: vec![format!("{mkt}.{cleaned}")],
            cg_id: None,
            currency: "¥",
            decimals: 2,
        });
    }
    // Bare 4-5 digit HK code (e.g. 00700 or 0700)
    if (4..=5).contains(&cleaned.len()) && cleaned.chars().all(|c| c.is_ascii_digit()) {
        let padded = format!("{cleaned:0>5}");
        return Some(CustomTarget {
            display: format!("{cleaned}.HK"),
            em_secids: vec![format!("116.{padded}")],
            cg_id: None,
            currency: "HK$",
            decimals: 2,
        });
    }
    // US / ETF ticker (query NASDAQ 105, NYSE 106, Arca 107 in one batch)
    if cleaned.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return Some(CustomTarget {
            display: cleaned.clone(),
            em_secids: vec![
                format!("105.{cleaned}"),
                format!("106.{cleaned}"),
                format!("107.{cleaned}"),
            ],
            cg_id: None,
            currency: "$",
            decimals: 2,
        });
    }
    None
}

fn eastmoney_batch_url(secids: &[String]) -> String {
    format!(
        "https://push2.eastmoney.com/api/qt/ulist.np/get?fltt=2&invt=2&fields=f2,f3,f4,f12,f13,f14,f18&secids={}",
        secids.join(",")
    )
}

fn coingecko_batch_url(ids: &[&str]) -> String {
    format!(
        "https://api.coingecko.com/api/v3/simple/price?ids={}&vs_currencies=usd&include_24hr_change=true",
        ids.join(",")
    )
}

fn parse_custom_symbol_list(raw: &str) -> Vec<CustomTarget> {
    let mut out = Vec::new();
    for part in raw.split([',', '\n', ';', ' ', '，']) {
        if let Some(t) = normalize_custom_symbol(part)
            && !out.iter().any(|x: &CustomTarget| x.display == t.display)
        {
            out.push(t);
            if out.len() >= MAX_CUSTOM_SYMBOLS {
                break;
            }
        }
    }
    out
}

fn sector_label(sector: &str, loc: WidgetLocale) -> &'static str {
    match sector {
        "cn_a" => pick3(loc, "A股核心", "A股核心", "China A-Shares"),
        "hk_tech" => pick3(loc, "港股科技", "港股科技", "HK Tech"),
        "fx_gold" => pick3(loc, "金价与汇率", "金價與匯率", "Gold & FX"),
        "crypto" => pick3(loc, "主流加密", "主流加密", "Crypto"),
        "etf" => pick3(loc, "核心指数", "核心指數", "Index ETFs"),
        "custom" => pick3(loc, "自选行情", "自選行情", "Watchlist"),
        _ => pick3(loc, "美股科技", "美股科技", "US Tech"),
    }
}

fn resolve_preset_em_quotes(
    host: &crate::host::context::HostExecContext,
    presets: &[PresetSymbol],
    loc: WidgetLocale,
) -> (String, bool, Vec<ResolvedQuote>) {
    let allow = market_allow_domains();
    let secids: Vec<String> = presets
        .iter()
        .flat_map(|p| p.em_secids.iter().map(|s| (*s).to_string()))
        .collect();
    let url = eastmoney_batch_url(&secids);
    let (status, body, _) = if host.net_service.is_live() {
        host.net_service
            .get_json_for_instance(host.instance_id, &url, MARKET_TTL_SECS, &allow)
    } else {
        ("offline".to_string(), None, None)
    };
    let parsed = body
        .as_deref()
        .map(parse_eastmoney_ulist)
        .unwrap_or_default();
    let is_live = !parsed.is_empty();
    let items = presets
        .iter()
        .map(|p| {
            let entry = p.em_secids.iter().find_map(|id| parsed.get(*id));
            let sub = pick3(loc, p.cn_name, p.tw_name, p.en_name).to_string();
            let (price, pct, prev_close) = if let Some(e) = entry {
                (e.price, e.pct, e.prev_close)
            } else {
                let pc = p.fallback_price / (1.0 + p.fallback_pct / 100.0);
                (p.fallback_price, p.fallback_pct, pc)
            };
            ResolvedQuote {
                sym: p.display_sym.to_string(),
                sub,
                price_text: format_price(p.currency, price, p.decimals),
                chg_text: format_pct(pct),
                pct,
                up: pct >= 0.0,
                series: synth_intraday_series(prev_close, price, symbol_seed(p.display_sym)),
            }
        })
        .collect();
    (status, is_live, items)
}

fn resolve_crypto_quotes(
    host: &crate::host::context::HostExecContext,
    loc: WidgetLocale,
) -> (String, bool, Vec<ResolvedQuote>) {
    let allow = market_allow_domains();
    let ids: Vec<&str> = PRESET_CRYPTO.iter().map(|c| c.cg_id).collect();
    let url = coingecko_batch_url(&ids);
    let (status, body, _) = if host.net_service.is_live() {
        host.net_service
            .get_json_for_instance(host.instance_id, &url, MARKET_TTL_SECS, &allow)
    } else {
        ("offline".to_string(), None, None)
    };
    let parsed = body
        .as_deref()
        .map(parse_coingecko_simple)
        .unwrap_or_default();
    let is_live = !parsed.is_empty();
    let items = PRESET_CRYPTO
        .iter()
        .map(|c| {
            let (price, pct) = parsed
                .get(c.cg_id)
                .copied()
                .unwrap_or((c.fallback_price, c.fallback_pct));
            let prev = price / (1.0 + pct / 100.0).max(0.01);
            ResolvedQuote {
                sym: c.sym.to_string(),
                sub: pick3(loc, c.cn_name, c.tw_name, c.en_name).to_string(),
                price_text: format_price("$", price, c.decimals),
                chg_text: format_pct(pct),
                pct,
                up: pct >= 0.0,
                series: synth_intraday_series(prev, price, symbol_seed(c.sym)),
            }
        })
        .collect();
    (status, is_live, items)
}

fn resolve_custom_quotes(
    host: &crate::host::context::HostExecContext,
    custom_raw: &str,
    loc: WidgetLocale,
) -> (String, bool, Vec<ResolvedQuote>) {
    let targets = parse_custom_symbol_list(custom_raw);
    if targets.is_empty() {
        return resolve_preset_em_quotes(host, PRESET_TECH, loc);
    }
    let allow = market_allow_domains();
    let em_secids: Vec<String> = targets
        .iter()
        .flat_map(|t| t.em_secids.iter().cloned())
        .collect();
    let cg_ids: Vec<&str> = targets.iter().filter_map(|t| t.cg_id).collect();

    let mut status = "offline".to_string();
    let em_map = if !em_secids.is_empty() && host.net_service.is_live() {
        let url = eastmoney_batch_url(&em_secids);
        let (st, body, _) = host
            .net_service
            .get_json_for_instance(host.instance_id, &url, MARKET_TTL_SECS, &allow);
        status = st;
        body.as_deref()
            .map(parse_eastmoney_ulist)
            .unwrap_or_default()
    } else {
        HashMap::new()
    };
    let cg_map = if !cg_ids.is_empty() && host.net_service.is_live() {
        let url = coingecko_batch_url(&cg_ids);
        let (st, body, _) = host
            .net_service
            .get_json_for_instance(host.instance_id, &url, MARKET_TTL_SECS, &allow);
        if status == "offline" {
            status = st;
        }
        body.as_deref()
            .map(parse_coingecko_simple)
            .unwrap_or_default()
    } else {
        HashMap::new()
    };

    let is_live = !em_map.is_empty() || !cg_map.is_empty();
    let mut items = Vec::with_capacity(targets.len());
    for t in &targets {
        if let Some(cg) = t.cg_id {
            if let Some(&(price, pct)) = cg_map.get(cg) {
                let prev = price / (1.0 + pct / 100.0).max(0.01);
                items.push(ResolvedQuote {
                    sym: t.display.clone(),
                    sub: pick3(loc, "加密货币", "加密貨幣", "Crypto").to_string(),
                    price_text: format_price(t.currency, price, t.decimals),
                    chg_text: format_pct(pct),
                    pct,
                    up: pct >= 0.0,
                    series: synth_intraday_series(prev, price, symbol_seed(&t.display)),
                });
            } else {
                items.push(ResolvedQuote {
                    sym: t.display.clone(),
                    sub: pick3(loc, "加载中…", "載入中…", "Loading…").to_string(),
                    price_text: "--".to_string(),
                    chg_text: "0.00%".to_string(),
                    pct: 0.0,
                    up: true,
                    series: vec![100.0; 8],
                });
            }
        } else if let Some(entry) = t.em_secids.iter().find_map(|id| em_map.get(id)) {
            items.push(ResolvedQuote {
                sym: t.display.clone(),
                sub: entry.name.clone(),
                price_text: format_price(t.currency, entry.price, t.decimals),
                chg_text: format_pct(entry.pct),
                pct: entry.pct,
                up: entry.pct >= 0.0,
                series: synth_intraday_series(
                    entry.prev_close,
                    entry.price,
                    symbol_seed(&t.display),
                ),
            });
        } else {
            items.push(ResolvedQuote {
                sym: t.display.clone(),
                sub: if status == "loading" {
                    pick3(loc, "获取行情…", "取得行情…", "Fetching…").to_string()
                } else {
                    pick3(loc, "等待报价", "等待報價", "Pending").to_string()
                },
                price_text: "--".to_string(),
                chg_text: "0.00%".to_string(),
                pct: 0.0,
                up: true,
                series: vec![100.0; 8],
            });
        }
    }
    (status, is_live, items)
}

fn quotes_to_rune_object(
    sector: &str,
    status: &str,
    is_live: bool,
    items: Vec<ResolvedQuote>,
    loc: WidgetLocale,
) -> Object {
    let mut root = Object::new();
    obj_insert(&mut root, "status", status);
    obj_insert(&mut root, "is_live", is_live);
    obj_insert(&mut root, "sector_label", sector_label(sector, loc));
    let mut arr = RuneVec::new();
    for q in items {
        let mut item = Object::new();
        obj_insert(&mut item, "sym", q.sym.as_str());
        obj_insert(&mut item, "sub", q.sub.as_str());
        obj_insert(&mut item, "px", q.price_text.as_str());
        obj_insert(&mut item, "chg", q.chg_text.as_str());
        obj_insert(&mut item, "pct", q.pct);
        obj_insert(&mut item, "up", q.up);
        let mut s_vec = RuneVec::new();
        for v in q.series {
            vec_push(&mut s_vec, v);
        }
        obj_insert(&mut item, "series", s_vec);
        vec_push(&mut arr, item);
    }
    obj_insert(&mut root, "items", arr);
    root
}

/// Installs `::host::market` (`quotes(sector, custom_symbols)`, `refresh(sector, custom_symbols)`).
pub fn install_market_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["market"])?;

    let s_q = exec_slot.clone();
    m.function(
        "quotes",
        move |sector: &str, custom_symbols: &str| -> VmResult<Object> {
            let Some(host) = current_exec_ctx(&s_q) else {
                return VmResult::Ok(Object::new());
            };
            if let Err(err) = host.require_permission("compute") {
                return VmResult::Err(VmError::panic(err));
            }
            let loc = WidgetLocale::from_tag(&host.telemetry.locale);
            let clean_sec = sector.trim();
            let (status, is_live, items) = match clean_sec {
                "cn_a" => resolve_preset_em_quotes(&host, PRESET_CN_A, loc),
                "hk_tech" => resolve_preset_em_quotes(&host, PRESET_HK_TECH, loc),
                "fx_gold" => resolve_preset_em_quotes(&host, PRESET_FX_GOLD, loc),
                "crypto" => resolve_crypto_quotes(&host, loc),
                "etf" => resolve_preset_em_quotes(&host, PRESET_ETF, loc),
                "custom" => resolve_custom_quotes(&host, custom_symbols, loc),
                _ => resolve_preset_em_quotes(&host, PRESET_TECH, loc),
            };
            VmResult::Ok(quotes_to_rune_object(clean_sec, &status, is_live, items, loc))
        },
    )
    .build()?;

    m.function(
        "refresh",
        move |sector: &str, custom_symbols: &str| -> VmResult<()> {
            let Some(host) = current_exec_ctx(&exec_slot) else {
                return VmResult::Ok(());
            };
            if let Err(err) = host.require_permission("compute") {
                return VmResult::Err(VmError::panic(err));
            }
            let allow = market_allow_domains();
            match sector.trim() {
                "crypto" => {
                    let ids: Vec<&str> = PRESET_CRYPTO.iter().map(|c| c.cg_id).collect();
                    let url = coingecko_batch_url(&ids);
                    host.net_service
                        .trigger_refresh_for_instance(host.instance_id, &url, &allow);
                }
                "custom" => {
                    let targets = parse_custom_symbol_list(custom_symbols);
                    let em: Vec<String> = targets
                        .iter()
                        .flat_map(|t| t.em_secids.iter().cloned())
                        .collect();
                    if !em.is_empty() {
                        let url = eastmoney_batch_url(&em);
                        host.net_service
                            .trigger_refresh_for_instance(host.instance_id, &url, &allow);
                    }
                    let cg: Vec<&str> = targets.iter().filter_map(|t| t.cg_id).collect();
                    if !cg.is_empty() {
                        let url = coingecko_batch_url(&cg);
                        host.net_service
                            .trigger_refresh_for_instance(host.instance_id, &url, &allow);
                    }
                }
                other => {
                    let presets = match other {
                        "cn_a" => PRESET_CN_A,
                        "hk_tech" => PRESET_HK_TECH,
                        "fx_gold" => PRESET_FX_GOLD,
                        "etf" => PRESET_ETF,
                        _ => PRESET_TECH,
                    };
                    let secids: Vec<String> = presets
                        .iter()
                        .flat_map(|p| p.em_secids.iter().map(|s| (*s).to_string()))
                        .collect();
                    let url = eastmoney_batch_url(&secids);
                    host.net_service
                        .trigger_refresh_for_instance(host.instance_id, &url, &allow);
                }
            }
            VmResult::Ok(())
        },
    )
    .build()?;

    ctx.install(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_cn_hk_us_and_crypto_custom_symbols() {
        let targets = parse_custom_symbol_list("AAPL, 600519, 000001.SZ, 0700.HK, BTC-USD");
        assert_eq!(targets.len(), 5);
        assert_eq!(targets[0].display, "AAPL");
        assert!(targets[0].em_secids.contains(&"105.AAPL".to_string()));
        assert_eq!(targets[1].em_secids, vec!["1.600519"]);
        assert_eq!(targets[2].em_secids, vec!["0.000001"]);
        assert_eq!(targets[3].em_secids, vec!["116.00700"]);
        assert_eq!(targets[4].cg_id, Some("bitcoin"));
    }

    #[test]
    fn parses_eastmoney_and_coingecko_batches() {
        let em = r#"{"data":{"diff":[{"f2":1560.5,"f3":1.82,"f12":"600519","f13":1,"f14":"贵州茅台","f18":1532.6}]}}"#;
        let map = parse_eastmoney_ulist(em);
        let entry = map.get("1.600519").expect("moutai parsed");
        assert_eq!(entry.name, "贵州茅台");
        assert!((entry.price - 1560.5).abs() < 0.01);

        let cg = r#"{"bitcoin":{"usd":98123.0,"usd_24h_change":3.25}}"#;
        let cmap = parse_coingecko_simple(cg);
        assert_eq!(cmap.get("bitcoin").copied(), Some((98123.0, 3.25)));
    }
}

//! Grouped macOS-Settings-style domain panels for core widgets:
//! `weather_air`, `stocks_crypto`, `quick_translate`, `clock_calendar`, and `world_clock`.

use macos_kit::MacTheme;
use macos_kit::containers::{MacFormRow, MacGroupedForm};
use rune::{El, TextStyle, col, icon, row, text};
use shell_widget_ir::SfSymbol;

use crate::widget_renderer::icon_for_sf_symbol;

use super::state::{
    WidgetSettingsEntry, WidgetSettingsWindowAction, WidgetSettingsWindowState, loc3, setting_bool,
    setting_or,
};
use super::view::{
    action_pill_button, chip_bar, inline_input_action_bar, popup_button, quick_chip,
    removable_list_row, switch_option_row,
};

pub(super) fn render_core_widget_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    match entry.widget_id.as_str() {
        "weather_air" => render_weather_groups(s, entry, theme, layer),
        "stocks_crypto" => render_stocks_groups(s, entry, theme, layer),
        "quick_translate" => render_translate_groups(s, entry, theme, layer),
        "clock_calendar" => render_clock_groups(s, entry, theme, layer),
        "world_clock" => render_world_clock_groups(s, entry, theme, layer),
        _ => Vec::new(),
    }
}

fn render_weather_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let is_auto = setting_or(entry, "location_mode", "auto") != "manual";
    let city = setting_or(entry, "city", "上海");
    let lat = setting_or(entry, "lat", "31.2304");
    let lon = setting_or(entry, "lon", "121.4737");
    let unit = setting_or(entry, "unit", "c");
    let show_details = setting_bool(entry, "show_details", true);

    let mode_opts = vec![
        loc3(loc, "自动定位当前城市", "自動定位目前城市", "Auto Location").to_string(),
        loc3(loc, "手动指定城市", "手動指定城市", "Manual City").to_string(),
    ];
    let cur_sub = entry
        .weather_status_hint
        .clone()
        .unwrap_or_else(|| format!("{lat}, {lon}"));
    let relocate_lbl = if entry.weather_detecting {
        loc3(loc, "定位中…", "定位中…", "Locating…")
    } else {
        loc3(loc, "重新定位", "重新定位", "Relocate")
    };

    let mut loc_form = MacGroupedForm::new()
        .key(format!("wset-wx-loc-{inst_id}"))
        .header(loc3(loc, "城市与定位", "城市與定位", "Location"))
        .row(
            MacFormRow::new(loc3(loc, "定位方式", "定位方式", "Location Mode")).trailing(
                popup_button(
                    s,
                    &format!("wset-wx-mode-{inst_id}"),
                    mode_opts,
                    Some(usize::from(!is_auto)),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "location_mode".to_string(),
                            value: if idx == 0 { "auto" } else { "manual" }.to_string(),
                        });
                    },
                ),
            ),
        )
        .row(
            MacFormRow::new(format!(
                "{}：{city}",
                loc3(loc, "当前城市", "目前城市", "Current City")
            ))
            .subtitle(cur_sub)
            .leading(icon(icon_for_sf_symbol(SfSymbol::MapPin), 15.).color(theme.accent_color()))
            .trailing(action_pill_button(
                &format!("wset-wx-det-{inst_id}"),
                relocate_lbl,
                false,
                false,
                theme,
                move |st| {
                    st.emit(WidgetSettingsWindowAction::DetectWeatherLocation {
                        instance_id: inst_id,
                    });
                },
            )),
        )
        .row(
            MacFormRow::new(loc3(loc, "搜索全球城市", "搜尋全球城市", "Search City")).trailing(
                el_fixed_input(inline_input_action_bar(
                    &format!("wset-wx-srch-{inst_id}"),
                    s,
                    false,
                    loc3(loc, "北京 / Tokyo / London…", "台北 / Tokyo / London…", "Tokyo / London…"),
                    if entry.weather_searching {
                        loc3(loc, "搜索中", "搜尋中", "…")
                    } else {
                        loc3(loc, "搜索", "搜尋", "Search")
                    },
                    theme,
                    move |st, q| {
                        if !q.is_empty() {
                            st.emit(WidgetSettingsWindowAction::SearchWeatherCity {
                                instance_id: inst_id,
                                query: q,
                            });
                        }
                    },
                )),
            ),
        );

    for (idx, item) in entry.weather_search_results.iter().enumerate() {
        let cname = item.name.clone();
        let clat = item.lat;
        let clon = item.lon;
        let sub = if item.subtitle.is_empty() {
            format!("{:.2}, {:.2}", item.lat, item.lon)
        } else {
            item.subtitle.clone()
        };
        loc_form = loc_form.row(
            MacFormRow::new(item.name.clone())
                .subtitle(sub)
                .trailing(action_pill_button(
                    &format!("wset-wx-pick-{inst_id}-{idx}"),
                    loc3(loc, "选择", "選擇", "Select"),
                    true,
                    false,
                    theme,
                    move |st| {
                        st.emit(WidgetSettingsWindowAction::SelectWeatherCity {
                            instance_id: inst_id,
                            city: cname.clone(),
                            lat: clat,
                            lon: clon,
                        });
                    },
                )),
        );
    }

    let (quick_card, display_form) =
        render_weather_quick_and_units(s, entry, is_auto, city, unit, show_details, theme, layer);
    vec![loc_form.build(theme), quick_card, display_form]
}

#[allow(clippy::too_many_arguments)]
fn render_weather_quick_and_units(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    is_auto: bool,
    city: &str,
    unit: &str,
    show_details: bool,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> (El, El) {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    const PRESETS: [(&str, &str, &str, f64, f64); 8] = [
        ("上海", "上海", "Shanghai", 31.2304, 121.4737),
        ("北京", "北京", "Beijing", 39.9042, 116.4074),
        ("深圳", "深圳", "Shenzhen", 22.5431, 114.0579),
        ("杭州", "杭州", "Hangzhou", 30.2741, 120.1551),
        ("成都", "成都", "Chengdu", 30.5728, 104.0668),
        ("东京", "東京", "Tokyo", 35.6762, 139.6503),
        ("伦敦", "倫敦", "London", 51.5074, -0.1278),
        ("纽约", "紐約", "New York", 40.7128, -74.0060),
    ];
    let mut r1 = Vec::new();
    let mut r2 = Vec::new();
    for (idx, &(cn, tw, en, clat, clon)) in PRESETS.iter().enumerate() {
        let cname = loc3(loc, cn, tw, en);
        let active = !is_auto && (city == cn || city == tw || city.eq_ignore_ascii_case(en));
        let owned = cname.to_string();
        let chip = quick_chip(
            &format!("wset-wx-pre-{inst_id}-{idx}"),
            cname,
            active,
            theme,
            move |st| {
                st.emit(WidgetSettingsWindowAction::SelectWeatherCity {
                    instance_id: inst_id,
                    city: owned.clone(),
                    lat: clat,
                    lon: clon,
                });
            },
        );
        if idx < 4 {
            r1.push(chip);
        } else {
            r2.push(chip);
        }
    }

    let quick_card = col()
        .w_full()
        .gap(6.)
        .child(
            text(loc3(loc, "常用城市直达", "常用城市直達", "Quick Cities"))
                .font(TextStyle::new(12., 600.))
                .color(theme.palette().label_secondary)
                .px(4.),
        )
        .child(chip_bar(r1))
        .child(chip_bar(r2));

    let unit_opts = vec![
        loc3(loc, "摄氏度 (°C)", "攝氏 (°C)", "Celsius (°C)").to_string(),
        loc3(loc, "华氏度 (°F)", "華氏 (°F)", "Fahrenheit (°F)").to_string(),
    ];
    let display_form = MacGroupedForm::new()
        .key(format!("wset-wx-disp-{inst_id}"))
        .header(loc3(loc, "单位与详情", "單位與詳情", "Units & Display"))
        .row(
            MacFormRow::new(loc3(loc, "温度单位", "溫度單位", "Temperature Unit")).trailing(
                popup_button(
                    s,
                    &format!("wset-wx-unit-{inst_id}"),
                    unit_opts,
                    Some(usize::from(unit == "f")),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "unit".to_string(),
                            value: if idx == 1 { "f" } else { "c" }.to_string(),
                        });
                    },
                ),
            ),
        )
        .row(switch_option_row(
            &format!("wset-wx-det-sw-{inst_id}"),
            loc3(loc, "显示降雨提示与湿度风速", "顯示降雨提示與濕度風速", "Show rain hint, humidity & wind"),
            None,
            show_details,
            inst_id,
            "show_details",
            theme,
        ))
        .build(theme);

    (quick_card, display_form)
}

fn render_stocks_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let scheme = setting_or(entry, "color_scheme", "us");
    let watchlist = setting_or(entry, "watchlist", "tech");
    let custom_raw = setting_or(entry, "custom_symbols", "");
    let custom_syms: Vec<String> = custom_raw
        .split([',', '\n', ';', ' ', '，'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| x.to_ascii_uppercase())
        .collect();

    let scheme_opts = vec![
        loc3(loc, "绿涨红跌（美股 / 国际）", "綠漲紅跌（美股 / 國際）", "Green Up / Red Down (US)").to_string(),
        loc3(loc, "红涨绿跌（A股 / 港台）", "紅漲綠跌（台/陸股）", "Red Up / Green Down (CN/TW)").to_string(),
    ];
    let sectors: [(&str, &str, &str, &str); 7] = [
        ("tech", "美股科技", "美股科技", "US Tech"),
        ("cn_a", "A股核心", "A股核心", "China A-Shares"),
        ("hk_tech", "港股科技", "港股科技", "HK Tech"),
        ("fx_gold", "金价与汇率", "金價與匯率", "Gold & FX"),
        ("crypto", "主流加密", "主流加密", "Major Crypto"),
        ("etf", "核心指数 ETF", "核心指數 ETF", "Index ETFs"),
        ("custom", "自选观察代码", "自選觀察代碼", "Custom Watchlist"),
    ];
    let sector_opts: Vec<String> = sectors
        .iter()
        .map(|&(_, cn, tw, en)| loc3(loc, cn, tw, en).to_string())
        .collect();
    let sector_sel = sectors
        .iter()
        .position(|&(id, ..)| id == watchlist)
        .unwrap_or(0);

    let market_form = MacGroupedForm::new()
        .key(format!("wset-st-main-{inst_id}"))
        .header(loc3(loc, "行情板块与涨跌配色", "行情板塊與漲跌配色", "Market Sector & Colors"))
        .row(
            MacFormRow::new(loc3(loc, "涨跌配色标准", "漲跌配色標準", "Color Scheme"))
                .subtitle(loc3(
                    loc,
                    "立即同步到桌面行情小组件（也可在卡片上直接切换）",
                    "立即同步到桌面行情小元件（也可在卡片上直接切換）",
                    "Applies immediately (also toggleable directly on the widget)",
                ))
                .trailing(popup_button(
                    s,
                    &format!("wset-st-sch-{inst_id}"),
                    scheme_opts,
                    Some(usize::from(scheme == "cn")),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "color_scheme".to_string(),
                            value: if idx == 1 { "cn" } else { "us" }.to_string(),
                        });
                    },
                )),
        )
        .row(
            MacFormRow::new(loc3(loc, "观察板块", "觀察板塊", "Market Sector"))
                .subtitle(loc3(
                    loc,
                    "支持实时联网获取美股、A股、港股、金汇、加密或下方自选代码",
                    "支援即時聯網取得美股、A股、港股、金匯、加密或下方自選代碼",
                    "Live quotes for US, China A-Shares, HK, Gold/FX, Crypto, or Custom symbols",
                ))
                .trailing(popup_button(
                    s,
                    &format!("wset-st-sec-{inst_id}"),
                    sector_opts,
                    Some(sector_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        let key_id = sectors.get(idx).map_or("tech", |x| x.0);
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "watchlist".to_string(),
                            value: key_id.to_string(),
                        });
                    },
                )),
        )
        .build(theme);

    let (custom_card, quick_wrap) = render_stocks_custom_watchlist(s, inst_id, &custom_syms, theme);
    vec![market_form, custom_card, quick_wrap]
}

fn render_stocks_custom_watchlist(
    s: &WidgetSettingsWindowState,
    inst_id: u64,
    custom_syms: &[String],
    theme: &MacTheme,
) -> (El, El) {
    let loc = s.locale;
    let mut custom_form = MacGroupedForm::new()
        .key(format!("wset-st-custom-{inst_id}"))
        .header(loc3(loc, "自选观察股票代码", "自選觀察股票代碼", "Custom Stock Symbols"))
        .row(
            MacFormRow::new(loc3(loc, "添加股票 / 加密代码", "新增股票 / 加密代碼", "Add Symbol"))
                .subtitle(loc3(
                    loc,
                    "示例：AAPL、NVDA、600519、000001.SZ、0700.HK、BTC",
                    "範例：AAPL、NVDA、600519、000001.SZ、0700.HK、BTC",
                    "Examples: AAPL, NVDA, 600519, 000001.SZ, 0700.HK, BTC",
                ))
                .trailing(el_fixed_input(inline_input_action_bar(
                    &format!("wset-st-add-{inst_id}"),
                    s,
                    false,
                    loc3(loc, "输入代码如 600519 或 NVDA…", "輸入代碼如 600519 或 NVDA…", "e.g. NVDA, 600519, 0700.HK…"),
                    loc3(loc, "添加", "新增", "Add"),
                    theme,
                    move |st, sym| {
                        if !sym.is_empty() {
                            st.input_primary.clear();
                            st.emit(WidgetSettingsWindowAction::AddCustomStockSymbol {
                                instance_id: inst_id,
                                symbol: sym,
                            });
                        }
                    },
                ))),
        );

    if custom_syms.is_empty() {
        custom_form = custom_form.row(
            MacFormRow::new(loc3(loc, "尚未添加自选代码", "尚未新增自選代碼", "No custom symbols yet"))
                .subtitle(loc3(
                    loc,
                    "添加后会自动切至「自选观察代码」板块并实时抓取报价",
                    "新增後會自動切至「自選觀察代碼」板塊並即時取得報價",
                    "Adding a symbol switches to Custom Watchlist and fetches live quotes",
                )),
        );
    } else {
        for (idx, sym) in custom_syms.iter().enumerate() {
            let sym_rm = sym.clone();
            custom_form = custom_form.row(removable_list_row(
                &format!("wset-st-sym-{inst_id}-{idx}"),
                sym.clone(),
                None,
                loc3(loc, "移除代码", "移除代碼", "Remove Symbol"),
                theme,
                move |st| {
                    st.emit(WidgetSettingsWindowAction::RemoveCustomStockSymbol {
                        instance_id: inst_id,
                        symbol: sym_rm.clone(),
                    });
                },
            ));
        }
    }

    const QUICK_SYMS: [(&str, &str); 6] = [
        ("AAPL", "AAPL"),
        ("NVDA", "NVDA"),
        ("600519", "600519 茅台"),
        ("300750", "300750 宁德"),
        ("0700.HK", "0700.HK 腾讯"),
        ("BTC", "BTC"),
    ];
    let quick_chips: Vec<El> = QUICK_SYMS
        .iter()
        .enumerate()
        .map(|(i, &(code, lbl))| {
            let active = custom_syms.iter().any(|x| x == code);
            let sym_owned = code.to_string();
            quick_chip(
                &format!("wset-st-q-{inst_id}-{i}"),
                lbl,
                active,
                theme,
                move |st| {
                    if active {
                        st.emit(WidgetSettingsWindowAction::RemoveCustomStockSymbol {
                            instance_id: inst_id,
                            symbol: sym_owned.clone(),
                        });
                    } else {
                        st.emit(WidgetSettingsWindowAction::AddCustomStockSymbol {
                            instance_id: inst_id,
                            symbol: sym_owned.clone(),
                        });
                    }
                },
            )
        })
        .collect();

    let quick_wrap = col()
        .w_full()
        .gap(6.)
        .child(
            text(loc3(loc, "快捷添加常见标的", "快捷新增常見標的", "Quick Add Symbols"))
                .font(TextStyle::new(12., 600.))
                .color(theme.palette().label_secondary)
                .px(4.),
        )
        .child(chip_bar(quick_chips));

    (custom_form.build(theme), quick_wrap)
}

fn render_translate_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let engine = setting_or(entry, "engine", "google");
    let default_dir = setting_or(entry, "default_dir", "auto");
    let auto_clip = setting_bool(entry, "auto_clipboard", true);

    let engines: [(&str, &str, &str, &str); 4] = [
        ("google", "Google 翻译（在线首选）", "Google 翻譯（線上首選）", "Google Translate (Primary)"),
        ("mymemory", "MyMemory（免代理在线）", "MyMemory（免代理線上）", "MyMemory Online"),
        ("bing", "Bing 翻译（详译外链）", "Bing 翻譯（詳譯外連）", "Bing Translator"),
        ("baidu", "百度翻译（详译外链）", "百度翻譯（詳譯外連）", "Baidu Translate"),
    ];
    let eng_opts: Vec<String> = engines
        .iter()
        .map(|&(_, cn, tw, en)| loc3(loc, cn, tw, en).to_string())
        .collect();
    let eng_sel = engines.iter().position(|&(id, ..)| id == engine).unwrap_or(0);

    let dirs: [(&str, &str, &str, &str); 3] = [
        ("auto", "自动识别（中↔英）", "自動辨識（中↔英）", "Auto Detect (ZH↔EN)"),
        ("en2zh", "英文 → 中文", "英文 → 中文", "English → Chinese"),
        ("zh2en", "中文 → 英文", "中文 → 英文", "Chinese → English"),
    ];
    let dir_opts: Vec<String> = dirs
        .iter()
        .map(|&(_, cn, tw, en)| loc3(loc, cn, tw, en).to_string())
        .collect();
    let dir_sel = dirs
        .iter()
        .position(|&(id, ..)| id == default_dir)
        .unwrap_or(0);

    let form = MacGroupedForm::new()
        .key(format!("wset-qt-{inst_id}"))
        .header(loc3(loc, "翻译引擎与剪贴板", "翻譯引擎與剪貼簿", "Translation Engine & Clipboard"))
        .row(
            MacFormRow::new(loc3(loc, "翻译引擎", "翻譯引擎", "Translation Engine"))
                .subtitle(loc3(
                    loc,
                    "在线引擎不可达时自动故障转移并回退内置词典",
                    "線上引擎不可達時自動容錯轉移並回退內建詞典",
                    "Automatically fails over between online engines and offline glossary",
                ))
                .trailing(popup_button(
                    s,
                    &format!("wset-qt-eng-{inst_id}"),
                    eng_opts,
                    Some(eng_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        let id = engines.get(idx).map_or("google", |x| x.0);
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "engine".to_string(),
                            value: id.to_string(),
                        });
                    },
                )),
        )
        .row(
            MacFormRow::new(loc3(loc, "默认翻译方向", "預設翻譯方向", "Default Direction")).trailing(
                popup_button(
                    s,
                    &format!("wset-qt-dir-{inst_id}"),
                    dir_opts,
                    Some(dir_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        let id = dirs.get(idx).map_or("auto", |x| x.0);
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "default_dir".to_string(),
                            value: id.to_string(),
                        });
                    },
                ),
            ),
        )
        .row(switch_option_row(
            &format!("wset-qt-auto-{inst_id}"),
            loc3(loc, "自动翻译剪贴板新文本", "自動翻譯剪貼簿新文字", "Auto-translate clipboard text"),
            Some(loc3(
                loc,
                "开启后复制任意词句即自动翻译；点击小组件「复制译文」会写入系统剪贴板",
                "開啟後複製任意詞句即自動翻譯；點擊小元件「複製譯文」會寫入系統剪貼簿",
                "Automatically translates copied text; Copy button writes directly to clipboard",
            )),
            auto_clip,
            inst_id,
            "auto_clipboard",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_clock_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let dial = setting_or(entry, "dial_style", "auto");
    let sweep = setting_or(entry, "sweep_mode", "sweep");
    let use_24h = setting_bool(entry, "use_24h", true);

    let dials = ["auto", "dark", "porcelain"];
    let dial_opts = vec![
        loc3(loc, "跟随系统", "跟隨系統", "Follow System").to_string(),
        loc3(loc, "深色炭灰", "深色炭灰", "Dark Charcoal").to_string(),
        loc3(loc, "陶瓷纯白", "陶瓷純白", "Porcelain White").to_string(),
    ];
    let dial_sel = dials.iter().position(|&d| d == dial).unwrap_or(0);

    let sweeps = ["sweep", "tick", "off"];
    let sweep_opts = vec![
        loc3(loc, "连续扫秒", "連續掃秒", "Continuous Sweep").to_string(),
        loc3(loc, "按秒跳动", "按秒跳動", "Second Tick").to_string(),
        loc3(loc, "隐藏秒针", "隱藏秒針", "Hide Second Hand").to_string(),
    ];
    let sweep_sel = sweeps.iter().position(|&m| m == sweep).unwrap_or(0);

    let form = MacGroupedForm::new()
        .key(format!("wset-clk-{inst_id}"))
        .header(loc3(loc, "表盘与时间格式", "錶盤與時間格式", "Dial & Time Format"))
        .row(
            MacFormRow::new(loc3(loc, "表盘配色风格", "錶盤配色風格", "Dial Style")).trailing(
                popup_button(
                    s,
                    &format!("wset-clk-dial-{inst_id}"),
                    dial_opts,
                    Some(dial_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "dial_style".to_string(),
                            value: dials.get(idx).copied().unwrap_or("auto").to_string(),
                        });
                    },
                ),
            ),
        )
        .row(
            MacFormRow::new(loc3(loc, "秒针动画模式", "秒針動畫模式", "Second Hand Motion")).trailing(
                popup_button(
                    s,
                    &format!("wset-clk-swp-{inst_id}"),
                    sweep_opts,
                    Some(sweep_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "sweep_mode".to_string(),
                            value: sweeps.get(idx).copied().unwrap_or("sweep").to_string(),
                        });
                    },
                ),
            ),
        )
        .row(switch_option_row(
            &format!("wset-clk-24h-{inst_id}"),
            loc3(loc, "使用 24 小时制数字时间", "使用 24 小時制數位時間", "Use 24-hour digital clock"),
            None,
            use_24h,
            inst_id,
            "use_24h",
            theme,
        ))
        .build(theme);

    vec![form]
}

fn render_world_clock_groups(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let use_24h = setting_bool(entry, "use_24h", true);
    let dst_mode = setting_or(entry, "dst_mode", "auto");
    let raw_cities = setting_or(entry, "cities", "");
    let cities: Vec<String> = if raw_cities.trim().is_empty() {
        vec![
            "北京|+8|0".to_string(),
            "东京|+9|0".to_string(),
            "伦敦|0|BST".to_string(),
            "纽约|-5|EDT".to_string(),
        ]
    } else {
        raw_cities
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    };

    let dst_vals = ["auto", "on", "off"];
    let dst_opts = vec![
        loc3(loc, "自动判断夏令时", "自動判斷夏令時", "Automatic DST").to_string(),
        loc3(loc, "始终开启夏令时", "始終開啟夏令時", "Always On").to_string(),
        loc3(loc, "始终使用标准时", "始終使用標準時", "Always Standard").to_string(),
    ];
    let dst_sel = dst_vals.iter().position(|&v| v == dst_mode).unwrap_or(0);

    let prefs_form = MacGroupedForm::new()
        .key(format!("wset-wc-prefs-{inst_id}"))
        .header(loc3(loc, "时间与夏令时", "時間與夏令時", "Time & Daylight Saving"))
        .row(switch_option_row(
            &format!("wset-wc-24h-{inst_id}"),
            loc3(loc, "使用 24 小时制", "使用 24 小時制", "Use 24-hour format"),
            None,
            use_24h,
            inst_id,
            "use_24h",
            theme,
        ))
        .row(
            MacFormRow::new(loc3(loc, "夏令时规则", "夏令時規則", "Daylight Saving")).trailing(
                popup_button(
                    s,
                    &format!("wset-wc-dst-{inst_id}"),
                    dst_opts,
                    Some(dst_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        st.emit(WidgetSettingsWindowAction::SetOption {
                            instance_id: inst_id,
                            key: "dst_mode".to_string(),
                            value: dst_vals.get(idx).copied().unwrap_or("auto").to_string(),
                        });
                    },
                ),
            ),
        )
        .build(theme);

    let mut city_form = MacGroupedForm::new()
        .key(format!("wset-wc-cities-{inst_id}"))
        .header(loc3(loc, "展示城市时区（最多 6 个）", "顯示城市時區（最多 6 個）", "World Cities (up to 6)"))
        .row(
            MacFormRow::new(loc3(loc, "添加自定义城市", "新增自訂城市", "Add Custom City"))
                .subtitle(loc3(
                    loc,
                    "格式：城市名|UTC偏移(|DST)，例如 巴黎|+1|CEST",
                    "格式：城市名|UTC偏移(|DST)，例如 巴黎|+1|CEST",
                    "Format: City|UTC offset(|DST), e.g. Paris|+1|CEST",
                ))
                .trailing(el_fixed_input(inline_input_action_bar(
                    &format!("wset-wc-add-{inst_id}"),
                    s,
                    false,
                    loc3(loc, "新加坡|+8|0 或 洛杉矶|-8|PDT…", "新加坡|+8|0 或 洛杉磯|-8|PDT…", "Singapore|+8|0 or SF|-8|PDT…"),
                    loc3(loc, "添加", "新增", "Add"),
                    theme,
                    move |st, line| {
                        if !line.is_empty() {
                            st.input_primary.clear();
                            st.emit(WidgetSettingsWindowAction::AddWorldCity {
                                instance_id: inst_id,
                                entry: line,
                            });
                        }
                    },
                ))),
        );

    for (idx, line) in cities.iter().enumerate() {
        let parts: Vec<&str> = line.split('|').map(str::trim).collect();
        let name = parts.first().copied().unwrap_or(line).to_string();
        let sub = if parts.len() >= 2 {
            format!("UTC{}", parts[1])
        } else {
            "UTC+8".to_string()
        };
        city_form = city_form.row(removable_list_row(
            &format!("wset-wc-row-{inst_id}-{idx}"),
            name,
            Some(sub),
            loc3(loc, "删除城市", "刪除城市", "Remove City"),
            theme,
            move |st| {
                st.emit(WidgetSettingsWindowAction::RemoveWorldCity {
                    instance_id: inst_id,
                    index: idx,
                });
            },
        ));
    }

    const QUICK_CITIES: [(&str, &str); 6] = [
        ("新加坡|+8|0", "新加坡"),
        ("首尔|+9|0", "首尔"),
        ("悉尼|+10|0", "悉尼"),
        ("巴黎|+1|CEST", "巴黎"),
        ("旧金山|-8|PDT", "旧金山"),
        ("迪拜|+4|0", "迪拜"),
    ];
    let q_chips: Vec<El> = QUICK_CITIES
        .iter()
        .enumerate()
        .map(|(i, &(spec, lbl))| {
            let owned = spec.to_string();
            quick_chip(
                &format!("wset-wc-q-{inst_id}-{i}"),
                lbl,
                false,
                theme,
                move |st| {
                    st.emit(WidgetSettingsWindowAction::AddWorldCity {
                        instance_id: inst_id,
                        entry: owned.clone(),
                    });
                },
            )
        })
        .collect();

    let quick_wrap = col()
        .w_full()
        .gap(6.)
        .child(
            text(loc3(loc, "快捷添加热门城市", "快捷新增熱門城市", "Quick Add Cities"))
                .font(TextStyle::new(12., 600.))
                .color(theme.palette().label_secondary)
                .px(4.),
        )
        .child(chip_bar(q_chips));

    vec![prefs_form, city_form.build(theme), quick_wrap]
}

fn el_fixed_input(bar: El) -> El {
    row().w(260.).child(bar)
}

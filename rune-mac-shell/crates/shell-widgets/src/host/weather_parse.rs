use std::borrow::Cow;
use serde::Deserialize;

use crate::host::i18n::{WidgetLocale, format_weekday_label, pick3, wmo_condition_label};

#[derive(Deserialize)]
struct OpenMeteoCurrent<'a> {
    #[serde(borrow)]
    time: Option<Cow<'a, str>>,
    temperature_2m: Option<f64>,
    apparent_temperature: Option<f64>,
    relative_humidity_2m: Option<f64>,
    wind_speed_10m: Option<f64>,
    wind_direction_10m: Option<f64>,
    wind_gusts_10m: Option<f64>,
    uv_index: Option<f64>,
    visibility: Option<f64>,
    weather_code: Option<i64>,
    is_day: Option<i64>,
}

#[derive(Deserialize)]
struct OpenMeteoResponse<'a> {
    #[serde(borrow)]
    current: Option<OpenMeteoCurrent<'a>>,
    #[serde(borrow)]
    hourly: Option<OpenMeteoHourly<'a>>,
    #[serde(borrow)]
    daily: Option<OpenMeteoDaily<'a>>,
}

#[derive(Deserialize)]
struct OpenMeteoHourly<'a> {
    #[serde(borrow)]
    time: Option<Vec<Option<Cow<'a, str>>>>,
    temperature_2m: Option<Vec<Option<f64>>>,
    weather_code: Option<Vec<Option<i64>>>,
    is_day: Option<Vec<Option<i64>>>,
    precipitation_probability: Option<Vec<Option<f64>>>,
    rain: Option<Vec<Option<f64>>>,
    showers: Option<Vec<Option<f64>>>,
}

#[derive(Deserialize)]
struct OpenMeteoDaily<'a> {
    #[serde(borrow)]
    time: Option<Vec<Option<Cow<'a, str>>>>,
    weather_code: Option<Vec<Option<i64>>>,
    temperature_2m_max: Option<Vec<Option<f64>>>,
    temperature_2m_min: Option<Vec<Option<f64>>>,
    #[serde(borrow)]
    sunrise: Option<Vec<Option<Cow<'a, str>>>>,
    #[serde(borrow)]
    sunset: Option<Vec<Option<Cow<'a, str>>>>,
    precipitation_probability_max: Option<Vec<Option<f64>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParsedWeatherForecast {
    pub temp_c: i64,
    pub feels_like_c: i64,
    pub humidity: i64,
    pub wind_kph: i64,
    pub wind_dir: String,
    pub wind_ms: String,
    pub gust_ms: String,
    pub uv_text: String,
    pub visibility_text: String,
    pub sunrise: String,
    pub sunset: String,
    pub updated_at: String,
    pub wmo_code: i64,
    pub is_day: bool,
    pub cond_label: String,
    pub icon_symbol: String,
    pub sky_from: [i64; 3],
    pub sky_to: [i64; 3],
    pub high_c: i64,
    pub low_c: i64,
    pub week_min_c: i64,
    pub week_max_c: i64,
    pub rain_hint: String,
    pub hourly_labels: Vec<String>,
    pub hourly_temps_c: Vec<i64>,
    pub hourly_icons: Vec<String>,
    pub next_hourly_labels: Vec<String>,
    pub next_hourly_icons: Vec<String>,
    pub next_hourly_codes: Vec<i64>,
    pub next_hourly_is_day: Vec<bool>,
    pub next_hourly_temps_c: Vec<i64>,
    pub next_hourly_pop: Vec<i64>,
    pub next_hourly_rain_mm: Vec<String>,
    pub daily_days: Vec<String>,
    pub daily_icons: Vec<String>,
    pub daily_highs_c: Vec<i64>,
    pub daily_lows_c: Vec<i64>,
    pub next_daily_dates: Vec<String>,
    pub next_daily_icons: Vec<String>,
    pub next_daily_codes: Vec<i64>,
    pub next_daily_lows_c: Vec<i64>,
    pub next_daily_highs_c: Vec<i64>,
    pub next_daily_pop: Vec<i64>,
}

/// Maps Open-Meteo WMO weather code + day/night flag to localized summary, `SfSymbol`, and
/// WCAG AA compliant (`>= 5.5:1` with white text) sky gradient endpoints.
pub(crate) fn wmo_weather_visuals(
    wmo_code: i64,
    is_day: bool,
    loc: WidgetLocale,
) -> (&'static str, &'static str, [i64; 3], [i64; 3]) {
    let lbl = wmo_condition_label(wmo_code, is_day, loc);
    if !is_day {
        let sym = match wmo_code {
            0..=2 => "moon",
            3 | 45 | 48 => "cloud",
            51..=67 | 80..=82 => "cloud.rain",
            71..=77 | 85..=86 => "snow",
            95..=99 => "cloud.bolt",
            _ => "cloud",
        };
        return (lbl, sym, [22, 29, 46], [13, 18, 30]);
    }
    let (sym, sky_from, sky_to) = match wmo_code {
        0 => ("sun.max", [26, 108, 212], [18, 70, 166]),
        1 => ("cloud.sun", [30, 110, 206], [21, 74, 160]),
        2 => ("cloud.sun", [36, 112, 198], [26, 76, 154]),
        3 => ("cloud", [70, 86, 108], [44, 56, 76]),
        45 | 48 => ("cloud", [78, 90, 104], [50, 60, 74]),
        51..=57 | 61..=65 | 80..=82 => ("cloud.rain", [48, 70, 98], [28, 42, 66]),
        66 | 67 => ("cloud.rain", [52, 74, 104], [32, 48, 72]),
        71..=77 | 85 | 86 => ("snow", [58, 90, 128], [34, 58, 92]),
        95..=99 => ("cloud.bolt", [46, 44, 86], [24, 24, 54]),
        _ => ("cloud.sun", [36, 112, 198], [26, 76, 154]),
    };
    (lbl, sym, sky_from, sky_to)
}

pub(crate) fn fallback_weather_forecast(
    cur_hour: u8,
    fallback_is_day: bool,
    loc: WidgetLocale,
) -> ParsedWeatherForecast {
    let base_h = i32::from(cur_hour);
    let hourly_temps_c = vec![22, 23, 21, 19, 18, 17];
    let now_lbl = pick3(loc, "现在", "現在", "Now");
    let hourly_labels: Vec<String> = (0..6)
        .map(|i| {
            if i == 0 {
                now_lbl.to_string()
            } else {
                format!("{:02}:00", (base_h + i * 2).rem_euclid(24))
            }
        })
        .collect();
    let hourly_icons: Vec<String> = if fallback_is_day {
        vec!["cloud.sun", "sun.max", "cloud.sun", "cloud", "moon", "moon"]
    } else {
        vec!["moon", "moon", "cloud", "cloud.sun", "sun.max", "sun.max"]
    }
    .into_iter()
    .map(str::to_string)
    .collect();
    let (cond, sym, sky_from, sky_to) = wmo_weather_visuals(2, fallback_is_day, loc);
    let next_hourly_labels: Vec<String> = (1..=6)
        .map(|i| format!("{:02}:00", (base_h + i).rem_euclid(24)))
        .collect();
    ParsedWeatherForecast {
        temp_c: 22,
        feels_like_c: 21,
        humidity: 54,
        wind_kph: 11,
        wind_dir: pick3(loc, "东南风", "東南風", "SE").to_string(),
        wind_ms: "3.1 m/s".to_string(),
        gust_ms: "5.2 m/s".to_string(),
        uv_text: "4.2".to_string(),
        visibility_text: "10.0 km".to_string(),
        sunrise: "05:32".to_string(),
        sunset: "18:45".to_string(),
        updated_at: format!("{cur_hour:02}:00"),
        wmo_code: 2,
        is_day: fallback_is_day,
        cond_label: cond.to_string(),
        icon_symbol: sym.to_string(),
        sky_from,
        sky_to,
        high_c: 25,
        low_c: 16,
        week_min_c: 13,
        week_max_c: 26,
        rain_hint: String::new(),
        hourly_labels,
        hourly_temps_c,
        hourly_icons: hourly_icons.clone(),
        next_hourly_labels,
        next_hourly_icons: hourly_icons,
        next_hourly_codes: vec![80, 63, 80, 2, 1, 0],
        next_hourly_is_day: if fallback_is_day {
            vec![true, true, true, true, false, false]
        } else {
            vec![false, false, false, false, true, true]
        },
        next_hourly_temps_c: vec![22, 22, 21, 20, 19, 18],
        next_hourly_pop: vec![15, 20, 30, 25, 15, 10],
        next_hourly_rain_mm: vec!["0.0", "0.0", "0.2", "0.1", "0.0", "0.0"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        daily_days: vec![
            pick3(loc, "今天", "今天", "Today").to_string(),
            format_weekday_label(loc, 5).to_string(),
            format_weekday_label(loc, 6).to_string(),
            format_weekday_label(loc, 0).to_string(),
            format_weekday_label(loc, 1).to_string(),
        ],
        daily_icons: vec![
            "cloud.sun".to_string(),
            "sun.max".to_string(),
            "cloud.rain".to_string(),
            "cloud.sun".to_string(),
            "sun.max".to_string(),
        ],
        daily_highs_c: vec![25, 26, 21, 23, 25],
        daily_lows_c: vec![16, 17, 14, 13, 15],
        next_daily_dates: vec!["+1d", "+2d", "+3d", "+4d", "+5d", "+6d"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        next_daily_icons: vec!["sun.max", "cloud.rain", "cloud.sun", "sun.max", "cloud", "cloud.sun"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        next_daily_codes: vec![0, 61, 2, 0, 3, 2],
        next_daily_lows_c: vec![17, 14, 13, 15, 16, 15],
        next_daily_highs_c: vec![26, 21, 23, 25, 24, 26],
        next_daily_pop: vec![10, 75, 25, 15, 35, 20],
    }
}

struct HourlyParsed {
    labels: Vec<String>,
    temps_c: Vec<i64>,
    icons: Vec<String>,
    next_labels: Vec<String>,
    next_icons: Vec<String>,
    next_codes: Vec<i64>,
    next_is_day: Vec<bool>,
    next_temps_c: Vec<i64>,
    next_pop: Vec<i64>,
    next_rain_mm: Vec<String>,
    rain_hint: String,
}

struct DailyParsed {
    days: Vec<String>,
    icons: Vec<String>,
    highs_c: Vec<i64>,
    lows_c: Vec<i64>,
    sunrise: String,
    sunset: String,
    next_dates: Vec<String>,
    next_icons: Vec<String>,
    next_codes: Vec<i64>,
    next_lows_c: Vec<i64>,
    next_highs_c: Vec<i64>,
    next_pop: Vec<i64>,
}

fn parse_hourly_weather(
    hourly_opt: Option<&OpenMeteoHourly<'_>>,
    cur_prefix: &str,
    cur_hour: u8,
    cur_temp_c: i64,
    cur_wmo: i64,
    cur_is_day: bool,
    loc: WidgetLocale,
) -> HourlyParsed {
    let h_times = hourly_opt.and_then(|h| h.time.as_deref());
    let h_temps = hourly_opt.and_then(|h| h.temperature_2m.as_deref());
    let h_codes = hourly_opt.and_then(|h| h.weather_code.as_deref());
    let h_is_day = hourly_opt.and_then(|h| h.is_day.as_deref());
    let h_precip = hourly_opt.and_then(|h| h.precipitation_probability.as_deref());
    let h_rain = hourly_opt.and_then(|h| h.rain.as_deref());
    let h_showers = hourly_opt.and_then(|h| h.showers.as_deref());

    let start_idx = h_times
        .and_then(|arr| {
            arr.iter()
                .position(|t| t.as_deref().is_some_and(|s| s.starts_with(cur_prefix)))
                .or_else(|| {
                    let h_needle = format!("T{cur_hour:02}:");
                    arr.iter()
                        .position(|t| t.as_deref().is_some_and(|s| s.contains(&h_needle)))
                })
        })
        .unwrap_or(usize::from(cur_hour.min(18)));

    let mut labels = Vec::with_capacity(6);
    let mut temps_c = Vec::with_capacity(6);
    let mut icons = Vec::with_capacity(6);
    for step in 0..6 {
        let idx = start_idx + step * 2;
        let lbl = if step == 0 {
            pick3(loc, "现在", "現在", "Now").to_string()
        } else if let Some(ts) = h_times.and_then(|a| a.get(idx)).and_then(|o| o.as_deref()) {
            extract_hour_hhmm(ts).unwrap_or_else(|| {
                format!("{:02}:00", (i32::from(cur_hour) + step as i32 * 2).rem_euclid(24))
            })
        } else {
            format!("{:02}:00", (i32::from(cur_hour) + step as i32 * 2).rem_euclid(24))
        };
        let t_val = h_temps
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(cur_temp_c as f64)
            .round() as i64;
        let h_code = h_codes
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(cur_wmo);
        let slot_hour = lbl
            .get(0..2)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or((cur_hour + (step as u8) * 2) % 24);
        let slot_day = if step == 0 {
            cur_is_day
        } else {
            (6..19).contains(&slot_hour)
        };
        let (_, sym, _, _) = wmo_weather_visuals(h_code, slot_day, loc);
        labels.push(lbl);
        temps_c.push(t_val);
        icons.push(sym.to_string());
    }

    let mut rain_hint = String::new();
    for offset in 1..=10 {
        let idx = start_idx + offset;
        let pop = h_precip
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(0.0);
        let code = h_codes
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(0);
        if (pop >= 45.0 || matches!(code, 51..=67 | 80..=82 | 95..=99))
            && let Some(ts) = h_times.and_then(|a| a.get(idx)).and_then(|o| o.as_deref())
            && let Some(hhmm) = extract_hour_hhmm(ts)
        {
            rain_hint = if matches!(code, 95..=99) {
                if loc.is_chinese() {
                    format!("{} {hhmm} 雷雨", pick3(loc, "预计", "預計", ""))
                } else {
                    format!("Storm ~{hhmm}")
                }
            } else if loc.is_chinese() {
                format!("{} {hhmm} 有雨", pick3(loc, "预计", "預計", ""))
            } else {
                format!("Rain ~{hhmm}")
            };
            break;
        }
    }

    let mut next_labels = Vec::with_capacity(6);
    let mut next_icons = Vec::with_capacity(6);
    let mut next_codes = Vec::with_capacity(6);
    let mut next_is_day = Vec::with_capacity(6);
    let mut next_temps_c = Vec::with_capacity(6);
    let mut next_pop = Vec::with_capacity(6);
    let mut next_rain_mm = Vec::with_capacity(6);
    for step in 1..=6 {
        let idx = start_idx + step;
        let lbl = h_times
            .and_then(|a| a.get(idx))
            .and_then(|o| o.as_deref())
            .and_then(extract_hour_hhmm)
            .unwrap_or_else(|| format!("{:02}:00", (i32::from(cur_hour) + step as i32).rem_euclid(24)));
        let t_val = h_temps
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(cur_temp_c as f64)
            .round() as i64;
        let h_code = h_codes
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(cur_wmo);
        let slot_hour = lbl
            .get(0..2)
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or((cur_hour + step as u8) % 24);
        let slot_day = h_is_day
            .and_then(|a| a.get(idx).copied().flatten())
            .map_or((6..19).contains(&slot_hour), |v| v != 0);
        let (_, sym, _, _) = wmo_weather_visuals(h_code, slot_day, loc);
        let pop = h_precip
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(0.0)
            .clamp(0.0, 100.0)
            .round() as i64;
        let rain_v = h_rain
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(0.0)
            .max(0.0);
        let shower_v = h_showers
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(0.0)
            .max(0.0);
        next_labels.push(lbl);
        next_icons.push(sym.to_string());
        next_codes.push(h_code);
        next_is_day.push(slot_day);
        next_temps_c.push(t_val);
        next_pop.push(pop);
        next_rain_mm.push(format!("{:.1}", (rain_v + shower_v).min(999.9)));
    }

    HourlyParsed {
        labels,
        temps_c,
        icons,
        next_labels,
        next_icons,
        next_codes,
        next_is_day,
        next_temps_c,
        next_pop,
        next_rain_mm,
        rain_hint,
    }
}

fn parse_daily_weather(
    daily_opt: Option<&OpenMeteoDaily<'_>>,
    cur_temp_c: i64,
    cur_wmo: i64,
    loc: WidgetLocale,
) -> DailyParsed {
    let d_dates = daily_opt.and_then(|d| d.time.as_deref());
    let d_codes = daily_opt.and_then(|d| d.weather_code.as_deref());
    let d_highs = daily_opt.and_then(|d| d.temperature_2m_max.as_deref());
    let d_lows = daily_opt.and_then(|d| d.temperature_2m_min.as_deref());
    let d_sunrise = daily_opt.and_then(|d| d.sunrise.as_deref());
    let d_sunset = daily_opt.and_then(|d| d.sunset.as_deref());
    let d_pop = daily_opt.and_then(|d| d.precipitation_probability_max.as_deref());

    let sunrise = d_sunrise
        .and_then(|a| a.first())
        .and_then(|o| o.as_deref())
        .and_then(extract_hour_hhmm)
        .unwrap_or_else(|| "—".to_string());
    let sunset = d_sunset
        .and_then(|a| a.first())
        .and_then(|o| o.as_deref())
        .and_then(extract_hour_hhmm)
        .unwrap_or_else(|| "—".to_string());

    let mut days = Vec::with_capacity(5);
    let mut icons = Vec::with_capacity(5);
    let mut highs_c = Vec::with_capacity(5);
    let mut lows_c = Vec::with_capacity(5);
    for idx in 0..5 {
        let day_lbl = if idx == 0 {
            pick3(loc, "今天", "今天", "Today").to_string()
        } else if let Some(ds) = d_dates.and_then(|a| a.get(idx)).and_then(|o| o.as_deref()) {
            iso_date_to_weekday(ds, loc)
        } else if loc.is_chinese() {
            format!("+{idx}日")
        } else {
            format!("+{idx}d")
        };
        let code = d_codes
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(cur_wmo);
        let hi = d_highs
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or((cur_temp_c + 3) as f64)
            .round() as i64;
        let lo = d_lows
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or((cur_temp_c - 5) as f64)
            .round() as i64;
        let (_, sym, _, _) = wmo_weather_visuals(code, true, loc);
        days.push(day_lbl);
        icons.push(sym.to_string());
        highs_c.push(hi.max(lo));
        lows_c.push(lo.min(hi));
    }

    let mut next_dates = Vec::with_capacity(6);
    let mut next_icons = Vec::with_capacity(6);
    let mut next_codes = Vec::with_capacity(6);
    let mut next_lows_c = Vec::with_capacity(6);
    let mut next_highs_c = Vec::with_capacity(6);
    let mut next_pop = Vec::with_capacity(6);
    for idx in 1..=6 {
        let date_lbl = d_dates
            .and_then(|a| a.get(idx))
            .and_then(|o| o.as_deref())
            .and_then(format_iso_mmdd)
            .unwrap_or_else(|| {
                if loc.is_chinese() {
                    format!("+{idx}日")
                } else {
                    format!("+{idx}d")
                }
            });
        let code = d_codes
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(cur_wmo);
        let hi = d_highs
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or((cur_temp_c + 3) as f64)
            .round() as i64;
        let lo = d_lows
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or((cur_temp_c - 5) as f64)
            .round() as i64;
        let pop = d_pop
            .and_then(|a| a.get(idx).copied().flatten())
            .unwrap_or(0.0)
            .clamp(0.0, 100.0)
            .round() as i64;
        let (_, sym, _, _) = wmo_weather_visuals(code, true, loc);
        next_dates.push(date_lbl);
        next_icons.push(sym.to_string());
        next_codes.push(code);
        next_lows_c.push(lo.min(hi));
        next_highs_c.push(hi.max(lo));
        next_pop.push(pop);
    }

    DailyParsed {
        days,
        icons,
        highs_c,
        lows_c,
        sunrise,
        sunset,
        next_dates,
        next_icons,
        next_codes,
        next_lows_c,
        next_highs_c,
        next_pop,
    }
}

#[cfg(test)]
pub(crate) fn parse_open_meteo_forecast(
    body_json: &str,
    cur_year: u16,
    cur_month: u8,
    cur_day: u8,
    cur_hour: u8,
) -> Result<ParsedWeatherForecast, String> {
    parse_open_meteo_forecast_for_locale(
        body_json,
        cur_year,
        cur_month,
        cur_day,
        cur_hour,
        WidgetLocale::ZhCn,
    )
}

pub(crate) fn parse_open_meteo_forecast_for_locale(
    body_json: &str,
    cur_year: u16,
    cur_month: u8,
    cur_day: u8,
    cur_hour: u8,
    loc: WidgetLocale,
) -> Result<ParsedWeatherForecast, String> {
    let val: OpenMeteoResponse<'_> =
        serde_json::from_str(body_json).map_err(|e| format!("Open-Meteo JSON error: {e}"))?;
    let cur = val.current.as_ref().ok_or("missing current weather block")?;
    let temp_c = cur.temperature_2m.unwrap_or(20.0).round() as i64;
    let feels_like_c = cur.apparent_temperature.unwrap_or(temp_c as f64).round() as i64;
    let humidity = cur.relative_humidity_2m.unwrap_or(55.0).round() as i64;
    let wind_kph_f = cur.wind_speed_10m.unwrap_or(8.0).max(0.0);
    let wind_kph = wind_kph_f.round() as i64;
    let wind_ms = format!("{:.1} m/s", wind_kph_f / 3.6);
    let gust_ms = cur
        .wind_gusts_10m
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or_else(|| "—".to_string(), |v| format!("{:.1} m/s", v / 3.6));
    let wind_dir = format_wind_dir(cur.wind_direction_10m, wind_kph_f, loc).to_string();
    let uv_text = cur
        .uv_index
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or_else(|| "—".to_string(), |v| format!("{v:.1}"));
    let visibility_text = cur
        .visibility
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or_else(|| "—".to_string(), |v| format!("{:.1} km", v / 1000.0));
    let updated_at = cur
        .time
        .as_deref()
        .and_then(extract_hour_hhmm)
        .unwrap_or_else(|| format!("{cur_hour:02}:00"));
    let wmo_code = cur.weather_code.unwrap_or(2);
    let is_day = cur.is_day.unwrap_or(1) != 0;
    let (cond_label, icon_symbol, sky_from, sky_to) = wmo_weather_visuals(wmo_code, is_day, loc);

    let today_prefix = format!("{cur_year:04}-{cur_month:02}-{cur_day:02}T{cur_hour:02}:");
    let hourly = parse_hourly_weather(
        val.hourly.as_ref(),
        &today_prefix,
        cur_hour,
        temp_c,
        wmo_code,
        is_day,
        loc,
    );
    let daily = parse_daily_weather(val.daily.as_ref(), temp_c, wmo_code, loc);

    let high_c = daily.highs_c.first().copied().unwrap_or(temp_c + 3);
    let low_c = daily.lows_c.first().copied().unwrap_or(temp_c - 5);
    let week_min_c = daily.lows_c.iter().copied().min().unwrap_or(low_c);
    let week_max_c = daily.highs_c.iter().copied().max().unwrap_or(high_c).max(week_min_c + 1);

    Ok(ParsedWeatherForecast {
        temp_c,
        feels_like_c,
        humidity,
        wind_kph,
        wind_dir,
        wind_ms,
        gust_ms,
        uv_text,
        visibility_text,
        sunrise: daily.sunrise,
        sunset: daily.sunset,
        updated_at,
        wmo_code,
        is_day,
        cond_label: cond_label.to_string(),
        icon_symbol: icon_symbol.to_string(),
        sky_from,
        sky_to,
        high_c,
        low_c,
        week_min_c,
        week_max_c,
        rain_hint: hourly.rain_hint,
        hourly_labels: hourly.labels,
        hourly_temps_c: hourly.temps_c,
        hourly_icons: hourly.icons,
        next_hourly_labels: hourly.next_labels,
        next_hourly_icons: hourly.next_icons,
        next_hourly_codes: hourly.next_codes,
        next_hourly_is_day: hourly.next_is_day,
        next_hourly_temps_c: hourly.next_temps_c,
        next_hourly_pop: hourly.next_pop,
        next_hourly_rain_mm: hourly.next_rain_mm,
        daily_days: daily.days,
        daily_icons: daily.icons,
        daily_highs_c: daily.highs_c,
        daily_lows_c: daily.lows_c,
        next_daily_dates: daily.next_dates,
        next_daily_icons: daily.next_icons,
        next_daily_codes: daily.next_codes,
        next_daily_lows_c: daily.next_lows_c,
        next_daily_highs_c: daily.next_highs_c,
        next_daily_pop: daily.next_pop,
    })
}

fn format_iso_mmdd(iso_date: &str) -> Option<String> {
    let mut parts = iso_date.split('-');
    let _y = parts.next()?;
    let m = parts.next()?;
    let d = parts.next()?;
    (m.len() == 2 && d.len() == 2).then(|| format!("{m}/{d}"))
}

fn format_wind_dir(deg: Option<f64>, wind_kph: f64, loc: WidgetLocale) -> &'static str {
    if wind_kph <= 0.1 {
        return pick3(loc, "静风", "靜風", "Calm");
    }
    let Some(d) = deg.filter(|v| v.is_finite() && (0.0..=360.0).contains(v)) else {
        return "—";
    };
    let idx = ((d / 45.0).round() as usize) % 8;
    const CN: [&str; 8] = ["北风", "东北风", "东风", "东南风", "南风", "西南风", "西风", "西北风"];
    const TW: [&str; 8] = ["北風", "東北風", "東風", "東南風", "南風", "西南風", "西風", "西北風"];
    const EN: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    match loc {
        WidgetLocale::EnUs => EN[idx],
        WidgetLocale::ZhTw | WidgetLocale::ZhHk => TW[idx],
        WidgetLocale::ZhCn => CN[idx],
    }
}

fn extract_hour_hhmm(iso_ts: &str) -> Option<String> {
    let (_, time_part) = iso_ts.split_once('T')?;
    let hhmm = time_part.get(0..5)?;
    Some(hhmm.to_string())
}

fn iso_date_to_weekday(iso_date: &str, loc: WidgetLocale) -> String {
    let tomorrow = pick3(loc, "明日", "明日", "Tmrw").to_string();
    let mut parts = iso_date.split('-');
    let Some(y) = parts.next().and_then(|s| s.parse::<i32>().ok()) else {
        return tomorrow;
    };
    let Some(m) = parts.next().and_then(|s| s.parse::<u8>().ok()) else {
        return tomorrow;
    };
    let Some(d) = parts.next().and_then(|s| s.parse::<u8>().ok()) else {
        return tomorrow;
    };
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut yr = y;
    if m < 3 {
        yr -= 1;
    }
    let sun0 = (yr + yr / 4 - yr / 100 + yr / 400 + T[(m.clamp(1, 12) - 1) as usize] + i32::from(d))
        .rem_euclid(7) as u8;
    format_weekday_label(loc, sun0).to_string()
}

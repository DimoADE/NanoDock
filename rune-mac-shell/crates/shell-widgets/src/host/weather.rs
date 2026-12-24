use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use rune_script::runtime::{Object, Vec as RuneVec, VmError, VmResult};
use rune_script::{ContextError, Module, ToValue};

use crate::host::context::{HostExecSlot, current_exec_ctx};
use crate::host::i18n::WidgetLocale;
use crate::host::weather_cities::{
    localize_city_name, lookup_builtin_city_for_locale, normalize_region_label,
    parse_ipip_location_json,
};
use crate::host::weather_geo::{
    parse_auto_location_json, parse_geocoding_results, percent_encode_component,
    timezone_city_coords,
};
#[cfg(test)]
pub(crate) use crate::host::weather_parse::parse_open_meteo_forecast;
pub(crate) use crate::host::weather_parse::{
    ParsedWeatherForecast, fallback_weather_forecast, parse_open_meteo_forecast_for_locale,
};

const AUTO_LOC_TTL_SECS: u64 = 1800;
const FORECAST_TTL_SECS: u64 = 900;
const MAX_FORECAST_PARSE_CACHE: usize = 32;

type ForecastCacheKey = (u64, u16, u8, u8, u8, WidgetLocale);
static FORECAST_PARSE_CACHE: OnceLock<Mutex<HashMap<ForecastCacheKey, Arc<ParsedWeatherForecast>>>> =
    OnceLock::new();


/// Installs `::host::weather` (`auto_location()`, `forecast(lat, lon)`) backed by non-blocking SWR
/// HTTPS fetches and timezone/offline fallbacks.
pub fn install_weather_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["weather"])?;

    let s_loc = exec_slot.clone();
    m.function("auto_location", move || -> VmResult<Object> {
        let Some(host) = current_exec_ctx(&s_loc) else {
            return VmResult::Ok(Object::new());
        };
        if let Err(err) = host.require_permission("net.http") {
            return VmResult::Err(VmError::panic(err));
        }
        VmResult::Ok(resolve_auto_location_object(&host))
    })
    .build()?;

    let s_ref = exec_slot.clone();
    m.function("forecast", move |lat: f64, lon: f64| -> VmResult<Object> {
        let Some(host) = current_exec_ctx(&exec_slot) else {
            return VmResult::Ok(Object::new());
        };
        if let Err(err) = host.require_permission("net.http") {
            return VmResult::Err(VmError::panic(err));
        }
        VmResult::Ok(resolve_forecast_object(&host, lat, lon))
    })
    .build()?;

    m.function("refresh", move |lat: f64, lon: f64| -> VmResult<()> {
        let Some(host) = current_exec_ctx(&s_ref) else {
            return VmResult::Ok(());
        };
        if let Err(err) = host.require_permission("net.http") {
            return VmResult::Err(VmError::panic(err));
        }
        let url = forecast_api_url(lat, lon);
        host.net_service.trigger_refresh_for_instance(
            host.instance_id,
            &url,
            &host.manifest.allow_domains,
        );
        VmResult::Ok(())
    })
    .build()?;

    ctx.install(m)
}

fn resolve_auto_location_object(host: &crate::host::context::HostExecContext) -> Object {
    let loc = WidgetLocale::from_tag(&host.telemetry.locale);
    let fallback = {
        let mut fb = timezone_city_coords(&host.telemetry.location_name);
        fb.name = localize_city_name(&fb.name, loc);
        fb
    };
    let (st_ipip, body_ipip, _) = host.net_service.get_json_for_instance(
        host.instance_id,
        "https://myip.ipip.net/json",
        AUTO_LOC_TTL_SECS,
        &host.manifest.allow_domains,
    );
    let mut status = st_ipip.clone();
    let mut parsed = body_ipip
        .as_deref()
        .and_then(parse_ipip_location_json)
        .and_then(|(city, prov)| {
            if let Some(c) = lookup_builtin_city_for_locale(&city, Some(&prov), loc) {
                return Some(c);
            }
            let encoded = percent_encode_component(&format!("{city}市"));
            let geo_url = format!(
                "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=4&language=zh&format=json"
            );
            let (st_g, body_g, _) = host.net_service.get_json_for_instance(
                host.instance_id,
                &geo_url,
                AUTO_LOC_TTL_SECS,
                &host.manifest.allow_domains,
            );
            status = st_g;
            let prov_norm = normalize_region_label(&prov);
            let items = body_g.as_deref().and_then(|b| parse_geocoding_results(b).ok())?;
            let mut chosen = items
                .iter()
                .find(|c| normalize_region_label(&c.admin) == prov_norm)
                .cloned()
                .or_else(|| items.into_iter().next())?;
            chosen.name = localize_city_name(&city, loc);
            Some(chosen)
        });

    let mut any_loading = st_ipip == "loading" || status == "loading";
    if parsed.is_none() && !any_loading {
        let (st1, body1, _) = host.net_service.get_json_for_instance(
            host.instance_id,
            "https://ipwho.is/",
            AUTO_LOC_TTL_SECS,
            &host.manifest.allow_domains,
        );
        any_loading |= st1 == "loading";
        let mut chosen_status = st1.clone();
        parsed = body1
            .as_deref()
            .and_then(parse_auto_location_json)
            .or_else(|| {
                if st1 == "loading" {
                    return None;
                }
                let (st2, body2, _) = host.net_service.get_json_for_instance(
                    host.instance_id,
                    "https://get.geojs.io/v1/ip/geo.json",
                    AUTO_LOC_TTL_SECS,
                    &host.manifest.allow_domains,
                );
                any_loading |= st2 == "loading";
                chosen_status = st2;
                body2.as_deref().and_then(parse_auto_location_json)
            })
            .map(|mut c| {
                lookup_builtin_city_for_locale(&c.name, Some(&c.admin), loc).unwrap_or_else(|| {
                    c.name = localize_city_name(&c.name, loc);
                    c
                })
            });
        if parsed.is_some() {
            status = chosen_status;
        }
    }

    let (final_status, chosen) = match parsed {
        Some(c) => (status, c),
        None => (
            if any_loading {
                "loading".to_string()
            } else {
                "fallback".to_string()
            },
            fallback,
        ),
    };
    let is_loading = final_status == "loading" && host.net_service.is_live();
    let mut obj = Object::new();
    let _ = obj.insert("status".try_into().unwrap(), final_status.as_str().to_value().unwrap());
    let _ = obj.insert("is_loading".try_into().unwrap(), is_loading.to_value().unwrap());
    let _ = obj.insert("city".try_into().unwrap(), chosen.name.as_str().to_value().unwrap());
    let _ = obj.insert("region".try_into().unwrap(), chosen.admin.as_str().to_value().unwrap());
    let _ = obj.insert("lat".try_into().unwrap(), chosen.lat.to_value().unwrap());
    let _ = obj.insert("lon".try_into().unwrap(), chosen.lon.to_value().unwrap());
    obj
}

fn forecast_api_url(lat: f64, lon: f64) -> String {
    let lat_c = lat.clamp(-85.0, 85.0);
    let lon_c = lon.clamp(-180.0, 180.0);
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat_c:.4}&longitude={lon_c:.4}&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,wind_speed_10m,wind_direction_10m,wind_gusts_10m,uv_index,visibility&hourly=temperature_2m,weather_code,is_day,precipitation_probability,rain,showers&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,precipitation_probability_max&timezone=auto&forecast_days=7"
    )
}

fn resolve_forecast_object(
    host: &crate::host::context::HostExecContext,
    lat: f64,
    lon: f64,
) -> Object {
    let url = forecast_api_url(lat, lon);
    let (swr_status, body_opt, _) = host.net_service.get_json_arc_for_instance(
        host.instance_id,
        &url,
        FORECAST_TTL_SECS,
        &host.manifest.allow_domains,
    );

    let tel = &host.telemetry;
    let loc = WidgetLocale::from_tag(&tel.locale);
    let is_day_fallback = (6..19).contains(&tel.hour);
    let parsed = body_opt.and_then(|(version, body_arc)| {
        parse_open_meteo_forecast_cached(
            version,
            &body_arc,
            tel.year,
            tel.month,
            tel.day,
            tel.hour,
            loc,
        )
    });
    let (eff_status, data) = match parsed {
        Some(d) => (swr_status, d),
        None => (
            if swr_status == "loading" {
                "loading"
            } else {
                "fallback"
            },
            Arc::new(fallback_weather_forecast(tel.hour, is_day_fallback, loc)),
        ),
    };
    let is_loading = eff_status == "loading" && host.net_service.is_live();
    forecast_to_rune_object(eff_status, is_loading, &data)
}

fn parse_open_meteo_forecast_cached(
    response_version: u64,
    body_json: &str,
    cur_year: u16,
    cur_month: u8,
    cur_day: u8,
    cur_hour: u8,
    loc: WidgetLocale,
) -> Option<Arc<ParsedWeatherForecast>> {
    let key: ForecastCacheKey = (response_version, cur_year, cur_month, cur_day, cur_hour, loc);
    let cache = FORECAST_PARSE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return Some(Arc::clone(hit));
    }
    let parsed = Arc::new(
        parse_open_meteo_forecast_for_locale(
            body_json, cur_year, cur_month, cur_day, cur_hour, loc,
        )
        .ok()?,
    );
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_FORECAST_PARSE_CACHE {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&parsed));
    }
    Some(parsed)
}

fn forecast_to_rune_object(status: &str, is_loading: bool, d: &ParsedWeatherForecast) -> Object {
    let mut obj = Object::new();
    let _ = obj.insert("status".try_into().unwrap(), status.to_value().unwrap());
    let _ = obj.insert("is_loading".try_into().unwrap(), is_loading.to_value().unwrap());
    let _ = obj.insert("temp_c".try_into().unwrap(), d.temp_c.to_value().unwrap());
    let _ = obj.insert("feels_like_c".try_into().unwrap(), d.feels_like_c.to_value().unwrap());
    let _ = obj.insert("humidity".try_into().unwrap(), d.humidity.to_value().unwrap());
    let _ = obj.insert("wind_kph".try_into().unwrap(), d.wind_kph.to_value().unwrap());
    let _ = obj.insert("wind_dir".try_into().unwrap(), d.wind_dir.as_str().to_value().unwrap());
    let _ = obj.insert("wind_ms".try_into().unwrap(), d.wind_ms.as_str().to_value().unwrap());
    let _ = obj.insert("gust_ms".try_into().unwrap(), d.gust_ms.as_str().to_value().unwrap());
    let _ = obj.insert("uv_text".try_into().unwrap(), d.uv_text.as_str().to_value().unwrap());
    let _ = obj.insert("visibility_text".try_into().unwrap(), d.visibility_text.as_str().to_value().unwrap());
    let _ = obj.insert("sunrise".try_into().unwrap(), d.sunrise.as_str().to_value().unwrap());
    let _ = obj.insert("sunset".try_into().unwrap(), d.sunset.as_str().to_value().unwrap());
    let _ = obj.insert("updated_at".try_into().unwrap(), d.updated_at.as_str().to_value().unwrap());
    let _ = obj.insert("wmo_code".try_into().unwrap(), d.wmo_code.to_value().unwrap());
    let _ = obj.insert("is_day".try_into().unwrap(), d.is_day.to_value().unwrap());
    let _ = obj.insert("cond_label".try_into().unwrap(), d.cond_label.as_str().to_value().unwrap());
    let _ = obj.insert("icon_symbol".try_into().unwrap(), d.icon_symbol.as_str().to_value().unwrap());
    let _ = obj.insert("sky_from".try_into().unwrap(), vec_i64_val(&d.sky_from));
    let _ = obj.insert("sky_to".try_into().unwrap(), vec_i64_val(&d.sky_to));
    let _ = obj.insert("high_c".try_into().unwrap(), d.high_c.to_value().unwrap());
    let _ = obj.insert("low_c".try_into().unwrap(), d.low_c.to_value().unwrap());
    let _ = obj.insert("week_min_c".try_into().unwrap(), d.week_min_c.to_value().unwrap());
    let _ = obj.insert("week_max_c".try_into().unwrap(), d.week_max_c.to_value().unwrap());
    let _ = obj.insert("rain_hint".try_into().unwrap(), d.rain_hint.as_str().to_value().unwrap());
    let _ = obj.insert("hourly_labels".try_into().unwrap(), vec_str_val(&d.hourly_labels));
    let _ = obj.insert("hourly_temps_c".try_into().unwrap(), vec_i64_val(&d.hourly_temps_c));
    let _ = obj.insert("hourly_icons".try_into().unwrap(), vec_str_val(&d.hourly_icons));
    let _ = obj.insert("next_hourly_labels".try_into().unwrap(), vec_str_val(&d.next_hourly_labels));
    let _ = obj.insert("next_hourly_icons".try_into().unwrap(), vec_str_val(&d.next_hourly_icons));
    let _ = obj.insert("next_hourly_temps_c".try_into().unwrap(), vec_i64_val(&d.next_hourly_temps_c));
    let _ = obj.insert("next_hourly_pop".try_into().unwrap(), vec_i64_val(&d.next_hourly_pop));
    let _ = obj.insert("next_hourly_rain_mm".try_into().unwrap(), vec_str_val(&d.next_hourly_rain_mm));
    let _ = obj.insert("daily_days".try_into().unwrap(), vec_str_val(&d.daily_days));
    let _ = obj.insert("daily_icons".try_into().unwrap(), vec_str_val(&d.daily_icons));
    let _ = obj.insert("daily_highs_c".try_into().unwrap(), vec_i64_val(&d.daily_highs_c));
    let _ = obj.insert("daily_lows_c".try_into().unwrap(), vec_i64_val(&d.daily_lows_c));
    let _ = obj.insert("next_daily_dates".try_into().unwrap(), vec_str_val(&d.next_daily_dates));
    let _ = obj.insert("next_daily_icons".try_into().unwrap(), vec_str_val(&d.next_daily_icons));
    let _ = obj.insert("next_daily_lows_c".try_into().unwrap(), vec_i64_val(&d.next_daily_lows_c));
    let _ = obj.insert("next_daily_highs_c".try_into().unwrap(), vec_i64_val(&d.next_daily_highs_c));
    let _ = obj.insert("next_daily_pop".try_into().unwrap(), vec_i64_val(&d.next_daily_pop));
    obj
}

fn vec_i64_val(items: &[i64]) -> rune_script::Value {
    let mut v = RuneVec::new();
    for &item in items {
        let _ = v.push(item.to_value().unwrap());
    }
    v.to_value().unwrap()
}

fn vec_str_val(items: &[String]) -> rune_script::Value {
    let mut v = RuneVec::new();
    for item in items {
        let _ = v.push(item.as_str().to_value().unwrap());
    }
    v.to_value().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_meteo_forecast_and_rain_hint() {
        let sample = r#"{
            "current": { "temperature_2m": 23.4, "apparent_temperature": 22.1, "relative_humidity_2m": 61, "weather_code": 2, "is_day": 1, "wind_speed_10m": 12.6 },
            "hourly": {
                "time": ["2026-12-10T10:00","2026-12-10T11:00","2026-12-10T12:00","2026-12-10T13:00","2026-12-10T14:00","2026-12-10T15:00","2026-12-10T16:00","2026-12-10T17:00","2026-12-10T18:00","2026-12-10T19:00","2026-12-10T20:00"],
                "temperature_2m": [23.0,24.0,25.0,25.5,24.5,23.2,22.0,21.0,20.0,19.2,18.5],
                "weather_code": [2,1,1,2,3,61,61,80,3,2,1],
                "precipitation_probability": [5,10,15,20,30,65,70,80,25,10,5]
            },
            "daily": {
                "time": ["2026-12-10","2026-12-11","2026-12-12","2026-12-13","2026-12-14"],
                "weather_code": [2,0,61,1,0],
                "temperature_2m_max": [26.0,27.0,21.0,23.0,24.0],
                "temperature_2m_min": [16.0,17.0,14.0,13.0,15.0]
            }
        }"#;
        let parsed = parse_open_meteo_forecast(sample, 2026, 12, 10, 10).unwrap();
        assert_eq!(parsed.temp_c, 23);
        assert_eq!(parsed.cond_label, "多云转晴");
        assert_eq!(parsed.hourly_labels.len(), 6);
        assert_eq!(parsed.hourly_labels[0], "现在");
        assert_eq!(parsed.hourly_labels[1], "12:00");
        assert!(parsed.rain_hint.contains("15:00"));
        assert_eq!(parsed.daily_days.len(), 5);
        assert_eq!(parsed.daily_days[0], "今天");
        assert_eq!(parsed.daily_days[1], "周五");
        let parsed_en =
            parse_open_meteo_forecast_for_locale(sample, 2026, 12, 10, 10, WidgetLocale::EnUs)
                .unwrap();
        assert_eq!(parsed_en.cond_label, "Partly Cloudy");
        assert_eq!(parsed_en.hourly_labels[0], "Now");
        assert_eq!(parsed_en.daily_days[0], "Today");
        assert_eq!(parsed_en.daily_days[1], "Fri");
    }

    #[test]
    fn parses_nodelane_hourly_six_day_and_detail_metrics() {
        let sample = r#"{
            "current": {
                "time": "2026-06-12T14:15",
                "temperature_2m": 23.1,
                "apparent_temperature": 24.3,
                "relative_humidity_2m": 78,
                "weather_code": 80,
                "is_day": 1,
                "wind_speed_10m": 12.96,
                "wind_direction_10m": 135,
                "wind_gusts_10m": 21.6,
                "uv_index": 4.2,
                "visibility": 10000
            },
            "hourly": {
                "time": ["2026-06-12T14:00","2026-06-12T15:00","2026-06-12T16:00","2026-06-12T17:00","2026-06-12T18:00","2026-06-12T19:00","2026-06-12T20:00"],
                "temperature_2m": [23.0,23.0,22.0,21.0,21.0,20.0,19.0],
                "weather_code": [80,63,65,80,2,1,0],
                "is_day": [1,1,1,1,1,0,0],
                "precipitation_probability": [70,85,90,65,45,30,15],
                "rain": [1.5,2.1,2.6,1.2,0.7,0.2,0.0],
                "showers": [0.0,0.3,1.0,0.0,0.1,0.0,0.0]
            },
            "daily": {
                "time": ["2026-06-12","2026-06-13","2026-06-14","2026-06-15","2026-06-16","2026-06-17","2026-06-18"],
                "weather_code": [80,61,2,0,1,95,80],
                "temperature_2m_max": [27.0,25.0,28.0,30.0,31.0,29.0,26.0],
                "temperature_2m_min": [18.0,19.0,20.0,21.0,23.0,22.0,20.0],
                "sunrise": ["2026-06-12T05:02","2026-06-13T05:02","2026-06-14T05:02","2026-06-15T05:02","2026-06-16T05:02","2026-06-17T05:02","2026-06-18T05:02"],
                "sunset": ["2026-06-12T19:01","2026-06-13T19:01","2026-06-14T19:01","2026-06-15T19:01","2026-06-16T19:01","2026-06-17T19:01","2026-06-18T19:01"],
                "precipitation_probability_max": [90,75,30,5,15,80,60]
            }
        }"#;
        let p = parse_open_meteo_forecast(sample, 2026, 6, 12, 14).unwrap();
        assert_eq!(p.updated_at, "14:15");
        assert_eq!(p.wind_dir, "东南风");
        assert_eq!(p.wind_ms, "3.6 m/s");
        assert_eq!(p.gust_ms, "6.0 m/s");
        assert_eq!(p.uv_text, "4.2");
        assert_eq!(p.visibility_text, "10.0 km");
        assert_eq!(p.sunrise, "05:02");
        assert_eq!(p.sunset, "19:01");
        assert_eq!(p.next_hourly_labels, vec!["15:00", "16:00", "17:00", "18:00", "19:00", "20:00"]);
        assert_eq!(p.next_hourly_pop, vec![85, 90, 65, 45, 30, 15]);
        assert_eq!(p.next_hourly_rain_mm, vec!["2.4", "3.6", "1.2", "0.8", "0.2", "0.0"]);
        assert_eq!(p.next_daily_dates, vec!["06/13", "06/14", "06/15", "06/16", "06/17", "06/18"]);
        assert_eq!(p.next_daily_lows_c, vec![19, 20, 21, 23, 22, 20]);
        assert_eq!(p.next_daily_highs_c, vec![25, 28, 30, 31, 29, 26]);
        assert_eq!(p.next_daily_pop, vec![75, 30, 5, 15, 80, 60]);
    }
}

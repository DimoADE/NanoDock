use rune_script::runtime::{Object, Value, VmResult};
use rune_script::{ContextError, Module};

use crate::host::context::obj_insert;

/// Registers ergonomics-first declarative `::ui::*` builder helpers (`<= 5` args per Rune 0.14
/// `Function` limit) returning plain Object trees validated by `ir_decode`.
pub fn install_ui_dsl_module(ctx: &mut rune_script::Context) -> Result<(), ContextError> {
    let mut m = Module::with_crate("ui")?;
    register_containers(&mut m)?;
    register_leaves(&mut m)?;
    register_visuals(&mut m)?;
    ctx.install(m)
}

fn register_containers(m: &mut Module) -> Result<(), ContextError> {
    m.function("tree", |bg: Object, next_refresh_secs: i64, relevance: f64, root: Object| -> VmResult<Object> {
        let mut obj = Object::new();
        obj_insert(&mut obj, "background", bg);
        obj_insert(&mut obj, "next_refresh_secs", next_refresh_secs);
        obj_insert(&mut obj, "relevance", relevance);
        obj_insert(&mut obj, "root", root);
        VmResult::Ok(obj)
    }).build()?;

    m.function("tree_loading", |bg: Object, next_refresh_secs: i64, relevance: f64, root: Object| -> VmResult<Object> {
        let mut obj = Object::new();
        obj_insert(&mut obj, "background", bg);
        obj_insert(&mut obj, "next_refresh_secs", next_refresh_secs);
        obj_insert(&mut obj, "relevance", relevance);
        obj_insert(&mut obj, "skeleton", true);
        obj_insert(&mut obj, "root", root);
        VmResult::Ok(obj)
    }).build()?;

    m.function("gradient", |from_rgb: Vec<i64>, to_rgb: Vec<i64>, angle_deg: f64| -> VmResult<Object> {
        let mut obj = Object::new();
        put_str(&mut obj, "kind", "gradient");
        obj_insert(&mut obj, "from", from_rgb);
        obj_insert(&mut obj, "to", to_rgb);
        obj_insert(&mut obj, "angle", angle_deg);
        VmResult::Ok(obj)
    }).build()?;

    m.function("solid_bg", |rgb: Vec<i64>| -> VmResult<Object> {
        let mut obj = Object::new();
        put_str(&mut obj, "kind", "solid");
        obj_insert(&mut obj, "rgb", rgb);
        VmResult::Ok(obj)
    }).build()?;

    m.function("glass_bg", || -> VmResult<Object> {
        let mut obj = Object::new();
        put_str(&mut obj, "kind", "glass");
        VmResult::Ok(obj)
    }).build()?;

    m.function("photo_bg", |theme_id: &str, scrim_alpha: f64| -> VmResult<Object> {
        let mut obj = Object::new();
        put_str(&mut obj, "kind", "photo");
        put_str(&mut obj, "theme_id", theme_id);
        obj_insert(&mut obj, "scrim_alpha", scrim_alpha);
        VmResult::Ok(obj)
    }).build()?;

    m.function(
        "local_photo_bg",
        |path: &str, fallback_theme_id: &str, scrim_alpha: f64| -> VmResult<Object> {
            let mut obj = Object::new();
            put_str(&mut obj, "kind", "local_photo");
            put_str(&mut obj, "path", path);
            put_str(&mut obj, "fallback_theme_id", fallback_theme_id);
            obj_insert(&mut obj, "scrim_alpha", scrim_alpha);
            VmResult::Ok(obj)
        },
    )
    .build()?;

    m.function("col", |key: &str, gap: f64, pad: f64, align: &str, children: Vec<Value>| -> VmResult<Object> {
        let mut obj = base_node("column", key);
        obj_insert(&mut obj, "gap", gap);
        obj_insert(&mut obj, "pad", pad);
        put_str(&mut obj, "align", align);
        obj_insert(&mut obj, "children", children);
        VmResult::Ok(obj)
    }).build()?;

    m.function("row", |key: &str, gap: f64, pad: f64, align: &str, children: Vec<Value>| -> VmResult<Object> {
        let mut obj = base_node("row", key);
        obj_insert(&mut obj, "gap", gap);
        obj_insert(&mut obj, "pad", pad);
        put_str(&mut obj, "align", align);
        obj_insert(&mut obj, "children", children);
        VmResult::Ok(obj)
    }).build()?;

    m.function("zstack", |key: &str, children: Vec<Value>| -> VmResult<Object> {
        let mut obj = base_node("zstack", key);
        obj_insert(&mut obj, "children", children);
        VmResult::Ok(obj)
    }).build()?;

    m.function("section", |key: &str, radius: f64, pad: f64, role: &str, child: Value| -> VmResult<Object> {
        let mut obj = base_node("section", key);
        obj_insert(&mut obj, "radius", radius);
        obj_insert(&mut obj, "pad", pad);
        put_str(&mut obj, "role", role);
        put_val(&mut obj, "child", child);
        VmResult::Ok(obj)
    }).build()?;

    m.function("spacer", |key: &str, min_dip: f64| -> VmResult<Object> {
        let mut obj = base_node("spacer", key);
        obj_insert(&mut obj, "min", min_dip);
        VmResult::Ok(obj)
    }).build()?;

    Ok(())
}

fn register_leaves(m: &mut Module) -> Result<(), ContextError> {
    m.function("text", |key: &str, value: &str, font: &str, size: f64, style_or_role: Value| -> VmResult<Object> {
        let mut obj = base_node("text", key);
        put_str(&mut obj, "value", value);
        put_str(&mut obj, "font", font);
        obj_insert(&mut obj, "size", size);
        if let Ok(role) = rune_script::from_value::<String>(style_or_role.clone()) {
            put_str(&mut obj, "role", &role);
        } else if let Ok(opts) = rune_script::from_value::<Object>(style_or_role) {
            for (k, v) in opts {
                put_val(&mut obj, k.as_str(), v);
            }
        }
        VmResult::Ok(obj)
    }).build()?;

    m.function("icon", |key: &str, symbol: &str, size: f64, role: &str| -> VmResult<Object> {
        let mut obj = base_node("icon", key);
        put_str(&mut obj, "symbol", symbol);
        obj_insert(&mut obj, "size", size);
        put_str(&mut obj, "role", role);
        VmResult::Ok(obj)
    }).build()?;

    m.function("button", |key: &str, label: &str, slot_id: &str, role: &str, extra: Value| -> VmResult<Object> {
        let mut obj = base_node("button", key);
        put_str(&mut obj, "label", label);
        put_str(&mut obj, "slot_id", slot_id);
        put_str(&mut obj, "role", role);
        obj_insert(&mut obj, "pill", true);
        obj_insert(&mut obj, "min_w", 28.0_f64);
        obj_insert(&mut obj, "min_h", 28.0_f64);
        if let Ok(sym) = rune_script::from_value::<String>(extra.clone()) {
            put_str(&mut obj, "symbol", &sym);
        } else if let Ok(opts) = rune_script::from_value::<Object>(extra) {
            for (k, v) in opts {
                put_val(&mut obj, k.as_str(), v);
            }
        }
        VmResult::Ok(obj)
    }).build()?;

    m.function("toggle", |key: &str, label: &str, checked: bool, slot_id: &str| -> VmResult<Object> {
        let mut obj = base_node("toggle", key);
        put_str(&mut obj, "label", label);
        obj_insert(&mut obj, "checked", checked);
        put_str(&mut obj, "slot_id", slot_id);
        VmResult::Ok(obj)
    }).build()?;

    m.function("badge", |key: &str, text: &str, symbol: Option<String>, role: &str| -> VmResult<Object> {
        let mut obj = base_node("badge", key);
        put_str(&mut obj, "text", text);
        if let Some(sym) = symbol {
            put_str(&mut obj, "symbol", &sym);
        }
        put_str(&mut obj, "role", role);
        VmResult::Ok(obj)
    }).build()?;

    m.function("divider", |key: &str| -> VmResult<Object> {
        VmResult::Ok(base_node("divider", key))
    }).build()?;

    m.function("skeleton", |key: &str, width: Option<f64>, height: f64, radius: f64| -> VmResult<Object> {
        let mut obj = base_node("skeleton", key);
        if let Some(w) = width {
            obj_insert(&mut obj, "width", w);
        }
        obj_insert(&mut obj, "height", height);
        obj_insert(&mut obj, "radius", radius);
        VmResult::Ok(obj)
    }).build()?;

    Ok(())
}

fn register_visuals(m: &mut Module) -> Result<(), ContextError> {
    m.function("ring", |key: &str, value_01: f64, diameter: f64, role: &str, extra: Value| -> VmResult<Object> {
        let mut obj = base_node("ring", key);
        obj_insert(&mut obj, "value", value_01);
        obj_insert(&mut obj, "diameter", diameter);
        put_str(&mut obj, "role", role);
        if let Ok(sym) = rune_script::from_value::<String>(extra.clone()) {
            put_str(&mut obj, "center_icon", &sym);
        } else if let Ok(opts) = rune_script::from_value::<Object>(extra) {
            for (k, v) in opts {
                put_val(&mut obj, k.as_str(), v);
            }
        }
        VmResult::Ok(obj)
    }).build()?;

    m.function("gauge", |key: &str, value_01: f64, height: f64, role: &str| -> VmResult<Object> {
        let mut obj = base_node("gauge", key);
        obj_insert(&mut obj, "value", value_01);
        obj_insert(&mut obj, "height", height);
        put_str(&mut obj, "role", role);
        VmResult::Ok(obj)
    }).build()?;

    m.function("sparkline", |key: &str, points: Vec<f64>, height: f64, role: &str, show_area: bool| -> VmResult<Object> {
        let mut obj = base_node("sparkline", key);
        obj_insert(&mut obj, "points", points);
        obj_insert(&mut obj, "height", height);
        put_str(&mut obj, "role", role);
        obj_insert(&mut obj, "show_area", show_area);
        VmResult::Ok(obj)
    }).build()?;

    m.function("bars", |key: &str, values: Vec<f64>, labels: Vec<String>, height: f64, role: &str| -> VmResult<Object> {
        let mut obj = base_node("bars", key);
        obj_insert(&mut obj, "values", values);
        obj_insert(&mut obj, "labels", labels);
        obj_insert(&mut obj, "height", height);
        put_str(&mut obj, "role", role);
        VmResult::Ok(obj)
    }).build()?;

    m.function("clock", |key: &str, hour: i64, minute: i64, second: i64, diam_or_opts: Value| -> VmResult<Object> {
        let mut obj = base_node("clock", key);
        obj_insert(&mut obj, "hour", hour);
        obj_insert(&mut obj, "minute", minute);
        obj_insert(&mut obj, "second", second);
        obj_insert(&mut obj, "show_seconds", true);
        obj_insert(&mut obj, "sweep_seconds", true);
        obj_insert(&mut obj, "live", true);
        if let Ok(diam) = rune_script::from_value::<f64>(diam_or_opts.clone()) {
            obj_insert(&mut obj, "diameter", diam);
        } else if let Ok(diam_i) = rune_script::from_value::<i64>(diam_or_opts.clone()) {
            obj_insert(&mut obj, "diameter", diam_i as f64);
        } else if let Ok(opts) = rune_script::from_value::<Object>(diam_or_opts) {
            for (k, v) in opts {
                put_val(&mut obj, k.as_str(), v);
            }
        }
        VmResult::Ok(obj)
    }).build()?;

    m.function("calendar_grid", |key: &str, year: i64, month: i64, today: i64, compact: bool| -> VmResult<Object> {
        let yr = year.clamp(1970, 2100) as i32;
        let mo = month.clamp(1, 12) as u8;
        let dim = days_in_month_gregorian(yr, mo);
        let first_wd = weekday_sun0_gregorian(yr, mo, 1);
        let mut obj = base_node("calendar_grid", key);
        obj_insert(&mut obj, "year", i64::from(yr));
        obj_insert(&mut obj, "month", i64::from(mo));
        obj_insert(&mut obj, "today", today.clamp(0, i64::from(dim)));
        obj_insert(&mut obj, "first_weekday", i64::from(first_wd));
        obj_insert(&mut obj, "days_in_month", i64::from(dim));
        obj_insert(&mut obj, "compact", compact);
        VmResult::Ok(obj)
    }).build()?;

    m.function("temp_bar", |key: &str, low_01: f64, high_01: f64, current_01: f64| -> VmResult<Object> {
        let mut obj = base_node("temp_bar", key);
        obj_insert(&mut obj, "low_01", low_01);
        obj_insert(&mut obj, "high_01", high_01);
        if (0.0..=1.0).contains(&current_01) {
            obj_insert(&mut obj, "current_01", current_01);
        }
        VmResult::Ok(obj)
    }).build()?;

    Ok(())
}

fn days_in_month_gregorian(year: i32, month: u8) -> u8 {
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap { 29 } else { 28 }
        }
        _ => 30,
    }
}

fn weekday_sun0_gregorian(year: i32, month: u8, day: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year;
    let m = usize::from(month.clamp(1, 12));
    if m < 3 {
        y -= 1;
    }
    ((y + y / 4 - y / 100 + y / 400 + T[m - 1] + i32::from(day)).rem_euclid(7)) as u8
}

fn base_node(kind: &str, key: &str) -> Object {
    let mut obj = Object::new();
    put_str(&mut obj, "kind", kind);
    put_str(&mut obj, "key", key);
    obj
}

fn put_str(obj: &mut Object, k: &str, v: &str) {
    obj_insert(obj, k, v);
}

fn put_val(obj: &mut Object, k: &str, v: Value) {
    if let Ok(key) = rune_script::alloc::String::try_from(k) {
        let _ = obj.insert(key, v);
    }
}

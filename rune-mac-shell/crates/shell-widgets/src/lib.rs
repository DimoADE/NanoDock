#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

//! Sandboxed `crates.io` `rune 0.14` widget runtime with bounded budgets (`250k` ops / `4 MiB` heap),
//! controlled `::host::*` APIs, non-blocking SWR HTTPS networking, hot-reload, and Dev Mode
//! diagnostics. Zero dependency on UI `vendor/rune`, `wgpu`, or `HWND`.

pub mod builtins;
mod compiled_cache;
pub mod compiler;
pub mod dsl;
pub mod host;
pub mod ir_decode;
pub mod manifest;
pub mod sandbox;
pub mod worker;
pub mod workshop;
pub mod workshop_templates;

pub use builtins::{BuiltinWidgetSpec, builtin_widgets, find_builtin_source};
pub use compiler::{CompiledWidget, compile_widget_source};
pub use host::{
    BUILTIN_KV_NAMESPACE, BatteryDeviceTelemetry, HostAction, HostLogBuffer,
    HostTelemetrySnapshot, SwrNetService, WeatherCityCandidate, WidgetKvStore, WidgetLocale,
    decode_kv_filename_stem, detect_current_location_blocking, detect_current_location_for_locale,
    encode_kv_filename_stem, format_date_label, format_weekday_label, instance_namespace_key,
    is_allowed_deep_link, is_ssrf_blocked_ip, localize_builtin_widget_meta, localize_city_name,
    namespace_key, sanitize_clipboard_summary, search_weather_cities,
    search_weather_cities_for_locale, timezone_city_coords,
};
pub use manifest::is_clipboard_preview_permitted;
pub use sandbox::{
    SandboxEvalRequest, SandboxEvalResult, WIDGET_HEAP_LIMIT_BYTES, WIDGET_OP_BUDGET,
    eval_widget_sandboxed, eval_widget_sandboxed_with_source,
};
pub use shell_widget_ir as ir;
pub use worker::{WidgetCommand, WidgetInstanceUpdate, WidgetMountSpec, WidgetRuntimeHandle};
pub use workshop::{
    CustomWidgetDiskEntry, DEFAULT_WORKSHOP_REGISTRY_URL, WorkshopSecurityReport,
    create_starter_widget, delete_custom_widget, fetch_workshop_registry, fetch_workshop_script,
    filter_workshop_entries_island, import_widget_file, inspect_widget_source,
    install_widget_source, is_builtin_widget_id, scan_custom_widgets, validate_custom_widget_id,
};
pub use workshop_templates::{
    WorkshopCatalogEntry, WorkshopTemplateKind, bundled_workshop_catalog,
};

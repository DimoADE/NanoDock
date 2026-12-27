//! Sandboxed `::host::*` capability modules exposed cleanly to widget scripts.

pub mod actions;
pub mod clipboard;
pub mod compute;
pub mod config;
pub mod context;
pub mod i18n;
pub mod log;
pub mod market;
pub mod net;
pub mod photos;
pub mod storage;
pub mod telemetry;
pub mod translate;
pub mod weather;
mod weather_cities;
mod weather_geo;
mod weather_parse;

pub use actions::{HostAction, install_action_modules, is_allowed_deep_link};
pub use clipboard::{install_clipboard_module, sanitize_clipboard_summary};
pub use compute::install_compute_module;
pub use config::install_config_module;
pub use context::{HostExecContext, HostExecSlot, current_exec_ctx};
pub use i18n::{
    WidgetLocale, format_date_label, format_weekday_label, install_i18n_module,
    localize_builtin_widget_meta,
};
pub use log::{HostLogBuffer, install_log_and_noop_io_modules};
pub use market::install_market_module;
pub use net::{SwrNetService, install_net_module, is_ssrf_blocked_ip};
pub use photos::install_photos_module;
pub use storage::{
    BUILTIN_KV_NAMESPACE, WidgetKvStore, decode_kv_filename_stem, encode_kv_filename_stem,
    install_storage_module, instance_namespace_key, namespace_key,
};
pub use telemetry::{
    BatteryDeviceTelemetry, HostTelemetrySnapshot, install_telemetry_modules,
};
pub use translate::{build_web_translate_url, install_translate_module};
pub use weather::install_weather_module;
pub use weather_cities::localize_city_name;
pub use weather_geo::{
    WeatherCityCandidate, detect_current_location_blocking, detect_current_location_for_locale,
    search_weather_cities, search_weather_cities_for_locale, timezone_city_coords,
};

use rune_script::runtime::{VmError, VmResult};
use rune_script::{ContextError, Module};

use crate::host::actions::HostAction;
use crate::host::context::{HostExecSlot, current_exec_ctx};

const MAX_SETTING_VALUE_BYTES: usize = 8192;

/// Installs `::host::config` exposing per-instance persistent settings (`get`, `get_bool`,
/// `get_int`, `set`) synchronized with the unified Widget Settings window.
pub fn install_config_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["config"])?;

    let s_str = exec_slot.clone();
    m.function("get", move |key: &str, default: &str| -> VmResult<String> {
        let val = current_exec_ctx(&s_str)
            .and_then(|host| host.settings.get(key).cloned())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default.to_string());
        VmResult::Ok(val)
    })
    .build()?;

    let s_bool = exec_slot.clone();
    m.function("get_bool", move |key: &str, default: bool| -> VmResult<bool> {
        let parsed = current_exec_ctx(&s_bool)
            .and_then(|host| host.settings.get(key).cloned())
            .and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            })
            .unwrap_or(default);
        VmResult::Ok(parsed)
    })
    .build()?;

    let s_int = exec_slot.clone();
    m.function("get_int", move |key: &str, default: i64| -> VmResult<i64> {
        let parsed = current_exec_ctx(&s_int)
            .and_then(|host| host.settings.get(key).cloned())
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(default);
        VmResult::Ok(parsed)
    })
    .build()?;

    m.function("set", move |key: &str, value: &str| -> VmResult<bool> {
        let Some(host) = current_exec_ctx(&exec_slot) else {
            return VmResult::Ok(false);
        };
        if let Err(err) = host.require_permission("storage.kv") {
            return VmResult::Err(VmError::panic(err));
        }
        let k = key.trim();
        if k.is_empty() || k.len() > 64 || value.len() > MAX_SETTING_VALUE_BYTES {
            return VmResult::Ok(false);
        }
        host.queue_action(HostAction::SetWidgetSetting {
            key: k.to_string(),
            value: value.to_string(),
        });
        VmResult::Ok(true)
    })
    .build()?;

    ctx.install(m)
}

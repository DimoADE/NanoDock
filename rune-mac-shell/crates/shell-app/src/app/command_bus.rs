//! Re-export of the Layer 2 bounded [`AppCommandBus`] owned by `nano-shell-core`.

#[allow(unused_imports)]
pub(crate) use nano_shell_core::command_bus::{
    AppCommandBus, AppCommandSender, CommandBusError, DEFAULT_COMMAND_BUS_CAPACITY, DrainReport,
};

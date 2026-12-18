//! Event-driven foreground menus and independently gated status sampling.
pub(crate) mod ime;
mod lyrics;
mod service;
mod status;

pub(crate) use service::FinderServices;
use super::thread_pool::MtaComGuard;
use crate::state::ShellRuntime;

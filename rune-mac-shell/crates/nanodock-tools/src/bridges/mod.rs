//! Standalone Tier 4 host bridges for all six isolated tools (`files`, `archive`, `sysmon`,
//! `appmgr`, `search`, `shot`).

mod appmgr;
mod archive;
mod capture;
mod dispatch;
mod files;
mod search;
mod shared;
mod sysmon;

pub(crate) use dispatch::run_tool;

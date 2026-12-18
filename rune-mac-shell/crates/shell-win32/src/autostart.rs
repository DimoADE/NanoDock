//! Current-user logon integration. Registration always targets this running executable.
mod elevation;
mod registration;

pub use crate::dock_store::AutostartMode;
pub use elevation::dispatch_helper;
pub use registration::{change, read, set};

//! Read-only foreground menu discovery on an MTA worker.
mod automation;
mod reader;

pub use reader::{MenuEntry, MenuReader};
use reader::Owner;

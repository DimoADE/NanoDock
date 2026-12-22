//! Pure vector SF-Symbols-style `MacIcon` catalog (core, NanoFiles, NanoShot, NanoMonitor,
//! NanoSearch, NanoAppManager, and NanoIsland glyphs) and all 21 official macOS 27 `PointerKind`
//! vector cursors with verbatim native viewBoxes & exact hotspots.

mod catalog;
mod island_icons;
mod pointers;
mod shot_icons;

#[cfg(test)]
mod tests;

pub use catalog::MacIcon;
pub use island_icons::ISLAND_ICONS;
pub use pointers::PointerKind;

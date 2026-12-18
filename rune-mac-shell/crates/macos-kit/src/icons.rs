//! Pure vector SF-Symbols-style `MacIcon` catalog (89 icons: 52 core + 19 NanoFiles + 18
//! NanoShot glyphs) and all 21 official macOS 27 `PointerKind` vector cursors with verbatim
//! native viewBoxes & exact hotspots.

mod catalog;
mod pointers;
mod shot_icons;

#[cfg(test)]
mod tests;

pub use catalog::MacIcon;
pub use pointers::PointerKind;

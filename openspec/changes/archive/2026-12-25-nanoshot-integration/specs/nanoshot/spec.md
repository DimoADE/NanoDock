# Spec: NanoShot Integration Acceptance Criteria

## Functional Requirements
- [x] Multi-monitor freeze capture supporting mixed DPI and negative coordinates, with DXGI/WGC primary path, HDR-to-SDR ACES tone mapping, and GDI BitBlt fallback.
- [x] Four capture modes: Smart Window Snap / Region, Full/Current Screen, Repeat Last Region, and Finish-on-Release fast copy.
- [x] All 15 annotation capabilities implemented non-destructively with `tiny-skia` rasterization, hit-testing/re-editing, and unlimited undo/redo.
- [x] Windows native offline OCR via WinRT `Windows::Media::Ocr::OcrEngine` on MTA thread pool, with language enumeration, user-profile fallback, and missing-language guidance.
- [x] Multi-instance Pin-on-Top floating windows: drag, wheel zoom (25%-400%), Ctrl+wheel opacity, double-click re-edit with original image + annotations, right-click `MacMenu`.
- [x] 20-entry editable disk-backed history (`%LOCALAPPDATA%\rune-mac-shell\shot-history\`) with low-RAM thumbnails (< 2 MB total in memory).
- [x] Clipboard write (`CF_DIBV5` + `PNG`) with exponential backoff retry (<= 5 attempts, < 80 ms) and file export (`PNG`/`JPEG`/`WebP` + naming template + `copy_also_saves`).
- [x] Unified Settings fusion (`NanoShot` group: `ShotGeneral`, `ShotAnnotation`) + 3 global `ShortcutAction` bindings + 4-locale i18n + settings search.
- [x] Native NanoDock ecosystem synergy: `ScreenshotYieldController` explicit internal yield, Control Center screenshot launcher/sheet, and Liquid Glass completion Toast banner.

## Verification Gates
- [x] `cargo gc clippy -p <crate> --tests -- -D warnings` clean for all modified/added crates.
- [x] `cargo gc test -p <crate>` green for all modified/added crates.
- [x] `cargo gc test -p shell-app --test architecture_lints` green (46/46).
- [x] `cargo gc check --workspace` green.
- [x] Light / Dark / Reduce Transparency `--snap` visual verification for NanoShot overlay/toolbar/OCR/history and Settings `NanoShot` pages.

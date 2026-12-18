# Design: NanoShot Architecture & Engineering Budgets

## 1. Dependency Audit (Stage 0)
All dependencies are verified present in `rune-mac-shell/Cargo.lock` with MIT/Apache-2.0 licenses and zero C/C++ build scripts:
- `tiny-skia = "0.12"` (locked `0.12.0`): pure-Rust 2D vector rasterizer for all 15 non-destructive annotation tools.
- `png = "0.18"` (locked `0.18.1`): fast lossless PNG encoding/decoding for clipboard `PNG` format and history persistence.
- `image = { version = "0.25", default-features = false, features = ["png", "jpeg", "webp"] }` (locked `0.25.10`, backed by `zune-jpeg 0.5.15` & `image-webp 0.2.4`): pure-Rust export encoding.
- `windows* = { workspace = true }` (`0.62`): Win32 GDI/DXGI/Clipboard and WinRT `Windows.Media.Ocr`, strictly confined inside `crates/shell-capture`.

## 2. Four-Layer Crate Topology
1. `crates/shell-capture`: Capture (`grab/`), 15-tool non-destructive vector/redaction annotation engine (`annotate/`), WinRT MTA OCR (`ocr/`), 20-entry editable disk-backed history (`history/`), Win32 Clipboard `CF_DIBV5`+`PNG` & file export (`export/`).
2. `crates/macos-kit`: 18 SF-style `MacIcon` glyphs (`16x16` viewBox, `currentColor`) + `macos-kit-studio` `NanoShot` specimen page.
3. `crates/shell-win32`: `NanoShotPreferences` inside `Preferences`, 3 `ShortcutAction` variants, and PMv2 `enumerate_visible_window_rects` for window snapping (zero WinRT).
4. `crates/shell-ui` & `crates/shell-app`: Pure `#![forbid(unsafe_code)]` UI views (`shell-ui/src/shot/`), unified Settings group (`ShotGeneral`, `ShotAnnotation`), Control Center sheet, per-monitor lazy Rune overlay host, Pin-on-Top window pool, `ScreenshotYieldController` explicit internal yield handshake, MTA OCR dispatch, and Toast banner integration.

## 3. Multi-Monitor Coordinate Specification
- Virtual desktop coordinates use signed physical pixels (`i32`) supporting negative-origin secondary displays.
- Every monitor is captured into a `CapturedMonitor { hmonitor, origin_px, size_px, dpi, scale, is_primary, rgba }` preserving exact physical pixels and per-monitor DPI scale.
- Overlay windows are created lazily one-per-monitor (`DisplayDescriptor`) so each window renders at its native DPI with zero cross-DPI blur.
- Cross-monitor selections stitch pixels in virtual physical pixel space (`SelectionRect::crop_virtual_canvas`).

## 4. Non-Destructive Annotation Primitives (15 Tools)
1. Arrow (tapered shaft + sharp head)
2. Freehand (quadratic/Catmull-Rom smooth polyline)
3. Line (Shift-locked 0/45/90 deg)
4. Rectangle (stroke or translucent fill)
5. Ellipse (Shift-locked circle)
6. Step Marker (auto-incrementing numbered badge `1, 2, 3...`, draggable)
7. Text (inline text with optional pill/bubble background)
8. Highlighter (translucent wide marker stroke)
9. Spotlight (dim outside focus rectangle)
10. Mosaic / Pixelate (block-averaged PII redaction)
11. Solid Redact (opaque PII block redaction)
12. Loupe Magnifier (circular magnified callout on screenshot)
13. Selection fine-tuning & crop (1px arrow-key nudging + 8-handle resize)
14. Eyedropper Magnifier (live 16x16 pixel grid + HEX/RGB readout + `C` copy)
15. Infinite Undo / Redo (`Ctrl+Z` / `Ctrl+Y`) and Clear All

## 5. Architecture Lint & Size Budgets
- Every production `.rs` file <= 500 lines (hard lint <= 1,000).
- Every module root (`mod.rs` or `foo.rs` with subdir `foo/`) <= 200 lines and zero `fn`/`impl` blocks.
- Zero `#[allow(clippy::too_many_lines)]`.
- Zero bare `.get()` or `.join()` violations; WinRT async OCR uses `SetCompleted` + `mpsc::channel` on MTA threads.
- All colors in `shell-ui` defined in `shell-ui/src/colors/` (zero inline `srgb_rgba(` in `shot/`).
- Zero `DIP`, `::`, or `<N>px` in `shell-ui/src/i18n/` user-facing copy.

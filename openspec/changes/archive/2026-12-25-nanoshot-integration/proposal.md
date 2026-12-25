# Proposal: NanoShot Native Screenshot & Annotation Integration

## Summary
Integrate a native, pure-Rust screenshot, non-destructive vector annotation, Windows offline OCR, pin-on-top floating image, and 20-entry editable history engine (**NanoShot**) into NanoDock.

## Goals
1. Create a decoupled `crates/shell-capture` engine with zero UI framework coupling, using workspace-aligned `windows*` (0.62) and pure-Rust `tiny-skia` / `png` / `image` (already present in `Cargo.lock`, zero C/C++ deps, MIT/Apache-2.0 compatible).
2. Reconstruct all user-facing surfaces in `crates/shell-ui/src/shot/` using `Rune` + `macos-kit` Liquid Glass tokens under `#![forbid(unsafe_code)]`, with ~18 new SF-style vector icons in `macos-kit`.
3. Fuse all NanoShot settings and 3 global shortcuts (`CaptureRegion`, `CaptureFullScreen`, `CaptureRepeatLast`) into NanoDock's unified Settings window (`NanoShot` navigation group: `ShotGeneral` and `ShotAnnotation`) with 4-locale i18n (`zh-CN`, `zh-TW`, `zh-HK`, `en-US`).
4. Integrate per-monitor DPI-accurate lazy fullscreen overlay windows, multi-instance Pin-on-Top window pool, `ScreenshotYieldController` explicit internal handshake, Control Center screenshot launcher/sheet, and Liquid Glass completion Toast banners in `crates/shell-app`.

## Non-Goals
- No independent `winit` event loop, tray icon, standalone settings window, Linux X11/Wayland backend, or self-updater.
- No WinRT dependency leakage into `shell-win32`.

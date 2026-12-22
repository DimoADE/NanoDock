# Proposal: NanoIsland Built-in Dynamic Island Integration

## Why

Users on Windows desktop shells appreciate an ambient, interactive capsule surface ("Dynamic Island") that surfaces live media + lyrics, timers, telemetry, system HUD notifications, and quick widgets with fluid spring motion, four-edge docking, auto-hide edge strips, and detachable floating islands with liquid-bridge merging.

Delivering this capability natively inside NanoDock — as **NanoIsland** — eliminates external WebView2/Electron memory bloat, avoids third-party Lua/native DLL security and license risks, and unifies appearance, settings, shortcuts, accessibility (Reduce Transparency / Reduce Motion), and sandboxed plugins (`shell-widgets`) under NanoDock's single pure-Rust architecture.

## What Changes

1. **100% Clean-Room Native Rust Architecture**: Zero code/asset copying from external closed/unclear-license island apps; zero WebView2, Lua, or arbitrary `.dll` plugins.
2. **GPU Liquid Bridge Shader (`macos-optical`)**: Add `LiquidBridgeSpec` (`MARK_LIQUID_BRIDGE`) with 2D Smooth-Min Metaball SDF (`smin_quad`) + Liquid Glass refraction/highlight, Obsidian OLED mode, Reduce Transparency fallback, precompiled DXBC + BLAKE3 hash verification, and CPU reference `eval_liquid_bridge_sdf`.
3. **Unified Sandboxed Plugin IR & Built-ins (`shell-widget-ir` & `shell-widgets`)**: Extend `WidgetSize` with `IslandCompact`, `IslandExpanded`, `IslandVertical`, `IslandDetached` (100% backwards compatible), upgrade 4 flagship built-in `.rn` scripts (`desk_hub`, `focus_pomodoro`, `weather_air`, `system_pulse`) with Island views, and add `supports_island()` filtering to Workshop/Gallery.
4. **Pure Declarative Island UI & State Machine (`shell-ui` & `macos-kit`)**: Add 8 vector `MacIcon` glyphs, `shell-ui::island` state machine (`HiddenEdge -> Compact -> Expanded -> DraggingDetach -> BridgingMerge`), strict `0 fps` idle poll (`nano_island_poll`), horizontal/vertical capsule, expanded activity card, detached floating card, and liquid bridge layer.
5. **Non-Rectangular Click-Through Surface & Four-Edge Snap (`shell-compositor`)**: Add `island_surface` (`layered = false` `HostBackdrop`, `WM_NCHITTEST` `HTTRANSPARENT` passthrough outside capsule rects, `topmost_zorder` & screenshot yield integration, physical-pixel multi-DPI placement & bridge canvas computation).
6. **Zero-Standalone Settings & 4-Locale i18n (`shell-win32`, `shell-ui`, `shell-app`)**: Add `NanoIslandPreferences` + `DetachedIslandSlot` + `ShortcutAction::ToggleIsland`, append `PAGE_ISLAND_GENERAL` & `PAGE_ISLAND_MODULES` under `NanoIsland` nav group, live `preview_slider` scaling, full 4-locale i18n, and Settings Search indexing.
7. **Lazy Host Window Pool & Desktop Shell Cooperation (`shell-app` & `macos-kit-studio`)**: Zero-overhead lazy creation when disabled, zero-redundancy data subscription (`last_media_playback`, `lyrics.rs`, `throughput.rs`, `shell-widgets`, system HUD), cross-window liquid bridge canvas handoff with 64/80 DIP hysteresis, menubar center clearance, Dock edge avoidance, fullscreen/presentation & `ScreenshotYieldController` hiding, monitor disconnect clamping, and `--snap` + `macos-kit-studio` specimens.

## Non-Goals

- No WebView2, Tauri, Electron, Lua VM, or arbitrary third-party native DLL loading.
- No standalone settings window, separate config file, or duplicate tray icon.
- No hardcoded site-specific check-in scripts or global mouse text-selection hooks.

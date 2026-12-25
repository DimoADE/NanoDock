# Tasks: NanoIsland Integration

## Stage 0 — OpenSpec & Gate Hygiene
- [x] Author `proposal.md`, `design.md`, and `tasks.md` under `openspec/changes/nanoisland-integration/`
- [x] Add `docs/nanoisland-integration-plan.md` to `agents_md.rs` integration-plan exclusion list

## Stage 1 — Shaders, Plugin IR, Icons & Preferences (Parallel Wave 1)
- [x] `macos-optical`: Implement `LiquidBridgeSpec`, `LiquidBridgeUniform`, `MARK_LIQUID_BRIDGE`, `liquid_bridge.wgsl`, CPU `eval_liquid_bridge_sdf`, regenerate DXBC & BLAKE3 hash, add `tests_liquid_bridge.rs`
- [x] `shell-widget-ir`: Add `WidgetSize::{IslandCompact, IslandExpanded, IslandVertical, IslandDetached}`, `is_island()`, `WidgetManifest::supports_island()`, and Island `SfSymbol` glyphs
- [x] `shell-widgets`: Upgrade `desk_hub.rn`, `focus_pomodoro.rn`, `weather_air.rn`, `system_pulse.rn` with Island layout branches + Workshop `supports_island()` filter
- [x] `macos-kit`: Add 8 vector `MacIcon` glyphs (`ISLAND_PILL`, `DETACH_FLOAT`, `MERGE_BACK`, `WAVEFORM_MUSIC`, `TIMER_RING`, `LYRICS_QUOTE`, `SPEED_ARROW_UP_DOWN`, `STORE_BAG`)
- [x] `shell-compositor`: Add `island_surface/` (`configure_island_overlay_window` `layered = false`, `IslandSurfaceController`, `WM_NCHITTEST` passthrough, four-edge snap & physical-px bridge canvas geometry, `topmost_zorder`)
- [x] `shell-win32`: Add `dock_store/island_preferences.rs` (`NanoIslandPreferences`, `DetachedIslandSlot`, monitor clamping) and `ShortcutAction::ToggleIsland`

## Stage 2 — Declarative Island UI, Settings & 4-Locale i18n (Wave 2)
- [x] `shell-ui`: Add color tokens in `colors/island.rs` and spring constants in `motion.rs`
- [x] `shell-ui`: Implement `src/island/` (`mod.rs`, `copy.rs`, `model.rs`, `state.rs`, `capsule.rs`, `expanded.rs`, `expanded_media.rs`, `detached.rs`, `bridge_layer.rs`, `tests.rs`)
- [x] `shell-ui`: Append `PAGE_ISLAND_GENERAL` & `PAGE_ISLAND_MODULES`, `NanoIsland` nav group, Settings Search, 4-locale i18n (`settings_island.rs` + runtime strings), and Gallery/Workshop `island_only` filter

## Stage 3 — Host Window Pool, All-Shell Cooperation & Studio Specimen (Wave 3)
- [x] `shell-app`: Implement `settings_window/island_pages.rs` + live `preview_slider` scaling + hot-sync preferences
- [x] `shell-app`: Implement `island_window/` (lazy main island + detached pool, cross-window bridge handoff, zero-redundancy media/lyrics/network/HUD/widget data bridge, menubar/Dock/fullscreen/screenshot cooperation, `ToggleIsland` hotkey, `--snap` scenes)
- [x] `macos-kit-studio`: Add `NanoIsland` specimen with live bridge slider & 4-mode preview

## Stage 4 — QA, Performance Tuning, Snapshots & Full Gates
- [x] Code review & performance audit (0-fps idle, 30 Hz steady ambient waveform pacing, disabled overhead = 0, bridge VRAM contraction, multi-DPI safety, Obsidian contrast & dragged pill label polish)
- [x] Run `cargo gc clippy -p <crate> --tests -- -D warnings` and `cargo gc test -p <crate>` for every modified crate
- [x] Run `cargo gc test -p shell-app --test architecture_lints` and `cargo gc check --workspace`
- [x] Capture and visually inspect `--snap` outputs (Light, Dark, Reduce Transparency, Obsidian OLED) for NanoIsland states and Settings pages

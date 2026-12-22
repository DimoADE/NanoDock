# Design: NanoIsland Integration Architecture

## 1. Crate Layering & Dependency Topology

All changes strictly obey `cargo gc test -p shell-app --test architecture_lints`:

| Layer | Crate / Module | Constraints | Responsibility |
| :--- | :--- | :--- | :--- |
| Optical Shaders | `crates/macos-optical` | Zero windowing deps, WGSL + DXBC precompiled + BLAKE3 hash | `LiquidBridgeSpec`, `LiquidBridgeUniform`, `MARK_LIQUID_BRIDGE = 0xFF27_0007`, `liquid_bridge.wgsl`, `eval_liquid_bridge_sdf` |
| Plugin IR & Sandbox | `crates/shell-widget-ir`, `crates/shell-widgets` | `#![forbid(unsafe_code)]`, zero `windows*`, 250k ops / 4 MiB | `WidgetSize::Island{Compact,Expanded,Vertical,Detached}`, `WidgetManifest::supports_island()`, 4 built-in `.rn` Island views, Workshop island filter |
| Icons & Studio | `crates/macos-kit`, `crates/macos-kit-studio` | `#![forbid(unsafe_code)]`, zero `windows*` | 8 vector `MacIcon` glyphs; `NanoIsland` Studio specimen with bridge slider & 4 visual modes |
| Declarative UI | `crates/shell-ui/src/island/` | `#![forbid(unsafe_code)]`, zero `windows*`, Gate 20 (zero inline `srgb_rgba`/`Spring::new`) | `NanoIslandState`, `nano_island_poll` (0 fps idle), `capsule`, `expanded`, `detached`, `bridge_layer`, Settings pages 31–32, 4-locale i18n |
| Preferences & Shortcuts | `crates/shell-win32/src/dock_store/` | `windows* = { workspace = true }` | `island_preferences.rs` (`NanoIslandPreferences`, `DetachedIslandSlot`), `ShortcutAction::ToggleIsland` |
| Window Compositing | `crates/shell-compositor/src/island_surface/` | `layered = false` for `HostBackdrop` (Gate 17) | `configure_island_overlay_window`, `IslandSurfaceController`, `WM_NCHITTEST` passthrough, physical-px snap & bridge canvas geometry, `topmost_zorder` |
| Host Orchestration | `crates/shell-app/src/island_window/` | Lazy `.windowless().release_gpu_when_closed()` | Main island + detached window pool, cross-window bridge handoff, zero-redundancy data bridge, menubar/Dock/fullscreen/screenshot cooperation, `--snap` scenes |

## 2. Liquid Bridge SDF Mathematical Contract (`macos-optical`)

- Inputs (physical pixels relative to surface origin):
  - `rect_a_px: [x, y, w, h]` (main capsule), corner radius `r_a_px`
  - `rect_b_px: [x, y, w, h]` (dragging floating pill), corner radius `r_b_px`
  - `smooth_k_px: f32` (quadratic polynomial smooth-min radius in physical pixels)
- Distance field:
  - `d_a = sd_rounded(p - center_a, half_a, r_a)`
  - `d_b = sd_rounded(p - center_b, half_b, r_b)`
  - When `smooth_k_px <= 1e-4`: `d = min(d_a, d_b)` (exact degeneration to union of two independent pills, zero distortion).
  - When `smooth_k_px > 1e-4`:
    - `h = max(k - abs(d_a - d_b), 0.0) / k`
    - `d = min(d_a, d_b) - h * h * k * 0.25`
- Hysteresis & Accessibility:
  - Activate bridge when edge-to-edge gap `d_dip <= 64.0` (`bridge_t = smoothstep(64.0, 0.0, d_dip)`).
  - Release bridge back to standalone floating window when `d_dip > 80.0` (16 DIP hysteresis prevents thrashing).
  - `Reduce Motion`: skip SDF deformation (`smooth_k = 0`), perform `<= 80 ms` pure opacity crossfade.
  - `Reduce Transparency`: render solid matte SDF fill + crisp hairline stroke, skip backdrop refraction/blur.
  - `Obsidian OLED`: deep ink fill with subtle luminous specular rim highlight.

## 3. Desktop Shell Spatial Anti-Collision Protocol

1. **Mode A — Top Menubar Fusion (`dock_mode = 0`, default)**:
   - Centered inside the primary/cursor monitor's 28 DIP menubar clear span between live left app menu bounds and right tray cluster bounds.
   - Compact pill width is clamped to `center_gap_dip` (gracefully truncating secondary segments); expanded card drops smoothly below menubar without stealing menubar clicks.
2. **Mode B — Floating Below Menubar (`dock_mode = 1`)**:
   - Positioned at `y = menubar_h + 8 DIP` (or `6 DIP` when menubar hidden), supporting Left / Center / Right alignment.
3. **Mode C — Left / Right / Bottom Edge Dock (`dock_mode = 2 | 3 | 4`)**:
   - Detects `DockEdge` overlap and offsets away from Dock bounds if sharing an edge.
   - Left/Right edges automatically switch to `IslandVertical` (`38 DIP` compact width) and dispatch `WidgetSize::IslandVertical` to mounted plugins.

## 4. Zero-Idle Performance & Multi-DPI Invariants

- **Disabled Overhead = 0**: `preferences.island.enabled == false` creates no HWND, no DComp/wgpu surface, no media/lyrics/network/widget island subscriptions.
- **Idle = 0 fps**: `nano_island_poll` returns `false` with no `tx.wake_*` whenever all springs are settled, no active waveform/auto-hide timer is pending, and no bridge drag is in flight. Auto-hide uses exact `tx.wake_at(deadline)`.
- **On-Demand Bridge Canvas**: Normal operation allocates compact tightly-fitted surfaces; only during active same-monitor `< 64 DIP` proximity drag does the host temporarily expand the main island transparent bridge canvas to enclose both pills, hiding the detached window; releasing or dragging `> 80 DIP` shrinks back immediately.
- **Mixed-DPI Guard**: Proximity & bridge rect computation executes in unified physical pixels and activates only when the dragged cursor is inside the main island's monitor bounds.
- **Monitor Disconnect Recovery**: `clamp_detached_slots_to_monitors()` clamps out-of-bounds detached islands back onto visible work areas on startup and monitor topology change.

## 5. Architecture Lint & Size Budget

- Every new production `.rs` file `<= 600` lines (strict cap `1,000`), every function `<= 150` lines (zero `#[allow(clippy::too_many_lines)]`).
- Every module root (`mod.rs` / `foo.rs` with sibling directory) `<= 200` lines with zero `fn` bodies or `impl` blocks.
- Zero `srgb_rgba(` or `Spring::new(` literals inside `shell-ui/src/island/` (all defined in `colors.rs` & `motion.rs`).
- Zero `DIP`, `px`, or `::` inside `shell-ui/src/i18n/` user-facing copy.
- Precompiled `.dxbc` + BLAKE3 hash regenerated via `cargo gc run -p macos-optical --example regen_optical_dxbc`.

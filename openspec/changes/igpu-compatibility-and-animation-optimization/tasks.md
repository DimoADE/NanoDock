# Tasks: 核显兼容性、防黑屏、台前调度仲裁与动画性能优化

## Wave 0: OpenSpec 规划与契约冻结（Coordinator）
- [x] T0.1 调研三大问题全链路代码根因，确认架构红线（`architecture_lints` / `size_budget` / `dxbc` 预编译机制）
- [x] T0.2 编写 OpenSpec 文档：`proposal.md`、`design.md`、`tasks.md` 及 3 份领域 `specs/*/spec.md`

## Wave 1: 四路无冲突并行实施（4 Agents 并行）

### W1-A: `crates/macos-optical` 核显分级、防黑 Shader 与金字塔缓存（Agent A）
- [x] T1A.1 引入 `OpticalQualityTier`（`Full` / `IntegratedGpu`）自动识别与环境变量覆盖，核显下金字塔自动采用 `Rgba8Unorm` 与适度级数上限
- [x] T1A.2 修复 `liquid_glass.wgsl`：全 0/低 alpha 失效桌面透镜纹理在 `has_tinted_body` 下不再强制输出 `alpha = 1.0` 纯黑块；新增 `OPTICAL_FLAG_LOW_COST_IGPU (16384u)` 轻量化折射分支（12-tap → 3-tap，8-tap → 1-tap）
- [x] T1A.3 修复 `pyramid.rs`：金字塔新建纹理执行首次 `LoadOp::Clear` 防止老核显 NaN 传染变黑；优化 `ensure_pyramid` 高水位分配与 `pass_prepare.rs` 包络包含式缓存复用（暴露 `set_lens_cache_footprint` / `has_live_lens_frame` / `quality_tier`）
- [x] T1A.4 运行 `cargo gc run -p macos-optical --example regen_optical_dxbc` 更新预编译 DXBC 与 BLAKE3 hash，并通过 `macos-optical` clippy 与单测

### W1-B: `crates/shell-compositor` 双槽去冲突、Win10 降级与动效减负（Agent B）
- [x] T1B.1 `window_style.rs`：`configure_popover_window` 默认剥离 `WS_EX_LAYERED`（与 MenuBar/Spotlight 对齐）；新增 `set_popover_click_through_layered` 仅在被动 Tooltip 模式启用 `WS_EX_LAYERED | WS_EX_TRANSPARENT`
- [x] T1B.2 `backdrop_dcomp/` & `backdrop.rs`：新增 `is_host_backdrop_supported()`，Win10 或挂载失败时不挂载失效 `CreateHostBackdropBrush` 黑底视觉树；修复 `SaturationColorMatrixEffect::GetNamedPropertyMapping` 复制粘贴错误
- [x] T1B.3 `backdrop_dcomp/controller.rs`、`island_surface/controller.rs`、`layered_input_mask.rs`：新增 `set_animating(bool)` 支持，动画期跳过每帧 CPU D2D Squircle 路径重建（改用 `RoundedRectangleGeometry`）并避免每帧 `CreateDIBSection + UpdateLayeredWindow`
- [x] T1B.4 通过 `shell-compositor` clippy 与单测

### W1-C: `crates/shell-ui` Tooltip 去重、动画热路径与 FSM 护栏（Agent C）
- [x] T1C.1 `dock.rs`：将 `dock-tooltip-capsule` 从 `InWindowBlur` + `.liquid_glass(...)` 重构为轻量高质感原生半透明胶囊（零 RenderPass Split、零第二套金字塔），保持亮色/暗色/Reduce Transparency 三态一致
- [x] T1C.2 `surface_material.rs` & `popover/control_center.rs`：为 `GlobalSurfaceStyle` 新增 `low_cost_igpu` 与 `host_backdrop_unavailable` 安全降级支持；核显模式下关闭滑块 `InWindowBlur` 放大镜
- [x] T1C.3 `popover/model/state.rs` & `popover/render.rs` & `island/motion.rs`：优化 Window Fan / Stack Editor 与 NanoIsland 纯动画步进路径，在不破坏用户现有 NanoIsland 修改的前提下尽量走 `tx.live_only()` 减少整树重建
- [x] T1C.4 `stage_manager/fsm_types.rs` & `fsm_ops.rs`：放宽核显低帧率下的焦点回声护栏防止飞行被打断；通过 `shell-ui` clippy 与单测

### W1-D: `crates/shell-app/src/os_services/{live_window_capture,stage_manager}` 稳定性改造（Agent D）
- [x] T1D.1 `live_window_capture/d3d11.rs`：为 `SharedD3d11Device` 记录并校验 `adapter_luid`，启动竞态或切卡时自动重建匹配 Rune D3D12
- [x] T1D.2 `live_window_capture/dock/{composite,crop}.rs` & `readback.rs`：复用常驻 Staging 纹理消除每次 `CreateTexture2D` stall；本地核显增加首帧/全 0 空帧保护，防止全黑帧推送至 `NativeSurface`
- [x] T1D.3 `stage_manager/service.rs` & `service_render.rs`：新增 `is_enabled_and_should_handle_minimize`、`is_enabled_and_hides_from_dock_minimized`、`request_minimize_window`；将 `owned_popups` 纳入托管快照；修正 `animating` 在消费事件前采样导致的 `dt` 异常
- [x] T1D.4 `stage_manager/{flight_wnd,overlay_scene,wgc_capture,service_events,flight_ctrl}.rs`：飞行 SwapChain 改为 8 秒空闲延迟收缩；为 `StageGpuShared` 增加 `GetDeviceRemovedReason` 设备丢失重建与补齐 `StageContextLockGuard`；优化 VBlank 节拍与核显安全的 hide/hold/超时阈值

## Wave 2: `crates/shell-app` 跨模块集成与联调（Agent E）
- [x] T2.1 统一最小化仲裁串联：`popovers/callbacks/menu_actions.rs`（`"win:minimize"`）、`main/post_frame0_bootstrap.rs`（`GenieMinimizeHook`）、`state/dock/{stacks,minimized}.rs`（过滤被台前调度托管的最小化磁贴）、`app/dock_compositor/actions.rs` & `popovers/window_fan.rs`（路由优先级与恢复联动）
- [x] T2.2 Dock 防双重模糊与包络缓存接入：`app/dock_compositor/state.rs` 在桌面透镜健康出帧时隐藏底层 `HostBackdrop`，并传递最大放大包络给 `OpticalCompositor`
- [x] T2.3 Popover/右键菜单防黑屏串联：`popovers/controller/presentation.rs` 按需切换 `set_popover_click_through_layered`，并在 `HostBackdrop` 不可用或核显模式下同步 `GlobalSurfaceStyle` 与抑制 `CenterMist` 叠算
- [x] T2.4 NanoIsland 宿主层减负：`island_window/{host,placement}.rs` 避免动画每帧 clone `module_hub`/`last_media`，并向 `IslandSurfaceController` 同步 `set_animating`
- [x] T2.5 启动 GPU 与光学档位诊断日志接入（打印适配器、DeviceType、OpticalQualityTier、HostBackdrop 状态）

## Wave 3: 汇总检查、二次优化与全量验证（Coordinator）
- [x] T3.1 全面审查各 Agent 改动，修复 `window_fan.rs` Gate 25 语义标注位置，并将桌面小组件（`DesktopWidgets`）与 `AppsLauncher`/`VolumeHUD` 一并接入 `TrackedOpticalCompositor`、桌面透镜防双重模糊及无 `HostBackdrop` 安全降级闭环
- [x] T3.2 执行所有受影响 crate 的 `cargo gc clippy -p <crate> --tests -- -D warnings` 与 `cargo gc test -p <crate>`
- [x] T3.3 执行 `cargo gc check --workspace` 与 `cargo gc test -p shell-app --test architecture_lints`（46/46 全部通过）
- [x] T3.4 执行界面 `--snap` 离线快照检查亮色、暗色与 Reduce Transparency 三种状态（含 `NANODOCK_OPTICAL_TIER=igpu` 与 `NANODOCK_DISABLE_HOST_BACKDROP=1`），确认渲染质量并更新本文档勾选状态

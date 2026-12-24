# Design: 核显兼容性、防黑屏、台前调度仲裁与动画性能优化方案

## 1. 问题根因与系统架构设计

### 1.1 液态玻璃与右键菜单变黑（`igpu-glass-reliability`）
1. **双槽 DirectComposition 冲突消除（`shell-compositor`）**：
   - `MenuBar` 与 `Spotlight` 已证明在 `WS_EX_NOREDIRECTIONBITMAP` + `HostBackdrop(isTopmost=false)` 窗口上叠加 `WS_EX_LAYERED` + `SetLayeredWindowAttributes(..., 255, LWA_ALPHA)` 会引发 DWM 合成损坏导致黑底。
   - **方案**：`configure_popover_window` 默认改用 `layered = false`（与 MenuBar/Spotlight 对齐）；仅在被动 Tooltip 点击穿透模式（`click_through = true`）下按需开启 `WS_EX_LAYERED | WS_EX_TRANSPARENT`，恢复交互式右键菜单/弹窗时立即剥离 `WS_EX_LAYERED`（并避免调用 `SetLayeredWindowAttributes` 破坏双槽）。
   - 修复 `backdrop.rs` 中 `SaturationColorMatrixEffect::GetNamedPropertyMapping` 的属性名复制错误（保留 `D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT`）。
   - 在 `HostBackdropController` 中显式检测 `is_win11_or_newer()`（Build >= 22000）与挂载健康状态：Win10 或挂载失败时不挂失效 `CreateHostBackdropBrush`，暴露 `is_host_backdrop_usable()` 供 UI 层平滑切换为高不透明度安全磨砂基底。
2. **D3D11/D3D12 跨 API 同步与空帧保护（`shell-app/os_services/live_window_capture`）**：
   - `SharedD3d11Device` 记录创建时的 `adapter_luid: Option<u64>`；每次获取时核对 `rune::native_surface::windows::adapter_luid()`，若从 `None` 变为 `Some(luid)` 或 LUID 变化，立即重建 D3D11 设备确保与 Rune DX12 100% 同卡。
   - 将全黑/全透明帧校验从仅限 RDP 扩展至本地核显首帧/异常帧路径（使用复用常驻 Staging 纹理做低开销采样检查），绝不向 `NativeSurface` 推送全 0 纹理；若捕获失败或为空，保留壁纸合成或上一有效帧。
3. **Shader 零背景兜底与金字塔首次清零（`macos-optical`）**：
   - `liquid_glass.wgsl`：在 `desktop && has_tinted_body` 路径下，不再无条件把 `frost.a` 写成 `1.0`；当采样得到的 `frost.a` 低于有效阈值（表示空/失效纹理）时，用安全基底色混合并按实际 `base_fill0` / 安全不透明度输出，避免生成完全不透明黑块盖死底层。
   - `pyramid.rs`：每次新分配金字塔纹理时记录 `needs_initial_clear = true`，首帧使用 `LoadOp::Clear(TRANSPARENT)` 清除整张纹理，后续帧再沿用 `LoadOp::Load` + scissor，彻底消除老核显未清零堆内存的 NaN/Inf 传染变黑。
   - 任何 WGSL 变更后必须执行 `cargo gc run -p macos-optical --example regen_optical_dxbc` 更新预编译 DXBC 与 `dxbc_hash.rs`。

### 1.2 台前调度动画异常与“同时最小化到 Dock 和台前调度”（`stage-manager-minimize-arbitration`）
1. **统一最小化仲裁（彻底杜绝双飞动画与重复磁贴）**：
   - `StageManagerHandle` 新增 `is_enabled_and_should_handle_minimize(hwnd: isize) -> bool`：当台前调度启用且目标窗口不是壳窗口/排除窗口时，即便 `T4` 线程的 `managed_hwnds` 快照尚未完成本帧发布，也立即可靠接管最小化，并在 `publish_sidebar_app_keys` 中包含 `owned_popups`。
   - MenuBar `"win:minimize"`（`popovers/callbacks/menu_actions.rs`）：先查台前调度仲裁，若接管则委托台前调度收起/最小化，跳过 Dock Genie。
   - `GenieMinimizeHook`（`main/post_frame0_bootstrap.rs`）：改用 `is_enabled_and_should_handle_minimize(trigger.hwnd)` 拦截，并将预捕获快照递交给台前调度。
   - Dock 最小化磁贴区（`state/dock/stacks.rs` + `minimized.rs`）：台前调度启用时过滤掉所有被台前调度托管的 `IsIconic` 窗口，杜绝窗口同时出现在侧边栏与 Dock 最小化区；同时修复 `window_fan.rs` 与 `dock_compositor/actions.rs` 的点击路由与优先级。
2. **核显下台前调度动画稳定性改造（`shell-app/os_services/stage_manager` + `shell-ui/src/stage_manager`）**：
   - **消除全屏 SwapChain 抖动**：`StageFlightCanvasWindow::hide()` 不再立即 `Flush()` + `ResizeBuffers(1, 1)`，改用 8 秒空闲延迟收缩机制（`shrink_if_idle`），连续切换窗口时零重建。
   - **消除热路径同步 Stall**：`live_window_capture/readback.rs` 复用常驻小型 Staging 纹理；补齐 `StageContextLockGuard` 避免与 Genie 竞争共享 D3D11 上下文。
   - **VBlank 对齐与帧调度**：飞行期间替代无节制的 `8ms + Present(0, 0)`，结合 `DwmFlush` / 显示器节拍限流，避免核显命令队列积压；修正 `animating` 在消费事件前采样导致首帧 `dt` 异常的问题。
   - **核显安全时序与回声护栏**：`drain_pending_cloaks_after_frame0` 改为确保 Frame 0 至少经过完整一帧呈现（>= 32ms 保底）；放宽 `NON_PREWARMABLE_HOLD_MAX_MS` 至 `650ms`，`hold_frames_after_commit` 改基于时间保底（>= 32ms）；适度放宽 `fsm_types.rs` 回声护栏避免低帧率打断飞行。
   - **Device Lost 自愈**：为 `StageGpuShared` 增加 `GetDeviceRemovedReason()` 检查与重建恢复，杜绝核显 TDR 后永久黑框。

### 1.3 动画异常卡顿与核显自适应性能档位（`animation-igpu-performance`）
1. **核显自动识别与光学分级（`macos-optical`）**：
   - 新增 `OpticalQualityTier`：`Full`（独显默认）与 `IntegratedGpu`（自动检测 `wgpu::DeviceType::IntegratedGpu | Cpu | VirtualGpu`，支持 `NANODOCK_OPTICAL_TIER=full|igpu` 覆盖与运行时查询）。
   - `IntegratedGpu` 档位下：
     - 模糊金字塔纹理格式由 `Rgba16Float`（8 B/px）降为 **`Rgba8Unorm`（4 B/px，显存带宽减半）**，并限制最大有效模糊级数；
     - `liquid_glass.wgsl` 通过 `flags` 新增 `OPTICAL_FLAG_LOW_COST_IGPU (16384u)`：弯曲边缘 `mist_lens` 12-tap 折射降为 3-tap 单采样色散，`filtered_lip` 8-tap 降为单采样，显著降低核显寄存器压力与 ALU 耗时。
2. **消除 Dock 悬停“三重模糊 + 每帧重建 + RenderPass Split”**：
   - `shell-ui/src/dock.rs`：`dock-tooltip-capsule` 移除 `InWindowBlur` + `.liquid_glass(...)`，改用轻量原生高质感半透明胶囊（零 RenderPass Split、零第二套金字塔），兼顾亮色/暗色/Reduce Transparency 三态视觉品质。
   - `macos-optical/src/compositor/pass_prepare.rs` + `pyramid.rs`：支持金字塔高水位预留分配与包含式区域缓存命中（`bounds` 位于已模糊覆盖的 `lens_region` 内且 `sigma`/WGC 纹理未变时直接复用），配合 `dock_compositor/state.rs` 传入最大放大包络区域，实现 Dock 悬停放大期间 **0 次重模糊、0 次金字塔重建**。
   - `dock_compositor/state.rs`：当 `OpticalCompositor` 外部桌面透镜已健康出帧时隐藏同区域底层 `HostBackdropController`，彻底消除 DWM + Optical 双重模糊叠加；透镜不可用时自动恢复底层模糊。
3. **优化 NanoIsland、Window Fan、Stack Editor 与 Control Center 动画热路径**：
   - `shell-ui/src/island/motion.rs`：在不影响现有 NanoIsland 功能的前提下，将纯连续动画步进与结构变更解耦，纯动画帧走 `tx.live_only()`。
   - `shell-compositor/src/layered_input_mask.rs` & `island_surface/controller.rs` & `backdrop_dcomp/controller.rs`：新增 `animating` 标志，动画期跳过每帧全画布 `CreateDIBSection + UpdateLayeredWindow`（改按包围盒/静止后更新），并将每帧 CPU D2D Squircle 路径重剖分降为动画期 `RoundedRectangleGeometry`、静止后恢复精确 Squircle。
   - `shell-app/src/island_window/placement.rs`：缓存或轻量计算展开胶囊矩形，避免动画期每帧构造临时 `NanoIslandState` 克隆整个 `module_hub` 与 `last_media`。
   - `shell-ui/src/popover/model/state.rs` & `render.rs`：Window Fan 与 Stack Editor 纯弹簧帧尽量走 `live_only` 路径，减少整树重建；核显模式下 Control Center 跳过滑块 `InWindowBlur` 放大镜并弱化 `CenterMist` 大屏重叠开销。

---

## 2. 拓扑化任务拆分（DAG 与文件所有权隔离）

为保证多 Agent 高效并行且零合并冲突，所有任务按依赖关系拆分为 **4 个拓扑波次（Wave 0 → Wave 3）**：

```mermaid
flowchart TD
    W0["Wave 0: OpenSpec 方案与规格冻结 (Coordinator)"]
    W1A["Wave 1-A: macos-optical 核显分级、防黑 Shader 与金字塔缓存 (Agent A)"]
    W1B["Wave 1-B: shell-compositor 双槽去冲突、Win10 降级与动效减负 (Agent B)"]
    W1C["Wave 1-C: shell-ui Dock Tooltip 去重、Island/Popover 动效与 FSM 护栏 (Agent C)"]
    W1D["Wave 1-D: shell-app/os_services WGC LUID/空帧与 Stage Manager 稳定性 (Agent D)"]
    W2["Wave 2: shell-app 跨模块集成、最小化仲裁与 Dock/Popover/Island 联调 (Agent E)"]
    W3["Wave 3: 主控汇总审查、二次优化、全量 Clippy/Test/ArchLint 与三态 --snap 验证 (Coordinator)"]

    W0 --> W1A
    W0 --> W1B
    W0 --> W1C
    W0 --> W1D
    W1A --> W2
    W1B --> W2
    W1C --> W2
    W1D --> W2
    W2 --> W3
```

### 严格文件所有权矩阵（Wave 1 零交叉）
| 任务 | 独占目录 / 文件边界 | 禁止触碰 |
|---|---|---|
| **W1-A (`macos-optical`)** | `crates/macos-optical/**` | 其他所有 crate |
| **W1-B (`shell-compositor`)** | `crates/shell-compositor/**` | 其他所有 crate |
| **W1-C (`shell-ui`)** | `crates/shell-ui/**` | 其他所有 crate |
| **W1-D (`os_services`)** | `crates/shell-app/src/os_services/stage_manager/**`, `crates/shell-app/src/os_services/live_window_capture/**` | `shell-app` 其他目录及其他 crate |
| **W2 (`shell-app` 集成)** | `crates/shell-app/src/{app,main,popovers,state,island_window}/**` | 等 Wave 1 全部结束后执行 |

### 跨模块接口契约（Wave 1 → Wave 2 提前冻结）
1. `macos_optical`:
   - `pub enum OpticalQualityTier { Full, IntegratedGpu }`
   - `pub fn detect_quality_tier(device: &wgpu::Device) -> OpticalQualityTier`
   - `OpticalCompositor::set_lens_cache_footprint(&mut self, rect_px: Option<[f32; 4]>)`
   - `OpticalCompositor::has_live_lens_frame(&self) -> bool`
   - `OpticalCompositor::quality_tier(&self) -> Option<OpticalQualityTier>`
   - `LiquidGlassSpec` / flags 新增 `OPTICAL_FLAG_LOW_COST_IGPU`（`16384u`，由 `macos-optical` 依据 `OpticalQualityTier::IntegratedGpu` 自动注入，不破坏现有外部调用签名！）
2. `shell_compositor`:
   - `pub fn is_host_backdrop_supported() -> bool`（Win11 Build >= 22000 且未禁用）
   - `configure_popover_window(hwnd)` 默认剥离 `WS_EX_LAYERED`；提供 `set_popover_click_through_layered(hwnd, enabled: bool)` 供被动 Tooltip 按需切换
   - `HostBackdropController::set_animating(&mut self, animating: bool)`（动画期跳过 CPU D2D Squircle 路径重剖分）
   - `IslandSurfaceController::set_animating(&mut self, animating: bool)`（动画期避免每帧 `CreateDIBSection + UpdateLayeredWindow`）
3. `shell_ui`:
   - `GlobalSurfaceStyle` 新增 `pub low_cost_igpu: bool`（默认 `false`，`#[serde(default)]`）与 `pub host_backdrop_unavailable: bool`（默认 `false`，`#[serde(default)]`）或通过方法设置，确保兼容已有序列化配置。
   - `dock-tooltip-capsule` 无外部签名变化。
4. `shell_app::os_services::stage_manager`:
   - `StageManagerHandle::is_enabled_and_should_handle_minimize(&self, hwnd: isize) -> bool`
   - `StageManagerHandle::is_enabled_and_hides_from_dock_minimized(&self, hwnd: isize) -> bool`
   - `StageManagerHandle::request_minimize_window(&self, hwnd: isize) -> bool`（供 MenuBar `"win:minimize"` 等显式入口统一路由）

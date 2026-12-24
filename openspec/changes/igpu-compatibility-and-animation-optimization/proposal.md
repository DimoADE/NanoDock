# Proposal: 核显（iGPU）兼容性、液态玻璃防黑屏、台前调度仲裁与动画性能优化

## Summary
针对无独立显卡（Intel UHD/HD/Iris、AMD Radeon iGPU、老驱动及 Win10/UMA 统一内存环境）用户反馈的三大高频问题，实施系统性根因修复与自适应分级优化：
1. **根治液态玻璃材质与右键菜单变黑**：消除 `WS_EX_NOREDIRECTIONBITMAP` + `HostBackdrop` 双槽与 `WS_EX_LAYERED` 的合成冲突；修复 Win10/失效 `HostBackdrop` 黑底、D3D11/D3D12 适配器 LUID 漂移、本地核显 WGC 空帧被 `liquid_glass.wgsl` 放大为 `alpha = 1.0` 实心黑块以及 `Rgba16Float` 金字塔未清零隐患。
2. **彻底修复台前调度（Stage Manager）与 Dock 最小化冲突及动画异常**：建立统一的最小化仲裁机制（覆盖 MenuBar `"win:minimize"`、被动 `GenieMinimizeHook`、Dock 点击和 Dock 最小化磁贴区），杜绝同一窗口同时飞向 Dock 与台前调度；消除核显下全屏 SwapChain 反复 `1×1` 收缩重建、同步 `Map(READ)` 停顿、无 VSync 狂推帧、过紧超时与设备丢失无自愈导致的闪黑与打断。
3. **消除高开销动画冗余并引入核显自适应性能档位**：去掉 Dock 悬停时的三重模糊（DWM + 7 级金字塔每帧重建 + Tooltip 二次模糊 RenderPass Split），优化 NanoIsland / Window Fan / Stack Editor 动画热路径，基于 `wgpu::DeviceType::IntegratedGpu` 自动启用轻量光学档位（`Rgba8Unorm` 金字塔、简化边缘折射采样、抑制多重模糊叠算）。

## Goals
1. **零黑屏兜底**：任何核显、Win10 或 WGC 首帧延迟/空帧场景下，Dock、小组件、右键菜单及所有弹出面板不得渲染出纯黑块或黑框；无法使用透明/HostBackdrop 时自动平滑降级到高可读半透明/磨砂基底。
2. **最小化行为唯一且一致**：台前调度启用时，所有最小化入口（标题栏 `_`、`Win+Down`、MenuBar `"win:minimize"`、Dock 点击）均唯一路由至台前调度，被托管窗口不再重复出现在 Dock 右侧最小化磁贴区。
3. **核显流畅动画**：Dock 悬停放大期间无金字塔纹理重建与 RenderPass Split；NanoIsland / Window Fan / Stage Manager 动画无明显帧率腰斩、黑闪或状态错乱；自动识别核显并降低约 50% 以上光学带宽与着色器压力。
4. **严格遵守仓库架构红线**：所有改动通过 `architecture_lints`（含 `size_budget`、`crate_deps`、`ui_invariants`）、各 crate `clippy -D warnings`、单元测试以及亮色/暗色/Reduce Transparency 三态视觉快照校验。

## Non-Goals
- 不重写或替换 `vendor/rune` 底层窗口系统（仅在必要时保持最小兼容性对接，不破坏 `vendor/rune` submodule）。
- 不牺牲独立显卡（DiscreteGpu）默认满血液态玻璃的光学品质（满血档位保持原貌，仅消除冗余重算和 Bug）。
- 不改动用户当前工作区中正在进行的 NanoIsland 功能特性，仅在其基础上做无破坏的性能与稳定性增量优化。

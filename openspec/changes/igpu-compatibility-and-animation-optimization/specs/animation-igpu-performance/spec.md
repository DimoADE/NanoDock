# Spec: 动画热路径去冗余与核显自适应性能档位（`animation-igpu-performance`）

## Requirements

### Requirement: 核显自适应光学性能档位
系统根据 `wgpu::Device` 适配器类型自动识别集成显卡/软件设备，降低模糊金字塔带宽与边缘折射着色器开销，同时保持独立显卡默认满血画质。

#### Scenario: 在无独显（`DeviceType::IntegratedGpu`）设备上运行
- **WHEN** `OpticalCompositor` 初始化检测到 `DeviceType::IntegratedGpu`（且未被环境变量强制覆写为 `full`）
- **THEN** 模糊金字塔采用 `Rgba8Unorm` 纹理格式并限制过高模糊深度，`liquid_glass.wgsl` 启用轻量折射路径（边缘 3-tap 单采样色散），显著降低显存带宽与着色器寄存器压力

### Requirement: 消除 Dock 悬停放大期间的三重模糊与纹理重建
Dock 悬停放大动画期间不得触发每帧金字塔纹理销毁重建、Tooltip 二次模糊 RenderPass Split 或 DWM + Optical 双重模糊叠算。

#### Scenario: 鼠标在 Dock 图标上连续滑动触发放大与 Tooltip 显示
- **WHEN** 用户在 Dock 上悬停移动触发胶囊放大与图标 Tooltip 展示
- **THEN** `dock-tooltip-capsule` 不走 `InWindowBlur` RenderPass Split 与第二套金字塔
- **AND** 若桌面透镜背景未发生变化，Dock 胶囊放大/收缩复用已计算的包络金字塔缓存（0 次重模糊、0 次金字塔重建）
- **AND** 当桌面透镜健康出帧时，同区域底层 DWM `HostBackdrop` 保持隐藏，杜绝双重模糊

### Requirement: 灵动岛与弹出层动画期间避免整窗位图上传与无谓全树重建
NanoIsland、Window Fan、Stack Editor 等平滑弹簧动画在未跨结构阶段切换时应走轻量 `live_only` 路径，并在动画活跃期暂停每帧 `CreateDIBSection + UpdateLayeredWindow` 与 CPU D2D Squircle 路径重建。

#### Scenario: NanoIsland 展开/收起或宽度平滑形变
- **WHEN** NanoIsland 处于弹簧过渡动画中
- **THEN** 宿主层通知 `IslandSurfaceController` 与 `HostBackdropController` 处于动画期，避免每帧整窗位图上传与 D2D Squircle 路径剖分，待动画静止后恢复精确掩码与 Squircle 轮廓

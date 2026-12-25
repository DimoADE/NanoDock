# Spec: 核显液态玻璃与右键菜单防黑屏可靠性（`igpu-glass-reliability`）

## Requirements

### Requirement: 交互式透明弹出层禁止 `WS_EX_LAYERED` 与 `HostBackdrop` 双槽冲突
在启用了 `WS_EX_NOREDIRECTIONBITMAP` 和 `HostBackdropController` 的弹出窗口（右键菜单、下拉菜单、控制中心、通知中心等）上，交互模式下不得设置 `WS_EX_LAYERED` 或调用 `SetLayeredWindowAttributes`。

#### Scenario: 核显环境下右键打开 Dock 菜单或小组件菜单
- **WHEN** 用户在无独显（Intel UHD/Iris 或 AMD iGPU）设备上右键点击 Dock 或桌面小组件弹出菜单
- **THEN** Popover 窗口在交互模式下不带 `WS_EX_LAYERED` 样式，仅在被动 Tooltip 穿透模式下按需开启 `WS_EX_LAYERED | WS_EX_TRANSPARENT`
- **AND** 菜单背景正常显示模糊或高不透明度安全磨砂基底，不出现纯黑卡片或黑框

### Requirement: 不支持 `HostBackdrop` 的系统或失败路径安全降级
当运行于 Windows 10（Build < 22000）或 `HostBackdropController` 创建/附加失败时，不得挂载失效的 `CreateHostBackdropBrush` 视觉节点。

#### Scenario: Win10 或 `HostBackdrop` 不可用
- **WHEN** `is_host_backdrop_supported()` 为 `false` 或 `HostBackdropController::attach` 返回错误
- **THEN** 系统跳过 `CreateHostBackdropBrush` 挂载，并向 UI 传递 `host_backdrop_unavailable = true`
- **AND** UI 卡片自动切换为高不透明度安全基底色，保持清晰可读且不发黑

### Requirement: 跨 API 捕获（D3D11→D3D12）适配器 LUID 一致性与空帧防护
WGC 背景捕获所使用的共享 D3D11 设备必须与 Rune DX12 处于同一适配器 LUID，且不得将全 0/空帧推送为有效液态玻璃背景。

#### Scenario: 启动竞态或设备丢失后适配器 LUID 变更
- **WHEN** Rune DX12 完成适配器选择或发生 DeviceLost 切换适配器，导致 `adapter_luid()` 发生变化
- **THEN** `shared_bgra_d3d11_device()` 检测到 LUID 失配并自动重建匹配新 LUID 的 D3D11 设备

#### Scenario: 本地核显 WGC 首帧或异常捕获返回全 0 纹理
- **WHEN** 本地核显设备上 WGC 捕获产出全 0 纹理或桌面透镜尚未就绪
- **THEN** 捕获层拒绝推送全 0 帧（保留壁纸或上一有效帧），且 `liquid_glass.wgsl` 在背景 alpha 低于有效阈值时不得因 `has_tinted_body` 强制写入 `alpha = 1.0` 纯黑像素

### Requirement: 模糊金字塔首次分配零 NaN 污染
新建的模糊金字塔纹理在首次使用前必须经过显式清零，避免老核显 `LoadOp::Load` 采样未初始化显存产生 NaN/Inf 传染变黑。

#### Scenario: 金字塔首次分配或尺寸重建
- **WHEN** `PyramidPass` 分配新的模糊金字塔纹理
- **THEN** 首帧对该金字塔渲染通道使用 `LoadOp::Clear(TRANSPARENT)` 清零后再切回 `LoadOp::Load`

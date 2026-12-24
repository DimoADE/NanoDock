# Spec: 台前调度与 Dock 最小化统一仲裁及核显动画稳定性（`stage-manager-minimize-arbitration`）

## Requirements

### Requirement: 台前调度启用时的全局唯一最小化仲裁
当台前调度处于启用状态且目标窗口属于台前调度管理范畴时，任何最小化入口都不得同时触发 Dock Genie 最小化动画与台前调度收起动画。

#### Scenario: 通过 MenuBar `"win:minimize"` 最小化活跃窗口
- **WHEN** 台前调度已启用，用户通过菜单栏执行 `"win:minimize"`
- **THEN** 请求直接路由给台前调度执行收起飞行动画，不启动 Dock Genie 动画

#### Scenario: 核显高负载下点击标题栏最小化按钮或按 `Win+Down`
- **WHEN** 台前调度已启用，且 `T4` 线程的 `managed_hwnds` 快照存在同步延迟，用户最小化前台窗口
- **THEN** `GenieMinimizeHook` 通过统一的台前调度仲裁接口识别并抑制 Dock Genie，仅将预抓帧移交台前调度

#### Scenario: 窗口被台前调度收进侧边栏（含 `MinimizedFallback`）
- **WHEN** 窗口进入台前调度侧边栏（即便底层 Win32 状态为 `IsIconic`）
- **THEN** Dock 右侧最小化磁贴区过滤该窗口，不同时显示重复的 `rune:minimized:<hwnd>` 磁贴

### Requirement: 核显环境下台前调度动画防抖、防闪黑与设备丢失自愈
台前调度全屏飞行画布与 WGC 捕获链路必须避免核显上的高开销同步重建与无节制提交，并在驱动重置后自动恢复。

#### Scenario: 连续切换台前调度窗口
- **WHEN** 一次飞行动画结束并在 8 秒内触发下一次窗口切换
- **THEN** `StageFlightCanvasWindow` 复用现有全屏 SwapChain，不执行 `1×1` 收缩与全屏重建

#### Scenario: 核显驱动 TDR / 睡眠唤醒导致 D3D11 Device Lost
- **WHEN** `StageGpuShared` 底层 `ID3D11Device::GetDeviceRemovedReason()` 返回失败
- **THEN** 台前调度自动重建共享 D3D11 设备、SwapChain 与 DirectComposition 视觉资源，不陷入永久黑框

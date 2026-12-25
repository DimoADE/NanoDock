# Spec: NanoMonitor 内置任务管理器

## Requirement: 分层按需采集与零空闲开销
- **Scenario: 窗口关闭且 Governor 关闭**
  - 当 NanoMonitor 窗口关闭且 `monitor.governor_enabled == false` 时，不执行全量进程快照、不枚举句柄/模块、不创建 GPU 交换链，额外 CPU 占用为 0%，渲染帧率为 0 fps。
- **Scenario: 窗口打开按页签采集**
  - 窗口可见时按设定周期（500 / 1000 / 2000 / 5000 ms）执行 L1 进程差分采样；仅当处于端口页时轮询 TCP/UDP 端口表；仅当处于磁盘页且 `show_nvme_health == true` 时读取只读 NVMe/SMART（带能力位缓存）；窗口最小化时暂停 L1 刷新。
- **Scenario: 深度检查器按需与超时保护**
  - 双击进程或点击工具栏检查按钮打开 `MacUtilityPanel` 时，在独立带超时取消线程（≤ 800ms）查询线程/句柄/模块/内存映射/等待链，绝不阻塞 UI 或主采样线程。

## Requirement: 绝对安全进程控制与防误杀
- **Scenario: 系统核心进程强保护**
  - 尝试终止 `explorer.exe`、`dwm.exe`、`csrss.exe`、`winlogon.exe`、`lsass.exe`、`smss.exe` 或 NanoDock 自身时，底层 `shell-win32/src/controls.rs` 始终拒绝执行。
- **Scenario: 防重排误杀与防 PID 复用**
  - 右键菜单、操作按钮悬停或二次确认 `MacAlert` 打开期间锁定行排序与目标 `(pid, creation_time)` 二元组；终止前校验创建时间一致；默认开启确认弹窗。

## Requirement: 用户态资源调度器（Governor）安全策略
- **Scenario: 默认关闭与 Dry-Run 优先**
  - 默认 `governor_enabled == false`、`governor_dry_run == true`。演练模式下仅记录拟执行动作到 500 条内存环形缓冲，不改变任何目标进程状态。
- **Scenario: 前台豁免与安全白名单**
  - 系统进程、音频引擎、输入法、常见反作弊进程、当前前台进程与 NanoDock 自身永不限流；仅对连续超阈值的后台进程施加 EcoQoS 或降优先级，切回前台立即恢复。

## Requirement: 统一设置融合与生态入口
- **Scenario: 零独立设置窗口**
  - 全部配置持久化于 `%APPDATA%\rune-mac-shell\settings.json` 的 `preferences.monitor`，在 NanoDock 设置窗口新增 `NanoMonitor` 分组（`18 = 常规与采样`, `19 = 资源调度与规则`），保持既有 `0..=17` 索引不变，四语完整覆盖。
- **Scenario: 快捷入口联动**
  - 顶栏 `monitor_icon` / 遥测胶囊、径向菜单 `builtin:taskmgr`、全局快捷键 `OpenMonitor`（默认 `Alt+M`）按配置打开/聚焦 NanoMonitor。

## Requirement: macOS 27 Liquid Glass 视觉一致性
- **Scenario: 三态视觉达标**
  - NanoMonitor 主窗口（CPU/内存/端口页）、检查器面板、设置页 `NanoMonitor` 分组在亮色、暗色与 Reduce Transparency 三种外观下通过离线 `--snap` 审阅，无裁切、无叠加错位、无 `apply_bento_card_border` 违规。

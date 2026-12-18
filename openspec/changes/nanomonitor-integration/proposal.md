# Proposal: NanoMonitor 内置任务管理器融合

## Why

NanoDock 旨在提供一体化的 macOS 27 Liquid Glass 桌面体验。现有顶栏遥测胶囊、控制中心、径向菜单 `builtin:taskmgr` 与快捷入口均只能拉起系统自带 `taskmgr.exe`，存在视觉割裂、缺少开发者高频的端口占用查杀与深度等待链诊断、以及多处重复采集 CPU/内存/网络的问题。

参考 `RustWTM/RustWTM`（MIT，Rust Edition 2024，`windows` crate）的三层无状态采样 + 纯安全调度架构，将其核心能力剥离 `egui` 前端、`LOCAL SYSTEM` 服务与 SQLite/IFEO 侵入逻辑后，以 **NanoMonitor** 形态深度融合进 NanoDock。

## What Changes

1. **新增核心监控与调度 Crate (`crates/shell-sysmon`)**：
   - `model`：纯数据结构（系统快照、进程行/进程树、CPU P/E 拓扑与单核峰值、GPU/磁盘/NVMe/网络遥测、端口绑定、检查器详情、Governor 决策与审计日志）。
   - `sys`（唯一 `unsafe` 边界，严格遵守 `architecture_lints`：复用 `shell_win32::OwnedHandle::open_process`，绝不调用 `TerminateProcess`）：`NtQuerySystemInformation` 持久化缓冲增量采样、按需单进程深度检视（线程/句柄/模块/内存映射/服务/等待链带超时取消）、CPU 拓扑/内存/DXGI GPU/磁盘与只读 NVMe 健康、IP Helper TCP/UDP 端口与网卡吞吐、非终止进程控制（优雅关闭/优先级/EcoQoS/核心亲和性/挂起恢复/工作集裁剪）。
   - `sampler`：无 `unsafe` 增量差分计算、60 点固定长度环形历史缓冲、进程树构图与单核瓶颈高亮。
   - `governor`：纯安全用户态资源调度器（默认关闭、开启后默认 Dry-Run 演练审计、迟滞防抖、前台应用保护、安全白名单、按进程名规则持久化）。
2. **扩展 `crates/shell-win32`**：
   - `controls.rs`：将 `is_protected_system_process`、`terminate_pid_safely` 提升为 `pub`，并新增 `terminate_pid_verified(pid, expected_creation_time)` 与 `terminate_process_tree_safely(root_pid, child_pids)`（防 PID 复用，始终拦截 `explorer.exe`/`dwm.exe`/核心系统进程/自身 PID）。
   - `lib.rs`：在白名单文件提供薄 NTDLL 绑定（`NtQuerySystemInformation`, `NtSuspendProcess`, `NtResumeProcess`, `NtQueryObject`）。
   - `dock_store/preferences.rs`：新增 `NanoMonitorPreferences` 与 `ProcessRuleEntry`。
   - `dock_store/shortcuts.rs`：新增 `ShortcutAction::OpenMonitor`（默认 `Alt+M`）。
3. **升级 `crates/macos-kit` 与公共图表 (`crates/shell-ui/src/charts/`)**：
   - `macos-kit/src/icons.rs`：新增 12 个系统监控 SF 矢量 `MacIcon`。
   - `macos-kit/src/containers/list_table/virtual_viewport.rs`：新增虚拟视口切片原语并接入 `MacTable` / `MacOutlineView`，保障 500+ 进程流畅滚动。
   - `shell-ui/src/charts/`：抽离并升级 `widget_renderer/charts.rs` 的 GPU 矢量图表原语（支持双线/填充面积曲线、单核峰值条、三色内存压力条），`widget_renderer/charts.rs` 保留兼容薄适配层。
   - `macos-kit-studio`：新增 `nanomonitor` Specimen 页面用于三态离线视觉审查。
4. **构建 NanoMonitor Liquid Glass UI (`crates/shell-ui/src/monitor/`)**：
   - `#![forbid(unsafe_code)]`，零 `windows*` 依赖。
   - 悬浮玻璃侧栏 + 52pt 液态玻璃胶囊工具栏 + 自适应圆角斑马纹虚拟进程表/进程树 + 底部可折叠 60s GPU 曲线抽屉 + 端口占用视图 + 资源调度与 Dry-Run 审计视图 + `MacUtilityPanel` 六页签深度检查器 + `MacAlert` 终止二次确认 + `MacMenu` 右键菜单，全部经由 `DualPlaneOverlayHost` 分层挂载。
5. **融合设置页与四语国际化**：
   - `settings_window.rs` 在既有 `0..=17` 索引之后追加 `18 = MonitorGeneral`、`19 = MonitorGovernor`，在 `NAVIGATION` 新增 `NanoMonitor` 分组（位于 `Menu` 之后、`Other` 之前），接入四语 i18n 与设置搜索。
6. **宿主窗口、分层遥测与全壳入口 (`crates/shell-app/src/monitor_window/`)**：
   - 惰性窗口（`.windowless().release_gpu_when_closed()`），窗口与 Governor 均关闭时 0 CPU / 0 FPS / 0 进程快照。
   - 分档按需采样（L0 全局 1Hz 复用、L1 进程差分仅在窗口可见且非最小化时启用、L2 检查器/端口/NVMe 按需触发）。
   - 顶栏 `monitor_icon` 与遥测胶囊点击、控制中心遥测行点击、径向菜单 `builtin:taskmgr`、全局快捷键 `OpenMonitor`、以及右键“在文件中显示”全打通。

## Out of Scope

- 不引入 `egui` / `eframe` 等竞争 UI 框架。
- 不安装 `LOCAL SYSTEM` Windows Service 或 IPC 守护进程。
- 不引入 SQLite 持久化数据库（审计日志使用 500 条内存环形缓冲并支持 JSON/文本导出）。
- 不写 `HKLM` IFEO 注册表或强制劫持 `Ctrl+Shift+Esc`。

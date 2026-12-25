# Design: NanoMonitor 四层架构、跨 Crate 契约与工程门禁

## 1. Crate 依赖拓扑（无环 DAG）

```text
shell-win32 (controls.rs 安全强杀 / raii::OwnedHandle / lib.rs NTDLL link / dock_store)
     ▲
     │
shell-sysmon (model / sys / sampler / governor / actions)
     ▲
     │                      macos-kit (12 新 MacIcon + VirtualViewport 切片)
     │                           ▲
     │                           │
     │                      shell-ui (charts / monitor / settings_window / i18n)
     │                           ▲
     └─────────────┬─────────────┘
                   │
               shell-app (monitor_window 宿主 / 遥测总线 / 入口路由 / settings_window 联动)
```

## 2. 强制工程门禁红线清单（`architecture_lints` 零容忍）

| 门禁 | 约束内容 | 本方案落地做法 |
| :--- | :--- | :--- |
| Gate 1 / 2 | `shell-ui`, `macos-kit`, `macos-kit-studio` 零 `windows*` 依赖，保留 `#![forbid(unsafe_code)]` | `shell-ui/src/monitor/` 定义独立纯 UI 视图模型，由 `shell-app` 适配器从 `shell-sysmon` 映射注入 |
| Gate 13 | `TerminateProcess` 仅允许出现在 `crates/shell-win32/src/controls.rs` | `shell-sysmon` 绝不调用或提及 `TerminateProcess`，全部经 `shell_win32::terminate_pid_verified` / `terminate_process_tree_safely` |
| Gate 15 | 工作区 `windows*` 依赖一律 `{ workspace = true }` | `crates/shell-sysmon/Cargo.toml` 中 `windows = { workspace = true, features = [...] }`、`windows-core = { workspace = true }` |
| Gate 16 | `apply_bento_card_border` 仅限控制中心 | NanoMonitor 全程禁止使用 `apply_bento_card_border` |
| Gate 17 | 窗口宿主剥离 `WS_EX_LAYERED` 或走 `standalone_options` | 复用 `settings_window` 的 `standalone_options` + `MacWindowChrome` + `OpticalCompositor` + `.windowless().release_gpu_when_closed()` |
| Gate 18 | MTA 线程池禁止 STA COM 初始化 | 进程图标提取复用 `AsyncDockIconLoader`（独立 STA 线程），`reveal_in_explorer` 在独立短线程执行 |
| Gate 20 | `shell-ui` 新增文件禁止直接写 `srgb_rgba(` 或 `Spring::new(` | 新增监控/图表语义色统一声明在 `crates/shell-ui/src/colors.rs`（或其子模块） |
| Gate 26 | `i18n/` 用户可见文案禁止 `DIP`、`::`、`<数字>px` | 全部文案使用自然语言与标准单位（`%`, `MB`, `GB`, `KB/s`, `ms`, `°C`） |
| `win32_safety` | 禁止非 `raii` 模块出现 `OpenProcess`；禁止非白名单出现空参 `.get()`；禁止裸 `SendMessageW(`；禁止手写 `extern "system"`；`windows_link::link!` 仅限白名单 3 文件；禁止热点调用 `trim_process_working_set` | ① 所有进程打开经 `shell_win32::OwnedHandle::open_process`；② NTDLL 绑定放 `shell-win32/src/lib.rs`；③ 关闭窗口用 `PostMessageW`/`SendMessageTimeoutW`；④ 工作集裁剪命名为 `empty_target_working_set`；⑤ 绝不写空参 `.get()` |
| `size_budget` | `size_baseline.txt` 为 0：生产文件 ≤ 1000 行；模块根 ≤ 200 行且不含 `fn`/`impl`；内联 `#[cfg(test)]` ≤ 200 行；禁止 `#[allow(clippy::too_many_lines)]`（所有生产函数 ≤ 100 行）；禁止编号/无意义文件名 | 严格拆分子模块，模块根只放 `mod`/`pub use`/`const`/类型定义，单函数拆小到 ≤ 80 行 |

## 3. 无管理员权限降级矩阵

| 能力 | 普通标准用户行为 | 管理员权限行为 | 降级 UI 呈现 |
| :--- | :--- | :--- | :--- |
| 进程列表 / CPU% / 内存 / 线程数 / 句柄数 | `NtQuerySystemInformation` 完整可读 | 完整可读 | 正常显示 |
| 进程路径 / 命令行 / 架构 / EcoQoS | `PROCESS_QUERY_LIMITED_INFORMATION` 优先；SYSTEM/PPL 进程返回 `AccessLevel::Restricted` | 完整可读 | 展示 `MacIcon::LOCK` + 「受限」徽章与提示 |
| 进程控制（优先级/EcoQoS/亲和性/挂起/终止） | 自用户进程正常生效；提权/PPL 返回 `ActionError::AccessDenied`；核心系统进程与自身返回 `ActionError::ProtectedProcess` | 除核心系统进程与自身外可操作 | 顶部内联非侵入提示条 + 可选权限说明，绝不崩溃 |
| 深度检查器（线程/模块/句柄/内存映射/等待链） | 普通进程完整查询；受限进程按项独立返回 `Restricted`；句柄名/等待链单次超时 ≤ 800ms | 完整可读 | 按标签页独立展示「需要管理员权限」空态或超时提示 |
| TCP/UDP 监听端口表 | `GetExtendedTcpTable` / `GetExtendedUdpTable` 普通用户即可全量读取 | 完整可读 | 正常显示 |
| NVMe / SMART 只读健康 | 无权限打开 `\\.\PhysicalDriveN` 时自动标记 `unsupported/restricted` 并缓存位掩码，零重试 | 完整读取温度/健康度 | 磁盘页隐藏或显示“需要管理员权限读取 S.M.A.R.T.” |

## 4. 冻结的跨 Crate 关键契约

### 4.1 `shell-win32` 扩展契约
- `controls.rs` & `lib.rs` re-export:
  - `pub fn is_protected_system_process(exe_path: Option<&Path>) -> bool`
  - `pub fn terminate_pid_safely(pid: u32) -> Result<()>`
  - `pub fn terminate_pid_verified(pid: u32, expected_creation_time_100ns: Option<u64>) -> Result<()>`
  - `pub fn terminate_process_tree_safely(root_pid: u32, descendant_pids: &[u32]) -> Result<Vec<u32>>`
- `lib.rs` 薄 NTDLL 封装（位于 `windows_link::link!` 白名单内）:
  - `pub fn nt_query_system_information(class: u32, buf: &mut Vec<u8>) -> std::result::Result<usize, i32>`
  - `pub fn nt_suspend_process(handle: HANDLE) -> i32`
  - `pub fn nt_resume_process(handle: HANDLE) -> i32`
  - `pub fn nt_query_object(handle: HANDLE, class: u32, buf: &mut [u8]) -> (i32, u32)`
  - `pub fn nt_query_information_process(handle: HANDLE, class: u32, buf: &mut [u8]) -> (i32, u32)`
- `dock_store/preferences.rs`:
  - `pub struct ProcessRuleEntry { pub process_name: String, pub action: ProcessRuleAction, pub affinity_mask: Option<u64>, pub enabled: bool }`
  - `pub enum ProcessRuleAction { EcoQos, BelowNormal, Idle, Normal, High, AffinityOnly, Exempt }`
  - `pub struct NanoMonitorPreferences` 挂载于 `Preferences.monitor`（`#[serde(default)]` + `normalize()`）
- `dock_store/shortcuts.rs`:
  - `ShortcutAction::OpenMonitor`（index `6`，`SHORTCUT_ACTION_COUNT = 7`，默认 `"Alt+M"`），`ShortcutSettings.open_monitor`。

### 4.2 `shell-sysmon` 公开契约
- `model`: `SystemSnapshot`, `ProcessRow`, `ProcessTreeNode`, `ProcessAccessLevel`, `ProcessPriority`, `CpuMetrics`, `CoreTopologyKind` (`Performance`/`Efficiency`/`Standard`), `CpuTopology`, `MemoryMetrics`, `MemoryPressureLevel`, `GpuMetrics`, `DiskMetrics`, `DiskHealthInfo`, `NetworkMetrics`, `PortBinding`, `PortProtocol`, `ProcessInspectorData`, `ThreadInfo`, `HandleInfo`, `ModuleInfo`, `MemoryRegionInfo`, `WaitChainNode`, `GovernorConfig`, `GovernorRule`, `GovernorRuleAction`, `GovernorAuditEntry`, `GovernorStateSnapshot`, `SamplingTier` (`L0Global`, `L1Processes`, `L2Inspector`)。
- `sampler::SysmonSampler`: 复用 `Vec<u8>` 缓冲区、`sample_l0()`、`sample_l1(opts)`、`build_process_tree(rows)`、60 点历史环形缓冲。
- `sys::inspect::inspect_process(pid, creation_time, timeout_ms) -> ProcessInspectorData`（带独立超时取消线程）。
- `sys::control`: `close_process_windows(pid)`, `set_process_priority(pid, priority)`, `set_process_eco_qos(pid, enabled)`, `set_process_affinity(pid, mask)`, `suspend_process(pid)`, `resume_process(pid)`, `empty_target_working_set(pid)`, `terminate_process_safe(pid, creation_time)`, `terminate_tree_safe(root_pid, descendants)`。
- `governor::ResourceGovernor`: `evaluate(&mut self, snapshot, foreground_pid, config) -> Vec<GovernorDecision>`（默认关闭、默认 Dry-Run、迟滞防抖、不可限流白名单、最多保留 500 条内存环形审计日志、支持导出 JSON/文本）。

### 4.3 `macos-kit` 扩展契约
- `MacIcon` 新增 12 个 SF 矢量图标（`view: 16.0`，`currentColor`）：
  `CPU_CHIP`, `MEMORY_CHIP`, `GPU_CARD`, `INTERNAL_DRIVE`, `NETWORK_WAVE`, `PORT_PLUG`, `GAUGE_SPEED`, `INFO_CIRCLE`, `XMARK_OCTAGON`, `BOLT_ECO`, `TREE_HIERARCHY`, `PAUSE_CIRCLE`，全部注册入 `MacIcon::ALL`。
- `containers::list_table::virtual_viewport`:
  - `pub struct VirtualViewportSlice { pub start: usize, pub end: usize, pub top_spacer_dip: f32, pub bottom_spacer_dip: f32, pub total_rows: usize }`
  - `pub fn compute_virtual_slice(total_rows: usize, row_height_dip: f32, scroll_y_dip: f32, viewport_height_dip: f32, overscan_rows: usize) -> VirtualViewportSlice`
  - `MacTable::virtual_window(slice)` 与 `MacOutlineView::virtual_window(slice)` 支持顶部/底部占位与奇偶斑马纹补偿。

### 4.4 `shell-ui` 扩展契约
- `shell-ui/src/charts/`: 公共 GPU 矢量图表原语 `render_sparkline`, `render_dual_sparkline`, `render_progress_ring`, `render_linear_gauge`, `render_segmented_pressure_bar`, `render_bar_chart`, `render_core_load_bars`。
- `shell-ui/src/monitor/`: `pub const SIZE: (f32, f32) = (1040.0, 680.0);`、`pub struct NanoMonitorState`、`pub enum MonitorAction`、`pub fn view(s: &NanoMonitorState, cx: &mut Cx<NanoMonitorState>) -> El`。
- `shell-ui/src/settings_window.rs`: 追加 `PAGES[18] = Label::MonitorGeneral`, `PAGES[19] = Label::MonitorGovernor`，`NAVIGATION` 新增 `(Label::NanoMonitor, &[18, 19])`。

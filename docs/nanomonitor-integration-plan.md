# NanoMonitor（基于 RustWTM）内置任务管理器融合执行计划

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：基于 **`RustWTM/RustWTM`（MIT，Rust Edition 2024）** 的核心系统采样与资源调度架构，在 NanoDock 中集成内置任务管理器与活动监视器（更名为 **NanoMonitor**）。完全剥离其 `egui` 前端与重型系统服务依赖，采用 NanoDock 统一的 `Rune` + `macos-kit` Liquid Glass 设计体系与图标管线重构界面，并将全部配置融为 NanoDock 设置窗口中的独立设置组。

---

## 目录

- [一、总体架构与融合原则](#一总体架构与融合原则)
- [二、模块 / 功能裁剪与重构清单](#二模块--功能裁剪与重构清单)
- [三、UI 重构与组件复用方案](#三ui-重构与组件复用方案)
- [四、设置页面融合方式（零独立设置窗口）](#四设置页面融合方式零独立设置窗口)
- [五、分阶段可落地执行计划（Stage 0 – Stage 6）](#五分阶段可落地执行计划stage-0--stage-6)
- [六、技术栈与性能保障措施](#六技术栈与性能保障措施)
- [七、潜在冲突与风险点（含规避预案）](#七潜在冲突与风险点含规避预案)

---

## 一、总体架构与融合原则

RustWTM 天然具备与 NanoDock 高度契合的基因：两者均采用 **MIT 协议**、**Rust Edition 2024** 与官方 **`windows` crate**，且 RustWTM 原仓库已按 `wtm-sys`（唯一 `unsafe` 层）/`wtm-core`（纯安全采样与进程树）/`wtm-policy`（纯安全调度决策引擎）进行了清晰分层。

接入 NanoDock 时必须严格遵守 `cargo gc test -p shell-app --test architecture_lints` 全部工程红线：

- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit` 等纯 UI crate 严禁任何 `windows*` 依赖，保留 `#![forbid(unsafe_code)]`。
- **Gate 2（`crate_deps.rs`）**：严禁引入竞争性 UI 框架（彻底剔除 `egui` / `eframe` / `egui_plot` / `egui_extras`）。
- **Gate 13（`explorer_guard.rs`）——最关键约束**：
  - 严禁结束 `explorer.exe` 或写入 `Winlogon` 注册表；
  - **全仓生产代码中 `TerminateProcess` 仅允许出现在 `crates/shell-win32/src/controls.rs`**（内置 `is_protected_system_process` 与 `terminate_pid_safely`，自动拒绝终止 `explorer.exe`、`dwm.exe` 及 NanoDock 自身）。因此 `shell-sysmon` **绝不直接调用 `TerminateProcess`**，所有强制结束进程/进程树操作必须统一经由 `shell-win32::controls::terminate_pid_safely` 执行。
- **Gate 15（`crate_deps.rs`）**：工作区内所有 `windows*` 依赖必须使用 `{ workspace = true }` 对齐 `0.62`。
- **Gate 16–18（`ui_invariants.rs`）**：`apply_bento_card_border` 仅限控制中心；`HostBackdrop` 窗口剥离 `WS_EX_LAYERED`；绝不向 `os_services/thread_pool.rs` 的 MTA 池投递 STA COM 初始化。
- **Size Budget（`size_budget.rs`）**：单生产文件 ≤ 1,000 行；模块根文件 ≤ 200 行且不含 `fn`/`impl`；禁止编号/无意义命名；禁止新增 `#[allow(clippy::too_many_lines)]`。

### NanoMonitor 四层 Crate 职责拓扑

| 层级 | 目标 Crate / 模块 | 依赖约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **纯领域视图层** | `crates/shell-ui/src/monitor/` | `#![forbid(unsafe_code)]`，零 `windows*` | `NanoMonitorState`、进程表/进程树、多维性能仪表盘、GPU 矢量曲线图、检查器弹窗、端口管理与调度规则声明式 Rune UI、四语 i18n、设置页新分组 |
| **设计系统与图表层** | `crates/macos-kit/` + `shell-ui` 公共图表原语 | `#![forbid(unsafe_code)]`，零 `windows*` | 复用 `MacWindowChrome`、`MacSidebar`、`MacToolbarGroup`、`MacTable` / `MacOutlineView`、`MacAlertSheet`、`MacUtilityPanel`；将 `widget_renderer/charts.rs` 中的 `rune::canvas` 矢量曲线/进度环抽离为公共图表原语，补齐监控专属 `MacIcon` |
| **系统监控与调度核心（新增）** | `crates/shell-sysmon/` | 仅使用 `windows* = { workspace = true }`；除 `sys/` 子模块外全安全 Rust；**不调用 `TerminateProcess`** | 移植并精简 `wtm-sys` + `wtm-core` + `wtm-policy`：`sys`（`NtQuerySystemInformation`/PDH/DXGI/IP Helper/Wait Chain/句柄/模块/NVMe 只读健康）、`sampler`（增量差分采样器与进程树构图）、`governor`（轻量用户态资源调度与 Dry-Run 审计）、`actions`（优先级/EcoQoS/核心亲和性/挂起恢复/工作集裁剪，强杀转发 `shell-win32::terminate_pid_safely`） |
| **宿主与生态集成层** | `crates/shell-app/src/monitor_window/` | 复用 `shell-compositor`、`shell-win32`、`os_services` | 惰性窗口宿主、统一遥测广播总线（同时喂数据给 NanoMonitor 窗口、顶部菜单栏遥测胶囊、控制中心与桌面遥测小组件）、径向菜单 `builtin:taskmgr` 与全局快捷键联动 |

---

## 二、模块 / 功能裁剪与重构清单

逐项对照 `RustWTM/RustWTM` 现有能力与 NanoDock 的“免管理员每用户绿色运行 + 零后台负担”定位进行裁剪：

### A. 核心保留与高保真移植（进入 `crates/shell-sysmon`）

| 模块 | 来源（RustWTM） | 保留内容与工程重构要点 |
| :--- | :--- | :--- |
| **高精度进程与进程树采样器** | `wtm-sys` + `wtm-core` | 基于 `NtQuerySystemInformation(SystemProcessInformation)` 单次内核快照获取全量进程 CPU 差分占比、私有工作集/提交内存、磁盘 I/O 读写速率、线程数、句柄数、命令行、父子 PID 树结构，以及每个进程所属用户/提权标识/EcoQoS 状态 |
| **多维度硬件实时遥测与历史曲线** | `wtm-core` | ① **CPU**：总体利用率、每逻辑核明细、混合架构 P-Core / E-Core 分层与**单核瓶颈高亮**（融合 `nextm` 的高价值体验）；② **内存**：已用/可用/缓存/提交/内存压力指示；③ **GPU**：基于 DXGI / D3DKMT 的 3D/Copy/Video 引擎占用与显存；④ **磁盘**：读写吞吐/队列活跃度 + 只读 NVMe/SMART 健康与温度；⑤ **网络**：各网卡上下行速率与连接概况 |
| **深度进程检视器（Inspector）** | `wtm-sys` + `wtm-core` | 双击进程或点击工具栏 `i` 呼出检查器：查看**线程列表**、**已打开句柄（文件/注册表/互斥体）**、**加载模块（DLL）**、**内存映射**、**承载的 Windows 服务**以及**等待链（Wait Chains / WCT）**（快速定位“未响应”卡死元凶） |
| **监听端口查询与冲突释放** | `wtm-sys` | 基于 IP Helper API（`GetExtendedTcpTable` / `GetExtendedUdpTable`）列出所有监听/活跃端口与归属进程，支持按端口号秒搜与一键结束占用端口进程（开发高频痛点） |
| **安全进程控制动作集** | `wtm-sys` + `shell-win32` | 优雅关闭窗口（`WM_CLOSE`）、安全强制结束单进程/整棵进程树（**严格经由 `shell-win32::controls::terminate_pid_safely`**，自动拦截 `explorer.exe`/`dwm.exe`/关键系统进程/NanoDock 自身）、挂起与恢复进程、优先级调整、**EcoQoS（效率模式）**切换、CPU 核心亲和性（一键绑定 P 核 / E 核 / 自定义掩码）、内存工作集裁剪、在 NanoFiles / Explorer 中定位可执行文件 |
| **轻量级用户态资源调度器（Governor）** | `wtm-policy` | 保留其精华策略算法：**默认关闭**，开启后首次默认进入 **Dry-Run（仅记录不干预）审计模式**；支持“前台应用保护 + 后台高 CPU 占用进程分级降优先级/开启 EcoQoS/核心约束”及按进程名的持久化限流/亲和性规则，规则存储在 NanoDock 统一配置中 |

### B. 与 NanoDock 现有遥测融合统一

| 既有模块 | 融合收益 |
| :--- | :--- |
| 顶部菜单栏 `monitor_icon` 遥测胶囊 + 控制中心硬件卡片 + 桌面系统遥测 `.rn` 小组件 | 将 `shell-sysmon` 的轻量级全局指标通道（1Hz 低开销）与现有遥测打通，避免多处重复采集 CPU/内存/网速；点击顶栏监控胶囊直接唤起或聚焦 `NanoMonitor` 主窗口 |
| `shell-win32/src/process_monitor.rs` | 复用既有零轮询 `WaitForMultipleObjects` 进程退出通知机制，监听被选中检查进程或受管进程的瞬间退出事件 |

### C. 彻底剔除 / 精简的冗余与冲突模块

| 被剔除模块 | 剔除原因（与 NanoDock 的冲突点） | 替代融合方案 |
| :--- | :--- | :--- |
| **`wtm-gui`（`egui` / `eframe` / `egui_plot` / `egui_extras`）** | 违反 `crate_deps.rs` Gate 2，与 `Rune` 双运行时冲突且视觉风格割裂 | 100% 替换为 `Rune` + `macos-kit` Liquid Glass 界面 + `rune::canvas` GPU 矢量曲线 |
| **`wtm-service`（`LOCAL SYSTEM` Windows Service）与 `wtm-ipc`** | NanoDock 主打**免管理员每用户安装与绿色便携运行**，强制注册常驻系统服务破坏无侵入哲学且增加安装/卸载与安全审计负担 | 改用进程内轻量采样 + 用户态 Governor；涉及需管理员权限的高级操作（查看系统服务句柄/结束提权进程）提供优雅权限提示与可选“以管理员重启 NanoDock”引导，不强制安装后台服务 |
| **SQLite 持久化事件数据库** | 引入 `rusqlite`/C 编译链增加体积与磁盘写入，对桌面壳内置任务管理器过重 | 调度器 Dry-Run/执行日志改用内存环形缓冲（如保留最近 500 条），支持一键导出文本/JSON |
| **IFEO 永久进程拦截（写 HKLM `Image File Execution Options`）** | 修改 HKLM 系统级调试器注册表极易触发安全软件拦截，且卸载残留风险高，不符合 NanoDock 无损安全理念 | 彻底剔除 |
| **`wtm-cli`、`MCP Server`、Docker 容器 Socket 监控** | 偏离通用桌面任务管理器核心定位，引入额外依赖与维护面 | 首批裁剪；未来如有需要可作为独立扩展考虑 |
| **独立 `%ProgramData%\RustWTM\config.toml` 与独立多语言/设置窗口** | 割裂配置与语言状态 | 配置全部迁入 `%APPDATA%\rune-mac-shell\settings.json`，文案并入 `shell-ui/src/i18n/` |
| **修改系统注册表强制替换 `Ctrl+Shift+Esc` 默认任务管理器** | 写 HKLM 替换 `taskmgr.exe` 具侵入性且有残留风险 | 仅提供**可逆用户态入口**：顶栏遥测图标、控制中心、径向菜单 `builtin:taskmgr`、自定义全局快捷键（如 `Alt+Esc` / `Ctrl+Alt+M`） |

---

## 三、UI 重构与组件复用方案

### 1. 页面布局蓝图（macOS 27 Liquid Glass「活动监视器」风格）

与 NanoFiles 保持完全统一的窗口视觉规范：**左侧悬浮玻璃侧栏 + 顶部 52pt 液态玻璃胶囊工具栏 + 中部圆角斑马纹表格 + 底部可折叠实时遥测仪表盘抽屉**。

```text
┌──────────────────┬──────────────────────────────────────────────────────────┐
│ ● ● ●  (交通灯)   │ 活动监视器       [i] [⊗] [⚡]   [☰ ⑂]  [1s ▾]  [Q 搜索]  │  ← 52pt 悬浮玻璃工具栏
│ ──────────────── │──────────────────────────────────────────────────────────│
│ 概览与资源        │ 进程名称              │ CPU % ▾ │ 内存    │ GPU  │ 状态   │  ← 28pt Sticky 表头
│ ╭──────────────╮ │──────────────────────────────────────────────────────────│
│ │ ◉ CPU        │ │ > [app] shell-app     │   1.2%  │ 84 MB   │ 0.8% │ 正常   │  ← 透明奇数行 + 进程树展开
│ ╰──────────────╯ │ ╭──────────────────────────────────────────────────────╮ │
│   ▤ 内存         │ │   [app] chrome.exe  │  14.6%  │ 1.82 GB │ 4.2% │ 效率   │ │  ← r=8pt 圆角斑马纹
│   ◈ GPU          │ ╰──────────────────────────────────────────────────────╯ │
│   ⛁ 磁盘         │   [app] Code.exe      │   6.4%  │ 940 MB  │ 1.1% │ 正常   │
│   ⇄ 网络         │   ...                                                    │
│ ──────────────── │──────────────────────────────────────────────────────────│
│ 诊断与治理        │ ┌─ CPU 负荷 (60s) ───┐ ┌─ 内存压力 ────┐ ┌─ 系统摘要 ──┐ │  ← 底部可折叠 GPU 曲线抽屉
│   ⌘ 端口占用     │ │  ▁▂▃▅▃▂▁▄▆▃▂▁  22% │ │ ▓▓▓▓▓▓░░ 58%  │ │ 进程: 184   │ │
│   ⚖ 资源调度     │ │  单核峰值: 74% (P2) │ │ 已用 18.6/32G │ │ 线程: 2,610 │ │
│ ──────────────── │ └────────────────────┘ └───────────────┘ └─────────────┘ │
│ ● 正常权限 / 1s  │                                                          │  ← 底部状态提示
└──────────────────┴──────────────────────────────────────────────────────────┘
```

### 2. 分区与 `macos-kit` / `shell-ui` 组件复用映射

| 界面区域 | 复用的 NanoDock 现有组件与 Token | 关键视觉规范与扩展点 |
| :--- | :--- | :--- |
| **窗口外框与玻璃材质** | `MacWindowChrome`、`MacTrafficLights`、`ShadowElevation::WindowActive/Inactive`、`HostBackdrop` | 与 NanoFiles 保持一致的 52pt 顶栏、圆角与三态支持（Light / Dark / Reduce Transparency）；严禁使用 `apply_bento_card_border`（Gate 16） |
| **左侧悬浮玻璃侧栏** | `MacSidebar`（自动跟随全局 `preferences.tiled_sidebar` 切换 `FloatingGlass`/`EdgeToEdge`）、`MacSidebarSection`、`MacSidebarItem` | 两大分组：**概览与资源**（CPU / 内存 / GPU / 磁盘 / 网络，各项右侧可选附微型实时百分比数值 badge）与 **诊断与治理**（端口占用 / 资源调度） |
| **顶部玻璃胶囊工具栏** | `MacToolbar`、`MacToolbarGroup`、`mac_toolbar_glass_button`、`MacToolbarPopUp`、`MacToolbarSearch` | 从左到右：① 窗口视图标题（随侧栏切换显示“CPU / 内存 / 端口占用”等）；② 进程操作胶囊群组：`[i 检查器]` `[⊗ 结束进程]` `[⚡ 效率/限流规则]`；③ 显示模式胶囊：`[平铺列表 \| 进程树]`；④ 采样间隔下拉：`[0.5s / 1s / 2s / 5s / 暂停 ▾]`；⑤ 右侧实时进程/PID/端口搜索框 |
| **主进程表 / 进程树** | `MacTable`、`MacOutlineView`、`TableSelectionModel`、`TableColumnResizeState`、`apply_scroll_edge_hard` | 复用 **与 NanoFiles 共建的虚拟视口切片能力**（支持 400+ 进程与展开树流畅滚动）；圆角 `r=8pt` 斑马纹 `_BG` 胶囊；列内容随当前侧栏页签自适应切换（CPU 页突出 CPU%/线程/EcoQoS/核绑定，内存页突出私有工作集/提交/压缩内存，磁盘页突出读写速率，网络页突出上下行） |
| **底部实时曲线仪表盘** | 抽离复用 `shell-ui/src/widget_renderer/charts.rs` 中的 `rune::canvas(Shape)` GPU 矢量原语（`Sparkline`、`ProgressRing`、`LinearGauge`、`BarChart`） | 新增轻量级公共模块 `shell-ui/src/charts/`，同时服务桌面小组件与 NanoMonitor；提供双线/堆叠面积曲线（用户态/内核态 CPU、上传/下载网速、单核峰值琥珀色警示条、内存压力绿/黄/红三色分段条） |
| **进程检查器与动作弹窗** | `MacUtilityPanel`（多页签浮窗：概览 / 线程 / 句柄 / 模块 / 等待链 / 规则）、`MacMenu`（右键进程菜单）、`MacAlertSheet`（强制结束/进程树终止二次确认弹窗） | 全部交互走 `DualPlaneOverlayHost`，禁止弹出破坏一致性的原生 Win32 丑陋弹窗 |

### 3. 统一使用 NanoDock 图标体系

1. **界面功能图标（侧栏 / 工具栏 / 状态徽章）**：
   - 全部统一使用 `macos-kit/src/icons.rs` 的纯矢量 `MacIcon`（`currentColor` 亮暗自适应）。
   - **直接复用**：`SEARCH`、`XMARK_CIRCLE_FILL`、`LIST_SORT_{ASC,DESC}`、`LIST_DISCLOSURE_{RIGHT,DOWN}`、`GEAR`、`LOCK`、`REFRESH`。
   - **同规范新增约 12 个系统监控矢量**：`CPU_CHIP`、`MEMORY_CHIP`、`GPU_CARD`、`INTERNAL_DRIVE`、`NETWORK_WAVE`、`PORT_PLUG`、`GAUGE_SPEED`、`INFO_CIRCLE`、`XMARK_OCTAGON`（结束进程）、`BOLT_ECO`（效率模式/EcoQoS）、`TREE_HIERARCHY`（进程树）、`PAUSE_CIRCLE`。
2. **进程列表应用图标**：
   - **直接复用 `shell-win32/src/icon_cache` 与 `extract_icon_from_path`**（按可执行文件完整路径去重缓存，复用 `RNICON01` 磁盘缓存）：Chrome、VS Code、微信等进程直接展示清晰的 NanoDock 规范高分应用图标；无界面系统进程/内核服务统一展示 `MacIcon::GEAR` 或 `MacIcon::CPU_CHIP` 单色矢量图标，绝不出现模糊低分位图或白纸图标。

---

## 四、设置页面融合方式（零独立设置窗口）

彻底移除 RustWTM 的独立设置页与 `config.toml`，全部配置无缝集成到 NanoDock 设置窗口，并与 NanoFiles 规划好的页面索引平滑衔接。

### 1. 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 中新增 `#[serde(default)]` 字段 `pub monitor: NanoMonitorPreferences`：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoMonitorPreferences {
    // 常规与采样
    pub enabled: bool,                      // 启用内置 NanoMonitor
    pub sample_interval_ms: u32,            // 窗口打开时采样周期：500 / 1000 / 2000 / 5000 ms
    pub default_tab: u32,                   // 默认打开页签：0=CPU, 1=内存, 2=GPU, 3=磁盘, 4=网络
    pub default_tree_view: bool,            // 默认以进程树展示
    pub show_system_processes: bool,        // 显示系统/Session 0 进程
    pub show_bottom_charts: bool,           // 默认展开底部实时曲线抽屉
    pub highlight_single_core_spike: bool,  // 高亮单核瓶颈警示（琥珀色指示）
    pub confirm_before_kill: bool,          // 结束进程前弹出确认 Sheet
    pub protect_critical_processes: bool,   // 二次保护核心系统进程（底层始终强保护，UI 置灰防误触）
    // 资源调度器（Governor）
    pub governor_enabled: bool,             // 启用轻量后台资源调度（默认 false）
    pub governor_dry_run: bool,             // 演练审计模式：仅记录不实际限流（默认 true）
    pub governor_cpu_threshold: u32,        // 触发后台限流的全局 CPU 阈值（默认 85%）
    pub governor_protect_foreground: bool,  // 始终豁免当前前台焦点应用
    pub governor_use_eco_qos: bool,         // 优先使用 Windows 11 EcoQoS 效率模式限流
    pub app_rules: Vec<ProcessRuleEntry>,   // 持久化按进程名的亲和性/优先级/限流规则
    // 系统与入口集成
    pub menubar_click_opens_monitor: bool,  // 点击顶栏遥测胶囊打开 NanoMonitor
    pub intercept_radial_taskmgr: bool,     // 径向菜单「任务管理器」路由到 NanoMonitor
    pub show_nvme_health: bool,             // 在磁盘页读取只读 NVMe 健康/温度
}
```

### 2. 设置窗口独立分组接入（`crates/shell-ui/src/settings_window.rs`）

严格保持 `PAGES` 既有索引 `0..17` 稳定不变（若与 NanoFiles 联合排期，索引在 `18..20` 之后顺延追加为 `21..22`；若先于 NanoFiles 独立落地，则按实际合入顺序追加并固化索引，永不回改）：

- **新增页面（2 页）**：
  - `MonitorGeneral`（**常规与采样**）：启用总开关、采样频率、默认页签、进程树默认展开、显示系统进程、底部曲线抽屉、单核瓶颈高亮、结束进程确认、顶栏遥测与径向菜单入口路由。
  - `MonitorGovernor`（**资源调度与规则**）：启用用户态资源调度、Dry-Run 审计模式开关、全局 CPU 触发阈值滑块（`50%–98%`）、前台应用豁免、优先 EcoQoS 开关、已保存应用限流/亲和性规则列表管理（增删与清空）。
- **`NAVIGATION` 新增独立分组 `NanoMonitor`**：
  - 排在 `Menu`（及 `NanoFiles`）之后、`Other` 之前，复用现有 `MacGroupedForm` / `MacFormRow` / `MacSwitch` / `MacSlider` / `MacPopUpButton`。

### 3. 全链路联动
- **四语同步与设置搜索**：接入 `shell-ui/src/settings_search.rs` 及 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs`。
- **热生效与直达入口**：通过 `shell-app/src/settings_window/{pages,preferences,host}.rs` 实时生效并推送至已打开的 `NanoMonitor` 窗口及 Governor 运行时；NanoMonitor 顶部设置按钮直接调用 `rt.open_settings_page(...)` 定位到对应页。
- **全局快捷键**：在 `shell-win32/src/dock_store/shortcuts.rs` 的 `ShortcutAction` 追加 `OpenMonitor`（默认如 `Alt+M`，可在「全局设置 -> 快捷键」自定义与冲突检测）。

---

## 五、分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每阶段完成必跑 `cargo gc clippy -p <crate> --tests -- -D warnings`、`cargo gc test -p <crate>` 与 `cargo gc test -p shell-app --test architecture_lints`。

### Stage 0：源码边界审计与 OpenSpec 冻结
- **目标**：审计 `RustWTM/RustWTM` 中 `wtm-sys` / `wtm-core` / `wtm-policy` 的具体 Win32/NT API 清单与依赖项，确认无非 MIT 传递依赖、无多版本 `windows` 冲突。
- **交付物**：
  - 在 `openspec/changes/nanomonitor-integration/` 固化 OpenSpec 文档（模块拆分表、无管理员权限降级矩阵、单文件行数预算）。
  - 确认复用 `shell-win32::controls::terminate_pid_safely` 扩展批量进程树安全终止接口的契约（仍在 `controls.rs` 内实现，满足 Gate 13）。

### Stage 1：系统监控与调度核心 Crate 搭建（`crates/shell-sysmon`）
- **目标**：构建低开销、线程安全、可独立单测的核心监控与调度引擎（所有生产文件 < 500 行，模块根 < 150 行）。
- **子模块拆分**：
  - `model.rs`：纯数据结构（`SystemSnapshot`、`ProcessRow`、`ProcessTreeNode`、`CpuTopology`、`GpuStats`、`DiskHealth`、`PortBinding`、`WaitChainNode`、`GovernorEvent`）。
  - `sys/`（**唯一含 `unsafe` 的子目录**）：
    - `process_query.rs`：`NtQuerySystemInformation` 进程与线程枚举、命令行/内存/IO 读取。
    - `inspect.rs`：按需单进程深度查询（句柄、加载模块、内存映射、等待链 `OpenThreadWaitChainSession`），带超时保护。
    - `hardware.rs`：CPU 逻辑核与 P/E 拓扑（`GetLogicalProcessorInformationEx`）、内存状态、DXGI/D3DKMT GPU 统计、磁盘吞吐与只读 NVMe/SMART。
    - `network.rs`：IP Helper API 端口表（TCP/UDP）与网卡吞吐。
    - `control.rs`：优先级、EcoQoS（`SetProcessInformation(ProcessPowerThrottling)`）、亲和性掩码、挂起/恢复、工作集裁剪（**绝不含 `TerminateProcess`**）。
  - `sampler.rs`：增量差分计算器（CPU%、IO 速率、60 点固定长度环形历史缓冲）+ 进程树拓扑构建 + 单核峰值检测。
  - `governor.rs`：移植 `wtm-policy` 纯安全决策算法（Dry-Run 审计、迟滞防抖、前台进程豁免、规则匹配与自动恢复）。
- **扩展 `shell-win32/src/controls.rs`**：新增 `terminate_process_tree_safely(root_pid, child_pids)`，复用 `is_protected_system_process` 逐个校验后安全终止。
- **验证**：纯安全采样差分/进程树/Governor Dry-Run 单元测试 + `architecture_lints`（重点验证 Gate 13 与 Gate 18）全绿。

### Stage 2：公共图表原语与图标补全（`macos-kit` & `shell-ui`）
- **目标**：在不破坏现有桌面小组件视觉回归的前提下，复用并升级 GPU 矢量图表与 `MacIcon`。
- **任务**：
  - 将 `shell-ui/src/widget_renderer/charts.rs` 的底层 `rune::canvas` 矢量曲线/进度环/分段条抽离为公共模块 `shell-ui/src/charts/`（支持双曲线、填充面积梯度、坐标网格与 Hover 数值提示）。
  - 在 `macos-kit/src/icons.rs` 补充 ~12 个监控专属 SF 矢量 `MacIcon`。
  - 复用（或若先落地则先行实现）`MacTable` / `MacOutlineView` 的虚拟视口切片能力，确保 500+ 进程高速刷新零丢帧。
  - 在 `macos-kit-studio` 增加 `NanoMonitor` Specimen 验证亮色 / 暗色 / Reduce Transparency 三态。

### Stage 3：NanoMonitor UI 视图重构（`shell-ui/src/monitor/`）
- **目标**：在 `#![forbid(unsafe_code)]` 下完整构建 macOS 27 Liquid Glass「活动监视器」界面。
- **子模块拆分**：
  - `state.rs`：当前页签、平铺/树形模式、排序列、搜索词、选中 PID、展开节点集合、采样间隔、底部曲线开关、检查器浮窗状态、确认弹窗状态。
  - `sidebar.rs`：悬浮玻璃侧栏（资源 5 项 + 诊断治理 2 项，支持微型实时指标徽章）。
  - `toolbar.rs`：顶部悬浮玻璃胶囊工具栏（检查/结束/限流、视图切换、刷新率下拉、即时搜索）。
  - `process_table.rs`：自适应列定义（随 CPU/内存/GPU/磁盘/网络切换）、圆角斑马纹、树形展开、EcoQoS 绿叶/状态徽章、进程应用图标槽。
  - `dashboard_drawer.rs`：底部可折叠实时仪表盘（CPU 60s 曲线 + 单核瓶颈条 + 内存压力条 + GPU/磁盘/网络摘要卡）。
  - `ports_view.rs` & `governor_view.rs`：监听端口表（一键定位进程/释放端口）与资源调度视图（Dry-Run 审计日志流 + 规则编辑器）。
  - `inspector.rs`：独立检查器 `MacUtilityPanel`（概览 / 线程 / 句柄 / 模块 / 等待链 / 规则六标签页）。
- **验证**：`shell-ui` 单元测试 + `--snap` 离线三态快照核验。

### Stage 4：设置页融合与四语国际化（`shell-win32` + `shell-ui` + `shell-app`）
- **目标**：完成 `NanoMonitorPreferences` 持久化、设置窗口独立分组、快捷键与热更新。
- **任务**：
  - `shell-win32` 新增 `NanoMonitorPreferences` 与 `ShortcutAction::OpenMonitor`。
  - `shell-ui` 追加 `MonitorGeneral`、`MonitorGovernor` 设置页、`NAVIGATION` 分组、`settings_search.rs` 索引与四语 i18n。
  - `shell-app/src/settings_window/` 接入数据拼装、保存、冲突校验与向 `NanoMonitor` / Governor 的实时广播。
- **验证**：`settings_and_gallery` 测试扩展并通过。

### Stage 5：宿主窗口、统一遥测总线与生态融合（`shell-app`）
- **目标**：打通惰性窗口、统一遥测源与全壳快捷入口。
- **任务**：
  - `shell-app/src/monitor_window/`：实现惰性窗口管理器与按需采集调度器：
    - **窗口关闭且 Governor 关闭时**：零全量进程快照、零句柄枚举、零 GPU 表面（完全遵循 NanoDock 零空闲开销原则）；
    - **窗口打开时**：仅启动当前可见页签所需的采样器（例如停留在 CPU 页时不轮询端口表与 NVMe 健康），窗口最小化自动降至暂停态；
    - **Governor 开启时**：以极低频轻量模式（如每 2s 仅采样 CPU 差分，不拉图标、不建 UI 树）在独立后台线程运行。
  - **生态入口打通**：
    - 顶栏 `monitor_icon` 遥测胶囊点击 → 打开/聚焦 `NanoMonitor`；
    - 径向菜单 `builtin:taskmgr` → 按配置路由至 `NanoMonitor`；
    - 全局快捷键 `OpenMonitor` 唤起/隐藏；
    - 进程右键“在文件中显示”→ 若已启用 `NanoFiles` 直接在 `NanoFiles` 中定位高亮，否则回退 `reveal_in_explorer`。

### Stage 6：性能压测、权限边界实测与全量门禁
- **压测与稳定性指标**：
  - 500 进程环境下，1s 采样频率时 NanoMonitor 自身 CPU 占用 < 1.5%（单核），内存增量 < 35 MB；
  - 窗口关闭且 Governor 关闭时，进程采样线程自动休眠，额外 CPU 占用 0%、静止渲染 `0 fps`；
  - 普通标准用户（非管理员）权限下：所有界面与操作零崩溃，受保护/提权进程优雅显示 `受限` 标识与清晰原因提示；
  - 连续开关窗口及检查器 50 次无内核 `HANDLE` / GDI / 显存泄漏。
- **全量验证命令**：
  - `cargo gc clippy -p <crate> --tests -- -D warnings`（逐 crate）
  - `cargo gc test -p <crate>`（逐 crate）
  - `cargo gc test -p shell-app --test architecture_lints`
  - `cargo gc check --workspace`
  - `--snap` 审查 `NanoMonitor` 主界面（CPU/内存/端口页）、检查器面板与设置页 `NanoMonitor` 分组的亮色 / 暗色 / Reduce Transparency 三态快照。

---

## 六、技术栈与性能保障措施

1. **按需分档采集（Tiered Sampling）**：将采集拆分为三档——L0（仅全局 CPU/内存/网速，供顶栏与小组件，极轻）、L1（全量进程差分，仅在窗口可见时启用）、L2（单进程句柄/模块/等待链/NVMe 健康，仅在用户主动打开检查器或磁盘页时按需触发一次），绝不做无意义的全量轮询。
2. **复用缓冲与零分配热路径**：`NtQuerySystemInformation` 复用持久化 `Vec<u8>` 缓冲区（仅在返回 `STATUS_INFO_LENGTH_MISMATCH` 时按需扩容），避免每秒反复分配数百 KB 堆内存。
3. **增量 Diff 推送 UI**：后台采样线程完成排序、过滤与历史环形缓冲更新后，仅发送不可变快照给 UI；在用户鼠标拖拽滚动条或打开右键菜单期间，冻结行顺序重排（仅更新数值）防止点错行误杀进程！
4. **GPU 矢量曲线零重排**：底部曲线使用固定长度 `VecDeque`（60 采样点）直接生成 `rune::Shape` 折线，不触发布局重算；开启 `Reduce Motion` 时取消曲线平滑过渡。
5. **严格 RAII 句柄管理**：`shell-sysmon/src/sys` 中所有 `OpenProcess` / `OpenThread` / WCT 会话句柄全部包装为 RAII Guard（复用或对齐 `shell-win32::raii::OwnedHandle` 模式），杜绝每秒高频采样造成的内核句柄泄漏。

---

## 七、潜在冲突与风险点（含规避预案）

| 风险类别 | 具体冲突 / 风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **`TerminateProcess` 违反 Gate 13 红线（高）** | `architecture_lints/explorer_guard.rs` 禁止 `controls.rs` 以外任何生产文件出现 `TerminateProcess`。直接移植 `wtm-sys` 强杀函数会导致门禁直接失败。 | `shell-sysmon` 严禁引入 `TerminateProcess`，所有结束进程/进程树调用统一路由至 `shell-win32::controls::terminate_pid_safely` 与新增的 `terminate_process_tree_safely`，天然获得 `explorer.exe` / `dwm.exe` / 自身 PID 强保护。 |
| **普通用户权限受限导致报错或空数据（高）** | NanoDock 默认免管理员运行，普通用户无法 `OpenProcess(PROCESS_QUERY_INFORMATION)` 访问 SYSTEM / PPL / 提权进程，句柄与命令行查询会返回 `ERROR_ACCESS_DENIED`。 | 采用分层降级查询：优先 `PROCESS_QUERY_LIMITED_INFORMATION`（标准用户可读取大部分进程路径与基础信息）；无权字段明确标记为 `AccessDenied` 并在 UI 显示锁图标与“需要管理员权限”提示，绝不 panic 或整表失败。 |
| **句柄 / 等待链查询卡死（高）** | Windows 枚举某些挂起/死锁进程的命名管道句柄（`NtQueryObject`）在历史版本中可能导致调用线程永久阻塞。 | 句柄名称查询与等待链查询严格隔离在独立带超时取消的专用检查线程中执行（单次超时 ≤ 800ms），并对已知高危同步管道类型跳过阻塞调用，绝不卡死采样线程或 UI 线程。 |
| **Governor 误限流关键应用或游戏反作弊冲突（中）** | 自动调整优先级/核心亲和性若误伤音视频 DAW、全屏游戏（带反作弊）或系统输入法进程，会导致卡顿或反作弊告警。 | ① 默认**关闭** Governor；② 首次开启强制默认 **Dry-Run 演练模式**；③ 内置不可限流安全白名单（系统进程、音频引擎、全屏前台进程、常见反作弊/输入法进程、NanoDock 自身）；④ 仅对连续超阈值 N 秒的后台非豁免进程温和施加 EcoQoS，窗口切回前台立即恢复原优先级。 |
| **列表高频重排导致用户点错进程误杀（中）** | 按 CPU% 实时排序时，进程行每秒上下跳动，用户点击“结束进程”瞬间可能误点到刚跳上来的无辜进程。 | ① 右键菜单打开、鼠标悬停操作按钮或弹出确认 Sheet 期间自动锁定排序与目标 `(PID, CreationTime)` 二元组；② 执行终止前校验 PID 与创建时间完全匹配（防 PID 复用误杀新进程）；③ 默认开启结束前 `MacAlertSheet` 二次确认。 |
| **与 NanoFiles 并行规划时的设置索引冲突（低）** | 两份计划均需向 `shell-ui/src/settings_window.rs` 的 `PAGES` 尾部追加索引，若不同步可能导致索引冲突。 | 遵循“按实际合入主分支顺序尾部追加、合入后索引永久冻结”原则，并通过 `settings_and_gallery` 与 `architecture_lints` 锁定深链索引回归测试。 |
| **GPU / NVMe 遥测兼容性差异（低）** | 部分老旧核显、虚拟机或受限磁盘驱动不支持 D3DKMT 细粒度引擎计数或 NVMe IOCTL 健康读取。 | 硬件能力在首次探测时缓存可用性位掩码；不支持项自动隐藏对应子指标并零重试开销，不产生持续错误日志刷屏。 |

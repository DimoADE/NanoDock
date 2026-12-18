# NanoSearch（基于 `wangfu91/usn-journal-rs`）全局瞬时文件搜索引擎融合设计方案

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：基于 **`wangfu91/usn-journal-rs`（MIT，纯 Rust）** 的 Windows NTFS/ReFS MFT 枚举与 USN 变更日志引擎，融合 **Everything**、**UltraFastFileSearch (UFFS)** 与 **Cardinal** 的核心架构优势，在 NanoDock 中构建原生内置全局文件搜索引擎（命名为 **NanoSearch**）。采用 NanoDock 统一的 `Rune` + `macos-kit` Liquid Glass 视觉体系重塑交互界面，零独立设置窗口，并同时赋能 **独立 NanoSearch 窗口**、**Spotlight（`Alt+Q`）** 与 **NanoFiles** 子目录极速搜索。

---

## 目录

- [一、总体架构与融合原则](#一总体架构与融合原则)
  - [1.1 架构定位与三端融合目标](#11-架构定位与三端融合目标)
  - [1.2 NanoDock 工程红线对齐（`architecture_lints`）](#12-nanodock-工程红线对齐architecture_lints)
  - [1.3 五层 Crate 职责拓扑](#13-五层-crate-职责拓扑)
- [二、基于 `wangfu91/usn-journal-rs` 的深度改造与类 Everything 借鉴](#二基于-wangfu91usn-journal-rs-的深度改造与类-everything-借鉴)
  - [2.1 引入策略决策：内化适配 vs 直接依赖](#21-引入策略决策内化适配-vs-直接依赖)
  - [2.2 对 `usn-journal-rs` 的 6 项核心改造](#22-对-usn-journal-rs-的-6-项核心改造)
  - [2.3 借鉴其他类 Everything 项目的 6 项优良设计](#23-借鉴其他类-everything-项目的-6-项优良设计)
- [三、核心引擎与数据结构详细设计（`crates/shell-search`）](#三核心引擎与数据结构详细设计cratesshell-search)
  - [3.1 三档自适应运行架构（兼顾免提权与满血极速）](#31-三档自适应运行架构兼顾免提权与满血极速)
  - [3.2 百万级文件紧凑内存索引设计](#32-百万级文件紧凑内存索引设计)
  - [3.3 双阶段元数据策略（破解 `FSCTL_ENUM_USN_DATA` 无大小/时间难题）](#33-双阶段元数据策略破解-fsctl_enum_usn_data-无大小时间难题)
  - [3.4 Everything 风格查询 DSL 与多线程打分管线](#34-everything-风格查询-dsl-与多线程打分管线)
  - [3.5 索引持久化快照（`NSIDX01`）与 USN 断点恢复状态机](#35-索引持久化快照nsidx01与-usn-断点恢复状态机)
  - [3.6 提权服务 `nanosearch-svc` 与 Named Pipe 安全通信协议](#36-提权服务-nanosearch-svc-与-named-pipe-安全通信协议)
- [四、UI 重构与 NanoDock 视觉体系适配（Liquid Glass）](#四ui-重构与-nanodock-视觉体系适配liquid-glass)
  - [4.1 NanoSearch 独立主窗口布局蓝图](#41-nanosearch-独立主窗口布局蓝图)
  - [4.2 三端生态无缝联动设计](#42-三端生态无缝联动设计)
  - [4.3 `macos-kit` 组件与 `MacIcon` 复用映射](#43-macos-kit-组件与-macicon-复用映射)
  - [4.4 亮色 / 暗色 / Reduce Transparency 三态与动效规范](#44-亮色--暗色--reduce-transparency-三态与动效规范)
- [五、设置页面、快捷键与安装包融合方式](#五设置页面快捷键与安装包融合方式)
  - [5.1 配置模型融合（`Preferences`）](#51-配置模型融合preferences)
  - [5.2 设置窗口独立分组接入（零独立设置窗口）](#52-设置窗口独立分组接入零独立设置窗口)
  - [5.3 快捷键与径向菜单融合](#53-快捷键与径向菜单融合)
  - [5.4 安装包（`NanoDock.iss`）与服务生命周期管理](#54-安装包nanodockiss与服务生命周期管理)
- [六、分阶段可落地执行计划（Stage 0 – Stage 6）](#六分阶段可落地执行计划stage-0--stage-6)
- [七、性能指标 SLA、安全边界与潜在风险预案](#七性能指标-sla安全边界与潜在风险预案)

---

## 一、总体架构与融合原则

### 1.1 架构定位与三端融合目标

目前 NanoDock 内存在两套分散且能力有限的本地检索路径：
1. **Spotlight（`shell-win32/src/indexer.rs` + `shell-app/src/spotlight/`）**：仅索引应用程序、打开窗口、计算器与内置系统命令，尚无全盘文件秒搜能力；
2. **NanoFiles 目录搜索（`shell-files/src/fs_listing/search.rs`）**：基于 `enumerate_raw_dir` 的按需 BFS 递归遍历，深层目录耗时数秒至数十秒。

**NanoSearch** 的定位不是一个孤立的“外挂小工具”，而是 NanoDock 统一的**本地文件瞬时索引与检索底座**，一次索引同时服务三个触点：
- **触点 1：NanoSearch 独立主窗口**（默认 `Alt+F`）—— 对标 Everything 的专业级全盘瞬时检索工作台，支持高级语法过滤、多维排序、文件快速预览（Quick Look）、右键菜单、批量复制/拖拽。
- **触点 2：Spotlight（`Alt+Q`）文件结果增强** —— 保持应用/窗口/计算器/命令高优先级，在下方实时追加毫秒级文件命中条目，支持一键移交查询词至 NanoSearch 查看全量结果。
- **触点 3：NanoFiles（`shell-files`）目录搜索加速** —— 当用户在 NanoFiles 中搜索已索引 NTFS/ReFS 卷下的目录时，直接通过 `parent:<dir>` 走 NanoSearch 毫秒返回；网络盘或未索引卷无缝回退原有 BFS。

### 1.2 NanoDock 工程红线对齐（`architecture_lints`）

接入 NanoDock 必须严格通过 `cargo gc test -p shell-app --test architecture_lints` 全量门禁：

- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit` 等纯 UI crate 严禁任何 `windows*` 依赖，保留 `#![forbid(unsafe_code)]`。
- **Gate 2（`crate_deps.rs`）**：严禁引入任何竞争性 UI/窗口框架，前端 100% 使用 vendored `Rune` + `macos-kit` + `macos-optical`。
- **Gate 13 & 14（`explorer_guard.rs`）**：严禁触碰 `explorer.exe` 与 `Winlogon` 注册表，严禁在 `shell-win32/src/controls.rs` 以外引入 `TerminateProcess`。
- **Gate 15（`crate_deps.rs`）**：工作区内所有 crate 的 `windows*` 依赖必须写成 `{ workspace = true }` 对齐 `0.62`；`shell-win32` 保持与 WinRT 解耦。
- **Gate 16–19（`ui_invariants.rs`）**：`apply_bento_card_border` 仅限控制中心；`HostBackdrop` 窗口剥离 `WS_EX_LAYERED`；绝不向 `os_services/thread_pool.rs` 的 MTA 池投递 STA COM（`IContextMenu` / OLE 拖放统一复用 `shell-files` 的独立 STA Worker 或独立通道）。
- **Size Budget（`size_budget.rs`）**：单生产文件严格 ≤ 1,000 行（建议目标 ≤ 450 行）；模块根文件（`mod.rs` / `lib.rs`）≤ 200 行且不含 `fn` 函数体或 `impl` 块；禁止编号命名；严禁新增 `#[allow(clippy::too_many_lines)]`。
- **开源协议纪律**：NanoDock 为 **MIT**；`wangfu91/usn-journal-rs` 为 **MIT**（完全兼容）；参考 `UFFS`（MPL-2.0）或 `naaive/orange`（GPL-3.0）时仅吸收架构思想与算法设计，**绝不复制任何 GPL/MPL 源码**。

### 1.3 五层 Crate 职责拓扑

| 层级 | 目标 Crate / 模块 | 依赖与安全约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **1. 纯领域视图层** | `crates/shell-ui/src/search/` | `#![forbid(unsafe_code)]`，零 `windows*` | `NanoSearchState`、搜索栏（含语法胶囊/即时纠错）、类型筛选条、虚拟化结果表格（命中高亮）、可选右侧预览检查器、状态栏（索引模式与一键提权引导）、快捷键路由、四语 i18n、设置页 `NanoSearch` 新分组 |
| **2. 设计系统层** | `crates/macos-kit/` | `#![forbid(unsafe_code)]`，零 `windows*` | 复用 `MacWindowChrome`、`MacTrafficLights`、`MacToolbarGroup`、`MacTable` 虚拟视口切片、`MacMenu`、`MacPopover`、`MacAlertSheet`、`MacTooltip`；在 `MacIcon` 补充少量搜索语法/索引状态矢量图标 |
| **3. 搜索引擎核心层（新增）** | `crates/shell-search/` | 仅使用 `windows* = { workspace = true }`；`unsafe` 严格隔离在 `usn/` 与 `ipc/` 子模块 | 改造融合后的 `usn/`（MFT 枚举 + USN 增量监听）、`index/`（紧凑内存池与父子树索引）、`query/`（Everything 风格 DSL 解析 + 并发打分 + 拼音首字母匹配）、`hydrate/`（懒元数据水合）、`snapshot/`（`NSIDX01` 快照持久化）、`fallback/`（免提权并发扫描 + `notify` 增量）、`ipc/`（Named Pipe 客户端与服务管理） |
| **4. 可选提权服务层（新增）** | `crates/nanosearch-svc/` | 独立轻量二进制（`< 2MB`），仅依赖 `shell-search` 最小特征集 + `windows*` + `windows-service` | 以 `LocalSystem` 运行的极简只读 Windows Service：唯一职责是打开 NTFS/ReFS 卷句柄、执行 `FSCTL_ENUM_USN_DATA` 与 `FSCTL_READ_USN_JOURNAL`，并通过带严格 ACL 的本地 Named Pipe 向当前登录用户流式推送初始快照与实时变更帧（不承载查询 UI 与重状态，极致低占用） |
| **5. 宿主与生态集成层** | `crates/shell-app/src/search_window/` | 复用 `shell-compositor`、`shell-win32`、`shell-files` | 惰性窗口宿主管理、引擎常驻调度（后台仅维持轻量内存索引与零渲染状态）、与 Spotlight / NanoFiles / Dock / 径向菜单 / 全局快捷键 / 设置窗口联动、OLE 跨进程拖出与 `shell-files` STA 右键菜单复用 |

---

## 二、基于 `wangfu91/usn-journal-rs` 的深度改造与类 Everything 借鉴

### 2.1 引入策略决策：内化适配 vs 直接依赖

| 方案 | 优点 | 缺陷与 NanoDock 冲突点 |
| :--- | :--- | :--- |
| **方案 A：直接通过 crates.io 引入 `usn-journal-rs = "0.5"`** | 上游同步方便，接入快 | ① 每次迭代 `UsnEntry` 均堆分配 `OsString`（100 万文件 = 100 万次独立分配），冷扫耗时和内存峰值显著偏高；② 内部可能引入不同版本的 `windows` / `windows-sys` 导致编译膨胀；③ 阻塞监听 USN 时难以用 `CancelIoEx` 毫秒优雅退出；④ 自带 `PathResolver` 走 `OpenFileById` 不适合海量瞬时建树 |
| **方案 B（推荐）：保留 MIT 许可声明，内化改造核心模块至 `crates/shell-search/src/usn/`** | ① 100% 对齐 workspace `windows = { workspace = true }` (`0.62`)，**彻底消除多版本 Windows 绑定并满足 Gate 15**；② 零分配回调直写 `StringArena`，冷扫提速 2x+、内存砍半；③ 原生支持 Overlapped `CancelIoEx` 秒退与可移动磁盘安全卸载；④ 完整保留 `usn-journal-rs` 久经验证的安全抽象设计（`Volume`/`UsnJournal`/`Mft`/`Fid`/`UsnReason`/`JournalIterOptions`）与上游 MIT License 归属文件 `THIRD_PARTY_NOTICES` | 需维护约 ~900 行封装代码（稳定且 Win32 FSCTL 协议二十年不变，维护成本极低） |

> **决策结论**：采用 **方案 B（基于 `wangfu91/usn-journal-rs` 0.5 源码蓝本进行 MIT 合规内化改造）**，将改造后的安全 FSCTL 封装隔离在 `crates/shell-search/src/usn/` 中，并保留其清晰的类型安全模型（`Fid`、`Usn`、`UsnReason`、`Volume`、`JournalIterOptions`）。

### 2.2 对 `usn-journal-rs` 的 6 项核心改造

1. **零堆分配流式解析（Zero-Alloc Streaming Visitor）**
   - 原版 `usn-journal-rs` 迭代器每条记录都会构造 `UsnEntry { file_name: OsString, ... }`。
   - **改造**：提供 `for_each_mft_record` 与 `for_each_usn_record` 回调式批量消费接口，直接把内核缓冲区中的 UTF-16 `&[u16]` 文件名切片原地转码写入预分配的 `StringArena` 字节池，并同步生成小写 ASCII/Unicode 折叠键与拼音首字母键，**消除 100 万次以上小对象堆分配**。
   - 增大 `DeviceIoControl` 缓冲区至 `256 KiB – 1 MiB`（页对齐复用），大幅降低用户态/内核态切换次数。

2. **绕开 `PathResolver::OpenFileById`，改用内存父链建树**
   - 原版 `PathResolver` 对每条记录调用 `OpenFileById` + `GetFinalPathNameByHandleW`，在 100 万文件场景下会触发百万次内核 I/O，耗时数十秒。
   - **改造**：索引构建期**严禁调用 `OpenFileById`**。仅记录 `(fid, parent_fid, name_span, attrs)`，查询命中后按 `parent_fid` 指针链在纯内存中向上回溯拼接完整路径（纳秒级、零系统调用），单次完整展示路径仅对 Top-N 可视结果构建。

3. **完整暴露 `USN_JOURNAL_DATA_V2` 与断点/溢出自愈**
   - 显式封装 `FSCTL_QUERY_USN_JOURNAL` 返回的完整结构：`usn_journal_id`、`first_usn`、`next_usn`、`lowest_valid_usn`、`max_usn`、`min_supported_major_version`、`max_supported_major_version`。
   - **自愈闭环**：
     - 卷尚未启用 USN Journal（`ERROR_JOURNAL_NOT_ACTIVE`）→ 提供可选自动 `FSCTL_CREATE_USN_JOURNAL`（默认 32MB 最大容量 / 4MB 增量）或在用户拒绝时无缝降级；
     - 快照记录的 `usn_journal_id != current.usn_journal_id` 或 `saved_usn < lowest_valid_usn` 或读取返回 `ERROR_JOURNAL_ENTRY_DELETED`（日志回绕）→ 自动丢弃旧卷快照并触发增量单卷 MFT 重扫。

4. **Overlapped 异步等待 + `CancelIoEx` 瞬时关闭与卷热拔出保护**
   - 打开卷句柄时启用 `FILE_FLAG_OVERLAPPED`，监听 `FSCTL_READ_USN_JOURNAL` 时使用 `BytesToWaitFor = 1` + `Timeout = 0` 进入内核事件休眠（空闲 CPU 严格 `0.0%`）。
   - 服务停止或收到 `WM_DEVICECHANGE`（`DBT_DEVICEQUERYREMOVE` 安全弹出移动硬盘通知）时，调用 `CancelIoEx` 毫秒唤醒阻塞线程并**立即释放卷句柄**，彻底避免“移动硬盘被占用无法安全弹出”的顽疾。

5. **NTFS 变更事件合并与硬链接/重命名状态机**
   - 处理 USN 记录时遵循 Everything 验证过的事务语义：
     - 监听 `FILE_CREATE`、`FILE_DELETE`、`RENAME_OLD_NAME`、`RENAME_NEW_NAME`、`DATA_OVERWRITE`、`DATA_EXTEND`、`DATA_TRUNCATION`、`BASIC_INFO_CHANGE`、`HARD_LINK_CHANGE`、`CLOSE`。
     - 对高频写盘（如 `cargo build`、日志刷盘）按 `50ms` 微批合并（coalescing），避免每次写字节都锁索引。
     - 正确处理 `RENAME_NEW_NAME`（同时支持同目录改名与跨目录移动——即 `parent_fid` 变化）、以及 `HARD_LINK_CHANGE`（若文件存在多硬链接，按 `(fid, parent_fid, name)` 复合策略或回查 `FindFirstFileNameW` 保持一致性）。

6. **统一 64-bit NTFS 与 128-bit ReFS `Fid` 压缩映射**
   - 保留 `usn-journal-rs` 对 NTFS 64-bit（`USN_RECORD_V2`）与 ReFS 128-bit（`USN_RECORD_V3`）的双支持；但在内存主索引中，将外部 `Fid` 通过单卷哈希表映射为紧凑的 **`NodeId(u32)`**（单卷最高支持 42 亿节点），大幅压缩内部父子引用与排序索引体积。

### 2.3 借鉴其他类 Everything 项目的 6 项优良设计

| 参考来源 | 借鉴的优良设计 | 在 NanoSearch 中的具体落点 |
| :--- | :--- | :--- |
| **Everything（voidtools）** | ① 轻量级只读服务分离 UAC；② 极简高效的查询语法 DSL（空格 AND、`|` OR、`!` NOT、`ext:`、`path:`、`size:`、`dm:`、`regex:`）；③ 常用打开频次（Run Count）加权置顶；④ 懒元数据水合策略 | 成为 NanoSearch 的核心交互与工程骨架（详见第三章） |
| **UltraFastFileSearch (UFFS)**（架构思路） | ① **SoA（Structure of Arrays）+ 连续 String Pool** 紧凑内存模型，极大提升 CPU L1/L2 Cache 命中率；② 索引快照二进制持久化，冷启动秒恢复 | 应用于 `crates/shell-search/src/index/` 与 `NSIDX01` 快照格式 |
| **Cardinal**（MIT，~1.8k★） | ① 命中字符跨度（Match Spans）返回供 UI 精准加粗高亮；② 极低延迟增量打字取消（Generation Counter）；③ 现代 macOS 风格类型筛选胶囊与虚拟滚动列表体验 | 应用于 `shell-search/src/query/` 响应模型与 `shell-ui/src/search/` 列表渲染 |
| **NanoDock 自研 Spotlight（`shell-win32/src/indexer.rs`）** | 已内置 `extract_pinyin_initials` 中文拼音首字母提取与 `fuzzy_score` | 直接复用到 NanoSearch 文件名匹配层：输入 `bg` 或 `xmjh` 即可毫秒匹配 `报告.docx` / `项目计划.xlsx`（超越原生 Everything 的中文体验） |
| **NanoFiles（`shell-files`）** | 已有 `Quick Look` 预览解码器、`RNICON01` 文件类型/缩略图磁盘缓存、独立 STA Shell 右键菜单与 OLE 拖拽体系 | NanoSearch 零重复造轮子，直接复用全部文件预览、图标与系统交互能力 |

---

## 三、核心引擎与数据结构详细设计（`crates/shell-search`）

### 3.1 三档自适应运行架构（兼顾免提权与满血极速）

由于 NanoDock 安装包 [NanoDock.iss](file:///C:/Users/18190/orca/projects/NanoDock/packaging/windows/NanoDock.iss#L47) 采用 `PrivilegesRequired=lowest`（支持无管理员单用户免安装/绿色运行），NanoSearch **绝不能强制要求整个 NanoDock 以管理员身份运行**（否则会破坏 OLE 拖拽 UIPI 隔离与普通用户生态）。设计**三档自适应后端**：

```text
                        ┌─────────────────────────────────────────┐
                        │     NanoDock (shell-app, 普通用户态)     │
                        │  ┌───────────┐ ┌──────────┐ ┌────────┐ │
                        │  │NanoSearch │ │Spotlight │ │NanoFiles│ │
                        │  │  Window   │ │ (Alt+Q)  │ │ Search │ │
                        │  └─────┬─────┘ └────┬─────┘ └────┬───┘ │
                        │        └────────────┼────────────┘     │
                        │                     ▼                  │
                        │        crates/shell-search Engine      │
                        │   (内存索引 + 查询引擎 + 懒水合 + 快照)   │
                        └─────────────────────┬──────────────────┘
                                              │ 自动探测后端优先级
             ┌────────────────────────────────┼────────────────────────────────┐
             ▼ Tier A (首选满血)               ▼ Tier B (管理员直连)             ▼ Tier C (免提权兜底)
  ┌─────────────────────────┐      ┌─────────────────────────┐      ┌─────────────────────────┐
  │   nanosearch-svc.exe    │      │  进程内直连 usn/ 模块     │      │   fallback/ 目录扫描器    │
  │ Windows Service (System)│      │ (仅当进程已提权时启用)    │      │ FindFirstFileExW 并行扫  │
  │  只读 MFT + USN 变更流   │      │  FSCTL_ENUM_USN_DATA    │      │ + notify="8" 增量监听    │
  │  Named Pipe (Strict ACL)│      │  + READ_USN_JOURNAL     │      │ + 聚焦用户目录/可配置卷   │
  └─────────────────────────┘      └─────────────────────────┘      └─────────────────────────┘
```

- **Tier A（满血推荐模式）**：检测到 `NanoSearchService` 已安装并运行 → 连接本地 Named Pipe，接收各 NTFS/ReFS 卷的初始 MFT 紧凑流与实时 USN 变更帧，**无 UAC 弹窗、毫秒级冷扫、实时跟踪、内存索引留在用户态 `shell-search` 进程内（服务本体常驻内存 < 5MB）**。
- **Tier B（管理员直连模式）**：未安装服务但 `shell-app.exe` 当前进程已具备管理员令牌（`TokenElevation`）→ 直接在进程内后台线程驱动 `usn/` 模块。
- **Tier C（免提权便携降级模式）**：既无服务也无管理员权限 → **零报错开箱即用**，默认并行扫描用户主目录（桌面/文档/下载/图片/项目目录及用户自定义根路径），结合 `notify = "8"` 实时增量监听与 `NSIDX01` 磁盘缓存；并在 NanoSearch 状态栏优雅展示「便携索引模式 · 点击启用 NTFS 秒级全盘索引」引导按钮。

### 3.2 百万级文件紧凑内存索引设计

针对 100 万–300 万文件规模，严格控制内存占用（目标 **100 万文件 ≤ 110 MB RAM**）并最大化连续内存扫描速度：

```rust
/// 紧凑节点句柄：高 6 位为卷 ID（最多 64 卷），低 26 位为卷内节点索引（单卷最高 6,710 万节点）。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlobalNodeId(pub u32);

/// 连续 UTF-8 字节池，避免百万级独立 String 堆分配与指针碎片。
pub struct StringArena {
    bytes: Vec<u8>, // 原始大小写 UTF-8 文件名拼接区
}

/// 单卷紧凑索引（SoA 结构：热字段连续排布，搜索阶段只扫热数组）。
pub struct VolumeIndex {
    pub volume_id: u8,
    pub mount_point: String,        // 例如 "C:\\"
    pub volume_guid: String,
    pub fs_kind: VolumeFsKind,      // Ntfs | Refs | FallbackWalk
    pub usn_journal_id: u64,
    pub last_usn: i64,

    // ---- 核心热数据（与 NodeId 下标一一对应）----
    pub arena: StringArena,
    pub lower_arena: StringArena,   // 预折叠小写 ASCII/UTF-8 字节池，查询零分配
    pub name_spans: Vec<NameSpan>,  // { offset: u32, len: u16, flags: u16 } = 8B
    pub parent_ids: Vec<u32>,       // 父节点下标（u32::MAX 表示卷根）= 4B
    pub ext_ids: Vec<u16>,          // 扩展名驻留表 ID（0=无扩展名/目录，ext: 过滤 O(1) 比对）= 2B
    pub attr_bits: Vec<u16>,        // is_dir / is_hidden / is_system / is_deleted / has_non_ascii = 2B

    // ---- 按需/可选辅助映射 ----
    pub fid_to_node: HashMap<FidKey, u32>, // 仅用于 USN 增量定位，采用 FxHash
    pub pinyin_index: HashMap<u32, u32>,   // 仅对含汉字的文件名（has_non_ascii=1）存储拼音首字母切片
    pub meta_cache: Vec<LazyMeta>,         // { size: u64, mtime_100ns: i64, state: u8 } 按需懒分配
}
```

**内存占用精确测算（以 1,000,000 文件为例）**：
- `name_spans` (8B) + `parent_ids` (4B) + `ext_ids` (2B) + `attr_bits` (2B) = **16 MB**；
- `arena`（平均文件名 24B）+ `lower_arena`（24B）= **48 MB**；
- `fid_to_node`（8B key + 4B val + 负载因子）≈ **24 MB**；
- 汉字拼音索引（假设 20% 含中文）≈ **6 MB**；
- 懒元数据缓存（默认稀疏表 `HashMap<u32, FileMeta>` 仅缓存被访问/视口行，全量水合前 ≈ **2 MB**）；
- **总计约 96 MB**（100 万文件），且支持按排除规则（如 `\$Recycle.Bin`、`C:\Windows\WinSxS`、`node_modules`、`.git\objects` 可选配置）进一步缩减至 **~50–70 MB**。

### 3.3 双阶段元数据策略（破解 `FSCTL_ENUM_USN_DATA` 无大小/时间难题）

`FSCTL_ENUM_USN_DATA` 返回的 `USN_RECORD_V2/V3` **不包含文件大小，且枚举阶段时间戳不可靠**。NanoSearch 采用成熟的双阶段策略：

1. **Phase A（默认标配：零开销索引 + 视口极速水合）**
   - MFT 枚举阶段仅建立 `文件名 + 父子路径 + 属性 + 扩展名` 索引（**100 万文件冷扫 1.0–2.5 秒完成**）。
   - **视口即时水合（Viewport Hydration）**：当 UI 虚拟表格渲染可见的 `start..end`（约 30 行）时，若某行未缓存元数据，后台水合线程批量调用 Win32 `GetFileAttributesExW`（单批 30 个文件耗时 `< 1.5 ms`），异步回填 `size_bytes` 和 `modified_utc` 并通知 UI 局部重绘。
   - **按需全量水合**：当用户输入 `size:>100mb`、`dm:today` 或点击表头按“大小 / 修改日期”排序时，仅对**当前匹配候选集**（若结果 ≤ 20,000 条耗时仅数十毫秒）并发批量读取元数据，并在顶栏显示平滑加载细线；USN 收到 `DATA_EXTEND / DATA_OVERWRITE / BASIC_INFO_CHANGE` 时精准失效对应节点的 `meta_cache` 条目。
2. **Phase B（远期预留扩展：`MftSource` Trait 对接原始 `$MFT` 解析）**
   - 在 `usn/` 中抽象 `trait VolumeScanner`，当前默认实现 `FsctlUsnScanner`（兼容 NTFS + ReFS）。
   - 预留可选 `RawNtfsMftScanner` 扩展位：后续如需百万级全盘瞬时按大小/时间排序，可直接解析 `$MFT` 中的 `$STANDARD_INFORMATION` 与 `$DATA` 属性一次性填满 `meta_cache`，ReFS 卷自动无缝回退 `FsctlUsnScanner`。

### 3.4 Everything 风格查询 DSL 与多线程打分管线

#### 1. 查询语法规范（`crates/shell-search/src/query/parser.rs`）

完全对齐 Everything 核心习惯，并针对中文与开发者场景增强：

| 语法类别 | 示例 | 语义说明 |
| :--- | :--- | :--- |
| **空格（逻辑 AND）** | `nano plan md` | 同时包含 `nano`、`plan`、`md`（默认不区分大小写） |
| **竖线（逻辑 OR）** | `*.png \| *.jpg` | 满足任一分支，优先级高于空格或支持括号分组 `(a \| b) c` |
| **感叹号（逻辑 NOT）** | `report !temp !backup` | 排除包含 `temp` 或 `backup` 的条目 |
| **双引号（精确词组）** | `"Program Files"` | 含空格的精确连续子串 |
| **通配符** | `2026*.pdf`、`img_??.png` | `*` 匹配任意字符，`?` 匹配单字符 |
| **路径匹配** | `path:projects\NanoDock` 或含 `\` 自动启用 | 当词元包含 `\` 或显式 `path:` 时匹配完整路径，否则仅匹配文件名（极大提速） |
| **扩展名过滤** | `ext:rs;toml;md` | 直接比对 `ext_ids: Vec<u16>`，**O(1) 整数比较** |
| **类型限定** | `file:`、`folder:`、`doc:`、`pic:`、`video:`、`audio:`、`zip:`、`exe:` | 内置类型宏（与顶部筛选胶囊双向同步） |
| **范围过滤** | `size:>50mb`、`size:1mb..10mb`、`dm:today`、`dm:last7d`、`dm:2026-12` | 触发候选集元数据水合后精确过滤 |
| **父目录限定** | `parent:"C:\Users\18190\Downloads"`、`depth:<=2` | **直接供给 NanoFiles 子目录极速搜索** |
| **正则表达式** | `regex:^IMG_\d{4}\.png$` | 可选开启 `regex-lite`（纯 Rust 轻量正则引擎），内置最大步数保护防 ReDoS |
| **中文拼音首字母** | `xmjh` → `项目计划.docx` | 复用 NanoDock 现有拼音首字母映射（可在设置中开关），纯 ASCII 查询自动尝试拼音首字母加权 |

#### 2. 并发执行与相关度打分管线（`crates/shell-search/src/query/executor.rs`）

1. **快照无锁读 + 代际取消**：主索引采用按卷分片的 `RwLock<Arc<VolumeIndex>>` 或不可变段 + 增量 delta 缓冲；每次键盘输入递增 `query_generation: AtomicU64`，匹配循环每检查 4,096 个节点检测一次 `generation` 是否过期，旧查询 0.1ms 内立即中止。
2. **快路径剪枝**：
   - 先用 `attr_bits`（`file:`/`folder:`/排除隐藏）和 `ext_ids`（`ext:`）做纯整数位过滤；
   - 仅当存在 `path:` / `parent:` 时才回溯 `parent_ids` 链，避免无谓路径拼接；
   - 使用多线程按块（每块 32,768 节点）并行扫描 `lower_arena` 连续字节块，单核吞吐可达 > 500 MB/s，100 万文件全量字面匹配耗时 **< 15 ms**。
3. **智能综合排序（默认按相关度，可切换名称/路径/大小/修改日期/类型）**：
   - 精确文件名匹配 > 前缀匹配 > 词边界匹配 > 子串匹配 > 拼音首字母匹配；
   - 叠加 **Run Count（历史打开频次）** 权重（持久化至 `%APPDATA%\rune-mac-shell\search-frecency.json`，最近常开文件自然置顶）；
   - 顶层截断（默认返回前 200,000 条 ID 列表供虚拟滚动，UI 仅实例化可视区 ±10 行）。

### 3.5 索引持久化快照（`NSIDX01`）与 USN 断点恢复状态机

为避免每次重启电脑都重新全盘冷扫，索引落盘至 `%LOCALAPPDATA%\rune-mac-shell\nanosearch\index.nsidx`：

```text
[Header 64B]  magic="NSIDX01\0" | schema_ver:u32 | flags:u32 | volume_count:u16 | crc32:u32 | saved_utc:i64
[Volume #0]   mount_len + mount | volume_guid | usn_journal_id:u64 | last_usn:i64 | node_count:u32
              | arena_bytes (可选轻量 LZ4/Deflate 压缩或原始 mmap) | spans | parent_ids | ext_table | ext_ids | attr_bits
[Volume #N]   ...
```

**启动恢复流程（目标冷启动 < 300 ms 可查询）**：
1. 后台加载 `index.nsidx` 并校验头 Magic 与 CRC32（损坏则安全忽略并重建）；
2. 并行向每卷查询当前 `FSCTL_QUERY_USN_JOURNAL`：
   - 若 `usn_journal_id` 一致且 `last_usn >= lowest_valid_usn` → **直接可用旧索引立即响应用户搜索**，同时后台从 `last_usn` 增量追平关机期间的 USN 变更（通常几十毫秒完成）；
   - 若 `usn_journal_id` 变化或 `last_usn` 已回绕失效 → 自动对该卷发起一次 MFT 全量重建（其他健康卷不受影响）；
3. 每隔 15 分钟（仅在有变更且系统空闲时）及程序优雅退出时原子写盘（写临时文件 + `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`，防止断电损坏）。

### 3.6 提权服务 `nanosearch-svc` 与 Named Pipe 安全通信协议

- **极简职责原则**：`nanosearch-svc.exe` 不解析查询 DSL、不存拼音表、不做 UI，**仅作为“受控只读 NTFS/ReFS MFT & USN 读取代理”**，常驻内存控制在 **< 5 MB**、空闲 CPU **0.0%**。
- **通信通道**：Windows Named Pipe `\\.\pipe\NanoDock.NanoSearch.v1`，采用长度前缀 + 紧凑二进制帧（`u32 len + u8 op + payload`）：
  - `C -> S`：`Hello(protocol_ver)`、`ListVolumes`、`EnumMft(volume_guid)`、`SubscribeUsn(volume_guid, journal_id, start_usn)`、`Unsubscribe(volume_guid)`；
  - `S -> C`：`VolumeList`、`MftChunk(批量 packed 记录)`、`MftDone(journal_id, next_usn)`、`UsnBatch(变更帧)`、`JournalInvalidated(reason)`、`VolumeRemoved(volume_guid)`。
- **最小权限与安全加固（ACL）**：
  - 管道创建时显式传入 `SECURITY_ATTRIBUTES` + SDDL：`D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)`（仅允许 `LocalSystem`、`Administrators` 与当前**本机交互式登录用户 `INTERACTIVE`** 连接，彻底拒绝网络匿名访问与远程命名管道连接 `PIPE_REJECT_REMOTE_CLIENTS`）；
  - 协议严格只读：服务端**不暴露任何文件读内容、写入、删除、改权限或进程执行接口**，从架构根源杜绝本地提权（LPE）攻击面。

---

## 四、UI 重构与 NanoDock 视觉体系适配（Liquid Glass）

### 4.1 NanoSearch 独立主窗口布局蓝图

延续 NanoFiles 的液态玻璃现代 macOS 桌面语言，但突出 **Everything 的高信息密度与键盘零鼠标操作效率**（打开即聚焦输入框，输入即出结果，上下键选行，`Enter` 打开，`Ctrl+Enter` 在 NanoFiles 定位，`Space` 触发 Quick Look）：

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●   ╭───────────────────────────────────────────────────────────╮  [◧] ⚙ │ ← 54pt 悬浮玻璃搜索顶栏
│         │ Q  输入文件名、拼音首字母或语法 (ext:rs size:>1mb)... [✕]  │        │   (圆角胶囊输入框 + 实时语法提示)
│         ╰───────────────────────────────────────────────────────────╯        │
│  [ 全部 ] [ 文件夹 ] [ 文档 ] [ 图片 ] [ 视频 ] [ 音频 ] [ 压缩包 ] [ 应用 ]  │ ← 32pt 类型筛选胶囊条
│──────────────────────────────────────────────────────────────────────────────│
│ 名称                   │ 路径                      │ 大小    │ 修改日期 ▾     │ ← 28pt Sticky 可调宽表头
│────────────────────────┴───────────────────────────┴─────────┴───────────────┤
│  [ico] nanofiles-**integration**-plan.md │ ...\NanoDock\docs │ 28 KB  │ 今天 14:30 │ ← 高亮命中子串 + 柔和圆角斑马纹
│ ╭──────────────────────────────────────────────────────────────────────────╮ │
│ │[ico] **nanosearch**-**integration**... │ ...\NanoDock\docs │ 34 KB  │ 刚刚       │ │ ← accent 选中胶囊 (r=8pt)
│ ╰──────────────────────────────────────────────────────────────────────────╯ │
│  [📁]  shell-**search**                  │ ...\crates        │ --     │ 今天 14:55 │
│  ...                                                                         │
│                                                                              │
│──────────────────────────────────────────────────────────────────────────────│
│ ● NTFS USN 实时索引 (3 卷 · 1,248,920 项)  │  命中 42 项 (3.2 ms)  │  [?] 语法 │ ← 26pt 底部状态与健康度栏
└──────────────────────────────────────────────────────────────────────────────┘
```

**可选右侧 Inspector / Quick Look（点击顶栏 `[◧]` 或按 `Space`）**：
- 右侧可滑出 `260pt` 玻璃详情栏（缩略图/文本代码预览、完整路径一键复制、体积、创建/修改时间、属性标签、快捷操作按钮：打开 / 在 NanoFiles 中定位 / 复制路径 / 终端打开所在目录）；
- 按 `Space` 直接复用 NanoFiles 的悬浮 Liquid Glass **Quick Look** 预览层，再按 `Space` 或 `Esc` 秒关。

### 4.2 三端生态无缝联动设计

| 联动入口 | 交互与数据流设计 |
| :--- | :--- |
| **1. Spotlight（`Alt+Q`）融合** | 在 [crates/shell-app/src/spotlight/search.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-app/src/spotlight/search.rs) 的 `handle_query_change_sync` 中，当用户开启 `search.integrate_spotlight` 且查询长度 ≥ 2 时：同步向 `shell-search` 发起限定 `limit = 5, timeout = 8ms` 的极速查询，作为 `SpotlightItemKind::File` 分组追加在应用/计算器之后；列表底部提供「在 NanoSearch 中查看全部 N 个文件 (`Ctrl+Enter`)」动作行，点击直接打开 NanoSearch 并带入当前查询词。 |
| **2. NanoFiles 目录搜索加速** | 升级 [crates/shell-files/src/fs_listing/search.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-files/src/fs_listing/search.rs)：当用户触发目录内递归搜索时，先询问 `shell-search` 该 `root` 所在卷是否处于健康已索引态；若是，则直接执行 `parent:<root> <query>` 毫秒级返回 `DirSnapshot`；否则透明回退至现有 BFS 递归枚举。 |
| **3. NanoSearch → NanoFiles 双向跳转** | 在 NanoSearch 中按 `Ctrl+Enter` 或右键「在 NanoFiles 中定位」，直接调用 `files_window` 打开目标父目录并高亮选中该文件（若用户关闭了 NanoFiles，则回退至系统 `SHOpenFolderAndSelectItems`）。 |
| **4. 顶部菜单栏 / Dock / 径向菜单** | 支持全局快捷键 `Alt+F` 瞬时呼出（窗口支持“常驻隐藏秒开”或“关闭即销毁省显存”两种偏好）；支持加入径向菜单预设 `builtin:search` 及菜单栏搜索图标右键直达。 |

### 4.3 `macos-kit` 组件与 `MacIcon` 复用映射

| 界面区域 | 复用的 `macos-kit` / 现有组件 | 视觉与定制要点 |
| :--- | :--- | :--- |
| **窗口容器与材质** | `MacWindowChrome`、`ShadowElevation::WindowActive/Inactive`、`shell-compositor` `HostBackdrop` | 无边框自绘窗口，连续圆角（`WINDOW_CORNER_RADIUS_DIP`），严禁调用 `apply_bento_card_border`（Gate 16） |
| **顶栏交通灯与工具按钮** | `MacTrafficLights`、`mac_toolbar_glass_button`、`MacTooltip` | 左侧交通灯，中间高占比液态玻璃搜索框（`36pt` 高，圆角 `10pt`），右侧切换详情栏 `[◧]`、语法帮助 `[?]`、偏好设置 `[⚙]` |
| **类型筛选胶囊条** | `MacToolbarGroup` 风格横向胶囊芯片组 | 单击切换当前类型宏（双向同步至查询框），支持 `Alt+1..8` 键盘秒切 |
| **百万级虚拟结果列表** | 复用 NanoFiles 已落地的 `MacTable` 虚拟视口切片、`TableSelectionModel`、`TableColumnResizeState`、`apply_scroll_edge_hard` | 仅向 Rune 提交可见视口 ±10 行节点；文件名与路径列支持**多跨度命中高亮（Accent 色半透明胶囊或加粗强调）**；支持 `Ctrl/Shift` 多选、键盘导航与列宽拖拽持久化 |
| **文件图标与右键菜单** | 复用 `shell-ui/src/files/entry_icon.rs` + `shell-win32/src/icon_cache` (`RNICON01`) + `DualPlaneOverlayHost` / `MacMenu` | 列表行按扩展名瞬时命中磁盘/内存缓存图标，严禁主线程同步调用 `SHGetFileInfoW`；右键菜单复用自绘高频项（打开 / 打开方式 / 在 NanoFiles 中定位 / 复制文件 / 复制完整路径 / 终端打开所在目录 / 删除到回收站 / 属性） |
| **语法速查 Popover** | `MacPopover` | 点击底部 `[?] 语法` 弹出简洁语法对照卡片，点击任意示例一键插入搜索框 |
| **新增 `MacIcon` 矢量** | `macos-kit/src/icons.rs`（`16×16` viewBox） | 复用既有 `SEARCH`、`XMARK_CIRCLE_FILL`、`FOLDER`、`DOC`、`GEAR`、`SIDEBAR_RIGHT`、`LIST_SORT_{ASC,DESC}`、`ARCHIVE_BOX`、`PHOTO`、`FILM`、`MUSIC_NOTE`、`APP_GRID`；仅按需新增 ~4 个符号（`BOLT_CIRCLE` 极速索引态、`REGEX` 正则开关、`CASE_SENSITIVE` 大小写开关、`QUESTION_CIRCLE` 语法帮助） |

### 4.4 亮色 / 暗色 / Reduce Transparency 三态与动效规范

- **Light / Dark 材质**：严格读取 `MacTheme { dark, dpi_scale, reduce_transparency, .. }` 与 `crate::colors::files_colors(...)` / 新增 `search_colors(...)` 语义 Token，命中高亮使用 `accent_blue_for(dark)` 配合低饱和底色（亮色 `alpha 0.14` / 暗色 `alpha 0.24`），确保 WCAG AA 对比度。
- **Reduce Transparency**：开启时 `HostBackdrop` 自动退化为纯色不透明系统窗口底色，胶囊边框切至高对比 1px hairline，确保清晰可读。
- **静止 `0 fps` 纪律**：输入停止且高亮/滚动动画结束后立即停止重绘；窗口关闭（或隐藏至后台）时释放列表纹理与瞬态缓存，后台仅保留纯 Rust 内存索引。

---

## 五、设置页面、快捷键与安装包融合方式

### 5.1 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 根结构中新增 `#[serde(default)] pub search: NanoSearchPreferences`，保证旧版 `%APPDATA%\rune-mac-shell\settings.json` 零破坏平滑升级：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoSearchPreferences {
    // 常规与交互
    pub enabled: bool,                    // 启用内置 NanoSearch 总开关（默认 true）
    pub match_pinyin_initials: bool,      // 启用中文拼音首字母搜索（默认 true）
    pub match_case_default: bool,         // 默认区分大小写（默认 false）
    pub match_path_default: bool,         // 默认匹配完整路径（默认 false，仅匹配文件名更快）
    pub open_single_click: bool,          // 单击直接打开结果（默认 false，双击打开）
    pub close_on_open: bool,              // 打开文件后自动隐藏窗口（默认 true）
    pub show_preview_pane: bool,          // 显示右侧预览详情栏（默认 false）
    pub compact_rows: bool,               // 紧凑行高（默认 true，对齐 Everything 高密度）
    pub show_hidden_files: bool,          // 搜索结果显示隐藏与系统文件（默认 false）
    pub track_run_frequency: bool,        // 记录打开频次用于智能置顶（默认 true）

    // 生态融合
    pub integrate_spotlight: bool,        // 向 Spotlight (Alt+Q) 提供实时文件检索结果（默认 true）
    pub accelerate_nanofiles_search: bool,// 加速 NanoFiles 目录内搜索（默认 true）
    pub reveal_in_nanofiles: bool,        // “定位所在文件夹”优先在 NanoFiles 中打开（默认 true）

    // 索引引擎与卷范围
    pub prefer_ntfs_service: bool,        // 优先使用 NanoSearch NTFS/ReFS 后台服务（默认 true）
    pub index_removable_ntfs: bool,       // 自动索引可移动 NTFS 磁盘（默认 false，插拔更轻）
    pub excluded_volumes: Vec<String>,    // 排除的盘符或卷 GUID
    pub excluded_patterns: Vec<String>,   // 排除路径/目录名规则（默认含 $Recycle.Bin、System Volume Information、Windows\WinSxS 等）
    pub fallback_roots: Vec<String>,      // 免提权便携模式下的自定义扫描根目录列表
    pub max_spotlight_results: u32,       // Spotlight 中最多展示的文件结果数（默认 5，范围 3..=10）
}
```

### 5.2 设置窗口独立分组接入（零独立设置窗口）

遵守 [settings_window.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-ui/src/settings_window.rs#L31-L66) 原有 `PAGES` `0..=24` 索引严格不可变约束，在尾部顺序追加 2 个页面，并在 `NAVIGATION` 中新增独立设置组 **`NanoSearch`**（位于 `NanoMonitor` 之后、`Other` 之前）：

- **新增页面索引常量**：
  - `PAGE_SEARCH_GENERAL: usize = 25`（**常规与联动**）—— 启用开关、拼音首字母搜索、大小写/路径默认行为、打开后隐藏、紧凑行高、预览栏、频次置顶、Spotlight 融合开关与条数、NanoFiles 加速与定位联动。
  - `PAGE_SEARCH_INDEX: usize = 26`（**索引与服务**）—— 当前后端状态只读明细（`NTFS 服务运行中` / `管理员直连` / `免提权便携模式` + 已索引文件总数与内存占用）、**一键安装/卸载 NTFS 极速索引服务**（按需 UAC 提权）、**立即重建索引**、**清除频次与缓存**、排除规则管理、可移动 NTFS 磁盘开关。
- **更新 `NAVIGATION` 分组顺序**：
  - `GlobalSettings` (`&[0, 9, 10, 17]`)
  - `Dock` (`&[1, 4, 16, 3]`)
  - `Menu` (`&[2, 11, 5, 12]`)
  - `NanoFiles` (`&[18, 19, 20]`)
  - `ShotGroup` (`&[21, 22]`)
  - `NanoMonitor` (`&[23, 24]`)
  - **`NanoSearch` (`&[25, 26]`)** ← 新增独立设置组
  - `Other` (`&[7, 13]`)
- **Size Budget 预防重构**：`settings_window.rs` 当前已 1,098 行，在实施 Stage 4 时须顺手将新增的 `NanoSearch` 设置控件描述与 `Change` 分发拆入独立子模块（例如 `shell-ui/src/settings_pages/`），避免触碰 `size_budget.rs` 门禁红线。
- **四语同步与设置搜索**：同步接入 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs` 与 `shell-ui/src/settings_search.rs`；点击 NanoSearch 顶栏 `[⚙]` 直接调用 `rt.open_settings_page(PAGE_SEARCH_GENERAL)`。

### 5.3 快捷键与径向菜单融合

- 在 [crates/shell-win32/src/dock_store/shortcuts.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-win32/src/dock_store/shortcuts.rs#L33-L61) 中：
  - 新增 `DEFAULT_CHORD_OPEN_SEARCH: &str = "Alt+F"`；
  - `ShortcutAction` 追加 `OpenSearch`（`SHORTCUT_ACTION_COUNT: 10 -> 11`），自动接入设置页快捷键录制与冲突检测；
  - `RADIAL_BUILTIN_IDS` 可选追加 `RADIAL_BUILTIN_SEARCH = "builtin:search"`，允许用户把全局文件搜索放到四向径向菜单。

### 5.4 安装包（`NanoDock.iss`）与服务生命周期管理

保持 [NanoDock.iss](file:///C:/Users/18190/orca/projects/NanoDock/packaging/windows/NanoDock.iss#L47) 的 `PrivilegesRequired=lowest` + `PrivilegesRequiredOverridesAllowed=dialog` 不变，支持两种部署体验：
1. **打包文件**：`[Files]` 增加 `nanosearch-svc.exe`（`< 2MB` 独立编译产物）至 `{app}`。
2. **安装期可选任务**：当用户以管理员/全机模式安装时，展示可勾选任务 `nanosearchsvc`（「安装 NanoSearch 极速 NTFS 文件索引服务（可选）」）；若为普通用户模式安装，则跳过服务注册、默认运行 Tier C 便携模式，用户后续随时可在设置页点击「启用极速 NTFS 服务」触发一次 UAC 安装。
3. **卸载干净清理**：`[UninstallRun]` 检测若 `NanoSearchService` 存在，先执行 `sc.exe stop NanoSearchService` 再 `sc.exe delete NanoSearchService`（`Flags: runhidden`），并清理 `%LOCALAPPDATA%\rune-mac-shell\nanosearch\`（受 `RemoveUserDataPrompt` 统一控制），绝不留孤儿系统服务。

---

## 六、分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每个 Stage 完成后必须全绿通过：
> - `cargo gc clippy -p <crate> --tests -- -D warnings`
> - `cargo gc test -p <crate>`
> - `cargo gc test -p shell-app --test architecture_lints`
> - 若改动公开签名，加跑 `cargo gc check --workspace`

### Stage 0：契约冻结、协议审计与基线准备
- **目标**：冻结 `shell-search` 公共 API、IPC 二进制帧格式、`NSIDX01` 快照格式与 `THIRD_PARTY_NOTICES`（注明 `wangfu91/usn-journal-rs` MIT 版权声明）。
- **交付物**：
  - 在 `openspec/changes/nanosearch-integration/` 建立 OpenSpec 规格与模块行数预算清单；
  - 确认全仓无新增 C/C++ 编译依赖、零竞争 `windows` crate 版本。

### Stage 1：USN/MFT 底层引擎与紧凑内存索引（`crates/shell-search`）
- **目标**：独立完成无 UI、可脱离桌面壳单独基准测试的高速搜索引擎核心（所有文件严格 ≤ 450 行，模块根 ≤ 150 行且无 `fn`/`impl`）。
- **子模块规划**：
  - `usn/`：`volume.rs`、`journal.rs`、`mft.rs`、`types.rs`（基于 `usn-journal-rs` 改造至 `windows = { workspace = true }` 0.62，零分配回调 + Overlapped `CancelIoEx`）；
  - `index/`：`arena.rs`、`volume_index.rs`、`tree_path.rs`、`delta.rs`（SoA 内存布局、父链路径拼接、USN 事务合并、排除规则过滤）；
  - `query/`：`ast.rs`、`parser.rs`、`matcher.rs`、`executor.rs`、`pinyin.rs`、`frecency.rs`（Everything DSL、拼音首字母、并发扫描与综合打分）；
  - `hydrate/`：`mod.rs`、`worker.rs`（批量视口元数据水合 + 脏位失效）；
  - `snapshot/`：`codec.rs`、`store.rs`（`NSIDX01` 读写与 CRC32 校验、原子替换）；
  - `fallback/`：`walk_scanner.rs`、`watcher.rs`（免提权并发扫描 + `notify = "8"` 增量维护）。
- **验证**：100 万模拟节点构造与查询基准单测（单次查询 `< 20ms`、内存 `< 110MB`）、全套 DSL 语法边界测试、USN 重命名/移动/删除/回绕状态机单测、`NSIDX01` 序列化与损坏自愈单测。

### Stage 2：轻量只读提权服务与 IPC 通道（`crates/nanosearch-svc` + `shell-search/src/ipc/`）
- **目标**：落地 `nanosearch-svc.exe` 与带严格 SDDL ACL 的 Named Pipe 协议，实现 Tier A / B / C 自动探测与热切换。
- **子模块规划**：
  - `crates/nanosearch-svc/src/`：`main.rs`、`service_loop.rs`、`pipe_server.rs`、`volume_actor.rs`（监听 `SERVICE_CONTROL_DEVICEEVENT` 处理移动盘热拔出）；
  - `crates/shell-search/src/ipc/`：`protocol.rs`、`client.rs`、`service_ctl.rs`（UAC 提权安装/卸载/查询服务状态）。
- **验证**：Named Pipe 环回集成测试（模拟 MFT 流式分片 + USN 增量帧推送 + 客户端断线重连 + 服务端溢出事件自愈）；验证服务常驻内存 `< 5MB`、关闭耗时 `< 200ms`。

### Stage 3：NanoSearch Liquid Glass UI 重构（`crates/shell-ui/src/search/` & `macos-kit`）
- **目标**：在 `#![forbid(unsafe_code)]` 与零 `windows*` 约束下实现高质感 Liquid Glass 搜索界面。
- **子模块规划**：
  - `macos-kit/src/icons.rs`：补充约 4 个搜索专属 SF 风格矢量图标；
  - `shell-ui/src/search/`：`model.rs`、`state.rs`、`view.rs`、`search_bar.rs`、`filter_chips.rs`、`result_table.rs`、`inspector.rs`、`status_bar.rs`、`syntax_popover.rs`、`context_menu.rs`、`tests.rs`。
- **验证**：`shell-ui` 单元测试（键盘导航、语法芯片双向联动、命中高亮跨度切分、状态切换）+ `--snap` 离线核验亮色 / 暗色 / Reduce Transparency 三态截图。

### Stage 4：设置页融合、快捷键与四语国际化（`shell-win32` + `shell-ui` + `shell-app`）
- **目标**：完成 `NanoSearchPreferences` 持久化、`NanoSearch` 设置组接入、快捷键 `Alt+F` 与四语词条同步。
- **任务**：
  - `shell-win32`：新增 `NanoSearchPreferences`、`ShortcutAction::OpenSearch`、`RADIAL_BUILTIN_SEARCH`；
  - `shell-ui`：扩展 `PAGES` (`25..=26`)、`NAVIGATION`（新增 `NanoSearch` 组）、`settings_search.rs`、四语 i18n（并拆分子模块守住 `size_budget`）；
  - `shell-app/src/settings_window/`：完成数据绑定、热生效广播及一键安装/卸载服务命令路由。
- **验证**：设置读写兼容旧 JSON 测试、设置搜索与快捷键冲突检测测试全绿。

### Stage 5：宿主窗口与三端生态深度打通（`crates/shell-app/src/search_window/` + Spotlight + NanoFiles）
- **目标**：完成 NanoSearch 惰性窗口、Spotlight 实时文件结果注入、NanoFiles 目录搜索加速与 OLE 拖拽/右键融合。
- **任务**：
  - `shell-app/src/search_window/`：多显示器居中弹窗宿主（支持隐藏秒开 / 关闭销毁）、文件打开/定位/复制/回收站动作执行、复用 `shell-files` STA Worker 的右键菜单与 Quick Look；
  - `shell-app/src/spotlight/search.rs`：接入 `shell-search` 8ms 限时文件查询与“在 NanoSearch 中查看全部”移交链路；
  - `shell-files/src/fs_listing/search.rs`：增加可选的 `IndexSearchProvider` trait 注入，已索引卷秒搜、未索引卷无缝回退 BFS；
  - `packaging/windows/NanoDock.iss` & `build-release.ps1`：纳入 `nanosearch-svc.exe` 与安装/卸载服务清理脚本。

### Stage 6：全盘压测、视觉回归与全量门禁
- **验收标准**：
  - 真实百万级 NTFS 盘冷索引 `< 3s`（SSD），快照重启恢复 `< 300ms`；
  - 单次按键检索端到端延迟（含 UI 虚拟列表重绘）`< 16ms`（60fps+ 不掉帧）；
  - 100 万文件总内存占用（`shell-search` + `nanosearch-svc`）`≤ 120 MB`；
  - 静止态 CPU 占用 `0.0%`，窗口关闭后 GPU 渲染 `0 fps`，连续呼出/关闭 50 次无句柄或显存泄漏；
  - `--snap` 完成 NanoSearch 主窗口、语法浮窗、右侧预览栏、Spotlight 融合态及设置页 `NanoSearch` 分组的 **亮色 / 暗色 / Reduce Transparency** 全三态目视验收。

---

## 七、性能指标 SLA、安全边界与潜在风险预案

### 7.1 量化性能 SLA

| 指标 | 目标值（百万文件基准 / NVMe SSD） | 保障机制 |
| :--- | :--- | :--- |
| **首次全盘 MFT 冷扫描** | `≤ 2.5 s` | 1 MiB 缓冲区 `FSCTL_ENUM_USN_DATA` + 零分配 `StringArena` 回调写入 |
| **热启动快照加载 + USN 追平** | `≤ 300 ms` | `NSIDX01` 二进制快照 + 增量 `FSCTL_READ_USN_JOURNAL` 断点续传 |
| **USN 实时变更可见延迟** | `≤ 100 ms` | 内核事件即时唤醒 + `50ms` 微批合并 |
| **按键检索到界面出图延迟** | `≤ 16 ms`（P99 `≤ 35 ms`） | `lower_arena` 连续字节并行扫 + 代际取消 + 虚拟视口仅渲染 ±10 行 |
| **常驻内存占用（100 万文件）** | 索引 `≤ 110 MB`，服务 `< 5 MB` | SoA 紧凑数组 + `NodeId(u32)` + 稀疏懒元数据缓存 |
| **空闲资源开销** | CPU `0.0%` / GPU `0 fps` | Overlapped 事件休眠 + Rune 脏驱动渲染 |

### 7.2 潜在风险点与规避预案

| 风险类别 | 具体风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **Gate 15 `windows` 版本冲突（高）** | 直接依赖外部 `usn-journal-rs` 可能拉入旧版 `windows` / `windows-sys` 并触碰或污染依赖树。 | 采用 MIT 合规内化改造（`shell-search/src/usn/`），100% 对齐 workspace `windows = { workspace = true }` (`0.62`)，在 `THIRD_PARTY_NOTICES` 保留原版权声明。 |
| **`FSCTL_ENUM_USN_DATA` 缺失文件大小/时间（高）** | 仅靠 `FSCTL_ENUM_USN_DATA` 无法拿到实时文件大小与准确修改时间，用户按大小/日期排序会失效。 | 采用双阶段元数据策略：日常浏览由后台线程 `< 2ms` 批量水合可见行；触发大小/日期过滤或排序时按需水合候选集并展示加载细线；预留 `VolumeScanner` trait 供二期接入原始 `$MFT` 直接解析。 |
| **卷句柄占用导致移动硬盘无法安全弹出（高）** | 长期持有移动 NTFS 卷句柄监听 USN 会阻塞 Windows “安全删除硬件”。 | ① 默认关闭可移动 NTFS 磁盘索引；② 若用户开启，服务注册 `RegisterDeviceNotificationW` 监听 `DBT_DEVICEQUERYREMOVE`，收到事件立即 `CancelIoEx` + `CloseHandle` 释放卷句柄。 |
| **无管理员权限环境功能不可用（中）** | NanoDock 默认单用户免提权安装，无法直接开卷句柄或装服务。 | 设计三档自适应架构（Tier A 服务 / Tier B 管理员直连 / Tier C 免提权并发扫描 + `notify` 监听），确保任意权限下开箱即用，并在界面提供非侵入式一键提权升级引导。 |
| **Named Pipe 本地提权攻击面（高）** | `LocalSystem` 服务对外暴露 IPC 若权限控制不当，可能被低权限恶意进程利用。 | 管道强制 `PIPE_REJECT_REMOTE_CLIENTS` + 严格 SDDL（仅 `SY` / `BA` / `IU`）；服务端协议**严格只读且仅返回文件系统元信息（文件名与路径结构）**，严禁提供任何文件内容读取或写盘接口。 |
| **高频构建场景 USN 风暴（中）** | 执行 `cargo build` 或 `npm install` 时每秒产生上万条 USN 变更，若逐条加锁更新会造成 UI 卡顿。 | 消费端设置 `50ms` 批量合并窗口 + 排除规则（可在设置中排除 `target` / `node_modules` 等高频构建目录），批量写入后台双缓冲后原子切换。 |
| **中文输入法 IME 组合态高频触发搜索（中）** | 拼音打字未上屏的预编辑字符串频繁触发搜索与高亮闪烁。 | 监听 Rune `TextEdit` IME 组合态：对超短预编辑或高速连续击键叠加自适应微防抖（大结果集 `25ms`）+ `query_generation` 即时中断旧任务，确保输入丝滑无卡顿。 |
| **`settings_window.rs` 超出 `size_budget`（中）** | `settings_window.rs` 当前已 1,098 行，直接继续堆砌 `NanoSearch` 设置页会触发门禁失败。 | Stage 4 同步将新增的设置页定义抽离到独立子模块（遵循单文件 ≤ 450 行、模块根 ≤ 150 行），严禁使用 `#[allow(clippy::too_many_lines)]`。 |

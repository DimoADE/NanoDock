# NanoDock Windows 综合增强生态调研与 NanoFiles 集成执行计划

> 本文档汇总两部分内容：
> 1. **第一部分**：面向 NanoDock 的纯 Rust 原生 Windows 六大核心增强组件开源调研与总体融合架构建议；
> 2. **第二部分**：基于 `gelenmedya/rustyfiles`（MIT）将内置文件资源管理器（更名为 **NanoFiles**）融合进 NanoDock 的详细分阶段执行计划（暂未执行，待方案确认后推进）。

---

## 目录

- [第一部分：纯 Rust 原生 Windows 开源组件调研与融合路线](#第一部分纯-rust-原生-windows-开源组件调研与融合路线)
  - [1.1 NanoDock 当前技术栈与融合约束](#11-nanodock-当前技术栈与融合约束)
  - [1.2 六大核心模块调研清单](#12-六大核心模块调研清单)
  - [1.3 综合增强 App 融合架构与落地优先级](#13-综合增强-app-融合架构与落地优先级)
  - [1.4 必须提前规避的 3 个工程坑](#14-必须提前规避的-3-个工程坑)
- [第二部分：NanoFiles（基于 Rustyfiles）内置文件资源管理器详细执行计划](#第二部分nanofiles基于-rustyfiles内置文件资源管理器详细执行计划)
  - [2.1 总体架构与融合原则](#21-总体架构与融合原则)
  - [2.2 模块 / 功能裁剪与重构清单](#22-模块--功能裁剪与重构清单)
  - [2.3 UI 重构与组件复用方案（对齐参考截图）](#23-ui-重构与组件复用方案对齐参考截图)
  - [2.4 设置页面融合方式（零独立设置窗口）](#24-设置页面融合方式零独立设置窗口)
  - [2.5 分阶段可落地执行计划（Stage 0 – Stage 6）](#25-分阶段可落地执行计划stage-0--stage-6)
  - [2.6 技术栈与性能保障措施](#26-技术栈与性能保障措施)
  - [2.7 潜在冲突与风险点（含规避预案）](#27-潜在冲突与风险点含规避预案)

---

# 第一部分：纯 Rust 原生 Windows 开源组件调研与融合路线

## 1.1 NanoDock 当前技术栈与融合约束

结合 `rune-mac-shell/Cargo.toml` 与 `README.zh-CN.md`，NanoDock 的核心技术栈约束如下：

- **UI 与渲染层**：Vendored `Rune`（`anomalyco/rune` `dev` 分支，基于 `wgpu` DX12 + `winit` + `parley_engine` + `accesskit_windows`）+ 自研 `macos-kit` / `macos-optical`（Liquid Glass + DirectComposition `HostBackdrop`），且 `shell-ui`、`macos-kit` 等纯 UI crate 严格保持 `#![forbid(unsafe_code)]`、零 `windows*` 依赖。
- **系统层与协议**：Rust Edition 2024（1.85+）、全仓统一 `windows = "0.62"`、**MIT 开源协议**；已具备 WGC 实时缩略图、系统遥测、全局快捷键、`ExplorerGuard` 无损守护以及 `tray-tap-dll` 安全自释放 DLL 基础设施。
- **核心融合策略**：绝不引入 `egui` / `iced` / `GPUI` / `Tauri` 等第二套 UI 运行时，而是**复用成熟项目的“纯 Rust 核心引擎 / 底层 crate”**，前端统一用 **`Rune` + `macos-kit`** 重构为一致的 Liquid Glass 界面风格。

---

## 1.2 六大核心模块调研清单

### 1. 文件资源管理器（File Manager / Finder 替代）

| 项目 / Crate | 协议 | 定位与核心特性 | 与 NanoDock 融合评价 |
| :--- | :--- | :--- | :--- |
| **`gelenmedya/rustyfiles`** | **MIT** | 纯 Rust 原生文件管理器；支持多标签页、双栏、压缩包当文件夹浏览、空格 Quick Look 预览、极速大目录遍历与文件复制。 | **首选参考/复用**：MIT 协议完全兼容，可抽离其异步目录枚举、缩略图/压缩包虚拟文件系统与文件操作队列。 |
| **`mtucciarone/EdenExplorer`** | **MIT** | Rust + `egui` 打造的 Windows 10/11 轻量资源管理器；直接调用底层 NT 文件系统 API 绕过旧 Shell 开销。 | **适合借鉴 NT 底层**：剥离 `egui` 前端，借鉴其 Win32/NT 高速列举与属性读取逻辑。 |
| **`Koimsurai/Arke`** | **AGPL-3.0** ⚠️ | Rust + GPUI 的 Windows 资源管理器，主打后台 NTFS 索引、大目录零卡顿（全异步离主线程）、分栏与照片视图。 | **协议警示**：AGPL-3.0 与 MIT 冲突，**不可直接拷贝代码**，但它的后台 NTFS MFT 索引与虚拟列表架构具参考价值。 |
| **`spacedriveapp/spacedrive`** | **AGPL-3.0** ⚠️ | 跨平台分布式虚拟文件系统（VDFS）Rust 核心。 | 体量过重且 AGPL，仅作概念参考。 |

- **底层可直连纯 Rust Crate 组合**：`ignore` / `jwalk`（并行目录扫描）、`notify = "8"`（workspace 已有，目录实时监听）、`trash`（系统回收站）、`windows`（Shell 上下文菜单 `IContextMenu` / 图标提取，复用 `shell-win32` 现有 `RNICON01` 图标缓存）。
- **融合落点**：独立 `shell-files` / `shell-finder` 负责后台文件系统索引、监控、复制/移动队列与预览解码；前端用 `macos-kit` 打造 macOS Finder 风格侧边栏 + 分栏视图 + Quick Look 浮窗，并无缝接管 Spotlight 文件搜索结果。

---

### 2. 任务管理器（Task Manager / Activity Monitor）

| 项目 / Crate | 协议 | 定位与核心特性 | 与 NanoDock 融合评价 |
| :--- | :--- | :--- | :--- |
| **`RustWTM/RustWTM`** | **MIT** | 纯 Rust Windows 任务管理器与资源调度器；支持进程树、线程、句柄（Handles）、加载模块、内存映射、等待链（Wait Chains）、CPU 亲和性/限频、CPU/GPU/内存/磁盘/网络曲线。 | **最推荐**：MIT 协议，Windows 深度监控能力完整，可直接拆出 Win32 采集与控制层，用 `Rune` 重绘 macOS「活动监视器」风格界面。 |
| **`lorenzopompili/nextm`** | **MIT / Apache-2.0** | 仅 ~1MB 的纯 Rust Windows 托盘系统监控器，特色是用琥珀色条识别被全局均值掩盖的**单核瓶颈**。 | 非常适合融入 NanoDock 的**顶部菜单栏遥测胶囊 / 控制中心**。 |
| **`Ray-lea/Argus`** | **AGPL-3.0** ⚠️ | Rust GPU 渲染的现代 Windows 任务管理器，支持服务、启动项、网络连接、文件锁占用检测。 | **不可直接合入代码**（AGPL），可作为功能对标参考（尤其是文件锁占用检测）。 |

- **底层可直连纯 Rust Crate 组合**：`sysinfo`（基础系统指标）+ `windows` 直接调用 `NtQuerySystemInformation` / PDH / IP Helper API（`GetExtendedTcpTable` 获取进程级网络连接）+ DXGI / D3DKMT（GPU 占用）。
- **融合落点**：升级现有控制中心与桌面小组件的 CPU/内存遥测为独立 `crates/shell-sysmon`，同时供给顶部菜单栏实时监控、桌面遥测小组件和独立「活动监视器」窗口。

---

### 3. 输入法（Windows TSF IME）

Windows 现代输入法必须实现 **TSF（Text Services Framework）进程内 COM DLL**（且需同时提供 x64 和 x86 双架构 DLL 以兼容 32 位宿主程序），再通过 Named Pipe / 共享内存与独立进程通信渲染候选框。

| 项目 / Crate | 协议 | 定位与核心特性 | 与 NanoDock 融合评价 |
| :--- | :--- | :--- | :--- |
| **`L-Chris/retype`** | **MIT**（词库 CC BY 4.0） | 专为 Windows 打造的 Rust 中文输入法；原生 TSF（支持 64/32 位桌面程序）、全拼/小鹤双拼、离线英文补全、本地自学习、统计。 | **最契合 MIT 主项目**：代码 MIT，架构直接面向 Windows TSF，可拆出 TSF COM 层与拼音引擎核心。 |
| **`metasequoiaime/msime`** & **`msime-windows`**（水杉输入法） | 核心引擎 `crates/engine` 为 **MPL-2.0**；宿主层 **GPL-3.0** ⚠️ | 新一代跨平台 Rust 中文输入法；核心词法/全拼/双拼/五笔引擎全 Rust，Windows 端采用纯 TSF + Named Pipe IPC 分离前端 UI。 | **仅建议复用/参考 MPL-2.0 核心引擎 `crates/engine`**，Windows 宿主层为 GPL-3.0 不可直接复用。 |
| **`saschanaz/ime-rs`** & **`imekit`** | MIT / Apache-2.0 | `ime-rs` 是微软官方 TSF Sample 的纯 Rust 移植；`imekit` 是跨平台 Rust IME 协议抽象库（含 Windows TSF）。 | 极佳的 TSF COM 样板代码参考（`ITfTextInputProcessor` / `ITfThreadMgr`）。 |

- **融合落点**：平行复用 `tray-tap-dll` 的极简 DLL 打包与安全加载体系构建 `ime-tsf-dll`（纯 `cdylib` COM Server，仅负责拦截按键与上屏文本）；候选词浮窗通过 Named Pipe 交由 NanoDock 的 `shell-compositor` + `macos-kit` 渲染 Liquid Glass 候选框，并与顶栏输入法指示器原生联动。

---

### 4. 截图工具（Screenshot + 标注 + 贴图 + OCR）

| 项目 / Crate | 协议 | 定位与核心特性 | 与 NanoDock 融合评价 |
| :--- | :--- | :--- | :--- |
| **`Real-Fruit-Snacks/screen-mark`** | **MIT** | 纯 Rust Windows/Linux 截图与标注工具（替代 ShareX/Flameshot）；基于 `winit` + `tiny-skia`，支持全局热键、15 种标注工具（箭头/马赛克/高亮/序号/放大镜/聚光灯）、**Windows 原生 OCR**、置顶贴图（Pin-on-top）、20 条可编辑历史记录。 | **高度契合，强烈推荐**：MIT 协议、零 WebView，可直接封装其矢量标注引擎（`tiny-skia` 合成）与 Windows OCR，工具条用 `macos-kit` 液态玻璃重做。 |
| **`ssut/sukusho`** | MIT | 基于 GPUI 的 Windows 截图管理工具，带缩略图库、自动归档、格式转换。 | 可参考截图历史图库管理思路。 |
| **`Devolutions/jiffshot`** | MIT / Apache-2.0 | 纯 Rust 快速截图、录屏与内联标注。 | 可作为录屏/导出管线参考。 |

- **底层可直连纯 Rust Crate 组合**：`windows-capture`（WGC / DXGI Desktop Duplication，Windows 性能天花板）或 `xcap`（极简静态抓帧）+ `tiny-skia`（2D 矢量标注光栅化）+ `windows::Media::Ocr::OcrEngine`（零额外模型体积的系统原生离线 OCR）。
- **融合落点**：新建 `crates/shell-capture`，快捷键触发全屏 `Rune` 无边框透明层 + Liquid Glass 悬浮标注条 + 贴图置顶窗口。

---

### 5. 语音输入工具（本地离线语音听写 / Dictation）

核心链路：**全局热键 → 麦克风采集（WASAPI）→ VAD 静音检测 → 本地 ASR 推理 → 模拟输入/上屏**。

| 项目 / Crate | 协议 | 定位与核心特性 | 与 NanoDock 融合评价 |
| :--- | :--- | :--- | :--- |
| **`hate/keyless`** | **MIT** | 100% 纯 Rust 本地实时语音听写生态；分层清晰：`keyless-audio`（DSP/FFT 波形/VAD）、`keyless-whisper`（基于 Hugging Face **Candle** 纯 Rust 推理，支持量化 GGUF Whisper 模型，零 C++ 依赖）。 | **纯 Rust 路线首选**：架构解耦彻底，直接复用 `audio` + `candle` 推理 crate，零 C++ 编译负担。 |
| **`AntoineChatry/Dictata`** | **MIT** | 专为 Windows 打造的纯 Rust 全局听写应用；支持按住说话/切换模式、悬浮波形 Dock、VAD 静音跳过、多后端（`whisper-rs` Vulkan GPU 加速 + ONNX 支持 **SenseVoice** / Parakeet 等高中文精度模型）。 | **中文识别精度首选**：SenseVoice（ONNX）中文准确率与标点速度优势显著，可参考其多后端架构与上屏策略。 |

- **底层可直连纯 Rust Crate 组合**：`cpal`（WASAPI 低延迟采集）+ `candle-transformers`（纯 Rust）或 `ort`（Silero VAD + SenseVoice-small ONNX）+ `enigo` / Win32 `SendInput`（Unicode 直接上屏，不污染剪贴板）。
- **融合落点**：新建 `crates/shell-voice`，快捷键呼出 Liquid Glass 声波灵动胶囊（复用 `macos-optical` 着色器做音频波形动效）；ASR 模型首次启用按需下载至 `%LOCALAPPDATA%`。

---

### 6. 终端管理器（Terminal Emulator / 多标签分屏终端）

| 项目 / Crate | 协议 | 定位与核心特性 | 与 NanoDock 融合评价 |
| :--- | :--- | :--- | :--- |
| **`alacritty_terminal`**（来自 `alacritty/alacritty`） | **Apache-2.0** | Alacritty 抽离的纯 Rust 终端核心库：完整 VT/ANSI 状态机、网格缓冲、回滚历史、选区、搜索，**零窗口与渲染耦合**。 | **行业标准首选引擎**：Zed、`gpui-terminal`、`zTerm` 均以此为内核，最容易与 `Rune` 对接。 |
| **`portable-pty`**（来自 `wezterm/wezterm`） | **MIT** | 跨平台 PTY 抽象库，对 **Windows ConPTY**（PowerShell/WSL/CMD/Git Bash）兼容性经过海量生产验证。 | **必选 PTY 底座**，与 `alacritty_terminal` 为黄金搭档。 |
| **`wezterm-term`** / **`termwiz`** | **MIT** | WezTerm 生态终端状态机与转义解析库，支持 Sixel / iTerm2 图片协议与更丰富的多路复用原语。 | 若需要终端内嵌图片预览或内置 SSH/Mux，可选此方案。 |
| **`raphamorim/rio`** | **MIT** | 基于 WebGPU（`wgpu`）的现代 Rust 终端，支持多标签、分屏、Sixel、Kitty 协议。 | 其 `wgpu` 字形图集（Glyph Atlas）渲染管线具重要参考价值。 |

- **融合落点**：新建 `crates/shell-terminal`（`alacritty_terminal` + `portable-pty`），由 `Rune` + `HostBackdrop` 渲染毛玻璃背景、多标签/分屏布局，并支持顶栏下拉式 Quake 终端。

---

## 1.3 综合增强 App 融合架构与落地优先级

建议采用 **Workspace 插件化 Crate 架构**，严格保持 `shell-ui` 零 `unsafe` 与零 `windows*` 依赖边界：

```text
rune-mac-shell/crates/
├── shell-capture    # 截图 + 标注 + 贴图 + Windows OCR
├── shell-sysmon     # 任务管理器 + 进程/句柄/网络遥测（复用给顶栏与小组件）
├── shell-terminal   # alacritty_terminal + portable-pty（ConPTY）
├── shell-voice      # cpal + VAD + Candle/ONNX 本地语音听写
├── shell-files      # NanoFiles：异步文件引擎 + 归档虚拟目录 + 暂存架 + Quick Look
└── ime-tsf-dll      # 独立极简 TSF COM DLL（复用 tray-tap-dll 体系）+ shell-ime
```

**推荐分阶段落地优先级**：
1. **第一梯队（最快见效、底座复用度最高）**：截图工具、任务管理器、终端管理器。
2. **第二梯队（高差异化核心体验）**：文件资源管理器（NanoFiles）、语音输入工具。
3. **第三梯队（系统底层复杂度最高）**：TSF 输入法（32/64 位双 DLL、UWP 沙盒权限、游戏全屏避让）。

---

## 1.4 必须提前规避的 3 个工程坑

1. **开源协议隔离**：NanoDock 为 **MIT**；`Arke`、`Argus`、`Spacedrive` 均为 **AGPL-3.0**，`msime-windows` 为 **GPL-3.0**，严禁直接拷贝源码；优先从 **MIT / Apache-2.0** 的 `RustWTM`、`screen-mark`、`rustyfiles`、`retype`、`keyless`、`alacritty_terminal`、`portable-pty` 取材。
2. **包体积与内存纪律**：ASR 模型与输入法大词库走**首次启用时按需下载至 `%LOCALAPPDATA%`**；各增强窗口关闭后立即销毁 GPU 表面与采样定时器，严格维持静止 `0 fps`。
3. **进程与线程故障隔离**：TSF COM DLL 与第三方 Shell 扩展/重型推理后端需做好边界隔离，严防子能力异常拖垮 NanoDock 主桌面壳进程。

---

# 第二部分：NanoFiles（基于 Rustyfiles）内置文件资源管理器详细执行计划

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：将 `gelenmedya/rustyfiles`（MIT）核心文件管理引擎精简移植并重构为 NanoDock 内置组件 **NanoFiles**，前端严格采用 NanoDock 的 `Rune` + `macos-kit` Liquid Glass 设计体系与统一图标系统，设置项完全融入 NanoDock 现有设置窗口。

---

## 2.1 总体架构与融合原则

NanoDock 仓库内存在由 `cargo gc test -p shell-app --test architecture_lints` 自动强制执行的工程红线：
- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit` 等纯 UI crate 严禁任何 `windows*` 依赖，且必须保留 `#![forbid(unsafe_code)]`。
- **Gate 2（`crate_deps.rs`）**：严禁引入竞争性 UI/窗口框架（如 GPUI、`gpui-kit`、`windows-window` 等）。
- **Gate 13 & 14（`explorer_guard.rs`）**：严禁结束 `explorer.exe`、写入 `Winlogon` 注册表或破坏 `ExplorerGuard` 四重恢复路径。
- **Gate 15（`crate_deps.rs`）**：工作区内所有 `windows*` 依赖必须使用 `{ workspace = true }` 统一对齐 `0.62`。
- **Gate 16–19（`ui_invariants.rs`）**：`apply_bento_card_border` 仅限控制中心；`HostBackdrop` 窗口须剥离 `WS_EX_LAYERED`；`os_services/thread_pool.rs` 的 MTA 池严禁混用 STA COM（`COINIT_APARTMENTTHREADED` / `OleInitialize`）。
- **Size Budget（`size_budget.rs`）**：单生产文件 ≤ 1,000 行；模块根文件 ≤ 200 行且不得含 `fn` 函数体或 `impl` 块；禁止编号命名与无意义命名；严禁新增 `#[allow(clippy::too_many_lines)]`。

### NanoFiles 四层 Crate 职责拓扑

| 层级 | 目标 Crate / 模块 | 依赖约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **纯领域视图层** | `crates/shell-ui/src/files/` | `#![forbid(unsafe_code)]`，零 `windows*` | `NanoFilesState`、列表/网格/分栏/暂存架/工具栏/面包屑/Quick Look 声明式 Rune UI、四语 i18n、设置页新分组 |
| **设计系统层** | `crates/macos-kit/` | `#![forbid(unsafe_code)]`，零 `windows*` | 复用既有窗口铬层、侧栏、表格/树形列表与工具栏胶囊；补充缺失 `MacIcon` 矢量与 `MacTable` 虚拟视口切片能力 |
| **文件核心引擎层（新增）** | `crates/shell-files/` | 仅使用 `windows* = { workspace = true }`；内置独立 STA Shell 线程 | 移植 Rustyfiles 核心：`fs_listing`（异步列举/排序/过滤）、`watcher`（防抖监听）、`archive`（ZIP/7z/TAR/RAR/ISO 虚拟目录）、`ops`（高速复制/移动/删除/撤销栈）、`shelf`（暂存架会话）、`win_shell`（右键菜单/属性/卷监控/回收站）、`preview`（快速预览解码） |
| **宿主集成层** | `crates/shell-app/src/files_window/` | 复用 `shell-compositor`、`shell-win32` | 多窗口/多标签惰性宿主管理、事件路由、与 Dock（Finder 图标）/ 径向菜单（`builtin:explorer`）/ Spotlight / 全局快捷键 / 设置窗口实时联动 |

---

## 2.2 模块 / 功能裁剪与重构清单

### A. 保留与高保真移植模块（进入 `crates/shell-files`）

| 模块 | 来源（Rustyfiles） | 保留内容与工程重构要点 |
| :--- | :--- | :--- |
| **全异步目录枚举与排序引擎** | `rf-app/folder_view.rs` | 彻底离主线程扫描（优先 Win32 `FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH`）、增量分页提交、自然排序（名称/修改日期/大小/种类，文件夹置顶可选）、`notify = "8"` 防抖刷新 |
| **虚拟归档浏览（Archives as Folders）** | `crates/rf-archive` | ZIP / 7z / TAR / RAR / ISO 透明当作文件夹进入浏览与提取；ZIP / 7z / TAR 支持基础就地增删与解压；流式读取防止大归档 OOM |
| **高速文件操作引擎 + 撤销栈** | `rf-app/ops.rs` | 异步流式复制/移动/重命名/新建文件夹、移入系统回收站（`IFileOperation`）、冲突处理（覆盖/跳过/保留两者）、实时进度回调与操作撤销/重做（`Ctrl+Z` / `Ctrl+Y`） |
| **多标签页 & 双窗格分屏** | `rf-app/workspace.rs` | 多标签浏览（`Ctrl+T` / `Ctrl+W`）、标签页拖出独立窗口、一键切换单/双窗格分屏 |
| **树形列表 / 图标 / 分栏三视图** | `rf-app/folder_view.rs` | 列表视图（含文件夹内联展开 disclosure 箭头）、图标网格视图、macOS 分栏（Column）视图 |
| **Quick Look 快速预览** | `rf-app/preview.rs` | 选中按 `Space` 弹出 Liquid Glass 预览层：图片（参考 `shell-win32/src/photo_loader.rs`）、纯文本/代码预览、音视频封面与基础元数据、归档内容清单、文件夹统计 |
| **Windows Shell 互操作** | `crates/rf-win` | 磁盘卷与移动设备热插拔、右键菜单（自绘高频项 + 按需系统扩展）、文件属性、默认打开与“打开方式”、跨进程 OLE 拖入/拖出（复用并扩展 `shell-win32/src/drop_target`） |
| **目录内实时过滤 & 搜索** | `rf-app` 搜索核心 | 侧栏底部 `过滤` 框实时过滤当前列表；右下角搜索触发子目录异步搜索（支持通配符/扩展名/大小过滤） |
| **高频效率工具** | `rf-app` 实用工具 | 批量重命名弹窗、按需计算文件夹大小、在终端中打开当前路径（对应顶部 `[>_]` 按钮） |

### B. 对齐参考截图的新增特性

| 模块 | 功能定义 |
| :--- | :--- |
| **左侧顶部「暂存架（Drop Shelf）」** | 固定在左侧交通灯下方与书签列表上方的柔和圆角玻璃拖放区；支持将跨目录/跨标签文件拖入暂存，查看暂存数量/缩略堆叠，再批量拖出复制/移动至目标目录，或一键打包/清空 |

### C. 彻底剔除与替代的冗余/冲突模块

| 被剔除模块 | 剔除原因（与 NanoDock 的冲突点） | 替代融合方案 |
| :--- | :--- | :--- |
| **GPUI / `gpui-kit` / `gpui-pre-windows` UI 层** | 违反 `crate_deps.rs` 禁止竞争 UI 运行时红线，双倍体积与显存开销 | 100% 替换为 `Rune` + `macos-kit` + `macos-optical` |
| **HyperSearch 全局启动器（`Alt+Space`）** | 与 NanoDock 内置 `Spotlight`（`shell-app/src/spotlight.rs` + `shell-win32/src/indexer`）功能重复并抢占快捷键 | 将 `shell-files` 文件检索作为可选数据源接入既有 Spotlight |
| **实验性桌面壳 / Dock / Launcher** | 与 NanoDock 本体（Dock、Launchpad、菜单栏）直接冲突 | 彻底移除 |
| **独立设置窗口 & `locales/*.json` 体系** | 割裂用户体验与多语言状态 | 移除独立窗口；配置合入 `ShellSettings`，词条合入 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs` |
| **强杀 `explorer.exe` / 改写 `Winlogon` 替换默认 Shell** | 违反 `explorer_guard.rs` Gate 13 安全红线 | 仅提供**可逆的用户级入口**：Dock 访达图标路由、径向菜单 `builtin:explorer` 路由、全局快捷键（`Win+E` 接管默认关闭，退出自动释放） |
| **磁盘 Treemap 可视化 & `macos/` Swift 目录** | NanoDock 仅面向 Windows 11，Treemap 非首批高频核心 | 首批裁剪，保留未来扩展位 |

---

## 2.3 UI 重构与组件复用方案（对齐参考截图）

### 1. 页面布局蓝图

```text
┌───────────────────┬──────────────────────────────────────────────────────────┐
│ ● ● ●  (交通灯)    │ [< >] 下载    [>_]  [⊞ ☰ ◫ •••]  [⇅ ◧]  [🗑]  [▾] [□▾] │  ← 52pt 顶部悬浮玻璃工具栏
│ ┌───────────────┐ │──────────────────────────────────────────────────────────│
│ │    暂存架      │ │ 名称                    │ 修改日期 ▾ │ 大小   │ 种类     │  ← 28pt Sticky 表头
│ └───────────────┘ │──────────────────────────────────────────────────────────│
│ ───────────────── │   [ico] orca-macos...   │ 2026/12/9  │ 254 MB │ 磁盘映像  │  ← 透明奇数行
│ 书签              │ ╭──────────────────────────────────────────────────────╮ │
│  🖥 桌面          │ │ [ico] 赔钱机场.yaml   │ 2026/12/1  │ 501 KB │ YAML   │ │  ← r=8pt 圆角斑马纹偶数行
│ ╭───────────────╮ │ ╰──────────────────────────────────────────────────────╯ │
│ │ ⬇ 下载        │ │ > [📁] 2026综合测评...  │ 2026/9/13  │   --   │ 文件夹   │  ← Outline 15pt/级展开三角
│ ╰───────────────╯ │   ...                                                    │
│  📄 文稿          │                                                          │
│  ...              │                                                          │
│ 位置 (C:/D:/网络) │                                                          │
│ ───────────────── │──────────────────────────────────────────────────────────│
│ Q 过滤       •••  │ < > ^  ▸ [⬇] 下载 ▸                            Q   •••  │  ← 28pt 底部路径与状态栏
└───────────────────┴──────────────────────────────────────────────────────────┘
```

### 2. 分区与 `macos-kit` 现有组件复用映射

| 界面区域 | 复用的 `macos-kit` 组件与 Token | 关键视觉规范与定制点 |
| :--- | :--- | :--- |
| **窗口容器与材质** | `MacWindowChrome`、`ShadowElevation::WindowActive/Inactive`、`shell-compositor` `HostBackdrop` | 无边框自绘标题栏；支持 `Reduce Transparency` 自动退化为纯色不透明表面；严禁调用 `apply_bento_card_border`（Gate 16） |
| **左上交通灯** | `MacTrafficLights` | 标准间距 `pad = [0, 8, 0, 0]`，支持组悬停显符号、失焦灰显、`Alt` 绿灯切换 |
| **左侧悬浮玻璃侧栏** | `MacSidebar`（支持 `FloatingGlass` / `EdgeToEdge`，自动跟随全局 `preferences.tiled_sidebar`）、`MacSidebarSection`、`MacSidebarSectionHeader`、`MacSidebarItem` | 统一 `r = 8pt` 胶囊高亮；分组适配 Windows：**书签**（桌面/下载/文档/图片/音乐/视频/用户目录/固定目录/回收站）、**云盘**（自动检测 OneDrive，无则隐藏）、**位置**（此电脑/本机盘符/可移动设备）、**网络**（映射驱动器/SMB 共享） |
| **左上「暂存架」** | `MacSidebar` 顶部槽位 + `apply_material_with_radius` 柔和凹槽玻璃卡片 | 空态显示居中弱提示“暂存架”；有文件时展示缩略堆叠 + 计数徽章 + 拖拽移出/一键清空 |
| **顶部玻璃胶囊工具栏** | `MacToolbar`、`MacToolbarGroup`、`mac_toolbar_glass_button`、`mac_toolbar_group_button`、`MacToolbarPopUp`、`MacToolbarPullDown` | 从左到右编组：① `[<] [>]` 历史胶囊 + `15pt Bold` 当前目录名；② 弹性留白；③ `[>_]` 打开终端胶囊；④ `[网格 \| 列表 \| 分栏 \| •••]` 视图分段胶囊；⑤ `[⇅ 排序 \| 预览切换]` 双联胶囊；⑥ `[🗑]` 独立圆钮；⑦ `[操作▾]` `[分屏布局▾]` 下拉胶囊；单标签极简不显示标签条，≥2 标签自动优雅展开 |
| **主列表与树形展开** | `MacTable`、`MacOutlineView`、`TableSelectionModel`、`TableColumnResizeState`、`apply_scroll_edge_hard` | 100% 匹配截图：`28pt` 吸顶表头、`MacIcon::LIST_SORT_{ASC,DESC}` 右对齐排序指示、`x = 10pt / r = 8pt` 圆角斑马纹 `_BG` 胶囊、`15pt/级` 文件夹 disclosure 展开弹簧动画、`Shift/Ctrl` 多选；扩展**虚拟视口切片（Virtual Viewport）**支持 10 万级目录 |
| **图标网格 / 分栏视图** | `ScrollSpec` + 选中态 Token + `MacSplitView`（级联分栏） | 网格采用连续圆角缩略图卡 + 双行截断文件名；分栏视图用 `MacSplitView` 级联列 + 末列元数据预览 |
| **底部导航与路径栏** | `28pt` 底栏 + 紧凑导航胶囊 + 可交互面包屑 + `MacToolbarSearch` | 左侧 `< > ^` + 可点击/可拖入文件的面包屑（含当前目录微图标）；右侧搜索按钮与更多菜单；侧栏底部保留 `Q 过滤` 实时过滤框与 `•••` |
| **弹出层与 Quick Look** | `DualPlaneOverlayHost`、`MacMenu`、`MacPopover`、`MacAlertSheet`、`MacTooltip` | 全部菜单、重命名/删除确认 Sheet、传输进度 Popover、Quick Look 浮窗均走 `macos-kit` 覆盖层体系 |

### 3. 统一使用 NanoDock 图标体系

建立**两层统一图标管线**，彻底消除图标风格割裂：

1. **界面功能图标（UI Chrome / 侧栏 / 工具栏 / 面包屑）**：
   - 全部使用 `macos-kit/src/icons.rs` 的纯矢量 `MacIcon`（统一 `16×16` / `24×24` viewBox、统一描边与 `currentColor` 亮暗自适应）。
   - **直接复用已有矢量**：`CHEVRON_LEFT/RIGHT/UP/DOWN`、`SEARCH`、`XMARK_CIRCLE_FILL`、`FOLDER`、`DOC`、`TRASH`、`SHARE`、`REFRESH`、`EYE`、`LIST_SORT_{ASC,DESC}`、`LIST_DISCLOSURE_{RIGHT,DOWN}`、`GEAR`、`PLUS`。
   - **同规范新增约 14 个矢量**：`TERMINAL`（`>_`）、`VIEW_GRID`、`VIEW_LIST`、`VIEW_COLUMNS`、`ELLIPSIS_CIRCLE`、`ARROW_UP_ARROW_DOWN`、`SIDEBAR_RIGHT`、`SPLIT_PANES`、`DESKTOP`、`DOWNLOAD_CIRCLE`、`HOME`、`FILM`、`MUSIC_NOTE`、`PHOTO`、`APP_GRID`、`CLOUD`、`HARD_DRIVE`、`NETWORK_SERVER`、`ARCHIVE_BOX`。
2. **应用身份与文件实体图标（Dock / 列表文件 / 文件夹 / 缩略图）**：
   - **NanoFiles 应用主图标**：直接复用 `shell-win32/src/icons/dock_art.rs` 中的程序化 `MacStyledApp::Finder` 高清图标（支持 mipmap 与 squircle 规范）。
   - **文件夹与回收站图标**：直接复用 `shell-win32/src/icons/tile_and_cache.rs` 的 macOS 蓝色文件夹与废纸篓管线。
   - **文件类型与缩略图**：统一接入 `shell-win32/src/icon_cache` 异步加载器与 `RNICON01` 磁盘缓存（按扩展名复用通用类型图标，按路径+mtime 缓存图片缩略图），不另建 Rustyfiles 独立图标缓存。

---

## 2.4 设置页面融合方式（零独立设置窗口）

彻底移除 Rustyfiles 独立设置窗口与独立配置文件，完全接入 NanoDock 现有声明式设置体系：

### 1. 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 中新增 `#[serde(default)]` 字段 `pub files: NanoFilesPreferences`（保障旧版 `settings.json` 零破坏兼容）：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoFilesPreferences {
    // 常规与视图
    pub enabled: bool,                    // 启用内置 NanoFiles 总开关
    pub default_view: u32,                // 0=列表, 1=图标, 2=分栏
    pub default_sort: u32,                // 0=名称, 1=修改日期, 2=大小, 3=种类
    pub folders_first: bool,              // 文件夹置顶
    pub show_hidden_files: bool,          // 显示隐藏文件与系统点文件
    pub show_extensions: bool,            // 始终显示文件扩展名
    pub show_drop_shelf: bool,            // 侧边栏显示「暂存架」
    pub show_path_bar: bool,              // 显示底部路径栏
    pub double_click_open: bool,          // 双击打开（关闭则单击打开）
    pub compact_rows: bool,               // 紧凑行高
    // 浏览与预览
    pub quick_look_enabled: bool,         // 空格键 Quick Look 快速预览
    pub browse_archives_as_folders: bool, // 压缩包作为文件夹直接浏览
    pub calculate_folder_sizes: bool,     // 自动计算子文件夹大小（默认 false）
    pub confirm_permanent_delete: bool,   // 永久删除前二次确认
    pub show_thumbnails: bool,            // 列表/网格显示图片缩略图
    pub default_terminal: u32,            // 0=Windows Terminal, 1=PowerShell, 2=CMD
    // 系统与入口集成
    pub intercept_dock_finder: bool,      // 点击 Dock 访达图标打开 NanoFiles
    pub intercept_radial_explorer: bool,  // 径向菜单「文件」打开 NanoFiles
    pub intercept_win_e: bool,            // 可逆接管 Win+E（默认 false，退出释放）
    pub index_for_spotlight: bool,        // 向 Spotlight 提供文件检索数据源
    pub custom_bookmarks: Vec<String>,    // 自定义侧边栏书签路径列表
}
```

### 2. 设置窗口独立分组接入（`crates/shell-ui/src/settings_window.rs`）

遵守 `PAGES` 原有 `0..17` 索引不可变约束，在尾部追加 3 个页面，并在 `NAVIGATION` 新增第 5 个独立设置组 `NanoFiles`（排在 `Menu` 之后、`Other` 之前）：

- **新增页面索引**：
  - `18`：`FilesGeneral`（**常规与视图**）—— 默认视图、默认排序、文件夹置顶、隐藏文件、文件扩展名、暂存架显示、路径栏、行高密度、默认终端。
  - `19`：`FilesBehavior`（**浏览与预览**）—— 空格 Quick Look、压缩包透明浏览、图片缩略图、文件夹大小计算、永久删除确认、清除缩略图缓存命令按钮。
  - `20`：`FilesIntegration`（**系统与入口**）—— 启用总开关、Dock 访达接管、径向菜单接管、可逆 `Win+E` 实验接管、Spotlight 索引融合、自定义书签管理与重置默认书签。
- **`NAVIGATION` 结构**：
  - `GlobalSettings` (`&[0, 9, 10, 17]`)
  - `Dock` (`&[1, 4, 16, 3]`)
  - `Menu` (`&[2, 11, 5, 12]`)
  - **`NanoFiles` (`&[18, 19, 20]`)** ← 新增独立设置组
  - `Other` (`&[7, 13]`)

### 3. 全链路联动
- **声明式控件复用**：全部复用现有 `Control::{Section, Switch, Choice, Step, Command}` 与 `MacGroupedForm` / `MacFormRow`。
- **搜索与四语同步**：接入 `shell-ui/src/settings_search.rs`（设置顶部搜索直达任意配置项）与 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs`。
- **热生效与快捷入口**：在 `shell-app/src/settings_window/{pages,preferences,host}.rs` 中持久化并实时广播所有已打开的 `NanoFiles` 窗口刷新；NanoFiles 工具栏 `••• -> 偏好设置` 直接调用 `rt.open_settings_page(18)`。
- **快捷键融合**：在 `shell-win32/src/dock_store/shortcuts.rs` 的 `ShortcutAction` 中追加 `OpenFiles`（默认 `Alt+E`），自动接入全局快捷键设置页的冲突检测与自定义录制。

---

## 2.5 分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每个阶段完成后均需通过 `cargo gc clippy -p <crate> --tests -- -D warnings`、`cargo gc test -p <crate>` 与 `cargo gc test -p shell-app --test architecture_lints`。

### Stage 0：规范冻结与依赖审计
- **目标**：审计 `gelenmedya/rustyfiles` 源码边界与依赖许可证，排除任何 GPL/AGPL 传递依赖及多版本 `windows` 冲突。
- **交付物**：
  - 在 `openspec/changes/nanofiles-integration/` 固化 OpenSpec 设计文档（模块拆分清单、文件行数预算、数据结构契约）。
  - 冻结归档 crate 选型（纯 Rust `zip` / `tar` / `sevenz-rust2` / 只读 ISO；RAR 作为可选 feature，不阻塞默认纯 Rust 构建）。

### Stage 1：文件核心引擎搭建（`crates/shell-files`）
- **目标**：构建完全独立于 UI、高并发、可独立单测的纯 Rust 文件引擎（单文件严格 < 500 行，模块根 < 150 行且无 `fn`/`impl`）。
- **子模块**：
  - `model.rs`：纯数据结构（`FileEntry`、`DirSnapshot`、`SortSpec`、`FilterSpec`、`ShelfItem`、`ArchiveUri`、`TransferProgress`）。
  - `fs_listing/`：基于 `FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH` 的流式列举、自然排序、增量过滤、展开子树缓存。
  - `watcher.rs`：复用 `notify = "8"` 的防抖变更监听。
  - `ops/`：多线程大缓冲异步复制/移动、冲突策略、取消令牌、撤销/重做栈、经 STA 线程的回收站删除（`IFileOperation`）。
  - `archive/`：虚拟归档浏览层（如 `C:\foo.zip\bar` 透明映射 `DirSnapshot`）与流式解压/就地编辑。
  - `win_shell/`：独立 **单线程 STA Worker**，封装卷枚举、Known Folders、右键菜单项查询与执行、属性弹窗、终端启动。
  - `shelf.rs`：暂存架会话管理（去重、路径失效清理、批量任务生成）。
- **验证**：10 万条虚拟条目排序单测、归档穿透浏览单测、撤销栈测试、STA/MTA 隔离红线全绿。

### Stage 2：图标与组件库补全（`macos-kit` & `shell-win32`）
- **目标**：在不破坏现有像素回归基线的前提下，补齐 NanoFiles 所需 `MacIcon` 与虚拟列表能力。
- **任务**：
  - 在 `macos-kit/src/icons.rs` 补齐 ~14 个文件管理专属 SF 风格矢量图标。
  - 为 `macos-kit/src/containers/list_table` 增加**虚拟视口切片接口**（仅渲染可见行 ± 8 行缓冲）、键盘导航/展开折叠、输入首字母跳转与列宽拖拽回调。
  - 在 `shell-win32/src/icon_cache` 扩展文件类型图标与图片缩略图异步通道（按扩展名去重缓存，缩略图并发 ≤ 2，内存硬上限）。
  - 在 `macos-kit-studio` 增加 `NanoFiles` Specimen 验证三态（Light / Dark / Reduce Transparency）。

### Stage 3：NanoFiles UI 视图重构（`shell-ui/src/files/`）
- **目标**：在 `#![forbid(unsafe_code)]` 下 100% 还原参考截图的 Liquid Glass 界面。
- **子模块**：
  - `state.rs`：标签页集合、单/双窗格、历史栈、选区、展开节点集、暂存架、传输任务浮窗、重命名内联编辑、Quick Look 状态。
  - `sidebar.rs`：交通灯留白 + 「暂存架」玻璃卡片 + 书签/云盘/位置/网络四分组 + 底部实时过滤与 `•••`。
  - `toolbar.rs`：7 组顶部悬浮玻璃胶囊 + 多标签页按需展开条。
  - `content_list.rs` / `content_grid.rs` / `content_columns.rs`：列表（圆角斑马纹 + 树形展开）、网格、分栏三视图。
  - `bottom_bar.rs`：`< > ^` + 可点击/可拖放面包屑 + 统计/进度微胶囊 + 搜索触发器。
  - `quick_look.rs` & `dialogs.rs`：空格 Quick Look 预览浮窗、批量重命名 Sheet、冲突确认 Sheet、传输进度 Popover。
- **验证**：`shell-ui` 单元测试 + `--snap` 离线三态快照目视核验。

### Stage 4：设置页融合与四语国际化（`shell-win32` + `shell-ui` + `shell-app`）
- **目标**：打通设置持久化、独立设置组展示、全局搜索与热生效闭环。
- **任务**：
  - `shell-win32` 落地 `NanoFilesPreferences` 与 `ShortcutAction::OpenFiles`。
  - `shell-ui` 扩展 `PAGES`（18..20）、`NAVIGATION`（新增 `NanoFiles` 分组）、`settings_search.rs` 与四语 i18n。
  - `shell-app/src/settings_window/{pages,preferences,host}.rs` 完成数据拼装、持久化保存与实时广播。
- **验证**：`settings_and_gallery` 集成测试通过，新增 NanoFiles 设置读写、重置与搜索用例。

### Stage 5：宿主窗口、OLE 拖拽与 NanoDock 生态打通（`shell-app`）
- **目标**：完成多窗口惰性宿主、跨进程拖拽及 NanoDock 入口路由融合。
- **任务**：
  - `shell-app/src/files_window/`：惰性窗口管理器（未打开时零 GPU 表面、零后台轮询；关闭即销毁表面与目录 watcher）。
  - **生态入口联动**：
    - Dock 访达图标点击 → 按 `intercept_dock_finder` 打开/聚焦 NanoFiles；
    - Dock 文件夹堆叠底部“在访达中打开” → 打开对应目录标签页；
    - 径向菜单 `builtin:explorer` → 按 `intercept_radial_explorer` 路由；
    - 全局快捷键 `OpenFiles`（及可选可逆 `Win+E`）；
    - Spotlight 文件结果“定位所在文件夹” → 在 NanoFiles 中打开并高亮选中。
  - **OLE 拖放**：复用扩展 `shell-win32/src/drop_target`，支持外部拖入（列表/面包屑/暂存架）与 `IDataObject` + `DoDragDrop` 向外部应用拖出。

### Stage 6：性能压测、视觉回归与全量门禁
- **压测验收标准**：
  - 10 万文件目录首屏出图 < 120ms，滚动流畅 60/120fps，UI 线程零磁盘阻塞；
  - 静止态维持 `0 fps` 休眠，CPU 占用 ~0%；
  - 未打开 NanoFiles 时对 NanoDock 冷启动耗时与常驻内存增量 ≈ 0；
  - 连续开关窗口 50 次无 GDI/COM/wgpu 句柄与显存泄漏。
- **全量验证命令**：
  - `cargo gc clippy -p <crate> --tests -- -D warnings`（逐 crate）
  - `cargo gc test -p <crate>`（逐 crate）
  - `cargo gc test -p shell-app --test architecture_lints`
  - `cargo gc check --workspace`
  - `--snap` 核验 NanoFiles 主窗口、Quick Look 与设置页 `NanoFiles` 分组的亮色 / 暗色 / Reduce Transparency 三态快照。

---

## 2.6 技术栈与性能保障措施

1. **零主线程 I/O 铁律**：目录列举、自然排序、归档解压、图标/缩略图解码、文件传输与 Shell 菜单查询全部离主线程异步执行；使用递增 `generation: u64` 丢弃过期目录返回，杜绝快速切换路径时的界面闪回。
2. **Win32 极速目录列举**：使用 `FindFirstFileExW`（`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`）大幅削减系统调用；针对 SMB/网络共享盘自动降级为懒加载图标并禁用激进缩略图预读，防止弱网拖死。
3. **虚拟化列表与有界缓存**：`MacTable` / `MacOutlineView` 仅向 Rune 提交可视视口 ±8 行节点；图片缩略图严格按目标槽位尺寸缩放后释放原图，LRU 内存封顶（如 64MB），快速滚动期间暂停提交新解码任务。
4. **静止 `0 fps` 与惰性生命周期**：目录 watcher 仅对激活路径存活；窗口最小化暂停后台预取；所有 NanoFiles 窗口关闭后彻底释放 GPU 表面与瞬态缓存。
5. **发布体积纪律**：沿用 `[profile.release]` 的 `opt-level = "s"` + `lto = "fat"`；优先纯 Rust 轻量依赖，避免引入 FFmpeg / ImageMagick 等重型外部库。

---

## 2.7 潜在冲突与风险点（含规避预案）

| 风险类别 | 具体冲突 / 风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **COM 线程模型冲突（高）** | `shell-app` 的 `os_services/thread_pool.rs` 是 MTA 池且受 Gate 18 强制禁止 `OleInitialize` / `COINIT_APARTMENTTHREADED`；但 `IContextMenu`、`IFileOperation`、OLE 拖拽均强制要求 STA。 | 在 `shell-files` 内建立独立的专用 STA Worker 线程（绝不经 `submit_mta`），通过 bounded channel 异步通信，并保证退出时与主线程 `OleThreadGuard` 生命周期隔离。 |
| **第三方右键扩展崩溃主进程（高）** | 劣质第三方 Shell 扩展（压缩软件/网盘右键项）在进程内执行 `IContextMenu::QueryContextMenu` 容易 AV 崩溃或死锁，一旦在 `shell-app.exe` 内发生将拖垮整个 Dock 与菜单栏。 | 默认右键菜单优先渲染 NanoFiles 自绘原生高频项（打开/打开方式/复制/剪切/粘贴/重命名/压缩/终端打开/属性/删除）；“更多系统选项”再按需加载第三方扩展，并预留可选子进程沙盒代理模式或超时保护隔离崩溃风险。 |
| **`Win+E` 接管与 `ExplorerGuard` 边界（中）** | `Win+E` 为 Windows 保留热键，`RegisterHotKey` 无法直接注册；低级键盘钩子易触发卡键或安全软件敏感；且必须严守 Gate 13（不碰 `explorer.exe`/`Winlogon`）。 | 默认**关闭** `Win+E` 接管，首选 Dock 访达图标 + 径向菜单 + `Alt+E`（标准 `RegisterHotKey`）；若用户手动启用 `Win+E` 实验选项，钩子必须带超时看门狗并挂载到 `ExplorerGuard::emergency_restore_all` 紧急还原链。 |
| **大目录图片缩略图内存峰值（中）** | 打开含数千张高分辨率照片目录时，并发解码容易瞬间拉满内存与 CPU。 | 仅解码视口可见项 + 有界 LRU（64MB 上限）+ 并发度 ≤ 2 + 缩放至槽位尺寸后立即释放原图；高速滚动时防抖延迟提交。 |
| **RAR / 加密归档纯 Rust 兼容性（中）** | ZIP / 7z / TAR 纯 Rust 生态成熟，而 RAR5 属专有格式，纯 Rust 库功能有限或依赖 C++ `unrar`。 | 默认构建启用纯 Rust `zip` / `tar` / `sevenz-rust2`（零额外 C++ 构建门槛）；RAR 作为可选 Cargo feature（默认只读或优雅提示使用系统关联应用打开）。 |
| **OLE 跨进程拖出阻塞事件循环（中）** | Win32 `DoDragDrop` 是同步模态消息循环，直接从 Rune 回调同步进入可能造成事件重入或悬停/动画状态卡死。 | 拖出前由 `shell-files` 异步备好 `IDataObject`，在 `winit` 事件循环安全外层调度触发 `DoDragDrop`；进入前暂停弹簧/悬停定时器，返回后强制复位指针状态机。 |
| **`size_budget` 行数与复杂度门禁（低）** | Rustyfiles 原 `folder_view.rs` / `workspace.rs` 单文件体量较大，整块搬运会直接触发 `size_budget.rs` 的 1,000 行与 `too_many_lines` 失败。 | 从 Stage 1 起严格按职责拆分小模块（目标单文件 ≤ 400 行，模块根只做 `mod` 与 `pub use`），严禁使用 `#[allow(clippy::too_many_lines)]`。 |

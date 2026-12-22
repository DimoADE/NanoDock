# NanoIsland（对标并融合 NodeLane Island 体验）内置灵动岛执行计划

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：在深度调研 **`Wy2926/nodelane-island`（NodeLane Island）** 产品机制与技术架构的基础上，采用 **Clean-Room（净室）纯 Rust 原生架构** 在 NanoDock 中融合打造内置桌面灵动岛系统（更名为 **NanoIsland**）。彻底规避 WebView2、双脚本运行时与许可证风险，直接复用 NanoDock 现有的 `macos-optical` GPU 光学着色器、`shell-widgets` 纯 Rust 沙盒插件生态与 GSMTC/歌词/遥测/通知底座，并完全融入 NanoDock 统一设置窗口与图标体系。

---

## 目录

- [一、`Wy2926/nodelane-island` 调研结论与合规边界](#一wy2926nodelane-island-调研结论与合规边界)
- [二、总体架构与融合原则](#二总体架构与融合原则)
- [三、模块 / 功能裁剪与重构清单](#三模块--功能裁剪与重构清单)
- [四、UI 重构、液桥着色器与空间防冲突方案](#四ui-重构液桥着色器与空间防冲突方案)
- [五、设置页面融合方式（零独立设置窗口）](#五设置页面融合方式零独立设置窗口)
- [六、分阶段可落地执行计划（Stage 0 – Stage 6）](#六分阶段可落地执行计划stage-0--stage-6)
- [七、技术栈与性能保障措施](#七技术栈与性能保障措施)
- [八、潜在冲突与风险点（含规避预案）](#八潜在冲突与风险点含规避预案)

---

## 一、`Wy2926/nodelane-island` 调研结论与合规边界

### 1. 原项目核心产品与技术画像

| 维度 | `Wy2926/nodelane-island` 调研事实 | 与 NanoDock 的适配度分析 |
| :--- | :--- | :--- |
| **核心交互亮点** | 桌面灵动胶囊，支持**点击/悬停展开**、**自动隐藏为边缘细条**、**四边贴边吸附（左右自动切竖排）**、以及标志性的**模块拖拽分离为桌面独立浮岛 + 靠近主胶囊触发“液桥（Liquid Bridge）”物理吸融** | 产品体验极具差异化，且与 NanoDock 的“物理弹簧 + Liquid Glass 光学材质”设计哲学高度同频 |
| **后端与前端技术栈** | Rust 轻量宿主 + **WebView2 前端渲染**（类 Tauri 路线，靠 HTML/CSS/SVG 实现液态动效） | **架构冲突**：NanoDock 坚持零 WebView2 / 纯 Rust `Rune` + `wgpu` DX12 + DirectComposition `HostBackdrop`；引入 WebView2 违反轻量化原则与 `crate_deps` 纪律 |
| **插件扩展体系** | 极简“纯基座”架构 + 内置插件商店 + 本地 `.island` 导入；插件使用 **Lua** 脚本与原生 **C/C++ `.dll`**（音乐歌词、天气、倒计时、网速、划词翻译、社区签到等） | **能力重叠且存在安全隐患**：NanoDock 已内置纯 Rust `rune-script` 沙盒运行时（`shell-widgets`，`250k ops / 4 MiB` 预算 + Workshop 插件商店 + 11 款内置 `.rn` 小组件），无需再引入 Lua 或危险的任意 `.dll` 加载 |
| **开源状态与许可证（高优警示）** | 在分发平台广泛流传为免费轻量工具，但主程序仓库在公开检索中**缺乏完整公开源码与明确 MIT / Apache-2.0 许可声明**（作者同系其他项目如 `node-comics` 采用 **GPL-3.0**） | **合规红线**：NanoDock 为 **MIT** 协议，**严禁直接拷贝、移植或逆向 `nodelane-island` 任何源码/资源/二进制**，必须采取 **100% 净室（Clean-Room）原生设计与实现**，仅对标并升华其交互范式 |

### 2. 核心融合决策

> **不搬运原代码、不引入 WebView2/Lua/任意 DLL；以 NanoDock 现有 `macos-optical`（GPU SDF 液桥着色器）+ `shell-widget-ir` / `shell-widgets`（统一沙盒插件与创意工坊）为双引擎，原生打造体验与安全性全面超越原版的 `NanoIsland`。**

---

## 二、总体架构与融合原则

严格遵循 `cargo gc test -p shell-app --test architecture_lints` 全部红线：

- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit`、`shell-widget-ir`、`shell-widgets` 保持 `#![forbid(unsafe_code)]` 且零 `windows*` 依赖。
- **Gate 2（`crate_deps.rs`）**：禁止引入 WebView2、Tauri、Electron 或其他竞争性 UI 框架。
- **Gate 15–18（`crate_deps.rs` / `ui_invariants.rs`）**：`windows* = { workspace = true }`；`apply_bento_card_border` 严禁用于灵动岛；`HostBackdrop` 透明浮岛窗口必须剥离 `WS_EX_LAYERED`（`layered = false`）；不向 MTA 池混用 STA COM。
- **Size Budget（`size_budget.rs`）**：单生产文件 ≤ 1,000 行，模块根 ≤ 200 行且不含 `fn`/`impl`，禁止新增 `#[allow(clippy::too_many_lines)]`。

### NanoIsland 五层 Crate 职责拓扑（最大化复用既有底座）

| 层级 | 目标 Crate / 模块 | 依赖约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **光学着色器层（扩展）** | `crates/macos-optical/` | 零窗口框架耦合，支持 WGSL + DXBC 预编译 | 基于既有的 `eval_conjoined_tooltip_sdf` 与 `CartoucheSpec`，扩展双胶囊 **Smooth-Min Metaball 液桥着色器（`LiquidBridgeSpec`）**，提供真实折射、液态边缘高光与 120fps 物理拉丝融合 |
| **插件协议与沙盒层（扩展）** | `crates/shell-widget-ir/` + `crates/shell-widgets/` | `#![forbid(unsafe_code)]`，零 `windows*` | 在 `WidgetSize` / `WidgetManifest` 中扩展 **Island 四态规格（`IslandCompact` 胶囊态 / `IslandExpanded` 展开态 / `IslandVertical` 侧边竖排态 / `IslandDetached` 独立浮岛态）**，使现有 11 款 `.rn` 小组件与 Workshop 插件商店直接兼容“上岛”与“分离” |
| **纯领域状态与 UI 层（新增）** | `crates/shell-ui/src/island/` | `#![forbid(unsafe_code)]`，零 `windows*` | `NanoIslandState`（停靠边、收起/胶囊/展开/拖拽分离状态机、`Spring2D` 物理弹性与液桥融合系数 `bridge_t`）、横/竖排自适应胶囊渲染、独立浮岛卡片渲染、内置活动模块（媒体+歌词/计时器/网速/通知速览）、四语 i18n、设置页新分组 |
| **窗口合成与交互层（扩展）** | `crates/shell-compositor/` | 仅 `windows* = { workspace = true }` | 透明非矩形 `WM_NCHITTEST` 穿透（空白画布鼠标穿透，胶囊与浮岛本体可命中）、四边磁吸定位与自动隐藏边缘探测条、`HostBackdrop` 材质绑定 |
| **宿主与生态编排层（新增）** | `crates/shell-app/src/island_window/` | 复用 `os_services`、`ScreenshotYieldController`、`toast_banner` 政策 | 惰性主岛窗口 + 分离浮岛窗口池调度、跨窗口拖拽接近度实时计算（驱动液桥合体）、与顶部 28 DIP 菜单栏/Dock/全屏/截屏的协同避让、订阅 GSMTC 媒体+`lyrics.rs` 歌词+系统遥测+WPN 临时提醒 |

---

## 三、模块 / 功能裁剪与重构清单

### A. 保留并原生升华的核心能力

| 功能模块 | 对标 NodeLane Island 体验 | NanoDock 原生重构与升华方式 |
| :--- | :--- | :--- |
| **液态胶囊交互与“液桥”分离/融合** | 拖拽模块脱离主岛成为独立桌面悬浮组件；推近主岛出现拉丝液桥并吸附融合 | 利用 `macos-kit::Spring2D` 驱动拖拽阻尼与弹回，当浮岛边缘距离主岛 `< 64 DIP` 时切换至联合画布并激活 `macos-optical` 的 **GPU 2D SDF Metaball 液桥着色器**，实现真实玻璃折射+高光液桥融合（远超 WebView SVG 黑底模糊） |
| **四边自由吸附 + 左右自动竖排** | 支持上/下/左/右边缘贴边及左/中/右对齐；左右停靠自动切换竖排布局 | `Alt + 左键` 或右键拖拽主岛支持四边磁吸；自动读取 `DockEdge` 规避与 Dock 重叠；贴靠左右边时向插件下发 `IslandVertical` 布局上下文，图标与精简指标自动竖向排布 |
| **智能展开、自动隐藏与事件唤醒** | 点击展开 / 悬停展开、移出自动缩为边缘细条、新消息/计时结束自动弹醒 | 复用 `toast_banner_poll` 的零空转帧调度范式：展开/收起由临界阻尼弹簧驱动，静止态严格 `0 fps`；支持“悬停延迟展开（可配 ms）”、“移出自动缩为极细边缘指示条”、“媒体切歌/番茄钟到期/高优通知瞬时唤出 3 秒后回落” |
| **统一沙盒插件生态与创意工坊** | 内置插件商店 + 本地 `.island` 导入，本体纯基座按需装载 | **直接复用并升级 `shell-widgets` Workshop**：支持在线商店浏览安装、本地 `.rn` / `.nanowidget` 包导入与 `WorkshopSecurityReport` 静态安全审计；**现有 11 款内置 `.rn` 小组件**（媒体中枢、番茄专注、Open-Meteo 天气、电池、系统遥测、待办、行情、快捷工具、便签等）直接升级适配 Island 形态，并支持桌面小组件与灵动岛之间无缝互转 |
| **开箱即用原生高保真“上岛”活动** | 音乐播放+歌词、网速、计时器、天气、系统状态 | 零重复采集，直接复用 NanoDock 已有系统服务：<br>① **音乐与实时歌词**：直连 `os_services/system_status/media.rs`（GSMTC 封面/切歌/进度）+ [`os_services/finder/lyrics.rs`](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-app/src/os_services/finder/lyrics.rs)（本地 `.lrc` 逐句滚动歌词）+ 动态音频频谱条；<br>② **实时网速/CPU 微胶囊**：复用 `os_services/throughput.rs` 与（若启用）`shell-sysmon` L0 遥测；<br>③ **倒计时与番茄专注**：复用 `focus_pomodoro.rn`；<br>④ **实时天气**：复用 `weather_air.rn`（Open-Meteo SWR 缓存）；<br>⑤ **轻通知/设备提醒**：可选承接蓝牙耳机电量弹窗、U 盘插入、音量/亮度 HUD 与 NanoShot 截屏完成微预览 |

### B. 彻底剔除的冗余 / 高风险 / 冲突模块

| 被剔除项 | 剔除原因 | 替代融合方案 |
| :--- | :--- | :--- |
| **WebView2 渲染前端与 HTML/CSS 动画** | 与 NanoDock 纯 Rust `Rune` 渲染体系冲突，增加常驻内存（50–150 MB）且无法与 `HostBackdrop` Liquid Glass 光学材质统一 | 100% 使用 `Rune` + `macos-optical` WGSL/DXBC 原生渲染 |
| **Lua 脚本引擎与任意第三方 `.dll` 插件加载** | 重复维护第二套脚本虚拟机；任意原生 `.dll` 直接运行在 `shell-app.exe` 进程内极易导致崩溃或恶意提权，破坏 NanoDock 安全边界 | 统一收归 `shell-widgets` 的纯 Rust `rune-script` 沙盒（`#![forbid(unsafe_code)]`，`250k ops / 4 MiB` 硬预算 + SSRF 防护 + 权限清单） |
| **社区签到类特定站点内置插件 / 独立划词翻译后台钩子** | 属于强个人化/站点绑定脚本，不应硬编码进桌面壳主程序；全局鼠标划词钩子易与编辑器/游戏冲突 | 保留为 `shell-widgets` Workshop 社区可选 `.rn` 插件由用户按需自行安装 |
| **独立托盘图标、独立配置文件与独立设置窗口** | 割裂用户体验与主题/语言同步 | 全部配置融合进 `%APPDATA%\rune-mac-shell\settings.json` 与 NanoDock 设置窗口 |

---

## 四、UI 重构、液桥着色器与空间防冲突方案

### 1. 与 NanoDock 现有桌面壳的空间防冲突协议（关键设计）

NanoDock 已经占用了屏幕顶部 **28 DIP 菜单栏**、底部/侧边 **悬浮 Dock** 以及右上角 **WPN 通知横幅**。为避免视觉打架，NanoIsland 定义 3 种明确的停靠拓扑模式：

| 停靠模式 | 几何定位与防冲突策略 | 适用场景 |
| :--- | :--- | :--- |
| **模式 A：顶栏融合灵动岛（默认推荐）** | 嵌合在主屏（或鼠标所在屏）顶部 28 DIP 菜单栏正中央空闲区（类似 MacBook Notch / Dynamic Island）；胶囊默认高度与顶栏齐平或微探出 `4 DIP`，展开时向下平滑拉伸为大圆角液态玻璃卡片，自动避让左侧应用菜单与右侧系统托盘区间 | 开启了 NanoDock 顶部菜单栏的用户（最无缝、零额外占用屏幕空间） |
| **模式 B：顶栏下方独立悬浮** | 停靠在工作区顶部下方（`y = menubar_h + 8 DIP`），支持左/中/右对齐；若隐藏了顶栏则贴近屏幕物理顶边 `y = 6 DIP` | 喜欢独立悬浮黑胶囊或禁用顶部菜单栏的用户 |
| **模式 C：左 / 右 / 底部贴边停靠** | 贴靠任意边缘时自动检测 `cfg.dock_position`：若与 Dock 同边则自动避开 Dock 包围盒（或提醒切换至对边）；贴靠左右边时自动切换为 **竖排紧凑胶囊**（宽 `36–42 DIP`） | 超宽带鱼屏、习惯侧边常驻状态条的用户 |

### 2. 视觉风格与组件复用（双外观模式 + 三态无障碍）

```text
[收起细条态]   ━━━━━━━━━━━━━━━   (自动隐藏贴边，宽 72 DIP × 高 5 DIP，新事件自动唤醒)

[紧凑胶囊态]   ╭───────────────────────────────────────────╮
              │ [♫ 专辑] 正在播放的歌词滚动...   │ 04:12 🍅 │  ← 多模块并排，可单模块拖出
              ╰───────────────────────────────────────────╯

[拖拽液桥态]   ╭─────────────────────╮░░░░╭───────────────╮
              │ [♫ 专辑] 歌词滚动...  ╰────╯  04:12 🍅     │  ← GPU SDF Smooth-Min 液桥拉丝
              ╰─────────────────────╯░░░░╰───────────────╯

[展开交互态]   ╭───────────────────────────────────────────╮
              │ [64×64 封面]  歌曲标题                     │
              │               歌手名 · 专辑名              │
              │               ━━━━━●────────────  1:42/3:50│
              │               [⏮]   [⏸]   [⏭]   [歌词]   │
              ╰───────────────────────────────────────────╯
```

- **双材质主题（跟随用户偏好与系统无障碍设置）**：
  1. **Liquid Glass 通透玻璃（默认，与 NanoDock 风格 100% 统一）**：复用 `macos-optical` 的 `LiquidGlassSpec`（`Regular`/`Spotlight` 档）+ 镜面高光微边 + DirectComposition `HostBackdrop`；自动响应亮/暗主题与 `Reduce Transparency`（退化为纯色高对比卡片）。
  2. **经典墨黑灵动岛（Obsidian OLED）**：复刻原版深邃纯黑胶囊 + 极细半透明微边高光，暗室与亮色壁纸下均具极高辨识度。
- **GPU 液桥着色器（`macos-optical` 增量扩展）**：
  - 复用既有 `eval_conjoined_tooltip_sdf` 数学基础，新增 `LiquidBridgeSpec`（传入主胶囊圆角矩形 `rect_a`、拖拽中浮岛圆角矩形 `rect_b`、融合平滑系数 `k = f(distance)`）；
  - 当两胶囊间距 `d > 64 DIP` 时 `k = 0`（零额外渲染开销）；当 `0 < d <= 64 DIP` 时，通过多项式 Smooth-Min（`smin(sdf_a, sdf_b, k)`）在同一透明桥接画布中一次性渲染出带连续折射与边缘高光的液态拉丝桥；
  - 当系统开启 **Reduce Motion（减弱动态效果）** 时，自动关闭液桥形变，降级为简洁的 `<= 80 ms` 透明度淡入淡出合并。
- **图标全面统一**：
  - 所有岛内控制按钮（播放/暂停/上切/下切/分离钉住/回收归岛/展开收起/静音/插件商店/设置）全部使用 [`macos-kit/src/icons.rs`](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/macos-kit/src/icons.rs) 的纯矢量 `MacIcon` 与 `shell-widget-ir::SfSymbol`（同规范补充约 8 个缺失图标：`ISLAND_PILL`、`DETACH_FLOAT`、`MERGE_BACK`、`WAVEFORM_MUSIC`、`TIMER_RING`、`LYRICS_QUOTE`、`SPEED_ARROW_UP_DOWN`、`STORE_BAG`）。

---

## 五、设置页面融合方式（零独立设置窗口）

彻底移除独立设置窗口与独立配置文件，完全接入 NanoDock 既有设置架构。

### 1. 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 中新增 `#[serde(default)]` 字段 `pub island: NanoIslandPreferences`：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoIslandPreferences {
    // 常规与外观
    pub enabled: bool,                    // 启用内置 NanoIsland 总开关（默认 false，按需开启）
    pub style_mode: u32,                  // 0=Liquid Glass 跟随系统, 1=经典墨黑灵动岛
    pub dock_mode: u32,                   // 0=顶栏融合, 1=顶栏下方悬浮, 2=左侧竖排, 3=右侧竖排, 4=底部停靠
    pub horizontal_align: u32,            // 0=居中, 1=靠左, 2=靠右（顶/底模式有效）
    pub scale_percent: u32,               // 整体缩放 80..=140（默认 100）
    pub monitor_policy: u32,              // 0=主显示器, 1=跟随鼠标所在屏
    // 交互与避让
    pub expand_trigger: u32,              // 0=悬停自动展开, 1=仅点击展开
    pub hover_expand_delay_ms: u32,       // 悬停展开延迟 100..=800 ms（默认 220）
    pub auto_hide: bool,                  // 空闲自动缩为边缘细条
    pub auto_hide_delay_secs: u32,        // 自动隐藏延迟 2..=30 s（默认 5）
    pub hide_in_fullscreen: bool,         // 全屏应用/游戏/演示模式自动完全隐藏（默认 true）
    pub hide_when_maximized: bool,        // 活动窗口最大化时自动收起（默认 false）
    pub enable_liquid_bridge: bool,       // 启用拖拽分离与“液桥”融合动画（默认 true）
    // 内置活动与插件槽位
    pub show_media_lyrics: bool,          // 媒体播放与本地 .lrc 实时歌词上岛
    pub show_network_speed: bool,         // 实时上传/下载网速微指标
    pub show_system_hud: bool,            // 音量/亮度/蓝牙电量/截屏完成临时灵动提醒
    pub mounted_plugins: Vec<String>,     // 挂载在主岛上的 shell-widgets 插件 ID 顺序列表
    pub detached_plugins: Vec<DetachedIslandSlot>, // 已拖出到桌面的独立浮岛坐标与状态记忆
}
```

### 2. 设置窗口独立分组接入（`crates/shell-ui/src/settings_window.rs`）

严格遵守 `PAGES` 原有 `0..17` 索引稳定不变约束，按实际合入顺序尾部追加 2 个页面，并在 `NAVIGATION` 新增独立设置组 **`NanoIsland`**：

- **新增页面（2 页）**：
  - `IslandGeneral`（**常规与停靠**）：启用总开关、材质外观（Liquid Glass / 经典墨黑）、停靠位置与对齐方式、缩放滑块（支持实时预览 `preview_slider`！）、多屏策略、展开方式与悬停延迟、自动隐藏与全屏/最大化避让、液桥动画开关。
  - `IslandModules`（**模块与扩展**）：媒体与歌词开关、网速指标开关、系统 HUD 提醒开关、已上岛模块启停与排序列表、一键重置所有独立浮岛回岛、以及直达“小组件/插件创意工坊（Workshop）”的命令按钮（复用现有 `WidgetGallery` / Workshop 入口）。
- **全局快捷键融合（`crates/shell-win32/src/dock_store/shortcuts.rs`）**：
  - 在 `ShortcutAction` 追加 `ToggleIsland`（呼出/收起或临时显隐灵动岛），自动接入「全局设置 -> 快捷键」。
- **四语同步与设置搜索**：接入 `settings_search.rs` 与 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs`；灵动岛右键菜单“灵动岛设置…”直接调用 `rt.open_settings_page(...)`。

---

## 六、分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每阶段完成必跑 `cargo gc clippy -p <crate> --tests -- -D warnings`、`cargo gc test -p <crate>` 与 `cargo gc test -p shell-app --test architecture_lints`。

### Stage 0：OpenSpec 冻结与协议设计
- **目标**：明确 Clean-Room 边界，冻结 `shell-widget-ir` Island 视图规格与 `macos-optical` 液桥 SDF 数学契约。
- **交付物**：
  - 在 `openspec/changes/nanoisland-integration/` 编写 `proposal.md` / `design.md` / `tasks.md`（含单文件行数预算、顶栏融合碰撞区计算规则、跨屏拖拽状态机定义）。

### Stage 1：GPU 液桥着色器与 IR 规格扩展（`macos-optical` & `shell-widget-ir` & `shell-widgets`）
- **目标**：打通底层视觉特效原语与统一沙盒插件协议。
- **任务**：
  - `macos-optical`：扩展 `LiquidBridgeSpec`（双圆角矩形 Smooth-Min SDF + Liquid Glass 折射与边缘高光），更新 WGSL 与 DXBC 预编译哈希，增加单元测试验证 `k = 0` 退化等价性与边界连续性。
  - `shell-widget-ir`：在 `WidgetSize` / `WidgetManifest` 扩展 `IslandCompact`、`IslandExpanded`、`IslandVertical`、`IslandDetached` 能力声明（完全向后兼容既有桌面小组件 `.rn` 脚本）。
  - `shell-widgets`：为首批 4 款高频内置 `.rn` 脚本（`desk_hub.rn` 媒体、`focus_pomodoro.rn` 番茄钟、`weather_air.rn` 天气、`system_pulse.rn` 遥测）补充 Island 紧凑/展开视图分支；在 Workshop 商店中支持按“支持灵动岛”标签筛选。
- **验证**：`macos-optical` 离屏着色器回归测试 + `shell-widgets` 沙盒预算单测全绿。

### Stage 2：灵动岛状态机与纯声明式视图（`shell-ui/src/island/` & `macos-kit`）
- **目标**：在 `#![forbid(unsafe_code)]` 下实现横/竖排胶囊、展开面板、独立浮岛及媒体/歌词原生卡片。
- **子模块拆分**（单文件 < 500 行，模块根 < 150 行）：
  - `state.rs`：岛状态机（`HiddenEdge -> Compact -> Expanded -> DraggingDetach -> BridgingMerge`）、弹簧参数与停靠几何计算。
  - `capsule.rs`：横向与纵向紧凑胶囊布局（含自动截断防溢出、多模块分隔与单模块拖拽手势触发）。
  - `expanded.rs`：展开态卡片容器（支持媒体+滚动歌词大卡片、番茄钟控制、天气逐时卡、及任意 `shell-widget-ir` 插件树渲染）。
  - `detached.rs`：拖出桌面的独立浮岛视图（支持单卡片缩放、双击或拖回主岛吸融、右键回归主岛）。
  - `bridge_layer.rs`：拖拽接近期间调用 `macos-optical::LiquidBridgeSpec` 的融合渲染层（`Reduce Motion` 下自动切淡入淡出）。
  - `macos-kit/src/icons.rs`：补充 ~8 个灵动岛专属 `MacIcon` 矢量。
- **验证**：状态机单测 + `macos-kit-studio` 新增 `NanoIsland`（含液桥动态滑块调节）Specimen，核验亮色 / 暗色 / Reduce Transparency / 经典墨黑四态。

### Stage 3：窗口合成、穿透与四边吸附（`shell-compositor`）
- **目标**：解决透明不规则胶囊/液桥画布的鼠标穿透、四边磁吸与自动隐藏边缘感知。
- **任务**：
  - 在 `shell-compositor` 新增 `island_surface` 模块：实现基于实时胶囊包围盒集合的 `WM_NCHITTEST`（透明空白区返回 `HTTRANSPARENT` 完全不拦截底层点击；胶囊与浮岛本体精确响应悬停/点击/拖拽）。
  - 复用 `shell-compositor/src/window_style_helpers/topmost_zorder.rs` 确保灵动岛处于正确 Z-order（低于全屏右键菜单/截图选区层，高于普通窗口）。

### Stage 4：设置页融合与四语国际化（`shell-win32` + `shell-ui` + `shell-app`）
- **目标**：完成 `NanoIslandPreferences`、`ShortcutAction::ToggleIsland`、独立设置组 `NanoIsland` 与热生效闭环。
- **任务**：
  - `shell-win32` 落地 `NanoIslandPreferences`（含 `DetachedIslandSlot` 坐标记忆，多屏断连时自动安全钳制回主屏）。
  - `shell-ui` 追加 `IslandGeneral`、`IslandModules`、`NAVIGATION` 分组 `NanoIsland`、`settings_search.rs` 与四语 i18n。
  - `shell-app/src/settings_window/` 接入实时缩放预览 `preview_slider` 与保存后热同步。
- **验证**：`settings_and_gallery` 集成测试通过。

### Stage 5：宿主窗口池、跨窗拖拽与全壳生态联动（`shell-app/src/island_window/`）
- **目标**：打通主岛窗口、独立浮岛窗口池、跨窗液桥衔接与全壳数据订阅。
- **任务**：
  - **惰性生命周期**：当 `preferences.island.enabled == false` 时，**零窗口创建、零 GPU 表面、零事件订阅**。
  - **数据零冗余直连**：直接复用 `ShellRuntime` 已有的 `last_media_playback`、`Lyrics`（`finder/lyrics.rs`）、`throughput.rs` 网速与 `shell-widgets` 运行时句柄，不另起任何重复系统轮询线程。
  - **跨窗口液桥协调**：当用户拖拽某个独立浮岛靠近主岛 `< 64 DIP` 时，宿主临时扩展主岛透明透明桥接包围盒覆盖两者、隐身独立浮岛窗口并由主岛单 Surface 渲染无缝 GPU 液桥；若用户拖远 `> 80 DIP` 则无闪烁切回独立小窗，释放大画布显存！
  - **全屏/截屏/顶栏协同**：接入 `ScreenshotYieldController` 与 `is_quns_fullscreen_or_presentation`（全屏游戏/视频/PPT 自动隐身）；顶栏融合模式下与 `menubar_sections` 共享中央预留宽，防止与长应用菜单文字碰撞。

### Stage 6：动效压测、三态视觉回归与全量门禁
- **压测与验收指标**：
  - 静止胶囊态与自动隐藏态严格 **`0 fps`**，CPU 占用 ~0%；
  - 液桥拖拽融合与展开弹簧动画稳定 120 fps，无黑边/撕裂/鼠标穿透失效；
  - 禁用 NanoIsland 时对 NanoDock 冷启动耗时与常驻内存增量 = 0；
  - 连续拖拽分离/融合 100 次、插拔副屏显示器切换 DPI 拓扑无崩溃与显存泄漏。
- **全量验证命令**：
  - `cargo gc clippy -p <crate> --tests -- -D warnings`（逐 crate）
  - `cargo gc test -p <crate>`（逐 crate）
  - `cargo gc test -p shell-app --test architecture_lints`
  - `cargo gc check --workspace`
  - `--snap` 审查 NanoIsland 紧凑态/展开态/竖排态/液桥态与设置页 `NanoIsland` 分组的亮色 / 暗色 / Reduce Transparency 三态快照。

---

## 七、技术栈与性能保障措施

1. **按需大画布切换（防全屏透明常驻显存浪费）**：平时主岛与独立浮岛均只申请紧贴自身包围盒的小尺寸 `HostBackdrop` 表面（仅几百 KB 显存）；**仅在用户实际拖动浮岛靠近主岛的几百毫秒内**动态切换至覆盖两者的局部联合桥接 Surface 渲染液桥，松手合并或拖离后立即收缩回紧凑表面。
2. **静止 `0 fps` + 事件驱动**：借鉴 `toast_banner_poll` 机制——仅在弹簧动画未收敛、歌词滚动切句或音频频谱激活时请求重绘；无音乐播放且静止时完全休眠 `0 Hz`。
3. **沙盒硬预算防插件拖垮桌面壳**：所有自定义/商店插件运行在 `shell-widgets` 的独立后台线程，受 `250k ops` / `4 MiB` 内存硬限额与 SSRF 网络限制保护，即使第三方脚本死循环也只会触发该模块单卡健康降级，绝不影响 NanoIsland 主岛与 NanoDock 壳体。
4. **预编译 DXBC 着色器**：新增的 `LiquidBridge` WGSL 着色器走 `macos-optical` 现有编译期 DXBC 预编译与哈希校验管线，保证首次拖拽液桥时零着色器卡顿（Zero Shader Stutter）。

---

## 八、潜在冲突与风险点（含规避预案）

| 风险类别 | 具体冲突 / 风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **开源合规与许可证风险（高）** | `Wy2926/nodelane-island` 未见明确 MIT/Apache-2.0 公开完整源码仓库，直接复用代码或二进制将污染 NanoDock 的 MIT 协议。 | 严格执行 **100% Clean-Room 净室实现**：不引入其任何源码、资产、Lua 脚本或 `.island` 二进制包，所有动画、插件协议与逻辑均在 NanoDock 现有 MIT 底座上原创编写。 |
| **与 28 DIP 顶部菜单栏视觉/命中冲突（高）** | 顶栏左侧有应用菜单、右侧有托盘与状态图标；灵动岛在顶栏居中展开时可能遮挡较长的应用菜单或抢占菜单栏鼠标点击。 | 顶栏融合模式下由 `menubar` 计算左右集群实时边界，灵动岛紧凑态宽度动态受限于中间安全空隙（超宽自动截断/折叠次要模块）；仅展开态临时向下垂出覆盖内容区，移出立即收回；同时提供“顶栏下方悬浮”与“左右侧边竖排”模式一键切换。 |
| **多屏混合 DPI 下拖拽液桥坐标错位（中）** | 主岛在 150% DPI 主屏、浮岛从 100% DPI 副屏拖回时，跨屏坐标系与逻辑 DIP 换算容易导致液桥瞬间跳变或拉丝错位。 | 所有接近度判断与液桥衔接统一在**物理像素坐标系**下换算，且仅当拖拽光标进入主岛所在同一显示器边界内时才激活液桥联合 Surface；跨屏移动阶段保持常规自由跟随。 |
| **独立浮岛窗口丢失到已断开的副屏（中）** | 用户把某个独立浮岛拖到外接显示器后拔掉显示器，重启或重新启用时浮岛落在屏幕外无法找回。 | 复用 NanoDock 既有 `monitor_topology` 监听：每次显示器拓扑变化或启动恢复 `detached_plugins` 坐标时，自动校验是否在可见工作区内，越界自动贴边回拉或提供设置页“一键归岛”按钮。 |
| **与 WPN 通知横幅 / 控制中心弹窗重叠（中）** | 右上角通知横幅与顶栏灵动岛同时弹出提醒可能造成重复打扰。 | 建立清晰职责边界：WPN 应用通知默认仍走 `toast_banner`；仅当用户主动开启 `show_system_hud` 时，音量/亮度/媒体切歌/蓝牙电量等高频短提醒路由至灵动岛并抑制重复 HUD，避免双弹窗叠罗汉。 |
| **全屏游戏/视频遮挡与截图避让（中）** | 置顶灵动岛或桌面独立浮岛若在全屏游戏、电影或截屏时依然浮在最上层，会严重破坏沉浸感或被截进画面。 | 全屏检测直接复用 `is_quns_fullscreen_or_presentation` 与全屏显示器集合（全屏自动隐藏）；截屏避让统一注册进 `ScreenshotYieldController`（与第三方截图及内置 NanoShot 原生协同退让）。 |
| **低端核显 / Reduce Transparency / Reduce Motion 体验退化（低）** | 部分老旧集显高刷重绘复杂双层模糊液桥可能吃紧，无障碍模式下也不应出现强烈形变动效。 | 严格响应系统 `Reduce Motion`（液桥降级为 80ms 纯淡入淡出合体）与 `Reduce Transparency`（液桥使用纯色 SDF 描边平滑融合，跳过 `HostBackdrop` 实时模糊），兼顾性能与无障碍合规。 |

# NanoShot（基于 screen-mark）内置截图与标注工具融合执行计划

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：基于 **`Real-Fruit-Snacks/screen-mark`（MIT，纯 Rust）** 的核心抓屏、矢量标注、Windows OCR、桌面置顶贴图与可编辑历史引擎，在 NanoDock 中集成原生内置截图工具（更名为 **NanoShot**）。彻底剥离其独立事件循环、Linux 平台代码与自更新器，使用 NanoDock 统一的 `Rune` + `macos-kit` Liquid Glass 视觉体系与 `MacIcon` 图标体系重构全部交互界面，并将全部配置融为 NanoDock 设置窗口中的独立设置组。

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

`Real-Fruit-Snacks/screen-mark` 与 NanoDock 的理念高度一致：**纯 Rust、零 WebView、零后台常驻服务、零遥测、MIT 协议、面向 Windows 10/11 原生体验**。更重要的是，NanoDock 仓库中已具备 D3D11/WGC 捕获基础设施（`shell-app/src/os_services/live_window_capture/`）、全屏截图避让控制器（`shell-app/src/app/event_loop/screenshot_yield.rs`）以及控制中心截屏快捷入口（`shell-app/src/popovers/callbacks/control_center.rs`），具备极佳的原生融合基础。

接入 NanoDock 须严格遵守 `cargo gc test -p shell-app --test architecture_lints` 全量工程红线：

- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit` 等纯 UI crate 严禁任何 `windows*` 依赖，保留 `#![forbid(unsafe_code)]`。
- **Gate 2（`crate_deps.rs`）**：禁止引入竞争性 UI/窗口框架（彻底剥离 `screen-mark` 的独立 `winit` 事件循环与自绘控件，统一复用 NanoDock 的 `Rune` 窗口宿主）。
- **Gate 15（`crate_deps.rs`）**：全仓所有 `windows*` 依赖必须写 `{ workspace = true }` 对齐 `0.62`；**`shell-win32` 必须保持与 WinRT 解耦**，因此基于 WinRT 的 `Windows.Media.Ocr` **严禁放进 `shell-win32`**，必须隔离在新增的 `crates/shell-capture` 中。
- **Gate 16–18（`ui_invariants.rs`）**：`apply_bento_card_border` 仅限控制中心；`HostBackdrop` 窗口须剥离 `WS_EX_LAYERED`；WinRT 异步 OCR 必须投递到 MTA 线程执行（绝不在 MTA 池混用 STA COM）。
- **Size Budget（`size_budget.rs`）**：单生产文件 ≤ 1,000 行；模块根文件 ≤ 200 行且不含 `fn`/`impl`；禁止编号/无意义命名；禁止新增 `#[allow(clippy::too_many_lines)]`。

### NanoShot 四层 Crate 职责拓扑

| 层级 | 目标 Crate / 模块 | 依赖约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **纯领域视图层** | `crates/shell-ui/src/shot/` | `#![forbid(unsafe_code)]`，零 `windows*` | 全屏选区遮罩与八向锚点、像素放大镜/取色器、悬浮 Liquid Glass 双层标注工具栏、置顶贴图窗体 UI、20 条可编辑历史面板、OCR 结果浮层、四语 i18n、设置页新分组 |
| **设计系统层** | `crates/macos-kit/` | `#![forbid(unsafe_code)]`，零 `windows*` | 复用 `MacToolbarGroup`、`mac_toolbar_glass_button`、`MacPopover`、`MacMenu`、`MacTooltip`、`ShadowElevation`；在 `MacIcon` 补充 15 种标注与截屏专属 SF 风格矢量符号 |
| **截图与标注核心引擎（新增）** | `crates/shell-capture/` | 仅使用 `windows* = { workspace = true }`；引入轻量纯 Rust `tiny-skia` | 移植并升级 `screen-mark` 核心：`grab`（多屏高 DPI 冻结抓帧 + HDR 色调映射）、`annotate`（15 种非破坏性矢量/脱敏标注图元 + `tiny-skia` 光栅化合成 + 撤销/重做栈）、`ocr`（WinRT `Windows.Media.Ocr` 离线识别，运行于 MTA 线程）、`history`（20 条可编辑历史环形存储与持久化）、`export`（Win32 剪贴板 `CF_DIBV5`/PNG 写入、文件保存与命名模板） |
| **宿主与生态集成层** | `crates/shell-app/src/shot_window/` | 复用 `shell-compositor`、`shell-win32`、`ScreenshotYieldController` | 惰性全屏选区多屏覆盖层宿主、多实例 Pin 置顶贴图窗口池、与 `ScreenshotYieldController` 的原生避让协同、控制中心截图按钮升级、全局快捷键与液态玻璃通知横幅联动 |

---

## 二、模块 / 功能裁剪与重构清单

### A. 核心保留与高保真移植（进入 `crates/shell-capture`）

| 模块 | 来源（screen-mark） | 保留内容与工程重构要点 |
| :--- | :--- | :--- |
| **多屏高速冻结抓屏引擎** | Windows capture 模块 | 触发瞬间同步冻结所有显示器当前画面（支持多屏不同 DPI 缩放比与负坐标副屏）；优先使用 DXGI Desktop Duplication / WGC 抓帧（零闪烁、支持硬件加速窗口与 HDR→SDR 色调映射），不支持时优雅回退 GDI `BitBlt` |
| **智能窗口吸附 + 多模式捕获** | 选区引擎 | 支持 4 种捕获模式：① **区域/窗口智能捕获**（悬停自动吸附可见窗口矩形，复用 `shell-win32/src/window_tracker` 窗口枚举，拖拽切换自由选区）；② **全屏/当前屏快速捕获**；③ **重复上次选区**（`Repeat Last Region`）；④ **松手即复制极速模式**（`finish_on_release`） |
| **完整 15 种非破坏性标注工具套件** | `tiny-skia` 标注管线 | 全部标注保留为**可撤销、可二次编辑的矢量/操作节点列表**，最终通过 `tiny-skia` 实时渲染与导出：<br>1. **箭头**（直线箭头、带尾宽渐变）<br>2. **自由画笔**（平滑贝塞尔采样）<br>3. **直线**（按 `Shift` 锁定 0°/45°/90°）<br>4. **矩形**（空心/半透明填充）<br>5. **椭圆**（按 `Shift` 正圆）<br>6. **序号步进标记（Step Markers）**（自动递增圆章 `1, 2, 3…`，支持拖拽微调）<br>7. **文字工具**（内联文本输入、背景气泡可选、字号/颜色调节）<br>8. **荧光高亮（Highlighter）**（半透明 Multiply/柔光笔刷）<br>9. **聚光灯（Spotlight）**（压暗选区其余区域，突出焦点框）<br>10. **马赛克像素化（Pixelate）**（敏感信息块状脱敏）<br>11. **纯色涂抹脱敏（Solid Redact）**（不可逆实心遮盖 PII）<br>12. **局部放大镜（Magnifier）**（在截图上放置圆形放大标注）<br>13. **选区二次微调与裁剪**（方向键 1px 精调边界）<br>14. **取色放大镜**（选区态随光标实时放大像素网格 + 显示 HEX/RGB，`C` 键复制色值）<br>15. **无限撤销 / 重做（`Ctrl+Z` / `Ctrl+Y`）与清空标注** |
| **Windows 原生离线 OCR** | Windows OCR 模块 | 调用系统自带 WinRT `Windows::Media::Ocr::OcrEngine` 对当前选区或置顶贴图本地提字（零额外模型体积、零云端上传）；支持语言包切换、识别结果弹窗/一键复制、识别框可视化预览 |
| **桌面置顶贴图（Pin-on-Top）** | Pin 窗口模块 | 将当前截屏（连同未合并的标注图层）钉在桌面最顶层：支持同时钉多张、拖拽移动、滚轮缩放（`25%–400%`）、`Ctrl+滚轮` 调透明度、双击直接重新进入标注编辑、右键复制/保存/OCR/关闭 |
| **20 条可编辑本地历史** | History 环形缓冲区 | 保留最近最多 20 次截图的原图与矢量标注 JSON 元数据（非破坏性）；随时从历史面板回溯重新标注、再次复制、转置顶贴图或批量删除 |
| **剪贴板与导出管线** | Export / Clipboard | 同步写入标准 `CF_DIBV5` + `PNG` 格式到 Windows 剪贴板（兼容微信、QQ、Word、浏览器、Figma 透明通道）；支持 PNG/JPEG/WebP 导出、自定义文件名模板（如 `NanoShot_{YYYYMMDD}_{HHMMSS}.png`）、`copy_also_saves`（复制时同步落盘）与可选外部 `Send` 动作 |

### B. 与 NanoDock 生态的原生协同增强

| 联动点 | 融合能力 |
| :--- | :--- |
| **`ScreenshotYieldController`（`screenshot_yield.rs`）** | 过去只能靠外部窗口探针被动避让第三方截图软件；接入 NanoShot 后，直接新增显式内部通道——抓帧前按用户偏好决定是否瞬时隐藏 NanoDock 浮层，进入选区后主动通知 `ScreenshotYieldController` 将 Dock/菜单栏/Stage Manager 精准退让至 NanoShot 选区层之下，退出即刻无闪烁恢复 |
| **控制中心截屏按钮（`callbacks/control_center.rs:97`）** | 将现有简单的 `capture_full_screen()`（模拟 `Win+PrtSc`）无缝升级为唤起 NanoShot（左键区域截图，展开二级菜单可选全屏/重复上次选区/打开截图历史） |
| **WPN 风格液态玻璃通知横幅（`toast_banner`）** | 截图保存或极速复制完成后，可选在屏幕右上角弹出 NanoDock 风格悬浮玻璃预览 Toast（带缩略图 + 一键“贴图 / 编辑 / 在 NanoFiles 中定位”） |

### C. 彻底剔除的冗余与冲突模块

| 被剔除模块 | 剔除原因（与 NanoDock 的冲突点） | 替代融合方案 |
| :--- | :--- | :--- |
| **`screen-mark` 独立 `winit` 事件循环、窗口管理与自绘工具栏** | 违反 `crate_deps.rs` Gate 2，与 NanoDock 主事件循环和 `Rune` 渲染器冲突 | 统一由 `shell-app` 多窗口宿主管理，前端 100% 用 `Rune` + `macos-kit` 重绘 |
| **Linux X11 / Wayland Portal 平台实现** | NanoDock 专注 Windows 11，保留跨平台分支只会增加死代码与依赖维护面 | 彻底移除 |
| **Ed25519 / SHA-256 独立二进制自更新器** | NanoShot 作为内置组件随 NanoDock 统一版本发布，独立自更新逻辑完全冲突 | 彻底移除 |
| **独立 `%APPDATA%\screen-mark\config.toml`、`SCREEN_MARK_HOME` 与独立托盘图标** | 造成配置分散、托盘图标重复 | 全部配置迁入 `%APPDATA%\rune-mac-shell\settings.json`，入口统一收归 NanoDock 控制中心、顶栏与快捷键 |

---

## 三、UI 重构与组件复用方案

### 1. 三大核心交互界面蓝图

#### （1）全屏选区与液态玻璃标注覆层
```text
┌──────────────────────────────────────────────────────────────────────────────┐
│  (冻结桌面底图 + 45% 半透明暗化遮罩，支持多屏独立 DPI 精准贴合)                │
│                                                                              │
│            ┌─ 1280 × 720 ──────────┐                                         │
│            ┏━━━━━━━━━━━━━━━━━━━━━━━┓  ┌── 放大镜 ──┐                         │
│            ┃   清晰选区内容         ┃  │  [16x网格] │                         │
│            ┃   (实时矢量标注层)     ┃  │ #2B7FFF   │  ← 光标旁像素级取色镜    │
│            ┗━━━━━━━━━━━━━━━━━━━━━━━┛  └───────────┘                         │
│                                                                              │
│   ╭──────────────────────────────────────────────────────────────────────╮   │
│   │ [□] [○] [↗] [✎] [—] [①] [T] [🖍] [◎] [▦] [■] [🔍] │ [↶ ↷] │ [文] [📌] [💾] [✓] [✕] │ ← 主液态玻璃胶囊条
│   ╰──────────────────────────────────────────────────────────────────────╯   │
│         ╭──────────────────────────────────────────────────────╮             │
│         │  •  ●  ⬤  │ 🔴 🟠 🟡 🟢 🔵 🟣 ⚫ ⚪ │ 描边/填充/强度  │ ← 二级属性胶囊条
│         ╰──────────────────────────────────────────────────────╯             │
└──────────────────────────────────────────────────────────────────────────────┘
```

#### （2）桌面置顶贴图浮窗（Pin-on-Top）
- 无边框、连续圆角、柔和阴影（`ShadowElevation::WindowActive`）；
- 鼠标移入顶部边缘时淡入极简悬浮玻璃微控制条（编辑 / OCR / 透明度 / 关闭），移出自动隐藏保持纯画面无干扰；
- 右键呼出 `MacMenu`（复制图片 / 另存为 / 识别文字 OCR / 重新标注 / 置顶缩放复位 / 销毁贴图）。

#### （3）可编辑历史抽屉（History Panel）
- 复用 `MacUtilityPanel` / 悬浮液态玻璃面板，网格展示最近 20 次截图缩略图、时间、分辨率与“含 N 处可编辑标注”徽章；
- 悬停快捷操作：重新编辑标注 / 置顶贴图 / 复制到剪贴板 / 删除记录。

### 2. 与 `macos-kit` 现有组件复用映射

| 界面区域 | 复用的 `macos-kit` 组件与 Token | 视觉与交互规范 |
| :--- | :--- | :--- |
| **主标注工具栏与二级属性条** | `MacToolbarGroup`、`mac_toolbar_glass_button`、`mac_toolbar_group_button`、`mac_toolbar_separator`、`apply_liquid_glass` | 严格采用 `Liquid Glass` 悬浮胶囊规范（亮色/暗色/Reduce Transparency 三态自适应）；当选区靠近屏幕底部时，工具栏自动智能翻转至选区上方或选区内部左下角，永不超出屏幕视口 |
| **颜色选择器与滑块** | `MacAccent` 调色板 Token（直接复用 macOS 标准化语义色）、`MacSlider`（马赛克/聚光灯/贴图透明度调节） | 与 NanoDock 视觉调性 100% 统一 |
| **OCR 识别结果面板** | `MacPopover` / `MacUtilityPanel` + `rune::TextEdit`（可自由框选复制）+ `MacButton`（一键复制全部 / 关闭） | 识别完成后弹出玻璃浮窗展示提取文本，并在截图上以微弱高亮框标出识别文本行 |
| **右键菜单与提示** | `DualPlaneOverlayHost`、`MacMenu`、`MacTooltip`、`MacAlertSheet` | 悬停任意标注工具图标显示名称与单键快捷键提示（如 `A` 箭头、`R` 矩形、`M` 马赛克、`O` OCR、`P` 贴图） |

### 3. 统一使用 NanoDock 图标体系

所有 UI 图标均写入并读取自 `macos-kit/src/icons.rs` 的纯矢量 `MacIcon`（统一 `16×16` viewBox、统一描边粗细与 `currentColor`）：
- **直接复用已有矢量**：`CHECKMARK`（完成复制）、`XMARK`（取消）、`SEARCH` / 放大镜基础造型、`TRASH`（删除历史）、`SHARE`（保存/导出）、`GEAR`（跳转设置）、`EYE`（预览）。
- **同规范新增约 18 个截图标注矢量**：`RECTANGLE`、`CIRCLE`、`ARROW_UP_RIGHT`、`PENCIL`、`LINE_DIAGONAL`、`NUMBER_CIRCLE`（序号步进）、`TEXTFORMAT`（文字）、`HIGHLIGHTER`（荧光笔）、`SPOTLIGHT_SUN`（聚光灯）、`MOSAIC_GRID`（马赛克）、`REDACT_FILL`（实心涂抹）、`LOUPE_MAGNIFY`（局部放大镜）、`UNDO`、`REDO`、`OCR_TEXT_VIEWFINDER`（文字识别）、`PIN`（置顶贴图）、`FLOPPY_SAVE`（保存）、`HISTORY_CLOCK`（截图历史）。

---

## 四、设置页面融合方式（零独立设置窗口）

彻底移除 `screen-mark` 独立配置文件与托盘设置项，将全部配置融合为 NanoDock 设置窗口中的独立设置组。

### 1. 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 中新增 `#[serde(default)]` 字段 `pub shot: NanoShotPreferences`：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoShotPreferences {
    // 常规与捕获
    pub enabled: bool,                      // 启用内置 NanoShot
    pub finish_on_release: bool,            // 松手即复制（跳过标注工具栏）
    pub copy_also_saves: bool,              // 复制到剪贴板时同步保存文件
    pub save_directory: String,             // 保存目录（空字符串默认系统 Pictures/NanoShot）
    pub file_name_template: String,         // 文件名模板（默认 "NanoShot_{YYYYMMDD}_{HHMMSS}"）
    pub image_format: u32,                  // 0=PNG, 1=JPEG, 2=WebP
    pub jpeg_quality: u32,                  // 60..=100（默认 92）
    pub hide_shell_during_capture: bool,    // 抓屏瞬间隐藏 NanoDock 自身浮层（默认 false，保留完整桌面观感）
    pub show_magnifier_loupe: bool,         // 选区时显示光标像素放大镜与取色器
    pub auto_snap_windows: bool,            // 鼠标悬停自动吸附可见窗口边界
    pub show_completion_toast: bool,        // 完成后显示液态玻璃通知横幅
    // 标注、OCR 与历史
    pub default_stroke_width: u32,          // 默认线宽（2 / 4 / 6 DIP）
    pub default_accent_color: u32,          // 默认标注色索引
    pub mosaic_block_size: u32,             // 马赛克像素块大小（6..=24，默认 12）
    pub ocr_language_tag: String,           // OCR 语言标签（空表示跟随系统首选语言，如 "zh-Hans-CN" / "en-US"）
    pub history_limit: u32,                 // 可编辑历史保留条数（0=关闭，上限 20）
    pub pin_default_opacity: u32,           // 置顶贴图默认不透明度（50..=100）
    pub pin_keep_shadow: bool,              // 置顶贴图保留圆角阴影
    // 入口与扩展
    pub control_center_uses_nanoshot: bool, // 控制中心截屏按钮使用 NanoShot
    pub custom_send_command: String,        // 可选外部 Send 命令模板（默认空）
}
```

### 2. 设置窗口独立分组接入（`crates/shell-ui/src/settings_window.rs`）

遵守 `PAGES` 原有 `0..17` 索引稳定不变红线，按实际合入顺序尾部追加 2 个页面，并在 `NAVIGATION` 新增独立分组 **`NanoShot`**：

- **新增页面（2 页）**：
  - `ShotGeneral`（**常规与捕获**）：启用总开关、松手即复制、复制同时保存、保存目录选择（命令按钮调用原生文件夹选择器）、图片格式与质量滑块、抓屏隐藏 NanoDock 浮层、自动吸附窗口、像素放大镜开关、完成通知横幅、控制中心入口接管。
  - `ShotAnnotation`（**标注、OCR 与历史**）：默认线宽与颜色、马赛克块强度滑块、OCR 识别语言下拉（动态枚举系统已安装 Windows OCR 语言包）、可编辑历史保留上限（`0..20`）、贴图默认透明度与阴影开关、一键清空截图历史命令按钮。
- **全局快捷键融合（`crates/shell-win32/src/dock_store/shortcuts.rs`）**：
  - 在 `ShortcutAction` 中追加 3 个动作并自动接入「全局设置 -> 快捷键」冲突检测与自定义录制：
    - `CaptureRegion`（默认 `Ctrl+Shift+S`）
    - `CaptureFullScreen`（默认 `Ctrl+PrintScreen`）
    - `CaptureRepeatLast`（默认 `Shift+PrintScreen`）
- **四语同步与设置搜索**：接入 `settings_search.rs` 与 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs`；截图工具栏右键/菜单可直达 `rt.open_settings_page(...)`。

---

## 五、分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每阶段完成必跑 `cargo gc clippy -p <crate> --tests -- -D warnings`、`cargo gc test -p <crate>` 与 `cargo gc test -p shell-app --test architecture_lints`。

### Stage 0：依赖审计与 OpenSpec 冻结
- **目标**：审计 `Real-Fruit-Snacks/screen-mark` 的 MIT 源码与 `tiny-skia` 依赖树，核验零非 MIT 传递依赖、零多版本 `windows` 冲突、零 C/C++ 编译依赖。
- **交付物**：
  - 在 `openspec/changes/nanoshot-integration/` 固化 OpenSpec 设计文档（标注图元数据结构、多屏坐标映射规范、单文件行数预算）。
  - 确定剪贴板与图片编码复用方案（优先复用 workspace 已有的 `png` 能力或极简纯 Rust `image` 子特性，禁止臃肿全特性引入）。

### Stage 1：截图、标注与 OCR 核心 Crate 搭建（`crates/shell-capture`）
- **目标**：构建完全无 UI 耦合、可独立单测的纯 Rust 截屏与标注引擎（单生产文件 < 500 行，模块根 < 150 行）。
- **子模块拆分**：
  - `model.rs`：纯数据结构（`CapturedMonitor`、`VirtualCanvas`、`SelectionRect`、`AnnotationItem` 枚举覆盖 15 种工具、`AnnotationStyle`、`HistoryEntry`、`OcrResult`）。
  - `grab/`：多显示器高速抓帧（DXGI Desktop Duplication / WGC 主路径 + GDI `BitBlt` 回退 + HDR→SDR 色调映射），按物理像素精确保留每个显示器的虚拟坐标与 DPI 因子。
  - `annotate/`：基于 `tiny-skia` 的非破坏性标注引擎（15 种工具渲染器、矢量命中测试与拖拽移动、聚光灯暗化遮罩、马赛克与涂抹脱敏、局部放大镜渲染、无限撤销/重做栈）。
  - `ocr.rs`：封装 WinRT `Windows::Media::Ocr::OcrEngine`（枚举已安装语言包、对任意裁剪 RGBA 区域执行异步文字识别并返回带行坐标的文本块），严格设计为在 MTA 线程调用。
  - `history.rs`：20 条可编辑历史管理器（原图 PNG 异步落盘至 `%LOCALAPPDATA%\rune-mac-shell\shot-history\`，内存仅保留小尺寸缩略图与标注 JSON，重启后仍可恢复编辑）。
  - `export.rs`：Win32 剪贴板写入（`CF_DIBV5` + 注册 `PNG` 格式）、文件命名模板解析与异步写盘。
- **验证**：15 种标注合成图像黄金单测、撤销/重做与二次编辑测试、多屏负坐标选区裁剪数学测试、`architecture_lints` 全绿。

### Stage 2：图标补充与 `ScreenshotYieldController` 原生协同（`macos-kit` + `shell-app`）
- **目标**：补全 `MacIcon` 截图标注矢量，并打通 NanoDock 内部截图避让通道。
- **任务**：
  - 在 `macos-kit/src/icons.rs` 新增 ~18 个标准 SF 风格截图标注 `MacIcon`。
  - 扩展 `shell-app/src/app/event_loop/screenshot_yield.rs`：支持内部 `internal_shot_active` 显式信标，当 NanoShot 激活时直接降级 Dock/菜单栏/Stage Manager Z-order（无需外部窗口探针轮询，且绝不会把 NanoShot 自己的全屏覆层误判为第三方工具引发震荡）。
  - 在 `macos-kit-studio` 添加 `NanoShot` 工具栏 Specimen 验证三态（Light / Dark / Reduce Transparency）。

### Stage 3：NanoShot UI 视图重构（`shell-ui/src/shot/`）
- **目标**：在 `#![forbid(unsafe_code)]` 约束下完成全屏选区、双层液态玻璃标注条、贴图窗体与历史面板。
- **子模块拆分**：
  - `state.rs`：捕获会话 FSM（`Idle -> Selecting -> Annotating -> EditingText -> OcrOverlay`）、工具状态、颜色/线宽状态、放大镜采样状态。
  - `overlay.rs`：全屏选区遮罩、智能窗口吸附高亮框、八向尺寸锚点、顶部尺寸微胶囊与光标旁像素取色放大镜。
  - `toolbar.rs`：自动避障定位的双层悬浮 Liquid Glass 胶囊工具栏（主 15 工具条 + 二级属性条）。
  - `pin_view.rs`：桌面置顶贴图无边框视图（悬停微控制条 + 缩放/透明度 HUD 提示）。
  - `history_view.rs` & `ocr_view.rs`：20 条可编辑历史网格面板与 OCR 识别结果高亮浮层。
- **验证**：`shell-ui` 单元测试（状态机流转、工具栏视口边界防溢出坐标计算）+ `--snap` 三态快照目视核验。

### Stage 4：设置页融合与四语国际化（`shell-win32` + `shell-ui` + `shell-app`）
- **目标**：完成 `NanoShotPreferences`、`ShortcutAction` 扩展、设置独立分组与四语词条。
- **任务**：
  - `shell-win32` 落地 `NanoShotPreferences` 与 3 个截屏 `ShortcutAction`。
  - `shell-ui` 追加 `ShotGeneral`、`ShotAnnotation`、`NAVIGATION` 分组 `NanoShot`、`settings_search.rs` 与四语 i18n。
  - `shell-app/src/settings_window/` 接入文件夹选择器、OCR 语言包枚举与配置热同步。
- **验证**：`settings_and_gallery` 集成测试通过。

### Stage 5：多屏宿主、贴图池与 NanoDock 全生态联动（`shell-app`）
- **目标**：打通真实全屏多显示器覆层、多张置顶贴图窗口与全壳入口。
- **任务**：
  - `shell-app/src/shot_window/`：
    - 惰性创建全屏覆盖层（按当前显示器拓扑每屏一个 `Rune` 窗口，精准绑定独立 DPI，零跨屏模糊与拉伸）；截屏结束立即销毁覆盖层与原图 GPU 纹理，静止 `0 fps`；
    - 贴图窗口池管理（支持多张独立 `HWND` 置顶贴图，滚轮缩放/调透明度、双击带原图和标注回流至编辑态）；
    - OCR 异步任务投递至 `os_services/thread_pool.rs` 的 MTA 池（`submit_mta`），识别完回调 UI 线程展示结果。
  - **生态入口打通**：
    - 升级 `shell-app/src/popovers/callbacks/control_center.rs:97` 控制中心截屏按钮，按 `control_center_uses_nanoshot` 呼出 NanoShot；
    - 截屏完成触发 NanoDock `toast_banner` 液态玻璃预览横幅（一键贴图 / 编辑 / 在 NanoFiles 中定位）。

### Stage 6：多屏 DPI 压测、视觉回归与全量门禁
- **压测与验收指标**：
  - 热键按下到冻结画面与选区可操作端到端延迟 < 60 ms（4K 单屏 / 双屏混合 DPI 实测）；
  - 标注画笔/马赛克拖拽实时合成帧率稳定 60/120 fps，零撕裂与掉帧；
  - 空闲未截图且无置顶贴图时，NanoShot 常驻内存增量 ≈ 0 MB，CPU 占用 0%，静止 `0 fps`；
  - 连续执行 50 次全屏截屏 + 贴图创建/销毁，无 DXGI/D3D11/GDI/wgpu 显存与句柄泄漏。
- **全量验证命令**：
  - `cargo gc clippy -p <crate> --tests -- -D warnings`（逐 crate）
  - `cargo gc test -p <crate>`（逐 crate）
  - `cargo gc test -p shell-app --test architecture_lints`
  - `cargo gc check --workspace`
  - `--snap` 审查 NanoShot 选区+双层玻璃工具栏、OCR 浮窗、历史面板与设置页 `NanoShot` 分组的亮色 / 暗色 / Reduce Transparency 三态快照。

---

## 六、技术栈与性能保障措施

1. **零常驻与瞬间冷启**：未截屏时不驻留 DXGI 会话、不创建隐藏全屏显存表面；抓帧后仅在截屏会话期间持有屏显纹理，会话结束（复制/保存/取消）立即释放全屏大纹理，只将最终裁剪后的小图交给贴图或异步落盘历史。
2. **双图层分离渲染（底图静态 + 标注增量局部重绘）**：冻结桌面底图只上传 GPU 一次；用户拖动箭头/画笔/马赛克时，仅在选区大小范围内由 `tiny-skia` 合成标注层并执行局部脏矩形更新，4K 屏下标注依然丝滑满帧。
3. **混合 DPI 与负坐标零偏差**：采用**每显示器独立全屏 `Rune` 窗口**方案（复用 NanoDock 已验证的多屏拓扑与 Per-Monitor DPI v2 管线），彻底规避单张超大虚拟桌面窗口跨越不同缩放比屏幕时的模糊与坐标错位问题；跨屏框选时自动在虚拟物理坐标系中拼接输出。
4. **20 条历史内存严格封顶**：原图与矢量标注 JSON 异步压缩存盘（`%LOCALAPPDATA%\rune-mac-shell\shot-history\`），内存中仅缓存低分辨率缩略图（单张 < 80 KB），20 条历史总内存常驻 < 2 MB。
5. **WinRT OCR 零体积零阻塞**：复用系统原生 `Windows.Media.Ocr`（不捆绑百兆级 OCR 模型），并通过 MTA 线程池异步执行，完全不卡顿选区交互。

---

## 七、潜在冲突与风险点（含规避预案）

| 风险类别 | 具体冲突 / 风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **与 `ScreenshotYieldController` 自触发循环（高）** | NanoDock 的 `screenshot_yield.rs` 会探测第三方全屏截图窗口并降级自身；若 NanoShot 自己的全屏窗口被外部探针误识别，可能引发重复降级/焦点丢失。 | 在 `ScreenshotYieldController` 中将 NanoShot 自身 `HWND` 列入白名单，并改走显式 `internal_shot_active` 状态位：NanoShot 进入选区时显式通知退让，结束时显式恢复，彻底隔绝探针误判。 |
| **HDR 显示器截屏过曝/泛白（高）** | Windows 11 开启 HDR 时，传统 GDI `BitBlt` 抓到的画面严重过曝发白，WGC/DXGI 输出则为 `RGBA16F` scRGB 线性高动态数据。 | `shell-capture/src/grab` 优先检测显示器 HDR 状态，对 `RGBA16F` 捕获缓冲执行轻量 Reinhard/ACES SDR 色调映射与 sRGB 转换后再进入标注与导出，确保 SDR 与 HDR 屏幕色彩均准确还原。 |
| **系统缺失中文/英文 OCR 语言包（中）** | 部分精简版 Windows 或未安装对应语言包的机器上，`OcrEngine::TryCreateFromLanguage` 会返回 `None`。 | OCR 初始化时动态枚举 `OcrEngine::AvailableRecognizerLanguages()`；若用户指定语言不可用，自动回退 `TryCreateFromUserProfileLanguages()`，仍不可用则在 UI 给出友好提示及一键打开 `ms-settings:regionlanguage` 安装语言包的引导。 |
| **全局热键 `Ctrl+Shift+S` / `PrintScreen` 冲突（中）** | 微信/QQ/Snipping Tool/浏览器常占用 `Ctrl+Shift+S` 或 `PrintScreen`；Windows 11 默认也把 `PrintScreen` 绑定到了系统截图工具。 | 接入 NanoDock 既有 `ShortcutSettings` 冲突检测机制（设置页直观标红冲突项并允许一键改键）；不强行劫持系统 `Win+Shift+S` 保留键，确保零安全软件误报。 |
| **WinRT 依赖污染 `shell-win32`（中）** | `crate_deps.rs` Gate 15 明确禁止 `shell-win32` 引入 WinRT 特性。 | WinRT `Windows::Media::Ocr` 及相关 `windows` 特性严格封装在新建的 `crates/shell-capture/Cargo.toml` 内，绝不向上游泄漏至 `shell-win32` 或 `shell-ui`。 |
| **置顶贴图与 Dock/菜单栏 Z-order 抢占（中）** | 贴图窗口需要 `WS_EX_TOPMOST`，若用户将贴图拖至顶栏或 Dock 区域，可能互相遮挡或触发菜单栏异常失焦。 | 复用 `shell-compositor/src/window_style_helpers/topmost_zorder.rs` 的分层 Z-order 策略：贴图保持常规 `TOPMOST`（低于全屏菜单/弹出层但高于普通应用窗口），并在 `NanoShot` 启动新一轮截屏时允许选择是否包含现有贴图。 |
| **剪贴板锁定竞争（低）** | Windows 剪贴板是全局共享资源，杀软或剪贴板历史工具短暂占用时 `OpenClipboard` 会瞬时失败。 | 写入剪贴板封装带指数退避重试（最多 5 次 / 总计 < 80 ms），失败时自动回退落盘临时副本并在 Toast 提示用户，确保截图成果绝不丢失。 |

# Proposal: NanoFiles 内置文件资源管理器集成

## Why

NanoDock 已提供 Dock、顶栏、控制中心、通知中心、Spotlight 与径向菜单，但文件浏览入口仍跳转至系统 `explorer.exe`，视觉材质、图标风格与快捷体验割裂。需要一个完全基于 `Rune` + `macos-kit` Liquid Glass 渲染的原生纯 Rust 内置文件管理器 **NanoFiles**，并在零侵入 `explorer.exe`、零引入第二套 UI 运行时的前提下无缝融入 NanoDock 生态与设置体系。

## What Changes

- 新增纯 Rust 文件核心引擎 `crates/shell-files`（MIT 兼容依赖）：异步 Win32 高速列举、自然排序、增量过滤、目录变更防抖监听、大缓冲异步复制/移动/撤销栈、ZIP/TAR/TAR.GZ/7z 虚拟归档浏览、专用 STA Shell 线程（卷/Known Folders/回收站/右键菜单/属性/终端打开）、暂存架会话与 Quick Look 解码。
- 在 `crates/macos-kit` 补齐文件管理 SF 风格纯矢量图标与 `MacTable`/`MacOutlineView` 虚拟视口切片能力，并在 `macos-kit-studio` 增加三态 Specimen。
- 在 `crates/shell-win32` 扩展 `NanoFilesPreferences`、`ShortcutAction::OpenFiles`、按扩展名去重/有界 LRU 缩略图异步缓存、Spotlight 文件结果类型及跨进程 OLE 拖入修饰键与安全拖出接口。
- 在 `crates/shell-ui/src/files/` 实现 `#![forbid(unsafe_code)]` 声明式 Liquid Glass 界面：交通灯、顶部「暂存架」、侧边栏四分组与过滤框、顶部 7 组悬浮玻璃胶囊工具栏、虚拟化列表（圆角斑马纹 + 树形展开）/ 网格 / 分栏三视图、底部路径与状态栏、Quick Look 浮窗与交互对话框。
- 在现有设置窗口追加 `PAGES` 索引 `18..=20` 与独立分组 `NanoFiles`（位于 `Menu` 后、`Other` 前），四语 i18n 与设置搜索全链路热生效，零独立设置窗口。
- 在 `crates/shell-app/src/files_window/` 实现多窗口惰性宿主与生态路由（Dock 访达图标、文件夹堆叠、径向菜单 `builtin:explorer`、全局快捷键与可选可逆 `Win+E`、Spotlight 文件定位、离线 `--snap` 三态场景）。

## Out of Scope

- 不强杀 `explorer.exe`、不改写 `Winlogon` 注册表、不破坏 `ExplorerGuard`。
- 不引入 GPUI / egui / iced / Tauri 等第二套 UI 运行时，不引入 GPL/AGPL 传递依赖。
- 首批不含磁盘 Treemap 可视化与 C++ `unrar` 默认强依赖。

## Capabilities

### New Capabilities

- `nanofiles-engine`：纯 Rust 异步文件系统列举、归档虚拟目录、文件操作与撤销栈、暂存架、STA Shell 服务与 Quick Look 预览解码。
- `nanofiles-ui`：基于 `macos-kit` 的三视图、暂存架、工具栏、面包屑与 Quick Look 声明式 Liquid Glass 界面。
- `nanofiles-integration`：设置融合、四语国际化、惰性多窗口宿主、OLE 拖放与 NanoDock 全入口路由。

## Impact

影响 `rune-mac-shell/Cargo.toml`、`crates/shell-files`（新增）、`crates/macos-kit`、`crates/macos-kit-studio`、`crates/shell-win32`、`crates/shell-ui`、`crates/shell-app`。所有新增文件严格满足 `architecture_lints`（`crate_deps`、`size_budget`、`ui_invariants`、`win32_safety`、`explorer_guard`）。

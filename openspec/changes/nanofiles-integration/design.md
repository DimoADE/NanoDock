# Design: NanoFiles 四层架构与模块契约

## 1. Crate 拓扑与硬红线

| 层级 | Crate / 路径 | 依赖红线 | 行数与结构预算 |
| :--- | :--- | :--- | :--- |
| 文件核心引擎 | `crates/shell-files/` | `windows* = { workspace = true }`；纯 Rust 归档库（`zip`/`tar`/`flate2`/`sevenz-rust2`）；独立 STA 线程（绝不进 MTA 池） | 单生产文件 ≤ 500 行；模块根 ≤ 150 行且无 `fn`/`impl` |
| 设计系统 | `crates/macos-kit/` | `#![forbid(unsafe_code)]`，零 `windows*` | 现有 API 100% 向后兼容；新增图标走 `MacIcon` `16.0` viewBox |
| 系统层 | `crates/shell-win32/` | 禁 WinRT/CoreAudio 特性；`windows* = { workspace = true }` | `Preferences` 字段全部 `#[serde(default)]` 向后兼容 |
| 纯 UI 视图层 | `crates/shell-ui/src/files/` | `#![forbid(unsafe_code)]`，零 `windows*`；零内联 `srgb_rgba(` 与 `Spring::new(` | 单生产文件 ≤ 500 行；颜色放 `colors`，弹簧放 `motion` |
| 宿主集成层 | `crates/shell-app/src/files_window/` | 复用 `shell-compositor` `HostBackdrop`；`.windowless().release_gpu_when_closed()` | 静止 `0 fps`，关闭即释放 GPU 表面与 watcher |

## 2. 核心契约与线程模型

1. **零主线程 I/O**：目录列举（`FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH`）、自然排序、归档遍历、Quick Look 解码、文件传输、缩略图解码全部离主线程执行，通过递增 `generation: u64` 丢弃过期结果。
2. **STA / MTA 严格隔离**：`shell-files` 内建独立单线程 STA Worker（`CoInitializeEx(COINIT_APARTMENTTHREADED)`），负责 `IFileOperation` 回收站删除、`IContextMenu` 按需查询、属性弹窗、`SHGetKnownFolderPath` 等，绝不触碰 `shell-app/src/os_services/thread_pool.rs` 的 MTA 池。
3. **虚拟视口切片**：`macos-kit` 提供 `VirtualViewportSlice` 计算可视行范围（`±8` 缓冲行）与上下 spacer 高度，10 万条目录仅向 Rune 提交 ~40 个可见行节点。
4. **有界内存缓存**：缩略图缓存并发 ≤ 2、内存 LRU 上限 64MB、按目标槽位尺寸缩放后立即释放原图；所有 NanoFiles 窗口关闭后释放瞬态缓存与目录 watcher。
5. **设置融合**：`PAGES` 索引 `0..17` 严格冻结；尾部追加 `18=FilesGeneral`、`19=FilesBehavior`、`20=FilesIntegration`；`NAVIGATION` 新增第 5 组 `NanoFiles`（排在 `Menu` 后、`Other` 前）。
6. **可逆系统入口**：Dock 访达图标、文件夹堆叠、径向菜单 `builtin:explorer`、快捷键 `ShortcutAction::OpenFiles`（默认 `Alt+E`）按 `Preferences.files` 开关路由；可选 `Win+E` 实验接管默认关闭，且退出及 `ExplorerGuard::emergency_restore_all` 必释放钩子。

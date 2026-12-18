# Tasks: NanoFiles 拓扑分阶段实施清单

## Wave 0: 规范与工作区准备
- [x] 固化 `openspec/changes/nanofiles-integration/` 规范文档
- [x] 在 `rune-mac-shell/Cargo.toml` 注册 `shell-files` 与纯 Rust 归档依赖（`zip`/`tar`/`flate2`/`sevenz-rust2`）并验证无许可证/版本冲突

## Wave 1: 底层引擎、组件库与 Win32 能力（并行）
- [x] `[T1-Engine]` 构建 `crates/shell-files`（模型、高速列举与自然排序、防抖监听、异步传输与撤销栈、ZIP/TAR/7z 虚拟归档、STA WinShell、Quick Look 解码、暂存架、10 万条目单测）
- [x] `[T2-Kit]` 扩展 `crates/macos-kit`（19 个文件管理 SF 矢量图标、`VirtualViewportSlice` 虚拟视口表格与交互扩展）及 `macos-kit-studio` NanoFiles Specimen
- [x] `[T3-Win32]` 扩展 `crates/shell-win32`（`NanoFilesPreferences`、`ShortcutAction::OpenFiles`、`SpotlightItemKind::File/Folder`、按扩展名图标与 64MB LRU 缩略图异步缓存、OLE 拖入修饰键与安全拖出）

## Wave 2: 纯 UI 视图、设置页融合与四语 i18n（并行）
- [x] `[T4-FilesUI]` 构建 `crates/shell-ui/src/files/`（暂存架侧栏、7 组玻璃胶囊工具栏、虚拟化列表/网格/分栏三视图、底栏面包屑、Quick Look、对话框与菜单）
- [x] `[T5-SettingsI18n]` 扩展 `shell-ui/src/i18n/`、`settings_window.rs`（`PAGES 18..=20`、`NAVIGATION::NanoFiles`）与 `shell-app/src/settings_window/` 热生效联动

## Wave 3: 宿主窗口与生态打通
- [x] `[T6-AppHost]` 构建 `crates/shell-app/src/files_window/` 惰性多窗口宿主，接入 `shell-files`、图标/缩略图、OLE 拖放、Dock/径向菜单/快捷键/Spotlight 入口路由与 `--snap` 离线场景

## Wave 4: 验收、性能优化、视觉回归与全量门禁
- [x] `[T7-AuditOpt]` 逐 crate `clippy -D warnings` 与单元测试、`architecture_lints`、`cargo gc check --workspace`、`--snap` 三态视觉验收、性能/内存优化与 BUG 修复

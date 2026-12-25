# Tasks: NanoMonitor Integration DAG

## Stage 0 — 调研与 OpenSpec 冻结
- [x] 0.1 审计工作区依赖、`architecture_lints` 全量门禁、`shell-win32` / `macos-kit` / `shell-ui` / `shell-app` 接口
- [x] 0.2 冻结 `openspec/changes/nanomonitor-integration/` 文档与跨 crate 契约

## Wave 1（并行）— 核心引擎与设计系统原语
- [x] 1.1 `shell-win32`：`controls.rs` 安全终止增强、`lib.rs` NTDLL 薄封装、`NanoMonitorPreferences`、`ShortcutAction::OpenMonitor`
- [x] 1.2 `crates/shell-sysmon`：完整系统采样、进程树、硬件/GPU/磁盘/NVMe/网络/端口、带超时检查器、进程控制、Governor 引擎与单元测试
- [x] 1.3 `macos-kit`：12 个监控 `MacIcon` + `VirtualViewport` 虚拟视口切片接入 `MacTable` / `MacOutlineView`
- [x] 1.4 `shell-ui/src/charts/`：抽离并升级公共 GPU 矢量图表原语，保持 `widget_renderer/charts.rs` 零回归

## Wave 2（并行）— UI 视图、设置页融合、国际化与 Studio Specimen
- [x] 2.1 `shell-ui/src/monitor/`：Liquid Glass 主界面（侧栏、工具栏、虚拟进程表/进程树、60s 曲线抽屉、端口视图、调度视图、六页签检查器、`MacAlert`、右键 `MacMenu`）
- [x] 2.2 `shell-ui` 设置页（`18 = MonitorGeneral`, `19 = MonitorGovernor`）、`settings_search.rs`、四语 i18n 与 `settings_and_gallery` 测试
- [x] 2.3 `macos-kit-studio`：新增 `nanomonitor` Specimen 页面

## Wave 3 — 宿主窗口、统一遥测与生态集成
- [x] 3.1 `shell-app/src/monitor_window/`：惰性窗口宿主、分层按需采样与 Governor 后台调度器、进程图标缓存
- [x] 3.2 `shell-app` 生态入口联动（顶栏 `monitor_icon`/遥测胶囊、控制中心、径向菜单 `builtin:taskmgr`、快捷键 `OpenMonitor`、右键定位文件、设置页读写热生效、`--snap` 场景）

## Stage 6 — 汇总验收、性能与内存优化、BUG 修复与全量门禁
- [x] 6.1 性能压测与内存/句柄泄漏检查与优化
- [x] 6.2 全量 `cargo gc clippy`、`cargo gc test`、`architecture_lints`、`cargo gc check --workspace`
- [x] 6.3 亮色 / 暗色 / Reduce Transparency 三态离线 `--snap` 快照视觉验收与 BUG 修复

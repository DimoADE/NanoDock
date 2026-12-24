# NanoDock 垂直功能箱迁移 Checklist（Wave 4 样板固化 → Wave 5–7 复用）

> 本文档总结自 Wave 4 黄金样板 `feat-archive` 与 `feat-appmgr` 的实战落地经验，供后续 Wave 5（`feat-capture` / `feat-sysmon` / `feat-search`）、Wave 6（`feat-files` / `feat-widgets` / `feat-stage-manager`）与 Wave 7（`feat-island`）直接套用。

---

## 1. Crate 骨架与 Tier 3 DAG 边界
- [ ] 在 `rune-mac-shell/crates/feat-<name>/` 建箱，根 `Cargo.toml` 注册 `feat-<name> = { path = "crates/feat-<name>" }`，箱名保持 `feat-` 前缀自动归入 **Tier 3**（由 `redline_workspace_layer_dag_strictly_acyclic` 自动护栏）。
- [ ] `[lints] workspace = true`；`src/lib.rs` 首行保留 `#![cfg_attr(not(test), warn(clippy::too_many_lines))]`。
- [ ] 严格单向依赖：仅可依赖 **Tier 0**（`nano-core`/`nano-config`/`nano-i18n`）、**Tier 1**（对应领域引擎 `shell-*`、`shell-ui` 共享设计基元、`macos-kit`、`shell-win32`、`shell-compositor`）与 **Tier 2**（`nano-shell-api`）；**严禁依赖任何其他 `feat-*` 兄弟箱或 `shell-app`**。
- [ ] 声明 `dev-tooling = []` feature；所有离线演示样本 `sample*.rs` 与 `--snap` 场景 `scenes.rs` 一律门控在 `#[cfg(any(test, feature = "dev-tooling"))]`。

## 2. UI 视图层迁出（`shell-ui/src/<mod>/` → `feat-<name>/src/ui/`）
- [ ] 完整迁移视图模块并删除 `shell-ui/src/<mod>/` 目录及 `shell-ui/src/lib.rs` 中对应的 `pub mod` / `pub use`。
- [ ] 将 `crate::colors`、`crate::win_controls`、`crate::surface_material`、`crate::tokens` 更新为 `shell_ui::*`；将 `crate::UiLocale` 更新为 `nano_i18n::UiLocale`。
- [ ] 排查并清零演示/向导中的纯简体硬编码字符串，全部通过 `nano-i18n` 或四语表渲染，补齐 4 语无简体泄漏单测。
- [ ] 核对 `mod.rs` <= 200 行且无 `fn`/`impl` 体，所有生产文件 <= 1,000 行，单函数 <= 145 行。

## 3. Host 宿主层解耦（`shell-app/src/<mod>_window/` → `feat-<name>/src/host/`）
- [ ] 在 `feat-<name>/src/host/bridge.rs` 定义正交、零 `ShellRuntime` 依赖的 `pub trait <Name>HostBridge: Send + Sync + 'static`（读/写偏好、外观与 Locale、打开关联工具、后台任务派发等）。
- [ ] 窗口句柄辅助（`extract_win32_hwnd` / `present_window_handle`）直接基于 `shell-win32`/`windows`/`rune` 自包含实现。
- [ ] 将原先挂载在 `ShellRuntime.hooks` 中的 `dyn Any` 服务句柄（如 IPC server / service controller）内聚进 `feat-<name>` 自身的 `Feature` 结构体，由 `ShellFeature::shutdown()` 确定性回收，**并在 `architecture_lints` 同步下调 `LEGACY_DYN_ANY_CEILING`**。
- [ ] 删除原 `shell-app/src/<mod>_window/`，仅在 `shell-app/src/features/<name>_bridge.rs` 保留极薄的 `ShellRuntime` 适配器（提供 `#[cfg(feature = "feat-<name>")]` 与 `#[cfg(not(feature = "feat-<name>"))]` 双态门控或调用点 `#[cfg]` 门控）。

## 4. L2 微内核 Trait 注册与 Cargo Feature 裁剪
- [ ] 在 `feat-<name>/src/feature.rs` 实现 `nano_shell_api::ShellFeature` 与 `SettingsContributor`（按需追加 `SpotlightProvider` / `MenuBarClusterProvider` / `MinimizeArbitrator` / `IslandCardPlugin`）。
- [ ] 编写 `feature_tests.rs` 覆盖 `FeatureRegistry` 注册/去重、`init_all`、命令短路分发、`broadcast_settings`、4 语设置导航、`rune::Runtime` 渲染与逆序 `shutdown_all`。
- [ ] 在 `shell-app/Cargo.toml` 设为可选依赖并纳入 `default`；同步更新 `.github/workflows/{ci,release}.yml` 与 `packaging/windows/build-release.ps1`（Release 显式开启全部生产 feature，CI 同步校验 `--no-default-features` 裁剪编译）。

## 5. 必过验收闸门（缺一不可）
- [ ] `cargo gc clippy --workspace --tests -- -D warnings`（0 error / 0 warning）
- [ ] `cargo gc check -p shell-app --no-default-features`（裁剪编译 0 error / 0 warning）
- [ ] `cargo gc check --workspace`（公开签名零破坏）
- [ ] `cargo gc test -p shell-app --test architecture_lints`（DAG / 棘轮 / `size_budget` 全绿）
- [ ] `cargo gc test -p feat-<name>` 与对应引擎 crate 全量单测通过，且单改 `feat-<name>/src/ui/` 视图文件的增量 `cargo gc test -p feat-<name>` **< 10 秒且不触发 `shell-ui` 重编**
- [ ] `--snap` 导出并人工核验目标窗口 **亮色 / 暗色 / Reduce Transparency** 三态无视觉回退

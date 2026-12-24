# NanoDock 北极星架构演进重构方案（多 Wave 拓扑执行计划）

> **文档状态**：已立项（架构演进单一事实来源 / Single Source of Truth）  
> **基准提交**：`fb449160`（24 个 Rust Crate，777,838 行 Rust 代码，1,896 个 `.rs` 文件，2,500 个单测）  
> **演进策略**：**微内核桌面壳 + 垂直自包含能力箱（Microkernel Shell + Vertical Feature Crates）**，通过 **Wave 0 → Wave 8 共 9 个独立可发布波次** 在 `main` 分支上平滑落地，拒绝长周期大分支停工重写。  
> **硬性工程红线**：
> - 所有 Cargo 命令一律使用 `cargo gc <子命令>`，严禁 `cargo clean`；
> - 严禁结束 `explorer.exe`、`shell-app.exe` 或 `macos-kit-studio.exe`；
> - 任一 Wave 合入前必须满足：改动的每个 crate `cargo gc clippy -p <crate> --tests -- -D warnings` 零告警 + `cargo gc test -p <crate>` 全绿 + `cargo gc test -p shell-app --test architecture_lints` 全绿 + 改动公开签名时加跑 `cargo gc check --workspace`；
> - 任一涉及 UI/材质/布局的 Wave 必须用 `--snap` 验证 **亮色 / 暗色 / Reduce Transparency** 三态无回退。

---

## 一、北极星目标架构总览

### 1.1 现状核心瓶颈（为什么需要演进）

| 症结 | 量化基线 | 演进目标 |
|---|---|---|
| **水平双巨石** | `shell-app`（206k 行 / 476 文件）+ `shell-ui`（183k 行 / 404 文件，其中 **43.2%** 为 9 个业务子系统视图），改 1 处业务 UI 级联重编近 40 万行 | 垂直抽离 9 个独立 `feat-*` 能力箱；微内核 `nano-shell-core` 收敛至 ~8–10 万行，入口 `nanodock-app` < 3,000 行 |
| **上帝对象与类型擦除** | `ShellRuntime` 212 字段 + 40+ `OnceLock<Arc<dyn Fn(...)>>` + 5 处 `dyn Any`；`PopoverState` 88 字段 + `PopoverCallbacks` 66 回调 | 强类型 `AppCommand` 总线 + 6 个正交微内核扩展 Trait + 不可变 `Arc<Snapshot>`（版本号 diff） |
| **配置与基础原语分裂** | `shell-win32` 倒置持有全生态配置 Schema；NanoIsland 配置 4 重镜像；凭据库×3、DPAPI×2、Pinyin×2、原子写盘×8、UTF-16×13 crate、6 套 i18n | 单一纯数据 `nano-config` + `ArcSwap<ShellSettings>`；统一 `nano-platform-win` 基础层；统一 `nano-i18n` 错误码翻译 |
| **底层优化接入断连** | 核显降级、透镜包络、动画 `set_animating`、`stage_manager` TDR/显存收缩均已实现却在 `shell-app` 零调用；后台 16~35 Hz 轮询唤醒 | 无锁原子 `RenderRuntimeSignals` 自动闭环渲染/合成/UI 信号；事件化 + `Condvar` 调度器将空闲唤醒降至 ~1–2 Hz |
| **护栏与发版盲区** | 9 个新 crate 缺失 `too_many_lines` 门禁；`shell-app` 缺 `lib.rs` 导致 12+ 集成测试经 `#[path]` 重复编译 13 遍；`nanodock-bridge.exe` 漏出 CI 与安装包 | Workspace 级默认继承 lints + Tier 0..4 DAG 红线 + 全量 `--workspace` CI 与发版二进制清单校验 |

### 1.2 五层严格单向 DAG 目标架构

```mermaid
flowchart TB
    subgraph L4["Layer 4 · 极薄装配与进程隔离层 (Binaries / DLL)"]
        APP["nanodock-app (<3k行)<br/>CLI / Feature装配 / 主循环 / --elevated-worker"]
        SVC["nanosearch-svc<br/>SYSTEM只读卷服务"]
        BRG["nanodock-bridge<br/>零依赖CLI/AI Hook桥"]
        TAP["tray-tap-dll<br/>可选单线程只读观察器"]
    end

    subgraph L3["Layer 3 · 垂直自包含能力箱 (Vertical Feature Crates, 彼此0直接耦合, 可Feature裁剪)"]
        direction LR
        F1["feat-archive"]
        F2["feat-appmgr"]
        F3["feat-capture"]
        F4["feat-sysmon"]
        F5["feat-search"]
        F6["feat-files"]
        F7["feat-widgets"]
        F8["feat-stage-manager"]
        F9["feat-island<br/>(ai/mail/daily/sense/shelf)"]
    end

    subgraph L2["Layer 2 · 微内核桌面壳 (~8-10万行)"]
        CORE["nano-shell-core<br/>Dock / MenuBar / ControlCenter / NotificationCenter /<br/>Launchpad / Spotlight宿主 / ExplorerGuard<br/>暴露6大扩展Trait + AppCommand总线"]
    end

    subgraph L1["Layer 1 · 渲染、设计系统与OS平台底座"]
        KIT["macos-kit<br/>纯UI+唯一Token (#![forbid(unsafe_code)], 零wgpu)"]
        OPT["macos-optical<br/>LiquidGlass + 3D预览管线 + RenderRuntimeSignals"]
        COMP["shell-compositor<br/>DirectComposition + 输入掩码 + 叠加层宿主"]
        PLAT["shell-win32 / foundation<br/>Win32/COM/WGC/凭据/DPAPI/安全路径/原子写盘/调度器"]
    end

    subgraph L0["Layer 0 · 纯契约内核 (#![forbid(unsafe_code)], 零Win32/零GPU)"]
        NCORE["nano-core (Command/几何/错误/Pinyin/格式)"]
        NCFG["nano-config (全生态单一Schema + ArcSwap快照)"]
        NI18N["nano-i18n (统一四语资源 + 错误码翻译)"]
    end

    L4 --> L3
    L4 --> L2
    L3 --> L2
    L3 --> L1
    L2 --> L1
    L1 --> L0
    L2 --> L0
    L3 --> L0
```

> **Windows 开源分发特化决策**：不新增独立的未签名 `nanodock-elevated.exe`（避免拉高 SmartScreen/Defender 误报），而是复用 `shell-app.exe --elevated-worker` 短生命周期子进程模式实现 `feat-appmgr` 的 UAC 提权隔离。

### 1.3 六大核心微内核扩展契约（L2 标准接口蓝图）

所有垂直能力箱（L3）只实现以下正交 Trait 并向 `nano-shell-core` 注册，彻底消除跨层反向耦合与上帝结构体：

```rust
/// 1. 能力箱生命周期与强类型命令分发（替代 ShellRuntime 的 40+ OnceLock 与 5 处 dyn Any）
pub trait ShellFeature: Send + Sync {
    fn id(&self) -> FeatureId;
    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError>;
    fn handle_command(&self, cmd: &AppCommand, ctx: &FeatureRuntimeCtx) -> CommandHandled;
    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {}
    fn on_display_topology_changed(&self, topology: &DisplayTopology) {}
    fn shutdown(&self);
}

/// 2. 统一设置中心页签注册（消除 settings_window.rs 对全部套件的硬编码依赖）
pub trait SettingsContributor: Send + Sync {
    fn group(&self) -> SettingsGroup;
    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem>;
    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El;
}

/// 3. Spotlight 搜索源扩展（解耦 Spotlight 与 NanoSearch / Apps / 计算器）
pub trait SpotlightProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn query(&self, req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit>;
    fn activate(&self, hit: &SpotlightHit, ctx: &FeatureRuntimeCtx) -> Result<(), FeatureError>;
}

/// 4. Top MenuBar 状态胶囊扩展（解耦 NanoMonitor 遥测胶囊等）
pub trait MenuBarClusterProvider: Send + Sync {
    fn slot_id(&self) -> &'static str;
    fn revision(&self) -> u64;
    fn render_pill(&self, ctx: &MenuBarRenderCtx) -> Option<El>;
}

/// 5. 最小化唯一仲裁契约（统一管理 Dock Genie 与 Stage Manager）
pub trait MinimizeArbitrator: Send + Sync {
    fn claim_minimize(&self, hwnd: isize, source: MinimizeSource) -> MinimizeDecision;
    fn is_window_managed(&self, hwnd: isize) -> bool;
}

/// 6. NanoIsland 数据驱动卡片插件契约（替代 14 变体硬编码枚举与 ActiveFlags）
pub trait IslandCardPlugin: Send + Sync {
    fn descriptor(&self) -> IslandCardDescriptor;
    fn revision(&self) -> u64;
    fn snapshot(&self) -> Arc<dyn IslandCardSnapshot>;
    fn handle_action(&self, action: &IslandPluginAction) -> Result<(), IslandError>;
    fn render_compact(&self, snap: &dyn IslandCardSnapshot, ctx: &IslandRenderCtx) -> El;
    fn render_expanded(&self, snap: &dyn IslandCardSnapshot, ctx: &IslandRenderCtx) -> El;
}
```

### 1.4 九大独立可发布 Wave 全局总览

```mermaid
flowchart LR
    W0["Wave 0<br/>安全止血·性能接通·门禁修复<br/>(2-3天 · 可发布)"] --> W1["Wave 1<br/>编译瘦身三刀·L0纯契约底座<br/>(3-5天 · 可发布)"]
    W1 --> W2["Wave 2<br/>L1平台基础统一·0Hz低功耗<br/>(4-5天 · 可发布)"]
    W2 --> W3["Wave 3<br/>L2微内核Trait·命令总线·分舱<br/>(4-6天 · 可发布)"]
    W3 --> W4["Wave 4<br/>先锋垂直箱: Archive+AppMgr<br/>(3-5天 · 可发布)"]
    W4 --> W5["Wave 5<br/>垂直抽箱: Shot+Monitor+Search<br/>(4-6天 · 可发布)"]
    W5 --> W6["Wave 6<br/>垂直抽箱: Files+Widgets+Stage<br/>(5-7天 · 可发布)"]
    W6 --> W7["Wave 7<br/>Island生态全面插件化<br/>(5-7天 · 可发布)"]
    W7 --> W8["Wave 8<br/>微内核终态·Lite裁剪·文档收官<br/>(3-4天 · 可发布)"]
```

---

## 二、分 Wave 详细设计、拓扑任务拆分与验收标准

> **拓扑约定**：每个 Wave 内的任务按 `T<Wave>.<序号>` 编号，标注 **前置依赖（Depends On）** 与 **并行泳道（Track）**。同一层级无依赖关系的任务可分配给多个并行 Agent 同时执行。

---

### Wave 0：安全止血、断连性能接通与门禁/发版修复

- **波次目标**：在不触动顶层 crate 边界的前提下，立即修复全部 P0 安全漏洞、修复 `fb449160` 刚引入的交互回归与 `architecture_lints` 失败项、接通已编写但未调用的核显/动画优化 API、堵住主线程同步落盘卡顿，并补齐 `nanodock-bridge.exe` 打包与全 Workspace lints/CI 覆盖。
- **独立可发布价值**：立刻交付一个**无 P0 安全洞、核显帧率大幅提升、动画零 GDI DIB 卡顿、AI Bridge 可用、门禁 100% 绿灯**的生产版本。

#### 拓扑依赖图

```mermaid
flowchart TD
    T01["T0.1 修复门禁与编译告警<br/>(dock/crop.rs + readback.rs)"]
    T02["T0.2 nanosearch-svc 安全加固<br/>(卷白名单+17连接恢复+订阅上限)"]
    T03["T0.3 shell-appmgr 提权路径/隔离区/注册表安全加固"]
    T04["T0.4 bridge_server 重叠IO重写+有界读+fail-closed"]
    T05["T0.5 shell-archive ZipBomb实时配额+RAR受控+防符号链接"]
    T06["T0.6 修复分离浮窗退出全屏/Handoff/try_lock回归"]
    T07["T0.7 接通核显光学优化与set_animating+Stage TDR"]
    T08["T0.8 消除主线程同步写盘(DebouncedJsonWriter+Shelf异步)"]
    T09["T0.9 补齐nanodock-bridge打包+CI全量+Workspace lints"]
    T010["T0.10 Wave 0 集成回归与三态快照验收"]

    T01 --> T09
    T02 --> T010
    T03 --> T010
    T04 --> T010
    T05 --> T010
    T06 --> T07
    T07 --> T010
    T08 --> T010
    T09 --> T010
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T0.1** | Track A (门禁) | 无 | `shell-app`: `os_services/live_window_capture/dock/crop.rs`, `readback.rs` | 将 `crop.rs` 205 行内联测试迁出至独立 `tests.rs` 恢复 `size_budget` 绿灯；将 `readback.rs:52-53` 改为 `.clamp(...)` 清零 Clippy 告警；清理 `d3d11.rs:90` 死函数 `create_bgra_d3d11_device`。 |
| **T0.2** | Track B (安全) | 无 | `nanosearch-svc`: `volume_actor.rs`, `pipe_server.rs`; `shell-search`: `usn/volume.rs` | 服务端自建本地固定 NTFS 卷白名单（`FindFirstVolumeW`）+ 严格校验 `\\?\Volume{uuid}` 格式阻断 UNC/设备打开；`PipeServer::run()` 捕获 `ERROR_PIPE_BUSY` 信号量限流而非 `?` 崩溃；单客户端 `SubscribeUsn` 上限 32 并去重。 |
| **T0.3** | Track C (安全) | 无 | `shell-appmgr`: `uninstall/path_guard.rs`, `quarantine.rs`, `reg_backup.rs`, `elevated/protocol.rs`, `elevated/dispatch.rs` | `CleanLeftovers` 强制走 `validate_absolute_clean_path` + `GetFullPathNameW`/`GetFinalPathNameByHandleW` 防 `..`/8.3 短名/重解析点绕过；`restore_quarantine_batch_in` 严检相对普通路径组件与目标非系统路径；`restore_reg_backup_text` 逐键检 `is_protected_registry_path`；`schtasks`/`sc`/`netsh` 改用 `GetSystemDirectoryW` 绝对路径。 |
| **T0.4** | Track D (安全) | 无 | `shell-app`: `island_window/bridge_server.rs` | 放弃 `File::from_raw_handle` 同步封装，改用显式 `OVERLAPPED` + `GetOverlappedResultEx`（带超时）与边读边截断（上限 `BRIDGE_MAX_PAYLOAD_BYTES`）；`current_user_only_sd()` 失败时 fail-closed 退出；`WaitForMultipleObjects` 非 `WAIT_OBJECT_0+1` 强制 `CancelIoEx` + 阻塞排空后再释放栈 `OVERLAPPED`。 |
| **T0.5** | Track E (安全) | 无 | `shell-archive`: `codecs/dispatch.rs`, `tar_codec.rs`, `rar_codec.rs`, `external_probe.rs` | 在 `write_stream_checked` 写入循环内强制实时 `ZipBombPolicy` 字节与膨胀率配额（覆盖 ZIP/7z/TAR/单文件流）；`rar_codec.rs:121` 改用 `extract_with_external_7z_checked` 恢复 MOTW/冲突策略；`parse_7z_slt_output` 真实解析符号链接并在搬运前用 `symlink_metadata` 拒收符号/硬链接；`parse_rar5_file` 全部改为 `checked_add`。 |
| **T0.6** | Track F (性能/稳定) | 无 | `shell-app`: `island_window/detached_pool.rs`, `placement.rs`, `host.rs` | `DetachedIslandPool::set_suppressed(false)` 同步恢复 `hit_regions` 与 `sync_detached_backdrop`；`placement.rs` handoff 超时补全 `set_polled_cursor_inside(None)` 与 `sync_cursor_hit_cache_active()`；`on_hit_rects_changed` 与分离浮窗 `on_frame_drawn` 增加 pending 脏槽由主循环补刷，杜绝 `try_lock` 丢更新。 |
| **T0.7** | Track F (性能/稳定) | T0.6 | `macos-optical`: `optical_compositor.rs`, `shaders/liquid_bridge.wgsl`, `liquid_glass.wgsl`; `shell-app`: `dock_compositor/state.rs`, `surface_apps.rs`, `island_window/placement.rs`, `stage_manager/` | 接通 `has_live_lens_frame`（透镜健康时隐藏同区 `HostBackdropController`）、`set_lens_cache_footprint`（传入 Dock 最大放大包络）与 `low_cost_igpu`；在 `sync_frame_backdrop` 入口接通 `surf.set_animating(snap.animating_bounds)`；为 `liquid_bridge.wgsl` 与 `liquid_glass.wgsl` 非物理路径补全 `OPTICAL_FLAG_LOW_COST_IGPU` 分支并重编 DXBC；核查并接通 `stage_manager` 的 `is_device_lost`/`rebuild_for_device`/`shrink_if_idle` 或清理无用封装。 |
| **T0.8** | Track G (性能) | 无 | `shell-win32`: `dock_store/settings.rs`; `shell-app`: `state/runtime/settings_commit.rs`; `shell-island-shelf`: `service.rs`, `store.rs` | `ShellSettingsStore` 接入 `json.rs:71` 现成的 `DebouncedJsonWriter`（200ms 防抖异步落盘，退出时 `flush()`）；`ShelfService::persist_locked` 改为锁内克隆快照、解锁后后台写盘并移除常规交互时的 `file.sync_all()`，`gc_orphan_clipboard_thumbs` 仅在淘汰时异步触发。 |
| **T0.9** | Track A (护栏/CI) | T0.1 | `rune-mac-shell/Cargo.toml`, 各 crate `Cargo.toml`, `.github/workflows/{ci,release}.yml`, `packaging/windows/{build-release.ps1,NanoDock.iss}`, `architecture_lints/{crate_deps,size_budget}.rs` | 在根 `Cargo.toml` 启用 `[workspace.lints.clippy] too_many_lines = "warn"` 并令全部 24 crate 继承 `[lints] workspace = true`；将 `shell-island-core` 纳入 `pure_crates`；CI/Release 测试补齐全部 6 个 `shell-island-*` 与 `nanodock-bridge`；`build-release.ps1` & `NanoDock.iss` 打包 `nanodock-bridge.exe`；移除无效 `sctk-adwaita` patch；`git rm` 误提交的 `dock-light,dock-dark,dock-reduce-transparency` PNG。 |
| **T0.10** | Gate (验收) | T0.2–T0.9 | 全工作区 | 执行全部 Wave 0 自动化与视觉验收命令。 |

#### Wave 0 验收标准
1. **构建与护栏**：`cargo gc test -p shell-app --test architecture_lints` **46/46 全绿**；`cargo gc clippy --workspace --tests` 业务 crate **0 告警**（含 `dead_code` 清零）。
2. **安全回归测试（新增且必过）**：
   - `nanosearch-svc`：拒绝 `\\attacker\share\x` / `\\.\PhysicalDrive0`；17 并发连接压测不崩溃；超额 `SubscribeUsn` 返回受控错误。
   - `shell-appmgr`：拒绝 `C:\Temp\..\Windows\System32`、8.3 短名、恶意 `manifest.json` 路径穿越及 `HKLM\...\IFEO` 注册表恢复。
   - `bridge_server`：真实重叠管道读写往返通过；超 `BRIDGE_MAX_PAYLOAD_BYTES` 无换行流立即断开且内存有界。
   - `shell-archive`：10 KB `.gz` 零字节炸弹与伪造小头 ZIP 均在流阶段被 `ZipBombPolicy` 拦截；恶意符号链接压缩包被拒绝；畸形 RAR5 `vint` 不 panic。
3. **性能与交互回归**：
   - 分离浮窗经 `set_suppressed(true) -> set_suppressed(false)` 后可点击且毛玻璃完整；
   - Dock 悬停放大动画期间 `can_reuse_lens_pyramid` 命中率 **>= 95%** 且与 `HostBackdropController` 无双重模糊叠加；
   - `--snap` 验证亮色 / 暗色 / Reduce Transparency 三态（Dock、Control Center、NanoIsland）无黑屏或视觉退化。
4. **发版产物**：`build-release.ps1` 产出目录包含 `nanodock-bridge.exe` 且与 `NanoDock.iss` 列表一致。

---

### Wave 1：编译瘦身三刀 + L0 纯契约底座（`nano-core` / `nano-config` / `RenderRuntimeSignals`）

- **波次目标**：落地三项极高性价比编译解耦手术，建立零 Win32、零 GPU、`#![forbid(unsafe_code)]` 的 L0 纯契约层（利用 `pub use` 保持全仓旧引用零破坏），并清除配置 4 重镜像、Token 数值漂移和 47 处真孤立死代码。
- **独立可发布价值**：`shell-app` 集成测试编译提速 **50%–70%**，`shell-win32` 单测回落至**秒级**，恢复全生态配置 SSOT，零用户功能变更风险。

#### 拓扑依赖图

```mermaid
flowchart TD
    T11["T1.1 shell-app 补建薄 src/lib.rs<br/>(终结12+集成测试#[path]重复编译)"]
    T12["T1.2 迁出 shell-win32 2个跨层测试<br/>(移除rune/compositor/ui反向dev-deps)"]
    T13["T1.3 将wgpu 3D预览/optical_lab移出shell-ui<br/>(下沉macos-optical, 剥离wgpu依赖)"]
    T14["T1.4 新建 L0 crate: nano-core<br/>(共享错误/几何/Pinyin/格式/RenderRuntimeSignals)"]
    T15["T1.5 新建 L0 crate: nano-config<br/>(单一配置Schema + pub use原位兼容 + ArcSwap)"]
    T16["T1.6 消除NanoIsland 4重配置镜像 & 僵尸字段enabled_catalog_cards"]
    T17["T1.7 校准macos-kit与shell-ui重复Token + 清理47处真孤立死代码"]
    T18["T1.8 更新architecture_lints(纯crate清单+禁止反向dev-deps)与验收"]

    T11 --> T12
    T14 --> T15
    T14 --> T13
    T15 --> T16
    T12 --> T18
    T13 --> T18
    T16 --> T18
    T17 --> T18
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T1.1** | Track A (编译瘦身) | 无 | `shell-app/src/lib.rs`（新增）, `main.rs`, `tests/*.rs` | 将 `shell-app` 内部模块树暴露到薄 `lib.rs`，`main.rs` 仅留入口调用 `shell_app::run()`；将 12+ 个集成测试中的 `#[path = "../src/..."]` 替换为 `use shell_app::...`。 |
| **T1.2** | Track A (编译瘦身) | T1.1 | `shell-win32/Cargo.toml`, `shell-win32/tests/{interaction_fsm,resource_soak}.rs` → `shell-app/tests/` | 迁移 2 个跨层测试至 `shell-app/tests/`，从 `shell-win32/Cargo.toml` 删除 `rune`、`shell-compositor`、`shell-ui` 三个反向 `dev-dependencies`。 |
| **T1.3** | Track B (纯UI恢复) | T1.4 | `shell-ui/Cargo.toml`, `shell-ui/src/{stage_manager/preview_*,optical_lab}` → `macos-optical`（或 `shell-gpu-preview`） | 移出 `preview_renderer.rs`、`preview_flight.rs` 与 `optical_lab` 的 `wgpu` 管线，从 `shell-ui/Cargo.toml` 彻底移除 `wgpu`、`bytemuck`、`pollster`。 |
| **T1.4** | Track C (L0底座) | 无 | 新增 `crates/nano-core`（`#![forbid(unsafe_code)]`） | 定义零平台依赖契约：无锁 `RenderRuntimeSignals`（`quality_tier`/`dock_lens_live`/`animating_mask`）、统一 `format_bytes` / 相对时间、共享 GB2312 Pinyin 纯函数（供 `shell-win32` 与 `shell-search` 复用）。 |
| **T1.5** | Track C (L0底座) | T1.4 | 新增 `crates/nano-config`（仅 `serde`）, `shell-win32/src/dock_store/`, `shell-app/src/state/runtime/` | 将全部业务 `Preferences` Schema 迁至 `nano-config`；`shell-win32::dock_store` 用 `pub use nano_config::*;` 保持外部 0 破坏；`ShellRuntime` 引入 `ArcSwap<ShellSettings>`（或 `RwLock<Arc<ShellSettings>>`）替换热路径锁读与零散原子偏好副本。 |
| **T1.6** | Track C (SSOT) | T1.5 | `shell-ui/src/popover/gallery_island.rs`, `shell-ui/src/island/state.rs`, `shell-app/src/island_window/config.rs`, `widgets/island_bridge.rs` | `shell-ui` 直接依赖 `nano-config`，删除冗余的 `GalleryIslandSettings` / `NanoIslandConfig` 镜像及双百行 `#[allow(dead_code)]` 拷贝桥接；彻底删除 4 crate / 10 文件中的僵尸字段 `enabled_catalog_cards`（保留 1 条旧 JSON 忽略未知字段测试）。 |
| **T1.7** | Track D (清理) | 无 | `shell-ui/src/tokens.rs`, `macos-kit/src/tokens/sizes.rs`, `shell-app`, `macos-kit-studio`, `Cargo.toml` | `shell-ui/src/tokens.rs` 重导出 `macos-kit` 12 个共享阴影常量，显式区分 `UIKIT_55PT_DOCK_*` 与运行时 `DOCK_*` 消除同名数值漂移（19.0 vs 15.0）；删除 3 个 `_keep_*`/`_guard` 占位 Hack、47 处真孤立死代码；24 个测试辅助函数迁入 `#[cfg(test)]`；移除 5 处冗余直接依赖（`windows-core`/`windows-collections`）与 9 处 workspace-dep 绕过。 |
| **T1.8** | Gate (验收) | T1.2–T1.7 | `architecture_lints/crate_deps.rs`, `size_budget.rs` | 将 `nano-core`、`nano-config` 加入 `pure_crates`；新增门禁：**禁止 `shell-ui` 引入 `wgpu`**、**禁止底层 crate 在 `dev-dependencies` 反向依赖 `shell-ui`/`rune`**、**将 `#[allow(dead_code)]` 纳入棘轮收紧基线**，修正 `size_budget.rs` 识别 `tests_v*.rs`。 |

#### Wave 1 验收标准
1. **依赖图红线**：`shell-ui/Cargo.toml` 不含 `wgpu`/`bytemuck`/`pollster`；`shell-win32/Cargo.toml` 不含 `rune`/`shell-ui`/`shell-compositor`；`nano-core` & `nano-config` 零 `windows*` 且 `#![forbid(unsafe_code)]`。
2. **编译提速量化验证**：记录改造前后 `cargo gc test -p shell-win32 --no-run` 与 `cargo gc test -p shell-app --no-run` 增量耗时对比，目标分别提速 **>= 60%** 与 **>= 45%**。
3. **SSOT 验证**：全仓仅存 1 份 `NanoIslandPreferences` 定义；旧版含 `enabled_catalog_cards` 的 `settings.json` 反序列化测试通过；全仓 0 处 `#[allow(dead_code)]` 占位 Hack。
4. **全量绿灯**：`cargo gc check --workspace`、`cargo gc clippy --workspace --tests -- -D warnings`、`cargo gc test -p shell-app --test architecture_lints` 全通过；`--snap` 三态无视觉差异。

---

### Wave 2：L1 平台基础设施统一、错误治理与 0 Hz 低功耗改造

- **波次目标**：终结 11 类跨 crate 底层重复造轮子（安全、凭据、IO、RAII、HTTP），根治高危静默吞错与 `.unwrap()` 炸弹，修复全部中优先级网络/协议/文件/底层句柄缺陷，并将 4 大后台高频轮询群改造为事件/Condvar 驱动。
- **独立可发布价值**：笔记本空闲 CPU 唤醒下降 **>80%**，安全/网络/文件操作稳健性全面跃升，`shell-widgets` 零 `.unwrap()` panic 面。

#### 拓扑依赖图

```mermaid
flowchart TD
    T21["T2.1 沉淀 shell-win32::foundation<br/>(凭据/DPAPI/原子写盘/UTF-16/RAII/安全路径/TLS)"]
    T22["T2.2 迁移3个Island凭据库 + Archive DPAPI + 8处原子写盘"]
    T23["T2.3 后台4大轮询低功耗化 + 短任务迁入submit_mta"]
    T24["T2.4 错误治理: log_if_err!/lock_or_recover + 清零widgets 254 unwrap"]
    T25["T2.5 中优安全/边界修复(ICS/AI/Updater/IMAP/Files/TrayTap/DComp)"]
    T26["T2.6 渲染热路径细化(金字塔diff/NanoIslandState缓存/锁嵌套消除)"]
    T27["T2.7 Wave 2 全量验收与功耗/稳定性基线测试"]

    T21 --> T22
    T21 --> T25
    T22 --> T27
    T23 --> T27
    T24 --> T27
    T25 --> T27
    T26 --> T27
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T2.1** | Track A (平台底座) | 无 | `shell-win32/src/foundation/`（新增子模块） | 集中实现并单测覆盖：① `WindowsCredentialVault` + `dpapi_protect/unprotect`（带内存清零）；② `atomic_write_bytes/json` + `app_data_dir()`；③ `to_wide_nul` / `decode_utf16_nul`；④ 通用 `OwnedHandle`/`OwnedScHandle`/`ClipboardGuard`/`HdropFinishGuard`；⑤ `validate_safe_windows_path` + `OwnedLibrary::load_system`（`LOAD_LIBRARY_SEARCH_SYSTEM32`）；⑥ 共享 `build_platform_tls_agent()`（含 `Ipv6Addr::to_ipv4_mapped` SSRF 防护与重定向校验）。 |
| **T2.2** | Track A (去重) | T2.1 | `shell-island-{ai,daily,mail}`, `shell-archive`, `shell-search`, `shell-sysmon`, `shell-compositor`, `shell-capture` | 删除 3 份重复凭据库、2 份 DPAPI、8 份原子写盘、重复 `OwnedScHandle`/`HdropFinishGuard`/`WinHttpHandle`/Pinyin 码表，统一调用 `shell-win32::foundation` 与 `nano-core`。 |
| **T2.3** | Track B (低功耗/并发) | 无 | `shell-app`: `island_window/module_hub.rs`, `autohide_poller.rs`, `tray_hover/pointer_move.rs`, `status_poller.rs`; `shell-island-shelf/src/service.rs`; `shell-island-sense/src/service.rs` | `IslandModuleHub` `sleep_interruptible(80ms)` 换 `Condvar::wait_timeout`；`autohide_poller` 光标停在小组件静止 >500ms 自动降档；`ShelfService` 改轻量隐藏窗 `AddClipboardFormatListener`（0 Hz 空闲）；`SenseService` 联动 `WindowTracker` WinEvent 跳过空闲 `EnumWindows`；`tray_hover` 与 `module_hub` 动作迁入 `thread_pool::submit_mta`；`status_poller` 1Hz 时钟格式改原子快照。 |
| **T2.4** | Track C (质量/稳定) | 无 | `shell-widgets`: `dsl.rs`, `sandbox.rs`, `host/actions.rs`; `shell-win32`: `tap_protocol.rs`, `dock_store/`; `shell-appmgr`: `quarantine.rs`; `shell-files`: `transfer.rs`; `shell-archive`: `queue.rs` | 提供 `log_if_err!` 与 `lock_or_recover`；消除持久化/隔离区/回滚路径全部无日志 `let _ = fs::write/rename` 与 `.save()`，并在 `architecture_lints` 加入禁止红线；`shell-widgets` 254 处 `.unwrap()` 改用 `?` 返回 `VmResult`；`tap_protocol.rs` 22 处改 `read_u32_le`；`shell-archive/queue.rs` 消除 3 处 `.expect`。 |
| **T2.5** | Track D (安全/边界) | T2.1 | `shell-island-daily/{caldav,ics}.rs`, `shell-island-ai/adapter.rs`, `shell-app/updater/{client,service,installer}.rs`, `shell-island-mail/{imap_transport,imap_client}.rs`, `shell-appmgr/junction.rs`, `shell-files/transfer.rs`, `tray-tap-dll/watchdog.rs`, `shell-win32/tap_client.rs`, `shell-compositor/backdrop_dcomp/` | 修齐 5 项中优安全/边界：① ICS 重定向跨域剥离 `Authorization` + 禁降级 + `tzid` `checked_mul`；② AI & Updater 逐跳复验 SSRF（含 `to_ipv4_mapped`）+ `release_url` 限 `https://github.com/` + PowerShell `-File` 传参防弯引号注入 + 解压前二次 SHA-256；③ IMAP `target_host` 禁 CRLF + 1 MiB 行上限 + 双栈全地址回退 + IDLE `DONE` 恢复短超时；④ Junction 回滚检受保护路径 + 批量重命名失败逆序回滚 + `copy_dir_recursive` 防环；⑤ `tray-tap-dll` 非安全卸载防句柄 UAC + `tap_client.rs:438` 修复末次悬空 `OVERLAPPED` + `HostBackdropController` `owner_thread_id` 校验与旧 `feathered_brush` `Close`。 |
| **T2.6** | Track B (微优化) | 无 | `macos-optical/pass_prepare.rs`, `pyramid.rs`; `shell-app/island_window/placement.rs`, `surface_apps.rs`, `dock_compositor/state.rs`; `shell-search/executor.rs`; `shell-capture/history_stack.rs`; `Cargo.toml` | 金字塔 `reused == true` 跳过 `prepare` 并加 `last_uploaded` diff；缓存 `NanoIslandState` 目标胶囊矩形；`sync_dock_live_hit_snapshot` 移出 `dock_compositor.lock()`；frecency 先 Top-4096 截断；`UndoRedoStack` 换 `VecDeque`；Release Profile 增加 `shell-search`/`shell-ui` `opt-level = 3`。 |
| **T2.7** | Gate (验收) | T2.2–T2.6 | 全工作区 | 执行全部 Wave 2 单测、门禁与空闲功耗/唤醒观测。 |

#### Wave 2 验收标准
1. **重复度清零**：全仓 Windows 凭据库、DPAPI、原子写盘、GB2312 Pinyin 码表均为 **唯一实现**；`shell-widgets` 生产代码 `.unwrap()` 降至 **0**；关键持久化/回滚目录无日志 `let _ =` 为 **0**。
2. **功耗与并发指标**：桌面静止空闲 60 秒观测（启用 NanoIsland + Widgets），后台轮询唤醒频次降至 **<= 2 Hz**（相比基线下降 >= 80%）；剪贴板监听在空闲态 CPU 占用 0%。
3. **中优边界全单测覆盖**：ICS 跨域重定向、IPv4-mapped IPv6 SSRF、PowerShell 弯引号路径、IMAP CRLF/行上限/双栈回退、循环 Junction 复制、批量重命名中途失败回滚、悬空 `OVERLAPPED` 均有对应自动化单测通过。
4. **全量绿灯**：改动 crate `clippy --tests -- -D warnings`、`test` 与 `architecture_lints` 全通过。

---

### Wave 3：L2 微内核契约层、命令总线、`ShellRuntime` 分舱与统一 `nano-i18n`

- **波次目标**：在不移动业务套件文件的前提下，先把北极星 L2 微内核的骨架搭牢——定义 6 大扩展 Trait、落位强类型 `AppCommand` 总线与 `PopoverAction`、完成 `ShellRuntime` 内部分舱、创建 `nano-i18n` 统一四语架构，并升级 `architecture_lints` 支持 Tier 0..4 分层 DAG 校验。
- **独立可发布价值**：新功能开发即日起彻底采用 Trait 注册 + 命令总线，零新增上帝字段，为 Wave 4–7 批量垂直抽箱铺平轨道。

#### 拓扑依赖图

```mermaid
flowchart TD
    T31["T3.1 新建 L0 crate: nano-i18n<br/>(统一四语引擎 + 结构化错误码翻译)"]
    T32["T3.2 定义 L2 扩展Trait契约与 FeatureRegistry<br/>(6大核心Trait + 生命周期/路由调度)"]
    T33["T3.3 引入强类型 AppCommand 总线 + PopoverAction<br/>(绞杀者模式, 新老并存零破坏)"]
    T34["T3.4 ShellRuntime 212字段内部分舱<br/>(stores/telemetry/windows/hooks) + 拆超长函数"]
    T35["T3.5 PopoverState 互斥弹窗运行态内聚<br/>(消除跨弹窗状态残留与缓存泄漏)"]
    T36["T3.6 升级 architecture_lints 支持 Tier 0..4 DAG红线"]
    T37["T3.7 Wave 3 集成验收与三态快照校验"]

    T31 --> T32
    T32 --> T33
    T33 --> T34
    T33 --> T35
    T32 --> T36
    T34 --> T37
    T35 --> T37
    T36 --> T37
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T3.1** | Track A (i18n) | 无 | 新增 `crates/nano-i18n`（`#![forbid(unsafe_code)]`）; `shell-ui/src/i18n/`; `shell-app/src/{os_services/bluetooth.rs,widgets/gallery.rs,widgets/workshop_host.rs,island_window/ecosystem_bridge.rs}` | 建立统一四语核心 crate（`UiLocale`、共享翻译表、`AppUserError` 结构化错误码 → 四语文案）；先将 `shell-app` 中已定位的 4 处纯简体硬编码用户提示改为返回错误码由 `nano-i18n` 渲染；`shell-ui::i18n` 通过 `pub use` 保持兼容。 |
| **T3.2** | Track B (微内核契约) | T3.1 | `nano-core` 或新 `crates/nano-shell-api`（纯 Trait 契约层，无业务实现） | 正式落地 1.3 节定义的 6 大核心 Trait（`ShellFeature`, `SettingsContributor`, `SpotlightProvider`, `MenuBarClusterProvider`, `MinimizeArbitrator`, `IslandCardPlugin`）与 `FeatureRegistry` 注册调度器。 |
| **T3.3** | Track B (命令总线) | T3.2 | `shell-app/src/app/command_bus.rs`（新增）, `shell-ui/src/popover/model/content.rs` | 引入 `crossbeam_channel`（或 `std::sync::mpsc`）强类型 `AppCommand` 分发总线并在主事件循环排空；`PopoverCallbacks` 追加 `on_action: Option<Arc<dyn Fn(PopoverAction) + Send + Sync>>` 作为统一新入口（旧 66 字段保持兼容，等待 Wave 4–8 逐步清空）。 |
| **T3.4** | Track C (分舱瘦身) | T3.3 | `shell-app/src/state/runtime/`, `settings_window/preferences.rs`, `apps_launcher/start_search.rs` | 将 `ShellRuntime` 212 字段按职责内聚为 4 个子结构体（`stores: PersistenceStores`、`telemetry: OsTelemetryStore`、`windows: WindowRegistry`、`hooks: LegacyLateHooks`）；拆分 3 个最重超长函数：`change_preference`（402L）、`run_start_menu_search`（312L）、`ShellRuntime::new`（244L）。 |
| **T3.5** | Track D (UI状态整理) | T3.3 | `shell-ui/src/popover/model/state.rs` | 将 `PopoverState`（88 字段）中属于特定弹窗的互斥运行态（Wi-Fi 密码编辑、Window Fan 3D 弹簧/缩略图、Widget Gallery 拖拽、Notification Center 缓存）封入随 `PopoverContent` 切换自动重置的 `PopoverActiveRuntime` 枚举，彻底消除跨弹窗状态残留。 |
| **T3.6** | Track E (DAG护栏) | T3.2 | `shell-app/tests/architecture_lints/crate_deps.rs` | 新增 `redline_workspace_layer_dag_strictly_acyclic`：声明 L0→L4 分层矩阵，强制禁止跨层逆向依赖（含 `dev-dependencies`）以及 L3 `feat-*` 兄弟 crate 之间互相直接依赖；禁止在 `ShellRuntime` 的 `LegacyLateHooks` 中新增任何 `OnceLock` 或 `dyn Any`（数量棘轮只减不增）。 |
| **T3.7** | Gate (验收) | T3.4–T3.6 | 全工作区 | 执行编译、Clippy、全单测、架构护栏与弹窗三态 `--snap` 校验。 |

#### Wave 3 验收标准
1. **契约与总线就绪**：`FeatureRegistry` 与 `AppCommand` 主循环排空路径有完整单元测试（含注册、分发、Settings/Spotlight/MenuBar 路由与有序 `shutdown`）。
2. **棘轮门禁生效**：`architecture_lints` 成功阻止“向 `LegacyLateHooks` 新增 `OnceLock`/`dyn Any`”及“L3 垂直箱互依”；全仓 0 处 300+ 行生产函数（豁免的 `tray/core.rs` 除外）。
3. **国际化修复验证**：英文/繁中环境下触发蓝牙配对、小组件工坊报错、文件桥接错误均输出对应语言文案（0 简体泄漏）。
4. **视觉无回退**：弹窗切换（Control Center ↔ Notification Center ↔ Widget Gallery ↔ Window Fan）三态 `--snap` 与交互回归全绿。

---

### Wave 4：先锋垂直箱验证（`feat-archive` + `feat-appmgr`）与提权子进程隔离

- **波次目标**：挑选耦合度最低、边界最清晰的两个 Nano 套件率先完成 **Vertical Feature Crate 黄金样板**（单箱内聚 `backend + ui + host + settings + tests`，可 Cargo feature 开关），验证北极星架构的真实增量编译收益与 Trait 手感；同步用 `shell-app.exe --elevated-worker` 物理隔离 `feat-appmgr` UAC 提权执行。
- **独立可发布价值**：跑通第一批可插拔垂直箱，形成可复用的迁移 SOP，降低后续 Wave 5–7 的全部未知风险。

#### 拓扑依赖图

```mermaid
flowchart TD
    T41["T4.1 抽出 feat-archive 垂直箱<br/>(合并shell-archive + UI 5.4k + Host 5.2k + Settings)"]
    T42["T4.2 抽出 feat-appmgr 垂直箱<br/>(合并shell-appmgr + UI 6.6k + Host 3.0k + Settings)"]
    T43["T4.3 落地 --elevated-worker 子进程隔离<br/>(复用主exe, 零新增未签名二进制)"]
    T44["T4.4 移除 ShellRuntime 中 archive_ipc_server dyn Any<br/>& 补齐 Archive/AppMgr 缺失单测"]
    T45["T4.5 Cargo feature 裁剪验证 + 增量编译对比 + 三态快照"]

    T41 --> T44
    T42 --> T43
    T43 --> T44
    T44 --> T45
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T4.1** | Track A (先锋1) | Wave 3 | 新增 `crates/feat-archive`（或演进 `shell-archive` 为垂直箱，含 `ui`/`host`/`settings` 子模块）; 从 `shell-ui/src/archive/` 与 `shell-app/src/archive_window/` 迁出 | 实现 `ShellFeature` + `SettingsContributor`；向 L2 注册压缩/解压命令（供 NanoFiles 等通过 `AppCommand::Archive(...)` 间接调用，切断直接模块依赖）；在 `shell-app/Cargo.toml` 设为默认开启的 `feature = "feat-archive"`；将 `archive/sample.rs` 迁入 `feature = "dev-tooling"`。 |
| **T4.2** | Track B (先锋2) | Wave 3 | 新增 `crates/feat-appmgr`; 从 `shell-ui/src/app_manager/` 与 `shell-app/src/appmgr_window/` 迁出 | 实现 `ShellFeature` + `SettingsContributor`；清理 `app_manager/state.rs:462-484` 纯简体硬编码演示数据，改为走 `nano-i18n`；统一错误类型并补齐 `storage.rs` / `quarantine.rs` 单测；`shell-app/Cargo.toml` 设为 `feature = "feat-appmgr"`。 |
| **T4.3** | Track B (安全隔离) | T4.2 | `shell-app/src/main.rs`, `feat-appmgr/src/elevated/` | 增加 `shell-app.exe --elevated-worker --pipe <id>` 短生命周期入口（启动即跳过全部 UI/DComp/ExplorerGuard 初始化，仅以最小权限执行经 Wave 0 加固的受控协议并退出），校验父进程 PID/镜像路径与一次性令牌。 |
| **T4.4** | Track C (去债) | T4.1, T4.3 | `shell-app/src/state/runtime/types.rs`, `shell-archive/tests/` | 从 `ShellRuntime` 删除 `archive_ipc_server: dyn Any`（5 处 `dyn Any` 降至 4 处）；为 `tar_codec.rs`、`sevenz_codec.rs`、`dispatch.rs` 补齐表驱动单测，将 `feat-archive` 测试密度提升至 <= 150 生产行/测。 |
| **T4.5** | Gate (样板复盘) | T4.4 | `shell-app`, `macos-kit-studio` | 验证 `--no-default-features` 关闭 `feat-archive`/`feat-appmgr` 可干净编译运行；实测单改 `feat-archive` UI 的增量 `cargo gc check` 耗时；记录《垂直箱迁移 Checklist》固化给 Wave 5–7。 |

#### Wave 4 验收标准
1. **零跨层泄漏**：`shell-ui` 与 `shell-app` 中不再包含 `archive` 与 `app_manager` 视图/宿主源码；`ShellRuntime` `dyn Any` 计数从 **5 → 4**。
2. **Feature 可裁剪**：`cargo gc check -p shell-app --no-default-features`（不含 archive/appmgr）与默认全量构建均 0 错误 0 告警。
3. **增量编译验证**：修改 `feat-archive` UI 视图文件后，`cargo gc test -p feat-archive` 在 **< 10 秒** 内完成且不触发 `shell-ui` 重编。
4. **真机与三态快照**：NanoArchive 与 NanoAppManager 窗口、设置页、右键解压集成、UAC 提权卸载/隔离区恢复在亮/暗/Reduce Transparency 下 `--snap` 与实测全部通过。

---

### Wave 5：核心生产力套件垂直抽箱（`feat-capture` + `feat-sysmon` + `feat-search`）

- **波次目标**：复用 Wave 4 验证通过的垂直箱模板，一次性迁出 NanoShot、NanoMonitor、NanoSearch 三大套件，验证 `MenuBarClusterProvider`（遥测胶囊）与 `SpotlightProvider`（全文搜索源）两项核心扩展点，并补齐 `shell-sysmon` 长期偏低的测试覆盖。
- **独立可发布价值**：`shell-ui` 瘦身 **~2.05 万行**、`shell-app` 瘦身 **~1.58 万行**；`ShellRuntime` 再减 1 处 `dyn Any`（`monitor_service_ctrl`）。

#### 拓扑依赖图

```mermaid
flowchart TD
    T51["T5.1 抽出 feat-capture 垂直箱<br/>(NanoShot 后端+UI 7.7k+Host 10.0k+Pin/OCR)"]
    T52["T5.2 抽出 feat-sysmon 垂直箱<br/>(NanoMonitor + MenuBarClusterProvider 遥测胶囊)"]
    T53["T5.3 抽出 feat-search 垂直箱<br/>(NanoSearch + SpotlightProvider 扩展源)"]
    T54["T5.4 清理 monitor_service_ctrl dyn Any + 补齐 sysmon 单测"]
    T55["T5.5 Wave 5 Feature组合编译与三态快照验收"]

    T51 --> T55
    T52 --> T54
    T53 --> T55
    T54 --> T55
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T5.1** | Track A | Wave 4 | `crates/feat-capture`; 从 `shell-ui/src/shot/` 与 `shell-app/src/shot_window/` 迁出 | 实现 `ShellFeature` + `SettingsContributor`；将 `ScreenshotYieldController`（截屏时让位置顶窗口）抽象为 L2 事件广播 `AppCommand::ScreenshotYield { active, target_hwnd }`，消除 `shot_window` 对 Dock/Island/Widgets 窗口句柄的硬编码直连；拆分 `session_state.rs`(1,188L) 与 `record_host.rs`(1,026L) 为高内聚子模块。 |
| **T5.2** | Track B | Wave 4 | `crates/feat-sysmon`; 从 `shell-ui/src/monitor/` 与 `shell-app/src/monitor_window/` 迁出 | 实现 `ShellFeature` + `SettingsContributor` + `MenuBarClusterProvider`（向 Top MenuBar 提供 CPU/RAM 遥测胶囊）+ `TelemetrySnapshot`（供桌面小组件与 Control Center 订阅）；统一 `monitor/strings.rs` 接入 `nano-i18n`；`monitor/demo.rs` 迁入 `dev-tooling` feature。 |
| **T5.3** | Track C | Wave 4 | `crates/feat-search`; 从 `shell-ui/src/search/` 与 `shell-app/src/search_window/` 迁出 | 实现 `ShellFeature` + `SettingsContributor` + `SpotlightProvider`（向 Spotlight 注入异步文件命中结果）+ `DirectorySearchService` 契约（供 NanoFiles 间接发起目录内即时搜索）；`search/sample.rs` 迁入 `dev-tooling` feature。 |
| **T5.4** | Track B (质量) | T5.2 | `shell-app/src/state/runtime/types.rs`, `feat-sysmon/tests/` | 移除 `ShellRuntime` 中 `monitor_service_ctrl: dyn Any`（`dyn Any` 降至 3 处）；为 `inspect.rs`、`sampler.rs`、`governor.rs`、`network.rs` 补齐核心单测，将 `feat-sysmon` 测试占比从 **9.5% 提升至 >= 18%**。 |
| **T5.5** | Gate (验收) | T5.1–T5.4 | 全工作区 | 验证 3 个新 feature 开关组合编译、Spotlight 联合检索、截屏让位、MenuBar 遥测胶囊与三态 `--snap`。 |

#### Wave 5 验收标准
1. **体量瘦身**：`shell-ui` 移除 `shot/`、`monitor/`、`search/`（净减 >20k 行）；`shell-app` 移除对应 3 个 `*_window/`（净减 >15k 行）；`dyn Any` 计数降至 **3**。
2. **解耦验证**：关闭 `feat-search` 时 Spotlight 仍可正常搜索应用/窗口/计算器且 0 编译错；关闭 `feat-sysmon` 时 MenuBar 自动隐藏遥测胶囊；截屏启动时 Dock/Island/Widgets 经 `AppCommand::ScreenshotYield` 正常让位。
3. **测试达标**：`feat-sysmon` 测试占比 >= 18%；全部改动 crate `clippy --tests -- -D warnings`、`test` 与 `architecture_lints` 全绿。

---

### Wave 6：强联动重量级模块垂直抽箱（`feat-files` + `feat-widgets` + `feat-stage-manager`）

- **波次目标**：攻坚与桌面壳深度联动的三大重量级子系统，验证 `MinimizeArbitrator` 契约，解耦 `FilesAction`（96 变体），加固 `shell-widgets` KV 命名空间隔离，并大幅削减 `shell-app`/`shell-ui` 剩余体量。
- **独立可发布价值**：`shell-ui` 再瘦身 **~2.5 万行**、`shell-app` 再瘦身 **~3.4 万行**（双巨石体量均已腰斩），`ShellRuntime` 再减 1 处 `dyn Any`（`desktop_widgets_ctrl`）。

#### 拓扑依赖图

```mermaid
flowchart TD
    T61["T6.1 抽出 feat-files 垂直箱<br/>(后端+UI 11.8k+Host 8.3k, 拆96变体FilesAction)"]
    T62["T6.2 抽出 feat-widgets 垂直箱<br/>(沙箱运行时+桌面画布+工坊UI+KV来源隔离)"]
    T63["T6.3 抽出 feat-stage-manager 垂直箱<br/>(WGC+3D预览+MinimizeArbitrator契约)"]
    T64["T6.4 清理 desktop_widgets_ctrl dyn Any + 减少测试sleep脆弱性"]
    T65["T6.5 Wave 6 多屏/最小化仲裁/小组件工坊综合验收"]

    T61 --> T65
    T62 --> T64
    T63 --> T65
    T64 --> T65
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T6.1** | Track A | Wave 5 | `crates/feat-files`; 从 `shell-ui/src/files/` 与 `shell-app/src/files_window/` 迁出 | 实现 `ShellFeature` + `SettingsContributor`；将 96 变体 `FilesAction` 拆分为 4 个二级嵌套枚举（`NavAction`/`SelectionAction`/`FileOpAction`/`ShelfAction`）；对 NanoArchive（压缩/预览）与 NanoSearch（目录检索）全部改为通过 L2 `AppCommand` / Trait 调用，彻底禁止直接跨箱依赖；补齐 `ops/transfer.rs` 核心单测。 |
| **T6.2** | Track B | Wave 5 | `crates/feat-widgets`; 从 `shell-ui/src/widget_renderer/`, `popover/gallery_*`（小组件部分）与 `shell-app/src/widgets/` 迁出 | 实现 `ShellFeature` + `SettingsContributor`；在 `host/storage.rs` 将 KV 存储改为**按安装目录哈希派生命名空间 + 可逆编码文件名**，消除第三方小组件冒充内置 ID 或字符折叠碰撞（F-L1）；补齐 `ir_decode.rs`/`sandbox.rs`/`dsl.rs` 单元测试。 |
| **T6.3** | Track C | Wave 5 | `crates/feat-stage-manager`; 从 `shell-ui/src/stage_manager/` 与 `shell-app/src/os_services/stage_manager/` 迁出 | 实现 `ShellFeature` + `SettingsContributor` + `MinimizeArbitrator`；所有最小化入口（标题栏、MenuBar `"win:minimize"`、Dock 点击、Genie Hook）统一询问 L2 注册的 `MinimizeArbitrator`；将 3D 预览管线直接对接 `macos-optical` 与 `RenderRuntimeSignals`（接收 TDR 设备丢失广播）；合并过碎的 `fsm*.rs` 与 `service*.rs` 兄弟文件。 |
| **T6.4** | Track B (稳定性) | T6.2 | `shell-app/src/state/runtime/types.rs`, `feat-widgets/tests/sandbox_and_host_api.rs`, `shell-win32/src/tray/tests/` | 移除 `ShellRuntime` 中 `desktop_widgets_ctrl: dyn Any`（`dyn Any` 降至 2 处）；将高发测试 `thread::sleep`（`sandbox_and_host_api` 12 处、`callback_probe_tests` 15 处、`popup_guard_tests` 10 处）替换为 `Condvar`/`recv_timeout` 确定性等待。 |
| **T6.5** | Gate (验收) | T6.1–T6.4 | 全工作区 | 执行多屏回归（`three_monitor_regression`）、无闪烁规范（`no_animation_flicker_spec`）、小组件稳定性（`desktop_widgets_stability`）与三态 `--snap`。 |

#### Wave 6 验收标准
1. **体量与解耦**：`shell-ui` 与 `shell-app` 均已剥离 `files`/`widgets`/`stage_manager`；`FilesAction` 顶层变体 <= 8 个；`ShellRuntime` `dyn Any` 降至 **2**。
2. **功能与安全验证**：
   - `feat-widgets` 两个不同安装目录声明同名 `manifest().id` 时 KV 存储物理隔离不串扰；
   - `feat-stage-manager` 启停切换时，最小化仲裁 100% 路由正确且无重复 Dock 最小化磁贴；关闭 `feat-stage-manager` feature 时 Dock Genie 独立工作无损。
3. **测试稳定性**：上述 3 个高发测试文件 `thread::sleep` 下降 >= 80%，连续跑 3 遍无 flaky 失败。

---

### Wave 7：NanoIsland 生态全面插件化（`feat-island` 数据驱动注册表）

- **波次目标**：将体量最大、近期演进最快的 NanoIsland（后端 6 crate 34k + UI 16.9k + Host 13.8k）收拢至 `feat-island` 垂直箱，彻底以 `IslandCardPlugin` 数据驱动注册表取代 14 变体闭合硬编码枚举与 `ActiveFlags`，引入 `Arc<IslandHubSnapshot>` + revision 消除双份全量深拷贝，并补齐 Island 生态严重缺失的单测。
- **独立可发布价值**：未来新增第 15/16 个灵动岛卡片只需实现 1 个 `IslandCardPlugin` 并注册，零散弹式跨 6 crate 修改；灵动岛 UI 与服务彻底插件化。

#### 拓扑依赖图

```mermaid
flowchart TD
    T71["T7.1 在 feat-island 建立 IslandCardPlugin 注册表<br/>(收拢 14 岛元数据/开关/动作/快照路由)"]
    T72["T7.2 5大服务插件化适配 + Arc<Snapshot> revision diff<br/>(ai/daily/mail/sense/shelf 零双份深拷贝)"]
    T73["T7.3 迁出 Island UI(16.9k) + Host(13.8k) + Gallery预览<br/>(scenes.rs 复用 gallery_island_demo 消除重复)"]
    T74["T7.4 移除 island_controller dyn Any & IslandRuntimeHooks<br/>(消除进程级 static OnceLock 钩子)"]
    T75["T7.5 补齐 Island 全链路核心单测<br/>(island-core / nanodock-bridge / daily / ai / sense)"]
    T76["T7.6 Wave 7 灵动岛全模式/分离浮窗/AI Bridge 验收"]

    T71 --> T72
    T71 --> T73
    T72 --> T74
    T73 --> T74
    T72 --> T75
    T74 --> T76
    T75 --> T76
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T7.1** | Track A (插件内核) | Wave 6 | `crates/feat-island`（集成 `shell-island-core`） | 用 `IslandPluginRegistry`（`Vec<Arc<dyn IslandCardPlugin>>` + 按 `card_id: &'static str` 索引）取代集中式 `ActiveFlags`、`IslandModuleId` 14 变体硬编码 match 扇出；所有岛屿开关配置改为 `BTreeMap<String, bool>`（自动迁移旧布尔字段）。 |
| **T7.2** | Track B (服务适配) | T7.1 | `shell-island-{ai,daily,mail,sense,shelf}` | 各服务封装为 `IslandCardPlugin` 实现；`IslandModuleHub` 改为比对各插件 `revision: u64` 仅重建变更卡片的 `Arc<dyn IslandCardSnapshot>`，彻底消除每 2 秒全量双重 `.clone()`；顺手修复 `online_lyrics.rs:288` 乘法溢出与 `im_win32.rs:289` 257 次托盘同步 RPC（迁后台异步缓存）。 |
| **T7.3** | Track C (UI/Host迁出) | T7.1 | `shell-ui/src/{island/,popover/gallery_island*.rs}` + `shell-app/src/island_window/` → `crates/feat-island/` | 迁出全部 Island 视图、Gallery 预览与主/分离窗口宿主；将 `island_window/scenes.rs`（939L）与 `gallery_island_demo.rs`（841L）合并复用（立减 ~500 行重复代码）；将 `island/pages/*.rs` 与 `gallery_island*.rs` 中内联 `loc4(...)` 抽离至 `nano-i18n` 子表，为逼近千行的文件大幅瘦身；收敛 7 个扁平 `gallery_island*.rs` 为子模块目录。 |
| **T7.4** | Track A (去债) | T7.2, T7.3 | `shell-app/src/state/runtime/{types,island}.rs` | 移除 `ShellRuntime` 中 `island_controller: dyn Any`、进程级 `static ISLAND_PLUGIN_MOUNTS_SYNC_FN` 与 30+ 方法的 `IslandRuntimeHooks`；接通此前孤立的 `push_island_live_activity`/`ingest_island_im_notification` 或走 `AppCommand::Island(...)`。 |
| **T7.5** | Track D (测试补强) | T7.2 | `shell-island-core`, `nanodock-bridge`, `shell-island-daily`, `shell-island-ai` | 补齐协议与编解码单测：`bridge_ipc.rs`、`sense.rs`/`ai.rs`/`mail.rs` 序列化契约、`nanodock-bridge` CLI 路由与超时退出码、`eas_wbxml.rs`、`caldav_discovery.rs`、`approval/card_builder.rs`（顺手拆分 258 行超长函数）。 |
| **T7.6** | Gate (验收) | T7.4, T7.5 | 全工作区 | 验证 14 个岛屿页面、单行岛上歌词、分离浮窗、Gallery 交互预览、AI Bridge 管道与亮/暗/Reduce Transparency `--snap`。 |

#### Wave 7 验收标准
1. **插件化开闭验证**：编写 1 个纯测试用 `MockIslandPlugin`，仅调用 `registry.register(Arc::new(MockIslandPlugin))` 即可在轮播、Gallery 列表与动作路由中完整工作，**无需修改 `feat-island` 内核任何枚举或 match**。
2. **测试覆盖补齐**：`shell-island-core` 测试占比 **2.9% → >= 20%**，`nanodock-bridge` **7.1% → >= 20%**，`shell-island-daily` & `shell-island-ai` 核心协议模块 100% 有单测覆盖。
3. **性能与去债**：`IslandHubSnapshot` 静态空闲时 0 次深拷贝；`ShellRuntime` `dyn Any` 降至 **1**（仅剩 `radial_menu_controller`）；`island_window/scenes.rs` 重复代码清零。

---

### Wave 8：微内核终态收官、极薄 `nanodock-app` 与多形态可裁剪交付

- **波次目标**：收尾最后残余的旧胶水（`radial_menu_controller`、`LegacyLateHooks` 剩余 `OnceLock`、`PopoverCallbacks` 旧回调），将主入口收束为 `< 3,000` 行的极薄 `nanodock-app`，完善 `dev-tooling` 裁剪门控、`nano-i18n` 收尾、文档/官网同步与 OpenSpec 归档，正式达成北极星终态。
- **独立可发布价值**：达成完整北极星架构，支持 **NanoDock Lite（纯桌面壳）** 与 **NanoDock Full Suite（全量版）** 双形态一键编译与发布。

#### 拓扑依赖图

```mermaid
flowchart TD
    T81["T8.1 清零 ShellRuntime 剩余 OnceLock & radial_menu dyn Any<br/>+ 清空 PopoverCallbacks 旧回调"]
    T82["T8.2 确立 nano-shell-core 微内核 + 极薄 nanodock-app (<3k行)"]
    T83["T8.3 全部 Sample/Scenes 门控到 dev-tooling<br/>+ 统一收尾 nano-i18n"]
    T84["T8.4 补强 vendor/rune 补丁一致性门禁 + 同步 README/website/OpenSpec"]
    T85["T8.5 终态双形态(Lite+Full)编译/性能/三态快照总验收"]

    T81 --> T82
    T82 --> T85
    T83 --> T85
    T84 --> T85
```

#### 任务明细表

| Task ID | 并行泳道 | 前置依赖 | 涉及 crate / 关键文件 | 具体设计改动 |
|---|---|---|---|---|
| **T8.1** | Track A (清债收官) | Wave 7 | `shell-app/src/state/runtime/`, `shell-ui/src/popover/model/content.rs`, `radial_menu/` | 将剩余的 `LegacyLateHooks` `OnceLock`、最后一个 `dyn Any`（`radial_menu_controller`）迁移至 `AppCommand`；彻底移除 `PopoverCallbacks` 中已无调用者的旧扁平闭包字段，统一由 `on_action: Arc<dyn Fn(PopoverAction)>` 承载。 |
| **T8.2** | Track A (终态收敛) | T81 | `crates/nano-shell-core`（由瘦身后的 `shell-app` + `shell-ui` 核心收束） & `crates/nanodock-app`（极薄入口） | 拆分微内核库与 `< 3,000` 行的极薄可执行入口 `nanodock-app`（CLI 解析、按 Cargo feature 装配 `FeatureRegistry`、启动主循环与 `--elevated-worker` 分支）；确保桌面壳核心体量稳定在 ~8–10 万行。 |
| **T8.3** | Track B (裁剪/i18n) | Wave 7 | 各 `feat-*/src/scenes.rs`, `sample.rs`, `demo.rs`, `nano-i18n` | 将约 4,700 行离线 `--snap`/Studio 模拟数据全部门控在 `#[cfg(feature = "dev-tooling")]`（默认 Release 关闭以缩减二进制体积，`--snap`/Studio 构建开启）；将剩余散落本地化子模块统一收口至 `nano-i18n`。 |
| **T8.4** | Track C (工程卫生) | Wave 7 | `architecture_lints/frozen_assets.rs`, `README.md`, `README.zh-CN.md`, `website/`, `openspec/changes/` | 在 `frozen_assets.rs` 增加 `vendor/rune` diff 与 `vendor-rune-perf.patch` 一致性校验并修正 `Cargo.toml:66` 过时注释；更新中英文 README 与 `website/src/lib/site.ts` 为最新架构拓扑并加版本一致性检查；为 `website/` 补充 ESLint 与 `MarkdownView.tsx` HTML 消毒；将 6 个已完成/过时 `openspec/changes/` 目录归档至 `openspec/changes/archive/`。 |
| **T8.5** | Gate (终态总验收) | T8.2–T8.4 | 全工作区 + `packaging/` + `website/` | 执行双形态 Release 验证（`--target-dir target\release-verify`）、全量单元测试、编译耗时基准、真机三态 `--snap` 与安装包端到端校验。 |

#### Wave 8 验收标准（北极星终态达标线）
1. **上帝对象清零**：`ShellRuntime` 中 `dyn Any` 为 **0**、晚绑定 `OnceLock<Arc<dyn Fn(...)>>` 为 **0**；`PopoverCallbacks` 收缩为单一 `on_action` 通道。
2. **双形态可裁剪构建**：
   - `NanoDock Lite`（`cargo gc build --release -p nanodock-app --no-default-features --target-dir target\release-verify`）编译通过且可正常启动运行（仅 Dock + MenuBar + ControlCenter + NotificationCenter + Launchpad + Spotlight）；
   - `NanoDock Full`（默认全量 feature）编译通过，体积相比 Wave 0 基线不升反降（剔除 ~4,700 行 dev-tooling 演示代码）。
3. **编译速度总目标达成**：单改任一垂直箱 `feat-*` 的 UI 视图，增量 `cargo gc check -p feat-*` 与单测相比 Wave 0 基线提速 **>= 3×**。
4. **全量质量门禁**：全部 crate `cargo gc clippy --workspace --tests -- -D warnings` 0 告警、`cargo gc test --workspace` 全绿、`architecture_lints` 全绿、`website` `tsc --noEmit` + ESLint 全绿、全部核心窗口亮/暗/Reduce Transparency `--snap` 验证通过。

---

## 三、跨 Wave 通用执行与治理规范

1. **每 Wave 的标准验证流水线**（缺一不可）：
   ```powershell
   # 在 rune-mac-shell/ 目录下执行
   cargo gc clippy -p <changed-crate> --tests -- -D warnings
   cargo gc test -p <changed-crate>
   cargo gc test -p shell-app --test architecture_lints
   # 若改动公开签名或 Cargo.toml 依赖：
   cargo gc check --workspace --tests
   # Release 验证（避免锁住正在运行的 shell-app.exe）：
   cargo gc build --release -p shell-app --target-dir target\release-verify
   ```
2. **多 Agent 并行协作防冲突铁律**：
   - 同一 Wave 内**不同 Track 泳道**可并行分派给独立 Agent，但禁止两个 Agent 同时修改同一个 `Cargo.toml` 或同一个注册表文件（统一由 Gate Task 收口合并）。
   - 每个 Wave 合并进 `main` 后立即打轻量检查点 commit（遵守 `<type>(<scope>): <subject>` 格式），确保任何时候均可一键回退且随时可发布正式版本。
3. **风险熔断机制**：
   - 若 Wave 4（先锋箱 `feat-archive`/`feat-appmgr`）实测发现 L2 Trait 抽象存在明显摩擦（例如频繁需要跨箱共享渲染上下文或高频 IPC 序列化过重），**必须在进入 Wave 5 前原地迭代 Trait 契约**，绝不带着别扭的抽象批量复制到其余 7 个套件。

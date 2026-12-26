# NanoDock 内存与显存减半优化规划（Phase 1 ~ Phase 3）

> **目标**：在不阉割任何功能、不引入交互卡顿或视觉跳变的前提下，将 NanoDock 常驻内存与显存占用降低 **50%+**（单屏 40% ~ 50%，2K/4K 或双屏 50% ~ 65%），并通过架构级进程隔离彻底根治长运行“越用越肥”的问题。
>
> **工作分支**：`refactor/northstar-wave0`（基于 Wave 0–8 北极星垂直分层架构）  
> **最后更新**：2026-12-26

---

## 一、内存大户根因定位（对应代码基线）

| # | 内存大户 | 估算占用 | 代码根因位置 | 归属阶段 |
| --- | --- | --- | --- | --- |
| 1 | 多套并存的 GPU Device（D3D11 + 独立 `wgpu::Device`） | 60 ~ 150 MB | `shell-app/src/os_services/live_window_capture/d3d11.rs`、`shell-capture/src/grab/dxgi.rs`、`feat-stage-manager/src/preview/runtime.rs`（`OnceLock` 永不释放独立 `wgpu::Device`） | Phase 1 |
| 2 | `DesktopWidgets` 整屏透明大画布（2K/4K 双缓冲 SwapChain） | 40 ~ 120 MB/屏 | `feat-widgets/src/host/{window_wire.rs, monitor_surfaces.rs, backdrop_crop.rs}` | Phase 2 |
| 3 | 常驻温热的隐藏大窗口与固定大画布（`AppsLauncher` + `NanoIsland`） | 25 ~ 60 MB | `shell-app/src/main/{window_specs.rs, post_frame0_bootstrap.rs}`、`feat-island/src/ui/geometry.rs` | Phase 1 / Phase 2 |
| 4 | 图标多副本缓存与过采样像素（Dock / 启动台 / Spotlight 各自持有） | 15 ~ 40 MB | `shell-app/src/state/icons/{lru.rs, store.rs, dock_icons.rs, launcher_icons.rs, spotlight_icons.rs}`、`shell-win32/src/icon_cache.rs` | Phase 1 / Phase 2 |
| 5 | 小组件脚本 VM 与编译缓存常驻 | 10 ~ 25 MB | `shell-widgets/src/worker.rs`（非活跃槽位 `rune_script::Vm` 与 `MAX_COMPILED_CACHE_ENTRIES = 64`） | Phase 1 |
| 6 | 重型低频工具全部耦合在主壳单进程内（长运行水位不回落） | 40 ~ 100 MB | 6 个已解耦的独立窗口工具 `feat-{files, archive, sysmon, appmgr, search, capture}` 同进程加载 COM/WinRT/堆碎片 | Phase 3 |

---

## 二、三阶段优化方案明细

### Phase 1：快速止血（目标降幅 25% ~ 35%，零风险）

| 任务 ID | 任务名称 | 核心改动内容 | 验收标准 | 当前状态 |
| --- | --- | --- | --- | --- |
| **T1.1a** | 全进程统一共享 `ID3D11Device` 与空闲 DXGI Trim | 在 `shell-win32::d3d11_shared` 下沉多线程共享 BGRA `ID3D11Device`（含 LUID 匹配、设备丢失自愈与 `IDXGIDevice3::Trim()`）；`shell-app::live_window_capture::d3d11` 与 `shell-capture::grab::dxgi` 统一复用同一设备，不再重复 `D3D11CreateDevice` | 共享设备复用与 LUID 失效重建单测通过；截图与实时窗口捕获零回归 | `done` |
| **T1.1b** | `feat-stage-manager` 独立 `wgpu::Device` 闲置释放 | 为 `StagePreviewRuntime` 增加最后活跃时间戳与 `release_idle_device(idle_threshold)`（默认 30s）；台前调度禁用或 30s 空闲时释放独立 `wgpu::Device`/`Queue`，下次启用毫秒级按需重建；接入 `shell-app` 空闲周期 | 闲置 30s 后设备释放、活跃期内不误释放、再调用无缝重建单测通过 | `done` |
| **T1.2** | `AppsLauncher` 60s 短热驻留 + 空闲释放 + 图标上限收紧 + `mimalloc` 250ms | `window_specs` 开启 `.release_gpu_when_closed()`；取消启动期 `prewarm_hwnd`；60s 空闲触发 `release_idle_gpu_resources` 与 Spotlight 空闲图标驱逐；图标上限收紧（`512->192`、`64->16`、`96->36`）；`MIMALLOC_PURGE_DELAY_MS` 收紧至 `250ms` | 47 项定向单测 + `architecture_lints`（`win32_safety` 红线）全绿 | `done` |
| **T1.3** | `shell-widgets` 非活跃槽位 VM 休眠 + 16 上限 LRU `CompiledCache` | `SetActiveInstances` 失活时置 `slot.vm = None`（保留 `last_tree` 实现 0ms Frame-0）；新增 `compiled_cache.rs` 实现 16 上限 LRU 并始终保护在挂槽位 | `shell-widgets` 41 项测试全绿 | `done` |
| **T1.4** | 生产发布剥离 `dev-tooling` | 生产 Release 统一采用 `--no-default-features --features full`（或 Phase 3 的 `shell-only`），剥离离线场景与样本页 | `nanodock-app.exe` 从 `95.50 MB` 降至 `84.21 MB`（`-11.29 MB`） | `done` |

### Phase 2：图形表面与像素级瘦身（目标再降 15% ~ 25%，高分屏/多屏效果最显著）

| 任务 ID | 任务名称 | 核心改动内容 | 验收标准 | 当前状态 |
| --- | --- | --- | --- | --- |
| **T2.1a** | `DesktopWidgets` 紧包围盒画布（Union AABB）+ 遮挡休眠 VM + 照片缓存限流 | 空桌面 `2×2 px`；有卡时按可见卡片并集 + `40 DIP` 留白裁剪 SwapChain；拖拽/外部预览时无缝扩至满工作区、松手收缩；遮挡屏自动从活跃 VM 剔除；`photo_cache` 上限 `24 -> 12` | `feat-widgets` 39 项 + `desktop_widgets_stability` 7 项全绿 | `done` |
| **T2.1b** | `DesktopWidgets` 连续遮挡 20 秒 Surface 停靠收缩 + 1 帧恢复 | 当屏幕被全屏/最大化窗口连续遮挡超过 `20_000 ms` 时，保持 HWND 可见（防 `GW_HWNDPREV` 自锁）同时将 SwapChain 收缩至 `2×2 px` 停靠区；遮挡检测依据已保存的工作区/卡片包围盒判断解除，切回桌面 1 帧内恢复紧包围盒 | 20s 计时门限、防自锁、解除遮挡立即恢复、拖拽/编辑打断单测通过 | `done` |
| **T2.2** | 全壳图标统一内容去重 + 按 DPI 分档分辨率 | 新增跨 Dock/Launcher/Spotlight 共享的弱引用内容指纹表 `SharedIconPayloadTable`（`Arc<MipmapIconPayload>`）消除重复 RGBA 副本；新增 `dock_icon_target_px(dpi_scale, icon_dip, mag_max_dip)`，在 `<=150% DPI` 且放大后 `<=128px` 时按 `128×128` 提取（像素体积降为 1/4），高分屏/大图标档自动升格 `256×256` | 去重命中率、DPI 分档阈值与缓存键隔离单测通过，图标清晰度零退化 | `done` |
| **T2.3** | `NanoIsland` 紧凑态闲置 30 秒静默收缩画布 | 展开/收起过渡期间严格保持 `fixed_canvas_size_dip()`（零动画跳变）；持续处于 `Compact` 态 `>= 30s` 且无悬浮/告警/拖拽/侧翼时静默收缩画布至紧凑尺寸（面积降为 1/4 ~ 1/6）；悬浮、告警或展开触发前瞬时扩回 `fixed_canvas_size_dip()` | 既有 `fixed_main_canvas_stays_identical_*` 契约零破坏 + 30s 收缩/瞬时扩回单测全绿 | `done` |

### Phase 3：架构级进程隔离——根治“越用越肥”（长运行再降 20% ~ 35% + 崩溃隔离）

| 任务 ID | 任务名称 | 核心改动内容 | 验收标准 | 当前状态 |
| --- | --- | --- | --- | --- |
| **T3.1a** | `nano-shell-api` 外置工具进程 IPC 协议契约 | 定义 `OutOfProcessToolKind`（`Files`/`Archive`/`Sysmon`/`AppMgr`/`Search`/`Shot`）、CLI 参数序列化/反序列化、以及基于命名管道的单实例激活/唤醒消息协议 | 纯 Rust 协议编解码与命令行解析单测全绿，`#![forbid(unsafe_code)]` 满足 | `done` |
| **T3.1b** | 独立按需单二进制 `crates/nanodock-tools`（Tier 4） | 新建 `crates/nanodock-tools`（注册进 `architecture_lints/crate_deps.rs` Tier 4，含 `mimalloc` 与 PE 图标/DPI manifest），支持 `--tool=files|archive|sysmon|appmgr|search|shot`，复用 6 个已解耦的 `feat-*` crate；同工具二次触发通过命名管道唤醒前置；窗口关闭进程退出，Windows 100% 瞬间回收堆、GPU 与 COM/WinRT DLL | `nanodock-tools` Clippy 0 警告、单测与 `--help`/`--tool` 路由自检通过、`architecture_lints` 全绿 | `done` |
| **T3.1c** | 主壳 `OutOfProcessToolLauncher` + `nanodock-app` `shell-only` 形态 | 在 `shell-app` 增加外置工具拉起/激活适配器（检测到同目录 `nanodock-tools.exe` 且未禁用 `NANODOCK_OUT_OF_PROCESS_TOOLS=0` 时拉起独立进程，否则自动无缝回退进程内打开）；为 `nanodock-app` 增加 `shell-only` feature profile（常驻壳仅含 Dock/MenuBar/CC/NC/Launcher/Island/Widgets/StageManager），保留 `full` 向后兼容 | `shell-only` 与 `full` 双 profile 均 0 错误编过；外置拉起/激活/回退策略单测全绿 | `done` |

---

## 三、任务拓扑拆分与多 Agent 批次元图（DAG）

```mermaid
flowchart LR
    subgraph B1["Batch 1 · Phase 1 收尾（并行无文件冲突）"]
        T11a["T1.1a: shell-win32 共享 ID3D11Device\n+ shell-capture / live_window_capture 接入"]
        T11b["T1.1b: feat-stage-manager\n30s 闲置 wgpu::Device 释放"]
    end

    G1{"Phase 1 门禁\nClippy + Tests + Lints"}

    subgraph B2["Batch 2 · Phase 2 收尾（3 路并行无文件冲突）"]
        T21b["T2.1b: feat-widgets\n20s 连续遮挡 2x2 停靠与 1 帧恢复"]
        T22["T2.2: shell-win32 + shell-app\n全壳图标内容去重 + DPI 分档分辨率"]
        T23["T2.3: feat-island\n紧凑态 30s 闲置画布收缩与预扩回"]
    end

    G2{"Phase 2 门禁\nClippy + Tests + Lints"}

    subgraph B3A["Batch 3A · Phase 3 协议契约"]
        T31a["T3.1a: nano-shell-api\nOutOfProcessToolKind + CLI/IPC 协议"]
    end

    subgraph B3B["Batch 3B · Phase 3 双端并行"]
        T31b["T3.1b: crates/nanodock-tools\n独立按需单二进制 + Tier 4 注册"]
        T31c["T3.1c: shell-app + nanodock-app\n外置工具拉起器 + shell-only profile"]
    end

    G3{"Phase 3 终极门禁\n全仓 Clippy + Tests + Lints + Release 产物"}

    T11a --> G1
    T11b --> G1
    G1 --> T21b
    G1 --> T22
    G1 --> T23
    T21b --> G2
    T22 --> G2
    T23 --> G2
    G2 --> T31a
    T31a --> T31b
    T31a --> T31c
    T31b --> G3
    T31c --> G3
```

### 文件所有权隔离矩阵（严防并行写冲突）

| 批次 | Agent 角色 | 独占写入目录/文件 | 禁止触碰 |
| --- | --- | --- | --- |
| **Batch 1** | `P1-A: D3D11 Shared Device Unifier` | `shell-win32/src/{d3d11_shared.rs, lib.rs}`、`shell-capture/src/grab/dxgi.rs`、`shell-app/src/os_services/live_window_capture/d3d11.rs` | `feat-stage-manager`、`shell-app/src/features/` |
| **Batch 1** | `P1-B: StageManager Idle GPU Releaser` | `feat-stage-manager/src/{preview/runtime.rs, host/}`、`shell-app/src/features/stage_manager_bridge.rs`、`shell-app/src/app/event_loop/status_poller.rs` | `shell-win32`、`shell-capture`、`live_window_capture` |
| **Batch 2** | `P2-A: Widgets Occluded Surface Parker` | `feat-widgets/src/host/` | `shell-app`、`shell-win32`、`feat-island` |
| **Batch 2** | `P2-B: Icon Dedup & DPI-Tiered Extractor` | `shell-win32/src/{icons/, icon_cache.rs}`、`shell-app/src/state/icons/`、`shell-app/src/state/tests/icons.rs` | `feat-widgets`、`feat-island` |
| **Batch 2** | `P2-C: NanoIsland Idle Canvas Shrinker` | `feat-island/src/ui/`、`feat-island/src/host/` | `feat-widgets`、`shell-app`、`shell-win32` |
| **Batch 3A** | `P3-A: Tool Process IPC Contract` | `nano-shell-api/src/{tool_ipc.rs, lib.rs}` | 其他 crate |
| **Batch 3B** | `P3-B1: NanoDock Tools Binary Builder` | `crates/nanodock-tools/**`、`rune-mac-shell/Cargo.toml`、`shell-app/tests/architecture_lints/crate_deps.rs` | `shell-app/src/`、`nanodock-app/` |
| **Batch 3B** | `P3-B2: Shell Out-of-Process Launcher` | `shell-app/src/features/{tool_launcher.rs, mod.rs, *_bridge.rs}`、`nanodock-app/{Cargo.toml, src/main.rs}` | `crates/nanodock-tools/`、`crate_deps.rs` |

---

## 四、统一质量与架构红线（每个 Batch 必过）

1. **Cargo 命令规范**：一律使用 `cargo gc <check|clippy|test|build|run>`，禁止 `cargo clean`；Release 验证一律输出至 `--target-dir target\release-verify`。
2. **零警告与全测试**：每个修改的 crate 必过 `cargo gc clippy -p <crate> --tests -- -D warnings` 与 `cargo gc test -p <crate>`。
3. **架构红线**：每批必过 `cargo gc test -p shell-app --test architecture_lints`（含单文件 `<= 1000` 行、`mod.rs <= 200` 行、`#[allow(dead_code)]` 零新增、`win32_safety` 禁止热关闭路径调用工作集/GPU Trim、`Tier 0..4` 严格无环 DAG、`LegacyLateHooks` 0 `OnceLock`）。
4. **零外部冲突**：保留工作区中其他并行模块（如 `feat-island` 天气岛 / `shell-ui/src/colors/weather_island.rs`）的现有改动，只在其基础上增量集成。

---

## 五、执行进度与实测结果（全部完成）

- **Batch 1（Phase 1 收尾）**：`done`（`shell-win32` 4/4、`shell-capture` 49/49、`live_window_capture` 33/33、`feat-stage-manager` 111+5、`architecture_lints` 56/56，0 警告）
- **Batch 2（Phase 2 收尾）**：`done`（`feat-widgets` 44/44、`desktop_widgets_stability` 7/7、`shell-win32` 96/96、`shell-app` 图标 14/14、`feat-island` 135/135、`architecture_lints` 56/56，0 警告）
- **Batch 3（Phase 3 进程隔离）**：`done`（`nano-shell-api` 14/14、`nanodock-tools` 6/6、`nanodock-app` 3/3 × 3 形态、`tool_launcher` 4/4、全仓 11 个改动/新建 crate Clippy 0 警告、`architecture_lints` 56/56，全套回归测试总计 **673 passed, 0 failed**）

### 生产 Release 产物实测对比（`target\release-verify\release\`）

| 产物形态 | 编译命令 | 二进制体积 | 较默认构建变化 |
| --- | --- | --- | --- |
| 原默认全量（含 `dev-tooling`） | `cargo gc build --release -p nanodock-app` | `95.50 MB` | 基线 |
| 生产全量单进程（剥离 `dev-tooling`） | `cargo gc build --release -p nanodock-app --no-default-features --features full` | `84.21 MB` | `-11.29 MB`（`-11.8%`） |
| **Phase 3 常驻壳（`shell-only`）** | `cargo gc build --release -p nanodock-app --no-default-features --features shell-only` | **`68.55 MB`** | **`-26.95 MB`（`-28.2%`）** |
| **Phase 3 按需工具单二进制** | `cargo gc build --release -p nanodock-tools` | **`49.25 MB`** | 6 工具按需拉起、关窗 100% 释放 |
| 极简核心入口（`shell-app`） | `cargo gc build --release -p shell-app --no-default-features` | `48.11 MB` | 仅 Dock + MenuBar + 核心弹窗 |

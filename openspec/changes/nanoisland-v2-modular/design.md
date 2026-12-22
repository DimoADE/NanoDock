# NanoIsland v2 全模块化灵动岛架构方案与多 Agent 拓扑实施计划

> **定位**：在视觉布局、信息密度与日常体验上全面对标 [`Renly1994/xiaotang-daozai`](https://github.com/Renly1994/xiaotang-daozai)（岛仔），同时 100% 采用 NanoDock 原生纯 Rust 技术栈（`Rune` + `macos-kit` + `macos-optical` + `wgpu` DX12 + DirectComposition `HostBackdrop` + `shell-widgets` 沙盒），保留 NanoIsland 独有的 **GPU SDF 液桥分离/吸附** 交互，并深度打通 NanoFiles / NanoMonitor / NanoShot / NanoArchive 全生态套件。

---

## 一、核心架构原则（严守解耦与 `architecture_lints` 红线）

1. **零跨模块耦合（契约驱动 + 独立 Crate 拆分）**
   - 所有跨层数据结构、命令枚举（`IslandAction`）、弹窗告警（`IslandAlertBanner`）与服务接口（`IslandServiceProvider`）收敛至纯 Rust 契约 crate **`shell-island-core`**（`#![forbid(unsafe_code)]`，零 `windows*` 依赖）。
   - 5 个领域服务拆分为彼此互不依赖的独立 workspace crate，任何服务模块均可独立编译、独立单测、按开关零开销启停。
   - 纯 UI 层（`shell-ui/src/island/`）只消费 `IslandHubSnapshot` 并派发 `IslandAction`，不直接依赖任何业务服务 crate 或 Win32 API。
2. **零重复采集（复用 NanoDock 既有生态底座）**
   - **系统性能 + Top 进程 + 开发端口**：直连 `crates/shell-sysmon/`（NanoMonitor 内核遥测）与 `os_services/throughput.rs`。
   - **文件暂存 / 归档 / OCR / 贴图**：直连 `shell-files`（Drop Shelf）、`shell-archive`（ZIP/7z 打包）、`shell-capture`（WinRT 离线 OCR & Pin-on-Top）。
   - **长尾轻量工具**：以 `shell-widgets` 纯 Rust `.rn` 沙盒脚本交付（世界时钟、节假日倒计时、剪贴板翻译、闪念便签、汇率金价）。
3. **架构门禁硬约束**
   - `shell-ui`、`macos-kit`、`shell-widget-ir`、`shell-widgets`、`shell-island-core` 保持 `#![forbid(unsafe_code)]` 与零 `windows*` 依赖。
   - 所有新增 crate 统一使用 `windows = { workspace = true }`；**严禁向 `shell-win32` 引入 WinRT / CoreAudio / 通知特征**。
   - **Gate 20**：NanoIsland 全部 `srgb_rgba(...)` 颜色字面量集中在 `shell-ui/src/colors/island.rs`，页面文件禁止内联颜色字面量。
   - **Size Budget**：单生产文件 ≤ 1,000 行（建议控制在 350–650 行），模块根（`mod.rs`）≤ 200 行且不含 `fn`/`impl`，禁止 `#[allow(clippy::too_many_lines)]` 与编号命名。
   - **隐私与零功耗**：敏感凭据仅存 Windows Credential Manager / DPAPI，不明文落盘；未开启模块不启动后台线程；静止态维持 `0 fps`。

---

## 二、解耦分层拓扑图

```mermaid
flowchart TD
    CORE["Layer 0: shell-island-core\n纯 Rust 契约 / Snapshot / Action / Provider Trait\n(#![forbid(unsafe_code)], 零 windows*)"]

    subgraph W1["Layer 1: 独立无耦合领域服务 Crates & 沙盒插件 (互不依赖)"]
        S1["shell-island-shelf\n置物架 + 图文剪贴板\n敏感过滤 + Nano套件动作桥"]
        S2["shell-island-mail\n多邮箱 IMAP IDLE\nOTP 识别脱敏 + 安全正文 + ICS"]
        S3["shell-island-daily\n飞书/钉钉/企微/CalDAV/ICS\n农历 + 重复待办 + 健康节律"]
        S4["shell-island-ai\n13 家 AI 额度 + 中转站\nAI Coding Agent 实时状态"]
        S5["shell-island-sense\nIM 微提醒(微信多开等) + 隐私灯\n蓝牙/2.4G电量 + HUD + 在线歌词"]
        S6["shell-widgets (.rn)\n世界时钟 / 节假日倒计时\n快捷翻译 / 便签 / 汇率金价"]
    end

    subgraph ECO["Layer 2: 既有 NanoDock 生态直连 (零重复采集)"]
        E1["shell-sysmon\nCPU/GPU/内存/磁盘/Top进程/端口"]
        E2["shell-files / shell-archive / shell-capture\nDrop Shelf / 打包 / WinRT OCR"]
        E3["LiveActivityBus\n压缩 / 拷贝 / 更新全局进度环"]
    end

    subgraph W2["Layer 3: 纯声明式 UI / 合成层 / 偏好设置"]
        U1["shell-ui/src/island/\n常驻可排序条 + 7 大对标页面\n保持展开图钉 + 避让横幅"]
        U2["shell-compositor/island_surface\n防录屏 WDA_EXCLUDEFROMCAPTURE\nOLED 像素微移 + WM_DROPFILES"]
        U3["shell-win32/island_preferences\n4 皮肤 + 页面/常驻排序 + 模块配置"]
    end

    APP["Layer 4: shell-app/src/island_window/\nModuleHub 总线 + 零开销懒调度 + 设置中心融合"]

    S1 --> CORE
    S2 --> CORE
    S3 --> CORE
    S4 --> CORE
    S5 --> CORE
    U1 --> CORE
    U3 --> CORE
    APP --> CORE
    APP --> S1
    APP --> S2
    APP --> S3
    APP --> S4
    APP --> S5
    APP --> S6
    APP --> E1
    APP --> E2
    APP --> E3
    APP --> U1
    APP --> U2
    APP --> U3
```

---

## 三、UI 对标 `xiaotang-daozai` 设计与技术栈映射规范

| 维度 | 对标岛仔设计规范 | NanoDock 原生 Rune 技术栈实现映射 |
| :--- | :--- | :--- |
| **四款视觉皮肤** | 经典黑、奶油、毛玻璃（浅/深）、悬浮云（随封面变色光晕） | 扩展 `IslandStyleMode`：`LiquidGlass`（浅/深 + `HostBackdrop`）、`ObsidianOled`、`CreamWarm`（暖白奶霜高对比）、`FloatingCloud`（根据封面主色动态插值柔光顶边）；全部支持 `Reduce Transparency` 自动退化，色值集中在 `shell-ui/src/colors/island.rs` |
| **形态与尺寸** | 胶囊 + 贴边刘海；四边停靠（左右竖排）；展开主内容区 `419×140` 紧凑双栏/网格密度 | 展开卡片默认 `436×216 DIP`（含 28 DIP 顶栏 + 148 DIP 内容舞台 + 16 DIP 底部药丸分页条 + 内边距）；支持 `80%–160%` 缩放与小屏自动钳制 |
| **可排序常驻栏** | 时间/农历、天气徽标、AI 额度小环、音乐/单行歌词、番茄、性能指标、蓝牙电量、IM 红点 | 新增 `resident_bar.rs`，按 `resident_order` 动态排布常驻槽位；新增 **隐私绿/橙点**、**长任务环形进度微章** 与 **OLED 1–3px 静止微移** |
| **展开态顶栏与钉住** | 左标题+子 Tab、右功能按钮+「保持展开」、左右翻页箭头、滚轮切页、底部圆点 | 展开顶栏右侧提供 **图钉（Pin Keep-Expanded）** + **液桥分离（Detach）** + **创意工坊** + **设置** + **收起** |
| **7 大原生页面布局** | ① **置物/剪贴板**：顶部分栏切换，置物横向槽位支持拖入/拖出/打开/定位/打包/OCR，剪贴板 4 行列表+固定图钉+一键复制；<br>② **邮箱/验证码**：顶部高亮大卡（来源+粗体大号验证码+点击复制+自动隐藏倒计时），下方邮件列表+全部/未读/回收站切换+正文阅读区；<br>③ **日程/待办/健康**：左紧凑月历（含农历标点）+ 右当日时间线大卡；待办 Tab 支持重复周期标签勾选；健康 Tab 展示饮水环（+/-撤销）+ 久坐/护眼倒计时；<br>④ **AI 中心**：额度 Tab 多账号彩色进度条+重置倒计时；Agent Tab 展示本机编程助手脉冲状态+一键切窗；<br>⑤ **系统性能**：总览 4 格卡（CPU/GPU/内存/磁盘+实时网速）+ 进程/端口急救 Tab（Top 3 进程 + 监听端口一键释放）+ 代理出口状态；<br>⑥ **外设/IM/隐私**：双设备蓝牙/2.4G 电量卡 + IM 未读快捷切窗条 + 摄像头/麦克风/录屏占用进程详情；<br>⑦ **媒体与歌词**：左侧专辑封面+右侧歌曲信息/多行滚动歌词+进度条+音量竖条 | 全量以纯声明式 `Rune` (`col`/`row`/`el`/`text`/`icon`) + `macos-kit` 矢量图标 + `SPRING_ISLAND_EXPAND` 物理弹簧实现，无任何 WebView / egui 依赖 |
| **临时横幅与 HUD** | 避让时弹出验证码横幅、会议提前提醒、CapsLock/输入法/电源/网络瞬时提示 | 统一由 `overlays.rs` 渲染，受 `IslandAlertBanner` 优先级队列调度（验证码 > 会议/隐私告警 > 长任务完成 > 输入/音量 HUD） |

---

## 四、多 Agent 拓扑化任务拆分（DAG 编排矩阵）

```mermaid
flowchart LR
    W0["Wave 0 (主控)\n方案文档 + shell-island-core 契约\nworkspace 骨架注册"]

    subgraph W1["Wave 1 (6 Agent 严格并行 · 零文件重叠)"]
        A1["Agent-Shelf\nshell-island-shelf"]
        A2["Agent-Mail\nshell-island-mail"]
        A3["Agent-Daily\nshell-island-daily"]
        A4["Agent-AI\nshell-island-ai"]
        A5["Agent-Sense\nshell-island-sense"]
        A6["Agent-Plugins\nshell-widgets .rn"]
    end

    G1["Gate 1 (主控)\nWave 1 逐 crate clippy & test"]

    subgraph W2["Wave 2 (4 Agent 严格并行 · 零文件重叠)"]
        B1["Agent-UI-Shell\ncolors/island + resident_bar\n+ overlays + icons"]
        B2["Agent-UI-Pages1\nshelf_clip + mail_otp\n+ daily_health"]
        B3["Agent-UI-Pages2\nai_hub + sys_perf\n+ devices_im + media"]
        B4["Agent-Infra\ncompositor + preferences"]
    end

    G2["Gate 2 (主控)\nWave 2 逐 crate clippy & test"]

    subgraph W3["Wave 3 (2 Agent 并行)"]
        C1["Agent-Host-App\nshell-app ModuleHub\n生态联动 + LiveActivity"]
        C2["Agent-Settings-i18n\n设置分组 + 四语 i18n\n+ Studio Specimen"]
    end

    W4["Wave 4 (主控)\n全量 clippy/test + architecture_lints\n+ workspace check + --snap 三态验收"]

    W0 --> A1 & A2 & A3 & A4 & A5 & A6
    A1 & A2 & A3 & A4 & A5 & A6 --> G1
    G1 --> B1 & B2 & B3 & B4
    B1 & B2 & B3 & B4 --> G2
    G2 --> C1 & C2
    C1 & C2 --> W4
```

### 各 Agent 文件所有权边界（零冲突保证）

| Wave | Agent 角色 | 独占写入路径 | 验收标准 |
| :--- | :--- | :--- | :--- |
| **Wave 0** | 主控架构师 | `docs/nanoisland-v2-modular-plan.md`, `rune-mac-shell/Cargo.toml`, `crates/shell-island-core/**`, 5 个服务 crate 空骨架 | `cargo gc check -p shell-island-core` 全绿 |
| **Wave 1** | `Agent-Shelf` | `crates/shell-island-shelf/src/**` | 文件暂存 CRUD、剪贴板历史 30 条+置顶+敏感过滤、图片缩略图、单测全绿 |
| **Wave 1** | `Agent-Mail` | `crates/shell-island-mail/src/**` | 多邮箱预设、IMAP/TLS/IDLE 协议引擎、OTP 提取+自动脱敏、HTML 安全转纯文、ICS 提取、本地/远程回收站、凭据存储、单测全绿 |
| **Wave 1** | `Agent-Daily` | `crates/shell-island-daily/src/**` | 飞书/钉钉/企微/CalDAV/EAS/ICS 解析去重、农历节气、重复待办重置、饮水/久坐/护眼健康节律、会议提醒与勿扰信号、单测全绿 |
| **Wave 1** | `Agent-AI` | `crates/shell-island-ai/src/**` | 13 家 AI Provider 适配器注册表 + 中转站通用查询/规则提取 + `AiAgentWatcher` 进程状态检测、单测全绿 |
| **Wave 1** | `Agent-Sense` | `crates/shell-island-sense/src/**` | 微信多开/QQ/飞书/钉钉/企微未读闪烁监听、摄像头/麦克风/录屏隐私指示、蓝牙/2.4G 电量、CapsLock/IME/电源/网络感知、在线歌词客户端、单测全绿 |
| **Wave 1** | `Agent-Plugins` | `crates/shell-widgets/src/builtins/{world_clock,holidays_countdown,quick_translate,notes_quick,stocks_crypto}.rn` 及 `builtins/mod.rs` | 5 款 `.rn` 脚本通过沙盒编译、ops/mem 预算与 Island 紧凑/展开双态单测 |
| **Wave 2** | `Agent-UI-Shell` | `crates/shell-ui/src/colors/island.rs`, `crates/macos-kit/src/icons/island_icons.rs`, `crates/shell-ui/src/island/{resident_bar,overlays,page_registry}.rs` | 4 套皮肤全态色板、可排序常驻栏、OLED 偏移、避让横幅与 HUD、零内联 `srgb_rgba` |
| **Wave 2** | `Agent-UI-Pages1` | `crates/shell-ui/src/island/pages/{mod,shelf_clip,mail_otp,daily_health}.rs` | 对标岛仔高密度卡片布局，纯声明式、零 `unsafe`、单文件 < 650 行 |
| **Wave 2** | `Agent-UI-Pages2` | `crates/shell-ui/src/island/pages/{ai_hub,sys_perf,devices_im,media_lyrics}.rs` | 对标岛仔高密度卡片布局 + 进程/端口/代理/AI Agent 卡片，单文件 < 650 行 |
| **Wave 2** | `Agent-Infra` | `crates/shell-compositor/src/island_surface/**`, `crates/shell-win32/src/dock_store/island_preferences.rs` | `WDA_EXCLUDEFROMCAPTURE` 防录屏、OLED 偏移、`WM_DROPFILES` 文件拖入、扩展偏好归一化单测 |
| **Wave 3** | `Agent-Host-App` | `crates/shell-app/src/island_window/**`, `crates/shell-app/src/state/runtime/island.rs` | `ModuleHub` 按开关懒启动、全量服务/NanoMonitor/NanoArchive/NanoShot/WPN 勿扰桥接、`LiveActivityBus` |
| **Wave 3** | `Agent-Settings-i18n` | `crates/shell-ui/src/settings_*.rs`, `crates/shell-ui/src/i18n/**`, `crates/shell-app/src/settings_window/**`, `crates/macos-kit-studio/src/pages/nano_island.rs` | 设置中心 `NanoIsland` 分组融合、四语全覆盖、搜索索引、Studio 预览实验室 |
| **Wave 4** | 主控验收 | 全工作区验证与修复 | 逐 crate `clippy -D warnings`、`test`、`architecture_lints`、`check --workspace`、`--snap` 亮/暗/RT 三态视觉回归 |

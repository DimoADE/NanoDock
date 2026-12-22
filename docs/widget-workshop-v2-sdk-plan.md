# NanoDock 创意工坊 2.0（Widget Workshop v2）完整设计与实施方案

> **定位**：为 NanoDock 的 **桌面小组件（Desktop Widgets）** 与 **灵动岛插件（NanoIsland Plugins）** 构建一套 **AI-Native 用户自定义生态** —— 用户可基于官方 `nanodock-sdk` + AI Skill 让任意 AI 编程助手开发自定义组件，开发期可实时看到桌面与灵动岛多态渲染效果，最终一键打包为 `.ndwidget.zip` 分享给其他用户安全导入与可视化配置。
>
> **铁律**：100% 复用现有纯 Rust 沙盒底座（`shell-widget-ir` + `shell-widgets` / `rune-script` 0.14 + 原生 `Rune` UI + `wgpu` + `macos-optical`），**绝不引入 WebView / JS 引擎 / 原生 DLL 插件**；严守 `architecture_lints` 全部红线；**不引入常驻额外线程、不破坏 0 fps 静止功耗、不影响主进程与灵动岛稳定性**。

---

## 目录

1. [范围边界与已确认核心决策](#1-范围边界与已确认核心决策)
2. [现状盘点与关键缺口（基于源码实证）](#2-现状盘点与关键缺口基于源码实证)
3. [总体分层架构与 `architecture_lints` 红线矩阵](#3-总体分层架构与-architecture_lints-红线矩阵)
4. [组件包规范（`.ndwidget.zip`）与 6 道安全导入闸门](#4-组件包规范ndwidgetzip与-6-道安全导入闸门)
5. [声明式设置表单（`settings_schema`）与 `secret` 零明文托管](#5-声明式设置表单settings_schema与-secret-零明文托管)
6. [桌面组件与灵动岛双端运行时打通（Runtime 2.0）](#6-桌面组件与灵动岛双端运行时打通runtime-20)
7. [独立 SDK CLI（`nanodock-sdk`）与单一事实源（SSOT）](#7-独立-sdk-clinanodock-sdk与单一事实源ssot)
8. [实时开发预览舞台（Live Dev Stage）与 Dev Link IPC 协议](#8-实时开发预览舞台live-dev-stage与-dev-link-ipc-协议)
9. [AI Skill 包（`nanodock-widget-creator`）设计](#9-ai-skill-包nanodock-widget-creator设计)
10. [稳定性与性能零妥协护栏矩阵](#10-稳定性与性能零妥协护栏矩阵)
11. [分阶段工程实施蓝图与验收标准](#11-分阶段工程实施蓝图与验收标准)

---

## 1. 范围边界与已确认核心决策

### 1.1 功能范围

- **仅覆盖**：
  1. **桌面小组件（Desktop Widgets）**：`small`（164×164）、`medium`（344×164）、`large`（344×344）、`xlarge`（704×344），以及可选通知中心附属态 `acc_rect` / `acc_circular` / `acc_corner` / `acc_inline`。
  2. **灵动岛插件（NanoIsland Plugins）**：`island_compact`（240×36）、`island_expanded`（340×168）、`island_vertical`（40×180）、`island_detached`（184×72）。
- **明确不覆盖**：Dock 栏图标插件、菜单栏插件、NanoFiles / NanoMonitor / NanoSearch / NanoShot 核心系统模块扩展、原生 DLL/WASM 注入。

### 1.2 已拍板的关键设计决策

| 决策项 | 最终方案 | 安全与工程约束 |
|---|---|---|
| **包内自定义图片 / SVG 资产** | **允许携带**（`assets/` 目录） | 仅允许 `.png` / `.webp` / `.svg`；单图 `≤ 512×512 px`、`≤ 256 KiB`；SVG 强制纯 Rust 白名单清洗（禁 `<script>` / 外链 / 事件属性）；禁止访问包外磁盘路径与远程图片 URL |
| **API Key / 凭据（`secret` 字段）** | **支持在设置表单自行填写** | 存 Windows Credential Manager（不落盘 JSON/KV）；**脚本永不接触明文 Secret**，仅允许宿主在 `::host::net::get_json_with_auth` 中向 `allow_domains` 白名单域名代注入 HTTP 请求头 |
| **分发包扩展名** | **双扩展名 `.ndwidget.zip`** | 本质为标准 ZIP（防各平台 IM/网盘拦截），同时支持未来 Windows 文件关联双击唤起 NanoDock 审阅导入 |
| **SDK CLI 形态** | **独立二进制 `nanodock-sdk.exe`** | 作为 workspace 新成员 crate `crates/nanodock-sdk`，复用 `shell-widget-ir` + `shell-widgets` + 共享审计渲染库，提供干净的开发者/AI CLI 体验，随安装包或独立 SDK 包分发 |

---

## 2. 现状盘点与关键缺口（基于源码实证）

NanoDock v1 已具备高水准底座：
- `shell-widget-ir`：已定义 12 种 `WidgetSize`（含 4 态灵动岛）与带 `WidgetTree::sanitize()` 的声明式 IR 树。
- `shell-widgets`：基于 crates.io `rune 0.14`（别名 `rune-script`），提供 `250,000` ops 字节码预算、`4 MiB` 堆上限、单线程事件驱动 `widget-worker`、2 线程非阻塞 SWR HTTPS 池 `widget-net-io`（含 SSRF 校验）、活跃实例 `0 Hz` 休眠与剪贴板/网络隐私互锁。
- `shell-app/src/widgets/audit_cli.rs`：已具备无头沙盒求值、`audit_widget_elements` 布局/对比度审计及离屏 `wgpu` PNG 快照能力。
- `rune-mac-shell/Cargo.toml`：已内置纯 Rust `zip`、`sha2`、`image`、`notify`，零重型 C/C++ 依赖。

但要成为“AI 驱动的创意工坊强化版”，需补齐以下 **5 项关键缺口**：

1. **单 `.rn` 文件局限**：`shell-widgets/src/workshop.rs` 仅扫描顶层 `*.rn` 且仅支持 HTTPS `.rn` 直链，无法承载多模块代码、静态资产、多语言词典、预览图与校验和，也无法打包 ZIP 分享/导入。
2. **自定义组件不可配置**：`shell-ui/src/popover/widget_settings.rs` 仅硬编码了 5 个内置组件的配置页，第三方组件分享出去后，接收方无法在不改源码的情况下配置仓库名、城市、API Key 或开关。
3. **灵动岛自定义组件半打通**：
   - `shell-app/src/widgets/island_bridge.rs` 中 `ensure_island_plugin_mounted` 处于 `#[allow(dead_code)]` 未启用状态；
   - `shell-app/src/island_window/data_bridge.rs` 的 `plugin_metadata` 与 `shell-ui/src/popover/gallery_island.rs` 的 `sample_mounted_cards` 硬编码了 4 个内置插件，自定义组件缺少动态元数据、独立设置与真实活实例托管。
4. **文档与实现漂移导致 AI 幻觉**：现有手工教程 `docs/widget-workshop-guide.md` 已出现多处漂移（例如文档写 `on_action(slot_id, ctx)` 与 `::ui::bar`，实际 `sandbox.rs` 调用顺序为 `on_action(ctx, slot_id)`、`dsl.rs` 注册名称为 `::ui::gauge`）。必须从 Rust 源码单一事实源自动生成 SDK Schema 与 Skill 文档。
5. **实时预览反馈链路长**：改代码需手动放上桌面才能看效果，缺乏同时观察桌面多尺寸 + 灵动岛 4 态 + 亮/暗/Reduce Transparency 三态的实时预览舞台与本地目录热链接机制。

---

## 3. 总体分层架构与 `architecture_lints` 红线矩阵

### 3.1 架构拓扑

```mermaid
flowchart TD
    subgraph DEV["Layer A: AI 开发与离线工具链（开发期独立运行）"]
        SKILL["AI Skill: nanodock-widget-creator\nSKILL.md + 自动生成 API/HIG 规范 + 模板"]
        SDK["crates/nanodock-sdk\ninit / schema / check / test --snap / dev-link / pack"]
        PROJ["用户本地组件工程\nmanifest.json + main.rn + lib/ + assets/ + locales/"]
        SKILL --> PROJ
        PROJ <--> SDK
    end

    subgraph PKG["Layer B: 分发包与安全导入闸门"]
        ZIP[".ndwidget.zip 组件包\nmanifest.json + main.rn + assets/ + preview/ + checksums.json"]
        GATE["shell-widgets::package\n6道安全闸门: Zip防护 / 后缀白名单 / 图片SVG预检\n沙盒预编译Dry-Run / 权限差异审阅 / 原子落盘"]
        SDK -->|pack 强制通过 check+test| ZIP
        ZIP --> GATE
    end

    subgraph CORE["Layer C: 纯 Rust 契约与沙盒底座（#![forbid(unsafe_code)], 零 windows*）"]
        IR["crates/shell-widget-ir\nWidgetManifest v2 / WidgetSettingsSchema / AssetRef / IR 清洗"]
        RT["crates/shell-widgets\nPackageLoader / SecretResolver Trait / CircuitBreaker\n共享单线程 widget-worker + SWR 网络池配额"]
        AUDIT["crates/shell-widget-audit (可选共享库)\n无头离屏 wgpu 渲染 + UI 布局/对比度审计"]
        IR --> RT
        IR --> AUDIT
        RT --> AUDIT
        AUDIT --> SDK
    end

    subgraph UI["Layer D: 纯声明式 UI 层（#![forbid(unsafe_code)], 零 windows*, 零 rune-script）"]
        WUI["shell-ui::widget_renderer\n桌面卡片渲染 + asset_image/grid/wrap 原语"]
        IUI["shell-ui::island\n灵动岛 4 态插件宿主 + compact 安全裁剪"]
        SUI["shell-ui::popover::widget_settings\n通用 settings_schema 原生表单渲染器"]
        DUI["shell-ui::popover::gallery_dev_stage\n工坊 Live Dev Stage（桌面+灵动岛同屏+三态+诊断）"]
        IR --> WUI & IUI & SUI & DUI
    end

    subgraph HOST["Layer E: 宿主进程整合层（crates/shell-app）"]
        STORE["%APPDATA%/rune-mac-shell/packages/<id>/\n(向后兼容 widgets/*.rn)"]
        VAULT["WindowsWidgetSecretVault\nWindows Credential Manager 零明文代注入"]
        IPC["DevLink Named Pipe Server\n同用户 ACL + 临时热挂载 + notify 100ms 防抖"]
        DESK["DesktopWidgetsController"]
        ISL["NanoIslandController + island_bridge 真实挂载"]
        GATE --> STORE
        SDK -.->|dev-link| IPC
        STORE --> RT
        VAULT --> RT
        IPC --> RT
        RT --> DESK & ISL
        DESK --> WUI & SUI & DUI
        ISL --> IUI
    end
```

### 3.2 `architecture_lints` 红线合规清单

| Crate | `#![forbid(unsafe_code)]` | 禁止依赖 | 新增允许依赖 | 合规说明 |
|---|---|---|---|---|
| `shell-widget-ir` | 必须保持 | `rune`, `rune-script`, `tokio`, `ureq`, `windows*` | 无新增外部依赖 | 仅新增纯数据结构（`WidgetSettingsSchema`、`PackageManifestV2`、`AssetRef` 等） |
| `shell-widgets` | 必须保持 | `tokio`, `wgpu`, `rquickjs`, `openssl-sys`, `vendor/rune`, `windows*` | `zip`, `sha2`, `image`（均已在 workspace 锁定，纯 Rust） | 凭据存储通过纯 Rust `WidgetSecretResolver` trait 抽象，不直接调用 Win32 |
| `shell-ui` | 必须保持 | `windows*`, `shell-widgets`, `rune-script` | 无新增外部依赖 | 所有新增颜色严格收口至 `colors/widgets.rs` 与 `colors/island.rs`（Gate 20）；单文件 ≤ 650 行（Size Budget） |
| `shell-win32` | 现有不变 | 严禁新增 WinRT/CoreAudio feature | 无 | 不向 `shell-win32` 放任何组件运行时逻辑 |
| `shell-app` | 现有不变 | — | — | 实现 `WindowsWidgetSecretVault`（复用 `CredReadW`/`CredWriteW`/`CredDeleteW` 模式）、Named Pipe IPC 服务与灵动岛/桌面双端桥接 |
| `nanodock-sdk` | 建议 `#![forbid(unsafe_code)]`（除必要 Win32 Named Pipe 客户端封装可放单独安全模块） | 禁止竞争 UI 框架 | `shell-widget-ir`, `shell-widgets`, `shell-ui`, `macos-optical`, `rune`, `zip`, `sha2`, `serde_json` | 独立 CLI 二进制，不影响 `shell-app.exe` 体积与冷启动 |

---

## 4. 组件包规范（`.ndwidget.zip`）与 6 道安全导入闸门

### 4.1 标准包结构

```text
<widget_id>.ndwidget.zip
├── manifest.json          # 【必需】权威静态声明（schema_version = 2）
├── main.rn                # 【必需】Rune 入口脚本，提供 render(ctx) 与可选 on_action(ctx, slot_id)
├── lib/                   # 【可选】纯辅助模块（最多 8 个 .rn 文件，禁止嵌套超过 1 层）
│   └── helpers.rn
├── locales/               # 【可选】静态多语言 JSON（zh-CN.json / zh-TW.json / zh-HK.json / en-US.json）
│   ├── zh-CN.json
│   └── en-US.json
├── assets/                # 【可选】静态图标与配图（仅 .png / .webp / .svg）
│   ├── icon.svg
│   └── badge.png
├── preview/               # 【可选】由 nanodock-sdk pack 自动生成的亮/暗静态封面图
│   ├── cover_light.png
│   └── cover_dark.png
├── README.md              # 【可选】组件说明文档（纯文本/Markdown，审阅弹窗可查看简介）
└── checksums.json         # 【pack 自动生成】包内全部相对路径文件的 SHA-256 摘要清单
```

**向后兼容策略**：
- 现有 `%APPDATA%\rune-mac-shell\widgets\*.rn` 单文件脚本继续全量兼容（视作 `schema_version = 1` 虚拟包）。
- 新导入的 `.ndwidget.zip` 解压落盘至 `%APPDATA%\rune-mac-shell\packages\<widget_id>\`。
- 若同一 `widget_id` 同时存在旧单文件与新包目录，按包目录优先，并在工坊提示冲突；内置组件 ID 仍由 `is_builtin_widget_id()` 强保护，第三方包不可覆盖。

### 4.2 `manifest.json`（v2）权威字段规范

```json
{
  "schema_version": 2,
  "min_sdk_version": "2.0.0",
  "id": "community_github_pulse",
  "version": "1.2.0",
  "name": {
    "zh-CN": "GitHub 仓库脉搏",
    "zh-TW": "GitHub 倉庫脈搏",
    "en-US": "GitHub Pulse"
  },
  "description": {
    "zh-CN": "追踪 GitHub 仓库 Star、PR 与发布状态，支持桌面卡片与灵动岛胶囊。",
    "en-US": "Track GitHub stars, PRs, and releases on Desktop and NanoIsland."
  },
  "author": "alice",
  "homepage": "https://github.com/alice/nanodock-github-pulse",
  "license": "MIT",
  "category": "utilities",
  "icon": {
    "symbol": "sparkles",
    "asset": "assets/icon.svg"
  },
  "accent_rgb": [48, 209, 88],
  "targets": {
    "desktop": ["small", "medium"],
    "island": ["island_compact", "island_expanded", "island_detached"]
  },
  "island_capabilities": {
    "compact_priority": "normal",
    "preferred_compact_width_dip": 220,
    "allow_detach": true
  },
  "permissions": ["net.http", "deep_link", "storage.kv"],
  "allow_domains": ["api.github.com"],
  "default_refresh_secs": 300,
  "min_refresh_secs": 30,
  "settings_schema": [
    {
      "key": "repo",
      "type": "text",
      "label": { "zh-CN": "仓库路径", "en-US": "Repository" },
      "default": "DimoADE/NanoDock",
      "placeholder": "owner/repo",
      "max_len": 120,
      "required": true
    },
    {
      "key": "github_token",
      "type": "secret",
      "label": { "zh-CN": "Personal Access Token（可选）", "en-US": "Personal Access Token (Optional)" },
      "description": { "zh-CN": "仅由 NanoDock 存入系统凭据库并向 api.github.com 代注入，组件脚本无法读取明文。", "en-US": "Stored in Windows Credential Manager and injected only for allowlisted domains." },
      "allowed_domains": ["api.github.com"]
    },
    {
      "key": "show_forks",
      "type": "toggle",
      "label": { "zh-CN": "显示 Fork 数", "en-US": "Show Forks" },
      "default": true
    },
    {
      "key": "compact_metric",
      "type": "select",
      "label": { "zh-CN": "灵动岛胶囊指标", "en-US": "Island Compact Metric" },
      "default": "stars",
      "options": [
        { "value": "stars", "label": { "zh-CN": "星标数", "en-US": "Stars" } },
        { "value": "issues", "label": { "zh-CN": "未关闭 Issue", "en-US": "Open Issues" } }
      ]
    }
  ]
}
```

**字段硬性校验规则**：
- `id`：匹配 `^[a-z][a-z0-9_-]{1,47}$`，禁止与内置组件重名。
- `version` / `min_sdk_version`：严格 SemVer `MAJOR.MINOR.PATCH`；若 `min_sdk_version > 当前宿主 SDK 版本`，导入阶段直接阻断并提示升级 NanoDock。
- `targets`：`desktop` 与 `island` 至少声明 1 个有效尺寸，不允许为空。
- `permissions`：仅允许 `ALLOWED_PERMISSIONS` 白名单；与 `clipboard.summary` + `net.http` 的隐私互斥互锁继续强制生效。
- `allow_domains`：严格精确 HTTPS 主机名，延续 `is_valid_allow_domain()`（无通配符、无 IP、无 localhost、无端口/路径）。
- `settings_schema`：最多 24 个字段；每个 `secret` 字段必须指定 `allowed_domains` 且必须为顶层 `allow_domains` 的子集。

### 4.3 `assets/` 静态资源安全规范

| 约束维度 | 硬上限 / 规则 |
|---|---|
| 允许扩展名 | 仅 `.png`、`.webp`、`.svg`（大小写不敏感；校验魔数而非仅看扩展名） |
| 单资产文件大小 | `≤ 256 KiB`；包内 `assets/` 总大小 `≤ 1.5 MiB`；资产数量 `≤ 16` |
| 光栅图（PNG/WebP）分辨率 | `width ≤ 512` 且 `height ≤ 512`，单图解码像素数 `≤ 262,144`（防解压炸弹 OOM） |
| 矢量图（SVG）安全清洗 | 纯 Rust XML（`roxmltree`，workspace 已有）白名单遍历：仅允许几何/路径/渐变标签（`svg`, `g`, `path`, `circle`, `ellipse`, `rect`, `line`, `polyline`, `polygon`, `defs`, `linearGradient`, `radialGradient`, `stop`, `clipPath`）；**拒绝** `<script>`、`<foreignObject>`、`<image>`、`<use href="http...">`、所有 `on*` 事件属性、`javascript:` / `data:` 协议、外部 URL 引用 |
| 运行时访问边界 | 脚本仅能传包内相对路径（如 `"assets/icon.svg"`），经 canonicalize + 前缀校验锁定在当前包目录内；`..`、绝对路径、盘符、UNC 路径一律拒绝 |

### 4.4 6 道串行安全导入闸门

任意来源（本地选择文件、拖拽进工坊窗口、社区清单下载）的 `.ndwidget.zip` 均在后台线程执行以下 6 道闸门：

1. **闸门 1 · ZIP 结构与炸弹防御**
   - 压缩包上限 `2 MiB`，总解压字节上限 `4 MiB`，单文件上限 `512 KiB`，总条目数上限 `32`，解压压缩比上限 `50:1`。
   - 严禁绝对路径、`..` 路径穿越、反斜杠混合欺骗、符号链接（Unix mode `S_IFLNK`）、加密条目。
2. **闸门 2 · 文件后缀与 `checksums.json` 完整性校验**
   - 白名单后缀仅限 `.json` / `.rn` / `.png` / `.webp` / `.svg` / `.md`；发现任何未知或可执行后缀立即拒收。
   - 若存在 `checksums.json`，逐文件流式验证 SHA-256 一致性（并禁止包内出现未登记在 `checksums.json` 中的隐藏文件）。
3. **闸门 3 · `manifest.json` 静态审计 + 资源预检**
   - 零代码执行完成 JSON 反序列化、SDK 版本兼容性、权限/域名合法性、`settings_schema` 合法性、PNG/WebP 头部尺寸与 SVG 白名单清洗。
4. **闸门 4 · 独立沙盒预编译与全形态 Dry-Run**
   - 合并编译 `main.rn` 与 `lib/*.rn`（检查总源码 `≤ 256 KiB`），验证 `render` 入口存在。
   - 使用离线 mock 遥测数据对 `targets.desktop` + `targets.island` 中**每一个声明的尺寸**执行一次受限求值（`250k` ops / `4 MiB` heap），确认无 Runtime Trap 且 `WidgetTree` 解码合法；同时对 `island_compact` 校验紧凑节点上限（≤ 12）。
5. **闸门 5 · 用户安全审阅弹窗（含权限差异高亮）**
   - 展示：组件名、作者、版本、支持形态徽章（桌面 / 灵动岛）、静态封面图 `preview/cover_*.png`、申请的权限徽章、精确 HTTPS 域名列表、是否包含 `secret` 表单项。
   - **升级保护**：若覆盖已有 `widget_id`，自动比对旧版与新版的 `permissions` 和 `allow_domains`，**新增权限/域名用醒目告警色单独标注**，须用户显式点击「确认信任并更新」。
6. **闸门 6 · 原子落盘与回滚**
   - 解压至 `%APPDATA%\rune-mac-shell\packages\.staging\<id>.<uuid>\`，写完并 fsync 后原子替换目标目录 `packages\<id>\`（已有旧版先临时改名为 `.prev`，成功后再删除 `.prev`，失败自动回滚）。

### 4.5 一键导出分享流程

在「我的组件」列表提供 **「导出 .ndwidget.zip」** 按钮：
- 仅打包静态工程内容（`manifest.json`、`main.rn`、`lib/`、`locales/`、`assets/`、`README.md`），**严格排除**当前用户的本地 KV 数据（`kv/`）、个人配置值（`layout.json` 中的实例 `settings`）和任何 Windows Credential Manager 中的 `secret`，彻底杜绝用户误把个人 Token/隐私数据打包分享给别人。
- 自动生成最新 `preview/cover_light.png`、`cover_dark.png` 与 `checksums.json`。

---

## 5. 声明式设置表单（`settings_schema`）与 `secret` 零明文托管

### 5.1 IR 数据模型（新增于 `shell-widget-ir`）

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WidgetSettingsSchema {
    pub fields: Vec<WidgetSettingField>, // 上限 24 项
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WidgetSettingField {
    pub key: String,                     // [a-z][a-z0-9_]{0,47}
    pub label: LocalizedText,            // zh-CN / zh-TW / en-US
    pub description: Option<LocalizedText>,
    pub kind: WidgetSettingKind,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WidgetSettingKind {
    Text { default: String, placeholder: Option<String>, max_len: usize },
    Multiline { default: String, max_lines: u8, max_len: usize },
    Number { default: f64, min: f64, max: f64, step: f64, unit: Option<String> },
    Toggle { default: bool },
    Select { default: String, options: Vec<WidgetSelectOption> },
    ColorPreset { default: String, presets: Vec<[u8; 3]> },
    Secret { allowed_domains: Vec<String>, placeholder: Option<String> },
}
```

### 5.2 通用原生设置面板（桌面与灵动岛共用）

- 扩展 `shell-ui/src/popover/widget_settings.rs`：
  - `WidgetSettingsState` 新增 `schema: Option<WidgetSettingsSchema>` 与 `configured_secrets: HashSet<String>`（UI **只知道某 secret 是否“已配置”**，永不回显明文内容，仅支持「重新填写」或「清除凭据」）。
  - 保留内置 5 个专用面板；其余自定义组件根据 `schema` 渲染标准 `macos-kit` 风格控件（输入框、步进数字框、Switch、分段/下拉选项、颜色圆点、带锁图标的密码输入框）。
  - 表单修改即派发 `WidgetSettingsAction::SetOption` 或新增 `WidgetSettingsAction::SetSecret { instance_id, key, value }` / `ClearSecret { instance_id, key }`，立刻触发该实例重绘，体验与内置组件完全一致。

### 5.3 `secret` 零明文托管与代注入机制

```mermaid
sequenceDiagram
    participant U as 用户（设置表单）
    participant APP as shell-app (WindowsWidgetSecretVault)
    participant WCM as Windows Credential Manager
    participant VM as shell-widgets (Rune 沙盒)
    participant NET as SwrNetService (widget-net-io)
    participant API as 允许的 HTTPS 域名

    U->>APP: 填写 secret 字段 "github_token"
    APP->>WCM: CredWriteW("NanoDock:WidgetSecret:<wid>:<inst>:<key>")
    Note over APP,WCM: layout.json 与 KV 中零明文落盘
    VM->>NET: ::host::net::get_json_with_auth(url, ttl, "Authorization", "github_token", "Bearer ")
    NET->>NET: 1. 校验 net.http 权限<br/>2. 校验 url 域名 ∈ manifest.allow_domains<br/>3. 校验 url 域名 ∈ field.allowed_domains<br/>4. 校验 header_name 白名单（Authorization / X-API-Key / Private-Token 等）
    NET->>APP: SecretResolver::resolve(widget_id, instance_id, "github_token")
    APP->>WCM: CredReadW(...)
    WCM-->>NET: 内存临时 secret（Zeroize on drop）
    NET->>API: HTTPS GET + Header: Authorization: Bearer <secret>
    API-->>NET: JSON Response
    NET-->>VM: 仅返回 status / data_json / sanitized_error（不含任何 secret 或请求头）
```

**关键安全硬约束**：
1. **架构零违规**：`shell-widgets` 仅定义纯 Rust `pub trait WidgetSecretResolver: Send + Sync`（`#![forbid(unsafe_code)]`，无 `windows*` 依赖）；`shell-app` 提供 `WindowsWidgetSecretVault` 实现（复用 `shell-island-mail/src/vault.rs` 成熟的 `CredReadW` / `CredWriteW` / `CredDeleteW` RAII 封装）。
2. **脚本完全盲视**：`::host::config::get("github_token", "")` 对 `secret` 类型字段**恒返回空字符串**，仅提供 `::host::config::has_secret("github_token") -> bool` 供脚本判断显示“已配置”或“请点击设置填写 API Key”引导态。
3. **域名与请求头双重绑定**：`get_json_with_auth` 校验 URL 主机名必须同时命中 `manifest.allow_domains` 与该 `secret` 字段声明的 `allowed_domains`；请求缓存键包含 `secret_fingerprint`（SHA-256 截断哈希，不含原文），防止跨实例缓存串用；错误日志中强制脱敏不打印请求头。
4. **生命周期清理**：卸载组件或删除实例时，同步调用 `CredDeleteW` 清理关联的 Windows 凭据条目。

---

## 6. 桌面组件与灵动岛双端运行时打通（Runtime 2.0）

### 6.1 统一双端开发契约（一份代码，按 `ctx.size` 适配）

组件脚本仅需实现两个标准入口：
- `pub fn render(ctx)` → 返回 `::ui::tree(bg, next_refresh_secs, relevance, root)`
- `pub fn on_action(ctx, slot_id)`（可选）→ 响应按钮/开关点击，写入 `::host::storage` 或触发 `::host::actions::open_uri`

`ctx` 上下文对象字段（统一规范）：
- `ctx.size`：`"small"` | `"medium"` | `"large"` | `"xlarge"` | `"acc_rect"` | `"acc_circular"` | `"acc_corner"` | `"acc_inline"` | `"island_compact"` | `"island_expanded"` | `"island_vertical"` | `"island_detached"`
- `ctx.width` / `ctx.height`：当前尺寸精确逻辑 DIP
- `ctx.dark_mode` / `ctx.reduce_transparency` / `ctx.locale` / `ctx.dev_mode`
- `ctx.island_style`（新增，仅灵动岛形态非空）：`"liquid_glass"` | `"obsidian_oled"` | `"cream_warm"` | `"floating_cloud"`，便于灵动岛插件协调对比度与视觉层级。

### 6.2 灵动岛自定义组件完整打通方案

1. **启用共享 Worker 真实挂载**：
   - 激活并完善 `shell-app/src/widgets/island_bridge.rs` 中的 `ensure_island_plugin_mounted` 与 `unmount_island_plugin`，将灵动岛挂载的自定义组件作为真实 `InstanceSlot` 运行在现有 `WidgetRuntimeHandle` 中（`ISLAND_INSTANCE_ID_BASE = 0x4000_0000`），**零额外 worker 线程**。
   - 实例配置持久化至 `island_preferences.rs` 的 `plugin_settings: BTreeMap<String, BTreeMap<String, String>>`，支持与桌面实例独立配置。
2. **动态元数据驱动（消除硬编码）**：
   - 重构 `shell-app/src/island_window/data_bridge.rs::plugin_metadata`：优先从已加载的 `WidgetManifest`（含内置与自定义包）读取本地化标题、描述、图标与强调色，不再把自定义组件统一硬编码为 `"Custom plugin"`。
   - 重构 `shell-ui/src/popover/gallery_island.rs`：将已安装的灵动岛自定义组件自动纳入「挂载插件开关列表」与预览舞台，可即时勾选预览。
3. **可见性联动 0 Hz 休眠**：
   - `DesktopWidgetsController` 计算 `SetActiveInstances` 时，合并：
     - 当前桌面可见卡片的 `active_index` 实例；
     - 通知中心打开时的附属实例；
     - **灵动岛活跃实例**：仅当灵动岛启用且（该插件位于常驻栏可见槽位，或灵动岛处于展开态且位于当前激活页，或该插件处于 `Detached` 独立浮窗状态）时纳入活跃集。
   - 灵动岛收起/切换页面/自动隐藏后，后台灵动岛插件立即停止一切求值与定时唤醒。
4. **`island_compact` 专用安全裁剪（保护主岛几何与液桥）**：
   - 在 `WidgetTree::sanitize()` 中对 `WidgetSize::IslandCompact` 施加更严格的子集约束：
     - 最大节点总数：`12`（常规为 `512`）；最大嵌套深度：`4`（常规为 `24`）；
     - 禁止出现 `CalendarGrid`、`BarChart`、`AnalogClock`、`Sparkline` 等高纵向占用节点（若脚本误返回，自动静默降级为占位 `Divider` 并记录 Dev Warning）；
     - 所有 `Text` 强制 `max_lines = 1`；字节码预算收紧至 `80,000` ops，单次求值不得拖慢常驻胶囊更新。
5. **灵动岛隐私边界**：
   - 自定义组件严格隔离于 `shell-island-mail`（邮件/验证码）、`shell-island-sense`（IM 内容）、`shell-island-shelf`（暂存文件实体）和 `shell-island-daily`（私人日程）之外，绝不向第三方脚本暴露私密业务数据。

### 6.3 新增声明式 UI 原语与主机 API 补齐

| 类别 | 新增项 | 说明与约束 |
|---|---|---|
| **UI 原语** | `::ui::asset_image(key, rel_path, w_dip, h_dip, opts)` | 渲染包内 `assets/` 下经预检的 PNG/WebP/SVG，`opts` 支持 `radius`、`fit`（`"cover"` / `"contain"`）与 `tint_role`（SVG 单色跟随主题色） |
| **UI 原语** | `::ui::grid(key, cols, gap, pad, children)` | 固定列数等宽网格容器（`cols: 1..=6`），大幅降低 AI 编写多指标看板时的布局错位率 |
| **UI 原语** | `::ui::wrap(key, gap_x, gap_y, children)` | 自动换行胶囊/标签容器（上限 24 子项），适配动态标签组 |
| **Host API** | `::host::i18n::t(key, fallback)` | 读取包内 `locales/<lang>.json` 静态翻译词典（按 `zh-CN` / `zh-TW` / `en-US` 自动回退），避免长脚本内嵌大量 `tr(...)` 重复字符串 |
| **Host API** | `::host::config::has_secret(key)` | 返回 `bool`，判断用户是否已在设置表单中配置对应 `secret` 字段 |
| **Host API** | `::host::net::get_json_with_auth(url, ttl, header, secret_key, prefix)` | 受白名单域名与请求头限制的零明文鉴权 SWR 请求 |
| **文档修正** | 统一 `on_action(ctx, slot_id)` 与 `::ui::gauge` | 彻底消除 v1 手工教程与源码的签名漂移 |

---

## 7. 独立 SDK CLI（`nanodock-sdk`）与单一事实源（SSOT）

### 7.1 单一事实源（Single Source of Truth）

为了从根本上杜绝文档漂移和 AI 幻觉：
1. 在 `shell-widgets` 中建立 `crate::sdk_spec` 模块，直接从 `WidgetSize::ALL`、`SfSymbol::ALL`、`ALLOWED_PERMISSIONS`、`dsl` 注册表、`host` 模块定义生成结构化 `SdkSpec`。
2. `shell-widgets` 集成测试增加 **SSOT 契约门禁**：验证 `sdk-spec` 中的每一个 `::ui::*` 与 `::host::*` 函数名、参数个数都能在 `Context` 中解析成功，且所有 `SfSymbol` 均一一对应。
3. AI Skill 的 `references/api-ui.md`、`references/api-host.md`、`references/symbols.md` 由 `nanodock-sdk schema --markdown` 自动生成，CI/单测校验其与源码保持同步。

### 7.2 `nanodock-sdk` Crate 架构与子命令

在 `rune-mac-shell/crates/nanodock-sdk/` 新增独立 CLI crate（产物 `nanodock-sdk.exe`），把 `shell-app/src/widgets/audit_cli.rs` 的离屏渲染与审计核心抽离为共享模块（或轻量 `shell-widget-audit` crate），让 `shell-app --widget-audit` 与 `nanodock-sdk` 100% 共享同一套渲染与审计逻辑，绝不写两份代码。

| 命令 | 参数与示例 | 行为与输出 |
|---|---|---|
| `nanodock-sdk init` | `init my_card --target both --template api` | 生成标准目录：`manifest.json`、`main.rn`、`locales/`、`assets/icon.svg`、`README.md` |
| `nanodock-sdk schema` | `schema --json` / `schema --markdown <dir>` | 输出当前版本完整 SDK 契约（尺寸、原语、API、权限、图标白名单、设置字段类型） |
| `nanodock-sdk check` | `check ./my_card --json` | 串行执行：ZIP 包规范预检 + `manifest.json` 校验 + 资产/SVG 清洗检查 + 沙盒编译 + 静态 Lint（未使用的权限、不存在的 `SfSymbol`、未覆盖的 `targets` 尺寸分支、硬编码大刷新频率告警） |
| `nanodock-sdk test` | `test ./my_card --snap ./out --all-states --json` | 对全部声明尺寸（桌面 + 灵动岛）× **亮色 / 暗色 / Reduce Transparency** × 故障压测（超长文本、空数据、预算消耗统计）运行离屏 `wgpu` 渲染和 `audit_widget_elements`，输出机器可读 JSON 报告 + 拼图 PNG（供 AI 多模态视觉验收与开发者肉眼检查） |
| `nanodock-sdk dev-link` | `dev-link ./my_card [--watch] [--mount desktop\|island]` | 连接本机运行中的 NanoDock DevLink Named Pipe，将当前目录热挂载到工坊「Live Dev Stage」（可选挂载到真实桌面/灵动岛试用），终端实时流式打印编译错误、`render_us`、`ops` 与 `::host::log`；`Ctrl+C` 自动优雅卸载 |
| `nanodock-sdk pack` | `pack ./my_card -o ./dist/my_card.ndwidget.zip` | **内置强制门禁**：先自动运行 `check` + `test`（全绿才允许打包），生成 `preview/cover_light.png` / `cover_dark.png` 与 `checksums.json`，输出符合 6 道闸门标准的 `.ndwidget.zip` |
| `nanodock-sdk inspect-zip` | `inspect-zip ./foo.ndwidget.zip --json` | 不落盘运行 6 道安全闸门，输出安全审计报告（权限、域名、资产清单、压缩比、Dry-Run 结果） |

---

## 8. 实时开发预览舞台（Live Dev Stage）与 Dev Link IPC 协议

### 8.1 工坊内置「Live Dev Stage（实时预览舞台）」

在 Widget Gallery 左侧导航（现有「创意工坊」下）新增按需激活的 **「开发预览 (Dev Stage)」** 面板（仅在开启 Dev Mode 或存在活跃 `DevLink` 时展示，对普通用户零视觉干扰）：

- **顶部状态与环境模拟条**：
  - 当前连接工程名与路径（含一键「打开目录」「断开链接」「打包导出 `.ndwidget.zip`」）；
  - 外观切换：**亮色 / 暗色 / Reduce Transparency**、桌面风格（液态玻璃 / 原始卡片）、灵动岛皮肤（LiquidGlass / ObsidianOled / CreamWarm / FloatingCloud）、语言（简 / 繁 / 英）；
  - 「真机试用」开关：一键临时挂载到真实桌面或真实灵动岛（右上角带低侵入 `DEV` 徽章，断开连接即自动卸载）。
- **中间多形态同屏画布**：
  - **桌面画布区**：并排或标签页实时渲染该组件声明的 `small` / `medium` / `large` / `xlarge`；
  - **灵动岛舞台区**：直接复用 `shell-ui::island::nano_island_view`，实时切换并预览 `island_compact`、`island_expanded`、`island_vertical` 与液桥 `island_detached` 拖拽间距；
  - **全交互支持**：舞台内卡片与灵动岛上的按钮、开关均可直接点击，真实触发 `on_action(ctx, slot_id)` 与内存/独立开发 KV 变化。
- **右侧可折叠调试抽屉（3 标签）**：
  1. **配置调试**：按 `settings_schema` 实时渲染表单（包括模拟填写开发态 `secret`，仅存当前 Dev Session 内存，不污染正式凭据库），改完即刻重绘；
  2. **压测模拟**：一键注入「超长文本溢出」「网络 Loading / Error 态」「清空开发 KV」「单步刷新」；
  3. **性能与诊断**：实时展示 `render_us`、`ops_used / 250k`、`heap_bytes / 4 MiB`、`node_count / 512`、UI 审计警告（对比度/截断/越界）、精确行号编译错误片段与 `::host::log` 实时日志流。

### 8.2 Dev Link 本地 IPC 协议

为避免开放本地 HTTP 端口带来的跨站/局域网攻击面，Dev Link 使用 **Windows 命名管道（Named Pipe）**：
- **管道路径**：`\\.\pipe\NanoDock.WorkshopDev.<CurrentUserSid>`
- **安全访问控制**：创建管道时附带 DACL，仅授予当前登录用户 SID 读写权限，**仅允许本地进程连接**（`PIPE_REJECT_REMOTE_CLIENTS`）。
- **激活策略**：仅当 NanoDock 开启 Dev Mode 或用户在工坊点击「等待本地 SDK 连接」时才创建监听管道；平时 **0 管道监听、0 后台线程**。
- **传输协议（UTF-8 JSON Lines）**：
  - `sdk -> app`：
    - `{"op":"hello","sdk_version":"2.0.0","pid":12345}`
    - `{"op":"link","project_dir":"D:\\dev\\my_card","mount_desktop":false,"mount_island":false}`
    - `{"op":"trigger_reload"}` / `{"op":"unlink"}`
  - `app -> sdk`（反向流式推送给终端 / AI）：
    - `{"event":"linked","widget_id":"my_card","targets":["small","island_compact"]}`
    - `{"event":"compiled","ok":true,"compile_ms":12}` 或 `{"event":"compiled","ok":false,"errors":[...]}`
    - `{"event":"evaluated","size":"island_compact","render_us":420,"ops_used":6120,"heap_bytes":32768,"ui_issues":[...]}`
    - `{"event":"log","level":"info","message":"..."}`

- **自动清理**：`shell-app` 监测命名管道断开（例如用户 `Ctrl+C` 或 AI 结束 `dev-link` 进程）时，自动销毁对应的 `notify` 目录监听器并卸载一切临时 `DEV` 真机挂载。

---

## 9. AI Skill 包（`nanodock-widget-creator`）设计

随 NanoDock 发行标准 Agent Skill 包（兼容 Claude Code、Codex、Cursor、Antigravity、Dimo 等所有支持 `SKILL.md` 规范的 AI 工具），并在创意工坊顶部提供 **「AI 开发助手（导出/安装 Skill）」** 入口。

### 9.1 Skill 目录结构

```text
nanodock-widget-creator/
├── SKILL.md                        # 核心流程与强制门禁（< 250 行，高信噪比）
├── references/
│   ├── api-ui.md                   # 自动生成：::ui::* 完整签名、参数类型与布局示例
│   ├── api-host.md                 # 自动生成：::host::* 权限、返回结构与鉴权请求示例
│   ├── symbols.md                  # 自动生成：全部合法 SfSymbol 白名单分类表
│   ├── manifest-schema.md          # manifest.json v2、settings_schema、assets 约束说明
│   ├── rune-014-gotchas.md         # Rune 0.14 与 Rust 语法差异避坑指南
│   └── design-hig-and-island.md    # 液态玻璃三态对比度规范 + 灵动岛 4 态信息密度红线
└── templates/
    ├── desktop-starter/            # 纯桌面卡片模板
    ├── island-starter/             # 纯灵动岛 4 态模板
    └── hybrid-api-starter/         # 桌面+灵动岛+settings_schema+secret 完整模板
```

### 9.2 `SKILL.md` 强制 5 步闭环（AI 零幻觉保障）

1. **Step 1 · 需求拆解与最小权限设计**
   - 明确目标形态（仅桌面 / 仅灵动岛 / 双端），确认用户可配置项写入 `settings_schema`（若涉及个人 API Key 必须使用 `type: "secret"` 并声明 `allowed_domains`），绝不申请未使用的权限。
2. **Step 2 · 脚手架初始化与查表编码**
   - 运行 `nanodock-sdk init <id> --target <desktop|island|both>` 生成标准骨架；
   - 编码前查阅 `references/`（或运行 `nanodock-sdk schema --json`），严禁臆造 `SfSymbol` 名称或 API 签名；遵守 `on_action(ctx, slot_id)` 参数顺序与 Rune 0.14 单函数 `≤ 5` 参数规则；必须优雅处理 `loading` / `error` / 未配置 `secret` 的空态引导。
3. **Step 3 · 静态与编译自检**
   - 运行 `nanodock-sdk check <dir> --json`，修复所有编译错误、权限告警、图标拼写错误和尺寸缺失，直至 `passed == true`。
4. **Step 4 · 全形态 + 三态离线视觉验收**
   - 运行 `nanodock-sdk test <dir> --snap <out_dir> --all-states --json`；
   - 检查 JSON 中的 `ui_issues`（对比度不足、文本截断、元素越界、触控目标过小）与性能指标（`render_us`、`ops_used`、`heap_bytes`），并**读取生成的亮色 / 暗色 / Reduce Transparency 及灵动岛 4 态拼图 PNG 进行视觉审查**，修正任何拥挤、对齐偏差或低对比度问题。
5. **Step 5 · 实时预览与打包交付**
   - 若用户本机已运行 NanoDock，提示或执行 `nanodock-sdk dev-link <dir>` 让用户实时看到真机效果；
   - 确认无误后运行 `nanodock-sdk pack <dir> -o dist/<id>.ndwidget.zip`，将最终 `.ndwidget.zip` 路径交付给用户导入或分享。

---

## 10. 稳定性与性能零妥协护栏矩阵

### 10.1 稳定性护栏（故障绝对隔离）

| 故障模式 | 隔离与自愈策略 |
|---|---|
| **死循环 / 超高复杂度脚本** | 桌面与展开态保持 `250,000` ops + `4 MiB` 堆上限；`island_compact` 缩紧至 `80,000` ops + `2 MiB` 堆上限 |
| **连续 Trap 故障死磕** | **单实例熔断器（Circuit Breaker）**：维护 `consecutive_traps: u8`；连续 3 次 Trap 自动转为 `Tripped` 熔断态，注销定时唤醒并显示轻量故障占位卡（含「查看原因 / 重试 / 卸载」），不拖累其他组件 |
| **热重载语法写坏导致闪烁** | **Last-Known-Good（LKG）保底**：开发热重载编译失败时，桌面与灵动岛保留上一合法 `WidgetTree` 并叠加微型红点提示，详细错误仅推送至 Live Dev Stage 与 CLI 终端 |
| **损坏或被篡改的已安装包** | 启动扫描采用逐包隔离惰性解析；单包 `manifest.json` 损坏、资产丢失或编译失败仅将该包标记 `Broken`，不影响其他内置/自定义组件和 `shell-app` 启动 |
| **恶意资产与 ZIP 攻击** | 6 道导入闸门 + 光栅图头部尺寸预检 + SVG 纯 Rust 白名单清洗 + 运行时相对路径沙盒锁定 |

### 10.2 性能护栏（CPU / 内存 / GPU / 网络严格封顶）

| 资源维度 | 量化预算与工程机制 |
|---|---|
| **静止态与隐藏态功耗** | 保持 **0 fps** 静止零重绘；不可见的桌面叠放后台页、关闭的通知中心、折叠/隐藏态灵动岛插件通过 `SetActiveInstances` 强制 **0 Hz 休眠** |
| **后台线程与文件监听** | **零新增常驻线程**；生产态默认 **0 文件监听**；仅在 Dev Mode 或活跃 `DevLinkSession` 期间启动针对性 `notify` 监听，断开即销毁 |
| **单线程 `widget-worker` 公平调度** | 单批次排空到期唤醒引入 **`8 ms` 时间片预算**，超预算的剩余唤醒推入下一批并按内置优先 + 公平轮转调度；若某自定义实例连续 5 次求值超过 `4 ms`，自动对其刷新周期实施 `×2` 退避并在 Dev Inspector 发出性能警告 |
| **最低刷新间隔护栏** | 生产态自定义组件最低刷新间隔钳制 `≥ 1s`（含 `net.http` 的 `island_compact` 强制 `≥ 5s`）；`SwrNetService` 保持最低 `5s` TTL 与 `8s` 错误退避 |
| **GPU 纹理与内存封顶** | `assets/` 光栅图与 SVG 光栅化结果进入全局 **Widget Asset Texture Pool（上限 `16 MiB` LRU）**，按实际逻辑尺寸 × 显示器 DPI 解码，组件卸载立即回收；`CompiledWidget` 字节码缓存继续保持按内容哈希 LRU 上限 `64` 项 |
| **网络缓存防挤占** | 在 2 线程 `widget-net-io` 池（总缓存上限 64 条 / 4 MiB）中新增 **按 `widget_id` 配额（单组件最多占 8 条缓存、2 个并发在途请求）**，防止单个重度自定义组件把内置天气等组件的缓存逐出 |

---

## 11. 分阶段工程实施蓝图与验收标准

严格按解耦顺序分为 **4 个独立可验收阶段（Phase 1–4）**，每阶段均可单独编译、单测、通过 `architecture_lints` 与视觉验收。

### Phase 1 · 组件包底座、6 道安全闸门与灵动岛打通

- **目标**：建立 `.ndwidget.zip` 包格式、安全导入器、熔断器、单组件网络配额，并彻底打通灵动岛自定义组件生命周期。
- **涉及 crate 与核心文件**：
  - `crates/shell-widget-ir/src/`：新增 `package.rs`（`PackageManifestV2`、`WidgetSettingsSchema`、`AssetRef`、`LocalizedText`）、扩展 `node.rs`（`AssetImage` / `Grid` / `Wrap` + `IslandCompact` 严格裁剪）。
  - `crates/shell-widgets/src/`：新增 `package/`（`mod.rs`, `manifest_v2.rs`, `zip_gate.rs`, `svg_sanitize.rs`, `store.rs`）、扩展 `worker.rs`（熔断器 + 8ms 公平时间片 + `packages/` 加载）、扩展 `host/net.rs`（单组件配额 + `WidgetSecretResolver` trait + `get_json_with_auth`）、新增 `host/locales.rs`。
  - `crates/shell-app/src/`：新增 `widgets/secret_vault.rs`（`WindowsWidgetSecretVault`）、完善 `widgets/island_bridge.rs`（启用 `ensure_island_plugin_mounted` 与活跃集合并）、改造 `island_window/data_bridge.rs`（动态读取 `WidgetManifest`）。
- **验收门禁**：
  - 单测覆盖：Zip Bomb、Zip Slip、非法后缀、SVG `<script>` 清洗、超大 PNG 拦截、`island_compact` 节点裁剪、熔断器 3 次 Trap 触发与复位、单组件网络配额隔离、灵动岛真实挂载与回调闭环；
  - `cargo gc clippy` / `cargo gc test` / `architecture_lints` 全绿。

### Phase 2 · 通用设置表单、`secret` 安全托管与工坊 ZIP 导入/导出 UI

- **目标**：普通用户可拖入/导入 `.ndwidget.zip`、审阅权限与预览图、一键配置自定义参数与 API Key、一键导出分享。
- **涉及 crate 与核心文件**：
  - `crates/shell-ui/src/widget_renderer/`：新增 `asset_image`、`grid`、`wrap` 节点渲染与 `16 MiB` 纹理 LRU 缓存。
  - `crates/shell-ui/src/popover/widget_settings.rs` & 新增 `widget_settings_schema.rs`：通用 `settings_schema` 表单渲染（含 `secret` 掩码/清除交互）。
  - `crates/shell-ui/src/popover/gallery_workshop.rs` & `gallery_island.rs`：新增「导入 `.ndwidget.zip`」「导出分享」「权限变更差异高亮审阅弹窗」、灵动岛预览舞台接入自定义插件。
  - `crates/shell-app/src/widgets/workshop_host.rs` & `settings_actions.rs`：接入导入/导出文件对话框、`SetSecret`/`ClearSecret` 凭据库联动、卸载时自动清理关联凭据。
- **验收门禁**：
  - 验证设置面板写入 `secret` 后 `layout.json` 与 `kv` 无明文、请求白名单域名成功注入请求头、非白名单域名被拦截；
  - `--snap` 检查设置面板、工坊审阅弹窗、桌面与灵动岛自定义卡片在 **亮色 / 暗色 / Reduce Transparency** 三态下视觉无缺陷。

### Phase 3 · 独立 `nanodock-sdk` CLI、SSOT 契约与 Live Dev Stage

- **目标**：打通开发期「改代码 → 100ms 实时多态预览 → 离线三态快照审计 → 一键打包 ZIP」全链路。
- **涉及 crate 与核心文件**：
  - `crates/shell-widgets/src/sdk_spec.rs`：SSOT 反射导出 + 契约一致性单测。
  - 抽离无头审计渲染模块（供 `shell-app` 与 `nanodock-sdk` 共享）。
  - 新增 `crates/nanodock-sdk/`：实现 `init` / `schema` / `check` / `test` / `dev-link` / `pack` / `inspect-zip`。
  - `crates/shell-app/src/widgets/dev_link_ipc.rs`：Windows Named Pipe（同用户 SID ACL）监听、按需 `notify` 监听、临时 `DEV` 真机挂载与断连自动回收。
  - `crates/shell-ui/src/popover/gallery_dev_stage.rs`：工坊内置「Live Dev Stage」同屏预览、环境模拟条、实时 `settings_schema` 调参与诊断仪表条。
- **验收门禁**：
  - `nanodock-sdk init -> check -> test --snap -> dev-link -> pack -> inspect-zip` 端到端闭环全绿；
  - 验证关闭 Dev Stage / 断开 `dev-link` 后后台 0 额外文件监听线程、0 残留临时挂载。

### Phase 4 · AI Skill（`nanodock-widget-creator`）发行与生态打磨

- **目标**：发布开箱即用的官方 AI Skill、双端示范组件包与完整文档。
- **涉及路径**：
  - 新增 `sdk/skill/nanodock-widget-creator/`（`SKILL.md` + 自动生成的 `references/` + 3 套标准模板）。
  - 更新 `docs/widget-workshop-guide.md` 修正历史漂移并衔接 v2 `.ndwidget.zip` 与 AI Skill 工作流。
  - 在 `packaging/` 构建脚本中打包 `nanodock-sdk.exe` 与 `sdk/skill/`；工坊界面提供「导出 / 复制 AI Skill」快捷按钮。
- **验收门禁**：
  - 用真实 AI 助手加载 `nanodock-widget-creator` Skill，仅凭一句自然语言需求，端到端独立完成 1 个桌面组件 + 1 个灵动岛/桌面双端组件（含 `settings_schema` 与包内 SVG 资产），经 `nanodock-sdk test --snap` 三态全绿、`pack` 生成 `.ndwidget.zip`，在 NanoDock 中零改动直接导入运行。

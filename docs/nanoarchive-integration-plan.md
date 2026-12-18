# NanoArchive（纯 Rust 原生压缩与归档管理器）详细实现方案

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：以“**最好用的 Rust 原生压缩工具**”为目标，在 NanoDock 中打造原生内置压缩与归档管理器 **NanoArchive**。融合 **Bandizip** 的直觉化效率体验（智能解压防“炸目录”、多代码页自动防乱码、单键预览与批量任务队列）、**7-Zip** 的专业可靠性（AES-256 加密、固实/分卷压缩、完整性测试）与 NanoDock 统一的 `Rune` + `macos-kit` **Liquid Glass** 视觉体系；同时将现有 `shell-files/src/archive` 升级抽离为共享引擎 `crates/shell-archive`，实现与 **NanoFiles** 的深度双向配合，并通过标准 Windows Per-User 系统格式关联、右键菜单与 CLI 协议无缝服务所有第三方应用。

---

## 目录

- [一、总体架构与融合原则](#一总体架构与融合原则)
  - [1.1 从 `shell-files/archive` 到共享引擎 `shell-archive` 的演进](#11-从-shell-filesarchive-到共享引擎-shell-archive-的演进)
  - [1.2 NanoDock 工程红线对齐（`architecture_lints`）](#12-nanodock-工程红线对齐architecture_lints)
  - [1.3 四层 Crate 职责拓扑](#13-四层-crate-职责拓扑)
- [二、核心功能设计（对标并超越 Bandizip）](#二核心功能设计对标并超越-bandizip)
  - [2.1 全格式兼容矩阵与纯 Rust 依赖策略](#21-全格式兼容矩阵与纯-rust-依赖策略)
  - [2.2 六大杀手级核心特性](#22-六大杀手级核心特性)
  - [2.3 压缩包内就地编辑与安全防线（四重防护）](#23-压缩包内就地编辑与安全防线四重防护)
  - [2.4 批量任务调度器与流式管线设计](#24-批量任务调度器与流式管线设计)
- [三、独立管理页面与 Liquid Glass UI 设计](#三独立管理页面与-liquid-glass-ui-设计)
  - [3.1 主界面（独立 NanoArchive 管理窗口）布局蓝图](#31-主界面独立-nanoarchive-管理窗口布局蓝图)
  - [3.2 空启动工作台首页（Archive Hub）与最近历史](#32-空启动工作台首页archive-hub与最近历史)
  - [3.3 「新建/添加到压缩包」向导与悬浮任务进度卡](#33-新建添加到压缩包向导与悬浮任务进度卡)
  - [3.4 `macos-kit` 组件复用、图标体系与三态视觉规范](#34-macos-kit-组件复用图标体系与三态视觉规范)
- [四、与 NanoFiles 的深度双向配合方案](#四与-nanofiles-的深度双向配合方案)
  - [4.1 底层引擎彻底合流](#41-底层引擎彻底合流)
  - [4.2 五大无缝协同交互场景](#42-五大无缝协同交互场景)
- [五、Windows 系统格式关联、右键菜单与第三方应用互通](#五windows-系统格式关联右键菜单与第三方应用互通)
  - [5.1 合规 Per-User 文件关联注册表架构（兼容 Windows 10/11）](#51-合规-per-user-文件关联注册表架构兼容-windows-1011)
  - [5.2 Windows 资源管理器级联右键菜单设计](#52-windows-资源管理器级联右键菜单设计)
  - [5.3 标准化 CLI 协议、单实例转发与“独立轻量启动模式”](#53-标准化-cli-协议单实例转发与独立轻量启动模式)
  - [5.4 备份回滚与卸载清理机制](#54-备份回滚与卸载清理机制)
- [六、设置页面融合、快捷键与安装包集成](#六设置页面融合快捷键与安装包集成)
  - [6.1 配置模型融合（`NanoArchivePreferences`）](#61-配置模型融合nanoarchivepreferences)
  - [6.2 设置窗口独立分组接入（零独立设置窗口）](#62-设置窗口独立分组接入零独立设置窗口)
  - [6.3 快捷键、径向菜单与 `NanoDock.iss` 集成](#63-快捷键径向菜单与-nanodockiss-集成)
- [七、分阶段可落地执行计划（Stage 0 – Stage 6）](#七分阶段可落地执行计划stage-0--stage-6)
- [八、性能 SLA 与潜在风险预案](#八性能-sla-与潜在风险预案)

---

## 一、总体架构与融合原则

### 1.1 从 `shell-files/archive` 到共享引擎 `shell-archive` 的演进

NanoDock 当前在 [rune-mac-shell/Cargo.toml](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/Cargo.toml#L27-L31) 与 [shell-files/src/archive/](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-files/src/archive/mod.rs) 中已具备纯 Rust 归档基础（`zip = "2"`, `tar = "0.4"`, `flate2 = "1"`, `sevenz-rust2 = "0.14"`），实现了 ZIP/TAR/TAR.GZ/7z 的基础列表预览、解压、ZIP 打包与 Zip Slip 防护。

但要达到“**最好用的 Rust 原生压缩工具**”并支持独立管理窗口、系统格式关联与第三方应用调用，若继续把逻辑塞在 `shell-files` 内会导致职责臃肿与双向循环耦合。因此采用**引擎独立下沉 + 三端共享**架构：

```text
             ┌──────────────────┐   ┌──────────────────┐   ┌──────────────────────┐
             │ NanoArchive 独立 │   │   NanoFiles      │   │ 第三方应用 / Explorer │
             │   管理窗口 UI    │   │ 透明浏览 & 暂存架 │   │ 双击关联 / 右键 / CLI │
             └────────┬─────────┘   └────────┬─────────┘   └──────────┬───────────┘
                      │                      │                        │
                      └──────────────┬───────┴────────────────────────┘
                                     ▼
                       crates/shell-archive (共享纯 Rust 归档核心)
        ┌─────────────────────────────────────────────────────────────────────────┐
        │ detect(魔数+后缀) │ codecs(ZIP/7z/TAR/ZST/XZ/BZ2/RAR) │ encoding(防乱码)  │
        │ smart_extract    │ crypto(AES-256 + DPAPI 密码本)     │ split(分卷)      │
        │ security(4重防护) │ ops(编/解/增删改/测试/转换/队列)   │ win_assoc(关联)  │
        └─────────────────────────────────────────────────────────────────────────┘
```

### 1.2 NanoDock 工程红线对齐（`architecture_lints`）

- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit` 等纯 UI crate 严禁任何 `windows*` 依赖，保留 `#![forbid(unsafe_code)]`。
- **Gate 2（`crate_deps.rs`）**：严禁引入竞争性 UI/窗口框架，独立管理页 100% 采用 vendored `Rune` + `macos-kit` + `macos-optical`。
- **Gate 13 & 14（`explorer_guard.rs`）**：严禁结束 `explorer.exe` 或篡改 `Winlogon`；系统文件关联仅使用安全的 `HKCU\Software\Classes` / `RegisteredApplications` + `SHChangeNotify`，绝不修改破坏性系统键或暴力覆盖受保护的 `UserChoice` Hash。
- **Gate 15（`crate_deps.rs`）**：全仓 `windows*` 依赖统一写成 `{ workspace = true }` 对齐 `0.62`。
- **Gate 16–19（`ui_invariants.rs`）**：`apply_bento_card_border` 仅限控制中心；`HostBackdrop` 窗口剥离 `WS_EX_LAYERED`；OLE 拖拽/系统 Shell 调用绝不投入 MTA 池，统一复用 `shell-files` 的独立 STA Worker。
- **Size Budget（`size_budget.rs`）**：单生产文件 ≤ 1,000 行（建议目标 ≤ 450 行）；模块根文件 ≤ 200 行且不含 `fn`/`impl`；严禁 `#[allow(clippy::too_many_lines)]`。
- **纯 Rust 与 MIT 协议纪律**：默认构建坚持 **100% Pure Rust、MIT / Apache-2.0、零 C/C++ 编译依赖**；任何含非自由协议限制的第三方解码器（如 UnRAR）**绝不静态编入默认发布版**。

### 1.3 四层 Crate 职责拓扑

| 层级 | 目标 Crate / 模块 | 依赖约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **1. 纯领域视图层** | `crates/shell-ui/src/archive/` | `#![forbid(unsafe_code)]`，零 `windows*` | `NanoArchiveState`、独立管理窗口（多标签 + 可折叠包内目录树 + 虚拟文件表 + 压缩率条 + 代码页切换）、空启动工作台（Archive Hub）、新建压缩向导、密码输入/密码本弹窗、测试报告 Sheet、悬浮进度卡、四语 i18n、设置页 `NanoArchive` 新分组 |
| **2. 设计系统层** | `crates/macos-kit/` | `#![forbid(unsafe_code)]`，零 `windows*` | 复用 `MacWindowChrome`、`MacTrafficLights`、`MacSidebar`、`MacToolbarGroup`、`MacTable` 虚拟视口、`MacOutlineView`、`MacPopover`、`MacAlertSheet`、`MacSlider`；在 `MacIcon` 补充压缩专属 SF 风格矢量图标 |
| **3. 共享归档引擎（新增）** | `crates/shell-archive/` | 纯 Rust MIT/Apache-2.0 编解码 crates + `windows* = { workspace = true }`（仅隔离在 `win_assoc/` 与 `crypto/dpapi.rs`） | 全格式编解码调度、魔数识别、多编码自动探测（`encoding_rs`）、智能防炸目录、就地增删改原子回写、分卷切分/合并、AES-256 与 DPAPI 密码本、四重安全防护、并发任务队列、Windows Per-User 格式关联与级联右键注册 |
| **4. 宿主与生态集成层** | `crates/shell-app/src/archive_window/` + `cli.rs` | 复用 `shell-compositor`、`shell-win32`、`shell-files` | 多窗口/多标签惰性宿主、与 NanoFiles 共享 `shell-archive` 与 Quick Look/STA 拖拽、CLI 参数解析与单实例 IPC 转发、**独立轻量启动模式（主壳未运行时仅开压缩窗口）** |

---

## 二、核心功能设计（对标并超越 Bandizip）

### 2.1 全格式兼容矩阵与纯 Rust 依赖策略

升级 workspace 归档依赖，保持默认构建 **零 C/C++ 编译门槛、全 MIT/Apache-2.0**：

| 格式家族 | 后缀支持 | 浏览/测试 | 解压 | 创建/就地编辑 | 加密支持 | 底层纯 Rust Crate（协议） |
| :--- | :--- | :---: | :---: | :---: | :---: | :--- |
| **ZIP** | `.zip`, `.zipx`, `.cbz`, `.jar`, `.apk`, `.epub`, `.whl` | ✅ | ✅ | ✅ | AES-256 / ZipCrypto | `zip` 升级至新版（`deflate`, `aes-crypto`, `time`）+ `encoding_rs`（MIT/Apache-2.0） |
| **7z** | `.7z`, `.cb7` | ✅ | ✅ | ✅ | AES-256 + **文件名加密** | `sevenz-rust2` 升级至新版（`compress`, `aes256`, `bzip2`, `deflate`）（Apache-2.0） |
| **TAR 复合归档** | `.tar`, `.tar.gz`/`.tgz`, `.tar.xz`/`.txz`, `.tar.zst`/`.tzst`, `.tar.bz2`/`.tbz2` | ✅ | ✅ | ✅（`.tar`/`.tgz`/`.txz` 全纯 Rust；`.tzst`/`.tbz2` 默认只读，可选纯 Rust 编码或 feature） | — | `tar`（MIT/Apache-2.0）+ `flate2` + **`lzma-rust2`**（Apache-2.0）+ **`ruzstd`**（MIT）+ **`bzip2-rs`**（MIT/Apache-2.0） |
| **单文件压缩流** | `.gz`, `.xz`, `.lzma`, `.zst`, `.bz2` | ✅ | ✅ | ✅（`.gz`/`.xz`） | — | 同上纯 Rust 流式编解码器 |
| **RAR / RAR5** | `.rar`, `.cbr`, `.part1.rar` | ✅ | ✅ | ❌（RAR 压缩为闭源专有算法） | 常规/RAR5 | **双轨零污染策略（见下方说明）** |
| **扩展只读容器（二期）** | `.iso`, `.cab`, `.wim`, `.msi` | 可选扩展 | 可选扩展 | ❌ | — | 纯 Rust 只读解析器或可选外置 `7z.dll` 插件探针 |

**RAR / RAR5 与冷门格式的双轨零污染策略**：
1. **默认纯 Rust 内置**：集成并封装纯 Rust MIT 库 **`rarchive`**（并行解析 RAR4/RAR5，零 C++ 依赖、零 UnRAR 专有条款污染），覆盖绝大多数日常 RAR 解压与浏览。
2. **可选外置增强后端（External Codec Bridge）**：针对加密固实 RAR5、特殊修复记录或 `.iso`/`.cab`/`.wim` 等高阶容器，在设置中提供「外部解码后端（自动探测系统已安装的 `7z.exe`/`7z.dll` 或用户手动指定路径）」；以隔离进程方式调用流式输出进度，既保证 **100% 极端格式兼容兜底**，又完全守住 NanoDock 主仓 MIT 纯 Rust 编译红线。

**魔数（Magic Bytes）+ 扩展名双层识别（`shell-archive/src/detect.rs`）**：
- 打开文件前优先读取前 512 字节文件头魔数（`PK\x03\x04`、`7z\xBC\xAF\x27\x1C`、`Rar!\x1A\x07\x00`/`\x01\x00`、`ustar`、`\x1F\x8B`、`\xFD7zXZ\x00`、`\x28\xB5\x2F\xFD`、`BZh`），即使下载的文件扩展名缺失或写错（如 `.zip` 误标 `.bin`），也能精准识别并正常打开。

### 2.2 六大杀手级核心特性

#### 1. 智能解压（Smart Extract —— Bandizip 灵魂体验）
针对“解压散落一桌面文件”和“套娃双层同名目录 `foo/foo/`”两大痛点，解压前先在内存中做一次零 I/O 目录头分析：
- 自动忽略系统冗余元条目：`__MACOSX/`、`.DS_Store`、`Thumbs.db`、`desktop.ini`；
- **规则 A（单根防套娃）**：若有效顶层条目仅有 **1 个目录** 或 **1 个文件** → 直接解压至目标父目录；
- **规则 B（多根防炸目录）**：若有效顶层条目 **≥ 2 个** → 自动新建与压缩包去后缀同名的子目录（如 `project.tar.gz` → `project/`，智能剥离双后缀 `.tar.gz`/`.tar.xz`/`.tar.zst`）；
- **规则 C（同名冲突策略）**：支持 `自动重命名 (2)` / `询问` / `覆盖全部` / `跳过已有` / `仅覆盖更旧文件`。

#### 2. 智能编码探测与实时无损切换（彻底消灭跨平台中文/日文乱码）
- 历史 Windows（GBK/CP936）、日本（Shift-JIS）、韩国（EUC-KR）、繁体（Big5）环境打包的旧 ZIP 未设置 UTF-8 Flag（Bit 11），极易出现“锟斤拷”乱码。
- **自动检测管线（`shell-archive/src/encoding.rs`）**：
  1. 检查 ZIP General Purpose Bit 11（UTF-8 标记）与 Info-ZIP Unicode Path Extra Field (`0x7075`)；
  2. 否则尝试严格 UTF-8 验证；
  3. 非 UTF-8 时，按全包所有原始字节名联合打分（结合当前系统区域偏好权重：`zh-CN` 优先 `GBK`、`zh-TW/HK` 优先 `Big5`、日文特征字节优先 `Shift-JIS`，依托 `encoding_rs`）；
- **顶栏实时一键切换**：在 NanoArchive 工具栏提供醒目的代码页下拉胶囊（`自动(GBK)` / `UTF-8` / `GBK (简体中文)` / `Big5 (繁体中文)` / `Shift-JIS (日文)` / `EUC-KR (韩文)` / `Windows-1252`），用户切换后**仅重解码内存中的 `raw_name_bytes` 并刷新虚拟列表（< 5ms，零重读磁盘）**，解压时严格按当前选定代码页落地文件名！

#### 3. 极速内存预览与“临时打开编辑回写”
- **包内 Quick Look（`Space` 键）**：对选中的图片、纯文本/源码、JSON/Markdown、甚至嵌套子压缩包，直接从流中解码至有界内存缓冲（默认上限 `16 MB`）交给 `shell-files/src/preview.rs` 渲染预览，**不写临时文件、零磁盘垃圾**。
- **双击打开 + 修改自动回写检测**：在 NanoArchive 中双击包内某文档（如 `notes.md` 或 `config.json`），自动解压至受控临时会话目录 `%TEMP%\NanoArchive\<session>\` 并用系统关联程序打开；后台 `notify = "8"` 监听该临时文件修改，一旦保存并关闭，窗口顶栏弹出柔和通知条「检测到 `notes.md` 已修改 · `[更新到压缩包]` `[忽略]`」，会话关闭自动彻底清理临时目录。

#### 4. 加密压缩与本机 DPAPI 密码管理器
- **创建加密**：ZIP 支持 AES-256（推荐）与旧版兼容 ZipCrypto；7z 支持 AES-256 及 **加密文件名（Encrypt File Names）**（不输密码连目录列表都不可见）。
- **常用密码管理器（对标 Bandizip 专业版最受欢迎功能）**：
  - 用户可在设置或解压弹窗勾选「记住此密码至本地密码本」；
  - 密码本使用 Windows 原生 **DPAPI（`CryptProtectData` / `CryptUnprotectData`）** 绑定当前 Windows 用户密钥加密存储于 `%APPDATA%\rune-mac-shell\archive-keyring.bin`，绝不明文落盘；
  - 打开或解压加密包时，若开启“自动尝试密码本”，优先静默验证常用密码（限速且仅校验首个小条目 Header，毫秒完成），命中直接打开，无需重复手敲！

#### 5. 分卷压缩（Split Volumes）与无感合并
- **创建分卷**：提供预设（`10 MB 邮件`、`100 MB`、`700 MB`、`4 GB (FAT32)`、`自定义 MB/GB`），输出标准 `.zip.001`/`.zip.002` 或 `.7z.001`/`.7z.002`（采用流式 `SplitWriter` 边压缩边切分，无需双倍磁盘临时空间）。
- **无感读取**：打开任意分卷（如 `.7z.001`、`.zip.001`、`.z01` + `.zip`、`.part1.rar`）时，自动扫描同目录齐套分卷并以 `MultiVolumeReader` 拼接为统一 `Read + Seek` 逻辑流；若缺失某一分卷（如缺少 `.003`），明确高亮提示缺失分卷文件名而非报晦涩 IO 错误。

#### 6. 完整性测试、压缩包转换与打包垃圾过滤
- **测试压缩包（Test Archive）**：全量流式解压至 `io::sink()` 并校验每个文件的 CRC32 / 认证标签，实时展示损坏文件清单与错误定位。
- **一键格式转换（Convert Archive）**：支持将选中旧压缩包（如批量 `.zip` / `.rar`）流式重压为高压缩率 `.7z` 或极速 `.tar.zst`（支持保留原包或转换成功后移入回收站）。
- **智能排除预设**：打包时一键开启「排除系统垃圾（`.DS_Store`、`Thumbs.db`、`desktop.ini`、`__MACOSX`）」与「排除开发构建缓存（`target/`、`node_modules/`、`.git/`、`__pycache__/`）」。

### 2.3 压缩包内就地编辑与安全防线（四重防护）

#### 1. 压缩包内就地编辑（In-Place Edit）
- 支持对 ZIP / 7z / TAR 执行：**添加文件/目录（支持直接拖入）**、**删除选中条目**、**就地重命名条目**、**新建包内目录**、**更新压缩包注释（ZIP Comment）**。
- **原子安全写回策略**：编辑时先生成同盘符临时文件 `<archive>.nanoarchive.tmp`（对 ZIP 未改动条目优先执行 **Raw Stream Copy 零重新解压重压**，速度极快），写入并刷盘校验完成后再原子 `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` 替换原包，杜绝中途取消或断电导致原压缩包损坏。

#### 2. 四重安全防线（`crates/shell-archive/src/security.rs`）
1. **Zip Slip / 路径遍历与 ADS 防护**：沿用并增强现有 `sanitize_archive_rel_path`，拦截 `..`、绝对路径、盘符前缀、UNC 路径、NUL 字节、Windows 保留设备名（`CON`/`PRN`/`AUX`/`NUL`/`COM1`）与冒号 ADS 注入。
2. **Zip Bomb（压缩炸弹）熔断告警**：解析目录头后预检总解压体积与压缩比；当总解压大小 > `10 GB` 且平均压缩比 > `100:1`，或超过目标盘 `GetDiskFreeSpaceExW` 剩余空间时，自动暂停并弹出 Liquid Glass 安全警示 Sheet 由用户确认或中止。
3. **符号链接（Symlink）逃逸拦截**：TAR / ZIP 中的软链接目标指向解压根目录之外时，默认跳过并在结果摘要中标明安全拦截数量。
4. **Windows MOTW（Mark of the Web）安全继承**：若压缩包本身带有 `Zone.Identifier` 备用数据流（说明来自浏览器下载），支持按偏好将安全区标记继承给解压出的可执行脚本/二进制文件（`.exe`/`.bat`/`.ps1`/`.msi`），守护系统安全。

### 2.4 批量任务调度器与流式管线设计

- **统一任务引擎（`crates/shell-archive/src/ops/queue.rs`）**：
  - 每个任务拥有独立 `TaskId`、`CancelToken`、`PauseFlag`（基于 `Condvar` 原子暂停，不忙等）、实时指标快照（当前文件名、已完成字节/总字节、已完成条目/总条目、瞬时速度 MB/s、平滑 ETA）；
  - 支持**串行模式**（机械硬盘/大压缩包防 I/O 抖动，默认）与**有界并行模式**（NVMe SSD 批量处理大量小压缩包，上限 ≤ 3）；
  - 进度回调按 `50ms` 节流推送至 UI，严防高频进度事件打爆主线程重绘。

---

## 三、独立管理页面与 Liquid Glass UI 设计

### 3.1 主界面（独立 NanoArchive 管理窗口）布局蓝图

延续 NanoDock 标志性的悬浮液态玻璃（Liquid Glass）视觉规范，针对压缩管理高频操作优化信息密度与直达性：

```text
┌──────────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  │  project-release.7z  [7Z · AES-256]      │ [+ 新建] [⚡ 任务(1)]  [◧] ⚙ │ ← 36pt 标签/窗头栏 (多包自动展开 Tab)
│────────┴──────────────────────────────────────────┴──────────────────────────────│
│  [ ⬇ 智能解压 ▾ ]  [ + 添加 ] [ 🗑 删除 ] [ ✓ 测试 ] [ 👁 预览 ] │ [ 🌐 GBK ▾ ] [Q 搜索包内] │ ← 46pt Liquid Glass 主工具栏
├──────────────────────┬───────────────────────────────────────────────────────────┤
│ 内部目录树            │ 名称                │ 原始大小 │ 压缩后 │ 压缩率  │ 修改日期 ▾ │ ← 28pt Sticky 表头
│                      ├─────────────────────┴──────────┴────────┴────────┴───────────┤
│  ▾ 📦 project-rel…   │  📁 src             │    --    │   --   │   --   │ 2026/12/16 │
│    ▸ 📁 src          │ ╭──────────────────────────────────────────────────────────╮ │
│    ▸ 📁 assets       │ │ 🔒 [ico] main.rs   │  42.6 KB │ 11.2 KB│ ▓▓░ 74%│ 2026/12/16 │ │ ← r=8pt Accent 选中胶囊
│    ▸ 📁 docs         │ ╰──────────────────────────────────────────────────────────╯ │
│                      │    [ico] README.md  │   9.8 KB │  3.4 KB│ ▓▓░ 65%│ 2026/12/15 │
│ ──────────────────── │    [ico] banner.png │   1.8 MB │  1.7 MB│ ░   5% │ 2026/12/12 │
│ 快速筛选              │  ...                                                         │
│  ● 全部 (1,284)      │                                                              │
│  📄 文档 (42)        │                                                              │
│  🖼 图片 (190)       │                                                              │
│  🔒 加密项 (1,284)   │                                                              │
├──────────────────────┴──────────────────────────────────────────────────────────────┤
│ 📦 project-release.7z ▸ src ▸  │ 已选 1 项 (42.6 KB) │ 共 1,284 项 · 128 MB → 31 MB (75.8%) │ ← 28pt 底部面包屑与统计栏
└─────────────────────────────────────────────────────────────────────────────────────┘
```

**细节设计亮点**：
- **压缩率微进度条**：在列表“压缩率”列绘制极简的 `28×4pt` 圆角微条，直观区分高压缩文本（蓝色/绿色）与已压缩媒体（浅灰）。
- **单键效率操作**：`Ctrl+E` 智能解压、`Space` 内存 Quick Look、`F2` 包内重命名、`Delete` 包内删除、`Ctrl+T` 完整性测试、`Ctrl+F` 聚焦包内实时过滤。
- **拖拽即交互**：外部文件直接拖进列表区域弹出半透明玻璃提示「松手添加至当前目录 `src/`」；列表选中项直接拖往桌面/NanoFiles/微信等外部窗口（通过 OLE 延迟渲染或按需流式解压拖出）。

### 3.2 空启动工作台首页（Archive Hub）与最近历史

当用户直接从 Dock、快捷键（`Alt+A`）或开始菜单启动 **NanoArchive**（未带具体文件路径）时，不呈现冰冷的空白表格，而是展示优雅的 **Archive Hub 管理主页**：

```text
┌──────────────────────────────────────────────────────────────────────────────────┐
│ ● ● ●         NanoArchive                           [ + 新建压缩包 ] [ ⚙ 关联与设置 ] │
├──────────────────────┬───────────────────────────────────────────────────────────┤
│  🏠 工作台            │   ╭───────────────────────────────────────────────────╮  │
│  🕘 最近打开          │   │           📦 拖放文件到此处打包，或拖放压缩包打开      │  │
│  ⚡ 任务队列 (0)      │   │        [ 打开压缩包 ]     [ 批量智能解压 ]            │  │
│  🔄 格式转换          │   ╰───────────────────────────────────────────────────╯  │
│  🔑 密码本            │                                                          │
│  🔗 系统格式关联      │   最近打开                                     [清除历史] │
│                      │   ┌────────────────────┐ ┌────────────────────┐          │
│                      │   │ 📦 release.7z      │ │ 📦 assets_gbk.zip  │          │
│                      │   │ 128 MB · 75% · 刚刚│ │ 46 MB · GBK · 昨天  │          │
│                      │   └────────────────────┘ └────────────────────┘          │
│                      │   快捷动作：[ 批量转换格式 ]  [ 校验压缩包 ]  [ 关联状态: 已关联 12 种 ] │
└──────────────────────┴───────────────────────────────────────────────────────────┘
```

- **左侧管理导航**把「工作台 / 最近打开 / 任务队列 / 批量格式转换 / DPAPI 密码本 / 系统格式关联状态」汇聚为完整的**独立管理页面**，所有高级配置项点击后同步映射到 NanoDock 统一设置页，做到“**操作集中管理、偏好统一存储**”。

### 3.3 「新建/添加到压缩包」向导与悬浮任务进度卡

1. **新建/添加到压缩包向导**（既可在 NanoArchive 内触发，也可由 NanoFiles / Windows 右键「添加到压缩包…」直接唤起）：
   - **格式大卡片**：`ZIP`（通用最快）、`7z`（最高压缩率 + 文件名加密）、`TAR.ZST`（开发极速）、`TAR.GZ`（跨平台服务器）；
   - **直观滑块**：`MacSlider` 5 档压缩级别（存储 / 极速 / 标准 / 较高 / 极限），下方实时显示预估内存与线程策略；
   - **安全与分卷折叠区**：密码输入（带显示/强度指示）+「加密文件名（仅 7z）」开关 + 分卷大小下拉 +「排除系统垃圾与构建缓存」开关 +「打包后将源文件移入回收站」开关。
2. **悬浮任务进度卡（Silent Operation HUD）**：
   - 当用户通过 Windows 右键或 NanoFiles 触发「智能解压到此处 / 一键压缩为 .zip」时，**不弹出庞大的主管理窗口**，而是在屏幕右下角/父窗口居中弹出 `420×136pt` 紧凑 Liquid Glass 进度浮窗：显示文件名、平滑进度条、速度 MB/s、剩余时间、暂停/取消按钮；完成后显示成功微动效与「打开目标文件夹」快捷按钮（或按偏好自动消失）。

### 3.4 `macos-kit` 组件复用、图标体系与三态视觉规范

| 界面区域 | 复用的 `macos-kit` / NanoDock 组件 | 定制要点 |
| :--- | :--- | :--- |
| **窗口容器与材质** | `MacWindowChrome`、`ShadowElevation::WindowActive/Inactive`、`shell-compositor` `HostBackdrop` | 严格剥离 `WS_EX_LAYERED`（Gate 17），严禁调用 `apply_bento_card_border`（Gate 16） |
| **侧边栏与内部目录树** | `MacSidebar`（自动跟随全局 `preferences.tiled_sidebar`）、`MacOutlineView` | 左侧包内目录树支持 `15pt/级` 弹簧展开；当压缩包为扁平结构无子目录时自动折叠侧栏留出更大列表空间 |
| **顶部悬浮玻璃工具栏** | `MacToolbar`、`MacToolbarGroup`、`mac_toolbar_glass_button`、`MacToolbarPullDown`、`MacToolbarSearch` | `[智能解压 ▾]` 作为主按钮（Accent 胶囊强调），下拉提供：解压到当前目录 / 解压到指定目录 / 仅解压选中项 |
| **虚拟文件列表** | 复用 NanoFiles 既有的 `MacTable` 虚拟视口切片、`TableSelectionModel`、`TableColumnResizeState`、`shell-ui/src/files/entry_icon.rs` + `RNICON01` 图标缓存 | 10 万条目超大压缩包仅渲染可视区 ±10 行，滚动 60/120fps，图标按扩展名零延迟复用 |
| **弹窗与覆盖层** | `DualPlaneOverlayHost`、`MacMenu`、`MacPopover`、`MacAlertSheet`、`MacTooltip`、`MacSlider`、`MacSwitch`、`MacGroupedForm` | 密码弹窗、Zip Bomb 警示、冲突覆盖确认、测试报告均统一采用原生 Liquid Glass Sheet |
| **图标体系** | 复用 `macos-kit/src/icons.rs`：`ARCHIVE_BOX`、`FOLDER`、`DOC`、`TRASH`、`EYE`、`SEARCH`、`GEAR`、`PLUS`、`LOCK`、`CHECKMARK_CIRCLE`、`LIST_SORT_{ASC,DESC}`；按同规范新增约 6 个 `16×16` SF 矢量（`ARCHIVE_EXTRACT`、`ARCHIVE_COMPRESS`、`GLOBE_CODEPAGE`、`SHIELD_CHECK`、`SPLIT_VOLUMES`、`KEY_VAULT`） | 应用专属高辨识度程序化图标（供窗口、Dock 及 Windows 文件关联 `.ico`）在 `shell-win32/src/icons/` 与 `packaging/windows/assets/` 统一生成（分别区分 ZIP 蓝 / 7z 紫 / RAR 琥珀 / TAR 青的精致 macOS 风格文件角标图标） |
| **三态规范** | `MacTheme { dark, dpi_scale, reduce_transparency, .. }` | 所有新建页面与浮窗在交付前均用 `--snap` 核验 **Light / Dark / Reduce Transparency** 三态 |

---

## 四、与 NanoFiles 的深度双向配合方案

### 4.1 底层引擎彻底合流

- 将现有 [crates/shell-files/src/archive/](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-files/src/archive/mod.rs) 全部演进迁入 `crates/shell-archive`；
- `crates/shell-files/Cargo.toml` 移除直接依赖 `zip`、`tar`、`flate2`、`sevenz-rust2`，改为单一依赖 `shell-archive = { workspace = true }`；
- `shell-files` 仅保留轻薄适配器 `archive_bridge.rs`（将 `shell-archive::ArchiveListing` 转换为 `DirSnapshot`，保留 `ArchiveUri` 虚拟路径浏览能力），彻底消除两套实现与状态分裂。

### 4.2 五大无缝协同交互场景

| 协同场景 | 交互体验设计 | 技术通道 |
| :--- | :--- | :--- |
| **1. NanoFiles 内压缩包透明浏览 + 顶部无缝升维** | 在 NanoFiles 中双击压缩包时，按偏好决定：① **虚拟目录模式**（直接在当前标签页像文件夹一样展开浏览，顶栏下方自动出现 `32pt` 柔和玻璃条：「压缩包浏览模式 · `[智能解压]` `[用 NanoArchive 完整打开]` `[编码: GBK ▾]`」）；② **NanoArchive 独立窗口模式**（直接拉起 NanoArchive 管理页）。 | `shell-app/src/files_window/` 与 `archive_window/` 共享内存已解析的 `Arc<ArchiveIndex>`，切换窗口零重复解析！ |
| **2. NanoFiles 右键菜单深度整合** | 选中普通文件/多选目录 → 原生分组「NanoArchive」：`压缩为 "<名称>.zip"`、`压缩为 "<名称>.7z"`、`添加到压缩包…`；选中压缩包 → `智能解压到此处`、`解压到 "<名称>\"`、`解压到当前文件夹`、`用 NanoArchive 打开`、`测试完整性`。 | 直接复用 `shell-ui/src/files/context_menu.rs` 的自绘高频右键菜单，零第三方 Shell 扩展延迟或崩溃风险 |
| **3. 左侧「暂存架（Drop Shelf）」一键打包** | 用户跨多个目录/标签页将零散文件拖入 NanoFiles 左侧暂存架后，点击暂存架底部的「打包暂存文件」，直接呼出 NanoArchive「新建压缩包」向导并预填充全部暂存路径（支持选择“扁平打包”或“保留相对目录”）。 | `shell-files::shelf::ShelfSession` 直接向 `archive_window::open_compress_wizard(paths)` 传参 |
| **4. 双向 Quick Look 共享** | ① 在 NanoArchive 选中包内文件按 `Space` → 流式解压到内存缓冲交给 `shell-files/src/preview.rs` 渲染高清预览；② 在 NanoFiles 选中压缩包按 `Space` → 展示升级版归档预览卡片（含格式、加密状态、压缩率环、前 30 项目录树与一键“智能解压”按钮）。 | 共用 `shell-files::preview` 解码器与 `shell-ui` Quick Look 浮窗组件 |
| **5. 跨窗口零冗余直拖（Direct Stream Drag）** | ① 从 NanoArchive 拖出选中文件直接落到 NanoFiles 窗口/面包屑/暂存架 → 通过应用内拖拽通道直接流式解压到目标路径（免去写 `%TEMP%` 再拷贝的双倍 I/O！）；② 从 NanoFiles 拖入文件到 NanoArchive 窗口 → 触发就地追加写入并自动刷新两窗视图。 | 进程内直连 `InternalArchiveDragPayload`，拖出到外部第三方应用时自动降级为标准 OLE `CF_HDROP` |

---

## 五、Windows 系统格式关联、右键菜单与第三方应用互通

### 5.1 合规 Per-User 文件关联注册表架构（兼容 Windows 10/11）

严格沿用 NanoDock 既有的 [shell-win32/src/folder_handler/association.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-win32/src/folder_handler/association.rs) 安全用户级模式，**全程操作 `HKCU\Software\Classes`，无需管理员权限即可生效，且绝不非法篡改微软受保护的 `UserChoice` Hash**：

1. **多格式专属 ProgId（带区分度高分辨率图标）**
   在 `HKCU\Software\Classes\` 下为支持的格式注册清晰 ProgId（如 `NanoDock.Archive.zip`、`NanoDock.Archive.7z`、`NanoDock.Archive.rar`、`NanoDock.Archive.tar`、`NanoDock.Archive.gz`、`NanoDock.Archive.xz`、`NanoDock.Archive.zst`、`NanoDock.Archive.bz2`）：
   ```reg
   [HKCU\Software\Classes\NanoDock.Archive.zip]
   @="ZIP 压缩归档 (NanoArchive)"
   "FriendlyTypeName"="ZIP 压缩归档"

   [HKCU\Software\Classes\NanoDock.Archive.zip\DefaultIcon]
   @="<app>\icons\archive-zip.ico,0"

   [HKCU\Software\Classes\NanoDock.Archive.zip\shell\open]
   "FriendlyAppName"="NanoArchive (NanoDock)"

   [HKCU\Software\Classes\NanoDock.Archive.zip\shell\open\command]
   @="\"<app>\NanoDock.exe\" --archive-open \"%1\""
   ```

2. **无侵略性接入“打开方式”与 Windows 默认应用中心**
   - 在每个支持扩展名的 `HKCU\Software\Classes\.<ext>\OpenWithProgids` 中写入 `"NanoDock.Archive.<ext>"=""`：任何第三方应用（Chrome/Edge 下载栏、微信/QQ 接收文件、资源管理器“打开方式”）都能立即可见 **NanoArchive**；
   - 注册正式应用能力表，让 Windows 10/11「设置 → 应用 → 默认应用」完整识别 NanoArchive：
     ```reg
     [HKCU\Software\NanoDock\NanoArchive\Capabilities]
     "ApplicationName"="NanoArchive (NanoDock)"
     "ApplicationDescription"="纯 Rust 原生高速压缩与归档管理器"

     [HKCU\Software\NanoDock\NanoArchive\Capabilities\FileAssociations]
     ".zip"="NanoDock.Archive.zip"
     ".7z"="NanoDock.Archive.7z"
     ".rar"="NanoDock.Archive.rar"
     ".tar"="NanoDock.Archive.tar"
     ".tgz"="NanoDock.Archive.gz"
     ".gz"="NanoDock.Archive.gz"
     ".xz"="NanoDock.Archive.xz"
     ".txz"="NanoDock.Archive.xz"
     ".zst"="NanoDock.Archive.zst"
     ".tzst"="NanoDock.Archive.zst"
     ".bz2"="NanoDock.Archive.bz2"
     ".tbz2"="NanoDock.Archive.bz2"

     [HKCU\Software\RegisteredApplications]
     "NanoArchive"="Software\\NanoDock\\NanoArchive\\Capabilities"
     ```
   - **一键设为默认应用（符合微软安全规范）**：
     - 当该扩展名尚无用户锁定 `UserChoice` 时，同步更新用户级默认 ProgId 并调用 `SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, ...)` 即刻生效；
     - 当 Windows 10/11 已通过系统保护锁死 `UserChoice` 时，**严禁破解或覆盖 Hash**，而是直接通过 `ShellExecuteW("ms-settings:defaultapps?registeredAppUser=NanoArchive")` 精准跳转至 Windows 默认应用的 **NanoArchive 专属页面**，引导用户一键勾选全部或单个格式！

### 5.2 Windows 资源管理器级联右键菜单设计

为了在第三方文件管理器和 Windows 原生资源管理器中同样拥有 Bandizip 级顺手体验，采用**零 DLL 注入崩溃风险的静态注册表级联菜单（默认启用，用户可一键开关）**：

- **对任意文件与文件夹**（`HKCU\Software\Classes\*\shell\NanoArchive` & `Directory\shell\NanoArchive`）：
  - `MUIVerb = "NanoArchive"`、`Icon = "<app>\NanoDock.exe,0"`、`ExtendedSubCommandsKey = "NanoDock.Archive.CompressMenu"`
  - 子项：
    1. `压缩为 ZIP` → `"<app>\NanoDock.exe" --archive-quick-zip "%1"`
    2. `压缩为 7z` → `"<app>\NanoDock.exe" --archive-quick-7z "%1"`
    3. `添加到压缩包…` → `"<app>\NanoDock.exe" --archive-compress-ui "%1"`
- **对已识别压缩包**（挂在 `NanoDock.Archive.*\shell\NanoArchive` 与可选 `SystemFileAssociations\.<ext>\shell\NanoArchive`）：
  - 子项：
    1. `智能解压到此处` → `"<app>\NanoDock.exe" --archive-extract-smart "%1"`
    2. `解压到当前文件夹` → `"<app>\NanoDock.exe" --archive-extract-here "%1"`
    3. `解压到同名文件夹` → `"<app>\NanoDock.exe" --archive-extract-folder "%1"`
    4. `用 NanoArchive 打开` → `"<app>\NanoDock.exe" --archive-open "%1"`
    5. `测试压缩包完整性` → `"<app>\NanoDock.exe" --archive-test "%1"`
- **多选文件合并防并发风暴**：Windows 静态右键多选 N 个文件时会并行拉起 N 个短进程；NanoDock 的单实例命名管道接收器内置 **`120ms` 多选聚合窗口（Batch Debounce）**，将同一毫秒批次的多个 `--archive-compress-ui "%1"` 自动合并为一次批量打包请求！
- **Windows 11 一级右键菜单（二期可选扩展）**：Windows 11 静态注册表项默认折叠在「显示更多选项」中；二期可按需增加极简独立 `archive-shell-ext-dll`（仿 `tray-tap-dll` 隔离发布 + Sparse MSIX Identity 注册 `IExplorerCommand`），该 DLL 仅把选中路径列表通过 Named Pipe 转发给 `NanoDock.exe`，零业务逻辑驻留 `explorer.exe`。

### 5.3 标准化 CLI 协议、单实例转发与“独立轻量启动模式”

在 [crates/shell-app/src/cli.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-app/src/cli.rs) 与 [startup.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-app/src/main/startup.rs) 中扩展标准化归档命令行协议，同时服务**GUI 双击/右键**与**第三方脚本/自动化调用**：

| 命令参数 | 行为与交互模式 | 适用场景 |
| :--- | :--- | :--- |
| `--archive-open <path>` | 在 NanoArchive 独立管理窗口中打开（若已开窗口则新增标签页并前置聚焦） | 浏览器下载完成点击、Explorer 双击、微信/QQ 打开 |
| `--archive-hub` | 打开 NanoArchive 工作台首页 | 快捷方式、第三方启动器 |
| `--archive-extract-smart <path> [--to <dir>]` | 执行智能解压并弹出紧凑悬浮进度卡（完成后按偏好自动打开目录） | 右键“智能解压”、快捷拖拽 |
| `--archive-extract-here <path>` / `--archive-extract-folder <path>` | 解压至同级目录或强制新建同名子目录 | 右键菜单 |
| `--archive-quick-zip <paths...>` / `--archive-quick-7z <paths...>` | 按默认压缩预设静默打包并弹悬浮进度卡 | 右键一键压缩 |
| `--archive-compress-ui <paths...>` | 打开「新建压缩包」向导并预填入路径列表 | 右键“添加到压缩包…” |
| `--archive-test <path>` | 校验完整性并弹出测试报告 Sheet | 右键“测试压缩包” |
| `--archive-cli <extract\|compress\|list\|test> ... [--json]` | **纯无头命令行模式**（复用 `should_attach_parent_console` 附加父终端，零 GPU/窗口初始化，直接返回标准退出码与可选 JSON 输出） | PowerShell 脚本、CI、Total Commander、IDE 插件调用 |
| `--restore-archive-assoc` | 卸载并恢复全部 Per-User 压缩格式关联与右键菜单，退出 | 故障恢复与安装器卸载钩子 |

**关键架构亮点 —— 双运行模式（Seamless Host vs Standalone Tool Mode）**：
1. **NanoDock 主桌面壳正在运行**：短进程通过单实例 IPC（扩展现有 `folder_handler::dispatch_helper` / Named Pipe）把归档命令毫秒转发给常驻 `shell-app.exe`，短进程 `< 20ms` 即刻退出，复用已有 GPU 设备与窗口池秒开 NanoArchive！
2. **NanoDock 主桌面壳未运行**：当用户在仅使用 Windows 原生任务栏时双击了一个 `.zip` 文件，`NanoDock.exe --archive-open foo.zip` 自动进入 **Standalone Tool Mode（独立工具模式）**——跳过 `ExplorerGuard`、跳过隐藏任务栏、跳过 Dock/MenuBar/AppBar/WPN 接管，**仅初始化 Rune 窗口宿主运行 NanoArchive**，关闭最后一个 NanoArchive 窗口后干净退出进程！确保任何第三方场景都能毫无心理负担地将 NanoArchive 设为系统默认压缩软件。

### 5.4 备份回滚与卸载清理机制

- **注册前快照**：首次写入 `HKCU\Software\Classes` 时，自动记录原有值至 `%APPDATA%\rune-mac-shell\archive-assoc-backup.json`；
- **三重清理保障**：
  1. 设置页 / Archive Hub 关联页提供一键「取消全部关联并恢复原状」；
  2. `NanoDock.exe --restore-desktop` 与 `--restore-archive-assoc` 均支持命令行无损清理；
  3. [NanoDock.iss](file:///C:/Users/18190/orca/projects/NanoDock/packaging/windows/NanoDock.iss) 的 `[UninstallRun]` 自动执行 `NanoDock.exe --restore-archive-assoc`，卸载后注册表零残留。

---

## 六、设置页面融合、快捷键与安装包集成

### 6.1 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 中新增 `#[serde(default)] pub archive: NanoArchivePreferences`（保持旧版 `settings.json` 100% 向后兼容）：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoArchivePreferences {
    // 常规与解压行为
    pub enabled: bool,                    // 启用内置 NanoArchive 总开关（默认 true）
    pub smart_extract_default: bool,      // 默认启用智能解压（防炸目录 / 防套娃，默认 true）
    pub open_dest_after_extract: bool,    // 解压完成后自动打开目标文件夹（默认 true）
    pub open_dest_in_nanofiles: bool,     // 打开目标文件夹优先使用 NanoFiles（默认 true）
    pub default_conflict_policy: u32,     // 0=询问, 1=自动重命名, 2=覆盖, 3=跳过
    pub default_codepage: u32,            // 0=自动探测, 1=UTF-8, 2=GBK, 3=Big5, 4=Shift-JIS, 5=EUC-KR
    pub inherit_motw_zone: bool,          // 解压可执行文件继承 MOTW 安全区标记（默认 true）
    pub zip_bomb_guard: bool,             // 启用压缩炸弹与异常压缩比拦截（默认 true）

    // 压缩预设
    pub default_create_format: u32,       // 0=ZIP, 1=7z, 2=TAR.ZST, 3=TAR.GZ
    pub default_compress_level: u32,      // 0..=4（存储 / 极速 / 标准 / 较高 / 极限，默认 2=标准）
    pub zip_use_aes256: bool,             // ZIP 加密优先使用 AES-256（默认 true）
    pub sevenz_encrypt_headers: bool,     // 7z 加密时默认勾选加密文件名（默认 true）
    pub exclude_os_junk_files: bool,      // 打包自动排除 .DS_Store / Thumbs.db / __MACOSX（默认 true）
    pub exclude_dev_build_dirs: bool,     // 打包排除 target / node_modules / .git（默认 false）

    // 密码本、界面与 NanoFiles 联动
    pub auto_try_saved_passwords: bool,   // 解压加密包自动尝试 DPAPI 本地密码本（默认 true）
    pub show_tree_sidebar: bool,          // 独立窗口默认显示左侧包内目录树（默认 true）
    pub nanofiles_double_click_mode: u32, // 0=NanoFiles 虚拟浏览, 1=用 NanoArchive 独立窗口打开
    pub max_parallel_tasks: u32,          // 批量任务并发度（1..=3，默认 1 保护磁盘 I/O）

    // 系统关联与外部解码
    pub register_file_associations: bool, // 注册 Per-User 压缩格式关联（OpenWithProgids + 默认应用）
    pub register_explorer_menu: bool,     // 注册 Windows 资源管理器级联右键菜单（默认 false，引导勾选）
    pub associated_extensions: Vec<String>, // 已启用的关联扩展名清单
    pub external_7z_path: Option<String>, // 可选外置 7z.exe 路径（用于极端加密 RAR5 / ISO / CAB / WIM 兜底）
}
```

### 6.2 设置窗口独立分组接入（零独立设置窗口）

遵守 [settings_window.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-ui/src/settings_window.rs#L31-L66) 原有 `0..=24` 索引稳定约束，在 `NanoSearch`（`25..=26`）之后顺序追加独立页面与设置组 **`NanoArchive`**（实际落地顺序以先合并的模块按序编号并冻结常量，确保永不漂移）：

- **新增页面常量**：
  - `PAGE_ARCHIVE_GENERAL`（**常规与预设**）—— 启用开关、智能解压、完成后打开目标（联动 NanoFiles）、默认冲突策略、默认代码页、压缩默认格式与压缩等级、AES-256 与加密文件名、垃圾文件排除、Zip Bomb 防护与 MOTW 继承、DPAPI 密码本管理与清空。
  - `PAGE_ARCHIVE_ASSOCIATION`（**格式关联与系统集成**）—— NanoFiles 双击模式切换、Per-User 系统格式关联总开关与各后缀勾选矩阵、一键打开 Windows「默认应用」页、Windows 资源管理器级联右键菜单开关、外置 `7z.exe` 兜底探针状态、一键恢复原系统关联按钮。
- **四语同步与设置搜索**：同步接入 `shell-ui/src/i18n/{zh_cn,zh_tw,zh_hk,en_us}.rs` 与 `shell-ui/src/settings_search.rs`；同时延续模块化拆分（将新页面控件构造放至 `shell-ui/src/settings_pages/archive.rs`）确保严格满足 `size_budget.rs`。

### 6.3 快捷键、径向菜单与 `NanoDock.iss` 集成

- **快捷键与径向菜单**（[shortcuts.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-win32/src/dock_store/shortcuts.rs)）：
  - 新增 `ShortcutAction::OpenArchive`（默认 `Alt+A`）与 `RADIAL_BUILTIN_ARCHIVE = "builtin:archive"`。
- **安装包增强**（[packaging/windows/NanoDock.iss](file:///C:/Users/18190/orca/projects/NanoDock/packaging/windows/NanoDock.iss)）：
  - 打包格式专属多色 `.ico` 文件至 `{app}\icons\`（供系统关联不同压缩格式直观区分图标）；
  - `[Tasks]` 新增可选勾选项 `archiveassoc`（「将 NanoArchive 注册为压缩文件处理程序（可选）」，默认不强行勾选，尊重用户选择）；
  - `[UninstallRun]` 挂载 `NanoDock.exe --restore-archive-assoc` 确保卸载干净零残留。

---

## 七、分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每个 Stage 完成后全绿通过 `cargo gc clippy -p <crate> --tests -- -D warnings`、`cargo gc test -p <crate>`、`cargo gc test -p shell-app --test architecture_lints`，改公开签名加跑 `cargo gc check --workspace`。

### Stage 0：依赖升级与契约冻结
- **目标**：冻结 `crates/shell-archive` 公共 Trait / Model 契约与 CLI 参数规范；评估并锁定纯 Rust 依赖版本（升级 `zip` 与 `sevenz-rust2`，引入 `encoding_rs`、`lzma-rust2`、`ruzstd`、`bzip2-rs`、`rarchive`），确认无 C/C++ 工具链需求、无 GPL/AGPL 传递依赖。
- **交付物**：`openspec/changes/nanoarchive-integration/` 规格文档与单文件行数预算表。

### Stage 1：共享纯 Rust 归档核心引擎（`crates/shell-archive`）
- **目标**：构建完整、高并发、可独立测试的核心引擎（所有文件 ≤ 450 行，模块根 ≤ 150 行且无 `fn`/`impl`）。
- **子模块**：
  - `model.rs`：`ArchiveFormat`、`ArchiveEntry`、`ArchiveStats`、`Codepage`、`ExtractPlan`、`CompressSpec`、`TaskSnapshot`、`TestReport`；
  - `detect.rs`：魔数 + 扩展名双探测与分卷识别；
  - `encoding.rs`：`encoding_rs` 多代码页联合打分与零重读重解码；
  - `security.rs`：Zip Slip、Zip Bomb、Symlink 逃逸与 Windows MOTW ADS 继承；
  - `codecs/`：`zip_codec.rs`（含 Raw Stream Copy 就地编辑）、`sevenz_codec.rs`（含 AES-256 + 文件名加密）、`tar_codec.rs`（`.tar`/`.gz`/`.xz`/`.zst`/`.bz2`）、`rar_codec.rs`（`rarchive` + 可选外部探针接口）；
  - `smart_extract.rs`：垃圾元文件过滤与防套娃/防炸目录决策树；
  - `split.rs`：流式 `SplitWriter` 与 `MultiVolumeReader`；
  - `crypto/`：`dpapi_vault.rs`（Windows DPAPI 加密密码本）；
  - `ops/`：`queue.rs`、`extract.rs`、`compress.rs`、`edit.rs`、`test_archive.rs`、`convert.rs`。
- **验证**：GBK/Shift-JIS/UTF-8 编码探测单测、智能解压 6 种顶层结构单测、Zip Slip/Zip Bomb/Symlink 攻防单测、ZIP/7z AES-256 读写与就地增删改回写单测、分卷切分合并与缺卷报错单测。

### Stage 2：`shell-files` 引擎合流与底层无缝对接
- **目标**：让 `shell-files` 切换至 `crates/shell-archive`，无回归通过全部既有 `shell-files` 单测。
- **任务**：
  - 移除 `shell-files/src/archive/{zip_io,sevenz_io,tar_io,dispatch}.rs`，通过轻薄 `archive_bridge.rs` 对接 `shell-archive`；
  - 升级 NanoFiles 虚拟归档浏览支持 `.tar.xz` / `.tar.zst` / `.tar.bz2` / `.rar` 与自动 GBK 防乱码；
  - 升级 NanoFiles 归档 Quick Look 预览卡片。

### Stage 3：Windows 系统格式关联、右键菜单与 CLI 协议（`shell-archive/src/win_assoc/` + `shell-app/src/cli.rs`）
- **目标**：打通 Per-User 格式关联、级联右键、单实例多选合并转发、无头 CLI 与 **Standalone Tool Mode**。
- **任务**：
  - `shell-archive/src/win_assoc/`：`progid.rs`、`capabilities.rs`、`context_menu.rs`、`backup.rs`（备份/恢复 + `SHChangeNotify`）；
  - `shell-app/src/cli.rs` & `main/startup.rs`：解析 `--archive-*` 参数；主壳运行时单实例 Named Pipe 转发（带 `120ms` 多选合并）；主壳未运行时进入 **Standalone Tool Mode**（不碰任务栏与 Dock）；无头 `--archive-cli` 零 GPU 直接执行。
- **验证**：临时注册表隔离测试（备份/注册/完整还原幂等性）、CLI 参数解析与多选聚合单测、无头 `--archive-cli list --json` 集成测试。

### Stage 4：独立管理页面与 Liquid Glass UI（`crates/shell-ui/src/archive/` & `macos-kit`）
- **目标**：在 `#![forbid(unsafe_code)]` 下完整构建独立 NanoArchive 窗口、Archive Hub 工作台、新建压缩向导与悬浮进度卡。
- **子模块**：
  - `macos-kit/src/icons.rs`：新增 ~6 个压缩专属 SF 矢量；
  - `shell-ui/src/archive/`：`model.rs`、`state.rs`、`view.rs`、`hub.rs`、`toolbar.rs`、`tree_sidebar.rs`、`entry_table.rs`、`bottom_bar.rs`、`compress_wizard.rs`、`progress_hud.rs`、`dialogs.rs`、`tests.rs`。
- **验证**：`shell-ui` 单元测试 + `--snap` 离线核验主窗口、Archive Hub、新建压缩向导、悬浮进度卡在 **Light / Dark / Reduce Transparency** 三态下的视觉质量。

### Stage 5：宿主窗口、NanoFiles 双向联动与设置页融合（`shell-app` + `shell-win32` + `shell-ui`）
- **目标**：完成全部交互闭环与生态联动。
- **任务**：
  - `shell-app/src/archive_window/`：多窗口/多标签惰性宿主、临时打开文件 `notify` 修改回写监听、与 `files_window` 的直拖直解和 Quick Look 共享、与 `shell-files` 暂存架一键打包对接；
  - `shell-win32` + `shell-ui` + `shell-app/src/settings_window/`：落地 `NanoArchivePreferences`、`NanoArchive` 设置组、快捷键 `Alt+A` 与四语 i18n；
  - `packaging/windows/NanoDock.iss`：打包多色归档 `.ico` 资产、可选关联任务与卸载清理钩子。

### Stage 6：大包压测、跨应用联调与全量门禁
- **验收标准**：
  - 10 万文件 ZIP/7z 打开首屏出图 `< 150ms`，切换代码页重绘 `< 10ms`，滚动 60/120fps；
  - 连续打开/关闭 50 个压缩包与临时编辑会话零句柄、显存与 `%TEMP%` 残留；
  - 从 Chrome/Edge 下载栏、Windows 资源管理器双击 `.zip`/`.7z`/`.rar` 及右键多选打包，在 NanoDock 运行态和未运行态（Standalone Tool Mode）均丝滑秒开；
  - 通过全量 `clippy`、`test`、`architecture_lints`、`check --workspace` 与 `--snap` 三态验收。

---

## 八、性能 SLA 与潜在风险预案

### 8.1 量化性能 SLA

| 指标 | 目标值 | 保障机制 |
| :--- | :--- | :--- |
| **10 万条目 ZIP/7z 打开首屏** | `≤ 150 ms` | 流式读取中央目录头 + 惰性目录树按需聚合 + 虚拟视口仅渲染 ±10 行 |
| **工具栏代码页切换刷新** | `≤ 10 ms` | 内存保存 `raw_name_bytes`，切换仅原地重解码不重读磁盘 |
| **ZIP 局部删改回写速度** | 接近磁盘顺序拷贝速度 | 未改动条目采用 Raw Compressed Stream Copy，零解压再重压 |
| **Standalone 模式双击冷启动** | `≤ 250 ms` | 跳过 Dock/AppBar/ExplorerGuard/WPN/托盘初始化，仅起单窗 |
| **空闲资源开销** | CPU `0.0%` / GPU `0 fps` | 窗口关闭立即销毁 wgpu 表面、临时解压会话与监听句柄 |

### 8.2 潜在风险点与规避预案

| 风险类别 | 具体风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **Windows 10/11 `UserChoice` Hash 保护（高）** | 直接覆写 `Explorer\FileExts\.<ext>\UserChoice` 会因 Hash 校验失败被系统重置，且极易触发杀毒软件拦截。 | **严禁触碰 `UserChoice`**；严格采用微软官方 `OpenWithProgids` + `Capabilities\FileAssociations` + `RegisteredApplications`，并一键唤起 `ms-settings:defaultapps?registeredAppUser=NanoArchive` 引导用户安全确认。 |
| **静态右键多选触发多进程风暴（高）** | 在资源管理器选中 20 个文件点静态右键项，Windows 会同时启动 20 个 `NanoDock.exe` 实例。 | 单实例 IPC 接收端实现 `120ms` 滑动窗口批聚合，短进程传递参数后 `< 20ms` 退出，合并为单个压缩向导/批量任务。 |
| **加密固实 RAR5 兼容性（中）** | 纯 Rust `rarchive` 处于高速演进期，面对高版本加密固实 RAR5 或恢复记录可能存在边界格式不支持。 | 明确错误提示并提供“外置 `7z.exe` 兜底解码探针”（仅调用用户系统已有工具，零污染主仓库构建与 MIT 协议）。 |
| **ZIP/7z 就地编辑大包中途失败毁包（高）** | 直接覆盖原文件一旦磁盘满或用户点击取消会导致用户原始归档彻底损坏。 | 强制同盘符 `.nanoarchive.tmp` 临时文件写入 + 结束校验 + `MoveFileExW` 原子替换；取消或报错只删临时文件，原归档 100% 完好。 |
| **包内双击编辑文件残留 `%TEMP%`（中）** | 频繁双击预览办公文档可能导致临时目录堆积甚至敏感加密文件残留明文。 | 所有临时文件放入带 PID 会话标记的子目录，窗口关闭及下次启动自检自动彻底擦除；加密包临时解压目录退出时自动清理。 |
| **主壳未运行时双击压缩包误隐藏任务栏（高）** | `NanoDock.exe` 默认作为桌面壳启动会隐藏系统任务栏，若关联后直接启动会打扰仅想解压的用户。 | 在 `main/startup.rs` 最早阶段识别 `--archive-*` 参数，未检测到运行中主壳时严格进入 **Standalone Tool Mode**，零触碰桌面壳与任务栏。 |
| **特大固实 7z 预览单个末尾文件慢（中）** | 固实 7z 读取靠后文件必须顺序解压整个固实块，若同步阻塞 UI 会导致卡死。 | 所有包内预览解码均在可取消后台线程执行，超过 `150ms` 自动显示平滑玻璃加载指示与取消按钮，UI 线程严格零阻塞。 |
| **OLE 跨进程拖出阻塞事件循环（中）** | 将压缩包内文件拖出到第三方应用时，Win32 `DoDragDrop` 为同步模态循环且需先解压落地。 | 拖出前按文件总大小决定：小文件（≤ 20MB）异步极速预解至会话临时目录后在 `winit` 安全外层触发 `DoDragDrop`；超大文件采用标准 `IDataObject` 延迟渲染（`IStream`）或在落点触发异步进度浮窗，绝不卡死主循环。 |

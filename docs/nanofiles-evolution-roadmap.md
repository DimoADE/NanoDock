# NanoFiles 全量优化与演进清单（参考 Arke 架构对标）

> **目标定位**：将 NanoFiles 从“桌面壳附属轻量文件浏览器”演进为 **极高性能、功能完善、故障隔离的 Rust 原生 Windows 文件资源管理器**，在保留 NanoDock Liquid Glass 视觉体系与套内生态协同（NanoSearch / NanoArchive / NanoIsland）的同时，全面补齐大目录性能、高速 I/O、深度搜索、多格式预览与系统健壮性。
>
> **合规与复用原则**：
> 1. **开源协议红线**：Arke 为 `AGPL-3.0-only`，NanoDock 为 `GPL-3.0-only`；本清单**仅借鉴系统架构、Win32 API 选型与算法思想，严禁拷贝任何 Arke 源码**。
> 2. **充分复用 NanoDock 已有底座**：源码核查证实 NanoDock 兄弟 crate 已沉淀大量高价值基础设施——如 `shell-search` 已内置 Everything 风格 DSL AST/拼音/正则/SoA 索引与 `nanosearch-svc` 提权服务、`shell-archive` 已内置原子原地编辑与任务队列、`shell-win32` 已内置 `SharedD3d11Device` 与 `WindowsCredentialVault`（DPAPI 凭据库）。本清单优先打通复用，避免重复造轮子。
> 3. **严格遵守仓库架构护栏**：继续满足 `cargo gc test -p shell-app --test architecture_lints`（UI 层零 `unsafe`/零 `windows*`、150 行生产函数上限、静止 0 fps 纪律、无 `unwrap` 策略）。

---

## 总览：优先级定义与四大模块条目分布

| 优先级 | 定义与阶段目标 | 文件系统与协议 (`FS`) | 搜索与索引 (`SR`) | 文件操作与工具 (`OP`) | 预览与 Quick Look (`QL`) | 合计 |
| --- | --- | :---: | :---: | :---: | :---: | :---: |
| **P0（止血与高 ROI 提速）** | 修复已知缺陷、打通套内现成能力、消除最明显的性能与体验瓶颈 | 4 项 | 3 项 | 5 项 | 4 项 | **16 项** |
| **P1（核心完善与极速引擎）** | 构建句柄直读流水线、极速并发 I/O、全文搜索、现代文档预览与核心稳定性隔离 | 5 项 | 4 项 | 6 项 | 5 项 | **20 项** |
| **P2（进阶扩展与完全体）** | 远端协议 VFS、零外调 VCS/标签、进程隔离 GPU 媒体播放与深度极客工具 | 4 项 | 3 项 | 4 项 | 4 项 | **15 项** |
| **总计** | — | **13 项** | **10 项** | **15 项** | **13 项** | **51 项** |

---

## 模块一：文件系统与协议（FS）

> **当前源码基线**：`rune-mac-shell/crates/shell-files/src/fs_listing/win32_enum.rs`（`FindFirstFileExW` 全量收齐后单线程排序）、`watcher.rs`（单 `notify` 线程）、`win_shell/network.rs`（SMB 发现与列举）、`win_shell/volumes.rs`（卷与云盘目录识别）、`archive/bridge.rs`（只读归档虚拟浏览）。

### P0（止血与高 ROI 提速）

- **`FS-P0-01` 大目录分批渐进式流式上屏（Progressive Listing）**
  - **现状痛点**：`shell-files/src/service/engine.rs` 等 `enumerate_raw_dir_stream` 扫完整目录并完成排序后才一次性发射 `DirSnapshot`，10 万级目录首帧白屏/卡滞感明显。
  - **参考思路**：枚举阶段每隔 `N` 条（如首批 256~512 条，后续按时间片 40ms/每 4,096 条）发送增量批次事件，UI 先渲染可见视口再在后台完成最终排序；结合 `generation` 门控随时丢弃过期批次。
  - **落地路径**：扩展 `shell-files/src/service/events.rs` 的 `FilesEvent` 增加 `DirSnapshotChunk { generation, is_final, entries }`；Host 侧首批直接刷出列表，收到 `is_final` 时替换排序完成态。
  - **验收指标**：10 万文件目录首次出内容（TTFP）`< 80 ms`，切目录取消延迟 `< 10 ms`。

- **`FS-P0-02` 全链路超长路径（>260 字符 `\\?\`）规范化防护**
  - **现状痛点**：`win32_enum.rs` 与 `ops/transfer.rs` 虽在展示层能剥离 `\\?\`，但在底层 Win32 调用前未主动补齐扩展前缀，深层 `node_modules` 或多级中文目录易报 `ERROR_PATH_NOT_FOUND`。
  - **参考思路**：统一在底层 Win32 I/O 适配入口提供 `to_extended_win32_path(&Path)`（本地盘符超长或含尾部空格/点自动转 `\\?\X:\...`，UNC 转 `\\?\UNC\server\share\...`），UI 与剪贴板展示时再统一反规范化。
  - **落地路径**：复用并扩展 `shell-win32/src/foundation/path_guard.rs` 或在 `shell-files/src/model/location.rs` 提供统一转换原语，覆盖枚举、打开、复制、删除、重命名。
  - **验收指标**：350+ 字符路径及尾随点/空格文件名均可正常浏览、复制、重命名与删除。

- **`FS-P0-03` 离线 SMB/网络共享快速探活与断连防护（防假死）**
  - **现状痛点**：访问离线 `\\server\share` 或睡眠唤醒后失效的映射盘时，Win32 枚举与 `sta_worker.rs` 阻塞在 SMB 20~45 秒超时期，易拖慢导航与侧边栏卷刷新。
  - **参考思路**：维护轻量级“不可达主机短期缓存 + TCP 445 快速探活（短超时如 600~1000ms）”与独立网络工作线程隔离，避免离线共享占满 4 线程通用 `FilesEngine` 池，离线立即给出可读错误 banner + 重试按钮。
  - **落地路径**：在 `shell-files/src/win_shell/network.rs` 引入 `NetProbeCache`；`service/engine.rs` 将网络路径枚举路由至独立低并发网络 worker 槽，避免阻塞本地盘导航。
  - **验收指标**：访问离线 UNC 路径 `<= 1.2 s` 返回明确离线提示，同时切换本地标签页零卡顿。

- **`FS-P0-04` 云盘在线占位符防误水合（Cloud Placeholder Safety）**
  - **现状痛点**：`volumes.rs` 仅识别云目录根，`win32_enum.rs` 与 `preview.rs` 未识别 `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` / `FILE_ATTRIBUTE_RECALL_ON_OPEN` / `FILE_ATTRIBUTE_OFFLINE`，打开图片头探测、文本嗅探或缩略图读取时可能**静默触发 OneDrive 自动下载数百 MB 云端文件**。
  - **参考思路**：在 `FileEntry` 增加 `cloud_state: CloudFileState`（`Local` / `OnlineOnly` / `Pinned` / `Syncing`），枚举阶段直接从 Win32 属性位标记在线占位符；预览头探测、缩略图读取、内容嗅探、目录算大小遇到 `OnlineOnly` 严禁 `File::open` 读取内容，仅走不触发水合的元数据/Shell 缩略图路径。
  - **落地路径**：更新 `shell-files/src/model/entries.rs`、`win32_enum.rs`、`preview.rs`、`feat-files/src/host/events.rs`，并在 UI 文件图标角标展示云朵/已同步徽章。
  - **验收指标**：浏览含数百个 OneDrive 纯在线大视频/图片的目录，零意外触发下载。

### P1（核心完善与极速引擎）

- **`FS-P1-01` 本地盘句柄直读 + 读取/解析流水线（`GetFileInformationByHandleEx`）**
  - **现状痛点**：`FindFirstFileExW` + `FindNextFileW` 在几十万~百万级目录仍存在逐项系统调用与内部锁开销；且排序为单线程无缓存。
  - **参考思路**：对本地盘符路径采用 `CreateFileW(FILE_FLAG_BACKUP_SEMANTICS)` + `GetFileInformationByHandleEx(FileFullDirectoryRestartInfo / FileFullDirectoryInfo)` 每次 64 KiB 批量读取数百项；超过阈值块数后拉起 1~2 个转换线程把原始 UTF-16 缓冲与磁盘读取流水线重叠，保持原序输出；网络盘保留 `FindFirstFileExW(LARGE_FETCH)`；大目录排序接入自适应阈值切换并行排序或按本机实测耗时决策退后台。
  - **落地路径**：在 `shell-files/src/fs_listing/` 新增 `win32_handle_enum.rs`，保留 `win32_enum.rs` 供 UNC 与回退路径复用。
  - **验收指标**：50 万~100 万文件目录完整列举耗时相比当前提速 **2x–4x**，内存峰值可控。

- **`FS-P1-02` 本地/网络隔离的自研 IOCP 文件监听（`ReadDirectoryChangesExW`）**
  - **现状痛点**：`watcher.rs` 依赖通用 `notify` 单线程，无法区分本地/网络监听，且收到事件后往往需要整目录重列或二次 `stat`；部分 NAS 驱动事件风暴或卡顿会阻塞本地目录监听。
  - **参考思路**：拆分本地与网络两个 IOCP 监听循环；Windows 10 1709+ 优先使用 `ReadDirectoryChangesExW(ReadDirectoryNotifyExtendedInformation)` 直接随变更事件拿到大小/时间戳/属性免二次 `stat`（对不兼容卷自动按卷降级普通 `ReadDirectoryChangesW`）；对单文件增删改做**增量补丁更新 `DirSnapshot`** 而非整目录重扫，仅缓冲区溢出时触发 `Rescan`。
  - **落地路径**：在 `shell-files/src/watcher/` 下拆出 Windows 原生 IOCP 后端，保留现有防抖/最大等待上限策略与测试套件。
  - **验收指标**：大目录下新建/重命名单个文件实现毫秒级局部行更新，零整表闪烁；网络盘断连不影响本地目录实时监听。

- **`FS-P1-03` 归档虚拟文件系统全面读写与加密打通（复用 `shell-archive`）**
  - **现状痛点**：NanoFiles 穿透浏览归档目前为完全只读（`is_readonly = true`），也不支持在窗口内解锁加密归档或直接拖拽增删归档内文件；而兄弟 crate `shell-archive/src/ops/edit.rs` **已经完整实现了原子原地编辑 `run_edit`、加密 `crypto`、分卷 `volumes` 与测试完整性**！
  - **参考思路**：打通 `shell-files/src/archive/bridge.rs` 与 `shell-archive` 的 `edit_archive_in_place` / `crypto` / `volumes` 能力：支持加密包密码解锁弹窗与会话级密码记忆、压缩包内删除/重命名/拖入新增文件（原子临时文件替换）、识别 `.zip.001`/`.7z.001` 分卷、解压时保留 MOTW（`Zone.Identifier`）安全标记。
  - **落地路径**：扩展 `shell-files/src/archive/bridge.rs`、`feat-files/src/ui/dialogs.rs`（新增密码输入弹窗）及 `host/workspace.rs`（允许向可写归档路径拖入文件）。
  - **验收指标**：用户在 NanoFiles 中打开加密 ZIP/7z 可直接输入密码浏览，拖入/删除/重命名 ZIP 内条目原子生效且不损坏未修改条目。

- **`FS-P1-04` 云盘深度元数据识别（`cldapi.dll` 集成）与符号链接目标完整展示**
  - **现状痛点**：当前无法准确区分 OneDrive/Dropbox/iCloud 的同步状态（同步中/已固定/仅联机/异常），且符号链接/Junction/快捷方式仅标 `FileKind::Symlink`，无法在详情列与属性预览中查看真实目标路径，也不支持右键创建符号链接/硬链接。
  - **参考思路**：动态加载 `cldapi.dll`（`CfGetSyncRootInfoByPath` / `CfGetPlaceholderInfo` 配合 `FILE_FLAG_OPEN_REPARSE_POINT`）统一适配所有 Windows Cloud Files 提供商；在枚举或惰性元数据层解析 `FSCTL_GET_REPARSE_POINT` 获取符号链接/Junction 目标，提供“打开链接目标位置”与“创建符号链接/快捷方式”。
  - **落地路径**：`shell-files/src/win_shell/cloud.rs` + `shell-files/src/model/entries.rs`（增加 `link_target: Option<String>`）+ UI 列表/检查器展示。
  - **验收指标**：OneDrive/iCloud 等同步目录准确显示同步状态徽章；悬停或检查器直接显示 symlink/junction 真实指向。

- **`FS-P1-05` 统一虚拟文件系统路由抽象（VFS Trait 分层）+ WSL 专项优化**
  - **现状痛点**：当前 `service/engine.rs` 通过 `match BrowseLocation` 分支硬编码本地、归档与网络，难以扩展远端协议与便携设备；同时 `\\wsl$\` / `\\wsl.localhost\` 缺少识别与侧边栏入口，且易触发 Shell/符号链接异常。
  - **参考思路**：在 `shell-files` 引入统一的 `VfsBackend` / `SiteKind::{Local, Network, Wsl, Archive, Remote, Portable}` 路由层，确保所有非本地路径绝不误传给本机 `Win32 Shell`/`IFileOperation`（并配架构 lint 守护）；识别 WSL 发行版加入侧边栏 `Locations`，对 WSL 路径强制走自研流式 I/O 并保留大小写敏感与尾部点文件名。
  - **落地路径**：新建 `shell-files/src/vfs/` 模块，重构 `BrowseLocation` 路由与 `volumes.rs` WSL 发行版发现（读取 `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`）。
  - **验收指标**：侧边栏直接可见已安装 WSL 发行版并流畅浏览/复制；VFS 路由单测覆盖 100% 路径隔离不泄漏至 OS Shell。

### P2（进阶扩展与完全体）

- **`FS-P2-01` 内置远端协议文件系统（SFTP / WebDAV / FTP）**
  - **现状痛点**：源码完全不支持任何远端文件协议，开发者/NAS 用户必须切换 WinSCP/FileZilla。
  - **参考思路**：基于 `FS-P1-05` 的 `VfsBackend`，在 `shell-files/src/remote/` 提供多协议接入：
    - **WebDAV**：复用 `ureq`（workspace 已有）支持 HTTPS PROPFIND/GET/PUT/MKCOL/MOVE/DELETE 与跨主机重定向剔除凭据；
    - **FTP**：纯 Rust RFC 959 被动模式 EPSV/PASV（默认拒绝非 loopback 明文除非显式放行，强制忽略服务端通告 IP 防反弹，MLSD + Unix/DOS LIST 解析）；
    - **SFTP**：支持基于系统 OpenSSH / 协议栈或按需接入纯 Rust 传输层，支持连接配置与 `known_hosts` 指纹校验；
    - **凭据安全**：直接复用 `shell-win32/src/foundation/credentials.rs`（Windows 凭据管理器 + DPAPI + 内存零化）。
  - **落地路径**：`shell-files/src/remote/` + `feat-files/src/ui/sidebar.rs`（`Network` 下支持添加/管理服务器连接）。
  - **验收指标**：可像本地标签一样浏览/拖放上传下载/Quick Look 预览远端 WebDAV / FTP / SFTP 目录，密码加密存系统凭据库。

- **`FS-P2-02` MTP 便携设备（手机/相机）独立宿主浏览**
  - **现状痛点**：插上 Android/iPhone 无法在 NanoFiles 中浏览照片与文件。
  - **参考思路**：使用 Windows WPD COM（`IPortableDeviceManager` / `IPortableDevice`）浏览、读取缩略图与复制；通过独立隔离宿主（Job Object + 超时击杀与通道重启）运行，防止厂商 MTP 驱动假死拖垮 NanoDock 主进程。
  - **落地路径**：`shell-files/src/portable/` + 侧边栏 `Locations` 自动发现并挂载 `mtp://` 虚拟位置。
  - **验收指标**：手机插拔自动出现在侧边栏，流畅浏览相册与拷出文件，热拔出或驱动假死绝不卡死 NanoFiles。

- **`FS-P2-03` 零外部命令的 Git / SVN 版本状态徽章**
  - **现状痛点**：开发者查看项目目录时无法直观看到修改/新增/忽略状态。
  - **参考思路**：**严禁 spawn `git.exe`/`svn.exe`**（防止恶意仓库 `.git/config` 触发任意代码执行，且拒绝 UNC 路径上的 `.git` 防 NTLM 凭据泄露），纯 Rust 解析 `.git/index` + `HEAD` + `.gitignore` 与 `.svn/wc.db` 计算文件状态，后台自适应退避节流（读取耗时越长、刷新间隔越宽），监听 `.git` 目录变更自动刷新。
  - **落地路径**：新建 `shell-files/src/vcs/`；UI 列表行与侧边栏目录展示轻量状态点/徽章，设置项默认可选开启。
  - **验收指标**：万级文件 Git 仓库滚动零卡顿，打开任意不受信任目录零外部进程调用与网络泄密。

- **`FS-P2-04` 跨平台文件颜色标签系统（NTFS ADS 持久化 + 侧边栏筛选）**
  - **现状痛点**：用户只有目录收藏，缺乏 macOS Finder 风格的跨目录文件颜色标签（红/橙/黄/绿/蓝/紫/灰）。
  - **参考思路**：采用本地 JSONL 追加日志 + 内存 $O(1)$ 索引 + Windows NTFS/ReFS 备用数据流（`:nanofiles.tags`，写后用 `SetFileInformationByHandle` 恢复原始修改时间，且自动避开云盘同步目录防反复触发同步）双写，支持右键/拖拽贴标签、悬停标签高亮文件、侧边栏点击标签聚合浏览。
  - **落地路径**：新建 `shell-files/src/tags/`，在 `feat-files/src/ui/sidebar.rs` 新增 macOS Finder 风格 `Tags` 分区。
  - **验收指标**：支持跨目录按颜色标签秒级聚合筛选文件，本地移动/重命名后标签不丢失。

---

## 模块二：搜索与索引（SR）

> **当前源码基线**：`shell-files/src/fs_listing/search.rs` 仅支持当前目录内大小写不敏感子串与 `*`/`?` 通配符（上限 2,000 项）；兄弟 crate `shell-search` 与 `nanosearch-svc` **已经完整实现**了 NTFS/ReFS MFT+USN 三级实时索引、SoA 紧凑内存表、Everything 风格 AST 查询解析器（`AND`/`OR`/`NOT`/括号/引号/日期/大小/深度/正则/类别）、拼音首字母与 Frecency 排序，仅因 L2 契约过薄尚未释放给 NanoFiles。

### P0（止血与高 ROI 提速）

- **`SR-P0-01` 全面打通 `shell-search` 现有高级查询语法、拼音与正则至 NanoFiles 搜索框**
- **`SR-P0-02` 窗口内「当前目录 / 全盘实时搜索」一键切换与搜索范围栏**
- **`SR-P0-03` 接入 Type-Ahead 键入即定位 + 列表键盘导航闭环**

### P1（核心完善与极速引擎）

- **`SR-P1-01` 文件内容全文搜索（SIMD 流式文本 + Office OOXML + PDF）**
- **`SR-P1-02` 可视化搜索过滤 Token 胶囊与增量流式搜索结果**
- **`SR-P1-03` 模糊匹配引擎（Nucleo/Fuzzy）+ 去重名称位掩码剪枝升级**
- **`SR-P1-04` 索引零拷贝 `mmap` 持久化快照与全盘搜索响应优化**

### P2（进阶扩展与完全体）

- **`SR-P2-01` 基于内存索引的目录树大小秒级聚合（Zero-Disk-Scan Folder Sizes）**
- **`SR-P2-02` 标签页内搜索会话持久化与“保存的智能搜索（Smart Folders）”**
- **`SR-P2-03` 压缩包与远端目录的搜索统一与快速命令面板（Location/Command Palette）**

---

## 模块三：文件操作与工具（OP）

> **当前源码基线**：`shell-files/src/ops/transfer.rs`（单线程 256 KiB 缓冲流式拷贝 + `.tmp` 原子提交）、`ops/undo.rs`（100 步撤销栈）、`ops/batch_rename.rs`（两阶段互换与回滚）、`win_shell/sta_worker.rs`（进程内单 STA 线程）。

### P0（止血与高 ROI 提速）

- **`OP-P0-01` 修复 `measure_single` 循环符号链接/Junction 死循环高危漏洞**
- **`OP-P0-02` 补齐文件操作错误提示通路与冲突“应用到全部”**
- **`OP-P0-03` 传输引擎升级：实时速率、ETA、暂停/恢复与任务栏进度**
- **`OP-P0-04` 全面释放 `batch_rename.rs` 已有后端能力至 UI**
- **`OP-P0-05` 加固 `StaShellWorker`（超时、崩溃自愈与消息泵）**

### P1（核心完善与极速引擎）

- **`OP-P1-01` 磁盘感知的极速并发复制引擎（SSD 并行 + `CopyFile2` + SMB 压缩 + ReFS COW）**
- **`OP-P1-02` 自适应调速并发永久删除引擎（防栈溢出与杀软拖垮）**
- **`OP-P1-03` $O(1)$ 文件夹级极速回收站与回收站撤销支持**
- **`OP-P1-04` 文件占用进程精准提示（Restart Manager）与就地 UAC 局部提权续传**
- **`OP-P1-05` 并行 ZIP 解压与高吞吐归档任务队列整合**
- **`OP-P1-06` 第三方 Shell 扩展（`IContextMenu` / 缩略图）独立子进程故障隔离**

### P2（进阶扩展与完全体）

- **`OP-P2-01` 自绘现代化属性窗口 + 流式多线程哈希校验（SHA-256 / BLAKE3 / MD5）**
- **`OP-P2-02` 复制后逐字节校验与双窗格文件夹差异比对**
- **`OP-P2-03` 自定义外部命令、右键菜单排序/钉选与 DropShelf ↔ NanoIsland 双向融合**
- **`OP-P2-04` 目录所有权/权限接管辅助与文件操作自动撤销历史持久化**

---

## 模块四：预览与 Quick Look（QL）

> **当前源码基线**：`shell-files/src/preview.rs`（图片头探测 + WIC ≤32MB/960px + 64 KiB 无高亮纯文本 + 归档 Top 30 + 目录统计，无 PDF/Office/音视频）、`feat-files/src/ui/quick_look.rs`（无缩放平移/无上下切换）、`feat-files/src/host/events.rs`（缩略图仅预取前 64 项，与虚拟滚动脱节）。

### P0（止血与高 ROI 提速）

- **`QL-P0-01` 缩略图加载与虚拟滚动视口联动 + 优先级调度**
- **`QL-P0-02` 补齐右侧 Inspector 检查器开关 + 打通真多级 Columns 预览列**
- **`QL-P0-03` Quick Look 交互体验补全（方向键切文件、图片缩放/平移、复制内容）**
- **`QL-P0-04` 离散缩略图分级 + JPEG DCT 降采样加速**

### P1（核心完善与极速引擎）

- **`QL-P1-01` 代码语法高亮、行号、大文本流式分块预览与 Markdown 渲染**
- **`QL-P1-02` Windows 原生 PDF 虚拟化逐页预览**
- **`QL-P1-03` 纯 Rust Office（`.docx` / `.xlsx` / `.pptx`）文档预览**
- **`QL-P1-04` 矢量 SVG 安全高清预览 + 相机 RAW / 设计稿（PSD/AI）内嵌预览提取**
- **`QL-P1-05` 追加打包段磁盘缩略图缓存（抗杀软小文件风暴）**

### P2（进阶扩展与完全体）

- **`QL-P2-01` 独立进程 GPU 零拷贝视频与音频预览播放器**
- **`QL-P2-02` 相册瀑布流视图（Photos Wall）与时间线年份标尺**
- **`QL-P2-03` 十六进制（Hex）预览与压缩包内条目零落盘直接 Quick Look**
- **`QL-P2-04` 系统 Shell 缩略图扩展隔离加载（补齐视频封面/PSD/3D 等长尾格式）**

---

## 附录：跨模块协同底座护栏

| 级别 | 护栏项 | 关键源码落点 |
| --- | --- | --- |
| **P0** | Grid 框选从 $O(N)$ 改为 $O(1)$ 数学求交 + 补上边缘自动滚动 | `feat-files/src/ui/marquee.rs` |
| **P0** | 统一锁策略（迁移至无毒化 `parking_lot`）与引入更严格的 Clippy 门禁 | `shell-files` / `feat-files` |
| **P1** | Win11 Snap Layout（`HTMAXBUTTON`）+ List 列宽拖拽/自定义/分组 + 地址栏自动补全 | `shell-app/src/app/standalone.rs`, `feat-files/src/ui/{list_header,toolbar}.rs` |
| **P1** | 双栏分屏（Dual-Pane）与多标签体验完善（Pin、关闭恢复 `Ctrl+Shift+T`、拖出新窗） | `feat-files/src/ui/{state,tab_bar}.rs` |
| **P2** | AccessKit 无障碍闭环（暴露选中/展开态与虚拟层级）+ 统一设置页消除双轨割裂 | `feat-files/src/settings_view.rs`, `feat-files/src/ui/content_*.rs` |

---

## 推荐执行节奏

1. **Milestone 1（v0.4 · 极速可用与止血）**：落地全部 16 项 P0 + 附录 2 项 P0 护栏。
2. **Milestone 2（v0.5 · 硬核性能与全能日常）**：分批落地 20 项 P1。
3. **Milestone 3（v0.6 · 极客拓展与差异化完全体）**：按需落地 15 项 P2。

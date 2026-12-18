# NanoAppManager（纯 Rust 原生全能应用管理工具）详细实现方案

> **状态**：规划冻结阶段（暂不执行代码修改）。
> **目标**：以“**最好用的 Rust 原生 Windows 应用管理工具**”为目标，在 NanoDock 中打造“以应用为中心”的一体化应用生命周期控制中心 **NanoAppManager**。深度融合 **应用卸载与可回滚残余清理**（吸收 `RID-Uninstaller`、`purge` 与 `Bulk-Crap-Uninstaller` 精华）、**应用权限与隐私管理**、**应用数据与存储治理**、**全源自启动管理** 与 **应用级进程控制** 五大能力；高度复用 NanoDock 既有的 `shell-sysmon`（NanoMonitor）、`shell-files`（NanoFiles）、`shell-archive`（NanoArchive）与 `shell-search`（NanoSearch）引擎底座，前端 100% 采用 `Rune` + `macos-kit` Liquid Glass 设计体系。

---

## 目录

- [一、总体定位、架构与工程红线](#一总体定位架构与工程红线)
  - [1.1 产品愿景与四向生态协同](#11-产品愿景与四向生态协同)
  - [1.2 NanoDock 工程红线对齐（`architecture_lints`）](#12-nanodock-工程红线对齐architecture_lints)
  - [1.3 四层 Crate 职责拓扑与最小提权模型](#13-四层-crate-职责拓扑与最小提权模型)
- [二、核心底座：多源应用发现与统一“应用实体图谱”](#二核心底座多源应用发现与统一应用实体图谱)
  - [2.1 六大应用来源聚合与去重规则](#21-六大应用来源聚合与去重规则)
  - [2.2 统一 `AppRecord` 与全链路关联模型](#22-统一-apprecord-与全链路关联模型)
- [三、五大核心功能模块详细设计](#三五大核心功能模块详细设计)
  - [3.1 应用卸载与可回滚深度清理（Uninstaller & Leftover Cleaner）](#31-应用卸载与可回滚深度清理uninstaller--leftover-cleaner)
  - [3.2 应用权限与隐私管理（App Permissions & Firewall）](#32-应用权限与隐私管理app-permissions--firewall)
  - [3.3 应用数据与存储治理（App Data, Cache & Safe Migration）](#33-应用数据与存储治理app-data-cache--safe-migration)
  - [3.4 全源自启动与后台持久化管理（Startup & Persistence）](#34-全源自启动与后台持久化管理startup--persistence)
  - [3.5 应用级进程与资源管理（App-Centric Process Control）](#35-应用级进程与资源管理app-centric-process-control)
- [四、独立管理页面与 Liquid Glass UI 设计](#四独立管理页面与-liquid-glass-ui-设计)
  - [4.1 主界面（Master-Detail 应用全景工作台）布局蓝图](#41-主界面master-detail-应用全景工作台布局蓝图)
  - [4.2 五大全局视图页与卸载四步安全向导](#42-五大全局视图页与卸载四步安全向导)
  - [4.3 `macos-kit` 组件复用、图标管线与三态视觉规范](#43-macos-kit-组件复用图标管线与三态视觉规范)
- [五、设置页面融合、生态入口与打包集成](#五设置页面融合生态入口与打包集成)
  - [5.1 配置模型融合（`NanoAppManagerPreferences`）](#51-配置模型融合nanoappmanagerpreferences)
  - [5.2 设置窗口独立分组与生态入口联动](#52-设置窗口独立分组与生态入口联动)
- [六、分阶段可落地执行计划（Stage 0 – Stage 6）](#六分阶段可落地执行计划stage-0--stage-6)
- [七、性能 SLA、安全红线与潜在风险预案](#七性能-sla安全红线与潜在风险预案)

---

## 一、总体定位、架构与工程红线

### 1.1 产品愿景与四向生态协同

在 Windows 系统中，管理一个软件的能力被严重割裂在 6 个不同的角落：卸载在「控制面板 / 设置」、隐私权限在「Windows 隐私设置」、防火墙在「高级安全防火墙」、自启在「任务管理器 / 计划任务 / 服务」、数据散落在 5 个隐藏目录、进程又在「任务管理器」。

**NanoAppManager** 的核心理念是 **App-Centric（以应用实体为第一视角）**：点击任意一个应用，即可在一处直观查看并掌控它的**安装本体、散落数据、缓存体量、系统权限/联网状态、自启动项、实时进程树与一键彻底卸载**。同时避免任何重复造轮子，与 NanoDock 生态形成四向深度协同：

```text
                       ┌───────────────────────────────────────┐
                       │     NanoAppManager (shell-appmgr)     │
                       │  应用发现图谱 · 卸载清理 · 权限 · 数据  │
                       └───┬──────────┬──────────┬─────────┬───┘
                           │          │          │         │
          ┌────────────────▼──┐  ┌────▼─────┐ ┌──▼──────┐ ┌▼────────────────┐
          │   shell-sysmon    │  │shell-files│ │shell-   │ │ shell-search    │
          │  (NanoMonitor)    │  │(NanoFiles)│ │archive  │ │ (NanoSearch)    │
          ├───────────────────┤  ├───────────┤ ├─────────┤ ├─────────────────┤
          │• 进程树与实时资源  │  │• 定位安装 │ │• 应用配 │ │• 卸载后残余扫描 │
          │• 安全强杀/EcoQoS  │  │  /数据目录│ │  置数据 │ │  直走 NTFS 索引 │
          │• 启动项与服务底座  │  │• 打开隔离 │ │  一键打 │ │  <20ms 极速定位 │
          │• 句柄与端口查询    │  │  区目录   │ │  包备份 │ │  (可选加速)     │
          └───────────────────┘  └───────────┘ └─────────┘ └─────────────────┘
```

### 1.2 NanoDock 工程红线对齐（`architecture_lints`）

接入 NanoDock 必须 100% 满足 `cargo gc test -p shell-app --test architecture_lints` 全部自动校验：

- **Gate 1（`crate_deps.rs`）**：`shell-ui`、`macos-kit` 等纯 UI crate 严禁任何 `windows*` 依赖，保留 `#![forbid(unsafe_code)]`。
- **Gate 2（`crate_deps.rs`）**：严禁引入竞争性 UI/窗口框架，前端 100% 采用 vendored `Rune` + `macos-kit` + `macos-optical`。
- **Gate 13（`explorer_guard.rs`）——最高优先级红线**：
  1. **严禁在 `shell-win32/src/controls.rs` 之外出现 `TerminateProcess`**：NanoAppManager 中一切结束应用进程/卸载前强制结束占用进程操作，必须 100% 转发至 **`shell-sysmon::terminate_process_safe` / `terminate_tree_safe`**（底层统一走 `shell-win32::controls::terminate_pid_safely`，内置受保护系统进程白名单，永不误杀 `explorer.exe`、`dwm.exe` 及 NanoDock 自身）；
  2. **严禁扫描或引用 `CurrentVersion\Winlogon` 注册表键**：`explorer_guard.rs` 会静态扫描生产代码中的 `winlogon` 键路径，自启动扫描器与残余清理器必须**严格跳过 `Winlogon`**，绝不在源码中写入相关键路径。
- **Gate 15（`crate_deps.rs`）**：工作区内所有 `windows*` 依赖必须使用 `{ workspace = true }` 对齐 `0.62`；WinRT 特性（`Management_Deployment`、`ApplicationModel`）必须隔离在新增的 **`crates/shell-appmgr`** 中，**绝不写入 `shell-win32`**。
- **Gate 16–19（`ui_invariants.rs`）**：`apply_bento_card_border` 仅限控制中心；`HostBackdrop` 窗口剥离 `WS_EX_LAYERED`；WinRT/COM 调用遵循隔离原则（WinRT `PackageManager` 投递 MTA 线程，Shell `IFileOperation` 走独立 STA 线程，绝不混用）。
- **Size Budget（`size_budget.rs`）**：单生产文件严格 ≤ 1,000 行（目标 ≤ 450 行）；模块根文件 ≤ 200 行且不含 `fn`/`impl`；严禁 `#[allow(clippy::too_many_lines)]`。
- **MIT 协议纪律**：借鉴 `Buggo404/RID-Uninstaller`（MIT）、`bernaljeanp/purge`（Apache-2.0）、`Klocman/Bulk-Crap-Uninstaller`（Apache-2.0）的架构与评分规则，全部以纯 Rust 实现，零 GPL/AGPL 污染。

### 1.3 四层 Crate 职责拓扑与最小提权模型

| 层级 | 目标 Crate / 模块 | 依赖与约束 | 核心职责 |
| :--- | :--- | :--- | :--- |
| **1. 纯领域视图层** | `crates/shell-ui/src/app_manager/` | `#![forbid(unsafe_code)]`，零 `windows*` | `NanoAppManagerState`、Master-Detail 独立应用管理工作台、5 标签应用详情页、全局自启动/隐私/隔离区视图、四步卸载审阅向导、数据搬家弹窗、四语 i18n、设置页新分组 |
| **2. 设计系统层** | `crates/macos-kit/` | `#![forbid(unsafe_code)]`，零 `windows*` | 复用 `MacWindowChrome`、`MacSidebar`、`MacToolbarGroup`、`MacTable` 虚拟视口、`MacAlertSheet`、`MacPopover`、`MacSwitch`、`MacGroupedForm` 与 `shell-ui/src/charts` 分段占比条；按需在 `MacIcon` 补充少量权限/卸载专属 SF 矢量 |
| **3. 应用治理核心层（新增）** | `crates/shell-appmgr/` | 依赖 `shell-sysmon`、`shell-win32`、`windows* = { workspace = true }`（开启 WinRT `Management_Deployment`、TaskScheduler、Firewall、RestartManager） | `inventory/`（6 源应用发现与实体融合）、`uninstall/`（标准/静默/强制卸载 + Job Object 守候 + 两阶段置信度残余扫描 + 隔离区回滚）、`permissions/`（隐私能力 + AppX 声明 + 防火墙 + 兼容提权）、`data_mgr/`（目录测绘 + 安全清缓存 + 打包备份 + NTFS Junction 搬家）、`startup/`（全源启动项聚合 + 计划任务 + `StartupApproved` 同步）、`process_bridge/`（复用 `shell-sysmon` 的应用级进程聚合）、`elevated/`（按需短生命周期 UAC 助手协议） |
| **4. 宿主与生态集成层** | `crates/shell-app/src/appmgr_window/` | 复用 `shell-compositor`、`shell-files`、`shell-archive`、`shell-search` | 惰性独立窗口宿主、实时订阅 `shell-sysmon` 遥测快照（窗口未打开时零额外采样开销）、接入 Launchpad/Dock 应用右键菜单「管理与卸载」、Spotlight 快捷命令与全局快捷键 |

**最小提权原则（免管理员日常可用 + 按需精准提权）**：
- **默认免管理员（Standard User）即可完整使用**：全部应用发现、体积测绘、HKCU 卸载与清理、UWP/MSIX 应用卸载、查看全部权限与切换 HKCU 隐私开关、清空用户级缓存、应用数据备份、**NTFS Directory Junction 应用数据搬家**、管理 HKCU 自启动与用户计划任务、控制同权限进程。
- **按需短生命周期 UAC 提权（Elevated Action Helper）**：仅当执行需管理员权限的单次写操作（卸载 HKLM 系统软件、删除 `Program Files` 残余、修改 Windows 防火墙规则、修改 HKLM 自启/系统服务/系统计划任务）时，通过 `ShellExecuteExW("runas")` 拉起极简自验签任务指令 `NanoDock.exe --appmgr-elevated-op <ipc-token>`，执行完毕立即退出，**绝不要求 NanoDock 常驻管理员权限**！

---

## 二、核心底座：多源应用发现与统一“应用实体图谱”

### 2.1 六大应用来源聚合与去重规则

并行扫描 6 类来源并在内存中通过 `(ProductCode / PackageFamilyName / 规范化 InstallLocation / 规范化 DisplayName+Publisher)` 进行实体归并去重（避免同一软件在 Registry + Winget + MSI 中出现 3 条重复记录）：

| 来源 | 枚举方式 | 专属能力与标识 |
| :--- | :--- | :--- |
| **1. Win32 标准安装程序** | `windows-registry` 读取 `HKLM\...\Uninstall`（64位）、`WOW6432Node\...\Uninstall`（32位）、`HKCU\...\Uninstall` | 读取 `DisplayName`, `Publisher`, `DisplayVersion`, `InstallLocation`, `UninstallString`, `QuietUninstallString`, `DisplayIcon`, `EstimatedSize`, `InstallDate`, `WindowsInstaller`, `SystemComponent` |
| **2. MSI Windows Installer** | `MsiEnumProductsExW` / Installer 注册表 | 精准提取 `ProductCode` GUID 与已安装组件清单，支持 `msiexec /x {GUID}` 标准/静默卸载与残余组件追踪 |
| **3. Microsoft Store / MSIX / UWP** | WinRT `Windows::Management::Deployment::PackageManager::FindPackagesForUser`（运行于隔离 MTA 线程） | 获取 `PackageFamilyName`、`PackageFullName`、安装目录、应用图标资产、`AppxManifest.xml` 权限声明、支持原生 `RemovePackageAsync` 彻底卸载 |
| **4. 现代包管理器（只读识别）** | 读取 Winget 本地源/ARP 映射、Scoop `~/scoop/apps`、Chocolatey `lib/` | 标注来源徽章（`Winget` / `Scoop` / `Choco`）；卸载时优先提供“使用原包管理器卸载”选项以保持 CLI 状态一致 |
| **5. 游戏平台应用（可选展示）** | 解析 Steam `libraryfolders.vdf` + `appmanifest_*.acf`、Epic `Manifests/*.item` | 独立归类为「游戏」筛选标签，支持查看超大体积与定位数据目录 |
| **6. 绿色便携软件（可选识别）** | 关联 NanoDock Dock/启动器已收录但无卸载键的本地 `.exe` | 即便没有安装器，依然可集中管理它的**运行进程、防火墙断网、自启动与关联数据目录** |

### 2.2 统一 `AppRecord` 与全链路关联模型

```rust
pub struct AppRecord {
    pub id: AppId,                            // 稳定确定性哈希 ID
    pub kind: AppSourceKind,                  // Win32 | Msi | UwpMsix | Scoop | Steam | Portable
    pub display_name: String,
    pub publisher: String,
    pub version: String,
    pub install_date: Option<NaiveDate>,
    pub install_dir: Option<PathBuf>,
    pub primary_exe: Option<PathBuf>,
    pub icon_ref: AppIconRef,                 // 统一接入 shell-win32 RNICON01 图标缓存
    pub package_family_name: Option<String>,  // UWP/MSIX 专属
    pub product_code_guid: Option<String>,    // MSI 专属
    pub uninstall_cmd: Option<UninstallCommand>,
    pub installer_flavor: InstallerFlavor,    // Msi | Inno | Nsis | InstallShield | Wix | Squirrel | Unknown
    pub is_system_component: bool,            // 默认隐藏，支持高级开关查看并带强保护提示
    pub is_broken_entry: bool,                // 安装目录与卸载器均已失效的孤儿条目

    // ---- 动态聚合关联视图（按需刷新）----
    pub running_pids: Vec<u32>,               // 实时关联自 shell-sysmon
    pub startup_item_ids: Vec<StartupItemId>, // 关联自启动项/计划任务/服务
    pub data_footprint: Option<AppDataFootprint>, // 安装本体 + 数据 + 缓存精确体积
    pub permission_summary: AppPermissionSummary, // 敏感隐私使用态 + 防火墙拦截态
}
```

---

## 三、五大核心功能模块详细设计

### 3.1 应用卸载与可回滚深度清理（Uninstaller & Leftover Cleaner）

融合 **`Buggo404/RID-Uninstaller`（MIT）** 的“可解释匹配原因”、**`bernaljeanp/purge`（Apache-2.0）** 的“隔离区安全回滚”与 **`Klocman/Bulk-Crap-Uninstaller`（Apache-2.0）** 的“置信度评分 + 系统防误删白名单”：

1. **多模式卸载执行引擎（`shell-appmgr/src/uninstall/runner.rs`）**
   - **标准卸载**：调用原生 `UninstallString` / MSI `msiexec /x` / WinRT `PackageManager::RemovePackageAsync`。
   - **静默卸载 & 批量卸载**：优先读取 `QuietUninstallString`；未提供时根据 `InstallerFlavor` 自动拼装经过验证的静默参数（Inno `/VERYSILENT /NORESTART`、NSIS `/S`、MSI `/qn /norestart`），支持勾选多个应用串行队列一键批量卸载。
   - **Win32 Job Object 完整进程树追踪**：将启动的卸载进程绑定到 `JOBOBJECT`，持续等待**整个进程树所有子进程全部退出**（彻底解决部分软件卸载引导器先复制自身到 `%TEMP%` 立即退出、导致过早启动残余扫描的经典难题）。
   - **卸载前占用检测与安全解除**：启动卸载前调用 Win32 **Restart Manager API**（`RmStartSession` / `RmRegisterResources` / `RmGetList`）并联动 `shell-sysmon` 检测占用安装目录或 EXE 的活跃进程，弹出简洁列表让用户一键「优雅关闭」或经 `shell-sysmon::terminate_tree_safe` 安全释放。
   - **强制卸载（Force Removal） & 孤儿条目清理**：针对卸载程序已损坏/缺失或流氓软件，跳过原生卸载器，直接安全结束关联进程树 → 触发深度残余与注册表清理；对安装路径已不存在的孤儿条目支持一键移除失效 `Uninstall` 键。

2. **两阶段残余扫描 + 三档置信度评分引擎（`shell-appmgr/src/uninstall/leftovers.rs`）**
   - **阶段 1（卸载前指纹快照）**：记录 `DisplayName`、`Publisher`、`InstallLocation`、`UninstallKey`、`ProductCode`、`PrimaryExe`、`StartMenu` 快捷方式及 UWP `LocalState` 路径。
   - **阶段 2（卸载后精准扫描）**：
     - **文件扫描路径**：原 `InstallLocation` 残留、`%LOCALAPPDATA%`、`%APPDATA%`、`%LOCALAPPDATA%\..\LocalLow`、`%PROGRAMDATA%`、开始菜单与桌面失效 `.lnk` 快捷方式；
     - **NanoSearch 毫秒加速**：若 `shell-search` 索引就绪，直接通过内存索引按路径前缀与指纹关键词检索残余（`< 20ms`）；未就绪时走并发深度受限目录扫描（`< 1.5s`）；
     - **注册表扫描路径**：`HKCU/HKLM\Software\<Publisher>\<App>`、`Uninstall` 残余键、`App Paths`、`MuiCache`、`Classes\Applications\<exe>`、关联自启项（**严格遵守 Gate 13，绝不触碰 `Winlogon`**）。
   - **三档置信度与“匹配原因可解释性”**：
     - 🟢 **高置信度（默认勾选）**：原 `InstallLocation` 残余、精确匹配卸载键/MSI GUID、UWP 专属 `Packages\<PFN>` 残余、指向已删除 EXE 的失效快捷方式；
     - 🟡 **中置信度（默认勾选，附醒目说明）**：`AppData` / `ProgramData` / `Software` 下精确匹配 `<Publisher>\<AppName>` 的目录或键；
     - ⚪ **存疑/低置信度（默认不勾选，折叠展示）**：仅模糊子串命中、或仅匹配到厂商顶级目录（且该厂商下还有其他已安装软件，例如卸载 Photoshop 绝不误删 `Adobe` 根目录！）。
     - **每条残余均附带清晰的原因标签**（如 `匹配原安装目录`、`指向已删除的 foo.exe`、`精确匹配 AppData\Roaming\Vendor\App`），让用户删得明明白白。
   - **系统级防误删硬保护表（Safety Guard）**：内置不可逾越的保护路径/厂商白名单（`Windows`、`System32`、`Program Files` 根、`Common Files`、`Microsoft`、`VC++ Redistributable`、`DriverStore`、`.NET`、NanoDock 自身目录与配置），评分引擎直接硬过滤，物理杜绝误删系统文件！

3. **可回滚隔离区清理（Quarantine + `.reg` 备份，`shell-appmgr/src/uninstall/quarantine.rs`）**
   - 清理残余时默认**不直接不可逆物理粉碎**：
     - 待删注册表项自动递归导出为标准 UTF-16 `.reg` 文件；
     - 待删残余文件/文件夹按会话打包移入 `%LOCALAPPDATA%\rune-mac-shell\appmgr-quarantine\<timestamp>_<app>\`（附 `manifest.json` 记录每项原始绝对路径）；
     - 顽固被系统内核锁定的文件按用户确认登记 `MoveFileExW(..., MOVEFILE_DELAY_UNTIL_REBOOT)`；
   - 用户可在 NanoAppManager 左侧「隔离区」随时**一键无损还原**（导入 `.reg` + 移回原路径），超过保留期（默认 30 天）自动提示或清理释放空间。

---

### 3.2 应用权限与隐私管理（App Permissions & Firewall）

解决 Windows 上“不知道哪个软件在偷看摄像头、偷偷联网、偷偷提权”的痛点：

| 权限维度 | 底层纯 Rust Windows 实现 | 用户可执行动作 |
| :--- | :--- | :--- |
| **1. 隐私设备与敏感能力（摄像头 / 麦克风 / 定位 / 通知 / 后台运行 / 文档图片库）** | 读取 `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{webcam,microphone,location,broadFileSystemAccess,picturesLibrary,documentsLibrary,...}` 下的 `NonPackaged`（Win32 桌面应用）与 UWP `PackageFamilyName` 子键，解析 `Value`（`Allow`/`Deny`）、`LastUsedTimeStart` 与 `LastUsedTimeStop` | ① **实时使用状态指示**：当 `LastUsedTimeStop == 0 && LastUsedTimeStart > 0` 时，亮起醒目「正在使用摄像头/麦克风」实时徽章；<br>② 展示每项权限的**最近访问时间**；<br>③ UWP 应用直接一键切换单应用 `Allow`/`Deny`；Win32 桌面应用提供清晰的桌面访问策略状态与快捷直达对应 Windows 隐私设置页 |
| **2. UWP / MSIX 清单能力透视** | 解析应用安装目录下 `AppxManifest.xml` 中的 `<Capabilities>` / `<rescap:Capability>` | 以通俗中文标签展示该商店应用申请的全部敏感能力（如“完全信任桌面权限”、“访问全部文件系统”、“局域网通信”等） |
| **3. 应用网络访问控制（防火墙一键断网）** | 通过 `windows` crate 调用 Windows Firewall COM API `INetFwPolicy2` / `INetFwRule`，管理带专属前缀 `NanoAppManager_Block_<AppId>` 的出站/入站规则 | ① 查看当前应用是否被禁止联网；<br>② **一键“禁止此软件联网”开关**（自动针对主 EXE 及可选同目录全部 EXE 创建/移除专用出站拦截规则，按需触发单次 UAC，彻底管住弹窗广告/偷跑上传软件） |
| **4. 管理员提权与兼容性标记** | 读取 `HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers` 及 EXE PE 嵌入 Manifest（`requestedExecutionLevel`） | 直观标出哪些软件强制请求管理员权限（`requireAdministrator`），并支持一键切换用户级“以管理员身份运行 (`RUNASADMIN`)”与高 DPI 缩放覆盖 |

---

### 3.3 应用数据与存储治理（App Data, Cache & Safe Migration）

针对 Windows 上“软件本体只有 200 MB，但 `AppData` 缓存偷偷吃掉 18 GB 把 C 盘撑爆”的高频痛点：

1. **六维应用数据精准测绘（`shell-appmgr/src/data_mgr/scanner.rs`）**
   - 自动将单个应用的磁盘占用拆解为可视化三色结构：
     - **安装本体**（`InstallLocation` / `Packages`）；
     - **用户核心数据与配置**（`AppData\Roaming`、`AppData\Local`、`LocalLow`、`ProgramData`、`Documents` 关联目录）；
     - **可安全清理缓存**（精准识别 Chromium/Electron/WebView2/通用子目录：`Cache`、`Code Cache`、`GPUCache`、`DawnCache`、`Service Worker\CacheStorage`、`Crashpad\reports`、`logs`、`Temp`、`shader-cache`）。
   - 后台异步计算（复用 `shell-files` 的可取消目录大小统计），支持按“总占用 / 缓存占用”全局倒序排行，一键找出 C 盘空间杀手。

2. **一键安全清缓存**
   - 仅清理高置信度缓存子目录（先检测是否被进程锁住，可选先优雅关闭应用），默认移入回收站或隔离区，**绝不动登录凭据、数据库与用户设置**，并即时反馈释放空间（如「已安全释放 2.4 GB」）。

3. **应用数据与配置一键备份 / 恢复（联动 `shell-archive`）**
   - 点击「备份配置与数据」：将选定应用的 `AppData` 配置目录 + 关联 `HKCU\Software\...` 导出 `.reg` 打包为单一可加密 `.zip` / `.7z` 归档（直接调用 `crates/shell-archive`），附带元数据清单 `app-backup.json`，重装系统或换机时可一键恢复！

4. **应用数据安全搬家（C 盘救星：事务化 NTFS Junction 迁移）**
   - 面向 `AppData` / 缓存大户（微信/QQ/Electron 软件/IDE 缓存等），提供**免管理员权限的事务化无损搬家**：
     1. **前置检查**：校验目标盘为 NTFS、剩余空间 ≥ 源目录 `1.2×`、源目录非系统关键路径、通过 Restart Manager 确认当前无进程占用（若有则引导先关闭应用）；
     2. **完整拷贝与校验**：流式复制至目标路径（如 `D:\NanoAppData\<App>\Local`）并校验文件总数与总字节数一致；
     3. **原子切换 + NTFS Junction 映射**：将原目录重命名为 `<原名>.nanomigrate.bak` → 在原位置通过 Win32 `FSCTL_SET_REPARSE_POINT`（`IO_REPARSE_TAG_MOUNT_POINT` 目录联接，**普通用户无需管理员或开发者模式即可创建！**）指向新路径 → 验证新路径可读后清理 `.bak`；
     4. **可随时还原**：记录迁移台账，随时一键把数据完整迁回 C 盘并移除 Junction，彻底消除手工 `mklink` 误操作风险！

---

### 3.4 全源自启动与后台持久化管理（Startup & Persistence）

基于既有 `shell-sysmon::query_startup_apps` / `set_startup_app_enabled` 底座向上升级，实现**比 Windows 任务管理器更全面、且与系统 100% 同步**的自启治理：

1. **六类合规自启动持久化源全覆盖（严守 Gate 13，绝不触碰 `Winlogon`）**：
   - `HKCU` / `HKLM` / `WOW6432Node` 下的 `Run` 与 `RunOnce`；
   - 当前用户与公共开始菜单 `Startup` 文件夹；
   - **Windows 计划任务（Task Scheduler COM `ITaskService`）**：专项扫描带 `TASK_TRIGGER_LOGON` / `TASK_TRIGGER_BOOT` 触发器的非微软第三方任务，**彻底揪出绕过 `Run` 键藏在计划任务里的顽固开机自启**；
   - **关联 Windows 服务**（复用 `shell-sysmon::query_system_services`）：识别启动类型为 `Automatic` / `Automatic (Delayed)` 的第三方后台更新与驻留服务，支持一键切为 `Manual`（按需启动）或 `Disabled`；
   - **UWP / MSIX `StartupTask`**（WinRT `Windows::ApplicationModel::StartupTask`）。
2. **原生 `StartupApproved` 无损禁用规范**：
   - 禁用 `Run` 或 `Startup` 文件夹项时，**不直接删除原值**，而是按 Windows 任务管理器原生二进制格式写入 `Explorer\StartupApproved\{Run,Run32,StartupFolder}`（首字节 `0x03` 禁用 / `0x02` 启用），确保在 NanoAppManager 中禁用后，打开 Windows 任务管理器看到完全一致的“已禁用”状态，且随时可无损恢复！
3. **实体归属映射**：每个自启动项通过目标 EXE 路径/发行商自动挂接到对应的 `AppRecord`，在应用详情页的「自启动」标签中即可一键关掉该软件的开机自启 + 计划任务 + 后台更新服务全家桶。

---

### 3.5 应用级进程与资源管理（App-Centric Process Control）

- **100% 复用 `shell-sysmon` 实时遥测与控制引擎**：
  - 按 `exe_path` 归属安装目录、`PackageFamilyName` 与 `derive_app_group_name` 将同属一个应用的所有活跃进程聚合为**应用级进程树**；
  - 实时汇总该应用的**总 CPU%、总私有内存、子进程数、打开句柄数、网络连接/监听端口**；
- **全套安全可控动作**：
  - 优雅关闭所有主窗口（`shell-sysmon::close_process_windows`）；
  - 安全结束整棵进程树（**严格走 `shell-sysmon::terminate_tree_safe` → `shell-win32::controls::terminate_pid_safely`**，受系统进程白名单强保护）；
  - 暂停/恢复进程（冻结后台高耗电应用）、切换 **EcoQoS（Windows 11 绿叶效率模式）**、清空工作集内存、定位可执行文件（NanoFiles）、以及点击「在 NanoMonitor 中深度检视」直跳进程线程/句柄/等待链检视器！

---

## 四、独立管理页面与 Liquid Glass UI 设计

### 4.1 主界面（Master-Detail 应用全景工作台）布局蓝图

采用现代 macOS 风格三栏/双栏自适应 Liquid Glass 工作台：左侧清晰分类，中栏高频筛选，右侧一屏掌控单个软件的五大治理维度（卸载、数据、权限、自启、进程）：

```text
┌───────────────────┬────────────────────────────────────┬──────────────────────────────────────────┐
│ ● ● ●  应用管理    │ [ Q 搜索应用名称/拼音/发行商... ]  │  [ico]  Visual Studio Code    [ ⋮ 更多 ] │ ← 52pt 悬浮玻璃顶栏
│───────────────────│ 排序: 占用大小 ▾   [ 勾选批量 ]    │         Microsoft · v1.96 · Win32        │
│ 概览              ├────────────────────────────────────┼──────────────────────────────────────────┤
│  📊 概览与健康     │ ╭────────────────────────────────╮ │ [ 概览与卸载 ] [ 数据 ] [ 权限 ] [ 自启 ] [ 进程(6) ] │
│                   │ │[ico] VS Code         ● 运行中   │ │──────────────────────────────────────────│
│ 应用库            │ │ 1.42 GB · Win32 · 自启(1)       │ │  安装位置   C:\Users\...\VS Code    [📂] │
│  ● 全部应用 (142) │ ╰────────────────────────────────╯ │  本体 / 数据 / 缓存分布：                │
│  💻 桌面应用 (98)  │  [ico] 微信 WeChat     ● 运行中   │  ████████████░░░░░░▓▓▓  总计 1.42 GB     │
│  🛍 商店应用 (36)  │   18.6 GB · 缓存 3.2 GB · 自启(1) │  ■ 本体 410MB  ■ 数据 790MB  ■ 缓存 220MB│
│  🟢 正在运行 (14)  │                                    │                                          │
│  ⚡ 开机自启 (19)  │  [ico] Adobe Acrobat   🚫 已断网  │  快捷治理动作                            │
│  💾 大体积 (>1GB)  │   2.15 GB · 计划任务(2)           │  ┌────────────────┐  ┌────────────────┐  │
│                   │                                    │  │ 🧹 清理 220MB 缓存│  │ 📦 备份应用配置 │  │
│ 专项治理          │  [ico] 某过期软件      ⚠ 损坏条目  │  └────────────────┘  └────────────────┘  │
│  🚀 自启动中心 (19)│   -- · 卸载器已缺失               │  ┌────────────────┐  ┌────────────────┐  │
│  🛡 隐私与权限     │                                    │  │ 🚚 数据搬家(D盘) │  │ 🛑 结束全部进程 │  │
│  ♻ 隔离区恢复 (3)  │  ...                               │  └────────────────┘  └────────────────┘  │
│───────────────────│                                    │                                          │
│ ⚙ 偏好与安全设置   │ 共 142 个应用 · 已用 84.3 GB       │  [ 正常卸载并清理残余 ]   [ 强制卸载 ▾ ]  │ ← 底部安全行动区
└───────────────────┴────────────────────────────────────┴──────────────────────────────────────────┘
```

### 4.2 五大全局视图页与卸载四步安全向导

除了选中单个应用时的右侧 **5 标签详情面板**，左侧导航还提供 4 个全局聚合管理页面：
1. **概览与健康（Overview Dashboard）**：顶部 4 张玻璃指标卡（已安装应用总数、总磁盘占用与可清理缓存汇总、开机自启动总数含隐蔽计划任务警示、当前正在调用摄像头/麦克风的实时隐私动态）+ “C 盘占用 Top 5 应用”快捷入口 + “孤儿/损坏条目”一键体检卡片。
2. **自启动中心（Startup Center）**：跨全部应用聚合所有 `Run` / `Startup 文件夹` / `计划任务` / `第三方自启服务` / `UWP StartupTask`，提供一键开关（原生 `StartupApproved` 同步）、来源筛选胶囊与启动影响徽章。
3. **隐私与权限总览（Privacy & Firewall Center）**：按权限维度反查——点「摄像头」一眼看到哪些软件最近访问过摄像头；点「防火墙已拦截」统一管理所有被断网的软件。
4. **隔离区与恢复（Quarantine & Restore）**：按卸载会话展示历史清理记录（包含文件清单与导出的 `.reg` 备份），支持展开预览、**一键无损还原**或永久清空释放空间。

**卸载四步可视化安全向导（`MacAlertSheet` / 阶梯玻璃浮窗）**：
```text
  ① 占用检测 ────────▶ ② 执行卸载 ────────▶ ③ 残余审阅（可解释置信度） ────────▶ ④ 隔离清理完成
  检测到 2 个进程正    正在运行官方卸载器    🟢 高置信 (4项 · 128 MB) [已全选]      已安全移入隔离区
  占用目标目录         (Job Object 追踪     🟡 中置信 (2项 · 14 MB)  [已全选]      释放 142 MB 空间
  [优雅关闭] [安全结束] 全部子进程退出)      ⚪ 存疑项 (1项 · 匹配厂商名) [未选]    导出 backup.reg
                                            每项附带「匹配原因」与定位图标          [打开隔离区] [完成]
```

### 4.3 `macos-kit` 组件复用、图标管线与三态视觉规范

| 界面区域 | 复用的 `macos-kit` / NanoDock 组件 | 定制规范 |
| :--- | :--- | :--- |
| **窗口容器与材质** | `MacWindowChrome`、`MacTrafficLights`、`ShadowElevation::WindowActive/Inactive`、`shell-compositor` `HostBackdrop` | 严格剥离 `WS_EX_LAYERED`（Gate 17），严禁调用 `apply_bento_card_border`（Gate 16） |
| **左侧导航与三栏分割** | `MacSidebar`（跟随 `preferences.tiled_sidebar`）、`MacSidebarSection`、`MacSplitView` | 窄窗口（`< 980 DIP`）自动折叠详情页为滑入抽屉，宽屏三栏展示 |
| **应用列表与自启/进程表** | `MacTable` 虚拟视口切片、`TableSelectionModel`、`apply_scroll_edge_hard` | 应用图标统一走 `shell-win32/src/icon_cache` (`RNICON01` 磁盘缓存)，支持 UWP `Logo.png` 与 Win32 `DisplayIcon` 异步解码 |
| **三色空间占比条** | 复用 `shell-ui/src/charts` 公共矢量原语 | 本体（系统蓝）、用户数据（琥珀/青）、可清理缓存（珊瑚橙），支持悬停 `MacTooltip` 精确展示字节 |
| **操作确认与危险警示** | `DualPlaneOverlayHost`、`MacAlertSheet`、`MacMenu`、`MacPopover`、`MacSwitch`、`MacGroupedForm` | 卸载、强制卸载、清空隔离区、数据搬家均采用明确语义色（`Destructive` 红 / `Accent` 蓝）与清晰风险说明 |
| **图标体系** | 复用 `macos-kit/src/icons.rs`：`APP_GRID`、`TRASH`、`GEAR`、`SEARCH`、`FOLDER`、`SHIELD_CHECK`、`LOCK`、`BOLT_CIRCLE`、`ARCHIVE_BOX`；补充 ~5 个 `16×16` SF 矢量（`PRIVACY_HAND` 权限、`CAMERA`、`MIC`、`WIFI_SLASH` 禁止联网、`ARROW_RIGHT_FOLDER` 数据搬家） | 全部三态（Light / Dark / Reduce Transparency）严格通过 `--snap` 目视核验 |

---

## 五、设置页面融合、生态入口与打包集成

### 5.1 配置模型融合（`crates/shell-win32/src/dock_store/preferences.rs`）

在 `Preferences` 中新增 `#[serde(default)] pub app_manager: NanoAppManagerPreferences`：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoAppManagerPreferences {
    // 展示与发现
    pub enabled: bool,                    // 启用内置 NanoAppManager 总开关（默认 true）
    pub show_system_components: bool,     // 列表中显示 Windows 系统组件与更新补丁（默认 false）
    pub include_store_apps: bool,         // 包含 Microsoft Store / MSIX 应用（默认 true）
    pub include_game_platforms: bool,     // 包含 Steam / Epic 游戏条目（默认 true）
    pub include_portable_apps: bool,      // 关联 Dock/启动器中的便携软件（默认 true）
    pub auto_compute_data_sizes: bool,    // 后台自动测算 AppData 与缓存体积（默认 true）

    // 卸载与残余清理安全策略
    pub auto_scan_leftovers: bool,        // 卸载完成后自动触发两阶段残余扫描（默认 true）
    pub use_quarantine_instead_of_delete: bool, // 残余清理默认移入可恢复隔离区而非永久删除（默认 true）
    pub export_registry_backup: bool,     // 删除任何注册表残余前自动导出 .reg 备份（默认 true）
    pub quarantine_retention_days: u32,   // 隔离区保留天数（默认 30，0=手动清理）
    pub accelerate_scan_with_nanosearch: bool, // 优先复用 NanoSearch 索引极速扫描残余（默认 true）
    pub pre_uninstall_check_locks: bool,  // 卸载前自动检测并提示关闭占用进程（默认 true）

    // 数据治理与迁移
    pub default_migration_root: String,   // 应用数据搬家默认目标根目录（如 "D:\\NanoAppData"）
    pub default_backup_dir: String,       // 应用配置打包备份默认保存目录
}
```

### 5.2 设置窗口独立分组与生态入口联动

- **零独立设置窗口**：遵循 [settings_window.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-ui/src/settings_window.rs#L31-L66) 原有 `0..=24` 不可变索引约束，按合并顺序在尾部追加独立页面常量（`PAGE_APPMGR_GENERAL`、`PAGE_APPMGR_SAFETY`）并在 `NAVIGATION` 中新增独立设置组 **`NanoAppManager`**（控件描述拆入独立子模块 `shell-ui/src/settings_pages/app_manager.rs`，严格守住 `size_budget.rs`）；同步接入四语 i18n 与 `settings_search.rs`。
- **全局生态入口全打通**：
  1. **全局快捷键**：在 [shortcuts.rs](file:///C:/Users/18190/orca/projects/NanoDock/rune-mac-shell/crates/shell-win32/src/dock_store/shortcuts.rs) 追加 `ShortcutAction::OpenAppManager`（默认 `Alt+U`）与径向菜单 `RADIAL_BUILTIN_APPMGR = "builtin:appmgr"`；
  2. **Dock & Launchpad（Apps Launcher）应用右键深度集成**：在 Dock 图标或 Launchpad 应用卡片右键菜单新增「应用治理（在 NanoAppManager 中管理 / 卸载）」直达该应用的专属详情页！
  3. **Spotlight（`Alt+Q`）快捷动作**：搜索任意应用或输入“应用管理 / 卸载”可直接直达 NanoAppManager；
  4. **安装包清理**：[NanoDock.iss](file:///C:/Users/18190/orca/projects/NanoDock/packaging/windows/NanoDock.iss) 卸载确认时同步询问是否清理 `appmgr-quarantine` 隔离区目录（受 `RemoveUserDataPrompt` 统一控制）。

---

## 六、分阶段可落地执行计划（Stage 0 – Stage 6）

> **统一门禁**：每个 Stage 完成后全绿通过 `cargo gc clippy -p <crate> --tests -- -D warnings`、`cargo gc test -p <crate>`、`cargo gc test -p shell-app --test architecture_lints`，改公开签名加跑 `cargo gc check --workspace`。

### Stage 0：契约冻结、安全白名单审计与架构对齐
- **目标**：在 `openspec/changes/nanoappmanager-integration/` 固化 `AppRecord` 契约、残余置信度评分规则、系统防误删硬白名单与单文件行数预算；核实所有新增 Win32/WinRT 特性均隔离在 `crates/shell-appmgr` 且 `windows*` 严格使用 `{ workspace = true }`。

### Stage 1：多源发现、应用实体图谱与进程/自启复用层（`crates/shell-appmgr` Part 1）
- **子模块**（单文件 ≤ 450 行，模块根 ≤ 150 行无 `fn`/`impl`）：
  - `model.rs`：纯领域模型（`AppRecord`、`AppSourceKind`、`DataFootprint`、`PermissionEntry`、`LeftoverCandidate`、`ConfidenceLevel`、`QuarantineSession`）；
  - `inventory/`：`win32_reg.rs`、`msi.rs`、`uwp_appx.rs`（MTA WinRT）、`package_mgrs.rs`、`games.rs`、`merger.rs`（多源去重融合）；
  - `process_bridge.rs`：直接订阅并映射 `shell-sysmon` 实时快照到 `AppId`，封装安全控制转发（严禁直接写 `TerminateProcess`）；
  - `startup/`：`aggregator.rs`（复用 `shell-sysmon::query_startup_apps` + `query_system_services`）、`task_scheduler.rs`（COM 计划任务扫描与启停）、`uwp_startup.rs`、`approved.rs`（原生 `StartupApproved` 同步）。
- **验证**：多源去重合并单测、`StartupApproved` 二进制编解码单测、`architecture_lints` 全绿。

### Stage 2：卸载执行、两阶段残余清理与隔离区回滚（`crates/shell-appmgr` Part 2）
- **子模块**：
  - `uninstall/`：`runner.rs`（Job Object 全进程树守候 + 静默参数探测）、`locks.rs`（Restart Manager 文件锁检测）、`leftovers.rs`（双阶段指纹 + 三档置信度 + 原因标签 + 系统白名单 + 可选 NanoSearch 加速）、`quarantine.rs`（隔离区移动 + `.reg` 导出 + 一键回滚）；
  - `elevated/`：`protocol.rs`、`helper.rs`（按需单次 UAC 提权执行器）。
- **验证**：沙盒目录与隔离注册表下的完整“卸载 → 残余评分 → 隔离 → 一键还原”闭环单测；白名单防误删边界测试（验证对 `Microsoft`/`Windows`/`Program Files`/共享厂商目录 100% 拒绝误删）。

### Stage 3：权限隐私、防火墙与数据存储治理（`crates/shell-appmgr` Part 3）
- **子模块**：
  - `permissions/`：`consent_store.rs`（摄像头/麦克风/定位/最近访问与实时使用态）、`manifest_caps.rs`（`AppxManifest.xml` 解析）、`firewall.rs`（`INetFwPolicy2` 一键断网规则管理）、`appcompat.rs`；
  - `data_mgr/`：`footprint.rs`（六维空间测绘与缓存精准识别）、`cache_cleaner.rs`、`backup_bridge.rs`（联动 `shell-archive` 打包配置 + `.reg`）、`junction_migrator.rs`（免提权事务化 NTFS Directory Junction 搬家与一键迁回）。
- **验证**：缓存识别安全边界单测、NTFS Junction 搬家 + 校验 + 回滚真实文件系统集成测试、`ConsentStore` 时间戳解析单测。

### Stage 4：独立管理页面与 Liquid Glass UI（`crates/shell-ui/src/app_manager/` & `macos-kit`）
- **子模块**：
  - `macos-kit/src/icons.rs`：新增 ~5 个权限/卸载/搬家 SF 风格矢量；
  - `shell-ui/src/app_manager/`：`model.rs`、`state.rs`、`view.rs`、`sidebar.rs`、`app_list.rs`、`detail_overview.rs`、`detail_data.rs`、`detail_permissions.rs`、`detail_startup.rs`、`detail_processes.rs`、`global_views.rs`、`uninstall_wizard.rs`、`quarantine_view.rs`、`tests.rs`。
- **验证**：`shell-ui` 单元测试 + `--snap` 离线核验主工作台、5 标签详情页、自启动中心、隐私总览、隔离区与卸载向导的 **Light / Dark / Reduce Transparency** 三态视觉质量。

### Stage 5：宿主窗口、全生态联动与设置融合（`shell-app` + `shell-win32` + `shell-ui`）
- **任务**：
  - `shell-app/src/appmgr_window/`：惰性多视图窗口宿主、按需 UAC 提权回调调度、联动 `files_window` / `archive_window` / `monitor_window`；
  - 接入 Dock & Launchpad 应用右键菜单「在 NanoAppManager 中管理 / 卸载」、Spotlight 入口、`Alt+U` 快捷键；
  - 落地 `NanoAppManagerPreferences`、`NanoAppManager` 设置分组与四语 i18n。

### Stage 6：全链路安全压测、视觉回归与全量门禁
- **验收标准**：
  - 200+ 应用全源枚举首屏出图 `< 300ms`（异步增量回填目录体积，UI 零阻塞）；
  - 卸载流程对普通 Win32 / MSI / UWP 均准确等待子进程结束并生成可解释残余列表，隔离区 100% 一键还原；
  - 窗口关闭后停止遥测订阅与后台体积扫描，静止 `0 fps`、空闲 CPU `0.0%`；
  - 通过全量 `clippy`、`test`、`architecture_lints`、`check --workspace` 与 `--snap` 三态验收。

---

## 七、性能 SLA、安全红线与潜在风险预案

### 7.1 量化性能 SLA

| 指标 | 目标值 | 保障机制 |
| :--- | :--- | :--- |
| **全源应用列表首屏出图（200+ 应用）** | `≤ 300 ms` | 注册表 + WinRT 并行枚举先出列表，磁盘体积与图标异步增量回填 |
| **应用搜索与过滤延迟** | `≤ 8 ms` | 内存小写名 + 拼音首字母预计算 + 虚拟列表切片 |
| **卸载后残余扫描耗时** | `≤ 50 ms`（启用 NanoSearch） / `≤ 1.5 s`（回退扫描） | 优先复用 NanoSearch 内存索引，否则受限深度并行扫描 |
| **未打开窗口时的后台开销** | CPU `0.0%` / 内存 `≈ 0` | 完全惰性宿主：窗口未打开时不扫描注册表、不常驻额外遥测线程 |

### 7.2 潜在风险点与规避预案

| 风险类别 | 具体风险描述 | 规避与应对预案 |
| :--- | :--- | :--- |
| **残余清理误删共享目录或系统关键项（极高）** | 通用名称软件（如 “Update” / “Helper”）或共享厂商目录（`Adobe` / `Microsoft` / `JetBrains`）若用简单字符串匹配极易误删其他软件数据。 | ① 内置不可覆盖的系统/运行时硬白名单；② 厂商级目录必须检查同厂商下是否仍有其他已安装应用；③ 低置信度项**默认取消勾选**并附带清晰匹配原因；④ 默认全部走**隔离区 + `.reg` 备份**，支持一键无损还原。 |
| **触碰 Gate 13 红线（`TerminateProcess` / `Winlogon`）（极高）** | 自启动扫描或强制卸载极易无意写出 `Winlogon` 字符串或直接调用 `TerminateProcess`，导致 `architecture_lints` 失败或破坏安全承诺。 | 强制约束：① 结束进程 100% 走 `shell-sysmon::terminate_tree_safe`；② 自启动/残余扫描器源码与常量表绝不包含 `Winlogon` 相关路径。 |
| **数据搬家过程中断电或目标被占导致应用损坏（高）** | 直接移动 `AppData` 若中途失败会导致软件配置丢失。 | 采用严格四阶段事务协议（锁检测 → 拷贝 + 体积/文件数校验 → 原目录 `.bak` 暂存 + 创建 NTFS Junction → 校验可达后再删 `.bak`），任何一步失败自动原样回滚。 |
| **卸载器套壳启动子进程导致提前扫残余（高）** | 许多安装框架（如 NSIS/InstallShield）会把真正卸载程序拷到 `%TEMP%` 启动后立刻退出父进程。 | 使用 Win32 **Job Object** 追踪整个卸载进程树（并结合目标安装目录短时静默检测），确保真正卸载完毕后再开始残余扫描。 |
| **防火墙规则误拦截或残留孤儿规则（中）** | 多次禁用/卸载后若不清理防火墙规则，会在 Windows 防火墙留下垃圾条目。 | 所有规则统一命名 `NanoAppManager_Block_<AppId>` 并挂载专属组名 `NanoAppManager`；应用卸载完成后自动一并清理对应防火墙规则，隐私总览页也支持一键清除全部规则。 |
| **WinRT `PackageManager` 线程模型冲突（中）** | WinRT 异步接口在主线程或错误 COM 套间调用可能死锁或违背 Gate 18。 | 所有 WinRT（`PackageManager` / `StartupTask`）调用严格封装在 `shell-appmgr` 专用 MTA Worker 线程执行，绝不侵入 `shell-win32` 或 STA 线程。 |
| **高频体积测绘拖慢老旧机械硬盘（中）** | 一次性并发统计 200 个应用的 `AppData` 大小可能打满 HDD I/O 队列。 | 目录体积计算采用低优先级单/双线程队列 + 按需优先计算当前视口可见应用 + 持久化体积缓存（按顶层 mtime 失效），对机械盘温和无感。 |

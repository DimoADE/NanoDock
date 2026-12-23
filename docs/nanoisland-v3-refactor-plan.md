# NanoIsland v3 全面优化重构方案与多 Agent 任务拓扑计划

> **文档状态**：执行中（作为多 Agent 并行开发的单一事实来源 / Single Source of Truth）  
> **对标参考**：[`Renly1994/xiaotang-daozai`](https://github.com/Renly1994/xiaotang-daozai)（MIT License，v0.6.80）  
> **架构红线**：严格遵守 `cargo gc test -p shell-app --test architecture_lints`（生产文件 ≤ 1,000 行、模块根 ≤ 200 行且无 `fn`/`impl`、`shell-ui` `#![forbid(unsafe_code)]` 且零 `windows*`、`gallery_*` 零 `srgb_rgba(`、所有 `.on_press` 必填 `.role()` + `.label()`、禁止新增 `#[allow(clippy::too_many_lines)]`）。

---

## 一、核心问题根因诊断汇总

基于对 NanoDock 现有代码与 `xiaotang-daozai` 参考实现的逐文件排查，4 大问题的精确根因如下：

| 问题域 | 现象 | 代码级根因 |
| :--- | :--- | :--- |
| **1. 媒体中枢重复 + 媒体页样式待升级** | 展开态同时出现「媒体中枢」和「媒体」两个岛；媒体页缺少左右分栏歌词、底栏「词 / 岛上歌词 / 音量」与单行岛上歌词模式 | `DEFAULT_ISLAND_MOUNTED_PLUGINS` 默认挂载 `"desk_hub"`（标题「媒体中枢」），同时 `DEFAULT_ISLAND_PAGE_ORDER` 包含 `"__media__"`（标题「媒体」），且组件目录 `"basic.music"` 同时关联两者；`data_bridge.rs` 硬编码进度 `0.0` 与假频谱，`online_lyrics.rs` 0 处生产调用 |
| **2. 多功能合体岛耦合臃肿** | 日程/待办/健康挤在 `__daily__`、置物架/剪贴板挤在 `__shelf_clip__`、AI 额度/Agent 挤在 `__ai__`、蓝牙/网络挤在 `__devices__`、消息/隐私挤在 `__messages__` | 早期 v2 将 14 个独立场景强行塞进 8 个内置页，通过内部 `active_subtab` 切换，导致交互层级深、单页信息拥挤、无法在岛轮播和组件库中独立启停排序 |
| **3. 各岛真实数据采集断链** | 微信/QQ/企微/飞书消息与日程未正确显示；音乐无真实进度/在线歌词；邮箱/日历/AI 无法接入账号；蓝牙刷新变 `--`；剪贴板图片复制写路径文本 | ① `DailyService::set_calendar_accounts`、`MailService::set_accounts`、`AiHubService::upsert_account` 全仓 0 处生产调用；② IM 窗口枚举忽略托盘隐藏窗、`HSHELL_FLASH` 缺 exe 兜底与 UIPI 放行、WPN 缺 `wpndatabase.db` 反查与 `EvtSubscribe` 唤醒；③ CalDAV 缺 `PROPFIND` 服务发现、企微 EAS 协议实现错误（GET XML 而非 POST WBXML）、无后台定时同步；④ SMTC 未读 `TimelineProperties`、`online_lyrics` 未接线；⑤ 蓝牙刷新未调 WinRT 且启动有异步竞态 |
| **4. 组件库与真实岛脱节** | 组件库展示 36 张静态假想微缩卡片（`ISLAND_CATALOG`），缺少按岛专属的左侧配置面板与右侧实时预览 | 36 张假卡片与 8 个真实页面是多对一桶级映射（伪开关），且模块专属配置（媒体源/歌词字号/偏移、邮箱账户登录、快捷验证码开关、日历源等）缺失或散落在设置页 |

---

## 二、总体优化改进方案

### 1. 彻底移除「媒体中枢（`desk_hub`）」并重塑「媒体与歌词」岛（对标图 2 & `xiaotang-daozai`）

- **移除冗余岛**：
  - 从 `DEFAULT_ISLAND_MOUNTED_PLUGINS` 和 `GalleryIslandSettings::default()` 中删除 `"desk_hub"`；
  - 在 `NanoIslandPreferences::normalize()` 和 `NanoIslandState::available_page_ids()` 中自动剔除 `"desk_hub"`，确保老配置平滑迁移无残留。
- **展开态双模式重构（严格对标图 2）**：
  - **顶部信息栏**：左侧/居中展示紧凑状态（日期时间），右侧动态音频波形指示。
  - **带歌词左右分栏模式（默认，底栏「词」开启）**：
    - **左栏**：`44×44` 圆角 `10` 专辑封面（无封面时呈紫粉渐变 + 矢量音符图标）+ 加粗白色歌名 + 次级歌手/来源副标题 + **可点击/拖动定位的进度条** + 下方左端已播时间 `MM:SS` 与右端剩余时间 `-MM:SS`。
    - **中线**：极细低对比度竖向分隔线。
    - **右栏**：多行滚动同步歌词视图（上一句淡化、**当前句白色加粗可折行高亮**、下一句淡化）；无歌词时居中显示「暂无歌词」或「正在查找歌词…」，失败可点击重试；歌词区支持字号配置（小/标准/大）与时间偏移微调（`-0.5s / +0.5s` 快捷胶囊 + 精细配置）。
  - **无歌词播控模式（底栏「词」关闭）**：
    - 保留左侧封面/曲目/可拖进度条+双端时间，右侧显示简洁「暂无歌词」/留白或宽幅进度条布局。
  - **底栏控制行（图 2 同款单行排布）**：
    - 左：**「词」** 开关（白色激活 / 灰色关闭）
    - 中：**上一首 (`⏮`)** · **播放/暂停 (`⏸`/`▶`)** · **下一首 (`⏭`)**
    - 右：**「岛上歌词」** 胶囊开关（控制收起态单行歌词模式）+ **音量图标按钮**（点击展开/收起内联音量控制条及静音，支持滚轮调节）。
- **收起态「单行岛上歌词」模式（图 2 底部）**：
  - 当开启「岛上歌词」且媒体播放中时，收起态胶囊自动呈现为 `[🎵 封面/音符] [‖ 播停控制] [高亮单行实时歌词滚动…] [••••• 动态频谱]`；播停按钮独立命中不误触展开。
- **真实媒体与歌词数据底座**：
  - `os_services/system_status/media.rs`：读取 SMTC `GetTimelineProperties()`（`position_ms`、`duration_ms`、`last_updated_unix_ms` 播放态实时外推）、`source_app_id`（支持媒体源过滤：全部 / 仅音乐软件排除浏览器 / 指定播放器），并提供 `seek_media_position_ms(ms)` 调用 `TryChangePlaybackPositionAsync`；
  - 接线 `shell-island-sense` 的 `request_online_lyrics` + `lookup_cached_lyrics`（网易云 / QQ 音乐 / 酷狗 / LRCLIB）与本地 `.lrc`，支持 `lyric_offset_ms`，无歌词时明确返回无歌词状态而非用歌名冒充歌词；
  - 从专辑封面缩略图提取真实主色 `album_accent_rgb`，音量条读取真实系统/媒体音量而非伪造频谱均值。

---

### 2. 全量组件拓扑拆分：14 个独立专属岛（全面仿照 `xiaotang-daozai`）

将原有 8 个合体内置页彻底拆分为 **14 个职责单一、可独立启停与排序的专属岛**：

| # | 独立岛名称 | Page ID 常量 | Key 字符串 | 持久化开关 | 核心 UI 与交互（仿照 `xiaotang-daozai`） |
| :-: | :--- | :--- | :--- | :--- | :--- |
| 1 | **媒体与歌词** | `ISLAND_PAGE_MEDIA` | `"__media__"` | `show_media_lyrics` | 图 2 左右分栏（封面/曲目/可拖进度条 + 多行滚动歌词）+ 底栏 `词/上/播/下/岛上歌词/音量` + 单行岛上歌词 |
| 2 | **日程** | `ISLAND_PAGE_CALENDAR` | `"__calendar__"` | `enable_calendar` | 顶栏「日程(回今天)」+ `[日历\|列表]` + 刷新；左月历（农历/节气/多源彩点）+ 右精选会议卡（大号时间/倒计时/15分钟内蓝色「入会」按钮）+ 当日日程列表 + 文本输入新建本地日程 |
| 3 | **待办** | `ISLAND_PAGE_TODOS` | `"__todos__"` | `enable_todos` | 左栏大号 `已完成/总数` 计数 + 绿色进度条 + 排序切换（原始/提醒时间）+ 专注勿扰开关；右栏真正可输入的快捷输入框 +「添加」按钮 + 待办滚动列表（勾选/重复标签/提醒/删除） |
| 4 | **健康提醒** | `ISLAND_PAGE_HEALTH` | `"__health__"` | `enable_health` | 顶栏 `[💧喝水 \| 🪑久坐 \| 👁护眼]` 模式切换；左栏大字进度读数 + 进度条 + 主操作按钮（「喝一口 +250ml」+「撤销」/「起身了」/「已远眺」）；右栏环形进度表 |
| 5 | **置物架** | `ISLAND_PAGE_SHELF` | `"__shelf__"` | `enable_shelf` | 空态虚线拖放引导；有文件时横向卡片槽（图标+文件名+体积+移除 `×`），支持拖入、单击打开、NanoFiles 定位、ZIP 打包（触发 LiveActivity）、图片 OCR/贴图、清空 |
| 6 | **剪贴板** | `ISLAND_PAGE_CLIPBOARD` | `"__clipboard__"` | `enable_clipboard` | 富文本/图片/文件历史列表（固定标记+摘要+来源+单点复制+固定/取消固定+图片 OCR/贴图+删除+清空未固定）；支持 `CF_DIB` 图片还原写入与 `CF_HDROP` 文件捕获 |
| 7 | **邮箱与验证码** | `ISLAND_PAGE_MAIL` | `"__mail__"` | `enable_mail` | 有有效验证码时**左右分栏**（左 `140pt` 大号绿字 OTP 高亮卡+一键复制/隐私打码/倒计时，右紧凑邮件列表）；无验证码全宽列表；支持全部/未读/回收站筛选、正文阅读与独立全文窗 |
| 8 | **AI 额度** | `ISLAND_PAGE_AI_QUOTA` | `"__ai_quota__"` | `enable_ai_quota` | 顶栏刷新 + 账号切换胶囊；左进度环 + 右服务/套餐/多模型分栏进度条/剩余百分比/重置倒计时 + 常驻栏置顶按钮 |
| 9 | **Agent 看板** | `ISLAND_PAGE_AI_AGENTS` | `"__ai_agents__"` | `enable_ai_agents` | 实时监控 Claude Code / Codex CLI / Antigravity / Cursor / Windsurf 本地会话状态（思考中/待审批/已完成/空闲）、工作区名、一键切窗、清除已完成项 |
| 10 | **系统性能** | `ISLAND_PAGE_PERFORMANCE` | `"__performance__"` | `enable_performance` | 硬件总览（CPU/GPU+显存/内存/磁盘 液位指标卡）与 Top 进程 / 开发监听端口一键释放 + 打开 NanoMonitor |
| 11 | **无线设备** | `ISLAND_PAGE_DEVICES` | `"__devices__"` | `enable_devices` | 多设备电量环卡片（耳机/鼠标/键盘，蓝牙/2.4G 标识、低电量预警、常驻置顶），支持点击查看详情并联动 WinRT 真实刷新电量 |
| 12 | **网络与代理** | `ISLAND_PAGE_NETWORK` | `"__network__"` | `enable_network` | 实时下行/上行大字速率读数 + TUN/系统代理状态 + 真实延迟 RTT 检测（告别 `-- ms`） |
| 13 | **IM 消息** | `ISLAND_PAGE_MESSAGES` | `"__messages__"` | `enable_messages` | 微信多开 / QQ / 企业微信 / 飞书 / 钉钉未读列表 + 可选正文预览 + 点击安全唤起窗口 + 单条/全部清除，与外部 IM 侧翼联动 |
| 14 | **隐私守护** | `ISLAND_PAGE_PRIVACY` | `"__privacy__"` | `enable_privacy` | 摄像头/麦克风（带一键静音）/屏幕共享占用进程监控 + 大写锁定/输入法指示 + 防录屏状态切换 |

**旧配置平滑迁移规则（`NanoIslandPreferences::normalize()`）**：
- `page_order` 中旧 Key 自动就地展开：`"__daily__"` → `["__calendar__", "__todos__", "__health__"]`；`"__shelf_clip__"` → `["__shelf__", "__clipboard__"]`；`"__ai__"` → `["__ai_quota__", "__ai_agents__"]`；`"__devices__"` 后补 `"__network__"`；`"__messages__"` 后补 `"__privacy__"`；自动去重。
- `mounted_plugins` 中自动剔除 `"desk_hub"`。
- 新增 `enable_*` 布尔字段均使用 `#[serde(default = "default_true")]`，100% 兼容历史 `settings.json`。

---

### 3. 各岛真实数据源修复方案（参考 `xiaotang-daozai` 成熟实践）

1. **IM 消息（微信 / QQ / 企业微信 / 飞书 / 钉钉）**：
   - **Windows 通知中心增强**：
     - WPN `AppUserModelId` 为空时（QQ 常见）动态加载 `winsqlite3.dll` 以只读模式反查 `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db` 的 `NotificationHandler.PrimaryId`（按 `Id` + `ArrivalTime` 双字段匹配，绝不读取敏感正文库字段）；
     - 新增 `EvtSubscribe` 监听 `Microsoft-Windows-PushNotification-Platform/Operational`（EventID `3052|3054|3055|3056|3153`）实现实时 Toast 到达唤醒，并支持 QQ 同 Toast ID 原地更新检测；
   - **任务栏闪动与窗口识别加固**：
     - `attention.rs::forward_window_flash_to_island` 在 `dock_entries` 查不到 `app_id` 时，按 `hwnd` 查 PID → `QueryFullProcessImageNameW` 获取 exe 路径与窗口类名兜底归类；
     - `SHELLHOOK` 窗口注册时调用 `ChangeWindowMessageFilterEx(..., MSGFLT_ALLOW)` 防提权 UIPI 丢消息；
     - `im_win32.rs` 不再仅枚举 `IsWindowVisible || IsIconic`，补充识别最小化到托盘的 IM 客户端进程与主窗/托盘宿主句柄；
     - 安全唤起路由：微信 4.x (`Qt*QWindowIcon`) 隐藏到托盘时不直接 `SW_SHOW`（防白屏）；飞书隐藏到托盘时单实例重拉 `Feishu.exe`（防骨架屏）；QQ 托盘隐藏时尝试恢复或通知 `Electron_NotifyIconHostWindow`；
   - **消除异步启动竞态**：`module_hub.rs` 的启用标记改由即时原子状态同步或缓冲未处理事件，避免首批通知/闪动/蓝牙快照丢失；
   - **分客户端开关**：新增 `im_enable_wechat` / `im_enable_qq` / `im_enable_wecom` / `im_enable_feishu` / `im_enable_dingtalk` 精细开关及 `im_show_preview`。

2. **日程同步（飞书 / 企业微信 / 钉钉 / iCloud / CalDAV / Exchange / 本地 / 邮件邀请）**：
   - **CalDAV 完整服务发现 + Digest 认证**（`shell-island-daily/src/caldav.rs`）：实现 `PROPFIND Depth:1` → `/.well-known/caldav` → `current-user-principal` → `calendar-home-set` → 过滤支持 `VEVENT` 的子日历集合；`REPORT calendar-query` 不返回内联数据时自动降级 `REPORT calendar-multiget`；遇 `401 Digest` 自动切换 Digest 认证；
   - **企业微信 / Exchange ActiveSync 14.0 WBXML 协议**（`shell-island-daily/src/eas_wbxml.rs`）：采用 `POST` + MS-ASWBXML 编解码实现 `Provision` 只读策略握手 + `FolderSync`（仅拉取类型 `8/13` 日历文件夹）+ `Sync` 分页拉取并转换为标准 `CalendarEvent`；
   - **ICS `RRULE` 补全与会议链接提取**：补齐 `FREQ=MONTHLY` / `FREQ=YEARLY` 重复规则展开；提取腾讯会议/飞书/钉钉/Teams/Zoom/Meet/Webex 会议链接；
   - **自动定时同步与实时刷新**：`DailyService` 增加后台 5 分钟自动同步（启动首次 + 定时轮询）及 `on_change` 回调，接线组件库「日程」左侧账号配置 UI（调用 `DailyService::set_calendar_accounts` + Windows 凭据管理器保存密码）。

3. **邮箱与验证码（`shell-island-mail`）**：
   - 接线 `MailService::set_accounts` / `set_account_secret` / `delete_account_secret` / `sync_all_now` 到组件库「邮箱与验证码」左侧配置面板；
   - 预置厂商配置模板：**谷歌邮箱 (Gmail)**、**Outlook / Microsoft 365**（明确提供 OAuth2/应用密码指引与状态提示）、**QQ 邮箱**、**网易 163 / 126**、**iCloud 邮箱**、**腾讯企业邮**、**自定义 IMAP**；
   - 修复 `use_windows_proxy` 读取 Windows 注册表 `Internet Settings\ProxyEnable` + `ProxyServer`；
   - 优化 IMAP 拉取（优先 `BODY.PEEK[HEADER]` + 文本/HTML/ICS 分段，跳过大附件）并增加 `on_change` 回调及 `mail_otp_enabled` 快捷验证码总开关。

4. **AI 额度、Agent 看板、剪贴板、蓝牙、网络延迟**：
   - **AI 额度**：接线 `AiHubService::upsert_account` / `delete_account` / `save_account_secret` 到组件库「AI 额度」左侧配置；修复 Claude/Codex 本地缓存 schema 解析；
   - **Agent 看板**：增强 `agent_probe_win.rs` 通过进程命令行识别由 `node.exe` 启动的 Claude Code / Codex CLI 以及 Antigravity / Cursor / Windsurf；
   - **剪贴板**：修复 `CopyClipItem` 复制 `ImageThumb` 时重建 `CF_DIB` 位图写入剪贴板；支持 `CF_HDROP` 文件列表捕获；
   - **无线设备**：`RefreshWireless` 联动调用 `OsServicesHub::refresh_bluetooth_devices_async()` 并消除启动竞态；
   - **网络延迟**：后台对代理端口/目标做轻量 TCP connect RTT 采样，提供真实 `latency_ms`。

---

### 4. 组件库（Widget Gallery → NanoIsland）1:1 左配置 / 右预览重构

彻底废弃 36 张假想“微缩组件卡片”（`ISLAND_CATALOG` 网格），改为**严格的 14 岛 1:1 配置与预览工作台**：

- **左导航侧栏（NanoIsland 分组）**：
  - 根项：**全部岛概览与排序**（列出全部 14 个真实岛的启用开关与轮播上/下移排序，右侧显示完整胶囊与展开轮播预览）。
  - 14 个子项严格一一对应 14 个真实岛（媒体与歌词、日程、待办、健康提醒、置物架、剪贴板、邮箱与验证码、AI 额度、Agent 看板、系统性能、无线设备、网络与代理、IM 消息、隐私守护）。
- **选中任意一个岛时，主工作区严格分为两栏**：
  - **左栏（该岛专属配置面板）**：
    - 顶卡：启用该岛开关 + 轮播排序上/下移 + 该岛关联的常驻胶囊槽开关；
    - 专属功能表单（与真实后端持久化 & 服务联动）：
      - **媒体与歌词**：媒体源控制（全部 / 仅音乐播放器 / 指定源）、展开歌词开关、岛上单行歌词开关、歌词字号（小/标准/大）、歌词时间偏移（`-3000ms ~ +3000ms` 步进 + 归零）、在线歌词补全开关；
      - **邮箱与验证码**：已接入邮箱账号管理（连接状态/同步/删除）+ 快捷接入表单（一键切换 Google Gmail / Outlook / QQ 邮箱 / 163 / iCloud / 自定义 IMAP，填邮箱+密码/授权码+系统代理开关+「接入并同步」）+ 是否启用快捷验证码开关、仅验证码通知、自动隐藏时长（30/60/300s）、操作同步回服务器；
      - **日程**：已接入日历源列表 + 快捷接入表单（飞书 CalDAV / 企业微信 Exchange / 钉钉 CalDAV / iCloud / 自定义 CalDAV，自动预填端点+账号+密码+「接入并同步」）+ 会议提前提醒时间（5/15/30 分钟）+ 常驻农历开关；
      - **待办 / 健康 / 置物架 / 剪贴板 / AI 额度 / Agent 看板 / 系统性能 / 无线设备 / 网络与代理 / IM 消息 / 隐私守护**：各自展示精准对应的开关、阈值、账号接入（AI 额度）与分客户端开关（IM 消息），**零无关假卡片**。
  - **右栏（该岛实时预览区）**：
    - 顶部模式切换（紧凑胶囊 / 展开卡片 / 液桥预览）+ 该岛实时交互渲染预览；左侧修改任何配置（如歌词字号、开关歌词、切换单行歌词、启用/关闭快捷验证码、开关 IM 预览、调整低电量阈值），右侧立即所见即所得反映。

---

## 三、多 Agent 任务拓扑拆分（DAG）

严格按 Crate 依赖层级与文件独占权拆分，确保并行零冲突：

```mermaid
flowchart TD
    S0["Stage 0: 契约与持久化基础\n(shell-island-core + shell-win32)"]
    B1["Stage 1-A: IM/歌词/蓝牙后端\n(shell-island-sense)"]
    B2["Stage 1-B: 日程CalDAV/EAS后端\n(shell-island-daily)"]
    B3["Stage 1-C: 邮箱代理/分段同步后端\n(shell-island-mail)"]
    B4["Stage 1-D: AI探针与剪贴板图片\n(shell-island-ai + shelf)"]
    U1["Stage 2-A: 媒体图2 UI + 14个独立岛视图\n(shell-ui/src/island/*)"]
    U2["Stage 2-B: 组件库1:1左配置右预览\n(shell-ui/src/popover/gallery_island* + i18n)"]
    A1["Stage 3-A: OS服务与Island宿主接线\n(shell-app/os_services + island_window + attention)"]
    A2["Stage 3-B: 组件库桥接/设置页/Studio\n(shell-app/widgets + settings_window + studio)"]
    V["Stage 4: 全量编译/Clippy/单测/架构门禁/三态视觉验收与迭代修复"]

    S0 --> B1 & B2 & B3 & B4 & U1 & U2
    B1 & B2 & B3 & B4 & U1 --> A1
    U1 & U2 & A1 --> A2
    A2 --> V
```

### 各任务节点文件独占清单与验收标准

| 阶段 & 任务 ID | 负责文件范围 | 核心交付物 | 阶段验收命令 |
| :--- | :--- | :--- | :--- |
| **Stage 0** (`T0-core-prefs`) | `shell-island-core/src/*`, `shell-win32/src/dock_store/island_preferences.rs` | 14 岛 `IslandModuleId` 与 `DEFAULT_PAGE_ORDER`；删除 `desk_hub` 默认挂载；新增媒体/歌词/邮箱OTP/IM分应用/健康/独立岛开关配置与 v2→v3 迁移；扩展 `IslandMediaActivity`/Account Summary 契约 | `cargo gc test -p shell-island-core`; `cargo gc test -p shell-win32 --lib island_preferences` |
| **Stage 1-A** (`T1-sense`) | `shell-island-sense/src/*` | IM 托盘隐藏窗检测、微信4.x/飞书/QQ 安全唤起、`wpndatabase.db` 反查、`EvtSubscribe` 唤醒助手、按客户端过滤开关、在线歌词多行解析与偏移匹配、无线设备状态防重置 | `cargo gc clippy -p shell-island-sense --tests -- -D warnings`; `cargo gc test -p shell-island-sense` |
| **Stage 1-B** (`T1-daily`) | `shell-island-daily/src/*` | CalDAV `PROPFIND` 发现 + Digest + multiget；企微 EAS 14.0 WBXML `eas_wbxml.rs`；ICS `MONTHLY`/`YEARLY` + 会议链接提取；5 分钟后台定时同步 + `on_change`；账户列表摘要与删改接口 | `cargo gc clippy -p shell-island-daily --tests -- -D warnings`; `cargo gc test -p shell-island-daily` |
| **Stage 1-C** (`T1-mail`) | `shell-island-mail/src/*` | Windows 注册表系统代理读取；轻量 `BODY.PEEK` 分段抓取；`otp_enabled` 开关遵循；`on_change` 回调；账号状态/测试连接接口与 Outlook 清晰引导 | `cargo gc clippy -p shell-island-mail --tests -- -D warnings`; `cargo gc test -p shell-island-mail` |
| **Stage 1-D** (`T1-ai-shelf`) | `shell-island-ai/src/*`, `shell-island-shelf/src/*` | AI 额度 Claude/Codex 真实缓存解析 + Node CLI Agent 命令行识别 + 账号摘要接口；剪贴板 `CF_DIB` 图片还原复制 + `CF_HDROP` 捕获 | `cargo gc clippy -p shell-island-ai -p shell-island-shelf --tests -- -D warnings`; `cargo gc test -p shell-island-ai`; `cargo gc test -p shell-island-shelf` |
| **Stage 2-A** (`T2-island-ui`) | `shell-ui/src/island/*` | 图 2 媒体页（左右分栏+底栏`词/上/播/下/岛上歌词/音量`+进度条拖动）+ 单行岛上歌词胶囊；拆分并重构 14 个独立岛视图（待办/日程支持真输入框、邮箱 OTP 左右分栏、健康环等）；彻底移除 `desk_hub` 关联 | `cargo gc clippy -p shell-ui --tests -- -D warnings`; `cargo gc test -p shell-ui --lib island` |
| **Stage 2-B** (`T2-gallery-ui`) | `shell-ui/src/popover/gallery_island*`, `shell-ui/src/popover/gallery_window*`, `shell-ui/src/i18n/*`, `shell-ui/tests/*` | 移除 36 张假卡片；侧边栏 1:1 映射 14 个岛；左栏为每岛专属配置表单（含媒体源/歌词字号/偏移、邮箱 Gmail/Outlook/QQ 登录与快捷验证码、日历飞书/企微/钉钉接入、AI 账号、IM 开关等），右栏实时预览；全量合规零 `srgb_rgba(`、必填 `.role`+`.label`、单文件 < 1000 行 | `cargo gc clippy -p shell-ui --tests -- -D warnings`; `cargo gc test -p shell-ui` |
| **Stage 3-A** (`T3-app-core`) | `shell-app/src/os_services/*`, `shell-app/src/island_window/*`, `shell-app/src/state/dock/attention.rs`, `shell-app/src/app/event_loop/os_hub.rs`, `shell-app/src/state/runtime/island.rs` | SMTC 真实进度/Seek/源过滤 + 封面主色 + 在线歌词接线；IM 闪动 exe 兜底 + UIPI 放行 + WPN `EvtSubscribe` 实时刷新；消除蓝牙/IM 启动竞态 + WinRT 蓝牙刷新；网络代理 RTT 探测；14 岛 Hub 调度与账号 CRUD 运行时桥接 | `cargo gc check -p shell-app` |
| **Stage 3-B** (`T3-app-gallery`) | `shell-app/src/widgets/island_bridge.rs`, `shell-app/src/widgets/gallery.rs`, `shell-app/src/settings_window/island_pages.rs`, `macos-kit-studio/src/pages/nano_island.rs` | 全部新增偏好双向投影；组件库左侧账号保存/删除/测试同步回调闭环；同步更新 Studio 与离线 `--snap` 场景 | `cargo gc clippy -p shell-app -p macos-kit-studio --tests -- -D warnings`; `cargo gc test -p shell-app` |
| **Stage 4** (`T4-verify`) | 全工作区 | 逐 crate `clippy -D warnings` + `test` + `architecture_lints` + `check --workspace` + `--snap` 亮/暗/Reduce Transparency 视觉检查；若发现任何缺陷则继续派发修复 Agent 直至全部达标 | 全部绿灯 + 三态视觉人工审查通过 |

# 更新日志 / Changelog

All notable changes to **NanoDock (`rune-mac-shell`)** are documented in this file.

---

## [v0.3.4] - 2026-12-30

# NanoDock v0.3.4 发布公告

## 重点特性与问题修复

- **NanoIsland 灵动岛健康提醒、大写锁定 HUD 与居中稳定性修复**：
  - **健康提醒开关与浮窗关闭修复**：同步设置页「健康提醒」总开关至饮水/久坐/护眼计时器，关闭开关时立即清除当前活跃与排队提醒并在重开时重置倒计时；点击浮窗操作按钮或健康页打卡时立即乐观关闭并消除回调回推竞态。
  - **大写锁定提示即时跟手**：将输入 HUD（`CapsLock` / 输入法）状态采样独立为 50ms 零分配快周期（其余传感器保持原低功耗周期），自动覆盖过期未消费的同类提示，连续快速切换大写锁定时立即抢占并保持浮窗可见无闪烁。
  - **灵动岛居中防漂移**：修复灵动岛形态切换时的中心偏移问题并优化 CI LTO 构建配置。
- **高频连按 Win 键防穿透加固**：
  - 为单按 Win 键关闭 Nano 开始菜单补齐关闭保护窗（`280ms`）并同步至跨进程 `--win-key-relay` 中继共享内存与本地守卫；拆分挂起状态清理避免焦点切换误清护盾；保持 `mask_in_flight` 覆盖 `SendInput` 排空期并对连按触发做去抖合并，杜绝疯狂连按 Win 键弹出原生开始菜单/任务栏。
- **Dock 栏多窗口还原策略与壁纸折射修复**：
  - **多窗口应用优先还原主窗口**：修复同一快照或跨帧分批最小化多窗口应用时 `minimized_seq` 顺序反转导致总是还原最后一个次级窗口的问题，再次点击 Dock 图标稳定还原主应用窗口。
  - **超范围壁纸 Dock 折射精准裁切**：WIC 解码保留 EXIF 旋转后的原始像素尺寸用于 `Center`/`Tile` 定位，并将采样坐标严格限制在显示器可见画布内，避免超范围壁纸把屏幕底部被藏起的画面反射进 Dock。
- **NanoFiles v2 升级与默认文件夹接管完善**：
  - **NanoFiles 核心模块升级**：交付 FS v2 与虚拟文件系统后端、高速检索（SR）与异步快 I/O（OP）、QuickLook 预览（QL）与审计加固。
  - **默认文件管理器接管闭环**：开启「设为默认文件管理器」时自动联动开启外部文件夹与「在文件夹中显示」拦截（支持后续单独关闭），使 AI 工具与 Electron 应用打开文件夹即时接入 NanoFiles；补齐 `Folder\shell` 可逆默认 verb 覆写，宽容处理含空格/多余参数的 shell 传参并规范化 `/select` 尾部斜杠路径比对。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.3.4-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.3.4-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.3.4 Release Notes

## Highlights & Bug Fixes

- **NanoIsland Health Reminders, CapsLock HUD & Centering Fixes**:
  - **Health Reminder Toggle & Dismissal Fix**: Wired `enable_health` directly into water, sedentary, and eye-care reminder timers; disabling immediately clears active and queued health alerts, re-enabling starts fresh countdowns, and clicking toast action or health page ack controls dismisses banners immediately without race re-pushes.
  - **Instant CapsLock HUD Preemption**: Decoupled `InputHud` polling onto a zero-allocation 50ms fast cadence while keeping heavier sensors on their regular interval, superseded stale queued CapsLock/IME banners, and kept consecutive `InputHud` swaps visibly responsive without blanking back to zero opacity.
  - **Centering & CI Build Tuning**: Fixed island center drift and tuned CI LTO build settings.
- **Rapid Win-Key Mash Protection**:
  - Added a symmetric `280ms` close-pending swallow window mirrored into `--win-key-relay` shared memory and child-local state, prevented focus-shift stale recovery from wiping active rapid-mash guards, held `mask_in_flight` across the `SendInput` settle pause, and coalesced/debounced burst toggle dispatches.
- **Dock Multi-Window Restore & Oversized Wallpaper Reflection Fixes**:
  - **Primary Window Restore Priority**: Fixed same-frame and split-frame batch minimization ordering in `DockWindowSeqTracker` so clicking a minimized multi-window app on the Dock reliably restores its primary main window instead of the last secondary window.
  - **Visible-Canvas Wallpaper Sampling**: Preserved EXIF-oriented source dimensions for `Center`/`Tile` placement and clamped wallpaper sampling strictly within visible monitor bounds so off-screen hidden bottom artwork never leaks into Dock Liquid Glass reflections.
- **NanoFiles v2 & Complete Default Folder Handler Takeover**:
  - **NanoFiles v2 Delivery**: Shipped FS v2 & VFS backends, SR search & OP fast I/O, and QuickLook preview with audit hardening.
  - **Seamless Folder & AI-Tool Takeover**: Enabling Default File Manager now automatically links external folder and reveal handoff (still individually configurable), added reversible `Folder\shell` default verb registration, made `--nanofiles-folder` argument parsing resilient to unquoted space-split paths, and normalized trailing slashes on `/select` reveal comparisons.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.3.4-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.3.4-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.3.3] - 2026-12-28

# NanoDock v0.3.3 发布公告

## 重点特性与问题修复

- **NanoIsland 灵动岛显示方式重构、应用/游戏屏蔽列表与双屏隔离**：
  - **灵动岛显示方式三态整合**：将原「无活动时自动隐藏」与「全屏应用或游戏时隐藏」整合为「灵动岛显示方式」（默认隐藏 / 默认显示 / 仅应用全屏或游戏时隐藏），在常驻展示与边缘触发条收起之间自由切换。
  - **应用全屏/最大化屏蔽列表（不显示触发条）**：移除原「前台窗口最大化时自动避让」，改为带独立总开关的「在以下应用全屏/最大化时屏蔽灵动岛（不显示触发条）」。开启后自动扫描 Steam、Epic、系统卸载列表及桌面/开始菜单快捷方式中的已安装游戏，并结合运行时游戏进程、3D 游戏引擎窗口类与独占 D3D 状态自动识别；支持用户选择或拖入 `.exe`/`.lnk` 手动添加应用、移除任意条目以及一键恢复已移除的自动识别游戏。
  - **双屏全屏隔离修复**：修复双屏场景下某块屏幕存在全屏/最大化应用或全局 QUNS 全屏状态时，另一块屏幕灵动岛被误隐藏/误屏蔽的问题；修复「跟随鼠标所在屏幕」策略下从全屏显示器切回正常显示器时未能即时解除屏蔽的问题。
  - **AI 额度看板增强**：新增 Codex 本地只读限额窗口探测（读取 `~/.codex` 限额文件与近期会话 `rate_limits`）。
- **台前调度（Stage Manager）与窗口切换体验修复**：
  - 修复截图让位退出竞态及覆盖层 Z-order 置顶自愈问题。
  - 精细化无边框非白名单全屏应用与真实游戏判定，修复快速 `Alt+Tab` 切回时被过渡保护吞掉及陈旧最大化标志误判的问题。
- **菜单栏级联子菜单、托盘交互与 Dock 栏归并修复**：
  - **级联子菜单零闪烁展开**：预分配子菜单透明画布包络并保持空白区域点击穿透，展开/切换/收起子菜单不再触发 HWND 与 SwapChain 重建。
  - **托盘拖拽与任务栏守护**：优化托盘图标拖拽排序期间空折叠/固定区占位与展开过渡；隐藏系统原生任务栏时记录托盘窗口原置顶状态并在退出、热切换及 `--restore` 时完整恢复。
  - **Dock 栏应用归并精准化**：隔离共享父目录（如公共软件安装根目录）下互不相关的同级应用，避免误绑定到同一 Dock 固定图标，同时保留合法嵌套子目录应用的正确归并。
- **桌面小组件画布定位与拖拽平滑度优化**：
  - 修复桌面小组件从遮挡休眠唤醒时的画布原点漂移问题，拖拽结束后等待位置弹簧与冷却完成再收缩画布，消除收尾跳变。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.3.3-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.3.3-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.3.3 Release Notes

## Highlights & Bug Fixes

- **NanoIsland Display Mode Overhaul, App/Game Shield List & Multi-Monitor Isolation**:
  - **Unified 3-Mode Display Policy**: Replaced the separate "Auto-Hide When Idle" and "Hide in Fullscreen" toggles with a single **Island Display Mode** selector (**Hidden by Default** / **Shown by Default** / **Hide in Fullscreen / Games**).
  - **Per-App Fullscreen & Maximized Shielding (No Trigger Bar)**: Replaced blanket maximized avoidance with an opt-in **Shield Island for Listed Fullscreen / Maximized Apps (No Trigger Bar)** section. Automatically discovers installed games (Steam, Epic, Uninstall registry, and shortcuts) alongside live game executables, 3D game-engine window classes, and exclusive D3D fullscreen; users can add `.exe`/`.lnk` apps via picker or drag-and-drop, dismiss individual items, or restore dismissed auto-detected games.
  - **Dual-Monitor Fullscreen Isolation Fix**: Scoped system-wide `SHQueryUserNotificationState` (`QUNS`) strictly to the active fullscreen/foreground monitor and fixed Follow-Cursor monitor switches out of a shielded display so a fullscreen app on one display never hides NanoIsland on another display.
  - **AI Quota Enhancement**: Added read-only local Codex quota window probing from `~/.codex` limit files and recent session `rate_limits`.
- **Stage Manager & Window Switching Stability**:
  - Fixed screenshot-yield exit races and topmost overlay Z-order self-healing.
  - Refined borderless fullscreen game vs. non-game detection and fixed fast `Alt+Tab` return suppression and stale maximize flag inheritance.
- **MenuBar Submenus, Tray Dragging, Taskbar Guard & Dock App Matching**:
  - **Zero-Resize Cascading Submenus**: Pre-allocated transparent submenu envelopes with click-through margins so expanding, switching, and collapsing submenus requires zero HWND or SwapChain rebuilds.
  - **Tray Drag & Taskbar Z-Order Restore**: Improved empty drop-zone spacing during tray icon drag reordering and recorded pre-demotion `WS_EX_TOPMOST` state when cloaking native tray windows for clean restoration on exit or `--restore`.
  - **Accurate Dock Slot Binding**: Prevented unrelated sibling apps under shared parent directories from binding to the same pinned Dock slot while preserving nested helper/version directory matching.
- **Desktop Widget Canvas Origin & Drag Settle Polish**:
  - Pinned live wake canvas origin to actual HWND bounds without drift and waited for position spring settle + cooldown before contracting widget canvases after drag.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.3.3-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.3.3-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.3.2] - 2026-12-27

# NanoDock v0.3.2 发布公告

## 重大升级与重点修复

- **桌面小组件全面重构（液态玻璃一致性、原地编辑与独立设置窗口）**：
  - **统一液态玻璃光学质感**：桌面小组件全面对齐 Dock 栏的液态玻璃材质与边缘透镜折射效果，并同步支持亮色、暗色与 Reduce Transparency 视觉降级模式。
  - **独立小组件设置中心**：新增独立桌面小组件设置窗口（对标 NanoDock 总设置窗口的双栏导航设计），按当前桌面组件自动组合页签，将低频配置与卡片高频操作清晰分离。
  - **内置小组件功能性与原地可编辑性升级**：修复剪贴板快捷翻译链路；升级行情观察小组件（支持美股 / A 股切换、板块与自选股票代码配置）；今日待办与快速备忘录支持在卡片上直接进行增删查改（含内置行内编辑器与实例级独立 KV 存储）；修复今日待办中号 / 大号卡片右侧编辑与删除按钮被长标题挤出边缘裁剪的问题。
- **NanoIsland 灵动岛键盘输入、动效与生态增强**：
  - 修复灵动岛内「日程」与「待办」页面输入框无法正常键入文字和创建条目的焦点与输入路由问题。
  - 升级 NanoIsland 灵动岛动效系统与液态桥接（Liquid Bridge）过渡表现，新增天气视觉卡片与 NanoPet 桌面宠物，优化邮件 OTP 与 IM 感知能力，并在空闲 30 秒后自动收缩画布降低常驻显存占用。
- **控制中心、通知中心与全屏启动台（Launchpad）流畅度与稳定性修复**：
  - **浅色模式完整适配**：修复控制中心与通知中心在浅色主题下强行使用深色极性的问题，补齐 `CenterMist` 浅色着色与主题切换即时刷新。
  - **彻底消除通知中心卡死与死锁**：将 Win32 窗口、DPI、`CenterMist` 与失焦守卫操作移出 `PopoverController` 互斥锁，改为独立 STA 线程提取 Shell 图标、WinRT 通知超时 + SQLite 兜底及异步持久化。
  - **全屏启动台丝滑翻页**：采用容器级平移弹簧与轻量原生玻璃表面，提前初始化窗口尺寸避免重复 SwapChain 重建，复用热图标句柄并预加载下一页内容，显著消除打开与翻页卡顿。
- **微内核架构演进、内存显存大瘦身与独立工具进程（`nanodock-tools.exe`）**：
  - 完成 Northstar 微内核与 9 大垂直特性 Crate 解耦（`nano-i18n`、`nano-shell-api`、`nano-shell-core`、`nanodock-app` 及 `feat-*` 系列），`NanoDock.exe` 内嵌图标、版本元数据与 Per-Monitor V2 DPI 清单。
  - 落地三阶段内存/显存优化：进程级共享多线程 `ID3D11Device`、台前调度 30s 与启动台 60s 空闲 GPU 释放、桌面小组件紧致 Union AABB 裁剪与 20s 遮挡休眠、脚本 VM 休眠与 LRU 缓存、图标像素表去重。
  - 新增独立按需工具进程 **`nanodock-tools.exe`**（已集成到安装包与便携包），将重型工具与常驻桌面壳进程解耦，关闭后即时归还内存。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.3.2-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.3.2-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.3.2 Release Notes

## Major Highlights & Bug Fixes

- **Desktop Widgets Overhaul (Liquid Glass Parity, Inline Editing & Unified Settings)**:
  - **Dock-Matched Liquid Glass Optics**: Aligned desktop widget cards with the Dock's liquid glass material and edge lens refraction pipeline across Light, Dark, and Reduce Transparency modes.
  - **Standalone Widget Settings Window**: Added a dedicated desktop widget settings window modeled after NanoDock's main Preferences shell, grouping active desktop widgets into sidebar pages so low-frequency settings stay separated from daily card interactions.
  - **Widget Functionality & Inline Editing**: Repaired Clipboard Quick Translate; upgraded Stocks & Crypto with US/A-share switching, sector filtering, and custom watchlists; added direct on-card CRUD editing (inline editor + instance-scoped KV storage) for Today's Todos and Quick Notes; and fixed trailing Edit/Delete buttons overflowing out of Medium/Large Todo cards.
- **NanoIsland Keyboard Input, Motion & Companion Upgrades**:
  - Fixed keyboard focus and text input routing in NanoIsland's Calendar and Todos pages so new events and tasks can be typed and created reliably.
  - Upgraded NanoIsland's motion engine and liquid-bridge canvas transitions, added the weather visual card and NanoPet companion, refined mail OTP & IM sensing, and introduced 30s idle canvas shrinking to reduce resident VRAM.
- **Control Center, Notification Center & Launchpad Stability and Performance**:
  - **Light Theme Parity**: Removed forced-dark overrides in Control Center and Notification Center, adding light-mode `CenterMist` tinting and instant theme-switch backdrop refresh.
  - **Eliminated Notification Center Hangs & Deadlocks**: Moved Win32 window, DPI, `CenterMist`, and outside-click dismiss operations outside `PopoverController` locks, routed Shell icon extraction to a dedicated STA worker, bounded WinRT notification waits with SQLite fallback, and persisted dismissals asynchronously.
  - **Stutter-Free Fullscreen Launchpad**: Switched paging to container-level spring translation with lightweight native glass surfaces, initialized fullscreen dimensions prior to `show()`, preserved warm icon texture handles across releases, and added next-page hydration lookahead.
- **Microkernel Architecture, Memory Footprint Reduction & Out-of-Process Tools (`nanodock-tools.exe`)**:
  - Completed the Northstar microkernel decomposition (`nano-i18n`, `nano-shell-api`, `nano-shell-core`, `nanodock-app`, and 9 vertical `feat-*` crates) with embedded app icon, version info, and Per-Monitor V2 manifest on `NanoDock.exe`.
  - Delivered Phase 1–3 RAM & VRAM reductions: process-wide shared BGRA `ID3D11Device`, idle GPU release for Stage Manager (30s) and Launchpad (60s), tight Union AABB widget surfaces with 20s occlusion parking, widget VM hibernation + LRU cache, and shared icon payload deduplication.
  - Shipped the on-demand out-of-process tool binary **`nanodock-tools.exe`** (bundled in both installer and portable archives) so heavy tools reclaim memory immediately on exit.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.3.2-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.3.2-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.3.1] - 2026-12-25

# NanoDock v0.3.1 发布公告

## 重点修复与体验优化

- **台前调度与窗口最小化/还原动画平滑修复**：
  - 修复点击台前调度窗口展开落地后出现抖动或闪烁的问题：激活前排窗口时改用 `HWND_TOP` 替代 `HWND_TOPMOST -> HWND_NOTOPMOST` 脉冲以避免穿透飞行覆盖层，并将窗口完成恢复后的覆盖层等待上限收紧至 `80 ms`，消除静止窗口长时间滞留后的跳变。
  - 修复窗口最小化到台前调度或 Dock 栏（以及从 Dock 栏还原）时出现原窗口视图短暂残留的问题：台前调度 Frame 0 刷新后立即触发隐藏并在异步最小化完成前短时原位覆盖；Dock Genie Path B 最小化增加非阻塞原位覆盖等待，并对非 `WS_EX_NOREDIRECTIONBITMAP` 窗口采用 `80 ms` 快速交接。
  - 移除关闭桌面最后一个窗口时自动弹开台前调度中窗口的逻辑，关闭后干净保持空桌面。
  - 修复启用台前调度且已有窗口打开时，打开小组件库窗口直接退入台前调度侧边栏的问题，确保内置窗口始终正确前置呈现。
- **微信等关闭到托盘应用从 Dock 点击可靠唤起**：
  - 全面升级 Dock 后台托盘唤醒链路（`send_tray_wake_click`）：补齐代理回调学习、反应观察、未知版本 `NOTIFYICON_VERSION_4` 自动重放与缓存、UIA `NotifyIconView` 与 Explorer `ToolbarWindow32` 回退转发，达到与直接点击系统托盘图标一致的唤起成功率。
  - 增强托盘进程与安装目录子进程匹配，并在菜单栏托盘缓存未命中时按需补扫系统托盘项，修复微信（`Weixin.exe`）及其他托盘常驻应用关闭窗口后从 Dock 点击无响应的问题。
- **NanoIsland 灵动岛与小组件库预览打磨**：
  - 为灵动岛展开态右上角操作按钮（保持展开/取消置顶、拆离悬浮、组件工坊、灵动岛设置、收起灵动岛）及翻页控件补充 macOS 风格悬停文字提示（Tooltip），降低新手上手成本。
  - 优化小组件库中的灵动岛预览：修正紧凑岛各常驻槽位宽度估算并按预览舞台宽度动态约束，解决信息过多挤出胶囊的问题；预览区隐藏外部 IM 消息侧翼胶囊以防遮挡；展开动画期间将内容层与目标宽度同步夹紧至预览画布，消除内容先偏移裁切再跳回正常的异常。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.3.1-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.3.1-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.3.1 Release Notes

## Bug Fixes & UX Refinements

- **Stage Manager & Window Minimize/Restore Animation Polish**:
  - Fixed post-landing flicker/jitter when expanding windows from Stage Manager by switching leader activation to `HWND_TOP` (never piercing the topmost flight cover overlay) and tightening post-restore cover hold to `80 ms` once `!IsIconic` is confirmed.
  - Eliminated residual real-window ghosting during minimize/restore in both Stage Manager and Dock Genie: outgoing Stage Manager windows now cloak immediately after Frame 0 `DwmFlush()` with a short pre-takeoff iconic hold, while Genie Path B holds a brief non-blocking pre-minimize cover and uses a fast `80 ms` restore handoff for standard DComp windows.
  - Removed auto-opening of the next Stage Manager sidebar window when closing the last active desktop window so the desktop stays clean.
  - Fixed Widget Library (and other built-in NanoDock windows) retreating into the Stage Manager sidebar when opened while another window is active.
- **Reliable Dock Wake for Close-to-Tray Apps (WeChat & Others)**:
  - Upgraded `send_tray_wake_click` to match direct tray-click reliability: full callback resolution and proxy re-registration, reaction verification, automatic `NOTIFYICON_VERSION_4` replay and caching, and UIA / Explorer `ToolbarWindow32` fallback without moving the cursor.
  - Added install-directory tray matching and on-demand tray enumeration fallback when the MenuBar tray cache misses, restoring Dock-click wake for WeChat (`Weixin.exe`) and similar close-to-tray apps.
- **NanoIsland Tooltips & Widget Library Preview Fixes**:
  - Added macOS-style hover tooltips to NanoIsland's top-right action buttons (Keep Expanded / Unpin, Detach Floating, Widget Workshop, Island Settings, Collapse) and pagination controls.
  - Refined the Widget Library NanoIsland preview: calibrated compact resident slot width estimates and stage-safe width budgets so pills never overflow, suppressed the external IM side-wing capsule in preview to prevent occlusion, and clamped expanded morph layers to the preview canvas width so expansion matches the desktop island with zero offset snap.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.3.1-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.3.1-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.3.0] - 2026-12-24

# NanoDock v0.3.0 发布公告

## 重大新特性与体验升级

- **全新 NanoIsland v3 灵动岛系统（14 页面全生态协同）**：
  - 全新推出 **NanoIsland 灵动岛**，支持顶部胶囊、边缘刘海（Edge Notch）与分离悬浮窗（Detached Floating Pill）三种形态，内置 14 个独立功能页（媒体歌词、系统音量混音、文件暂存架、剪贴板历史、IMAP 邮箱与验证码、日程与重复待办、健康节律、AI 额度与编码 Agent 审批看板、系统性能、无线外设电量、网络与代理、IM 消息侧翼、隐私守护等）以及常驻信息栏与多形态皮肤（Liquid Glass、Classic、Obsidian、Cream、Cloud）。
  - 新增独立轻量级桥接程序 **`nanodock-bridge.exe`**（已纳入安装包与便携包），支持 Claude Code、Codex CLI、OpenCode 及终端长任务通过本地受保护命名管道向灵动岛推送实时审批卡片与状态提示。
  - 全面打磨媒体与同步歌词体验：右侧歌词分栏升级为**最多 5 行居中分层展示**（2 行上文 + 当前高光行 + 2 行下文，首尾自动补足并支持 `±0.5s` 偏移微调），支持「岛上歌词」顶部胶囊接管与仅图标快捷切换按钮，底部播放控制三键严格水平居中对齐，并新增每应用 WASAPI 音量混音面板。
- **核显光学渲染、台前调度与灵动岛深度性能优化**：
  - 全面优化核显（iGPU）与动画帧率：`macos-optical` 补齐 `liquid_bridge.wgsl` / `liquid_glass.wgsl` 的低开销核显分支（`OPTICAL_FLAG_LOW_COST_IGPU`），接通 `has_live_lens_frame`（透镜活跃时自动避免同区双重模糊叠加）、`set_lens_cache_footprint` 与 `set_animating`，大幅降低 Dock 缩放及动画期间的 GPU 带宽占用。
  - 修复分离浮窗退出全屏后命中区与毛玻璃丢失、Handoff 超时轮询残留及 `try_lock` 丢帧问题；全面消除主线程同步写盘（`ShellSettingsStore` 接入 200ms 防抖异步落盘，`ShelfService` 改为无锁快照后台持久化并移除常规 `sync_all`）。
- **全链路 P0 安全加固**：
  - `nanosearch-svc` 新增本地固定 NTFS/ReFS 卷白名单（阻断 UNC/物理设备打开）、`ERROR_PIPE_BUSY` 并发限流恢复（16 实例）与单客户端 `SubscribeUsn` 上限 32 去重。
  - `shell-appmgr` 提权路径防穿越/8.3 短名/重解析点校验，隔离区恢复路径约束，注册表备份恢复两阶段保护（拦截 IFEO / Winlogon / Services / Run），以及全部系统工具改走 `System32` 绝对路径。
  - `bridge_server` 重写为显式重叠 I/O（带超时、有界读取与 fail-closed ACL）；`shell-archive` 补齐全格式流式实时 ZipBomb 字节/膨胀率拦截、受控 RAR 解压及符号/硬链接拒绝。
- **架构解耦与工程基础设施升级（Wave 1 + 官网）**：
  - 抽离零 `unsafe` / 零平台依赖的 L0 底座 `nano-core`、`nano-config`（配置 SSOT + `ArcSwap` 无锁热读）及 `shell-gpu-preview`，移除 `shell-ui` 的 `wgpu` 依赖并建立 `shell-app` 公共库根，增量测试编译提速 80%+；补齐 24 个 crate 的 `clippy::too_many_lines` 门禁与 50 项架构红线。
  - 修复微信自隐藏窗口在激活时假死的问题，并上线全新 NanoDock 官方网站源码与 1:1 交互演示。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.3.0-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.3.0-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.3.0 Release Notes

## Major Features & Improvements

- **All-New NanoIsland v3 Dynamic Island Suite (14 Modular Pages)**:
  - Introduced **NanoIsland**, featuring Compact Pill, Edge Notch, and Detached Floating Window modes across 14 integrated pages (Media & Synced Lyrics, Per-App WASAPI Volume Mixer, File Drop Shelf, Clipboard History, Multi-Account IMAP Mail & OTP, Calendar & Todos, Health Rhythm, AI Quota & Coding Agent Approval Hub, System Performance, Wireless Peripherals, Network & Proxy, IM Wing Alerts, and Privacy Guard) with multiple visual styles (Liquid Glass, Classic, Obsidian, Cream, Cloud).
  - Shipped **`nanodock-bridge.exe`** (bundled in both installer and portable packages) enabling Claude Code, Codex CLI, OpenCode, and long-running terminal commands to stream interactive approval cards and completion alerts to NanoIsland over a user-scoped Named Pipe.
  - Refined Media & Synced Lyrics UX: upgraded the split lyrics panel to a **centered 5-line hierarchical view** (2 previous + highlighted active + 2 upcoming lines with automatic intro/outro fill and `±0.5s` sync offset), converted the Bar Lyrics toggle into a clean icon-only pill switch, centered the bottom transport controls symmetrically, and added a per-app WASAPI audio mixer.
- **iGPU Optical Pipeline, Stage Manager & NanoIsland Performance Optimization**:
  - Added `OPTICAL_FLAG_LOW_COST_IGPU` fast paths across `liquid_bridge.wgsl` and `liquid_glass.wgsl`, wired `has_live_lens_frame` (eliminating redundant double-blur overlap with `HostBackdropController`), `set_lens_cache_footprint`, and `set_animating` for smoother animations and lower GPU bandwidth on integrated graphics.
  - Fixed detached island suppression restore, handoff timeout cursor cleanup, and `try_lock` coalescing; eliminated UI-thread synchronous disk writes via 200ms debounced async `ShellSettingsStore` persistence and lock-free async `ShelfService` snapshots.
- **End-to-End P0 Security Hardening**:
  - Hardened `nanosearch-svc` with a local fixed NTFS/ReFS volume whitelist (blocking UNC/raw device access), bounded `ERROR_PIPE_BUSY` recovery, and per-client `SubscribeUsn` deduplication/cap (32).
  - Hardened `shell-appmgr` against path traversal, 8.3 short names, and reparse points; confined quarantine manifest restores; enforced two-phase protected registry restore checks (blocking IFEO/Winlogon/Services/Run); and pinned all system tools to absolute `System32` paths.
  - Rewrote `bridge_server` with explicit overlapped I/O, timeouts, bounded payload reads, and fail-closed DACLs; enforced real-time streaming `ZipBombPolicy` across all archive codecs, controlled RAR extraction, and symlink/hardlink rejection in `shell-archive`.
- **Architecture & Build Overhaul (Wave 1 + Official Website)**:
  - Extracted `#![forbid(unsafe_code)]` L0 crates (`nano-core`, `nano-config` with `ArcSwap` lock-free config reads) and `shell-gpu-preview`, stripped `wgpu` from pure `shell-ui`, introduced `shell-app/src/lib.rs` cutting incremental test compile times by >80%, and enforced 50 automated architecture lints across the workspace.
  - Fixed self-hidden WeChat windows freezing on reactivation and added the NanoDock official website with interactive 1:1 demos.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.3.0-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.3.0-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.2.6] - 2026-12-21

# NanoDock v0.2.6 发布公告

## 重点修复与体验优化

- **台前调度（Stage Manager）现代应用假死修复与侧边栏交互升级**：
  - 修复开启台前调度时微信 4.0（`Weixin.exe`）等使用 DirectComposition / 分层渲染子窗口（`MMUIRenderSubWindowHW`、`Intermediate D3D Window` 等）的应用出现窗口假死、无法点击与无法关闭的问题：扩展子窗口 DComp 检测改走最小化并保存坐标路径，并在切入活跃舞台、窗口重现、延迟隐藏与前台切换时增加 `active_stage` 保护与自动自愈恢复，彻底消除点击穿透（`WS_EX_TRANSPARENT`）及透明残留。
  - 优化台前调度侧边栏遮挡检测与全高边缘唤出体验：实时刷新活跃窗口与前台窗口边界（覆盖按钮最大化、`Win+Up` 与程序缩放），区分独占/全屏游戏（完全隐藏并暂停捕获）与普通最大化窗口（边缘平滑唤出、悬停防误收起与滞留状态自动清理）。
- **第三方应用拉起 NanoFiles 无缝接管与内置套件 Dock 图标升级**：
  - 修复从第三方应用打开文件夹时先闪现原生文件资源管理器随后闪退、未打开 NanoFiles 或闪退后才弹出 NanoFiles 的问题：为 `FolderHandler` 消息窗口放行跨权限 UIPI `WM_COPYDATA`（解决提权 `NanoDock.exe` 拦截普通权限 helper 导致误回退原生 Explorer），对被拦截的 Win11 `CabinetWClass` 叠加空区域预隐藏，在台前调度侧跳过交接中的临时 Explorer 窗口，并确保最小化的 NanoFiles 窗口先可靠恢复置顶再关闭原生窗口。
  - 为 Nano 套件内置应用（`NanoFiles`、`NanoMonitor`、`NanoSearch`、`NanoArchive`、`NanoAppManager`、`NanoWidgets`）新增高分屏 2x2 超采样 macOS 风格圆角矩形图标；支持运行中的 `NanoFiles` 自动绑定到 Dock 固定的文件资源管理器槽位，不再与 `NanoDock` 图标冲突或重复出现。
- **应用发现（`shell:AppsFolder`）、启动台与悬浮开始菜单打磨**：
  - 新增 `FOLDERID_AppsFolder`（`shell:AppsFolder`）虚拟目录枚举与低开销安装变更指纹检测，补齐 WinRT `PackageManager` 对 MSIX/UWP、Store 及 Squirrel/Centennial 应用的发现；打开启动台、悬浮开始菜单或添加应用时异步检查应用增删并自动刷新目录与 Spotlight 索引。
  - 悬浮开始菜单后台预热 Windows 账户名称与头像缓存，消除首次按 `Win` 键时的同步磁盘/Win32 I/O 卡顿；优化经典启动台全屏判定与系统工具索引过滤。
- **Dock 窗口扇形预览快捷操控、多屏零闪烁迁移与视觉细节优化**：
  - Dock 窗口扇形预览卡片右上角新增「最大化」与「关闭」快捷操作按钮，无需先切换窗口即可直接管理。
  - Dock 跨显示器迁移引入 `DWMWA_CLOAK` 原子隐藏与新屏首帧就绪解除机制（含超时自愈），彻底消除跨不同 DPI 屏幕迁移时的旧帧闪烁与缩放回弹。
  - 增强浅色模式下浮动菜单/弹窗液态玻璃背景衬色以确保暗色壁纸上的文字可读性（不改动 Dock 本体材质），修复跨 DPI 显示器通知弹窗缩放同步，并新增异常残留 `iMinAnimate == 0` 窗口动画状态自愈机制。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.2.6-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.2.6-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.2.6 Release Notes

## Key Fixes & Improvements

- **Stage Manager Modern-App Freeze Fix & Sidebar Interaction Polish**:
  - Fixed modern apps using DirectComposition / layered child render hosts (such as WeChat 4.0 `Weixin.exe` with `MMUIRenderSubWindowHW` or `Intermediate D3D Window`) becoming unresponsive and unclickable under Stage Manager: extended DComp detection to direct child windows so they use `MinimizedWithSavedRect` instead of layered click-through cloaking, and hardened active-stage transitions, deferred Frame-0 cloaks, and `WinForeground` self-healing so `WS_EX_TRANSPARENT` / zero-alpha cloaks can never remain stuck on an active window.
  - Refined Stage Manager sidebar occlusion and edge-wake behavior with live active/foreground bounds refresh (covering maximize buttons, `Win+Up`, and programmatic resizes), strict separation between fullscreen games and regular maximized windows, full-height edge wake zones, and automatic recovery from stale hover/expanded states.
- **Seamless External Folder Handoff to NanoFiles & Built-In Suite Dock Icons**:
  - Fixed opening folders from third-party apps flashing native Windows File Explorer and crashing/missing NanoFiles: allowed cross-integrity `WM_COPYDATA` via `ChangeWindowMessageFilterEx` on the `FolderHandler` message window (fixing elevated `NanoDock.exe` dropping medium-integrity helper forwards), added empty-region pre-cloaking (`SetWindowRgn`) for Win11 `CabinetWClass` handoffs, excluded in-flight Explorer handoffs from Stage Manager, and waited for minimized NanoFiles windows to visibly restore and come to the foreground before closing native Explorer.
  - Added 2x2 supersampled macOS-style squircle icons for NanoDock's built-in suite apps (`NanoFiles`, `NanoMonitor`, `NanoSearch`, `NanoArchive`, `NanoAppManager`, `NanoWidgets`) and bound running `NanoFiles` windows cleanly to a pinned File Explorer / Finder Dock slot without colliding with `NanoDock`.
- **`shell:AppsFolder` Discovery, Launchpad & Start Menu Improvements**:
  - Added `FOLDERID_AppsFolder` (`shell:AppsFolder`) enumeration and lightweight installed-app change fingerprinting to supplement WinRT `PackageManager` for MSIX/UWP, Store, and Squirrel/Centennial apps, triggering non-blocking catalog and Spotlight index refreshes whenever apps are installed or removed.
  - Background-prewarmed Windows user display name and avatar caching for zero-I/O first-open Nano Start Menu latency, and refined Classic Launchpad fullscreen detection and system-tools indexing.
- **Dock Window Fan Quick Actions, Flicker-Free Multi-Monitor Migration & Polish**:
  - Added quick Maximize and Close buttons to Dock Window Fan thumbnail cards for direct multi-window management.
  - Added `DWMWA_CLOAK` atomic migration cloaking with Phase-2 DPI/surface present synchronization (plus a safety deadline) to eliminate stale frames and DPI-rescale flashes when the Dock migrates across monitors.
  - Improved Light Mode popover/menu Liquid Glass readability over dark wallpapers without altering Dock glass, synchronized Toast Banner DPI scaling across mixed-DPI monitors, and added self-healing for leaked in-memory `SPI_GETANIMATION.iMinAnimate == 0` states.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.2.6-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.2.6-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.2.5] - 2026-12-20

# NanoDock v0.2.5 发布公告

## 重点修复与体验优化

- **NanoFiles 跨目录剪切粘贴与实时刷新全面修复**：
  - 修复在 NanoFiles 中使用 `Ctrl+X` 剪切文件后，单击目录再按 `Ctrl+V`（或在文件夹右键菜单中执行粘贴）无法将文件移动进目标目录的问题；增强系统剪贴板锁争用重试、`DROPEFFECT_MOVE` 位掩码识别、控制字符快捷键折叠以及剪切提交后的跨窗口状态清理。
  - 修复删除、移动、剪切粘贴、重命名与文件内容修改后未及时刷新显示的问题：所有文件变更完成后立即广播受影响目录，目录监听防抖降至 80ms 并引入有界最大等待防止连续写入饿死通知，同时扩展监听已展开子目录、多窗口跨实例同步、后台标签页标脏、搜索结果重跑、Home 最近文件刷新、Shell 扩展命令后刷新与窗口重获焦点刷新。
  - 缩略图、行内预览与 Quick Look 改为按 `(修改时间, 文件大小)` 戳记失效，修改或删除后即时更新；同路径重载保留列表滚动位置，避免滚动区重置。
  - 修复 `.docx` / `.xlsx` / `.pptx` 等 ZIP 容器格式文档被魔数误判为压缩包的问题，双击直接调用对应原生 Windows 应用打开。
- **全屏游戏冻结、台前调度联动与远控画面修复**：
  - 修复全屏游戏（含独占 D3D、切分辨率与反作弊保护游戏）触发主线程 CPU 飙升及台前调度左上角窗口堆积的问题；加入反作弊进程信息读取回退、全屏期间暂停 WGC 捕获与拓扑防抖，以及主线程自旋看门狗诊断。
  - 增强台前调度与壳层联动：第三方应用打开文件夹拉起 NanoFiles 时自动加入当前活跃舞台，保护菜单栏、Dock 与弹窗点击不被台前调度误关闭。
  - 修复远程桌面会话中 Dock 液态玻璃背后捕获到空白 WGC 帧的问题，以及通知弹窗阴影和间距区域阻挡鼠标穿透点击的问题。
- **安装器免 UAC 提权自启、更新器加固与 `Win` 键独立中继**：
  - 安装程序升级为管理员安装与无 UAC 弹窗提权开机自启任务，内置更新器新增独立更新提示窗口并支持自动提权静默拉起安装程序。
  - 新增独立进程 `WH_KEYBOARD_LL` `Win` 键中继（`--win-key-relay`），在 Nano 开始菜单获焦时零 `SendInput` 直接拦截二次 `Win` 键关闭，彻底杜绝原生开始菜单泄漏与修饰键卡死。
  - 压缩 NanoSearch 卷索引结构并强化快照 CRC32 校验，引入 mimalloc 内存回收与统一 `rune` 子模块补丁准备流程。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.2.5-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.2.5-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.2.5 Release Notes

## Key Fixes & Improvements

- **NanoFiles Cut-Paste into Folders, Real-Time Refresh & Office Document Handling**:
  - Fixed `Ctrl+X` followed by selecting a folder and pressing `Ctrl+V` (or choosing Paste from a folder's context menu) failing to move files into the selected folder; hardened Windows clipboard lock retries, `DROPEFFECT_MOVE` bitmask detection, control-character command shortcut folding, and cross-window cut-state clearing after commit.
  - Fixed directory views, thumbnails, and previews not refreshing promptly after delete, move, cut-paste, rename, or file modification: file operations now immediately emit affected directory change events, the watcher debounce is tightened to 80ms with bounded max-wait to prevent starvation under continuous writes, and refreshes now cover expanded outline subdirectories, sibling NanoFiles windows, background tabs, active searches, Home recent files, shell menu verbs, and window focus regain.
  - Keyed thumbnails, inline previews, and Quick Look by `(mtime, size)` so modified files reload immediately and deleted files dismiss cleanly, while preserving scroll offset on same-directory reloads.
  - Excluded ZIP-backed document/package containers (`.docx`, `.xlsx`, `.pptx`, etc.) from generic ZIP magic-byte archive interception so double-clicking opens their native Windows apps.
- **Fullscreen Game Freeze, Stage Manager Interop & Remote Session Fixes**:
  - Eliminated main-UI-thread CPU spin and Stage Manager top-left pile-ups during exclusive/borderless fullscreen and anti-cheat-protected games, adding anti-cheat process query fallbacks, WGC capture suspension on fullscreen monitors, post-fullscreen topology settle debouncing, and main-thread spin watchdog diagnostics.
  - Improved Stage Manager interop so NanoFiles windows opened from external apps join the active stage cleanly, and protected MenuBar/Dock/Popover clicks from premature dismissal.
  - Rejected empty WGC copies behind Dock glass in remote desktop sessions and allowed pointer clicks to pass through notification toast shadows and gaps.
- **Elevated UAC-Free Autostart Installer, Updater Hardening & Out-of-Process `Win`-Key Relay**:
  - Upgraded the Windows installer to admin install with UAC-free elevated scheduled-task autostart, added a dedicated in-app update prompt window, and enabled automatic UAC elevation fallback when launching silent updates.
  - Added an out-of-process `WH_KEYBOARD_LL` `Win`-key relay (`--win-key-relay`) that intercepts solo `Win` close toggles while Nano Start Menu holds focus with zero `SendInput`, preventing native Start Menu leakage and stuck modifiers.
  - Compacted the NanoSearch volume index with snapshot CRC32 validation, added mimalloc-backed memory trimming, and unified Rune submodule patch preparation across local, CI, and release builds.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.2.5-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.2.5-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.2.4] - 2026-12-20

# NanoDock v0.2.4 发布公告

## 重点修复与体验优化

- **彻底根治 `Win` 键开始菜单接管与 `Win+E` 修饰键卡死 / 吞键问题**：
  - 重构低级键盘钩子（`WH_KEYBOARD_LL`）状态机为零合成 `Win DOWN` 架构，并通过原子化释放序列屏蔽原生开始菜单激活，彻底解决打开 Nano 开始菜单后再次按 `Win` 键弹出原生菜单、偶发普通按键被识别为 `Win` 组合热键以及关闭 NanoFiles 瞬间按 `Win+E` 被吞键的问题。
- **修复内置更新器 HTTPS TLS 配置与自动更新崩溃问题**：
  - 显式配置内置更新器使用 Windows `native-tls`（Schannel）并强制 HTTPS，彻底解决 `nanodock-updater` 后台检查更新触发 `Rustls ... feature is not enabled` panic 导致原生任务栏回弹的问题。
- **NanoFiles 重命名、预览与交互体验优化**：
  - 修复按 `F2` 行内重命名及重命名弹窗时按 `Esc` 无法退出、点击外部空白无法退出的问题（列表/网格/分栏视图统一支持，文件重命名默认仅选中主干名）。
  - 新增文件行内快速预览、完善分栏视图与多窗口激活聚焦行为，并优化系统工具与 Windows 设置搜索索引。
- **系统通知归属、安全中心真实图标与 Dock 右键菜单升级**：
  - 蓝牙连接、可移动磁盘插入等系统告警在通知中心中的通知方名称改为「系统通知」（多语言本地化），不再显示为「NanoDock」。
  - Windows 安全中心通知改为提取系统真实盾牌图标（兼容 Win11 现代版 `Microsoft.SecHealthUI` 与传统安全中心组件），不再回退为单字母 `S`。
  - Dock 右键菜单新增「重启 NanoDock」与「退出 NanoDock」选项，并将 Dock 右键菜单单独升级为毛玻璃材质（不影响 Dock 本体、控制中心、通知中心或其他组件的液态玻璃材质）。
- **启动台、台前调度、托盘菜单与 NanoShot 综合打磨**：
  - 悬浮开始菜单新增内置搜索视图与导航，优化经典启动台与应用发现去重；改进多屏 Dock 合成、台前调度窗口过滤与托盘弹窗对齐，增强 NanoShot 历史记录浏览交互。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.2.4-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.2.4-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.2.4 Release Notes

## Key Fixes & Improvements

- **Eliminated `Win`-Key Start Menu Leakage, `Win+E` Dropped Hotkeys & Stuck `Win` Modifiers**:
  - Refactored the low-level keyboard hook (`WH_KEYBOARD_LL`) state machine to a zero-synthetic-`Win`-DOWN architecture with atomic mask release, permanently fixing native Start Menu popups on second `Win` press, dropped `Win+E` hotkeys immediately after closing NanoFiles, and stuck `Win` modifier keys turning ordinary keystrokes into shortcuts.
- **Fixed Built-In Updater HTTPS TLS Panic**:
  - Explicitly configured `ureq` to use Windows `native-tls` (Schannel) with HTTPS-only enforcement so background update checks in `nanodock-updater` never panic with `Rustls ... feature is not enabled` or trigger emergency native taskbar restoration.
- **NanoFiles Rename, Preview & Interaction Fixes**:
  - Fixed `F2` inline rename and rename modal dialogs ignoring `Esc` and outside blank-area clicks across List, Grid, and Columns views, with filename stem pre-selection.
  - Added inline file preview, refined Columns view and window activation focus, and expanded Windows Settings & system tools search indexing.
- **Notification Center Polish & Frosted Dock Context Menu**:
  - Changed system device alerts (Bluetooth connections, removable disk insertions) to report as localized "System Notification" (`系统通知`) instead of "NanoDock".
  - Extracted the real Windows Security shield icon for security notifications (supporting both modern Win11 `Microsoft.SecHealthUI` and legacy Security Health executables) instead of falling back to `"S"`.
  - Added "Restart NanoDock" and "Quit NanoDock" items to the Dock right-click menu and switched only Dock context menus to Frosted Glass without altering any other component's material.
- **Launcher, Stage Manager, Tray & NanoShot Refinements**:
  - Added integrated search view and navigation in the Floating Start Menu, refined app discovery and Classic Launchpad behavior, improved multi-monitor Dock compositing, Stage Manager window filtering, Electron/CEF tray menu alignment, and NanoShot history interactions.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.2.4-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.2.4-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.2.3] - 2026-12-19

# NanoDock v0.2.3 发布公告

## 重点修复与体验优化

- **彻底修复全屏应用与全屏游戏边缘误触弹出回桌面问题**：
  - 在全屏应用或全屏游戏运行时（涵盖独占全屏 `QUNS_RUNNING_D3D_FULL_SCREEN`、全屏/视频状态 `QUNS_BUSY` 及无边框全屏），全面屏蔽鼠标移至屏幕顶部/底部/侧边边缘自动唤出托盘、Dock、跨屏 Dock 召唤与底部 Home Indicator，避免拉起 `HWND_TOPMOST` 覆层导致游戏被迫退出全屏或切回桌面。
  - 修复热角检测在沉浸全屏模式下未同步抑制的问题，防止全屏游戏时误触屏幕角落（如“显示桌面”热角）直接跳转回桌面。
  - 修复托盘设置为“始终显示”时进入全屏未自动隐藏顶部托盘的问题；非全屏最大化窗口下的顶部/底部边缘唤出以及通过快捷键主动打开的菜单仍保持正常可用。
- **修复自动更新与覆盖安装期间的进程交接问题**：
  - 修复内置更新器启动安装程序后未真正触发退出（误调 `fast_exit` 钩子注册而非 `quit_shell`）的问题，现在更新前会立即优雅退出并恢复原生任务栏，避免旧进程滞留导致安装中途被迫关闭后又重新拉起。
  - 延迟 `Local\RuneMacShellReplaceEvent` 释放至 `ExplorerGuard` 卸载与原生任务栏/桌面恢复完全结束后，并延长覆盖安装脚本（`NanoDock.iss`）与新实例替换启动等待上限（8 秒 / 3 秒），彻底消除新旧实例交接竞态。
  - 增强 Release 模式异常退出与 panic 日志记录，发生异常退出、收到 `WM_CLOSE` 或实例替换信号时自动记录诊断信息至 `%TEMP%\rune-mac-shell.log`，便于快速定位问题。
- **悬浮开始菜单与系统接管打磨**：
  - 悬浮开始菜单底栏支持展示当前 Windows 用户的真实账户头像，并新增外部点击自动关闭守卫与焦点失焦稳定处理。
  - 延后 `SessionEnd` 恢复逻辑并补齐启动同步，修复重启后原生任务栏偶发回弹、`Win+E` 接管与默认文件管理器未自动生效的问题。
  - 加固 `Win` 键低级钩子修饰键防卡死与脱钩派发逻辑，修复触发快捷键乱码及底部 Dock 靠近无法唤出的问题。
- **性能、内存与界面交互全面修复**：
  - **NanoSearch 零拷贝索引共享**：将索引快照改为 `Arc<RwLock<VolumeIndex>>` 共享，彻底消除多份全量索引拷贝导致的 800–900 MB 内存飙升与 `nanosearch-coordinator` 满载 CPU 问题。
  - **NanoMonitor 进程树视图优化**：树状视图改为默认展开并支持折叠后显示隐藏子进程数量、搜索自动展开祖先链路、PID 复用成环兜底，以及硬件子页自动使用平铺榜单，彻底解决进程只显示少数几行的问题。
  - **控制中心与通知中心零闪烁与二次点击关闭**：延迟 `CenterMist` 显现至第 0 帧解遮蔽同帧，消除打开瞬间暗雾闪烁与同尺寸异步刷新抖动；同步钩子线程防重开时间戳并直接对齐 `PopoverController` 实际打开状态，确保再次点击控制中心/通知中心可靠关闭。
  - **左上角菜单文案修正**：将菜单与 Spotlight 内置命令中的「退出 Rune Shell」统一修正为「退出 NanoDock」。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.2.3-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.2.3-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.2.3 Release Notes

## Key Fixes & Improvements

- **Prevented Fullscreen Apps & Games from Ejecting to Desktop on Edge Hover**:
  - Suppressed mouse-edge reveal of the MenuBar, Dock, cross-monitor Dock summon, and bottom Home Indicator across all fullscreen monitors and immersive states (including `QUNS_RUNNING_D3D_FULL_SCREEN`, `QUNS_BUSY`, and borderless fullscreen), preventing `HWND_TOPMOST` overlay popups from kicking exclusive or flip-model fullscreen games back to the desktop.
  - Synchronized Hot Corner suppression with immersive fullscreen detection so corner gestures (such as Show Desktop) cannot accidentally minimize or interrupt fullscreen gameplay.
  - Fixed MenuBar failing to hide during fullscreen when MenuBar visibility is set to Always Show, while preserving normal edge-peek over non-fullscreen maximized windows and explicit keyboard shortcut triggers.
- **Hardened In-App Updater & Upgrade Process Handoff**:
  - Fixed a bug in the built-in updater where `rune::fast_exit(...)` only registered the exit hook instead of quitting the running shell (`rt.quit_shell()`), which could leave the previous instance alive until interrupted mid-upgrade.
  - Deferred releasing `Local\RuneMacShellReplaceEvent` until `ExplorerGuard` teardown and emergency taskbar/workarea restoration complete, and extended graceful shutdown timeouts in `NanoDock.iss` (3s → 8s) and replacement startup (1.5s → 3s) to eliminate instance handoff races.
  - Added release-mode diagnostic `WARN` logging to `%TEMP%\rune-mac-shell.log` for panics, unexpected `WM_CLOSE`, runtime errors, and instance replacement exits.
- **Floating Start Menu & Shell Takeover Polish**:
  - Added real Windows user account avatar loading in the Floating Start Menu footer, along with an outside-click dismiss guard and hardened focus-loss dismissal.
  - Deferred `SessionEnd` emergency restore and synchronized startup takeover states so native taskbar hiding, `Win+E` interception, and default file manager registration take effect automatically on launch.
  - Hardened the `Win`-key low-level hook against stuck modifiers via off-hook dispatch and fixed bottom Dock hover-summon reliability.
- **Performance, Memory & UI Interaction Fixes**:
  - **NanoSearch Zero-Copy Index Sharing**: Replaced full index clones with shared `Arc<RwLock<VolumeIndex>>`, eliminating the 800–900 MB memory spike and `nanosearch-coordinator` CPU storm.
  - **NanoMonitor Process Tree Overhaul**: Expanded tree view by default with collapsed descendant counts, search ancestor auto-expansion, PID-reuse cycle fallback, and flat tables on hardware tabs so all live processes remain visible.
  - **Zero-Flash & Reliable Re-Click Close for Control Center & Notification Center**: Deferred `CenterMist` reveal to Frame 0 uncloak, skipped redundant same-size backdrop re-syncs, synchronized hook-thread reopen guards, and reconciled MenuBar clicks against `PopoverController` live state.
  - **Branding Consistency**: Updated the top-left menu and Spotlight quit item from "Quit Rune Shell" to "Quit NanoDock".

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.2.3-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.2.3-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.2.2] - 2026-12-19

# NanoDock v0.2.2 发布公告

## 亮点更新

- **全新轻量化首次引导与内置更新器**：重构首次启动欢迎向导为纯矢量界面，引导阶段启用 NanoFiles 时将自动开启 `Win+E` 与快捷入口接管；内置应用内自动检查更新与 SHA-256 校验分发流程。
- **小组件创意工坊（Widget Workshop）**：支持在桌面小组件库中一键创建本地 `.rn` DIY 小组件、热重载实时调试与社区作品安全导入，同时完善安全弹出外接设备与 NanoFiles 文件管理体验。
- **全屏启动台液态玻璃与交互重塑**：
  - 分组展开全面升级为项目真实的液态玻璃材质，支持从原位丝滑展开至启动台中心并自动淡出背景图标，点击任意空白处（含分组图标间隙）即优雅回缩。
  - 分组网格升级为动态 `n×m` 布局（每行上限同步启动台列数设置，最多展示 4 行，超出可平滑向下滚动）。
  - 为启动台打开与关闭补齐快速过渡动画，移除应用图标右上角多余的蓝色标记，右键卸载直接联动 NanoAppManager，不再跳转系统设置。

## 重点修复与体验优化

- **托盘控制中心与通知中心支持再次点击关闭**：修复主屏触发区坐标迁移缺失、时钟缺少捕获区域及外部点击守卫竞态问题；现在再次点击托盘中的控制中心或通知中心图标（含屏幕最顶部边缘）可直接关闭，通过快捷键或触发角打开后也可流畅点击关闭。
- **应用发现、图标去重与通知角标修复**：统一 Dock 与启动台的应用扫描、图标提取与去重策略，解决 Finder/Explorer 及部分应用图标重复、启动台部分应用点击无法打开、Dock 应用通知角标丢失以及窗口最小化/关闭导致桌面图标闪刷等问题。
- **台前调度（Stage Manager）与系统接管稳定性提升**：
  - 消除台前调度切窗与从 Dock 启动新应用时的闪黑与卡顿，后台窗口自然退回侧栏、目标窗口顺滑呈现。
  - 修复部分环境下 Windows 原生任务栏未能持续自动隐藏的问题，新增借用结束回扫与稳态看门狗守护。
  - 重构 `Win` 键延迟按下拦截状态机与 NanoFiles `Win+E` / 外部打开接管机制，大幅提升单按 `Win` 键接管稳定性，不再与原生开始菜单或资源管理器交替冲突。
- **性能与安装包体积优化**：
  - 全工作区渲染、捕获与后台服务深度减负：共享 D3D11 与光学设备缓存、WGC 脏区捕获、空闲显存与窗口缓存回收，以及 NanoSearch / NanoArchive / NanoFiles 引擎热路径提速。
  - 清理旧版冗余引导预览资源，显著缩减安装程序与绿色便携包体积。

## 下载与校验

- **Windows 安装版（推荐）**：`NanoDock-v0.2.2-x64-Setup.exe`
- **绿色便携版**：`NanoDock-v0.2.2-x64-portable.zip`
- **完整性校验**：`SHA256SUMS.txt` / `latest.json`

---

# NanoDock v0.2.2 Release Notes

## Highlights

- **Streamlined First-Run Onboarding & Built-In Updater**: Rebuilt the onboarding experience with crisp vector visuals and automatic `Win+E` / radial NanoFiles takeover when enabled during setup, alongside an in-app updater verified by SHA-256 manifests.
- **Widget Workshop & Productivity Suite Polish**: Create, live hot-reload, and safely import `.rn` DIY desktop widgets directly from the Widget Gallery, paired with improved external drive Safe Eject and NanoFiles desktop integration.
- **Liquid Glass Fullscreen Launchpad Overhaul**:
  - Expanded folders now render with real Liquid Glass material, smoothly animating from their grid position to the center while dimming background icons, and collapsing cleanly when clicking any empty space (including gaps between folder icons).
  - Replaced the fixed 3×3 folder layout with a responsive `n×m` grid matching your Launchpad column setting (up to 4 visible rows with smooth vertical scrolling for larger groups).
  - Added fast open/close transitions, removed the extraneous blue corner badge on app icons, and routed Launchpad right-click uninstall directly through NanoAppManager instead of Windows Settings.

## Key Fixes & Improvements

- **Re-Click to Close Control Center & Notification Center**: Fixed trigger-rect migration on the primary monitor, missing Clock capture regions, and outside-click dismiss races. Clicking Control Center or Notification Center again—even along the very top screen edge—now toggles the panel closed cleanly, including panels opened via shortcuts or Hot Corners.
- **App Discovery, Icon Deduplication & Dock Badges**: Unified app scanning and icon resolution across Dock and Launchpad to eliminate duplicate Finder/Explorer and app icons, fix unlaunchable Launchpad entries, restore missing Dock notification badges, and prevent desktop icon flicker when minimizing or closing windows.
- **Stage Manager & Windows Shell Takeover Hardening**:
  - Eliminated black-frame flashes and stutter when switching windows in Stage Manager or launching another app from the Dock.
  - Strengthened native Windows taskbar auto-hide protection with post-borrow reconciliation and a steady-state watchdog.
  - Reworked solo `Win`-key interception with deferred key-down handling and strengthened NanoFiles `Win+E` / folder takeover for rock-solid reliability without fighting the native Start Menu or File Explorer.
- **Performance & Slimmer Packages**:
  - Delivered broad CPU, GPU, and memory optimizations across the workspace: shared D3D11/optical device caches, dirty-rect WGC capture, idle swapchain/cache reclamation, and faster search/archive/files engines.
  - Removed legacy bundled onboarding preview images to significantly reduce both installer and portable archive sizes.

## Artifacts

- **Windows Installer (Recommended)**: `NanoDock-v0.2.2-x64-Setup.exe`
- **Portable Archive**: `NanoDock-v0.2.2-x64-portable.zip`
- **Checksums & Update Manifest**: `SHA256SUMS.txt`, `latest.json`

---

## [v0.1.6] - 2026-12-12

### 全 10 Crate 系统底层与内存安全加固 / Workspace-Wide Memory & Win32 Safety Hardening

- **异步管道与注入卸载零悬垂防护（`shell-win32` + `tray-tap-dll`）**：
  - `pipe_io` 引入 `OverlappedIoGuard` RAII 守卫，覆盖所有提前返回与栈展开路径的 `CancelIoEx` + `GetOverlappedResult`（含 `ERROR_IO_INCOMPLETE` 排空），杜绝栈上 `OVERLAPPED` 生命周期结束后的异步内核写入隐患。
  - `tray-tap-dll` 重排自卸载静默屏障：先等待 `in_flight_callbacks() == 0`，再校验同步 `SendMessageTimeoutW(WM_NULL)` 返回值，随后经 `PostThreadMessageW` 排空 `WH_GETMESSAGE` 钩子栈帧并二次复核后才安全卸载；跨进程共享内存全面移除 `&[u8]` 切片别名，切换为原子指针 + Seqlock 快照读取并按 `host_pid` 缓存只读映射视图。
- **Win32 子类化、FFI 异常边界与跨安全桌面状态自愈（`shell-compositor` + `shell-win32` + `shell-app`）**：
  - 全部 `SUBCLASSPROC` 持有栈帧级 `Arc` 保活并记录 `owner_tid` 实现跨线程安全解绑；所有 `extern "system"` Win32 回调（含 Stage Manager 双 `WndProc`、低级键盘钩子与 `WinEventProc`）统一补齐 `catch_unwind`（保持 `WinEventProc` 首行快速过滤红线），并将 `WM_NCCREATE` 规范委托给 `DefWindowProcW`。
  - 修复 `Win+L` 锁屏或 UAC 安全桌面切换吞掉 `VK_LWIN` 抬起事件后误拦截普通 `'X'` 键的粘滞问题；统一 32 位 `HWND` 无符号零扩展（`u32 as usize as isize`）消除高位句柄符号扩展失配；修复 Genie 神奇灯 `GENIE_HLSL` 预乘 Alpha 丢失与无句柄过滤 `PeekMessageW` 误吞消息问题。
- **小组件沙盒防爆与 IR 边界消毒（`shell-widget-ir` + `shell-widgets` + `shell-ui`）**：
  - 新增 `WidgetTree::sanitize` / `WidgetBackground::sanitize` 与 `MAX_WIDGET_*` 常量，在 IR 解码与图表渲染双端递归清洗全 17 种节点的 `NaN` / `±Infinity` 非有限浮点数并约束数值区间；`ir_decode` 引入全局 `512` 节点递减预算与 `Ref<Object>` 零拷贝借用，彻底拦截共享引用构造的 `$2^{24}$` 指数级 DAG 内存炸弹；函数探测升级为 `Vm::lookup_function` 精确符号查询，并将宿主日志动态路由至每实例独立槽位以安全共享编译缓存。

### 光学材质与设计组件美学精修 / Liquid Glass Optical & `macos-kit` Polish

- **液态透镜折射与无障碍开关精调（`macos-optical` + `macos-kit`）**：
  - 重构 `MagnifyLens`（按压态开关液态水滴透镜）边缘折射与内壁混合算法，彻底消除亮/暗色下的白环、黑洞伪影与电光青霓虹噪边；在 Windows「降低透明度（Reduce Transparency）」模式下收敛按压白块至滑轨内部并强化开/关轨道辨识度。
  - 修复 `MacSegmentedControl` 首帧高亮胶囊定位漂移；优化亮/暗色浮层背景透色平衡与低色度暗部抖动噪点；精修 `MacTooltip`、`MacMenuItem`、`MacPopover` 及无框斑马纹表格的 HIG 留白与图标统一性，并为毛玻璃合成通道接入局部 Scissor 裁剪降低 GPU 填充开销。

### 桌面 Shell 全场景三态视觉与交互升级 / Shell Three-State Visual & UX Refinement

- **实机全表面亮/暗主题与降低透明度实时联动（`shell-app` + `shell-ui`）**：
  - 启动及系统个性化变更时自动将亮/暗主题、`MotionConfig`、`Reduce Motion` 与 `Reduce Transparency` 实时扇出至主/副屏全部 `MenuBar`、`Dock`、`Popover`、`Spotlight`、`AppsLauncher` 与 `VolumeHud`，并在切换「降低透明度」时即时隐藏或恢复已打开浮层的 DComp 宿主模糊。
- **MenuBar、Dock、控制中心与菜单排版打磨（`shell-ui`）**：
  - **MenuBar**：底部分割线改为绝对定位，恢复内容区完整 `28 DIP` 垂直对称居中；全栏胶囊统一为 `22 DIP` 高度与同心 `5 DIP` 圆角（上下各留 `3 DIP` 呼吸边），应用名升级为 `700` 粗体并补齐 `1px` 护眼微阴影，彩色托盘图标补齐连续圆角裁剪。
  - **Dock 与 Tooltip**：修复亮色模式下分隔竖线隐形问题（改用 `LinearBurn` 深色细线），恢复暗色鱼眼 Tooltip 半透明磨砂质感、高光微边与柔顺淡出，并引入 $C^1$ 双曲正切边界柔化消除首尾边缘跳变。
  - **控制中心与下拉菜单**：控制中心左列五枚圆形印章锁齐 `X = 24 DIP` 轴线，亮度与音量升级为首尾 `244 DIP` 完全对齐的纯白填充滑轨，修复亮色模式遥测竖分割线反色并收敛底栏至紧凑 `34 DIP`；下拉菜单 `Win+I` 等组合快捷键改为紧凑自然字宽右对齐，无勾选项菜单自动折叠左侧空白勾选槽，移除「退出 Rune Shell」常驻刺眼红色警示态；无头 `--snap` 弹窗画布支持按场景内容（如级联二级子菜单与小组件画廊）动态扩容零裁切。
- **桌面小组件与 Stage Manager 3D 细节精修**：
  - 提升暗色桌面小组件玻璃底板对比度（达标 $\ge 4.62:1$），收缩模拟时钟数字圈半径避免 `"10"`/`"11"` 压撞刻度，修复 `ICON_CHECK_CIRCLE` 镂空勾号与等宽数字 `tnum` 排版；优化 `stocks_crypto`、`photos_memories`、`batteries_devices`、`weather_air`、`reminders_tasks` 内置脚本文案、夜间配色与空状态引导；Stage Manager 3D 卡片着色器（WGSL + HLSL）同步补齐亮色微轮廓线与降低透明度高对比实底描边。

### 多屏桌面小组件、交互竞态修复与空闲低功耗治理 / Multi-Monitor Widgets & Idle Power Optimization

- **多显示器桌面小组件与台前调度演进**：支持跨多显示器独立桌面小组件表面、跨屏弹窗路由与智能叠放（`multi_monitor_host`、`monitor_surfaces`、`popover_routing`、`smart_stack`），并拆分重构 Stage Manager 飞行发射与侧栏输入处理模块。
- **空闲 0Hz 休眠与热路径减负**：移除全屏应用运行时的 `50Hz` 空闲轮询与无鼠标移动时的 `180ms` 沉浸式探测；移除 `widget-worker` 无脏 KV 时的 `250ms` 唤醒上限使其真正进入 `0Hz` 休眠，支持按变更脚本路径精准热重载与隐藏实例延迟编译；托盘悬停探测前置 `35ms` 首行节流与 `2s` TTL 缓存；低级键盘钩子回调解耦至独立工作线程并将空闲等待放宽至 `120ms`。
- **高频 UI 与网络鲁棒性优化**：`AppsLauncher` 实现按可视行窗口的真视口虚拟化与预缓存检索串；`PopoverState::photo_cache` 增加 16 项上限 LRU 淘汰并在关闭时自动释放纹素内存；菜单确认闪烁期切页自动提交挂起动作；`SwrNetService` 升级为双阻塞工作线程、隔离网络失败状态（不再将空响应缓存为 `"fresh"`）并唤醒全部并发等待实例；天气自动定位与城市搜索补齐 `AtomicU64` 代数守卫。

### 发布产物 / Release Artifacts

- GitHub Releases 提供 Windows 安装程序 `NanoDock-v0.1.6-x64-Setup.exe`（及固定链接 `NanoDock-x64-Setup.exe`）、绿色便携压缩包 `NanoDock-v0.1.6-x64-portable.zip`（及固定链接 `NanoDock-x64-portable.zip`）与校验文件 `SHA256SUMS.txt`。

---

## [v0.1.5] - 2026-12-11

### 新增桌面小组件系统 / Desktop Widgets System (`shell-widget-ir` + `shell-widgets`)

- **沙盒脚本引擎与纯声明式 IR**：
  - 引入独立纯 Rust crate `shell-widget-ir` 与 `shell-widgets`（`#![forbid(unsafe_code)]`，零 `windows*` 依赖），基于 `rune-script 0.14` 沙盒执行用户与内置 `.rn` 小组件脚本（CPU 指令预算上限、内存隔离与持久化 KV 存储）。
- **11 款开箱即用内置小组件**：
  - `时钟与日程 (clock_calendar)`：60 FPS 平滑扫描秒针表盘、公历月历视图与日程提示。
  - `天气与空气 (weather_air)`：22° 晴雨梯度卡片、逐小时预报条，集成 Open-Meteo 实时天气、空气质量与中文/英文城市检索。
  - `电池与外设 (batteries_devices)`：多设备电量环形进度条、充电状态识别与低电量高亮。
  - `待办事项 (reminders_tasks)`：交互式待办清单勾选与本地 KV 持久化。
  - `系统遥测 (system_pulse)`：CPU、内存、磁盘用量卡片与实时折线走势（零 COM `kernel32` 快速采样）。
  - `番茄专注 (focus_pomodoro)`：25:00 计时圆环、开始/暂停/重置控制与休息切换。
  - `桌面媒体与中枢 (desk_hub)`：媒体播放/切歌控制、最近剪切板与快速工作状态卡片。
  - `行情观察 (stocks_crypto)`：实时涨跌幅追踪、价格走势与自选标的配置。
  - `回忆照片 (photos_memories)`：本地照片路径选择器、异步图像解码与相册轮播。
  - `快捷工具 (shortcuts_quick)`：常用系统操作与自定义命令快捷面板。
  - `便签 (notes_quick)`：桌面轻量便签记录与样式切换。
- **桌面空间编排、智能叠放与 4 种外观模式**：
  - GPU 桌面小组件图层（`shell-compositor/src/desktop_widgets.rs`）支持 `180 DIP` 网格自动吸附、碰撞避让重排与多显示工作区适配。
  - **智能叠放（Smart Stack）**：同尺寸小组件拖拽合叠、鼠标滚轮与指示圆点翻页切换、定时智能轮换。
  - **外观自适应**：支持 `自动（随桌面焦点变化）`、`全彩`、`单色融合（Vibrant）`、`通透玻璃（Clear）` 与 `色调染色（Tinted）` 模式，以及深色 / 浅色 / 减弱透明效果（Reduce Transparency）完整无障碍降级。
- **完整管理界面与无头调试工具链**：
  - **小组件库（`780×540`）**：支持分类侧栏、尺寸筛选（推荐 / 小 / 中 / 大 / 通知中心）、卡片预览交互、拖放上桌与 `+` 一键添加。
  - **智能叠放编辑器（`360×440`）**：可视化卡片轮播、上下排序、启用开关、智能轮换开关与移出到桌面。
  - **独立小组件设置（`380×500`）**：城市搜索、相册路径选择、标的自选与个性配置面板。
  - **通知中心附属小组件**：通知中心顶部新增 4 个 `AccRect` 附属小组件（时钟/天气/设备电量/系统遥测），支持一键切换 `息屏单色（AOD）`。
  - 顶部菜单栏新增 `小组件` 下拉菜单；新增 `--widget-dev`（`Ctrl+Shift+D`）实时检查器与 `--widget-audit <inspect|matrix|sim>` 离线巡检 CLI。

### 单文件 EXE 内嵌 `tray_tap.dll` / Single-File Embedded `tray_tap.dll`

- **编译期内嵌分发**：`shell-app/build.rs` 支持在编译期直接将 `tray_tap.dll` 打包进主程序二进制（并支持通过 `RUNE_EMBED_TRAY_TAP_DLL_PATH` 在 CI/本地构建一致复现）。
- **防劫持与内容寻址释放**：运行时优先检查可执行文件同目录是否存在可信 `tray_tap.dll`；若无外部文件，则自动以内容哈希名称原子写入 `%LOCALAPPDATA%\rune-mac-shell\bin\tray_tap-<sha256_16>.dll` 并自动清理过期版本缓存。
- **按需零写入**：传入 `--no-tray-tap` 或运行任何无头 `--snap` / `--desktop` / `--widget-audit` 模式时，全程零磁盘 DLL 释放。

### 全屏截图工具 Z-Order 自动避让 / Fullscreen Screenshot Overlay Yield

- 新增 `shell-win32::screenshot_overlay` 与 `shell-app::screenshot_yield`，实时识别微信、QQ、Snipaste、PixPin、ShareX、Windows 截图工具（Snipping Tool）、FastStone、Flameshot 等全屏截图浮层。
- 截图期间自动、无闪烁退让 MenuBar、Dock、Popover、桌面小组件与台前调度浮层，确保系统截图选区与标注层完整可用，截图结束即刻平滑恢复。

### 台前调度 (Stage Manager) 3D 飞行过渡与隐身重构 / 3D Flight & Cloak Refactor

- 引入可打断、速度保持的 `ActiveFlightController`（`flight_ctrl.rs`），优化窗口切组与缩略卡片的 3D 飞行过渡连贯性。
- 针对不可预热窗口（ULW / UIPI / GPUI）增加 WGC 帧保持能力，消除切换闪烁。
- 重构双路径零闪烁 `cloak.rs` 隐身控制器，并与桌面小组件底层 Z 序建立稳定协同策略。

### 系统托盘与溢出面板可靠性提升 / System Tray & Overflow UIA Reliability

- 增强 `tray/uia/invoke.rs` 对透明 XAML 浮层（`WS_EX_LAYERED` alpha 0）与溢出图标的探测与调用链路，支持已学习标签持久化，解决 Explorer 托管托盘图标（如 Windows Update）偶发点击无效的问题。
- 优化 `tap_rects.rs` 托盘图标坐标追踪与动态变化收敛。

### 渲染引擎升级、遥测优化、无头全桌面录制与架构模块化

- `vendor/rune` 升级至 upstream `becd42fc6`：空闲帧跳过冗余 SwapChain acquire、预编译 DX12 `uber.fs-k6.dxbc` 着色器、无头视频 `--shutter` 支持等。
- 新增零 COM `kernel32` 快速硬件采样（`sample_fast_cpu_memory_battery`）与本地 UTC 偏移/时区城市推导。
- 将 `shell-ui/colors` 与 `shell-ui/i18n` 拆分为模块化结构；打通 Rune `--desktop` 无头虚拟桌面的完整 MenuBar 触发、弹窗重定位、Widget 交互、快照渲染与 60fps MP4 视频录制。
- **发布产物说明**：同步提供单文件 `NanoDock-v0.1.5-win64.exe` / `NanoDock-win64.exe`、完整压缩包 `NanoDock-v0.1.5-win64.zip` 与 `SHA256SUMS.txt`。

---

## [v0.1.4] - 2026-12-10

### 3D 台前调度（Stage Manager）与控制中心交互升级
- **Stage Manager 3D 系统**：
  - 新增 3D 台前调度侧边栏与多种展开模式（默认横向平铺 / 原生微动 / 3D 扇形），提供 Apple / 灵动 / 柔顺三套物理弹簧预设；
  - 实现 1:1 角标聚类分离、单窗抽出与原组回流、物理抬升与半透明轮廓高亮、DirectComposition 合成与 WGC 实时缩略图，以及基于 `WM_INPUT` 的低延迟拖拽协同；
  - 控制中心新增「台前调度」双热区磁贴与二级配置浮窗，并统一为整条卡片悬停高亮（与顶部连接行体验一致）。

### 多语言国际化与 BCP 47 / MUI 标准化
- **繁体中文完整支持**：新增台湾繁体（`zh-TW`）与香港繁体（`zh-HK`）全量界面文案与日期时间格式，控制中心底部升级为 `简 | 台 | 港 | EN` 四段切换器。
- **BCP 47 + RFC 4647 + Windows MUI**：规范 `UiLocale` / `SystemLocale` / `settings.json` / CLI 为标准 BCP 47 标签（`zh-CN`、`zh-TW`、`zh-HK`、`en-US`）并兼容历史短码与地区扩展标签；接入 `GetUserPreferredUILanguages(MUI_LANGUAGE_NAME)` 首选语言列表协商；并将分散文案与格式化统一收口至 `shell-ui::i18n`。

### 浮窗预览、动画稳定与架构治理
- **多窗口扇形预览与电池弹窗**：新增 Dock 多窗口扇形浮动预览卡（Window Fan）与菜单栏电池功耗详情弹窗。
- **体验与稳定性修复**：消除 Genie 最小化/还原末端闪烁、优化 Close-to-Tray 应用唤醒与托盘位置同步，并修复副屏退出后残留空白与原生任务栏恢复问题。
- **源码模块化与自动化 Lint**：完成全工作区源码结构拆分，完善 `architecture_lints` 大小预算与架构红线门禁。

### 发版产物
- GitHub Releases 提供 `NanoDock-v0.1.4-win64.zip`、`NanoDock-v0.1.4-win64.exe`、固定链接 `NanoDock-win64.zip` / `NanoDock-win64.exe` 及 `SHA256SUMS.txt`。

---

## [v0.1.3] - 2026-12-07

### 动画曲线与观感优化（Genie Window Minimize / Restore）
- **Apple 原生非对称三次贝塞尔曲线**：
  - 最小化采用 `(0.42, 0.0, 0.84, 0.76)`：前段温和收拢轮廓、后段持续加速精准吸入 Dock。
  - 还原采用 `(0.22, 0.42, 0.30, 1.0)`：从 Dock 快速弹出并柔和减速落位至目标窗口矩形，同时保留运行时即时反向打断的临界阻尼弹簧平滑衔接。
- **消除顶边启停顿挫**：在 `shell-compositor` 中为 Genie 网格顶边引入 `ease_in_launch`，让窗口入坞与弹出过渡更加连贯自然。
- **跨 Crate 曲线一致性守护**：在 `shell-app` 集成测试中增加 `genie_fsm_and_compositor_asymmetric_curves_stay_identical`，保障状态机推演与渲染层时间曲线始终一致且不增加 crate 耦合。

### 全项目帧率与时钟调度优化
- **高分辨率定时器与显示器原生刷新率同步**：
  - 新增 `HighResTimerPeriodGuard`（互斥计数 RAII 保护的 `timeBeginPeriod(1)` / `timeEndPeriod(1)`，仅在动画激活期间提升 Windows 时钟精度至 `1 ms`，空闲归零即刻释放）与基于 `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` 的 `HighResWaitTimer`。
  - 新增多显示器刷新率查询 `query_monitor_refresh_period_s`（覆盖 `60–360 Hz`），消除 Genie 叠加层原本 `15.625 ms` 系统时钟量化与双重休眠卡顿。
- **GPU / Win32 热路径优化**：
  - Genie DXGI 交换链升级为三缓冲（`BufferCount: 3`），复用网格顶点行草稿缓冲消除每帧堆分配，并在 `ensure_overlay_z_order` 前置判断跳过冗余 `SetWindowPos`（同时完整保留 4x MSAA 弯曲边缘抗锯齿质量）。
  - `HostBackdropController` 在纯平移（尺寸与圆角未变化）时跳过 D2D `PathGeometry` / `SetPath` 重建。
- **解锁全 UI 高刷响应（保持静止 `0 fps`）**：
  - 移除菜单/弹出面板（`popover`）、Dock、MenuBar、通知横幅（`toast_banner`）、Home Indicator 弹簧及输入框光标在动画激活阶段对 `60 Hz` / `120 Hz` 的硬编码唤醒上限，统一通过 `Duration::ZERO` 交给 Rune `PollPace` 自动对齐显示器原生刷新率。

### 发版产物命名规范
- GitHub Releases 与本地发布包采用 `NanoDock-*` 命名规则：
  - 便携压缩包：`NanoDock-v0.1.3-win64.zip` 与固定链接 `NanoDock-win64.zip`（压缩包内主程序命名为 `NanoDock.exe`，同目录附带 `tray_tap.dll`、`CHANGELOG.md`、`README` 与 `LICENSE`）
  - 独立单文件：`NanoDock-v0.1.3-win64.exe` 与固定链接 `NanoDock-win64.exe`
  - 校验文件：`SHA256SUMS.txt`
- 更新 `shell-win32` 托盘自过滤判定（`is_self_shell_exe`），兼容源码构建名 `shell-app.exe` 与发版名 `NanoDock.exe` / `NanoDock-*.exe`。

---

## [v0.1.2] - 2026-12-07

- 发布独立单文件可执行程序支持及一键下载/快速安装文档（中/英文 README），补全核心交互能力说明（Genie 最小化、Gaussian Dock、Launchpad、Spotlight、Control Center、`TUN` 抽屉、WPN 分组通知）。

## [v0.1.1] - 2026-12-06

- 初始公开版本发布：基于 Rust、Rune、DirectComposition `HostBackdrop` 与 `wgpu`（DirectX 12）的 Windows 11 macOS Liquid Glass 桌面壳原型、自动化 CI 与 Release 打包流水线。

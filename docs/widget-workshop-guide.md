# NanoDock 小组件创意工坊 & DIY 开发教程

> 本文档介绍如何使用 NanoDock 内置的 **小组件创意工坊（Widget Workshop）** 浏览和安装社区作品，以及如何从零编写、调试、热重载并分享你自己的 `.rn` 沙盒桌面小组件。

---

## 目录

1. [架构与安全特性概览](#1-架构与安全特性概览)
2. [快速上手：使用小组件创意工坊](#2-快速上手使用小组件创意工坊)
3. [5 分钟创建你的第一个 DIY 小组件](#3-5-分钟创建你的第一个-diy-小组件)
4. [`.rn` 小组件脚本规范与 `manifest()` 字段说明](#4-rn-小组件脚本规范与-manifest-字段说明)
5. [`::ui::*` 声明式界面原语速查](#5-ui-声明式界面原语速查)
6. [`::host::*` 沙盒宿主 API 与权限白名单](#6-host-沙盒宿主-api-与权限白名单)
7. [Dev Mode 实时调试与热重载技巧](#7-dev-mode-实时调试与热重载技巧)
8. [向社区创意工坊投稿作品](#8-向社区创意工坊投稿作品)

---

## 1. 架构与安全特性概览

NanoDock 的桌面小组件完全运行在纯 Rust 打造的 **`rune-script` 沙盒引擎**（`shell-widgets` + `shell-widget-ir`）中，无需浏览器内核，也不允许脚本直接读写你的磁盘或执行系统命令：

| 安全维度 | 保障机制 |
|---|---|
| **算力与内存隔离** | 每次渲染严格限制在 `250,000` 条指令预算与 `4 MiB` 堆内存上限内，杜绝死循环或内存泄漏拖慢桌面。 |
| **声明式权限白名单** | 脚本必须在 `manifest()` 中显式声明 `permissions`，未声明的 `::host::*` 能力一律拒绝。 |
| **严格 HTTPS 域名白名单** | 请求网络时必须同时声明 `net.http` 权限与精确的 `allow_domains`（禁止通配符、禁止 `http://`、禁止内网/回环 IP 以防 SSRF）。 |
| **隐私防泄漏互锁** | 同时声明 `clipboard.summary` 与 `net.http` 时，系统会自动屏蔽剪贴板预览内容。 |
| **安装前安全审阅** | 从创意工坊或 HTTPS 直链安装任何第三方脚本前，都会先在沙盒中预编译校验并弹窗列出其声明的权限与域名，由你确认后才落盘。 |
| **100ms 实时热重载** | 所有自定义脚本存放在 `%APPDATA%\rune-mac-shell\widgets\*.rn`，保存修改后约 100ms 自动热编译并无闪烁刷新桌面卡片。 |

---

## 2. 快速上手：使用小组件创意工坊

1. **打开小组件库**：右键桌面任意小组件选择 **「编辑小组件 / 小组件库」**，或点击顶部菜单栏 **「小组件 → 小组件库」**。
2. **进入「创意工坊」**：点击左侧导航栏底部的 **「创意工坊 (Workshop)」**。
3. **同步并浏览精选社区作品**：
   - 创意工坊默认内置离线精选示例（断网也能用），点击右上角 **「同步工坊」** 会从官方 GitHub 清单实时拉取最新社区小组件。
   - 点击任意作品右侧的 **「审阅并安装」**，查看其申请的权限与域名白名单，确认无误后点击 **「确认并安装」**。
4. **通过任意 HTTPS 直链导入**：
   - 如果朋友分享了某个 `.rn` 脚本直链（例如 GitHub Raw 链接 `https://raw.githubusercontent.com/.../my_card.rn`），直接粘贴到输入框并点击 **「审阅导入」**，同样会经过沙盒语法校验与安全审阅。
5. **放置到桌面或通知中心**：
   - 安装完成后，在 **「我的 DIY 小组件」**（或普通分类页签）中点击 **`+ 添加`**，在右侧预览区调整顺序与样式（液态玻璃 / 原始卡片），最后点击 **「保存」** 即可立即生效。

---

## 3. 5 分钟创建你的第一个 DIY 小组件

无需手写样板文件，创意工坊内置了 3 套开箱即用的脚手架：

1. 在 **「创意工坊 → 快速创建 DIY 小组件」** 中，输入你想要的显示名称（如 `喝水打卡`）。
2. 点击任意一套脚手架按钮一键生成 `.rn` 脚本并自动打开编辑器：
   - **`+ 打卡计数器`**：演示 `storage.kv` 本地持久化与 `on_action` 按钮点击交互；
   - **`+ 目标倒数日`**：演示渐变玻璃背景、环形进度条 `::ui::ring` 与时间 API；
   - **`+ API 看板`**：演示 `net.http` 域名白名单与异步 SWR JSON 数据拉取。
3. 点击新生成卡片旁的 **`+ 添加`** → 右下角 **`保存`**，将它放到桌面上。
4. 在编辑器中随意修改文字、颜色或逻辑并按 **`Ctrl + S`**，桌面卡片会在 **100ms 内实时热重载**！

> 本地脚本存放路径：`%APPDATA%\rune-mac-shell\widgets\<widget_id>.rn`（点击顶部 **「脚本目录」** 按钮可一键打开）。

---

## 4. `.rn` 小组件脚本规范与 `manifest()` 字段说明

每个 `.rn` 小组件文件包含 2 个必需函数与 1 个可选交互函数：

- `pub fn manifest()`：**必需**，返回声明小组件元数据、支持尺寸与权限的 Object Map `#{ ... }`。
- `pub fn render(ctx)`：**必需**，根据当前尺寸 `ctx.size` 等上下文返回 `::ui::tree(...)` 声明式视图树。
- `pub fn on_action(slot_id, ctx)`：**可选**，当用户点击卡片上的 `::ui::button` 或 `::ui::toggle` 时触发。

### 最小可运行示例（Hello Liquid Glass）

```rune
pub fn manifest() {
    #{
        id: "hello_glass",
        name: "我的第一张卡片",
        description: "极简液态玻璃问候小组件",
        author: "YourName",
        category: "utilities",
        icon: "sparkles",
        accent_rgb: [10, 132, 255],
        sizes: ["small", "medium", "acc_rect"],
        permissions: ["time"],
        allow_domains: [],
        default_refresh_secs: 60,
    }
}

pub fn render(ctx) {
    let dt = ::host::time::now();
    let root = ::ui::col("root", 8.0, 14.0, "start", [
        ::ui::row("hdr", 6.0, 0.0, "center", [
            ::ui::icon("ico", "sparkles", 14.0, "accent"),
            ::ui::text("title", "Hello NanoDock", "display", 13.0, "primary"),
        ]),
        ::ui::text("clock", `${dt.hour}:${dt.minute}`, "display", 28.0, "primary"),
        ::ui::text("sub", `当前尺寸: ${ctx.size}`, "body", 11.0, "secondary"),
    ]);
    ::ui::tree(::ui::glass_bg(), 60, 0.7, root)
}
```

### `manifest()` 字段说明

| 字段 | 类型 | 说明 |
|---|---|---|
| `id` | `String` | 唯一标识，须为 2–48 位，以小写字母开头，仅含 `a-z`、`0-9`、`_`、`-`，且不可与内置小组件重名。 |
| `name` | `String` | 在小组件库和设置中展示的名称。 |
| `description` | `String` | 一句话功能简介。 |
| `author` | `String` | 作者名或 GitHub 用户名。 |
| `category` | `String` | 分类：`clock` / `weather` / `productivity` / `system` / `media` / `finance` / `photos` / `utilities`。 |
| `icon` | `String` | SF 风格图标名（如 `sparkles`、`clock`、`checkmark.circle`、`cpu`、`note.text`、`flame`）。 |
| `accent_rgb` | `[u8; 3]` | 主题强调色 RGB 数组（如 `[10, 132, 255]`）。 |
| `sizes` | `Vec<String>` | 支持尺寸：`small`（2×2）、`medium`（4×2）、`large`（4×4）、`acc_rect`（通知中心横条）、`acc_circular`（通知中心圆形）。 |
| `permissions` | `Vec<String>` | 所需沙盒权限白名单（见第 6 节）。 |
| `allow_domains` | `Vec<String>` | 若申请了 `net.http`，需列出精确的 HTTPS 域名（如 `["api.github.com"]`）。 |
| `default_refresh_secs` | `u64` | 默认自动刷新间隔（秒，范围 `1..=86400`）。 |

---

## 5. `::ui::*` 声明式界面原语速查

### 背景与根节点
- `::ui::tree(bg, next_refresh_secs, relevance, root)`：返回完整渲染树（`relevance` 为 `0.0..=1.0`，用于智能叠放 Smart Stack 自动轮换权重）。
- `::ui::glass_bg()`：使用系统液态玻璃背景（自动适配亮色 / 暗色 / Reduce Transparency）。
- `::ui::gradient([r1, g1, b1], [r2, g2, b2], angle_deg)`：柔和渐变背景。
- `::ui::solid_bg([r, g, b])`：纯色背景。

### 布局容器
- `::ui::col(key, gap, pad, align, children)`：垂直布局（`align` 支持 `"start"` / `"center"` / `"end"` / `"stretch"`）。
- `::ui::row(key, gap, pad, align, children)`：水平布局。
- `::ui::zstack(key, children)`：层叠布局。
- `::ui::section(key, radius, pad, role, child)`：圆角内嵌子卡片容器。
- `::ui::spacer(key, min_dip)`：弹性占位留白。

### 基础与数据可视化组件
- `::ui::text(key, value, font, size, role)`：`font` 可选 `"display"` / `"body"` / `"mono"`；`role` 可选 `"primary"` / `"secondary"` / `"accent"`。
- `::ui::icon(key, symbol, size, role)`：矢量符号图标。
- `::ui::badge(key, text, symbol_opt, role)`：胶囊状态徽章。
- `::ui::button(key, label, slot_id, role, symbol_or_opts)`：可点击交互按钮（触发 `on_action(slot_id, ctx)`）。
- `::ui::toggle(key, label, checked, slot_id)`：开关按钮。
- `::ui::ring(key, value_01, diameter, role, #{ thickness, label })`：环形进度仪表盘。
- `::ui::bar(key, value_01, height, role)` / `::ui::sparkline(...)`：进度条与迷你折线图。
- `::ui::divider(key)`：细分割线。

---

## 6. `::host::*` 沙盒宿主 API 与权限白名单

| 权限名 | 常用 API | 说明 |
|---|---|---|
| `time` | `::host::time::now()` | 获取本地年月日时分秒与星期（`dt.year`, `dt.month`, `dt.day`, `dt.hour`, `dt.minute`, `dt.date_label` 等）。 |
| `storage.kv` | `::host::storage::get_str(key)` / `set_str(key, val)` | 每个小组件独立隔离的本地原子 KV 持久化存储。 |
| `net.http` | `::host::net::get_json_cached(url, ttl_secs)` + `json::from_string(resp.data_json)` | 非阻塞 SWR 后台 HTTPS JSON 拉取（必须匹配 `allow_domains`）。 |
| `sys.metrics` | `::host::sys::metrics()` / `::host::sys::batteries()` | 读取 CPU、内存、磁盘、电池、网络速率等实时硬件遥测。 |
| `media.control` | `::host::media::*` | 读取当前播放曲目与控制播放/暂停/切歌。 |
| `audio.control` | `::host::audio::status()` / `set_volume(pct)` / `toggle_mute()` | 读取/调节系统音量与静音状态。 |
| `deep_link` | `::host::actions::open_uri(url)` | 安全打开允许的 `https://` 网页或系统设置 URI。 |
| `clipboard.summary` | `::host::clipboard::summary()` | 读取剪贴板摘要（与 `net.http` 互斥防泄漏）。 |
| `photos.folder` | `::host::photos::*` | 安全读取用户选定相册目录中的本地图片缩略图。 |
| `compute` | `::host::compute::*` | 轻量纯计算辅助函数。 |
| *无需权限* | `::host::i18n::tr(zh_cn, zh_tw, en)` / `::host::config::get(k, default)` / `::host::log::info(msg)` | 多语言适配、读取配置与开发日志输出。 |

---

## 7. Dev Mode 实时调试与热重载技巧

- 按全局快捷键 **`Ctrl + Shift + D`**（或在创意工坊顶部点击 **`Dev: 关/开`**）即可开启 **小组件开发者模式**。
- 开启后：
  - 右键桌面上的 DIY 卡片，选择 **「检查器 / Inspect」** 可打开 4 标签页诊断面板：实时查看编译错误精确行号与代码片段、`::host::log::info(...)` 日志流、状态快照及压测模拟。
  - 若脚本存在语法错误，会在「创意工坊 → 我的 DIY 小组件」卡片中直接红色提示出错行号，不会导致桌面崩溃。
  - 修复并保存 `.rn` 文件后，后台监听线程会在约 `100ms` 内自动重新编译并恢复渲染。

---

## 8. 向社区创意工坊投稿作品

欢迎将你创作的优质 `.rn` 小组件提交到 NanoDock 官方创意工坊，让所有用户一键安装使用！

### 投稿步骤（Pull Request）
1. Fork [DimoADE/NanoDock](https://github.com/DimoADE/NanoDock) 仓库。
2. 将你的小组件脚本放入 `docs/widget-workshop/samples/<your_widget_id>.rn`（确保遵循 MIT / GPL-3.0 兼容协议，并在本地完整测试过亮色、暗色与 Reduce Transparency 效果）。
3. 在 `docs/widget-workshop/registry.json` 的 `widgets` 数组中添加一条清单记录：
   ```json
   {
     "id": "your_widget_id",
     "name": "中文名称",
     "name_en": "English Name",
     "description": "简洁清晰的中文介绍",
     "description_en": "Concise English description",
     "author": "YourGitHubHandle",
     "version": "1.0.0",
     "category": "productivity",
     "sizes": ["small", "medium"],
     "permissions": ["time"],
     "allow_domains": [],
     "script_url": "https://raw.githubusercontent.com/DimoADE/NanoDock/main/docs/widget-workshop/samples/your_widget_id.rn"
   }
   ```
4. 提交 Pull Request；合并后全球用户即可在 NanoDock **「小组件库 → 创意工坊 → 同步工坊」** 中一键浏览、安全审阅并安装你的作品！

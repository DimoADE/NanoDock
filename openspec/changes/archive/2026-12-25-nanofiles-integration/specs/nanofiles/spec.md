# NanoFiles Specification

## ADDED Requirements

### Requirement: 零主线程 I/O 与大目录虚拟渲染
NanoFiles SHALL 在后台线程执行全部目录列举、自然排序、归档解析与文件传输，并使用虚拟视口切片仅向 UI 提交可视行及 ±8 行缓冲。

#### Scenario: 浏览 10 万级目录
- **WHEN** 用户打开包含 100,000 个条目的目录并滚动列表
- **THEN** 目录扫描与排序在后台线程完成并通过 generation 丢弃过期结果，虚拟视口仅构建可见范围节点，UI 线程零磁盘阻塞。

### Requirement: 虚拟归档透明浏览
NanoFiles SHALL 支持将 ZIP、TAR、TAR.GZ 与 7z 归档作为虚拟目录浏览并流式提取文件。

#### Scenario: 进入归档路径
- **WHEN** `browse_archives_as_folders` 开启且用户打开 `.zip`/`.tar`/`.7z` 文件
- **THEN** 引擎返回虚拟 `DirSnapshot` 供列表/网格/分栏视图统一浏览，支持向目标目录流式提取。

### Requirement: 暂存架（Drop Shelf）与三视图 Liquid Glass 界面
NanoFiles UI SHALL 保持 `#![forbid(unsafe_code)]` 与零 `windows*` 依赖，在侧栏顶部提供暂存架，支持列表（圆角斑马纹 + 树形展开）、网格与分栏三视图，以及亮色/暗色/Reduce Transparency 三态。

#### Scenario: 暂存跨目录文件
- **WHEN** 用户将多个目录的文件加入暂存架并拖出或点击复制到目标目录
- **THEN** 暂存架去重维护条目集合，并生成批量异步复制或移动任务。

### Requirement: 零独立设置窗口与可逆系统入口
NanoFiles SHALL 将全部偏好集成到 NanoDock 设置窗口新增的 `NanoFiles` 分组（页面索引 18..=20），并通过可逆用户级入口（Dock 访达、文件夹堆叠、径向菜单、全局快捷键、Spotlight）路由，严禁结束 `explorer.exe` 或写入 `Winlogon`。

#### Scenario: 旧版配置无缝升级
- **WHEN** 加载不含 `files` 字段的旧版 `settings.json`
- **THEN** `NanoFilesPreferences` 通过 `#[serde(default)]` 无损反序列化为默认值并通过 `normalize()` 约束范围。

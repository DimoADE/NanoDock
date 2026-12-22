//! State model for the borderless first-launch welcome splash (`Hello Nano's World`)
//! and the shared 9-component enablement model used by Settings "组件管理".

use std::sync::Arc;
use std::time::Duration;

use rune::Tx;

use crate::UiLocale;

/// Logical canvas size of the centered borderless welcome splash (`960 × 420`).
/// Generous transparent margin keeps the feathered light-blue mist completely unclipped.
pub const ONBOARDING_SIZE_DIP: (f32, f32) = (960.0, 420.0);

/// Total playback duration (seconds) of the cursive `Hello Nano's World` animation.
pub const WELCOME_DURATION_SECS: f32 = 2.6;

/// Shorter static hold duration (seconds) when Windows `Reduce Motion` is enabled.
const WELCOME_REDUCE_MOTION_SECS: f32 = 1.4;

/// The 9 core NanoDock ecosystem components managed in Settings -> 组件管理.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum OnboardingComponent {
    #[default]
    NanoDock,
    NanoCenter,
    NanoIsland,
    NanoSearch,
    NanoFiles,
    NanoMonitor,
    NanoShot,
    NanoArchive,
    NanoAppManager,
}

impl OnboardingComponent {
    pub const ALL: [Self; 9] = [
        Self::NanoDock,
        Self::NanoCenter,
        Self::NanoIsland,
        Self::NanoSearch,
        Self::NanoFiles,
        Self::NanoMonitor,
        Self::NanoShot,
        Self::NanoArchive,
        Self::NanoAppManager,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::NanoDock => 0,
            Self::NanoCenter => 1,
            Self::NanoIsland => 2,
            Self::NanoSearch => 3,
            Self::NanoFiles => 4,
            Self::NanoMonitor => 5,
            Self::NanoShot => 6,
            Self::NanoArchive => 7,
            Self::NanoAppManager => 8,
        }
    }

    #[inline]
    pub const fn key_slug(self) -> &'static str {
        match self {
            Self::NanoDock => "nanodock",
            Self::NanoCenter => "nanocenter",
            Self::NanoIsland => "nanoisland",
            Self::NanoSearch => "nanosearch",
            Self::NanoFiles => "nanofiles",
            Self::NanoMonitor => "nanomonitor",
            Self::NanoShot => "nanoshot",
            Self::NanoArchive => "nanoarchive",
            Self::NanoAppManager => "nanoappmanager",
        }
    }

    #[inline]
    pub const fn brand_name(self) -> &'static str {
        match self {
            Self::NanoDock => "NanoDock",
            Self::NanoCenter => "NanoCenter",
            Self::NanoIsland => "NanoIsland",
            Self::NanoSearch => "NanoSearch",
            Self::NanoFiles => "NanoFiles",
            Self::NanoMonitor => "NanoMonitor",
            Self::NanoShot => "NanoShot",
            Self::NanoArchive => "NanoArchive",
            Self::NanoAppManager => "NanoAppManager",
        }
    }

    /// Concise role subtitle shown beside the component switch in Settings -> 组件管理.
    #[inline]
    pub const fn subtitle(self, locale: UiLocale) -> &'static str {
        match locale {
            UiLocale::EnUs => match self {
                Self::NanoDock => "System Taskbar",
                Self::NanoCenter => "Start Menu",
                Self::NanoIsland => "Dynamic Island",
                Self::NanoSearch => "Global File Search",
                Self::NanoFiles => "File Manager",
                Self::NanoMonitor => "Task Manager",
                Self::NanoShot => "Screenshot Tool",
                Self::NanoArchive => "Archive Utility",
                Self::NanoAppManager => "App Management Center",
            },
            UiLocale::ZhTw | UiLocale::ZhHk => match self {
                Self::NanoDock => "系統工作列",
                Self::NanoCenter => "開始功能表",
                Self::NanoIsland => "靈動島",
                Self::NanoSearch => "全域檔案搜尋",
                Self::NanoFiles => "檔案管理員",
                Self::NanoMonitor => "工作管理員",
                Self::NanoShot => "截圖工具",
                Self::NanoArchive => "壓縮工具",
                Self::NanoAppManager => "應用程式管理中心",
            },
            UiLocale::ZhCn => match self {
                Self::NanoDock => "系统任务栏",
                Self::NanoCenter => "开始菜单",
                Self::NanoIsland => "灵动岛",
                Self::NanoSearch => "全局文件搜索",
                Self::NanoFiles => "文件管理器",
                Self::NanoMonitor => "任务管理器",
                Self::NanoShot => "截图工具",
                Self::NanoArchive => "压缩工具",
                Self::NanoAppManager => "应用管理中心",
            },
        }
    }

    /// Short one-line capability description shown inside Settings -> 组件管理 cards.
    #[inline]
    pub const fn description(self, locale: UiLocale) -> &'static str {
        match locale {
            UiLocale::EnUs => match self {
                Self::NanoDock => "Replace Windows taskbar with Liquid Glass Dock & top bar",
                Self::NanoCenter => "Press Win key for categorized apps and instant search",
                Self::NanoIsland => "Floating capsule for media, alerts, AI quotas, mail OTP and tools",
                Self::NanoSearch => "Instant whole-disk NTFS file search with Pinyin support",
                Self::NanoFiles => "Multi-tab file explorer with preview and Win+E integration",
                Self::NanoMonitor => "Real-time CPU, GPU, memory monitor and process governor",
                Self::NanoShot => "Region capture, annotation, offline OCR and desktop pins",
                Self::NanoArchive => "Fast pure-Rust extractor with smart anti-clutter unpack",
                Self::NanoAppManager => "Clean app uninstall, leftover scan and storage migration",
            },
            UiLocale::ZhTw | UiLocale::ZhHk => match self {
                Self::NanoDock => "以液態玻璃 Dock 與頂部選單列取代系統工作列",
                Self::NanoCenter => "按下 Win 鍵快速開啟分類應用與本機全域檢索",
                Self::NanoIsland => "頂部浮動靈動膠囊，整合媒體歌詞、行程待辦、AI 額度與快捷工具",
                Self::NanoSearch => "毫秒級全磁碟檔案搜尋，支援拼音首字母檢索",
                Self::NanoFiles => "多分頁檔案管理與快速預覽，支援 Win+E 接管",
                Self::NanoMonitor => "即時檢視 CPU、GPU、記憶體負載與處理程序管理",
                Self::NanoShot => "區域截圖、標註、離線文字辨識 OCR 與桌面釘選",
                Self::NanoArchive => "高效能純 Rust 解壓工具，支援智慧防套娃解壓",
                Self::NanoAppManager => "應用程式徹底移除、殘留清理與資料夾移轉",
            },
            UiLocale::ZhCn => match self {
                Self::NanoDock => "以液态玻璃 Dock 与顶部菜单栏替代系统任务栏",
                Self::NanoCenter => "按 Win 键快速唤起应用分类与本地快捷搜索",
                Self::NanoIsland => "顶部浮动灵动胶囊，集成媒体歌词、行程待办、AI 额度与快捷工具",
                Self::NanoSearch => "毫秒级全盘文件索引搜索，支持拼音首字母匹配",
                Self::NanoFiles => "多标签页文件浏览与快速预览，支持 Win+E 接管",
                Self::NanoMonitor => "实时监控 CPU、GPU、内存与进程能效调度",
                Self::NanoShot => "区域截图、标注、离线 OCR 识字与桌面贴图",
                Self::NanoArchive => "高性能纯 Rust 解压工具，支持智能防套娃解压",
                Self::NanoAppManager => "应用彻底卸载、残留扫描清理与安装目录迁移",
            },
        }
    }
}

/// Enablement flags for all 9 NanoDock core components (all enabled by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnboardingSelection {
    pub nanodock_taskbar: bool,
    pub nanocenter_start_menu: bool,
    pub nanoisland: bool,
    pub nanosearch: bool,
    pub nanofiles: bool,
    pub nanomonitor: bool,
    pub nanoshot: bool,
    pub nanoarchive: bool,
    pub nanoappmanager: bool,
}

impl Default for OnboardingSelection {
    fn default() -> Self {
        Self::all_enabled()
    }
}

impl OnboardingSelection {
    pub const fn all_enabled() -> Self {
        Self {
            nanodock_taskbar: true,
            nanocenter_start_menu: true,
            nanoisland: true,
            nanosearch: true,
            nanofiles: true,
            nanomonitor: true,
            nanoshot: true,
            nanoarchive: true,
            nanoappmanager: true,
        }
    }

    pub const fn is_enabled(self, component: OnboardingComponent) -> bool {
        match component {
            OnboardingComponent::NanoDock => self.nanodock_taskbar,
            OnboardingComponent::NanoCenter => self.nanocenter_start_menu,
            OnboardingComponent::NanoIsland => self.nanoisland,
            OnboardingComponent::NanoSearch => self.nanosearch,
            OnboardingComponent::NanoFiles => self.nanofiles,
            OnboardingComponent::NanoMonitor => self.nanomonitor,
            OnboardingComponent::NanoShot => self.nanoshot,
            OnboardingComponent::NanoArchive => self.nanoarchive,
            OnboardingComponent::NanoAppManager => self.nanoappmanager,
        }
    }

    pub fn set_enabled(&mut self, component: OnboardingComponent, enabled: bool) {
        match component {
            OnboardingComponent::NanoDock => self.nanodock_taskbar = enabled,
            OnboardingComponent::NanoCenter => self.nanocenter_start_menu = enabled,
            OnboardingComponent::NanoIsland => self.nanoisland = enabled,
            OnboardingComponent::NanoSearch => self.nanosearch = enabled,
            OnboardingComponent::NanoFiles => self.nanofiles = enabled,
            OnboardingComponent::NanoMonitor => self.nanomonitor = enabled,
            OnboardingComponent::NanoShot => self.nanoshot = enabled,
            OnboardingComponent::NanoArchive => self.nanoarchive = enabled,
            OnboardingComponent::NanoAppManager => self.nanoappmanager = enabled,
        }
    }

    pub fn toggle(&mut self, component: OnboardingComponent) {
        let next = !self.is_enabled(component);
        self.set_enabled(component, next);
    }

    pub fn set_all(&mut self, enabled: bool) {
        for c in OnboardingComponent::ALL {
            self.set_enabled(c, enabled);
        }
    }

    pub const fn enabled_count(self) -> usize {
        (self.nanodock_taskbar as usize)
            + (self.nanocenter_start_menu as usize)
            + (self.nanoisland as usize)
            + (self.nanosearch as usize)
            + (self.nanofiles as usize)
            + (self.nanomonitor as usize)
            + (self.nanoshot as usize)
            + (self.nanoarchive as usize)
            + (self.nanoappmanager as usize)
    }
}

/// Callback invoked once when the welcome splash finishes playing or is dismissed early.
pub type WelcomeFinishCallback = Arc<dyn Fn() + Send + Sync>;

/// Live state owned by the borderless `"onboarding"` welcome splash window.
pub struct OnboardingState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduced: bool,
    pub reduce_motion: bool,
    pub elapsed: f32,
    pub(crate) last_poll_now: Option<f64>,
    pub finished: bool,
    pub on_finish: Option<WelcomeFinishCallback>,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: true,
            reduced: false,
            reduce_motion: false,
            elapsed: 0.0,
            last_poll_now: None,
            finished: false,
            on_finish: None,
        }
    }
}

impl OnboardingState {
    pub fn reset_for_open(
        &mut self,
        locale: UiLocale,
        dark: bool,
        reduced: bool,
        reduce_motion: bool,
    ) {
        self.locale = locale;
        self.dark = dark;
        self.reduced = reduced;
        self.reduce_motion = reduce_motion;
        self.elapsed = 0.0;
        self.last_poll_now = None;
        self.finished = false;
    }

    pub fn finish_once(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(cb) = self.on_finish.clone() {
            cb();
        }
    }
}

/// Drives the welcome splash animation timeline and closes the splash when finished.
pub fn onboarding_poll(s: &mut OnboardingState, now: f64, tx: &mut Tx) -> bool {
    if s.finished {
        s.last_poll_now = None;
        return false;
    }
    let dt = match s.last_poll_now {
        Some(prev) if now > prev => ((now - prev) as f32).clamp(0.0, 0.1),
        _ => 1.0 / 60.0,
    };
    s.last_poll_now = Some(now);
    let next = s.elapsed + dt;
    let limit = if s.reduce_motion {
        WELCOME_REDUCE_MOTION_SECS
    } else {
        WELCOME_DURATION_SECS
    };
    if next >= limit {
        s.elapsed = limit;
        s.last_poll_now = None;
        s.finish_once();
        tx.close_window();
        return false;
    }
    s.elapsed = next;
    tx.wake_after(Duration::from_millis(16));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn default_selection_enables_all_nine_components() {
        let mut sel = OnboardingSelection::default();
        assert_eq!(sel.enabled_count(), 9);
        for c in OnboardingComponent::ALL {
            assert!(sel.is_enabled(c));
        }
        sel.toggle(OnboardingComponent::NanoIsland);
        assert!(!sel.is_enabled(OnboardingComponent::NanoIsland));
        assert_eq!(sel.enabled_count(), 8);
        sel.toggle(OnboardingComponent::NanoShot);
        assert!(!sel.is_enabled(OnboardingComponent::NanoShot));
        assert_eq!(sel.enabled_count(), 7);
        sel.toggle(OnboardingComponent::NanoSearch);
        assert!(!sel.is_enabled(OnboardingComponent::NanoSearch));
        assert_eq!(sel.enabled_count(), 6);
        sel.set_all(false);
        assert_eq!(sel.enabled_count(), 0);
        sel.set_all(true);
        assert_eq!(sel.enabled_count(), 9);
    }

    #[test]
    fn all_nine_components_have_four_locale_subtitles_and_descriptions() {
        for &locale in UiLocale::ALL {
            for c in OnboardingComponent::ALL {
                let sub = c.subtitle(locale);
                let desc = c.description(locale);
                assert!(!sub.is_empty());
                assert!(!sub.contains("DIP"));
                assert!(!sub.contains("::"));
                assert!(!desc.is_empty());
                assert!(!desc.contains("DIP"));
                assert!(!desc.contains("::"));
            }
        }
    }

    #[test]
    fn finish_once_invokes_callback_at_most_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let mut st = OnboardingState {
            on_finish: Some(Arc::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            })),
            ..Default::default()
        };
        st.finish_once();
        st.finish_once();
        assert!(st.finished);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}

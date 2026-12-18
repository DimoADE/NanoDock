//! State model, 7 ecosystem component descriptors, real `src/images` preview mapping,
//! 4-locale concise copy, and poll driver for the first-launch NanoDock onboarding window.

use std::sync::Arc;
use std::time::Duration;

use rune::{Pixels, Tx};

use crate::UiLocale;

/// Logical size of the centered first-launch onboarding window (`880 × 512 DIP`).
pub const ONBOARDING_SIZE_DIP: (f32, f32) = (880.0, 512.0);

/// Total playback duration (seconds) of the blue artistic-typography welcome animation.
pub const WELCOME_DURATION_SECS: f32 = 2.6;

/// Shorter static hold duration (seconds) when Windows `Reduce Motion` is enabled.
const WELCOME_REDUCE_MOTION_SECS: f32 = 1.4;

/// A single decoded preview frame (static PNG = 1 frame; animated WebP = N frames).
#[derive(Clone)]
pub struct OnboardingPreviewFrame {
    pub pixels: Pixels,
    pub duration_ms: u32,
}

/// Active phase of the onboarding window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnboardingPhase {
    Setup,
    Welcome { elapsed: f32 },
}

/// The 7 user-selectable NanoDock ecosystem components shown on first launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum OnboardingComponent {
    #[default]
    NanoDock,
    NanoCenter,
    NanoFiles,
    NanoMonitor,
    NanoShot,
    NanoArchive,
    NanoAppManager,
}

impl OnboardingComponent {
    pub const ALL: [Self; 7] = [
        Self::NanoDock,
        Self::NanoCenter,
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
            Self::NanoFiles => 2,
            Self::NanoMonitor => 3,
            Self::NanoShot => 4,
            Self::NanoArchive => 5,
            Self::NanoAppManager => 6,
        }
    }

    #[inline]
    pub const fn key_slug(self) -> &'static str {
        match self {
            Self::NanoDock => "nanodock",
            Self::NanoCenter => "nanocenter",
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
            Self::NanoFiles => "NanoFiles",
            Self::NanoMonitor => "NanoMonitor",
            Self::NanoShot => "NanoShot",
            Self::NanoArchive => "NanoArchive",
            Self::NanoAppManager => "NanoAppManager",
        }
    }

    /// Corresponding real screenshot / animated WebP filename inside `src/images/`.
    #[inline]
    pub const fn preview_filename(self) -> &'static str {
        match self {
            Self::NanoDock => "demo-dock-menubar.webp",
            Self::NanoCenter => "demo-launchpad.webp",
            Self::NanoFiles => "NanoShot_20261218_171332.png",
            Self::NanoMonitor => "all.png",
            Self::NanoShot => "NanoShot.png",
            Self::NanoArchive => "NanoArchive.png",
            Self::NanoAppManager => "NanoAppManager.png",
        }
    }
}

/// Enablement flags for all 7 NanoDock components (all enabled by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnboardingSelection {
    pub nanodock_taskbar: bool,
    pub nanocenter_start_menu: bool,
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
            + (self.nanofiles as usize)
            + (self.nanomonitor as usize)
            + (self.nanoshot as usize)
            + (self.nanoarchive as usize)
            + (self.nanoappmanager as usize)
    }
}

/// Callback invoked once when the user confirms or dismisses the onboarding wizard.
pub type OnboardingCompleteCallback = Arc<dyn Fn(OnboardingSelection) + Send + Sync>;

/// Live state owned by the `"onboarding"` Rune window.
pub struct OnboardingState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduced: bool,
    pub reduce_motion: bool,
    pub phase: OnboardingPhase,
    pub selected: OnboardingComponent,
    pub selection: OnboardingSelection,
    pub previews: [Vec<OnboardingPreviewFrame>; 7],
    pub preview_frame_idx: usize,
    pub(crate) preview_frame_elapsed_ms: f32,
    pub(crate) last_poll_now: Option<f64>,
    pub completed: bool,
    pub on_complete: Option<OnboardingCompleteCallback>,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: true,
            reduced: false,
            reduce_motion: false,
            phase: OnboardingPhase::Setup,
            selected: OnboardingComponent::NanoDock,
            selection: OnboardingSelection::all_enabled(),
            previews: Default::default(),
            preview_frame_idx: 0,
            preview_frame_elapsed_ms: 0.0,
            last_poll_now: None,
            completed: false,
            on_complete: None,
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
        selection: OnboardingSelection,
    ) {
        self.locale = locale;
        self.dark = dark;
        self.reduced = reduced;
        self.reduce_motion = reduce_motion;
        self.phase = OnboardingPhase::Setup;
        self.selected = OnboardingComponent::NanoDock;
        self.selection = selection;
        self.preview_frame_idx = 0;
        self.preview_frame_elapsed_ms = 0.0;
        self.last_poll_now = None;
        self.completed = false;
    }

    pub fn set_preview_frames(
        &mut self,
        component: OnboardingComponent,
        frames: Vec<OnboardingPreviewFrame>,
    ) {
        self.previews[component.index()] = frames;
        if self.selected == component {
            self.preview_frame_idx = 0;
            self.preview_frame_elapsed_ms = 0.0;
        }
    }

    pub fn current_preview_pixels(&self) -> Option<&Pixels> {
        let frames = &self.previews[self.selected.index()];
        if frames.is_empty() {
            return None;
        }
        let idx = if self.reduce_motion {
            0
        } else {
            self.preview_frame_idx % frames.len()
        };
        Some(&frames[idx].pixels)
    }

    pub fn select_component(&mut self, component: OnboardingComponent) {
        if self.selected != component {
            self.selected = component;
            self.preview_frame_idx = 0;
            self.preview_frame_elapsed_ms = 0.0;
            self.last_poll_now = None;
        }
    }

    /// Commits the user's component selection and enters the blue artistic welcome animation.
    pub fn start_welcome(&mut self) {
        let sel = self.selection;
        self.commit_once(sel);
        self.phase = OnboardingPhase::Welcome { elapsed: 0.0 };
        self.last_poll_now = None;
    }

    pub(crate) fn commit_once(&mut self, selection: OnboardingSelection) {
        if self.completed {
            return;
        }
        self.completed = true;
        if let Some(cb) = self.on_complete.clone() {
            cb(selection);
        }
    }
}

/// Advances animated WebP previews during Setup and drives the welcome splash auto-close timer.
pub fn onboarding_poll(s: &mut OnboardingState, now: f64, tx: &mut Tx) -> bool {
    match s.phase {
        OnboardingPhase::Welcome { elapsed } => {
            let dt = match s.last_poll_now {
                Some(prev) if now > prev => ((now - prev) as f32).clamp(0.0, 0.1),
                _ => 1.0 / 60.0,
            };
            s.last_poll_now = Some(now);
            let next = elapsed + dt;
            let limit = if s.reduce_motion {
                WELCOME_REDUCE_MOTION_SECS
            } else {
                WELCOME_DURATION_SECS
            };
            if next >= limit {
                s.last_poll_now = None;
                tx.close_window();
                return false;
            }
            s.phase = OnboardingPhase::Welcome { elapsed: next };
            tx.wake_after(Duration::from_millis(16));
            true
        }
        OnboardingPhase::Setup => {
            if s.completed || s.reduce_motion {
                s.last_poll_now = None;
                return false;
            }
            let frames = &s.previews[s.selected.index()];
            if frames.len() <= 1 {
                s.last_poll_now = None;
                return false;
            }
            let dt_ms = match s.last_poll_now {
                Some(prev) if now > prev => ((now - prev) as f32 * 1000.0).clamp(0.0, 120.0),
                _ => 16.0,
            };
            s.last_poll_now = Some(now);
            s.preview_frame_elapsed_ms += dt_ms;
            let cur_idx = s.preview_frame_idx % frames.len();
            let frame_dur = (frames[cur_idx].duration_ms.max(25)) as f32;
            let mut changed = false;
            if s.preview_frame_elapsed_ms >= frame_dur {
                s.preview_frame_elapsed_ms %= frame_dur;
                s.preview_frame_idx = (cur_idx + 1) % frames.len();
                changed = true;
            }
            tx.wake_after(Duration::from_millis(24));
            changed
        }
    }
}

pub(super) struct ComponentCopy {
    pub subtitle: &'static str,
    pub summary: &'static str,
    pub trigger_hint: &'static str,
}

pub(super) struct WindowCopy {
    pub window_title: &'static str,
    pub enable_all: &'static str,
    pub disable_all: &'static str,
    pub start_using: &'static str,
    pub loading_preview: &'static str,
}

pub(super) fn window_copy(locale: UiLocale) -> WindowCopy {
    match locale {
        UiLocale::ZhCn => WindowCopy {
            window_title: "NanoDock · 首次使用引导",
            enable_all: "全部启用",
            disable_all: "全部关闭",
            start_using: "开始使用 NanoDock",
            loading_preview: "正在加载预览…",
        },
        UiLocale::ZhTw | UiLocale::ZhHk => WindowCopy {
            window_title: "NanoDock · 首次使用引導",
            enable_all: "全部啟用",
            disable_all: "全部關閉",
            start_using: "開始使用 NanoDock",
            loading_preview: "正在載入預覽…",
        },
        UiLocale::EnUs => WindowCopy {
            window_title: "NanoDock · Welcome Setup",
            enable_all: "Enable All",
            disable_all: "Disable All",
            start_using: "Start Using NanoDock",
            loading_preview: "Loading preview…",
        },
    }
}

pub(super) fn component_copy(c: OnboardingComponent, locale: UiLocale) -> ComponentCopy {
    match locale {
        UiLocale::EnUs => match c {
            OnboardingComponent::NanoDock => ComponentCopy {
                subtitle: "System Taskbar",
                summary: "Floating Liquid Glass Dock with fisheye magnification and live window previews.",
                trigger_hint: "Pinned at bottom · Ctrl+Alt+Shift+Q emergency restore",
            },
            OnboardingComponent::NanoCenter => ComponentCopy {
                subtitle: "Start Menu",
                summary: "Frosted-glass Start Menu with instant search, categories, and quick power controls.",
                trigger_hint: "Press Win key to toggle · Win+D/E/L shortcuts preserved",
            },
            OnboardingComponent::NanoFiles => ComponentCopy {
                subtitle: "File Explorer",
                summary: "Multi-tab native file manager with drag-and-drop shelf and Quick Look preview.",
                trigger_hint: "Alt+E or click the Dock Finder icon",
            },
            OnboardingComponent::NanoMonitor => ComponentCopy {
                subtitle: "Task Manager",
                summary: "Real-time per-core CPU, GPU, process tree, and port monitor with system guard.",
                trigger_hint: "Alt+M or Ctrl+Shift+Esc",
            },
            OnboardingComponent::NanoShot => ComponentCopy {
                subtitle: "Screenshot Tool",
                summary: "Pixel-accurate capture with color loupe, vector annotations, pins, and offline OCR.",
                trigger_hint: "Ctrl+Shift+S to capture · Alt+Shift+H for history",
            },
            OnboardingComponent::NanoArchive => ComponentCopy {
                subtitle: "Archive Utility",
                summary: "Native ZIP/7z/RAR/TAR.ZST archiver with smart anti-spill extraction and AES-256.",
                trigger_hint: "Alt+A or open archives directly in NanoFiles",
            },
            OnboardingComponent::NanoAppManager => ComponentCopy {
                subtitle: "App Management Center",
                summary: "Visualizes app/data/cache storage with one-click cleanup and reversible quarantine.",
                trigger_hint: "Alt+U or right-click Uninstall in Launchpad",
            },
        },
        UiLocale::ZhTw | UiLocale::ZhHk => match c {
            OnboardingComponent::NanoDock => ComponentCopy {
                subtitle: "系統工作列",
                summary: "懸浮液態玻璃 Dock，支援懸停魚眼放大、即時視窗預覽與無損守護。",
                trigger_hint: "螢幕底部常駐 · Ctrl+Alt+Shift+Q 一鍵還原",
            },
            OnboardingComponent::NanoCenter => ComponentCopy {
                subtitle: "開始功能表",
                summary: "單按 Win 鍵呼出液態玻璃開始功能表，整合搜尋、分類與電源選單。",
                trigger_hint: "單按 Win 鍵開啟 · 保留 Win+D / Win+E / Win+L 組合鍵",
            },
            OnboardingComponent::NanoFiles => ComponentCopy {
                subtitle: "檔案總管",
                summary: "原生多頁籤檔案管理器，支援左側拖拽暫存架與空白鍵快速預覽。",
                trigger_hint: "Alt+E 或點擊 Dock 檔案圖示",
            },
            OnboardingComponent::NanoMonitor => ComponentCopy {
                subtitle: "工作管理員",
                summary: "硬體級處理程序、大小核逐核負載、GPU 遙測與連接埠排查工具。",
                trigger_hint: "Alt+M 或 Ctrl+Shift+Esc",
            },
            OnboardingComponent::NanoShot => ComponentCopy {
                subtitle: "截圖工具",
                summary: "配備像素放大鏡取色、15 種向量標註、置頂貼圖與離線 OCR 辨識。",
                trigger_hint: "Ctrl+Shift+S 截圖 · Alt+Shift+H 查看歷史",
            },
            OnboardingComponent::NanoArchive => ComponentCopy {
                subtitle: "壓縮工具",
                summary: "純 Rust 支援 ZIP/7z/RAR/TAR.ZST，具備智慧防炸目錄與 AES-256 加密。",
                trigger_hint: "Alt+A 或於 NanoFiles 中直接瀏覽壓縮檔",
            },
            OnboardingComponent::NanoAppManager => ComponentCopy {
                subtitle: "應用程式管理中心",
                summary: "視覺化拆分本體/資料/快取空間，支援一鍵清快取與隔離區安全還原。",
                trigger_hint: "Alt+U 或於啟動台右鍵解除安裝",
            },
        },
        UiLocale::ZhCn => match c {
            OnboardingComponent::NanoDock => ComponentCopy {
                subtitle: "系统任务栏",
                summary: "悬浮液态玻璃 Dock，支持高斯鱼眼放大、实时窗口预览与无损任务栏守护。",
                trigger_hint: "屏幕底部悬浮常驻 · Ctrl+Alt+Shift+Q 随时一键还原",
            },
            OnboardingComponent::NanoCenter => ComponentCopy {
                subtitle: "开始菜单",
                summary: "单按 Win 键秒开液态玻璃开始菜单，集成搜索、分类筛选与快捷电源栏。",
                trigger_hint: "单按 Win 键打开 · 保留 Win+D / Win+E / Win+L 组合键",
            },
            OnboardingComponent::NanoFiles => ComponentCopy {
                subtitle: "文件资源管理器",
                summary: "原生多标签文件管理器，支持左侧拖拽暂存架、压缩包浏览与空格预览。",
                trigger_hint: "Alt+E 或点击 Dock 访达图标",
            },
            OnboardingComponent::NanoMonitor => ComponentCopy {
                subtitle: "任务管理器",
                summary: "硬件级进程树、大小核单核负载、GPU/显存遥测与开发端口占用排查。",
                trigger_hint: "Alt+M 或 Ctrl+Shift+Esc",
            },
            OnboardingComponent::NanoShot => ComponentCopy {
                subtitle: "截图工具",
                summary: "多屏高 DPI 冻结抓屏，内置像素取色放大镜、15 种标注、贴图与离线 OCR。",
                trigger_hint: "Ctrl+Shift+S 立即截图 · Alt+Shift+H 查看历史",
            },
            OnboardingComponent::NanoArchive => ComponentCopy {
                subtitle: "压缩工具",
                summary: "原生支持 ZIP/7z/RAR/TAR.ZST，提供智能防炸目录解压与 AES-256 加密。",
                trigger_hint: "Alt+A 或在 NanoFiles 中直接浏览压缩包",
            },
            OnboardingComponent::NanoAppManager => ComponentCopy {
                subtitle: "应用管理中心",
                summary: "可视化拆分本体/数据/缓存占用，支持一键清缓存与隔离区安全回滚。",
                trigger_hint: "Alt+U 或在启动台右键卸载触发",
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_selection_enables_all_seven_components() {
        let mut sel = OnboardingSelection::default();
        assert_eq!(sel.enabled_count(), 7);
        for c in OnboardingComponent::ALL {
            assert!(sel.is_enabled(c));
        }
        sel.toggle(OnboardingComponent::NanoShot);
        assert!(!sel.is_enabled(OnboardingComponent::NanoShot));
        assert_eq!(sel.enabled_count(), 6);
        sel.set_all(false);
        assert_eq!(sel.enabled_count(), 0);
        sel.set_all(true);
        assert_eq!(sel.enabled_count(), 7);
    }

    #[test]
    fn all_seven_components_have_complete_four_locale_copy_and_filenames() {
        for &locale in UiLocale::ALL {
            let wc = window_copy(locale);
            assert!(!wc.window_title.is_empty());
            assert!(!wc.start_using.is_empty());
            for c in OnboardingComponent::ALL {
                let cc = component_copy(c, locale);
                assert!(!cc.subtitle.is_empty());
                assert!(!cc.summary.is_empty());
                assert!(!cc.trigger_hint.is_empty());
                assert!(!c.preview_filename().is_empty());
            }
        }
    }

    #[test]
    fn start_welcome_commits_once_and_transitions_phase() {
        let mut st = OnboardingState::default();
        assert_eq!(st.phase, OnboardingPhase::Setup);
        st.start_welcome();
        assert!(st.completed);
        assert_eq!(st.phase, OnboardingPhase::Welcome { elapsed: 0.0 });
    }
}

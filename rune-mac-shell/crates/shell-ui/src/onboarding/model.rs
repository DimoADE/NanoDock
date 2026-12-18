//! State model for the borderless first-launch welcome splash (`Hello Nano's World`)
//! and the shared 7-component enablement model used by Settings "组件管理".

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

/// The 7 core NanoDock ecosystem components managed in Settings -> 组件管理.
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

    /// Concise role subtitle shown beside the component switch in Settings -> 组件管理.
    #[inline]
    pub const fn subtitle(self, locale: UiLocale) -> &'static str {
        match locale {
            UiLocale::EnUs => match self {
                Self::NanoDock => "System Taskbar",
                Self::NanoCenter => "Start Menu",
                Self::NanoFiles => "File Explorer",
                Self::NanoMonitor => "Task Manager",
                Self::NanoShot => "Screenshot Tool",
                Self::NanoArchive => "Archive Utility",
                Self::NanoAppManager => "App Management Center",
            },
            UiLocale::ZhTw | UiLocale::ZhHk => match self {
                Self::NanoDock => "系統工作列",
                Self::NanoCenter => "開始功能表",
                Self::NanoFiles => "檔案總管",
                Self::NanoMonitor => "工作管理員",
                Self::NanoShot => "截圖工具",
                Self::NanoArchive => "壓縮工具",
                Self::NanoAppManager => "應用程式管理中心",
            },
            UiLocale::ZhCn => match self {
                Self::NanoDock => "系统任务栏",
                Self::NanoCenter => "开始菜单",
                Self::NanoFiles => "文件资源管理器",
                Self::NanoMonitor => "任务管理器",
                Self::NanoShot => "截图工具",
                Self::NanoArchive => "压缩工具",
                Self::NanoAppManager => "应用管理中心",
            },
        }
    }
}

/// Enablement flags for all 7 NanoDock core components (all enabled by default).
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
    fn all_seven_components_have_four_locale_subtitles() {
        for &locale in UiLocale::ALL {
            for c in OnboardingComponent::ALL {
                let sub = c.subtitle(locale);
                assert!(!sub.is_empty());
                assert!(!sub.contains("DIP"));
                assert!(!sub.contains("::"));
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

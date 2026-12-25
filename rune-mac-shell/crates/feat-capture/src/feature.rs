//! Layer 2 microkernel integration for NanoShot: [`CaptureFeature`] implementing both
//! [`nano_shell_api::ShellFeature`] and [`nano_shell_api::SettingsContributor`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use nano_config::{NanoShotPreferences, ShellSettings, ShortcutAction};
use nano_i18n::UiLocale;
use nano_shell_api::{
    AppCommand, CommandHandled, FeatureError, FeatureId, FeatureInitCtx, FeatureRuntimeCtx,
    SettingsContributor, SettingsGroup, SettingsNavItem, SettingsRenderCtx, ShellFeature,
    WindowSurfaceKind,
};
use rune::{El, TextStyle, TxHandler, col, el, icon, row, spacer, text};
use shell_ui::colors::{MonitorPalette, monitor_palette};

use crate::host::NanoShotController;

/// Stable Layer 2 microkernel identifier for the NanoShot vertical feature crate.
pub const CAPTURE_FEATURE_ID: FeatureId = FeatureId::new("feat.capture");

/// Settings page identifier for NanoShot general capture, annotation, pin, and OCR preferences.
pub const CAPTURE_SETTINGS_PAGE_GENERAL: &str = "capture.general";

/// Settings page identifier for NanoShot region MP4/GIF recording, border, and Key/Mouse HUD
/// preferences.
pub const CAPTURE_SETTINGS_PAGE_RECORDING: &str = "capture.recording";

/// Custom command verb starting an interactive multi-monitor region capture.
pub const CAPTURE_VERB_CAPTURE: &str = "capture";

/// Custom command verb pinning the current clipboard image, HEX color, or text.
pub const CAPTURE_VERB_PIN_CLIPBOARD: &str = "pin_clipboard";

/// Custom command verb toggling visibility of all floating desktop pin windows.
pub const CAPTURE_VERB_TOGGLE_PINS: &str = "toggle_pins";

/// Custom command verb restoring the most recently closed pin window.
pub const CAPTURE_VERB_RESTORE_PIN: &str = "restore_pin";

/// Custom command verb opening the floating right-docked History rail.
pub const CAPTURE_VERB_OPEN_HISTORY: &str = "open_history";

/// Custom command verb toggling the floating right-docked History rail.
pub const CAPTURE_VERB_TOGGLE_HISTORY: &str = "toggle_history";

/// Custom command verb clearing persisted NanoShot history entries.
pub const CAPTURE_VERB_CLEAR_HISTORY: &str = "clear_history";

/// Observable command trace recorded by [`CaptureFeature`] for diagnostics and contract tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureHandledCommand {
    StartCapture,
    CloseOverlay,
    OpenHistory,
    CloseHistory,
    ToggleHistory,
    PinClipboard,
    TogglePinsVisibility,
    RestoreClosedPin,
    ClearHistory,
    SyncSettings,
}

/// Self-contained Layer 3 microkernel feature mounting NanoShot onto `nano-shell-api`.
pub struct CaptureFeature {
    controller: RwLock<Option<Arc<NanoShotController>>>,
    latest_prefs: RwLock<NanoShotPreferences>,
    last_command: Mutex<Option<CaptureHandledCommand>>,
    initialized: AtomicBool,
    shutdown_called: AtomicBool,
}

impl Default for CaptureFeature {
    fn default() -> Self {
        Self::detached()
    }
}

impl CaptureFeature {
    /// Creates a [`CaptureFeature`] bound to a live [`NanoShotController`].
    #[must_use]
    pub fn new(controller: Arc<NanoShotController>) -> Self {
        Self {
            controller: RwLock::new(Some(controller)),
            latest_prefs: RwLock::new(NanoShotPreferences::default()),
            last_command: Mutex::new(None),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
        }
    }

    /// Creates a detached [`CaptureFeature`] without an attached controller (for early registry
    /// bootstrapping, settings rendering, or isolated contract tests).
    #[must_use]
    pub fn detached() -> Self {
        Self {
            controller: RwLock::new(None),
            latest_prefs: RwLock::new(NanoShotPreferences::default()),
            last_command: Mutex::new(None),
            initialized: AtomicBool::new(false),
            shutdown_called: AtomicBool::new(false),
        }
    }

    /// Attaches or replaces the underlying [`NanoShotController`].
    pub fn attach_controller(&self, controller: Arc<NanoShotController>) {
        if self.initialized.load(Ordering::Acquire) {
            controller.sync_preferences(self.latest_preferences());
        }
        *self
            .controller
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(controller);
    }

    /// Returns a cloned [`NanoShotController`] handle when attached.
    #[must_use]
    pub fn controller(&self) -> Option<Arc<NanoShotController>> {
        self.controller
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns `true` when [`ShellFeature::init`] has completed and [`ShellFeature::shutdown`]
    /// has not been called.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// Returns `true` after [`ShellFeature::shutdown`] has executed.
    #[must_use]
    pub fn is_shutdown(&self) -> bool {
        self.shutdown_called.load(Ordering::Acquire)
    }

    /// Returns a cloned snapshot of the latest synchronized [`NanoShotPreferences`].
    #[must_use]
    pub fn latest_preferences(&self) -> NanoShotPreferences {
        self.latest_prefs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns the most recent command observed by [`ShellFeature::handle_command`].
    #[must_use]
    pub fn last_handled_command(&self) -> Option<CaptureHandledCommand> {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn record_command(&self, cmd: CaptureHandledCommand) {
        *self
            .last_command
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(cmd);
    }

    fn handle_custom_verb(&self, verb: &str) -> CommandHandled {
        let ctrl = self.controller();
        match verb {
            CAPTURE_VERB_CAPTURE => {
                self.record_command(CaptureHandledCommand::StartCapture);
                if let Some(c) = ctrl {
                    c.start_region_capture();
                }
                CommandHandled::Handled
            }
            CAPTURE_VERB_PIN_CLIPBOARD => {
                self.record_command(CaptureHandledCommand::PinClipboard);
                if let Some(c) = ctrl {
                    c.pin_from_clipboard();
                }
                CommandHandled::Handled
            }
            CAPTURE_VERB_TOGGLE_PINS => {
                self.record_command(CaptureHandledCommand::TogglePinsVisibility);
                if let Some(c) = ctrl {
                    c.toggle_all_pins_visibility();
                }
                CommandHandled::Handled
            }
            CAPTURE_VERB_RESTORE_PIN => {
                self.record_command(CaptureHandledCommand::RestoreClosedPin);
                if let Some(c) = ctrl {
                    c.restore_last_closed_pin();
                }
                CommandHandled::Handled
            }
            CAPTURE_VERB_OPEN_HISTORY => {
                self.record_command(CaptureHandledCommand::OpenHistory);
                if let Some(c) = ctrl {
                    c.open_history_panel();
                }
                CommandHandled::Handled
            }
            CAPTURE_VERB_TOGGLE_HISTORY => {
                self.record_command(CaptureHandledCommand::ToggleHistory);
                if let Some(c) = ctrl {
                    c.toggle_history_panel();
                }
                CommandHandled::Handled
            }
            CAPTURE_VERB_CLEAR_HISTORY => {
                self.record_command(CaptureHandledCommand::ClearHistory);
                if let Some(c) = ctrl {
                    c.clear_history();
                }
                CommandHandled::Handled
            }
            _ => CommandHandled::Ignored,
        }
    }
}

impl ShellFeature for CaptureFeature {
    fn id(&self) -> FeatureId {
        CAPTURE_FEATURE_ID
    }

    fn init(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        let mut prefs = ctx.settings.preferences.shot.clone();
        prefs.normalize();
        *self
            .latest_prefs
            .write()
            .unwrap_or_else(PoisonError::into_inner) = prefs.clone();
        self.shutdown_called.store(false, Ordering::Release);
        self.initialized.store(true, Ordering::Release);
        if let Some(ctrl) = self.controller() {
            ctrl.sync_preferences(prefs);
        }
        Ok(())
    }

    fn handle_command(&self, cmd: &AppCommand, _ctx: &FeatureRuntimeCtx) -> CommandHandled {
        match cmd {
            AppCommand::OpenWindow(WindowSurfaceKind::ShotOverlay) => {
                self.record_command(CaptureHandledCommand::StartCapture);
                if let Some(ctrl) = self.controller() {
                    ctrl.start_region_capture();
                }
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::ShotOverlay) => {
                self.record_command(CaptureHandledCommand::CloseOverlay);
                if let Some(ctrl) = self.controller() {
                    ctrl.close_overlay();
                }
                CommandHandled::Handled
            }
            AppCommand::OpenWindow(WindowSurfaceKind::ShotHistory) => {
                self.record_command(CaptureHandledCommand::OpenHistory);
                if let Some(ctrl) = self.controller() {
                    ctrl.open_history_panel();
                }
                CommandHandled::Handled
            }
            AppCommand::CloseWindow(WindowSurfaceKind::ShotHistory) => {
                self.record_command(CaptureHandledCommand::CloseHistory);
                if let Some(ctrl) = self.controller() {
                    ctrl.close_history_panel();
                }
                CommandHandled::Handled
            }
            AppCommand::ToggleWindow(WindowSurfaceKind::ShotHistory) => {
                self.record_command(CaptureHandledCommand::ToggleHistory);
                if let Some(ctrl) = self.controller() {
                    ctrl.toggle_history_panel();
                }
                CommandHandled::Handled
            }
            AppCommand::TriggerShortcut {
                action: ShortcutAction::CaptureScreenshot,
            } => {
                self.record_command(CaptureHandledCommand::StartCapture);
                if let Some(ctrl) = self.controller() {
                    ctrl.start_region_capture();
                }
                CommandHandled::Handled
            }
            AppCommand::TriggerShortcut {
                action: ShortcutAction::OpenShotHistory,
            } => {
                self.record_command(CaptureHandledCommand::ToggleHistory);
                if let Some(ctrl) = self.controller() {
                    ctrl.toggle_history_panel();
                }
                CommandHandled::Handled
            }
            AppCommand::SyncSettings(settings) => {
                self.record_command(CaptureHandledCommand::SyncSettings);
                self.on_settings_changed(settings);
                CommandHandled::Ignored
            }
            AppCommand::Custom {
                feature,
                verb,
                payload: _,
            } if *feature == CAPTURE_FEATURE_ID => self.handle_custom_verb(verb.as_str()),
            _ => CommandHandled::Ignored,
        }
    }

    fn on_settings_changed(&self, settings: &Arc<ShellSettings>) {
        let mut prefs = settings.preferences.shot.clone();
        prefs.normalize();
        *self
            .latest_prefs
            .write()
            .unwrap_or_else(PoisonError::into_inner) = prefs.clone();
        if let Some(ctrl) = self.controller() {
            ctrl.sync_preferences(prefs);
        }
    }

    fn shutdown(&self) {
        self.initialized.store(false, Ordering::Release);
        self.shutdown_called.store(true, Ordering::Release);
        if let Some(ctrl) = self.controller() {
            ctrl.shutdown();
        }
    }
}

impl SettingsContributor for CaptureFeature {
    fn group(&self) -> SettingsGroup {
        SettingsGroup::Productivity
    }

    fn owns_page(&self, page_id: &str) -> bool {
        matches!(
            page_id,
            CAPTURE_SETTINGS_PAGE_GENERAL | CAPTURE_SETTINGS_PAGE_RECORDING
        )
    }

    fn nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        let (gen_title, gen_sub, gen_kw) = match locale {
            UiLocale::ZhCn => (
                "NanoShot 截图与贴图",
                "区域截图、标注、贴图、滚动长图与 OCR 识字",
                vec!["截图", "贴图", "标注", "长图", "ocr", "取色", "nanoshot", "screenshot"],
            ),
            UiLocale::ZhTw => (
                "NanoShot 截圖與貼圖",
                "區域截圖、標註、貼圖、捲動長圖與 OCR 辨識",
                vec!["截圖", "貼圖", "標註", "長圖", "ocr", "取色", "nanoshot", "screenshot"],
            ),
            UiLocale::ZhHk => (
                "NanoShot 截圖與貼圖",
                "區域截圖、標註、貼圖、捲動長圖與 OCR 辨識",
                vec!["截圖", "貼圖", "標註", "長圖", "ocr", "取色", "nanoshot", "screenshot"],
            ),
            UiLocale::EnUs => (
                "NanoShot Capture",
                "Region screenshot, annotation, floating pins, scroll stitch, and OCR",
                vec!["capture", "screenshot", "pin", "annotate", "ocr", "stitch", "nanoshot"],
            ),
        };
        let (rec_title, rec_sub, rec_kw) = match locale {
            UiLocale::ZhCn => (
                "区域录屏与按键显示",
                "MP4/GIF 录制帧率、音频源、选区边框与按键 HUD",
                vec!["录屏", "mp4", "gif", "帧率", "选区边框", "按键显示", "recording"],
            ),
            UiLocale::ZhTw => (
                "區域錄影與按鍵顯示",
                "MP4/GIF 錄影幀率、音訊來源、選區邊框與按鍵 HUD",
                vec!["錄影", "mp4", "gif", "幀率", "選區邊框", "按鍵顯示", "recording"],
            ),
            UiLocale::ZhHk => (
                "區域錄影與按鍵顯示",
                "MP4/GIF 錄影幀率、音訊來源、選區邊框與按鍵 HUD",
                vec!["錄影", "mp4", "gif", "幀率", "選區邊框", "按鍵顯示", "recording"],
            ),
            UiLocale::EnUs => (
                "Screen Recording & HUD",
                "MP4/GIF frame rate, audio capture, selection border, and key/mouse HUD",
                vec!["record", "recording", "mp4", "gif", "fps", "hud", "border"],
            ),
        };

        vec![
            SettingsNavItem {
                page_id: CAPTURE_SETTINGS_PAGE_GENERAL.to_owned(),
                group: SettingsGroup::Productivity,
                order: 30,
                title: gen_title.to_owned(),
                subtitle: Some(gen_sub.to_owned()),
                icon_name: "camera.viewfinder".to_owned(),
                keywords: gen_kw.into_iter().map(str::to_owned).collect(),
            },
            SettingsNavItem {
                page_id: CAPTURE_SETTINGS_PAGE_RECORDING.to_owned(),
                group: SettingsGroup::Productivity,
                order: 31,
                title: rec_title.to_owned(),
                subtitle: Some(rec_sub.to_owned()),
                icon_name: "record.circle".to_owned(),
                keywords: rec_kw.into_iter().map(str::to_owned).collect(),
            },
        ]
    }

    fn render_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> El {
        let theme = MacTheme {
            dark: ctx.dark,
            reduce_transparency: ctx.reduce_transparency,
            reduce_motion: ctx.reduce_motion,
            ..Default::default()
        };
        let mon = monitor_palette(ctx.dark, ctx.reduce_transparency);
        let prefs = &ctx.settings.preferences.shot;

        match page_id {
            CAPTURE_SETTINGS_PAGE_GENERAL => {
                render_general_capture_page(prefs, ctx, &theme, &mon)
            }
            CAPTURE_SETTINGS_PAGE_RECORDING => {
                render_recording_capture_page(prefs, ctx, &theme, &mon)
            }
            _ => el().key("feat-capture-settings-unknown"),
        }
    }
}

fn render_general_capture_page(
    prefs: &NanoShotPreferences,
    ctx: &SettingsRenderCtx,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let loc = ctx.locale;
    let on_off = |enabled: bool| localized_on_off(loc, enabled);
    let fmt_name = match prefs.image_format {
        1 => "JPEG",
        2 => "WebP",
        _ => "PNG",
    };
    let ocr_name = match prefs.ocr_provider {
        1 => "PaddleOCR",
        2 => "AI Vision",
        _ => "Windows OCR",
    };
    let (title, sub, start_lbl, hist_lbl) = match loc {
        UiLocale::ZhCn => (
            "NanoShot 截图与贴图",
            "全局区域截图、矢量标注、桌面贴图、滚动长图与多引擎 OCR",
            "开始截图",
            "历史记录",
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "NanoShot 截圖與貼圖",
            "全域區域截圖、向量標註、桌面貼圖、捲動長圖與多引擎 OCR",
            "開始截圖",
            "歷史記錄",
        ),
        UiLocale::EnUs => (
            "NanoShot Capture",
            "Region screenshot, vector annotation, floating pins, scroll stitch, and OCR",
            "Start Capture",
            "History",
        ),
    };
    let emit_cap = ctx.clone();
    let capture_btn = MacButton::new(start_lbl)
        .key("feat-capture-settings-start-btn")
        .icon(&MacIcon::CAMERA_LENS)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Small)
        .build(theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_cap.emit(AppCommand::OpenWindow(WindowSurfaceKind::ShotOverlay));
        }));
    let emit_hist = ctx.clone();
    let history_btn = MacButton::new(hist_lbl)
        .key("feat-capture-settings-history-btn")
        .icon(&MacIcon::HISTORY_CLOCK)
        .size(ControlSize::Small)
        .build(theme)
        .hit()
        .on_press(TxHandler::any(move |_tx| {
            let _ = emit_hist.emit(AppCommand::OpenWindow(WindowSurfaceKind::ShotHistory));
        }));

    let labels = general_row_labels(loc);
    let save_dir = if prefs.save_directory.trim().is_empty() {
        default_dir_label(loc)
    } else {
        prefs.save_directory.as_str()
    };

    col()
        .key("feat-capture-settings-general")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(12.0)
        .child(settings_header(
            title,
            sub,
            &MacIcon::CAMERA_LENS,
            theme,
            Some(row().gap(8.0).center_y().child(history_btn).child(capture_btn)),
        ))
        .child(settings_card(
            "feat-capture-settings-capture-card",
            vec![
                settings_kv_row(labels.enabled, on_off(prefs.enabled), theme),
                settings_kv_row(labels.format, fmt_name, theme),
                settings_kv_row(labels.auto_snap, on_off(prefs.auto_snap_windows), theme),
                settings_kv_row(
                    labels.hide_shell,
                    on_off(prefs.hide_shell_during_capture),
                    theme,
                ),
                settings_kv_row(labels.save_dir, save_dir, theme),
            ],
            theme,
            mon,
        ))
        .child(settings_card(
            "feat-capture-settings-pin-ocr-card",
            vec![
                settings_kv_row(
                    labels.pin_opacity,
                    &format!("{}%", prefs.pin_default_opacity),
                    theme,
                ),
                settings_kv_row(labels.ocr_engine, ocr_name, theme),
                settings_kv_row(
                    labels.history_limit,
                    &format!("{}", prefs.history_limit),
                    theme,
                ),
                settings_kv_row(
                    labels.completion_toast,
                    on_off(prefs.show_completion_toast),
                    theme,
                ),
            ],
            theme,
            mon,
        ))
}

fn render_recording_capture_page(
    prefs: &NanoShotPreferences,
    ctx: &SettingsRenderCtx,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let loc = ctx.locale;
    let on_off = |enabled: bool| localized_on_off(loc, enabled);
    let fmt_name = if prefs.record_format == 1 { "GIF" } else { "MP4 (H.264)" };
    let audio_name = match (loc, prefs.record_audio_source) {
        (UiLocale::EnUs, 1) => "System Audio",
        (UiLocale::EnUs, 2) => "Microphone",
        (UiLocale::EnUs, 3) => "System + Mic",
        (UiLocale::EnUs, _) => "Muted",
        (UiLocale::ZhTw | UiLocale::ZhHk, 1) => "系統音訊",
        (UiLocale::ZhTw | UiLocale::ZhHk, 2) => "麥克風",
        (UiLocale::ZhTw | UiLocale::ZhHk, 3) => "系統 + 麥克風",
        (UiLocale::ZhTw | UiLocale::ZhHk, _) => "靜音",
        (UiLocale::ZhCn, 1) => "系统音频",
        (UiLocale::ZhCn, 2) => "麦克风",
        (UiLocale::ZhCn, 3) => "系统 + 麦克风",
        (UiLocale::ZhCn, _) => "静音",
    };
    let (title, sub) = match loc {
        UiLocale::ZhCn => (
            "区域录屏与按键显示",
            "配置 MP4/GIF 输出参数、音频录制、录屏选区外边框与按键鼠 HUD",
        ),
        UiLocale::ZhTw | UiLocale::ZhHk => (
            "區域錄影與按鍵顯示",
            "設定 MP4/GIF 輸出參數、音訊錄製、錄影選區外邊框與按鍵鼠 HUD",
        ),
        UiLocale::EnUs => (
            "Screen Recording & HUD",
            "Configure MP4/GIF output, audio source, capture border, and key/mouse HUD",
        ),
    };
    let labels = recording_row_labels(loc);
    let rec_dir = if prefs.record_save_directory.trim().is_empty() {
        default_dir_label(loc)
    } else {
        prefs.record_save_directory.as_str()
    };

    col()
        .key("feat-capture-settings-recording")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(12.0)
        .child(settings_header(
            title,
            sub,
            &MacIcon::RECORD_CIRCLE,
            theme,
            None,
        ))
        .child(settings_card(
            "feat-capture-settings-record-card",
            vec![
                settings_kv_row(labels.format, fmt_name, theme),
                settings_kv_row(labels.fps, &format!("{} fps", prefs.record_fps), theme),
                settings_kv_row(labels.countdown, &format!("{} s", prefs.record_delay_secs), theme),
                settings_kv_row(labels.audio, audio_name, theme),
                settings_kv_row(labels.cursor, on_off(prefs.record_show_cursor), theme),
                settings_kv_row(labels.hud, on_off(prefs.record_show_input_hud), theme),
                settings_kv_row(
                    labels.border,
                    on_off(prefs.record_show_selection_border),
                    theme,
                ),
                settings_kv_row(labels.save_dir, rec_dir, theme),
            ],
            theme,
            mon,
        ))
}

struct GeneralRowLabels {
    enabled: &'static str,
    format: &'static str,
    auto_snap: &'static str,
    hide_shell: &'static str,
    save_dir: &'static str,
    pin_opacity: &'static str,
    ocr_engine: &'static str,
    history_limit: &'static str,
    completion_toast: &'static str,
}

fn general_row_labels(locale: UiLocale) -> GeneralRowLabels {
    match locale {
        UiLocale::ZhCn => GeneralRowLabels {
            enabled: "启用 NanoShot",
            format: "默认图片格式",
            auto_snap: "智能窗口与元素吸附",
            hide_shell: "截图时隐藏 Dock 与菜单栏",
            save_dir: "默认保存目录",
            pin_opacity: "贴图默认不透明度",
            ocr_engine: "OCR 识字引擎",
            history_limit: "历史记录上限",
            completion_toast: "完成后显示通知卡片",
        },
        UiLocale::ZhTw | UiLocale::ZhHk => GeneralRowLabels {
            enabled: "啟用 NanoShot",
            format: "預設圖片格式",
            auto_snap: "智慧視窗與元素吸附",
            hide_shell: "截圖時隱藏 Dock 與選單列",
            save_dir: "預設儲存目錄",
            pin_opacity: "貼圖預設不透明度",
            ocr_engine: "OCR 辨識引擎",
            history_limit: "歷史記錄上限",
            completion_toast: "完成後顯示通知卡片",
        },
        UiLocale::EnUs => GeneralRowLabels {
            enabled: "Enable NanoShot",
            format: "Default Image Format",
            auto_snap: "Smart Window & UIA Snap",
            hide_shell: "Hide Dock & MenuBar During Capture",
            save_dir: "Default Save Directory",
            pin_opacity: "Default Pin Opacity",
            ocr_engine: "OCR Engine",
            history_limit: "History Entry Limit",
            completion_toast: "Show Completion Toast",
        },
    }
}

struct RecordingRowLabels {
    format: &'static str,
    fps: &'static str,
    countdown: &'static str,
    audio: &'static str,
    cursor: &'static str,
    hud: &'static str,
    border: &'static str,
    save_dir: &'static str,
}

fn recording_row_labels(locale: UiLocale) -> RecordingRowLabels {
    match locale {
        UiLocale::ZhCn => RecordingRowLabels {
            format: "录屏输出格式",
            fps: "录屏帧率",
            countdown: "开始前倒计时",
            audio: "音频录制来源",
            cursor: "录制鼠标指针",
            hud: "实时按键与点击 HUD",
            border: "显示录屏选区外边框",
            save_dir: "录屏保存目录",
        },
        UiLocale::ZhTw | UiLocale::ZhHk => RecordingRowLabels {
            format: "錄影輸出格式",
            fps: "錄影幀率",
            countdown: "開始前倒數計時",
            audio: "音訊錄製來源",
            cursor: "錄製滑鼠游標",
            hud: "即時按鍵與點擊 HUD",
            border: "顯示錄影選區外邊框",
            save_dir: "錄影儲存目錄",
        },
        UiLocale::EnUs => RecordingRowLabels {
            format: "Recording Format",
            fps: "Frame Rate",
            countdown: "Start Countdown",
            audio: "Audio Source",
            cursor: "Include Mouse Cursor",
            hud: "Key & Mouse Click HUD",
            border: "Show Recording Region Border",
            save_dir: "Recording Directory",
        },
    }
}

fn default_dir_label(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "默认（Pictures/NanoShot）",
        UiLocale::ZhTw | UiLocale::ZhHk => "預設（Pictures/NanoShot）",
        UiLocale::EnUs => "Default (Pictures/NanoShot)",
    }
}

fn localized_on_off(locale: UiLocale, enabled: bool) -> &'static str {
    match (locale, enabled) {
        (UiLocale::EnUs, true) => "Enabled",
        (UiLocale::EnUs, false) => "Disabled",
        (UiLocale::ZhTw | UiLocale::ZhHk, true) => "已啟用",
        (UiLocale::ZhTw | UiLocale::ZhHk, false) => "已停用",
        (UiLocale::ZhCn, true) => "已启用",
        (UiLocale::ZhCn, false) => "已停用",
    }
}

fn settings_header(
    title: &str,
    subtitle: &str,
    glyph: &'static rune::Icon,
    theme: &MacTheme,
    trailing: Option<El>,
) -> El {
    let p = theme.palette();
    let mut header = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            el().size(32.0, 32.0)
                .radius(8.0)
                .continuous_corners()
                .fill(theme.accent_color().alpha(if theme.dark { 0.22 } else { 0.12 }))
                .center()
                .child(icon(glyph, 16.0).color(theme.accent_color()).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(TextStyle::new(15.0, 640.0))
                        .color(p.label_primary)
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        );
    if let Some(extra) = trailing {
        header = header.child(spacer()).child(extra);
    }
    header
}

fn settings_card(key: &'static str, rows: Vec<El>, theme: &MacTheme, mon: &MonitorPalette) -> El {
    let mut card = col()
        .key(key)
        .w_full()
        .px(14.0)
        .py(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border);
    let total = rows.len();
    for (idx, item) in rows.into_iter().enumerate() {
        card = card.child(item);
        if idx + 1 < total {
            card = card.child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(mon.card_border)
                    .a11y_hidden(),
            );
        }
    }
    card
}

fn settings_kv_row(label: &str, value: &str, theme: &MacTheme) -> El {
    let p = theme.palette();
    row()
        .w_full()
        .h(30.0)
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .font(TextStyle::new(12.5, 500.0))
                .color(p.label_primary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(spacer())
        .child(
            text(value)
                .font(TextStyle::new(12.0, 520.0).tabular_nums())
                .color(p.label_secondary)
                .truncate(),
        )
}

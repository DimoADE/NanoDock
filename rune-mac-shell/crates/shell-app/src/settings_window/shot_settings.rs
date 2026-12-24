//! NanoShot settings page builders (`ShotGeneral`, `ShotAnnotation`), preference mutation,
//! cached OCR language list, and STA folder picker dialog.

use std::path::PathBuf;
use std::sync::{OnceLock, mpsc};

use shell_capture::OcrLanguageInfo;
use shell_ui::UiLocale;
use shell_ui::settings_window::{Control, Label};
use shell_win32::{ComGuard, OwnedCoTaskMemPwstr, ShellSettings};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows_core::{HSTRING, w};

use crate::state::ShellRuntime;

use Control::*;
use Label::*;

type Pages = [Vec<(Label, Control)>; shell_ui::settings_window::PAGES.len()];

static OCR_LANGUAGES_CACHE: OnceLock<Vec<OcrLanguageInfo>> = OnceLock::new();

fn offline_ocr_languages() -> Vec<OcrLanguageInfo> {
    vec![
        OcrLanguageInfo {
            tag: "zh-Hans-CN".to_owned(),
            display_name: "中文(简体，中国)".to_owned(),
        },
        OcrLanguageInfo {
            tag: "en-US".to_owned(),
            display_name: "English (United States)".to_owned(),
        },
        OcrLanguageInfo {
            tag: "ja-JP".to_owned(),
            display_name: "日本語".to_owned(),
        },
    ]
}

/// Returns installed Windows OCR language packs (cached once per process), or a deterministic
/// representative list in headless `--snap` mode / environments with zero OCR packs installed.
pub(super) fn shot_ocr_languages(is_headless: bool) -> Vec<OcrLanguageInfo> {
    if is_headless {
        return offline_ocr_languages();
    }
    let cached = OCR_LANGUAGES_CACHE.get_or_init(shell_capture::available_ocr_languages);
    if cached.is_empty() {
        offline_ocr_languages()
    } else {
        cached.clone()
    }
}

fn ocr_follow_system_label(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "跟随系统首选语言",
        UiLocale::ZhTw => "跟隨系統偏好語言",
        UiLocale::ZhHk => "跟隨系統首選語言",
        UiLocale::EnUs => "Follow system language",
    }
}

fn accent_color_labels(locale: UiLocale) -> [&'static str; 8] {
    match locale {
        UiLocale::ZhCn => [
            "红色", "橙色", "黄色", "绿色", "蓝色", "紫色", "炭黑色", "白色",
        ],
        UiLocale::ZhTw | UiLocale::ZhHk => [
            "紅色", "橙色", "黃色", "綠色", "藍色", "紫色", "炭黑色", "白色",
        ],
        UiLocale::EnUs => [
            "Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Charcoal", "White",
        ],
    }
}

fn arrow_style_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["锥形实心", "经典三角", "开口细线", "燕尾箭头", "双向箭头", "菱形终点", "圆点起点"]
    } else {
        vec!["Tapered", "Classic", "Chevron", "Barbed", "Double", "Diamond", "Dot Start"]
    }
}

fn line_style_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["实线", "虚线", "点线", "点划线", "双点划线"]
    } else {
        vec!["Solid", "Dashed", "Dotted", "Dash-Dot", "Dash-Dot-Dot"]
    }
}

fn marker_style_labels() -> Vec<&'static str> {
    vec!["1 · 2 · 3", "① · ② · ③", "a · b · c", "A · B · C", "I · II · III"]
}

fn ocr_provider_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["Windows 原生离线 OCR", "本地桥接 OCR", "PP-OCRv4 离线引擎", "AI 多模态视觉模型"]
    } else {
        vec!["Windows Native OCR", "Local Bridge OCR", "PP-OCRv4 Offline", "AI Vision Model"]
    }
}

fn translator_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["免 Key 在线翻译", "AI 模型翻译"]
    } else {
        vec!["Free Web Translate", "AI Model Translate"]
    }
}

fn pin_glow_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["现代蓝光晕边框", "极简柔和灰影"]
    } else {
        vec!["Blue Glow Border", "Soft Gray Shadow"]
    }
}

fn pin_dblclick_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["重新标注", "关闭贴图", "复制图片"]
    } else {
        vec!["Re-annotate", "Close Pin", "Copy Image"]
    }
}

fn record_audio_labels(locale: UiLocale) -> Vec<&'static str> {
    if locale.is_chinese() {
        vec!["不录制声音", "系统声音", "麦克风", "系统 + 麦克风"]
    } else {
        vec!["Mute", "System Audio", "Microphone", "System + Mic"]
    }
}

fn display_save_directory(save_directory: &str, is_headless: bool) -> String {
    let trimmed = save_directory.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    if is_headless {
        return "Pictures\\NanoShot".to_owned();
    }
    let default_dir = shell_capture::default_save_directory();
    let text = default_dir.to_string_lossy().into_owned();
    if text.trim().is_empty() {
        "Pictures\\NanoShot".to_owned()
    } else {
        text
    }
}

fn display_record_save_directory(
    record_dir: &str,
    shot_dir: &str,
    is_headless: bool,
) -> String {
    let trimmed = record_dir.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    display_save_directory(shot_dir, is_headless)
}

fn build_shot_annotation_page(
    shot: &shell_win32::NanoShotPreferences,
    locale: UiLocale,
    is_headless: bool,
) -> Vec<(Label, Control)> {
    let ocr_langs = shot_ocr_languages(is_headless);
    let mut ocr_labels = Vec::with_capacity(ocr_langs.len() + 1);
    ocr_labels.push(ocr_follow_system_label(locale).to_owned());
    for lang in &ocr_langs {
        let label = if lang.display_name.trim().is_empty() {
            lang.tag.clone()
        } else {
            lang.display_name.clone()
        };
        ocr_labels.push(label);
    }
    let selected_ocr_idx = if shot.ocr_language_tag.trim().is_empty() {
        0
    } else {
        ocr_langs
            .iter()
            .position(|lang| lang.tag.eq_ignore_ascii_case(shot.ocr_language_tag.trim()))
            .map_or(0, |idx| idx + 1)
    };

    vec![
        (ShotStyleSection, Section),
        (
            ShotDefaultStrokeWidth,
            Stops(shot.default_stroke_width, vec![2, 4, 6]),
        ),
        (
            ShotDefaultAccentColor,
            Choice(
                (shot.default_accent_color as usize).min(7),
                accent_color_labels(locale).to_vec(),
            ),
        ),
        (
            ShotDefaultCornerRadius,
            Step(shot.default_corner_radius.min(48), 0, 48, 4),
        ),
        (
            ShotDefaultArrowStyle,
            Choice(
                (shot.default_arrow_style as usize).min(6),
                arrow_style_labels(locale),
            ),
        ),
        (
            ShotDefaultLineStyle,
            Choice(
                (shot.default_line_style as usize).min(4),
                line_style_labels(locale),
            ),
        ),
        (
            ShotDefaultMarkerStyle,
            Choice(
                (shot.default_marker_style as usize).min(4),
                marker_style_labels(),
            ),
        ),
        (
            ShotMosaicBlockSize,
            Step(shot.mosaic_block_size.clamp(6, 24), 6, 24, 2),
        ),
        (ShotOcrSection, Section),
        (
            ShotOcrProvider,
            Choice(
                (shot.ocr_provider as usize).min(3),
                ocr_provider_labels(locale),
            ),
        ),
        (
            ShotOcrFallbackWindows,
            Switch(shot.ocr_fallback_to_windows),
        ),
        (ShotOcrLanguage, ChoiceOwned(selected_ocr_idx, ocr_labels)),
        (
            ShotTranslatorKind,
            Choice(
                (shot.translator_kind as usize).min(1),
                translator_labels(locale),
            ),
        ),
        (
            ShotAiProtocol,
            Choice(
                (shot.ai_protocol as usize).min(2),
                vec!["OpenAI", "Ollama", "Anthropic"],
            ),
        ),
        (ShotHistoryPinSection, Section),
        (ShotHistoryLimit, Step(shot.history_limit.min(20), 0, 20, 1)),
        (
            ShotHistoryShowAnnotatedDirectly,
            Switch(shot.history_show_annotated_directly),
        ),
        (
            ShotPinGlowStyle,
            Choice(
                (shot.pin_glow_style as usize).min(1),
                pin_glow_labels(locale),
            ),
        ),
        (
            ShotPinDoubleClickAction,
            Choice(
                (shot.pin_double_click_action as usize).min(2),
                pin_dblclick_labels(locale),
            ),
        ),
        (
            ShotPinDefaultOpacity,
            Step(shot.pin_default_opacity.clamp(50, 100), 50, 100, 5),
        ),
        (ShotPinKeepShadow, Switch(shot.pin_keep_shadow)),
        (ShotClearHistory, ConfirmAction),
    ]
}

impl ShellRuntime {
    pub(super) fn shot_settings_pages(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let locale = self.locale();
        let shot = &cfg.preferences.shot;
        let save_dir_text = display_save_directory(&shot.save_directory, self.is_headless);
        let record_save_dir_text = display_record_save_directory(
            &shot.record_save_directory,
            &shot.save_directory,
            self.is_headless,
        );

        pages[21] = vec![
            (ShotCaptureSection, Section),
            (ShotEnabled, Switch(shot.enabled)),
            (ShotShortcutEntry, Navigate(17)),
            (
                ShotHideShellDuringCapture,
                Switch(shot.hide_shell_during_capture),
            ),
            (ShotAutoSnapWindows, Switch(shot.auto_snap_windows)),
            (ShotSmartUiSnap, Switch(shot.smart_ui_element_snap)),
            (ShotShowMagnifierLoupe, Switch(shot.show_magnifier_loupe)),
            (ShotShowPixelRuler, Switch(shot.show_pixel_ruler)),
            (ShotShowShortcutHint, Switch(shot.show_shortcut_hint_card)),
            (ShotOutputSection, Section),
            (ShotCopyAlsoSaves, Switch(shot.copy_also_saves)),
            (ShotSaveDirectory, Detail(save_dir_text)),
            (ShotChooseSaveDirectory, Command),
            (
                ShotFileNameTemplate,
                Detail(shot.file_name_template.clone()),
            ),
            (
                ShotImageFormat,
                Choice(
                    (shot.image_format as usize).min(2),
                    vec!["PNG", "JPEG", "WebP"],
                ),
            ),
            (
                ShotJpegQuality,
                Step(shot.jpeg_quality.clamp(60, 100), 60, 100, 2),
            ),
            (ShotRecordSection, Section),
            (ShotRecordSaveDirectory, Detail(record_save_dir_text)),
            (ShotChooseRecordSaveDirectory, Command),
            (
                ShotRecordFormat,
                Choice((shot.record_format as usize).min(1), vec!["MP4 (H.264)", "GIF"]),
            ),
            (
                ShotRecordFps,
                Stops(shot.record_fps, vec![15, 24, 30, 60]),
            ),
            (
                ShotRecordDelay,
                Stops(shot.record_delay_secs, vec![0, 3, 5, 10]),
            ),
            (
                ShotRecordAudio,
                Choice(
                    (shot.record_audio_source as usize).min(3),
                    record_audio_labels(locale),
                ),
            ),
            (ShotRecordShowCursor, Switch(shot.record_show_cursor)),
            (ShotRecordShowHud, Switch(shot.record_show_input_hud)),
            (
                ShotRecordShowSelectionBorder,
                Switch(shot.record_show_selection_border),
            ),
            (ShotIntegrationSection, Section),
            (ShotShowCompletionToast, Switch(shot.show_completion_toast)),
            (
                ShotControlCenterUsesNanoShot,
                Switch(shot.control_center_uses_nanoshot),
            ),
        ];

        pages[22] = build_shot_annotation_page(shot, locale, self.is_headless);
    }
    /// Opens a native Win32 `IFileSaveDialog` on a dedicated STA thread for Save-As exports
    /// (PNG / JPEG / WebP). Returns `None` in headless mode or when cancelled.
    pub(crate) fn pick_shot_save_file(
        &self,
        initial_dir: Option<PathBuf>,
        default_name: &str,
        default_format_idx: u32,
    ) -> Option<PathBuf> {
        if self.is_headless {
            return None;
        }
        pick_shot_save_file_sta(initial_dir, default_name.to_owned(), default_format_idx)
    }

    /// Opens a native Win32 folder picker on a dedicated STA thread for choosing the recording
    /// save directory. Returns `None` in headless mode or when cancelled.
    pub(crate) fn pick_shot_record_directory(&self, initial_dir: Option<PathBuf>) -> Option<PathBuf> {
        if self.is_headless {
            return None;
        }
        pick_shot_save_directory_sta(initial_dir)
    }

    /// Persists a newly chosen recording save directory into `settings.json` and refreshes open
    /// Settings windows.
    pub(crate) fn update_shot_record_save_directory(&self, dir: PathBuf) {
        let dir_str = dir.to_string_lossy().trim().to_owned();
        let mut store = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut cfg = store.settings().clone();
        if cfg.preferences.shot.record_save_directory == dir_str {
            return;
        }
        cfg.preferences.shot.record_save_directory = dir_str;
        if store.update(cfg).is_ok() {
            drop(store);
            self.record_self_settings_write();
            self.refresh_settings_window();
        }
    }
}

/// Applies a `Change::Set(label, v)` mutation for NanoShot labels. Returns `true` if handled.
pub(super) fn apply_shot_set_value(
    is_headless: bool,
    cfg: &mut ShellSettings,
    label: Label,
    v: u32,
) -> bool {
    let on = v != 0;
    let shot = &mut cfg.preferences.shot;
    match label {
        ShotEnabled => shot.enabled = on,
        ShotFinishOnRelease => shot.finish_on_release = on,
        ShotHideShellDuringCapture => shot.hide_shell_during_capture = on,
        ShotAutoSnapWindows => shot.auto_snap_windows = on,
        ShotSmartUiSnap => shot.smart_ui_element_snap = on,
        ShotShowMagnifierLoupe => shot.show_magnifier_loupe = on,
        ShotShowPixelRuler => shot.show_pixel_ruler = on,
        ShotShowShortcutHint => shot.show_shortcut_hint_card = on,
        ShotCopyAlsoSaves => shot.copy_also_saves = on,
        ShotImageFormat => shot.image_format = v.min(2),
        ShotJpegQuality => shot.jpeg_quality = v.clamp(60, 100),
        ShotRecordFormat => shot.record_format = v.min(1),
        ShotRecordFps => shot.record_fps = v,
        ShotRecordDelay => shot.record_delay_secs = v.min(10),
        ShotRecordAudio => shot.record_audio_source = v.min(3),
        ShotRecordShowCursor => shot.record_show_cursor = on,
        ShotRecordShowHud => shot.record_show_input_hud = on,
        ShotRecordShowSelectionBorder => shot.record_show_selection_border = on,
        ShotShowCompletionToast => shot.show_completion_toast = on,
        ShotControlCenterUsesNanoShot => shot.control_center_uses_nanoshot = on,
        ShotDefaultStrokeWidth => {
            shot.default_stroke_width = match v {
                ..=2 => 2,
                3..=4 => 4,
                _ => 6,
            };
        }
        ShotDefaultAccentColor => shot.default_accent_color = v.min(7),
        ShotDefaultCornerRadius => shot.default_corner_radius = v.min(48),
        ShotDefaultArrowStyle => shot.default_arrow_style = v.min(6),
        ShotDefaultLineStyle => shot.default_line_style = v.min(4),
        ShotDefaultMarkerStyle => shot.default_marker_style = v.min(4),
        ShotMosaicBlockSize => shot.mosaic_block_size = v.clamp(6, 24),
        ShotOcrProvider => shot.ocr_provider = v.min(3),
        ShotOcrFallbackWindows => shot.ocr_fallback_to_windows = on,
        ShotTranslatorKind => shot.translator_kind = v.min(1),
        ShotAiProtocol => shot.ai_protocol = v.min(2),
        ShotOcrLanguage => {
            if v == 0 {
                shot.ocr_language_tag.clear();
            } else {
                let langs = shot_ocr_languages(is_headless);
                if let Some(lang) = langs.get((v - 1) as usize) {
                    shot.ocr_language_tag = lang.tag.clone();
                } else {
                    shot.ocr_language_tag.clear();
                }
            }
        }
        ShotHistoryLimit => shot.history_limit = v.min(20),
        ShotHistoryShowAnnotatedDirectly => shot.history_show_annotated_directly = on,
        ShotPinGlowStyle => shot.pin_glow_style = v.min(1),
        ShotPinDoubleClickAction => shot.pin_double_click_action = v.min(2),
        ShotPinDefaultOpacity => shot.pin_default_opacity = v.clamp(50, 100),
        ShotPinKeepShadow => shot.pin_keep_shadow = on,
        _ => return false,
    }
    true
}

/// Opens a native Win32 `IFileSaveDialog` on a dedicated STA worker thread supporting PNG, JPEG,
/// and WebP formats.
fn pick_shot_save_file_sta(
    initial_dir: Option<PathBuf>,
    default_name: String,
    default_format_idx: u32,
) -> Option<PathBuf> {
    let (tx, rx) = mpsc::channel();
    let spawn_res = std::thread::Builder::new()
        .name("nanoshot-save-as".into())
        .spawn(move || {
            let picked = run_save_file_dialog_sta(
                initial_dir.as_deref(),
                &default_name,
                default_format_idx,
            );
            let _ = tx.send(picked);
        });
    if spawn_res.is_err() {
        return None;
    }
    rx.recv().ok().flatten()
}

fn run_save_file_dialog_sta(
    initial_dir: Option<&std::path::Path>,
    default_name: &str,
    default_format_idx: u32,
) -> Option<PathBuf> {
    let _com = ComGuard::init_sta();
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let existing_opts = unsafe { dialog.GetOptions() }.ok()?;
    let opts = existing_opts
        | FOS_FORCEFILESYSTEM
        | FOS_OVERWRITEPROMPT
        | FOS_PATHMUSTEXIST
        | FOS_NOCHANGEDIR;
    unsafe { dialog.SetOptions(opts) }.ok()?;

    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("PNG Image (*.png)"),
            pszSpec: w!("*.png"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("JPEG Image (*.jpg;*.jpeg)"),
            pszSpec: w!("*.jpg;*.jpeg"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("WebP Image (*.webp)"),
            pszSpec: w!("*.webp"),
        },
    ];
    let _ = unsafe { dialog.SetFileTypes(&filters) };
    let type_idx = match default_format_idx {
        1 => 2u32,
        2 => 3u32,
        _ => 1u32,
    };
    let _ = unsafe { dialog.SetFileTypeIndex(type_idx) };
    let default_ext = match type_idx {
        2 => w!("jpg"),
        3 => w!("webp"),
        _ => w!("png"),
    };
    let _ = unsafe { dialog.SetDefaultExtension(default_ext) };
    if !default_name.trim().is_empty() {
        let name_wide = HSTRING::from(default_name);
        let _ = unsafe { dialog.SetFileName(&name_wide) };
    }
    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        let wide = HSTRING::from(dir.as_os_str());
        if let Ok(folder_item) =
            unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&wide, None) }
        {
            let _ = unsafe { dialog.SetFolder(&folder_item) };
        }
    }

    unsafe { dialog.Show(None) }.ok()?;
    let item = unsafe { dialog.GetResult() }.ok()?;
    let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let pwstr_guard = OwnedCoTaskMemPwstr::from_raw(pwstr)?;
    let text = pwstr_guard.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// Opens a native Win32 `IFileOpenDialog` folder picker (`FOS_PICKFOLDERS`) on a dedicated STA
/// worker thread so MTA pools and Rune UI threads are never polluted with STA COM.
pub(super) fn pick_shot_save_directory_sta(initial_dir: Option<PathBuf>) -> Option<PathBuf> {
    let (tx, rx) = mpsc::channel();
    let spawn_res = std::thread::Builder::new()
        .name("nanoshot-pick-folder".into())
        .spawn(move || {
            let picked = run_folder_dialog_sta(initial_dir.as_deref());
            let _ = tx.send(picked);
        });
    if spawn_res.is_err() {
        return None;
    }
    rx.recv().ok().flatten()
}

fn run_folder_dialog_sta(initial_dir: Option<&std::path::Path>) -> Option<PathBuf> {
    let _com = ComGuard::init_sta();
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let existing_opts = unsafe { dialog.GetOptions() }.ok()?;
    let opts =
        existing_opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
    unsafe { dialog.SetOptions(opts) }.ok()?;

    if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
        let wide = HSTRING::from(dir.as_os_str());
        if let Ok(folder_item) =
            unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&wide, None) }
        {
            let _ = unsafe { dialog.SetFolder(&folder_item) };
        }
    }

    unsafe { dialog.Show(None) }.ok()?;
    let item = unsafe { dialog.GetResult() }.ok()?;
    let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let pwstr_guard = OwnedCoTaskMemPwstr::from_raw(pwstr)?;
    let text = pwstr_guard.to_string_lossy();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

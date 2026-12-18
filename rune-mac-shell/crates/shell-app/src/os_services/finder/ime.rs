//! Live Windows Text Services Framework (TSF) & IMM32 input method inspection and switching.
//!
//! Runs TSF COM queries and `ActivateProfile` calls on a dedicated STA thread (`ime-service`)
//! so `CLSID_TF_InputProcessorProfiles` never runs on the UI thread or inside the MTA pool.

use std::sync::{OnceLock, mpsc};
use std::thread;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoW, LOCALE_SISO639LANGNAME, LOCALE_SLANGUAGE, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Input::Ime::{
    IME_CMODE_FULLSHAPE, IME_CMODE_NATIVE, IME_CMODE_SYMBOL, ImmGetDefaultIMEWnd,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
    ITfInputProcessorProfiles, TF_INPUTPROCESSORPROFILE, TF_IPP_FLAG_ACTIVE, TF_IPP_FLAG_ENABLED,
    TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR,
    TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, PostMessageW, SMTO_ABORTIFHUNG,
    SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_IME_CONTROL, WM_INPUTLANGCHANGEREQUEST,
};
use windows_core::{GUID, Interface};

const IMC_GETCONVERSIONMODE: usize = 0x0001;
const IMC_SETCONVERSIONMODE: usize = 0x0002;
const IMC_GETOPENSTATUS: usize = 0x0005;
const IMC_SETOPENSTATUS: usize = 0x0006;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImeProfileSnapshot {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) language_label: String,
    pub(crate) short_code: String,
    pub(crate) is_active: bool,
    pub(crate) is_ime: bool,
    pub(crate) langid: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImeLiveSnapshot {
    pub(crate) capsule_label: Option<String>,
    pub(crate) active_profile_name: String,
    pub(crate) active_language_label: String,
    pub(crate) is_cjk_ime: bool,
    pub(crate) native_mode: bool,
    pub(crate) full_shape: bool,
    pub(crate) native_punctuation: bool,
    pub(crate) profiles: Vec<ImeProfileSnapshot>,
}

impl ImeLiveSnapshot {
    pub(crate) fn to_popover_state(
        &self,
        locale: shell_ui::UiLocale,
        glass_tinted: bool,
    ) -> shell_ui::ImePopoverState {
        let capsule_label = self
            .capsule_label
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "EN".to_string());
        let active_profile_name = if !self.active_profile_name.trim().is_empty() {
            self.active_profile_name.clone()
        } else if self.is_cjk_ime {
            match locale {
                shell_ui::UiLocale::ZhCn => "中文输入法".to_string(),
                shell_ui::UiLocale::ZhTw | shell_ui::UiLocale::ZhHk => "中文輸入法".to_string(),
                shell_ui::UiLocale::EnUs => "Chinese IME".to_string(),
            }
        } else {
            capsule_label.clone()
        };
        let profiles = self
            .profiles
            .iter()
            .map(|p| shell_ui::ImeProfileViewItem {
                id: p.id.clone(),
                name: p.name.clone(),
                language_label: p.language_label.clone(),
                short_code: p.short_code.clone(),
                is_active: p.is_active,
                is_ime: p.is_ime,
            })
            .collect();
        shell_ui::ImePopoverState {
            locale,
            glass_tinted,
            capsule_label,
            active_profile_name,
            active_language_label: self.active_language_label.clone(),
            is_cjk_ime: self.is_cjk_ime,
            native_mode: self.native_mode,
            full_shape: self.full_shape,
            native_punctuation: self.native_punctuation,
            profiles,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ImeAction {
    SelectProfile(String),
    CycleNext,
    ToggleNativeMode,
    ToggleFullShape,
    TogglePunctuation,
}

enum WorkerRequest {
    Query {
        fallback_hwnd: isize,
        own_pid: u32,
        reply: mpsc::Sender<ImeLiveSnapshot>,
    },
    Perform {
        action: ImeAction,
        fallback_hwnd: isize,
        own_pid: u32,
        reply: mpsc::Sender<ImeLiveSnapshot>,
    },
}

struct StaComGuard(bool);

impl StaComGuard {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for StaComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn worker_tx() -> Option<&'static mpsc::Sender<WorkerRequest>> {
    static TX: OnceLock<Option<mpsc::Sender<WorkerRequest>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<WorkerRequest>();
        thread::Builder::new()
            .name("ime-service".into())
            .spawn(move || {
                let _com = StaComGuard::enter();
                let tsf = create_tsf_handles();
                while let Ok(req) = rx.recv() {
                    match req {
                        WorkerRequest::Query {
                            fallback_hwnd,
                            own_pid,
                            reply,
                        } => {
                            let snap = query_snapshot_sta(tsf.as_ref(), fallback_hwnd, own_pid);
                            let _ = reply.send(snap);
                        }
                        WorkerRequest::Perform {
                            action,
                            fallback_hwnd,
                            own_pid,
                            reply,
                        } => {
                            perform_action_sta(tsf.as_ref(), &action, fallback_hwnd, own_pid);
                            let snap = query_snapshot_sta(tsf.as_ref(), fallback_hwnd, own_pid);
                            let _ = reply.send(snap);
                        }
                    }
                }
            })
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

pub(crate) fn query_live_ime_snapshot(fallback_hwnd: isize) -> ImeLiveSnapshot {
    let Some(tx) = worker_tx() else {
        return ImeLiveSnapshot::default();
    };
    let (reply, rx) = mpsc::channel();
    if tx
        .send(WorkerRequest::Query {
            fallback_hwnd,
            own_pid: std::process::id(),
            reply,
        })
        .is_err()
    {
        return ImeLiveSnapshot::default();
    }
    rx.recv_timeout(std::time::Duration::from_millis(250))
        .unwrap_or_default()
}

pub(crate) fn execute_ime_action(action: ImeAction, fallback_hwnd: isize) -> ImeLiveSnapshot {
    let Some(tx) = worker_tx() else {
        return ImeLiveSnapshot::default();
    };
    let (reply, rx) = mpsc::channel();
    if tx
        .send(WorkerRequest::Perform {
            action,
            fallback_hwnd,
            own_pid: std::process::id(),
            reply,
        })
        .is_err()
    {
        return ImeLiveSnapshot::default();
    }
    rx.recv_timeout(std::time::Duration::from_millis(400))
        .unwrap_or_default()
}

struct TsfHandles {
    mgr: ITfInputProcessorProfileMgr,
    profiles: ITfInputProcessorProfiles,
}

fn create_tsf_handles() -> Option<TsfHandles> {
    unsafe {
        let mgr: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).ok()?;
        let profiles: ITfInputProcessorProfiles = mgr.cast().ok()?;
        Some(TsfHandles { mgr, profiles })
    }
}

fn resolve_target_hwnd(fallback_hwnd: isize, own_pid: u32) -> HWND {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() && IsWindow(Some(fg)).as_bool() {
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid != 0 && pid != own_pid {
                return fg;
            }
        }
        if fallback_hwnd != 0 {
            let fb = HWND(fallback_hwnd as *mut _);
            if IsWindow(Some(fb)).as_bool() {
                return fb;
            }
        }
        fg
    }
}

fn format_guid(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn profile_id(p: &TF_INPUTPROCESSORPROFILE) -> String {
    if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
        format!(
            "tip:{:04x}:{}:{}",
            p.langid,
            format_guid(&p.clsid),
            format_guid(&p.guidProfile)
        )
    } else {
        format!("kl:{:04x}:{:x}", p.langid, p.hkl.0 as usize)
    }
}

fn is_cjk_primary_lang(primary: u16) -> bool {
    matches!(primary, 0x04 | 0x11 | 0x12)
}

pub(crate) fn short_code_for_lang(langid: u16) -> String {
    let primary = langid & 0x03ff;
    match primary {
        0x04 => "中".into(),
        0x11 => "あ".into(),
        0x12 => "한".into(),
        0x09 => "EN".into(),
        _ => locale_info(u32::from(langid), LOCALE_SISO639LANGNAME)
            .map(|s| s.to_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "EN".into()),
    }
}

fn locale_info(lcid: u32, lctype: u32) -> Option<String> {
    let mut buf = [0u16; 96];
    let len = unsafe { GetLocaleInfoW(lcid, lctype, Some(&mut buf)) };
    if len <= 1 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..(len as usize - 1)])
        .trim()
        .to_string();
    (!s.is_empty()).then_some(s)
}

fn language_display_name(langid: u16) -> String {
    locale_info(u32::from(langid), LOCALE_SLOCALIZEDDISPLAYNAME)
        .or_else(|| locale_info(u32::from(langid), LOCALE_SLANGUAGE))
        .unwrap_or_else(|| short_code_for_lang(langid))
}

fn enumerate_tsf_profiles(tsf: &TsfHandles) -> Vec<TF_INPUTPROCESSORPROFILE> {
    let mut out = Vec::new();
    let Ok(enumerator) = (unsafe { tsf.mgr.EnumProfiles(0) }) else {
        return out;
    };
    let mut batch = [TF_INPUTPROCESSORPROFILE::default(); 16];
    loop {
        let mut fetched = 0u32;
        let hr = unsafe { enumerator.Next(&mut batch, &mut fetched) };
        if fetched == 0 {
            break;
        }
        for profile in &batch[..fetched as usize] {
            if (profile.dwFlags & TF_IPP_FLAG_ENABLED) == 0 {
                continue;
            }
            if profile.dwProfileType != TF_PROFILETYPE_INPUTPROCESSOR
                && profile.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT
            {
                continue;
            }
            // Only keep keyboard-category TIPs (ignore speech/handwriting/voice profiles).
            if profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR
                && profile.catid != GUID::zeroed()
                && profile.catid != GUID_TFCAT_TIP_KEYBOARD
            {
                continue;
            }
            out.push(*profile);
        }
        if hr.is_err() || (fetched as usize) < batch.len() {
            break;
        }
    }
    out
}

fn profile_display_name(tsf: &TsfHandles, p: &TF_INPUTPROCESSORPROFILE) -> String {
    if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR
        && let Ok(desc) = unsafe {
            tsf.profiles
                .GetLanguageProfileDescription(&p.clsid, p.langid, &p.guidProfile)
        }
    {
        let text = desc.to_string();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    language_display_name(p.langid)
}

fn send_ime_control(ime_hwnd: HWND, code: usize, value: isize) -> Option<usize> {
    if ime_hwnd.is_invalid() || ime_hwnd.0.is_null() {
        return None;
    }
    let mut result = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            ime_hwnd,
            WM_IME_CONTROL,
            WPARAM(code),
            LPARAM(value),
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            35,
            Some(&mut result),
        )
    };
    (ok.0 != 0).then_some(result)
}

fn query_fg_ime_modes(fg_hwnd: HWND) -> (Option<usize>, Option<usize>) {
    if fg_hwnd.0.is_null() {
        return (None, None);
    }
    let ime_hwnd = unsafe { ImmGetDefaultIMEWnd(fg_hwnd) };
    let open = send_ime_control(ime_hwnd, IMC_GETOPENSTATUS, 0);
    let mode = send_ime_control(ime_hwnd, IMC_GETCONVERSIONMODE, 0);
    (open, mode)
}

fn same_tsf_profile(a: &TF_INPUTPROCESSORPROFILE, b: &TF_INPUTPROCESSORPROFILE) -> bool {
    a.dwProfileType == b.dwProfileType
        && a.langid == b.langid
        && if a.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
            a.clsid == b.clsid && a.guidProfile == b.guidProfile
        } else {
            a.hkl == b.hkl
        }
}

fn fallback_hkl_profiles(fg_hkl: HKL) -> Vec<ImeProfileSnapshot> {
    let count = unsafe { GetKeyboardLayoutList(None) };
    if count <= 0 {
        return Vec::new();
    }
    let mut hkls = vec![HKL::default(); count as usize];
    let got = unsafe { GetKeyboardLayoutList(Some(&mut hkls)) }.max(0) as usize;
    hkls.truncate(got);
    hkls.into_iter()
        .map(|hkl| {
            let langid = (hkl.0 as usize & 0xffff) as u16;
            let primary = langid & 0x03ff;
            let lang_label = language_display_name(langid);
            ImeProfileSnapshot {
                id: format!("kl:{:04x}:{:x}", langid, hkl.0 as usize),
                name: lang_label.clone(),
                language_label: lang_label,
                short_code: short_code_for_lang(langid),
                is_active: hkl == fg_hkl,
                is_ime: is_cjk_primary_lang(primary),
                langid,
            }
        })
        .collect()
}

fn query_snapshot_sta(
    tsf: Option<&TsfHandles>,
    fallback_hwnd: isize,
    own_pid: u32,
) -> ImeLiveSnapshot {
    let fg_hwnd = resolve_target_hwnd(fallback_hwnd, own_pid);
    let fg_tid = if !fg_hwnd.0.is_null() {
        unsafe { GetWindowThreadProcessId(fg_hwnd, None) }
    } else {
        0
    };
    let fg_hkl = if fg_tid != 0 {
        unsafe { GetKeyboardLayout(fg_tid) }
    } else {
        HKL::default()
    };
    let fg_langid = (fg_hkl.0 as usize & 0xffff) as u16;

    let mut profiles_out = Vec::new();
    if let Some(tsf) = tsf {
        let mut active_buf = TF_INPUTPROCESSORPROFILE::default();
        let session_active = unsafe {
            tsf.mgr
                .GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut active_buf)
        }
        .ok()
        .map(|()| active_buf);
        let raw = enumerate_tsf_profiles(tsf);
        let mut seen_ids = Vec::with_capacity(raw.len());
        for p in &raw {
            let id = profile_id(p);
            if seen_ids.contains(&id) {
                continue;
            }
            seen_ids.push(id.clone());
            let is_session_active = (p.dwFlags & TF_IPP_FLAG_ACTIVE) != 0
                || session_active
                    .as_ref()
                    .is_some_and(|act| same_tsf_profile(p, act));
            profiles_out.push(ImeProfileSnapshot {
                id,
                name: profile_display_name(tsf, p),
                language_label: language_display_name(p.langid),
                short_code: short_code_for_lang(p.langid),
                is_active: is_session_active,
                is_ime: p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR
                    || is_cjk_primary_lang(p.langid & 0x03ff),
                langid: p.langid,
            });
        }
    }
    if profiles_out.is_empty() {
        profiles_out = fallback_hkl_profiles(fg_hkl);
    }

    // Reconcile per-window foreground layout when the foreground app uses a different language
    // than the session-active TSF profile.
    if fg_langid != 0 {
        let active_matches_fg = profiles_out
            .iter()
            .any(|p| p.is_active && p.langid == fg_langid);
        if !active_matches_fg
            && let Some(idx) = profiles_out.iter().position(|p| p.langid == fg_langid)
        {
            for p in &mut profiles_out {
                p.is_active = false;
            }
            profiles_out[idx].is_active = true;
        }
    }

    let active_profile = profiles_out.iter().find(|p| p.is_active);
    let effective_langid = if fg_langid != 0 {
        fg_langid
    } else {
        active_profile.map_or(0x0409, |p| p.langid)
    };
    let primary = effective_langid & 0x03ff;
    let is_cjk_ime = is_cjk_primary_lang(primary)
        || active_profile.is_some_and(|p| p.is_ime && is_cjk_primary_lang(p.langid & 0x03ff));

    let (open, mode) = if is_cjk_ime {
        query_fg_ime_modes(fg_hwnd)
    } else {
        (None, None)
    };
    let latin = !is_cjk_ime
        || open == Some(0)
        || mode.is_some_and(|m| (m & IME_CMODE_NATIVE.0 as usize) == 0);
    let native_mode = is_cjk_ime && !latin;
    let full_shape =
        is_cjk_ime && mode.is_some_and(|m| (m & IME_CMODE_FULLSHAPE.0 as usize) != 0);
    let native_punctuation =
        is_cjk_ime && mode.is_some_and(|m| (m & IME_CMODE_SYMBOL.0 as usize) != 0);

    let capsule_label = if fg_tid == 0 && active_profile.is_none() {
        None
    } else if is_cjk_ime {
        Some(if native_mode {
            short_code_for_lang(effective_langid)
        } else {
            "EN".into()
        })
    } else {
        Some(short_code_for_lang(effective_langid))
    };

    let active_profile_name = active_profile
        .map(|p| p.name.clone())
        .unwrap_or_else(|| language_display_name(effective_langid));
    let active_language_label = active_profile
        .map(|p| p.language_label.clone())
        .unwrap_or_else(|| language_display_name(effective_langid));

    ImeLiveSnapshot {
        capsule_label,
        active_profile_name,
        active_language_label,
        is_cjk_ime,
        native_mode,
        full_shape,
        native_punctuation,
        profiles: profiles_out,
    }
}

fn find_loaded_hkl_for_lang(langid: u16) -> Option<HKL> {
    let count = unsafe { GetKeyboardLayoutList(None) };
    if count <= 0 {
        return None;
    }
    let mut hkls = vec![HKL::default(); count as usize];
    let got = unsafe { GetKeyboardLayoutList(Some(&mut hkls)) }.max(0) as usize;
    hkls.truncate(got);
    hkls.into_iter()
        .find(|hkl| (hkl.0 as usize & 0xffff) as u16 == langid)
}

fn activate_tsf_profile(tsf: &TsfHandles, p: &TF_INPUTPROCESSORPROFILE, fg_hwnd: HWND) {
    let flags = TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE;
    unsafe {
        let _ = tsf.mgr.ActivateProfile(
            p.dwProfileType,
            p.langid,
            &p.clsid,
            &p.guidProfile,
            p.hkl,
            flags,
        );
    }
    if !fg_hwnd.0.is_null() && unsafe { IsWindow(Some(fg_hwnd)).as_bool() } {
        let target_hkl = if p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT && !p.hkl.0.is_null() {
            Some(p.hkl)
        } else {
            find_loaded_hkl_for_lang(p.langid)
        };
        if let Some(hkl) = target_hkl {
            let fg_tid = unsafe { GetWindowThreadProcessId(fg_hwnd, None) };
            let cur_hkl = if fg_tid != 0 {
                unsafe { GetKeyboardLayout(fg_tid) }
            } else {
                HKL::default()
            };
            if (cur_hkl.0 as usize & 0xffff) as u16 != p.langid
                || (p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT && cur_hkl != hkl)
            {
                unsafe {
                    let _ = PostMessageW(
                        Some(fg_hwnd),
                        WM_INPUTLANGCHANGEREQUEST,
                        WPARAM(0),
                        LPARAM(hkl.0 as isize),
                    );
                }
            }
        }
    }
}

fn activate_profile_by_id(tsf: Option<&TsfHandles>, target_id: &str, fg_hwnd: HWND) {
    if let Some(tsf) = tsf {
        let raw = enumerate_tsf_profiles(tsf);
        if let Some(profile) = raw.iter().find(|p| profile_id(p) == target_id) {
            activate_tsf_profile(tsf, profile, fg_hwnd);
            return;
        }
    }
    if let Some(rest) = target_id.strip_prefix("kl:")
        && let Some((_, hkl_hex)) = rest.split_once(':')
        && let Ok(raw_hkl) = usize::from_str_radix(hkl_hex, 16)
        && !fg_hwnd.0.is_null()
    {
        unsafe {
            let _ = PostMessageW(
                Some(fg_hwnd),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(raw_hkl as isize),
            );
        }
    }
}

fn perform_action_sta(
    tsf: Option<&TsfHandles>,
    action: &ImeAction,
    fallback_hwnd: isize,
    own_pid: u32,
) {
    let fg_hwnd = resolve_target_hwnd(fallback_hwnd, own_pid);
    match action {
        ImeAction::SelectProfile(id) => {
            activate_profile_by_id(tsf, id, fg_hwnd);
        }
        ImeAction::CycleNext => {
            let snap = query_snapshot_sta(tsf, fallback_hwnd, own_pid);
            if snap.profiles.len() > 1 {
                let cur_idx = snap
                    .profiles
                    .iter()
                    .position(|p| p.is_active)
                    .unwrap_or(0);
                let next = &snap.profiles[(cur_idx + 1) % snap.profiles.len()];
                activate_profile_by_id(tsf, &next.id, fg_hwnd);
            }
        }
        ImeAction::ToggleNativeMode => {
            let snap = query_snapshot_sta(tsf, fallback_hwnd, own_pid);
            if !snap.is_cjk_ime {
                // On a pure English/Latin layout, switch directly to the first CJK IME (or next).
                if let Some(cjk) = snap
                    .profiles
                    .iter()
                    .find(|p| !p.is_active && is_cjk_primary_lang(p.langid & 0x03ff))
                    .or_else(|| snap.profiles.iter().find(|p| !p.is_active))
                {
                    activate_profile_by_id(tsf, &cjk.id, fg_hwnd);
                }
                return;
            }
            let ime_hwnd = unsafe { ImmGetDefaultIMEWnd(fg_hwnd) };
            let cur_mode = send_ime_control(ime_hwnd, IMC_GETCONVERSIONMODE, 0).unwrap_or(0);
            let native_bit = IME_CMODE_NATIVE.0 as usize;
            if snap.native_mode {
                let next_mode = cur_mode & !native_bit;
                let _ = send_ime_control(ime_hwnd, IMC_SETCONVERSIONMODE, next_mode as isize);
                let after = send_ime_control(ime_hwnd, IMC_GETCONVERSIONMODE, 0);
                if after.is_some_and(|m| (m & native_bit) != 0) {
                    let _ = send_ime_control(ime_hwnd, IMC_SETOPENSTATUS, 0);
                }
            } else {
                let _ = send_ime_control(ime_hwnd, IMC_SETOPENSTATUS, 1);
                let next_mode = cur_mode | native_bit;
                let _ = send_ime_control(ime_hwnd, IMC_SETCONVERSIONMODE, next_mode as isize);
            }
        }
        ImeAction::ToggleFullShape => {
            let ime_hwnd = unsafe { ImmGetDefaultIMEWnd(fg_hwnd) };
            if let Some(cur_mode) = send_ime_control(ime_hwnd, IMC_GETCONVERSIONMODE, 0) {
                let next_mode = cur_mode ^ (IME_CMODE_FULLSHAPE.0 as usize);
                let _ = send_ime_control(ime_hwnd, IMC_SETCONVERSIONMODE, next_mode as isize);
            }
        }
        ImeAction::TogglePunctuation => {
            let ime_hwnd = unsafe { ImmGetDefaultIMEWnd(fg_hwnd) };
            if let Some(cur_mode) = send_ime_control(ime_hwnd, IMC_GETCONVERSIONMODE, 0) {
                let next_mode = cur_mode ^ (IME_CMODE_SYMBOL.0 as usize);
                let _ = send_ime_control(ime_hwnd, IMC_SETCONVERSIONMODE, next_mode as isize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_code_maps_cjk_and_english_cleanly() {
        assert_eq!(short_code_for_lang(0x0804), "中");
        assert_eq!(short_code_for_lang(0x0404), "中");
        assert_eq!(short_code_for_lang(0x0409), "EN");
        assert_eq!(short_code_for_lang(0x0411), "あ");
        assert_eq!(short_code_for_lang(0x0412), "한");
    }

    #[test]
    fn tsf_snapshot_enumerates_profiles_without_panicking() {
        let snap = query_live_ime_snapshot(0);
        // Should never panic and on interactive Windows desktops lists installed layouts/IMEs.
        for p in &snap.profiles {
            assert!(!p.id.is_empty());
            assert!(!p.name.is_empty());
            assert!(!p.short_code.is_empty());
        }
    }
}

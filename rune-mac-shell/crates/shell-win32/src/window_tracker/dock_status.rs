use std::path::Path;

fn percent_from_range(value: f64, min: f64, max: f64) -> Option<u8> {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() || max <= min || !(min..=max).contains(&value) {
        return None;
    }
    Some(((value - min) / (max - min) * 100.0).round() as u8)
}

/// Called on an initialized MTA worker. Limit the search to this foreground
/// window and discard the COM objects on the calling thread.
pub fn foreground_progress(hwnd: isize) -> Option<u8> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation8, IUIAutomation2, IUIAutomationRangeValuePattern, TreeScope_Descendants,
        UIA_ControlTypePropertyId, UIA_ProgressBarControlTypeId, UIA_RangeValuePatternId,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let target = HWND(hwnd as _);
    // SAFETY: the HWND is used only for identity and UIA lookup. No raw pointers
    // are passed across processes, and no apartment-bound interface escapes.
    unsafe {
        if hwnd == 0 || GetForegroundWindow() != target { return None; }
        let client: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        client.SetConnectionTimeout(100).ok()?;
        client.SetTransactionTimeout(100).ok()?;
        let root = client.ElementFromHandle(target).ok()?;
        let filter = client.CreatePropertyCondition(
            UIA_ControlTypePropertyId, &VARIANT::from(UIA_ProgressBarControlTypeId.0),
        ).ok()?;
        let bar = root.FindFirst(TreeScope_Descendants, &filter).ok()?;
        if bar.CurrentIsOffscreen().ok()?.as_bool() || bar.CurrentProcessId().ok()? != root.CurrentProcessId().ok()? {
            return None;
        }
        let range = bar.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).ok()?;
        percent_from_range(range.CurrentValue().ok()?, range.CurrentMinimum().ok()?, range.CurrentMaximum().ok()?)
    }
}

/// Match executable basenames exactly. Directory components and casing do not
/// participate, so a rule for "app.exe" cannot hide "myapp.exe".
pub fn excluded_process(exe: &Path, rules: &[String]) -> bool {
    let Some(name) = exe.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    rules.iter().any(|rule| {
        Path::new(rule.trim()).file_name().and_then(|s| s.to_str())
            .is_some_and(|rule| name.eq_ignore_ascii_case(rule) || name.to_lowercase() == rule.to_lowercase())
    })
}

/// Use progress advertised by tracked window captions. Require a leading
/// percentage (optionally bracketed), avoiding document zoom and battery labels.
pub fn caption_progress(title: &str) -> Option<u8> {
    let title = title.trim_start().trim_start_matches(['[', '(', '【']).trim_start();
    let (number, _) = title.split_once(['%', '％'])?;
    let number = number.trim_end();
    if number.is_empty() || number.len() > 3 || !number.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    number.parse::<u8>().ok().filter(|&n| n <= 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_progress_are_bounded() {
        assert_eq!(percent_from_range(20.0, 10.0, 50.0), Some(25));
        assert_eq!(percent_from_range(20.0, 10.0, 10.0), None);
        assert_eq!(percent_from_range(f64::NAN, 0.0, 1.0), None);
        let rules = vec![" EDITOR.exe ".to_string()];
        assert!(excluded_process(Path::new(r"C:\Tools\Editor.EXE"), &rules));
        assert!(!excluded_process(Path::new("other-editor.exe"), &rules));
        assert_eq!(caption_progress(" [42%] Copying"), Some(42));
        assert_eq!(caption_progress("0 ％"), Some(0));
        assert_eq!(caption_progress("101%"), None);
        assert_eq!(caption_progress("Editor - 90%"), None);
    }
}

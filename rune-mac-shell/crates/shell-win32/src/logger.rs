//! Lightweight structured shell diagnostic logger writing to `%TEMP%\rune-mac-shell.log`.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::System::SystemInformation::GetLocalTime;

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();
static LOGGER_INITIALIZED: AtomicBool = AtomicBool::new(false);
static LOGGER_TRUNCATE: AtomicBool = AtomicBool::new(false);
static DEBUG_LOG_ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static LOG_LINE_BUF: RefCell<String> = RefCell::new(String::with_capacity(256));
}

/// Returns the canonical diagnostic log path (`%TEMP%\rune-mac-shell.log`).
pub fn log_file_path() -> PathBuf {
    std::env::temp_dir().join("rune-mac-shell.log")
}

/// Initializes `%TEMP%\rune-mac-shell.log` (`truncate = true` for live desktop startup).
///
/// In Debug builds, informational logs are enabled by default.
/// In Release builds, informational file logging is disabled by default so idle disk I/O stays
/// at `0 KB/s`; only `WARN` and `ERROR` lines lazily open and write to the log file unless
/// [`init_shell_logger_with_level`] is called with `debug_enabled = true` (`--debug-log`).
pub fn init_shell_logger(truncate: bool) {
    init_shell_logger_with_level(truncate, cfg!(debug_assertions));
}

/// Initializes the shell logger with explicit control over verbose `INFO` file logging.
pub fn init_shell_logger_with_level(truncate: bool, debug_enabled: bool) {
    LOGGER_TRUNCATE.store(truncate, Ordering::Release);
    DEBUG_LOG_ENABLED.store(debug_enabled, Ordering::Release);
    LOGGER_INITIALIZED.store(true, Ordering::Release);
    if debug_enabled {
        let _ = ensure_log_file();
    }
}

/// Returns `true` when verbose `INFO` diagnostic logging is active.
pub fn is_debug_log_enabled() -> bool {
    DEBUG_LOG_ENABLED.load(Ordering::Relaxed)
}

fn ensure_log_file() -> Option<&'static Mutex<File>> {
    if !LOGGER_INITIALIZED.load(Ordering::Acquire) {
        return None;
    }
    if let Some(lock) = LOG_FILE.get() {
        return Some(lock);
    }
    let path = log_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let truncate = LOGGER_TRUNCATE.load(Ordering::Acquire);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    let file = opts
        .open(&path)
        .or_else(|_| OpenOptions::new().create(true).append(true).open(&path))
        .ok()?;
    let _ = LOG_FILE.set(Mutex::new(file));
    LOG_FILE.get()
}

fn write_line(level: &str, message: &str) {
    let Some(lock) = ensure_log_file() else {
        return;
    };
    let st = unsafe { GetLocalTime() };
    let pid = std::process::id();
    let write_buf = |buf: &mut String| {
        buf.clear();
        let _ = writeln!(
            buf,
            "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}] [pid={}] [{}] {}",
            st.wYear,
            st.wMonth,
            st.wDay,
            st.wHour,
            st.wMinute,
            st.wSecond,
            st.wMilliseconds,
            pid,
            level,
            message
        );
        if let Ok(mut file) = lock.lock() {
            let _ = file.write_all(buf.as_bytes());
        }
        if buf.capacity() > 16 * 1024 {
            buf.clear();
            buf.shrink_to(256);
        }
    };
    if LOG_LINE_BUF
        .try_with(|cell| {
            if let Ok(mut buf) = cell.try_borrow_mut() {
                write_buf(&mut buf);
                true
            } else {
                false
            }
        })
        .unwrap_or(false)
    {
        return;
    }
    let mut fallback = String::with_capacity(message.len().saturating_add(64));
    write_buf(&mut fallback);
}

/// Logs an informational diagnostic line to `%TEMP%\rune-mac-shell.log` (no-op unless verbose
/// debug logging is enabled, preventing unnecessary disk writes while idle in Release builds).
pub fn log_info(message: impl AsRef<str>) {
    if !DEBUG_LOG_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    write_line("INFO", message.as_ref());
}

/// Lazily evaluates `make_message` and logs an `INFO` line strictly when verbose debug logging is
/// enabled, avoiding `format!` allocations in Release builds when `DEBUG_LOG_ENABLED == false`.
#[inline]
pub fn log_info_lazy<S: AsRef<str>>(make_message: impl FnOnce() -> S) {
    if !DEBUG_LOG_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let msg = make_message();
    write_line("INFO", msg.as_ref());
}

/// Lazy `INFO` logging macro that evaluates `format!(...)` strictly when verbose debug logging is
/// enabled (`0` allocations in Release builds).
#[macro_export]
macro_rules! log_info_fmt {
    ($($arg:tt)*) => {
        if $crate::logger::is_debug_log_enabled() {
            $crate::logger::log_info(format!($($arg)*));
        }
    };
}

/// Logs a warning line to `%TEMP%\rune-mac-shell.log` (no-op unless initialized).
pub fn log_warn(message: impl AsRef<str>) {
    write_line("WARN", message.as_ref());
}

/// Logs an error line to `%TEMP%\rune-mac-shell.log` (no-op unless initialized).
pub fn log_error(message: impl AsRef<str>) {
    write_line("ERROR", message.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_path_points_to_temp_file() {
        let p = log_file_path();
        assert_eq!(
            p.file_name().and_then(|s| s.to_str()),
            Some("rune-mac-shell.log")
        );
    }
}

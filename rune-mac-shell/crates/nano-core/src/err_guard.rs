//! Shared error-logging macros and poisoned-lock recovery helpers for NanoDock.

use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Evaluates a `Result<T, E>`, logs an error context to stderr on `Err`, and yields `Option<T>`.
///
/// Use this in place of silent `let _ = ...` on persistence, rollback, quarantine, or OS cleanup
/// paths where failures must stay observable without crashing the shell.
#[macro_export]
macro_rules! log_if_err {
    ($expr:expr, $scope:expr) => {{
        match $expr {
            Ok(val) => Some(val),
            Err(err) => {
                eprintln!("[{}] {}: {}", $scope, stringify!($expr), err);
                None
            }
        }
    }};
    ($expr:expr, $scope:expr, $($arg:tt)+) => {{
        match $expr {
            Ok(val) => Some(val),
            Err(err) => {
                eprintln!("[{}] {}: {}", $scope, format_args!($($arg)+), err);
                None
            }
        }
    }};
}

/// Acquires a [`Mutex`], recovering the inner guard on poison while emitting a diagnostic trace.
#[inline]
pub fn lock_or_recover<'a, T>(mutex: &'a Mutex<T>, label: &str) -> MutexGuard<'a, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            eprintln!("[nano-core] recovered poisoned Mutex `{label}`");
            poisoned.into_inner()
        }
    }
}

/// Acquires a shared [`RwLock`] read guard, recovering the inner guard on poison with a trace.
#[inline]
pub fn read_or_recover<'a, T>(lock: &'a RwLock<T>, label: &str) -> RwLockReadGuard<'a, T> {
    match lock.read() {
        Ok(guard) => guard,
        Err(poisoned) => {
            eprintln!("[nano-core] recovered poisoned RwLock(read) `{label}`");
            poisoned.into_inner()
        }
    }
}

/// Acquires an exclusive [`RwLock`] write guard, recovering the inner guard on poison with a trace.
#[inline]
pub fn write_or_recover<'a, T>(lock: &'a RwLock<T>, label: &str) -> RwLockWriteGuard<'a, T> {
    match lock.write() {
        Ok(guard) => guard,
        Err(poisoned) => {
            eprintln!("[nano-core] recovered poisoned RwLock(write) `{label}`");
            poisoned.into_inner()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn log_if_err_returns_some_on_ok_and_none_on_err() {
        let ok: Result<u32, &str> = Ok(42);
        let err: Result<u32, &str> = Err("disk full");
        assert_eq!(log_if_err!(ok, "test"), Some(42));
        assert_eq!(log_if_err!(err, "test", "writing {}", "state.json"), None);
    }

    #[test]
    fn lock_or_recover_recovers_after_panic_poison() {
        let m = Arc::new(Mutex::new(7u32));
        let m2 = Arc::clone(&m);
        let _ = std::thread::spawn(move || {
            let mut guard = m2.lock().unwrap();
            *guard = 99;
            panic!("intentional poison");
        })
        .join();
        let guard = lock_or_recover(&m, "unit-test-mutex");
        assert_eq!(*guard, 99);
    }

    #[test]
    fn rwlock_recover_helpers_work_after_poison() {
        let rw = Arc::new(RwLock::new(10u32));
        let rw2 = Arc::clone(&rw);
        let _ = std::thread::spawn(move || {
            let mut g = rw2.write().unwrap();
            *g = 21;
            panic!("intentional rwlock poison");
        })
        .join();
        assert_eq!(*read_or_recover(&rw, "unit-rw-r"), 21);
        *write_or_recover(&rw, "unit-rw-w") = 33;
        assert_eq!(*read_or_recover(&rw, "unit-rw-r2"), 33);
    }
}

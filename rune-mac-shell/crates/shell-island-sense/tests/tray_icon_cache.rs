//! Deterministic unit tests for `TrayIconIdCache`: hit, TTL expiration refresh,
//! concurrent in-flight deduplication, panic recovery, and invalidation.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use shell_island_sense::im_win32::TrayIconIdCache;

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        thread::yield_now();
    }
    pred()
}

#[test]
fn cold_miss_is_non_blocking_and_subsequent_hit_is_o1_without_reprobe() {
    let cache = TrayIconIdCache::new(Duration::from_secs(60));
    let calls = Arc::new(AtomicUsize::new(0));
    let (done_tx, done_rx) = mpsc::channel();

    // Cold miss returns None immediately and triggers a background probe.
    let calls_bg = Arc::clone(&calls);
    let first = cache.try_get_cached_or_trigger_async_probe(0x1001, move |hwnd| {
        assert_eq!(hwnd, 0x1001);
        calls_bg.fetch_add(1, Ordering::SeqCst);
        let _ = done_tx.send(());
        vec![7]
    });
    assert_eq!(first, None);
    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("background probe should run");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x1001)));

    // Subsequent lookup hits the fresh cache in O(1) and must not invoke probe_fn.
    let calls_hit = Arc::clone(&calls);
    let hit = cache.try_get_cached_or_trigger_async_probe(0x1001, move |_| {
        calls_hit.fetch_add(1, Ordering::SeqCst);
        vec![99]
    });
    assert_eq!(hit, Some(vec![7]));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(cache.len(), 1);
    assert!(!cache.is_empty());
}

#[test]
fn expired_entry_serves_stale_ids_while_refreshing_in_background() {
    // Zero TTL forces entries to expire immediately on next read.
    let cache = TrayIconIdCache::new(Duration::ZERO);
    let (tx1, rx1) = mpsc::channel();

    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0x2002, move |_| {
            let _ = tx1.send(());
            vec![1]
        }),
        None
    );
    rx1.recv_timeout(Duration::from_secs(2))
        .expect("initial probe");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x2002)));

    // Entry is expired: caller gets stale [1] non-blockingly while background refreshes to [2].
    let (tx2, rx2) = mpsc::channel();
    let stale = cache.try_get_cached_or_trigger_async_probe(0x2002, move |_| {
        let _ = tx2.send(());
        vec![2]
    });
    assert_eq!(stale, Some(vec![1]));
    rx2.recv_timeout(Duration::from_secs(2))
        .expect("refresh probe");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x2002)));

    // Next call sees the refreshed value [2] (still stale under zero TTL, so it serves [2]).
    let (tx3, rx3) = mpsc::channel();
    let refreshed = cache.try_get_cached_or_trigger_async_probe(0x2002, move |_| {
        let _ = tx3.send(());
        vec![3]
    });
    assert_eq!(refreshed, Some(vec![2]));
    rx3.recv_timeout(Duration::from_secs(2))
        .expect("third probe");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x2002)));
}

#[test]
fn concurrent_requests_for_same_hwnd_deduplicate_probe_execution() {
    let cache = TrayIconIdCache::new(Duration::from_secs(60));
    let probe_calls = Arc::new(AtomicUsize::new(0));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Arc::new(std::sync::Mutex::new(release_rx));

    // Launch first request whose background probe pauses until released.
    let calls_first = Arc::clone(&probe_calls);
    let rx_bg = Arc::clone(&release_rx);
    let first = cache.try_get_cached_or_trigger_async_probe(0x3003, move |_| {
        calls_first.fetch_add(1, Ordering::SeqCst);
        let _ = started_tx.send(());
        let _ = rx_bg
            .lock()
            .expect("lock rx")
            .recv_timeout(Duration::from_secs(2));
        vec![42]
    });
    assert_eq!(first, None);
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("probe started");
    assert!(cache.is_in_flight(0x3003));

    // Fire 8 concurrent threads targeting the same HWND while the probe is in flight.
    let barrier = Arc::new(Barrier::new(8));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let c = cache.clone();
        let b = Arc::clone(&barrier);
        let cnt = Arc::clone(&probe_calls);
        handles.push(thread::spawn(move || {
            b.wait();
            c.try_get_cached_or_trigger_async_probe(0x3003, move |_| {
                cnt.fetch_add(1, Ordering::SeqCst);
                vec![999]
            })
        }));
    }
    for h in handles {
        assert_eq!(h.join().expect("worker join"), None);
    }

    // Release the single in-flight probe and verify it ran strictly once.
    release_tx.send(()).expect("release probe");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x3003)));
    assert_eq!(probe_calls.load(Ordering::SeqCst), 1);

    let hit = cache.try_get_cached_or_trigger_async_probe(0x3003, |_| vec![0]);
    assert_eq!(hit, Some(vec![42]));
}

#[test]
fn zero_hwnd_ignored_invalidate_clears_entry_and_panic_clears_in_flight() {
    let cache = TrayIconIdCache::new(Duration::from_secs(60));
    let zero_calls = Arc::new(AtomicUsize::new(0));
    let zero_calls_bg = Arc::clone(&zero_calls);
    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0, move |_| {
            zero_calls_bg.fetch_add(1, Ordering::SeqCst);
            vec![1]
        }),
        None
    );
    assert_eq!(zero_calls.load(Ordering::SeqCst), 0);
    assert!(cache.is_empty());

    // A panicking background probe must release its in_flight guard so retries are not stuck.
    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0x4004, |_| {
            panic!("simulated probe failure");
        }),
        None
    );
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x4004)));

    // Subsequent probe succeeds after panic recovery.
    let (tx, rx) = mpsc::channel();
    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0x4004, move |_| {
            let _ = tx.send(());
            vec![5]
        }),
        None
    );
    rx.recv_timeout(Duration::from_secs(2))
        .expect("retry after panic");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x4004)));
    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0x4004, |_| vec![8]),
        Some(vec![5])
    );

    // Invalidation removes cached entry and triggers fresh probe on next lookup.
    cache.invalidate(0x4004);
    assert!(cache.is_empty());
    let (tx2, rx2) = mpsc::channel();
    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0x4004, move |_| {
            let _ = tx2.send(());
            vec![6]
        }),
        None
    );
    rx2.recv_timeout(Duration::from_secs(2))
        .expect("probe after invalidate");
    assert!(wait_until(Duration::from_secs(2), || !cache.is_in_flight(0x4004)));
    assert_eq!(
        cache.try_get_cached_or_trigger_async_probe(0x4004, |_| vec![9]),
        Some(vec![6])
    );
}

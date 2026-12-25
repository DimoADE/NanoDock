//! Overflow and malformed-timestamp safety tests for `online_lyrics::parse_lrc`.

use shell_island_sense::parse_lrc;

#[test]
fn parse_lrc_rejects_huge_minute_timestamps_without_panic_or_wraparound() {
    // u64::MAX / 60_000 == 307_445_734_561_825 (exact multiplication boundary).
    let max_safe_mins = u64::MAX / 60_000;
    let overflowing_mins = max_safe_mins + 1;
    let raw = format!(
        "\
[00:05.50]valid line one\n\
[{overflowing_mins}:00.00]overflow mul by 60_000\n\
[999999999999999999:12.34]huge u64 minutes\n\
[18446744073709551615:59.999]u64 max minutes\n\
[99999999999999999999999999:00.00]exceeds u64 parse\n\
[{max_safe_mins}:59.999]overflow add seconds and millis\n\
[00:10.000]valid line two\n"
    );

    let parsed = parse_lrc(&raw);
    assert_eq!(parsed.lines.len(), 2);
    assert_eq!(parsed.lines[0].timestamp_ms, 5_500);
    assert_eq!(parsed.lines[0].text, "valid line one");
    assert_eq!(parsed.lines[1].timestamp_ms, 10_000);
    assert_eq!(parsed.lines[1].text, "valid line two");
}

#[test]
fn parse_lrc_accepts_exact_u64_boundary_without_overflow() {
    // Construct the largest exact timestamp representable in u64 milliseconds.
    let max_mins = u64::MAX / 60_000;
    let rem_ms = u64::MAX % 60_000;
    let secs = rem_ms / 1_000;
    let millis = rem_ms % 1_000;
    let exact_max = format!("[{max_mins}:{secs:02}.{millis:03}]at u64 max\n");

    let parsed = parse_lrc(&exact_max);
    assert_eq!(parsed.lines.len(), 1);
    assert_eq!(parsed.lines[0].timestamp_ms, u64::MAX);
    assert_eq!(parsed.lines[0].text, "at u64 max");

    // Adding 1ms past u64::MAX must be rejected cleanly.
    let one_past = format!("[{max_mins}:{secs:02}.{:03}]past u64 max\n", millis + 1);
    let parsed_past = parse_lrc(&one_past);
    assert!(parsed_past.is_empty());
}

#[test]
fn parse_lrc_extreme_offsets_saturate_safely_and_reject_invalid_seconds() {
    let raw_pos = format!(
        "[offset:{}]\n[00:01.00]pos offset\n[00:60.00]invalid sec\n[00:02.abc]bad frac\n",
        i64::MAX
    );
    let parsed_pos = parse_lrc(&raw_pos);
    assert_eq!(parsed_pos.lines.len(), 1);
    assert_eq!(
        parsed_pos.lines[0].timestamp_ms,
        1_000u64.saturating_add(i64::MAX as u64)
    );

    let raw_neg = format!("[offset:{}]\n[00:05.00]neg offset\n", i64::MIN);
    let parsed_neg = parse_lrc(&raw_neg);
    assert_eq!(parsed_neg.lines.len(), 1);
    assert_eq!(parsed_neg.lines[0].timestamp_ms, 0);

    // Extreme display_window_at arguments must never panic on arithmetic.
    let win = parsed_pos.display_window_at(i64::MAX, i32::MAX);
    assert!(win.has_lyrics);
    let win_min = parsed_neg.display_window_at(i64::MIN, i32::MIN);
    assert!(win_min.has_lyrics);
}

#[test]
fn parse_lrc_handles_multi_timestamp_mixed_valid_and_overflow_tags() {
    let raw = "[00:01.5][9999999999999999:00.00][00:03:25]chorus\n";
    let parsed = parse_lrc(raw);
    assert_eq!(parsed.lines.len(), 2);
    assert_eq!(parsed.lines[0].timestamp_ms, 1_500);
    assert_eq!(parsed.lines[1].timestamp_ms, 3_250);
    assert_eq!(parsed.lines[0].text, "chorus");
    assert_eq!(parsed.lines[1].text, "chorus");
}

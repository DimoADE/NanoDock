//! 4-tier anti-ambiguity specificity scoring and fallback matching for pinned shortcuts.

use std::path::Path;

use super::identity::{
    aumid_family_stem, aumid_package_family, exe_stem_lowercase, extract_app_install_dirs,
    extract_msix_package_family_name, helper_base_stem, is_explorer_file_manager,
    is_generic_wrapper_stem, is_squirrel_update_exe_path, known_alias_family_stem,
    normalize_helper_exe_path, normalize_optional_aumid, normalize_optional_profile,
    normalize_path_key, squirrel_stub_matches,
};
use super::shortcuts::resolve_lnk_if_existing;
use super::types::{LnkResolvedMeta, PinnedShortcut, RunningWindowInfo};

fn collect_pin_exe_paths<'a>(
    pin: &'a PinnedShortcut,
    resolved: &'a LnkResolvedMeta,
) -> Vec<&'a Path> {
    let mut paths: Vec<&'a Path> = Vec::with_capacity(3);
    if let Some(p) = pin.exe_path.as_deref() {
        paths.push(p);
    }
    if let Some(p) = resolved.exe_path.as_deref() {
        paths.push(p);
    }
    if pin
        .launch_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        paths.push(pin.launch_path.as_path());
    }
    paths
}

fn own_managed_window_id(win: &RunningWindowInfo) -> Option<String> {
    if let Some(wa) = normalize_optional_aumid(win.window_aumid.as_deref())
        && crate::window_tracker::is_own_managed_app_id(&wa)
    {
        return Some(wa);
    }
    let norm = crate::window_tracker::normalize_app_id(&win.app_id);
    if crate::window_tracker::is_own_managed_app_id(&norm) {
        return Some(norm);
    }
    None
}

fn pinned_match_score_with_resolved(
    pin: &PinnedShortcut,
    resolved: &LnkResolvedMeta,
    win: &RunningWindowInfo,
) -> u8 {
    let pin_profile = normalize_optional_profile(
        pin.profile_directory
            .as_deref()
            .or(resolved.profile_directory.as_deref()),
    );
    let win_profile = normalize_optional_profile(win.profile_directory.as_deref());

    let pin_raw_exes = collect_pin_exe_paths(pin, resolved);
    let pin_norm_exes: Vec<String> = pin_raw_exes
        .iter()
        .map(|p| normalize_path_key(p))
        .filter(|s| !s.is_empty())
        .collect();

    let helper_parent_exe = win.exe_path.as_deref().and_then(normalize_helper_exe_path);
    let mut win_raw_exes: Vec<&Path> = Vec::with_capacity(2);
    if let Some(p) = helper_parent_exe.as_deref() {
        win_raw_exes.push(p);
    }
    if let Some(p) = win.exe_path.as_deref() {
        win_raw_exes.push(p);
    }
    let win_norm_exes: Vec<String> = win_raw_exes
        .iter()
        .map(|p| normalize_path_key(p))
        .filter(|s| !s.is_empty())
        .collect();

    let exact_exe_match = pin_norm_exes
        .iter()
        .any(|pe| win_norm_exes.iter().any(|we| we == pe));

    // Tier 4: Same normalized executable path/stem AND both expose matching non-empty `profile_directory`.
    // Profile-pinned shortcuts strictly reject windows from other profiles or without matching profile.
    if let Some(ref p_prof) = pin_profile {
        let profiles_equal = win_profile.as_deref() == Some(p_prof.as_str());
        if !profiles_equal {
            return 0;
        }
        let stem_match = exact_exe_match
            || pin_raw_exes.iter().any(|pe| {
                exe_stem_lowercase(pe)
                    .filter(|st| !is_generic_wrapper_stem(st))
                    .is_some_and(|pst| {
                        win_raw_exes
                            .iter()
                            .any(|we| exe_stem_lowercase(we).as_deref() == Some(pst.as_str()))
                    })
            });
        return if stem_match { 4 } else { 0 };
    }

    let pin_norm_id = normalize_optional_aumid(Some(&pin.app_id));
    let lnk_norm_aumid = normalize_optional_aumid(resolved.aumid.as_deref());
    let pin_is_explorer = is_explorer_file_manager(
        &pin.app_id,
        &pin.title,
        pin.exe_path.as_deref().or(resolved.exe_path.as_deref()),
        Some(&pin.launch_path),
    );
    let pin_matches_aumid = |candidate: &str| -> bool {
        pin_norm_id.as_deref() == Some(candidate)
            || lnk_norm_aumid.as_deref() == Some(candidate)
            || (pin_is_explorer && candidate == "microsoft.windows.explorer")
    };

    // In-process Nano suite apps (`NanoFiles`, `NanoMonitor`, `NanoSearch`, `NanoArchive`,
    // `NanoAppManager`, `NanoWidgets`) share `NanoDock.exe` / `shell-app.exe` as their process
    // binary. Never let `exact_exe_match` collapse them into a pinned `NanoDock` shortcut:
    // - An explicit pin for that exact `nanodock.*` app ID always wins (Tier 3).
    // - `NanoFiles` binds to a pinned File Explorer / Finder slot (Tier 2) when enabled so
    //   clicking and minimizing target File Explorer rather than NanoDock.
    // - Only `NanoDock` Settings (`OWN_APP_ID_SETTINGS`) binds to a generic `NanoDock` exe pin.
    if let Some(own_id) = own_managed_window_id(win) {
        if pin_norm_id.as_deref() == Some(own_id.as_str())
            || lnk_norm_aumid.as_deref() == Some(own_id.as_str())
        {
            return 3;
        }
        if own_id.eq_ignore_ascii_case(crate::window_tracker::OWN_APP_ID_FILES)
            && pin_is_explorer
            && crate::window_tracker::files_binds_to_explorer_pin()
        {
            return 2;
        }
        if own_id.eq_ignore_ascii_case(crate::window_tracker::OWN_APP_ID_SETTINGS)
            && exact_exe_match
            && !pin_norm_id
                .as_deref()
                .is_some_and(crate::window_tracker::is_own_managed_app_id)
        {
            return 1;
        }
        return 0;
    }

    // Tier 3: Window-level AUMID matches pin's AUMID.
    let win_aumid = normalize_optional_aumid(win.window_aumid.as_deref());
    if let Some(ref wa) = win_aumid {
        if pin_matches_aumid(wa) {
            return 3;
        }
    } else {
        // Tier 2: Process-level AUMID matches pin's AUMID strictly when `window_aumid` is `None`.
        let proc_aumid = normalize_optional_aumid(win.process_aumid.as_deref());
        if let Some(ref pa) = proc_aumid
            && pin_matches_aumid(pa)
        {
            return 2;
        }
    }

    // Tier 1: Exact normalized executable path, File Explorer unification, OR Squirrel `Update.exe` launcher stub (`D\app-*\*.exe`).
    if exact_exe_match {
        return 1;
    }
    if pin_is_explorer
        && is_explorer_file_manager(&win.app_id, &win.app_name, win.exe_path.as_deref(), None)
    {
        return 1;
    }
    let squirrel_match = pin_raw_exes.iter().any(|pe| {
        win_raw_exes.iter().any(|we| {
            squirrel_stub_matches(pe, resolved.squirrel_process_start.as_deref(), we)
        })
    });
    if squirrel_match {
        return 1;
    }

    0
}

/// Secondary compatibility matcher invoked ONLY when no pin achieved a primary 4-tier score (`> 0`).
/// Handles Windows launcher/host aliases (`wt.exe` <-> `WindowsTerminal.exe`, `Weixin` <-> `WeChat`),
/// UWP package family matching, helper base stems, and shared dedicated install directories,
/// while excluding profile-scoped pins and Squirrel `Update.exe` stubs.
fn fallback_pinned_match_score_with_resolved(
    pin: &PinnedShortcut,
    resolved: &LnkResolvedMeta,
    win: &RunningWindowInfo,
) -> u8 {
    if own_managed_window_id(win).is_some() {
        return 0;
    }
    let pin_profile = normalize_optional_profile(
        pin.profile_directory
            .as_deref()
            .or(resolved.profile_directory.as_deref()),
    );
    if pin_profile.is_some() {
        return 0;
    }

    let pin_raw_exes = collect_pin_exe_paths(pin, resolved);
    if pin_raw_exes.iter().any(|p| is_squirrel_update_exe_path(p)) {
        return 0;
    }

    let win_effective_aumid = normalize_optional_aumid(win.window_aumid.as_deref())
        .or_else(|| normalize_optional_aumid(win.process_aumid.as_deref()))
        .or_else(|| normalize_optional_aumid(Some(&win.app_id)));

    // Fallback tier 3: MSIX / UWP package family (`pkg!...` or `\WindowsApps\<Pkg>_...`).
    let mut win_pfns: Vec<String> = Vec::new();
    if let Some(ref w_id) = win_effective_aumid {
        if let Some(w_pkg) = aumid_package_family(w_id) {
            win_pfns.push(w_pkg.to_string());
        }
        if let Some(pfn) = extract_msix_package_family_name(w_id)
            && !win_pfns.contains(&pfn)
        {
            win_pfns.push(pfn);
        }
    }
    if let Some(pfn) = win
        .exe_path
        .as_deref()
        .and_then(|p| extract_msix_package_family_name(&p.to_string_lossy()))
        && !win_pfns.contains(&pfn)
    {
        win_pfns.push(pfn);
    }
    if !win_pfns.is_empty() {
        let mut pin_pfns: Vec<String> = Vec::new();
        for cand in [
            normalize_optional_aumid(Some(&pin.app_id)),
            normalize_optional_aumid(resolved.aumid.as_deref()),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(pkg) = aumid_package_family(&cand) {
                pin_pfns.push(pkg.to_string());
            }
            if let Some(pfn) = extract_msix_package_family_name(&cand)
                && !pin_pfns.contains(&pfn)
            {
                pin_pfns.push(pfn);
            }
        }
        for p in &pin_raw_exes {
            if let Some(pfn) = extract_msix_package_family_name(&p.to_string_lossy())
                && !pin_pfns.contains(&pfn)
            {
                pin_pfns.push(pfn);
            }
        }
        if pin_pfns.iter().any(|p| win_pfns.contains(p)) {
            return 3;
        }
    }

    // Fallback tier 2: Explicit known Windows launcher/host alias families (`wt`/`windowsterminal`, `weixin`/`wechat`).
    let helper_parent_exe = win.exe_path.as_deref().and_then(normalize_helper_exe_path);
    let win_effective_exe = helper_parent_exe.as_deref().or(win.exe_path.as_deref());
    let win_alias_fam = win_effective_exe
        .and_then(exe_stem_lowercase)
        .and_then(|st| known_alias_family_stem(&st))
        .or_else(|| {
            win_effective_aumid
                .as_deref()
                .and_then(aumid_family_stem)
                .and_then(|s| known_alias_family_stem(&s))
        });

    if let Some(w_fam) = win_alias_fam {
        let pin_alias_matches = pin_raw_exes.iter().any(|p| {
            exe_stem_lowercase(p).and_then(|st| known_alias_family_stem(&st)) == Some(w_fam)
        }) || normalize_optional_aumid(Some(&pin.app_id))
            .as_deref()
            .and_then(aumid_family_stem)
            .and_then(|s| known_alias_family_stem(&s))
            == Some(w_fam)
            || normalize_optional_aumid(resolved.aumid.as_deref())
                .as_deref()
                .and_then(aumid_family_stem)
                .and_then(|s| known_alias_family_stem(&s))
                == Some(w_fam);
        if pin_alias_matches {
            return 2;
        }
    }

    // Fallback tier 1: Helper base stem or shared dedicated app install directory.
    let helper_stem = win.exe_path.as_deref().and_then(helper_base_stem);
    if let Some(ref hs) = helper_stem
        && !is_generic_wrapper_stem(hs)
        && pin_raw_exes
            .iter()
            .any(|p| exe_stem_lowercase(p).as_deref() == Some(hs.as_str()))
    {
        return 1;
    }

    let win_norm_exe = win
        .exe_path
        .as_deref()
        .or(win_effective_exe)
        .map(normalize_path_key);
    if let Some(ref w_norm) = win_norm_exe
        && !w_norm.is_empty()
    {
        let win_dirs = extract_app_install_dirs(w_norm);
        if !win_dirs.is_empty() {
            // Require a common dedicated app install root extracted for BOTH executables so
            // sibling apps installed under a shared software folder (`D:\soft\aDrive\...` vs
            // `D:\soft\CC Switch\...`, or any custom user directory) never cross-match.
            let shares_dir = pin_raw_exes.iter().any(|pe| {
                let p_norm = normalize_path_key(pe);
                !p_norm.is_empty()
                    && extract_app_install_dirs(&p_norm)
                        .iter()
                        .any(|pd| win_dirs.contains(pd))
            });
            if shares_dir {
                return 1;
            }
        }
    }

    0
}

fn select_unique_max_index(scores: impl Iterator<Item = (usize, u8)>) -> (u8, Option<usize>) {
    let mut best_score = 0u8;
    let mut best_idx = None;
    let mut tied = false;

    for (idx, score) in scores {
        if score == 0 {
            continue;
        }
        if score > best_score {
            best_score = score;
            best_idx = Some(idx);
            tied = false;
        } else if score == best_score {
            tied = true;
        }
    }

    if best_score == 0 || tied {
        (best_score, None)
    } else {
        (best_score, best_idx)
    }
}

pub(super) fn best_pinned_match_with_resolved(
    pinned: &[PinnedShortcut],
    resolved_meta: &[LnkResolvedMeta],
    win: &RunningWindowInfo,
) -> Option<usize> {
    let (primary_max, primary_winner) = select_unique_max_index(
        pinned
            .iter()
            .zip(resolved_meta.iter())
            .enumerate()
            .map(|(idx, (pin, meta))| (idx, pinned_match_score_with_resolved(pin, meta, win))),
    );
    if primary_max > 0 {
        // Strict anti-ambiguity: if 2+ pins tied for `primary_max`, `primary_winner` is `None`.
        return primary_winner;
    }

    let (_, fallback_winner) = select_unique_max_index(
        pinned
            .iter()
            .zip(resolved_meta.iter())
            .enumerate()
            .map(|(idx, (pin, meta))| {
                (idx, fallback_pinned_match_score_with_resolved(pin, meta, win))
            }),
    );
    fallback_winner
}

/// Evaluates the deterministic 4-tier anti-ambiguity match score (`0..=4`) between a pinned Dock
/// shortcut and a running window:
///
/// - `4`: Same normalized executable path/stem AND both expose matching non-empty `profile_directory`.
/// - `3`: `win.window_aumid` equals `pin`'s normalized AUMID.
/// - `2`: `win.window_aumid` is `None` AND `win.process_aumid` equals `pin`'s normalized AUMID.
/// - `1`: Normalized executable path matches OR Squirrel `Update.exe` launcher stub (`D\app-*\*.exe`,
///   honoring `--processStart <exe>` when present in the `.lnk`) matches.
/// - `0`: No direct 4-tier match (or conflicting `profile_directory` on a profile-pinned shortcut).
pub fn pinned_match_score(pin: &PinnedShortcut, win: &RunningWindowInfo) -> u8 {
    let resolved = resolve_lnk_if_existing(&pin.launch_path);
    pinned_match_score_with_resolved(pin, &resolved, win)
}

/// Selects the unique maximum-scoring pinned slot index for `win` across `0..pinned.len()`.
///
/// Returns `None` if no pin matches OR if two or more pins tie for the highest specificity score,
/// ensuring ambiguous windows land cleanly in the unpinned zone rather than attaching arbitrarily.
pub fn best_pinned_match(pinned: &[PinnedShortcut], win: &RunningWindowInfo) -> Option<usize> {
    let resolved_meta: Vec<LnkResolvedMeta> = pinned
        .iter()
        .map(|pin| resolve_lnk_if_existing(&pin.launch_path))
        .collect();
    best_pinned_match_with_resolved(pinned, &resolved_meta, win)
}

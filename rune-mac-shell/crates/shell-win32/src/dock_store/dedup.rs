//! Shared Dock pin deduplication covering Finder/File Explorer unification, AUMID vs. EXE
//! cross-matching, MSIX `PackageFamilyName`, Squirrel `Update.exe` versioned stubs, known
//! launcher/host alias families (`wt`/`windowsterminal`, `weixin`/`wechat`, `msedge`), and
//! Chromium multi-profile isolation.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::window_tracker::{
    PinnedShortcut, aumid_family_stem, extract_msix_package_family_name,
    is_explorer_file_manager, is_own_managed_app_id, known_alias_family_stem, normalize_app_id,
    normalize_path_key, resolve_shortcut_target_meta, squirrel_stub_matches,
};

fn canonical_or_normalized_path(path: &Path) -> String {
    if let Ok(canon) = std::fs::canonicalize(path) {
        let s = canon.to_string_lossy();
        let stripped = if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else if let Some(plain) = s.strip_prefix(r"\\?\") {
            plain.to_string()
        } else {
            s.into_owned()
        };
        return normalize_path_key(Path::new(&stripped));
    }
    normalize_path_key(path)
}

#[derive(Debug, Clone)]
struct SquirrelEntry {
    prof: Option<String>,
    exe: PathBuf,
    process_start: Option<String>,
}

/// Stateful, order-preserving deduplicator for [`PinnedShortcut`] sequences.
#[derive(Default)]
pub(crate) struct PinDeduper {
    has_explorer: bool,
    ids: HashSet<(String, Option<String>)>,
    exes: HashSet<(String, Option<String>)>,
    pfns: HashSet<(String, Option<String>)>,
    aliases: HashSet<(String, Option<String>)>,
    launches: HashSet<String>,
    exe_records: Vec<SquirrelEntry>,
}

impl PinDeduper {
    /// Seeds a deduplicator from an existing pin slice.
    pub(crate) fn from_pins(pins: &[PinnedShortcut]) -> Self {
        let mut dedup = Self::default();
        for pin in pins {
            dedup.insert(pin);
        }
        dedup
    }

    /// Returns `true` when `pin` is equivalent to an entry already tracked in `self`.
    pub(crate) fn contains(&self, pin: &PinnedShortcut) -> bool {
        let sig = PinSignature::from_pin(pin);
        self.matches_signature(&sig)
    }

    /// Inserts `pin` if not already tracked. Returns `true` when accepted (unique), `false` when
    /// it duplicates an existing pin.
    pub(crate) fn insert(&mut self, pin: &PinnedShortcut) -> bool {
        let sig = PinSignature::from_pin(pin);
        if self.matches_signature(&sig) {
            return false;
        }
        self.record_signature(sig);
        true
    }

    fn matches_signature(&self, sig: &PinSignature) -> bool {
        if sig.is_explorer && self.has_explorer {
            return true;
        }
        if !sig.launch_key.is_empty() && self.launches.contains(&sig.launch_key) {
            return true;
        }
        for id in &sig.ids {
            if self.ids.contains(&(id.clone(), sig.prof.clone())) {
                return true;
            }
        }
        if sig.is_virtual_or_own {
            return false;
        }
        for exe in &sig.exe_keys {
            if self.exes.contains(&(exe.clone(), sig.prof.clone())) {
                return true;
            }
        }
        for pfn in &sig.pfns {
            if self.pfns.contains(&(pfn.clone(), sig.prof.clone())) {
                return true;
            }
        }
        for alias in &sig.aliases {
            if self.aliases.contains(&(alias.clone(), sig.prof.clone())) {
                return true;
            }
        }
        for raw_exe in &sig.raw_exes {
            for existing in &self.exe_records {
                if existing.prof != sig.prof {
                    continue;
                }
                if squirrel_stub_matches(&existing.exe, existing.process_start.as_deref(), raw_exe)
                    || squirrel_stub_matches(
                        raw_exe,
                        sig.squirrel_process_start.as_deref(),
                        &existing.exe,
                    )
                {
                    return true;
                }
            }
        }
        false
    }

    fn record_signature(&mut self, sig: PinSignature) {
        if sig.is_explorer {
            self.has_explorer = true;
        }
        if !sig.launch_key.is_empty() {
            self.launches.insert(sig.launch_key);
        }
        for id in sig.ids {
            self.ids.insert((id, sig.prof.clone()));
        }
        if sig.is_virtual_or_own {
            return;
        }
        for exe in sig.exe_keys {
            self.exes.insert((exe, sig.prof.clone()));
        }
        for pfn in sig.pfns {
            self.pfns.insert((pfn, sig.prof.clone()));
        }
        for alias in sig.aliases {
            self.aliases.insert((alias, sig.prof.clone()));
        }
        for raw_exe in sig.raw_exes {
            self.exe_records.push(SquirrelEntry {
                prof: sig.prof.clone(),
                exe: raw_exe,
                process_start: sig.squirrel_process_start.clone(),
            });
        }
    }
}

struct PinSignature {
    prof: Option<String>,
    is_virtual_or_own: bool,
    is_explorer: bool,
    launch_key: String,
    ids: Vec<String>,
    exe_keys: Vec<String>,
    raw_exes: Vec<PathBuf>,
    pfns: Vec<String>,
    aliases: Vec<String>,
    squirrel_process_start: Option<String>,
}

impl PinSignature {
    fn from_pin(pin: &PinnedShortcut) -> Self {
        let norm_id = normalize_app_id(&pin.app_id);
        let is_virtual_or_own =
            norm_id.starts_with("rune:") || is_own_managed_app_id(&norm_id);
        let resolved = if !is_virtual_or_own
            && pin
                .launch_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && pin.launch_path.is_file()
        {
            Some(resolve_shortcut_target_meta(&pin.launch_path))
        } else {
            None
        };

        let prof = pin
            .profile_directory
            .as_deref()
            .or_else(|| {
                resolved
                    .as_ref()
                    .and_then(|r| r.profile_directory.as_deref())
            })
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let is_explorer = !is_virtual_or_own
            && is_explorer_file_manager(
                &pin.app_id,
                &pin.title,
                pin.exe_path
                    .as_deref()
                    .or_else(|| resolved.as_ref().and_then(|r| r.exe_path.as_deref())),
                Some(&pin.launch_path),
            );

        let launch_key = normalize_path_key(&pin.launch_path);

        let mut ids = Vec::with_capacity(2);
        if !norm_id.is_empty() {
            ids.push(norm_id.clone());
        }
        if let Some(ref r) = resolved
            && let Some(ref aumid) = r.aumid
        {
            let norm_a = normalize_app_id(aumid);
            if !norm_a.is_empty() && !ids.contains(&norm_a) {
                ids.push(norm_a);
            }
        }

        if is_virtual_or_own {
            return Self {
                prof,
                is_virtual_or_own,
                is_explorer: false,
                launch_key,
                ids,
                exe_keys: Vec::new(),
                raw_exes: Vec::new(),
                pfns: Vec::new(),
                aliases: Vec::new(),
                squirrel_process_start: None,
            };
        }

        let mut raw_exes: Vec<PathBuf> = Vec::with_capacity(3);
        let mut push_exe = |p: &Path| {
            if !p.as_os_str().is_empty() && !raw_exes.iter().any(|x| x == p) {
                raw_exes.push(p.to_path_buf());
            }
        };
        if let Some(ref p) = pin.exe_path {
            push_exe(p);
        }
        if let Some(ref r) = resolved
            && let Some(ref p) = r.exe_path
        {
            push_exe(p);
        }
        if pin
            .launch_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            push_exe(&pin.launch_path);
        }

        let mut exe_keys = Vec::with_capacity(raw_exes.len() * 2);
        for p in &raw_exes {
            let k1 = normalize_path_key(p);
            if !k1.is_empty() && !exe_keys.contains(&k1) {
                exe_keys.push(k1);
            }
            if p.exists() {
                let k2 = canonical_or_normalized_path(p);
                if !k2.is_empty() && !exe_keys.contains(&k2) {
                    exe_keys.push(k2);
                }
            }
        }

        let mut pfns = Vec::new();
        let mut push_pfn = |cand: &str| {
            if let Some(pfn) = extract_msix_package_family_name(cand)
                && !pfns.contains(&pfn)
            {
                pfns.push(pfn);
            }
        };
        for id in &ids {
            push_pfn(id);
        }
        push_pfn(&pin.launch_path.to_string_lossy());
        for p in &raw_exes {
            push_pfn(&p.to_string_lossy());
        }

        let mut aliases = Vec::new();
        let mut push_alias = |a: &str| {
            if !aliases.iter().any(|x: &String| x == a) {
                aliases.push(a.to_string());
            }
        };
        for id in &ids {
            if let Some(fam) = aumid_family_stem(id) {
                push_alias(&fam);
            }
        }
        for p in &raw_exes {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                && let Some(fam) = known_alias_family_stem(stem)
            {
                push_alias(fam);
            }
        }

        let squirrel_process_start = resolved
            .as_ref()
            .and_then(|r| r.squirrel_process_start.clone());

        Self {
            prof,
            is_virtual_or_own,
            is_explorer,
            launch_key,
            ids,
            exe_keys,
            raw_exes,
            pfns,
            aliases,
            squirrel_process_start,
        }
    }
}

/// Removes duplicate pins in place while preserving slot order. If both a legacy `File Explorer`
/// shortcut and canonical `Finder` exist, retains the canonical `Finder` metadata in the earliest
/// Explorer slot so persisted `dock_pins.json` files self-heal cleanly.
pub(crate) fn deduplicate_pins_in_place(pins: &mut Vec<PinnedShortcut>) -> bool {
    let before_len = pins.len();
    let mut dedup = PinDeduper::default();
    let mut cleaned: Vec<PinnedShortcut> = Vec::with_capacity(pins.len());
    let mut explorer_slot: Option<usize> = None;
    let mut upgraded_explorer = false;

    for pin in pins.drain(..) {
        let is_exp = is_explorer_file_manager(
            &pin.app_id,
            &pin.title,
            pin.exe_path.as_deref(),
            Some(&pin.launch_path),
        );
        if is_exp && let Some(slot_idx) = explorer_slot {
            // If an earlier slot held a bare `File Explorer.lnk` (`exe_path: None`) and a later
            // slot holds canonical `Finder` (`explorer.exe`), upgrade the slot in place.
            if cleaned[slot_idx].exe_path.is_none() && pin.exe_path.is_some() {
                cleaned[slot_idx] = pin;
                upgraded_explorer = true;
            }
            continue;
        }
        if dedup.insert(&pin) {
            if is_exp {
                explorer_slot = Some(cleaned.len());
            }
            cleaned.push(pin);
        }
    }

    let changed = cleaned.len() != before_len || upgraded_explorer;
    *pins = cleaned;
    changed
}

//! Multi-threaded chunked query executor with `AtomicU64` generation cancellation and ranking.

use rustc_hash::FxHashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrd};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::hydrate::worker::query_file_meta;
use crate::index::arena::GlobalNodeId;
use crate::index::tree_path::{
    build_full_path, build_lower_full_path, build_parent_path, find_node_by_path,
    is_under_ancestor, node_depth,
};
use crate::index::volume_index::{LazyMeta, PARENT_ROOT, VolumeIndex, VolumeRef, node_attr};
use crate::query::frecency::FrecencyStore;
use crate::query::matcher::{
    CompiledVolumeQuery, MatchOptions, MatchScratch, eval_compiled, matches_category,
};
use crate::query::parser::{ParseOptions, parse_query};
use crate::service::types::{
    SearchCategory, SearchHit, SearchQueryRequest, SearchResponse, SearchSortColumn,
};

const PARALLEL_CHUNK_SIZE: usize = 32_768;
const CANCEL_CHECK_MASK: usize = 4_095;
const MAX_RESULT_CAP: usize = 200_000;
const MAX_META_HYDRATE_CANDIDATES: usize = 20_000;
const FAST_MODIFIED_HYDRATE_BUDGET: usize = 2_048;

#[derive(Debug, Clone, Copy)]
struct ScoredCandidate {
    vol_idx: usize,
    local_id: u32,
    score: i32,
    run_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct VolumePreFilter {
    pub(crate) ancestor_local_id: Option<u32>,
    pub(crate) max_depth: Option<usize>,
    pub(crate) skip_volume: bool,
}

/// Executes a query request across all mounted `volumes` with chunked parallelism,
/// generation cancellation, optional metadata hydration, sorting, and Top-N span materialization.
pub fn execute_query(
    volumes: &[Arc<VolumeIndex>],
    req: &SearchQueryRequest,
    frecency: &FrecencyStore,
    match_pinyin: bool,
    generation_counter: &AtomicU64,
    my_generation: u64,
) -> SearchResponse {
    let refs: Vec<VolumeRef> = volumes
        .iter()
        .map(|v| VolumeRef::Immutable(Arc::clone(v)))
        .collect();
    execute_query_refs(
        &refs,
        req,
        frecency,
        match_pinyin,
        generation_counter,
        my_generation,
    )
}

pub(crate) fn execute_query_refs(
    volumes: &[VolumeRef],
    req: &SearchQueryRequest,
    frecency: &FrecencyStore,
    match_pinyin: bool,
    generation_counter: &AtomicU64,
    my_generation: u64,
) -> SearchResponse {
    let prefilters = build_volume_prefilters(volumes, req.parent_filter.as_deref(), req.max_depth);
    execute_filtered(
        volumes,
        req,
        frecency,
        match_pinyin,
        generation_counter,
        my_generation,
        &prefilters,
    )
}

pub(crate) fn execute_under_directory_refs(
    volumes: &[VolumeRef],
    req: &SearchQueryRequest,
    frecency: &FrecencyStore,
    match_pinyin: bool,
) -> Option<SearchResponse> {
    let filters = build_volume_prefilters(volumes, req.parent_filter.as_deref(), req.max_depth);
    let covered = volumes.iter().zip(&filters).any(|(vol, pf)| {
        if pf.skip_volume {
            return false;
        }
        if pf.ancestor_local_id != Some(PARENT_ROOT) {
            return true;
        }
        let g = vol.read();
        g.live_count > 0 && g.fs_kind != crate::usn::types::VolumeFsKind::FallbackWalk
    });
    covered.then(|| {
        execute_filtered(
            volumes,
            req,
            frecency,
            match_pinyin,
            &AtomicU64::new(1),
            1,
            &filters,
        )
    })
}

fn execute_filtered(
    volumes: &[VolumeRef],
    req: &SearchQueryRequest,
    frecency: &FrecencyStore,
    match_pinyin: bool,
    generation_counter: &AtomicU64,
    my_generation: u64,
    prefilters: &[VolumePreFilter],
) -> SearchResponse {
    let started = Instant::now();
    let deadline = req.timeout_ms.map(|ms| started + Duration::from_millis(ms));
    let parse_opts = ParseOptions {
        match_case: req.match_case,
        match_path: req.match_path,
        use_regex: req.use_regex,
        now_epoch_secs: None,
    };
    let expr = parse_query(&req.query, parse_opts);
    let needs_meta = expr.needs_metadata()
        || matches!(
            req.sort_by,
            SearchSortColumn::Size | SearchSortColumn::Modified
        );

    if let Some((cancelled, timed_out)) = check_abort(generation_counter, my_generation, deadline) {
        return empty_response(my_generation, started, cancelled, timed_out);
    }
    let plans: Vec<_> = volumes
        .iter()
        .map(|v| {
            let guard = v.read();
            Arc::new(CompiledVolumeQuery::compile(&guard, &expr))
        })
        .collect();

    let scan_opts = MatchOptions {
        match_case: req.match_case,
        match_pinyin,
        collect_spans: false,
        optimistic_missing_meta: needs_meta,
    };

    let limit = req.limit.clamp(1, MAX_RESULT_CAP);
    let offset = req.offset.min(MAX_RESULT_CAP);
    let end_limit = offset.saturating_add(limit).min(MAX_RESULT_CAP);
    let partial_limit = (!needs_meta && frecency.is_empty()).then_some(end_limit);
    let (mut candidates, omitted) = scan_all_volumes(
        volumes,
        prefilters,
        req,
        &plans,
        scan_opts,
        partial_limit,
        generation_counter,
        my_generation,
        deadline,
    );

    if let Some((cancelled, timed_out)) = check_abort(generation_counter, my_generation, deadline) {
        return empty_response(my_generation, started, cancelled, timed_out);
    }

    // Phase A on-demand metadata hydration outside volume read locks.
    let (mut metadata, total_matched_override) = if needs_meta {
        match hydrate_candidates_lock_free(
            volumes,
            &mut candidates,
            omitted,
            &expr,
            req,
            end_limit,
            (generation_counter, my_generation, deadline),
        ) {
            Ok(res) => res,
            Err((cancelled, timed_out)) => {
                return empty_response(my_generation, started, cancelled, timed_out);
            }
        }
    } else {
        (Metadata::default(), None)
    };

    // Acquire per-volume read guards strictly AFTER parallel chunk workers and lock-free hydration.
    let guards: Vec<_> = volumes.iter().map(VolumeRef::read).collect();
    let vol_slices: Vec<&VolumeIndex> = guards.iter().map(|g| &**g).collect();
    // Guard against a rare mid-query volume compaction shrinking a volume's node count.
    candidates.retain(|c| {
        vol_slices
            .get(c.vol_idx)
            .is_some_and(|v| (c.local_id as usize) < v.len() && !v.is_deleted(c.local_id))
    });

    if needs_meta && (expr.needs_metadata() || req.sort_by != SearchSortColumn::Modified) {
        retain_strict_metadata(
            &vol_slices,
            &mut candidates,
            &plans,
            &mut metadata,
            scan_opts,
            expr.needs_metadata(),
            (generation_counter, my_generation, deadline),
        );
    }

    if let Some((cancelled, timed_out)) = check_abort(generation_counter, my_generation, deadline) {
        return empty_response(my_generation, started, cancelled, timed_out);
    }

    if candidates.is_empty() && req.fuzzy && !req.use_regex {
        drop(guards);
        if let Some(resp) = crate::query::fuzzy::try_similar_fallback(
            volumes, prefilters, req, &expr, frecency, match_pinyin, generation_counter,
            my_generation, started, deadline, offset, end_limit,
        ) {
            return resp;
        }
        return empty_response(my_generation, started, false, false);
    }

    finalize_exact_response(
        &vol_slices,
        &mut candidates,
        omitted,
        total_matched_override,
        &plans,
        &metadata,
        req,
        frecency,
        match_pinyin,
        my_generation,
        started,
        offset,
        end_limit,
    )
}

#[allow(clippy::too_many_arguments)]
fn finalize_exact_response(
    vol_slices: &[&VolumeIndex],
    candidates: &mut Vec<ScoredCandidate>,
    omitted: usize,
    mut total_matched_override: Option<usize>,
    plans: &[Arc<CompiledVolumeQuery>],
    metadata: &Metadata,
    req: &SearchQueryRequest,
    frecency: &FrecencyStore,
    match_pinyin: bool,
    my_generation: u64,
    started: Instant,
    offset: usize,
    end_limit: usize,
) -> SearchResponse {
    const FRECENCY_PRE_TRUNCATE_CAP: usize = 4_096;
    if !frecency.is_empty() && !candidates.is_empty() {
        let total_before_frecency = total_matched_override.unwrap_or(candidates.len() + omitted);
        if candidates.len() > FRECENCY_PRE_TRUNCATE_CAP {
            candidates.select_nth_unstable_by(FRECENCY_PRE_TRUNCATE_CAP, |a, b| {
                b.score.cmp(&a.score)
            });
            candidates.truncate(FRECENCY_PRE_TRUNCATE_CAP);
            total_matched_override = Some(total_before_frecency);
        }
        apply_frecency_boost(vol_slices, candidates, frecency);
    }

    let total_matched = total_matched_override.unwrap_or(candidates.len() + omitted);
    let take_n = candidates.len().min(end_limit);
    let truncated = total_matched > take_n;

    sort_candidates(
        vol_slices,
        candidates,
        req.sort_by,
        req.sort_asc,
        take_n,
        metadata,
    );
    let slice_start = offset.min(take_n);
    let span_opts = MatchOptions {
        match_case: req.match_case,
        match_pinyin,
        collect_spans: true,
        optimistic_missing_meta: false,
    };
    let mut needs_hydration = false;
    let hits = materialize_hits(
        vol_slices,
        &candidates[slice_start..take_n],
        plans,
        metadata,
        span_opts,
        &mut needs_hydration,
    );

    SearchResponse {
        generation: my_generation,
        hits,
        total_matched,
        elapsed_us: started.elapsed().as_micros() as u64,
        truncated,
        needs_hydration,
        timed_out: false,
        cancelled: false,
        is_similar_fallback: false,
    }
}

#[allow(clippy::too_many_arguments)]
fn retain_strict_metadata(
    vol_slices: &[&VolumeIndex],
    candidates: &mut Vec<ScoredCandidate>,
    plans: &[Arc<CompiledVolumeQuery>],
    metadata: &mut Metadata,
    scan_opts: MatchOptions,
    strict: bool,
    abort: (&AtomicU64, u64, Option<Instant>),
) {
    let (generation_counter, my_generation, deadline) = abort;
    let strict_opts = MatchOptions {
        optimistic_missing_meta: false,
        ..scan_opts
    };
    let mut scratch = MatchScratch::default();
    let mut checked = 0usize;
    candidates.retain(|cand| {
        checked += 1;
        if (checked & 63) == 0 && is_cancelled(generation_counter, my_generation, deadline) {
            return false;
        }
        let vol = vol_slices[cand.vol_idx];
        let id = cand.local_id;
        if let Some(meta) = vol.meta_of(id) {
            metadata.insert((cand.vol_idx, id), meta);
        }
        !strict
            || eval_compiled(vol, id, &plans[cand.vol_idx], strict_opts, &mut scratch).matched
    });
}

fn build_volume_prefilters(
    volumes: &[VolumeRef],
    parent_filter: Option<&Path>,
    max_depth: Option<usize>,
) -> Vec<VolumePreFilter> {
    volumes
        .iter()
        .map(|vol| match parent_filter {
            None => VolumePreFilter {
                ancestor_local_id: None,
                max_depth,
                skip_volume: false,
            },
            Some(root) => {
                let guard = vol.read();
                match find_node_by_path(&guard, root) {
                    Some(anc) => VolumePreFilter {
                        ancestor_local_id: Some(anc),
                        max_depth,
                        skip_volume: false,
                    },
                    None => VolumePreFilter {
                        ancestor_local_id: None,
                        max_depth,
                        skip_volume: true,
                    },
                }
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn scan_all_volumes(
    volumes: &[VolumeRef],
    prefilters: &[VolumePreFilter],
    req: &SearchQueryRequest,
    plans: &[Arc<CompiledVolumeQuery>],
    opts: MatchOptions,
    partial_limit: Option<usize>,
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
) -> (Vec<ScoredCandidate>, usize) {
    let vol_lens: Vec<usize> = volumes
        .iter()
        .zip(prefilters)
        .map(|(v, pf)| if pf.skip_volume { 0 } else { v.read().len() })
        .collect();
    let total_nodes: usize = vol_lens.iter().sum();

    if total_nodes <= PARALLEL_CHUNK_SIZE {
        let mut out = Vec::new();
        let mut scratch = MatchScratch::default();
        for (vol_idx, (vol, pf)) in volumes.iter().zip(prefilters).enumerate() {
            if pf.skip_volume {
                continue;
            }
            let guard = vol.read();
            scan_chunk(
                vol_idx,
                &guard,
                0..guard.len(),
                *pf,
                req.category,
                req.show_hidden,
                &plans[vol_idx],
                opts,
                gen_counter,
                my_gen,
                deadline,
                &mut scratch,
                &mut out,
            );
        }
        return (out, 0);
    }

    let queue = worker_queue();
    let (tx, rx) = mpsc::channel();
    let active = Arc::new(AtomicU64::new(my_gen));
    for (vol_idx, ((vol, pf), &vol_len)) in volumes
        .iter()
        .zip(prefilters)
        .zip(&vol_lens)
        .enumerate()
    {
        if pf.skip_volume || vol_len == 0 {
            continue;
        }
        for start in (0..vol_len).step_by(PARALLEL_CHUNK_SIZE) {
            let planned_end = (start + PARALLEL_CHUNK_SIZE).min(vol_len);
            let vol = vol.clone();
            let plan = Arc::clone(&plans[vol_idx]);
            let pf = *pf;
            let (category, show_hidden) = (req.category, req.show_hidden);
            let (sort, ascending) = (req.sort_by, req.sort_asc);
            let tx = tx.clone();
            let generation = Arc::clone(&active);
            let job: Job = Box::new(move |scratch| {
                let mut out = Vec::new();
                let count = {
                    let guard = vol.read();
                    let end = planned_end.min(guard.len());
                    if start < end {
                        scan_chunk(
                            vol_idx,
                            &guard,
                            start..end,
                            pf,
                            category,
                            show_hidden,
                            &plan,
                            opts,
                            &generation,
                            my_gen,
                            deadline,
                            scratch,
                            &mut out,
                        );
                    }
                    // A chunk's tail cannot enter the global top K. Only prune when
                    // later metadata filtering and frecency cannot change the ranking.
                    let count = out.len();
                    if let Some(k) = partial_limit.filter(|&k| k < count) {
                        let empty = Metadata::default();
                        let mut compare = candidate_order(|_| &*guard, sort, ascending, &empty);
                        out.select_nth_unstable_by(k, &mut compare);
                        out.truncate(k);
                    }
                    count
                };
                let _ = tx.send((out, count));
            });
            if let Err(err) = queue.send(job) {
                (err.0)(&mut MatchScratch::default());
            }
        }
    }
    drop(tx);
    let mut merged = Vec::new();
    let mut omitted = 0;
    loop {
        // The caller owns the borrowed generation counter. Workers only keep
        // owned inputs, so cancellation can return without waiting on stale jobs.
        if is_cancelled(gen_counter, my_gen, deadline) {
            active.fetch_add(1, AtomicOrd::Release);
            return (Vec::new(), 0);
        }
        match rx.recv_timeout(Duration::from_millis(1)) {
            Ok((part, count)) => {
                omitted += count - part.len();
                merged.extend(part);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return (merged, omitted),
        }
    }
}

type Job = Box<dyn FnOnce(&mut MatchScratch) + Send>;

fn worker_queue() -> &'static mpsc::Sender<Job> {
    static POOL: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(parking_lot::Mutex::new(rx));
        let count = std::thread::available_parallelism().map_or(1, |n| usize::from(n).min(4));
        for i in 0..count {
            let inbox = Arc::clone(&rx);
            let _ = std::thread::Builder::new()
                .name(format!("nanosearch-query-{i}"))
                .spawn(move || {
                    let mut scratch = MatchScratch::default();
                    loop {
                        let Ok(job) = inbox.lock().recv() else { break };
                        job(&mut scratch);
                    }
                });
        }
        tx
    })
}

#[allow(clippy::too_many_arguments)]
fn scan_chunk(
    vol_idx: usize,
    vol: &VolumeIndex,
    range: std::ops::Range<usize>,
    pf: VolumePreFilter,
    category: SearchCategory,
    show_hidden: bool,
    expr: &CompiledVolumeQuery,
    opts: MatchOptions,
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
    scratch: &mut MatchScratch,
    out: &mut Vec<ScoredCandidate>,
) {
    let hidden_mask = node_attr::HIDDEN | node_attr::SYSTEM;
    let required_mask = expr.required_char_mask();
    for idx in range {
        if (idx & CANCEL_CHECK_MASK) == 0 && is_cancelled(gen_counter, my_gen, deadline) {
            return;
        }
        let bits = vol.attr_bits[idx];
        if (bits & node_attr::DELETED) != 0 {
            continue;
        }
        if !show_hidden && (bits & hidden_mask) != 0 {
            continue;
        }
        if required_mask != 0
            && (bits & node_attr::NON_ASCII) == 0
            && (vol.char_masks[idx] & required_mask) != required_mask
        {
            continue;
        }
        let local_id = idx as u32;
        if category != SearchCategory::All && !matches_category(vol, local_id, category) {
            continue;
        }
        if let Some(anc) = pf.ancestor_local_id {
            if anc == PARENT_ROOT {
                if let Some(max_d) = pf.max_depth
                    && node_depth(vol, local_id) > max_d
                {
                    continue;
                }
            } else if !is_under_ancestor(vol, local_id, anc, pf.max_depth) {
                continue;
            }
        } else if let Some(max_d) = pf.max_depth
            && node_depth(vol, local_id) > max_d
        {
            continue;
        }

        let res = eval_compiled(vol, local_id, expr, opts, scratch);
        if res.matched {
            out.push(ScoredCandidate {
                vol_idx,
                local_id,
                score: res.score,
                run_count: 0,
            });
        }
    }
}

fn apply_frecency_boost(
    volumes: &[&VolumeIndex],
    candidates: &mut [ScoredCandidate],
    frecency: &FrecencyStore,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut path_buf = String::with_capacity(256);
    for cand in candidates {
        build_lower_full_path(volumes[cand.vol_idx], cand.local_id, &mut path_buf);
        let (rc, bonus) = frecency.lookup_bonus(&path_buf, now);
        if rc > 0 {
            cand.run_count = rc;
            cand.score = cand.score.saturating_add(bonus);
        }
    }
}

type Metadata = FxHashMap<(usize, u32), LazyMeta>;

/// Performs 3-phase on-demand metadata hydration without holding volume locks across disk I/O:
/// 1) short read lock to collect paths; 2) lock-free `query_file_meta`; 3) short read lock to cache.
fn hydrate_candidates_lock_free(
    volumes: &[VolumeRef],
    candidates: &mut Vec<ScoredCandidate>,
    omitted: usize,
    expr: &crate::query::ast::QueryExpr,
    req: &SearchQueryRequest,
    end_limit: usize,
    abort: (&AtomicU64, u64, Option<Instant>),
) -> Result<(Metadata, Option<usize>), (bool, bool)> {
    let (generation_counter, my_generation, deadline) = abort;
    let mut total_matched_override = None;
    let to_hydrate: Vec<(usize, u32, PathBuf)> = {
        let guards: Vec<_> = volumes.iter().map(VolumeRef::read).collect();
        let vol_slices: Vec<&VolumeIndex> = guards.iter().map(|g| &**g).collect();
        candidates.retain(|c| {
            vol_slices
                .get(c.vol_idx)
                .is_some_and(|v| (c.local_id as usize) < v.len() && !v.is_deleted(c.local_id))
        });
        if !expr.needs_metadata() && req.sort_by == SearchSortColumn::Modified {
            total_matched_override = Some(candidates.len() + omitted);
            collect_modified_hydrate_paths(&vol_slices, candidates, req.sort_asc, end_limit)
        } else {
            collect_general_hydrate_paths(&vol_slices, candidates, MAX_META_HYDRATE_CANDIDATES)
        }
    };

    let mut hydrated_results = Vec::with_capacity(to_hydrate.len());
    for (idx, (vol_idx, local_id, full_path)) in to_hydrate.into_iter().enumerate() {
        if (idx & 63) == 0
            && let Some(reason) = check_abort(generation_counter, my_generation, deadline)
        {
            return Err(reason);
        }
        if let Some(meta) = query_file_meta(&full_path) {
            hydrated_results.push((vol_idx, local_id, meta));
        }
    }

    if let Some(reason) = check_abort(generation_counter, my_generation, deadline) {
        return Err(reason);
    }

    let mut metadata = Metadata::default();
    let guards: Vec<_> = volumes.iter().map(VolumeRef::read).collect();
    let vol_slices: Vec<&VolumeIndex> = guards.iter().map(|g| &**g).collect();
    for (vol_idx, local_id, meta) in hydrated_results {
        if let Some(vol) = vol_slices.get(vol_idx)
            && (local_id as usize) < vol.len()
            && !vol.is_deleted(local_id)
        {
            vol.set_meta(local_id, meta);
            metadata.insert((vol_idx, local_id), meta);
        }
    }
    Ok((metadata, total_matched_override))
}

fn sort_candidates(
    volumes: &[&VolumeIndex],
    candidates: &mut [ScoredCandidate],
    sort_by: SearchSortColumn,
    sort_asc: bool,
    take: usize,
    metadata: &Metadata,
) {
    let mut compare = candidate_order(|idx| volumes[idx], sort_by, sort_asc, metadata);
    if take < candidates.len() {
        candidates.select_nth_unstable_by(take, &mut compare);
    }
    candidates[..take].sort_unstable_by(compare);
}

#[inline]
fn compare_folded(mut a: &[u8], mut b: &[u8]) -> std::cmp::Ordering {
    // Skip identical blocks before folding the first differing bytes.
    while a.len() >= 8 && b.len() >= 8 && a[..8] == b[..8] {
        a = &a[8..];
        b = &b[8..];
    }
    a.iter()
        .map(u8::to_ascii_lowercase)
        .cmp(b.iter().map(u8::to_ascii_lowercase))
}

fn candidate_order<'a>(
    volume: impl Fn(usize) -> &'a VolumeIndex + 'a,
    sort_by: SearchSortColumn,
    sort_asc: bool,
    metadata: &'a Metadata,
) -> impl FnMut(&ScoredCandidate, &ScoredCandidate) -> std::cmp::Ordering + 'a {
    let mut pa = String::new();
    let mut pb = String::new();
    let meta = move |c: &ScoredCandidate| metadata.get(&(c.vol_idx, c.local_id));
    move |a: &ScoredCandidate, b: &ScoredCandidate| {
        let va = volume(a.vol_idx);
        let vb = volume(b.vol_idx);
        let by_name = || {
            let na = va.folded_or_raw(a.local_id);
            let nb = vb.folded_or_raw(b.local_id);
            compare_folded(na.as_bytes(), nb.as_bytes())
        };
        let ord = match sort_by {
            SearchSortColumn::Relevance => a.score.cmp(&b.score).then_with(|| by_name().reverse()),
            SearchSortColumn::Name => by_name(),
            SearchSortColumn::Path => {
                build_lower_full_path(va, a.local_id, &mut pa);
                build_lower_full_path(vb, b.local_id, &mut pb);
                pa.cmp(&pb)
            }
            SearchSortColumn::Size => meta(a)
                .map(|m| m.size_bytes)
                .or_else(|| va.size_bytes_of(a.local_id))
                .unwrap_or(0)
                .cmp(
                    &meta(b)
                        .map(|m| m.size_bytes)
                        .or_else(|| vb.size_bytes_of(b.local_id))
                        .unwrap_or(0),
                ),
            SearchSortColumn::Modified => {
                let ma = meta(a)
                    .map(|m| m.modified_epoch_secs)
                    .or_else(|| va.modified_epoch_of(a.local_id))
                    .unwrap_or(i64::MIN);
                let mb = meta(b)
                    .map(|m| m.modified_epoch_secs)
                    .or_else(|| vb.modified_epoch_of(b.local_id))
                    .unwrap_or(i64::MIN);
                ma.cmp(&mb)
                    .then_with(|| va.node_usn_of(a.local_id).cmp(&vb.node_usn_of(b.local_id)))
            }
        };
        let ord = if sort_asc { ord } else { ord.reverse() };
        ord.then_with(|| (a.vol_idx, a.local_id).cmp(&(b.vol_idx, b.local_id)))
    }
}

fn materialize_hits(
    volumes: &[&VolumeIndex],
    slice: &[ScoredCandidate],
    plans: &[Arc<CompiledVolumeQuery>],
    metadata: &Metadata,
    span_opts: MatchOptions,
    needs_hydration: &mut bool,
) -> Vec<SearchHit> {
    let mut hits = Vec::with_capacity(slice.len());
    let mut parent_buf = String::with_capacity(256);
    let mut full_buf = String::with_capacity(256);
    let mut scratch = MatchScratch::default();

    for cand in slice {
        let vol = volumes[cand.vol_idx];
        let local_id = cand.local_id;
        let eval = eval_compiled(vol, local_id, &plans[cand.vol_idx], span_opts, &mut scratch);

        build_parent_path(vol, local_id, &mut parent_buf);
        build_full_path(vol, local_id, &mut full_buf);

        let is_dir = vol.is_dir(local_id);
        let meta = metadata
            .get(&(cand.vol_idx, local_id))
            .copied()
            .or_else(|| vol.meta_of(local_id));
        let size_bytes = if is_dir {
            None
        } else {
            meta.map(|m| m.size_bytes)
                .or_else(|| vol.size_bytes_of(local_id))
        };
        let modified_epoch_secs = meta
            .map(|m| m.modified_epoch_secs)
            .or_else(|| vol.modified_epoch_of(local_id));
        if modified_epoch_secs.is_none() || (!is_dir && size_bytes.is_none()) {
            *needs_hydration = true;
        }

        let node_id = GlobalNodeId::new(vol.volume_id, local_id).raw();
        let ext = vol
            .ext_table
            .resolve(vol.ext_ids[local_id as usize])
            .to_string();

        hits.push(SearchHit {
            node_id,
            name: vol.name_of(local_id).to_string(),
            parent_path: parent_buf.clone(),
            full_path: PathBuf::from(&full_buf),
            extension: ext,
            is_dir,
            is_hidden: vol.is_hidden_or_system(local_id),
            size_bytes,
            modified_epoch_secs,
            score: cand.score,
            run_count: cand.run_count,
            name_spans: eval.name_spans,
            path_spans: eval.path_spans,
        });
    }
    hits
}

#[inline]
fn check_abort(
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
) -> Option<(bool, bool)> {
    if gen_counter.load(AtomicOrd::Acquire) != my_gen {
        return Some((true, false));
    }
    if deadline.is_some_and(|d| Instant::now() >= d) {
        return Some((false, true));
    }
    None
}

#[inline]
fn is_cancelled(gen_counter: &AtomicU64, my_gen: u64, deadline: Option<Instant>) -> bool {
    check_abort(gen_counter, my_gen, deadline).is_some()
}

fn empty_response(
    generation: u64,
    started: Instant,
    cancelled: bool,
    timed_out: bool,
) -> SearchResponse {
    SearchResponse {
        generation,
        hits: Vec::new(),
        total_matched: 0,
        elapsed_us: started.elapsed().as_micros() as u64,
        truncated: false,
        needs_hydration: false,
        timed_out,
        cancelled,
        is_similar_fallback: false,
    }
}

/// Zero-syscall pre-selection for `SortColumn::Modified` queries returning only the bounded list
/// of `(vol_idx, local_id, full_path)` entries that need lock-free disk metadata hydration.
fn collect_modified_hydrate_paths(
    volumes: &[&VolumeIndex],
    candidates: &mut Vec<ScoredCandidate>,
    sort_asc: bool,
    end_limit: usize,
) -> Vec<(usize, u32, PathBuf)> {
    let mut unhydrated_count = 0usize;
    for cand in candidates.iter() {
        if volumes[cand.vol_idx]
            .modified_epoch_of(cand.local_id)
            .is_none()
        {
            unhydrated_count += 1;
        }
    }
    if unhydrated_count == 0 {
        return Vec::new();
    }

    if unhydrated_count > FAST_MODIFIED_HYDRATE_BUDGET {
        let per_vol_cap = end_limit.saturating_add(512).clamp(512, 4_096);
        let mut by_vol: Vec<Vec<ScoredCandidate>> = vec![Vec::new(); volumes.len()];
        for cand in candidates.drain(..) {
            by_vol[cand.vol_idx].push(cand);
        }
        for (vol_idx, mut bucket) in by_vol.into_iter().enumerate() {
            if bucket.len() > per_vol_cap {
                let vol = volumes[vol_idx];
                let mut cmp = |a: &ScoredCandidate, b: &ScoredCandidate| {
                    let ka = (
                        vol.modified_epoch_of(a.local_id).unwrap_or(i64::MIN),
                        vol.node_usn_of(a.local_id),
                    );
                    let kb = (
                        vol.modified_epoch_of(b.local_id).unwrap_or(i64::MIN),
                        vol.node_usn_of(b.local_id),
                    );
                    let ord = ka.cmp(&kb);
                    if sort_asc { ord } else { ord.reverse() }
                };
                bucket.select_nth_unstable_by(per_vol_cap, &mut cmp);
                bucket.truncate(per_vol_cap);
            }
            candidates.extend(bucket);
        }
    }

    let mut path = String::with_capacity(260);
    let mut out = Vec::with_capacity(unhydrated_count.min(FAST_MODIFIED_HYDRATE_BUDGET));
    for cand in candidates.iter() {
        if out.len() >= FAST_MODIFIED_HYDRATE_BUDGET {
            break;
        }
        let vol = volumes[cand.vol_idx];
        let id = cand.local_id;
        if vol.modified_epoch_of(id).is_some() {
            continue;
        }
        build_full_path(vol, id, &mut path);
        out.push((cand.vol_idx, id, PathBuf::from(&path)));
    }
    out
}

fn collect_general_hydrate_paths(
    volumes: &[&VolumeIndex],
    candidates: &[ScoredCandidate],
    budget: usize,
) -> Vec<(usize, u32, PathBuf)> {
    let mut path = String::with_capacity(260);
    let mut out = Vec::new();
    for cand in candidates {
        if out.len() >= budget {
            break;
        }
        let vol = volumes[cand.vol_idx];
        let id = cand.local_id;
        if vol.meta_of(id).is_some() {
            continue;
        }
        build_full_path(vol, id, &mut path);
        out.push((cand.vol_idx, id, PathBuf::from(&path)));
    }
    out
}

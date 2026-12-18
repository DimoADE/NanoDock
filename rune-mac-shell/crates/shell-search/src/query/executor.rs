//! Multi-threaded chunked query executor with `AtomicU64` generation cancellation and ranking.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrd};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::hydrate::worker::hydrate_volume_candidates;
use crate::index::arena::GlobalNodeId;
use crate::index::tree_path::{
    build_full_path, build_lower_full_path, build_parent_path, find_node_by_path,
    is_under_ancestor, node_depth,
};
use crate::index::volume_index::{PARENT_ROOT, VolumeIndex, node_attr};
use crate::query::ast::QueryExpr;
use crate::query::frecency::FrecencyStore;
use crate::query::matcher::{MatchOptions, MatchScratch, eval_query_expr, matches_category};
use crate::query::parser::{ParseOptions, parse_query};
use crate::service::types::{
    SearchCategory, SearchHit, SearchQueryRequest, SearchResponse, SearchSortColumn,
};

const PARALLEL_CHUNK_SIZE: usize = 32_768;
const CANCEL_CHECK_MASK: usize = 4_095;
const MAX_RESULT_CAP: usize = 200_000;
const MAX_META_HYDRATE_CANDIDATES: usize = 20_000;

#[derive(Debug, Clone, Copy)]
struct ScoredCandidate {
    vol_idx: usize,
    local_id: u32,
    score: i32,
    run_count: u32,
}

#[derive(Debug, Clone, Copy)]
struct VolumePreFilter {
    ancestor_local_id: Option<u32>,
    max_depth: Option<usize>,
    skip_volume: bool,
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

    let prefilters = build_volume_prefilters(volumes, req.parent_filter.as_deref(), req.max_depth);

    let scan_opts = MatchOptions {
        match_case: req.match_case,
        match_pinyin,
        collect_spans: false,
        optimistic_missing_meta: needs_meta,
    };

    let mut candidates = scan_all_volumes(
        volumes,
        &prefilters,
        req,
        &expr,
        scan_opts,
        generation_counter,
        my_generation,
        deadline,
    );

    if is_cancelled(generation_counter, my_generation, deadline) {
        return empty_response(my_generation, started);
    }

    // Phase A on-demand metadata hydration for `size:` / `dm:` / size+date sorting.
    let mut needs_hydration = false;
    if needs_meta && !candidates.is_empty() {
        hydrate_candidates(volumes, &candidates);
        if expr.needs_metadata() {
            let strict_opts = MatchOptions {
                optimistic_missing_meta: false,
                ..scan_opts
            };
            let mut scratch = MatchScratch::default();
            candidates.retain(|cand| {
                eval_query_expr(&volumes[cand.vol_idx], cand.local_id, &expr, strict_opts, &mut scratch)
                    .matched
            });
        }
    }

    // Apply frecency boost on top candidates when store is non-empty.
    if !frecency.is_empty() && candidates.len() <= 50_000 {
        apply_frecency_boost(volumes, &mut candidates, frecency);
    }

    sort_candidates(volumes, &mut candidates, req.sort_by, req.sort_asc);

    let total_matched = candidates.len();
    let limit = req.limit.clamp(1, MAX_RESULT_CAP);
    let truncated = total_matched > limit;
    let take_n = total_matched.min(limit);

    let span_opts = MatchOptions {
        match_case: req.match_case,
        match_pinyin,
        collect_spans: true,
        optimistic_missing_meta: false,
    };
    let hits = materialize_hits(
        volumes,
        &candidates[..take_n],
        &expr,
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
    }
}

fn build_volume_prefilters(
    volumes: &[Arc<VolumeIndex>],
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
            Some(root) => match find_node_by_path(vol, root) {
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
            },
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn scan_all_volumes(
    volumes: &[Arc<VolumeIndex>],
    prefilters: &[VolumePreFilter],
    req: &SearchQueryRequest,
    expr: &QueryExpr,
    opts: MatchOptions,
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
) -> Vec<ScoredCandidate> {
    let total_nodes: usize = volumes
        .iter()
        .zip(prefilters)
        .filter(|(_, pf)| !pf.skip_volume)
        .map(|(v, _)| v.len())
        .sum();

    if total_nodes <= PARALLEL_CHUNK_SIZE {
        let mut out = Vec::new();
        let mut scratch = MatchScratch::default();
        for (vol_idx, (vol, pf)) in volumes.iter().zip(prefilters).enumerate() {
            if pf.skip_volume {
                continue;
            }
            scan_chunk(
                vol_idx,
                vol,
                0..vol.len(),
                *pf,
                req.category,
                req.show_hidden,
                expr,
                opts,
                gen_counter,
                my_gen,
                deadline,
                &mut scratch,
                &mut out,
            );
        }
        return out;
    }

    let mut chunks: Vec<(usize, std::ops::Range<usize>)> = Vec::new();
    for (vol_idx, (vol, pf)) in volumes.iter().zip(prefilters).enumerate() {
        if pf.skip_volume || vol.is_empty() {
            continue;
        }
        let mut start = 0usize;
        while start < vol.len() {
            let end = (start + PARALLEL_CHUNK_SIZE).min(vol.len());
            chunks.push((vol_idx, start..end));
            start = end;
        }
    }

    let worker_count = std::thread::available_parallelism()
        .map_or(2, |n| usize::from(n).clamp(2, 8))
        .min(chunks.len().max(1));
    let next_chunk = AtomicU64::new(0);
    let chunk_ref = &chunks;

    std::thread::scope(|scope| {
        let mut scoped_handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let h = scope.spawn(|| {
                let mut local = Vec::new();
                let mut scratch = MatchScratch::default();
                loop {
                    let idx = next_chunk.fetch_add(1, AtomicOrd::Relaxed) as usize;
                    if idx >= chunk_ref.len() || is_cancelled(gen_counter, my_gen, deadline) {
                        break;
                    }
                    let (vol_idx, range) = chunk_ref[idx].clone();
                    scan_chunk(
                        vol_idx,
                        &volumes[vol_idx],
                        range,
                        prefilters[vol_idx],
                        req.category,
                        req.show_hidden,
                        expr,
                        opts,
                        gen_counter,
                        my_gen,
                        deadline,
                        &mut scratch,
                        &mut local,
                    );
                }
                local
            });
            scoped_handles.push(h);
        }

        let mut merged = Vec::new();
        for h in scoped_handles {
            if let Ok(part) = h.join() {
                merged.extend(part);
            }
        }
        merged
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
    expr: &QueryExpr,
    opts: MatchOptions,
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
    scratch: &mut MatchScratch,
    out: &mut Vec<ScoredCandidate>,
) {
    let hidden_mask = node_attr::HIDDEN | node_attr::SYSTEM;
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

        let res = eval_query_expr(vol, local_id, expr, opts, scratch);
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

fn hydrate_candidates(volumes: &[Arc<VolumeIndex>], candidates: &[ScoredCandidate]) {
    let mut per_vol: Vec<Vec<u32>> = vec![Vec::new(); volumes.len()];
    for cand in candidates.iter().take(MAX_META_HYDRATE_CANDIDATES) {
        per_vol[cand.vol_idx].push(cand.local_id);
    }
    for (vol_idx, ids) in per_vol.iter().enumerate() {
        if !ids.is_empty() {
            hydrate_volume_candidates(&volumes[vol_idx], ids, MAX_META_HYDRATE_CANDIDATES);
        }
    }
}

fn apply_frecency_boost(
    volumes: &[Arc<VolumeIndex>],
    candidates: &mut [ScoredCandidate],
    frecency: &FrecencyStore,
) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut path_buf = String::with_capacity(256);
    for cand in candidates {
        build_lower_full_path(&volumes[cand.vol_idx], cand.local_id, &mut path_buf);
        let (rc, bonus) = frecency.lookup_bonus(&path_buf, now);
        if rc > 0 {
            cand.run_count = rc;
            cand.score = cand.score.saturating_add(bonus);
        }
    }
}

fn sort_candidates(
    volumes: &[Arc<VolumeIndex>],
    candidates: &mut [ScoredCandidate],
    sort_by: SearchSortColumn,
    sort_asc: bool,
) {
    match sort_by {
        SearchSortColumn::Relevance => {
            candidates.sort_unstable_by(|a, b| {
                let ord = b.score.cmp(&a.score).then_with(|| {
                    let na = volumes[a.vol_idx].lower_name_of(a.local_id);
                    let nb = volumes[b.vol_idx].lower_name_of(b.local_id);
                    na.cmp(nb)
                });
                if sort_asc { ord.reverse() } else { ord }
            });
        }
        SearchSortColumn::Name => {
            candidates.sort_unstable_by(|a, b| {
                let na = volumes[a.vol_idx].lower_name_of(a.local_id);
                let nb = volumes[b.vol_idx].lower_name_of(b.local_id);
                let ord = na.cmp(nb);
                if sort_asc { ord } else { ord.reverse() }
            });
        }
        SearchSortColumn::Path => {
            candidates.sort_unstable_by(|a, b| {
                let mut pa = String::new();
                let mut pb = String::new();
                build_lower_full_path(&volumes[a.vol_idx], a.local_id, &mut pa);
                build_lower_full_path(&volumes[b.vol_idx], b.local_id, &mut pb);
                let ord = pa.cmp(&pb);
                if sort_asc { ord } else { ord.reverse() }
            });
        }
        SearchSortColumn::Size => {
            candidates.sort_unstable_by(|a, b| {
                let sa = volumes[a.vol_idx]
                    .meta_of(a.local_id)
                    .map_or(0, |m| m.size_bytes);
                let sb = volumes[b.vol_idx]
                    .meta_of(b.local_id)
                    .map_or(0, |m| m.size_bytes);
                let ord = sa.cmp(&sb);
                if sort_asc { ord } else { ord.reverse() }
            });
        }
        SearchSortColumn::Modified => {
            candidates.sort_unstable_by(|a, b| {
                let ma = volumes[a.vol_idx]
                    .meta_of(a.local_id)
                    .map_or(i64::MIN, |m| m.modified_epoch_secs);
                let mb = volumes[b.vol_idx]
                    .meta_of(b.local_id)
                    .map_or(i64::MIN, |m| m.modified_epoch_secs);
                let ord = ma.cmp(&mb);
                if sort_asc { ord } else { ord.reverse() }
            });
        }
    }
}

fn materialize_hits(
    volumes: &[Arc<VolumeIndex>],
    slice: &[ScoredCandidate],
    expr: &QueryExpr,
    span_opts: MatchOptions,
    needs_hydration: &mut bool,
) -> Vec<SearchHit> {
    let mut hits = Vec::with_capacity(slice.len());
    let mut parent_buf = String::with_capacity(256);
    let mut full_buf = String::with_capacity(256);
    let mut scratch = MatchScratch::default();

    for cand in slice {
        let vol = &volumes[cand.vol_idx];
        let local_id = cand.local_id;
        let eval = eval_query_expr(vol, local_id, expr, span_opts, &mut scratch);

        build_parent_path(vol, local_id, &mut parent_buf);
        build_full_path(vol, local_id, &mut full_buf);

        let is_dir = vol.is_dir(local_id);
        let meta = vol.meta_of(local_id);
        if meta.is_none() && !is_dir {
            *needs_hydration = true;
        }

        let node_id = GlobalNodeId::new(vol.volume_id, local_id).raw();
        let ext = vol.ext_table.resolve(vol.ext_ids[local_id as usize]).to_string();

        hits.push(SearchHit {
            node_id,
            name: vol.name_of(local_id).to_string(),
            parent_path: parent_buf.clone(),
            full_path: PathBuf::from(&full_buf),
            extension: ext,
            is_dir,
            is_hidden: vol.is_hidden_or_system(local_id),
            size_bytes: meta.map(|m| m.size_bytes),
            modified_epoch_secs: meta.map(|m| m.modified_epoch_secs),
            score: cand.score,
            run_count: cand.run_count,
            name_spans: eval.name_spans,
            path_spans: eval.path_spans,
        });
    }
    hits
}

#[inline]
fn is_cancelled(gen_counter: &AtomicU64, my_gen: u64, deadline: Option<Instant>) -> bool {
    if gen_counter.load(AtomicOrd::Acquire) != my_gen {
        return true;
    }
    deadline.is_some_and(|d| Instant::now() >= d)
}

fn empty_response(generation: u64, started: Instant) -> SearchResponse {
    SearchResponse {
        generation,
        hits: Vec::new(),
        total_matched: 0,
        elapsed_us: started.elapsed().as_micros() as u64,
        truncated: false,
        needs_hydration: false,
    }
}

//! Two-phase atomic batch rename with reverse-order rollback on mid-batch failure.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::model::{BatchRenameItem, BatchRenameRule, UndoRecord};

use super::cancel::{split_stem_and_ext, validate_file_name};

/// Computes non-destructive batch rename targets for previewing before applying.
#[must_use]
pub fn preview_batch_rename(paths: &[PathBuf], rule: &BatchRenameRule) -> Vec<BatchRenameItem> {
    let start = if rule.start_index == 0 { 1 } else { rule.start_index };
    paths
        .iter()
        .enumerate()
        .map(|(idx, original)| {
            let file_name = original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (stem, ext) = split_stem_and_ext(&file_name);

            let mut new_stem = if let Some(template) = rule.sequence_template.as_deref()
                && !template.is_empty()
            {
                let seq = format!("{:0width$}", start + idx, width = rule.zero_pad_width);
                template.replace("{n}", &seq).replace("{name}", stem)
            } else {
                stem.to_string()
            };

            if !rule.find.is_empty() {
                new_stem = replace_text(&new_stem, &rule.find, &rule.replace, rule.case_sensitive);
            }
            new_stem = format!("{}{new_stem}{}", rule.prefix, rule.suffix);

            let new_name = if ext.is_empty() {
                new_stem
            } else {
                format!("{new_stem}.{ext}")
            };
            let target = original
                .parent()
                .map_or_else(|| PathBuf::from(&new_name), |p| p.join(&new_name));
            let changed = target != *original;

            BatchRenameItem {
                original: original.clone(),
                target,
                new_name,
                changed,
            }
        })
        .collect()
}

/// Applies a batch rename rule atomically (two-phase staging to avoid intra-batch collisions),
/// rolling back all completed renames in reverse order if any step fails.
pub fn apply_batch_rename(
    paths: &[PathBuf],
    rule: &BatchRenameRule,
) -> io::Result<(Vec<BatchRenameItem>, UndoRecord)> {
    let plan = preview_batch_rename(paths, rule);
    let mut seen_targets = HashSet::new();
    let sources_lower: HashSet<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .collect();

    for item in &plan {
        if !item.changed {
            continue;
        }
        validate_file_name(&item.new_name)?;
        let key = item.target.to_string_lossy().to_ascii_lowercase();
        if !seen_targets.insert(key.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("batch rename collision on {}", item.new_name),
            ));
        }
        if item.target.exists() && !sources_lower.contains(&key) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("target already exists: {}", item.target.display()),
            ));
        }
    }

    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new();
    let pid = std::process::id();
    for (idx, item) in plan.iter().enumerate() {
        if !item.changed {
            continue;
        }
        let parent = item.original.parent().unwrap_or_else(|| Path::new(""));
        let tmp = parent.join(format!(".nanofiles-rename-{pid}-{idx}.tmp"));
        if let Err(err) = fs::rename(&item.original, &tmp) {
            for (orig, prev_tmp, _) in staged.into_iter().rev() {
                if let Err(rb_err) = fs::rename(&prev_tmp, &orig) {
                    eprintln!(
                        "[shell-files::batch_rename] phase-1 rollback {} -> {}: {rb_err}",
                        prev_tmp.display(),
                        orig.display()
                    );
                }
            }
            return Err(err);
        }
        staged.push((item.original.clone(), tmp, item.target.clone()));
    }

    let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(staged.len());
    for (idx, (orig, tmp, target)) in staged.iter().enumerate() {
        if let Err(err) = fs::rename(tmp, target) {
            for (prev_orig, prev_target) in pairs.into_iter().rev() {
                if let Err(rb_err) = fs::rename(&prev_target, &prev_orig) {
                    eprintln!(
                        "[shell-files::batch_rename] phase-2 rollback {} -> {}: {rb_err}",
                        prev_target.display(),
                        prev_orig.display()
                    );
                }
            }
            for (rem_orig, rem_tmp, _) in staged[idx..].iter().rev() {
                if let Err(rb_err) = fs::rename(rem_tmp, rem_orig) {
                    eprintln!(
                        "[shell-files::batch_rename] temp rollback {} -> {}: {rb_err}",
                        rem_tmp.display(),
                        rem_orig.display()
                    );
                }
            }
            return Err(err);
        }
        pairs.push((orig.clone(), target.clone()));
    }

    Ok((plan, UndoRecord::BatchRename { pairs }))
}

fn replace_text(input: &str, find: &str, replace: &str, case_sensitive: bool) -> String {
    if case_sensitive {
        return input.replace(find, replace);
    }
    let lower_input = input.to_lowercase();
    let lower_find = find.to_lowercase();
    if lower_find.is_empty() || lower_input.len() != input.len() {
        return input.replace(find, replace);
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = lower_input[cursor..].find(&lower_find) {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        out.push_str(replace);
        cursor = start + lower_find.len();
    }
    out.push_str(&input[cursor..]);
    out
}

//! Two-phase atomic batch rename with bounded ReDoS-safe regex matching, extension preservation,
//! live collision detection, and reverse-order rollback on mid-batch failure (`OP-P0-04`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::model::{BatchRenameItem, BatchRenameRule, UndoRecord};

use super::cancel::{split_stem_and_ext, validate_file_name};

const MAX_REGEX_STEPS: usize = 32_768;
const MAX_REGEX_STATES: usize = 512;

/// Validates a batch-rename regular expression pattern before applying it.
pub fn validate_batch_rename_regex(pattern: &str, case_sensitive: bool) -> Result<(), String> {
    BoundedRegex::compile(pattern, case_sensitive).map(|_| ())
}

/// Computes non-destructive batch rename targets and marks intra-batch + external collisions.
#[must_use]
pub fn preview_batch_rename(paths: &[PathBuf], rule: &BatchRenameRule) -> Vec<BatchRenameItem> {
    let start = if rule.start_index == 0 { 1 } else { rule.start_index };
    let compiled_regex = (rule.use_regex && !rule.find.is_empty())
        .then(|| BoundedRegex::compile(&rule.find, rule.case_sensitive).ok())
        .flatten();

    let mut items: Vec<BatchRenameItem> = paths
        .iter()
        .enumerate()
        .map(|(idx, original)| {
            let file_name = original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let new_name = compute_new_name(&file_name, idx, start, rule, compiled_regex.as_ref());
            let target = original.parent().map_or_else(|| PathBuf::from(&new_name), |p| p.join(&new_name));
            let changed = target != *original;
            BatchRenameItem { original: original.clone(), target, new_name, changed, collision: false }
        })
        .collect();

    mark_collisions(paths, &mut items);
    items
}

fn compute_new_name(
    file_name: &str,
    idx: usize,
    start: usize,
    rule: &BatchRenameRule,
    compiled_regex: Option<&BoundedRegex>,
) -> String {
    let (base, ext) = if rule.preserve_extension { split_stem_and_ext(file_name) } else { (file_name, "") };
    let mut updated = if let Some(template) = rule.sequence_template.as_deref()
        && !template.is_empty()
    {
        let seq = format!("{:0width$}", start + idx, width = rule.zero_pad_width);
        template.replace("{n}", &seq).replace("{name}", base)
    } else {
        base.to_string()
    };

    if !rule.find.is_empty() {
        if rule.use_regex {
            if let Some(regex) = compiled_regex {
                updated = regex.replace_all(&updated, &rule.replace);
            }
        } else {
            updated = replace_text(&updated, &rule.find, &rule.replace, rule.case_sensitive);
        }
    }
    updated = format!("{}{updated}{}", rule.prefix, rule.suffix);
    if ext.is_empty() { updated } else { format!("{updated}.{ext}") }
}

fn mark_collisions(paths: &[PathBuf], items: &mut [BatchRenameItem]) {
    let sources_lower: HashSet<String> = paths.iter().map(|p| p.to_string_lossy().to_ascii_lowercase()).collect();
    let mut target_counts: HashMap<String, usize> = HashMap::with_capacity(items.len());
    for item in items.iter() {
        *target_counts.entry(item.target.to_string_lossy().to_ascii_lowercase()).or_insert(0) += 1;
    }
    for item in items.iter_mut() {
        let key = item.target.to_string_lossy().to_ascii_lowercase();
        let intra = target_counts.get(&key).copied().unwrap_or(0) > 1;
        let external = item.changed && item.target.exists() && !sources_lower.contains(&key);
        item.collision = intra || external;
    }
}

/// Applies a batch rename rule atomically (two-phase staging + reverse rollback on error).
pub fn apply_batch_rename(paths: &[PathBuf], rule: &BatchRenameRule) -> io::Result<(Vec<BatchRenameItem>, UndoRecord)> {
    if rule.use_regex && !rule.find.is_empty() {
        validate_batch_rename_regex(&rule.find, rule.case_sensitive)
            .map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;
    }
    let plan = preview_batch_rename(paths, rule);
    let mut seen_targets = HashSet::new();
    let sources_lower: HashSet<String> = paths.iter().map(|p| p.to_string_lossy().to_ascii_lowercase()).collect();

    for item in &plan {
        if !item.changed {
            continue;
        }
        validate_file_name(&item.new_name)?;
        let key = item.target.to_string_lossy().to_ascii_lowercase();
        if !seen_targets.insert(key.clone()) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("batch rename collision on {}", item.new_name)));
        }
        if item.target.exists() && !sources_lower.contains(&key) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("target already exists: {}", item.target.display())));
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
                    eprintln!("[shell-files::batch_rename] phase-1 rollback {} -> {}: {rb_err}", prev_tmp.display(), orig.display());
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
                    eprintln!("[shell-files::batch_rename] phase-2 rollback {} -> {}: {rb_err}", prev_target.display(), prev_orig.display());
                }
            }
            for (rem_orig, rem_tmp, _) in staged[idx..].iter().rev() {
                if let Err(rb_err) = fs::rename(rem_tmp, rem_orig) {
                    eprintln!("[shell-files::batch_rename] temp rollback {} -> {}: {rb_err}", rem_tmp.display(), rem_orig.display());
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

// Bounded ReDoS-safe Thompson NFA regex engine (step budget <= 32,768).
#[derive(Clone)]
enum CharAtom { Literal(char), Range(char, char), Digit, NonDigit, Word, NonWord, Space, NonSpace }

#[derive(Clone)]
enum CharMatcher { Any, Atom(CharAtom), Class { negated: bool, atoms: Vec<CharAtom> } }

impl CharMatcher {
    fn matches(&self, ch: char, ci: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Atom(a) => atom_matches(a, ch, ci),
            Self::Class { negated, atoms } => atoms.iter().any(|a| atom_matches(a, ch, ci)) ^ *negated,
        }
    }
}

fn atom_matches(atom: &CharAtom, ch: char, case_sensitive: bool) -> bool {
    match atom {
        CharAtom::Literal(lit) => if case_sensitive { ch == *lit } else { ch.to_lowercase().eq(lit.to_lowercase()) },
        CharAtom::Range(lo, hi) => if case_sensitive { ch >= *lo && ch <= *hi } else {
            let c = ch.to_ascii_lowercase();
            c >= lo.to_ascii_lowercase() && c <= hi.to_ascii_lowercase()
        },
        CharAtom::Digit => ch.is_ascii_digit(),
        CharAtom::NonDigit => !ch.is_ascii_digit(),
        CharAtom::Word => ch.is_alphanumeric() || ch == '_',
        CharAtom::NonWord => !(ch.is_alphanumeric() || ch == '_'),
        CharAtom::Space => ch.is_whitespace(),
        CharAtom::NonSpace => !ch.is_whitespace(),
    }
}

#[derive(Clone)]
enum NfaState { Char { matcher: CharMatcher, next: usize }, Split(usize, usize), AnchorStart(usize), AnchorEnd(usize), Match }

struct Frag { start: usize, outs: Vec<usize> }
struct BoundedRegex { states: Vec<NfaState>, start: usize, case_sensitive: bool }

impl BoundedRegex {
    fn compile(pattern: &str, case_sensitive: bool) -> Result<Self, String> {
        let chars: Vec<char> = pattern.chars().collect();
        let mut parser = RegexParser { chars: &chars, pos: 0, states: Vec::new() };
        let frag = parser.parse_alt()?;
        if parser.pos != chars.len() {
            return Err(format!("unexpected token at position {}", parser.pos));
        }
        let match_state = parser.push_state(NfaState::Match)?;
        parser.patch(&frag.outs, match_state);
        Ok(Self { states: parser.states, start: frag.start, case_sensitive })
    }

    fn replace_all(&self, input: &str, replacement: &str) -> String {
        let chars: Vec<char> = input.chars().collect();
        let mut out = String::with_capacity(input.len());
        let (mut cursor, mut steps_left) = (0usize, MAX_REGEX_STEPS);
        while cursor <= chars.len() && steps_left > 0 {
            let Some((m_start, m_end)) = self.find_from(&chars, cursor, &mut steps_left) else {
                out.extend(&chars[cursor..]);
                return out;
            };
            out.extend(&chars[cursor..m_start]);
            out.push_str(replacement);
            if m_end > m_start {
                cursor = m_end;
            } else {
                if m_start < chars.len() {
                    out.push(chars[m_start]);
                }
                cursor = m_start + 1;
            }
        }
        if cursor < chars.len() {
            out.extend(&chars[cursor..]);
        }
        out
    }

    fn find_from(&self, chars: &[char], from: usize, steps_left: &mut usize) -> Option<(usize, usize)> {
        for start in from..=chars.len() {
            if *steps_left == 0 {
                return None;
            }
            if let Some(end) = self.match_longest_at(chars, start, steps_left) {
                return Some((start, end));
            }
        }
        None
    }

    fn match_longest_at(&self, chars: &[char], start: usize, steps_left: &mut usize) -> Option<usize> {
        let (mut current, mut next_set) = (Vec::new(), Vec::new());
        let mut visited = vec![false; self.states.len()];
        self.add_closure(self.start, start, chars.len(), &mut current, &mut visited, steps_left);
        let mut best = current.iter().any(|&s| matches!(self.states[s], NfaState::Match)).then_some(start);

        for (pos, &ch) in chars.iter().enumerate().skip(start) {
            if current.is_empty() || *steps_left == 0 {
                break;
            }
            next_set.clear();
            visited.fill(false);
            for &sid in &current {
                if *steps_left == 0 {
                    break;
                }
                *steps_left = steps_left.saturating_sub(1);
                if let NfaState::Char { matcher, next } = &self.states[sid]
                    && matcher.matches(ch, self.case_sensitive)
                {
                    self.add_closure(*next, pos + 1, chars.len(), &mut next_set, &mut visited, steps_left);
                }
            }
            std::mem::swap(&mut current, &mut next_set);
            if current.iter().any(|&s| matches!(self.states[s], NfaState::Match)) {
                best = Some(pos + 1);
            }
        }
        best
    }

    fn add_closure(&self, start_sid: usize, char_pos: usize, total_len: usize, out: &mut Vec<usize>, visited: &mut [bool], steps_left: &mut usize) {
        let mut stack = vec![start_sid];
        while let Some(sid) = stack.pop() {
            if *steps_left == 0 || sid >= self.states.len() || visited[sid] {
                continue;
            }
            *steps_left = steps_left.saturating_sub(1);
            visited[sid] = true;
            match self.states[sid] {
                NfaState::Split(a, b) => { stack.push(b); stack.push(a); }
                NfaState::AnchorStart(next) if char_pos == 0 => stack.push(next),
                NfaState::AnchorEnd(next) if char_pos == total_len => stack.push(next),
                NfaState::AnchorStart(_) | NfaState::AnchorEnd(_) => {}
                NfaState::Char { .. } | NfaState::Match => out.push(sid),
            }
        }
    }
}

struct RegexParser<'a> { chars: &'a [char], pos: usize, states: Vec<NfaState> }

impl RegexParser<'_> {
    fn push_state(&mut self, state: NfaState) -> Result<usize, String> {
        if self.states.len() >= MAX_REGEX_STATES {
            return Err("regex pattern exceeds complexity limit".to_string());
        }
        self.states.push(state);
        Ok(self.states.len() - 1)
    }

    fn patch(&mut self, outs: &[usize], target: usize) {
        for &sid in outs {
            match &mut self.states[sid] {
                NfaState::Char { next, .. } | NfaState::AnchorStart(next) | NfaState::AnchorEnd(next) => *next = target,
                NfaState::Split(a, b) => {
                    if *a == usize::MAX { *a = target; }
                    if *b == usize::MAX { *b = target; }
                }
                NfaState::Match => {}
            }
        }
    }

    fn parse_alt(&mut self) -> Result<Frag, String> {
        let mut left = self.parse_concat()?;
        while self.peek() == Some('|') {
            self.pos += 1;
            let right = self.parse_concat()?;
            let split = self.push_state(NfaState::Split(left.start, right.start))?;
            left.outs.extend(right.outs);
            left = Frag { start: split, outs: left.outs };
        }
        Ok(left)
    }

    fn parse_concat(&mut self) -> Result<Frag, String> {
        let mut acc: Option<Frag> = None;
        while let Some(ch) = self.peek() {
            if ch == ')' || ch == '|' {
                break;
            }
            let item = self.parse_quantified()?;
            acc = Some(match acc {
                None => item,
                Some(prev) => { self.patch(&prev.outs, item.start); Frag { start: prev.start, outs: item.outs } }
            });
        }
        match acc {
            Some(frag) => Ok(frag),
            None => {
                let eps = self.push_state(NfaState::Split(usize::MAX, usize::MAX))?;
                Ok(Frag { start: eps, outs: vec![eps] })
            }
        }
    }

    fn parse_quantified(&mut self) -> Result<Frag, String> {
        let mut frag = self.parse_atom()?;
        while let Some(q @ ('*' | '+' | '?')) = self.peek() {
            self.pos += 1;
            let split = self.push_state(NfaState::Split(frag.start, usize::MAX))?;
            frag = match q {
                '*' => { self.patch(&frag.outs, split); Frag { start: split, outs: vec![split] } }
                '+' => { self.patch(&frag.outs, split); Frag { start: frag.start, outs: vec![split] } }
                _ => { frag.outs.push(split); Frag { start: split, outs: frag.outs } }
            };
        }
        Ok(frag)
    }

    fn parse_atom(&mut self) -> Result<Frag, String> {
        let Some(ch) = self.peek() else { return Err("unexpected end of regex".to_string()); };
        match ch {
            '(' => {
                self.pos += 1;
                if self.peek() == Some('?') && self.chars.get(self.pos + 1) == Some(&':') {
                    self.pos += 2;
                }
                let inner = self.parse_alt()?;
                if self.peek() != Some(')') {
                    return Err("unclosed regex group '('".to_string());
                }
                self.pos += 1;
                Ok(inner)
            }
            '^' => { self.pos += 1; let id = self.push_state(NfaState::AnchorStart(usize::MAX))?; Ok(Frag { start: id, outs: vec![id] }) }
            '$' => { self.pos += 1; let id = self.push_state(NfaState::AnchorEnd(usize::MAX))?; Ok(Frag { start: id, outs: vec![id] }) }
            '.' => { self.pos += 1; let id = self.push_state(NfaState::Char { matcher: CharMatcher::Any, next: usize::MAX })?; Ok(Frag { start: id, outs: vec![id] }) }
            '[' => self.parse_char_class(),
            '\\' => { let atom = self.parse_escape()?; let id = self.push_state(NfaState::Char { matcher: CharMatcher::Atom(atom), next: usize::MAX })?; Ok(Frag { start: id, outs: vec![id] }) }
            '*' | '+' | '?' => Err(format!("dangling quantifier '{ch}'")),
            lit => { self.pos += 1; let id = self.push_state(NfaState::Char { matcher: CharMatcher::Atom(CharAtom::Literal(lit)), next: usize::MAX })?; Ok(Frag { start: id, outs: vec![id] }) }
        }
    }

    fn parse_char_class(&mut self) -> Result<Frag, String> {
        self.pos += 1;
        let negated = if self.peek() == Some('^') { self.pos += 1; true } else { false };
        let mut atoms = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == ']' && !atoms.is_empty() {
                self.pos += 1;
                let id = self.push_state(NfaState::Char { matcher: CharMatcher::Class { negated, atoms }, next: usize::MAX })?;
                return Ok(Frag { start: id, outs: vec![id] });
            }
            let first = if ch == '\\' { self.parse_escape()? } else { self.pos += 1; CharAtom::Literal(ch) };
            if let CharAtom::Literal(lo) = first && self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&c| c != ']') {
                self.pos += 1;
                let end_atom = if self.peek() == Some('\\') { self.parse_escape()? } else { let hi = self.chars[self.pos]; self.pos += 1; CharAtom::Literal(hi) };
                if let CharAtom::Literal(hi) = end_atom {
                    atoms.push(CharAtom::Range(lo.min(hi), lo.max(hi)));
                } else {
                    atoms.extend([first, CharAtom::Literal('-'), end_atom]);
                }
            } else {
                atoms.push(first);
            }
        }
        Err("unclosed character class '['".to_string())
    }

    fn parse_escape(&mut self) -> Result<CharAtom, String> {
        self.pos += 1;
        let Some(ch) = self.peek() else { return Err("trailing backslash in regex".to_string()); };
        self.pos += 1;
        Ok(match ch {
            'd' => CharAtom::Digit, 'D' => CharAtom::NonDigit,
            'w' => CharAtom::Word, 'W' => CharAtom::NonWord,
            's' => CharAtom::Space, 'S' => CharAtom::NonSpace,
            other => CharAtom::Literal(other),
        })
    }

    #[inline]
    fn peek(&self) -> Option<char> { self.chars.get(self.pos).copied() }
}

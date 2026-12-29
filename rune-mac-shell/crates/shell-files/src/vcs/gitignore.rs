//! Pure-Rust `.gitignore` glob rule parser and hierarchical matcher.
//!
//! Supports comments (`#`), escaped literals (`\#`, `\!`, `\ `), negation (`!`), directory-only
//! patterns (`/`), anchored patterns, double-star (`**`), single-segment wildcards (`*`, `?`),
//! and character classes (`[...]`, `[!...]`, `[a-z]`).

use std::fs;
use std::path::Path;

use crate::win_shell::is_online_only_path;

/// A single parsed `.gitignore` pattern scoped to an optional repository-relative base directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitIgnoreRule {
    pub base_dir: String,
    pub pattern: String,
    pub negated: bool,
    pub dir_only: bool,
    pub anchored: bool,
}

impl GitIgnoreRule {
    /// Parses one line of a `.gitignore` file scoped under `base_dir` (empty string for repo root).
    #[must_use]
    pub fn parse(base_dir: &str, raw_line: &str) -> Option<Self> {
        let trimmed_cr = raw_line.trim_end_matches('\r');
        let line = trim_unescaped_trailing_spaces(trimmed_cr);
        if line.is_empty() || line.starts_with('#') {
            return None;
        }

        let (negated, mut rest) = if let Some(after_bang) = line.strip_prefix('!') {
            (true, after_bang)
        } else {
            (false, line)
        };
        if rest.is_empty() {
            return None;
        }

        let dir_only = rest.ends_with('/');
        if dir_only {
            rest = rest.trim_end_matches('/');
        }
        if rest.is_empty() {
            return None;
        }

        let leading_slash = rest.starts_with('/');
        if leading_slash {
            rest = rest.trim_start_matches('/');
        }
        if rest.is_empty() {
            return None;
        }

        let anchored = leading_slash || rest.contains('/');
        let base_norm = normalize_rel_path(base_dir);

        Some(Self {
            base_dir: base_norm,
            pattern: rest.to_owned(),
            negated,
            dir_only,
            anchored,
        })
    }

    /// Evaluates whether this rule matches repository-relative `rel_path` (forward slashes).
    #[must_use]
    pub fn matches(&self, rel_path: &str, is_dir: bool) -> bool {
        if self.dir_only && !is_dir {
            return false;
        }
        let scoped = if self.base_dir.is_empty() {
            rel_path
        } else {
            let Some(after_prefix) = rel_path.strip_prefix(&self.base_dir) else {
                return false;
            };
            let Some(child) = after_prefix.strip_prefix('/') else {
                return false;
            };
            child
        };
        if scoped.is_empty() {
            return false;
        }

        if self.anchored {
            glob_match_path(&self.pattern, scoped)
        } else {
            let basename = scoped.rsplit('/').next().unwrap_or(scoped);
            glob_match_segment(&self.pattern, basename)
                || glob_match_path(&self.pattern, scoped)
        }
    }
}

/// Ordered collection of `.gitignore` rules merged across repository levels.
#[derive(Debug, Clone, Default)]
pub struct GitIgnoreMatcher {
    rules: Vec<GitIgnoreRule>,
}

impl GitIgnoreMatcher {
    /// Creates an empty matcher.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends rules parsed from `content` scoped at repository-relative `base_rel_dir`.
    pub fn add_rules_from_str(&mut self, base_rel_dir: &str, content: &str) {
        for line in content.lines() {
            if let Some(rule) = GitIgnoreRule::parse(base_rel_dir, line) {
                self.rules.push(rule);
            }
        }
    }

    /// Loads `.git/info/exclude` plus all `.gitignore` files from `repo_root` down to `dir`.
    #[must_use]
    pub fn load_for_repo_dir(repo_root: &Path, git_dir: &Path, dir: &Path) -> Self {
        let mut matcher = Self::new();
        let exclude = git_dir.join("info").join("exclude");
        if !is_online_only_path(&exclude)
            && let Ok(content) = fs::read_to_string(&exclude)
        {
            matcher.add_rules_from_str("", &content);
        }

        let mut chain = Vec::new();
        let mut cursor = dir.to_path_buf();
        loop {
            if cursor.starts_with(repo_root) {
                chain.push(cursor.clone());
            }
            if cursor == repo_root {
                break;
            }
            let Some(parent) = cursor.parent() else {
                break;
            };
            cursor = parent.to_path_buf();
        }
        chain.reverse();

        for level in chain {
            let ignore_file = level.join(".gitignore");
            if !is_online_only_path(&ignore_file)
                && let Ok(content) = fs::read_to_string(&ignore_file)
            {
                let rel = level
                    .strip_prefix(repo_root)
                    .ok()
                    .map(|p| normalize_rel_path(&p.to_string_lossy()))
                    .unwrap_or_default();
                matcher.add_rules_from_str(&rel, &content);
            }
        }
        matcher
    }

    /// Returns the number of compiled rules in this matcher.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Returns `true` when no rules have been loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Returns `true` if repository-relative `rel_path` (or any of its parent directories) is ignored.
    #[must_use]
    pub fn is_ignored(&self, rel_path: &str, is_dir: bool) -> bool {
        let norm = normalize_rel_path(rel_path);
        if norm.is_empty() {
            return false;
        }
        // Check ancestor directories first: if a parent directory is ignored, git does not descend.
        let mut prefix_end = 0usize;
        while let Some(rel_slash) = norm[prefix_end..].find('/') {
            let slash_pos = prefix_end + rel_slash;
            if self.eval_single_path(&norm[..slash_pos], true) {
                return true;
            }
            prefix_end = slash_pos + 1;
        }
        self.eval_single_path(&norm, is_dir)
    }

    fn eval_single_path(&self, norm_path: &str, is_dir: bool) -> bool {
        let mut ignored = false;
        for rule in &self.rules {
            if rule.matches(norm_path, is_dir) {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

fn trim_unescaped_trailing_spaces(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == b' ' {
        let mut backslashes = 0usize;
        let mut idx = end - 1;
        while idx > 0 && bytes[idx - 1] == b'\\' {
            backslashes += 1;
            idx -= 1;
        }
        if backslashes % 2 == 1 {
            break;
        }
        end -= 1;
    }
    &s[..end]
}

fn normalize_rel_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Path-level glob matcher supporting `**` segment wildcards without exponential backtracking.
fn glob_match_path(pattern: &str, path: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').collect();
    let path_segs: Vec<&str> = path.split('/').collect();
    let p_len = pat_segs.len();
    let s_len = path_segs.len();

    let mut dp = vec![vec![false; s_len + 1]; p_len + 1];
    dp[0][0] = true;
    for pi in 1..=p_len {
        if pat_segs[pi - 1] == "**" {
            dp[pi][0] = dp[pi - 1][0];
        }
    }
    for pi in 1..=p_len {
        let p_seg = pat_segs[pi - 1];
        for si in 1..=s_len {
            if p_seg == "**" {
                dp[pi][si] = dp[pi - 1][si] || dp[pi][si - 1];
            } else if dp[pi - 1][si - 1] && glob_match_segment(p_seg, path_segs[si - 1]) {
                dp[pi][si] = true;
            }
        }
    }
    dp[p_len][s_len]
}

#[derive(Debug, Clone)]
enum SegTok {
    Star,
    Question,
    Literal(char),
    Class { negated: bool, ranges: Vec<(char, char)> },
}

fn tokenize_segment(pattern: &str) -> Vec<SegTok> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::with_capacity(chars.len());
    let mut i = 0usize;
    while i < chars.len() {
        match chars[i] {
            '\\' if i + 1 < chars.len() => {
                tokens.push(SegTok::Literal(chars[i + 1]));
                i += 2;
            }
            '*' => {
                if !matches!(tokens.last(), Some(SegTok::Star)) {
                    tokens.push(SegTok::Star);
                }
                i += 1;
            }
            '?' => {
                tokens.push(SegTok::Question);
                i += 1;
            }
            '[' => {
                if let Some((tok, next_idx)) = parse_char_class(&chars, i) {
                    tokens.push(tok);
                    i = next_idx;
                } else {
                    tokens.push(SegTok::Literal('['));
                    i += 1;
                }
            }
            ch => {
                tokens.push(SegTok::Literal(ch));
                i += 1;
            }
        }
    }
    tokens
}

fn parse_char_class(chars: &[char], open: usize) -> Option<(SegTok, usize)> {
    let mut i = open + 1;
    if i >= chars.len() {
        return None;
    }
    let negated = matches!(chars[i], '!' | '^');
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    while i < chars.len() {
        if chars[i] == ']' && !ranges.is_empty() {
            return Some((SegTok::Class { negated, ranges }, i + 1));
        }
        let start = if chars[i] == '\\' && i + 1 < chars.len() {
            i += 1;
            chars[i]
        } else {
            chars[i]
        };
        if i + 2 < chars.len() && chars[i + 1] == '-' && chars[i + 2] != ']' {
            let end = chars[i + 2];
            ranges.push((start.min(end), start.max(end)));
            i += 3;
        } else {
            ranges.push((start, start));
            i += 1;
        }
    }
    None
}

fn token_matches_char(tok: &SegTok, ch: char) -> bool {
    match tok {
        SegTok::Star | SegTok::Question => true,
        SegTok::Literal(lit) => *lit == ch,
        SegTok::Class { negated, ranges } => {
            let in_set = ranges.iter().any(|&(lo, hi)| ch >= lo && ch <= hi);
            if *negated { !in_set } else { in_set }
        }
    }
}

/// Linear-time two-pointer glob matcher for a single path segment (no `/`).
fn glob_match_segment(pattern: &str, text: &str) -> bool {
    let tokens = tokenize_segment(pattern);
    let chars: Vec<char> = text.chars().collect();
    let (mut ti, mut ci) = (0usize, 0usize);
    let (mut star_ti, mut star_ci) = (None, 0usize);

    while ci < chars.len() {
        if ti < tokens.len() && matches!(tokens[ti], SegTok::Star) {
            star_ti = Some(ti);
            star_ci = ci;
            ti += 1;
        } else if ti < tokens.len() && token_matches_char(&tokens[ti], chars[ci]) {
            ti += 1;
            ci += 1;
        } else if let Some(s_ti) = star_ti {
            star_ci += 1;
            ci = star_ci;
            ti = s_ti + 1;
        } else {
            return false;
        }
    }
    while ti < tokens.len() && matches!(tokens[ti], SegTok::Star) {
        ti += 1;
    }
    ti == tokens.len()
}

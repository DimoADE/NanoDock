//! Zero-dependency, ReDoS-safe Thompson NFA regular expression engine with bounded step budget.
//!
//! Supports literals, `.`, `^`, `$`, `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`, `(...)`, `|`,
//! character classes `[a-z0-9_]` / `[^...]`, and escapes (`\d`, `\D`, `\w`, `\W`, `\s`, `\S`).

const MAX_NFA_STATES: usize = 2048;
const MAX_REPEAT_BOUND: usize = 64;
const DEFAULT_MAX_STEPS: usize = 65_536;

/// Compiled Thompson NFA regular expression.
#[derive(Debug, Clone)]
pub struct BoundedRegex {
    states: Vec<NfaState>,
    start: usize,
    case_insensitive: bool,
    max_steps: usize,
}

#[derive(Debug, Clone)]
enum NfaState {
    Char(CharMatcher, usize),
    AnchorStart(usize),
    AnchorEnd(usize),
    Split(usize, usize),
    Match,
}

#[derive(Debug, Clone)]
enum CharMatcher {
    Any,
    Literal(char),
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
        shorthands: Vec<Shorthand>,
    },
    Shorthand(Shorthand),
}

#[derive(Debug, Clone, Copy)]
enum Shorthand {
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

impl CharMatcher {
    fn matches(&self, ch: char, ci: bool) -> bool {
        match self {
            Self::Any => ch != '\n',
            Self::Literal(lit) => chars_eq(ch, *lit, ci),
            Self::Shorthand(s) => match_shorthand(*s, ch),
            Self::Class {
                negated,
                ranges,
                shorthands,
            } => {
                let mut hit = shorthands.iter().any(|&s| match_shorthand(s, ch));
                if !hit {
                    hit = ranges.iter().any(|&(lo, hi)| {
                        if ci {
                            let lc = lower_char(ch);
                            lc >= lower_char(lo) && lc <= lower_char(hi)
                        } else {
                            ch >= lo && ch <= hi
                        }
                    });
                }
                if *negated { !hit } else { hit }
            }
        }
    }
}

#[inline]
fn lower_char(ch: char) -> char {
    ch.to_lowercase().next().unwrap_or(ch)
}

#[inline]
fn chars_eq(a: char, b: char, ci: bool) -> bool {
    if ci {
        lower_char(a) == lower_char(b)
    } else {
        a == b
    }
}

#[inline]
fn match_shorthand(s: Shorthand, ch: char) -> bool {
    match s {
        Shorthand::Digit => ch.is_ascii_digit(),
        Shorthand::NonDigit => !ch.is_ascii_digit(),
        Shorthand::Word => ch.is_alphanumeric() || ch == '_',
        Shorthand::NonWord => !(ch.is_alphanumeric() || ch == '_'),
        Shorthand::Space => ch.is_whitespace(),
        Shorthand::NonSpace => !ch.is_whitespace(),
    }
}

#[derive(Debug, Clone)]
enum RegexAst {
    Empty,
    Matcher(CharMatcher),
    AnchorStart,
    AnchorEnd,
    Concat(Vec<RegexAst>),
    Alt(Vec<RegexAst>),
    Repeat {
        inner: Box<RegexAst>,
        min: usize,
        max: Option<usize>,
    },
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> Parser<'a> {
    fn new(pattern: &'a str) -> Self {
        Self {
            chars: pattern.chars().collect(),
            pos: 0,
            _marker: std::marker::PhantomData,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        Some(ch)
    }

    fn parse_alt(&mut self) -> Result<RegexAst, String> {
        let mut branches = vec![self.parse_concat()?];
        while self.peek() == Some('|') {
            self.next();
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap_or(RegexAst::Empty))
        } else {
            Ok(RegexAst::Alt(branches))
        }
    }

    fn parse_concat(&mut self) -> Result<RegexAst, String> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            let atom = self.parse_atom()?;
            let quantified = self.parse_quantifiers(atom)?;
            items.push(quantified);
        }
        match items.len() {
            0 => Ok(RegexAst::Empty),
            1 => Ok(items.pop().unwrap_or(RegexAst::Empty)),
            _ => Ok(RegexAst::Concat(items)),
        }
    }

    fn parse_atom(&mut self) -> Result<RegexAst, String> {
        let ch = self
            .next()
            .ok_or_else(|| "unexpected end of regex".to_string())?;
        match ch {
            '.' => Ok(RegexAst::Matcher(CharMatcher::Any)),
            '^' => Ok(RegexAst::AnchorStart),
            '$' => Ok(RegexAst::AnchorEnd),
            '(' => {
                // Support optional non-capturing `(?:...)`
                if self.peek() == Some('?') && self.chars.get(self.pos + 1) == Some(&':') {
                    self.pos += 2;
                }
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err("unclosed '(' in regex".to_string());
                }
                Ok(inner)
            }
            '[' => self.parse_class(),
            '\\' => self.parse_escape(),
            '*' | '+' | '?' => Err(format!("dangling quantifier '{ch}'")),
            lit => Ok(RegexAst::Matcher(CharMatcher::Literal(lit))),
        }
    }

    fn parse_escape(&mut self) -> Result<RegexAst, String> {
        let ch = self
            .next()
            .ok_or_else(|| "dangling backslash in regex".to_string())?;
        let matcher = match ch {
            'd' => CharMatcher::Shorthand(Shorthand::Digit),
            'D' => CharMatcher::Shorthand(Shorthand::NonDigit),
            'w' => CharMatcher::Shorthand(Shorthand::Word),
            'W' => CharMatcher::Shorthand(Shorthand::NonWord),
            's' => CharMatcher::Shorthand(Shorthand::Space),
            'S' => CharMatcher::Shorthand(Shorthand::NonSpace),
            't' => CharMatcher::Literal('\t'),
            'n' => CharMatcher::Literal('\n'),
            'r' => CharMatcher::Literal('\r'),
            other => CharMatcher::Literal(other),
        };
        Ok(RegexAst::Matcher(matcher))
    }

    fn parse_class(&mut self) -> Result<RegexAst, String> {
        let negated = if self.peek() == Some('^') {
            self.next();
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut shorthands = Vec::new();
        let mut first = true;

        while let Some(ch) = self.next() {
            if ch == ']' && !first {
                return Ok(RegexAst::Matcher(CharMatcher::Class {
                    negated,
                    ranges,
                    shorthands,
                }));
            }
            first = false;
            if ch == '\\' {
                let esc = self
                    .next()
                    .ok_or_else(|| "dangling escape in [...]".to_string())?;
                match esc {
                    'd' => shorthands.push(Shorthand::Digit),
                    'D' => shorthands.push(Shorthand::NonDigit),
                    'w' => shorthands.push(Shorthand::Word),
                    'W' => shorthands.push(Shorthand::NonWord),
                    's' => shorthands.push(Shorthand::Space),
                    'S' => shorthands.push(Shorthand::NonSpace),
                    lit => ranges.push((lit, lit)),
                }
                continue;
            }
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&c| c != ']') {
                self.next();
                let hi = self
                    .next()
                    .ok_or_else(|| "incomplete range in [...]".to_string())?;
                let (lo, hi) = if ch <= hi { (ch, hi) } else { (hi, ch) };
                ranges.push((lo, hi));
            } else {
                ranges.push((ch, ch));
            }
        }
        Err("unclosed '[' in regex".to_string())
    }

    fn parse_quantifiers(&mut self, mut atom: RegexAst) -> Result<RegexAst, String> {
        while let Some(ch) = self.peek() {
            let bounds = match ch {
                '*' => {
                    self.next();
                    (0, None)
                }
                '+' => {
                    self.next();
                    (1, None)
                }
                '?' => {
                    self.next();
                    (0, Some(1))
                }
                '{' => match self.try_parse_braced_repeat() {
                    Some(b) => b,
                    None => break,
                },
                _ => break,
            };
            // Consume optional non-greedy '?' modifier.
            if self.peek() == Some('?') {
                self.next();
            }
            atom = RegexAst::Repeat {
                inner: Box::new(atom),
                min: bounds.0,
                max: bounds.1,
            };
        }
        Ok(atom)
    }

    fn try_parse_braced_repeat(&mut self) -> Option<(usize, Option<usize>)> {
        let saved = self.pos;
        self.next()?; // '{'
        let min = self.read_usize()?;
        let max = match self.peek() {
            Some('}') => {
                self.next();
                Some(min)
            }
            Some(',') => {
                self.next();
                if self.peek() == Some('}') {
                    self.next();
                    None
                } else {
                    let hi = self.read_usize()?;
                    if self.next() != Some('}') || hi < min {
                        self.pos = saved;
                        return None;
                    }
                    Some(hi)
                }
            }
            _ => {
                self.pos = saved;
                return None;
            }
        };
        if min > MAX_REPEAT_BOUND || max.is_some_and(|m| m > MAX_REPEAT_BOUND) {
            self.pos = saved;
            return None;
        }
        Some((min, max))
    }

    fn read_usize(&mut self) -> Option<usize> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let s: String = self.chars[start..self.pos].iter().collect();
        s.parse::<usize>().ok()
    }
}

struct NfaBuilder {
    states: Vec<NfaState>,
}

impl NfaBuilder {
    fn new() -> Self {
        Self { states: Vec::new() }
    }

    fn push(&mut self, state: NfaState) -> Result<usize, String> {
        if self.states.len() >= MAX_NFA_STATES {
            return Err("regex exceeds complexity limit".to_string());
        }
        let idx = self.states.len();
        self.states.push(state);
        Ok(idx)
    }

    fn compile(&mut self, ast: &RegexAst, next: usize) -> Result<usize, String> {
        match ast {
            RegexAst::Empty => Ok(next),
            RegexAst::Matcher(m) => self.push(NfaState::Char(m.clone(), next)),
            RegexAst::AnchorStart => self.push(NfaState::AnchorStart(next)),
            RegexAst::AnchorEnd => self.push(NfaState::AnchorEnd(next)),
            RegexAst::Concat(items) => {
                let mut cur = next;
                for item in items.iter().rev() {
                    cur = self.compile(item, cur)?;
                }
                Ok(cur)
            }
            RegexAst::Alt(branches) => {
                let mut cur = self.compile(branches.last().unwrap_or(&RegexAst::Empty), next)?;
                for branch in branches.iter().rev().skip(1) {
                    let b_start = self.compile(branch, next)?;
                    cur = self.push(NfaState::Split(b_start, cur))?;
                }
                Ok(cur)
            }
            RegexAst::Repeat { inner, min, max } => {
                let mut tail = next;
                match max {
                    None => {
                        let split = self.push(NfaState::Split(0, tail))?;
                        let body = self.compile(inner, split)?;
                        self.states[split] = NfaState::Split(body, tail);
                        tail = split;
                    }
                    Some(hi) => {
                        for _ in *min..*hi {
                            let body = self.compile(inner, tail)?;
                            tail = self.push(NfaState::Split(body, tail))?;
                        }
                    }
                }
                for _ in 0..*min {
                    tail = self.compile(inner, tail)?;
                }
                Ok(tail)
            }
        }
    }
}

#[derive(Default)]
struct RegexScratch {
    cur_starts: Vec<Option<usize>>,
    next_starts: Vec<Option<usize>>,
    cur_list: Vec<usize>,
    next_list: Vec<usize>,
}

impl BoundedRegex {
    /// Compiles `pattern` into a Thompson NFA with step protection.
    pub fn compile(pattern: &str, case_insensitive: bool) -> Result<Self, String> {
        let mut parser = Parser::new(pattern);
        let ast = parser.parse_alt()?;
        if parser.pos < parser.chars.len() {
            return Err("unexpected trailing ')' in regex".to_string());
        }
        let mut builder = NfaBuilder::new();
        let match_state = builder.push(NfaState::Match)?;
        let start = builder.compile(&ast, match_state)?;
        Ok(Self {
            states: builder.states,
            start,
            case_insensitive,
            max_steps: DEFAULT_MAX_STEPS,
        })
    }

    /// Returns `true` if `text` contains any match within the step budget.
    pub fn is_match(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    /// Finds the leftmost match byte span `(start, end)` in `text` using Thompson NFA simulation.
    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        thread_local! {
            static SCRATCH: std::cell::RefCell<RegexScratch> = Default::default();
        }
        SCRATCH.with_borrow_mut(|scratch| self.find_with_scratch(text, scratch))
    }

    fn find_with_scratch(&self, text: &str, scratch: &mut RegexScratch) -> Option<(usize, usize)> {
        let RegexScratch {
            cur_starts,
            next_starts,
            cur_list,
            next_list,
        } = scratch;
        for starts in [&mut *cur_starts, &mut *next_starts] {
            starts.clear();
            starts.resize(self.states.len(), None);
        }
        cur_list.clear();
        next_list.clear();
        let mut steps = 0usize;
        let mut best: Option<(usize, usize)> = None;

        // Seed positions iteratively at each char boundary (leftmost-first).
        let mut iter = text.char_indices().peekable();
        let mut byte_pos = 0usize;
        let total_len = text.len();

        loop {
            let at_end = byte_pos == total_len;
            if best.is_none() {
                self.add_state(
                    self.start,
                    byte_pos,
                    byte_pos == 0,
                    at_end,
                    cur_starts,
                    cur_list,
                    &mut steps,
                );
            }

            // Check if Match state is currently active.
            if let Some(match_start) = cur_starts.first().and_then(|&v| v) {
                best = Some((match_start, byte_pos));
            }

            let Some((ch_pos, ch)) = iter.next() else {
                break;
            };
            let next_byte = ch_pos + ch.len_utf8();
            let next_at_end = next_byte == total_len;

            for &st in cur_list.iter() {
                steps += 1;
                if steps > self.max_steps {
                    return best;
                }
                let Some(origin) = cur_starts[st] else {
                    continue;
                };
                if let NfaState::Char(ref matcher, target) = self.states[st]
                    && matcher.matches(ch, self.case_insensitive)
                {
                    self.add_state(
                        target,
                        origin,
                        false,
                        next_at_end,
                        next_starts,
                        next_list,
                        &mut steps,
                    );
                }
            }

            for &st in cur_list.iter() {
                cur_starts[st] = None;
            }
            cur_list.clear();
            std::mem::swap(cur_starts, next_starts);
            std::mem::swap(cur_list, next_list);
            byte_pos = next_byte;

            if best.is_some() && cur_list.is_empty() {
                break;
            }
            if steps > self.max_steps {
                break;
            }
        }

        if let Some(match_start) = cur_starts.first().and_then(|&v| v) {
            best = Some((match_start, total_len));
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn add_state(
        &self,
        state: usize,
        origin: usize,
        at_start: bool,
        at_end: bool,
        starts: &mut [Option<usize>],
        list: &mut Vec<usize>,
        steps: &mut usize,
    ) {
        let mut stack = [0usize; 64];
        let mut top = 1usize;
        stack[0] = state;

        while top > 0 {
            top -= 1;
            let st = stack[top];
            *steps += 1;
            if *steps > self.max_steps {
                return;
            }
            if let Some(existing) = starts[st]
                && existing <= origin
            {
                continue;
            }
            starts[st] = Some(origin);
            match self.states[st] {
                NfaState::Split(a, b) => {
                    if top + 2 <= stack.len() {
                        stack[top] = b;
                        stack[top + 1] = a;
                        top += 2;
                    }
                }
                NfaState::AnchorStart(target) => {
                    if at_start && top < stack.len() {
                        stack[top] = target;
                        top += 1;
                    }
                }
                NfaState::AnchorEnd(target) => {
                    if at_end && top < stack.len() {
                        stack[top] = target;
                        top += 1;
                    }
                }
                NfaState::Char(_, _) | NfaState::Match => {
                    list.push(st);
                }
            }
        }
    }
}

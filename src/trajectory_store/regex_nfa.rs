use crate::common::Result;

#[derive(Clone, Debug)]
enum CharMatcher {
    Literal(char),
    Any,
    Digit,
    Word,
    Space,
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
        chars: Vec<char>,
    },
}

impl CharMatcher {
    fn matches(&self, c: char) -> bool {
        match self {
            Self::Literal(expected) => c == *expected,
            Self::Any => c != '\n',
            Self::Digit => c.is_ascii_digit(),
            Self::Word => c.is_ascii_alphanumeric() || c == '_',
            Self::Space => c.is_whitespace(),
            Self::Class {
                negated,
                ranges,
                chars,
            } => {
                let hit = chars.contains(&c) || ranges.iter().any(|(lo, hi)| c >= *lo && c <= *hi);
                if *negated { !hit } else { hit }
            }
        }
    }
}

#[derive(Clone, Debug)]
enum State {
    Match(CharMatcher, usize),
    Split(usize, usize),
    AnchorEnd(usize),
    Accept,
}

struct Frag {
    start: usize,
    outs: Vec<usize>,
}

/// Pure-Rust linear-time Thompson NFA regex engine for deterministic search benchmarks.
/// Supports literals, `.`, character classes `[...]` / `[^...]`, escapes (`\d`, `\w`, `\s`),
/// grouping `(...)`, alternation `|`, quantifiers `*` / `+` / `?`, and `^` / `$` anchors.
#[derive(Clone, Debug)]
pub struct Regex {
    states: Vec<State>,
    start: usize,
    anchored_start: bool,
    literal_anchor: Option<String>,
}

impl Regex {
    pub fn compile(pattern: &str) -> Result<Self> {
        if pattern.is_empty() || pattern.len() > 512 {
            return Err("invalid-regex-pattern");
        }
        let mut chars: Vec<char> = pattern.chars().collect();
        let mut anchored_start = false;
        if chars.first() == Some(&'^') {
            anchored_start = true;
            chars.remove(0);
        }
        let mut anchored_end = false;
        if chars.last() == Some(&'$') && !is_escaped_at(&chars, chars.len() - 1) {
            anchored_end = true;
            chars.pop();
        }

        let mut compiler = Compiler {
            chars: &chars,
            pos: 0,
            states: Vec::new(),
        };
        let mut frag = compiler.parse_alt()?;
        if compiler.pos != chars.len() {
            return Err("invalid-regex-pattern");
        }
        if anchored_end {
            let end_state = compiler.push(State::AnchorEnd(usize::MAX));
            compiler.patch(&frag.outs, end_state);
            frag.outs = vec![end_state];
        }
        let accept = compiler.push(State::Accept);
        compiler.patch(&frag.outs, accept);

        let literal_anchor = extract_literal_anchor(&chars);

        Ok(Self {
            states: compiler.states,
            start: frag.start,
            anchored_start,
            literal_anchor,
        })
    }

    /// Returns a required lowercase substring anchor if the regex unconditionally requires one.
    pub fn literal_anchor(&self) -> Option<&str> {
        self.literal_anchor.as_deref()
    }

    pub fn is_match(&self, text: &str) -> bool {
        if !self.anchored_start
            && let Some(ref anc) = self.literal_anchor
            && !contains_ascii_icase(text.as_bytes(), anc.as_bytes())
        {
            return false;
        }
        let mut current = Vec::with_capacity(self.states.len());
        let mut next = Vec::with_capacity(self.states.len());
        let mut visited = vec![0u32; self.states.len()];
        let mut epoch = 1u32;

        if self.anchored_start {
            self.add_state(self.start, &mut current, &mut visited, epoch, false);
        }

        for ch in text.chars() {
            if !self.anchored_start {
                self.add_state(self.start, &mut current, &mut visited, epoch, false);
            }
            if current
                .iter()
                .any(|&s| matches!(self.states[s], State::Accept))
            {
                return true;
            }
            epoch = epoch.wrapping_add(1);
            if epoch == 0 {
                visited.fill(0);
                epoch = 1;
            }
            next.clear();
            for &s in &current {
                if let State::Match(ref m, target) = self.states[s]
                    && m.matches(ch)
                {
                    self.add_state(target, &mut next, &mut visited, epoch, false);
                }
            }
            std::mem::swap(&mut current, &mut next);
            if current
                .iter()
                .any(|&s| matches!(self.states[s], State::Accept))
            {
                return true;
            }
            if self.anchored_start && current.is_empty() {
                return false;
            }
        }

        epoch = epoch.wrapping_add(1);
        if epoch == 0 {
            visited.fill(0);
            epoch = 1;
        }
        let snapshot = current.clone();
        current.clear();
        for s in snapshot {
            self.add_state(s, &mut current, &mut visited, epoch, true);
        }
        if !self.anchored_start || text.is_empty() {
            self.add_state(self.start, &mut current, &mut visited, epoch, true);
        }
        current
            .iter()
            .any(|&s| matches!(self.states[s], State::Accept))
    }

    fn add_state(
        &self,
        state: usize,
        out: &mut Vec<usize>,
        visited: &mut [u32],
        epoch: u32,
        at_end: bool,
    ) {
        if state == usize::MAX || visited[state] == epoch {
            return;
        }
        visited[state] = epoch;
        match self.states[state] {
            State::Split(a, b) => {
                self.add_state(a, out, visited, epoch, at_end);
                self.add_state(b, out, visited, epoch, at_end);
            }
            State::AnchorEnd(next_state) => {
                if at_end {
                    self.add_state(next_state, out, visited, epoch, at_end);
                } else {
                    out.push(state);
                }
            }
            _ => out.push(state),
        }
    }
}

fn contains_ascii_icase(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.len() < needle.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn is_escaped_at(chars: &[char], idx: usize) -> bool {
    let mut slashes = 0usize;
    let mut i = idx;
    while i > 0 {
        i -= 1;
        if chars[i] == '\\' {
            slashes += 1;
        } else {
            break;
        }
    }
    slashes % 2 == 1
}

/// Extracts a safe top-level contiguous literal token (>= 3 ASCII alphanumeric/underscore chars)
/// outside of `|` / `?` / `*` / `(...)` / `[...]` when present so trigram pre-filtering stays sound.
fn extract_literal_anchor(chars: &[char]) -> Option<String> {
    let mut depth = 0usize;
    let mut in_class = false;
    let mut has_top_alt = false;
    for (idx, &c) in chars.iter().enumerate() {
        if c == '\\' {
            continue;
        }
        if idx > 0 && chars[idx - 1] == '\\' && !is_escaped_at(chars, idx - 1) {
            continue;
        }
        if in_class {
            if c == ']' {
                in_class = false;
            }
            continue;
        }
        match c {
            '[' => in_class = true,
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => has_top_alt = true,
            _ => {}
        }
    }
    if has_top_alt {
        return None;
    }

    let mut best = String::new();
    let mut cur = String::new();
    depth = 0;
    in_class = false;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            cur.clear();
            i += 2;
            continue;
        }
        if in_class {
            if c == ']' {
                in_class = false;
            }
            cur.clear();
            i += 1;
            continue;
        }
        if c == '[' {
            in_class = true;
            cur.clear();
            i += 1;
            continue;
        }
        if c == '(' {
            depth += 1;
            cur.clear();
            i += 1;
            continue;
        }
        if c == ')' {
            depth = depth.saturating_sub(1);
            cur.clear();
            i += 1;
            continue;
        }
        if depth == 0 && (c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            // If immediately followed by `*` or `?`, that char is optional and cannot anchor.
            let next_optional = matches!(chars.get(i + 1), Some('*' | '?'));
            if next_optional {
                if cur.len() > best.len() {
                    best = cur.clone();
                }
                cur.clear();
            } else {
                cur.push(c.to_ascii_lowercase());
                if cur.len() > best.len() {
                    best = cur.clone();
                }
            }
        } else {
            if cur.len() > best.len() {
                best = cur.clone();
            }
            cur.clear();
        }
        i += 1;
    }
    if best.len() >= 3 { Some(best) } else { None }
}

struct Compiler<'a> {
    chars: &'a [char],
    pos: usize,
    states: Vec<State>,
}

impl<'a> Compiler<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn push(&mut self, state: State) -> usize {
        let idx = self.states.len();
        self.states.push(state);
        idx
    }

    fn patch(&mut self, outs: &[usize], target: usize) {
        for &idx in outs {
            match &mut self.states[idx] {
                State::Match(_, dst) | State::AnchorEnd(dst) => *dst = target,
                State::Split(a, b) => {
                    if *a == usize::MAX {
                        *a = target;
                    }
                    if *b == usize::MAX {
                        *b = target;
                    }
                }
                State::Accept => {}
            }
        }
    }

    fn parse_alt(&mut self) -> Result<Frag> {
        let mut lhs = self.parse_concat()?;
        while self.peek() == Some('|') {
            self.pos += 1;
            let rhs = self.parse_concat()?;
            let split = self.push(State::Split(lhs.start, rhs.start));
            let mut outs = lhs.outs;
            outs.extend(rhs.outs);
            lhs = Frag { start: split, outs };
        }
        Ok(lhs)
    }

    fn parse_concat(&mut self) -> Result<Frag> {
        let mut parts: Vec<Frag> = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            parts.push(self.parse_quantified()?);
        }
        if parts.is_empty() {
            let eps = self.push(State::Split(usize::MAX, usize::MAX));
            return Ok(Frag {
                start: eps,
                outs: vec![eps],
            });
        }
        let mut iter = parts.into_iter();
        let mut acc = iter.next().expect("non-empty");
        for next in iter {
            self.patch(&acc.outs, next.start);
            acc.outs = next.outs;
        }
        Ok(acc)
    }

    fn parse_quantified(&mut self) -> Result<Frag> {
        let mut frag = self.parse_atom()?;
        while let Some(q) = self.peek() {
            match q {
                '*' => {
                    self.pos += 1;
                    let split = self.push(State::Split(frag.start, usize::MAX));
                    self.patch(&frag.outs, split);
                    frag = Frag {
                        start: split,
                        outs: vec![split],
                    };
                }
                '+' => {
                    self.pos += 1;
                    let split = self.push(State::Split(frag.start, usize::MAX));
                    self.patch(&frag.outs, split);
                    frag = Frag {
                        start: frag.start,
                        outs: vec![split],
                    };
                }
                '?' => {
                    self.pos += 1;
                    let split = self.push(State::Split(frag.start, usize::MAX));
                    let mut outs = frag.outs;
                    outs.push(split);
                    frag = Frag { start: split, outs };
                }
                _ => break,
            }
        }
        Ok(frag)
    }

    fn parse_atom(&mut self) -> Result<Frag> {
        let c = self.peek().ok_or("invalid-regex-pattern")?;
        match c {
            '(' => {
                self.pos += 1;
                let inner = self.parse_alt()?;
                if self.peek() != Some(')') {
                    return Err("invalid-regex-pattern");
                }
                self.pos += 1;
                Ok(inner)
            }
            '[' => self.parse_class(),
            '.' => {
                self.pos += 1;
                let s = self.push(State::Match(CharMatcher::Any, usize::MAX));
                Ok(Frag {
                    start: s,
                    outs: vec![s],
                })
            }
            '\\' => {
                self.pos += 1;
                let esc = self.peek().ok_or("invalid-regex-pattern")?;
                self.pos += 1;
                let matcher = match esc {
                    'd' => CharMatcher::Digit,
                    'w' => CharMatcher::Word,
                    's' => CharMatcher::Space,
                    other => CharMatcher::Literal(other),
                };
                let s = self.push(State::Match(matcher, usize::MAX));
                Ok(Frag {
                    start: s,
                    outs: vec![s],
                })
            }
            '*' | '+' | '?' | '|' | ')' | ']' => Err("invalid-regex-pattern"),
            other => {
                self.pos += 1;
                let s = self.push(State::Match(CharMatcher::Literal(other), usize::MAX));
                Ok(Frag {
                    start: s,
                    outs: vec![s],
                })
            }
        }
    }

    fn parse_class(&mut self) -> Result<Frag> {
        self.pos += 1; // consume '['
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut chars = Vec::new();
        let mut first = true;
        while let Some(c) = self.peek() {
            if c == ']' && !first {
                self.pos += 1;
                let s = self.push(State::Match(
                    CharMatcher::Class {
                        negated,
                        ranges,
                        chars,
                    },
                    usize::MAX,
                ));
                return Ok(Frag {
                    start: s,
                    outs: vec![s],
                });
            }
            first = false;
            let item = if c == '\\' {
                self.pos += 1;
                let esc = self.peek().ok_or("invalid-regex-pattern")?;
                self.pos += 1;
                esc
            } else {
                self.pos += 1;
                c
            };
            if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&n| n != ']') {
                self.pos += 1; // consume '-'
                let end_ch = if self.peek() == Some('\\') {
                    self.pos += 1;
                    let esc = self.peek().ok_or("invalid-regex-pattern")?;
                    self.pos += 1;
                    esc
                } else {
                    let ch = self.peek().ok_or("invalid-regex-pattern")?;
                    self.pos += 1;
                    ch
                };
                if item > end_ch {
                    return Err("invalid-regex-pattern");
                }
                ranges.push((item, end_ch));
            } else {
                chars.push(item);
            }
        }
        Err("invalid-regex-pattern")
    }
}

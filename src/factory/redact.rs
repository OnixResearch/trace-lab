use serde_json::{Map, Value, json};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedactionCounts {
    pub path_redactions: u64,
    pub secret_redactions: u64,
    pub pii_redactions: u64,
}

impl RedactionCounts {
    pub fn total(&self) -> u64 {
        self.path_redactions + self.secret_redactions + self.pii_redactions
    }

    pub fn merge(&mut self, other: &Self) {
        self.path_redactions += other.path_redactions;
        self.secret_redactions += other.secret_redactions;
        self.pii_redactions += other.pii_redactions;
    }

    pub fn to_json(&self) -> Value {
        json!({
            "path_redactions": self.path_redactions,
            "secret_redactions": self.secret_redactions,
            "pii_redactions": self.pii_redactions,
            "total_redactions": self.total(),
        })
    }
}

/// Recursively redacts host home paths (`/home/...`, `/Users/...`), secret tokens
/// (`sk-...`, `ghp_...`, `gho_...`, `github_pat_...`, `AKIA...`, `Bearer ...`), and
/// email addresses inside a JSON trace body without altering structural keys.
// r[impl tracelab.factory-health-capture.redaction-roundtrip]
pub fn redact_json_value(value: &Value, counts: &mut RedactionCounts) -> Value {
    match value {
        Value::String(s) => Value::String(redact_text(s, counts)),
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| redact_json_value(v, counts)).collect())
        }
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k.clone(), redact_json_value(v, counts));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn redact_text(input: &str, counts: &mut RedactionCounts) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;

    while i < bytes.len() {
        // 1. Host home paths: /home/... or /Users/...
        if let Some(end) = match_home_path(input, i) {
            out.push_str("<REDACTED_PATH>");
            counts.path_redactions += 1;
            i = end;
            continue;
        }

        // 2. Bearer <token>
        if let Some(end) = match_bearer_secret(input, i) {
            out.push_str("Bearer <REDACTED_SECRET>");
            counts.secret_redactions += 1;
            i = end;
            continue;
        }

        // 3. Prefixed API / VCS / Cloud keys
        if let Some(end) = match_prefixed_secret(input, i) {
            out.push_str("<REDACTED_SECRET>");
            counts.secret_redactions += 1;
            i = end;
            continue;
        }

        // 4. Email addresses (PII)
        if let Some(end) = match_email(input, i) {
            out.push_str("<REDACTED_EMAIL>");
            counts.pii_redactions += 1;
            i = end;
            continue;
        }

        // Advance one UTF-8 character safely
        let ch = input[i..].chars().next().expect("valid utf-8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

pub fn contains_unredacted_sensitive(text: &str) -> bool {
    if text.contains("/home/") || text.contains("/Users/") {
        return true;
    }
    let mut counts = RedactionCounts::default();
    let _ = redact_text(text, &mut counts);
    counts.total() > 0
}

fn is_path_terminator(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'"' | b'\'' | b'`' | b',' | b';' | b')' | b']' | b'}' | b'>' | b'<'
        )
}

fn match_home_path(s: &str, start: usize) -> Option<usize> {
    let rest = &s[start..];
    let prefix_len = if rest.starts_with("/home/") {
        6
    } else if rest.starts_with("/Users/") {
        7
    } else {
        return None;
    };
    let bytes = s.as_bytes();
    let mut end = start + prefix_len;
    while end < bytes.len() && !is_path_terminator(bytes[end]) {
        end += 1;
    }
    Some(end)
}

fn is_token_boundary_before(s: &str, start: usize) -> bool {
    if start == 0 {
        return true;
    }
    let prev = s.as_bytes()[start - 1];
    !(prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-')
}

fn is_secret_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
}

fn match_bearer_secret(s: &str, start: usize) -> Option<usize> {
    if !is_token_boundary_before(s, start) {
        return None;
    }
    let rest = &s[start..];
    if !rest.starts_with("Bearer ") {
        return None;
    }
    let token_start = start + 7;
    if s[token_start..].starts_with("<REDACTED_SECRET>") {
        return None;
    }
    let bytes = s.as_bytes();
    let mut end = token_start;
    while end < bytes.len()
        && (bytes[end].is_ascii_alphanumeric()
            || matches!(bytes[end], b'.' | b'_' | b'-' | b'+' | b'/' | b'='))
    {
        end += 1;
    }
    if end - token_start >= 8 {
        Some(end)
    } else {
        None
    }
}

fn match_prefixed_secret(s: &str, start: usize) -> Option<usize> {
    if !is_token_boundary_before(s, start) {
        return None;
    }
    let rest = &s[start..];
    let bytes = s.as_bytes();

    // AWS Access Key ID: AKIA + 16 uppercase alphanumeric
    if rest.starts_with("AKIA") && start + 20 <= bytes.len() {
        let tail = &bytes[start + 4..start + 20];
        if tail
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            let after_ok = start + 20 == bytes.len() || !is_secret_char(bytes[start + 20]);
            if after_ok {
                return Some(start + 20);
            }
        }
    }

    let prefixes: &[(&str, usize)] = &[("sk-", 8), ("ghp_", 10), ("gho_", 10), ("github_pat_", 10)];
    for &(prefix, min_tail) in prefixes {
        if rest.starts_with(prefix) {
            let mut end = start + prefix.len();
            while end < bytes.len() && is_secret_char(bytes[end]) {
                end += 1;
            }
            if end - (start + prefix.len()) >= min_tail {
                return Some(end);
            }
        }
    }
    None
}

fn is_email_local_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')
}

fn match_email(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if start > 0 && is_email_local_char(bytes[start - 1]) {
        return None;
    }
    if !bytes[start].is_ascii_alphanumeric() {
        return None;
    }
    let mut i = start;
    while i < bytes.len() && is_email_local_char(bytes[i]) {
        i += 1;
    }
    let local_len = i - start;
    if local_len == 0 || i >= bytes.len() || bytes[i] != b'@' {
        return None;
    }
    let domain_start = i + 1;
    let mut j = domain_start;
    while j < bytes.len() && is_email_domain_char(bytes[j]) {
        j += 1;
    }
    // Trim trailing punctuation dots
    while j > domain_start && bytes[j - 1] == b'.' {
        j -= 1;
    }
    let domain = &s[domain_start..j];
    let dot_pos = domain.rfind('.')?;
    let host = &domain[..dot_pos];
    let tld = &domain[dot_pos + 1..];
    if host.is_empty()
        || host.starts_with('.')
        || host.starts_with('-')
        || tld.len() < 2
        || tld.len() > 12
        || !tld.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    Some(j)
}

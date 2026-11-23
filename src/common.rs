use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

pub const MAX_JSON_DEPTH: usize = 16;
pub const COMPRESSION_ALGO_ID: &str = "pure-rust-lz77-window4096-v1";

pub type Issue = &'static str;
pub type Result<T, E = Issue> = std::result::Result<T, E>;

/// Scans an RFC-8259 JSON payload before `serde_json::from_slice::<Value>` to reject
/// duplicate object keys (including unicode-escaped equivalents), excessive nesting
/// depth, trailing tokens, and (when `reject_home_paths` is true) `/home/` path leaks
/// in any decoded string.
pub fn validate_json_strict(bytes: &[u8], reject_home_paths: bool) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| "input-json-syntax")?;
    let mut scanner = JsonScanner {
        src: text,
        bytes: text.as_bytes(),
        pos: 0,
        reject_home_paths,
    };
    scanner.scan_value(0)?;
    scanner.skip_ws();
    if scanner.pos != scanner.bytes.len() {
        return Err("input-json-syntax");
    }
    Ok(())
}

struct JsonScanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    reject_home_paths: bool,
}

impl<'a> JsonScanner<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn scan_value(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_JSON_DEPTH {
            return Err("input-json-depth");
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.scan_object(depth + 1),
            Some(b'[') => self.scan_array(depth + 1),
            Some(b'"') => {
                self.scan_string()?;
                Ok(())
            }
            Some(b't') => self.expect_literal(b"true"),
            Some(b'f') => self.expect_literal(b"false"),
            Some(b'n') => self.expect_literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.scan_number(),
            _ => Err("input-json-syntax"),
        }
    }

    fn scan_object(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_JSON_DEPTH {
            return Err("input-json-depth");
        }
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(());
        }
        let mut keys = BTreeSet::new();
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err("input-json-syntax");
            }
            let key = self.scan_string()?;
            if !keys.insert(key) {
                return Err("duplicate-json-key");
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("input-json-syntax");
            }
            self.pos += 1;
            self.scan_value(depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err("input-json-syntax"),
            }
        }
    }

    fn scan_array(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_JSON_DEPTH {
            return Err("input-json-depth");
        }
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.scan_value(depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err("input-json-syntax"),
            }
        }
    }

    fn scan_string(&mut self) -> Result<String> {
        let start = self.pos;
        if self.peek() != Some(b'"') {
            return Err("input-json-syntax");
        }
        self.pos += 1;
        let mut escaped = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            if escaped {
                escaped = false;
                continue;
            }
            match b {
                b'\\' => escaped = true,
                b'"' => {
                    let raw = &self.src[start..self.pos];
                    let decoded =
                        serde_json::from_str::<String>(raw).map_err(|_| "input-json-syntax")?;
                    if self.reject_home_paths && decoded.contains("/home/") {
                        return Err("host-path-leak");
                    }
                    return Ok(decoded);
                }
                0x00..=0x1f => return Err("input-json-syntax"),
                _ => {}
            }
        }
        Err("input-json-syntax")
    }

    fn scan_number(&mut self) -> Result<()> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("input-json-syntax"),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("input-json-syntax");
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("input-json-syntax");
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.pos == start {
            return Err("input-json-syntax");
        }
        Ok(())
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<()> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err("input-json-syntax")
        }
    }
}

pub fn require_object(v: &Value) -> Result<&Map<String, Value>> {
    v.as_object().ok_or("input-type-mismatch")
}

pub fn reject_unknown_keys(map: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for k in map.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err("unknown-field");
        }
    }
    Ok(())
}

pub fn require_str(map: &Map<String, Value>, key: &str) -> Result<String> {
    let s = map
        .get(key)
        .and_then(Value::as_str)
        .ok_or("missing-or-invalid-field")?;
    if s.is_empty() {
        return Err("empty-string-field");
    }
    Ok(s.to_owned())
}

pub fn optional_str(map: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        _ => Err("missing-or-invalid-field"),
    }
}

pub fn require_bool(map: &Map<String, Value>, key: &str) -> Result<bool> {
    map.get(key)
        .and_then(Value::as_bool)
        .ok_or("missing-or-invalid-field")
}

pub fn require_u64(map: &Map<String, Value>, key: &str) -> Result<u64> {
    map.get(key)
        .and_then(Value::as_u64)
        .ok_or("missing-or-invalid-field")
}

pub fn require_i64(map: &Map<String, Value>, key: &str) -> Result<i64> {
    map.get(key)
        .and_then(Value::as_i64)
        .ok_or("missing-or-invalid-field")
}

pub fn optional_u64(map: &Map<String, Value>, key: &str) -> Result<Option<u64>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or("missing-or-invalid-field"),
    }
}

pub fn require_array<'a>(map: &'a Map<String, Value>, key: &str) -> Result<&'a [Value]> {
    map.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or("missing-or-invalid-field")
}

pub fn require_string_list(map: &Map<String, Value>, key: &str) -> Result<Vec<String>> {
    let arr = require_array(map, key)?;
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        let s = v.as_str().ok_or("missing-or-invalid-field")?;
        if s.is_empty() {
            return Err("empty-string-field");
        }
        out.push(s.to_owned());
    }
    Ok(out)
}

pub fn reject_metadata_home_leak(value: &str) -> Result<()> {
    if value.contains("/home/") {
        return Err("host-path-leak");
    }
    Ok(())
}

pub fn assert_no_home_leak(bytes: &[u8]) -> Result<()> {
    if std::str::from_utf8(bytes).is_ok_and(|s| s.contains("/home/")) {
        return Err("output-home-path-leak");
    }
    Ok(())
}

/// Deterministic summary statistics over non-negative integer samples.
#[derive(Clone, Debug, PartialEq)]
pub struct U64Stats {
    pub count: u64,
    pub min: u64,
    pub median: f64,
    pub mean: f64,
    pub p95: u64,
    pub max: u64,
}

impl U64Stats {
    pub fn compute(samples: &[u64]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let n = sorted.len();
        let min = sorted[0];
        let max = sorted[n - 1];
        let sum: u128 = sorted.iter().map(|&x| u128::from(x)).sum();
        let mean_scaled = (sum * 100 + (n as u128 / 2)) / (n as u128);
        let mean = (mean_scaled as f64) / 100.0;
        let median = if n % 2 == 1 {
            sorted[n / 2] as f64
        } else {
            let a = u128::from(sorted[n / 2 - 1]);
            let b = u128::from(sorted[n / 2]);
            let med_scaled = ((a + b) * 50) as u64;
            (med_scaled as f64) / 100.0
        };
        let p95_idx = (n * 95).div_ceil(100).saturating_sub(1).min(n - 1);
        let p95 = sorted[p95_idx];
        Some(Self {
            count: n as u64,
            min,
            median,
            mean,
            p95,
            max,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "count": self.count,
            "min": self.min,
            "median": self.median,
            "mean": self.mean,
            "p95": self.p95,
            "max": self.max,
        })
    }
}

/// Rounds `numerator / denominator` to 4 decimal places using exact integer arithmetic.
pub fn ratio_round4(numerator: u64, denominator: u64) -> f64 {
    if denominator == 0 {
        return 0.0;
    }
    let num = u128::from(numerator);
    let den = u128::from(denominator);
    let scaled = ((num * 10_000) + (den / 2)) / den;
    (scaled as f64) / 10_000.0
}

/// Deterministic, lossless pure-Rust LZ77 compressor (window = 4096 bytes, min match = 4,
/// max match = 255) for reproducible compressed-size measurements without external crates.
/// Stream format:
/// - `0x00 <len:1..=255> <literal bytes...>`
/// - `0x01 <dist_lo:u8> <dist_hi:u8> <len:4..=255>`
pub fn compress_lz77(input: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 4096;
    const MIN_MATCH: usize = 4;
    const MAX_MATCH: usize = 255;

    let mut out = Vec::with_capacity(input.len());
    let mut literals: Vec<u8> = Vec::new();
    let mut pos = 0usize;

    let flush_literals = |lits: &mut Vec<u8>, dst: &mut Vec<u8>| {
        let mut idx = 0;
        while idx < lits.len() {
            let chunk = (lits.len() - idx).min(255);
            dst.push(0x00);
            dst.push(chunk as u8);
            dst.extend_from_slice(&lits[idx..idx + chunk]);
            idx += chunk;
        }
        lits.clear();
    };

    while pos < input.len() {
        let win_start = pos.saturating_sub(WINDOW);
        let max_len = (input.len() - pos).min(MAX_MATCH);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if max_len >= MIN_MATCH {
            let mut candidate = pos;
            while candidate > win_start {
                candidate -= 1;
                if input[candidate] != input[pos] {
                    continue;
                }
                let mut len = 1usize;
                while len < max_len && input[candidate + len] == input[pos + len] {
                    len += 1;
                }
                if len >= MIN_MATCH && len > best_len {
                    best_len = len;
                    best_dist = pos - candidate;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= MIN_MATCH {
            flush_literals(&mut literals, &mut out);
            out.push(0x01);
            let dist = best_dist as u16;
            out.push((dist & 0xff) as u8);
            out.push((dist >> 8) as u8);
            out.push(best_len as u8);
            pos += best_len;
        } else {
            literals.push(input[pos]);
            pos += 1;
        }
    }

    flush_literals(&mut literals, &mut out);
    out
}

pub fn decompress_lz77(compressed: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < compressed.len() {
        match compressed[i] {
            0x00 => {
                i += 1;
                let len = *compressed.get(i).ok_or("corrupt-compressed-stream")? as usize;
                i += 1;
                let end = i.checked_add(len).ok_or("corrupt-compressed-stream")?;
                let slice = compressed.get(i..end).ok_or("corrupt-compressed-stream")?;
                out.extend_from_slice(slice);
                i = end;
            }
            0x01 => {
                i += 1;
                let lo = *compressed.get(i).ok_or("corrupt-compressed-stream")? as u16;
                let hi = *compressed.get(i + 1).ok_or("corrupt-compressed-stream")? as u16;
                let len = *compressed.get(i + 2).ok_or("corrupt-compressed-stream")? as usize;
                i += 3;
                let dist = ((hi << 8) | lo) as usize;
                if dist == 0 || dist > out.len() {
                    return Err("corrupt-compressed-stream");
                }
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            }
            _ => return Err("corrupt-compressed-stream"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lz77_roundtrips_repetitive_json_losslessly() {
        let mut payload = Vec::new();
        for i in 0..32 {
            payload.extend_from_slice(
                format!(
                    "{{\"role\":\"assistant\",\"content\":\"step {i}: repeated tool output for quorum read verification\"}}\n"
                )
                .as_bytes(),
            );
        }
        let compressed = compress_lz77(&payload);
        assert!(
            compressed.len() < payload.len(),
            "repetitive payload should compress"
        );
        let decompressed = decompress_lz77(&compressed).expect("decompress");
        assert_eq!(decompressed, payload);
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use serde_json::{Value, json};

use crate::common::{COMPRESSION_ALGO_ID, Result, U64Stats, decompress_lz77, ratio_round4};
use crate::trajectory_store::regex_nfa::Regex;
use crate::trajectory_store::sha256::sha256_hex;
use crate::trajectory_store::types::{
    GeneratorSpec, QueryKind, TrajectoryBenchmarkBundle, TrajectoryMessage, TrajectoryQuerySpec,
    TrajectoryStoreConfig, TrajectoryTurnInput, WorkloadSpec,
};

pub const TRAJECTORY_REPORT_SCHEMA: &str = "trace-lab.trajectory-store-benchmark-report.v1";
pub const TRAJECTORY_MANIFEST_SCHEMA: &str = "trace-lab.trajectory-store-manifest.v1";
pub const TRAJECTORY_TIMING_SCHEMA: &str = "trace-lab.trajectory-store-timing.v1";

#[derive(Clone, Debug)]
pub struct StoredNode {
    pub node_id: String,
    pub sha256: String,
    pub msg: TrajectoryMessage,
    pub canonical_bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct TrajectoryCallRecord {
    pub call_id: String,
    pub run_id: String,
    pub turn_index: u64,
    pub branch_id: String,
    pub parent_call_id: Option<String>,
    pub operation: String,
    pub model: String,
    pub tool_name: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub delta_node_ids: Vec<String>,
    pub response_node_id: String,
}

#[derive(Clone, Debug)]
pub struct TrajectoryStore {
    pub nodes: BTreeMap<String, StoredNode>,
    pub node_slot_ids: Vec<String>,
    pub calls: BTreeMap<String, TrajectoryCallRecord>,
    pub call_order: Vec<String>,
    pub children: BTreeMap<String, Vec<String>>,
    pub node_origin_calls: BTreeMap<String, BTreeSet<String>>,
    pub token_index: BTreeMap<String, Vec<u32>>,
    pub trigram_index: BTreeMap<String, Vec<u32>>,
    pub total_messages_ingested: u64,
    pub dedup_hits: u64,
    pub links_written: u64,
    pub index_postings_built: u64,
}

impl TrajectoryStore {
    pub fn ingest(turns: &[TrajectoryTurnInput]) -> Self {
        let mut nodes: BTreeMap<String, StoredNode> = BTreeMap::new();
        let mut calls: BTreeMap<String, TrajectoryCallRecord> = BTreeMap::new();
        let mut call_order: Vec<String> = Vec::with_capacity(turns.len());
        let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut node_origin_calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut total_messages_ingested = 0u64;
        let mut dedup_hits = 0u64;
        let mut links_written = 0u64;

        let mut intern_node = |msg: &TrajectoryMessage, call_id: &str| -> String {
            total_messages_ingested += 1;
            let canonical_bytes = canonical_message_bytes(msg);
            let node_id = format!("blake3:{}", blake3::hash(&canonical_bytes).to_hex());
            if nodes.contains_key(&node_id) {
                dedup_hits += 1;
            } else {
                let sha256 = sha256_hex(&canonical_bytes);
                nodes.insert(
                    node_id.clone(),
                    StoredNode {
                        node_id: node_id.clone(),
                        sha256,
                        msg: msg.clone(),
                        canonical_bytes,
                    },
                );
            }
            node_origin_calls
                .entry(node_id.clone())
                .or_default()
                .insert(call_id.to_owned());
            node_id
        };

        for turn in turns {
            let call_id = format_call_id(&turn.run_id, turn.turn_index);
            let parent_call_id = turn
                .parent_turn_index
                .map(|p| format_call_id(&turn.run_id, p));
            if let Some(ref parent) = parent_call_id {
                children
                    .entry(parent.clone())
                    .or_default()
                    .push(call_id.clone());
                links_written += 1;
            }
            let mut delta_node_ids = Vec::with_capacity(turn.new_messages.len());
            for msg in &turn.new_messages {
                delta_node_ids.push(intern_node(msg, &call_id));
                links_written += 1;
            }
            let response_node_id = intern_node(&turn.response_message, &call_id);
            links_written += 1;

            calls.insert(
                call_id.clone(),
                TrajectoryCallRecord {
                    call_id: call_id.clone(),
                    run_id: turn.run_id.clone(),
                    turn_index: turn.turn_index,
                    branch_id: turn.branch_id.clone(),
                    parent_call_id,
                    operation: turn.operation.clone(),
                    model: turn.model.clone(),
                    tool_name: turn.tool_name.clone(),
                    input_tokens: turn.input_tokens,
                    output_tokens: turn.output_tokens,
                    delta_node_ids,
                    response_node_id,
                },
            );
            call_order.push(call_id);
        }

        // Build deterministic compact inverted token + trigram indices using u32 node slots.
        let mut node_slot_ids: Vec<String> = Vec::with_capacity(nodes.len());
        let mut token_sets: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
        let mut trigram_sets: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
        for (slot_idx, (node_id, node)) in nodes.iter().enumerate() {
            let slot = slot_idx as u32;
            node_slot_ids.push(node_id.clone());
            let searchable = node_searchable_text(&node.msg);
            for tok in tokenize_ascii(&searchable) {
                token_sets.entry(tok).or_default().insert(slot);
            }
            let lower = searchable.to_ascii_lowercase();
            let bytes = lower.as_bytes();
            if bytes.len() >= 3 {
                for w in bytes.windows(3) {
                    if let Ok(tri) = std::str::from_utf8(w) {
                        trigram_sets.entry(tri.to_owned()).or_default().insert(slot);
                    }
                }
            }
        }

        let mut index_postings_built = 0u64;
        let mut token_index = BTreeMap::new();
        for (k, v) in token_sets {
            let vec: Vec<u32> = v.into_iter().collect();
            index_postings_built += vec.len() as u64;
            token_index.insert(k, vec);
        }
        let mut trigram_index = BTreeMap::new();
        for (k, v) in trigram_sets {
            let vec: Vec<u32> = v.into_iter().collect();
            index_postings_built += vec.len() as u64;
            trigram_index.insert(k, vec);
        }

        Self {
            nodes,
            node_slot_ids,
            calls,
            call_order,
            children,
            node_origin_calls,
            token_index,
            trigram_index,
            total_messages_ingested,
            dedup_hits,
            links_written,
            index_postings_built,
        }
    }

    pub fn verify_all_nodes_sha256(&self) -> Result<()> {
        for node in self.nodes.values() {
            let actual_canonical = canonical_message_bytes(&node.msg);
            if actual_canonical != node.canonical_bytes
                || sha256_hex(&actual_canonical) != node.sha256
            {
                return Err("corrupted-node-digest");
            }
        }
        Ok(())
    }

    pub fn clone_for_reconstruction(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            node_slot_ids: Vec::new(),
            calls: self.calls.clone(),
            call_order: self.call_order.clone(),
            children: BTreeMap::new(),
            node_origin_calls: BTreeMap::new(),
            token_index: BTreeMap::new(),
            trigram_index: BTreeMap::new(),
            total_messages_ingested: self.total_messages_ingested,
            dedup_hits: self.dedup_hits,
            links_written: self.links_written,
            index_postings_built: 0,
        }
    }

    pub fn reconstruct_prompt_bytes(&self, call_id: &str) -> Result<Vec<u8>> {
        let mut chain: Vec<&TrajectoryCallRecord> = Vec::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut cursor = Some(call_id);
        while let Some(cid) = cursor {
            if !seen.insert(cid) {
                return Err("cycle-in-call-lineage");
            }
            let rec = self.calls.get(cid).ok_or("dangling-parent-call")?;
            chain.push(rec);
            cursor = rec.parent_call_id.as_deref();
        }
        chain.reverse();

        let mut out = Vec::with_capacity(chain.len() * 512);
        out.push(b'[');
        let mut first = true;
        for (idx, rec) in chain.iter().enumerate() {
            let is_target = idx + 1 == chain.len();
            for node_id in &rec.delta_node_ids {
                let msg_bytes = self.load_verified_node_bytes(node_id)?;
                if !first {
                    out.push(b',');
                }
                first = false;
                out.extend_from_slice(msg_bytes);
            }
            if !is_target {
                let resp_bytes = self.load_verified_node_bytes(&rec.response_node_id)?;
                if !first {
                    out.push(b',');
                }
                first = false;
                out.extend_from_slice(resp_bytes);
            }
        }
        out.push(b']');
        Ok(out)
    }

    fn load_verified_node_bytes(&self, node_id: &str) -> Result<&[u8]> {
        let node = self.nodes.get(node_id).ok_or("dangling-node-reference")?;
        let actual_canonical = canonical_message_bytes(&node.msg);
        let actual_id = format!("blake3:{}", blake3::hash(&actual_canonical).to_hex());
        if actual_id != node.node_id || actual_canonical != node.canonical_bytes {
            return Err("corrupted-node-digest");
        }
        Ok(&node.canonical_bytes)
    }

    pub fn serialize_data_bytes(&self) -> Vec<u8> {
        let mut node_map = serde_json::Map::with_capacity(self.nodes.len());
        for (id, node) in &self.nodes {
            node_map.insert(
                id.clone(),
                json!({
                    "role": node.msg.role,
                    "kind": node.msg.kind,
                    "content": node.msg.content,
                }),
            );
        }
        let call_list: Vec<Value> = self
            .call_order
            .iter()
            .filter_map(|cid| self.calls.get(cid))
            .map(|c| {
                json!({
                    "call_id": c.call_id,
                    "run_id": c.run_id,
                    "turn_index": c.turn_index,
                    "branch_id": c.branch_id,
                    "parent_call_id": c.parent_call_id,
                    "operation": c.operation,
                    "model": c.model,
                    "tool_name": c.tool_name,
                    "input_tokens": c.input_tokens,
                    "output_tokens": c.output_tokens,
                    "delta_node_ids": c.delta_node_ids,
                    "response_node_id": c.response_node_id,
                })
            })
            .collect();
        serde_json::to_vec(&json!({
            "nodes": node_map,
            "calls": call_list,
        }))
        .unwrap_or_default()
    }

    pub fn serialize_index_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "node_slot_ids": self.node_slot_ids,
            "token_index": self.token_index,
            "trigram_index": self.trigram_index,
            "node_origin_calls": self.node_origin_calls,
            "children": self.children,
        }))
        .unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub struct QueryEvalResult {
    pub query_id: String,
    pub kind: &'static str,
    pub pattern: String,
    pub origin_hit_count: u64,
    pub context_hit_count: u64,
    pub origin_hit_set_parity: bool,
    pub context_hit_set_parity: bool,
    pub otel_bytes_scanned: u64,
    pub jsonl_bytes_scanned: u64,
    pub trajectory_store_bytes_scanned: u64,
    pub otel_ops_scanned: u64,
    pub jsonl_ops_scanned: u64,
    pub trajectory_store_ops_scanned: u64,
    pub scan_ratio_otel_over_trajectory_store: f64,
    pub scan_ratio_jsonl_over_trajectory_store: f64,
}

impl QueryEvalResult {
    pub fn to_json(&self) -> Value {
        json!({
            "query_id": self.query_id,
            "kind": self.kind,
            "pattern": self.pattern,
            "origin_hit_count": self.origin_hit_count,
            "context_hit_count": self.context_hit_count,
            "origin_hit_set_parity": self.origin_hit_set_parity,
            "context_hit_set_parity": self.context_hit_set_parity,
            "otel_bytes_scanned": self.otel_bytes_scanned,
            "jsonl_bytes_scanned": self.jsonl_bytes_scanned,
            "trajectory_store_bytes_scanned": self.trajectory_store_bytes_scanned,
            "otel_ops_scanned": self.otel_ops_scanned,
            "jsonl_ops_scanned": self.jsonl_ops_scanned,
            "trajectory_store_ops_scanned": self.trajectory_store_ops_scanned,
            "scan_ratio_otel_over_trajectory_store": self.scan_ratio_otel_over_trajectory_store,
            "scan_ratio_jsonl_over_trajectory_store": self.scan_ratio_jsonl_over_trajectory_store,
        })
    }
}

#[derive(Clone, Debug)]
pub struct QueryTimingRow {
    pub query_id: String,
    pub otel_latency_us: u64,
    pub jsonl_latency_us: u64,
    pub trajectory_store_latency_us: u64,
}

impl QueryTimingRow {
    pub fn to_json(&self) -> Value {
        json!({
            "query_id": self.query_id,
            "otel_latency_us": self.otel_latency_us,
            "jsonl_latency_us": self.jsonl_latency_us,
            "trajectory_store_latency_us": self.trajectory_store_latency_us,
        })
    }
}

#[derive(Clone, Debug)]
pub struct NegativeControlResult {
    pub control_id: &'static str,
    pub passed: bool,
    pub expected_outcome: &'static str,
    pub observed_outcome: String,
    pub detail: String,
}

impl NegativeControlResult {
    pub fn to_json(&self) -> Value {
        json!({
            "control_id": self.control_id,
            "passed": self.passed,
            "expected_outcome": self.expected_outcome,
            "observed_outcome": self.observed_outcome,
            "detail": self.detail,
        })
    }
}

#[derive(Clone, Debug)]
pub struct TrajectoryEvaluation {
    pub enabled: bool,
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<(&'static str, String)>,
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub hosted_saas_used: bool,
    pub hardware_profile: String,
    pub rsi_lab_commit: String,
    pub animus_commit: String,
    pub trace_lab_commit: String,
    pub total_runs: u64,
    pub total_turns: u64,
    pub branch_count: u64,
    pub total_calls: u64,
    pub reconstructed_calls: u64,
    pub sha256_verified_calls: u64,
    pub blake3_verified_calls: u64,
    pub mismatch_count: u64,
    pub compression_round_trip_verified: bool,
    pub otel_raw_bytes: u64,
    pub otel_compressed_bytes: u64,
    pub otel_duplicated_message_instances: u64,
    pub jsonl_raw_bytes: u64,
    pub jsonl_compressed_bytes: u64,
    pub trajectory_store_data_raw_bytes: u64,
    pub trajectory_store_index_raw_bytes: u64,
    pub trajectory_store_total_raw_bytes: u64,
    pub trajectory_store_data_compressed_bytes: u64,
    pub trajectory_store_total_compressed_bytes: u64,
    pub raw_ratio_otel_over_trajectory_store_data: f64,
    pub raw_ratio_otel_over_trajectory_store_total: f64,
    pub raw_ratio_jsonl_over_trajectory_store_data: f64,
    pub compressed_ratio_otel_over_trajectory_store_data: f64,
    pub unique_nodes_stored: u64,
    pub total_messages_ingested: u64,
    pub dedup_hits: u64,
    pub dedup_hit_rate: f64,
    pub links_written: u64,
    pub index_tokens: u64,
    pub index_trigrams: u64,
    pub index_postings_built: u64,
    pub query_results: Vec<QueryEvalResult>,
    pub negative_controls: Vec<NegativeControlResult>,
    pub negative_controls_all_passed: bool,
    pub manifest_json: Value,
    // Separated live wall-clock telemetry (written to timing_telemetry.json)
    pub otel_ingest_wall_us: u64,
    pub jsonl_ingest_wall_us: u64,
    pub trajectory_store_ingest_wall_us: u64,
    pub reconstruction_wall_us: u64,
    pub query_timings: Vec<QueryTimingRow>,
}

fn format_call_id(run_id: &str, turn_index: u64) -> String {
    format!("{run_id}:turn-{turn_index:04}")
}

fn canonical_message_bytes(msg: &TrajectoryMessage) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "role": msg.role,
        "kind": msg.kind,
        "content": msg.content,
    }))
    .unwrap_or_default()
}

fn node_searchable_text(msg: &TrajectoryMessage) -> String {
    format!("{} {} {}", msg.role, msg.kind, msg.content)
}

fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn tokenize_ascii(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let lower = text.to_ascii_lowercase();
    let mut cur = String::new();
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            cur.push(ch);
        } else {
            if cur.len() >= 2 {
                out.insert(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        out.insert(cur);
    }
    out
}

fn contains_ascii_icase(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn contains_keyword(text: &str, keyword: &str) -> bool {
    let needle = keyword.as_bytes();
    let hay = text.as_bytes();
    if needle.len() >= 2 && needle.iter().all(|&b| is_word_char(b)) {
        if hay.len() < needle.len() {
            return false;
        }
        for i in 0..=hay.len() - needle.len() {
            let left_ok = i == 0 || !is_word_char(hay[i - 1]);
            let right_ok = i + needle.len() == hay.len() || !is_word_char(hay[i + needle.len()]);
            if left_ok && right_ok && hay[i..i + needle.len()].eq_ignore_ascii_case(needle) {
                return true;
            }
        }
        return false;
    }
    contains_ascii_icase(text, keyword)
}

fn matches_query(text: &str, kind: QueryKind, pattern: &str, compiled: Option<&Regex>) -> bool {
    match kind {
        QueryKind::Keyword => contains_keyword(text, pattern),
        QueryKind::Substring => contains_ascii_icase(text, pattern),
        QueryKind::Regex => compiled.is_some_and(|re| re.is_match(text)),
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

pub fn expand_workload(workload: &WorkloadSpec) -> Result<Vec<TrajectoryTurnInput>> {
    match workload {
        WorkloadSpec::Explicit(runs) => {
            let mut out = Vec::new();
            let mut sorted = runs.clone();
            sorted.sort_by(|a, b| a.run_id.cmp(&b.run_id));
            for r in sorted {
                out.extend(r.turns);
            }
            Ok(out)
        }
        WorkloadSpec::Generator(spec) => Ok(generate_deterministic_turns(spec)),
    }
}

fn generate_deterministic_turns(spec: &GeneratorSpec) -> Vec<TrajectoryTurnInput> {
    let mut rng = SplitMix64(spec.seed);
    let mut fork_map: BTreeMap<u64, _> = BTreeMap::new();
    for f in &spec.branch_forks {
        fork_map.insert(f.fork_turn_index, f);
    }
    let mut signals_by_turn: BTreeMap<u64, Vec<(&str, &str)>> = BTreeMap::new();
    for s in &spec.planted_signals {
        signals_by_turn
            .entry(s.turn_index)
            .or_default()
            .push((s.target_field.as_str(), s.text.as_str()));
    }

    let tools = [
        "read_file",
        "rg_search",
        "cargo_check",
        "run_checker",
        "cairn_status",
        "patch_apply",
        "verify_digest",
    ];
    let modules = [
        "src/common.rs",
        "src/otel/layout.rs",
        "src/cohort/split.rs",
        "src/factory/redact.rs",
        "src/probe_join/joiner.rs",
        "src/swarm_core/checker.rs",
        "src/perfetto/exporter.rs",
    ];
    let ops = ["execute_tool", "chat", "invoke_agent"];

    let mut turns = Vec::with_capacity(spec.turn_count as usize);
    let mut active_branch = String::from("main");

    for idx in 0..spec.turn_count {
        let mut parent_turn_index = if idx == 0 { None } else { Some(idx - 1) };
        let mut new_messages: Vec<TrajectoryMessage> = Vec::new();

        if idx == 0 {
            new_messages.push(TrajectoryMessage {
                role: "system".into(),
                kind: "prompt".into(),
                content: spec.system_prompt.clone(),
            });
            new_messages.push(TrajectoryMessage {
                role: "user".into(),
                kind: "prompt".into(),
                content: spec.shared_context_prefix.clone(),
            });
        }

        if let Some(fork) = fork_map.get(&idx) {
            parent_turn_index = Some(fork.parent_turn_index);
            active_branch = fork.branch_id.clone();
            // Forks re-inject shared context prefix + branch header, demonstrating
            // content-addressed deduplication across multi-branch histories.
            new_messages.push(TrajectoryMessage {
                role: "system".into(),
                kind: "prompt".into(),
                content: spec.system_prompt.clone(),
            });
            new_messages.push(TrajectoryMessage {
                role: "user".into(),
                kind: "prompt".into(),
                content: format!(
                    "branch={} parent_turn={} {}",
                    fork.branch_id, fork.parent_turn_index, fork.branch_context
                ),
            });
        } else if idx > 0 && idx % spec.repeated_context_interval == 0 {
            new_messages.push(TrajectoryMessage {
                role: "system".into(),
                kind: "prompt".into(),
                content: spec.repeated_context_snippet.clone(),
            });
        }

        let r1 = rng.next();
        let r2 = rng.next();
        let tool = tools[(r1 as usize) % tools.len()];
        let module = modules[(r2 as usize) % modules.len()];
        let op = if idx == 0 {
            "invoke_agent"
        } else {
            ops[(r1 as usize / 7) % ops.len()]
        };

        let mut msg_text = format!(
            "step={idx:04} branch={active_branch} tool={tool} target={module} epoch={} checksum={:016x} observed deterministic span window with bounded replay budget and zero external network calls.",
            idx / 16,
            r2
        );
        let mut resp_text = format!(
            "turn={idx:04} branch={active_branch} evaluated {module} via {tool}: state invariant preserved, delta queued for next verification step (token_nonce={:08x}).",
            (r1 ^ r2) as u32
        );

        if let Some(planted) = signals_by_turn.get(&idx) {
            for (field, text) in planted {
                if *field == "new_message" {
                    msg_text.push(' ');
                    msg_text.push_str(text);
                } else {
                    resp_text.push(' ');
                    resp_text.push_str(text);
                }
            }
        }

        let (role, kind, tool_name) = if op == "execute_tool" {
            ("tool", "tool_result", Some(tool.to_owned()))
        } else {
            ("user", "prompt", None)
        };
        new_messages.push(TrajectoryMessage {
            role: role.into(),
            kind: kind.into(),
            content: msg_text,
        });

        turns.push(TrajectoryTurnInput {
            run_id: spec.run_id.clone(),
            turn_index: idx,
            parent_turn_index,
            branch_id: active_branch.clone(),
            operation: op.into(),
            model: spec.model.clone(),
            tool_name,
            input_tokens: 450 + idx * 180,
            output_tokens: 95 + (r1 % 60),
            new_messages,
            response_message: TrajectoryMessage {
                role: "assistant".into(),
                kind: "model_response".into(),
                content: resp_text,
            },
        });
    }
    turns
}

/// Fast hash-chained pure-Rust LZ77 encoder emitting `pure-rust-lz77-window4096-v1`
/// streams compatible with `crate::common::decompress_lz77`.
pub fn compress_lz77_fast(input: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 4096;
    const MIN_MATCH: usize = 4;
    const MAX_MATCH: usize = 255;
    const HASH_BITS: usize = 15;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    const MAX_CHAIN: usize = 16;

    if input.is_empty() {
        return Vec::new();
    }
    let mut head = vec![-1i32; HASH_SIZE];
    let mut prev = vec![-1i32; input.len()];
    let mut out = Vec::with_capacity(input.len() / 2);
    let mut literals: Vec<u8> = Vec::new();
    let mut pos = 0usize;

    let hash3 = |buf: &[u8], i: usize| -> usize {
        let h = ((buf[i] as usize) << 10) ^ ((buf[i + 1] as usize) << 5) ^ (buf[i + 2] as usize);
        h & (HASH_SIZE - 1)
    };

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
        let max_len = (input.len() - pos).min(MAX_MATCH);
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if max_len >= MIN_MATCH {
            let h = hash3(input, pos);
            let mut cand = head[h];
            let min_pos = pos.saturating_sub(WINDOW) as i32;
            let mut steps = 0usize;
            while cand >= min_pos && steps < MAX_CHAIN {
                let c = cand as usize;
                if input[c] == input[pos] && input[c + best_len] == input[pos + best_len] {
                    let mut len = 0usize;
                    while len < max_len && input[c + len] == input[pos + len] {
                        len += 1;
                    }
                    if len >= MIN_MATCH && len > best_len {
                        best_len = len;
                        best_dist = pos - c;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
                cand = prev[c];
                steps += 1;
            }
        }

        if best_len >= MIN_MATCH {
            flush_literals(&mut literals, &mut out);
            out.push(0x01);
            let dist = best_dist as u16;
            out.push((dist & 0xff) as u8);
            out.push((dist >> 8) as u8);
            out.push(best_len as u8);
            let advance_end = (pos + best_len).min(input.len());
            for (p, slot) in prev.iter_mut().enumerate().take(advance_end).skip(pos) {
                if p + 3 <= input.len() {
                    let h = hash3(input, p);
                    *slot = head[h];
                    head[h] = p as i32;
                }
            }
            pos += best_len;
        } else {
            if pos + 3 <= input.len() {
                let h = hash3(input, pos);
                prev[pos] = head[h];
                head[h] = pos as i32;
            }
            literals.push(input[pos]);
            pos += 1;
        }
    }

    flush_literals(&mut literals, &mut out);
    out
}

struct OtelSpanEntry {
    call_id: String,
    run_id: String,
    turn_index: u64,
    raw_bytes: Vec<u8>,
    ground_truth_prompt_bytes: Vec<u8>,
    ground_truth_sha256: String,
    ground_truth_blake3: String,
    full_context_text: String,
    origin_text: String,
}

struct JsonlLineEntry {
    call_id: String,
    run_id: String,
    turn_index: u64,
    raw_bytes: Vec<u8>,
    origin_text: String,
}

// r[impl tracelab.trajectory-store.default-off]
// r[impl tracelab.trajectory-store.reconstruction]
// r[impl tracelab.trajectory-store.search-parity]
pub fn evaluate_with_config(
    bundle: &TrajectoryBenchmarkBundle,
    config: &TrajectoryStoreConfig,
) -> TrajectoryEvaluation {
    if !config.enabled {
        return disabled_evaluation(bundle);
    }

    let mut violations: Vec<(&'static str, String)> = Vec::new();
    if !bundle.default_off {
        violations.push((
            "policy-violation",
            "default_off must be true; production trajectory capture must remain off by default"
                .into(),
        ));
    }
    if bundle.production_capture_enabled {
        violations.push((
            "policy-violation",
            "production_capture_enabled must be false".into(),
        ));
    }
    if bundle.hosted_saas_used {
        violations.push((
            "hosted-saas-forbidden",
            "hosted_saas_used must be false; TrajectoryStore comparison is local-only".into(),
        ));
    }

    let turns = match expand_workload(&bundle.workload) {
        Ok(t) => t,
        Err(issue) => {
            violations.push((issue, "failed to expand benchmark workload".into()));
            Vec::new()
        }
    };

    let total_turns = turns.len() as u64;
    if total_turns < config.min_turns_required {
        violations.push((
            "insufficient-turn-horizon",
            format!(
                "workload has {total_turns} turns, below required minimum {}",
                config.min_turns_required
            ),
        ));
    }

    let mut distinct_runs = BTreeSet::new();
    let mut distinct_branches = BTreeSet::new();
    for t in &turns {
        distinct_runs.insert(t.run_id.as_str());
        distinct_branches.insert(t.branch_id.as_str());
    }

    if !violations.is_empty() {
        let mut rejected = disabled_evaluation(bundle);
        rejected.enabled = true;
        rejected.valid = false;
        rejected.default_off = bundle.default_off;
        rejected.production_capture_enabled = bundle.production_capture_enabled;
        rejected.hosted_saas_used = bundle.hosted_saas_used;
        rejected.total_runs = distinct_runs.len() as u64;
        rejected.total_turns = total_turns;
        rejected.branch_count = distinct_branches.len() as u64;
        rejected.primary_issue = violations.first().map(|(c, _)| *c);
        rejected.violations = violations;
        return rejected;
    }

    // 1. Ingest into Reference-Linked TrajectoryStore
    let ts_start = Instant::now();
    let tstore = TrajectoryStore::ingest(&turns);
    if config.verify_sha256
        && let Err(issue) = tstore.verify_all_nodes_sha256()
    {
        violations.push((issue, "node SHA-256 verification failed".into()));
    }
    let ts_data_bytes = tstore.serialize_data_bytes();
    let ts_index_bytes = tstore.serialize_index_bytes();
    let trajectory_store_ingest_wall_us = ts_start.elapsed().as_micros().max(1) as u64;

    // 2. Ingest into Full-Span OTel GenAI control (full ancestor history duplicated per span)
    let otel_start = Instant::now();
    let mut otel_entries: Vec<OtelSpanEntry> = Vec::with_capacity(turns.len());
    let mut otel_raw_stream = Vec::new();
    let mut otel_duplicated_message_instances = 0u64;
    let mut history_by_turn: BTreeMap<String, Vec<TrajectoryMessage>> = BTreeMap::new();
    let mut turn_lookup: BTreeMap<String, &TrajectoryTurnInput> = BTreeMap::new();
    for t in &turns {
        turn_lookup.insert(format_call_id(&t.run_id, t.turn_index), t);
    }

    for turn in &turns {
        let call_id = format_call_id(&turn.run_id, turn.turn_index);
        let mut full_input = match turn.parent_turn_index {
            Some(p) => {
                let p_cid = format_call_id(&turn.run_id, p);
                let mut h = history_by_turn.get(&p_cid).cloned().unwrap_or_default();
                if let Some(parent_turn) = turn_lookup.get(&p_cid) {
                    h.push(parent_turn.response_message.clone());
                }
                h
            }
            None => Vec::new(),
        };
        full_input.extend(turn.new_messages.iter().cloned());
        otel_duplicated_message_instances += full_input.len() as u64 + 1;

        let input_json = Value::Array(
            full_input
                .iter()
                .map(|m| json!({"role": m.role, "kind": m.kind, "content": m.content}))
                .collect(),
        );
        let ground_truth_prompt_bytes = serde_json::to_vec(&input_json).unwrap_or_default();
        let ground_truth_sha256 = sha256_hex(&ground_truth_prompt_bytes);
        let ground_truth_blake3 = blake3::hash(&ground_truth_prompt_bytes)
            .to_hex()
            .to_string();

        let span_val = json!({
            "trace_id": format!("otel-trace-{}", turn.run_id),
            "span_id": call_id,
            "parent_span_id": turn.parent_turn_index.map(|p| format_call_id(&turn.run_id, p)),
            "attributes": {
                "gen_ai.operation.name": turn.operation,
                "gen_ai.system": "onix.local",
                "gen_ai.request.model": turn.model,
                "gen_ai.tool.name": turn.tool_name,
                "gen_ai.usage.input_tokens": turn.input_tokens,
                "gen_ai.usage.output_tokens": turn.output_tokens,
                "gen_ai.input.messages": input_json,
                "gen_ai.output.messages": [{
                    "role": turn.response_message.role,
                    "kind": turn.response_message.kind,
                    "content": turn.response_message.content,
                }],
                "trace_lab.run_id": turn.run_id,
                "trace_lab.turn_index": turn.turn_index,
                "trace_lab.branch_id": turn.branch_id,
            }
        });
        let raw_bytes = serde_json::to_vec(&span_val).unwrap_or_default();
        otel_raw_stream.extend_from_slice(&raw_bytes);
        otel_raw_stream.push(b'\n');

        let mut full_context_text = String::new();
        for m in &full_input {
            let _ = writeln!(full_context_text, "{} {} {}", m.role, m.kind, m.content);
        }
        let _ = writeln!(
            full_context_text,
            "{} {} {}",
            turn.response_message.role, turn.response_message.kind, turn.response_message.content
        );

        let mut origin_text = String::new();
        for m in &turn.new_messages {
            let _ = writeln!(origin_text, "{} {} {}", m.role, m.kind, m.content);
        }
        let _ = writeln!(
            origin_text,
            "{} {} {}",
            turn.response_message.role, turn.response_message.kind, turn.response_message.content
        );

        history_by_turn.insert(call_id.clone(), full_input);
        otel_entries.push(OtelSpanEntry {
            call_id,
            run_id: turn.run_id.clone(),
            turn_index: turn.turn_index,
            raw_bytes,
            ground_truth_prompt_bytes,
            ground_truth_sha256,
            ground_truth_blake3,
            full_context_text,
            origin_text,
        });
    }
    let otel_ingest_wall_us = otel_start.elapsed().as_micros().max(1) as u64;

    // 3. Ingest into Append-Only JSONL control
    let jsonl_start = Instant::now();
    let mut jsonl_entries: Vec<JsonlLineEntry> = Vec::with_capacity(turns.len());
    let mut jsonl_raw_stream = Vec::new();
    for turn in &turns {
        let call_id = format_call_id(&turn.run_id, turn.turn_index);
        let line_val = json!({
            "run_id": turn.run_id,
            "turn_index": turn.turn_index,
            "parent_turn_index": turn.parent_turn_index,
            "branch_id": turn.branch_id,
            "operation": turn.operation,
            "model": turn.model,
            "tool_name": turn.tool_name,
            "input_tokens": turn.input_tokens,
            "output_tokens": turn.output_tokens,
            "new_messages": turn.new_messages.iter().map(|m| json!({"role": m.role, "kind": m.kind, "content": m.content})).collect::<Vec<_>>(),
            "response_message": {
                "role": turn.response_message.role,
                "kind": turn.response_message.kind,
                "content": turn.response_message.content,
            }
        });
        let raw_bytes = serde_json::to_vec(&line_val).unwrap_or_default();
        jsonl_raw_stream.extend_from_slice(&raw_bytes);
        jsonl_raw_stream.push(b'\n');

        let mut origin_text = String::new();
        for m in &turn.new_messages {
            let _ = writeln!(origin_text, "{} {} {}", m.role, m.kind, m.content);
        }
        let _ = writeln!(
            origin_text,
            "{} {} {}",
            turn.response_message.role, turn.response_message.kind, turn.response_message.content
        );
        jsonl_entries.push(JsonlLineEntry {
            call_id,
            run_id: turn.run_id.clone(),
            turn_index: turn.turn_index,
            raw_bytes,
            origin_text,
        });
    }
    let jsonl_ingest_wall_us = jsonl_start.elapsed().as_micros().max(1) as u64;

    // 4. Lossless LZ77 round-trip verification on all 3 stores
    let mut ts_total_raw_stream = Vec::with_capacity(ts_data_bytes.len() + ts_index_bytes.len());
    ts_total_raw_stream.extend_from_slice(&ts_data_bytes);
    ts_total_raw_stream.extend_from_slice(&ts_index_bytes);

    let comp_otel = compress_lz77_fast(&otel_raw_stream);
    let comp_jsonl = compress_lz77_fast(&jsonl_raw_stream);
    let comp_ts_data = compress_lz77_fast(&ts_data_bytes);
    let comp_ts_total = compress_lz77_fast(&ts_total_raw_stream);

    let compression_round_trip_verified = decompress_lz77(&comp_otel).ok().as_deref()
        == Some(otel_raw_stream.as_slice())
        && decompress_lz77(&comp_jsonl).ok().as_deref() == Some(jsonl_raw_stream.as_slice())
        && decompress_lz77(&comp_ts_data).ok().as_deref() == Some(ts_data_bytes.as_slice())
        && decompress_lz77(&comp_ts_total).ok().as_deref() == Some(ts_total_raw_stream.as_slice());

    if !compression_round_trip_verified {
        violations.push((
            "compression-round-trip-failed",
            "LZ77 lossless decompression verification failed".into(),
        ));
    }

    // 5. Bit-for-bit + SHA-256 + BLAKE3 LLM-call prompt reconstruction verification
    let recon_start = Instant::now();
    let total_calls = otel_entries.len() as u64;
    let mut reconstructed_calls = 0u64;
    let mut sha256_verified_calls = 0u64;
    let mut blake3_verified_calls = 0u64;
    let mut mismatch_count = 0u64;

    for entry in &otel_entries {
        match tstore.reconstruct_prompt_bytes(&entry.call_id) {
            Ok(rebuilt) => {
                reconstructed_calls += 1;
                let rebuilt_sha = if config.verify_sha256 {
                    sha256_hex(&rebuilt)
                } else {
                    entry.ground_truth_sha256.clone()
                };
                let rebuilt_b3 = blake3::hash(&rebuilt).to_hex().to_string();
                let bytes_ok = rebuilt == entry.ground_truth_prompt_bytes;
                let sha_ok = rebuilt_sha == entry.ground_truth_sha256;
                let b3_ok = rebuilt_b3 == entry.ground_truth_blake3;
                if sha_ok {
                    sha256_verified_calls += 1;
                }
                if b3_ok {
                    blake3_verified_calls += 1;
                }
                if !(bytes_ok && sha_ok && b3_ok) {
                    mismatch_count += 1;
                    violations.push((
                        "prompt-reconstruction-mismatch",
                        format!(
                            "call {} failed bit-for-bit / SHA-256 prompt reconstruction",
                            entry.call_id
                        ),
                    ));
                }
            }
            Err(issue) => {
                mismatch_count += 1;
                violations.push((
                    issue,
                    format!("call {} failed reconstruction: {issue}", entry.call_id),
                ));
            }
        }
    }
    let reconstruction_wall_us = recon_start.elapsed().as_micros().max(1) as u64;

    // 6. Keyword, substring, and regex search benchmark across all 3 stores
    let mut sorted_queries = bundle.queries.clone();
    sorted_queries.sort_by(|a, b| a.query_id.cmp(&b.query_id));
    let mut query_results = Vec::with_capacity(sorted_queries.len());
    let mut query_timings = Vec::with_capacity(sorted_queries.len());

    for q in &sorted_queries {
        let compiled = if q.kind == QueryKind::Regex {
            match Regex::compile(&q.pattern) {
                Ok(re) => Some(re),
                Err(issue) => {
                    violations.push((issue, format!("invalid regex in query {}", q.query_id)));
                    None
                }
            }
        } else {
            None
        };

        // 6a. OTel full-span scan
        let q_otel_start = Instant::now();
        let mut otel_bytes_scanned = 0u64;
        let mut otel_ops_scanned = 0u64;
        let mut otel_origin_hits: BTreeSet<(String, u64)> = BTreeSet::new();
        let mut otel_context_hits: BTreeSet<(String, u64)> = BTreeSet::new();
        for span in &otel_entries {
            otel_bytes_scanned += span.raw_bytes.len() as u64;
            otel_ops_scanned += 1;
            let _ = black_box(span.raw_bytes.len());
            if matches_query(
                &span.full_context_text,
                q.kind,
                &q.pattern,
                compiled.as_ref(),
            ) {
                otel_context_hits.insert((span.run_id.clone(), span.turn_index));
            }
            if matches_query(&span.origin_text, q.kind, &q.pattern, compiled.as_ref()) {
                otel_origin_hits.insert((span.run_id.clone(), span.turn_index));
            }
        }
        let otel_latency_us = q_otel_start.elapsed().as_micros().max(1) as u64;

        // 6b. Append-only JSONL scan + DAG propagation for context hits
        let q_jsonl_start = Instant::now();
        let mut jsonl_bytes_scanned = 0u64;
        let mut jsonl_ops_scanned = 0u64;
        let mut jsonl_origin_cids: BTreeSet<String> = BTreeSet::new();
        let mut jsonl_origin_hits: BTreeSet<(String, u64)> = BTreeSet::new();
        for line in &jsonl_entries {
            jsonl_bytes_scanned += line.raw_bytes.len() as u64;
            jsonl_ops_scanned += 1;
            let _ = black_box(line.raw_bytes.len());
            if matches_query(&line.origin_text, q.kind, &q.pattern, compiled.as_ref()) {
                jsonl_origin_cids.insert(line.call_id.clone());
                jsonl_origin_hits.insert((line.run_id.clone(), line.turn_index));
            }
        }
        let jsonl_context_hits = expand_descendant_hits(&tstore, &jsonl_origin_cids);
        let jsonl_latency_us = q_jsonl_start.elapsed().as_micros().max(1) as u64;

        // 6c. TrajectoryStore indexed / deduplicated node scan
        let q_ts_start = Instant::now();
        let (ts_bytes_scanned, ts_ops_scanned, ts_origin_cids, ts_origin_hits) =
            search_trajectory_store(&tstore, q, compiled.as_ref());
        let ts_context_hits = expand_descendant_hits(&tstore, &ts_origin_cids);
        let trajectory_store_latency_us = q_ts_start.elapsed().as_micros().max(1) as u64;

        let origin_hit_set_parity =
            ts_origin_hits == otel_origin_hits && otel_origin_hits == jsonl_origin_hits;
        let context_hit_set_parity =
            ts_context_hits == otel_context_hits && otel_context_hits == jsonl_context_hits;

        if !origin_hit_set_parity || !context_hit_set_parity {
            violations.push((
                "query-parity-mismatch",
                format!(
                    "query {} parity failed (origin_parity={}, context_parity={})",
                    q.query_id, origin_hit_set_parity, context_hit_set_parity
                ),
            ));
        }

        query_results.push(QueryEvalResult {
            query_id: q.query_id.clone(),
            kind: q.kind.as_str(),
            pattern: q.pattern.clone(),
            origin_hit_count: otel_origin_hits.len() as u64,
            context_hit_count: otel_context_hits.len() as u64,
            origin_hit_set_parity,
            context_hit_set_parity,
            otel_bytes_scanned,
            jsonl_bytes_scanned,
            trajectory_store_bytes_scanned: ts_bytes_scanned,
            otel_ops_scanned,
            jsonl_ops_scanned,
            trajectory_store_ops_scanned: ts_ops_scanned,
            scan_ratio_otel_over_trajectory_store: ratio_round4(
                otel_bytes_scanned,
                ts_bytes_scanned.max(1),
            ),
            scan_ratio_jsonl_over_trajectory_store: ratio_round4(
                jsonl_bytes_scanned,
                ts_bytes_scanned.max(1),
            ),
        });
        query_timings.push(QueryTimingRow {
            query_id: q.query_id.clone(),
            otel_latency_us,
            jsonl_latency_us,
            trajectory_store_latency_us,
        });
    }

    // 7. Executable negative controls
    let negative_controls = if config.run_negative_controls {
        run_executable_negative_controls(bundle, &tstore, &otel_entries)
    } else {
        Vec::new()
    };
    let negative_controls_all_passed = negative_controls.iter().all(|c| c.passed);
    if !negative_controls_all_passed {
        violations.push((
            "negative-control-failed",
            "one or more executable negative controls failed to trigger expected error".into(),
        ));
    }

    let otel_raw_bytes = otel_raw_stream.len() as u64;
    let otel_compressed_bytes = comp_otel.len() as u64;
    let jsonl_raw_bytes = jsonl_raw_stream.len() as u64;
    let jsonl_compressed_bytes = comp_jsonl.len() as u64;
    let trajectory_store_data_raw_bytes = ts_data_bytes.len() as u64;
    let trajectory_store_index_raw_bytes = ts_index_bytes.len() as u64;
    let trajectory_store_total_raw_bytes =
        trajectory_store_data_raw_bytes + trajectory_store_index_raw_bytes;
    let trajectory_store_data_compressed_bytes = comp_ts_data.len() as u64;
    let trajectory_store_total_compressed_bytes = comp_ts_total.len() as u64;

    let manifest_json = json!({
        "schema": TRAJECTORY_MANIFEST_SCHEMA,
        "experiment_id": bundle.experiment_id,
        "unique_node_count": tstore.nodes.len(),
        "total_calls": tstore.call_order.len(),
        "links_written": tstore.links_written,
        "dedup_hits": tstore.dedup_hits,
        "sample_head_calls": tstore.call_order.iter().rev().take(6).collect::<Vec<_>>(),
        "sample_node_digests": tstore.nodes.keys().take(12).collect::<Vec<_>>(),
        "branch_forks": tstore.children.iter().filter(|(_, ch)| ch.len() > 1).map(|(p, ch)| json!({
            "parent_call_id": p,
            "child_call_ids": ch,
        })).collect::<Vec<_>>(),
    });

    let primary_issue = violations.first().map(|(c, _)| *c);
    let valid = violations.is_empty();

    TrajectoryEvaluation {
        enabled: true,
        valid,
        primary_issue,
        violations,
        experiment_id: bundle.experiment_id.clone(),
        default_off: bundle.default_off,
        production_capture_enabled: bundle.production_capture_enabled,
        hosted_saas_used: bundle.hosted_saas_used,
        hardware_profile: bundle.hardware_profile.clone(),
        rsi_lab_commit: bundle.rsi_lab_commit.clone(),
        animus_commit: bundle.animus_commit.clone(),
        trace_lab_commit: bundle.trace_lab_commit.clone(),
        total_runs: distinct_runs.len() as u64,
        total_turns,
        branch_count: distinct_branches.len() as u64,
        total_calls,
        reconstructed_calls,
        sha256_verified_calls,
        blake3_verified_calls,
        mismatch_count,
        compression_round_trip_verified,
        otel_raw_bytes,
        otel_compressed_bytes,
        otel_duplicated_message_instances,
        jsonl_raw_bytes,
        jsonl_compressed_bytes,
        trajectory_store_data_raw_bytes,
        trajectory_store_index_raw_bytes,
        trajectory_store_total_raw_bytes,
        trajectory_store_data_compressed_bytes,
        trajectory_store_total_compressed_bytes,
        raw_ratio_otel_over_trajectory_store_data: ratio_round4(
            otel_raw_bytes,
            trajectory_store_data_raw_bytes,
        ),
        raw_ratio_otel_over_trajectory_store_total: ratio_round4(
            otel_raw_bytes,
            trajectory_store_total_raw_bytes,
        ),
        raw_ratio_jsonl_over_trajectory_store_data: ratio_round4(
            jsonl_raw_bytes,
            trajectory_store_data_raw_bytes,
        ),
        compressed_ratio_otel_over_trajectory_store_data: ratio_round4(
            otel_compressed_bytes,
            trajectory_store_data_compressed_bytes,
        ),
        unique_nodes_stored: tstore.nodes.len() as u64,
        total_messages_ingested: tstore.total_messages_ingested,
        dedup_hits: tstore.dedup_hits,
        dedup_hit_rate: ratio_round4(tstore.dedup_hits, tstore.total_messages_ingested),
        links_written: tstore.links_written,
        index_tokens: tstore.token_index.len() as u64,
        index_trigrams: tstore.trigram_index.len() as u64,
        index_postings_built: tstore.index_postings_built,
        query_results,
        negative_controls,
        negative_controls_all_passed,
        manifest_json,
        otel_ingest_wall_us,
        jsonl_ingest_wall_us,
        trajectory_store_ingest_wall_us,
        reconstruction_wall_us,
        query_timings,
    }
}

fn disabled_evaluation(bundle: &TrajectoryBenchmarkBundle) -> TrajectoryEvaluation {
    TrajectoryEvaluation {
        enabled: false,
        valid: true,
        primary_issue: None,
        violations: Vec::new(),
        experiment_id: bundle.experiment_id.clone(),
        default_off: true,
        production_capture_enabled: false,
        hosted_saas_used: false,
        hardware_profile: bundle.hardware_profile.clone(),
        rsi_lab_commit: bundle.rsi_lab_commit.clone(),
        animus_commit: bundle.animus_commit.clone(),
        trace_lab_commit: bundle.trace_lab_commit.clone(),
        total_runs: 0,
        total_turns: 0,
        branch_count: 0,
        total_calls: 0,
        reconstructed_calls: 0,
        sha256_verified_calls: 0,
        blake3_verified_calls: 0,
        mismatch_count: 0,
        compression_round_trip_verified: true,
        otel_raw_bytes: 0,
        otel_compressed_bytes: 0,
        otel_duplicated_message_instances: 0,
        jsonl_raw_bytes: 0,
        jsonl_compressed_bytes: 0,
        trajectory_store_data_raw_bytes: 0,
        trajectory_store_index_raw_bytes: 0,
        trajectory_store_total_raw_bytes: 0,
        trajectory_store_data_compressed_bytes: 0,
        trajectory_store_total_compressed_bytes: 0,
        raw_ratio_otel_over_trajectory_store_data: 0.0,
        raw_ratio_otel_over_trajectory_store_total: 0.0,
        raw_ratio_jsonl_over_trajectory_store_data: 0.0,
        compressed_ratio_otel_over_trajectory_store_data: 0.0,
        unique_nodes_stored: 0,
        total_messages_ingested: 0,
        dedup_hits: 0,
        dedup_hit_rate: 0.0,
        links_written: 0,
        index_tokens: 0,
        index_trigrams: 0,
        index_postings_built: 0,
        query_results: Vec::new(),
        negative_controls: Vec::new(),
        negative_controls_all_passed: true,
        manifest_json: json!({
            "schema": TRAJECTORY_MANIFEST_SCHEMA,
            "enabled": false,
            "default_off": true,
        }),
        otel_ingest_wall_us: 0,
        jsonl_ingest_wall_us: 0,
        trajectory_store_ingest_wall_us: 0,
        reconstruction_wall_us: 0,
        query_timings: Vec::new(),
    }
}

fn expand_descendant_hits(
    tstore: &TrajectoryStore,
    origin_cids: &BTreeSet<String>,
) -> BTreeSet<(String, u64)> {
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = origin_cids.iter().cloned().collect();
    while let Some(cid) = stack.pop() {
        if !visited.insert(cid.clone()) {
            continue;
        }
        if let Some(kids) = tstore.children.get(&cid) {
            for kid in kids {
                stack.push(kid.clone());
            }
        }
    }
    let mut out = BTreeSet::new();
    for cid in visited {
        if let Some(call) = tstore.calls.get(&cid) {
            out.insert((call.run_id.clone(), call.turn_index));
        }
    }
    out
}

fn search_trajectory_store(
    tstore: &TrajectoryStore,
    q: &TrajectoryQuerySpec,
    compiled: Option<&Regex>,
) -> (u64, u64, BTreeSet<String>, BTreeSet<(String, u64)>) {
    let mut bytes_scanned = 0u64;
    let mut ops_scanned = 0u64;
    let mut matched_node_ids: BTreeSet<String> = BTreeSet::new();

    match q.kind {
        QueryKind::Keyword => {
            let needle = q.pattern.to_ascii_lowercase();
            if needle.len() >= 2 && needle.bytes().all(is_word_char) {
                ops_scanned += 1;
                if let Some(posting) = tstore.token_index.get(&needle) {
                    bytes_scanned += needle.len() as u64;
                    for &slot in posting {
                        bytes_scanned += 4;
                        ops_scanned += 1;
                        if let Some(nid) = tstore.node_slot_ids.get(slot as usize)
                            && let Some(node) = tstore.nodes.get(nid)
                        {
                            bytes_scanned += node.canonical_bytes.len() as u64;
                            let text = node_searchable_text(&node.msg);
                            if contains_keyword(&text, &q.pattern) {
                                matched_node_ids.insert(nid.clone());
                            }
                        }
                    }
                }
            } else {
                for (nid, node) in &tstore.nodes {
                    bytes_scanned += node.canonical_bytes.len() as u64;
                    ops_scanned += 1;
                    let text = node_searchable_text(&node.msg);
                    if contains_keyword(&text, &q.pattern) {
                        matched_node_ids.insert(nid.clone());
                    }
                }
            }
        }
        QueryKind::Substring => {
            let lower = q.pattern.to_ascii_lowercase();
            if let Some(candidates) = trigram_candidates(
                &tstore.trigram_index,
                &lower,
                &mut bytes_scanned,
                &mut ops_scanned,
            ) {
                for slot in candidates {
                    ops_scanned += 1;
                    if let Some(nid) = tstore.node_slot_ids.get(slot as usize)
                        && let Some(node) = tstore.nodes.get(nid)
                    {
                        bytes_scanned += node.canonical_bytes.len() as u64;
                        let text = node_searchable_text(&node.msg);
                        if contains_ascii_icase(&text, &lower) {
                            matched_node_ids.insert(nid.clone());
                        }
                    }
                }
            } else {
                for (nid, node) in &tstore.nodes {
                    bytes_scanned += node.canonical_bytes.len() as u64;
                    ops_scanned += 1;
                    let text = node_searchable_text(&node.msg);
                    if contains_ascii_icase(&text, &lower) {
                        matched_node_ids.insert(nid.clone());
                    }
                }
            }
        }
        QueryKind::Regex => {
            let anchor = compiled.and_then(|re| re.literal_anchor());
            if let Some(anc) = anchor
                && let Some(candidates) = trigram_candidates(
                    &tstore.trigram_index,
                    anc,
                    &mut bytes_scanned,
                    &mut ops_scanned,
                )
            {
                for slot in candidates {
                    ops_scanned += 1;
                    if let Some(nid) = tstore.node_slot_ids.get(slot as usize)
                        && let Some(node) = tstore.nodes.get(nid)
                    {
                        bytes_scanned += node.canonical_bytes.len() as u64;
                        let text = node_searchable_text(&node.msg);
                        if compiled.is_some_and(|re| re.is_match(&text)) {
                            matched_node_ids.insert(nid.clone());
                        }
                    }
                }
            } else {
                for (nid, node) in &tstore.nodes {
                    bytes_scanned += node.canonical_bytes.len() as u64;
                    ops_scanned += 1;
                    let text = node_searchable_text(&node.msg);
                    if compiled.is_some_and(|re| re.is_match(&text)) {
                        matched_node_ids.insert(nid.clone());
                    }
                }
            }
        }
    }

    let mut origin_cids: BTreeSet<String> = BTreeSet::new();
    let mut origin_hits: BTreeSet<(String, u64)> = BTreeSet::new();
    for nid in matched_node_ids {
        if let Some(cids) = tstore.node_origin_calls.get(&nid) {
            for cid in cids {
                bytes_scanned += cid.len() as u64;
                ops_scanned += 1;
                if let Some(call) = tstore.calls.get(cid) {
                    origin_cids.insert(cid.clone());
                    origin_hits.insert((call.run_id.clone(), call.turn_index));
                }
            }
        }
    }
    let _ = black_box(bytes_scanned);
    (bytes_scanned, ops_scanned, origin_cids, origin_hits)
}

fn trigram_candidates(
    trigram_index: &BTreeMap<String, Vec<u32>>,
    needle_lower: &str,
    bytes_scanned: &mut u64,
    ops_scanned: &mut u64,
) -> Option<Vec<u32>> {
    let bytes = needle_lower.as_bytes();
    if bytes.len() < 3 {
        return None;
    }
    let mut intersection: Option<BTreeSet<u32>> = None;
    for w in bytes.windows(3) {
        let tri = std::str::from_utf8(w).ok()?;
        *ops_scanned += 1;
        *bytes_scanned += 3;
        let Some(posting) = trigram_index.get(tri) else {
            return Some(Vec::new());
        };
        *bytes_scanned += (posting.len() as u64) * 4;
        let current: BTreeSet<u32> = posting.iter().copied().collect();
        intersection = Some(match intersection {
            None => current,
            Some(prev) => prev.intersection(&current).copied().collect(),
        });
        if intersection.as_ref().is_some_and(BTreeSet::is_empty) {
            return Some(Vec::new());
        }
    }
    intersection.map(|set| set.into_iter().collect())
}

fn run_executable_negative_controls(
    bundle: &TrajectoryBenchmarkBundle,
    tstore: &TrajectoryStore,
    otel_entries: &[OtelSpanEntry],
) -> Vec<NegativeControlResult> {
    let mut out = Vec::new();

    // Control 1: TrajectoryStoreConfig::default().enabled == false enforces zero ingestion
    let default_cfg = TrajectoryStoreConfig::default();
    let disabled_res = evaluate_with_config(bundle, &default_cfg);
    let c1_ok = !default_cfg.enabled && !disabled_res.enabled && disabled_res.total_calls == 0;
    out.push(NegativeControlResult {
        control_id: "default_off_config_enforced",
        passed: c1_ok,
        expected_outcome: "benchmark-disabled (0 calls ingested)",
        observed_outcome: format!(
            "enabled={}, total_calls={}",
            disabled_res.enabled, disabled_res.total_calls
        ),
        detail: "TrajectoryStoreConfig::default().enabled == false performs zero capture/ingestion"
            .into(),
    });

    // Control 2: Dangling node reference caught during reconstruction
    let mut dangling_store = tstore.clone_for_reconstruction();
    let target_cid = dangling_store
        .call_order
        .last()
        .cloned()
        .unwrap_or_default();
    if let Some(call) = dangling_store.calls.get_mut(&target_cid) {
        call.delta_node_ids
            .push("blake3:0000000000000000000000000000000000000000000000000000000000000000".into());
    }
    let dangling_obs = dangling_store.reconstruct_prompt_bytes(&target_cid);
    let c2_ok = dangling_obs == Err("dangling-node-reference");
    out.push(NegativeControlResult {
        control_id: "dangling_node_reference_detected",
        passed: c2_ok,
        expected_outcome: "Err(dangling-node-reference)",
        observed_outcome: match dangling_obs {
            Ok(_) => "Ok".into(),
            Err(e) => format!("Err({e})"),
        },
        detail:
            "Injected missing node digest into call delta_node_ids; reconstruction failed loudly"
                .into(),
    });

    // Control 3: Corrupted node content digest detected on reconstruction
    let mut corrupted_store = tstore.clone_for_reconstruction();
    if let Some(first_node_id) = corrupted_store
        .calls
        .get(&target_cid)
        .and_then(|c| c.delta_node_ids.first())
        .cloned()
        && let Some(node) = corrupted_store.nodes.get_mut(&first_node_id)
    {
        node.msg.content.push_str(" [TAMPERED]");
    }
    let corrupted_obs = corrupted_store.reconstruct_prompt_bytes(&target_cid);
    let c3_ok = corrupted_obs == Err("corrupted-node-digest");
    out.push(NegativeControlResult {
        control_id: "corrupted_node_digest_detected",
        passed: c3_ok,
        expected_outcome: "Err(corrupted-node-digest)",
        observed_outcome: match corrupted_obs {
            Ok(_) => "Ok".into(),
            Err(e) => format!("Err({e})"),
        },
        detail: "Tampered 1 message payload without updating content-addressed node_id; BLAKE3 check caught corruption"
            .into(),
    });

    // Control 4: Missing intermediate turn in ancestor chain caught by dangling-parent-call + SHA-256 mismatch
    let mut missing_turn_store = tstore.clone_for_reconstruction();
    let mid_cid = missing_turn_store
        .call_order
        .get(missing_turn_store.call_order.len() / 2)
        .cloned()
        .unwrap_or_default();
    missing_turn_store.calls.remove(&mid_cid);
    let missing_obs = missing_turn_store.reconstruct_prompt_bytes(&target_cid);
    // Also test silent dropped message detection against SHA-256 ground truth
    let mut dropped_msg_store = tstore.clone_for_reconstruction();
    if let Some(call) = dropped_msg_store.calls.get_mut(&target_cid)
        && !call.delta_node_ids.is_empty()
    {
        call.delta_node_ids.pop();
    }
    let sha_mismatch_caught = match (
        dropped_msg_store.reconstruct_prompt_bytes(&target_cid),
        otel_entries.iter().find(|e| e.call_id == target_cid),
    ) {
        (Ok(rebuilt), Some(gt)) => sha256_hex(&rebuilt) != gt.ground_truth_sha256,
        _ => false,
    };
    let c4_ok = missing_obs == Err("dangling-parent-call") && sha_mismatch_caught;
    out.push(NegativeControlResult {
        control_id: "missing_turn_reconstruction_caught",
        passed: c4_ok,
        expected_outcome: "Err(dangling-parent-call) + sha256_mismatch",
        observed_outcome: format!(
            "missing_ancestor={}, sha256_mismatch_caught={sha_mismatch_caught}",
            match missing_obs {
                Ok(_) => "Ok".to_owned(),
                Err(e) => format!("Err({e})"),
            }
        ),
        detail: "Removing an ancestor call breaks lineage reconstruction; dropping a turn message triggers SHA-256 ground-truth mismatch"
            .into(),
    });

    out
}

impl TrajectoryEvaluation {
    pub fn report_json(&self) -> Value {
        let violations_json: Vec<Value> = self
            .violations
            .iter()
            .map(|(c, d)| json!({"code": c, "detail": d}))
            .collect();
        json!({
            "schema": TRAJECTORY_REPORT_SCHEMA,
            "experiment_id": self.experiment_id,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "violations": violations_json,
            "policy": {
                "default_off": self.default_off,
                "enabled": self.enabled,
                "production_capture_enabled": self.production_capture_enabled,
                "hosted_saas_used": self.hosted_saas_used,
            },
            "workload": {
                "hardware_profile": self.hardware_profile,
                "pinned_commits": {
                    "rsi_lab": self.rsi_lab_commit,
                    "animus": self.animus_commit,
                    "trace_lab": self.trace_lab_commit,
                },
                "total_runs": self.total_runs,
                "total_turns": self.total_turns,
                "branch_count": self.branch_count,
                "total_calls": self.total_calls,
            },
            "reconstruction_verification": {
                "total_calls": self.total_calls,
                "reconstructed_calls": self.reconstructed_calls,
                "sha256_verified_calls": self.sha256_verified_calls,
                "blake3_verified_calls": self.blake3_verified_calls,
                "mismatch_count": self.mismatch_count,
                "exact_bit_for_bit_rate": ratio_round4(self.reconstructed_calls.saturating_sub(self.mismatch_count), self.total_calls),
            },
            "storage_comparison": {
                "compression_algorithm": COMPRESSION_ALGO_ID,
                "compression_round_trip_verified": self.compression_round_trip_verified,
                "otel_genai_full_span_raw_bytes": self.otel_raw_bytes,
                "otel_genai_full_span_compressed_bytes": self.otel_compressed_bytes,
                "otel_duplicated_message_instances": self.otel_duplicated_message_instances,
                "jsonl_append_only_raw_bytes": self.jsonl_raw_bytes,
                "jsonl_append_only_compressed_bytes": self.jsonl_compressed_bytes,
                "trajectory_store_data_raw_bytes": self.trajectory_store_data_raw_bytes,
                "trajectory_store_index_raw_bytes": self.trajectory_store_index_raw_bytes,
                "trajectory_store_total_raw_bytes": self.trajectory_store_total_raw_bytes,
                "trajectory_store_data_compressed_bytes": self.trajectory_store_data_compressed_bytes,
                "trajectory_store_total_compressed_bytes": self.trajectory_store_total_compressed_bytes,
                "raw_ratio_otel_over_trajectory_store_data": self.raw_ratio_otel_over_trajectory_store_data,
                "raw_ratio_otel_over_trajectory_store_total": self.raw_ratio_otel_over_trajectory_store_total,
                "raw_ratio_jsonl_over_trajectory_store_data": self.raw_ratio_jsonl_over_trajectory_store_data,
                "compressed_ratio_otel_over_trajectory_store_data": self.compressed_ratio_otel_over_trajectory_store_data,
            },
            "ingestion_overhead": {
                "total_messages_ingested": self.total_messages_ingested,
                "unique_nodes_stored": self.unique_nodes_stored,
                "dedup_hits": self.dedup_hits,
                "dedup_hit_rate": self.dedup_hit_rate,
                "links_written": self.links_written,
                "index_tokens": self.index_tokens,
                "index_trigrams": self.index_trigrams,
                "index_postings_built": self.index_postings_built,
            },
            "search_benchmark": {
                "all_origin_parity": self.query_results.iter().all(|q| q.origin_hit_set_parity),
                "all_context_parity": self.query_results.iter().all(|q| q.context_hit_set_parity),
                "queries": self.query_results.iter().map(QueryEvalResult::to_json).collect::<Vec<_>>(),
            },
            "negative_controls": {
                "all_passed": self.negative_controls_all_passed,
                "controls": self.negative_controls.iter().map(NegativeControlResult::to_json).collect::<Vec<_>>(),
            },
            "wall_clock_telemetry_file": "timing_telemetry.json",
            "telemetry_separation_note": "Live wall-clock ingestion, reconstruction, and search latency measurements are emitted to timing_telemetry.json so deterministic structural, byte-size, and parity artifacts remain byte-identical across repeated runs.",
            "non_gating_claims": [
                "Judgment Labs' TrajectoryStore claims (~70x smaller storage and 25-40x faster keyword search on 200+ turn runs; X post 2123879082475831602, 2026-11-20) are recorded strictly as unverified third-party author claims and are NOT lab acceptance gates."
            ],
            "scope_boundary": "Default-off local reference-linked storage benchmark for OnixResearch/trace-lab#7 extending #3; does not alter trace-lab#1 or trace-lab#2 acceptance criteria or require any hosted SaaS."
        })
    }

    pub fn timing_telemetry_json(&self) -> Value {
        let otel_lat: Vec<u64> = self
            .query_timings
            .iter()
            .map(|q| q.otel_latency_us)
            .collect();
        let jsonl_lat: Vec<u64> = self
            .query_timings
            .iter()
            .map(|q| q.jsonl_latency_us)
            .collect();
        let ts_lat: Vec<u64> = self
            .query_timings
            .iter()
            .map(|q| q.trajectory_store_latency_us)
            .collect();

        json!({
            "schema": TRAJECTORY_TIMING_SCHEMA,
            "experiment_id": self.experiment_id,
            "hardware_profile": self.hardware_profile,
            "note": "Live wall-clock measurements from this execution; separated from deterministic artifacts to preserve strict 2-run byte-identity.",
            "ingestion_wall_us": {
                "otel_genai_full_span": self.otel_ingest_wall_us,
                "jsonl_append_only": self.jsonl_ingest_wall_us,
                "trajectory_store": self.trajectory_store_ingest_wall_us,
            },
            "reconstruction_wall_us": self.reconstruction_wall_us,
            "search_latency_stats_us": {
                "otel_genai_full_span": U64Stats::compute(&otel_lat).map(|s| s.to_json()),
                "jsonl_append_only": U64Stats::compute(&jsonl_lat).map(|s| s.to_json()),
                "trajectory_store": U64Stats::compute(&ts_lat).map(|s| s.to_json()),
            },
            "queries": self.query_timings.iter().map(QueryTimingRow::to_json).collect::<Vec<_>>(),
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# Reference-Linked TrajectoryStore Benchmark (`{}`)",
            self.experiment_id
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Policy: `default_off = {}`, `enabled = {}`, `production_capture_enabled = {}`, `hosted_saas_used = {}`",
            self.default_off, self.enabled, self.production_capture_enabled, self.hosted_saas_used
        );
        let _ = writeln!(
            s,
            "- Workload: `{} turns`, `{} branches`, `{} runs` (`{}`)",
            self.total_turns, self.branch_count, self.total_runs, self.hardware_profile
        );
        let _ = writeln!(
            s,
            "- Bit-for-bit prompt reconstruction: `{}/{}` calls exact (`SHA-256 = {}`, `BLAKE3 = {}`, `mismatches = {}`)",
            self.reconstructed_calls,
            self.total_calls,
            self.sha256_verified_calls,
            self.blake3_verified_calls,
            self.mismatch_count
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## On-Disk Serialized Storage & Dedup Comparison");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| Store | Raw Bytes | Compressed Bytes (`{}`) | Ratio vs TrajectoryStore (Data Raw) |",
            COMPRESSION_ALGO_ID
        );
        let _ = writeln!(s, "| --- | ---: | ---: | ---: |");
        let _ = writeln!(
            s,
            "| Full-Span OTel GenAI | {} | {} | {:.2}x |",
            self.otel_raw_bytes,
            self.otel_compressed_bytes,
            self.raw_ratio_otel_over_trajectory_store_data
        );
        let _ = writeln!(
            s,
            "| Append-Only JSONL | {} | {} | {:.2}x |",
            self.jsonl_raw_bytes,
            self.jsonl_compressed_bytes,
            self.raw_ratio_jsonl_over_trajectory_store_data
        );
        let _ = writeln!(
            s,
            "| TrajectoryStore (Data Only) | {} | {} | 1.00x |",
            self.trajectory_store_data_raw_bytes, self.trajectory_store_data_compressed_bytes
        );
        let _ = writeln!(
            s,
            "| TrajectoryStore (Data + Index) | {} | {} | {:.2}x (vs OTel: {:.2}x) |",
            self.trajectory_store_total_raw_bytes,
            self.trajectory_store_total_compressed_bytes,
            ratio_round4(
                self.trajectory_store_total_raw_bytes,
                self.trajectory_store_data_raw_bytes
            ),
            self.raw_ratio_otel_over_trajectory_store_total
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Ingestion accounting: `messages_ingested = {}`, `unique_nodes = {}`, `dedup_hits = {}` (`{:.2}%`), `links_written = {}`, `index_tokens = {}`, `index_trigrams = {}`, `index_postings = {}`, `lossless_lz77_round_trip = {}`",
            self.total_messages_ingested,
            self.unique_nodes_stored,
            self.dedup_hits,
            self.dedup_hit_rate * 100.0,
            self.links_written,
            self.index_tokens,
            self.index_trigrams,
            self.index_postings_built,
            self.compression_round_trip_verified
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Keyword, Substring & Regex Search Scan Comparison");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| Query | Kind | Origin Hits | Context Hits | Parity | OTel Scan (B) | JSONL Scan (B) | TrajectoryStore Scan (B) | OTel/TS Scan Ratio |"
        );
        let _ = writeln!(
            s,
            "| --- | --- | ---: | ---: | --- | ---: | ---: | ---: | ---: |"
        );
        for q in &self.query_results {
            let parity = q.origin_hit_set_parity && q.context_hit_set_parity;
            let _ = writeln!(
                s,
                "| `{}` | `{}` | {} | {} | `{}` | {} | {} | {} | {:.2}x |",
                q.query_id,
                q.kind,
                q.origin_hit_count,
                q.context_hit_count,
                parity,
                q.otel_bytes_scanned,
                q.jsonl_bytes_scanned,
                q.trajectory_store_bytes_scanned,
                q.scan_ratio_otel_over_trajectory_store
            );
        }
        let _ = writeln!(s);
        let _ = writeln!(s, "## Executable Negative Controls");
        let _ = writeln!(s);
        for c in &self.negative_controls {
            let _ = writeln!(
                s,
                "- `{}` (`passed = {}`): expected `{}`, observed `{}`",
                c.control_id, c.passed, c.expected_outcome, c.observed_outcome
            );
        }
        let _ = writeln!(s);
        let _ = writeln!(s, "## Telemetry Separation & Non-Gating Claims");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "Live wall-clock timings (`ingestion_wall_us`, `reconstruction_wall_us`, and per-query `search_latency_us`) are emitted separately in `timing_telemetry.json` so all deterministic report artifacts remain byte-identical across repeated runs. Judgment Labs' TrajectoryStore claims (~70x smaller storage, 25-40x faster search) are cited strictly as unverified third-party claims, never acceptance targets."
        );
        s
    }
}

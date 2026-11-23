use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::common::{COMPRESSION_ALGO_ID, U64Stats, compress_lz77, decompress_lz77, ratio_round4};
use crate::otel::types::{OtelBenchmarkBundle, OtelMessage, is_loopback_endpoint};

pub const OTEL_REPORT_SCHEMA: &str = "trace-lab.otel-store-benchmark-report.v1";
pub const OTEL_SPANS_SCHEMA: &str = "trace-lab.otel-genai-spans.v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TruncationRecord {
    pub run_id: String,
    pub turn_index: u64,
    pub field: &'static str,
    pub original_bytes: u64,
    pub retained_bytes: u64,
    pub cap_bytes: u64,
}

impl TruncationRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "turn_index": self.turn_index,
            "field": self.field,
            "original_bytes": self.original_bytes,
            "retained_bytes": self.retained_bytes,
            "cap_bytes": self.cap_bytes,
            "anthropic_content_truncated": true,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebuildMismatch {
    pub run_id: String,
    pub turn_index: u64,
    pub layout_a_blake3: String,
    pub layout_b_blake3: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerRunStorageRow {
    pub run_id: String,
    pub source_kind: String,
    pub turn_count: u64,
    pub layout_a_raw_bytes: u64,
    pub layout_b_raw_bytes: u64,
    pub raw_ratio_a_over_b: f64,
    pub layout_a_compressed_bytes: u64,
    pub layout_b_compressed_bytes: u64,
    pub compressed_ratio_a_over_b: f64,
}

impl PerRunStorageRow {
    pub fn to_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "source_kind": self.source_kind,
            "turn_count": self.turn_count,
            "layout_a_raw_bytes": self.layout_a_raw_bytes,
            "layout_b_raw_bytes": self.layout_b_raw_bytes,
            "raw_ratio_a_over_b": self.raw_ratio_a_over_b,
            "layout_a_compressed_bytes": self.layout_a_compressed_bytes,
            "layout_b_compressed_bytes": self.layout_b_compressed_bytes,
            "compressed_ratio_a_over_b": self.compressed_ratio_a_over_b,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueryComparisonRow {
    pub query_id: String,
    pub keyword: String,
    pub hit_count_layout_a: u64,
    pub hit_count_layout_b: u64,
    pub hit_count_local_jsonl: u64,
    pub hit_set_parity: bool,
    pub layout_a_bytes_scanned: u64,
    pub layout_b_bytes_scanned: u64,
    pub local_jsonl_bytes_scanned: u64,
    pub scan_ratio_a_over_b: f64,
    pub self_hosted_store_latency_us: u64,
    pub local_jsonl_latency_us: u64,
    pub layout_b_latency_us: u64,
}

impl QueryComparisonRow {
    pub fn to_json(&self) -> Value {
        json!({
            "query_id": self.query_id,
            "keyword": self.keyword,
            "hit_count_layout_a": self.hit_count_layout_a,
            "hit_count_layout_b": self.hit_count_layout_b,
            "hit_count_local_jsonl": self.hit_count_local_jsonl,
            "hit_set_parity": self.hit_set_parity,
            "layout_a_bytes_scanned": self.layout_a_bytes_scanned,
            "layout_b_bytes_scanned": self.layout_b_bytes_scanned,
            "local_jsonl_bytes_scanned": self.local_jsonl_bytes_scanned,
            "scan_ratio_a_over_b": self.scan_ratio_a_over_b,
            "self_hosted_store_latency_us": self.self_hosted_store_latency_us,
            "local_jsonl_latency_us": self.local_jsonl_latency_us,
            "layout_b_latency_us": self.layout_b_latency_us,
        })
    }
}

#[derive(Clone, Debug)]
pub struct OtelEvaluation {
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<(&'static str, String)>,
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub hosted_saas_used: bool,
    pub target_store: &'static str,
    pub target_transport: &'static str,
    pub target_endpoint: String,
    pub store_version_pin: String,
    pub semantic_conventions_genai_rev: String,
    pub hardware_profile: String,
    pub store_content_cap_bytes: u64,
    pub store_supports_native_layout_b: bool,
    pub spans_exported: u64,
    pub spans_ingested: u64,
    pub spans_dropped: u64,
    pub drop_rate: f64,
    pub preserved_fields: Vec<String>,
    pub dropped_fields: Vec<Value>,
    pub truncated_records: Vec<TruncationRecord>,
    pub redacted_runs: Vec<String>,
    pub issue_1_full_trial_bodies_recoverable: bool,
    pub per_run_storage: Vec<PerRunStorageRow>,
    pub layout_a_total_raw_bytes: u64,
    pub layout_b_total_raw_bytes: u64,
    pub layout_a_total_compressed_bytes: u64,
    pub layout_b_total_compressed_bytes: u64,
    pub local_jsonl_total_raw_bytes: u64,
    pub local_jsonl_total_compressed_bytes: u64,
    pub raw_ratio_a_over_b: f64,
    pub compressed_ratio_a_over_b: f64,
    pub compression_round_trip_verified: bool,
    pub layout_b_unique_blobs: u64,
    pub layout_b_total_refs: u64,
    pub calls_checked_for_rebuild: u64,
    pub calls_rebuilt_exact: u64,
    pub rebuild_mismatches: Vec<RebuildMismatch>,
    pub query_results: Vec<QueryComparisonRow>,
    pub self_hosted_latency_stats_us: Option<U64Stats>,
    pub local_jsonl_latency_stats_us: Option<U64Stats>,
    pub layout_b_latency_stats_us: Option<U64Stats>,
    pub otlp_spans_json: Value,
    pub layout_b_manifest_json: Value,
}

fn canonical_message_bytes(msg: &OtelMessage) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "role": msg.role,
        "kind": msg.kind,
        "content": msg.content,
    }))
    .unwrap_or_default()
}

fn truncate_utf8_bytes(input: &str, cap_bytes: usize) -> String {
    if input.len() <= cap_bytes {
        return input.to_owned();
    }
    let mut end = cap_bytes;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    input[..end].to_owned()
}

// r[impl tracelab.otel-store-benchmark.mapping]
// r[impl tracelab.otel-store-benchmark.layout-comparison]
// r[impl tracelab.otel-store-benchmark.search-latency]
pub fn evaluate(bundle: &OtelBenchmarkBundle) -> OtelEvaluation {
    let mut violations: Vec<(&'static str, String)> = Vec::new();
    if !bundle.default_off {
        violations.push((
            "policy-violation",
            "default_off must be true; OTel export must never be enabled by default".into(),
        ));
    }
    if bundle.production_capture_enabled {
        violations.push((
            "policy-violation",
            "production_capture_enabled must be false".into(),
        ));
    }
    if bundle.hosted_saas_used || !is_loopback_endpoint(&bundle.target_endpoint) {
        violations.push((
            "hosted-saas-forbidden",
            format!(
                "hosted SaaS forbidden; endpoint must be local loopback (got {})",
                bundle.target_endpoint
            ),
        ));
    }

    let dropped_attr_set: BTreeSet<&str> = bundle
        .store_dropped_attributes
        .iter()
        .map(String::as_str)
        .collect();

    let mut spans_exported = 0u64;
    let mut spans_ingested = 0u64;
    let mut spans_dropped = 0u64;

    let mut truncated_records: Vec<TruncationRecord> = Vec::new();
    let mut dropped_fields: Vec<Value> = Vec::new();
    let mut redacted_runs: Vec<String> = Vec::new();

    // Layout A: per-call full accumulated input spans
    let mut layout_a_spans: Vec<Value> = Vec::new();
    let mut layout_a_call_blobs: Vec<(String, u64, Vec<u8>)> = Vec::new();

    // Layout B: content-addressed message-once blob store + ordered call refs
    struct LayoutBCallRecord {
        run_id: String,
        turn_index: u64,
        operation: String,
        model: String,
        input_refs: Vec<String>,
        output_ref: String,
    }
    let mut layout_b_blobs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut layout_b_calls: Vec<LayoutBCallRecord> = Vec::new();
    let mut layout_b_total_refs = 0u64;

    // Local JSONL baseline: each message/turn recorded once in append-only local journal
    let mut local_jsonl_records: Vec<(String, u64, Vec<u8>)> = Vec::new();

    let mut per_run_storage = Vec::with_capacity(bundle.runs.len());
    let mut calls_checked_for_rebuild = 0u64;
    let mut calls_rebuilt_exact = 0u64;
    let mut rebuild_mismatches: Vec<RebuildMismatch> = Vec::new();

    let mut sorted_runs = bundle.runs.clone();
    sorted_runs.sort_by(|a, b| a.run_id.cmp(&b.run_id));

    for run in &sorted_runs {
        if run.upstream_shell_stdout_omitted {
            dropped_fields.push(json!({
                "run_id": run.run_id,
                "field": "environment.shell_stdout",
                "stage": "upstream_rsi_lab_trace_format",
                "reason": "omitted by rsi-lab TRACE_FORMAT.md prior to OTel export",
            }));
        }
        if run.upstream_teacher_text_omitted {
            dropped_fields.push(json!({
                "run_id": run.run_id,
                "field": "teacher.prompt_and_reply",
                "stage": "upstream_rsi_lab_trace_format",
                "reason": "omitted by rsi-lab TRACE_FORMAT.md teacher-call logs",
            }));
        }
        if run.upstream_ingest_truncated {
            dropped_fields.push(json!({
                "run_id": run.run_id,
                "field": "ingest.raw_event_tail",
                "stage": "upstream_rsi_lab_ingest",
                "reason": "truncated to backend max_event_bytes upstream",
            }));
        }
        if run.animus_default_redaction {
            redacted_runs.push(run.run_id.clone());
        }
        for attr in &run.custom_attributes {
            if dropped_attr_set.contains(attr.as_str()) {
                dropped_fields.push(json!({
                    "run_id": run.run_id,
                    "field": attr,
                    "stage": "self_hosted_store_ingest",
                    "reason": format!("attribute not retained by {}", bundle.target_store.as_str()),
                }));
            }
        }

        let mut history: Vec<OtelMessage> = Vec::new();
        let mut history_hashes: Vec<String> = Vec::new();
        let mut run_layout_a_bytes = Vec::new();
        let mut run_layout_b_blobs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut run_layout_b_calls: Vec<Value> = Vec::new();

        for turn in &run.turns {
            spans_exported += 1;
            for msg in &turn.new_messages {
                let raw = canonical_message_bytes(msg);
                let digest = format!("blake3:{}", blake3::hash(&raw).to_hex());
                layout_b_blobs
                    .entry(digest.clone())
                    .or_insert_with(|| raw.clone());
                run_layout_b_blobs.entry(digest.clone()).or_insert(raw);
                history.push(msg.clone());
                history_hashes.push(digest);
            }

            let resp_raw = canonical_message_bytes(&turn.response_message);
            let resp_digest = format!("blake3:{}", blake3::hash(&resp_raw).to_hex());
            layout_b_blobs
                .entry(resp_digest.clone())
                .or_insert_with(|| resp_raw.clone());
            run_layout_b_blobs
                .entry(resp_digest.clone())
                .or_insert(resp_raw);

            // Layout A full accumulated input for this LLM call
            let layout_a_input_json = Value::Array(
                history
                    .iter()
                    .map(|m| {
                        json!({
                            "role": m.role,
                            "kind": m.kind,
                            "content": m.content,
                        })
                    })
                    .collect(),
            );
            let layout_a_input_bytes = serde_json::to_vec(&layout_a_input_json).unwrap_or_default();
            let layout_a_input_str =
                String::from_utf8(layout_a_input_bytes.clone()).unwrap_or_default();

            // Check store content cap on BOTH gen_ai.input.messages and gen_ai.output.messages
            let cap = bundle.store_content_cap_bytes as usize;
            let (stored_input_str, input_truncated) = if layout_a_input_str.len() > cap {
                let retained = truncate_utf8_bytes(&layout_a_input_str, cap);
                truncated_records.push(TruncationRecord {
                    run_id: run.run_id.clone(),
                    turn_index: turn.turn_index,
                    field: "gen_ai.input.messages",
                    original_bytes: layout_a_input_str.len() as u64,
                    retained_bytes: retained.len() as u64,
                    cap_bytes: bundle.store_content_cap_bytes,
                });
                (retained, true)
            } else {
                (layout_a_input_str.clone(), false)
            };

            let raw_output_str = json!([{
                "role": turn.response_message.role,
                "kind": turn.response_message.kind,
                "content": turn.response_message.content,
            }])
            .to_string();
            let (stored_output_str, output_truncated) = if raw_output_str.len() > cap {
                let retained = truncate_utf8_bytes(&raw_output_str, cap);
                truncated_records.push(TruncationRecord {
                    run_id: run.run_id.clone(),
                    turn_index: turn.turn_index,
                    field: "gen_ai.output.messages",
                    original_bytes: raw_output_str.len() as u64,
                    retained_bytes: retained.len() as u64,
                    cap_bytes: bundle.store_content_cap_bytes,
                });
                (retained, true)
            } else {
                (raw_output_str, false)
            };
            let truncated = input_truncated || output_truncated;

            let retained_custom_attrs: Vec<&String> = run
                .custom_attributes
                .iter()
                .filter(|a| !dropped_attr_set.contains(a.as_str()))
                .collect();

            let span = json!({
                "trace_id": format!("otel-trace-{}", run.run_id),
                "span_id": format!("{}-turn-{:03}", run.run_id, turn.turn_index),
                "attributes": {
                    "gen_ai.operation.name": turn.operation,
                    "gen_ai.system": "onix.local",
                    "gen_ai.request.model": turn.model,
                    "gen_ai.agent.name": run.agent_name,
                    "gen_ai.tool.name": turn.tool_name,
                    "gen_ai.usage.input_tokens": turn.input_tokens,
                    "gen_ai.usage.output_tokens": turn.output_tokens,
                    "gen_ai.input.messages": stored_input_str,
                    "gen_ai.output.messages": stored_output_str,
                    "anthropic.content.truncated": truncated,
                    "trace_lab.run_id": run.run_id,
                    "trace_lab.source_kind": run.source_kind,
                    "trace_lab.source_commit": run.source_commit,
                    "trace_lab.turn_index": turn.turn_index,
                    "trace_lab.redacted": run.animus_default_redaction,
                    "trace_lab.retained_custom_attributes": retained_custom_attrs,
                },
                "ingested": !turn.dropped_by_best_effort_exporter,
            });

            if turn.dropped_by_best_effort_exporter {
                spans_dropped += 1;
            } else {
                spans_ingested += 1;
            }

            // Uncapped Layout A span record for Layout A vs B storage measurement
            let uncapped_layout_a_record = json!({
                "run_id": run.run_id,
                "turn_index": turn.turn_index,
                "gen_ai.operation.name": turn.operation,
                "gen_ai.request.model": turn.model,
                "gen_ai.input.messages": layout_a_input_json,
                "gen_ai.output.message": {
                    "role": turn.response_message.role,
                    "kind": turn.response_message.kind,
                    "content": turn.response_message.content,
                }
            });
            let uncapped_bytes = serde_json::to_vec(&uncapped_layout_a_record).unwrap_or_default();
            run_layout_a_bytes.extend_from_slice(&uncapped_bytes);
            run_layout_a_bytes.push(b'\n');
            layout_a_call_blobs.push((run.run_id.clone(), turn.turn_index, uncapped_bytes));

            // Layout B call record referencing earlier messages by content hash
            let call_refs = history_hashes.clone();
            layout_b_total_refs += call_refs.len() as u64 + 1;
            run_layout_b_calls.push(json!({
                "run_id": run.run_id,
                "turn_index": turn.turn_index,
                "operation": turn.operation,
                "model": turn.model,
                "input_refs": call_refs,
                "output_ref": resp_digest,
            }));
            layout_b_calls.push(LayoutBCallRecord {
                run_id: run.run_id.clone(),
                turn_index: turn.turn_index,
                operation: turn.operation.clone(),
                model: turn.model.clone(),
                input_refs: history_hashes.clone(),
                output_ref: resp_digest.clone(),
            });

            // Byte-for-byte rebuild check: Layout B -> rebuild full input -> compare to Layout A
            calls_checked_for_rebuild += 1;
            let rebuilt_msgs: Vec<Value> = history_hashes
                .iter()
                .filter_map(|h| layout_b_blobs.get(h))
                .filter_map(|b| serde_json::from_slice::<Value>(b).ok())
                .collect();
            let rebuilt_bytes = serde_json::to_vec(&Value::Array(rebuilt_msgs)).unwrap_or_default();
            if rebuilt_bytes == layout_a_input_bytes {
                calls_rebuilt_exact += 1;
            } else {
                rebuild_mismatches.push(RebuildMismatch {
                    run_id: run.run_id.clone(),
                    turn_index: turn.turn_index,
                    layout_a_blake3: blake3::hash(&layout_a_input_bytes).to_hex().to_string(),
                    layout_b_blake3: blake3::hash(&rebuilt_bytes).to_hex().to_string(),
                });
                violations.push((
                    "layout-b-rebuild-mismatch",
                    format!(
                        "run {} turn {} failed byte-for-byte rebuild",
                        run.run_id, turn.turn_index
                    ),
                ));
            }

            // Local JSONL append-only journal entry (stores only delta messages for this turn)
            let local_entry = serde_json::to_vec(&json!({
                "run_id": run.run_id,
                "turn_index": turn.turn_index,
                "new_messages": turn.new_messages.iter().map(|m| json!({"role": m.role, "kind": m.kind, "content": m.content})).collect::<Vec<_>>(),
                "response_message": {
                    "role": turn.response_message.role,
                    "kind": turn.response_message.kind,
                    "content": turn.response_message.content,
                }
            }))
            .unwrap_or_default();
            local_jsonl_records.push((run.run_id.clone(), turn.turn_index, local_entry));

            layout_a_spans.push(span);

            // Append model response to conversation history for next turn
            history.push(turn.response_message.clone());
            history_hashes.push(resp_digest);
        }

        let run_layout_b_serial = serialize_layout_b(&run_layout_b_blobs, &run_layout_b_calls);
        let a_comp = compress_lz77(&run_layout_a_bytes);
        let b_comp = compress_lz77(&run_layout_b_serial);
        let a_raw_len = run_layout_a_bytes.len() as u64;
        let b_raw_len = run_layout_b_serial.len() as u64;
        let a_comp_len = a_comp.len() as u64;
        let b_comp_len = b_comp.len() as u64;

        per_run_storage.push(PerRunStorageRow {
            run_id: run.run_id.clone(),
            source_kind: run.source_kind.clone(),
            turn_count: run.turns.len() as u64,
            layout_a_raw_bytes: a_raw_len,
            layout_b_raw_bytes: b_raw_len,
            raw_ratio_a_over_b: ratio_round4(a_raw_len, b_raw_len),
            layout_a_compressed_bytes: a_comp_len,
            layout_b_compressed_bytes: b_comp_len,
            compressed_ratio_a_over_b: ratio_round4(a_comp_len, b_comp_len),
        });
    }

    // Aggregate raw + compressed bytes across the whole sample, verifying lossless decompression
    let mut all_layout_a_raw = Vec::new();
    for (_, _, b) in &layout_a_call_blobs {
        all_layout_a_raw.extend_from_slice(b);
        all_layout_a_raw.push(b'\n');
    }
    let all_layout_b_calls_json: Vec<Value> = layout_b_calls
        .iter()
        .map(|call| {
            json!({
                "run_id": call.run_id,
                "turn_index": call.turn_index,
                "operation": call.operation,
                "model": call.model,
                "input_refs": call.input_refs,
                "output_ref": call.output_ref,
            })
        })
        .collect();
    let all_layout_b_raw = serialize_layout_b(&layout_b_blobs, &all_layout_b_calls_json);

    let mut all_local_jsonl_raw = Vec::new();
    for (_, _, b) in &local_jsonl_records {
        all_local_jsonl_raw.extend_from_slice(b);
        all_local_jsonl_raw.push(b'\n');
    }

    let comp_a = compress_lz77(&all_layout_a_raw);
    let comp_b = compress_lz77(&all_layout_b_raw);
    let comp_local = compress_lz77(&all_local_jsonl_raw);

    let compression_round_trip_verified = decompress_lz77(&comp_a).ok().as_deref()
        == Some(all_layout_a_raw.as_slice())
        && decompress_lz77(&comp_b).ok().as_deref() == Some(all_layout_b_raw.as_slice())
        && decompress_lz77(&comp_local).ok().as_deref() == Some(all_local_jsonl_raw.as_slice());

    if !compression_round_trip_verified {
        violations.push((
            "compression-round-trip-failed",
            "LZ77 lossless decompression verification failed".into(),
        ));
    }

    // Execute deterministic keyword search across Layout A, Layout B, and Local JSONL
    let mut query_results = Vec::with_capacity(bundle.queries.len());
    let mut sh_latencies = Vec::with_capacity(bundle.queries.len());
    let mut local_latencies = Vec::with_capacity(bundle.queries.len());
    let mut layout_b_latencies = Vec::with_capacity(bundle.queries.len());

    let mut sorted_queries = bundle.queries.clone();
    sorted_queries.sort_by(|a, b| a.query_id.cmp(&b.query_id));

    for q in &sorted_queries {
        let needle = q.keyword.to_ascii_lowercase();

        // Scan Layout A: must scan every call's full input/output payload
        let mut a_bytes_scanned = 0u64;
        let mut a_hit_runs: BTreeSet<String> = BTreeSet::new();
        for (run_id, _, blob) in &layout_a_call_blobs {
            a_bytes_scanned += blob.len() as u64;
            if String::from_utf8_lossy(blob)
                .to_ascii_lowercase()
                .contains(&needle)
            {
                a_hit_runs.insert(run_id.clone());
            }
        }

        // Scan Layout B: scan each unique content-addressed blob ONCE, then resolve owning runs via refs
        let mut b_bytes_scanned = 0u64;
        let mut matched_hashes: BTreeSet<String> = BTreeSet::new();
        for (hash, blob) in &layout_b_blobs {
            b_bytes_scanned += blob.len() as u64;
            if String::from_utf8_lossy(blob)
                .to_ascii_lowercase()
                .contains(&needle)
            {
                matched_hashes.insert(hash.clone());
            }
        }
        let mut b_hit_runs: BTreeSet<String> = BTreeSet::new();
        for call in &layout_b_calls {
            if matched_hashes.contains(&call.output_ref)
                || call.input_refs.iter().any(|h| matched_hashes.contains(h))
            {
                b_hit_runs.insert(call.run_id.clone());
            }
        }

        // Scan Local JSONL: scan each delta turn record once
        let mut local_bytes_scanned = 0u64;
        let mut local_hit_runs: BTreeSet<String> = BTreeSet::new();
        for (run_id, _, blob) in &local_jsonl_records {
            local_bytes_scanned += blob.len() as u64;
            if String::from_utf8_lossy(blob)
                .to_ascii_lowercase()
                .contains(&needle)
            {
                local_hit_runs.insert(run_id.clone());
            }
        }

        let hit_set_parity = a_hit_runs == b_hit_runs && b_hit_runs == local_hit_runs;
        if !hit_set_parity {
            violations.push((
                "query-parity-mismatch",
                format!(
                    "query {} produced mismatched hit sets across layouts",
                    q.query_id
                ),
            ));
        }

        sh_latencies.push(q.self_hosted_store_latency_us);
        local_latencies.push(q.local_jsonl_latency_us);
        layout_b_latencies.push(q.layout_b_latency_us);

        query_results.push(QueryComparisonRow {
            query_id: q.query_id.clone(),
            keyword: q.keyword.clone(),
            hit_count_layout_a: a_hit_runs.len() as u64,
            hit_count_layout_b: b_hit_runs.len() as u64,
            hit_count_local_jsonl: local_hit_runs.len() as u64,
            hit_set_parity,
            layout_a_bytes_scanned: a_bytes_scanned,
            layout_b_bytes_scanned: b_bytes_scanned,
            local_jsonl_bytes_scanned: local_bytes_scanned,
            scan_ratio_a_over_b: ratio_round4(a_bytes_scanned, b_bytes_scanned),
            self_hosted_store_latency_us: q.self_hosted_store_latency_us,
            local_jsonl_latency_us: q.local_jsonl_latency_us,
            layout_b_latency_us: q.layout_b_latency_us,
        });
    }

    let issue_1_full_trial_bodies_recoverable = truncated_records.is_empty() && spans_dropped == 0;

    let preserved_fields = vec![
        "gen_ai.operation.name".into(),
        "gen_ai.system".into(),
        "gen_ai.request.model".into(),
        "gen_ai.agent.name".into(),
        "gen_ai.tool.name".into(),
        "gen_ai.usage.input_tokens".into(),
        "gen_ai.usage.output_tokens".into(),
        "gen_ai.output.messages".into(),
        "trace_lab.run_id".into(),
        "trace_lab.source_kind".into(),
        "trace_lab.source_commit".into(),
        "trace_lab.turn_index".into(),
        "trace_lab.redacted".into(),
    ];

    let otlp_spans_json = json!({
        "schema": OTEL_SPANS_SCHEMA,
        "experiment_id": bundle.experiment_id,
        "semantic_conventions_genai_rev": bundle.semantic_conventions_genai_rev,
        "target_store": bundle.target_store.as_str(),
        "target_endpoint": bundle.target_endpoint,
        "spans": layout_a_spans,
    });

    let layout_b_manifest_json = json!({
        "schema": "trace-lab.layout-b-content-addressed.v1",
        "experiment_id": bundle.experiment_id,
        "unique_blob_count": layout_b_blobs.len(),
        "total_references": layout_b_total_refs,
        "blob_digests": layout_b_blobs.keys().collect::<Vec<_>>(),
        "calls": all_layout_b_calls_json,
    });

    let layout_a_total_raw_bytes = all_layout_a_raw.len() as u64;
    let layout_b_total_raw_bytes = all_layout_b_raw.len() as u64;
    let layout_a_total_compressed_bytes = comp_a.len() as u64;
    let layout_b_total_compressed_bytes = comp_b.len() as u64;

    let primary_issue = violations.first().map(|(c, _)| *c);
    let valid = violations.is_empty();

    OtelEvaluation {
        valid,
        primary_issue,
        violations,
        experiment_id: bundle.experiment_id.clone(),
        default_off: bundle.default_off,
        production_capture_enabled: bundle.production_capture_enabled,
        hosted_saas_used: bundle.hosted_saas_used,
        target_store: bundle.target_store.as_str(),
        target_transport: bundle.target_store.otlp_transport(),
        target_endpoint: bundle.target_endpoint.clone(),
        store_version_pin: bundle.store_version_pin.clone(),
        semantic_conventions_genai_rev: bundle.semantic_conventions_genai_rev.clone(),
        hardware_profile: bundle.hardware_profile.clone(),
        store_content_cap_bytes: bundle.store_content_cap_bytes,
        store_supports_native_layout_b: bundle.store_supports_native_layout_b,
        spans_exported,
        spans_ingested,
        spans_dropped,
        drop_rate: ratio_round4(spans_dropped, spans_exported),
        preserved_fields,
        dropped_fields,
        truncated_records,
        redacted_runs,
        issue_1_full_trial_bodies_recoverable,
        per_run_storage,
        layout_a_total_raw_bytes,
        layout_b_total_raw_bytes,
        layout_a_total_compressed_bytes,
        layout_b_total_compressed_bytes,
        local_jsonl_total_raw_bytes: all_local_jsonl_raw.len() as u64,
        local_jsonl_total_compressed_bytes: comp_local.len() as u64,
        raw_ratio_a_over_b: ratio_round4(layout_a_total_raw_bytes, layout_b_total_raw_bytes),
        compressed_ratio_a_over_b: ratio_round4(
            layout_a_total_compressed_bytes,
            layout_b_total_compressed_bytes,
        ),
        compression_round_trip_verified,
        layout_b_unique_blobs: layout_b_blobs.len() as u64,
        layout_b_total_refs,
        calls_checked_for_rebuild,
        calls_rebuilt_exact,
        rebuild_mismatches,
        query_results,
        self_hosted_latency_stats_us: U64Stats::compute(&sh_latencies),
        local_jsonl_latency_stats_us: U64Stats::compute(&local_latencies),
        layout_b_latency_stats_us: U64Stats::compute(&layout_b_latencies),
        otlp_spans_json,
        layout_b_manifest_json,
    }
}

fn serialize_layout_b(blobs: &BTreeMap<String, Vec<u8>>, calls: &[Value]) -> Vec<u8> {
    let mut blob_map = serde_json::Map::with_capacity(blobs.len());
    for (k, v) in blobs {
        let parsed = serde_json::from_slice::<Value>(v)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(v).into_owned()));
        blob_map.insert(k.clone(), parsed);
    }
    serde_json::to_vec(&json!({
        "blobs": blob_map,
        "calls": calls,
    }))
    .unwrap_or_default()
}

impl OtelEvaluation {
    pub fn report_json(&self) -> Value {
        let violations_json: Vec<Value> = self
            .violations
            .iter()
            .map(|(c, d)| json!({"code": c, "detail": d}))
            .collect();
        let mismatch_json: Vec<Value> = self
            .rebuild_mismatches
            .iter()
            .map(|m| {
                json!({
                    "run_id": m.run_id,
                    "turn_index": m.turn_index,
                    "layout_a_blake3": m.layout_a_blake3,
                    "layout_b_blake3": m.layout_b_blake3,
                })
            })
            .collect();

        json!({
            "schema": OTEL_REPORT_SCHEMA,
            "experiment_id": self.experiment_id,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "violations": violations_json,
            "policy": {
                "default_off": self.default_off,
                "production_capture_enabled": self.production_capture_enabled,
                "hosted_saas_used": self.hosted_saas_used,
            },
            "store_under_test": {
                "target_store": self.target_store,
                "transport": self.target_transport,
                "endpoint": self.target_endpoint,
                "store_version_pin": self.store_version_pin,
                "semantic_conventions_genai_rev": self.semantic_conventions_genai_rev,
                "hardware_profile": self.hardware_profile,
                "store_content_cap_bytes": self.store_content_cap_bytes,
                "native_layout_b_supported": self.store_supports_native_layout_b,
            },
            "ingestion_and_fidelity": {
                "spans_exported": self.spans_exported,
                "spans_ingested": self.spans_ingested,
                "spans_dropped": self.spans_dropped,
                "drop_rate": self.drop_rate,
                "preserved_fields": self.preserved_fields,
                "dropped_fields": self.dropped_fields,
                "truncated_records_count": self.truncated_records.len(),
                "truncated_records": self.truncated_records.iter().map(TruncationRecord::to_json).collect::<Vec<_>>(),
                "animus_redacted_runs": self.redacted_runs,
                "issue_1_full_trial_bodies_recoverable": self.issue_1_full_trial_bodies_recoverable,
            },
            "storage_layout_arm": {
                "compression_algorithm": COMPRESSION_ALGO_ID,
                "compression_round_trip_verified": self.compression_round_trip_verified,
                "layout_a_total_raw_bytes": self.layout_a_total_raw_bytes,
                "layout_b_total_raw_bytes": self.layout_b_total_raw_bytes,
                "local_jsonl_total_raw_bytes": self.local_jsonl_total_raw_bytes,
                "raw_ratio_a_over_b": self.raw_ratio_a_over_b,
                "layout_a_total_compressed_bytes": self.layout_a_total_compressed_bytes,
                "layout_b_total_compressed_bytes": self.layout_b_total_compressed_bytes,
                "local_jsonl_total_compressed_bytes": self.local_jsonl_total_compressed_bytes,
                "compressed_ratio_a_over_b": self.compressed_ratio_a_over_b,
                "layout_b_unique_blobs": self.layout_b_unique_blobs,
                "layout_b_total_refs": self.layout_b_total_refs,
                "calls_checked_for_rebuild": self.calls_checked_for_rebuild,
                "calls_rebuilt_exact": self.calls_rebuilt_exact,
                "rebuild_mismatches": mismatch_json,
                "per_run_storage": self.per_run_storage.iter().map(PerRunStorageRow::to_json).collect::<Vec<_>>(),
                "trajectory_store_spec_note": "No public JudgmentLabs TrajectoryStore spec or repository existed on 22 Nov 2026; Layout B is measured independently as a flat-file content-addressed layout.",
            },
            "search_benchmark": {
                "hardware_profile": self.hardware_profile,
                "self_hosted_store_latency_us": self.self_hosted_latency_stats_us.as_ref().map(U64Stats::to_json),
                "local_jsonl_latency_us": self.local_jsonl_latency_stats_us.as_ref().map(U64Stats::to_json),
                "layout_b_latency_us": self.layout_b_latency_stats_us.as_ref().map(U64Stats::to_json),
                "queries": self.query_results.iter().map(QueryComparisonRow::to_json).collect::<Vec<_>>(),
            },
            "non_gating_claims": [
                "Anthropic, Langfuse, Arize Phoenix, Elastic, Dynatrace, and stretchcloud product descriptions are quoted strictly as their claims, not acceptance gates.",
                "JudgmentLabs claims of 70x storage reduction, 50x less data scanned, and 25-40x faster search are unverified third-party claims and are NOT acceptance targets."
            ],
            "scope_boundary": "Default-off local self-hosted measurement only; does not alter trace-lab#1 or trace-lab#2 acceptance criteria or make an OTel pipeline a prerequisite."
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# Self-Hosted OTel GenAI Store Benchmark (`{}`)",
            self.experiment_id
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Store under test: `{}` (`{}`) at `{}` (`native_layout_b_supported = {}`)",
            self.target_store,
            self.store_version_pin,
            self.target_endpoint,
            self.store_supports_native_layout_b
        );
        let _ = writeln!(
            s,
            "- Semantic conventions pin: `{}` | Hardware: `{}`",
            self.semantic_conventions_genai_rev, self.hardware_profile
        );
        let _ = writeln!(
            s,
            "- Ingestion accounting: `exported = {}`, `ingested = {}`, `dropped = {}` (`drop_rate = {:.4}`)",
            self.spans_exported, self.spans_ingested, self.spans_dropped, self.drop_rate
        );
        let _ = writeln!(
            s,
            "- Large-body cap (`{} B`): `truncated_records = {}`, `issue_1_full_trial_bodies_recoverable = {}`",
            self.store_content_cap_bytes,
            self.truncated_records.len(),
            self.issue_1_full_trial_bodies_recoverable
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "## Storage-Layout Arm (Layout A Full Context vs Layout B Content-Addressed)"
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Compression: `{}` (`lossless_round_trip = {}`)",
            COMPRESSION_ALGO_ID, self.compression_round_trip_verified
        );
        let _ = writeln!(
            s,
            "- Raw bytes: Layout A `{} B` vs Layout B `{} B` (`{:.2}x`), Local JSONL `{} B`",
            self.layout_a_total_raw_bytes,
            self.layout_b_total_raw_bytes,
            self.raw_ratio_a_over_b,
            self.local_jsonl_total_raw_bytes
        );
        let _ = writeln!(
            s,
            "- Compressed bytes: Layout A `{} B` vs Layout B `{} B` (`{:.2}x`), Local JSONL `{} B`",
            self.layout_a_total_compressed_bytes,
            self.layout_b_total_compressed_bytes,
            self.compressed_ratio_a_over_b,
            self.local_jsonl_total_compressed_bytes
        );
        let _ = writeln!(
            s,
            "- Byte-for-byte call input rebuild: `{}/{}` exact (`mismatches = {}`)",
            self.calls_rebuilt_exact,
            self.calls_checked_for_rebuild,
            self.rebuild_mismatches.len()
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| Run | Source | Turns | Layout A Raw (B) | Layout B Raw (B) | Raw Ratio | Layout A Comp (B) | Layout B Comp (B) | Comp Ratio |"
        );
        let _ = writeln!(
            s,
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for r in &self.per_run_storage {
            let _ = writeln!(
                s,
                "| `{}` | `{}` | {} | {} | {} | {:.2}x | {} | {} | {:.2}x |",
                r.run_id,
                r.source_kind,
                r.turn_count,
                r.layout_a_raw_bytes,
                r.layout_b_raw_bytes,
                r.raw_ratio_a_over_b,
                r.layout_a_compressed_bytes,
                r.layout_b_compressed_bytes,
                r.compressed_ratio_a_over_b
            );
        }
        let _ = writeln!(s);
        let _ = writeln!(s, "## Pre-Declared Keyword Search Comparison");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| Query | Keyword | Hits | Layout A Scan (B) | Layout B Scan (B) | Scan Ratio | Store Latency (us) | Local JSONL (us) | Layout B (us) |"
        );
        let _ = writeln!(
            s,
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for q in &self.query_results {
            let _ = writeln!(
                s,
                "| `{}` | `{}` | {} | {} | {} | {:.2}x | {} | {} | {} |",
                q.query_id,
                q.keyword,
                q.hit_count_layout_a,
                q.layout_a_bytes_scanned,
                q.layout_b_bytes_scanned,
                q.scan_ratio_a_over_b,
                q.self_hosted_store_latency_us,
                q.local_jsonl_latency_us,
                q.layout_b_latency_us
            );
        }
        let _ = writeln!(s);
        let _ = writeln!(s, "## Non-Gating Claims & Scope Boundary");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "Hosted SaaS (Langfuse Cloud, Phoenix Cloud, LangSmith, Judgment Cloud) is excluded. Third-party claims (including JudgmentLabs 70x/50x/25-40x figures) are non-gating context only; a slower or lossier store is a complete result. This measurement does not change `trace-lab#1` or `trace-lab#2` acceptance."
        );
        s
    }
}

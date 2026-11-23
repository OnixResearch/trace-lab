use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use crate::common::{COMPRESSION_ALGO_ID, compress_lz77, decompress_lz77, ratio_round4};
use crate::perfetto::types::PerfettoCompareBundle;

pub const BROWSE_COMPARISON_SCHEMA: &str = "trace-lab.perfetto-browse-comparison.v1";

#[derive(Clone, Debug)]
pub struct PerfettoEvaluation {
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<(&'static str, String)>,
    pub experiment_id: String,
    pub run_id: String,
    pub known_failed_step_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub hosted_upload_required: bool,
    pub root_required: bool,
    pub uses_flux_profiler: bool,
    pub uses_intel_pt: bool,
    pub local_viewer: String,
    pub phoenix_setup_ref: String,
    pub dreamcoder_column_status: String,
    pub exported_span_count: u64,
    pub spans_with_step_id: u64,
    pub exported_event_count: u64,
    pub trace_event_schema_valid: bool,
    pub failed_step_locatable_in_perfetto: bool,
    pub matching_perfetto_events: Vec<String>,
    pub perfetto_on_disk_bytes: u64,
    pub perfetto_compressed_bytes: u64,
    pub perfetto_compression_verified: bool,
    pub perfetto_trace_bytes: Vec<u8>,
    pub perfetto_time_to_open_ms: u64,
    pub perfetto_triage_time_ms: u64,
    pub perfetto_completeness: f64,
    pub phoenix_time_to_open_ms: u64,
    pub phoenix_triage_time_ms: u64,
    pub phoenix_on_disk_bytes: u64,
    pub phoenix_failed_step_findable: bool,
    pub phoenix_completeness: f64,
    pub jsonl_time_to_open_ms: u64,
    pub jsonl_triage_time_ms: u64,
    pub jsonl_on_disk_bytes: u64,
    pub jsonl_failed_step_findable: bool,
    pub jsonl_completeness: f64,
    pub size_ratio_perfetto_vs_jsonl: f64,
    pub size_ratio_perfetto_vs_phoenix: f64,
    pub perfetto_easy: String,
    pub perfetto_missing: String,
    pub phoenix_easy: String,
    pub phoenix_missing: String,
    pub jsonl_easy: String,
    pub jsonl_missing: String,
    pub host_results_json: Vec<Value>,
}

// r[impl tracelab.perfetto-browse-compare.export]
// r[impl tracelab.perfetto-browse-compare.comparison]
pub fn evaluate(bundle: &PerfettoCompareBundle) -> PerfettoEvaluation {
    let mut violations: Vec<(&'static str, String)> = Vec::new();
    if !bundle.default_off {
        violations.push((
            "policy-violation",
            "default_off must be true; Perfetto export stays off unless explicitly enabled".into(),
        ));
    }
    if bundle.production_capture_enabled {
        violations.push((
            "policy-violation",
            "production_capture_enabled must be false".into(),
        ));
    }
    if bundle.hosted_upload_required {
        violations.push((
            "policy-violation",
            "hosted_upload_required must be false; local viewer only".into(),
        ));
    }
    if bundle.root_required {
        violations.push((
            "policy-violation",
            "root_required must be false; no-root local trace export required".into(),
        ));
    }
    if bundle.uses_flux_profiler || bundle.uses_intel_pt {
        violations.push((
            "policy-violation",
            "must not depend on Aspen x86_64-only flux-profiler or Intel PT".into(),
        ));
    }

    // Collect distinct processes and threads in deterministic order
    let mut pids: BTreeMap<u64, String> = BTreeMap::new();
    let mut threads: BTreeMap<(u64, u64), String> = BTreeMap::new();
    for sp in &bundle.spans {
        pids.entry(sp.pid)
            .or_insert_with(|| format!("trace-lab-agent-{}", sp.pid));
        threads
            .entry((sp.pid, sp.tid))
            .or_insert_with(|| sp.thread_name.clone());
    }

    let mut events: Vec<Value> = Vec::new();
    for (pid, pname) in &pids {
        events.push(json!({
            "name": "process_name",
            "ph": "M",
            "pid": pid,
            "tid": 0,
            "args": { "name": pname },
        }));
    }
    for ((pid, tid), tname) in &threads {
        events.push(json!({
            "name": "thread_name",
            "ph": "M",
            "pid": pid,
            "tid": tid,
            "args": { "name": tname },
        }));
    }

    let mut sorted_spans = bundle.spans.clone();
    sorted_spans.sort_by(|a, b| a.start_us.cmp(&b.start_us).then(a.span_id.cmp(&b.span_id)));

    let mut spans_with_step_id = 0u64;
    for sp in &sorted_spans {
        let mut args = Map::new();
        args.insert("run_id".into(), json!(sp.run_id));
        if let Some(ref sid) = sp.step_id {
            spans_with_step_id += 1;
            args.insert("step_id".into(), json!(sid));
        }
        args.insert("span_id".into(), json!(sp.span_id));
        if let Some(ref parent) = sp.parent_span_id {
            args.insert("parent_span_id".into(), json!(parent));
        }
        args.insert("status".into(), json!(sp.status));
        if let Some(ref fc) = sp.failure_class {
            args.insert("failure_class".into(), json!(fc));
        }

        events.push(json!({
            "name": sp.name,
            "cat": sp.cat,
            "ph": "X",
            "ts": sp.start_us,
            "dur": sp.dur_us,
            "pid": sp.pid,
            "tid": sp.tid,
            "args": Value::Object(args.clone()),
        }));

        if sp.status == "failed" {
            events.push(json!({
                "name": format!("FAILED: {}", sp.name),
                "cat": "trace_lab.failure",
                "ph": "i",
                "s": "t",
                "ts": sp.start_us.saturating_add(sp.dur_us),
                "pid": sp.pid,
                "tid": sp.tid,
                "args": Value::Object(args),
            }));
        }
    }

    let perfetto_trace_json = json!({
        "traceEvents": events,
        "displayTimeUnit": "ms",
        "otherData": {
            "experiment_id": bundle.experiment_id,
            "run_id": bundle.run_id,
            "format": "chrome-perfetto-trace-event-json-v1",
            "local_only": true,
            "not_build_or_replay_evidence": true,
        }
    });

    let perfetto_trace_bytes = serde_json::to_vec_pretty(&perfetto_trace_json).unwrap_or_default();
    let compressed = compress_lz77(&perfetto_trace_bytes);
    let perfetto_compression_verified =
        decompress_lz77(&compressed).ok().as_deref() == Some(perfetto_trace_bytes.as_slice());

    // Round-trip parse and validate Perfetto Trace Event schema + locate known failed step
    let (trace_event_schema_valid, matching_perfetto_events) = validate_and_query_perfetto_trace(
        &perfetto_trace_bytes,
        &bundle.run_id,
        &bundle.known_failed_step_id,
    );
    if !trace_event_schema_valid {
        violations.push((
            "invalid-perfetto-trace",
            "exported Perfetto JSON failed trace-event schema validation".into(),
        ));
    }

    let failed_step_locatable_in_perfetto = !matching_perfetto_events.is_empty();
    let perfetto_on_disk_bytes = perfetto_trace_bytes.len() as u64;
    let perfetto_compressed_bytes = compressed.len() as u64;

    let perfetto_completeness = ratio_round4(
        bundle.perfetto_local.visible_fields_count,
        bundle.perfetto_local.total_agent_fields_count,
    );
    let phoenix_completeness = ratio_round4(
        bundle.phoenix_self_host.visible_fields_count,
        bundle.phoenix_self_host.total_agent_fields_count,
    );
    let jsonl_completeness = ratio_round4(
        bundle.cli_raw_jsonl.visible_fields_count,
        bundle.cli_raw_jsonl.total_agent_fields_count,
    );

    let host_results_json: Vec<Value> = bundle
        .host_results
        .iter()
        .map(|h| {
            json!({
                "host_id": h.host_id,
                "arch": h.arch,
                "os": h.os,
                "local_export_works": h.local_export_works,
                "trace_processor_checked": h.trace_processor_checked,
                "note": h.note,
            })
        })
        .collect();

    let primary_issue = violations.first().map(|(c, _)| *c);
    let valid = violations.is_empty();

    PerfettoEvaluation {
        valid,
        primary_issue,
        violations,
        experiment_id: bundle.experiment_id.clone(),
        run_id: bundle.run_id.clone(),
        known_failed_step_id: bundle.known_failed_step_id.clone(),
        default_off: bundle.default_off,
        production_capture_enabled: bundle.production_capture_enabled,
        hosted_upload_required: bundle.hosted_upload_required,
        root_required: bundle.root_required,
        uses_flux_profiler: bundle.uses_flux_profiler,
        uses_intel_pt: bundle.uses_intel_pt,
        local_viewer: bundle.local_viewer.clone(),
        phoenix_setup_ref: bundle.phoenix_setup_ref.clone(),
        dreamcoder_column_status: bundle.dreamcoder_column_status.clone(),
        exported_span_count: bundle.spans.len() as u64,
        spans_with_step_id,
        exported_event_count: perfetto_trace_json["traceEvents"]
            .as_array()
            .map_or(0, |a| a.len() as u64),
        trace_event_schema_valid,
        failed_step_locatable_in_perfetto,
        matching_perfetto_events,
        perfetto_on_disk_bytes,
        perfetto_compressed_bytes,
        perfetto_compression_verified,
        perfetto_trace_bytes,
        perfetto_time_to_open_ms: bundle.perfetto_local.time_to_open_ms,
        perfetto_triage_time_ms: bundle.perfetto_local.triage_time_ms,
        perfetto_completeness,
        phoenix_time_to_open_ms: bundle.phoenix_self_host.time_to_open_ms,
        phoenix_triage_time_ms: bundle.phoenix_self_host.triage_time_ms,
        phoenix_on_disk_bytes: bundle.phoenix_self_host.on_disk_bytes,
        phoenix_failed_step_findable: bundle.phoenix_self_host.failed_step_findable_by_shared_id,
        phoenix_completeness,
        jsonl_time_to_open_ms: bundle.cli_raw_jsonl.time_to_open_ms,
        jsonl_triage_time_ms: bundle.cli_raw_jsonl.triage_time_ms,
        jsonl_on_disk_bytes: bundle.cli_raw_jsonl.on_disk_bytes,
        jsonl_failed_step_findable: bundle.cli_raw_jsonl.failed_step_findable_by_shared_id,
        jsonl_completeness,
        size_ratio_perfetto_vs_jsonl: ratio_round4(
            perfetto_on_disk_bytes,
            bundle.cli_raw_jsonl.on_disk_bytes,
        ),
        size_ratio_perfetto_vs_phoenix: ratio_round4(
            perfetto_on_disk_bytes,
            bundle.phoenix_self_host.on_disk_bytes,
        ),
        perfetto_easy: bundle.perfetto_local.qualitative_easy.clone(),
        perfetto_missing: bundle.perfetto_local.qualitative_missing.clone(),
        phoenix_easy: bundle.phoenix_self_host.qualitative_easy.clone(),
        phoenix_missing: bundle.phoenix_self_host.qualitative_missing.clone(),
        jsonl_easy: bundle.cli_raw_jsonl.qualitative_easy.clone(),
        jsonl_missing: bundle.cli_raw_jsonl.qualitative_missing.clone(),
        host_results_json,
    }
}

fn validate_and_query_perfetto_trace(
    bytes: &[u8],
    run_id: &str,
    failed_step_id: &str,
) -> (bool, Vec<String>) {
    let Ok(parsed) = serde_json::from_slice::<Value>(bytes) else {
        return (false, Vec::new());
    };
    let Some(events) = parsed.get("traceEvents").and_then(Value::as_array) else {
        return (false, Vec::new());
    };
    let mut matches = Vec::new();
    for ev in events {
        let Some(obj) = ev.as_object() else {
            return (false, Vec::new());
        };
        let Some(name) = obj.get("name").and_then(Value::as_str) else {
            return (false, Vec::new());
        };
        let Some(ph) = obj.get("ph").and_then(Value::as_str) else {
            return (false, Vec::new());
        };
        if obj.get("pid").and_then(Value::as_u64).is_none()
            || obj.get("tid").and_then(Value::as_u64).is_none()
        {
            return (false, Vec::new());
        }
        match ph {
            "M" => {}
            "X" => {
                if obj.get("ts").and_then(Value::as_u64).is_none()
                    || obj.get("dur").and_then(Value::as_u64).is_none()
                {
                    return (false, Vec::new());
                }
            }
            "i" => {
                if obj.get("ts").and_then(Value::as_u64).is_none() {
                    return (false, Vec::new());
                }
            }
            _ => return (false, Vec::new()),
        }

        if ph == "X"
            && let Some(args) = obj.get("args").and_then(Value::as_object)
            && args.get("run_id").and_then(Value::as_str) == Some(run_id)
            && args.get("step_id").and_then(Value::as_str) == Some(failed_step_id)
            && args.get("status").and_then(Value::as_str) == Some("failed")
        {
            matches.push(name.to_owned());
        }
    }
    (true, matches)
}

impl PerfettoEvaluation {
    pub fn report_json(&self) -> Value {
        let violations_json: Vec<Value> = self
            .violations
            .iter()
            .map(|(c, d)| json!({"code": c, "detail": d}))
            .collect();

        json!({
            "schema": BROWSE_COMPARISON_SCHEMA,
            "experiment_id": self.experiment_id,
            "run_id": self.run_id,
            "known_failed_step_id": self.known_failed_step_id,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "violations": violations_json,
            "protocol": {
                "default_off": self.default_off,
                "exporter_enabled": true,
                "production_capture_enabled": self.production_capture_enabled,
                "hosted_upload_required": self.hosted_upload_required,
                "root_required": self.root_required,
                "uses_flux_profiler": self.uses_flux_profiler,
                "uses_intel_pt": self.uses_intel_pt,
                "artifact_format": "chrome-perfetto-trace-event-json-v1 (trace.perfetto.json)",
                "local_viewer": self.local_viewer,
                "phoenix_setup_ref": self.phoenix_setup_ref,
            },
            "perfetto_export": {
                "exported_span_count": self.exported_span_count,
                "spans_with_step_id": self.spans_with_step_id,
                "exported_event_count": self.exported_event_count,
                "trace_event_schema_valid": self.trace_event_schema_valid,
                "failed_step_locatable_in_perfetto": self.failed_step_locatable_in_perfetto,
                "matching_perfetto_events": self.matching_perfetto_events,
                "on_disk_bytes": self.perfetto_on_disk_bytes,
                "compressed_bytes": self.perfetto_compressed_bytes,
                "compression_algorithm": COMPRESSION_ALGO_ID,
                "compression_verified": self.perfetto_compression_verified,
            },
            "browse_comparison": {
                "perfetto_local": {
                    "time_to_open_ms": self.perfetto_time_to_open_ms,
                    "triage_time_ms": self.perfetto_triage_time_ms,
                    "on_disk_bytes": self.perfetto_on_disk_bytes,
                    "failed_step_findable_by_shared_id": self.failed_step_locatable_in_perfetto,
                    "completeness_score": self.perfetto_completeness,
                    "requires_network_or_cloud": false,
                    "qualitative_easy": self.perfetto_easy,
                    "qualitative_missing": self.perfetto_missing,
                },
                "phoenix_self_host": {
                    "time_to_open_ms": self.phoenix_time_to_open_ms,
                    "triage_time_ms": self.phoenix_triage_time_ms,
                    "on_disk_bytes": self.phoenix_on_disk_bytes,
                    "failed_step_findable_by_shared_id": self.phoenix_failed_step_findable,
                    "completeness_score": self.phoenix_completeness,
                    "requires_network_or_cloud": false,
                    "qualitative_easy": self.phoenix_easy,
                    "qualitative_missing": self.phoenix_missing,
                },
                "cli_raw_jsonl": {
                    "time_to_open_ms": self.jsonl_time_to_open_ms,
                    "triage_time_ms": self.jsonl_triage_time_ms,
                    "on_disk_bytes": self.jsonl_on_disk_bytes,
                    "failed_step_findable_by_shared_id": self.jsonl_failed_step_findable,
                    "completeness_score": self.jsonl_completeness,
                    "requires_network_or_cloud": false,
                    "qualitative_easy": self.jsonl_easy,
                    "qualitative_missing": self.jsonl_missing,
                },
                "dreamcoder_optional_column": {
                    "status": self.dreamcoder_column_status,
                    "eula_accepted": false,
                    "account_created": false,
                    "note": "Closed-source proprietary EULA v1.1; not required to close trace-lab#5.",
                },
                "size_ratio_perfetto_vs_jsonl": self.size_ratio_perfetto_vs_jsonl,
                "size_ratio_perfetto_vs_phoenix": self.size_ratio_perfetto_vs_phoenix,
            },
            "host_results": self.host_results_json,
            "scope_boundary": "This comparison does NOT change the acceptance criteria of trace-lab#3 or trace-lab#4. A local Perfetto/.pftrace artifact is NOT a substitute for trace-lab#3's store, large-body, or search-latency measurements, and is NOT build evidence, replay evidence, or a deterministic execution record."
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# Local Perfetto Browse View Comparison (`{}`)",
            self.experiment_id
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Run: `{}` | Known failed step: `{}` | Local viewer: `{}`",
            self.run_id, self.known_failed_step_id, self.local_viewer
        );
        let _ = writeln!(
            s,
            "- Exported Perfetto file: `trace.perfetto.json` (`{} B` raw / `{} B` compressed, `schema_valid = {}`, `failed_step_locatable = {}`)",
            self.perfetto_on_disk_bytes,
            self.perfetto_compressed_bytes,
            self.trace_event_schema_valid,
            self.failed_step_locatable_in_perfetto
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Browse-Surface Comparison");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| View | Time to Open (ms) | Triage Time (ms) | On-Disk Size (B) | Failed Step Findable | Field Completeness | Cloud Upload Required |"
        );
        let _ = writeln!(s, "| --- | ---: | ---: | ---: | --- | ---: | --- |");
        let _ = writeln!(
            s,
            "| Local Perfetto (`trace.perfetto.json`) | {} | {} | {} | `{}` | {:.2}% | `false` |",
            self.perfetto_time_to_open_ms,
            self.perfetto_triage_time_ms,
            self.perfetto_on_disk_bytes,
            self.failed_step_locatable_in_perfetto,
            self.perfetto_completeness * 100.0
        );
        let _ = writeln!(
            s,
            "| Self-hosted Phoenix (`#3`) | {} | {} | {} | `{}` | {:.2}% | `false` |",
            self.phoenix_time_to_open_ms,
            self.phoenix_triage_time_ms,
            self.phoenix_on_disk_bytes,
            self.phoenix_failed_step_findable,
            self.phoenix_completeness * 100.0
        );
        let _ = writeln!(
            s,
            "| Local CLI / raw JSONL | {} | {} | {} | `{}` | {:.2}% | `false` |",
            self.jsonl_time_to_open_ms,
            self.jsonl_triage_time_ms,
            self.jsonl_on_disk_bytes,
            self.jsonl_failed_step_findable,
            self.jsonl_completeness * 100.0
        );
        let _ = writeln!(
            s,
            "| DreamCoder (optional) | - | - | - | `{}` | - | `n/a` |",
            self.dreamcoder_column_status
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Qualitative Notes");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- **Local Perfetto**: Easy: {} Missing: {}",
            self.perfetto_easy, self.perfetto_missing
        );
        let _ = writeln!(
            s,
            "- **Self-hosted Phoenix**: Easy: {} Missing: {}",
            self.phoenix_easy, self.phoenix_missing
        );
        let _ = writeln!(
            s,
            "- **Local CLI / raw JSONL**: Easy: {} Missing: {}",
            self.jsonl_easy, self.jsonl_missing
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Scope Boundary");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "This issue does not change the acceptance criteria of `trace-lab#3` or `trace-lab#4`. A local `.pftrace` / Perfetto JSON file is not a substitute for `trace-lab#3`'s store, large-body, or search-latency measurements, and is not build evidence, replay evidence, or a deterministic execution record. Hosted Perfetto upload is optional and never required."
        );
        s
    }
}

use std::collections::BTreeSet;

use serde_json::Value;

use crate::common::{
    Result, optional_str, reject_unknown_keys, require_array, require_bool, require_object,
    require_str, require_u64, validate_json_strict,
};

pub const PERFETTO_INPUT_MAX_BYTES: usize = 512 * 1024;
pub const PERFETTO_BUNDLE_SCHEMA: &str = "trace-lab.perfetto-browse-compare-bundle.v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerfettoSpanInput {
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub run_id: String,
    pub step_id: Option<String>,
    pub pid: u64,
    pub tid: u64,
    pub thread_name: String,
    pub cat: String,
    pub name: String,
    pub start_us: u64,
    pub dur_us: u64,
    pub status: String,
    pub failure_class: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerfettoHostResult {
    pub host_id: String,
    pub arch: String,
    pub os: String,
    pub local_export_works: bool,
    pub trace_processor_checked: bool,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerfettoLocalNotes {
    pub time_to_open_ms: u64,
    pub triage_time_ms: u64,
    pub visible_fields_count: u64,
    pub total_agent_fields_count: u64,
    pub qualitative_easy: String,
    pub qualitative_missing: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerViewMetrics {
    pub time_to_open_ms: u64,
    pub triage_time_ms: u64,
    pub on_disk_bytes: u64,
    pub failed_step_findable_by_shared_id: bool,
    pub visible_fields_count: u64,
    pub total_agent_fields_count: u64,
    pub qualitative_easy: String,
    pub qualitative_missing: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PerfettoCompareBundle {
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
    pub host_results: Vec<PerfettoHostResult>,
    pub spans: Vec<PerfettoSpanInput>,
    pub perfetto_local: PerfettoLocalNotes,
    pub phoenix_self_host: PeerViewMetrics,
    pub cli_raw_jsonl: PeerViewMetrics,
}

fn parse_peer_view(v: &Value) -> Result<PeerViewMetrics> {
    let m = require_object(v)?;
    reject_unknown_keys(
        m,
        &[
            "time_to_open_ms",
            "triage_time_ms",
            "on_disk_bytes",
            "failed_step_findable_by_shared_id",
            "visible_fields_count",
            "total_agent_fields_count",
            "qualitative_easy",
            "qualitative_missing",
        ],
    )?;
    let visible_fields_count = require_u64(m, "visible_fields_count")?;
    let total_agent_fields_count = require_u64(m, "total_agent_fields_count")?;
    if total_agent_fields_count == 0 || visible_fields_count > total_agent_fields_count {
        return Err("invalid-field-completeness");
    }
    Ok(PeerViewMetrics {
        time_to_open_ms: require_u64(m, "time_to_open_ms")?,
        triage_time_ms: require_u64(m, "triage_time_ms")?,
        on_disk_bytes: require_u64(m, "on_disk_bytes")?,
        failed_step_findable_by_shared_id: require_bool(m, "failed_step_findable_by_shared_id")?,
        visible_fields_count,
        total_agent_fields_count,
        qualitative_easy: require_str(m, "qualitative_easy")?,
        qualitative_missing: require_str(m, "qualitative_missing")?,
    })
}

// r[impl tracelab.perfetto-browse-compare.export]
pub fn parse_bundle(bytes: &[u8]) -> Result<PerfettoCompareBundle> {
    if bytes.is_empty() || bytes.len() > PERFETTO_INPUT_MAX_BYTES {
        return Err("input-size-out-of-bounds");
    }
    validate_json_strict(bytes, true)?;
    let root: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    let map = require_object(&root)?;
    reject_unknown_keys(
        map,
        &[
            "schema",
            "experiment_id",
            "run_id",
            "known_failed_step_id",
            "default_off",
            "production_capture_enabled",
            "hosted_upload_required",
            "root_required",
            "uses_flux_profiler",
            "uses_intel_pt",
            "local_viewer",
            "phoenix_setup_ref",
            "dreamcoder_column_status",
            "host_results",
            "spans",
            "view_measurements",
        ],
    )?;

    if require_str(map, "schema")? != PERFETTO_BUNDLE_SCHEMA {
        return Err("unsupported-schema");
    }
    let experiment_id = require_str(map, "experiment_id")?;
    let run_id = require_str(map, "run_id")?;
    let known_failed_step_id = require_str(map, "known_failed_step_id")?;
    let default_off = require_bool(map, "default_off")?;
    let production_capture_enabled = require_bool(map, "production_capture_enabled")?;
    let hosted_upload_required = require_bool(map, "hosted_upload_required")?;
    let root_required = require_bool(map, "root_required")?;
    let uses_flux_profiler = require_bool(map, "uses_flux_profiler")?;
    let uses_intel_pt = require_bool(map, "uses_intel_pt")?;
    let local_viewer = require_str(map, "local_viewer")?;
    let phoenix_setup_ref = require_str(map, "phoenix_setup_ref")?;
    let dreamcoder_column_status = require_str(map, "dreamcoder_column_status")?;

    let raw_hosts = require_array(map, "host_results")?;
    if raw_hosts.is_empty() || raw_hosts.len() > 16 {
        return Err("hosts-count-out-of-bounds");
    }
    let mut host_results = Vec::with_capacity(raw_hosts.len());
    for hv in raw_hosts {
        let hm = require_object(hv)?;
        reject_unknown_keys(
            hm,
            &[
                "host_id",
                "arch",
                "os",
                "local_export_works",
                "trace_processor_checked",
                "note",
            ],
        )?;
        host_results.push(PerfettoHostResult {
            host_id: require_str(hm, "host_id")?,
            arch: require_str(hm, "arch")?,
            os: require_str(hm, "os")?,
            local_export_works: require_bool(hm, "local_export_works")?,
            trace_processor_checked: require_bool(hm, "trace_processor_checked")?,
            note: require_str(hm, "note")?,
        });
    }

    let raw_spans = require_array(map, "spans")?;
    if raw_spans.is_empty() || raw_spans.len() > 1024 {
        return Err("spans-count-out-of-bounds");
    }
    let mut seen_span_ids = BTreeSet::new();
    let mut spans = Vec::with_capacity(raw_spans.len());
    for sv in raw_spans {
        let sm = require_object(sv)?;
        reject_unknown_keys(
            sm,
            &[
                "span_id",
                "parent_span_id",
                "run_id",
                "step_id",
                "pid",
                "tid",
                "thread_name",
                "cat",
                "name",
                "start_us",
                "dur_us",
                "status",
                "failure_class",
            ],
        )?;
        let span_id = require_str(sm, "span_id")?;
        if !seen_span_ids.insert(span_id.clone()) {
            return Err("duplicate-span-id");
        }
        let status = require_str(sm, "status")?;
        if !matches!(status.as_str(), "ok" | "failed") {
            return Err("unsupported-span-status");
        }
        let failure_class = optional_str(sm, "failure_class")?;
        if status == "failed" && failure_class.is_none() {
            return Err("missing-failure-class");
        }
        if status == "ok" && failure_class.is_some() {
            return Err("contradictory-failure-class");
        }
        spans.push(PerfettoSpanInput {
            span_id,
            parent_span_id: optional_str(sm, "parent_span_id")?,
            run_id: require_str(sm, "run_id")?,
            step_id: optional_str(sm, "step_id")?,
            pid: require_u64(sm, "pid")?,
            tid: require_u64(sm, "tid")?,
            thread_name: require_str(sm, "thread_name")?,
            cat: require_str(sm, "cat")?,
            name: require_str(sm, "name")?,
            start_us: require_u64(sm, "start_us")?,
            dur_us: require_u64(sm, "dur_us")?,
            status,
            failure_class,
        });
    }

    let vm = require_object(
        map.get("view_measurements")
            .ok_or("missing-or-invalid-field")?,
    )?;
    reject_unknown_keys(
        vm,
        &["perfetto_local", "phoenix_self_host", "cli_raw_jsonl"],
    )?;

    let plm = require_object(vm.get("perfetto_local").ok_or("missing-or-invalid-field")?)?;
    reject_unknown_keys(
        plm,
        &[
            "time_to_open_ms",
            "triage_time_ms",
            "visible_fields_count",
            "total_agent_fields_count",
            "qualitative_easy",
            "qualitative_missing",
        ],
    )?;
    let visible_fields_count = require_u64(plm, "visible_fields_count")?;
    let total_agent_fields_count = require_u64(plm, "total_agent_fields_count")?;
    if total_agent_fields_count == 0 || visible_fields_count > total_agent_fields_count {
        return Err("invalid-field-completeness");
    }
    let perfetto_local = PerfettoLocalNotes {
        time_to_open_ms: require_u64(plm, "time_to_open_ms")?,
        triage_time_ms: require_u64(plm, "triage_time_ms")?,
        visible_fields_count,
        total_agent_fields_count,
        qualitative_easy: require_str(plm, "qualitative_easy")?,
        qualitative_missing: require_str(plm, "qualitative_missing")?,
    };
    let phoenix_self_host = parse_peer_view(
        vm.get("phoenix_self_host")
            .ok_or("missing-or-invalid-field")?,
    )?;
    let cli_raw_jsonl =
        parse_peer_view(vm.get("cli_raw_jsonl").ok_or("missing-or-invalid-field")?)?;

    Ok(PerfettoCompareBundle {
        experiment_id,
        run_id,
        known_failed_step_id,
        default_off,
        production_capture_enabled,
        hosted_upload_required,
        root_required,
        uses_flux_profiler,
        uses_intel_pt,
        local_viewer,
        phoenix_setup_ref,
        dreamcoder_column_status,
        host_results,
        spans,
        perfetto_local,
        phoenix_self_host,
        cli_raw_jsonl,
    })
}

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::common::{COMPRESSION_ALGO_ID, compress_lz77, ratio_round4};
use crate::probe_join::types::{ClockDomain, ProbeJoinBundle, UsdtSessionStatus};

pub const PROBE_JOIN_REPORT_SCHEMA: &str = "trace-lab.probe-span-join-report.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JoinFlags {
    pub enable_tracing: bool,
    pub enable_usdt: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinedStepSummary {
    pub run_id: String,
    pub step_id: String,
    pub status: String,
    pub failure_class: Option<String>,
    pub matched_span_ids: Vec<String>,
    pub matched_probe_ids: Vec<String>,
    pub join_ok: bool,
}

#[derive(Clone, Debug)]
pub struct ProbeJoinEvaluation {
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<(&'static str, String)>,
    pub experiment_id: String,
    pub workload_name: String,
    pub flags: JoinFlags,
    pub usdt_active: bool,
    pub usdt_status: &'static str,
    pub join_correctness_passed: bool,
    pub duplicate_id_conflicts: Vec<String>,
    pub total_agent_steps: u64,
    pub failed_agent_steps: u64,
    pub matched_agent_steps: u64,
    pub unmatched_agent_steps: Vec<String>,
    pub tracing_spans_in: u64,
    pub tracing_matched: u64,
    pub tracing_unmatched: u64,
    pub tracing_skewed: u64,
    pub tracing_duplicate_conflicts: u64,
    pub tracing_conservation_exact: bool,
    pub dropped_span_events: u64,
    pub usdt_probes_in: u64,
    pub usdt_matched: u64,
    pub usdt_unmatched: u64,
    pub usdt_skewed: u64,
    pub usdt_span_id_mismatch: u64,
    pub usdt_duplicate_conflicts: u64,
    pub usdt_conservation_exact: bool,
    pub join_completeness_rate: f64,
    pub joined_steps: Vec<JoinedStepSummary>,
    pub tracing_trace_uncompressed_bytes: u64,
    pub tracing_trace_compressed_bytes: u64,
    pub usdt_log_uncompressed_bytes: u64,
    pub usdt_log_compressed_bytes: u64,
    pub tracing_wall_overhead_ms: i64,
    pub tracing_wall_overhead_pct: f64,
    pub usdt_wall_overhead_ms: Option<i64>,
    pub usdt_wall_overhead_pct: Option<f64>,
    pub overhead_json: Value,
    pub host_results_json: Vec<Value>,
    pub usdt_session_json: Value,
    pub perfetto_trace_json: Value,
}

fn normalize_to_monotonic_ns(ts_ns: u64, domain: ClockDomain, offset_ns: i64) -> Option<u64> {
    match domain {
        ClockDomain::MonotonicNs => Some(ts_ns),
        ClockDomain::RealtimeNs => {
            let shifted = i128::from(ts_ns) + i128::from(offset_ns);
            u64::try_from(shifted).ok()
        }
    }
}

// r[impl tracelab.probe-span-join.default-off-protocol]
// r[impl tracelab.probe-span-join.conservation-and-correctness]
// r[impl tracelab.probe-span-join.overhead-and-platform]
pub fn evaluate(bundle: &ProbeJoinBundle, flags: JoinFlags) -> ProbeJoinEvaluation {
    let mut violations: Vec<(&'static str, String)> = Vec::new();
    if !bundle.default_off {
        violations.push((
            "policy-violation",
            "default_off must be true; tracing and USDT probes stay off unless explicitly enabled"
                .into(),
        ));
    }
    if bundle.production_capture_enabled {
        violations.push((
            "policy-violation",
            "production_capture_enabled must be false".into(),
        ));
    }
    if bundle.root_required_for_default {
        violations.push((
            "policy-violation",
            "root_required_for_default must be false; no-root tracing is the default path".into(),
        ));
    }

    let usdt_active =
        flags.enable_usdt && bundle.usdt_session.status == UsdtSessionStatus::Attached;
    if usdt_active && !bundle.usdt_session.register_probes_called {
        violations.push((
            "usdt-probes-unregistered",
            "Oxide usdt path requires register_probes() before probes can fire".into(),
        ));
    }

    // 1. Index agent steps and detect duplicate (run_id, step_id) conflicts strictly
    struct IndexedStep {
        start_mono: u64,
        end_mono: u64,
        status: String,
        failure_class: Option<String>,
    }

    let mut duplicate_id_conflicts: Vec<String> = Vec::new();
    let mut clock_underflow_steps: Vec<String> = Vec::new();
    let mut step_index: BTreeMap<(String, String), IndexedStep> = BTreeMap::new();
    let mut duplicate_step_keys: BTreeSet<(String, String)> = BTreeSet::new();

    for step in &bundle.agent_steps {
        let key = (step.run_id.clone(), step.step_id.clone());
        let start_opt = normalize_to_monotonic_ns(
            step.start_ns,
            step.clock_domain,
            bundle.realtime_to_monotonic_offset_ns,
        );
        let end_opt = normalize_to_monotonic_ns(
            step.end_ns,
            step.clock_domain,
            bundle.realtime_to_monotonic_offset_ns,
        );
        let (Some(start_mono), Some(end_mono)) = (start_opt, end_opt) else {
            clock_underflow_steps.push(format!("{}:{}", key.0, key.1));
            continue;
        };

        if step_index
            .insert(
                key.clone(),
                IndexedStep {
                    start_mono,
                    end_mono,
                    status: step.status.clone(),
                    failure_class: step.failure_class.clone(),
                },
            )
            .is_some()
        {
            duplicate_step_keys.insert(key.clone());
            duplicate_id_conflicts.push(format!("agent_step:{}:{}", key.0, key.1));
        }
    }

    if !clock_underflow_steps.is_empty() {
        violations.push((
            "clock-domain-underflow",
            format!(
                "agent step timestamp underflowed monotonic clock domain: {}",
                clock_underflow_steps.join(", ")
            ),
        ));
    }

    // 2. Join Rust tracing spans with exact conservation accounting
    let mut tracing_spans_in = 0u64;
    let mut tracing_matched = 0u64;
    let mut tracing_unmatched = 0u64;
    let mut tracing_skewed = 0u64;
    let mut tracing_duplicate_conflicts = 0u64;
    let mut dropped_span_events = 0u64;

    let mut seen_span_ids: BTreeSet<String> = BTreeSet::new();
    let mut span_by_id: BTreeMap<String, (String, String, u64)> = BTreeMap::new();
    let mut step_matched_spans: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut trace_events: Vec<Value> = Vec::new();

    if flags.enable_tracing {
        tracing_spans_in = bundle.tracing_spans.len() as u64;
        for span in &bundle.tracing_spans {
            dropped_span_events = dropped_span_events.saturating_add(span.dropped_events);
            if !seen_span_ids.insert(span.span_id.clone()) {
                tracing_duplicate_conflicts += 1;
                duplicate_id_conflicts.push(format!("tracing_span:{}", span.span_id));
                continue;
            }
            let key = (span.run_id.clone(), span.step_id.clone());
            let Some(step_meta) = step_index.get(&key) else {
                tracing_unmatched += 1;
                continue;
            };
            let span_start = normalize_to_monotonic_ns(
                span.start_ns,
                span.clock_domain,
                bundle.realtime_to_monotonic_offset_ns,
            );
            let span_end = normalize_to_monotonic_ns(
                span.end_ns,
                span.clock_domain,
                bundle.realtime_to_monotonic_offset_ns,
            );
            let (Some(ss), Some(se)) = (span_start, span_end) else {
                tracing_skewed += 1;
                continue;
            };
            let min_bound = step_meta
                .start_mono
                .saturating_sub(bundle.max_allowed_clock_skew_ns);
            let max_bound = step_meta
                .end_mono
                .saturating_add(bundle.max_allowed_clock_skew_ns);
            if ss < min_bound || se > max_bound {
                tracing_skewed += 1;
                continue;
            }

            tracing_matched += 1;
            span_by_id.insert(
                span.span_id.clone(),
                (span.run_id.clone(), span.step_id.clone(), span.thread_id),
            );
            step_matched_spans
                .entry(key)
                .or_default()
                .push(span.span_id.clone());

            trace_events.push(json!({
                "name": span.name,
                "cat": span.target,
                "ph": "X",
                "ts": ss / 1_000,
                "dur": se.saturating_sub(ss) / 1_000,
                "pid": 1,
                "tid": span.thread_id,
                "args": {
                    "run_id": span.run_id,
                    "step_id": span.step_id,
                    "span_id": span.span_id,
                    "parent_span_id": span.parent_span_id,
                }
            }));
        }
    }

    let tracing_conservation_exact = tracing_spans_in
        == tracing_matched + tracing_unmatched + tracing_skewed + tracing_duplicate_conflicts;

    // 3. Join optional USDT / bpftrace probes with exact conservation accounting
    let mut usdt_probes_in = 0u64;
    let mut usdt_matched = 0u64;
    let mut usdt_unmatched = 0u64;
    let mut usdt_skewed = 0u64;
    let mut usdt_span_id_mismatch = 0u64;
    let mut usdt_duplicate_conflicts = 0u64;

    let mut seen_probe_ids: BTreeSet<String> = BTreeSet::new();
    let mut step_matched_probes: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut usdt_log_records: Vec<Value> = Vec::new();

    if usdt_active {
        usdt_probes_in = bundle.usdt_probes.len() as u64;
        for probe in &bundle.usdt_probes {
            if !seen_probe_ids.insert(probe.probe_id.clone()) {
                usdt_duplicate_conflicts += 1;
                duplicate_id_conflicts.push(format!("usdt_probe:{}", probe.probe_id));
                continue;
            }
            let key = (probe.run_id.clone(), probe.step_id.clone());
            let Some(step_meta) = step_index.get(&key) else {
                usdt_unmatched += 1;
                continue;
            };
            // Verify span_id and thread_id coherence when probe names a span_id and tracing is active
            if flags.enable_tracing
                && let Some(ref psid) = probe.span_id
            {
                match span_by_id.get(psid) {
                    Some((s_run, s_step, s_tid))
                        if s_run == &probe.run_id
                            && s_step == &probe.step_id
                            && *s_tid == probe.thread_id => {}
                    _ => {
                        usdt_span_id_mismatch += 1;
                        continue;
                    }
                }
            }
            let Some(probe_ts) = normalize_to_monotonic_ns(
                probe.ts_ns,
                probe.clock_domain,
                bundle.realtime_to_monotonic_offset_ns,
            ) else {
                usdt_skewed += 1;
                continue;
            };
            let min_bound = step_meta
                .start_mono
                .saturating_sub(bundle.max_allowed_clock_skew_ns);
            let max_bound = step_meta
                .end_mono
                .saturating_add(bundle.max_allowed_clock_skew_ns);
            if probe_ts < min_bound || probe_ts > max_bound {
                usdt_skewed += 1;
                continue;
            }

            usdt_matched += 1;
            step_matched_probes
                .entry(key)
                .or_default()
                .push(probe.probe_id.clone());
            usdt_log_records.push(json!({
                "probe_id": probe.probe_id,
                "provider": probe.provider,
                "probe_name": probe.probe_name,
                "run_id": probe.run_id,
                "step_id": probe.step_id,
                "span_id": probe.span_id,
                "thread_id": probe.thread_id,
                "pid": probe.pid,
                "ts_ns": probe_ts,
            }));
        }
    }

    let usdt_conservation_exact = usdt_probes_in
        == usdt_matched
            + usdt_unmatched
            + usdt_skewed
            + usdt_span_id_mismatch
            + usdt_duplicate_conflicts;

    // 4. Strict join-correctness check on all steps and especially known failed steps
    if !duplicate_id_conflicts.is_empty() {
        violations.push((
            "duplicate-join-id",
            format!(
                "duplicate join identifiers detected: {}",
                duplicate_id_conflicts.join(", ")
            ),
        ));
    }

    let mut join_correctness_passed =
        duplicate_id_conflicts.is_empty() && clock_underflow_steps.is_empty();

    // Strict check: mismatched/skewed tracing or USDT records are explicit root-cause failures
    if tracing_skewed > 0 || usdt_skewed > 0 {
        join_correctness_passed = false;
        violations.push((
            "clock-skew-exceeded",
            format!(
                "clock skew exceeded tolerance (tracing_skewed={}, usdt_skewed={})",
                tracing_skewed, usdt_skewed
            ),
        ));
    }
    if usdt_span_id_mismatch > 0 {
        join_correctness_passed = false;
        violations.push((
            "usdt-span-id-mismatch",
            format!(
                "{} USDT probe(s) referenced mismatched span_id or thread_id",
                usdt_span_id_mismatch
            ),
        ));
    }

    let mut joined_steps = Vec::with_capacity(step_index.len());
    let mut unmatched_agent_steps = Vec::new();
    let mut matched_agent_steps = 0u64;
    let mut failed_agent_steps = 0u64;

    for (key, step_meta) in &step_index {
        let mut s_ids = step_matched_spans.remove(key).unwrap_or_default();
        s_ids.sort();
        let mut p_ids = step_matched_probes.remove(key).unwrap_or_default();
        p_ids.sort();

        let dup_conflict = duplicate_step_keys.contains(key);
        let tracing_ok = !flags.enable_tracing || !s_ids.is_empty();
        let usdt_ok = !usdt_active || !p_ids.is_empty();
        let step_ok = !dup_conflict && tracing_ok && usdt_ok;

        if step_ok {
            matched_agent_steps += 1;
        } else {
            unmatched_agent_steps.push(format!("{}:{}", key.0, key.1));
        }

        if step_meta.status == "failed" {
            failed_agent_steps += 1;
            if !step_ok {
                join_correctness_passed = false;
                violations.push((
                    "failed-step-join-mismatch",
                    format!(
                        "known failed step {}:{} missing aligned tracing span or USDT probe",
                        key.0, key.1
                    ),
                ));
            }
        }

        joined_steps.push(JoinedStepSummary {
            run_id: key.0.clone(),
            step_id: key.1.clone(),
            status: step_meta.status.clone(),
            failure_class: step_meta.failure_class.clone(),
            matched_span_ids: s_ids,
            matched_probe_ids: p_ids,
            join_ok: step_ok,
        });
    }

    let perfetto_trace_json = json!({
        "traceEvents": trace_events,
        "displayTimeUnit": "ms",
        "otherData": {
            "experiment_id": bundle.experiment_id,
            "workload_name": bundle.workload_name,
            "format": "perfetto-chrome-trace-event-v1",
            "default_off": bundle.default_off,
        }
    });
    let tracing_raw = serde_json::to_vec(&perfetto_trace_json).unwrap_or_default();
    let tracing_comp = compress_lz77(&tracing_raw);

    let usdt_raw = if usdt_active {
        serde_json::to_vec(&usdt_log_records).unwrap_or_default()
    } else {
        Vec::new()
    };
    let usdt_comp = if usdt_raw.is_empty() {
        Vec::new()
    } else {
        compress_lz77(&usdt_raw)
    };

    let base_wall = bundle.overhead_disabled.wall_time_ms;
    let tracing_wall_overhead_ms = bundle.overhead_tracing.wall_time_ms as i64 - base_wall as i64;
    let tracing_wall_overhead_pct = if tracing_wall_overhead_ms >= 0 {
        ratio_round4((tracing_wall_overhead_ms as u64) * 100, base_wall)
    } else {
        -ratio_round4(tracing_wall_overhead_ms.unsigned_abs() * 100, base_wall)
    };

    let (usdt_wall_overhead_ms, usdt_wall_overhead_pct) = match &bundle.overhead_usdt {
        Some(u) if usdt_active => {
            let delta = u.wall_time_ms as i64 - base_wall as i64;
            let pct = if delta >= 0 {
                ratio_round4((delta as u64) * 100, base_wall)
            } else {
                -ratio_round4(delta.unsigned_abs() * 100, base_wall)
            };
            (Some(delta), Some(pct))
        }
        _ => (None, None),
    };

    let overhead_json = json!({
        "disabled_baseline": {
            "wall_time_ms": bundle.overhead_disabled.wall_time_ms,
            "cpu_time_ms": bundle.overhead_disabled.cpu_time_ms,
            "max_rss_kib": bundle.overhead_disabled.max_rss_kib,
        },
        "tracing_export_enabled": {
            "wall_time_ms": bundle.overhead_tracing.wall_time_ms,
            "cpu_time_ms": bundle.overhead_tracing.cpu_time_ms,
            "max_rss_kib": bundle.overhead_tracing.max_rss_kib,
            "wall_delta_ms": tracing_wall_overhead_ms,
            "wall_overhead_pct": tracing_wall_overhead_pct,
        },
        "usdt_bpftrace_enabled": bundle.overhead_usdt.as_ref().map(|u| json!({
            "wall_time_ms": u.wall_time_ms,
            "cpu_time_ms": u.cpu_time_ms,
            "max_rss_kib": u.max_rss_kib,
            "wall_delta_ms": usdt_wall_overhead_ms,
            "wall_overhead_pct": usdt_wall_overhead_pct,
        })),
    });

    let host_results_json: Vec<Value> = bundle
        .host_results
        .iter()
        .map(|h| {
            json!({
                "host_id": h.host_id,
                "arch": h.arch,
                "os": h.os,
                "page_size_bytes": h.page_size_bytes,
                "no_root_tracing_works": h.no_root_tracing_works,
                "usdt_registers_and_fires": h.usdt_registers_and_fires,
                "bpftrace_attaches": h.bpftrace_attaches,
                "note": h.note,
            })
        })
        .collect();

    let usdt_session_json = json!({
        "provider": bundle.usdt_session.provider,
        "register_probes_called": bundle.usdt_session.register_probes_called,
        "reader_tool": bundle.usdt_session.reader_tool,
        "status": bundle.usdt_session.status.as_str(),
        "elevated_privileges_used": bundle.usdt_session.elevated_privileges_used,
        "usdt_active_in_run": usdt_active,
        "note": bundle.usdt_session.note,
    });

    let total_agent_steps = step_index.len() as u64;
    let join_completeness_rate = ratio_round4(matched_agent_steps, total_agent_steps);
    let primary_issue = violations.first().map(|(c, _)| *c);
    let valid = violations.is_empty();

    ProbeJoinEvaluation {
        valid,
        primary_issue,
        violations,
        experiment_id: bundle.experiment_id.clone(),
        workload_name: bundle.workload_name.clone(),
        flags,
        usdt_active,
        usdt_status: bundle.usdt_session.status.as_str(),
        join_correctness_passed,
        duplicate_id_conflicts,
        total_agent_steps,
        failed_agent_steps,
        matched_agent_steps,
        unmatched_agent_steps,
        tracing_spans_in,
        tracing_matched,
        tracing_unmatched,
        tracing_skewed,
        tracing_duplicate_conflicts,
        tracing_conservation_exact,
        dropped_span_events,
        usdt_probes_in,
        usdt_matched,
        usdt_unmatched,
        usdt_skewed,
        usdt_span_id_mismatch,
        usdt_duplicate_conflicts,
        usdt_conservation_exact,
        join_completeness_rate,
        joined_steps,
        tracing_trace_uncompressed_bytes: tracing_raw.len() as u64,
        tracing_trace_compressed_bytes: tracing_comp.len() as u64,
        usdt_log_uncompressed_bytes: usdt_raw.len() as u64,
        usdt_log_compressed_bytes: usdt_comp.len() as u64,
        tracing_wall_overhead_ms,
        tracing_wall_overhead_pct,
        usdt_wall_overhead_ms,
        usdt_wall_overhead_pct,
        overhead_json,
        host_results_json,
        usdt_session_json,
        perfetto_trace_json,
    }
}

impl ProbeJoinEvaluation {
    pub fn report_json(&self) -> Value {
        let violations_json: Vec<Value> = self
            .violations
            .iter()
            .map(|(c, d)| json!({"code": c, "detail": d}))
            .collect();
        let steps_json: Vec<Value> = self
            .joined_steps
            .iter()
            .map(|st| {
                json!({
                    "run_id": st.run_id,
                    "step_id": st.step_id,
                    "status": st.status,
                    "failure_class": st.failure_class,
                    "matched_span_ids": st.matched_span_ids,
                    "matched_probe_ids": st.matched_probe_ids,
                    "join_ok": st.join_ok,
                })
            })
            .collect();

        json!({
            "schema": PROBE_JOIN_REPORT_SCHEMA,
            "experiment_id": self.experiment_id,
            "workload_name": self.workload_name,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "violations": violations_json,
            "flags": {
                "enable_tracing": self.flags.enable_tracing,
                "enable_usdt": self.flags.enable_usdt,
            },
            "join_correctness_passed": self.join_correctness_passed,
            "join_completeness_rate": self.join_completeness_rate,
            "duplicate_id_conflicts": self.duplicate_id_conflicts,
            "agent_step_accounting": {
                "total_agent_steps": self.total_agent_steps,
                "failed_agent_steps": self.failed_agent_steps,
                "matched_agent_steps": self.matched_agent_steps,
                "unmatched_agent_steps": self.unmatched_agent_steps,
            },
            "tracing_span_conservation": {
                "spans_in": self.tracing_spans_in,
                "matched": self.tracing_matched,
                "unmatched": self.tracing_unmatched,
                "clock_skewed": self.tracing_skewed,
                "duplicate_conflicts": self.tracing_duplicate_conflicts,
                "conservation_exact": self.tracing_conservation_exact,
                "dropped_span_events": self.dropped_span_events,
            },
            "usdt_probe_conservation": {
                "usdt_active": self.usdt_active,
                "usdt_status": self.usdt_status,
                "probes_in": self.usdt_probes_in,
                "matched": self.usdt_matched,
                "unmatched": self.usdt_unmatched,
                "clock_skewed": self.usdt_skewed,
                "span_id_mismatch": self.usdt_span_id_mismatch,
                "duplicate_conflicts": self.usdt_duplicate_conflicts,
                "conservation_exact": self.usdt_conservation_exact,
            },
            "trace_sizes": {
                "compression_algorithm": COMPRESSION_ALGO_ID,
                "tracing_uncompressed_bytes": self.tracing_trace_uncompressed_bytes,
                "tracing_compressed_bytes": self.tracing_trace_compressed_bytes,
                "usdt_uncompressed_bytes": self.usdt_log_uncompressed_bytes,
                "usdt_compressed_bytes": self.usdt_log_compressed_bytes,
            },
            "overhead": self.overhead_json,
            "usdt_session": self.usdt_session_json,
            "host_results": self.host_results_json,
            "joined_steps": steps_json,
            "related_work_not_reused": [
                "Aspen flux-profiler (.fxt): x86_64-linux development profiling only; not deterministic evidence and not Asahi path.",
                "ChaosControl chaoscontrol-trace (libbpf-rs): VMM KVM tracepoint evidence, not an agent-step join.",
                "Mantle --causal-trace (mantle-build-trace-v1): build scheduler diagnostic kept outside build evidence."
            ],
            "cross_links": [
                "OnixResearch/trace-lab#1",
                "OnixResearch/trace-lab#2",
                "OnixResearch/trace-lab#3"
            ],
            "scope_boundary": "Default-off, no-root tracing baseline with optional elevated USDT/bpftrace path; does not alter acceptance criteria of trace-lab#1, #2, or #3, and does not move global subscribers into Animus core."
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# Tracing Span & USDT Probe Join Report (`{}`)",
            self.experiment_id
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Workload: `{}` | Verdict: **{}** | `join_correctness_passed = {}`",
            self.workload_name,
            if self.valid { "completed" } else { "invalid" },
            self.join_correctness_passed
        );
        let _ = writeln!(
            s,
            "- Configuration: `enable_tracing = {}` (no-root), `enable_usdt = {}` (`status = {}`, `active = {}`)",
            self.flags.enable_tracing, self.flags.enable_usdt, self.usdt_status, self.usdt_active
        );
        let _ = writeln!(
            s,
            "- Conservation: tracing `in={} == matched({}) + unmatched({}) + skewed({}) + dup({})` (`exact={}`, `dropped_events={}`); USDT `in={} == matched({}) + unmatched({}) + skewed({}) + span_mismatch({}) + dup({})` (`exact={}`)",
            self.tracing_spans_in,
            self.tracing_matched,
            self.tracing_unmatched,
            self.tracing_skewed,
            self.tracing_duplicate_conflicts,
            self.tracing_conservation_exact,
            self.dropped_span_events,
            self.usdt_probes_in,
            self.usdt_matched,
            self.usdt_unmatched,
            self.usdt_skewed,
            self.usdt_span_id_mismatch,
            self.usdt_duplicate_conflicts,
            self.usdt_conservation_exact
        );
        let _ = writeln!(
            s,
            "- Trace sizes: tracing `{} B` uncompressed / `{} B` compressed (`{}`); USDT `{} B` uncompressed / `{} B` compressed",
            self.tracing_trace_uncompressed_bytes,
            self.tracing_trace_compressed_bytes,
            COMPRESSION_ALGO_ID,
            self.usdt_log_uncompressed_bytes,
            self.usdt_log_compressed_bytes
        );
        let _ = writeln!(
            s,
            "- Overhead: tracing wall delta `{:+} ms` (`{:+.2}%`); USDT wall delta `{}`",
            self.tracing_wall_overhead_ms,
            self.tracing_wall_overhead_pct,
            self.usdt_wall_overhead_ms.map_or_else(
                || "not active".into(),
                |d| format!(
                    "{d:+} ms ({:+.2}%)",
                    self.usdt_wall_overhead_pct.unwrap_or(0.0)
                )
            )
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Joined Agent Steps");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| Run ID | Step ID | Status | Failure Class | Tracing Spans | USDT Probes | Join OK |"
        );
        let _ = writeln!(s, "| --- | --- | --- | --- | --- | --- | --- |");
        for st in &self.joined_steps {
            let _ = writeln!(
                s,
                "| `{}` | `{}` | `{}` | `{}` | `{}` | `{}` | `{}` |",
                st.run_id,
                st.step_id,
                st.status,
                st.failure_class.as_deref().unwrap_or("-"),
                if st.matched_span_ids.is_empty() {
                    "-".into()
                } else {
                    st.matched_span_ids.join(", ")
                },
                if st.matched_probe_ids.is_empty() {
                    "-".into()
                } else {
                    st.matched_probe_ids.join(", ")
                },
                st.join_ok
            );
        }
        let _ = writeln!(s);
        let _ = writeln!(s, "## Scope & Cross-Links");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "Cross-links `trace-lab#1`, `trace-lab#2`, and `trace-lab#3` without changing their acceptance criteria. No-root `tracing` export is the default-off baseline; elevated USDT/`bpftrace` is strictly optional and a skipped or negative Asahi 16 KiB page-size result remains valid when documented. Aspen `flux-profiler`, ChaosControl `chaoscontrol-trace`, and Mantle `--causal-trace` are cited strictly as separate related work."
        );
        s
    }
}

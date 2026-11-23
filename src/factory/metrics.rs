use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::common::{U64Stats, ratio_round4};
use crate::factory::redact::{RedactionCounts, contains_unredacted_sensitive, redact_json_value};
use crate::factory::types::{FactoryCaptureBundle, RunOutcome};

pub const RETAINED_STORE_SCHEMA: &str = "trace-lab.factory-retained-store.v1";
pub const FACTORY_HEALTH_SCHEMA: &str = "trace-lab.factory-health-report.v1";

#[derive(Clone, Debug, PartialEq)]
pub struct RetainedRunEntry {
    pub run_id: String,
    pub source_kind: &'static str,
    pub source_commit: String,
    pub outcome: &'static str,
    pub attempt_receipt_ref: Option<String>,
    pub tags: Vec<String>,
    pub raw_body_bytes: u64,
    pub redacted_body_bytes: u64,
    pub retained_body_blake3: String,
    pub round_trip_lossless: bool,
    pub redactions: RedactionCounts,
    pub truncation_note: String,
    pub retained_body: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingMetricEntry {
    pub run_id: String,
    pub reason: &'static str,
}

impl MissingMetricEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "reason": self.reason,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FactoryEvaluation {
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<(&'static str, String)>,
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub kiln_receipt_scope_preserved: bool,
    pub pinned_commits_json: Value,
    pub retained_entries: Vec<RetainedRunEntry>,
    pub total_redactions: RedactionCounts,
    pub round_trip_verified: u64,
    pub round_trip_mismatches: u64,
    pub unredacted_leak_count: u64,
    pub by_source_kind: BTreeMap<String, Vec<String>>,
    pub by_outcome: BTreeMap<String, Vec<String>>,
    pub by_incident_class: BTreeMap<String, Vec<String>>,
    pub by_tag: BTreeMap<String, Vec<String>>,
    pub by_token: BTreeMap<String, Vec<String>>,
    pub total_runs: u64,
    pub merged_runs: u64,
    pub failed_runs: u64,
    pub abandoned_runs: u64,
    pub open_runs: u64,
    pub time_to_merge_ms: Option<U64Stats>,
    pub missing_time_to_merge: Vec<MissingMetricEntry>,
    pub ideation_to_merge_ms: Option<U64Stats>,
    pub missing_ideation_to_merge: Vec<MissingMetricEntry>,
    pub total_tokens: u64,
    pub merged_tokens: u64,
    pub non_merged_tokens: u64,
    pub tokens_per_merged_change: Option<f64>,
    pub merged_token_share: Option<f64>,
    pub token_telemetry_runs: u64,
    pub merged_runs_with_token_telemetry: u64,
    pub missing_token_spend: Vec<MissingMetricEntry>,
    pub total_incidents: u64,
    pub incident_audited_runs: u64,
    pub merged_runs_with_incident_audit: u64,
    pub incidents_per_merged_change: Option<f64>,
    pub incidents_by_class: BTreeMap<String, u64>,
    pub incidents_by_severity: BTreeMap<String, u64>,
    pub missing_incident_audit: Vec<MissingMetricEntry>,
    pub human_review_minutes: Option<U64Stats>,
    pub missing_human_productivity: Vec<MissingMetricEntry>,
    pub baseline_runtime_ms_total: u64,
    pub capture_runtime_ms_total: u64,
    pub overhead_ms_total: u64,
    pub overhead_pct: f64,
    pub raw_body_bytes_total: u64,
    pub redacted_body_bytes_total: u64,
    pub retained_store_bytes: u64,
    pub bytes_per_run_mean: f64,
}

// r[impl tracelab.factory-health-capture.redaction-roundtrip]
// r[impl tracelab.factory-health-capture.metrics-report]
pub fn evaluate(bundle: &FactoryCaptureBundle) -> FactoryEvaluation {
    let mut violations: Vec<(&'static str, String)> = Vec::new();
    if !bundle.default_off {
        violations.push((
            "policy-violation",
            "default_off must be true; capture must never be enabled by default".into(),
        ));
    }
    if bundle.production_capture_enabled {
        violations.push((
            "policy-violation",
            "production_capture_enabled must be false".into(),
        ));
    }
    if !bundle.kiln_receipt_scope_preserved {
        violations.push((
            "policy-violation",
            "kiln_receipt_scope_preserved must be true (kiln#56 and kiln#91 remain untouched)"
                .into(),
        ));
    }

    let mut retained_entries = Vec::with_capacity(bundle.runs.len());
    let mut total_redactions = RedactionCounts::default();
    let mut round_trip_verified = 0u64;
    let mut round_trip_mismatches = 0u64;
    let mut unredacted_leak_count = 0u64;

    let mut by_source_kind: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut by_outcome: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut by_incident_class: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut by_tag: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut by_token: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    let mut merged_runs = 0u64;
    let mut failed_runs = 0u64;
    let mut abandoned_runs = 0u64;
    let mut open_runs = 0u64;

    let mut ttm_samples = Vec::new();
    let mut missing_time_to_merge = Vec::new();
    let mut itm_samples = Vec::new();
    let mut missing_ideation_to_merge = Vec::new();

    let mut total_tokens = 0u64;
    let mut merged_tokens = 0u64;
    let mut non_merged_tokens = 0u64;
    let mut token_telemetry_runs = 0u64;
    let mut merged_runs_with_token_telemetry = 0u64;
    let mut missing_token_spend = Vec::new();

    let mut total_incidents = 0u64;
    let mut incident_audited_runs = 0u64;
    let mut merged_runs_with_incident_audit = 0u64;
    let mut incidents_by_class: BTreeMap<String, u64> = BTreeMap::new();
    let mut incidents_by_severity: BTreeMap<String, u64> = BTreeMap::new();
    let mut missing_incident_audit = Vec::new();

    let mut review_minutes_samples = Vec::new();
    let mut missing_human_productivity = Vec::new();

    let mut baseline_runtime_ms_total = 0u64;
    let mut capture_runtime_ms_total = 0u64;
    let mut raw_body_bytes_total = 0u64;
    let mut redacted_body_bytes_total = 0u64;

    let mut sorted_runs = bundle.runs.clone();
    sorted_runs.sort_by(|a, b| a.run_id.cmp(&b.run_id));

    for run in &sorted_runs {
        match run.outcome {
            RunOutcome::Merged => merged_runs += 1,
            RunOutcome::Failed => failed_runs += 1,
            RunOutcome::Abandoned => abandoned_runs += 1,
            RunOutcome::Open => open_runs += 1,
        }

        let raw_bytes = serde_json::to_vec(&run.body).unwrap_or_default();
        let raw_body_bytes = raw_bytes.len() as u64;
        raw_body_bytes_total += raw_body_bytes;

        let mut redactions = RedactionCounts::default();
        let redacted_body = redact_json_value(&run.body, &mut redactions);
        total_redactions.merge(&redactions);

        let canonical_redacted = serde_json::to_vec(&redacted_body).unwrap_or_default();
        let redacted_body_bytes = canonical_redacted.len() as u64;
        redacted_body_bytes_total += redacted_body_bytes;
        let expected_b3 = blake3::hash(&canonical_redacted).to_hex().to_string();

        // Verify zero unredacted sensitive patterns remain in canonical serialized body
        let canonical_str = String::from_utf8_lossy(&canonical_redacted);
        if contains_unredacted_sensitive(&canonical_str) {
            unredacted_leak_count += 1;
            violations.push((
                "unredacted-sensitive-leak",
                format!("run {} retained sensitive token or path", run.run_id),
            ));
        }

        // Lossless round-trip check: serialize -> deserialize -> re-serialize -> compare bytes & digest
        let round_trip_lossless = serde_json::from_slice::<Value>(&canonical_redacted)
            .ok()
            .and_then(|decoded| serde_json::to_vec(&decoded).ok())
            .is_some_and(|reencoded| {
                reencoded == canonical_redacted
                    && blake3::hash(&reencoded).to_hex().as_str() == expected_b3.as_str()
            });
        if round_trip_lossless {
            round_trip_verified += 1;
        } else {
            round_trip_mismatches += 1;
            violations.push((
                "round-trip-mismatch",
                format!("run {} failed lossless round-trip check", run.run_id),
            ));
        }

        // Index facets
        by_source_kind
            .entry(run.source_kind.as_str().to_owned())
            .or_default()
            .push(run.run_id.clone());
        by_outcome
            .entry(run.outcome.as_str().to_owned())
            .or_default()
            .push(run.run_id.clone());
        for tag in &run.tags {
            by_tag
                .entry(tag.clone())
                .or_default()
                .push(run.run_id.clone());
        }
        for tok in extract_search_tokens(&redacted_body) {
            by_token.entry(tok).or_default().insert(run.run_id.clone());
        }

        // Time-to-merge
        match (run.outcome, run.run_start_ts_ms, run.merge_ts_ms) {
            (RunOutcome::Merged, Some(start), Some(merge)) => {
                ttm_samples.push(merge - start);
            }
            (RunOutcome::Merged, None, Some(_)) => {
                missing_time_to_merge.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "missing_run_start_ts",
                });
            }
            (RunOutcome::Merged, _, None) => {
                missing_time_to_merge.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "missing_merge_receipt",
                });
            }
            _ => {
                missing_time_to_merge.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "unmerged_run",
                });
            }
        }

        // Ideation-to-merge
        match (run.outcome, run.ideation_ts_ms, run.merge_ts_ms) {
            (RunOutcome::Merged, Some(idea), Some(merge)) => {
                itm_samples.push(merge - idea);
            }
            (RunOutcome::Merged, None, Some(_)) => {
                missing_ideation_to_merge.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "missing_ideation_ts",
                });
            }
            (RunOutcome::Merged, _, None) => {
                missing_ideation_to_merge.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "missing_merge_receipt",
                });
            }
            _ => {
                missing_ideation_to_merge.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "unmerged_run",
                });
            }
        }

        // Token spend
        match (run.input_tokens, run.output_tokens) {
            (Some(inp), Some(outp)) => {
                let run_tokens = inp.saturating_add(outp);
                token_telemetry_runs += 1;
                total_tokens = total_tokens.saturating_add(run_tokens);
                if run.outcome == RunOutcome::Merged {
                    merged_runs_with_token_telemetry += 1;
                    merged_tokens = merged_tokens.saturating_add(run_tokens);
                } else {
                    non_merged_tokens = non_merged_tokens.saturating_add(run_tokens);
                }
            }
            _ => {
                missing_token_spend.push(MissingMetricEntry {
                    run_id: run.run_id.clone(),
                    reason: "missing_token_telemetry",
                });
            }
        }

        // Incidents
        if run.incident_audit_present {
            incident_audited_runs += 1;
            if run.outcome == RunOutcome::Merged {
                merged_runs_with_incident_audit += 1;
            }
            for inc in &run.incidents {
                total_incidents += 1;
                *incidents_by_class
                    .entry(inc.incident_class.clone())
                    .or_default() += 1;
                *incidents_by_severity
                    .entry(inc.severity.clone())
                    .or_default() += 1;
                by_incident_class
                    .entry(inc.incident_class.clone())
                    .or_default()
                    .push(run.run_id.clone());
            }
        } else {
            missing_incident_audit.push(MissingMetricEntry {
                run_id: run.run_id.clone(),
                reason: "missing_incident_audit",
            });
        }

        // Human productivity
        if let Some(mins) = run.human_review_minutes {
            review_minutes_samples.push(mins);
        } else {
            missing_human_productivity.push(MissingMetricEntry {
                run_id: run.run_id.clone(),
                reason: "missing_human_review_telemetry",
            });
        }

        baseline_runtime_ms_total =
            baseline_runtime_ms_total.saturating_add(run.baseline_runtime_ms);
        capture_runtime_ms_total = capture_runtime_ms_total.saturating_add(run.capture_runtime_ms);

        retained_entries.push(RetainedRunEntry {
            run_id: run.run_id.clone(),
            source_kind: run.source_kind.as_str(),
            source_commit: run.source_commit.clone(),
            outcome: run.outcome.as_str(),
            attempt_receipt_ref: run.attempt_receipt_ref.clone(),
            tags: run.tags.clone(),
            raw_body_bytes,
            redacted_body_bytes,
            retained_body_blake3: expected_b3,
            round_trip_lossless,
            redactions,
            truncation_note: run.truncation_note.clone(),
            retained_body: redacted_body,
        });
    }

    for ids in by_incident_class.values_mut() {
        ids.sort();
        ids.dedup();
    }
    for ids in by_tag.values_mut() {
        ids.sort();
        ids.dedup();
    }
    let by_token_vec: BTreeMap<String, Vec<String>> = by_token
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();

    let total_runs = sorted_runs.len() as u64;
    let tokens_per_merged_change = if merged_runs_with_token_telemetry > 0 {
        Some(ratio_round4(total_tokens, merged_runs_with_token_telemetry))
    } else {
        None
    };
    let merged_token_share = if merged_runs_with_token_telemetry > 0 && total_tokens > 0 {
        Some(ratio_round4(merged_tokens, total_tokens))
    } else {
        None
    };
    let incidents_per_merged_change = if merged_runs_with_incident_audit > 0 {
        Some(ratio_round4(
            total_incidents,
            merged_runs_with_incident_audit,
        ))
    } else {
        None
    };
    let overhead_ms_total = capture_runtime_ms_total.saturating_sub(baseline_runtime_ms_total);
    let overhead_pct = ratio_round4(overhead_ms_total * 100, baseline_runtime_ms_total);

    let pinned_commits_json = json!({
        "rsi_lab": bundle.pinned_commits.rsi_lab,
        "animus": bundle.pinned_commits.animus,
        "trace_lab": bundle.pinned_commits.trace_lab,
    });

    let primary_issue = violations.first().map(|(c, _)| *c);
    let valid = violations.is_empty();

    let mut eval = FactoryEvaluation {
        valid,
        primary_issue,
        violations,
        experiment_id: bundle.experiment_id.clone(),
        default_off: bundle.default_off,
        production_capture_enabled: bundle.production_capture_enabled,
        kiln_receipt_scope_preserved: bundle.kiln_receipt_scope_preserved,
        pinned_commits_json,
        retained_entries,
        total_redactions,
        round_trip_verified,
        round_trip_mismatches,
        unredacted_leak_count,
        by_source_kind,
        by_outcome,
        by_incident_class,
        by_tag,
        by_token: by_token_vec,
        total_runs,
        merged_runs,
        failed_runs,
        abandoned_runs,
        open_runs,
        time_to_merge_ms: U64Stats::compute(&ttm_samples),
        missing_time_to_merge,
        ideation_to_merge_ms: U64Stats::compute(&itm_samples),
        missing_ideation_to_merge,
        total_tokens,
        merged_tokens,
        non_merged_tokens,
        tokens_per_merged_change,
        merged_token_share,
        token_telemetry_runs,
        merged_runs_with_token_telemetry,
        missing_token_spend,
        total_incidents,
        incident_audited_runs,
        merged_runs_with_incident_audit,
        incidents_per_merged_change,
        incidents_by_class,
        incidents_by_severity,
        missing_incident_audit,
        human_review_minutes: U64Stats::compute(&review_minutes_samples),
        missing_human_productivity,
        baseline_runtime_ms_total,
        capture_runtime_ms_total,
        overhead_ms_total,
        overhead_pct,
        raw_body_bytes_total,
        redacted_body_bytes_total,
        retained_store_bytes: 0,
        bytes_per_run_mean: 0.0,
    };

    let store_bytes = serde_json::to_vec_pretty(&eval.retained_store_json())
        .map(|b| b.len() as u64)
        .unwrap_or(0);
    eval.retained_store_bytes = store_bytes;
    eval.bytes_per_run_mean = ratio_round4(store_bytes, total_runs);
    eval
}

impl FactoryEvaluation {
    #[cfg(test)]
    pub fn search_by_token(&self, token: &str) -> Vec<String> {
        self.by_token
            .get(&token.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default()
    }

    pub fn retained_store_json(&self) -> Value {
        let entries: Vec<Value> = self
            .retained_entries
            .iter()
            .map(|e| {
                json!({
                    "run_id": e.run_id,
                    "source_kind": e.source_kind,
                    "source_commit": e.source_commit,
                    "outcome": e.outcome,
                    "attempt_receipt_ref": e.attempt_receipt_ref,
                    "tags": e.tags,
                    "raw_body_bytes": e.raw_body_bytes,
                    "redacted_body_bytes": e.redacted_body_bytes,
                    "retained_body_blake3": e.retained_body_blake3,
                    "round_trip_lossless": e.round_trip_lossless,
                    "redactions": e.redactions.to_json(),
                    "truncation_note": e.truncation_note,
                    "retained_body": e.retained_body,
                })
            })
            .collect();

        json!({
            "schema": RETAINED_STORE_SCHEMA,
            "experiment_id": self.experiment_id,
            "default_off": self.default_off,
            "capture_enabled": true,
            "production_capture_enabled": self.production_capture_enabled,
            "admitted_formats": [
                "rsi_lab_jsonl",
                "rsi_lab_harbor_receipt",
                "animus_session_export"
            ],
            "excluded_formats": [
                "dreamcoder (closed-source proprietary EULA v1.1)",
                "songe (unreviewed proxy record; deferred)",
                "skill_distill (unpublished runs/ logs; deferred)"
            ],
            "round_trip_verified": self.round_trip_verified,
            "round_trip_mismatches": self.round_trip_mismatches,
            "unredacted_leak_count": self.unredacted_leak_count,
            "total_redactions": self.total_redactions.to_json(),
            "entries": entries,
            "facets": {
                "by_source_kind": self.by_source_kind,
                "by_outcome": self.by_outcome,
                "by_incident_class": self.by_incident_class,
                "by_tag": self.by_tag,
            },
            "token_index": self.by_token,
        })
    }

    pub fn factory_health_json(&self) -> Value {
        let violations_json: Vec<Value> = self
            .violations
            .iter()
            .map(|(code, detail)| json!({"code": code, "detail": detail}))
            .collect();

        json!({
            "schema": FACTORY_HEALTH_SCHEMA,
            "experiment_id": self.experiment_id,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "violations": violations_json,
            "policy": {
                "default_off": self.default_off,
                "capture_enabled": true,
                "production_capture_enabled": self.production_capture_enabled,
                "kiln_receipt_scope_preserved": self.kiln_receipt_scope_preserved,
                "hosted_dashboard_used": false,
                "llm_proxy_or_otel_prerequisite": false,
            },
            "pinned_commits": self.pinned_commits_json,
            "run_counts": {
                "total_runs": self.total_runs,
                "merged_runs": self.merged_runs,
                "failed_runs": self.failed_runs,
                "abandoned_runs": self.abandoned_runs,
                "open_runs": self.open_runs,
            },
            "redaction_and_round_trip": {
                "total_redactions": self.total_redactions.to_json(),
                "round_trip_verified": self.round_trip_verified,
                "round_trip_mismatches": self.round_trip_mismatches,
                "unredacted_leak_count": self.unredacted_leak_count,
            },
            "factory_metrics": {
                "time_to_merge_ms": {
                    "stats": self.time_to_merge_ms.as_ref().map(U64Stats::to_json),
                    "missing_data_count": self.missing_time_to_merge.len(),
                    "missing_data_runs": self.missing_time_to_merge.iter().map(MissingMetricEntry::to_json).collect::<Vec<_>>(),
                },
                "token_spend_relative_to_merge": {
                    "computable_runs": self.token_telemetry_runs,
                    "merged_runs_with_token_telemetry": self.merged_runs_with_token_telemetry,
                    "total_tokens": self.total_tokens,
                    "merged_tokens": self.merged_tokens,
                    "non_merged_tokens": self.non_merged_tokens,
                    "tokens_per_merged_change": self.tokens_per_merged_change,
                    "merged_token_share": self.merged_token_share,
                    "missing_data_count": self.missing_token_spend.len(),
                    "missing_data_runs": self.missing_token_spend.iter().map(MissingMetricEntry::to_json).collect::<Vec<_>>(),
                },
                "ideation_to_merge_ms": {
                    "stats": self.ideation_to_merge_ms.as_ref().map(U64Stats::to_json),
                    "missing_data_count": self.missing_ideation_to_merge.len(),
                    "missing_data_runs": self.missing_ideation_to_merge.iter().map(MissingMetricEntry::to_json).collect::<Vec<_>>(),
                },
                "incident_counts": {
                    "incident_audited_runs": self.incident_audited_runs,
                    "merged_runs_with_incident_audit": self.merged_runs_with_incident_audit,
                    "total_incidents": self.total_incidents,
                    "incidents_per_merged_change": self.incidents_per_merged_change,
                    "by_class": self.incidents_by_class,
                    "by_severity": self.incidents_by_severity,
                    "missing_data_count": self.missing_incident_audit.len(),
                    "missing_data_runs": self.missing_incident_audit.iter().map(MissingMetricEntry::to_json).collect::<Vec<_>>(),
                },
                "human_productivity_review_minutes": {
                    "stats": self.human_review_minutes.as_ref().map(U64Stats::to_json),
                    "missing_data_count": self.missing_human_productivity.len(),
                    "missing_data_runs": self.missing_human_productivity.iter().map(MissingMetricEntry::to_json).collect::<Vec<_>>(),
                },
            },
            "capture_overhead": {
                "baseline_runtime_ms_total": self.baseline_runtime_ms_total,
                "capture_runtime_ms_total": self.capture_runtime_ms_total,
                "overhead_ms_total": self.overhead_ms_total,
                "overhead_pct": self.overhead_pct,
                "raw_body_bytes_total": self.raw_body_bytes_total,
                "redacted_body_bytes_total": self.redacted_body_bytes_total,
                "retained_store_bytes": self.retained_store_bytes,
                "bytes_per_run_mean": self.bytes_per_run_mean,
            },
            "non_gating_claims": [
                "GeoffreyHuntley (10 Nov 2026) proposed starting by capturing all agent traces and tracking time-to-merge, token spend relative to merge, ideation-to-merge, incidents, and human productivity; quoted strictly as a proposed starting point, not an acceptance gate.",
                "Jared Siegel (cited 18 Oct 2026) argued for a self-hosted LLM proxy for inference-side call logging; quoted strictly as a claim and not a prerequisite here."
            ],
            "scope_boundary": "Separate from trace-lab#1 (cohort benchmark) and trace-lab#3 (OTel GenAI store); leaves kiln#56 closed and kiln#91 focused strictly on review-identity binding."
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# Factory Health Capture Report (`{}`)",
            self.experiment_id
        );
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Verdict: **{}** (`default_off = {}`, `production_capture_enabled = {}`, `kiln_receipt_scope_preserved = {}`)",
            if self.valid { "completed" } else { "invalid" },
            self.default_off,
            self.production_capture_enabled,
            self.kiln_receipt_scope_preserved
        );
        let _ = writeln!(
            s,
            "- Bounded runs: **{}** (`merged = {}`, `failed = {}`, `abandoned = {}`, `open = {}`)",
            self.total_runs,
            self.merged_runs,
            self.failed_runs,
            self.abandoned_runs,
            self.open_runs
        );
        let _ = writeln!(
            s,
            "- Redaction & lossless round-trip: `verified = {}/{}`, `mismatches = {}`, `redactions = {}` (`paths = {}`, `secrets = {}`, `pii = {}`), `unredacted_leaks = {}`",
            self.round_trip_verified,
            self.total_runs,
            self.round_trip_mismatches,
            self.total_redactions.total(),
            self.total_redactions.path_redactions,
            self.total_redactions.secret_redactions,
            self.total_redactions.pii_redactions,
            self.unredacted_leak_count
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Factory Health Metrics (Non-Gating)");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "| Metric | Computable Runs | Summary | Missing-Data Runs |"
        );
        let _ = writeln!(s, "| --- | ---: | --- | --- |");

        let ttm_summary = match &self.time_to_merge_ms {
            Some(st) => format!(
                "min={}ms, median={}ms, mean={}ms, p95={}ms, max={}ms",
                st.min, st.median, st.mean, st.p95, st.max
            ),
            None => "insufficient data".into(),
        };
        let _ = writeln!(
            s,
            "| Time-to-merge | {} | {} | {} |",
            self.time_to_merge_ms.as_ref().map_or(0, |x| x.count),
            ttm_summary,
            format_missing(&self.missing_time_to_merge)
        );

        let tok_summary = format!(
            "total={}, merged={}, non_merged={}, tokens/merge={}",
            self.total_tokens,
            self.merged_tokens,
            self.non_merged_tokens,
            self.tokens_per_merged_change
                .map_or_else(|| "n/a".into(), |v| format!("{v:.2}"))
        );
        let _ = writeln!(
            s,
            "| Token spend vs merge | {} | {} | {} |",
            self.token_telemetry_runs,
            tok_summary,
            format_missing(&self.missing_token_spend)
        );

        let itm_summary = match &self.ideation_to_merge_ms {
            Some(st) => format!(
                "min={}ms, median={}ms, mean={}ms, p95={}ms, max={}ms",
                st.min, st.median, st.mean, st.p95, st.max
            ),
            None => "insufficient data".into(),
        };
        let _ = writeln!(
            s,
            "| Ideation-to-merge | {} | {} | {} |",
            self.ideation_to_merge_ms.as_ref().map_or(0, |x| x.count),
            itm_summary,
            format_missing(&self.missing_ideation_to_merge)
        );

        let inc_summary = format!(
            "total={}, per_merge={}",
            self.total_incidents,
            self.incidents_per_merged_change
                .map_or_else(|| "n/a".into(), |v| format!("{v:.4}"))
        );
        let _ = writeln!(
            s,
            "| Incident counts | {} | {} | {} |",
            self.incident_audited_runs,
            inc_summary,
            format_missing(&self.missing_incident_audit)
        );

        let hp_summary = match &self.human_review_minutes {
            Some(st) => format!(
                "min={}m, median={}m, mean={}m, max={}m",
                st.min, st.median, st.mean, st.max
            ),
            None => "insufficient data".into(),
        };
        let _ = writeln!(
            s,
            "| Human review effort | {} | {} | {} |",
            self.human_review_minutes.as_ref().map_or(0, |x| x.count),
            hp_summary,
            format_missing(&self.missing_human_productivity)
        );

        let _ = writeln!(s);
        let _ = writeln!(s, "## Capture Overhead");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "- Runtime: baseline `{} ms` -> capture-enabled `{} ms` (`+{} ms`, `+{:.2}%`)",
            self.baseline_runtime_ms_total,
            self.capture_runtime_ms_total,
            self.overhead_ms_total,
            self.overhead_pct
        );
        let _ = writeln!(
            s,
            "- Storage: raw bodies `{} B`, redacted bodies `{} B`, searchable retained store `{} B` (`{:.2} B/run`)",
            self.raw_body_bytes_total,
            self.redacted_body_bytes_total,
            self.retained_store_bytes,
            self.bytes_per_run_mean
        );
        let _ = writeln!(s);
        let _ = writeln!(s, "## Scope & Non-Gating Claims");
        let _ = writeln!(s);
        let _ = writeln!(
            s,
            "Huntley's (10 Nov 2026) factory-health metrics and Siegel's (18 Oct 2026) LLM-proxy claims are quoted strictly as unverified starting points, not acceptance gates. This lane stays strictly default-off and local, excludes closed-source DreamCoder and unreviewed Songe/`skill-distill` formats, leaves `kiln#56` and `kiln#91` untouched, and does not alter `trace-lab#1` or `trace-lab#3`."
        );
        s
    }
}

fn format_missing(entries: &[MissingMetricEntry]) -> String {
    if entries.is_empty() {
        return "none".into();
    }
    entries
        .iter()
        .map(|e| format!("{} ({})", e.run_id, e.reason))
        .collect::<Vec<_>>()
        .join(", ")
}

fn extract_search_tokens(value: &Value) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    collect_tokens(value, &mut tokens);
    tokens
}

fn collect_tokens(value: &Value, tokens: &mut BTreeSet<String>) {
    match value {
        Value::String(s) => {
            for raw in s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-') {
                let lower = raw.to_ascii_lowercase();
                if lower.len() >= 3 && lower.len() <= 48 {
                    tokens.insert(lower);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_tokens(item, tokens);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_tokens(v, tokens);
            }
        }
        _ => {}
    }
}

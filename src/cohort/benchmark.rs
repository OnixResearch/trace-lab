use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::cohort::index::TraceSearchIndex;
use crate::cohort::split::{SplitIsolationReport, validate_split_isolation};
use crate::cohort::types::{
    ArmInput, CohortBundle, CurationDecision, OutcomeStatus, Split, TrainingBudget, TrainingSpend,
};

pub const COMPARISON_SCHEMA: &str = "trace-lab.failed-trace-cohort-comparison.v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolViolation {
    pub code: &'static str,
    pub detail: String,
}

impl ProtocolViolation {
    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "detail": self.detail,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RateMetric {
    pub numerator: u64,
    pub denominator: u64,
    pub basis_points: u64,
    pub rate: f64,
}

impl RateMetric {
    pub fn compute(numerator: u64, denominator: u64) -> Self {
        if denominator == 0 {
            return Self {
                numerator,
                denominator,
                basis_points: 0,
                rate: 0.0,
            };
        }
        let num = u128::from(numerator);
        let den = u128::from(denominator);
        let basis_points = ((num * 10_000 + (den / 2)) / den) as u64;
        let scaled_micro = ((num * 1_000_000 + (den / 2)) / den) as u64;
        let rate = (scaled_micro as f64) / 1_000_000.0;
        Self {
            numerator,
            denominator,
            basis_points,
            rate,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "numerator": self.numerator,
            "denominator": self.denominator,
            "basis_points": self.basis_points,
            "rate": self.rate,
        })
    }

    pub fn percent_string(&self) -> String {
        format!(
            "{}.{:02}% ({}/{})",
            self.basis_points / 100,
            self.basis_points % 100,
            self.numerator,
            self.denominator
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DenominatorBreakdown {
    pub total_cases: u64,
    pub completed_parsed_cases: u64,
    pub unparsed_cases: u64,
    pub timed_out_cases: u64,
    pub errored_cases: u64,
    pub skipped_cases: u64,
}

impl DenominatorBreakdown {
    pub fn to_json(&self) -> Value {
        json!({
            "total_cases": self.total_cases,
            "completed_parsed_cases": self.completed_parsed_cases,
            "unparsed_cases": self.unparsed_cases,
            "timed_out_cases": self.timed_out_cases,
            "errored_cases": self.errored_cases,
            "skipped_cases": self.skipped_cases,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenerationTimeStats {
    pub sample_count: u64,
    pub min_ms: u64,
    pub median_ms: f64,
    pub mean_ms: f64,
    pub p95_ms: u64,
    pub max_ms: u64,
    pub completed_parsed_count: u64,
    pub completed_parsed_median_ms: Option<f64>,
    pub completed_parsed_mean_ms: Option<f64>,
}

impl GenerationTimeStats {
    pub fn to_json(&self) -> Value {
        json!({
            "sample_count": self.sample_count,
            "min_ms": self.min_ms,
            "median_ms": self.median_ms,
            "mean_ms": self.mean_ms,
            "p95_ms": self.p95_ms,
            "max_ms": self.max_ms,
            "completed_parsed_count": self.completed_parsed_count,
            "completed_parsed_median_ms": self.completed_parsed_median_ms,
            "completed_parsed_mean_ms": self.completed_parsed_mean_ms,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArmMetrics {
    pub arm_id: String,
    pub uses_failed_traces: bool,
    pub curated_row_count: usize,
    pub budget: TrainingBudget,
    pub spent: TrainingSpend,
    pub denominator: DenominatorBreakdown,
    pub format_validity_rate: RateMetric,
    pub independent_check_pass_rate: RateMetric,
    pub parsed_but_wrong_cases: u64,
    pub independent_check_pass_given_valid_format: Option<RateMetric>,
    pub model_judge_evaluated_cases: u64,
    pub model_judge_accept_rate: Option<RateMetric>,
    pub model_judge_false_positives: u64,
    pub generation_time_ms: GenerationTimeStats,
    pub repeated_failure_rate: RateMetric,
    pub novel_failure_cases: u64,
    pub failure_class_counts: BTreeMap<String, u64>,
}

impl ArmMetrics {
    pub fn to_json(&self) -> Value {
        json!({
            "arm_id": self.arm_id,
            "uses_failed_traces": self.uses_failed_traces,
            "curated_row_count": self.curated_row_count,
            "budget": self.budget.to_json(),
            "spent": self.spent.to_json(),
            "denominator": self.denominator.to_json(),
            "format_validity_rate": self.format_validity_rate.to_json(),
            "independent_check_pass_rate": self.independent_check_pass_rate.to_json(),
            "parsed_but_wrong_cases": self.parsed_but_wrong_cases,
            "independent_check_pass_given_valid_format": self
                .independent_check_pass_given_valid_format
                .as_ref()
                .map(RateMetric::to_json),
            "model_judge_evaluated_cases": self.model_judge_evaluated_cases,
            "model_judge_accept_rate": self
                .model_judge_accept_rate
                .as_ref()
                .map(RateMetric::to_json),
            "model_judge_false_positives": self.model_judge_false_positives,
            "generation_time_ms": self.generation_time_ms.to_json(),
            "repeated_failure_rate": self.repeated_failure_rate.to_json(),
            "novel_failure_cases": self.novel_failure_cases,
            "failure_class_counts": self.failure_class_counts,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CohortDeltas {
    pub outcome_classification: &'static str,
    pub independent_check_pass_delta_cases: i64,
    pub independent_check_pass_delta_bps: i64,
    pub format_validity_delta_cases: i64,
    pub format_validity_delta_bps: i64,
    pub repeated_failure_delta_cases: i64,
    pub repeated_failure_delta_bps: i64,
    pub generation_time_median_delta_ms: f64,
    pub generation_time_mean_delta_ms: f64,
    pub generation_time_p95_delta_ms: i64,
    pub per_failure_class_delta: BTreeMap<String, i64>,
}

impl CohortDeltas {
    pub fn to_json(&self) -> Value {
        json!({
            "outcome_classification": self.outcome_classification,
            "independent_check_pass_delta_cases": self.independent_check_pass_delta_cases,
            "independent_check_pass_delta_bps": self.independent_check_pass_delta_bps,
            "format_validity_delta_cases": self.format_validity_delta_cases,
            "format_validity_delta_bps": self.format_validity_delta_bps,
            "repeated_failure_delta_cases": self.repeated_failure_delta_cases,
            "repeated_failure_delta_bps": self.repeated_failure_delta_bps,
            "generation_time_median_delta_ms": self.generation_time_median_delta_ms,
            "generation_time_mean_delta_ms": self.generation_time_mean_delta_ms,
            "generation_time_p95_delta_ms": self.generation_time_p95_delta_ms,
            "per_failure_class_delta": self.per_failure_class_delta,
        })
    }
}

#[derive(Clone, Debug)]
pub struct CohortEvaluation {
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<ProtocolViolation>,
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub pinned_commits: BTreeMap<String, String>,
    pub replay_boundary_note: String,
    pub declared_budget: TrainingBudget,
    pub computed_eval_suite_blake3: String,
    pub budget_matched: bool,
    pub eval_suite_matched: bool,
    pub split_isolation: SplitIsolationReport,
    pub previously_seen_failure_classes: Vec<String>,
    pub base_model_baseline: Option<ArmMetrics>,
    pub no_trace_control: ArmMetrics,
    pub failed_trace_curated: ArmMetrics,
    pub curated_vs_control: Option<CohortDeltas>,
    pub search_index: TraceSearchIndex,
}

impl CohortEvaluation {
    pub fn comparison_json(&self) -> Value {
        let violations_json: Vec<Value> = self
            .violations
            .iter()
            .map(ProtocolViolation::to_json)
            .collect();
        json!({
            "schema": COMPARISON_SCHEMA,
            "experiment_id": self.experiment_id,
            "verdict": if self.valid { "completed" } else { "invalid" },
            "primary_issue": self.primary_issue,
            "default_off": self.default_off,
            "production_capture_enabled": self.production_capture_enabled,
            "pinned_commits": self.pinned_commits,
            "replay_boundary_note": self.replay_boundary_note,
            "third_party_claims_policy": "Third-party product claims (Prime Intellect, Datadog, Baseten) are non-gating context only; no_improvement and regressed are complete valid results.",
            "declared_budget": self.declared_budget.to_json(),
            "computed_eval_suite_blake3": self.computed_eval_suite_blake3,
            "protocol_checks": {
                "budget_matched": self.budget_matched,
                "eval_suite_matched": self.eval_suite_matched,
                "split_isolated": self.split_isolation.isolated,
                "violation_count": self.violations.len(),
                "violations": violations_json,
            },
            "split_isolation": self.split_isolation.to_json(),
            "previously_seen_failure_classes": self.previously_seen_failure_classes,
            "arms": {
                "base_model_baseline": self.base_model_baseline.as_ref().map(ArmMetrics::to_json),
                "no_trace_control": self.no_trace_control.to_json(),
                "failed_trace_curated": self.failed_trace_curated.to_json(),
            },
            "curated_vs_control": self.curated_vs_control.as_ref().map(CohortDeltas::to_json),
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Failed-Trace Cohort Benchmark Summary");
        let _ = writeln!(out);
        let _ = writeln!(out, "- **Experiment ID**: `{}`", self.experiment_id);
        let _ = writeln!(
            out,
            "- **Verdict**: `{}`{}",
            if self.valid { "completed" } else { "invalid" },
            self.primary_issue
                .map(|i| format!(" (`{i}`)"))
                .unwrap_or_default()
        );
        let _ = writeln!(
            out,
            "- **Default-Off / Production Capture**: `default_off={}`, `production_capture_enabled={}`",
            self.default_off, self.production_capture_enabled
        );
        let _ = writeln!(
            out,
            "- **Eval Suite**: `{}` (declared BLAKE3 `{}`, computed `{}`)",
            self.declared_budget.eval_suite_id,
            self.declared_budget.eval_suite_blake3,
            self.computed_eval_suite_blake3
        );
        let _ = writeln!(
            out,
            "- **Pre-Declared Budget**: `max_train_examples={}`, `max_train_tokens={}`, `max_train_steps={}`, `max_wall_time_ms={}`",
            self.declared_budget.max_train_examples,
            self.declared_budget.max_train_tokens,
            self.declared_budget.max_train_steps,
            self.declared_budget.max_wall_time_ms
        );
        let commits: Vec<String> = self
            .pinned_commits
            .iter()
            .map(|(k, v)| format!("`{k}@{v}`"))
            .collect();
        let _ = writeln!(out, "- **Pinned Commits**: {}", commits.join(", "));
        let _ = writeln!(out, "- **Replay Boundary**: {}", self.replay_boundary_note);
        let _ = writeln!(out);

        let _ = writeln!(out, "## Protocol Integrity Checks");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Trace-level & repeat-request split isolation: `{}` (`train={}`, `val={}`, `test={}`, `eval_cases={}`, `quarantined_rows={}`)",
            self.split_isolation.isolated,
            self.split_isolation
                .rows_by_split
                .get(&Split::Train)
                .copied()
                .unwrap_or(0),
            self.split_isolation
                .rows_by_split
                .get(&Split::Val)
                .copied()
                .unwrap_or(0),
            self.split_isolation
                .rows_by_split
                .get(&Split::Test)
                .copied()
                .unwrap_or(0),
            self.split_isolation.eval_case_count,
            self.split_isolation.quarantined_row_ids.len()
        );
        let _ = writeln!(out, "- Matched budget verified: `{}`", self.budget_matched);
        let _ = writeln!(
            out,
            "- Frozen held-out eval suite matched: `{}`",
            self.eval_suite_matched
        );
        if !self.violations.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "### Violations");
            let _ = writeln!(out);
            for v in &self.violations {
                let _ = writeln!(out, "- `{}`: {}", v.code, v.detail);
            }
        }
        let _ = writeln!(out);

        let _ = writeln!(out, "## Separated Arm Metrics (Exact Full Denominators)");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Arm | Denominator (`parsed/unparsed/timeout/err/skip`) | Format Validity | Independent Check Pass | Parsed-But-Wrong | Model Judge Accept (Non-Gating) | Gen Time ms (`med/mean/p95`) | Repeated Failure Rate |"
        );
        let _ = writeln!(out, "| --- | --- | --- | --- | ---: | --- | --- | --- |");

        let mut arms: Vec<&ArmMetrics> = Vec::new();
        if let Some(base) = &self.base_model_baseline {
            arms.push(base);
        }
        arms.push(&self.no_trace_control);
        arms.push(&self.failed_trace_curated);

        for arm in arms {
            let d = &arm.denominator;
            let judge_str = arm
                .model_judge_accept_rate
                .as_ref()
                .map(|r| {
                    format!(
                        "{} (FP={})",
                        r.percent_string(),
                        arm.model_judge_false_positives
                    )
                })
                .unwrap_or_else(|| "n/a".to_owned());
            let _ = writeln!(
                out,
                "| `{}` | `{}` (`{}/{}/{}/{}/{}`) | {} | {} | {} | {} | `{:.1} / {:.3} / {}` | {} |",
                arm.arm_id,
                d.total_cases,
                d.completed_parsed_cases,
                d.unparsed_cases,
                d.timed_out_cases,
                d.errored_cases,
                d.skipped_cases,
                arm.format_validity_rate.percent_string(),
                arm.independent_check_pass_rate.percent_string(),
                arm.parsed_but_wrong_cases,
                judge_str,
                arm.generation_time_ms.median_ms,
                arm.generation_time_ms.mean_ms,
                arm.generation_time_ms.p95_ms,
                arm.repeated_failure_rate.percent_string(),
            );
        }
        let _ = writeln!(out);

        if let Some(deltas) = &self.curated_vs_control {
            let _ = writeln!(out, "## Curated vs No-Trace Control");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "- **Outcome Classification**: `{}` (a finding of `no_improvement` or `regressed` is a complete result)",
                deltas.outcome_classification
            );
            let _ = writeln!(
                out,
                "- **Independent Check Pass Delta**: `{:+}` cases (`{:+.2} pp`)",
                deltas.independent_check_pass_delta_cases,
                (deltas.independent_check_pass_delta_bps as f64) / 100.0
            );
            let _ = writeln!(
                out,
                "- **Format Validity Delta**: `{:+}` cases (`{:+.2} pp`)",
                deltas.format_validity_delta_cases,
                (deltas.format_validity_delta_bps as f64) / 100.0
            );
            let _ = writeln!(
                out,
                "- **Repeated Failure Delta (previously-seen classes)**: `{:+}` cases (`{:+.2} pp`)",
                deltas.repeated_failure_delta_cases,
                (deltas.repeated_failure_delta_bps as f64) / 100.0
            );
            let _ = writeln!(
                out,
                "- **Generation Time Delta (ms)**: `median={:+.1}`, `mean={:+.3}`, `p95={:+}`",
                deltas.generation_time_median_delta_ms,
                deltas.generation_time_mean_delta_ms,
                deltas.generation_time_p95_delta_ms
            );
            let _ = writeln!(out);
        }

        let _ = writeln!(out, "## Retained Searchable Trace Inventory");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- Retained rows: `{}` (`failed={}`, `curated_keep={}`, `quarantined={}`, `total_body_bytes={}`)",
            self.search_index.records.len(),
            self.search_index.failed_row_count(),
            self.search_index.curated_keep_count(),
            self.search_index.quarantined_row_ids.len(),
            self.search_index.total_body_bytes
        );
        let seen_classes = if self.previously_seen_failure_classes.is_empty() {
            "none".to_owned()
        } else {
            self.previously_seen_failure_classes
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            out,
            "- Previously-seen training failure classes: {seen_classes}"
        );
        let _ = writeln!(out);
        let _ = writeln!(out, "## Scope & Non-Goals");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "This report measures a bounded local cohort under a pre-declared equal budget. It uses no hosted dashboard, no production default-on capture, and no third-party vendor claims as acceptance gates. Retained traces are not by themselves proof of execution, merge authority, or general runtime qualification."
        );
        out
    }
}

/// Evaluates a parsed cohort bundle: verifies default-off policy, trace-level split
/// isolation, matched training budgets, frozen held-out evaluation suite identity,
/// builds the bounded retained search index, and computes separated arm metrics.
// r[impl tracelab.failed-trace-cohort.benchmark]
pub fn evaluate(bundle: &CohortBundle) -> CohortEvaluation {
    let mut violations = Vec::new();

    if !bundle.default_off || bundle.production_capture_enabled {
        violations.push(ProtocolViolation {
            code: "policy-violation",
            detail: format!(
                "default_off={} production_capture_enabled={}; experiment must stay default-off with production capture disabled",
                bundle.default_off, bundle.production_capture_enabled
            ),
        });
    }

    let split_isolation = validate_split_isolation(bundle);
    if !split_isolation.isolated {
        violations.push(ProtocolViolation {
            code: "split-leakage",
            detail: format!(
                "{} cross-split trace or repeat-request leakage group(s) quarantined",
                split_isolation.leakage_records.len()
            ),
        });
    }

    let search_index = TraceSearchIndex::build(bundle, &split_isolation.quarantined_row_ids);

    // Budget parity and spend checks
    let mut budget_matched = true;
    if bundle.declared_budget.max_train_examples == 0
        || bundle.declared_budget.max_train_tokens == 0
        || bundle.declared_budget.max_train_steps == 0
        || bundle.declared_budget.max_wall_time_ms == 0
    {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "declared_budget caps must all be strictly positive".to_owned(),
        });
    }
    if bundle.no_trace_control.budget != bundle.declared_budget {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "no_trace_control declared budget differs from experiment declared_budget"
                .to_owned(),
        });
    }
    if bundle.failed_trace_curated.budget != bundle.declared_budget {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "failed_trace_curated declared budget differs from experiment declared_budget"
                .to_owned(),
        });
    }
    if !bundle
        .no_trace_control
        .spent
        .within_budget(&bundle.declared_budget)
    {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "no_trace_control spend exceeded declared_budget".to_owned(),
        });
    }
    if !bundle
        .failed_trace_curated
        .spent
        .within_budget(&bundle.declared_budget)
    {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "failed_trace_curated spend exceeded declared_budget".to_owned(),
        });
    }
    if let Some(base) = &bundle.base_model_baseline
        && !base.spent.is_zero()
    {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "base_model_baseline must have zero training spend".to_owned(),
        });
    }

    // Arm role checks
    if bundle.no_trace_control.uses_failed_traces {
        violations.push(ProtocolViolation {
            code: "arm-role-mismatch",
            detail: "no_trace_control must set uses_failed_traces=false".to_owned(),
        });
    }
    if !bundle.failed_trace_curated.uses_failed_traces {
        violations.push(ProtocolViolation {
            code: "arm-role-mismatch",
            detail: "failed_trace_curated must set uses_failed_traces=true".to_owned(),
        });
    }
    if let Some(base) = &bundle.base_model_baseline
        && base.uses_failed_traces
    {
        violations.push(ProtocolViolation {
            code: "arm-role-mismatch",
            detail: "base_model_baseline must set uses_failed_traces=false".to_owned(),
        });
    }

    // Curated row checks
    let row_by_id: BTreeMap<&str, &crate::cohort::types::RetainedTraceRow> = bundle
        .retained_traces
        .iter()
        .map(|r| (r.row_id.as_str(), r))
        .collect();
    if bundle.failed_trace_curated.curated_row_ids.is_empty() {
        violations.push(ProtocolViolation {
            code: "curated-row-invalid",
            detail: "failed_trace_curated must reference at least one curated failed train trace"
                .to_owned(),
        });
    }
    if (bundle.failed_trace_curated.curated_row_ids.len() as u64)
        > bundle.failed_trace_curated.spent.train_examples
    {
        budget_matched = false;
        violations.push(ProtocolViolation {
            code: "budget-mismatch",
            detail: "failed_trace_curated curated_row_ids count exceeds spent.train_examples"
                .to_owned(),
        });
    }
    for cid in &bundle.failed_trace_curated.curated_row_ids {
        match row_by_id.get(cid.as_str()) {
            None => violations.push(ProtocolViolation {
                code: "curated-row-invalid",
                detail: format!("curated_row_id `{cid}` does not exist in retained_traces"),
            }),
            Some(row) => {
                if row.split == Split::Train {
                    if row.curation_decision != CurationDecision::KeepForCohort {
                        violations.push(ProtocolViolation {
                            code: "curated-row-invalid",
                            detail: format!(
                                "curated_row_id `{cid}` has curation_decision `{}` instead of `keep_for_cohort`",
                                row.curation_decision.as_str()
                            ),
                        });
                    }
                    if !row.status.is_failure() {
                        violations.push(ProtocolViolation {
                            code: "curated-row-invalid",
                            detail: format!(
                                "curated_row_id `{cid}` has status `passed` rather than a failed trace"
                            ),
                        });
                    }
                }
            }
        }
    }

    // Frozen held-out eval suite checks
    let computed_eval_suite_blake3 = bundle.canonical_eval_suite_blake3();
    let mut eval_suite_matched = true;
    if bundle.declared_budget.eval_suite_blake3 != computed_eval_suite_blake3 {
        eval_suite_matched = false;
        violations.push(ProtocolViolation {
            code: "eval-suite-mismatch",
            detail: format!(
                "declared_budget.eval_suite_blake3 `{}` does not match canonical eval_cases digest `{}`",
                bundle.declared_budget.eval_suite_blake3, computed_eval_suite_blake3
            ),
        });
    }

    let expected_cases: BTreeSet<&str> = bundle
        .eval_cases
        .iter()
        .map(|c| c.case_id.as_str())
        .collect();

    let mut check_arm_suite = |arm: &ArmInput| {
        if arm.budget.eval_suite_id != bundle.declared_budget.eval_suite_id
            || arm.budget.eval_suite_blake3 != bundle.declared_budget.eval_suite_blake3
        {
            eval_suite_matched = false;
            violations.push(ProtocolViolation {
                code: "eval-suite-mismatch",
                detail: format!(
                    "arm `{}` eval suite identity does not match declared_budget",
                    arm.arm_id
                ),
            });
        }
        let observed: BTreeSet<&str> = arm.outcomes.iter().map(|o| o.case_id.as_str()).collect();
        if observed != expected_cases {
            eval_suite_matched = false;
            violations.push(ProtocolViolation {
                code: "eval-suite-mismatch",
                detail: format!(
                    "arm `{}` outcome case_ids ({}) do not exactly match frozen eval_cases ({})",
                    arm.arm_id,
                    observed.len(),
                    expected_cases.len()
                ),
            });
        }
    };

    if let Some(base) = &bundle.base_model_baseline {
        check_arm_suite(base);
    }
    check_arm_suite(&bundle.no_trace_control);
    check_arm_suite(&bundle.failed_trace_curated);

    // Previously-seen failure classes from retained failed training traces.
    let previously_seen_set: BTreeSet<String> = bundle
        .retained_traces
        .iter()
        .filter(|r| r.split == Split::Train && r.status.is_failure())
        .filter_map(|r| r.failure_class.clone())
        .collect();

    let base_model_baseline = bundle
        .base_model_baseline
        .as_ref()
        .map(|arm| compute_arm_metrics(arm, &previously_seen_set));
    let no_trace_control = compute_arm_metrics(&bundle.no_trace_control, &previously_seen_set);
    let failed_trace_curated =
        compute_arm_metrics(&bundle.failed_trace_curated, &previously_seen_set);

    let primary_issue = select_primary_issue(&violations);
    let valid = violations.is_empty();

    let curated_vs_control = if eval_suite_matched
        && no_trace_control.denominator.total_cases == failed_trace_curated.denominator.total_cases
    {
        Some(compute_deltas(&no_trace_control, &failed_trace_curated))
    } else {
        None
    };

    CohortEvaluation {
        valid,
        primary_issue,
        violations,
        experiment_id: bundle.experiment_id.clone(),
        default_off: bundle.default_off,
        production_capture_enabled: bundle.production_capture_enabled,
        pinned_commits: bundle.pinned_commits.clone(),
        replay_boundary_note: bundle.replay_boundary_note.clone(),
        declared_budget: bundle.declared_budget.clone(),
        computed_eval_suite_blake3,
        budget_matched,
        eval_suite_matched,
        split_isolation,
        previously_seen_failure_classes: previously_seen_set.into_iter().collect(),
        base_model_baseline,
        no_trace_control,
        failed_trace_curated,
        curated_vs_control,
        search_index,
    }
}

fn select_primary_issue(violations: &[ProtocolViolation]) -> Option<&'static str> {
    const PRIORITY: [&str; 6] = [
        "policy-violation",
        "split-leakage",
        "budget-mismatch",
        "eval-suite-mismatch",
        "arm-role-mismatch",
        "curated-row-invalid",
    ];
    for code in PRIORITY {
        if violations.iter().any(|v| v.code == code) {
            return Some(code);
        }
    }
    violations.first().map(|v| v.code)
}

fn compute_arm_metrics(
    arm: &ArmInput,
    previously_seen_failure_classes: &BTreeSet<String>,
) -> ArmMetrics {
    let total_cases = arm.outcomes.len() as u64;
    let mut completed_parsed_cases = 0u64;
    let mut unparsed_cases = 0u64;
    let mut timed_out_cases = 0u64;
    let mut errored_cases = 0u64;
    let mut skipped_cases = 0u64;

    let mut independent_passed_cases = 0u64;
    let mut model_judge_evaluated_cases = 0u64;
    let mut model_judge_accepted_cases = 0u64;
    let mut model_judge_false_positives = 0u64;

    let mut repeated_failure_cases = 0u64;
    let mut novel_failure_cases = 0u64;
    let mut failure_class_counts: BTreeMap<String, u64> = BTreeMap::new();

    let mut all_times: Vec<u64> = Vec::with_capacity(arm.outcomes.len());
    let mut parsed_times: Vec<u64> = Vec::new();

    for outcome in &arm.outcomes {
        all_times.push(outcome.generation_time_ms);
        match outcome.status {
            OutcomeStatus::CompletedParsed => {
                completed_parsed_cases += 1;
                parsed_times.push(outcome.generation_time_ms);
            }
            OutcomeStatus::Unparsed => unparsed_cases += 1,
            OutcomeStatus::TimedOut => timed_out_cases += 1,
            OutcomeStatus::Errored => errored_cases += 1,
            OutcomeStatus::Skipped => skipped_cases += 1,
        }

        if outcome.independent_check_passed {
            independent_passed_cases += 1;
        } else if let Some(fc) = &outcome.failure_class {
            *failure_class_counts.entry(fc.clone()).or_insert(0) += 1;
            if previously_seen_failure_classes.contains(fc) {
                repeated_failure_cases += 1;
            } else {
                novel_failure_cases += 1;
            }
        }

        if let Some(accepted) = outcome.model_judge_accepted {
            model_judge_evaluated_cases += 1;
            if accepted {
                model_judge_accepted_cases += 1;
                if !outcome.independent_check_passed {
                    model_judge_false_positives += 1;
                }
            }
        }
    }

    let denominator = DenominatorBreakdown {
        total_cases,
        completed_parsed_cases,
        unparsed_cases,
        timed_out_cases,
        errored_cases,
        skipped_cases,
    };

    let format_validity_rate = RateMetric::compute(completed_parsed_cases, total_cases);
    let independent_check_pass_rate = RateMetric::compute(independent_passed_cases, total_cases);
    let parsed_but_wrong_cases = completed_parsed_cases.saturating_sub(independent_passed_cases);
    let independent_check_pass_given_valid_format = if completed_parsed_cases > 0 {
        Some(RateMetric::compute(
            independent_passed_cases,
            completed_parsed_cases,
        ))
    } else {
        None
    };

    let model_judge_accept_rate = if model_judge_evaluated_cases > 0 {
        Some(RateMetric::compute(model_judge_accepted_cases, total_cases))
    } else {
        None
    };

    let generation_time_ms = compute_latency_stats(&mut all_times, &mut parsed_times);
    let repeated_failure_rate = RateMetric::compute(repeated_failure_cases, total_cases);

    ArmMetrics {
        arm_id: arm.arm_id.clone(),
        uses_failed_traces: arm.uses_failed_traces,
        curated_row_count: arm.curated_row_ids.len(),
        budget: arm.budget.clone(),
        spent: arm.spent.clone(),
        denominator,
        format_validity_rate,
        independent_check_pass_rate,
        parsed_but_wrong_cases,
        independent_check_pass_given_valid_format,
        model_judge_evaluated_cases,
        model_judge_accept_rate,
        model_judge_false_positives,
        generation_time_ms,
        repeated_failure_rate,
        novel_failure_cases,
        failure_class_counts,
    }
}

fn compute_latency_stats(all_times: &mut [u64], parsed_times: &mut [u64]) -> GenerationTimeStats {
    all_times.sort_unstable();
    parsed_times.sort_unstable();

    let n = all_times.len();
    let min_ms = all_times.first().copied().unwrap_or(0);
    let max_ms = all_times.last().copied().unwrap_or(0);
    let median_ms = median_sorted(all_times).unwrap_or(0.0);
    let mean_ms = mean_sorted_3dp(all_times).unwrap_or(0.0);
    let p95_ms = if n == 0 {
        0
    } else {
        let rank = (95 * n).div_ceil(100).saturating_sub(1).min(n - 1);
        all_times[rank]
    };

    let completed_parsed_median_ms = median_sorted(parsed_times);
    let completed_parsed_mean_ms = mean_sorted_3dp(parsed_times);

    GenerationTimeStats {
        sample_count: n as u64,
        min_ms,
        median_ms,
        mean_ms,
        p95_ms,
        max_ms,
        completed_parsed_count: parsed_times.len() as u64,
        completed_parsed_median_ms,
        completed_parsed_mean_ms,
    }
}

fn median_sorted(sorted: &[u64]) -> Option<f64> {
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n % 2 == 1 {
        Some(sorted[n / 2] as f64)
    } else {
        let sum = u128::from(sorted[n / 2 - 1]) + u128::from(sorted[n / 2]);
        Some((sum as f64) / 2.0)
    }
}

fn mean_sorted_3dp(sorted: &[u64]) -> Option<f64> {
    let n = sorted.len() as u128;
    if n == 0 {
        return None;
    }
    let sum: u128 = sorted.iter().map(|&v| u128::from(v)).sum();
    let scaled = (sum * 1000 + (n / 2)) / n;
    Some((scaled as f64) / 1000.0)
}

fn round_3dp(value: f64) -> f64 {
    let rounded = (value * 1000.0).round() / 1000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn compute_deltas(control: &ArmMetrics, curated: &ArmMetrics) -> CohortDeltas {
    let pass_delta_cases = curated.independent_check_pass_rate.numerator as i64
        - control.independent_check_pass_rate.numerator as i64;
    let pass_delta_bps = curated.independent_check_pass_rate.basis_points as i64
        - control.independent_check_pass_rate.basis_points as i64;
    let format_delta_cases = curated.format_validity_rate.numerator as i64
        - control.format_validity_rate.numerator as i64;
    let format_delta_bps = curated.format_validity_rate.basis_points as i64
        - control.format_validity_rate.basis_points as i64;
    let rep_delta_cases = curated.repeated_failure_rate.numerator as i64
        - control.repeated_failure_rate.numerator as i64;
    let rep_delta_bps = curated.repeated_failure_rate.basis_points as i64
        - control.repeated_failure_rate.basis_points as i64;

    let median_delta =
        round_3dp(curated.generation_time_ms.median_ms - control.generation_time_ms.median_ms);
    let mean_delta =
        round_3dp(curated.generation_time_ms.mean_ms - control.generation_time_ms.mean_ms);
    let p95_delta =
        curated.generation_time_ms.p95_ms as i64 - control.generation_time_ms.p95_ms as i64;

    let mut all_classes: BTreeSet<&str> = BTreeSet::new();
    for k in control.failure_class_counts.keys() {
        all_classes.insert(k.as_str());
    }
    for k in curated.failure_class_counts.keys() {
        all_classes.insert(k.as_str());
    }
    let mut per_failure_class_delta = BTreeMap::new();
    for cls in all_classes {
        let c_cnt = control.failure_class_counts.get(cls).copied().unwrap_or(0) as i64;
        let f_cnt = curated.failure_class_counts.get(cls).copied().unwrap_or(0) as i64;
        per_failure_class_delta.insert(cls.to_owned(), f_cnt - c_cnt);
    }

    let outcome_classification = match pass_delta_cases.cmp(&0) {
        std::cmp::Ordering::Greater => "improved",
        std::cmp::Ordering::Equal => "no_improvement",
        std::cmp::Ordering::Less => "regressed",
    };

    CohortDeltas {
        outcome_classification,
        independent_check_pass_delta_cases: pass_delta_cases,
        independent_check_pass_delta_bps: pass_delta_bps,
        format_validity_delta_cases: format_delta_cases,
        format_validity_delta_bps: format_delta_bps,
        repeated_failure_delta_cases: rep_delta_cases,
        repeated_failure_delta_bps: rep_delta_bps,
        generation_time_median_delta_ms: median_delta,
        generation_time_mean_delta_ms: mean_delta,
        generation_time_p95_delta_ms: p95_delta,
        per_failure_class_delta,
    }
}

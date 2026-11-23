use serde_json::{Value, json};

use crate::cohort::DEFAULT_COHORT_FIXTURE;
use crate::cohort::benchmark::evaluate;
use crate::cohort::index::SearchQuery;
use crate::cohort::split::assign_splits_by_trace;
use crate::cohort::types::{
    CurationDecision, OutcomeStatus, SourceKind, Split, TraceStatus, parse_bundle,
};

const NO_IMPROVEMENT_FIXTURE: &[u8] =
    include_bytes!("../../fixtures/failed-trace-cohort/no_improvement_cohort.json");

// r[verify tracelab.failed-trace-cohort.benchmark]
#[test]
fn default_cohort_parses_evaluates_cleanly_and_separates_all_metrics() {
    let bundle = parse_bundle(DEFAULT_COHORT_FIXTURE).expect("parse default cohort");
    let eval = evaluate(&bundle);

    assert!(eval.valid, "violations: {:?}", eval.violations);
    assert_eq!(eval.primary_issue, None);
    assert!(eval.split_isolation.isolated);
    assert!(eval.budget_matched);
    assert!(eval.eval_suite_matched);
    assert!(eval.default_off);
    assert!(!eval.production_capture_enabled);

    // Exact full denominator = 12 across all arms (including unparsed, timed_out, errored, skipped).
    let base = eval
        .base_model_baseline
        .as_ref()
        .expect("base model arm present");
    assert_eq!(base.denominator.total_cases, 12);
    assert_eq!(base.denominator.completed_parsed_cases, 6);
    assert_eq!(base.denominator.unparsed_cases, 2);
    assert_eq!(base.denominator.timed_out_cases, 2);
    assert_eq!(base.denominator.errored_cases, 1);
    assert_eq!(base.denominator.skipped_cases, 1);
    assert_eq!(base.format_validity_rate.numerator, 6);
    assert_eq!(base.independent_check_pass_rate.numerator, 4);
    assert_eq!(base.parsed_but_wrong_cases, 2);
    assert_eq!(base.model_judge_accept_rate.as_ref().unwrap().numerator, 5);
    assert_eq!(base.model_judge_false_positives, 1);

    let ctrl = &eval.no_trace_control;
    assert_eq!(ctrl.denominator.total_cases, 12);
    assert_eq!(ctrl.denominator.completed_parsed_cases, 9);
    assert_eq!(ctrl.denominator.unparsed_cases, 1);
    assert_eq!(ctrl.denominator.timed_out_cases, 1);
    assert_eq!(ctrl.denominator.errored_cases, 0);
    assert_eq!(ctrl.denominator.skipped_cases, 1);
    assert_eq!(ctrl.format_validity_rate.numerator, 9);
    assert_eq!(ctrl.independent_check_pass_rate.numerator, 7);
    assert_eq!(ctrl.parsed_but_wrong_cases, 2);
    assert_eq!(ctrl.repeated_failure_rate.numerator, 4);
    assert_eq!(ctrl.novel_failure_cases, 1);

    let cur = &eval.failed_trace_curated;
    assert_eq!(cur.denominator.total_cases, 12);
    assert_eq!(cur.denominator.completed_parsed_cases, 11);
    assert_eq!(cur.format_validity_rate.numerator, 11);
    assert_eq!(cur.independent_check_pass_rate.numerator, 10);
    assert_eq!(cur.parsed_but_wrong_cases, 1);
    assert_eq!(cur.repeated_failure_rate.numerator, 1);
    assert_eq!(cur.novel_failure_cases, 1);
    assert!(cur.generation_time_ms.median_ms < ctrl.generation_time_ms.median_ms);
    assert!(cur.generation_time_ms.p95_ms < ctrl.generation_time_ms.p95_ms);

    let deltas = eval.curated_vs_control.as_ref().expect("deltas computed");
    assert_eq!(deltas.outcome_classification, "improved");
    assert_eq!(deltas.independent_check_pass_delta_cases, 3);
    assert_eq!(deltas.format_validity_delta_cases, 2);
    assert_eq!(deltas.repeated_failure_delta_cases, -3);
}

// r[verify tracelab.failed-trace-cohort.benchmark]
#[test]
fn no_improvement_and_regressed_cohorts_complete_truthfully() {
    // 1. No-improvement fixture: format_validity & judge improved, but independent_check_pass tied.
    let bundle = parse_bundle(NO_IMPROVEMENT_FIXTURE).expect("parse no_improvement cohort");
    let eval = evaluate(&bundle);
    assert!(eval.valid, "violations: {:?}", eval.violations);
    let deltas = eval.curated_vs_control.as_ref().unwrap();
    assert_eq!(deltas.outcome_classification, "no_improvement");
    assert_eq!(deltas.independent_check_pass_delta_cases, 0);
    assert_eq!(deltas.format_validity_delta_cases, 1);
    assert_eq!(eval.failed_trace_curated.parsed_but_wrong_cases, 3);
    assert_eq!(eval.failed_trace_curated.model_judge_false_positives, 2);

    // 2. Regressed variant: curated loses 1 independent pass vs control -> still valid exit-0 finding!
    let mut regressed = bundle.clone();
    let outcome = regressed
        .failed_trace_curated
        .outcomes
        .iter_mut()
        .find(|o| o.case_id == "eval-001")
        .unwrap();
    outcome.independent_check_passed = false;
    outcome.failure_class = Some("tool_stale_drop".to_owned());
    let eval_reg = evaluate(&regressed);
    assert!(eval_reg.valid);
    let deltas_reg = eval_reg.curated_vs_control.as_ref().unwrap();
    assert_eq!(deltas_reg.outcome_classification, "regressed");
    assert_eq!(deltas_reg.independent_check_pass_delta_cases, -1);
}

// r[verify tracelab.failed-trace-cohort.index]
#[test]
fn search_index_retains_verbatim_bodies_and_supports_deterministic_multifacet_search() {
    let bundle = parse_bundle(DEFAULT_COHORT_FIXTURE).expect("parse default cohort");
    let eval = evaluate(&bundle);
    let idx = &eval.search_index;

    assert_eq!(idx.records.len(), 12);
    assert_eq!(idx.failed_row_count(), 11);
    assert_eq!(idx.curated_keep_count(), 6);
    assert!(idx.quarantined_row_ids.is_empty());

    // Search by failure_class + split
    let stale_train = idx.search(&SearchQuery {
        failure_class: Some("tool_stale_drop".to_owned()),
        split: Some(Split::Train),
        ..Default::default()
    });
    let ids: Vec<&str> = stale_train.iter().map(|r| r.row.row_id.as_str()).collect();
    assert_eq!(ids, vec!["row-001", "row-002"]);

    // Search by tag + curation decision + source_kind (Animus redacted exports)
    let animus_curated = idx.search(&SearchQuery {
        source_kind: Some(SourceKind::AnimusSessionExport),
        curation_decision: Some(CurationDecision::KeepForCohort),
        tag: Some("redacted".to_owned()),
        ..Default::default()
    });
    let animus_ids: Vec<&str> = animus_curated
        .iter()
        .map(|r| r.row.row_id.as_str())
        .collect();
    assert_eq!(animus_ids, vec!["row-005", "row-006"]);
    for rec in animus_curated {
        assert!(rec.row.redaction_applied);
        assert!(rec.row.body.is_object());
        let canonical = serde_json::to_vec(&rec.row.body).unwrap();
        assert_eq!(
            rec.row.body_blake3,
            blake3::hash(&canonical).to_hex().as_str()
        );
    }

    // Search by status + task_family + full-body text substring
    let text_hits = idx.search(&SearchQuery {
        task_family: Some("harbor_repair".to_owned()),
        status: Some(TraceStatus::Unparsed),
        text_contains: Some("patch_ref".to_owned()),
        only_failures: true,
        exclude_quarantined: true,
        ..Default::default()
    });
    assert_eq!(text_hits.len(), 1);
    assert_eq!(text_hits[0].row.row_id, "row-004");
}

// r[verify tracelab.failed-trace-cohort.split-isolation]
#[test]
fn detects_and_quarantines_cross_split_trace_and_repeat_request_leakage() {
    let base = parse_bundle(DEFAULT_COHORT_FIXTURE).expect("parse default cohort");

    // Case A: same trace_id placed in train and test retained rows
    let mut leaked_trace = base.clone();
    leaked_trace.retained_traces[1].split = Split::Test; // row-002 shares tr-rsi-001 with train row-001
    let eval_a = evaluate(&leaked_trace);
    assert!(!eval_a.valid);
    assert_eq!(eval_a.primary_issue, Some("split-leakage"));
    assert!(!eval_a.split_isolation.isolated);
    assert!(
        eval_a
            .split_isolation
            .quarantined_row_ids
            .contains("row-001")
    );
    assert!(
        eval_a
            .split_isolation
            .quarantined_row_ids
            .contains("row-002")
    );
    assert!(
        eval_a
            .search_index
            .records
            .iter()
            .find(|r| r.row.row_id == "row-001")
            .unwrap()
            .quarantined
    );

    // Case B: renamed trace_id, SAME request_fingerprint leaking from train into frozen eval_cases
    let mut leaked_repeat = base.clone();
    leaked_repeat.eval_cases[0].request_fingerprint =
        leaked_repeat.retained_traces[0].request_fingerprint.clone();
    // Recompute eval_suite_blake3 so only split-leakage triggers!
    let new_b3 = leaked_repeat.canonical_eval_suite_blake3();
    leaked_repeat.declared_budget.eval_suite_blake3 = new_b3.clone();
    leaked_repeat.no_trace_control.budget.eval_suite_blake3 = new_b3.clone();
    leaked_repeat.failed_trace_curated.budget.eval_suite_blake3 = new_b3.clone();
    if let Some(bm) = leaked_repeat.base_model_baseline.as_mut() {
        bm.budget.eval_suite_blake3 = new_b3;
    }
    let eval_b = evaluate(&leaked_repeat);
    assert!(!eval_b.valid);
    assert_eq!(eval_b.primary_issue, Some("split-leakage"));
    assert!(
        eval_b
            .split_isolation
            .leakage_records
            .iter()
            .any(|r| r.group_kind == "request_fingerprint" && r.group_id == "fp-rsi-stale-001")
    );
    assert!(
        eval_b
            .split_isolation
            .quarantined_row_ids
            .contains("row-001")
    );

    // Case C: curated_row_ids references a val or test row
    let mut leaked_curated = base.clone();
    leaked_curated
        .failed_trace_curated
        .curated_row_ids
        .push("row-012".to_owned()); // row-012 is in Split::Test
    let eval_c = evaluate(&leaked_curated);
    assert!(!eval_c.valid);
    assert_eq!(eval_c.primary_issue, Some("split-leakage"));
    assert!(
        eval_c
            .split_isolation
            .leakage_records
            .iter()
            .any(|r| r.group_kind == "curated_non_train_row" && r.group_id == "row-012")
    );
    assert!(
        eval_c
            .split_isolation
            .quarantined_row_ids
            .contains("row-012")
    );
}

// r[verify tracelab.failed-trace-cohort.split-isolation]
#[test]
fn deterministic_trace_grouped_splitter_keeps_repeats_and_connected_components_together() {
    let items = vec![
        ("tr-a".to_owned(), "fp-1".to_owned()),
        ("tr-a".to_owned(), "fp-2".to_owned()), // same trace_id as idx 0
        ("tr-b".to_owned(), "fp-2".to_owned()), // shares fp-2 with idx 1 (transitive repeat!)
        ("tr-c".to_owned(), "fp-3".to_owned()),
        ("tr-c".to_owned(), "fp-3".to_owned()), // exact repeat
        ("tr-d".to_owned(), "fp-4".to_owned()),
        ("tr-e".to_owned(), "fp-5".to_owned()),
    ];
    let splits1 = assign_splits_by_trace(&items, 7000, 1500).expect("assign splits");
    let splits2 = assign_splits_by_trace(&items, 7000, 1500).expect("assign splits repeat");
    assert_eq!(splits1, splits2, "splitter must be deterministic");
    // Connected component {0, 1, 2} must all land in the exact same split.
    assert_eq!(splits1[0], splits1[1]);
    assert_eq!(splits1[1], splits1[2]);
    // Exact repeat {3, 4} must land in the exact same split.
    assert_eq!(splits1[3], splits1[4]);
    // Invalid ratios rejected
    assert_eq!(
        assign_splits_by_trace(&items, 8000, 3000),
        Err("invalid-split-ratios")
    );
}

// r[verify tracelab.failed-trace-cohort.benchmark]
#[test]
fn rejects_budget_mismatch_overrun_policy_violation_and_eval_suite_tampering() {
    let base = parse_bundle(DEFAULT_COHORT_FIXTURE).expect("parse default cohort");

    // 1. Curated arm declares higher token budget than control
    let mut mismatch = base.clone();
    mismatch.failed_trace_curated.budget.max_train_tokens += 1000;
    let ev1 = evaluate(&mismatch);
    assert!(!ev1.valid);
    assert_eq!(ev1.primary_issue, Some("budget-mismatch"));
    assert!(!ev1.budget_matched);

    // 2. Curated arm spends more steps than declared_budget
    let mut overrun = base.clone();
    overrun.failed_trace_curated.spent.train_steps = overrun.declared_budget.max_train_steps + 1;
    let ev2 = evaluate(&overrun);
    assert!(!ev2.valid);
    assert_eq!(ev2.primary_issue, Some("budget-mismatch"));

    // 3. Base model baseline tries to spend training tokens
    let mut base_spend = base.clone();
    base_spend
        .base_model_baseline
        .as_mut()
        .unwrap()
        .spent
        .train_tokens = 10;
    let ev3 = evaluate(&base_spend);
    assert!(!ev3.valid);
    assert_eq!(ev3.primary_issue, Some("budget-mismatch"));

    // 4. Control arm drops one eval case to inflate pass rate
    let mut dropped_case = base.clone();
    dropped_case.no_trace_control.outcomes.pop();
    let ev4 = evaluate(&dropped_case);
    assert!(!ev4.valid);
    assert_eq!(ev4.primary_issue, Some("eval-suite-mismatch"));
    assert!(!ev4.eval_suite_matched);

    // 5. Production capture enabled -> policy violation
    let mut prod_on = base.clone();
    prod_on.production_capture_enabled = true;
    let ev5 = evaluate(&prod_on);
    assert!(!ev5.valid);
    assert_eq!(ev5.primary_issue, Some("policy-violation"));
}

// r[verify tracelab.failed-trace-cohort.index]
// r[verify tracelab.failed-trace-cohort.benchmark]
#[test]
fn rejects_duplicate_json_keys_path_leaks_and_contradictory_outcomes() {
    // 1. Duplicate key at root
    let dup_root = br#"{"schema":"trace-lab.failed-trace-cohort-bundle.v1","default_off":false,"default_off":true}"#;
    assert_eq!(parse_bundle(dup_root), Err("duplicate-json-key"));

    // 2. Unicode-escaped duplicate key inside nested object
    let default_text = std::str::from_utf8(DEFAULT_COHORT_FIXTURE).unwrap();
    let unicode_dup = default_text.replacen(
        "\"trace_id\": \"tr-rsi-001\",",
        "\"trace_id\": \"tr-rsi-001\", \"\\u0074race_id\": \"tr-evil\",",
        1,
    );
    assert_eq!(
        parse_bundle(unicode_dup.as_bytes()),
        Err("duplicate-json-key")
    );

    // 3. Literal and unicode-escaped /home/ path leaks rejected
    let path_leak = default_text.replacen("trial-rsi-001", "/home/user/secret/trial-rsi-001", 1);
    assert_eq!(parse_bundle(path_leak.as_bytes()), Err("host-path-leak"));

    let escaped_path_leak =
        default_text.replacen("trial-rsi-001", "\\u002fhome\\u002fuser\\u002fsecret", 1);
    assert_eq!(
        parse_bundle(escaped_path_leak.as_bytes()),
        Err("host-path-leak")
    );

    // 4. Contradictory outcome: unparsed row claiming independent_check_passed = true
    let mut doc: Value = serde_json::from_slice(DEFAULT_COHORT_FIXTURE).unwrap();
    doc["arms"]["no_trace_control"]["outcomes"][5] = json!({
        "case_id": "eval-006",
        "status": "unparsed",
        "format_valid": false,
        "independent_check_passed": true,
        "model_judge_accepted": false,
        "generation_time_ms": 1910,
        "failure_class": null
    });
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&doc).unwrap()),
        Err("contradictory-outcome")
    );

    // 5. Contradictory outcome: unparsed row claiming format_valid = true
    doc["arms"]["no_trace_control"]["outcomes"][5] = json!({
        "case_id": "eval-006",
        "status": "unparsed",
        "format_valid": true,
        "independent_check_passed": false,
        "model_judge_accepted": false,
        "generation_time_ms": 1910,
        "failure_class": "schema_parse_error"
    });
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&doc).unwrap()),
        Err("contradictory-outcome")
    );

    // 6. Contradictory outcome: parsed-but-wrong missing failure_class
    doc["arms"]["no_trace_control"]["outcomes"][5] = json!({
        "case_id": "eval-006",
        "status": "completed_parsed",
        "format_valid": true,
        "independent_check_passed": false,
        "model_judge_accepted": false,
        "generation_time_ms": 1910,
        "failure_class": null
    });
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&doc).unwrap()),
        Err("missing-outcome-failure-class")
    );

    // 7. Parsed-but-wrong WITH failure_class IS valid and clearly separated from unparsed!
    doc["arms"]["no_trace_control"]["outcomes"][5] = json!({
        "case_id": "eval-006",
        "status": "completed_parsed",
        "format_valid": true,
        "independent_check_passed": false,
        "model_judge_accepted": true,
        "generation_time_ms": 1910,
        "failure_class": "missing_patch_verification"
    });
    let parsed_wrong_bundle =
        parse_bundle(&serde_json::to_vec(&doc).unwrap()).expect("parsed-but-wrong is valid");
    assert_eq!(
        parsed_wrong_bundle.no_trace_control.outcomes[5].status,
        OutcomeStatus::CompletedParsed
    );
    let ev = evaluate(&parsed_wrong_bundle);
    assert!(ev.valid);
    assert_eq!(ev.no_trace_control.format_validity_rate.numerator, 10);
    assert_eq!(ev.no_trace_control.independent_check_pass_rate.numerator, 7);
    assert_eq!(ev.no_trace_control.parsed_but_wrong_cases, 3);
    assert_eq!(ev.no_trace_control.denominator.unparsed_cases, 0);
}

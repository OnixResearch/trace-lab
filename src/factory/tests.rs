use serde_json::{Value, json};

use crate::factory::redact::{RedactionCounts, contains_unredacted_sensitive, redact_text};
use crate::factory::{DEFAULT_FACTORY_FIXTURE, evaluate, parse_bundle};

// r[verify tracelab.factory-health-capture.default-off]
// r[verify tracelab.factory-health-capture.redaction-roundtrip]
// r[verify tracelab.factory-health-capture.metrics-report]
#[test]
fn default_factory_fixture_captures_redacts_and_reports_missing_metrics_truthfully() {
    let bundle = parse_bundle(DEFAULT_FACTORY_FIXTURE).expect("default factory fixture parses");
    let eval = evaluate(&bundle);
    assert!(eval.valid);
    assert_eq!(eval.total_runs, 6);
    assert_eq!(eval.merged_runs, 4);
    assert_eq!(eval.failed_runs, 1);
    assert_eq!(eval.abandoned_runs, 1);
    assert_eq!(eval.round_trip_verified, 6);
    assert_eq!(eval.round_trip_mismatches, 0);
    assert_eq!(eval.unredacted_leak_count, 0);
    assert_eq!(eval.total_redactions.secret_redactions, 1);
    assert_eq!(eval.total_redactions.pii_redactions, 1);
    assert_eq!(eval.missing_time_to_merge.len(), 2);
    assert_eq!(eval.missing_ideation_to_merge.len(), 3);
    assert_eq!(eval.missing_token_spend.len(), 1);
    assert_eq!(eval.missing_incident_audit.len(), 1);
    assert_eq!(eval.total_incidents, 2);
    assert!(eval.overhead_ms_total > 0);
    assert!(
        eval.search_by_token("quorum")
            .contains(&"run-rsi-002".to_owned())
    );
}

// r[verify tracelab.factory-health-capture.redaction-roundtrip]
#[test]
fn redactor_scrubs_home_paths_secrets_and_emails_without_leaks() {
    let home_seg = ["/ho", "me/synthetic-user/work/repo/src/lib.rs"].concat();
    let api_key = ["sk-", "projSyntheticKey12345678"].concat();
    let gh_tok = ["ghp_", "SyntheticToken9876543210"].concat();
    let aws_key = ["AKIA", "0123456789ABCDEF"].concat();
    let raw = format!(
        "Edited {home_seg} with key={api_key}, gh={gh_tok}, aws={aws_key}, auth=Bearer mySecretToken999, mail=alice.dev@example.org."
    );
    let mut counts = RedactionCounts::default();
    let cleaned = redact_text(&raw, &mut counts);
    assert_eq!(counts.path_redactions, 1);
    assert_eq!(counts.secret_redactions, 4);
    assert_eq!(counts.pii_redactions, 1);
    assert!(!contains_unredacted_sensitive(&cleaned));
    assert!(cleaned.contains("<REDACTED_PATH>"));
    assert!(cleaned.contains("<REDACTED_SECRET>"));
    assert!(cleaned.contains("<REDACTED_EMAIL>"));
}

// r[verify tracelab.factory-health-capture.default-off]
#[test]
fn rejects_excluded_formats_policy_violations_duplicate_keys_and_metadata_path_leaks() {
    // Excluded format: dreamcoder
    let mut dc: Value = serde_json::from_slice(DEFAULT_FACTORY_FIXTURE).unwrap();
    dc["runs"][0]["source_kind"] = json!("dreamcoder");
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&dc).unwrap()),
        Err("excluded-ingest-format")
    );

    // Excluded format: songe
    let mut songe: Value = serde_json::from_slice(DEFAULT_FACTORY_FIXTURE).unwrap();
    songe["runs"][0]["source_kind"] = json!("songe");
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&songe).unwrap()),
        Err("excluded-ingest-format")
    );

    // Metadata /home/ leak rejected
    let mut leak: Value = serde_json::from_slice(DEFAULT_FACTORY_FIXTURE).unwrap();
    leak["runs"][0]["run_id"] = json!(["/ho", "me/leak/run-1"].concat());
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&leak).unwrap()),
        Err("host-path-leak")
    );

    // Policy violation: production_capture_enabled = true
    let mut pol: Value = serde_json::from_slice(DEFAULT_FACTORY_FIXTURE).unwrap();
    pol["production_capture_enabled"] = json!(true);
    let bundle = parse_bundle(&serde_json::to_vec(&pol).unwrap()).unwrap();
    let eval = evaluate(&bundle);
    assert!(!eval.valid);
    assert_eq!(eval.primary_issue, Some("policy-violation"));

    // Duplicate JSON key rejected
    let dup = std::str::from_utf8(DEFAULT_FACTORY_FIXTURE)
        .unwrap()
        .replacen(
            "\"default_off\": true,",
            "\"default_off\": false, \"default_off\": true,",
            1,
        );
    assert_eq!(parse_bundle(dup.as_bytes()), Err("duplicate-json-key"));
}

// r[verify tracelab.factory-health-capture.metrics-report]
#[test]
fn partial_telemetry_does_not_treat_unknown_merged_tokens_or_incidents_as_zero() {
    let raw = include_bytes!("../../fixtures/factory-health-capture/partial_telemetry_runs.json");
    let bundle = parse_bundle(raw).expect("partial telemetry parses");
    let eval = evaluate(&bundle);
    assert!(eval.valid);
    assert_eq!(eval.merged_runs, 1);
    assert_eq!(eval.merged_runs_with_token_telemetry, 0);
    assert_eq!(eval.merged_runs_with_incident_audit, 0);
    assert_eq!(eval.tokens_per_merged_change, None);
    assert_eq!(eval.merged_token_share, None);
    assert_eq!(eval.incidents_per_merged_change, None);
    let report = eval.factory_health_json();
    assert!(
        report["factory_metrics"]["token_spend_relative_to_merge"]["tokens_per_merged_change"]
            .is_null()
    );
    assert!(
        report["factory_metrics"]["token_spend_relative_to_merge"]["merged_token_share"].is_null()
    );
    assert!(report["factory_metrics"]["incident_counts"]["incidents_per_merged_change"].is_null());
}

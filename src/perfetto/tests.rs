use serde_json::{Value, json};

use crate::perfetto::{DEFAULT_PERFETTO_FIXTURE, evaluate, parse_bundle};

// r[verify tracelab.perfetto-browse-compare.export]
// r[verify tracelab.perfetto-browse-compare.comparison]
#[test]
fn default_perfetto_export_validates_schema_and_locates_failed_step() {
    let bundle = parse_bundle(DEFAULT_PERFETTO_FIXTURE).expect("default perfetto fixture parses");
    let eval = evaluate(&bundle);
    assert!(eval.valid);
    assert!(eval.trace_event_schema_valid);
    assert!(eval.failed_step_locatable_in_perfetto);
    assert_eq!(eval.exported_span_count, 6);
    assert_eq!(eval.spans_with_step_id, 5);
    assert!(eval.perfetto_on_disk_bytes > 0);
    assert!(eval.perfetto_compression_verified);
    assert_eq!(
        eval.matching_perfetto_events,
        vec!["commit_decision_stale_drop"]
    );
    assert_eq!(
        eval.dreamcoder_column_status,
        "not comparable without running the binary"
    );
}

// r[verify tracelab.perfetto-browse-compare.export]
#[test]
fn missing_step_id_is_truthfully_recorded_not_locatable() {
    let raw = include_bytes!("../../fixtures/perfetto-browse-compare/missing_step_id_run.json");
    let bundle = parse_bundle(raw).expect("missing-step-id fixture parses");
    let eval = evaluate(&bundle);
    assert!(eval.valid);
    assert!(eval.trace_event_schema_valid);
    assert!(!eval.failed_step_locatable_in_perfetto);
    assert!(eval.matching_perfetto_events.is_empty());
}

// r[verify tracelab.perfetto-browse-compare.export]
#[test]
fn rejects_hosted_upload_flux_profiler_intel_pt_duplicate_keys_and_home_leaks() {
    let mut upload: Value = serde_json::from_slice(DEFAULT_PERFETTO_FIXTURE).unwrap();
    upload["hosted_upload_required"] = json!(true);
    let b1 = parse_bundle(&serde_json::to_vec(&upload).unwrap()).unwrap();
    let e1 = evaluate(&b1);
    assert_eq!(e1.primary_issue, Some("policy-violation"));
    // Protocol section must echo actual violating bundle booleans (never hardcoded false/true)
    assert_eq!(e1.report_json()["protocol"]["hosted_upload_required"], true);

    let mut flux: Value = serde_json::from_slice(DEFAULT_PERFETTO_FIXTURE).unwrap();
    flux["uses_flux_profiler"] = json!(true);
    let b2 = parse_bundle(&serde_json::to_vec(&flux).unwrap()).unwrap();
    let e2 = evaluate(&b2);
    assert_eq!(e2.primary_issue, Some("policy-violation"));
    assert_eq!(e2.report_json()["protocol"]["uses_flux_profiler"], true);

    // Overflow guard on failed span timestamp: start_us + dur_us saturates without panic
    let mut big_ts: Value = serde_json::from_slice(DEFAULT_PERFETTO_FIXTURE).unwrap();
    big_ts["spans"][4]["start_us"] = json!(u64::MAX - 5);
    big_ts["spans"][4]["dur_us"] = json!(100u64);
    let b_ts = parse_bundle(&serde_json::to_vec(&big_ts).unwrap()).unwrap();
    let e_ts = evaluate(&b_ts);
    assert!(e_ts.valid);
    assert!(e_ts.trace_event_schema_valid);

    let mut leak: Value = serde_json::from_slice(DEFAULT_PERFETTO_FIXTURE).unwrap();
    leak["local_viewer"] = json!(["/ho", "me/user/perfetto"].concat());
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&leak).unwrap()),
        Err("host-path-leak")
    );

    let dup = std::str::from_utf8(DEFAULT_PERFETTO_FIXTURE)
        .unwrap()
        .replacen(
            "\"root_required\": false,",
            "\"root_required\": true, \"root_required\": false,",
            1,
        );
    assert_eq!(parse_bundle(dup.as_bytes()), Err("duplicate-json-key"));
}

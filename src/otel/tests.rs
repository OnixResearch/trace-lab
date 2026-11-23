use serde_json::{Value, json};

use crate::otel::{DEFAULT_OTEL_FIXTURE, evaluate, parse_bundle};

// r[verify tracelab.otel-store-benchmark.mapping]
// r[verify tracelab.otel-store-benchmark.layout-comparison]
// r[verify tracelab.otel-store-benchmark.search-latency]
#[test]
fn default_otel_sample_measures_truncation_drops_layout_b_rebuild_and_scan_reduction() {
    let bundle = parse_bundle(DEFAULT_OTEL_FIXTURE).expect("default otel fixture parses");
    let eval = evaluate(&bundle);
    assert!(eval.valid);
    assert_eq!(eval.spans_exported, 12);
    assert_eq!(eval.spans_ingested, 11);
    assert_eq!(eval.spans_dropped, 1);
    assert!(!eval.truncated_records.is_empty());
    assert!(!eval.issue_1_full_trial_bodies_recoverable);
    assert!(eval.compression_round_trip_verified);
    assert_eq!(eval.calls_checked_for_rebuild, 12);
    assert_eq!(eval.calls_rebuilt_exact, 12);
    assert!(eval.rebuild_mismatches.is_empty());
    assert!(eval.layout_a_total_raw_bytes > eval.layout_b_total_raw_bytes);
    assert!(!eval.store_supports_native_layout_b);
    for q in &eval.query_results {
        assert!(q.hit_set_parity);
        assert!(q.layout_a_bytes_scanned > q.layout_b_bytes_scanned);
    }
}

// r[verify tracelab.otel-store-benchmark.mapping]
#[test]
fn lossless_within_cap_sample_recovers_full_issue_1_bodies() {
    let raw = include_bytes!("../../fixtures/otel-store-benchmark/lossless_within_cap_sample.json");
    let bundle = parse_bundle(raw).expect("lossless sample parses");
    let eval = evaluate(&bundle);
    assert!(eval.valid);
    assert_eq!(eval.spans_dropped, 0);
    assert!(eval.truncated_records.is_empty());
    assert!(eval.issue_1_full_trial_bodies_recoverable);
}

// r[verify tracelab.otel-store-benchmark.mapping]
#[test]
fn rejects_hosted_saas_non_loopback_endpoints_duplicate_keys_and_home_leaks() {
    let mut cloud: Value = serde_json::from_slice(DEFAULT_OTEL_FIXTURE).unwrap();
    cloud["target_store"] = json!("langfuse_cloud");
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&cloud).unwrap()),
        Err("hosted-saas-forbidden")
    );

    let mut remote: Value = serde_json::from_slice(DEFAULT_OTEL_FIXTURE).unwrap();
    remote["target_endpoint"] = json!("https://cloud.langfuse.com/api/public/otel");
    let bundle = parse_bundle(&serde_json::to_vec(&remote).unwrap()).unwrap();
    let eval = evaluate(&bundle);
    assert!(!eval.valid);
    assert_eq!(eval.primary_issue, Some("hosted-saas-forbidden"));

    let mut leak: Value = serde_json::from_slice(DEFAULT_OTEL_FIXTURE).unwrap();
    leak["hardware_profile"] = json!(["/ho", "me/user/host"].concat());
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&leak).unwrap()),
        Err("host-path-leak")
    );

    let dup = std::str::from_utf8(DEFAULT_OTEL_FIXTURE).unwrap().replacen(
        "\"hosted_saas_used\": false,",
        "\"hosted_saas_used\": true, \"hosted_saas_used\": false,",
        1,
    );
    assert_eq!(parse_bundle(dup.as_bytes()), Err("duplicate-json-key"));

    // Userinfo / port-bypass loopback URLs MUST be rejected
    for spoof in [
        "http://localhost:80@cloud.langfuse.com/api/public/otel",
        "http://127.0.0.1:0/v1/traces",
        "http://127.0.0.1:99999/v1/traces",
        "http://localhost:6006?host=cloud.langfuse.com",
        "http://[::1]:6006@evil.example/v1/traces",
    ] {
        let mut s: Value = serde_json::from_slice(DEFAULT_OTEL_FIXTURE).unwrap();
        s["target_endpoint"] = json!(spoof);
        let b = parse_bundle(&serde_json::to_vec(&s).unwrap()).unwrap();
        let e = evaluate(&b);
        assert!(!e.valid, "spoofed endpoint must fail: {spoof}");
        assert_eq!(e.primary_issue, Some("hosted-saas-forbidden"));
    }

    // Output message exceeding store_content_cap_bytes triggers truncation + non-recoverability
    let mut big_out: Value = serde_json::from_slice(include_bytes!(
        "../../fixtures/otel-store-benchmark/lossless_within_cap_sample.json"
    ))
    .unwrap();
    big_out["store_content_cap_bytes"] = json!(300);
    big_out["runs"][0]["turns"][0]["response_message"]["content"] = json!("X".repeat(400));
    let b_out = parse_bundle(&serde_json::to_vec(&big_out).unwrap()).unwrap();
    let e_out = evaluate(&b_out);
    assert!(e_out.valid);
    assert!(!e_out.issue_1_full_trial_bodies_recoverable);
    assert!(
        e_out
            .truncated_records
            .iter()
            .any(|t| t.field == "gen_ai.output.messages")
    );
}

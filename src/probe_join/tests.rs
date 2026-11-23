use serde_json::{Value, json};

use crate::probe_join::{DEFAULT_PROBE_JOIN_FIXTURE, JoinFlags, evaluate, parse_bundle};

// r[verify tracelab.probe-span-join.default-off-protocol]
// r[verify tracelab.probe-span-join.conservation-and-correctness]
// r[verify tracelab.probe-span-join.overhead-and-platform]
#[test]
fn default_join_conserves_all_spans_and_probes_and_verifies_failed_step() {
    let bundle = parse_bundle(DEFAULT_PROBE_JOIN_FIXTURE).expect("default join fixture parses");
    let eval = evaluate(
        &bundle,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: true,
        },
    );
    assert!(eval.valid);
    assert!(eval.join_correctness_passed);
    assert!(eval.tracing_conservation_exact);
    assert!(eval.usdt_conservation_exact);
    assert_eq!(eval.tracing_spans_in, 5);
    assert_eq!(eval.tracing_matched, 5);
    assert_eq!(eval.usdt_probes_in, 5);
    assert_eq!(eval.usdt_matched, 5);
    assert_eq!(eval.failed_agent_steps, 1);
    assert!(eval.tracing_trace_uncompressed_bytes > 0);
    assert!(eval.usdt_log_uncompressed_bytes > 0);
}

// r[verify tracelab.probe-span-join.default-off-protocol]
#[test]
fn asahi_usdt_failure_still_passes_no_root_tracing_join() {
    let raw = include_bytes!("../../fixtures/probe-span-join/asahi_usdt_unavailable.json");
    let bundle = parse_bundle(raw).expect("asahi fixture parses");
    let eval = evaluate(
        &bundle,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: true,
        },
    );
    assert!(eval.valid);
    assert!(!eval.usdt_active);
    assert_eq!(eval.usdt_status, "failed_asahi_page_size");
    assert!(eval.join_correctness_passed);
    assert_eq!(eval.tracing_matched, 2);
}

// r[verify tracelab.probe-span-join.conservation-and-correctness]
#[test]
fn missing_failed_step_span_duplicate_id_and_clock_skew_fail_strictly() {
    // 1. Missing failed step span -> failed-step-join-mismatch
    let mut missing: Value = serde_json::from_slice(DEFAULT_PROBE_JOIN_FIXTURE).unwrap();
    missing["tracing_spans"].as_array_mut().unwrap().remove(3);
    let b1 = parse_bundle(&serde_json::to_vec(&missing).unwrap()).unwrap();
    let e1 = evaluate(
        &b1,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: false,
        },
    );
    assert!(!e1.valid);
    assert!(!e1.join_correctness_passed);
    assert_eq!(e1.primary_issue, Some("failed-step-join-mismatch"));
    assert!(e1.tracing_conservation_exact);

    // 2. Duplicate span_id -> duplicate-join-id
    let mut dup_span: Value = serde_json::from_slice(DEFAULT_PROBE_JOIN_FIXTURE).unwrap();
    dup_span["tracing_spans"][1]["span_id"] = json!("sp-001");
    let b2 = parse_bundle(&serde_json::to_vec(&dup_span).unwrap()).unwrap();
    let e2 = evaluate(
        &b2,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: false,
        },
    );
    assert!(!e2.valid);
    assert_eq!(e2.primary_issue, Some("duplicate-join-id"));
    assert_eq!(e2.tracing_duplicate_conflicts, 1);
    assert!(e2.tracing_conservation_exact);

    // 3. Clock skew exceeded -> clock-skew-exceeded
    let mut skewed: Value = serde_json::from_slice(DEFAULT_PROBE_JOIN_FIXTURE).unwrap();
    skewed["tracing_spans"][3]["start_ns"] = json!(1800000000u64);
    let b3 = parse_bundle(&serde_json::to_vec(&skewed).unwrap()).unwrap();
    let e3 = evaluate(
        &b3,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: false,
        },
    );
    assert!(!e3.valid);
    assert_eq!(e3.primary_issue, Some("clock-skew-exceeded"));
    assert_eq!(e3.tracing_skewed, 1);
    assert!(e3.tracing_conservation_exact);

    // 4. USDT span_id/thread_id mismatch -> usdt-span-id-mismatch
    let mut bad_probe: Value = serde_json::from_slice(DEFAULT_PROBE_JOIN_FIXTURE).unwrap();
    bad_probe["usdt_probes"][3]["thread_id"] = json!(999u64);
    let b4 = parse_bundle(&serde_json::to_vec(&bad_probe).unwrap()).unwrap();
    let e4 = evaluate(
        &b4,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: true,
        },
    );
    assert!(!e4.valid);
    assert!(e4.usdt_conservation_exact);
    assert_eq!(e4.usdt_span_id_mismatch, 1);

    // 5. Negative shifted agent step timestamp -> clock-domain-underflow (no silent clamp to 0)
    let mut underflow: Value = serde_json::from_slice(DEFAULT_PROBE_JOIN_FIXTURE).unwrap();
    underflow["agent_steps"][0]["start_ns"] = json!(100u64);
    underflow["agent_steps"][0]["end_ns"] = json!(200u64);
    let b5 = parse_bundle(&serde_json::to_vec(&underflow).unwrap()).unwrap();
    let e5 = evaluate(
        &b5,
        JoinFlags {
            enable_tracing: true,
            enable_usdt: false,
        },
    );
    assert!(!e5.valid);
    assert!(!e5.join_correctness_passed);
    assert_eq!(e5.primary_issue, Some("clock-domain-underflow"));
}

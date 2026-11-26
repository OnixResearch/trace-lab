use serde_json::{Value, json};

use crate::trajectory_store::regex_nfa::Regex;
use crate::trajectory_store::sha256::sha256_hex;
use crate::trajectory_store::{
    DEFAULT_TRAJECTORY_FIXTURE, TrajectoryStoreConfig, evaluate_with_config, parse_bundle,
};

#[test]
fn sha256_matches_nist_standard_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn pure_rust_thompson_nfa_regex_matches_expected_patterns() {
    let re1 = Regex::compile(r"err_(timeout|digest)_[0-9]+").expect("compile alt");
    assert!(re1.is_match("observed err_timeout_409 during replay"));
    assert!(re1.is_match("err_digest_512 rejected"));
    assert!(!re1.is_match("err_other_512"));
    assert_eq!(re1.literal_anchor(), Some("err_"));

    let re_top_alt = Regex::compile(r"alpha_hit|beta_hit").expect("compile top alt");
    assert!(re_top_alt.is_match("beta_hit"));
    assert_eq!(re_top_alt.literal_anchor(), None);

    let re2 = Regex::compile(r"step=01(4[5-9]|5[0-5]).*branch-gamma").expect("compile range");
    assert!(re2.is_match("step=0148 branch=branch-gamma tool=read_file"));
    assert!(!re2.is_match("step=0144 branch=branch-gamma"));
    assert_eq!(re2.literal_anchor(), Some("branch-gamma"));

    let re3 = Regex::compile(r"^exact_\w+$").expect("compile anchored");
    assert!(re3.is_match("exact_abc_123"));
    assert!(!re3.is_match("prefix exact_abc_123"));
    assert!(!re3.is_match("exact_abc_123 suffix"));
}

// r[verify tracelab.trajectory-store.default-off]
// r[verify tracelab.trajectory-store.reconstruction]
// r[verify tracelab.trajectory-store.search-parity]
#[test]
fn default_220_turn_benchmark_reconstructs_bit_for_bit_and_passes_search_parity() {
    let bundle = parse_bundle(DEFAULT_TRAJECTORY_FIXTURE).expect("default fixture parses");

    // Default config MUST have enabled == false and perform zero ingestion.
    let default_cfg = TrajectoryStoreConfig::default();
    assert!(!default_cfg.enabled);
    let disabled = evaluate_with_config(&bundle, &default_cfg);
    assert!(!disabled.enabled);
    assert!(disabled.valid);
    assert_eq!(disabled.total_calls, 0);

    // Opt-in config runs full 220-turn evaluation.
    let opt_in = TrajectoryStoreConfig {
        enabled: true,
        ..TrajectoryStoreConfig::default()
    };
    let eval = evaluate_with_config(&bundle, &opt_in);
    assert!(eval.valid, "violations: {:?}", eval.violations);
    assert!(eval.enabled);
    assert_eq!(eval.total_turns, 220);
    assert_eq!(eval.total_calls, 220);
    assert_eq!(eval.reconstructed_calls, 220);
    assert_eq!(eval.sha256_verified_calls, 220);
    assert_eq!(eval.blake3_verified_calls, 220);
    assert_eq!(eval.mismatch_count, 0);
    assert!(eval.compression_round_trip_verified);
    assert!(eval.negative_controls_all_passed);
    assert_eq!(eval.negative_controls.len(), 4);
    assert!(eval.otel_raw_bytes > eval.jsonl_raw_bytes);
    assert!(eval.otel_raw_bytes > eval.trajectory_store_total_raw_bytes);
    assert!(eval.raw_ratio_otel_over_trajectory_store_data > 10.0);
    assert!(eval.dedup_hits > 0);
    assert_eq!(eval.query_results.len(), 8);
    for q in &eval.query_results {
        assert!(q.origin_hit_set_parity, "origin parity {}", q.query_id);
        assert!(q.context_hit_set_parity, "context parity {}", q.query_id);
        assert!(q.origin_hit_count > 0, "query {} had 0 hits", q.query_id);
        assert!(q.otel_bytes_scanned > q.trajectory_store_bytes_scanned);
    }
}

// r[verify tracelab.trajectory-store.default-off]
#[test]
fn rejects_policy_violations_short_horizons_duplicate_keys_and_home_leaks() {
    let mut non_default: Value = serde_json::from_slice(DEFAULT_TRAJECTORY_FIXTURE).unwrap();
    non_default["default_off"] = json!(false);
    let b1 = parse_bundle(&serde_json::to_vec(&non_default).unwrap()).unwrap();
    let opt_in = TrajectoryStoreConfig {
        enabled: true,
        ..TrajectoryStoreConfig::default()
    };
    let e1 = evaluate_with_config(&b1, &opt_in);
    assert!(!e1.valid);
    assert_eq!(e1.primary_issue, Some("policy-violation"));

    let mut saas: Value = serde_json::from_slice(DEFAULT_TRAJECTORY_FIXTURE).unwrap();
    saas["hosted_saas_used"] = json!(true);
    let b2 = parse_bundle(&serde_json::to_vec(&saas).unwrap()).unwrap();
    let e2 = evaluate_with_config(&b2, &opt_in);
    assert!(!e2.valid);
    assert_eq!(e2.primary_issue, Some("hosted-saas-forbidden"));

    let mut short: Value = serde_json::from_slice(DEFAULT_TRAJECTORY_FIXTURE).unwrap();
    short["generator"]["turn_count"] = json!(150);
    short["generator"]["planted_signals"] = json!([]);
    short["generator"]["branch_forks"] = json!([]);
    let b3 = parse_bundle(&serde_json::to_vec(&short).unwrap()).unwrap();
    let e3 = evaluate_with_config(&b3, &opt_in);
    assert!(!e3.valid);
    assert_eq!(e3.primary_issue, Some("insufficient-turn-horizon"));

    let mut leak: Value = serde_json::from_slice(DEFAULT_TRAJECTORY_FIXTURE).unwrap();
    leak["hardware_profile"] = json!(["/ho", "me/user/host"].concat());
    assert_eq!(
        parse_bundle(&serde_json::to_vec(&leak).unwrap()),
        Err("host-path-leak")
    );

    let dup = std::str::from_utf8(DEFAULT_TRAJECTORY_FIXTURE)
        .unwrap()
        .replacen(
            "\"default_off\": true,",
            "\"default_off\": false, \"default_off\": true,",
            1,
        );
    assert_eq!(parse_bundle(dup.as_bytes()), Err("duplicate-json-key"));
}

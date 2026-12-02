#![forbid(unsafe_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use trace_lab::nwsp1::{
    E_TRACE_BROKEN_PARENT_CAUSALITY, E_TRACE_CAUSAL_ORDER, E_TRACE_HIDDEN_ORACLE_LEAK,
    E_TRACE_NON_MONOTONIC_HOP, E_TRACE_PROMOTE_HIDDEN_FAILED,
    E_TRACE_PROMOTE_UNVERIFIED_PUBLIC, E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH,
    E_TRACE_ROLE_OPCODE_MISMATCH, E_TRACE_WIRE_OVERSIZED, NWSP1_TRACE_SCHEMA_V1, parse_trace,
    validate,
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_trace-lab")
}

fn fresh_path(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "trace-lab-nwsp1-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

fn clean_trace_json(wire_mode: &str, max_wire_bytes: u64, hop_bytes: u64) -> Value {
    let fmt = if wire_mode == "u1_strict_64" {
        "u1"
    } else {
        "json"
    };
    let sha = "a".repeat(64);
    json!({
        "schema": NWSP1_TRACE_SCHEMA_V1,
        "trace_id": format!("nwsp1-cli-{wire_mode}"),
        "task_id": "t_affine_mix_3",
        "mode": "swarm_3role",
        "wire_mode": wire_mode,
        "max_wire_bytes": max_wire_bytes,
        "hidden_oracle_leaked": false,
        "public_passed": true,
        "hidden_passed": true,
        "final_decision": "PROMOTE",
        "final_reason": "VERIFIED_GAIN",
        "receipt_sha256": "b".repeat(64),
        "hops": [
            {
                "hop_index": 0,
                "parent_hop_index": null,
                "round_index": 0,
                "sender_role": "scout",
                "receiver_role": "verifier",
                "op": "CLAIM",
                "expected_op": "CLAIM",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "payload_keys": ["v", "op", "role", "task", "scope", "nonce"]
            },
            {
                "hop_index": 1,
                "parent_hop_index": 0,
                "round_index": 1,
                "sender_role": "verifier",
                "receiver_role": "scout",
                "op": "DIAG",
                "expected_op": "DIAG",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "payload_keys": ["v", "op", "role", "task", "err", "test_idx", "cause", "summary"]
            },
            {
                "hop_index": 2,
                "parent_hop_index": 1,
                "round_index": 1,
                "sender_role": "verifier",
                "receiver_role": "scout",
                "op": "COUNTEREXAMPLE",
                "expected_op": "COUNTEREXAMPLE",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "payload_keys": ["v", "op", "role", "task", "input", "expected", "actual"]
            },
            {
                "hop_index": 3,
                "parent_hop_index": 2,
                "round_index": 1,
                "sender_role": "scout",
                "receiver_role": "patcher",
                "op": "PATCH_HINT",
                "expected_op": "PATCH_HINT",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "payload_keys": ["v", "op", "role", "task", "target", "action", "old", "new"]
            },
            {
                "hop_index": 4,
                "parent_hop_index": 3,
                "round_index": 1,
                "sender_role": "patcher",
                "receiver_role": "verifier",
                "op": "PATCH_HINT",
                "expected_op": "PATCH_HINT",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "payload_keys": ["v", "op", "role", "task", "target", "action", "old", "new"]
            },
            {
                "hop_index": 5,
                "parent_hop_index": 4,
                "round_index": 2,
                "sender_role": "verifier",
                "receiver_role": "weight_editor",
                "op": "VERIFY_HASH",
                "expected_op": "VERIFY_HASH",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "verify_passed": true,
                "verify_hidden_ok": true,
                "payload_keys": ["v", "op", "role", "task", "passed", "sha256", "hidden_ok"]
            },
            {
                "hop_index": 6,
                "parent_hop_index": 5,
                "round_index": 2,
                "sender_role": "weight_editor",
                "receiver_role": "coordinator",
                "op": "EDIT_PROPOSAL",
                "expected_op": "EDIT_PROPOSAL",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "payload_keys": ["v", "op", "role", "task", "plan_sha256", "preset", "gain_bp", "risk"]
            },
            {
                "hop_index": 7,
                "parent_hop_index": 6,
                "round_index": 2,
                "sender_role": "coordinator",
                "receiver_role": "coordinator",
                "op": "VERDICT",
                "expected_op": "VERDICT",
                "wire_format": fmt,
                "wire_bytes": hop_bytes,
                "accepted": true,
                "error_code": null,
                "frame_sha256": sha,
                "hidden_oracle_leaked": false,
                "verdict_decision": "PROMOTE",
                "payload_keys": ["v", "op", "role", "task", "decision", "reason"]
            }
        ]
    })
}

fn run_cli(
    name: &str,
    payload: &Value,
    extra_args: &[&str],
) -> (Option<i32>, String, Value, Value) {
    let input_path = fresh_path(&format!("{name}_in.json"));
    let out_dir = fresh_path(&format!("{name}_out"));
    let bytes = serde_json::to_vec_pretty(payload).expect("serialize payload");
    let b3 = blake3::hash(&bytes).to_hex().to_string();
    std::fs::write(&input_path, &bytes).expect("write input");

    let mut cmd = Command::new(bin());
    cmd.args(["validate-nwsp1-trace", "--input"])
        .arg(&input_path)
        .args(["--input-b3", &b3])
        .args(extra_args)
        .arg("--out")
        .arg(&out_dir);
    let output = cmd.output().expect("spawn trace-lab validate-nwsp1-trace");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let run_json: Value =
        serde_json::from_slice(&std::fs::read(out_dir.join("run.json")).unwrap()).unwrap();
    let report_json = if out_dir.join("nwsp1_validation.json").exists() {
        serde_json::from_slice(&std::fs::read(out_dir.join("nwsp1_validation.json")).unwrap())
            .unwrap()
    } else {
        Value::Null
    };

    let _ = std::fs::remove_file(&input_path);
    let _ = std::fs::remove_dir_all(&out_dir);
    (output.status.code(), stdout, run_json, report_json)
}

#[test]
fn cli_validates_clean_256b_and_strict_64b_traces_deterministically() {
    let trace_256 = clean_trace_json("json_256", 256, 140);
    let in_path = fresh_path("det_in.json");
    let out1 = fresh_path("det_out1");
    let out2 = fresh_path("det_out2");
    let bytes = serde_json::to_vec_pretty(&trace_256).unwrap();
    let b3 = blake3::hash(&bytes).to_hex().to_string();
    std::fs::write(&in_path, &bytes).unwrap();

    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args(["validate-nwsp1-trace", "--input"])
            .arg(&in_path)
            .args(["--input-b3", &b3, "--out"])
            .arg(out)
            .output()
            .expect("spawn validate-nwsp1-trace");
        assert_eq!(
            r.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        assert_eq!(r.stdout, b"valid\n");
    }

    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in ["run.json", "nwsp1_validation.json"] {
        assert_eq!(
            std::fs::read(out1.join(file)).unwrap(),
            std::fs::read(out2.join(file)).unwrap(),
            "{file} must be byte-identical"
        );
    }

    let report: Value =
        serde_json::from_slice(&std::fs::read(out1.join("nwsp1_validation.json")).unwrap())
            .unwrap();
    assert_eq!(report["valid"], true);
    assert_eq!(report["max_wire_bytes"], 256);
    assert_eq!(report["accepted_hops"], 8);
    assert_eq!(report["verified_public_and_hidden"], true);
    assert_eq!(report["hidden_oracle_leaked"], false);

    // Clean strict 64 B U1-Typed trace
    let trace_64 = clean_trace_json("u1_strict_64", 64, 52);
    let (code, stdout, run_json, rep_64) = run_cli("u1_clean", &trace_64, &["--strict-u1"]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "valid\n");
    assert_eq!(run_json["wire_mode"], "u1_strict_64");
    assert_eq!(rep_64["valid"], true);
    assert_eq!(rep_64["max_accepted_wire_bytes"], 52);

    // Public Rust API parity check on the same bytes
    let parsed = parse_trace(&bytes).expect("parse_trace");
    let api_report = validate(&parsed);
    assert!(api_report.valid);
    assert_eq!(api_report.accepted_hops, 8);

    let _ = std::fs::remove_file(&in_path);
    let _ = std::fs::remove_dir_all(&out1);
    let _ = std::fs::remove_dir_all(&out2);
}

#[test]
fn cli_accepts_multi_round_repair_with_firewall_rejected_retry_hop() {
    let mut trace = clean_trace_json("json_256", 256, 120);
    // Insert a rejected oversized hop BEFORE accepted DIAG, reindexing subsequent hops
    let hops = trace["hops"].as_array_mut().unwrap();
    for h in hops.iter_mut().skip(1) {
        let idx = h["hop_index"].as_u64().unwrap();
        h["hop_index"] = json!(idx + 1);
        if let Some(p) = h["parent_hop_index"].as_u64()
            && p >= 1
        {
            h["parent_hop_index"] = json!(p + 1);
        }
    }
    hops.insert(
        1,
        json!({
            "hop_index": 1,
            "parent_hop_index": 0,
            "round_index": 1,
            "sender_role": "verifier",
            "receiver_role": "scout",
            "op": null,
            "expected_op": "DIAG",
            "wire_format": "unknown",
            "wire_bytes": 320,
            "accepted": false,
            "error_code": "E_WIRE_OVERSIZED",
            "frame_sha256": null,
            "hidden_oracle_leaked": false
        }),
    );

    let (code, stdout, run_json, report) = run_cli("retry_valid", &trace, &[]);
    assert_eq!(code, Some(0), "report: {report}");
    assert_eq!(stdout, "valid\n");
    assert_eq!(run_json["accepted_hops"], 8);
    assert_eq!(run_json["rejected_hops"], 1);
    assert_eq!(report["valid"], true);
}

#[test]
fn cli_rejects_all_adversarial_negative_controls_with_exact_error_codes() {
    // 1. Out-of-order causal hops: PATCH_HINT directly after CLAIM (skipping DIAG/COUNTEREXAMPLE)
    let mut out_of_order = clean_trace_json("json_256", 256, 120);
    out_of_order["hops"][1]["op"] = json!("PATCH_HINT");
    out_of_order["hops"][1]["sender_role"] = json!("scout");
    out_of_order["hops"][1]["receiver_role"] = json!("patcher");
    let (code, stdout, run_json, report) = run_cli("neg_order", &out_of_order, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(stdout, "invalid\n");
    assert_eq!(run_json["issue"], E_TRACE_CAUSAL_ORDER);
    assert_eq!(report["primary_issue"], E_TRACE_CAUSAL_ORDER);

    // 2. Non-monotonic hop index
    let mut non_mono = clean_trace_json("json_256", 256, 120);
    non_mono["hops"][2]["hop_index"] = json!(1);
    let (code, _, run_json, _) = run_cli("neg_non_mono", &non_mono, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_NON_MONOTONIC_HOP);

    // 3. Broken parent-hop causality (future parent)
    let mut bad_parent = clean_trace_json("json_256", 256, 120);
    bad_parent["hops"][3]["parent_hop_index"] = json!(7);
    let (code, _, run_json, _) = run_cli("neg_parent", &bad_parent, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_BROKEN_PARENT_CAUSALITY);

    // 4. PROMOTE without prior VERIFY_HASH
    let mut no_verify = clean_trace_json("json_256", 256, 120);
    {
        let hops = no_verify["hops"].as_array_mut().unwrap();
        hops.retain(|h| !matches!(h["op"].as_str(), Some("VERIFY_HASH" | "EDIT_PROPOSAL")));
        let last = hops.last_mut().unwrap();
        last["hop_index"] = json!(5);
        last["parent_hop_index"] = json!(4);
    }
    let (code, stdout, run_json, report) = run_cli("neg_no_verify", &no_verify, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(stdout, "invalid\n");
    assert_eq!(run_json["issue"], E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH);
    assert_eq!(report["primary_issue"], E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH);

    // 5. PROMOTE when VERIFY_HASH has hidden_ok=false
    let mut hidden_fail = clean_trace_json("json_256", 256, 120);
    hidden_fail["hidden_passed"] = json!(false);
    hidden_fail["hops"][5]["verify_hidden_ok"] = json!(false);
    let (code, _, run_json, _) = run_cli("neg_hidden_fail", &hidden_fail, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_PROMOTE_HIDDEN_FAILED);

    // 6. PROMOTE when VERIFY_HASH has passed=false
    let mut public_fail = clean_trace_json("json_256", 256, 120);
    public_fail["public_passed"] = json!(false);
    public_fail["hops"][5]["verify_passed"] = json!(false);
    public_fail["hops"].as_array_mut().unwrap().remove(6); // drop EDIT_PROPOSAL so VERDICT directly follows VERIFY_HASH
    public_fail["hops"][6]["hop_index"] = json!(6);
    public_fail["hops"][6]["parent_hop_index"] = json!(5);
    let (code, _, run_json, _) = run_cli("neg_public_fail", &public_fail, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_PROMOTE_UNVERIFIED_PUBLIC);

    // 7. Oversized wire frame in 256 B mode (257 B) AND in strict 64 B U1 mode (65 B & --strict-u1)
    let mut over_256 = clean_trace_json("json_256", 256, 120);
    over_256["hops"][4]["wire_bytes"] = json!(257);
    let (code, _, run_json, _) = run_cli("neg_over_256", &over_256, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_WIRE_OVERSIZED);

    let mut over_64 = clean_trace_json("u1_strict_64", 64, 52);
    over_64["hops"][3]["wire_bytes"] = json!(65);
    let (code, _, run_json, _) = run_cli("neg_over_64", &over_64, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_WIRE_OVERSIZED);

    let valid_140 = clean_trace_json("json_256", 256, 140);
    let (code, _, run_json, _) = run_cli("neg_strict_u1_override", &valid_140, &["--strict-u1"]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_WIRE_OVERSIZED);

    // 8. Hidden-oracle leak (trace flag, hop flag, and DIAG payload key leak)
    let mut leak_trace = clean_trace_json("json_256", 256, 120);
    leak_trace["hidden_oracle_leaked"] = json!(true);
    let (code, _, run_json, _) = run_cli("neg_leak_trace", &leak_trace, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_HIDDEN_ORACLE_LEAK);

    let mut leak_hop = clean_trace_json("json_256", 256, 120);
    leak_hop["hops"][2]["hidden_oracle_leaked"] = json!(true);
    let (code, _, run_json, _) = run_cli("neg_leak_hop", &leak_hop, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_HIDDEN_ORACLE_LEAK);

    let mut leak_key = clean_trace_json("json_256", 256, 120);
    leak_key["hops"][1]["payload_keys"]
        .as_array_mut()
        .unwrap()
        .push(json!("hidden_expected"));
    let (code, _, run_json, _) = run_cli("neg_leak_key", &leak_key, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_HIDDEN_ORACLE_LEAK);

    // 9. Role-opcode mismatch (patcher forging VERIFY_HASH)
    let mut role_mismatch = clean_trace_json("json_256", 256, 120);
    role_mismatch["hops"][5]["sender_role"] = json!("patcher");
    let (code, _, run_json, _) = run_cli("neg_role", &role_mismatch, &[]);
    assert_eq!(code, Some(1));
    assert_eq!(run_json["issue"], E_TRACE_ROLE_OPCODE_MISMATCH);
}

#[test]
fn cli_handles_digest_mismatch_and_unsupported_inputs() {
    let valid_trace = clean_trace_json("json_256", 256, 120);
    let in_path = fresh_path("bad_b3_in.json");
    let out_dir = fresh_path("bad_b3_out");
    std::fs::write(&in_path, serde_json::to_vec(&valid_trace).unwrap()).unwrap();

    // Digest mismatch -> exit 2, output dir not created
    let r = Command::new(bin())
        .args(["validate-nwsp1-trace", "--input"])
        .arg(&in_path)
        .args([
            "--input-b3",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "--out",
        ])
        .arg(&out_dir)
        .output()
        .expect("spawn digest mismatch");
    assert_eq!(r.status.code(), Some(2));
    assert!(!out_dir.exists());

    // Duplicate JSON key -> exit 3 (input-unsupported)
    let dup_in = fresh_path("dup_in.json");
    let dup_out = fresh_path("dup_out");
    std::fs::write(
        &dup_in,
        br#"{"schema":"trace-lab.nwsp1-causal-hop-trace.v1","schema":"dup"}"#,
    )
    .unwrap();
    let r_dup = Command::new(bin())
        .args(["validate-nwsp1-trace", "--input"])
        .arg(&dup_in)
        .arg("--out")
        .arg(&dup_out)
        .output()
        .expect("spawn duplicate key");
    assert_eq!(r_dup.status.code(), Some(3));
    assert_eq!(r_dup.stdout, b"input-unsupported\n");

    let _ = std::fs::remove_file(&in_path);
    let _ = std::fs::remove_file(&dup_in);
    let _ = std::fs::remove_dir_all(&dup_out);
}

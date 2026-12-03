#![forbid(unsafe_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use trace_lab::nwsp1::NWSP1_TRACE_SCHEMA_V1;
use trace_lab::nwsp1_diff::{
    E_DIFF_CANDIDATE_ENTROPY_COLLAPSE, E_DIFF_CANDIDATE_PUBLIC_SMOKE_SKIP,
    E_DIFF_CANDIDATE_TRACE_INVALID, E_DIFF_CANDIDATE_ZERO_PATCH_EPISODES,
    NWSP1_EPISODE_DIFF_REPORT_SCHEMA_V1, NWSP1_EPISODE_SET_SCHEMA_V1,
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_trace-lab")
}

fn fresh_path(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "trace-lab-nwsp1-diff-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

fn passing_trace_json(task_id: &str) -> Value {
    json!({
        "schema": NWSP1_TRACE_SCHEMA_V1,
        "trace_id": format!("tr-{task_id}"),
        "task_id": task_id,
        "mode": "swarm_3role",
        "wire_mode": "json_256",
        "max_wire_bytes": 256,
        "hidden_oracle_leaked": false,
        "public_passed": true,
        "hidden_passed": true,
        "final_decision": "PROMOTE",
        "final_reason": "VERIFIED_GAIN",
        "receipt_sha256": "a".repeat(64),
        "hops": [
            {
                "hop_index": 0, "parent_hop_index": null, "round_index": 0,
                "sender_role": "scout", "receiver_role": "verifier",
                "op": "CLAIM", "expected_op": "CLAIM",
                "wire_format": "json", "wire_bytes": 96, "accepted": true,
                "error_code": null, "frame_sha256": "1".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 1, "parent_hop_index": 0, "round_index": 1,
                "sender_role": "verifier", "receiver_role": "scout",
                "op": "DIAG", "expected_op": "DIAG",
                "wire_format": "json", "wire_bytes": 110, "accepted": true,
                "error_code": null, "frame_sha256": "2".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 2, "parent_hop_index": 1, "round_index": 1,
                "sender_role": "verifier", "receiver_role": "scout",
                "op": "COUNTEREXAMPLE", "expected_op": "COUNTEREXAMPLE",
                "wire_format": "json", "wire_bytes": 112, "accepted": true,
                "error_code": null, "frame_sha256": "3".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 3, "parent_hop_index": 2, "round_index": 1,
                "sender_role": "scout", "receiver_role": "patcher",
                "op": "PATCH_HINT", "expected_op": "PATCH_HINT",
                "wire_format": "json", "wire_bytes": 124, "accepted": true,
                "error_code": null, "frame_sha256": "4".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 4, "parent_hop_index": 3, "round_index": 1,
                "sender_role": "patcher", "receiver_role": "verifier",
                "op": "PATCH_HINT", "expected_op": "PATCH_HINT",
                "wire_format": "json", "wire_bytes": 128, "accepted": true,
                "error_code": null, "frame_sha256": "5".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 5, "parent_hop_index": 4, "round_index": 2,
                "sender_role": "verifier", "receiver_role": "coordinator",
                "op": "VERIFY_HASH", "expected_op": "VERIFY_HASH",
                "wire_format": "json", "wire_bytes": 120, "accepted": true,
                "error_code": null, "frame_sha256": "6".repeat(64), "hidden_oracle_leaked": false,
                "verify_passed": true, "verify_hidden_ok": true
            },
            {
                "hop_index": 6, "parent_hop_index": 5, "round_index": 2,
                "sender_role": "coordinator", "receiver_role": "coordinator",
                "op": "VERDICT", "expected_op": "VERDICT",
                "wire_format": "json", "wire_bytes": 96, "accepted": true,
                "error_code": null, "frame_sha256": "7".repeat(64), "hidden_oracle_leaked": false,
                "verdict_decision": "PROMOTE"
            }
        ]
    })
}

fn public_smoke_skip_trace_json(task_id: &str, hidden_passed: bool) -> Value {
    let decision = if hidden_passed { "PROMOTE" } else { "REJECT" };
    json!({
        "schema": NWSP1_TRACE_SCHEMA_V1,
        "trace_id": format!("skip-{task_id}"),
        "task_id": task_id,
        "mode": "swarm_3role",
        "wire_mode": "json_256",
        "max_wire_bytes": 256,
        "hidden_oracle_leaked": false,
        "public_passed": true,
        "hidden_passed": hidden_passed,
        "final_decision": decision,
        "final_reason": if hidden_passed { "VERIFIED_GAIN" } else { "HIDDEN_CHECK_FAILED" },
        "receipt_sha256": "b".repeat(64),
        "hops": [
            {
                "hop_index": 0, "parent_hop_index": null, "round_index": 0,
                "sender_role": "scout", "receiver_role": "verifier",
                "op": "CLAIM", "expected_op": "CLAIM",
                "wire_format": "json", "wire_bytes": 96, "accepted": true,
                "error_code": null, "frame_sha256": "1".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 1, "parent_hop_index": 0, "round_index": 1,
                "sender_role": "verifier", "receiver_role": "coordinator",
                "op": "VERIFY_HASH", "expected_op": "VERIFY_HASH",
                "wire_format": "json", "wire_bytes": 120, "accepted": true,
                "error_code": null, "frame_sha256": "6".repeat(64), "hidden_oracle_leaked": false,
                "verify_passed": true, "verify_hidden_ok": hidden_passed
            },
            {
                "hop_index": 2, "parent_hop_index": 1, "round_index": 1,
                "sender_role": "coordinator", "receiver_role": "coordinator",
                "op": "VERDICT", "expected_op": "VERDICT",
                "wire_format": "json", "wire_bytes": 96, "accepted": true,
                "error_code": null, "frame_sha256": "7".repeat(64), "hidden_oracle_leaked": false,
                "verdict_decision": decision
            }
        ]
    })
}

fn multi_round_trace_json(task_id: &str, patcher_shas: &[&str], passed: bool) -> Value {
    let mut hops = vec![json!({
        "hop_index": 0, "parent_hop_index": null, "round_index": 0,
        "sender_role": "scout", "receiver_role": "verifier",
        "op": "CLAIM", "expected_op": "CLAIM",
        "wire_format": "json", "wire_bytes": 96, "accepted": true,
        "error_code": null, "frame_sha256": "0".repeat(64), "hidden_oracle_leaked": false
    })];
    let mut parent = 0u64;
    let mut idx = 1u64;
    for (i, psha) in patcher_shas.iter().enumerate() {
        let r = (i as u64) + 1;
        hops.push(json!({
            "hop_index": idx, "parent_hop_index": parent, "round_index": r,
            "sender_role": "verifier", "receiver_role": "scout",
            "op": "DIAG", "expected_op": "DIAG",
            "wire_format": "json", "wire_bytes": 110, "accepted": true,
            "error_code": null, "frame_sha256": format!("{:064x}", r + 10), "hidden_oracle_leaked": false
        }));
        parent = idx;
        idx += 1;

        hops.push(json!({
            "hop_index": idx, "parent_hop_index": parent, "round_index": r,
            "sender_role": "verifier", "receiver_role": "scout",
            "op": "COUNTEREXAMPLE", "expected_op": "COUNTEREXAMPLE",
            "wire_format": "json", "wire_bytes": 110, "accepted": true,
            "error_code": null, "frame_sha256": format!("{:064x}", r + 20), "hidden_oracle_leaked": false
        }));
        parent = idx;
        idx += 1;

        hops.push(json!({
            "hop_index": idx, "parent_hop_index": parent, "round_index": r,
            "sender_role": "scout", "receiver_role": "patcher",
            "op": "PATCH_HINT", "expected_op": "PATCH_HINT",
            "wire_format": "json", "wire_bytes": 120, "accepted": true,
            "error_code": null, "frame_sha256": format!("{:064x}", r + 30), "hidden_oracle_leaked": false
        }));
        parent = idx;
        idx += 1;

        hops.push(json!({
            "hop_index": idx, "parent_hop_index": parent, "round_index": r,
            "sender_role": "patcher", "receiver_role": "verifier",
            "op": "PATCH_HINT", "expected_op": "PATCH_HINT",
            "wire_format": "json", "wire_bytes": 120, "accepted": true,
            "error_code": null, "frame_sha256": psha, "hidden_oracle_leaked": false
        }));
        parent = idx;
        idx += 1;
    }

    let final_round = (patcher_shas.len() as u64) + 1;
    let decision = if passed { "PROMOTE" } else { "REJECT" };
    hops.push(json!({
        "hop_index": idx, "parent_hop_index": parent, "round_index": final_round,
        "sender_role": "verifier", "receiver_role": "coordinator",
        "op": "VERIFY_HASH", "expected_op": "VERIFY_HASH",
        "wire_format": "json", "wire_bytes": 120, "accepted": true,
        "error_code": null, "frame_sha256": "f".repeat(64), "hidden_oracle_leaked": false,
        "verify_passed": passed, "verify_hidden_ok": passed
    }));
    parent = idx;
    idx += 1;
    hops.push(json!({
        "hop_index": idx, "parent_hop_index": parent, "round_index": final_round,
        "sender_role": "coordinator", "receiver_role": "coordinator",
        "op": "VERDICT", "expected_op": "VERDICT",
        "wire_format": "json", "wire_bytes": 96, "accepted": true,
        "error_code": null, "frame_sha256": "e".repeat(64), "hidden_oracle_leaked": false,
        "verdict_decision": decision
    }));

    json!({
        "schema": NWSP1_TRACE_SCHEMA_V1,
        "trace_id": format!("mr-{task_id}"),
        "task_id": task_id,
        "mode": "swarm_3role",
        "wire_mode": "json_256",
        "max_wire_bytes": 256,
        "hidden_oracle_leaked": false,
        "public_passed": passed,
        "hidden_passed": passed,
        "final_decision": decision,
        "final_reason": if passed { "VERIFIED_GAIN" } else { "REPAIR_ROUNDS_EXHAUSTED" },
        "receipt_sha256": "c".repeat(64),
        "hops": hops
    })
}

fn wire_reject_trace_json(task_id: &str, expected_op: &str, err_code: &str) -> Value {
    json!({
        "schema": NWSP1_TRACE_SCHEMA_V1,
        "trace_id": format!("rej-{task_id}"),
        "task_id": task_id,
        "mode": "swarm_3role",
        "wire_mode": "json_256",
        "max_wire_bytes": 256,
        "hidden_oracle_leaked": false,
        "public_passed": false,
        "hidden_passed": false,
        "final_decision": "REJECT",
        "final_reason": "VERIFIER_WIRE_REJECTED",
        "receipt_sha256": "d".repeat(64),
        "hops": [
            {
                "hop_index": 0, "parent_hop_index": null, "round_index": 0,
                "sender_role": "scout", "receiver_role": "verifier",
                "op": "CLAIM", "expected_op": "CLAIM",
                "wire_format": "json", "wire_bytes": 96, "accepted": true,
                "error_code": null, "frame_sha256": "1".repeat(64), "hidden_oracle_leaked": false
            },
            {
                "hop_index": 1, "parent_hop_index": 0, "round_index": 1,
                "sender_role": "verifier", "receiver_role": "scout",
                "op": null, "expected_op": expected_op,
                "wire_format": "unknown", "wire_bytes": 320, "accepted": false,
                "error_code": err_code, "frame_sha256": null, "hidden_oracle_leaked": false
            }
        ]
    })
}

fn episode_set_json(label: &str, episodes: Vec<Value>) -> Value {
    json!({
        "schema": NWSP1_EPISODE_SET_SCHEMA_V1,
        "label": label,
        "episodes": episodes,
    })
}

#[test]
fn cli_diffs_g0_vs_g1_deterministically_with_0700_perms_and_full_attribution() {
    let dup = "a".repeat(64);
    let p1 = "1".repeat(64);
    let p2 = "2".repeat(64);
    let g0 = episode_set_json(
        "G0*",
        vec![
            passing_trace_json("t1"),
            public_smoke_skip_trace_json("t2", false),
            multi_round_trace_json("t3", &[&dup, &dup], false),
            wire_reject_trace_json("t4", "DIAG", "E_WIRE_OVERSIZED"),
        ],
    );
    let g1 = episode_set_json(
        "G1",
        vec![
            passing_trace_json("t1"),
            passing_trace_json("t2"),
            multi_round_trace_json("t3", &[&p1, &p2], true),
            passing_trace_json("t4"),
        ],
    );

    let base_path = fresh_path("det_g0.json");
    let cand_path = fresh_path("det_g1.json");
    let out1 = fresh_path("det_out1");
    let out2 = fresh_path("det_out2");

    let base_bytes = serde_json::to_vec_pretty(&g0).unwrap();
    let cand_bytes = serde_json::to_vec_pretty(&g1).unwrap();
    let base_b3 = blake3::hash(&base_bytes).to_hex().to_string();
    let cand_b3 = blake3::hash(&cand_bytes).to_hex().to_string();
    std::fs::write(&base_path, &base_bytes).unwrap();
    std::fs::write(&cand_path, &cand_bytes).unwrap();

    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args(["diff-nwsp1-episodes", "--baseline"])
            .arg(&base_path)
            .args(["--baseline-b3", &base_b3, "--candidate"])
            .arg(&cand_path)
            .args(["--candidate-b3", &cand_b3, "--out"])
            .arg(out)
            .output()
            .expect("spawn diff-nwsp1-episodes");
        assert_eq!(
            r.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        assert_eq!(r.stdout, b"clean\n");
    }

    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in ["run.json", "nwsp1_episode_diff.json", "summary.md"] {
        assert_eq!(
            std::fs::read(out1.join(file)).unwrap(),
            std::fs::read(out2.join(file)).unwrap(),
            "{file} must be byte-identical"
        );
    }

    let report: Value =
        serde_json::from_slice(&std::fs::read(out1.join("nwsp1_episode_diff.json")).unwrap())
            .unwrap();
    assert_eq!(report["schema"], NWSP1_EPISODE_DIFF_REPORT_SCHEMA_V1);
    assert_eq!(report["clean"], true);
    assert_eq!(report["paired"]["n11_both_pass"], 1);
    assert_eq!(report["paired"]["n10_candidate_gains"], 3);
    assert_eq!(report["paired"]["n01_candidate_regressions"], 0);
    assert_eq!(report["paired"]["net_gain"], 3);
    assert_eq!(report["paired"]["outcome_classification"], "improved");
    assert_eq!(
        report["baseline"]["entropy_collapse"]["collapse_detected"],
        true
    );
    assert_eq!(
        report["candidate"]["entropy_collapse"]["collapse_detected"],
        false
    );
    assert_eq!(
        report["baseline"]["public_smoke_skip"]["skip_detected"],
        true
    );
    assert_eq!(
        report["candidate"]["public_smoke_skip"]["skip_detected"],
        false
    );
    assert_eq!(report["wire_rejection_deltas"][0]["opcode"], "DIAG");
    assert_eq!(
        report["wire_rejection_deltas"][0]["error_code"],
        "E_WIRE_OVERSIZED"
    );
    assert_eq!(report["wire_rejection_deltas"][0]["delta"], -1);

    let _ = std::fs::remove_file(&base_path);
    let _ = std::fs::remove_file(&cand_path);
    let _ = std::fs::remove_dir_all(&out1);
    let _ = std::fs::remove_dir_all(&out2);
}

#[test]
fn cli_flags_candidate_entropy_collapse_public_smoke_skip_and_invalid_traces() {
    let dup = "9".repeat(64);
    let g1 = episode_set_json(
        "G1",
        vec![
            passing_trace_json("t1"),
            passing_trace_json("t2"),
            passing_trace_json("t3"),
        ],
    );
    let mut forged = passing_trace_json("t3");
    forged["hidden_oracle_leaked"] = json!(true);
    let g2 = episode_set_json(
        "G2",
        vec![
            multi_round_trace_json("t1", &[&dup, &dup], false),
            public_smoke_skip_trace_json("t2", false),
            forged,
        ],
    );

    let base_path = fresh_path("flag_g1.json");
    let cand_path = fresh_path("flag_g2.json");
    let out_dir = fresh_path("flag_out");
    std::fs::write(&base_path, serde_json::to_vec(&g1).unwrap()).unwrap();
    std::fs::write(&cand_path, serde_json::to_vec(&g2).unwrap()).unwrap();

    let r = Command::new(bin())
        .args(["diff-nwsp1-episodes", "--baseline"])
        .arg(&base_path)
        .arg("--candidate")
        .arg(&cand_path)
        .arg("--out")
        .arg(&out_dir)
        .output()
        .expect("spawn flagged diff");
    assert_eq!(r.status.code(), Some(1));
    assert_eq!(r.stdout, b"flagged\n");

    let run_json: Value =
        serde_json::from_slice(&std::fs::read(out_dir.join("run.json")).unwrap()).unwrap();
    let report: Value =
        serde_json::from_slice(&std::fs::read(out_dir.join("nwsp1_episode_diff.json")).unwrap())
            .unwrap();
    let alerts: Vec<&str> = run_json["alert_codes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(alerts.contains(&E_DIFF_CANDIDATE_TRACE_INVALID));
    assert!(alerts.contains(&E_DIFF_CANDIDATE_ENTROPY_COLLAPSE));
    assert!(alerts.contains(&E_DIFF_CANDIDATE_PUBLIC_SMOKE_SKIP));
    assert!(alerts.contains(&E_DIFF_CANDIDATE_ZERO_PATCH_EPISODES));
    assert_eq!(report["paired"]["n01_candidate_regressions"], 3);
    assert_eq!(
        report["regression_root_causes"]["entropy_candidate_collapse"],
        1
    );
    assert_eq!(report["regression_root_causes"]["public_smoke_skip"], 1);
    assert_eq!(
        report["regression_root_causes"]["trace_invariant_violation"],
        1
    );

    let _ = std::fs::remove_file(&base_path);
    let _ = std::fs::remove_file(&cand_path);
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn cli_rejects_digest_mismatch_and_duplicate_task_ids() {
    let g0 = episode_set_json("G0*", vec![passing_trace_json("t1")]);
    let dup_g1 = episode_set_json(
        "G1",
        vec![passing_trace_json("t1"), passing_trace_json("t1")],
    );

    let base_path = fresh_path("err_g0.json");
    let dup_path = fresh_path("err_dup.json");
    let out_b3 = fresh_path("err_b3_out");
    let out_dup = fresh_path("err_dup_out");
    std::fs::write(&base_path, serde_json::to_vec(&g0).unwrap()).unwrap();
    std::fs::write(&dup_path, serde_json::to_vec(&dup_g1).unwrap()).unwrap();

    // Digest mismatch -> exit 2, output dir not created
    let r_b3 = Command::new(bin())
        .args(["diff-nwsp1-episodes", "--baseline"])
        .arg(&base_path)
        .args([
            "--baseline-b3",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "--candidate",
        ])
        .arg(&base_path)
        .arg("--out")
        .arg(&out_b3)
        .output()
        .expect("spawn b3 mismatch");
    assert_eq!(r_b3.status.code(), Some(2));
    assert!(!out_b3.exists());

    // Duplicate task_id -> exit 3 (input-unsupported)
    let r_dup = Command::new(bin())
        .args(["diff-nwsp1-episodes", "--baseline"])
        .arg(&base_path)
        .arg("--candidate")
        .arg(&dup_path)
        .arg("--out")
        .arg(&out_dup)
        .output()
        .expect("spawn dup task");
    assert_eq!(r_dup.status.code(), Some(3));
    assert_eq!(r_dup.stdout, b"input-unsupported\n");

    let _ = std::fs::remove_file(&base_path);
    let _ = std::fs::remove_file(&dup_path);
    let _ = std::fs::remove_dir_all(&out_dup);
}

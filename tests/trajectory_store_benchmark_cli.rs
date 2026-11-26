use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_trace-lab")
}

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn fresh_path(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "trace-lab-trajectory-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

// r[verify tracelab.trajectory-store.default-off]
// r[verify tracelab.trajectory-store.reconstruction]
// r[verify tracelab.trajectory-store.search-parity]
#[test]
fn cli_compares_trajectory_store_verifies_reconstruction_search_parity_and_determinism() {
    let default_fixture = repo("fixtures/trajectory-store-benchmark/default_220_turns.json");
    let branch_fixture = repo("fixtures/trajectory-store-benchmark/branch_heavy_240_turns.json");

    // 1. Default-off (omitting --enable-benchmark) -> exit 0, benchmark-disabled, 0o700, byte-identical
    let out_off1 = fresh_path("off1");
    let out_off2 = fresh_path("off2");
    for out in [&out_off1, &out_off2] {
        let r = Command::new(bin())
            .args(["compare-trajectory-store", "--out"])
            .arg(out)
            .output()
            .expect("spawn disabled benchmark");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"benchmark-disabled\n");
    }
    assert_eq!(
        std::fs::metadata(&out_off1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::read(out_off1.join("run.json")).unwrap(),
        std::fs::read(out_off2.join("run.json")).unwrap()
    );
    let off_run: Value =
        serde_json::from_slice(&std::fs::read(out_off1.join("run.json")).unwrap()).unwrap();
    assert_eq!(off_run["enabled"], false);
    assert_eq!(off_run["default_off"], true);
    assert_eq!(off_run["total_calls"], 0);

    // 2. Opt-in embedded 220-turn default x2 -> exit 0, 0o700, deterministic files byte-identical, zero /home/ leaks
    let out1 = fresh_path("on1");
    let out2 = fresh_path("on2");
    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args(["compare-trajectory-store", "--enable-benchmark", "--out"])
            .arg(out)
            .output()
            .expect("spawn enabled benchmark");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"completed\n");
    }
    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in [
        "run.json",
        "trajectory_comparison.json",
        "trajectory_store_manifest.json",
        "summary.md",
    ] {
        let a = std::fs::read(out1.join(file)).unwrap();
        let b = std::fs::read(out2.join(file)).unwrap();
        assert_eq!(a, b, "{file} must be byte-identical");
        assert!(!String::from_utf8_lossy(&a).contains("/home/"));
    }
    let timing_bytes = std::fs::read(out1.join("timing_telemetry.json")).unwrap();
    assert!(!String::from_utf8_lossy(&timing_bytes).contains("/home/"));
    let timing: Value = serde_json::from_slice(&timing_bytes).unwrap();
    assert!(
        timing["reconstruction_wall_us"].as_u64().unwrap() > 0,
        "measured reconstruction latency must be positive"
    );

    let run1: Value =
        serde_json::from_slice(&std::fs::read(out1.join("run.json")).unwrap()).unwrap();
    assert_eq!(run1["total_turns"], 220);
    assert_eq!(run1["total_calls"], 220);
    assert_eq!(run1["reconstructed_calls"], 220);
    assert_eq!(run1["sha256_verified_calls"], 220);
    assert_eq!(run1["mismatch_count"], 0);
    assert_eq!(run1["negative_controls_all_passed"], true);
    assert!(
        run1["raw_ratio_otel_over_trajectory_store_data"]
            .as_f64()
            .unwrap()
            > 10.0
    );

    let report: Value =
        serde_json::from_slice(&std::fs::read(out1.join("trajectory_comparison.json")).unwrap())
            .unwrap();
    assert_eq!(report["search_benchmark"]["all_origin_parity"], true);
    assert_eq!(report["search_benchmark"]["all_context_parity"], true);
    assert_eq!(report["negative_controls"]["all_passed"], true);

    // 3. Branch-heavy 240-turn fixture via --input -> exit 0, 240/240 exact SHA-256 reconstruction
    let out_branch = fresh_path("branch240");
    let r_branch = Command::new(bin())
        .args(["compare-trajectory-store", "--enable-benchmark", "--input"])
        .arg(&branch_fixture)
        .arg("--out")
        .arg(&out_branch)
        .output()
        .expect("spawn branch 240");
    assert_eq!(r_branch.status.code(), Some(0));
    let branch_run: Value =
        serde_json::from_slice(&std::fs::read(out_branch.join("run.json")).unwrap()).unwrap();
    assert_eq!(branch_run["total_turns"], 240);
    assert_eq!(branch_run["reconstructed_calls"], 240);
    assert_eq!(branch_run["mismatch_count"], 0);

    // 4. Policy violation (default_off = false) -> exit 1
    let mut bad_policy: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    bad_policy["default_off"] = json!(false);
    let bad_policy_path = fresh_path("bad-policy.json");
    std::fs::write(&bad_policy_path, serde_json::to_vec(&bad_policy).unwrap()).unwrap();
    let out_bad_policy = fresh_path("bad-policy-out");
    let r_bad_policy = Command::new(bin())
        .args(["compare-trajectory-store", "--enable-benchmark", "--input"])
        .arg(&bad_policy_path)
        .arg("--out")
        .arg(&out_bad_policy)
        .output()
        .expect("spawn bad policy");
    assert_eq!(r_bad_policy.status.code(), Some(1));
    let bad_run: Value =
        serde_json::from_slice(&std::fs::read(out_bad_policy.join("run.json")).unwrap()).unwrap();
    assert_eq!(bad_run["issue"], "policy-violation");

    // 5. Duplicate JSON key -> exit 3
    let dup_text = std::fs::read_to_string(&default_fixture).unwrap().replacen(
        "\"default_off\": true,",
        "\"default_off\": false, \"default_off\": true,",
        1,
    );
    let dup_path = fresh_path("dup-key.json");
    std::fs::write(&dup_path, dup_text.as_bytes()).unwrap();
    let out_dup = fresh_path("dup-out");
    let r_dup = Command::new(bin())
        .args(["compare-trajectory-store", "--enable-benchmark", "--input"])
        .arg(&dup_path)
        .arg("--out")
        .arg(&out_dup)
        .output()
        .expect("spawn dup");
    assert_eq!(r_dup.status.code(), Some(3));

    // 6. Existing output directory refused -> exit 2
    let r_existing = Command::new(bin())
        .args(["compare-trajectory-store", "--enable-benchmark", "--out"])
        .arg(&out1)
        .output()
        .expect("spawn existing");
    assert_eq!(r_existing.status.code(), Some(2));

    for p in [
        out_off1,
        out_off2,
        out1,
        out2,
        out_branch,
        bad_policy_path,
        out_bad_policy,
        dup_path,
        out_dup,
    ] {
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(p);
        } else if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
}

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
        "trace-lab-cohort-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

// r[verify tracelab.failed-trace-cohort.index]
// r[verify tracelab.failed-trace-cohort.split-isolation]
// r[verify tracelab.failed-trace-cohort.benchmark]
#[test]
fn cli_runs_default_and_file_cohorts_with_determinism_0700_perms_and_zero_path_leaks() {
    let default_fixture = repo("fixtures/failed-trace-cohort/default_cohort.json");
    let no_imp_fixture = repo("fixtures/failed-trace-cohort/no_improvement_cohort.json");

    // 1. Embedded default run x2 -> exit 0, 0o700 dir, byte-identical artifacts, zero /home/ leaks
    let out1 = fresh_path("default-run1");
    let out2 = fresh_path("default-run2");
    let res1 = Command::new(bin())
        .args(["trace-cohort-benchmark", "--out"])
        .arg(&out1)
        .output()
        .expect("spawn trace-lab");
    let res2 = Command::new(bin())
        .args(["trace-cohort-benchmark", "--out"])
        .arg(&out2)
        .output()
        .expect("spawn trace-lab");
    assert_eq!(res1.status.code(), Some(0));
    assert_eq!(res2.status.code(), Some(0));
    assert_eq!(res1.stdout, b"completed\n");
    assert_eq!(res2.stdout, b"completed\n");

    let mode = std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "output directory must be private 0o700");

    for file in [
        "run.json",
        "cohort_comparison.json",
        "search_index.json",
        "summary.md",
    ] {
        let a = std::fs::read(out1.join(file)).expect("read run1 artifact");
        let b = std::fs::read(out2.join(file)).expect("read run2 artifact");
        assert_eq!(a, b, "{file} must be byte-identical across repeated runs");
        assert!(
            !String::from_utf8_lossy(&a).contains("/home/"),
            "{file} must not leak /home/ paths"
        );
    }

    // 2. Explicit --input with absolute fixture path (under /home/...) still leaks ZERO /home/ paths
    //    and produces identical comparison/index/summary artifacts to embedded default.
    let out_file = fresh_path("file-run");
    let res_file = Command::new(bin())
        .args(["trace-cohort-benchmark", "--input"])
        .arg(&default_fixture)
        .arg("--out")
        .arg(&out_file)
        .output()
        .expect("spawn trace-lab --input");
    assert_eq!(res_file.status.code(), Some(0));
    assert_eq!(res_file.stdout, b"completed\n");
    for file in ["cohort_comparison.json", "search_index.json", "summary.md"] {
        assert_eq!(
            std::fs::read(out1.join(file)).unwrap(),
            std::fs::read(out_file.join(file)).unwrap(),
            "{file} must match between embedded default and file fixture"
        );
    }
    let file_run_json = std::fs::read_to_string(out_file.join("run.json")).unwrap();
    assert!(!file_run_json.contains("/home/"));
    let parsed_run: Value = serde_json::from_str(&file_run_json).unwrap();
    assert_eq!(parsed_run["input_source"], "file");
    assert_eq!(parsed_run["verdict"], "completed");
    assert_eq!(parsed_run["outcome_classification"], "improved");

    // 3. No-improvement fixture -> exit 0, outcome_classification == "no_improvement"
    let out_noimp1 = fresh_path("noimp-run1");
    let out_noimp2 = fresh_path("noimp-run2");
    for out in [&out_noimp1, &out_noimp2] {
        let r = Command::new(bin())
            .args(["trace-cohort-benchmark", "--input"])
            .arg(&no_imp_fixture)
            .arg("--out")
            .arg(out)
            .output()
            .expect("spawn trace-lab no_improvement");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"completed\n");
    }
    for file in [
        "run.json",
        "cohort_comparison.json",
        "search_index.json",
        "summary.md",
    ] {
        assert_eq!(
            std::fs::read(out_noimp1.join(file)).unwrap(),
            std::fs::read(out_noimp2.join(file)).unwrap()
        );
    }
    let noimp_run: Value =
        serde_json::from_slice(&std::fs::read(out_noimp1.join("run.json")).unwrap()).unwrap();
    assert_eq!(noimp_run["outcome_classification"], "no_improvement");

    // 4. Existing output dir refused -> exit 2
    let res_dup = Command::new(bin())
        .args(["trace-cohort-benchmark", "--out"])
        .arg(&out1)
        .output()
        .expect("spawn trace-lab existing dir");
    assert_eq!(res_dup.status.code(), Some(2));

    // 5. Digest mismatch refused -> exit 2, output dir not created
    let out_bad_b3 = fresh_path("bad-b3");
    let res_bad_b3 = Command::new(bin())
        .args(["trace-cohort-benchmark", "--input"])
        .arg(&default_fixture)
        .args(["--input-b3", &"0".repeat(64), "--out"])
        .arg(&out_bad_b3)
        .output()
        .expect("spawn trace-lab bad digest");
    assert_eq!(res_bad_b3.status.code(), Some(2));
    assert!(!out_bad_b3.exists());

    // 6. Adversarial: cross-split repeat-trace leakage -> exit 1, issue = split-leakage
    let mut leaked: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    leaked["retained_traces"][1]["split"] = json!("test");
    let leaked_path = fresh_path("leaked-input.json");
    std::fs::write(&leaked_path, serde_json::to_vec(&leaked).unwrap()).unwrap();
    let out_leaked = fresh_path("leaked-out");
    let res_leaked = Command::new(bin())
        .args(["trace-cohort-benchmark", "--input"])
        .arg(&leaked_path)
        .arg("--out")
        .arg(&out_leaked)
        .output()
        .expect("spawn trace-lab leaked");
    assert_eq!(res_leaked.status.code(), Some(1));
    assert_eq!(res_leaked.stdout, b"invalid\n");
    let leaked_run: Value =
        serde_json::from_slice(&std::fs::read(out_leaked.join("run.json")).unwrap()).unwrap();
    assert_eq!(leaked_run["verdict"], "invalid");
    assert_eq!(leaked_run["issue"], "split-leakage");
    assert_eq!(leaked_run["split_isolated"], false);
    assert!(leaked_run["quarantined_rows"].as_u64().unwrap() >= 2);

    // 7. Adversarial: budget mismatch -> exit 1, issue = budget-mismatch
    let mut mismatch: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    mismatch["arms"]["failed_trace_curated"]["budget"]["max_train_tokens"] = json!(256000);
    let mismatch_path = fresh_path("mismatch-input.json");
    std::fs::write(&mismatch_path, serde_json::to_vec(&mismatch).unwrap()).unwrap();
    let out_mismatch = fresh_path("mismatch-out");
    let res_mismatch = Command::new(bin())
        .args(["trace-cohort-benchmark", "--input"])
        .arg(&mismatch_path)
        .arg("--out")
        .arg(&out_mismatch)
        .output()
        .expect("spawn trace-lab mismatch");
    assert_eq!(res_mismatch.status.code(), Some(1));
    assert_eq!(res_mismatch.stdout, b"invalid\n");
    let mismatch_run: Value =
        serde_json::from_slice(&std::fs::read(out_mismatch.join("run.json")).unwrap()).unwrap();
    assert_eq!(mismatch_run["verdict"], "invalid");
    assert_eq!(mismatch_run["issue"], "budget-mismatch");
    assert_eq!(mismatch_run["budget_matched"], false);

    // 8. Adversarial: duplicate JSON key -> exit 3, issue = duplicate-json-key
    let dup_text = std::fs::read_to_string(&default_fixture).unwrap().replacen(
        "\"default_off\": true,",
        "\"default_off\": false, \"default_off\": true,",
        1,
    );
    let dup_path = fresh_path("dup-key-input.json");
    std::fs::write(&dup_path, dup_text.as_bytes()).unwrap();
    let out_dup = fresh_path("dup-key-out");
    let res_dup_key = Command::new(bin())
        .args(["trace-cohort-benchmark", "--input"])
        .arg(&dup_path)
        .arg("--out")
        .arg(&out_dup)
        .output()
        .expect("spawn trace-lab dup key");
    assert_eq!(res_dup_key.status.code(), Some(3));
    assert_eq!(res_dup_key.stdout, b"input-unsupported\n");
    let dup_run: Value =
        serde_json::from_slice(&std::fs::read(out_dup.join("run.json")).unwrap()).unwrap();
    assert_eq!(dup_run["verdict"], "input-unsupported");
    assert_eq!(dup_run["issue"], "duplicate-json-key");

    // 9. Adversarial: unparsed row claiming independent_check_passed = true -> exit 3
    let mut bad_outcome: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    bad_outcome["arms"]["no_trace_control"]["outcomes"][5]["independent_check_passed"] =
        json!(true);
    bad_outcome["arms"]["no_trace_control"]["outcomes"][5]["failure_class"] = Value::Null;
    let bad_outcome_path = fresh_path("bad-outcome-input.json");
    std::fs::write(&bad_outcome_path, serde_json::to_vec(&bad_outcome).unwrap()).unwrap();
    let out_bad_outcome = fresh_path("bad-outcome-out");
    let res_bad_outcome = Command::new(bin())
        .args(["trace-cohort-benchmark", "--input"])
        .arg(&bad_outcome_path)
        .arg("--out")
        .arg(&out_bad_outcome)
        .output()
        .expect("spawn trace-lab bad outcome");
    assert_eq!(res_bad_outcome.status.code(), Some(3));
    assert_eq!(res_bad_outcome.stdout, b"input-unsupported\n");
    let bad_outcome_run: Value =
        serde_json::from_slice(&std::fs::read(out_bad_outcome.join("run.json")).unwrap()).unwrap();
    assert_eq!(bad_outcome_run["verdict"], "input-unsupported");
    assert_eq!(bad_outcome_run["issue"], "contradictory-outcome");

    for path in [
        out1,
        out2,
        out_file,
        out_noimp1,
        out_noimp2,
        leaked_path,
        out_leaked,
        mismatch_path,
        out_mismatch,
        dup_path,
        out_dup,
        bad_outcome_path,
        out_bad_outcome,
    ] {
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(path);
        } else if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }
}

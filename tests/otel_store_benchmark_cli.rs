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
        "trace-lab-otel-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

// r[verify tracelab.otel-store-benchmark.mapping]
// r[verify tracelab.otel-store-benchmark.layout-comparison]
// r[verify tracelab.otel-store-benchmark.search-latency]
#[test]
fn cli_runs_otel_benchmark_layout_arm_and_rejects_hosted_saas() {
    let default_fixture = repo("fixtures/otel-store-benchmark/default_sample.json");
    let lossless_fixture = repo("fixtures/otel-store-benchmark/lossless_within_cap_sample.json");

    // 1. Default sample x2 -> exit 0, 0o700, byte-identical, zero /home/ leaks
    let out1 = fresh_path("default1");
    let out2 = fresh_path("default2");
    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args(["otel-store-benchmark", "--out"])
            .arg(out)
            .output()
            .expect("spawn otel default");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"completed\n");
    }
    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in [
        "run.json",
        "otel_benchmark.json",
        "otlp_spans.json",
        "layout_b_manifest.json",
        "summary.md",
    ] {
        let a = std::fs::read(out1.join(file)).unwrap();
        let b = std::fs::read(out2.join(file)).unwrap();
        assert_eq!(a, b, "{file} must be byte-identical");
        assert!(!String::from_utf8_lossy(&a).contains("/home/"));
    }
    let run1: Value =
        serde_json::from_slice(&std::fs::read(out1.join("run.json")).unwrap()).unwrap();
    assert_eq!(run1["issue_1_full_trial_bodies_recoverable"], false);
    assert_eq!(
        run1["calls_rebuilt_exact"],
        run1["calls_checked_for_rebuild"]
    );

    // 2. Lossless within cap sample -> exit 0, issue_1_full_trial_bodies_recoverable == true
    let out_lossless = fresh_path("lossless");
    let r_lossless = Command::new(bin())
        .args(["otel-store-benchmark", "--input"])
        .arg(&lossless_fixture)
        .arg("--out")
        .arg(&out_lossless)
        .output()
        .expect("spawn otel lossless");
    assert_eq!(r_lossless.status.code(), Some(0));
    let lossless_run: Value =
        serde_json::from_slice(&std::fs::read(out_lossless.join("run.json")).unwrap()).unwrap();
    assert_eq!(lossless_run["issue_1_full_trial_bodies_recoverable"], true);

    // 3. Hosted SaaS endpoint rejected -> exit 1, issue = hosted-saas-forbidden
    let mut remote: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    remote["target_endpoint"] = json!("https://cloud.langfuse.com/api/public/otel");
    let remote_path = fresh_path("remote-input.json");
    std::fs::write(&remote_path, serde_json::to_vec(&remote).unwrap()).unwrap();
    let out_remote = fresh_path("remote-out");
    let res_remote = Command::new(bin())
        .args(["otel-store-benchmark", "--input"])
        .arg(&remote_path)
        .arg("--out")
        .arg(&out_remote)
        .output()
        .expect("spawn otel remote");
    assert_eq!(res_remote.status.code(), Some(1));
    assert_eq!(res_remote.stdout, b"invalid\n");
    let remote_run: Value =
        serde_json::from_slice(&std::fs::read(out_remote.join("run.json")).unwrap()).unwrap();
    assert_eq!(remote_run["issue"], "hosted-saas-forbidden");

    // 4. Duplicate JSON key rejected -> exit 3
    let dup_text = std::fs::read_to_string(&default_fixture).unwrap().replacen(
        "\"default_off\": true,",
        "\"default_off\": false, \"default_off\": true,",
        1,
    );
    let dup_path = fresh_path("dup-key.json");
    std::fs::write(&dup_path, dup_text.as_bytes()).unwrap();
    let out_dup = fresh_path("dup-out");
    let res_dup = Command::new(bin())
        .args(["otel-store-benchmark", "--input"])
        .arg(&dup_path)
        .arg("--out")
        .arg(&out_dup)
        .output()
        .expect("spawn otel dup");
    assert_eq!(res_dup.status.code(), Some(3));

    for p in [
        out1,
        out2,
        out_lossless,
        remote_path,
        out_remote,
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

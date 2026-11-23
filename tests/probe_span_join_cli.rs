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
        "trace-lab-probe-join-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

// r[verify tracelab.probe-span-join.default-off-protocol]
// r[verify tracelab.probe-span-join.conservation-and-correctness]
// r[verify tracelab.probe-span-join.overhead-and-platform]
#[test]
fn cli_enforces_default_off_joins_tracing_and_usdt_and_rejects_mismatches() {
    let default_fixture = repo("fixtures/probe-span-join/default_join.json");
    let asahi_fixture = repo("fixtures/probe-span-join/asahi_usdt_unavailable.json");

    // 1. Default-off (no flags) -> exit 0, capture-disabled
    let out_off = fresh_path("off");
    let r_off = Command::new(bin())
        .args(["probe-span-join", "--out"])
        .arg(&out_off)
        .output()
        .expect("spawn probe off");
    assert_eq!(r_off.status.code(), Some(0));
    assert_eq!(r_off.stdout, b"capture-disabled\n");

    // 2. Tracing + USDT x2 -> exit 0, 0o700, byte-identical, zero /home/ leaks
    let out1 = fresh_path("full1");
    let out2 = fresh_path("full2");
    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args([
                "probe-span-join",
                "--enable-tracing",
                "--enable-usdt",
                "--out",
            ])
            .arg(out)
            .output()
            .expect("spawn probe full");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"completed\n");
    }
    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in [
        "run.json",
        "join_report.json",
        "tracing_spans.pftrace.json",
        "summary.md",
    ] {
        let a = std::fs::read(out1.join(file)).unwrap();
        let b = std::fs::read(out2.join(file)).unwrap();
        assert_eq!(a, b, "{file} must be byte-identical");
        assert!(!String::from_utf8_lossy(&a).contains("/home/"));
    }

    // 3. Asahi USDT unavailable -> exit 0 (no-root tracing still valid!)
    let out_asahi = fresh_path("asahi");
    let r_asahi = Command::new(bin())
        .args([
            "probe-span-join",
            "--enable-tracing",
            "--enable-usdt",
            "--input",
        ])
        .arg(&asahi_fixture)
        .arg("--out")
        .arg(&out_asahi)
        .output()
        .expect("spawn probe asahi");
    assert_eq!(r_asahi.status.code(), Some(0));
    let asahi_run: Value =
        serde_json::from_slice(&std::fs::read(out_asahi.join("run.json")).unwrap()).unwrap();
    assert_eq!(asahi_run["usdt_active"], false);
    assert_eq!(asahi_run["usdt_status"], "failed_asahi_page_size");
    assert_eq!(asahi_run["join_correctness_passed"], true);

    // 4. Missing failed-step span -> exit 1, failed-step-join-mismatch
    let mut missing: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    missing["tracing_spans"].as_array_mut().unwrap().remove(3);
    let missing_path = fresh_path("missing-input.json");
    std::fs::write(&missing_path, serde_json::to_vec(&missing).unwrap()).unwrap();
    let out_missing = fresh_path("missing-out");
    let r_missing = Command::new(bin())
        .args(["probe-span-join", "--enable-tracing", "--input"])
        .arg(&missing_path)
        .arg("--out")
        .arg(&out_missing)
        .output()
        .expect("spawn probe missing");
    assert_eq!(r_missing.status.code(), Some(1));
    let missing_run: Value =
        serde_json::from_slice(&std::fs::read(out_missing.join("run.json")).unwrap()).unwrap();
    assert_eq!(missing_run["issue"], "failed-step-join-mismatch");

    // 5. Duplicate span id -> exit 1, duplicate-join-id
    let mut dup: Value = serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    dup["tracing_spans"][1]["span_id"] = json!("sp-001");
    let dup_path = fresh_path("dup-span-input.json");
    std::fs::write(&dup_path, serde_json::to_vec(&dup).unwrap()).unwrap();
    let out_dup = fresh_path("dup-span-out");
    let r_dup = Command::new(bin())
        .args(["probe-span-join", "--enable-tracing", "--input"])
        .arg(&dup_path)
        .arg("--out")
        .arg(&out_dup)
        .output()
        .expect("spawn probe dup");
    assert_eq!(r_dup.status.code(), Some(1));
    let dup_run: Value =
        serde_json::from_slice(&std::fs::read(out_dup.join("run.json")).unwrap()).unwrap();
    assert_eq!(dup_run["issue"], "duplicate-join-id");

    for p in [
        out_off,
        out1,
        out2,
        out_asahi,
        missing_path,
        out_missing,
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

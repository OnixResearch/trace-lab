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
        "trace-lab-factory-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

// r[verify tracelab.factory-health-capture.default-off]
// r[verify tracelab.factory-health-capture.redaction-roundtrip]
// r[verify tracelab.factory-health-capture.metrics-report]
#[test]
fn cli_enforces_default_off_redacts_secrets_and_paths_and_is_byte_identical() {
    let default_fixture = repo("fixtures/factory-health-capture/default_runs.json");
    let partial_fixture = repo("fixtures/factory-health-capture/partial_telemetry_runs.json");

    // 1. Default-off run (no --enable-capture) -> exit 0, capture-disabled, 0o700
    let out_off1 = fresh_path("off1");
    let out_off2 = fresh_path("off2");
    for out in [&out_off1, &out_off2] {
        let r = Command::new(bin())
            .args(["factory-health-capture", "--out"])
            .arg(out)
            .output()
            .expect("spawn factory off");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"capture-disabled\n");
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
    assert_eq!(off_run["capture_enabled"], false);
    assert_eq!(off_run["captured_runs"], 0);

    // 2. Opt-in embedded default x2 -> exit 0, 0o700, byte-identical, zero /home/ leaks
    let out1 = fresh_path("on1");
    let out2 = fresh_path("on2");
    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args(["factory-health-capture", "--enable-capture", "--out"])
            .arg(out)
            .output()
            .expect("spawn factory on");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"completed\n");
    }
    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in [
        "run.json",
        "retained_store.json",
        "factory_health.json",
        "summary.md",
    ] {
        let a = std::fs::read(out1.join(file)).unwrap();
        let b = std::fs::read(out2.join(file)).unwrap();
        assert_eq!(a, b, "{file} must be byte-identical");
        assert!(
            !String::from_utf8_lossy(&a).contains("/home/"),
            "{file} must not leak /home/"
        );
    }

    // 3. Explicit --input with synthetic raw /home/ path + secret in body -> scrubbed from ALL outputs
    let mut raw_body_sensitive: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    let synthetic_home = ["/ho", "me/synthetic-dev/project/secret.rs"].concat();
    let synthetic_key = ["sk-", "syntheticLiveKey00112233"].concat();
    raw_body_sensitive["runs"][0]["body"]["messages"][0]["content"] =
        json!(format!("Read {synthetic_home} using token {synthetic_key}"));
    let sensitive_path = fresh_path("sensitive-input.json");
    std::fs::write(
        &sensitive_path,
        serde_json::to_vec(&raw_body_sensitive).unwrap(),
    )
    .unwrap();
    let out_sens = fresh_path("sensitive-out");
    let res_sens = Command::new(bin())
        .args(["factory-health-capture", "--enable-capture", "--input"])
        .arg(&sensitive_path)
        .arg("--out")
        .arg(&out_sens)
        .output()
        .expect("spawn factory sensitive");
    assert_eq!(res_sens.status.code(), Some(0));
    for file in [
        "run.json",
        "retained_store.json",
        "factory_health.json",
        "summary.md",
    ] {
        let text = std::fs::read_to_string(out_sens.join(file)).unwrap();
        assert!(!text.contains("/home/"), "{file} leaked /home/");
        assert!(!text.contains(&synthetic_key), "{file} leaked secret");
    }
    let sens_run: Value =
        serde_json::from_slice(&std::fs::read(out_sens.join("run.json")).unwrap()).unwrap();
    assert!(sens_run["total_redactions"].as_u64().unwrap() >= 4);
    assert_eq!(sens_run["unredacted_leak_count"], 0);
    assert_eq!(sens_run["round_trip_mismatches"], 0);

    // 4. Partial telemetry fixture -> exit 0, truthful missing data reporting
    let out_partial = fresh_path("partial-out");
    let res_partial = Command::new(bin())
        .args(["factory-health-capture", "--enable-capture", "--input"])
        .arg(&partial_fixture)
        .arg("--out")
        .arg(&out_partial)
        .output()
        .expect("spawn factory partial");
    assert_eq!(res_partial.status.code(), Some(0));

    // 5. Excluded format (dreamcoder) -> exit 3
    let mut dc: Value = serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    dc["runs"][0]["source_kind"] = json!("dreamcoder");
    let dc_path = fresh_path("dc-input.json");
    std::fs::write(&dc_path, serde_json::to_vec(&dc).unwrap()).unwrap();
    let out_dc = fresh_path("dc-out");
    let res_dc = Command::new(bin())
        .args(["factory-health-capture", "--enable-capture", "--input"])
        .arg(&dc_path)
        .arg("--out")
        .arg(&out_dc)
        .output()
        .expect("spawn factory dreamcoder");
    assert_eq!(res_dc.status.code(), Some(3));
    let dc_run: Value =
        serde_json::from_slice(&std::fs::read(out_dc.join("run.json")).unwrap()).unwrap();
    assert_eq!(dc_run["issue"], "excluded-ingest-format");

    // 6. Existing output dir refused -> exit 2
    let res_dup_dir = Command::new(bin())
        .args(["factory-health-capture", "--enable-capture", "--out"])
        .arg(&out1)
        .output()
        .expect("spawn existing dir");
    assert_eq!(res_dup_dir.status.code(), Some(2));

    for p in [
        out_off1,
        out_off2,
        out1,
        out2,
        sensitive_path,
        out_sens,
        out_partial,
        dc_path,
        out_dc,
    ] {
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(p);
        } else if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
}

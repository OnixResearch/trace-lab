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
        "trace-lab-perfetto-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

// r[verify tracelab.perfetto-browse-compare.export]
// r[verify tracelab.perfetto-browse-compare.comparison]
#[test]
fn cli_exports_local_perfetto_view_compares_views_and_enforces_default_off() {
    let default_fixture = repo("fixtures/perfetto-browse-compare/default_run.json");
    let missing_step_fixture = repo("fixtures/perfetto-browse-compare/missing_step_id_run.json");

    // 1. Default-off (no --enable-export) -> exit 0, export-disabled
    let out_off = fresh_path("off");
    let r_off = Command::new(bin())
        .args(["perfetto-browse-compare", "--out"])
        .arg(&out_off)
        .output()
        .expect("spawn perfetto off");
    assert_eq!(r_off.status.code(), Some(0));
    assert_eq!(r_off.stdout, b"export-disabled\n");

    // 2. Opt-in export x2 -> exit 0, 0o700, byte-identical, zero /home/ leaks
    let out1 = fresh_path("on1");
    let out2 = fresh_path("on2");
    for out in [&out1, &out2] {
        let r = Command::new(bin())
            .args(["perfetto-browse-compare", "--enable-export", "--out"])
            .arg(out)
            .output()
            .expect("spawn perfetto on");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"completed\n");
    }
    assert_eq!(
        std::fs::metadata(&out1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in [
        "run.json",
        "browse_comparison.json",
        "trace.perfetto.json",
        "summary.md",
    ] {
        let a = std::fs::read(out1.join(file)).unwrap();
        let b = std::fs::read(out2.join(file)).unwrap();
        assert_eq!(a, b, "{file} must be byte-identical");
        assert!(!String::from_utf8_lossy(&a).contains("/home/"));
    }
    let run1: Value =
        serde_json::from_slice(&std::fs::read(out1.join("run.json")).unwrap()).unwrap();
    assert_eq!(run1["trace_event_schema_valid"], true);
    assert_eq!(run1["failed_step_locatable_in_perfetto"], true);

    // 3. Missing step_id run -> exit 0, truthfully reports failed_step_locatable_in_perfetto = false
    let out_missing = fresh_path("missing-step");
    let r_missing = Command::new(bin())
        .args(["perfetto-browse-compare", "--enable-export", "--input"])
        .arg(&missing_step_fixture)
        .arg("--out")
        .arg(&out_missing)
        .output()
        .expect("spawn perfetto missing step");
    assert_eq!(r_missing.status.code(), Some(0));
    let missing_run: Value =
        serde_json::from_slice(&std::fs::read(out_missing.join("run.json")).unwrap()).unwrap();
    assert_eq!(missing_run["failed_step_locatable_in_perfetto"], false);

    // 4. Hosted upload required -> exit 1, policy-violation
    let mut upload: Value =
        serde_json::from_slice(&std::fs::read(&default_fixture).unwrap()).unwrap();
    upload["hosted_upload_required"] = json!(true);
    let upload_path = fresh_path("upload-input.json");
    std::fs::write(&upload_path, serde_json::to_vec(&upload).unwrap()).unwrap();
    let out_upload = fresh_path("upload-out");
    let r_upload = Command::new(bin())
        .args(["perfetto-browse-compare", "--enable-export", "--input"])
        .arg(&upload_path)
        .arg("--out")
        .arg(&out_upload)
        .output()
        .expect("spawn perfetto upload");
    assert_eq!(r_upload.status.code(), Some(1));
    let upload_run: Value =
        serde_json::from_slice(&std::fs::read(out_upload.join("run.json")).unwrap()).unwrap();
    assert_eq!(upload_run["issue"], "policy-violation");

    // 5. Duplicate JSON key -> exit 3
    let dup_text = std::fs::read_to_string(&default_fixture).unwrap().replacen(
        "\"hosted_upload_required\": false,",
        "\"hosted_upload_required\": true, \"hosted_upload_required\": false,",
        1,
    );
    let dup_path = fresh_path("dup-key.json");
    std::fs::write(&dup_path, dup_text.as_bytes()).unwrap();
    let out_dup = fresh_path("dup-out");
    let r_dup = Command::new(bin())
        .args(["perfetto-browse-compare", "--enable-export", "--input"])
        .arg(&dup_path)
        .arg("--out")
        .arg(&out_dup)
        .output()
        .expect("spawn perfetto dup");
    assert_eq!(r_dup.status.code(), Some(3));

    for p in [
        out_off,
        out1,
        out2,
        out_missing,
        upload_path,
        out_upload,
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

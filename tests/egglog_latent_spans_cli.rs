#![forbid(unsafe_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_trace-lab")
}

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn fresh_path(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "trace-lab-egglog-latent-cli-test-{}-{name}",
        std::process::id()
    ));
    if base.is_dir() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    } else if base.exists() {
        std::fs::remove_file(&base).expect("clean stale temp file");
    }
    base
}

fn assert_clean_artifact(bytes: &[u8], label: &str) {
    let text = String::from_utf8_lossy(bytes);
    let home_pat = format!("{}{}{}", "/", "home", "/");
    let users_pat = format!("{}{}{}", "/", "Users", "/");
    let root_pat = format!("{}{}{}", "/", "root", "/");
    let nix_pat = format!("{}{}{}{}{}", "/", "nix", "/", "store", "/");
    let spark_ip = format!("{}.{}.{}.{}", 192, 168, 1, 244);
    assert!(!text.contains(&home_pat), "{label} leaked home path");
    assert!(!text.contains(&users_pat), "{label} leaked Users path");
    assert!(!text.contains(&root_pat), "{label} leaked root path");
    assert!(!text.contains(&nix_pat), "{label} leaked nix store path");
    assert!(!text.contains(&spark_ip), "{label} leaked host IP");
}

#[test]
fn cli_egglog_latent_spans_default_off_valid_and_negative_controls() {
    // 1. Default-off (omitting --enable-experiment) -> exit 0, experiment-disabled, 0o700, byte-identical
    let off1 = fresh_path("off1");
    let off2 = fresh_path("off2");
    for out in [&off1, &off2] {
        let r = Command::new(bin())
            .args(["egglog-latent-spans", "--out"])
            .arg(out)
            .output()
            .expect("spawn disabled egglog-latent-spans");
        assert_eq!(r.status.code(), Some(0));
        assert_eq!(r.stdout, b"experiment-disabled\n");
    }
    assert_eq!(
        std::fs::metadata(&off1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let off1_bytes = std::fs::read(off1.join("run.json")).unwrap();
    let off2_bytes = std::fs::read(off2.join("run.json")).unwrap();
    assert_eq!(off1_bytes, off2_bytes);
    assert_clean_artifact(&off1_bytes, "off/run.json");
    let off_run: Value = serde_json::from_slice(&off1_bytes).unwrap();
    assert_eq!(off_run["default_off"], true);
    assert_eq!(off_run["enabled"], false);
    assert_eq!(off_run["joined_steps"], 0);

    // 2. Opt-in embedded Wave E1/E2/Z5/Z8 default x2 -> exit 0, completed, byte-identical
    let on1 = fresh_path("on1");
    let on2 = fresh_path("on2");
    for out in [&on1, &on2] {
        let r = Command::new(bin())
            .args(["egglog-latent-spans", "--enable-experiment", "--out"])
            .arg(out)
            .output()
            .expect("spawn enabled egglog-latent-spans");
        assert_eq!(
            r.status.code(),
            Some(0),
            "stderr: {}",
            String::from_utf8_lossy(&r.stderr)
        );
        assert_eq!(r.stdout, b"completed\n");
    }
    assert_eq!(
        std::fs::metadata(&on1).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for file in [
        "run.json",
        "span_join_report.json",
        "spans.perfetto.json",
        "summary.md",
    ] {
        let a = std::fs::read(on1.join(file)).unwrap();
        let b = std::fs::read(on2.join(file)).unwrap();
        assert_eq!(a, b, "{file} must be byte-identical");
        assert_clean_artifact(&a, file);
    }

    let run1: Value =
        serde_json::from_slice(&std::fs::read(on1.join("run.json")).unwrap()).unwrap();
    assert_eq!(run1["egglog_span_count"], 4);
    assert_eq!(run1["latent_span_count"], 4);
    assert_eq!(run1["gpu_span_count"], 8);
    assert_eq!(run1["joined_steps"], 8);
    assert_eq!(run1["joined_egglog_gpu_steps"], 4);
    assert_eq!(run1["joined_latent_gpu_steps"], 4);
    assert_eq!(run1["conservation_exact"], true);
    assert_eq!(run1["all_wire_bytes_256"], true);
    assert_eq!(run1["caught_beyond_fuzz_count"], 1);
    assert_eq!(run1["cf_flips_verified_count"], 4);
    assert_eq!(run1["negative_controls_all_passed"], true);

    // 3. Invariant violation negative control fixture via --input & --input-b3 -> exit 1, invalid
    let neg_fixture = repo("fixtures/egglog-latent-spans/invariant_violation_sample.json");
    let neg_bytes = std::fs::read(&neg_fixture).unwrap();
    let neg_b3 = blake3::hash(&neg_bytes).to_hex().to_string();
    let neg_out = fresh_path("neg");
    let r_neg = Command::new(bin())
        .args(["egglog-latent-spans", "--enable-experiment", "--input"])
        .arg(&neg_fixture)
        .args(["--input-b3", &neg_b3, "--out"])
        .arg(&neg_out)
        .output()
        .expect("spawn negative control");
    assert_eq!(r_neg.status.code(), Some(1));
    assert_eq!(r_neg.stdout, b"invalid\n");
    let neg_report: Value =
        serde_json::from_slice(&std::fs::read(neg_out.join("span_join_report.json")).unwrap())
            .unwrap();
    assert_eq!(neg_report["valid"], false);
    assert_eq!(
        neg_report["latent_packet_summary"]["all_wire_bytes_256"],
        false
    );

    // 4. Digest mismatch -> exit 2
    let bad_b3_out = fresh_path("badb3");
    let r_bad = Command::new(bin())
        .args(["egglog-latent-spans", "--enable-experiment", "--input"])
        .arg(&neg_fixture)
        .args([
            "--input-b3",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "--out",
        ])
        .arg(&bad_b3_out)
        .output()
        .expect("spawn digest mismatch");
    assert_eq!(r_bad.status.code(), Some(2));
    assert!(!bad_b3_out.exists());

    // 5. Duplicate JSON key -> exit 3 (input-unsupported)
    let bad_json_file = fresh_path("dupkey.json");
    std::fs::write(
        &bad_json_file,
        br#"{"schema":"trace-lab.egglog-latent-spans-input.v1","schema":"dup"}"#,
    )
    .unwrap();
    let bad_json_out = fresh_path("dupkey_out");
    let r_dup = Command::new(bin())
        .args(["egglog-latent-spans", "--enable-experiment", "--input"])
        .arg(&bad_json_file)
        .arg("--out")
        .arg(&bad_json_out)
        .output()
        .expect("spawn dup key");
    assert_eq!(r_dup.status.code(), Some(3));
    assert_eq!(r_dup.stdout, b"input-unsupported\n");

    // Cleanup temp paths
    for p in [off1, off2, on1, on2, neg_out, bad_json_file, bad_json_out] {
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(p);
        } else if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[test]
fn retained_egglog_latent_spans_evidence_matches_live_cli_output() {
    let default_off_retained = repo("evidence/egglog-latent-spans/runs/default-off-control");
    let default_on_retained = repo("evidence/egglog-latent-spans/runs/default-wave-e1-e2-z5-z8");
    let neg_retained = repo("evidence/egglog-latent-spans/runs/invariant-violation-control");

    let live_off = fresh_path("retained_off");
    let r = Command::new(bin())
        .args(["egglog-latent-spans", "--out"])
        .arg(&live_off)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    assert_eq!(
        std::fs::read(live_off.join("run.json")).unwrap(),
        std::fs::read(default_off_retained.join("run.json")).unwrap()
    );

    let live_on = fresh_path("retained_on");
    let r = Command::new(bin())
        .args(["egglog-latent-spans", "--enable-experiment", "--out"])
        .arg(&live_on)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    for file in [
        "run.json",
        "span_join_report.json",
        "spans.perfetto.json",
        "summary.md",
    ] {
        assert_eq!(
            std::fs::read(live_on.join(file)).unwrap(),
            std::fs::read(default_on_retained.join(file)).unwrap(),
            "retained default-wave-e1-e2-z5-z8/{file} drifted from live CLI"
        );
    }

    let neg_fixture = repo("fixtures/egglog-latent-spans/invariant_violation_sample.json");
    let live_neg = fresh_path("retained_neg");
    let r = Command::new(bin())
        .args(["egglog-latent-spans", "--enable-experiment", "--input"])
        .arg(&neg_fixture)
        .arg("--out")
        .arg(&live_neg)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(1));
    for file in [
        "run.json",
        "span_join_report.json",
        "spans.perfetto.json",
        "summary.md",
    ] {
        assert_eq!(
            std::fs::read(live_neg.join(file)).unwrap(),
            std::fs::read(neg_retained.join(file)).unwrap(),
            "retained invariant-violation-control/{file} drifted from live CLI"
        );
    }

    for p in [live_off, live_on, live_neg] {
        let _ = std::fs::remove_dir_all(p);
    }
}

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_trace-lab")
}

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn b3_hex(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("read file for blake3");
    blake3::hash(&bytes).to_hex().to_string()
}

fn fresh_dir(name: &str) -> PathBuf {
    let base =
        std::env::temp_dir().join(format!("trace-lab-cli-test-{}-{name}", std::process::id()));
    if base.exists() {
        std::fs::remove_dir_all(&base).expect("clean stale temp dir");
    }
    base
}

fn run_validate(trace: &Path, model: &Path, cfg: &Path, out: &Path) -> std::process::Output {
    Command::new(bin())
        .arg("validate-swarm-core-timing")
        .arg(trace)
        .arg(b3_hex(trace))
        .arg(model)
        .arg(b3_hex(model))
        .arg(cfg)
        .arg(b3_hex(cfg))
        .arg(out)
        .output()
        .expect("spawn trace-lab")
}

// r[verify tracelab.swarm-core-timing.checker]
#[test]
fn cli_validates_clean_and_vulnerable_traces_with_exact_exit_codes_and_determinism() {
    let model = repo("specs/SwarmCoreDecisionTiming.tla");
    let fixed_cfg = repo("specs/SwarmCoreDecisionTiming_fixed.cfg");
    let vuln_cfg = repo("specs/SwarmCoreDecisionTiming_vulnerable.cfg");
    let b3_prod = repo("fixtures/swarm-core/wave_c_0736fdc6_b3_prod_clean.json");
    let vuln_race = repo("fixtures/swarm-core/wave_b_a3aaace1_cooperative4_vulnerable_race.json");

    // 1. Clean B3-prod trace -> exit 0, byte-identical across 2 runs, zero /home/ leaks.
    let out1 = fresh_dir("b3-prod-run1");
    let out2 = fresh_dir("b3-prod-run2");
    let res1 = run_validate(&b3_prod, &model, &fixed_cfg, &out1);
    let res2 = run_validate(&b3_prod, &model, &fixed_cfg, &out2);
    assert_eq!(res1.status.code(), Some(0));
    assert_eq!(res2.status.code(), Some(0));
    assert_eq!(res1.stdout, b"valid\n");
    assert_eq!(res2.stdout, b"valid\n");

    for file in [
        "run.json",
        "sample.json",
        "check.json",
        "trace.json",
        "SwarmCoreDecisionTiming.tla",
        "SwarmCoreDecisionTiming.cfg",
    ] {
        let a = std::fs::read(out1.join(file)).expect("read run1 output");
        let b = std::fs::read(out2.join(file)).expect("read run2 output");
        assert_eq!(a, b, "artifact {file} must be byte-identical across runs");
        assert!(
            !String::from_utf8_lossy(&a).contains("/home/"),
            "artifact {file} must not leak /home/ paths"
        );
    }

    // 2. Vulnerable Wave B trace vs vulnerable cfg -> exit 1, NoLocalToolStaleDrop
    let out_vuln = fresh_dir("vuln-vs-vuln");
    let res_vuln = run_validate(&vuln_race, &model, &vuln_cfg, &out_vuln);
    assert_eq!(res_vuln.status.code(), Some(1));
    assert_eq!(res_vuln.stdout, b"invalid\n");
    let run_json: Value =
        serde_json::from_slice(&std::fs::read(out_vuln.join("run.json")).unwrap()).unwrap();
    assert_eq!(run_json["verdict"], "invalid");
    assert_eq!(run_json["issue"], "NoLocalToolStaleDrop");

    // 3. Vulnerable Wave B trace vs fixed cfg -> exit 1, next violation on ScoreStart
    let out_fixed = fresh_dir("vuln-vs-fixed");
    let res_fixed = run_validate(&vuln_race, &model, &fixed_cfg, &out_fixed);
    assert_eq!(res_fixed.status.code(), Some(1));
    assert_eq!(res_fixed.stdout, b"invalid\n");
    let run_json: Value =
        serde_json::from_slice(&std::fs::read(out_fixed.join("run.json")).unwrap()).unwrap();
    assert_eq!(run_json["verdict"], "invalid");
    assert_eq!(run_json["issue"], "next");

    // 4. Existing output dir refused -> exit 2
    let res_dup = run_validate(&b3_prod, &model, &fixed_cfg, &out1);
    assert_eq!(res_dup.status.code(), Some(2));

    // 5. Digest mismatch refused -> exit 2
    let out_bad_b3 = fresh_dir("bad-digest");
    let res_bad_b3 = Command::new(bin())
        .arg("validate-swarm-core-timing")
        .arg(&b3_prod)
        .arg("0".repeat(64))
        .arg(&model)
        .arg(b3_hex(&model))
        .arg(&fixed_cfg)
        .arg(b3_hex(&fixed_cfg))
        .arg(&out_bad_b3)
        .output()
        .expect("spawn trace-lab");
    assert_eq!(res_bad_b3.status.code(), Some(2));
    assert!(!out_bad_b3.exists());

    // 6. Malformed trace -> exit 3, mapping-unsupported retained in run.json
    let bad_trace_path = fresh_dir("bad-trace-input");
    std::fs::write(
        &bad_trace_path,
        b"{\"schema\":\"swarm-core-decision-timing-trace-v1\"",
    )
    .expect("write truncated trace");
    let out_bad_trace = fresh_dir("bad-trace-out");
    let res_bad_trace = run_validate(&bad_trace_path, &model, &fixed_cfg, &out_bad_trace);
    assert_eq!(res_bad_trace.status.code(), Some(3));
    assert_eq!(res_bad_trace.stdout, b"mapping-unsupported\n");
    let bad_run: Value =
        serde_json::from_slice(&std::fs::read(out_bad_trace.join("run.json")).unwrap()).unwrap();
    assert_eq!(bad_run["verdict"], "mapping-unsupported");
    assert_eq!(bad_run["issue"], "trace-json-syntax");

    // 7. Duplicate JSON key (root & event) -> exit 3, duplicate-json-key
    let dup_root_path = fresh_dir("dup-root-input");
    std::fs::write(
        &dup_root_path,
        br#"{"schema":"swarm-core-decision-timing-trace-v1","source_commit":"0736fdc6","scenario":"dup","mode":"speculative","mode":"defer_local_tool","events":[{"kind":"ToolStart","agent_id":"a0","task_id":"t1","epoch":1,"ts_ms":10,"mode":"defer_local_tool"}]}"#,
    )
    .expect("write dup-root trace");
    let out_dup_root = fresh_dir("dup-root-out");
    let res_dup_root = run_validate(&dup_root_path, &model, &fixed_cfg, &out_dup_root);
    assert_eq!(res_dup_root.status.code(), Some(3));
    assert_eq!(res_dup_root.stdout, b"mapping-unsupported\n");
    let dup_root_run: Value =
        serde_json::from_slice(&std::fs::read(out_dup_root.join("run.json")).unwrap()).unwrap();
    assert_eq!(dup_root_run["verdict"], "mapping-unsupported");
    assert_eq!(dup_root_run["issue"], "duplicate-json-key");

    let dup_event_path = fresh_dir("dup-event-input");
    std::fs::write(
        &dup_event_path,
        br#"{"schema":"swarm-core-decision-timing-trace-v1","source_commit":"0736fdc6","scenario":"dup","mode":"defer_local_tool","events":[{"kind":"ToolStart","agent_id":"a0","task_id":"t1","epoch":999,"epoch":1,"ts_ms":10,"mode":"defer_local_tool"}]}"#,
    )
    .expect("write dup-event trace");
    let out_dup_event = fresh_dir("dup-event-out");
    let res_dup_event = run_validate(&dup_event_path, &model, &fixed_cfg, &out_dup_event);
    assert_eq!(res_dup_event.status.code(), Some(3));
    assert_eq!(res_dup_event.stdout, b"mapping-unsupported\n");
    let dup_event_run: Value =
        serde_json::from_slice(&std::fs::read(out_dup_event.join("run.json")).unwrap()).unwrap();
    assert_eq!(dup_event_run["verdict"], "mapping-unsupported");
    assert_eq!(dup_event_run["issue"], "duplicate-json-key");

    // 8. Malformed .cfg (unknown directive + duplicate constant) -> exit 2
    let evil_cfg_path = fresh_dir("evil-cfg-input");
    std::fs::write(
        &evil_cfg_path,
        b"SPECIFICATION Spec\nINIT EvilInit\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = FALSE\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n",
    )
    .expect("write evil cfg");
    let out_evil_cfg = fresh_dir("evil-cfg-out");
    let res_evil_cfg = run_validate(&b3_prod, &model, &evil_cfg_path, &out_evil_cfg);
    assert_eq!(res_evil_cfg.status.code(), Some(2));
    assert!(!out_evil_cfg.exists());

    for dir in [
        out1,
        out2,
        out_vuln,
        out_fixed,
        out_bad_trace,
        bad_trace_path,
        out_dup_root,
        dup_root_path,
        out_dup_event,
        dup_event_path,
        evil_cfg_path,
    ] {
        if dir.is_dir() {
            let _ = std::fs::remove_dir_all(dir);
        } else if dir.exists() {
            let _ = std::fs::remove_file(dir);
        }
    }
}

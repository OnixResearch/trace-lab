use std::path::Path;

use serde_json::{Value, json};

use crate::swarm_core::checker::{ModelConfig, check, parse_config, validate_model};
use crate::swarm_core::mapping::{TRACE_MAX_BYTES, TRACE_SCHEMA, map};

fn repo_file(relative: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read(&path).unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
}

fn fixed_cfg() -> ModelConfig {
    parse_config(&repo_file("specs/SwarmCoreDecisionTiming_fixed.cfg")).expect("parse fixed config")
}

fn vulnerable_cfg() -> ModelConfig {
    parse_config(&repo_file("specs/SwarmCoreDecisionTiming_vulnerable.cfg"))
        .expect("parse vulnerable config")
}

fn make_trace(mode: &str, events: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema": TRACE_SCHEMA,
        "source_commit": "0736fdc688bba666522b8135b129aca359d468bb",
        "scenario": "unit-test/swarm-core",
        "mode": mode,
        "events": events,
    }))
    .expect("serialize test trace")
}

fn ev(kind: &str, agent: &str, task: &str, epoch: u64, ts_ms: u64, mode: &str) -> Value {
    json!({
        "kind": kind,
        "agent_id": agent,
        "task_id": task,
        "epoch": epoch,
        "ts_ms": ts_ms,
        "mode": mode,
    })
}

// r[verify tracelab.swarm-core-timing.tla-spec]
#[test]
fn tlc_model_and_configs_validate_cleanly() {
    let model = repo_file("specs/SwarmCoreDecisionTiming.tla");
    assert_eq!(validate_model(&model), Ok(()));
    assert_eq!(
        validate_model(b"---- MODULE Other ---- ===="),
        Err("model-identity")
    );

    let fixed = fixed_cfg();
    assert!(fixed.defer_for_local_tool);
    assert!(fixed.allow_external_inbox);
    assert_eq!(fixed.max_epoch, 6);

    let vuln = vulnerable_cfg();
    assert!(!vuln.defer_for_local_tool);
    assert!(vuln.allow_external_inbox);
    assert_eq!(vuln.max_epoch, 6);

    let multi = parse_config(&repo_file(
        "specs/SwarmCoreDecisionTiming_multitask_fixed.cfg",
    ))
    .expect("parse multitask config");
    assert!(multi.defer_for_local_tool);
    assert_eq!(multi.max_epoch, 3);

    // Missing invariant, bad constant, unknown directive, duplicate constant, or empty Tasks must be refused.
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\n"),
        Err("config-missing-invariant")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 1\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-max-epoch")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = MAYBE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-bool")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nINIT EvilInit\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-directive")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nSPECIFICATION Spec\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-duplicate-specification")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = FALSE\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-duplicate-constant")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nTasks = {}\nMaxEpoch = 4\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-tasks")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nMaxEpoch = 4\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\n"),
        Err("config-tasks")
    );
    assert_eq!(
        parse_config(b"SPECIFICATION Spec\nCONSTANTS\nTasks = {\"t1\"}\nMaxEpoch = 4\nDeferForLocalTool = TRUE\nAllowExternalInbox = TRUE\nINVARIANTS\nTypeOK\nNoLocalToolStaleDrop\nSingleInFlightDecisionPerTask\nToolCompletionNeverLost\nUnknownInvariant\n"),
        Err("config-unknown-invariant")
    );
}

// r[verify tracelab.swarm-core-timing.checker]
#[test]
fn wave_b_vulnerable_cooperative4_race_is_caught_under_both_configs() {
    let bytes = repo_file("fixtures/swarm-core/wave_b_a3aaace1_cooperative4_vulnerable_race.json");
    let mapped = map(&bytes).expect("map wave B vulnerable race");

    let vuln_report = check(&mapped, &vulnerable_cfg());
    assert!(!vuln_report.valid);
    let vuln_failure = vuln_report.failure.expect("expected invariant failure");
    assert_eq!(vuln_failure.check, "invariant");
    assert_eq!(vuln_failure.invariant, Some("NoLocalToolStaleDrop"));
    assert_eq!(vuln_failure.task, "a0/t1");
    assert_eq!(vuln_failure.state, 8);

    let fixed_report = check(&mapped, &fixed_cfg());
    assert!(!fixed_report.valid);
    let fixed_failure = fixed_report.failure.expect("expected transition failure");
    assert_eq!(fixed_failure.check, "next");
    assert_eq!(fixed_failure.action, Some("ScoreStart"));
    assert_eq!(fixed_failure.state, 5);
    assert!(
        fixed_report
            .invariant_violations
            .iter()
            .any(|v| v.invariant == Some("NoLocalToolStaleDrop"))
    );
}

// r[verify tracelab.swarm-core-timing.checker]
#[test]
fn synthetic_timing_jitter_races_are_caught() {
    for (fixture, vuln_state, fixed_state, task_key) in [
        (
            "fixtures/swarm-core/synthetic_jitter_early_tool_finish_race.json",
            5usize,
            2usize,
            "a0/t1",
        ),
        (
            "fixtures/swarm-core/synthetic_jitter_multitask_stale_race.json",
            10usize,
            3usize,
            "a0/t1",
        ),
    ] {
        let bytes = repo_file(fixture);
        let mapped = map(&bytes).expect("map synthetic race");

        let vuln_report = check(&mapped, &vulnerable_cfg());
        assert!(!vuln_report.valid, "{fixture} must fail vulnerable cfg");
        let vf = vuln_report.failure.expect("vulnerable failure");
        assert_eq!(vf.check, "invariant", "{fixture}");
        assert_eq!(vf.invariant, Some("NoLocalToolStaleDrop"), "{fixture}");
        assert_eq!(vf.state, vuln_state, "{fixture}");
        assert_eq!(vf.task, task_key, "{fixture}");

        let fixed_report = check(&mapped, &fixed_cfg());
        assert!(!fixed_report.valid, "{fixture} must fail fixed cfg");
        let ff = fixed_report.failure.expect("fixed failure");
        assert_eq!(ff.check, "next", "{fixture}");
        assert_eq!(ff.action, Some("ScoreStart"), "{fixture}");
        assert_eq!(ff.state, fixed_state, "{fixture}");
        assert_eq!(ff.task, task_key, "{fixture}");
    }
}

// r[verify tracelab.swarm-core-timing.checker]
#[test]
fn wave_c_clean_b3_prod_b2_det_and_external_inbox_traces_pass() {
    let fixed = fixed_cfg();
    for fixture in [
        "fixtures/swarm-core/wave_c_0736fdc6_b3_prod_clean.json",
        "fixtures/swarm-core/wave_c_0736fdc6_b2_det_clean.json",
        "fixtures/swarm-core/wave_c_0736fdc6_b3_prod_external_inbox_clean.json",
    ] {
        let bytes = repo_file(fixture);
        let mapped = map(&bytes).unwrap_or_else(|e| panic!("map {fixture} failed: {e}"));
        let report = check(&mapped, &fixed);
        assert!(
            report.valid,
            "{fixture} should pass fixed cfg, got {:?}",
            report.failure
        );
        assert!(report.invariant_violations.is_empty(), "{fixture}");
    }
}

#[test]
fn fixed_mode_catches_speculative_score_even_when_lucky_timing_avoids_stale_drop() {
    // ScoreReturn + DecisionCommit win the race before ToolFinish; no StaleDrop happens,
    // yet fixed mode (DeferForLocalTool = TRUE) still rejects the speculative ScoreStart.
    let bytes = make_trace(
        "speculative",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "speculative"),
            ev("ScoreStart", "a0", "t1", 1, 12, "speculative"),
            ev("ScoreReturn", "a0", "t1", 1, 25, "speculative"),
            ev("DecisionCommit", "a0", "t1", 1, 26, "speculative"),
            ev("ToolFinish", "a0", "t1", 2, 121, "speculative"),
        ]),
    );
    let mapped = map(&bytes).expect("map lucky speculative trace");
    assert!(check(&mapped, &vulnerable_cfg()).valid);

    let fixed_report = check(&mapped, &fixed_cfg());
    assert!(!fixed_report.valid);
    let f = fixed_report.failure.expect("expected next failure");
    assert_eq!(f.check, "next");
    assert_eq!(f.action, Some("ScoreStart"));
    assert_eq!(f.state, 2);
}

// r[verify tracelab.swarm-core-timing.mapping]
#[test]
fn rejects_malformed_truncated_extra_field_and_out_of_order_traces() {
    assert_eq!(map(b""), Err("trace-byte-bound"));
    assert_eq!(
        map(&vec![b' '; TRACE_MAX_BYTES + 1]),
        Err("trace-byte-bound")
    );

    // Truncated JSON
    let mut valid = repo_file("fixtures/swarm-core/wave_c_0736fdc6_b2_det_clean.json");
    valid.truncate(valid.len() / 2);
    assert_eq!(map(&valid), Err("trace-json-syntax"));

    // Wrong schema
    let wrong_schema = serde_json::to_vec(&json!({
        "schema": "wrong-schema-v0",
        "source_commit": "0736fdc6",
        "scenario": "s",
        "mode": "defer_local_tool",
        "events": [ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool")]
    }))
    .unwrap();
    assert_eq!(map(&wrong_schema), Err("trace-schema"));

    // Extra root field
    let extra_root = serde_json::to_vec(&json!({
        "schema": TRACE_SCHEMA,
        "source_commit": "0736fdc6",
        "scenario": "s",
        "mode": "defer_local_tool",
        "events": [ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool")],
        "extra": true
    }))
    .unwrap();
    assert_eq!(map(&extra_root), Err("trace-root-arity"));

    // Path leak in scenario
    let path_leak = serde_json::to_vec(&json!({
        "schema": TRACE_SCHEMA,
        "source_commit": "0736fdc6",
        "scenario": "/home/user/secret/run",
        "mode": "defer_local_tool",
        "events": [ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool")]
    }))
    .unwrap();
    assert_eq!(map(&path_leak), Err("invalid-scenario"));

    // Empty events
    let empty_events = make_trace("defer_local_tool", json!([]));
    assert_eq!(map(&empty_events), Err("trace-events-bound"));

    // Unknown event kind
    let unknown_kind = make_trace(
        "defer_local_tool",
        json!([ev("Teleport", "a0", "t1", 1, 10, "defer_local_tool")]),
    );
    assert_eq!(map(&unknown_kind), Err("unknown-event-kind"));

    // Extra field on event
    let extra_ev_field = make_trace(
        "defer_local_tool",
        json!([{
            "kind": "ToolStart",
            "agent_id": "a0",
            "task_id": "t1",
            "epoch": 1,
            "ts_ms": 10,
            "mode": "defer_local_tool",
            "unexpected": 1
        }]),
    );
    assert_eq!(map(&extra_ev_field), Err("event-arity"));

    // Invalid identifier (contains slash)
    let bad_id = make_trace(
        "defer_local_tool",
        json!([ev("ToolStart", "a0/evil", "t1", 1, 10, "defer_local_tool")]),
    );
    assert_eq!(map(&bad_id), Err("invalid-agent-id"));

    // Mid-trace mode mismatch
    let mode_mismatch = make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool"),
            ev("ToolFinish", "a0", "t1", 2, 20, "speculative"),
        ]),
    );
    assert_eq!(map(&mode_mismatch), Err("event-mode-mismatch"));

    // Out-of-order timestamps (ts_ms decreases)
    let out_of_order = make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 100, "defer_local_tool"),
            ev("ToolFinish", "a0", "t1", 2, 99, "defer_local_tool"),
        ]),
    );
    assert_eq!(map(&out_of_order), Err("non-monotonic-timestamp"));

    // Duplicate root JSON key
    let dup_root = br#"{"schema":"swarm-core-decision-timing-trace-v1","source_commit":"0736fdc6","scenario":"dup-root","mode":"speculative","mode":"defer_local_tool","events":[{"kind":"ToolStart","agent_id":"a0","task_id":"t1","epoch":1,"ts_ms":10,"mode":"defer_local_tool"}]}"#;
    assert_eq!(map(dup_root), Err("duplicate-json-key"));

    // Duplicate event JSON key
    let dup_event = br#"{"schema":"swarm-core-decision-timing-trace-v1","source_commit":"0736fdc6","scenario":"dup-event","mode":"defer_local_tool","events":[{"kind":"ToolStart","agent_id":"a0","task_id":"t1","epoch":999,"epoch":1,"ts_ms":10,"mode":"defer_local_tool"}]}"#;
    assert_eq!(map(dup_event), Err("duplicate-json-key"));

    // Unicode-escaped duplicate event JSON key ("\u0065poch" == "epoch")
    let dup_escaped = br#"{"schema":"swarm-core-decision-timing-trace-v1","source_commit":"0736fdc6","scenario":"dup-escaped","mode":"defer_local_tool","events":[{"kind":"ToolStart","agent_id":"a0","task_id":"t1","\u0065poch":999,"epoch":1,"ts_ms":10,"mode":"defer_local_tool"}]}"#;
    assert_eq!(map(dup_escaped), Err("duplicate-json-key"));
}

// r[verify tracelab.swarm-core-timing.checker]
#[test]
fn catches_forged_epochs_overlapping_inflight_and_lost_tool_completions() {
    let fixed = fixed_cfg();

    // 1. Forged epoch jump on ToolStart (0 -> 5 instead of 1)
    let forged_jump = map(&make_trace(
        "defer_local_tool",
        json!([ev("ToolStart", "a0", "t1", 5, 10, "defer_local_tool")]),
    ))
    .unwrap();
    let r = check(&forged_jump, &fixed);
    assert!(!r.valid);
    assert_eq!(r.failure.unwrap().check, "next");

    // 2. Forged stale epoch on ScoreStart after ToolFinish -> violates Next AND ToolCompletionNeverLost
    let forged_score_epoch = map(&make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool"),
            ev("ToolFinish", "a0", "t1", 2, 120, "defer_local_tool"),
            ev("ScoreStart", "a0", "t1", 1, 121, "defer_local_tool"),
        ]),
    ))
    .unwrap();
    let r = check(&forged_score_epoch, &fixed);
    assert!(!r.valid);
    assert!(
        r.invariant_violations
            .iter()
            .any(|v| v.invariant == Some("ToolCompletionNeverLost"))
    );

    // 3. Forged DecisionCommit committing a stale epoch -> violates Next
    let forged_commit = map(&make_trace(
        "speculative",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "speculative"),
            ev("ScoreStart", "a0", "t1", 1, 12, "speculative"),
            ev("ToolFinish", "a0", "t1", 2, 120, "speculative"),
            ev("ScoreReturn", "a0", "t1", 1, 130, "speculative"),
            ev("DecisionCommit", "a0", "t1", 1, 131, "speculative"),
        ]),
    ))
    .unwrap();
    let r = check(&forged_commit, &vulnerable_cfg());
    assert!(!r.valid);
    assert_eq!(r.failure.as_ref().unwrap().action, Some("DecisionCommit"));
    assert!(
        r.invariant_violations
            .iter()
            .any(|v| v.invariant == Some("ToolCompletionNeverLost"))
    );

    // 4. Forged StaleDrop lying about epoch to hide NoLocalToolStaleDrop -> STILL caught by BOTH!
    let forged_stale_mask = map(&make_trace(
        "speculative",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "speculative"),
            ev("ScoreStart", "a0", "t1", 1, 12, "speculative"),
            ev("ToolFinish", "a0", "t1", 2, 120, "speculative"),
            ev("ScoreReturn", "a0", "t1", 1, 130, "speculative"),
            ev("StaleDrop", "a0", "t1", 2, 131, "speculative"),
        ]),
    ))
    .unwrap();
    let r = check(&forged_stale_mask, &vulnerable_cfg());
    assert!(!r.valid);
    assert_eq!(r.failure.as_ref().unwrap().action, Some("StaleDrop"));
    assert!(
        r.invariant_violations
            .iter()
            .any(|v| v.invariant == Some("NoLocalToolStaleDrop"))
    );

    // 5. Overlapping double ScoreStart -> violates Next AND SingleInFlightDecisionPerTask
    let double_score = map(&make_trace(
        "defer_local_tool",
        json!([
            ev("ScoreStart", "a0", "t1", 0, 10, "defer_local_tool"),
            ev("ScoreStart", "a0", "t1", 0, 11, "defer_local_tool"),
        ]),
    ))
    .unwrap();
    let r = check(&double_score, &fixed);
    assert!(!r.valid);
    assert!(
        r.invariant_violations
            .iter()
            .any(|v| v.invariant == Some("SingleInFlightDecisionPerTask"))
    );

    // 6. Lost tool completion (second ToolStart before incorporating ToolFinish)
    let lost_tool = map(&make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool"),
            ev("ToolFinish", "a0", "t1", 2, 120, "defer_local_tool"),
            ev("ToolStart", "a0", "t1", 3, 125, "defer_local_tool"),
        ]),
    ))
    .unwrap();
    let r = check(&lost_tool, &fixed);
    assert!(!r.valid);
    assert!(
        r.invariant_violations
            .iter()
            .any(|v| v.invariant == Some("ToolCompletionNeverLost"))
    );

    // 7. InboxArrival refused when AllowExternalInbox = FALSE
    let mut no_inbox_cfg = fixed.clone();
    no_inbox_cfg.allow_external_inbox = false;
    let inbox_trace = map(&repo_file(
        "fixtures/swarm-core/wave_c_0736fdc6_b3_prod_external_inbox_clean.json",
    ))
    .unwrap();
    let r = check(&inbox_trace, &no_inbox_cfg);
    assert!(!r.valid);
    assert_eq!(r.failure.unwrap().action, Some("InboxArrival"));

    // 8. Missing ToolFinish before a second ToolStart (ToolStart(1) -> ToolStart(2))
    let double_tool_start = map(&make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool"),
            ev("ToolStart", "a0", "t1", 2, 20, "defer_local_tool"),
        ]),
    ))
    .unwrap();
    let r = check(&double_tool_start, &fixed);
    assert!(!r.valid);
    let f = r.failure.unwrap();
    assert_eq!(f.check, "next");
    assert_eq!(f.action, Some("ToolStart"));
    assert_eq!(f.state, 2);

    // 9. Orphan ToolFinish without prior ToolStart
    let orphan_tool_finish = map(&make_trace(
        "defer_local_tool",
        json!([ev("ToolFinish", "a0", "t1", 1, 10, "defer_local_tool")]),
    ))
    .unwrap();
    let r = check(&orphan_tool_finish, &fixed);
    assert!(!r.valid);
    let f = r.failure.unwrap();
    assert_eq!(f.check, "next");
    assert_eq!(f.action, Some("ToolFinish"));
    assert_eq!(f.state, 1);

    // 10. Regressing epoch on ToolFinish (ToolStart(1) -> ToolFinish(0))
    let regressing_finish = map(&make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 10, "defer_local_tool"),
            ev("ToolFinish", "a0", "t1", 0, 120, "defer_local_tool"),
        ]),
    ))
    .unwrap();
    let r = check(&regressing_finish, &fixed);
    assert!(!r.valid);
    let f = r.failure.unwrap();
    assert_eq!(f.check, "next");
    assert_eq!(f.action, Some("ToolFinish"));
    assert_eq!(f.state, 2);

    // 11. Arbitrary large positive thermal drift (+50_000 ms tool, +120_000 ms score) —
    //     no hardcoded 111ms timing assumption: passes in fixed mode, caught in vulnerable race.
    let thermal_clean = map(&make_trace(
        "defer_local_tool",
        json!([
            ev("ToolStart", "a0", "t1", 1, 1_000, "defer_local_tool"),
            ev("ToolFinish", "a0", "t1", 2, 51_000, "defer_local_tool"),
            ev("ScoreStart", "a0", "t1", 2, 51_001, "defer_local_tool"),
            ev("ScoreReturn", "a0", "t1", 2, 171_001, "defer_local_tool"),
            ev("DecisionCommit", "a0", "t1", 2, 171_002, "defer_local_tool"),
        ]),
    ))
    .unwrap();
    assert!(check(&thermal_clean, &fixed).valid);

    let thermal_race = map(&make_trace(
        "speculative",
        json!([
            ev("ToolStart", "a0", "t1", 1, 1_000, "speculative"),
            ev("ScoreStart", "a0", "t1", 1, 1_005, "speculative"),
            ev("ToolFinish", "a0", "t1", 2, 51_000, "speculative"),
            ev("ScoreReturn", "a0", "t1", 1, 171_001, "speculative"),
            ev("StaleDrop", "a0", "t1", 1, 171_002, "speculative"),
        ]),
    ))
    .unwrap();
    let r = check(&thermal_race, &vulnerable_cfg());
    assert!(!r.valid);
    assert_eq!(r.failure.unwrap().invariant, Some("NoLocalToolStaleDrop"));
}

// r[verify tracelab.swarm-core-timing.checker]
#[test]
fn mapping_and_checking_are_byte_identical_across_repeated_runs() {
    let bytes = repo_file("fixtures/swarm-core/wave_c_0736fdc6_b3_prod_clean.json");
    let cfg = fixed_cfg();

    let run1_mapped = map(&bytes).unwrap();
    let run2_mapped = map(&bytes).unwrap();
    let sample1 = serde_json::to_vec(&run1_mapped.to_dive_trace_json()).unwrap();
    let sample2 = serde_json::to_vec(&run2_mapped.to_dive_trace_json()).unwrap();
    assert_eq!(sample1, sample2);

    let report1 = serde_json::to_vec_pretty(&check(&run1_mapped, &cfg).to_json()).unwrap();
    let report2 = serde_json::to_vec_pretty(&check(&run2_mapped, &cfg).to_json()).unwrap();
    assert_eq!(report1, report2);
    assert!(!String::from_utf8_lossy(&sample1).contains("/home/"));
    assert!(!String::from_utf8_lossy(&report1).contains("/home/"));
}

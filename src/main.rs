#![forbid(unsafe_code)]

mod checker;
mod cohort;
mod egglog_latent_spans;
mod factory;
mod mapping;
mod otel;
mod packed;
mod perfetto;
mod probe_join;
mod swarm_core;
mod trajectory_store;

use trace_lab::{common, nwsp1, nwsp1_diff};

use std::ffi::{OsStr, OsString};
use std::fs::{DirBuilder, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

const USAGE: &str = "usage:\n  trace-lab {validate-aspen-read-window|validate-aspen-guard-control} CAPTURE CAPTURE_B3 MODEL MODEL_B3 CONFIG CONFIG_B3 DIVE DIVE_B3 NEW_OUTPUT_DIR\n  trace-lab validate-swarm-core-timing TRACE TRACE_B3 MODEL MODEL_B3 CONFIG CONFIG_B3 NEW_OUTPUT_DIR\n  trace-lab trace-cohort-benchmark [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab factory-health-capture [--enable-capture] [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab otel-store-benchmark [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab probe-span-join [--enable-tracing] [--enable-usdt] [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab perfetto-browse-compare [--enable-export] [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab compare-trajectory-store [--enable-benchmark] [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab egglog-latent-spans [--enable-experiment] [--input FILE] [--input-b3 DIGEST] --out NEW_DIR\n  trace-lab validate-nwsp1-trace --input FILE [--input-b3 DIGEST] [--max-wire-bytes N] [--strict-u1] --out NEW_DIR\n  trace-lab diff-nwsp1-episodes --baseline FILE [--baseline-b3 DIGEST] --candidate FILE [--candidate-b3 DIGEST] [--baseline-label LABEL] [--candidate-label LABEL] [--max-wire-bytes N] [--strict-u1] [--min-distinctness-bp N] --out NEW_DIR";
const MODEL_MAX_BYTES: usize = 32 * 1024;
const CONFIG_MAX_BYTES: usize = 4 * 1024;
const CHECKER_MAX_BYTES: usize = 128 * 1024 * 1024;

type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

fn main() -> ExitCode {
    match request() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("trace-lab: {error}");
            ExitCode::from(2)
        }
    }
}

fn request() -> Result<u8> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_ref().and_then(|value| value.to_str()) {
        Some("validate-aspen-read-window") => request_aspen(args, mapping::Arm::Observed),
        Some("validate-aspen-guard-control") => request_aspen(args, mapping::Arm::GuardControl),
        Some("validate-swarm-core-timing") => request_swarm_core(args),
        Some("trace-cohort-benchmark") => request_trace_cohort(args),
        Some("factory-health-capture") => request_factory_capture(args),
        Some("otel-store-benchmark") => request_otel_benchmark(args),
        Some("probe-span-join") => request_probe_join(args),
        Some("perfetto-browse-compare") => request_perfetto_compare(args),
        Some("compare-trajectory-store") => request_compare_trajectory_store(args),
        Some("egglog-latent-spans") => request_egglog_latent_spans(args),
        Some("validate-nwsp1-trace") => request_validate_nwsp1_trace(args),
        Some("diff-nwsp1-episodes") => request_diff_nwsp1_episodes(args),
        _ => Err(USAGE.into()),
    }
}

fn request_aspen(args: impl Iterator<Item = OsString>, arm: mapping::Arm) -> Result<u8> {
    let [
        capture,
        capture_digest,
        model,
        model_digest,
        config,
        config_digest,
        dive,
        dive_digest,
        out,
    ]: [OsString; 9] = args
        .take(10)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| USAGE)?;
    let capture = selected_bytes(&capture, &capture_digest, mapping::CAPTURE_MAX_BYTES)?;
    let model = selected_bytes(&model, &model_digest, MODEL_MAX_BYTES)?;
    let config = selected_bytes(&config, &config_digest, CONFIG_MAX_BYTES)?;
    let binary = selected_checker(&dive, &dive_digest)?;

    // A fresh, private directory prevents stale reports or overwriting an earlier run.
    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;
    std::fs::write(root.join("capture.preserves"), &capture)?;
    std::fs::write(root.join(checker::MODEL), model)?;
    std::fs::write(root.join(checker::CONFIG), config)?;
    let mut result = json!({
        "schema": "trace-lab.aspen-read-window-check.v1",
        "arm": arm.name(),
        "capture_blake3": capture_digest.to_str(),
        "model_blake3": model_digest.to_str(),
        "config_blake3": config_digest.to_str(),
        "checker_blake3": dive_digest.to_str(),
        "selected_checker_revision": checker::DIVE_REVISION,
        "checker_argv": checker::ARGV,
        "checker_timeout_ms": checker::TIMEOUT_MS,
        "checker_stream_max_bytes": checker::STREAM_MAX_BYTES,
        "scope": "selected finite sample only; not source authentication, replay, or qualification"
    });
    let sample = match mapping::map(&capture, arm) {
        Ok(sample) => serde_json::to_vec(&sample)?,
        Err(issue) => return finish(&root, &mut result, "mapping-unsupported", Some(issue), 3),
    };
    result["sample_blake3"] = json!(blake3::hash(&sample).to_hex().as_str());
    std::fs::write(root.join(checker::TRACE), sample)?;

    // Linux gives the child the already-opened file whose bytes were measured.
    let program = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        binary.as_raw_fd()
    ));
    let output = match checker::run(program, root.clone()) {
        Ok(output) => output,
        Err(error) => {
            eprintln!("checker: {error}");
            return finish(
                &root,
                &mut result,
                "checker-error",
                Some("runner-failure"),
                2,
            );
        }
    };
    drop(binary);
    result["checker_exit"] = json!(output.exit_code);
    result["checker_signal"] = json!(output.signal);
    result["checker_stdout_observed_bytes"] = json!(output.stdout.observed_bytes);
    result["checker_stderr_observed_bytes"] = json!(output.stderr.observed_bytes);
    result["checker_stdout_blake3"] = json!(blake3::hash(&output.stdout.bytes).to_hex().as_str());
    result["checker_stderr_blake3"] = json!(blake3::hash(&output.stderr.bytes).to_hex().as_str());
    std::fs::write(root.join("dive.stdout"), &output.stdout.bytes)?;
    std::fs::write(root.join("dive.stderr"), &output.stderr.bytes)?;
    match checker::classify(&output) {
        Ok("valid") => finish(&root, &mut result, "valid", None, 0),
        Ok("invalid") => finish(&root, &mut result, "invalid", None, 1),
        Ok("unsupported") => finish(&root, &mut result, "checker-unsupported", None, 3),
        Ok(_) => Err("unhandled-checker-result".into()),
        Err(issue) => finish(&root, &mut result, "checker-error", Some(issue), 2),
    }
}

fn request_swarm_core(args: impl Iterator<Item = OsString>) -> Result<u8> {
    let [
        trace_path,
        trace_digest,
        model_path,
        model_digest,
        config_path,
        config_digest,
        out,
    ]: [OsString; 7] = args
        .take(8)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| USAGE)?;
    let trace_bytes = selected_bytes(
        &trace_path,
        &trace_digest,
        swarm_core::mapping::TRACE_MAX_BYTES,
    )?;
    let model_bytes = selected_bytes(&model_path, &model_digest, MODEL_MAX_BYTES)?;
    let config_bytes = selected_bytes(&config_path, &config_digest, CONFIG_MAX_BYTES)?;

    swarm_core::checker::validate_model(&model_bytes)?;
    let model_cfg = swarm_core::checker::parse_config(&config_bytes)?;

    // A fresh, private directory prevents stale reports or overwriting an earlier run.
    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;
    std::fs::write(root.join("trace.json"), &trace_bytes)?;
    std::fs::write(root.join(swarm_core::checker::MODEL), &model_bytes)?;
    std::fs::write(root.join(swarm_core::checker::CONFIG), &config_bytes)?;

    let mut result = json!({
        "schema": "trace-lab.swarm-core-decision-timing-check.v1",
        "trace_blake3": trace_digest.to_str(),
        "model_blake3": model_digest.to_str(),
        "config_blake3": config_digest.to_str(),
        "config_defer_for_local_tool": model_cfg.defer_for_local_tool,
        "config_allow_external_inbox": model_cfg.allow_external_inbox,
        "config_max_epoch": model_cfg.max_epoch,
        "scope": "selected finite swarm-core timing behavior only; not full runtime qualification"
    });

    let mapped = match swarm_core::mapping::map(&trace_bytes) {
        Ok(mapped) => mapped,
        Err(issue) => return finish(&root, &mut result, "mapping-unsupported", Some(issue), 3),
    };
    let sample_bytes = serde_json::to_vec(&mapped.to_dive_trace_json())?;
    result["source_commit"] = json!(mapped.source_commit);
    result["scenario"] = json!(mapped.scenario);
    result["trace_mode"] = json!(mapped.mode.as_str());
    result["trace_mode_defers_for_local_tool"] = json!(mapped.mode.defers_for_local_tool());
    result["event_count"] = json!(mapped.events.len());
    result["state_count"] = json!(mapped.states.len());
    result["sample_blake3"] = json!(blake3::hash(&sample_bytes).to_hex().as_str());
    std::fs::write(root.join(swarm_core::checker::TRACE), &sample_bytes)?;

    let report = swarm_core::checker::check(&mapped, &model_cfg);
    let report_bytes = serde_json::to_vec_pretty(&report.to_json())?;
    result["check_report_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["invariant_violation_count"] = json!(report.invariant_violations.len());
    std::fs::write(root.join(swarm_core::checker::REPORT), &report_bytes)?;

    if report.valid {
        finish(&root, &mut result, "valid", None, 0)
    } else {
        let issue = report
            .failure
            .as_ref()
            .and_then(|f| f.invariant.or(Some(f.check)));
        finish(&root, &mut result, "invalid", issue, 1)
    }
}

// r[impl tracelab.failed-trace-cohort.benchmark]
fn request_trace_cohort(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, cohort::COHORT_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (cohort::DEFAULT_COHORT_FIXTURE.to_vec(), "embedded-default"),
    };

    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    // A fresh, private directory prevents stale reports or overwriting an earlier run.
    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.failed-trace-cohort-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "production_capture_enabled": false,
        "scope": "bounded local failed-trace curation and matched-budget cohort comparison; not a hosted dashboard, production capture, or runtime qualification"
    });

    let bundle = match cohort::parse_bundle(&input_bytes) {
        Ok(bundle) => bundle,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = cohort::evaluate(&bundle);
    let comparison_bytes = serde_json::to_vec_pretty(&eval.comparison_json())?;
    let search_index_bytes = serde_json::to_vec_pretty(&eval.search_index.to_json())?;
    let summary_bytes = eval.render_summary_md().into_bytes();

    std::fs::write(root.join("cohort_comparison.json"), &comparison_bytes)?;
    std::fs::write(root.join("search_index.json"), &search_index_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["default_off"] = json!(eval.default_off);
    result["production_capture_enabled"] = json!(eval.production_capture_enabled);
    result["pinned_commits"] = json!(eval.pinned_commits);
    result["replay_boundary_note"] = json!(eval.replay_boundary_note);
    result["split_isolated"] = json!(eval.split_isolation.isolated);
    result["budget_matched"] = json!(eval.budget_matched);
    result["eval_suite_matched"] = json!(eval.eval_suite_matched);
    result["quarantined_rows"] = json!(eval.split_isolation.quarantined_row_ids.len());
    result["outcome_classification"] = json!(
        eval.curated_vs_control
            .as_ref()
            .map(|d| d.outcome_classification)
    );
    result["cohort_comparison_blake3"] = json!(blake3::hash(&comparison_bytes).to_hex().as_str());
    result["search_index_blake3"] = json!(blake3::hash(&search_index_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

// r[impl tracelab.factory-health-capture.default-off]
fn request_factory_capture(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut enable_capture = false;
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--enable-capture") => {
                if enable_capture {
                    return Err("duplicate --enable-capture flag".into());
                }
                enable_capture = true;
            }
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    if !enable_capture {
        DirBuilder::new().mode(0o700).create(&out)?;
        let root = Path::new(&out).canonicalize()?;
        let mut result = json!({
            "schema": "trace-lab.factory-health-capture-run.v1",
            "default_off": true,
            "capture_enabled": false,
            "production_capture_enabled": false,
            "captured_runs": 0,
            "retained_bodies": 0,
            "scope": "default-off coding-agent capture; pass --enable-capture to opt in for a bounded local run"
        });
        return finish(&root, &mut result, "capture-disabled", None, 0);
    }

    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, factory::FACTORY_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (
            factory::DEFAULT_FACTORY_FIXTURE.to_vec(),
            "embedded-default",
        ),
    };
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.factory-health-capture-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "capture_enabled": true,
        "production_capture_enabled": false,
        "scope": "bounded opt-in local coding-agent capture and non-gating factory-health report; separate from trace-lab#1, trace-lab#3, and kiln#56/#91"
    });

    let bundle = match factory::parse_bundle(&input_bytes) {
        Ok(b) => b,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = factory::evaluate(&bundle);
    let store_bytes = serde_json::to_vec_pretty(&eval.retained_store_json())?;
    let health_bytes = serde_json::to_vec_pretty(&eval.factory_health_json())?;
    let summary_bytes = eval.render_summary_md().into_bytes();

    for artifact in [&store_bytes, &health_bytes, &summary_bytes] {
        common::assert_no_home_leak(artifact)?;
    }

    std::fs::write(root.join("retained_store.json"), &store_bytes)?;
    std::fs::write(root.join("factory_health.json"), &health_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["default_off"] = json!(eval.default_off);
    result["production_capture_enabled"] = json!(eval.production_capture_enabled);
    result["captured_runs"] = json!(eval.total_runs);
    result["retained_bodies"] = json!(eval.retained_entries.len());
    result["round_trip_verified"] = json!(eval.round_trip_verified);
    result["round_trip_mismatches"] = json!(eval.round_trip_mismatches);
    result["total_redactions"] = json!(eval.total_redactions.total());
    result["unredacted_leak_count"] = json!(eval.unredacted_leak_count);
    result["retained_store_blake3"] = json!(blake3::hash(&store_bytes).to_hex().as_str());
    result["factory_health_blake3"] = json!(blake3::hash(&health_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

// r[impl tracelab.otel-store-benchmark.search-latency]
fn request_otel_benchmark(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, otel::OTEL_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (otel::DEFAULT_OTEL_FIXTURE.to_vec(), "embedded-default"),
    };
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.otel-store-benchmark-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "production_capture_enabled": false,
        "hosted_saas_used": false,
        "scope": "bounded default-off local self-hosted OTel GenAI store and Layout A vs Layout B storage benchmark; zero hosted SaaS"
    });

    let bundle = match otel::parse_bundle(&input_bytes) {
        Ok(b) => b,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = otel::evaluate(&bundle);
    let report_bytes = serde_json::to_vec_pretty(&eval.report_json())?;
    let spans_bytes = serde_json::to_vec_pretty(&eval.otlp_spans_json)?;
    let layout_b_bytes = serde_json::to_vec_pretty(&eval.layout_b_manifest_json)?;
    let summary_bytes = eval.render_summary_md().into_bytes();

    for artifact in [&report_bytes, &spans_bytes, &layout_b_bytes, &summary_bytes] {
        common::assert_no_home_leak(artifact)?;
    }

    std::fs::write(root.join("otel_benchmark.json"), &report_bytes)?;
    std::fs::write(root.join("otlp_spans.json"), &spans_bytes)?;
    std::fs::write(root.join("layout_b_manifest.json"), &layout_b_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["default_off"] = json!(eval.default_off);
    result["production_capture_enabled"] = json!(eval.production_capture_enabled);
    result["hosted_saas_used"] = json!(eval.hosted_saas_used);
    result["target_store"] = json!(eval.target_store);
    result["semantic_conventions_genai_rev"] = json!(eval.semantic_conventions_genai_rev);
    result["spans_exported"] = json!(eval.spans_exported);
    result["spans_ingested"] = json!(eval.spans_ingested);
    result["spans_dropped"] = json!(eval.spans_dropped);
    result["truncated_records_count"] = json!(eval.truncated_records.len());
    result["issue_1_full_trial_bodies_recoverable"] =
        json!(eval.issue_1_full_trial_bodies_recoverable);
    result["raw_ratio_a_over_b"] = json!(eval.raw_ratio_a_over_b);
    result["compressed_ratio_a_over_b"] = json!(eval.compressed_ratio_a_over_b);
    result["calls_rebuilt_exact"] = json!(eval.calls_rebuilt_exact);
    result["calls_checked_for_rebuild"] = json!(eval.calls_checked_for_rebuild);
    result["otel_benchmark_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["otlp_spans_blake3"] = json!(blake3::hash(&spans_bytes).to_hex().as_str());
    result["layout_b_manifest_blake3"] = json!(blake3::hash(&layout_b_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

// r[impl tracelab.probe-span-join.default-off-protocol]
fn request_probe_join(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut enable_tracing = false;
    let mut enable_usdt = false;
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--enable-tracing") => {
                if enable_tracing {
                    return Err("duplicate --enable-tracing flag".into());
                }
                enable_tracing = true;
            }
            Some("--enable-usdt") => {
                if enable_usdt {
                    return Err("duplicate --enable-usdt flag".into());
                }
                enable_usdt = true;
            }
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    if !enable_tracing && !enable_usdt {
        DirBuilder::new().mode(0o700).create(&out)?;
        let root = Path::new(&out).canonicalize()?;
        let mut result = json!({
            "schema": "trace-lab.probe-span-join-run.v1",
            "default_off": true,
            "tracing_export_enabled": false,
            "usdt_probes_enabled": false,
            "production_capture_enabled": false,
            "scope": "default-off tracing/USDT probe joiner; pass --enable-tracing (no-root) and/or --enable-usdt to run"
        });
        return finish(&root, &mut result, "capture-disabled", None, 0);
    }

    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, probe_join::PROBE_JOIN_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (
            probe_join::DEFAULT_PROBE_JOIN_FIXTURE.to_vec(),
            "embedded-default",
        ),
    };
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.probe-span-join-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "tracing_export_enabled": enable_tracing,
        "usdt_probes_enabled": enable_usdt,
        "production_capture_enabled": false,
        "scope": "bounded default-off Rust tracing span and optional USDT/bpftrace probe join over shared (run_id, step_id)"
    });

    let bundle = match probe_join::parse_bundle(&input_bytes) {
        Ok(b) => b,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = probe_join::evaluate(
        &bundle,
        probe_join::JoinFlags {
            enable_tracing,
            enable_usdt,
        },
    );
    let report_bytes = serde_json::to_vec_pretty(&eval.report_json())?;
    let trace_bytes = serde_json::to_vec_pretty(&eval.perfetto_trace_json)?;
    let summary_bytes = eval.render_summary_md().into_bytes();

    for artifact in [&report_bytes, &trace_bytes, &summary_bytes] {
        common::assert_no_home_leak(artifact)?;
    }

    std::fs::write(root.join("join_report.json"), &report_bytes)?;
    std::fs::write(root.join("tracing_spans.pftrace.json"), &trace_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["workload_name"] = json!(eval.workload_name);
    result["usdt_active"] = json!(eval.usdt_active);
    result["usdt_status"] = json!(eval.usdt_status);
    result["join_correctness_passed"] = json!(eval.join_correctness_passed);
    result["join_completeness_rate"] = json!(eval.join_completeness_rate);
    result["tracing_conservation_exact"] = json!(eval.tracing_conservation_exact);
    result["usdt_conservation_exact"] = json!(eval.usdt_conservation_exact);
    result["join_report_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["tracing_spans_blake3"] = json!(blake3::hash(&trace_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

// r[impl tracelab.perfetto-browse-compare.export]
fn request_perfetto_compare(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut enable_export = false;
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--enable-export") => {
                if enable_export {
                    return Err("duplicate --enable-export flag".into());
                }
                enable_export = true;
            }
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    if !enable_export {
        DirBuilder::new().mode(0o700).create(&out)?;
        let root = Path::new(&out).canonicalize()?;
        let mut result = json!({
            "schema": "trace-lab.perfetto-browse-compare-run.v1",
            "default_off": true,
            "exporter_enabled": false,
            "hosted_upload_required": false,
            "scope": "default-off local Perfetto trace exporter and browse-surface comparison; pass --enable-export to run"
        });
        return finish(&root, &mut result, "export-disabled", None, 0);
    }

    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, perfetto::PERFETTO_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (
            perfetto::DEFAULT_PERFETTO_FIXTURE.to_vec(),
            "embedded-default",
        ),
    };
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.perfetto-browse-compare-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "exporter_enabled": true,
        "hosted_upload_required": false,
        "scope": "bounded local Perfetto-format browse view export and comparison against self-hosted Phoenix (#3) and CLI/JSONL; zero cloud upload"
    });

    let bundle = match perfetto::parse_bundle(&input_bytes) {
        Ok(b) => b,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = perfetto::evaluate(&bundle);
    let report_bytes = serde_json::to_vec_pretty(&eval.report_json())?;
    let trace_bytes = eval.perfetto_trace_bytes.clone();
    let summary_bytes = eval.render_summary_md().into_bytes();

    for artifact in [&report_bytes, &trace_bytes, &summary_bytes] {
        common::assert_no_home_leak(artifact)?;
    }

    std::fs::write(root.join("browse_comparison.json"), &report_bytes)?;
    std::fs::write(root.join("trace.perfetto.json"), &trace_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["run_id"] = json!(eval.run_id);
    result["known_failed_step_id"] = json!(eval.known_failed_step_id);
    result["trace_event_schema_valid"] = json!(eval.trace_event_schema_valid);
    result["failed_step_locatable_in_perfetto"] = json!(eval.failed_step_locatable_in_perfetto);
    result["perfetto_on_disk_bytes"] = json!(eval.perfetto_on_disk_bytes);
    result["browse_comparison_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["trace_perfetto_blake3"] = json!(blake3::hash(&trace_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

// r[impl tracelab.trajectory-store.default-off]
// r[impl tracelab.trajectory-store.reconstruction]
// r[impl tracelab.trajectory-store.search-parity]
fn request_compare_trajectory_store(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut enable_benchmark = false;
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--enable-benchmark") => {
                if enable_benchmark {
                    return Err("duplicate --enable-benchmark flag".into());
                }
                enable_benchmark = true;
            }
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    let config = trajectory_store::TrajectoryStoreConfig {
        enabled: enable_benchmark,
        ..trajectory_store::TrajectoryStoreConfig::default()
    };

    if !config.enabled {
        DirBuilder::new().mode(0o700).create(&out)?;
        let root = Path::new(&out).canonicalize()?;
        let mut result = json!({
            "schema": "trace-lab.trajectory-store-benchmark-run.v1",
            "default_off": true,
            "enabled": false,
            "production_capture_enabled": false,
            "hosted_saas_used": false,
            "total_calls": 0,
            "reconstructed_calls": 0,
            "scope": "default-off reference-linked TrajectoryStore benchmark; pass --enable-benchmark to opt in"
        });
        return finish(&root, &mut result, "benchmark-disabled", None, 0);
    }

    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, trajectory_store::TRAJECTORY_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (
            trajectory_store::DEFAULT_TRAJECTORY_FIXTURE.to_vec(),
            "embedded-default",
        ),
    };
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.trajectory-store-benchmark-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "enabled": true,
        "production_capture_enabled": false,
        "hosted_saas_used": false,
        "scope": "bounded default-off local reference-linked TrajectoryStore vs full-span OTel GenAI and JSONL benchmark on 200+ turn traces"
    });

    let bundle = match trajectory_store::parse_bundle(&input_bytes) {
        Ok(b) => b,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = trajectory_store::evaluate_with_config(&bundle, &config);
    let report_bytes = serde_json::to_vec_pretty(&eval.report_json())?;
    let manifest_bytes = serde_json::to_vec_pretty(&eval.manifest_json)?;
    let summary_bytes = eval.render_summary_md().into_bytes();
    let timing_bytes = serde_json::to_vec_pretty(&eval.timing_telemetry_json())?;

    for artifact in [
        &report_bytes,
        &manifest_bytes,
        &summary_bytes,
        &timing_bytes,
    ] {
        common::assert_no_home_leak(artifact)?;
    }

    std::fs::write(root.join("trajectory_comparison.json"), &report_bytes)?;
    std::fs::write(root.join("trajectory_store_manifest.json"), &manifest_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;
    std::fs::write(root.join("timing_telemetry.json"), &timing_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["default_off"] = json!(eval.default_off);
    result["production_capture_enabled"] = json!(eval.production_capture_enabled);
    result["hosted_saas_used"] = json!(eval.hosted_saas_used);
    result["total_turns"] = json!(eval.total_turns);
    result["branch_count"] = json!(eval.branch_count);
    result["total_calls"] = json!(eval.total_calls);
    result["reconstructed_calls"] = json!(eval.reconstructed_calls);
    result["sha256_verified_calls"] = json!(eval.sha256_verified_calls);
    result["mismatch_count"] = json!(eval.mismatch_count);
    result["otel_raw_bytes"] = json!(eval.otel_raw_bytes);
    result["jsonl_raw_bytes"] = json!(eval.jsonl_raw_bytes);
    result["trajectory_store_data_raw_bytes"] = json!(eval.trajectory_store_data_raw_bytes);
    result["trajectory_store_total_raw_bytes"] = json!(eval.trajectory_store_total_raw_bytes);
    result["raw_ratio_otel_over_trajectory_store_data"] =
        json!(eval.raw_ratio_otel_over_trajectory_store_data);
    result["negative_controls_all_passed"] = json!(eval.negative_controls_all_passed);
    result["trajectory_comparison_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["trajectory_store_manifest_blake3"] =
        json!(blake3::hash(&manifest_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

fn request_egglog_latent_spans(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut enable_experiment = false;
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--enable-experiment") => {
                if enable_experiment {
                    return Err("duplicate --enable-experiment flag".into());
                }
                enable_experiment = true;
            }
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let out = out_path.ok_or(USAGE)?;
    if !enable_experiment {
        DirBuilder::new().mode(0o700).create(&out)?;
        let root = Path::new(&out).canonicalize()?;
        let mut result = json!({
            "schema": "trace-lab.egglog-latent-spans-run.v1",
            "default_off": true,
            "enabled": false,
            "production_capture_enabled": false,
            "joined_steps": 0,
            "scope": "default-off egglog_saturation_span and latent_packet_span joiner; pass --enable-experiment to opt in"
        });
        return finish(&root, &mut result, "experiment-disabled", None, 0);
    }

    let (input_bytes, input_source) = match &input_path {
        Some(path) => (
            read_bounded_regular_file(path, egglog_latent_spans::EGGLOG_LATENT_INPUT_MAX_BYTES)?,
            "file",
        ),
        None => (
            egglog_latent_spans::DEFAULT_EGGLOG_LATENT_FIXTURE.to_vec(),
            "embedded-default",
        ),
    };
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.egglog-latent-spans-run.v1",
        "input_source": input_source,
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "default_off": true,
        "enabled": true,
        "production_capture_enabled": false,
        "scope": "bounded default-off deterministic egglog_saturation_span and latent_packet_span join & invariant verifier vs GPU decode spans"
    });

    let bundle = match egglog_latent_spans::parse_bundle(&input_bytes) {
        Ok(b) => b,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let eval = egglog_latent_spans::evaluate(&bundle);
    let report_bytes = serde_json::to_vec_pretty(&eval.report_json())?;
    let perfetto_bytes = serde_json::to_vec_pretty(&eval.perfetto_trace_json)?;
    let summary_bytes = eval.render_summary_md().into_bytes();

    for artifact in [&report_bytes, &perfetto_bytes, &summary_bytes] {
        egglog_latent_spans::assert_no_host_or_ip_leak(artifact)?;
    }

    std::fs::write(root.join("span_join_report.json"), &report_bytes)?;
    std::fs::write(root.join("spans.perfetto.json"), &perfetto_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["experiment_id"] = json!(eval.experiment_id);
    result["default_off"] = json!(eval.default_off);
    result["production_capture_enabled"] = json!(eval.production_capture_enabled);
    result["egglog_span_count"] = json!(eval.egglog_span_count);
    result["latent_span_count"] = json!(eval.latent_span_count);
    result["gpu_span_count"] = json!(eval.gpu_span_count);
    result["joined_steps"] = json!(eval.joined_steps.len());
    result["joined_egglog_gpu_steps"] = json!(eval.joined_egglog_gpu_steps);
    result["joined_latent_gpu_steps"] = json!(eval.joined_latent_gpu_steps);
    result["conservation_exact"] = json!(eval.conservation_exact);
    result["all_wire_bytes_256"] = json!(eval.all_wire_bytes_256);
    result["egglog_cpu_ms_min"] = json!(eval.egglog_cpu_ms_min);
    result["egglog_cpu_ms_max"] = json!(eval.egglog_cpu_ms_max);
    result["aggregate_egglog_cpu_to_gpu_ratio"] = json!(eval.aggregate_egglog_cpu_to_gpu_ratio);
    result["aggregate_gpu_over_egglog_cpu_factor"] =
        json!(eval.aggregate_gpu_over_egglog_cpu_factor);
    result["caught_beyond_fuzz_count"] = json!(eval.caught_beyond_fuzz_count);
    result["max_bytecode_reduction_pct"] = json!(eval.max_bytecode_reduction_pct);
    result["cf_flips_verified_count"] = json!(eval.cf_flips_verified_count);
    result["negative_controls_all_passed"] = json!(eval.negative_controls_all_passed);
    result["span_join_report_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["spans_perfetto_blake3"] = json!(blake3::hash(&perfetto_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if eval.valid {
        finish(&root, &mut result, "completed", None, 0)
    } else {
        finish(&root, &mut result, "invalid", eval.primary_issue, 1)
    }
}

fn request_validate_nwsp1_trace(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut input_path: Option<OsString> = None;
    let mut input_digest: Option<OsString> = None;
    let mut out_path: Option<OsString> = None;
    let mut force_strict_u1 = false;
    let mut override_max_wire_bytes: Option<u64> = None;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--input") => {
                if input_path.is_some() {
                    return Err("duplicate --input flag".into());
                }
                input_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--input-b3") => {
                if input_digest.is_some() {
                    return Err("duplicate --input-b3 flag".into());
                }
                input_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--strict-u1") => {
                if force_strict_u1 {
                    return Err("duplicate --strict-u1 flag".into());
                }
                force_strict_u1 = true;
            }
            Some("--max-wire-bytes") => {
                if override_max_wire_bytes.is_some() {
                    return Err("duplicate --max-wire-bytes flag".into());
                }
                let raw = args.next().ok_or(USAGE)?;
                let parsed = raw
                    .to_str()
                    .ok_or("invalid --max-wire-bytes value")?
                    .parse::<u64>()
                    .map_err(|_| "invalid --max-wire-bytes integer")?;
                override_max_wire_bytes = Some(parsed);
            }
            _ => return Err(USAGE.into()),
        }
    }

    let input = input_path.ok_or(USAGE)?;
    let out = out_path.ok_or(USAGE)?;

    let input_bytes = read_bounded_regular_file(&input, nwsp1::NWSP1_TRACE_MAX_BYTES)?;
    let actual_digest = blake3::hash(&input_bytes);
    if let Some(expected) = &input_digest {
        matches_digest(expected, actual_digest)?;
    }

    // A fresh, private directory prevents stale reports or overwriting an earlier run.
    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": "trace-lab.nwsp1-causal-hop-run.v1",
        "input_blake3": actual_digest.to_hex().as_str(),
        "input_bytes": input_bytes.len(),
        "force_strict_u1": force_strict_u1,
        "override_max_wire_bytes": override_max_wire_bytes,
        "scope": "bounded fail-closed NWSP-1 multi-agent causal-hop trace validation, wire-cap enforcement, and hidden-oracle firewall"
    });

    let trace = match nwsp1::parse_trace(&input_bytes) {
        Ok(t) => t,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    let report = nwsp1::validate_with_options(
        &trace,
        nwsp1::ValidationOptions {
            force_strict_u1,
            override_max_wire_bytes,
        },
    );
    let report_bytes = serde_json::to_vec_pretty(&report.to_json())?;
    nwsp1::assert_no_host_path_leak(&report_bytes)?;
    std::fs::write(root.join("nwsp1_validation.json"), &report_bytes)?;

    result["trace_id"] = json!(report.trace_id);
    result["task_id"] = json!(report.task_id);
    result["mode"] = json!(report.mode);
    result["wire_mode"] = json!(report.wire_mode.as_str());
    result["max_wire_bytes"] = json!(report.effective_max_wire_bytes);
    result["total_hops"] = json!(report.total_hops);
    result["accepted_hops"] = json!(report.accepted_hops);
    result["rejected_hops"] = json!(report.rejected_hops);
    result["max_accepted_wire_bytes"] = json!(report.max_accepted_wire_bytes);
    result["hidden_oracle_leaked"] = json!(report.hidden_oracle_leaked);
    result["verified_public_and_hidden"] = json!(report.verified_public_and_hidden);
    result["final_decision"] = json!(report.final_decision.as_str());
    result["violation_count"] = json!(report.violations.len());
    result["error_codes"] = json!(report.error_codes);
    result["nwsp1_validation_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());

    if report.valid {
        finish(&root, &mut result, "valid", None, 0)
    } else {
        finish(&root, &mut result, "invalid", report.primary_issue, 1)
    }
}

fn request_diff_nwsp1_episodes(mut args: impl Iterator<Item = OsString>) -> Result<u8> {
    let mut baseline_path: Option<OsString> = None;
    let mut baseline_digest: Option<OsString> = None;
    let mut candidate_path: Option<OsString> = None;
    let mut candidate_digest: Option<OsString> = None;
    let mut baseline_label: Option<String> = None;
    let mut candidate_label: Option<String> = None;
    let mut out_path: Option<OsString> = None;
    let mut force_strict_u1 = false;
    let mut override_max_wire_bytes: Option<u64> = None;
    let mut min_distinctness_bp = nwsp1_diff::DistinctnessThresholdBp::default_threshold();
    let mut saw_min_distinctness = false;

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--baseline") => {
                if baseline_path.is_some() {
                    return Err("duplicate --baseline flag".into());
                }
                baseline_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--baseline-b3") => {
                if baseline_digest.is_some() {
                    return Err("duplicate --baseline-b3 flag".into());
                }
                baseline_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--candidate") => {
                if candidate_path.is_some() {
                    return Err("duplicate --candidate flag".into());
                }
                candidate_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--candidate-b3") => {
                if candidate_digest.is_some() {
                    return Err("duplicate --candidate-b3 flag".into());
                }
                candidate_digest = Some(args.next().ok_or(USAGE)?);
            }
            Some("--baseline-label") => {
                if baseline_label.is_some() {
                    return Err("duplicate --baseline-label flag".into());
                }
                let raw = args.next().ok_or(USAGE)?;
                let parsed = raw
                    .to_str()
                    .ok_or("invalid --baseline-label value")?
                    .to_owned();
                if parsed.is_empty() {
                    return Err("empty --baseline-label value".into());
                }
                common::reject_metadata_home_leak(&parsed)?;
                baseline_label = Some(parsed);
            }
            Some("--candidate-label") => {
                if candidate_label.is_some() {
                    return Err("duplicate --candidate-label flag".into());
                }
                let raw = args.next().ok_or(USAGE)?;
                let parsed = raw
                    .to_str()
                    .ok_or("invalid --candidate-label value")?
                    .to_owned();
                if parsed.is_empty() {
                    return Err("empty --candidate-label value".into());
                }
                common::reject_metadata_home_leak(&parsed)?;
                candidate_label = Some(parsed);
            }
            Some("--out") => {
                if out_path.is_some() {
                    return Err("duplicate --out flag".into());
                }
                out_path = Some(args.next().ok_or(USAGE)?);
            }
            Some("--strict-u1") => {
                if force_strict_u1 {
                    return Err("duplicate --strict-u1 flag".into());
                }
                force_strict_u1 = true;
            }
            Some("--max-wire-bytes") => {
                if override_max_wire_bytes.is_some() {
                    return Err("duplicate --max-wire-bytes flag".into());
                }
                let raw = args.next().ok_or(USAGE)?;
                let parsed = raw
                    .to_str()
                    .ok_or("invalid --max-wire-bytes value")?
                    .parse::<u64>()
                    .map_err(|_| "invalid --max-wire-bytes integer")?;
                override_max_wire_bytes = Some(parsed);
            }
            Some("--min-distinctness-bp") => {
                if saw_min_distinctness {
                    return Err("duplicate --min-distinctness-bp flag".into());
                }
                let raw = args.next().ok_or(USAGE)?;
                let parsed = raw
                    .to_str()
                    .ok_or("invalid --min-distinctness-bp value")?
                    .parse::<u64>()
                    .map_err(|_| "invalid --min-distinctness-bp integer")?;
                min_distinctness_bp = nwsp1_diff::DistinctnessThresholdBp::new(parsed)?;
                saw_min_distinctness = true;
            }
            _ => return Err(USAGE.into()),
        }
    }

    let baseline_file = baseline_path.ok_or(USAGE)?;
    let candidate_file = candidate_path.ok_or(USAGE)?;
    let out = out_path.ok_or(USAGE)?;

    let baseline_bytes =
        read_bounded_regular_file(&baseline_file, nwsp1_diff::NWSP1_EPISODE_SET_MAX_BYTES)?;
    let candidate_bytes =
        read_bounded_regular_file(&candidate_file, nwsp1_diff::NWSP1_EPISODE_SET_MAX_BYTES)?;

    let baseline_actual_digest = blake3::hash(&baseline_bytes);
    if let Some(expected) = &baseline_digest {
        matches_digest(expected, baseline_actual_digest)?;
    }
    let candidate_actual_digest = blake3::hash(&candidate_bytes);
    if let Some(expected) = &candidate_digest {
        matches_digest(expected, candidate_actual_digest)?;
    }

    // A fresh, private directory prevents stale reports or overwriting an earlier run.
    DirBuilder::new().mode(0o700).create(&out)?;
    let root = Path::new(&out).canonicalize()?;

    let mut result = json!({
        "schema": nwsp1_diff::NWSP1_EPISODE_DIFF_RUN_SCHEMA_V1,
        "baseline_blake3": baseline_actual_digest.to_hex().as_str(),
        "baseline_bytes": baseline_bytes.len(),
        "candidate_blake3": candidate_actual_digest.to_hex().as_str(),
        "candidate_bytes": candidate_bytes.len(),
        "force_strict_u1": force_strict_u1,
        "override_max_wire_bytes": override_max_wire_bytes,
        "min_distinctness_bp": min_distinctness_bp.as_bp(),
        "scope": "bounded deterministic NWSP-1 multi-round swarm episode diff, wire-rejection attribution, entropy-collapse (<90%) detector, and public-smoke-skip (0-patch) detector"
    });

    let mut baseline_set = match nwsp1_diff::parse_episode_set(&baseline_bytes) {
        Ok(set) => set,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };
    let mut candidate_set = match nwsp1_diff::parse_episode_set(&candidate_bytes) {
        Ok(set) => set,
        Err(issue) => return finish(&root, &mut result, "input-unsupported", Some(issue), 3),
    };

    if let Some(label) = baseline_label {
        baseline_set.label = label;
    }
    if let Some(label) = candidate_label {
        candidate_set.label = label;
    }

    let report = nwsp1_diff::diff_episode_sets(
        &baseline_set,
        &candidate_set,
        nwsp1_diff::DiffOptions {
            validation: nwsp1::ValidationOptions {
                force_strict_u1,
                override_max_wire_bytes,
            },
            min_distinctness_bp,
        },
    );

    let report_bytes = serde_json::to_vec_pretty(&report.to_json())?;
    let summary_bytes = report.render_summary_md().into_bytes();
    for artifact in [&report_bytes, &summary_bytes] {
        nwsp1::assert_no_host_path_leak(artifact)?;
    }

    std::fs::write(root.join("nwsp1_episode_diff.json"), &report_bytes)?;
    std::fs::write(root.join("summary.md"), &summary_bytes)?;

    result["baseline_label"] = json!(report.baseline.label);
    result["candidate_label"] = json!(report.candidate.label);
    result["paired_count"] = json!(report.paired.paired_count);
    result["n11_both_pass"] = json!(report.paired.n11_both_pass);
    result["n10_candidate_gains"] = json!(report.paired.n10_candidate_gains);
    result["n01_candidate_regressions"] = json!(report.paired.n01_candidate_regressions);
    result["n00_both_fail"] = json!(report.paired.n00_both_fail);
    result["net_gain"] = json!(report.paired.net_gain);
    result["baseline_pass_rate"] = json!(report.paired.baseline_pass_rate);
    result["candidate_pass_rate"] = json!(report.paired.candidate_pass_rate);
    result["exact_mcnemar_p_one_sided"] = json!(report.paired.exact_mcnemar_p_one_sided);
    result["outcome_classification"] = json!(report.paired.outcome_classification.as_str());
    result["candidate_entropy_collapsed"] =
        json!(report.candidate.entropy_collapse.collapse_detected);
    result["candidate_distinctness_rate"] = json!(
        report
            .candidate
            .entropy_collapse
            .aggregate_distinctness_rate
    );
    result["candidate_public_smoke_skip_count"] =
        json!(report.candidate.public_smoke_skip.public_smoke_skip_count);
    result["candidate_zero_patch_episode_count"] =
        json!(report.candidate.public_smoke_skip.zero_patch_episode_count);
    result["baseline_rejected_hops"] = json!(report.baseline.wire_rejections.total_rejected_hops);
    result["candidate_rejected_hops"] = json!(report.candidate.wire_rejections.total_rejected_hops);
    result["alert_codes"] = json!(report.alert_codes);
    result["baseline_alert_codes"] = json!(report.baseline_alert_codes);
    result["nwsp1_episode_diff_blake3"] = json!(blake3::hash(&report_bytes).to_hex().as_str());
    result["summary_blake3"] = json!(blake3::hash(&summary_bytes).to_hex().as_str());

    if report.clean {
        finish(&root, &mut result, "clean", None, 0)
    } else {
        finish(&root, &mut result, "flagged", report.primary_issue, 1)
    }
}

fn read_bounded_regular_file(path: &OsStr, maximum: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    selected_file(path, maximum)?
        .take(maximum as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > maximum {
        return Err("selected input exceeds its bound".into());
    }
    Ok(bytes)
}

fn finish(
    root: &Path,
    result: &mut Value,
    verdict: &str,
    issue: Option<&str>,
    exit: u8,
) -> Result<u8> {
    result["verdict"] = json!(verdict);
    result["issue"] = json!(issue);
    std::fs::write(root.join("run.json"), serde_json::to_vec_pretty(result)?)?;
    println!("{verdict}");
    Ok(exit)
}

fn selected_file(path: &OsStr, maximum: usize) -> Result<File> {
    let path = Path::new(path);
    if !std::fs::metadata(path)?.is_file() {
        return Err("selected input is not a regular file".into());
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > maximum as u64 {
        return Err("selected input is not a bounded regular file".into());
    }
    Ok(file)
}

fn matches_digest(digest: &OsStr, actual: blake3::Hash) -> Result<()> {
    match digest.to_str() {
        Some(expected) if packed::is_digest(expected) && actual.to_hex().as_str() == expected => {
            Ok(())
        }
        _ => Err("selected input digest mismatch".into()),
    }
}

fn selected_bytes(path: &OsStr, digest: &OsStr, maximum: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    selected_file(path, maximum)?
        .take(maximum as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > maximum {
        return Err("selected input exceeds its bound".into());
    }
    matches_digest(digest, blake3::hash(&bytes))?;
    Ok(bytes)
}

fn selected_checker(path: &OsStr, digest: &OsStr) -> Result<File> {
    let mut file = selected_file(path, CHECKER_MAX_BYTES)?;
    let mut hasher = blake3::Hasher::new();
    let bytes = io::copy(
        &mut (&mut file).take(CHECKER_MAX_BYTES as u64 + 1),
        &mut hasher,
    )?;
    if bytes > CHECKER_MAX_BYTES as u64 {
        return Err("selected checker exceeds its bound".into());
    }
    matches_digest(digest, hasher.finalize())?;
    Ok(file)
}

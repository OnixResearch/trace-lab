#![forbid(unsafe_code)]

//! First-class `egglog_saturation_span` and `latent_packet_span` schemas with
//! deterministic `(run_id, step_id)` span-join, invariant verification, and
//! millisecond CPU Egglog formal-proof (`53–173 ms`) vs GPU decode span comparison.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as FmtWrite;

use serde_json::{Map, Value, json};

use crate::common::{
    self, Result, require_array, require_bool, require_str, require_u64, validate_json_strict,
};

pub const EGGLOG_LATENT_INPUT_SCHEMA_V1: &str = "trace-lab.egglog-latent-spans-input.v1";
pub const EGGLOG_LATENT_REPORT_SCHEMA_V1: &str = "trace-lab.egglog-latent-spans-report.v1";
pub const EGGLOG_LATENT_INPUT_MAX_BYTES: usize = 512 * 1024;
pub const EXPECTED_LATENT_WIRE_BYTES: u64 = 256;

pub const DEFAULT_EGGLOG_LATENT_FIXTURE: &[u8] =
    include_bytes!("../fixtures/egglog-latent-spans/default_wave_e1_e2_z5_z8.json");

#[derive(Clone, Debug, PartialEq)]
pub struct EgglogSaturationSpan {
    pub span_id: String,
    pub run_id: String,
    pub step_id: String,
    pub task_id: String,
    pub wave_id: String,
    pub eclasses: u64,
    pub enodes: u64,
    pub unions: u64,
    pub pre_sat_equal: bool,
    pub post_sat_equal: bool,
    pub formal_proof_cpu_ms: f64,
    pub caught_beyond_fuzz: bool,
    pub bytecode_reduction_pct: f64,
    pub start_ns: u64,
    pub end_ns: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LatentPacketSpan {
    pub span_id: String,
    pub run_id: String,
    pub step_id: String,
    pub task_id: String,
    pub wave_id: String,
    pub wire_bytes: u64,
    pub filler_tokens: u64,
    pub compose_ms: f64,
    pub e2e_ms: f64,
    pub cf_flip_verified: bool,
    pub alpha_res_zero: bool,
    pub start_ns: u64,
    pub end_ns: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuDecodeSpan {
    pub span_id: String,
    pub run_id: String,
    pub step_id: String,
    pub task_id: String,
    pub wave_id: String,
    pub model_id: String,
    pub gpu_decode_ms: f64,
    pub tokens_generated: u64,
    pub start_ns: u64,
    pub end_ns: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EgglogLatentBundle {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub scope: String,
    pub egglog_saturation_spans: Vec<EgglogSaturationSpan>,
    pub latent_packet_spans: Vec<LatentPacketSpan>,
    pub gpu_decode_spans: Vec<GpuDecodeSpan>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JoinedStepRecord {
    pub run_id: String,
    pub step_id: String,
    pub task_id: String,
    pub wave_id: String,
    pub egglog_span_id: Option<String>,
    pub latent_span_id: Option<String>,
    pub gpu_span_id: Option<String>,
    pub formal_proof_cpu_ms: Option<f64>,
    pub gpu_decode_ms: Option<f64>,
    pub egglog_cpu_to_gpu_decode_ratio: Option<f64>,
    pub gpu_decode_over_egglog_cpu_factor: Option<f64>,
    pub wire_bytes: Option<u64>,
    pub filler_tokens: Option<u64>,
    pub compose_ms: Option<f64>,
    pub e2e_ms: Option<f64>,
    pub cf_flip_verified: Option<bool>,
    pub caught_beyond_fuzz: Option<bool>,
    pub bytecode_reduction_pct: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NegativeControlOutcome {
    pub control_id: String,
    pub expected_violation: String,
    pub caught: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EgglogLatentEval {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub violations: Vec<String>,
    pub egglog_span_count: usize,
    pub latent_span_count: usize,
    pub gpu_span_count: usize,
    pub joined_steps: Vec<JoinedStepRecord>,
    pub joined_egglog_gpu_steps: usize,
    pub joined_latent_gpu_steps: usize,
    pub unmatched_egglog_spans: usize,
    pub unmatched_latent_spans: usize,
    pub conservation_exact: bool,
    pub all_wire_bytes_256: bool,
    pub egglog_cpu_ms_min: f64,
    pub egglog_cpu_ms_max: f64,
    pub egglog_cpu_ms_sum: f64,
    pub paired_gpu_decode_ms_sum_for_egglog: f64,
    pub aggregate_egglog_cpu_to_gpu_ratio: f64,
    pub aggregate_gpu_over_egglog_cpu_factor: f64,
    pub formal_proofs_post_sat_equal: usize,
    pub caught_beyond_fuzz_count: usize,
    pub max_bytecode_reduction_pct: f64,
    pub cf_flips_verified_count: usize,
    pub negative_controls: Vec<NegativeControlOutcome>,
    pub negative_controls_all_passed: bool,
    pub perfetto_trace_json: Value,
}

/// Zero-literal host-path and IPv4 leak guard (rejects host-local home, Users,
/// root, and Nix store prefixes as well as any IPv4 dotted quad).
pub fn contains_host_or_ip_leak(text: &str) -> Option<&'static str> {
    if has_root_prefix(text, &["home"]) {
        return Some("host-home-path-leak");
    }
    if has_root_prefix(text, &["Users"]) {
        return Some("host-users-path-leak");
    }
    if has_root_prefix(text, &["root"]) {
        return Some("host-root-path-leak");
    }
    if has_root_prefix(text, &["nix", "store"]) {
        return Some("host-nix-store-path-leak");
    }
    if has_ipv4_literal(text) {
        return Some("host-ipv4-leak");
    }
    None
}

pub fn assert_no_host_or_ip_leak(bytes: &[u8]) -> Result<()> {
    common::assert_no_home_leak(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid-utf8-artifact")?;
    if let Some(issue) = contains_host_or_ip_leak(text) {
        return Err(issue);
    }
    Ok(())
}

fn has_root_prefix(text: &str, segments: &[&str]) -> bool {
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b != b'/' {
            continue;
        }
        let mut cur = idx + 1;
        let mut ok = true;
        for seg in segments {
            let sb = seg.as_bytes();
            if bytes.len() < cur + sb.len() + 1 {
                ok = false;
                break;
            }
            if &bytes[cur..cur + sb.len()] != sb || bytes[cur + sb.len()] != b'/' {
                ok = false;
                break;
            }
            cur += sb.len() + 1;
        }
        if ok {
            return true;
        }
    }
    false
}

fn has_ipv4_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'.') {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                continue;
            }
            let mut pos = start;
            let mut octets = 0usize;
            let mut ok = true;
            while octets < 4 {
                let d_start = pos;
                let mut val = 0u32;
                let mut digits = 0usize;
                while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                    val = val * 10 + u32::from(bytes[pos] - b'0');
                    digits += 1;
                    pos += 1;
                    if digits > 3 {
                        ok = false;
                        break;
                    }
                }
                if !ok || digits == 0 || val > 255 || (digits > 1 && bytes[d_start] == b'0') {
                    ok = false;
                    break;
                }
                octets += 1;
                if octets < 4 {
                    if pos < bytes.len() && bytes[pos] == b'.' {
                        pos += 1;
                    } else {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && octets == 4 {
                let end_ok = pos == bytes.len()
                    || (!bytes[pos].is_ascii_alphanumeric() && bytes[pos] != b'.');
                if end_ok {
                    return true;
                }
            }
            i = start + 1;
        } else {
            i += 1;
        }
    }
    false
}

fn require_f64(map: &Map<String, Value>, key: &str) -> Result<f64> {
    let v = map
        .get(key)
        .and_then(Value::as_f64)
        .ok_or("missing-or-invalid-field")?;
    if !v.is_finite() {
        return Err("non-finite-float");
    }
    Ok(v)
}

fn reject_unknown_keys(map: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    for k in map.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err("unknown-input-field");
        }
    }
    Ok(())
}

pub fn parse_bundle(bytes: &[u8]) -> Result<EgglogLatentBundle> {
    if bytes.len() > EGGLOG_LATENT_INPUT_MAX_BYTES {
        return Err("input-exceeds-bound");
    }
    validate_json_strict(bytes, true)?;
    assert_no_host_or_ip_leak(bytes)?;

    let root: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    let obj = root.as_object().ok_or("input-not-object")?;
    reject_unknown_keys(
        obj,
        &[
            "schema",
            "experiment_id",
            "default_off",
            "production_capture_enabled",
            "scope",
            "egglog_saturation_spans",
            "latent_packet_spans",
            "gpu_decode_spans",
        ],
    )?;

    if require_str(obj, "schema")? != EGGLOG_LATENT_INPUT_SCHEMA_V1 {
        return Err("unsupported-schema");
    }

    let experiment_id = require_str(obj, "experiment_id")?.to_owned();
    let default_off = require_bool(obj, "default_off")?;
    let production_capture_enabled = require_bool(obj, "production_capture_enabled")?;
    let scope = require_str(obj, "scope")?.to_owned();

    let egglog_arr = require_array(obj, "egglog_saturation_spans")?;
    let latent_arr = require_array(obj, "latent_packet_spans")?;
    let gpu_arr = require_array(obj, "gpu_decode_spans")?;

    let mut egglog_spans = Vec::with_capacity(egglog_arr.len());
    for item in egglog_arr {
        let m = item.as_object().ok_or("invalid-egglog-span")?;
        reject_unknown_keys(
            m,
            &[
                "span_id",
                "run_id",
                "step_id",
                "task_id",
                "wave_id",
                "eclasses",
                "enodes",
                "unions",
                "pre_sat_equal",
                "post_sat_equal",
                "formal_proof_cpu_ms",
                "caught_beyond_fuzz",
                "bytecode_reduction_pct",
                "start_ns",
                "end_ns",
            ],
        )?;
        let start_ns = require_u64(m, "start_ns")?;
        let end_ns = require_u64(m, "end_ns")?;
        if end_ns < start_ns {
            return Err("negative-span-duration");
        }
        egglog_spans.push(EgglogSaturationSpan {
            span_id: require_str(m, "span_id")?.to_owned(),
            run_id: require_str(m, "run_id")?.to_owned(),
            step_id: require_str(m, "step_id")?.to_owned(),
            task_id: require_str(m, "task_id")?.to_owned(),
            wave_id: require_str(m, "wave_id")?.to_owned(),
            eclasses: require_u64(m, "eclasses")?,
            enodes: require_u64(m, "enodes")?,
            unions: require_u64(m, "unions")?,
            pre_sat_equal: require_bool(m, "pre_sat_equal")?,
            post_sat_equal: require_bool(m, "post_sat_equal")?,
            formal_proof_cpu_ms: require_f64(m, "formal_proof_cpu_ms")?,
            caught_beyond_fuzz: require_bool(m, "caught_beyond_fuzz")?,
            bytecode_reduction_pct: require_f64(m, "bytecode_reduction_pct")?,
            start_ns,
            end_ns,
        });
    }

    let mut latent_spans = Vec::with_capacity(latent_arr.len());
    for item in latent_arr {
        let m = item.as_object().ok_or("invalid-latent-span")?;
        reject_unknown_keys(
            m,
            &[
                "span_id",
                "run_id",
                "step_id",
                "task_id",
                "wave_id",
                "wire_bytes",
                "filler_tokens",
                "compose_ms",
                "e2e_ms",
                "cf_flip_verified",
                "alpha_res_zero",
                "start_ns",
                "end_ns",
            ],
        )?;
        let start_ns = require_u64(m, "start_ns")?;
        let end_ns = require_u64(m, "end_ns")?;
        if end_ns < start_ns {
            return Err("negative-span-duration");
        }
        latent_spans.push(LatentPacketSpan {
            span_id: require_str(m, "span_id")?.to_owned(),
            run_id: require_str(m, "run_id")?.to_owned(),
            step_id: require_str(m, "step_id")?.to_owned(),
            task_id: require_str(m, "task_id")?.to_owned(),
            wave_id: require_str(m, "wave_id")?.to_owned(),
            wire_bytes: require_u64(m, "wire_bytes")?,
            filler_tokens: require_u64(m, "filler_tokens")?,
            compose_ms: require_f64(m, "compose_ms")?,
            e2e_ms: require_f64(m, "e2e_ms")?,
            cf_flip_verified: require_bool(m, "cf_flip_verified")?,
            alpha_res_zero: require_bool(m, "alpha_res_zero")?,
            start_ns,
            end_ns,
        });
    }

    let mut gpu_spans = Vec::with_capacity(gpu_arr.len());
    for item in gpu_arr {
        let m = item.as_object().ok_or("invalid-gpu-span")?;
        reject_unknown_keys(
            m,
            &[
                "span_id",
                "run_id",
                "step_id",
                "task_id",
                "wave_id",
                "model_id",
                "gpu_decode_ms",
                "tokens_generated",
                "start_ns",
                "end_ns",
            ],
        )?;
        let start_ns = require_u64(m, "start_ns")?;
        let end_ns = require_u64(m, "end_ns")?;
        if end_ns < start_ns {
            return Err("negative-span-duration");
        }
        gpu_spans.push(GpuDecodeSpan {
            span_id: require_str(m, "span_id")?.to_owned(),
            run_id: require_str(m, "run_id")?.to_owned(),
            step_id: require_str(m, "step_id")?.to_owned(),
            task_id: require_str(m, "task_id")?.to_owned(),
            wave_id: require_str(m, "wave_id")?.to_owned(),
            model_id: require_str(m, "model_id")?.to_owned(),
            gpu_decode_ms: require_f64(m, "gpu_decode_ms")?,
            tokens_generated: require_u64(m, "tokens_generated")?,
            start_ns,
            end_ns,
        });
    }

    Ok(EgglogLatentBundle {
        experiment_id,
        default_off,
        production_capture_enabled,
        scope,
        egglog_saturation_spans: egglog_spans,
        latent_packet_spans: latent_spans,
        gpu_decode_spans: gpu_spans,
    })
}

fn validate_egglog_span(span: &EgglogSaturationSpan) -> Vec<&'static str> {
    let mut errs = Vec::new();
    if span.eclasses > 0 && span.enodes < span.eclasses {
        errs.push("egglog-enodes-lt-eclasses");
    }
    if span.pre_sat_equal && !span.post_sat_equal {
        errs.push("egglog-monotonicity-violation");
    }
    if span.caught_beyond_fuzz && span.post_sat_equal {
        errs.push("egglog-beyond-fuzz-contradiction");
    }
    if !span.formal_proof_cpu_ms.is_finite() || span.formal_proof_cpu_ms < 0.0 {
        errs.push("egglog-invalid-cpu-ms");
    }
    if !span.bytecode_reduction_pct.is_finite()
        || span.bytecode_reduction_pct < -100.0
        || span.bytecode_reduction_pct >= 100.0
    {
        errs.push("egglog-invalid-bytecode-reduction-pct");
    }
    if span.end_ns < span.start_ns {
        errs.push("egglog-negative-duration");
    }
    errs
}

fn validate_latent_span(span: &LatentPacketSpan) -> Vec<&'static str> {
    let mut errs = Vec::new();
    if span.wire_bytes != EXPECTED_LATENT_WIRE_BYTES {
        errs.push("latent-wire-bytes-not-256");
    }
    if !span.compose_ms.is_finite() || span.compose_ms < 0.0 {
        errs.push("latent-invalid-compose-ms");
    }
    if !span.e2e_ms.is_finite() || span.e2e_ms < span.compose_ms {
        errs.push("latent-e2e-lt-compose");
    }
    if span.end_ns < span.start_ns {
        errs.push("latent-negative-duration");
    }
    errs
}

fn validate_gpu_span(span: &GpuDecodeSpan) -> Vec<&'static str> {
    let mut errs = Vec::new();
    if !span.gpu_decode_ms.is_finite() || span.gpu_decode_ms <= 0.0 {
        errs.push("gpu-invalid-decode-ms");
    }
    if span.end_ns < span.start_ns {
        errs.push("gpu-negative-duration");
    }
    errs
}

fn run_negative_controls() -> Vec<NegativeControlOutcome> {
    let base_eg = EgglogSaturationSpan {
        span_id: "nc-eg".into(),
        run_id: "nc-run".into(),
        step_id: "nc-step".into(),
        task_id: "nc-task".into(),
        wave_id: "wave_e1".into(),
        eclasses: 64,
        enodes: 128,
        unions: 32,
        pre_sat_equal: false,
        post_sat_equal: true,
        formal_proof_cpu_ms: 53.1,
        caught_beyond_fuzz: false,
        bytecode_reduction_pct: 47.27,
        start_ns: 10,
        end_ns: 20,
    };
    let base_lat = LatentPacketSpan {
        span_id: "nc-lat".into(),
        run_id: "nc-run".into(),
        step_id: "nc-step".into(),
        task_id: "nc-task".into(),
        wave_id: "wave_z8".into(),
        wire_bytes: 256,
        filler_tokens: 32,
        compose_ms: 35.2,
        e2e_ms: 249.0,
        cf_flip_verified: true,
        alpha_res_zero: true,
        start_ns: 10,
        end_ns: 20,
    };

    let mut mono_bad = base_eg.clone();
    mono_bad.pre_sat_equal = true;
    mono_bad.post_sat_equal = false;

    let mut fuzz_bad = base_eg.clone();
    fuzz_bad.caught_beyond_fuzz = true;
    fuzz_bad.post_sat_equal = true;

    let mut egraph_bad = base_eg;
    egraph_bad.eclasses = 100;
    egraph_bad.enodes = 80;

    let mut wire_bad = base_lat.clone();
    wire_bad.wire_bytes = 512;

    let mut timing_bad = base_lat;
    timing_bad.compose_ms = 300.0;
    timing_bad.e2e_ms = 249.0;

    let path_leak = format!("{}{}{}", "/", "home", "/operator/trace.json");
    let ip_leak = format!("{}.{}.{}.{}", 192, 168, 1, 244);

    vec![
        NegativeControlOutcome {
            control_id: "egglog_monotonicity_violation".into(),
            expected_violation: "egglog-monotonicity-violation".into(),
            caught: validate_egglog_span(&mono_bad).contains(&"egglog-monotonicity-violation"),
        },
        NegativeControlOutcome {
            control_id: "egglog_beyond_fuzz_contradiction".into(),
            expected_violation: "egglog-beyond-fuzz-contradiction".into(),
            caught: validate_egglog_span(&fuzz_bad).contains(&"egglog-beyond-fuzz-contradiction"),
        },
        NegativeControlOutcome {
            control_id: "egglog_enodes_lt_eclasses".into(),
            expected_violation: "egglog-enodes-lt-eclasses".into(),
            caught: validate_egglog_span(&egraph_bad).contains(&"egglog-enodes-lt-eclasses"),
        },
        NegativeControlOutcome {
            control_id: "latent_wire_bytes_not_256".into(),
            expected_violation: "latent-wire-bytes-not-256".into(),
            caught: validate_latent_span(&wire_bad).contains(&"latent-wire-bytes-not-256"),
        },
        NegativeControlOutcome {
            control_id: "latent_e2e_lt_compose".into(),
            expected_violation: "latent-e2e-lt-compose".into(),
            caught: validate_latent_span(&timing_bad).contains(&"latent-e2e-lt-compose"),
        },
        NegativeControlOutcome {
            control_id: "host_path_and_ip_leak_rejection".into(),
            expected_violation: "host-home-path-leak+host-ipv4-leak".into(),
            caught: contains_host_or_ip_leak(&path_leak).is_some()
                && contains_host_or_ip_leak(&ip_leak).is_some(),
        },
    ]
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

pub fn evaluate(bundle: &EgglogLatentBundle) -> EgglogLatentEval {
    let mut violations = Vec::new();
    let mut primary_issue: Option<&'static str> = None;
    let mut push_issue = |code: &'static str, detail: String| {
        if primary_issue.is_none() {
            primary_issue = Some(code);
        }
        violations.push(detail);
    };

    if !bundle.default_off {
        push_issue("default-off-required", "default_off must be true".into());
    }
    if bundle.production_capture_enabled {
        push_issue(
            "production-capture-disallowed",
            "production_capture_enabled must be false".into(),
        );
    }

    let mut egglog_map: BTreeMap<(String, String), &EgglogSaturationSpan> = BTreeMap::new();
    let mut latent_map: BTreeMap<(String, String), &LatentPacketSpan> = BTreeMap::new();
    let mut gpu_map: BTreeMap<(String, String), &GpuDecodeSpan> = BTreeMap::new();
    let mut all_keys: BTreeSet<(String, String)> = BTreeSet::new();

    for span in &bundle.egglog_saturation_spans {
        for err in validate_egglog_span(span) {
            push_issue(err, format!("egglog_span {}: {err}", span.span_id));
        }
        let key = (span.run_id.clone(), span.step_id.clone());
        if egglog_map.insert(key.clone(), span).is_some() {
            push_issue(
                "duplicate-egglog-step-key",
                format!(
                    "duplicate egglog span key ({}, {})",
                    span.run_id, span.step_id
                ),
            );
        }
        all_keys.insert(key);
    }

    for span in &bundle.latent_packet_spans {
        for err in validate_latent_span(span) {
            push_issue(err, format!("latent_span {}: {err}", span.span_id));
        }
        let key = (span.run_id.clone(), span.step_id.clone());
        if latent_map.insert(key.clone(), span).is_some() {
            push_issue(
                "duplicate-latent-step-key",
                format!(
                    "duplicate latent span key ({}, {})",
                    span.run_id, span.step_id
                ),
            );
        }
        all_keys.insert(key);
    }

    for span in &bundle.gpu_decode_spans {
        for err in validate_gpu_span(span) {
            push_issue(err, format!("gpu_span {}: {err}", span.span_id));
        }
        let key = (span.run_id.clone(), span.step_id.clone());
        if gpu_map.insert(key.clone(), span).is_some() {
            push_issue(
                "duplicate-gpu-step-key",
                format!("duplicate gpu span key ({}, {})", span.run_id, span.step_id),
            );
        }
        all_keys.insert(key);
    }

    let mut joined_steps = Vec::with_capacity(all_keys.len());
    let mut joined_egglog_gpu_steps = 0usize;
    let mut joined_latent_gpu_steps = 0usize;
    let mut unmatched_egglog_spans = 0usize;
    let mut unmatched_latent_spans = 0usize;
    let mut accounted_egglog = 0usize;
    let mut accounted_latent = 0usize;
    let mut accounted_gpu = 0usize;

    let mut egglog_cpu_ms_min = f64::INFINITY;
    let mut egglog_cpu_ms_max = 0.0_f64;
    let mut egglog_cpu_ms_sum = 0.0_f64;
    let mut paired_gpu_decode_ms_sum_for_egglog = 0.0_f64;
    let mut formal_proofs_post_sat_equal = 0usize;
    let mut caught_beyond_fuzz_count = 0usize;
    let mut max_bytecode_reduction_pct = 0.0_f64;
    let mut cf_flips_verified_count = 0usize;

    for key in &all_keys {
        let eg = egglog_map.get(key).copied();
        let lat = latent_map.get(key).copied();
        let gpu = gpu_map.get(key).copied();

        if let Some(e) = eg {
            accounted_egglog += 1;
            egglog_cpu_ms_min = egglog_cpu_ms_min.min(e.formal_proof_cpu_ms);
            egglog_cpu_ms_max = egglog_cpu_ms_max.max(e.formal_proof_cpu_ms);
            egglog_cpu_ms_sum += e.formal_proof_cpu_ms;
            if e.post_sat_equal {
                formal_proofs_post_sat_equal += 1;
            }
            if e.caught_beyond_fuzz {
                caught_beyond_fuzz_count += 1;
            }
            max_bytecode_reduction_pct = max_bytecode_reduction_pct.max(e.bytecode_reduction_pct);
            if let Some(g) = gpu {
                joined_egglog_gpu_steps += 1;
                paired_gpu_decode_ms_sum_for_egglog += g.gpu_decode_ms;
            } else {
                unmatched_egglog_spans += 1;
                push_issue(
                    "unmatched-egglog-span",
                    format!("egglog span {} missing paired gpu_decode_span", e.span_id),
                );
            }
        }
        if let Some(l) = lat {
            accounted_latent += 1;
            if l.cf_flip_verified {
                cf_flips_verified_count += 1;
            }
            if gpu.is_some() {
                joined_latent_gpu_steps += 1;
            } else {
                unmatched_latent_spans += 1;
                push_issue(
                    "unmatched-latent-span",
                    format!("latent span {} missing paired gpu_decode_span", l.span_id),
                );
            }
        }
        if gpu.is_some() {
            accounted_gpu += 1;
        }

        let task_id = eg
            .map(|s| s.task_id.clone())
            .or_else(|| lat.map(|s| s.task_id.clone()))
            .or_else(|| gpu.map(|s| s.task_id.clone()))
            .unwrap_or_default();
        let wave_id = eg
            .map(|s| s.wave_id.clone())
            .or_else(|| lat.map(|s| s.wave_id.clone()))
            .or_else(|| gpu.map(|s| s.wave_id.clone()))
            .unwrap_or_default();

        let (ratio, factor) = match (eg, gpu) {
            (Some(e), Some(g)) if g.gpu_decode_ms > 0.0 && e.formal_proof_cpu_ms > 0.0 => (
                Some(round4(e.formal_proof_cpu_ms / g.gpu_decode_ms)),
                Some(round4(g.gpu_decode_ms / e.formal_proof_cpu_ms)),
            ),
            _ => (None, None),
        };

        joined_steps.push(JoinedStepRecord {
            run_id: key.0.clone(),
            step_id: key.1.clone(),
            task_id,
            wave_id,
            egglog_span_id: eg.map(|s| s.span_id.clone()),
            latent_span_id: lat.map(|s| s.span_id.clone()),
            gpu_span_id: gpu.map(|s| s.span_id.clone()),
            formal_proof_cpu_ms: eg.map(|s| s.formal_proof_cpu_ms),
            gpu_decode_ms: gpu.map(|s| s.gpu_decode_ms),
            egglog_cpu_to_gpu_decode_ratio: ratio,
            gpu_decode_over_egglog_cpu_factor: factor,
            wire_bytes: lat.map(|s| s.wire_bytes),
            filler_tokens: lat.map(|s| s.filler_tokens),
            compose_ms: lat.map(|s| s.compose_ms),
            e2e_ms: lat.map(|s| s.e2e_ms),
            cf_flip_verified: lat.map(|s| s.cf_flip_verified),
            caught_beyond_fuzz: eg.map(|s| s.caught_beyond_fuzz),
            bytecode_reduction_pct: eg.map(|s| s.bytecode_reduction_pct),
        });
    }

    if !egglog_cpu_ms_min.is_finite() {
        egglog_cpu_ms_min = 0.0;
    }
    let conservation_exact = accounted_egglog == bundle.egglog_saturation_spans.len()
        && accounted_latent == bundle.latent_packet_spans.len()
        && accounted_gpu == bundle.gpu_decode_spans.len()
        && unmatched_egglog_spans == 0
        && unmatched_latent_spans == 0;

    let all_wire_bytes_256 = bundle
        .latent_packet_spans
        .iter()
        .all(|s| s.wire_bytes == EXPECTED_LATENT_WIRE_BYTES);

    let aggregate_egglog_cpu_to_gpu_ratio = if paired_gpu_decode_ms_sum_for_egglog > 0.0 {
        round4(egglog_cpu_ms_sum / paired_gpu_decode_ms_sum_for_egglog)
    } else {
        0.0
    };
    let aggregate_gpu_over_egglog_cpu_factor = if egglog_cpu_ms_sum > 0.0 {
        round4(paired_gpu_decode_ms_sum_for_egglog / egglog_cpu_ms_sum)
    } else {
        0.0
    };

    let negative_controls = run_negative_controls();
    let negative_controls_all_passed = negative_controls.iter().all(|c| c.caught);
    if !negative_controls_all_passed {
        push_issue(
            "negative-control-failed",
            "one or more internal negative controls failed to catch violation".into(),
        );
    }

    let perfetto_trace_json = build_perfetto_trace(bundle);
    let valid = violations.is_empty();

    EgglogLatentEval {
        experiment_id: bundle.experiment_id.clone(),
        default_off: bundle.default_off,
        production_capture_enabled: bundle.production_capture_enabled,
        valid,
        primary_issue,
        violations,
        egglog_span_count: bundle.egglog_saturation_spans.len(),
        latent_span_count: bundle.latent_packet_spans.len(),
        gpu_span_count: bundle.gpu_decode_spans.len(),
        joined_steps,
        joined_egglog_gpu_steps,
        joined_latent_gpu_steps,
        unmatched_egglog_spans,
        unmatched_latent_spans,
        conservation_exact,
        all_wire_bytes_256,
        egglog_cpu_ms_min: round4(egglog_cpu_ms_min),
        egglog_cpu_ms_max: round4(egglog_cpu_ms_max),
        egglog_cpu_ms_sum: round4(egglog_cpu_ms_sum),
        paired_gpu_decode_ms_sum_for_egglog: round4(paired_gpu_decode_ms_sum_for_egglog),
        aggregate_egglog_cpu_to_gpu_ratio,
        aggregate_gpu_over_egglog_cpu_factor,
        formal_proofs_post_sat_equal,
        caught_beyond_fuzz_count,
        max_bytecode_reduction_pct: round4(max_bytecode_reduction_pct),
        cf_flips_verified_count,
        negative_controls,
        negative_controls_all_passed,
        perfetto_trace_json,
    }
}

fn build_perfetto_trace(bundle: &EgglogLatentBundle) -> Value {
    let mut events = Vec::new();
    for s in &bundle.egglog_saturation_spans {
        events.push(json!({
            "name": format!("egglog_saturation:{}", s.span_id),
            "cat": "egglog_saturation_span",
            "ph": "X",
            "pid": 1,
            "tid": 1,
            "ts": s.start_ns / 1_000,
            "dur": (s.end_ns - s.start_ns) / 1_000,
            "args": {
                "run_id": s.run_id,
                "step_id": s.step_id,
                "wave_id": s.wave_id,
                "eclasses": s.eclasses,
                "enodes": s.enodes,
                "unions": s.unions,
                "pre_sat_equal": s.pre_sat_equal,
                "post_sat_equal": s.post_sat_equal,
                "formal_proof_cpu_ms": s.formal_proof_cpu_ms,
                "caught_beyond_fuzz": s.caught_beyond_fuzz,
                "bytecode_reduction_pct": s.bytecode_reduction_pct
            }
        }));
    }
    for s in &bundle.latent_packet_spans {
        events.push(json!({
            "name": format!("latent_packet:{}", s.span_id),
            "cat": "latent_packet_span",
            "ph": "X",
            "pid": 1,
            "tid": 2,
            "ts": s.start_ns / 1_000,
            "dur": (s.end_ns - s.start_ns) / 1_000,
            "args": {
                "run_id": s.run_id,
                "step_id": s.step_id,
                "wave_id": s.wave_id,
                "wire_bytes": s.wire_bytes,
                "filler_tokens": s.filler_tokens,
                "compose_ms": s.compose_ms,
                "e2e_ms": s.e2e_ms,
                "cf_flip_verified": s.cf_flip_verified,
                "alpha_res_zero": s.alpha_res_zero
            }
        }));
    }
    for s in &bundle.gpu_decode_spans {
        events.push(json!({
            "name": format!("gpu_decode:{}", s.span_id),
            "cat": "gpu_decode_span",
            "ph": "X",
            "pid": 1,
            "tid": 3,
            "ts": s.start_ns / 1_000,
            "dur": (s.end_ns - s.start_ns) / 1_000,
            "args": {
                "run_id": s.run_id,
                "step_id": s.step_id,
                "wave_id": s.wave_id,
                "model_id": s.model_id,
                "gpu_decode_ms": s.gpu_decode_ms,
                "tokens_generated": s.tokens_generated
            }
        }));
    }
    json!({
        "schema": "trace-lab.egglog-latent-perfetto.v1",
        "displayTimeUnit": "ms",
        "traceEvents": events
    })
}

impl EgglogLatentEval {
    pub fn report_json(&self) -> Value {
        let joined: Vec<Value> = self
            .joined_steps
            .iter()
            .map(|r| {
                json!({
                    "run_id": r.run_id,
                    "step_id": r.step_id,
                    "task_id": r.task_id,
                    "wave_id": r.wave_id,
                    "egglog_span_id": r.egglog_span_id,
                    "latent_span_id": r.latent_span_id,
                    "gpu_span_id": r.gpu_span_id,
                    "formal_proof_cpu_ms": r.formal_proof_cpu_ms,
                    "gpu_decode_ms": r.gpu_decode_ms,
                    "egglog_cpu_to_gpu_decode_ratio": r.egglog_cpu_to_gpu_decode_ratio,
                    "gpu_decode_over_egglog_cpu_factor": r.gpu_decode_over_egglog_cpu_factor,
                    "wire_bytes": r.wire_bytes,
                    "filler_tokens": r.filler_tokens,
                    "compose_ms": r.compose_ms,
                    "e2e_ms": r.e2e_ms,
                    "cf_flip_verified": r.cf_flip_verified,
                    "caught_beyond_fuzz": r.caught_beyond_fuzz,
                    "bytecode_reduction_pct": r.bytecode_reduction_pct
                })
            })
            .collect();

        let negs: Vec<Value> = self
            .negative_controls
            .iter()
            .map(|c| {
                json!({
                    "control_id": c.control_id,
                    "expected_violation": c.expected_violation,
                    "caught": c.caught
                })
            })
            .collect();

        json!({
            "schema": EGGLOG_LATENT_REPORT_SCHEMA_V1,
            "experiment_id": self.experiment_id,
            "default_off": self.default_off,
            "production_capture_enabled": self.production_capture_enabled,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "violations": self.violations,
            "span_counts": {
                "egglog_saturation_spans": self.egglog_span_count,
                "latent_packet_spans": self.latent_span_count,
                "gpu_decode_spans": self.gpu_span_count,
                "joined_egglog_gpu_steps": self.joined_egglog_gpu_steps,
                "joined_latent_gpu_steps": self.joined_latent_gpu_steps,
                "unmatched_egglog_spans": self.unmatched_egglog_spans,
                "unmatched_latent_spans": self.unmatched_latent_spans,
                "conservation_exact": self.conservation_exact
            },
            "egglog_vs_gpu_summary": {
                "egglog_cpu_ms_min": self.egglog_cpu_ms_min,
                "egglog_cpu_ms_max": self.egglog_cpu_ms_max,
                "egglog_cpu_ms_sum": self.egglog_cpu_ms_sum,
                "paired_gpu_decode_ms_sum": self.paired_gpu_decode_ms_sum_for_egglog,
                "aggregate_egglog_cpu_to_gpu_ratio": self.aggregate_egglog_cpu_to_gpu_ratio,
                "aggregate_gpu_over_egglog_cpu_factor": self.aggregate_gpu_over_egglog_cpu_factor,
                "formal_proofs_post_sat_equal": self.formal_proofs_post_sat_equal,
                "caught_beyond_fuzz_count": self.caught_beyond_fuzz_count,
                "max_bytecode_reduction_pct": self.max_bytecode_reduction_pct
            },
            "latent_packet_summary": {
                "expected_wire_bytes": EXPECTED_LATENT_WIRE_BYTES,
                "all_wire_bytes_256": self.all_wire_bytes_256,
                "cf_flips_verified_count": self.cf_flips_verified_count
            },
            "negative_controls": {
                "all_passed": self.negative_controls_all_passed,
                "cases": negs
            },
            "joined_steps": joined
        })
    }

    pub fn render_summary_md(&self) -> String {
        let mut md = String::new();
        writeln!(
            md,
            "# Trace Lab: Egglog Saturation & Latent Packet Span Join"
        )
        .expect("write");
        writeln!(md).expect("write");
        writeln!(md, "- **Experiment**: `{}`", self.experiment_id).expect("write");
        writeln!(
            md,
            "- **Valid**: `{}` (`conservation_exact = {}`, `all_wire_bytes_256 = {}`)",
            self.valid, self.conservation_exact, self.all_wire_bytes_256
        )
        .expect("write");
        writeln!(
            md,
            "- **Egglog CPU formal proofs vs GPU decode**: CPU `{}–{} ms` (sum `{} ms`) vs paired GPU decode `{} ms` (`ratio = {}`, GPU decode is `{}x` slower than CPU Egglog formal proofs!)",
            self.egglog_cpu_ms_min,
            self.egglog_cpu_ms_max,
            self.egglog_cpu_ms_sum,
            self.paired_gpu_decode_ms_sum_for_egglog,
            self.aggregate_egglog_cpu_to_gpu_ratio,
            self.aggregate_gpu_over_egglog_cpu_factor
        )
        .expect("write");
        writeln!(
            md,
            "- **Formal catches & compression**: `formal_proofs_post_sat_equal = {}`, `caught_beyond_fuzz_count = {}`, `max_bytecode_reduction_pct = {}%`, `cf_flips_verified = {}`",
            self.formal_proofs_post_sat_equal,
            self.caught_beyond_fuzz_count,
            self.max_bytecode_reduction_pct,
            self.cf_flips_verified_count
        )
        .expect("write");
        writeln!(
            md,
            "- **Negative controls**: `{}/{}` caught (`all_passed = {}`)",
            self.negative_controls.iter().filter(|c| c.caught).count(),
            self.negative_controls.len(),
            self.negative_controls_all_passed
        )
        .expect("write");
        writeln!(md).expect("write");
        writeln!(
            md,
            "| Run | Step | Wave | Egglog CPU (ms) | GPU Decode (ms) | GPU/Egglog | Wire B | Filler | Compose/E2E (ms) | CF Flip | Beyond Fuzz | Bytecode Red % |"
        )
        .expect("write");
        writeln!(
            md,
            "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- | --- | ---: |"
        )
        .expect("write");
        for r in &self.joined_steps {
            let eg_ms = r
                .formal_proof_cpu_ms
                .map_or_else(|| "—".into(), |v| format!("{v:.2}"));
            let gpu_ms = r
                .gpu_decode_ms
                .map_or_else(|| "—".into(), |v| format!("{v:.2}"));
            let factor = r
                .gpu_decode_over_egglog_cpu_factor
                .map_or_else(|| "—".into(), |v| format!("{v:.2}x"));
            let wire = r.wire_bytes.map_or_else(|| "—".into(), |v| v.to_string());
            let filler = r
                .filler_tokens
                .map_or_else(|| "—".into(), |v| v.to_string());
            let comp_e2e = match (r.compose_ms, r.e2e_ms) {
                (Some(c), Some(e)) => format!("{c:.1} / {e:.1}"),
                _ => "—".into(),
            };
            let cf = r
                .cf_flip_verified
                .map_or_else(|| "—".into(), |v| v.to_string());
            let bf = r
                .caught_beyond_fuzz
                .map_or_else(|| "—".into(), |v| v.to_string());
            let red = r
                .bytecode_reduction_pct
                .map_or_else(|| "—".into(), |v| format!("{v:.2}"));
            writeln!(
                md,
                "| `{}` | `{}` | `{}` | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                r.run_id,
                r.step_id,
                r.wave_id,
                eg_ms,
                gpu_ms,
                factor,
                wire,
                filler,
                comp_e2e,
                cf,
                bf,
                red
            )
            .expect("write");
        }
        if !self.violations.is_empty() {
            writeln!(md).expect("write");
            writeln!(md, "## Invariant Violations").expect("write");
            for v in &self.violations {
                writeln!(md, "- `{v}`").expect("write");
            }
        }
        md
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_fixture_parses_joins_and_passes_all_invariants() {
        let bundle = parse_bundle(DEFAULT_EGGLOG_LATENT_FIXTURE).expect("parse default fixture");
        let eval = evaluate(&bundle);
        assert!(eval.valid, "violations: {:?}", eval.violations);
        assert!(eval.conservation_exact);
        assert!(eval.all_wire_bytes_256);
        assert!(eval.negative_controls_all_passed);
        assert_eq!(eval.egglog_span_count, 4);
        assert_eq!(eval.latent_span_count, 4);
        assert_eq!(eval.gpu_span_count, 8);
        assert_eq!(eval.joined_egglog_gpu_steps, 4);
        assert_eq!(eval.joined_latent_gpu_steps, 4);
        assert_eq!(eval.caught_beyond_fuzz_count, 1);
        assert_eq!(eval.cf_flips_verified_count, 4);
        assert!((eval.egglog_cpu_ms_min - 53.1).abs() < 1e-3);
        assert!((eval.egglog_cpu_ms_max - 173.65).abs() < 1e-3);
        assert!((eval.max_bytecode_reduction_pct - 47.27).abs() < 1e-3);
        assert!(eval.aggregate_gpu_over_egglog_cpu_factor > 50.0);

        let report_bytes = serde_json::to_vec_pretty(&eval.report_json()).unwrap();
        let perfetto_bytes = serde_json::to_vec_pretty(&eval.perfetto_trace_json).unwrap();
        let md_bytes = eval.render_summary_md().into_bytes();
        assert_no_host_or_ip_leak(&report_bytes).unwrap();
        assert_no_host_or_ip_leak(&perfetto_bytes).unwrap();
        assert_no_host_or_ip_leak(&md_bytes).unwrap();
    }

    #[test]
    fn violation_fixture_flags_monotonicity_wire_bytes_and_timing() {
        let raw = include_bytes!("../fixtures/egglog-latent-spans/invariant_violation_sample.json");
        let bundle = parse_bundle(raw).expect("parse violation fixture");
        let eval = evaluate(&bundle);
        assert!(!eval.valid);
        assert!(!eval.all_wire_bytes_256);
        assert!(
            eval.violations
                .iter()
                .any(|v| v.contains("egglog-monotonicity-violation"))
        );
        assert!(
            eval.violations
                .iter()
                .any(|v| v.contains("egglog-enodes-lt-eclasses"))
        );
        assert!(
            eval.violations
                .iter()
                .any(|v| v.contains("latent-wire-bytes-not-256"))
        );
        assert!(
            eval.violations
                .iter()
                .any(|v| v.contains("latent-e2e-lt-compose"))
        );
    }

    #[test]
    fn leak_scanner_rejects_paths_and_ipv4() {
        let h = format!("{}{}{}", "/", "home", "/user/a");
        let u = format!("{}{}{}", "/", "Users", "/user/a");
        let r = format!("{}{}{}", "/", "root", "/a");
        let n = format!("{}{}{}{}{}", "/", "nix", "/", "store", "/abc");
        let ip = format!("{}.{}.{}.{}", 192, 168, 1, 244);
        assert!(contains_host_or_ip_leak(&h).is_some());
        assert!(contains_host_or_ip_leak(&u).is_some());
        assert!(contains_host_or_ip_leak(&r).is_some());
        assert!(contains_host_or_ip_leak(&n).is_some());
        assert!(contains_host_or_ip_leak(&ip).is_some());
        assert!(contains_host_or_ip_leak("version 1.2.3 ok").is_none());
    }
}

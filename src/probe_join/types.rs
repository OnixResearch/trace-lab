use serde_json::Value;

use crate::common::{
    Result, optional_str, reject_unknown_keys, require_array, require_bool, require_i64,
    require_object, require_str, require_u64, validate_json_strict,
};

pub const PROBE_JOIN_INPUT_MAX_BYTES: usize = 512 * 1024;
pub const PROBE_JOIN_BUNDLE_SCHEMA: &str = "trace-lab.probe-span-join-bundle.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockDomain {
    MonotonicNs,
    RealtimeNs,
}

impl ClockDomain {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "monotonic_ns" => Ok(Self::MonotonicNs),
            "realtime_ns" => Ok(Self::RealtimeNs),
            _ => Err("unsupported-clock-domain"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsdtSessionStatus {
    Attached,
    SkippedUnprivileged,
    FailedAsahiPageSize,
    FailedArmUsdtUntested,
}

impl UsdtSessionStatus {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "attached" => Ok(Self::Attached),
            "skipped_unprivileged" => Ok(Self::SkippedUnprivileged),
            "failed_asahi_page_size" => Ok(Self::FailedAsahiPageSize),
            "failed_arm_usdt_untested" => Ok(Self::FailedArmUsdtUntested),
            _ => Err("unsupported-usdt-status"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Attached => "attached",
            Self::SkippedUnprivileged => "skipped_unprivileged",
            Self::FailedAsahiPageSize => "failed_asahi_page_size",
            Self::FailedArmUsdtUntested => "failed_arm_usdt_untested",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverheadSample {
    pub wall_time_ms: u64,
    pub cpu_time_ms: u64,
    pub max_rss_kib: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsdtProbeSession {
    pub provider: String,
    pub register_probes_called: bool,
    pub reader_tool: String,
    pub status: UsdtSessionStatus,
    pub elevated_privileges_used: bool,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPlatformResult {
    pub host_id: String,
    pub arch: String,
    pub os: String,
    pub page_size_bytes: u64,
    pub no_root_tracing_works: bool,
    pub usdt_registers_and_fires: Option<bool>,
    pub bpftrace_attaches: Option<bool>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentStepRecord {
    pub run_id: String,
    pub step_id: String,
    pub source_kind: String,
    pub status: String,
    pub failure_class: Option<String>,
    pub start_ns: u64,
    pub end_ns: u64,
    pub clock_domain: ClockDomain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TracingSpanRecord {
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub run_id: String,
    pub step_id: String,
    pub thread_id: u64,
    pub target: String,
    pub name: String,
    pub start_ns: u64,
    pub end_ns: u64,
    pub clock_domain: ClockDomain,
    pub dropped_events: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsdtProbeRecord {
    pub probe_id: String,
    pub provider: String,
    pub probe_name: String,
    pub run_id: String,
    pub step_id: String,
    pub span_id: Option<String>,
    pub thread_id: u64,
    pub pid: u64,
    pub ts_ns: u64,
    pub clock_domain: ClockDomain,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeJoinBundle {
    pub experiment_id: String,
    pub workload_name: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub root_required_for_default: bool,
    pub realtime_to_monotonic_offset_ns: i64,
    pub max_allowed_clock_skew_ns: u64,
    pub overhead_disabled: OverheadSample,
    pub overhead_tracing: OverheadSample,
    pub overhead_usdt: Option<OverheadSample>,
    pub usdt_session: UsdtProbeSession,
    pub host_results: Vec<HostPlatformResult>,
    pub agent_steps: Vec<AgentStepRecord>,
    pub tracing_spans: Vec<TracingSpanRecord>,
    pub usdt_probes: Vec<UsdtProbeRecord>,
}

fn parse_overhead(v: &Value) -> Result<OverheadSample> {
    let m = require_object(v)?;
    reject_unknown_keys(m, &["wall_time_ms", "cpu_time_ms", "max_rss_kib"])?;
    let wall_time_ms = require_u64(m, "wall_time_ms")?;
    let cpu_time_ms = require_u64(m, "cpu_time_ms")?;
    let max_rss_kib = require_u64(m, "max_rss_kib")?;
    if wall_time_ms == 0 {
        return Err("invalid-overhead-measurement");
    }
    Ok(OverheadSample {
        wall_time_ms,
        cpu_time_ms,
        max_rss_kib,
    })
}

fn optional_bool(map: &serde_json::Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        _ => Err("missing-or-invalid-field"),
    }
}

// r[impl tracelab.probe-span-join.default-off-protocol]
pub fn parse_bundle(bytes: &[u8]) -> Result<ProbeJoinBundle> {
    if bytes.is_empty() || bytes.len() > PROBE_JOIN_INPUT_MAX_BYTES {
        return Err("input-size-out-of-bounds");
    }
    validate_json_strict(bytes, true)?;
    let root: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    let map = require_object(&root)?;
    reject_unknown_keys(
        map,
        &[
            "schema",
            "experiment_id",
            "workload_name",
            "default_off",
            "production_capture_enabled",
            "root_required_for_default",
            "realtime_to_monotonic_offset_ns",
            "max_allowed_clock_skew_ns",
            "overhead",
            "usdt_session",
            "host_results",
            "agent_steps",
            "tracing_spans",
            "usdt_probes",
        ],
    )?;

    if require_str(map, "schema")? != PROBE_JOIN_BUNDLE_SCHEMA {
        return Err("unsupported-schema");
    }
    let experiment_id = require_str(map, "experiment_id")?;
    let workload_name = require_str(map, "workload_name")?;
    let default_off = require_bool(map, "default_off")?;
    let production_capture_enabled = require_bool(map, "production_capture_enabled")?;
    let root_required_for_default = require_bool(map, "root_required_for_default")?;
    let realtime_to_monotonic_offset_ns = require_i64(map, "realtime_to_monotonic_offset_ns")?;
    let max_allowed_clock_skew_ns = require_u64(map, "max_allowed_clock_skew_ns")?;

    let ov = require_object(map.get("overhead").ok_or("missing-or-invalid-field")?)?;
    reject_unknown_keys(
        ov,
        &[
            "disabled_baseline",
            "tracing_export_enabled",
            "usdt_bpftrace_enabled",
        ],
    )?;
    let overhead_disabled = parse_overhead(
        ov.get("disabled_baseline")
            .ok_or("missing-or-invalid-field")?,
    )?;
    let overhead_tracing = parse_overhead(
        ov.get("tracing_export_enabled")
            .ok_or("missing-or-invalid-field")?,
    )?;
    let overhead_usdt = match ov.get("usdt_bpftrace_enabled") {
        None | Some(Value::Null) => None,
        Some(v) => Some(parse_overhead(v)?),
    };

    let us = require_object(map.get("usdt_session").ok_or("missing-or-invalid-field")?)?;
    reject_unknown_keys(
        us,
        &[
            "provider",
            "register_probes_called",
            "reader_tool",
            "status",
            "elevated_privileges_used",
            "note",
        ],
    )?;
    let usdt_session = UsdtProbeSession {
        provider: require_str(us, "provider")?,
        register_probes_called: require_bool(us, "register_probes_called")?,
        reader_tool: require_str(us, "reader_tool")?,
        status: UsdtSessionStatus::parse(&require_str(us, "status")?)?,
        elevated_privileges_used: require_bool(us, "elevated_privileges_used")?,
        note: require_str(us, "note")?,
    };

    let raw_hosts = require_array(map, "host_results")?;
    if raw_hosts.is_empty() || raw_hosts.len() > 16 {
        return Err("hosts-count-out-of-bounds");
    }
    let mut host_results = Vec::with_capacity(raw_hosts.len());
    for hv in raw_hosts {
        let hm = require_object(hv)?;
        reject_unknown_keys(
            hm,
            &[
                "host_id",
                "arch",
                "os",
                "page_size_bytes",
                "no_root_tracing_works",
                "usdt_registers_and_fires",
                "bpftrace_attaches",
                "note",
            ],
        )?;
        host_results.push(HostPlatformResult {
            host_id: require_str(hm, "host_id")?,
            arch: require_str(hm, "arch")?,
            os: require_str(hm, "os")?,
            page_size_bytes: require_u64(hm, "page_size_bytes")?,
            no_root_tracing_works: require_bool(hm, "no_root_tracing_works")?,
            usdt_registers_and_fires: optional_bool(hm, "usdt_registers_and_fires")?,
            bpftrace_attaches: optional_bool(hm, "bpftrace_attaches")?,
            note: require_str(hm, "note")?,
        });
    }

    let raw_steps = require_array(map, "agent_steps")?;
    if raw_steps.is_empty() || raw_steps.len() > 256 {
        return Err("steps-count-out-of-bounds");
    }
    let mut agent_steps = Vec::with_capacity(raw_steps.len());
    for sv in raw_steps {
        let sm = require_object(sv)?;
        reject_unknown_keys(
            sm,
            &[
                "run_id",
                "step_id",
                "source_kind",
                "status",
                "failure_class",
                "start_ns",
                "end_ns",
                "clock_domain",
            ],
        )?;
        let status = require_str(sm, "status")?;
        if !matches!(status.as_str(), "ok" | "failed") {
            return Err("unsupported-step-status");
        }
        let failure_class = optional_str(sm, "failure_class")?;
        if status == "failed" && failure_class.is_none() {
            return Err("missing-failure-class");
        }
        if status == "ok" && failure_class.is_some() {
            return Err("contradictory-failure-class");
        }
        let start_ns = require_u64(sm, "start_ns")?;
        let end_ns = require_u64(sm, "end_ns")?;
        if end_ns < start_ns {
            return Err("invalid-timestamp-order");
        }
        agent_steps.push(AgentStepRecord {
            run_id: require_str(sm, "run_id")?,
            step_id: require_str(sm, "step_id")?,
            source_kind: require_str(sm, "source_kind")?,
            status,
            failure_class,
            start_ns,
            end_ns,
            clock_domain: ClockDomain::parse(&require_str(sm, "clock_domain")?)?,
        });
    }

    let raw_spans = require_array(map, "tracing_spans")?;
    if raw_spans.len() > 1024 {
        return Err("spans-count-out-of-bounds");
    }
    let mut tracing_spans = Vec::with_capacity(raw_spans.len());
    for spv in raw_spans {
        let spm = require_object(spv)?;
        reject_unknown_keys(
            spm,
            &[
                "span_id",
                "parent_span_id",
                "run_id",
                "step_id",
                "thread_id",
                "target",
                "name",
                "start_ns",
                "end_ns",
                "clock_domain",
                "dropped_events",
            ],
        )?;
        let start_ns = require_u64(spm, "start_ns")?;
        let end_ns = require_u64(spm, "end_ns")?;
        if end_ns < start_ns {
            return Err("invalid-timestamp-order");
        }
        tracing_spans.push(TracingSpanRecord {
            span_id: require_str(spm, "span_id")?,
            parent_span_id: optional_str(spm, "parent_span_id")?,
            run_id: require_str(spm, "run_id")?,
            step_id: require_str(spm, "step_id")?,
            thread_id: require_u64(spm, "thread_id")?,
            target: require_str(spm, "target")?,
            name: require_str(spm, "name")?,
            start_ns,
            end_ns,
            clock_domain: ClockDomain::parse(&require_str(spm, "clock_domain")?)?,
            dropped_events: require_u64(spm, "dropped_events")?,
        });
    }

    let raw_probes = require_array(map, "usdt_probes")?;
    if raw_probes.len() > 1024 {
        return Err("probes-count-out-of-bounds");
    }
    let mut usdt_probes = Vec::with_capacity(raw_probes.len());
    for pv in raw_probes {
        let pm = require_object(pv)?;
        reject_unknown_keys(
            pm,
            &[
                "probe_id",
                "provider",
                "probe_name",
                "run_id",
                "step_id",
                "span_id",
                "thread_id",
                "pid",
                "ts_ns",
                "clock_domain",
            ],
        )?;
        usdt_probes.push(UsdtProbeRecord {
            probe_id: require_str(pm, "probe_id")?,
            provider: require_str(pm, "provider")?,
            probe_name: require_str(pm, "probe_name")?,
            run_id: require_str(pm, "run_id")?,
            step_id: require_str(pm, "step_id")?,
            span_id: optional_str(pm, "span_id")?,
            thread_id: require_u64(pm, "thread_id")?,
            pid: require_u64(pm, "pid")?,
            ts_ns: require_u64(pm, "ts_ns")?,
            clock_domain: ClockDomain::parse(&require_str(pm, "clock_domain")?)?,
        });
    }

    Ok(ProbeJoinBundle {
        experiment_id,
        workload_name,
        default_off,
        production_capture_enabled,
        root_required_for_default,
        realtime_to_monotonic_offset_ns,
        max_allowed_clock_skew_ns,
        overhead_disabled,
        overhead_tracing,
        overhead_usdt,
        usdt_session,
        host_results,
        agent_steps,
        tracing_spans,
        usdt_probes,
    })
}

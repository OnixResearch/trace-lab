use std::collections::BTreeSet;

use serde_json::Value;

use crate::common::{
    Result, optional_str, reject_unknown_keys, require_array, require_bool, require_object,
    require_str, require_string_list, require_u64, validate_json_strict,
};

pub const OTEL_INPUT_MAX_BYTES: usize = 512 * 1024;
pub const OTEL_BUNDLE_SCHEMA: &str = "trace-lab.otel-store-benchmark-bundle.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelfHostedStoreKind {
    PhoenixSelfHost,
    LangfuseSelfHost,
}

impl SelfHostedStoreKind {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "phoenix_self_host" => Ok(Self::PhoenixSelfHost),
            "langfuse_self_host" => Ok(Self::LangfuseSelfHost),
            "langfuse_cloud" | "phoenix_cloud" | "langsmith" | "judgment_cloud" => {
                Err("hosted-saas-forbidden")
            }
            _ => Err("unsupported-store-kind"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::PhoenixSelfHost => "phoenix_self_host",
            Self::LangfuseSelfHost => "langfuse_self_host",
        }
    }

    pub fn otlp_transport(self) -> &'static str {
        match self {
            Self::PhoenixSelfHost => "otlp_http_or_grpc (/v1/traces)",
            Self::LangfuseSelfHost => "otlp_http_only (/api/public/otel; gRPC unsupported)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtelMessage {
    pub role: String,
    pub kind: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtelTurnInput {
    pub turn_index: u64,
    pub operation: String,
    pub model: String,
    pub tool_name: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub new_messages: Vec<OtelMessage>,
    pub response_message: OtelMessage,
    pub dropped_by_best_effort_exporter: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtelSampleRun {
    pub run_id: String,
    pub source_kind: String,
    pub source_commit: String,
    pub agent_name: String,
    pub upstream_shell_stdout_omitted: bool,
    pub upstream_teacher_text_omitted: bool,
    pub upstream_ingest_truncated: bool,
    pub animus_default_redaction: bool,
    pub custom_attributes: Vec<String>,
    pub turns: Vec<OtelTurnInput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtelQuerySpec {
    pub query_id: String,
    pub keyword: String,
    pub self_hosted_store_latency_us: u64,
    pub local_jsonl_latency_us: u64,
    pub layout_b_latency_us: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtelBenchmarkBundle {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub hosted_saas_used: bool,
    pub target_store: SelfHostedStoreKind,
    pub target_endpoint: String,
    pub store_version_pin: String,
    pub semantic_conventions_genai_rev: String,
    pub hardware_profile: String,
    pub store_content_cap_bytes: u64,
    pub store_supports_native_layout_b: bool,
    pub store_dropped_attributes: Vec<String>,
    pub rsi_lab_commit: String,
    pub animus_commit: String,
    pub trace_lab_commit: String,
    pub runs: Vec<OtelSampleRun>,
    pub queries: Vec<OtelQuerySpec>,
}

pub fn is_loopback_endpoint(endpoint: &str) -> bool {
    let rest = if let Some(r) = endpoint.strip_prefix("http://127.0.0.1:") {
        r
    } else if let Some(r) = endpoint.strip_prefix("http://localhost:") {
        r
    } else if let Some(r) = endpoint.strip_prefix("http://[::1]:") {
        r
    } else {
        return false;
    };

    let (port_str, after_port) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };

    if port_str.is_empty() || port_str.len() > 5 || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(port) = port_str.parse::<u16>() else {
        return false;
    };
    if port == 0 {
        return false;
    }

    // `after_port` is either empty or starts with '/', so authority ends cleanly after the port.
    // Also reject any userinfo `@` or query/fragment authority confusion before path.
    after_port.is_empty() || after_port.starts_with('/')
}

// r[impl tracelab.otel-store-benchmark.mapping]
pub fn parse_bundle(bytes: &[u8]) -> Result<OtelBenchmarkBundle> {
    if bytes.is_empty() || bytes.len() > OTEL_INPUT_MAX_BYTES {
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
            "default_off",
            "production_capture_enabled",
            "hosted_saas_used",
            "target_store",
            "target_endpoint",
            "store_version_pin",
            "semantic_conventions_genai_rev",
            "hardware_profile",
            "store_content_cap_bytes",
            "store_supports_native_layout_b",
            "store_dropped_attributes",
            "pinned_commits",
            "runs",
            "queries",
        ],
    )?;

    if require_str(map, "schema")? != OTEL_BUNDLE_SCHEMA {
        return Err("unsupported-schema");
    }
    let experiment_id = require_str(map, "experiment_id")?;
    let default_off = require_bool(map, "default_off")?;
    let production_capture_enabled = require_bool(map, "production_capture_enabled")?;
    let hosted_saas_used = require_bool(map, "hosted_saas_used")?;
    let target_store = SelfHostedStoreKind::parse(&require_str(map, "target_store")?)?;
    let target_endpoint = require_str(map, "target_endpoint")?;
    let store_version_pin = require_str(map, "store_version_pin")?;
    let semantic_conventions_genai_rev = require_str(map, "semantic_conventions_genai_rev")?;
    let hardware_profile = require_str(map, "hardware_profile")?;
    let store_content_cap_bytes = require_u64(map, "store_content_cap_bytes")?;
    if store_content_cap_bytes == 0 {
        return Err("invalid-content-cap");
    }
    let store_supports_native_layout_b = require_bool(map, "store_supports_native_layout_b")?;
    let store_dropped_attributes = require_string_list(map, "store_dropped_attributes")?;

    let commits = require_object(
        map.get("pinned_commits")
            .ok_or("missing-or-invalid-field")?,
    )?;
    reject_unknown_keys(commits, &["rsi_lab", "animus", "trace_lab"])?;
    let rsi_lab_commit = require_str(commits, "rsi_lab")?;
    let animus_commit = require_str(commits, "animus")?;
    let trace_lab_commit = require_str(commits, "trace_lab")?;

    let raw_runs = require_array(map, "runs")?;
    if raw_runs.is_empty() || raw_runs.len() > 64 {
        return Err("runs-count-out-of-bounds");
    }
    let mut seen_runs = BTreeSet::new();
    let mut runs = Vec::with_capacity(raw_runs.len());
    for rv in raw_runs {
        let rm = require_object(rv)?;
        reject_unknown_keys(
            rm,
            &[
                "run_id",
                "source_kind",
                "source_commit",
                "agent_name",
                "upstream_shell_stdout_omitted",
                "upstream_teacher_text_omitted",
                "upstream_ingest_truncated",
                "animus_default_redaction",
                "custom_attributes",
                "turns",
            ],
        )?;
        let run_id = require_str(rm, "run_id")?;
        if !seen_runs.insert(run_id.clone()) {
            return Err("duplicate-run-id");
        }
        let source_kind = require_str(rm, "source_kind")?;
        if !matches!(
            source_kind.as_str(),
            "rsi_lab_jsonl" | "rsi_lab_harbor_receipt" | "animus_session_export"
        ) {
            return Err("unsupported-source-kind");
        }
        let source_commit = require_str(rm, "source_commit")?;
        let agent_name = require_str(rm, "agent_name")?;
        let upstream_shell_stdout_omitted = require_bool(rm, "upstream_shell_stdout_omitted")?;
        let upstream_teacher_text_omitted = require_bool(rm, "upstream_teacher_text_omitted")?;
        let upstream_ingest_truncated = require_bool(rm, "upstream_ingest_truncated")?;
        let animus_default_redaction = require_bool(rm, "animus_default_redaction")?;
        let custom_attributes = require_string_list(rm, "custom_attributes")?;

        let raw_turns = require_array(rm, "turns")?;
        if raw_turns.is_empty() || raw_turns.len() > 256 {
            return Err("turns-count-out-of-bounds");
        }
        let mut turns = Vec::with_capacity(raw_turns.len());
        for (idx, tv) in raw_turns.iter().enumerate() {
            let tm = require_object(tv)?;
            reject_unknown_keys(
                tm,
                &[
                    "turn_index",
                    "operation",
                    "model",
                    "tool_name",
                    "input_tokens",
                    "output_tokens",
                    "new_messages",
                    "response_message",
                    "dropped_by_best_effort_exporter",
                ],
            )?;
            let turn_index = require_u64(tm, "turn_index")?;
            if turn_index != idx as u64 {
                return Err("non-sequential-turn-index");
            }
            let operation = require_str(tm, "operation")?;
            if !matches!(
                operation.as_str(),
                "create_agent" | "invoke_agent" | "invoke_workflow" | "execute_tool" | "chat"
            ) {
                return Err("unsupported-genai-operation");
            }
            let model = require_str(tm, "model")?;
            let tool_name = optional_str(tm, "tool_name")?;
            let input_tokens = require_u64(tm, "input_tokens")?;
            let output_tokens = require_u64(tm, "output_tokens")?;
            let raw_msgs = require_array(tm, "new_messages")?;
            if raw_msgs.is_empty() {
                return Err("empty-turn-messages");
            }
            let mut new_messages = Vec::with_capacity(raw_msgs.len());
            for mv in raw_msgs {
                new_messages.push(parse_message(mv)?);
            }
            let response_message = parse_message(
                tm.get("response_message")
                    .ok_or("missing-or-invalid-field")?,
            )?;
            let dropped_by_best_effort_exporter =
                require_bool(tm, "dropped_by_best_effort_exporter")?;

            turns.push(OtelTurnInput {
                turn_index,
                operation,
                model,
                tool_name,
                input_tokens,
                output_tokens,
                new_messages,
                response_message,
                dropped_by_best_effort_exporter,
            });
        }

        runs.push(OtelSampleRun {
            run_id,
            source_kind,
            source_commit,
            agent_name,
            upstream_shell_stdout_omitted,
            upstream_teacher_text_omitted,
            upstream_ingest_truncated,
            animus_default_redaction,
            custom_attributes,
            turns,
        });
    }

    let raw_queries = require_array(map, "queries")?;
    if raw_queries.is_empty() || raw_queries.len() > 64 {
        return Err("queries-count-out-of-bounds");
    }
    let mut seen_qids = BTreeSet::new();
    let mut queries = Vec::with_capacity(raw_queries.len());
    for qv in raw_queries {
        let qm = require_object(qv)?;
        reject_unknown_keys(
            qm,
            &[
                "query_id",
                "keyword",
                "self_hosted_store_latency_us",
                "local_jsonl_latency_us",
                "layout_b_latency_us",
            ],
        )?;
        let query_id = require_str(qm, "query_id")?;
        if !seen_qids.insert(query_id.clone()) {
            return Err("duplicate-query-id");
        }
        let keyword = require_str(qm, "keyword")?;
        let self_hosted_store_latency_us = require_u64(qm, "self_hosted_store_latency_us")?;
        let local_jsonl_latency_us = require_u64(qm, "local_jsonl_latency_us")?;
        let layout_b_latency_us = require_u64(qm, "layout_b_latency_us")?;
        queries.push(OtelQuerySpec {
            query_id,
            keyword,
            self_hosted_store_latency_us,
            local_jsonl_latency_us,
            layout_b_latency_us,
        });
    }

    Ok(OtelBenchmarkBundle {
        experiment_id,
        default_off,
        production_capture_enabled,
        hosted_saas_used,
        target_store,
        target_endpoint,
        store_version_pin,
        semantic_conventions_genai_rev,
        hardware_profile,
        store_content_cap_bytes,
        store_supports_native_layout_b,
        store_dropped_attributes,
        rsi_lab_commit,
        animus_commit,
        trace_lab_commit,
        runs,
        queries,
    })
}

fn parse_message(v: &Value) -> Result<OtelMessage> {
    let mm = require_object(v)?;
    reject_unknown_keys(mm, &["role", "kind", "content"])?;
    let role = require_str(mm, "role")?;
    let kind = require_str(mm, "kind")?;
    let content = require_str(mm, "content")?;
    if !matches!(role.as_str(), "system" | "user" | "assistant" | "tool") {
        return Err("unsupported-message-role");
    }
    if !matches!(kind.as_str(), "prompt" | "tool_result" | "model_response") {
        return Err("unsupported-message-kind");
    }
    Ok(OtelMessage {
        role,
        kind,
        content,
    })
}

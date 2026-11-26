use std::collections::BTreeSet;

use serde_json::Value;

use crate::common::{
    Result, optional_str, optional_u64, reject_unknown_keys, require_array, require_bool,
    require_object, require_str, require_u64, validate_json_strict,
};
use crate::trajectory_store::regex_nfa::Regex;

pub const TRAJECTORY_INPUT_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const TRAJECTORY_BUNDLE_SCHEMA: &str = "trace-lab.trajectory-store-benchmark-bundle.v1";

/// Runtime configuration for the reference-linked TrajectoryStore benchmark.
/// Remains disabled by default (`enabled == false`) and requires explicit opt-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrajectoryStoreConfig {
    pub enabled: bool,
    pub min_turns_required: u64,
    pub verify_sha256: bool,
    pub run_negative_controls: bool,
}

impl Default for TrajectoryStoreConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            min_turns_required: 200,
            verify_sha256: true,
            run_negative_controls: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryKind {
    Keyword,
    Substring,
    Regex,
}

impl QueryKind {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "keyword" => Ok(Self::Keyword),
            "substring" => Ok(Self::Substring),
            "regex" => Ok(Self::Regex),
            _ => Err("unsupported-query-kind"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Substring => "substring",
            Self::Regex => "regex",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrajectoryQuerySpec {
    pub query_id: String,
    pub kind: QueryKind,
    pub pattern: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrajectoryMessage {
    pub role: String,
    pub kind: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrajectoryTurnInput {
    pub run_id: String,
    pub turn_index: u64,
    pub parent_turn_index: Option<u64>,
    pub branch_id: String,
    pub operation: String,
    pub model: String,
    pub tool_name: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub new_messages: Vec<TrajectoryMessage>,
    pub response_message: TrajectoryMessage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchForkSpec {
    pub fork_turn_index: u64,
    pub parent_turn_index: u64,
    pub branch_id: String,
    pub branch_context: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlantedSignalSpec {
    pub turn_index: u64,
    pub target_field: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratorSpec {
    pub run_id: String,
    pub model: String,
    pub turn_count: u64,
    pub seed: u64,
    pub system_prompt: String,
    pub shared_context_prefix: String,
    pub repeated_context_snippet: String,
    pub repeated_context_interval: u64,
    pub branch_forks: Vec<BranchForkSpec>,
    pub planted_signals: Vec<PlantedSignalSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExplicitRunSpec {
    pub run_id: String,
    pub turns: Vec<TrajectoryTurnInput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkloadSpec {
    Generator(GeneratorSpec),
    Explicit(Vec<ExplicitRunSpec>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrajectoryBenchmarkBundle {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub hosted_saas_used: bool,
    pub hardware_profile: String,
    pub rsi_lab_commit: String,
    pub animus_commit: String,
    pub trace_lab_commit: String,
    pub workload: WorkloadSpec,
    pub queries: Vec<TrajectoryQuerySpec>,
}

// r[impl tracelab.trajectory-store.default-off]
pub fn parse_bundle(bytes: &[u8]) -> Result<TrajectoryBenchmarkBundle> {
    if bytes.is_empty() || bytes.len() > TRAJECTORY_INPUT_MAX_BYTES {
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
            "hardware_profile",
            "pinned_commits",
            "workload_mode",
            "generator",
            "runs",
            "queries",
        ],
    )?;

    if require_str(map, "schema")? != TRAJECTORY_BUNDLE_SCHEMA {
        return Err("unsupported-schema");
    }
    let experiment_id = require_str(map, "experiment_id")?;
    let default_off = require_bool(map, "default_off")?;
    let production_capture_enabled = require_bool(map, "production_capture_enabled")?;
    let hosted_saas_used = require_bool(map, "hosted_saas_used")?;
    let hardware_profile = require_str(map, "hardware_profile")?;

    let commits = require_object(
        map.get("pinned_commits")
            .ok_or("missing-or-invalid-field")?,
    )?;
    reject_unknown_keys(commits, &["rsi_lab", "animus", "trace_lab"])?;
    let rsi_lab_commit = require_str(commits, "rsi_lab")?;
    let animus_commit = require_str(commits, "animus")?;
    let trace_lab_commit = require_str(commits, "trace_lab")?;

    let workload_mode = require_str(map, "workload_mode")?;
    let workload = match workload_mode.as_str() {
        "deterministic_generator" => {
            if map.contains_key("runs") {
                return Err("conflicting-workload-fields");
            }
            let gen_val = map.get("generator").ok_or("missing-or-invalid-field")?;
            WorkloadSpec::Generator(parse_generator(gen_val)?)
        }
        "explicit_runs" => {
            if map.contains_key("generator") {
                return Err("conflicting-workload-fields");
            }
            let raw_runs = require_array(map, "runs")?;
            if raw_runs.is_empty() || raw_runs.len() > 32 {
                return Err("runs-count-out-of-bounds");
            }
            WorkloadSpec::Explicit(parse_explicit_runs(raw_runs)?)
        }
        _ => return Err("unsupported-workload-mode"),
    };

    let raw_queries = require_array(map, "queries")?;
    if raw_queries.is_empty() || raw_queries.len() > 64 {
        return Err("queries-count-out-of-bounds");
    }
    let mut seen_qids = BTreeSet::new();
    let mut queries = Vec::with_capacity(raw_queries.len());
    for qv in raw_queries {
        let qm = require_object(qv)?;
        reject_unknown_keys(qm, &["query_id", "kind", "pattern"])?;
        let query_id = require_str(qm, "query_id")?;
        if !seen_qids.insert(query_id.clone()) {
            return Err("duplicate-query-id");
        }
        let kind = QueryKind::parse(&require_str(qm, "kind")?)?;
        let pattern = require_str(qm, "pattern")?;
        if kind == QueryKind::Regex {
            Regex::compile(&pattern)?;
        }
        queries.push(TrajectoryQuerySpec {
            query_id,
            kind,
            pattern,
        });
    }

    Ok(TrajectoryBenchmarkBundle {
        experiment_id,
        default_off,
        production_capture_enabled,
        hosted_saas_used,
        hardware_profile,
        rsi_lab_commit,
        animus_commit,
        trace_lab_commit,
        workload,
        queries,
    })
}

fn parse_generator(v: &Value) -> Result<GeneratorSpec> {
    let gm = require_object(v)?;
    reject_unknown_keys(
        gm,
        &[
            "run_id",
            "model",
            "turn_count",
            "seed",
            "system_prompt",
            "shared_context_prefix",
            "repeated_context_snippet",
            "repeated_context_interval",
            "branch_forks",
            "planted_signals",
        ],
    )?;
    let run_id = require_str(gm, "run_id")?;
    let model = require_str(gm, "model")?;
    let turn_count = require_u64(gm, "turn_count")?;
    if turn_count == 0 || turn_count > 2000 {
        return Err("turns-count-out-of-bounds");
    }
    let seed = require_u64(gm, "seed")?;
    let system_prompt = require_str(gm, "system_prompt")?;
    let shared_context_prefix = require_str(gm, "shared_context_prefix")?;
    let repeated_context_snippet = require_str(gm, "repeated_context_snippet")?;
    let repeated_context_interval = require_u64(gm, "repeated_context_interval")?;
    if repeated_context_interval == 0 {
        return Err("invalid-repeat-interval");
    }

    let raw_forks = require_array(gm, "branch_forks")?;
    let mut seen_forks = BTreeSet::new();
    let mut branch_forks = Vec::with_capacity(raw_forks.len());
    for fv in raw_forks {
        let fm = require_object(fv)?;
        reject_unknown_keys(
            fm,
            &[
                "fork_turn_index",
                "parent_turn_index",
                "branch_id",
                "branch_context",
            ],
        )?;
        let fork_turn_index = require_u64(fm, "fork_turn_index")?;
        let parent_turn_index = require_u64(fm, "parent_turn_index")?;
        if fork_turn_index == 0
            || fork_turn_index >= turn_count
            || parent_turn_index >= fork_turn_index
        {
            return Err("invalid-branch-fork");
        }
        if !seen_forks.insert(fork_turn_index) {
            return Err("duplicate-branch-fork");
        }
        branch_forks.push(BranchForkSpec {
            fork_turn_index,
            parent_turn_index,
            branch_id: require_str(fm, "branch_id")?,
            branch_context: require_str(fm, "branch_context")?,
        });
    }

    let raw_signals = require_array(gm, "planted_signals")?;
    let mut planted_signals = Vec::with_capacity(raw_signals.len());
    for sv in raw_signals {
        let sm = require_object(sv)?;
        reject_unknown_keys(sm, &["turn_index", "target_field", "text"])?;
        let turn_index = require_u64(sm, "turn_index")?;
        if turn_index >= turn_count {
            return Err("invalid-planted-signal-turn");
        }
        let target_field = require_str(sm, "target_field")?;
        if !matches!(target_field.as_str(), "new_message" | "response_message") {
            return Err("invalid-planted-signal-target");
        }
        let text = require_str(sm, "text")?;
        planted_signals.push(PlantedSignalSpec {
            turn_index,
            target_field,
            text,
        });
    }

    Ok(GeneratorSpec {
        run_id,
        model,
        turn_count,
        seed,
        system_prompt,
        shared_context_prefix,
        repeated_context_snippet,
        repeated_context_interval,
        branch_forks,
        planted_signals,
    })
}

fn parse_explicit_runs(raw_runs: &[Value]) -> Result<Vec<ExplicitRunSpec>> {
    let mut seen_runs = BTreeSet::new();
    let mut runs = Vec::with_capacity(raw_runs.len());
    for rv in raw_runs {
        let rm = require_object(rv)?;
        reject_unknown_keys(rm, &["run_id", "turns"])?;
        let run_id = require_str(rm, "run_id")?;
        if !seen_runs.insert(run_id.clone()) {
            return Err("duplicate-run-id");
        }
        let raw_turns = require_array(rm, "turns")?;
        if raw_turns.is_empty() || raw_turns.len() > 2000 {
            return Err("turns-count-out-of-bounds");
        }
        let mut turns = Vec::with_capacity(raw_turns.len());
        for (idx, tv) in raw_turns.iter().enumerate() {
            let tm = require_object(tv)?;
            reject_unknown_keys(
                tm,
                &[
                    "turn_index",
                    "parent_turn_index",
                    "branch_id",
                    "operation",
                    "model",
                    "tool_name",
                    "input_tokens",
                    "output_tokens",
                    "new_messages",
                    "response_message",
                ],
            )?;
            let turn_index = require_u64(tm, "turn_index")?;
            if turn_index != idx as u64 {
                return Err("non-sequential-turn-index");
            }
            let parent_turn_index = optional_u64(tm, "parent_turn_index")?;
            if turn_index == 0 {
                if parent_turn_index.is_some() {
                    return Err("invalid-parent-turn");
                }
            } else if let Some(p) = parent_turn_index
                && p >= turn_index
            {
                return Err("invalid-parent-turn");
            }
            let branch_id = require_str(tm, "branch_id")?;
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
            turns.push(TrajectoryTurnInput {
                run_id: run_id.clone(),
                turn_index,
                parent_turn_index,
                branch_id,
                operation,
                model,
                tool_name,
                input_tokens,
                output_tokens,
                new_messages,
                response_message,
            });
        }
        runs.push(ExplicitRunSpec { run_id, turns });
    }
    Ok(runs)
}

fn parse_message(v: &Value) -> Result<TrajectoryMessage> {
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
    Ok(TrajectoryMessage {
        role,
        kind,
        content,
    })
}

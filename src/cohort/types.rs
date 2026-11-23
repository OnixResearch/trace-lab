use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::cohort::json_guard::{Issue, Result, validate_json_payload};
use crate::packed;

pub const COHORT_INPUT_MAX_BYTES: usize = 512 * 1024;
pub const MAX_RETAINED_ROWS: usize = 1024;
pub const MAX_EVAL_CASES: usize = 512;
pub const MAX_BODY_BYTES_PER_ROW: usize = 16 * 1024;
pub const MAX_TAGS_PER_ROW: usize = 16;
pub const MAX_PINNED_REPOS: usize = 16;
pub const BUNDLE_SCHEMA: &str = "trace-lab.failed-trace-cohort-bundle.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Split {
    Train,
    Val,
    Test,
}

impl Split {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "train" => Ok(Self::Train),
            "val" => Ok(Self::Val),
            "test" => Ok(Self::Test),
            _ => Err("invalid-split"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Train => "train",
            Self::Val => "val",
            Self::Test => "test",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceKind {
    RsiLabJsonl,
    RsiLabHarborReceipt,
    AnimusSessionExport,
}

impl SourceKind {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "rsi_lab_jsonl" => Ok(Self::RsiLabJsonl),
            "rsi_lab_harbor_receipt" => Ok(Self::RsiLabHarborReceipt),
            "animus_session_export" => Ok(Self::AnimusSessionExport),
            _ => Err("invalid-source-kind"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RsiLabJsonl => "rsi_lab_jsonl",
            Self::RsiLabHarborReceipt => "rsi_lab_harbor_receipt",
            Self::AnimusSessionExport => "animus_session_export",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TraceStatus {
    Failed,
    TimedOut,
    Unparsed,
    Skipped,
    Passed,
}

impl TraceStatus {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "failed" => Ok(Self::Failed),
            "timed_out" => Ok(Self::TimedOut),
            "unparsed" => Ok(Self::Unparsed),
            "skipped" => Ok(Self::Skipped),
            "passed" => Ok(Self::Passed),
            _ => Err("invalid-trace-status"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Unparsed => "unparsed",
            Self::Skipped => "skipped",
            Self::Passed => "passed",
        }
    }

    pub fn is_failure(self) -> bool {
        !matches!(self, Self::Passed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CurationDecision {
    KeepForCohort,
    ExcludeRedacted,
    ExcludeDuplicate,
    Unreviewed,
}

impl CurationDecision {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "keep_for_cohort" => Ok(Self::KeepForCohort),
            "exclude_redacted" => Ok(Self::ExcludeRedacted),
            "exclude_duplicate" => Ok(Self::ExcludeDuplicate),
            "unreviewed" => Ok(Self::Unreviewed),
            _ => Err("invalid-curation-decision"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::KeepForCohort => "keep_for_cohort",
            Self::ExcludeRedacted => "exclude_redacted",
            Self::ExcludeDuplicate => "exclude_duplicate",
            Self::Unreviewed => "unreviewed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutcomeStatus {
    CompletedParsed,
    Unparsed,
    TimedOut,
    Errored,
    Skipped,
}

impl OutcomeStatus {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "completed_parsed" => Ok(Self::CompletedParsed),
            "unparsed" => Ok(Self::Unparsed),
            "timed_out" => Ok(Self::TimedOut),
            "errored" => Ok(Self::Errored),
            "skipped" => Ok(Self::Skipped),
            _ => Err("invalid-outcome-status"),
        }
    }

    #[allow(dead_code)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CompletedParsed => "completed_parsed",
            Self::Unparsed => "unparsed",
            Self::TimedOut => "timed_out",
            Self::Errored => "errored",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrainingBudget {
    pub max_train_examples: u64,
    pub max_train_tokens: u64,
    pub max_train_steps: u64,
    pub max_wall_time_ms: u64,
    pub eval_suite_id: String,
    pub eval_suite_blake3: String,
}

impl TrainingBudget {
    pub fn to_json(&self) -> Value {
        json!({
            "max_train_examples": self.max_train_examples,
            "max_train_tokens": self.max_train_tokens,
            "max_train_steps": self.max_train_steps,
            "max_wall_time_ms": self.max_wall_time_ms,
            "eval_suite_id": self.eval_suite_id,
            "eval_suite_blake3": self.eval_suite_blake3,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrainingSpend {
    pub train_examples: u64,
    pub train_tokens: u64,
    pub train_steps: u64,
    pub wall_time_ms: u64,
}

impl TrainingSpend {
    pub fn to_json(&self) -> Value {
        json!({
            "train_examples": self.train_examples,
            "train_tokens": self.train_tokens,
            "train_steps": self.train_steps,
            "wall_time_ms": self.wall_time_ms,
        })
    }

    pub fn is_zero(&self) -> bool {
        self.train_examples == 0
            && self.train_tokens == 0
            && self.train_steps == 0
            && self.wall_time_ms == 0
    }

    pub fn within_budget(&self, budget: &TrainingBudget) -> bool {
        self.train_examples <= budget.max_train_examples
            && self.train_tokens <= budget.max_train_tokens
            && self.train_steps <= budget.max_train_steps
            && self.wall_time_ms <= budget.max_wall_time_ms
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainedTraceRow {
    pub row_id: String,
    pub trace_id: String,
    pub request_fingerprint: String,
    pub split: Split,
    pub source_kind: SourceKind,
    pub source_commit: String,
    pub task_family: String,
    pub status: TraceStatus,
    pub failure_class: Option<String>,
    pub tags: Vec<String>,
    pub curation_decision: CurationDecision,
    pub curation_note: String,
    pub redaction_applied: bool,
    pub truncation_note: String,
    pub body: Value,
    pub body_bytes: usize,
    pub body_blake3: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvalCase {
    pub case_id: String,
    pub trace_id: String,
    pub request_fingerprint: String,
    pub task_family: String,
    pub source_kind: SourceKind,
}

impl EvalCase {
    pub fn to_json(&self) -> Value {
        json!({
            "case_id": self.case_id,
            "trace_id": self.trace_id,
            "request_fingerprint": self.request_fingerprint,
            "task_family": self.task_family,
            "source_kind": self.source_kind.as_str(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvalOutcome {
    pub case_id: String,
    pub status: OutcomeStatus,
    pub format_valid: bool,
    pub independent_check_passed: bool,
    pub model_judge_accepted: Option<bool>,
    pub generation_time_ms: u64,
    pub failure_class: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmInput {
    pub arm_id: String,
    pub uses_failed_traces: bool,
    pub curated_row_ids: Vec<String>,
    pub budget: TrainingBudget,
    pub spent: TrainingSpend,
    pub outcomes: Vec<EvalOutcome>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CohortBundle {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub pinned_commits: BTreeMap<String, String>,
    pub replay_boundary_note: String,
    pub declared_budget: TrainingBudget,
    pub retained_traces: Vec<RetainedTraceRow>,
    pub eval_cases: Vec<EvalCase>,
    pub base_model_baseline: Option<ArmInput>,
    pub no_trace_control: ArmInput,
    pub failed_trace_curated: ArmInput,
}

impl CohortBundle {
    pub fn canonical_eval_suite_blake3(&self) -> String {
        let mut sorted: Vec<&EvalCase> = self.eval_cases.iter().collect();
        sorted.sort_by(|a, b| a.case_id.cmp(&b.case_id));
        let values: Vec<Value> = sorted.into_iter().map(EvalCase::to_json).collect();
        let bytes = serde_json::to_vec(&values).expect("serialize canonical eval suite");
        blake3::hash(&bytes).to_hex().to_string()
    }
}

// r[impl tracelab.failed-trace-cohort.index]
pub fn parse_bundle(bytes: &[u8]) -> Result<CohortBundle> {
    if bytes.is_empty() || bytes.len() > COHORT_INPUT_MAX_BYTES {
        return Err("input-byte-bound");
    }
    validate_json_payload(bytes)?;
    let root: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    let obj = root.as_object().ok_or("input-root-object")?;
    if obj.len() != 10 {
        return Err("input-root-arity");
    }

    let schema = require_str(obj, "schema", "input-schema")?;
    if schema != BUNDLE_SCHEMA {
        return Err("input-schema");
    }

    let experiment_id = require_identifier(obj, "experiment_id", "invalid-experiment-id")?;
    let default_off = require_bool(obj, "default_off", "invalid-default-off")?;
    let production_capture_enabled = require_bool(
        obj,
        "production_capture_enabled",
        "invalid-production-capture",
    )?;

    let pinned_raw = obj
        .get("pinned_commits")
        .and_then(Value::as_object)
        .ok_or("invalid-pinned-commits")?;
    if pinned_raw.is_empty() || pinned_raw.len() > MAX_PINNED_REPOS {
        return Err("invalid-pinned-commits");
    }
    let mut pinned_commits = BTreeMap::new();
    for (repo, val) in pinned_raw {
        if !is_identifier(repo) {
            return Err("invalid-pinned-commits");
        }
        let commit = val.as_str().ok_or("invalid-pinned-commits")?;
        if !is_git_commit(commit) {
            return Err("invalid-pinned-commits");
        }
        pinned_commits.insert(repo.clone(), commit.to_owned());
    }

    let replay_boundary_note =
        require_safe_text(obj, "replay_boundary_note", 512, "invalid-replay-boundary")?;
    let declared_budget = parse_budget(
        obj.get("declared_budget")
            .and_then(Value::as_object)
            .ok_or("invalid-declared-budget")?,
    )?;

    let raw_traces = obj
        .get("retained_traces")
        .and_then(Value::as_array)
        .ok_or("invalid-retained-traces")?;
    if raw_traces.is_empty() || raw_traces.len() > MAX_RETAINED_ROWS {
        return Err("retained-traces-bound");
    }
    let mut retained_traces = Vec::with_capacity(raw_traces.len());
    let mut seen_row_ids = BTreeSet::new();
    for raw in raw_traces {
        let row = parse_retained_trace(raw)?;
        if !seen_row_ids.insert(row.row_id.clone()) {
            return Err("duplicate-row-id");
        }
        retained_traces.push(row);
    }

    let raw_eval = obj
        .get("eval_cases")
        .and_then(Value::as_array)
        .ok_or("invalid-eval-cases")?;
    if raw_eval.is_empty() || raw_eval.len() > MAX_EVAL_CASES {
        return Err("eval-cases-bound");
    }
    let mut eval_cases = Vec::with_capacity(raw_eval.len());
    let mut seen_case_ids = BTreeSet::new();
    for raw in raw_eval {
        let ec = parse_eval_case(raw)?;
        if !seen_case_ids.insert(ec.case_id.clone()) {
            return Err("duplicate-case-id");
        }
        eval_cases.push(ec);
    }

    let arms_obj = obj
        .get("arms")
        .and_then(Value::as_object)
        .ok_or("invalid-arms")?;
    let has_base = arms_obj.contains_key("base_model_baseline");
    let expected_arms = if has_base { 3 } else { 2 };
    if arms_obj.len() != expected_arms {
        return Err("arms-arity");
    }

    let base_model_baseline = if let Some(raw_base) = arms_obj.get("base_model_baseline") {
        Some(parse_arm(raw_base, false)?)
    } else {
        None
    };
    let no_trace_control = parse_arm(
        arms_obj
            .get("no_trace_control")
            .ok_or("missing-no-trace-control")?,
        false,
    )?;
    let failed_trace_curated = parse_arm(
        arms_obj
            .get("failed_trace_curated")
            .ok_or("missing-failed-trace-curated")?,
        true,
    )?;

    Ok(CohortBundle {
        experiment_id,
        default_off,
        production_capture_enabled,
        pinned_commits,
        replay_boundary_note,
        declared_budget,
        retained_traces,
        eval_cases,
        base_model_baseline,
        no_trace_control,
        failed_trace_curated,
    })
}

fn parse_budget(obj: &Map<String, Value>) -> Result<TrainingBudget> {
    if obj.len() != 6 {
        return Err("budget-arity");
    }
    let max_train_examples = require_u64(obj, "max_train_examples", "invalid-budget")?;
    let max_train_tokens = require_u64(obj, "max_train_tokens", "invalid-budget")?;
    let max_train_steps = require_u64(obj, "max_train_steps", "invalid-budget")?;
    let max_wall_time_ms = require_u64(obj, "max_wall_time_ms", "invalid-budget")?;
    let eval_suite_id = require_identifier(obj, "eval_suite_id", "invalid-eval-suite-id")?;
    let eval_suite_blake3 = require_str(obj, "eval_suite_blake3", "invalid-eval-suite-blake3")?;
    if !packed::is_digest(eval_suite_blake3) {
        return Err("invalid-eval-suite-blake3");
    }
    Ok(TrainingBudget {
        max_train_examples,
        max_train_tokens,
        max_train_steps,
        max_wall_time_ms,
        eval_suite_id,
        eval_suite_blake3: eval_suite_blake3.to_owned(),
    })
}

fn parse_spend(obj: &Map<String, Value>) -> Result<TrainingSpend> {
    if obj.len() != 4 {
        return Err("spend-arity");
    }
    Ok(TrainingSpend {
        train_examples: require_u64(obj, "train_examples", "invalid-spend")?,
        train_tokens: require_u64(obj, "train_tokens", "invalid-spend")?,
        train_steps: require_u64(obj, "train_steps", "invalid-spend")?,
        wall_time_ms: require_u64(obj, "wall_time_ms", "invalid-spend")?,
    })
}

fn parse_retained_trace(raw: &Value) -> Result<RetainedTraceRow> {
    let obj = raw.as_object().ok_or("retained-trace-object")?;
    if obj.len() != 15 {
        return Err("retained-trace-arity");
    }
    let row_id = require_identifier(obj, "row_id", "invalid-row-id")?;
    let trace_id = require_identifier(obj, "trace_id", "invalid-trace-id")?;
    let request_fingerprint =
        require_identifier(obj, "request_fingerprint", "invalid-request-fingerprint")?;
    let split = Split::parse(require_str(obj, "split", "invalid-split")?)?;
    let source_kind = SourceKind::parse(require_str(obj, "source_kind", "invalid-source-kind")?)?;
    let source_commit = require_str(obj, "source_commit", "invalid-source-commit")?;
    if !is_git_commit(source_commit) {
        return Err("invalid-source-commit");
    }
    let task_family = require_identifier(obj, "task_family", "invalid-task-family")?;
    let status = TraceStatus::parse(require_str(obj, "status", "invalid-trace-status")?)?;
    let failure_class = parse_optional_identifier(obj, "failure_class", "invalid-failure-class")?;

    if status.is_failure() && failure_class.is_none() {
        return Err("missing-failure-class");
    }
    if !status.is_failure() && failure_class.is_some() {
        return Err("unexpected-failure-class");
    }

    let raw_tags = obj
        .get("tags")
        .and_then(Value::as_array)
        .ok_or("invalid-tags")?;
    if raw_tags.len() > MAX_TAGS_PER_ROW {
        return Err("tags-bound");
    }
    let mut tag_set = BTreeSet::new();
    for t in raw_tags {
        let s = t.as_str().ok_or("invalid-tags")?;
        if !is_identifier(s) {
            return Err("invalid-tags");
        }
        tag_set.insert(s.to_owned());
    }
    let tags: Vec<String> = tag_set.into_iter().collect();

    let curation_decision = CurationDecision::parse(require_str(
        obj,
        "curation_decision",
        "invalid-curation-decision",
    )?)?;
    let curation_note = require_safe_text(obj, "curation_note", 512, "invalid-curation-note")?;
    let redaction_applied = require_bool(obj, "redaction_applied", "invalid-redaction-flag")?;
    let truncation_note =
        require_safe_text(obj, "truncation_note", 256, "invalid-truncation-note")?;

    let body = obj.get("body").ok_or("missing-trial-body")?.clone();
    if !body.is_object() {
        return Err("invalid-trial-body");
    }
    let canonical_body = serde_json::to_vec(&body).map_err(|_| "invalid-trial-body")?;
    if canonical_body.len() > MAX_BODY_BYTES_PER_ROW {
        return Err("trial-body-bound");
    }
    let body_blake3 = blake3::hash(&canonical_body).to_hex().to_string();

    Ok(RetainedTraceRow {
        row_id,
        trace_id,
        request_fingerprint,
        split,
        source_kind,
        source_commit: source_commit.to_owned(),
        task_family,
        status,
        failure_class,
        tags,
        curation_decision,
        curation_note,
        redaction_applied,
        truncation_note,
        body,
        body_bytes: canonical_body.len(),
        body_blake3,
    })
}

fn parse_eval_case(raw: &Value) -> Result<EvalCase> {
    let obj = raw.as_object().ok_or("eval-case-object")?;
    if obj.len() != 5 {
        return Err("eval-case-arity");
    }
    Ok(EvalCase {
        case_id: require_identifier(obj, "case_id", "invalid-case-id")?,
        trace_id: require_identifier(obj, "trace_id", "invalid-trace-id")?,
        request_fingerprint: require_identifier(
            obj,
            "request_fingerprint",
            "invalid-request-fingerprint",
        )?,
        task_family: require_identifier(obj, "task_family", "invalid-task-family")?,
        source_kind: SourceKind::parse(require_str(obj, "source_kind", "invalid-source-kind")?)?,
    })
}

fn parse_arm(raw: &Value, allow_curated_row_ids: bool) -> Result<ArmInput> {
    let obj = raw.as_object().ok_or("arm-object")?;
    let has_curated_ids = obj.contains_key("curated_row_ids");
    if has_curated_ids && !allow_curated_row_ids {
        return Err("unexpected-curated-row-ids");
    }
    let expected_arity = if has_curated_ids { 6 } else { 5 };
    if obj.len() != expected_arity {
        return Err("arm-arity");
    }

    let arm_id = require_identifier(obj, "arm_id", "invalid-arm-id")?;
    let uses_failed_traces = require_bool(obj, "uses_failed_traces", "invalid-uses-failed-traces")?;

    let curated_row_ids = if let Some(raw_ids) = obj.get("curated_row_ids") {
        let arr = raw_ids.as_array().ok_or("invalid-curated-row-ids")?;
        if arr.len() > MAX_RETAINED_ROWS {
            return Err("curated-row-ids-bound");
        }
        let mut seen = BTreeSet::new();
        let mut out = Vec::with_capacity(arr.len());
        for v in arr {
            let id = v.as_str().ok_or("invalid-curated-row-ids")?;
            if !is_identifier(id) {
                return Err("invalid-curated-row-ids");
            }
            if !seen.insert(id.to_owned()) {
                return Err("duplicate-curated-row-id");
            }
            out.push(id.to_owned());
        }
        out
    } else {
        Vec::new()
    };

    let budget = parse_budget(
        obj.get("budget")
            .and_then(Value::as_object)
            .ok_or("invalid-arm-budget")?,
    )?;
    let spent = parse_spend(
        obj.get("spent")
            .and_then(Value::as_object)
            .ok_or("invalid-arm-spend")?,
    )?;

    let raw_outcomes = obj
        .get("outcomes")
        .and_then(Value::as_array)
        .ok_or("invalid-outcomes")?;
    if raw_outcomes.is_empty() || raw_outcomes.len() > MAX_EVAL_CASES {
        return Err("outcomes-bound");
    }
    let mut outcomes = Vec::with_capacity(raw_outcomes.len());
    let mut seen_cases = BTreeSet::new();
    for raw_o in raw_outcomes {
        let o = parse_outcome(raw_o)?;
        if !seen_cases.insert(o.case_id.clone()) {
            return Err("duplicate-outcome-case-id");
        }
        outcomes.push(o);
    }

    Ok(ArmInput {
        arm_id,
        uses_failed_traces,
        curated_row_ids,
        budget,
        spent,
        outcomes,
    })
}

fn parse_outcome(raw: &Value) -> Result<EvalOutcome> {
    let obj = raw.as_object().ok_or("outcome-object")?;
    if obj.len() != 7 {
        return Err("outcome-arity");
    }
    let case_id = require_identifier(obj, "case_id", "invalid-case-id")?;
    let status = OutcomeStatus::parse(require_str(obj, "status", "invalid-outcome-status")?)?;
    let format_valid = require_bool(obj, "format_valid", "invalid-format-valid")?;
    let independent_check_passed =
        require_bool(obj, "independent_check_passed", "invalid-independent-check")?;
    let model_judge_accepted = match obj.get("model_judge_accepted") {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Null) => None,
        _ => return Err("invalid-model-judge"),
    };
    let generation_time_ms = require_u64(obj, "generation_time_ms", "invalid-generation-time")?;
    let failure_class = parse_optional_identifier(obj, "failure_class", "invalid-failure-class")?;

    // Strict separation invariants preventing cooked metrics:
    // 1. Only CompletedParsed rows may be format_valid.
    // 2. Non-format-valid rows (unparsed, timed_out, errored, skipped) cannot pass independent check.
    // 3. Every failing outcome must declare a failure_class; passing outcomes must have failure_class = null.
    match status {
        OutcomeStatus::CompletedParsed => {
            if !format_valid {
                return Err("contradictory-outcome");
            }
        }
        OutcomeStatus::Unparsed
        | OutcomeStatus::TimedOut
        | OutcomeStatus::Errored
        | OutcomeStatus::Skipped => {
            if format_valid || independent_check_passed {
                return Err("contradictory-outcome");
            }
        }
    }
    if independent_check_passed {
        if failure_class.is_some() {
            return Err("contradictory-outcome");
        }
    } else if failure_class.is_none() {
        return Err("missing-outcome-failure-class");
    }

    Ok(EvalOutcome {
        case_id,
        status,
        format_valid,
        independent_check_passed,
        model_judge_accepted,
        generation_time_ms,
        failure_class,
    })
}

fn require_str<'a>(obj: &'a Map<String, Value>, key: &str, issue: Issue) -> Result<&'a str> {
    obj.get(key).and_then(Value::as_str).ok_or(issue)
}

fn require_bool(obj: &Map<String, Value>, key: &str, issue: Issue) -> Result<bool> {
    obj.get(key).and_then(Value::as_bool).ok_or(issue)
}

fn require_u64(obj: &Map<String, Value>, key: &str, issue: Issue) -> Result<u64> {
    obj.get(key).and_then(Value::as_u64).ok_or(issue)
}

fn require_identifier(obj: &Map<String, Value>, key: &str, issue: Issue) -> Result<String> {
    let raw = require_str(obj, key, issue)?;
    if !is_identifier(raw) {
        return Err(issue);
    }
    Ok(raw.to_owned())
}

fn parse_optional_identifier(
    obj: &Map<String, Value>,
    key: &str,
    issue: Issue,
) -> Result<Option<String>> {
    match obj.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if is_identifier(s) => Ok(Some(s.clone())),
        _ => Err(issue),
    }
}

fn require_safe_text(
    obj: &Map<String, Value>,
    key: &str,
    max_len: usize,
    issue: Issue,
) -> Result<String> {
    let raw = require_str(obj, key, issue)?;
    if !is_safe_text(raw, max_len) {
        return Err(issue);
    }
    Ok(raw.to_owned())
}

pub fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

pub fn is_git_commit(value: &str) -> bool {
    (7..=40).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_safe_text(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && !value.contains("/home/")
        && value.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::swarm_core::mapping::{
    BehaviorState, EventKind, MappedTrace, ScoreState, TaskState, ToolState, TraceEvent,
};

pub const MODEL: &str = "SwarmCoreDecisionTiming.tla";
pub const CONFIG: &str = "SwarmCoreDecisionTiming.cfg";
pub const TRACE: &str = "sample.json";
pub const REPORT: &str = "check.json";
pub const CHECK_SCHEMA: &str = "trace-lab.swarm-core-decision-timing-check-report.v1";

const REQUIRED_INVARIANTS: [&str; 4] = [
    "TypeOK",
    "NoLocalToolStaleDrop",
    "SingleInFlightDecisionPerTask",
    "ToolCompletionNeverLost",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelConfig {
    pub max_epoch: u64,
    pub defer_for_local_tool: bool,
    pub allow_external_inbox: bool,
    pub invariants: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub check: &'static str,
    pub state: usize,
    pub task: String,
    pub invariant: Option<&'static str>,
    pub action: Option<&'static str>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub valid: bool,
    pub length: usize,
    pub defer_for_local_tool: bool,
    pub allow_external_inbox: bool,
    pub max_epoch: u64,
    pub failure: Option<Failure>,
    pub invariant_violations: Vec<Failure>,
}

impl CheckReport {
    pub fn to_json(&self) -> Value {
        let failure = self.failure.as_ref().map(failure_to_json);
        let invariant_violations: Vec<Value> = self
            .invariant_violations
            .iter()
            .map(failure_to_json)
            .collect();
        json!({
            "schema": CHECK_SCHEMA,
            "result": if self.valid { "valid" } else { "invalid" },
            "length": self.length,
            "defer_for_local_tool": self.defer_for_local_tool,
            "allow_external_inbox": self.allow_external_inbox,
            "max_epoch": self.max_epoch,
            "failure": failure,
            "invariant_violations": invariant_violations,
        })
    }
}

fn failure_to_json(f: &Failure) -> Value {
    json!({
        "check": f.check,
        "state": f.state,
        "task": f.task,
        "invariant": f.invariant,
        "action": f.action,
        "detail": f.detail,
    })
}

/// Validates that the selected `.tla` bytes are the `SwarmCoreDecisionTiming` module
/// declaring the required invariants and actions.
pub fn validate_model(bytes: &[u8]) -> Result<(), &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "model-utf8")?;
    let required_tokens = [
        "MODULE SwarmCoreDecisionTiming",
        "DeferForLocalTool",
        "NoLocalToolStaleDrop",
        "SingleInFlightDecisionPerTask",
        "ToolCompletionNeverLost",
        "ToolStart(",
        "ToolFinish(",
        "ScoreStart(",
        "ScoreReturn(",
        "DecisionCommit(",
        "StaleDrop(",
    ];
    for token in required_tokens {
        if !text.contains(token) {
            return Err("model-identity");
        }
    }
    Ok(())
}

/// Parses a TLC `.cfg` file for `SwarmCoreDecisionTiming`, rejecting unknown directives,
/// duplicate sections/constants/invariants, and empty `Tasks` sets.
pub fn parse_config(bytes: &[u8]) -> Result<ModelConfig, &'static str> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        None,
        Constants,
        Invariants,
    }

    let text = std::str::from_utf8(bytes).map_err(|_| "config-utf8")?;
    let mut has_spec = false;
    let mut has_tasks = false;
    let mut max_epoch: Option<u64> = None;
    let mut defer_for_local_tool: Option<bool> = None;
    let mut allow_external_inbox: Option<bool> = None;
    let mut invariants = Vec::new();
    let mut seen_invariants = BTreeSet::new();
    let mut section = Section::None;

    for raw_line in text.lines() {
        let line = raw_line.split("\\*").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("SPECIFICATION") {
            let Some(after_kw) = rest.strip_prefix(char::is_whitespace) else {
                return Err("config-directive");
            };
            section = Section::None;
            if has_spec {
                return Err("config-duplicate-specification");
            }
            if after_kw.trim() == "Spec" {
                has_spec = true;
            } else {
                return Err("config-specification");
            }
            continue;
        }
        if line == "CONSTANTS" || line == "CONSTANT" {
            section = Section::Constants;
            continue;
        }
        if line == "INVARIANTS" || line == "INVARIANT" {
            section = Section::Invariants;
            continue;
        }
        match section {
            Section::Invariants => {
                if line.contains('=') {
                    return Err("config-directive");
                }
                for token in line.split_whitespace() {
                    if !REQUIRED_INVARIANTS.contains(&token) {
                        return Err("config-unknown-invariant");
                    }
                    if !seen_invariants.insert(token.to_owned()) {
                        return Err("config-duplicate-invariant");
                    }
                    invariants.push(token.to_owned());
                }
            }
            Section::Constants => {
                let Some((lhs, rhs)) = line.split_once('=') else {
                    return Err("config-directive");
                };
                let lhs = lhs.trim();
                let rhs = rhs.trim();
                match lhs {
                    "MaxEpoch" => {
                        if max_epoch.is_some() {
                            return Err("config-duplicate-constant");
                        }
                        let parsed = rhs.parse::<u64>().map_err(|_| "config-max-epoch")?;
                        if parsed < 2 {
                            return Err("config-max-epoch");
                        }
                        max_epoch = Some(parsed);
                    }
                    "DeferForLocalTool" => {
                        if defer_for_local_tool.is_some() {
                            return Err("config-duplicate-constant");
                        }
                        defer_for_local_tool = Some(parse_tla_bool(rhs)?);
                    }
                    "AllowExternalInbox" => {
                        if allow_external_inbox.is_some() {
                            return Err("config-duplicate-constant");
                        }
                        allow_external_inbox = Some(parse_tla_bool(rhs)?);
                    }
                    "Tasks" => {
                        if has_tasks {
                            return Err("config-duplicate-constant");
                        }
                        validate_tasks_set(rhs)?;
                        has_tasks = true;
                    }
                    _ => return Err("config-unknown-constant"),
                }
            }
            Section::None => return Err("config-directive"),
        }
    }

    if !has_spec {
        return Err("config-specification");
    }
    if !has_tasks {
        return Err("config-tasks");
    }
    for req in REQUIRED_INVARIANTS {
        if !seen_invariants.contains(req) {
            return Err("config-missing-invariant");
        }
    }

    Ok(ModelConfig {
        max_epoch: max_epoch.ok_or("config-max-epoch")?,
        defer_for_local_tool: defer_for_local_tool.ok_or("config-defer-flag")?,
        allow_external_inbox: allow_external_inbox.ok_or("config-inbox-flag")?,
        invariants,
    })
}

fn validate_tasks_set(rhs: &str) -> Result<(), &'static str> {
    let Some(inner) = rhs.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return Err("config-tasks");
    };
    let inner = inner.trim();
    if inner.is_empty() {
        return Err("config-tasks");
    }
    let mut seen = BTreeSet::new();
    for raw_item in inner.split(',') {
        let item = raw_item.trim();
        let Some(unquoted) = item.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            return Err("config-tasks");
        };
        if unquoted.is_empty()
            || !unquoted
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return Err("config-tasks");
        }
        if !seen.insert(unquoted.to_owned()) {
            return Err("config-tasks");
        }
    }
    Ok(())
}

fn parse_tla_bool(raw: &str) -> Result<bool, &'static str> {
    match raw {
        "TRUE" => Ok(true),
        "FALSE" => Ok(false),
        _ => Err("config-bool"),
    }
}

// r[impl tracelab.swarm-core-timing.checker]
pub fn check(trace: &MappedTrace, cfg: &ModelConfig) -> CheckReport {
    let mut first_failure: Option<Failure> = None;
    let mut invariant_violations = Vec::new();

    if trace.states.len() != trace.events.len() + 1 {
        return CheckReport {
            valid: false,
            length: trace.states.len(),
            defer_for_local_tool: cfg.defer_for_local_tool,
            allow_external_inbox: cfg.allow_external_inbox,
            max_epoch: cfg.max_epoch,
            failure: Some(Failure {
                check: "init",
                state: 0,
                task: String::new(),
                invariant: None,
                action: None,
                detail: "state count must equal event count + 1".to_owned(),
            }),
            invariant_violations,
        };
    }

    if let Err(failure) = check_init(&trace.states[0]) {
        first_failure.get_or_insert(failure);
    }
    check_invariants(&trace.states[0], 0, cfg, &mut invariant_violations);
    if first_failure.is_none()
        && let Some(first_inv) = invariant_violations.first()
    {
        first_failure = Some(first_inv.clone());
    }

    for (idx, event) in trace.events.iter().enumerate() {
        let prev = &trace.states[idx];
        let next = &trace.states[idx + 1];
        let state_idx = idx + 1;

        if let Err(failure) = check_next(prev, next, event, state_idx, cfg) {
            first_failure.get_or_insert(failure);
        }

        let before = invariant_violations.len();
        check_invariants(next, state_idx, cfg, &mut invariant_violations);
        if first_failure.is_none() && invariant_violations.len() > before {
            first_failure = Some(invariant_violations[before].clone());
        }
    }

    CheckReport {
        valid: first_failure.is_none() && invariant_violations.is_empty(),
        length: trace.states.len(),
        defer_for_local_tool: cfg.defer_for_local_tool,
        allow_external_inbox: cfg.allow_external_inbox,
        max_epoch: cfg.max_epoch,
        failure: first_failure,
        invariant_violations,
    }
}

fn check_init(state: &BehaviorState) -> Result<(), Failure> {
    if state.action.is_some() {
        return Err(Failure {
            check: "init",
            state: 0,
            task: String::new(),
            invariant: None,
            action: None,
            detail: "initial state must have null action".to_owned(),
        });
    }
    for (task, st) in &state.tasks {
        if *st != TaskState::init() {
            return Err(Failure {
                check: "init",
                state: 0,
                task: task.clone(),
                invariant: None,
                action: None,
                detail: "task state does not satisfy Init".to_owned(),
            });
        }
    }
    Ok(())
}

fn check_invariants(
    state: &BehaviorState,
    state_idx: usize,
    cfg: &ModelConfig,
    violations: &mut Vec<Failure>,
) {
    for (task, st) in &state.tasks {
        // 1. TypeOK
        if st.epoch > cfg.max_epoch
            || st.score_epoch > st.epoch
            || st.tool_done_epoch > st.epoch
            || st.last_committed_epoch > st.epoch
            || st.in_flight_count > 2
        {
            violations.push(Failure {
                check: "invariant",
                state: state_idx,
                task: task.clone(),
                invariant: Some("TypeOK"),
                action: None,
                detail: format!(
                    "TypeOK violated (epoch={}, max_epoch={}, scoreEpoch={}, toolDoneEpoch={}, lastCommittedEpoch={}, inFlightCount={})",
                    st.epoch,
                    cfg.max_epoch,
                    st.score_epoch,
                    st.tool_done_epoch,
                    st.last_committed_epoch,
                    st.in_flight_count
                ),
            });
        }

        // 2. NoLocalToolStaleDrop
        if st.local_tool_stale_drop {
            violations.push(Failure {
                check: "invariant",
                state: state_idx,
                task: task.clone(),
                invariant: Some("NoLocalToolStaleDrop"),
                action: None,
                detail: format!(
                    "scoring decision launched while local tool was active was dropped as STALE after ToolFinish bumped epoch to {}",
                    st.tool_done_epoch
                ),
            });
        }

        // 3. SingleInFlightDecisionPerTask
        let single_inflight_ok = st.in_flight_count <= 1
            && ((st.score_state == ScoreState::None) == (st.in_flight_count == 0))
            && (matches!(
                st.score_state,
                ScoreState::ScoringInFlight | ScoreState::ScoreReady
            ) == (st.in_flight_count == 1));
        if !single_inflight_ok {
            violations.push(Failure {
                check: "invariant",
                state: state_idx,
                task: task.clone(),
                invariant: Some("SingleInFlightDecisionPerTask"),
                action: None,
                detail: format!(
                    "overlapping or mismatched in-flight scoring count (scoreState={}, inFlightCount={})",
                    st.score_state.as_str(),
                    st.in_flight_count
                ),
            });
        }

        // 4. ToolCompletionNeverLost
        let pending_implies_done = !st.tool_result_pending || st.tool_state == ToolState::ToolDone;
        let cleared_implies_committed = st.tool_result_pending
            || st.tool_done_epoch == 0
            || st.last_committed_epoch >= st.tool_done_epoch;
        let post_tool_score_fresh =
            !st.score_started_after_tool_done || st.score_epoch >= st.tool_done_epoch;
        if !(pending_implies_done && cleared_implies_committed && post_tool_score_fresh) {
            violations.push(Failure {
                check: "invariant",
                state: state_idx,
                task: task.clone(),
                invariant: Some("ToolCompletionNeverLost"),
                action: None,
                detail: format!(
                    "completed local tool result at epoch {} was lost or skipped (toolState={}, toolResultPending={}, scoreEpoch={}, lastCommittedEpoch={})",
                    st.tool_done_epoch,
                    st.tool_state.as_str(),
                    st.tool_result_pending,
                    st.score_epoch,
                    st.last_committed_epoch
                ),
            });
        }
    }
}

fn check_next(
    prev: &BehaviorState,
    next: &BehaviorState,
    ev: &TraceEvent,
    state_idx: usize,
    cfg: &ModelConfig,
) -> Result<(), Failure> {
    let key = ev.task_key();
    let action = ev.kind.as_str();
    let fail = |detail: String| Failure {
        check: "next",
        state: state_idx,
        task: key.clone(),
        invariant: None,
        action: Some(action),
        detail,
    };

    // Frame condition: every task other than `key` must be unchanged.
    for (other_key, prev_other) in &prev.tasks {
        if other_key == &key {
            continue;
        }
        let Some(next_other) = next.tasks.get(other_key) else {
            return Err(fail(format!("task {other_key} disappeared across step")));
        };
        if prev_other != next_other {
            return Err(fail(format!(
                "frame violation: unrelated task {other_key} mutated"
            )));
        }
    }

    let p = prev
        .tasks
        .get(&key)
        .ok_or_else(|| fail("missing task in previous state".to_owned()))?;
    let n = next
        .tasks
        .get(&key)
        .ok_or_else(|| fail("missing task in next state".to_owned()))?;

    match ev.kind {
        EventKind::ToolStart => {
            if p.tool_state != ToolState::Idle {
                return Err(fail(format!(
                    "ToolStart requires toolState=Idle, observed {}",
                    p.tool_state.as_str()
                )));
            }
            if p.tool_result_pending {
                return Err(fail(
                    "ToolStart forbidden while completed local tool result is unincorporated"
                        .to_owned(),
                ));
            }
            if p.score_state != ScoreState::None {
                return Err(fail(format!(
                    "ToolStart requires scoreState=None, observed {}",
                    p.score_state.as_str()
                )));
            }
            if p.epoch >= cfg.max_epoch {
                return Err(fail(format!(
                    "ToolStart exceeds MaxEpoch={} from epoch={}",
                    cfg.max_epoch, p.epoch
                )));
            }
            if n.epoch != p.epoch + 1 {
                return Err(fail(format!(
                    "ToolStart must increment epoch from {} to {}, observed {}",
                    p.epoch,
                    p.epoch + 1,
                    n.epoch
                )));
            }
        }
        EventKind::ToolFinish => {
            if p.tool_state != ToolState::ToolRunning {
                return Err(fail(format!(
                    "ToolFinish requires toolState=ToolRunning, observed {}",
                    p.tool_state.as_str()
                )));
            }
            if p.epoch >= cfg.max_epoch {
                return Err(fail(format!(
                    "ToolFinish exceeds MaxEpoch={} from epoch={}",
                    cfg.max_epoch, p.epoch
                )));
            }
            if n.epoch != p.epoch + 1 {
                return Err(fail(format!(
                    "ToolFinish must increment epoch from {} to {}, observed {}",
                    p.epoch,
                    p.epoch + 1,
                    n.epoch
                )));
            }
        }
        EventKind::InboxArrival => {
            if !cfg.allow_external_inbox {
                return Err(fail(
                    "InboxArrival forbidden when AllowExternalInbox=FALSE".to_owned(),
                ));
            }
            if p.epoch >= cfg.max_epoch {
                return Err(fail(format!(
                    "InboxArrival exceeds MaxEpoch={} from epoch={}",
                    cfg.max_epoch, p.epoch
                )));
            }
            if n.epoch != p.epoch + 1 {
                return Err(fail(format!(
                    "InboxArrival must increment epoch from {} to {}, observed {}",
                    p.epoch,
                    p.epoch + 1,
                    n.epoch
                )));
            }
        }
        EventKind::ScoreStart => {
            if !p.dirty {
                return Err(fail("ScoreStart requires dirty=TRUE".to_owned()));
            }
            if p.score_state != ScoreState::None || p.in_flight_count != 0 {
                return Err(fail(format!(
                    "ScoreStart requires no in-flight decision, observed scoreState={} inFlightCount={}",
                    p.score_state.as_str(),
                    p.in_flight_count
                )));
            }
            if cfg.defer_for_local_tool && p.tool_state == ToolState::ToolRunning {
                return Err(fail(
                    "ScoreStart forbidden while toolState=ToolRunning under DeferForLocalTool=TRUE"
                        .to_owned(),
                ));
            }
            if ev.epoch != p.epoch {
                return Err(fail(format!(
                    "ScoreStart snapshot epoch must equal live epoch {}, observed {}",
                    p.epoch, ev.epoch
                )));
            }
        }
        EventKind::ScoreReturn => {
            if p.score_state != ScoreState::ScoringInFlight {
                return Err(fail(format!(
                    "ScoreReturn requires scoreState=ScoringInFlight, observed {}",
                    p.score_state.as_str()
                )));
            }
            if ev.epoch != p.score_epoch {
                return Err(fail(format!(
                    "ScoreReturn epoch must match in-flight scoreEpoch {}, observed {}",
                    p.score_epoch, ev.epoch
                )));
            }
        }
        EventKind::DecisionCommit => {
            if p.score_state != ScoreState::ScoreReady {
                return Err(fail(format!(
                    "DecisionCommit requires scoreState=ScoreReady, observed {}",
                    p.score_state.as_str()
                )));
            }
            if ev.epoch != p.score_epoch {
                return Err(fail(format!(
                    "DecisionCommit epoch must match ready scoreEpoch {}, observed {}",
                    p.score_epoch, ev.epoch
                )));
            }
            if p.score_epoch != p.epoch {
                return Err(fail(format!(
                    "DecisionCommit cannot commit stale scoreEpoch {} at live epoch {}",
                    p.score_epoch, p.epoch
                )));
            }
        }
        EventKind::StaleDrop => {
            if p.score_state != ScoreState::ScoreReady {
                return Err(fail(format!(
                    "StaleDrop requires scoreState=ScoreReady, observed {}",
                    p.score_state.as_str()
                )));
            }
            if ev.epoch != p.score_epoch {
                return Err(fail(format!(
                    "StaleDrop epoch must match ready scoreEpoch {}, observed {}",
                    p.score_epoch, ev.epoch
                )));
            }
            if p.score_epoch >= p.epoch {
                return Err(fail(format!(
                    "StaleDrop requires scoreEpoch < epoch, observed scoreEpoch={} epoch={}",
                    p.score_epoch, p.epoch
                )));
            }
        }
    }

    Ok(())
}

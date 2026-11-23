use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

pub const TRACE_MAX_BYTES: usize = 64 * 1024;
pub const MAX_EVENTS: usize = 512;
pub const MAX_TASKS: usize = 32;
const MAX_JSON_DEPTH: usize = 16;
pub const TRACE_SCHEMA: &str = "swarm-core-decision-timing-trace-v1";

pub const VARIABLES: [&str; 12] = [
    "toolState",
    "scoreState",
    "scoreEpoch",
    "epoch",
    "inFlightCount",
    "dirty",
    "toolDoneEpoch",
    "toolResultPending",
    "lastCommittedEpoch",
    "scoreLaunchedWhileToolRunning",
    "scoreStartedAfterToolDone",
    "localToolStaleDrop",
];

pub type Issue = &'static str;
pub type Result<T, E = Issue> = std::result::Result<T, E>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceMode {
    Speculative,
    DeferLocalTool,
    DeterministicEval,
}

impl TraceMode {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "speculative" => Ok(Self::Speculative),
            "defer_local_tool" => Ok(Self::DeferLocalTool),
            "deterministic_eval" => Ok(Self::DeterministicEval),
            _ => Err("invalid-mode"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Speculative => "speculative",
            Self::DeferLocalTool => "defer_local_tool",
            Self::DeterministicEval => "deterministic_eval",
        }
    }

    pub fn defers_for_local_tool(self) -> bool {
        match self {
            Self::Speculative => false,
            Self::DeferLocalTool | Self::DeterministicEval => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    ToolStart,
    ToolFinish,
    InboxArrival,
    ScoreStart,
    ScoreReturn,
    DecisionCommit,
    StaleDrop,
}

impl EventKind {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "ToolStart" => Ok(Self::ToolStart),
            "ToolFinish" => Ok(Self::ToolFinish),
            "InboxArrival" => Ok(Self::InboxArrival),
            "ScoreStart" => Ok(Self::ScoreStart),
            "ScoreReturn" => Ok(Self::ScoreReturn),
            "DecisionCommit" => Ok(Self::DecisionCommit),
            "StaleDrop" => Ok(Self::StaleDrop),
            _ => Err("unknown-event-kind"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ToolStart => "ToolStart",
            Self::ToolFinish => "ToolFinish",
            Self::InboxArrival => "InboxArrival",
            Self::ScoreStart => "ScoreStart",
            Self::ScoreReturn => "ScoreReturn",
            Self::DecisionCommit => "DecisionCommit",
            Self::StaleDrop => "StaleDrop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEvent {
    pub kind: EventKind,
    pub agent_id: String,
    pub task_id: String,
    pub epoch: u64,
    pub ts_ms: u64,
    pub mode: TraceMode,
}

impl TraceEvent {
    pub fn task_key(&self) -> String {
        format!("{}/{}", self.agent_id, self.task_id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Idle,
    ToolRunning,
    ToolDone,
}

impl ToolState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::ToolRunning => "ToolRunning",
            Self::ToolDone => "ToolDone",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreState {
    None,
    ScoringInFlight,
    ScoreReady,
}

impl ScoreState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ScoringInFlight => "ScoringInFlight",
            Self::ScoreReady => "ScoreReady",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskState {
    pub tool_state: ToolState,
    pub score_state: ScoreState,
    pub score_epoch: u64,
    pub epoch: u64,
    pub in_flight_count: u64,
    pub dirty: bool,
    pub tool_done_epoch: u64,
    pub tool_result_pending: bool,
    pub last_committed_epoch: u64,
    pub score_launched_while_tool_running: bool,
    pub score_started_after_tool_done: bool,
    pub local_tool_stale_drop: bool,
}

impl TaskState {
    pub fn init() -> Self {
        Self {
            tool_state: ToolState::Idle,
            score_state: ScoreState::None,
            score_epoch: 0,
            epoch: 0,
            in_flight_count: 0,
            dirty: true,
            tool_done_epoch: 0,
            tool_result_pending: false,
            last_committed_epoch: 0,
            score_launched_while_tool_running: false,
            score_started_after_tool_done: false,
            local_tool_stale_drop: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorState {
    pub action: Option<String>,
    pub tasks: BTreeMap<String, TaskState>,
}

impl BehaviorState {
    pub fn init(keys: &BTreeSet<String>) -> Self {
        let tasks = keys
            .iter()
            .map(|key| (key.clone(), TaskState::init()))
            .collect();
        Self {
            action: None,
            tasks,
        }
    }

    pub fn to_dive_state_json(&self) -> Value {
        let mut tool_state = Map::new();
        let mut score_state = Map::new();
        let mut score_epoch = Map::new();
        let mut epoch = Map::new();
        let mut in_flight_count = Map::new();
        let mut dirty = Map::new();
        let mut tool_done_epoch = Map::new();
        let mut tool_result_pending = Map::new();
        let mut last_committed_epoch = Map::new();
        let mut score_launched_while_tool_running = Map::new();
        let mut score_started_after_tool_done = Map::new();
        let mut local_tool_stale_drop = Map::new();

        for (key, st) in &self.tasks {
            tool_state.insert(key.clone(), json!(st.tool_state.as_str()));
            score_state.insert(key.clone(), json!(st.score_state.as_str()));
            score_epoch.insert(key.clone(), json!(st.score_epoch));
            epoch.insert(key.clone(), json!(st.epoch));
            in_flight_count.insert(key.clone(), json!(st.in_flight_count));
            dirty.insert(key.clone(), json!(st.dirty));
            tool_done_epoch.insert(key.clone(), json!(st.tool_done_epoch));
            tool_result_pending.insert(key.clone(), json!(st.tool_result_pending));
            last_committed_epoch.insert(key.clone(), json!(st.last_committed_epoch));
            score_launched_while_tool_running
                .insert(key.clone(), json!(st.score_launched_while_tool_running));
            score_started_after_tool_done
                .insert(key.clone(), json!(st.score_started_after_tool_done));
            local_tool_stale_drop.insert(key.clone(), json!(st.local_tool_stale_drop));
        }

        json!({
            "action": self.action,
            "values": {
                "toolState": tool_state,
                "scoreState": score_state,
                "scoreEpoch": score_epoch,
                "epoch": epoch,
                "inFlightCount": in_flight_count,
                "dirty": dirty,
                "toolDoneEpoch": tool_done_epoch,
                "toolResultPending": tool_result_pending,
                "lastCommittedEpoch": last_committed_epoch,
                "scoreLaunchedWhileToolRunning": score_launched_while_tool_running,
                "scoreStartedAfterToolDone": score_started_after_tool_done,
                "localToolStaleDrop": local_tool_stale_drop,
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappedTrace {
    pub source_commit: String,
    pub scenario: String,
    pub mode: TraceMode,
    pub tasks: BTreeSet<String>,
    pub events: Vec<TraceEvent>,
    pub states: Vec<BehaviorState>,
}

impl MappedTrace {
    pub fn to_dive_trace_json(&self) -> Value {
        let states: Vec<Value> = self
            .states
            .iter()
            .map(BehaviorState::to_dive_state_json)
            .collect();
        json!({
            "format": "dive-trace",
            "version": 1,
            "variables": VARIABLES,
            "states": states,
            "ending": {"kind": "behavior"},
        })
    }
}

// r[impl tracelab.swarm-core-timing.mapping]
pub fn map(bytes: &[u8]) -> Result<MappedTrace> {
    if bytes.is_empty() || bytes.len() > TRACE_MAX_BYTES {
        return Err("trace-byte-bound");
    }
    reject_duplicate_json_keys(bytes)?;
    let root: Value = serde_json::from_slice(bytes).map_err(|_| "trace-json-syntax")?;
    let obj = root.as_object().ok_or("trace-root-object")?;
    if obj.len() != 5 {
        return Err("trace-root-arity");
    }

    let schema = require_str(obj, "schema", "trace-schema")?;
    if schema != TRACE_SCHEMA {
        return Err("trace-schema");
    }

    let source_commit = require_str(obj, "source_commit", "invalid-source-commit")?;
    if !is_git_commit(source_commit) {
        return Err("invalid-source-commit");
    }

    let scenario = require_str(obj, "scenario", "invalid-scenario")?;
    if !is_safe_label(scenario, 128) {
        return Err("invalid-scenario");
    }

    let mode = TraceMode::parse(require_str(obj, "mode", "invalid-mode")?)?;

    let raw_events = obj
        .get("events")
        .and_then(Value::as_array)
        .ok_or("trace-events-array")?;
    if raw_events.is_empty() || raw_events.len() > MAX_EVENTS {
        return Err("trace-events-bound");
    }

    let mut events = Vec::with_capacity(raw_events.len());
    let mut tasks = BTreeSet::new();
    let mut prev_ts: Option<u64> = None;

    for raw in raw_events {
        let ev = parse_event(raw, mode)?;
        if let Some(prev) = prev_ts
            && ev.ts_ms < prev
        {
            return Err("non-monotonic-timestamp");
        }
        prev_ts = Some(ev.ts_ms);
        tasks.insert(ev.task_key());
        if tasks.len() > MAX_TASKS {
            return Err("trace-tasks-bound");
        }
        events.push(ev);
    }

    let mut states = Vec::with_capacity(events.len() + 1);
    let mut current = BehaviorState::init(&tasks);
    states.push(current.clone());

    for ev in &events {
        current = project_step(&current, ev);
        states.push(current.clone());
    }

    Ok(MappedTrace {
        source_commit: source_commit.to_owned(),
        scenario: scenario.to_owned(),
        mode,
        tasks,
        events,
        states,
    })
}

/// Projects one observed event verbatim onto the next TLA+ state without
/// repairing forged epochs, overlapping in-flight scores, or stale commits.
fn project_step(prev: &BehaviorState, ev: &TraceEvent) -> BehaviorState {
    let mut next = prev.clone();
    next.action = Some(ev.kind.as_str().to_owned());
    let key = ev.task_key();
    let st = next
        .tasks
        .get_mut(&key)
        .expect("task key collected during parse");

    match ev.kind {
        EventKind::ToolStart => {
            st.tool_state = ToolState::ToolRunning;
            st.epoch = ev.epoch;
            st.dirty = true;
        }
        EventKind::ToolFinish => {
            st.tool_state = ToolState::ToolDone;
            st.epoch = ev.epoch;
            st.tool_done_epoch = ev.epoch;
            st.tool_result_pending = true;
            st.dirty = true;
        }
        EventKind::InboxArrival => {
            st.epoch = ev.epoch;
            st.dirty = true;
        }
        EventKind::ScoreStart => {
            let launched_while_running = st.tool_state == ToolState::ToolRunning;
            let started_after_tool_done = st.tool_result_pending;
            st.score_state = ScoreState::ScoringInFlight;
            st.score_epoch = ev.epoch;
            st.in_flight_count = st.in_flight_count.saturating_add(1);
            st.dirty = false;
            st.score_launched_while_tool_running = launched_while_running;
            st.score_started_after_tool_done = started_after_tool_done;
        }
        EventKind::ScoreReturn => {
            st.score_state = ScoreState::ScoreReady;
            st.score_epoch = ev.epoch;
        }
        EventKind::DecisionCommit => {
            st.score_state = ScoreState::None;
            st.score_epoch = 0;
            st.in_flight_count = st.in_flight_count.saturating_sub(1);
            st.last_committed_epoch = ev.epoch;
            if st.tool_state == ToolState::ToolDone {
                st.tool_state = ToolState::Idle;
            }
            st.tool_result_pending = false;
            st.score_launched_while_tool_running = false;
            st.score_started_after_tool_done = false;
        }
        EventKind::StaleDrop => {
            let triggered_by_local_tool =
                st.score_launched_while_tool_running && st.tool_done_epoch > st.score_epoch;
            st.score_state = ScoreState::None;
            st.score_epoch = 0;
            st.in_flight_count = st.in_flight_count.saturating_sub(1);
            st.dirty = true;
            st.local_tool_stale_drop = st.local_tool_stale_drop || triggered_by_local_tool;
            st.score_launched_while_tool_running = false;
            st.score_started_after_tool_done = false;
        }
    }
    next
}

fn parse_event(raw: &Value, expected_mode: TraceMode) -> Result<TraceEvent> {
    let obj = raw.as_object().ok_or("event-object")?;
    if obj.len() != 6 {
        return Err("event-arity");
    }
    let kind = EventKind::parse(require_str(obj, "kind", "event-kind")?)?;
    let agent_id = require_str(obj, "agent_id", "invalid-agent-id")?;
    if !is_identifier(agent_id) {
        return Err("invalid-agent-id");
    }
    let task_id = require_str(obj, "task_id", "invalid-task-id")?;
    if !is_identifier(task_id) {
        return Err("invalid-task-id");
    }
    let epoch = require_u64(obj, "epoch", "invalid-epoch")?;
    let ts_ms = require_u64(obj, "ts_ms", "invalid-ts-ms")?;
    let mode = TraceMode::parse(require_str(obj, "mode", "invalid-mode")?)?;
    if mode != expected_mode {
        return Err("event-mode-mismatch");
    }
    Ok(TraceEvent {
        kind,
        agent_id: agent_id.to_owned(),
        task_id: task_id.to_owned(),
        epoch,
        ts_ms,
        mode,
    })
}

fn require_str<'a>(obj: &'a Map<String, Value>, key: &str, issue: Issue) -> Result<&'a str> {
    obj.get(key).and_then(Value::as_str).ok_or(issue)
}

fn require_u64(obj: &Map<String, Value>, key: &str, issue: Issue) -> Result<u64> {
    obj.get(key).and_then(Value::as_u64).ok_or(issue)
}

fn is_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn is_git_commit(value: &str) -> bool {
    (7..=40).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_safe_label(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && !value.contains("/home/")
        && value.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// Scans an RFC-8259 JSON payload before `serde_json::from_slice::<Value>` to reject
/// duplicate object keys (including unicode-escaped equivalents such as `\u0065poch`
/// vs `epoch`) and excessive nesting depth.
fn reject_duplicate_json_keys(bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| "trace-json-syntax")?;
    let mut scanner = JsonScanner {
        src: text,
        bytes: text.as_bytes(),
        pos: 0,
    };
    scanner.scan_value(0)?;
    scanner.skip_ws();
    if scanner.pos != scanner.bytes.len() {
        return Err("trace-json-syntax");
    }
    Ok(())
}

struct JsonScanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonScanner<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn scan_value(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_JSON_DEPTH {
            return Err("trace-json-depth");
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.scan_object(depth + 1),
            Some(b'[') => self.scan_array(depth + 1),
            Some(b'"') => {
                self.scan_string()?;
                Ok(())
            }
            Some(b't') => self.expect_literal(b"true"),
            Some(b'f') => self.expect_literal(b"false"),
            Some(b'n') => self.expect_literal(b"null"),
            Some(b'-' | b'0'..=b'9') => self.scan_number(),
            _ => Err("trace-json-syntax"),
        }
    }

    fn scan_object(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_JSON_DEPTH {
            return Err("trace-json-depth");
        }
        self.pos += 1; // '{'
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(());
        }
        let mut keys = BTreeSet::new();
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err("trace-json-syntax");
            }
            let key = self.scan_string()?;
            if !keys.insert(key) {
                return Err("duplicate-json-key");
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("trace-json-syntax");
            }
            self.pos += 1;
            self.scan_value(depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err("trace-json-syntax"),
            }
        }
    }

    fn scan_array(&mut self, depth: usize) -> Result<()> {
        if depth > MAX_JSON_DEPTH {
            return Err("trace-json-depth");
        }
        self.pos += 1; // '['
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.scan_value(depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err("trace-json-syntax"),
            }
        }
    }

    fn scan_string(&mut self) -> Result<String> {
        let start = self.pos;
        if self.peek() != Some(b'"') {
            return Err("trace-json-syntax");
        }
        self.pos += 1;
        let mut escaped = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            if escaped {
                escaped = false;
                continue;
            }
            match b {
                b'\\' => escaped = true,
                b'"' => {
                    let raw = &self.src[start..self.pos];
                    return serde_json::from_str::<String>(raw).map_err(|_| "trace-json-syntax");
                }
                0x00..=0x1f => return Err("trace-json-syntax"),
                _ => {}
            }
        }
        Err("trace-json-syntax")
    }

    fn scan_number(&mut self) -> Result<()> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("trace-json-syntax"),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("trace-json-syntax");
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("trace-json-syntax");
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.pos == start {
            return Err("trace-json-syntax");
        }
        Ok(())
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<()> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err("trace-json-syntax")
        }
    }
}

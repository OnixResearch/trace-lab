#![forbid(unsafe_code)]

//! First-class `NWSP-1` multi-agent causal-hop trace validator.
//!
//! Enforces fail-closed invariants over multi-agent typed-wire swarm traces:
//! - Strictly monotonic `hop_index` and non-decreasing `round_index`,
//! - Parent-hop causality (`parent_hop_index < hop_index` referencing a prior accepted hop),
//! - Causal hop ordering (`CLAIM -> DIAG/COUNTEREXAMPLE -> PATCH_HINT -> VERIFY_HASH -> EDIT_PROPOSAL -> VERDICT`),
//! - Role-to-opcode authenticity across `scout`, `verifier`, `patcher`, `weight_editor`, and `coordinator`,
//! - Wire-byte cap enforcement (`<= 256 B` standard JSON mode and strict `<= 64 B` `U1-Typed` mode),
//! - Fail-closed hidden-oracle firewall (`hidden_oracle_leaked == false`, zero hidden-oracle keys in
//!   non-verifying hops, and zero `PROMOTE` verdict without a prior verified
//!   `VERIFY_HASH(passed=true, hidden_ok=true)` on its causal ancestor chain).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::common::{
    self, Result, optional_str, optional_u64, reject_unknown_keys, require_array, require_bool,
    require_object, require_str, require_u64, validate_json_strict,
};

pub const NWSP1_TRACE_SCHEMA_V1: &str = "trace-lab.nwsp1-causal-hop-trace.v1";
pub const NWSP1_REPORT_SCHEMA_V1: &str = "trace-lab.nwsp1-causal-hop-report.v1";
pub const NWSP1_TRACE_MAX_BYTES: usize = 512 * 1024;
pub const DEFAULT_MAX_WIRE_BYTES: u64 = 256;
pub const STRICT_U1_MAX_WIRE_BYTES: u64 = 64;

// Exact fail-closed NWSP-1 causal-hop trace error codes.
pub const E_TRACE_EMPTY_HOPS: &str = "E_TRACE_EMPTY_HOPS";
pub const E_TRACE_WIRE_CAP_CONFIG: &str = "E_TRACE_WIRE_CAP_CONFIG";
pub const E_TRACE_NON_MONOTONIC_HOP: &str = "E_TRACE_NON_MONOTONIC_HOP";
pub const E_TRACE_NON_MONOTONIC_ROUND: &str = "E_TRACE_NON_MONOTONIC_ROUND";
pub const E_TRACE_BROKEN_PARENT_CAUSALITY: &str = "E_TRACE_BROKEN_PARENT_CAUSALITY";
pub const E_TRACE_CAUSAL_ORDER: &str = "E_TRACE_CAUSAL_ORDER";
pub const E_TRACE_WIRE_OVERSIZED: &str = "E_TRACE_WIRE_OVERSIZED";
pub const E_TRACE_HIDDEN_ORACLE_LEAK: &str = "E_TRACE_HIDDEN_ORACLE_LEAK";
pub const E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH: &str = "E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH";
pub const E_TRACE_PROMOTE_UNVERIFIED_PUBLIC: &str = "E_TRACE_PROMOTE_UNVERIFIED_PUBLIC";
pub const E_TRACE_PROMOTE_HIDDEN_FAILED: &str = "E_TRACE_PROMOTE_HIDDEN_FAILED";
pub const E_TRACE_EDIT_WITHOUT_PASSING_VERIFY: &str = "E_TRACE_EDIT_WITHOUT_PASSING_VERIFY";
pub const E_TRACE_ROLE_OPCODE_MISMATCH: &str = "E_TRACE_ROLE_OPCODE_MISMATCH";
pub const E_TRACE_REJECTED_HOP_MISSING_ERROR: &str = "E_TRACE_REJECTED_HOP_MISSING_ERROR";

const FORBIDDEN_HIDDEN_KEYS: [&str; 6] = [
    "hidden_ok",
    "hidden_checks",
    "hidden_expected",
    "hidden_passed",
    "hidden_test",
    "hidden_oracle",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WireMode {
    Json256,
    U1Strict64,
}

impl WireMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Json256 => "json_256",
            Self::U1Strict64 => "u1_strict_64",
        }
    }

    pub fn cap_limit(self) -> u64 {
        match self {
            Self::Json256 => DEFAULT_MAX_WIRE_BYTES,
            Self::U1Strict64 => STRICT_U1_MAX_WIRE_BYTES,
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "json_256" => Ok(Self::Json256),
            "u1_strict_64" => Ok(Self::U1Strict64),
            _ => Err("unknown-wire-mode"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgentRole {
    Scout,
    Verifier,
    Patcher,
    WeightEditor,
    Coordinator,
}

impl AgentRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scout => "scout",
            Self::Verifier => "verifier",
            Self::Patcher => "patcher",
            Self::WeightEditor => "weight_editor",
            Self::Coordinator => "coordinator",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "scout" => Ok(Self::Scout),
            "verifier" => Ok(Self::Verifier),
            "patcher" => Ok(Self::Patcher),
            "weight_editor" => Ok(Self::WeightEditor),
            "coordinator" => Ok(Self::Coordinator),
            _ => Err("unknown-agent-role"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Opcode {
    Claim,
    Diag,
    Counterexample,
    PatchHint,
    VerifyHash,
    EditProposal,
    Verdict,
}

impl Opcode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claim => "CLAIM",
            Self::Diag => "DIAG",
            Self::Counterexample => "COUNTEREXAMPLE",
            Self::PatchHint => "PATCH_HINT",
            Self::VerifyHash => "VERIFY_HASH",
            Self::EditProposal => "EDIT_PROPOSAL",
            Self::Verdict => "VERDICT",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "CLAIM" => Ok(Self::Claim),
            "DIAG" => Ok(Self::Diag),
            "COUNTEREXAMPLE" => Ok(Self::Counterexample),
            "PATCH_HINT" => Ok(Self::PatchHint),
            "VERIFY_HASH" => Ok(Self::VerifyHash),
            "EDIT_PROPOSAL" => Ok(Self::EditProposal),
            "VERDICT" => Ok(Self::Verdict),
            _ => Err("unknown-opcode"),
        }
    }

    fn allows_sender(self, role: AgentRole) -> bool {
        match self {
            Self::Claim => role == AgentRole::Scout,
            Self::Diag | Self::Counterexample | Self::VerifyHash => role == AgentRole::Verifier,
            Self::PatchHint => matches!(role, AgentRole::Scout | AgentRole::Patcher),
            Self::EditProposal => role == AgentRole::WeightEditor,
            Self::Verdict => role == AgentRole::Coordinator,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Decision {
    Promote,
    Reject,
    Escalate,
}

impl Decision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Promote => "PROMOTE",
            Self::Reject => "REJECT",
            Self::Escalate => "ESCALATE",
        }
    }

    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "PROMOTE" => Ok(Self::Promote),
            "REJECT" => Ok(Self::Reject),
            "ESCALATE" => Ok(Self::Escalate),
            _ => Err("unknown-decision"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nwsp1Hop {
    pub hop_index: u64,
    pub parent_hop_index: Option<u64>,
    pub round_index: u64,
    pub sender_role: AgentRole,
    pub receiver_role: AgentRole,
    pub op: Option<Opcode>,
    pub expected_op: Option<Opcode>,
    pub wire_format: String,
    pub wire_bytes: u64,
    pub accepted: bool,
    pub error_code: Option<String>,
    pub frame_sha256: Option<String>,
    pub hidden_oracle_leaked: bool,
    pub verify_passed: Option<bool>,
    pub verify_hidden_ok: Option<bool>,
    pub verdict_decision: Option<Decision>,
    pub payload_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nwsp1Trace {
    pub trace_id: String,
    pub task_id: String,
    pub mode: String,
    pub wire_mode: WireMode,
    pub max_wire_bytes: u64,
    pub hidden_oracle_leaked: bool,
    pub public_passed: bool,
    pub hidden_passed: bool,
    pub final_decision: Decision,
    pub final_reason: String,
    pub receipt_sha256: Option<String>,
    pub hops: Vec<Nwsp1Hop>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ValidationOptions {
    pub force_strict_u1: bool,
    pub override_max_wire_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nwsp1Violation {
    pub error_code: &'static str,
    pub hop_index: Option<u64>,
    pub detail: String,
}

impl Nwsp1Violation {
    pub fn to_json(&self) -> Value {
        json!({
            "error_code": self.error_code,
            "hop_index": self.hop_index,
            "detail": self.detail,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nwsp1ValidationReport {
    pub trace_id: String,
    pub task_id: String,
    pub mode: String,
    pub wire_mode: WireMode,
    pub effective_max_wire_bytes: u64,
    pub valid: bool,
    pub primary_issue: Option<&'static str>,
    pub error_codes: Vec<&'static str>,
    pub violations: Vec<Nwsp1Violation>,
    pub total_hops: usize,
    pub accepted_hops: usize,
    pub rejected_hops: usize,
    pub max_accepted_wire_bytes: u64,
    pub hidden_oracle_leaked: bool,
    pub verified_public_and_hidden: bool,
    pub final_decision: Decision,
    pub causal_chain_ops: Vec<&'static str>,
}

impl Nwsp1ValidationReport {
    pub fn to_json(&self) -> Value {
        let violations: Vec<Value> = self
            .violations
            .iter()
            .map(Nwsp1Violation::to_json)
            .collect();
        json!({
            "schema": NWSP1_REPORT_SCHEMA_V1,
            "trace_id": self.trace_id,
            "task_id": self.task_id,
            "mode": self.mode,
            "wire_mode": self.wire_mode.as_str(),
            "max_wire_bytes": self.effective_max_wire_bytes,
            "valid": self.valid,
            "primary_issue": self.primary_issue,
            "error_codes": self.error_codes,
            "violations": violations,
            "total_hops": self.total_hops,
            "accepted_hops": self.accepted_hops,
            "rejected_hops": self.rejected_hops,
            "max_accepted_wire_bytes": self.max_accepted_wire_bytes,
            "hidden_oracle_leaked": self.hidden_oracle_leaked,
            "verified_public_and_hidden": self.verified_public_and_hidden,
            "final_decision": self.final_decision.as_str(),
            "causal_chain_ops": self.causal_chain_ops,
        })
    }
}

pub fn parse_trace(bytes: &[u8]) -> Result<Nwsp1Trace> {
    if bytes.len() > NWSP1_TRACE_MAX_BYTES {
        return Err("input-too-large");
    }
    validate_json_strict(bytes, true)?;
    let root_val: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    parse_trace_value(&root_val)
}

/// Parses an already-decoded strict JSON value into an [`Nwsp1Trace`].
///
/// Callers parsing from raw bytes must validate with [`validate_json_strict`] first.
pub fn parse_trace_value(root_val: &Value) -> Result<Nwsp1Trace> {
    let root = require_object(root_val)?;
    reject_unknown_keys(
        root,
        &[
            "schema",
            "trace_id",
            "task_id",
            "mode",
            "wire_mode",
            "max_wire_bytes",
            "hidden_oracle_leaked",
            "public_passed",
            "hidden_passed",
            "final_decision",
            "final_reason",
            "receipt_sha256",
            "hops",
        ],
    )?;

    let schema = require_str(root, "schema")?;
    if schema != NWSP1_TRACE_SCHEMA_V1 {
        return Err("unsupported-schema");
    }

    let trace_id = require_str(root, "trace_id")?;
    let task_id = require_str(root, "task_id")?;
    let mode = require_str(root, "mode")?;
    let wire_mode = WireMode::parse(&require_str(root, "wire_mode")?)?;
    let max_wire_bytes = require_u64(root, "max_wire_bytes")?;
    let hidden_oracle_leaked = require_bool(root, "hidden_oracle_leaked")?;
    let public_passed = require_bool(root, "public_passed")?;
    let hidden_passed = require_bool(root, "hidden_passed")?;
    let final_decision = Decision::parse(&require_str(root, "final_decision")?)?;
    let final_reason = require_str(root, "final_reason")?;
    let receipt_sha256 = optional_str(root, "receipt_sha256")?;

    let hops_arr = require_array(root, "hops")?;
    let mut hops = Vec::with_capacity(hops_arr.len());
    for item in hops_arr {
        hops.push(parse_hop(require_object(item)?)?);
    }

    Ok(Nwsp1Trace {
        trace_id,
        task_id,
        mode,
        wire_mode,
        max_wire_bytes,
        hidden_oracle_leaked,
        public_passed,
        hidden_passed,
        final_decision,
        final_reason,
        receipt_sha256,
        hops,
    })
}

fn parse_hop(map: &Map<String, Value>) -> Result<Nwsp1Hop> {
    reject_unknown_keys(
        map,
        &[
            "hop_index",
            "parent_hop_index",
            "round_index",
            "sender_role",
            "receiver_role",
            "op",
            "expected_op",
            "wire_format",
            "wire_bytes",
            "accepted",
            "error_code",
            "frame_sha256",
            "hidden_oracle_leaked",
            "verify_passed",
            "verify_hidden_ok",
            "verdict_decision",
            "payload_keys",
        ],
    )?;

    let hop_index = require_u64(map, "hop_index")?;
    if !map.contains_key("parent_hop_index") {
        return Err("missing-or-invalid-field");
    }
    let parent_hop_index = optional_u64(map, "parent_hop_index")?;
    let round_index = require_u64(map, "round_index")?;
    let sender_role = AgentRole::parse(&require_str(map, "sender_role")?)?;
    let receiver_role = AgentRole::parse(&require_str(map, "receiver_role")?)?;

    if !map.contains_key("op") {
        return Err("missing-or-invalid-field");
    }
    let op = match optional_str(map, "op")? {
        Some(raw) => Some(Opcode::parse(&raw)?),
        None => None,
    };
    let expected_op = match optional_str(map, "expected_op")? {
        Some(raw) => Some(Opcode::parse(&raw)?),
        None => None,
    };

    let wire_format = require_str(map, "wire_format")?;
    if !matches!(wire_format.as_str(), "json" | "u1" | "unknown") {
        return Err("unknown-wire-format");
    }
    let wire_bytes = require_u64(map, "wire_bytes")?;
    let accepted = require_bool(map, "accepted")?;
    let error_code = optional_str(map, "error_code")?;
    let frame_sha256 = optional_str(map, "frame_sha256")?;
    let hidden_oracle_leaked = optional_bool(map, "hidden_oracle_leaked")?.unwrap_or(false);
    let verify_passed = optional_bool(map, "verify_passed")?;
    let verify_hidden_ok = optional_bool(map, "verify_hidden_ok")?;
    let verdict_decision = match optional_str(map, "verdict_decision")? {
        Some(raw) => Some(Decision::parse(&raw)?),
        None => None,
    };
    let payload_keys = optional_string_list(map, "payload_keys")?;

    if accepted {
        let Some(accepted_op) = op else {
            return Err("accepted-hop-missing-op");
        };
        if accepted_op == Opcode::VerifyHash
            && (verify_passed.is_none() || verify_hidden_ok.is_none())
        {
            return Err("verify-hash-missing-verdict-fields");
        }
        if accepted_op == Opcode::Verdict && verdict_decision.is_none() {
            return Err("verdict-hop-missing-decision");
        }
    }

    Ok(Nwsp1Hop {
        hop_index,
        parent_hop_index,
        round_index,
        sender_role,
        receiver_role,
        op,
        expected_op,
        wire_format,
        wire_bytes,
        accepted,
        error_code,
        frame_sha256,
        hidden_oracle_leaked,
        verify_passed,
        verify_hidden_ok,
        verdict_decision,
        payload_keys,
    })
}

fn optional_bool(map: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        _ => Err("missing-or-invalid-field"),
    }
}

fn optional_string_list(map: &Map<String, Value>, key: &str) -> Result<Vec<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                let s = v.as_str().ok_or("missing-or-invalid-field")?;
                if s.is_empty() {
                    return Err("empty-string-field");
                }
                out.push(s.to_owned());
            }
            Ok(out)
        }
        _ => Err("missing-or-invalid-field"),
    }
}

/// Validates an `NWSP-1` multi-agent causal-hop trace against default trace config.
pub fn validate(trace: &Nwsp1Trace) -> Nwsp1ValidationReport {
    validate_with_options(trace, ValidationOptions::default())
}

/// Validates an `NWSP-1` multi-agent causal-hop trace with optional strict-U1 / wire-cap overrides.
pub fn validate_with_options(
    trace: &Nwsp1Trace,
    options: ValidationOptions,
) -> Nwsp1ValidationReport {
    let mut violations: Vec<Nwsp1Violation> = Vec::new();
    let effective_wire_mode = if options.force_strict_u1 {
        WireMode::U1Strict64
    } else {
        trace.wire_mode
    };
    let mode_cap_limit = effective_wire_mode.cap_limit();
    let requested_cap = options
        .override_max_wire_bytes
        .unwrap_or(trace.max_wire_bytes);

    if trace.max_wire_bytes == 0 || trace.max_wire_bytes > trace.wire_mode.cap_limit() {
        push_violation(
            &mut violations,
            E_TRACE_WIRE_CAP_CONFIG,
            None,
            format!(
                "trace max_wire_bytes={} violates mode '{}' bound (1..={})",
                trace.max_wire_bytes,
                trace.wire_mode.as_str(),
                trace.wire_mode.cap_limit()
            ),
        );
    }
    if requested_cap == 0 || requested_cap > mode_cap_limit {
        // When --strict-u1 is forced on a json_256 trace without explicit override,
        // clamp effective cap to 64 B so oversized hops trigger E_TRACE_WIRE_OVERSIZED.
        if !(options.force_strict_u1 && options.override_max_wire_bytes.is_none()) {
            push_violation(
                &mut violations,
                E_TRACE_WIRE_CAP_CONFIG,
                None,
                format!(
                    "effective max_wire_bytes={} exceeds mode '{}' bound (1..={})",
                    requested_cap,
                    effective_wire_mode.as_str(),
                    mode_cap_limit
                ),
            );
        }
    }
    let effective_max_wire_bytes = requested_cap.min(mode_cap_limit).max(1);

    let mut any_hidden_leak = trace.hidden_oracle_leaked;
    if trace.hidden_oracle_leaked {
        push_violation(
            &mut violations,
            E_TRACE_HIDDEN_ORACLE_LEAK,
            None,
            "trace-level hidden_oracle_leaked flag is true".to_owned(),
        );
    }

    if trace.hops.is_empty() {
        push_violation(
            &mut violations,
            E_TRACE_EMPTY_HOPS,
            None,
            "trace contains zero hops".to_owned(),
        );
    }

    let mut accepted_by_index: BTreeMap<u64, &Nwsp1Hop> = BTreeMap::new();
    let mut causal_chain_ops: Vec<&'static str> = Vec::new();
    let mut prev_hop_index: Option<u64> = None;
    let mut prev_round_index: Option<u64> = None;
    let mut accepted_hops = 0usize;
    let mut rejected_hops = 0usize;
    let mut max_accepted_wire_bytes = 0u64;
    let mut saw_any_verdict = false;
    let mut verified_public_and_hidden = false;

    for hop in &trace.hops {
        // 1. Strictly monotonic hop_index and non-decreasing round_index.
        if let Some(prev) = prev_hop_index
            && hop.hop_index <= prev
        {
            push_violation(
                &mut violations,
                E_TRACE_NON_MONOTONIC_HOP,
                Some(hop.hop_index),
                format!(
                    "hop_index {} is not strictly greater than previous hop_index {}",
                    hop.hop_index, prev
                ),
            );
        }
        prev_hop_index = Some(hop.hop_index);

        if let Some(prev_r) = prev_round_index
            && hop.round_index < prev_r
        {
            push_violation(
                &mut violations,
                E_TRACE_NON_MONOTONIC_ROUND,
                Some(hop.hop_index),
                format!(
                    "round_index {} regressed below previous round_index {}",
                    hop.round_index, prev_r
                ),
            );
        }
        prev_round_index = Some(hop.round_index);

        // 2. Hidden-oracle leak check on EVERY hop (accepted or rejected).
        if hop.hidden_oracle_leaked {
            any_hidden_leak = true;
            push_violation(
                &mut violations,
                E_TRACE_HIDDEN_ORACLE_LEAK,
                Some(hop.hop_index),
                "hop flagged hidden_oracle_leaked=true".to_owned(),
            );
        }
        if matches!(
            hop.op,
            Some(Opcode::Claim | Opcode::Diag | Opcode::Counterexample | Opcode::PatchHint)
        ) {
            for key in &hop.payload_keys {
                if FORBIDDEN_HIDDEN_KEYS.contains(&key.as_str()) {
                    any_hidden_leak = true;
                    push_violation(
                        &mut violations,
                        E_TRACE_HIDDEN_ORACLE_LEAK,
                        Some(hop.hop_index),
                        format!(
                            "non-verifying {} hop leaked hidden-oracle payload key '{}'",
                            hop.op.map(Opcode::as_str).unwrap_or("UNKNOWN"),
                            key
                        ),
                    );
                }
            }
        }

        // 3. Rejected hops: audit-only firewall rejection telemetry.
        if !hop.accepted {
            rejected_hops += 1;
            if hop.error_code.is_none() {
                push_violation(
                    &mut violations,
                    E_TRACE_REJECTED_HOP_MISSING_ERROR,
                    Some(hop.hop_index),
                    "rejected hop must record an explicit firewall error_code".to_owned(),
                );
            }
            if let Some(parent_idx) = hop.parent_hop_index
                && (parent_idx >= hop.hop_index || !accepted_by_index.contains_key(&parent_idx))
            {
                push_violation(
                    &mut violations,
                    E_TRACE_BROKEN_PARENT_CAUSALITY,
                    Some(hop.hop_index),
                    format!(
                        "rejected hop references invalid parent_hop_index {}",
                        parent_idx
                    ),
                );
            }
            continue;
        }

        accepted_hops += 1;
        let op = match hop.op {
            Some(op) => op,
            None => {
                push_violation(
                    &mut violations,
                    E_TRACE_CAUSAL_ORDER,
                    Some(hop.hop_index),
                    "accepted hop is missing opcode".to_owned(),
                );
                continue;
            }
        };

        // 4. Wire-byte cap enforcement on accepted frames.
        max_accepted_wire_bytes = max_accepted_wire_bytes.max(hop.wire_bytes);
        if hop.wire_bytes == 0 || hop.wire_bytes > effective_max_wire_bytes {
            push_violation(
                &mut violations,
                E_TRACE_WIRE_OVERSIZED,
                Some(hop.hop_index),
                format!(
                    "accepted {} frame wire_bytes={} exceeds cap {} (mode={})",
                    op.as_str(),
                    hop.wire_bytes,
                    effective_max_wire_bytes,
                    effective_wire_mode.as_str()
                ),
            );
        }

        // 5. Role-to-opcode authenticity check.
        if !op.allows_sender(hop.sender_role) {
            push_violation(
                &mut violations,
                E_TRACE_ROLE_OPCODE_MISMATCH,
                Some(hop.hop_index),
                format!(
                    "sender_role '{}' is not authorized to emit opcode '{}'",
                    hop.sender_role.as_str(),
                    op.as_str()
                ),
            );
        }

        // 6. Parent-hop causality resolution.
        let parent_hop: Option<&Nwsp1Hop> = match hop.parent_hop_index {
            None => {
                if !accepted_by_index.is_empty() {
                    push_violation(
                        &mut violations,
                        E_TRACE_BROKEN_PARENT_CAUSALITY,
                        Some(hop.hop_index),
                        format!(
                            "non-root accepted {} hop has null parent_hop_index",
                            op.as_str()
                        ),
                    );
                }
                None
            }
            Some(parent_idx) => {
                if parent_idx >= hop.hop_index {
                    push_violation(
                        &mut violations,
                        E_TRACE_BROKEN_PARENT_CAUSALITY,
                        Some(hop.hop_index),
                        format!(
                            "parent_hop_index {} must be strictly less than hop_index {}",
                            parent_idx, hop.hop_index
                        ),
                    );
                    None
                } else if let Some(parent) = accepted_by_index.get(&parent_idx) {
                    Some(*parent)
                } else {
                    push_violation(
                        &mut violations,
                        E_TRACE_BROKEN_PARENT_CAUSALITY,
                        Some(hop.hop_index),
                        format!(
                            "parent_hop_index {} does not reference a prior accepted hop",
                            parent_idx
                        ),
                    );
                    None
                }
            }
        };

        // 7. Fail-closed PROMOTE firewall BEFORE generic causal-order check so forged
        //    PROMOTE without VERIFY_HASH surfaces E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH first.
        if op == Opcode::Verdict && hop.verdict_decision == Some(Decision::Promote) {
            check_promote_firewall(
                &mut violations,
                Some(hop.hop_index),
                parent_hop,
                &accepted_by_index,
            );
        }

        // 8. Causal hop ordering check.
        if saw_any_verdict {
            push_violation(
                &mut violations,
                E_TRACE_CAUSAL_ORDER,
                Some(hop.hop_index),
                format!(
                    "accepted {} hop appeared after terminal VERDICT",
                    op.as_str()
                ),
            );
        } else if accepted_by_index.is_empty() {
            if op != Opcode::Claim {
                push_violation(
                    &mut violations,
                    E_TRACE_CAUSAL_ORDER,
                    Some(hop.hop_index),
                    format!("first accepted hop must be CLAIM, found {}", op.as_str()),
                );
            }
        } else if let Some(parent) = parent_hop
            && let Some(parent_op) = parent.op
        {
            check_causal_transition(&mut violations, parent, parent_op, hop, op);
        }

        if op == Opcode::VerifyHash
            && hop.verify_passed == Some(true)
            && hop.verify_hidden_ok == Some(true)
        {
            verified_public_and_hidden = true;
        }
        if op == Opcode::Verdict {
            saw_any_verdict = true;
        }

        causal_chain_ops.push(op.as_str());
        accepted_by_index.insert(hop.hop_index, hop);
    }

    // 9. Trace-level PROMOTE fail-closed consistency firewall.
    if trace.final_decision == Decision::Promote {
        let last_verify = accepted_by_index
            .values()
            .rev()
            .find(|h| h.op == Some(Opcode::VerifyHash))
            .copied();
        match last_verify {
            None => {
                push_violation(
                    &mut violations,
                    E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH,
                    None,
                    "final_decision=PROMOTE without any prior accepted VERIFY_HASH hop".to_owned(),
                );
            }
            Some(vh) => {
                if vh.verify_passed != Some(true) || !trace.public_passed {
                    push_violation(
                        &mut violations,
                        E_TRACE_PROMOTE_UNVERIFIED_PUBLIC,
                        Some(vh.hop_index),
                        "final_decision=PROMOTE requires VERIFY_HASH(passed=true) and public_passed=true".to_owned(),
                    );
                } else if vh.verify_hidden_ok != Some(true) || !trace.hidden_passed {
                    push_violation(
                        &mut violations,
                        E_TRACE_PROMOTE_HIDDEN_FAILED,
                        Some(vh.hop_index),
                        "final_decision=PROMOTE requires VERIFY_HASH(hidden_ok=true) and hidden_passed=true".to_owned(),
                    );
                }
            }
        }
    }

    let mut seen_codes = BTreeSet::new();
    let mut error_codes = Vec::new();
    for v in &violations {
        if seen_codes.insert(v.error_code) {
            error_codes.push(v.error_code);
        }
    }
    let primary_issue = violations.first().map(|v| v.error_code);

    Nwsp1ValidationReport {
        trace_id: trace.trace_id.clone(),
        task_id: trace.task_id.clone(),
        mode: trace.mode.clone(),
        wire_mode: effective_wire_mode,
        effective_max_wire_bytes,
        valid: violations.is_empty(),
        primary_issue,
        error_codes,
        violations,
        total_hops: trace.hops.len(),
        accepted_hops,
        rejected_hops,
        max_accepted_wire_bytes,
        hidden_oracle_leaked: any_hidden_leak,
        verified_public_and_hidden,
        final_decision: trace.final_decision,
        causal_chain_ops,
    }
}

fn check_promote_firewall(
    violations: &mut Vec<Nwsp1Violation>,
    verdict_hop_index: Option<u64>,
    parent_hop: Option<&Nwsp1Hop>,
    accepted_by_index: &BTreeMap<u64, &Nwsp1Hop>,
) {
    // Walk causal ancestor chain from verdict parent to find nearest prior VERIFY_HASH.
    let mut cur = parent_hop;
    let mut steps = 0usize;
    let mut ancestor_verify: Option<&Nwsp1Hop> = None;
    while let Some(node) = cur {
        if steps > accepted_by_index.len() {
            break;
        }
        steps += 1;
        if node.op == Some(Opcode::VerifyHash) {
            ancestor_verify = Some(node);
            break;
        }
        cur = node
            .parent_hop_index
            .and_then(|idx| accepted_by_index.get(&idx).copied());
    }

    match ancestor_verify {
        None => {
            push_violation(
                violations,
                E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH,
                verdict_hop_index,
                "VERDICT(PROMOTE) lacks a prior VERIFY_HASH on its causal ancestor chain"
                    .to_owned(),
            );
        }
        Some(vh) => {
            if vh.verify_passed != Some(true) {
                push_violation(
                    violations,
                    E_TRACE_PROMOTE_UNVERIFIED_PUBLIC,
                    verdict_hop_index,
                    format!(
                        "VERDICT(PROMOTE) follows VERIFY_HASH hop {} with passed={:?}",
                        vh.hop_index, vh.verify_passed
                    ),
                );
            } else if vh.verify_hidden_ok != Some(true) {
                push_violation(
                    violations,
                    E_TRACE_PROMOTE_HIDDEN_FAILED,
                    verdict_hop_index,
                    format!(
                        "VERDICT(PROMOTE) follows VERIFY_HASH hop {} with hidden_ok={:?}",
                        vh.hop_index, vh.verify_hidden_ok
                    ),
                );
            }
        }
    }
}

fn check_causal_transition(
    violations: &mut Vec<Nwsp1Violation>,
    parent: &Nwsp1Hop,
    parent_op: Opcode,
    child: &Nwsp1Hop,
    child_op: Opcode,
) {
    use Opcode::*;

    if child_op == EditProposal && parent_op == VerifyHash && parent.verify_passed != Some(true) {
        push_violation(
            violations,
            E_TRACE_EDIT_WITHOUT_PASSING_VERIFY,
            Some(child.hop_index),
            format!(
                "EDIT_PROPOSAL follows VERIFY_HASH hop {} with passed={:?}",
                parent.hop_index, parent.verify_passed
            ),
        );
        return;
    }

    let allowed = match (parent_op, child_op) {
        // CLAIM -> DIAG | COUNTEREXAMPLE | VERIFY_HASH (immediate pass)
        (Claim, Diag | Counterexample | VerifyHash) => true,
        // DIAG -> COUNTEREXAMPLE | PATCH_HINT | VERIFY_HASH
        (Diag, Counterexample | PatchHint | VerifyHash) => true,
        // COUNTEREXAMPLE -> PATCH_HINT | VERIFY_HASH, or next repair round -> DIAG
        (Counterexample, PatchHint | VerifyHash) => true,
        (Counterexample, Diag) => child.round_index > parent.round_index,
        // PATCH_HINT -> PATCH_HINT (scout->patcher) | VERIFY_HASH, or next repair round -> DIAG/COUNTEREXAMPLE
        (PatchHint, PatchHint | VerifyHash) => true,
        (PatchHint, Diag | Counterexample) => child.round_index > parent.round_index,
        // VERIFY_HASH -> EDIT_PROPOSAL | VERDICT
        (VerifyHash, EditProposal | Verdict) => true,
        // EDIT_PROPOSAL -> VERDICT
        (EditProposal, Verdict) => true,
        // Everything else violates NWSP-1 causal hop order.
        _ => false,
    };

    if !allowed {
        push_violation(
            violations,
            E_TRACE_CAUSAL_ORDER,
            Some(child.hop_index),
            format!(
                "illegal causal hop transition {} (hop {}, round {}) -> {} (hop {}, round {})",
                parent_op.as_str(),
                parent.hop_index,
                parent.round_index,
                child_op.as_str(),
                child.hop_index,
                child.round_index
            ),
        );
    }
}

fn push_violation(
    violations: &mut Vec<Nwsp1Violation>,
    error_code: &'static str,
    hop_index: Option<u64>,
    detail: String,
) {
    // Avoid exact duplicate (error_code, hop_index) noise when both hop-level and trace-level checks trigger.
    if violations
        .iter()
        .any(|v| v.error_code == error_code && v.hop_index == hop_index)
    {
        return;
    }
    violations.push(Nwsp1Violation {
        error_code,
        hop_index,
        detail,
    });
}

/// Ensures serialized NWSP-1 validation artifacts contain no host-local paths.
pub fn assert_no_host_path_leak(bytes: &[u8]) -> Result<()> {
    common::assert_no_home_leak(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| "invalid-utf8-artifact")?;
    for forbidden in ["/Users/", "/root/", "/nix/store/"] {
        if text.contains(forbidden) {
            return Err("output-host-path-leak");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_3agent_trace(wire_mode: WireMode) -> Nwsp1Trace {
        let cap = wire_mode.cap_limit();
        let fmt = if wire_mode == WireMode::U1Strict64 {
            "u1"
        } else {
            "json"
        };
        let b = if wire_mode == WireMode::U1Strict64 {
            48
        } else {
            128
        };
        let sha = "a".repeat(64);
        Nwsp1Trace {
            trace_id: "nwsp1-unit-clean".to_owned(),
            task_id: "t_affine_01".to_owned(),
            mode: "swarm_3role".to_owned(),
            wire_mode,
            max_wire_bytes: cap,
            hidden_oracle_leaked: false,
            public_passed: true,
            hidden_passed: true,
            final_decision: Decision::Promote,
            final_reason: "VERIFIED_GAIN".to_owned(),
            receipt_sha256: Some("b".repeat(64)),
            hops: vec![
                Nwsp1Hop {
                    hop_index: 0,
                    parent_hop_index: None,
                    round_index: 0,
                    sender_role: AgentRole::Scout,
                    receiver_role: AgentRole::Verifier,
                    op: Some(Opcode::Claim),
                    expected_op: Some(Opcode::Claim),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: None,
                    payload_keys: vec!["nonce".to_owned(), "scope".to_owned()],
                },
                Nwsp1Hop {
                    hop_index: 1,
                    parent_hop_index: Some(0),
                    round_index: 1,
                    sender_role: AgentRole::Verifier,
                    receiver_role: AgentRole::Scout,
                    op: Some(Opcode::Diag),
                    expected_op: Some(Opcode::Diag),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: None,
                    payload_keys: vec!["cause".to_owned(), "err".to_owned(), "summary".to_owned()],
                },
                Nwsp1Hop {
                    hop_index: 2,
                    parent_hop_index: Some(1),
                    round_index: 1,
                    sender_role: AgentRole::Verifier,
                    receiver_role: AgentRole::Scout,
                    op: Some(Opcode::Counterexample),
                    expected_op: Some(Opcode::Counterexample),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: None,
                    payload_keys: vec![
                        "actual".to_owned(),
                        "expected".to_owned(),
                        "input".to_owned(),
                    ],
                },
                Nwsp1Hop {
                    hop_index: 3,
                    parent_hop_index: Some(2),
                    round_index: 1,
                    sender_role: AgentRole::Scout,
                    receiver_role: AgentRole::Patcher,
                    op: Some(Opcode::PatchHint),
                    expected_op: Some(Opcode::PatchHint),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: None,
                    payload_keys: vec![
                        "action".to_owned(),
                        "new".to_owned(),
                        "old".to_owned(),
                        "target".to_owned(),
                    ],
                },
                Nwsp1Hop {
                    hop_index: 4,
                    parent_hop_index: Some(3),
                    round_index: 1,
                    sender_role: AgentRole::Patcher,
                    receiver_role: AgentRole::Verifier,
                    op: Some(Opcode::PatchHint),
                    expected_op: Some(Opcode::PatchHint),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: None,
                    payload_keys: vec![
                        "action".to_owned(),
                        "new".to_owned(),
                        "old".to_owned(),
                        "target".to_owned(),
                    ],
                },
                Nwsp1Hop {
                    hop_index: 5,
                    parent_hop_index: Some(4),
                    round_index: 2,
                    sender_role: AgentRole::Verifier,
                    receiver_role: AgentRole::WeightEditor,
                    op: Some(Opcode::VerifyHash),
                    expected_op: Some(Opcode::VerifyHash),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: Some(true),
                    verify_hidden_ok: Some(true),
                    verdict_decision: None,
                    payload_keys: vec![
                        "hidden_ok".to_owned(),
                        "passed".to_owned(),
                        "sha256".to_owned(),
                    ],
                },
                Nwsp1Hop {
                    hop_index: 6,
                    parent_hop_index: Some(5),
                    round_index: 2,
                    sender_role: AgentRole::WeightEditor,
                    receiver_role: AgentRole::Coordinator,
                    op: Some(Opcode::EditProposal),
                    expected_op: Some(Opcode::EditProposal),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha.clone()),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: None,
                    payload_keys: vec![
                        "gain_bp".to_owned(),
                        "plan_sha256".to_owned(),
                        "preset".to_owned(),
                        "risk".to_owned(),
                    ],
                },
                Nwsp1Hop {
                    hop_index: 7,
                    parent_hop_index: Some(6),
                    round_index: 2,
                    sender_role: AgentRole::Coordinator,
                    receiver_role: AgentRole::Coordinator,
                    op: Some(Opcode::Verdict),
                    expected_op: Some(Opcode::Verdict),
                    wire_format: fmt.to_owned(),
                    wire_bytes: b,
                    accepted: true,
                    error_code: None,
                    frame_sha256: Some(sha),
                    hidden_oracle_leaked: false,
                    verify_passed: None,
                    verify_hidden_ok: None,
                    verdict_decision: Some(Decision::Promote),
                    payload_keys: vec!["decision".to_owned(), "reason".to_owned()],
                },
            ],
        }
    }

    #[test]
    fn clean_json_256_and_u1_64_traces_pass() {
        for mode in [WireMode::Json256, WireMode::U1Strict64] {
            let trace = clean_3agent_trace(mode);
            let report = validate(&trace);
            assert!(
                report.valid,
                "mode {:?} failed: {:?}",
                mode, report.violations
            );
            assert_eq!(report.primary_issue, None);
            assert_eq!(report.accepted_hops, 8);
            assert_eq!(report.rejected_hops, 0);
            assert!(report.verified_public_and_hidden);
            assert!(!report.hidden_oracle_leaked);
        }
    }

    #[test]
    fn rejects_out_of_order_causal_hops() {
        let mut trace = clean_3agent_trace(WireMode::Json256);
        // Swap PATCH_HINT (hop 3) directly after CLAIM (hop 0) -> skips DIAG/COUNTEREXAMPLE
        trace.hops[1].op = Some(Opcode::PatchHint);
        trace.hops[1].sender_role = AgentRole::Scout;
        trace.hops[1].receiver_role = AgentRole::Patcher;
        let report = validate(&trace);
        assert!(!report.valid);
        assert_eq!(report.primary_issue, Some(E_TRACE_CAUSAL_ORDER));
    }

    #[test]
    fn rejects_promote_without_verify_hash() {
        let mut trace = clean_3agent_trace(WireMode::Json256);
        // Drop VERIFY_HASH (hop 5) and EDIT_PROPOSAL (hop 6), link VERDICT(PROMOTE) directly to PATCH_HINT (hop 4)
        trace
            .hops
            .retain(|h| !matches!(h.op, Some(Opcode::VerifyHash | Opcode::EditProposal)));
        let last = trace.hops.last_mut().unwrap();
        last.hop_index = 5;
        last.parent_hop_index = Some(4);
        let report = validate(&trace);
        assert!(!report.valid);
        assert_eq!(
            report.primary_issue,
            Some(E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH)
        );
        assert!(
            report
                .error_codes
                .contains(&E_TRACE_PROMOTE_WITHOUT_VERIFY_HASH)
        );
    }

    #[test]
    fn rejects_promote_when_verify_hidden_ok_false() {
        let mut trace = clean_3agent_trace(WireMode::Json256);
        trace.hidden_passed = false;
        trace.hops[5].verify_hidden_ok = Some(false);
        let report = validate(&trace);
        assert!(!report.valid);
        assert_eq!(report.primary_issue, Some(E_TRACE_PROMOTE_HIDDEN_FAILED));
    }

    #[test]
    fn rejects_oversized_wire_frames_in_256_and_64_modes() {
        let mut trace_256 = clean_3agent_trace(WireMode::Json256);
        trace_256.hops[3].wire_bytes = 257;
        let r256 = validate(&trace_256);
        assert!(!r256.valid);
        assert_eq!(r256.primary_issue, Some(E_TRACE_WIRE_OVERSIZED));

        let mut trace_64 = clean_3agent_trace(WireMode::U1Strict64);
        trace_64.hops[2].wire_bytes = 65;
        let r64 = validate(&trace_64);
        assert!(!r64.valid);
        assert_eq!(r64.primary_issue, Some(E_TRACE_WIRE_OVERSIZED));
    }

    #[test]
    fn rejects_hidden_oracle_leak_at_trace_hop_and_payload_levels() {
        let mut t1 = clean_3agent_trace(WireMode::Json256);
        t1.hidden_oracle_leaked = true;
        assert_eq!(
            validate(&t1).primary_issue,
            Some(E_TRACE_HIDDEN_ORACLE_LEAK)
        );

        let mut t2 = clean_3agent_trace(WireMode::Json256);
        t2.hops[2].hidden_oracle_leaked = true;
        assert_eq!(
            validate(&t2).primary_issue,
            Some(E_TRACE_HIDDEN_ORACLE_LEAK)
        );

        let mut t3 = clean_3agent_trace(WireMode::Json256);
        t3.hops[1].payload_keys.push("hidden_ok".to_owned());
        assert_eq!(
            validate(&t3).primary_issue,
            Some(E_TRACE_HIDDEN_ORACLE_LEAK)
        );
    }

    #[test]
    fn rejects_non_monotonic_hop_and_broken_parent_causality() {
        let mut t1 = clean_3agent_trace(WireMode::Json256);
        t1.hops[2].hop_index = 1; // duplicate/non-monotonic
        assert_eq!(validate(&t1).primary_issue, Some(E_TRACE_NON_MONOTONIC_HOP));

        let mut t2 = clean_3agent_trace(WireMode::Json256);
        t2.hops[3].parent_hop_index = Some(99); // dangling future parent
        assert_eq!(
            validate(&t2).primary_issue,
            Some(E_TRACE_BROKEN_PARENT_CAUSALITY)
        );
    }
}

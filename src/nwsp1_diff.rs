#![forbid(unsafe_code)]

//! Pure-core multi-round `NWSP-1` swarm episode diff & automated root-cause attribution.
//!
//! Compares two bounded episode trace sets (e.g. `G0*` vs `G1` or `G1` vs `G2`) and computes:
//! - Fail-closed per-episode `NWSP-1` causal-hop / wire-cap / hidden-oracle validation,
//! - Exact paired win/loss transition counts (`n11`, `n10` candidate gains, `n01` regressions,
//!   `n00`, net gain, and exact one-sided McNemar binomial p-value),
//! - Wire-rejection root-cause breakdown by `(opcode, error_code, sender_role)` plus deltas,
//! - Entropy / duplicate-candidate collapse detection (`< 90%` multi-round `PATCH_HINT`
//!   distinctness per `AGENTS.md §7.2`),
//! - Public-smoke-skip & 0-patch episode detection (`CLAIM -> VERIFY_HASH -> VERDICT` with
//!   zero accepted `PATCH_HINT` hops),
//! - Exhaustive per-episode and per-regression root-cause attribution (`RootCauseCategory`).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::common::{
    Result, ratio_round4, reject_unknown_keys, require_array, require_object, require_str,
    validate_json_strict,
};
use crate::nwsp1::{
    AgentRole, Decision, E_TRACE_REJECTED_HOP_MISSING_ERROR, Nwsp1Trace, Nwsp1ValidationReport,
    Opcode, ValidationOptions, parse_trace_value, validate_with_options,
};

pub const NWSP1_EPISODE_SET_SCHEMA_V1: &str = "trace-lab.nwsp1-episode-set.v1";
pub const NWSP1_EPISODE_DIFF_REPORT_SCHEMA_V1: &str = "trace-lab.nwsp1-episode-diff-report.v1";
pub const NWSP1_EPISODE_DIFF_RUN_SCHEMA_V1: &str = "trace-lab.nwsp1-episode-diff-run.v1";
pub const NWSP1_EPISODE_SET_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_EPISODES_PER_SET: usize = 4_096;
pub const DEFAULT_MIN_DISTINCTNESS_BP: u64 = 9_000;
pub const MAX_DISTINCTNESS_BP: u64 = 10_000;

const _: () = assert!(DEFAULT_MIN_DISTINCTNESS_BP >= 1);
const _: () = assert!(DEFAULT_MIN_DISTINCTNESS_BP <= MAX_DISTINCTNESS_BP);

// Exact diagnostic alert codes emitted by `diff-nwsp1-episodes`.
pub const E_DIFF_EMPTY_EPISODE_SET: &str = "E_DIFF_EMPTY_EPISODE_SET";
pub const E_DIFF_BASELINE_TRACE_INVALID: &str = "E_DIFF_BASELINE_TRACE_INVALID";
pub const E_DIFF_CANDIDATE_TRACE_INVALID: &str = "E_DIFF_CANDIDATE_TRACE_INVALID";
pub const E_DIFF_CANDIDATE_ENTROPY_COLLAPSE: &str = "E_DIFF_CANDIDATE_ENTROPY_COLLAPSE";
pub const E_DIFF_CANDIDATE_PUBLIC_SMOKE_SKIP: &str = "E_DIFF_CANDIDATE_PUBLIC_SMOKE_SKIP";
pub const E_DIFF_CANDIDATE_ZERO_PATCH_EPISODES: &str = "E_DIFF_CANDIDATE_ZERO_PATCH_EPISODES";

// Exact per-episode anomaly flag codes.
pub const E_DIFF_ENTROPY_COLLAPSE: &str = "E_DIFF_ENTROPY_COLLAPSE";
pub const E_DIFF_PUBLIC_SMOKE_SKIP: &str = "E_DIFF_PUBLIC_SMOKE_SKIP";
pub const E_DIFF_ZERO_PATCH_EPISODE: &str = "E_DIFF_ZERO_PATCH_EPISODE";
pub const E_DIFF_TRACE_VALIDATION_FAILED: &str = "E_DIFF_TRACE_VALIDATION_FAILED";
pub const E_DIFF_HIDDEN_ORACLE_LEAK: &str = "E_DIFF_HIDDEN_ORACLE_LEAK";
pub const E_DIFF_WIRE_REJECTION: &str = "E_DIFF_WIRE_REJECTION";

/// Bounded basis-point threshold (`1..=10_000`) for multi-round candidate distinctness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DistinctnessThresholdBp(u64);

impl DistinctnessThresholdBp {
    #[must_use]
    pub const fn default_threshold() -> Self {
        Self(DEFAULT_MIN_DISTINCTNESS_BP)
    }

    pub fn new(bp: u64) -> Result<Self> {
        if bp == 0 || bp > MAX_DISTINCTNESS_BP {
            return Err("invalid-distinctness-threshold-bp");
        }
        Ok(Self(bp))
    }

    #[must_use]
    pub const fn as_bp(self) -> u64 {
        self.0
    }

    #[must_use]
    pub fn as_rate(self) -> f64 {
        ratio_round4(self.0, MAX_DISTINCTNESS_BP)
    }

    /// Exact integer check: returns `true` when `unique / total < threshold` (for `total >= 2`).
    #[must_use]
    pub const fn is_collapsed(self, unique: u64, total: u64) -> bool {
        if total < 2 {
            return false;
        }
        (unique as u128).saturating_mul(MAX_DISTINCTNESS_BP as u128)
            < (total as u128).saturating_mul(self.0 as u128)
    }
}

impl Default for DistinctnessThresholdBp {
    fn default() -> Self {
        Self::default_threshold()
    }
}

/// Configuration for [`diff_episode_sets`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffOptions {
    pub validation: ValidationOptions,
    pub min_distinctness_bp: DistinctnessThresholdBp,
}

/// Bounded set of `NWSP-1` episodes belonging to a single arm / generation (e.g. `G0*`, `G1`, `G2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nwsp1EpisodeSet {
    pub label: String,
    pub episodes: Vec<Nwsp1Trace>,
}

/// Exhaustive verified outcome for one `NWSP-1` episode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EpisodeVerdict {
    VerifiedPass,
    PublicOnlyPass,
    RejectedClean,
    Escalated,
    TraceInvalid,
}

impl EpisodeVerdict {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerifiedPass => "verified_pass",
            Self::PublicOnlyPass => "public_only_pass",
            Self::RejectedClean => "rejected_clean",
            Self::Escalated => "escalated",
            Self::TraceInvalid => "trace_invalid",
        }
    }

    #[must_use]
    pub const fn is_pass(self) -> bool {
        match self {
            Self::VerifiedPass => true,
            Self::PublicOnlyPass | Self::RejectedClean | Self::Escalated | Self::TraceInvalid => {
                false
            }
        }
    }
}

/// Exhaustive 2x2 paired McNemar cell between baseline and candidate for a shared `task_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PairedTransition {
    /// Both baseline and candidate passed (`n11`).
    BothPass,
    /// Candidate passed and baseline failed (`n10`: win/recovery).
    CandidateGain,
    /// Baseline passed and candidate failed (`n01`: regression/loss).
    CandidateRegression,
    /// Both baseline and candidate failed (`n00`).
    BothFail,
}

impl PairedTransition {
    #[must_use]
    pub const fn classify(baseline_passed: bool, candidate_passed: bool) -> Self {
        match (baseline_passed, candidate_passed) {
            (true, true) => Self::BothPass,
            (false, true) => Self::CandidateGain,
            (true, false) => Self::CandidateRegression,
            (false, false) => Self::BothFail,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BothPass => "both_pass",
            Self::CandidateGain => "candidate_gain",
            Self::CandidateRegression => "candidate_regression",
            Self::BothFail => "both_fail",
        }
    }
}

/// Exhaustive aggregate paired outcome classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiffOutcomeClassification {
    Improved,
    Flat,
    Regressed,
    NoPairedEpisodes,
}

impl DiffOutcomeClassification {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Improved => "improved",
            Self::Flat => "flat",
            Self::Regressed => "regressed",
            Self::NoPairedEpisodes => "no_paired_episodes",
        }
    }
}

/// Exhaustive primary root-cause attribution for every episode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RootCauseCategory {
    TraceInvariantViolation,
    PublicSmokeSkip,
    ZeroPatchAbort,
    EntropyCandidateCollapse,
    WireFirewallRejection,
    HiddenCheckFailure,
    PublicRepairExhausted,
    EscalatedUnresolved,
    NoFailure,
}

impl RootCauseCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TraceInvariantViolation => "trace_invariant_violation",
            Self::PublicSmokeSkip => "public_smoke_skip",
            Self::ZeroPatchAbort => "zero_patch_abort",
            Self::EntropyCandidateCollapse => "entropy_candidate_collapse",
            Self::WireFirewallRejection => "wire_firewall_rejection",
            Self::HiddenCheckFailure => "hidden_check_failure",
            Self::PublicRepairExhausted => "public_repair_exhausted",
            Self::EscalatedUnresolved => "escalated_unresolved",
            Self::NoFailure => "no_failure",
        }
    }
}

/// Exhaustive per-episode diagnostic anomaly flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnomalyFlag {
    EntropyCollapseBelowThreshold,
    PublicSmokeSkip,
    ZeroPatchEpisode,
    TraceValidationFailed,
    HiddenOracleLeak,
    WireRejectionObserved,
}

impl AnomalyFlag {
    #[must_use]
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::EntropyCollapseBelowThreshold => E_DIFF_ENTROPY_COLLAPSE,
            Self::PublicSmokeSkip => E_DIFF_PUBLIC_SMOKE_SKIP,
            Self::ZeroPatchEpisode => E_DIFF_ZERO_PATCH_EPISODE,
            Self::TraceValidationFailed => E_DIFF_TRACE_VALIDATION_FAILED,
            Self::HiddenOracleLeak => E_DIFF_HIDDEN_ORACLE_LEAK,
            Self::WireRejectionObserved => E_DIFF_WIRE_REJECTION,
        }
    }
}

/// Exhaustive fail-closed diff-level gate alert codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiffAlertCode {
    EmptyEpisodeSet,
    BaselineTraceInvalid,
    CandidateTraceInvalid,
    CandidateEntropyCollapse,
    CandidatePublicSmokeSkip,
    CandidateZeroPatchEpisodes,
}

impl DiffAlertCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyEpisodeSet => E_DIFF_EMPTY_EPISODE_SET,
            Self::BaselineTraceInvalid => E_DIFF_BASELINE_TRACE_INVALID,
            Self::CandidateTraceInvalid => E_DIFF_CANDIDATE_TRACE_INVALID,
            Self::CandidateEntropyCollapse => E_DIFF_CANDIDATE_ENTROPY_COLLAPSE,
            Self::CandidatePublicSmokeSkip => E_DIFF_CANDIDATE_PUBLIC_SMOKE_SKIP,
            Self::CandidateZeroPatchEpisodes => E_DIFF_CANDIDATE_ZERO_PATCH_EPISODES,
        }
    }
}

/// Exhaustive opcode classification for firewall-rejected hops (which may lack a parsed `op`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RejectedHopOpcode {
    Known(Opcode),
    Unspecified,
}

impl RejectedHopOpcode {
    #[must_use]
    pub const fn from_hop(expected_op: Option<Opcode>, observed_op: Option<Opcode>) -> Self {
        match expected_op {
            Some(op) => Self::Known(op),
            None => match observed_op {
                Some(op) => Self::Known(op),
                None => Self::Unspecified,
            },
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Known(op) => op.as_str(),
            Self::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Per-role multi-round candidate distinctness telemetry for one episode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleCandidateStats {
    pub accepted_patch_hints: u64,
    pub hashed_candidates: u64,
    pub unique_hashes: u64,
    pub unhashed_candidates: u64,
    pub collapsed: bool,
}

impl RoleCandidateStats {
    #[must_use]
    pub fn distinctness_rate(self) -> f64 {
        if self.hashed_candidates == 0 {
            1.0
        } else {
            ratio_round4(self.unique_hashes, self.hashed_candidates)
        }
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "accepted_patch_hints": self.accepted_patch_hints,
            "hashed_candidates": self.hashed_candidates,
            "unique_hashes": self.unique_hashes,
            "unhashed_candidates": self.unhashed_candidates,
            "distinctness_rate": self.distinctness_rate(),
            "collapsed": self.collapsed,
        })
    }
}

/// Detailed pure-core analysis for a single `NWSP-1` episode trace.
#[derive(Clone, Debug, PartialEq)]
pub struct EpisodeAnalysis {
    pub task_id: String,
    pub trace_id: String,
    pub verdict: EpisodeVerdict,
    pub trace_valid: bool,
    pub validation_primary_issue: Option<&'static str>,
    pub validation_error_codes: Vec<&'static str>,
    pub public_passed: bool,
    pub hidden_passed: bool,
    pub final_decision: Decision,
    pub final_reason: String,
    pub total_hops: usize,
    pub accepted_hops: usize,
    pub rejected_hops: usize,
    pub max_round_index: u64,
    pub accepted_patch_hint_hops: u64,
    pub patcher_stats: RoleCandidateStats,
    pub scout_stats: RoleCandidateStats,
    pub multi_round_candidate_total: u64,
    pub multi_round_candidate_unique: u64,
    pub multi_round_distinctness_rate: f64,
    pub entropy_collapsed: bool,
    pub is_zero_patch: bool,
    pub is_public_smoke_skip: bool,
    pub is_public_smoke_skip_hidden_fail: bool,
    pub primary_root_cause: RootCauseCategory,
    pub anomaly_flags: Vec<AnomalyFlag>,
}

impl EpisodeAnalysis {
    #[must_use]
    pub fn to_json(&self) -> Value {
        let flags: Vec<&'static str> = self.anomaly_flags.iter().map(|f| f.as_code()).collect();
        json!({
            "task_id": self.task_id,
            "trace_id": self.trace_id,
            "verdict": self.verdict.as_str(),
            "passed": self.verdict.is_pass(),
            "trace_valid": self.trace_valid,
            "validation_primary_issue": self.validation_primary_issue,
            "validation_error_codes": self.validation_error_codes,
            "public_passed": self.public_passed,
            "hidden_passed": self.hidden_passed,
            "final_decision": self.final_decision.as_str(),
            "final_reason": self.final_reason,
            "total_hops": self.total_hops,
            "accepted_hops": self.accepted_hops,
            "rejected_hops": self.rejected_hops,
            "max_round_index": self.max_round_index,
            "accepted_patch_hint_hops": self.accepted_patch_hint_hops,
            "patcher_candidates": self.patcher_stats.to_json(),
            "scout_candidates": self.scout_stats.to_json(),
            "multi_round_candidate_total": self.multi_round_candidate_total,
            "multi_round_candidate_unique": self.multi_round_candidate_unique,
            "multi_round_distinctness_rate": self.multi_round_distinctness_rate,
            "entropy_collapsed": self.entropy_collapsed,
            "is_zero_patch": self.is_zero_patch,
            "is_public_smoke_skip": self.is_public_smoke_skip,
            "is_public_smoke_skip_hidden_fail": self.is_public_smoke_skip_hidden_fail,
            "primary_root_cause": self.primary_root_cause.as_str(),
            "anomaly_flags": flags,
        })
    }
}

/// Wire-rejection breakdown cell keyed by `(opcode, error_code, sender_role)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireRejectionCell {
    pub opcode: RejectedHopOpcode,
    pub error_code: String,
    pub sender_role: AgentRole,
    pub hop_count: u64,
    pub episode_count: usize,
}

impl WireRejectionCell {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "opcode": self.opcode.as_str(),
            "error_code": self.error_code,
            "sender_role": self.sender_role.as_str(),
            "hop_count": self.hop_count,
            "episode_count": self.episode_count,
        })
    }
}

/// Wire-rejection aggregate summary for one arm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireRejectionSummary {
    pub total_rejected_hops: u64,
    pub episodes_with_rejections: usize,
    pub by_opcode: BTreeMap<RejectedHopOpcode, u64>,
    pub by_error_code: BTreeMap<String, u64>,
    pub by_opcode_and_error_code: Vec<WireRejectionCell>,
}

impl WireRejectionSummary {
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut by_op = serde_json::Map::new();
        for (op, count) in &self.by_opcode {
            by_op.insert(op.as_str().to_owned(), json!(count));
        }
        let mut by_err = serde_json::Map::new();
        for (code, count) in &self.by_error_code {
            by_err.insert(code.clone(), json!(count));
        }
        let cells: Vec<Value> = self
            .by_opcode_and_error_code
            .iter()
            .map(WireRejectionCell::to_json)
            .collect();
        json!({
            "total_rejected_hops": self.total_rejected_hops,
            "episodes_with_rejections": self.episodes_with_rejections,
            "by_opcode": Value::Object(by_op),
            "by_error_code": Value::Object(by_err),
            "by_opcode_and_error_code": cells,
        })
    }
}

/// Signed delta of wire rejections between baseline and candidate by `(opcode, error_code)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireRejectionDelta {
    pub opcode: RejectedHopOpcode,
    pub error_code: String,
    pub baseline_count: u64,
    pub candidate_count: u64,
    pub delta: i64,
}

impl WireRejectionDelta {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "opcode": self.opcode.as_str(),
            "error_code": self.error_code,
            "baseline_count": self.baseline_count,
            "candidate_count": self.candidate_count,
            "delta": self.delta,
        })
    }
}

/// Arm-level entropy / duplicate-candidate collapse detector summary (`AGENTS.md §7.2`).
#[derive(Clone, Debug, PartialEq)]
pub struct EntropyCollapseSummary {
    pub min_distinctness_bp: u64,
    pub min_distinctness_rate: f64,
    pub multi_round_episode_count: usize,
    pub total_multi_round_candidates: u64,
    pub unique_multi_round_candidates: u64,
    pub duplicate_multi_round_candidates: u64,
    pub unhashed_candidate_hops: u64,
    pub aggregate_distinctness_rate: f64,
    pub patcher_total_multi_round_candidates: u64,
    pub patcher_unique_multi_round_candidates: u64,
    pub patcher_distinctness_rate: f64,
    pub scout_total_multi_round_candidates: u64,
    pub scout_unique_multi_round_candidates: u64,
    pub scout_distinctness_rate: f64,
    pub collapsed_episode_count: usize,
    pub collapsed_task_ids: Vec<String>,
    pub collapse_detected: bool,
}

impl EntropyCollapseSummary {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "min_distinctness_bp": self.min_distinctness_bp,
            "min_distinctness_rate": self.min_distinctness_rate,
            "multi_round_episode_count": self.multi_round_episode_count,
            "total_multi_round_candidates": self.total_multi_round_candidates,
            "unique_multi_round_candidates": self.unique_multi_round_candidates,
            "duplicate_multi_round_candidates": self.duplicate_multi_round_candidates,
            "unhashed_candidate_hops": self.unhashed_candidate_hops,
            "aggregate_distinctness_rate": self.aggregate_distinctness_rate,
            "patcher_total_multi_round_candidates": self.patcher_total_multi_round_candidates,
            "patcher_unique_multi_round_candidates": self.patcher_unique_multi_round_candidates,
            "patcher_distinctness_rate": self.patcher_distinctness_rate,
            "scout_total_multi_round_candidates": self.scout_total_multi_round_candidates,
            "scout_unique_multi_round_candidates": self.scout_unique_multi_round_candidates,
            "scout_distinctness_rate": self.scout_distinctness_rate,
            "collapsed_episode_count": self.collapsed_episode_count,
            "collapsed_task_ids": self.collapsed_task_ids,
            "collapse_detected": self.collapse_detected,
        })
    }
}

/// Arm-level public-smoke-skip & 0-patch episode detector summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicSmokeSkipSummary {
    pub zero_patch_episode_count: usize,
    pub zero_patch_task_ids: Vec<String>,
    pub public_smoke_skip_count: usize,
    pub public_smoke_skip_task_ids: Vec<String>,
    pub public_smoke_skip_hidden_fail_count: usize,
    pub public_smoke_skip_hidden_fail_task_ids: Vec<String>,
    pub skip_detected: bool,
    pub zero_patch_detected: bool,
}

impl PublicSmokeSkipSummary {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "zero_patch_episode_count": self.zero_patch_episode_count,
            "zero_patch_task_ids": self.zero_patch_task_ids,
            "public_smoke_skip_count": self.public_smoke_skip_count,
            "public_smoke_skip_task_ids": self.public_smoke_skip_task_ids,
            "public_smoke_skip_hidden_fail_count": self.public_smoke_skip_hidden_fail_count,
            "public_smoke_skip_hidden_fail_task_ids": self.public_smoke_skip_hidden_fail_task_ids,
            "skip_detected": self.skip_detected,
            "zero_patch_detected": self.zero_patch_detected,
        })
    }
}

/// Complete aggregate summary for one arm (`baseline` or `candidate`).
#[derive(Clone, Debug, PartialEq)]
pub struct ArmSummary {
    pub label: String,
    pub total_episodes: usize,
    pub valid_trace_count: usize,
    pub invalid_trace_count: usize,
    pub invalid_task_ids: Vec<String>,
    pub verified_pass_count: usize,
    pub pass_rate: f64,
    pub public_pass_count: usize,
    pub hidden_pass_count: usize,
    pub total_hops: u64,
    pub accepted_hops: u64,
    pub rejected_hops: u64,
    pub total_accepted_patch_hints: u64,
    pub wire_rejections: WireRejectionSummary,
    pub entropy_collapse: EntropyCollapseSummary,
    pub public_smoke_skip: PublicSmokeSkipSummary,
    pub root_cause_counts: BTreeMap<RootCauseCategory, usize>,
    pub episodes: Vec<EpisodeAnalysis>,
}

impl ArmSummary {
    #[must_use]
    pub fn to_json(&self) -> Value {
        let episodes: Vec<Value> = self.episodes.iter().map(EpisodeAnalysis::to_json).collect();
        json!({
            "label": self.label,
            "total_episodes": self.total_episodes,
            "valid_trace_count": self.valid_trace_count,
            "invalid_trace_count": self.invalid_trace_count,
            "invalid_task_ids": self.invalid_task_ids,
            "verified_pass_count": self.verified_pass_count,
            "pass_rate": self.pass_rate,
            "public_pass_count": self.public_pass_count,
            "hidden_pass_count": self.hidden_pass_count,
            "total_hops": self.total_hops,
            "accepted_hops": self.accepted_hops,
            "rejected_hops": self.rejected_hops,
            "total_accepted_patch_hints": self.total_accepted_patch_hints,
            "wire_rejections": self.wire_rejections.to_json(),
            "entropy_collapse": self.entropy_collapse.to_json(),
            "public_smoke_skip": self.public_smoke_skip.to_json(),
            "root_cause_counts": root_cause_map_to_json(&self.root_cause_counts),
            "episodes": episodes,
        })
    }
}

/// Per-task paired diff entry for a task present in both baseline and candidate.
#[derive(Clone, Debug, PartialEq)]
pub struct PairedEpisodeDiff {
    pub task_id: String,
    pub transition: PairedTransition,
    pub baseline_verdict: EpisodeVerdict,
    pub candidate_verdict: EpisodeVerdict,
    pub baseline_root_cause: RootCauseCategory,
    pub candidate_root_cause: RootCauseCategory,
    pub baseline_anomaly_flags: Vec<AnomalyFlag>,
    pub candidate_anomaly_flags: Vec<AnomalyFlag>,
    pub rejected_hops_delta: i64,
    pub patch_hints_delta: i64,
    pub baseline_distinctness_rate: f64,
    pub candidate_distinctness_rate: f64,
}

impl PairedEpisodeDiff {
    #[must_use]
    pub fn to_json(&self) -> Value {
        let base_flags: Vec<&'static str> = self
            .baseline_anomaly_flags
            .iter()
            .map(|f| f.as_code())
            .collect();
        let cand_flags: Vec<&'static str> = self
            .candidate_anomaly_flags
            .iter()
            .map(|f| f.as_code())
            .collect();
        json!({
            "task_id": self.task_id,
            "transition": self.transition.as_str(),
            "baseline_verdict": self.baseline_verdict.as_str(),
            "candidate_verdict": self.candidate_verdict.as_str(),
            "baseline_root_cause": self.baseline_root_cause.as_str(),
            "candidate_root_cause": self.candidate_root_cause.as_str(),
            "baseline_anomaly_flags": base_flags,
            "candidate_anomaly_flags": cand_flags,
            "rejected_hops_delta": self.rejected_hops_delta,
            "patch_hints_delta": self.patch_hints_delta,
            "baseline_distinctness_rate": self.baseline_distinctness_rate,
            "candidate_distinctness_rate": self.candidate_distinctness_rate,
        })
    }
}

/// Paired McNemar contingency counts and exact one-sided p-value over shared tasks.
#[derive(Clone, Debug, PartialEq)]
pub struct PairedStats {
    pub paired_count: usize,
    pub baseline_only_task_ids: Vec<String>,
    pub candidate_only_task_ids: Vec<String>,
    pub n11_both_pass: u64,
    pub n10_candidate_gains: u64,
    pub n01_candidate_regressions: u64,
    pub n00_both_fail: u64,
    pub net_gain: i64,
    pub baseline_pass_count: u64,
    pub candidate_pass_count: u64,
    pub baseline_pass_rate: f64,
    pub candidate_pass_rate: f64,
    pub exact_mcnemar_p_one_sided: f64,
    pub outcome_classification: DiffOutcomeClassification,
    pub gain_task_ids: Vec<String>,
    pub regression_task_ids: Vec<String>,
}

impl PairedStats {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "paired_count": self.paired_count,
            "baseline_only_task_ids": self.baseline_only_task_ids,
            "candidate_only_task_ids": self.candidate_only_task_ids,
            "n11_both_pass": self.n11_both_pass,
            "n10_candidate_gains": self.n10_candidate_gains,
            "n01_candidate_regressions": self.n01_candidate_regressions,
            "n00_both_fail": self.n00_both_fail,
            "net_gain": self.net_gain,
            "baseline_pass_count": self.baseline_pass_count,
            "candidate_pass_count": self.candidate_pass_count,
            "baseline_pass_rate": self.baseline_pass_rate,
            "candidate_pass_rate": self.candidate_pass_rate,
            "exact_mcnemar_p_one_sided": self.exact_mcnemar_p_one_sided,
            "outcome_classification": self.outcome_classification.as_str(),
            "gain_task_ids": self.gain_task_ids,
            "regression_task_ids": self.regression_task_ids,
        })
    }
}

/// Complete deterministic report produced by [`diff_episode_sets`].
#[derive(Clone, Debug, PartialEq)]
pub struct Nwsp1EpisodeDiffReport {
    pub clean: bool,
    pub primary_issue: Option<&'static str>,
    pub alert_codes: Vec<&'static str>,
    pub baseline_alert_codes: Vec<&'static str>,
    pub min_distinctness_bp: u64,
    pub paired: PairedStats,
    pub baseline: ArmSummary,
    pub candidate: ArmSummary,
    pub wire_rejection_deltas: Vec<WireRejectionDelta>,
    pub regression_root_causes: BTreeMap<RootCauseCategory, usize>,
    pub gain_resolved_baseline_causes: BTreeMap<RootCauseCategory, usize>,
    pub paired_episodes: Vec<PairedEpisodeDiff>,
}

impl Nwsp1EpisodeDiffReport {
    #[must_use]
    pub fn to_json(&self) -> Value {
        let deltas: Vec<Value> = self
            .wire_rejection_deltas
            .iter()
            .map(WireRejectionDelta::to_json)
            .collect();
        let paired_eps: Vec<Value> = self
            .paired_episodes
            .iter()
            .map(PairedEpisodeDiff::to_json)
            .collect();
        json!({
            "schema": NWSP1_EPISODE_DIFF_REPORT_SCHEMA_V1,
            "clean": self.clean,
            "primary_issue": self.primary_issue,
            "alert_codes": self.alert_codes,
            "baseline_alert_codes": self.baseline_alert_codes,
            "min_distinctness_bp": self.min_distinctness_bp,
            "paired": self.paired.to_json(),
            "baseline": self.baseline.to_json(),
            "candidate": self.candidate.to_json(),
            "wire_rejection_deltas": deltas,
            "regression_root_causes": root_cause_map_to_json(&self.regression_root_causes),
            "gain_resolved_baseline_causes": root_cause_map_to_json(&self.gain_resolved_baseline_causes),
            "paired_episodes": paired_eps,
        })
    }

    #[must_use]
    pub fn render_summary_md(&self) -> String {
        let mut out = String::new();
        out.push_str("# NWSP-1 Multi-Round Swarm Episode Diff Report\n\n");
        out.push_str(&format!(
            "- Comparison: `{}` (baseline) vs `{}` (candidate)\n",
            self.baseline.label, self.candidate.label
        ));
        out.push_str(&format!(
            "- Verdict: `{}` (`outcome = {}`)\n",
            if self.clean { "clean" } else { "flagged" },
            self.paired.outcome_classification.as_str()
        ));
        if let Some(issue) = self.primary_issue {
            out.push_str(&format!("- Primary Alert: `{issue}`\n"));
        }
        out.push_str(&format!(
            "- Paired Tasks: `{}` (`n11 = {}`, `n10 gains = {}`, `n01 regressions = {}`, `n00 = {}`, `net_gain = {:+}`, `exact_mcnemar_p1 = {:.6}`)\n",
            self.paired.paired_count,
            self.paired.n11_both_pass,
            self.paired.n10_candidate_gains,
            self.paired.n01_candidate_regressions,
            self.paired.n00_both_fail,
            self.paired.net_gain,
            self.paired.exact_mcnemar_p_one_sided,
        ));
        out.push_str(&format!(
            "- Candidate Multi-Round Distinctness: `{:.2}%` (`{}/{}` unique, threshold `>= {:.2}%`, collapsed episodes = `{}`)\n",
            self.candidate.entropy_collapse.aggregate_distinctness_rate * 100.0,
            self.candidate.entropy_collapse.unique_multi_round_candidates,
            self.candidate.entropy_collapse.total_multi_round_candidates,
            self.candidate.entropy_collapse.min_distinctness_rate * 100.0,
            self.candidate.entropy_collapse.collapsed_episode_count,
        ));
        out.push_str(&format!(
            "- Candidate Public-Smoke Skips / 0-Patch Episodes: `{} skips` (`{} hidden-fail`), `{} zero-patch`\n",
            self.candidate.public_smoke_skip.public_smoke_skip_count,
            self.candidate
                .public_smoke_skip
                .public_smoke_skip_hidden_fail_count,
            self.candidate.public_smoke_skip.zero_patch_episode_count,
        ));
        out.push_str(&format!(
            "- Wire Rejections: baseline `{}`, candidate `{}`\n",
            self.baseline.wire_rejections.total_rejected_hops,
            self.candidate.wire_rejections.total_rejected_hops,
        ));

        if !self.regression_root_causes.is_empty() {
            out.push_str("\n## Regression Root Causes (`n01`)\n\n");
            for (cause, count) in &self.regression_root_causes {
                out.push_str(&format!("- `{}`: {}\n", cause.as_str(), count));
            }
        }
        if !self.wire_rejection_deltas.is_empty() {
            out.push_str("\n## Wire-Rejection Breakdown (Opcode / Error Code)\n\n");
            out.push_str("| Opcode | Error Code | Baseline | Candidate | Delta |\n");
            out.push_str("| --- | --- | ---: | ---: | ---: |\n");
            for cell in &self.wire_rejection_deltas {
                out.push_str(&format!(
                    "| `{}` | `{}` | {} | {} | {:+} |\n",
                    cell.opcode.as_str(),
                    cell.error_code,
                    cell.baseline_count,
                    cell.candidate_count,
                    cell.delta,
                ));
            }
        }
        out
    }
}

/// Parses a bounded `trace-lab.nwsp1-episode-set.v1` JSON document into an [`Nwsp1EpisodeSet`].
///
/// Rejects oversized payloads, malformed JSON, duplicate keys, `/home/` path leaks,
/// unknown fields, excessive episode counts, and duplicate `task_id` entries.
pub fn parse_episode_set(bytes: &[u8]) -> Result<Nwsp1EpisodeSet> {
    if bytes.len() > NWSP1_EPISODE_SET_MAX_BYTES {
        return Err("input-too-large");
    }
    validate_json_strict(bytes, true)?;
    let root_val: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    let root = require_object(&root_val)?;
    reject_unknown_keys(root, &["schema", "label", "episodes"])?;

    let schema = require_str(root, "schema")?;
    if schema != NWSP1_EPISODE_SET_SCHEMA_V1 {
        return Err("unsupported-schema");
    }
    let label = require_str(root, "label")?;
    let episodes_arr = require_array(root, "episodes")?;
    if episodes_arr.len() > MAX_EPISODES_PER_SET {
        return Err("episode-count-exceeds-bound");
    }

    let mut episodes = Vec::with_capacity(episodes_arr.len());
    let mut seen_task_ids = BTreeSet::new();
    for item in episodes_arr {
        let trace = parse_trace_value(item)?;
        if !seen_task_ids.insert(trace.task_id.clone()) {
            return Err("duplicate-task-id");
        }
        episodes.push(trace);
    }

    Ok(Nwsp1EpisodeSet { label, episodes })
}

/// Computes deterministic multi-round episode diff and automated root-cause attribution.
#[must_use]
pub fn diff_episode_sets(
    baseline: &Nwsp1EpisodeSet,
    candidate: &Nwsp1EpisodeSet,
    options: DiffOptions,
) -> Nwsp1EpisodeDiffReport {
    let base_summary = analyze_arm(baseline, options);
    let cand_summary = analyze_arm(candidate, options);

    let base_by_task: BTreeMap<&str, &EpisodeAnalysis> = base_summary
        .episodes
        .iter()
        .map(|ep| (ep.task_id.as_str(), ep))
        .collect();
    let cand_by_task: BTreeMap<&str, &EpisodeAnalysis> = cand_summary
        .episodes
        .iter()
        .map(|ep| (ep.task_id.as_str(), ep))
        .collect();

    let mut all_task_ids = BTreeSet::new();
    for k in base_by_task.keys() {
        all_task_ids.insert(*k);
    }
    for k in cand_by_task.keys() {
        all_task_ids.insert(*k);
    }

    let mut baseline_only_task_ids = Vec::new();
    let mut candidate_only_task_ids = Vec::new();
    let mut paired_episodes = Vec::new();
    let mut gain_task_ids = Vec::new();
    let mut regression_task_ids = Vec::new();
    let mut regression_root_causes: BTreeMap<RootCauseCategory, usize> = BTreeMap::new();
    let mut gain_resolved_baseline_causes: BTreeMap<RootCauseCategory, usize> = BTreeMap::new();

    let mut n11 = 0u64;
    let mut n10 = 0u64;
    let mut n01 = 0u64;
    let mut n00 = 0u64;

    for task_id in all_task_ids {
        match (base_by_task.get(task_id), cand_by_task.get(task_id)) {
            (Some(b), Some(c)) => {
                let transition =
                    PairedTransition::classify(b.verdict.is_pass(), c.verdict.is_pass());
                match transition {
                    PairedTransition::BothPass => n11 = n11.saturating_add(1),
                    PairedTransition::CandidateGain => {
                        n10 = n10.saturating_add(1);
                        gain_task_ids.push(task_id.to_owned());
                        *gain_resolved_baseline_causes
                            .entry(b.primary_root_cause)
                            .or_insert(0) += 1;
                    }
                    PairedTransition::CandidateRegression => {
                        n01 = n01.saturating_add(1);
                        regression_task_ids.push(task_id.to_owned());
                        *regression_root_causes
                            .entry(c.primary_root_cause)
                            .or_insert(0) += 1;
                    }
                    PairedTransition::BothFail => n00 = n00.saturating_add(1),
                }

                let rejected_hops_delta = saturating_usize_diff(c.rejected_hops, b.rejected_hops);
                let patch_hints_delta =
                    saturating_u64_diff(c.accepted_patch_hint_hops, b.accepted_patch_hint_hops);

                paired_episodes.push(PairedEpisodeDiff {
                    task_id: task_id.to_owned(),
                    transition,
                    baseline_verdict: b.verdict,
                    candidate_verdict: c.verdict,
                    baseline_root_cause: b.primary_root_cause,
                    candidate_root_cause: c.primary_root_cause,
                    baseline_anomaly_flags: b.anomaly_flags.clone(),
                    candidate_anomaly_flags: c.anomaly_flags.clone(),
                    rejected_hops_delta,
                    patch_hints_delta,
                    baseline_distinctness_rate: b.multi_round_distinctness_rate,
                    candidate_distinctness_rate: c.multi_round_distinctness_rate,
                });
            }
            (Some(_), None) => baseline_only_task_ids.push(task_id.to_owned()),
            (None, Some(_)) => candidate_only_task_ids.push(task_id.to_owned()),
            (None, None) => {}
        }
    }

    let paired_count = paired_episodes.len();
    let baseline_pass_count = n11.saturating_add(n01);
    let candidate_pass_count = n11.saturating_add(n10);
    let net_gain = saturating_u64_diff(n10, n01);
    let paired_u64 = u64::try_from(paired_count).unwrap_or(u64::MAX);
    let baseline_pass_rate = ratio_round4(baseline_pass_count, paired_u64);
    let candidate_pass_rate = ratio_round4(candidate_pass_count, paired_u64);
    let exact_mcnemar_p_one_sided = exact_mcnemar_one_sided(n10, n01);
    let outcome_classification = if paired_count == 0 {
        DiffOutcomeClassification::NoPairedEpisodes
    } else if n10 > n01 {
        DiffOutcomeClassification::Improved
    } else if n01 > n10 {
        DiffOutcomeClassification::Regressed
    } else {
        DiffOutcomeClassification::Flat
    };

    let paired = PairedStats {
        paired_count,
        baseline_only_task_ids,
        candidate_only_task_ids,
        n11_both_pass: n11,
        n10_candidate_gains: n10,
        n01_candidate_regressions: n01,
        n00_both_fail: n00,
        net_gain,
        baseline_pass_count,
        candidate_pass_count,
        baseline_pass_rate,
        candidate_pass_rate,
        exact_mcnemar_p_one_sided,
        outcome_classification,
        gain_task_ids,
        regression_task_ids,
    };

    let wire_rejection_deltas =
        compute_wire_rejection_deltas(&base_summary.wire_rejections, &cand_summary.wire_rejections);

    let mut alert_codes: Vec<&'static str> = Vec::new();
    if baseline.episodes.is_empty() || candidate.episodes.is_empty() {
        alert_codes.push(DiffAlertCode::EmptyEpisodeSet.as_str());
    }
    if base_summary.invalid_trace_count > 0 {
        alert_codes.push(DiffAlertCode::BaselineTraceInvalid.as_str());
    }
    if cand_summary.invalid_trace_count > 0 {
        alert_codes.push(DiffAlertCode::CandidateTraceInvalid.as_str());
    }
    if cand_summary.entropy_collapse.collapse_detected {
        alert_codes.push(DiffAlertCode::CandidateEntropyCollapse.as_str());
    }
    if cand_summary.public_smoke_skip.skip_detected {
        alert_codes.push(DiffAlertCode::CandidatePublicSmokeSkip.as_str());
    }
    if cand_summary.public_smoke_skip.zero_patch_detected {
        alert_codes.push(DiffAlertCode::CandidateZeroPatchEpisodes.as_str());
    }

    // Surface baseline detector alerts separately for diagnostic provenance without
    // penalizing a candidate that fixed historical baseline bugs.
    let mut baseline_alert_codes: Vec<&'static str> = Vec::new();
    if base_summary.invalid_trace_count > 0 {
        baseline_alert_codes.push(E_DIFF_TRACE_VALIDATION_FAILED);
    }
    if base_summary.entropy_collapse.collapse_detected {
        baseline_alert_codes.push(E_DIFF_ENTROPY_COLLAPSE);
    }
    if base_summary.public_smoke_skip.skip_detected {
        baseline_alert_codes.push(E_DIFF_PUBLIC_SMOKE_SKIP);
    }
    if base_summary.public_smoke_skip.zero_patch_detected {
        baseline_alert_codes.push(E_DIFF_ZERO_PATCH_EPISODE);
    }

    let primary_issue = alert_codes.first().copied();
    let clean = alert_codes.is_empty();

    Nwsp1EpisodeDiffReport {
        clean,
        primary_issue,
        alert_codes,
        baseline_alert_codes,
        min_distinctness_bp: options.min_distinctness_bp.as_bp(),
        paired,
        baseline: base_summary,
        candidate: cand_summary,
        wire_rejection_deltas,
        regression_root_causes,
        gain_resolved_baseline_causes,
        paired_episodes,
    }
}

/// Exact one-sided paired McNemar binomial p-value for `H1: n10 > n01`.
///
/// Computes `P(Binomial(n10 + n01, 0.5) >= n10)` deterministically using exact `u128`
/// integer combinatorics for `n <= 62` and overflow-free log-factorial summation for `n > 62`.
#[must_use]
pub fn exact_mcnemar_one_sided(n10: u64, n01: u64) -> f64 {
    let Some(n) = n10.checked_add(n01) else {
        return 0.0;
    };
    if n == 0 {
        return 1.0;
    }
    if n10 == 0 {
        return 1.0;
    }
    if n <= 62 {
        let mut tail_num: u128 = 0;
        let mut comb: u128 = 1;
        for k in 0..=n {
            if k >= n10 {
                tail_num = tail_num.saturating_add(comb);
            }
            if k < n {
                let next_k = u128::from(k + 1);
                comb = comb.saturating_mul(u128::from(n - k)) / next_k;
            }
        }
        let denom = 1u128 << n;
        let raw = (tail_num as f64) / (denom as f64);
        return round_f64_9(raw.clamp(0.0, 1.0));
    }

    // Overflow-free log-factorial accumulation for larger discordant counts.
    let n_usize = usize::try_from(n).unwrap_or(MAX_EPISODES_PER_SET);
    let mut ln_fact = Vec::with_capacity(n_usize.saturating_add(1));
    ln_fact.push(0.0_f64);
    for i in 1..=n_usize {
        let prev = ln_fact[i - 1];
        ln_fact.push(prev + (i as f64).ln());
    }
    let n_ln2 = (n as f64) * std::f64::consts::LN_2;
    let start = usize::try_from(n10).unwrap_or(n_usize);
    let mut prob = 0.0_f64;
    for k in start..=n_usize {
        let log_p = ln_fact[n_usize] - ln_fact[k] - ln_fact[n_usize - k] - n_ln2;
        prob += log_p.exp();
    }
    round_f64_9(prob.clamp(0.0, 1.0))
}

fn analyze_arm(set: &Nwsp1EpisodeSet, options: DiffOptions) -> ArmSummary {
    let mut sorted_traces: Vec<&Nwsp1Trace> = set.episodes.iter().collect();
    sorted_traces.sort_by(|a, b| a.task_id.cmp(&b.task_id));

    let mut episodes = Vec::with_capacity(sorted_traces.len());
    let mut valid_trace_count = 0usize;
    let mut invalid_trace_count = 0usize;
    let mut invalid_task_ids = Vec::new();
    let mut verified_pass_count = 0usize;
    let mut public_pass_count = 0usize;
    let mut hidden_pass_count = 0usize;
    let mut total_hops = 0u64;
    let mut accepted_hops = 0u64;
    let mut rejected_hops = 0u64;
    let mut total_accepted_patch_hints = 0u64;
    let mut root_cause_counts: BTreeMap<RootCauseCategory, usize> = BTreeMap::new();

    // Wire-rejection accumulators
    let mut episodes_with_rejections = 0usize;
    let mut rej_by_opcode: BTreeMap<RejectedHopOpcode, u64> = BTreeMap::new();
    let mut rej_by_error_code: BTreeMap<String, u64> = BTreeMap::new();
    let mut rej_cells: BTreeMap<(RejectedHopOpcode, String, AgentRole), (u64, BTreeSet<String>)> =
        BTreeMap::new();

    // Entropy / distinctness accumulators
    let mut multi_round_episode_count = 0usize;
    let mut total_multi_round_candidates = 0u64;
    let mut unique_multi_round_candidates = 0u64;
    let mut unhashed_candidate_hops = 0u64;
    let mut patcher_total_mr = 0u64;
    let mut patcher_unique_mr = 0u64;
    let mut scout_total_mr = 0u64;
    let mut scout_unique_mr = 0u64;
    let mut collapsed_task_ids = Vec::new();

    // Public-smoke-skip / 0-patch accumulators
    let mut zero_patch_task_ids = Vec::new();
    let mut public_smoke_skip_task_ids = Vec::new();
    let mut public_smoke_skip_hidden_fail_task_ids = Vec::new();

    for trace in sorted_traces {
        let report = validate_with_options(trace, options.validation);
        let analysis = analyze_episode(trace, &report, options.min_distinctness_bp);

        if analysis.trace_valid {
            valid_trace_count += 1;
        } else {
            invalid_trace_count += 1;
            invalid_task_ids.push(analysis.task_id.clone());
        }
        if analysis.verdict.is_pass() {
            verified_pass_count += 1;
        }
        if analysis.public_passed {
            public_pass_count += 1;
        }
        if analysis.hidden_passed {
            hidden_pass_count += 1;
        }
        total_hops = total_hops.saturating_add(u64::try_from(analysis.total_hops).unwrap_or(0));
        accepted_hops =
            accepted_hops.saturating_add(u64::try_from(analysis.accepted_hops).unwrap_or(0));
        rejected_hops =
            rejected_hops.saturating_add(u64::try_from(analysis.rejected_hops).unwrap_or(0));
        total_accepted_patch_hints =
            total_accepted_patch_hints.saturating_add(analysis.accepted_patch_hint_hops);
        *root_cause_counts
            .entry(analysis.primary_root_cause)
            .or_insert(0) += 1;

        if analysis.rejected_hops > 0 {
            episodes_with_rejections += 1;
            for hop in &trace.hops {
                if !hop.accepted {
                    let opcode = RejectedHopOpcode::from_hop(hop.expected_op, hop.op);
                    let err_code = hop
                        .error_code
                        .as_deref()
                        .unwrap_or(E_TRACE_REJECTED_HOP_MISSING_ERROR)
                        .to_owned();
                    *rej_by_opcode.entry(opcode).or_insert(0) += 1;
                    *rej_by_error_code.entry(err_code.clone()).or_insert(0) += 1;
                    let entry = rej_cells
                        .entry((opcode, err_code, hop.sender_role))
                        .or_insert_with(|| (0, BTreeSet::new()));
                    entry.0 = entry.0.saturating_add(1);
                    entry.1.insert(trace.task_id.clone());
                }
            }
        }

        if analysis.multi_round_candidate_total >= 2 {
            multi_round_episode_count += 1;
            total_multi_round_candidates =
                total_multi_round_candidates.saturating_add(analysis.multi_round_candidate_total);
            unique_multi_round_candidates =
                unique_multi_round_candidates.saturating_add(analysis.multi_round_candidate_unique);
        }
        unhashed_candidate_hops = unhashed_candidate_hops
            .saturating_add(analysis.patcher_stats.unhashed_candidates)
            .saturating_add(analysis.scout_stats.unhashed_candidates);

        if analysis.patcher_stats.hashed_candidates >= 2 {
            patcher_total_mr =
                patcher_total_mr.saturating_add(analysis.patcher_stats.hashed_candidates);
            patcher_unique_mr =
                patcher_unique_mr.saturating_add(analysis.patcher_stats.unique_hashes);
        }
        if analysis.scout_stats.hashed_candidates >= 2 {
            scout_total_mr = scout_total_mr.saturating_add(analysis.scout_stats.hashed_candidates);
            scout_unique_mr = scout_unique_mr.saturating_add(analysis.scout_stats.unique_hashes);
        }
        if analysis.entropy_collapsed {
            collapsed_task_ids.push(analysis.task_id.clone());
        }

        if analysis.is_zero_patch {
            zero_patch_task_ids.push(analysis.task_id.clone());
        }
        if analysis.is_public_smoke_skip {
            public_smoke_skip_task_ids.push(analysis.task_id.clone());
        }
        if analysis.is_public_smoke_skip_hidden_fail {
            public_smoke_skip_hidden_fail_task_ids.push(analysis.task_id.clone());
        }

        episodes.push(analysis);
    }

    let by_opcode_and_error_code: Vec<WireRejectionCell> = rej_cells
        .into_iter()
        .map(
            |((opcode, error_code, sender_role), (hop_count, task_set))| WireRejectionCell {
                opcode,
                error_code,
                sender_role,
                hop_count,
                episode_count: task_set.len(),
            },
        )
        .collect();

    let wire_rejections = WireRejectionSummary {
        total_rejected_hops: rejected_hops,
        episodes_with_rejections,
        by_opcode: rej_by_opcode,
        by_error_code: rej_by_error_code,
        by_opcode_and_error_code,
    };

    let duplicate_multi_round_candidates =
        total_multi_round_candidates.saturating_sub(unique_multi_round_candidates);
    let aggregate_distinctness_rate = if total_multi_round_candidates == 0 {
        1.0
    } else {
        ratio_round4(unique_multi_round_candidates, total_multi_round_candidates)
    };
    let patcher_distinctness_rate = if patcher_total_mr == 0 {
        1.0
    } else {
        ratio_round4(patcher_unique_mr, patcher_total_mr)
    };
    let scout_distinctness_rate = if scout_total_mr == 0 {
        1.0
    } else {
        ratio_round4(scout_unique_mr, scout_total_mr)
    };
    let aggregate_collapsed = options
        .min_distinctness_bp
        .is_collapsed(unique_multi_round_candidates, total_multi_round_candidates);
    let collapse_detected = !collapsed_task_ids.is_empty() || aggregate_collapsed;

    let entropy_collapse = EntropyCollapseSummary {
        min_distinctness_bp: options.min_distinctness_bp.as_bp(),
        min_distinctness_rate: options.min_distinctness_bp.as_rate(),
        multi_round_episode_count,
        total_multi_round_candidates,
        unique_multi_round_candidates,
        duplicate_multi_round_candidates,
        unhashed_candidate_hops,
        aggregate_distinctness_rate,
        patcher_total_multi_round_candidates: patcher_total_mr,
        patcher_unique_multi_round_candidates: patcher_unique_mr,
        patcher_distinctness_rate,
        scout_total_multi_round_candidates: scout_total_mr,
        scout_unique_multi_round_candidates: scout_unique_mr,
        scout_distinctness_rate,
        collapsed_episode_count: collapsed_task_ids.len(),
        collapsed_task_ids,
        collapse_detected,
    };

    let public_smoke_skip = PublicSmokeSkipSummary {
        zero_patch_episode_count: zero_patch_task_ids.len(),
        zero_patch_detected: !zero_patch_task_ids.is_empty(),
        zero_patch_task_ids,
        public_smoke_skip_count: public_smoke_skip_task_ids.len(),
        skip_detected: !public_smoke_skip_task_ids.is_empty(),
        public_smoke_skip_task_ids,
        public_smoke_skip_hidden_fail_count: public_smoke_skip_hidden_fail_task_ids.len(),
        public_smoke_skip_hidden_fail_task_ids,
    };

    let total_episodes = episodes.len();
    let pass_rate = ratio_round4(
        u64::try_from(verified_pass_count).unwrap_or(0),
        u64::try_from(total_episodes).unwrap_or(0),
    );

    ArmSummary {
        label: set.label.clone(),
        total_episodes,
        valid_trace_count,
        invalid_trace_count,
        invalid_task_ids,
        verified_pass_count,
        pass_rate,
        public_pass_count,
        hidden_pass_count,
        total_hops,
        accepted_hops,
        rejected_hops,
        total_accepted_patch_hints,
        wire_rejections,
        entropy_collapse,
        public_smoke_skip,
        root_cause_counts,
        episodes,
    }
}

fn analyze_episode(
    trace: &Nwsp1Trace,
    report: &Nwsp1ValidationReport,
    min_distinctness_bp: DistinctnessThresholdBp,
) -> EpisodeAnalysis {
    let mut max_round_index = 0u64;
    let mut patcher_accepted = 0u64;
    let mut patcher_unhashed = 0u64;
    let mut patcher_hashes: BTreeSet<&str> = BTreeSet::new();

    let mut scout_accepted = 0u64;
    let mut scout_unhashed = 0u64;
    let mut scout_hashes: BTreeSet<&str> = BTreeSet::new();

    let mut saw_passing_public_verify = false;

    for hop in &trace.hops {
        max_round_index = max_round_index.max(hop.round_index);
        if !hop.accepted {
            continue;
        }
        if let Some(op) = hop.op {
            match op {
                Opcode::PatchHint => match hop.sender_role {
                    AgentRole::Patcher => {
                        patcher_accepted = patcher_accepted.saturating_add(1);
                        match hop.frame_sha256.as_deref() {
                            Some(sha) => {
                                patcher_hashes.insert(sha);
                            }
                            None => patcher_unhashed = patcher_unhashed.saturating_add(1),
                        }
                    }
                    AgentRole::Scout => {
                        scout_accepted = scout_accepted.saturating_add(1);
                        match hop.frame_sha256.as_deref() {
                            Some(sha) => {
                                scout_hashes.insert(sha);
                            }
                            None => scout_unhashed = scout_unhashed.saturating_add(1),
                        }
                    }
                    AgentRole::Verifier | AgentRole::WeightEditor | AgentRole::Coordinator => {}
                },
                Opcode::VerifyHash => {
                    if hop.verify_passed == Some(true) {
                        saw_passing_public_verify = true;
                    }
                }
                Opcode::Claim
                | Opcode::Diag
                | Opcode::Counterexample
                | Opcode::EditProposal
                | Opcode::Verdict => {}
            }
        }
    }

    let patcher_hashed = patcher_accepted.saturating_sub(patcher_unhashed);
    let patcher_unique = u64::try_from(patcher_hashes.len()).unwrap_or(0);
    let patcher_stats = RoleCandidateStats {
        accepted_patch_hints: patcher_accepted,
        hashed_candidates: patcher_hashed,
        unique_hashes: patcher_unique,
        unhashed_candidates: patcher_unhashed,
        collapsed: min_distinctness_bp.is_collapsed(patcher_unique, patcher_hashed),
    };

    let scout_hashed = scout_accepted.saturating_sub(scout_unhashed);
    let scout_unique = u64::try_from(scout_hashes.len()).unwrap_or(0);
    let scout_stats = RoleCandidateStats {
        accepted_patch_hints: scout_accepted,
        hashed_candidates: scout_hashed,
        unique_hashes: scout_unique,
        unhashed_candidates: scout_unhashed,
        collapsed: min_distinctness_bp.is_collapsed(scout_unique, scout_hashed),
    };

    let mut multi_round_candidate_total = 0u64;
    let mut multi_round_candidate_unique = 0u64;
    if patcher_stats.hashed_candidates >= 2 {
        multi_round_candidate_total =
            multi_round_candidate_total.saturating_add(patcher_stats.hashed_candidates);
        multi_round_candidate_unique =
            multi_round_candidate_unique.saturating_add(patcher_stats.unique_hashes);
    }
    if scout_stats.hashed_candidates >= 2 {
        multi_round_candidate_total =
            multi_round_candidate_total.saturating_add(scout_stats.hashed_candidates);
        multi_round_candidate_unique =
            multi_round_candidate_unique.saturating_add(scout_stats.unique_hashes);
    }
    let multi_round_distinctness_rate = if multi_round_candidate_total == 0 {
        1.0
    } else {
        ratio_round4(multi_round_candidate_unique, multi_round_candidate_total)
    };
    let entropy_collapsed = patcher_stats.collapsed || scout_stats.collapsed;

    let accepted_patch_hint_hops = patcher_accepted.saturating_add(scout_accepted);
    let is_zero_patch = accepted_patch_hint_hops == 0;
    let is_public_smoke_skip = is_zero_patch && (trace.public_passed || saw_passing_public_verify);
    let is_public_smoke_skip_hidden_fail = is_public_smoke_skip && !trace.hidden_passed;

    let verdict = if !report.valid {
        EpisodeVerdict::TraceInvalid
    } else {
        match trace.final_decision {
            Decision::Promote => {
                if trace.public_passed && trace.hidden_passed {
                    EpisodeVerdict::VerifiedPass
                } else {
                    EpisodeVerdict::TraceInvalid
                }
            }
            Decision::Reject => {
                if trace.public_passed && !trace.hidden_passed {
                    EpisodeVerdict::PublicOnlyPass
                } else {
                    EpisodeVerdict::RejectedClean
                }
            }
            Decision::Escalate => EpisodeVerdict::Escalated,
        }
    };

    let mut anomaly_flags = Vec::new();
    if !report.valid {
        anomaly_flags.push(AnomalyFlag::TraceValidationFailed);
    }
    if report.hidden_oracle_leaked {
        anomaly_flags.push(AnomalyFlag::HiddenOracleLeak);
    }
    if entropy_collapsed {
        anomaly_flags.push(AnomalyFlag::EntropyCollapseBelowThreshold);
    }
    if is_public_smoke_skip {
        anomaly_flags.push(AnomalyFlag::PublicSmokeSkip);
    }
    if is_zero_patch {
        anomaly_flags.push(AnomalyFlag::ZeroPatchEpisode);
    }
    if report.rejected_hops > 0 {
        anomaly_flags.push(AnomalyFlag::WireRejectionObserved);
    }

    let wire_aborted =
        trace.final_reason.contains("WIRE_REJECTED") || trace.final_reason.contains("WIRE_FAIL");
    let primary_root_cause = if !report.valid {
        RootCauseCategory::TraceInvariantViolation
    } else if verdict.is_pass() {
        RootCauseCategory::NoFailure
    } else if is_public_smoke_skip {
        RootCauseCategory::PublicSmokeSkip
    } else if wire_aborted {
        RootCauseCategory::WireFirewallRejection
    } else if is_zero_patch {
        RootCauseCategory::ZeroPatchAbort
    } else if entropy_collapsed {
        RootCauseCategory::EntropyCandidateCollapse
    } else if trace.public_passed && !trace.hidden_passed {
        RootCauseCategory::HiddenCheckFailure
    } else if report.rejected_hops > 0 && !trace.public_passed {
        RootCauseCategory::WireFirewallRejection
    } else if trace.final_decision == Decision::Escalate {
        RootCauseCategory::EscalatedUnresolved
    } else {
        RootCauseCategory::PublicRepairExhausted
    };

    EpisodeAnalysis {
        task_id: trace.task_id.clone(),
        trace_id: trace.trace_id.clone(),
        verdict,
        trace_valid: report.valid,
        validation_primary_issue: report.primary_issue,
        validation_error_codes: report.error_codes.clone(),
        public_passed: trace.public_passed,
        hidden_passed: trace.hidden_passed,
        final_decision: trace.final_decision,
        final_reason: trace.final_reason.clone(),
        total_hops: report.total_hops,
        accepted_hops: report.accepted_hops,
        rejected_hops: report.rejected_hops,
        max_round_index,
        accepted_patch_hint_hops,
        patcher_stats,
        scout_stats,
        multi_round_candidate_total,
        multi_round_candidate_unique,
        multi_round_distinctness_rate,
        entropy_collapsed,
        is_zero_patch,
        is_public_smoke_skip,
        is_public_smoke_skip_hidden_fail,
        primary_root_cause,
        anomaly_flags,
    }
}

fn compute_wire_rejection_deltas(
    baseline: &WireRejectionSummary,
    candidate: &WireRejectionSummary,
) -> Vec<WireRejectionDelta> {
    let mut base_map: BTreeMap<(RejectedHopOpcode, String), u64> = BTreeMap::new();
    for cell in &baseline.by_opcode_and_error_code {
        let entry = base_map
            .entry((cell.opcode, cell.error_code.clone()))
            .or_insert(0);
        *entry = entry.saturating_add(cell.hop_count);
    }

    let mut cand_map: BTreeMap<(RejectedHopOpcode, String), u64> = BTreeMap::new();
    for cell in &candidate.by_opcode_and_error_code {
        let entry = cand_map
            .entry((cell.opcode, cell.error_code.clone()))
            .or_insert(0);
        *entry = entry.saturating_add(cell.hop_count);
    }

    let mut keys = BTreeSet::new();
    for k in base_map.keys() {
        keys.insert(k.clone());
    }
    for k in cand_map.keys() {
        keys.insert(k.clone());
    }

    keys.into_iter()
        .map(|(opcode, error_code)| {
            let b = base_map
                .get(&(opcode, error_code.clone()))
                .copied()
                .unwrap_or(0);
            let c = cand_map
                .get(&(opcode, error_code.clone()))
                .copied()
                .unwrap_or(0);
            WireRejectionDelta {
                opcode,
                error_code,
                baseline_count: b,
                candidate_count: c,
                delta: saturating_u64_diff(c, b),
            }
        })
        .collect()
}

fn root_cause_map_to_json(map: &BTreeMap<RootCauseCategory, usize>) -> Value {
    let mut obj = serde_json::Map::new();
    for (cause, count) in map {
        obj.insert(cause.as_str().to_owned(), json!(count));
    }
    Value::Object(obj)
}

fn saturating_u64_diff(lhs: u64, rhs: u64) -> i64 {
    if lhs >= rhs {
        i64::try_from(lhs - rhs).unwrap_or(i64::MAX)
    } else {
        let mag = rhs - lhs;
        match i64::try_from(mag) {
            Ok(v) => -v,
            Err(_) => i64::MIN,
        }
    }
}

fn saturating_usize_diff(lhs: usize, rhs: usize) -> i64 {
    saturating_u64_diff(
        u64::try_from(lhs).unwrap_or(u64::MAX),
        u64::try_from(rhs).unwrap_or(u64::MAX),
    )
}

fn round_f64_9(value: f64) -> f64 {
    (value * 1_000_000_000.0).round() / 1_000_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nwsp1::{Nwsp1Hop, WireMode};

    fn accepted_hop(
        hop_index: u64,
        parent: Option<u64>,
        round_index: u64,
        sender: AgentRole,
        receiver: AgentRole,
        op: Opcode,
        sha: &str,
    ) -> Nwsp1Hop {
        Nwsp1Hop {
            hop_index,
            parent_hop_index: parent,
            round_index,
            sender_role: sender,
            receiver_role: receiver,
            op: Some(op),
            expected_op: Some(op),
            wire_format: "json".to_owned(),
            wire_bytes: 120,
            accepted: true,
            error_code: None,
            frame_sha256: Some(sha.to_owned()),
            hidden_oracle_leaked: false,
            verify_passed: None,
            verify_hidden_ok: None,
            verdict_decision: None,
            payload_keys: Vec::new(),
        }
    }

    fn rejected_hop(
        hop_index: u64,
        parent: Option<u64>,
        round_index: u64,
        sender: AgentRole,
        receiver: AgentRole,
        expected_op: Opcode,
        error_code: &str,
    ) -> Nwsp1Hop {
        Nwsp1Hop {
            hop_index,
            parent_hop_index: parent,
            round_index,
            sender_role: sender,
            receiver_role: receiver,
            op: None,
            expected_op: Some(expected_op),
            wire_format: "unknown".to_owned(),
            wire_bytes: 300,
            accepted: false,
            error_code: Some(error_code.to_owned()),
            frame_sha256: None,
            hidden_oracle_leaked: false,
            verify_passed: None,
            verify_hidden_ok: None,
            verdict_decision: None,
            payload_keys: Vec::new(),
        }
    }

    fn clean_passing_trace(task_id: &str) -> Nwsp1Trace {
        let sha_claim = "1".repeat(64);
        let sha_diag = "2".repeat(64);
        let sha_cex = "3".repeat(64);
        let sha_scout = "4".repeat(64);
        let sha_patch = "5".repeat(64);
        let sha_verify = "6".repeat(64);
        let sha_verdict = "7".repeat(64);

        let mut verify = accepted_hop(
            5,
            Some(4),
            2,
            AgentRole::Verifier,
            AgentRole::Coordinator,
            Opcode::VerifyHash,
            &sha_verify,
        );
        verify.verify_passed = Some(true);
        verify.verify_hidden_ok = Some(true);

        let mut verdict = accepted_hop(
            6,
            Some(5),
            2,
            AgentRole::Coordinator,
            AgentRole::Coordinator,
            Opcode::Verdict,
            &sha_verdict,
        );
        verdict.verdict_decision = Some(Decision::Promote);

        Nwsp1Trace {
            trace_id: format!("trace-{task_id}"),
            task_id: task_id.to_owned(),
            mode: "swarm_3role".to_owned(),
            wire_mode: WireMode::Json256,
            max_wire_bytes: 256,
            hidden_oracle_leaked: false,
            public_passed: true,
            hidden_passed: true,
            final_decision: Decision::Promote,
            final_reason: "VERIFIED_GAIN".to_owned(),
            receipt_sha256: Some("a".repeat(64)),
            hops: vec![
                accepted_hop(
                    0,
                    None,
                    0,
                    AgentRole::Scout,
                    AgentRole::Verifier,
                    Opcode::Claim,
                    &sha_claim,
                ),
                accepted_hop(
                    1,
                    Some(0),
                    1,
                    AgentRole::Verifier,
                    AgentRole::Scout,
                    Opcode::Diag,
                    &sha_diag,
                ),
                accepted_hop(
                    2,
                    Some(1),
                    1,
                    AgentRole::Verifier,
                    AgentRole::Scout,
                    Opcode::Counterexample,
                    &sha_cex,
                ),
                accepted_hop(
                    3,
                    Some(2),
                    1,
                    AgentRole::Scout,
                    AgentRole::Patcher,
                    Opcode::PatchHint,
                    &sha_scout,
                ),
                accepted_hop(
                    4,
                    Some(3),
                    1,
                    AgentRole::Patcher,
                    AgentRole::Verifier,
                    Opcode::PatchHint,
                    &sha_patch,
                ),
                verify,
                verdict,
            ],
        }
    }

    fn public_smoke_skip_trace(task_id: &str, hidden_passed: bool) -> Nwsp1Trace {
        let mut verify = accepted_hop(
            1,
            Some(0),
            1,
            AgentRole::Verifier,
            AgentRole::Coordinator,
            Opcode::VerifyHash,
            &"6".repeat(64),
        );
        verify.verify_passed = Some(true);
        verify.verify_hidden_ok = Some(hidden_passed);

        let decision = if hidden_passed {
            Decision::Promote
        } else {
            Decision::Reject
        };
        let mut verdict = accepted_hop(
            2,
            Some(1),
            1,
            AgentRole::Coordinator,
            AgentRole::Coordinator,
            Opcode::Verdict,
            &"7".repeat(64),
        );
        verdict.verdict_decision = Some(decision);

        Nwsp1Trace {
            trace_id: format!("skip-{task_id}"),
            task_id: task_id.to_owned(),
            mode: "swarm_3role".to_owned(),
            wire_mode: WireMode::Json256,
            max_wire_bytes: 256,
            hidden_oracle_leaked: false,
            public_passed: true,
            hidden_passed,
            final_decision: decision,
            final_reason: if hidden_passed {
                "VERIFIED_GAIN"
            } else {
                "HIDDEN_CHECK_FAILED"
            }
            .to_owned(),
            receipt_sha256: Some("b".repeat(64)),
            hops: vec![
                accepted_hop(
                    0,
                    None,
                    0,
                    AgentRole::Scout,
                    AgentRole::Verifier,
                    Opcode::Claim,
                    &"1".repeat(64),
                ),
                verify,
                verdict,
            ],
        }
    }

    fn multi_round_patch_trace(task_id: &str, patcher_shas: &[&str], passed: bool) -> Nwsp1Trace {
        let mut hops = vec![accepted_hop(
            0,
            None,
            0,
            AgentRole::Scout,
            AgentRole::Verifier,
            Opcode::Claim,
            &"0".repeat(64),
        )];
        let mut parent = 0u64;
        let mut next_idx = 1u64;
        for (i, psha) in patcher_shas.iter().enumerate() {
            let round = (i as u64) + 1;
            let s_sha = format!("{:064x}", round + 100);
            hops.push(accepted_hop(
                next_idx,
                Some(parent),
                round,
                AgentRole::Verifier,
                AgentRole::Scout,
                Opcode::Diag,
                &format!("{:064x}", round + 10),
            ));
            parent = next_idx;
            next_idx += 1;

            hops.push(accepted_hop(
                next_idx,
                Some(parent),
                round,
                AgentRole::Verifier,
                AgentRole::Scout,
                Opcode::Counterexample,
                &format!("{:064x}", round + 20),
            ));
            parent = next_idx;
            next_idx += 1;

            hops.push(accepted_hop(
                next_idx,
                Some(parent),
                round,
                AgentRole::Scout,
                AgentRole::Patcher,
                Opcode::PatchHint,
                &s_sha,
            ));
            parent = next_idx;
            next_idx += 1;

            hops.push(accepted_hop(
                next_idx,
                Some(parent),
                round,
                AgentRole::Patcher,
                AgentRole::Verifier,
                Opcode::PatchHint,
                psha,
            ));
            parent = next_idx;
            next_idx += 1;
        }

        let final_round = (patcher_shas.len() as u64) + 1;
        let mut verify = accepted_hop(
            next_idx,
            Some(parent),
            final_round,
            AgentRole::Verifier,
            AgentRole::Coordinator,
            Opcode::VerifyHash,
            &"f".repeat(64),
        );
        verify.verify_passed = Some(passed);
        verify.verify_hidden_ok = Some(passed);
        parent = next_idx;
        next_idx += 1;
        hops.push(verify);

        let decision = if passed {
            Decision::Promote
        } else {
            Decision::Reject
        };
        let mut verdict = accepted_hop(
            next_idx,
            Some(parent),
            final_round,
            AgentRole::Coordinator,
            AgentRole::Coordinator,
            Opcode::Verdict,
            &"e".repeat(64),
        );
        verdict.verdict_decision = Some(decision);
        hops.push(verdict);

        Nwsp1Trace {
            trace_id: format!("mr-{task_id}"),
            task_id: task_id.to_owned(),
            mode: "swarm_3role".to_owned(),
            wire_mode: WireMode::Json256,
            max_wire_bytes: 256,
            hidden_oracle_leaked: false,
            public_passed: passed,
            hidden_passed: passed,
            final_decision: decision,
            final_reason: if passed {
                "VERIFIED_GAIN"
            } else {
                "REPAIR_ROUNDS_EXHAUSTED"
            }
            .to_owned(),
            receipt_sha256: Some("c".repeat(64)),
            hops,
        }
    }

    fn wire_rejected_abort_trace(task_id: &str, err_code: &str, expected: Opcode) -> Nwsp1Trace {
        let claim = accepted_hop(
            0,
            None,
            0,
            AgentRole::Scout,
            AgentRole::Verifier,
            Opcode::Claim,
            &"1".repeat(64),
        );
        let rej1 = rejected_hop(
            1,
            Some(0),
            1,
            AgentRole::Verifier,
            AgentRole::Scout,
            expected,
            err_code,
        );
        let rej2 = rejected_hop(
            2,
            Some(0),
            1,
            AgentRole::Verifier,
            AgentRole::Scout,
            expected,
            err_code,
        );
        Nwsp1Trace {
            trace_id: format!("wire-{task_id}"),
            task_id: task_id.to_owned(),
            mode: "swarm_3role".to_owned(),
            wire_mode: WireMode::Json256,
            max_wire_bytes: 256,
            hidden_oracle_leaked: false,
            public_passed: false,
            hidden_passed: false,
            final_decision: Decision::Reject,
            final_reason: "VERIFIER_WIRE_REJECTED".to_owned(),
            receipt_sha256: Some("d".repeat(64)),
            hops: vec![claim, rej1, rej2],
        }
    }

    #[test]
    fn exact_mcnemar_matches_known_binomial_tails() {
        assert_eq!(exact_mcnemar_one_sided(0, 0), 1.0);
        assert_eq!(exact_mcnemar_one_sided(1, 0), 0.5);
        assert_eq!(exact_mcnemar_one_sided(4, 0), 0.0625);
        assert_eq!(exact_mcnemar_one_sided(5, 0), 0.03125);
        assert_eq!(exact_mcnemar_one_sided(6, 1), 0.0625);
        // Large discordant count path (> 62) stays finite and monotonic.
        let p_large = exact_mcnemar_one_sided(45, 25);
        assert!(p_large > 0.0 && p_large < 0.02);
    }

    #[test]
    fn distinctness_threshold_enforces_exact_90pct_boundary() {
        let thresh = DistinctnessThresholdBp::default_threshold();
        assert_eq!(thresh.as_bp(), 9_000);
        assert!(!thresh.is_collapsed(1, 1)); // single-round never collapsed
        assert!(!thresh.is_collapsed(9, 10)); // 90.0% exact boundary -> clean
        assert!(thresh.is_collapsed(8, 10)); // 80.0% -> collapsed
        assert!(thresh.is_collapsed(1, 2)); // 50.0% greedy duplicate -> collapsed
        assert!(thresh.is_collapsed(2, 3)); // 66.7% -> collapsed
        assert!(!thresh.is_collapsed(3, 3)); // 100.0% -> clean
        assert!(DistinctnessThresholdBp::new(0).is_err());
        assert!(DistinctnessThresholdBp::new(10_001).is_err());
    }

    #[test]
    fn detects_paired_gains_and_baseline_bug_fixes_cleanly() {
        let dup_sha = "a".repeat(64);
        let g0 = Nwsp1EpisodeSet {
            label: "G0*".to_owned(),
            episodes: vec![
                clean_passing_trace("t1"),
                public_smoke_skip_trace("t2", false),
                multi_round_patch_trace("t3", &[&dup_sha, &dup_sha, &dup_sha], false),
                wire_rejected_abort_trace("t4", "E_WIRE_OVERSIZED", Opcode::Diag),
            ],
        };
        let p1 = "1".repeat(64);
        let p2 = "2".repeat(64);
        let g1 = Nwsp1EpisodeSet {
            label: "G1".to_owned(),
            episodes: vec![
                clean_passing_trace("t1"),
                clean_passing_trace("t2"),
                multi_round_patch_trace("t3", &[&p1, &p2], true),
                clean_passing_trace("t4"),
            ],
        };

        let report = diff_episode_sets(&g0, &g1, DiffOptions::default());
        assert!(
            report.clean,
            "G1 fixed all G0* bugs: {:?}",
            report.alert_codes
        );
        assert_eq!(report.primary_issue, None);
        assert_eq!(report.paired.paired_count, 4);
        assert_eq!(report.paired.n11_both_pass, 1);
        assert_eq!(report.paired.n10_candidate_gains, 3);
        assert_eq!(report.paired.n01_candidate_regressions, 0);
        assert_eq!(report.paired.n00_both_fail, 0);
        assert_eq!(report.paired.net_gain, 3);
        assert_eq!(report.paired.exact_mcnemar_p_one_sided, 0.125);
        assert_eq!(
            report.paired.outcome_classification,
            DiffOutcomeClassification::Improved
        );
        // Baseline alerts surface the historical bugs that G1 fixed.
        assert!(report.baseline.public_smoke_skip.skip_detected);
        assert_eq!(
            report.baseline.public_smoke_skip.public_smoke_skip_task_ids,
            vec!["t2".to_owned()]
        );
        assert!(report.baseline.entropy_collapse.collapse_detected);
        assert_eq!(
            report.baseline.entropy_collapse.collapsed_task_ids,
            vec!["t3".to_owned()]
        );
        assert_eq!(report.baseline.wire_rejections.total_rejected_hops, 2);
        assert_eq!(report.candidate.wire_rejections.total_rejected_hops, 0);
        assert_eq!(report.wire_rejection_deltas.len(), 1);
        assert_eq!(
            report.wire_rejection_deltas[0].opcode,
            RejectedHopOpcode::Known(Opcode::Diag)
        );
        assert_eq!(
            report.wire_rejection_deltas[0].error_code,
            "E_WIRE_OVERSIZED"
        );
        assert_eq!(report.wire_rejection_deltas[0].delta, -2);
        assert_eq!(
            report
                .gain_resolved_baseline_causes
                .get(&RootCauseCategory::PublicSmokeSkip),
            Some(&1)
        );
        assert_eq!(
            report
                .gain_resolved_baseline_causes
                .get(&RootCauseCategory::EntropyCandidateCollapse),
            Some(&1)
        );
        assert_eq!(
            report
                .gain_resolved_baseline_causes
                .get(&RootCauseCategory::WireFirewallRejection),
            Some(&1)
        );
    }

    #[test]
    fn flags_candidate_entropy_collapse_public_smoke_skip_and_regressions() {
        let g1 = Nwsp1EpisodeSet {
            label: "G1".to_owned(),
            episodes: vec![
                clean_passing_trace("t1"),
                clean_passing_trace("t2"),
                clean_passing_trace("t3"),
            ],
        };
        let dup_sha = "d".repeat(64);
        let g2 = Nwsp1EpisodeSet {
            label: "G2".to_owned(),
            episodes: vec![
                multi_round_patch_trace("t1", &[&dup_sha, &dup_sha], false),
                public_smoke_skip_trace("t2", false),
                wire_rejected_abort_trace("t3", "E_WIRE_MALFORMED", Opcode::PatchHint),
            ],
        };

        let report = diff_episode_sets(&g1, &g2, DiffOptions::default());
        assert!(!report.clean);
        assert_eq!(report.paired.n10_candidate_gains, 0);
        assert_eq!(report.paired.n01_candidate_regressions, 3);
        assert_eq!(report.paired.net_gain, -3);
        assert_eq!(
            report.paired.outcome_classification,
            DiffOutcomeClassification::Regressed
        );
        assert!(
            report
                .alert_codes
                .contains(&E_DIFF_CANDIDATE_ENTROPY_COLLAPSE)
        );
        assert!(
            report
                .alert_codes
                .contains(&E_DIFF_CANDIDATE_PUBLIC_SMOKE_SKIP)
        );
        assert!(
            report
                .alert_codes
                .contains(&E_DIFF_CANDIDATE_ZERO_PATCH_EPISODES)
        );
        assert_eq!(
            report
                .regression_root_causes
                .get(&RootCauseCategory::EntropyCandidateCollapse),
            Some(&1)
        );
        assert_eq!(
            report
                .regression_root_causes
                .get(&RootCauseCategory::PublicSmokeSkip),
            Some(&1)
        );
        assert_eq!(
            report
                .regression_root_causes
                .get(&RootCauseCategory::WireFirewallRejection),
            Some(&1)
        );
    }

    #[test]
    fn rejects_duplicate_task_ids_in_episode_set_parser() {
        let t1 = serde_json::json!({
            "schema": crate::nwsp1::NWSP1_TRACE_SCHEMA_V1,
            "trace_id": "tr-1",
            "task_id": "dup_task",
            "mode": "swarm_3role",
            "wire_mode": "json_256",
            "max_wire_bytes": 256,
            "hidden_oracle_leaked": false,
            "public_passed": true,
            "hidden_passed": true,
            "final_decision": "PROMOTE",
            "final_reason": "OK",
            "hops": []
        });
        let payload = serde_json::json!({
            "schema": NWSP1_EPISODE_SET_SCHEMA_V1,
            "label": "G1",
            "episodes": [t1, t1]
        });
        let bytes = serde_json::to_vec(&payload).expect("serialize");
        assert_eq!(parse_episode_set(&bytes), Err("duplicate-task-id"));
    }
}

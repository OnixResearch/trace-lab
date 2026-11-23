use std::collections::BTreeSet;

use serde_json::Value;

use crate::common::{
    Result, optional_str, optional_u64, reject_metadata_home_leak, reject_unknown_keys,
    require_array, require_bool, require_object, require_str, require_string_list, require_u64,
    validate_json_strict,
};

pub const FACTORY_INPUT_MAX_BYTES: usize = 512 * 1024;
pub const FACTORY_BUNDLE_SCHEMA: &str = "trace-lab.factory-health-capture-bundle.v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdmittedSourceKind {
    RsiLabJsonl,
    RsiLabHarborReceipt,
    AnimusSessionExport,
}

impl AdmittedSourceKind {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "rsi_lab_jsonl" => Ok(Self::RsiLabJsonl),
            "rsi_lab_harbor_receipt" => Ok(Self::RsiLabHarborReceipt),
            "animus_session_export" => Ok(Self::AnimusSessionExport),
            "dreamcoder" | "songe" | "skill_distill" => Err("excluded-ingest-format"),
            _ => Err("unsupported-source-kind"),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunOutcome {
    Merged,
    Failed,
    Abandoned,
    Open,
}

impl RunOutcome {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "merged" => Ok(Self::Merged),
            "failed" => Ok(Self::Failed),
            "abandoned" => Ok(Self::Abandoned),
            "open" => Ok(Self::Open),
            _ => Err("unsupported-run-outcome"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Merged => "merged",
            Self::Failed => "failed",
            Self::Abandoned => "abandoned",
            Self::Open => "open",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedCommits {
    pub rsi_lab: String,
    pub animus: String,
    pub trace_lab: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncidentRecord {
    pub incident_id: String,
    pub incident_class: String,
    pub severity: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentRunInput {
    pub run_id: String,
    pub source_kind: AdmittedSourceKind,
    pub source_commit: String,
    pub outcome: RunOutcome,
    pub attempt_receipt_ref: Option<String>,
    pub tags: Vec<String>,
    pub ideation_ts_ms: Option<u64>,
    pub run_start_ts_ms: Option<u64>,
    pub merge_ts_ms: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub human_review_minutes: Option<u64>,
    pub incident_audit_present: bool,
    pub incidents: Vec<IncidentRecord>,
    pub baseline_runtime_ms: u64,
    pub capture_runtime_ms: u64,
    pub truncation_note: String,
    pub body: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FactoryCaptureBundle {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub kiln_receipt_scope_preserved: bool,
    pub pinned_commits: PinnedCommits,
    pub runs: Vec<AgentRunInput>,
}

// r[impl tracelab.factory-health-capture.default-off]
pub fn parse_bundle(bytes: &[u8]) -> Result<FactoryCaptureBundle> {
    if bytes.is_empty() || bytes.len() > FACTORY_INPUT_MAX_BYTES {
        return Err("input-size-out-of-bounds");
    }
    // Reject duplicate keys, invalid syntax, and excessive nesting depth.
    // Raw trace bodies are allowed to carry synthetic `/home/` paths so the redaction
    // stage can scrub and account for them; all metadata fields reject `/home/` strictly.
    validate_json_strict(bytes, false)?;
    let root: Value = serde_json::from_slice(bytes).map_err(|_| "input-json-syntax")?;
    let map = require_object(&root)?;
    reject_unknown_keys(
        map,
        &[
            "schema",
            "experiment_id",
            "default_off",
            "production_capture_enabled",
            "kiln_receipt_scope_preserved",
            "pinned_commits",
            "runs",
        ],
    )?;

    if require_str(map, "schema")? != FACTORY_BUNDLE_SCHEMA {
        return Err("unsupported-schema");
    }
    let experiment_id = require_str(map, "experiment_id")?;
    reject_metadata_home_leak(&experiment_id)?;
    let default_off = require_bool(map, "default_off")?;
    let production_capture_enabled = require_bool(map, "production_capture_enabled")?;
    let kiln_receipt_scope_preserved = require_bool(map, "kiln_receipt_scope_preserved")?;

    let commits_map = require_object(
        map.get("pinned_commits")
            .ok_or("missing-or-invalid-field")?,
    )?;
    reject_unknown_keys(commits_map, &["rsi_lab", "animus", "trace_lab"])?;
    let rsi_lab = require_str(commits_map, "rsi_lab")?;
    let animus = require_str(commits_map, "animus")?;
    let trace_lab = require_str(commits_map, "trace_lab")?;
    for c in [&rsi_lab, &animus, &trace_lab] {
        reject_metadata_home_leak(c)?;
    }

    let raw_runs = require_array(map, "runs")?;
    if raw_runs.is_empty() || raw_runs.len() > 256 {
        return Err("runs-count-out-of-bounds");
    }

    let mut seen_run_ids = BTreeSet::new();
    let mut runs = Vec::with_capacity(raw_runs.len());
    for item in raw_runs {
        let rm = require_object(item)?;
        reject_unknown_keys(
            rm,
            &[
                "run_id",
                "source_kind",
                "source_commit",
                "outcome",
                "attempt_receipt_ref",
                "tags",
                "ideation_ts_ms",
                "run_start_ts_ms",
                "merge_ts_ms",
                "input_tokens",
                "output_tokens",
                "human_review_minutes",
                "incident_audit_present",
                "incidents",
                "baseline_runtime_ms",
                "capture_runtime_ms",
                "truncation_note",
                "body",
            ],
        )?;

        let run_id = require_str(rm, "run_id")?;
        reject_metadata_home_leak(&run_id)?;
        if !seen_run_ids.insert(run_id.clone()) {
            return Err("duplicate-run-id");
        }
        let source_kind = AdmittedSourceKind::parse(&require_str(rm, "source_kind")?)?;
        let source_commit = require_str(rm, "source_commit")?;
        reject_metadata_home_leak(&source_commit)?;
        let outcome = RunOutcome::parse(&require_str(rm, "outcome")?)?;
        let attempt_receipt_ref = optional_str(rm, "attempt_receipt_ref")?;
        if let Some(ref r) = attempt_receipt_ref {
            reject_metadata_home_leak(r)?;
        }
        let tags = require_string_list(rm, "tags")?;
        for t in &tags {
            reject_metadata_home_leak(t)?;
        }

        let ideation_ts_ms = optional_u64(rm, "ideation_ts_ms")?;
        let run_start_ts_ms = optional_u64(rm, "run_start_ts_ms")?;
        let merge_ts_ms = optional_u64(rm, "merge_ts_ms")?;

        // Validate timestamp ordering when present
        if let (Some(idea), Some(start)) = (ideation_ts_ms, run_start_ts_ms)
            && idea > start
        {
            return Err("invalid-timestamp-order");
        }
        if let (Some(start), Some(merge)) = (run_start_ts_ms, merge_ts_ms)
            && start > merge
        {
            return Err("invalid-timestamp-order");
        }
        if let (Some(idea), Some(merge)) = (ideation_ts_ms, merge_ts_ms)
            && idea > merge
        {
            return Err("invalid-timestamp-order");
        }
        if outcome != RunOutcome::Merged && merge_ts_ms.is_some() {
            return Err("contradictory-merge-timestamp");
        }

        let input_tokens = optional_u64(rm, "input_tokens")?;
        let output_tokens = optional_u64(rm, "output_tokens")?;
        let human_review_minutes = optional_u64(rm, "human_review_minutes")?;
        let incident_audit_present = require_bool(rm, "incident_audit_present")?;
        let raw_incidents = require_array(rm, "incidents")?;
        if !incident_audit_present && !raw_incidents.is_empty() {
            return Err("contradictory-incident-audit");
        }

        let mut incidents = Vec::with_capacity(raw_incidents.len());
        let mut seen_inc_ids = BTreeSet::new();
        for inc in raw_incidents {
            let im = require_object(inc)?;
            reject_unknown_keys(im, &["incident_id", "incident_class", "severity"])?;
            let incident_id = require_str(im, "incident_id")?;
            let incident_class = require_str(im, "incident_class")?;
            let severity = require_str(im, "severity")?;
            for s in [&incident_id, &incident_class, &severity] {
                reject_metadata_home_leak(s)?;
            }
            if !seen_inc_ids.insert(incident_id.clone()) {
                return Err("duplicate-incident-id");
            }
            if !matches!(severity.as_str(), "low" | "medium" | "high" | "critical") {
                return Err("unsupported-incident-severity");
            }
            incidents.push(IncidentRecord {
                incident_id,
                incident_class,
                severity,
            });
        }

        let baseline_runtime_ms = require_u64(rm, "baseline_runtime_ms")?;
        let capture_runtime_ms = require_u64(rm, "capture_runtime_ms")?;
        if baseline_runtime_ms == 0 || capture_runtime_ms < baseline_runtime_ms {
            return Err("invalid-overhead-measurement");
        }
        let truncation_note = require_str(rm, "truncation_note")?;
        reject_metadata_home_leak(&truncation_note)?;

        let body = rm.get("body").cloned().ok_or("missing-or-invalid-field")?;
        if !body.is_object() {
            return Err("body-must-be-object");
        }

        runs.push(AgentRunInput {
            run_id,
            source_kind,
            source_commit,
            outcome,
            attempt_receipt_ref,
            tags,
            ideation_ts_ms,
            run_start_ts_ms,
            merge_ts_ms,
            input_tokens,
            output_tokens,
            human_review_minutes,
            incident_audit_present,
            incidents,
            baseline_runtime_ms,
            capture_runtime_ms,
            truncation_note,
            body,
        });
    }

    Ok(FactoryCaptureBundle {
        experiment_id,
        default_off,
        production_capture_enabled,
        kiln_receipt_scope_preserved,
        pinned_commits: PinnedCommits {
            rsi_lab,
            animus,
            trace_lab,
        },
        runs,
    })
}

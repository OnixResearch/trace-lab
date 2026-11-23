use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::cohort::types::{
    CohortBundle, CurationDecision, RetainedTraceRow, SourceKind, Split, TraceStatus,
};

pub const SEARCH_INDEX_SCHEMA: &str = "trace-lab.failed-trace-search-index.v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedTraceRecord {
    pub row: RetainedTraceRow,
    pub quarantined: bool,
}

impl IndexedTraceRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "row_id": self.row.row_id,
            "trace_id": self.row.trace_id,
            "request_fingerprint": self.row.request_fingerprint,
            "split": self.row.split.as_str(),
            "source_kind": self.row.source_kind.as_str(),
            "source_commit": self.row.source_commit,
            "task_family": self.row.task_family,
            "status": self.row.status.as_str(),
            "failure_class": self.row.failure_class,
            "tags": self.row.tags,
            "curation_decision": self.row.curation_decision.as_str(),
            "curation_note": self.row.curation_note,
            "redaction_applied": self.row.redaction_applied,
            "truncation_note": self.row.truncation_note,
            "quarantined": self.quarantined,
            "body_bytes": self.row.body_bytes,
            "body_blake3": self.row.body_blake3,
            "body": self.row.body,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub struct SearchQuery {
    pub failure_class: Option<String>,
    pub tag: Option<String>,
    pub task_family: Option<String>,
    pub status: Option<TraceStatus>,
    pub source_kind: Option<SourceKind>,
    pub split: Option<Split>,
    pub curation_decision: Option<CurationDecision>,
    pub trace_id: Option<String>,
    pub text_contains: Option<String>,
    pub only_failures: bool,
    pub exclude_quarantined: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceSearchIndex {
    pub experiment_id: String,
    pub default_off: bool,
    pub production_capture_enabled: bool,
    pub replay_boundary_note: String,
    pub records: Vec<IndexedTraceRecord>,
    pub by_failure_class: BTreeMap<String, Vec<String>>,
    pub by_tag: BTreeMap<String, Vec<String>>,
    pub by_task_family: BTreeMap<String, Vec<String>>,
    pub by_status: BTreeMap<String, Vec<String>>,
    pub by_source_kind: BTreeMap<String, Vec<String>>,
    pub by_split: BTreeMap<String, Vec<String>>,
    pub by_curation_decision: BTreeMap<String, Vec<String>>,
    pub by_trace_id: BTreeMap<String, Vec<String>>,
    pub quarantined_row_ids: Vec<String>,
    pub total_body_bytes: usize,
}

impl TraceSearchIndex {
    // r[impl tracelab.failed-trace-cohort.index]
    pub fn build(bundle: &CohortBundle, quarantined_rows: &BTreeSet<String>) -> Self {
        let mut sorted_rows = bundle.retained_traces.clone();
        sorted_rows.sort_by(|a, b| a.row_id.cmp(&b.row_id));

        let mut records = Vec::with_capacity(sorted_rows.len());
        let mut by_failure_class: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_tag: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_task_family: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_status: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_source_kind: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_split: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_curation_decision: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut by_trace_id: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut total_body_bytes = 0usize;

        for row in sorted_rows {
            let quarantined = quarantined_rows.contains(&row.row_id);
            total_body_bytes = total_body_bytes.saturating_add(row.body_bytes);

            if let Some(fc) = &row.failure_class {
                by_failure_class
                    .entry(fc.clone())
                    .or_default()
                    .push(row.row_id.clone());
            }
            for tag in &row.tags {
                by_tag
                    .entry(tag.clone())
                    .or_default()
                    .push(row.row_id.clone());
            }
            by_task_family
                .entry(row.task_family.clone())
                .or_default()
                .push(row.row_id.clone());
            by_status
                .entry(row.status.as_str().to_owned())
                .or_default()
                .push(row.row_id.clone());
            by_source_kind
                .entry(row.source_kind.as_str().to_owned())
                .or_default()
                .push(row.row_id.clone());
            by_split
                .entry(row.split.as_str().to_owned())
                .or_default()
                .push(row.row_id.clone());
            by_curation_decision
                .entry(row.curation_decision.as_str().to_owned())
                .or_default()
                .push(row.row_id.clone());
            by_trace_id
                .entry(row.trace_id.clone())
                .or_default()
                .push(row.row_id.clone());

            records.push(IndexedTraceRecord { row, quarantined });
        }

        let quarantined_row_ids: Vec<String> = quarantined_rows.iter().cloned().collect();

        Self {
            experiment_id: bundle.experiment_id.clone(),
            default_off: bundle.default_off,
            production_capture_enabled: bundle.production_capture_enabled,
            replay_boundary_note: bundle.replay_boundary_note.clone(),
            records,
            by_failure_class,
            by_tag,
            by_task_family,
            by_status,
            by_source_kind,
            by_split,
            by_curation_decision,
            by_trace_id,
            quarantined_row_ids,
            total_body_bytes,
        }
    }

    /// Executes a deterministic multi-facet local search across retained trace
    /// records, returning matching records with verbatim full trial bodies in
    /// sorted `row_id` order.
    #[allow(dead_code)]
    pub fn search(&self, query: &SearchQuery) -> Vec<&IndexedTraceRecord> {
        let needle = query.text_contains.as_ref().map(|s| s.to_ascii_lowercase());
        self.records
            .iter()
            .filter(|rec| {
                if query.only_failures && !rec.row.status.is_failure() {
                    return false;
                }
                if query.exclude_quarantined && rec.quarantined {
                    return false;
                }
                if let Some(fc) = &query.failure_class
                    && rec.row.failure_class.as_deref() != Some(fc.as_str())
                {
                    return false;
                }
                if let Some(tag) = &query.tag
                    && !rec.row.tags.iter().any(|t| t == tag)
                {
                    return false;
                }
                if let Some(tf) = &query.task_family
                    && rec.row.task_family != *tf
                {
                    return false;
                }
                if let Some(st) = query.status
                    && rec.row.status != st
                {
                    return false;
                }
                if let Some(sk) = query.source_kind
                    && rec.row.source_kind != sk
                {
                    return false;
                }
                if let Some(sp) = query.split
                    && rec.row.split != sp
                {
                    return false;
                }
                if let Some(cd) = query.curation_decision
                    && rec.row.curation_decision != cd
                {
                    return false;
                }
                if let Some(tid) = &query.trace_id
                    && rec.row.trace_id != *tid
                {
                    return false;
                }
                if let Some(sub) = &needle {
                    let note_hit = rec.row.curation_note.to_ascii_lowercase().contains(sub);
                    let body_hit = serde_json::to_string(&rec.row.body)
                        .map(|s| s.to_ascii_lowercase().contains(sub))
                        .unwrap_or(false);
                    if !note_hit && !body_hit {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    pub fn failed_row_count(&self) -> usize {
        self.records
            .iter()
            .filter(|r| r.row.status.is_failure())
            .count()
    }

    pub fn curated_keep_count(&self) -> usize {
        self.records
            .iter()
            .filter(|r| {
                r.row.curation_decision == CurationDecision::KeepForCohort && !r.quarantined
            })
            .count()
    }

    pub fn to_json(&self) -> Value {
        let distinct_fps: BTreeSet<&str> = self
            .records
            .iter()
            .map(|r| r.row.request_fingerprint.as_str())
            .collect();
        let records_json: Vec<Value> = self
            .records
            .iter()
            .map(IndexedTraceRecord::to_json)
            .collect();
        json!({
            "schema": SEARCH_INDEX_SCHEMA,
            "experiment_id": self.experiment_id,
            "default_off": self.default_off,
            "production_capture_enabled": self.production_capture_enabled,
            "replay_boundary_note": self.replay_boundary_note,
            "summary": {
                "total_retained_rows": self.records.len(),
                "failed_rows": self.failed_row_count(),
                "curated_keep_rows": self.curated_keep_count(),
                "distinct_traces": self.by_trace_id.len(),
                "distinct_request_fingerprints": distinct_fps.len(),
                "distinct_failure_classes": self.by_failure_class.len(),
                "quarantined_rows": self.quarantined_row_ids.len(),
                "total_body_bytes": self.total_body_bytes,
            },
            "quarantined_row_ids": self.quarantined_row_ids,
            "indices": {
                "by_failure_class": self.by_failure_class,
                "by_tag": self.by_tag,
                "by_task_family": self.by_task_family,
                "by_status": self.by_status,
                "by_source_kind": self.by_source_kind,
                "by_split": self.by_split,
                "by_curation_decision": self.by_curation_decision,
                "by_trace_id": self.by_trace_id,
            },
            "records": records_json,
        })
    }
}

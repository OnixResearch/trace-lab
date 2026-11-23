use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::cohort::types::{CohortBundle, Split};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitLeakageRecord {
    pub group_kind: &'static str,
    pub group_id: String,
    pub splits_seen: Vec<Split>,
    pub affected_members: Vec<String>,
}

impl SplitLeakageRecord {
    pub fn to_json(&self) -> Value {
        let splits: Vec<&str> = self.splits_seen.iter().map(|s| s.as_str()).collect();
        json!({
            "group_kind": self.group_kind,
            "group_id": self.group_id,
            "splits_seen": splits,
            "affected_members": self.affected_members,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitIsolationReport {
    pub isolated: bool,
    pub rows_by_split: BTreeMap<Split, usize>,
    pub distinct_traces_by_split: BTreeMap<Split, usize>,
    pub distinct_fingerprints_by_split: BTreeMap<Split, usize>,
    pub eval_case_count: usize,
    pub leakage_records: Vec<SplitLeakageRecord>,
    pub quarantined_row_ids: BTreeSet<String>,
}

impl SplitIsolationReport {
    pub fn to_json(&self) -> Value {
        let mut rows = serde_json::Map::new();
        let mut traces = serde_json::Map::new();
        let mut fps = serde_json::Map::new();
        for split in [Split::Train, Split::Val, Split::Test] {
            rows.insert(
                split.as_str().to_owned(),
                json!(self.rows_by_split.get(&split).copied().unwrap_or(0)),
            );
            traces.insert(
                split.as_str().to_owned(),
                json!(
                    self.distinct_traces_by_split
                        .get(&split)
                        .copied()
                        .unwrap_or(0)
                ),
            );
            fps.insert(
                split.as_str().to_owned(),
                json!(
                    self.distinct_fingerprints_by_split
                        .get(&split)
                        .copied()
                        .unwrap_or(0)
                ),
            );
        }
        let leakage: Vec<Value> = self
            .leakage_records
            .iter()
            .map(SplitLeakageRecord::to_json)
            .collect();
        let quarantined: Vec<&String> = self.quarantined_row_ids.iter().collect();
        json!({
            "isolated": self.isolated,
            "rows_by_split": rows,
            "distinct_traces_by_split": traces,
            "distinct_fingerprints_by_split": fps,
            "eval_case_count": self.eval_case_count,
            "leakage_count": self.leakage_records.len(),
            "leakage_records": leakage,
            "quarantined_row_ids": quarantined,
        })
    }
}

/// Validates strict trace-level and repeat-request split isolation across all
/// retained traces, frozen held-out `eval_cases` (implicitly `Split::Test`),
/// and `failed_trace_curated.curated_row_ids`.
// r[impl tracelab.failed-trace-cohort.split-isolation]
pub fn validate_split_isolation(bundle: &CohortBundle) -> SplitIsolationReport {
    let mut rows_by_split: BTreeMap<Split, usize> = BTreeMap::new();
    let mut traces_per_split: BTreeMap<Split, BTreeSet<String>> = BTreeMap::new();
    let mut fps_per_split: BTreeMap<Split, BTreeSet<String>> = BTreeMap::new();

    // Map group_id -> (splits_seen, member_labels, retained_row_ids)
    type GroupMembers = (BTreeSet<Split>, BTreeSet<String>, BTreeSet<String>);
    let mut by_trace_id: BTreeMap<String, GroupMembers> = BTreeMap::new();
    let mut by_fingerprint: BTreeMap<String, GroupMembers> = BTreeMap::new();
    let mut row_splits: BTreeMap<&str, Split> = BTreeMap::new();

    for row in &bundle.retained_traces {
        *rows_by_split.entry(row.split).or_insert(0) += 1;
        traces_per_split
            .entry(row.split)
            .or_default()
            .insert(row.trace_id.clone());
        fps_per_split
            .entry(row.split)
            .or_default()
            .insert(row.request_fingerprint.clone());
        row_splits.insert(row.row_id.as_str(), row.split);

        let entry = by_trace_id.entry(row.trace_id.clone()).or_default();
        entry.0.insert(row.split);
        entry
            .1
            .insert(format!("row:{}:{}", row.split.as_str(), row.row_id));
        entry.2.insert(row.row_id.clone());

        let fp_entry = by_fingerprint
            .entry(row.request_fingerprint.clone())
            .or_default();
        fp_entry.0.insert(row.split);
        fp_entry
            .1
            .insert(format!("row:{}:{}", row.split.as_str(), row.row_id));
        fp_entry.2.insert(row.row_id.clone());
    }

    // Frozen held-out evaluation cases belong strictly to Split::Test.
    for ec in &bundle.eval_cases {
        traces_per_split
            .entry(Split::Test)
            .or_default()
            .insert(ec.trace_id.clone());
        fps_per_split
            .entry(Split::Test)
            .or_default()
            .insert(ec.request_fingerprint.clone());

        let entry = by_trace_id.entry(ec.trace_id.clone()).or_default();
        entry.0.insert(Split::Test);
        entry.1.insert(format!("eval:test:{}", ec.case_id));

        let fp_entry = by_fingerprint
            .entry(ec.request_fingerprint.clone())
            .or_default();
        fp_entry.0.insert(Split::Test);
        fp_entry.1.insert(format!("eval:test:{}", ec.case_id));
    }

    let mut leakage_records = Vec::new();
    let mut quarantined_row_ids = BTreeSet::new();

    for (trace_id, (splits, members, row_ids)) in by_trace_id {
        if splits.len() > 1 {
            quarantined_row_ids.extend(row_ids);
            leakage_records.push(SplitLeakageRecord {
                group_kind: "trace_id",
                group_id: trace_id,
                splits_seen: splits.into_iter().collect(),
                affected_members: members.into_iter().collect(),
            });
        }
    }

    for (fingerprint, (splits, members, row_ids)) in by_fingerprint {
        if splits.len() > 1 {
            quarantined_row_ids.extend(row_ids);
            leakage_records.push(SplitLeakageRecord {
                group_kind: "request_fingerprint",
                group_id: fingerprint,
                splits_seen: splits.into_iter().collect(),
                affected_members: members.into_iter().collect(),
            });
        }
    }

    // Curated training arm may never draw rows from val or test splits.
    for row_id in &bundle.failed_trace_curated.curated_row_ids {
        if let Some(&split) = row_splits.get(row_id.as_str())
            && split != Split::Train
        {
            quarantined_row_ids.insert(row_id.clone());
            let mut splits = BTreeSet::new();
            splits.insert(Split::Train);
            splits.insert(split);
            leakage_records.push(SplitLeakageRecord {
                group_kind: "curated_non_train_row",
                group_id: row_id.clone(),
                splits_seen: splits.into_iter().collect(),
                affected_members: vec![format!("curated:train:{row_id}")],
            });
        }
    }

    let distinct_traces_by_split = traces_per_split
        .into_iter()
        .map(|(k, v)| (k, v.len()))
        .collect();
    let distinct_fingerprints_by_split = fps_per_split
        .into_iter()
        .map(|(k, v)| (k, v.len()))
        .collect();

    SplitIsolationReport {
        isolated: leakage_records.is_empty(),
        rows_by_split,
        distinct_traces_by_split,
        distinct_fingerprints_by_split,
        eval_case_count: bundle.eval_cases.len(),
        leakage_records,
        quarantined_row_ids,
    }
}

/// Deterministically assigns `Train` / `Val` / `Test` splits grouped by connected
/// components of `(trace_id, request_fingerprint)` so every row and repeat copy
/// of a trace lands in the exact same split.
// r[impl tracelab.failed-trace-cohort.split-isolation]
#[allow(dead_code)]
pub fn assign_splits_by_trace(
    items: &[(String, String)],
    train_bps: u32,
    val_bps: u32,
) -> Result<Vec<Split>, &'static str> {
    if train_bps.saturating_add(val_bps) > 10_000 {
        return Err("invalid-split-ratios");
    }
    let n = items.len();
    let mut parent: Vec<usize> = (0..n).collect();

    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }

    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[rb] = ra;
        }
    }

    let mut first_trace: BTreeMap<&str, usize> = BTreeMap::new();
    let mut first_fp: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, (trace_id, fp)) in items.iter().enumerate() {
        if let Some(&prev) = first_trace.get(trace_id.as_str()) {
            union(&mut parent, prev, idx);
        } else {
            first_trace.insert(trace_id.as_str(), idx);
        }
        if let Some(&prev) = first_fp.get(fp.as_str()) {
            union(&mut parent, prev, idx);
        } else {
            first_fp.insert(fp.as_str(), idx);
        }
    }

    // Group indices by root and compute canonical group key = lexicographically smallest (trace_id, fp).
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for idx in 0..n {
        let root = find(&mut parent, idx);
        groups.entry(root).or_default().push(idx);
    }

    let mut out = vec![Split::Test; n];
    for members in groups.values() {
        let canonical_key = members
            .iter()
            .map(|&idx| (&items[idx].0, &items[idx].1))
            .min()
            .expect("non-empty component");
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"trace-lab.split-v1:");
        hasher.update(canonical_key.0.as_bytes());
        hasher.update(b"\x00");
        hasher.update(canonical_key.1.as_bytes());
        let hash = hasher.finalize();
        let bytes = hash.as_bytes();
        let bucket = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 10_000;
        let split = if bucket < train_bps {
            Split::Train
        } else if bucket < train_bps + val_bps {
            Split::Val
        } else {
            Split::Test
        };
        for &idx in members {
            out[idx] = split;
        }
    }
    Ok(out)
}

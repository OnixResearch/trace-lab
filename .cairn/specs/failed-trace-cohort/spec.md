# Failed-Trace Cohort Search & Matched-Budget Benchmark Specification

## Purpose

Defines the `failed-trace-cohort` capability for `OnixResearch/trace-lab#1`: a default-off, local, bounded retained failed-trace search/curation index and matched-budget cohort benchmark comparing a traces-informed training arm (`failed-trace-curated`) against a `no-trace-control` on a frozen held-out evaluation suite, without hosted dashboards, production default-on capture, or third-party vendor dependencies.

## Requirements

### Requirement: Bounded default-off retained failed-trace index with full trial bodies

r[tracelab.failed-trace-cohort.index] The experiment harness MUST remain default-off with production/deployed-inference capture disabled (`default_off = true`, `production_capture_enabled = false`) and MUST take no dependency on Prime Traces, Datadog Agent Observability, Baseten, or `pup-finetune`. It MUST retain bounded failed-trace records from `rsi-lab` JSONL traces, `rsi-lab` Harbor receipts, and admitted `animus` session-journal exports with full trial bodies preserved verbatim alongside their BLAKE3 digests, source commit identities, redaction/truncation metadata, and the `OnixResearch/rsi-lab#60` replay boundary (outcome-stable rather than byte-identical trace-reproducible). It MUST build a deterministic local search index supporting multi-facet lookup by `failure_class`, `tag`, `task_family`, `status`, `source_kind`, `split`, `curation_decision`, and body/note text for human curation. Duplicate JSON keys, excessive nesting depth, oversized inputs, extra unknown fields, and `/home/` path leaks MUST be rejected.

#### Scenario: Human curation searches retained failed traces by failure class and tag
- GIVEN a bounded cohort bundle containing failed `rsi-lab` JSONL traces, Harbor receipts, and admitted `animus` session exports with full trial bodies
- WHEN the local search index is built and queried by `failure_class`, `tag`, `task_family`, or `status`
- THEN matching records are returned in deterministic `row_id` order with verbatim trial bodies and BLAKE3 digests preserved.

#### Scenario: Duplicate JSON keys or malformed bundle rejected before evaluation
- GIVEN a cohort bundle containing duplicate JSON object keys (including unicode-escaped equivalents), unknown fields, or `/home/` path strings
- WHEN parsed by `trace-cohort-benchmark`
- THEN the CLI exits `3` (`input-unsupported`) and records the exact rejection issue in `run.json`.

### Requirement: Strict trace-level and repeat-request split isolation

r[tracelab.failed-trace-cohort.split-isolation] All rows sharing a `trace_id` and all repeated copies sharing a `request_fingerprint` MUST stay in the exact same `train`, `val`, or `test` split, and no `train` or `val` trace or repeat request may appear in the frozen held-out `eval_cases` set or be leaked through `failed_trace_curated.curated_row_ids`. Any cross-split trace or repeat leakage MUST be quarantined in the audit output and rejected as `invalid` (`split-leakage`, exit `1`). A deterministic trace-grouped splitter MUST keep connected `(trace_id, request_fingerprint)` equivalence classes together when assigning splits.

#### Scenario: Repeated copy of a training trace leaks into held-out evaluation
- GIVEN a cohort where a `train` trace shares a `trace_id` or `request_fingerprint` with a `test` row or frozen held-out evaluation case
- WHEN `trace-cohort-benchmark` validates split isolation
- THEN the overlapping group is quarantined in `cohort_comparison.json` and `search_index.json`, and the CLI exits `1` (`invalid`, issue `split-leakage`).

### Requirement: Matched-budget cohort comparison with separated metrics and exact denominators

r[tracelab.failed-trace-cohort.benchmark] The `trace-cohort-benchmark [--input FILE] --out NEW_DIR` CLI MUST compare `failed-trace-curated` against `no-trace-control` (plus optional pre-training `base-model-baseline`) under a pre-declared equal training budget and the exact same frozen held-out evaluation suite, rejecting any budget mismatch or overrun (`budget-mismatch`, exit `1`) and any held-out suite mismatch (`eval-suite-mismatch`, exit `1`). Metrics MUST keep `format_validity_rate`, `independent_check_pass_rate`, optional `model_judge_accept_rate`, `generation_time_ms` (`min`/`median`/`mean`/`p95`/`max`), and `repeated_failure_rate` on previously-seen training failure classes explicitly separated, using exact full denominators that include completed-parsed, unparsed, timed-out, errored, and skipped rows. Contradictory outcome states (such as an unparsed row claiming `independent_check_passed = true`) MUST be rejected. A finding of improvement, no improvement, or regression MUST all complete cleanly (exit `0`), with third-party published claims treated strictly as non-gating context. Artifacts (`run.json`, `cohort_comparison.json`, `search_index.json`, `summary.md`) MUST be written to a fresh `0o700` directory, contain zero `/home/` path leaks, and be byte-identical across repeated runs.

#### Scenario: Unparsed rows and parsed-but-wrong rows remain separated from verified passes
- GIVEN a held-out evaluation containing completed-parsed verified passes, parsed-but-wrong outputs (including a judge false positive), unparsed outputs, timed-out outputs, errored outputs, and skipped rows
- WHEN `trace-cohort-benchmark` computes arm metrics
- THEN `format_validity_rate`, `independent_check_pass_rate`, `model_judge_accept_rate`, `generation_time_ms`, and `repeated_failure_rate` are reported separately over the exact full denominator, and unparsed rows are never counted as format-valid or independently verified.

#### Scenario: Budget mismatch between arms rejected deterministically
- GIVEN a cohort where `failed-trace-curated` declares or spends a larger training budget than `no-trace-control`
- WHEN `trace-cohort-benchmark` runs
- THEN the CLI exits `1` (`invalid`, issue `budget-mismatch`) with the exact mismatch retained in `cohort_comparison.json`.

#### Scenario: No-improvement or regression finding is a complete result
- GIVEN a valid matched-budget cohort where `failed-trace-curated` does not improve over `no-trace-control`
- WHEN `trace-cohort-benchmark` runs
- THEN the CLI exits `0` (`completed`) and reports `no_improvement` or `regressed` truthfully without treating third-party claims as gates.

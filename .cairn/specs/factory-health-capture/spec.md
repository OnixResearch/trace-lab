# Default-Off Coding-Agent Capture & Factory Health Report Specification

## Purpose

Defines the `factory-health-capture` capability for `OnixResearch/trace-lab#2`: a default-off, local, bounded coding-agent trace capture pipeline over admitted `rsi-lab` JSONL traces, `rsi-lab` Harbor receipts, and admitted `animus` session-journal exports, with deterministic secret/PII/path redaction, lossless round-trip verification, searchable local retention, capture overhead accounting, and non-gating factory-health metric reporting.

## Requirements

### Requirement: Default-off capture with explicit opt-in and admitted-format boundary

r[tracelab.factory-health-capture.default-off] The `factory-health-capture` CLI MUST remain disabled by default unless `--enable-capture` is explicitly passed, MUST reject bundles with `default_off = false`, `production_capture_enabled = true`, or `kiln_receipt_scope_preserved = false` (`policy-violation`, exit `1`), and MUST admit only `rsi_lab_jsonl`, `rsi_lab_harbor_receipt`, and `animus_session_export` records. Excluded or unreviewed formats (`dreamcoder`, `songe`, `skill_distill`) MUST be rejected (`excluded-ingest-format`, exit `3`), and duplicate JSON keys, excessive nesting depth, unknown fields, and metadata `/home/` path leaks MUST be rejected (`exit 3`).

#### Scenario: Running without `--enable-capture` performs zero capture
- GIVEN an invocation of `trace-lab factory-health-capture --out NEW_DIR` without `--enable-capture`
- WHEN the CLI runs
- THEN it creates a fresh `0o700` directory containing `run.json` with `verdict = "capture-disabled"`, `capture_enabled = false`, and `captured_runs = 0`, and exits `0`.

#### Scenario: Excluded DreamCoder or Songe ingest format rejected
- GIVEN a bundle whose `runs` contains `source_kind = "dreamcoder"` or `"songe"`
- WHEN `trace-lab factory-health-capture --enable-capture` parses the bundle
- THEN it exits `3` (`input-unsupported`, issue `excluded-ingest-format`).

### Requirement: Deterministic secret/PII/home-path redaction and lossless round-trip verification

r[tracelab.factory-health-capture.redaction-roundtrip] Retained trial bodies MUST pass through deterministic redaction for host home paths (`/home/...`, `/Users/...`), secret tokens (`sk-...`, `ghp_...`, `gho_...`, `github_pat_...`, `AKIA...`, `Bearer ...`), and email addresses before persistence, recording exact redaction counts and byte sizes. Each retained body MUST be verified lossless across canonical JSON serialization/deserialization and BLAKE3 digest checks, and ZERO `/home/` paths or unredacted sensitive tokens may remain in any written artifact.

#### Scenario: Synthetic host path, bearer token, and email are redacted losslessly
- GIVEN a raw captured body containing a synthetic `/home/...` path, an API/bearer secret, and an email address
- WHEN `factory-health-capture --enable-capture` retains the run
- THEN every sensitive span is replaced with `<REDACTED_PATH>`, `<REDACTED_SECRET>`, or `<REDACTED_EMAIL>`, exact redaction counts are recorded, the retained body round-trips byte-for-byte with matching BLAKE3 digest, and zero `/home/` strings appear in any output file.

### Requirement: Searchable local retention and truthful factory-health metric reporting

r[tracelab.factory-health-capture.metrics-report] The opt-in capture path MUST emit deterministic `run.json`, `retained_store.json`, `factory_health.json`, and `summary.md` artifacts into a fresh `0o700` directory, byte-identical across repeated runs. `retained_store.json` MUST provide human-searchable local facet and token indices over retained bodies. `factory_health.json` MUST report time-to-merge, token spend relative to merge, ideation-to-merge, incident counts, human review effort (when present), and capture overhead (`baseline_runtime_ms` vs `capture_runtime_ms` and retained bytes), explicitly listing every run that lacked sufficient data to compute each metric. Huntley's proposed metrics and Siegel's proxy claims MUST be framed strictly as non-gating claims, leaving `kiln#56`, `kiln#91`, `trace-lab#1`, and `trace-lab#3` unchanged.

#### Scenario: Runs lacking ideation timestamps, merge receipts, or token counts are explicitly accounted for
- GIVEN a bounded run set containing both complete merged runs and runs missing ideation timestamps, merge receipts, token telemetry, or incident audits
- WHEN `factory-health-capture --enable-capture` computes factory health metrics
- THEN computable statistics are reported over the exact computable subset and every omitted run is named with its explicit missing-data reason.

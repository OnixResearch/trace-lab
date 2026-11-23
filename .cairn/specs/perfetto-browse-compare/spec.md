# Local Perfetto-Format Browse View Export & Comparison Specification

## Purpose

Defines the `perfetto-browse-compare` capability for `OnixResearch/trace-lab#5`: a default-off, local Perfetto-readable Chrome Trace Event JSON exporter over bounded Rust `tracing` spans carrying `run_id` and optional `step_id`, paired with a deterministic browse-surface comparison against self-hosted Phoenix (reused from `trace-lab#3`) and local CLI/raw JSONL queries, with zero network/cloud upload and zero dependency on `flux-profiler` or Intel PT.

## Requirements

### Requirement: Default-off local Perfetto-readable trace export with shared run/step ids

r[tracelab.perfetto-browse-compare.export] The `perfetto-browse-compare` CLI MUST remain disabled unless `--enable-export` is explicitly passed (`verdict = "export-disabled"`, exit `0` when omitted). Bundles setting `default_off = false`, `production_capture_enabled = true`, `hosted_upload_required = true`, `root_required = true`, `uses_flux_profiler = true`, or `uses_intel_pt = true` MUST be rejected (`policy-violation`, exit `1`). When enabled, the exporter MUST emit a valid local Perfetto-readable Chrome Trace Event JSON file (`trace.perfetto.json`) carrying `run_id` and (when present) `step_id` on duration (`X`) and failure marker (`i`) events, verify the emitted schema via local round-trip parse, and truthfully record whether the known failed step is locatable by `(run_id, step_id)`. Duplicate JSON keys, unknown fields, and `/home/` path leaks MUST be rejected (`exit 3`).

#### Scenario: Known failed step with shared run_id and step_id is locatable in exported Perfetto JSON
- GIVEN a bounded run whose failed span carries `run_id = "run-join-001"` and `step_id = "step-004"`
- WHEN `perfetto-browse-compare --enable-export` runs
- THEN `trace.perfetto.json` passes trace-event schema validation and `failed_step_locatable_in_perfetto = true`.

#### Scenario: Omitted step_id is truthfully reported as not locatable
- GIVEN a diagnostic run whose failed span omits `step_id`
- WHEN `perfetto-browse-compare --enable-export` runs
- THEN `trace.perfetto.json` stays valid and `browse_comparison.json` truthfully records `failed_step_locatable_in_perfetto = false`.

### Requirement: Local browse-surface comparison and strict scope boundary

r[tracelab.perfetto-browse-compare.comparison] Each enabled run MUST write deterministic `run.json`, `browse_comparison.json`, `trace.perfetto.json`, and `summary.md` into a fresh `0o700` directory with zero `/home/` leaks and byte-identical output across repeated runs. `browse_comparison.json` MUST compare local Perfetto, self-hosted Phoenix (`trace-lab#3`), and local CLI/raw JSONL on time-to-open, triage time, on-disk size (raw and compressed), failed-step findability, field completeness, and qualitative trade-offs, with an optional DreamCoder column marked `"not comparable without running the binary"` (without creating an account or accepting any EULA). The report MUST state explicitly that `trace-lab#5` does not alter `trace-lab#3` or `trace-lab#4` acceptance criteria and that a local Perfetto file is not a substitute for `trace-lab#3`'s store, large-body, or search-latency measurements, nor build/replay evidence.

#### Scenario: Repeated exports produce byte-identical Perfetto trace and comparison artifacts
- GIVEN the default fixture run twice with `--enable-export` into fresh `0o700` directories
- WHEN outputs are compared with `cmp`
- THEN `run.json`, `browse_comparison.json`, `trace.perfetto.json`, and `summary.md` are byte-identical and contain zero `/home/` paths.

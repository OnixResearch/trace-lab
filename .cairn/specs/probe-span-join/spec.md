# Tracing Span & USDT Probe Join Specification

## Purpose

Defines the `probe-span-join` capability for `OnixResearch/trace-lab#4`: a default-off, no-root Rust `tracing` span joiner and optional elevated Oxide `usdt`/`bpftrace` probe joiner over shared `(run_id, step_id)` agent records, with clock-domain normalization, exact conservation accounting, strict failed-step join verification, overhead/size reporting, and NixOS/Asahi platform observations.

## Requirements

### Requirement: Default-off no-root baseline with optional USDT probe path

r[tracelab.probe-span-join.default-off-protocol] The `probe-span-join` CLI MUST stay disabled unless `--enable-tracing` and/or `--enable-usdt` is explicitly passed (`verdict = "capture-disabled"`, exit `0` when neither is passed). Bundles declaring `default_off = false`, `production_capture_enabled = true`, or `root_required_for_default = true` MUST be rejected (`policy-violation`, exit `1`). The optional USDT path MUST remain valid if skipped or failed (for example due to unprivileged execution or Asahi 16 KiB page-size/ARM probe failures), while requiring `register_probes_called = true` whenever `usdt_session.status == "attached"`. Duplicate JSON keys, unknown fields, and `/home/` path leaks MUST be rejected (`exit 3`).

#### Scenario: No-root tracing succeeds when optional Asahi USDT probe attach fails
- GIVEN a bundle with `usdt_session.status = "failed_asahi_page_size"` and aligned no-root `tracing` spans for all agent steps including a known failed step
- WHEN `probe-span-join --enable-tracing --enable-usdt` runs
- THEN the run exits `0` (`completed`), preserves the documented negative Asahi USDT status, and verifies the no-root `tracing` join.

### Requirement: Clock-domain alignment, exact conservation, and strict failed-step join check

r[tracelab.probe-span-join.conservation-and-correctness] The joiner MUST normalize `realtime_ns` and `monotonic_ns` timestamps onto one monotonic clock domain using `realtime_to_monotonic_offset_ns` and enforce `max_allowed_clock_skew_ns`. Every `tracing` span and every active USDT probe record MUST be conserved into exact disjoint buckets (`matched`, `unmatched`, `clock_skewed`, `span_id_mismatch`, `duplicate_conflicts`) with `dropped_span_events` summed explicitly. Every known failed agent step MUST carry its exact `(run_id, step_id)` on at least one aligned process-level `tracing` span and (when USDT is attached) on at least one aligned, `span_id`- and `thread_id`-coherent USDT probe record. Any missing, mismatched, skewed, or duplicated id MUST fail the check (`invalid`, exit `1`) rather than emitting a soft warning.

#### Scenario: Missing failed-step span or duplicated join id fails strictly
- GIVEN a workload where a known failed step lacks a matching `tracing` span, or a `span_id` is duplicated, or a span exceeds `max_allowed_clock_skew_ns`
- WHEN `probe-span-join --enable-tracing` evaluates the workload
- THEN `join_correctness_passed = false` and the CLI exits `1` (`invalid`) with the exact conflict recorded in `join_report.json`.

### Requirement: Overhead, trace-size, and NixOS/Asahi platform reporting

r[tracelab.probe-span-join.overhead-and-platform] Each enabled run MUST emit deterministic `run.json`, `join_report.json`, `tracing_spans.pftrace.json`, and `summary.md` into a fresh `0o700` directory with zero `/home/` leaks and byte-identical output across repeated runs. The report MUST record wall/CPU/RSS overhead comparing disabled baseline, `tracing` export enabled, and optional USDT+`bpftrace` enabled, uncompressed and compressed trace sizes (`pure-rust-lz77-window4096-v1`), NixOS and Asahi platform results, non-reuse citations of Aspen `flux-profiler`, ChaosControl `chaoscontrol-trace`, and Mantle `--causal-trace`, and cross-links to `trace-lab#1`, `#2`, and `#3` without altering their acceptance criteria.

#### Scenario: Repeated runs produce byte-identical join report and Perfetto span trace
- GIVEN the fixed workload executed twice with `--enable-tracing --enable-usdt` into independent fresh `0o700` directories
- WHEN artifacts are compared via `cmp`
- THEN `run.json`, `join_report.json`, `tracing_spans.pftrace.json`, and `summary.md` are byte-identical with zero `/home/` path leaks.

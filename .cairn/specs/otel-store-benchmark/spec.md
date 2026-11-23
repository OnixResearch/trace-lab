# Self-Hosted OpenTelemetry GenAI Store & Storage-Layout Benchmark Specification

## Purpose

Defines the `otel-store-benchmark` capability for `OnixResearch/trace-lab#3` (including the Layout A vs Layout B content-addressed storage arm): a default-off, strictly local measurement comparing self-hosted OpenTelemetry GenAI stores (`phoenix_self_host` or `langfuse_self_host`) against local `rsi-lab` JSONL traces, Harbor receipts, admitted `animus` journals, and a flat-file content-addressed Layout B store, with pinned `semantic-conventions-genai` mapping, large-body truncation accounting, byte-for-byte rebuild verification, and search-scan/latency measurement.

## Requirements

### Requirement: Default-off local self-hosted boundary and pinned OTel GenAI field mapping

r[tracelab.otel-store-benchmark.mapping] The `otel-store-benchmark` harness MUST remain default-off (`default_off = true`, `production_capture_enabled = false`) and MUST reject any hosted SaaS store (`langfuse_cloud`, `phoenix_cloud`, `langsmith`, `judgment_cloud`), `hosted_saas_used = true`, or non-loopback `target_endpoint` (`hosted-saas-forbidden`, exit `1`). It MUST pin a named `semantic_conventions_genai_rev`, map `rsi-lab` JSONL traces, Harbor receipts, and admitted `animus` session exports into `gen_ai.*` spans and back, and report field-by-field preserved fields, dropped fields (including upstream `rsi-lab` shell stdout and teacher prompt/reply omissions and store-dropped custom attributes), truncated fields exceeding `store_content_cap_bytes` (with `anthropic.content.truncated = true`), exact span drop counts, and whether full trial bodies required by `trace-lab#1` remain recoverable. Duplicate JSON keys, unknown fields, and `/home/` path leaks MUST be rejected (`exit 3`).

#### Scenario: Hosted SaaS endpoint or vendor cloud store rejected
- GIVEN a benchmark bundle naming `langfuse_cloud` or a non-loopback endpoint such as `https://cloud.langfuse.com/api/public/otel`
- WHEN `otel-store-benchmark` evaluates the bundle
- THEN it rejects the run (`hosted-saas-forbidden`, exit `1` or `3`) without contacting any network service.

#### Scenario: Large-body cap truncation marks issue-1 bodies non-recoverable
- GIVEN a multi-turn run whose accumulated `gen_ai.input.messages` exceeds `store_content_cap_bytes`
- WHEN `otel-store-benchmark` maps spans through the self-hosted store
- THEN `truncated_records` lists the exact run, turn, original bytes, retained bytes, and `anthropic_content_truncated = true`, and sets `issue_1_full_trial_bodies_recoverable = false`.

### Requirement: Layout A (full context per call) vs Layout B (message-once content-addressed) storage arm

r[tracelab.otel-store-benchmark.layout-comparison] On the exact same fixed sample, the harness MUST materialize Layout A (one OTLP GenAI span per LLM call carrying the full accumulated input) and Layout B (each message, tool result, and model response stored once by BLAKE3 digest with each call holding an ordered reference list). It MUST record raw bytes and deterministically compressed bytes (`pure-rust-lz77-window4096-v1`, verified lossless by round-trip decompression) per run alongside `turn_count`, verify that Layout B rebuilds every call's input byte-for-byte equal to Layout A (reporting any mismatch without silent repair), and record whether the self-hosted store supports Layout B natively.

#### Scenario: Layout B rebuilds every multi-turn call input byte-for-byte identical to Layout A
- GIVEN a fixed multi-turn sample spanning `rsi-lab` JSONL, Harbor, and `animus` runs
- WHEN Layout A and Layout B are built and compared
- THEN `calls_rebuilt_exact == calls_checked_for_rebuild`, `rebuild_mismatches` is empty, lossless compression round-trips cleanly, and Layout B stores fewer raw bytes than Layout A on multi-turn runs.

### Requirement: Pre-declared keyword search scan-byte and latency accounting

r[tracelab.otel-store-benchmark.search-latency] On the pre-declared fixed query set and stated hardware profile, the harness MUST measure exact bytes scanned and query hit-set parity across Layout A, Layout B, and local JSONL, together with latency summary statistics (`min`, `median`, `mean`, `p95`, `max`). Third-party product and benchmark claims (including JudgmentLabs 70x/50x/25-40x figures) MUST be quoted strictly as non-gating claims, and deterministic artifacts (`run.json`, `otel_benchmark.json`, `otlp_spans.json`, `layout_b_manifest.json`, `summary.md`) MUST be written to a fresh `0o700` directory with zero `/home/` leaks and byte-identical output across repeated runs.

#### Scenario: Keyword search parity holds while Layout B scans fewer bytes than Layout A
- GIVEN the pre-declared query set executed over Layout A, Layout B, and local JSONL
- WHEN `otel-store-benchmark` evaluates all queries
- THEN every query reports `hit_set_parity = true` and exact `layout_a_bytes_scanned`, `layout_b_bytes_scanned`, `local_jsonl_bytes_scanned`, and `scan_ratio_a_over_b`.

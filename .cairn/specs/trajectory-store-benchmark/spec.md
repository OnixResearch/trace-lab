# Reference-Linked TrajectoryStore Storage & Search Benchmark Specification

## Purpose

Defines the `compare-trajectory-store` capability for `OnixResearch/trace-lab#7` (extending `OnixResearch/trace-lab#3`): a default-off, local, pure-Rust benchmark comparing content-addressed, ancestor-linked `TrajectoryStore` deduplication against full-span OpenTelemetry GenAI (`gen_ai.*`) and append-only JSONL controls on deterministic 200+ turn multi-branch coding-agent trajectories.

## Requirements

### Requirement: Default-off configuration and bounded local horizon enforcement

r[tracelab.trajectory-store.default-off] `TrajectoryStoreConfig::default().enabled` MUST be `false`, and `trace-lab compare-trajectory-store` MUST perform zero ingestion or storage unless `--enable-benchmark` is explicitly passed (`verdict = "benchmark-disabled"`, `total_calls = 0`, exit `0`). Enabled runs MUST reject `default_off = false`, `production_capture_enabled = true`, `hosted_saas_used = true`, or workloads with fewer than `200` turns (`exit 1`), and MUST reject duplicate JSON keys, unknown fields, invalid regex syntax, and `/home/` host path leaks (`exit 3`).

#### Scenario: Omitting `--enable-benchmark` enforces zero ingestion
- GIVEN an invocation of `trace-lab compare-trajectory-store --out NEW_DIR` without `--enable-benchmark`
- WHEN the CLI runs
- THEN it creates a `0o700` directory with `run.json` recording `enabled = false`, `default_off = true`, `total_calls = 0`, and `verdict = "benchmark-disabled"`, and exits `0`.

### Requirement: Reference-linked storage and exact bit-for-bit LLM prompt reconstruction

r[tracelab.trajectory-store.reconstruction] On a deterministic 200+ turn multi-branch trace with repeated system/context prefixes, `TrajectoryStore` MUST store each unique message, tool result, and model response once keyed by cryptographic BLAKE3 digest while linking each LLM call via its `parent_call_id` ancestor chain and delta node IDs. It MUST reconstruct EVERY LLM call's prompt payload from the reference-linked DAG, verify `100%` SHA-256, BLAKE3, and byte-for-byte identity against the ground-truth full-span prompt (`reconstructed_calls == total_calls`, `mismatch_count = 0`), measure on-disk serialized raw and `pure-rust-lz77-window4096-v1` compressed bytes (verified lossless by decompression round-trip) across `TrajectoryStore`, full-span OTel GenAI, and append-only JSONL, and execute built-in negative controls verifying detection of dangling references, corrupted node digests, missing intermediate turns, and default-off enforcement.

#### Scenario: Every call in a 220-turn multi-branch run reconstructs bit-for-bit with zero mismatches
- GIVEN the embedded 220-turn multi-branch workload
- WHEN `trace-lab compare-trajectory-store --enable-benchmark` executes
- THEN `reconstructed_calls == 220`, `sha256_verified_calls == 220`, `mismatch_count == 0`, lossless LZ77 decompression passes on all three stores, and all four executable negative controls pass.

### Requirement: Keyword, substring, and regex search parity with separated live wall-clock telemetry

r[tracelab.trajectory-store.search-parity] On keyword, substring, and pure-Rust Thompson NFA regex queries across the 200+ turn trace, `TrajectoryStore` (using its inverted token and trigram indices over unique nodes plus DAG descendant expansion) MUST produce `100%` match-set parity (`origin_hit_set_parity = true` and `context_hit_set_parity = true`) with both full-span OTel GenAI and append-only JSONL scans while reporting exact `bytes_scanned` and `ops_scanned`. Judgment Labs' third-party TrajectoryStore claims (~70x smaller storage, 25–40x faster keyword search) MUST be recorded strictly as non-gating author claims. Deterministic reports (`run.json`, `trajectory_comparison.json`, `trajectory_store_manifest.json`, `summary.md`) MUST be written to a fresh `0o700` directory with zero `/home/` leaks and strict 2-run byte-identity, while live wall-clock ingestion, reconstruction, and search latency telemetry MUST be emitted separately in `timing_telemetry.json`.

#### Scenario: Repeated benchmark runs emit byte-identical deterministic evidence and separated timing telemetry
- GIVEN `trace-lab compare-trajectory-store --enable-benchmark` invoked twice into fresh directories
- WHEN deterministic outputs are compared with `cmp`
- THEN `run.json`, `trajectory_comparison.json`, `trajectory_store_manifest.json`, and `summary.md` are byte-identical with zero `/home/` leaks, all queries satisfy `origin_hit_set_parity = true` and `context_hit_set_parity = true`, and `timing_telemetry.json` records positive live wall-clock microseconds.

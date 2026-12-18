# Trace Lab

The opt-in live Raft read-window diagnostic maps [Aspen #63](https://github.com/brittonr/aspen/issues/63)'s ordered packed capture into one complete finite TLA+ behavior. It runs Dive at [`0fc00914b7cd93d88e97e5d7d66aac805c06228b`](https://github.com/Chelis-Lang/dive/tree/0fc00914b7cd93d88e97e5d7d66aac805c06228b), the schema-4 checker pin selected by [Octet #34](https://github.com/OnixResearch/octet/issues/34). This is the checker experiment in [Trace Lab #6](https://github.com/OnixResearch/trace-lab/issues/6), separate from the agent trace store and ConsensusFastPath.

## Run on Linux

Select the capture, Aspen `RaftReadIndexWindow.tla`/`.cfg`, and an independently selected executable built from the pinned Dive revision. Supply their expected lowercase raw BLAKE3 digests from those selections. Do not take tool identity from the capture. The output directory must not already exist.

```sh
cargo build --locked
./target/debug/trace-lab validate-aspen-read-window \
  "$capture" "$capture_b3" "$model" "$model_b3" "$config" "$config_b3" \
  "$dive" "$dive_b3" "$new_output_directory"
```

Read `run.json`, `sample.json`, and the original `dive.stdout`. The procedure binds the selected bytes and the process result, not an authenticated build or implementation proof. Keep the producer's source/build/schedule record with the original packed input. Exit 0 is `valid`, 1 is `invalid`, 2 is invocation/input error, and 3 represents separate `mapping-unsupported` or `checker-unsupported` outcomes. A checker-input control is not an executed implementation mutant.

Use the separate `validate-aspen-guard-control` command with a capture issued by Aspen's disposable test-only guard-control build. Supply the unchanged baseline model and config. The mapper does not accept a clean capture in its place.

## Packed observations and mapping

`live-raft-read-index-trace-v1` has four fields: group BLAKE3 reference, membership BLAKE3 reference, the ordered roster `["node-a" "node-b" "node-c"]`, and exactly six ordered records. Each labeled Preserves record has fixed arity; indexes and terms are unsigned integers. References are `blake3:` followed by 64 lowercase hex characters. The packed input is bounded at 4096 bytes. Annotations, extra values, wrong arity, and truncated records are unsupported.

| Row | Fields | Projection |
| --- | --- | --- |
| `earlier-write-ack` | leader boundary, committed proposal outcome | Its observed index supplies `priorAcknowledged` in every state. |
| `leader-checkpoint` | new leader boundary | `Init`, before either read. |
| `read-retry` | leader boundary, retryable linearizable read outcome | `ReadRetry`, with the recorded retry index. |
| `new-commit` | leader boundary, committed proposal outcome, observed persistence ref | `ObserveCommit`; preserve the previous retry status/index. |
| `read-started` | leader boundary, request ref, term, required index, one-voter acknowledger sequence | `ReadStart`, using the observed pending-read fields. |
| `quorum-read-current` | leader boundary, delivered read acknowledgment, current linearizable read outcome | `ReadComplete` uses the joined distinct acknowledgers and the observed current index. |

`live-raft-read-index-guard-control-v1` uses the same header and field types, but has exactly `earlier-write-ack`, `leader-checkpoint`, `read-started`, and `quorum-read-current`. No retry or commit state is invented. The checker may reject the early `ReadStart` edge before reaching the stale `Current` row.

The `leader-boundary` is `(node, term, last-log-index, last-log-term, commit-index, commit-term, applied-index)`. A `proposal-outcome` is `(request ref, "committed", index, receipt ref)`. A `read-outcome` is `(request ref, "linearizable", disposition, index, receipt ref)`. A `read-ack` is `(source, destination, term, read request ref, delivered transport ref)`. The mapper correlates the pending read with the delivered acknowledgment and current result; earlier write, new write, retry and pending read requests must be distinct. It aliases the fixed roster to `A`, `B`, `C`. Its only derived facts are the prior acknowledged index, the finite phases, the acknowledger union, and empty acknowledgers/zero modeled indexes where there is no pending read or observed result. It does not fix stale facts to make a sample pass.

The checker runs against the same selected model/configuration with `--sample --compat=tlc --seed 0 --fp 0`, no inherited environment, a 20-second deadline, and bounded output. This checks one read-index window, not election safety, command-value linearizability, durable restart, replay, arbitrary schedules, or release eligibility.

## Swarm Core decision, scoring & tool-timing lane

`specs/SwarmCoreDecisionTiming.tla` formally models `swarm-core`'s local-tool lifecycle (`Idle -> ToolRunning -> ToolDone`), decision scoring lifecycle (`None -> ScoringInFlight -> ScoreReady`), task epoch (`task.material`) progression, and both execution modes:

- `SwarmCoreDecisionTiming_vulnerable.cfg` (`DeferForLocalTool = FALSE`): pre-`0736fdc6` speculative scoring where `ScoreStart` while `ToolRunning` can race `ToolFinish` under timing jitter and trigger a `StaleDrop` — TLC produces an explicit `NoLocalToolStaleDrop` counterexample.
- `SwarmCoreDecisionTiming_fixed.cfg` / `SwarmCoreDecisionTiming_multitask_fixed.cfg` (`DeferForLocalTool = TRUE`): post-`0736fdc6` `Agent::defer_decision_for_local_tool` fix — TLC exhaustively verifies `TypeOK`, `NoLocalToolStaleDrop`, `SingleInFlightDecisionPerTask`, and `ToolCompletionNeverLost`.

Validate a bounded `swarm-core-decision-timing-trace-v1` JSON trace against digest-selected model and configuration files:

```sh
cargo build --locked
./target/debug/trace-lab validate-swarm-core-timing \
  "$trace" "$trace_b3" "$model" "$model_b3" "$config" "$config_b3" \
  "$new_output_directory"
```

Exit codes match the Aspen lane: `0` is `valid`, `1` is `invalid` (transition or invariant violation), `2` is invocation/digest/config error, and `3` is `mapping-unsupported` (malformed, truncated, extra-field, oversized, mode-mismatched, or non-monotonic-timestamp trace). Each run writes deterministic `run.json`, `sample.json` (`dive-trace` v1), and `check.json` into the fresh `0o700` output directory. Retained TLC proofs and Wave B/C fixture runs live under [`evidence/swarm-core/verification.md`](evidence/swarm-core/verification.md).

## Failed-trace curation index & matched-budget cohort benchmark

The opt-in, default-off cohort harness for [Trace Lab #1](https://github.com/OnixResearch/trace-lab/issues/1) retains bounded `rsi-lab` JSONL traces, Harbor receipts, and admitted `animus` session-journal exports with full trial bodies preserved for local human search and curation, enforces strict trace-level and repeat-request (`trace_id` + `request_fingerprint`) split isolation across `train`/`val`/`test` and the frozen held-out evaluation suite, and compares `failed-trace-curated` against `no-trace-control` (plus optional pre-training `base-model-baseline`) under a pre-declared matched budget.

```sh
cargo build --locked
./target/debug/trace-lab trace-cohort-benchmark \
  [--input fixtures/failed-trace-cohort/default_cohort.json] \
  --out "$new_output_directory"
```

Each run creates a fresh `0o700` directory and writes deterministic `run.json`, `cohort_comparison.json`, `search_index.json`, and `summary.md` with exact full denominators (including `completed_parsed`, `unparsed`, `timed_out`, `errored`, and `skipped` rows) and explicitly separated `format_validity_rate`, `independent_check_pass_rate`, optional non-gating `model_judge_accept_rate`, `generation_time_ms` (`median`/`mean`/`p95`), and `repeated_failure_rate` on previously-seen training failure classes. Exit `0` is `completed` (including neutral `no_improvement` or `regressed` findings), `1` is `invalid` (cross-split leakage quarantined, budget mismatch/overrun, eval-suite mismatch, or policy violation), `2` is invocation/IO/digest error, and `3` is `input-unsupported` (malformed JSON, duplicate JSON keys, path leak, or contradictory outcome state). Retained runs live under [`evidence/failed-trace-cohort/verification.md`](evidence/failed-trace-cohort/verification.md).

## Default-off coding-agent capture & factory health report (`#2`)

Opt-in, default-off capture of admitted `rsi-lab` JSONL traces, Harbor receipts, and `animus` session-journal exports (excluding closed-source DreamCoder and unreviewed Songe/`skill-distill` formats), with deterministic `/home/`, secret, and PII redaction, lossless canonical round-trip verification, searchable local retention (`retained_store.json`), capture overhead accounting, and non-gating factory-health metrics (`factory_health.json`) explicitly listing runs lacking data per metric:

```sh
./target/debug/trace-lab factory-health-capture [--enable-capture] \
  [--input fixtures/factory-health-capture/default_runs.json] --out "$new_output_directory"
```

Omitting `--enable-capture` writes a `capture-disabled` receipt (`exit 0`, zero runs captured). Retained runs live under [`evidence/factory-health-capture/verification.md`](evidence/factory-health-capture/verification.md).

## Self-hosted OpenTelemetry GenAI store & Layout A/B benchmark (`#3`)

Default-off, zero-SaaS measurement of self-hosted OpenTelemetry GenAI stores (`phoenix_self_host` / `langfuse_self_host` on local loopback only) pinned to `open-telemetry/semantic-conventions-genai@v1.37.0-dev`, auditing field-by-field fidelity, content-cap truncation (`anthropic.content.truncated` and `trace-lab#1` body recoverability), exact span drops, and the Layout A (full context per call) vs Layout B (message-once BLAKE3 content-addressed) storage and keyword-scan arm with byte-for-byte input rebuild verification:

```sh
./target/debug/trace-lab otel-store-benchmark \
  [--input fixtures/otel-store-benchmark/default_sample.json] --out "$new_output_directory"
```

Retained runs live under [`evidence/otel-store-benchmark/verification.md`](evidence/otel-store-benchmark/verification.md).

## Tracing span & optional USDT probe join (`#4`)

Default-off, no-root Rust `tracing` span joiner plus optional elevated Oxide `usdt`/`bpftrace` probe joiner over shared `(run_id, step_id)` agent records with `realtime_ns`/`monotonic_ns` clock-domain alignment, exact span/probe conservation accounting, strict failed-step join verification, overhead/size accounting, and NixOS/Asahi platform observations:

```sh
./target/debug/trace-lab probe-span-join [--enable-tracing] [--enable-usdt] \
  [--input fixtures/probe-span-join/default_join.json] --out "$new_output_directory"
```

Omitting `--enable-tracing` and `--enable-usdt` writes `capture-disabled` (`exit 0`). Optional USDT failures (such as Asahi 16 KiB page-size limits) keep the no-root tracing join valid when documented. Retained runs live under [`evidence/probe-span-join/verification.md`](evidence/probe-span-join/verification.md).

## Local Perfetto browse view export & comparison (`#5`)

Default-off local Perfetto-readable Chrome Trace Event JSON exporter (`trace.perfetto.json`) carrying shared `run_id` and optional `step_id`, paired with a local browse-surface comparison against self-hosted Phoenix (`#3`) and CLI/raw JSONL (with zero network/cloud upload, zero `flux-profiler`/Intel-PT dependency, and an optional DreamCoder column marked `"not comparable without running the binary"`):

```sh
./target/debug/trace-lab perfetto-browse-compare [--enable-export] \
  [--input fixtures/perfetto-browse-compare/default_run.json] --out "$new_output_directory"
```

Omitting `--enable-export` writes `export-disabled` (`exit 0`). Retained runs live under [`evidence/perfetto-browse-compare/verification.md`](evidence/perfetto-browse-compare/verification.md).

## Reference-Linked TrajectoryStore vs OTel GenAI & JSONL (`#7`)

Default-off (`TrajectoryStoreConfig::default().enabled == false`) pure-Rust benchmark extending `#3` for 200+ turn multi-branch trajectories, storing each unique message, tool result, and model response once keyed by BLAKE3 digest with `parent_call_id` ancestor-prefix DAG links, verifying 100% bit-for-bit + SHA-256 prompt reconstruction against full-span OTel GenAI (`0` mismatches), measuring raw and `pure-rust-lz77-window4096-v1` compressed bytes, ingestion overhead, and keyword/substring/Thompson-NFA regex search scan-bytes and latency with exact match-set parity (`timing_telemetry.json` separated from byte-identical deterministic reports), plus executable negative controls for dangling references, corrupted node digests, missing intermediate turns, and default-off enforcement:

```sh
./target/debug/trace-lab compare-trajectory-store [--enable-benchmark] \
  [--input fixtures/trajectory-store-benchmark/default_220_turns.json] --out "$new_output_directory"
```

Omitting `--enable-benchmark` writes `benchmark-disabled` (`exit 0`, zero ingestion). Judgment Labs' claimed ~70x storage and 25–40x speedup figures are logged strictly as non-gating third-party claims. Retained runs live under [`evidence/trajectory-store-benchmark/verification.md`](evidence/trajectory-store-benchmark/verification.md).

## NWSP-1 Multi-Agent Causal-Hop Validator & Multi-Round Episode Diff

Validate a single `trace-lab.nwsp1-causal-hop-trace.v1` JSON trace against fail-closed causal-hop ordering, role-opcode authenticity, wire-byte caps (`<= 256 B` JSON or `--strict-u1` `<= 64 B`), and hidden-oracle firewall invariants:

```sh
./target/release/trace-lab validate-nwsp1-trace \
  --input "$trace_json" [--input-b3 "$trace_b3"] [--strict-u1] [--max-wire-bytes 256] \
  --out "$new_output_directory"
```

Diff two bounded `trace-lab.nwsp1-episode-set.v1` episode trace sets (e.g. `G0*` vs `G1` or `G1` vs `G2`) to compute paired win/loss regressions (`n11`, `n10`, `n01`, `n00`, exact one-sided McNemar p-value), wire-rejection root-cause breakdowns by `(opcode, error_code, sender_role)` plus deltas, multi-round entropy/duplicate-candidate collapse (`< 90%` distinctness per `AGENTS.md §7.2`), and public-smoke-skip / `0`-patch episode detection:

```sh
./target/release/trace-lab diff-nwsp1-episodes \
  --baseline "$g0_set_json" [--baseline-b3 "$g0_b3"] \
  --candidate "$g1_set_json" [--candidate-b3 "$g1_b3"] \
  [--min-distinctness-bp 9000] [--strict-u1] \
  --out "$new_output_directory"
```

Exit `0` (`clean`) indicates zero candidate/trace integrity alerts (including neutral/regressed paired outcomes, reported in `outcome_classification`); exit `1` (`flagged`) reports fail-closed `E_DIFF_*` alerts (entropy collapse, public-smoke skip, `0`-patch episodes, or invalid traces); exit `2` is invocation/IO/digest error; exit `3` is `input-unsupported`. Each run writes deterministic `run.json`, `nwsp1_episode_diff.json`, and `summary.md` into a fresh `0o700` directory with zero host-local path leaks.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

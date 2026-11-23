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

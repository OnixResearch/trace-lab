# Swarm Core Decision, Scoring & Tool-Timing Specification

## Purpose

Defines the `swarm-core-decision-timing` capability: formal TLA+ modeling and bounded live-trace checking for `swarm-core`'s local-tool execution, speculative decision scoring, epoch progression, and `STALE`-drop race class (fixed in `OnixResearch/rsi-lab` commit `0736fdc6` via `Agent::defer_decision_for_local_tool`).

## Requirements

### Requirement: Formal TLA+ state machine and mode separation

r[tracelab.swarm-core-timing.tla-spec] The repository MUST provide a formal TLA+ specification (`specs/SwarmCoreDecisionTiming.tla`) and explicit model-checking configurations for both `DeferForLocalTool = FALSE` (pre-`0736fdc6` vulnerable speculative scoring) and `DeferForLocalTool = TRUE` (post-`0736fdc6` fixed production mode). The model MUST represent local-tool lifecycle (`Idle -> ToolRunning -> ToolDone`), scoring lifecycle (`None -> ScoringInFlight -> ScoreReady`), task epoch progression, and the safety invariants `NoLocalToolStaleDrop`, `SingleInFlightDecisionPerTask`, and `ToolCompletionNeverLost`. Exhaustive TLC checking MUST produce an explicit `NoLocalToolStaleDrop` counterexample when `DeferForLocalTool = FALSE` and pass all invariants when `DeferForLocalTool = TRUE`.

#### Scenario: Vulnerable speculative scoring races local tool completion
- GIVEN `DeferForLocalTool = FALSE`
- WHEN TLC explores all reachable interleavings
- THEN `NoLocalToolStaleDrop` fails with a finite counterexample (`ToolStart -> ScoreStart -> ToolFinish -> ScoreReturn -> StaleDrop`).

#### Scenario: Fixed deferred scoring prevents local-tool stale drops
- GIVEN `DeferForLocalTool = TRUE`
- WHEN TLC explores all reachable interleavings
- THEN `NoLocalToolStaleDrop`, `SingleInFlightDecisionPerTask`, and `ToolCompletionNeverLost` hold across every reachable state.

### Requirement: Complete bounded trace mapping without silent repair

r[tracelab.swarm-core-timing.mapping] The explicitly selected `swarm-core` trace mapper MUST admit only the bounded, versioned `swarm-core-decision-timing-trace-v1` schema covering `ToolStart`, `ToolFinish`, `ScoreStart`, `ScoreReturn`, `DecisionCommit`, `StaleDrop`, and optional `InboxArrival` events carrying `agent_id`, `task_id`, `epoch`, `ts_ms`, and `mode`. Missing, extra, truncated, out-of-order (`ts_ms`), oversized, or malformed records MUST return `mapping-unsupported` (exit 3). The mapper MUST project observed events verbatim into a complete finite TLA+ behavior without repairing forged epochs, duplicate in-flight scores, or stale decisions.

#### Scenario: Truncated or out-of-order trace rejected before checking
- GIVEN a trace with truncated JSON, extra unknown fields, or decreasing `ts_ms`
- WHEN it is mapped
- THEN mapping fails with `mapping-unsupported` instead of inferring or reordering events.

### Requirement: Deterministic bounded TLA+ behavior and invariant checking

r[tracelab.swarm-core-timing.checker] The driver MUST select exact trace, model, and config bytes by expected lowercase BLAKE3 digests, enforce finite bounds, write outputs to a fresh private directory (`0o700`), and deterministically check `Init`, `TypeOK`, every `Next` transition under the selected `.cfg` `DeferForLocalTool` mode, and the safety invariants `NoLocalToolStaleDrop`, `SingleInFlightDecisionPerTask`, and `ToolCompletionNeverLost`. Output artifacts MUST be byte-identical across repeated runs and contain no host-local path leaks.

#### Scenario: Vulnerable race trace caught deterministically
- GIVEN a trace exhibiting `ToolStart -> ScoreStart -> ToolFinish -> ScoreReturn -> StaleDrop`
- WHEN checked against `SwarmCoreDecisionTiming_vulnerable.cfg`
- THEN the checker exits 1 (`invalid`) and reports a `NoLocalToolStaleDrop` invariant violation; when checked against `SwarmCoreDecisionTiming_fixed.cfg`, the checker exits 1 (`invalid`) on the forbidden speculative `ScoreStart` transition.

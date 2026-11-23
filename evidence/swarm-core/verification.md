# Swarm Core Decision, Scoring & Tool-Timing Verification

<!-- r[verify tracelab.swarm-core-timing.tla-spec] -->
<!-- r[verify tracelab.swarm-core-timing.mapping] -->
<!-- r[verify tracelab.swarm-core-timing.checker] -->

This ledger records the TLA+ TLC model-checking proofs and bounded `trace-lab validate-swarm-core-timing` runs for `specs/SwarmCoreDecisionTiming.tla` (`OnixResearch/rsi-lab` pre-`0736fdc6` commit `a3aaace1` vs post-`0736fdc6` `Agent::defer_decision_for_local_tool` fix verified in `f48eeaa6` `B2-det` and `B3-prod`).

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--locked` preserved)
- `specs/SwarmCoreDecisionTiming.tla` BLAKE3: `ded23da2c6e87c3e7e763e5fd6715085a4cd40aea29654050aa884389aad5fb7`
- `specs/SwarmCoreDecisionTiming_fixed.cfg` BLAKE3: `578a9995b4b76a2644d51d00a6cdbdefd44f668bb5ed7148d33fb20f5e5fa96e`
- `specs/SwarmCoreDecisionTiming_vulnerable.cfg` BLAKE3: `0fac4e9d6c4db0d44bb11544ee3b363f18f6145505b9dc30a8aa6c3f39a6a14b`
- `specs/SwarmCoreDecisionTiming_multitask_fixed.cfg` BLAKE3: `1f301558bb72870942df1b13179f94f6ccf1eb3755512418bc93a1e47d658d26`

## Exhaustive TLC Model Checking (`TLC2 2.19`, `-deadlock -workers 1 -seed 1 -fp 1`)

Each configuration was executed twice into fresh metadata directories and verified byte-identical after normalizing host paths and wall-clock timestamps:

| Config | Mode | TLC Exit | States / Distinct | Verdict | Transcript |
| --- | --- | ---: | --- | --- | --- |
| `SwarmCoreDecisionTiming_vulnerable.cfg` | `DeferForLocalTool = FALSE`, `MaxEpoch = 6` | `12` | `106` / `81` (depth `6`) | **FAIL**: explicit `NoLocalToolStaleDrop` counterexample (`Init -> ToolStart -> ScoreStart -> ToolFinish -> ScoreReturn -> StaleDrop`) | [`tlc_vulnerable.txt`](tlc_vulnerable.txt) (`8d97bbf5…`) |
| `SwarmCoreDecisionTiming_fixed.cfg` | `DeferForLocalTool = TRUE`, `MaxEpoch = 6` | `0` | `750` / `476` (depth `12`) | **PASS** exhaustively across all invariants (`TypeOK`, `NoLocalToolStaleDrop`, `SingleInFlightDecisionPerTask`, `ToolCompletionNeverLost`) | [`tlc_fixed.txt`](tlc_fixed.txt) (`1e591a47…`) |
| `SwarmCoreDecisionTiming_multitask_fixed.cfg` | `DeferForLocalTool = TRUE`, `Tasks = {"t1","t2"}`, `MaxEpoch = 3` | `0` | `12,013` / `4,356` (depth `17`) | **PASS** exhaustively across all multi-task interleavings | [`tlc_multitask_fixed.txt`](tlc_multitask_fixed.txt) (`dc6223f5…`) |

## Bounded CLI Trace Checking (`validate-swarm-core-timing`)

Each arm was executed twice into independent fresh `0o700` directories; `run.json`, `sample.json`, `check.json`, and stdout were verified byte-identical via `cmp` with zero `/home/` path leaks:

| Arm | Source Fixture | Config | Exit | Verdict / Issue | Retained Reports |
| --- | --- | --- | ---: | --- | --- |
| `b3-prod-clean` | `wave_c_0736fdc6_b3_prod_clean.json` (`0736fdc6`) | `fixed.cfg` | `0` | `valid` (`22` states, `0` violations) | [`run.json`](runs/b3-prod-clean/run.json) / [`check.json`](runs/b3-prod-clean/check.json) |
| `b2-det-clean` | `wave_c_0736fdc6_b2_det_clean.json` (`f48eeaa6`) | `fixed.cfg` | `0` | `valid` (`14` states, `0` violations) | [`run.json`](runs/b2-det-clean/run.json) / [`check.json`](runs/b2-det-clean/check.json) |
| `wave-b-vulnerable-vs-vulnerable-cfg` | `wave_b_a3aaace1_cooperative4_vulnerable_race.json` (`a3aaace1`) | `vulnerable.cfg` | `1` | `invalid` / `NoLocalToolStaleDrop` at state `8` (`a0/t1`) | [`run.json`](runs/wave-b-vulnerable-vs-vulnerable-cfg/run.json) / [`check.json`](runs/wave-b-vulnerable-vs-vulnerable-cfg/check.json) |
| `wave-b-vulnerable-vs-fixed-cfg` | `wave_b_a3aaace1_cooperative4_vulnerable_race.json` (`a3aaace1`) | `fixed.cfg` | `1` | `invalid` / `next` (`ScoreStart` forbidden while `ToolRunning` at state `5`) + `NoLocalToolStaleDrop` | [`run.json`](runs/wave-b-vulnerable-vs-fixed-cfg/run.json) / [`check.json`](runs/wave-b-vulnerable-vs-fixed-cfg/check.json) |

## Scope Boundary

This lane checks finite `swarm-core` decision/tool timing behaviors against `SwarmCoreDecisionTiming.tla` and bounded TLC state spaces (`MaxEpoch <= 6`). A valid sample does not prove arbitrary multi-node liveness, network transport safety, or release qualification.

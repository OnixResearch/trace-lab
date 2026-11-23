# Tracing Span & USDT Probe Join Report (`probe-span-join-v1-default`)

- Workload: `rsi-lab-swarm-decision-fixed-workload` | Verdict: **completed** | `join_correctness_passed = true`
- Configuration: `enable_tracing = true` (no-root), `enable_usdt = true` (`status = attached`, `active = true`)
- Conservation: tracing `in=5 == matched(5) + unmatched(0) + skewed(0) + dup(0)` (`exact=true`, `dropped_events=0`); USDT `in=5 == matched(5) + unmatched(0) + skewed(0) + span_mismatch(0) + dup(0)` (`exact=true`)
- Trace sizes: tracing `1261 B` uncompressed / `725 B` compressed (`pure-rust-lz77-window4096-v1`); USDT `942 B` uncompressed / `398 B` compressed
- Overhead: tracing wall delta `+55 ms` (`+4.44%`); USDT wall delta `+108 ms (+8.71%)`

## Joined Agent Steps

| Run ID | Step ID | Status | Failure Class | Tracing Spans | USDT Probes | Join OK |
| --- | --- | --- | --- | --- | --- | --- |
| `run-join-001` | `step-001` | `ok` | `-` | `sp-001` | `pr-001` | `true` |
| `run-join-001` | `step-002` | `ok` | `-` | `sp-002` | `pr-002` | `true` |
| `run-join-001` | `step-003` | `ok` | `-` | `sp-003` | `pr-003` | `true` |
| `run-join-001` | `step-004` | `failed` | `tool_stale_drop` | `sp-004` | `pr-004` | `true` |
| `run-join-001` | `step-005` | `ok` | `-` | `sp-005` | `pr-005` | `true` |

## Scope & Cross-Links

Cross-links `trace-lab#1`, `trace-lab#2`, and `trace-lab#3` without changing their acceptance criteria. No-root `tracing` export is the default-off baseline; elevated USDT/`bpftrace` is strictly optional and a skipped or negative Asahi 16 KiB page-size result remains valid when documented. Aspen `flux-profiler`, ChaosControl `chaoscontrol-trace`, and Mantle `--causal-trace` are cited strictly as separate related work.

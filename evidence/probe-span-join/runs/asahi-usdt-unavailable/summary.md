# Tracing Span & USDT Probe Join Report (`probe-span-join-v1-asahi-usdt-unavailable`)

- Workload: `rsi-lab-swarm-decision-fixed-workload` | Verdict: **completed** | `join_correctness_passed = true`
- Configuration: `enable_tracing = true` (no-root), `enable_usdt = true` (`status = failed_asahi_page_size`, `active = false`)
- Conservation: tracing `in=2 == matched(2) + unmatched(0) + skewed(0) + dup(0)` (`exact=true`, `dropped_events=0`); USDT `in=0 == matched(0) + unmatched(0) + skewed(0) + span_mismatch(0) + dup(0)` (`exact=true`)
- Trace sizes: tracing `673 B` uncompressed / `524 B` compressed (`pure-rust-lz77-window4096-v1`); USDT `0 B` uncompressed / `0 B` compressed
- Overhead: tracing wall delta `+58 ms` (`+4.43%`); USDT wall delta `not active`

## Joined Agent Steps

| Run ID | Step ID | Status | Failure Class | Tracing Spans | USDT Probes | Join OK |
| --- | --- | --- | --- | --- | --- | --- |
| `run-asahi-001` | `step-001` | `ok` | `-` | `sp-asahi-001` | `-` | `true` |
| `run-asahi-001` | `step-002` | `failed` | `tool_stale_drop` | `sp-asahi-002` | `-` | `true` |

## Scope & Cross-Links

Cross-links `trace-lab#1`, `trace-lab#2`, and `trace-lab#3` without changing their acceptance criteria. No-root `tracing` export is the default-off baseline; elevated USDT/`bpftrace` is strictly optional and a skipped or negative Asahi 16 KiB page-size result remains valid when documented. Aspen `flux-profiler`, ChaosControl `chaoscontrol-trace`, and Mantle `--causal-trace` are cited strictly as separate related work.

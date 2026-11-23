# Tracing Span & USDT Probe Join Verification

<!-- r[verify tracelab.probe-span-join.default-off-protocol] -->
<!-- r[verify tracelab.probe-span-join.conservation-and-correctness] -->
<!-- r[verify tracelab.probe-span-join.overhead-and-platform] -->

This ledger records the bounded, default-off no-root Rust `tracing` span join and optional elevated Oxide `usdt`/`bpftrace` probe join runs for `OnixResearch/trace-lab#4`.

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--offline --locked` preserved)
- `fixtures/probe-span-join/default_join.json` BLAKE3: `d26fbf1cf0881f819c06e35ea00f5390cd30534f17e26e826c780d707bda725f`
- `fixtures/probe-span-join/asahi_usdt_unavailable.json` BLAKE3: `2464d82b914817a106b0a391c39ee5d8a5303b70d2bfb0709d8618410abae49a`

## Bounded CLI Runs (`probe-span-join`)

Each configuration was executed twice into independent fresh `0o700` directories; all artifacts and stdout were verified byte-identical via `cmp` with zero `/home/` path leaks:

| Run | Flags & Fixture | Exit | Verdict | Key Results | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `default-off-control` | no flags | `0` | `capture-disabled` | `tracing_export_enabled = false`, `usdt_probes_enabled = false` | [`run.json`](runs/default-off-control/run.json) |
| `default-no-root-tracing` | `--enable-tracing`, `default_join.json` | `0` | `completed` | No-root baseline: `5/5` tracing spans matched & conserved, known failed step `step-004` aligned, USDT skipped cleanly | [`run.json`](runs/default-no-root-tracing/run.json) / [`join_report.json`](runs/default-no-root-tracing/join_report.json) / [`tracing_spans.pftrace.json`](runs/default-no-root-tracing/tracing_spans.pftrace.json) / [`summary.md`](runs/default-no-root-tracing/summary.md) |
| `default-tracing-and-usdt` | `--enable-tracing --enable-usdt`, `default_join.json` | `0` | `completed` | `5/5` tracing spans + `5/5` USDT probes matched & conserved; `join_correctness_passed = true` on `step-004` (`tool_stale_drop`) | [`run.json`](runs/default-tracing-and-usdt/run.json) / [`join_report.json`](runs/default-tracing-and-usdt/join_report.json) / [`tracing_spans.pftrace.json`](runs/default-tracing-and-usdt/tracing_spans.pftrace.json) / [`summary.md`](runs/default-tracing-and-usdt/summary.md) |
| `asahi-usdt-unavailable` | `--enable-tracing --enable-usdt`, `asahi_usdt_unavailable.json` | `0` | `completed` | Negative Asahi 16 KiB page-size USDT result documented (`usdt_active = false`); no-root tracing join remains valid (`2/2` matched) | [`run.json`](runs/asahi-usdt-unavailable/run.json) / [`join_report.json`](runs/asahi-usdt-unavailable/join_report.json) / [`tracing_spans.pftrace.json`](runs/asahi-usdt-unavailable/tracing_spans.pftrace.json) / [`summary.md`](runs/asahi-usdt-unavailable/summary.md) |

## Adversarial Guards Verified

Unit (`src/probe_join/tests.rs`) and CLI (`tests/probe_span_join_cli.rs`) suites verify:

- **Strict failed-step join correctness**: missing tracing span on a known failed step (`failed-step-join-mismatch`), duplicate `span_id` / `probe_id` / `(run_id, step_id)` (`duplicate-join-id`), clock skew beyond `max_allowed_clock_skew_ns` (`clock-skew-exceeded`), and USDT `span_id`/`thread_id` mismatch (`usdt-span-id-mismatch`) all exit `1` (`invalid`) with exact span/probe conservation preserved.
- **Default-off & no-root policy**: omitting flags writes `capture-disabled` (exit `0`); `root_required_for_default = true` or `default_off = false` exits `1` (`policy-violation`).
- **Strict JSON guards**: duplicate keys, unknown fields, and `/home/` leaks exit `3`.

## Scope Boundary & Cross-Links

Cross-links `trace-lab#1`, `trace-lab#2`, and `trace-lab#3` without changing their acceptance criteria. No-root `tracing` export is the default-off baseline; elevated USDT/`bpftrace` is strictly optional. Aspen `flux-profiler`, ChaosControl `chaoscontrol-trace`, and Mantle `--causal-trace` are cited strictly as separate related work, and global subscribers remain host-owned outside Animus core.

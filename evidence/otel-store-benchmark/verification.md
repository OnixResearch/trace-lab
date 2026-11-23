# Self-Hosted OpenTelemetry GenAI Store & Storage-Layout Benchmark Verification

<!-- r[verify tracelab.otel-store-benchmark.mapping] -->
<!-- r[verify tracelab.otel-store-benchmark.layout-comparison] -->
<!-- r[verify tracelab.otel-store-benchmark.search-latency] -->

This ledger records the bounded, default-off local self-hosted OpenTelemetry GenAI store round-trip and Layout A vs Layout B storage-arm benchmark runs for `OnixResearch/trace-lab#3`, pinning `open-telemetry/semantic-conventions-genai@v1.37.0-dev`, `rsi-lab` (`7a4090bc`), and `animus` (`365b0ee6`).

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--offline --locked` preserved)
- `fixtures/otel-store-benchmark/default_sample.json` BLAKE3: `bc203ad650eb33b2c4d86ab5250ee1eb653b18cf8a92b946c3bb89ec775cc897`
- `fixtures/otel-store-benchmark/lossless_within_cap_sample.json` BLAKE3: `8448b1e990e0e46b73041586a8df03ba665f89b4f0155aef9c8ef334486367bc`

## Bounded CLI Runs (`otel-store-benchmark`)

Each fixture was executed twice into independent fresh `0o700` directories; all artifacts and stdout were verified byte-identical via `cmp` with zero `/home/` path leaks:

| Run | Store Under Test | Exit | Verdict | Key Results | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `default-sample` | `phoenix_self_host` (`127.0.0.1:6006`) | `0` | `completed` | `11/12` spans ingested (`1` dropped), `5` truncated above `1200 B` cap (`issue_1_full_trial_bodies_recoverable = false`), `12/12` Layout B byte-for-byte rebuild exact, raw `A/B = 1.1543x`, LZ77 compressed `A/B = 0.5034x`, `4/4` query hit-set parity | [`run.json`](runs/default-sample/run.json) / [`otel_benchmark.json`](runs/default-sample/otel_benchmark.json) / [`otlp_spans.json`](runs/default-sample/otlp_spans.json) / [`layout_b_manifest.json`](runs/default-sample/layout_b_manifest.json) / [`summary.md`](runs/default-sample/summary.md) |
| `lossless-within-cap` | `langfuse_self_host` (`127.0.0.1:3000`) | `0` | `completed` | `2/2` spans ingested (`0` dropped), `0` truncated under `65536 B` cap (`issue_1_full_trial_bodies_recoverable = true`), `2/2` Layout B byte-for-byte rebuild exact | [`run.json`](runs/lossless-within-cap/run.json) / [`otel_benchmark.json`](runs/lossless-within-cap/otel_benchmark.json) / [`otlp_spans.json`](runs/lossless-within-cap/otlp_spans.json) / [`layout_b_manifest.json`](runs/lossless-within-cap/layout_b_manifest.json) / [`summary.md`](runs/lossless-within-cap/summary.md) |

## Adversarial Guards Verified

Unit (`src/otel/tests.rs`) and CLI (`tests/otel_store_benchmark_cli.rs`) suites verify:

- **Zero hosted SaaS**: `langfuse_cloud`, `phoenix_cloud`, `langsmith`, `judgment_cloud`, `hosted_saas_used = true`, or any non-loopback endpoint (e.g. `https://cloud.langfuse.com/api/public/otel`) is rejected (`hosted-saas-forbidden`).
- **Exact Layout B rebuild & lossless compression**: every call's input rebuilt from content-addressed BLAKE3 references is compared byte-for-byte against Layout A without silent repair, and `pure-rust-lz77-window4096-v1` is round-trip decompressed and verified.
- **Strict JSON guards**: duplicate JSON keys, unknown fields, and `/home/` path leaks exit `3` (`input-unsupported`).

## Scope Boundary

No hosted SaaS is used. Vendor and third-party claims (Anthropic, Langfuse, Phoenix, Elastic, Dynatrace, stretchcloud, and JudgmentLabs 70x/50x/25-40x figures) are quoted strictly as non-gating context; no public TrajectoryStore spec or repository existed on 22 Nov 2026. This lane does not alter `trace-lab#1` or `trace-lab#2`.

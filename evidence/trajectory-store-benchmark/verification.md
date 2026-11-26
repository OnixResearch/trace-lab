# Reference-Linked TrajectoryStore Storage & Search Benchmark Verification

<!-- r[verify tracelab.trajectory-store.default-off] -->
<!-- r[verify tracelab.trajectory-store.reconstruction] -->
<!-- r[verify tracelab.trajectory-store.search-parity] -->

This ledger records the bounded, default-off benchmark runs for `OnixResearch/trace-lab#7`, comparing content-addressed, ancestor-linked `TrajectoryStore` deduplication against full-span OpenTelemetry GenAI (`gen_ai.*`) and append-only JSONL controls on deterministic 200+ turn multi-branch coding-agent trajectories.

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--offline --locked` preserved)
- `fixtures/trajectory-store-benchmark/default_220_turns.json` BLAKE3: `f1e8f8fe7da1f1cf1b606780dbf4dea9bb9721576f37bb709607a2a3bef9a9ac`
- `fixtures/trajectory-store-benchmark/branch_heavy_240_turns.json` BLAKE3: `974ee4f0768e0a2b2d1d8e226bcfbb12e09aac8a97e6b35efa7370e3cab6c535`

## Bounded CLI Runs (`compare-trajectory-store` on `spark-e442`)

Each configuration was executed twice into independent fresh `0o700` directories; all deterministic artifacts (`run.json`, `trajectory_comparison.json`, `trajectory_store_manifest.json`, `summary.md`) and stdout were verified byte-identical via `cmp` with zero host-local path leaks. Live wall-clock timings (`ingestion_wall_us`, `reconstruction_wall_us`, `search_latency_stats_us`) are emitted separately in `timing_telemetry.json`.

| Run | Flags & Fixture | Exit | Verdict | Key Results | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `default-off-control` | no `--enable-benchmark` | `0` | `benchmark-disabled` | `default_off = true`, `enabled = false`, `total_calls = 0`, `reconstructed_calls = 0` | [`run.json`](runs/default-off-control/run.json) |
| `default-220-turns` | `--enable-benchmark`, `default_220_turns.json` | `0` | `completed` | `220/220` exact SHA-256/BLAKE3/byte-for-byte prompt rebuild (`0` mismatches); OTel `11,250,962 B` vs TrajectoryStore data `244,088 B` (`46.09x`) / data+index `750,641 B` (`14.99x`) vs JSONL `165,740 B`; `8/8` query origin & context hit-set parity (`median`: TS `174.5 us`, JSONL `372.0 us`, OTel `18,914.0 us`); `4/4` negative controls passed | [`run.json`](runs/default-220-turns/run.json) / [`trajectory_comparison.json`](runs/default-220-turns/trajectory_comparison.json) / [`trajectory_store_manifest.json`](runs/default-220-turns/trajectory_store_manifest.json) / [`summary.md`](runs/default-220-turns/summary.md) / [`timing_telemetry.json`](runs/default-220-turns/timing_telemetry.json) |
| `branch-heavy-240-turns` | `--enable-benchmark`, `branch_heavy_240_turns.json` | `0` | `completed` | `240/240` exact SHA-256/BLAKE3/byte-for-byte prompt rebuild (`0` mismatches); OTel `12,217,382 B` vs TrajectoryStore data `264,767 B` (`46.14x`) / data+index `807,266 B` (`15.13x`) vs JSONL `178,618 B`; `4/4` query origin & context hit-set parity (`median`: TS `177.5 us`, JSONL `476.5 us`, OTel `37,083.5 us`); `4/4` negative controls passed | [`run.json`](runs/branch-heavy-240-turns/run.json) / [`trajectory_comparison.json`](runs/branch-heavy-240-turns/trajectory_comparison.json) / [`trajectory_store_manifest.json`](runs/branch-heavy-240-turns/trajectory_store_manifest.json) / [`summary.md`](runs/branch-heavy-240-turns/summary.md) / [`timing_telemetry.json`](runs/branch-heavy-240-turns/timing_telemetry.json) |

## Adversarial Guards & Negative Controls Verified

Unit (`src/trajectory_store/tests.rs`) and CLI (`tests/trajectory_store_benchmark_cli.rs`) suites verify:

- **Default-off enforcement**: `TrajectoryStoreConfig::default().enabled == false`; omitting `--enable-benchmark` exits `0` with `benchmark-disabled` and `0` calls ingested; `default_off = false`, `production_capture_enabled = true`, or `hosted_saas_used = true` exits `1`.
- **Dangling reference, tampered digest & missing-turn catches**: cloned store fault-injection controls verify `Err("dangling-node-reference")`, `Err("corrupted-node-digest")`, `Err("dangling-parent-call")`, and ground-truth SHA-256 mismatch detection on dropped turn messages.
- **Exact bit-for-bit reconstruction & lossless compression**: pure-Rust FIPS 180-4 SHA-256, BLAKE3, and direct canonical byte checks match `220/220` and `240/240` calls with `0` mismatches, and `pure-rust-lz77-window4096-v1` round-trips cleanly across all three stores.
- **Strict input guards**: duplicate JSON keys, unknown fields, invalid Thompson NFA regex patterns, `< 200` turn horizons, and host-path leaks are rejected deterministically.

## Scope Boundary & Non-Gating Claims

Judgment Labs' TrajectoryStore claims (~70x smaller storage and 25–40x faster keyword search on 200+ turn runs; X post `2123879082475831602`, 2026-11-20) are recorded strictly as unverified third-party author claims and are NOT lab acceptance gates. Notice that on compact per-turn messages, `TrajectoryStore` data+hash-link framing (`244,088 B`) is larger than unindexed append-only JSONL (`165,740 B`) while achieving `46.09x` data reduction (`14.99x` including inverted token/trigram indices) versus full-span OTel GenAI (`11,250,962 B`).

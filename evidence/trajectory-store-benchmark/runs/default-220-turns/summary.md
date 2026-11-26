# Reference-Linked TrajectoryStore Benchmark (`trajectory-store-220-turn-default`)

- Policy: `default_off = true`, `enabled = true`, `production_capture_enabled = false`, `hosted_saas_used = false`
- Workload: `220 turns`, `5 branches`, `1 runs` (`aarch64-linux NixOS (spark-e442)`)
- Bit-for-bit prompt reconstruction: `220/220` calls exact (`SHA-256 = 220`, `BLAKE3 = 220`, `mismatches = 0`)

## On-Disk Serialized Storage & Dedup Comparison

| Store | Raw Bytes | Compressed Bytes (`pure-rust-lz77-window4096-v1`) | Ratio vs TrajectoryStore (Data Raw) |
| --- | ---: | ---: | ---: |
| Full-Span OTel GenAI | 11250962 | 2302797 | 46.09x |
| Append-Only JSONL | 165740 | 31573 | 0.68x |
| TrajectoryStore (Data Only) | 244088 | 96405 | 1.00x |
| TrajectoryStore (Data + Index) | 750641 | 375582 | 3.08x (vs OTel: 14.99x) |

- Ingestion accounting: `messages_ingested = 470`, `unique_nodes = 447`, `dedup_hits = 23` (`4.89%`), `links_written = 689`, `index_tokens = 857`, `index_trigrams = 4531`, `index_postings = 95950`, `lossless_lz77_round_trip = true`

## Keyword, Substring & Regex Search Scan Comparison

| Query | Kind | Origin Hits | Context Hits | Parity | OTel Scan (B) | JSONL Scan (B) | TrajectoryStore Scan (B) | OTel/TS Scan Ratio |
| --- | --- | ---: | ---: | --- | ---: | ---: | ---: | ---: |
| `q-01-kw-quorum` | `keyword` | 2 | 202 | `true` | 11250742 | 165520 | 712 | 15801.60x |
| `q-02-kw-stale-drop` | `keyword` | 3 | 125 | `true` | 11250742 | 165520 | 884 | 12727.08x |
| `q-03-kw-lockfile` | `keyword` | 2 | 116 | `true` | 11250742 | 165520 | 701 | 16049.56x |
| `q-04-sub-branch-alpha` | `substring` | 50 | 175 | `true` | 11250742 | 165520 | 37566 | 299.49x |
| `q-05-sub-branch-delta` | `substring` | 30 | 30 | `true` | 11250742 | 165520 | 28536 | 394.26x |
| `q-06-re-err-code` | `regex` | 2 | 168 | `true` | 11250742 | 165520 | 645 | 17443.01x |
| `q-07-re-patch-ver` | `regex` | 3 | 202 | `true` | 11250742 | 165520 | 5848 | 1923.86x |
| `q-08-re-step-range` | `regex` | 11 | 75 | `true` | 11250742 | 165520 | 32317 | 348.14x |

## Executable Negative Controls

- `default_off_config_enforced` (`passed = true`): expected `benchmark-disabled (0 calls ingested)`, observed `enabled=false, total_calls=0`
- `dangling_node_reference_detected` (`passed = true`): expected `Err(dangling-node-reference)`, observed `Err(dangling-node-reference)`
- `corrupted_node_digest_detected` (`passed = true`): expected `Err(corrupted-node-digest)`, observed `Err(corrupted-node-digest)`
- `missing_turn_reconstruction_caught` (`passed = true`): expected `Err(dangling-parent-call) + sha256_mismatch`, observed `missing_ancestor=Err(dangling-parent-call), sha256_mismatch_caught=true`

## Telemetry Separation & Non-Gating Claims

Live wall-clock timings (`ingestion_wall_us`, `reconstruction_wall_us`, and per-query `search_latency_us`) are emitted separately in `timing_telemetry.json` so all deterministic report artifacts remain byte-identical across repeated runs. Judgment Labs' TrajectoryStore claims (~70x smaller storage, 25-40x faster search) are cited strictly as unverified third-party claims, never acceptance targets.

# Reference-Linked TrajectoryStore Benchmark (`trajectory-store-240-turn-branch-heavy`)

- Policy: `default_off = true`, `enabled = true`, `production_capture_enabled = false`, `hosted_saas_used = false`
- Workload: `240 turns`, `7 branches`, `1 runs` (`aarch64-linux NixOS (spark-e442)`)
- Bit-for-bit prompt reconstruction: `240/240` calls exact (`SHA-256 = 240`, `BLAKE3 = 240`, `mismatches = 0`)

## On-Disk Serialized Storage & Dedup Comparison

| Store | Raw Bytes | Compressed Bytes (`pure-rust-lz77-window4096-v1`) | Ratio vs TrajectoryStore (Data Raw) |
| --- | ---: | ---: | ---: |
| Full-Span OTel GenAI | 12217382 | 2105123 | 46.14x |
| Append-Only JSONL | 178618 | 33825 | 0.67x |
| TrajectoryStore (Data Only) | 264767 | 103136 | 1.00x |
| TrajectoryStore (Data + Index) | 807266 | 401369 | 3.05x (vs OTel: 15.13x) |

- Ingestion accounting: `messages_ingested = 523`, `unique_nodes = 489`, `dedup_hits = 34` (`6.50%`), `links_written = 762`, `index_tokens = 867`, `index_trigrams = 4411`, `index_postings = 102505`, `lossless_lz77_round_trip = true`

## Keyword, Substring & Regex Search Scan Comparison

| Query | Kind | Origin Hits | Context Hits | Parity | OTel Scan (B) | JSONL Scan (B) | TrajectoryStore Scan (B) | OTel/TS Scan Ratio |
| --- | --- | ---: | ---: | --- | ---: | ---: | ---: | ---: |
| `q-01-kw-quarantine` | `keyword` | 1 | 205 | `true` | 12217142 | 178378 | 348 | 35106.73x |
| `q-02-sub-perfetto` | `substring` | 1 | 122 | `true` | 12217142 | 178378 | 1840 | 6639.75x |
| `q-03-re-probe-event` | `regex` | 3 | 205 | `true` | 12217142 | 178378 | 2961 | 4126.02x |
| `q-04-re-branch-ef` | `regex` | 55 | 55 | `true` | 12217142 | 178378 | 61725 | 197.93x |

## Executable Negative Controls

- `default_off_config_enforced` (`passed = true`): expected `benchmark-disabled (0 calls ingested)`, observed `enabled=false, total_calls=0`
- `dangling_node_reference_detected` (`passed = true`): expected `Err(dangling-node-reference)`, observed `Err(dangling-node-reference)`
- `corrupted_node_digest_detected` (`passed = true`): expected `Err(corrupted-node-digest)`, observed `Err(corrupted-node-digest)`
- `missing_turn_reconstruction_caught` (`passed = true`): expected `Err(dangling-parent-call) + sha256_mismatch`, observed `missing_ancestor=Err(dangling-parent-call), sha256_mismatch_caught=true`

## Telemetry Separation & Non-Gating Claims

Live wall-clock timings (`ingestion_wall_us`, `reconstruction_wall_us`, and per-query `search_latency_us`) are emitted separately in `timing_telemetry.json` so all deterministic report artifacts remain byte-identical across repeated runs. Judgment Labs' TrajectoryStore claims (~70x smaller storage, 25-40x faster search) are cited strictly as unverified third-party claims, never acceptance targets.

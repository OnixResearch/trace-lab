# Self-Hosted OTel GenAI Store Benchmark (`otel-store-benchmark-v1-default`)

- Store under test: `phoenix_self_host` (`arize-phoenix-self-host@v8.12.0`) at `http://127.0.0.1:6006/v1/traces` (`native_layout_b_supported = false`)
- Semantic conventions pin: `open-telemetry/semantic-conventions-genai@v1.37.0-dev` | Hardware: `x86_64-linux NixOS (aspen3, Linux 6.18.60)`
- Ingestion accounting: `exported = 12`, `ingested = 11`, `dropped = 1` (`drop_rate = 0.0833`)
- Large-body cap (`1200 B`): `truncated_records = 5`, `issue_1_full_trial_bodies_recoverable = false`

## Storage-Layout Arm (Layout A Full Context vs Layout B Content-Addressed)

- Compression: `pure-rust-lz77-window4096-v1` (`lossless_round_trip = true`)
- Raw bytes: Layout A `15994 B` vs Layout B `13856 B` (`1.15x`), Local JSONL `4666 B`
- Compressed bytes: Layout A `3034 B` vs Layout B `6027 B` (`0.50x`), Local JSONL `2534 B`
- Byte-for-byte call input rebuild: `12/12` exact (`mismatches = 0`)

| Run | Source | Turns | Layout A Raw (B) | Layout B Raw (B) | Raw Ratio | Layout A Comp (B) | Layout B Comp (B) | Comp Ratio |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `otel-animus-003` | `animus_session_export` | 2 | 1061 | 1480 | 0.72x | 567 | 862 | 0.66x |
| `otel-harbor-002` | `rsi_lab_harbor_receipt` | 2 | 1168 | 1547 | 0.76x | 654 | 950 | 0.69x |
| `otel-rsi-multi-001` | `rsi_lab_jsonl` | 8 | 13765 | 10871 | 1.27x | 2308 | 4059 | 0.57x |

## Pre-Declared Keyword Search Comparison

| Query | Keyword | Hits | Layout A Scan (B) | Layout B Scan (B) | Scan Ratio | Store Latency (us) | Local JSONL (us) | Layout B (us) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `q-01-stale-drop` | `stale_decision_drop` | 1 | 15982 | 3657 | 4.37x | 4820 | 640 | 410 |
| `q-02-schema-parse` | `schema_parse_error` | 1 | 15982 | 3657 | 4.37x | 4510 | 590 | 385 |
| `q-03-animus-redaction` | `redaction` | 1 | 15982 | 3657 | 4.37x | 4690 | 615 | 395 |
| `q-04-quorum` | `quorum` | 1 | 15982 | 3657 | 4.37x | 5120 | 660 | 420 |

## Non-Gating Claims & Scope Boundary

Hosted SaaS (Langfuse Cloud, Phoenix Cloud, LangSmith, Judgment Cloud) is excluded. Third-party claims (including JudgmentLabs 70x/50x/25-40x figures) are non-gating context only; a slower or lossier store is a complete result. This measurement does not change `trace-lab#1` or `trace-lab#2` acceptance.

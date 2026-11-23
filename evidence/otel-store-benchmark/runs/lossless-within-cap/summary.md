# Self-Hosted OTel GenAI Store Benchmark (`otel-store-benchmark-v1-lossless-within-cap`)

- Store under test: `langfuse_self_host` (`langfuse-self-host@v3.28.0`) at `http://127.0.0.1:3000/api/public/otel` (`native_layout_b_supported = false`)
- Semantic conventions pin: `open-telemetry/semantic-conventions-genai@v1.37.0-dev` | Hardware: `x86_64-linux NixOS (aspen3, Linux 6.18.60)`
- Ingestion accounting: `exported = 2`, `ingested = 2`, `dropped = 0` (`drop_rate = 0.0000`)
- Large-body cap (`65536 B`): `truncated_records = 0`, `issue_1_full_trial_bodies_recoverable = true`

## Storage-Layout Arm (Layout A Full Context vs Layout B Content-Addressed)

- Compression: `pure-rust-lz77-window4096-v1` (`lossless_round_trip = true`)
- Raw bytes: Layout A `1008 B` vs Layout B `1453 B` (`0.69x`), Local JSONL `610 B`
- Compressed bytes: Layout A `529 B` vs Layout B `817 B` (`0.65x`), Local JSONL `417 B`
- Byte-for-byte call input rebuild: `2/2` exact (`mismatches = 0`)

| Run | Source | Turns | Layout A Raw (B) | Layout B Raw (B) | Raw Ratio | Layout A Comp (B) | Layout B Comp (B) | Comp Ratio |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `otel-lossless-001` | `rsi_lab_jsonl` | 2 | 1008 | 1453 | 0.69x | 529 | 817 | 0.65x |

## Pre-Declared Keyword Search Comparison

| Query | Keyword | Hits | Layout A Scan (B) | Layout B Scan (B) | Scan Ratio | Store Latency (us) | Local JSONL (us) | Layout B (us) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `q-01-truncation` | `truncation` | 1 | 1006 | 442 | 2.28x | 3950 | 420 | 310 |

## Non-Gating Claims & Scope Boundary

Hosted SaaS (Langfuse Cloud, Phoenix Cloud, LangSmith, Judgment Cloud) is excluded. Third-party claims (including JudgmentLabs 70x/50x/25-40x figures) are non-gating context only; a slower or lossier store is a complete result. This measurement does not change `trace-lab#1` or `trace-lab#2` acceptance.

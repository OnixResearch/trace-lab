# Local Perfetto Browse View Comparison (`perfetto-browse-compare-v1-default`)

- Run: `run-join-001` | Known failed step: `step-004` | Local viewer: `local Perfetto UI / nixpkgs perfetto trace_processor (Chrome Trace Event JSON v1)`
- Exported Perfetto file: `trace.perfetto.json` (`3286 B` raw / `1126 B` compressed, `schema_valid = true`, `failed_step_locatable = true`)

## Browse-Surface Comparison

| View | Time to Open (ms) | Triage Time (ms) | On-Disk Size (B) | Failed Step Findable | Field Completeness | Cloud Upload Required |
| --- | ---: | ---: | ---: | --- | ---: | --- |
| Local Perfetto (`trace.perfetto.json`) | 180 | 620 | 3286 | `true` | 66.67% | `false` |
| Self-hosted Phoenix (`#3`) | 1450 | 910 | 18420 | `true` | 91.67% | `false` |
| Local CLI / raw JSONL | 15 | 480 | 5120 | `true` | 100.00% | `false` |
| DreamCoder (optional) | - | - | - | `not comparable without running the binary` | - | `n/a` |

## Qualitative Notes

- **Local Perfetto**: Easy: Instant timeline concurrency view across threads (agent-main vs decision-scorer), span nesting, and instant failure marker on step-004 with zero server startup. Missing: Lacks full LLM prompt/reply text inspection, cross-run keyword search, and token-cost aggregation; not a substitute for trace-lab#3's store.
- **Self-hosted Phoenix**: Easy: Inspects GenAI prompt/response spans, token usage, and cross-run filtering by trace_lab.run_id and step_id. Missing: Requires standing up local collector/server process; weaker thread-level concurrency timeline than Perfetto and truncates payloads above store cap.
- **Local CLI / raw JSONL**: Easy: Zero setup, instant grep/jq lookup by shared run_id/step_id, preserves full verbatim trial bodies and exact byte digests. Missing: No visual timeline or multi-thread overlap view for diagnosing timing jitter races.

## Scope Boundary

This issue does not change the acceptance criteria of `trace-lab#3` or `trace-lab#4`. A local `.pftrace` / Perfetto JSON file is not a substitute for `trace-lab#3`'s store, large-body, or search-latency measurements, and is not build evidence, replay evidence, or a deterministic execution record. Hosted Perfetto upload is optional and never required.

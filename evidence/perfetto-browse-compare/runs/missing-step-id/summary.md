# Local Perfetto Browse View Comparison (`perfetto-browse-compare-v1-missing-step-id`)

- Run: `run-missing-step-002` | Known failed step: `step-004` | Local viewer: `local Perfetto UI / nixpkgs perfetto trace_processor (Chrome Trace Event JSON v1)`
- Exported Perfetto file: `trace.perfetto.json` (`1320 B` raw / `735 B` compressed, `schema_valid = true`, `failed_step_locatable = false`)

## Browse-Surface Comparison

| View | Time to Open (ms) | Triage Time (ms) | On-Disk Size (B) | Failed Step Findable | Field Completeness | Cloud Upload Required |
| --- | ---: | ---: | ---: | --- | ---: | --- |
| Local Perfetto (`trace.perfetto.json`) | 170 | 1400 | 1320 | `false` | 58.33% | `false` |
| Self-hosted Phoenix (`#3`) | 1420 | 1800 | 4200 | `false` | 83.33% | `false` |
| Local CLI / raw JSONL | 12 | 420 | 1950 | `true` | 100.00% | `false` |
| DreamCoder (optional) | - | - | - | `not comparable without running the binary` | - | `n/a` |

## Qualitative Notes

- **Local Perfetto**: Easy: Failure marker visible on timeline. Missing: Shared step_id was omitted on the tracing span, so reviewer cannot locate step-004 by id.
- **Self-hosted Phoenix**: Easy: Run-level trace searchable. Missing: Shared step_id also absent from span attributes.
- **Local CLI / raw JSONL**: Easy: Agent JSONL still retains step-004 directly. Missing: No timeline view.

## Scope Boundary

This issue does not change the acceptance criteria of `trace-lab#3` or `trace-lab#4`. A local `.pftrace` / Perfetto JSON file is not a substitute for `trace-lab#3`'s store, large-body, or search-latency measurements, and is not build evidence, replay evidence, or a deterministic execution record. Hosted Perfetto upload is optional and never required.

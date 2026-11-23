# Factory Health Capture Report (`factory-health-capture-v1-partial-telemetry`)

- Verdict: **completed** (`default_off = true`, `production_capture_enabled = false`, `kiln_receipt_scope_preserved = true`)
- Bounded runs: **2** (`merged = 1`, `failed = 0`, `abandoned = 0`, `open = 1`)
- Redaction & lossless round-trip: `verified = 2/2`, `mismatches = 0`, `redactions = 0` (`paths = 0`, `secrets = 0`, `pii = 0`), `unredacted_leaks = 0`

## Factory Health Metrics (Non-Gating)

| Metric | Computable Runs | Summary | Missing-Data Runs |
| --- | ---: | --- | --- |
| Time-to-merge | 0 | insufficient data | run-partial-001 (missing_merge_receipt), run-partial-002 (unmerged_run) |
| Token spend vs merge | 1 | total=13400, merged=0, non_merged=13400, tokens/merge=n/a | run-partial-001 (missing_token_telemetry) |
| Ideation-to-merge | 0 | insufficient data | run-partial-001 (missing_merge_receipt), run-partial-002 (unmerged_run) |
| Incident counts | 1 | total=0, per_merge=n/a | run-partial-001 (missing_incident_audit) |
| Human review effort | 1 | min=6m, median=6m, mean=6m, max=6m | run-partial-001 (missing_human_review_telemetry) |

## Capture Overhead

- Runtime: baseline `16900 ms` -> capture-enabled `17230 ms` (`+330 ms`, `+1.95%`)
- Storage: raw bodies `421 B`, redacted bodies `421 B`, searchable retained store `4643 B` (`2321.50 B/run`)

## Scope & Non-Gating Claims

Huntley's (10 Nov 2026) factory-health metrics and Siegel's (18 Oct 2026) LLM-proxy claims are quoted strictly as unverified starting points, not acceptance gates. This lane stays strictly default-off and local, excludes closed-source DreamCoder and unreviewed Songe/`skill-distill` formats, leaves `kiln#56` and `kiln#91` untouched, and does not alter `trace-lab#1` or `trace-lab#3`.

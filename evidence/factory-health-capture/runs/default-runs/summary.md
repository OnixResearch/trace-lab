# Factory Health Capture Report (`factory-health-capture-v1-default`)

- Verdict: **completed** (`default_off = true`, `production_capture_enabled = false`, `kiln_receipt_scope_preserved = true`)
- Bounded runs: **6** (`merged = 4`, `failed = 1`, `abandoned = 1`, `open = 0`)
- Redaction & lossless round-trip: `verified = 6/6`, `mismatches = 0`, `redactions = 2` (`paths = 0`, `secrets = 1`, `pii = 1`), `unredacted_leaks = 0`

## Factory Health Metrics (Non-Gating)

| Metric | Computable Runs | Summary | Missing-Data Runs |
| --- | ---: | --- | --- |
| Time-to-merge | 4 | min=1200000ms, median=1650000ms, mean=1650000ms, p95=2100000ms, max=2100000ms | run-animus-006 (unmerged_run), run-harbor-004 (unmerged_run) |
| Token spend vs merge | 5 | total=138300, merged=98200, non_merged=40100, tokens/merge=34575.00 | run-animus-006 (missing_token_telemetry) |
| Ideation-to-merge | 3 | min=1800000ms, median=2700000ms, mean=2500000ms, p95=3000000ms, max=3000000ms | run-animus-006 (unmerged_run), run-harbor-003 (missing_ideation_ts), run-harbor-004 (unmerged_run) |
| Incident counts | 5 | total=2, per_merge=0.5000 | run-animus-006 (missing_incident_audit) |
| Human review effort | 4 | min=9m, median=13.5m, mean=13.5m, max=18m | run-animus-006 (missing_human_review_telemetry), run-harbor-004 (missing_human_review_telemetry) |

## Capture Overhead

- Runtime: baseline `98200 ms` -> capture-enabled `100090 ms` (`+1890 ms`, `+1.92%`)
- Storage: raw bodies `1569 B`, redacted bodies `1550 B`, searchable retained store `13132 B` (`2188.67 B/run`)

## Scope & Non-Gating Claims

Huntley's (10 Nov 2026) factory-health metrics and Siegel's (18 Oct 2026) LLM-proxy claims are quoted strictly as unverified starting points, not acceptance gates. This lane stays strictly default-off and local, excludes closed-source DreamCoder and unreviewed Songe/`skill-distill` formats, leaves `kiln#56` and `kiln#91` untouched, and does not alter `trace-lab#1` or `trace-lab#3`.

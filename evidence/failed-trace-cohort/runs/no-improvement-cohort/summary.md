# Failed-Trace Cohort Benchmark Summary

- **Experiment ID**: `failed-trace-cohort-v1-no-improvement`
- **Verdict**: `completed`
- **Default-Off / Production Capture**: `default_off=true`, `production_capture_enabled=false`
- **Eval Suite**: `frozen-heldout-suite-v1` (declared BLAKE3 `7a8d5697e528bd30d72e29bb6f189293f74a8660244190be779dd831efa970f6`, computed `7a8d5697e528bd30d72e29bb6f189293f74a8660244190be779dd831efa970f6`)
- **Pre-Declared Budget**: `max_train_examples=64`, `max_train_tokens=128000`, `max_train_steps=40`, `max_wall_time_ms=600000`
- **Pinned Commits**: `animus@365b0ee6`, `rsi_lab@7a4090bc`, `trace_lab@4bafcd3e`
- **Replay Boundary**: Replays are outcome-stable rather than byte-identical trace-reproducible (OnixResearch/rsi-lab#60).

## Protocol Integrity Checks

- Trace-level & repeat-request split isolation: `true` (`train=3`, `val=0`, `test=0`, `eval_cases=12`, `quarantined_rows=0`)
- Matched budget verified: `true`
- Frozen held-out eval suite matched: `true`

## Separated Arm Metrics (Exact Full Denominators)

| Arm | Denominator (`parsed/unparsed/timeout/err/skip`) | Format Validity | Independent Check Pass | Parsed-But-Wrong | Model Judge Accept (Non-Gating) | Gen Time ms (`med/mean/p95`) | Repeated Failure Rate |
| --- | --- | --- | --- | ---: | --- | --- | --- |
| `no-trace-control` | `12` (`9/1/1/0/1`) | 75.00% (9/12) | 58.33% (7/12) | 2 | 66.67% (8/12) (FP=1) | `1395.0 / 2473.750 / 15000` | 25.00% (3/12) |
| `failed-trace-curated` | `12` (`10/1/0/0/1`) | 83.33% (10/12) | 58.33% (7/12) | 3 | 75.00% (9/12) (FP=2) | `1165.0 / 1105.417 / 1410` | 16.67% (2/12) |

## Curated vs No-Trace Control

- **Outcome Classification**: `no_improvement` (a finding of `no_improvement` or `regressed` is a complete result)
- **Independent Check Pass Delta**: `+0` cases (`+0.00 pp`)
- **Format Validity Delta**: `+1` cases (`+8.33 pp`)
- **Repeated Failure Delta (previously-seen classes)**: `-1` cases (`-8.33 pp`)
- **Generation Time Delta (ms)**: `median=-230.0`, `mean=-1368.333`, `p95=-13590`

## Retained Searchable Trace Inventory

- Retained rows: `3` (`failed=3`, `curated_keep=3`, `quarantined=0`, `total_body_bytes=501`)
- Previously-seen training failure classes: `reasoning_budget_exhausted`, `schema_parse_error`, `tool_stale_drop`

## Scope & Non-Goals

This report measures a bounded local cohort under a pre-declared equal budget. It uses no hosted dashboard, no production default-on capture, and no third-party vendor claims as acceptance gates. Retained traces are not by themselves proof of execution, merge authority, or general runtime qualification.

# Failed-Trace Cohort Benchmark Summary

- **Experiment ID**: `failed-trace-cohort-v1-default`
- **Verdict**: `completed`
- **Default-Off / Production Capture**: `default_off=true`, `production_capture_enabled=false`
- **Eval Suite**: `frozen-heldout-suite-v1` (declared BLAKE3 `7a8d5697e528bd30d72e29bb6f189293f74a8660244190be779dd831efa970f6`, computed `7a8d5697e528bd30d72e29bb6f189293f74a8660244190be779dd831efa970f6`)
- **Pre-Declared Budget**: `max_train_examples=64`, `max_train_tokens=128000`, `max_train_steps=40`, `max_wall_time_ms=600000`
- **Pinned Commits**: `animus@365b0ee6`, `rsi_lab@7a4090bc`, `trace_lab@4bafcd3e`
- **Replay Boundary**: Replays are outcome-stable rather than byte-identical trace-reproducible (OnixResearch/rsi-lab#60).

## Protocol Integrity Checks

- Trace-level & repeat-request split isolation: `true` (`train=9`, `val=2`, `test=1`, `eval_cases=12`, `quarantined_rows=0`)
- Matched budget verified: `true`
- Frozen held-out eval suite matched: `true`

## Separated Arm Metrics (Exact Full Denominators)

| Arm | Denominator (`parsed/unparsed/timeout/err/skip`) | Format Validity | Independent Check Pass | Parsed-But-Wrong | Model Judge Accept (Non-Gating) | Gen Time ms (`med/mean/p95`) | Repeated Failure Rate |
| --- | --- | --- | --- | ---: | --- | --- | --- |
| `base-model-baseline` | `12` (`6/2/2/1/1`) | 50.00% (6/12) | 33.33% (4/12) | 2 | 41.67% (5/12) (FP=1) | `2525.0 / 4432.500 / 15000` | 50.00% (6/12) |
| `no-trace-control` | `12` (`9/1/1/0/1`) | 75.00% (9/12) | 58.33% (7/12) | 2 | 66.67% (8/12) (FP=1) | `1430.0 / 2497.917 / 15000` | 33.33% (4/12) |
| `failed-trace-curated` | `12` (`11/0/0/0/1`) | 91.67% (11/12) | 83.33% (10/12) | 1 | 83.33% (10/12) (FP=0) | `975.0 / 932.083 / 1220` | 8.33% (1/12) |

## Curated vs No-Trace Control

- **Outcome Classification**: `improved` (a finding of `no_improvement` or `regressed` is a complete result)
- **Independent Check Pass Delta**: `+3` cases (`+25.00 pp`)
- **Format Validity Delta**: `+2` cases (`+16.67 pp`)
- **Repeated Failure Delta (previously-seen classes)**: `-3` cases (`-25.00 pp`)
- **Generation Time Delta (ms)**: `median=-455.0`, `mean=-1565.834`, `p95=-13780`

## Retained Searchable Trace Inventory

- Retained rows: `12` (`failed=11`, `curated_keep=6`, `quarantined=0`, `total_body_bytes=3783`)
- Previously-seen training failure classes: `missing_patch_verification`, `over_redacted_context`, `reasoning_budget_exhausted`, `schema_parse_error`, `tool_stale_drop`

## Scope & Non-Goals

This report measures a bounded local cohort under a pre-declared equal budget. It uses no hosted dashboard, no production default-on capture, and no third-party vendor claims as acceptance gates. Retained traces are not by themselves proof of execution, merge authority, or general runtime qualification.

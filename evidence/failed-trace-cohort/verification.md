# Failed-Trace Cohort Search & Matched-Budget Benchmark Verification

<!-- r[verify tracelab.failed-trace-cohort.index] -->
<!-- r[verify tracelab.failed-trace-cohort.split-isolation] -->
<!-- r[verify tracelab.failed-trace-cohort.benchmark] -->

This ledger records the bounded local failed-trace retention/search index and matched-budget cohort benchmark runs for `OnixResearch/trace-lab#1`, pinning retained `rsi-lab` JSONL traces and Harbor receipts (`7a4090bc`) and admitted `animus` session-journal exports (`365b0ee6`) under `trace-lab` (`4bafcd3e`).

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--offline --locked` preserved; zero Datadog, Prime, or Baseten dependencies)
- `fixtures/failed-trace-cohort/default_cohort.json` BLAKE3: `eef7757c1e198e8e2a9eed76ed2ff70cc06a5f5f98c0af1da639af7d93db5394`
- `fixtures/failed-trace-cohort/no_improvement_cohort.json` BLAKE3: `150523a969972762e05d6fb29e0cf54f5c48c7169c6d700aa77c7b99e0be2162`
- Frozen held-out evaluation suite (`frozen-heldout-suite-v1`) canonical BLAKE3: `7a8d5697e528bd30d72e29bb6f189293f74a8660244190be779dd831efa970f6`

## Bounded CLI Benchmark Runs (`trace-cohort-benchmark`)

Each fixture was executed twice into independent fresh `0o700` directories; `run.json`, `cohort_comparison.json`, `search_index.json`, `summary.md`, and stdout were verified byte-identical via `cmp` with zero `/home/` path leaks:

| Run | Input Fixture | Exit | Verdict | Outcome (`curated` vs `control`) | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `default-cohort` | `default_cohort.json` | `0` | `completed` | `improved` (`10/12` vs `7/12` independent pass, `+25.00 pp`; format validity `11/12` vs `9/12`; repeated failures `1/12` vs `4/12`) | [`run.json`](runs/default-cohort/run.json) / [`cohort_comparison.json`](runs/default-cohort/cohort_comparison.json) / [`search_index.json`](runs/default-cohort/search_index.json) / [`summary.md`](runs/default-cohort/summary.md) |
| `no-improvement-cohort` | `no_improvement_cohort.json` | `0` | `completed` | `no_improvement` (`7/12` vs `7/12` independent pass despite format validity `10/12` vs `9/12` and judge `9/12` vs `8/12`) | [`run.json`](runs/no-improvement-cohort/run.json) / [`cohort_comparison.json`](runs/no-improvement-cohort/cohort_comparison.json) / [`search_index.json`](runs/no-improvement-cohort/search_index.json) / [`summary.md`](runs/no-improvement-cohort/summary.md) |

## Adversarial Protocol & Input Guards Verified

Unit (`src/cohort/tests.rs`) and CLI (`tests/failed_trace_cohort_cli.rs`) suites verify:

- **Cross-split trace & repeat-request leakage**: overlapping `trace_id`, renamed-trace overlapping `request_fingerprint` leaking into `eval_cases`, and `curated_row_ids` citing `val`/`test` rows are quarantined in `cohort_comparison.json` and `search_index.json` and rejected (`exit 1`, `invalid`, `split-leakage`).
- **Budget & suite tampering**: arm budget mismatch, spend overrun beyond `declared_budget`, non-zero `base_model_baseline` spend, dropped held-out cases, and `eval_suite_blake3` tampering are rejected (`exit 1`, `budget-mismatch` / `eval-suite-mismatch`).
- **Default-off policy guard**: `default_off = false` or `production_capture_enabled = true` is rejected (`exit 1`, `policy-violation`).
- **Strict JSON & metric-separation guards**: duplicate JSON keys (including unicode-escaped `\u0074race_id`), literal or escaped `/home/` host-path leaks, unknown extra fields, and contradictory outcomes (such as an `unparsed` or `timed_out` row claiming `format_valid = true` or `independent_check_passed = true`, or a parsed-but-wrong row omitting `failure_class`) are rejected (`exit 3`, `input-unsupported`).

## Scope Boundary

This harness is strictly default-off and local. Replays are outcome-stable rather than byte-identical trace-reproducible (`OnixResearch/rsi-lab#60`). Third-party product claims (Prime Intellect, Datadog, Baseten) are non-gating context only; a finding of `no_improvement` or `regressed` is a complete result. Retained traces are not proof of execution, merge authority, or general runtime qualification, and this lane does not alter ownership of `rsi-lab#49`, `rsi-lab#60`, `rsi-lab#103`, `rsi-lab#145`, `kiln#91`, `inference-lab#49`, `data-lab#9`, or `trace-lab#2`.

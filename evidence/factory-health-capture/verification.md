# Default-Off Coding-Agent Capture & Factory Health Report Verification

<!-- r[verify tracelab.factory-health-capture.default-off] -->
<!-- r[verify tracelab.factory-health-capture.redaction-roundtrip] -->
<!-- r[verify tracelab.factory-health-capture.metrics-report] -->

This ledger records the bounded default-off capture, deterministic redaction, lossless round-trip verification, and non-gating factory-health metric runs for `OnixResearch/trace-lab#2`, pinning admitted `rsi-lab` JSONL traces and Harbor receipts (`7a4090bc`) and admitted `animus` session-journal exports (`365b0ee6`) under `trace-lab` (`880bcdb1`).

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--offline --locked` preserved)
- `fixtures/factory-health-capture/default_runs.json` BLAKE3: `eba1b9b5fccae6eb06d857adca665218d27503d4ebe8e5a311e70068b1928c9e`
- `fixtures/factory-health-capture/partial_telemetry_runs.json` BLAKE3: `4d5bcf10ac89af1c60fe034d4a3f0c066ca55b5b386504f0031feba9c1ab7603`

## Bounded CLI Runs (`factory-health-capture`)

Each run was executed twice into independent fresh `0o700` directories; all artifacts and stdout were verified byte-identical via `cmp` with zero `/home/` path leaks:

| Run | Flags & Fixture | Exit | Verdict | Key Results | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `default-off-control` | no `--enable-capture` | `0` | `capture-disabled` | `capture_enabled = false`, `captured_runs = 0`, `retained_bodies = 0` | [`run.json`](runs/default-off-control/run.json) |
| `default-runs` | `--enable-capture`, `default_runs.json` | `0` | `completed` | `6/6` lossless round-trip, `2` redactions (`1` bearer token + `1` email), `0` leaks; missing-data runs explicitly listed per metric | [`run.json`](runs/default-runs/run.json) / [`retained_store.json`](runs/default-runs/retained_store.json) / [`factory_health.json`](runs/default-runs/factory_health.json) / [`summary.md`](runs/default-runs/summary.md) |
| `partial-telemetry` | `--enable-capture`, `partial_telemetry_runs.json` | `0` | `completed` | `2/2` lossless round-trip; truthfully reports missing merge/ideation/token/incident receipts | [`run.json`](runs/partial-telemetry/run.json) / [`retained_store.json`](runs/partial-telemetry/retained_store.json) / [`factory_health.json`](runs/partial-telemetry/factory_health.json) / [`summary.md`](runs/partial-telemetry/summary.md) |

## Adversarial Guards Verified

Unit (`src/factory/tests.rs`) and CLI (`tests/factory_health_capture_cli.rs`) suites verify:

- **Default-off enforcement**: omitting `--enable-capture` performs zero capture (`capture-disabled`, exit `0`); setting `default_off = false`, `production_capture_enabled = true`, or `kiln_receipt_scope_preserved = false` is rejected (`policy-violation`, exit `1`).
- **Secret, PII, and `/home/` redaction**: synthetic `/home/...` paths, `sk-...`, `ghp_...`, `AKIA...`, `Bearer ...`, and email addresses in raw bodies are scrubbed deterministically with zero leaks across all written artifacts and lossless canonical round-trip verification.
- **Format & strict JSON guards**: excluded formats (`dreamcoder`, `songe`, `skill_distill`) exit `3` (`excluded-ingest-format`); duplicate JSON keys, unknown fields, and metadata `/home/` leaks exit `3`.

## Scope Boundary

Huntley's (10 Nov 2026) factory-health metrics and Siegel's (18 Oct 2026) LLM-proxy claims are quoted strictly as unverified starting points, never acceptance gates. This lane stays default-off and local, requires no hosted dashboard, LLM proxy, or OTel pipeline, leaves `kiln#56` closed and `kiln#91` bound strictly to review identity, and does not alter `trace-lab#1` or `trace-lab#3`.

# Local Perfetto-Format Browse View Export & Comparison Verification

<!-- r[verify tracelab.perfetto-browse-compare.export] -->
<!-- r[verify tracelab.perfetto-browse-compare.comparison] -->

This ledger records the bounded, default-off local Perfetto-format Chrome Trace Event JSON export and browse-surface comparison runs against self-hosted Phoenix (reused from `trace-lab#3`) and local CLI/raw JSONL for `OnixResearch/trace-lab#5`.

## Artifact Identities

- `Cargo.lock` BLAKE3: `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef` (unchanged; `--offline --locked` preserved)
- `fixtures/perfetto-browse-compare/default_run.json` BLAKE3: `99aaf49ed217cdcb0fa0d4337ec38a8bb5ae7414802a96160a326854c739a54c`
- `fixtures/perfetto-browse-compare/missing_step_id_run.json` BLAKE3: `948cbb794d9f6e7a93a22473b8093092714ee13cfae2f25d75c450fca9b4914e`

## Bounded CLI Runs (`perfetto-browse-compare`)

Each run was executed twice into independent fresh `0o700` directories; all artifacts and stdout were verified byte-identical via `cmp` with zero `/home/` path leaks:

| Run | Flags & Fixture | Exit | Verdict | Key Results | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `export-disabled-control` | no `--enable-export` | `0` | `export-disabled` | `exporter_enabled = false`, zero trace written | [`run.json`](runs/export-disabled-control/run.json) |
| `default-run` | `--enable-export`, `default_run.json` | `0` | `completed` | `trace.perfetto.json` (`3286 B`) passes schema validation; known failed step `step-004` located in Perfetto (`true`), Phoenix (`true`), and CLI/JSONL (`true`); DreamCoder column marked `"not comparable without running the binary"` | [`run.json`](runs/default-run/run.json) / [`browse_comparison.json`](runs/default-run/browse_comparison.json) / [`trace.perfetto.json`](runs/default-run/trace.perfetto.json) / [`summary.md`](runs/default-run/summary.md) |
| `missing-step-id` | `--enable-export`, `missing_step_id_run.json` | `0` | `completed` | Diagnostic negative visibility case: `trace.perfetto.json` (`1320 B`) schema-valid, truthfully records `failed_step_locatable_in_perfetto = false` when `step_id` is omitted | [`run.json`](runs/missing-step-id/run.json) / [`browse_comparison.json`](runs/missing-step-id/browse_comparison.json) / [`trace.perfetto.json`](runs/missing-step-id/trace.perfetto.json) / [`summary.md`](runs/missing-step-id/summary.md) |

## Adversarial Guards Verified

Unit (`src/perfetto/tests.rs`) and CLI (`tests/perfetto_browse_compare_cli.rs`) suites verify:

- **Default-off & local-only policy**: omitting `--enable-export` emits `export-disabled` (exit `0`); `hosted_upload_required = true`, `root_required = true`, `uses_flux_profiler = true`, or `uses_intel_pt = true` exits `1` (`policy-violation`).
- **Strict JSON guards**: duplicate JSON keys, unknown fields, and `/home/` path leaks exit `3` (`input-unsupported`).

## Scope Boundary

This issue does not change the acceptance criteria of `trace-lab#3` or `trace-lab#4`. A local `.pftrace` / Perfetto JSON file is not a substitute for `trace-lab#3`'s store, large-body, or search-latency measurements, and is not build evidence, replay evidence, or a deterministic execution record. Hosted Perfetto upload is optional and never required, and no DreamCoder account or EULA was accepted.

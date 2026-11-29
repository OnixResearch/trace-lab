# Egglog Saturation & Latent Packet Span Join Verification

This ledger records the bounded, default-off span-join and invariant verification runs upstreamed from `OnixResearch/rsi-lab` Waves E1, E2, Z5, and Z8, introducing first-class `egglog_saturation_span` and `latent_packet_span` schemas joined deterministically against `gpu_decode_span` records over shared `(run_id, step_id)` keys.

## Artifact Identities

- `fixtures/egglog-latent-spans/default_wave_e1_e2_z5_z8.json` BLAKE3: `b1576081b4edbf26536968ac403ad0660e2cfc09339e542de265e74bcfb4d89b`
- `fixtures/egglog-latent-spans/invariant_violation_sample.json` BLAKE3: `1c241573aac48da35ea93fd70720cb7b221854250083f35480d47790cdfa71de`

## Bounded CLI Runs (`egglog-latent-spans`, CPU-only verification on `spark-e442`)

Each configuration was verified across independent fresh `0o700` directories with byte-identical outputs (`run.json`, `span_join_report.json`, `spans.perfetto.json`, `summary.md`), zero host-local paths, and zero IP literals.

| Run | Flags & Fixture | Exit | Verdict | Key Results | Retained Artifacts |
| --- | --- | ---: | --- | --- | --- |
| `default-off-control` | no `--enable-experiment` | `0` | `experiment-disabled` | `default_off = true`, `enabled = false`, `joined_steps = 0` | [`run.json`](runs/default-off-control/run.json) |
| `default-wave-e1-e2-z5-z8` | `--enable-experiment`, embedded default | `0` | `completed` | `8/8` steps joined (`4` Egglog+GPU, `4` Latent+GPU), `conservation_exact = true`, `all_wire_bytes_256 = true`, CPU Egglog proofs `53.1–173.65 ms` (sum `344.05 ms`) vs paired GPU decode `30,596.65 ms` (`88.93x` GPU/CPU factor, `0.0112` ratio), `caught_beyond_fuzz = 1`, `max_bytecode_reduction_pct = 47.27%`, `cf_flips_verified = 4/4`, `6/6` negative controls caught | [`run.json`](runs/default-wave-e1-e2-z5-z8/run.json) / [`span_join_report.json`](runs/default-wave-e1-e2-z5-z8/span_join_report.json) / [`spans.perfetto.json`](runs/default-wave-e1-e2-z5-z8/spans.perfetto.json) / [`summary.md`](runs/default-wave-e1-e2-z5-z8/summary.md) |
| `invariant-violation-control` | `--enable-experiment`, `invariant_violation_sample.json` | `1` | `invalid` | Caught `egglog-enodes-lt-eclasses`, `egglog-monotonicity-violation`, `latent-wire-bytes-not-256` (`512 B`), and `latent-e2e-lt-compose` (`100.0 < 150.0 ms`) | [`run.json`](runs/invariant-violation-control/run.json) / [`span_join_report.json`](runs/invariant-violation-control/span_join_report.json) / [`spans.perfetto.json`](runs/invariant-violation-control/spans.perfetto.json) / [`summary.md`](runs/invariant-violation-control/summary.md) |

## Invariants & Negative Controls Verified

- **Default-off enforcement**: omitting `--enable-experiment` exits `0` with `experiment-disabled` and `0` joined steps.
- **Egglog e-graph invariants**: rejects `enodes < eclasses`, monotonicity breaks (`pre_sat_equal = true && post_sat_equal = false`), and beyond-fuzz contradictions (`caught_beyond_fuzz = true && post_sat_equal = true`).
- **Latent packet invariants**: enforces exact `wire_bytes == 256` and `e2e_ms >= compose_ms >= 0`.
- **Span conservation & hygiene**: zero silent span drops, duplicate `(run_id, step_id)` rejection, strict duplicate JSON key rejection (`exit 3`), BLAKE3 digest verification (`exit 2` on mismatch), and zero host-local path or IPv4 leaks.

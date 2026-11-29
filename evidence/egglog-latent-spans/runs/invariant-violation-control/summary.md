# Trace Lab: Egglog Saturation & Latent Packet Span Join

- **Experiment**: `rsi-lab-invariant-violation-control-v1`
- **Valid**: `false` (`conservation_exact = true`, `all_wire_bytes_256 = false`)
- **Egglog CPU formal proofs vs GPU decode**: CPU `88–88 ms` (sum `88 ms`) vs paired GPU decode `991.6 ms` (`ratio = 0.0887`, GPU decode is `11.2682x` slower than CPU Egglog formal proofs!)
- **Formal catches & compression**: `formal_proofs_post_sat_equal = 0`, `caught_beyond_fuzz_count = 0`, `max_bytecode_reduction_pct = 0%`, `cf_flips_verified = 0`
- **Negative controls**: `6/6` caught (`all_passed = true`)

| Run | Step | Wave | Egglog CPU (ms) | GPU Decode (ms) | GPU/Egglog | Wire B | Filler | Compose/E2E (ms) | CF Flip | Beyond Fuzz | Bytecode Red % |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- | --- | ---: |
| `neg-run-01` | `step-01-broken` | `wave_e1` | 88.00 | 991.60 | 11.27x | 512 | 32 | 150.0 / 100.0 | false | false | 0.00 |

## Invariant Violations
- `egglog_span eg-bad-mono-01: egglog-enodes-lt-eclasses`
- `egglog_span eg-bad-mono-01: egglog-monotonicity-violation`
- `latent_span lat-bad-wire-01: latent-wire-bytes-not-256`
- `latent_span lat-bad-wire-01: latent-e2e-lt-compose`

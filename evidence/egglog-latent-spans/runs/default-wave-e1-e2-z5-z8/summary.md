# Trace Lab: Egglog Saturation & Latent Packet Span Join

- **Experiment**: `rsi-lab-wave-e1-e2-z5-z8-span-join-v1`
- **Valid**: `true` (`conservation_exact = true`, `all_wire_bytes_256 = true`)
- **Egglog CPU formal proofs vs GPU decode**: CPU `53.1–173.65 ms` (sum `344.05 ms`) vs paired GPU decode `30596.65 ms` (`ratio = 0.0112`, GPU decode is `88.9308x` slower than CPU Egglog formal proofs!)
- **Formal catches & compression**: `formal_proofs_post_sat_equal = 3`, `caught_beyond_fuzz_count = 1`, `max_bytecode_reduction_pct = 47.27%`, `cf_flips_verified = 4`
- **Negative controls**: `6/6` caught (`all_passed = true`)

| Run | Step | Wave | Egglog CPU (ms) | GPU Decode (ms) | GPU/Egglog | Wire B | Filler | Compose/E2E (ms) | CF Flip | Beyond Fuzz | Bytecode Red % |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- | --- | ---: |
| `wave-e1-lockbox-v4` | `step-01-formal-equiv-80pairs` | `wave_e1` | 173.65 | 16168.25 | 93.11x | — | — | — | — | false | 0.00 |
| `wave-e1-lockbox-v4` | `step-02-fusion-magnet-witness` | `wave_e1` | 64.20 | 12450.00 | 193.93x | — | — | — | — | true | 0.00 |
| `wave-e2-skill-compress` | `step-01-gen5-to-gen6-antiunify` | `wave_e2` | 53.10 | 991.60 | 18.67x | — | — | — | — | false | 47.27 |
| `wave-e2-skill-compress` | `step-02-dev-subroutine-library` | `wave_e2` | 53.10 | 986.80 | 18.58x | — | — | — | — | false | 40.34 |
| `wave-z5-latent-rsi` | `step-01-compressed-dsl-synth` | `wave_z5` | — | 991.60 | — | 256 | 0 | 31.6 / 1060.7 | true | — | — |
| `wave-z5-latent-rsi` | `step-02-filler128-survival` | `wave_z5` | — | 991.60 | — | 256 | 128 | 31.7 / 1023.3 | true | — | — |
| `wave-z8-nonlinear-ood` | `step-01-odd-parity-ridge-256b` | `wave_z8` | — | 1012.40 | — | 256 | 32 | 142.0 / 1154.4 | true | — | — |
| `wave-z8-nonlinear-ood` | `step-02-beyond-text-mlp-256b` | `wave_z8` | — | 213.80 | — | 256 | 32 | 35.2 / 249.0 | true | — | — |

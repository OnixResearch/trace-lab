# Selected live Raft trace validation

<!-- r[verify tracelab.raft-window.checker] -->

The [locked Rust driver](https://github.com/OnixResearch/trace-lab/tree/b7dba0b287ef7484128ae7b5e556599ee8ef9056) compiled on Linux x86-64 with Cargo.lock BLAKE3 `10af51b34fda1edc71a1435a26f379c4177bbc30768d7fe4d76526138295b4ef`. Its executable BLAKE3 was `1482917d42ccf38007f634ea5c1b05e12a9c4b0108089d52bb0cccd08e364290`. `cargo test --offline --locked` passed five tests; `cargo clippy --offline --locked --all-targets -- -D warnings` and `cargo build --offline --locked` passed.

Aspen's clean capture came from actual loopback Iroh delivery and observed applied Raft turns, on base `31794a3ca192415191d6b6ed294e619c22ef78a5` with the opt-in fixture source. It uses one process, three live endpoints, and three local stores, not separate guests. For the negative, Aspen compiled out the readiness guard only in a disposable test build and captured the real early `Current` at index 0 after a prior acknowledgement at 1. Aspen retains the packed inputs, exact fixture and build bindings, and negative patch; the trace-lab copy indexes them by capture digest and retains the mapped states and exact checker reports.

| Explicit arm | Outcome |
| --- | --- |
| [`validate-aspen-read-window`](clean/run.json) | Exit 0 and [`valid`](clean/dive.stdout), five mapped states. |
| [`validate-aspen-guard-control`](guard-control/run.json) | Exit 1 and [`invalid`](guard-control/dive.stdout), three mapped states. The first rejected transition is the premature `ReadStart`, before the terminal stale result. |
| [Clean capture selected as guard-control](wrong-arm/run.json) | Exit 3 and `mapping-unsupported`, no child report. |

Both checked runs used the same model/config digests and Dive `0fc00914b7cd93d88e97e5d7d66aac805c06228b` executable with schema-4 output. The output packets record argv, digests, finite bounds and exact verdict. A valid sample does not prove arbitrary Raft, and an invalid control does not allege that the unmodified implementation exhibits the negative behavior. No ChaosControl-hosted trace, reusable Octet admission, liveness proof, or release qualification is claimed.

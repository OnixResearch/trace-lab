# Design: Epistemic Transition & Horizon-Escalation Trace Oracle

## 1. Deduplicated Trajectory Oracle (`src/swarm_core/checker.rs`, `src/trajectory_store/store.rs`)
- Track per-slot epistemic status across deduplicated trajectory spans using 3-way `Active` / `Dead(Retracted | Superseded | Defeated)` / `Absent` classification and transitive retraction ancestry (`WITH RECURSIVE` parity).
- Classify escalation events into `ValidEscalation`, `PrematureEscalation` (unexhausted foraging channels), `PostExhaustionFalseEscalation`, and `ForagingBudgetOvershoot`, plus finite semantic slot-state transition checking (DEL `#175`).

## 2. Pinned `mneme.lab-run.v1` Receipts (`src/main.rs`)
- Emit atomic `inputs.json`/`results.json`/`summary.md` + `COMPLETE` directories pinned to the audited target repo and revision SHA for `mneme lab ingest`.

## Verification Plan
- `cargo test` (`src/swarm_core/tests.rs`, `src/trajectory_store/tests.rs`) with synthetic Wave L-r1d/L-r2 and Memphis-style failure traces confirming exact detection of retracted-descendant leaks, premature vs post-exhaustion escalations, and deterministic receipt emission.

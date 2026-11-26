# Tasks

## Phase 1 — Epistemic Transition & Escalation Oracle
- [ ] Add 3-way `Active`/`Dead`/`Absent` transitive retraction-leak checking and `PrematureEscalation` vs `PostExhaustionFalseEscalation` vs `ForagingBudgetOvershoot` classification in `src/swarm_core/checker.rs` and `src/trajectory_store/store.rs`.
- [ ] Add DEL finite semantic slot-state transition invariant validation.

## Phase 2 — Pinned Receipts & Verification
- [ ] Emit pinned `mneme.lab-run.v1` receipts in `src/main.rs`.
- [ ] Add Wave L / Memphis trace fixtures and pass `cargo test` and `cargo clippy --all-targets -- -D warnings`.

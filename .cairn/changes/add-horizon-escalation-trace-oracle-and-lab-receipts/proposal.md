# Why

Cross-vault findings from `rsi-lab-mneme` (`07-wave-l-epistemic-v2-sssm-length-gen.adoc`, `08-wave-l2-horizon-invariant-escalation-and-del.adoc`), `x-bookmarks-mneme` (`papers/arxiv-2611.21486.adoc` *DEL*, `papers/arxiv-2611.29824.adoc` *Memphis*, *TrajectoryStore*), and `onix-insights-mneme/15-deloreis-dsl-functional-predicates-and-defeat.adoc` show that `trace-lab` can become the fleet's deterministic trajectory-invariant oracle:

1. `src/trajectory_store/` and `src/swarm_core/checker.rs` already store deduplicated spans, but do not audit transitive retraction leaks (`Active`/`Dead`/`Absent` 3-way classification), premature vs post-exhaustion `EscalateSlowModel` boundaries across `3-4` vs `9-12` step horizons, or DEL `#175` finite semantic slot-state transitions.
2. `trace-lab` currently has `0` runs ingested into `onix-labs-mneme`.

# What Changes

- Add a deterministic **Epistemic Transition & Escalation Oracle** to `src/swarm_core/checker.rs` (`ModelConfig`, `Failure`, `CheckReport`) and `src/trajectory_store/store.rs` checking: (1) zero `Dead(retracted)` ancestry leaks into subsequent prompts, (2) separation of `PrematureEscalation`, `PostExhaustionFalseEscalation`, and `ForagingBudgetOvershoot`, and (3) finite semantic slot-state transition invariants.
- Emit pinned `mneme.lab-run.v1` receipts from `src/main.rs` targeting the checked repo/revision for ingestion into `onix-labs-mneme`.

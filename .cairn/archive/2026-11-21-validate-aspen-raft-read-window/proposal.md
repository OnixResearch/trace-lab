## Why

Trace Lab #6 needs a complete-state mapping and independent checker run for the live Raft read window in Aspen #63. A committed index alone cannot supply an acknowledged write or the delivered quorum that completed a read.

## What Changes

- Accept the explicitly selected, bounded Aspen packed trace schema; correlate ordered request, term, voter, and boundary records without filling missing facts.
- Drive the pinned schema-4 Dive sample validator on the unchanged Aspen model and configuration; retain mapper refusals separately from checker verdicts and invocation errors.

## Impact

- **Files:** one mapper, its checker command, and their interchange contract.
- **Testing:** execute a live capture and scoped negative controls, verify retained inputs/reports, and classify any unmapped or unexecuted implementation arm honestly. No agent-store or default checker changes.

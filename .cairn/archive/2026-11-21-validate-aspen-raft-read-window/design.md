## Context

Aspen owns the observed facts and model. Trace Lab owns the projection to a complete Dive behavior and the local invocation/retention boundary. Octet #34 owns reusable checked-tool provenance; no default Octet admission changes.

## Decisions

### Decision: Fixed profile, no state reconstruction

**Choice:** Map only the versioned three-voter Aspen post-election read window. Earlier acknowledged index comes from the observed reply; other model variables come from the observed boundary and request fields. No pending read is represented by the modeled empty set and zero index. A completed quorum uses the retained prior acknowledgers plus the delivered matching acknowledgement.

**Rationale:** Mapping cannot guess missing effects or reconstruct events from a state hash. The checker, not the mapper, decides legal transitions and the prefix invariant.

### Decision: Exact selected checker

The Linux driver requires independently supplied file digests for the capture, checker executable, model, and config. It records the fixed Dive SHA `0fc00914b7cd93d88e97e5d7d66aac805c06228b`, the selected file digests, seed/fingerprint, command and original report. The digest selects bytes, not a proof of source provenance. Only a checked schema-4 report with a consistent process exit becomes a completed verdict.

## Risks / Trade-offs

- A valid finite sample is neither full Raft conformance nor liveness, replay, deployment, or release evidence. A checker-input control does not stand in for an implementation mutant.

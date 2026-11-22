# Raft Read Window Specification

## Purpose

Defines the `raft-read-window` capability.

## Requirements

### Requirement: Completeness before projection

r[tracelab.raft-window.mapping] The explicitly selected diagnostic MUST admit only its bounded, versioned three-voter profile. It MUST verify ordered row shape, exact correlation fields and complete assignments; missing, extra or ambiguous facts MUST return an unsupported mapping rather than an inferred state.

#### Scenario: Required acknowledgement absent
- GIVEN an otherwise supported trace is missing the matching delivered read acknowledgement
- WHEN it is projected
- THEN mapping refuses instead of completing the quorum.

### Requirement: Checker verdict stays within selected scope

r[tracelab.raft-window.checker] The driver MUST select the exact input bytes, invoke the pinned schema-4 checker in sample mode under finite bounds, and retain the original report. An unsupported mapping or checker verdict, interrupted invocation, and invalid finite behavior MUST remain distinct. A checker-input control MUST NOT become an observed implementation trace or a release qualification.

#### Scenario: Checker returns invalid
- GIVEN a complete finite behavior reaches the selected checker
- WHEN a schema-4 report and the process status agree it is invalid
- THEN the invalid verdict and input identities are retained without reporting a valid sample.

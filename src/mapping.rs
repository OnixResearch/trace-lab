use std::borrow::Cow;

use serde_json::{Value, json};

use crate::packed::{Issue, Packed, Result};

pub const CAPTURE_MAX_BYTES: usize = 4_096;
const SCHEMA: &str = "live-raft-read-index-trace-v1";
const GUARD_CONTROL_SCHEMA: &str = "live-raft-read-index-guard-control-v1";
const VOTERS: [(&str, &str); 3] = [("node-a", "A"), ("node-b", "B"), ("node-c", "C")];
const VARIABLES: [&str; 11] = [
    "leader",
    "term",
    "logEnd",
    "commitIndex",
    "commitTerm",
    "appliedIndex",
    "priorAcknowledged",
    "phase",
    "requiredIndex",
    "readAcks",
    "observedIndex",
];

#[derive(Clone, Copy)]
pub enum Arm {
    Observed,
    GuardControl,
}

impl Arm {
    fn schema(self) -> &'static str {
        match self {
            Self::Observed => SCHEMA,
            Self::GuardControl => GUARD_CONTROL_SCHEMA,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::GuardControl => "isolated-test-guard-control",
        }
    }

    fn mapped_state_count(self) -> usize {
        match self {
            Self::Observed => 5,
            Self::GuardControl => 3,
        }
    }
}

// r[impl tracelab.raft-window.mapping]
pub fn map(bytes: &[u8], arm: Arm) -> Result<Value> {
    if bytes.is_empty() || bytes.len() > CAPTURE_MAX_BYTES {
        return Err("capture-byte-bound");
    }
    let mut input = Packed::new(bytes);
    let states = input.record(arm.schema(), |input| {
        input.reference("group-ref")?;
        input.reference("membership-ref")?;
        input.sequence("voter-roster", |input| {
            for (node, _) in VOTERS {
                require(input.text("voter-roster")? == node, "voter-roster")?;
            }
            Ok(())
        })?;
        input.sequence("ordered-rows", |input| project(input, arm))
    })?;
    input.finish()?;
    Ok(
        json!({"format":"dive-trace", "version":1, "variables":VARIABLES,
        "states":states, "ending":{"kind":"behavior"}}),
    )
}

fn project(input: &mut Packed<'_>, arm: Arm) -> Result<Vec<Value>> {
    let (old_leader, earlier) = input.record("earlier-write-ack", |input| {
        Ok((boundary(input)?, proposal(input)?))
    })?;
    let checkpoint = input.record("leader-checkpoint", boundary)?;
    require(
        old_leader.leader == "A" && checkpoint.leader == "B",
        "leader-change-profile",
    )?;
    require(old_leader.commit == earlier.index, "earlier-ack-index")?;

    let prior = earlier.index;
    let mut states = Vec::with_capacity(arm.mapped_state_count());
    states.push(checkpoint.state(prior, "ready", 0, &[], 0));
    let intermediate_requests = match arm {
        Arm::Observed => Some(after_commit(input, prior, &mut states)?),
        Arm::GuardControl => None,
    };

    let (started, pending) = input.record("read-started", |input| {
        let start = boundary(input)?;
        let request = input.reference("pending-request")?;
        let term = input.number("pending-term")?;
        let index = input.number("required-index")?;
        let voter = input.sequence("pending-acknowledgers", node)?;
        require(
            term == start.term && voter == start.leader,
            "pending-binding",
        )?;
        Ok((
            start,
            Pending {
                request,
                term,
                index,
                voter,
            },
        ))
    })?;
    require(earlier.request != pending.request, "reused-request")?;
    if let Some([retry, write]) = intermediate_requests {
        let unique = [&earlier.request, &retry, &write, &pending.request];
        for (index, first) in unique.iter().enumerate() {
            require(!unique[index + 1..].contains(first), "reused-request")?;
        }
    }

    let (completed, ack_voter, outcome) = input.record("quorum-read-current", |input| {
        let after = boundary(input)?;
        let voter = read_ack(input, &pending, after.leader)?;
        let receipt = read(input, "current")?;
        Ok((after, voter, receipt))
    })?;
    require(outcome.request == pending.request, "current-request")?;
    states.push(started.state(prior, "pending", pending.index, &[pending.voter], 0));
    states.push(completed.state(
        prior,
        "current",
        pending.index,
        &[pending.voter, ack_voter],
        outcome.index,
    ));
    Ok(states)
}

fn after_commit<'a>(
    input: &mut Packed<'a>,
    prior: u64,
    states: &mut Vec<Value>,
) -> Result<[Cow<'a, str>; 2]> {
    let (retried, retry) = input.record("read-retry", |input| {
        Ok((boundary(input)?, read(input, "retryable")?))
    })?;
    let (committed, write) = input.record("new-commit", |input| {
        let after = boundary(input)?;
        let receipt = proposal(input)?;
        input.reference("commit-persistence-ref")?;
        Ok((after, receipt))
    })?;
    require(write.index == committed.commit, "new-commit-index")?;
    states.push(retried.state(prior, "retryable", 0, &[], retry.index));
    states.push(committed.state(prior, "retryable", 0, &[], retry.index));
    Ok([retry.request, write.request])
}

fn require(condition: bool, issue: Issue) -> Result<()> {
    if condition { Ok(()) } else { Err(issue) }
}

fn node(input: &mut Packed<'_>) -> Result<&'static str> {
    let id = input.text("voter-id")?;
    VOTERS
        .iter()
        .find_map(|&(name, alias)| (id == name).then_some(alias))
        .ok_or("voter-id")
}

struct Boundary {
    leader: &'static str,
    term: u64,
    tip: u64,
    commit: u64,
    commit_term: u64,
    applied: u64,
}

impl Boundary {
    fn state(&self, prior: u64, phase: &str, required: u64, acks: &[&str], observed: u64) -> Value {
        json!({"action": null, "values": {
            "leader": self.leader, "term": self.term, "logEnd": self.tip,
            "commitIndex": self.commit, "commitTerm": self.commit_term, "appliedIndex": self.applied,
            "priorAcknowledged": prior, "phase": phase, "requiredIndex": required,
            "readAcks": {"set":acks}, "observedIndex": observed,
        }})
    }
}

fn boundary(input: &mut Packed<'_>) -> Result<Boundary> {
    input.record("leader-boundary", |input| {
        let leader = node(input)?;
        let term = input.number("leader-term")?;
        let tip = input.number("log-tip-index")?;
        input.number("log-tip-term")?; // Retained, but not a variable of the selected model.
        let commit = input.number("commit-index")?;
        let commit_term = input.number("commit-term")?;
        let applied = input.number("applied-index")?;
        Ok(Boundary {
            leader,
            term,
            tip,
            commit,
            commit_term,
            applied,
        })
    })
}

struct Outcome<'a> {
    request: Cow<'a, str>,
    index: u64,
}

fn proposal<'a>(input: &mut Packed<'a>) -> Result<Outcome<'a>> {
    input.record("proposal-outcome", |input| {
        let request = input.reference("proposal-request")?;
        require(
            input.text("proposal-disposition")? == "committed",
            "proposal-disposition",
        )?;
        let index = input.number("proposal-index")?;
        input.reference("proposal-receipt")?;
        Ok(Outcome { request, index })
    })
}

fn read<'a>(input: &mut Packed<'a>, disposition: Issue) -> Result<Outcome<'a>> {
    input.record("read-outcome", |input| {
        let request = input.reference("read-request")?;
        require(input.text("read-mode")? == "linearizable", "read-mode")?;
        require(
            input.text("read-disposition")? == disposition,
            "read-disposition",
        )?;
        let index = input.number("observed-index")?;
        input.reference("read-receipt")?;
        Ok(Outcome { request, index })
    })
}

struct Pending<'a> {
    request: Cow<'a, str>,
    term: u64,
    index: u64,
    voter: &'static str,
}

fn read_ack(input: &mut Packed<'_>, pending: &Pending<'_>, leader: &str) -> Result<&'static str> {
    input.record("read-ack", |input| {
        let source = node(input)?;
        let target = node(input)?;
        let term = input.number("ack-term")?;
        let request = input.reference("ack-request")?;
        input.reference("delivered-transport-ref")?;
        require(
            target == leader && target == pending.voter && source != target,
            "ack-voter-binding",
        )?;
        require(
            term == pending.term && request == pending.request,
            "ack-request-binding",
        )?;
        Ok(source)
    })
}

#[cfg(test)]
mod tests;

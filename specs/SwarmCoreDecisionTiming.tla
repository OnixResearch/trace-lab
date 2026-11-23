---------------------- MODULE SwarmCoreDecisionTiming ----------------------
EXTENDS Naturals

(*
  Formal state machine for swarm-core local-tool execution, decision scoring,
  epoch (`task.material`) progression, and speculative STALE-drop races.

  Models OnixResearch/rsi-lab `crates/swarm-core/src/agent.rs`:
    - Pre-0736fdc6 (a3aaace1): `DeferForLocalTool = FALSE`
      A task with `LocalSearch::Running` remains eligible in `schedule_decisions`,
      so speculative scoring can start while a local tool is executing. Under
      arbitrary wall-clock / thermal / IPC jitter, `ToolDone` (`ToolFinish`) can
      complete and bump `task.material` (`epoch`) before `DecisionDone` returns,
      causing `on_decision` to drop the decision as `TraceOutcome::Stale`
      (`StaleDrop`) and causing trajectory / outcome divergence.
    - Post-0736fdc6: `DeferForLocalTool = TRUE`
      `Agent::defer_decision_for_local_tool(task)` defers new scoring while a
      local tool is running, so every post-tool decision is scored after
      `ToolFinish` bumps `epoch` and `NoLocalToolStaleDrop` holds across all
      interleavings.
*)

CONSTANTS
    Tasks,               \* Non-empty finite set of task identifiers, e.g. {"t1"}
    MaxEpoch,            \* Positive natural bound on per-task material epoch
    DeferForLocalTool,   \* BOOLEAN: FALSE = vulnerable (pre-0736fdc6), TRUE = fixed (post-0736fdc6)
    AllowExternalInbox   \* BOOLEAN: TRUE allows non-local-tool inbox arrivals that bump epoch

ASSUME
    /\ Tasks /= {}
    /\ MaxEpoch \in Nat /\ MaxEpoch >= 2
    /\ DeferForLocalTool \in BOOLEAN
    /\ AllowExternalInbox \in BOOLEAN

ToolStates  == {"Idle", "ToolRunning", "ToolDone"}
ScoreStates == {"None", "ScoringInFlight", "ScoreReady"}

VARIABLES
    toolState,                    \* [Tasks -> ToolStates]
    scoreState,                   \* [Tasks -> ScoreStates]
    scoreEpoch,                   \* [Tasks -> 0..MaxEpoch]
    epoch,                        \* [Tasks -> 0..MaxEpoch]
    inFlightCount,                \* [Tasks -> 0..2]
    dirty,                        \* [Tasks -> BOOLEAN]
    toolDoneEpoch,                \* [Tasks -> 0..MaxEpoch]
    toolResultPending,            \* [Tasks -> BOOLEAN]
    lastCommittedEpoch,           \* [Tasks -> 0..MaxEpoch]
    scoreLaunchedWhileToolRunning,\* [Tasks -> BOOLEAN]
    scoreStartedAfterToolDone,    \* [Tasks -> BOOLEAN]
    localToolStaleDrop            \* [Tasks -> BOOLEAN]

vars == <<
    toolState,
    scoreState,
    scoreEpoch,
    epoch,
    inFlightCount,
    dirty,
    toolDoneEpoch,
    toolResultPending,
    lastCommittedEpoch,
    scoreLaunchedWhileToolRunning,
    scoreStartedAfterToolDone,
    localToolStaleDrop
>>

TypeOK ==
    /\ toolState \in [Tasks -> ToolStates]
    /\ scoreState \in [Tasks -> ScoreStates]
    /\ scoreEpoch \in [Tasks -> 0..MaxEpoch]
    /\ epoch \in [Tasks -> 0..MaxEpoch]
    /\ inFlightCount \in [Tasks -> 0..2]
    /\ dirty \in [Tasks -> BOOLEAN]
    /\ toolDoneEpoch \in [Tasks -> 0..MaxEpoch]
    /\ toolResultPending \in [Tasks -> BOOLEAN]
    /\ lastCommittedEpoch \in [Tasks -> 0..MaxEpoch]
    /\ scoreLaunchedWhileToolRunning \in [Tasks -> BOOLEAN]
    /\ scoreStartedAfterToolDone \in [Tasks -> BOOLEAN]
    /\ localToolStaleDrop \in [Tasks -> BOOLEAN]
    /\ \A t \in Tasks :
        /\ scoreEpoch[t] <= epoch[t]
        /\ toolDoneEpoch[t] <= epoch[t]
        /\ lastCommittedEpoch[t] <= epoch[t]

Init ==
    /\ toolState = [t \in Tasks |-> "Idle"]
    /\ scoreState = [t \in Tasks |-> "None"]
    /\ scoreEpoch = [t \in Tasks |-> 0]
    /\ epoch = [t \in Tasks |-> 0]
    /\ inFlightCount = [t \in Tasks |-> 0]
    /\ dirty = [t \in Tasks |-> TRUE]
    /\ toolDoneEpoch = [t \in Tasks |-> 0]
    /\ toolResultPending = [t \in Tasks |-> FALSE]
    /\ lastCommittedEpoch = [t \in Tasks |-> 0]
    /\ scoreLaunchedWhileToolRunning = [t \in Tasks |-> FALSE]
    /\ scoreStartedAfterToolDone = [t \in Tasks |-> FALSE]
    /\ localToolStaleDrop = [t \in Tasks |-> FALSE]

(*
  ToolStart(t): Start a local shard/tool execution for task `t`.
  Mirrors `Agent::apply(Committed { search_local })` -> `self.mark(&task)` + `start_tool`.
  Requires no active or unincorporated completed tool and no in-flight decision,
  bumps `epoch[t]`, sets `toolState[t] = "ToolRunning"`, and marks `dirty[t] = TRUE`.
*)
ToolStart(t) ==
    /\ toolState[t] = "Idle"
    /\ ~toolResultPending[t]
    /\ scoreState[t] = "None"
    /\ epoch[t] < MaxEpoch
    /\ toolState' = [toolState EXCEPT ![t] = "ToolRunning"]
    /\ epoch' = [epoch EXCEPT ![t] = @ + 1]
    /\ dirty' = [dirty EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<
           scoreState, scoreEpoch, inFlightCount, toolDoneEpoch,
           toolResultPending, lastCommittedEpoch,
           scoreLaunchedWhileToolRunning, scoreStartedAfterToolDone,
           localToolStaleDrop
       >>

(*
  ToolFinish(t): Local tool completes (`AgentEvent::ToolDone`).
  Transitions `ToolRunning -> ToolDone`, bumps `epoch[t]` (`self.mark(&task)`),
  records `toolDoneEpoch[t]` and `toolResultPending[t] = TRUE`, and marks `dirty[t] = TRUE`.
  Can interleave arbitrarily with an in-flight scoring request under wall-clock jitter.
*)
ToolFinish(t) ==
    /\ toolState[t] = "ToolRunning"
    /\ epoch[t] < MaxEpoch
    /\ toolState' = [toolState EXCEPT ![t] = "ToolDone"]
    /\ epoch' = [epoch EXCEPT ![t] = @ + 1]
    /\ toolDoneEpoch' = [toolDoneEpoch EXCEPT ![t] = epoch[t] + 1]
    /\ toolResultPending' = [toolResultPending EXCEPT ![t] = TRUE]
    /\ dirty' = [dirty EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<
           scoreState, scoreEpoch, inFlightCount, lastCommittedEpoch,
           scoreLaunchedWhileToolRunning, scoreStartedAfterToolDone,
           localToolStaleDrop
       >>

(*
  InboxArrival(t): Optional non-local-tool event (peer message / external update)
  that calls `self.mark(&task)`, bumping `epoch[t]` and marking `dirty[t] = TRUE`.
  Included to demonstrate that `NoLocalToolStaleDrop` isolates local-tool races
  without falsely forbidding external inbox invalidations.
*)
InboxArrival(t) ==
    /\ AllowExternalInbox
    /\ epoch[t] < MaxEpoch
    /\ epoch' = [epoch EXCEPT ![t] = @ + 1]
    /\ dirty' = [dirty EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<
           toolState, scoreState, scoreEpoch, inFlightCount,
           toolDoneEpoch, toolResultPending, lastCommittedEpoch,
           scoreLaunchedWhileToolRunning, scoreStartedAfterToolDone,
           localToolStaleDrop
       >>

(*
  ScoreStart(t): `Agent::schedule_decisions` snapshots `task.material` (`epoch[t]`)
  and dispatches an asynchronous scoring request.
  - Guard `!self.inflight.contains(&t)` => `scoreState[t] = "None" /\ inFlightCount[t] = 0`.
  - Production fix `Agent::defer_decision_for_local_tool`:
    when `DeferForLocalTool = TRUE`, `toolState[t] /= "ToolRunning"` is required.
*)
ScoreStart(t) ==
    /\ dirty[t]
    /\ scoreState[t] = "None"
    /\ inFlightCount[t] = 0
    /\ (~DeferForLocalTool \/ toolState[t] /= "ToolRunning")
    /\ scoreState' = [scoreState EXCEPT ![t] = "ScoringInFlight"]
    /\ scoreEpoch' = [scoreEpoch EXCEPT ![t] = epoch[t]]
    /\ inFlightCount' = [inFlightCount EXCEPT ![t] = @ + 1]
    /\ dirty' = [dirty EXCEPT ![t] = FALSE]
    /\ scoreLaunchedWhileToolRunning' =
           [scoreLaunchedWhileToolRunning EXCEPT ![t] = (toolState[t] = "ToolRunning")]
    /\ scoreStartedAfterToolDone' =
           [scoreStartedAfterToolDone EXCEPT ![t] = toolResultPending[t]]
    /\ UNCHANGED <<
           toolState, epoch, toolDoneEpoch, toolResultPending,
           lastCommittedEpoch, localToolStaleDrop
       >>

(*
  ScoreReturn(t): Backend scoring finishes and returns `DecisionDone { material: scoreEpoch[t] }`.
*)
ScoreReturn(t) ==
    /\ scoreState[t] = "ScoringInFlight"
    /\ scoreState' = [scoreState EXCEPT ![t] = "ScoreReady"]
    /\ UNCHANGED <<
           toolState, scoreEpoch, epoch, inFlightCount, dirty,
           toolDoneEpoch, toolResultPending, lastCommittedEpoch,
           scoreLaunchedWhileToolRunning, scoreStartedAfterToolDone,
           localToolStaleDrop
       >>

(*
  DecisionCommit(t): `Agent::on_decision` sees `live_material == out.material`
  (`scoreEpoch[t] = epoch[t]`), commits the decision, clears `inflight`, and
  incorporates any pending completed local tool result (resetting `ToolDone -> Idle`).
*)
DecisionCommit(t) ==
    /\ scoreState[t] = "ScoreReady"
    /\ scoreEpoch[t] = epoch[t]
    /\ scoreState' = [scoreState EXCEPT ![t] = "None"]
    /\ scoreEpoch' = [scoreEpoch EXCEPT ![t] = 0]
    /\ inFlightCount' = [inFlightCount EXCEPT ![t] = @ - 1]
    /\ lastCommittedEpoch' = [lastCommittedEpoch EXCEPT ![t] = scoreEpoch[t]]
    /\ toolState' = [toolState EXCEPT ![t] = IF @ = "ToolDone" THEN "Idle" ELSE @]
    /\ toolResultPending' = [toolResultPending EXCEPT ![t] = FALSE]
    /\ scoreLaunchedWhileToolRunning' = [scoreLaunchedWhileToolRunning EXCEPT ![t] = FALSE]
    /\ scoreStartedAfterToolDone' = [scoreStartedAfterToolDone EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<epoch, dirty, toolDoneEpoch, localToolStaleDrop>>

(*
  StaleDrop(t): `Agent::on_decision` sees `live_material /= out.material`
  (`scoreEpoch[t] < epoch[t]`), emits `TraceOutcome::Stale`, drops the decision,
  clears `inflight`, and re-inserts `t` into `dirty`.
  Records `localToolStaleDrop[t] = TRUE` iff this decision was launched while a
  local tool was active AND that local tool completed after `scoreEpoch[t]`.
*)
StaleDrop(t) ==
    /\ scoreState[t] = "ScoreReady"
    /\ scoreEpoch[t] < epoch[t]
    /\ scoreState' = [scoreState EXCEPT ![t] = "None"]
    /\ scoreEpoch' = [scoreEpoch EXCEPT ![t] = 0]
    /\ inFlightCount' = [inFlightCount EXCEPT ![t] = @ - 1]
    /\ dirty' = [dirty EXCEPT ![t] = TRUE]
    /\ localToolStaleDrop' =
           [localToolStaleDrop EXCEPT ![t] =
               @ \/ (scoreLaunchedWhileToolRunning[t] /\ toolDoneEpoch[t] > scoreEpoch[t])]
    /\ scoreLaunchedWhileToolRunning' = [scoreLaunchedWhileToolRunning EXCEPT ![t] = FALSE]
    /\ scoreStartedAfterToolDone' = [scoreStartedAfterToolDone EXCEPT ![t] = FALSE]
    /\ UNCHANGED <<toolState, epoch, toolDoneEpoch, toolResultPending, lastCommittedEpoch>>

Next ==
    \E t \in Tasks :
        \/ ToolStart(t)
        \/ ToolFinish(t)
        \/ InboxArrival(t)
        \/ ScoreStart(t)
        \/ ScoreReturn(t)
        \/ DecisionCommit(t)
        \/ StaleDrop(t)

Spec == Init /\ [][Next]_vars

(*
  Safety Invariants
*)

\* 1. No scoring decision triggered for a task with an active local tool is ever
\*    dropped as STALE due to that local tool completing first.
NoLocalToolStaleDrop ==
    \A t \in Tasks : ~localToolStaleDrop[t]

\* 2. At most one scoring request per task without unserialized overlap.
SingleInFlightDecisionPerTask ==
    \A t \in Tasks :
        /\ inFlightCount[t] <= 1
        /\ (scoreState[t] = "None" <=> inFlightCount[t] = 0)
        /\ (scoreState[t] \in {"ScoringInFlight", "ScoreReady"} <=> inFlightCount[t] = 1)

\* 3. Completed local tool result is always incorporated before the next
\*    decision epoch is scored or a new local tool begins.
ToolCompletionNeverLost ==
    \A t \in Tasks :
        /\ (toolResultPending[t] => toolState[t] = "ToolDone")
        /\ ((~toolResultPending[t] /\ toolDoneEpoch[t] > 0) => lastCommittedEpoch[t] >= toolDoneEpoch[t])
        /\ (scoreStartedAfterToolDone[t] => scoreEpoch[t] >= toolDoneEpoch[t])

=============================================================================

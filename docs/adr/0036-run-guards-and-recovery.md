# ADR-0036: Guards on runs, stuck causes, and ending a run without the worker

- Status: Proposed (approved together with the architecture document)
- Date: 2026-12-01
- Architecture: sections 3.3, 5.3, 5.4, 5.6, 5.9, 8.6, 13.2

## Context

The reconcilers, leases, and fencing of ADR-0013 and the two locks of ADR-0014 keep run state consistent across restarts and partitions. Consistency is not enough for a team that runs unattended. A team can wake again and again on its own triggers without changing anything; a start can fail and be retried forever; an issue can wait on a delegated issue whose team is paused or out of budget, with nobody told; a run can sit in `starting` or `ending` on a worker that will never answer, with no way for a person to end it that does not depend on that worker. And a usage report that never arrives must not stop work: budgets must not wait on accounting. PRD D63 makes each of these a requirement (RUN-16, RUN-17, TEAM-21, ISS-15, AGT-19, and a sentence in AGT-1).

## Decision

- **One `runnable(team, issue)` function** returns why a team cannot start an issue, or nothing. The dispatcher uses it instead of its own checks, the assignment returns its cause to the caller, the issue's thread shows it, and a reconciler follows waits on other issues through it, so a delegated issue's cause is shown on every issue waiting on it, with one card per cause and member.
- **Caps and backoff in the dispatcher.** Runs started per issue and per team in a trailing window are counted in the dispatch transaction; at a cap the triggers stay unconsumed until the window allows. A member's own trigger is never capped. Failed starts and transient harness errors back off through `run.not_before` up to an attempt limit.
- **A no-progress hold.** A run records whether it made progress, by rules on what it changed. After N consecutive runs without progress, the issue gets a hold with reason `no_progress` in the same transaction.
- **`run.force_end` is a platform operation.** It marks the attempt lost, advances the attempt number without a placement so the old attempt is fenced, ends the run as `stopped`, releases its locks and checkout lease, and is audited. It needs nothing from the worker. Issues stuck in a short-lived state past its timeout are marked as needing recovery and offer it. Any hold can be released by whoever may release its scope.
- **Accounting never blocks.** Budgets count reports as they arrive; a run without a report has unknown usage; nothing waits on a report. Usage is the one kind of frame accepted from a fenced attempt.
- **No unbounded input on a command line.** The adapter contract passes input through the protocol or a file, and the contract tests check it.

## Alternatives considered

- **Detect liveness instead of progress.** A healthy process that loops is exactly the case to catch, so the guard counts what a run changed, not whether it ran.
- **A rate limit per tool call only.** The write limits of section 9.5 already bound one run; they do not bound a chain of short runs, each under every limit.
- **Ask the worker to cancel, and wait.** It is the normal stop, and it stays. It cannot be the only one, because the worker may be gone, and fencing already makes a platform-side end safe.
- **Wait for usage to settle before releasing a budget hold.** Precise, but a lost report then stops an organization. Counting late reports when they arrive keeps the overshoot bound of ADR-0026 and never blocks.
- **Notify on every stuck issue.** A paused team with twenty waiting parents would raise twenty cards; one card per cause and member says the same thing once.

## Consequences

- The dispatcher's checks have one implementation, which the interface, the API, and the toolset share, so they cannot disagree about why nothing runs.
- A team stuck in a loop costs at most N runs and the cap's window before a person is asked.
- A forced end can leave work on the old worker after its last checkpoint; it is offered as a separate checkpoint when the worker returns, and on a shared checkout the next writer on that worker waits for it.
- Late usage can push a scope past its limit after the fact; the next dispatch sees it, as with any overshoot.
- The run table gains `not_before`, `made_progress`, and `usage_state`, the issue `stuck_cause`, and holds a new reason. The defaults (12 runs an hour per issue, 60 per team, 5 runs without progress, backoff up to 30 minutes and 5 attempts) are settings.

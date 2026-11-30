# ADR-0014: The team queue and the execution lock are partial unique indexes

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 5.3

## Context

D22: one team per issue, and a team works on one issue at a time. TEAM-7: other issues wait in the team's queue by priority. D25: a waiting issue does not hold the team. ISS-5: an execution lock so two teams never work the same issue.

## Decision

A team is busy exactly while it has a run that has not ended. Two partial unique indexes on `run`, on `team_id` and on `issue_id`, both `WHERE state <> 'ended'`, enforce both rules in the database. There is no queue table: a team's queue is the set of its issues that have unconsumed triggers and no hold, ordered by priority and trigger age. A waiting issue has wait rows and no run, so it holds nothing; when a wait resolves it inserts a trigger and the issue rejoins the queue.

## Alternatives considered

- **A queue table with explicit enqueue and dequeue.** A second representation of "this issue needs attention" that must be kept consistent with triggers.
- **Locks in application code or advisory locks held for a run's duration.** Advisory locks die with a connection; application locks die with a process. A run lasts hours and must survive both.
- **Keep the team reserved while its issue waits.** Contradicts D25.

## Consequences

- Double dispatch is a constraint violation, not a race to reason about.
- A trigger for a waiting issue never preempts the team's active run; it queues at its priority.
- Reassigning an issue with an active run must stop that run first.

# ADR-0013: Orchestration as reconcilers over Postgres, with leases and fencing

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 5.4 to 5.6

## Context

RUN-3: runs are durable and continue with no client connected. PRD section 10: "The platform survives a restart without losing a run: in-flight runs resume or are retried from the last committed step. Worker disconnects never corrupt issue state." WRK-10: a disconnected worker's runs wait and resume on reconnect.

## Decision

All run state is rows: `trigger`, `wait`, `hold`, `run`, `run_attempt`. The orchestrator is a set of idempotent reconcilers woken by a job table and by periodic sweeps; it keeps nothing of record in memory. A run is placed on a worker as a numbered attempt that holds a lease renewed by heartbeats. The attempt number is a fencing token carried by every frame and every brokered credential request; anything from a stale attempt is rejected. Workers keep harnesses running and spool events while disconnected. After a lost worker or a crash, a new attempt resumes the harness session with a fixed continuation message.

## Alternatives considered

- **A workflow engine (Temporal, Restate).** Gives durable execution, but adds a required service, and the long-running activity here is a third-party CLI on another machine that the engine cannot replay.
- **In-memory state machines persisted on change.** Fast to write, but a restart then needs a recovery path that is tested far less than the normal path. Reconcilers have only one path.
- **Kill runs when the worker disconnects.** Simple, and wrong for laptops that sleep: WRK-10 says runs wait.

## Consequences

- A platform restart is invisible to runs.
- Exactly-once effect for events needs the (run, attempt, sequence) key and the worker's spool.
- Fencing protects everything that passes through the platform. It cannot recall what a partitioned harness does directly with credentials it already holds; brokered credentials are short-lived for that reason.

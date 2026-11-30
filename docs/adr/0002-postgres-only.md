# ADR-0002: Postgres is the only required stateful dependency

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 2.2, 5.3, 11.3, 11.4
- PRD decisions: D37 (the owner, 2026-11-30)

## Context

PRD section 10 states: "Postgres as the only required stateful dependency; object storage on local disk or any S3-compatible store." The platform still needs a job queue, locks, a way for replicas to wake each other, and a durable event stream. INS-11 (P1) also asks for a "try it" mode "with an embedded database".

## Decision

Use Postgres for all of them. Jobs are rows claimed with `FOR UPDATE SKIP LOCKED`. Mutual exclusion is partial unique indexes and advisory locks. The inter-replica bus is `LISTEN/NOTIFY` carrying coalesced wake-ups only, at most one notification per replica every 25 ms; data is always read from tables by cursor. A single replica uses in-process channels instead. The bus is a trait so that a broker can be added later without touching callers.

There is one SQL dialect. The "try it" mode is one container image that bundles Postgres and the server, not a SQLite backend.

## Alternatives considered

- **Redis for queue, locks, and pub/sub.** A second stateful service to install, back up, and secure, for work Postgres does adequately at the stated scale (1,000 concurrent runs).
- **NATS or another broker for events.** Better fan-out throughput, but a required dependency and a second source of truth for stream position. Kept as a possible optional implementation of the bus trait.
- **SQLite for the embedded mode.** Would require every query in two dialects, without row-level security, SKIP LOCKED, or LISTEN/NOTIFY, on the code paths the design depends on most. The evaluation mode would not be evaluating the real system.

## Consequences

- Backup and restore (INS-5) is one database dump plus the object store.
- NOTIFY's global commit lock is kept irrelevant by coalescing; this must be load-tested at the scale target before v1.0.
- Between replicas, live text advances in quarter-second steps rather than per token. Within one replica it is per token.
- INS-11 is met by one container with Postgres bundled. The owner accepted this reading of PRD v1.0's "embedded database" (D37), and PRD v1.1 words INS-11 this way.

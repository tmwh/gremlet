# ADR-0001: The platform is one binary with selectable roles

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 2.2, 2.4, 2.5

## Context

The PRD requires a one-command install on one host with a footprint of 2 CPU and 4 GB (INS-1, section 10), and later horizontal scaling of stateless services on Kubernetes (INS-6). The platform has three kinds of work: serving the API and streams, holding worker connections and ingesting events, and running orchestration loops.

## Decision

`gremlet-server` is a single binary built from one Cargo workspace. It has three roles, `api`, `gateway`, and `orchestrator`, selected with `--roles`. The default runs all three in one process. The roles are separate crates that depend on a shared operation registry and never on each other, and they communicate only through Postgres rows and the bus interface, so that running them in separate processes changes nothing but configuration.

## Alternatives considered

- **Microservices from the start.** Three or more deployables, a broker, and service discovery contradict the footprint and the one-command install, and the team building this is small.
- **A monolith with no internal seams.** Would make INS-6 a rewrite: in-memory state shared between request handlers and orchestration loops is exactly what prevents a second replica.

## Consequences

- Compose runs one server container. Kubernetes runs the same image as two Deployments.
- No role may keep state of record in memory. Every orchestration loop must be an idempotent reconciler over rows.
- The crate dependency rules are checked in CI; a role crate importing another fails the build.

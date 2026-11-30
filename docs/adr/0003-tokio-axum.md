# ADR-0003: Tokio and axum

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 16.2

## Context

The stack is Rust (D8). The platform serves REST, Server-Sent Events, WebSockets for workers and terminals, an OAuth server, and an MCP endpoint, and embeds static assets. The worker is a long-lived network client that supervises child processes.

## Decision

Tokio is the async runtime for both binaries. The platform's HTTP layer is axum. Middleware is written as `tower` layers. TLS, where the binaries terminate or originate it, is `rustls`.

## Alternatives considered

- **actix-web.** Comparable performance and maturity, but its own actor-flavoured runtime setup and middleware model; libraries the design relies on (the MCP SDK, the OpenAPI tooling, tower middleware) target the hyper and tower stack first.
- **poem or salvo.** Bundle OpenAPI generation, which the operation registry replaces anyway, and have much smaller communities.
- **async-std or smol.** No ecosystem reason to leave Tokio.

## Consequences

- One async model across server and worker; shared client middleware (retry, tracing, auth).
- axum is pre-1.0 and has breaking releases; the HTTP surface is generated from the operation registry, which confines an upgrade to one crate.

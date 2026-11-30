# ADR-0007: Worker identity: Ed25519 key pair, pairing code, enrollment token

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 4.2

## Context

WRK-3: "Pairing by short-lived code or pre-shared enrollment token; the platform issues a per-worker credential that can be revoked." PRD section 10: "Workers authenticate with revocable per-worker credentials over TLS." Workers sit behind proxies that terminate TLS.

## Decision

Each worker generates an Ed25519 key pair and registers the public key, either interactively (an eight-character code confirmed by a member, in the shape of the device authorization grant) or unattended (an enrollment token bound to an organization and pool, with expiry and a use count). The worker then authenticates by signing a platform nonce bound to the instance id and receives a ten-minute opaque access token. Revocation is a flag on the worker row, checked on every token mint and frame batch.

## Alternatives considered

- **A bearer secret issued by the platform.** Simplest, but the platform must store something equivalent to the secret, and a database leak then compromises every worker.
- **Mutual TLS with client certificates.** Strong, but the operator's reverse proxy terminates TLS; passing client certificates through it is fragile and proxy-specific.

## Consequences

- The platform never holds a worker credential.
- Enrollment tokens are the only pre-shared secret; they are stored hashed, limited, and single-use for autoscaled workers.
- Re-adding a revoked machine is a new pairing with a new key.

# ADR-0020: Envelope encryption with an operator-held master key

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 10.5
- Refined by: ADR-0038 (key versions, the master key binding, secret scopes)

## Context

PRD section 10: "Secrets are encrypted at rest with a key the operator controls." AGT-8: stored sessions are encrypted. SEC-4 (P2): external secret stores. A hosted service is planned, so keys must be separable per tenant.

## Decision

A 256-bit master key supplied by the operator (environment variable or key file) wraps one data key per organization and the instance's own secrets. Organization keys encrypt secret values directly and derive per-object keys (HKDF over the object hash) for everything in object storage. The cipher is XChaCha20-Poly1305 with tenant, identity, and key version as associated data. Key versions are stored with every ciphertext. Implemented with RustCrypto crates.

## Alternatives considered

- **Rely on disk or database encryption.** Does not protect a database dump or an object-store bucket, and gives the operator no key of their own.
- **Encrypt on the worker so the platform never sees session content.** The platform must display the same content as the transcript, so end-to-end encryption of the bundle would protect nothing.
- **A required KMS or Vault.** Violates self-hosting with no external services; supported later behind the same trait.

## Consequences

- Losing the master key loses all secrets and stored sessions; backup documentation must say so.
- Rotation is re-wrapping, not re-encrypting everything.
- Objects are deduplicated only within an organization.

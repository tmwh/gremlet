# ADR-0018: Authentication: opaque sessions, a built-in OAuth 2.1 server, sign-in through the GitHub App

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 9.4, 10.1

## Context

IAM-1: local accounts and GitHub sign-in in the MVP. IAM-7: revoke client sessions. MCP-3: the remote MCP server is used with OAuth or an API key. Self-hosting principle: no external identity service may be required.

## Decision

Passwords are hashed with Argon2id. Sessions and all tokens are opaque random values stored as hashes and looked up on every request. The web app uses a `__Host-` cookie with `HttpOnly`, `Secure`, `SameSite=Lax`, plus a custom-header and Origin check. The platform contains a minimal OAuth 2.1 authorization server (authorization code with PKCE, RFC 8414, 9728, 8707, 9207, Client ID Metadata Documents, legacy dynamic registration) used by MCP clients and by the CLI. GitHub sign-in uses the user-authorization flow of the same GitHub App that provides repository access. The first administrator is created with a one-time setup code.

## Alternatives considered

- **JWT access tokens.** Stateless verification, but revocation needs a denylist that is itself state, and the lookup they avoid is a primary-key read.
- **An external identity provider (Keycloak, Ory) as a required component.** Violates the single-dependency install.
- **A separate GitHub OAuth App for sign-in.** A second thing for the operator to register, with no benefit.

## Consequences

- Revocation is immediate everywhere.
- The OAuth server is security-critical code that we own; it is kept to the flows MCP requires and tested against the specification's conformance suite.
- SSO (P2) adds identity sources without changing sessions.

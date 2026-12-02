# Architecture decision records

One short file per significant decision in the [architecture](../architecture.md): the context, the decision, the alternatives that were considered, and the consequences. All records below are **proposed** and are approved together with the architecture document. ADR-0002, ADR-0006, ADR-0009, ADR-0019, ADR-0022, ADR-0026, and ADR-0028 name the decisions the owner made on 2026-11-30 (PRD D28 to D43). ADR-0029 to ADR-0031 implement the context model of PRD D44 to D51, ADR-0032 the worker's two variants of D54, and ADR-0033 plugins as Agent Plugins packages (D56). ADR-0008 to ADR-0011 are revised after the M0 harness spike.

A new decision gets the next number. A decision that replaces an earlier one says so in both files; records are never deleted.

| ADR | Decision |
| - | - |
| [0001](0001-modular-monolith.md) | The platform is one binary with selectable roles |
| [0002](0002-postgres-only.md) | Postgres is the only required stateful dependency |
| [0003](0003-tokio-axum.md) | Tokio and axum |
| [0004](0004-sqlx-rls.md) | sqlx with plain SQL, reversible migrations, and row-level security |
| [0005](0005-operation-registry.md) | One operation registry generates REST, OpenAPI, MCP tools, and the CLI |
| [0006](0006-worker-protocol.md) | Worker protocol: one outbound WebSocket with Protocol Buffers, HTTPS for bulk data |
| [0007](0007-worker-identity.md) | Worker identity: Ed25519 key pair, pairing code, enrollment token |
| [0008](0008-drive-harness-as-child-process.md) | Harnesses are driven as child processes over their native structured protocols |
| [0009](0009-adapter-contract.md) | A harness adapter contract with declared capabilities |
| [0010](0010-session-bundles.md) | The harness's session files are the source of truth, synced as an encrypted bundle |
| [0011](0011-stable-path.md) | Stable path: /workspace in containers, the harness's own relocation elsewhere, no rewriting |
| [0012](0012-shadow-git-checkpoints.md) | Workspace checkpoints with a shadow git repository |
| [0013](0013-reconcilers-leases-fencing.md) | Orchestration as reconcilers over Postgres, with leases and fencing |
| [0014](0014-queue-and-locks.md) | The team queue and the execution lock are partial unique indexes |
| [0015](0015-injected-toolset-shim.md) | The injected toolset is a stdio shim to the worker, proxied over the worker connection |
| [0016](0016-sse-realtime.md) | Server-Sent Events with cursors for client realtime; WebSocket only for terminals |
| [0017](0017-transcript-storage.md) | Transcript: normalized durable events in Postgres, ephemeral deltas |
| [0018](0018-authentication.md) | Authentication: opaque sessions, a built-in OAuth 2.1 server, sign-in through the GitHub App |
| [0019](0019-responsible-member-and-account-homes.md) | Responsible member and per-account harness homes |
| [0020](0020-envelope-encryption.md) | Envelope encryption with an operator-held master key |
| [0021](0021-workspace-runtimes.md) | Workspace runtimes on the worker and a capacity provider interface on the platform |
| [0022](0022-web-client.md) | Web client: a React single-page app on shadcn/ui, embedded in the server, PWA with VAPID web push |
| [0023](0023-monorepo-build.md) | One repository: Cargo and pnpm workspaces, just, GitHub Actions, cargo-dist |
| [0024](0024-identifiers-encodings.md) | Identifiers and wire encodings |
| [0025](0025-object-storage.md) | Object storage through one interface: local disk or S3-compatible |
| [0026](0026-usage-budgets-limits.md) | Usage ledger, budgets enforced at dispatch and at ingest, limit-aware account routing |
| [0027](0027-git-credentials-and-events.md) | Git credentials are brokered on demand; GitHub events arrive by webhook with polling as fallback |
| [0028](0028-provider-notices-and-acknowledgement.md) | Provider notices with a recorded acknowledgement; oh-my-pi subscription logins at the member's own risk |
| [0029](0029-context-compiled-from-addressed-rules.md) | Context is compiled per run from addressed rules |
| [0030](0030-native-instruction-files-and-workspaces.md) | Repository instruction files are an engineering-addressed rule; other teams get no checkout |
| [0031](0031-memory-by-index-no-subagent-memory.md) | Memory is organization, project, and team rules, read by index; no subagent memory |
| [0032](0032-desktop-app-and-cli.md) | The worker ships as a Tauri desktop app and as a CLI, both complete clients running the same worker library |
| [0033](0033-agent-plugins.md) | Plugins are Agent Plugins 1.0.0 packages, pinned by digest, turned into rules and brokered connections |
| [0034](0034-scripted-calls-through-workspace-cli.md) | Scripted toolset calls go through the workspace CLI over the shim's socket; no program tool |
| [0035](0035-workspace-policy.md) | A workspace policy per project, with parking of waiting issues and an optional shared checkout under a lease |
| [0036](0036-run-guards-and-recovery.md) | Guards on wakes and retries, stuck causes shown up the chain, and ending a run without the worker |
| [0037](0037-permission-trace-and-call-bound-approvals.md) | One permission decision with a trace, and approvals bound to the exact call |
| [0038](0038-key-versions-master-key-binding-and-secret-scopes.md) | Data key versions, the master key bound to the database, and who manages secrets in each scope |
| [0039](0039-container-per-process.md) | A container per process through the Docker command line, and the personal or shared rule on both sides |
| [0040](0040-database-local-change-feed-horizon.md) | A change feed horizon local to the database, so another database's long transaction does not stall the feed |
| [0041](0041-credentials-audiences-scopes-opaque-hashed-tokens.md) | Credentials: one check for every surface, opaque hashed tokens bound to a member, audiences and scopes, and what only a session may do |

## Template

```markdown
# ADR-NNNN: Title

- Status: Proposed | Accepted | Superseded by ADR-NNNN
- Date: YYYY-MM-DD
- Architecture: sections

## Context
## Decision
## Alternatives considered
## Consequences
```

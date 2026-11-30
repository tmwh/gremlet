# ADR-0015: The injected toolset is a stdio shim to the worker, proxied over the worker connection

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 9.3

## Context

AGT-5 and MCP-2: the worker injects the Gremlet toolset into every team's session, scoped by the team's permissions. PRD section 10: workspaces cannot reach platform internals. The agent in the workspace is the least trusted party in the system and reads untrusted content.

## Decision

Each harness session is configured with one MCP server whose command is `gremlet mcp-shim <socket>`. The shim forwards the harness's stdio to a Unix socket that the worker created for that workspace. The worker's local MCP server answers worker-local tools itself and forwards platform tools as `ToolCall` frames, which the gateway executes through the operation registry as the team principal. Identity comes from which socket the call arrived on, and from the run and attempt the worker stamps; the platform verifies that run is assigned to that worker.

## Alternatives considered

- **Point the harness at the platform's remote MCP endpoint with a per-run bearer token.** Reuses the remote server unchanged, but puts a network credential in the workspace where a prompt-injected agent can send it elsewhere, and requires a route from every workspace to the platform.
- **A localhost HTTP MCP server on the worker.** Avoids the shim process, but any process on the machine can reach a localhost port, and containers need network plumbing to reach the host.

## Consequences

- No toolset credential exists in the workspace, and containers need no route to the platform.
- Every harness must accept a stdio MCP server for one session. Claude Code and Codex CLI do, by flag and by protocol field. oh-my-pi has no flag: the adapter uses a private plugin directory or, as the verified fallback, a file in the workspace (architecture section 3.7).
- Toolset calls need the worker connection; during a disconnect they block briefly and then fail with a retryable error.
- Tool execution has one implementation, on the platform, for injected and remote callers alike.

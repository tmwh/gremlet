# ADR-0034: Scripted toolset calls through the workspace CLI, no program tool

- Status: Proposed (approved together with the architecture document)
- Date: 2026-12-01
- Architecture: sections 9.3, 9.5, 9.10, 12.5

## Context

A team's lead often needs many toolset calls in a row: list issues, read each one, comment on several. Each tool call is a full model turn, with its result in the context. Some agent environments add a tool that runs one program which calls many tools, so the model writes a short script instead of making twenty calls. PRD D57 asks for roughly the same capabilities a team would have in such an environment, and MCP-12 states the requirement: batching many calls in one script, with the same permissions, approval gates, audit, and rate limits as tool calls, and no credential in the workspace.

Gremlet already has two of the pieces. The `gremlet` CLI has one command per registry operation, generated from the registry (ADR-0005, section 12.5). The workspace has an authenticated channel to the worker, the socket the injected toolset's shim uses (ADR-0015), on which the worker stamps run, attempt, and call id.

## Decision

Gremlet adds no program tool. Inside a workspace, the worker puts the `gremlet` binary on `PATH` (bind-mounted read-only into containers) and sets `GREMLET_TOOLSET_SOCKET`. When that variable is set, the CLI's client commands send `tools/call` over the socket instead of calling an instance over HTTPS, so each command is one toolset call made as the team, in the current run, through the same registry path: authorization, audit, approval gates, and the per-run write limits of section 9.5. An agent batches by writing a script in whatever its shell offers.

## Alternatives considered

- **A program tool in the `gremlet` server.** A sandboxed interpreter (JavaScript or Python) inside the worker that exposes the toolset as functions. It needs its own runtime, sandbox, resource limits, and a language binding kept in step with the registry, and it is one more large tool definition in every turn. The workspace already has a shell and real interpreters.
- **A batch tool that takes a list of calls.** Cheap to build, but it cannot use one call's result in the next, which is most of the value of a script.
- **Nothing: one tool call per operation.** Keeps the design small, but long chains of reads stay expensive in context, which is the cost MCP-12 is meant to remove.
- **An API token in the workspace for the CLI.** Would let the CLI call the public API directly, but puts a credential where the agent and any code it runs can read it, against section 10 and MCP-12.

## Consequences

- No new runtime or sandbox: the CLI and the socket exist for other reasons, and scripted calls reuse them.
- A command for an operation outside the team's tool list fails exactly as the tool would; nothing a script does exceeds the team's grants.
- Rate limits per run bound a runaway script the same way they bound a runaway loop of tool calls.
- Calls from a subagent's shell are attributed to the subagent only where the harness lets the worker tell them apart (section 3.5); otherwise to the team, as for MCP calls (D39).
- The CLI gains a second transport. Its contract tests run every generated command over both.

# ADR-0009: A harness adapter contract with declared capabilities

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 3.3, 3.4, 11.1
- PRD decisions: D38, D39 (the owner, 2026-11-30)
- Revised: 2026-11-30, after the M0 harness spike ([spike-results.md](../research/spike-results.md))

## Context

AGT-1 defines what an adapter must do; AGT-14 asks for an SDK and contract tests so the community can add harnesses; AGT-15 requires different harnesses side by side. The research shows the three MVP harnesses agree on the shape (process, JSON lines, session files) and differ in detail: per-subagent tool limits, sandboxing, cost and limit reporting, how an MCP server is attached.

## Decision

One Rust trait pair, `HarnessAdapter` (probe, account status, login command, session layout, import, start, backfill) and `HarnessSession` (events, deliver, interrupt, answer permission, shutdown), in a crate that depends on nothing platform-specific. An adapter declares capability flags; the platform, the scheduler, and the clients read the flags instead of assuming. Adapters emit one normalized event vocabulary and keep unmapped native events as raw. A run ends when the harness is quiescent, including its background subagents. A contract test suite runs every adapter against a scripted stub in CI and against the real pinned harness nightly.

## Alternatives considered

- **The lowest common denominator, no capability flags.** Would drop steering, per-subagent tools, or cost wherever one harness lacks them.
- **A wire protocol for out-of-process adapters from the start.** Needed for the generic adapter of AGT-3 (P1); for the three in-tree adapters it adds a process and a protocol with no user.
- **Let each adapter define its own event shapes.** Moves the differences into every client.

## Consequences

- A new harness is one crate and one passing test suite.
- Clients must handle absent capabilities (no cost, no reasoning, partial tool limits) as normal cases, and show the two the owner accepted for M1 plainly: the unreadable brief on Codex CLI (D38) and partial per-subagent tool limits on Codex CLI and oh-my-pi (D39).
- The contract was revised after the M0 spike, before anything was built on it. The spike implemented it for Claude Code, Codex CLI, oh-my-pi, and a generic ACP adapter, and needed four changes: `session_layout` returns concrete files and can fail (two harnesses need a directory scan); `import_session` takes the loaded bundle and returns the session id and what was rewritten; `HarnessSession::events` returns an owned stream taken once, so the worker can steer and answer permissions while it reads events; and an adapter's event mapper keeps the account home and run directory, because some mappings need a file the harness just wrote (Codex CLI's subagent roles). No end reason was missing.
- A generic ACP adapter (AGT-3, P1) fits the contract without changes to the trait, at reduced capability values: no roster, no account or limit state, no relocation, no steer in ACP v1 ([harness-acp.md](../research/harness-acp.md)). The capability flags carry the difference, which is what they are for.

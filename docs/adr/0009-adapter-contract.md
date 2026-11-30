# ADR-0009: A harness adapter contract with declared capabilities

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 3.3, 3.4, 11.1
- PRD decisions: D38, D39 (the owner, 2026-11-30)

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
- The contract is revised after the M0 spike, before anything is built on it.

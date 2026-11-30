# ADR-0031: Memory is organization, project, and team rules, read by index; no subagent memory

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 20.9, 20.12

## Context

D48: memory exists at the organization, project, and team level only; there is no subagent memory, and a subagent gets from the team's memory what the lead passes in its brief; team memory is in the MVP in a minimal form; a team writes its own memory without a person's approval; people can read, edit, and delete entries; memory is loaded by index. Harnesses have memories of their own (Claude Code's auto memory in the session's `memory/` directory, Codex's memories database) that are per session or per machine and do not follow a team.

## Decision

1. A memory entry is a rule with `kind = memory`, owned by a team (P0), a project, or the organization (P1), stored like every rule (ADR-0029), addressed by default to the lead within its owner's scope, in index mode.
2. The lead reads and writes through lead-only toolset tools (`memory_list`, `memory_read`, `memory_write`, `memory_delete`), without approval, audited and rate-limited, at most 200 entries of 8 KB per team. Deletion archives; versions are kept.
3. Entries written by an agent are index-only; only a person can make an entry load always.
4. The adapters switch harness-native memory off where a switch exists.
5. No storage exists below the team: no subagent memory table, folder, or tool.

## Alternatives considered

- **Use the harness's own memory.** Free, but per session or per machine, different per harness, invisible to people, and lost when a team changes worker or harness (against D50).
- **Memory as a free-form Drive folder the agent writes with file tools.** Simple, but loaded whole or not at all, unversioned per entry in practice, and writable by any subagent.
- **Approval for memory writes.** Safer against poisoning, but the owner decided against it; index-only loading, attribution, limits, and people's review bound the risk instead.

## Consequences

- Memory follows the team to any worker and any harness, because it is on the platform and reaches the harness only through the bundle.
- A hostile text an agent read can persist as a memory entry until a person removes it, but never as standing system text.
- Enforcing "lead only" depends on attributing a tool call to a subagent; where a harness does not, the call acts for the team, which still writes only team memory.

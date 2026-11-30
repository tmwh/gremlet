# ADR-0011: Stable path: /workspace in containers, the harness's own relocation elsewhere, no rewriting

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 6.7
- Confirmed: 2026-11-30 by M0 spike test S6 ([spike-results.md](../research/spike-results.md))

## Context

Harness sessions contain absolute paths. The PRD's risk table proposes mounting workspaces at the same path on every worker. D4 puts workers on personal computers as worktrees, and WRK-20 allows working in the member's own checkout. The research found that all three harnesses resume a session from a different working directory and tell the model the directory changed, that old paths stay in the history, and that Claude Code freezes its first system prompt unless told otherwise.

## Decision

Wherever Gremlet controls the filesystem (containers, pods, microVMs) the workspace root is always `/workspace`, and the account home and run directories are at fixed paths too, so nothing changes between such workers. On host directories the root is per machine. When a session is restored under a different root, the adapter uses the harness's own facility (Claude Code resume with the system-prompt snapshot off and a fixed project key; Codex `thread/resume` with the new `cwd`; oh-my-pi `session unpack --cwd`) and Gremlet adds one notice to the next input stating the old and new roots. Gremlet never edits paths inside session files.

## Alternatives considered

- **Rewrite absolute paths in session files on import.** Makes the history consistent, but the files hold signed and encrypted blocks that must stay byte-exact, and a rewritten session is one no vendor tests.
- **One fixed path on every machine, including laptops.** No directory is writable without administrator rights and identically named on macOS, Linux, and Windows; and the member's own checkout has a path Gremlet does not choose.
- **Containers everywhere.** Solves the path, but contradicts D4 and WRK-20.
- **A private mount namespace mapping the workspace to /workspace on hosts.** Possible on Linux without root; not on macOS or Windows.

## Consequences

- Moves between container workers are exact.
- After a move to or from a host directory, the model sees old paths in its history and a notice; it may try an old path once.
- An operator who administers all machines can set the same worker root everywhere and get exact paths on hosts too.
- If a harness fails to resume after a move, the fallback is a new session seeded from the transcript.
- Spike test S6 confirmed the decision: all three harnesses resumed sessions moved between macOS (a root under the user's home) and a Linux container (another user, `/workspace`), in both directions, with Gremlet rewriting nothing inside the session files, and no model used an old path. Resuming under another account remains unproven.

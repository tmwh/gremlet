# ADR-0012: Workspace checkpoints with a shadow git repository

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 6.5

## Context

WRK-11: uncommitted work is snapshotted to the platform continuously so that an issue's work can be restored on another worker. Workspaces are git worktrees, plain folders without any repository (NCW-1), or container volumes. A checkpoint must not disturb the agent's own git state (index, branch, stash).

## Decision

The worker keeps, outside each workspace, a shadow git directory whose work tree is the workspace root. A checkpoint stages the whole tree into the shadow repository with a private index (respecting ignore files and a per-file size cap), writes a commit, and uploads an incremental `git bundle` since the previous checkpoint. For git workspaces the shadow repository borrows objects from the real one through alternates, and the checkpoint also records each worktree's branch, head, and unpushed commits. Checkpoints are taken after tool results while the tree is dirty (at most every 30 seconds), at the end of every run, and before a move. The worker drives the `git` executable.

## Alternatives considered

- **Refs inside the user's repository (refs/gremlet/…).** No second object store, but writes into a repository the member may be using, and does nothing for plain folders.
- **Tar or rsync snapshots.** Works for any folder, but full copies each time, no deduplication, and no relation to git history.
- **Filesystem or volume snapshots.** Fast, but specific to a filesystem or a container driver, and unavailable on a member's laptop.
- **A git library instead of the executable.** Bundles, worktrees, alternates, and credential helpers are complete only in the CLI.

## Consequences

- One mechanism for repositories and plain folders, incremental and content-addressed.
- Ignored files (dependencies, build output) are not captured; a restored workspace runs the project's setup again.
- Files over the size cap are listed as skipped in the checkpoint and shown to the person before a move.
- git is a hard requirement on every worker.

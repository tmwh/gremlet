# ADR-0035: A workspace policy per project, with parking and an optional shared checkout

- Status: Proposed (approved together with the architecture document)
- Date: 2026-12-01
- Architecture: sections 7.2, 7.4, 7.5, 7.7, 8.5

## Context

The owner plans to run Gremlet on very large repositories, where several checkouts of the same repository on one machine are too slow or too big (PRD D61). The design gave each open issue its own worktree, kept until the issue closes (RUN-7), from one bare mirror per repository per worker. Disk therefore grew with the number of open issues. It also assumed a full checkout, clones fast enough to treat any worker as a target, and a checkpoint scan cheap enough to run every 30 seconds.

## Decision

A project sets a workspace policy that a worker or a team can override, field by field; a team's setting wins over a worker's, and a worker's over the project's, while sparse paths add up:

- **Mode:** a worktree per issue (the default), a clone per issue in a container that borrows the worker's objects, one shared checkout per project and worker under a lease, or a member's existing checkout used the same way.
- **Fetch shape:** full, blobless, or shallow, with sparse paths from the project and the team template.
- **Limits:** the most workspaces per project and worker, a disk budget, and what happens after an issue closes.

When a limit is reached, waiting issues are parked: checkpointed, their directory removed, restored on their next run. The mirror is the worker's one object store per repository, with copy-on-write seeds where the filesystem allows. Placement prefers workers that already hold the repository. A shared checkout is one slot per project on a worker, and dirty state is parked and cleaned before the next lessee takes it.

Repository access is a team attribute: write, read, or none. A writer has exclusive use of the copy it writes. Readers share read-only copies at the revision each run pins, kept separate from any writer's checkout. The worker enforces read-only with a read-only mount in a container, an OS sandbox around the harness on a personal computer that denies writes under the copy (spike tests S12 and S13 showed it confines all three harnesses on macOS), and otherwise a private copy-on-write copy; no push credential is ever brokered to a reader.

## Alternatives considered

- **Keep a directory per open issue and rely on disk.** Simple, but disk grows with the backlog and not with the work being done.
- **Always one shared checkout per project.** Smallest disk, but it serializes every team of a project on a worker and turns every issue switch into a branch switch over the whole tree. As an option, it serves the repositories that need it.
- **A virtual filesystem that materializes files on access.** Effective at very large scale, but it needs a kernel extension or a service per platform, which a self-hosted worker on a person's laptop should not require.
- **Readers attached to the writer's live checkout.** It costs no extra copy, but readers would see half-done edits and branch switches, and two readers of different revisions could not share it.
- **Read-only by instruction only.** Cheap, but an agent can ignore an instruction; the worker has to enforce it.
- **Shallow clones by default.** Fast to fetch, but they break merge bases and rebases on long-lived branches; blobless partial clones keep history at little cost.

## Consequences

- Disk on a worker follows the number of active teams instead of the number of open issues.
- A parked issue's first run after parking pays a restore. For a large tree the copy-on-write seed and sparse paths make that seconds rather than minutes.
- The scheduler gains a lease and a preference for warm workers. A run can wait on `checkout_busy` or `disk_pressure`, each shown as a named cause.
- Checkpoints ask git for changed paths instead of scanning, and adapt their interval on a large tree.
- Moving an issue whose repository the target lacks prefetches first and cuts over when the target is warm.
- A worker holds the writers' copies plus one reader copy per revision being read, instead of one copy per team.

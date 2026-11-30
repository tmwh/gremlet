# ADR-0010: The harness's session files are the source of truth, synced as an encrypted bundle

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 6.1 to 6.4

## Context

D19 and AGT-8: sessions are stored on the platform, synced continuously, encrypted, and restorable on any worker with the same harness. RUN-6: every run on an issue resumes the same session. The research shows each harness keeps a session as a small set of files, mostly append-only JSON lines, and can resume from those files alone after they are copied to another configuration root (Claude Code and Codex verified by file copy, oh-my-pi through its own pack and unpack).

## Decision

Each adapter names the files that make up a session (the bundle). The worker syncs the bundle after every completed item: changed files are split into 1 MiB chunks, new chunks are uploaded by hash, and a manifest listing files and chunks is committed atomically. The platform encrypts chunks with the organization's key. At the start of an attempt the worker compares its local version with the platform's and restores when the platform is newer or the files are absent; the platform's manifest always wins. Restoring uses the harness's own relocation facility. The bundle never contains credentials. The transcript is a separate, normalized projection for reading and is not used to resume, except as the seed of a new session when a bundle cannot be used.

## Alternatives considered

- **Reconstruct sessions from the platform's normalized transcript.** Harness-independent storage, but each harness's session format is private, versioned, and contains signed or encrypted blocks that cannot be regenerated.
- **Sync the whole configuration root.** Simple, but it contains the member's login, which must never leave the worker.
- **Use the harnesses' own cloud or remote session features.** Not available for all three, and would put session storage outside the self-hosted platform.
- **Sync only at the end of a run.** Loses a whole run when a laptop lid closes.

## Consequences

- A lost worker costs at most the last two seconds of the harness's writing.
- A session is bound to a harness, and to a harness version at least as new as the one that wrote it.
- Side stores outside the bundle do not travel (file-edit checkpoints, harness-internal queues and memory databases); the design does not depend on them.
- Resuming on another operating system and as another user is proven by M0 spike test S6 for all three harnesses; resuming under another account is still unproven.

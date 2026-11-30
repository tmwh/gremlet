# ADR-0008: Harnesses are driven as child processes over their native structured protocols

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 3.1, 3.2

## Context

D3: the agent's brain is an existing agent CLI; Gremlet has no loop of its own. The worker is Rust (D8). The research found that Claude Code, Codex CLI, and oh-my-pi each expose a long-lived, structured protocol on standard input and output: stream-json with control requests, the app-server JSON-RPC, and RPC mode. The same research found that provider terms tie subscription use to the unmodified official binary.

## Decision

The worker starts the unmodified harness binary as a child process, one per run attempt, inside the workspace runtime, and speaks that harness's own protocol directly from Rust: `claude -p --input-format stream-json --output-format stream-json`, `codex app-server` on stdio, `omp --mode rpc`. The process lives for the whole run, so messages can be steered into it and permission prompts answered, and exits when the run ends. Each run gets an environment built from nothing and a Gremlet-owned configuration root.

## Alternatives considered

- **Embed the vendors' SDKs (TypeScript or Python).** Adds a second language runtime to every worker and still ends in the same child process; the SDKs are wrappers around the protocols above.
- **Drive the interactive TUI through a pseudo-terminal.** Works for any CLI but parses screens instead of events; brittle across releases and loses structure (tool inputs, usage, subagent attribution).
- **One-shot invocations per message (print mode, exec).** Simplest, but there is no running process to steer or interrupt, and Codex's one-shot mode rejects every approval request.
- **One long-lived harness server per member, shared by runs.** Fewer process starts, but it couples runs to each other, does not fit one container per workspace, and two of the three harnesses take roster and tool configuration only at launch.
- **Agent Client Protocol where offered.** A common protocol would be attractive, but only one of the three offers it, and it lacks parts of the native protocols the design needs.

## Consequences

- Three protocol clients to maintain, each pinned to tested harness versions and covered by the contract suite (AGT-14).
- Pinning is the worker's job, not the account home's: the M0 spike saw Claude Code update the member's install during a sign-in, oh-my-pi replace its own binary, and oh-my-pi's Google login download the newest `agy`. The worker installs exact versions in its own directory, launches them by full path, and switches every updater off (architecture section 3.2).
- The harness binary is never modified or wrapped, which is the condition under which providers permit subscription sign-in.
- Claude Code's line format is documented as internal and changes between releases; unknown events are stored raw and never dropped.
- Codex's queue API and some fields require its experimental capability flag; the adapter uses only what the contract needs.

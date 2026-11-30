# ADR-0033: Plugins are Agent Plugins 1.0.0 packages, pinned by digest, turned into rules and brokered connections

- Status: Proposed
- Date: 2026-11-30
- Architecture: section 21 (and the edits it lists in 21.12)

## Context

D56: Gremlet is a conforming client of the Agent Plugins specification 1.0.0, with the requirements of PRD section 8.20 (PLG-1 to PLG-11) at P1. The standard fixes the package (a directory with a closed `plugin.json`, Agent Skills under `skills/`, MCP servers in a closed `mcp.json`, reverse-domain extension namespaces) and how a client loads it, including narrow failure boundaries, path containment, and the `PLUGIN_ROOT` and `PLUGIN_DATA` variables. It leaves distribution, installation, trust, permissions, and the handling of secrets to the client, and it gives a plugin no way to declare the credentials its servers need. Gremlet already has a context compiler (section 20) and an injected toolset served through a stdio shim (section 9.3); its connection model (AGT-13) was a table row.

## Decision

1. The platform fetches packages, from a git commit or an uploaded archive, and stores them as a canonical tree of content-addressed blobs identified by a digest; a worker receives packages only by digest. Nothing from a package runs on the platform.
2. One pure crate implements the standard's loading rules and is used by the platform at import and by the worker at launch. Gremlet recognizes the 1.0.0 identifiers only, supports `stdio` and `streamable-http` servers, skips `sse` and loopback remote servers as unsupported, ignores every extension namespace, and never fetches a schema.
3. An installation belongs to the organization, a project, or a team. Its immutable versions pin a package digest with the installer's selector and credential bindings, and derive, in the same transaction, one index-mode skill rule per skill (`source = plugin`, key `<plugin>/<skill>`) and one connection per server.
4. Every external MCP connection, from a plugin or added by hand, reaches the harness as one more stdio entry of the existing shim, `gremlet mcp-shim <socket> --server <key>`. The worker's connection proxy starts a stdio server in the workspace runtime with its own environment (its literal `env`, its bound secrets, `PLUGIN_ROOT`, `PLUGIN_DATA`, and nothing from the harness), or connects to a remote server from the worker process with the connection's authorization. It applies the team's mode per connection, and the roster's per-subagent list where it can attribute a call.
5. Nothing is installed or updated without a person seeing the exact package; a team can only propose, through a gate that is fixed on for teams; widening updates need an explicit confirmation; installations never update by themselves.

## Alternatives considered

- **Let each harness launch plugin servers natively from its own configuration.** Fewer moving parts and native per-subagent limits on Claude Code, but credentials would sit in configuration files or in the harness's environment, every harness would need its own secret and OAuth handling, the per-team mode could not be applied to calls, and ACP and oh-my-pi would need other paths again.
- **Copy plugin skills into the owner's Drive as ordinary skills.** Reuses section 20.3 unchanged, but separates a skill from the package version it came from, makes rollback per plugin a multi-file operation, and lets an edit drift from the reviewed package.
- **Workers fetch packages themselves.** Simpler on the platform, but every worker would need repository access, reviewed and executed content could differ, and PLG-1 forbids it.
- **Follow a branch and update automatically when nothing widens.** Convenient, but a plugin's skills are instructions, and D49 lets instructions change only with a person.
- **Run every plugin server in its own sandbox.** Stronger isolation, but it changes what PLG-10 promises and needs a sandbox on every kind of worker; the proxy keeps it possible later without changing the harness side.

## Consequences

- Plugin skills and connections appear in the effective-context view with their plugin, version, digest, and source, and need no new delivery path in any adapter.
- The M0 and M1 designs must carry a list of MCP entries, keep secrets out of harness configuration, allow `context_item` content that is not a Drive file, treat rule keys as opaque, record file modes, give connections an owner and a source, and support gates fixed on for teams (section 21.12).
- A plugin's code still runs with the team's workspace permissions, on a personal worker with the member's user rights; review, pinning, and per-team scoping are the controls, and the review screen says so.
- Per-subagent connection limits are native on Claude Code only and enforced by attribution elsewhere, as for tools (D39).

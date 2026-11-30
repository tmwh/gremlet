# ADR-0030: Repository instruction files are an engineering-addressed rule; other teams get no checkout

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 20.3, 20.8, 20.12

## Context

A repository's AGENTS.md and CLAUDE.md are written for engineers and are read by harnesses by themselves, including nested files on demand and, on oh-my-pi, several other vendors' files. The owner decided (D46) that they are one rule addressed to engineering by default, that a project can change that, that addressed project rules live in the repository as `.gremlet/rules/*.md`, and that a team outside the addressee does not see the native files, most reliably because its workspace is not a checkout. Whether any harness can be kept from loading those files inside a checkout was never verified.

## Decision

1. Each project with a repository has an implicit `native_file` rule whose addressee is `project.settings.native_instructions`, by default `{disciplines: [engineering]}`.
2. **The workspace kind follows the addressee.** A team whose disciplines match gets a checkout and reads the native files through its harness's own discovery (admitted); the compiler adds them for subagents that the harness leaves out. A team that does not match gets a workspace that is not a checkout, and reads code through read-only worker-local tools (`repo_tree`, `repo_read`, `repo_search`, `repo_log`) against a bare mirror kept outside every workspace.
3. **Suppression inside a checkout is P1 and per harness**: used only for a team that needs a checkout outside the addressee, or for one subagent outside it, and only on a harness where test S11 proved the switch. Otherwise the team gets no checkout, and the roster editor states when a subagent will see the files.
4. **`.gremlet/rules/` is read from the default branch only**, at the commit last synced, never from an agent's working branch. A project can switch repository rules off for a repository it does not trust.

## Alternatives considered

- **Suppress native discovery on every harness and deliver the files through the compiler.** Uniform and exact, but depends on switches that are unverified on every harness and absent on ACP, and loses on-demand loading of nested files that engineers rely on.
- **A read-only checkout in a subdirectory of a non-engineering team's workspace.** Harnesses load nested instruction files on demand when the agent reads files there, so it would leak the files it is meant to hide.
- **Read repository rules from the branch in the workspace.** Lets an agent change its own instructions by editing a file, against D49.

## Consequences

- The management team of the M1 demo needs no harness feature to be kept from the repository's instructions.
- Teams without a checkout cannot run code; work that needs to run code goes to an engineering team through the tracker, which is the PRD's model anyway (TEAM-5).
- A project that addresses native files to a non-engineering discipline gives that team a checkout; a project that addresses them to nobody needs a verified switch on every harness its teams use.
- The bare mirror adds disk use per worker and one more git operation the worker runs with hooks disabled (section 15, T2).

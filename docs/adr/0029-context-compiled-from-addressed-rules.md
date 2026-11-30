# ADR-0029: Context is compiled per run from addressed rules

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 20 (20.1 to 20.7, 20.10, 20.11)

## Context

PRD v1.1 described instructions as layers (instance, organization, project, repository files, member, role) assembled in a fixed order (AGT-7), skills in one line (AGT-12), and memory only as the session and a team Drive (TEAM-11). The owner rejected layers: a repository's AGENTS.md would be read by a management team and a development team alike, and each needs different things. The owner's model (D44 to D51): the unit is a rule with an owner, an addressee, and a load mode; it covers instructions, skills, and memory; Gremlet compiles the context per run for the lead and each subagent; everything is stored on the platform, versioned, and visible in an effective-context view.

The three harnesses differ in what they load by themselves: all three take appended system text and per-subagent instructions; native skills and path-scoped rules exist in some, with per-session delivery unverified; ACP has neither a system prompt field nor skills. Every harness does take the Gremlet toolset.

## Decision

1. **One rule model.** A rule is a Markdown file with YAML front matter (`description`, `load`, `to`, `lock`, `enabled`), keyed by file name, in one format in repositories, on the platform, in templates, and in the bundle. Platform rules are files in reserved folders of the owner's Drive, indexed in `context_item` and `context_item_version` and changed only through context operations.
2. **One compiler.** Before every attempt the orchestrator compiles a bundle for the lead and each roster entry: match selectors per agent (disciplines, teams, roles, labels; paths become triggers), resolve keys from the broadest owner to the narrowest with locks, enforce a size budget by demotion to index, and order the always text by owner under source headings. The bundle is content-addressed, recorded on the attempt, and materialized in the run's meta directory.
3. **Delivery native where possible, toolset otherwise.** Always text uses each harness's appended system text and per-subagent definitions. Index rules use a native skill mechanism where a per-session one is verified, and otherwise an index block plus `rule_read` in the toolset. Label triggers go into the run's opening input. Path triggers use a native mechanism where verified, otherwise a conditional index line and a worker-side watcher that delivers the rule by steer. The adapter declares which applies (capability flags), and the interface shows it.
4. **The effective-context view is the compiler in explain mode**, exposed as the operation `context.effective`.
5. **Agents change rules and skills only through approval or a merged pull request**; the `context_change` gate cannot be switched off for team principals.

## Alternatives considered

- **Keep layers and let each harness load native files.** Simple, but cannot address different teams or subagents, gives different results per harness, and lets repository files reach teams they were not written for. Rejected by the owner.
- **Write rules into the workspace in each harness's native format** (`.claude/rules`, `.codex`, `.omp/rules`). Uses native loading fully, but writes into the repository, needs project trust on Codex, cannot differ per subagent, and leaves files a checkpoint or commit can capture.
- **Deliver everything through the toolset only.** Uniform, but loses the system text's weight and prompt caching for always rules and native skill loading where it exists.
- **Dedicated tables for rule bodies instead of Drive files.** Equivalent, but would duplicate versioning, retention, and browsing that Drive already has.

## Consequences

- Instructions, skills, and memory share one store, one matcher, one compiler, and one view; the view cannot disagree with what a run receives.
- A rule change takes effect at the next run; a run keeps the bundle it started with.
- Load modes are uneven across harnesses, and the gaps are named (architecture section 20.14). Path triggers and per-session native skills depend on the M0 spike's tests S10 and S11.
- The adapter contract gains one input (the bundle) and three capability flags; section 3's instruction layers are replaced by it when the spike revises that section.

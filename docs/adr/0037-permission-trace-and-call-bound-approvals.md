# ADR-0037: One permission decision with a trace, and approvals bound to the exact call

- Status: Proposed (approved together with the architecture document)
- Date: 2026-12-01
- Architecture: sections 3.8, 8.5, 8.8, 9.2, 9.5, 9.12

## Context

Permissions in Gremlet come from several places: a team's capability groups, the responsible member's own role, gates set at three scopes, a team's mode for each connection, repository access, the harness's permission policy, and what a harness can enforce for a subagent (D39). A person who asks why a team could or could not do something needs one answer, and an answer computed separately from the decision drifts from it. Approvals of tools on external connections were "approve once" or "save as rule" without saying what exactly was approved, so an approval for one call could be read as approval for another, and a tool added to a server after review arrived with the connection's permission. PRD D63 adds an effective-permissions view (GOV-13) and approvals bound to the call (GOV-14).

## Decision

- **The authorization step returns a decision with its trace**: each rule consulted, its scope, its source, and its result. The effective-permissions view and the dry run call the same step; a grant the trace cannot name fails the test suite.
- **An approval stores the exact call**: the arguments, a hash of their canonical form, the tool's definition hash, and an expiry the server sets. "Approve once" covers that hash only. A deferred connection call is executed unchanged by the worker at the start of the issue's next run, as guarded platform operations are executed unchanged (section 9.5); a harness prompt is answered in place.
- **Saved rules fix chosen arguments**, may be limited by uses or an expiry, and go stale when the tool's definition changes.
- **Each connection's tools are rows with a definition hash.** A tool first seen after the connection was added or last reviewed starts off.

## Alternatives considered

- **A separate permission report.** Simpler to write, but it would be a second implementation of the rules and would drift.
- **Approve by tool name only.** That is the old "approve once", and it lets a different call ride on an approval meant for one.
- **Let the agent retry the call with an approval id.** It works, but the retried arguments must then be compared again, and the person approved a call that the agent re-issues. Executing the stored call keeps one rule for platform operations and connection tools.
- **Inherit the connection's mode for new tools.** Convenient, but a server update could add a tool that sends, deletes, or pays, with permission granted before anyone saw it.

## Consequences

- One function is on the hot path of every call and must stay fast; the trace is built only when asked for.
- A connection call that needs approval costs the team a run boundary, as a guarded platform call already does.
- A changed tool definition makes its saved rules stale, so a server update may raise asks that the previous version did not need.
- New tables: `connection_tool` and `tool_rule`; `approval` gains the hash, definition hash, and expiry columns.

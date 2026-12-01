# ADR-0019: Responsible member and per-account harness homes

- Status: Proposed (approved together with the architecture document). Superseded in part by D67 (PRD v1.8, 2026-12-01): an account home belongs to a worker, one per harness, and no longer to a member's account; the responsible member no longer selects an account (architecture 10.3, 10.4). Refined by D70: the account home is the harness's standard location for the worker's operating-system user, and the rule against using the person's own harness configuration directories is withdrawn (architecture 10.4).
- Date: 2026-11-30
- Architecture: sections 10.3, 10.4, 3.9
- PRD decisions: D29, D30, D36 (the owner, 2026-11-30)

## Context

D11 and AGT-4: credentials belong to members, who sign in through the harness's own flow; Gremlet never extracts or relays subscription tokens. AGT-17: a run uses only its responsible member's accounts. The research found that each harness takes its configuration root from an environment variable, keeps its login in or keyed by that root, and that two of the three keep sessions in the same root. It also found that Anthropic forbids third parties to collect, store, or intermediate credentials, that Codex requires one machine per login file, and that oh-my-pi rotates between logins inside one root on its own.

## Decision

An issue has one responsible member, fixed at creation and changed only by an explicit takeover or handover; a run copies it at dispatch. Each `harness_account` has, on each worker where it is used, an account home: a directory Gremlet creates and passes as the harness's configuration root. One home holds exactly one account. The member signs in there through a terminal that runs only the harness's login command. A home is never the member's everyday configuration directory, never shared between members, never copied to the platform or to another worker. The worker refuses a run whose responsible member does not own the named account. API-key accounts are member secrets delivered per attempt and need no home sign-in.

## Alternatives considered

- **Use the member's existing ~/.claude, ~/.codex, ~/.omp on personal computers.** No second sign-in, but teams would inherit personal plugins, hooks, and MCP servers, behave differently per machine, and Gremlet would write into directories it does not own.
- **Store subscription tokens on the platform and inject them.** Makes any worker usable at once. Contradicts AGT-4 and Anthropic's terms.
- **Responsibility follows the last member who commented.** Closest to the wording of PRD v1.0; moves sessions between people's accounts on any comment. Not built: the owner decided that responsibility changes only by an explicit takeover or handover (D29).
- **A volume per account that follows the member's work between workers.** The login would stay in the harness's own store, but Gremlet's infrastructure would carry it from machine to machine: intermediating under Anthropic's terms, and against Codex's one machine per login file. Not built (D30).

## Consequences

- A subscription account is usable only on workers where its owner signed in; moves and placement check this first.
- Ephemeral workers can use only API-key accounts (D30).
- A subscription account also needs its owner's acknowledgement of the provider notice before it can be signed in (ADR-0028).
- A minimal sign-in terminal is required in the MVP although the general terminal is P1 (D36).
- Switching account for an issue means copying its session bundle from one home to another on the same worker.

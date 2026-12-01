# ADR-0026: Usage ledger, budgets enforced at dispatch and at ingest, limit-aware account routing

- Status: Proposed (approved together with the architecture document). Superseded in part by D67 (PRD v1.8, 2026-12-01): there is no routing across a member's accounts; a limited worker login makes runs wait, and D31's default holds without a switch (architecture 13.4).
- Date: 2026-11-30
- Architecture: section 13
- PRD decisions: D31, D32 (the owner, 2026-11-30)

## Context

AGT-9: usage attributed to issue, agent, team, project, member, and organization, with subscription usage in tokens and limit windows and an estimated price. GOV-1 and GOV-2: budgets in tokens, run time, runs, and currency, with alerts and automatic pause. AGT-10: detect limits, continue on another account by the member's rules, fall back to an API key when allowed, otherwise wait for the reset. The platform sees no model traffic; it knows only what each harness reports, which differs per harness.

## Decision

Every usage report becomes one append-only `usage_record` row carrying all attribution dimensions. Budgets are rows of (scope, metric, period, limit) with counters incremented in the same transaction as the usage insert; they are checked before dispatch and on every increment, and exhaustion places a hold and stops the runs in scope. The worker also enforces the remaining allowance locally. Cost is the harness's figure where it reports one and an estimate from a price table otherwise, always labelled. Limit state is observed per account from the harness's best source. Routing picks, among the responsible member's accounts present on the worker, the first that is not limited in the member's order; a limit during a run ends the attempt and routing runs again; with nothing usable the run waits for the earliest reset. Routing between subscription accounts of the same provider is off until the member enables it for that provider (D31).

## Alternatives considered

- **Proxy model traffic through the platform to meter it exactly.** Exact numbers and central limits, but subscription traffic cannot be proxied without handling the member's token, and every token would take a detour through the platform.
- **Compute budgets by aggregating the ledger on demand.** No counters to keep consistent; too slow to check on every usage report at the scale target.
- **Let the harness rotate accounts itself where it can.** oh-my-pi does this; it would bypass the responsible-member rule and Gremlet's accounting.

## Consequences

- A budget can be overshot by at most one model request, or one turn where a harness reports per turn.
- Subscription cost figures are estimates for comparison, not charges.
- Limit state is an observation and can be stale when an account is also used outside Gremlet.
- Whether a session resumes under another account is proven per harness in the M0 spike; where it does not, the run waits instead of switching, and the member can choose to continue at once in a new session seeded from the transcript (D32).

# ADR-0041: Credentials: audiences, scopes, and opaque hashed tokens

- Status: Proposed
- Date: 2026-12-01
- Architecture: sections 8.3, 9.4, and 10.1.

## Context

A member reaches Gremlet from the web app with a session, and from the CLI, scripts, and MCP clients with credentials of their own (MCP-3, CMD-4). A credential that leaves the browser is copied into files, terminals, and other programs, so it must carry less than a session can: only where it is used, only what it is for, never more than its member may do at the time of each call, and never the power to make another credential. A run must never borrow a person's credential either: a team acts only through its worker connection and its live attempt, with the reach of the team (H6 of the threat model).

## Decision

1. **One check for every surface.** `Platform::authenticate(credential, organization, audience)` is the only path from a bearer credential or the session cookie to a principal, for the REST API, the change stream, `GET /v1/session`, and later `/mcp`. It returns the member and a grant: a session, or a token with its audiences and scopes. Calls go through `Platform::call_as`, which holds a token to its grant before the operation runs.
2. **Tokens are opaque, random, and hashed.** A personal access token is `gremlet_pat_`, the organization's id as 32 hex digits, an underscore, and 256 random bits in URL-safe base64. Only its SHA-256 is stored, with its last four characters for the list; the value is shown once. The OAuth tokens to come use the prefixes `gremlet_oat_`, `gremlet_ort_`, `gremlet_oac_`, and `gremlet_odc_`.
3. **The organization is in the token, so the lookup stays in the tenant.** As with enrollment tokens, the platform reads the organization from the token and looks the hash up in a transaction of that organization, under the forced tenant policy. No table or function reads tokens across organizations, and no definer function is needed.
4. **The member's role is read on every request.** A token stores scopes, never a role. The member's current role, narrowed by visibility and by the token's scopes, decides each call, and an expired or revoked token, a removed member, or a disabled person fails on the next request. Nothing is cached.
5. **Audience is a hard boundary.** `api` admits the REST API, the change stream, and the session read; `mcp` admits `/mcp`, which serves only operations exposed to remote MCP and so none of the person-only ones. A token without the request's audience is `unauthenticated`. A personal access token names its audiences when it is made, with no default.
6. **Scopes are `read` and the capability groups a token can use.** One table in `credentials.rs`, `SCOPES`, names each scope with a line of description and whether only owners and admins hold it; `api_token.scopes` lists it with `allowed_by_role` for the caller, `api_token.create` refuses a scope the member's role does not hold, and the check of every call reads it. An operation runs for a token only when the token holds the operation's capability, or `read` for an operation that only reads. `secrets.manage` and `pull_requests` are not scopes, because a token writes no secret and only a team's run calls the pull request operations. Three scopes are elevated, because they change what teams may do or where they run: `teams.manage`, `staffing`, and `workers`. The operations that change a team's grants, tools, repository access, responsible member, or worker (`team.create`, `.move`, `.update`, `agent.add`, `.update`, `template.instantiate`, `.import_apply`, `.save_team`, `hire.submit`, `run.force_end`, `worker_repository.prefetch`) need their elevated scope, never `read` or `issues`, so a member adds a project and hires a team from an MCP client only with those scopes ticked (US-27.1).
7. **Every operation says whether a token may call it, and the default is no.** `TOKENS_MAY_CALL` names the operations a token may call; every other operation answers a token `session_required` (403). `TOKENS_NEVER_CALL` names the rest, and a registry test fails for any operation in neither list or in both, so a new operation is a session's until someone decides otherwise. A token never calls an operation that mints, approves, or ends a credential (`api_token.create`, enrollment tokens, worker pairing, `member.revoke_credentials`, the GitHub App flows), opens a terminal or a harness sign-in, writes a secret or a harness key (`ask.answer` included, since it can store one), decides what a person must approve (`approval.decide`, gate and hiring policies, and the organization's settings, which hold the run guards), or changes where runs work on a worker (workspace policies, which can move runs out of a container or onto a checkout on the host). Consent and device approvals, role changes, access grants, invitations, and password resets join that list as they are built.
8. **No secret holds a Gremlet token.** A secret value containing any of the prefixes is refused, so a member's token cannot reach a run's environment.

## Alternatives considered

- **JWT access tokens.** They save a lookup but cannot be revoked before they expire, and revocation on the next request is a requirement (IAM-7).
- **A route table, or a definer function, from hash to organization.** It works, but it is a second path into the token tables. Naming the organization in the token, as enrollment tokens already do, keeps every read inside the tenant policy.
- **Scopes as single operations.** Precise, but a consent screen of two hundred operations is not one a person can read; the capability groups are what grants already use.
- **Tokens that inherit the role at creation.** A demoted member's old tokens would keep the old role.

## Consequences

- A request with a token costs one indexed lookup and, at most once a minute, a write of `last_used_at`.
- The organization's id is visible in a token. It is an identifier the member already sees, not a secret.
- Bearer credentials that are not valid are limited per address (60 a minute) in each replica's memory, like sign-in failures, until the limits move to Postgres with the multi-replica bus. The credential is checked first, so a valid one is never refused, and a session cookie that ended never counts. The address is the one sign-in failures use, with the same rule for a proxy on a private network.
- Sessions belong to the person across organizations, so one organization's owner or admin revokes a member's tokens there, not the person's sessions.

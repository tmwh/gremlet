# ADR-0027: Git credentials are brokered on demand; GitHub events arrive by webhook with polling as fallback

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 14

## Context

GIT-1: a GitHub App per instance. GIT-2: agents clone, push, and open pull requests. GIT-9: any plain remote works. GIT-3 (P1): pull request events trigger runs. INS-9: installs on a LAN or tailnet are supported, where GitHub cannot deliver webhooks. Workspaces run untrusted code.

## Decision

The GitHub App is created with the manifest flow and also provides sign-in. Its private key stays on the platform. Git in a workspace authenticates through a credential helper that asks the worker, which asks the platform, which mints an installation token scoped to the run's project repositories, valid one hour, refused for a stale attempt. Plain remotes use the same helper with a stored project credential. Pull requests are created and merged through operations (merge is guarded). Events come from webhooks, deduplicated by delivery id; a reconciler also polls owned open pull requests with conditional requests, producing the same triggers with the same dedupe keys.

## Alternatives considered

- **Put a token in the workspace's git configuration or environment.** Simple, and leaves a broad, long-lived credential where untrusted code runs.
- **Let the agent use the member's own gh login.** Works on a personal worker, not in a container, and gives the agent the member's whole GitHub identity.
- **Webhooks only.** Excludes exactly the private installs the PRD requires documenting.

## Consequences

- A workspace never holds a credential that outlives an hour or reaches beyond the project's repositories.
- Polling makes webhooks an optimisation rather than a requirement.
- A pull request the agent opens outside the operation is adopted when submitted as a deliverable.

# Gremlet: M1 specification

| | |
| - | - |
| Status | v0.2 (2026-12-01). The owner accepted the six decisions of section 8 at their recommendations (PRD D65); M1 builds from section 6.1. |
| Implements | [Product requirements](product-requirements.md) v1.6, section 9 (the M1 demo) and section 14 (this is the second of the next documents). The requirements document is now v1.9: D66 to D72 were decided after this cut, so where the two differ, section 13.1 of the requirements wins and the stories below are read as the demo's own words. |
| Builds on | [Architecture](architecture.md) v0.6, sections 17.4 (W1 to W7) and 17.5 (G1 to G7); the code on master at 2e7292f |
| Design | [docs/design](design/README.md): ux.md, the prototype, handoff.md, themes.md |

## Contents

1. How to read this document
2. What M1 contains now
3. What exists on master
4. The demo as user stories
5. Coverage of every P0 requirement
6. The build plan
7. The exit
8. Decisions the owner made

## 1. How to read this document

Part one (sections 2 to 5) is the cut. Section 4 tells the fixed demo of PRD section 9 as numbered user stories (US-01 to US-28), in the order a new installation lives through them. Each story has acceptance tests that a person can follow by hand. Each test is tagged with how it is automated:

| Tag | Meaning |
| - | - |
| [E2E stub] | Automated in CI on Linux against a real server and a real worker, with the stub harness that speaks an adapter's protocol from a script (architecture 16.3). Runs on every pull request once its packages land. |
| [E2E real] | Automated against the real, pinned harnesses. For the M1 exit a person starts the runs on the owner’s Mac using the owner’s harness logins and records the results. The optional CI nightly runs when capped provider keys are configured (architecture 16.3). |
| [Mac] | Checked by a person on macOS, because CI has no macOS runner on pull requests: the desktop app, and write confinement without a container. |
| [Manual] | Checked by a person, because it needs a provider's sign-in, a real domain, or a phone. |

Section 5 maps every P0 requirement of PRD v1.8 to the stories that exercise it. Part two (section 6) is the build plan: work packages sized for one agent thread each, with their dependencies, estimates, and the tier of model each needs. Part three (section 7) is M1's acceptance and what it leaves unverified on purpose. Section 8 records what the owner decided.

Estimates use the architecture's unit: weeks of one engineer, or one agent thread, working steadily. M0 shows how to scale them: section 17.3 put Track B at two to three weeks, and B1 to B10 landed on master within about ten hours of wall-clock time, with several threads working in parallel. The ratios between packages are the useful part of the numbers; the calendar should be scaled by the pace M1's first packages actually show.

## 2. What M1 contains now

PRD section 9 calls M1 "a thin vertical slice through every layer", around a fixed demo: teams of agents develop Gremlet itself, directed by several people. The owner's decisions since that paragraph was written make the slice wider in seven places, and M1 still ships every P0 requirement (156 rows in v1.6):

| Decision | What it adds to the slice | Where it is no longer thin |
| - | - | - |
| D44 to D51, the context model | Rules addressed by owner, addressee, and load mode, compiled per run and per subagent, with an effective-context view and team memory (15 P0 rows in section 8.19) | A full compiler with delivery per harness, not a system prompt per team |
| D54, two worker variants | The desktop app with an embedded worker on macOS, and the CLI for servers | Two complete clients of the worker library, one of them native |
| D57, the toolset | Pull requests and CI through the toolset, a floor of tools on every harness, tools per audience, the CLI generated from the registry | The toolset is close to a general agent environment, not a handful of issue tools |
| D58, teams inside projects | Projects as containers; keys per project; moving issues between projects | Mostly model work; small |
| D59, D60, the org chart and staffing | Templates as trees, instantiating a subtree, staffing within a hiring policy, carved budgets, hire requests, an import preview, the subtree authority rule, a read-only org chart (D62) | The demo's one hire becomes a governed hiring system with policy, budget carving, and dismissal and revival |
| D61, large repositories | The workspace policy, blobless and sparse fetches, one copy per worker, parking, the shared checkout, reader copies with enforced read-only, fetching before a move, a large-repository fixture | A workspace manager that the paragraph did not need at all, on top of a spike (S12, S13) that has since passed on all three harnesses |
| D63, guards and recovery | Caps, backoff, a no-progress hold, stuck causes along delegation, ending a run without the worker, accounting that never blocks | Small packages, but on the run state machine, which is the hardest code in M1 |

The slice is still thin where the PRD keeps it thin: one deployment shape (Docker Compose on one host, plus the Railway image that already exists), three harnesses, GitHub as the only git host integration, the web app, the PWA and the macOS desktop app as the only interfaces, and only the default theme, Soot (the other built-in themes are CLI-3, P1).

## 3. What exists on master

A snapshot of the state M1 started from, taken at 2e7292f: the tables below describe what was built when this document was written, not what is on master now. The work packages of section 6.1 have since landed, and [docs/architecture.md](architecture.md) section 16 and the code itself are the current description of the layout.

Sizes are lines of Rust or TypeScript on master at 2e7292f.

| Area | State | Where |
| - | - | - |
| Server skeleton | Starts, validates configuration, connects to Postgres, runs migrations, serves `/healthz` and the embedded web app | `gremlet-server` (421) |
| Tenancy and identity | Row-level security with the cross-tenant test harness; users, members, organizations, sessions, the one-time setup code | `gremlet-db` (2,510), 6 migrations: identity, registry, issue, sign-in, worker, enrollment |
| Operation registry | Generates REST routes, `api/openapi.json`, `api/tools.json`, the audit row, and the change-feed row. Eight operations: `organization.get`, `issue.create`, `issue.list`, `worker.list`, `worker_pairing.confirm`, and three for enrollment tokens | `gremlet-ops` (3,673), `gremlet-api` (1,829) |
| Sign-in and realtime | Password sign-in, sessions and bearer tokens, the SSE change stream | `gremlet-api` |
| Worker protocol | v1 .proto files for every frame of section 4.4 (protocol, frames, run, session, workspace, toolset, terminal, pairing); the gateway implements Hello and Welcome, heartbeats, token refresh, availability, and reconcile. No run frames are handled yet. | `proto/`, `gremlet-proto` (227), `gremlet-gateway` (2,851) |
| Worker | Pairing by code, enrollment by token, keys in the keychain, connect and reconnect with backoff, inventory, doctor, the control socket with pause, resume, drain, and stop. It runs no work yet. | `gremlet-worker` (2,372), `gremlet-cli` (375, worker commands only) |
| Harness contract | The `HarnessAdapter` trait, capabilities, events, the host workspace runtime, a scripted stub harness and its adapter, and the contract suite for S1 to S11 | `gremlet-harness` (4,867) |
| Real adapters | Spike code for Claude Code, Codex CLI, oh-my-pi, and generic ACP (about 750 lines each), outside the workspace; the product adapter crates are empty | `spikes/harness/`; `gremlet-harness-*` (3 lines each) |
| Orchestrator, session store, integrations | Empty crates | `gremlet-orchestrator`, `gremlet-store`, `gremlet-integrations` |
| Web app | Shell with routes for every surface (most are placeholders), sign-in, setup, the issue list with live updates, the theme menu, the PWA service worker | `apps/web` (3,908), `packages/ui` (2,040, 16 components), `packages/sync`, `packages/api-client`, `packages/tokens` |
| Desktop app | Phases 1 and 2: Tauri shell, embedded worker in the tray, pairing from the app, the token in the keychain, native sign-in | `apps/desktop` (1,265) |
| Installation and release | Root Dockerfile, Compose file, Railway guide; tagged releases build six binary targets, multi-architecture images, signatures, SBOMs, and the unsigned macOS app | `deploy/`, `docs/deploy/railway.md`, `docs/release.md` |
| CI | Linux only: format, clippy, tests with Postgres, cargo-deny, buf, the generated-files check, the web build and tests, desktop clippy against Linux. No end-to-end suite yet. | `.github/workflows/ci.yml` |

The remote MCP server, OAuth, the CLI's client commands, and the end-to-end suite are planned in the documents and not yet in the code.

## 4. The demo as user stories

The cast for every story: the **owner** (administrator) and a **second member**; the owner's MacBook paired through the desktop app (a personal worker with worktrees) and a Linux server with Docker enrolled with the CLI (a shared worker with containers); the Gremlet project on its GitHub repository; a management team on Claude Code with the staffing grant, a standing development team on oh-my-pi, and a second development team on Codex CLI hired on demand.

### US-01. Install the platform with one command

The operator installs Gremlet on one Linux server and reaches it on a domain over TLS.

Requirements: INS-1, INS-3, INS-4, INS-9, INS-12, WEB-1.

1. [E2E stub] On a clean Linux host with Docker, the install command from the install guide asks only for the address and starts the platform, Postgres, and object storage on local disk; `/healthz` answers within two minutes and nothing else is installed on the host.
2. [E2E stub] A missing or malformed setting stops the server at startup with a message that names the variable and the expected form; the config file and environment variables give the same result.
3. [Manual] Behind the reverse proxy of the install guide, with TLS on a public domain, the web app, the SSE stream, and the worker connection work over https and wss; the guide's Tailscale and LAN-only setups are followed once each.
4. [Manual] The same image starts on Railway with `PORT`, `DATABASE_URL`, and `GREMLET_MASTER_KEY` configured, following docs/deploy/railway.md.
5. [E2E stub] The web app is served by the platform at the instance's address; no other service is deployed for it.

### US-02. First run: the administrator and the organization

The operator opens the instance for the first time and creates the first administrator and organization.

Requirements: INS-2, IAM-1, IAM-2.

1. [E2E stub] With the one-time code from the server log, the setup page creates the administrator (email and password) and the organization, then shows the empty-instance checklist with step 1 done (ux.md 6.9).
2. [E2E stub] The setup page refuses a wrong or used code, and once setup is done it redirects to sign-in.
3. [E2E stub] The checklist shows the worker install command and the model-provider step, and ticks each step when it is done from its normal place.

### US-03. Invite the other people

The administrator invites a second person, who joins as a member and sees what they are allowed to see.

Requirements: IAM-2, IAM-4, CLI-0, API-5.

1. [E2E stub] An invitation by link and one by email each create a member with the chosen role; the invited person lands on the shorter checklist of ux.md 6.9.
2. [E2E stub] An admin can change a member's role; a member cannot change roles.
3. [E2E stub] A private project and its teams are invisible to a member outside it, in lists, search, the API, and the toolset; fetching one by id answers exactly as a missing one does.
4. [E2E stub] Every action in this story is also done through the public API with the member's token, with the same result.

### US-04. Connect GitHub

The operator registers the instance's GitHub App and installs it on the repository.

Requirements: GIT-1.

1. [Manual] The guided setup registers a GitHub App for the instance from a manifest, stores its key, and installs it on the chosen repository; the settings page shows it connected.
2. [E2E stub] Against a recorded GitHub API, an installation token is minted per run attempt and refused for a stale attempt (architecture 5.6).

### US-05. Pair a laptop through the desktop app

A member installs the desktop app on a Mac, signs in, and pairs the computer as their personal worker without typing a code.

Requirements: WRK-1, WRK-2, WRK-3, WRK-4, WRK-5, WRK-20, DSK-1, DSK-2, CMD-1.

1. [Mac] The unsigned build opens after the install guide's one quarantine step, signs in to the instance, and shows the same issue list as the browser.
2. [Mac] "This computer" pairs the Mac; the approval shows the host name and operating system; the worker appears online with its inventory (OS, CPU, memory, disk, installed harnesses) and stays online after the window is closed.
3. [E2E stub] A worker connects outbound only, over one connection, and reconnects after the platform restarts; adding or removing a worker needs no restart.
4. [E2E stub] The personal worker takes only its member's issues; another member's issue never lands on it.

### US-06. Pair a server with the CLI and run work in containers

The operator enrolls a Linux server as a shared worker in a pool; its workspaces are containers.

Requirements: WRK-1, WRK-3, WRK-6, WRK-7, WRK-9, CMD-1.

1. [E2E stub] `gremlet worker enroll` with a token read from a file registers the server into the pool the token names; `gremlet worker doctor` passes.
2. [E2E stub] A project's default pool sends its issues to that pool's workers.
3. [E2E stub] On a shared worker every workspace is a container with no access to the host's home directory, the Docker socket, or other workspaces; a worktree is refused there.
4. [E2E stub] The worker's concurrency limit holds: with a limit of two, a third run waits with the cause shown.

### US-07. Sign a worker in, and set the organization's keys

A worker is signed in once per harness through the harness's own flow, after the person signing in reads the provider's notice: a personal worker by its owner, a shared worker by an owner or admin. An owner or admin sets the organization's API key per harness, which a worker without a login for that harness uses (D67).

Requirements: AGT-4, AGT-17, GOV-11.

1. [Manual] The sign-in dialog on a worker's page opens a live terminal restricted to the harness's sign-in command on that worker; the person completes the provider's flow; the worker shows the harness as signed in. Gremlet never displays, stores, or logs the credential.
2. [Manual] A worker's subscription login cannot be created or used until the person signing in acknowledges the current notice; for oh-my-pi the risk warning is shown and acknowledged first; on a shared worker the notice also says that every member's teams running there will use the login and recommends an API key.
3. [E2E stub] A personal worker's login serves only its owner's runs: with member B's personal worker signed in to the team's harness, member A's issue does not start there and says why.
4. [E2E stub] When an admin forbids unofficial clients, oh-my-pi subscription logins cannot be signed in on any worker and are not used for new runs.
5. [E2E stub] A worker without a login for the team's harness runs the issue on the organization's key for that harness; with neither, the run is not placed there and says `account_missing`.
6. [E2E stub] Only a personal worker's owner, or an owner or admin for a shared worker, can sign it in or out, and only an owner or admin can set the organization's keys; a team principal can do neither.

### US-08. Add the project, its repository, and its workspace policy

The operator adds the Gremlet project with its repository and chooses how the repository reaches workers.

Requirements: NCW-1, WRK-22, WRK-23, WRK-24, WRK-25, SEC-1, GIT-9, ISS-1.

1. [E2E stub] Adding a project with a repository through the GitHub App sets its key prefix (for example GRM) and default pool; a project without a repository is also possible and has a Drive.
2. [E2E stub] The default workspace policy is a worktree per issue with a blobless fetch; a sparse path set on the project materializes only those directories.
3. [E2E stub] One copy of the repository per worker serves every workspace of that repository there.
4. [E2E stub] With a limit of two workspaces per project on a worker, the least recently used waiting issue is parked and restored at its next run; a running workspace is never touched; disk pressure shows as a named cause.
5. [E2E stub] A project secret reaches a workspace as an environment variable and is never returned to a client or to the model in plain text; an issue secret overrides it.
6. [E2E stub] A project on a plain git remote with no host integration clones, branches, commits, and pushes; its deliverable is the pushed branch.

### US-09. Staff the project from a template

The operator instantiates the Gremlet template: a management team on Claude Code with the staffing grant over a standing development team on oh-my-pi.

Requirements: ORG-1, ORG-2, ORG-4, ORG-11, ORG-16, TEAM-1, TEAM-2, TEAM-4, TEAM-6, TEAM-20, AGT-15, GOV-1, IAM-4.

1. [E2E stub] Instantiating the built-in template under a person in the project shows the preview first (the resolved tree, each team's harness and model, the worker pool, grants, limits, budgets, and every default it applies) and then creates both teams with their reporting line.
2. [E2E stub] The development team has write access to the repository; the management team has none and gets a workspace that is not a checkout.
3. [E2E stub] Every agent has a name, a gremlin avatar, and a role.
4. [E2E stub] Importing a template file shows the same preview; a reference cycle or conflicting versions are refused; nothing the file did not state is filled in without being listed as a default.
5. [E2E stub] A budget set on the project (run hours per week) applies to both teams.

### US-10. Edit the rosters and the models

People edit the rosters of both teams and choose models and effort.

Requirements: TEAM-3, AGT-6, AGT-18, AGT-2.

1. [E2E stub] Adding a subagent with a name, a role, disciplines, a model, and tools is reflected in the harness's native subagent definitions at the next run; the team page states which tool limits the harness enforces.
2. [E2E stub] A model or effort the credential the team runs with cannot provide cannot be chosen; there is no silent fallback; an override on one issue applies to that issue only.
3. [E2E real] On each harness, the lead calls each subagent and the session attributes every event to the right agent.

### US-11. Tell the teams what they need to know

People write rules for the organization, the project, and each team, and check what each agent actually receives.

Requirements: AGT-7, CTX-1, CTX-2, CTX-3, CTX-4, CTX-5, CTX-6, CTX-8, CTX-9, CTX-10, CTX-13, CTX-14, CTX-16, CTX-17, GOV-7.

1. [E2E stub] A rule addressed to the engineering discipline reaches the development team's lead and subagents and not the management team; a rule addressed to a label loads only on issues with that label.
2. [E2E stub] A team rule replaces a project rule of the same name within its scope; switching a broader rule off is shown in the effective context with the reason.
3. [E2E stub] The repository's instruction files are one project rule addressed to engineering; the management team, outside that addressee, never receives them.
4. [E2E stub] A rule in `.gremlet/rules/` on the default branch applies; the same file changed only on a working branch does not.
5. [E2E stub] An agent's proposal of a new rule takes effect only after a person approves it; every rule has versions and one can be rolled back.
6. [E2E stub] The effective context of any team and subagent lists every rule that applies with its owner, source, version, selector, and load mode, every rule that does not with the reason, and how the harness delivers each; the same view is a toolset operation.

### US-12. Give the management team work; it delegates

A person gives the management team an issue in one sentence; it breaks the work down and files issues for the development team.

Requirements: ISS-1, ISS-4, ISS-5, ISS-6, ISS-8, ISS-10, ISS-15, ISS-17, ISS-18, TEAM-5, TEAM-7, RUN-1, RUN-8, MCP-1, MCP-2, MCP-4, MCP-11, AGT-5.

1. [E2E stub] Creating an issue from the command palette with one sentence and a team starts a run of that team's lead.
2. [E2E stub] The lead creates sub-issues for the development team through the toolset; each gets the project's key and lands in the team's queue by priority; the management team takes its next issue while it waits.
3. [E2E stub] An issue is assigned to one team at a time; a second team cannot run it.
4. [E2E stub] Assigning an issue to a paused team, or one whose worker is offline, says so at once with one action, in the interface, the API, and the toolset result.
5. [E2E stub] The run ends with an outcome (finished, waiting, needs you, failed, stopped) and an optional one-line note, shown on the issue and the team; status follows the work.
6. [E2E stub] Management tools are present only for the team that holds their grant; subagents get the reading and workspace tools; every call records its principal and the member it acts for.
7. [E2E stub] An issue that becomes ready with no assignee is assigned at once to the team of the first matching routing rule, or to the project's intake team when no rule matches; an issue kept in backlog is not routed until it leaves backlog, and an issue created with an assignee is left alone (ISS-17).
8. [E2E stub] An assignment by a rule or to the intake team is an ordinary one: it starts a run of that team's lead under the usual queue, issue lock, and guards; the issue's history says whether a rule (and which), the intake team, or a person assigned it (ISS-17).
9. [E2E stub] The intake team's lead reassigns the issue to a team of the project, or splits it into sub-issues; a team that received the wrong issue sends it back to intake with a comment, and the intake lead routes it again (ISS-18).
10. [E2E stub] When routing can start nothing, because the project has no intake team and no rule matches, or the team cannot run, the issue says so at once with the ISS-15 statement (ISS-17).

### US-13. Watch a run live and read the whole session

People watch both teams work from the web app, the desktop app, and a phone, and no client is needed for the work to continue. The person responsible for an issue opens a terminal into its workspace to look around while the team works (D71).

Requirements: RUN-3, RUN-4, RUN-10, CLI-1, API-2, TEAM-8, WEB-2, WRK-17.

1. [E2E stub] Agent text, reasoning summaries, tool calls, and results reach every watching client within 500 ms of the harness emitting them; a client that reconnects resumes from its cursor without gaps or duplicates.
2. [E2E stub] Closing every client changes nothing: the run finishes and the result is there when a client returns.
3. [E2E stub] The issue shows the full session of the lead and every subagent across all runs, with each run's trigger, duration, usage, and outcome.
4. [E2E stub] A change made in one client appears in every other within one second.
5. [E2E stub] The team page shows the lead and roster, what the team is working on, issues by status, its worker, its usage, and the limit state of the credential it runs with.
6. [E2E stub] The responsible member of an issue on a shared worker opens a terminal into its workspace from the issue view while a run is going; a shell starts in the workspace's directory and a command typed there runs on the worker; the run continues without interruption, and nothing typed or printed reaches the transcript, the agent's input, or any log.
7. [E2E stub] A member who can see the issue but is neither its responsible member nor an owner or admin cannot open a terminal on a shared worker, and on a personal worker only its owner can; a team principal cannot open one.
8. [E2E stub] On a container workspace the terminal is a shell in a container over the workspace, with no harness login mounted.
9. [E2E stub] The audit log records who opened and closed each terminal, on which workspace and worker, and when; an idle terminal ends after the idle time; a dropped connection reattaches within the grace and the PTY closes after it; opening a terminal beyond the limit per person or per worker is refused.

### US-14. Steer, interrupt, and chat with a team

Two people talk to the development team while it works, from the issue and from the team's chat.

Requirements: RUN-5, ISS-3, ISS-11, API-4, NTF-3, TEAM-14, TEAM-15, TEAM-16, TEAM-17.

1. [E2E stub] A steer is delivered after the current step and acknowledged; an interrupt stops the step within two seconds; each returns a receipt; the strip above the composer lists undelivered messages with send now, cancel, and edit; a message the run already took answers "too late".
2. [E2E stub] A message to an idle team opens a new issue titled automatically and starts a run; a message to a working team steers its current issue, or is filed as a new issue on request.
3. [E2E stub] Both people's comments show their authors; a mention of a member notifies them; an image attached to a comment shows in place.
4. [E2E stub] Sending the same comment twice with the same client key returns the first result marked as a duplicate.
5. [E2E real] On each harness, a steer changes the outcome of the turn it lands in.

### US-15. Ship a pull request, woken by CI

The development team branches, commits, opens a pull request, and fixes it when CI fails, without a person in between.

Requirements: GIT-2, GIT-3, MCP-9, MCP-10, RUN-2, RUN-6, RUN-7, RUN-9, ISS-7, NCW-2, GOV-5, WRK-14, TEAM-20, AGT-1, AGT-2.

1. [E2E stub] Against a recorded GitHub, the lead opens a pull request with the commit authorship the project chose; the issue moves to In review; the pull request is a deliverable on the issue.
2. [E2E stub] A failing CI result on that pull request wakes the issue's team at once; passing results are batched; the team reads the failing check's log through the toolset and pushes a fix.
3. [E2E stub] A team with read access cannot commit, push, or open a pull request, and receives no push credential.
4. [E2E stub] Every run of the team on the issue resumes the same session and the same workspace; the workspace is released when the issue closes.
5. [E2E stub] The lead registers a timer wait and a background command; the run ends, the team takes other work, and each event wakes the issue.
6. [E2E stub] No agent merges without an explicit instruction from an authorized person.
7. [E2E real] On each harness: shell commands, file edits including an image, a web fetch, and calling a subagent work in the workspace.
8. [E2E real] The adapter contract suite passes on the pinned version of each of the three harnesses in each person-started Mac release run; the stub suite passes in CI on every pull request.

### US-16. Deliver work that is not code

The management team writes a plan as a document in the repository and a report in the project Drive; a person reviews both.

Requirements: NCW-1, NCW-2, NCW-9, DRV-1.

1. [E2E stub] A Markdown deliverable in the repository has a rendered preview and a rendered diff and follows the pull request flow.
2. [E2E stub] A file written to the project Drive from a workspace becomes a new version with the run that wrote it; the Drive is browsable in the web app; an earlier version can be restored as a new one.
3. [E2E stub] A reviewer's "request changes" on a deliverable wakes the team with the comment.

### US-17. Ask a person, and wait for approval

A team asks a choice question, asks for a secret, and asks for approval of a guarded action; the right person answers.

Requirements: ISS-9, GOV-3, GOV-10, NCW-3, MCP-5, SEC-1.

1. [E2E stub] Each kind of ask moves the issue to Needs you, names who may answer, says what each answer will do, and is disabled with the reason for everyone else; the answer triggers a run.
2. [E2E stub] A secret given in an ask is stored as a secret and never appears in the transcript or a client response.
3. [E2E stub] A guarded call (for example a deploy command, or spending above a limit) is stored and executed unchanged only after approval; a team cannot raise its own permissions or budget, and no approval can be requested for that.
4. [E2E stub] Inside its workspace an agent acts without asking; an external-facing action asks by default.
5. [E2E stub] The worker decides the prompts its rules cover without asking the platform: a read or a write inside the workspace is allowed and one outside is denied, also through `..` and a symbolic link; a call to the run's own toolset server is allowed, and a call to any other MCP server goes to the platform; each decision is a `permission.decided` event that names the rule, the tool, the agent, and what was judged.
6. [Mac] On each of the three pinned harnesses, a real run's write outside the workspace is denied by the worker's rules and a prompt they leave becomes a `harness_permission` approval; on oh-my-pi a subagent's tool call goes through the same gate as the lead's (D72).

### US-18. Staff on demand within limits

Two issues can run at once, so the management team hires a second development team on Codex from a child template its own template lists, within its maximum, and dismisses it when the work is done.

Requirements: ORG-8, ORG-9, ORG-10, ORG-12, ORG-13, ORG-14, ORG-15, TEAM-13, TEAM-18, TEAM-19, GOV-1, GOV-3, MCP-5.

1. [E2E stub] With the first development team busy, the management team hires a second one automatically within the policy; the new team is named after its template with the next number, carves its budget from the manager's, and runs on Codex.
2. [E2E stub] While a fitting team is free, the hire is refused and the free team is named.
3. [E2E stub] At the maximum, or under the propose mode, the hire becomes a request card that shows everything it would create and who pays; approval creates the team and links both ways; a retried request never creates a second team.
4. [E2E stub] A hire is not made when no worker in the pool offers Codex with a credential for it, its own login or the organization's key (D67); the ask names what is missing.
5. [E2E stub] The managing team may pause and reassign within its subtree and may not change a child's grants, harness, or reporting line.
6. [E2E stub] With no open issue and no run, the hired team is dismissed (by the manager, or after the idle time); its budget returns; the next hire of that template brings it back with its memory.
7. [E2E stub] The read-only org chart shows the tree with on-demand teams marked, each manager's maximums and ceiling in use, and each branch's budget and open issues.

### US-19. Large repositories, readers, and a shared checkout

The owner's large repositories are in the first release: readers share a read-only copy, and one shared checkout serves writing teams one at a time.

Requirements: WRK-23, WRK-24, WRK-25, WRK-26, WRK-27, TEAM-20.

1. [E2E stub] On the large-repository fixture (W7), a ready workspace on a warm worker, a checkpoint, a lease hand-over, and a parked restore each meet the times W7 records.
2. [E2E stub] Two read-access teams on the same revision share one read-only copy; neither sees a writer's half-done edits; a write into the tree fails as a tool error and the agent uses the scratch path.
3. [E2E stub] With the shared-checkout mode, a second writing team waits while the first holds the lease; at release the first team's state is checkpointed and the tree cleaned; the second starts on its own branch.
4. [Mac] On macOS without a container, a reader runs under the OS sandbox around its harness: writes into the tree by the edit tool, the shell, a commit, a build tool's child process, and a subagent are refused as tool errors, the scratch path stays writable, and two readers of one revision share the copy (S13).

### US-20. Teams remember

The development team keeps its own memory, and people read and correct it.

Requirements: CTX-11, CTX-12, TEAM-11, AGT-22, AGT-23, RUN-18.

1. [E2E stub] The lead writes, reads, lists, and deletes memory entries through the toolset without approval; a subagent gets memory only through the lead's brief.
2. [E2E stub] A person edits an entry on the team page; the next run sees the edit; the change is versioned.
3. [E2E stub] Team rules and memory are managed on the team page and through the toolset.
4. [E2E stub] When the stub harness compacts a session, the transcript records a compaction event with the sizes before and after that it reports, the run's compaction count rises, and the full session shows the event (AGT-22).
5. [E2E stub] After a compaction that dropped the standing context, the adapter finds the compiled bundle's hash missing and delivers the bundle again; the lead's next turn has it, and the redelivery points the lead to the issue's plan and the team's memory (AGT-22, RUN-18).
6. [E2E stub] A team's compaction threshold is offered only for a harness that exposes one and is shown as not available for the others; Gremlet never drops or summarizes transcript content itself (AGT-23, RUN-18).
7. [E2E real] On each of the three pinned harnesses, a compaction brought about as S14 found is reported as an event, or its absence is shown as S14 recorded it, and the standing context is in force on the next turn (AGT-22).

### US-21. The inbox, notifications, and the phone

Each person works from their inbox, on the desktop and on a phone with push.

Requirements: NTF-1, NTF-2, NTF-3, WEB-4, ISS-2, ISS-8, WEB-2.

1. [E2E stub] The inbox lists the asks and approvals the member may answer, failed runs on their issues, and mentions; read state is per member and identical in every client.
2. [Manual] On a phone the web app is fully usable (inbox, issue with live run, chat, comment and steer) and installs as a PWA; an ask raises a web push that opens the issue.
3. [E2E stub] List views per team, project, and member, with filters, show the default statuses with their open or closed type (the board and saved views are P1, D65).
4. [E2E stub] Every surface WEB-2 lists exists and is reachable from the shell, including the diff viewer for a pull request and the terminal in a workspace.

### US-22. Move a team from the laptop to the server

Once the server has a credential for the team's harness, its own login or the organization's key (D67), the development team moves there and continues its open issues.

Requirements: WRK-11, WRK-12, TEAM-10, AGT-8.

1. [E2E stub] The move's preflight names a target without a credential for the team's harness and blocks until the target is signed in or the organization's key is set.
2. [E2E stub] After the move each open issue continues in the same session, with its uncommitted work restored from its checkpoint; on the large-repository fixture the target fetches first and cuts over when ready.
3. [E2E real] Where a harness cannot resume a moved session, the issue continues in a new session seeded from the transcript, and the interface marks it.
4. [E2E stub] Sessions are synced continuously and encrypted; a lost machine loses at most the work after the last checkpoint.

### US-23. A limit on a worker's login waits

A subscription limit on a worker's login makes the runs that need it wait for the reset and start again by themselves (D67).

Requirements: AGT-9, AGT-10, AGT-17.

1. [E2E stub] A limit error ends the attempt and marks the worker's login limited until the reported reset, or for a backoff when none is reported; the run ends as waiting, and the issue waits on a timer until the limit lifts, with an `account_limited` notice that names the login and the reset time; the team takes other work, and at the timer the issue starts a new run by itself that continues the team's session.
2. [E2E stub] The organization's key is not used as an automatic fallback for a limited login, and a run that waited on a limited subscription login is not moved to another subscription login of the same provider (D31, D67).
3. [E2E stub] Usage is recorded per run with tokens, run time, and cost or an estimate, attributed to issue, agent, team, project, member, and organization, and the attempt records which credential paid.

### US-24. Budgets stop a runaway team

A team that spends past its budget is stopped; a person raises the budget and work resumes.

Requirements: GOV-1, GOV-2, AGT-9, AGT-19.

1. [E2E stub] At 80 percent the people who can raise the budget are notified; at 100 percent the scope is held, its runs stop, and nothing new is dispatched in it; the worker enforces the allowance while disconnected.
2. [E2E stub] Raising the limit releases the hold and resumes each stopped issue.
3. [E2E stub] A withheld usage report never holds a budget, a dispatch, or a resume; the run shows its usage as unknown; the late report is counted when it arrives.

### US-25. Nothing gets stuck, and a person can always end it

The guards catch a looping team and a stuck delegation, and a person ends a run whose worker has vanished.

Requirements: RUN-11, RUN-16, RUN-17, TEAM-9, TEAM-21, GOV-9, ISS-15.

1. [E2E stub] A team that wakes itself without progress is held after five runs with one card; the run caps hold per issue and per team; a person's message is never held by a cap.
2. [E2E stub] A failed start is retried with backoff up to the attempt limit, then the run ends failed.
3. [E2E stub] A parent issue waiting on a sub-issue whose team is paused shows that cause; its responsible member gets one card, however many issues wait on the cause.
4. [E2E stub] With the worker gone, "end the run now" ends the run, frees the team and the issue, and fences the old attempt; when the worker returns, its leftover state is offered as a separate checkpoint.
5. [E2E stub] Stop on a run, pause on an issue or a team, and the global stop each hold until a person resumes.

### US-26. Survive a worker going offline and a platform restart

Runs survive the loss of their worker's connection and a restart of the platform.

Requirements: WRK-10, RUN-3.

1. [E2E stub] A worker that disconnects mid-run keeps working and spooling; on reconnect the spool replays and nothing is lost or duplicated.
2. [E2E stub] Restarting the platform during a run loses no run, trigger, wait, or event.

### US-27. Run Gremlet from an external MCP client and the CLI

A member adds a project and hires a team from an external MCP client, and does the same from the CLI.

Requirements: MCP-1, MCP-3, MCP-4, MCP-8, CMD-2, CLI-0, API-1, API-5.

1. [E2E stub] An MCP client signs in with OAuth (and, separately, with a personal access token), sees the tools the member's role allows, adds a project, and hires a team into it.
2. [E2E stub] `gremlet login` approves a short code in the browser; every operation in the registry is a CLI command; `gremlet issue follow` streams a run and `gremlet issue steer` steers it.
3. [E2E stub] The OpenAPI document and the generated TypeScript client cover every operation; list endpoints page by cursor; errors share one format; rate limits answer 429.

### US-28. Upgrade without losing work

The operator upgrades the platform during the demo.

Requirements: INS-4, RUN-3.

1. [E2E stub] Pulling a new version and restarting runs the migrations automatically; work in progress continues; the previous minor version's migrations reverse cleanly.
2. [E2E stub] A worker one minor version behind keeps working against the upgraded platform.

## 5. Coverage of every P0 requirement

Every P0 row of PRD v1.8 maps to at least one story; the table was checked by script against the PRD. The last column says why the requirement is in the demo: the paragraph of PRD section 9 needs it, a later owner decision added it, or it is partly beyond what the demo needs (section 5.1).

| Requirement | Priority | Stories | In the demo |
| - | - | - | - |
| INS-1 | P0 | US-01 | In the paragraph |
| INS-2 | P0 | US-02 | In the paragraph |
| INS-3 | P0 | US-01 | In the paragraph |
| INS-4 | P0 | US-01, US-28 | In the paragraph |
| INS-9 | P0 | US-01 | Partly beyond the demo (5.1) |
| INS-12 | P0 | US-01 | Partly beyond the demo (5.1) |
| WRK-1 | P0 (CLI on Linux and macOS, desktop app on macOS), P1 (Windows; desktop app on Linux) | US-05, US-06 | In the paragraph |
| WRK-2 | P0 | US-05 | In the paragraph |
| WRK-3 | P0 | US-05, US-06 | In the paragraph |
| WRK-4 | P0 | US-05 | In the paragraph |
| WRK-5 | P0 | US-05 | In the paragraph |
| WRK-6 | P0 worktree and container | US-06 | In the paragraph |
| WRK-7 | P0 | US-06 | In the paragraph |
| WRK-9 | P0 | US-06 | In the paragraph |
| WRK-10 | P0 | US-26 | In the paragraph |
| WRK-11 | P0 | US-22 | In the paragraph |
| WRK-12 | P0 (request by a team P1) | US-22 | In the paragraph |
| WRK-14 | P0 (shell, files, git), P1 (ports, previews, browser) | US-15 | In the paragraph |
| WRK-17 | P0 | US-13 | Added by D71 |
| WRK-20 | P0 (a personal worker through the desktop app or the CLI), P1 (sharing and approval prompts, the member's existing checkout, worker settings, folder scan) | US-05 | In the paragraph |
| WRK-22 | P0 | US-08 | Added by D61 |
| WRK-23 | P0 (full, blobless, sparse paths), P1 (shallow) | US-08, US-19 | Added by D61 |
| WRK-24 | P0 (one copy per worker; copy-on-write on macOS if a reader cannot be confined there, WRK-27), P1 (copy-on-write elsewhere) | US-08, US-19 | Added by D61 |
| WRK-25 | P0 | US-08, US-19 | Added by D61 |
| WRK-26 | P0 | US-19 | Added by D61 |
| WRK-27 | P0 | US-19 | Added by D61 |
| AGT-1 | P0 | US-15 | Added by D63 (its new sentence) |
| AGT-22 | P0 | US-20 | Added by D69 |
| AGT-23 | P0 | US-20 | Added by D69 |
| AGT-2 | P0 | US-10, US-15 | In the paragraph |
| AGT-4 | P0 | US-07 | In the paragraph |
| AGT-5 | P0 | US-12 | In the paragraph |
| AGT-6 | P0 | US-10 | In the paragraph |
| AGT-7 | P0, as section 8.19 sets per requirement | US-11 | In the paragraph |
| AGT-8 | P0 | US-22 | In the paragraph |
| AGT-9 | P0 | US-23, US-24 | In the paragraph |
| AGT-10 | P0 (waiting and the note), P1 (credential shown on each run) | US-23 | In the paragraph |
| AGT-15 | P0 | US-09 | In the paragraph |
| AGT-17 | P0 (D67: a personal worker's login serves only its owner's runs; sharing organization keys by rule is AGT-21, P1, D66) | US-07, US-23 | In the paragraph |
| AGT-18 | P0 | US-10 | In the paragraph |
| AGT-19 | P0 | US-24 | Added by D63 |
| ISS-1 | P0 (every field but the goal), P1 (the goal, with ORG-5; D65) | US-08, US-12 | Partly beyond the demo (5.1) |
| ISS-2 | P0 (list, filters), P1 (board, saved views, pins, folders, bulk actions with undo; D65) | US-21 | Partly beyond the demo (5.1) |
| ISS-3 | P0 (comments, mentions, attachments, images in place), P1 (comment-level controls, replies, edits, inline visuals) | US-14 | In the paragraph |
| ISS-4 | P0 | US-12 | In the paragraph |
| ISS-5 | P0 | US-12 | In the paragraph |
| ISS-6 | P0 (delegation), P2 (drafts) | US-12 | In the paragraph |
| ISS-17 | P0 | US-12 | Added by D68 |
| ISS-18 | P0 | US-12 | Added by D68 |
| ISS-7 | P0 | US-15 | In the paragraph |
| ISS-8 | P0 (defaults), P1 (configurable) | US-12, US-21 | In the paragraph |
| ISS-9 | P0 (desktop step P1) | US-17 | In the paragraph |
| ISS-10 | P0 | US-12 | In the paragraph |
| ISS-11 | P0 | US-14 | In the paragraph |
| ISS-15 | P0 | US-12, US-25 | Added by D63 |
| RUN-1 | P0 | US-12 | In the paragraph |
| RUN-2 | P0 (through background command exit, and CI results on a pull request the issue owns), P1 (rest) | US-15 | In the paragraph |
| RUN-3 | P0 | US-13, US-26, US-28 | In the paragraph |
| RUN-4 | P0 | US-13 | In the paragraph |
| RUN-5 | P0 (steer, interrupt, receipts, pending strip), P1 (queue) | US-14 | In the paragraph |
| RUN-6 | P0 | US-15 | In the paragraph |
| RUN-7 | P0 | US-15 | In the paragraph |
| RUN-8 | P0 | US-12 | In the paragraph |
| RUN-9 | P0 (timer, command, CI result on its own pull request), P1 (other events) | US-15 | In the paragraph |
| RUN-10 | P0 | US-13 | In the paragraph |
| RUN-18 | P0 | US-20 | Added by D69 |
| RUN-11 | P0 | US-25 | In the paragraph |
| RUN-16 | P0 | US-25 | Added by D63 |
| RUN-17 | P0 | US-25 | Added by D63 |
| TEAM-1 | P0 | US-09 | In the paragraph |
| TEAM-2 | P0 | US-09 | In the paragraph |
| TEAM-3 | P0 | US-10 | In the paragraph |
| TEAM-4 | P0 | US-09 | In the paragraph |
| TEAM-5 | P0 | US-12 | In the paragraph |
| TEAM-6 | P0 | US-09 | In the paragraph |
| TEAM-7 | P0 | US-12 | In the paragraph |
| TEAM-8 | P0 | US-13 | In the paragraph |
| TEAM-9 | P0 | US-25 | In the paragraph |
| TEAM-10 | P0 | US-22 | In the paragraph |
| TEAM-11 | P0 (team rules, minimal team memory), P1 (team Drive) | US-20 | In the paragraph |
| TEAM-13 | P0 (the read-only view), P1 (acting from the chart) | US-18 | Added by D59, D62 |
| TEAM-14 | P0 | US-14 | In the paragraph |
| TEAM-15 | P0 | US-14 | In the paragraph |
| TEAM-16 | P0 | US-14 | In the paragraph |
| TEAM-17 | P0 | US-14 | In the paragraph |
| TEAM-18 | P0 (several teams from one template), P1 (groups) | US-18 | In the paragraph |
| TEAM-19 | P0 | US-18 | Added by D60 |
| TEAM-20 | P0 | US-09, US-15, US-19 | Added by D61 |
| TEAM-21 | P0 | US-25 | Added by D63 |
| ORG-1 | P0 | US-09 | In the paragraph |
| ORG-2 | P0 (nesting and composition in the model and the file, the built-in templates), P1 (an editor for deep trees, more built-in trees) | US-09 | In the paragraph |
| ORG-4 | P0 | US-09 | In the paragraph |
| ORG-8 | P0 | US-18 | Added by D59 |
| ORG-9 | P0 | US-18 | Added by D59 |
| ORG-10 | P0 | US-18 | Added by D59 |
| ORG-11 | P0 | US-09 | Added by D59 |
| ORG-12 | P0 | US-18 | Added by D59 |
| ORG-13 | P0 | US-18 | Added by D60 |
| ORG-14 | P0 | US-18 | Added by D60 |
| ORG-15 | P0 | US-18 | Added by D60 |
| ORG-16 | P0 | US-09 | Added by D60 |
| GOV-1 | P0 | US-09, US-18, US-24 | Partly beyond the demo (5.1) |
| GOV-2 | P0 | US-24 | In the paragraph |
| GOV-3 | P0 | US-17, US-18 | In the paragraph |
| GOV-5 | P0 | US-15 | In the paragraph |
| GOV-7 | P0 (rule versions and rollback), P1 (diffs), P2 (rest) | US-11 | In the paragraph |
| GOV-9 | P0 | US-25 | In the paragraph |
| GOV-10 | P0 | US-17 | In the paragraph |
| GOV-11 | P0 | US-07 | Partly beyond the demo (5.1) |
| GIT-1 | P0 | US-04 | In the paragraph |
| GIT-2 | P0 | US-15 | In the paragraph |
| GIT-3 | P0 (CI results), P1 (rest) | US-15 | In the paragraph |
| GIT-9 | P0 | US-08 | Partly beyond the demo (5.1) |
| DRV-1 | P0 | US-16 | In the paragraph |
| SEC-1 | P0 (precedence, notice), P1 (reveal) | US-08, US-17 | In the paragraph |
| CLI-0 | P0 | US-03, US-27 | In the paragraph |
| CLI-1 | P0 | US-13 | In the paragraph |
| WEB-1 | P0 | US-01 | In the paragraph |
| WEB-2 | P0 | US-13, US-21 | In the paragraph |
| WEB-4 | P0 | US-21 | In the paragraph |
| DSK-1 | P0 (macOS, unsigned development build), P1 (signed builds; Windows, Linux) | US-05 | In the paragraph |
| DSK-2 | P0 (macOS), P1 (Windows, Linux; the current checkout) | US-05 | In the paragraph |
| CMD-1 | P0 | US-05, US-06 | In the paragraph |
| CMD-2 | P0 | US-27 | In the paragraph |
| API-1 | P0 (API and spec), P1 (clients) | US-27 | In the paragraph |
| API-2 | P0 | US-13 | In the paragraph |
| API-4 | P0 (comment and message send), P1 (the rest) | US-14 | In the paragraph |
| API-5 | P0 | US-03, US-27 | In the paragraph |
| IAM-1 | P0 (local), P1 (GitHub, Google; D65) | US-02 | Partly beyond the demo (5.1) |
| IAM-2 | P0 | US-02, US-03 | In the paragraph |
| IAM-4 | P0 | US-03, US-09 | Partly beyond the demo (5.1) |
| NTF-1 | P0 | US-21 | In the paragraph |
| NTF-2 | P0 (in-app, web push), P1 (mobile push), P2 (email, chat) | US-21 | In the paragraph |
| NTF-3 | P0 | US-14, US-21 | In the paragraph |
| NCW-1 | P0 | US-08, US-16 | In the paragraph |
| NCW-2 | P0 | US-15, US-16 | In the paragraph |
| NCW-3 | P0 | US-17 | Partly beyond the demo (5.1) |
| NCW-9 | P0 | US-16 | In the paragraph |
| MCP-1 | P0 (projects, teams and rosters, issues and other issues' sessions, members, budgets, workers, rules, team memory), P1 (rest) | US-12, US-27 | In the paragraph |
| MCP-2 | P0 | US-12 | In the paragraph |
| MCP-3 | P0 | US-27 | In the paragraph |
| MCP-4 | P0 | US-12, US-27 | In the paragraph |
| MCP-5 | P0 | US-17, US-18 | In the paragraph |
| MCP-8 | P0 | US-27 | In the paragraph |
| MCP-9 | P0 (edit, state, checks, failed job log, comments and threads), P1 (findings, search, media) | US-15 | Added by D57 |
| MCP-10 | P0 (shell, files, web fetch, subagents), P1 (web search fallback) | US-15 | Added by D57 |
| MCP-11 | P0 | US-12 | Added by D57 |
| CTX-1 | P0 | US-11 | In the paragraph |
| CTX-2 | P0 | US-11 | In the paragraph |
| CTX-3 | P0 | US-11 | In the paragraph |
| CTX-4 | P0 (disciplines, teams, roles, labels), P1 (paths) | US-11 | In the paragraph |
| CTX-5 | P0 (always, index, trigger on labels), P1 (trigger on paths) | US-11 | In the paragraph |
| CTX-6 | P0 | US-11 | In the paragraph |
| CTX-8 | P0 | US-11 | In the paragraph |
| CTX-9 | P0 | US-11 | In the paragraph |
| CTX-10 | P0 | US-11 | In the paragraph |
| CTX-11 | P0 (team), P1 (organization, project) | US-20 | In the paragraph |
| CTX-12 | P0 | US-20 | In the paragraph |
| CTX-13 | P0 | US-11 | In the paragraph |
| CTX-14 | P0 (versions, rollback of one rule), P1 (diffs, bulk rollback) | US-11 | In the paragraph |
| CTX-16 | P0 | US-11 | In the paragraph |
| CTX-17 | P0 | US-11 | In the paragraph |

### 5.1 Requirements partly beyond the demo

These ten requirements have stories, but part of each is not needed for the demo itself. The owner moved the three that were proposed for P1 (D65); the other seven stay P0.

| Requirement | The part the demo does not need | Proposal |
| - | - | - |
| INS-9 | The Tailscale and LAN-only guides; the demo uses a public domain | Stays P0: they are documents, each checked once by hand (US-01) |
| INS-12 | Railway; the demo runs on Docker Compose | Stays P0: it is already built (root Dockerfile, docs/deploy/railway.md) and keeps a test (US-01) |
| GIT-9 | A plain git remote; the demo uses GitHub | Stays P0: the GitHub path is plain git underneath, so it costs one test (US-08) |
| IAM-1 | Sign-in with GitHub; local accounts carry the demo | Moved to P1 (D65) |
| IAM-4 | Private projects and teams; the demo has one project | Stays P0: visibility is a filter on queries that row-level security already scopes, and it is a security property (US-03) |
| ISS-1 | The goal field; goals themselves (ORG-5) are P1 | Moved to P1 with goals (D65) |
| ISS-2 | The board view and saved views; the list with filters carries the demo | Moved to P1 (D65) |
| GOV-1 | Budgets per agent and per issue, and in currency | Stays P0: the same table with another scope, tested in US-24 |
| GOV-11 | The switch that forbids unofficial clients | Stays P0: one setting and one scheduler check (US-07) |
| NCW-3 | Approval for external-facing actions; the demo performs none | Stays P0: it is the gate mechanism of GOV-3, tested in US-17 |

D65 also fixed one inconsistency: WEB-3 (P1 or P2) listed the org chart among later surfaces while TEAM-13 makes the read-only chart P0 (D62). WEB-3 now lists only acting from the chart.

### 5.2 M1 scope decisions

The following clauses are deferred from M1 by the December 6, 2026 decision,
except where another date is stated. Other applicable clauses still need
passing evidence.

| Requirement | Deferred clause |
| - | - |
| WRK-5 | Advertising GPUs and installed toolchains. |
| WRK-23 | Declaring sparse workspace paths in a team template; project settings and manual overrides remain in scope. |
| WRK-25 | Estimating how long a cold placement will take. |
| WRK-26 | Telling the next team what output was kept during a shared-checkout handover. |
| GOV-3, NCW-3 | Binding publication, external messaging, deployment, and spending to approval gates; merge, hiring, and guarded calls remain in scope. |
| NCW-2 | Submitting a Drive file as a reviewed deliverable. |
| AGT-6 | Listing or validating a model against a specific credential before selection; provider checks and stopping a run that reports another model remain in scope. |
| TEAM-20 (December 7, 2026) | Preventing local commits and branches in a read checkout when the same run has a write checkout is deferred until after M1. The per-repository credential broker, pull-request gate, per-origin credential handling, and reader path for all-read runs remain in scope. |

The repository rules in US-11 cannot override or disable an organization rule;
a conflicting file is rejected. On Linux personal workers only the running worker
signs, but a same-user process can read the key file or stop the worker through
the control socket. M1 does not add confinement for that case.

## 6. The build plan

### 6.1 Work packages

Sixty-four packages, each sized for one agent thread (one pull request, or a short stack). W1 to W7 and G1 to G7 are as the architecture sets them. **Tier** is the model the thread needs: *hard* is the run state machine, the protocol, the adapters, security, and other code where a subtle mistake costs days; *routine* is code with a clear pattern on master to follow. **Builds** says whether the thread compiles the Rust workspace, which matters for parallelism (section 6.4).

| Package | Delivers | Stories | Depends on | Estimate (weeks) | Tier | Builds |
| - | - | - | - | - | - | - |
| WP-01 | Company structure: projects with key prefix, repositories, and default pool; teams in a project with harness, disciplines, and parent; agents and rosters; their operations | US-08, US-09, US-10 | nothing new (builds on master) | 1.5 | routine | Rust |
| WP-02 | Issues complete: fields, keys per project, statuses with open or closed type, comments with delivery and client keys, attachments, mentions, read state, list and board queries, saved views (the board and saved views are P1, D65) | US-12, US-14, US-21 | WP-01, WP-03 | 2 | routine | Rust |
| WP-03 | Object storage and blobs: local disk and S3, content-addressed, the worker's blob endpoints | US-14, US-16, US-22 | nothing new (builds on master) | 0.5 | routine | Rust |
| WP-04 | Envelope encryption and secrets: key versions, scoped secrets, injection as environment variables, never returned | US-08, US-17 | nothing new (builds on master) | 1 | hard | Rust |
| WP-05 | Orchestrator I: triggers, waits, holds, the queue query, the dispatcher and its two locks, the timer sweep, outcomes, stop and pause | US-12, US-15, US-25 | WP-01, WP-02 | 1.5 | hard | Rust |
| WP-06 | Orchestrator II: scheduler and placement over pools, inventory, and account presence; attempts, leases, and fencing; worker loss and replaceable pools | US-05, US-06, US-26 | WP-05, WP-15 | 1.5 | hard | Rust |
| WP-07 | Run frames on the gateway: assign, status, event batches with sequence and ack, deliver, cancel, signal, permission frames; the transcript store; the issue stream with cursor resume; the full-session API | US-13, US-14, US-26 | WP-02, WP-03 | 2 | hard | Rust |
| WP-08 | Worker run supervisor: workspace preparation through the runtime, the adapter, the spool, steer and interrupt delivery, background commands outside the harness's process group, the shim socket and local tools | US-13, US-14, US-15, US-26 | nothing new (builds on master) | 2 | hard | Rust |
| WP-09 | Container runtime: Docker on Linux servers, the workspace base image, no host home or Docker socket, the Codex sandbox settings, resource limits | US-06 | nothing new (builds on master) | 1.5 | hard | Rust |
| WP-10 | Claude Code adapter on the landed contract, ported from the spike: roster, permission prompts, usage and limits, session layout and import | US-09, US-10, US-14, US-15, US-22 | nothing new (builds on master) | 1.5 | hard | Rust |
| WP-11 | Codex CLI adapter, the same scope | US-10, US-18, US-22 | nothing new (builds on master) | 1.5 | hard | Rust |
| WP-12 | oh-my-pi adapter, the same scope, with its subscription logins at oh-my-pi's standard location (D70) and the organization's key only in a container (D72) | US-09, US-10, US-15, US-22 | nothing new (builds on master) | 1.5 | hard | Rust |
| WP-13 | Session store and sync: manifests and chunks, encryption, which copy is current, restore on another worker, checkpoint storage | US-22, US-26 | WP-03, WP-04, WP-08 | 2 | hard | Rust |
| WP-14 | Moving an issue or a team to another worker: preflight, export and import, the session seeded from the transcript, the team move. Its operations are named apart from `issue.move`, which moves an issue to another project, and `team.move`, which changes whom a team reports to | US-22 | WP-13, WP-06, W6 | 1.5 | hard | Rust |
| WP-15 | Accounts and sign-in: harness accounts, presence, provider notices and acknowledgement, the terminal restricted to a sign-in command, the switch for unofficial clients | US-07 | WP-04, WP-08 | 1.5 | hard | Rust |
| WP-16 | Limits on a worker's login (D67): limit detection, marking the login limited until the reset or a backoff, a run held only by a limited login ending as waiting while its issue waits on a timer until the limit lifts, then starting a new run by itself, the stub harness's limit step, and the fix for waking requeued runs | US-23 | WP-15, WP-06 | 1 | hard | Rust |
| WP-17 | Usage ledger and budgets: usage rows, counters, thresholds, holds, raise and resume, the worker's allowance, the price table | US-09, US-23, US-24 | WP-05, WP-07 | 1.5 | routine | Rust |
| WP-18 | Injected toolset I: platform tool routing with the run's principal and idempotency keys; issue, comment, delegation, wait, and run-report tools; audiences per agent; write rate limits | US-12, US-15 | WP-05, WP-07, WP-08 | 1.5 | hard | Rust |
| WP-19 | Injected toolset II: deliverables, Drive, memory, rule reading (proposals are WP-23's), repository reading for teams without a checkout, management tools, the effective-context operation, the worker's web fetch | US-11, US-16, US-20 | WP-18 | 1.5 | routine | Rust |
| WP-20 | Asks, approvals, and guardrails: every ask kind, approvals as stored calls, the self-escalation check and its tests, gates as policy rows, default autonomy | US-17, US-18 | WP-18 | 1.5 | hard | Rust |
| WP-21 | Deliverables and review; rendered previews and diffs for documents as code | US-15, US-16 | WP-18, WP-03 | 1 | routine | Rust |
| WP-22 | Context compiler I: rules, versions, selectors, precedence, compilation per run and per subagent, effective context | US-11 | WP-01 | 1.5 | hard | Rust |
| WP-23 | Context compiler II: delivery per harness and load mode, repository rules from the default branch, native instruction files admitted or kept out, proposals, team memory | US-11, US-20 | WP-22, WP-10, WP-11, WP-12 | 1.5 | hard | Rust |
| WP-24 | Templates as trees: versions and child entries, instantiating a subtree, the built-in templates, export, import preview and apply | US-09 | WP-01, WP-22 | 2 | hard | Rust |
| WP-25 | Staffing: hiring policy, hire requests, carved budgets, choosing a free team, the subtree authority rule, dismissal and revival, the capacity check | US-18 | WP-24, WP-17, WP-20, WP-15 | 2.5 | hard | Rust |
| WP-26 | GitHub I: the App's guided setup, installation, tokens brokered per attempt, commits with the chosen authorship | US-04, US-15 | WP-04, WP-06 | 1.5 | hard | Rust |
| WP-27 | GitHub II: pull request ownership, webhooks with polling as the fallback, the CI result trigger with batching, the pull request tools | US-15 | WP-26, WP-18 | 1.5 | routine | Rust |
| WP-28 | Drive: a drive per scope, versions, mounting into workspaces, reserved folders, browsing | US-16 | WP-03, WP-08 | 1.5 | routine | Rust |
| WP-29 | Notifications: notification rows, the inbox query, read state, mentions, web push with VAPID, per-member rules | US-21 | WP-02, WP-20 | 1.5 | routine | Rust |
| WP-30 | Identity: invitations by email and link, sign-in with GitHub, role changes, project and team visibility | US-02, US-03 | WP-01 | 1.5 | routine | Rust |
| WP-31 | Remote MCP server with OAuth 2.1 and personal access tokens | US-27 | WP-30 | 1.5 | hard | Rust |
| WP-32 | CLI client generated from the tool catalogue; sign-in with the device flow; follow and steer | US-27 | WP-31 | 1 | routine | Rust |
| WP-33 | Installation: the install script, configuration validation, the rest of the setup wizard, reversible migrations, the proxy guide with Tailscale and LAN | US-01, US-02, US-28 | nothing new (builds on master) | 1 | routine | Rust |
| WP-34 | Web: issue view I: conversation, live run, status line, composer with steer, interrupt, receipts, and the pending strip | US-13, US-14 | WP-07, WP-02 | 1.5 | hard | TypeScript |
| WP-35 | Web: issue view II: ask cards, deliverables, the diff viewer, document previews, the full session with filters, the workspace terminal (D71); the compaction event in the full session and the count in the run's summary (D69) | US-13, US-15, US-16, US-17, US-20, US-21 | WP-34, WP-20, WP-21, WP-27; WP-48 for the compaction event; WP-49 for the workspace terminal | 1.5 | routine | TypeScript |
| WP-36 | Web: issues list and board, the new-issue dialog, the command palette, saved views (the board and saved views are P1, D65) | US-12, US-21 | WP-02 | 1 | routine | TypeScript |
| WP-37 | Web: projects and teams: the organization by project, the project page and the add-project dialog, team chat, queue, roster editor, team settings, pause and move dialogs; intake (D68): the intake team and the ordered routing rules in project settings, the issue's history line that says how it was assigned, and the action that sends an issue back to intake | US-08, US-09, US-10, US-12, US-14, US-22, US-25 | WP-01, WP-05; WP-47 for intake | 2.5 | routine | TypeScript |
| WP-38 | Web: context screens: effective context, rules, memory, proposals | US-11, US-20 | WP-22, WP-23 | 1 | routine | TypeScript |
| WP-39 | Web: hiring and templates: the hire dialog, the template browser, the import preview, the staffing block, the hire request card, the on-demand banner, the read-only org chart | US-09, US-18 | WP-24, WP-25 | 2 | routine | TypeScript |
| WP-40 | Web: workers and accounts: the workers table, the worker page, adding a worker, the sign-in dialog with its terminal | US-05, US-06, US-07 | WP-15 | 1.5 | routine | TypeScript |
| WP-41 | Web: inbox, usage and budgets, settings, the empty-instance checklist | US-02, US-21, US-23, US-24 | WP-29, WP-17 | 1.5 | routine | TypeScript |
| WP-42 | Web on a phone: the phone shell, the More screen, PWA install, push that opens the issue | US-21 | WP-34, WP-29 | 1 | routine | TypeScript |
| WP-43 | Desktop app: native notifications, deep links, tray state, the embedded worker running agents in local folders | US-05, US-21 | WP-08, WP-29 | 1 | routine | Rust |
| WP-44 | Threat model review against the built system: isolation tests, provenance fields, secret redaction in transcripts, cross-tenant tests for every new operation | US-06, US-17 | WP-09, WP-18, WP-04 | 1 | hard | Rust |
| WP-45 | End-to-end suite: a real server and a real worker with the stub harness in CI, story and test ids, the optional nightly job on real harnesses when capped provider keys are configured | all | nothing new (builds on master) | 1.5 | routine | Rust |
| WP-46 | M1 rehearsal: the whole demo on real harnesses, with the fixes it finds | all | every other package | 1 | hard | Rust |
| WP-47 | Project intake and routing rules (D68): the project's intake team and ordered routing rules with their operations and cross-tenant tests; routing a ready issue without an assignee in the transaction that makes it so; how each assignment was made, on the issue and in its history line; sending an issue back to intake; the routing instruction in the intake lead's run input | US-12 | WP-01, WP-02, WP-05 (all on master) | 1 | routine | Rust |
| WP-48 | Compaction (D69): the live check S14 on the three pinned harnesses; the compaction event in the transcript and the count per run; the adapter contract's check of the standing context by the bundle's hash after a compaction and its redelivery, with contract tests on the stub and live; the team's compaction threshold where the harness offers one | US-20 | WP-23 | 1.5 | hard | Rust |
| WP-49 | Workspace terminal (D71): the operation that opens a terminal into an issue's workspace with a single-use ticket; the worker's PTY in the workspace, a shell as the worker's user on a host workspace and in a container over the workspace without any harness login on a container workspace; the relay generalized from the sign-in terminal; who may open one; idle time, grace, and limits per person and per worker; the audit rows; tests through the real gateway and worker | US-13 | WP-15, WP-08; WP-09 for container workspaces | 1.5 | hard | Rust |
| WP-50 | Worker permission rules (architecture section 3.8; built as TMW-91, TMW-93, and with WP-20): the worker's rules that allow reads and writes inside the workspace and deny them outside after the operating system's resolution of `..` and symbolic links, also through a container's mount; shells by the runtime's isolation level; the run's own toolset server and its reserved key; oh-my-pi's coordination tools and help pages; oh-my-pi's gate extension for the lead and every subagent (D72); every decision recorded on the run as `permission.decided` with what was asked; the prompts the rules leave sent to the platform as `harness_permission` approvals | US-17 | WP-10, WP-11, WP-12, WP-20 | 1.5 | hard | Rust |
| W1 | Workspace policy and the worktree mode with parking (architecture 17.4) | US-08, US-19 | WP-01 | 2 | hard | Rust |
| W2 | Checkpoints on a large tree | US-19, US-22 | W1 | 0.5 | hard | Rust |
| W3 | Clone in a container | US-06, US-19 | W1, WP-09 | 0.5 | routine | Rust |
| W4 | Shared and existing checkouts | US-19 | W1, WP-05 | 1.5 | hard | Rust |
| W5 | Repository access and reader copies: no push credential for readers, reader copies per pinned revision, a read-only bind in containers (the overlay under rootless Docker and Podman verified or left off), one OS sandbox around every harness on macOS as S13 showed, and the private-copy fallback where neither confinement exists | US-15, US-19 | W4, WP-09 | 1.5 | hard | Rust |
| W6 | Fetching before a move | US-22 | W2 | 1 | hard | Rust |
| W7 | A large-repository fixture in CI | US-19 | nothing new (builds on master) | 0.5 | routine | Rust |
| G1 | One runnable function for dispatcher, assignment result, and status line (architecture 17.5) | US-12, US-25 | WP-06, WP-17 | 0.6 | hard | Rust |
| G2 | Caps, backoff, and the attempt limit | US-25 | WP-06 | 0.4 | hard | Rust |
| G3 | Progress at run end and the no-progress hold | US-25 | WP-05, WP-13 | 0.4 | hard | Rust |
| G4 | Ending a run without the worker, needs recovery, releasing any hold | US-25 | WP-06 | 0.6 | hard | Rust |
| G5 | Stuck causes along waits | US-25 | G1 | 0.4 | hard | Rust |
| G6 | Unknown usage and late reports | US-24 | WP-17 | 0.2 | routine | Rust |
| G7 | A contract test with input larger than the argument limit, per adapter | US-15 | WP-10, WP-11, WP-12 | 0.6 | routine | Rust |

Still owed by packages that are otherwise built: WP-18's write rate limits for the team toolset, which no acceptance case checks yet.

Totals: 64 packages and about 84 weeks (83.7): 37 hard packages (50.4 weeks) and 27 routine ones (33.3 weeks).

### 6.2 Dependencies

The thick boxes are the critical path. Dashed arrows wait on the design unit TMW-35 (the hiring policy, hire requests, the import preview, and the workspace policy screens). The spike TMW-34 (S12 and S13) has landed, so nothing waits on it.

```mermaid
flowchart LR
  TMW35{{TMW-35 design}}
  WP01[WP-01 structure]
  WP02[WP-02 issues]
  WP03[WP-03 blobs]
  WP04[WP-04 secrets]
  WP05[WP-05 orchestrator I]
  WP06[WP-06 orchestrator II]
  WP07[WP-07 run frames]
  WP08[WP-08 run supervisor]
  WP09[WP-09 containers]
  WP10[WP-10 Claude Code]
  WP11[WP-11 Codex]
  WP12[WP-12 oh-my-pi]
  WP13[WP-13 sessions]
  WP14[WP-14 moves]
  WP15[WP-15 accounts]
  WP16[WP-16 limits]
  WP17[WP-17 budgets]
  WP18[WP-18 toolset I]
  WP19[WP-19 toolset II]
  WP20[WP-20 asks]
  WP21[WP-21 deliverables]
  WP22[WP-22 context I]
  WP23[WP-23 context II]
  WP24[WP-24 templates]
  WP25[WP-25 staffing]
  WP26[WP-26 GitHub I]
  WP27[WP-27 GitHub II]
  WP28[WP-28 Drive]
  WP29[WP-29 notifications]
  WP30[WP-30 identity]
  WP31[WP-31 remote MCP]
  WP32[WP-32 CLI]
  WP33[WP-33 install]
  WP34[WP-34 web issue I]
  WP35[WP-35 web issue II]
  WP36[WP-36 web issues]
  WP37[WP-37 web teams]
  WP38[WP-38 web context]
  WP39[WP-39 web hiring]
  WP40[WP-40 web workers]
  WP41[WP-41 web inbox]
  WP42[WP-42 web phone]
  WP43[WP-43 desktop]
  WP44[WP-44 threat model]
  WP45[WP-45 e2e]
  WP46[WP-46 rehearsal]
  WP47[WP-47 intake]
  WP48[WP-48 compaction]
  WP49[WP-49 workspace terminal]
  WP50[WP-50 worker permission rules]
  W1[W1 policy]
  W2[W2 checkpoints]
  W3[W3 container clone]
  W4[W4 shared checkout]
  W5[W5 readers]
  W6[W6 prefetch]
  W7[W7 fixture]
  G1[G1 runnable]
  G2[G2 caps]
  G3[G3 no progress]
  G4[G4 force end]
  G5[G5 stuck causes]
  G6[G6 late usage]
  G7[G7 argv test]
  WP01 --> WP02
  WP03 --> WP02
  WP01 --> WP05
  WP02 --> WP05
  WP05 --> WP06
  WP15 --> WP06
  WP02 --> WP07
  WP03 --> WP07
  WP03 --> WP13
  WP04 --> WP13
  WP08 --> WP13
  WP13 --> WP14
  WP06 --> WP14
  W6 --> WP14
  WP04 --> WP15
  WP08 --> WP15
  WP15 --> WP16
  WP06 --> WP16
  WP05 --> WP17
  WP07 --> WP17
  WP05 --> WP18
  WP07 --> WP18
  WP08 --> WP18
  WP18 --> WP19
  WP18 --> WP20
  WP18 --> WP21
  WP03 --> WP21
  WP01 --> WP22
  WP22 --> WP23
  WP10 --> WP23
  WP11 --> WP23
  WP12 --> WP23
  WP01 --> WP24
  WP22 --> WP24
  WP24 --> WP25
  WP17 --> WP25
  WP20 --> WP25
  WP15 --> WP25
  WP04 --> WP26
  WP06 --> WP26
  WP26 --> WP27
  WP18 --> WP27
  WP03 --> WP28
  WP08 --> WP28
  WP02 --> WP29
  WP20 --> WP29
  WP01 --> WP30
  WP30 --> WP31
  WP31 --> WP32
  WP07 --> WP34
  WP02 --> WP34
  WP34 --> WP35
  WP20 --> WP35
  WP21 --> WP35
  WP27 --> WP35
  WP48 --> WP35
  WP49 --> WP35
  WP08 --> WP49
  WP09 --> WP49
  WP15 --> WP49
  WP10 & WP11 & WP12 & WP20 --> WP50
  WP02 --> WP36
  WP01 --> WP37
  WP05 --> WP37
  WP47 --> WP37
  WP22 --> WP38
  WP23 --> WP38
  WP23 --> WP48
  WP24 --> WP39
  WP25 --> WP39
  WP15 --> WP40
  WP29 --> WP41
  WP17 --> WP41
  WP34 --> WP42
  WP29 --> WP42
  WP08 --> WP43
  WP29 --> WP43
  WP09 --> WP44
  WP18 --> WP44
  WP04 --> WP44
  WP01 --> W1
  W1 --> W2
  W1 --> W3
  WP09 --> W3
  W1 --> W4
  WP05 --> W4
  W4 --> W5
  WP09 --> W5
  W2 --> W6
  WP06 --> G1
  WP17 --> G1
  WP06 --> G2
  WP05 --> G3
  WP13 --> G3
  WP06 --> G4
  G1 --> G5
  WP17 --> G6
  WP10 --> G7
  WP11 --> G7
  WP12 --> G7
  TMW35 -.-> WP37
  TMW35 -.-> WP39
  TMW35 -.-> WP41
  WP01 --> WP47
  WP02 --> WP47
  WP05 --> WP47
  WP14 & WP25 & WP27 & WP32 & WP35 & WP39 & WP41 & WP42 & WP43 & WP44 & WP47 & WP48 & WP49 & WP50 & W5 & G5 & G7 --> WP46
  classDef crit stroke-width:3px
  class WP01,WP02,WP07,WP18,WP20,WP25,WP39,WP46 crit
```

### 6.3 The critical path

WP-01 structure (1.5) → WP-02 issues (2) → WP-07 run frames (2) → WP-18 toolset I (1.5) → WP-20 asks and approvals (1.5) → WP-25 staffing (2.5) → WP-39 web hiring (2) → WP-46 rehearsal (1): **14 weeks**. Two ways to shorten it, both plan choices rather than product ones:

- WP-25 needs WP-20 only for the hire request's card. It can start on WP-24 and WP-17 and take the card last, which brings the path to about 12.5 weeks.
- WP-39 can be drawn against the operation schemas while WP-25 is built, if TMW-35 lands first.

### 6.4 Parallelism on one Mac

Rust threads build the workspace on one Mac, each in its own worktree with its own target directory, and CI runs on Linux only. Four concurrent Rust builds are what the machine can carry without every thread slowing to a crawl; TypeScript threads are light and add two more. A list-scheduling simulation of the graph gives:

| Concurrent threads | Calendar weeks |
| - | - |
| 3 Rust, 2 TypeScript | 22 |
| 4 Rust, 2 TypeScript (recommended on one Mac) | 17 |
| 5 Rust, 3 TypeScript | 14, the critical path |

| Stage | Packages that can start (by earliest start) | Useful threads |
| - | - | - |
| At once | WP-01, WP-03, WP-04, WP-08, WP-09, WP-10, WP-11, WP-12, WP-33, WP-45, W7 | 11 ready, all Rust: the Mac, not the graph, is the limit. Start WP-01, WP-08, WP-10, WP-45 first. |
| Weeks 0 to 3 | WP-02, WP-13, WP-15, WP-22, WP-23, WP-24, WP-28, WP-30, WP-31, W1, G7 | 4 Rust; no web package is ready yet |
| Weeks 3 to 6 | WP-05, WP-06, WP-07, WP-17, WP-18, WP-32, W2, W3, W4, W6, G3; web WP-34, WP-36, WP-37, WP-38, WP-40 | 4 Rust and 2 TypeScript |
| Weeks 6 to 9 | WP-14, WP-16, WP-19, WP-20, WP-21, WP-25, WP-26, WP-27, WP-29, WP-44, W5, G1, G2, G4, G5, G6 | 4 Rust; web catches up on the earlier screens |
| Weeks 9 to 12 | WP-43; web WP-35, WP-39, WP-41, WP-42 | 1 Rust and 2 TypeScript; Rust threads move to fixes and tests |
| From week 12 | WP-46 | 1 to 3, on the rehearsal's findings |

Things that only a Mac can check, and so are never green in CI alone: the desktop app (WP-43), the OS sandbox around the harness for readers on macOS (W5), and the oh-my-pi subscription logins. A thread that touches them runs its [Mac] tests on the owner's Mac and says so in its pull request.

### 6.5 What waits on others

- **TMW-34 (S12 and S13), landed.** The spike passed on all three harnesses. Readers in a container share a read-only bind; readers on macOS share a copy under an OS sandbox around the harness; copy-on-write stays P1. W5 no longer waits, and it shrinks from two weeks to one and a half, because one sandbox wrapper serves all three harnesses instead of settings per harness. The overlay under rootless Docker and Podman is still unverified, so W5 verifies it or leaves it off.
- **TMW-35 (design for D60 to D62).** WP-39 (hiring, templates, import preview, org chart), the workspace-policy step of WP-37's add-project dialog, and the staffing block in WP-41's settings wait for the drawn screens. The data and operations (WP-24, WP-25, W1) do not wait.
- **The owner.** The GitHub App registration, the server and domain for the demo, and authorized harness logins on the Mac for the real-harness release runs (section 8).

## 7. The exit

### 7.1 Acceptance checklist

M1 is accepted when every line holds at one tagged release:

1. Every [E2E stub] test of US-01 to US-28 passes in CI on the release commit.
2. Every [E2E real] test passes on the three pinned harnesses in three complete runs started by a person on the owner’s Mac using the owner’s harness logins. Each run has a dated record with its source commit, harness versions, and case results. The CI nightly runs if capped provider keys are configured; it is not the M1 exit gate (decision of December 6, 2026).
3. Every [Mac] and [Manual] test is run by a person and recorded in a checklist file committed with the release, with the date and the versions.
4. The coverage table of section 5 holds: every P0 requirement has at least one passing test.
5. The rehearsal (WP-46): for one working day, Gremlet's own development runs on Gremlet, directed by at least two people. In that day at least one issue goes from one sentence to a pull request a person merges; the management team hires a team on demand and dismisses it; a team moves from the laptop to the server; a limit and a budget stop are each met and resolved; and a person ends a run whose worker was cut off.
6. The non-functional targets of PRD section 10 that M1 can measure, each measured and recorded: agent output reaches clients within 500 ms; the issue list loads in under 300 ms with 10,000 seeded issues; a workspace from a cached image is ready in under 20 seconds; a platform restart during runs loses nothing; the minimal install runs the demo's platform on 2 CPU and 4 GB; an idle worker stays under 100 MB.
7. Security: WP-44's review of architecture section 15 is merged; cross-tenant tests cover every operation; the isolation tests pass on the container runtime; a scan of the rehearsal's transcripts finds no secret.
8. The install guide and the steps of every [Manual] test are in the repository.
9. The release is tagged with signed artifacts and the unsigned macOS app.
10. The owner approves.

### 7.2 Deliberately left unverified

- **Scale.** The targets of 200 workers, 1,000 concurrent runs, and 100 members are not load-tested; M1 measures only the demo's load and the seeded issue list.
- **Platforms.** Windows workers, the desktop app on Windows and Linux, signed builds, and auto-update are P1.
- **Harness drift.** Only the pinned harness versions are tested. A harness update can change behaviour at any time; repeat the real-harness checks after changing the pins.
- **Provider terms.** The risk to a subscription account used through oh-my-pi (D28, D41) is accepted, not tested.
- **Prompt injection.** M1 checks provenance fields, gates, and isolation. It does not show that an agent resists a hostile repository or comment.
- **Accessibility.** Automated checks and one keyboard pass of the core flows; no audit by assistive-technology users.
- **Endurance.** One rehearsal day; no measurement of weeks of growth in transcripts, sessions, or checkpoints. Backup and restore are P1.
- **GitHub beyond fixtures.** CI uses recorded GitHub responses; the real App is exercised only by hand and in the rehearsal.
- **Write confinement** on harness versions other than those the spike tested, and the overlay under rootless Docker and Podman if W5 leaves it off.
- **Trust between members.** Every member of an M1 organization is trusted, and M1 is built for organizations where that holds: a run may use its responsible member's personal worker, that person's secrets and their rules, so one member can reach what another enabled. What separates people is sight, not capability: a private project or team is seen only through an access grant someone gave. Access between members is revisited after M1.

## 8. Decisions the owner made

The owner accepted all six at their recommendations on 2026-12-01 ("Давай сделаем"), and PRD D65 records them. Each item keeps the recommendation it was decided on.

1. **Three requirements to move from P0 to P1** (section 5.1): sign-in with GitHub (IAM-1), the goal field (ISS-1, with goals in ORG-5), and the board view and saved views (ISS-2). Recommendation: move all three; together they save about a week and the demo does not use them.
2. **Parallelism.** Four Rust threads and two TypeScript threads on one Mac give about 17 weeks in the architecture's unit; a second machine for Rust builds (a Linux host that the threads build on) would allow five and three, which reaches the 14-week critical path. Recommendation: start with four and two, and decide on a second machine after the first two weeks show the real pace.
3. **Real-harness release evidence.** On December 6, 2026, the owner chose three complete, person-started runs on the owner’s Mac using the owner’s harness logins, each with a dated record. Capped CI provider keys remain optional for the nightly job; they are not required for the M1 exit.
4. **The demo's infrastructure.** The demo needs a Linux server with Docker for the shared worker, a public domain with TLS for the platform (web push needs it), and a GitHub App registered for the instance. Recommendation: the owner provides the server and the domain; the App is registered through the guided setup during US-04.
5. **The second person.** "Directed by several people" needs a second human member. Recommendation: a second account of the owner during development, and a real second person for the rehearsal.
6. **Which repository the rehearsal works on.** tmwh/gremlet is public, so the agents' branches and pull requests would be public. Recommendation: rehearse on a private copy, and run the exit's rehearsal day on the real repository.

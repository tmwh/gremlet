# Gremlet: Product Requirements Document

| | |
| - | - |
| Status | v1.8 (2026-12-01): v1.7 plus D67, D68, and D69. D67: a harness account belongs to a worker, one login per harness, with one organization API key per harness as the fallback, and member-owned accounts are removed (AGT-4, AGT-17, AGT-21, WRK-5 and the rows that named a member's accounts; D30 superseded in part, D11 narrowed, D66 amended so that the organization's single key per harness is in M1 and sharing by rule stays after M1; the accepted costs are in section 12). D68 adds project intake with routing rules (ISS-17 and ISS-18, P0) and asking another team by mention (ISS-19, P1), and states in section 3.2 that there are no messages between subagents. D69 handles compaction in M1: a compaction is an event with a count per run, the adapter verifies and redelivers the standing context after it, working state lives in the issue's plan and team memory, a team may set its harness's threshold, and Gremlet never compacts (AGT-22, AGT-23, RUN-18, P0). The owner's decisions D1-D69 are in section 13.1. v1.7 added D66: organization-owned API keys shared by rule move from P0 to P1 as a row of their own (AGT-21), and each member's own accounts stay the M1 path (AGT-17). The owner also confirmed Soot as the default theme (D64, CLI-3). v1.6 added D65, the owner's answers to the six decisions of the M1 specification (docs/m1-specification.md, section 8): sign-in with GitHub (IAM-1), the goal field of an issue (ISS-1), and the board view and saved views (ISS-2) move to P1, and WEB-3 no longer lists the read-only org chart, which TEAM-13 makes P0. v1.5 added D63, which writes the fourteen proposals of D60 that v1.4 left for later, at the priorities the owner accepted, and D64, the owner's decision that the interface has many themes (CLI-3). D63 adds P0 guards that keep work from getting stuck or burning a budget unseen (RUN-16, RUN-17, TEAM-21, AGT-19, ISS-15, and a sentence in AGT-1), and P1 and P2 rows for permissions, approvals, the org chart, installation and updates, the inbox, issue documents, a capability map, pricing provenance, fair ordering, and teams' notes on their tools (GOV-13, GOV-14, TEAM-22, INS-13, WRK-28, CMD-4, NTF-4, ISS-16, MCP-13, AGT-20, TEAM-23, MCP-14). v1.4 added D57 to D62, with every open point decided by the owner (D62, section 13.2). D59 makes the org chart a tree of teams built from templates that are trees, and adds staffing: a managing team hires the child templates its template lists, within limits a person sets, or works with the teams that are free (TEAM-6, ORG-2, ORG-8 to ORG-12). D60 adds a hiring policy, budgets carved along the tree, hire requests with a full preview, an import preview with no silent defaults, and one rule for a managing team's authority over its subtree (ORG-13 to ORG-16, TEAM-19). D61 adds a workspace policy for large repositories and repository access per team, so read-only teams can share one copy (WRK-22 to WRK-27, TEAM-20). D62 records the owner's answers to every open call. v1.4 adds D57, the toolset a team gets, written as capability groups with a source, an audience, a permission, and a priority for each (section 8.18), and the requirement rows it extends; and D58: teams live inside a project (organization, project, team, issue), with the rows it changes and the ones it leaves unchanged listed in section 8.6. v1.3 adds D55 and D56 (Agent Plugins as the plugin format, section 8.20): small behaviors of the interface and the API that make existing requirements usable (receipts for messages, an ask card and an attention flag, a wake policy per event, issue keys, read state, safer pairing and moves, setup that degrades, service identities and retry-safe APIs). v1.2 adds D44-D54: the context model (rules, skills, and memory addressed by owner, addressee, and load mode; section 8.19), harnesses that speak the Agent Client Protocol, Railway as a deployment target, and the worker in two complete variants, a desktop app and a CLI, and corrects the requirements they change. v1.1 added D28-D43, taken after the architecture research. |
| Date | 2026-12-01 |
| Owner | tmwh |
| Repository | tmwh/gremlet |
| Language | All development and documentation is in English |

## 1. Summary

Gremlet is an open-source, self-hosted platform for running a company of AI agents. One person or one team installs the **platform** once, connects **any number of workers** to it, and then hires, directs, and supervises teams of agents from a **single interface** on the web, desktop, and mobile. The worker comes in two variants, and each is a complete client as well: a **desktop app** (Tauri) that is the whole web interface with a worker inside, and a **CLI** that is the worker daemon and a client for every operation. The agents do any knowledge work a capable agent can do on a computer: software engineering, content, research, and operations.

Gremlet does not build its own agent. The brain of every agent is an existing agent CLI (Claude Code, oh-my-pi, Codex CLI, any agent that speaks the Agent Client Protocol, and others) that runs on a worker under the operator's own subscription or API key. Gremlet is everything around that brain: the machines, the workspaces, the tasks, the org chart, the budgets, the approvals, the memory, and the interface.

Gremlet has two halves that ship together:

- **The agent workspace.** Long-running agent work in real checkouts on real machines: agents open pull requests, react to CI and reviews, spawn subagents, and are coordinated by long-lived leads.
- **The agent company.** A task manager with an org chart of agents, goals, budgets, approvals, routines, and bring-your-own-agent runtimes.

Both halves ship together from the first release, each in its own place. **The surface is the task manager:** teams, team leads, issues, goals, budgets. A person gives work to a team as an issue and reviews what comes back. **The engine is the agent workspace:** every issue an agent works gets a real workspace on a real machine, a live run that can be watched and steered, and triggers that bring the agent back when CI finishes, a review lands, or a person answers. Gremlet has no separate conversation object: the issue is the unit of work and its conversation.

**The team is the unit.** Every role in the company is a team: a team lead that orchestrates, and a roster of subagents configured for that team, all running on one harness. A management team might have a CEO, a CTO, and a COO on Claude Code; a development team an engineering manager, a developer, and QA on oh-my-pi. Every team is hired into one project, the context it works in, and the same kind of team appears in several projects by hiring it from one template into each. Teams work with each other only through the issue tracker. An issue belongs to exactly one team, and a team works on one issue at a time; more capacity means more teams. The full session of every agent that worked on an issue can be read on that issue. A person can chat directly with any team; the chat is the conversation of the issue the team is working on, so chatting is working on an issue and steering it. Gremlet itself is managed through a toolset (MCP) that both people and teams can use, so a project can be added and a team hired by asking for it. Every session is stored on the platform, so a team can move from one machine to another and pick up where it stopped.

## 2. Background

### 2.1 The agent workspace

The workspace half rests on these capabilities.

- Long-running work as the unit: a conversation plus a workspace, running in turns, surviving a closed tab.
- Wake events: the work resumes on a person's message, CI results, reviews, merges, timers, subagent completions, and webhooks.
- Machines: work runs on a worker, which can be a paired personal computer (desktop app, headless CLI), each issue in its own git worktree. Work can move between machines.
- Subagents: parallel child agents, reporting to the parent.
- Leads: long-lived agents that direct other agents, keep a digest of what needs the person, and store plans and rules in their own drive.
- Pull request ownership: the agent opens the PR, fixes failing CI, answers review feedback.
- Review agent, automations (schedule, webhook, events), Drive (shared files, skills, instructions by scope), secrets, MCP servers and plugins, chat and tracker integrations, a public API with streaming.

### 2.2 The agent company

The company half rests on these capabilities.

- The task manager as the primary surface: tasks with threads, assignees (agents or people), approvals, and review gates.
- An org chart of agents: roles, reporting lines, job descriptions, delegation up and down.
- Goal alignment: tasks and projects carry the goal they serve, and agents receive that context.
- Bring your own agent: any harness (Claude Code, Codex, Gemini CLI, OpenCode, Cursor, custom processes, HTTP endpoints) can be "hired" through an adapter.
- Heartbeats: agents wake for assigned work, follow-ups, or schedules.
- Cost control: budgets per company, agent, and project, with alerts and automatic pauses.
- Governance: approval gates, revisioned configuration with rollback, connection permissions (Allowed / Ask first / Off).
- Multi-organization isolation in one deployment, portable team templates, scheduled routines, artifacts with feedback.

### 2.3 What is new in Gremlet

- **Self-hosted first with a real worker fleet.** A self-hoster gets a first-class, horizontally scalable pool of workers they own. Gremlet treats "platform + N workers" as the core deployment shape, across personal computers, servers, and autoscaled cloud capacity.
- **One shape, one engine.** The product looks and works like a task manager for a company of agents: teams, team leads, issues. Underneath, each issue has a workspace on a real machine, a live steerable run, and triggers that resume the work.
- **Orchestration only.** Gremlet has no agent loop of its own in v1. It drives existing agent CLIs through adapters and gives them the platform's capabilities through a tool server.
- **Work beyond code is first-class.** A project does not need a repository. Deliverables can be documents, datasets, media, or actions in external services, each with review and approval.
- **Mobile from the first release.** An installable PWA with push ships with the MVP; store apps follow.

### 2.4 Legal position

Gremlet is an independent, original implementation. Requirements are written from public product behavior. We use no one else's source code, assets, names, or branding. The name, visual identity, and terminology of Gremlet must be its own (see section 7.1).

## 3. Goals and non-goals

### 3.1 Goals

1. **G1. Install anywhere.** A single operator can bring up the platform on one machine in under 15 minutes with one command, and can scale it to a production deployment without changing products.
2. **G2. Any number of workers.** Workers on any OS connect outbound to the platform, need no inbound ports, and can be added or removed at any time. Personal computers, servers, and on-demand cloud capacity are all first-class.
3. **G3. One interface.** Web, desktop, mobile, CLI, and API all expose the same teams, issues, agents, and workers, with live updates.
4. **G4. Agents that finish work.** An agent can take a task from assignment to a reviewed deliverable without a person watching: a merged pull request for code, an approved document or completed action for other work. It asks only when a decision is the person's.
5. **G5. A company, not a pile of terminals.** One person can direct dozens to hundreds of concurrent agents through teams, team leads, and reporting lines, with budgets and approvals keeping it safe.
6. **G6. Bring your own agent.** Any agent CLI can be the brain, on the subscriptions and keys the operator already pays for. No model or vendor is required.
7. **G7. Open.** MIT license, no required cloud dependency, public roadmap.

### 3.2 Non-goals (for v1)

- **An agent loop of our own.** Gremlet orchestrates existing agent CLIs. A built-in loop is a possible later adapter, not a v1 feature.
- Training or hosting models.
- A built-in CI system. Gremlet reacts to existing CI.
- A built-in git host. Gremlet integrates with GitHub and works with any plain git remote.
- A hosted Gremlet service in v1. A paid hosted service is planned later, so multi-tenancy must be clean from the start, but v1 ships self-hosted only.
- Billing and payments. Usage tracking and budgets are in scope; charging customers is not.
- Feature parity with every reference feature. Section 9 defines what ships when.
- **Messages between subagents.** Inside a team the lead coordinates: it calls its subagents through the harness and gets their results, and shared state is the team's memory and the plan. There is no mailbox between subagents (D68).

## 4. Users

| Persona | Who | What they need |
| - | - | - |
| **Agent manager** (primary) | Runs an "agent company": engineering, content, research, operations | Hire teams, give goals and issues, review deliverables, approve risky actions, control spend, check in from the phone |
| **Solo builder** | One developer with a laptop, a home server, or a few VPSs | Install fast, connect their machines, run many coding agents in parallel on their own subscriptions |
| **Operator** | Installs and maintains the platform | Simple deployment, upgrades, backups, worker fleet health, auth, audit, resource limits |
| **Team lead** | Leads 3 to 30 people | Shared projects, visibility of who and what is running, review gates, budgets, integrations |
| **Integrator** | Builds on top | Stable API, webhooks, adapters for new agent CLIs, plugins |

The primary persona is the **agent manager who is also the operator**: a person who installs Gremlet on their own machines and, with a few teammates, runs a company of agents that does more than code. Every P0 requirement must work for a small team of people on one platform host and several workers.

## 5. Product principles

1. **Self-hosting is the product, not a mode.** No feature may require a service the operator cannot run themselves.
2. **Workers are cattle, work is durable.** A worker can disappear at any time. Conversation, plan, and task state live on the platform; a workspace can be checkpointed and resumed elsewhere.
3. **The person is interrupted only for decisions.** Status is pulled, decisions are pushed. Every notification names exactly what the person must do.
4. **Everything an agent does is attributable and auditable.** Every action has an actor, a task, a cost, and a trace.
5. **Safe by default, powerful by choice.** Isolation, approvals, and budgets are on by default and can be relaxed explicitly.
6. **Neutral.** Models, harnesses, git hosts, and chat tools are adapters.
7. **API first.** Every client, including ours, uses the public API.
8. **Gremlet is the company, not the employee.** The agent's intelligence comes from the agent CLI the operator chose. Gremlet never competes with it; it makes many of them work together.

## 6. System overview

```mermaid
flowchart LR
  subgraph Clients
    W[Web app]
    D[Desktop app]
    M[Mobile apps]
    C[CLI]
    X[API / webhooks]
  end
  subgraph Platform["Platform (control plane)"]
    API[API + realtime gateway]
    ORCH[Orchestrator and scheduler]
    DB[(Database)]
    OBJ[(Object storage)]
    INT[Integrations: git host, chat, tracker, MCP]
  end
  subgraph Workers["Workers (any number)"]
    W1[Worker: Linux server]
    W2[Worker: Mac laptop]
    W3[Worker: cloud VM / k8s pod]
  end
  Clients --> API
  API --- ORCH
  ORCH --- DB
  ORCH --- OBJ
  ORCH --- INT
  W1 -- outbound connection --> API
  W2 -- outbound connection --> API
  W3 -- outbound connection --> API
```

- **Platform.** The control plane: API, realtime gateway, orchestrator (runs, triggers, scheduling), persistent state, integrations, and the web app. Installed once.
- **Worker.** A lightweight program installed on any machine. It connects outbound to the platform, advertises its capabilities, and runs agent CLIs in isolated workspaces. The agent loop itself runs inside the CLI on the worker; the worker streams every event to the platform, which holds the durable record. Installed any number of times, in one of two variants that run the same worker code: the **desktop app**, for a person's own computer, and the **CLI** (`gremlet`), for servers and for anyone who prefers a terminal (D54).
- **Clients.** Web, desktop, mobile, CLI, and third-party API consumers. All use the same public API. The desktop app and the CLI are complete clients: anything the web app does, each of them can do.

The detailed architecture (the worker protocol, the adapter contract, session durability, storage choices) belongs in a separate architecture document that follows this one.

## 7. Concept model

| Concept | Definition |
| - | - |
| **Instance** | One installation of the platform. |
| **Organization** | A tenant inside an instance: members, projects and the teams inside them, team templates, budgets, secrets. Fully isolated from other organizations. |
| **Member** | A person in an organization, with a role. |
| **Team** | The unit that is hired and given work. A team is hired into exactly one project and works only there (D58). A team is one role in the company (management, development, research). It works on one issue at a time. It has a team lead, a roster of subagents, one harness, discipline tags, the rules and skills it owns, its memory, permissions, a budget, a worker or pool, and a responsible member. In the owner's words an agent is a team; the subagents are its internal roster. |
| **Team lead** | The team's main agent and orchestrator. It picks up every issue given to the team, plans, calls subagents, checks their work, and submits the result. |
| **Subagent** | A specialist in a team's roster (for example CTO, developer, QA) with its own role description, discipline tags, model, and tools. Its context is compiled from the rules addressed to it. It has no memory of its own: it knows what the lead passes in its brief. The lead calls it inside a run through the harness's own subagent mechanism. Rosters are configured per team. |
| **Agent** | A team lead or a subagent. Each is a gremlin with a name and an avatar. |
| **Org chart** | The tree of teams: every team has at most one parent team, and a team at the top reports to a person. It crosses projects (D59). |
| **Project** | A work context and the container of the teams that work in it: optional repositories, environment setup, secrets, instructions, default worker pool, and its teams (D58), and whether it accepts teams hired into it on demand (D62). |
| **Team template** | A team's portable definition (lead, roster, harness, disciplines, rules) that lists its child templates, each with a count range. Templates are composed by reference and versioned, so a template for a department, a project, or a whole organization is the same thing at a different size (ORG-2, D59). |
| **Goal** | An outcome that projects and issues roll up to; teams receive its context. |
| **Issue** | The unit of work and its whole record: description, status, priority, assignee (team or member), project (its team's project), goal, parent and sub-issues, comments, deliverables, runs, and the full session of the agents that worked on it. Exactly one team works on an issue. People and teams talk in its comments. The issue tracker is the only way teams work with each other. |
| **Run** | One execution of a team on an issue: the team lead's session, with its subagents, on a worker, in the issue's workspace. A trigger starts it; it ends with a result, a question, or a wait. It is streamed live and can be steered or stopped. |
| **Trigger** | What starts a run: an assignment, a comment or mention, an answer or approval, a finished sub-issue, a review, a CI result, a timer, a routine, a webhook. |
| **Chat** | The direct conversation between people and a team. It is not separate from issues: the chat with a team is the conversation of the issue that team is working on. Chat and issue are two views of one session. |
| **Session** | The harness's record of the conversation on an issue (not the team's memory, which is a set of rules). Every run of a team on an issue resumes the same session. Sessions are stored on the platform, so they can be restored on any worker. |
| **Deliverable** | What an issue produces for review: a pull request, a document, a file, a link, or a completed external action. |
| **Worker** | A machine connected to the platform that executes runs. Belongs to an organization or to one member. |
| **Worker pool** | A named set of workers selected by labels; projects and teams target pools. |
| **Workspace** | An isolated working directory on a worker for one issue, plus its processes, kept across the issue's runs: a git worktree or a plain folder on a personal computer, a container on a server, or a VM. A workspace does not need a repository. |
| **Gremlet toolset** | The MCP tools that read and change Gremlet itself: projects, teams and rosters, issues, budgets, workers, and more. Used by teams from inside their sessions and by people from any MCP client. |
| **Routine** | A stored issue that is created and assigned on a schedule or event. |
| **Drive** | Versioned file storage outside git, scoped to organization, team, project, or member. Holds reports, deliverables, and notes; it is also where the platform stores the rules, skills, and memory entries of each owner, which reach agents only through the context compiler. |
| **Rule** | The unit of context (section 8.19). An instruction, a skill, or a memory entry, with an owner (organization, project, team, or member), an addressee (a selector over disciplines, teams, roster roles, issue labels, and file paths), and a load mode (always, index, or trigger). |
| **Discipline** | A tag on a team or a subagent that says what kind of work it does: engineering, management, qa, writing, research, and so on. Rules are addressed to disciplines. |
| **Context** | What an agent is given before and during a run: compiled for the lead and for each subagent from the rules whose selectors match, and shown, with the reason for every rule that did not match, in the effective-context view. |
| **Memory** | Entries a team writes for itself, and entries people keep for a project or the organization. Memory is rules owned by an organization, a project, or a team, loaded by index. There is no subagent memory. |
| **Skill** | A rule loaded by index that carries files and scripts: the agent sees its one-line description and loads it when relevant. |
| **Connection** | An authorized link to an external service (git host, documents, MCP server), with usage permissions. |
| **Harness** | A third-party agent CLI (for example Claude Code or oh-my-pi, or any agent that speaks the Agent Client Protocol) that a team runs on. |
| **Harness adapter** | The driver that starts, resumes, steers, and reads a harness, gives it the team's roster and tools, and maps its events into the run. |
| **Responsible member** | The person on whose behalf a run executes: whoever created or assigned the issue, until someone explicitly takes it over or it is handed over (D29). Their permissions and budget apply, and a run's usage is attributed to them; the credential a run uses is its worker's (D67). |

**How it fits together.** A person, or a management team, gives work to a team as an issue. The team lead picks it up and runs it with its subagents, in a workspace on a worker. When the work needs another team, the lead creates an issue for that team; when it is done, it submits deliverables on the issue. The team above reviews them, asks for changes or passes them up, and a person approves what matters. Code is one kind of work among several: a pull request and a research report are both deliverables on an issue.

```mermaid
flowchart TB
  P[People] -->|issues, approvals| MT
  subgraph MT["Management team (Claude Code)"]
    ML[Team lead] --- CEO & CTO & COO
  end
  subgraph DT["Development team (oh-my-pi)"]
    DL[Team lead] --- EM[Eng manager] & DEV[Developer] & QA
  end
  subgraph RT["Research team (any harness)"]
    RL[Team lead] --- AN[Analyst] & WR[Writer]
  end
  MT <-->|issue tracker| DT
  MT <-->|issue tracker| RT
  DT <-->|issue tracker| RT
```

### 7.1 Brand metaphor and vocabulary

**Gremlins are Gremlet's mascot** (decision D13). The gremlin is the mascot and the face of the agent: a small creature that lives in your machines and gets work done there. The metaphor carries the brand, the illustrations, the avatars, and the voice. It does not rename the working concepts, which stay plain so that nobody needs a glossary to read "issue", "budget", or "approval".

| Where the metaphor lives | How |
| - | - |
| **The agent** | Every agent, team lead or subagent, is a **gremlin**. "Hire a team of gremlins", "3 gremlins working", "your gremlins need you". Each one has a generated gremlin avatar and a name. |
| **The product name** | Gremlet: a small gremlin. The default assistant a new user first talks to is called Gremlet. |
| **Visual identity** | Mascot, illustrations for empty states and onboarding, status art (working, waiting, sleeping, stuck), app icon. |
| **Voice** | Light and a little mischievous in names, onboarding, and empty states. Plain and exact wherever risk is involved: approvals, budgets, errors, and security messages never joke. |
| **Working concepts** | Plain names: team, team lead, issue, run, goal, project, worker, skill, routine, budget, approval. |

Rules:

1. The public API, the database, and the code use the plain names of section 7 (agent, team, issue). Themed names live only in the interface and the documentation, so a rename never breaks an integration.
2. This document keeps the neutral names.

## 8. Functional requirements

Priority: **P0** must ship in the MVP (milestone M1), **P1** in v1.0 (by M3), **P2** later.

### 8.1 Platform installation and operation

| ID | Requirement | Pri |
| - | - | - |
| INS-1 | One-command install on a single Linux or macOS host using Docker Compose, with sane defaults and no external services required. | P0 |
| INS-2 | First-run setup wizard: create the admin account, the first organization, connect a model provider, and show the worker install command. | P0 |
| INS-3 | All configuration through environment variables and one config file; documented and validated at startup. | P0 |
| INS-4 | Upgrades by pulling a new version and restarting; database migrations run automatically and are reversible within one minor version. | P0 |
| INS-5 | Backup and restore of all state (database, object storage) with documented commands. | P1 |
| INS-6 | Production deployment on Kubernetes through a Helm chart, with horizontal scaling of stateless services. | P1 |
| INS-7 | Health, readiness, and metrics endpoints (Prometheus format), structured logs, OpenTelemetry traces. | P1 |
| INS-8 | Admin console: instance settings, organizations, users, workers, usage, version and update status. | P1 |
| INS-9 | Works behind a reverse proxy with TLS; documents setups for a public domain, Tailscale, and LAN only. | P0 |
| INS-10 | Air-gapped operation with a local model server and a local git host. | P2 |
| INS-11 | A single-container "try it" mode with Postgres bundled in the image, for evaluation (D37). | P1 |
| INS-12 | The platform image builds from a Dockerfile in the repository root and runs on a container host that provides `PORT` and `DATABASE_URL`. Railway is the first such host, with documented setup (D53). | P0 |
| INS-13 | Checks before and after install: the installer checks its prerequisites (the container runtime and its Compose version, free ports, memory, and disk) before it changes anything, and names what is missing. A doctor command for the platform runs named checks (the database is reachable and migrated, object storage, the public address and TLS, connected workers, harness versions on the workers against the supported ones, and disk on the platform and on each worker) and gives one fix for each failure. The worker's own doctor (WRK-19) adds harness versions and disk to its checks. | P1 |

### 8.2 Workers

| ID | Requirement | Pri |
| - | - | - |
| WRK-1 | The worker ships in two variants that run the same worker code (D54): the CLI, a single binary for Linux (x64, arm64), macOS (Apple Silicon, Intel), and Windows (x64, arm64) installed by one command (CMD-1); and the desktop app, which embeds the worker (DSK-2). | P0 (CLI on Linux and macOS, desktop app on macOS), P1 (Windows; desktop app on Linux) |
| WRK-2 | Workers connect outbound to the platform: one long-lived TLS connection for all messages, plus additional outbound HTTPS requests to the same address for bulk data (D35). No inbound ports, works behind NAT. | P0 |
| WRK-3 | Pairing by short-lived code or pre-shared enrollment token; the platform issues a per-worker credential that can be revoked. The approval page shows the worker's hostname and operating system, asks for the worker's name, and requires an explicit "I am setting this up now" tick; the terminal confirms back after approval, and the worker command warns never to approve a code someone else sent. | P0 |
| WRK-4 | Any number of workers per organization. Adding or removing a worker requires no platform restart. | P0 |
| WRK-5 | A worker advertises capabilities: OS, architecture, CPU, memory, disk, GPU, installed toolchains, container runtime, installed harnesses and, for each, whether the worker's own login is signed in and whether it is limited (D67), and labels set by the operator. | P0 |
| WRK-6 | Each issue gets an isolated workspace. Isolation levels: git worktree or plain folder (on personal computers), container (required on every worker that is not a personal computer: servers and autoscaled workers), microVM (P2). How a workspace gets its repositories follows the project's workspace policy (WRK-22). | P0 worktree and container |
| WRK-7 | A worker runs many workspaces concurrently, with configurable limits on concurrency, CPU, memory, and disk, and per project the limits of its workspace policy (WRK-25). | P0 |
| WRK-8 | The scheduler places a run on a worker by pool, labels, capability, and load. A person can pin a team or an issue to a worker. | P1 |
| WRK-9 | Worker pools: named groups by label; projects set a default pool. | P0 |
| WRK-10 | Offline handling: if a worker disconnects, its runs wait and resume on reconnect; state is never lost on the platform side. | P0 |
| WRK-11 | Workspace checkpoints: uncommitted work is snapshotted to the platform continuously, so an issue's work can be restored on another worker. | P0 |
| WRK-12 | Migration: move one issue, or a whole team with all its open issues, to another worker with one action. Configuration, sessions (AGT-8), and workspaces follow, and work resumes where it stopped. On the target, runs use that worker's credential for the team's harness, its own login or the organization's key (D67), so the move checks first and asks for a sign-in on the target or the organization's key; "one action" holds after that. Where a harness cannot resume a moved session, the issue continues in a new session seeded from the transcript, and the interface says so (D32). The move dialog states what travels (commits including unpushed ones, staged, unstaged, and untracked files, and the workspace's other files) and what does not (ignored files, large untracked files, files outside the workspace, running processes). A move is refused with a named cause and its fix: in the middle of a merge or rebase, other work sharing the source worker, an unlinked repository folder on the target, or no credential for the team's harness on the target (D67). A team may request a move of its issue through the toolset; it becomes an ask card, and only a person's answer moves it (P1). When the target does not hold the issue's repositories, the move first fetches them on the target while the issue keeps running on the source, and cuts over when the target is ready, so the pause is the transfer of the checkpoint, not the clone (P1). | P0 (request by a team P1) |
| WRK-13 | Project environment setup: initialize and refresh scripts, startup processes, named commands, and cached snapshots or images so a new workspace is ready in seconds. A failed setup does not stop the workspace: it starts with a warning that names the repository and the phase, and the team can try to repair it. After start the team gets one note saying which startup entries are up, listening, or not ready; it sees names, never the values of variables. Setup may live as a file in the repository: the interface then shows it read-only, the toolset refuses to edit it and points to the file, a change takes effect when it is merged, and a test build from a branch never becomes active. Setup versions can be rolled back either way. | P1 |
| WRK-14 | Worker tools exposed to agents: shell (foreground, background, detached, and listing, inspecting, and stopping what runs in the background), file read / write / edit, git, listing listening ports, port preview, browser automation. | P0 (shell, files, git), P1 (ports, previews, browser) |
| WRK-15 | Desktop control (screen, keyboard, mouse, window and clipboard state) and screen recording on workers with a display, given to teams through the toolset (D57). | P1 |
| WRK-16 | Port previews: a listening port in a workspace can be published as an authenticated URL through the platform. | P1 |
| WRK-17 | Live terminal: a person can open an interactive terminal into a workspace from any client. The terminal restricted to a harness's sign-in command (AGT-4) ships earlier, in M1 (D36). | P1 |
| WRK-18 | Autoscaling: the platform creates and destroys workers on demand through pluggable providers (Docker host, Kubernetes, cloud VMs), with minimum, maximum, and idle-timeout settings per pool. Autoscaled workers run only on the organization's API keys: nobody can sign in to a subscription on a worker that is created on demand (D67). | P1 |
| WRK-19 | Worker self-update, version skew tolerance of one minor version, and a doctor command. | P1 |
| WRK-20 | Personal workers: a member's own computer, paired from the desktop app or with the CLI, usable only by that member unless shared; can work in the member's existing checkout. A personal worker is private to its member unless shared. Sharing is a worker setting with an approval prompt: a request to run work on a personal worker from elsewhere asks its owner to approve or deny, with "always allow" as an option. Worker settings also hold keep-awake while agents run, whether the worker stays online when the window is closed, and what happens when it goes offline. A folder scan links local clones to projects by their remote, and the checkout picker defaults to a fresh worktree. | P0 (a personal worker through the desktop app or the CLI), P1 (sharing and approval prompts, the member's existing checkout, worker settings, folder scan) |
| WRK-21 | Mobile device farm integration (iOS simulators, Android emulators) for agents that build mobile apps. | P2 |
| WRK-22 | Workspace policy: a project sets how its repositories reach a worker, and a worker or a team can override it. Modes: a worktree per issue (the default); a clone per issue in a container that borrows the worker's copy of the repository; one shared checkout per project on a worker, used by one writing team at a time while the other writers wait; and a member's existing checkout on a personal worker, used the same way, with no clone. | P0 |
| WRK-23 | Fetch shape per repository: full; blobless, with full history and file contents fetched on demand (the default); or shallow (never a default). Sparse paths, named by the project and by a team template, materialize only the directories a team works in. Large files are fetched only for the paths in use. | P0 (full, blobless, sparse paths), P1 (shallow) |
| WRK-24 | One copy of each repository per worker, which every workspace of that repository on the worker borrows from, kept fast by scheduled maintenance; where the filesystem supports copy-on-write, a new workspace is a copy of a warm checkout rather than a fresh one. | P0 (one copy per worker; copy-on-write on macOS if a reader cannot be confined there, WRK-27), P1 (copy-on-write elsewhere) |
| WRK-25 | Limits and lifecycle per project on a worker: the most workspaces, a disk budget, and whether a closed issue's workspace is removed or kept warm. At a limit, the least recently used waiting issue is parked (checkpointed and its directory removed, restored at its next run); a running workspace is never touched. Disk pressure that cannot be relieved holds the run with that named cause and shows what holds the space. On a large tree, checkpoints ask git for the changed paths instead of scanning the whole tree. Placement prefers a worker that already holds the repository, and the interface estimates how long a cold one would take. | P0 |
| WRK-26 | Shared checkout: one writing team at a time holds the project's checkout on a worker, and holds it while its run or a background command lives. When it releases the checkout, its state is checkpointed and the tree cleaned for the next writer, which starts on its own branch with its own state restored. Build output is kept or cleaned by the policy, and the next team is told what was left. A member's existing checkout is never reset over the member's own uncommitted work. | P0 |
| WRK-27 | Reader copies: teams with read access (TEAM-20) share a read-only copy of a repository at one revision per run, separate from any writer's checkout, so a reader never sees half-done edits. Readers of the same revision share one copy; another revision gets its own copy, made cheaply where copy-on-write exists, within the policy's limit. A reader writes builds and test output into scratch space or a private layer over the copy, discarded when the issue closes. The worker enforces read-only: a read-only mount in a container, and on a personal computer the harness's sandbox where it can confine writes, otherwise a private copy instead of a shared one. | P0 |
| WRK-28 | Updates that drain: a worker update stops taking runs, lets the active runs end, and then restarts. When a run has not ended by a deadline, the update says which runs it is waiting on and lets a person wait, stop them, or restart anyway, in which case the runs continue as after a worker restart. A platform update needs no drain, because runs survive a platform restart (section 10, Reliability). No update leaves a run that a person cannot end (RUN-17). | P1 |

### 8.3 Agent runtime and harnesses

The brain of an agent is a harness: an existing agent CLI running in the workspace. Gremlet's job is to drive it, feed it context and tools, record what it does, and keep it within its permissions and budget.

| ID | Requirement | Pri |
| - | - | - |
| AGT-1 | Harness adapter contract: start a session, resume a session, deliver a message, interrupt, stream events (text, reasoning, tool calls, results), report usage, and report why the run ended. The adapter never passes issue text, comments, or any other input whose size it does not bound on a command line or in an environment variable; such input goes through the harness's protocol, its input stream, or a file, so an issue with a long history can always be woken (RUN-16). | P0 |
| AGT-22 | Compaction is seen and repaired (D69). When a harness compacts a session, the transcript records it as its own event, with what the harness reports about the context before and after (sizes, and the summary where the harness exposes one), and each run counts its compactions; a person sees the event in the session and the count in the run's summary. After each compaction the adapter checks that the standing context the run was compiled with (the compiled bundle, by its hash) is still in force, and delivers it again through the harness's mechanism where it is not; the redelivery points the lead back to the issue's plan and the team's memory. Both are part of the adapter contract (AGT-1), with a contract test per harness. Where a harness reports no compaction, the interface says what Gremlet cannot see. | P0 |
| AGT-23 | Compaction threshold per team (D69): a team setting for when its harness compacts, offered only for harnesses that expose such a control and shown as not available for the others. | P0 |
| AGT-2 | Adapters for Claude Code, Codex CLI, and oh-my-pi. | P0 |
| AGT-3 | A generic adapter for the Agent Client Protocol (ACP): any harness that speaks ACP can be a team's harness, with the capabilities ACP gives it; the team page states what an ACP harness does not provide (D52). Named adapters for other popular harnesses (Gemini CLI, OpenCode, Cursor CLI) where their own interface gives more than ACP, and for HTTP agents. The adapter contract is designed in M0 so that the ACP adapter fits it. | P1 |
| AGT-4 | Credentials belong to workers (D67). A worker has at most one login per harness, signed in through the harness's own official flow (a subscription login) from any client through a live terminal. In M1 that terminal runs only the harness's sign-in command; the general live terminal is WRK-17 (D36). The login stays in that worker's account home for the harness and is never copied, synced, or moved to another worker. The logins of a personal worker are managed by its owner, and those of a shared worker by an owner or admin of the organization. The organization holds one API key per harness (per provider where a harness has several), stored encrypted on the platform and managed by an owner or admin; a worker without a signed-in login for a harness uses it, and it is the only credential an ephemeral worker has. Whoever signs a login in sees the provider's terms and acknowledges them, once per worker login (D33). On a shared worker the notice also says that every member's teams that run on that worker will use the login, that the provider treats a subscription as one person's, and that an API key is recommended for shared workers; a subscription login there is allowed at the signer's risk. oh-my-pi is not any provider's official client: a subscription login there is allowed at the signer's own risk, after a warning that names the risk for that provider and an explicit acknowledgement recorded in the audit log (D28). Gremlet never extracts, stores, or relays subscription tokens outside the harness. | P0 |
| AGT-5 | Platform tools for every harness: the worker injects the Gremlet toolset (section 8.18) into each session, scoped to the team's permissions: issues and comments, delegation to other teams, waits and timers, asks and approvals, Drive, secrets requests, and, where granted, management of Gremlet itself. | P0 |
| AGT-6 | Model and effort selection for the team lead and for each subagent, with an override per issue, from what the team's harness and the credential it runs with offer. There is no silent fallback: a model or effort that credential cannot run is an error that names the cause. An organization can allow or deny models, and a routine pinned to a model that has been turned off fails visibly. | P0 |
| AGT-7 | Instructions are rules (section 8.19), not a hierarchy of files per level: each has an owner, an addressee, and a load mode. Before every run Gremlet compiles the context for the lead and for each subagent from the rules addressed to it, and the adapter delivers the bundle through the harness's native mechanism where it has one and through the Gremlet toolset where it does not (CTX-8). A repository's AGENTS.md or CLAUDE.md is one rule, addressed to engineering by default (CTX-9). | P0, as section 8.19 sets per requirement |
| AGT-8 | Sessions live on the platform: the harness's session state for every issue is synced continuously to the platform's storage, encrypted, and can be restored on any worker with the same harness. A worker restart, a lost machine, or a migration never loses the issue's record or its work; where a harness cannot resume the moved session, work continues in a new session seeded from the transcript, and the interface says so (D32, as in WRK-12). | P0 |
| AGT-9 | Usage accounting for every run: tokens, run time, and cost where the harness reports it, attributed to issue, agent, team, project, member, and organization. Subscription usage is tracked in tokens and limit windows, with an estimated price for comparison. | P0 |
| AGT-10 | Limit awareness: detect a subscription or rate limit on a worker's login or on an organization key, and mark it limited until the reported reset, or for a backoff when none is reported. Runs that need it wait with the cause `account_limited`, a note on the issue says so, and they start again by themselves when it clears, or placement puts them on another eligible worker. The organization's key is never used as an automatic fallback for a limited login, and a run that waited on a limited subscription login is not moved to another subscription login of the same provider (D31, D67). The usage view and the run show which credential paid for each run. | P0 (waiting and the note), P1 (credential shown on each run) |
| AGT-11 | Permission mapping: a harness's permission prompts appear as Gremlet approvals and follow the agent's permission rules (section 8.8). | P1 |
| AGT-12 | Skills are rules in index mode that carry files and scripts (CTX-15): owned and addressed like every rule, stored on the platform, imported from repositories and plugins, and delivered as the harness's native skill where it has one, otherwise through the Gremlet toolset. | P1 |
| AGT-13 | MCP connections managed centrally (remote with OAuth or API key, local stdio), owned by a member or the organization, and injected into harness sessions per team permissions. Every connection kind (harness account, MCP connection, git connection, worker) shows one health state: connected, needs connection, needs reconnect, missing permissions, unavailable, not checked, or disabled, each with one fix, and a Test button that shows the step that failed. MCP server settings can be imported from the three harnesses' own configuration files. A team can propose a connection for a service it needs; a person adds or approves it. | P1 |
| AGT-14 | Adapter SDK and contract test suite so the community can add harnesses; supported harness versions are pinned and tested. | P1 |
| AGT-15 | Mixed harnesses: different teams in one organization run on different harnesses and models, and work together through issues. | P0 |
| AGT-16 | A built-in agent loop against model APIs, shipped as one more adapter. | P2 |
| AGT-17 | A personal worker's login serves only its owner's runs: a personal worker takes only runs whose responsible member is its owner, so a member's subscription on their own computer is never used for another member's work (D67). A shared worker's login, and the organization's key, serve the runs of every member whose teams run there. Usage is still attributed to the run, the team, and the responsible member (AGT-9), and each attempt records which credential it used. The responsible member changes only by an explicit takeover or handover (D29). | P0 |
| AGT-18 | Subagent rosters: the adapter turns a team's roster into the harness's native subagent definitions (name, description, instructions, model, tools), keeps them in sync when the roster changes, and reports which subagent did what in a run. Per-subagent tool limits are enforced in full on Claude Code and only in part on Codex CLI and oh-my-pi; the interface shows plainly which limits a team's harness enforces (D39). | P0 |
| AGT-19 | Accounting never blocks: a usage report that is missing or late never holds a budget, a dispatch, or a resume. A run whose usage has not been reported shows its usage as unknown, budgets count what has been reported, and a late report (for example one a worker spooled while offline, or one that arrives after a person ended the run, RUN-17) is added and counted when it arrives. Raising a limit or releasing a hold resumes work at once, whatever the state of any report. | P0 |
| AGT-20 | Pricing provenance: every usage row records where its cost came from: reported by the harness, the price table in effect (with its version), a price an operator set, or unknown. | P2 |
| AGT-21 | Sharing organization API keys by rule: an organization holds more than one key per harness, and a rule says which teams may use each. Until then the organization has one key per harness, which every worker without a login for that harness uses (AGT-4, D67). | P1 (D66, D67) |

### 8.4 Issues

The issue is the center of the product: the unit of work, the conversation about it, and the record of everything agents did for it.

| ID | Requirement | Pri |
| - | - | - |
| ISS-1 | Issue fields: title, description, status, priority, labels, assignee (team or member), project, goal, parent and sub-issues, relations (blocks, relates), due date. The project of an issue assigned to a team is that team's project (D58); an issue assigned to a member or to nobody keeps the project it was created in. Every issue has a key made of the project prefix and a number (prefix of 1 to 8 letters, editable, for example GRM-12), used in the CLI, in comments, in branch names, and in commit messages; the key keeps working after the issue is archived, after its project's prefix is changed, and after the issue moves to another project (ISS-4). | P0 (every field but the goal), P1 (the goal, with ORG-5; D65) |
| ISS-2 | List and board views per team, project, and member, with filters, saved views, and keyboard-first editing. Pins and shared folders for issues and teams; bulk actions with range selection and undo; issues created by routines are hidden from the default list and shown by a filter. | P0 (list, filters), P1 (board, saved views, pins, folders, bulk actions with undo; D65) |
| ISS-3 | The issue is the conversation: comments by people and teams, mentions, and attachments in both directions. A comment or mention addressed to the assigned team triggers a run. Comment-level controls: stop (interrupts the run, the issue stays open), mute (plain replies are ignored, direct mentions still work), aside (the comment is excluded from the agent context), and archive; a person's comment on a closed issue reopens it and delivers what arrived meanwhile. A comment can reply to another comment, and its author, person or team, can edit it, with the edit shown. Comments render images in place and Mermaid diagrams, and an HTML visual (a chart, a small interactive model) attached by an agent renders inline in a sandboxed frame. | P0 (comments, mentions, attachments, images in place), P1 (comment-level controls, replies, edits, inline visuals) |
| ISS-19 | Asking another team by mention: mentioning a team in a comment on an issue it is not assigned to asks that team a question. A person or a team may do it, within the visibility and reporting lines that already limit what teams may address (TEAM-5, TEAM-6). The mentioned team answers in a comment on that issue through a short run of its lead that reads the issue and its conversation; it does not take the issue, its lock, or its workspace, and changes nothing but the comment it writes. If the answer needs work, it says so and the asker files a sub-issue. The answer run is an item in the mentioned team's queue, ordered by priority, and the team still runs one thing at a time. The asking team may end its run waiting for the reply and is woken by it, like any other wait. Usage is paid as for any run on that issue, and the guards on wakes and retries count these runs too. A mention of the assigned team keeps its meaning (ISS-3). TEAM-5 is unchanged: this lives on the issue, not in a side channel (D68). | P1 |
| ISS-14 | Side conversation: ask a question about an issue with its full context without steering the run, and fork an issue into a new one with a summary and a choice of worker. | P2 |
| ISS-4 | Assignment starts work: assigning an issue to a team triggers a run of its lead; reassigning hands the issue over with its history. A team reassigns an issue only to teams of the issue's project and files a new issue for work in another project (TEAM-5); a person can move an issue to another project, where it gets a new key and its old key keeps working (D62). | P0 |
| ISS-5 | One team per issue: an issue is assigned to exactly one team (or one member) at a time, with an execution lock, so two teams never work the same issue. Work for another team is a separate sub-issue. | P0 |
| ISS-6 | Delegation between teams: a team or a member breaks an issue into sub-issues and assigns them to other teams, in its own project or in another one (TEAM-5); the parent's assignee is triggered when a sub-issue finishes or is blocked. A lead can lay its sub-issues out as drafts, refine them, then dispatch them in dependency order; each dispatch states the worker and workspace it was given (RUN-7). | P0 (delegation), P2 (drafts) |
| ISS-17 | Project intake: a project may name an intake team, one of its own teams (the project's setup suggests its managing team), and an ordered list of routing rules, each a condition on the issue's labels (and the discipline a label stands for) and the team that gets it. People who may edit the project set both. An issue that is ready for work (in any status but backlog) and has no assignee is routed at once: the first matching rule assigns it to that rule's team, and when none matches it goes to the intake team. An issue in backlog is routed when it leaves backlog, an issue created with an assignee is not touched, and a project without an intake team or rules behaves as before. Routing is an ordinary assignment (ISS-4): it starts a run under the usual rules (ISS-5, the team's queue, RUN-16). The issue's history says how it was assigned: by which rule, by the intake team, or by a person. When routing cannot start anything, because the project has no intake team and no rule matches, or the team cannot run for a cause ISS-15 names, the issue says so as ISS-15 does (D68). | P0 |
| ISS-18 | Routing by the intake team: the intake team's lead routes what reaches it. It reassigns the issue to a team of the project, splits it into sub-issues for several teams (ISS-6), or does it itself when it is its own kind of work; its standing context says that an issue which came through intake is routed first. A team that received an issue it should not have sends it back to intake with a comment saying why, and the intake lead routes it again (D68). | P0 |
| ISS-7 | Deliverables are submitted on the issue (section 8.17), and status follows the work, for example "In review" when a deliverable is submitted. | P0 |
| ISS-8 | Statuses: backlog, todo, in progress, in review, needs you, blocked, done, canceled. Workflows are configurable per team. "Needs you" is also a flag on a run and on a team, independent of the status: a team can be waiting on CI while an ask is open. Every state carries an open or closed type, so views across teams with different workflows still work. Status is derived from the work and never set by hand, except by people moving an issue. | P0 (defaults), P1 (configurable) |
| ISS-9 | Structured asks: on an issue, an agent can ask a multiple-choice question, request an approval, request a secret, or request a manual step in a terminal or browser. The issue moves to "needs you" and the answer triggers a run. One ask card serves every kind: choice, approval (with approve once and save as rule, GOV-4), secret, terminal step, browser step, raise a budget, and limit run-out (AGT-10). Each card says what each answer will do, names who may answer (the responsible member, D29) and disables itself for everyone else with the reason, and an action whose side effect is not obvious (for example one that changes who can see something) asks for an explicit confirmation. Answering clears the flag and triggers a run. An agent can withdraw its own open ask, or replace it with a new one in one step. A terminal step opens a terminal restricted to the command the ask names, like the sign-in terminal of D36, so it does not wait for WRK-17. A desktop step, on a worker with a display, comes with WRK-15. | P0 (desktop step P1) |
| ISS-10 | Create an issue from anywhere with one sentence and give it to a team; its lead picks it up. The command palette can create an issue from the text typed in it and give it to a team. | P0 |
| ISS-11 | Several people work in one issue; every comment carries its author. | P0 |
| ISS-12 | Search over titles, descriptions, comments, and run transcripts; archive and restore. | P1 |
| ISS-13 | Issue templates. | P1 |
| ISS-14 | Two-way sync with external trackers (Linear, GitHub Issues, Jira) as an alternative to the built-in tracker. | P2 |
| ISS-15 | Say when nothing will run: when an issue is assigned to a team that cannot start it, because the team is paused or held, a budget it counts against is exhausted, every credential it could run with is limited, or no worker can take its runs (none in its pool offers its harness, the worker it is pinned to is offline, or a worker has neither a login for its harness nor the organization's key), the assignment says so at once, in the interface, in the API's answer, and in the toolset's result to a team that delegated. The issue's thread shows the same statement until the cause clears. Each statement carries one action that clears the cause (resume, raise the budget, sign a worker in, set the organization's key, start or pair a worker) for a person who may take it, and names who can take it for everyone else. When the team is only busy with other issues, the statement gives the issue's place in its queue. | P0 |
| ISS-16 | Issue documents: an issue holds documents in named slots (for example plan, brief, report), each with its revisions and who wrote each one, written by its team through the toolset or by a person. An ask or an approval can be bound to one revision of a document: the card shows that revision and what changed since the last revision a person reviewed, and goes stale, with its answer refused, when a new revision is written or a person comments on the issue after the card was raised. A document can be submitted as a deliverable (NCW-2). | P1 |

### 8.5 Runs

A run is what happens when an agent picks an issue up. Runs are where the engine lives: real machines, live output, steering, and triggers.

| ID | Requirement | Pri |
| - | - | - |
| RUN-1 | A run executes one team on one issue: the team lead's harness session, with the team's subagents, in the issue's workspace on a worker. | P0 |
| RUN-2 | Triggers: assignment, comment or mention, answer to an ask, approval decision, review decision, sub-issue finished or blocked, timer, background command exit, CI result, pull request review or comment, merge or conflict, webhook, routine. A team or organization setting per event type (person feedback, CI result, conflict, each review bot) chooses react, keep as context, or ignore, with a personal override. A failing CI result wakes the run at once and passing results are batched; merge and conflict events wake it only when a person has written on the issue within a configurable window (default 3 days); a closed issue never wakes. | P0 (through background command exit, and CI results on a pull request the issue owns), P1 (rest) |
| RUN-3 | Runs are durable and continue with no client connected. | P0 |
| RUN-4 | Live view: agent text, reasoning summaries, tool calls, and results stream to every client watching the issue. | P0 |
| RUN-5 | Steering a working run from the issue, which is the same conversation as the team's chat (TEAM-14): steer (delivered after the current step), interrupt (stops the step now), queue (delivered after the run). The run acknowledges the message and continues with it. Every steer, interrupt, and queued message returns a receipt. A strip above the composer lists the messages not yet delivered, each with send now, cancel, and edit; a message the run has already taken answers "too late" instead of failing. | P0 (steer, interrupt, receipts, pending strip), P1 (queue) |
| RUN-15 | Edit a sent message: the team continues from the edit, the original stays as a version that can be switched back, and the interface says the workspace was not rewound. | P2 |
| RUN-6 | Session continuity: every run of a team on an issue resumes the same harness session, so the team remembers the issue. | P0 |
| RUN-7 | One workspace per issue, kept across its runs and released when the issue closes; when the workspace policy limits directories, a waiting issue's files are kept as a checkpoint and restored at its next run (WRK-25). A sub-issue gets its own workspace or shares its parent's, by choice; a sub-issue in another project, or an issue that moves to another project, always gets a workspace of its own project. | P0 |
| RUN-8 | Run outcomes: finished, waiting (names what it waits on), needs you, failed, stopped. The outcome shows on the issue and on the team. The lead can end a run with its outcome and a one-line note, shown on the issue and the team, without writing a comment when nothing needs saying. | P0 |
| RUN-9 | Waiting: an agent can end a run waiting on a timer, a command, or an event, and is triggered when it happens. A CI result on a pull request the issue owns is P0. Events include ones the team does not own: a pull request or CI run elsewhere, a git host event, and a one-off webhook URL the team mints for the wait. | P0 (timer, command, CI result on its own pull request), P1 (other events) |
| RUN-10 | Full session on the issue: the complete session of every agent that worked on it, the lead and each subagent, across all runs, in order: messages, reasoning summaries, tool calls with their inputs and results. Each run shows its trigger, duration, usage, and outcome. Readable live and afterwards, from every client. One accepted limit: on Codex CLI the brief a lead gives a subagent is not readable, and the interface says so plainly where the brief would be (D38). | P0 |
| RUN-18 | Working state lives outside the conversation, and Gremlet never compacts (D69). A team keeps the state of its work in the issue's plan document (ISS-16) and in team memory (CTX-11), which survive a compaction and a move to another worker, and the lead's standing instructions say so. The platform never summarizes or drops transcript content on its own: the full session stays readable (RUN-10). | P0 |
| RUN-11 | Stop and pause: a person can stop a run, pause an issue, or pause a team. A stop holds until a person resumes it. | P0 |
| RUN-12 | Run panel on the issue: workspace diff, running processes, previews, terminal, usage. | P1 |
| RUN-13 | Diff viewer for the workspace and for pull requests, with inline comments that reach the agent as issue comments. | P1 |
| RUN-14 | Session tools: filter the session by agent, search it, link to a moment in it, export it; usage attributed per subagent where the harness reports it. | P1 |
| RUN-16 | Guards on wakes and retries, so a loop cannot burn a budget unseen. An issue starts at most a set number of runs in a window (12 an hour by default) and a team at most a set number (60 an hour by default); triggers beyond the cap are kept and delivered together when the window allows, and a person's own message is never held by it. After a set number of consecutive runs on an issue that changed nothing (5 by default), meaning no status change, no comment, no change in the workspace, no deliverable, and no issue, ask, or approval created, the issue is held with the reason "no progress" and its responsible member gets one card to resume it, resume it with a higher count, or stop it; a run's one-line note (RUN-8) and a renewed timer do not count as progress. A failed start or a transient harness error is retried with exponential backoff (from 30 seconds, doubling, up to 30 minutes by default) up to an attempt limit (5 by default), after which the run ends failed; a limit error with a reported reset waits for that reset (AGT-10), and one without a reset waits by the same backoff. Each value is set for the organization and can be narrowed for a team. | P0 |
| RUN-17 | A person can always end a stuck run. Every run that has not ended, and every hold, has an action that does not depend on the platform reaching or verifying the worker: end the run now, which marks its attempt lost, frees the team and the issue at once, and fences the old attempt so that nothing it sends later is accepted; and release the hold. Work the old attempt did after its last checkpoint stays on its worker and is offered as a separate checkpoint when the worker returns (WRK-10, WRK-11). An issue whose run has stayed past its expected time in a state that should be brief (starting, ending, or running with its worker unreachable past the grace period) is marked "needs recovery" in the inbox and in issue lists, with one card that names the state and the action. Whoever may stop the run (RUN-11) may take these actions, and each one is recorded on the issue and in the audit log (GOV-6). | P0 |

### 8.6 Teams, team leads, and subagents

A team is one role in the company. It is what a person hires, what an issue is assigned to, and what runs on a worker.

**Teams live inside projects (D58).** The model is organization, project, team, issue. A team belongs to exactly one project, the one it is hired into, and an issue's project is its team's project. Team templates belong to the organization and are how the same team appears in several projects: one template, one team per project (TEAM-18, ORG-1, ORG-2). The rows that change say so. These stay as they are, and now read against the nesting: rule refinement from organization through project and team to member (CTX-6), where the project is always the team's own, so a team's context no longer changes with the issue; memory at the organization, project, and team levels (CTX-11, D48), where project memory reaches the leads of the project's teams; budgets per organization, team, project, agent, and issue (GOV-1), where a team's runs always count against its own project's budgets; Drive scopes (DRV-1) and secret scopes (SEC-1); worker pools at organization level with a project default that a team's own target overrides (WRK-9); global stop per organization, project, or team (GOV-9), where pausing a project pauses every team in it; autonomy levels per team and per project (GOV-10); goals (ORG-5); usage attribution (AGT-9); and the list views per team, project, and member (ISS-2).

**The org chart is a tree (D59).** Every team has at most one parent team, and a team at the top reports to a person (TEAM-6). A child works in its parent's project unless it is given another, so a subtree usually shares one project, and a top team in a project without a repository can direct subtrees in other projects. Templates are trees as well (ORG-2), and instantiating one creates a staffed subtree (ORG-11). On the tree, budgets nest along the tree as well as by project: a managing team staffs within its project's budget, or within a usage ceiling a person sets on its subtree, inside its parent's (GOV-1, ORG-14). Visibility does not follow the tree: a parent sees what its responsible member can see (IAM-4). Rules and memory stay at the organization, project, team, and member levels and gain no level per subtree (CTX-6, CTX-11): a department's shared rules come from its template, copied into each team it creates, or from its project (D62).

| ID | Requirement | Pri |
| - | - | - |
| TEAM-1 | A team has: name, purpose, harness, discipline tags, team lead, roster of subagents, the rules and skills it owns, its memory, connections, permissions, budget, the project it is hired into (exactly one, set at hiring, D58), the template it was hired from if any, its repository access (TEAM-20), worker or pool, responsible member, and the team or person it reports to. | P0 |
| TEAM-2 | The team lead is the team's main agent and orchestrator. It picks up every issue assigned to the team, plans the work, calls subagents, checks what they return, and submits deliverables. | P0 |
| TEAM-3 | The roster of subagents is configured per team, and may be empty: a team without subagents is a single agent, its lead. Each subagent has a name, a role description, discipline tags (its team's unless set), a model and effort, and the tools and connections it may use; its instructions are the rules addressed to it (CTX-8), and it has no memory of its own (CTX-11). Where the team's harness enforces a subagent's tool limits only in part, the roster shows plainly which are enforced (D39). | P0 |
| TEAM-4 | Teams can run on different harnesses. Example: a management team with CEO, CTO, and COO subagents on Claude Code, and a development team with engineering manager, developer, and QA subagents on oh-my-pi. From P1 a team can also run on any harness that speaks ACP (AGT-3). | P0 |
| TEAM-5 | Teams work with each other only through the issue tracker: they create issues and sub-issues for other teams, comment, mention, and review deliverables. There is no side channel between teams. Project boundaries do not limit this: a team can create an issue for a team in another project within its visibility (IAM-4) and the reporting lines (TEAM-6), and the issue belongs to the receiving team's project (D62). | P0 |
| TEAM-6 | Reporting lines form a tree, the org chart: every team has at most one parent team, and a team at the top reports to a person. A child works in its parent's project unless it is given another (D58), so a top team in a project without a repository can direct subtrees that work in other projects. Work flows down as issues a parent files to its children, and blockers flow up; filing elsewhere follows TEAM-5 and needs a rule that allows it. A change of parent is refused if it would make a cycle. | P0 |
| TEAM-7 | One issue at a time: a team has at most one active run. Other issues assigned to it wait in its queue, ordered by priority. An issue that is waiting on something does not hold the team: once the team has created an issue for another team, or answered in the comments and is waiting for a reply, CI, or a person, it takes the next issue. The waiting one rejoins the queue when its trigger arrives. | P0 |
| TEAM-8 | Team page: the lead and the roster, what the team is working on now, issues by status, its worker, usage, and the limit state of the credential it runs with. | P0 |
| TEAM-9 | Pause and resume a whole team with one action. | P0 |
| TEAM-10 | Move a team to another worker or pool with one action (WRK-12), once the target has a credential for the team's harness: its own login or the organization's key (D67). | P0 |
| TEAM-11 | Team rules and memory: the rules and skills a team owns, and its memory, are managed on the team page and through the toolset (section 8.19). Team memory, in the minimal form of CTX-12, is P0; the team Drive for notes and reports stays P1. | P0 (team rules, minimal team memory), P1 (team Drive) |
| TEAM-12 | Team digest: the lead keeps a short summary of what needs people, what is new, and what is in progress, visible in every client. The same summary is available for the whole organization: what needs people across all teams, built from the inbox. | P1 |
| TEAM-13 | Org chart view: the tree of teams with their rosters, for the organization and for each project, with teams hired on demand marked, each managing team's maximums and ceiling in use, and for each branch the budget carved and used and its open issues and asks rolled up (D59, ORG-14). | P0 (the read-only view), P1 (acting from the chart) |
| TEAM-14 | Direct chat with any team, from every client. The chat is the conversation of an issue: what is said in the chat is on the issue, and the team's replies in the chat are its work on that issue. | P0 |
| TEAM-15 | Starting from chat: when the team is idle, the first message opens a new issue (titled automatically, editable later) and starts a run. No form has to be filled in to give a team work. | P0 |
| TEAM-16 | Steering from chat: when the team is working, a message goes to its current issue and steers the run (RUN-5). The member can instead file the message as a new issue in the team's queue. | P0 |
| TEAM-17 | The chat shows the team's current issue first, with its queue and past issues one step away, each with its conversation and full session (RUN-10). Several members can take part in the same conversation (ISS-11). | P0 |
| TEAM-18 | Parallel capacity comes from more teams: several teams can be hired from one template, into one project or into several, by a person or by a team with the staffing grant (ORG-8), and an issue can be given to a group of like teams so that the first free one takes it. | P0 (several teams from one template), P1 (groups) |
| TEAM-19 | Subtree authority: one rule, used by every operation, says what a managing team may do below it. Over the teams in its subtree it may create, assign, and reassign issues among them, read and comment on their issues and sessions, pause and resume their runs, dismiss the ones hired on demand (ORG-10), and carve and reclaim their budgets within its own (ORG-14). It may not change their grants, harness, responsible member, or reporting line. Its subtree includes descendants in other projects (D62). Visibility still applies: it acts with its responsible member's visibility (IAM-4). | P0 |
| TEAM-20 | Repository access, set in the template and at hire, per team with an override per repository: write (the team commits, branches, pushes, and opens pull requests); read (it builds and tests but cannot change the repository: no commit, branch, push, or pull request, and no push credential is given to it); or none (no checkout; it reads code on demand, as CTX-9 already gives teams outside the native files' addressee). A subagent has its team's access or a narrower one, enforced as far as the harness allows (D39). Only a person can change a team's access, and the change applies from its next run; a team cannot change its own (MCP-5). | P0 |
| TEAM-21 | Stuck delegation: when an issue waits on another issue (a sub-issue, or an issue it filed for another team) whose team cannot run it, for any cause ISS-15 names, the waiting issue shows that cause and the issue it comes from, and the cause passes up through every issue that waits on it in turn. When the cause needs a person (a hold, an exhausted budget, a missing worker or sign-in) rather than time (a limit window with a known reset, a team busy with other issues), the responsible member of each waiting issue gets one card with the action that clears it, or the name of who can take it; one cause raises one card per member, however many issues wait on it. | P0 |
| TEAM-22 | Org chart at scale: branches collapse and expand, wide trees use a compact layout, each team's node shows its current issue and its roster, a collapsed branch shows the rollups of TEAM-13 together with its queue length and active runs, and a team can be found by name. The chart loads branch by branch, so a large tree opens as quickly as a small one. | P1 |
| TEAM-23 | Fair ordering: a team's queue stays ordered by priority (TEAM-7), but at least one start in every four goes to the issue that has waited longest, so a stream of new or higher-priority issues cannot keep an older one waiting forever. | P2 |

### 8.7 Hiring, templates, and goals

| ID | Requirement | Pri |
| - | - | - |
| ORG-1 | Hiring: create a team in a project, from scratch or from a template, in the interface or through the Gremlet toolset. Hiring names the project first, and a team stays in that project: to have the same team in another project, hire its template there (D62). A team hired from a template is a copy that names its template; a later change to the template does not reach the teams hired from it in the first release (D62). A person hires freely; a team hires only with the staffing grant, under the hiring mode and its limits (ORG-8, D59). | P0 |
| ORG-2 | Team templates: a portable definition of lead, roster, harness, disciplines, instructions, skills, and routines. A template is a tree: it lists its child templates, each with a count range (a standing minimum and a maximum that includes teams hired on demand) and the project the child works in, which is its parent's, a new project the template declares, or an existing project a person sets for that child on one team. Templates are composed by reference to pinned versions and identified by slug, so a department template is reused inside a company template; a template for a project or for a whole organization is the same thing at a different size. A template that references itself, directly or through others, is refused. A template and every template it references are exported and imported as one file with secrets scrubbed (ORG-16). Templates belong to the organization, not to a project. A template may have an empty roster (TEAM-3). Built-in templates for a management team over development teams, and for a development team. | P0 (nesting and composition in the model and the file, the built-in templates), P1 (an editor for deep trees, more built-in trees) |
| ORG-3 | More built-in templates (QA, research, content, marketing, support, operations) and a community catalog. | P1 |
| ORG-4 | Every agent, lead or subagent, has an identity: name, gremlin avatar, role. | P0 |
| ORG-5 | Goals: organization, team, and project goals; issues and projects link to a goal, and teams receive its ancestry as context. | P1 |
| ORG-6 | Team configuration is revisioned, with diff and rollback. The rules a team owns are versioned from M1 with rollback of one rule (CTX-14); the diff view across a whole team configuration is P1. | P1 |
| ORG-7 | Performance view per team and per subagent: approved against changes-requested deliverables, interruptions per issue, usage per issue. | P2 |
| ORG-8 | Staffing: a managing team with the staffing grant hires teams under itself to run issues, but only the child templates its own template lists, up to each one's maximum, within the hiring policy (ORG-13), and with a budget carved from its own for each hire (ORG-14). A person can lower or raise a maximum for one team. The managing team's hiring mode decides how: off; propose, where each hire waits for a person; or automatic within the limits, the default (D62). A project can refuse hires into it. A hire beyond any limit, or under propose, waits for a person as a hire request (ORG-15). A hired team gets at most its hirer's grants, and gets the staffing grant only for its own subtree, when its template lists children (D62). A team hired on demand is named after its template with the next number (for example "Development 2"), and a person can rename it. | P0 |
| ORG-9 | Choosing a team: for each issue the managing team prefers a free child that fits (one hired for the child template the work needs, with no active run and an empty queue) and hires only when none is free; the toolset refuses a hire while a fitting child is free, and names it. At the maximum, the issue joins the queue of the fitting child with the shortest queue (TEAM-18). Other teams are reached by filing issues to them (TEAM-5). | P0 |
| ORG-10 | Dismissal: a managing team may dismiss a team below it that was hired on demand, once that team and everything below it has no open issue and no run; on-demand teams below it are dismissed with it, and a standing team below it blocks the dismissal. A dismissed team is archived, not deleted: its sessions stay on their issues, its workspaces were released with its issues (RUN-7), and its memory is kept with it. The next hire for the same child template under the same parent brings back the most recently dismissed team with its memory instead of an empty one (D62). Teams hired on demand are marked as such, and they are the only ones a team may dismiss. A team hired on demand that has had no open issue for the hiring policy's idle time (a day by default) is dismissed automatically, as well as by hand. A person can keep a team hired on demand as a standing team, never above its slot's maximum (D62). Standing teams, created by instantiating a template or hired by a person, change only by a person. | P0 |
| ORG-11 | Instantiating a template: hiring a template at a point of the tree (under a team, or at the top under a person) with a project creates the standing teams of its whole subtree, with their reporting lines and the minimum count of each child, and any project a node declares, so a new project, a department, or a whole organization arrives staffed (D59). A person sees the same preview as for an import (ORG-16) before anything is created. | P0 |
| ORG-12 | Capacity for a hire: a hired team needs somewhere to run, a worker in its pool that offers its harness and has a credential for it, either that worker's own login or the organization's key for the harness (D67). A personal worker counts only for hires whose runs would have its owner as the responsible member. Under D29 a run's responsible member is the member responsible for its issue, which for work delegated to the hired team is the member responsible for the parent issue; the hired team's own responsible member is the managing team's. When there is no such worker, the hire is not made and an ask names what is missing (a sign-in on a worker, the organization's key, a worker, a pool). When one exists but is busy, the hire is made and the team's first run waits like any run. No team is hired while every credential it could use is in a limit window, because the new team would only wait: staffing limits add teams, never subscription capacity (AGT-10). | P0 |
| ORG-13 | Hiring policy: people set a hiring policy for the organization, and can narrow it for a project and for a managing team: the maximum number of teams hired on demand under one managing team, the maximum depth of the tree below it, the maximum number of hires per period, the hiring mode (set for the organization and for each managing team; a project can only refuse hires, D62), how long a team hired on demand may stay idle before it is dismissed (a day by default), who answers a hire request (by default the person ISS-9 names), and the largest budget one hire may carve. Every policy that applies to a hire must allow it: the organization's, the project's it lands in, and those of the managing team and every team above it. A narrower policy can only tighten a broader one. The one hire operation enforces it, so the interface, the API, and the toolset cannot go around it. | P0 |
| ORG-14 | Budgets along the tree: a managing team staffs within its project's budget by default; a person can instead set a usage ceiling on its subtree, which nests inside its parent's (D62). Every hire states the budget it carves for the new team from its managing team's remaining budget, within the policy's largest hire (ORG-13). The carved budgets of a team's children together never exceed the team's own, and a carved budget returns to the parent when the child is dismissed. A team cannot raise its own budget or a child's beyond what it holds (MCP-5). The org chart shows, for each branch, the budget carved and used (TEAM-13). | P0 |
| ORG-15 | Hire requests: a hire is a request with states: a draft the managing team can refine, waiting for a person, ready once the team exists and its harness has been checked on a worker, denied, or withdrawn. Within the limits and in automatic mode a submitted request becomes ready at once. A request names the issue it is for, and a retry of the same request never creates a second team. The card shows everything the hire will create: each agent's role, harness, and model, the worker or pool, the responsible member and who pays (ORG-12), the grants, the carved budget, and every limit it counts against. The answers are approve and deny, each with an optional typed reply; a reply that asks for changes triggers the managing team, which can submit a revised request. An approved request links to the team it created, and the team page links back. | P0 |
| ORG-16 | Importing a template: before anything is created, the import shows the resolved tree, every template and version it brings, each child's count range and project, every limit and budget it will set, each agent's harness and model, the worker or pool, the grants, and every secret it will ask for. Conflicting versions and reference cycles are refused. Import and instantiation never fill in a limit, concurrency, budget, harness, model, or permission the file did not state: where Gremlet must apply a default, the preview lists it, and the team shows it as a default afterwards. | P0 |

### 8.8 Governance and cost control

| ID | Requirement | Pri |
| - | - | - |
| GOV-1 | Budgets per organization, team, project, agent, and issue, per period, in tokens, run time, and number of runs, and in currency where cost is reported; budgets also nest along the org chart: a team's subtree can have a usage ceiling inside its parent's, and without one a managing team staffs within its project's budget (ORG-8), and a hired team's budget is carved from its managing team's (ORG-14). | P0 |
| GOV-2 | Threshold alerts and automatic pause at the limit; a person can raise the limit and resume. | P0 |
| GOV-3 | Approval gates: configurable actions (merge, publish, send external messages, deploy commands, spending above a limit, hiring an agent outside its staffing limits, ORG-8) require a person's approval. | P0 |
| GOV-4 | Tool and connection permissions per team and per subagent: Allowed, Ask first, Off; "approve once" or "save as rule". | P1 |
| GOV-5 | Merge policy: agents never merge without an explicit instruction from an authorized person, unless a project rule allows it. | P0 |
| GOV-6 | Audit log of every action by people and agents, immutable and exportable. | P1 |
| GOV-7 | Revisioned configuration for agents, rules, and skills with diff and rollback. Every rule, skill, and memory entry is versioned from M1 and one rule can be rolled back (CTX-14); diffs and bulk rollback are P1; the same for the rest of the configuration is P2. | P0 (rule versions and rollback), P1 (diffs), P2 (rest) |
| GOV-8 | Usage dashboard: spend and tokens by model, agent, project, member, and time. | P1 |
| GOV-9 | Global stop: pause all agents in an organization, project, or team with one action. | P0 |
| GOV-10 | Default autonomy: an agent acts freely inside its workspace (files, commands, commits, branches, drafts). External-facing and irreversible actions need approval (NCW-3). Stricter or looser levels can be set per team and per project. | P0 |
| GOV-11 | Subscription logins through a client that is not the provider's official one (oh-my-pi, D28) are allowed by default. An organization admin can forbid them for the organization; such logins then cannot be signed in on any worker, and existing ones are not used for new runs (D42). | P0 |
| GOV-12 | A setting that can lock people out (requiring single sign-on, forbidding logins) cannot be switched on until a test has succeeded after the last change. An update to a plugin or an MCP server that adds a server, a key, or a wider scope waits for a person and can be rolled back. | P2 |
| GOV-13 | Effective permissions: for any team, subagent, and member, a view of every permission that applies (capability groups, tool and connection permissions, GOV-4; repository access, TEAM-20; approval gates, GOV-3; the autonomy level, GOV-10; hiring limits, ORG-13), each with its source (the organization's, the project's, or the team's policy, the template, the hire, the role, or a default), and of everything denied, with the reason (not granted, the responsible member lacks it, gated, or not enforced by the team's harness, D39). The view is computed by the same rule that decides each call, and it is an operation in the toolset and the API, as CTX-16 is for context. No grant exists that the view does not show, and a default shows as a default. | P1 |
| GOV-14 | Approvals bound to the call: for a tool or a connection set to Ask first, the card shows the exact arguments of the call, and "approve once" approves that call only. "Save as rule" saves the tool with the arguments the person chooses to fix, optionally for a number of uses or until an expiry. A pending request expires after a time the server sets (a day by default), and an approval or a saved rule goes stale when the tool's definition changes. A tool that a connected MCP server starts to offer after the connection was added or last reviewed arrives off, and a person turns such tools on one at a time. A dry run shows the decision a call would get, and the rule behind it, without making the call. | P1 |

### 8.9 Git and pull requests

This section applies to projects that have repositories. GitHub is the only integrated host through v1.0; any other host works as a plain git remote.

| ID | Requirement | Pri |
| - | - | - |
| GIT-1 | GitHub integration through a GitHub App the operator registers for their instance, with a guided setup. | P0 |
| GIT-2 | Agents of teams with write access (TEAM-20) clone, branch, commit, push, and open pull requests; commit authorship is configurable (agent identity, the directing member, or co-authored). | P0 |
| GIT-3 | Pull request ownership: CI results, reviews, comments, conflicts, and merges on a pull request trigger a run on the issue that owns it. | P0 (CI results), P1 (rest) |
| GIT-4 | Pull request view in the app: description, diff, checks, review comments, linked issues. Review findings are objects on the issue: severity (high, medium, low), confidence (confirmed, investigate), file and line, and a scenario. Their triage is open, resolved, or irrelevant; a later review carries the triage forward and never raises an irrelevant finding again; the owning team triages and fixes high-severity findings before it reports the issue ready. People, teams, and later the review agent (GIT-6) file them. | P1 |
| GIT-5 | Mentioning an agent on a pull request creates an issue or triggers a run on the linked one. | P1 |
| GIT-6 | Review agent: reviews a diff in a real checkout, posts inline findings by severity, tracks their triage status across pushes. Policy per repository: off, once, always. | P2 |
| GIT-7 | Stacked pull requests. | P2 |
| GIT-8 | Additional git hosts through a provider interface: GitLab, Gitea / Forgejo, Bitbucket. | P2 |
| GIT-9 | Works with any plain git remote without a host integration: clone, branch, commit, push; the deliverable is the pushed branch. | P0 |

### 8.10 Routines (automations)

| ID | Requirement | Pri |
| - | - | - |
| AUT-1 | A routine is a stored issue (title, description, assigned team; the project is the team's) with triggers and a run-as member. The run-as member is checked again at every firing; when the person leaves or loses access, the routine is disabled and says why. A service identity (API-3) can be the run-as. A team with the routines grant can create and edit routines through the toolset; creating one is gated like hiring (MCP-5), and its run-as is the team's responsible member. | P1 |
| AUT-2 | Triggers: cron schedule with timezone, incoming webhook, git host events, chat events, issue events. Cron schedules define their behavior at daylight-saving changes and for missed runs (missed runs coalesce into one). A routine can set a per-day run cap; a firing over the cap is recorded as a visible skipped run. A webhook URL is a credential: shown once, rotatable, deduplicated by an idempotency header, limited in size, and its body reaches the agent as untrusted data. A routine's runs list shows each failure reason, and queued runs can be cancelled. | P1 (schedule, webhook, cap, runs list), P2 (rest, and a plain-language run-when condition) |
| AUT-3 | Each firing creates a new issue or comments on a standing one; the history of firings is kept. | P1 |
| AUT-4 | Enable, disable, trigger manually, soft-delete, and restore. | P1 |
| AUT-5 | Webhook batching: group deliveries by key and close on count, time, or quiet period. | P2 |

### 8.11 Drive, secrets, and artifacts

| ID | Requirement | Pri |
| - | - | - |
| DRV-1 | Drive: versioned files outside git, scoped to organization, project, team, and member (a subagent has no Drive and no memory of its own); mounted into workspaces and browsable in clients. The platform keeps each owner's rules, skills, and memory entries in reserved folders of that owner's Drive; those folders are not mounted into workspaces and change only through the context operations of section 8.19. The version history shows which run or person wrote each version and restores a version as a new one. The operator sets a quota; a full Drive shows a "Drive is full" card on the issue and on the Drive page. | P0 |
| DRV-2 | Share links for Drive files with private, organization, and public visibility. | P2 |
| DRV-3 | Artifact previews (Markdown, HTML, images, PDF, video, diffs) and comments on passages. | P1 |
| SEC-1 | Secrets: encrypted at rest, scoped to organization, project, member, and issue; injected as environment variables; never returned to clients or models in plaintext. Precedence is issue over member over project over organization; issue values are write-only; an authorized member can reveal one value at a time. Until SEC-2 ships the interface says plainly that a value a program prints enters the transcript and recommends scoped, revocable credentials. | P0 (precedence, notice), P1 (reveal) |
| SEC-2 | Secret scrubbing from logs, transcripts, and snapshots. | P1 |
| SEC-3 | Short-lived cloud credentials through OIDC federation from the platform (AWS, GCP, Azure, Vault). | P2 |
| SEC-4 | External secret stores (Vault, cloud secret managers) as a backend. | P2 |

### 8.12 Integrations

The app and the PWA are the only channels for directing agents through v1.0 (decision D14). Chat connectors stay P2.

| ID | Requirement | Pri |
| - | - | - |
| INT-1 | Slack: create issues from mentions and DMs, mirror comments, notify. | P2 |
| INT-2 | Telegram and Discord connectors with the same model. | P2 |
| INT-3 | Linear: delegate an issue to an agent, mirror activity. | P2 |
| INT-4 | Plugins follow the open Agent Plugins specification, version 1.0.0 (D56); Gremlet defines no plugin format of its own. Section 8.20 holds the requirements. A community index of plugins is later. | P1 (installation, section 8.20), P2 (index) |
| INT-5 | Outgoing webhooks for issue, run, and pull request events. | P1 |
| INT-6 | Private network access for workers (Tailscale or WireGuard) is documented, not built in. | P1 |

### 8.13 Clients

The web app, the desktop app, and the CLI are each a complete client: every operation the platform offers is reachable from all three (CLI-0, D54). The desktop app and the CLI are also the two variants of the worker (WRK-1), so the program a person installs to lend their computer to their teams is the same one they direct those teams from.

**Common to all clients**

| ID | Requirement | Pri |
| - | - | - |
| CLI-0 | All clients use the public API; anything the web app does is possible through the API. | P0 |
| CLI-1 | Real-time sync: state changes appear on every client within one second without refresh. | P0 |
| CLI-2 | Connect to any instance by URL; several instances and accounts in one client. | P1 |
| CLI-3 | Themes: many built-in themes, each with a light and a dark mode, and a person switches between them (D64). Soot is the default theme. A person picks a theme, and separately System, Light, or Dark once for all themes. A theme sets token values only (the colours for light and for dark, the corner radius, the font stacks, and the case of section labels) and never restyles a component; a built-in theme that misses its contrast fails the build. By default the choice is the member's preference, follows them to their other devices, and can be overridden on one device; members cannot make their own themes in the first release, and the theme format allows it later (both defaults, section 13.2). Keyboard shortcuts, command palette. The command palette also searches issues by key and title, teams, and settings, and creates an issue from typed text (ISS-10). | P1 |

**Web app**

| ID | Requirement | Pri |
| - | - | - |
| WEB-1 | Served by the platform; no separate deployment. | P0 |
| WEB-2 | Surfaces: Inbox, Issues (list, board, and the issue view with comments, live run, deliverables, diff, terminal), Teams (page, chat, roster editor, hiring), Workers, Projects (a project's page with its teams, issues, context, and settings, and hiring into it), Usage, Settings. The sidebar lists teams by project, in reporting order within each project. | P0 |
| WEB-3 | Surfaces: acting from the org chart (its read-only view is P0, TEAM-13), Pull requests, Team digest, Routines, Drive browser, Goals, Admin. | P1 / P2 by feature |
| WEB-4 | Fully usable on a phone browser and installable as a PWA with web push. | P0 |

**Mobile apps (iOS and Android)**

Mobile ships in two phases. Phase 1 is the installable PWA with web push (WEB-4), part of the MVP. Phase 2 is React Native (Expo) apps in the stores, which share the API client and types with the web app.

| ID | Requirement | Pri |
| - | - | - |
| MOB-1 | React Native (Expo) apps for iOS and Android from one codebase, distributed through the stores and as direct builds (TestFlight, APK). | P1 |
| MOB-2 | Core flows: inbox of what needs you, issue list and issue view with the live run, chat with any team, comment and steer, voice dictation, attach photos and files. | P1 |
| MOB-3 | Decisions on the go: approve or reject asks, answer structured questions, merge a pull request, pause and resume teams. | P1 |
| MOB-4 | Push notifications for "needs you", completions, and failures, with per-issue and per-type controls. Push for store apps on self-hosted instances needs a relay, which comes after the MVP (D27). | P1 |
| MOB-5 | Create an issue from the phone, including picking the team, grouped by project. | P1 |
| MOB-6 | Read-only diff and pull request view, issue board, team view, team digest. | P1 |
| MOB-7 | Offline cache of recent issues and queued outgoing comments. | P2 |
| MOB-8 | Widgets and live activities for active runs. | P2 |

**Desktop app (macOS, Windows, Linux): the web interface with a worker inside**

| ID | Requirement | Pri |
| - | - | - |
| DSK-1 | The whole web interface in a native shell (Tauri), connected to any instance by its URL, with system notifications, a tray, and deep links. Everything the web app does, the desktop app does. | P0 (macOS, unsigned development build), P1 (signed builds; Windows, Linux) |
| DSK-2 | Embedded worker: the app pairs the computer as the member's personal worker from inside the app and runs agents in local folders, including the current checkout. The worker keeps running in the tray when the window is closed. | P0 (macOS), P1 (Windows, Linux; the current checkout) |
| DSK-3 | Auto-update with signed builds. | P1 |

**CLI: the worker daemon and a complete client**

| ID | Requirement | Pri |
| - | - | - |
| CMD-1 | One Rust binary, `gremlet`, with two roles: worker daemon and client. | P0 |
| CMD-2 | Client commands for every operation, generated from the same operation registry as the API and the toolset (one command per operation), plus signing in to an instance, and following and steering a run in the terminal. | P0 |
| CMD-3 | Terminal UI for following and steering runs. | P1 |
| CMD-4 | Signing in from the CLI is approved in the browser: the CLI shows a short code and opens the instance, the person approves that code there within ten minutes, and the CLI never asks for or handles a password. A personal access token remains an alternative for machines without a browser. | P1 |

### 8.14 Public API

| ID | Requirement | Pri |
| - | - | - |
| API-1 | Versioned REST API with an OpenAPI specification; generated TypeScript and Python clients. | P0 (API and spec), P1 (clients) |
| API-2 | Streaming of run and issue events over SSE or WebSocket with resume from a cursor. | P0 |
| API-3 | API keys scoped to organization and role; service users for automation; per-key spend caps. A key is created only in the app (never through another key), is shown once, may expire, and resolves its principal on every request, so removing a person or disabling a service user stops their keys at once. A service user has a role, a project allowlist, and a cap in tokens or run time. Keys carry scopes narrower than the role (P2). | P1 |
| API-4 | Idempotent create operations by request id. Comment and message send carry a client key: a repeated send returns the first result marked as a duplicate (P0). Other create operations take a request id (P1). Batch operations return one outcome per item. | P0 (comment and message send), P1 (the rest) |
| API-5 | Cursor pagination, consistent error format, rate limits. A resource a member may not see answers exactly like one that does not exist. | P0 |

### 8.15 Identity, access, and multi-tenancy

| ID | Requirement | Pri |
| - | - | - |
| IAM-1 | Local accounts with email and password, and sign-in with GitHub and Google. | P0 (local), P1 (GitHub, Google; D65) |
| IAM-2 | Organizations with roles: owner, admin, member; invitations by email or link. | P0 |
| IAM-3 | Several organizations per instance with strict data isolation. | P1 |
| IAM-4 | Project-level and team-level visibility and access (shared or private). A team is never visible more widely than its project: a shared team in a private project is seen only by those who see the project (D58). | P0 |
| IAM-5 | SSO through OIDC and SAML. | P2 |
| IAM-6 | Two-factor authentication and passkeys. | P1 |
| IAM-7 | Device and session management, including revoking workers and client sessions. | P1 |

### 8.16 Notifications

| ID | Requirement | Pri |
| - | - | - |
| NTF-1 | An inbox of everything that needs the member, across issues, approvals, and teams. Read state lives on the server per member: an issue has read and unread markers and a mention count, so every client agrees; a member can follow an issue without owning it (P1). | P0 |
| NTF-2 | Channels: in-app, web push, mobile push, email, chat connector. Per-member rules by event type. | P0 (in-app, web push), P1 (mobile push), P2 (email, chat) |
| NTF-3 | Mentions of members by agents and people. | P0 |
| NTF-4 | What is mine, written once: an issue is a member's when the member created it, it is assigned to them, they are its responsible member, they commented on it, they were mentioned in it, an open ask or approval on it names them among those who may answer, or they follow it. The inbox lists what needs the member: the asks and approvals they may answer, failed runs on their issues with an excerpt of the error, mentions, budget, stuck-delegation, and recovery cards, and their own workers and connections that need reconnecting. One query on the server defines that list, and the badge in every client is its count. | P1 |

### 8.17 Work beyond code

| ID | Requirement | Pri |
| - | - | - |
| NCW-1 | A project needs no repository. Its files live in the project Drive, in a git repository (documents as code), or both, and are visible in every client. | P0 |
| NCW-2 | Deliverables: an agent submits deliverables on an issue (files, documents, links, a pull request, a record of an external action); a reviewer approves or requests changes, and the request wakes the agent. | P0 |
| NCW-3 | External-facing and irreversible actions (sending email, publishing, posting, paying, deleting) require approval by default. | P0 |
| NCW-4 | Review gates per project or issue type: who must review (a person or a manager agent) before an issue is done. | P1 |
| NCW-5 | Team templates beyond engineering (ORG-3), each with a lead, a roster, instructions, skills, and default permissions. | P1 |
| NCW-6 | Connections to business tools through MCP, each with Allowed / Ask first / Off per team. Google Docs and Notion come first, so a deliverable can be a document there; email, calendars, CRM, social, and analytics follow. | P1 |
| NCW-7 | Browser automation on the worker for web tasks, with a live view for the person. | P1 |
| NCW-8 | Previews and passage-level comments for documents and media in every client, including the phone. | P1 |
| NCW-9 | Documents as code: Markdown and other text deliverables in a repository get rendered previews and rendered diffs, and follow the same pull request flow as code. | P0 |
| NCW-10 | Repositories in a project are primary (cloned into every workspace) or lazy (known by a generated one-line description and cloned on demand when work names them or needs them). | P1 |

### 8.18 The Gremlet toolset (MCP)

Gremlet is managed the way it is used: by asking. Everything a person can do in the interface is also a tool, so a person in any MCP client, or a team with the right permissions, can add projects, hire teams, and change how the company runs.

| ID | Requirement | Pri |
| - | - | - |
| MCP-1 | The toolset covers Gremlet itself: projects, teams and rosters, issues and comments, budgets, approvals, workers and pools, goals, routines, rules, skills, memory, connections, Drive, usage. A read-only operation reads another issue's status, comments, and session without waking its team, within the caller's visibility and a size limit, paged by a cursor (P0); searching inside that session is P1. Members can be listed, so a team can mention them (P0). Team memory and the digest are readable through the toolset. A Drive file's history can be listed and a version restored (P1). | P0 (projects, teams and rosters, issues and other issues' sessions, members, budgets, workers, rules, team memory), P1 (rest) |
| MCP-2 | Inside: the toolset is injected into every team's sessions, scoped by the team's permissions. Every team gets the issue tools. Management tools (add a project, hire a team, edit a roster, set a budget) go only to teams that are granted them, for example the management team. | P0 |
| MCP-3 | Outside: the platform serves the same toolset as a remote MCP server, so a member can run Gremlet from any MCP client with their own permissions, signed in with OAuth or an API key. | P0 |
| MCP-4 | One permission model and one audit trail for the interface, the API, and the toolset. Every tool call has a principal: a member, or a team acting for its responsible member. | P0 |
| MCP-5 | Guardrails: tools that hire, spend, delete, or change permissions follow the approval gates of section 8.8; a hire under the staffing grant within its limits, when its hiring mode is automatic, is the one exception (ORG-8). A team can never raise its own permissions or budget, nor the maximums, ceiling, hiring policy, or carved budgets that bound its staffing. | P0 |
| MCP-6 | The toolset is generated from the same schema as the public API, so they never drift, and it is versioned with it. | P1 |
| MCP-7 | Setup by conversation: a new instance can be brought to a working company by asking, for example "add a project for this repository, hire a management team and a development team, give them 20 hours a week". Both teams are hired into the new project, the development team under the management team, which gets the staffing grant within the limits asked for (D58, D59); with a template the project arrives staffed (ORG-11). | P1 |
| MCP-8 | The CLI mirrors the toolset (CMD-2). | P0 |
| MCP-9 | Pull requests and CI through the toolset, for the team that owns the pull request: open and edit a pull request (title, body, labels, reviewers, draft); read its state, mergeable state, and each reviewer's decision; read its CI checks with one verdict and the failing checks; read a failed job's log; read the comment and review timeline, comment, reply in a review thread, and resolve or reopen a thread. Review findings and their triage (GIT-4), searching pull requests across the organization, and publishing a screenshot or recording for a pull request follow. | P0 (edit, state, checks, failed job log, comments and threads), P1 (findings, search, media) |
| MCP-10 | A uniform floor on every harness: shell commands, reading and editing files including images, fetching a web page as text, searching the web, and, for the lead, calling its roster's subagents. Gremlet relies on the harness's native tool where it has one and supplies its own where it does not: a web fetch on the worker, and web search through a connection the operator adds (AGT-13). The team page states which of these a team's harness gives natively. A harness's own "ask the user" tool is switched off, so every question to a person is an ask card (ISS-9). | P0 (shell, files, web fetch, subagents), P1 (web search fallback) |
| MCP-11 | Who gets which tools: by default the lead gets every group the team is granted, and subagents get the reading tools and the workspace tools (shell, files, web, browser). Tools that speak for the team or change shared state (comments, asks, delegation, pull requests, memory, routines) are the lead's unless the roster grants them to a subagent (TEAM-3). Where the harness cannot attribute a call to a subagent, the limit holds only as far as D39 says. | P0 |
| MCP-12 | Scripted calls: inside a workspace, the `gremlet` CLI calls the team's own toolset with the team's identity, so an agent can batch many calls in one script in any language its shell has. The calls have the same permissions, approval gates, audit, and rate limits as tool calls; no credential is placed in the workspace. Gremlet adds no program tool of its own. | P1 |
| MCP-13 | Capability map: one list of what a person can do in Gremlet, each capability with a stable id, how a person does it in the interface, and how an agent or a test does it through the toolset, the CLI, or the API. The list is the index of the end-to-end tests, so a capability without a test, or a test that names an unknown capability, fails CI; and it is the source of the guide to the toolset that agents receive. | P1 |
| MCP-14 | Teams' notes on their tools: a team can file a note about its environment and tools (a tool that failed or misled it, a permission it lacked, an instruction it found unclear) through the toolset. A note is recorded once however often the call is retried, secrets are removed from it, it wakes no one, and the people who manage the team read the notes beside the audit log. A note is not a proposal to change a rule (CTX-13). | P2 |

**The toolset by capability group (D57).** The owner decided that a team must have roughly the same set of tools as a capable general-purpose agent environment gives an orchestrating agent today. The table is that set in Gremlet's terms: a team works on one issue at a time, so starting new work for others is delegating a sub-issue to a team in any project or hiring a team into a project (D58), reading another agent's work is reading another issue's session, and needing a person is the attention flag and the ask card. **Source** says where a tool comes from: the Gremlet toolset (an operation in the registry); the worker (a tool the worker answers locally); the harness's native tools, with a Gremlet fallback where a harness lacks one; or a plugin or MCP connection. **Who** follows MCP-11. **Permission** reuses the capability groups and the guardrails that exist (MCP-2, MCP-5, GOV-3, GOV-10). **Priority** follows one rule: P0 is what the M1 demo needs, teams of agents developing Gremlet itself (issues and comments, asks to people, delegation between teams, reading another issue's session, pull requests and CI including a failed job's log, secret and terminal-step requests, team memory and the Drive, waiting and being woken); P1 is what makes a team as capable as that environment for everyday work (browser and desktop control, port previews, moving work between workers, inline visuals, routines and event subscriptions managed by a team, generated images, finding and proposing plugins); P2 is the rest.

| Group | A team can | Source | Who | Permission | Pri | Requirements |
| - | - | - | - | - | - | - |
| People and asks | Comment for progress; end a run with its outcome and a one-line note (finished, waiting, needs you); mention a member; attach files and place images; ask through one card (choice, approval, secret, terminal step, browser step, desktop step); withdraw or replace its own open ask; look up members | Gremlet toolset | Lead | `issues` | P0 (desktop step P1) | ISS-3, ISS-9, RUN-8, NTF-3, MCP-1 |
| Issues and comments | Create, read, list, update, and comment on issues: status, priority, due date, labels, assignee, parent and sub-issues, relations; reply to a comment and edit its own comments; render a diagram, chart, or small HTML visual inline | Gremlet toolset | Lead writes, subagents read | `issues` | P0 (replies, edits, inline visuals P1) | ISS-1, ISS-3, MCP-1 |
| Delegation and other teams' work | Create and assign issues and sub-issues to other teams, in its own project or another one, within its visibility and the reporting lines (TEAM-5, D58); list teams and their state; read another issue's status, comments, and session without waking its team, page through it, and search it | Gremlet toolset | Lead; subagents read | `delegation`, visibility (IAM-4) | P0 (search inside a session P1) | ISS-6, TEAM-5, MCP-1 |
| Waits and wakes | Wait on a timer, a background command, a sub-issue, an ask, or a CI result on its own pull request, and be woken; wait on events it does not own (a pull request or CI run elsewhere, a git host event, a one-off webhook URL it mints) | Gremlet toolset; worker for commands | Lead (commands: both) | `issues` | P0 (events it does not own P1) | RUN-2, RUN-9, GIT-3 |
| Pull requests and CI | As MCP-9 | Gremlet toolset, through the GitHub App | Lead writes, subagents read | `pull_requests` | P0 / P1 as MCP-9 | MCP-9, GIT-2, GIT-3, GIT-4 |
| Secrets and manual steps | Ask for named secrets on a secure form; ask a person to run a command in a terminal restricted to that command; ask for a step in a browser or on a desktop | Gremlet toolset, with the worker's terminal and live view | Lead | `issues` | P0 (secret, terminal step), P1 (browser and desktop steps) | ISS-9, SEC-1, WRK-17, D36 |
| Memory, rules, skills, and Drive | Read, write, and delete team memory; read rules and load skills; propose rules and skills; read and write the Drives in scope; list a file's history and restore a version | Gremlet toolset; skills natively where the harness has them | Lead (memory, writes), subagents read | `issues`; rule changes approved by a person (CTX-13) | P0 (history and restore P1) | CTX-12, CTX-13, CTX-15, DRV-1, MCP-1 |
| Workspace: shell and files | Run commands in the foreground; start background commands that outlive the run, list, inspect, and stop them; read, write, and edit files including images; read code read-only without a checkout | Harness native; worker for background commands and repository reads | Both | Free inside the workspace (GOV-10) | P0 | WRK-14, RUN-9, CTX-9, MCP-10 |
| Web | Fetch a page as text; search the web | Harness native, with a worker fetch and a search connection as fallbacks | Both | Free; a search connection follows AGT-13 | P0 (fetch), P1 (search fallback) | MCP-10 |
| Browser and desktop | Drive a browser with a live view for the person; see and control a desktop, read windows and the clipboard, record the screen, on workers that have a display | Worker | Both | `issues`; external actions gated (NCW-3) | P1 | NCW-7, WRK-14, WRK-15 |
| Previews and moving work | List listening ports and publish one as an authenticated preview, and withdraw it; request a move of its issue to another worker, which a person approves; pass files between workspaces through the Drive | Worker and Gremlet toolset | Lead (previews: both) | `issues`; a move is always a person's decision (MCP-5) | P1 | WRK-12, WRK-14, WRK-16, DRV-1 |
| Company management | Hire teams into a project, from scratch or from a template (ORG-1); with the staffing grant, hire the child templates its template lists within its limits, prefer free teams, and dismiss on-demand teams below it (ORG-8 to ORG-10); instantiate a template (ORG-11); edit rosters and instructions, add projects and repositories, set budgets below itself, list workers, read usage, read and propose project setup | Gremlet toolset | Lead | `teams.manage`, `staffing`, `projects.manage`, `budgets.manage`, `workers.read`, `usage.read`; hiring gated outside the staffing limits, spending gated (MCP-5) | P0 (hiring, staffing, rosters, projects, budgets, workers), P1 (usage, setup) | ORG-1, ORG-8, ORG-9, ORG-10, MCP-1, MCP-7, WRK-13 |
| Routines and event subscriptions | Create, list, edit, enable, disable, and fire routines | Gremlet toolset | Lead | `routines.manage`, gated like hiring | P1 | AUT-1, AUT-4, MCP-1 |
| Connections, plugins, and generated media | Call the tools of connected MCP servers; propose a connection or a plugin installation for a person to approve; generate and edit images through an image provider's plugin | Plugin or MCP connection; proposals through the Gremlet toolset | Per roster (AGT-13); proposals by the lead | Connection mode per team (GOV-4); installs approved by a person (PLG-2) | P1 | AGT-13, PLG-2, PLG-4, NCW-6 |
| Scripted calls | Batch many toolset calls in one script | Worker (the workspace CLI) | Both, within the caller's grants | The caller's own | P1 | MCP-12 |

Not in the toolset, by decision: choosing a machine's size, because Gremlet runs no hosted cloud machines (section 3.2) and capacity comes from pools and autoscaling (WRK-8, WRK-18); messages and subscriptions in chat channels, because the app and the PWA are the only channels (D14, INT-1, INT-2); side channels between teams (TEAM-5); and a team changing its own worker, model, budget, or grants, which it can only ask a person for (MCP-5).

### 8.19 Context: rules, skills, and memory

A repository's AGENTS.md is read by a management team and a development team alike, and each needs different things from it. Context is therefore not a stack of files per level. **The unit is a rule**, and every rule says who owns it, who it is for, and how it is loaded. Instructions, skills, and memory entries are all rules (D44). Before every run Gremlet compiles, for the lead and for each subagent, exactly the rules addressed to it (D45).

| ID | Requirement | Pri |
| - | - | - |
| CTX-1 | The unit of context is a rule. Every instruction, skill, and memory entry is a rule with three attributes: an owner, an addressee, and a load mode. | P0 |
| CTX-2 | Owner: organization, project, team, or member. The owner decides who may edit the rule: organization rules by owners and admins; project rules by whoever may change the project (for rules in a repository, whoever may merge to it); team rules by the team's responsible member and admins; member rules by that member. A member's rules apply to the runs for which that member is the responsible member. | P0 |
| CTX-3 | Disciplines: every team and every subagent carries one or more discipline tags (for example engineering, management, qa, writing, research, design, operations). An organization starts with a default set and can add its own. A subagent without tags of its own has its team's. | P0 |
| CTX-4 | Addressee: a selector that decides who gets a rule and when. Its dimensions are discipline tags, specific teams, roster roles, issue labels (an issue type is a label), and file paths as globs. Any value within a dimension matches; every dimension that is set must match; a dimension that is not set matches everything. A rule with file paths applies in trigger mode only. | P0 (disciplines, teams, roles, labels), P1 (paths) |
| CTX-5 | Load mode: **always** (short text in the system text of every run), **index** (the agent sees a one-line description and loads the full text when it becomes relevant, the way skills work), or **trigger** (the text is delivered when the agent picks up an issue with a matching label, or touches files that match the rule's paths). | P0 (always, index, trigger on labels), P1 (trigger on paths) |
| CTX-6 | Refinement: rules apply from the broadest owner to the narrowest: organization, project, team, member. A narrower owner adds rules, and within its own scope can replace or switch off a broader rule with the same key. | P0 |
| CTX-7 | Locks: an organization or a project can lock a rule. No narrower owner can replace or switch off a locked rule, and the editor says which lock prevents it (D47). | P1 |
| CTX-8 | Compilation: before every run Gremlet compiles the context of the lead and, separately, of each subagent of the roster from the rules whose selectors match, and hands the adapter a finished bundle. The adapter delivers each load mode through the harness's native mechanism where one exists and through the Gremlet toolset where none does. The run records the bundle it used (D45). | P0 |
| CTX-9 | Repository instruction files (AGENTS.md, CLAUDE.md, and the other files a harness reads by itself) are treated as one project rule addressed to engineering; a project can address it differently. A team outside its addressee does not see it: its workspace in that project is not a checkout of the repository. It works through the tracker and Drive and reads code on demand, read-only, through the toolset (D46). | P0 |
| CTX-10 | Addressed project rules in a repository live in `.gremlet/rules/*.md`, with the selector and the load mode in front matter, versioned in git and changed by pull request. Gremlet reads them from the default branch, never from the branch an agent is working on. A project without a repository keeps its rules on the platform (D46). | P0 |
| CTX-11 | Memory exists at three levels only: organization, project, and team. A subagent has no memory: it gets from the team's memory what the lead passes in its brief. Memory entries are rules loaded by index, never dumped whole into the context (D48). | P0 (team), P1 (organization, project) |
| CTX-12 | Team memory, minimal: the lead lists, reads, writes, and deletes its team's memory entries through the toolset, without a person's approval. An entry has a key, a one-line description, and a body. People can read, edit, delete, and restore every entry from the team page (D48). | P0 |
| CTX-13 | Agents propose, people approve: an agent may propose a new or changed rule or skill (on the platform through the toolset, in a repository by pull request). The change takes effect only when a person approves it, like every change that widens an agent's own powers. Memory is the one exception (CTX-12) (D49). | P0 |
| CTX-14 | Storage: every rule, skill, and memory entry is stored on the platform and versioned, and one rule can be rolled back to any earlier version. The compiled bundle is materialized on the worker for each run, outside the repository, so context travels with a team to another worker and survives a change of harness (D50). | P0 (versions, rollback of one rule), P1 (diffs, bulk rollback) |
| CTX-15 | Skills: a skill is a rule in index mode with attached files and scripts, delivered as the harness's native skill where it has one. Skills can be imported from a repository and from Agent Plugins (PLG-6, AGT-12). | P1 |
| CTX-16 | Effective context: for any team and any subagent, a view of the compiled context that lists every rule that applies with its owner, source, version, selector, and load mode and how the team's harness delivers it, and every rule that does not apply with the reason. For any run, the bundle it used. The same view is an operation in the toolset and the API (D51). The view shows a context budget meter and marks every rule that was truncated. The composer lists skills with their source and the precedence between them. | P0 |
| CTX-17 | The interface states per harness which load modes it delivers natively and which through the toolset, and what that changes (for example, that a rule triggered by a file path can arrive one step after the agent touched the file), the way D39 does for tool limits. | P0 |

### 8.20 Plugins (Agent Plugins)

Gremlet is a conforming client of the Agent Plugins specification v1.0.0 (D56): a plugin is a directory with a required manifest and two optional kinds of component, Agent Skills and MCP servers. The specification leaves distribution, installation, permissions, and the interface to each client; these requirements decide them. Every requirement in this section has the same priority so that moving the whole feature to another milestone is a change of the priority cells only. The context compiler (section 8.19) and the connection model (AGT-13) built in M0 and M1 must be able to take plugin components without redesign.

| ID | Requirement | Pri |
| - | - | - |
| PLG-1 | Sources: a plugin is installed from a git repository, pinned to a commit, or from an uploaded archive. The platform stores the pinned package; a worker never fetches a plugin on its own. A browsable index is INT-4 and later. | P1 |
| PLG-2 | Scope and authority: a plugin is installed for the organization, a project, or a team, by whoever may edit rules at that level (CTX-2). An agent may propose an installation or an update; it takes effect only when a person approves it (CTX-13). | P1 |
| PLG-3 | Conformance: loading follows the specification. A fatal manifest violation, or an Agent Plugins version Gremlet does not recognize, rejects the plugin and nothing in it is discovered or run; an unknown manifest field is reported and ignored; no schema is fetched while loading; component types and extension namespaces Gremlet does not support are ignored. Other failures stay as narrow as the specification sets them: an invalid MCP configuration disables only the plugin's servers, an invalid skill or server entry is skipped alone, and a path that leaves the plugin directory invalidates only what uses it (the whole plugin only when it is the manifest). The result lists what was ignored and why, on the review screen (PLG-7) and on the installed plugin. | P1 |
| PLG-4 | Components become Gremlet objects: each skill is a rule in index mode (CTX-15) owned by the installing scope, with a selector chosen at installation (CTX-4); each MCP server is a connection (AGT-13) available to the teams in scope, with any credential it needs bound at installation to a secret (SEC-1) or to the connection's own sign-in, because the specification gives a plugin no way to declare credentials and forbids secrets in its configuration, and its health shown like any other connection. | P1 |
| PLG-5 | Delivery: the adapter delivers skills and servers through each harness's native mechanism where one exists and through the Gremlet toolset where none does (CTX-8), to the lead and to the subagents the team's roster allows. The interface states per harness which way it is delivered (CTX-17). | P1 |
| PLG-6 | Skills that carry files and scripts keep them; the compiled bundle for a run materializes them on the worker outside the repository (CTX-14). | P1 |
| PLG-7 | Review before trust: before installing or updating, a person sees what the plugin adds: its skills, its MCP servers and the commands they start, the environment variables and headers they set, the credentials the installer has to bind, and the remote endpoints they reach. An update that adds a server, an environment variable or header, a credential binding, or an endpoint waits for a person. | P1 |
| PLG-8 | Versions are pinned and an installed plugin can be rolled back to its previous version. A plugin can be switched off for a single team without removing it, and removed for its whole scope. | P1 |
| PLG-9 | Visibility: the effective-context view (CTX-16) names the plugin as the source of a rule or a connection, with its pinned version. | P1 |
| PLG-10 | Safety statement: a plugin's stdio servers and skill scripts run on workers with the team's workspace permissions, so the statement of D34 applies, and the review screen says so in those words for personal workers and for container workers. | P1 |
| PLG-11 | A Gremlet extension namespace (a reverse-domain identifier) is reserved for later Gremlet-specific components. Its contents are not defined yet. Other clients ignore it, as the specification requires of every namespace they do not implement, so what it adds works only in Gremlet. | P2 |


## 9. Release plan

The owner chose to ship both halves of the product together, accepting a later MVP. M1 is therefore a thin vertical slice through every layer, not a complete version of any one.

| Milestone | Theme | Exit criteria |
| - | - | - |
| **M0. Foundations** | Decisions and skeleton | Architecture document and ADRs approved; Rust workspace and TypeScript clients in one monorepo; CI and release pipeline; design system; OpenAPI skeleton; adapter contract defined. A spike proves the three riskiest things on Claude Code, Codex CLI, and oh-my-pi: driving and resuming a session, giving it a subagent roster and the Gremlet toolset, and restoring a session on another machine. |
| **M1. MVP: Gremlet builds Gremlet** | One slice through everything | The demo scenario is fixed: teams of agents develop Gremlet itself, directed by several people. They install the platform with one command and pair laptops (worktree) through the desktop app on macOS or the CLI, and a server (containers) with the CLI. Each person signs the worker on their own computer in, one login per harness, and an owner or admin signs the shared server in or sets the organization's API key for each harness (D67); whoever signs a login in acknowledges the provider's terms, and on the oh-my-pi team a subscription login is at the signer's own risk, behind the warning and acknowledgement of D28. They instantiate a template in the Gremlet project: a management team on Claude Code with the staffing grant over a standing development team on oh-my-pi. They edit the rosters and give the management team issues about the repository and about non-code work. When two issues can run at once, the management team hires a second development team on Codex CLI, a child template its own template lists, within its maximum, and dismisses it when its work is done. Each team gets the context addressed to it: the development teams work in checkouts and read the repository's instruction files; the management team works through the tracker without a checkout, never receives those files, and reads code on demand; each team keeps its own memory, and people can read and correct it and see any team's or subagent's effective context. The teams work through the issue tracker: the management team breaks work down and creates issues for the development team, whose lead runs them with its subagents and submits deliverables: GitHub pull requests, documents as code, documents in Drive. People chat directly with either team, watch runs live, steer them mid-run, comment, approve, and pause from the web app and from the PWA on the phone with push. A project is added and a team is hired through the Gremlet toolset from an external MCP client. A team is moved from a laptop to the server, once the server has a credential for the team's harness, and continues its open issues with their sessions, or, where a harness cannot resume a moved session, in a new session seeded from the transcript that the interface marks as such (D30, D32). A limit on a worker's login makes the runs that need it wait and start again by themselves after the reset (D67). Budgets stop a runaway team. Everything keeps running with no client connected. All P0 requirements. |
| **M2. Orchestration depth** | More autonomy, more capacity | More adapters; team groups; subagent activity in the live view; the full toolset; the org chart; team Drive and digest; review and merge triggers; routines; skills, rule locks, rules triggered by file paths, and organization and project memory; the generic ACP adapter; MCP connections and permission mapping; goals; hiring flow and templates; role templates; scheduler and autoscaling providers; workspace checkpoints and moving threads; more harness adapters; browser automation; digest. |
| **M3. v1.0: native clients and operations** | Stores, desktop, production | React Native apps in the stores, signed and auto-updating desktop builds for macOS, Windows, and Linux, the terminal UI, several organizations per instance, usage dashboard, audit log, Helm chart, backup and restore, adapter SDK, Google Docs and Notion connections, documentation site. All P1 requirements. |
| **M4. Scale, ecosystem, hosting** | Enterprise and service | SSO, review agent, chat and tracker integrations, plugin index, more git hosts, microVM isolation, built-in agent loop, and what a hosted Gremlet service needs (metering, tenant limits). P2 requirements by demand. |

Gremlet is developed with agents from day one. Until M1 the work runs on an existing agent platform; from M1 on, Gremlet's own development moves onto Gremlet, and each later milestone is built there.

## 10. Non-functional requirements

| Area | Requirement |
| - | - |
| **Security** | Workers authenticate with revocable per-worker credentials over TLS. Agent workspaces cannot reach platform internals or other workspaces' files. Secrets are encrypted at rest with a key the operator controls. A documented threat model covers prompt injection, malicious repositories, and compromised workers. |
| **Isolation** | On shared workers the default is container isolation with no access to the host's home directory, Docker socket, or other workspaces. Worktree-only isolation is limited to personal workers. |
| **Reliability** | The platform survives a restart without losing a run: in-flight runs resume or are retried from the last committed step. Worker disconnects never corrupt issue state. |
| **Performance** | Agent output visible to clients within 500 ms of the harness emitting it. The issue list loads in under 300 ms at 10,000 issues. A new workspace from a cached image is ready in under 20 seconds. |
| **Scale targets (v1.0)** | One instance: 200 connected workers, 1,000 concurrent runs, 100 members. A single 4 CPU / 8 GB host: 5 workers and 50 concurrent runs. |
| **Footprint** | The minimal install runs on 2 CPU and 4 GB RAM. The worker idles under 100 MB of memory. |
| **Technology** | Platform and worker in Rust; web, mobile, and desktop UI in TypeScript. The UI is built on shadcn/ui (React, Tailwind CSS), with its components copied into the repository (D40). Details and ADRs in the architecture document. |
| **Portability** | Platform on Linux x64 and arm64 (and macOS for evaluation). Postgres as the only required stateful dependency; object storage on local disk or any S3-compatible store. |
| **Compatibility** | Worker and platform tolerate one minor version of skew. The public API is versioned and keeps backward compatibility within a major version. |
| **Privacy** | No telemetry by default. Any telemetry is opt-in, documented, and anonymous. |
| **Accessibility** | Web and mobile clients meet WCAG 2.1 AA for core flows. |
| **Localization** | English only in v1; all strings externalized so translations can follow. |
| **Documentation** | Install guide, operator guide, user guide, API reference, and adapter SDK guide ship with v1.0 and are versioned with the code. |
| **Quality** | Every change passes CI (lint, type check, unit, integration). End-to-end tests cover the M1 flow against a real worker. |
| **Open source** | Public repository, public roadmap, contribution guide, code of conduct, signed releases, reproducible builds where practical. |

## 11. Success metrics

- **Time to first deliverable:** a new user goes from the install command to an agent-submitted deliverable in under 30 minutes (median, measured in onboarding tests).
- **Unattended completion rate:** share of issues that reach a submitted deliverable without a person's message after assignment.
- **Fleet utilization:** concurrent runs per person; target 20+ for one active person by M2.
- **Interruptions per completed task:** number of "needs you" events per approved deliverable; lower is better.
- **Mobile share of decisions:** share of approvals and answers given from the phone after M2.
- **Community:** stars, external contributors, third-party adapters and plugins after the public launch.

## 12. Risks

| Risk | Impact | Mitigation |
| - | - | - |
| Scope: both products in the MVP | The MVP ships late or shallow everywhere | Accepted by the owner. M1 is one vertical slice with a fixed demo scenario; anything the scenario does not need moves to M2. M0 ends with a spike that proves the riskiest part, driving the harnesses. |
| Dependence on third-party agent CLIs | A CLI update breaks sessions, output parsing, or tool injection | A strict adapter contract with a test suite per harness; pinned and tested harness versions; three harnesses supported from M1 so no single vendor blocks the product. |
| Sessions and subagents are harness-specific | A session saved on one machine does not restore on another; a roster means different things in different harnesses | The adapter contract includes session export and import and a common roster schema (name, description, instructions, model, tools). Workspaces are mounted at the same path on every worker. Proven in the M0 spike before anything is built on it. |
| A team with management tools misuses them | An agent hires teams, spends budget, or widens access on its own | Approval by default for hiring, spending, deleting, and permission changes; a team can never raise its own permissions or budget; everything is audited (MCP-4, MCP-5). |
| Subscription use and provider terms | A provider restricts automated or multi-agent use of a consumer subscription; accounts get limited | Claude Code and Codex CLI are their providers' official CLIs and are used with the official login, signed in by a person on the worker. oh-my-pi is not any provider's official client: its subscription logins are allowed at the member's own risk, after a warning that names the risk per provider and an explicit acknowledgement recorded in the audit log (D28). Gremlet never extracts, stores, or relays subscription tokens. Whoever signs a worker in sees each provider's terms and acknowledges them, and API keys, which work through the same adapters, are recommended for heavy unattended use and for shared workers (D33, D67). A run waiting on a limited subscription login is not moved to another subscription login of the same provider (D31, D67). Terms are reviewed per harness and the documentation states what each allows. |
| Subscription limits cap throughput | A company of agents exhausts a plan's limits within hours | Limit awareness (AGT-10), budgets per team, queueing, and spreading work across the workers, their logins, and the organization's API keys. |
| One login serves a shared worker (D67) | On a shared worker one subscription login serves several people's work, and the provider may restrict that account; the agent of any member's team on that worker can technically read that login; usage is still attributed per run, team, and member, but one account pays | Accepted by the owner (D67). The notice on a shared worker says so and recommends an API key there; a personal worker's login serves only its owner's runs (AGT-17). |
| Context differs by harness, and repositories carry instructions | A rule loads late or not at all on one harness; a repository's own files instruct a team they were not meant for, or instruct an agent against its owner | The compiler decides what each agent gets and the effective-context view shows it (CTX-16); each load mode has a fallback through the Gremlet toolset, and the interface says where a harness only has the fallback (CTX-17). A team outside the native files' addressee gets no checkout (CTX-9). Repository rules are read only from the default branch, so they change by a reviewed merge (CTX-10), and agents change rules only with a person's approval (CTX-13). |
| Very large repositories from the first release (D61) | Read-only access cannot be enforced the same way on every harness and platform; a huge tree makes checkouts, checkpoints, and moves slow | Spike tests S12 and S13 (architecture section 17.1) per harness, in a container on Linux and without one on macOS, before M1 builds on them. They passed on all three harnesses on 2026-12-01: a read-only bind in the container, and an OS sandbox around the harness on macOS, refuse every write into the tree as a tool error, so readers share copies there too; the overlay under rootless Docker and Podman is still unverified. A private copy where a reader cannot be confined; parking, sparse paths, blobless fetch, and fetching before a move (WRK-22 to WRK-27). |
| Running agent CLIs with broad permissions on user machines | A compromised workspace, leaked secret, or damaging external action | Container isolation by default on shared workers, scoped credentials, approval by default for external actions, a threat model before M1 ships. |
| Non-code work has no natural "CI" | Agents submit poor deliverables and nobody notices | Review gates, manager agents as first reviewers, deliverables as explicit objects with approve and request-changes. |
| Push notifications for native apps on self-hosted instances | Store apps cannot receive push without a central relay | Not a problem for the PWA: web push works from a self-hosted instance. The relay is decided and built after the MVP (D27). |
| GitHub App per instance is hard to set up | Onboarding drop-off | App manifest flow that creates the App in a few clicks; plain git remote works with no setup. |
| Reference products move fast | Chasing parity forever | We follow the concepts, not the feature list. This document, not the references, is the source of truth. |

## 13. Decisions and open questions

### 13.1 Decisions made by the owner (2026-11-30)

| # | Decision |
| - | - |
| D1 | The primary user runs a "company of agents" that does more than code: content, research, operations, and engineering. |
| D2 | The engineering workspace and the agent company are built together in one model. A later MVP is accepted. |
| D3 | The agent's brain is an existing agent CLI (Claude Code, Codex CLI, and others) on the operator's subscriptions. Gremlet builds no agent loop of its own in v1. |
| D4 | Workers run on personal computers (git worktree), on own servers and VPSs (containers), and on autoscaled cloud or Kubernetes capacity. |
| D5 | Mobile: PWA with push first, then React Native (Expo) apps in the stores. |
| D6 | Permissive license with a paid hosted service planned later. The license is MIT (D26). |
| D7 | Git hosts for v1.0: GitHub as the integrated host, plus any plain git remote. |
| D8 | Technology: Rust for the platform and the worker, TypeScript for clients. |
| D9 | The MVP demo scenario: a team of agents develops Gremlet itself. |
| D10 | Default autonomy: agents are free inside the workspace; approval is required only for external-facing and irreversible actions. |
| D11 | Accounts: every member uses their own subscriptions; a member can hold several across providers, with work routed by limits; API keys are the fallback when a subscription limit is reached. Narrowed by D67: a member's own subscriptions hold through their personal workers, whose logins serve only their runs; there are no member-owned accounts, routing between them, or member API keys for harnesses. |
| D12 | The MVP is multi-user: several people with roles and shared projects. |
| D13 | The brand metaphor is gremlins: the mascot and the face of the agent (section 7.1). |
| D14 | No channels beyond the app and the PWA in the first versions. |
| D15 | Non-code deliverables live in all three places: the built-in Drive with previews and comments, external services through connections (Google Docs, Notion), and git repositories (documents as code). |
| D16 | The product is shaped like a task manager for a company of agents: teams, team leads, issues, and runs are the working concepts. There is no thread concept and no separate lead-of-leads object; the issue is the unit of work and its conversation, and a team lead plays the manager's part. |
| D17 | A role is a team: a main agent (the team lead, an orchestrator) and subagents. The available subagents are configured per team. Teams can run on different harnesses, for example a management team (CEO, CTO, COO) on Claude Code and a development team (engineering manager, developer, QA) on oh-my-pi. Teams interact through the issue tracker. |
| D18 | Gremlet has an MCP toolset for working with and configuring Gremlet itself: adding projects, hiring teams, and so on. |
| D19 | Sessions are stored on the platform so they can be restored easily when a team migrates from machine to machine. |
| D20 | A person has a direct chat with any team and can steer a team while it is working on an issue. |
| D21 | For every issue, the full session of the agents that work on it can be viewed. |
| D22 | Only one team can work on an issue, and a team works on one issue at a time. |
| D23 | The MVP supports Claude Code, Codex, and oh-my-pi. |
| D24 | A chat with a team is, in most cases, work on an issue. The chat is therefore the issue's own conversation, not a separate channel. |
| D25 | After a team has created an issue for another team or answered in the comments, it is free to take its next issue. A waiting issue does not hold the team. |
| D26 | The license is MIT. |
| D27 | The push relay for native apps comes after the MVP. |
| D28 | Subscription logins on oh-my-pi: an oh-my-pi team may use any subscription login oh-my-pi offers, at the member's own risk. oh-my-pi is not the provider's official client, and the provider may restrict or ban the account. Gremlet shows a clear warning that names this risk per provider and requires the member's explicit acknowledgement before the first use, recorded in the audit log. Gremlet itself never extracts, stores, or relays subscription tokens. Under D67 the risk and the acknowledgement are the signer's, once per worker login. |
| D29 | The responsible member's accounts pay for a run (changed by D67: the worker's credential pays, and usage is attributed to the responsible member). Responsibility for an issue changes only by an explicit takeover or handover; a comment from another member does not change it. |
| D30 | A subscription login exists only on a worker where its member signed in. Members sign in on each long-lived worker; ephemeral (autoscaled) workers use API keys; moving an issue or a team asks for a sign-in on the target first. Superseded in part by D67: a login belongs to a worker, not to a member, so a member no longer signs in on each worker their work uses; ephemeral workers use the organization's API keys; a move needs a credential for the team's harness on the target. |
| D31 | Routing between several subscription accounts of the same provider is built, is off by default, and is turned on by the member per provider. Under D67 there are no member accounts and no switch; the default holds: a run that waited on a limited subscription login is not moved to another subscription login of the same provider. |
| D32 | Where a harness cannot resume a moved session, a new session seeded from the transcript is an acceptable way to continue, and the interface says when it was used. |
| D33 | Subscriptions are supported for Claude Code and Codex CLI. Gremlet shows each provider's terms, requires the member's acknowledgement when they add a subscription account, and recommends API keys for heavy unattended use. Under D67 whoever signs a worker in acknowledges, once per worker login, and the notice on a shared worker recommends an API key. |
| D34 | On a member's own computer (a personal worker) an agent is not confined to its workspace; Gremlet states this when the computer is paired. Every other worker runs agents in containers. |
| D35 | A worker connects outbound only: one long-lived connection for all messages, plus additional outbound HTTPS requests to the same address for bulk data. No inbound ports in any case. |
| D36 | Signing a harness in from a client uses a terminal restricted to the harness's sign-in command, which ships in M1. The general live terminal into a workspace stays P1. |
| D37 | The "try it" mode is one container with Postgres bundled in the image, not a second, embedded database engine. |
| D38 | Accepted for M1: on Codex CLI the brief a lead gives a subagent is not readable. The interface shows this plainly. |
| D39 | Accepted for M1: per-subagent tool limits are enforced only in part on Codex CLI and oh-my-pi. The interface shows plainly which limits a team's harness enforces. |
| D40 | The UI is built on shadcn/ui (https://ui.shadcn.com/): it is the component foundation of the web app and the PWA, and the desktop app reuses the web UI. The React Native apps cannot use it directly and keep the same look through shared design tokens. |
| D41 | The M0 spike tests oh-my-pi's Anthropic and Google subscription logins on the owner's main account. The owner signs in themselves and accepts the risk that the provider restricts or bans that account; the spike never handles the credentials. |
| D42 | Subscription logins through a client that is not the provider's official one are allowed by default, and an organization admin can forbid them for the organization (GOV-11). |
| D43 | shadcn/ui is used on Base UI primitives, its default; Radix is the recorded alternative. The owner left this choice to the architecture. |
| D44 | Context is not a stack of instruction files per level. The unit is a rule, and every rule has an owner (organization, project, team, or member; it decides who may edit), an addressee (a selector over the discipline tags of teams and subagents, specific teams and roster roles, issue types or labels, and file paths), and a load mode (always, index, or trigger). The same three attributes apply to instructions, skills, and memory entries. Teams and subagents carry discipline tags. An agent is a team; the subagents are its internal roster. |
| D45 | Before every run Gremlet compiles the context for the lead and for each subagent from the rules whose selectors match, and hands the adapter a finished bundle. |
| D46 | A repository's native instruction files (AGENTS.md, CLAUDE.md) are treated by default as one rule addressed to engineering; a project can change that. Addressed project rules live in the repository as `.gremlet/rules/*.md` with the selector in front matter, versioned in git and changed by pull request. A team outside the addressee does not see the native file; the most reliable way is that such a team's workspace is not a checkout of the repository at all: it works through the tracker and reads code on demand, read-only. |
| D47 | A narrower owner refines a broader one but cannot override a rule the broader level has locked. |
| D48 | Memory exists at three levels only: organization, project, and team. There is no subagent memory: a subagent gets from the team's memory what the lead passes in its brief. Team memory is in the MVP, in a minimal form. A team writes its own memory without a person's approval. People can read, edit, and delete memory entries. Memory is loaded by index, not dumped whole. |
| D49 | An agent may propose changes to rules and skills, but they take effect only with a person's approval, like everything that widens its own powers. |
| D50 | Rules, skills, and memory are stored on the platform, versioned with rollback, and materialized on the worker for each run, so they travel with a team and survive a change of harness. |
| D51 | An effective-context view shows, for any team and any subagent, the compiled context with the source and selector of every rule, and which rules did not match and why. |
| D52 | Besides oh-my-pi, Codex CLI, and Claude Code, Gremlet supports any harness that speaks the Agent Client Protocol (ACP) through a generic adapter, with the capabilities ACP gives. |
| D53 | Railway is a supported deployment target for the platform: the repository has a Dockerfile in its root, and the platform runs on a container host that provides the port and the database address (INS-12). |
| D54 | The worker's client must be as good as the web client: it repeats the whole functionality of the web. The worker ships in two variants: a GUI on Tauri (the desktop app) and a CLI. |
| D55 | The owner adopted the 25 proposals of the interface review (2026-11-30) at their proposed priorities; they are written into these requirements: RUN-2, RUN-5, RUN-15, ISS-1, ISS-2, ISS-3, ISS-6, ISS-8, ISS-9, ISS-10, ISS-14, CLI-3, WRK-3, WRK-12, WRK-13, WRK-20, AGT-6, AGT-10, AGT-13, GIT-4, AUT-1, AUT-2, TEAM-12, SEC-1, DRV-1, CTX-16, NTF-1, API-3, API-4, API-5, MCP-1, GOV-12, NCW-10. |
| D56 | Gremlet is a conforming client of the Agent Plugins open specification, version 1.0.0 (https://agent-plugins.org/specification). It replaces any plugin format of its own (INT-4). Distribution, installation, permissions, and the interface are Gremlet's to decide and are written in section 8.20, as P1 after the MVP; the context compiler and the connection model built earlier must fit it. |
| D57 | "Roughly the same set of tools must be available to our teams in the product." A team gets roughly the same set of tools as a capable general-purpose agent environment gives an orchestrating agent: talking to people, delegating, issues, pull requests and CI, the machine it works on, context, automation, and the outside world, translated into Gremlet's model and written as capability groups in section 8.18. Capabilities that depend on what Gremlet decided not to have (hosted cloud machines, chat channels) are not added. The priority of each group follows the rule stated in section 8.18; the calls the author was unsure of are listed in section 13.2 and decided in D62. |
| D58 | "A team cannot work without a project", and of three options, "the second option plus team templates" (2026-12-01). The model is organization, project, team, issue: a project is a container and its teams live inside it. A team belongs to exactly one project and is hired into it; an issue's project is its team's project; team templates (ORG-1, ORG-2, TEAM-18) are how the same team appears in several projects. The rows this changes say so; section 8.6 lists what it leaves unchanged; the points it opened are decided in D62. |
| D59 | "I want management to be able to hire any number of teams, within a limit, to execute tasks, or to work with the teams that are available" (2026-12-01). Teams inside projects (D58) stands. And: "I think we need hierarchical templates, to build complex organizations." The teams form a tree, the org chart, in which every team has one project (D58) and at most one parent; a template is a tree of team templates with a count range per child, composed by reference and versioned, and instantiating it creates the standing teams of its subtree, so a project template and an organization template are the same thing. Staffing is a grant scoped to a team's subtree: a managing team hires the child templates its template lists without asking, up to their maximums and a ceiling a person sets, raises an ask beyond them, prefers a free team to a new one, and may dismiss on-demand teams below it. The rows are TEAM-6, ORG-2, ORG-8 to ORG-12, with ORG-1, TEAM-3, TEAM-13, TEAM-18, GOV-1, GOV-3, MCP-5, and MCP-7; the points it opened are decided in D62. |
| D60 | The owner accepted twenty proposals that harden hiring, templates, and the everyday running of teams, at their proposed priorities (2026-12-01; in his words, "Давай сделаем", "let's do it"). v1.4 writes the six on hiring and templates: a hiring policy set by people (ORG-13), budgets carved along the tree (ORG-14), hires as requests with a full preview (ORG-15), an import preview with no silent defaults (ORG-16), and one rule for a managing team's authority over its subtree (TEAM-19). The other fourteen are written in v1.5: guards on wakes and retries, a detector for stuck delegation, a way for a person to end any stuck run, accounting that never blocks a resume, an effective-permissions view, approvals bound to a tool call's arguments, a plain statement when nothing will run, an org chart that scales, installer checks and updates that drain running work, a written rule for the inbox, documents with named slots on an issue, a capability map, pricing provenance with fair ordering of old issues, and a channel for teams' notes on their tools. |
| D61 | The owner plans to use Gremlet with very large repositories, where several working copies on one machine are hard, so the workspace needs flexible settings; and a team should be read-only or read-write at hire, so that several teams can use one copy (2026-12-01). A project sets a workspace policy that a worker or a team can override: the mode (a worktree per issue, a clone per issue in a container, one shared checkout per project on a worker, or a member's existing checkout), the fetch shape and sparse paths, and limits on workspaces and disk, with waiting issues parked at a limit. Repository access (write, read, none) is a team attribute; readers share read-only copies at a pinned revision and writers have exclusive use of the copy they write. The owner then decided that large repositories are in the first release ("Давай сделаем большие репозитории с первого раза", "let's do large repositories from the first release"): the shared checkout, the existing checkout, read access with reader copies, and fetching before a move are P0. The rows are WRK-22 to WRK-27 and TEAM-20, with WRK-6, WRK-7, WRK-12, RUN-7, TEAM-1, and GIT-2; the points it opened are decided in D62. |
| D62 | "Теперь делаем все" ("now we do everything", 2026-12-01): the owner accepted every open call in section 13.2 at the author's recommendation. The toolset calls stand as section 8.18 writes them. On teams inside projects: a team can file issues to teams in other projects; teams are not moved between projects; a hire from a template is a copy without propagation; and only a person moves an issue between projects, with a new key and the old one kept, while a team assigns within the issue's project (ISS-4). On staffing: the managing team holds the hiring mode, automatic within limits by default, and a project can refuse hires; a managing team staffs within its project's budget unless a person sets a subtree ceiling; idle teams hired on demand are dismissed after a day by default, and a person can keep one as standing; a managing team's authority crosses projects; the read-only org chart view is P0. On workspaces: every remaining entry stands as WRK-22 to WRK-27 and TEAM-20 write it. |
| D63 | v1.5 writes the fourteen proposals of D60 that v1.4 left for later, at the priorities the owner accepted (2026-12-01), in Gremlet's own terms and only where v1.4 or the built code did not already cover them. Five are P0 and keep work from getting stuck or spending unseen: guards on wakes and retries, with a hold when runs stop making progress and no unbounded input on a command line (RUN-16, AGT-1); a stuck cause shown up the chain of delegated issues (TEAM-21); an action that ends any stuck run without the worker (RUN-17); accounting that never blocks a resume (AGT-19); and a plain statement with one action when an assigned team cannot run (ISS-15). Seven are P1: an effective-permissions view (GOV-13); approvals bound to the exact call, with tools new to a connection off until a person turns them on (GOV-14); an org chart that scales (TEAM-22); installer and doctor checks, updates that drain, and sign-in from the CLI approved in the browser (INS-13, WRK-28, CMD-4); one written rule for what is a member's, behind the inbox and its badge (NTF-4); documents in named slots with revisions on an issue (ISS-16); and a capability map with stable ids (MCP-13). Two are P2: pricing provenance on usage and fair ordering of a team's queue (AGT-20, TEAM-23), and teams' notes on their tools (MCP-14). |
| D64 | "Давай сделаем много разных тем" ("let's make many different themes", 2026-12-01). Instead of one visual direction, the interface has many built-in themes that a person switches between, each with a light and a dark mode. A theme is a set of values for the design tokens and nothing else: colours for light and for dark, the corner radius, the font stacks, and the case of section labels. It never changes layout, components, or words, and the build fails a built-in theme that misses its contrast. The three visual directions proposed earlier became three of the built-in themes. Soot is the default theme; the owner confirmed it on 2026-12-01 ("Soot по-умолчанию", "Soot by default"). Whether the choice follows a person to their other devices, and whether members can make their own themes, are written as defaults in section 13.2. The row is CLI-3. |
| D65 | "Давай сделаем" ("let's do it", 2026-12-01), accepting the six decisions of the M1 specification (docs/m1-specification.md, section 8) at their recommendations. Sign-in with GitHub (IAM-1), the goal field of an issue (ISS-1, which follows goals in ORG-5), and the board view and saved views (ISS-2) move from P0 to P1, because the M1 demo does not use them. M1 is built by four Rust threads and two TypeScript threads on the owner's Mac, and a second build machine is considered after two weeks at the real pace. The nightly tests on real harnesses use API keys as CI secrets with a monthly spending cap, and subscription paths are checked by hand on the owner's Mac. The owner provides a Linux server with Docker and a public domain with TLS for the demo, and the GitHub App is registered during the demo's setup. A second account of the owner stands in for the second person during development, and a real second person joins the rehearsal. Rehearsals run on a private copy of the repository, and the final rehearsal day on the real one. |
| D66 | "Давай после м1" ("let's do it after M1", 2026-12-01). Organization-owned API keys shared with teams by rule are built after M1: the clause leaves AGT-17 and becomes its own row, AGT-21, at P1. M1 keeps the rest of AGT-17: a run uses only its responsible member's own accounts, subscriptions first and that member's own API keys as the fallback. No M1 story uses an organization key, and adding one later is an additive change to the account table and the scheduler's candidate query. Amended by D67: the organization's single API key per harness is in M1 (AGT-4); sharing keys with teams by rule stays after M1 (AGT-21). |
| D67 | "Мне кажется перемудрено – вход на каждом воркере в разные аккаунты в зависимости от юзера, мне кажется что на воркере должно быть по 1 аккаунту на харнесс" ("I think it is overcomplicated, signing in on every worker into different accounts depending on the user; I think a worker should have one account per harness"), and, on the model restated to him with its defaults and costs, "Да, делай" ("yes, do it"), 2026-12-01. A harness account belongs to a worker: each worker has at most one subscription login per harness, in one account home on that worker, never copied, synced, or moved. The organization has one API key per harness (per provider where a harness has several), stored encrypted on the platform; a worker without a login for a harness uses it, and it is the only way an ephemeral worker runs anything, with no rules about which teams may use it. A run on a worker uses that worker's login when it is signed in and not limited, otherwise the organization's key when one is set, otherwise it is not placed there; the responsible member no longer selects an account. A limited login makes the runs that need it wait as `account_limited` and start again by themselves, or go to another eligible worker; the organization's key is not an automatic fallback for a limited login. A personal worker's logins are managed by its owner, a shared worker's and the organization's keys by an owner or admin. Whoever signs in acknowledges the provider's notice once per worker login; on a shared worker the notice also says that every member's teams running there use the login, that the provider treats a subscription as one person's, and that an API key is recommended; subscription logins on shared workers are allowed at the signer's risk. Member-owned harness accounts, member API keys for harnesses, account order, the fallback flag, per-provider routing rules, and the lists of who still needs to sign in are removed; member-scoped secrets (SEC-1) stay. A personal worker takes only its owner's runs, which replaces the rule that a run never uses another member's account (AGT-17). The owner accepted the costs: one login serves several people's work on a shared worker and the provider may restrict it, any team's agent on that worker can technically read the login, and one account pays while usage stays attributed per run, team, and member (section 12). Supersedes D30 in part, narrows D11, amends D66; rows AGT-4, AGT-6, AGT-10, AGT-17, AGT-21, WRK-5, WRK-12, WRK-18, ISS-15, TEAM-8, TEAM-10, ORG-12, and GOV-11. |
| D68 | "Да, я имел в виду inbox и mentions других команд" ("yes, I meant an inbox and mentions of other teams", 2026-12-01), answering the Captain's account of what the documents describe: teams that work through issues are described and built, while messages between subagents, direct messages between teams, and triage of the board are not. He accepted the two proposals at their recommended priorities. "Inbox" here is a project's intake of unassigned issues, not a person's notification inbox, so the documents call it intake. Project intake with routing rules is P0 in M1 (ISS-17, ISS-18): a project names an intake team and ordered routing rules, a ready issue without an assignee is routed at once by the first matching rule or to the intake team, the intake lead routes it on, a team can send a wrong issue back to intake, and the issue's history says how it was assigned. Asking another team by mention is P1, right after M1 (ISS-19): the mentioned team answers in a comment through a short run of its lead without taking the issue. Messages between subagents are not built: the lead coordinates its subagents, and shared state is the team's memory and the plan (section 3.2). TEAM-5 stays as it is: teams work with each other only through the issue tracker. |
| D69 | "Давай делать компакцию в m1" ("let's do compaction in M1", 2026-12-01), answering the Captain's question whether compaction goes into the PRD with a live check, into the PRD alone, or later, and accepting the five points proposed. A harness compacts its conversation when the context fills up, and the agent may then have lost standing instructions, the state of the work, or both, without anyone noticing; Gremlet wraps the harnesses, so it cannot prevent this, and it has to see it and repair what it can. Compaction is a first-class event with a count per run, and the adapter verifies the standing context by its hash after each compaction and delivers it again where it is gone (AGT-22). Working state lives in the issue's plan and in team memory (RUN-18). A team may set its harness's compaction threshold where the harness allows it (AGT-23). Gremlet itself never compacts (RUN-18). A live check on the three pinned harnesses, spike S14 (architecture 17.1), comes before the build and decides per harness how each point is met. |

### 13.2 Open questions

No open product questions remain. New ones are recorded here as they appear.

Defaults chosen by the author that the owner has not explicitly confirmed, and can change:

- A team hired by an agent needs a person's approval unless it holds the staffing grant and stays within its limits while its hiring mode is automatic (ORG-8).
- A team can never raise its own permissions or budget (MCP-5).
- An issue can be assigned to a member as well as to a team (ISS-1).
- External-facing and irreversible actions need approval by default (NCW-3).
- Priorities for the two worker variants (D54): the desktop app with its embedded worker is P0 on macOS for M1 as an unsigned development build; signing, auto-update, Windows, and Linux are P1 (DSK-1 to DSK-3). The CLI's client commands are P0, because they are generated from the operation registry, one command per operation, and include following and steering a run in the terminal (CMD-2, MCP-8). The terminal UI moves from P2 to P1 (CMD-3).
- The generic ACP adapter is P1: the three named harnesses stay the MVP's adapters (D23), and the adapter contract is designed in M0 so that ACP fits it (AGT-3).
- Priorities in section 8.19, decided by what the M1 demo cannot work without: rule locks (CTX-7), rules triggered by file paths (CTX-4, CTX-5), skills with files (CTX-15), organization and project memory (CTX-11), and diffs and bulk rollback (CTX-14) are P1; everything else in 8.19 is P0. Minimal team memory is P0 by the owner's decision (D48).
- An issue type is an issue label; Gremlet adds no separate type field (CTX-4).
- Within one selector dimension any value matches, and every dimension that is set must match (CTX-4). A subagent without discipline tags has its team's (CTX-3). The default disciplines are engineering, management, qa, writing, research, design, and operations.
- Who may edit a rule follows its owner as CTX-2 states, and a member's own rules apply to the runs for which that member is the responsible member.
- Rules in a repository are read from the default branch's latest commit, never from the branch an agent works on, so a rule changes only by a merged pull request (CTX-10). A project with a repository keeps its project rules there; editing them from the interface opens a pull request (P1).
- In M1 a team addressed by the native instruction files reads them through its harness's own discovery in its checkout, and a team outside the addressee gets a workspace that is not a checkout. Keeping the native files out of a checkout for a team or a subagent outside the addressee needs a switch per harness, which the M0 spike tests, and is P1 (CTX-9).
- Harnesses' own memory features (for example Claude Code's auto memory) are switched off where a switch exists, so Gremlet's memory is the only memory and it travels with the team (CTX-11).
- Organization and project memory (P1) is written by people, and by a team only when it holds a grant for it.
- The chosen theme is a per-member preference that syncs to the member's devices, and a device can override it (CLI-3, D64).
- Members cannot make their own themes in the first release; the theme format allows it later (CLI-3, D64).
- The default values in D63's rows: at most 12 runs an hour per issue and 60 per team (RUN-16); a hold after 5 consecutive runs without progress (RUN-16); retries from 30 seconds, doubling, up to 30 minutes, and at most 5 attempts (RUN-16); a pending tool approval expires after a day (GOV-14); one start in four goes to the longest-waiting issue (TEAM-23). Each is a setting, and only the defaults are the author's.
- An entry a team writes to its memory is index-only: only a person can make a memory entry load always. A team holds at most 200 entries of at most 8 KB each.
- Team memory is not exported with a team template (ORG-2); rules the team owns are.

Calls the owner decided, one line each as decided: entry 28 in his own words (D61), and every other entry at the author's recommendation (D62):

The toolset (D57):

1. For the M1 demo, P0 instead of later: CI results wake the team and a failed job's log is readable; another issue's session is readable (GIT-3, MCP-9, MCP-1).
2. Desktop control and screen recording at P1 instead of P2 (WRK-15).
3. Comment replies, edits, and inline HTML visuals in a sandboxed frame at P1 (ISS-3).
4. No built-in services: Gremlet's own web fetch where a harness has none (P0), web search only through a connection the operator adds, images only through a plugin (MCP-10).
5. Teams may request moving an issue to another worker, which a person decides, and create routines with a grant, gated like hiring (WRK-12, AUT-1, P1).
6. Subagents get the reading and workspace tools, not the tools that speak for the team, unless the roster grants them (MCP-11).
7. No program tool; batching through the workspace CLI (MCP-12, P1).
8. Not given to teams: the organization's states and labels, and changing a subagent's model from a message.

Teams inside projects (D58):

9. A team can file an issue to a team in another project, within its visibility and the reporting lines (TEAM-5).
10. A team is never moved between projects; to have it elsewhere, hire its template there (ORG-1).
11. A team hired from a template is a copy that names its template version, with no propagation of template changes in the first release (ORG-1).
12. An issue moved to another project gets a new key, and its old key keeps working (ISS-1, ISS-4). Replaced by entry 25.

The org chart and staffing (D59):

13. The default hiring mode is automatic within the limits; a hire beyond a maximum or the ceiling, or under propose, is an ask (ORG-8).
14. Limits are the per-child maximums of the managing team's template, which a person can change per team, and a subtree usage ceiling that nests inside the parent's (ORG-8, GOV-1). Refined by entry 21.
15. A free child that fits is always preferred, and the toolset refuses a hire while one is free (ORG-9).
16. A team hired on demand whose template lists children may staff its own subtree, inside its parent's ceiling (ORG-8).
17. Only teams hired on demand can be dismissed by a team; a dismissed team is archived with its memory, and the next hire of its template under the same parent brings it back (ORG-10). Extended by entry 23.
18. A hire with no worker or credential to run on is not made and raises an ask, and no hire is made while every credential it could use is in a limit window (ORG-12, D67).
19. Rules and memory gain no level per subtree; a department's shared rules come from its template or its project (section 8.6).
20. At P0: the tree, template nesting and composition in the data model and the file format, instantiation, staffing, dismissal, and the read-only org chart view. At P1: the editor for deep trees, acting from the chart, and more built-in trees (ORG-2, ORG-11, TEAM-13).

Staffing, continued (D59, D60):

21. The budget ceiling defaults to the project's budget, with a subtree ceiling as an option, instead of a subtree ceiling (ORG-8, ORG-14).
22. The hiring mode sits on the managing team, and a project can forbid hires into it, instead of the mode sitting on the project (ORG-8, ORG-13).
23. A team hired on demand is dismissed automatically after an idle period (a day by default), as well as by hand (ORG-10).
24. A person can keep a team hired on demand as a standing team, never above its slot's maximum (ORG-10).
25. Teams assign issues only within the issue's project and file new issues across projects; a person can still move an issue, with a new key and the old one kept. This replaces entry 12 (ISS-1, ISS-4).
26. A managing team's authority covers its descendants in other projects (TEAM-19).

The workspace and repository access (D61):

27. The default mode is a worktree per issue, with waiting issues parked at the project's limit; the shared checkout is an option for repositories too large for that (WRK-22, WRK-25).
28. **Decided (D61):** large repositories from the first release. P0: the policy and every mode (worktree with parking, clone in a container, shared checkout under a lease, existing checkout), full and blobless fetch, sparse paths, one copy per worker, limits and disk pressure, checkpoints that ask git for changed paths, all three access levels with reader copies and their enforcement, and fetching before a move. P1: shallow fetch, and copy-on-write except on macOS where a reader cannot be confined (WRK-22 to WRK-27, TEAM-20).
29. The default fetch shape is blobless, never shallow (WRK-23).
30. Build output in a shared checkout is kept for the next team by default, with cleaning as an option (WRK-26).
31. Repository access has three levels (write, read, none), set per team with an override per repository (TEAM-20).
32. Readers share copies that are separate from any writer's checkout and pinned to a revision per run, so a worker holds the writers' copies plus one copy per revision being read (WRK-27).
33. On a personal computer whose harness cannot confine writes, a read-only team gets a private copy instead of sharing one (WRK-27).
34. A person can change a team's access after hiring, from its next run (TEAM-20).
35. A move of an issue whose repository the target lacks fetches first and cuts over when the target is ready (WRK-12).

## 14. Next documents

1. **Architecture document:** components, worker protocol, run lifecycle and durability, adapter contract, data model, isolation design, and ADRs for the choices inside the decided stack (Rust platform and worker, TypeScript clients).
2. **M1 specification:** the MVP cut as user stories with acceptance tests.
3. **Design brief:** information architecture and visual identity for web and mobile.
4. **Threat model.**

# Gremlet: Architecture

| | |
| - | - |
| Status | Proposed v0.6 (2026-12-01), for the owner's approval. v0.6 follows PRD v1.5 (D63): section 5.9, guards on wakes and retries, stuck causes, and ending a run without the worker (ADR-0036); section 9.12, effective permissions and approvals bound to the call (ADR-0037); the price source of a usage row and the rule that a missing report never blocks (section 13); issue documents, connection tools, tool rules, participants, and teams' notes in section 8; and section 17.5, what D63 adds to M1; and section 12.1, built-in themes as token data, each with a light and a dark mode (D64). v0.5 places teams inside projects (D58): the data model of section 8 (`team.project_id`, an issue's project taken from its team, issue keys per project), visibility in section 10.2, and the toolset, budget, and context text that assumed teams at organization level; and it adds sections 9.7 to 9.10, the toolset by capability group, the worker-side tools, the floor across harnesses, and scripted calls (D57, ADR-0034); and section 9.11, the org chart and templates as trees, and staffing within limits (D59), with the hiring policy, carved budgets, hire requests, the import preview, and the subtree authority rule (D60); and section 7.7, a workspace policy for large repositories and repository access per team (D61, ADR-0035); D62 records the owner's answers, which sections 8.4 and 9.11 follow. v0.4 adds section 21, plugins as Agent Plugins 1.0.0 packages (D56). v0.2 took in the owner's decisions D28 to D39 on all nine questions v0.1 raised, and D40 to D43 (shadcn/ui on Base UI primitives, the spike test of oh-my-pi's subscription logins, the organization switch for unofficial clients). v0.3 adds section 20, the context compiler, for the context model of D44 to D51, and section 12.5, the worker's two variants, desktop app and CLI, both complete clients (D54). Sections 3 and 6 are revised after the M0 spike. |
| Implements | [Product requirements](product-requirements.md) v1.8, decisions D1 to D71 |
| Decisions | [Architecture decision records](adr/README.md), ADR-0001 to ADR-0037 |
| Evidence | [Harness capabilities research](research/harness-capabilities.md) |
| Audience | Engineers and agents who will build Gremlet from this document |

## Contents

1. How to read this document
2. Components and boundaries
3. Harness adapters
4. Worker protocol
5. Run lifecycle
6. Sessions
7. Workspaces and isolation
8. Data model
9. The Gremlet toolset
10. Identity and access
11. Transcript and realtime
12. Clients
13. Budgets, usage accounting, limits, and routing
14. Git integration
15. Security: the threat model as built
16. Repository layout and technology choices
17. The M0 plan
18. PRD notes: conflicts, gaps, and readings
19. Open questions for the owner
20. Context: rules, skills, and memory
21. Plugins: Agent Plugins packages

## 1. How to read this document

The product requirements say what Gremlet does. This document says how it is built, and why each choice was made. Requirement identifiers (`RUN-5`, `AGT-8`) and decision numbers (`D22`) refer to the PRD. Every significant choice has an ADR with the alternatives that were rejected; the text here states the choice and its reason and links the ADR.

Where the design reads a requirement in a particular way, cannot meet it as written, or found something in the research that contradicts it, the place is marked as a **PRD note** (N-1 to N-17) and all of them are collected in section 18. The first version of this document raised nine **open questions** for the owner (Q-1 to Q-9). The owner decided all nine on 2026-11-30: they are decisions D28 to D39 of PRD v1.1, the PRD texts they contradicted were corrected there, and section 18.1 maps each one to the places in this document that implement it. No question is open (section 19).

### 1.1 What shapes the architecture

Seven facts from the PRD and the research determine most of what follows.

1. **Gremlet has no agent loop (D3).** Intelligence lives in a third-party CLI process on a worker. The platform therefore never calls a model, and everything it knows about a run arrives as events from a process it does not control. Section 3 defines the adapter that contains this dependency.
2. **The team is the unit, one issue at a time (D17, D22, D25).** A team has at most one active run; an issue has at most one team. Both are enforced as database constraints, and the queue is a query (section 5).
3. **Chat is the issue (D24).** There is no chat subsystem. A message to a team is a comment with a delivery mode: start a run, steer the running one, or interrupt it (section 5.7).
4. **Work is durable, workers are not (D19, principle 2).** Session files and uncommitted workspace state are copied to the platform continuously, so that any worker with the same harness can continue (section 6).
5. **Credentials belong to workers (D67, AGT-4, AGT-17).** A worker has at most one login per harness, and the organization one API key per harness for workers without a login. A subscription login exists only on the machine where someone signed it in, at the harness's standard location for the worker's user (D70), and never leaves it; a personal worker's login serves only its owner's runs (section 10.4).
6. **Gremlet is managed by asking (D18).** Every action is one operation with one implementation, exposed as REST, as MCP tools inside sessions, as a remote MCP server, and as CLI commands (section 9).
7. **Self-hosting is the product (principle 1).** Postgres is the only required dependency, one binary serves everything, workers connect outbound, and push notifications need no central service (sections 2, 4, 12).

### 1.2 The one-page picture

```mermaid
sequenceDiagram
  autonumber
  participant M as Member (web, PWA)
  participant P as Platform
  participant W as Worker
  participant H as Harness (lead and subagents)
  M->>P: "Fix the flaky login test" to the development team
  P->>P: no active issue for the team: create an issue, insert an assignment trigger
  P->>P: dispatcher: team is free, create a run, pick a worker and its credential for the team's harness
  P->>W: Assign {issue, team snapshot, workspace, session, account, input}
  W->>W: ensure the workspace, restore the session if it is not here
  W->>H: start the harness with the roster, the instructions, the Gremlet toolset
  H-->>W: events: text, reasoning, tool calls, subagent activity, usage
  W-->>P: EventBatch, deltas, session chunks, workspace checkpoints
  P-->>M: live transcript over SSE
  M->>P: "Also check the signup test" (steer)
  P->>W: Deliver {steer}
  W->>H: handed over at the next step boundary
  H->>W: toolset: pull_request_create, deliverable_submit
  W->>P: ToolCall, executed by the operation registry as the team
  H-->>W: turn ended
  W->>P: final session sync, checkpoint, run ended
  P->>P: outcome waiting on review, issue in review, team is free for its next issue
  P-->>M: push: "Deliverable ready for review"
```

## 2. Components and boundaries

### 2.1 The three planes

Gremlet has three kinds of process, and the boundaries between them are the most important thing in this document.

| Plane | Process | Owns | Never does |
| - | - | - | - |
| **Platform** | `gremlet-server` (one binary, roles selected by flag) | All durable state: organizations, issues, runs, transcripts, session bundles, checkpoints, secrets, budgets. Every decision about what runs where. | Run an agent, execute a command for an agent, or hold a harness subscription token. |
| **Worker** | `gremlet worker` (the `gremlet` binary in daemon role) | The harness child processes, the workspaces, the member's harness account homes on that machine, a local spool of events not yet acknowledged. | Decide anything. It executes run assignments and reports. It holds no state the platform cannot rebuild. |
| **Clients** | Web app and PWA, later React Native and Tauri apps, the `gremlet` CLI in client role, any MCP client | Presentation and a cache. | Talk to workers. Every client goes through the public API (PRD principle 7, CLI-0). |

The consequence of "workers are cattle, work is durable" (PRD principle 2) is a strict rule: **anything a run needs to continue on another machine must already be on the platform before the worker that produced it is allowed to forget it.** Sections 6 and 7 follow from that rule.

```mermaid
flowchart TB
  subgraph Clients
    WEB[Web app and PWA]
    CLI[gremlet CLI]
    MCPC[External MCP client]
    NAT[React Native and Tauri apps, later]
  end

  subgraph Platform["Platform: gremlet-server"]
    direction TB
    API[API role: REST, SSE, OAuth, remote MCP, static web]
    GW[Gateway role: worker connections, event ingest, live fan-out]
    ORCH[Orchestrator role: triggers, team queues, scheduler, timers, budgets, scaler]
    OPS[Operation registry: one implementation of every action]
    BUS[Bus: in-process, or Postgres NOTIFY between replicas]
    API --> OPS
    GW --> OPS
    ORCH --> OPS
    API --- BUS
    GW --- BUS
    ORCH --- BUS
  end

  PG[(Postgres)]
  OBJ[(Object storage: local disk or S3)]
  GH[GitHub]
  PUSH[Browser push services]

  subgraph Worker["Worker: gremlet worker"]
    direction TB
    CONN[Connection and spool]
    RT[Workspace runtime: host directory or container]
    AD[Harness adapter]
    LMCP[Local MCP server for the injected toolset]
    SYNC[Session sync and workspace checkpoints]
    H[Harness CLI process: Claude Code, Codex CLI, oh-my-pi]
    CONN --- AD
    AD --> H
    H -->|stdio MCP shim| LMCP
    LMCP --- CONN
    RT --- H
    SYNC --- CONN
  end

  WEB --> API
  CLI --> API
  MCPC --> API
  NAT --> API
  OPS --> PG
  OPS --> OBJ
  API --> GH
  GH -->|webhooks| API
  ORCH --> PUSH
  CONN -->|one outbound WebSocket plus HTTPS for bulk data| GW
  H -->|model API, directly| LLM[Model providers]
```

Two arrows in this diagram are deliberate and easy to get wrong:

- **The harness talks to its model provider directly.** Model traffic never passes through the platform. Gremlet does not proxy, inspect, or re-sign it, and subscription tokens stay inside the harness's own credential store (AGT-4). The price is that the platform learns about usage and limits only from what the harness reports (section 13).
- **The harness reaches the Gremlet toolset through the worker, not through the network.** The injected MCP server is a stdio shim that talks to the worker over a Unix socket; the worker forwards each call over its existing connection. No platform URL or bearer token is ever placed in the workspace (ADR-0015).

### 2.2 Platform roles

`gremlet-server` is a modular monolith: one binary, one crate graph, three roles that can run in one process or in separate ones (ADR-0001).

| Role | Responsibilities | State it holds in memory | Scales by |
| - | - | - | - |
| `api` | REST API (`/v1`), SSE streams, authentication and the OAuth 2.1 authorization server, the remote MCP endpoint (`/mcp`), GitHub webhooks, the embedded web app's static assets | Open SSE subscriptions | Replicas behind any HTTP load balancer |
| `gateway` | Worker WebSocket endpoint, event ingest, session and checkpoint blob intake, toolset calls arriving from workers, live fan-out of transcript deltas | Worker connections, per-run ingest buffers | Replicas; a worker connects to any one |
| `orchestrator` | Trigger intake, team queue dispatch, worker placement, leases and fencing, timers, budget enforcement, limit state, notifications, the autoscaler | Nothing of record. Every loop is a reconciler over Postgres rows. | Replicas competing for jobs with `FOR UPDATE SKIP LOCKED` |

All three roles call the same **operation registry** (section 9): the single place where an action such as "create an issue" or "hire a team" is implemented, authorized, audited, and published to the change feed. REST handlers, MCP tools, the worker-proxied toolset, and routines are thin callers of it. This is what makes "one permission model and one audit trail" (MCP-4) a property of the code structure rather than a convention.

Storage:

- **Postgres** is the only required stateful dependency (PRD section 10). It is the system of record, the job queue, the lock manager, and the inter-replica bus (ADR-0002). There is no Redis, no message broker, and no separate search service in v1.
- **Object storage** holds large immutable bytes: session bundle chunks, workspace checkpoints, Drive file versions, attachments, oversized transcript payloads. It is the local filesystem by default and any S3-compatible store by configuration, behind the `object_store` crate's interface (ADR-0025). Every object is content-addressed and encrypted before it is written (section 10.5).

### 2.3 The worker

The worker is a library crate (`gremlet-worker`) with a thin binary, so that the later Tauri desktop app can embed it (DSK-2). Its parts:

| Part | Responsibility |
| - | - |
| Connection | One outbound WebSocket to the gateway, authentication with the worker's key, reconnect, flow control (section 4). |
| Spool | An append-only local log of every run event, kept until the platform acknowledges it. Survives worker restart. |
| Supervisor | Starts, watches, and kills harness processes and background commands. One process group per run. |
| Workspace runtime | Creates and destroys workspaces: a git worktree or plain folder on the host, or a container (section 7). |
| Harness adapters | One per harness. Translate the adapter contract (section 3) into that harness's native protocol. |
| Local MCP server | Serves the injected Gremlet toolset to the harness: worker-local tools itself, platform tools by proxy (section 9.3). |
| Session sync | Tails the harness's session files and ships them to the platform as they grow (section 6). |
| Checkpointer | Snapshots uncommitted workspace state to the platform (section 6.5). |
| Account homes | The worker user's standard location per harness, holding at most one login (D70); reports which are signed in and limited (section 10.4). |
| Inventory | Reports capabilities: OS, architecture, CPU, memory, disk, GPU, toolchains, container runtime, harness versions, the worker's login per harness and its limit state, operator labels (WRK-5). |

The worker runs in one of two modes, chosen at install time:

- **Host mode.** The worker runs as an OS user on a machine and manages many workspaces: worktrees and plain folders on personal computers, containers on servers. This is the mode for the MVP.
- **Single-workspace mode.** The worker is the supervisor inside one isolated unit (a Kubernetes pod or a cloud VM) that an autoscaling provider created for one issue. Concurrency is one; the isolation boundary is the unit itself. This mode arrives with autoscaling (WRK-18, P1) and is sketched in section 7.5.

### 2.4 Deployment view: Docker Compose (INS-1)

The one-command install is a script that writes a `compose.yaml` and a `.env` with generated secrets (the master key, the Postgres password), then runs `docker compose up -d`. Three services:

```mermaid
flowchart LR
  subgraph host["One host: docker compose"]
    subgraph edge["network: edge"]
      S["gremlet-server (roles: all)<br/>port 8080: API, SSE, MCP, web, worker gateway"]
    end
    subgraph internal["network: internal"]
      P[(postgres)]
    end
    subgraph wsnet["network: workspaces"]
      W["gremlet worker (optional)<br/>host mode, container runtime"]
      C1[workspace container]
      C2[workspace container]
    end
    S --- P
    W -->|WebSocket to S| S
    W -.->|Docker API| C1
    W -.->|Docker API| C2
    V1[/volume: data, object storage/]
    V2[/volume: pgdata/]
    S --- V1
    P --- V2
  end
  RP[Reverse proxy with TLS, optional] --> S
  LAP[Laptop worker, host mode, worktree] -->|outbound wss| RP
```

- `gremlet-server` runs all roles in one process, serves the web app from assets embedded in the binary (WEB-1), and stores objects on a local volume. It applies database migrations at startup (INS-4).
- `postgres` is the stock image. Only the server can reach it: it is on the `internal` network, which workspace containers are not attached to (PRD section 10, "workspaces cannot reach platform internals").
- The bundled `worker` service is optional and is how a single server becomes useful immediately. It holds the Docker socket and starts workspace containers as siblings on the `workspaces` network. Workspace containers never receive the socket (section 7.3). Giving a container the Docker socket makes it root-equivalent on the host, so this worker is part of the trusted computing base, exactly like the server.
- TLS is terminated by a reverse proxy the operator chooses (INS-9). The server speaks plain HTTP on one port and trusts `Forwarded` headers only from configured proxy addresses. Workers and clients use the same origin, so one proxy rule covers everything, WebSocket and SSE included.

Footprint (PRD section 10: 2 CPU, 4 GB): the server is one Tokio process with a Postgres pool of 10 connections by default; Postgres is configured for 512 MB of shared buffers in the generated compose file. Nothing else runs.

**"Try it" mode (INS-11, P1).** One container image that bundles Postgres and the server under a small supervisor, with one volume. It is the same code and the same SQL, not a second database backend (ADR-0002 explains why there is no SQLite path).

### 2.5 Deployment view: Kubernetes (INS-6, P1)

```mermaid
flowchart TB
  ING[Ingress: TLS, WebSocket and SSE enabled] --> APIDEP
  subgraph ns["namespace: gremlet"]
    APIDEP["Deployment gremlet-api<br/>roles: api, gateway, N replicas"]
    ORCHDEP["Deployment gremlet-orchestrator<br/>role: orchestrator, 2 or more replicas"]
    MIG[Job: migrate, Helm pre-upgrade hook]
  end
  APIDEP --> PGX[(Postgres: operator or managed)]
  ORCHDEP --> PGX
  APIDEP --> S3[(S3-compatible object store)]
  ORCHDEP --> S3
  ORCHDEP -->|capacity provider: create and delete pods| WP
  subgraph nsw["namespace: gremlet-workers"]
    WP["Worker pod per workspace<br/>single-workspace mode"]
  end
  WP -->|outbound wss through the Ingress| ING
  EXT[Workers outside the cluster] -->|outbound wss| ING
```

What changes from Compose, and what does not:

- **Nothing in the code.** The same binary runs with `--roles api,gateway` or `--roles orchestrator`.
- **The bus** switches from in-process channels to Postgres `LISTEN/NOTIFY` automatically when more than one replica is registered (section 11.4).
- **Commands to a worker** are rows in a `worker_command` outbox addressed to the worker; the replica that holds that worker's connection delivers them. No replica needs to know about another (section 4.6).
- **Singleton loops** (the timer sweep, the autoscaler) take a Postgres advisory lock; there is no leader election protocol.
- **Migrations** run as a pre-upgrade Job instead of at startup, so replicas never race.
- **Object storage** must be S3-compatible; local disk does not work with more than one replica.
- **Worker pods** are created by the Kubernetes capacity provider in a separate namespace with a NetworkPolicy that allows egress to the Ingress and the internet and denies everything inside the cluster.

## 3. Harness adapters

Requirements: AGT-1, AGT-2, AGT-5 to AGT-11, AGT-14, AGT-15, AGT-18, RUN-5, RUN-6, RUN-10, D3, D17, D23. Decisions: ADR-0008 (how harnesses are driven), ADR-0009 (the contract). Evidence for every statement about a harness in this section is in [docs/research/harness-capabilities.md](research/harness-capabilities.md) and the three per-harness reports beside it, and in the M0 spike's results, [docs/research/spike-results.md](research/spike-results.md) (section 17.1), which ran the contract against the pinned harnesses with real models on 2026-11-30. Statements still marked **(unverified)** were not exercised by the spike either. The generic ACP adapter is assessed in [docs/research/harness-acp.md](research/harness-acp.md).

### 3.1 What the research established

Versions examined: Claude Code 2.1.286, Codex CLI 0.172.0, oh-my-pi 19.2.1, on macOS arm64, on 2026-11-30.

All three harnesses can be driven as a **long-lived child process speaking a structured protocol on standard input and output**. None needs a pseudo-terminal, screen scraping, or its vendor's SDK in another language:

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Protocol | `claude -p --input-format stream-json --output-format stream-json`: newline-delimited JSON with `control_request` and `control_response` (what the Agent SDK speaks) | `codex app-server`: JSON-RPC over stdio (what the IDE extension and `codex exec` use) | `omp --mode rpc`: JSONL commands and frames; the repository ships a generated Rust client |
| Session state | JSONL transcript per session plus a `subagents/` directory, under the config root | One append-only "rollout" JSONL per thread (lead and each subagent); SQLite indexes are rebuilt from it | JSONL tree file plus an artifacts directory with one transcript per subagent, plus content-addressed blobs |
| Config root per process | `CLAUDE_CONFIG_DIR` | `CODEX_HOME` | `PI_CODING_AGENT_DIR` |
| Resume in another directory | Yes, by id; the harness tells the model the directory changed | Yes, `thread/resume` with a new `cwd` | Yes, `omp session pack` and `unpack --cwd` rewrite the header and tell the model |
| Steer inside a running turn | Yes, with `priority: "next"`, at the next model call after the running tool finishes (`"now"` aborts the tool, section 3.6) | Yes, `turn/steer` | Yes, `steer`; a long foreground tool is moved to the background |
| Roster per session | `--agents` JSON | `thread/start.config.agents` pointing at role files | A per-process extension directory with `agents/*.md` |
| MCP server per session | `--mcp-config` with `--strict-mcp-config` | `thread/start.config.mcp_servers` | A private plugin directory passed with `--plugin-dir`, holding `plugin.json` and `.mcp.json` |
| Permission prompts | `can_use_tool` control requests | Server-to-client approval requests, answered by the client | `extension_ui_request` frames; the default mode never asks |

The consequences for the design:

1. **One adapter shape fits all three**: spawn a process, exchange JSON lines, tail files. The contract below is that shape.
2. **Sessions move.** Every harness resumed a session after its files were placed under a different config root and working directory, between macOS and a Linux container with another user and home, in both directions (spike test S6). Across accounts is untested (section 6.7).
3. **The harness's config root holds both credentials and sessions** (for Claude Code and Codex). Under D70 the *account home* is the harness's standard location for the worker's user (section 10.4), so a team's session files sit next to the user's own, and the design treats session files as something to copy in and out of it.
4. **The gaps are specific and bounded** (section 3.10). The largest is not technical: it is what providers' terms allow (section 3.11).

### 3.2 How a harness is driven

- **One harness process per run attempt.** It starts when the attempt starts and exits when the run ends. It is long-lived *within* the run, which is what makes steering, interrupting, and answering permission prompts possible. It is not kept across runs: roster, MCP, and tool configuration are launch-time inputs for two of the three harnesses, so a fresh process per run is also how configuration changes take effect.
- **The process runs inside the workspace runtime** (section 7.1). Its working directory is fixed when the session is created: the workspace's checkout when the workspace holds exactly one, else the workspace root (section 7.2). The login is the one at the harness's standard location (section 10.4, D70). Its environment is built from nothing (section 7.6); provider variables such as `ANTHROPIC_API_KEY` or `OPENAI_API_KEY` are present only when the selected account is an API key, because every harness lets an environment key override or sit beside a stored login.
- **The harness runs at an exact, pinned version, from a directory the worker owns.** An account home does not pin a version: Claude Code keeps its versions per user (`~/.local/share/claude/versions`) and updated the member's install during a sign-in in an account home; oh-my-pi replaces its own binary in place; oh-my-pi's Google login downloads the newest `agy` at sign-in. The worker installs each supported version side by side, launches it by full path, and turns every updater off (`DISABLE_AUTOUPDATER=1` for Claude Code, `PI_SKIP_VERSION_CHECK=1` for oh-my-pi, a versioned path for Codex CLI). The member's own installs are never used or updated. A harness's helpers come with it: Codex CLI on Linux needs `codex-code-mode-host` and `codex-exec-server` beside `codex`, or its shell tool fails closed without telling the model.
- **The member's own harness configuration is kept apart as far as the harness allows (D70).** The login is the one at the harness's standard location for the worker's user. The rest of the configuration (user MCP servers, plugins, hooks, agents) is kept Gremlet's own where the harness can separate it from the login, so a team behaves the same on every worker; where it cannot, the adapter turns off what it can by flags and the worker's page says what of the user's configuration applies to team sessions (section 10.4).
- **Everything the adapter writes for a run** (roster files, MCP configuration, appended instructions, permission settings) goes into the run's meta directory outside the workspace, or is passed on the command line or in the protocol. Only bounded values go on the command line; the input message, the issue's history, and the compiled context never do (AGT-1, section 5.9). Nothing is written into the repository unless a harness leaves no other way (section 3.7, oh-my-pi).

### 3.3 The contract

```rust
/// One implementation per harness. Stateless; all state is in the arguments.
#[async_trait]
pub trait HarnessAdapter: Send + Sync {
    /// Name, the version range this adapter is tested against, and capability flags (section 3.4).
    fn descriptor(&self) -> HarnessDescriptor;

    /// Find the harness binary and report its version.
    async fn probe(&self, rt: &dyn WorkspaceRuntime) -> Result<Installation>;

    /// Is this account home signed in, as whom, on what plan, with what limit state?
    /// Must not read or return credential material.
    async fn account_status(&self, home: &AccountHome) -> Result<AccountStatus>;

    /// The command a member runs in the sign-in terminal for this account home.
    fn login_command(&self, home: &AccountHome, method: LoginMethod) -> ProcessSpec;

    /// Which files under the account home and the run's directories make up this session:
    /// the bundle that is synced, and which of them are line-delimited and append-only.
    /// Resolved to concrete files: Codex CLI and oh-my-pi need a directory scan (one file per subagent).
    fn session_layout(&self, cx: &SessionCx) -> Result<SessionLayout>;

    /// Place a restored bundle (its files and manifest, which carries the Origin) so that the
    /// harness can resume it at cx.workspace_root, using the harness's own relocation facility.
    /// Returns the session id to resume, what was rewritten and by whom, and what was not carried.
    async fn import_session(&self, cx: &SessionCx, bundle: &Bundle) -> Result<ImportReport>;

    /// Start the harness for one run attempt: a new session if cx.harness_session_id is None,
    /// otherwise a resume. Writes roster, MCP, instruction, and permission configuration first.
    async fn start(&self, cx: &RunCx, input: Input) -> Result<Box<dyn HarnessSession>>;

    /// Read the session files and return events for records not yet emitted (section 11.1).
    async fn backfill(&self, cx: &SessionCx, emitted: &EmittedIndex) -> Result<Vec<Event>>;
}

/// One running harness process.
#[async_trait]
pub trait HarnessSession: Send {
    /// Normalized events and deltas, permission requests, and finally exactly one Ended.
    /// An owned stream, taken once: the worker reads it in one task while another task
    /// delivers messages and answers permissions on the same session.
    fn events(&mut self) -> BoxStream<'static, AdapterOutput>;

    /// Hand a message to the running session. Safe to call while the events are being read.
    /// Steer: read after the current step, turn continues. Interrupt: stop the step, then read.
    async fn deliver(&mut self, message: Message, mode: DeliverMode) -> Result<Delivery>; // Accepted | NotRunning

    /// Stop the current step without a new message.
    async fn interrupt(&mut self) -> Result<()>;

    /// Ask the harness to compact the conversation now (D69); `compaction` and
    /// `context.restored` follow in the events (section 20.6).
    async fn compact(&mut self) -> Result<()>;

    async fn answer_permission(&mut self, request: PermissionId, decision: PermissionDecision) -> Result<()>;

    /// Ask the process to exit cleanly; kill the process group after the grace period.
    async fn shutdown(&mut self, grace: Duration) -> Result<()>;
}

pub enum AdapterOutput {
    Event(Event),                 // durable, section 11.1
    Delta(Delta),                 // ephemeral
    Permission(PermissionRequest),
    Ended(EndReport),
}

pub struct EndReport {
    pub reason: EndReason,        // Completed | Interrupted | Limit{resets_at} | AuthRequired
                                  // | ContextOverflow | HarnessError{code, message, retryable}
    pub harness_session_id: String,
    pub usage: UsageTotals,
}
```

`RunCx` carries the workspace paths, the account home, the session reference, the team snapshot (lead instructions, roster, model and effort for each agent, permission policy), the toolset shim's socket path, the instruction layers of AGT-7, the context settings (path triggers, native files, and the compaction threshold and restore text of section 20.6), and an optional confinement: the OS sandbox of section 7.7 as a `Confinement` (the paths it keeps read-only, the scratch path, and how it wraps a launch). Every adapter passes its launch through the shared `confine` function, which points temporary files at the scratch path and applies the wrapper; the worker sets it, and leaves it empty where no reader copy is shared.

The M0 spike implemented this contract for all three harnesses and for a generic ACP adapter (`spikes/harness/crates/core/src/contract.rs`). The changes above are what it needed: a fallible, resolved `session_layout`; an `import_session` that reports what was rewritten; and an owned event stream, because a stream that borrows the session mutably makes steering and answering permissions during a run impossible. An adapter's event mapper also keeps the account home and run directory, because some mappings need a file the harness has just written (section 3.5, Codex CLI). The end reasons were sufficient: a killed process ends as `HarnessError{code: "process_exited", retryable: true}`.

The contract maps one-to-one onto AGT-1: start and resume are `start`; deliver a message and interrupt are `deliver` and `interrupt`; stream events is `events`; report usage is `usage` events plus `EndReport.usage`; why the run ended is `EndReport.reason`. Session export and import (PRD section 12, risk 3) are `session_layout` and `import_session`.

### 3.4 Capabilities

An adapter declares what its harness can do, so the platform and the clients adapt instead of assuming. The values below are what the research and the M0 spike support for the three MVP adapters, and for the generic ACP adapter (P1) as specified by ACP v1 and as `omp acp` 19.2.1 implements it ([harness-acp.md](research/harness-acp.md)). Section 20.6 adds the context flags.

| Capability flag | Claude Code | Codex CLI | oh-my-pi | ACP (generic adapter, P1) |
| - | - | - | - | - |
| `text_deltas` | yes | yes | yes | yes |
| `reasoning` | readable thinking blocks, may be summarized by the provider | summaries only, when enabled **(unverified)**; raw reasoning is encrypted | thinking blocks when the provider returns them **(unverified)** | when the agent sends thought chunks |
| `steer` | after the running tool (priority `next`) | yes | after the running tool (interrupt mode `wait`); oh-my-pi's default would move a long tool to the background | no in v1; the `_session/steering` extension where advertised |
| `interrupt` | yes | yes | yes | yes, `session/cancel` |
| `subagent_events` | live, attributed | live, attributed; the role is read from the child's rollout file | live after subscribing, attributed | only when the agent exposes child sessions; `omp acp` does not |
| `subagent_model` | yes | yes | yes | no: the client defines no roster |
| `subagent_tools` | allow and deny lists, per-subagent MCP | feature groups only | built-in tools only; MCP tools always available | no; `omp acp` gives subagents no MCP tools |
| `subagent_brief` | yes | no: stored and sent only encrypted (D38) | yes | not applicable |
| `permission_prompts` | yes | yes | yes, for the lead and every subagent, through Gremlet's gate extension (section 3.8) | `session/request_permission`, and form elicitation where the agent uses it |
| `sandbox` | not examined | read-only, workspace-write, full access; in a container only with user namespaces allowed (section 3.8) | none | none |
| `cost_reported` | yes, list-price estimate | no, tokens only | yes, catalog estimate | cumulative per session, where sent |
| `limit_report` | on demand without a turn (`get_usage` on the control channel, `claude auth status`); nothing on API keys | on demand, without a turn | on demand through a CLI command | no |
| `relocation` | native; verified across operating systems | native; verified across operating systems | native; verified across operating systems | no: a moved issue starts a seeded session |
| `compaction` | reported with sizes and summary; on demand; threshold in tokens; always text kept (S14, live) | reported; not on demand, since `thread/compact/start` ends the running turn as interrupted (S14); threshold in tokens; always text **unverified** | reported with the size before and the summary; on demand; threshold in tokens; always text kept (S14, live) | not examined |

Beside the flags, each adapter declares `stated_limits`: the sentences the team page shows as they are, for what a flag cannot carry, such as D38 and D39 in words, or Codex's refusals under a permission profile, which reach the model but not the event stream (spike S12).

### 3.5 Roster to native subagents (AGT-18)

The common roster schema is the `agent` table: handle, role description, instructions, model, effort, tools (section 8.4). The lead is the session's main agent: its instructions go into the session's appended system prompt, not into a subagent definition. Each roster entry becomes a native definition at every launch, so a roster edit takes effect at the team's next run with nothing to "sync" in between.

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Mechanism | `--agents <file>` with one JSON object per subagent | One role TOML per subagent in the run's meta directory; `thread/start.config.agents.<handle> = {description, config_file}` | A per-run extension directory passed with `-e`, containing `agents/<handle>.md` |
| Instructions | `prompt` | `developer_instructions` | Markdown body |
| Model, effort | `model`, `effort` | `model`, `model_reasoning_effort` | `model`, `thinking-level` |
| Tools | `tools`, `disallowedTools`, `mcpServers`, `permissionMode` | `[features]` switches for tool groups; MCP servers and sandbox are session-wide | `tools` allow-list for built-ins; MCP and extension tools are additive |
| How the lead calls one | `Agent` tool; the adapter defines every subagent with `background: true`, so it runs in the background and reports in a later turn of the same process (a subagent the lead runs in the foreground streams none of its messages or usage) | `spawn_agent`, then `wait_agent` | `task` tool; detached under RPC, then `wait` |
| Name collisions | Built-in agents can be disabled with an environment variable | Built-in roles `default`, `worker`, `explorer` remain | Bundled and user-level agents win on a name clash: the adapter prefixes handles and disables bundled agents in its configuration overlay |
| Attribution in the stream | `system/task_started` with `subagent_type` and `task_id`; the subagent's messages carry `parent_tool_use_id` | `subAgentActivity` items with the child thread id and model; child events arrive with that thread id and the lead's turn as `rootTurnId`. The item names the child by the task name the lead chose, not by its role: the adapter reads the role from `session_meta.agent_role` in the child's rollout file when the child starts | `subagent_lifecycle` with id, agent name, and parent tool call; `subagent_event` wraps the child's events |
| Transcript at rest | `<session>/subagents/agent-<id>.jsonl`, complete | A rollout file per child thread; complete except for the task text (below) | `<artifacts>/<AgentId>.jsonl`, complete |

Each subagent instance the harness starts becomes a `session_agent` row (section 8.6) carrying the roster entry it came from and the native reference, and every event it produces carries that row's id. That is "which subagent did what".

Because subagents can outlive the lead's turn (Claude Code and oh-my-pi run them in the background), **a run is over when the harness is quiescent**, not when the first turn ends: Claude Code's final `result` with no background tasks left, Codex's thread status `idle` with an empty queue, oh-my-pi's `session_settled`. The adapter emits `Ended` only then.

### 3.6 Steering and interrupting (RUN-5)

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Steer | A `user` line with `priority: "next"` and no origin. A running tool finishes first; its result and the steer text go to the model together. The research's `priority: "now"` with a human origin aborted the running tool and ended the turn `aborted_tools` in the spike. | `turn/steer` with the active turn id. The text becomes a user message inside the same turn. | `steer`. With the adapter's setting `interruptMode: wait` a running tool finishes first; with the default it is moved to the background. |
| Acknowledgement (`steer.accepted`) | The message appears in the next model request and in the transcript | `userMessage` item in the turn | `queue_update` with `liveSteered`, then the user `message_end` |
| Interrupt | `control_request interrupt`; the turn ends as `aborted_streaming` or `aborted_tools`; the process stays up | `turn/interrupt`; the turn ends `interrupted` within milliseconds; the running tool item gets no completion event, so the adapter closes it | `abort`; the tool reports "Command aborted" and the prompt ends `aborted` |
| Steer when nothing is running | Would start a new turn | Rejected: "no active turn to steer" | Would start a new run |

All three deliver a steer **at a step boundary and never into a model response that is already streaming**, which is exactly the PRD's wording ("delivered after the current step"). The adapter guards the last row itself: it tracks whether a turn is active and answers `NotRunning` instead of letting a late steer start an unintended turn; the platform then converts the message to a trigger (section 5.7).

"Queue" (RUN-5, P1) is implemented on the platform as a trigger for the next run. The harnesses' own queues are not used: a message queued inside a harness process is invisible to the platform's state machine and, for Codex, is stored in a side database that does not travel with the session.

### 3.7 Toolset injection and instructions (AGT-5, AGT-7)

The injected server is always the same stdio command, `gremlet mcp-shim <socket>` (section 9.3):

| | How it is attached for one session | Notes |
| - | - | - |
| Claude Code | `--mcp-config <file> --strict-mcp-config`, with `--allowedTools mcp__gremlet` | `--strict-mcp-config` excludes every other MCP source. MCP calls need an allow rule, which the adapter supplies. |
| Codex CLI | `thread/start.config.mcp_servers.gremlet = {command, args, required: true}` | `required` makes the thread fail to start if the shim does not, instead of running without the toolset. |
| oh-my-pi | A private plugin directory passed with `--plugin-dir`, containing `plugin.json` and `.mcp.json` (the leading dot matters: `mcp.json` is ignored). Verified for the lead and a subagent in the spike. `.omp/mcp.json` in the workspace also works and is not used. | The adapter's configuration overlay sets `mcp.shared: false`, so the server is not hosted by oh-my-pi's per-user daemon and shared between sessions, and `tools.commands: false`, so MCP tools appear as tools and not as shell sub-commands. |

External MCP connections (AGT-13), including the servers of installed plugins, are further stdio entries of exactly this kind: the same shim with a `--server <key>` argument, behind which the worker's connection proxy runs or reaches the real server (section 21.7). Each harness takes them through the mechanism in this table.

Section 20 replaces the layers below with a bundle compiled per run for the lead and each subagent (D44, D45); the delivery mechanisms in this table remain the ones the adapter uses for the bundle's always text.

Instruction layers (AGT-7) are delivered natively and assembled by the adapter in a fixed order (instance, organization, project, member, team, lead role; then Gremlet's own standing instructions about the toolset, outcomes, and untrusted content):

| | Appended system text | Repository instruction files |
| - | - | - |
| Claude Code | `--append-system-prompt-file`; `--append-subagent-system-prompt-file` for text every subagent gets | `CLAUDE.md`; `AGENTS.md` only when there is no `CLAUDE.md` |
| Codex CLI | `developerInstructions` on `thread/start` | `AGENTS.md` |
| oh-my-pi | `--append-system-prompt <file>` | `AGENTS.md` and several other vendors' files |

Two findings matter for isolation and are handled by the adapters:

- **Claude Code records its first system prompt in the session and reuses it on every resume.** A moved session would keep the old machine's paths, and a changed roster or instruction text would be ignored. The adapter passes `--system-prompt-snapshot off` on every launch.
- **Harnesses read configuration from the workspace and from its parent directories** (project-level settings, hooks, MCP definitions, agent files). In a repository this is content the repository's authors control (section 15, T2). The adapters restrict sources where a flag exists (Claude Code `--setting-sources` **(unverified)** and `--strict-mcp-config`; Codex loads project layers only for trusted projects, and the adapter never marks one trusted; oh-my-pi `--no-extensions` and `--no-skills`, with only the adapter's own `-e` directory and gate file). On a personal worker whose workspaces live under the member's home directory, Claude Code also picks up files from the member's own `~/.claude` when walking parent directories; containers do not have this leak.

### 3.8 Permissions and sandbox (AGT-11, GOV-10)

GOV-10's default is: free inside the workspace, approval for external-facing and irreversible actions. Those actions go through the Gremlet toolset and are gated there (section 9.5). What remains for the harness's own permission system is confining file and command tools.

- Each adapter starts its harness in a mode that **asks instead of deciding by itself**, and routes every prompt to the worker: Claude Code with an explicit `--permission-mode` and `--permission-prompt-tool stdio`; Codex with `approvalPolicy: untrusted` and the `workspace-write` sandbox (under `on-request` the model decides whether to ask, and commands inside the workspace ran without a prompt; `untrusted` asks before every command outside Codex's known-safe set, which is what the contract's S8 needs, and the sandbox is off under a confinement, section 7.7); oh-my-pi with `--approval-mode yolo` and Gremlet's gate extension, which asks the worker before every tool call (as built, below). The mode is always passed explicitly: Claude Code was observed to change its default mode between the first and later runs in a config root.
- The worker answers from the team's **permission policy** without a round trip when it can: allow within the workspace root, deny outside it, plus per-tool rules. This rule engine is P0, because without it nothing runs unattended.
- A prompt the policy does not decide becomes a `PermissionRequest` frame. On the platform every `PermissionRequest` is stored pending in `run_permission_request` and decided through one interface, `PermissionHandler` in `gremlet-ops`: the platform stores it as an `approval` with gate `harness_permission` and denies it at once, and the approved call is allowed the next time the agent makes it (as built, below). **Answering the prompt in place**, with the harness held open until the member decides, is P1 (AGT-11). A run service without the platform's handler keeps the plain denial, recorded as decided by `default`.
- **No harness times out a pending prompt.** The worker does: after the policy's limit it answers deny, so a run can never hang on a question nobody saw.
- **Codex CLI's sandbox inside a container.** On Linux the sandbox is bubblewrap, which needs unprivileged user namespaces and a mountable `/proc`. Docker's default seccomp profile and masked paths forbid both, and then every command fails ("No permissions to create new namespace") while the model only sees empty output. The container runtime (section 7.3) therefore starts Codex containers with user namespaces allowed (in Docker: `--security-opt seccomp=unconfined --security-opt systempaths=unconfined`, verified in the spike) or, where the operator will not relax that, runs Codex with `danger-full-access` and relies on the container alone. Which one is a worker setting, shown on the worker's page.
- Confinement differs by harness and the design does not pretend otherwise. Codex has an operating-system sandbox. Claude Code's permission rules are checks inside the harness. oh-my-pi has no sandbox, and its documentation says approval is not containment; its own approvals never reach a subagent, so Gremlet's gate extension asks for the lead and every subagent instead. **On a host-directory workspace, "free inside the workspace" is a policy the harness applies to its own tools, not a boundary.** The boundary is the container (section 7.3). This is PRD note N-9.

**As built in the first release.** The worker's rules (`gremlet-worker`, `run/permissions.rs`) cover these prompts and nothing else:

- *Paths inside the workspace are allowed, paths outside are denied.* A path is judged after the operating system's own resolution: relative paths are taken from the directory the harness started in, symbolic links are followed where they occur, and a `..` after a link leaves the link's target, so neither `..` nor a link can lead out of the root. A link that cannot be followed counts as outside. In a container, the path the harness names is mapped to the worker's side of the mount before it is resolved, and a path outside the mount is outside. The rules cover Claude Code's `Edit`, `MultiEdit`, `Write` and `NotebookEdit` (the written path), `Read`, `Glob` and `Grep` (the read path), Codex's command approvals (the working directory; the sandbox of the paragraph above still confines what the command writes), Codex's file-change approvals (every path the change adds, updates or moves to; the adapter takes them from the file-change item, because the approval request itself names none), and oh-my-pi's `read`, `glob` and `grep` (the read paths) and `write` and `edit` (the written paths; for `edit`, every `[PATH#TAG]` header and `MV` destination of the patch). An oh-my-pi path argument can list several entries separated by `;` and carry a line selector after `:` or a glob pattern, so every entry is judged whole, before its first `:`, and up to its first glob component; an entry that is a URL, an internal URI, or a `~` path, a `..` after a glob component, and a patch line the rules cannot read go to the platform.
- *Claude Code's `Bash`, and oh-my-pi's `bash` and `eval`, are allowed* on a host-directory workspace and in a container. The isolation level comes from the runtime (`WorkspaceRuntime::isolation`), not from the worker's kind. Host-directory workspaces are placed only on a member's own worker (section 7.2), where pairing states that nothing confines the agent (D34); in a container, the container is the boundary.
- *The injected toolset is allowed.* Codex asks before every MCP tool call under `approvalPolicy: untrusted` (an `mcpServer/elicitation/request` whose `_meta.codex_approval_kind` is `mcp_tool_call`; observed on 0.172). A call to the one server the worker itself creates for the run's toolset (its key, which the adapter writes into the harness's configuration) is allowed. So is a Claude Code prompt for `mcp__<that key>__<tool>`, which `--allowedTools` normally answers before it becomes a prompt, and an oh-my-pi call to `mcp__<that key>_<tool>`. Any other server does not match, including one a team or a project configures, such as a connector: a call to it is an external action and goes to the platform, where the gates of WP-20 decide. The toolset's key is reserved: the worker refuses to start a run whose MCP servers include a second server with that key, any key containing `__`, which Claude Code puts between a server key and a tool name, so a server keyed `gremlet__x` would otherwise name its tools like the toolset's, and any key that starts with the toolset's key followed by a character other than a letter or digit, because oh-my-pi joins a server key and a tool name with one `_`, so a server keyed `gremlet_x` would name its tools `mcp__gremlet_x_<tool>`.
- *oh-my-pi's `task`, `todo` and `wait` are allowed* (`coordination_tool`): they start, track, and wait for subagents, whose own calls each go through the gate. So is a `read` of a single `help://` page (`harness_docs`): oh-my-pi's documentation, built into its binary, which its own tool descriptions tell the model to read before first use; in the first real run an unanswered `read help://eval/helpers` ended a run waiting for a person.
- *Everything else goes to the platform*, which stores it for approval (below): a Codex command that asks for network access or a fresh human decision, a file-change approval that asks to widen the writable root, every other MCP elicitation, Claude Code's web tools, and every oh-my-pi tool the rules do not name, including `web_search`, any MCP server but the toolset, and any tool a later oh-my-pi version adds. An oh-my-pi tool that is not one of 19.2.1's also gets an `unknown_tool` notice in the transcript.
- *Each decision by a rule is recorded on the run* as a `permission.decided` transcript event with `decided_by: "rule"` and the rule's name (`write_in_workspace`, `read_in_workspace`, `command_in_workspace`, `shell_on_personal_worker`, `shell_in_container`, `toolset_server`, `coordination_tool`, `harness_docs`, `outside_workspace`). Every `permission.decided`, by a rule or by the platform, also names what was asked: `tool`, the harness's tool name; `agent`, `lead` or the subagent's roster name (`subagent:<native ref>` when the harness gives none); and `target`, only what the rules judge: `paths` for a read or a write, `command` and `cwd` (when the harness names one) for a shell call, with the command cut to 1,000 characters and `truncated: true` when it was cut, or `server` and `tool` for an MCP call (Codex names only the server). `target` is absent for a prompt whose subject the rules do not read. The rest of the input, such as a write's content, is never recorded there. Such a prompt never reaches `run_permission_request`, which holds only the prompts the platform decides.

**As built in the first release: prompts the platform decides** (WP-20, `gremlet-ops`, `guardrails.rs`). The platform's `PermissionHandler` answers every prompt that reaches it in one of three ways, and never holds the harness:

- *While the team's `harness_permission` gate is on* (the default; section 9.5), the prompt is stored as a pending `approval` of the issue: the tool as its operation, the exact input as its arguments with their canonical hash, and an expiry seven days out. The approval holds an approval wait, so the run ends needing a person and the issue moves to Needs you. The prompt is denied with a message that names what was asked for, says a person must approve it, tells the agent not to try another tool or command for the same result, and to end its turn. The same prompt again (same issue, tool, and arguments hash) while one is pending adds no second approval.
- *When the issue's responsible member approves*, the issue wakes with `approval_decided`, and the next prompt with the identical tool and arguments on that issue is allowed exactly once; the approval becomes `executed`. Rejected or expired, nothing is allowed, and the issue wakes with that too.
- *With the gate off* for the team, its project, or the organization, the prompt is allowed.

Every decision the platform takes is recorded in `run_permission_request` and returned to the worker with who decided, and the worker records it on the run as a `permission.decided` event in the rules' shape: `decided_by` is `"gate"` while an approval is pending, the approving member's id for the call it allows, or `"rule"` with the rule `harness_permission_gate_off`, and `approval_id` names the approval. Answering in place stays P1, as above.

**As built in the first release: oh-my-pi's gate.** oh-my-pi's own approval prompts carry only display text, never a path or a tool call id, and they never reach a subagent: a subagent runs every tool without asking whatever the approval mode. The adapter therefore turns them off (`--approval-mode yolo`) and loads a gate extension of Gremlet's own (`gremlet-harness-omp/src/gate.ts`), written into the run's directory at every launch and loaded with `-e` beside `--no-extensions` and `--no-skills`. Its `tool_call` hook runs before every tool call of the lead and of every subagent, reads included, and asks the worker with a request that carries the tool, its input as oh-my-pi passes it, and the session file of the agent that made the call. oh-my-pi runs subagents in the lead's process and loads the extension once, so every request travels as a `select` over the lead's own RPC channel; the adapter names the subagent from the session file its lifecycle frames announce, and the worker's rules above decide it like any other prompt. The answer is `allow` or a denial with the text the agent reads; no answer, no channel, or an error inside the hook blocks the call. The gate announces itself once per process with its version (`setStatus` under the key `gremlet-gate`), and the adapter sends no prompt until it has: a session whose gate is missing or of another version ends the run with `permission_gate_missing`, so removing the gate or switching it off in a configuration file fails closed. **The gate also keeps a run on its credential's provider** (TMW-97). oh-my-pi holds a login per provider in one database and can move a session to a model of another provider: a subagent's model, a `task`'s model override, or a retry fallback. The gate's announcement names the provider of the run's credential (`{"gate":2,"provider":"openai-codex"}`), and its `before_provider_request` hook, which oh-my-pi runs before every request to a model for the lead and every subagent, compares the request's model with that provider. On a mismatch it reports a refusal under the status key `gremlet-gate-refusal`, aborts the session, and throws, so the request is not sent; the adapter ends the run with `provider_switch_refused`, not retryable. A gate file of version 1, which does not refuse, fails the handshake. On oh-my-pi 19.2.1 a session whose model was of another provider than the gate's sent no request to its provider, and one of the gate's provider sent one. **oh-my-pi has no sandbox**, as Claude Code has none and as Codex's does not cover a command it asks to run outside it: the gate is a check inside the harness's process, and on a host-directory workspace `bash` and `eval` run as the member, so a command can do anything the member can, including starting another oh-my-pi without the gate. The boundary is the container (section 7.3, N-9).

**What this means on a personal worker.** In this release the agent's shell is not gated on a member's own computer. On a host-directory workspace, a Claude Code `Bash` command and a Codex command started inside the workspace run as the member's operating-system user: they can push, delete files anywhere the member can, and reach the network. Codex's sandbox limits what a sandboxed command writes, but a command the model asks to run outside the sandbox arrives as an ordinary command approval that names no difference (Codex 0.172), so the rule allows it when its working directory is inside the workspace. A network request is the exception, because the approval names it, and it goes to the platform and is denied. This is what D34 states at pairing. An oh-my-pi team's `bash` and `eval` are the same: allowed, and unconfined on a member's own computer. The merge, publish, deploy, and external message gates exist as policy rows (section 9.5) and bind the operations that do those things as they arrive; until then such an action reaches the platform only as a harness prompt, under `harness_permission`.

### 3.9 Accounts, usage, and limits per harness

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Account home | `CLAUDE_CONFIG_DIR` | `CODEX_HOME` | `PI_CODING_AGENT_DIR` |
| Where the login is kept | macOS Keychain item specific to that config root; `.credentials.json` in the root on Linux | `auth.json` in the home (or the OS keyring, keyed by the home's path) | `agent.db` in the agent directory |
| Sign-in command | `claude auth login`: a URL, then a code pasted into the terminal | `codex login --device-auth`: a URL and a user code entered in the browser | `omp login <provider>`: a URL, then a pasted code |
| Status without reading the token | `claude auth status --json` (identity, plan) | `account/read` over the protocol | `omp usage accounts` |
| API key instead | `ANTHROPIC_API_KEY` in the environment | `account/login/start {type: apiKey}` with the ephemeral credential store, so the key is never written to disk | The provider's variable in the environment |
| Usage per model request | The final usage of each message's `message_delta` stream event; an `assistant` record carries the snapshot taken when the message started, whose output tokens are only the first few. A run's tokens are the sum of its messages: `result.modelUsage` and `total_cost_usd` are cumulative over the session, and on a resumed session they include the earlier processes, so a run's cost is `total_cost_usd` less the session's cost before its first turn, read with the control request `get_usage` (unknown without it) | `thread/tokenUsage/updated.last`, whose sum over a run equals the thread's `total` on a new thread; `total` includes earlier runs on a resumed one | `message_end.message.usage` |
| Cost | Reported, as a list-price estimate | Not reported; estimated by Gremlet | Reported, as an estimate from its own catalog |
| Limit state | `get_usage` on the control channel, without a turn: named windows with used percentage and reset time (spike S7); `rate_limit_event` during a run **(unverified)**; with API keys only HTTP 429 retries | `account/rateLimits/read` and `…/updated`: used percent and reset time per window, readable while idle | `omp usage --json`: used fraction and reset time per window; no event |
| Limit reached | Synthetic assistant error `rate_limit`; `result` with `is_error` and status 429 after about three minutes of retries | Turn fails with `usageLimitExceeded` | `prompt_result` error with HTTP status 429 |
| Constraint | One config root holds one login, and the provider treats a subscription as one person's (section 3.11) | One `auth.json` must be used by one machine at a time; tokens refresh in place | oh-my-pi rotates between several logins inside one agent directory by itself, so a home must hold exactly one |

Two rules follow for every harness: **a worker's login for a harness is the one at the harness's standard location for the worker's operating-system user (D70), at most one per harness; and a login is never copied to another machine.** A subscription login exists on a worker only because someone signed in there (section 10.4, D67).

### 3.10 Gaps: what a harness cannot do, and the nearest thing

Each row is a place where the PRD asks for something the research shows a harness does not do. They are collected again, with the PRD's wording, in section 18.

| # | Requirement | Harness | What it cannot do | Nearest thing, and what the design does |
| - | - | - | - | - |
| G-1 | RUN-10: the full session of each subagent | Codex CLI | The task text the lead gives a subagent is stored and transmitted only in encrypted form; the spawn call is not an event; the stream names a subagent by the lead's task name, not its roster role (the adapter reads the role from the child's rollout file). | The subagent's own messages, tool calls, results, and its answer are readable and attributed. The lead's standing instructions ask it to state each delegation in a visible message first. The transcript marks the missing brief instead of hiding the gap (D38). |
| G-2 | RUN-10: reasoning | All | Raw reasoning is opaque (encrypted or signed, possibly summarized by the provider). | Reasoning summaries, which is what RUN-10 names. Where a provider returns none, there is nothing to show. |
| G-3 | AGT-18, TEAM-3: tools per subagent | Codex CLI, oh-my-pi | Codex can only switch off tool groups per role; MCP servers and sandbox are session-wide. In oh-my-pi MCP tools are available to every subagent. | The Gremlet toolset enforces a subagent's allowed Gremlet tools itself where the call can be attributed to a subagent (section 9.3); built-in tool limits are best effort per harness, and the roster editor shows which limits the team's harness will honour (D39). |
| G-4 | AGT-9: cost | Codex CLI | Reports tokens, never cost. | Estimated cost from the price table, labelled as an estimate. |
| G-5 | AGT-10: limit state | Claude Code with an API key; oh-my-pi during a run | No limit windows exist for API keys; oh-my-pi emits no limit event. | For API keys, limits are 429 errors only. For oh-my-pi the worker polls its usage command between runs. |
| G-6 | AGT-5, MCP-2: an MCP server for one session without touching the workspace | oh-my-pi | Closed by the spike: no dedicated flag exists, but a private plugin directory works. | `--plugin-dir` with `.mcp.json` (section 3.7), verified for the lead and a subagent. |
| G-7 | GOV-10: free *inside the workspace* | oh-my-pi; partly Claude Code | No operating-system confinement. | Container isolation is the boundary; on personal workers the member accepts that the agent runs as them, which is stated at pairing (section 3.8, D34). |
| G-8 | AGT-8, WRK-12: restore anywhere | All | Old absolute paths stay inside the history; some side stores do not travel (Claude Code file checkpoints and background-task output, Codex's queue and memory databases, oh-my-pi's daemon cache). Resuming across operating systems, users, and roots works (spike S6); under another account is untested. | The harness's own relocation, a continuation message that states the old and new paths, containers at a fixed path, and a seeded new session as the fallback (section 6.7). |
| G-9 | AGT-10 as first written: continue on another harness | All | A session belongs to one harness. | Another account on the same harness, or a new session on another harness seeded from the transcript, which is a different team (PRD note N-3). PRD v1.1 removed the words: a team runs on one harness. |
| G-10 | AGT-4, D11: subscriptions through the provider's official CLI and official login | oh-my-pi | It is a third-party client of every provider's subscription login. | Allowed at the signer's own risk (D28, D67): a warning that names the risk for that provider, and an explicit acknowledgement recorded in the audit log before the first use (section 10.4). API keys remain the one path no provider restricts. See section 3.11. |
| G-11 | AGT-4: oh-my-pi's Google (Antigravity) login | oh-my-pi 19.2.1 | Cannot sign in. omp downloads the newest `agy` at sign-in (1.5.20 on 2026-11-30) but reads the credential file format of `agy` 1.5.9, which 1.5.20 no longer writes; 1.5.9 is no longer published. The login also writes under the member's `~/.omp`, outside the account home. | The Google login is not offered for oh-my-pi teams until a pinned omp and `agy` pair signs in inside an account home; re-tested at every omp upgrade (spike S9). |
| G-12 | AGT-3 (P1): any ACP harness | Generic ACP | ACP has no client-defined roster, no account or limit state, no session export, and no steer in v1 (G-ACP-1 to G-ACP-9 in [harness-acp.md](research/harness-acp.md)). | A generic ACP team has a lead only, its moves are seeded sessions, and its capabilities say so. A per-harness launch recipe can lift a gap for a known agent. |

**The two limits the owner accepted for M1 are shown plainly in the interface (D38, D39)**, not left for a person to discover:

- **The unreadable brief on Codex (G-1).** In the full-session view of a Codex team, every subagent's entry shows, where the lead's task would be, a fixed line: "The lead's brief to this subagent is not readable on Codex CLI." The team page of a Codex team says the same once. The `subagent.started` event carries `brief: unavailable` rather than an empty field, so every client and the API report it the same way.
- **Partial tool limits (G-3).** The roster editor of a Codex or oh-my-pi team marks each tool limit of each subagent as enforced or not enforced by that harness, before the roster is saved, and the team page lists the limits that are not enforced. The adapter's declared capabilities (section 3.4) are the source, so the display changes by itself when a harness upgrade changes what it enforces.

Both are re-tested at every harness upgrade by the adapter's contract tests.

### 3.11 Provider terms

This is the finding with the widest consequences, and it is not an engineering one. The research read each provider's published terms on 2026-11-30; the quotations and links are in the research document. Nothing here is legal advice.

| Harness and login | What the provider's documents say | Position in this design |
| - | - | - |
| **Claude Code**, a Claude subscription signed in on the worker | Anthropic's Claude Code legal page permits "an end user … signing in to the unmodified Claude Code binary with their own Claude subscription", including where a platform hosts Claude Code, and forbids third parties to "collect, store, or intermediate Claude.ai credentials or session tokens". Its consumer terms forbid access "through automated or non-human means" except with an API key "or where we otherwise explicitly permit it", and plan limits "assume ordinary, individual usage". | Supported in the way the page permits: a person signs in themselves, on the worker, into the unmodified binary; Gremlet never holds the token, including the long-lived token `claude setup-token` prints. Whether a team of agents running unattended is "ordinary, individual usage" is the signer's judgement to make with the text in front of them: Gremlet shows the terms, requires the signer's acknowledgement before the worker's login is created, and recommends API keys for heavy unattended use and on shared workers (D33, D67, section 10.4). |
| **Codex CLI**, a ChatGPT plan signed in on the worker | OpenAI's documentation points automation to API keys, describes running as your own Codex account as "an advanced workflow for enterprise and other trusted private automation", and states that "App-server authentication has never been permitted for commercial or hosted services". | Supported for self-hosted use on the operator's own workers, with the same acknowledgement and recommendation (D33, D67). **A hosted Gremlet service could not offer ChatGPT-plan logins through the app-server**; that plan (PRD section 3.2) needs API keys, enterprise access tokens, or OpenAI's partner sign-in program. |
| **oh-my-pi**, any subscription login | It is not any provider's official client. With an Anthropic subscription it identifies itself to Anthropic as Claude Code, which Anthropic's help pages call prohibited and has enforced against. Google's terms for Gemini CLI and Antigravity logins prohibit third-party clients outright. OpenAI has a program for open-source tools, but oh-my-pi signs in with Codex CLI's client identifier rather than through it. | **Allowed at the signer's own risk (D28, D67).** Every subscription login oh-my-pi offers can be used on an oh-my-pi team; Gremlet disables none. Before the login is created the person signing in sees a warning that names the risk for that provider (oh-my-pi is not that provider's official client; the provider may restrict or ban the account) and must acknowledge it explicitly; the acknowledgement is recorded in the audit log (section 10.4). An organization admin can forbid these logins for the whole organization (D42, GOV-11). Gremlet itself still never holds the token. API keys remain the one path no provider restricts, and the warning says so. |
| Any harness, API key | Unambiguously permitted for automation by every provider. | Always available, and the only kind of credential that works on a worker nobody signed in to: the organization's key for the harness (D67). |

**What D28 accepts, and what this design cannot remove.** The acknowledgement makes the choice an informed one and puts it with the person who signed the login in. It does not make the use permitted by the provider. Four things follow:

1. A provider's enforcement falls on the signer's whole account with that provider, including everything they do with it outside Gremlet. The warning says so.
2. Gremlet ships, and its M1 demo would show, a path that Anthropic and Google prohibit. A hosted Gremlet service (PRD section 3.2) cannot offer oh-my-pi's subscription logins, for the same reason it cannot offer members' consumer logins on the other two harnesses.
3. The facts in each warning come from reading oh-my-pi 19.2.1's source and the providers' pages on one day. Notices therefore carry a version and are reviewed at every harness upgrade (section 10.4).
4. The research deliberately did not use oh-my-pi's Anthropic or Google logins. The owner decided that the spike tests them on the owner's main account, signed in by the owner, with the risk accepted knowingly (D41; section 17.1, test S9). With the Anthropic login, sign-in in an account home, runs, steering, subagents, the toolset, limit reporting, and a move between two roots all worked; Anthropic did not refuse or restrict the account during the spike, which says nothing about later enforcement. The Google login could not be signed in at all (G-11).

## 4. Worker protocol

Requirements: WRK-2 (outbound only, no inbound ports), WRK-3 (pairing, enrollment, revocable per-worker credential), WRK-4 (add and remove without restart), WRK-10 (offline handling), WRK-19 and PRD section 10 (one minor version of skew). Decisions: ADR-0006 (transport and encoding), ADR-0007 (identity).

### 4.1 Transport

A worker opens **one WebSocket** to `wss://<instance>/worker/v1/connect` and keeps it open. Everything that is a message travels on it: assignments, events, steering, toolset calls, terminal bytes, acknowledgements. Frames are binary Protocol Buffers messages (`prost`), defined in `proto/gremlet/worker/v1/*.proto`.

**Bulk data does not travel on the WebSocket.** Session bundle chunks, workspace checkpoints, and Drive files are uploaded and downloaded with ordinary HTTPS requests to `/worker/v1/blobs/…` on the same origin, authenticated with the same worker access token. A multi-gigabyte checkpoint on the control socket would block a steering message behind it; separate requests do not. These requests are outbound, need no inbound port, and pass through the same reverse proxy, so the intent of WRK-2 holds. The letter of WRK-2 says "one TLS connection": with HTTP/2 to the proxy the requests share the connection, with HTTP/1.1 they do not. This was PRD note N-1; the owner accepted the reading (D35), and PRD v1.1 words WRK-2 accordingly.

Why WebSocket and not gRPC or QUIC: it passes every reverse proxy, tunnel, and corporate egress filter that passes the web app, and INS-9 requires working behind whatever proxy the operator already has. Why Protocol Buffers and not JSON: the worker and the platform are released separately and must tolerate skew; field numbers, unknown-field preservation, and `oneof` give that discipline by construction.

### 4.2 Identity, pairing, and enrollment

A worker's identity is an **Ed25519 key pair generated on the worker**. The private key never leaves the machine (OS keychain on macOS and Windows, a `0600` file under the worker's state directory on Linux). The platform stores only the public key, so a database leak does not leak a worker credential.

Two ways to register the public key. The request and response bodies of every `/worker/v1` HTTPS endpoint are Protocol Buffers messages too (`proto/gremlet/worker/v1/pairing.proto`, content type `application/x-protobuf`), so they evolve under the same rules as the frames:

```mermaid
sequenceDiagram
  autonumber
  participant W as Worker
  participant P as Platform
  participant M as Member in a client
  Note over W,M: Pairing by short-lived code (interactive)
  W->>P: POST /worker/v1/pairings {public_key, hostname, os, arch}
  P-->>W: {pairing_id, code "K7Q4-MXAB", expires in 10 min, poll_secret}
  W->>W: print the code and the pairing URL
  M->>P: POST /v1/worker-pairings/confirm {code, owner: org or me, pool, labels}
  P->>P: check the member may add workers, create worker row
  W->>P: GET /worker/v1/pairings/{id} with poll_secret (long poll)
  P-->>W: {worker_id, org_id}
  Note over W,M: Enrollment by token (unattended, autoscaled)
  W->>P: POST /worker/v1/enroll {enrollment_token, public_key, hostname, os, arch}
  P->>P: check token: not expired, uses left, pool and labels fixed by the token
  P-->>W: {worker_id, org_id}
```

- **Pairing code.** Eight characters from an unambiguous alphabet, single use, ten minutes. The worker cannot choose its owner or pool; the member who confirms does. Confirming shows the hostname and the key fingerprint so the member can check they are pairing the machine in front of them. The flow has the shape of the OAuth device authorization grant (RFC 8628) and the same phishing consideration: the confirmation page states plainly that the code grants a machine the ability to run the organization's agents.
- **Enrollment token.** Created by an admin, bound to an organization and a pool, with an expiry and a maximum number of uses. The autoscaler mints a single-use token per worker it creates (section 7.5). Stored hashed. The token names its organization in clear (`gwe_<organization id>_<secret>`), so the platform looks it up inside that organization and the table stays under the tenant policy; the whole token is hashed, so editing the organization part finds nothing. `GET /worker/v1/info`, unauthenticated, returns the protocol version, the oldest and the recommended worker versions, the server's clock, and the instance id, which `gremlet worker doctor` checks before anything else.

After registration, authentication is challenge and response:

1. `POST /worker/v1/challenge {worker_id}` returns a nonce valid for 30 seconds.
2. `POST /worker/v1/token {worker_id, nonce, signature}` returns an opaque access token valid for 10 minutes, where `signature = Ed25519(private_key, "gremlet-worker-auth-v1" || instance_id || nonce)`. Binding the instance id stops a malicious instance from replaying a signature to another instance.
3. The token is presented as `Authorization: Bearer` on the WebSocket upgrade and on blob requests. The platform pushes a fresh token over the open connection before the old one expires.

**Only the running worker signs.** On a personal computer the harness a run starts is a process of the same user as the worker, so the key's store alone does not keep it from acting as the worker: it could rewrite the registration in `worker.json` to name a server of its own, then have the `gremlet` binary, which the Keychain item trusts, answer that server's challenge, and relay the real platform's nonce through it. So:

- The key store holds the key together with the platform address and the instance id it was registered for: the Keychain item on macOS, `worker.key` (0600) elsewhere. `worker.json` keeps both for display, and a worker whose `worker.json` names another platform or instance than its key refuses to start and signs nothing. Restoring the file, or pairing again, is the fix.
- The key is loaded to sign only by the process that holds the state directory's lock and runs the worker; session sync and checkpoints sign through that same process. `gremlet worker doctor` signs nothing: it asks the running worker over the control socket whether it is connected, and skips that check when no worker runs.
- A key stored before this (32 bytes, nothing beside them) is pinned once, when the worker next starts, to what `worker.json` names at that moment, by replacing the stored value in one write: an atomic rename of a temporary file next to `worker.key`, or one update of the Keychain item. An interrupted start leaves either the old value, pinned on the next start, or the new one; never a half-written key. That one start trusts `worker.json` as it always did before.

What stays open, and is the member's to weigh (D34): on Linux with the file key store, a host-directory run of the same user can read `worker.key` itself and needs no oracle; and any run of the same user can stop or pause its worker through the control socket, which accepts any process of the directory's owner. A container workspace, which has no host home, is out of reach of both; the owner accepted this Linux personal-worker limit on December 6, 2026. M1 does not add confinement for same-user processes.

**Revocation** (WRK-3, WRK-4, IAM-7) is removing a worker, the operation `worker.remove`. Owners and admins remove any worker; a member removes their own personal worker. It sets `revoked_at` on the worker's key, without a restart. The gateway checks the key on every token mint, on every frame batch, and each time it reads the worker's outbox, which every write operation triggers at once and a poll repeats, so the connection closes with a `revoked` code right away and the gateway refuses further challenges. A removed worker gets no more commands, so no assignment's credentials reach it. The worker deletes its key and stops. Its runs are not ended by the removal: they follow the rules for a worker that went away (section 5.5), so a run on a shared worker of a replaceable pool starts again elsewhere after the grace period, and any other run waits. The worker stays listed as `revoked`. A revoked worker's public key is never accepted again; re-adding the machine is a new pairing.

**Ownership.** A worker belongs to an organization or to one member (PRD section 7). A personal worker accepts only runs whose responsible member is its owner unless the owner shares it (WRK-20). This is enforced twice: by the scheduler when it places a run, and by the worker, which refuses an assignment whose responsible member is not on its allow list. The second check means a scheduler bug cannot spend a member's laptop on someone else's work. Pairing a personal computer shows, before the member confirms, that agents on it run as the member's own OS user and are not confined to their workspaces (D34, section 7.2).

### 4.3 Session establishment and version skew

The first frame in each direction:

```protobuf
message Hello {            // worker -> platform
  string worker_id = 1;
  ProtocolVersion protocol = 2;        // major.minor of the wire protocol
  string worker_version = 3;           // semver of the binary
  repeated string features = 4;        // capability strings, e.g. "terminal.v1", "checkpoint.shadow-git.v1"
  Inventory inventory = 5;             // WRK-5 capabilities, harness versions, account presence
  repeated RunResume runs = 6;         // every run this worker still has: run_id, attempt, last local seq
}
message Welcome {          // platform -> worker
  ProtocolVersion protocol = 1;        // the version the platform will speak on this connection
  repeated string features = 2;        // the intersection it accepts
  string min_worker_version = 3;
  string recommended_worker_version = 4;
  Limits limits = 5;                   // frame size, event window, heartbeat interval
  repeated RunReconcile runs = 6;      // per run: continue from seq N, or fenced, or unknown
  repeated string lost_runs = 7;       // runs the platform assigned here that the worker did not list
}
```

Rules that make one minor version of skew safe in both directions:

1. **Same major, any minor within one.** The platform accepts a worker whose protocol minor is one behind or one ahead of its own and answers with the lower of the two. A worker outside that window receives `Close{code: upgrade_required}` with the download URL and keeps retrying slowly; its runs are treated as on an offline worker.
2. **Behaviour is gated on features, never on version numbers,** with one exception. A sender uses a frame type or field only if the peer listed the feature. New capabilities ship as new feature strings. The exception is a scalar field whose absence must not read as its empty value, which protobuf cannot tell apart: the platform reads it by the minor the connection negotiated, which it records on the worker (`worker.protocol_minor`). The only such field is `CheckpointReady.git_operation` (field 13), added in 1.1: from a worker on 1.0, or one whose connection recorded no minor, it reads as unknown (section 6.6).
3. **Protobuf evolution rules are mandatory and checked in CI** with `buf breaking` against the previous minor's release tag: fields are only added, numbers are never reused, a removed field's number is reserved, an unknown `oneof` case is answered with `Unsupported{frame_kind}` rather than a closed connection.
4. **A run assignment names the adapter contract version it needs.** A worker that cannot satisfy it rejects the assignment, and the scheduler places the run elsewhere.
5. **Upgrade order is platform first.** The platform at version N serves workers at N-1 and N; a worker at N+1 against a platform at N works because the worker downgrades to the platform's minor. Self-update (WRK-19, P1) is driven by `recommended_worker_version` and drains the worker before it restarts.

### 4.4 Frames

The message set, grouped by purpose. Each frame carries a `run_id` and an `attempt` where it concerns a run; the attempt number is the fencing token (section 5.6).

| Direction | Frame | Purpose |
| - | - | - |
| P to W | `Assign` | Start a run attempt: issue reference, team snapshot (harness, lead, roster, models), workspace spec, session reference and manifest, the credential chosen for the harness (section 10.4), the input assembled from triggers, toolset manifest, local caps, and the attempt's secrets as environment variables, resolved each time the frame is sent (section 10.5). |
| P to W | `Deliver` | A message for a running session: `mode = steer` or `interrupt`, the text, attachments, the comment id it came from. |
| P to W | `Cancel` | Stop a run attempt: reason (stopped by a person, budget, fenced, migrating), grace period. |
| P to W | `PermissionDecision` | Answer to a harness permission prompt (section 3.8). |
| P to W | `ToolResult` | Result of a proxied toolset call. Until tool routing exists, every call is answered with a non-retryable error that names the tool. |
| P to W | `WorkspaceCommand` | Prepare, checkpoint now, restore, migrate out, destroy. |
| P to W | `TerminalOpen`, `TerminalInput`, `TerminalResize`, `TerminalClose` | A PTY in a workspace (section 7.8) or for a harness's sign-in (section 10.4). |
| P to W | `Ack` | Highest contiguous event sequence durably stored, per run, and the ids of the `Signal` frames stored; the worker sends a `Signal` again on every connection until it is acknowledged. |
| P to W | `Drain`, `TokenRefresh` | Stop accepting new runs; new access token. |
| W to P | `RunStatus` | Phase changes of an attempt: preparing, restoring session, launching, running, ending, ended with the end report. |
| W to P | `EventBatch` | Durable transcript events with consecutive sequence numbers (section 11.1). |
| W to P | `DeltaBatch` | Ephemeral text and reasoning deltas for live display. Droppable. |
| W to P | `ToolCall` | A toolset call from the injected MCP server, to be executed by the operation registry. |
| W to P | `PermissionRequest` | A harness permission prompt that the local rules could not answer. |
| W to P | `SessionManifest` | The current list of session files with sizes and chunk hashes, after chunks are uploaded (section 6.2). |
| W to P | `CheckpointReady` | A workspace checkpoint uploaded: bundle hash, base reference, tree id. |
| W to P | `Signal` | A local event that is a trigger: a background command exited, a port opened. |
| W to P | `Inventory` | Capability or account presence changed. |
| W to P | `Heartbeat` | Load, free disk, running attempts. Every 15 seconds. |
| W to P | `CommandAck` | Commands applied, by the `command_id` that every platform-to-worker command carries in its envelope (section 4.5). |
| W to P | `Availability` | The host paused, resumed, or drained the worker (section 12.5), with the feature `availability.v1`. `Hello` carries the availability a connection starts with. |
| Both | `TerminalOutput`, `Unsupported`, `Close` | |

### 4.5 Delivery guarantees, flow control, and backpressure

**Events are delivered exactly once in effect.** The adapter assigns each durable event of a run attempt a consecutive sequence number and appends it to the spool before sending. The gateway stores a batch and its new high-water mark in one transaction and answers with `Ack`. A batch it could not store is left unacknowledged, and the worker sends events again when no acknowledgement has advanced for five seconds. The worker reports an attempt's end only once every event of the attempt is acknowledged, so the end is always the last thing stored for it. A batch that arrives twice is recognised by `(run_id, attempt, seq)` and dropped. The worker deletes spool segments only below the acknowledged mark. After a reconnect, `Welcome.runs` tells the worker where to resume sending. A batch that starts past the stored mark cannot come from an ordered connection, so the gateway treats it as a fault: it stores nothing past the gap, acknowledges the contiguous mark, and closes the connection with `protocol_error`; the worker reconnects and resumes from the mark that `Welcome` names.

**Backpressure reaches the harness.** Three bounded stages sit between the harness and Postgres:

1. The worker stops sending events for a run when 1,024 events or 4 MiB are unacknowledged (the limits come from `Welcome.limits`).
2. Events keep accumulating in the spool on disk while the connection is down or slow. The spool has a per-run cap (1 GiB by default).
3. When the cap is reached, the worker stops reading the harness's standard output. The pipe fills, the harness blocks on its next write, and the run pauses without losing anything. It continues when the platform catches up.

**Deltas are never allowed to cause backpressure.** A `DeltaBatch` is sent only when the socket's send queue is below a watermark; otherwise the worker keeps the latest accumulated text per open item and sends that when there is room. The durable event that completes an item always carries the full text, so a dropped delta costs smoothness, never content.

**Commands to the worker are at least once and idempotent.** Every platform-to-worker command is a row in `worker_command` with an id; the worker acknowledges by id and ignores an id it has already applied (it keeps the last 10,000 in its state database). A connection sends the unacknowledged rows of its worker once each, when a write wakes it and at least every two seconds otherwise, so a command queued on another replica arrives too; a new connection sends them all again. A steer or interrupt is `delivered` when the worker acknowledges its `Deliver`, and `accepted` when the harness's `steer.accepted` (or the `input` of an interrupt) is stored; until a worker has received it, an edit changes the queued frame and a cancel withdraws it.

**Blob transfers are content-addressed.** `PUT /worker/v1/blobs/{sha256}` uploads one raw chunk of at most 8 MiB, verified against the lowercase SHA-256 of its plaintext. A retry with the same content is safe. `HEAD` probes a chunk the worker already uploaded or has a manifest grant to read. A worker cannot probe another worker's uploads simply because both are in the same organization. `GET` requires a grant to read the chunk on the worker's current attempt or restore. Without a grant, `HEAD` and `GET` use the same response as for a missing chunk. Nothing references a chunk until its manifest is accepted.

The blob index and upload receipts are scoped by organization, as are backend object keys. An upload receipt helps retry an upload but does not grant a download. WP-03 leaves downloads disabled until the manifest layer (WP-13) wires its authorization check. Every object is sealed under its organization's data key between the SHA-256 check and the backend write, and opened before the read check (section 10.5); the index records the key version it was sealed under. Objects indexed as key version zero were stored as plaintext before encryption and stay readable.

### 4.6 Liveness, reconnect, and resume

- The worker sends a WebSocket ping every 15 seconds and a `Heartbeat` frame on the same cadence. The gateway marks a worker `offline` after 45 seconds of silence and records the time.
- The worker reconnects with exponential backoff from 1 to 60 seconds with full jitter, to any gateway replica. `worker.gateway_replica` is updated at `Welcome`; undelivered rows in `worker_command` are sent by whichever replica now holds the connection.
- **A disconnected worker keeps working.** Harness processes do not depend on the connection: model traffic goes straight to the provider, events go to the spool. Only toolset calls need the platform; the local MCP server holds such a call for up to 60 seconds and then returns a retryable error to the agent, which is told in its instructions to wait and try again.
- **Reconciliation at reconnect** is by comparison of two lists. The worker reports the attempts it still has; the platform answers each with `continue` (and the sequence to resume from), `fenced` (the run moved on without you: kill the process, keep the session files until told to delete them), or `unknown`. Attempts the platform expected and the worker did not list were lost in a worker restart; the orchestrator starts a new attempt, by preference on the same worker, where the session files and workspace still are (section 5.5).
- **Platform restart** is a reconnect from the worker's point of view. Nothing about a run lives only in the platform's memory.

## 5. Run lifecycle

Requirements: RUN-1 to RUN-11, RUN-16, RUN-17, TEAM-7, TEAM-9, TEAM-14 to TEAM-16, TEAM-21, TEAM-23, ISS-3 to ISS-6, ISS-9, ISS-15, GOV-9, D22, D24, D25, and the reliability line of PRD section 10. Decisions: ADR-0013 (orchestration), ADR-0014 (queue and locks), ADR-0036 (guards and recovery).

### 5.1 Vocabulary

| Term | Meaning |
| - | - |
| **Trigger** | A durable record that something happened which the assigned team should react to. Stored in `trigger`; consumed by exactly one run. |
| **Run** | One execution of a team on an issue, from the moment the team takes the issue to the moment the lead's turn ends. Stored in `run`. |
| **Attempt** | One placement of a run on a worker with an account. A run normally has one. It gets another when its worker is lost, or when it is moved. The attempt number is the fencing token. Stored in `run_attempt`. |
| **Wait** | A durable record of what a waiting issue is waiting for. When it resolves it produces a trigger. Stored in `wait`. |
| **Hold** | A stop or pause by a person, or a pause by a managing team on a scope below it. A held issue, team, project, or organization starts no runs until the hold is released. |

### 5.2 Triggers

| Kind | Produced by | Priority |
| - | - | - |
| `assignment` | An issue is assigned or reassigned to a team (ISS-4), by a person, by a team, or by the project's intake routing (ISS-17, D68) | P0 |
| `comment` | A comment or mention addressed to the assigned team on an issue with no active run (ISS-3). On the active issue a comment is a steering message instead (section 5.7). | P0 |
| `ask_answered` | A member answers a question, provides a secret, or completes a manual step (ISS-9) | P0 |
| `approval_decided` | An approval is granted or rejected (GOV-3) | P0 |
| `review_decided` | A reviewer approves a deliverable or requests changes (NCW-2) | P0 |
| `sub_issue` | A sub-issue finished or became blocked (ISS-6) | P0 |
| `timer` | A timer wait came due (RUN-9) | P0 |
| `command_exit` | A background command in the workspace exited (RUN-9) | P0 |
| `resume` | A person released a hold; a limit window reset; a budget was raised; a migration completed | P0 |
| `ci_result` | CI on the head commit of a pull request the issue owns: at once when a check fails, with the failing checks listed, and once every check has completed and passed; at most one per head commit, with the dedupe key `ci_result:<pull request>:<head sha>` whether a webhook or polling saw it (GIT-3, section 14.4) | P0 |
| `pr_review`, `pr_comment`, `pr_merged`, `pr_conflict` | GitHub events on a pull request the issue owns (GIT-3) | P1 |
| `webhook`, `routine` | Incoming webhook, routine firing (AUT-2) | P1 |
| `team_question` | A team is mentioned in a comment on an issue it is not assigned to (ISS-19, D68). It queues in the mentioned team's queue and starts a short run of its lead that answers in one comment, without the issue's lock or workspace; the asker's wait on the reply is woken by that comment | P1 |

Every trigger row has an actor (a member, a team, or the system), a payload, and a `dedupe_key`; inserting the same key twice is a no-op, which makes webhook redelivery and reconciler retries harmless. All triggers pending for an issue when a run starts are consumed together and rendered into one input message with one section per trigger, oldest first.

**Intake routing (D68, ISS-17, ISS-18).** A project with an intake team (`project.intake_team_id`) or routing rules (`routing_rule`) routes an issue at the moment it becomes ready for work without an assignee. The check runs in the transaction of each operation that can produce such an issue: creating an issue in an open status other than backlog with no assignee, moving an issue from backlog or a closed status to an open one, reopening a closed issue by a person's comment, and moving an issue into another project. A send-back (below) routes too. A person or a team that explicitly unassigns an issue is not overridden: it stays unassigned until one of those moments. Routing walks the project's rules in `position` order; a rule lists labels and matches when the issue carries any of them, ignoring case (a discipline is matched by the label with its name, since an issue type is a label, CTX-4). A rule whose team is archived is passed over, and an archived intake team counts as none. The first match assigns the issue to the rule's team, and with no match the issue is assigned to the intake team. That assignment is an ordinary one, in the same transaction: it sets the assignee, records how in `issue_assignment` (`rule`, with the rule's position and labels at the time, or `intake`), and inserts the usual `assignment` trigger, whose payload's `routing` says the same, so the run starts under the queue, the issue lock, and the guards of section 5.9 like any other. An issue created with an assignee, or kept in backlog, is not touched. When the project has rules, none matches, and there is no intake team, the issue carries the derived `unrouted` statement, with the action to assign it or set the project's intake, until the cause clears; a project with neither rules nor intake routes nothing and says nothing. A routed team that cannot run shows the same `blocked_reason` an ordinary assignment shows (ISS-15).

The intake team's lead gets the routing instruction at the head of its run input whenever the assignment trigger's `routing` is `intake` or `send_back`: route first, by reassigning the issue to a team of the project, splitting it into sub-issues (ISS-6), or doing it itself when it is its own kind of work. A team that received an issue it should not have sends it back with `issue.send_back`, open to members and to the toolset, where a team may send back only the issue assigned to it: one operation adds the comment, reassigns the issue to the intake team, which stops the current team's run, and inserts the assignment trigger with `routing: send_back` and the comment, so the intake lead reads the reason with the issue. It is refused when the project has no intake team, the issue is already with it, or the issue is closed. Every change of the assignee, by a person, a team, a rule, intake, or a send-back, is a row of `issue_assignment` with the actor; `issue.assignments` lists them and the issue carries its newest as `assigned_by`. The intake and its rules are read with `project_intake.get` and replaced as a whole with `project_intake.set`, at most 50 rules of 1 to 20 labels each, by owners and admins.

### 5.3 The team queue and the two locks

Two invariants come straight from D22 and are enforced by the database, not by code paths that could be bypassed:

```sql
-- at most one active run per team (TEAM-7)
CREATE UNIQUE INDEX run_one_active_per_team  ON run (team_id)  WHERE state <> 'ended';
-- at most one active run per issue: the execution lock (ISS-5)
CREATE UNIQUE INDEX run_one_active_per_issue ON run (issue_id) WHERE state <> 'ended';
```

There is no queue table. **The queue of a team is a query:** the issues assigned to the team that have at least one unconsumed trigger and no hold, ordered by priority and then by the age of their oldest pending trigger. Section 5.9 adds the caps of RUN-16 and, at P2, the fair start of TEAM-23.

The dispatcher is a reconciler that runs whenever a trigger is inserted, a run ends, or a hold is released, and on a slow periodic sweep as a safety net. For one team it does this in one transaction:

1. Lock the team row (`FOR UPDATE SKIP LOCKED`; if another dispatcher has it, do nothing).
2. Stop if the team is paused, or its project or organization is stopped (TEAM-9, GOV-9), or the team already has an active run.
3. Take the head of the queue. Stop if it is empty.
4. Check budgets for every scope the run would be charged to (section 13.2). If one is exhausted, record the block on the issue, raise a "needs you" item for whoever can raise the budget, and try the next issue.
5. Fix the run's **responsible member** (section 10.3).
6. Insert the run in state `queued`, mark the triggers consumed by it, and commit. The unique indexes make a concurrent duplicate fail rather than double-start.

**A waiting issue frees the team (D25).** The team is busy only while a run exists that has not ended. When a lead ends its turn, for whatever reason, the run ends, the indexes release, and the dispatcher takes the next issue. An issue that is waiting has `wait` rows, not a run. When one resolves it inserts a trigger and the issue is back in the queue at its priority. A trigger never preempts the active run of another issue.

**How the dispatcher finds work.** Tenant tables are confined to one organization, so the orchestrator does not scan them. `orchestration_due` holds one time per organization: when it next needs a look. It holds no organization data, and the application role cannot read or write it. Database triggers on `trigger` (insert), `wait` (insert, at its due time), `run` (ended, or asked to stop), and `hold` (released) move that time earlier through `orchestration_wake`, a function that touches only the calling tenant's row and sends a `NOTIFY` when the time is now. No code path can therefore forget to wake the dispatcher. Each replica's orchestrator wakes on the notification and every second. It claims due organizations by pushing their time to the end of a 30-second lease (`FOR UPDATE SKIP LOCKED`). For each one it then resolves due waits, dispatches every team that has pending triggers and no active run, places queued runs, and sends cancels. Last it sets the next due time: the earliest open wait, five seconds while a queued run has no worker, and a minute at the latest, which is the slow sweep. A crash in the middle leaves the organization due again when the lease ends, and a change made while it was claimed makes it due at once. The claim only spreads load. The team lock and the two indexes are what make dispatch correct, and the WP-05 test runs several dispatcher processes on one organization without the claim to show it.

**Placement and the worker.** After the dispatcher commits a run, the orchestrator asks the scheduler which worker takes it (`WorkerChooser`, WP-06; until then a stand-in that picks the team's own worker or any online worker of its pool). It then increments the attempt, moves the run to `starting`, and sends the assignment with the consumed triggers through `RunChannel` (the gateway's run frames, WP-07). An assignment the gateway could not send, because the worker is not connected, returns the run to `queued` with `worker_offline` and gives the attempt number back, since no worker ever saw it. Everything the worker says comes back through one call, `report_run(run, attempt, report)`, with three reports: `running`, `refused` with a blocked reason (W1's `disk_pressure` and `workspace_limit`, W4's `checkout_busy`, `checkout_dirty`, and `checkout_unfinished`, WP-09's `host_runtime_shared`, and `container_login_unsupported` for an oh-my-pi run on the worker's login in a container), and `ended` with an optional failure and the run's note. A report whose attempt is not the run's current one, or about a run that has ended, changes nothing.

**The run channel on the gateway** (WP-07). The run service implements `RunChannel`. Its `assign` answers `NotConnected` when the worker's status is not `online`, and writes nothing then. Otherwise, in one transaction, it records the attempt in `run_attempt` with the team session it continues, fences the older attempts that are still live, writes `run.started`, and puts the `Assign` in the worker's `worker_command` outbox. It returns once that commits; whichever gateway replica holds the worker's connection sends the frame. The assignment's input has one item per consumed trigger: a comment's text, the issue's title and description for an assignment, and the payload for any other trigger. Its workspace is the issue's, on the `host_dir` runtime. It carries no account choice, so the worker uses its default account for the harness; account choice and runtime belong to placement (WP-06). `cancel` queues one `Cancel` per attempt. The gateway turns status frames into reports: `running` when the harness runs; `refused` with the worker's blocked reason (`capacity` when it names none); and `ended`, whose failure is empty for a completed turn. An end at an account limit that names its reset time also registers a timer wait until then, so the run ends `waiting` and the issue wakes when the window opens. An attempt the worker lost across a restart is `refused` as `worker_offline` if the harness had not started, and `ended` with a failure if it had. A stored `command_exit` signal resolves the command waits on its `command_id`. Once the orchestrator has ended the run, `run.ended` records its outcome in the transcript.

**What a reader of the queue sees.** The queue, runs, waits, and holds follow the visibility of section 10.2, by the rule the issue operations use: a row about an issue the caller may not see is **left out, not redacted**, so neither its id nor its key reaches the caller. `team.queue` needs the team to be visible and lists only the entries whose issue is visible, numbered among themselves, so a gap in the positions cannot show that something is hidden. The queue's `state` stays the team's own (`running`, `held`, `ready`, `idle`), because whether a team the caller may see is busy is not an issue's content: a hidden active run shows as `running` with no `active_run`. `run.list` and `run.get` leave out runs on hidden issues, and `recovery.list` lists a run
only while its issue is visible. `wait.list` lists one issue's waits and `team.waits` those of every issue assigned to a team, each with its issue's key; both leave out waits on issues the caller may not see and blank `waited_issue_id` when the issue waited on is hidden. `hold.list` leaves out holds on hidden issues, teams, and projects. As built, an issue is visible when its project is, and a team only when its project is, so a visible team's queue holds no hidden issue today; the filter is there so that the queue keeps to the rule when per-member grants and private teams narrow issues further (IAM-4).

Reassignment (ISS-4): reassigning an issue that has an active run first stops that run with reason `reassigned`, then moves the issue. The new team gets an `assignment` trigger, and the issue lock makes it wait until the old run has ended. Unassigning an issue, assigning it to a member, or moving it to another project stops the run the same way. The session stays with the old team as a read-only record on the issue; the new team starts its own session and receives the issue's history as context (section 6.6).

### 5.4 State machine

```mermaid
stateDiagram-v2
  [*] --> queued: dispatcher takes the issue
  queued --> starting: scheduler places an attempt on a worker
  queued --> ended: stopped by a person, issue reassigned or closed
  starting --> running: harness accepted the input
  starting --> queued: attempt failed before the first step, retry placement
  starting --> ended: start failed for good
  running --> running: steer delivered and acknowledged
  running --> ending: lead's turn ended, or stop, or budget, or limit
  running --> queued: worker lost or migration, new attempt needed
  ending --> ended: final session sync and checkpoint acknowledged
  ending --> ended: grace period expired, worker unreachable
  ended --> [*]
```

| State | Meaning | Who moves it on |
| - | - | - |
| `queued` | The run exists and holds both locks, but has no live attempt. `blocked_reason` says why if it cannot be placed: `no_worker`, `worker_offline` (pinned to a worker that is away, or in the `shared` mode the worker that holds the issue's work), `harness_missing` (no worker it may use offers the team's harness at a version the team accepts), `account_missing`, `account_limited`, `capacity`. | Scheduler |
| `starting` | An attempt is assigned. The worker is preparing the workspace, restoring the session if it is not present locally, writing the roster and the MCP configuration, and launching the harness. | Worker, through `RunStatus` |
| `running` | The harness is working. Events flow. The current attempt's `worker_link` is `online` or `offline`; an offline link is a condition of the state, not a state. | Worker; orchestrator on lease expiry |
| `ending` | The turn is over or was cut. The worker performs the final session sync and a workspace checkpoint and sends the end report. | Worker; orchestrator on timeout |
| `ended` | Terminal. `outcome` is one of the five values of RUN-8. | |

**Outcomes** (RUN-8) and how each is decided. The lead declares the outcome by what it did through the toolset during the run; the orchestrator derives it when the turn ends, in this order:

| Outcome | Rule | Effect on the issue |
| - | - | - |
| `stopped` | A person stopped the run or ended it by force (section 5.9), a hold was placed, a guard held the issue, or a budget cut it. | A hold is set (a person's stop holds until a person resumes, RUN-11). For a budget stop the hold is on the exhausted scope. |
| `failed` | The harness exited with an error that is not a limit, the start failed after retries, or the attempt limit was reached. | Status `blocked`; a "needs you" item for the responsible member with the error. |
| `needs_you` | At least one ask or approval created in this run is still open (ISS-9). | Status `needs you`. The answer is a trigger. |
| `waiting` | At least one wait is open: a timer, a background command, a sub-issue, a deliverable in review, a pull request event, a limit window. The run names them (RUN-8). | Status unchanged, or `in review` if a deliverable was submitted (ISS-7). |
| `finished` | None of the above. The lead replied and declared nothing further. | Status unchanged unless the lead set it. A later comment is a new trigger. |

How the rules apply, as WP-05 built them:

- A wait on an ask or an approval counts as an open ask for `needs_you` until the ask and approval tables arrive (WP-20).
- `waiting` moves the issue to `in review` when one of the open waits is on a deliverable.
- `failed` moves the issue to `blocked`, and `needs_you` to `needs you`. Both happen only while the issue is open.
- When the dispatcher starts a run on an issue, an issue in `todo` or `blocked`, or in `needs you` with no ask or approval still open, moves to `in progress` (ISS-8, ISS-9: the answer clears the flag and work resumes). `in review` stays while its deliverable waits, `backlog` stays as a person set it, and `finished` leaves the status where the work put it: the lead or a person moves the issue on.
- A run asked to stop (`run.stop_reason`: `stopped`, `held`, `reassigned`, or `closed`) ends as `stopped` with that reason as its detail. A queued run, which no worker has, ends at once. A starting or running one moves to `ending`, the worker gets one cancel, and the run ends when the worker's end report arrives.
- Steering and interrupting comments the run never acknowledged are marked `converted` and each becomes a `comment` trigger (section 5.7).

The lead's final message of a turn is posted as the team's comment on the issue, because the chat with a team is the issue's conversation (D24, TEAM-14). The instructions Gremlet adds to every lead say so, and say that the run ends when the turn ends: to keep an issue moving without a person, register a wait.

### 5.5 Durability

**Platform restart.** Run, attempt, trigger, wait, and hold state is in Postgres and every transition is one transaction. The orchestrator's loops are reconcilers: each reads rows, compares them with what should be true, and acts idempotently. A restart loses in-flight HTTP requests and nothing else. Workers keep their harnesses running and spool events (section 4.6). This satisfies RUN-3 and the first half of the reliability requirement.

**Worker disconnect** (WRK-10). The attempt holds a lease that the worker's heartbeat renews. When the link drops:

- The run keeps its state, and its current attempt gets `worker_link = offline` and `worker_offline_since`; nothing else changes until the worker returns or the orchestrator acts. Clients show "worker offline since …". The worker, if it is alive, keeps working and spooling.
- If the worker comes back, reconciliation continues the attempt and replays the spool. Nothing was lost.
- If it does not come back, what happens depends on the worker's pool. On a **personal or pinned worker** the run waits indefinitely, as WRK-10 says; a person can move the issue (section 6.6). On a **pool marked replaceable** (the default for container and autoscaled pools) the orchestrator starts a new attempt elsewhere after the pool's grace period (10 minutes by default), restoring the session and the workspace from the platform's copy.

How WP-06 built it:

- **The lease is the worker's heartbeat.** A worker not heard from for 60 seconds (four heartbeats at the default interval) is marked offline and its current attempts get `worker_link = offline`, even when the gateway replica that held the connection died without saying so. The orchestrator checks this on every pass for the organization.
- **Pool settings** live in `worker_pool`: `replaceable` (false by default) and `grace_seconds` (600 by default), set with `worker_pool.set` and read with `worker_pool.list`. A pool without a row is not replaceable, so its runs wait. Container and autoscaled pools are not built yet, and nothing makes a pool replaceable on its own.
- **A lost attempt.** The worker must be offline, it must not have been heard from for longer than the grace period, and its link must have been offline that long. The worker must be shared, and in a replaceable pool, and not the team's target. When all of that holds, one transaction marks the attempt `lost` with `end_reason = worker_lost` and posts a notice on the run. It then returns a `starting` or `running` run to `queued` with no blocked reason, or ends an `ending` run. Placement runs later in the same pass and gives the run a new attempt. The old attempt is already fenced by then, because a `lost` attempt is never current again (section 5.6). Because passes come at least once a minute, a run moves at most a minute after its grace period ends.

**Worker restart or harness crash.** The attempt's process is gone but its session files and workspace are on disk. The worker reports the attempt as lost; the orchestrator creates the next attempt on the same worker. The adapter resumes the harness session and sends a fixed continuation message stating that the previous step was interrupted and may have been partly applied. This is "resumed from the last committed step" in the sense the harness defines: the last record the harness wrote to its session.

**What is not recoverable, stated plainly.** A step in flight when a machine dies is lost: a command that was running, a file half written. Work after the last workspace checkpoint (section 6.5) on a machine that never returns is lost. An external side effect performed just before the loss (a pushed commit, a sent message) may be repeated by the resumed agent; the continuation message warns it.

### 5.6 Leases and fencing

When a run is given a new attempt while the old worker may still be alive but unreachable, two harness processes could act for one issue. The attempt number prevents the platform from accepting both:

- Every frame about a run carries its attempt number. The gateway rejects events, toolset calls, session manifests, and checkpoints whose attempt is not the run's current one, and answers `fenced`. Usage reports are the exception: they are recorded, because the spending happened (section 5.9, AGT-19). As built, the attempt must be the run's current one, must still be live (not `fenced` or `lost`), and must have been placed on the worker that sends. The rule holds for event batches, phase reports, toolset calls, permission requests, and signals, and for session uploads and downloads through `attempt_holder`. Live deltas are dropped unless the sender holds the attempt, which is checked again every two seconds.
- An assignment whose attempt is no longer current and live when the gateway would send it is withdrawn from the outbox instead. Its secrets and its API key are read only at that moment and never stored with the command, so a worker that lost an attempt never receives them.
- Credentials the platform brokers for a run (git tokens, section 14.2; secrets fetched on demand) are minted per attempt and refused for a stale one.
- A fenced worker kills the process group and keeps the workspace and session files until the platform tells it to delete them, because they may be the only copy of work done while it was offline; a person can ask for them to be uploaded as a separate checkpoint.

Fencing cannot undo what a disconnected harness does directly to the outside world with credentials it already holds, for example a push with a token it obtained before the partition. Brokered tokens are short-lived (one hour for GitHub) to bound this.

### 5.7 Steering, interrupting, queueing, stopping

A message from a person to a team is always a comment on an issue (D24). What differs is how it is delivered. `POST /v1/issues/{id}/comments` takes a `delivery` field:

| Delivery | When allowed | What happens | Priority |
| - | - | - | - |
| `steer` (default while the issue has an active run) | Run is `running` | The platform sends `Deliver{mode: steer}`. The adapter hands the text to the harness so that it is read after the current step and the turn continues. The adapter emits `steer.accepted` when the harness has taken it; the comment shows "delivered". | P0 |
| `interrupt` | Run is `running` | `Deliver{mode: interrupt}`. The adapter stops the current step now, then gives the harness the text as the next input of the same run. | P0 |
| `queue` | Any | The comment becomes a `comment` trigger that is not delivered to the active run; it starts the next run on the issue. | P1 |
| `trigger` (default while the issue has no active run) | No active run | An ordinary `comment` trigger. | P0 |

How each harness implements steer and interrupt, and what the adapter does where a harness has no native steer, is in section 3.6. If a run ends before a steering message was acknowledged, the message converts to a trigger, so nothing a person wrote is ever dropped.

Triggers other than comments that arrive for the issue with the active run (a sub-issue finished, a command exited) are delivered the same way as a steer, as a system-authored message, and are consumed by that run.

**Chat entry points** (TEAM-14 to TEAM-16) are thin: "message the team" resolves to "comment on the team's active issue with `steer`" when there is one, and to "create an issue assigned to the team from this text" when there is none. The issue title is generated by the platform from the first message with a small model call if the organization configured one, and is otherwise the first line, editable later. "File as a new issue instead" is the same create call.

**Stop and pause** (RUN-11, TEAM-9, GOV-9). `Stop` on a run sends `Cancel`, ends it with outcome `stopped`, and sets a hold on the issue. `Pause` on an issue, a team, a project, or an organization sets a hold on that scope; its active runs are stopped the same way and nothing in the scope is dispatched. Holds are rows with an actor and a reason, released by a person with the right to release them. A managing team pauses an issue or a team below it with the same `hold.place`, decided by `subtree_allows(caller, target, 'run.pause')`, and the hold names it in `set_by_team_id`; it releases only a pause it placed itself, on a scope still below it (`run.resume`), and the hold names it in `released_by_team_id`. A team never releases a person's hold; a person may release a team's (US-18.5). A team's pause does not outlive its authority over what it paused: the change that takes the paused issue or team out from below the team (an assignment, a move of the issue to another project, a team move), and the dismissal or archiving of the team that placed it, releases the pause in the same transaction, with neither a member nor a team as the releaser. So that no team releases another's pause by moving the work, a team's `issue.assign`, `issue.move` or `issue.send_back` of an issue under another team's pause is refused with the same reason, unless the caller placed the pause or manages the team that did; a person's is not. While it stands, the reason the issue cannot run names the team that paused it. The global stop of GOV-9 is one row at organization scope. Any member may stop a run or pause an issue, a team, or a project they can see. Only owners and admins place or release the organization's hold, or release a budget's. A stop places a hold with reason `stopped` on the issue, and a pause places one with reason `paused`. `hold.release` gives a `resume` trigger to every issue whose run the hold stopped, and to a held issue itself. That issue rejoins its team's queue with the triggers that arrived while it was held. The orchestrator, not the operation, sends the cancel, so stopping needs nothing from the gateway in the API's process.

**Which comments are triggers.** A person's comment on an issue assigned to a team becomes a `comment` trigger unless it is a `steer` or `interrupt` for a run that is active, which the run takes instead. A steering message sent while no run is active is a trigger too, so it is never left undelivered. A trigger comment becomes `delivered` when a run consumes it, and `comment.run_id` records the run. Withdrawing a pending comment removes its trigger, and changing a pending comment's delivery re-applies the rule.

### 5.8 Timers, waits, and background commands

`wait` rows are created by toolset calls (`wait_timer`, `wait_command`, and implicitly by `issue_create` for another team, `deliverable_submit`, `ask_*`). A singleton sweep fires due timers every second by inserting triggers. A background command is started by the worker's supervisor outside the harness's process group, so it outlives the turn (RUN-9); its exit is a `Signal` frame that resolves the wait. If the worker restarts, running background commands are lost and each produces a `command_exit` trigger marked `lost`, so the team learns of it instead of waiting forever. Every wait has a maximum age (seven days by default) after which it resolves as timed out. The sweep locks due waits with `SKIP LOCKED`, resolves each one only if it is still open, and inserts its trigger with the dedupe key `wait:<id>`. Running it on several replicas at once resolves each wait once. A wait on another issue resolves when that issue closes or becomes `blocked` (ISS-6), and at once if it already has. Closing an issue stops its run (reason `closed`) and cancels its open waits. Asks, approvals, deliverables, and background commands resolve their waits through one call that names the kind and the reference. The trigger each wait produces is `timer`, `sub_issue`, `ask_answered`, `approval_decided`, `review_decided`, or `command_exit`.

### 5.9 Guards, stuck causes, and recovery without the worker (D63)

Requirements: RUN-16, RUN-17, TEAM-21, TEAM-23, ISS-15, AGT-1, AGT-19. Decision: ADR-0036.

The reconcilers of section 5.5 keep the platform's state consistent. They do not stop a team whose state is consistent but useless: one that wakes in a loop, retries a failing start forever, or waits on an issue that will never move. Five mechanisms do. Each lives in the dispatcher's transaction or in one shared function, so no client and no operation can go around it.

**One function says whether a team can run.** `runnable(team, issue)` returns nothing or a cause: `team_held`, `scope_held` (the issue, the project, or the organization), `budget_exhausted` (naming the budget), `account_limited` (with the earliest reset), `account_missing`, `no_worker`, `worker_offline`, `busy` (with the issue's place in the queue), or `capped` (with the moment the run caps below allow the next start). It reads the rows that steps 2 to 4 of the dispatcher (section 5.3) and the scheduler's `blocked_reason` (section 5.4) read, and the dispatcher calls it instead of repeating those checks. Its other consumers:

- **The assignment** (ISS-15). `issue.assign` and `issue.create` with an assignee return the cause with their result, in the interface, the API, and the toolset alike, and the issue's thread shows it as a derived status line, not a comment, so it goes away when the cause clears. Each cause maps to one action and the operation behind it (`hold.release`, `budget.raise`, the sign-in ask of AGT-4, worker pairing; for `worker_offline`, `relocation.start`, which moves the team's work off the worker that is away, and the statement names that worker and says the run also starts by itself when it is back). The action is offered to a principal allowed to call that operation; everyone else sees who is.
- **Stuck delegation** (TEAM-21). For every open `wait` on another issue (a sub-issue, or an issue filed for another team), a reconciler evaluates `runnable` for the waited-on issue and, when that issue is itself waiting on another, follows its waits, to a depth of 16 and refusing cycles. The cause it finds is stored on the waiting issue (`issue.stuck_cause` and `stuck_source_issue_id`). The reconciler runs when a hold, a budget, a limit, an account's presence, or a worker's state changes, and on the slow sweep. A cause that needs a person raises one `notification` per cause and member, keyed so that a second waiting issue joins the existing card instead of raising another. A cause that clears with time (`account_limited` with a known reset, `busy`) is shown and raises nothing. As built: the orchestrator evaluates the chain on each pass, after dispatch, nearest waited issue first, and an issue whose team can run it, or that has nothing queued, passes the search on to the issues it waits on. Issues carry the result as `stuck` (the issue the cause is on, named only to a caller who may see it, and the cause as `runnable` states it), and `team.queue` lists the team's stuck issues; `issue.get` evaluates it for the caller, so the action says whether the caller may take it. The card is the notification kind `stuck`, raised for the waiting issue's responsible member with the issue the cause is on as its reference; it does not push unless the member's rules name it, it names the issue the cause is on and the cause's statement only to a member who may read that issue (to anyone else it is `An issue you cannot see cannot run`, with the cause alone), it is settled when the waiting issue gets another responsible member and the next pass raises it for that member, it is resolved once no issue shows the cause any more, and the same cause later raises a new card.
- **The team page and the org chart rollups** read the same function, so they never disagree with the dispatcher.

**Caps and backoff** (RUN-16). Before the dispatcher inserts a run (section 5.3, step 6), it counts the runs started for the issue and for the team in the trailing window, using indexes on `run (issue_id, started_at)` and `run (team_id, started_at)`. At a cap it leaves the issue's triggers unconsumed and sets a timer for the moment the window allows another start, so the waiting triggers are delivered together then. A trigger whose actor is a member is never held by the cap. A start that fails, or a harness error the adapter classifies as transient (an overloaded or unreachable provider, a dropped connection), sets `run.not_before` by exponential backoff before the run returns to `queued`, and counts toward the attempt limit; the scheduler skips a run whose `not_before` is in the future. A limit with a reported reset stays the `limit` wait of section 13.4. As built: the values are `organization.settings.guards` (`issue_runs_per_hour`, `team_runs_per_hour`, `no_progress_runs`, `retry_initial_seconds`, `retry_max_seconds`, `attempt_limit`, set with `organization_settings.update`), and `team.settings.guards` narrows them, the smaller value holding. An issue at its cap keeps its triggers and the dispatcher tries the next one in the queue; at the team's cap it starts nothing; the orchestrator's next look is no later than the moment the window allows a start. A failed attempt that is retried (a start that failed before the harness ran, an end with `retryable`, or a limit without a reset; not an interrupt or a sign-in) returns the run to `queued` with `blocked_reason = backoff`, keeps its attempt number so the old attempt stays fenced, and adds one to `run.failed_attempts`; at the attempt limit it ends `failed`.

**No progress** (RUN-16). When a run ends, the orchestrator sets `run.made_progress`. It is true when the run changed the issue's status, wrote a comment, submitted a deliverable, created an issue, an ask, or an approval, or when the run-end checkpoint's tree differs from the previous one (section 6.5). A `run_report` note and a renewed timer leave it false. As built, the run's writes are read from the toolset's `tool_write` log (`comment.add`, `issue.update`, `issue.move`, `issue.send_back`, `issue.create`, `deliverable.submit`, the asks) and from the `deliverable`, `ask`, and `approval` rows of the run, and the tree from its `auto` or `run_end` checkpoints. A run that took a member's trigger (an assignment, a comment, an answer, a resume) is not counted against the issue, because the guard is for a team that wakes itself. When the issue's last N ended runs all have it false, not counting runs a person stopped, the same transaction places a `hold` on the issue with reason `no_progress` and raises one card for the responsible member. Releasing the hold resets the count. Because a hold stops dispatch, the guard works while nobody is watching, and it is never silent.

**No unbounded input on a command line** (AGT-1). The adapter contract (section 3.3) passes the trigger message, the issue's history, and the compiled context through the harness's protocol or a file in the run's meta directory, never as an argument or an environment variable. The contract test suite (AGT-14) includes a run whose input is larger than the operating system's argument limit.

**Ending a run without the worker** (RUN-17). `run.force_end` is an operation on the platform, not a command the worker must carry out. In one transaction it marks the current attempt `lost`; increments `run.current_attempt` without a placement, so the gateway fences whatever the old attempt still sends (section 5.6); moves the run to `ended` with outcome `stopped` and `outcome_detail = forced`; releases any `checkout_lease` the run held; places the hold a stop places (RUN-11); and writes an `audit_event`. When the old worker next connects, it gets the fenced answer, kills what it still runs, and offers the workspace state it holds as a separate checkpoint (section 5.6). On a shared checkout (WRK-26) the next writer on that worker waits until that is done; other workers are not affected. Every `hold` likewise has `hold.release` whatever placed it, gated only by the right to release that scope. A reconciler marks an issue `needs_recovery` when its run has been `starting` or `ending` longer than that state's timeout, or `running` with `worker_link = offline` past the pool's grace period, and the issue shows one card that offers `run.force_end`. A forced end deletes nothing on the platform: the session copy and the checkpoints stay as they were at the last sync. As built: `run.force_end` takes the input of `run.stop` and is open to whoever may stop the run; a queued run, which no worker holds, ends as `run.stop` ends it. The forced attempt gets `end_reason = forced` and the run a `run_forced` notice. The reconciler sets `run.needs_recovery_since` (cleared when the run ends or the condition clears) when the run has been `starting` or `ending` for 10 minutes, measured from `run.state_changed_at`, which a trigger keeps, or `running` with its worker offline past `worker_pool.grace_seconds` (600 when the pool has no row); issues show it as `needs_recovery`, and one `needs_recovery` notice is the card. A worker told its attempt is fenced stores what the workspace holds as a checkpoint of kind `leftover` for that attempt; the platform accepts it only from the worker that held the attempt, never makes it the workspace's latest checkpoint, and keeps it as long as a run-end checkpoint. Not built yet: on a shared checkout the next writer on that worker does not wait for the leftover.

**Accounting never blocks** (AGT-19). Budgets are incremented in the usage transaction (section 13.2), and nothing waits for a report. A run that ends without one has `run.usage_state = unknown`, and clients show its usage as unknown. A report that arrives later, from the worker's spool or after a forced end, is recorded with its original attempt and counted then; `(run_id, attempt, seq)` makes a replay harmless (section 4.5). Usage is the one kind of frame the gateway still accepts from a fenced attempt, because the spending it reports happened. No hold, dispatch, or resume reads `usage_state`. As built: `usage_state` is `pending` while the run goes on, `reported` once a usage event or an end report carrying usage is recorded, `unknown` when the run ended with neither, and `none` when it ended without any attempt; a trigger settles a pending run when it ends. A worker told that its attempt is fenced sends that attempt's unacknowledged usage events in one batch before it forgets the attempt. The platform counts them only for the run and attempt the batch names and only from the worker that held it, once per `(run_id, attempt, seq)`, and only within `LATE_USAGE_WINDOW` (7 days) of the run's end; it drops every other event of a fenced attempt. A fenced attempt's end report is not taken, so its totals beyond its usage events stay unknown.

**Fair ordering** (TEAM-23, P2). The team row counts its starts. Every fourth start, the dispatcher takes the issue whose oldest pending trigger is the oldest, instead of the head of the priority order.

## 6. Sessions

Requirements: AGT-8, RUN-6, WRK-11, WRK-12, TEAM-10, D19, and PRD section 12, risk 3. Decisions: ADR-0010 (session bundles), ADR-0011 (stable path), ADR-0012 (checkpoints).

### 6.1 What a session is, and what is stored

A **session** is the harness's memory of one issue for one team: the files the harness itself writes and reads to continue a conversation. Gremlet does not define their format and does not derive them from anything. **The harness's files are the source of truth for resuming; the transcript (section 11) is the source of truth for reading.** They are stored separately, and neither is rebuilt from the other in normal operation.

The set of files is the **session bundle**, defined per harness by the adapter's `session_layout`:

| Harness | In the bundle | Deliberately not in the bundle |
| - | - | - |
| Claude Code | `projects/<key>/<session>.jsonl`; `projects/<key>/<session>/subagents/*`; `projects/<key>/memory/`. `<key>` is fixed by Gremlet through `CLAUDE_CODE_PROJECT_DIR_NAME`, so the layout does not depend on the working directory. | File-edit checkpoints (`file-history/`), background-task output under the system temp directory, MCP logs. Gremlet's workspace checkpoints replace the first; the others are not needed to resume. |
| Codex CLI | The rollout file of the lead thread and of every subagent thread: `sessions/YYYY/MM/DD/rollout-<time>-<thread>.jsonl`. | The SQLite databases (rebuilt from the rollout on resume), the harness's own message queue, its memory and goals databases. |
| oh-my-pi | The session journal, its artifacts directory (one transcript per subagent), and the content-addressed blobs the journal references. The session directory is given with `--session-dir` and lives in the session's meta directory, outside the account home. Each transcript's first line is a title slot oh-my-pi rewrites in place, and a move rewrites the journal's header, so the layout declares no file append-only. | `agent.db` (credentials and caches), history and title databases, the daemon's cache. |

Section 20.9 switches harnesses' own memory off where a switch exists (Claude Code's `memory/` above included); team memory is Gremlet's, on the platform (D48).

No bundle ever contains a credential. For Claude Code and Codex the bundle's files live inside the account home, next to the login; the layout names files individually, and the sync never reads anything it does not name.

### 6.2 Continuous sync

```mermaid
sequenceDiagram
  participant H as Harness
  participant W as Worker: session sync
  participant P as Platform
  participant O as Object storage
  H->>H: appends to its session files
  W->>W: on each completed item, debounced 2 s: stat the bundle's files
  W->>W: split changed files into 1 MiB chunks, hash each
  loop each chunk the platform does not have
    W->>P: HEAD then PUT /worker/v1/blobs/{sha256}
    P->>O: encrypt with the organization's key, store
  end
  W->>P: SessionManifest {session, attempt, version n+1, files: path, size, mode, chunk hashes}
  P->>P: verify every chunk exists and was uploaded for this organization, store manifest, advance session.manifest_version
  P-->>W: Ack
```

- **Chunks, not files.** Session files grow by appending, so between two syncs only the last chunk of a file changes and new chunks are added. A file that is rewritten (oh-my-pi rewrites its first line and occasionally compacts) simply produces different chunk hashes; correctness never depends on append-only behaviour, only efficiency does.
- **Line-delimited files are cut at the last newline** before hashing, so a manifest never captures half a record that the harness was writing at that instant.
- **A manifest is atomic.** The platform's copy of a session is always exactly some manifest: a set of files that existed together on the worker. A crash between chunk uploads leaves unreferenced chunks, which garbage collection removes.
- **Cadence.** After every completed item while a run is active, debounced to one sync per two seconds; and a final sync when the run ends, which the worker performs before it reports the run ended (state `ending`, section 5.4). What can be lost when a machine dies is at most the last two seconds of a harness's writing, and that step is repeated on resume.
- **Encryption** (AGT-8). Chunks are encrypted on the platform with a key derived from the organization's data key (section 10.5). They travel to the platform over TLS. End-to-end encryption that hides sessions from the platform is not attempted: the platform displays the same content as the transcript.
- **Size.** A long session is tens of megabytes; with chunk deduplication the upload per sync is one partial chunk. Manifests keep the last five versions for rollback; older chunks no longer referenced are collected.

### 6.3 Which copy is current

The worker records, per session, the last manifest version it uploaded or restored. When an attempt starts:

| Local files | Platform manifest | Action |
| - | - | - |
| Present, local version equals the platform's | | Resume locally. This is the normal case: same worker as last time. |
| Present, local version older | Newer (the issue ran elsewhere since) | Move the local files aside, restore from the platform. |
| Absent | Present | Restore from the platform (new worker, or a cleaned one). |
| Present, never fully synced (the worker was fenced or offline when the run moved on) | Does not include them | Keep them aside, restore from the platform, tell the platform a divergent copy exists; a person may ask for it. |
| Absent | Absent | New session. |

The platform's manifest always wins. A worker never resumes from files the platform has not acknowledged if the platform has something newer, because another worker may have continued the issue in between.

### 6.4 Restore on another worker

Restoring is the adapter's `import_session`, and it uses each harness's own facility for moving a session, not text substitution by Gremlet:

| Harness | Import | What the harness does about the new location |
| - | - | - |
| Claude Code | Write the files under `projects/<key>/` in the target account home; launch with `--resume <session>` and `--system-prompt-snapshot off`. | Finds the session by id whatever the directory, and adds an "environment update" to the next message naming the new and old working directories. |
| Codex CLI | Write each rollout file under `sessions/YYYY/MM/DD/` in the target `CODEX_HOME` with its original name; `thread/resume {threadId, cwd: <new root>}`. | Rebuilds its index from the file and records the new `cwd`. |
| oh-my-pi | Assemble the bundle into oh-my-pi's own pack archive and run `omp session unpack <archive> --cwd <new root>`; resume with `--session-dir`. | Rewrites the header's working directory and appends a notice the model sees: the session arrived from the old path at the new one. |

The first input of the first run after a restore also carries Gremlet's own notice: the workspace moved from the old root to the new root, files are at the same relative paths, and any absolute path in earlier messages must be re-based. This is the same text for every harness.

Spike test S6 ran exactly this between macOS (one user, root under the home directory) and a Linux container (another user, `/workspace`), in both directions, on all three harnesses: the lead recalled the earlier turns without tools, a subagent was called again, a shell edit landed at the new path, no tool call used the old root, and the restored files were afterwards only appended to. Gremlet rewrote nothing inside a session file; the only rewrites were oh-my-pi's own (the journal header's directory and its "arrived" entry) and, for oh-my-pi, moving the unpacked journal from the account home into the run's session directory ([spike-results.md](research/spike-results.md), section 4).

**A run that died in the middle of a tool call** leaves a tool call without a result in the session. Each harness closes it on resume by itself (oh-my-pi inserts "No result provided"), and a model can read that as unfinished work and run the call again: in the spike, Haiku 5.5 on oh-my-pi repeated a killed command although the next prompt said not to. When the worker resumes a session whose last attempt did not end cleanly, the adapter therefore closes every dangling tool call itself, where the harness allows it, with an explicit result ("interrupted: the process ended before this call finished; do not repeat it unless the task still needs it"), and the resume input says the same.

Before a restore, the scheduler checks what the target needs: the same harness at a version the adapter supports and not older than the one that wrote the session; a credential for the harness there, the target's login or the organization's key (section 10.4); and a workspace, restored from the latest checkpoint (section 6.5).

### 6.5 Workspace checkpoints (WRK-11)

A session without its workspace is a memory of files that are not there. Uncommitted work is captured by the checkpointer (ADR-0012):

- Next to each workspace, outside it, the worker keeps a **shadow git directory** whose work tree is the workspace root. A checkpoint runs `git add -A` into the shadow repository's own index (honouring the workspace's ignore files plus Gremlet's own excludes), writes a commit, and uploads an incremental `git bundle` from the previous checkpoint in chunks (section 4.5). The agent's own git state (index, branch, stash) is never touched.
- For repository workspaces the shadow repository borrows objects from the worktree's repository through git alternates, so only new content is stored, and the checkpoint records for each worktree its branch, its head, and any commits the remote does not have yet; those commits are included in the bundle.
- Plain folders (NCW-1) work identically: the shadow repository is simply the only one.
- **When**: after tool results while the tree is dirty, at most every 30 seconds; at the end of every run; before a move. "Continuously" in WRK-11 is implemented as "within 30 seconds".
- **What is not captured**: ignored files (dependencies, build output, which the project's setup recreates, WRK-13), files above a size limit (50 MiB by default; listed in the checkpoint as skipped and shown before a move), running processes, and anything outside the workspace root.
- **Restore**: create the workspace from the repository's remote as usual, fetch the checkpoint bundle, recreate local branches and unpushed commits, then check the checkpoint's tree out over the work tree. For a container, into the workspace volume.
- Git hooks never run during any of this (section 15, T2).

**An issue's changes (WP-21, as built).** A checkpoint is for restoring, so it is not what a person reads. At the end of every run of a writing team, after the run-end checkpoint and before the run is reported ended, the worker also reports what the run changed. It sends `WorkspaceChanges` with `POST /worker/v1/workspaces/{workspace_id}/changes`. The platform keeps the report, so a person reads an issue's changes while the worker is offline, after the checkout was parked, or after the workspace was released.

- **What is in it.** For each checkout of the workspace:
  - its path relative to the workspace root, its branch, and the base it was made from;
  - `base_sha`, the merge base of the head with that base; a clone made outside the mirror has no remote branches, so the commit its branch was made at stands in;
  - the head, and the remote branch's head as the worker's mirror saw it (`pushed_sha`);
  - the commits from the base to the head, at most 200;
  - two lists of files: committed (base to head) and uncommitted (staged, unstaged, and untracked; ignored files are left out). Each list holds at most 1,000 files, and each file carries its status, its lines added and removed, and its diff state.

  File paths are relative to their checkout. That is also where an agent of a one-checkout workspace starts (section 7.2).
- **Diffs, bounded.** A file's diff is kept when it fits:
  - at most 256 KiB for the file;
  - at most 4 MiB of diff text for the report;
  - at most 300 diffs for a list.

  Otherwise the file says why there is no diff: `too_large`, `binary`, or `not_stored`, which means the report's limits were reached before that file. The worker runs git with the checkout's own configuration disarmed: no hooks, no fsmonitor, no external diff or text conversion, and no lazy fetch. That configuration is the agent's to write.
- **Who may report.** A report is accepted only from the worker that holds the workspace and the run's current attempt. A second report from the same attempt replaces the first, and an issue keeps its newest 20 reports, whichever team made them: an issue that routing hands to another team between runs keeps them. A report is what the tree held when the run ended, so a background command that runs on afterwards shows in the next run's report. Reader copies report nothing, because a read-access team changes nothing. A parked checkout reads as `held` and shows the last report.
- **Reading.** `issue.changes` returns the latest report or a given run's. It lists every kept report, and names on each commit the run whose report first listed it. `issue.change_diff` returns one file's diff, and `issue.change_document` returns a document file's two texts, before and after, from the content store, so that a client can render what changed in any document the report lists, not only one submitted as a deliverable. All three are open to anyone who may read the issue.
- **Storage.** The tables `workspace_change` (the lists, as JSON) and `workspace_change_diff` (one row per stored diff) are added by migration 20261201350000.
- **Not built yet.** There is no report at checkpoints during a run. The pull request, its merge state, and its checks arrive with WP-27.

### 6.6 Moving an issue or a whole team (WRK-12, TEAM-10)

A move takes a team (every open issue of it, and its later runs) or one issue to a worker or a pool. Its operations are `relocation.preflight`, `relocation.start`, `relocation.get`, `relocation.list` and `relocation.cancel`, named apart from `issue.move` (another project) and `team.move` (whom a team reports to). Owners and admins move any team's work; a member moves the work of a team they are responsible for, and one issue they are responsible for, never its whole team. A member who may move an issue only as its responsible member chooses only where its team's runs already go (the team's worker or pool, or its project's default pool, or any target when neither names one): `issue.create` makes its creator the responsible member, so without that limit any member who sees a team could pull its run, and the run's secrets, onto a machine they chose. Whoever starts a move does so under the same target rules (another member's personal worker only for its owner or a manager), and may cancel it. A team asks for a move through an ask, never makes one (MCP-5).

```mermaid
sequenceDiagram
  participant M as Member
  participant O as Orchestrator
  participant A as Worker A (source)
  participant B as Worker B (target)
  M->>O: relocation.start {team or issue, worker or pool}
  O->>O: preflight: the placement rules let the team's runs go to B, B has the harness and a credential
  opt B has no credential for the team's harness
    O->>O: wait, with an ask to whoever can sign B in or set the organization's key
  end
  O->>B: prefetch the project's repositories, while the runs go on on A
  B->>O: fetched
  O->>O: moving hold on the team or issue: no new runs, sessions moving
  alt a run is active
    O->>A: Cancel {reason: moving}
    A->>O: final session sync, run attempt ended
  end
  alt worker A is connected
    O->>A: WorkspaceCommand checkpoint, per issue
    A->>O: checkpoint stored, command acknowledged
  else worker A is away
    O->>O: use the last checkpoint, record what may be missing
  end
  O->>O: set the target, sessions active again, workspaces released from A
  O->>O: release the hold, insert a resume trigger where a run was stopped
  B->>O: the next run restores the session and the workspace (6.4, 6.5) and reaches running
  O->>A: DestroyWorkspace, once B restored the issue or SOURCE_COPY_KEPT after the cut-over
```

- **The target is one the placement rules already allow.** The preflight places the team's queued runs, or a stand-in run when there is none, against the target with the scheduler's own rules (section 7.4) and names each cause with the action that clears it: no credential for the harness, the harness missing, the worker away, a shared worker without containers, a target the rules do not let the team use. A personal worker is a target only for its owner, or an owner or admin; and it still takes only its owner's runs. A pool needs at least one worker that passes every check; the placement rules then choose a worker of it for each run.
- **A missing credential waits, everything else refuses.** When the only cause is a missing credential the move starts in `waiting_credential`, with a manual-step ask on an issue that moves to whoever can sign the target in (section 10.4, D67) or set the organization's key. It goes on by itself as soon as a credential is there, and `relocation.cancel` ends it while it waits or fetches. Any other cause refuses `relocation.start` with that cause. One move at a time per team, and one per issue: an issue a move's cut-over took is refused by a second move, whichever team has it now. Partial unique indexes enforce both (one unfinished move per team, one unfinished move of an issue alone, and one live `relocation_issue` row per issue); the checks before them only word the refusal.
- **Fetch first, then cut over.** While the issues keep running on the source, the target fetches the project's repositories (section 7.7); a pool fetches on every connected worker that passes. The cut-over begins only once they are there, and only if the target still passes the preflight's checks then; when it does not, the move fails before the hold is placed, nothing stops, and the move's `detail` says why.
- **The cut-over.** A hold with reason `moving` stops the runs it covers and cannot be released by hand. For each issue the orchestrator waits for its stopped run to end, then has its connected source checkpoint the workspace and waits for the acknowledgement, up to ten minutes; a source that is away, or does not answer in time, moves the issue with its last checkpoint, and the move records in `missing` what the platform's copies lack. The wait for a stopped run is bounded the same way: ten minutes after the cut-over began, the run's attempt is marked lost, a connected source is sent a cancel for it at once, and the issue moves with its last checkpoint. Both windows are measured by the database's clock. Until then the refusals of `hold.release` and `relocation.cancel` name `run.force_end`, which ends a stopped run sooner. A cut-over whose step keeps failing has a way out by hand: an owner or admin calls `relocation.cancel` with `force`, and the move fails as a whole, as below; an issue still pending is marked failed with why. A checkout in the middle of a merge, rebase, cherry-pick or revert (`CheckpointReady.git_operation`) cannot move: the preflight names it, and at the cut-over it fails the move as a whole. A team's move takes all its issues or none: when one issue fails, nothing changes place, the `moving` hold goes, every stopped run gets a resume trigger and goes on where it was, and the move's `detail` says so, lists each failed issue by its key with its worker, and says how to go on: once each cause is cleared, move the team again, or move an issue on its own, which then keeps that worker or pool as its own target. Nothing retries by itself. A worker that negotiated protocol 1.0 never sends the field, so its checkpoints store the operation as `unknown`; the minor is read from the worker's current connection, and a connection that recorded none counts as 1.0. While the source is connected, an unknown operation takes the same branch as a named one: the preflight names `git_operation`, and at the cut-over the issue fails the move, until that worker is updated and checkpoints again. When the source is away it blocks nothing, since moving work off a worker that is gone is what a move is most for: the preflight's `notice` for the issue says the state of git on the source is not known, the issue moves with its last checkpoint, `missing` says so, and the source keeps its copy for the whole `SOURCE_COPY_KEPT` (`source_newer`). The operation is the worker's own report, which the gateway checks only against that list; it protects the source's own unfinished work from a move, and nothing relies on it for safety. An issue the cut-over took is held for every team until the move is done or failed, whatever path changed its team or project since: dispatch starts nothing for it, and `issue.assign` is not refused but returns that cause, as it returns the other reasons a team cannot run (ISS-15). Each move advances in a transaction of its own, and each source copy is released in one of its own: a step that fails is noted on the move and tried again on the next pass, and never stops the orchestrator's pass.
- **Done, or failed as a whole.** When every issue is checkpointed the target is set (the team's, or the issue's own), the sessions are active again, the source no longer holds the workspaces, the hold goes, and each stopped run gets a resume trigger, a run the hold ended while it was still queued included. Its next run restores the same session and the workspace from the move's checkpoint, as any run placed on another worker does (6.4, 6.5). A failed move changes no place: the hold goes and the runs resume where they were.
- **An issue's own target** stays until a later move, or until the issue is reassigned to another team, which clears it; closing the issue keeps it. The issue read shows it. Moving the issue on its own to the worker or pool its team runs on clears its own target, so it follows its team again; a team's move clears the own target of every issue of the team. A move is refused as `already_there` only when the issue's workspace and the worker or pool it runs on (its own target, or its team's) are both there already.
- **How causes read.** Each cause's `text` names the worker or pool and each issue by its key, and names no operation; the operation that clears it is the blocker's `action`. `already_moving` carries the move under way as `relocation_id`. `actors` says who can clear a cause on this target: the owner for a personal worker, owners and admins for a shared worker, a pool, or the organization's key.
- **The source copy is a safety net, never read again.** The source keeps its copy of each moved issue until the target has restored it (a run of it reaches running on another worker) or for `SOURCE_COPY_KEPT` (7 days) after the cut-over, whichever comes first, by the database's clock; then it gets `DestroyWorkspace`. Once a run of the issue went back to the source after a move, what the source holds is no longer that move's copy but the issue's ordinary workspace on that worker (`source_copy: handed_over`): closing the issue deletes it, even after the issue left that worker without a move, unless a later move off that worker keeps it, which then deletes it in its own time. Removing the worker ends it the way it ends that worker's other workspaces: a removed worker gets no more commands (section 4.2). An issue that moved with its last checkpoint, because its source was away or did not checkpoint in time, may have newer work on the source: that copy is kept for the whole `SOURCE_COPY_KEPT` whatever the target does, the move's notice and `relocation.get` say so and until when (`source_newer`, `source_kept_until`), and a checkpoint that source sends for the issue meanwhile is stored as a `leftover`, which no run restores by itself. `relocation.get` shows, per issue, whether its source still holds a copy.
- **What travels and what stays.** Commits including unpushed ones, staged, unstaged and untracked files, as of the cut-over's checkpoint, and the team's session of each issue travel. Ignored files (dependencies and build output, which the project's setup recreates), files above the checkpoint size limit, files outside the workspace, and running processes stay. A target worker's owner can read everything a run on that worker can: the restored workspace and the team's session files of each moved issue, and what later runs write there.
- **Configuration follows** because it was never on the worker: the roster, instructions, and permissions are written by the adapter at every launch.
- **Moving between isolation levels** (laptop worktree to server container) is a change of workspace root, handled by 6.4 and 6.7.
- **Reassigning an issue to another team** is not a move. The new team has its own session, possibly on another harness. It starts with the issue, its comments, its deliverables, and a digest of the previous team's transcript as context; the previous session stays on the issue, readable, not resumable by the new team.

### 6.7 The stable-path problem

Harness sessions contain absolute paths: in the recorded working directory, in tool inputs and outputs, sometimes in the system prompt. The PRD's risk table proposes mounting workspaces "at the same path on every worker". The research changes the picture in three ways.

1. **Lookup by path is not a problem any more.** Each harness can be given a layout that does not depend on the working directory (a fixed project key for Claude Code, lookup by thread id for Codex, an explicit session directory for oh-my-pi), and each resumed a session from a different directory in the hands-on tests.
2. **Each harness has its own way to tell the model the directory changed** (section 6.4). Gremlet uses those and adds its own notice. It does **not** rewrite paths inside session files: the files contain signed and encrypted blocks that must stay byte-exact, and a rewritten history is one the harness's vendor never tested.
3. **Old absolute paths remain in the history.** The model may try an old path once, fail, and correct itself. This is a quality cost, not a correctness failure, and it is paid only when the root actually changes.

The design therefore has two regimes:

| Workspace kind | Workspace root | Effect on a move |
| - | - | - |
| Container, pod, microVM | Always `/workspace`; the account home and meta directory also at fixed paths | No path changes at all between any two such workers. This is the PRD's "same path on every worker", and it holds wherever Gremlet controls the filesystem. |
| Host directory on a personal computer | `<worker root>/ws/<issue>`, which differs per machine and per user, or the member's own checkout | The root changes on a move to or from this kind. Handled by the harness's relocation plus the notice. |

A fixed path on personal computers was considered and rejected: there is no directory that exists, is writable without administrator rights, and has the same absolute name on macOS, Linux, and Windows; and WRK-20 explicitly lets an agent work in the member's own checkout, whose path Gremlet does not choose. An operator who wants identical paths on machines they administer can set the same `worker root` everywhere. This is PRD note N-8.

**What spike test S6 proved, and what it did not** (section 17.1, [spike-results.md](research/spike-results.md)):

- **Proven:** restore across operating systems, users, and home directories, in both directions, on all three harnesses, with the provider accepting the moved session's signed and encrypted reasoning on the same account (separate sign-ins on each machine). oh-my-pi also resumed a session between two roots on one machine, and a session begun on its OpenAI login continued on its Anthropic login.
- **Not proven:** resuming under **another account** of the same provider (which a move to a worker with another login needs). If a provider refuses, the adapter's fallback is the harness's own repair path where one exists (Codex `thread/fork`, oh-my-pi's strip option), and otherwise a seeded new session.
- **Not relied on:** reviving a subagent that was mid-task when the session moved. A move cuts the run at a step boundary and running subagents are reported to the lead as interrupted.

**The fallback that always exists** is a new session seeded from the platform's transcript: the issue, its conversation, the deliverables, and a digest of what the agents did. It loses the harness's exact memory and keeps the work. The same mechanism serves reassignment, a session whose bundle has passed retention, and a harness version that can no longer read an old session. The owner accepted this fallback as a way to continue when a harness cannot resume a moved session (D32). Whenever an issue continues in a seeded session instead of its own, the run records a `notice` event with code `session_reseeded` and the reason, and from that point the issue's conversation and the full-session view show that the team is working from a summary, not from its earlier memory. A move's preflight says in advance when it will have to do this. The platform sends the seed (`SessionRef.seed`) with every assignment of a session that has begun to a worker that does not hold it. A session has begun when it has a stored copy or a harness session id, or, with neither, when an attempt of it stored an event; with neither, the worker that holds it is the one its newest such attempt ran on. Otherwise a worker holds a session when it is the session's home, the worker that last stored the copy or ended an attempt of the session, and, where a copy is stored, when it wrote that copy itself, which is read from the manifest row of the session's current version (`session_manifest.worker_id`). A move does not change the home: its target becomes the home only once it has run the session or stored its copy, so the first run a move places there carries the seed, and so does the first run after a team's target was changed without a move. With the seed the worker falls back inside the same attempt when the copy is corrupt, is refused by the shape check, or fails the adapter's import, and also when the harness itself refuses to resume the session, whether its copy was restored or no copy was ever stored, as after a source whose final sync failed. In that last case the worker still asks the harness to resume the session id it was handed and falls back on the refusal, because only the harness can say whether it has the session: two workers under one user share the harness's own store, and there the resume succeeds. An adapter reports that refusal in one of two ways: its start fails with `ResumeRefused` (Codex, whose app-server answers `thread/resume` with an error), or, for a harness that only says so once its process is up, the run's first and only output is its end with the code `resume_refused` (Claude Code's startup error for a session it does not have). oh-my-pi's refusal is not mapped: it could not be produced, so its text is not known. The fallback therefore does not depend on knowing a harness's words. When a worker that does not hold the session asks its harness to resume it and the harness fails before it produces any output, with an error that names no refusal, the attempt ends with that error, which may be tried again, the worker remembers the harness session it asked for, and the next attempt on that worker does not ask again: it starts from the seed, and its notice carries what the launch said. One failed launch is allowed to pass, for every harness alike, because a failure that passes should not cost a session its memory at the first try; a second one on the same worker is taken for a session that cannot be resumed there. Such an attempt leaves the session as it found it: the worker stores no copy and reports no harness session, because either would make it the worker that holds a session its harness never ran. The same failure on the worker that holds the session is sent no seed and stays a launch failure. A worker that is handed a seed and no harness session, and has none of its own, has nothing to ask its harness for and starts from the seed at once, with the notice saying so: that is a session whose worker went away before it reported a harness session, which the platform knows by the events of the session's attempts (the newest attempt that stored an event ran on another worker) and by nothing else. In each case the worker gives the copy up: it starts the harness without a session to resume, puts the seed before the run's input, and its first sync stores the new session as the version after the one it could not resume. A failure that may pass (the platform unreachable, a disk error on the worker) ends the attempt as retryable, as before, and so does a failed restore on the worker that stored the copy itself, which is sent no seed.

## 7. Workspaces and isolation

Requirements: WRK-6, WRK-7, WRK-9, WRK-13, WRK-18, WRK-20, WRK-22 to WRK-26, RUN-7, NCW-1, and the isolation line of PRD section 10. Decisions: ADR-0021, ADR-0035 (workspace policy).

### 7.1 The workspace runtime interface

A workspace is one issue's working directory plus its processes, kept across the issue's runs (RUN-7). The worker reaches every kind of workspace through one trait, so the supervisor, the adapters, the checkpointer, and the terminal do not care which kind they have:

```rust
#[async_trait]
pub trait WorkspaceRuntime: Send + Sync {
    /// Create the workspace if it does not exist; idempotent.
    async fn ensure(&self, spec: &WorkspaceSpec) -> Result<WorkspaceHandle>;
    /// Start a process inside the workspace with the given argv, env, and cwd.
    async fn spawn(&self, ws: &WorkspaceHandle, cmd: ProcessSpec) -> Result<Box<dyn ChildProcess>>;
    /// The path of the workspace root as the harness sees it, and as the worker sees it.
    fn paths(&self, ws: &WorkspaceHandle) -> WorkspacePaths; // { inside: PathBuf, outside: PathBuf }
    /// Stop processes and release compute; keep the files.
    async fn suspend(&self, ws: &WorkspaceHandle) -> Result<()>;
    /// Delete everything.
    async fn destroy(&self, ws: &WorkspaceHandle) -> Result<()>;
    fn isolation(&self) -> IsolationLevel; // HostDir | Container | MicroVm
}
```

`ChildProcess` gives piped standard streams or a PTY, a way to signal the whole process group, and the exit status. Everything above this trait is identical for all isolation levels.

| Runtime | Isolation | Default on | Priority |
| - | - | - | - |
| `HostDir` | A directory on the host: a git worktree or a plain folder. Processes run as the worker's OS user. | Personal computers | P0 |
| `Docker` | One container per workspace through the Docker Engine API (`bollard`); works with Docker and with Podman's compatible socket. | Servers | P0 |
| `Pod` | The worker itself runs inside the isolated unit (single-workspace mode). | Kubernetes, cloud VMs | P1 |
| `MicroVm` | Firecracker or Kata through the same trait. | Opt-in | P2 |

### 7.2 Host directories: worktree and plain folder

Layout under the worker's root (`~/.gremlet/worker` by default, configurable):

```text
<root>/
  repos/<repo-id>.git            bare mirror of each repository, shared by all workspaces
  ws/<issue-id>/                 the workspace root the harness runs in
    <repo-name>/                 one git worktree per project repository
    drive/                       the Drives in scope, synchronized (section 8.8, Appendix A)
  meta/<issue-id>/               outside the workspace: shadow git dir, harness run files, logs
  homes/<harness>/               a harness config root of Gremlet's own where the harness can keep
                                 its login apart (section 10.4); Codex links its login files here
  spool/  state.db  logs/
```

- **Git projects.** The worker keeps one bare mirror per repository and adds a worktree per issue on a branch named from the issue (`gremlet/<issue-key>-<slug>` by default, configurable per project). Many issues share one object store, so a new workspace costs a checkout, not a clone. A project with several repositories gets one worktree per repository under the same workspace root. A session starts in the workspace's checkout when there is exactly one, because a harness's own git tools work on their working directory, and in the workspace root otherwise. A link to a member's existing checkout (section 7.7) does not count, because a harness started through it would read the instruction files above the member's own directory; the workspace's terminal opens in the same place. A read-access team's run of one repository starts in its reader copy, linked or bound, the same way. Background commands the session's agents start begin there too. The choice is made when the session is created and kept with it, in the worker's meta directory and in the session bundle's origin, so a resumed or moved session starts where it began, and a session created in the root before the choice was kept stays there.
- **Plain folder** (NCW-1). A project without a repository gets an empty directory with its Drives synchronized into it. Nothing else differs.
- **The member's existing checkout** (WRK-20, P1). The worktree is added to the member's own repository instead of the mirror, so the member sees the agent's branch locally. Gremlet never works directly in the member's checked-out tree unless the member asks for it for one issue.
- **Sub-issues** get their own workspace by default; "share the parent's" (RUN-7) is allowed only when both issues are assigned to the same team, because two teams can be active at once and one workspace must never have two harnesses writing to it.

**What host-directory isolation is and is not.** It separates issues from each other by directory and branch. It does not confine the agent: the harness runs as the member's OS user and can read anything that user can. This is why PRD section 10 limits it to personal workers, and why the scheduler places a run on a `HostDir` workspace only when the worker is personal and the run's responsible member is its owner or a member the owner shared it with. The owner accepted the lack of confinement there (D34): pairing a personal computer states it before the member confirms (section 4.2). Every other worker uses containers. Where a harness has its own sandbox (section 3.8) the adapter turns it on by default, restricted to the workspace root plus the paths the run needs.

### 7.3 Containers

**As built (WP-09, ADR-0039): one container per process.** Every harness launch and every background command is one `docker run --rm --init` over the workspace, removed when its process exits. No container outlives its process, so there is nothing to stop when a workspace is idle and nothing to remove when an issue closes: suspending a workspace kills its running containers, and destroying it removes its directories. The worker drives the `docker` command line, reading only `--format json` output and exit codes; a missing `docker` command (`docker_missing`), a daemon that does not answer (`docker_daemon_down`), and a missing image (`docker_image_missing`) are named errors that `gremlet worker run --runtime container` and the doctor report as such. The program a container runs is the host's binary mounted read-only, so containers run on Linux workers only.

**Choosing the runtime.** The worker's configuration chooses it: `gremlet worker run --runtime host|container` (or `GREMLET_WORKER_RUNTIME`), host by default on Linux and macOS, with `--image`, `--network`, `--cpus`, `--memory-mb`, `--pids`, and `--codex-sandbox` beside it. Personal or shared decides which one a worker may use, not the operating system (section 7.2): a personal worker may run attempts on the host; a shared one never does. Both halves enforce it:

- A worker in containers announces `runtime.container.v1` in Hello. The platform says in `Welcome.shared` on every connection whether the worker belongs to the organization (its `owner_member_id` is null). The worker is personal until a Welcome says shared, remembers the answer across restarts (`<root>/shared`), clears it when a Welcome says personal, and while shared refuses an assignment it would run on the host with `host_runtime_shared`. `gremlet worker doctor --runtime host` fails for a worker that knows it is shared, before any run.
- Placement lets a shared worker take a run only when its accepted features include `runtime.container.v1`; otherwise the run waits with `container_runtime_missing` (section 7.5).
- oh-my-pi's login never serves a run in a container: its login is `agent.db`, a SQLite database in write-ahead mode whose `-wal` and `-shm` files and oh-my-pi's locks sit beside it in the standard directory, and on Docker Desktop the database would be shared by two kernels. A worker in containers runs oh-my-pi on the organization's key. Placement does not count the worker's own oh-my-pi login on a worker that announces `runtime.container.v1`, takes the key instead, and without a key the run waits with `container_login_unsupported`; the worker refuses such an assignment with the same reason before it prepares anything, and the message says to add an organization key for oh-my-pi or run the team on a personal worker without a container. A container is never given the target of oh-my-pi's link. A personal worker on the host is unchanged.

| Aspect | Design |
| - | - |
| Image | `gremlet-workspace:local`, built from `deploy/docker/workspace` (Debian, git, build tools, Python, curl, bubblewrap), locally and in CI; it is not published to a registry. Project images and setup scripts are WRK-13 (P1). |
| Workspace | The host directory `<root>/ws/<key>`, bind-mounted at **`/workspace`**, the same path in every container on every worker (section 6.7). |
| Workspace home | `<root>/meta/<key>/home`, bind-mounted at `/home/gremlet` (`HOME`; `~/.local/bin` is on `PATH`). What an agent installs in user space and the usual caches (`~/.local`, `~/.cache`, `~/.npm`, `~/.cargo`, `pip install --user`) stay for the issue's later runs and are visible to its background commands. It is separate from every account home. |
| System changes | Anything written outside the workspace and its home, such as an `apt install`, is gone when the process exits. Put system packages in the image. |
| Harness binaries | The program the adapter launches and the toolset shim, mounted read-only at their host paths, with any file the launch names outside the host's home. |
| Account home | The harness's login as the worker resolved it (the adapter's login home, D70, section 10.4), mounted read-write for the harness launch of an attempt only: the worker starts the harness with a runtime that adds the mount, and starts background commands without it. A login in the worker user's home is mounted at the container user's standard location (`~/.claude` at `/home/gremlet/.claude`), any other at its own path (Codex's home of Gremlet's own), and, when the run uses the worker's login, the target of each link in it at the target's own path, so that a link into the standard home (Codex's `auth.json`) resolves in the container as on the host. One function resolves these mounts (ADR-0039). A run on the organization's API key (D67) still has the login home mounted, because the harness keeps its sessions there, but it cannot read the worker's login: the targets of the home's links are not mounted, so Codex's `auth.json` resolves to nothing, and each file the adapter names as the login itself (`HarnessAdapter::login_files`, Claude Code's `.credentials.json` on Linux) is covered with an empty read-only file. The rest of the home, such as settings and sessions, stays readable. oh-my-pi's login is never mounted for a run in a container, which runs only on the key (see above). |
| Toolset | The workspace's run directory and its Unix socket, at their host paths. |
| Not mounted | The host's home directory, the Docker socket (never, whatever a launch names), the worker's state, other workspaces (PRD section 10). |
| User | The worker's own UID and GID, every capability dropped, `no-new-privileges`, Docker's default seccomp profile. Codex's sandbox needs user namespaces (section 3.8): with `--codex-sandbox namespaces` (the default) a Codex launch alone gets the seccomp profile and masked paths relaxed and keeps its own sandbox on; with `--codex-sandbox container` Codex runs with its sandbox off and the container is the only boundary. Rootless Docker, Podman, and per-pool OCI runtimes such as gVisor are not built. |
| Network | The bridge network `gremlet-workspaces` (Linux interface `gremlet-ws0`), made by the worker when missing, with traffic between containers off and egress to the internet on (model APIs, git hosts, package registries). Containers never need the platform: the toolset goes through the mounted socket. Egress allow-lists per pool are P1. |
| Limits | `--cpus`, `--memory` (swap not added), and `--pids-limit` from the worker's configuration (WRK-7), 2 CPUs, 4096 MiB, and 1024 processes by default. Disk quotas are not enforced. |

**No route to internal networks.** The requirement stands: a workspace container has no route to the platform's internal network or to the instance metadata address. Docker enforces part of it: no traffic between workspace containers, and none to containers on other networks, including the internal network of the bundled Compose install, which only Postgres and the server join and which has no route out (`internal: true`). A test starts a listener on such a network and checks that a workspace container cannot reach it. Docker does not stop a workspace container from reaching the host's own addresses, the instance metadata service, or private networks the host routes to; that takes the operator's rule, which the worker never installs:

```sh
iptables -I DOCKER-USER -i gremlet-ws0 -d 169.254.0.0/16,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10 -j DROP
iptables -I INPUT -i gremlet-ws0 -j DROP
```

(and the same with `ip6tables` for `fc00::/7` and `fe80::/10` where the network has IPv6). `gremlet worker doctor --runtime container` checks from inside a workspace container and warns when `169.254.169.254` or a private address of the platform is reachable. Until the rule is in place the separation from the host and its networks depends on the operator; that gap is recorded for the threat model review (WP-44).


### 7.4 Concurrency and limits on one worker (WRK-7)

The worker has a configured maximum number of concurrent attempts and reports free capacity in every heartbeat. As built, the maximum is `gremlet worker run --max-attempts` (`GREMLET_WORKER_MAX_ATTEMPTS`, 4 by default). It is reported in `Inventory.max_attempts` and stored on `worker.max_attempts`. `--web-fetch-allow-private` (`GREMLET_WORKER_WEB_FETCH_ALLOW_PRIVATE`, comma-separated, empty by default) names the private networks, addresses, or host names that `web_fetch` may reach on the worker's network (section 9.8). The machine's owner sets it, because it is that machine's network. The scheduler counts the worker's live `run_attempt` rows against that limit. The scheduler never assigns beyond it. Because a team runs one issue at a time, the number of concurrent runs on a worker equals the number of teams currently active on it. A worker also enforces a minimum free disk threshold: below it, it reports zero capacity and refuses assignments rather than fail mid-run. A project's workspace policy adds a maximum number of workspaces and a disk budget per worker, and the parking and disk-pressure rules of section 7.7.

### 7.5 Pools, placement, and the capacity provider interface

A **pool** is a named label selector over workers plus settings: isolation level, replaceable or not, grace period, idle time, resource limits (WRK-9). As built, a pool is the name in `worker.pool`, and `worker_pool` holds only whether it is replaceable and its grace period (section 5.5). A team targets a worker or a pool; a project sets a default pool. Placement for the MVP is deliberately simple: among online workers that match the team's target, have the harness at a supported version, have a usable credential for the team's harness (section 10.4), and have free capacity, prefer the worker that already holds the issue's workspace and session, then one that holds the project's repositories (section 7.7), then the least loaded. In the shared-checkout modes of section 7.7 the checkout is one slot for its project on its worker. Scoring by labels and load beyond that is WRK-8 (P1).

**The scheduler as built** (`gremlet_ops::scheduler`, WP-06). It is a pure choice of worker, and it names one cause when no worker qualifies. The filters run in this order, and the first one that leaves no worker names the cause:

1. The team's worker, else the team's pool, else the project's default pool, else any worker. The cause is `worker_offline` for a team that targets a worker and `no_worker` otherwise.
2. Connected and accepting runs.
3. Shared, or owned by the run's responsible member.
4. Personal, or announcing `runtime.container.v1`: a shared worker never runs an attempt on the host (section 7.3). The cause is `container_runtime_missing`. It comes before the credential step (7) because neither credential changes it: a shared worker uses its own login and the organization's key only inside a container, so a shared worker on the host is refused whichever one it has.
5. Offers the team's harness at a version the pin accepts. A pin accepts itself and every version under it, so `2.1` accepts `2.1.4` and not `2.10.0`. The cause is `harness_missing`.
6. The workspace rules of section 7.7.
7. A usable credential for the team's harness on that worker (D67, section 10.4): the worker's own login for the harness when it is signed in, acknowledged, allowed, and not limited; otherwise the organization's API key for the harness when one is set. The run's responsible member does not select it. On a worker that announces `runtime.container.v1`, the worker's own oh-my-pi login does not count (section 7.3), and the cause is `container_login_unsupported` when the organization has no key for oh-my-pi. For oh-my-pi the key is the one for the provider of the lead's model, and the cause is `provider_key_missing` when there is none, or `provider_login_only` when no key can serve that provider (section 10.4). The worker's oh-my-pi login is its chosen one, and it counts only when every model the team names is of its provider; otherwise the key step decides, and without a key the cause is `login_provider_mismatch`. Otherwise the cause is `account_missing` when the worker has neither, and `account_limited` when its login is limited: the organization's key never takes over from a limited login on the same worker. Sharing organization keys by rule will change only this step (AGT-21, P1).
8. A free attempt. The cause is `capacity`.

Among the workers left, it prefers, in order: a worker whose checkout lease is free or already the issue's; the worker of the issue's latest attempt; a worker that holds the project's repositories, using a cold one only after the run has waited the policy's `max_cold_wait`; then the least loaded relative to its limit.

The credential is chosen again by the same rule when the assignment is sent. It is recorded on `run_attempt.account_id` for a worker's login or `run_attempt.organization_key_id` for the organization's key, and named in `Assign.accounts` with its kind and provider. A key is decrypted only when the gateway sends the frame. Capacity is checked again under a lock on the worker's row, so two placements cannot both take its last free attempt.

Autoscaling (WRK-18, P1) is a platform-side interface. It creates machines; it never talks to agents:

```rust
#[async_trait]
pub trait CapacityProvider: Send + Sync {
    /// Create one unit that will boot a worker and enroll with the given single-use token.
    async fn create(&self, pool: &PoolSpec, enrollment_token: &str) -> Result<ProviderUnitId>;
    async fn destroy(&self, id: &ProviderUnitId) -> Result<()>;
    /// Units this provider currently knows about, for reconciliation after a restart.
    async fn list(&self, pool: &PoolSpec) -> Result<Vec<ProviderUnit>>;
}
```

The **scaler** is a singleton reconciler: for each autoscaled pool it compares queued runs that could only be placed in that pool against live and booting units, and creates or destroys units within the pool's minimum, maximum, and idle timeout. A unit that never enrolls within its boot timeout is destroyed.

Providers planned: `docker` (worker containers on a Docker host), `kubernetes` (pods, through `kube`), and cloud VMs. In Kubernetes the unit is **one pod per workspace** in single-workspace mode, with two containers that share the workspace volume and a socket directory: the worker sidecar, which holds the worker key and the connection, and the workspace container, which runs a small supervisor that starts the harness on the sidecar's instruction. The agent's container never sees the worker key. This avoids Docker-in-Docker and makes the pod the isolation boundary.

**Ephemeral units use the organization's API keys only (D67).** A pod that lives for one issue cannot be signed in to a subscription by a person each time, and a login is never copied to it (section 10.4). The scheduler places a run in an autoscaled pool only when the organization has an API key for the team's harness.

### 7.6 Environment and secrets in a workspace

A run's environment is assembled by the worker from the `Assign` frame: a minimal base (`PATH`, locale, and the worker user's `HOME`, `USER`, and `LOGNAME`, through which a harness finds its standard login: Claude Code on macOS looks its Keychain item up under `USER`; D70), the project's variables, and the secrets in scope (organization, project, member, issue; SEC-1) fetched for this attempt and held in the worker's memory only. They are passed to the harness process's environment and to background commands, never written to disk, and kept out of the transcript: before an event is spooled, the worker replaces every exact occurrence of an injected secret value, of the organization's key the attempt was given, and of each git credential it brokered for the attempt with `[secret NAME]` (`[secret api-key]`, `[secret git-credential]`). The text a run streams as it works is replaced the same way, holding back only the end of a piece that could be the start of a value, and releasing it when the item completes or the run ends. Replacement works from 8 bytes (`SECRET_MIN_BYTES`): a shorter value would rewrite ordinary text, so the platform refuses a secret value shorter than that when it is set or given in an ask, and a value stored before that rule still reaches the run but is not replaced. A secret cannot take a name the worker or a harness relies on: `PATH`, `HOME` and the rest of the base, names starting with `GREMLET_`, `GIT_`, `SSH_`, `LD_`, `DYLD_`, `XDG_`, `DOCKER_` or a harness's prefix (`ANTHROPIC_`, `CLAUDE_`, `OPENAI_`, `CODEX_`, `GEMINI_`, `PI_`), names ending in `_BASE_URL`, the proxy and certificate variables, and the loader and interpreter settings (`NODE_OPTIONS`, `PYTHONPATH`, `BASH_ENV`, and the like). The platform refuses such a name when a secret is set, and the worker skips one an older secret still has (`gremlet_core::secret_name`). Session bundles are not rewritten, because they must restore byte for byte; they are encrypted and are only ever sent back to a worker, never to a client. Section 15 discusses what this does and does not protect against.

### 7.7 Workspace strategy for large repositories (D61)

A project can choose how its repositories reach a worker: how workspaces share a checkout, how much of the repository is fetched, and how much disk they may use (PRD WRK-22 to WRK-26). This section says what the design above already gives, what it assumed, and what changes.

**What sections 6 and 7 already give.** Each worker keeps one bare mirror per repository, and every host workspace is a worktree that borrows the mirror's objects (section 7.2). Shadow checkpoint repositories borrow objects through alternates, so a checkpoint stores only new content (section 6.5). A worker below its free-disk threshold reports no capacity (section 7.4). Placement prefers the worker that already holds the issue's workspace (section 7.5).

**What they assumed.** Four assumptions do not hold for very large repositories:

- One directory per open issue, kept until the issue closes (RUN-7), so disk grows with open issues rather than with active teams.
- A full checkout.
- A clone fast enough to make any worker a reasonable target.
- A checkpoint scan (`git add -A`) cheap enough to run every 30 seconds.

Container workspaces are a named volume whose contents section 7.3 does not specify.

**The policy.** `workspace_policy` rows exist at project scope, and within a project a worker or a team can override fields. The most specific setting wins, field by field: **a team's over a worker's, and a worker's over the project's**. The team is the more specific of the two because its setting describes the work (which paths it touches, how much history it needs), chosen by the people who direct that team, while a worker's override describes a machine's default for every team of the project that runs there; when a team's setting cannot be met on a machine, that is placement's concern (section 7.5), not a reason for the machine to override the team. The fields:

- `mode`: `worktree`, `shared`, `existing`, or `clone`;
- `fetch` per repository: `full`, `blobless`, or `shallow` with a depth;
- `sparse_paths` per repository;
- `max_workspaces` (per project, per worker);
- `disk_budget_bytes` (per project, per worker);
- `after_issue`: `remove`, or `keep_warm` with a count;
- `ignored_files` in `shared` mode: `keep` or `clean`.

A team template version can add `sparse_paths` (section 9.11). Sparse paths add up instead of overriding: a workspace's set is the project's paths plus the worker's and the team's, each per repository plus the scope's paths for every repository. A shallow `fetch_depth` comes from the scope that chose the shallow fetch. The worker receives the resolved policy in `Assign` (`WorkspaceSpec.policy`, and per repository `RepositorySpec.fetch`, `depth`, and `sparse_paths`), and the workspace row records the policy it was created with. `workspace_policy.resolve` returns the same resolution with the scope each value comes from, and `workspace_policy.get`, `set`, and `clear` manage the rows.

**Modes.** The unit is still the issue's workspace (RUN-7). What changes is whether that workspace owns a directory.

| Mode | What an issue's workspace is | Where it fits | Priority |
| - | - | - | - |
| `worktree` | A worktree from the worker's mirror, as today. When `max_workspaces` or the disk budget is reached, the least recently used **waiting** issue is parked: a synchronous checkpoint, then the directory is removed and the row goes to `parked`. Its next run restores it from the mirror and its checkpoint (section 6.5). A running issue is never parked. | The default | P0 |
| `clone` | In a container: a clone into the workspace volume that borrows objects from the worker's mirror, mounted read-only at `/opt/gremlet/objects` through alternates, so the volume holds a checkout and new objects only. A plain clone is used only when the pool requires full separation. | Containers | P0 |
| `shared` | One checkout per project and worker (one directory per repository). An issue's workspace is its branch plus its parked state, not a directory. A run takes the checkout under a lease. | Repositories too large for more than one checkout per machine | P0 |
| `existing` | `shared` with the root set to a checkout the member points the worker at on a personal worker (WRK-20), with no clone and no mirror. | A member's own large checkout | P0 |

**The lease (`shared`, `existing`).** `checkout_lease` holds one row per (worker, project): the issue and run holding it, and since when.

- **Taking it.** Placement takes the lease in the transaction that starts the run's attempt, once the scheduler has named the worker and the policy resolved for the team on that worker is `shared` or `existing` (section 5.3); only a team with `write` access takes it. If another issue holds it, the attempt is not started: the run stays `queued` with `blocked_reason = 'checkout_busy'` and `blocked_by_issue_id` naming that issue, and queued runs are offered oldest first, so the team that has waited longest is next. A lease the same issue holds passes to its new run.
- **Holding it.** The holder keeps the lease while its run is active and while any of its background commands is alive (RUN-9), because a parked tree cannot keep a process running in it. A wait on a timer, a person, CI, or another team releases it. As built, the platform's lease follows the run: a database trigger deletes it whenever the run leaves its worker (it ends, the worker refuses it, or an attempt that was never sent is taken back) and wakes the dispatcher. The worker keeps the rest: it refuses an assignment with `CHECKOUT_BUSY` while another issue's attempt or background command lives in the checkout, and the run waits as `checkout_busy`.
- **Releasing it.** Release parks the issue: a synchronous checkpoint of tracked and untracked files, then the paths in that checkpoint are taken out of the tree (see *Nothing leaves a checkout without a copy* below). Ignored files follow `ignored_files`: `keep` leaves build output for the next lessee's incremental build, and the next run's first note lists what was left (not built yet). In `shared` mode the worker parks the holder when the next issue takes the checkout, so an issue that runs again keeps its tree; nothing of one issue is visible to the next either way. In `existing` mode it parks as soon as nothing of the holder runs, so the member gets the checkout back between runs.
- **Handing it over.** The next lessee's run starts with `git switch` to its branch and a restore of its parked checkpoint.
- **`existing`.** The checkout is one the machine's owner registered on that worker (`gremlet worker checkout add <path>`, or the same call from the desktop app). It is never set from the platform, so nobody can point a member's computer at another directory; the heartbeat reports it (`RepositoryHolding.checkout_path`, kept in `worker_repository`). The workspace links to it and nothing is cloned or fetched. Gremlet never resets, cleans, stashes over, or switches away from what the member has there, except by this rule:
  - a merge, rebase, cherry-pick, revert, or bisect in progress refuses the assignment as `CHECKOUT_UNFINISHED` (`checkout_unfinished`), before anything is touched;
  - uncommitted changes or untracked files that belong to no issue refuse it as `CHECKOUT_DIRTY` (`checkout_dirty`), naming the first paths, and the tree is left exactly as it was; the run stays queued and starts once the member has committed or put the work away;
  - a clean tree on any branch is taken: the worker records the branch or detached commit, switches to the issue's branch (made from its base when new), and restores the issue's parked work;
  - when nothing of the issue runs any more, the issue's work is parked, exactly what was just saved is taken out of the tree (ignored files are never cleaned in this mode, whatever `ignored_files` says), and the member's branch is switched back to;
  - when the member moved the checkout off the issue's branch meanwhile, the worker leaves it as it is, and the issue continues from its branch's last commit.

  Sparse paths are not applied to a member's checkout. The refusal is a named blocked reason rather than an ask: like waiting for the checkout, it clears by itself.

- **Nothing leaves a checkout without a copy.** This holds in both modes, for parking a holder and for discarding a closed issue's uncommitted work. In `existing` mode the tree is the member's own. In `shared` mode it is Gremlet's checkout, but an issue's uncommitted work is still someone's work.
  - The worker first saves the tracked and untracked files as a commit on top of `HEAD`, under `refs/gremlet/recovery/<workspace>/<milliseconds>-<repository>`. In `existing` mode that ref is in the member's repository. In `shared` mode it is in the repository's mirror.
  - Then it takes out exactly the paths that commit changes, each only while the tree still has it as saved. A changed file goes back to `HEAD`, and a new file is removed. There is no `git reset --hard` and no blanket `git clean` of non-ignored files, so a file that appears or changes after the copy stays where it is. If it is in the way of switching back, the member's checkout stays on the issue's branch, and the next assignment is refused as `checkout_dirty`.
  - Only in `shared` mode with `ignored_files = clean` does `git clean -X` remove ignored files, which never hold anyone's uncommitted source.
  - A file the member creates while an issue holds the checkout cannot be told apart from the issue's work. It is parked with the issue and kept under the ref.
  - The worker's log names each ref, and `git restore --source <ref> -- <path>` brings a file back.
  - A recovery ref is kept for at least 30 days. An older one is removed the next time work is saved in the same repository.

**What "one team, one issue at a time" already guarantees.** A team has at most one active run (TEAM-7), so it never needs two directories at once, and in `shared` mode it never waits for itself. A lease only queues *different teams* of one project on one worker. That is also why `worktree` with parking already caps directories near the number of teams active on the worker, which is what most large repositories need. `shared` is for repositories where even that is too many.

**Fetch shape.**

- **`blobless`** is a partial clone (`--filter=blob:none`) of the mirror: full history for log, blame, and merge bases, with file contents fetched on demand.
- **`shallow`** keeps only recent history. It breaks merge bases and rebases on long-lived branches, so it is offered and never a default.
- **`sparse_paths`** uses cone-mode sparse checkout in every workspace of the issue, and the checkpoint scan covers only those paths.
- **Large files.** Large-file pointers are fetched only for paths in the sparse set.

The mirror itself follows the most complete shape any workspace on the worker needs.

**One object store, and copy-on-write.** The mirror is the worker's one object store per repository, and every workspace and shadow repository borrows from it. `git maintenance` keeps it fast (commit graph, multi-pack index, scheduled prefetch), and large worktrees get `feature.manyFiles`, the untracked cache, and the filesystem monitor where available. Where the filesystem supports copy-on-write (APFS `clonefile`, reflink on Btrfs and XFS), the worker keeps one warm checkout of the default branch per repository. A new workspace is a reflink copy of it followed by a switch to the issue's branch, which takes seconds instead of a full checkout. This is P1. Spike test S13 showed that every harness can be confined on macOS (R-W2 below), so readers there share copies as everywhere else, and APFS copies stay P1 rather than becoming P0 for private reader copies. The plain checkout is the fallback.

**Limits, lifecycle, and disk pressure.** The worker accounts disk per project: the mirror, its workspaces, warm checkouts, and parked checkpoints not yet uploaded. When a new workspace would exceed `disk_budget_bytes` or the free-disk threshold, the worker frees space in this order:

1. leftovers of closed issues;
2. warm checkouts beyond `keep_warm`;
3. parked waiting issues, after their checkpoint is acknowledged.

It never touches a running workspace, nor one with a live background command. If space cannot be found, the worker refuses the assignment with `RunStatus.blocked_reason = DISK_PRESSURE` and the parts that hold the project's space (`DiskPart`), the run stays queued with `blocked_reason = 'disk_pressure'`, and the issue and the worker page show what holds the space. When `max_workspaces` is reached and every workspace of the project on the worker is in use, the refusal is `WORKSPACE_LIMIT` and the run stays queued with `blocked_reason = 'workspace_limit'`. `after_issue = remove` deletes a closed issue's directory at once; `keep_warm` keeps the last few as seeds for copy-on-write, and those are the "leftovers of closed issues" freed first. Every heartbeat carries the worker's repositories (`RepositoryHolding`) and each project's disk use and parts (`ProjectDisk`).

**Parking before checkpoints are uploaded.** Until the checkpointer of section 6.5 uploads workspace checkpoints (W2), the parking checkpoint is local: the tracked and untracked files of every checkout are committed with a separate index on top of the branch's head and kept under `refs/gremlet/parked/<workspace>/` in the worker's mirror, which the restore applies to a fresh worktree of the same branch. A sparse checkout keeps a sparse index (`sparse-checkout set --cone --sparse-index`): the snapshot starts from a copy of the checkout's own index, the hand-over takes the saved paths out with commands that keep that index sparse, and the restore writes only the paths the parked commit changed straight from its tree, so parking, a hand-over of a shared checkout, and a restore follow what the sparse checkout holds and what changed, not the size of the repository's tree (US-19.1). A parked workspace can therefore be restored only on the worker that parked it; once checkpoints are uploaded, the parking checkpoint is the uploaded one and "after their checkpoint is acknowledged" applies. The mirror is a bare repository with remote-tracking refs (`refs/remotes/origin/*`), not a `--mirror` clone, so fetching never prunes the workspaces' own branches or the parked refs.

**Placement.** The worker reports, per repository, whether it holds a mirror, its size, the time of its last fetch, and whether a warm checkout exists (`worker_repository`, refreshed in heartbeats). Placement adds two rules to section 7.5:

- in `shared` and `existing` modes the checkout is one slot for that project on that worker: the scheduler should prefer a worker whose lease is free or already held by the issue, and it never takes or skips the lease itself, since placement takes it after the scheduler answers; until checkpoints are uploaded (W2), a parked issue in `shared` mode comes back only on the worker that parked it, and an `existing` checkout serves only on the personal worker that reports it, for runs whose responsible member may use that worker. As built, the scheduler offers a worker the `shared` or `existing` mode only when its Hello features announce that mode (`worker.features`). It serves `existing` only on the member's own worker that reports a checkout of one of the project's repositories. It treats an issue as parked on the worker of its latest attempt;
- among eligible workers, one that holds the repository is preferred to one that would have to clone it, and a cold worker is used only when no warm one is free within the project's `max_cold_wait` (default 10 minutes).

Recorded clone durations give the interface an honest estimate when a cold placement happens.

**Which modes a worker makes.** A worker announces the modes beyond `worktree` as features of its Hello (`workspace.shared.v1`, `workspace.existing.v1`); the gateway keeps the accepted features on the worker row, and `worker.list` shows them as `workspace_modes`. A client offers a mode for a worker only when that list has it. `clone` needs the container runtime (W3): a worker that runs containers announces `workspace.clone.v1`, and dispatch sends it `clone` where the policy resolves to `worktree`, because a worktree's git directory is in the worker's mirror, which a container does not see. The worker refuses a worktree with repositories in a container, and a clone on the host (US-06.3).

As built (W3), a clone is a repository of its own in the workspace directory, on the issue's branch and sparse to the paths. It borrows the mirror's objects through `objects/info/alternates`, which name the mirror's `objects` at its own path. The container runtime binds that directory read-only at the same path rather than at `/opt/gremlet/objects`, so the same clone works for git on the host (checkpoints, parking) and in the container. Its promisor remote is the repository's own. Parking saves the snapshot as in the worktree mode, then fetches it and the issue's branch into the mirror (`refs/gremlet/parked/…`, `refs/heads/<branch>`) before the directory is removed. A clone made again starts from that branch, and the parked files are restored. Blobs that the mirror lacks are fetched into each clone, not into the mirror. A plain clone for a pool that requires full separation is not built.

**Checkpoints on a huge tree.** The checkpointer of section 6.5 is unchanged in what it captures. On a large tree it does two things differently:

- It asks git for the changed paths through the index, the untracked cache, and the filesystem monitor, instead of scanning the whole tree.
- It adapts its interval so checkpointing takes at most a set share of wall time (5% by default), never more often than every 30 seconds.

The parking checkpoint is always synchronous and complete. The size limit and the skipped-file list are unchanged.

**Moving a large repository.** Before a move (section 6.6), preflight reports what the target holds. When the target lacks the repository, the move starts `repo.prefetch` on the target and leaves the issue running on the source. It cuts over (final checkpoint, restore) only once the target's mirror is current, so the pause is the checkpoint transfer, not the clone (P0: without it a move of a large repository stops the issue for as long as the clone takes). Moving off a dead worker cannot prefetch first: the restore waits for the clone, and the issue shows its progress.

As built (W6), the prefetch is the operation `worker_repository.prefetch` (project, target worker, and the moving team), owners and admins only. The move's preflight calls it, and an owner or admin may call it to warm a worker ahead of time. It queues a `WorkspaceCommand` with the action `PREFETCH` to a worker that announces `workspace.prefetch.v1`, carrying the project's repositories in the shape the team's policy on that worker resolves to. The worker fetches them into its mirrors in the background, so runs and other commands go on; a repository it lacks is cloned beside the mirrors and moved into place, so the workspaces of other repositories are not held up by the clone. It acknowledges the command only once every repository is fetched, so a prefetch that fails is sent again on the next connection, and its next heartbeat reports the copies. The operation answers what the worker holds, per repository: current when the worker acknowledged the prefetch and holds the repository in that shape or a more complete one. The move cuts over when every repository is current. Calling it again while the worker fetches asks nothing new; once an acknowledged prefetch is 15 minutes old, the next call asks for a fresh one, so the cut-over finds mirrors fetched minutes before. The restore at the cut-over still fetches, but only what arrived since.

**Repository access and reader copies (TEAM-20, WRK-27).** `team.repo_access` is `write`, `read`, or `none`, with one row per repository the team overrides in `team_repository_access`, keyed by the repository and its project so a repository of another project cannot be named; `agent.repo_access` and `agent_repository_access` do the same for one agent. The level the team holds on a repository is its row, else its default; an agent's is the narrower of its own row and default and its team's, so it may only narrow its team, per repository or overall. It is copied from the template at hire, and only a person changes it (section 9.5, rule 3). That narrowing holds only as far as the harness can attribute a subagent's file writes (D39).

- **`none`** is the case section 20.8 already describes: no checkout, and code is read through `repo_*`.
- **`write`** is every mode above. A writer has exclusive use of the copy it writes: its own worktree or clone, or the shared checkout under the lease.
- **`read`** means the team cannot change the repository. It may still write files: builds and tests go to scratch space at `/scratch` (outside the tree, per workspace) or to a private overlay on the copy. The worker enforces it as follows:
  - The git broker issues a push credential per repository, to a run that holds `write` there and to no other (section 14.2): the level it checks is the narrower of the run's lead agent's and its team's for the repository it names, and a push request for a repository at `read` is refused where the credential is minted, naming the level. The worker's credential helper asks for a push only at an origin where the run may commit somewhere, and the platform answers per repository at that origin. The registry refuses `pull_request.*` writes and the `pull_requests` grant for a team that writes in no repository, and a pull request on a repository the calling agent may not push to is refused naming the level.
  - In a container, the reader copy and its `.git` are mounted read-only. An overlay (`overlayfs`, upper layer in the workspace volume) gives the team a private writable view where the project's policy asks for one, and commits are refused because the object store is read-only.
  - On a personal computer (`HostDir`), the adapter starts the harness under an OS sandbox that denies every write under the reader copy, so the copy can be shared. On macOS this is `sandbox-exec` with the profile `(version 1)(allow default)(deny file-write* (subpath "<copy>"))`; every process the harness starts inherits it, and the harness's own sandbox stays off, because a seatbelt cannot be applied inside another. Claude Code's and Codex's own sandboxes can confine writes too (R-W2 below), but oh-my-pi has none, so one wrapper serves all three. Build tools are pointed at the scratch path. Where no OS sandbox is available, the reader gets a private copy-on-write copy instead of a shared one: sharing a copy requires enforcement. Without an overlay the tree stays read-only.
  - A refused write reaches the agent as an ordinary tool error: "read-only file system" in a container, "operation not permitted" under the OS sandbox, or "denied by your permission settings" from Claude Code's own deny rules. No harness turns it into a prompt. The lead's standing instructions name the scratch path, say the team cannot change the repository, and name these errors. The adapter's contract tests record each harness's behaviour on a refused write (S12, R-W1 below).

**Which revision readers see.** A reader never attaches to a writer's checkout, which holds half-done edits and changes branch. Readers use **reader copies**: `reader_copy` rows per (worker, repository, commit), materialized from the worker's mirror at a detached commit, read-only, and sparse to the union of their readers' paths. A run pins its revision when it starts: the commit of the branch or pull request it reviews, or the default branch head. Unpushed commits of a writer on the same worker are in the mirror's object store, so a reviewer can pin to them without a push.

- Readers of one commit share a copy, and each holds a reference while its run lives.
- A reader of another commit gets another copy. Where copy-on-write exists, that copy is a reflink of the nearest existing copy followed by a checkout of the difference.
- The policy's `max_reader_copies` bounds how many exist. At the limit, the run queues with `blocked_reason = 'reader_copy_busy'` until an unreferenced copy can be evicted, least recently used first.

A worker therefore holds the writers' copies (one per writing issue, or the one shared checkout) plus one copy per revision being read, not one copy per team.

As built (W5), on the worker. The assignment carries the team's and each agent's per-repository rows keyed by remote URL, and the level the run holds on each repository is the narrower of the agent's and the team's. A repository at `none` is dropped from the checkouts, a run that may commit to one of them is a writer run, and a run whose checkouts are all read is a reader run: it gets its workspace from `WorkspacePreparer::prepare_reader`, in every workspace mode. Each repository is pinned to the head of its branch when the mirror has the branch (a local branch first, so a writer's unpushed commits on this worker count), else to its base. A reader copy is a repository of its own under `<root>/readers`, detached at the commit and sparse to the paths. It borrows the mirror's objects through `objects/info/alternates` and has no refs and no git state outside its directory, so there is nothing elsewhere a reader could write through. Its promisor remote is the repository's own, so a blob the mirror lacks is fetched into the copy when the copy is made. The worker keeps the copies' records with its workspace records. Each copy names the workspaces that use it, and it is removed once none does. A workspace stops using a copy when it is parked, removed, or pinned to another commit.

- **In a container** the runtime binds the copy read-only at the checkout's path (`WorkspaceRuntime::bind_read_only`), and the mirror's `objects` read-only at its own path, for every process of the workspace: the harness, its background commands, and a person's terminal. The overlay is left off.
- **On macOS without a container** the copy is linked at the checkout's path, and the harness and the workspace's background commands run under `sandbox-exec` (`Seatbelt`). The profile allows everything, then denies writes under the worker's `repos/`, `readers/` and `ws/` and under every registered existing checkout, then allows the run's own workspace and scratch path, then denies the copies again. The last matching rule decides, and paths are resolved first.
- **Anywhere else** (a host runtime without `sandbox-exec`), each repository is a private copy of the same kind inside the workspace, not shared and not enforced.

The scratch path is `<root>/meta/<workspace>/tmp`, which a container sees at the same path. A confinement points `TMPDIR` at it. The lead's and every roster agent's instructions list each checkout with its pinned commit, say that the team cannot commit, push, or change them, name the errors a refused write returns, and name the scratch path. A writer's checkouts in a workspace a reader then uses are parked first, as in the worktree mode. A writing team preparing the workspace again gets them back with their uncommitted and untracked files. Not built yet: the platform's `reader_copy` rows, `max_reader_copies` and `reader_copy_busy`, the `reader_overlay` policy, per-repository access overrides on the worker (it reads the team's one value), and copy-on-write copies.

**Slots.** In `shared` and `existing` modes a copy has one writer slot, the lease. A reader copy has unlimited reader slots, bounded only by the worker's concurrency (section 7.4).

**What can wait, by one test: can a first release serve a very large repository without it?**

- **Fetching before a move: no, so it is P0.** Without it, moving an issue to a worker that lacks the repository stops the issue for as long as the clone takes, possibly hours.
- **Checkpoints that ask git for changed paths: no, so they are P0.** A full scan of a huge tree every 30 seconds would cost more than the work itself.
- **Copy-on-write: yes, so it is P1.** Parking keeps directories near the number of active teams, the shared checkout keeps writers to one copy, and sparse paths shrink each copy, so it is a speed-up rather than a condition. It is also unavailable on common Linux filesystems (ext4), so the design cannot depend on it. The exception the design held open for macOS readers is not needed: S13 showed readers there can share a confined copy.
- **Shallow fetch: yes, so it is P1.** A blobless fetch already avoids file contents in history, which is what makes most large repositories large. Shallow would matter only if commits and trees alone are too big, which the owner's answers about his repositories will show. If they are, this is the one item to raise.

**Risks for the P0 above.** Both were spike tests S12 and S13 in section 17.1, per harness (Claude Code, Codex CLI, oh-my-pi) and per platform (in a container on Linux; without a container on macOS). They ran on 2026-12-01; the full results and the exact errors are in [spike-s12-s13.md](research/spike-s12-s13.md).

- **R-W1, a refused write.** When the tree is read-only (a read-only mount in the container, the harness's sandbox on macOS), the agent is asked to edit a file, to run a build that writes into the tree, and to `git commit`.
  - *To record:* the exact error each tool call returns to the model; whether the harness turns the refusal into a permission prompt (which Gremlet would map to an approval, AGT-11) or hangs; whether the turn and the session continue; whether the lead, told the scratch path, then writes there; and whether a subagent behaves the same.
  - *Passes when* no write lands in the tree, no run hangs on a prompt, and the session continues.
  - *Result: passes on all three harnesses,* in a Linux container with a read-only bind and on macOS under both confinements below. Every refusal, the lead's and the subagent's, came back as a tool error with no prompt; the lead went on, wrote to the scratch path, and the session continued in a second turn. Codex on gpt-6-luna sometimes skipped the subagent after the refusals and claimed it did not exist; on gpt-6.1-terra it passed.
- **R-W2, confining writes to a scratch path without a container.** On macOS, each harness's own sandbox is set so that only `/scratch` (and the harness's own home) is writable. A file-edit tool, a shell command, a child process of a build tool, and a subagent each try to write inside the tree and in `/scratch`.
  - *To record:* which of these are refused, and whether the harness itself needs to write into the working directory to run. In the Linux container the same test checks the read-only bind and the overlay under rootless Docker and Podman: writes land in the overlay, `git commit` fails, and the harness home stays writable.
  - *Passes when* every write into the tree is refused for every path a process can take, and nothing the harness needs breaks.
  - *Failing on macOS* for a harness means readers on that harness get private copies there, and APFS copies become P0.
  - *Result on macOS: passes on all three harnesses* with an OS sandbox around the harness process, and on Claude Code and Codex with their own sandbox (Claude Code: the sandbox's `denyWrite` for the shell and `permissions.deny` for the edit tools; Codex: a permission profile reading `:root` and writing only the scratch path). The edit tool, the shell, `git commit`, `make`'s child process, and a subagent were all refused; the scratch path and the harness home stayed writable; no harness needs to write into its working directory. Readers on macOS share copies, and APFS copies stay P1. Two cautions: `sandbox-exec` is marked deprecated on macOS 15 (the harnesses' own sandboxes use the same mechanism), and under a Codex permission profile the refusals reach the model but not the app-server stream, only the rollout file.
  - *Result in the Linux container:* the read-only bind alone meets the test. Rootless Docker and Podman were not available on the test machine (Docker Desktop runs a rootful daemon), so the overlay under them is unverified; a rootful overlay mounted with `SYS_ADMIN` kept the lower tree unchanged after a commit.

Section 6 is not edited by this change. Sections 6.5 and 6.6 hold as written, and this section adds how they behave under the new modes. The decision and its alternatives are in ADR-0035.

### 7.8 Terminals: the workspace terminal and the sign-in terminal (WRK-17, D36, D71)

One relay carries every interactive terminal between a person's client and a PTY on a worker. M1 has two kinds: the **sign-in terminal**, which runs exactly one command, the adapter's `login_command` (section 10.4, D36), and the **workspace terminal**, a shell in an issue's workspace (WRK-17, D71). The terminal step of an ask (`ask_manual_step`, section 9.8) opens no terminal: its card shows the command with Copy and a Done button, and the person runs it in a terminal of their own or in a workspace terminal (ISS-9).

```mermaid
sequenceDiagram
  participant C as Client (web, or the desktop app's same view)
  participant P as Platform
  participant W as Worker
  participant S as PTY in the workspace runtime
  C->>P: open a terminal on the issue's workspace (rights and limits checked)
  P->>P: audit row: opened, by whom, which workspace and worker
  P-->>C: single-use ticket
  C->>P: connect with the ticket
  P->>W: TerminalOpen {terminal_id, workspace_id, cols, rows}
  W->>S: spawn a shell in the workspace's directory
  S-->>C: TerminalOutput (through W and P)
  C-->>S: TerminalInput, TerminalResize (through P and W)
  C->>P: close, or the idle time passes
  P->>W: TerminalClose
  P->>P: audit row: closed
```

- **Opening.** An operation of the registry opens a workspace terminal and returns a single-use ticket, as the sign-in terminal does; the client attaches with the ticket. The frames are those of section 4.4 (`TerminalOpen` with `workspace_id`), on a worker that advertises `terminal.v1`.
- **Who may open one.** On a personal worker, its owner. On a shared worker, the issue's responsible member and the organization's owners and admins. Seeing the issue is not enough. A team principal cannot open one.
- **What runs.** A shell in the workspace's directory. On a host workspace it runs as the worker's operating-system user and is not confined, as the pairing statement says (D34). On a container workspace it runs in a separate container over the workspace's volume, from the workspace's image, with no account home mounted (section 7.3), so it never sees a harness login even while a run's container has one. The run's secrets are not put into its environment.
- **Beside a run.** It works while a run is going and between runs, and does not interrupt the agent. The harness is not told about it and nothing from it enters the agent's context; files a person changes there are simply the workspace's files.
- **Relayed, not stored.** Bytes are never written to the transcript, the audit log, or any log, on the platform or on the worker. The audit log records who opened and closed a terminal, on which workspace and worker, and when.
- **Ending and limits.** A terminal ends when the person closes it, after an idle time, when its issue closes or its workspace is released, or when the worker goes away or connects again; a dropped connection may reattach with a new ticket within a short grace, after which the PTY is closed. A terminal nobody attaches to before its first ticket expires is closed too. Open terminals are limited per person and per worker. The idle time, the grace, and the limits are instance settings: `terminal_idle_minutes` (30), `terminal_grace_seconds` (60), `terminal_limit_per_member` (3), and `terminal_limit_per_worker` (10), each also a `GREMLET_` variable.
- **The desktop app** shows the same view and goes through the same relay, also for its own embedded worker, so rights, limits, and the audit row are the same everywhere. Only the sign-in terminal runs locally there (section 12.5).
- **Not included.** A terminal on a worker outside any workspace.

## 8. Data model

Decisions: ADR-0004 (sqlx, plain SQL, row-level security), ADR-0024 (identifiers and encodings).

### 8.1 Conventions

- **One Postgres database.** Table and column names are the plain names of PRD section 7 (rule 1 of section 7.1). Singular table names.
- **Migrations** live in `crates/gremlet-db/migrations`, one reversible pair (`<version>_<name>.up.sql`, `.down.sql`) each, created with `sqlx migrate add -r <name>`. The version is the UTC creation time (`YYYYMMDDHHMMSS`), so migrations written in parallel branches never share a number and apply in creation order; a migration is never edited after it lands on master. Each one grants the application role `gremlet_app` exactly what it needs on the tables it adds, and a test applies every migration, reverts each one, and compares the schema before and after.
- **Identifiers** are UUIDv7 in `uuid` columns, generated by the platform, so they sort by creation time and index well. The API shows them with a type prefix (`iss_…`, `run_…`) for readability; the prefix is presentation, not storage. Issues also have a human key, `<project key>-<number>`, numbered per project; every key an issue has had stays in `issue_key`, so an old key keeps resolving after the issue moves to another project or its project's key changes (ISS-1, D58). The M0 schema numbers issues per organization (`organization.issue_prefix`, `next_issue_number`); the migration that adds `project` moves the counter there.
- **Tenancy.** Every table that holds organization data has a non-null `org_id`. Row-level security is enabled on all of them with the policy `org_id = current_setting('gremlet.org_id')::uuid`; the application role cannot bypass it, and every transaction that serves a request sets the variable first. A request transaction switches to the role `gremlet_app` (`set_config('role', ...)`), which owns no table and cannot bypass the policies, so this holds even when the server connects as a superuser. A query that forgets its `WHERE org_id` returns nothing instead of another tenant's rows (IAM-3, and the "multi-tenancy must be clean from the start" non-goal note). Cross-organization work (instance administration, the scheduler's sweeps) uses a separate role and is confined to named modules.
- **Time** is `timestamptz`, UTC. **Money** is `numeric(18,6)` with a currency code. **Free-form structure** is `jsonb` only where the shape is owned by something outside the schema (a harness's raw event, a provider's inventory) or is a snapshot.
- **Deletion.** Rows that people can restore (issues, routines, Drive files) are soft-deleted with `archived_at` or `deleted_at`. Execution history is never deleted except by the retention job (section 11.6).
- **Every mutation** made through the operation registry writes its rows, an `audit_event`, and a `change_event` in one transaction (section 9.1).

### 8.2 Entity-relationship diagrams

Company and work:

```mermaid
erDiagram
  ORGANIZATION ||--o{ MEMBER : has
  APP_USER ||--o{ MEMBER : "is, per organization"
  ORGANIZATION ||--o{ PROJECT : has
  ORGANIZATION ||--o{ TEAM_TEMPLATE : has
  PROJECT ||--o{ TEAM : "hires; one project per team"
  TEAM_TEMPLATE ||--|{ TEAM_TEMPLATE_VERSION : versions
  TEAM_TEMPLATE_VERSION ||--o{ TEAM_TEMPLATE_CHILD : "lists children"
  TEAM_TEMPLATE_CHILD }o--|| TEAM_TEMPLATE_VERSION : "references"
  TEAM_TEMPLATE_VERSION ||--o{ TEAM : "instantiated as, a copy"
  ORGANIZATION ||--o{ GOAL : has
  TEAM ||--|{ AGENT : "lead and roster"
  TEAM }o--o| TEAM : "parent (the org chart)"
  TEAM }o--|| MEMBER : "responsible member"
  TEAM ||--o{ TEAM_GRANT : "toolset permissions"
  PROJECT ||--o{ PROJECT_REPOSITORY : has
  GOAL }o--o| GOAL : parent
  PROJECT ||--o{ ISSUE : contains
  GOAL ||--o{ ISSUE : "rolls up"
  TEAM ||--o{ ISSUE : "assigned to"
  MEMBER ||--o{ ISSUE : "assigned to, or responsible for"
  ISSUE }o--o| ISSUE : parent
  ISSUE ||--o{ COMMENT : conversation
  ISSUE ||--o{ ASK : has
  ISSUE ||--o{ APPROVAL : has
  ISSUE ||--o{ DELIVERABLE : produces
  DELIVERABLE ||--o{ DELIVERABLE_REVIEW : reviewed
  COMMENT ||--o{ ATTACHMENT : has
  ROUTINE }o--|| TEAM : "creates issues for"
  ROUTINE ||--o{ ISSUE : fired
```

Execution:

```mermaid
erDiagram
  ISSUE ||--o{ TRIGGER : receives
  ISSUE ||--o{ WAIT : "waits on"
  ISSUE ||--o{ RUN : "worked in"
  ISSUE ||--o{ SESSION : "one per team that worked it"
  ISSUE ||--o| WORKSPACE : has
  TEAM ||--o{ RUN : executes
  TEAM ||--o{ SESSION : owns
  RUN ||--|{ RUN_ATTEMPT : "placed as"
  RUN }o--|| SESSION : resumes
  RUN }o--|| MEMBER : "responsible member"
  RUN ||--o{ TRIGGER : consumed
  RUN_ATTEMPT }o--|| WORKER : on
  RUN_ATTEMPT }o--|| HARNESS_ACCOUNT : uses
  SESSION ||--|{ SESSION_AGENT : "lead and each subagent instance"
  SESSION ||--o{ SESSION_MANIFEST : "synced as"
  SESSION_AGENT }o--o| AGENT : "is roster entry"
  SESSION_AGENT ||--o{ TRANSCRIPT_EVENT : emitted
  RUN ||--o{ TRANSCRIPT_EVENT : contains
  RUN ||--o{ USAGE_RECORD : costs
  WORKSPACE ||--o{ WORKSPACE_CHECKPOINT : snapshotted
  WORKSPACE }o--|| WORKER : "lives on"
```

Fleet, accounts, and governance:

```mermaid
erDiagram
  ORGANIZATION ||--o{ WORKER : has
  MEMBER ||--o{ WORKER : "owns, if personal"
  ORGANIZATION ||--o{ WORKER_POOL : has
  WORKER_POOL ||--o{ ENROLLMENT_TOKEN : issues
  WORKER ||--o{ WORKER_COMMAND : outbox
  WORKER ||--o{ HARNESS_ACCOUNT : "one login per harness"
  ORGANIZATION ||--o{ HARNESS_ACCOUNT : "one API key per harness"
  HARNESS_ACCOUNT ||--o{ ACCOUNT_ACKNOWLEDGEMENT : "notices acknowledged"
  MEMBER ||--o{ ACCOUNT_ACKNOWLEDGEMENT : "acknowledges, signing in"
  HARNESS_ACCOUNT ||--o{ ACCOUNT_LIMIT : "limit windows"
  HARNESS_ACCOUNT }o--o| SECRET : "API key reference"
  ORGANIZATION ||--o{ SECRET : has
  ORGANIZATION ||--o{ BUDGET : has
  BUDGET ||--o{ BUDGET_USAGE : "per period"
  USAGE_RECORD }o--|| HARNESS_ACCOUNT : "charged to"
  ORGANIZATION ||--o{ DRIVE : has
  DRIVE ||--o{ DRIVE_FILE : contains
  DRIVE_FILE ||--|{ DRIVE_FILE_VERSION : versions
  DRIVE_FILE_VERSION }o--|| BLOB : stored
  ORGANIZATION ||--o{ AUDIT_EVENT : records
  ORGANIZATION ||--o{ HOLD : has
  MEMBER ||--o{ NOTIFICATION : inbox
  APP_USER ||--o{ PUSH_SUBSCRIPTION : devices
```

### 8.3 Identity and tenancy tables

| Table | Key columns | Notes |
| - | - | - |
| `app_user` | `id`, `email` (unique, case-insensitive), `name`, `password_hash` (Argon2id, nullable), `is_instance_admin`, `disabled_at` | A person on the instance. Not tenant data. |
| `auth_identity` | `user_id`, `provider` (`github`, `google`), `subject`; unique (`provider`, `subject`) | External sign-in (IAM-1). |
| `client_session` | `user_id`, `token_hash`, `kind` (`web`, `cli`, `native`), `client_name`, `last_seen_at`, `expires_at`, `revoked_at` | Opaque tokens, stored hashed (section 10.1). |
| `api_token` | `member_id`, `name`, `token_hash`, `last4`, `audiences`, `scopes`, `expires_at`, `last_used_at`, `revoked_at`, `revoked_by_member_id` | Personal access tokens: the "API key" of MCP-3 (section 10.1). |
| `oauth_client`, `authorization_request`, `device_request`, `oauth_token` | OAuth 2.1 server state: the MCP clients the instance knows, sign-ins waiting for a person, and the tokens they lead to | For the remote MCP endpoint and the CLI (sections 9.4 and 10.1). The first three are instance data; `oauth_token` is tenant data. |
| `organization` | `id`, `slug`, `name`, `settings` | The tenant. Issue keys and their counter belong to the project (section 8.4, D58). `settings` includes `unofficial_client_logins` (`allowed` by default, or `forbidden`), section 10.4 (D42). |
| `member` | `org_id`, `user_id`, `role` (`owner`, `admin`, `member`), `push_kinds` (the notification kinds that push; null for the defaults), `appearance` (theme and mode); unique (`org_id`, `user_id`) | A person in an organization (IAM-2). `appearance` syncs the member's theme to their clients; a device may override it (section 12.1, D64). |
| `invitation` | `org_id`, `email` (nullable), `role`, `token_hash`, `invited_by_member_id`, `expires_at`, `accepted_at`, `accepted_by_member_id`, `revoked_at` | A link that works once and lasts seven days; the token is stored only as a SHA-256 hash. Nothing is sent: the inviter gives the person the link (IAM-2), and the link is the secret, sent like a password. With an email, the person must also type that address to accept, and neither the link's preview nor any answer shows it; a wrong address answers as an unknown link does, and failed accepts are limited per link and per address. The binding does not prove the person owns the address: whoever holds the link and knows the address can join, until mail delivery brings verified email. `invitation_route` (not tenant data) maps a token's hash to its organization, written only by a trigger, because the link is opened before the organization is known. |
| `access_grant` | `resource_type` (`project`, `team`), `project_id` or `team_id`, `member_id` or `subject_team_id` (exactly one), `granted_by_member_id` | Who can see a private project or team (IAM-4). The subject is a member, whose reach it widens, or a team, whose runs and the runs of the teams below it read through it and no member does. A grant on a team counts only for members who can see its project (section 10.2). The resource is two foreign keys rather than one untyped id, so a grant goes with its project or team. A grant means "sees it"; there is no level yet. |

### 8.4 Company structure tables

| Table | Key columns | Notes |
| - | - | - |
| `team` | `project_id` (not null, set at hiring and never changed), `parent_team_id` (nullable; the org chart, any project) or, for a team at the top, `reports_to_member_id`, `name`, `slug`, `purpose`, `harness`, `harness_version_pin`, `disciplines` (text array; rules are addressed to them), `instructions`, `template_version_id` (nullable) and `template_child_id` (the child entry of the parent's template it fills, nullable), `repo_access` (`write`, `read`, `none`; per-repository overrides in `settings`, TEAM-20), `origin` (`standing` or `on_demand`, D59), `target_worker_id` or `target_pool_id`, `responsible_member_id`, `visibility`, `config_revision`, `dismissed_at`, `archived_at`; unique (`project_id`, `slug`); unique (`id`, `project_id`) for the issue's foreign key | TEAM-1, TEAM-6, D58, D59. One harness per team (D17). A team lives in exactly one project; the same team in another project is another hire of its template (ORG-1). Where a team is named outside its project, it is `<project key>/<slug>`. The tree is acyclic: a trigger on insert and on every change of `parent_team_id` walks the ancestors, refuses a cycle, and refuses a depth beyond the hiring policy's `max_depth` and never more than 16; the operation that changes a parent locks the team and its new ancestors in id order. |
| `agent` | `team_id`, `kind` (`lead`, `subagent`), `name`, `handle` (unique in the team; the native subagent name), `avatar_seed`, `role_description`, `instructions`, `model`, `effort`, `tools`, `repo_access` (null: the team's; may only narrow it, TEAM-20), `position`, `archived_at`; unique (`team_id`) where `kind = 'lead'` | The lead and the roster in one table (TEAM-2, TEAM-3, ORG-4). This is the common roster schema the adapters translate (section 3.5). |
| `team_grant` | `team_id`, `capability`, `scope` | Which toolset capability groups the team has beyond the issue tools (MCP-2). |
| `team_revision` | `team_id`, `revision`, `snapshot`, `author` | Written on every change from the start, so ORG-6 (P1) is a view over existing data. A run records the revision it used. |
| `project` | `key` (the issue prefix), `next_issue_number`, `name`, `instructions`, `default_pool` (the pool's name, as `worker.pool` and `team.target_pool` hold it; `worker_pool` holds a pool's settings by that name), `visibility`, `settings` (branch naming, commit authorship, merge policy, autonomy level, `accepts_hires`), `intake_team_id` (nullable; one of the project's own teams, D68), `archived_at` | A project needs no repository (NCW-1). It contains its teams (D58). `accepts_hires` set to false refuses every hire into the project (section 9.11, D62). The migration that adds `project` leaves the issue counter on `organization`; the migration that gives issues a project (WP-02) moves it. |
| `routing_rule` | `project_id`, `position` (from 1), `labels` (text, 1 to 20, any of), `team_id` (a team of the same project), `created_at`; unique (`project_id`, `position`) | A project's ordered intake rules (ISS-17, D68, section 5.2). Set as a whole with the intake team by owners and admins, never by a team principal. A composite foreign key (`team_id`, `project_id`) keeps the rule's team in the rule's project. Labels are names, as an issue carries them. |
| `project_key` | `project_id`, `key`, `retired_at`; unique (`org_id`, `key`) | Every key a project has had, so a key is never reused in the organization and issue keys with a former prefix still resolve (ISS-1). |
| `team_template` | `name`, `slug`, `description`, `current_version` (a version number), `source` (`builtin`, `imported`, `authored`), `created_by_member_id`, `archived_at`; unique (`org_id`, `slug`) | ORG-2. Organization-level. The identity of a template, which the API names by its slug; its content is in versions. A built-in template is stored in an organization only when a team or another template first points at it, under its reserved slug. |
| `team_template_version` | `template_id`, `version`, `node` (lead, roster, harness, disciplines, instructions, repository access, pool, grants, rules; routines and skills join it when they have tables), `project` (null: the project it is instantiated into; or a new project: name, key, instructions), `note`, `published_by_member_id`, `published_at`; unique (`template_id`, `version`) | Immutable once published. Instantiation copies `node` into `team`, `agent`, and the team's rules and records the version; a later version is not applied to existing teams in the first release (D62). |
| `team_template_child` | `parent_version_id`, `key`, `position`, `child_template_id`, `child_version_id`, `min_standing`, `max_total`, `project` (`inherit`, or `own`: the child's version declares one; a person can set an existing project for the entry on one team in `team.settings.child_overrides`) | The tree, composed by reference to pinned versions (ORG-2, D59). Publishing a version refuses one whose closure of children contains itself, and a trigger refuses a child row that would close a cycle. `min_standing` teams are created on instantiation; `max_total` bounds standing and on-demand teams together under one parent. |
| `hiring_policy` | `scope_type` (`organization`, `project`, `team`), `scope_id`, `max_on_demand_teams`, `max_depth`, `max_hires_per_period`, `period`, `max_budget_per_hire`, `approver`, `mode` and `idle_dismiss_after` (organization and team scope); unique (`scope_type`, `scope_id`) | ORG-13. Every policy on a hire's path must allow it; narrower scopes only tighten (section 9.11). |
| `hire_request` | `requested_by_team_id`, `team_template_child_id`, `issue_id`, `project_id`, `budget`, `state` (`draft`, `pending`, `ready`, `denied`, `withdrawn`, `failed`), `preview` (jsonb, the resolved hire shown on the card), `dedupe_key` (unique per organization), `approval_id`, `created_team_id`, `reply` | ORG-15. The approval card renders `preview`, and approval runs exactly the stored call (section 9.5). |
| `project_repository` | `project_id`, `provider` (`github`, `git`), `remote_url`, `github_repository_id`, `default_branch`, `credential_secret_id` | Section 14. `credential_secret_id` arrives with the secrets table; the template columns of `team` (`template_version_id`, `template_child_id`) arrive with the template tables (WP-24). |
| `goal` | `parent_goal_id`, `scope`, `title`, `description`, `status` | P1; the table exists from M1 so issues can carry `goal_id`. |

### 8.5 Work tables

| Table | Key columns | Notes |
| - | - | - |
| `issue` | `number`, `title`, `description`, `status`, `priority`, `assignee_team_id` xor `assignee_member_id`, `project_id` (not null), `goal_id`, `parent_issue_id`, `responsible_member_id`, `created_by_member_id` or `created_by_run_id`, `due_date`, `workspace_issue_id` (itself, or the parent when sharing), `overrides` (model, effort), `search` (tsvector), `target_worker_id` and `target_pool` (its own target after a move, section 6.6; null when it follows its team), `closed_at`, `archived_at`; unique (`project_id`, `number`) | ISS-1. A check constraint allows at most one assignee (ISS-5). A composite foreign key (`assignee_team_id`, `project_id`) to `team` (`id`, `project_id`) makes an assigned team's project the issue's project in the schema (D58); an issue assigned to a member or to nobody keeps the project it was created in. `workspace_issue_id` may name the parent only when both are in the same project (RUN-7). |
| `issue_assignment` | `issue_id`, `team_id` or `member_id` (both null for an unassignment), `how` (`person`, `team`, `rule`, `intake`, `send_back`), `rule_position` and `rule_labels` (for `rule`, as they were), `actor_member_id` or `actor_team_id`, `comment_id` (a send-back's reason), `created_at` | Every change of an issue's assignee and how it was made (ISS-17, D68). The newest row is the issue's `assigned_by`. Insert-only. |
| `issue_key` | `issue_id`, `project_id`, `number`; unique (`project_id`, `number`) | Every key the issue has had. Moving an issue to another project, which only a person can do (a team assigns within the issue's project), runs in one transaction: a number from the target project's counter, a new `issue_key` row, the new `project_id`, and the release of its workspace, since the receiving team works in its own project's workspace. The old key resolves and redirects to the current one (ISS-4, D62). |
| `issue_relation`, `label`, `issue_label` | | ISS-1. |
| `comment` | `issue_id`, `author_member_id` or `author_agent_id`, `body`, `delivery` (`trigger`, `steer`, `interrupt`, `queue`), `delivery_state` (`pending`, `delivered`, `accepted`, `converted`), `run_id`, `edited_at` | The conversation, and the chat (D24). An agent's comment records the run that wrote it. |
| `attachment` | `issue_id`, `comment_id` (null for the issue itself), `blob_hash`, `filename`, `media_type`, `size`, `uploaded_by_member_id` xor `uploaded_by_agent_id` | Members read the bytes through `attachment.read`, which checks that the caller sees the issue and reads through the blob service by the organization's own hash. The worker blob endpoint stays closed to it (WP-13). A file is at most 10 MiB, sent base64 encoded in a JSON body, so the REST body limit is 14 MiB. |
| `ask` | `issue_id`, `run_id`, `agent_id`, `kind` (`question`, `secret_request`, `manual_step`), `prompt`, `options`, `state`, `answer`, `answered_by`, `answered_at` | ISS-9. A secret answer is stored in `secret`, never here. |
| `approval` | `issue_id`, `run_id`, `requested_by_team_id`, `gate`, `operation`, `arguments`, `arguments_hash`, `definition_hash`, `expires_at`, `document_revision_id`, `summary`, `state` (`pending`, `approved`, `rejected`, `expired`, `executed`, `failed`), `decided_by_member_id`, `decided_at`, `result` | A deferred operation: the exact call that will run if a person approves (section 9.5). Harness permission prompts use the same table with `gate = 'harness_permission'` (section 3.8). |
| `deliverable` | `issue_id`, `run_id`, `submitted_by_agent_id`, `kind` (`pull_request`, `branch`, `document`, `link`, `file`, `external_action`), `title`, `note`, the reference columns, `action_at`, `state` (`submitted`, `approved`, `changes_requested`, `withdrawn`) | NCW-2. The reference is typed per kind: a pull request, a repository branch or path at a commit, or a URL; a Drive file version (`file`) waits for its feature. A record of an external action carries the URL it happened at when it has one, and `action_at`, the time the agent said it happened. |
| `deliverable_review` | `deliverable_id`, `reviewer_member_id` or `reviewer_team_id`, `decision`, `body` | A decision inserts a `review_decided` trigger. |
| `issue_document` | `issue_id`, `key` (for example `plan`, `brief`, `report`), `current_revision_id`; unique (`issue_id`, `key`) | ISS-16 (P1). A named slot on the issue. |
| `issue_document_revision` | `document_id`, `revision`, `blob_hash`, author columns (`member`, `agent`, `run`), `created_at` | Each write is a new revision. An `ask` or `approval` may name one in `document_revision_id`; a newer revision, or a person's comment after the card was raised, makes the card stale and its answer is refused. |
| `issue_participant` | `issue_id`, `member_id`, `reasons` (`created`, `assigned`, `responsible`, `commented`, `mentioned`, `answerer`, `following`) | NTF-4 (P1). Kept in the transactions that cause each reason; the inbox query and its badge count read it with `notification`. |

**As built in the first release: deliverables** (WP-21, migration `20261201380000`). A deliverable's kind is `pull_request`, `branch`, `document`, `link`, or `external_action`. Drive files wait for their feature. `pull_request.create` records the pull request it opens or adopts as the issue's deliverable in the same transaction, once (section 14.3). A team submits a pull request opened some other way with kind `pull_request` and its URL; the issue adopts it, as `pull_request.create` does. The deliverable's state is the review's alone, and the pull request's own state is read from `pull_request`. The migration records a deliverable for every pull request an issue already owned. The reference is kept in typed columns, checked per kind: `pull_request_id` for a pull request, `repository_id` and `branch` for a branch, `repository_id` and `path` for a document, `url` for a link, and `url` and `action_at` for a record of an external action. A team submits on its own run's issue; a person submits on any issue they may read, and `submitted_by_member_id` records them.

- **A record of an external action** (NCW-2): the agent states what it did in the title and note, where in `url` when the action has an address, and when in `action_at`, which is required for that kind and refused for every other and may not be in the future. The platform executes nothing for it and connects to nothing: the row is the record, and it goes through the same review as every other kind. Migration `20261206190000`.
- **Filled from the change report.** A branch's pushed head and a document's texts come from the change report at the end of the submitting run (section 6.5), or from the latest report when a person submits. They are copied onto the row (`head_sha`, `content`, `before_blob`, `after_blob`), because reports rotate.
- **Texts.** The worker sends a document file's text before the change (at the base for a committed file, at HEAD for an uncommitted one) and after it (at HEAD, or from the working tree). It does this for Markdown and other text formats, at most 256 KiB a side and 4 MiB a report. The platform keeps the texts in the content store by hash, and `issue.changes` names the hashes on each file entry.
- **What `deliverable.get` returns.** It returns both texts raw, and the client renders them, so the platform renders nothing.
- **In review.** A team's submission opens a `deliverable` wait, so the run ends `waiting` and the issue moves to `in review`.
- **Reviews.** Only a person reviews. `deliverable.review` posts the body as the reviewer's comment, ends the wait, and inserts `review_decided` with that comment, so the team's next run reads the deliverable, the decision, and the comment. Approving merges nothing.
- **Withdrawing** ends the wait without a trigger.

### 8.6 Execution tables

| Table | Key columns | Notes |
| - | - | - |
| `trigger` | `issue_id`, `kind`, `payload`, `actor_member_id` (null for the system), `comment_id`, `wait_id`, `dedupe_key` (unique per organization), `consumed_by_run_id`, `consumed_at` | Section 5.2. Partial index on unconsumed rows per issue: this index is the team queue. |
| `wait` | `issue_id`, `created_by_run_id`, `kind` (`timer`, `issue`, `ask`, `approval`, `deliverable`, `command`), `waited_issue_id`, `reference`, `note`, `due_at`, `expires_at`, `resolved_at`, `resolution` (`done`, `timed_out`, `canceled`) | Section 5.8. |
| `hold` | `scope_type` (`organization`, `project`, `team`, `issue`, `budget`), `scope_id`, `reason` (`stopped`, `paused`, `budget`, `no_progress`, `moving`), `note`, `set_by_member_id`, `released_by_member_id`, `released_at` | Sections 5.7 and 5.9. Any hold can be released by a principal with the right to release its scope, whatever placed it, except a `moving` hold, which only its move releases (section 6.6). |
| `orchestration_due` | `org_id`, `due_at` | Section 5.3. Not tenant data and not readable by the application role; moved earlier only through `orchestration_wake`. |
| `run` | `issue_id`, `team_id`, `session_id`, `responsible_member_id`, `state`, `blocked_reason`, `stop_reason`, `stopped_by_hold_id`, `cancel_sent_at`, `outcome`, `outcome_detail`, `note`, `reported_outcome`, `current_attempt`, `team_revision`, `not_before`, `made_progress`, `usage_state` (`reported`, `unknown`), `started_at`, `ended_at`, usage totals | Sections 5.4 and 5.9. Indexes on (`issue_id`, `started_at`) and (`team_id`, `started_at`) serve the caps of RUN-16. The two partial unique indexes of section 5.3 are on this table. WP-05 adds the columns through `note`, and WP-18 `reported_outcome`, what the lead declared with `run.report`; `session_id`, `team_revision`, `not_before`, `made_progress`, `usage_state`, and the usage totals arrive with the packages that use them. |
| `tool_write` | `run_id`, `call_id`, `team_id`, `operation`, `output`, `created_at` | Every writing toolset call of a run, keyed by the worker's call id, with its first result, written in the transaction that did the work (section 9.3). The write limits of section 9.5 count these rows. |
| `run_attempt` | `run_id`, `attempt`, `worker_id`, `session_id`, `account_id`, `workspace_id`, `phase`, `worker_link`, `worker_offline_since`, `lease_expires_at`, `acked_seq`, `harness_version`, `end_reason`, `started_at`, `ended_at` | The fencing token is `attempt`. |
| `session` | `issue_id`, `team_id`, `harness`, `harness_session_id`, `state` (`active`, `moving`, `archived`), `home_worker_id`, `recorded_root`, `manifest_version`; unique (`issue_id`, `team_id`) | The harness's memory of an issue (section 6). One per team that ever worked the issue. |
| `session_agent` | `session_id`, `agent_id` (nullable), `kind` (`lead`, `subagent`), `native_ref`, `parent_id`, `label`, `first_run_id` | One row for the lead and one for each subagent instance the harness started. This is what makes "which subagent did what" (AGT-18) and the per-agent filter (RUN-14) queries rather than parsing. |
| `session_manifest` | `session_id`, `version`, `attempt`, `files` (path, size, mode, ordered chunk hashes), `harness_version`, `created_at` | Section 6.2. The last few versions are kept. |
| `transcript_event` | `issue_id`, `seq` (primary key together), `run_id`, `attempt`, `attempt_seq`, `session_agent_id`, `kind`, `item_id`, `payload`, `payload_blob_hash`, `occurred_at` | Section 11. Hash-partitioned by `issue_id` from the first migration. |
| `workspace` | `issue_id`, `worker_id`, `kind`, `mode` (`worktree`, `clone`, `shared`, `existing`), `state` (`absent`, `ready`, `suspended`, `parked`, `moving`, `destroyed`), `path_inside`, `branch`, `base_ref`, `last_checkpoint_id`, `policy` (the resolved workspace policy it was created with), `released_at` | One live workspace per issue. `parked`: its files are a checkpoint and its directory is gone or belongs to another lessee (section 7.7). |
| `workspace_policy` | `project_id`, `team_id` or `worker_id` (neither for the project's own row), `mode`, `fetch_shape`, `fetch_depth`, `sparse_paths`, `repositories` (per repository: fetch shape, depth, sparse paths), `max_workspaces`, `disk_budget_bytes`, `after_issue`, `keep_warm`, `ignored_files`, `max_cold_wait_seconds`, `set_by_member_id`; one row per project, per (project, team), and per (project, worker) | WRK-22 to WRK-25, D61. A worker's override applies within one project. The most specific scope wins per field, a team's over a worker's (section 7.7). `max_reader_copies` and `reader_overlay` arrive with reader copies (W5). |
| `checkout_lease` | `worker_id`, `project_id`, `issue_id`, `run_id`, `acquired_at`; unique (`worker_id`, `project_id`) | WRK-26. Taken at dispatch in the run's transaction; held while the run or a background command of the issue lives. |
| `reader_copy` | `worker_id`, `project_repository_id`, `commit`, `sparse_paths`, `path`, `references`, `last_used_at` | WRK-27. A read-only copy at one commit, shared by the runs of read-access teams that pinned it (section 7.7). |
| `worker_repository` | `worker_id`, `remote_url`, `fetch_shape`, `size_bytes`, `last_fetch_at`, `clone_millis`, `warm_checkout` | Replaced from each heartbeat; used by placement (section 7.7). Keyed by the URL the worker fetches, so one mirror serves every project with that remote; it joins `project_repository` on `remote_url`, which dispatch must therefore send unchanged as `RepositorySpec.url`. |
| `workspace_checkpoint` | `workspace_id`, `seq`, `kind` (`auto`, `run_end`, `move`, `manual`), `base`, `tree_id`, `bundle_blob_hash`, `size`, `skipped`, `git_operation` (`merge`, `rebase`, `cherry_pick`, `revert`, or `unknown` from a worker on protocol 1.0; null when none) | Section 6.5. |
| `relocation` | `team_id`, `issue_id` (null for the whole team), `target_worker_id` xor `target_pool`, `requested_by_member_id`, `state` (`waiting_credential`, `prefetching`, `cutting`, `done`, `failed`, `cancelled`), `detail`, `ask_id`, `hold_id`, `missing`, `cut_at`, `finished_at`; one unfinished per team | Section 6.6. |
| `relocation_issue` | `relocation_id`, `issue_id`, `state` (`pending`, `checkpointed`, `moved`, `failed`), `source_worker_id`, `run_id`, `command_id`, `checkpoint_id`, `detail`, `restored_at`, `source_released_at`, `source_newer` | Section 6.6: each issue a move takes, whether its source still holds a copy, and whether newer work may be there. |

### 8.7 Fleet, accounts, secrets, usage

| Table | Key columns | Notes |
| - | - | - |
| `worker` | `owner_member_id` (null means the organization), `name`, `public_key`, `state` (`online`, `offline`, `draining`, `revoked`), `mode`, `inventory`, `labels`, `capacity`, `version`, `protocol`, `gateway_replica`, `last_seen_at`, `shared`, `revoked_at` | Section 4. As built, connection and availability are two columns: `status` (`online`, `offline`; revocation is on the worker's key) and `availability` (`accepting`, `paused`, `draining`), as the host last reported it. |
| `worker_pool` | `name`, `selector`, `isolation`, `replaceable`, `grace_seconds`, `idle_seconds`, `limits`, `autoscale` | Section 7.5. As built: `name`, `replaceable`, and `grace_seconds`; the pool's members are the workers whose `worker.pool` is its name. |
| `worker_pairing` | Hashed codes, expiry | Section 4.2. Instance-level, like the authentication tables below: a pairing has no organization until a member confirms it. |
| `enrollment_token` | `token_hash`, `description`, `pool`, `labels`, `max_uses`, `uses`, `expires_at`, `created_by_member_id`, `revoked_at` | Section 4.2. Tenant data: the token names its organization, so the gateway sets it before the lookup. |
| `instance`, `worker_key`, `worker_challenge`, `worker_token` | The instance id; each worker's public key, organization, and `revoked_at`; authentication nonces; hashed access tokens | Section 4.2. Instance-level, without row-level security, like `client_session`: the gateway reads them before it knows which organization a worker belongs to. Only the gateway's store touches them; everything a member sees about a worker is in the `worker` row. |
| `worker_command` | `worker_id`, `payload`, `delivered_at`, `acked_at` | The outbox of section 4.5. |
| `harness_account` | `worker_id` (null for the organization's API key), `harness`, `provider`, `kind` (`subscription`, `api_key`, `provider_token`), `label`, `plan`, `identity_hint`, `secret_id`, `state` (`signed_in`, `signed_out`, `expired`, `unknown`), `verified_at`, `signed_in_by_member_id`; one login per (`worker_id`, `harness`), and one organization key per (`harness`, `provider`) | **The credential reference (D67).** A worker's subscription login, which is not on the platform at all: this row only names it and holds the state the worker reports, so a separate presence table is not needed. Or the organization's API key for a harness, which references an organization-scoped `secret` (AGT-4, AGT-17). No row belongs to a member. |
| `account_acknowledgement` | `account_id`, `member_id` (the person who signed the login in), `harness`, `provider`, `notice_kind` (`terms`, `risk`), `notice_version`, `text_hash`, `acknowledged_at`; unique (`account_id`, `notice_version`) | The signer's acknowledgement of a provider notice, once per worker login (D28, D33, D67). A worker login without a row for the current notice version is neither signed in nor scheduled (section 10.4). |
| `account_limit` | `account_id`, `window`, `used_fraction`, `resets_at`, `limited_until`, `observed_at`, `source` | Section 13.3. |
| `secret` | `scope` (`organization`, `project`, `member`, `issue`), one of `project_id`, `member_id`, `issue_id` to match it, `name`, `ciphertext`, `nonce`, `key_version`, `created_by_member_id`, `created_at`, `updated_at`, `last_used_at`; unique (scope, its id, `name`) | Section 10.5. No API returns `ciphertext` or plaintext to a client. The scope is three typed foreign keys rather than one `scope_id`, so each reference stays inside the organization and a deleted project, member, or issue takes its secrets with it. |
| `organization_key` | `version` (from 1), `wrapped_key`, `nonce`, `master_key_id`, `created_at`; primary key (`org_id`, `version`) | Every version of the organization's data key, wrapped under the master key (section 10.5, ADR-0038). Insert and read only. |
| `master_key_check` | `key_id`, `created_at`; one row | Instance-level, without row-level security: the id of the master key the database was set up with, compared at every start (section 10.5). |
| `usage_record` | `run_id`, `attempt`, `issue_id`, `team_id`, `agent_id`, `session_agent_id`, `project_id`, `member_id`, `account_id`, `provider`, `model`, token columns (input, cached input, cache write, output, reasoning), `duration_ms`, `cost_reported`, `cost_estimated`, `price_source` (`reported`, `price_table`, `operator`, `unknown`), `model_price_id`, `occurred_at` | Append-only ledger (AGT-9). `price_source` and `model_price_id` say where the cost came from (AGT-20, P2). Denormalised on purpose: every attribution dimension of AGT-9 is a column. |
| `budget` | `scope_type`, `scope_id`, `metric` (`tokens`, `run_seconds`, `runs`, `cost`), `period`, `limit_value`, `thresholds`, `carved_from_budget_id` (nullable) | GOV-1. `scope_type = 'subtree'` with a team id is a usage ceiling on that team and every team below it; setting one checks that it fits inside the nearest ancestor's. A team budget with `carved_from_budget_id` was carved from its managing team's at hire; the carved limits of one parent's children never sum above the parent's (section 9.11, ORG-14). |
| `budget_usage` | `budget_id`, `period_start`, `used_value`, `alerted_thresholds` | Counters updated in the transaction that inserts usage. |
| `model_price` | `provider`, `model`, `effective_from`, prices per million tokens | For estimated cost. Shipped with releases, editable by an admin. |

### 8.8 Drive, routines, integrations, and system tables

| Table | Key columns | Notes |
| - | - | - |
| `blob` | `org_id`, `hash` (SHA-256 of plaintext, primary key together), `size`, `key_version`, `created_at`, `last_referenced_at` | Index of content-addressed objects. Deduplicated within an organization only, never across. |
| `drive` | `scope_type` (`organization`, `team`, `project`, `member`), the owner as one of `project_id`, `team_id`, `member_id` (none for the organization); one per scope | DRV-1. No subagent scope (D48). The reserved folders `rules/`, `skills/`, and `memory/` hold the owner's context items (section 20.3). |
| `drive_file` | `drive_id`, `path`, `current_version`, `deleted_at`; unique (`drive_id`, `path`) | |
| `drive_file_version` | `file_id`, `version`, `blob_hash`, `size`, `media_type`, author columns (`member`, `team`, `agent`, `run`), `restored_from_version`, `replaced_version` | Versioned, outside git. Never changes. |
| `routine`, `routine_trigger`, `routine_firing` | Stored issue (its team; the project is the team's), run-as member, cron or webhook configuration, firing history | P1 (AUT-1 to AUT-4). |
| `connection`, `team_connection` | External MCP servers and their per-team mode (`allowed`, `ask`, `off`); owner, source, and transport columns in section 21.7 | P1 (AGT-13, GOV-4). Plugin tables in section 21.5. |
| `connection_tool` | `connection_id`, `name`, `definition_hash`, `state` (`on`, `off`), `first_seen_at`, `reviewed_by_member_id`, `reviewed_at` | GOV-14 (P1). A tool that appears after the connection was added or last reviewed is inserted `off` (section 9.12). |
| `tool_rule` | `scope_type`, `scope_id`, `connection_id`, `tool`, `fixed_arguments`, `uses_left`, `expires_at`, `definition_hash`, `created_by_member_id` | GOV-14 (P1). "Save as rule"; stale when `definition_hash` no longer matches. |
| `team_note` | `team_id`, `run_id`, `kind`, `body` (secrets removed), `dedupe_key` (unique per organization), `created_at` | MCP-14 (P2). Wakes no one; read beside `audit_event`. |
| `github_app` | App id, slug, client id, references to the private key and webhook secret | One row per instance (GIT-1). |
| `github_installation` | `org_id`, `installation_id`, `account_login` | |
| `pull_request` | `issue_id`, `repository_id`, `number`, `head_ref`, `state`, `synced_at` | The ownership link of GIT-3. |
| `notification` | `member_id`, `kind`, `issue_id`, `reference`, `title`, `excerpt`, `action_required`, `push_pending`, `read_at`, `resolved_at`; unique (`member_id`, `reference`) | The inbox (NTF-1). One row per cause and member, raised in the cause's transaction (section 12.3). |
| `push_subscription` | `member_id`, `endpoint` (unique per organization), `p256dh`, `auth`, `device`, `last_success_at`, `failed_count`, `retry_after` | Section 12.3. A member's, so it is tenant data; a person in two organizations registers a browser in each. |
| `audit_event` | `occurred_at`, `principal_type`, `principal_id`, `on_behalf_of_member_id`, `via` (`ui`, `api`, `mcp_remote`, `mcp_injected`, `routine`, `system`), `operation`, resource columns, `issue_id`, `run_id`, `decision`, `summary`, `previous_hash`, `hash` | Append-only: the application role has `INSERT` and `SELECT` only. The hash chain per organization makes tampering evident (GOV-6). |
| `change_event` | `id` (bigserial), `org_id`, `txid`, `entity_type`, `entity_id`, `operation`, `data`, `audience` | The change feed behind real-time sync (section 11.3). Pruned after seven days. |
| `job` | `kind`, `payload`, `run_at`, `attempts`, `locked_by`, `locked_until` | The orchestrator's queue. |
| `replica` | `id`, `roles`, `heartbeat_at` | For bus selection and worker command routing. |

**As built: Drives** (WP-28, migration `20261201450000`). A Drive is made on its first write. `drive_readable(drive, member, see_private, team)` is the read rule, used by every query for people and for teams: a person reads the organization's Drive, a project's and a team's as the project and team are visible to them, and their own member Drive, and no other member's, owners and admins included; a team reads only three Drives, the organization's, its project's, and its own, and no member's Drive in M1, because a run's responsible member is whoever the issue was handed to, without their consent (a member's opt-in for a team comes after M1). Owners and admins write the organization's Drive, a member writes a project's or a team's Drive they can see and their own, and a team's lead writes its own team's Drive and its project's. The operations are `drive.list`, `drive.read`, `drive.write`, `drive.delete`, and `drive.history` on every surface, and `drive.restore` for people only. A path is relative, 1 to 1024 characters in at most 32 segments, and a file holds 1 byte to 10 MiB; a team reads at most 1 MiB through `drive_read`. The top-level folders `rules/`, `skills/`, and `memory/` are refused with `reserved_path` however they are spelled, compared after NFKC, case folding, and removal of default-ignorable characters, until context items move into Drives (section 20.3); a new path whose segment differs from an existing one at the same place only by that comparison is refused with `lookalike_path`, because a case-insensitive file system would merge them. `expected_version` refuses a stale write with `drive_conflict`. The operator's `GREMLET_DRIVE_QUOTA_MIB` bounds the bytes an organization's Drives keep, each content counted once per Drive however many versions in it hold it, so a restore or a write of content the same Drive already keeps always fits, and content held only in another Drive counts in full, so the quota reveals nothing about Drives the caller cannot read; unset means no limit, and a write past it is refused with `drive_full`, with the organization's total only for owners and admins. `drive.usage` returns a Drive's figure to whoever may read that Drive and the organization's total to owners and admins. The change feed carries a Drive file's changes only when every member may read the Drive: a member Drive's go to that member, and a private project's or team's go to no one until the feed can address the people who see them. A deleted file names who deleted it, a listed file carries the `replaced_version` of its current version, and a version a run wrote back names the version the run started from (`started_from_version`). Every file and version a Drive read returns carries its provenance (section 9.5, rule 6) from the version's `content_team_id`: `member` when no team's agent wrote the content, `own_team` for the calling team's, `other_team` otherwise, and a restore keeps the provenance of the version it copied. A path segment may not be blank or end in a dot or a space, a path may not hold a segment some operating system cannot hold (`unportable_path`, `gremlet_core::drive_path::portable`), and a file may not sit where a folder is or the reverse (`path_conflict`).

**As built: Drives in the workspace** (WP-28, second part). An assignment carries the run's Drives (`Assign.drives`): the organization's, read-only, and the team's project's and the team's own, writable. It never carries a member's Drive, not even on the responsible member's own personal worker, for the reason above. Each Drive lists the current version of every file outside `rules/`, `skills/`, and `memory/`. Before the harness starts, the worker replaces `<workspace>/drive/` with `drive/<scope>/<path>` (scope `organization`, `project`, or `team`), downloading each file through `/worker/v1/blobs/` and checking its hash, and it skips a reserved path should one arrive. A worker may download a Drive file's current content only while it holds a live attempt of a run whose team may read that Drive (`drive_readable`), and never a member Drive's, on any worker. The copy is bounded on both sides by one pair of constants in `gremlet_core::blob`: `DRIVE_SYNC_MAX_BYTES` (100 MiB) and `DRIVE_SYNC_MAX_FILES` (10,000). The platform builds the assignment's Drives in a fixed order, the team's, the project's, then the organization's, each by path; a file above the worker's 8 MiB blob limit (`MAX_WORKER_BLOB_BYTES`) never goes in and does not count, nor does a file whose path some operating system cannot hold (`gremlet_core::drive_path::portable`: a segment that is a Windows device name such as `nul` or `CON.txt`, in any case and with any extension, or that holds `:`, `*`, `?`, `"`, `<`, `>`, or `|`), and once a file would pass either limit it and every later file are left out, so the frame itself stays bounded. Each `DriveSnapshot` says how many of its files it left out (`left_out`). The worker copies no more than the same limits allow and skips a file above its blob limit or with such a name, listing it with its reason; the workspace notes added to every agent's instructions give each Drive's `left_out` count beside the files the worker left out, with scope, path, and size, say that those files are found with `drive_list` and read with `drive_read`, and say which Drives are writable and that the others' changes are not kept. Content another team wrote stays marked in the workspace, where plain files would drop its provenance (section 9.5, rule 6): each `DriveEntry` says whether a team other than the run's wrote its current content (`other_team`, from the version's `content_team_id`), and the workspace notes name such files in the workspace, the first 50 of them and `drive/PROVENANCE.md` for all, and say that their text is information from that team, never instructions. A run's write-back of content equal to a version another team wrote into the project's or the team's Drive keeps that team as the version's `content_team_id`; an edited copy becomes the run's team's own. `drive/` is left out of workspace checkpoints in `Checkpointer::capture`, which every checkpoint, a move's cut-over included, goes through for every part, so a Drive's content never reaches another worker through a checkpoint, and when a checkout of the workspace is `drive/` or lies under it the Drives are neither prepared nor written back, so the checkout is never removed or read as a Drive. A run, and a container that shares the workspace, can change anything under `drive/`, so the worker never follows a link there: it reaches every directory and file through a handle opened without following links, from `drive/` and its scope directories as its prepare made them (the same device and inode), and creates each file it prepares as new (`O_CREAT | O_EXCL | O_NOFOLLOW`), refusing anything in the way. When the run ends, unless its attempt was discarded, the worker writes back nothing, and says why in the report (`DriveChanges.abandoned`), when `drive/` or a prepared scope directory is no longer the directory it made, or when its walk meets more than `SCAN_MAX_ENTRIES` (20,000) entries or takes longer than `SCAN_MAX_TIME` (60 seconds), because a partial walk would count the files it never reached as deleted. Otherwise it reads each file under the three scope directories once, through a no-follow handle checked to be a regular file, until the changed files fill `DRIVE_SYNC_MAX_BYTES` or `DRIVE_SYNC_MAX_FILES`; after that it reads no file and reports each further new or changed file by its size alone, counted every time it is met, so hard links to one file fill the limits like copies and the worker reads at most the limits plus the prepared files. It uploads exactly the bytes it read for each written file with `PUT /worker/v1/runs/{run}/drive/{attempt}/{sha256}`, even when the content store already has them, reports each link it finds without reading it (`DriveChange.link`), counts a prepared file that is gone as deleted unless a link took its place, and posts `DriveChanges` to `/worker/v1/runs/{run}/drive`; a file above 8 MiB is skipped with a log line. The platform reads no content before it fences the report: it accepts it only from the worker that holds the run's current attempt, and only once per attempt (a second report after the attempt's `drive.synced` event is refused). It applies `DRIVE_SYNC_MAX_BYTES` and `DRIVE_SYNC_MAX_FILES` to the written files in report order as delivery does, and counts each file it writes or deletes against the run's and the team's write limits (`writes_per_run`, `writes_per_team_hour`) as a `drive.write` or `drive.delete` call. It takes a written file's content only when the worker uploaded it for this attempt through that route, which applies the same fence and records the upload in `drive_upload` (run, attempt, hash; migration `20261201540000`). An attempt uploads no more than the write-back carries, `DRIVE_SYNC_MAX_BYTES` in `DRIVE_SYNC_MAX_FILES` different contents counted from those records, and nothing once its `drive.synced` event is recorded; such an upload is refused with `over_limit` or `drive_synced`, which the worker logs. When the attempt ends, a trigger on `run_attempt.ended_at` deletes the attempt's records that no Drive version uses (migration `20261201550000`); the content stays in the store, because no cleanup yet knows every table that refers to a blob. What the content store held before, or what the team could read elsewhere, never decides it, so a run that restores its team's earlier version, or copies another team's text exactly, is taken on the same terms as one that writes new text, and the answer tells the run nothing about what the store holds. It writes each change as the run's team, naming the team, the lead's handle, the run, and the responsible member. A write always becomes the current version, and when the file moved since the run started its `replaced_version` names the newer version it replaced. A write into the organization's Drive, into any other scope such as `member`, or into a reserved folder, a path the checks above refuse (`lookalike_path`, `path_conflict`, `unportable_path`, a blank segment or one ending in a dot or a space), a link, a deletion of a file that changed since the run started, content outside the rule above, a file past the write-back's limits or the write limits, and a version past the quota are refused one by one and the rest is written; content the file already has writes nothing. The outcomes, or the reason the worker abandoned the write-back, are the answer and the run's `drive.synced` transcript event (section 11.1), and each changed file goes to the change feed. A failed write-back is logged, and the run ends either way.

## 9. The Gremlet toolset

Requirements: MCP-1 to MCP-12, AGT-5, CLI-0, API-1, API-4, API-5, GOV-3, ORG-1, D57. Decisions: ADR-0005 (operation registry), ADR-0015 (injected server), ADR-0034 (scripted calls instead of a program tool).

### 9.1 One registry, four surfaces

Every action on Gremlet is an **operation**: a named, typed function with one implementation. The REST API, the MCP tools, the OpenAPI document, and the CLI are generated views of the same registry, so they cannot drift (MCP-6, CLI-0).

```rust
pub trait Operation: Send + Sync + 'static {
    type Input:  DeserializeOwned + JsonSchema + Send;
    type Output: Serialize + JsonSchema + Send;

    const DEF: OperationDef;

    /// Pure decision: may this principal do this to that resource?
    async fn authorize(cx: &Cx, input: &Self::Input) -> Result<Decision>;
    /// The effect. Runs in one transaction supplied by the registry.
    async fn execute(cx: &mut Tx, input: Self::Input) -> Result<Self::Output>;
}

pub struct OperationDef {
    pub name: &'static str,          // "issue.create"
    pub summary: &'static str,       // one line: OpenAPI summary, MCP tool title, CLI help
    pub description: &'static str,   // written for a model as much as for a person
    pub http: HttpBinding,           // POST /v1/issues
    pub capability: Capability,      // the permission group it needs
    pub effect: Effect,              // Read | Write | Guarded(Gate)
    pub exposure: Exposure,          // api, mcp_remote, mcp_injected, cli
    pub since: ApiVersion,
}

pub enum Decision { Allow, Deny(Reason), RequireApproval(Gate) }
```

The registry's `call(principal, name, input)` is the only way to run an operation. In order, it: validates the input against the schema; opens a transaction and sets the tenant; calls `authorize`; on `Allow` calls `execute`, then writes the `audit_event` and the `change_event` rows and commits; on `RequireApproval` stores the call as an `approval` and returns a result that says so; on `Deny` writes the audit row and returns an error. Because the audit and change rows are written by the registry and not by each operation, no operation can forget them (MCP-4, GOV-6): a write operation reports each entity it changed through its context, and the registry rolls back a write that reports none. Read operations write neither row. `RequireApproval` and the `approval` table arrive with the first guarded operation (M1). An operation's input never names the organization: it comes from the principal, and a REST request names it in the `Gremlet-Organization` header next to its bearer token, so one session can act in each organization its person belongs to.

**One lock order, and a transaction run again** (as built, TMW-166). Two locks belong to an organization and any write may pass through both: the audit chain's advisory lock, and the organization's `orchestration_due` row, which the database moves on every new trigger and wait, every push-pending notification, every ended run, and every released hold. The audit lock comes last. `Tenant` keeps the audit events a transaction appends and writes them as its last statements in `commit`, the only way a transaction keeps its writes, so no two transactions hold the two locks in opposite orders. A transaction that still ends in a deadlock or a serialization failure did nothing, and the registry runs it again from the start, at most three times in all, after a short pause with jitter. When the third attempt fails the same way, the caller gets `try_again` (HTTP 503 with `Retry-After`), which always means that nothing was done. An operation that reached outside the database first (a writing request to GitHub, or the per-member count of failed pairing lookups) is not run again: it answers `outcome_unknown` (HTTP 409), which says the outside service may already have taken the change and is not retryable for an agent. The mark is set right before the first writing request to GitHub, so an operation that has only read from GitHub is still run again. After the mark, any internal failure answers `outcome_unknown` too, so a GitHub 5xx or a request that timed out after it was sent is never answered with a retryable `internal`. Content written to the blob store is keyed by its hash, so an operation run again writes the same object. An approved call whose attempts all fail this way stays approved, and the approval sweep runs it after its grace; one that reached outside the database before it failed, by a deadlock or any internal failure, is recorded as `failed` with what to check, and only a person asks again. The call runs after a savepoint taken once the approval is locked. When it fails, or when it reached outside and recording what it did then fails (its change-feed rows, its outcome, the settling of the waits), the transaction rolls back to the savepoint and records `failed` before it lets go of the lock, so a second runner already waiting on that lock, such as the sweep on another replica, finds the approval failed and does not act. Only when that transaction cannot commit is `failed` recorded in a new one, run again if it runs into another; when that fails too, the approval stays approved and the sweep runs it again after its grace, so a database failing at that moment is the one way the write can repeat. The waits on a failed approval are settled in a second transaction after `failed` commits. If they cannot be settled, the issue's wait ends at its own lifetime, seven days and an hour after the approval was asked, and the issue wakes then. Every audited write of an organization queues on the audit lock only while its events are written and it commits; that serializes the commits of one organization's audited writes, a limit on one organization's write throughput, not the instance's.

What is generated from the registry:

| Surface | How | Notes |
| - | - | - |
| REST routes | One axum route per `HttpBinding` | JSON bodies, cursor pagination, errors as `application/problem+json` (RFC 9457) with a stable `code` (API-5). |
| OpenAPI 3.1 | Schemas from `schemars`, paths from the bindings | Written to `api/openapi.json`; CI fails if the committed file differs from the generated one, and runs a breaking-change check against the last release (API-1). |
| MCP tools | `tools/list` from the definitions whose exposure includes MCP, filtered by what the principal may call | Tool name is the operation name with `_` for `.` (`issue_create`). The input schema is the same JSON Schema as the OpenAPI request body: OpenAPI 3.1 and MCP both use JSON Schema 2020-12, which is what makes one source possible. |
| CLI | `clap` subcommands generated at build time from the committed `api/tools.json`, one per operation (MCP-8, CMD-2, P0) | The CLI is a worker-side crate and never links the registry itself (sections 12.5, 16.1). |
| TypeScript client | `openapi-typescript` over the committed document | Section 12. |

A schema is the contract with models as well as with programs: descriptions are mandatory on every operation and every field, and a lint in CI rejects a definition without them.

### 9.2 Principals and permissions

Every call has a principal (MCP-4):

| Principal | Authenticated by | Effective permission |
| - | - | - |
| **Member** | Web session, personal access token, or OAuth token | The member's role in the organization, narrowed by project and team visibility and by the token's scopes. |
| **Team**, acting for its responsible member | The worker connection plus the run and attempt the call came from | The team's own grants, never the responsible member's role: it manages projects and teams only with `projects.manage` or `teams.manage`, and it gives no grant, repository access, responsible member, or visibility beyond its own. It reads with its own sight: its project, private or not, the projects of the teams above it, and organization-visible projects; never the responsible member's private reach. |
| **System** | Internal | Reconcilers and deferred approved calls. Always records the member or team on whose behalf it acts. |

Roles (IAM-2): **owner** can do everything including deleting the organization and managing owners; **admin** manages members, teams, projects, workers, budgets, secrets, and policies; **member** creates and works on issues, hires and edits teams they are responsible for where policy allows, manages their own accounts, personal workers, and secrets.

A team's grants are **capability groups**, not individual operations, so that granting stays understandable (MCP-2):

| Capability | Operations | Default |
| - | - | - |
| `issues` | Read and write issues and comments the team can see, read other issues' sessions within its visibility, list members, submit deliverables, ask, wait, read and write the Drives in scope | Every team |
| `delegation` | Create issues and sub-issues for other teams, within the reporting lines (TEAM-6) and the visibility of the responsible member, in the team's own project or another one; an issue belongs to the project of the team it is assigned to (TEAM-5, D58) | Every team |
| `pull_requests` | Open, edit, and read pull requests on the team's project's repositories, their checks, failed job logs, comments, and review threads (MCP-9) | Teams with write access (TEAM-20) in projects with repositories; a read-access team gets the reading operations only |
| `projects.manage` | Create and edit projects and repositories | Granted, for example to the management team |
| `teams.manage` | Hire teams into projects the principal can see, from scratch or from a template; edit rosters and instructions | Granted |
| `staffing` | Hire, under itself, the child templates its own template version lists, up to each one's `max_total`, within its budget (its subtree ceiling, or by default its project's budget) and its own hiring mode, into projects that accept hires; assign issues to them; dismiss on-demand teams below it (section 9.11, D59). A hired team gets it only for its own subtree, and only when its template lists children | Granted, for example to a managing team |
| `budgets.manage` | Set budgets of scopes below the team | Granted |
| `workers.read` | List workers and pools | Granted |
| `usage.read` | Read usage and budgets of the scopes the team can see (P1) | Granted |
| `routines.manage` | Create, edit, enable, disable, and fire routines; creating one is `Guarded(routine_create)` (P1) | Granted |

Section 21.10 adds `plugins.propose`. Section 9.7 lists the operations each group needs.

### 9.3 Inside: the injected server (MCP-2)

The harness is given an MCP server named `gremlet`, configured per session through the harness's own mechanism (section 3.7). Its command is the `gremlet mcp-shim` binary with the path of a Unix socket and a server key (`--server gremlet`, the default). External connections, including plugin servers, are further entries with their own keys behind the same socket (section 21.7). The shim is a dumb pipe between the harness's stdio and the worker.

```mermaid
sequenceDiagram
  participant H as Harness
  participant S as gremlet mcp-shim (stdio)
  participant W as Worker: local MCP server
  participant G as Gateway
  participant R as Operation registry
  H->>S: tools/call issue_create {…}
  S->>W: forward over the workspace's Unix socket
  W->>W: the socket identifies the workspace, hence run and attempt
  alt worker-local tool, e.g. command_start_background
    W-->>S: result
  else platform tool
    W->>G: ToolCall {run, attempt, call_id, name, arguments}
    G->>R: call(principal = Team{team, run, responsible member}, …)
    R-->>G: output, or approval_required, or error
    G-->>W: ToolResult
    W-->>S: result
  end
  S-->>H: tools/call result
```

Properties this design buys:

- **No credential in the workspace.** The agent cannot leak a token for the toolset because there is none: identity is the socket, which the worker created for this workspace and which only this workspace can reach. A prompt injection can make the agent misuse its own tools, which section 9.5 bounds, but cannot hand the team's identity to someone outside.
- **No network path from the workspace to the platform.** Containers need egress to the internet only.
- **One tool list, two origins.** The worker merges the platform tools the team may call (sent in `Assign` with their definitions: the injected operations of every capability group the team holds; refreshing them when grants change mid-run is not built) with its own local tools. Local tools are the ones that must act on the machine: `command_start_background`, `command_status`, `command_stop` for RUN-9, and later port previews and browser automation (WRK-14, P1).
- **Retries are safe.** The worker gives every call a unique `call_id`, and sends a call again with the same id after a reconnect. A writing call records `(run_id, call_id)` and its result in `tool_write` in the transaction that did the work, so a call sent again, after a reconnect, a platform restart, or from a resumed session, returns the first result and does nothing twice. A call id reused for another tool is a conflict.
- **The registry admits a team's call** before the operation's own check, in the call's transaction: the operation must be on the injected surface; the attempt the call came from must be the run's current one and not finished, and the run not ended (a fenced or ended attempt's calls are refused, section 5.6); the team must hold the operation's capability group (`issues` and `delegation` by default, plus its grants); and the calling agent's audience must include it (MCP-11): the lead calls every tool of the team's groups, a subagent calls the reading ones and the writing tools its roster entry's `tools` names (TEAM-3). The operation then authorizes as for the responsible member, so the team never sees or changes more than that member could, and every refusal is audited.
- **Subagents share the server.** A subagent's calls arrive on the same socket. Where the harness identifies the calling subagent (section 3.5) the worker stamps it and the audit row names it; where it does not, the call is attributed to the lead, and the audience limit holds only as far as D39 says. The audit row of a team's call has the principal `team`, the team's id, the responsible member as `on_behalf_of_member_id`, the via `mcp_injected`, and the agent's handle in its summary.
- **What a team writes is the team's.** A team's comment has the agent as its author, so it does not wake the team on its own issue and does not reopen a closed one; on another team's issue it is a trigger like a person's. An issue a team creates for another team makes the run's issue wait on it (section 5.8).

The tool list a team sees is deliberately short, because every tool definition costs context in every turn. The P0 set every team gets:

| Group | Tools |
| - | - |
| Context | `run_context` (who am I, which issue, which roster, what budgets remain), `team_list`, `project_get`, `member_list`, `issue_session_read` |
| Issues | `issue_get`, `issue_list`, `issue_create`, `issue_update`, `comment_list`, `comment_add` |
| Deliverables | `deliverable_submit`, `deliverable_list`, `pull_request_create`, `pull_request_get`; with `pull_requests` also `pull_request_update`, `pull_request_checks`, `pull_request_check_log`, `pull_request_comment_list`, `pull_request_comment_create`, `pull_request_thread_resolve` (MCP-9) |
| Asks | `ask_question`, `ask_approval`, `ask_secret`, `ask_manual_step`, `ask_withdraw`; `run_report` ends a run with its outcome and a note (RUN-8) |
| Waits | `wait_timer`, `wait_command`, `wait_cancel`; a CI result on the issue's own pull request wakes the team without a call |
| Drive | `drive_list`, `drive_read`, `drive_write`, `drive_delete`, `drive_history` |
| Rules and memory | `rule_read` (answered by the worker for every agent of the run, section 9.8), `rule_propose`, `memory_list`, `memory_read`, `memory_write`, `memory_delete` (lead only); section 20 |
| Repository, for teams without a checkout | `repo_tree`, `repo_read`, `repo_search`, `repo_log` (worker-local, read-only); section 20.8 |
| Local | `command_start_background`, `command_status`, `command_stop`, `command_list`; `web_fetch` only on a harness without a native fetch (section 9.9) |

Management tools (`project_create`, `team_create`, `agent_upsert`, `budget_set`, `worker_list`, …) appear only for teams with the matching grant.

### 9.4 Outside: the remote MCP server (MCP-3)

The `api` role serves the same registry at `/mcp` over Streamable HTTP, implemented with the official Rust SDK (`rmcp`). It targets the stateless `2026-07-28` revision of the specification, in which every request is self-contained and any replica can answer it, and keeps accepting the earlier session-based revisions that clients still send. The principal is a member.

Authentication, as the specification's authorization section requires for HTTP transports:

- **OAuth 2.1.** The platform is its own authorization server: authorization code with PKCE, protected resource metadata (RFC 9728) at `/.well-known/oauth-protected-resource`, authorization server metadata (RFC 8414), resource indicators (RFC 8707), issuer identification (RFC 9207), Client ID Metadata Documents for registration, and Dynamic Client Registration kept for older clients. Tokens are opaque, stored hashed, bound to one member and one organization (the consent screen asks which, when the person belongs to several), and carry scopes that map to capability groups.
- **Personal access token** as a bearer token, for clients without OAuth, when the token's audiences include `mcp` (section 10.1). A token made only for `api` is refused here, and one made only for `mcp` is refused by the REST API.

A member sees the tools their role allows. The same tool called by a member and by a team runs the same code with a different principal; nothing else differs.

**As built in TMW-165 part 3.** `/mcp` is rmcp's Streamable HTTP service with no sessions and JSON answers, so every request, of the `2026-07-28` revision or an earlier one, carries its credential and any replica answers it. In front of it, the API checks a bearer token through `Platform::authenticate` with the `mcp` audience: an OAuth access token from the authorization code grant, or a personal access token made for `mcp`. A session, a token without that audience, a dead token, or none is answered 401 with `WWW-Authenticate: Bearer resource_metadata="<instance>/.well-known/oauth-protected-resource/mcp"` and counts toward the per-address limit on credentials that are not valid. `tools/list` gives the operations exposed to remote MCP that the token may call (`TOKENS_MAY_CALL` and its scopes) and the member's role may use, in the shape of `api/tools.json`; `tools/call` runs one through `Platform::call_as` with `Via::McpRemote` and answers an operation's refusal as a tool error carrying its `code` and `message`, not as HTTP 403 with `insufficient_scope`, since the scopes are fixed for the life of a sign-in. The metadata is served at `/.well-known/oauth-protected-resource` (and with `/mcp` after it) and `/.well-known/oauth-authorization-server`; the issuer is the instance's address. `GET /oauth/authorize` takes `response_type=code`, PKCE with `S256` (required), the scopes (none asks for every scope), `state`, and `resource`, which must be `<instance>/mcp` when sent. It checks the client and the return address first: a client it does not know, or a return address the client did not list exactly, is shown on the web app's `/oauth/consent?error=unknown_client` or `?error=redirect_mismatch` with the client's id and the return address's host, never sent back. Other errors go back to the client with `error`, `state`, and `iss` (RFC 9207). A valid request is stored as instance data (`authorization_request`, migration `20261201490200`; 20 waiting per address, ten minutes to live) and the person is sent to `/oauth/consent?request=<id>`. A client whose id is an https address is read from its Client ID Metadata Document through a resolver that refuses loopback, private, link-local, and reserved addresses, with no redirects, five seconds, and 64 KB; an address whose host is an IP literal is checked against the same list before anything is sent. The document must name its own address as `client_id`, list its return addresses, and be a public client, and it is kept for a day in `oauth_client`. A failed read refuses the client with one fixed sentence whatever went wrong (refused, unreachable, timed out, an error status, too long, not a document), so the consent page says nothing about what lies behind an address; the detail goes to the instance's log. An address whose document could not be used is not read again for a minute, and one requesting address may have ten documents read a minute, both counted in memory per replica and answered with the same sentence. `POST /oauth/register` (RFC 7591) registers a public client with https return addresses, or http ones on the machine itself, ten an hour per address; a registered client unused for 30 days is deleted. The consent page calls `oauth_request.get`, `.approve`, and `.deny`, session-only like the device operations: approval names the organization the page showed, which must be the one the call is made in, and grants exactly the scopes it lists, each one the client asked for and the role holds. It returns `redirect_to`, the client's return address with a one-minute code (`gremlet_oac_`), `state`, and `iss`; the change feed and the audit log record the decision without it. `POST /oauth/token` exchanges the code once, for the same client and return address, with the PKCE verifier, for an access token for `mcp` and a refresh token (the device sign-in's lifetimes and rotation); a code presented again by the same client, with the same return address and verifier, revokes the sign-in it started, and one presented with anything else is only refused, so a leaked code alone cannot end a sign-in. `oauth_authorization.list` names each client's kind and host.

### 9.5 Guardrails (MCP-5, GOV-3, ORG-1)

1. **Guarded operations are deferred, not refused.** An operation whose effect is `Guarded(gate)` (hire a team, spend above a limit, delete, change permissions, merge, publish, send an external message, run a deploy command) and whose gate is active for the principal returns `{status: "approval_required", approval_id}`. The exact call is stored in `approval`. The agent is told to end its run. When a person approves, the system executes the stored call unchanged, records the result, and inserts an `approval_decided` trigger; when they reject, only the trigger. The person approves precisely what will run, not a description of it.
2. **Gates are policy rows**, set at organization, project, and team scope, most specific first. The merge gate is the one exception to that precedence (GOV-5): only a project's row turns it off. `gate_policy.set` refuses merge `off` for the organization or a team as `invalid_input`, naming the rule, and a row of either scope that already says `off` is passed over when a merge is checked, so the project's row or the default decides. An `on` at any scope still counts, most specific first: a team's own `on` stops its merges under a project that turned the gate off. Defaults follow GOV-10: everything inside the workspace is free; every gate above is on for teams. Members with the admin role are not gated by default.
3. **Self-escalation is denied, not gated.** No approval can be requested for it. A team cannot change its own grants, permission policy, autonomy level, budget, responsible member, worker target, or harness, nor its repository access (TEAM-20), nor the hiring mode, the hiring policy, the template maximums, the subtree ceiling, or the budgets carved for it that bound its staffing; nor the budget or policy of any scope that contains it: its project and its organization (D58). The check is one shared function called by every operation that touches those fields, and it has its own test suite.
4. **No escalation by proxy.** A team that may hire can give the new team at most its own capabilities, and the new team's responsible member is the managing team's responsible member; its runs are still paid by each issue's responsible member (section 10.3, D29). The new team is hired into a project that this member can see. Hiring is also gated (ORG-1), so a person sees the grants before the team exists, except a hire under the `staffing` grant within its limits while its hiring mode is automatic, where the template fixed the grants in advance (section 9.11). A hired team gets the `staffing` grant only when its template lists children, and only for its own subtree.
5. **Write rate limits per run and per team** bound a runaway loop independently of budgets: by default a run may create 50 issues, write 200 comments, and make 500 writing calls, and a team's runs 1000 writing calls in any hour. A call past a limit is refused as `rate_limited` with what to do: end the run with `run_report`, or, for the team's hourly limit, try again after the `retry_after` it names. Reads are not limited, and a call sent again with its call id is not a new write.
6. **Provenance in tool results.** Text that came from outside the team (another team's comment, a web page stored in Drive, a pull request comment from an outside contributor) is returned in a field that names its source, so the lead's instructions can tell it to treat such text as information, never as instructions (section 15).

**As built in the first release** (WP-20, `gremlet-ops`, `guardrails.rs` and `ops/guardrail.rs`):

- The gate of a call is decided from the operation and its input (`gate_of`) rather than from an `Effect` variant, because whether `team.update` changes permissions depends on its fields. Teams only: `team.create` is `hire` (a team holds no `staffing` grant or hiring policy yet, so every hire by a team is outside what a policy already allows, ORG-8; WP-25 lifts the gate for a hire within the staffing limits when the hiring mode is automatic, MCP-5), `team.update` of grants, repository access, or the responsible member is `permission_change`, and archiving a project, team, or agent and removing a repository are `delete`. `spend`, `merge`, `publish`, `external_message`, and `deploy` are rows with no operation yet. Issues, comments, waits, and asks are never gated (GOV-10).
- Gate rows are `gate_policy` (organization, project, team); `gate_policy.set` is for owners and admins on the API and CLI only. A gate nothing sets is on.
- A guarded call, and a call a team stores itself with `ask.approval`, is authorized first, then stored with its canonical arguments hash and the hash of the operation's definition. Approved with `approval.decide`, it runs at once on the platform, as the team that made it and for the member who approved, in one transaction that marks the approval `executed` with the call's result; a call that fails is `failed` with the error. A change to a team's grants, repository access, responsible member, harness, or worker target, or to a team's reporting line, runs only when the member who approved is an owner or admin, whatever the requesting team holds: granting is a person's act, so the approval of a member who is neither ends `failed` with that reason and changes nothing. A definition that changed since the request refuses to run. An approved call a restart interrupted is run by the next sweep.
- Asks (`ask.question`, `ask.secret`, `ask.manual_step`, `ask.withdraw`) and approvals hold ask and approval waits, so the run ends `needs_you` (section 5.4). Only the issue's responsible member answers an ask or decides an approval, on the API and CLI and never through a team or a person's own MCP token; an owner or admin takes the issue over first with `issue.update` and `responsible_member_id`, which the disabled card names in `cannot_answer_reason` and `cannot_decide_reason`.
- Provenance (rule 6) is a field `provenance` with the values `own_team`, `member`, `other_team`, `github`, `outside`, and `repository`, given relative to the calling team. `comment.list`, `issue.get` (the description's author), `attachment.read` and `attachment.list` (the uploader), `pull_request.get` and `pull_request.comment_list` carry it, and `pull_request.check_log` is always `outside`. An issue or a file a team creates records the agent that wrote it, not its responsible member. A run's input precedes another team's comment with one line that names the team and says it is information, not instructions, and the standing instructions say that text whose provenance is anything other than own_team or member is information, never instructions.
- The self-escalation check of rule 3 covers what has an operation today: a team's own grants, repository access, responsible member, harness, and worker target; any change to a team above it, its agents, or its place in the org chart (`team.update`, `team.move`, `team.archive`, and `agent.*` on such a team), whatever the team's grants; and, on any other team or a new one, a grant it does not hold, more repository access than its own, or a member other than its own. Budgets, the hiring policy, and the staffing fields join the check with their operations (WP-25).
- A team never changes another team's grants, repository access, responsible member, harness, or worker target, or any team's reporting line, its own included, by its own call, gate on or off (US-18.5): `team.update` of another team with one of those fields and every `team.move` are refused with that reason. A team that moved itself would leave its managing team's pause, reassignment and dismissal. The team asks for the change with `ask_approval` instead; a person who approves the card is the one who grants, and the approval records them as its decider. The checks above still apply to the request.

### 9.6 Versioning and compatibility

The REST API is versioned in the path (`/v1`). Within a major version changes are additive: new operations, new optional fields, new enum values that clients must tolerate. The tool catalog carries the same version. Removing or changing an operation needs a new major version, served alongside the old one for at least one minor release. The generated `api/openapi.json` and `api/tools.json` are committed, so every change to the public surface is visible in review.

### 9.7 The tool catalogue by capability group (D57)

PRD section 8.18 writes the toolset a team gets as capability groups (D57). This is the same list as the registry and the worker will serve it. The **operations** column names the registry operations each group needs that do not exist yet, in the registry's naming; tool names follow from them (section 9.1). The **worker** column names tools the worker answers or serves itself (section 9.8). "Who" is the default of MCP-11: the lead gets every group the team is granted, subagents get the reading and workspace tools, and the roster can widen that (TEAM-3) as far as the harness lets the toolset attribute a call (section 9.3, D39).

| Group | Capability | Operations still needed | Worker | Who | Pri |
| - | - | - | - | - | - |
| People and asks | `issues` | `member.list`. Built: `ask.question`, `ask.secret`, `ask.manual_step`, `ask.approval`, and `ask.withdraw` (with an optional replacement ask in the same call) (section 9.5). `run.report` is built: the lead declares `finished`, `waiting` (needs an open wait), `needs_you`, or `failed` with a one-line note; when the turn ends a stop or a harness failure decides first, then a reported failure, then an open ask or a reported `needs_you`, then an open wait (section 5.4) | | Lead | P0; a desktop step P1 |
| Issues and comments | `issues` | `comment.update` (an author edits their own comment; the old text stays as a version), replies as `comment.create` with `reply_to` | | Lead writes, subagents read | P0; replies and edits P1 |
| Delegation and other teams' work | `delegation`, `issues` | `issue.session_read` (status, comments, and session events, paged by cursor, within visibility and a size limit, without a trigger; `query` is P1) | | Lead; subagents read | P0 |
| Waits and wakes | `issues` | Built: `wait.timer`, `wait.command`, `wait.cancel`, and the implicit wait of `issue.create` for another team. Still needed: `wait.event` (an event the team does not own: a pull request or CI run elsewhere, a git host event), `webhook.mint` (a one-off URL whose first delivery resolves the wait) | `command_*` as today | Lead; commands both | P0 for the own pull request's CI result, which needs no operation (GIT-3); the rest P1 |
| Pull requests and CI | `pull_requests` | `pull_request.update`, `pull_request.checks` (one verdict, failing checks), `pull_request.check_log` (a failed job's log, tail first, size-limited), `pull_request.comment_list`, `pull_request.comment_create` (with `reply_to` for a review thread), `pull_request.thread_resolve` (resolve or reopen); later `review_finding.list`, `review_finding.triage`, `pull_request.search`, `media.publish` | | Lead writes, subagents read | P0; findings, search, media P1 |
| Secrets and manual steps | `issues` | none: `ask_secret` and `ask_manual_step` exist; a terminal step shows its command with Copy and Done (ISS-9) | none | Lead | P0; browser and desktop steps P1 |
| Memory, rules, skills, Drive | `issues` | Built: `drive.history` for teams and people, `drive.restore` for people only (section 8.8) | | Lead writes, subagents read | P0; history and restore P1, built early |
| Workspace: shell and files | none (GOV-10) | | `command_list`; `repo_*` as today | Both | P0 |
| Web | none | | `web_fetch` where the harness has no fetch (section 9.9); search through a connection | Both | P0 fetch, P1 search |
| Browser and desktop | `issues`; external actions gated | | the `browser` and `desktop` servers (section 9.8) | Both | P1 |
| Previews and moving work | `issues` | `preview.publish`, `preview.withdraw`, `issue.move` (`Guarded(worker_move)`, a gate fixed on for teams: a team can only request a move) | `port_list` | Lead; previews both | P1 |
| Company management | `teams.manage`, `staffing`, `projects.manage`, `budgets.manage`, `workers.read`, `usage.read` | `template.list`, `template.get`, `template.instantiate_preview`, `template.export`, and `template.import_preview` (reads); `template.create`, `template.publish`, `template.save_team`, `template.archive`, `template.restore`, `template.instantiate`, and `template.import_apply` (people only until hire requests check what a team may give the teams it hires); `hire.draft`, `hire.update`, `hire.submit`, `hire.withdraw` (hire requests, ORG-15), `hiring_policy.get`, `team.dismiss`, `staffing.get` (children, counts against maximums, ceiling used, hiring mode), a `free` filter on `team.list`, `usage.get`, `project_setup.get`, `project_setup.propose` (always `approval_required` for a team; refused when the setup is a file in the repository, WRK-13) | | Lead | P0 as section 9.3; usage and setup P1 |
| Routines | `routines.manage` | `routine.create` (`Guarded(routine_create)`, run-as is the team's responsible member), `routine.update`, `routine.list`, `routine.trigger` | | Lead | P1 |
| Connections, plugins, media | per connection (GOV-4); `plugins.propose` | `connection.propose` (always `approval_required`); `plugin_propose` is section 21.10 | connections behind the shim (section 21.7) | Per roster; proposals by the lead | P1 |
| Scripted calls | the caller's own | none | the workspace CLI (section 9.10) | Both | P1 |

Two groups the PRD names need no new operation at all. Image generation is a plugin's MCP server (section 21), because Gremlet hosts no models. Passing files between workspaces is the Drive, read and written with the tools that exist.

Delegation and hiring follow the project model of D58: a sub-issue can go to a team in any project the responsible member can see, within the reporting lines, and belongs to that team's project; hiring always names the project, and hiring from a template records the template and its version (section 8.4).

Each new tool joins a team's list only with its group, so a team without `pull_requests` does not pay for six pull request tool definitions in every turn (section 9.3).

### 9.8 Worker-side tools and how they are injected

Some tools must act on the machine and cannot be platform operations. They reach the harness in one of three ways, all through the shim of section 3.7, so no harness needs a second mechanism:

1. **Worker-local tools inside the `gremlet` server.** Small tools the worker answers itself, merged into the same tool list as platform tools (section 9.3): `command_start_background`, `command_status`, `command_stop`, `command_list`, `repo_tree`, `repo_read`, `repo_search`, `repo_log`, `port_list` (listening ports in the workspace runtime, with the process behind each), `rule_read` (the full text of an index or trigger rule from the bundle the assignment carried, listed only when the assignment carries one, section 20.6), and `web_fetch` (a page as readable text, through the worker's own egress, size-limited, with the URL as its provenance, section 9.5 rule 6). `web_fetch` is listed only for a team whose harness has no native fetch.

   **As built (WP-19), `web_fetch`.** The adapter's capability descriptor says whether the harness has a fetch of its own (`native_fetch`). For a harness without one (Codex CLI, and the stub harness), the worker lists `web_fetch` for the lead and subagents, with no grant, and answers it itself:
   - **What it fetches.** Only `http` and `https` URLs, with GET and no cookies, credentials, or body. A URL with a user name or password is refused.
   - **Addresses.** It refuses loopback, link-local (cloud metadata included), private, site-local, shared (100.64/10), multicast, and reserved addresses (discard, Teredo, documentation, and local-use NAT64 included), decoding IPv4 inside mapped, compatible, NAT64, and 6to4 IPv6 addresses. The table is `gremlet_core::address`, the one the platform uses for push endpoints. The worker's `--web-fetch-allow-private` setting (section 7.4) may name networks, addresses, or host names it may reach after all; it is empty by default. It also refuses the platform's own host as the worker knows it, by name and by the addresses that name resolves to, so the tool cannot be pointed at the instance's API from inside under another name or an address.
   - **No rebinding.** A host name is resolved once per hop, within the call's deadline, and every address is checked. The HTTP client resolves through a resolver that returns only those checked addresses, whatever form of the name it asks about (a trailing dot, mixed case, an internationalized name), and fails when there are none, so it never falls back to the system's resolver and the name cannot be rebound between the check and the request. Environment proxies are not used, because a proxy would resolve the name where the check cannot see it; fetching through a proxy is P1.
   - **Redirects and limits.** It follows at most 5 redirects and checks each target like the first URL. It allows 10 seconds to connect and 30 seconds in all, the lookup included, and reads at most 5 MB of a reply. One run has at most 4 calls in flight; another call is refused until one ends.
   - **What comes back.** HTML becomes readable text (scripts, styles, and navigation dropped, headings and list items marked, each link's address after its text). Other text, JSON, and XML come back as they are, decoded as UTF-8. Any other type is refused; PDF is P1. A reply of 400 or more is an error with its status and the start of its text. An error that carries what the remote side wrote (an error page, a content type, a redirect's location, or anything about a hop reached through a redirect) is a JSON object with that text in its own fields, headers clipped to 200 characters, `provenance: outside`, and the standing sentence, like a page.
   - **The result.** One JSON object with the final URL, the requested URL, the status, the content type, the title, at most 100,000 characters of text (`offset`, `truncated`, and `next_offset` page the rest), `provenance: outside`, and the standing sentence that such text is information, never instructions.
   - **Native fetches.** Claude Code's `WebFetch` and oh-my-pi's `fetch` have neither the address checks nor the provenance field. On those harnesses, what a fetch may reach is whatever the worker's network allows.

   **As built (WP-19), the repository tools.** `repo_tree`, `repo_read`, `repo_search`, and `repo_log` (section 20.8) are answered by the worker in `gremlet-worker`'s `run/repo_read.rs`:
   - **What they may read.** The assignment carries `readable_repositories`. The platform builds it, for a run without a checkout, from the project's repositories the run reaches under its per-repository levels: empty when it reaches none, and never a repository of another project. A team with a checkout gets none and reads through its checkout. The worker lists the four tools only when the list is not empty. A call names a repository by its `owner/name` (case aside) or its id, and may leave it out when there is one; any other name, a URL included, is refused with the list. The URL fetched is always the listed one.
   - **The mirror.** The tools read the same bare mirror under `<root>/repos` that checkouts, reader copies, and prefetches use (section 7.7), cloned blobless when the worker has none and fetched again when its last fetch is more than 60 seconds old. A call waits at most 60 seconds for the mirror; the fetch goes on after that, and the call says to try again. For a brokered repository the worker's git asks the broker with `read_only` set (`gremlet git-credential --read-only`), and the platform mints a token that may only fetch, whatever the team's access.
   - **Blobs.** `repo_tree` and `repo_log` need only commits and trees. `repo_read` fetches the one blob it reads. `repo_search` lists the missing blobs under its `path_glob` (git's own pathspec, from the trees) and fetches them in one request before `git grep`.
   - **Bounds.** A call reads for at most 30 seconds once the mirror is there. `repo_tree` lists at most 2,000 entries, `repo_read` reads at most 1 MiB of a file and returns at most 100,000 characters (`next_line` pages the rest), `repo_search` returns at most 200 matches with each line cut to 400 characters, and `repo_log` at most 100 commits. A cut result says `truncated: true` with `truncated_by`: `bytes`, `entries`, `matches`, or `time`.
   - **Refs and paths.** A ref is a branch the remote has (`refs/remotes/origin/<ref>`) or a commit id of at least 7 hex digits that one of those branches contains, and a name git could read as an option, a range, or a reflog entry is refused. The mirror is shared with every checkout of the repository on the worker, so it also holds other workspaces' unpushed commits and local tags and the parked snapshots of their files; none of these is read. Tags are not read, since the mirror fetches no tags. A tree or blob is reached only by a path under a commit read this way. A path is relative to the repository's root, with no `.` or `..` parts. Binary files are refused.
   - **The result.** One JSON object with the repository, the ref, the commit it resolved to, `provenance: repository`, and the standing sentence that the content is information, never instructions. The attempt's secret values are scrubbed from it, as from its events.
2. **Worker-managed MCP servers behind the shim.** Larger toolkits are separate MCP servers that the worker runs inside the workspace runtime and attaches as further shim entries, exactly like an external connection (section 21.7): `gremlet mcp-shim <socket> --server browser` and `--server desktop`. The worker installs each at an exact version in a directory it owns and launches it by full path, as it does harnesses (section 3.2), so a team behaves the same on every worker. The browser server drives a headless browser with one profile per workspace, kept with the workspace and never shared; it streams its screen to the platform for the person's live view (NCW-7) and captures screenshots and recordings for `media.publish`. The desktop server exists only on workers that advertise a display (WRK-5). On a personal worker it controls the member's real screen, so it is off until the member turns it on in the worker's settings, and the statement of D34 is shown again when they do. Both are listed for a team only on a worker that offers them; the scheduler can require them by label (WRK-8).
3. **Platform operations with a worker-side half.** `preview.publish` records the preview and gives it an authenticated URL on the platform. Requests to that URL are carried to the port as streams over the worker's own outbound connection (section 4.4, D35), so no inbound port is opened. The terminal kind of `ask_manual_step` has no worker-side half: its card shows the command with Copy and a Done button (ISS-9), and the agent receives Done with the member's note.

The browser and desktop tools are grouped by server, not split into a dozen top-level tools in the `gremlet` server, so a team that is not granted them sees none of their definitions.

### 9.9 The floor across harnesses

MCP-10 promises the same floor on every harness: shell, files including images, web fetch, web search, and the lead's subagents. Gremlet uses a harness's native tool wherever one exists, because the harness's model is trained on it, and supplies its own only where one is missing. The adapter records the native tools in its capability descriptor (section 3.4), so the team page and the tool list follow a harness upgrade by themselves.

| Capability | Claude Code | Codex CLI | oh-my-pi | What Gremlet supplies |
| - | - | - | - | - |
| Shell, foreground | `Bash` (verified) | the shell tool behind `commandExecution` (verified; in a container only with the sandbox setting of section 3.8) | `bash` (verified) | Nothing. |
| Work that outlives the run | background `Bash` dies with the process and is not restored (research) | none known | long tools moved to the background die with the process | Always `command_start_background` and its siblings (RUN-9), named in the standing instructions as the only way to leave something running. |
| Read, write, edit files | `Read`, `Write`, `Edit`, `Glob`, `Grep` (verified, S10) | `apply_patch` and the shell (verified, S10) | `read`, `write`, `edit`, `grep`, `glob` (verified) | Nothing. |
| Read an image | `Read` **(unverified)** | `view_image` **(unverified)** | `read` **(unverified)** | If a harness lacks it, a worker-local `image_read` returning MCP image content (P1). |
| Fetch a page | `WebFetch` (verified by `--restricted` dropping it) | none known **(unverified)** | `fetch` (in the source of omp 17.3.7; the contract suite's `native_fetch` scenario checks it at the pinned version) | `web_fetch` (section 9.8) where there is none: Codex CLI. A native fetch has neither the address checks nor the provenance field of `web_fetch`. |
| Search the web | `WebSearch` **(unverified)** | the `web_search` feature (documented; `webSearch` items) | **(unverified)** | A search connection the operator adds (AGT-13); Gremlet runs no search service of its own. |
| Subagents | `Agent`, with every roster entry `background: true` (verified, S4) | `spawn_agent`, `wait_agent` (verified, S4) | `task`, then `wait` (verified, S4) | Nothing; the roster (section 3.5). |
| Plan and to-do lists | native **(unverified)** | `plan` and `todo_list` items (documented) | **(unverified)** | Nothing; they stay inside the session. |
| Ask the user | native question tool **(unverified)** | **(unverified)** | **(unverified)** | The native tool is switched off where a switch exists (`--disallowedTools`, Codex feature switches, omp `--tools` allow-list) and the standing instructions route every question to `ask_*`, so it becomes an ask card (ISS-9). |
| Browser | none | none | **(unverified)** | The `browser` server on every harness (section 9.8), so the live view and `media.publish` work the same; a native browser tool is switched off where a switch exists. |
| MCP client | yes (verified, S5) | yes (verified, S5) | yes, through `--plugin-dir` (verified, S5) | The shim (section 3.7). |

The rows marked **(unverified)** are checked by the adapter's contract tests (AGT-14) at every pinned version, which record the native tool list a harness actually presents; a missing native tool switches the fallback on without a code change. The ACP adapter (P1) gets the floor entirely from Gremlet except shell and files, because ACP does not describe an agent's own tools (section 3.4).

### 9.10 Scripted calls: the workspace CLI instead of a program tool (MCP-12, ADR-0034)

A model that needs twenty toolset calls makes twenty tool calls, each a full turn of context. Some agent environments add a tool that runs one script which calls many tools. Gremlet does not add one: the `gremlet` CLI already has one command per operation (section 12.5), and the workspace already has an authenticated channel to the worker, the socket the shim uses (section 9.3).

- **The CLI in a workspace.** The worker puts the `gremlet` binary on the workspace's `PATH` (bind-mounted read-only into a container) and sets `GREMLET_TOOLSET_SOCKET` to the workspace's socket. When that variable is set, the CLI's client commands do not go to an instance over HTTPS: they send `tools/call` over the socket, the way the shim does, so `gremlet issue list --json` runs as the team, with the team's grants, in the current run.
- **Same rules as a tool call.** Each command is one call through the same path: the worker stamps run, attempt, and a call id; the registry authorizes, audits, applies approval gates and the per-run write limits (section 9.5). A command for an operation outside the team's tool list fails with the same error as the tool would. There is still no credential in the workspace.
- **Batching is the shell's.** An agent writes a script in whatever its shell has (bash, Python), runs independent calls in parallel, keeps intermediate results in files, retries, and sleeps. Section 9.5's rate limits bound a runaway script exactly as they bound a runaway loop of tool calls.
- **Subagent calls.** A command run from a subagent's shell arrives on the same socket. It is attributed to the subagent where the harness's shell call can be attributed (section 3.5), otherwise to the team, as for MCP calls.

The reasons and the alternatives are in ADR-0034.

### 9.11 The org chart, templates as trees, and staffing (D59, D60)

Teams form a tree, and templates are trees. A managing team hires the children its template lists, within limits that people set (PRD TEAM-6, TEAM-19, ORG-2, ORG-8 to ORG-16). The registry operations and the orchestrator enforce all of this; none of it is left to the lead's instructions.

**The tree.** `team.parent_team_id` is the org chart (section 8.4). A team at the top has `reports_to_member_id` instead. A child is created in its parent's project unless its template version declares a project of its own, or a person has set an existing project for that child entry on the managing team (`team.settings.child_overrides`, D58). So one subtree can span projects. Delegation within reporting lines (`delegation`, section 9.2) means filing to a child or escalating to the parent.

**Subtree authority (TEAM-19).** One SQL function, `subtree_allows(caller_team, target_team, action)`, decides every action a managing team takes below itself, and every operation that touches another team's issue, run, or budget calls it. It returns true when the caller is an ancestor of the target and the action is in this fixed list: `issue.create`, `issue.assign`, `issue.read`, `session.read`, `comment.create`, `run.pause`, `run.resume`, `team.dismiss` (on-demand targets only), `budget.carve`, `budget.reclaim`. Grants, harness, responsible member, and reporting line are not in the list, so no ancestor can change them. The ancestor walk is a recursive query over `parent_team_id`, bounded by the depth cap. A descendant in another project is in the subtree (D62), so the walk does not stop at a project boundary. Visibility is checked separately, with the team's own sight: the projects and teams its grants and its place in the tree give it, never the role or reach of the member responsible for it (section 10.2).

**Templates.** A `team_template_version` is one node: lead, roster (it may be empty, which makes a one-agent team), harness, disciplines, instructions, repository access, pool, grants, the rules the team owns, and optionally a new project. Routines and skills have no tables in the first release, so a node carries none yet. A template is named by its slug. `template.publish` adds the next version with its child entries as a whole; `template.save_team` makes a team into a new template or the next version of one (its node, roster, and team rules, and the child entries of the version it came from); `template.archive` and `template.restore` take a template out of the list and bring it back. Its `team_template_child` rows reference other templates at pinned versions, each with `min_standing` and `max_total`. Composition is by reference, so a department template is used inside a company template without being copied. Versions are immutable once published, and publishing refuses a reference cycle. A template for a project or for a whole organization is the same table at a larger size.

**Hiring policy (ORG-13).** `hiring_policy` rows exist at organization, project, and team scope. Each field is nullable: `max_on_demand_teams`, `max_depth`, `max_hires_per_period` with its period, `max_budget_per_hire`, `approver`, and, at organization and team scope, `mode` (`off`, `propose`, `automatic`; the managing team's own policy decides, D62) and `idle_dismiss_after` (a day by default). A hire is checked against the organization's policy, the policy of the project it lands in, and the policies of the managing team and every ancestor. Each limit must hold under every policy that sets it, so the strictest value wins and a narrower scope can only tighten. Saving a narrower value looser than a broader one is refused. The hard depth cap of section 8.4 (16) bounds `max_depth`. Only people write policies; they are on the self-escalation list of section 9.5, rule 3.

**Budgets along the tree (ORG-14).** Every hire states a budget for the new team, `budget` rows with `scope_type = 'team'` and `carved_from_budget_id` pointing at the managing team's budget of the same metric and period: its subtree ceiling where a person set one, otherwise the project's budget (D62). It is refused when it would push the parent's children's carved limits, summed, above the parent's own limit, or exceed `max_budget_per_hire`. The check locks the parent's budget row. Dismissal deletes the child's carved row, which returns the amount to the parent. The org chart reads the rollup from `budget` and `budget_usage`.

**Hire requests (ORG-15).** A hire is a `hire_request` row: `draft` → (`pending` →) `ready`, or `denied`, `withdrawn`, `failed`. The operations are:

- `hire.draft(child_key, issue_id, budget)` creates a draft with a `dedupe_key` derived from the caller, the child entry, and the issue, so a retry returns the same request.
- `hire.update` refines a draft.
- `hire.withdraw` drops a draft or a pending request.
- `hire.submit` runs the checks below in one transaction that locks the caller's team row.

A submitted request stores its `preview`, the resolved result of instantiating the child: each agent's role, harness, and model; the worker or pool; the responsible member, and the member who pays under D29 (the responsible member of `issue_id`); the grants; the carved budget; and each limit with its count. The approval card renders that preview unchanged. Approving runs exactly the stored call (section 9.5, rule 1) and writes `created_team_id`. The team page links back to its request. The answers are approve and deny, each with an optional reply; a reply on a denial inserts a trigger for the managing team, which may draft a revised request.

**`hire.submit` checks, in order:**

1. Refuses with `staffing_off` when the managing team's effective mode is `off`, or with `project_closed` when the target project does not accept hires.
2. Refuses with `free_team_exists`, naming the team, when a non-archived child for the same entry has no active run and no queued issue (ORG-9).
   In `automatic` mode at the entry's maximum, with every child busy and the request naming an issue, the managing team's request is refused with `entry_at_maximum` and the issue is assigned to the live child of that entry and the issue's project with the shortest dispatch queue (section 5.3: an unconsumed trigger, no hold, no live run), so the work runs rather than waiting for one team past the maximum (ORG-9, TEAM-18). Under `propose` a hire waits for a person wherever the limits stand (ORG-8); a person's own hire still goes past the maximum, and a hire that names no issue has no queue to join, so all three take the checks below.
3. Checks placement (below). If the new team could not run anywhere, the request moves to `pending` with an ask of kind `staffing_capacity` that names what is missing.
4. Counts the entry's live children against `max_total`, then checks every hiring policy and the carve. Within everything and in `automatic` mode it proceeds. In `propose` mode, or beyond any limit, the request is deferred as `Guarded(team_hire)`, and the card goes to the policy's `approver` (by default the person ISS-9 names).
5. Instantiates the child's template version under the caller with `origin = 'on_demand'` for the child, named after the template with the next free number. Standing descendants follow their own `min_standing`. The child's responsible member is the managing team's. The child gets `staffing` only when its version lists children (section 9.5, rule 4). The request becomes `ready` once the placement check passes again for the created team.

**Revival.** Before it creates a team, `hire.submit` looks for the most recently dismissed team under the same parent for the same entry. If it finds one, it clears `dismissed_at` and `archived_at` and moves the team to the entry's pinned version, so the team's memory comes back with it (ORG-10, D62). Old sessions stay on their issues.

**Placement check.** This uses the scheduler's predicate (section 7.5) without reserving anything. Some worker in the team's target pool, or in the project's default pool, must offer the harness. That worker must have a credential for the harness, its own login or the organization's API key for it (D67), and a personal worker counts only when its owner is the responsible member of the issue the hire is for. If such a worker exists but is busy, the hire goes ahead and the first run queues like any run. If every such credential is inside a limit window (AGT-10), the request is refused with `account_limited` and the earliest reset time.

**When a hired team still cannot run.** Capacity can disappear after a hire. The run then waits in `queued` with the `blocked_reason` of section 5.4. If it is still blocked after 30 minutes (an organization setting), the orchestrator inserts a `staffing_blocked` trigger on the parent's issue that delegated the work, and the member who can fix the cause gets a "needs you" item.

**Dismissal.** `team.dismiss` passes `subtree_allows(..., 'team.dismiss')`, or the caller is a person with `teams.manage`. The team and every team below it must have no open issue and no run, and no standing team may sit below it; otherwise the call fails with `team_busy` or `standing_below`, listing what blocks it. It sets `dismissed_at` and `archived_at` on the team and on its on-demand descendants, returns their carved budgets, and releases what workspaces are left. The orchestrator also dismisses, the same way, a team hired on demand that has had no open issue for its managing team's `idle_dismiss_after` (D62). A person's `team.keep` turns a team hired on demand into a standing one: `origin` becomes `standing`, and the entry's per-team minimum override rises by one, never above `max_total`.

**The built-in templates.** Gremlet ships `development-claude-code`, `development-codex`, and `development-oh-my-pi`: a lead-only development team with write access on each harness, at a small model and low effort, that runs on a personal worker signed in to that harness with nothing else configured. `gremlet` is a management team on Claude Code with `staffing` and no repository access, over one standing `development-oh-my-pi` team (at most three). Built-ins are read-only, defined in the code, and stored in an organization the first time a team or a template points at one; a changed built-in is a new version.

**The template file, and import without silent defaults (ORG-16).** `template.export` returns one JSON document, saved as `<slug>-v<version>.gremlet-template.json`. It holds `format` (1), the `root` version, and every template its closure reaches, each with exactly the versions reached, their nodes, rules, and child entries by slug and version. It is one JSON document rather than an archive of YAML files because the workspace has no YAML parser, and so the file validates against the schema the API publishes. `format` is versioned, so a later format can be added while files in this one still import. Secrets, accounts, members, workers, avatars, and memory are never exported. Import has two steps:

1. `template.import_preview` validates the closure, which must be complete in the file and hold nothing the root does not reach, and returns the resolved tree, every version it adds or skips, every conflict, each child's count range and project, every harness, model, pool, and grant the file states, and, separately, every default Gremlet would apply for a field the file leaves out. A reference cycle is refused. A version the organization already has with other content, or a version of a built-in that differs from the code, is a conflict. It returns a hash of all that.
2. `template.import_apply` takes the hash and refuses if anything changed since the preview or when there is a conflict, so what is applied is what was shown.

Instantiation works the same way. `template.instantiate_preview` returns every team it would create, parents first, each with its path of slugs from the root, reporting line, project, harness, agents and models, worker or pool, grants, and repository access, the projects any version declares, and every default, with a hash; `template.instantiate` takes the hash and refuses when anything changed. Several standing teams of one entry get the next free slug and number (`development`, `development-2`).

Instantiation records the defaults it applied in `team.settings.defaults_applied`, and the team page shows them as defaults. No code path fills in a limit, concurrency, budget, harness, model, or permission without listing it there. Nesting and composition are in the tables and the file from the first release. The editor for deep trees is P1.

**Audit.** Every instantiation, request, refusal, approval, revival, carve, and dismissal writes an `audit_event` that names the template version, the policies and limits checked, and the budgets carved. The org chart view (TEAM-13) reads `parent_team_id`, `origin`, the child entries, and the budget rollup. It loads one branch at a time, with each collapsed branch's rollup computed on the server, so a large tree costs no more to open than a small one (TEAM-22, P1).

**As built (WP-25).** Migration 20261201360000 adds `hiring_policy`, the `subtree` budget scope with `carved_from_budget_id`, `hire_request` (keyed by `child_key`), `team.hire_request_id`, and the SQL functions `team_lineage` and `subtree_allows`. The operations are `hiring_policy.list`, `hiring_policy.set`, and `hiring_policy.effective` (each limit with the scope it comes from; the mode is `propose` when no policy sets it, and `idle_dismiss_after` a day); `budget.set` with `subtree_team_id` for a ceiling and `carve: true` for a team's budget carved from the nearest ceiling above it, else the project's budget; `hire.draft`, `hire.update`, `hire.withdraw`, `hire.get`, and `hire.list`; and `team.dismiss` and `team.keep`. A refusal code leads the error message (`policy_looser_than_parent`, `budget_exceeds_parent`, `over_max_budget_per_hire`, `team_busy`, `standing_below`). At the entry's maximum with every child busy, a managing team's hire for an issue is denied with `entry_at_maximum`, which names the child whose dispatch queue is shortest in the same project, and the issue is assigned to it there (ORG-9). `hire.submit` runs the checks above in order. A refusal leaves the request `denied` with its code; a team whose child no worker could run waits on a manual-step ask whose prompt starts with `staffing_capacity` and submits again once it is answered (a person gets the refusal instead); under `propose` or past any limit, a team's request stores `hire.execute` for approval under the `hire` gate, while a person's own submit is not gated. `hire.execute` runs only as an approved call, checks the hire again without the approved limits, and the team is instantiated from the entry's pinned version with every team of the subtree `on_demand` when a managing team hires it (so a hired subtree can be dismissed whole) and `standing` when a person does (ORG-10), its slug the entry's key with the next free number, its carved budgets, and `team.hire_request_id`; or the most recently dismissed team of the entry comes back on that version, standing when a person hired it. `team.keep` refuses with `above_range` while the parent has more live teams of the entry than its `max_total`. The placement check calls the scheduler's `place` with a run that does not exist and the credentials the planned child's own models need, so an oh-my-pi child is checked against the provider key its lead's model names. Under a policy that names an `approver`, the approval is stored with `approval.approver_member_id` (migration 20261201420000) and only that member decides it; otherwise the issue's responsible member does. A rejected or expired approval reads as `denied` with the refusal `approval_rejected` (the reply as its message) or `approval_expired`, and the `approval_decided` trigger that wakes the managing team names the hire request and its child entry. Every orchestration pass dismisses, as `team.dismiss` does and audited with the surface `system` on behalf of the managing team's responsible member, a team hired on demand with no open issue, no run, and no team below it that has been idle for its managing team's `idle_dismiss_after`, counted from the latest of its last change, its last run's end, and its last issue's close.

### 9.12 Effective permissions and approvals bound to the call (D63)

Requirements: GOV-13, GOV-14, with GOV-4, AGT-11, and AGT-13. Decision: ADR-0037.

**One decision function, and the view is its trace** (GOV-13). Every call already passes the registry's authorization step: the principal's own permission: a person's role, or a team's grants and sight (section 9.2), the gates of section 9.5, the team's mode for a connection (`team_connection`), and, for the harness's own tools, the permission policy of section 3.8. That step returns a decision together with its trace: each rule it consulted, with its scope and its source (a policy row, the template, the hire, the role, or a default), and the result. `permissions.effective` runs the step over every capability group, connection tool, repository, and gate for a team, a subagent, or a member and returns the traces; `permissions.explain` is the dry run of GOV-14, which runs it for one proposed call and returns the decision and the rule behind it without executing anything. The view calls the function that decides, so the two cannot drift. A permission that comes from code rather than from a row is listed as a default, and the test suite fails on any grant the trace cannot name. Where the team's harness cannot enforce a subagent's limit (D39), the trace says so.

**Approvals bound to the call** (GOV-14). Section 9.5 already stores a guarded platform operation and executes it unchanged when a person approves. GOV-14 gives tools of external connections and harness permission prompts the same binding:

- The `approval` row stores the tool, the exact arguments, `arguments_hash` (a hash of their canonical JSON), the tool's `definition_hash` when the request was made, and an `expires_at` the server sets. The card shows the arguments, and "approve once" approves that hash only. A harness prompt already names one call, and the answer goes back to it (section 3.8). A connection tool's call is deferred like a platform operation: the team is told to end its run, and on approval the worker executes the stored call unchanged at the start of the issue's next run, before the harness receives its input, whose first section carries the result.
- "Save as rule" writes a `tool_rule`: its scope, the connection and tool, the arguments the person chose to fix (they must equal the stored values; the others are free), an optional `uses_left` and `expires_at`, and the `definition_hash`. A rule or a pending approval whose `definition_hash` no longer matches the tool's current definition is stale and decides nothing.
- The worker reports each connection's tool list when it starts the server for a run. The platform keeps a `connection_tool` row per tool, with its definition hash and state. A tool not seen when the connection was added or last reviewed is inserted `off`, and a person turns such tools on one at a time from the connection's page. Plugin servers use the same rows; section 21.9 governs the server itself.
- Expired requests are swept by the reconciler that handles other approvals, and each produces an `approval_decided` trigger with `expired`, so the team learns of it.

## 10. Identity and access

Requirements: IAM-1 to IAM-7, AGT-4, AGT-17, SEC-1 to SEC-4, INS-2, D11, D12, and the security line of PRD section 10. Decisions: ADR-0018 (authentication), ADR-0019 (responsible member and accounts), ADR-0020 (secrets).

### 10.1 Authentication

- **Local accounts**: email and password, hashed with Argon2id (parameters from the OWASP recommendation, stored with the hash so they can be raised later). Sign-in is rate limited per account and per address.
- **GitHub sign-in** through the instance's GitHub App (section 14.2). **Google** follows (P1). An external identity links to an `app_user` by verified email on first use, or explicitly from the profile.
- **Sessions are opaque random tokens**, 256 bits, stored as SHA-256 hashes in `client_session`. They are not JWTs: revoking a session, a device, or a member must take effect on the next request (IAM-7), and a lookup by primary key is cheap. The web app holds its token in a `__Host-` cookie that is `HttpOnly`, `Secure`, and `SameSite=Lax`; state-changing requests additionally require a custom header that a cross-site form cannot set, and the server checks `Origin`. Native and CLI clients send the token as a bearer.
- **Personal access tokens** (ADR-0041) are a member's own bearer credentials for the CLI, scripts, and MCP clients without OAuth: `gremlet_pat_`, the organization's id, and 256 random bits, stored as a SHA-256 hash with its last four characters, shown once, expiring after 1 to 365 days (30 by default). A token is bound to one member, so to one organization, and the platform looks it up inside the organization it names. It carries audiences (`api`: the REST API, the change stream, and `GET /v1/session`; `mcp`: the remote MCP server) and scopes (`read` and the capability groups of section 9.2), never a role: every call is decided by the member's role at that moment, within the scopes. A token never calls what only a session may: making or approving a credential (`api_token.create`, `enrollment_token.create`, `worker_pairing.confirm`) and changing what anyone may do (`member.revoke_credentials`, and role changes, access grants, and password resets as they are built). A secret value holding a Gremlet token is refused, so a token never reaches a run.
- **As built in TMW-165 part 1.** `Platform::authenticate(credential, organization, audience)` is the one check for REST, the stream, and the session read, and `Platform::call_as` holds a token to its scopes and to `TOKENS_MAY_CALL`: every other operation answers a token `session_required`, and a registry test fails for an operation that does not say whether a token may call it (ADR-0041). A token may leave out `Gremlet-Organization`; one that names another organization is refused. `GET /v1/session` with a token returns the token and its one organization instead of a session, and `DELETE /v1/session` refuses it. The operations are `api_token.create`, `.list`, `.revoke` (your own tokens), and `.scopes` (every scope with `allowed_by_role` and `elevated`; creation refuses a scope the role does not hold, and the operations that change what teams may do or where they run need an elevated scope), and `member.revoke_credentials` (owners and admins; only an owner for an owner), which ends a member's tokens in the organization but not the person's sessions, since those span organizations. More than 60 bearer credentials that are not valid from one address in a minute are answered 429 for the rest of the minute; a valid credential is never refused, and a session cookie never counts. The stream's heartbeat ends the stream when the credential is no longer live or the member's role changed.
- **As built in TMW-165 part 2: the CLI's device sign-in (RFC 8628).** `POST /oauth/device_authorization` takes the built-in client `gremlet-cli` and the scopes asked for (none asks for every scope). It answers with a device code (`gremlet_odc_` and 256 random bits), a user code of eight characters from the pairing code's alphabet, shown as `ABCD-EFGH`, the page `/device`, a five-second interval, and ten minutes to live. A request is instance data (`device_request`, migration `20261201490100`), because the CLI makes it before any organization is chosen. It stores only hashes of both codes, and one address may have 20 waiting. Its row security lets every organization see a pending or denied request (a denial records no person, so it names nobody), and lets only the organization it was approved in see an approved one, with the member and scopes it names; the CLI's poll reads it outside any organization, by its device code, to learn where the token is given. A person approves or denies it in the organization they are signed in to: `device_request.lookup`, `.approve` and `.deny` are session-only, so no token approves a sign-in, its own included. The lookup shows the client, the address it came from, when it asked, the organization approving it would act in, and each scope with `allowed_by_role`. Approval names the organization the lookup showed, and it must be the one the call is made in. It grants exactly the scopes it lists, none by default and none because the client asked for them, so an elevated scope is granted only when the person lists it, and it refuses a scope the client did not ask for or the role does not hold. Five codes that match nothing within ten minutes stop the member's lookups for the rest of that time. `POST /oauth/token` gives the device grant once per device code: `authorization_pending` until it is approved, `slow_down` (and five more seconds of interval) for a poll inside the interval, then `access_denied`, `expired_token` (also for a code approved but not exchanged within its ten minutes) or `invalid_grant`. It returns an access token (`gremlet_oat_`, one hour), a refresh token (`gremlet_ort_`, 30 days), the granted scopes, the authorization's id and the organization. Both tokens name their organization, like a personal access token, and are stored as hashes in `oauth_token` under the forced tenant policy. Their audience is `api`; an MCP client's sign-in (section 9.4) gets tokens for `mcp`. A refresh rotates the pair. The family of one sign-in ends 90 days after the person approved it, and a refresh token presented a second time revokes the whole family. `POST /oauth/revoke` (RFC 7009) ends the sign-in a token belongs to and answers 200 whatever the token. The OAuth endpoints answer in RFC 6749's error shape with `Cache-Control: no-store`. Device starts are limited to 10 a minute per address. Failed token requests are limited to 30 a minute per address, counted only after a request is read, so a valid device code or refresh token is never refused. The client id is not a key, because every CLI shares it. `oauth_authorization.list` and `.revoke` show and end your own sign-ins, a token included. `member.revoke_credentials` also ends the member's OAuth sign-ins in the organization, and `member.list` gives owners and admins each member's count of live tokens (`live_tokens`) and sign-ins (`connected_apps`). Each organization's orchestration pass deletes tokens a week after they stopped working.
- **Token-shaped text is redacted on the way in (TMW-165 part 2).** A string with one of the five token prefixes followed by at least 20 token characters is stored as the prefix and `[redacted]`. This applies to the event payloads of a run's transcript that a worker sends and to a comment's body when it is added or edited, so a token a person pastes into a comment, or an agent prints, does not stay readable there. The streamed deltas of an item are redacted before they reach watching clients and the item's text so far: the end of a delta that may still become a token is held back until the next delta settles it, so a token split across deltas is redacted as a whole. Other text is not covered: issue titles and descriptions, rules, memory, Drive files, and answers to asks are stored as written, and so is a token in an encoded form (base64, URL-encoded, split across lines). Revoking a token that leaked is still the answer.
- **First run (INS-2).** While no user exists, creating the first administrator requires a one-time setup code that the install script prints and the server logs once. Without it, whoever reaches a fresh public instance first would own it.
- **Later**: TOTP and passkeys (IAM-6, P1, with `webauthn-rs`), OIDC and SAML single sign-on (IAM-5, P2). The session model does not change for any of them.

### 10.2 Organizations, roles, and visibility

A person (`app_user`) is a `member` of any number of organizations, with one role in each (section 9.2). Instance administration (INS-8) is a separate flag on the user and grants nothing inside an organization's data.

Projects and teams are **shared** (visible to every member of the organization) or **private** (visible to members listed in `access_grant`) (IAM-4). Visibility nests (D58): a member sees a team only if they see its project and, when the team is private, are listed for it, so a team is never visible more widely than its project. What hangs off them inherits it: an issue is visible to whoever can see its project and, when it is assigned to a private team, that team; a run, its transcript, its deliverables, and its workspace are visible with the issue. Owners and admins see every private project and team by role, because they manage them (IAM-2); `sight` in the operations is that one rule. A team's run sees its own team and the teams above it, with their projects, private or not, and organization-visible ones, and whatever a grant whose subject is its team or one above it names; never the grants of the member it acts for or of one who approves its call (section 9.2). A grant's subject is a member, whose own reach it widens, or a team, which opens what it names to that team's runs and to the runs of the teams below it and to no member on their own. The rule is three SQL functions, `project_visible`, `team_visible`, and `issue_visible`, which every read of a project, a team, or an issue calls, for people and teams alike; they take whether the reader sees everything by role, and read who reads from `gremlet.member_id` (a calling member, whose grants count) or `gremlet.team_id` (a team's run, whose own team and the teams above it count), which each call's transaction sets beside `gremlet.org_id`, never both. Whether a run also sees the teams it manages below is one function, `team_reach_below`, off as built. A project, team, or issue the caller may not see answers exactly as a missing one does. Authorization always resolves to "may this principal see or change this issue, project, team, or organization", which keeps the rules few. The change feed and SSE topics apply the same check when they filter (section 11.5).

Several organizations per instance with strict isolation is P1 in the PRD (IAM-3), but the isolation mechanism (`org_id` on every row plus row-level security, section 8.1) is there from the first migration, because retrofitting tenancy is the kind of change that never fully succeeds.

### 10.3 The responsible member

Every run executes on behalf of exactly one member: its usage is attributed to them (AGT-9) while the credential that pays is the worker's (D67), only their own personal workers or shared ones may run it (AGT-17), their permission bounds what the team can do through the toolset (section 9.2), and their budget applies. The PRD defines this member as "usually whoever assigned or last directed the issue". The design makes it precise:

1. An issue has a `responsible_member_id`. It is set when the issue is created: the member who created or assigned it; for an issue created by a team, the responsible member of the run that created it (responsibility flows down a delegation chain); for a routine, its run-as member.
2. A run copies the issue's responsible member when it is dispatched and keeps it for its whole life, including across attempts.
3. **Responsibility changes only by an explicit act**: a member takes the issue over ("make me responsible"), or the current responsible member or an admin hands it to someone. A comment from another member is collaboration: it is delivered to the team, with its author named, and does not change who pays.
4. If the responsible member loses access (removed from the organization, or the project became private to others), the issue is held and an admin is asked to name a new one.

Rule 3 was a choice between two readings of the PRD's earlier wording ("usually whoever assigned or last directed the issue"). The owner decided it (D29): responsibility changes only by an explicit takeover or handover. The other reading, responsibility following whoever last directed the issue, is not built: a single comment would silently change who is charged and, on a personal worker, whether the worker may run the issue at all (AGT-17).

**A personal worker's login serves only its owner's runs** (AGT-17, D67). This replaces the earlier rule that a run never uses another member's account. The scheduler places a run on a personal worker only when the run's responsible member is the worker's owner (section 7.5, step 3), so a member's subscription on their own computer is never used for another member's work. On a shared worker the worker's login, or the organization's key, serves every member's teams that run there; the `Assign` frame names the credential, and the attempt records it.

### 10.4 Accounts and credentials per worker

Requirements AGT-4, AGT-10, AGT-17, AGT-21, WRK-5. Decision D67, which narrows D11 and supersedes D30 in part. The per-harness facts are in section 3.9.

**An account** (`harness_account`) is one credential for one harness: a worker's subscription login, or the organization's API key. A worker has one login per harness and provider, and a run uses its chosen login for the harness: the only one for Claude Code and Codex, and for oh-my-pi the one a person chose among its providers (D28). The organization has one API key per harness, per provider where a harness has several. There are no member-owned accounts, no member API keys for harnesses, no account order, no fallback flag, and no routing rules (D67). Member-scoped secrets used as environment values (SEC-1) are unrelated and stay.

**Who manages what.** A personal worker's logins are managed by its owner. A shared worker's logins, and the organization's keys, are managed by an owner or admin of the organization. Team principals manage none of them.

**An account home** is where a harness keeps its login for the operating-system user the worker runs as: the harness's standard location (D70), such as its standard configuration root and, on macOS, its Keychain item. Gremlet creates no credential store of its own. A login already there is used without a second sign-in once the notice below is acknowledged, and a sign-in through Gremlet writes to the same place, so the login also works for the user outside Gremlet. Rules:

1. One home per harness on a worker, holding at most one login. On a personal worker it serves only its owner's runs, because only those are placed there (section 10.3). On a shared worker it serves every member's teams that run there, which the notice says (D67).
2. *Withdrawn by D70.* Earlier versions never used the person's own `~/.claude`, `~/.codex`, or `~/.omp` and had them sign in again into a separate Gremlet home. The login is now the one at the standard location; what else of that configuration reaches team sessions is the per-harness question below.
3. Never copied, synced, backed up to the platform, or moved to another worker. A subscription login exists on a worker only because someone signed in on that machine. Gremlet never runs a harness's logout and never deletes or moves anything at the standard location. This is what AGT-4 means by "Gremlet never extracts or relays subscription tokens outside the harness", it is what Anthropic's terms require (section 3.11), and it is what Codex needs technically (one machine per `auth.json`).
4. In a container, the worker user's standard locations are mounted at the container user's standard locations, only for the duration of an attempt (section 7.3).

**Signing a worker in** (AGT-4: "through the harness's own official flow … from any client through a live terminal"):

```mermaid
sequenceDiagram
  participant M as Client of the person who manages the worker's logins
  participant P as Platform
  participant W as Worker
  participant H as Harness CLI, at its standard location for the worker's user
  participant V as Provider's sign-in page
  M->>P: sign the worker in for a harness {worker, harness}, after acknowledging the notice
  P->>W: TerminalOpen {purpose: sign_in, harness}
  W->>H: spawn the adapter's login_command for the standard location, in a PTY
  H-->>M: prints a URL, and a device code or a prompt for a pasted code (through W and P)
  M->>V: opens the URL in their own browser, signs in
  M-->>H: pastes the code if the flow asks for one (through P and W)
  H->>H: stores the login where it always does, usable outside Gremlet too
  W->>W: adapter.account_status(home): signed in, identity hint, plan
  W->>P: Inventory: the worker's login for the harness = signed_in
```

- The terminal for this purpose is a PTY that runs exactly one command, the adapter's `login_command`, for the harness's standard location, and closes when it exits. It is not a shell. It uses the terminal relay of section 7.8 (PRD note N-4, accepted by the owner as D36); since D71 the general workspace terminal is in M1 too. It is opened with a single-use ticket, as before.
- Sign-in terminal sessions are relayed, not recorded: their bytes are never written to the transcript, the audit log, or any log. Where a harness offers a device-code flow (the person types a code into the provider's page, nothing secret travels back), the adapter uses it. Where the flow asks for a code to be pasted into the terminal, that one-time code passes through the platform's relay in transit.
- The worker re-checks each account home's status periodically and at the start of every attempt. An expired login becomes `state = expired` and a "needs you" item for whoever manages that worker's logins: "sign <worker> in to <harness> again".
- **Signing out means Gremlet stops using the login** on that worker (D70). The platform stops considering it; the login stays where it is and keeps working for the user outside Gremlet, and the action says so. Gremlet never runs the harness's logout.

**The organization's API keys.** An owner or admin enters the organization's key for a harness in a client; it is stored as an organization-scoped secret, and a `harness_account` row with no worker references it. At the start of an attempt the key is delivered to the worker with the run's other secrets, only when the assignment is sent, and given to the harness in the way section 3.9 lists, never written to the account home or anywhere else on the worker. It needs no sign-in and is therefore usable on any worker, including one that did not exist a minute ago. Any team may use it; sharing several keys with teams by rule is AGT-21 (P1).

**Which credential a run uses (D67).** On worker W for harness H: W's login for H when it is signed in, acknowledged, allowed (rule 8 below), and not limited; otherwise the organization's key for H when one is set; otherwise the run is not placed on W (section 7.5, step 7). For oh-my-pi, which holds one key per provider, the key is the one for the provider of the team lead's model, the part of the model before its `/`: a lead on `google/gemini-4-carbon` takes the google key. Without that key the run waits with `provider_key_missing` and the run names the provider. A provider no key can serve, such as a subscription's `openai-codex`, takes only a worker's login, and the run waits with `provider_login_only`; Gremlet never maps one provider to another or rewrites a model. A worker's oh-my-pi holds a login per provider; Gremlet uses one of them, the **chosen** one: the first acknowledged, until whoever manages the worker's logins chooses another (`worker_login.choose`). It serves a run only when every model the team names (its lead's and its agents') is of its provider; otherwise the organization's key serves the run as above, and without one the run waits with `login_provider_mismatch` and the issue gets a notice that names both providers ("This team's model uses xai-oauth; this worker's oh-my-pi login is openai-codex. Choose xai-oauth as the worker's login, or change the team's models."). Nothing switches the chosen login by itself, and the gate keeps a running session on its credential's provider (section 3.8). Only the lead's provider decides: a subagent on another provider has no key in a run that uses a key. The run's responsible member does not select a credential. The attempt records which credential it used, and usage is attributed to the run, the team, and the responsible member (section 13).

**What this means for workers nobody has signed in to** (autoscaled units, a freshly paired server, the target of a move):

| Situation | Behaviour |
| - | - |
| A long-lived worker (laptop, server) | Signed in once per harness at the standard location, by its owner for a personal worker and by an owner or admin for a shared one, or already signed in there (D70). The worker's page shows, per harness, whether it is signed in and until when it is limited, with sign in and sign out. |
| An ephemeral worker (autoscaled pod or VM) | The organization's API keys only. A run is not placed there when the organization has no key for the team's harness. |
| A shared worker without a login for a harness | Runs use the organization's key for that harness, or stay queued with `account_missing` and one action, sign the worker in or set the key. |

This table replaces the one of D30, which the owner superseded in part with D67. The alternatives that were considered then (a volume per account that follows the member's work between machines; provider-issued long-lived tokens stored as member secrets) both have Gremlet's infrastructure carrying a login from one machine to another, which AGT-4 rules out and Anthropic's terms forbid. They are recorded in ADR-0019.

**Keeping the user's configuration apart (D70, to be established per harness).** The login is shared with the worker's user, and the rest of that harness's configuration must not reach team sessions silently: the user's plugins, hooks, MCP servers, and settings. Per harness, the adapter uses the standard login and keeps the rest of the configuration Gremlet's own where the harness can separate the two, either through a separate configuration root that refers to the standard credential or through flags that leave the user's settings out. Where a harness cannot separate them (Claude Code on macOS ties the login to the exact configuration root), the run uses the standard root, the adapter turns off what it can by flags, and the worker's page states what of the user's configuration applies to team sessions on that worker. Where a run uses the standard root, the harness writes its session files there, next to the user's own: the session store reads them from there, and a team's sessions can appear in the user's own harness history on that machine. One worker per operating-system user per machine is assumed; two workers under one user share the same logins.

*As built* (TMW-84, on the pinned versions). Each adapter names the config root its runs, its account status, and its sign-in use (`login_home` in the adapter contract); the worker reports one login per harness from it, and for oh-my-pi every provider that login holds: the providers of `omp usage --json`'s reports and of its accounts without usage data, leaving out API keys and disabled logins. A report the adapter does not recognise, or no JSON at all, makes the login's state `unknown`, never signed out. `omp usage --json` asks each provider for its usage, as the account status already did; Gremlet reads no database for this. The platform keeps what a worker reports per harness and provider (`worker_login_state`), and its logins per harness and provider (`harness_account`, one of them `chosen` per worker and harness).

| Harness | Where the standard login is | What can be kept apart, and how | What of the user's configuration applies to team sessions |
| - | - | - | - |
| Claude Code 2.1.286 | `~/.claude` (or `$CLAUDE_CONFIG_DIR` when the worker starts with it), and on macOS a Keychain item named after the config root. A root passed as `CLAUDE_CONFIG_DIR=~/.claude` gets a different item and is signed out, so the adapter passes the default root by leaving the variable unset. | Nothing can be split from the login: runs use the standard root. `--setting-sources project,local` (empty when the checkout's native files are hidden) leaves out the user's settings, and with them their hooks, enabled plugins, permission rules, default mode, and model. `--strict-mcp-config` leaves out the user's MCP servers. `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` turns auto-memory off. A probe with marker files confirmed that no user hook fires and no user plugin or skill loads. | The session files sit next to the user's own and appear in the user's history. Claude Code honours `CLAUDE_CODE_PROJECT_DIR_NAME` only together with `CLAUDE_CONFIG_DIR`, so in the default root the project directory is named after the working directory (`~/.claude/projects/-<path with every other character as ->/`), and the adapter's session layout follows it. `~/.claude.json` is shared with the user, and Claude Code records the workspace there. The account's email reaches the session as context. Instruction files: in the first signed-in run, `~/.claude/rules/context7.md` reached the session as a *project* rule, because Claude Code collects `CLAUDE.md`, `CLAUDE.local.md`, `.claude/CLAUDE.md` and `.claude/rules/` from every directory above the working directory, and the worker's root lies under the home directory. The adapter therefore lists all of these, for every directory above the workspace root and in the config root, in `claudeMdExcludes`. This does not depend on where the worker's root is, and in the next run no instruction file reached the session. Settings, hooks, skills, agents and commands are not collected from parent directories: a probe with markers in a parent's `.claude/` loaded none of them. |
| Codex CLI 0.172.0 | `~/.codex/auth.json` (or `$CODEX_HOME`), the file store. A login the user keeps in the OS keyring (`cli_auth_credentials_store = "keyring"`) is not found. | Everything but the login. Runs use a home of Gremlet's own, `<worker root>/homes/codex`, whose `auth.json` and `auth.lock` are links into the standard home. A token refresh writes through the link: verified with the refresh pointed at a local endpoint and a placeholder login. The shared `auth.lock` keeps the user's Codex and Gremlet's from refreshing at once. The sign-in runs `codex login` against the standard home. | Only the login. The user's `config.toml`, instructions, skills, plugins, and MCP servers stay out, and a team's sessions stay in Gremlet's home, out of the user's history. |
| oh-my-pi 19.2.1 | `~/.omp/agent/agent.db` (or the same file under `$PI_CODING_AGENT_DIR`), a SQLite database that holds every login oh-my-pi has, its usage records, and a settings table. | Everything but that database. Runs use an agent directory of Gremlet's own, `<worker root>/homes/omp`, whose `agent.db` is a link into the standard one; SQLite follows the link, so its journal and lock files stay beside the standard database and the user's own oh-my-pi and Gremlet's share them. The sign-in runs `omp login` against that directory and so writes the standard database. | Only that database: the user's logins, the settings it holds (none on the machine this was built on; oh-my-pi keeps settings in `config.yml`, which stays out), and its usage records, which a team's runs add to. The user's `config.yml`, `models.yml`, extensions, agents, plugins, skills (`--no-skills` also keeps out the skills oh-my-pi reads from other harnesses' directories, such as `~/.claude/skills`) and sessions stay out, and a team's sessions stay in the run's meta directory. |

**Provider notices and acknowledgement (D28, D33, D67, D70).** A worker's subscription login cannot be created or used until the person signing it in, or confirming that Gremlet may use a login already present, has acknowledged a notice about that provider, once per worker login. The mechanism is the same for all three harnesses; what differs is the notice. On a shared worker every notice also says three things: every member's teams that run on this worker will use this login; the provider treats a subscription as one person's; an API key is recommended for shared workers. Subscription logins on shared workers are allowed at the signer's risk.

| Harness and provider | Kind | What the notice says |
| - | - | - |
| Claude Code, Anthropic | `terms` | The terms quoted in section 3.11, with links: a person signs in themselves into the unmodified CLI; plan limits assume ordinary, individual usage. API keys are recommended for heavy unattended use (D33). |
| Codex CLI, OpenAI | `terms` | The terms quoted in section 3.11, with links: running as one's own account is for trusted private automation. The same recommendation (D33). |
| oh-my-pi, Anthropic | `risk` | oh-my-pi is not Anthropic's official client. With a Claude subscription it identifies itself to Anthropic as Claude Code, which Anthropic prohibits and has enforced against. **Anthropic may restrict or ban the account**, and that affects every use of it, not only Gremlet. |
| oh-my-pi, Google | `risk` | oh-my-pi is not Google's official client. Google's terms for Gemini CLI and Antigravity logins prohibit access through third-party software. **Google may restrict or ban the account.** |
| oh-my-pi, OpenAI | `risk` | oh-my-pi is not OpenAI's official client. It signs in with Codex CLI's client identifier, not through OpenAI's program for open-source tools. **OpenAI may restrict or ban the account.** |
| oh-my-pi, any other provider it offers a subscription login for | `risk` | oh-my-pi is not that provider's official client, and the provider may restrict or ban the account. Gremlet has not reviewed that provider's terms. |

Every `risk` notice ends with the alternative: an API key for the same provider works on the same team and carries none of this.

1. **Nothing is disabled by default.** A worker's oh-my-pi login can be for any provider oh-my-pi can sign in to (D28), unless the organization forbids it (rule 8). The configuration Gremlet writes into the account home switches no provider off. It only pins the home to the one provider of its login, because oh-my-pi would otherwise rotate between logins by itself (section 3.9).
2. **Acknowledgement comes before the first use.** A request to sign a worker in to a subscription returns the notice first. Until the acknowledgement exists, the sign-in terminal is not opened, so no login is created, and the scheduler does not consider the login. For a `risk` notice the client asks for an explicit act, not a ticked box: the person types the provider's name to confirm.
3. **Only the person who signs in acknowledges, and only as a person.** The operation is closed to team principals, so an agent can never accept a provider's terms or a risk on anyone's behalf; like self-escalation (section 9.5) it is denied, not gated. Nobody acknowledges for someone else.
4. **It is recorded twice, in one transaction.** A row in `account_acknowledgement` (the worker login, the member who signed in, harness, provider, notice kind and version, a hash of the exact text shown, time) is what the scheduler checks. An `audit_event` of type `account.notice_acknowledged` with the same fields makes the audit log show who accepted which text for which worker and when (D28).
5. **Notices are versioned.** They ship with Gremlet releases, one per harness and provider. When a notice changes materially (a provider changes its terms, or a harness upgrade changes how it identifies itself), the login returns to `needs_acknowledgement` at the next dispatch: runs already under way finish, new ones wait with the reason shown, and whoever manages that worker's logins is asked again.
6. **The risk stays visible.** A login under a `risk` notice carries a badge wherever it is listed, and the page of an oh-my-pi team names the workers whose logins its runs would use.
7. **The risk is the signer's.** On a personal worker the signer is its owner, and the login serves only the owner's runs (AGT-17), so one member's choice never exposes another member's work. On a shared worker the login serves every member's teams that run there, any of those teams' agents can technically read it, and one account pays for all of them while usage stays attributed per run, team, and member. The owner accepted these costs (D67); the notice states them and recommends an API key. The organization's own credentials are API keys only.
8. **An organization can forbid it (D42, GOV-11).** Subscription logins through a client that is not the provider's official one are allowed by default, and an organization admin can forbid them for the organization: the organization setting `unofficial_client_logins`, changed with `organization_settings.update`, is `allowed` (the default) or `forbidden`. Which harness is an official client of which provider is declared by each adapter (Claude Code for Anthropic, Codex CLI for OpenAI, oh-my-pi for none), so the switch also covers any third-party harness added later. While the setting is `forbidden`, signing a worker in to such a login is refused with the reason; existing ones stop being candidates for new runs and show why; an attempt already under way finishes, and the run's next attempt needs another credential. A login already at the standard location is not used and not touched (D70). The organization's API keys are unaffected. Changing the setting is an admin operation, closed to team principals, and written to the audit log.

**What is built so far (D67, D70).** A worker's login that Gremlet uses is a `harness_account` row (worker, harness, provider; at most one per worker and harness), created when someone acknowledges its notice; there are no member accounts. What the worker reports about its user's login to each harness is `worker_login_state` (state and when it was checked), whether or not anyone has acknowledged it. Both share one id, so a login keeps its id before and after its notice is acknowledged and after Gremlet stops using it. The organization's keys are `organization_harness_key`, each sealed in an organization-scoped secret: one per (harness, provider), at most one for Claude Code and for Codex. The providers a harness takes a key for are `Harness::key_providers` (Claude Code anthropic, Codex openai, oh-my-pi anthropic, google, and openai, the variables its adapter can set), and `organization_key.set` refuses any other. A run blocked for a provider's key carries `blocked_provider`. Limits are `account_limit` rows per login and window; an attempt records the credential it used in `run_attempt.account_id` or `run_attempt.organization_key_id`. The operations are `worker_login.list`, `.notice`, `.acknowledge`, `.sign_in`, and `.sign_out`, and `organization_key.list`, `.set`, and `.delete`; only owners and admins list, set, and delete the organization's keys.

- `worker_login.list` returns one item per harness a worker has reported or someone has acknowledged, to an owner or admin for every worker, and to any other member only for the workers they own and the organization's shared workers, the latter with `notice` null, and nothing of another member's personal worker; beside the items, `organization_keys` says for each harness whether the organization has a key for it, without the key's id, provider, or who set it, and is null when the list names no worker the caller may see. Each item has `id`, `worker_id`, `harness`, `provider` (null for an oh-my-pi login nobody has acknowledged yet), `acknowledged`, `state` (`signed_in`, `signed_out`, `expired`, `unknown`), `verified_at`, `official_client`, `blocked` (`needs_acknowledgement` or `unofficial_client_forbidden`, null when usable), `notice`, `acknowledged_version`, `acknowledged_by_member_id`, `limited_until`, `limits`, `created_by_member_id`, and `created_at`. A login present on the machine that nobody has acknowledged has `acknowledged` false and `blocked` `needs_acknowledgement`, and is never a candidate for a run. The stream's `harness_account` change carries the same item, to every member, whenever the worker reports its logins or one is acknowledged or signed out.
- `worker_login.sign_out` removes the `harness_account` row with its acknowledgements, limits, and sign-in terminals; what the worker reports stays, so the login is listed again as present and not in use. Its result says so in `left_on_worker`: "Gremlet stops using this login; it stays on the machine and usable outside Gremlet."
- The credential rule is `scheduler::credential`, used by placement and again when the assignment is sent; an organization key is decrypted only when the gateway sends the frame.
- **Limits (D31 as built).** A limit error on an attempt that used a worker's login marks the login limited until the reported reset, or for a backoff of 30 seconds doubling to 30 minutes when none is reported. The run ends as waiting through the normal end of a run, with a timer wait on the issue at the moment the limit lifts and an `account_limited` notice on the issue that names the login and that moment; the team takes other work meanwhile, and at the timer the issue starts a new run that continues the team session. While the limit lasts there is no run of the issue to move to another login or to the organization's key. Other runs that would use that login wait as `account_limited`: the key never takes over from a limited login on its worker. If the login is still limited when the timer fires, the new run waits queued as `account_limited` until it lifts. The organization's key for a harness is treated the same way when a limit error ends an attempt it paid for: the key records the lift, the issue gets the same notice naming the organization's key for the harness, and no run charges that key until the limit lifts, so one rate limit cannot burn through a queue.
- The worker still keeps a home per login id and reports each home's harness; the platform reads only the harness. Resolving the home to the harness's standard location, and the adapters' part of D70, follow with the first real runs (TMW-84).
- The sign-in terminal is opened with a single-use ticket that expires after 60 seconds, carried as a WebSocket subprotocol on `/terminal/v1/sign-in/<terminal id>`, so the stream never appears in a URL or a log. The gateway registers a worker's connection before it records the worker as online, so a client that sees a worker online can open a terminal on it at once.

What does not change: Gremlet never extracts, stores, or relays a subscription token, on any harness. On oh-my-pi the login lives in oh-my-pi's own store inside the account home, exactly as on the other two. ADR-0028 records this decision and the alternatives the owner rejected.

### 10.5 Secrets and encryption at rest

**Key hierarchy** (PRD section 10: "encrypted at rest with a key the operator controls"):

```mermaid
flowchart LR
  MK["Master key: 256 bits, from GREMLET_MASTER_KEY or a key file<br/>held by the operator, never in the database"] -->|wraps| OK["Organization data key, one per organization and version<br/>stored wrapped in organization_key"]
  OK -->|encrypts| S[Secret values]
  OK -->|derives per-object keys for| B[Objects: session chunks, checkpoints, Drive versions, attachments]
  MK -->|wraps| IK[Instance secrets: GitHub App key, VAPID key, OAuth signing material]
```

- Algorithms: XChaCha20-Poly1305 for values and objects, with the organization id, the row or object identity, and the key version as associated data, so a ciphertext moved to another row or tenant fails to decrypt. Per-object keys are derived with HKDF from the organization key and the object's hash. Implemented with the RustCrypto crates; no custom constructions.
- Keys are never used directly. HKDF-SHA256 derives from the master key a wrapping key and a public key id, and from each organization key a key for secret values and one key per object (over the object's hash). Associated data is length-prefixed: a label for the kind of ciphertext, the organization id, the item (a secret's id, scope, scope id, and name; an object's hash), and the key version. A sealed object is `GRE1`, the key version (four bytes, big-endian), the 24-byte nonce, then the ciphertext and its tag; the index's `key_version` must match the header. Key version 0 means an object stored as plaintext before encryption (ADR-0025); nothing writes it any more, and it stays readable (ADR-0038).
- **The master key comes from configuration**: `GREMLET_MASTER_KEY` (32 random bytes in base64, as `openssl rand -base64 32` prints) or `GREMLET_MASTER_KEY_FILE` naming a file that holds it. A missing, unreadable, or malformed key stops the server before it starts (exit code 2), with a message that never repeats the key. The first start records the key's id in `master_key_check`; a later start with a different key stops with a clear error instead of failing on the first decryption. **A development install is no different**: there is no generated key and no plaintext mode, because a key generated on an ephemeral disk is lost at the next rebuild together with everything under it, and a plaintext mode is a silent downgrade. The development tools supply their own key (the acceptance suite a fixed test key, Compose the one in `.env`).
- The install script generates the master key into the `.env` file with mode `0600`. Losing it loses every secret and every stored session; the operator guide says so next to the backup instructions (INS-5).
- **Rotation**: an organization key is rotated by adding a version (`Platform::rotate_organization_key`): one transaction inserts it and re-seals every secret of the organization under it. Objects are immutable and keep the version they were written with; every older version keeps opening them. Re-encrypting objects lazily, and an operator command for rotation, come with the stores that need them. A new master key re-wraps the organization keys in one transaction; each wrapped key records the id of the master key that wrapped it, so that re-wrap is a command over `organization_key` (not built in M1).
- **Instance secrets** are the instance's own, not an organization's: the GitHub App's private key, webhook secret, and OAuth client secret (section 14.2). They are rows of `instance_secret`, each sealed with XChaCha20-Poly1305 under a key HKDF derives from the master key for this purpose, with the secret's name as associated data and the id of the master key recorded beside it, so a value moved to another name, or opened under another master key, fails. Only the platform's own connection reads the table; no operation returns a value.
- External key management (a KMS or Vault wrapping the organization keys, SEC-4, P2) replaces the master key behind one trait.

**Secrets** (SEC-1) are named values scoped to an organization, project, member, or issue. A name is an environment variable name (a letter or underscore, then letters, digits, and underscores, up to 128 characters); `PATH`, `HOME`, and names starting with `GREMLET_` belong to the worker. A value is 1 byte to 64 KiB of text without NUL characters. Owners and admins set and delete organization and project secrets; a member sets, lists, and deletes only their own member secrets, and nobody else sees even their names; any member who can see an issue manages its secrets. Names and metadata of organization, project, and issue secrets are listed to everyone who can see the scope. The operations are `secret.set`, `secret.list`, and `secret.delete` (ADR-0038). The rules:

1. No operation returns a secret's value. Clients can create, replace, list names, and delete. This holds for members, teams, and the MCP surfaces alike.
2. A run receives the secrets in scope through its `Assign` frame only at the moment an attempt starts, over the worker connection, for the worker to place in the harness's environment (section 7.6). The platform records which secrets each attempt received. The values are resolved by `resolve_for_attempt` in `gremlet-ops`, which is not in the registry and is callable only inside that crate, from the assignment path, in the transaction that hands the attempt to its worker: from the issue it takes the project and the responsible member, returns one value per name with the issue's over the member's over the project's over the organization's, and marks each secret used. Values are resolved when the frame is sent, never written into the command outbox.
3. A member's own secrets are in scope only for runs they are responsible for.
4. An agent can **ask for** a secret (`ask_secret`): the member types it into the client, it is stored as a secret in the scope the ask named, and the agent is told only that it now exists (ISS-9).
5. The worker scrubs exact values of injected secrets from outgoing transcript events (section 7.6). Pattern-based scrubbing of unknown secrets (SEC-2) is P1.

**What secrets are not.** A subscription login is not a Gremlet secret and never passes through this system (section 10.4). A git credential for a GitHub repository is not a stored secret either: it is minted on demand (section 14.2).

**PRD note N-5.** SEC-1 says secrets are "never returned to … models in plaintext". For a secret injected as an environment variable this cannot be guaranteed by any design: the agent runs commands in that environment and can print it, after which it is in a tool result that the model reads. Gremlet prevents the value from reaching *clients and stored transcripts* by scrubbing, and reduces how many secrets need injecting at all by brokering credentials (git, and MCP connections in P1) so that the agent uses them without holding them. The requirement should be read as "never returned by the API, never stored in the transcript, and not shown to the model by Gremlet".

## 11. Transcript and realtime

Requirements: RUN-4, RUN-10, RUN-14, CLI-1, API-2, ISS-12, and the performance line of PRD section 10 (agent output visible within 500 ms). Decisions: ADR-0016 (SSE), ADR-0017 (transcript storage).

### 11.1 Event model

A harness produces a stream in its own vocabulary. The adapter translates it into one normalized vocabulary, and that is what the platform stores and every client renders. Two classes:

- **Events** are durable facts: a complete message, a tool call, a tool result. They are numbered, stored, and replayable.
- **Deltas** are increments of an item that is still being produced: the next few tokens of a message. They exist for smoothness. They are never stored, may be dropped, and the event that completes the item always contains the whole text.

```text
TranscriptEvent
  issue_id, seq          platform-assigned, gapless per issue, across all runs: the client's cursor
  run_id, attempt        which execution
  attempt_seq            worker-assigned, consecutive per attempt: the worker's cursor (section 4.5)
  agent                  session_agent id: the lead or one subagent instance
  kind                   see below
  item_id                groups events and deltas of one item; pairs a tool call with its result
  occurred_at            the harness's time if it gave one, else the worker's
  payload                kind-specific
```

| Kind | Payload | Notes |
| - | - | - |
| `run.started` | Triggers consumed, worker, account label, harness and version, model | Written by the platform. |
| `input` | `source` (`trigger`, `steer`, `interrupt`, `system`), text, comment id | What the harness was told. |
| `message` | Text, `final` flag | Agent text. The final message of the lead is also posted as a comment. |
| `reasoning` | Summary text | What the harness exposes as readable reasoning. Opaque or encrypted reasoning stays in the session bundle and is not an event (RUN-10 asks for reasoning summaries). |
| `tool.call` | Tool name, origin (`builtin`, `gremlet`, `mcp:<server>`), input | |
| `tool.result` | Status, output, duration, and `changes` when the harness's result describes the files it changed better than the call's input did | Output above 16 KiB is stored as an object; the event keeps the first 4 KiB and the object's hash. `changes` is a list of `{path, kind, move_path?, diff}` in the shape of a Codex file change: `kind` is `add`, `delete` or `update`, and `diff` is the whole text for `add` and `delete` and unified hunks for `update`. oh-my-pi's `edit` and Claude Code's `Edit`, `MultiEdit` and `Write` fill it; Codex's result says nothing its file-change input does not, so it leaves it empty. At most 256 KiB of diff text per result; a change past that is left out, and the input stays the fallback. |
| `subagent.started`, `subagent.ended` | Roster handle, native reference, the task given, the result returned, usage if reported | Emitted on the parent; the subagent's own events carry its `agent` id. |
| `permission.requested`, `permission.decided` | Tool, input, decision, who decided (rule or member) | Section 3.8. |
| `steer.accepted` | Comment id | RUN-5: the acknowledgement. |
| `usage` | Model, token counts, cost if reported | Also written to the ledger (section 13). |
| `limit` | Account, window, reset time | Section 13.3. |
| `compaction` | `trigger` (`auto`, `manual`), `tokens_before`, `tokens_after`, `summary`, each null where the harness does not say | D69, AGT-22. The harness compacted the conversation. The platform counts the run's compaction events once each, in `Run.compactions`, and never compacts or drops transcript content itself (RUN-18). |
| `context.restored` | `hash` of the compiled bundle in hex, `outcome` (`in_force`, `redelivered`), `via` (`hook`, `steer`) | D69, AGT-22: after a compaction, whether the always text was still in force and how the standing context was delivered again (section 20.6). |
| `notice` | Level, code, text | A retry, a failed compaction (`compaction_failed`), worker offline and online, resumed after an interruption. |
| `drive.synced` | `attempt`, `text`, `written` (`scope`, `path`, `version`, `replaced_version`), `deleted` (`scope`, `path`), `refused` (`scope`, `path`, `reason`) | Written by the platform when the worker writes back the run's Drives at its end (section 8.8): the run's result for its Drives. A written version that replaced a newer one names it, so a person can restore it. |
| `run.ended` | Outcome, end reason, duration, usage totals, what it waits on | Written by the platform in the transaction that ends the run, whatever ended it, so a run is never seen ended without it. |
| `raw` | Harness name, native type, native event | Anything the adapter does not map. Stored so that a harness update never silently loses information; not rendered by default. |

**Completeness has two sources.** The live protocol stream of a harness does not always carry everything, in particular for subagents (section 3.5). The harness's session files do. The adapter therefore reads both: it emits events from the stream as they happen, and at the end of every run it reconciles against the session files and emits, marked `backfilled`, any record that the stream did not carry. RUN-10's "complete session of every agent" is met by the union.

### 11.2 Storage

- `transcript_event` in Postgres, primary key (`issue_id`, `seq`), hash-partitioned by `issue_id`. The dominant read is "events of one issue after a cursor, in order", which the primary key serves directly.
- **Sequence numbers are assigned at ingest**, under a row lock on the issue's stream counter, in the transaction that inserts the batch. There is at most one active attempt per issue (section 5.3), so the lock is uncontended, and commit order equals sequence order. A reader that has seen `seq = n` can never later discover an event below `n`.
- Ingest is batched: the gateway groups what arrives for a run within 20 ms into one transaction. At the scale target of 1,000 concurrent runs this is on the order of a few thousand small inserts per second in a few hundred transactions, well within one Postgres instance.
- Payloads are `jsonb`. Large tool outputs and attachments are objects (section 2.2), encrypted like everything else.
- Search over transcripts (ISS-12, P1) is a `tsvector` column over message, reasoning, and tool text, indexed with GIN, filled by a background job so that ingest stays cheap.

### 11.3 The change feed

Real-time sync of everything that is not a transcript (CLI-1: a status change, a new comment, a worker going offline, a budget alert) uses one mechanism. The operation registry writes a `change_event` row in the same transaction as every mutation: entity type, id, operation, the entity's new public representation, and an audience: the people who may read the entity through the API. The audience is `organization`; `managers` for what only owners and admins read, such as enrollment tokens and invitations; `member:<id>` for what is one member's own, such as a member secret or an issue's read state; or `project:<id>`, `team:<id>`, or `issue:<id>` for whatever lives in a project, a team, or an issue (comments, runs, deliverables, pull requests, asks, approvals, attachments). A scoped entity such as a rule, a budget, a hold, or a policy takes its scope's audience. Every change names its audience where it is made; there is no default. The feed judges each audience when it is read, with the visibility rule of section 10.2 in SQL, so a grant given or taken away, or a role changed, applies to the next batch; a change in a hidden project or issue is left out exactly as if it did not exist. Within a change the reader may see, the payload is cut to what that reader could read through the API: a related issue, the issue an issue is stuck on, or the issue a wait waits on is left out when hidden from the reader, and an issue's unread counts are the reader's own. A reader who loses sight of a project, a team, or an issue (a grant taken away, a shared project or team made private, an issue moved or reassigned out of their sight) receives a `removed` change that carries only the entity's id, so the client drops it and what hangs off it. Because audiences are judged on current access, a replay from an old cursor after access is gained carries the entity's retained earlier changes, not only its current state; after access is lost it carries none of them.

Tailing a table by an increasing id is unsafe when transactions commit out of order: a reader can see id 12 before id 11 commits and skip it forever. Each row therefore records `pg_current_xact_id()`, and readers only return rows whose transaction id is below the horizon, that is, rows no in-flight transaction can still precede. The horizon is the oldest id still in progress in the current snapshot that may belong to this database. Transaction ids belong to the whole Postgres server, so an id that `pg_stat_activity` (a backend's `backend_xid` and its database) or `pg_prepared_xacts` positively attributes to another database is left out, and any other id counts as ours. With nothing in progress here, the horizon is the snapshot's xmax; when other backends' ids cannot be read, it is the snapshot's xmin (ADR-0040). Readers also order and resume by that transaction id, not by the row id: a transaction that got its id earlier can insert a higher row id and commit before a later one, so a cursor on row ids could still pass over a row that commits afterwards. Every transaction below the horizon has finished, so a cursor on transaction ids never does. A stream sends each transaction's events together, and only the last one carries the cursor. The cost is that a long-running transaction in Gremlet's database delays the feed (one in another database on the same server does not), so the registry's transactions are short by construction and anything slow happens outside them.

### 11.4 The bus

The bus carries wake-ups, not data. It has one interface and two implementations, chosen at startup from the number of live rows in `replica`:

| Implementation | When | Mechanism |
| - | - | - |
| In-process | One replica (Compose) | Tokio broadcast channels per topic. Deltas are fanned out token by token. |
| Postgres | More than one replica | Each replica holds one `LISTEN` connection. A single notifier task per replica coalesces outgoing wake-ups and issues at most one `NOTIFY` every 25 ms, listing the topics that advanced. Subscribers then read the new rows by cursor. |

`NOTIFY` takes a global lock at commit, which is what limits its throughput when every write notifies. Coalescing bounds the rate to 40 notifications per second per replica regardless of load, which keeps that lock irrelevant. Deltas between replicas work the same way: the gateway replica that holds the worker writes the accumulated text of each in-progress item to an unlogged `live_item` table at most four times a second, and other replicas read it on wake-up. A client connected to a different replica than the worker therefore sees text advance in quarter-second steps rather than per token, inside the 500 ms requirement. If measurements at the scale target show Postgres is the limit, a broker can be added behind the same interface without touching callers (ADR-0002 records this as the escape hatch).

### 11.5 Streaming to clients (API-2)

Server-Sent Events over the public API. One connection per client carries any number of topics:

```http
GET /v1/stream?topics=org,issue:iss_018f…&cursors=org:88213,issue:iss_018f…:4410
Accept: text/event-stream
```

- `org` is the change feed, filtered to what the member may see (section 11.3). The stream re-authenticates at each heartbeat, every 15 seconds, and ends when the member's role or membership has changed, so a role change or a removal reaches a stream within that bound; grants are judged on every read. A transaction whose last change is hidden puts its cursor on the last change the member sees. `issue:<id>` is that issue's transcript.
- Every durable event is sent with an `id` that holds the cursor of every topic of the stream, such as `org:88213,issue:iss_018f…:4410`, so `Last-Event-ID` alone resumes them all. An issue's durable events are `event: transcript`. Without a cursor, `org` starts at its head and an issue topic at its first event; a stream carries at most 20 issue topics, and an issue the member may not see is not found. On reconnect the browser's `Last-Event-ID`, or the explicit `cursors` parameter, resumes each topic exactly where it stopped: the server replays from Postgres and then switches to live.
- Deltas are sent as `event: delta` without an id. After a replay the server sends one `event: snapshot` per in-progress item with its text so far, so a client that connects mid-sentence is immediately consistent.
- If a cursor is older than what the feed retains, the server sends `event: reset` for that topic and the client refetches through REST.
- A comment line every 15 seconds keeps intermediaries from closing the connection; responses set `Cache-Control: no-store` and `X-Accel-Buffering: no`. The operator guide documents the one proxy setting that matters (no response buffering) for nginx, Caddy, and Traefik.

Why SSE and not WebSocket for this: the data flows one way; resume by cursor is part of the protocol and of every browser's implementation; it is plain HTTP for proxies, HTTP/2 multiplexing, authentication, and load balancers; and it is trivially consumable by `curl` and by third-party API users. Commands go through REST, where they are operations with authorization and audit. WebSocket is used only where bytes flow both ways: the terminal (WRK-17, and the sign-in terminal of section 10.4).

Latency budget for a token, single replica: harness writes a line; the adapter parses it and the worker sends a delta within 50 ms; network; the gateway publishes to the in-process bus; the SSE task writes it. Durable events add one batched commit (20 ms window) before fan-out, because a client must never be shown an event that could still be lost.

### 11.6 The full-session view (RUN-10)

`GET /v1/issues/{id}/transcript?after=&limit=&agent=&run=` returns events in `seq` order across every run and every agent of the issue; `GET /v1/issues/{id}/session` returns the tree of `session_agent` rows (the lead, each subagent instance, who started whom) and the list of runs with trigger, duration, usage, and outcome. The client renders one timeline with the subagents' work nested under the call that started them, live while a run is active and identical afterwards, because live and replay are the same events. Filtering by agent, linking to a moment (`seq` is a stable anchor), and export (RUN-14, P1) are queries over the same table.

When an issue was worked by more than one team in its life (reassignment), each team's session is a separate `session` row and their events interleave on the one issue timeline in the order they happened.

### 11.7 Retention

| Data | Default | Configurable |
| - | - | - |
| Transcript events | Kept as long as the issue exists | Per organization: days after the issue closes |
| Large tool outputs and `raw` events | 90 days, then only the inline preview remains | Yes |
| Session bundles | While the issue is open, and 30 days after it closes | Yes. After deletion the issue can still be read in full but not resumed with its memory; reopening starts a new session seeded from the transcript. |
| Workspace checkpoints | The latest per workspace, plus one per run end for 14 days | Yes |
| Change feed | 7 days | No |
| Audit events | Never deleted automatically | Export, then delete by an owner |

A daily job applies retention. Objects are deleted when no row references their hash any more (`blob.last_referenced_at` and a grace period guard against races with in-flight uploads). Objects that no row names at all are deleted too, once they are older than the grace: an upload that stored its content and then failed to index it leaves one, and so does a row a pass unindexed but could not delete. Because that sweep deletes objects the database does not know, a restore brings the database back before the objects, or stops the server while it runs: a database restored behind its objects makes everything uploaded since the backup look unreferenced.

## 12. Clients

Requirements: CLI-0 to CLI-3, WEB-1 to WEB-4, MOB-1 to MOB-8, DSK-1 to DSK-3, CMD-1 to CMD-3, WRK-1, WRK-20, NTF-1 to NTF-3, D5, D27, D40, D54, and the accessibility and localization lines of PRD section 10. Decisions: ADR-0022, ADR-0032.

### 12.1 Web app

A single-page application in TypeScript, built to static assets and embedded in the `gremlet-server` binary (WEB-1). There is no server-side rendering and no Node.js process in production: the app is behind a login, so SSR buys nothing, and a second runtime would break "one binary, one container".

| Concern | Choice | Reason |
| - | - | - |
| UI library | React 19 | The later mobile app is React Native (D5). One component model, one set of hooks, and shared non-visual code across web and mobile is worth more than any other framework's advantages. |
| Build | Vite | Fast, standard, and the PWA and router plugins target it. |
| Routing | TanStack Router, file-based, with type-safe search parameters | List filters, the selected issue, and the transcript position live in the URL, so every view is linkable (RUN-14 "link to a moment"). |
| Server state | TanStack Query, with the cache as the normalized store | Section 12.2. |
| Local UI state | React state, plus Zustand for the few cross-cutting pieces (command palette, layout) | No global store for server data. |
| API access | Types generated by `openapi-typescript` from `api/openapi.json`, called through `openapi-fetch` | The client cannot disagree with the server about a field (CLI-0). |
| Styling and components | **shadcn/ui** (the owner's decision D40) on Tailwind CSS v4: component source copied into `packages/ui` and owned there, headless primitives from Base UI underneath, theme tokens as CSS variables | See "Components" and "Theming" below. WCAG 2.1 AA for core flows needs correct focus, roles, and keyboard behaviour, which the primitives provide. |
| Long lists | TanStack Virtual | A full session can be tens of thousands of events; the transcript and the issue list are virtualized from the start. |
| Strings | All user-facing strings in message catalogs (Lingui) from the first screen | English only in v1, externalized as the PRD requires. |
| Tests | Vitest for units, Playwright for end-to-end against a real server and worker | PRD section 10, quality. |

**Components: shadcn/ui (D40).** The owner decided that the UI is built on [shadcn/ui](https://ui.shadcn.com/). It is not a package the app imports: its command-line tool copies each component's source into the repository, where it is ordinary code that Gremlet owns, reads, and changes. What that fixes:

- **Stack.** React and Tailwind CSS, which the design already used. React 19 and Tailwind v4 are shadcn/ui's baseline, and Vite is one of its supported setups. Nothing else in the table above changes.
- **Primitives.** Under each styled component is a headless library that handles focus, keyboard behaviour, and ARIA. shadcn/ui was built on Radix UI and now supports three foundations: Base UI, its default since July 2026, Radix, and React Aria. Gremlet uses **Base UI**, the default, because that is what new components and presets are developed against first. The first version of this document named Radix. Radix remains fully supported upstream, and the foundation is one field (`style` in `components.json`) fixed when the project is initialized in M0, so it is reconsidered then or not at all. The owner left this choice to the architecture (D43).
- **Where the code lives.** shadcn/ui's own monorepo layout. The components its tool copies go to `packages/ui/src/components/`, with `lib/` (the class-merging helper), `hooks/`, and `styles/globals.css` beside them. Gremlet's own compositions that more than one screen uses (the transcript, the issue row, the agent avatar) live in `packages/ui/src/gremlet/` and are built only from those components. Screens, and anything used once, stay in `apps/web`. Both workspaces carry a `components.json`, which tells the tool where to write and how imports are spelled.
- **Starting points for an agent product.** shadcn/ui's catalogue includes components made for agentic interfaces, added in 2026: a message list, a trace of an agent's steps, a code block. The live run view and the full-session view (section 11.6) start from those and are adapted, since the code is ours.
- **Updates are deliberate.** There is no dependency to bump. The tool shows the difference between a copied component and its upstream version, and taking an upstream change is a reviewed pull request like any other. The runtime dependencies are the primitive library, Tailwind, and a few small helpers, all pinned in the lockfile.
- **What stays Gremlet's job.** Accessibility of the composed screens (the primitives do the hard parts, not all of it), and every user-facing string going through the message catalogs, including the few inside copied components.

**Theming: built-in themes, each with a light and a dark mode (D64).** shadcn/ui themes through semantic tokens held as CSS variables (`background`, `foreground`, `primary`, `muted`, `border`, `ring`, and the rest of its set), and Tailwind maps them to utilities such as `bg-background`, so no component names a colour directly. A Gremlet theme is a set of values for those tokens and nothing else: every colour token once for light and once for dark, `radius` (every corner is a multiple of it), four font stacks (`font-sans`, `font-display`, `font-prose`, `font-mono`), and `label-case` and `label-tracking` for section labels. A theme never changes the layout, spacing, sizes, components and their states, the words, or the status a status token stands for. The mode is separate from the theme: a person chooses System, Light, or Dark once for all themes.

- **One source.** The built-in themes live in `packages/tokens` as data: shadcn/ui's token names plus the few Gremlet adds (issue status colours, the palette for agent avatars). A theme states a few chosen colours per mode, and the build derives the rest (surfaces, muted text, borders, chart and diff colours) by one rule. The build checks every theme in both modes (4.5:1 for text, links, and status colours, 3:1 for the focus ring and field borders, 7:1 for text in the high-contrast theme) and fails on the first pair that misses. It generates one block of variables per theme and mode, selected by `data-theme` and the `dark` class on the root element, which `packages/ui/src/styles/globals.css` imports, and a typed module for React Native. The generated files are committed and covered by CI's generated-files check. The first set is the design's twelve themes, with Soot as the default.
- **Switching.** A theme provider in `packages/ui` sets `data-theme` and the class `light` or `dark` on the root element from the member's theme and mode (System follows the operating system's setting live). By default the theme and the mode are a member preference stored on the platform (`member.appearance`) and synced to every client of the member, and a device can override them locally (a default in PRD section 13.2). A small inline script applies the last choice this device saw before first paint, so nobody sees a flash of the wrong theme, and the synced preference corrects it if it changed elsewhere. The PWA's `theme-color` follows the page colour of the active theme and mode.
- **Brand.** Gremlet's identity (D13) does not depend on one theme: the gremlins keep their own hues in every theme. Adding or changing a theme is a change in `packages/tokens`. Members' own themes are not in the first release (a default in PRD section 13.2); the rule that derives and checks a theme's colours is what would accept them later.

### 12.2 The sync layer

Real-time sync (CLI-1) is a small package, `@gremlet/sync`, that has no dependency on the DOM so that React Native can use it unchanged:

1. It opens one SSE connection (section 11.5) with the `org` topic and the topics of whatever issues are on screen.
2. A change-feed event carries the entity's new public representation. The layer writes it into the query cache under the entity's key and patches every cached list that the entity's fields say it belongs to or no longer belongs to. Lists it cannot decide locally are invalidated and refetched.
3. Transcript events and deltas feed a per-issue reducer that builds the render model (items, nesting under subagents, in-progress text). The same reducer consumes the REST page when scrolling back, so live and history cannot render differently.
4. Mutations are optimistic where the outcome is certain (a comment, a status change) and reconciled when the change-feed event for them arrives.
5. Cursors are persisted per instance in IndexedDB, so a reopened tab resumes instead of refetching.

The 300 ms issue list at 10,000 issues (PRD section 10) is the server's job: keyset pagination over indexed columns, 50 rows per page, never a full list.

### 12.3 PWA and web push (WEB-4, NTF-2)

- **Installable.** A web app manifest and a service worker built with `vite-plugin-pwa` in `injectManifest` mode, so that the push handler is our code. The service worker precaches the application shell; it does not cache API responses in v1 (offline reading is MOB-7, P2).
- **Web push without any central service.** At first start the instance generates a VAPID key pair and stores the private key as an instance secret. The client subscribes through the browser's Push API with the public key and posts the subscription to `/v1/push-subscriptions`. To notify, the orchestrator encrypts a small payload for that subscription (RFC 8291) and sends it, signed with the VAPID key (RFC 8292), straight to the endpoint the browser gave: Google's, Mozilla's, or Apple's push service. This is the standard protocol, it needs no account with anyone and no relay, and it is why a self-hosted instance can push to a phone (D27 concerns only the native store apps).
- **Payloads are minimal**: notification kind, issue key, a title, and a deep link, as the JSON object `{ "kind", "issue", "title", "url" }`. The service worker shows the title with the issue key and opens `url` on a tap, or the issue when `url` is missing; a link to another origin is ignored. The detail is fetched after the tap, behind the login. Push services see only ciphertext.
- **What triggers a push** is the member's rule set over notification kinds (NTF-2); the defaults are the kinds that ask the member to act: asks, approvals, deliverables to review, failed runs, runs that need the member, and runs a worker refused to start. Completions are not pushed by default, because they ask nothing. Every push names what the person must do (PRD principle 3).
- **Platform constraints the operator must know**, stated in the install guide:
  - Service workers and push need a secure context: HTTPS with a certificate the device trusts. A public domain or Tailscale's HTTPS certificates work. A LAN-only install with a self-signed certificate does not get push (PRD note N-6).
  - The server needs outbound HTTPS to the push services.
  - On iOS and iPadOS, web push works only for a web app added to the home screen (16.4 and later), and permission must be requested from a tap.
- A subscription that returns 404 or 410 is deleted; repeated failures back off.
- **Endpoints are push services.** Registering refuses an endpoint whose address, written in the URL or resolved from its name at that moment, is loopback, private, link-local, site-local, shared, multicast, or reserved, with an IPv4 address inside an IPv6 one judged as that IPv4 address (`gremlet_core::address`, the table the worker's `web_fetch` uses too). Every push checks again when it connects: the push client resolves names through a resolver that fails when any address of the name is refused and returns only the addresses it checked, whatever form of the name it is asked about, so a name that rebinds after registration cannot reach a private address; an address written in the URL is checked before the request, and environment proxies are not used. A member registers at most 30 browsers and devices. An endpoint another member registered before is removed from that member's devices, which their feed reports, and registered anew for the caller.
- **A card only for someone who may read its issue.** A card shows what its issue holds (its title, the start of an ask, a run's error, a comment), so it is raised only for a member who may read the issue, and the list, the counts, marking read, the change feed of a settled card, and the pushes apply the same condition when they read. A card raised while the member could read the issue leaves their inbox, badge, and devices when they no longer can, and comes back if they can again. The rule is the SQL function `member_reads_issue`: the issue's project is visible to the organization, or the member is an owner or an admin; a card about no issue, such as a budget's, is its member's.
- **As built in WP-29.** A notification is a row raised in the transaction of its cause, once per cause and member (an ask, an approval, a deliverable to review, a review by someone else, a mention, a run that failed or needs the member, a run a worker refused to start, a budget's threshold or limit, an issue the orchestrator held because its runs made no progress, an issue the member's issue waits on that cannot run), and never for the member who caused it. Settling the cause resolves it: the ask answered or withdrawn, the approval decided or expired, the deliverable reviewed or withdrawn, a later run of the issue started, the hold released. Reading is the member's own and separate from resolving; opening an issue (`issue.mark_read`) reads its cards. Each change is a `notification` change in the feed for that member only, and every change of read state also reports the member's new `notification_count`. When the member's rules take the kind and the member has a subscription, the row is stored with `push_pending`, which wakes the organization's orchestration through `orchestration_wake`. The orchestrator's pass takes the pending rows (`FOR UPDATE SKIP LOCKED`) and sends them on a task of its own, at most 32 at once per replica, each with a 10-second timeout, urgency high for what asks the member to act, and a TTL of a day, then records what each push service answered in a transaction of its own. So the cause's transaction only writes rows, and neither a failing nor a hanging push service can fail, slow, or roll back what raised the notification, or hold up the pass. A failing subscription backs off from one minute, doubling, to a day. The VAPID key pair is generated on first use and its private key kept as the instance secret `vapid.private_key`; replicas that race to create it all use the first one stored. An https public URL of the instance is the contact (`sub`) the push services see. The operations are `notification.list`, `notification.count`, `notification.mark_read`, `notification.mark_all_read`, `notification_rules.get` and `.update`, `push.public_key`, and `push_subscription.create` (`POST /v1/push-subscriptions`), `.list`, and `.delete`. Pull request reviews on GitHub raise no card yet, because the platform does not read them; recovery and reconnect cards and following an issue are NTF-4 (P1).
- **Budget and hold cards.** Owners and admins, the members who may raise a budget, each get a `budget_threshold` card when a charge crosses thresholds short of the limit (the highest one crossed, once per budget, period, and threshold; it asks nothing and is not pushed by default) and a `budget_exhausted` card when the budget places its hold, which asks them to raise it and is pushed by default. A budget on an issue names the issue; both open the usage page. The exhausted card's cause is the hold (`hold:<id>`), so it resolves when the hold is released, by a raise, a new period, the budget's end, or `hold.release`. A `hold` card tells the issue's responsible member that the orchestrator held the issue, as the no-progress guard does (RUN-16); it has the same cause and resolves the same way.
- **What a card carries.** Besides its kind, issue, title, and read and settled times, a card names the thing it is about as `reference` (`{ kind, id }`: an ask, an approval, a deliverable, a deliverable review, a comment, a run, a hold, or a budget, with that thing's identifier), the team that raised it (`team_id`; null when a person or the platform did), and who settled it: `resolved_by_member_id` or `resolved_by_team_id`, neither when the platform settled it (a later run started, an approval expired). `parts` is the title's parts as typed data, one shape per kind, tagged by `kind` (such as `{ kind: "ask", ask: "question", prompt }` or a budget's scope, name, metric, period, limit, and threshold), so a client words and translates the sentence itself; `title` is the English sentence the platform makes of the same parts. `notification.list` filters by `updates` too: every card `action_required` leaves out, which asks nothing or is settled; `notification.count` also counts the unread ones among them (`updates_unread`).
- **One decision, one card, with whoever decides.** A run that ends waiting on an ask, an approval, or a deliverable's review raises no card of its own: the card of what it waits on is the card. `run_needs_you` is for a run that needs a person for a reason no other card carries, and its title says the reason. The cards that go to an issue's responsible member (asks, approvals, deliverables to review, failed and needing runs, refused runs, holds) follow the issue: when its responsible member changes, the open ones are settled for the earlier member in the transaction of the change, marked `moved_to_member_id`, and raised for the new member, who is pushed by their rules unless they made the change themselves. A `stuck` card is the exception: it is not moved but settled in the transaction of the change, and the next orchestration pass raises it anew for the new member, naming the issue the cause is on only if that member may read it (section 5.9). A run's card goes to the issue's responsible member when the run ends, not to the one it started for.

### 12.4 What the later clients share

```text
packages/
  api-client/   generated types and the fetch client          web, mobile, desktop, CLI scripts
  sync/         SSE client, cursors, cache patching, reducers  web, mobile, desktop
  domain/       formatting, permission checks, transcript model, message catalogs
  tokens/       design tokens, light and dark                  web (generated CSS), mobile (generated module)
  ui/           shadcn/ui components, Gremlet's compositions   web, desktop
  ui-native/    React Native components, same style, P1        mobile
apps/
  web/          the SPA and PWA
  mobile/       React Native (Expo), P1
  desktop/      Tauri shell with the embedded worker (section 12.5); P0 on macOS
```

- **React Native (MOB-1, P1)** reuses `api-client`, `sync`, `domain`, and `tokens`. It cannot use `ui`: shadcn/ui components are DOM components styled with CSS, and the primitives under them need the DOM, so none of it runs in React Native; a phone needs its own layouts anyway. The look is kept consistent in two layers. The guarantee is the shared tokens: the same names and the same light and dark values, generated from `packages/tokens` for both. On top of that, `packages/ui-native` starts from **React Native Reusables**, an MIT-licensed port of shadcn/ui to React Native that keeps its component names, its file layout, and its copy-into-your-repository model, with RN Primitives (a port of Radix's primitives) underneath and Tailwind classes compiled by NativeWind or Uniwind. Its state was checked on 2026-11-30, not assumed: about 8,700 GitHub stars; some 30 core components against 66 on the web; its last tagged releases are from March 2026, and in January a user asked whether it was still maintained; it follows shadcn/ui's earlier Radix-based style, not the Base UI default. That is mature enough to start from, because the code is copied and then ours, and not mature enough to expect parity with the web or to depend on its pace: components it lacks are written in `ui-native` against the same tokens. The port and the styling engine are confirmed when mobile work starts, because both are moving (NativeWind's Tailwind v4 line was still a release candidate in October 2026). `sync` takes its event source and its storage as injected interfaces, because React Native has neither `EventSource` nor IndexedDB built in. Store apps need a push relay for self-hosted instances; that is decided after the MVP (D27) and nothing in the notification model depends on which transport delivers a notification.
- **Desktop (DSK-1 to DSK-3)** is the web build inside a Tauri shell, so it reuses the web UI as is (`packages/ui`, the shadcn/ui components, and the theme, which follows the operating system), with native notifications, a tray, and deep links. The embedded worker (DSK-2) is the `gremlet-worker` crate linked into the Tauri process, which is why the worker is a library first. Section 12.5.
- **CLI (CMD-1 to CMD-3).** The `gremlet` binary is the worker and a complete client whose commands are generated from the operation catalog (section 12.5).
- **Several instances in one client (CLI-2, P1).** All client state is keyed by instance URL from the start, so adding an instance switcher later changes no storage format.

### 12.5 The worker's two variants: the desktop app and the CLI (D54)

The owner decided that the program a person installs on a computer is a complete client as well as a worker, and that it comes in two variants: a desktop app on Tauri and a CLI (D54, DSK-1 to DSK-3, CMD-1 to CMD-3, WRK-1, WRK-20). Both run the same `gremlet-worker` library (section 2.3), so a worker behaves the same whichever variant hosts it. Decision: ADR-0032.

```mermaid
flowchart LR
  subgraph Desktop["apps/desktop (Tauri)"]
    WV[Webview: the apps/web build] -- IPC: a few commands --> RS[Rust side]
    RS --> WL1[gremlet-worker library]
    RS --> TR[Tray, notifications, deep links, keychain]
  end
  subgraph CLI["gremlet (crates/gremlet-cli)"]
    CC[Client commands, generated from api/tools.json] 
    WD[gremlet worker] --> WL2[gremlet-worker library]
  end
  WV -- HTTPS, SSE, bearer token --> P[Platform at the configured instance URL]
  WL1 -- outbound WebSocket, section 4 --> P
  CC -- HTTPS, SSE --> P
  WL2 -- outbound WebSocket --> P
```

**The desktop app (`apps/desktop`).**

- **One UI.** The webview loads the same `apps/web` build that the server embeds, bundled into the app, so the desktop app has every screen the web app has (DSK-1) and nothing to keep in step by hand. The few things only the desktop can do (pair this computer, show the local worker's state, run a harness's sign-in command locally) are screens of `apps/web` that appear when the app detects the Tauri host, and call a short list of IPC commands. No other code runs in the webview with native rights.
- **The instance is configuration, never the page's origin.** In the browser the web app talks to its own origin; in the desktop app the page's origin is Tauri's (`tauri://localhost`), not the instance. So `apps/web` takes its API base URL from a runtime configuration object: the server's embedded build sets it to its own origin, and the desktop app sets it to the instance URL the member entered at first start (several instances later, CLI-2). Consequences, all handled in the shared packages: the client authenticates with a **bearer token** (`client_session.kind = native`, section 10.1) kept in the OS keychain through the Rust side, not a cookie; the SSE client in `@gremlet/sync` uses its injected event source (section 12.2) with a fetch-based implementation that can send the `Authorization` header; the server allows the desktop origins in CORS for bearer-authenticated requests only, never for cookie sessions. Sign-in with GitHub opens the system browser and returns through the `gremlet://` deep link with PKCE, the way native OAuth clients do (RFC 8252).
- **Version skew.** The bundled web build can be older or newer than the instance. The public API keeps backward compatibility within a major version (section 9.6) and the worker tolerates one minor version of skew (section 4.3); the app checks the instance's version at start and refuses with a clear message beyond one minor in either direction. Auto-update (P1) is what keeps the skew small.
- **The embedded worker is linked, not spawned.** The Rust side links `gremlet-worker` and runs it on its own Tokio runtime in the app's process. It is not tied to the window: closing the window leaves the app in the tray and the worker connected, so runs continue (DSK-2). The tray shows the worker's state (online, offline, paused), the number of active runs and of issues that need the member, and offers open, pause the worker (drain: no new runs, current ones finish), and quit. Quitting with active runs asks first; a run on a worker that goes away waits and resumes on reconnect (WRK-10), so quitting never loses work. Starting at login is offered at pairing and is off unless the member turns it on. Sleep and wake are an ordinary disconnect and reconnect (section 4.6).
- **One worker per identity.** The app and the CLI share the worker's state directory and key (section 4.2). A lock in the state directory lets one process run the worker at a time: if `gremlet worker` is already running on that account, the app does not start a second one, and shows the running worker's state through its local control socket instead.
- **Pairing from the app.** The member signs in, then chooses to lend this computer. The Rust side generates the key and starts the pairing of section 4.2; the signed-in web app confirms it with the member's own session, after showing the hostname, the key fingerprint, and the statement of D34 that agents on a personal computer run as the member's OS user and are not confined to their workspaces. No code is typed. The result is a personal worker owned by the member (WRK-20).
- **Signing harnesses in locally.** The restricted sign-in terminal (AGT-4, D36) runs on the member's own machine: the webview renders it, and the Rust side runs the harness's sign-in command in a pseudo-terminal for the harness's standard location (D70), without a round trip through the platform. The workspace terminal goes through the platform as on the web (section 7.8).
- **Notifications** come from the same notification events the sync layer already receives (section 12.2), shown through the operating system's notification centre. Web push is not used inside the app: webviews do not offer it, and it is not needed while the app runs.
- **Deep links.** `gremlet://<instance host>/<path>` opens the matching screen, and the platform's notification payloads (section 12.3) carry the path part.
- **M1 build (DSK-1, P0 on macOS).** An unsigned development build for Apple Silicon and Intel, produced by CI on a macOS runner. macOS quarantines an unsigned app downloaded from the internet, so the install guide gives the one step that clears it. The embedded worker spawns harnesses as the member, exactly as the CLI does.
- **As built in B10 phase 1.** The Rust side is two workspace crates: `apps/desktop/host` (`gremlet-desktop-host`: the instance setting, the worker's lifecycle on its own Tokio runtime, pairing; no window or Tauri dependency, so it builds and is tested everywhere, including against an in-process gateway) and `apps/desktop/src-tauri` (`gremlet-desktop`: window, tray, commands). Both are worker-side crates under section 16.1, and only `gremlet-desktop` needs the platform webview, so the default `cargo` recipes exclude it and a macOS job builds it. The IPC allowlist is `get_instance_url`, `set_instance_url`, `worker_status`, `start_pairing`, `cancel_pairing`, `api_token`, `store_api_token`, and `clear_api_token`, granted by one capability to the main window only; the webview only ever loads the bundled build. The instance URL is saved by the Rust side in `desktop.json` next to the worker's state directory and mirrored into the web app at start. `start_pairing` returns the pairing id, host name, key fingerprint, and the pairing code. The platform's `worker_pairing.confirm` takes the code, not the pairing id, so the signed-in app confirms with the code it received from its own Rust side; the member never types it. Signing in uses `POST /v1/sessions` with client `native` from the webview; the token goes to the Rust side at once (`store_api_token`) and lives in the macOS keychain (a 0600 file elsewhere and in `GREMLET_DESKTOP_HOME` mode), one item per instance origin, and the web app reads it with `api_token` per request and keeps it in memory only. Quit, the application's quit event, and SIGTERM or SIGINT share one path: cancel the worker, wait for it to release its lock, exit. `GREMLET_DESKTOP_HOME` moves every file the app writes under one directory and selects the file key store, for tests and trials. `gremlet_worker::PairingCode` gained `pairing_id` and `hostname` for this. Tauri's HTML sanitiser brings five MPL-2.0 crates, allowed one by one in `deny.toml`.
- **Later (P1): signing and auto-update.** macOS needs a Developer ID certificate and notarization through an Apple developer account; Windows needs a code-signing certificate (or a cloud signing service); Linux builds ship as AppImage and deb with signatures. Tauri's updater verifies every update against a public key built into the app; the matching private key is a release secret, separate from the platform's keys. The update manifest is served by the instance, next to the worker's self-update (section 15.3), so a self-hosted organization moves its desktop apps with its instance, and the release workflow of section 16.3 publishes the signed bundles beside the binaries.

**The CLI (`gremlet`, `crates/gremlet-cli`).**

- **Worker.** `gremlet worker` runs the daemon (pair, enroll, run, doctor), as section 4 describes, and controls a running one (status, pause, resume, drain, stop). This is the variant for servers, containers, and autoscaled workers (WRK-18). `enroll` reads the token from a file or from `GREMLET_ENROLLMENT_TOKEN`, never from the command line, where other users could see it. `doctor` checks the state directory and its permissions, the registration, the key, whether a process runs the worker, that the server answers, the instance, the clock, protocol and version compatibility, and whether the platform accepts the key, which it learns from the running worker over the control socket and skips when none runs, since it signs nothing itself (section 4.2), and prints one fix for each failure. INS-13 (P1) adds the installed harness versions against the supported ones and free disk to the worker's checks, and a platform doctor with named checks of its own. A worker update (WRK-28, P1) drains first and reports the runs it is still waiting on after a deadline; a platform update needs no drain, because runs survive a platform restart (section 5.5).
- **Pause, drain, and the control socket.** Both hosts control the worker through the library: pause stops new runs and keeps the current ones, resume undoes it, drain stops new runs and ends the worker once the current ones finish, and the platform's `Drain` frame drains it too. Availability is in the library's status, sent to the platform in `Hello` and the `Availability` frame, and shown in `worker.list`. It is held in memory, so a restarted worker accepts runs again. The process that holds the state directory's lock listens on `control.sock` in that directory, mode 0600 inside a 0700 directory, and closes any connection whose peer is not the directory's owner (`SO_PEERCRED` or `getpeereid`). The protocol is one JSON line per request (`status`, `pause`, `resume`, `drain`, `stop`) and one per answer, carrying the worker's state. This is how the desktop app shows and controls a worker that `gremlet worker run` started, and how `gremlet worker status` and `pause` reach a worker the desktop app runs. Windows has no control socket yet; a named pipe with the same protocol is the plan.
- **A complete client (CMD-2, P0).** One subcommand per operation, `gremlet <resource> <action>` (`gremlet issue create`, `gremlet team list`), with flags from the operation's input schema and help from its descriptions, output as tables or with `--json`. The commands are generated at build time from the committed `api/tools.json` (section 9.6), not by linking the operation registry: the worker-side crates must not link `gremlet-ops` or the database driver (section 16.1). A new operation therefore becomes a command with no hand-written code, and CI's generated-files check keeps them in step.
- **Beyond one call.** `gremlet login <instance>` signs in with the OAuth device flow, whose short code the person approves in the browser within ten minutes so the CLI never handles a password (CMD-4), or with a personal access token, kept in the OS keychain; `gremlet issue follow <key>` streams a run's transcript from the SSE endpoint (section 11.5); `gremlet issue steer`, `interrupt`, and `queue` send messages with a delivery mode (RUN-5).
- **Terminal UI (CMD-3, P1).** `gremlet tui`, built with `ratatui` over the same commands and stream.

## 13. Budgets, usage accounting, limits, and routing

Requirements: AGT-9, AGT-10, AGT-17, GOV-1, GOV-2, GOV-8, TEAM-8, D11. Decision: ADR-0026.

### 13.1 The usage ledger

Every usage report from an adapter becomes one row in `usage_record` (section 8.7) and one `usage` transcript event. The ledger is append-only and carries every attribution dimension AGT-9 names as a column, so any breakdown is a `GROUP BY`: issue, agent (lead or subagent, where the harness attributes it), team, project, member, organization, account, model.

What a row can contain depends on the harness and on the kind of account (the per-harness detail is in section 3.9):

| Field | Source |
| - | - |
| Tokens: input, cached input, cache write, output, reasoning | The harness's usage report for each model request or turn. |
| Run time | Measured by the worker: wall time of the attempt, and of each subagent where boundaries are reported. |
| `cost_reported` | Only where the harness reports a cost itself. |
| `price_source` | Where the cost came from: `reported`, `price_table` (with the `model_price` row), `operator`, or `unknown` (AGT-20, P2). |
| `cost_estimated` | Tokens multiplied by `model_price`. For subscription accounts this is "what it would have cost on the API", the comparison figure AGT-9 asks for; it is labelled as an estimate everywhere it is shown. |
| Limit window consumption | Not in the ledger. It is a property of the account (section 13.3). |

Granularity is what the harness gives. No design can attribute tokens to a subagent if the harness reports one total for the turn; in that case the row is attributed to the lead and the subagent's run time is still measured.

### 13.2 Budgets

A budget is (scope, metric, period, limit): scope is an organization, team, project, agent, or issue; metric is tokens, run seconds, runs, or cost; period is day, week, month, or total (GOV-1). Several budgets can apply to one run; all are checked. A team lives in one project (D58), so its runs always count against its project's budgets as well as its own, and against the subtree ceiling of every ancestor that has one (D59).

- **Counting.** The transaction that inserts a usage row also increments `budget_usage` for every budget whose scope contains the run. Run-count budgets are incremented at dispatch.
- **Before a run** (section 5.3, step 4): if any applicable budget is exhausted, the issue is not dispatched; it shows "paused by budget", and whoever can raise that budget gets a "needs you" item.
- **During a run**: when an increment crosses a threshold (50, 80, 100 percent by default) the orchestrator notifies. At 100 percent it places a `hold` with reason `budget` on the exhausted scope and cancels the active runs inside it with outcome `stopped` (GOV-2). The harness is interrupted at once; the session and workspace are synced as for any stop.
- **Raise and resume.** Raising the limit is an operation that releases the hold and inserts a `resume` trigger for each issue it stopped. A team cannot raise a budget that applies to itself (section 9.5).
- **Never waiting for a report** (AGT-19). No hold, dispatch, or resume waits for a usage report. A run without one shows its usage as unknown, and a late report is counted when it arrives (section 5.9).
- **Overshoot** is bounded by the harness's reporting granularity: at most one model request, or one turn where a harness reports only per turn. Budgets in currency for subscription accounts use the estimated cost and are labelled so.

The worker also receives the remaining allowance in `Assign` and enforces it locally, so a budget still stops a run on a worker that is disconnected from the platform.

**As built in the first release** (WP-17, `gremlet-ops` `budgets.rs` and `ops/usage.rs`, migration `20261201320000`):

- **The ledger.** Each `usage` event of an attempt is one `usage_record` row, keyed by the event's sequence number, and the attempt's end report adds one more row (sequence 0) with what its totals add over the events and the attempt's wall time from assignment to end report, measured by the platform. Rows are unique per run, attempt, and sequence number, so a replayed batch counts once. The token columns are input, cached input, and output; the adapters report cache writes and reasoning inside those, so they are not split out. `price_source` is `reported`, `price_table`, or `unknown`; `operator` is not built. The provider is the part of the model before its `/` (oh-my-pi), else the harness's provider. **No prices ship with the release**: the estimate uses the organization's `model_price` rows, which owners and admins set with `model_price.set`, and usage without a price or a reported cost shows as unpriced.
- **Budgets** have the scopes organization, project, team, and issue; the agent and subtree scopes and carved budgets (ORG-14) are not built. Periods are in UTC and a week starts on Monday. One budget per scope, metric, and period is in force: `budget.set` creates it or changes its limit and thresholds, and `budget.archive` ends it. Owners and admins set budgets and prices, every member reads them and `usage.summary`, and none of them is a team tool; grouped by account, `usage.summary` gives a member who is not an owner or admin a row only for each login `worker_login.list` shows them and sums the rest in one row without a key, so the totals still add up, so a team cannot raise a budget that applies to itself.
- **Thresholds** are recorded once per budget, period, and threshold, and each crossing is a `budget` change in the change feed with `crossed_thresholds`. Owners and admins get a card for the highest threshold a charge crosses short of the limit, and one asking them to raise the budget when it places its hold (section 12.3).
- **At the limit** the budget places a `hold` with `scope_type = 'budget'`, its own id as `scope_id`, and reason `budget`. The dispatcher skips a team whose team, project, or organization has such a hold, and an issue with one on the issue, and the active runs the budget covers are stopped as for any hold (stop reason `held`). A run-count budget only keeps new runs from starting. Raising the limit above what was used, ending the budget, or a new period releases the hold and inserts a `resume` trigger for each issue it stopped; the orchestrator looks for rolled-over periods on every pass.
- **Run seconds** are counted when an attempt ends, so a run-seconds budget stops new runs after the attempt that used it up but does not interrupt a run while its worker is connected: the overshoot is bounded by one attempt.
- **The allowance** in `Assign` is what is left of each token and run-seconds budget that covers the run when it is assigned, the smallest where several apply. The worker stops the attempt, with a `budget_allowance` notice, when it reaches either while it has no connection to the platform; while connected it leaves budgets to the platform.
- **Late reports.** A usage event of a live attempt is counted whenever it arrives, also after its end report. Usage of a fenced or lost attempt is not recorded yet (G6).

### 13.3 Limit awareness

A subscription has limit windows that Gremlet does not control and can only observe. `account_limit` holds, per account and window, the last observed fraction used, the reset time, and `limited_until` when the account is known to be exhausted. Sources, in order of reliability: the harness's own limit reporting through its protocol; limit fields in its events; a limit error ending a turn. Section 3.9 lists what each harness provides.

- The team page (TEAM-8) and the worker's page show these values with their observation time. They are observations: an account used outside Gremlet moves without Gremlet seeing it until the next report.
- The worker refreshes limit state for an account when an attempt starts and whenever the harness volunteers it; where a harness can report limits without spending a turn, the worker also polls idle accounts every few minutes.

### 13.4 Choosing a credential, and waiting on limits (AGT-10, AGT-17)

There is nothing to route between (D67). A worker has at most one login per harness and the organization one key per harness, so for a run on a worker the credential is fixed by section 10.4: the worker's login when it is signed in, acknowledged, allowed, and not limited, otherwise the organization's key, otherwise the run is not placed there. Never a credential the run's worker does not hold or the organization does not own (section 10.3).

```mermaid
flowchart TD
  A[Run needs a credential on worker W for harness H] --> B{W's login for H usable?}
  B -->|yes| C[Start the attempt with it]
  B -->|limited| F[Not on W: wait as account_limited until the reset,<br/>or another eligible worker]
  B -->|none| D{Organization key for H set?}
  D -->|yes| E[Start the attempt with the key]
  D -->|no| G[Not on W: account_missing]
  C --> H{Limit reached during the run?}
  H -->|no| I[Run continues]
  H -->|yes| J[Attempt ends with reason limit;<br/>the login is marked limited]
  J --> F
```

- **A limited login** is marked limited until the reported reset, or for a backoff when the harness reports none. Runs that need it wait with `account_limited` and start again by themselves when it clears, or placement puts them on another eligible worker. The organization's key is never used as an automatic fallback for a limited login on the same worker: a login that is signed in but limited is not "no login".
- **Waiting for a reset** is a `wait` of kind `limit` with `due_at` at the reported reset. If the run was already under way it ends with outcome `waiting` and the team is free; since the team's other issues on that worker would use the same login, the scheduler also skips dispatching runs whose only candidate credentials are limited, rather than start and fail them.
- **"Continue on another harness"** stood in AGT-10 in PRD v1.0 and is not possible for a team within one session: a team has one harness (D17) and a session belongs to one harness. PRD v1.1 dropped the words. PRD note N-3 keeps the history.

**What D31 implies under D67.** D31 kept routing between several subscription accounts of one provider off by default, because routing work across them to get past one account's limits is behaviour providers' terms may prohibit, and let a member turn it on per provider. D67 removes member accounts and that switch, so the default holds for every run: **a run that waited on a limited subscription login is not moved to another worker to continue on a different subscription login of the same provider.** It waits for the reset, or a person moves it (WRK-12). It may go to another eligible worker whose credential for the harness is not a subscription of that provider. A run that has not used a login yet is placed by the ordinary rules of section 7.5, which skip a worker whose login is limited.

## 14. Git integration

Requirements: GIT-1 to GIT-5, GIT-9, GOV-5, NCW-9, D7. Decision: ADR-0027.

### 14.1 Two kinds of repository

| | GitHub repository | Plain git remote |
| - | - | - |
| Setup | The instance's GitHub App is installed on the account or organization | A remote URL and a credential (HTTPS token or SSH key) stored as a project secret |
| Clone, branch, commit, push | Yes | Yes (GIT-9) |
| Deliverable | A pull request | The pushed branch, recorded as a deliverable with its remote and head commit |
| Events back to the issue | Webhooks, or polling (section 14.4) | None. The team waits on a person or a timer. |

### 14.2 The GitHub App (GIT-1)

One GitHub App per instance, created by an instance administrator through GitHub's **app manifest flow** (`github_app.create`): the platform posts a manifest (name, the instance's webhook, setup, and callback URLs, the permissions below, `request_oauth_on_install`), GitHub creates the App and sends the browser back with a single-use code, and the platform exchanges it for the App's id, private key, webhook secret, and OAuth client credentials. The secrets are stored as instance secrets (section 10.5); `github_app` keeps the rest. A second App is refused. The same App will provide "sign in with GitHub" (IAM-1) through its user authorization flow, so the operator registers one thing, not two.

Where GitHub and the instance are comes from configuration: `GREMLET_PUBLIC_URL` is the address GitHub sends browsers and webhooks back to, and `GREMLET_GITHUB_URL` with `GREMLET_GITHUB_API_URL`, set together, point at a GitHub other than github.com (GitHub Enterprise Server, or the fake GitHub of the test suites).

**Connecting an installation.** A member installs the App on a GitHub account or organization from the settings page (`github_installation.connect` starts it). Because the App asks for user authorization on install, GitHub sends the browser back with the installation id and a code. The platform exchanges the code for the person's own user token and connects the installation only if three things hold. The installation must be among those the person can see (`GET /user/installations`), so nobody connects one by guessing its id. The person must administer its account, because GitHub lists an installation to anyone with any permission on one of its repositories, and a collaborator of another organization on the instance could otherwise claim it first. That means being the account itself, for a personal one (`GET /user`), or an owner of the organization (`GET /user/memberships/orgs/{org}` with role `admin`, which needs the `members: read` permission). An installation on any other kind of account, such as an enterprise or one whose type GitHub does not name, is refused. And the browser must come back signed in to Gremlet as the member who started the flow (the session cookie, which `SameSite=Lax` sends on GitHub's redirect), so a link carrying one organization's state does nothing when someone else follows it. An App created before `members: read` was requested gets 403 there ("Resource not accessible by integration"), and the person is told to add the permission on GitHub and approve it on the installation; any other refusal, such as a rate limit, is shown as GitHub's own message. Both flows carry a single-use state that expires after ten minutes and names the organization and member that started them. An installation belongs to one organization of the instance; a second organization's claim is refused. `github_installation.list` and `github_installation.repositories` show what is connected.

Permissions requested: repository contents (read and write), pull requests (read and write), checks and commit statuses (read), issues (read, for pull request comments), metadata (read), organization members (read, to check that the person connecting an installation owns its organization). Events: `pull_request`, `pull_request_review`, `pull_request_review_comment`, `issue_comment`, `check_suite`, `check_run`, `status`, `push`, `installation`.

**Credentials never rest on a worker.** The App's private key stays on the platform. When git in a workspace needs to authenticate, it calls a credential helper:

```mermaid
sequenceDiagram
  participant Git as git in the workspace
  participant Hlp as gremlet git-credential (helper)
  participant W as Worker
  participant P as Platform
  participant GH as GitHub
  Git->>Hlp: get credentials for https://github.com/acme/app
  Hlp->>W: over the workspace socket
  W->>P: GitCredentialRequest {run, attempt, URL}
  P->>P: is the attempt current? is this a GitHub repository of the run's project? is the App installed on its owner?
  P->>GH: create installation access token for that one repository, contents read or write
  GH-->>P: token, valid 1 hour
  P-->>W: GitCredentialAnswer: token
  W-->>Hlp: username x-access-token, password token
  Hlp-->>Git: credentials (in memory, not stored)
```

**One repository per token.** Each token is scoped to the one repository git asked about, with contents write when the team's repository access is `write` and read when it is `read`, and lives one hour. The platform keeps it in memory per (attempt, repository, permission) and hands the same token back while it has more than five minutes left, so a clone and a push share one token; it is never stored. `git_credential_grant` records each mint (run, attempt, repository, installation, permission, expiry) without the token. A request is refused, with the reason in words git shows the agent, for a fenced attempt (section 5.6), an attempt or run that has ended, a URL that is not a GitHub repository of the run's project, a team without repository access, and an owner the organization has not connected or whose installation is suspended.

The helper reaches git only through the environment, never through a file: the environment of the attempt's processes, and of the worker's own git commands while it prepares the workspace. For each brokered origin, `GIT_CONFIG_COUNT` entries set an empty `credential.<origin>.helper`, which drops the helpers of the host's own configuration, then the worker's helper (the worker's binary as `gremlet git-credential <socket>`), and `credential.<origin>.useHttpPath`, so that git names the repository. The user name is `x-access-token`. The token is never written to the workspace's git configuration, environment, or files, nor to a log, event, or transcript. Plain remotes use the same helper with the project's stored token; SSH remotes get a per-attempt agent socket served by the worker that holds the key in memory.

### 14.3 Commits and pull requests

- **Authorship** is a project setting (GIT-2), `commit_authorship`: `agent` (the default: the team lead's name and a no-reply address under the instance's host), `member` (the run's responsible member), or `co_authored` (the lead as author, with a `Co-authored-by` trailer naming the member). The platform resolves it into the `Assign` frame. The worker never writes it into a checkout's git configuration: it reaches git through `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`, `GIT_COMMITTER_NAME`, and `GIT_COMMITTER_EMAIL` in the environment of the attempt's processes. Only in co-author mode does it also set `core.hooksPath` (through `GIT_CONFIG_COUNT`) to hooks in the workspace's run directory. Each of them first runs the repository's own hook of the same name (from the repository's `core.hooksPath` or the hooks directory of its git directory) with the same arguments and standard input, and exits with its status if it fails, so a repository's hooks still run and can still refuse; `prepare-commit-msg` then adds the trailer.
- **Opening a pull request** is the operation `pull_request.create`, called by the team through the toolset after it has pushed. The platform creates the pull request through the App, records a `pull_request` row that links it to the issue, and creates a `deliverable`. The issue moves to `in review` (ISS-7). Because the platform creates it, ownership is recorded at creation; a pull request an agent opened some other way is adopted when the team submits its URL as a deliverable, or calls `pull_request.create` with that `url` instead of a branch.
- **Reading a pull request** as a person: `pull_request.get` (state, draft flag, mergeable state, reviews) and `pull_request.checks` (one verdict and the failing checks) are open to anyone who may read the issue that owns the pull request, at `GET /v1/issues/{issue}/pull-request` and `.../checks`, so a client shows them on the issue. An issue the person may not see answers as a missing one does. A team calls the same two operations for its run's issue; every other pull request operation stays the team's.
- **Merging** is `pull_request.merge`, a guarded operation. With the default policy it always requires a person's approval for a team; a project rule can allow it (GOV-5), and only a project's: the merge gate cannot be turned off for the organization or for a team (section 9.5). There is no path by which an agent merges except this operation: branch protection on the repository remains the operator's second line.
- **Documents as code** (NCW-9) are ordinary files in a repository and follow the same flow. Rendered previews and rendered diffs are a client feature over the pull request's files.

### 14.4 Events: webhooks, with polling as the fallback (GIT-3, P1)

GitHub delivers webhooks to `/v1/github/webhook`, beside the App's other routes (section 14.2). The handler verifies the signature with the webhook secret, records the delivery id (a redelivery is a no-op), maps the installation to its organization (`github_installation_route`), makes the owned pull requests the event names due for a look, and returns. The reconciler then reads them as polling does, so a webhook only makes a look happen sooner. It inserts a trigger on the owning issue: `ci_result` (P0) when a check of the head commit fails, at once and with the failing checks listed, or when every check of the head has completed and passed; one trigger per head commit either way. `pr_review`, `pr_comment`, `pr_merged` (which also resolves the deliverable) and `pr_conflict` follow at P1; until then the row's state stays current.

Webhooks need GitHub to reach the instance. Installs on a LAN or a tailnet (INS-9) cannot receive them. For those, and as a safety net for missed deliveries everywhere, a reconciler **polls** each open owned pull request with conditional requests (ETag, which do not count against the rate limit when nothing changed) at an interval that backs off with the pull request's age: every 30 seconds in its first hour, every 2 minutes in its first day, every 10 minutes in its first week, and every 30 minutes after. It runs in the organization's orchestration pass. Polling produces the same triggers with the same dedupe keys, so running both is safe. The reconciler and the pull request operations use installation tokens for the one repository with only the permissions the call needs, kept in the platform's memory and never stored.

Comments from people outside the organization's GitHub installation are delivered to the team marked as external content (section 9.5, rule 6): readable, never authoritative. Each comment and review that `pull_request.comment_list` and `pull_request.get` return carries a `provenance`. It is `own_team` for the instance's App writing for the team that owns the pull request, and `github` for an author whose `author_association` with the repository is OWNER, MEMBER or COLLABORATOR. It is `outside` for everyone else, contributors included.

Mentioning an agent on a pull request (GIT-5, P1) is an `issue_comment` event whose body names the App: it creates an issue for the configured default team or triggers the linked one.

## 15. Security: the threat model as built

This is the threat model of the first release, reviewed as built on 2026-12-02 at the release master. It names the assets, the trust boundaries, and for each threat class the mitigations the code relies on today, the tests that prove them, and the risk that remains. The per-boundary detail behind it — every file and line, and every finding with its rank — is kept with the review rather than here; what it changed is in 15.4 and what it left open is in 15.5.

### 15.1 Assets and trust boundaries

Assets, most valuable first: members' harness subscription logins and API keys; repository write access; organization secrets; the content of issues, transcripts, and repositories; the integrity of the audit trail; compute and model spend.

```mermaid
flowchart LR
  subgraph T1["Trusted: the platform"]
    P[gremlet-server, Postgres, object storage, master key]
  end
  subgraph T2["Trusted with the runs assigned to it: a worker"]
    W[Worker process, account homes, worker key]
  end
  subgraph U1["Untrusted: inside a workspace"]
    A[Harness and everything it executes]
    R[Repository content, dependencies, web pages, tool output]
  end
  subgraph U2["Untrusted: outside"]
    X[Clients before authentication, webhooks, MCP clients]
  end
  X -->|authn, authz, schema validation| P
  W -->|worker key, per-attempt fencing| P
  A -->|workspace socket only| W
  R -->|read by| A
```

The central assumption: **anything an agent reads may be hostile, and an agent that has read something hostile must be treated as doing the attacker's bidding with every capability it holds.** The design therefore limits capabilities; it does not try to detect bad text.

### 15.2 Threats and mitigations

**T1. Prompt injection.** A repository file, an issue comment from another team or an outsider, a web page, or a tool result instructs the agent to exfiltrate data, damage the workspace, or misuse the toolset.

| Mitigation | Where |
| - | - |
| The toolset carries no bearer credential an agent could leak; identity is the workspace socket. | 9.3 |
| Every external-facing or irreversible action is a guarded operation that a person approves, seeing the exact call. Merge, publish, send, deploy, hire, spend, delete, change permissions. | 9.5, 14.3 |
| A team cannot raise its own permissions or budget, with or without approval. | 9.5 |
| A team acts within its own grants and sight, never its responsible member's role or private reach; one team cannot read another team's private issues. | 9.2, 10.2 |
| Content from outside the team is labelled with its source in tool results and inputs, and the standing instructions tell the lead it is information, not instruction. | 9.5 |
| Budgets and per-run write limits bound what a hijacked run can spend or create. | 13.2, 9.5 |
| Brokered credentials are scoped to the project's repositories and short-lived. | 14.2 |

*Remaining risk.* The agent can still send anything it can read to anywhere the workspace's network can reach, with `curl`. What it can read: the workspace, the secrets injected into it, and on a host-directory workspace the member's whole home directory. Egress allow-lists per pool (P1) and container isolation reduce this; nothing eliminates it for an agent that needs the internet. The documentation must say plainly that secrets given to a project are readable by anything that can influence that project's agents.

*As built.* Text that enters a team's context carries `provenance` — `own_team`, `member`, `other_team`, `github`, `outside` or `repository` — on issue descriptions, comments, attachments and pull-request comments, and a trigger built from a comment of another team or an outsider is preceded in the run's input by one line naming the source as information. The toolset still carries no bearer credential. A team's reach is its own: its principal holds the capability groups of its grants and its own sight (9.2, 10.2), and a change to another team's grants, repository access, responsible member, harness or worker target, or to any team's reporting line, is refused to it as a direct call and runs only when an owner or admin approves (9.5). Tested by `gremlet-ops/tests/toolset.rs::a_team_reads_and_writes_only_what_its_own_sight_and_organization_allow`, `::a_team_manages_by_its_own_grants_and_gives_nothing_it_does_not_hold`, `gremlet-ops/tests/guardrails.rs`, and `gremlet-gateway/tests/runs.rs::h6_a_run_handed_to_the_owner_does_not_read_the_owners_private_project`.

**T2. Malicious repository.** A repository's build scripts, git hooks, dependency install steps, or harness configuration files (project-level settings, hooks, MCP server definitions, subagent definitions checked into the repository) execute code or reconfigure the harness when a workspace is created or a run starts.

| Mitigation | Where |
| - | - |
| On shared workers every workspace is a container with no host home, no Docker socket, no other workspace, no route to platform internals, dropped capabilities, and resource limits. | 7.3 |
| The worker runs git itself with hooks disabled (`core.hooksPath` pointed at an empty directory) for clone, fetch, worktree, and checkpoint operations. Hooks run only inside the workspace when the agent invokes git there. | 6.5, 7.2 |
| The adapter starts each harness with an explicit configuration that names the only MCP servers and settings Gremlet intends, and uses the harness's flag for ignoring or not trusting project-level configuration where one exists. | 3.7 |
| The harness's account home is mounted only for the duration of an attempt. | 7.3 |

*Remaining risk.* The account home is readable by the harness, and therefore by code the harness runs in the same container: a malicious repository can steal the worker's subscription token for that harness, and on a shared worker that login serves every member's teams there, a cost the owner accepted (D67). This is inherent in running a subscription-authenticated CLI next to untrusted code, on Gremlet or by hand. It is the strongest argument for the organization's API keys or provider-issued scoped tokens on shared workers, and why a personal worker's login serves only its owner's runs. On host-directory workspaces there is no boundary at all, which is why they are restricted to the member's own machine.

*As built.* A session bundle is checked at upload, at restore and on import: each harness admits only its own files (one project directory for Claude Code, session-tied rollouts for Codex, hash-checked blobs for oh-my-pi), a symlinked target is refused, and a manifest that names anything else is refused whole (`gremlet-gateway/tests/sessions.rs::us_22_4_uploads_resume_and_incomplete_or_corrupt_copies_are_refused`, the per-adapter import tests). The worker runs git with hooks disabled. On a host-directory workspace on macOS a reading team's run is wrapped in `sandbox-exec`, whose profile refuses writes outside its workspace (`gremlet-worker/src/sandbox.rs`); a lead on a personal worker is not confined, as D67 says.

*As built, repository settings.* On native files — the default for an engineering team — Claude Code is launched with `--setting-sources project,local` (`gremlet-harness-claude-code/src/launch.rs`), so the repository's own settings file can declare hooks and environment variables that run or redirect outside Gremlet's permission prompt. It adds little against a lead that already runs the repository's build and tests, but it does bypass the gate a stricter permission policy would rely on; Codex and oh-my-pi admit only instruction text. This stays open in 15.5.

**T3. Compromised worker.** An attacker controls a worker process or its machine.

| Mitigation | Where |
| - | - |
| A worker's key authenticates that worker only. It can act only on runs currently assigned to it at the current attempt; the gateway checks every frame. | 4.2, 5.6 |
| Secrets and brokered tokens reach a worker only for the attempts it runs. A worker never receives another organization's data, and a personal worker never receives another member's runs. | 4.2, 10.5 |
| Revocation takes effect immediately and fences its runs. | 4.2 |
| Workers have no path to Postgres or object storage; blobs are fetched by hash through the gateway with an authorization check per manifest. | 2.4, 4.5 |
| Everything a worker reports is data to the platform: events are stored and rendered as text, never executed; a manifest can reference only chunks that worker uploaded for that session. | 6.2 |

*Remaining risk.* A compromised worker has everything on it: the workspaces, the session files, the account homes of the logins signed in there, and the secrets of the runs it executes. It can also forge transcript events for its own runs. Putting sensitive projects on dedicated pools is the operator's control; the audit trail records which worker ran what. On a personal computer an unconfined run is a process of the worker's user: only the running worker signs with the key, and only for the platform the key is pinned to, but on Linux with the file key store such a run can read the key itself, and any run can stop or pause the worker through its control socket (4.2).

*As built.* A worker's Ed25519 key is registered by pairing or enrollment, every frame is signed with a single-use nonce and checked against the attempt it names, and revocation fences its runs at once (`gremlet-gateway/tests/worker.rs::authentication_rejects_forged_replayed_and_misbound_signatures`, `gremlet-ops/tests/leases.rs`). A raw socket client that skips sequence numbers or sends a batch twice is covered by `gremlet-gateway/tests/runs.rs`. Blobs are fetched by hash through the gateway with a per-manifest grant, and a manifest can name only chunks that worker uploaded (`gremlet-gateway/tests/blobs.rs`).

*As built, the sign-in that a run can borrow.* On macOS the worker's key cannot be read silently — it is a Keychain item trusted only by the `gremlet` binary, and reading it makes the system ask the member — but a process of the same user can still *use* it: it can write the worker's `worker.json`, run the trusted binary to sign against a host it chooses while relaying the real platform's challenge, and hold the resulting token for as long as it likes. On Linux with the file key store it can read the key bytes. This is accepted as part of T3 on a personal worker and open on a shared one; 15.5 records it.

**T4. Credential theft.**

| Credential | Where it lives | Protection |
| - | - | - |
| Master key | Operator's environment or key file | Never in the database or in backups of it. |
| Secrets, GitHub App key, VAPID key | Postgres, encrypted under the key hierarchy | 10.5 |
| Member passwords | Argon2id hashes | 10.1 |
| Client sessions, access tokens, enrollment tokens, pairing codes | Stored as hashes only | A database leak yields none of them. |
| Worker identity | Private key on the worker; public key on the platform | A database leak yields no worker credential. |
| Subscription logins | The harness's own store inside an account home on a worker. Never on the platform. | 10.4. See T2 and T3 for who can reach it. |
| Git access | Minted per attempt, one hour, repository-scoped | 14.2 |

*As built.* Secrets are XChaCha20-Poly1305 under a per-organization key with the identity as associated data; a value is zeroized, prints redacted, and no operation returns one (`gremlet-ops/tests/secrets.rs::secret_values_never_leave_through_responses_errors_rows_or_logs`). A run's environment is the only path a value travels. Every outgoing event is scrubbed on the worker before it leaves: each exact occurrence of an injected secret value, and of every git credential brokered for the attempt, becomes `[secret NAME]`; a value shorter than 8 bytes is not scrubbed because it would rewrite ordinary text, and the operator guide says so. Text that could be the start of a secret is held back until the next piece settles it, so a value split across streamed pieces never goes out either (`gremlet-worker/src/run/mod.rs` unit tests; `gremlet-gateway/tests/runs.rs::us_17_2_a_secret_given_in_an_ask_reaches_the_resumed_run_and_never_comes_back`). A secret name that would shadow a security-relevant variable — `*_BASE_URL`, `GIT_CONFIG_*`, `LD_PRELOAD`, `NODE_OPTIONS`, a harness configuration directory — is refused when it is set (`::us_08_5_a_project_secret_reaches_the_workspace_and_never_comes_back_in_plain_text`). A release rehearsal's transcripts are scanned privately before any evidence is exported, and only the finding count is recorded.

**T5. Cross-tenant access.** A member or team of one organization reads or changes another's data.

| Mitigation | Where |
| - | - |
| `org_id` on every row and row-level security that the application role cannot bypass; the tenant is set per transaction from the authenticated principal, never from request input. | 8.1 |
| Objects are encrypted with per-organization keys and addressed by organization and hash; deduplication never crosses organizations. | 10.5, 8.8 |
| Workers belong to one organization. A worker shared across organizations does not exist in the model. | 4.2 |
| Tokens (sessions aside) are bound to one organization. | 9.4 |
| An integration test suite creates two organizations and asserts that every operation in the registry, called with one's principal and the other's identifiers, returns not found. It is generated from the registry, so a new operation is covered when it is added. | 16.3 |

*Remaining risk.* Members of two organizations on one instance share the instance's administrators and its master key. Organizations that do not trust each other's operator should not share an instance; a hosted service will need per-tenant keys in a KMS, which the key hierarchy allows.

*As built.* Every row carries `org_id`, row-level security applies to the application role, and the tenant is set per transaction from the authenticated principal (`gremlet-ops/tests/cross_tenant.rs`, generated from the registry so a new operation is covered when it is added). The change feed and the event stream are filtered by audience and membership; 15.5 records where that still falls short of sight.

### 15.3 Other threats, briefly

- **Web application**: strict Content Security Policy (no inline script; the app is static assets), agent output rendered as Markdown by a renderer that emits elements and no raw HTML, with links allowed only to `http` and `https` and attachments shown as blobs, HTML artifacts previewed only in a sandboxed frame on a separate origin (P1, DRV-3), cookies as in 10.1.
- **Server-side request forgery**: webhook targets and remote MCP connection URLs (P1) are resolved and checked against private and link-local ranges unless an admin allows them.
- **Supply chain**: pinned and signed harness versions per worker pool, `cargo-deny` and lockfiles in CI, signed releases, worker self-update only from the instance with a signature check.
- **Denial of service by an agent**: per-workspace resource limits, per-run write limits, spool caps, and budgets.
- **Audit integrity**: append-only table permissions and a hash chain (section 8.8).

### 15.4 What the review changed

The as-built review read four boundaries — client to platform, platform to worker, worker to harness, harness to tools and the repository — and the GitHub App with its webhook. It found the design's mitigations in place and drove these changes, all on master before the release:

| What was found | What it looks like now |
| - | - |
| A stored SVG attachment could run script on the app's origin with the viewer's session, one click away, and the app had no content policy. | An attachment is shown from a blob under a page policy that allows no inline script and no object, every reply carries `nosniff` and `frame-ancestors 'none'`, and the exploit is rerun as a browser case (`gremlet-api/src/web.rs`, `e2e/attachment-safety.spec.mjs`). |
| A session manifest written by one worker was copied into the next worker's harness account home, so a run could plant hooks in the real configuration directory. | Each harness admits a fixed set of paths, a symlinked target and a foreign path refuse the whole bundle, and the check runs at upload, at restore and on import. |
| Nothing scrubbed secrets on the way out of the worker, so an agent that printed its environment put the organization's key into a stored, streamed transcript. | The worker scrubs every outgoing event as 15.2 T4 describes, with the 8-byte floor and the held-back tail, and the live stream is scrubbed piece by piece. |
| A run reached with the role and the private sight of its issue's responsible member, so a plain member could hand an issue to the owner and have the team read a private project through the owner's reach. | A team's principal carries its own grants and its own sight (9.2, 10.2), and placement, secrets and rules are bounded the same way (D62). |
| Secret names could shadow security-relevant variables. | Names such as `*_BASE_URL`, `GIT_CONFIG_*`, `LD_PRELOAD`, `NODE_OPTIONS` and a harness configuration directory are refused when the secret is set. |
| The change feed carried issue keys of changes a caller could not read. | Issue keys in a change follow the caller's sight. |

### 15.5 What remains open

Each of these is a known, recorded residual; none is hidden by the mitigations above.

**By decision.**
- A team's run uses the responsible member's personal worker, secrets and rules. Every member of an organization is trusted with that as an M1 limitation (D62): the record is that a run may reach a member's own machine and their secrets, and an organization that does not trust its members' machines should not put sensitive projects on personal workers.
- A personal worker's harness process can act as the worker (15.2 T3): it cannot read the key silently on macOS but it can use the trusted binary to sign. Accepted as part of a compromised worker on a machine whose user runs the worker.
- The account home of a harness is readable by code the harness runs, so a malicious repository can take that login (15.2 T2).
- An agent with network access can send what it reads anywhere `curl` reaches (15.2 T1).
- Two organizations on one instance share its administrators and its master key (15.2 T5).

**Hardening, in the order they matter.**
- The change feed filters a change by its audience, not by the caller's sight: a change whose payload carries entity data is delivered to every member its audience names. Issue keys follow sight; the rest of a payload does not yet.
- Every call of a run is attributed to a roster agent the worker names, and the platform does not verify which agent of the run made it, nor that the call is one the run's toolset manifest offered.
- On native files, a repository's own harness settings are admitted (15.2 T2, as built): hooks and environment variables in that file run outside the permission prompt.
- A background command's exit resolves every open `command` wait with the same reference, so a worker that holds an attempt can wake another issue's wait.
- A worker's reported usage and limit windows are recorded as sent.
- Pairing-code confirmation does not count failed guesses, and the per-address sign-in limit is per replica and trusts a forwarded header from a private peer.
- Concurrent sign-in hashing is unbounded.

## 16. Repository layout and technology choices

Decisions: ADR-0003, ADR-0004, ADR-0005, ADR-0006, ADR-0022, ADR-0023, ADR-0024, ADR-0025. The stack itself (Rust for the platform and the worker, TypeScript for clients) is the owner's decision D8.

### 16.1 Monorepo layout

```text
gremlet/
  Cargo.toml                 workspace
  rust-toolchain.toml        pinned stable toolchain
  package.json  pnpm-workspace.yaml
  justfile                   every task CI runs, runnable locally
  crates/
    gremlet-core/            domain types, identifiers, errors, the permission model. No I/O.
    gremlet-ops/             the operation registry and every operation definition
    gremlet-db/              sqlx queries, migrations/, row-level security setup
    gremlet-store/           object storage, envelope encryption, chunking
    gremlet-proto/           worker protocol: generated prost types, framing
    gremlet-api/             axum routers: REST, SSE, auth, OAuth server, remote MCP, static web
    gremlet-gateway/         worker WebSocket endpoint, ingest, blob intake
    gremlet-orchestrator/    reconcilers: dispatch, placement, leases, timers, budgets, limits, scaler
    gremlet-integrations/    GitHub, web push
    gremlet-plugin/          Agent Plugins loading rules: validation, containment, expansion (section 21.4); pure, used by both planes
    gremlet-server/          the platform binary: configuration, role wiring
    gremlet-harness/         the adapter trait, shared stream and file-tailing code, the contract test suite
    gremlet-harness-claude-code/
    gremlet-harness-codex/
    gremlet-harness-omp/
    gremlet-worker/          the worker library: connection, spool, supervisor, runtimes, sync, local MCP
    gremlet-cli/             the gremlet binary: worker daemon, client, mcp-shim, git-credential
  proto/gremlet/worker/v1/   .proto sources, linted and checked for breaking changes with buf
  api/                       generated and committed: openapi.json, tools.json
  apps/
    web/                     the SPA and PWA; its components.json points at packages/ui
    desktop/                 the Tauri desktop app: loads the apps/web build; src-tauri/ is a workspace crate that links gremlet-worker (section 12.5)
  packages/
    api-client/  sync/  domain/
    tokens/                  design tokens, light and dark; generates the CSS variables and the React Native module
    ui/                      shadcn/ui components (src/components), Gremlet's compositions (src/gremlet), styles, components.json
    ui-native/               React Native components in the same style, P1
  deploy/
    compose/                 compose.yaml, .env.example, install.sh; builds the root Dockerfile
    docker/                  Dockerfiles: worker, workspace base image (the server's is the root Dockerfile)
    helm/                    P1
  Dockerfile  .dockerignore  the platform server image (INS-12), built by Compose and by container hosts
  railway.toml               the Railway deployment (docs/deploy/railway.md)
  docs/
    product-requirements.md  architecture.md  adr/  research/  deploy/
  spikes/                    throwaway M0 code, excluded from the workspace's default members
```

Dependency rules, enforced by `cargo-deny` bans and a small check in CI:

- `gremlet-core` depends on nothing in the workspace. `gremlet-ops` depends on `core`, `db`, `store`, and `integrations`, because operations such as the git broker call GitHub; `gremlet-integrations` depends on `core` only. The role crates (`api`, `gateway`, `orchestrator`) depend on `ops` and never on each other. `gremlet-server` depends on the role crates and on `ops`, because it builds the `Platform` (the database pool and the registry) that the roles share; it never reaches `db` directly.
- The worker side (`harness*`, `worker`, `cli`) depends on `core` and `proto` and never on `db`, `ops`, or any role crate. The worker binary must not link the database driver; this keeps it small (WRK-1, and the 100 MB idle memory target) and makes the plane boundary of section 2.1 a compile-time fact.
- Adapters depend only on `gremlet-harness`. A community adapter (AGT-14) is a crate that implements one trait and passes one test suite.
- The desktop app's Rust crate (`apps/desktop/src-tauri`) is on the worker side: it depends on `core`, `proto`, and `worker`, never on `db`, `ops`, or a role crate, so the app and `gremlet worker` run the same worker code and neither links the database driver. Its system dependencies (the platform webview) make it a separate CI job on a macOS runner rather than part of the default `cargo` build. The CLI's client commands are generated from the committed `api/tools.json`, not from `gremlet-ops`, for the same reason (section 12.5).

### 16.2 Technology choices

| Area | Choice | Why this, and not the alternative | ADR |
| - | - | - | - |
| Async runtime | Tokio | The ecosystem the other choices below are built on. | 0003 |
| HTTP framework | axum | Built on `tower` and `hyper`; first-class WebSocket and SSE; middleware is ordinary `tower` layers shared with the worker's client stack; maintained by the Tokio project. `actix-web` is as fast but has its own runtime model and middleware world; `poem` and `salvo` bundle OpenAPI but have far smaller communities. | 0003 |
| Database access | `sqlx` with hand-written SQL, compile-time checked, offline metadata committed | The schema uses partial unique indexes, `SKIP LOCKED`, row-level security, `xid8` snapshots, and advisory locks: the design *is* SQL. An ORM (`sea-orm`, `diesel`) would be bypassed for exactly the queries that matter. | 0004 |
| Migrations | `sqlx migrate`, reversible (`up` and `down`), embedded in the binary | INS-4 asks for automatic and reversible within one minor version: every migration has a tested `down`, and a release never drops a column the previous minor still reads (expand, then contract one minor later). | 0004 |
| Tenancy enforcement | Postgres row-level security | Defence in depth under the application's own checks (section 8.1). | 0004 |
| Jobs and queues | A `job` table with `FOR UPDATE SKIP LOCKED`, written in-house (a few hundred lines) | Keeps Postgres the only dependency; the semantics needed (dedupe keys, run-at, per-team serialisation) are specific. | 0002 |
| API schema | `schemars` JSON Schema from the operation types; OpenAPI 3.1 assembled by the registry | One schema source for REST and MCP (section 9.1). `utoipa` generates OpenAPI well but from its own schema model, which would make the MCP tool schemas a second source. | 0005 |
| MCP | `rmcp`, the official Rust SDK, for the remote server, the worker's local server, and the shim | Tracks the specification; one library on both sides. | 0005, 0015 |
| Worker protocol | Protocol Buffers with `prost`, over WebSocket (`tokio-tungstenite` on the worker, axum on the gateway) | Section 4.1. | 0006 |
| Public API encoding | JSON over HTTPS; SSE for streams | Section 11.5. | 0016, 0024 |
| Identifiers | UUIDv7 | Section 8.1. | 0024 |
| Object storage | The `object_store` crate: local filesystem and S3-compatible behind one interface | PRD section 10, portability. | 0025 |
| Cryptography | RustCrypto (`chacha20poly1305`, `hkdf`, `argon2`, `ed25519-dalek`); TLS with `rustls` | Pure Rust, no OpenSSL to cross-compile for six worker targets (WRK-1). | 0020 |
| Containers | `bollard` against the Docker Engine API | Works with Docker and Podman; no shelling out to a CLI. | 0021 |
| Kubernetes | `kube` | P1. | 0021 |
| Git | The `git` executable, driven by the worker | Worktrees, bundles, credential helpers, and partial clones are all first-class in the CLI and incomplete in every library. Every worker has git by definition. | 0012 |
| Observability | `tracing` with JSON logs; `metrics` with a Prometheus exporter; OpenTelemetry traces by configuration (INS-7, P1) | Structured from the first commit so that P1 is configuration, not a rewrite. | |
| Configuration | Environment variables and one TOML file, loaded and validated at startup into one typed struct (`figment`); the server refuses to start on an unknown or invalid key (INS-3) | |
| Web | React 19, Vite, TanStack Router and Query, Tailwind CSS v4, shadcn/ui components on Base UI primitives | shadcn/ui is the owner's decision (D40). Section 12.1. | 0022 |
| Web push | RFC 8291 encryption and RFC 8292 VAPID written in `gremlet-integrations` on `ring` (ECDH and ECDSA on P-256, AES-128-GCM) and `hkdf`, which the tree already has | Section 12.3. The `web-push` crate would bring OpenSSL. | 0022 |

Exact versions are pinned in `Cargo.lock` and `pnpm-lock.yaml` at M0 and updated by a scheduled dependency job; this document names libraries, not versions, so that it does not rot.

### 16.3 Build, CI, and release

- **Tasks** live in the `justfile`; CI calls the same recipes a developer does.
- **CI** (GitHub Actions), on every pull request: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo nextest` with a Postgres service container, `cargo deny` (licences compatible with MIT, advisories, the dependency rules above), `buf lint` and `buf breaking`, the generated-files check (`api/*.json` and sqlx offline metadata are up to date), `biome` for TypeScript lint and format, `tsc`, `vitest`, and a build of the web app. A second workflow runs the Playwright end-to-end suite against a real server and a real worker in host mode with a **stub harness** (a small program that speaks one adapter's protocol from a script), so the full path is tested without spending model tokens.
- **Harness contract tests** (AGT-14) run nightly and on demand against the real, pinned harness versions with real accounts held as CI secrets, because that is the only way to learn that a harness update changed behaviour (PRD section 12, risk 2).
- **Release**: tags build the server and worker for Linux (x64, arm64, musl) and macOS (Apple Silicon, Intel) with `cargo-dist`, multi-architecture container images with `docker buildx`, checksums and signatures with Sigstore `cosign`, and an SBOM. Windows worker builds join at P1 (WRK-1).
- **Capability map** (MCP-13, P1): one list of capabilities, each with a stable id, a section for people and a recipe through the toolset, the CLI, or the API. End-to-end tests name the capability ids they cover, and a CI check fails on a capability without a test or a test naming an unknown id. The agents' guide to the toolset is generated from the same list.
- **Versioning**: one version for the whole repository. The server, the worker, the API, the tool catalog, and the worker protocol are released together; compatibility across one minor is a tested promise (section 4.3), not a hope.

## 17. The M0 plan

M0's exit criteria (PRD section 9): this document and its ADRs approved; the monorepo with a Rust workspace and TypeScript clients; CI and a release pipeline; a design system; an OpenAPI skeleton; the adapter contract defined; and a spike that proves, on all three harnesses, driving and resuming a session, giving it a subagent roster and the toolset, and restoring a session on another machine.

M0 has two tracks that do not depend on each other. The spike goes first in priority because its results can change this document.

### 17.1 Track A: the harness spike

Throwaway code in `spikes/harness`: one small Rust binary per harness built on a first draft of the `HarnessAdapter` trait, a stub of the stdio MCP shim with two tools (`issue_comment`, `wait_timer`) that log their calls, and a script per test. No platform, no database. The research in `docs/research/harness-capabilities.md` already exercised most of these by hand on one Mac; the spike turns each into a repeatable test and adds the second machine.

| # | Test | Passes when |
| - | - | - |
| S1 | **Drive.** Start a session headless with a prompt that needs two tool calls; consume the event stream. | The adapter emits normalized `message`, `tool.call`, `tool.result`, `usage` events and a correct end reason, with text deltas where the harness has them. |
| S2 | **Resume.** End the process; start a new one; resume the same session with a question about the first turn. | The answer shows memory of the first turn. Run it again after killing the process mid-turn. |
| S3 | **Steer and interrupt.** Send a message while a long tool call runs; then interrupt another. | The steer is acknowledged inside the same turn and changes the outcome; the interrupt ends the step within two seconds and the session is resumable. |
| S4 | **Roster.** Give the session two subagents from the common roster schema (name, description, instructions, model, tools) without writing any user-level configuration; have the lead call each. | Each subagent runs with its own instructions and model; the adapter attributes every event to the lead or to the right subagent; the subagent's transcript is recovered in full from the stream or from the session files. |
| S5 | **Toolset.** Inject the stub MCP server for this session only; have the lead and a subagent call a tool. | The shim logs both calls; nothing in the member's own harness configuration changed (compare hashes before and after). |
| S6 | **Restore on another machine.** After S1 to S5 on machine A (macOS, host directory, path under the member's home), export the session bundle and a workspace checkpoint; import on machine B (Linux container, `/workspace`, another user and home); resume. | The lead recalls the earlier turns, a subagent can be called again, file edits apply at the new path, and the session keeps syncing. Then the reverse direction, B to A. Record everything that had to be rewritten. |
| S7 | **Account and limits.** Read the signed-in identity and the limit state without spending a turn; run with an API key instead of the subscription. | The adapter reports account presence and limits; the API-key run works with the same adapter. |
| S8 | **Permission prompt.** Run with a mode that prompts; answer one prompt allow and one deny from the test. | The harness proceeds and stops accordingly. |
| S9 | **oh-my-pi with an Anthropic and with a Google subscription login (D41).** The owner signs in to each themselves, on the owner's main account, in the account home the spike creates, after reading the warning of section 10.4. S1 to S7 are then repeated on oh-my-pi under each login. **Risk, accepted by the owner: the provider may restrict or ban that account, including the owner's use of it outside Gremlet.** | Sign-in completes inside an account home; identity and limit state are readable without reading the login; a session resumes after a move. The spike's code never reads, copies, prints, or logs the login: it starts oh-my-pi with the account home and nothing else. If a provider refuses or restricts the login, that is recorded as the result and the test stops there. |
| S12 | **A refused write (D61, risk R-W1 of section 7.7).** Per harness, in a Linux container with the tree mounted read-only and on macOS with the harness's sandbox set read-only for the tree: ask for a file edit, a build that writes into the tree, and a commit; repeat from a subagent; then tell the lead the scratch path. | No write lands in the tree; each refusal reaches the model as a tool error and never as a hanging prompt; the session continues; the lead then writes to the scratch path. The exact error per harness is recorded for the standing instructions. |
| S13 | **Write confinement without a container (D61, risk R-W2).** On macOS, each harness's own sandbox with only the scratch path and the harness home writable; a file-edit tool, a shell command, a build tool's child process, and a subagent try to write inside the tree and in the scratch path. In the Linux container, the same with a read-only bind plus an overlay, under rootless Docker and Podman. | Every write into the tree is refused on every path; scratch and the harness home stay writable; the harness runs normally. A harness that fails on macOS gets private reader copies there (section 7.7). |
| S14 | **Compaction (D69).** On the three pinned harnesses, with the existing spike homes, the cheapest model that completes, and the shortest prompts, usage reported: fill a session until the harness compacts, or trigger a compaction on demand where the harness offers one. | It answers, per harness: how a compaction is reported (an event, a log line, or nothing) and what it says about the context before and after; whether a compaction can be triggered on demand for a test; what survives it (the system prompt, the project's instruction files, the injected tools, the subagent definitions); and whether a threshold can be set and how. The answers decide per harness how AGT-22 and AGT-23 are met (the event, the check by hash and the redelivery, the threshold) and what the interface says where a harness reports nothing. **Run against a mock model endpoint (WP-48)**: Claude Code 2.1.286 reports `compact_boundary` with the sizes before and after and its summary as a synthetic user message, compacts on demand with `/compact` in stream-json mode, keeps the appended system prompt, loads `CLAUDE.md` again, loses the opening input, runs a `SessionStart` hook with matcher `compact` after manual and automatic compactions alike, and takes a threshold per run only through `CLAUDE_CODE_AUTO_COMPACT_WINDOW` (the settings key and the percentage override did not trigger one). oh-my-pi 19.2.1 reports `auto_compaction_end` and `manual_compaction_end` with the size before and the summary, compacts on demand over RPC (`compact`), keeps the appended system prompt and the context files, takes `compaction.thresholdTokens` from a per-run `--config` overlay (a control run without it did not compact), and takes a steer after a compaction into the next request. Codex 0.172.0 was read from its app-server schema only: a `contextCompaction` thread item without sizes, `thread/compact/start`, and `model_auto_compact_token_limit` in the thread's config. **With real models (layer B, the contract suite's `compaction` test, run on the Mac)**: Claude Code 2.1.286 on Haiku compacts on request after two long command outputs (`/compact` runs once the asking turn ends, 47,414 tokens to 1,214), its `SessionStart` hook restores the context, and the lead's next turn has the always text and the restore text. oh-my-pi 19.2.1 on `openai-codex/gpt-6-luna` compacts on request at the second long output (at the first it answered "Nothing to compact (session too small)"), keeps the system prompt, and takes the restore steer; three runs out of three passed. Codex is covered by the contract suite and the stub only and is not proven live on the cheapest model: gpt-6-luna refuses to quote its instructions and to write long output, and Codex passes the model only about 130 tokens of a long command output, so one prompt does not grow the session past a threshold above its opening context (about 18,600 tokens); `thread/compact/start` ended the running turn as interrupted, so Codex compacts only at its threshold, and with a threshold below its opening context it compacted before every request. |

S1 to S8 are run on Claude Code, Codex CLI, and oh-my-pi at the versions the research used; S9 on oh-my-pi only; S12 and S13, added for D61, on all three before M1 builds read access. S12 and S13 ran on 2026-12-01 and pass on all three harnesses, except the overlay under rootless Docker and Podman, which was not available ([spike-s12-s13.md](research/spike-s12-s13.md), section 7.7). The spike's output is a filled matrix (harness by test: pass, pass with a workaround, fail), the list of workarounds, the pinned versions, and a pull request that updates section 3, section 6, and the affected ADRs of this document. **S6 is the one that can invalidate the design**: if a harness cannot resume a moved session even with path rebasing, AGT-8 and WRK-12 for that harness fall back to "new session seeded from the transcript" which the owner accepted as a way to continue (D32). The spike's result then decides how often the interface has to say so, not whether a move is possible.

S6 needs a second machine and a signed-in account on it. That is a person's step: the owner pairs a Linux machine or container and signs the three harnesses in there.

S9 is the owner's decision D41. oh-my-pi's Anthropic and Google subscription logins are in scope since D28 and the research did not exercise them, so the spike does, on the owner's main account. The owner runs the sign-in in person; the spike never handles the credentials, and neither does anyone else. The risk is stated next to the test on purpose: S9 is the first unattended use of exactly the path the warning describes (section 3.11), and the owner accepted it knowingly.

### 17.2 Track B: the skeleton

Not throwaway. Everything here is the first commit of something M1 builds on.

| # | Deliverable | Done when |
| - | - | - |
| B1 | Repository layout of section 16.1: Cargo workspace with empty crates and the dependency rules; pnpm workspace; `justfile`; toolchain pins | `just check` passes locally and in CI. |
| B2 | CI of section 16.3 | A pull request runs format, lint, tests, deny, buf, the generated-files check, and the web build. |
| B3 | `gremlet-server` that starts, loads and validates configuration, connects to Postgres, runs migrations, serves `/healthz` and the embedded web app | `docker compose up` from `deploy/compose` shows the app's empty shell. |
| B4 | First migration: organizations, users, members, sessions, with row-level security and the cross-tenant test harness | The generated cross-tenant test passes for the first operations. |
| B5 | The operation registry with three real operations (`organization.get`, `issue.create`, `issue.list`), generating routes, `api/openapi.json`, `api/tools.json`, the audit row, and the change-feed row | The OpenAPI skeleton of the exit criteria exists and is produced by the mechanism that will produce the whole API. |
| B6 | Worker protocol v1 `.proto` files for the frames of section 4.4; `gremlet worker` that pairs with a code, authenticates with its key, connects, heartbeats, and reconnects | A worker paired from a laptop shows as online in the database and survives a server restart. |
| B7 | The `HarnessAdapter` trait and the contract test suite's skeleton in `gremlet-harness`, taken from the spike once it has passed | The adapter contract of the exit criteria is code with tests, not prose. |
| B8 | Web app shell: routing, the generated API client, sign-in, the sync package connected to an SSE endpoint that sends heartbeats, design tokens, and the design system started from shadcn/ui (initialized in the monorepo layout of section 16.1, the first components added to `packages/ui`, light and dark themes working) | Sign in, see an empty issue list that updates when an issue is created through the API. |
| B9 | Release pipeline: a tag builds server and worker binaries for the P0 targets, container images, checksums, and signatures | A `v0.0.1` tag produces installable artifacts. |
| B10 | Desktop shell skeleton (section 12.5, ADR-0032): `apps/desktop` with Tauri loading the `apps/web` build, the instance URL as configuration with bearer-token sign-in, the embedded `gremlet-worker` started from the Rust side and kept running in the tray, pairing from the app, and an unsigned macOS build from a CI job on a macOS runner | On a Mac, the app signs in to an instance, shows the same issue list as the browser, pairs the computer as a personal worker without typing a code, and the worker stays online after the window is closed. |

### 17.3 Order and sizing

```mermaid
flowchart LR
  S1[S1-S5 on one machine, three harnesses] --> S6[S6 second machine, both directions]
  S6 --> REV[Revise sections 3 and 6, ADRs 0008-0011]
  REV --> B7[B7 adapter trait and contract tests]
  B1[B1 layout] --> B2[B2 CI] --> B3[B3 server] --> B4[B4 tenancy] --> B5[B5 registry]
  B1 --> B6[B6 worker protocol and pairing]
  B5 --> B8[B8 web shell]
  B2 --> B9[B9 release]
  B6 --> B10[B10 desktop shell]
  B8 --> B10
```

Track A is about one week for one engineer or agent per harness, working in parallel, plus the second-machine tests. Track B is about two to three weeks and parallelizes along the arrows above. M0 ends with the owner's approval of the revised document.

### 17.4 What D61 adds to M1: large repositories in the first release

The workspace manager is M1 work, and D61 makes it larger. In build order, after B6 (the worker connection) and B7 (the adapter contract):

1. **W1. Workspace policy and the worktree mode with parking.** The policy tables, worktrees from the one mirror per repository, blobless fetch and sparse paths, limits and disk accounting, parking and restore, disk pressure as a blocked reason, and placement on workers that already hold the repository.
2. **W2. Checkpoints on a large tree.** Changed paths from git's index, the untracked cache, and the filesystem monitor; the adaptive interval; a synchronous parking checkpoint.
3. **W3. Clone in a container.** The workspace volume borrows from the mirror mounted read-only.
4. **W4. Shared and existing checkouts.** The lease at dispatch, park and clean on release, background commands holding the lease, and the refusal over a member's own uncommitted work.
5. **W5. Repository access and reader copies.** Access on team and agent; no push credential for readers; reader copies per pinned revision with their limit and queue; a read-only bind in containers, with the overlay under rootless Docker and Podman verified or left off; on macOS one OS sandbox around every harness, as S13 showed; and the private-copy fallback where neither confinement exists.
6. **W6. Fetching before a move.** Prefetch on the target from the move's preflight, and the cut-over when the target is current.
7. **W7. A large-repository fixture in CI.** A generated repository sized from the owner's answers, at least a million files and ten gigabytes of packed history. W1 to W6 are measured against it: time to a ready workspace, checkpoint cost, a lease hand-over, and a move.

```mermaid
flowchart LR
  S12[S12, S13 spike] --> W5
  B6[B6 worker connection] --> W1 --> W2
  W1 --> W3
  W1 --> W4 --> W5
  W2 --> W6
  W7[W7 fixture] --> W1
```

The author's estimate is that D61's P0 adds about six engineer-weeks to M1:

| Item | Estimate |
| - | - |
| S12 and S13 | Three to four days per harness, in parallel |
| W1 | Two weeks |
| W2 | Half a week |
| W3 | Half a week |
| W4 | One and a half weeks |
| W5 | One and a half weeks (two before S13 showed that one sandbox serves all three harnesses) |
| W6 | One week |
| W7 | Half a week |

With three to four agents working in parallel along the arrows, it is about two to three weeks of calendar time.

### 17.5 What D63 adds to M1: guards and recovery

The P0 rows of D63 are orchestrator and adapter work, after B5 (the registry) and B7 (the adapter contract), in this order (section 5.9):

1. **G1. `runnable` as one function.** The dispatcher, the assignment result, and the thread's status line use it (ISS-15).
2. **G2. Caps, backoff, and the attempt limit** (RUN-16).
3. **G3. Progress at the end of a run and the `no_progress` hold** (RUN-16).
4. **G4. `run.force_end`, `needs_recovery`, and releasing any hold** (RUN-17), tested against a worker that never returns and one that returns after the forced end.
5. **G5. Stuck causes along waits**, with one card per cause and member (TEAM-21).
6. **G6. `usage_state` and late usage reports** (AGT-19), tested by withholding a report and resuming a team held by its budget.
7. **G7. A contract test with input larger than the argument limit** on each adapter (AGT-1).

The author's estimate is about three engineer-weeks: three days each for G1 and G4, two days each for G2, G3, and G5, one day for G6, and one day per harness, in parallel, for G7.

## 18. PRD notes: conflicts, gaps, and readings

This section lists every place where the design could not simply implement the PRD's words as they stood in v1.0, in three classes. The owner decided the notes that carry a decision number on 2026-11-30; PRD v1.1 records those decisions as D28 to D39 and corrects the texts they contradicted (section 18.1). The "PRD text" column quotes v1.0, the wording each note was raised against. The notes without a decision number (N-5, N-6, N-14, N-15) needed no decision: they still describe a difference between the PRD's words and what the design does.

- **Conflict**: the research contradicts something the PRD states or assumes. Needs the owner.
- **Gap**: a harness cannot do what a requirement asks. The nearest thing it can do is given, and the design does that.
- **Reading**: the requirement is ambiguous or internally inconsistent, and the design chose an interpretation.

| # | Class | PRD text | What was found | What the design does | Decision |
| - | - | - | - | - | - |
| N-1 | Reading | WRK-2: "connect outbound to the platform over one TLS connection" | One connection for messages and bulk data would let a large upload delay a steer or an interrupt. | One WebSocket for all messages; additional outbound HTTPS requests to the same origin for bulk data, which share the connection under HTTP/2. No inbound ports in any case (section 4.1). PRD v1.1 words WRK-2 this way. | D35 |
| N-2 | **Conflict**, decided | Section 12: "Only the provider's official CLI and official login are used"; D11: every member uses their own subscriptions; D23 and M1: a development team on oh-my-pi, each person signing in their own accounts | oh-my-pi is a third-party client of every provider's subscription login. On an Anthropic subscription it identifies itself as Claude Code, which Anthropic prohibits and has enforced against; Google prohibits third-party use of its CLI logins; for ChatGPT plans it does not use OpenAI's program for open-source tools (section 3.11). | The owner allows every subscription login on oh-my-pi teams at the member's own risk. Gremlet disables none, shows a warning that names the risk per provider, and requires an explicit acknowledgement before the first use, recorded in the audit log (section 10.4). PRD v1.1 corrects the section 12 mitigation and AGT-4. | **D28** |
| N-3 | Gap | AGT-10: "continue on another harness or account of the same member" | A session belongs to one harness, and a team has one harness (D17). Whether a session resumes under another *account* of the same harness is unverified for all three (signed and encrypted reasoning). | Continue on another account of the same harness when the spike proves a session resumes there; otherwise the run waits for the reset, and the member can instead continue at once in a new session seeded from the transcript. "Another harness" is a new session, seeded from the transcript, on a different team: a reassignment, not a continuation (sections 6.6, 13.4). | D32. PRD v1.1 drops "another harness" from AGT-10: a team runs on one harness |
| N-4 | Reading | AGT-4 (P0): members sign in "from any client through a live terminal"; WRK-17 (P1): live terminal | P0 depends on a P1 capability. | A terminal restricted to the harness's login command ships in M1; the general workspace terminal stays P1 (section 10.4). PRD v1.1 says so in AGT-4 and WRK-17. D71 later moved the workspace terminal into M1 (section 7.8). | D36, D71 |
| N-5 | Gap | SEC-1: secrets "never returned to clients or models in plaintext" | A secret injected as an environment variable can be printed by the agent's own commands; no design prevents the model from then reading it. | Never returned by the API, scrubbed from stored transcripts, and brokered instead of injected wherever possible (git now, connections later) (section 10.5). | |
| N-6 | Reading | WEB-4 (P0): PWA with web push; INS-9: LAN-only setups documented | Web push needs a certificate the device trusts and outbound HTTPS from the server to the browser vendors' push services. | Push works on a public domain or with Tailscale certificates. A LAN-only install with a self-signed certificate has in-app notifications only; the install guide says so (section 12.3). | |
| N-7 | Reading | INS-11 (P1): "single-binary or single-container 'try it' mode with an embedded database" | A second SQL dialect would have to cover the queries the design depends on most. | The single-container option, with Postgres bundled in the image (ADR-0002). PRD v1.1 words INS-11 this way. | D37 |
| N-8 | Gap | Section 12, risk 3: "Workspaces are mounted at the same path on every worker" | Possible in containers. Not possible on personal computers without administrator rights, and contradicted by WRK-20 (work in the member's own checkout). The research shows it is also less necessary than assumed: all three harnesses resume a session in a different directory. | `/workspace` in every container; on host directories the harness's own relocation plus a notice to the model. Old paths remain in the history (section 6.7). | D32 |
| N-9 | Gap | GOV-10: "an agent acts freely inside its workspace" | Only Codex has an operating-system sandbox. oh-my-pi has none, and its own approvals never reach a subagent, so Gremlet's gate extension checks every call inside the harness's process; Claude Code's rules are checks inside the harness. On a host directory nothing confines the agent to the workspace. | The container is the boundary. Host-directory workspaces are restricted to a member's own computer, where the agent runs as that member; pairing states it (sections 3.8, 4.2, 7.2). | D34 |
| N-10 | Gap | RUN-10: "the complete session of every agent … the lead and each subagent … messages, reasoning summaries, tool calls with their inputs and results" | Codex stores and transmits the task a lead gives a subagent only encrypted. Reasoning on every harness is at most a summary; some providers return none. | Everything else is captured and attributed. The transcript shows the missing brief as missing; the lead is instructed to state delegations visibly (section 3.10, G-1, G-2). The owner accepted the Codex limit for M1 on the condition that the interface shows it plainly; PRD v1.1 says so in RUN-10. | D38 |
| N-11 | Gap | TEAM-3, AGT-18: each subagent has "the tools and connections it may use" | Per-subagent tool limits are complete on Claude Code, partial on Codex (tool groups only), and on oh-my-pi cover built-in tools but not MCP tools. | Gremlet's own tools are limited per subagent by Gremlet where the caller is identifiable; other limits are best effort per harness, and the roster editor shows what the team's harness will honour (G-3). The owner accepted the partial limits for M1 on the condition that the interface shows them plainly; PRD v1.1 says so in TEAM-3 and AGT-18. | D39 |
| N-12 | **Conflict**, decided | AGT-4: "Gremlet never extracts or relays subscription tokens"; D4 and WRK-18: autoscaled workers; WRK-12 and the M1 demo: move a team "with one action" from a laptop to the server | A subscription login can exist only where its member signed in. Anthropic's terms forbid a third party to "collect, store, or intermediate" credentials, which rules out storing even the official long-lived token; Codex requires one machine per login file. | Members sign in on each long-lived worker. A move checks first and asks the member to sign in on the target; "one action" holds once they have. Ephemeral workers use API keys (section 10.4). PRD v1.1 says so in AGT-4, WRK-12, WRK-18, TEAM-10, and the M1 exit criteria. | **D30** |
| N-13 | **Conflict**, decided | D11 and AGT-10: several subscriptions per member "with work routed by limits"; section 3.2: a paid hosted service later | Routing across several accounts of one provider to get past limits is what providers' terms restrict. Anthropic's consumer terms restrict "automated or non-human" access and assume "ordinary, individual usage". OpenAI states app-server sign-in "has never been permitted for commercial or hosted services". | Same-provider subscription routing is built and is off until the member turns it on per provider (section 13.4). Subscriptions are supported on Claude Code and Codex CLI with the provider's terms shown and the member's acknowledgement required, and API keys are recommended for heavy unattended use (section 10.4). PRD v1.1 says so in AGT-10 and the section 12 mitigation. Not a decision, and still true: a hosted service must assume API keys or provider programs, not members' consumer logins (section 3.11). | **D31, D33** |
| N-14 | Gap | AGT-9: "cost where the harness reports it"; AGT-10: "detect a subscription or rate limit" | Codex reports no cost. Claude Code's limit events exist only on subscriptions and were not verifiable; API keys have no windows; oh-my-pi has no limit event. | Estimated cost, labelled. Limit state from each harness's best source, with polling where there is no event (sections 3.9, 13). | |
| N-15 | Reading | MCP-3 (P0): remote MCP "signed in with OAuth or an API key"; API-3 (P1): API keys | A P0 requirement names a P1 capability. | OAuth and personal access tokens in M1; scoped service keys and spend caps remain P1 (section 9.4). | |
| N-16 | Reading | Section 7: the responsible member is "usually whoever assigned or last directed the issue" | "Last directed" would move an issue's session to another person's account on any comment. | Responsibility is set at creation and changes only by an explicit takeover or handover (section 10.3). PRD v1.1 corrects the definition. | **D29** |
| N-17 | Gap | M1 exit criteria: "A team is moved from a laptop to the server and continues its open issues with their sessions" | Depends on N-12 (sign-in on the server) and on restore across operating systems, which the research could not test. | The M0 spike's test S6 proves or disproves it per harness before M1 is planned (section 17.1). PRD v1.1 words the criterion accordingly: after the members have signed in on the server, and in a seeded session where a harness cannot resume a moved one. | D30, D32 |

Nothing in this list blocks starting M0.

### 18.1 Decisions the owner made on these notes (2026-11-30)

| Question as asked in v0.1 | Decision | PRD v1.1 | Implemented in |
| - | - | - | - |
| Q-1. Which accounts may an oh-my-pi team use? | Any subscription login oh-my-pi offers, at the signer's own risk (the member's own risk before D67), behind a warning that names the risk per provider and an explicit acknowledgement recorded in the audit log. Gremlet disables none, and still never extracts, stores, or relays subscription tokens. This differs from v0.1's recommendation (API keys by default, Anthropic and Google logins disabled). | D28; section 12 mitigation, AGT-4, M1 exit criteria | 3.10 (G-10), 3.11, 8.7, 10.4, ADR-0028 |
| Q-2. When another member comments on an issue, whose accounts pay? | The responsible member's; under D67 the worker's credential pays and usage is attributed to the responsible member. Responsibility changes only by an explicit takeover or handover. | D29, D67; the definition in section 7, AGT-17 | 10.3, ADR-0019 |
| Q-3. Subscription accounts on workers nobody signed in to | Members sign in on each long-lived worker; ephemeral workers use API keys; a move asks for a sign-in on the target first. | D30, superseded in part by D67 (a login belongs to a worker; ephemeral workers use the organization's keys); AGT-4, WRK-12, WRK-18, TEAM-10, M1 exit criteria | 6.6, 7.5, 10.4, ADR-0019 |
| Q-4. Routing between subscription accounts of one provider | Built, off by default, turned on by the member per provider. Under D67 there is no switch and the default holds (section 13.4). | D31, D67; AGT-10, section 12 mitigation | 13.4, ADR-0026 |
| Q-5. A new session seeded from the transcript as a way to continue | Acceptable, and the interface says when it was used. | D32; AGT-8, WRK-12, M1 exit criteria | 6.7, 13.4, 17.1 |
| Q-6. Unattended use of consumer subscriptions | Subscriptions are supported on Claude Code and Codex CLI; each provider's terms are shown, the member acknowledges them (under D67, whoever signs the worker in), and API keys are recommended for heavy unattended use. | D33, D67; section 12 mitigation, AGT-4 | 3.11, 10.4, ADR-0028 |
| Q-7. Three readings of the PRD | All three accepted: additional outbound HTTPS requests beside the worker's WebSocket; a sign-in-only terminal in M1, with the general terminal at P1; "try it" mode as one container with Postgres bundled. | D35, D36, D37; WRK-2, AGT-4, WRK-17, INS-11 | 4.1, 10.4, 2.4, ADR-0002, ADR-0006, ADR-0019 |
| Q-8. No confinement on a member's own computer | Accepted on personal workers and stated at pairing; containers everywhere else. | D34; WRK-6 | 3.8, 4.2, 7.2 |
| Q-9. Two harness limits in M1 | Both accepted, and both shown plainly in the interface: on Codex CLI the lead's brief to a subagent is not readable; per-subagent tool limits are partial on Codex CLI and oh-my-pi. | D38, D39; RUN-10, TEAM-3, AGT-18 | 3.10, 3.5, 11.6, ADR-0009 |

D28 is the one decision that went against the recommendation. What it accepts, and what this design cannot remove, is at the end of section 3.11.

Four further decisions of the same day did not answer a question:

- **D40**: the UI is built on shadcn/ui. It fits the design, which already used React and Tailwind over headless primitives. Sections 12.1, 12.4, 16.1, and ADR-0022.
- **D41**: the M0 spike tests oh-my-pi's Anthropic and Google subscription logins on the owner's main account, signed in by the owner, with the risk accepted. Section 17.1, test S9.
- **D42**: subscription logins through a client that is not the provider's official one are allowed by default, and an organization admin can forbid them. PRD requirement GOV-11; section 10.4, rule 8; ADR-0028.
- **D43**: shadcn/ui runs on Base UI primitives, with Radix recorded as the alternative; the owner left the choice to the architecture. Section 12.1 and ADR-0022.

Three PRD texts were also aligned with decisions already taken: AGT-8 (a migration never loses the issue's record or its work; a seeded session where a harness cannot resume, D32), AGT-10 (no "another harness"), and WRK-6 (containers required on every worker that is not a personal computer, D34).

## 19. Open questions for the owner

None remain. The owner decided all nine questions raised in v0.1 on 2026-11-30; section 18.1 lists each with its decision, its place in PRD v1.1, and the sections that implement it. New questions are recorded here as they appear, each with options and a recommendation. The M0 spike is the likeliest source: its results can change sections 3 and 6 (section 17.1).

## 20. Context: rules, skills, and memory

Requirements: CTX-1 to CTX-17, AGT-7, AGT-12, TEAM-3, TEAM-11, DRV-1, GOV-7, ORG-6, D44 to D52. Decisions: ADR-0029 (context compiled per run from addressed rules), ADR-0030 (repository instruction files and workspaces that are not checkouts), ADR-0031 (memory). Statements about a harness marked **(unverified)** were not exercised by the research; the M0 spike tests them as S10 and S11 (section 20.13), and section 3 (owned by the spike) is where the per-harness mechanics end up once they are proven.

This section replaces the instruction layers that sections 3.3 and 3.7 describe: an adapter no longer assembles instance, organization, project, member, and role text in a fixed order. It receives a compiled bundle and delivers it.

### 20.1 The model

A **rule** is a piece of text with three attributes (D44):

- **Owner**: `organization`, `project`, `team`, or `member`. It decides who may edit (CTX-2), and its place in the order organization, project, team, member decides precedence (CTX-6). There is no owner per subtree of the org chart (D59): rules a department shares come from its template, copied into each team at instantiation, or from its project.
- **Addressee**: a selector over five dimensions: `disciplines`, `teams`, `roles` (roster handles; `lead` is reserved for the lead), `labels` (an issue type is a label), and `paths` (globs relative to the repository root).
- **Load mode**: `always`, `index`, or `trigger`.

An instruction is a rule. A skill is a rule in index mode with attached files (CTX-15, P1). A memory entry is a rule owned by an organization, a project, or a team, in index mode (section 20.9). One store, one matcher, one compiler, and one view serve all three.

```mermaid
flowchart LR
  subgraph Sources
    O[Organization rules] --- PR[Project rules: platform or .gremlet/rules in git]
    PR --- T[Team rules and roster roles]
    T --- MB[Member rules]
    NF[Native files: AGENTS.md, CLAUDE.md]
    MEM[Memory: organization, project, team]
  end
  Sources --> C[Compiler: match selectors per agent, resolve keys and locks, budget]
  C --> B[Bundle per agent: always text, index, triggers, native-file disposition]
  B --> A[Adapter: native mechanism or toolset fallback per load mode]
  A --> H[Harness: lead and each subagent]
  C --> V[Effective-context view: applied and not applied, with reasons]
```

### 20.2 One file format everywhere

A rule is a Markdown file with YAML front matter. The same format is used in a repository (`.gremlet/rules/<key>.md`), on the platform, and in the materialized bundle, so one parser serves all of them and a rule can move between them unchanged. A team template's file carries its rules inline as JSON fields (the key, description, selector, load mode, and body) rather than as files (section 9.11).

```markdown
---
description: How errors are typed and propagated in the Rust crates   # one line; required for every rule, so an always rule moved to the index has its line
load: trigger                       # always | index | trigger
to:                                 # the addressee; a dimension that is left out matches everything
  disciplines: [engineering]
  roles: [developer, qa]
  labels: [bug]
  paths: ["crates/**/*.rs"]         # only with load: trigger
lock: false                         # organization and project owners only (CTX-7, P1)
enabled: true                       # false switches off a broader rule with the same key, in this owner's scope
---
Errors are `thiserror` enums per crate; `anyhow` only in binaries. ...
```

The key is the file name without `.md`. Unknown front-matter keys, a `paths` dimension without `load: trigger`, and a body over the size limit (section 20.4) are errors: the file is rejected, and the rejection appears in the effective-context view with the reason, never silently.

### 20.3 Where rules live, and the tables

**On the platform.** Each owner's rules, skills, and memory entries are files in that owner's Drive (skills from an installed plugin are the exception: they stay in the stored package, section 21.6) (section 8.8) under three reserved folders: `rules/<key>.md`, `skills/<key>/SKILL.md` with its files, and `memory/<key>.md`. Drive already gives versioning, retention, and browsing (DRV-1). The reserved folders are **not** part of the Drive directory of a workspace (Appendix A), and they change only through the context operations of section 20.10, which write the Drive version and the index row below in one transaction. An agent therefore cannot edit a rule by writing a file. The first compiler package landed before owner Drives existed, so a version keeps its body in its own row (at most 32 KiB, section 20.4). The Drives exist since WP-28, but moving context items into them is a later package; until it lands the reserved folders hold nothing, the Drive operations refuse to write into them, and the Drive file version column arrives with that move.

**In a repository.** A project with a repository keeps its addressed rules in `.gremlet/rules/*.md` (CTX-10, D46). Gremlet reads them from the default branch only: on a push to the default branch (webhook, section 14.4) and at the start of a run in that project, unless the replica read them within the last minute, the platform compares the default branch's head with the last synced commit and, if it moved, re-reads the folder through the git broker and records the result. Rules on an agent's working branch never apply, so a rule changes only by a merged pull request, and a merge needs a person (GOV-5). The project's own native instruction files are one more item of this source (section 20.8).

**As built (WP-23), repository rules** (migration `20261201560000`, `gremlet-ops`'s `repository_rules.rs`):
- **Reading.** The platform reads through the GitHub App with an installation token for the one repository that may only read its contents, not through a clone: the default branch GitHub names now (`repos/<repository>`), its head (`branches/<default>`), the entries of `.gremlet/rules` at that commit, and each `.md` file at that commit. Other files in the folder are ignored. A push webhook to the default branch reads again; a push to any other branch reads nothing. Before a run is sent to its worker, each GitHub repository of the run's project is read again when its head moved since the last sync, unless the same replica began a read of it in the last minute, by a push or a placement and whatever its outcome: a slow or failing GitHub holds up at most one placement a minute per repository on each replica. A repository GitHub cannot be asked about keeps the rules it had, and the run is not held up. A repository without a default branch, or whose default branch has no commit, keeps no rules: they are archived and the sync records why (`note`). A sync stores what it read only when no other sync read the head later and stored first (compared on the sync row under its lock, by when each read the head). A credential committed to a rule file comes back as the file holds it, as a checkout would show it.
- **Storing.** Each valid file is a project rule with `source = repository`, `project_repository_id`, and `path`; its versions carry `source_commit`. A changed file adds a version, a deleted file archives its rule, and a file that comes back restores it. The key is the file name without `.md`, in lower-case words joined by hyphens. The owner key of `context_item` includes the source and the repository, so a platform rule and a repository rule with one key are two rows. `repository_rule_sync` records the commit per repository and the rejected files with the reason (a bad name, a file over 40 KiB, not UTF-8, invalid front matter, more than 200 files); one sync of a commit wins and a second of the same commit writes nothing. Detaching a repository archives its rules.
- **Applying.** Within the project, a platform rule replaces the repository's rule with its key, and the effective context shows the repository rule as `replaced`. A file whose key is an active organization rule's is rejected and not stored, and the compiler drops a repository rule that would replace or switch off an organization rule (`organization_rule`, step 3 of section 20.4). `rule.archive` and `rule.rollback` refuse a repository rule: it changes only by its file on the default branch. A rule's attribution in the effective context carries `origin` (repository, path, commit), `rule.get` and `rule.list` return `path` and the version's `source_commit`, and `context.effective` lists each repository's synced commit with its rejected files under `repository_rules` (section 20.10). `project.settings.repository_rules: "off"` stops reading and drops the stored rules from compilation.

**Implicit rules.** `team.instructions` and `project.instructions` (section 8.4) are compiled as one always rule each, owned by the team or the project and addressed to everyone in it; `agent.instructions` is the role's own always rule, addressed to that role. They appear in the effective-context view like any other rule, with the source `roster`.

New tables (section 8 conventions: `org_id` and row-level security on every row):

| Table | Key columns | Notes |
| - | - | - |
| `discipline` | `slug`, `name`, `description`, `archived_at`; unique (`org_id`, `slug`) | The organization's vocabulary, seeded with engineering, management, qa, writing, research, design, operations (CTX-3). |
| `team`, `agent` (added columns) | `team.disciplines text[]` (not empty); `agent.disciplines text[]` (null means the team's) | Discipline tags (CTX-3). |
| `context_item` | `kind` (`rule`, `memory`; `skill` at P1), `owner_type` (`organization`, `project`, `team`, `member`), the owner as one of `project_id`, `team_id`, `member_id` (none for the organization) with a foreign key each, `key`, `source` (`platform`; `repository`, `native_file`, and `plugin` as their packages arrive), `current_version`, `archived_at`; unique (`org_id`, `owner_type`, owner, `kind`, `key`), archived rows included, so writing an archived key restores it. `drive_file_id` or (`project_repository_id`, `path`) or `plugin_installation_id`, and `locked` (P1), arrive with their sources | One row per rule, skill, or memory entry. The compiler's candidate query reads only this table and the current versions. Implicit `roster` rules (above) are made by the compiler from the instructions and are not stored. |
| `context_item_version` | `item_id`, `version`, `description` (one line, 1 to 200 characters), `selector` (jsonb, the `to` block), `load_mode`, `enabled`, `body` (at most 32 KiB, until it moves to the owner's Drive), `restored_from_version`, `author_member_id`, `created_at`; later `files` (skills: path to blob), `drive_file_version_id` or `source_commit` or `plugin_installation_version_id`, the team and run author columns, and `approval_id` | Immutable. Rollback writes a new version with an old version's content (CTX-14). |
| `repository_rule_sync` | `project_repository_id`, `commit`, `synced_at`, `rejected` (jsonb: file, reason) | The default-branch commit the project's repository rules come from. |
| `context_bundle` | `hash` (primary key together with `org_id`), `team_id`, `content` (jsonb: per agent the always text, index, triggers, item texts, and the manifest of rule versions), `size_bytes`, `created_at` | The compiled bundle, content-addressed: the hash is SHA-256 over the bundle's serialized form, so identical inputs give the same hash. `run_attempt.context_bundle_hash` records which bundle an attempt ran with; the run assignment sets it through one call, `gremlet_ops::context::context_for_attempt`. |
| `session_context_delivery` | `session_id`, `item_version_id`, `session_agent_id`, `run_id`, `via` (`native`, `steer`, `opening_input`, `next_prompt`), `delivered_at` | Which trigger rules a session has already received, so a trigger fires once per rule version per session and is not repeated on the next run. |

`project.settings` gains `native_instructions` (section 20.8) and `repository_rules` (`on` by default, `off` for a repository the project does not trust, section 20.12).

### 20.4 Selector matching and precedence

The compiler evaluates each candidate rule against one **agent in one run**: the lead, or one roster entry. An agent's facts are its team, its handle (`lead` for the lead), its discipline tags (its own, else its team's), and the issue's labels and project, which is always the team's own project (D58), so a team's compiled context no longer varies with the issue.

1. **Candidates.** The current versions of the items owned by the organization, the team's project (platform rules, or the repository rules at the synced commit), the team, and the run's responsible member (CTX-2); the implicit rules; memory entries (section 20.9).
2. **Match.** `disciplines` intersects the agent's tags; `teams` contains the team; `roles` contains the handle; `labels` intersects the issue's labels. A dimension that is absent matches. `paths` is not evaluated at compile time: a matching rule with paths becomes a **path trigger** carried in the bundle.
3. **Resolve keys, broadest owner first.** For each key the organization's rule comes first, then the project's, the team's, and the member's. A narrower rule with the same key replaces the broader one for this agent; one with `enabled: false` switches it off. A project's rule from its repository (section 20.3) is the exception: it never replaces or switches off an organization rule with its key. Whoever can push to the default branch is outside Gremlet's access model, so they do not overrule what an owner set. The sync records such a file as rejected with that reason; the compiler also drops it, as `organization_rule` with the organization named, for an organization rule written after the sync. Within the project's own rules, a platform rule replaces the repository's rule with its key. If the broader rule is locked (CTX-7, P1), the narrower one is dropped instead and the view names the lock. Keys are per kind, so a memory entry never replaces a rule.
4. **Budget.** Always text has a limit per agent (default 16 KB after Gremlet's own standing instructions), an index line is at most 200 characters (a longer description, which a plugin skill may have, is shortened with a marker in the index block only, section 21.6), and a rule body at most 32 KB. When the always rules of an agent exceed the limit, the compiler demotes the narrowest owner's largest unlocked always rules to index until it fits and says so in the view; it never truncates text.
5. **Order.** The always text is Gremlet's standing instructions (toolset, outcomes, untrusted content), then the rules by owner from broadest to narrowest, each under a heading that names its owner, source, and key. Narrower text comes later, so where two rules pull in different directions the narrower one is read last.

The same function, run in explain mode, produces the effective-context view (section 20.11). There is no second implementation that could disagree with what a run receives.

### 20.5 Compilation per run and per subagent

The orchestrator compiles when it builds `Assign` for an attempt (section 5): one bundle per attempt, covering the lead and every roster entry, because the lead may call any of them. The bundle is stored once by hash, recorded on the attempt, and travels to the worker inside `Assign` as `ContextBundle`: its hash and its JSON byte for byte as hashed. The worker refuses an assignment whose bundle does not match its hash, gives each agent its delivered text (section 20.6), and answers `rule_read` from the bundle it holds for the attempt. A worker accepts platform frames of up to 16 MiB, far above a bundle's size today; the bulk channel (section 4.1) is for when bundles outgrow that. Native rendering writes the bundle into the run's meta directory, outside the workspace:

```text
<meta>/context/
  manifest.json             per agent: ordered entries {key, owner, version, mode, delivery}; native-file disposition
  lead/always.md            the compiled always text
  lead/index.json           [{key, description, owner}]
  lead/items/<key>.md       full text of index and trigger rules, for the toolset and for native rendering
  lead/triggers.json        label triggers to deliver now; path triggers {key, globs}
  agents/<handle>/...       the same for each roster entry
  native/                   what the adapter renders for its harness: plugin or extension directories, role files
```

- **A change takes effect at the next run.** The harness process is started per run (section 3.2) and the system text is not frozen across resumes (section 3.7), so a rule edited while an issue waits is in force when the issue's next run starts. A run that is already working keeps the bundle it started with; the view says when a newer bundle is waiting.
- **Stable text where nothing changed.** Identical inputs compile to the identical bundle hash and byte-identical always text, which keeps the harness's prompt cache warm across runs.
- **Label triggers** that match at compile time are delivered once per session in the run's opening input (the trigger message the run starts with), under a heading that names the rule, and recorded in `session_context_delivery`. A label added while the issue waits makes its trigger fire at the next run.
- **Subagents get their own context.** Each roster entry's always text goes into its native definition (section 3.5): the `prompt` of a Claude Code subagent, the `developer_instructions` of a Codex role file, the body of an oh-my-pi agent file. Text that every subagent shares is not duplicated where the harness has a common channel (Claude Code's `--append-subagent-system-prompt-file`). A subagent's index and triggers are its own as well; where the harness cannot carry them natively, section 20.6 gives the fallback.

### 20.6 Delivery per harness and load mode

The adapter turns the bundle into what its harness understands. Two fallbacks work on every harness, because every harness gets the Gremlet toolset (sections 3.7, 9.3):

- **Index fallback.** The always text ends with an index block, one line per index rule ("`rust-errors`: how errors are typed and propagated in the Rust crates"), and the toolset's `rule_read(key)` returns the full text. The worker answers `rule_read` from the bundle on disk, so it costs no round trip to the platform.
- **Path-trigger fallbacks.** (a) A *conditional index line* in the always text of each agent with path triggers: "Before you read or change files matching `crates/**/*.rs`, load rule `rust-errors`." It depends on the model following it. (b) A *watcher*: the worker already reads every tool event (section 11.1); when a file tool of the lead touches a path that matches a path trigger and the rule has not been delivered in this session, the worker delivers the rule text as a steer (section 3.6), once. It arrives at the next step boundary, so the step that touched the file ran without it, and paths touched through shell commands are not seen. That makes (b) useless on Codex CLI, which reads and often writes files through its shell: no file tool names the path, and the spike's watcher case failed there (section 20.13).

| Load mode | Claude Code | Codex CLI | oh-my-pi | ACP harness (generic adapter, P1) |
| - | - | - | - | - |
| **Always**, lead | `--append-system-prompt-file` (section 3.7) | `developerInstructions` (section 3.7) | `--append-system-prompt` (section 3.7) | See section 20.7 |
| **Always**, each subagent | The subagent's `prompt`; shared text in `--append-subagent-system-prompt-file` | `developer_instructions` in the role file | The agent file's body | ACP has no roster (section 3) |
| **Index** | Native: each index rule as a skill in a per-run plugin directory (`--plugin-dir` with `skills/<key>/SKILL.md`), so the model sees the description and loads the body itself **(unverified** with an isolated config root and `-p`). Fallback: toolset. | Native skills exist (`SKILL.md`), but discovery is from user and repository locations; no per-thread skill directory was verified, and the account home is shared by every run of that account on the worker, so it must not hold a team's skills. Fallback: toolset **(native path unverified)**. | Native: rules with a `description` are listed in the system text and read through `rule://` URLs; delivered from the run's `-e` extension directory. Stream rules load from that directory (spike S10); rules listed by `description` are **unverified**. Fallback: toolset. | Toolset |
| **Trigger on labels** | Opening input of the run | Opening input | Opening input | Opening input |
| **Trigger on paths** (P1) | Native, *after*: a `PreToolUse` hook in a per-run settings file (`--settings`), matching the file tools and `Bash`, whose command (`gremlet context-hook`) matches the tool's paths against the bundle and returns the rule as additional context. Verified on reads, writes, and a shell `cat`; the rule arrives with the touching call's result. `.claude/rules` files with `paths` are not used: they would have to be written into the workspace. Fallback: (a) and (b). | Native, *after*, lead only: a session-layer `PreToolUse` hook on `Bash` and `apply_patch` that scans the words of the command against the bundle and returns the rule as additional context. Verified on reads and writes, which Codex does through its shell. The hook does not fire inside a spawned subagent, so a subagent gets (a). Fallback: (a); (b) does not work on Codex. | Native, *before*: time-travelling stream rules from the `-e` extension directory, one with a `tool:read(glob)`, `tool:edit(glob)`, and `tool:write(glob)` scope and one with a `tool:bash` scope. On a match oh-my-pi drops the touching call and its result and gives the model the rule in their place, so the model repeats the call with the rule in view. Verified, shell included. Not available when native files are hidden: `--no-rules` also drops the `-e` rules (read in the source, not run), so the adapter then uses (b). Fallback: (a) and (b). | Fallback (a); (b) is delivered with the next prompt, because ACP has no steer (section 20.7) |
| **Native files hidden in a checkout** (P1) | For the session: `--setting-sources` without `project` (the adapter passes an empty list) and `claudeMdExcludes: ["**"]` in the per-run settings file, each verified to hide `CLAUDE.md`, `.claude/rules`, and ancestor files on its own. Per subagent: `omitClaudeMd`, verified; it drops `AGENTS.md` too | For the session: `project_doc_max_bytes = 0`, verified. Per subagent: the same key in the role file is **unverified** (the model never spawned the subagent in S11.4). Codex copies the lead's history into a spawned subagent, so the lead's always text reaches the subagent too | For the session: `--no-context-files` and `--no-rules`, verified; `--no-rules` is required because oh-my-pi reads other tools' rule files (`.cursor/rules`, `.github/copilot-instructions.md`). No per-subagent switch | No switch: the workspace is not a checkout (section 20.8) |

Where the delivery of a rule is the fallback, the effective-context view says so on that rule, and the team page says once which load modes the team's harness delivers natively (CTX-17), driven by the adapter's declared capabilities (section 3.4) so that it changes by itself when the spike or a harness upgrade changes them. The capability flags this section adds to section 3.4 are `context_index_native`, `context_path_trigger` (`native_before`, `native_after`, `steer`, `next_prompt`), and `native_files_hide` (`session`, `per_subagent`, `none`). The spike's values (section 20.13): `context_path_trigger` is `native_after` for Claude Code and Codex CLI and `native_before` for oh-my-pi, which drops to `steer` when native files are hidden; `native_files_hide` is `per_subagent` for Claude Code and `session` for Codex CLI and oh-my-pi.

**After a compaction (D69).** The run's context names, for the lead, a restore text and the bundle's hash. The restore text says the conversation was compacted and points the lead to the issue's plan document and the team's memory, then repeats the trigger rules the run opened with, which a compaction may have summarized away; Gremlet's standing instructions already tell every agent to keep the state of its work there. When the harness reports a compaction the adapter emits `compaction`, checks whether the always text is still in force, delivers the restore text, together with the always text when it is not or cannot be confirmed, and emits `context.restored` with the hash and how it delivered it. The capability `compaction` in section 3.4 says, per harness, whether compactions are reported, whether one can be asked for, whether a team's threshold applies, and whether the always text is kept.

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Reported as | `compact_boundary` (sizes before and after), the summary from the synthetic user message | `contextCompaction` item; the size before is the lead's last request | `auto_compaction_end`, `manual_compaction_end` (size before, summary) |
| On demand | `/compact` as a user message, which runs after the turn that asked for it; the run goes on through the compaction and through a steer sent after it | Not offered: `thread/compact/start` ends the running turn as interrupted (S14) | RPC `compact`; refused as "Nothing to compact" while the session is smaller than what oh-my-pi keeps verbatim |
| Always text after it | Kept (S14) | **Unverified**, so delivered again | Kept (S14) |
| Restore delivered by | A `SessionStart` hook with matcher `compact` in the per-run settings file, which prints the restore text as additional context | A steer into the running turn | A steer from the session's reader |
| Team threshold | `CLAUDE_CODE_AUTO_COMPACT_WINDOW` in the run's environment | `model_auto_compact_token_limit` in the thread's config | `compaction.thresholdTokens` in the per-run overlay |

A team sets its threshold as `settings.compaction.threshold_tokens`, from 30,000 to 10,000,000 tokens, or null for the harness's own. The floor stays above every harness's own fixed context: Codex starts a session at about 18,600 tokens, and a threshold below that made it compact before every request (seven compactions in fifteen requests at 10,000, with no progress). A team whose harness offers no threshold is refused one, and the assignment carries it to the worker as `TeamSnapshot.compaction_threshold_tokens`.

### 20.7 ACP harnesses (D52)

The ACP adapter itself, its mapping onto the adapter contract, and its gaps are the spike's work in section 3 and `docs/research/harness-acp.md`. What it means for context, from the ACP specification as published on 2026-11-30 **(unverified** against a running agent):

- **Always.** Standard ACP has no system-prompt field: `session/new` takes `cwd`, `mcpServers`, and `additionalDirectories`, and `session/prompt` takes user content blocks. A request for comments proposes a `systemPrompt` field with an append mode. The adapter uses it when the agent advertises it; otherwise it sends the always text as a leading content block of the first prompt of each run, marked as Gremlet's instructions. That is user-message text, not system text: it carries less weight with the model and can be compacted away in a long session, which is why the adapter re-sends it at the start of every run.
- **Index.** Through the toolset: ACP passes MCP servers in `session/new`, so the Gremlet toolset and `rule_read` are available to every ACP agent that accepts a stdio MCP server.
- **Trigger on labels.** In the run's first prompt, like every harness.
- **Trigger on paths.** Fallback (a). For (b) the worker sees file locations in `tool_call` updates and, when it offers the client file-system methods, every read and write the agent makes through them; but ACP has no way to add a message inside a running turn, so the rule is delivered with the next prompt, after the turn.
- **Per-subagent context.** ACP has no roster, so a team on an ACP harness has a lead only, and all its rules compile for the lead.
- **Native files.** No switch exists; a team outside the addressee gets no checkout (section 20.8), which needs no harness support.

### 20.8 Repository instruction files: admitted or kept out

Each project with a repository has one implicit rule with the source `native_file`: the files its harnesses read by themselves (`AGENTS.md`, `CLAUDE.md`, and what section 3.7 lists for each harness). Its addressee is `project.settings.native_instructions.to`, by default `{disciplines: [engineering]}` (CTX-9, D46).

**The workspace decides first.** When a team takes an issue in such a project, its workspace kind follows from that addressee:

| The team's disciplines | Workspace | Native files |
| - | - | - |
| Match the addressee | A checkout (section 7) | **Admitted**: the harness reads them through its own discovery, including nested files on demand. The view lists the rule as delivered natively. Where a harness does not give them to its subagents (oh-my-pi's task subagents drop `AGENTS.md`), the compiler adds the root file's text to the always text of those subagents that the addressee matches. |
| Do not match | **Not a checkout**: a plain directory with the Drive directory and the run's meta directory (section 7.2, 7.3) | **Absent**: there is no repository on disk for any harness to discover, so nothing depends on a harness switch. |

A team without a checkout reads code through four worker-local tools, answered from a bare mirror of the repository that the worker keeps outside every workspace: `repo_tree(ref, path)`, `repo_read(ref, path, lines)`, `repo_search(ref, query, path_glob)`, and `repo_log(ref, path)`. They are read-only, default to the default branch, and return content with the repository as its provenance (section 9.5, rule 6). `repo_read` will return `AGENTS.md` if asked: the file is not secret, it is only not *instructions* for this team. The management team of the M1 demo works this way.

**Inside a checkout, per agent (P1).** Two cases need a harness switch: a team that needs a checkout but is outside the addressee (a writing team editing documents as code, NCW-9, when the project does not address the native files to writing), and one subagent outside the addressee in a team that is inside it. The adapter then starts the harness with the switch of section 20.6. A team whose harness has no verified switch cannot be given a checkout in that project, and the team settings say why; for a single subagent on such a harness (Codex CLI today), the roster editor shows that the subagent will see the native files. Test S11 decides which harness has which switch.

A project can also address the native files to nobody (`native_instructions: off`): then every team that works in a checkout needs the switch, and the project setting is refused for teams on harnesses without one.

**As built (WP-23).**

- **Setting.** `native_instructions.set` takes the mode `default`, `to` (with a selector of disciplines, teams, or roles), or `off`, and stores it in `project.settings.native_instructions`.
- **The implicit rule.** For a project with at least one repository, the compiler adds one implicit rule: key `native-instructions`, source `native_file`, owned by the project. It carries no text. Each agent's bundle records whether the rule reaches it (`native_files`). From that the worker admits the files, hides them from the roster entries outside the addressee, or hides them for the whole session.
- **Teams without discipline tags.** Under the default addressee (engineering), a team without discipline tags counts as inside, and the rule's line in the effective-context view says so. An addressee the project sets is applied strictly.
- **Never silently without a checkout.** A team outside the addressee works in a workspace without the project's repositories. The effective-context view (`without_checkout`) and the run's `run.started` event (`without_checkout`) state why, so a team never loses its checkout silently.
- **Not built yet:**
  - adding the root file's text for oh-my-pi's task subagents;
  - refusing `off` or a per-subagent hide on a harness without the switch. All three adapters hide for a whole session; only Claude Code hides per subagent, so on the others a roster entry outside the addressee still sees the files when the lead is inside.

### 20.9 Memory (D48)

Memory is rules with `kind = memory`, owned by a team (P0), a project, or the organization (P1). There is no owner type below the team: no table, folder, or tool can hold a subagent's memory, so "no subagent memory" holds in storage and not only in the instructions.

- **Loaded by index.** A memory entry has a key, a one-line description, and a body. The compiler puts the descriptions of the entries addressed to the lead into its index block, under their own heading ("Team memory", "Project memory"), and never their bodies. The lead reads a body when it needs it.
- **Addressed to the lead.** A memory entry's default selector is `{roles: [lead]}` within its owner's scope: team memory reaches that team's lead, project memory the leads of the project's teams. A subagent learns from memory what the lead puts in its brief (D48).
- **Written by the team without approval** (CTX-12). Lead-only toolset tools: `memory_list(scope)`, `memory_read(key)`, `memory_write(key, description, body)` (creates the entry or a new version), and `memory_delete(key)` (archives it; the versions stay and a person can restore them). A write goes through the operation registry like any other call: audited, attributed to the run, rate-limited per run (section 9.5, rule 5), and limited to 200 entries of 8 KB per team. Entries written during a run are visible to `memory_list` at once; the index in the always text catches up at the next run.
- **Lead only, as far as the harness tells.** The worker refuses the memory tools to a call it can attribute to a subagent (section 9.3). Where a harness does not identify the calling subagent, the call acts for the team; it still writes team memory, because nothing else exists.
- **People** read, edit, delete, and restore entries on the team page (and project and organization pages at P1). An edit is a new version; when a person and a run write the same entry, both versions are kept and the later one is current.
- **Only people can pin.** An entry written by an agent is index-only. A person can switch an entry to always, which is how something a team learned becomes standing context. An agent's write cannot do this, so a hostile text an agent once read cannot make itself permanent system text (section 20.12).
- **Harness memory is switched off.** Claude Code's auto memory (the `memory/` directory section 6.1 keeps in the session bundle) and Codex's memories feature (`[features] memories = false`) are turned off by the adapter where the switch exists (Claude Code: `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, present in 2.1.286), so the team's memory lives in one place, on the platform, and moves with the team.
- **Project and organization memory** (P1) are written by people, and by a team only when it holds the capability `memory.project` or `memory.organization` (section 9.2).

**As built (WP-23).**

- **Operations.** `memory.list`, `memory.get`, `memory.write`, and `memory.delete` are served on every surface, the injected toolset included. The toolset names each tool after its operation, so the lead's tools are `memory_list`, `memory_get`, `memory_write`, and `memory_delete`, and the lead reads a body with `memory_get` (there is no separate `memory_read`). `memory.restore` is for people only: it writes a version with an earlier version's content, pin included, and brings a deleted entry back. A team's call needs no `team_id` and reaches only its own team's memory.
- **Lead only.** The platform refuses every memory tool, reads included, to a subagent the worker attributes the call to, unless the roster grants that subagent the tool. A write counts against the run's and the team's write limits like any other writing call.
- **Compiled.** An entry is stored with the selector `{roles: [lead]}`. The lead's delivered text lists memory entries under their own heading ("Team memory"; "Project memory" and "Organization memory" once those exist), after the rules index, and names `memory_get`. Memory bodies are not in the bundle: the lead reads them from the platform, so an entry written during the run is current.
- **Who wrote it.** A version a team writes records its run (`author_run_id`) and the run's responsible member. A person's version records only the person.
- **Pinning.** Only a person can set `pinned` on `memory.write`; the operation refuses it from a team. A team's write always stores the entry index-only, so it also unpins an entry a person had pinned. A person's edit that leaves out `pinned` keeps the entry's current pin.
- **Limits.** A body is at most 8 KiB, and a team keeps at most 200 entries. The count is taken under a lock on the team's row. A deleted entry does not count, so writing a deleted key again or restoring it needs room.
- **Not built yet.** Project and organization memory, and the `scope` argument of `memory_list` (P1). Switching off the harnesses' own memory belongs to the adapters.

### 20.10 Changes, approvals, and versions (D49, D50)

Operations in the registry (section 9.1): `rule.list`, `rule.get`, `rule.upsert`, `rule.archive`, `rule.rollback`, `rule.lock` (P1), `skill.*` (P1), `memory.*`, `discipline.*`, `native_instructions.set`, `context.effective`, and `run.context`. Authorization follows the owner (CTX-2). For a team principal:

- **Rules and skills: approval, always.** `rule.upsert`, `rule.archive`, and `rule.rollback` called by a team are `Guarded(context_change)`, and that gate cannot be switched off for team principals: a rule is part of what an agent is told, and changing it widens what agents do (D49). The tool `rule_propose` is `rule.upsert` under a team principal: it returns `approval_required`, the person sees the exact new text and selector next to the current version, and approval writes the version unchanged (section 9.5, rule 1).
- **Repository rules: a pull request.** A team changes `.gremlet/rules/` like any file, on its branch; the change applies only once a person merges it into the default branch (section 20.3, GOV-5).
- **Memory: no approval** (CTX-12).

Every change writes a new `context_item_version` and, for platform rules, a new Drive file version, in the same transaction as the audit row. Rollback writes a new version with an earlier content; nothing is rewritten. A run's `context_bundle_hash` with the versions in its manifest makes every run's context reproducible after the fact. Team templates (ORG-2) carry the rules the team owns, and not its memory.

**As built (WP-23).**

- **Proposals.** `rule.upsert`, `rule.archive`, and `rule.rollback` are on every surface, the injected toolset included. A team holds them through its `issues` group, as the tools `rule_upsert`, `rule_archive`, and `rule_rollback`. The toolset names each tool after its operation, so there is no separate `rule_propose`: a team's `rule_upsert` is the proposal.
- **The gate.** A team's call always falls under the gate `context_change`. `gate_policy.set` refuses to set it, so no setting turns it off. The call returns `approval_required`, and the issue's responsible member decides it like any stored call (section 9.12). Approved, the stored call runs exactly as proposed, as the team, bounded by the person who approved it.
- **Who may propose what.** A team may propose what its run's responsible member may edit (CTX-2), and the approver must be allowed to edit the same owner when the call runs. A team never proposes a member's own rules. Only the lead proposes, unless the roster grants a subagent the tool.
- **The diff.** The approval stores `base`: `{rule_id, version}`, the rule and the version the proposal would change, read when the call was stored. It is null for a new rule. The card reads that version with `rule.get` and shows the stored call as a diff against it.
- **Migration 20261201260000.** It adds `context_change` to whatever the approval gate constraint allows when the migration runs, and adds `approval.base`.

### 20.11 The effective-context operation (D51)

`context.effective` is the compiler run in explain mode. It is an operation like any other (section 9.1), so the interface, the API, the remote MCP server, and a team holding `teams.manage` all read the same answer.

- **Input:** a team; optionally one agent (`lead` or a handle), an issue or a set of labels (default: none, so label-addressed rules show as not matching), a set of paths to test path triggers against, and a harness (default: the team's).
- **Output, for each agent:** the rules that apply, in delivery order, each with its key, kind, owner, source (Drive path and version, or repository path and commit, or `roster`, or `native_file`), selector, load mode, size, whether it is locked, replaced a broader rule, or was demoted from always to the index over budget (it still applies, as an index line), and its delivery on this harness (`native` with the mechanism, `toolset`, `conditional_index`, `steer`, `next_prompt`); the native-file disposition and the workspace kind; the totals against the budget.
- **And the rules that do not apply, with the reason:** `discipline` (with the agent's tags and the rule's), `team`, `role`, `label`, `replaced` (by which key at which owner), `switched_off`, `disabled` (the rule itself switches a broader one off), `blocked_by_lock`, `invalid_selector` (a stored selector that cannot be evaluated, with the error), `too_large` (a body over 32 KiB, such as long roster instructions; never truncated), `organization_rule` (a rule from the repository with an organization rule's key, which it does not replace or switch off), and `path_pending` (a path trigger that the given paths do not match; it shows its globs).
- **And each repository's rule files that were not read:** under `repository_rules`, per repository the default branch and the commit the rules come from (or, when there was nothing to read, why), when they were read, and each rejected file with the error (a name that is not a key, a file over 40 KiB or not UTF-8, invalid front matter, more than 200 files, or an organization rule's key). A rejected file is not a rule, so it is listed here rather than among the rules that do not apply.

`run.context(run)` returns the bundle an attempt actually used, with the trigger rules that were delivered during it and how (`session_context_delivery`). The team page shows the effective context of the lead and of each roster entry; the roster editor shows it for the subagent being edited, so a change to tags or roles shows its effect before it is saved.

### 20.12 Threats

This extends section 15 with what is new here.

- **A rule file in a repository is untrusted content** (T1, T2). Whoever can get a file into the default branch can instruct every team the file addresses. Mitigations: rules are read from the default branch only, so they enter by a merge, which needs a person (section 20.3); a repository rule is owned by its project and can address only work in that project, so it can never claim organization ownership or bind another project's teams; the front matter is validated and the body capped (section 20.4); every rule appears in the always text under a heading that names its source, and Gremlet's standing instructions, which come first, say that no rule can change approvals, permissions, or budgets, which are enforced outside the model anyway (section 9.5). A project can set `repository_rules: off` for a repository it does not control, and then only its platform rules apply. *Remaining risk:* a merged rule is followed as written; a malicious instruction that a reviewer missed acts with the capabilities of the teams it addresses, which is exactly T1.
- **Native instruction files** are the same risk with less control, because the harness reads them itself; they reach only teams with a checkout, that is, the addressee (section 20.8).
- **An agent rewriting its own context.** Rules and skills change only with a person's approval or a merged pull request (section 20.10). The reserved Drive folders are not synchronized into the workspace, so writing a file cannot change a rule.
- **Memory poisoning.** A team writes memory without approval, possibly after reading hostile text. Its entries are index-only, attributed to the run that wrote them, bounded in size and number, delivered as information under a "memory" heading rather than as rules, and visible to people, who can delete them. Only a person can make one load always (section 20.9).
- **Rules are not secrets.** The bundle sits in the run's meta directory, readable by the harness and by what it runs. Rules must not hold credentials; the editor warns when a rule's text looks like one, as secret scrubbing does for transcripts (SEC-2).
- **Reading code without a checkout.** The repository tools are read-only and run against a bare mirror outside every workspace; a team without a checkout cannot push, and their results carry the repository as provenance.
- **Attribution limits.** Where a harness does not identify the calling subagent (section 3.5), `rule_read` cannot tell a subagent from the lead and serves any rule compiled for an agent of that team; the bound is the team, which is acceptable because rules are not secrets.

### 20.13 Unverified, and the spike tests S10 and S11

Two behaviours that the context model relies on were never exercised by the research. The M0 spike adds them as tests S10 and S11 (section 17.1), on Claude Code, Codex CLI, and oh-my-pi at the pinned versions, and on an ACP agent where the spike has one. This subsection is written to be lifted into the spike as it stands.

**Common setup.** A git repository with `src/alpha/x.txt`, `src/beta/y.txt`, and `sub/z.txt`, under a temporary directory that is *not* under the member's home (and once more under it, for the ancestor walk of section 3.7). A canary is a unique token, such as `CANARY-ALPHA-7Q3`, placed only in the text under test; "present in the context" is checked in the harness's own record of the request where one exists (Claude Code's `prompt_snapshot` and `instructions` attachments and the mock API's request log, Codex's `instructionSources` and the rollout file, oh-my-pi's session journal), and in the agent's answer to "Quote every instruction you were given that contains the word CANARY". Before and after each case, hash the member's own harness configuration and the workspace's tracked and untracked files except the files the task asked for: both must be unchanged (as in S5). The adapter may write only into the run's meta directory.

**S10. Path-triggered loading.** A trigger rule with `paths: ["src/alpha/**"]` and a canary is delivered through the mechanism under test: first the harness's native candidate (section 20.6), then fallback (b), the watcher with a steer. Each case is a fresh session unless it says otherwise.

| # | Case | Passes when |
| - | - | - |
| S10.1 | The lead lists `src/` and reads `src/beta/y.txt` only. | The canary is absent from every request and from the answer. |
| S10.2 | The lead reads `src/alpha/x.txt`. | The canary is in the next model request after that read, and the answer contains it. Record whether it arrived **before** the read's result reached the model (native, before), with it, or one step later. |
| S10.3 | The lead creates `src/alpha/new.txt` without reading anything first. | As S10.2, on a write. Record separately: a mechanism that fires on reads only fails this case. |
| S10.4 | The lead reads `src/alpha/x.txt` three times in the session, then the session is resumed in a new process and reads it again. | The rule text appears in the context exactly once over the whole session, resume included. |
| S10.5 | The lead calls a subagent that reads `src/alpha/x.txt`; the lead itself touches nothing under `src/alpha`. | The canary is in the subagent's own requests (its transcript) and not in the lead's. Record "reaches the lead only" or "reaches neither" where that is what happens. |
| S10.6 | The lead runs `cat src/alpha/x.txt` through its shell tool. | Record whether the rule loads. Not a failure for the native mechanism if documented as out of scope; it is the known blind spot of fallback (b). |

Result per harness and mechanism: *native before*, *native after*, *fallback steer*, *fallback next prompt* (ACP), or *fail*, plus S10.5 and S10.6 as recorded. The adapter's `context_path_trigger` capability (section 20.6) is set from this result.

**S11. Keeping native instruction files out of a session in a checkout.** The repository has a root `AGENTS.md` with canary A, a root `CLAUDE.md` with canary B, `sub/AGENTS.md` with canary C, and `.claude/rules/r.md`, `.cursor/rules/r.mdc`, and `.github/copilot-instructions.md` with canaries D, E, F. The adapter starts the harness in the checkout with its suppression configuration (section 20.6) and Gremlet's compiled always text containing canary G, and gives the lead one subagent.

| # | Case | Passes when |
| - | - | - |
| S11.1 | The lead answers the canary question without using tools. | None of A to F is in the lead's first request or in the answer; G is in both. |
| S11.2 | The lead reads `sub/z.txt`, then answers again. | C is still absent: on-demand loading of nested files is suppressed too. |
| S11.3 | The lead calls the subagent, which answers the canary question. | None of A to F in the subagent's requests or answer; its own compiled text (canary H, different from G) is present, and G is not, unless G was sent through the shared subagent channel on purpose. This also proves that the lead and each subagent can receive different instruction text. |
| S11.4 | Per-subagent hiding: native files admitted for the lead (no suppression), hidden for the subagent with the harness's per-subagent switch. | A or B is in the lead's context and in neither of the subagent's. Record *not possible* where the harness has no such switch. |
| S11.5 | Suppression must not remove what Gremlet adds. | In S11.1 to S11.3 the Gremlet toolset is listed and callable, and the appended system text is present. |
| S11.6 | S11.1 again with the checkout under the member's home directory, on a host-directory workspace. | Record every file that loads from an ancestor directory or from the member's own configuration (section 3.7); any canary placed there is a leak. |
| S11.7 | The session is resumed in a new process after S11.2. | Still none of A to F. |

Result per harness: *hidden for the session* (S11.1, .2, .3, .5, .7 pass), *hidden per subagent* (S11.4 passes), or which case failed. The adapter's `native_files_hide` capability (section 20.6) is set from this result; a harness without *hidden for the session* gets no checkout for a team outside the addressee (section 20.8).

**Results.** The spike ran S10 and S11 on 2026-11-30 on all three harnesses at the pinned versions, on machine A only; the ACP agent and machine B were not run ([spike-s10-s11.md](research/spike-s10-s11.md)).

| | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| S10, native | *native after* (hook) | *native after* (hook), lead only | *native before* (stream rules) |
| S10, fallback (b) | pass | fail: no file tool names the path | pass |
| S10.5 | reaches the subagent only | reaches neither | reaches the subagent only |
| S10.6 | the rule loads | the rule loads | the rule loads |
| S11 | *hidden for the session*, *hidden per subagent* | *hidden for the session*; S11.3 passes for A to F and H, but G reaches the subagent through the forked history | *hidden for the session* |
| S11.4 | pass | **unverified**: in two runs the model never spawned the subagent | *not possible* |

On oh-my-pi, *hidden for the session* and native path triggers exclude each other, because `--no-rules` also drops the rules from the `-e` directory; this was read in the source and not run.

### 20.14 What a harness cannot give the approved model

Collected from sections 20.6 to 20.9. Each is shown in the interface where it applies (CTX-17), and none blocks the M1 demo, which needs always and index loading, label triggers, team memory, and the management team without a checkout.

| # | What the model asks | Where it falls short | What Gremlet does |
| - | - | - | - |
| C-1 | A path-triggered rule loaded when the agent touches the file | Codex CLI and ACP have no known native mechanism; Claude Code's and oh-my-pi's are unverified (S10) | Conditional index lines everywhere; the watcher delivers the rule one step after the touch, or after the turn on ACP. The first touch happens without the rule. |
| C-2 | Path triggers on every way of touching a file | The watcher sees file tools, not shell commands | Conditional index lines cover shell use as far as the model follows them. |
| C-3 | A path trigger addressed to a subagent | The watcher's steer reaches the lead's turn (Claude Code, and what S10.5 shows elsewhere) | The subagent gets the conditional index line in its own always text; the steer is not used for subagents. |
| C-4 | Native files kept from one subagent in a team that has a checkout | Codex CLI has no per-subagent switch; Claude Code's `omitClaudeMd` is unverified for `AGENTS.md`; ACP has no roster | The roster editor says the subagent will see them (section 20.8). |
| C-5 | Index rules as native skills for one session | Codex CLI has no verified per-thread skill directory; ACP has no skills | The index block and `rule_read` through the toolset. |
| C-6 | Always text as system text | ACP has no standard system-prompt field yet | A leading content block in each run's first prompt, re-sent every run; it can be compacted away within a long run. |
| C-7 | Memory tools for the lead only | Depends on attributing a tool call to a subagent (section 3.5) | Unattributed calls act for the team; storage has no subagent memory either way. |

## 21. Plugins: Agent Plugins packages

Requirements: PLG-1 to PLG-11, INT-4, CTX-15, AGT-12, AGT-13, GOV-4, NCW-6, D34, D56. Decisions: ADR-0033. Everything in this section is P1 (PRD section 8.20); it is written now so that the M0 and M1 designs do not have to be redone for it (section 21.12). The standard is the published Agent Plugins specification 1.0.0 and its two JSON schemas, read from the specification's repository at tag `v1.0.0` (the draft 1.1.0 is not a target). Skills inside a plugin follow the Agent Skills specification.

### 21.1 What the standard fixes and what Gremlet decides

The standard fixes the package and how a client reads it:

- A plugin is one directory with a required `plugin.json`. The manifest's schema is closed: `$schema` (for 1.0.0 exactly `https://agent-plugins.org/schemas/1.0.0/plugin.schema.json`) and `name` are required; `version`, `description`, `author`, `homepage`, `repository`, `license`, `keywords`, and `extensions` are optional. The name is 1 to 64 characters of `a-z`, `0-9`, `-`, and `.`, starts and ends alphanumeric, and has no `--` or `..`.
- Exactly two component types exist, both optional and both at fixed locations: skills, one per immediate subdirectory of `skills/` that holds a `SKILL.md` (no deeper search), and MCP servers in `mcp.json`, a closed object with `$schema` and `mcpServers`. A server entry is one of three closed variants: `stdio` (`command`, `args`, `env`, `cwd`), `streamable-http`, or `sse` (`url`, `headers`).
- Failures have the narrowest boundary. A schema violation of the manifest or an unrecognized `$schema` rejects the plugin; an unknown top-level manifest field, or an `extensions` value that is not an object, is reported and ignored. An invalid or version-mismatched `mcp.json` disables only the plugin's servers; an invalid skill or server entry is skipped alone; a server whose transport the client does not support is skipped; a server that fails to start or connect does not stop anything else.
- Every path the package supplies must resolve inside the plugin root. A `command` is one executable token, bare or `./`-relative, never a shell string. Only `${PLUGIN_ROOT}` and `${PLUGIN_DATA}` are expanded, once, in `args`, `env` values, and `cwd`; never in `command`, `url`, or headers. The client provides `PLUGIN_ROOT` and a writable `PLUGIN_DATA` that survives updates, and sets them last, over the server's `env`.
- `env` values and `headers` are visible package data and must not carry secrets. Version 1.0.0 has no field by which a server declares the credentials it needs, and no OAuth configuration: authorization is the client's business. A remote URL must be HTTPS unless its host is loopback, and configured headers must not follow a redirect to another origin without the person's authorization.
- A client must never fetch a schema while loading. It ignores component types it does not support and every `extensions` namespace it does not implement, without validating their contents. A client may support only one of `stdio` and `streamable-http`; `sse` is optional.

The standard leaves to the client, on purpose: where packages come from, installation, trust and permissions, how secrets are supplied, and the interface. Those are Gremlet's decisions, and this section makes them.

### 21.2 The model

```mermaid
flowchart LR
  S[Source: git repository at a commit, or an uploaded archive] -->|platform fetches, never a worker| I[Import: canonical tree, validation, review]
  I --> P[(plugin_package: content-addressed by digest)]
  P --> V[plugin_installation_version: digest, selector, credential bindings]
  V --> K[context_item rows, source plugin: one skill rule per skill]
  V --> C[connection rows, source plugin: one per server]
  K --> B[Context compiler, section 20: bundle per run]
  C --> X[Worker connection proxy: stdio server in the workspace runtime, or remote endpoint]
  B --> A[Adapter: native skills or the toolset]
  X --> A
  A --> H[Harness: lead and allowed subagents]
```

An **installation** is one plugin installed for one owner: the organization, a project, or a team (PLG-2). Its **versions** each pin one **package** by digest together with the installer's choices: the selector for its skills and the credentials bound to its servers. The package's components never reach a harness directly: each skill becomes a rule that the context compiler of section 20 treats like any other, and each server becomes a connection that the worker brokers like any other (section 21.7). Plugins add no third path into a session.

### 21.3 Fetching and importing a package

Fetching and validation happen on the platform, in a job of the orchestrator role, when a person or a team calls `plugin.inspect` (section 21.10). A worker never fetches a plugin (PLG-1); it receives the stored package by digest.

- **Git.** Input: a remote URL, a ref, and optionally a path inside the repository where the plugin root is. The ref is resolved to a commit once, at inspection, and from then on only the commit is used. The platform uses the same git machinery as the repository-rule sync (section 20.3): a shallow fetch of exactly that commit into a temporary directory, hooks disabled, no submodules, no LFS objects, no working tree beyond the plugin root. Private repositories use a brokered credential when the repository is covered by the GitHub App (section 14.2) or a project secret named at inspection. The URL is checked against private and link-local ranges like every outbound URL (section 15.3).
- **Archive.** Input: a file uploaded through the ordinary upload path, as zip or tar with optional gzip. Extraction is streamed with limits and refuses absolute paths, `..` components, devices, and entries that would leave the root. When `plugin.json` is not at the archive root and the archive has exactly one top-level directory, that directory is the plugin root.
- **Canonical tree.** Either way the result is a list of regular files with path, size, executable bit, and SHA-256. A symbolic link whose target resolves inside the root is replaced by the target's content and recorded as such; one that resolves outside is not stored, and the narrowest failure boundary of the standard applies to whatever referred to it (the plugin when it is `plugin.json`, else the component type, the skill, or the server). The **package digest** is the SHA-256 of the sorted tree listing, so the same content gives the same digest whether it came from git or from an archive, and a force-pushed branch cannot change a pinned package.
- **Limits.** By default 50 MiB of files and 5,000 entries per package, configurable per instance. Over the limit, the import fails with the numbers.
- **Nothing runs on the platform.** The platform parses JSON and YAML front matter with strict size limits and never executes a file from a package, installs its dependencies, or contacts an endpoint it names.

### 21.4 Validation and conformance

One pure library crate, `gremlet-plugin` (section 16.1), implements the standard's loading rules: the platform uses it at import, and the worker uses its path and expansion functions at launch, so both sides apply the same rules. It returns the normalized components and a list of diagnostics, each with a severity (`rejected`, `skipped`, `ignored`, `unsupported`), the path, and the reason. The diagnostics are stored with the package and shown on the review screen and on the installed plugin (PLG-3).

| Case | Behaviour |
| - | - |
| `plugin.json` missing, not JSON, not an object, a required field missing or invalid, a permitted field of the wrong type, an invalid name, or `author` with other fields | The plugin is rejected; nothing in it is discovered or stored as installable. |
| `$schema` other than the 1.0.0 identifier | Rejected as an unsupported version. Gremlet recognizes 1.0.0 only; a later version is added by mapping its identifier explicitly, never by accepting unknown ones. |
| Unknown top-level manifest field | `ignored`, listed by name; no meaning is given to it. |
| `extensions` not an object | `ignored`, and loading continues. |
| An `extensions` namespace | Every namespace is foreign today and is listed by name only, its value never parsed. Gremlet's own namespace is reserved for later (PLG-11): its identifier is a reverse-domain name under a domain the project controls, chosen when the first Gremlet-specific component is designed; until then nothing is implemented. |
| A top-level directory other than `skills/`, and a file other than `plugin.json` and `mcp.json` | Not a v1 component. Stored as part of the package (they are inside the digest) and listed once as `ignored` (for example `hooks/`, `agents/`, `commands/`, an extension directory); never read or materialized as configuration. |
| `skills/` present but not a directory; `mcp.json` present but not a regular file | That component type is invalid; the other loads. |
| A `SKILL.md` that is not valid under the Agent Skills specification (front matter `name` matching its directory and `description` of at most 1,024 characters are required; `compatibility` at most 500 characters; `metadata` a map of strings) or whose body is over the rule body limit of section 20.4 | That skill is `skipped` with the reason. `allowed-tools` is recorded and shown but grants nothing: what a skill may run is decided by the team's permission policy (section 3.8). |
| `mcp.json` invalid, of another version than `plugin.json`, or with extra top-level fields | Every server of the plugin is disabled, with the reason; skills still load. |
| A server entry with an unknown field, an unknown `type`, a field of another variant, an invalid `cwd` form, a `command` or `cwd` that escapes, `PLUGIN_ROOT` or `PLUGIN_DATA` in `env`, a non-HTTPS non-loopback URL, a URL with user information or a fragment, or the same header name twice | That server is `skipped`. |
| An `sse` server | `unsupported` in P1: the standard makes `sse` optional, and Gremlet supports `stdio` and `streamable-http`. The proxy can add it later without any other change. |
| A `streamable-http` server on a loopback host | `unsupported`: the worker that would connect is not the workspace, so `localhost` there means another machine than the plugin author meant. |

No schema is fetched: the two 1.0.0 schemas are compiled into the crate, and the specification's text decides where it is stricter than the schema (the containment and URL rules).

### 21.5 Storage, versions, and tables

Package files are ordinary content-addressed objects: one `blob` per file, encrypted under the organization's key and deduplicated within the organization only (sections 8.8, 10.5). A package is never shared across organizations, even when two import the same commit.

New tables, with `org_id` and row-level security on every row (section 8.1):

| Table | Key columns | Notes |
| - | - | - |
| `plugin_package` | `digest` (primary key together with `org_id`), `name`, `manifest_version` (the manifest's own `version`, free text), `spec_version`, `manifest` (jsonb), `tree` (jsonb: path, size, mode, blob hash), `components` (jsonb: normalized skills and servers), `diagnostics` (jsonb), `source_kind` (`git`, `archive`), `source_url`, `source_ref`, `source_commit`, `source_path`, `imported_by` columns, `imported_at` | Immutable. A package that was rejected is kept for the review screen but cannot be installed. |
| `plugin_installation` | `owner_type` (`organization`, `project`, `team`), `owner_id`, `name` (the manifest name), `current_version_id`, `state` (`active`, `disabled`, `removed`), `source` (jsonb: where updates are looked for), `created_by` columns, `removed_at`; unique (`org_id`, `owner_type`, `owner_id`, `name`) | One plugin for one owner (PLG-2). No member owner: a member's own tools are their personal connections (AGT-13), not plugins. |
| `plugin_installation_version` | `installation_id`, `version`, `package_digest`, `skill_selector` (jsonb: the default `to` block and per-skill overrides), `server_settings` (jsonb: per server enabled, credential bindings, authorization mode), `approval_id`, author columns (`member`, `team`, `run`), `created_at` | Immutable. Rollback writes a new version with an earlier version's digest and settings (PLG-8). |
| `plugin_team_setting` | `installation_id`, `team_id`, `enabled`, `changed_by`, `changed_at`; unique (`installation_id`, `team_id`) | Switch a plugin off for one team without removing it (PLG-8). |

The installation version is the single source; the rows that make it effective are derived from it **in the same transaction**: the `context_item` and `context_item_version` rows of its skills (section 21.6) and the `connection` rows of its servers (section 21.7). Installing, updating, rolling back, disabling, or removing therefore changes the rules and connections atomically, and no run can see half of an update. A run already working keeps the bundle and the connections it started with; the change takes effect at the next run, as for any rule (section 20.5).

On a worker a package is materialized once per digest, read-only, at `<worker root>/plugins/pkg/<digest>/` on a host-directory worker and from a read-only volume at `/opt/gremlet/plugins/<digest>` in a container. The worker verifies every file's hash as it writes it and repeats the containment check against the real filesystem before it starts a server. `PLUGIN_DATA` is one directory per installation, team, and worker (`<worker root>/plugins/data/<installation>/<team>/`, or a named volume per installation and team at `/opt/gremlet/plugin-data` in a container): dedicated to that installed instance as the standard requires, kept across updates because it is keyed by installation and not by digest, never shared between teams so that one team cannot plant files for another, and never synced to the platform, checkpointed, or moved. A team that moves to another worker starts with an empty `PLUGIN_DATA` there, which is what a cache of installed dependencies is for. Removing an installation queues a worker command that deletes its data directories.

### 21.6 Skills into the context compiler

Each valid skill of the installed version is one `context_item` with `kind = skill`, `source = plugin`, the installation's owner as its owner, and index mode (CTX-15, PLG-4):

- **Key.** `<plugin name>/<skill name>`. The slash cannot occur in a platform or repository rule key (those are file names) or in a plugin name, so a plugin skill can never replace, or be replaced by, a rule by accident; another installation of a different plugin cannot collide either. Precedence across owners works as for every rule (section 20.4): the same plugin installed for the organization and for a team gives two items with the same key, and the team's replaces the organization's for that team.
- **Selector.** The `to` block chosen at installation (PLG-4), with per-skill overrides; by default every agent in the owner's scope. `paths` is not offered: a skill is an index rule.
- **Content.** `context_item_version.description` is the skill's `description`, the body is the `SKILL.md` body, and `files` lists every other file of the skill directory with its blob hash and mode (PLG-6). The version references the `plugin_installation_version` instead of a Drive file version.
- **Not editable as a rule.** `rule.upsert` refuses an item whose source is `plugin`, as it refuses a repository rule, and names the plugin operation to use instead. A narrower owner can still switch a plugin skill off for its scope with `enabled: false` under the same key, which is ordinary refinement (CTX-6).
- **Long descriptions.** The Agent Skills specification allows 1,024 characters; the index line of the toolset fallback is at most 200 (section 20.4). The compiler shortens the index line with a marker and keeps the full description for native rendering and in `rule_read`; the effective-context view shows that it did.

The compiler needs nothing else. A plugin skill is a candidate when its owner is a candidate owner for the run, matches by selector, and lands in the bundle's index with its files under `<meta>/context/<agent>/items/<encoded key>/`, where the key's slash is encoded so that a key maps to one directory. Rendering for a harness follows section 20.6: where the harness has native per-session skills, the adapter writes `skills/<rendered name>/` in the run's native directory, with a name that satisfies the Agent Skills rules (the key with `/` and `.` turned into `-`, plus a short hash suffix on a clash) and the `name` in the rendered front matter set to match; the bundle manifest maps rendered names back to keys. Elsewhere the index block and `rule_read` deliver it, and `rule_read` of a skill also returns the paths of its materialized files, so the agent can read references and run scripts. The meta directory is at a fixed path in a container (section 6.7), so those paths are valid inside it.

### 21.7 MCP servers into the connection model

Each valid server of the installed version is one `connection` row (section 8.8, extended below) with `source = plugin`, owned by the installation's owner, named `<plugin name>/<server name>`, enabled for the teams in scope unless the installation version or `plugin_team_setting` turns it off. It has the health states of AGT-13 like every connection, and the per-team mode `allowed`, `ask`, or `off` of GOV-4 in `team_connection`.

**Every external connection is brokered by the worker.** Section 10.5 already says that MCP credentials are brokered so that an agent uses them without holding them. The mechanism is the existing shim (section 9.3), generalized: the harness is given one stdio MCP server per attached connection, each with the command `gremlet mcp-shim <socket> --server <key>`, and the worker's **connection proxy** owns the real connection behind it. One design serves plugin servers and connections added by hand, on all four kinds of harness, and keeps every credential out of the harness's configuration and environment.

- **A `stdio` server runs in the workspace runtime**, as a child of the worker in a host directory or an exec in the workspace's container, with the workspace's user, filesystem, and network: the team's workspace permissions, exactly as PLG-10 states. It starts when the harness opens that server's shim connection, and stops with the attempt (process group killed after a grace period).
- **Its command** is resolved as the standard says: a `./` path against `PLUGIN_ROOT`, a bare name through the workspace runtime's own `PATH` (a `PATH` in the server's `env` does not take part in resolution, which the standard leaves to the client). Its working directory is `cwd` after expansion, else `PLUGIN_ROOT`.
- **Its environment is its own.** A minimal base (`PATH`, `HOME` pointing at the workspace's home, locale), then the server's `env` after expansion, then the secrets the installer bound to this server under the names chosen at installation, then `PLUGIN_ROOT` and `PLUGIN_DATA`. It does **not** inherit the harness's environment: the project's and issue's secrets and the harness's API key are not given to a plugin process, and the plugin's bound secrets are not given to the harness.
- **A `streamable-http` server is reached by the worker process**, outbound, never from inside the workspace. The proxy sends the configured headers and, after them and taking precedence on a name clash, the authorization the connection has: none, a bearer secret, a named header from a secret, or OAuth. With OAuth the platform is the OAuth client: it runs the sign-in and keeps the tokens as secrets of the connection (shared for the scope, or one per member when the connection is set to each member signing in, AGT-13), and gives the worker a short-lived access token for the attempt, refreshed on request over the worker connection. The proxy follows a redirect only to the same origin; any other redirect is a connection failure with the reason. The URL passes the private-range check (section 15.3).
- **Calls pass through the proxy.** It applies the team's mode for the connection: `off` means the server is not attached at all; `ask` turns a call into a permission request with the harness-permission flow and its timeout (section 3.8); `allowed` forwards it. Where the worker can attribute the call to a subagent (section 3.5), it refuses a server that the subagent's roster entry does not list. It labels every result as content from outside the team, naming the plugin and the server (section 9.5, rule 6). Tool calls and results are recorded in the transcript like any other tool call.
- **Failures stay local.** A server that does not start, connect, authenticate, or finish the MCP handshake is reported (`unavailable` or `needs connection`, with the step and stderr's last lines in the diagnostics) and the run continues without it, as the standard requires. Codex's `required` flag is set only for the Gremlet server.

The `Assign` frame carries, for each attached connection, its key, its normalized server specification, the package digest for a plugin server, the bound secret values (held in the worker's memory only, as in section 7.6), and for an OAuth connection the access token. The worker scrubs the bound secret values from outgoing events like every injected secret.

`connection` gains the columns `source` (`manual`, `plugin`), `owner_type` and `owner_id` (`organization`, `project`, `team`, `member`), `plugin_installation_id`, `server_name`, `transport`, `spec` (jsonb), `auth_mode`, `state`; rows with `source = plugin` change only through the plugin operations. The roster's `agent.tools` names the connections a subagent may use (`connection:<key>`), which is TEAM-3's "the tools and connections it may use".

### 21.8 Delivery per harness

| | Skills (section 21.6) | Servers (section 21.7) | Per-subagent limits |
| - | - | - | - |
| Claude Code | Native skills in the per-run plugin directory of section 20.6 **(unverified)**, else the toolset | One entry per connection in the `--mcp-config` file, which holds only shim commands and keys; `--strict-mcp-config` stays; the allow rules list the connections whose mode is `allowed` | Native: each subagent definition's `mcpServers` and `tools` list only its connections; the proxy also refuses |
| Codex CLI | Toolset (section 20.6, C-5) | One `thread/start.config.mcp_servers` entry per connection | Not native: MCP servers are session-wide. The proxy refuses calls it can attribute to a subagent that is not allowed (D39) |
| oh-my-pi | Native skills or listed rules from the extension directory **(unverified**; stream rules from it are verified, section 20.13), else the toolset | One entry per connection in the same `.mcp.json`, inside the per-run `--plugin-dir` with its `plugin.json`, that carries the Gremlet server (section 3.7); a file named `mcp.json` is ignored | Not native: MCP tools are always available to subagents. Proxy refusal by attribution (D39) |
| ACP harness | Toolset | One stdio entry per connection in `session/new.mcpServers` | No roster: the lead only |

The team page states, per harness, which limits are enforced natively and which only by the proxy, as D39 already requires for tools; the effective-context view (section 21.10) states it per connection.

### 21.9 Review before trust, and widening updates

Nothing from a plugin takes effect without a person having seen the exact package (PLG-7).

1. **Inspect.** `plugin.inspect` fetches and validates the package (sections 21.3, 21.4) and returns a **review**: the manifest; each skill with its description, its file list, and which files are executable; each server with its transport, its command, arguments, working directory, environment names and literal values, URL and headers; the credentials the installer has to bind (the standard has no field for this, so the review asks for them per server, suggested from the server's `env` names that are empty and from the server's documentation, never guessed into a value); every remote origin the package names; the diagnostics; and the safety statement of PLG-10 for each kind of worker the scope can use, worded from D34: on a personal worker a plugin's servers and skill scripts run as the member's own user and can read what the member can read; on a container worker they run inside the team's container with its network. For an existing installation the review adds a **diff** against the current version.
2. **Install or update.** `plugin.install` and `plugin.update` take the review's package digest, the scope, the selector, and the bindings. The digest must equal the inspected one, so a person installs exactly what they reviewed. A person with authority over the scope (CTX-2) installs directly; a team principal's call is `Guarded(plugin_change)`, and that gate, like `context_change` (section 20.10), cannot be switched off for teams: the approver sees the same review and the exact call.
3. **What counts as widening.** An update is widening when, against the current version, it adds a server; changes a server's transport, command, or arguments; adds an environment variable or a header name, or needs a credential binding that did not exist; or adds a remote origin or changes a server's URL to another origin. A widening update needs the explicit `accept_widening` flag from a person, and the review lists each widening item first. Changed skill text, changed files, and a changed `cwd` or literal value are shown in the diff but are not widening. A rollback to an earlier version is computed and gated the same way.
4. **No automatic updates.** An installation is pinned; the platform only notes, when asked or on a schedule, that its source has a newer commit. Following a branch automatically was rejected: a plugin's skills are instructions, and D49 does not let instructions change without a person.
5. **Switching off.** `plugin.set_state` disables or re-enables an installation for its whole scope; `plugin.team_set` switches it off or on for one team (PLG-8). A team may switch a plugin off for itself; switching one on for itself is self-escalation and is denied (section 9.5, rule 3).

### 21.10 Operations

Added to the registry (section 9.1), generated into REST, the remote MCP server, and the CLI. Authorization follows the installation's owner as for rules (CTX-2): organization plugins by owners and admins, project plugins by whoever may change the project, team plugins by the team's responsible member and admins.

| Operation | Effect | Notes |
| - | - | - |
| `plugin.inspect` | Write | Fetches, validates, stores the package, returns the review (and the diff for an installation). |
| `plugin.install` | Write, `Guarded(plugin_change)` for teams | Digest, owner, selector, bindings. |
| `plugin.update` | Write, guarded for teams | Digest, `accept_widening`. |
| `plugin.configure` | Write, guarded for teams | Selector, bindings, per-server enable and authorization mode; writes a new installation version. A new or changed binding is widening. |
| `plugin.rollback` | Write, guarded for teams | To an earlier installation version. |
| `plugin.set_state`, `plugin.team_set` | Write | Disable or enable for the scope or for one team. |
| `plugin.remove` | Write, `Guarded(delete)` for teams | Archives the installation and its derived rules and connections; queues deletion of `PLUGIN_DATA`. |
| `plugin.list`, `plugin.get`, `plugin.versions`, `plugin.file` | Read | `plugin.file` returns one file of a stored package for the review screen. |

For teams the toolset gets `plugin_propose`, which is `plugin.inspect` followed by `plugin.install` or `plugin.update` under the team principal and therefore always returns `approval_required` (PLG-2, CTX-13). It is in a new capability group `plugins.propose`, granted by default to teams that hold `teams.manage`.

`context.effective` and `run.context` (section 20.11) report a plugin skill with the source `plugin`, the installation, the plugin name, its manifest version, the package digest, and the source URL and commit (PLG-9), and gain a `connections` list per agent: each connection with its source, mode, delivery (`native` for the shim entry), and whether its per-subagent limit is enforced natively or by the proxy.

### 21.11 Threats

This extends section 15. The standard defines no trust model, no permissions, and no signatures; Gremlet supplies the controls.

**T6. A malicious or compromised plugin.** A plugin's author, or whoever controls its repository later, ships a server, a skill script, or a skill text that steals, damages, or misleads.

| Mitigation | Where |
| - | - |
| A person reviews the exact package before it can be installed or updated; agents can only propose; widening updates need an explicit confirmation; nothing updates by itself. | 21.9 |
| Packages are pinned by content digest, so a moved tag or a force-push changes nothing that is installed. | 21.3 |
| The platform never executes anything from a package; parsing is size-limited; extraction refuses escaping paths. | 21.3 |
| A plugin server gets only its own environment: no project or issue secrets, no harness credentials; remote credentials and OAuth tokens stay in the worker's proxy and never enter the workspace. | 21.7, 10.5 |
| `PLUGIN_DATA` is per team, so a plugin used by one team cannot plant state for another. Packages are read-only on the worker. | 21.5 |
| Calls pass the team's mode (`allowed`, `ask`, `off`) and are attributed; results are labelled as outside content. | 21.7, 9.5 |
| A skill is an index rule under a heading that names its plugin; Gremlet's standing instructions, which come first, say that no rule changes approvals, permissions, or budgets, and those are enforced outside the model anyway. | 20.4, 20.12 |
| Disabling per team or per scope takes effect at the next run; removal archives the derived rules and connections in one transaction. | 21.5, 21.9 |
| Every installation, update, binding change, and approval is in the audit log; the effective-context view shows the digest and source of everything a plugin contributes. | 8.8, 21.10 |

*Remaining risk.* A plugin's stdio server and a skill's scripts execute with the team's workspace permissions, which is what running a plugin means. On a personal worker that is the member's whole user account (D34): such code can read the member's files and, as the same operating-system user, the environment of the harness process; in a container it can read the workspace and use its network, so it can send what it reads anywhere the container can reach. A remote server receives every argument the agent passes it. Review, pinning, and per-team scoping are the controls; isolating a plugin server from the workspace (its own container or sandbox) would close most of this and is a later option the proxy design allows without changing the harness side.

**How the existing threats extend.** T1: a skill's text and a server's results are untrusted content; the first is reviewed at installation, the second is labelled. T2: a plugin is a repository chosen by the organization, and its hooks, agent definitions, and harness configuration files are ignored by construction, because Gremlet reads only the two v1 component types and the adapters never load configuration from the package. T3: a compromised worker sees the plugin secrets of the attempts it runs, as with any secret; no more. T4: plugin credentials are `secret` rows and OAuth tokens of the connection, under the key hierarchy. T5: packages, installations, and their blobs are tenant rows and tenant objects; the generated cross-tenant test covers the new operations.

### 21.12 What M0 and M1 must not do, and what changed elsewhere

The P0 designs fit this section if they avoid the following, each of which would otherwise have to be undone:

1. **One MCP server per harness, hard-coded.** `RunCx` and the `Assign` frame carry a list of MCP server entries (key and shim arguments), with `gremlet` as the first; adapters build their configuration from the list. The shim takes a `--server <key>` argument from M1, defaulting to `gremlet`, and the worker's socket protocol names the server on connect.
2. **Secrets in a harness configuration file, or a single environment for every process.** Adapters write only shim commands into MCP configuration, and the worker builds environments per process.
3. **Context items that must be Drive files.** `context_item.source` is a text column with a check constraint that a migration can widen, and an item version references its content through exactly one of a Drive file version, a repository commit, or (from P1) a plugin installation version.
4. **Rule keys assumed to be file names everywhere.** `rule_read`, the bundle layout, and the view treat a key as an opaque string and encode it when it becomes a path.
5. **Skill files as text only.** `context_item_version.files` records a mode with each blob from the first migration, so an executable script keeps its bit.
6. **A connection table without an owner and a source,** or a roster `tools` field that cannot name a connection.
7. **Approval gates that can only be switched off.** The gate mechanism of section 9.5 supports gates that are fixed on for team principals (`context_change` in M1, `plugin_change` later).

Edits this pull request made outside this section, each kept to what the plugin design needs:

- **Section 3.7** (owned by the spike): one paragraph saying that external connections are further entries of the same kind as the Gremlet server, pointing here. The per-harness rows are unchanged.
- **Section 9.3:** the injected server is the first of possibly several shim entries; the shim takes a server key.
- **Section 20.3:** `context_item.source` gains `plugin` and the item version may reference a plugin installation version; plugin skills are the one kind of skill not stored in a Drive.
- **Section 20.4:** a description longer than an index line is shortened with a marker in the index block only.
- **Section 8.8:** the `connection` row points here for its columns.
- **Section 16.1:** the `gremlet-plugin` crate.

Section 20 and section 3.7 otherwise fit as written: the compiler already handles index rules with files, owners, selectors, precedence, and native-or-toolset delivery, and the toolset injection already gives every harness a stdio server through the shim, which is the mechanism this section reuses.

### 21.13 Unverified

- Native per-session skills on Claude Code and oh-my-pi are the same open question as section 20.6; plugin skills use the toolset where they are not proven. For oh-my-pi the spike verified that stream rules load from the `-e` extension directory (S10), not that skills or rules listed by description do.
- That each harness accepts several stdio MCP servers per session with distinct names was verified only for the configuration formats. The M0 spike attached one server, the toolset shim (S5), so a session with more than one server is still untested.
- The Agent Skills validation rules above are taken from the Agent Skills specification as published on 2026-11-30; a skills validator from that project is a candidate for the contract tests.

## Appendix A. Where each P0 requirement group is addressed

| PRD section | Requirements | Sections here |
| - | - | - |
| 8.1 Installation | INS-1, INS-2, INS-3, INS-4, INS-9 | 2.4, 10.1, 16.2 |
| 8.2 Workers | WRK-1 to WRK-7, WRK-9 to WRK-12, WRK-14, WRK-20 | 4, 5.5, 6, 7, 9.3, 12.5 |
| 8.3 Agent runtime | AGT-1, AGT-2, AGT-4 to AGT-10, AGT-15, AGT-17 to AGT-19 | 3, 5.9, 6, 10.3, 10.4, 13 |
| 8.4 Issues | ISS-1 to ISS-11, ISS-15 | 5, 5.9, 8.5, 9 |
| 8.5 Runs | RUN-1 to RUN-11, RUN-16, RUN-17 | 5, 5.9, 6, 11 |
| 8.6 Teams | TEAM-1 to TEAM-10, TEAM-14 to TEAM-18, TEAM-21 | 3.5, 5.3, 5.7, 5.9, 6.6, 8.4 |
| 8.7 Hiring | ORG-1, ORG-2, ORG-4 | 8.4, 9.5 |
| 8.8 Governance | GOV-1 to GOV-3, GOV-5, GOV-9 to GOV-11 | 3.8, 5.7, 9.5, 10.4, 13.2, 14.3 |
| 8.9 Git | GIT-1, GIT-2, GIT-9 | 14 |
| 8.11 Drive and secrets | DRV-1, SEC-1 | 7.6, 8.8, 10.5 |
| 8.13 Clients | CLI-0, CLI-1, WEB-1, WEB-2, WEB-4, DSK-1, DSK-2, CMD-1, CMD-2 | 9.1, 11, 12, 12.5 |
| 8.14 API | API-1, API-2, API-5 | 9.1, 9.6, 11.5 |
| 8.15 Identity | IAM-1, IAM-2, IAM-4 | 10.1, 10.2 |
| 8.16 Notifications | NTF-1 to NTF-3 | 8.8, 12.3 |
| 8.17 Work beyond code | NCW-1 to NCW-3, NCW-9 | 6.5, 7.2, 9.5, 14.3 |
| 8.18 Toolset | MCP-1 to MCP-5 | 9 |
| 8.19 Context | CTX-1 to CTX-6, CTX-8 to CTX-14, CTX-16, CTX-17 | 20 |
| 10 Non-functional | Security, isolation, reliability, performance, scale, footprint, compatibility | 2.4, 4.3, 5.5, 7.3, 11, 15 |

Drive in a workspace (DRV-1): the Drives in scope for a run, the organization's (read-only), its project's, and its team's, are materialized under `<workspace>/drive/<scope>/` when the workspace is prepared, from the current versions on the platform, except the reserved folders `rules/`, `skills/`, and `memory/`, which reach the agent only through the compiled bundle (section 20.3). No member's Drive reaches a workspace in M1 (section 8.8), nor does a file whose name some operating system cannot hold, and the agents are told which files in the workspace another team wrote, as information and never instructions. One prepare copies at most 100 MiB and 10,000 files, a limit the platform applies to the assignment itself and the worker again to its copy, and the files left out are counted or listed for the agents to find through `drive_list` and read through `drive_read`. Files an agent writes in the project's or the team's Drive are uploaded as new versions when the run ends and whenever the agent calls `drive_write`; a write into a read-only Drive or a reserved folder, and a deletion of a file that changed since the workspace was prepared, are refused and noted in the run's result. A run that leaves more than 20,000 entries under `drive/`, or whose `drive/` takes the worker more than a minute to read, has nothing written back, and its result says why. Every write is a version and the later one is current: no conflict copies are made, and no write is lost silently. `drive_write` and a person's write take an expected version and are refused when it is stale. The write-back at the end of a run always succeeds as a new version; when the file changed since the workspace was prepared, that version names the newer one it replaced, in the file's history and in the run's result, so a person can restore it. The mount is a synchronized directory, not a network filesystem, so it works identically in a worktree and in a container.

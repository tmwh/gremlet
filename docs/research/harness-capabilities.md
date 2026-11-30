# Harness capabilities research

| | |
| - | - |
| Date | 2026-11-30 |
| Harnesses | Claude Code 2.1.286, Codex CLI 0.172.0 (source at tag `rust-v0.172.0`), oh-my-pi 19.2.1 (source at tag `v19.2.1`) |
| Machine | One Mac (macOS 15, arm64) |
| Feeds | [Architecture](../architecture.md), sections 3, 6, 10.4, 13, and ADR-0008 to ADR-0011 |
| Detail | [Claude Code](harness-claude-code.md), [Codex CLI](harness-codex-cli.md), [oh-my-pi](harness-oh-my-pi.md) |

This document answers one question: **can Gremlet drive Claude Code, Codex CLI, and oh-my-pi the way the product requirements need**, and where it cannot, what is the nearest thing each can do. It holds the combined capability matrix, the findings that shaped the architecture, the gaps, the providers' terms, and what could not be verified. The three linked reports hold the full evidence: exact commands, captured event samples, file layouts, and quotations.

## 1. Method and its limits

For each harness: the current official documentation, the source where it is open (Codex CLI, oh-my-pi) or the strings of the installed binary where it is not (Claude Code), every subcommand's `--help`, and hands-on probes on one machine.

Evidence labels used throughout:

| Label | Meaning |
| - | - |
| **[V]** verified | Run on the machine; the per-harness report names the probe. |
| **[D]** documented | Stated in official documentation; the report gives the URL. |
| **[S]** source | Read in the source at the tagged version, or in the installed binary. |
| **[N]** not verified | Could not be checked; the report says why. |

Limits that every reader should hold in mind:

- **Claude Code was not signed in on the machine**, and the rules of the research forbade signing in. All Claude Code probes ran the real, unmodified CLI against a **local mock of the Anthropic Messages API** with a scratch configuration root. That exercises the CLI's own behaviour for real (event stream, session files, resume and relocation, MCP, subagents, control protocol, permission prompts) and says nothing about what only Anthropic's servers decide: subscription limit events, acceptance of thinking signatures after a move, the sign-in flow.
- **Codex CLI and oh-my-pi were signed in with a ChatGPT plan.** Each got eight one-line turns on the smallest model. oh-my-pi's Anthropic login was deliberately not used (section 5).
- **One machine.** "Another machine" was simulated with a different configuration root, home directory, and working directory on the same Mac. Another operating system and another account were not available.
- **No sign-in or sign-out was performed, no user-level configuration was changed, and no credential was read.** Credential stores were inspected for existence, permissions, and key or column names only. Files the probes created in the harnesses' own state directories were removed afterwards; the reports list them.
- The probes' raw event streams and scripts are not in the repository.

## 2. Capability matrix

| Capability | Claude Code 2.1.286 | Codex CLI 0.172.0 | oh-my-pi 19.2.1 |
| - | - | - | - |
| Headless start | yes [V] `claude -p --input-format stream-json --output-format stream-json --verbose` | yes [V] `codex app-server` (JSON-RPC on stdio); also `codex exec --json` | yes [V] `omp --mode rpc`; also `omp -p --mode json`, `omp acp` |
| Structured event stream | yes [V] NDJSON: `system`, `stream_event`, `assistant`, `user`, `result`, `control_request`, `control_response`. Format documented as internal | yes [V] notifications `turn/*`, `item/*`, `thread/*`. `exec --json` is a reduced projection | yes [V] frames `ready`, `response`, session events, `prompt_result`, `session_settled`, `extension_ui_request`, subagent frames |
| Text deltas | yes [V] `--include-partial-messages`: `content_block_delta` | yes [V] `item/agentMessage/delta`; none in `exec --json` | yes [V] `message_update` with `text_delta`, after `set_event_filter` |
| Reasoning events | yes [V, mock] `thinking_delta`, `thinking` blocks with signature. Real-model content may be summarized [N] | partial [D] `reasoning` items with summaries when enabled; raw reasoning only as `encrypted_content`. Not observed [N] | yes [S] `thinking_start/delta/end`. Not observed [N]; OpenAI reasoning is opaque |
| Tool call and result events | yes [V] `assistant` `tool_use`, `user` `tool_result` with structured `tool_use_result` | yes [V] items `commandExecution`, `fileChange`, `mcpToolCall`, …; an interrupted tool item gets no `item/completed` | yes [V] `tool_execution_start/update/end`; MCP tools appear as `bash` unless `tools.commands: false` |
| Resume by id | yes [V] `--resume <uuid>`; `--session-id <uuid>` chooses the id at start | yes [V] `thread/resume {threadId}` | yes [V] `--session-dir <dir> --resume <id>`; RPC `open_session` |
| Long-lived process across turns | yes [V] 7 turns in one process | yes [V] | yes [V] |
| Interrupt | yes [V] `control_request interrupt` → `terminal_reason: aborted_streaming`; process stays up | yes [V] `turn/interrupt` → `interrupted` in 10 ms | yes [V] `abort` → `stopReason: aborted` |
| Steer mid-turn | partial [V] `user` line with `priority: now` and human origin: delivered at the next model call after the running tool finishes; never into a streaming response | yes [V] `turn/steer {expectedTurnId}`: text joins the same turn | yes [V] `steer`: delivered at the next step; a long foreground tool is backgrounded unless `interruptMode: wait` |
| Queue after turn | yes [V] `priority: later` | yes [V] `thread/queue/add` (experimental API), durable in a side database | yes [D] `follow_up`; queue frames seen [V], delivery not observed [N] |
| Stop reason | yes [V] `result.subtype`, `is_error`, `terminal_reason`, `api_error_status` (read together: `success` can carry `is_error: true`) | partial [V] `turn.status` completed / interrupted / failed plus `codexErrorInfo` | yes [V] `prompt_result.status` plus `stopReason` |
| Usage per turn | yes [V] `result.usage`; `modelUsage` is cumulative per process | yes [V] `thread/tokenUsage/updated.last` per model request; `exec --json` usage is a session running total | yes [V] `message_end.message.usage` per model request |
| Cost | yes [V] `total_cost_usd`: client-side list-price estimate, cumulative | no [V] tokens and plan percentage only | partial [V] `usage.cost.total` from its own catalog |
| Session files | `$CLAUDE_CONFIG_DIR/projects/<proj>/<sid>.jsonl` plus `<sid>/subagents/` [V] | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<time>-<thread>.jsonl`; SQLite indexes rebuilt from it [V] | `<agentDir>/sessions/<bucket>/<ts>_<id>.jsonl` plus artifacts dir plus `blobs/`; or any `--session-dir` [V] |
| Config root relocation | yes [V] `CLAUDE_CONFIG_DIR`; `CLAUDE_CODE_PROJECT_DIR_NAME` fixes the project key. Some stores stay in the system temp and cache dirs | yes [V] `CODEX_HOME` (relocates credentials too) | yes [V] `PI_CODING_AGENT_DIR`, `--session-dir`; `~/.omp/run` and logs stay shared |
| Resume under another working directory | yes [V] any project dir in the root is searched by id; needs `--system-prompt-snapshot off` or the old system prompt (with old paths) is reused | yes [V] `thread/resume {cwd}` | yes [V] `omp session pack` → `unpack --cwd`; a raw copy also loads with a stale header |
| Resume on another machine | yes [V, simulated] copy the session file and `subagents/` into another config root under another HOME; acceptance of thinking signatures by the real API [N] | yes [V, simulated] copy the rollout file into a fresh `CODEX_HOME` under `sessions/YYYY/MM/DD/`; the unstable `thread/resume.path` failed | partial [V, simulated] pack and unpack into another agent dir; other OS, home, account [N] |
| Subagent definition per project | yes [V] `.claude/agents/*.md` | yes [D] `.codex/agents/*.toml`, trusted projects only | yes [V] `.omp/agents/*.md` |
| Subagent definition per session | yes [V] `--agents '<json>'` or a file | yes [V] `thread/start.config.agents.<name> = {description, config_file}` | partial [V] no inline option; per process with `-e <dir>` or `--plugin-dir <dir>` containing `agents/*.md` |
| Per-subagent model | yes [V] | yes [V] | yes [V] |
| Per-subagent tool limits | yes [V] `tools`, `disallowedTools`, `mcpServers`, `permissionMode` | partial [D] feature-group switches only; MCP servers and sandbox are session-wide | partial [V] built-in tools via `tools:`; MCP and extension tools stay available |
| Subagent events in the parent stream | yes [V] `system/task_*`; subagent messages carry `parent_tool_use_id` | yes [V] child-thread events on the same connection; `subAgentActivity` items | yes [V] after `set_subagent_subscription`: `subagent_lifecycle`, `subagent_progress`, `subagent_event` |
| Subagent transcript stored | yes [V] `<sid>/subagents/agent-<id>.jsonl`, complete | yes [V] a rollout per child; the lead's task text is stored only encrypted | yes [V] `<artifacts>/<AgentId>.jsonl`, complete |
| Parallel subagents | yes [V] two concurrent | yes [D], not exercised | yes [D], not exercised |
| Nested subagents | yes [D] up to 3 layers, not exercised | partial [S], not verified | yes [D] default depth 2, not exercised |
| MCP server for one session, stdio | yes [V] `--mcp-config` with `--strict-mcp-config` | yes [V] `thread/start.config.mcp_servers.<id>`; user-level servers also load unless the home is clean | partial [V] workspace `.omp/mcp.json`; `--plugin-dir` [D]; RPC host tools [D]. No flag |
| MCP server for one session, HTTP with headers | yes [V] | yes [D], not verified | partial [D], not verified |
| Disable built-in tools | yes [D] `--tools`, `--disallowedTools`, `--restricted` | partial [D] feature switches; no allow-list | yes [V help] `--tools`, `--no-tools` |
| Permission modes | yes [V] `--permission-mode`; the default drifted from `default` to `auto` when not passed | yes [V] `approvalPolicy`, `sandbox` (read-only, workspace-write, full access) | yes [V] `--approval-mode`; default is `yolo`; no sandbox |
| Programmatic permission answers | yes [V] `--permission-prompt-tool stdio`: `can_use_tool` requests; no timeout | yes [D] server-to-client approval requests; round trip [N] | yes [V] `extension_ui_request` select; no timeout; subagents cannot prompt |
| Append to the system prompt per session | yes [D] `--append-system-prompt[-file]`; frozen per conversation unless the snapshot is off | yes [V] `developerInstructions` | yes [D] `--append-system-prompt` |
| Instruction files | `CLAUDE.md`, `.claude/rules`, `AGENTS.md` when no `CLAUDE.md` [D]; parent directories are walked [V] | `AGENTS.md` hierarchy [D] | `AGENTS.md` and other vendors' files [D] |
| Model selection | yes [V] `--model` | yes [V] `thread/start.model` | yes [V] `--model provider/id` |
| Reasoning effort | yes [V] `--effort`, per subagent `effort` | yes [V] `turn/start.effort` | yes [V] `--thinking` |
| Subscription sign-in without a local browser | partial [D] `claude auth login`: URL, then a pasted code. Not run | yes [D] `codex login --device-auth`. Not run | partial [D] `omp login <provider>`: URL, then a pasted code. Not run |
| Where the login is kept | macOS Keychain item per config root; `.credentials.json` in the root on Linux [D] | `auth.json` in `CODEX_HOME` (0600), or the OS keyring keyed by the home path [V names only, S] | `agent.db` in the agent dir (0600 SQLite) [V schema only] |
| Several accounts by config root | yes [D] | yes [V] fresh home is signed out | yes [D]; inside one dir omp rotates accounts itself |
| API key instead of subscription | yes [V] `ANTHROPIC_API_KEY` (outranks the login) | yes [D] `account/login/start {type: apiKey}`; app-server ignores `CODEX_API_KEY` [S] | yes [V help] provider env vars; a stored login outranks them |
| Signed-in identity without reading the token | yes [V keys] `claude auth status --json` | yes [V] `account/read` | yes [V] `omp usage accounts` |
| Rate-limit and limit-window reporting | partial: `rate_limit_event` on subscriptions [D, S], not emitted with an API key [V]; 429 path [V] | yes [V] `account/rateLimits/read` without a turn; `…/updated` after each request | yes [V] `omp usage --json`; no RPC event |
| Provider terms on automated use of a subscription | partial: the member's own sign-in to the unmodified binary is permitted; third parties must not handle tokens; consumer terms restrict automated access [D] | unclear: permitted as "trusted private automation"; app-server sign-in "never permitted for commercial or hosted services" [D] | no: third-party client; prohibited by Anthropic and Google; not on OpenAI's sanctioned path [D, S] |

## 3. Findings that shaped the architecture

1. **All three have a long-lived structured protocol on stdio.** Claude Code's stream-json with control requests, Codex's app-server JSON-RPC, and oh-my-pi's RPC mode each cover start, resume, streaming events, steering, interrupting, and permission answers. A Rust worker can speak all three directly; no vendor SDK, no pseudo-terminal. → architecture section 3.2, ADR-0008.
2. **Steering works natively on all three, at a step boundary.** None injects text into a model response that is already streaming, which matches RUN-5's "delivered after the current step". Details differ: Claude Code waits for the running tool; oh-my-pi by default moves a long tool to the background; Codex rejects a steer when no turn is active, while the other two would start a new turn. → section 3.6.
3. **A session is a small set of files and survives a move.** Claude Code: one JSONL plus a `subagents/` directory. Codex: one append-only rollout per thread, with SQLite indexes rebuilt on resume. oh-my-pi: a journal, an artifacts directory, and blobs, with its own `session pack` and `unpack --cwd`. Each resumed after its files were placed under a different configuration root, home, and working directory. → section 6, ADR-0010.
4. **Paths are less of a problem than the PRD assumed, with one trap.** Each harness finds a session without depending on the working directory and tells the model when the directory changed. Old absolute paths remain in the history. The trap: Claude Code stores its first system prompt in the session and reuses it on every resume, old paths included, unless launched with `--system-prompt-snapshot off`. → section 6.7, ADR-0011.
5. **The configuration root holds the login, and for two harnesses the sessions too.** `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, and `PI_CODING_AGENT_DIR` each relocate everything for one process. One root per member account gives clean separation of accounts and isolation from the member's own plugins, hooks, and MCP servers, which otherwise load into every session. → section 10.4, ADR-0019.
6. **A roster can be given per session on Claude Code and Codex, and per process on oh-my-pi**, without user-level configuration. Per-subagent model and effort work everywhere; per-subagent tool limits are complete only on Claude Code. → section 3.5.
7. **Subagent work is visible live and stored in full, with one exception.** All three attribute subagent events to a parent call and keep a separate transcript per subagent. Codex stores and transmits the task text a lead gives a subagent only in encrypted form. Subagents can outlive the lead's turn (Claude Code and oh-my-pi run them in the background), so a run ends at quiescence, not at the first turn end. → sections 3.5, 3.10.
8. **An MCP server can be attached for one session on Claude Code and Codex.** oh-my-pi has no flag: the verified way is a file in the workspace; a private plugin directory and RPC host tools are documented alternatives. → section 3.7.
9. **Permission prompts can be answered programmatically on all three, and none of them times out.** An unanswered prompt blocks the turn indefinitely. oh-my-pi asks nothing by default and has no sandbox; Codex has an operating-system sandbox. → section 3.8.
10. **Usage is reported per model request or per turn everywhere; cost and limits are uneven.** Claude Code and oh-my-pi report estimated cost, Codex none. Codex reports limit windows on demand without spending a turn; oh-my-pi through a CLI command; Claude Code through events that exist only on subscriptions and could not be observed. → sections 3.9, 13.
11. **Provider terms are the hardest constraint.** Section 5.

## 4. Requirements a harness cannot fully meet

| Requirement | Harness | Limit | Nearest thing |
| - | - | - | - |
| RUN-10, full subagent session | Codex CLI | The lead's task text to a subagent is encrypted at rest and not in the event stream | The subagent's own items and answer are readable; have the lead state delegations in visible text |
| RUN-10, reasoning | All | Raw reasoning is opaque | Reasoning summaries where the provider returns them |
| AGT-18, tools per subagent | Codex CLI, oh-my-pi | Codex: tool groups only, MCP and sandbox session-wide. oh-my-pi: MCP tools always available | Enforce Gremlet's own tools per subagent inside the Gremlet MCP server where the caller is identifiable |
| AGT-9, cost | Codex CLI | Tokens only | Estimate from a price table |
| AGT-10, limit state | Claude Code with API keys; oh-my-pi in a run | No windows for API keys; no limit event in oh-my-pi | 429 handling; poll `omp usage --json` between runs |
| AGT-5, MCP per session without workspace files | oh-my-pi | No flag verified | Plugin directory, host tools, or a workspace file excluded from version control |
| AGT-11, prompt timeout | All | No protocol-level timeout | The worker answers "deny" after its own timeout |
| GOV-10, confinement to the workspace | oh-my-pi; Claude Code partly | No operating-system sandbox | Container isolation |
| AGT-8 / WRK-12, exact portability | All | Old absolute paths in history; side stores do not travel; other OS and other account untested | Harness-native relocation plus a notice; fixed paths in containers; a seeded new session as the fallback |
| AGT-10 as first written, continue on another harness | All | Sessions are harness-specific | Another account of the same harness; or a new session on another harness seeded from the transcript |
| AGT-4 / section 12 mitigation, "official CLI and official login" | oh-my-pi | Third-party client of every subscription login | API keys. The owner later allowed its subscription logins at the member's own risk, behind a warning and a recorded acknowledgement (PRD v1.1, D28) |
| AGT-4 on workers without a sign-in | Claude Code, Codex CLI | A login cannot be copied: Anthropic forbids third parties handling tokens; Codex needs one machine per login file | The member signs in on each worker; API keys elsewhere |

## 5. Provider terms

Read on 2026-11-30. Quotations are verbatim; the reading that follows each is ours and is not legal advice.

**Anthropic (Claude Code).**

- "OAuth authentication is intended exclusively for purchasers of Claude Free, Pro, Max, Ultra, Team, and Enterprise subscription plans and is designed to support ordinary use of Claude Code and other native Anthropic applications." (https://code.claude.com/docs/en/legal-and-compliance)
- "Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must complete through Anthropic's own flow." (same page)
- "Nor does it prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription, including where a platform hosts Claude Code" (same page)
- "The Claude Code binary must not be modified." and "Each end user must authenticate with their own Anthropic API key, Claude subscription plan credentials, or 3P inference provider credential" (same page)
- "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude Code and the Agent SDK." (same page)
- Prohibited: "Except when you are accessing our Services via an Anthropic API Key or where we otherwise explicitly permit it, to access the Services through automated or non-human means, whether through a bot, script, or otherwise." (https://www.anthropic.com/legal/consumer-terms, effective 2025-10-08)
- "Use of third-party tools that misrepresent their identity to Anthropic's servers, attempt to route third-party traffic against subscription limits, or otherwise violate applicable terms or policies is prohibited and such use may be enforced against." (https://support.claude.com/en/articles/13189465-log-in-to-your-claude-account)

Reading: a member signing in themselves, on the worker, into the unmodified binary is the case the legal page permits. Gremlet must never receive, store, sync, or proxy the login or the token `claude setup-token` prints. Teams of agents running unattended on a consumer plan sit in tension with "ordinary, individual usage" and with the automation clause; API keys are the unambiguous path.

**OpenAI (Codex CLI).**

- "App-server authentication has never been permitted for commercial or hosted services. We launched Sign in with ChatGPT to support these use cases" (https://developers.openai.com/codex/app-server)
- "Use API key authentication for programmatic Codex CLI workflows, such as CI/CD jobs. Don't expose Codex execution in untrusted or public environments." (https://developers.openai.com/codex/auth)
- "API keys are the right default for automation because they are simpler to provision and rotate. Use this path only if you specifically need to run as your Codex account." (https://developers.openai.com/codex/noninteractive)
- "The right way to authenticate automation is with an API key." and "This is an advanced workflow for enterprise and other trusted private automation." (https://developers.openai.com/codex/auth/ci-cd-auth)
- "You may not share your account credentials or make your account available to anyone else" (https://openai.com/policies/terms-of-use/)

Reading: a member running Codex under their own ChatGPT plan on their own worker fits "trusted private automation". A hosted or commercial service that drives app-server with members' ChatGPT logins is what OpenAI says was never permitted.

**oh-my-pi (third-party client).**

- With an Anthropic subscription login it sends Claude Code's user agent and session headers [S]. The Anthropic help-centre sentence above prohibits exactly that, and Anthropic has enforced against third-party harnesses in 2026. The upstream request to change this was closed as not planned.
- Google: "Directly accessing the services powering Gemini CLI … using third-party software, tools, or services … is a violation of applicable terms and policies." (https://geminicli.com/docs/resources/tos-privacy/) and "Using third party software, tools, or services to access the Service … is a breach of this Agreement." (https://antigravity.google/terms/)
- OpenAI has a program for open-source tools to use a ChatGPT plan (https://developers.openai.com/siwc/token-sharing-open-source). oh-my-pi 19.2.1 does not use that program's registration; it signs in with Codex CLI's client identifier [S].

Reading: oh-my-pi is not "the provider's official CLI" for any provider, which the PRD's risk mitigation assumes. API keys are the clean way to run it. A ChatGPT-plan login is the least exposed subscription option and still not the sanctioned path.

**Decision taken after this research** (PRD v1.1, D28): the owner allows every subscription login on oh-my-pi teams at the member's own risk. Gremlet shows a warning that names the risk per provider and requires an explicit acknowledgement before the first use, recorded in the audit log. The reading above is unchanged; it is what the warning says. Architecture sections 3.11 and 10.4.

## 6. What could not be verified

| Item | Why | Where it gets settled |
| - | - | - |
| Anything that needs a real Claude login: limit events, usage windows, thinking signatures after a move, the sign-in flow, `auth status` fields when signed in | Claude Code was signed out; signing in was forbidden | M0 spike S1 to S7 with a signed-in account |
| Restore on another operating system and home directory, all three | One machine | Spike S6 |
| Resume under another account of the same provider, all three (signed or encrypted reasoning, credential pins) | One account each; signing in was forbidden | Spike S6 and S7 |
| Codex approval request round trip | No prompt arose in the turns available | Spike S8 |
| Codex reasoning summaries; parallel and nested subagents; HTTP MCP with headers | Turn budget | Spike S1, S4 |
| oh-my-pi: process killed mid-turn; follow-up delivery; parallel and nested subagents; reasoning events; `--plugin-dir` MCP; RPC host tools; HTTP MCP | Turn budget | Spike S2 to S5 |
| Claude Code: `--setting-sources`, `--tools`, `--restricted`, sandbox settings, hooks, nested subagents, agent teams | Not exercised | Spike S4, S5, S8 |
| Sign-in flows over a relayed terminal, all three | Signing in was forbidden | M1, with the sign-in terminal |
| Windows | No machine | P1 |
